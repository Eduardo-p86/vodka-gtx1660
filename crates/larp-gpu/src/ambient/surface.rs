//! Reject bright outliers on nearby geometry before XeSS or FSR can spread
//! them over several frames. The title keeps its unmodified HDR texture.

use super::{CELLS, Set, depth_read, host, pass, set};
use crate::host::{HostList, transition};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

static RESOLVED: AtomicU64 = AtomicU64::new(u64::MAX);

pub(super) fn note_resolve() {
    RESOLVED.store(crate::frame::current(), Relaxed);
}

fn fresh(frame: u64, resolved: u64) -> bool {
    frame.checked_sub(resolved).is_some_and(|age| age <= 1)
}

pub(super) fn recent() -> bool {
    fresh(crate::frame::current(), RESOLVED.load(Relaxed))
}

fn active(flags: u32, frame: u64, resolved: u64) -> bool {
    // FidelityFX HDR and inverted depth. Do not reuse stale room lighting
    // when the title stops resolving the world, e.g. in a menu.
    const REQUIRED: u32 = 1 | (1 << 3);
    flags & REQUIRED == REQUIRED && fresh(frame, resolved)
}

fn formats(
    color: &D3D12_RESOURCE_DESC,
    depth: &D3D12_RESOURCE_DESC,
    size: [u32; 2],
) -> Option<(DXGI_FORMAT, DXGI_FORMAT)> {
    let plain = |d: &D3D12_RESOURCE_DESC| {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
            && d.DepthOrArraySize == 1
            && d.SampleDesc.Count == 1
            && !d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
            && d.Width >= u64::from(size[0])
            && d.Height >= size[1]
    };
    if size.contains(&0) || !plain(color) || !plain(depth) {
        return None;
    }
    let rgb = match color.Format {
        DXGI_FORMAT_R11G11B10_FLOAT => DXGI_FORMAT_R11G11B10_FLOAT,
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS => {
            DXGI_FORMAT_R16G16B16A16_FLOAT
        }
        _ => return None,
    };
    Some((rgb, depth_read(depth.Format)?))
}

struct Pipeline {
    root: ID3D12RootSignature,
    measure: ID3D12PipelineState,
    pso: ID3D12PipelineState,
}

fn shader(entry: windows::core::PCSTR) -> windows::core::Result<Vec<u8>> {
    let source = format!(
        "#define ROOM_INDEX {}\n{}",
        3 * CELLS + 1,
        include_str!("surface.hlsl")
    );
    crate::host::compile(&source, entry, s!("cs_5_1"))
}

impl Pipeline {
    fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        let code = shader(s!("main"))?;
        let meter = shader(s!("measure"))?;
        // SAFETY: code contains the signature and stays alive through PSO creation.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
            let make = |code: &[u8]| {
                device.CreateComputePipelineState::<ID3D12PipelineState>(
                    &D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE {
                            pShaderBytecode: code.as_ptr().cast(),
                            BytecodeLength: code.len(),
                        },
                        ..Default::default()
                    },
                )
            };
            let pso = make(&code)?;
            let measure = make(&meter)?;
            Ok(Self { root, measure, pso })
        }
    }
}

/// One scratch picture per upscaler context and queue. Every use starts
/// and ends in compute-read state. The list retains replaced textures.
#[derive(Default)]
pub(crate) struct Surface {
    pipeline: OnceLock<Option<Pipeline>>,
    scratch: Scratch,
}

#[derive(Default)]
pub(super) struct Scratch {
    scratch: Mutex<[Option<ID3D12Resource>; 2]>,
}

const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hdr_reversed_depth_with_recent_scene_lighting() {
        assert!(active(0x29, 17, 17));
        assert!(active(0x29, 17, 16));
        assert!(!active(0x29, 17, 14));
        assert!(!active(0x29, 0, u64::MAX));
        assert!(!active(0x28, 17, 17));
        assert!(!active(0x21, 17, 17));
    }

    #[test]
    fn reject_invalid_upscaler_inputs() {
        let mut color = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1280,
            Height: 720,
            DepthOrArraySize: 1,
            Format: DXGI_FORMAT_R11G11B10_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        let depth = D3D12_RESOURCE_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ..color
        };
        assert!(formats(&color, &depth, [1280, 720]).is_some());
        assert!(formats(&color, &color, [1280, 720]).is_none());
        assert!(formats(&color, &depth, [1280, 721]).is_none());
        assert!(formats(&color, &depth, [0, 720]).is_none());
        color.Format = DXGI_FORMAT_R16G16B16A16_TYPELESS;
        assert_eq!(
            formats(&color, &depth, [960, 540]),
            Some((DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32_FLOAT))
        );
        color.Flags = D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE;
        assert!(formats(&color, &depth, [960, 540]).is_none());
    }

    #[test]
    fn surface_shader_compiles() {
        shader(s!("measure")).expect("current HDR exposure");
        shader(s!("main")).expect("HDR surface shader");
    }
}

