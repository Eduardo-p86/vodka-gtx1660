//! Isolate the effect of the title's in-place aerial perspective blend.
//! The output is scene * transmittance + scattered light. Scaling just
//! scattered light cannot restore contrast when transmittance is low.
use super::{Role, Set, after, air_cap, host, on, set, surface};
use crate::host::{HostList, transition};
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub(super) const SOURCE: &str = include_str!("fog.hlsl");

/// Whether `role` uses the pre-pass fog snapshot and post-pass composite.
pub(crate) fn is_fog(role: Role) -> bool {
    matches!(
        role,
        Role::FogComposite
            | Role::Scatter
            | Role::ScatterIndirect
            | Role::AlphaOit
            | Role::Diffusion
    )
}

/// Exact UAV offsets across the shader's tables. Returns the full-resolution
/// scene colour UAV `(slot, offset)` when the entire UAV layout matches.
pub(crate) fn output(
    role: Role,
    actual: impl Iterator<Item = Option<(u8, u32)>>,
) -> Option<(u8, u32)> {
    let mut got = [None; 5];
    let mut len = 0;
    for item in actual {
        if len == got.len() {
            return None;
        }
        got[len] = item;
        len += 1;
    }
    match (role, &got[..len]) {
        (Role::FogComposite, [Some((1, 48))]) => Some((1, 48)),
        (Role::Diffusion, [Some((1, 16))]) => Some((1, 16)),
        (Role::Scatter, [Some((1, 72)), Some((1, 88)), Some((1, 96))])
        | (Role::Scatter, [Some((1, 72)), Some((1, 80)), Some((1, 88)), Some((1, 96))]) => {
            Some((1, 88))
        }
        (Role::ScatterIndirect, [Some((1, 80)), Some((1, 96)), Some((1, 104))])
        | (
            Role::ScatterIndirect,
            [Some((1, 80)), Some((1, 88)), Some((1, 96)), Some((1, 104))],
        ) => Some((1, 96)),
        (Role::AlphaOit, [Some((0, 1960)), Some((1, 24))]) => Some((1, 24)),
        _ => None,
    }
}

fn eligible(role: Role, d: &D3D12_RESOURCE_DESC) -> bool {
    if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || d.DepthOrArraySize != 1
        || d.MipLevels != 1
        || d.SampleDesc.Count != 1
        || !d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        || d.Width == 0
        || d.Height == 0
    {
        return false;
    }
    match role {
        Role::FogComposite | Role::Scatter | Role::ScatterIndirect | Role::AlphaOit => matches!(
            d.Format,
            DXGI_FORMAT_R11G11B10_FLOAT | DXGI_FORMAT_R16G16B16A16_FLOAT
        ),
        Role::Diffusion => matches!(
            d.Format,
            DXGI_FORMAT_R8_UNORM
                | DXGI_FORMAT_R16_FLOAT
                | DXGI_FORMAT_R16_UNORM
                | DXGI_FORMAT_R32_FLOAT
        ),
        _ => false,
    }
}

fn typed_access(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    // SAFETY: the feature struct lives through the synchronous query.
    let ok = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            (&raw mut support).cast(),
            size_of_val(&support) as u32,
        )
    };
    ok.is_ok()
        && support
            .Support2
            .contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE)
}

pub(crate) struct Fog {
    role: Role,
    image: ID3D12Resource,
    original: Option<ID3D12Resource>,
}

impl Fog {
    /// The title's compute bindings are already live. A copy and a pair
    /// of transitions preserve them. Only the post-pass changes bindings.
    pub(crate) fn begin(list: &HostList, role: Role, image: ID3D12Resource) -> Option<Self> {
        if !on() || !matches!(set(), Set::Estimate(_)) || air_cap().is_none() || !surface::recent()
        {
            return None;
        }
        let device = &host()?.device;
        // SAFETY: the caller retained the exact UAV bound by the program.
        let d = unsafe { image.GetDesc() };
        if !eligible(role, &d) || !typed_access(device, d.Format) {
            return None;
        }
        let original = if role != Role::Diffusion {
            static SNAPSHOTS: OnceLock<surface::Scratch> = OnceLock::new();
            let saved = SNAPSHOTS.get_or_init(Default::default).target(
                device,
                list.compute,
                d.Format,
                [d.Width as u32, d.Height],
            )?;
            list.keep(&saved);
            list.keep(&image);
            let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
            let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
            let src = D3D12_RESOURCE_STATE_COPY_SOURCE;
            let dst = D3D12_RESOURCE_STATE_COPY_DEST;
            // SAFETY: identical one-mip, single-plane textures. A queue
            // completes each snapshot and post-pass before reusing it.
            unsafe {
                list.list.ResourceBarrier(&[
                    transition(&image, write, src),
                    transition(&saved, read, dst),
                ]);
                list.list.CopyResource(&saved, &image);
                list.list.ResourceBarrier(&[
                    transition(&image, src, write),
                    transition(&saved, dst, read),
                ]);
            }
            Some(saved)
        } else {
            None
        };
        Some(Self {
            role,
            image,
            original,
        })
    }

    pub(crate) fn finish(self, list: &HostList) -> bool {
        after(list, self.role, &self.image, self.original.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_bindings_do_not_match_other_outputs() {
        let at = |role, offsets: &[u32]| output(role, offsets.iter().map(|&o| Some((1, o))));
        assert_eq!(at(Role::FogComposite, &[48]), Some((1, 48)));
        assert_eq!(at(Role::Diffusion, &[16]), Some((1, 16)));
        assert_eq!(at(Role::Scatter, &[72, 88, 96]), Some((1, 88)));
        assert_eq!(at(Role::Scatter, &[72, 80, 88, 96]), Some((1, 88)));
        assert_eq!(at(Role::ScatterIndirect, &[80, 96, 104]), Some((1, 96)));
        assert_eq!(
            at(Role::ScatterIndirect, &[80, 88, 96, 104]),
            Some((1, 96))
        );
        assert_eq!(
            output(Role::AlphaOit, [Some((0, 1960)), Some((1, 24))].into_iter()),
            Some((1, 24))
        );
        assert_eq!(at(Role::Scatter, &[72, 96, 88]), None);
        assert_eq!(at(Role::ScatterIndirect, &[80]), None);
        assert_eq!(at(Role::AlphaOit, &[1960, 24]), None);
        assert_eq!(output(Role::Diffusion, [Some((0, 16))].into_iter()), None);
        assert!(!is_fog(Role::Air));
        assert!(!is_fog(Role::ScreenSpace));
        assert!(!is_fog(Role::AlphaSky));
        assert!(is_fog(Role::AlphaOit));
    }

    #[test]
    fn fog_rejects_unrelated_images() {
        let color = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1280,
            Height: 720,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R11G11B10_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mask = D3D12_RESOURCE_DESC {
            Format: DXGI_FORMAT_R8_UNORM,
            ..color
        };
        assert!(eligible(Role::FogComposite, &color));
        assert!(eligible(Role::Diffusion, &mask));
        assert!(!eligible(Role::FogComposite, &mask));
        assert!(!eligible(Role::Diffusion, &color));
        for invalid in [
            D3D12_RESOURCE_DESC {
                Flags: D3D12_RESOURCE_FLAG_NONE,
                ..color
            },
            D3D12_RESOURCE_DESC {
                DepthOrArraySize: 2,
                ..color
            },
            D3D12_RESOURCE_DESC {
                MipLevels: 2,
                ..color
            },
            D3D12_RESOURCE_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ..color
            },
            D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
                ..color
            },
        ] {
            assert!(!eligible(Role::FogComposite, &invalid));
        }
    }
}
