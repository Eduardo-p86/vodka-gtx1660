//! Tier 1.0 Primary Gather must initialize every atlas texel, even on a miss.

/// The shader launches one 32-lane wave per 8 by 4 block. A probe occupies
/// a square plus one pixel of mirrored edges, including the four corners.
#[test]
fn full_probe_coverage_with_split_dispatch() {
    for side in [8usize, 16, 24, 32, 64] {
        let stride = side + 2;
        let mut visits = vec![0; stride * stride];
        let mut write = |x: usize, y: usize| {
            assert!(x < stride && y < stride);
            visits[y * stride + x] += 1;
        };
        let waves = side * side / 32;
        // The second indirect call starts halfway through the wave list.
        for (base, count) in [(0, waves / 2), (waves / 2, waves - waves / 2)] {
            for group in 0..count {
                let block = base + group;
                for lane in 0..32 {
                    let x = (block % (side / 8)) * 8 + lane % 8;
                    let y = (block / (side / 8)) * 4 + lane / 8;
                    write(x + 1, y + 1);
                    if x == 0 || x == side - 1 {
                        write(if x == 0 { 0 } else { side + 1 }, side - y);
                        if y == 0 || y == side - 1 {
                            write(
                                if x == 0 { side + 1 } else { 0 },
                                if y == 0 { side + 1 } else { 0 },
                            );
                        }
                    }
                    if y == 0 || y == side - 1 {
                        write(side - x, if y == 0 { 0 } else { side + 1 });
                    }
                }
            }
        }
        assert!(visits.iter().all(|&n| n == 1), "{side}x{side} probe");
    }
}

#[test]
#[ignore = "requires the packaging DXC (Windows SDK 10.0.26100.0), on PATH or given by DXC"]
fn packaged_shader_matches_neutral_source() {
    let dxc = std::env::var_os("DXC").unwrap_or_else(|| "dxc".into());
    let run = |args: &[&str]| {
        let out = std::process::Command::new(&dxc)
            .current_dir(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/tier10"),
            )
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let built = run(&[
        "-T",
        "cs_6_6",
        "-E",
        "main",
        "-HV",
        "2021",
        "-O3",
        "-Qstrip_reflect",
        "3592426e3e9142d8.compute.hlsl",
    ]);
    let shipped = run(&["-dumpbin", "3592426e3e9142d8.compute.dxil"]);
    let hash = built
        .lines()
        .find(|s| s.contains("shader hash:"))
        .expect("missing DXIL hash");
    assert!(
        shipped.lines().any(|s| s == hash),
        "rebuild the checked-in Tier 1.0 shader"
    );
    for binding in [
        "NumThreads=(32,1,1)",
        "WaveSize=32",
        "cb0",
        "t252,space1",
        "t253,space1",
    ] {
        assert!(shipped.contains(binding), "{binding}");
    }
    for op in ["@dx.op.atomic", "@dx.op.traceRay", "@dx.op.rayQuery"] {
        assert!(!shipped.contains(op), "unexpected {op}");
    }
    let stores: Vec<_> = shipped
        .lines()
        .filter(|l| l.contains("call void @dx.op.bufferStore.f32"))
        .collect();
    assert_eq!(stores.len(), 9);
    // LLVM prints float literals as their promoted double bit patterns.
    for (word, store) in [0u32, 0, 33, 132, 0, 0, 0xf8003c00, 0xfffe03ff, 0x0ffff800]
        .into_iter()
        .zip(stores)
    {
        let literal = if word == 0 {
            "float 0.000000e+00".to_owned()
        } else {
            format!("float 0x{:X}", f64::from(f32::from_bits(word)).to_bits())
        };
        assert_eq!(
            store.matches(&literal).count(),
            4,
            "{word:#010x} in {store}"
        );
    }
}