impl Scratch {
    pub(super) fn target(
        &self,
        device: &ID3D12Device,
        compute: bool,
        format: DXGI_FORMAT,
        [width, height]: [u32; 2],
    ) -> Option<ID3D12Resource> {
        let mut targets = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
        let slot = &mut targets[usize::from(compute)];
        if let Some(old) = slot.as_ref() {
            // SAFETY: the slot owns the texture.
            let d = unsafe { old.GetDesc() };
            if (d.Width, d.Height, d.Format) == (u64::from(width), height, format) {
                return Some(old.clone());
            }
        }
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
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
        let mut output = None;
        // SAFETY: plain texture creation with a live out pointer.
        unsafe {
            device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    READ,
                    None,
                    &mut output,
                )
                .ok()?;
        }
        let output: ID3D12Resource = output?;
        crate::hostmem::committed(crate::hostmem::Pool::Textures, &heap, &output);
        *slot = Some(output.clone());
        Some(output)
    }
}

impl Surface {
    /// Both inputs are already readable by compute. The upscaler sets its
    /// own bindings next and its caller invalidates the host state afterwards.
    pub(crate) fn filter(
        &self,
        list: &HostList,
        flags: u32,
        color: &ID3D12Resource,
        depth: &ID3D12Resource,
        size: [u32; 2],
    ) -> Option<ID3D12Resource> {
        if !active(flags, crate::frame::current(), RESOLVED.load(Relaxed))
            || !matches!(set(), Set::Estimate(_))
            || !super::on()
        {
            return None;
        }
        // SAFETY: the caller holds both upscaler inputs.
        let (rgb, z) = unsafe { formats(&color.GetDesc(), &depth.GetDesc(), size)? };
        let pass = pass()?;
        let device = &host()?.device;
        let pipeline = self
            .pipeline
            .get_or_init(|| {
                Pipeline::new(device)
                    .inspect_err(
                        |e| tracing::warn!(error = %e, "indoor surface filter unavailable"),
                    )
                    .ok()
            })
            .as_ref()?;
        let out = self.scratch.target(device, list.compute, rgb, size)?;
        let srv = |format| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        let (cpu, table) = pass.table();
        let cmd = &list.list;
        list.keep(&out);
        list.keep(color);
        list.keep(depth);
        list.keep(&pass.cells);
        list.keep(&pass.views);
        list.keep(&pipeline.root);
        list.keep(&pipeline.pso);
        list.keep(&pipeline.measure);
        crate::cardzones::own(list, "layer: indoor surface filter");
        // SAFETY: a fresh descriptor table, an open list and retained resources.
        // Only our private texture changes state. The transition orders the
        // writes before the runtime uses the result.
        unsafe {
            device.CreateShaderResourceView(color, Some(&srv(rgb)), cpu(0));
            device.CreateShaderResourceView(depth, Some(&srv(z)), cpu(1));
            device.CreateUnorderedAccessView(&out, None::<&ID3D12Resource>, None, cpu(2));
            cmd.ResourceBarrier(&[transition(&out, READ, WRITE)]);
            cmd.SetDescriptorHeaps(&[Some(pass.views.clone())]);
            cmd.SetComputeRootSignature(&pipeline.root);
            let params = [size[0], size[1], u32::from(list.compute)];
            cmd.SetComputeRoot32BitConstants(0, 3, params.as_ptr().cast(), 0);
            cmd.SetComputeRootDescriptorTable(1, table);
            cmd.SetComputeRootUnorderedAccessView(2, pass.cells.GetGPUVirtualAddress());
            cmd.SetPipelineState(&pipeline.measure);
            cmd.Dispatch(1, 1, 1);
            super::uav_barrier(cmd, &pass.cells);
            cmd.SetPipelineState(&pipeline.pso);
            cmd.Dispatch(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            super::uav_barrier(cmd, &pass.cells);
            cmd.ResourceBarrier(&[transition(&out, WRITE, READ)]);
        }
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| {
            tracing::info!(?size, format = rgb.0, "indoor surface filter before upscaling");
            super::note_pass(format_args!("Surface {}x{} format={} flags={flags:#x}", size[0], size[1], rgb.0));
        });
        Some(out)
    }
}
