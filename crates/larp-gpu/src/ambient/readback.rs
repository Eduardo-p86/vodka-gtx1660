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
#[ignore = "requires a hardware D3D12 host and LARP_AMBIENT=1.05"]
fn indoor_spikes_and_open_sky() -> windows::core::Result<()> {
    assert_eq!(set(), Set::Estimate(1.05));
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
    const TRANSITION: usize = EDGE_DEPTH + FP16_WORDS + 7 * STRIP;
    const SIZE: u64 = ((TRANSITION + FULL + STRIP) * 4) as u64;
    const REPEATS: u32 = 16;
    const CENTER: usize = FULL / 2 + 640;
    const FLOOR: usize = 450 * 1280 + 800;
    const FABRIC: usize = 500 * 1280 + 400;
    const THRESHOLD: usize = 560 * 1280 + 320;
    const DISPLAY: usize = 620 * 1280 + 800;
    const SHEET: usize = 620 * 1280 + 180;
    const GRAIN: usize = 600 * 1280 + 500;
    let warm = (19 << 6) | (17 << 17) | (15 << 27);
    let cool = grey(18) | (8 << 22); // RGB 8, 8, 10
    let blue = (11 << 6) | (16 << 17) | (19 << 27);
    let glass_tint = (19 << 6) | (19 << 17) | (32 << 11) | (20 << 27);
    let surface = Surface::default();

    #[derive(Clone, Copy, Debug)]
    enum Yard {
        Scattered,
        Clustered,
        Distant,
        Handheld,
    }
    let yards = [Yard::Scattered, Yard::Clustered, Yard::Distant, Yard::Handheld];
    for ((sky, backlit, opening, road), yard) in [
        (false, false, false, false),
        (true, false, false, false),
        (false, true, false, false),
        (false, true, true, false),
        (true, false, true, false),
        (true, true, false, false),
        (true, false, false, true),
        (false, false, false, true),
    ].into_iter().map(|scene| (scene, None))
        .chain(yards.map(|test| ((false, false, false, false), Some(test))))
    {
        let porch = sky && backlit;
        eprintln!("scene sky={sky}, backlit={backlit}, opening={opening}, road={road}");
        let list = host.new_list()?;
        let cmd = &list.list;
        let (upload, ptr) = host
            .upload_buffer(Pool::Diagnostics, SIZE + CELL_BYTES + 16)
            .unwrap();
        let back = host.read_back_buffer(Pool::Diagnostics, SIZE).unwrap();
        // SAFETY: the upload mapping covers SIZE plus a zeroed history for this case.
        unsafe {
            let pixels = std::slice::from_raw_parts_mut(ptr.cast::<u32>(), SIZE as usize / 4);
            pixels[..FULL].fill(if sky && !opening {
                0
            } else {
                0.05f32.to_bits()
            });
            if opening {
                // Identical weighted sky share (26%) in two scenes. A
                // doorway under a ceiling, then a clear view over the roof.
                let top = if sky { 0 } else { 120 };
                for y in top..top + 200 {
                    pixels[y * 1280 + 240..y * 1280 + 1040].fill(0);
                }
            }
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
                let value = match i {
                    288 | 290 => 0x5000, // Spike and distant white, both 32.
                    289 => 0x4800,       // Distant daylight at 8.
                    _ => 0x3000,
                };
                let alpha = if i % 2 == 0 { 0x3800 } else { 0x3c00 };
                pixel.copy_from_slice(&[value | (value << 16), value | (alpha << 16)]);
            }
            scene.fill(grey(12));
            // Exercise the neighbourhood search on a quarter of the frame.
            scene[..FULL / 4].fill(grey(18));
            distances.fill(0.05f32.to_bits());
            distances[4 * 1280 + 33..=4 * 1280 + 34].fill(0);
            scene[CENTER] = grey(20); // Bright texel on flat fabric.
            scene[CENTER + 5] = grey(11);
            // One-pixel coloured glyphs on a nearby display are not white glare.
            scene[CENTER + 112] = warm;
            scene[CENTER + 128] = blue;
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
            // Several stops of daylight, sky at zero depth and coloured
            // sources seen through a window. Keep a black and a dim texel.
            scene[CENTER + 72..CENTER + 80].copy_from_slice(&[
                grey(14),
                grey(18),
                grey(20),
                grey(20),
                warm,
                blue,
                grey(10),
                0,
            ]);
            distances[CENTER + 72..CENTER + 78].fill(0.0001f32.to_bits());
            distances[CENTER + 75] = 0;
            // Cool daylight (16, 24, 32) beside a saturated blue sign.
            scene[CENTER + 84] = glass_tint;
            distances[CENTER + 84] = 0;
            // Oblique floor depth gradient (+3.5% depth per row) with a 3x3
            // bright reflection cluster that must still match depth vertically.
            for dy in -6isize..=6 {
                let row = ((450isize + dy) as usize) * 1280;
                let z = (0.05f32 + (dy as f32) * 0.00175).to_bits();
                distances[row + 794..=row + 806].fill(z);
                if (-1..=1).contains(&dy) {
                    scene[row + 799..=row + 801].fill(grey(18));
                }
            }
            if backlit && opening {
                // Broad doorway with glass at ten metres.
                for y in 225..405 {
                    let left = y * 1280 + 160;
                    scene[left..left + 320].fill(grey(20));
                    distances[left..left + 320].fill(0.01f32.to_bits());
                }
            } else if backlit {
                // Small clerestory or open horizon under a nearby awning.
                let (top, width) = if porch { (225, 960) } else { (45, 120) };
                for y in top..top + 90 {
                    let left = y * 1280 + 160;
                    scene[left..left + width].fill(grey(20));
                    distances[left..left + width].fill(0);
                }
            }
            // A broad reflection on fabric, larger than both of the original
            // sampling rings. The supporting fabric lies at the same depth.
            for y in 482..=518 {
                let row = y * 1280;
                distances[row + 370..=row + 430].fill(0.016f32.to_bits());
                if (493..=507).contains(&y) {
                    scene[row + 392..=row + 408].fill(cool);
                }
            }
            // Broken, short streaks in a dim floor. The 3x3 neighbourhood
            // supports the streaks, but the rest of this plane is in shadow.
            for y in 540..=580 {
                let row = y * 1280;
                let d = 0.011 + (y as f32 - 560.0) * 0.00022;
                distances[row + 285..=row + 355].fill(d.to_bits());
                scene[row + 285..=row + 355].fill(grey(10));
            }
            scene[THRESHOLD - 1..=THRESHOLD + 1].fill(grey(13));
            // Ordinary wood grain with alternating values must keep its contrast.
            for x in 0..48 {
                scene[GRAIN + x] = grey(11 + (x % 2) as u32);
            }
            // Near display text and a reflection wider than both repair rings.
            for y in 600..=640 {
                let row = y * 1280;
                distances[row + 760..row + 840].fill(0.25f32.to_bits());
                distances[row + 140..row + 220].fill(0.016f32.to_bits());
                scene[row + 140..row + 220].fill(grey(20));
            }
            scene[DISPLAY] = grey(18);
            scene[DISPLAY + 1] = grey(10);
            if road {
                // Sunlit geometry below an open horizon. The same shadow
                // value at three depths should change only in the foreground.
                if sky {
                    distances[..100 * 1280].fill(0);
                } else {
                    // Looking down under a canopy. A quarter of the view
                    // is shaded pavement, with no sky along the top edge.
                    scene[180 * 1280..350 * 1280].fill(grey(8));
                    distances[180 * 1280..350 * 1280].fill(0.018f32.to_bits());
                    // Warm foreground material, distinct from neon.
                    scene[CENTER + 187] = (19 << 6) | (18 << 17) | (18 << 27);
                }
                scene[CENTER + 180..CENTER + 184]
                    .copy_from_slice(&[grey(8), grey(9), grey(9), grey(9)]);
                distances[CENTER + 180] = 0;
                distances[CENTER + 181] = 0.001f32.to_bits();
                distances[CENTER + 183] = 0.02f32.to_bits();
            }
            if let Some(test) = yard {
                // Shadow occupies the median itself. Keep the same number of
                // bright samples and change only their spread or their depth.
                eprintln!("yard={test:?}");
                let leaf_z = match test {
                    Yard::Distant => 0.001f32,
                    Yard::Handheld => 0.25,
                    _ => 0.012,
                };
                let lit = |x: usize, y: usize, w: usize, h: usize| {
                    if matches!(test, Yard::Clustered) {
                        x < w / 4 && y < h / 4
                    } else {
                        x % (w / 2) < w / 32
                    }
                };
                let leaves = (11 << 6) | (12 << 17) | (10 << 27);
                let subject = (13 << 6) | (12 << 17) | (11 << 27);
                scene.fill(grey(8));
                distances.fill(0.012f32.to_bits());
                for y in 0..720 {
                    for x in 0..1280 {
                        let i = y * 1280 + x;
                        if lit(x, y, 1280, 720) {
                            scene[i] = leaves;
                            distances[i] = leaf_z.to_bits();
                        } else if (400..560).contains(&x) {
                            scene[i] = subject;
                            distances[i] = 0.05f32.to_bits();
                        }
                    }
                }
                // A dark car at two metres, a hull at about fifteen metres,
                // pavement, unlit black, horizon, phone and warm foreground.
                for (i, (color, z)) in [
                    (grey(7), 0.05f32), (grey(7), 0.0065), (grey(8), 0.016),
                    (0, 0.01), (grey(7), 0.001), (grey(7), 0.25),
                    (subject, 0.05), (grey(9), 0.016), (grey(7), 0.004),
                ].into_iter().enumerate() {
                    scene[CENTER + 128 + i] = color;
                    distances[CENTER + 128 + i] = z.to_bits();
                }
                // The 64x8 RGBA16F readback uses the same depth texture's
                // top-left rectangle. This is the gameplay colour format.
                for (i, pixel) in rgba.chunks_exact_mut(2).enumerate() {
                    let (x, y) = (i % 64, i / 64);
                    let at = y * 1280 + x;
                    let (rg, b, z) = if lit(x, y, 64, 8) {
                        (0x3000_2c00, 0x2800, leaf_z)
                    } else if (20..28).contains(&x) {
                        (0x3000_3400, 0x2c00, 0.05)
                    } else if x == 18 {
                        (0x1c00_1c00, 0x1c00, 0.0065)
                    } else {
                        (0x2000_2000, 0x2000, 0.012)
                    };
                    distances[at] = z.to_bits();
                    pixel[0] = rg;
                    pixel[1] = b | (0x3800 << 16);
                }
            }
            // A warm shaft crossing a dark silhouette. The second half
            // models light loss in thick fog and an unaffected bright sign.
            for i in 0..STRIP {
                let x = i % 64;
                air[i] = match x {
                    0 => 0,
                    1..=31 => grey(10),
                    32..=47 => grey(12),
                    _ => warm,
                };
                air[i + STRIP] = match x {
                    0 => 0,
                    1..=15 => grey(10),
                    32..=47 => grey(8),
                    _ => warm,
                };
                air[i + 2 * STRIP] = if x < 16 { 0 } else { 1.0f32.to_bits() };
            }
            ptr.add(SIZE as usize).write_bytes(0, CELL_BYTES as usize);
            // Simulate a reused allocation on the first dispatch. These
            // plausible values are too close to trigger the exposure cut.
            if !sky && !opening && !backlit {
                for i in 0..=CELLS {
                    ptr.add((SIZE + i * 16) as usize)
                        .cast::<[f32; 4]>()
                        .write_unaligned([0.18, 0.23, 0.29, 1.0]);
                }
            }
            // Turn from full daylight toward a closed room. The first indoor
            // frame must not inherit noise from outdoor probes.
            if backlit && !opening && !sky {
                // Populate the actual radiance history as well as the sky flag.
                // A cold exterior precedes a neutral 0.125 interior. Both
                // per-cell lighting and the global reflection mean carry history.
                for i in 0..=CELLS {
                    ptr.add((SIZE + i * 16) as usize)
                        .cast::<[f32; 4]>()
                        .write_unaligned([1.0, 1.5, 2.25, 1.0]);
                }
                ptr.add((SIZE + (3 * CELLS + 1) * 16) as usize)
                    .cast::<[f32; 4]>()
                    .write_unaligned([1.0, 1.0, 1.45, 1.0]);
            }
            // A partially open view, e.g. recent sky history while entering a bar.
            ptr.add((SIZE + CELL_BYTES) as usize)
                .cast::<[f32; 4]>()
                .write_unaligned([0.50, 0.14, 0.125, 1.0]);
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
                Count: 10,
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
            // Reuse the upper left depth rectangle for a second HDR format.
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
            // Replay the later blend over the corrected image, once per
            // layout. Preserve pixels outside its tiles and lit signs.
            for (index, role) in [Role::Scatter, Role::ScatterIndirect, Role::AlphaOit]
                .into_iter()
                .enumerate()
            {
                change(&haze, source, uav);
                let snapshot = fog::Fog::begin(&list, role, haze.clone()).unwrap();
                change(&haze, uav, dest);
                copy(&haze, AFTER, false);
                change(&haze, dest, uav);
                assert!(snapshot.finish(&list));
                change(&haze, uav, source);
                copy(&haze, EDGE_DEPTH + FP16_WORDS + (3 + index) * STRIP, true);
            }
            // Exercise per-cell air depth and the alpha sky-probe fallback separately.
            change(&haze, source, dest);
            copy(&haze, BEFORE, false);
            change(&haze, dest, uav);
            assert!(after(&list, Role::Air, &haze, None));
            change(&haze, uav, source);
            copy(&haze, EDGE_DEPTH + FP16_WORDS + 2 * STRIP, true);
            change(&haze, source, dest);
            copy(&haze, BEFORE, false);
            change(&haze, dest, uav);
            assert!(after(&list, Role::AlphaSky, &haze, None));
            change(&haze, uav, source);
            copy(&haze, EDGE_DEPTH + FP16_WORDS + 6 * STRIP, true);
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
            // Both colour results have already been saved. Reuse their
            // resources to time the production lighting dispatches.
            change(&light, source, uav);
            change(&reflected, source, uav);
            change(&depth, uav, dest);
            copy(&depth, 0, false);
            change(&depth, dest, read);
            // SAFETY: the list and the heap stay live until fence completion.
            unsafe {
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 4);
                for _ in 0..REPEATS {
                    assert!(after(&list, Role::Radiance, &radiance, None));
                    assert!(after(&list, Role::Resolve, &light, Some(&depth)));
                }
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 5);
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 6);
                for _ in 0..REPEATS {
                    assert!(after(&list, Role::Miss, &reflected, Some(&depth)));
                    assert!(after(&list, Role::ScreenSpace, &reflected, None));
                }
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 7);
                cmd.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 4, 4, &back, 32);
                // An empty indirect tile list still incurs a snapshot
                // and a comparison. Keep this cost separate from fog.
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 8);
                for _ in 0..REPEATS {
                    let snapshot =
                        fog::Fog::begin(&list, Role::ScatterIndirect, scene.clone()).unwrap();
                    assert!(snapshot.finish(&list));
                }
                cmd.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 9);
                cmd.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 8, 2, &back, 64);
            }
            if (backlit && opening) || (road && sky) {
                // Repeat the doorway and open road with partial indoor history.
                // SAFETY: the extra float4 is in the upload allocation above.
                change(&pass.cells, uav, dest);
                unsafe {
                    cmd.CopyBufferRegion(
                        &pass.cells,
                        (3 * CELLS + 1) * 16,
                        &upload,
                        SIZE + CELL_BYTES,
                        16,
                    );
                }
                change(&pass.cells, dest, uav);
                change(&scene, uav, dest);
                copy(&scene, SCENE, false);
                change(&scene, dest, read);
                change(&depth, read, dest);
                copy(&depth, EDGE_DEPTH, false);
                change(&depth, dest, read);
                let mixed = surface
                    .filter(&list, 0x29, &scene, &depth, [1280, 720])
                    .unwrap();
                change(&mixed, read, source);
                copy(&mixed, TRANSITION, true);
                change(&mixed, source, read);
                // The same doorway history must not feed the full-strength
                // light shaft back into shaded pixels on a late fog blend.
                change(&haze, source, dest);
                copy(&haze, BEFORE, false);
                change(&haze, dest, uav);
                let snapshot = fog::Fog::begin(&list, Role::ScatterIndirect, haze.clone()).unwrap();
                change(&haze, uav, dest);
                copy(&haze, AFTER, false);
                change(&haze, dest, uav);
                assert!(snapshot.finish(&list));
                change(&haze, uav, source);
                copy(&haze, TRANSITION + FULL, true);
            }
        }
        list.close();

        // SAFETY: resources and list outlive fence completion. Read only the
        // contiguous regions written by the copies above.
        let (result, transition_pixels) = unsafe {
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
                let ticks = std::slice::from_raw_parts(mapped.cast::<u64>(), 10);
                for (name, pair) in ["surface", "fog", "ambient", "reflections", "scatter-empty"]
                    .into_iter()
                    .zip(ticks.chunks_exact(2))
                {
                    let ms = (pair[1] - pair[0]) as f64 * 1000.0 / hz as f64 / f64::from(REPEATS);
                    eprintln!(
                        "sky={sky} 1280x720 {name} GPU mean over {REPEATS} passes: {ms:.3} ms"
                    );
                }
            }
            let end = if filtered.is_some() {
                EDGE_DEPTH + FP16_WORDS + 7 * STRIP
            } else {
                SCENE
            };
            let data =
                std::slice::from_raw_parts(mapped.cast::<u32>().add(FULL), end - FULL).to_vec();
            let mixed = if filtered.is_some() && ((backlit && opening) || (road && sky)) {
                std::slice::from_raw_parts(mapped.cast::<u32>().add(TRANSITION), FULL + STRIP)
                    .to_vec()
            } else {
                Vec::new()
            };
            back.Unmap(0, Some(&D3D12_RANGE::default()));
            (data, mixed)
        };
        let (diffuse, rest) = result.split_at(FULL);
        let (miss, rest) = rest.split_at(HALF);
        let (screen, cleaned) = rest.split_at(HALF);
        if let Some(test) = yard {
            let p = &cleaned[CENTER + 128..];
            let fp = &cleaned[FULL..FULL + FP16_WORDS];
            let road = fp[2 * (7 * 64 + 16)] & 0xffff;
            let hull = fp[2 * (7 * 64 + 18)] & 0xffff;
            eprintln!("yard={test:?} car={}, hull={}, road={}, fp16={hull:#x}/{road:#x}",
                      p[0] & 2047, p[1] & 2047, p[2] & 2047);
            assert_eq!(p[3], 0, "black lifted");
            assert_eq!(p[4], grey(7), "horizon changed");
            assert_eq!(p[5], grey(7), "handheld contrast changed");
            assert_eq!(p[6], (13 << 6) | (12 << 17) | (11 << 27), "foreground changed");
            assert!(fp.chunks_exact(2).all(|px| px[1] >> 16 == 0x3800));
            assert_eq!(fp[2 * (7 * 64 + 22)], 0x3000_3400);
            if matches!(test, Yard::Scattered) {
                assert_eq!(p[0], p[1]);
                assert!(grey(8) < p[0] && p[0] < grey(9));
                assert!(grey(9) < p[2] && p[2] < p[7] && p[7] < grey(10));
                assert!(p[4] < p[8] && p[8] < p[1], "missing distance fade");
                assert!((0x2001..0x2400).contains(&hull));
                assert!((0x2401..0x2800).contains(&road));
            } else {
                assert_eq!(&p[..3], &[grey(7), grey(7), grey(8)]);
                assert_eq!((hull, road), (0x1c00, 0x2000));
            }
            continue;
        }
        // The canopy uses a different depth field and luminance distribution.
        // Check the surface pass separately from the indoor fog calibration.
        if road && !sky {
            assert!(filtered.is_some(), "missing covered road surface");
            let p = &cleaned[CENTER..];
            eprintln!("middle={:x}, hot={:x}", p[160] & 2047, p[187] & 2047);
            eprintln!(
                "covered road red bits={:x}, {:x}, {:x}",
                p[182] & 2047, p[78] & 2047, p[5] & 2047
            );
            assert_eq!(p[180], grey(8), "dark sky changed under cover");
            assert_eq!(p[181], grey(9), "distant surface changed under cover");
            assert_eq!(p[182], p[183], "unequal shadow recovery on the road");
            assert!(p[182] > grey(10) && p[182] < p[78]);
            assert!(p[78] > grey(11) && p[78] < p[5] && p[5] < p[160]);
            assert!(p[160] < grey(13), "excessive lift on the road");
            assert!((p[187] & 2047) < 19 << 6, "hot foreground unchanged");
            assert!((p[187] & 2047) > 16 << 6, "warm subject crushed");
            assert_eq!(p[79], 0, "black level changed");
            assert_eq!(cleaned[DISPLAY], grey(18), "a near white glyph was erased");
            assert_eq!(cleaned[DISPLAY + 1], grey(10), "the display lost dark contrast");
            for x in 0..48 {
                let expected = if x % 2 == 0 { p[5] } else { p[160] };
                assert_eq!(cleaned[GRAIN + x], expected);
            }
            continue;
        }
        if filtered.is_some() {
            let (cleaned, rgba) = cleaned.split_at(FULL);
            let (rgba, air) = rgba.split_at(FP16_WORDS);
            let (haze, mask) = air.split_at(STRIP);
            let (mask, scattering) = mask.split_at(STRIP);
            let (scattering, late) = scattering.split_at(STRIP);
            let (late, alpha_sky) = late.split_at(3 * STRIP);
            for pass in late.chunks_exact(STRIP) {
                assert_eq!(pass[0], 0);
                assert_eq!(pass[12], grey(10));
                assert_eq!(pass[56], warm);
                if sky {
                    assert_eq!(pass[22], warm);
                } else {
                    assert!(
                        (grey(10)..grey(13)).contains(&pass[22]),
                        "late glare returned"
                    );
                }
            }
            assert_eq!(scattering[0], 0);
            assert_eq!(alpha_sky[0], 0);
            if sky {
                assert_eq!(scattering[40], grey(12));
                assert_eq!(alpha_sky[40], grey(12));
            } else {
                // 2 m from the camera gives a cap near 0.0044. A missing
                // depth weight or the unscaled outdoor cap falls outside it.
                assert!((grey(7)..grey(8)).contains(&scattering[40]));
                assert!(
                    alpha_sky[40] < grey(10),
                    "indoor alpha sky fallback stayed bright"
                );
            }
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
                let value = match i {
                    288 | 290 if sky => 0x5000,
                    289 if sky => 0x4800,
                    289 | 290 => {
                        let v = pixel[0] & 0xffff;
                        // FP16 white at 8 and 32. The 64x8 fixture has
                        // median 0.125 and no broad backlight. Its shoulder
                        // starts at 4x the median and spans another 3x.
                        let over = if i == 289 { 8.0_f32 } else { 32.0 } - 0.5;
                        let limit = 0.5 + over * 0.375 / (0.375 + over);
                        let expected = 0x3800 + ((limit - 0.5) * 2048.0).round() as u32;
                        assert!(v.abs_diff(expected) <= 1, "white {i}: {v:#x} vs {expected:#x}");
                        if i == 290 {
                            assert!(v > rgba[289 * 2] & 0xffff);
                        }
                        v
                    }
                    _ => 0x3000,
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
            let open = sky && !porch;
            assert_eq!(p[0], if open { grey(20) } else { grey(12) });
            if backlit && !sky {
                eprintln!(
                    "foreground red bits={:x}, distant white={:x}",
                    p[78] & 2047,
                    p[74] & 2047
                );
                assert!((grey(11) + 1..grey(12)).contains(&p[5]));
                assert!(
                    (grey(11)..grey(12)).contains(&p[78]),
                    "dark subject stayed below half the room median"
                );
                assert_eq!(p[160], grey(12), "midtones changed");
            } else if road {
                eprintln!(
                    "road red bits={:x}, {:x}, {:x}",
                    p[182] & 2047, p[78] & 2047, p[5] & 2047
                );
                let mixed = &transition_pixels[CENTER..];
                assert_eq!(mixed[74], grey(20), "indoor history darkened the horizon");
                assert_eq!(mixed[78], p[78], "indoor history altered the road");
                assert_eq!(p[180], grey(8), "dark sky changed");
                assert_eq!(p[181], grey(9), "distant terrain changed");
                assert_eq!(p[182], p[183], "different lift on adjacent road depths");
                assert!(p[182] > grey(10) && p[182] < grey(11));
                assert!(p[78] > grey(11) && p[78] < p[5] && p[5] < grey(12));
                assert_eq!(p[160], grey(12), "road midtones changed");
            } else {
                assert_eq!(p[5], grey(11));
                assert_eq!(p[78], grey(10));
            }
            assert_eq!(p[79], 0, "black level changed");
            assert_eq!(&p[8..10], &[0, 0]);
            assert_eq!(p[12], p[0], "the far window leaked across a depth edge");
            assert_eq!(p[72], grey(14), "moderate daylight was changed");
            assert_eq!(p[13], p[74], "window changed at a depth edge");
            assert_eq!(p[75], p[74], "zero-depth sky left a seam");
            if backlit && !sky {
                assert!(
                    p[78] & 2047 > (grey(10) & 2047) + 30,
                    "backlit subject too dark"
                );
                assert!(p[74] < grey(15), "window exceeds 8x room brightness");
            }
            assert_eq!(p[76], warm);
            assert_eq!(p[77], blue);
            if sky {
                assert_eq!(p[84], glass_tint);
            } else if backlit {
                // A slight colour cast should not double the allowed glare.
                let pane_green = (p[84] >> 11) & 2047;
                eprintln!("cool window green={pane_green:#x}");
                assert!(pane_green < 15 << 6, "tinted glass retained excessive HDR");
                assert!((p[84] & 2047) < pane_green, "lost the tint");
            }
            if sky {
                assert_eq!(p[73], grey(18));
                assert_eq!(p[74], grey(20));
            } else {
                assert!(
                    p[72] < p[73] && p[73] < p[74] && p[74] < grey(16),
                    "lost contrast or excessive daylight through the window"
                );
            }
            assert_eq!(p[112], warm, "one-pixel amber glyph disappeared");
            assert_eq!(p[128], blue, "one-pixel blue glyph disappeared");
            assert_eq!(p[33], warm, "warm light was changed");
            assert_eq!(p[53], blue, "saturated blue light was changed");
            assert_eq!(p[63], cleaned[1280], "cluster repair crossed a depth edge");
            if open {
                assert_eq!(p[43], cool);
                assert_eq!(cleaned[1280], grey(18));
                assert_eq!(p[23], grey(18));
            } else {
                assert_eq!(p[43], grey(12), "cool cluster survived");
                assert_eq!(p[23], grey(12), "5x3 highlight cluster survived");
                assert!((grey(13)..grey(14)).contains(&cleaned[1280]));
            }
            assert_eq!(
                cleaned[FLOOR],
                if open { grey(18) } else { grey(12) },
                "oblique floor cluster survived indoors"
            );
            assert_eq!(cleaned[DISPLAY], grey(18), "a near white glyph was erased");
            assert_eq!(cleaned[DISPLAY + 1], grey(10), "the display lost dark contrast");
            if open {
                assert_eq!(cleaned[SHEET], grey(20));
            } else if !porch {
                assert!(cleaned[SHEET] < grey(14), "wide white patch exceeded four times the room median");
            }
            let fabric = cleaned[FABRIC] & 2047;
            let floor = cleaned[THRESHOLD] & 2047;
            eprintln!("fabric={fabric:#x}, threshold={floor:#x}");
            if open {
                assert_eq!(cleaned[FABRIC], cool);
                assert_eq!(cleaned[THRESHOLD], grey(13));
            } else {
                assert!(fabric <= 13 << 6, "wide fabric reflection survived");
                assert!(floor < 12 << 6, "bright floor streak survived");
            }
            if !backlit {
                for x in 0..48 {
                    let expected = if road && x % 2 == 0 {
                        p[5]
                    } else {
                        grey(11 + (x % 2) as u32)
                    };
                    assert_eq!(cleaned[GRAIN + x], expected);
                }
            }
            if backlit && opening && !sky {
                let glass = cleaned[300 * 1280 + 320];
                assert!(
                    glass > grey(14) && glass < grey(16),
                    "glass doorway window daylight not compressed into detail range: {glass:#x}"
                );
                let mixed = &transition_pixels;
                let pane = mixed[300 * 1280 + 320];
                assert!((mixed[FABRIC] & 2047) < 14 << 6, "doorway blend restored fabric glare");
                let far = mixed[CENTER + 74];
                eprintln!(
                    "partial doorway red bits: glass={:x}, sky={:x}",
                    pane & 2047,
                    far & 2047
                );
                assert!((grey(14)..grey(16)).contains(&far));
                assert!(
                    (grey(14)..grey(16)).contains(&pane),
                    "glass reintroduced raw HDR"
                );
                assert_eq!(mixed[CENTER + 76], warm);
                assert_eq!(mixed[CENTER + 77], blue);
                assert_eq!(mixed[CENTER + 79], 0);
                let mist = &mixed[FULL..];
                eprintln!("partial doorway shaft red bits={:x}", mist[22] & 2047);
                assert!(
                    (grey(10)..grey(13)).contains(&mist[22]),
                    "late fog restored the light shaft"
                );
                assert_eq!(mist[0], 0);
                assert_eq!(mist[12], grey(10));
                assert_eq!(mist[56], warm);
            }
        }
        if !opening && !sky {
            let p = diffuse[CENTER];
            let rgb = [0, 9, 18].map(|shift| {
                ((p >> shift) & 511u32) as f32 * 2.0f32.powi((p >> 27) as i32 - 24)
            });
            eprintln!("indoor frame, previous daylight={backlit} {rgb:?}");
            assert!(rgb.iter().all(|&v| (v - 0.125 * SHARE).abs() < 0.003),
                "stale light survived in the room {rgb:?}");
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
        assert!(
            lo > 0.0 && hi < 0.125 * SHARE * 2.5 + 0.01,
            "diffuse estimate exceeded its probe ceiling"
        );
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
