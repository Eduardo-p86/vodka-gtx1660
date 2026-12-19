//! Exercise the shipped solar occlusion function without starting a title.
use super::*;
use crate::host::transition;
use crate::hostmem::Pool;
use std::time::{Duration, Instant};

const RAYS: &str = r#"
RWByteAddressBuffer hits : register(u0);
[RootSignature("SRV(t247,space=1), UAV(u0)")]
[numthreads(8,1,1)]
void main(uint i : SV_GroupIndex) {
    // Roof, gap, shifted roof, short ray, open sky, outside, box entry, zero range.
    float x = i == 1 ? 1.25 : i == 2 ? -0.75 : i == 5 ? 40.25 : 0.25;
    float z = i == 4 ? 3.0 : i == 6 ? -19.0 : 0.0;
    float extent = i == 3 ? 1.0 : i == 7 ? 0.0 : 64.0;
    bool blocked = sun_blocked(float3(x, 0.25, z), float3(0, 0, 1), extent);
    hits.Store(4 * i, blocked ? 1u : 0u);
}
"#;

#[test]
#[ignore = "requires a hardware D3D12 host"]
fn solar_visibility_and_camera_shift() -> windows::core::Result<()> {
    const GRID: u64 = 32 + 128 * 128 * 64 / 8;
    const ROW: u64 = 8 * 4;
    let source = include_str!("../../../../shaders/tier10/voxel_sun.hlsli");
    let code = crate::host::compile(&format!("{source}\n{RAYS}"), s!("main"), s!("cs_5_1"))?;
    let host = host().expect("hardware D3D12 host");
    let (grid, ptr) = host.upload_buffer(Pool::Diagnostics, GRID * 3).unwrap();
    let hits = host.uav_buffer(Pool::Diagnostics, ROW * 3).unwrap();
    let back = host.read_back_buffer(Pool::Diagnostics, ROW * 3).unwrap();
    let list = host.new_list()?;
    let cmd = &list.list;
    // SAFETY: three aligned grids and three disjoint output rows. The root
    // signature is embedded in code. All resources live through the fence.
    unsafe {
        let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code)?;
        let pso: ID3D12PipelineState =
            host.device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })?;
        ptr.write_bytes(0, (GRID * 3) as usize);
        cmd.SetComputeRootSignature(&root);
        cmd.SetPipelineState(&pso);
        cmd.ResourceBarrier(&[transition(
            &hits,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )]);
        for i in 0..3u64 {
            let words = ptr.add((GRID * i) as usize).cast::<u32>();
            if i != 0 {
                words.write(if i == 2 { 1.0f32.to_bits() } else { 0 });
                words.add(3).write(1);
                words.add(4).cast::<[f32; 3]>().write([0.25, 0.25, 64.0]);
            }
            // Keep a stale occupied bit even in the zero-header case. The
            // roof covers [0,0.5) in x and y and [2,2.5) in z.
            let cell = (36 * 128 + 64) * 128 + 64;
            words.add(8 + cell / 32).write(1 << (cell % 32));
            cmd.SetComputeRootShaderResourceView(0, grid.GetGPUVirtualAddress() + GRID * i);
            cmd.SetComputeRootUnorderedAccessView(1, hits.GetGPUVirtualAddress() + ROW * i);
            cmd.Dispatch(1, 1, 1);
        }
        grid.Unmap(0, None);
        cmd.ResourceBarrier(&[transition(
            &hits,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
        )]);
        cmd.CopyBufferRegion(&back, 0, &hits, 0, ROW * 3);
        list.close();
        let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        host.run_own(cmd, &fence, 1)?;
        let start = Instant::now();
        while fence.GetCompletedValue() == 0 {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "solar test fence timeout"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(fence.GetCompletedValue(), 1, "device removed");
        let mut data = std::ptr::null_mut();
        back.Map(0, None, Some(&mut data))?;
        let rows = data.cast::<[[u32; 8]; 3]>().read();
        back.Unmap(0, Some(&D3D12_RANGE::default()));
        assert_eq!(rows[0], [0; 8], "zero header");
        assert_eq!(rows[1], [1, 0, 0, 0, 0, 0, 1, 0], "room");
        assert_eq!(rows[2], [0, 0, 1, 0, 0, 0, 0, 0], "shifted camera");
    }
    Ok(())
}
