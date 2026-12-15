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
    const SIZE: u64 = ((2 * FULL + 2 * HALF) * 4) as u64;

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
            for chunk in pixels[2 * FULL + HALF..].chunks_exact_mut(4) {
                // A dim reflection, a severe spike, infinity, and NaN.
                chunk.copy_from_slice(&[grey(11), grey(20), grey(31), u32::MAX]);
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

        // All images are single-plane 32-bit texels with 256-byte aligned rows.
        let copy = |image: &ID3D12Resource, offset: usize, to_cpu: bool| {
            let buffer = if to_cpu { &back } else { &upload };
            // SAFETY: locations borrow the live resources through the copy. Both
            // buffers have space for two full-size and two half-size images.
            unsafe {
                let d = image.GetDesc();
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
                        RowPitch: d.Width as u32 * 4,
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
        list.close();

        // SAFETY: resources and list outlive fence completion. Read only the
        // contiguous regions written by the three copies above.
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
            let data = std::slice::from_raw_parts(mapped.cast::<u32>().add(FULL), FULL + 2 * HALF)
                .to_vec();
            back.Unmap(0, Some(&D3D12_RANGE::default()));
            data
        };
        let (diffuse, rest) = result.split_at(FULL);
        let (miss, screen) = rest.split_at(HALF);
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
