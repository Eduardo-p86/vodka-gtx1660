//! Exercise the production passes on synthetic textures. No title or shader cache required.
use super::*;
use crate::host::transition;
use crate::hostmem::Pool;
use std::time::{Duration, Instant};

// R11G11B10_FLOAT grey at a power of two (5 exponent bits, bias 15).
fn grey(exponent: u32) -> u32 {
    (exponent << 6) | (exponent << 17) | (exponent << 27)
}

fn red_rgb9e5(pixel: u32) -> f32 {
    (pixel & 511) as f32 * 2.0f32.powi((pixel >> 27) as i32 - 24)
}

#[test]
#[ignore = "requires a hardware D3D12 host and LARP_AMBIENT=0.85"]
fn indoor_spikes_and_open_sky() -> windows::core::Result<()> {
    assert_eq!(set(), Set::Estimate(0.85));
    let host = host().expect("hardware D3D12 host");
    let pass = pass().expect("ambient pipeline");
    let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let dest = D3D12_RESOURCE_STATE_COPY_DEST;
    let source = D3D12_RESOURCE_STATE_COPY_SOURCE;
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    const FULL: usize = 1280 * 720;
    const HALF: usize = FULL / 4;
    const SCENE: usize = 2 * FULL + 2 * HALF;
    const EDGE_DEPTH: usize = SCENE + FULL;
    const FP16: usize = EDGE_DEPTH + FULL;
    const FP16_WORDS: usize = 64 * 8 * 2;
    const BEFORE: usize = FP16 + FP16_WORDS;
    const STRIP: usize = 64 * 8;
    const AFTER: usize = BEFORE + STRIP;
    const MASK: usize = AFTER + STRIP;
    const SIZE: u64 = ((MASK + STRIP) * 4) as u64;
    const REPEATS: u32 = 16;
    const CENTER: usize = FULL / 2 + 640;
    let warm = (19 << 6) | (17 << 17) | (15 << 27);
    let cool = grey(18) | (8 << 22); // RGB 8, 8, 10
    let blue = (11 << 6) | (16 << 17) | (19 << 27);
    let surface = Surface::default();

    for sky in [false, true] {
        let list = host.new_list()?;
        let cmd = &list.list;
        let (upload, ptr) = host
            .upload_buffer(Pool::Diagnostics, SIZE + CELL_BYTES)
            .unwrap();
        let back = host.read_back_buffer(Pool::Diagnostics, SIZE).unwrap();
        // SAFETY: the upload mapping covers SIZE plus a zeroed history for this case.
        unsafe {
            let pixels = std::slice::from_raw_parts_mut(ptr.cast::<u32>(), SIZE as usize / 4);
            pixels[..FULL].fill(if sky { 0 } else { 0.05f32.to_bits() });
            for (i, probe) in pixels[FULL..2 * FULL].iter_mut().enumerate() {
                *probe = if i % 2 == 0 { 0 } else { u32::MAX };
            }
            pixels[2 * FULL..2 * FULL + HALF].fill(grey(12)); // Room radiance 0.125
            for chunk in pixels[2 * FULL + HALF..SCENE].chunks_exact_mut(4) {
                // A dim reflection, a severe spike, infinity, and NaN.
                chunk.copy_from_slice(&[grey(11), grey(20), grey(31), u32::MAX]);
            }
            let (scene, distances) = pixels[SCENE..].split_at_mut(FULL);
            let (distances, rgba) = distances.split_at_mut(FULL);
            let (rgba, air) = rgba.split_at_mut(FP16_WORDS);
            // Same isolated 32.0 versus 0.125 spike in half floats. Alpha
            // varies independently so an accidental overwrite is visible.
            for (i, pixel) in rgba.chunks_exact_mut(2).enumerate() {
                let value = if i == 4 * 64 + 32 { 0x5000 } else { 0x3000 };
                let alpha = if i % 2 == 0 { 0x3800 } else { 0x3c00 };
                pixel.copy_from_slice(&[value | (value << 16), value | (alpha << 16)]);
            }
            scene.fill(grey(12));
            // Exercise the neighbourhood search on a quarter of the frame.
            scene[..FULL / 4].fill(grey(18));
            distances.fill(0.05f32.to_bits());
            scene[CENTER] = grey(20); // Bright texel on flat fabric.
            scene[CENTER + 5] = grey(11);
            scene[CENTER + 8] = u32::MAX;
            scene[CENTER + 9] = grey(31);
            // Bright edge beside a far window. Without depth rejection the
            // window's pixels appear to support the isolated foreground spike.
            scene[CENTER + 12] = grey(20);
            for row in [CENTER - 1280, CENTER, CENTER + 1280] {
                distances[row + 13] = 0.0001f32.to_bits();
                scene[row + 13] = grey(20);
                scene[row + 21..=row + 25].fill(grey(18));
                scene[row + 31..=row + 35].fill(warm);
                scene[row + 41..=row + 45].fill(cool);
                scene[row + 51..=row + 55].fill(blue);
                // A bright foreground object surrounded by more distant
                // dark pixels. Wider taps should not pull in the background.
                scene[row + 61..=row + 65].fill(grey(18));
                distances[row + 61..=row + 65].fill(0.1f32.to_bits());
            }
            // A warm shaft crossing a dark silhouette. The second half
            // models light loss in thick fog and an unaffected bright sign.
            for i in 0..STRIP {
                let x = i % 64;
                air[i] = match x {
                    0..=31 => grey(10),
                    32..=47 => grey(12),
                    _ => warm,
                };
                air[i + STRIP] = match x {
                    0..=15 => grey(10),
                    32..=47 => grey(8),
                    _ => warm,
                };
                air[i + 2 * STRIP] = if x < 16 { 0 } else { 1.0f32.to_bits() };
            }
            ptr.add(SIZE as usize).write_bytes(0, CELL_BYTES as usize);
            upload.Unmap(0, None);
            cmd.ResourceBarrier(&[transition(&pass.cells, D3D12_RESOURCE_STATE_COMMON, dest)]);
            cmd.CopyBufferRegion(&pass.cells, 0, &upload, SIZE, CELL_BYTES);
            cmd.ResourceBarrier(&[transition(&pass.cells, dest, uav)]);
        }

        let texture = |format, width, height, state| -> windows::core::Result<ID3D12Resource> {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: width,
                Height: height,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let heap = D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            };
            let mut image = None;
            // SAFETY: the descriptors and output pointer survive the call.
            unsafe {
                host.device.CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    state,
                    None,
                    &mut image,
                )?
            };
            Ok(image.unwrap())
        };
        let depth = texture(DXGI_FORMAT_R32_FLOAT, 1280, 720, dest)?;
        let light = texture(LIGHT_FORMAT, 1280, 720, dest)?;
        let radiance = texture(RADIANCE_FORMAT, 640, 360, dest)?;
        let reflected = texture(RADIANCE_FORMAT, 640, 360, uav)?;
        let scene = texture(RADIANCE_FORMAT, 1280, 720, dest)?;
        let wide = texture(DXGI_FORMAT_R16G16B16A16_FLOAT, 64, 8, dest)?;
        let haze = texture(RADIANCE_FORMAT, 64, 8, dest)?;
        let mask = texture(DXGI_FORMAT_R32_FLOAT, 64, 8, dest)?;

        // All images are single-plane with 256-byte aligned rows.
        let copy = |image: &ID3D12Resource, offset: usize, to_cpu: bool| {
            let buffer = if to_cpu { &back } else { &upload };
            // SAFETY: locations borrow the live resources through the copy. Both
            // buffers have space for all of the fixtures above.
            unsafe {
                let d = image.GetDesc();
                let bytes = if d.Format == DXGI_FORMAT_R16G16B16A16_FLOAT {
                    8
                } else {
                    4
                };
                let tex = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(image),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: 0,
                    },
                };
                let layout = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: (offset * 4) as u64,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: d.Format,
                        Width: d.Width as u32,
                        Height: d.Height,
                        Depth: 1,
                        RowPitch: d.Width as u32 * bytes,
                    },
                };
                let buf = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(buffer),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: layout,
                    },
                };
                let (from, to) = if to_cpu { (&tex, &buf) } else { (&buf, &tex) };
                cmd.CopyTextureRegion(to, 0, 0, 0, from, None);
            }
        };
        copy(&depth, 0, false);
        copy(&light, FULL, false);
        copy(&radiance, 2 * FULL, false);
        let change = |image, before, after| {
            // SAFETY: the caller tracks the states of these dedicated textures.
            unsafe { cmd.ResourceBarrier(&[transition(image, before, after)]) };
        };
        change(&depth, dest, read);
        change(&light, dest, uav);
        change(&radiance, dest, uav);
        assert!(after(&list, Role::Radiance, &radiance, None));
        assert!(after(&list, Role::Resolve, &light, Some(&depth)));
        assert!(after(&list, Role::Miss, &reflected, Some(&depth)));
        change(&light, uav, source);
        change(&reflected, uav, source);
        copy(&light, FULL, true);
        copy(&reflected, 2 * FULL, true);
        // Model a screen-space hit overwriting the miss result.
        change(&reflected, source, dest);
        copy(&reflected, 2 * FULL + HALF, false);
        change(&reflected, dest, uav);
        assert!(after(&list, Role::ScreenSpace, &reflected, None));
        change(&reflected, uav, source);
        copy(&reflected, 2 * FULL + HALF, true);
        copy(&scene, SCENE, false);
        change(&scene, dest, read);
        change(&depth, read, dest);
        copy(&depth, EDGE_DEPTH, false);
        change(&depth, dest, read);
        let filtered = surface.filter(&list, 0x29, &scene, &depth, [1280, 720]);
        assert_eq!(filtered.is_some(), on());
        let mut stamps: Option<ID3D12QueryHeap> = None;
        if let Some(out) = filtered.as_ref() {
            // Report the isolated GPU cost after warm-up. There is no time
            // threshold because adapter clocks and queue load vary.
            let desc = D3D12_QUERY_HEAP_DESC {
                Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                Count: 4,
                NodeMask: 0,
            };
            // SAFETY: stamps stays alive until the fence completes. The first
            // FULL words of the readback buffer are unused by the textures.
            unsafe {
                host.device.CreateQueryHeap(&desc, &mut stamps)?;
                let heap = stamps.as_ref().unwrap();
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                for _ in 0..REPEATS {
                    surface
                        .filter(&list, 0x29, &scene, &depth, [1280, 720])
                        .unwrap();
                }
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                cmd.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
            }
            change(out, read, source);
            copy(out, SCENE, true);
            change(out, source, read);
            // Switch size and format on the same command list. The depth
            // fixture is flat in the upper left 64x8 subrectangle.
            copy(&wide, FP16, false);
            change(&wide, dest, read);
            let other = surface.filter(&list, 0x29, &wide, &depth, [64, 8]).unwrap();
            change(&other, read, source);
            copy(&other, EDGE_DEPTH, true);
            change(&other, source, read);
            copy(&haze, BEFORE, false);
            change(&haze, dest, uav);
            let snapshot = fog::Fog::begin(&list, Role::FogComposite, haze.clone()).unwrap();
            change(&haze, uav, dest);
            copy(&haze, AFTER, false);
            change(&haze, dest, uav);
            assert!(snapshot.finish(&list));
            change(&haze, uav, source);
            copy(&haze, EDGE_DEPTH + FP16_WORDS, true);
            copy(&mask, MASK, false);
            change(&mask, dest, uav);
            assert!(
                fog::Fog::begin(&list, Role::Diffusion, mask.clone())
                    .unwrap()
                    .finish(&list)
            );
            change(&mask, uav, source);
            copy(&mask, EDGE_DEPTH + FP16_WORDS + STRIP, true);
            // Reuse the full-size colour and scalar fixtures now that the
            // upscaler inputs are no longer needed. Time the two fog
            // passes including the copy, excluding the title's dispatch.
            change(&scene, read, uav);
            change(&depth, read, uav);
            let run_fog = || {
                assert!(
                    fog::Fog::begin(&list, Role::FogComposite, scene.clone())
                        .unwrap()
                        .finish(&list)
                );
                assert!(
                    fog::Fog::begin(&list, Role::Diffusion, depth.clone())
                        .unwrap()
                        .finish(&list)
                );
            };
            run_fog();
            let heap = stamps.as_ref().unwrap();
            // SAFETY: query slots 2 and 3 and bytes 16..32 are reserved
            // for this interval and read only after the fence completes.
            unsafe {
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 2);
                for _ in 0..REPEATS {
                    run_fog();
                }
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 3);
                cmd.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 2, 2, &back, 16);
            }
        }
        list.close();

        // SAFETY: resources and list outlive fence completion. Read only the
        // contiguous regions written by the copies above.
        let result = unsafe {
            let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
            host.run_own(cmd, &fence, 1)?;
            let start = Instant::now();
            while fence.GetCompletedValue() < 1 {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "ambient fence timeout"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            host.device.GetDeviceRemovedReason()?;
            let mut mapped = std::ptr::null_mut();
            back.Map(0, None, Some(&mut mapped))?;
            if stamps.is_some()
                && let Some(hz) = host.graphics_timestamp_frequency()
            {
                let ticks = std::slice::from_raw_parts(mapped.cast::<u64>(), 4);
                for (name, pair) in ["surface", "fog"].into_iter().zip(ticks.chunks_exact(2)) {
                    let ms = (pair[1] - pair[0]) as f64 * 1000.0 / hz as f64 / f64::from(REPEATS);
                    eprintln!(
                        "sky={sky} 1280x720 {name} GPU mean over {REPEATS} passes: {ms:.3} ms"
                    );
                }
            }
            let end = if filtered.is_some() {
                EDGE_DEPTH + FP16_WORDS + 2 * STRIP
            } else {
                SCENE
            };
            let data =
                std::slice::from_raw_parts(mapped.cast::<u32>().add(FULL), end - FULL).to_vec();
            back.Unmap(0, Some(&D3D12_RANGE::default()));
            data
        };
        let (diffuse, rest) = result.split_at(FULL);
        let (miss, rest) = rest.split_at(HALF);
        let (screen, cleaned) = rest.split_at(HALF);
        if filtered.is_some() {
            let (cleaned, rgba) = cleaned.split_at(FULL);
            let (rgba, air) = rgba.split_at(FP16_WORDS);
            let (haze, mask) = air.split_at(STRIP);
            let blur = f32::from_bits(mask[22]);
            eprintln!(
                "sky={sky} shaft red bits {:x} -> {:x}, diffusion 1 -> {blur}",
                warm & 2047,
                haze[22] & 2047
            );
            assert_eq!(haze[12], grey(10));
            assert_eq!(haze[56], warm);
            assert_eq!(mask[12], 0);
            if sky {
                assert_eq!(haze[22], warm);
                assert_eq!(haze[40], grey(8));
                assert_eq!(blur, 1.0);
            } else {
                assert!((grey(10)..grey(13)).contains(&haze[22]));
                assert!((grey(11)..grey(12)).contains(&haze[40]));
                assert!(blur > 0.0 && blur < 0.16);
            }
            assert_eq!(rgba.len(), FP16_WORDS);
            for (i, pixel) in rgba.chunks_exact(2).enumerate() {
                let value = if sky && i == 4 * 64 + 32 {
                    0x5000
                } else {
                    0x3000
                };
                let alpha = if i % 2 == 0 { 0x3800 } else { 0x3c00 };
                assert_eq!(pixel, &[value | (value << 16), value | (alpha << 16)]);
            }
            let p = &cleaned[CENTER..];
            eprintln!(
                "sky={sky} surface red bits: spike={:x}, edge={:x}, window={:x}, cluster={:x}, broad={:x}",
                p[0] & 2047,
                p[12] & 2047,
                p[13] & 2047,
                p[23] & 2047,
                cleaned[1280] & 2047
            );
            assert_eq!(p[0], if sky { grey(20) } else { grey(12) });
            assert_eq!(p[5], grey(11));
            assert_eq!(&p[8..10], &[0, 0]);
            assert_eq!(p[12], p[0], "the far window leaked across a depth edge");
            assert_eq!(p[13], grey(20), "the far window was darkened");
            assert_eq!(p[33], warm, "warm light was changed");
            assert_eq!(p[53], blue, "saturated blue light was changed");
            assert_eq!(p[63], cleaned[1280], "cluster repair crossed a depth edge");
            if sky {
                assert_eq!(p[43], cool);
                assert_eq!(cleaned[1280], grey(18));
                assert_eq!(p[23], grey(18));
            } else {
                assert_eq!(p[43], grey(12), "cool cluster survived");
                assert_eq!(p[23], grey(12), "5x3 highlight cluster survived");
                assert!((grey(13)..grey(14)).contains(&cleaned[1280]));
            }
        }
        let (lo, hi) = diffuse
            .iter()
            .map(|p| red_rgb9e5(*p))
            .fold((f32::MAX, 0.0f32), |(a, b), y| (a.min(y), b.max(y)));
        eprintln!(
            "sky={sky} diffuse range {lo}..{hi}, screen red bits {:x} -> {:x}",
            grey(20) & 2047,
            screen[1] & 2047
        );
        assert!(lo > 0.0 && hi < 0.30);
        if sky {
            assert!(hi > 2.0 * lo, "outdoor probe contribution was lost");
        } else {
            assert!(hi - lo < 0.002, "white probe noise survived indoors");
        }
        assert!(miss.iter().all(|p| *p > 0 && *p < grey(12)));
        for rgba in screen.chunks_exact(4) {
            assert_eq!(rgba[0], grey(11));
            if sky {
                assert_eq!(rgba[1], grey(20));
            } else {
                assert!((grey(12)..=grey(13)).contains(&rgba[1]));
            }
            assert_eq!(&rgba[2..], &[0, 0]);
        }
    }
    Ok(())
}
