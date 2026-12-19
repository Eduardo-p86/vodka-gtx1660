//! A stand-in for the indirect light the title traces rays for, on a card
//! without host ray queries (below ray-tracing tier 1.1, `crate::rt`).
//!
//! There the title's rays find nothing: no structures are built. Its program
//! that resolves the diffuse light of its screen probes
//! (`CS_ScreenProbes_TemporalResolve_*`) then leaves the sky's light
//! outdoors, nothing indoors (walls are black where no lamp or sun reaches)
//! and, in blocks of the picture's tiles, what the probes' memory held. Right
//! after that program we use the estimate indoors. As more sky becomes
//! visible we blend back in the title's light, bounded by the estimate.
//!
//! Ported from Victory (crates/victory-gpu/src/ambient.rs, the GTX 1660
//! fork's diffuse part, GPL-3.0-or-later). That a stand-in can be put there,
//! and the shade in creases, are beloooo's find (VIctory-Belobug-AMD,
//! 06031237, 4f45ab88, cd9f78ce), which puts a constant there. The estimate
//! is worked out from the frame instead, so it follows the hour, the room and
//! its lamps: the light the visible surfaces send out (the title keeps it for
//! (`CS_CacheScreenSpaceRadiance`, the frame before) is
//! averaged in 32x18 cells, and every point gets the mean of the cells
//! weighted by the share of its surroundings they cover, as a directional
//! value (first-order harmonics at 160x90 points, taken between them by
//! depth). What it assumes: what is not on screen sends out what is (with a
//! slow mean, so that turning into a dark corner is not black at once). No
//! occlusion but the creases'.
//!
//! Reflections are traced too, at half the picture's size: rays the title's
//! screen-space march resolves take the light seen on screen; the others
//! find nothing, and `CS_RayMiss_<8hex>_*` gives each the sky's light
//! (indoors 10 to 30 times the room's: floors, eyes and glass shine). Right
//! after that program the local light, damped by [`REFLECTED`], is put
//! in its place ([`Role::Miss`]). GTX uses the non-directional mean. The
//! screen-space resolve that comes next writes what it found over it.
//! After that write, `Role::ScreenSpace` rolls off indoor highlights without
//! replacing the screen-space detail or changing open-sky reflections.
//!
//! Volumetric fog and bar/club smoke (`CS_SpatialFilterAlpha`,
//! `CS_GatherAndShadeAlpha_Fallback`, `CS_AccumulateLocalLightInscatteringVolume`,
//! `CS_ProcessScatteringVolume`, `CS_RayMiss_Volumetrics`,
//! `CS_ResolveVolumetrics`, `CS_TransmissionVolumetricsTemporal`) is handled by
//! [`Role::Air`] and [`Role::AirProbe`], estimating scene enclosure from the
//! depth buffer and soft-compressing indoor haze relative to room radiance.
//!
//! `LARP_AMBIENT`:
//! - unset: the estimate at [`SHARE`] (the share tested on a GTX 1660 SUPER).
//! - `0`/`off`: the title's own output.
//! - a number: that share of the estimate (1: all of it).
//! - `constant:<level>`: the same light everywhere, as beloooo's fork has it.
//!
//! `LARP_AMBIENT_SHADE=<strength>,<radius in metres>` sets the creases.
//! `LARP_AMBIENT_AIR=<scale|off>` scales indoor volumetric fog caps (default [`AIR_CAP`]).
//! `LARP_AMBIENT_SPECULAR=<share>` sets the reflection stand-in scale (default [`REFLECTED`]).
//! `LARP_AMBIENT_SPECULAR_FILL=0` restores directional miss reflections on GTX.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, Once, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::host::{HostList, host};

mod surface;
pub(crate) use surface::Surface;
pub(crate) mod fog;

// Optional, bounded confirmation of what the active renderer actually
// submitted. No frame data, game paths or per-frame disk writes.
pub(crate) fn note_pass(line: std::fmt::Arguments<'_>) {
    use std::io::Write;
    static LOG: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let file = LOG.get_or_init(|| {
        let path = std::env::var_os("LARP_LOG_LIGHTING")?;
        std::fs::File::create_new(path).ok().map(Mutex::new)
    });
    if let Some(file) = file {
        let mut out = file.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "{line} xess_fg={}", crate::xefg::presents());
    }
}

mod probes;
pub(crate) use probes::ProbeWork;

/// Programs of the title the stand-in follows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Role {
    /// Resolves the diffuse light.
    Resolve,
    /// Checkerboard layout places the diffuse UAV one descriptor later.
    ResolveCheckerboard,
    /// Keeps the light visible surfaces send out.
    Radiance,
    /// Gives the reflection rays that found nothing the sky's light
    /// (`CS_RayMiss`, not `CS_RayMiss_Volumetrics` nor the screen probes').
    Miss,
    /// The later screen-space reflection resolve, including its GBuffer variant.
    ScreenSpace,
    /// Volumetric fog / air light accumulation (`CS_AccumulateLocalLightInscatteringVolume`,
    /// `CS_ProcessScatteringVolume`, `CS_RayMiss_Volumetrics`, `CS_ResolveVolumetrics`,
    /// `CS_TransmissionVolumetricsTemporal`): soft-compressed indoors so unoccluded sky
    /// light and local-volume scatter do not turn bars and rooms into bright haze.
    Air,
    /// Upstream 3D volumetric GI probe grid (`CS_SpatialFilterAlpha`,
    /// `CS_GatherAndShadeAlpha_Fallback`): tempered indoors when BVH roof hits miss.
    AirProbe,
    /// The full-resolution, in-place blend of scene colour with atmospheric light.
    FogComposite,
    /// A later diffusion/inscattering blend. Scene colour is at table 1 offset 88
    /// (`CS_ApplyDiffusionInScattering_*`) or 96 (`CS_IndirectApplyDiffusionInScattering_*`).
    Scatter,
    ScatterIndirect,
    /// Full-resolution in-place OIT alpha particle resolve (`CS_AlphaOitResolve_*`).
    AlphaOit,
    /// Unoccluded 2D sky-probe fallback for alpha particles (`CS_DeferredFallbacksAlpha_SkyProbe_*`).
    AlphaSky,
    /// Scalar weight for the later diffusion blur.
    Diffusion,
}

/// Exact table-1 UAV offsets for `CS_DeferredFallbacksAlpha_SkyProbe_*`. Only the first is 2D sky radiance.
pub(crate) const ALPHA_SKY_UAVS: &[u32] = &[48, 56, 64];
pub(crate) const ALPHA_SKY_LIGHT: (u8, u32) = (1, 48);

/// The program's part in this, by its name in the container.
pub(crate) fn role(container: &[u8]) -> Option<Role> {
    let has = |name: &[u8]| container.windows(name.len()).any(|w| w == name);
    if has(b"CS_ScreenProbes_TemporalResolve") {
        if has(b"CS_ScreenProbes_TemporalResolve_CB_") {
            Some(Role::ResolveCheckerboard)
        } else {
            Some(Role::Resolve)
        }
    } else if has(b"CS_CacheScreenSpaceRadiance") {
        Some(Role::Radiance)
    } else if variant(container, b"CS_RayMiss_") {
        Some(Role::Miss)
    } else if variant(container, b"CS_ResolveScreenSpace_") || variant(container, b"CS_ResolveScreenSpace_GBufferSSR_") {
        Some(Role::ScreenSpace)
    } else if variant(container, b"CS_ApplyCombinedDeferred_") || variant(container, b"CS_ApplyCombinedDeferredAddFogMod_") {
        Some(Role::FogComposite)
    } else if variant(container, b"CS_ApplyDiffusionInScattering_") || variant(container, b"CS_ApplyDiffusionInScattering_HeatHaze_") {
        Some(Role::Scatter)
    } else if variant(container, b"CS_IndirectApplyDiffusionInScattering_") || variant(container, b"CS_IndirectApplyDiffusionInScattering_HeatHaze_") {
        Some(Role::ScatterIndirect)
    } else if variant(container, b"CS_AlphaOitResolve_") {
        Some(Role::AlphaOit)
    } else if variant(container, b"CS_DeferredFallbacksAlpha_SkyProbe_") {
        Some(Role::AlphaSky)
    } else if variant(container, b"CS_GenerateDiffusionMask_") {
        Some(Role::Diffusion)
    } else if has(b"CS_SpatialFilterAlpha") || has(b"CS_GatherAndShadeAlpha_Fallback") {
        Some(Role::AirProbe)
    } else if has(b"CS_AccumulateLocalLightInscatteringVolume")
        || has(b"CS_ProcessScatteringVolume")
        || has(b"CS_RayMiss_Volumetrics")
        || has(b"CS_ResolveVolumetrics")
        || (has(b"CS_TransmissionVolumetrics")
            && !has(b"Submerged")
            && !has(b"ClearTiles")
            && !has(b"GenerateTiles"))
    {
        Some(Role::Air)
    } else {
        None
    }
}

/// Match a complete variant name before its eight-digit hash. In particular,
/// a volumetric miss or a water-specific resolve is a different program.
fn variant(container: &[u8], name: &[u8]) -> bool {
    container.windows(name.len() + 9).any(|w| {
        w.strip_prefix(name).is_some_and(|suffix| suffix[8] == b'_' && suffix[..8].iter().all(u8::is_ascii_hexdigit))
    })
}

/// Where the resolve writes the diffuse light (R9G9B9E5 as 32-bit integers)
/// and reads the scene's depth, and where the other writes the light of
/// visible surfaces: root parameter and place in its table, in dwords (as
/// Victory found them; other places are searched by format and size).
pub(crate) fn light_at(role: Role) -> (u8, u32) {
    match role {
        Role::Resolve => (1, 176),
        Role::ResolveCheckerboard => (1, 184),
        _ => unreachable!("only temporal resolves have a diffuse output"),
    }
}
pub(crate) const DEPTH: (u8, u32) = (0, 464);
pub(crate) const RADIANCE: (u8, u32) = (1, 16);
/// The images' formats: R32_UINT holding R9G9B9E5, R11G11B10_FLOAT.
pub(crate) const LIGHT_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32_UINT;
pub(crate) const RADIANCE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R11G11B10_FLOAT;
/// Where the miss program writes the reflected light (R11G11B10, half the
/// picture's size) and reads the depth it is given (32-bit, the picture's
/// size).
pub(crate) const MISS_LIGHT: (u8, u32) = (1, 104);
pub(crate) const MISS_DEPTH: (u8, u32) = (0, 1000);
/// Both CS_ResolveScreenSpace variants have a single output at this slot.
pub(crate) const SCREEN_LIGHT: (u8, u32) = (1, 128);
/// The miss program's first root constant: which surfaces its rays are of.
/// Water's are left as they are (the depth there is of what lies under it).
pub(crate) const MISS_OPAQUE: u32 = 0;
pub(crate) const MISS_ALPHA: u32 = 1;

pub(crate) fn reflection_layer(layer: Option<u32>) -> bool {
    matches!(layer, Some(MISS_OPAQUE | MISS_ALPHA))
}

pub(crate) fn reflection_size(image: &D3D12_RESOURCE_DESC, depth: &D3D12_RESOURCE_DESC) -> bool {
    depth.Width.abs_diff(image.Width * 2) <= 1
        && u64::from(depth.Height).abs_diff(u64::from(image.Height) * 2) <= 1
}

/// The only target eligible for the post-resolve highlight pass. Never
/// search for a substitute UAV in another table if this one is absent.
pub(crate) fn screen_target(d: &D3D12_RESOURCE_DESC) -> bool {
    d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.DepthOrArraySize == 1
        && d.SampleDesc.Count == 1
        && d.MipLevels == 1
        && d.Format == RADIANCE_FORMAT
        && d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
}
/// The share of the estimate reflections take by default (damped from 1.0 so
/// indoor eyes, wooden floors, and window glass do not glow white-blue).
const REFLECTED: f32 = 0.45;

fn parse_reflected(set: Option<&str>) -> f32 {
    set.and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(REFLECTED)
}

fn reflected_level() -> f32 {
    static SPECULAR: OnceLock<f32> = OnceLock::new();
    *SPECULAR.get_or_init(|| parse_reflected(std::env::var("LARP_AMBIENT_SPECULAR").ok().as_deref()))
}

fn gtx_lighting() -> bool {
    larp_shader::emit::host_nvidia() && !crate::rt::host_queries()
}

fn parse_specular_fill(gtx: bool, value: Option<&str>) -> bool {
    match value.map(str::trim) {
        Some("0") => false,
        Some("1") => true,
        _ => gtx,
    }
}

fn specular_fill() -> bool {
    parse_specular_fill(gtx_lighting(), std::env::var("LARP_AMBIENT_SPECULAR_FILL").ok().as_deref())
}

/// The share of the estimate with `LARP_AMBIENT` unset: balanced for GTX 1660
/// so backlit indoor characters remain legible without washing out rooms.
const SHARE: f32 = 1.05;
/// Default indoor volumetric fog preset scale (`LARP_AMBIENT_AIR`).
const AIR_CAP: f32 = 1.0;

fn parse_air(set: Option<&str>) -> Option<f32> {
    let Some(set) = set else {
        return Some(AIR_CAP);
    };
    let s = set.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("off") {
        return None;
    }
    s.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

fn air_cap() -> Option<f32> {
    static AIR: OnceLock<Option<f32>> = OnceLock::new();
    *AIR.get_or_init(|| parse_air(std::env::var("LARP_AMBIENT_AIR").ok().as_deref()))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Set {
    Off,
    Estimate(f32),
    Constant(f32),
}

fn parse(set: Option<&str>) -> Set {
    let Some(set) = set else {
        return Set::Estimate(SHARE);
    };
    let number = |t: &str| t.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0);
    match set.trim().strip_prefix("constant:") {
        Some(level) => number(level).map_or(Set::Off, Set::Constant),
        None => number(set).map_or(Set::Off, Set::Estimate),
    }
}

fn set() -> Set {
    static SET: OnceLock<Set> = OnceLock::new();
    *SET.get_or_init(|| parse(std::env::var("LARP_AMBIENT").ok().as_deref()))
}

/// Whether the stand-in runs with `set` and host ray queries `queries`: only
/// where the title's rays find nothing.
fn on_with(set: Set, queries: bool) -> bool {
    set != Set::Off && !queries
}

/// Whether the stand-in is on.
pub(crate) fn on() -> bool {
    on_with(set(), crate::rt::host_queries())
}

/// Strength and radius of the creases' shade.
fn shade() -> [f32; 2] {
    static SET: OnceLock<[f32; 2]> = OnceLock::new();
    *SET.get_or_init(|| {
        let mut shade = [1.2, 0.7];
        let set = std::env::var("LARP_AMBIENT_SHADE").unwrap_or_default();
        for (to, v) in shade.iter_mut().zip(set.split(',')) {
            if let Ok(v) = v.trim().parse() {
                *to = v;
            }
        }
        shade
    })
}

/// The format a shader reads the depth plane of a texture of `format` as.
pub(crate) fn depth_read(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match format {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => Some(DXGI_FORMAT_R32_FLOAT),
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS),
        _ => None,
    }
}

const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=11, b0), DescriptorTable(SRV(t0), UAV(u0)), UAV(u1), UAV(u2)"
#define CX 32
#define CY 18
#define CELLS (CX * CY)
#define PX 160
#define PY 90
cbuffer Set : register(b0) {
    float level; float constant; float strength; float radius;
    float near; float tan_y; uint width; uint height;
    float follow; float most; float scene_open;
};
// The composite pass binds its pre-fog colour snapshot here instead.
Texture2D<float4> input_image : register(t0);
// Cells: the light they send out (then, at CELLS, the slow mean), from
// CELLS + 1 on where they are.
RWStructuredBuffer<float4> cells : register(u1);
// Three a point: red, green and blue, each a mean and a direction.
RWStructuredBuffer<float4> points : register(u2);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = input_image.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0)).x;
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

#ifdef KEEP
// A cut from bright sky to a room can leave the estimate blue for
// seconds at low frame rates. Fade stale history over a two-to-three
// stop drop. Preserve normal smoothing for small exposure changes.
float3 update_radiance(float3 now, float4 prev, float rate) {
    if (follow >= 1.0 || prev.a <= 0.0) return now;
    float reference = max(dot(now, LUMA), 0.004);
    float cut = smoothstep(4.0 * reference, 8.0 * reference, dot(prev.rgb, LUMA));
    if (cut >= 1.0) return now;
    return lerp(prev.rgb, now, lerp(rate, 1.0, cut));
}
RWTexture2D<float3> radiance : register(u0);
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void keep(uint3 at : SV_DispatchThreadID) {
    if (at.x >= CX || at.y >= CY) return;
    uint w, h;
    radiance.GetDimensions(w, h);
    float3 sum = 0;
    for (uint y = 0; y < 5; y++) for (uint x = 0; x < 5; x++) {
        uint2 p = uint2((float2(at.xy) + (float2(x, y) + 0.5) / 5.0) * float2(w, h) / float2(CX, CY));
        float3 c = max(radiance[p], 0.0);
        c = any(isnan(c)) || any(isinf(c)) ? 0.0 : c;
        // Lamps and glints count, but clamp bright sky/window spikes harder so indoor probes do not flash.
        c /= max(1.0, dot(c, LUMA) / 3.5);
        sum += c;
    }
    float3 now = sum / 25.0;
    float4 prev = cells[at.y * CX + at.x];
    cells[at.y * CX + at.x] = float4(update_radiance(now, prev, 0.25), 1.0);
}
groupshared float3 s_sum[64];
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void mean(uint gi : SV_GroupIndex) {
    float3 acc = 0;
    for (uint i = gi; i < CELLS; i += 64) acc += cells[i].rgb;
    s_sum[gi] = acc;
    GroupMemoryBarrierWithGroupSync();
    [unroll]
    for (uint s = 32; s > 0; s >>= 1) {
        if (gi < s) s_sum[gi] += s_sum[gi + s];
        GroupMemoryBarrierWithGroupSync();
    }
    if (gi == 0) {
        float4 was = cells[CELLS];
        float3 now = s_sum[0] / CELLS;
        cells[CELLS] = float4(update_radiance(now, was, follow), 1.0);
        if (follow >= 1.0) cells[3 * CELLS + 1] = 0.0;
    }
}
#endif

#ifdef PLACE
[RootSignature(RS)]
[numthreads(8, 4, 1)]
void place(uint3 at : SV_DispatchThreadID) {
    if (at.x >= CX || at.y >= CY) return;
    float2 size = float2(width, height);
    float2 offs[4] = { float2(0.25, 0.25), float2(0.75, 0.25), float2(0.25, 0.75), float2(0.75, 0.75) };
    float3 p = seen(int2((float2(at.xy) + offs[0]) * size / float2(CX, CY)), size);
    float max_z = p.z;
    [unroll]
    for (int i = 1; i < 4; i++) {
        float3 q = seen(int2((float2(at.xy) + offs[i]) * size / float2(CX, CY)), size);
        if (q.z < p.z) p = q;
        max_z = max(max_z, q.z);
    }
    float min_z = p.z;
    // Compute the fog weight and air depth once per cell. Each pixel
    // and each volume slice interpolates four of these values.
    float interior_weight = 1.0 - smoothstep(12.0, 36.0, min_z);
    cells[2 * CELLS + 1 + at.y * CX + at.x] = float4(min_z, max_z, interior_weight, 0.5 * (min_z + max_z));
    float w;
    if (p.z > 40.0) {
        p = normalize(p) * 40.0;
        w = 256.0;
    } else {
        float ze = min(p.z, 25.0);
        w = ze * ze;
    }
    cells[CELLS + 1 + at.y * CX + at.x] = float4(p, w);
}
groupshared float4 s_sky[64];
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void enclosure(uint gi : SV_GroupIndex) {
    float4 acc = 0;
    for (uint i = gi; i < CELLS; i += 64) {
        uint cy = i / CX;
        float2 zz = cells[2 * CELLS + 1 + i].xy;
        float wgt = cy < (CY / 2) ? 1.5 : 0.5;
        float sky = smoothstep(80.0, 180.0, zz.y) * smoothstep(15.0, 45.0, zz.x);
        // Average in sqrt space so a window in a dark room does not set
        // the highlight limit for every other surface in the room.
        // A doorway can fill the centre of the screen while the top is
        // still a nearby ceiling. Require coverage at all four taps.
        float roof = cy < 3 ? 1.0 - smoothstep(8.0, 22.0, zz.y) : 0.0;
        acc += float4(sky * wgt, wgt, sqrt(max(dot(cells[i].rgb, LUMA), 0.0)), roof);
    }
    s_sky[gi] = acc;
    GroupMemoryBarrierWithGroupSync();
    [unroll]
    for (uint s = 32; s > 0; s >>= 1) {
        if (gi < s) s_sky[gi] += s_sky[gi + s];
        GroupMemoryBarrierWithGroupSync();
    }
    if (gi == 0) {
        float share = s_sky[0].x / max(s_sky[0].y, 1e-6);
        float roof = smoothstep(0.45, 0.90, s_sky[0].w / (3.0 * CX));
        share *= 1.0 - 0.92 * roof * (1.0 - smoothstep(0.25, 0.50, share));
        // The screen can be almost all sky while the camera is still
        // under a roof. Bound the estimate with the CPU grid above the
        // camera. No grid (-1) and open streets retain the depth result.
        // Limit both raw and smoothed shares so fog and HDR agree.
        if (scene_open >= 0.0) share = min(share, scene_open * 0.22 + scene_open * scene_open * 0.78);
        float now = smoothstep(0.05, 0.22, share);
        if (scene_open >= 0.0) now = min(now, scene_open);
        float4 was = cells[3 * CELLS + 1];
        float rate = now > was.x ? 0.18 : 0.06;
        float open = was.a > 0.0 ? lerp(was.x, now, rate) : now;
        // A closed view has no sky probes to reuse. The slow decay alone
        // kept 94% of the outdoor contribution on the first indoor frame,
        // leaking into diffuse light, reflections and late fog together.
        // Fade the history ceiling below the sky detection threshold.
        open = min(open, smoothstep(0.0, 0.05, share));
        if (scene_open >= 0.0) open = min(open, scene_open);
        float root_mean = s_sky[0].z / CELLS;
        cells[3 * CELLS + 1] = float4(open, share, root_mean * root_mean, 1.0);
    }
}
#endif

#ifdef GATHER
groupshared float4 s_pos[64];
groupshared float3 s_rad[64];
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void gather(uint3 at : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    bool active = at.x < PX && at.y < PY;
    uint2 clamped = min(at.xy, uint2(PX - 1, PY - 1));
    float2 size = float2(width, height);
    float3 p = seen(int2((float2(clamped) + 0.5) * size / float2(PX, PY)), size);
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0;
    float3 toward = 0, light = 0, red = 0, green = 0, blue = 0;
    for (uint base = 0; base < CELLS; base += 64) {
        s_pos[gi] = cells[CELLS + 1 + base + gi];
        s_rad[gi] = cells[base + gi].rgb;
        GroupMemoryBarrierWithGroupSync();
        // Overlap independent loads and reciprocal operations without
        // changing the order of the 64 contributions in this tile.
        [loop]
        for (uint block = 0; block < 64; block += 4) {
            [unroll]
            for (uint tap = 0; tap < 4; ++tap) {
                uint j = block + tap;
                float4 c = s_pos[j];
                float3 d = c.xyz - p;
                float dd = dot(d, d);
                float w = c.w / (dd + r2);
                float3 dir = d * rsqrt(dd + 0.25 * r2);
                float3 weighted = w * s_rad[j];
                whole += w;
                toward += w * dir;
                light += weighted;
                red += weighted.r * dir;
                green += weighted.g * dir;
                blue += weighted.b * dir;
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (active) {
        whole = max(whole, 1e-6);
        light /= whole;
        toward /= whole;
        uint at0 = (clamped.y * PX + clamped.x) * 3;
        points[at0] = float4(red / whole - light.r * toward, light.r);
        points[at0 + 1] = float4(green / whole - light.g * toward, light.g);
        points[at0 + 2] = float4(blue / whole - light.b * toward, light.b);
    }
}
#endif

// The diffuse and reflection passes share the depth-based enclosure estimate.
// Keep the outdoor path until the first valid estimate has been written.
float outdoor_share() {
    float4 state = cells[3 * CELLS + 1];
    return state.a > 0.0 ? saturate(state.x) : 1.0;
}

#if defined(REFLECT) || defined(REFLECT_FILL) || defined(SCREEN)
RWTexture2D<float3> reflected : register(u0);
// A continuous shoulder above the local exposure. No neighbourhood reads:
// an in-place UAV pass must never read a pixel another thread might change.
float3 indoor_highlights(float3 rgb) {
    if (any(isnan(rgb)) || any(isinf(rgb))) return 0.0;
    float indoor = 1.0 - outdoor_share();
    float knee = max(cells[3 * CELLS + 1].z, 0.004);
    float y = dot(rgb, LUMA);
    if (y <= knee || indoor <= 0.0) return rgb;
    float excess = y - knee;
    float range = 0.85 * knee;
    float limited = knee + excess * range / (range + indoor * excess);
    return rgb * (limited / y);
}
#endif

#ifdef SCREEN
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void screen(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    reflected[at.xy] = indoor_highlights(reflected[at.xy]);
}
#endif

#if defined(REFLECT) || defined(REFLECT_FILL)
// Half-resolution reflection fallback. Both variants write every texel
// and apply the same exposure limits before the screen-space resolve.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void reflect_light(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
#ifdef REFLECT_FILL
    // Adapted from AURA v1.1.2 / Darner, ambient.rs bound_light (GPL-3.0-or-later).
    // Fill every miss texel before SSR. Grazing floors magnify errors in
    // depth-derived normals. Interpolate only the non-directional components
    // of the existing probes to avoid visible 160x90 blocks in motion.
    float2 g = (float2(at.xy) + 0.5) * float2(PX, PY) / float2(w, h) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = frac(g);
    float3 local = 0.0;
    [unroll]
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        uint at0 = (q.y * PX + q.x) * 3;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        local += (b.x * b.y) * float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w);
    }
    float3 found = lerp(local, cells[CELLS].rgb, 0.2) * level;
#else
    float2 size = float2(width, height);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(w, h));
    float3 c = seen(p, size);
    // Transparent windows (MISS_ALPHA) over distant sky still need replacement
    // so CS_RayMiss sky-blue output does not glow on glass panes.
    if (c.z >= 999.0) {
        float3 glass = max(cells[CELLS].rgb * level * 0.5, 0.0);
        reflected[at.xy] = indoor_highlights(glass);
        return;
    }
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    float3 v = normalize(c);
    float3 ray = v - 2.0 * dot(v, n) * n;
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float wgt = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += wgt * points[at0];
        sg += wgt * points[at0 + 1];
        sb += wgt * points[at0 + 2];
        sum += wgt;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    // Cap reflection boost relative to average room light so eyes, wet/wood floors,
    // and interior glass do not blow out into glowing patches.
    float3 found = all + 1.25 * float3(dot(sr.xyz, ray), dot(sg.xyz, ray), dot(sb.xyz, ray)) / sum;
    found = clamp(found, 0.15 * all, 1.5 * all);
    found = lerp(found, cells[CELLS].rgb, 0.45) * level;
#endif
    float room_luma = max(dot(cells[CELLS].rgb, LUMA), 0.02);
    float max_refl = room_luma * 1.5;
    float fl = dot(found, LUMA);
    if (fl > max_refl) found *= max_refl / max(fl, 1e-6);
    reflected[at.xy] = indoor_highlights(max(found, 0.0));
}
#endif

#if defined(RAISE) || defined(RAISE_GTX)
RWTexture2D<uint> light : register(u0);
float3 unpack(uint v) {
    // RGB9E5 has an integral shared exponent. All scale factors here
    // are exact, normal float32 powers of two, including exponent zero.
    float scale = asfloat(((v >> 27) + 103u) << 23);
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * scale;
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    // floor(log2(top)) + 16 from the float exponent (bias 127).
    // Preserve the carry when rounding the largest mantissa to 512.
    uint e = max(asuint(top) >> 23, 111u) - 111u;
    float scale = asfloat((151u - e) << 23);
    if (top * scale >= 511.5) { e++; scale *= 0.5; }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise(uint3 at : SV_DispatchThreadID) {
    float2 size = float2(width, height);
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 c = seen(p, size);
    float3 n = float3(0, 0, -1);
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 128.0);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    if (c.z < 400.0) {
        float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
        float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
        float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
        float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
        n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
        if (dot(n, c) > 0.0) n = -n;
        if (strength > 0.0 && px >= 1.5) {
            float sum = 0.0;
            const int N = 8;
            // Rotate the same eight golden-angle offsets once per pixel.
            // The unrolled spiral itself is constant at compile time.
            float s, co;
            sincos(noise * 6.2831853, s, co);
            float2 axis = float2(co, s) * px;
            [unroll]
            for (int i = 0; i < N; i++) {
                float a = i * 2.399963;
                float2 tap = float2(cos(a), sin(a)) * sqrt((i + 0.5) / N);
                float2 o = tap.x * axis + tap.y * float2(-axis.y, axis.x);
                float3 v = seen(p + int2(round(o)), size) - c;
                float vv = dot(v, v);
                float over = dot(v, n) - 0.004 * c.z - 0.005;
                sum += max(over, 0.0) * rsqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
            }
            open = saturate(1.0 - strength * 2.0 * sum / N);
        }
    }
    float3 found;
    if (constant > 0.0) {
        found = float3(1.0, 0.98, 0.94) * constant * open;
        light[p] = pack(found);
        return;
    }
    // Between the four points around, those at its own depth first; which
    // four is dithered a little.
    float outside = outdoor_share();
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5 * outside;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0, sg = 0, sb = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float z = seen(int2((float2(q) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        float w = (b.x * b.y + 1e-3) / (0.02 + abs(z - c.z) / c.z);
        uint at0 = (q.y * PX + q.x) * 3;
        sr += w * points[at0];
        sg += w * points[at0 + 1];
        sb += w * points[at0 + 2];
        sum += w;
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    found = all + 1.2 * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum;
    found = clamp(found, 0.2 * all, 2.5 * all);
    found = lerp(found, cells[CELLS].rgb, 0.2) * level * open;
#ifdef RAISE_GTX
    // AURA v1.1.2 / Darner by_place bounds light on close figures to
    // the estimate. Use the same closed-room path up to 2 m, fading
    // back to the outdoor probe over 3 m to retain distant daylight.
    // This keeps a bright sky behind a subject from tinting its skin.
    outside *= smoothstep(2.0, 5.0, c.z);
#endif
    // The old probe has exactly zero weight throughout a closed room.
    [branch] if (outside <= 0.0) {
        light[p] = pack(found);
        return;
    }
    float3 was = unpack(light[p]);
    // Magenta/violet garbage the probes' memory held (green far under red and
    // blue), and the bluer kind of it: dropped, as VIctory-Belobug-AMD does.
    // The sky's light keeps green above 0.4x blue, sunsets keep blue low, so
    // neither is touched.
    if (was.g < 0.55 * min(was.r, was.b) && max(was.r, was.b) > 0.015) was = 0.0;
    if (was.b > 1.75 * was.g && was.b > 1.25 * was.r && was.b > 0.015) was = 0.0;
    // What the program left counts as far as it can be true: the sky's light
    // outdoors, not the blocks of other memory.
    float top = max(dot(found, LUMA) * most, 1e-6);
    float has = dot(was, LUMA);
    was *= min(1.0, top / max(has, 1e-6));
    // A cap alone still passed randomly bright probe texels (up to 2.5x)
    // through the per-channel max. In a closed room there is no sky term
    // to recover from that buffer, so use only the continuous estimate.
    light[p] = pack(lerp(found, max(was, found), outside));
}
#endif

#if defined(AIR3) || defined(AIR4) || defined(AIR2_3) || defined(AIR2_4)
float sample_cell_z(float2 uv) {
    float2 g = clamp(uv, 0.0, 1.0) * float2(CX, CY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float z = 0.0;
    [unroll]
    for (int dy = 0; dy <= 1; dy++) {
        [unroll]
        for (int dx = 0; dx <= 1; dx++) {
            int2 q = clamp(g0 + int2(dx, dy), int2(0, 0), int2(CX - 1, CY - 1));
            float cz = cells[2 * CELLS + 1 + uint(q.y) * CX + uint(q.x)].w;
            float w = (dx != 0 ? f.x : 1.0 - f.x) * (dy != 0 ? f.y : 1.0 - f.y);
            z += w * cz;
        }
    }
    return z;
}

float3 clean_air(float3 c, float2 uv, float slice_t, bool is_3d) {
    c = any(isnan(c)) || any(isinf(c)) ? 0.0 : max(c, 0.0);
    if (level <= 0.0 || !any(c > 0.0)) return 0.0;
    float3 room_rgb = max(cells[CELLS].rgb, 1e-4);
    float room = clamp(dot(room_rgb, LUMA), 0.004, 4.0);
    float open = cells[3 * CELLS + 1].a > 0.0 ? saturate(cells[3 * CELLS + 1].x) : 0.0;
    float dist_scale = 1.0;
    if (constant <= 0.5 && open < 1.0) {
        float screen_scale = lerp(is_3d ? 0.30 : 0.22, 1.0, smoothstep(1.5, 18.0, sample_cell_z(uv)));
        if (is_3d) {
            float slice_scale = lerp(0.25, 1.0, smoothstep(0.05, 0.55, slice_t));
            dist_scale = min(slice_scale, screen_scale);
        } else {
            dist_scale = screen_scale;
        }
    }
    float indoor_cap = room * level * dist_scale;
    float outdoor_cap = max(room * 4.5, 6.0) * max(level * 6.0, 1.0);
    // A small opening previously added part of an absolute outdoor limit
    // (up to several times the room brightness) to every indoor fog cell.
    float cap = lerp(indoor_cap, outdoor_cap, smoothstep(0.35, 1.0, open));
    if (cap <= 1e-6) return 0.0;
    float luma = dot(c, LUMA);
    float3 out_c = c;
    float excess = 0.0;
    if (luma > 0.5 * cap) {
        float compressed = cap * luma / (luma + 0.5 * cap);
        out_c *= compressed / max(luma, 1e-6);
        excess = saturate((luma - cap) / max(luma, 1e-4));
    }
    float indoor = 1.0 - open;
    if (indoor > 0.01) {
        float3 room_tint = room_rgb / max(dot(room_rgb, LUMA), 1e-4);
        float out_luma = dot(out_c, LUMA);
        float blue_leak = out_c.b > 1.25 * max(out_c.r, out_c.g) ? 0.65 : 0.0;
        float tint_amt = indoor * max(excess * 0.60, blue_leak);
        out_c = lerp(out_c, room_tint * out_luma, tint_amt);
    }
    return out_c;
}
#endif

#ifdef AIR3
RWTexture3D<float3> scattered : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 4)]
void air3(uint3 at : SV_DispatchThreadID) {
    uint w, h, d;
    scattered.GetDimensions(w, h, d);
    if (at.x >= w || at.y >= h || at.z >= d) return;
    float2 uv = (float2(at.xy) + 0.5) / float2(max(w, 1u), max(h, 1u));
    float slice_t = (float(at.z) + 0.5) / float(max(d, 1u));
    scattered[at] = clean_air(scattered[at], uv, slice_t, true);
}
#endif

#ifdef AIR4
RWTexture3D<float4> scattered4 : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 4)]
void air4(uint3 at : SV_DispatchThreadID) {
    uint w, h, d;
    scattered4.GetDimensions(w, h, d);
    if (at.x >= w || at.y >= h || at.z >= d) return;
    float4 v = scattered4[at];
    float2 uv = (float2(at.xy) + 0.5) / float2(max(w, 1u), max(h, 1u));
    float slice_t = (float(at.z) + 0.5) / float(max(d, 1u));
    scattered4[at] = float4(clean_air(v.rgb, uv, slice_t, true), v.a);
}
#endif

#ifdef AIR2_3
RWTexture2D<float3> scattered2 : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void air2_3(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    scattered2.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float2 uv = (float2(at.xy) + 0.5) / float2(max(w, 1u), max(h, 1u));
    scattered2[at.xy] = clean_air(scattered2[at.xy], uv, 1.0, false);
}
#endif

#ifdef AIR2_4
RWTexture2D<float4> scattered2_4 : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void air2_4(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    scattered2_4.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    float4 v = scattered2_4[at.xy];
    float2 uv = (float2(at.xy) + 0.5) / float2(max(w, 1u), max(h, 1u));
    scattered2_4[at.xy] = float4(clean_air(v.rgb, uv, 1.0, false), v.a);
}
#endif
"#;

/// Bytes of the cells' buffer (mean + positions + depth summary + enclosure state) and of the points'.
const CELLS: u64 = 32 * 18;
// The last two float4s hold current HDR statistics, one per queue.
const CELL_BYTES: u64 = (3 * CELLS + 4) * 16;
const POINT_BYTES: u64 = 160 * 90 * 48;
/// Each dispatch gets a table of three slots. The pre-upscale pass needs
/// colour, depth and output. The earlier passes use only the first two.
const TABLE_COUNT: u32 = 512;
const TABLE_SIZE: u32 = 3;

struct Pass {
    root: ID3D12RootSignature,
    keep: ID3D12PipelineState,
    mean: ID3D12PipelineState,
    place: ID3D12PipelineState,
    enclosure: ID3D12PipelineState,
    gather: ID3D12PipelineState,
    raise: ID3D12PipelineState,
    reflect: ID3D12PipelineState,
    screen: ID3D12PipelineState,
    air3: ID3D12PipelineState,
    air4: ID3D12PipelineState,
    air2_3: ID3D12PipelineState,
    air2_4: ID3D12PipelineState,
    composite: ID3D12PipelineState,
    diffusion: ID3D12PipelineState,
    cells: ID3D12Resource,
    points: ID3D12Resource,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

fn make(device: &ID3D12Device, buffer: impl Fn(u64) -> Option<ID3D12Resource>) -> windows::core::Result<Pass> {
    let mut root: Option<ID3D12RootSignature> = None;
    let mut pipeline = |part: &str, entry| -> windows::core::Result<ID3D12PipelineState> {
        let code = crate::host::compile(&format!("#define {part}\n{SOURCE}\n{}", fog::SOURCE), entry, s!("cs_5_1"))?;
        // SAFETY: the root signature is inside the shader; plain creations.
        unsafe {
            if root.is_none() {
                root = Some(device.CreateRootSignature(0, &code)?);
            }
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            device.CreateComputePipelineState(&desc)
        }
    };
    let keep = pipeline("KEEP", s!("keep"))?;
    let mean = pipeline("KEEP", s!("mean"))?;
    let place = pipeline("PLACE", s!("place"))?;
    let enclosure = pipeline("PLACE", s!("enclosure"))?;
    let gather = pipeline("GATHER", s!("gather"))?;
    let raise = pipeline(if gtx_lighting() { "RAISE_GTX" } else { "RAISE" }, s!("raise"))?;
    let reflect = pipeline(if specular_fill() { "REFLECT_FILL" } else { "REFLECT" }, s!("reflect_light"))?;
    let screen = pipeline("SCREEN", s!("screen"))?;
    let air3 = pipeline("AIR3", s!("air3"))?;
    let air4 = pipeline("AIR4", s!("air4"))?;
    let air2_3 = pipeline("AIR2_3", s!("air2_3"))?;
    let air2_4 = pipeline("AIR2_4", s!("air2_4"))?;
    let composite = pipeline("COMPOSITE", s!("composite"))?;
    let diffusion = pipeline("DIFFUSION", s!("diffusion"))?;
    let made = |bytes| buffer(bytes).ok_or_else(windows::core::Error::empty);
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    // SAFETY: plain heap creation and queries.
    let (views, cpu, gpu, step) = unsafe {
        let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: TABLE_SIZE * TABLE_COUNT,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })?;
        let cpu = views.GetCPUDescriptorHandleForHeapStart().ptr;
        let gpu = views.GetGPUDescriptorHandleForHeapStart().ptr;
        (views, cpu, gpu, device.GetDescriptorHandleIncrementSize(kind))
    };
    Ok(Pass {
        root: root.ok_or_else(windows::core::Error::empty)?,
        keep,
        mean,
        place,
        enclosure,
        gather,
        raise,
        reflect,
        screen,
        air3,
        air4,
        air2_3,
        air2_4,
        composite,
        diffusion,
        cells: made(CELL_BYTES)?,
        points: made(POINT_BYTES)?,
        views,
        cpu,
        gpu,
        step,
        next: AtomicU32::new(0),
    })
}

fn pass() -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let host = host()?;
        make(&host.device, |bytes| host.uav_buffer(crate::hostmem::Pool::RayTracing, bytes))
            .inspect_err(|e| tracing::warn!(error = %e, "no stand-in for the indirect light"))
            .ok()
    })
    .as_ref()
}

impl Pass {
    fn table(&self) -> (impl Fn(u32) -> D3D12_CPU_DESCRIPTOR_HANDLE + '_, D3D12_GPU_DESCRIPTOR_HANDLE) {
        let slot = (self.next.fetch_add(1, Ordering::Relaxed) % TABLE_COUNT) * TABLE_SIZE;
        let cpu = move |i| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.cpu + ((slot + i) * self.step) as usize };
        (cpu, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: self.gpu + u64::from(slot * self.step) })
    }
}

fn uav_barrier(list: &ID3D12GraphicsCommandList, resource: &ID3D12Resource) {
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: borrows `resource` for the barrier call only.
                pResource: std::mem::ManuallyDrop::new(unsafe { std::mem::transmute_copy(resource) }),
            }),
        },
    };
    // SAFETY: an open list; resource is kept alive by the list.
    unsafe { list.ResourceBarrier(&[barrier]) };
}

/// Whether the light of a frame has been kept: the estimate has something
/// to begin with.
static KEPT: AtomicBool = AtomicBool::new(false);
/// Whether the resolve's stand-in has gathered the points once: reflections
/// take them from then on (those of the frame before, as the miss program
/// runs before the resolve) instead of gathering them again.
static GATHERED: AtomicBool = AtomicBool::new(false);

/// After the title's program of that role, in `list`: `image` is the image
/// it just wrote (in the unordered-access state), `depth` the scene's depth
/// it read ([`Role::Resolve`], [`Role::Miss`]; readable by compute). Sets the list's view
/// heap, compute root signature and pipeline of its own; false if it
/// recorded nothing.
pub(crate) fn after(list: &HostList, role: Role, image: &ID3D12Resource, depth: Option<&ID3D12Resource>) -> bool {
    let Some(pass) = pass() else {
        return false;
    };
    let (level, constant) = match (set(), role) {
        (Set::Off, _) => return false,
        // Volumetric fog capping uses room radiance from KEEP.
        (Set::Constant(_), role) if !matches!(role, Role::Resolve | Role::ResolveCheckerboard) => return false,
        (_, Role::FogComposite | Role::Scatter | Role::ScatterIndirect | Role::AlphaOit | Role::Diffusion) => match air_cap() {
            Some(scale) => (scale, 0.0f32),
            None => return false,
        },
        (_, Role::Air) => match air_cap() {
            Some(scale) => (0.16 * scale, 0.0f32),
            None => return false,
        },
        (_, Role::AirProbe) => match air_cap() {
            Some(scale) => (0.15 * scale, 0.0f32),
            None => return false,
        },
        (_, Role::AlphaSky) => match air_cap() {
            Some(scale) => (0.14 * scale, 0.0f32),
            None => return false,
        },
        (Set::Estimate(_), Role::Miss | Role::ScreenSpace) => (reflected_level(), 0.0f32),
        (Set::Estimate(level), _) => (level, 0.0f32),
        (Set::Constant(level), _) => (0.0, level),
    };
    // The estimate needs a frame's light first. The screen and air passes
    // also need place/enclosure populated by Resolve.
    let needs_enclosure = matches!(role, Role::ScreenSpace | Role::Air | Role::AirProbe | Role::AlphaSky) || fog::is_fog(role);
    if role != Role::Radiance && (needs_enclosure || constant == 0.0) && !KEPT.load(Ordering::Relaxed) {
        return false;
    }
    if needs_enclosure && !GATHERED.load(Ordering::Relaxed) {
        return false;
    }
    // SAFETY: live resources.
    let (of, seen) = unsafe { (image.GetDesc(), depth.map(|d| d.GetDesc())) };
    let is_3d = of.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let depth_format = match (role, &seen) {
        (Role::Radiance | Role::ScreenSpace | Role::Air | Role::AirProbe | Role::AlphaSky | Role::Diffusion, _) => None,
        (Role::FogComposite | Role::Scatter | Role::ScatterIndirect | Role::AlphaOit, Some(d))
            if d.Format == of.Format && d.Width == of.Width && d.Height == of.Height => Some(d.Format),
        (Role::FogComposite | Role::Scatter | Role::ScatterIndirect | Role::AlphaOit, _) => return false,
        (_, Some(d)) => match depth_read(d.Format) {
            Some(f) => Some(f),
            None => return false,
        },
        (_, None) => return false,
    };
    const ROLE_COUNT: usize = Role::Diffusion as usize + 1;
    static SAID: [Once; ROLE_COUNT] = [const { Once::new() }; ROLE_COUNT];
    let Some(host) = host() else {
        return false;
    };
    let (cpu, table) = pass.table();
    let depth_view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: depth_format.unwrap_or(DXGI_FORMAT_R32_FLOAT),
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let image_view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: of.Format,
        ViewDimension: if is_3d {
            D3D12_UAV_DIMENSION_TEXTURE3D
        } else {
            D3D12_UAV_DIMENSION_TEXTURE2D
        },
        Anonymous: if is_3d {
            D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture3D: D3D12_TEX3D_UAV {
                    MipSlice: 0,
                    FirstWSlice: 0,
                    WSize: u32::from(of.DepthOrArraySize),
                },
            }
        } else {
            D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: Default::default(),
            }
        },
    };
    let [strength, radius] = shade();
    let floats = [level, constant, strength, radius, 0.1, 0.45];
    let mut words = [0u32; 11];
    for (to, v) in words.iter_mut().zip(floats) {
        *to = v.to_bits();
    }
    let size = seen.map_or([of.Width as u32, of.Height], |d| [d.Width as u32, d.Height]);
    words[6] = size[0];
    words[7] = size[1];
    // The first radiance dispatch owns initialization of the history.
    let fresh = role == Role::Radiance && !KEPT.load(Ordering::Relaxed);
    words[8] = (if fresh { 1.0f32 } else { 0.04f32 }).to_bits();
    words[9] = 2.5f32.to_bits();
    // AURA 1.1.2, by_place: use the camera's view of the sky to reject
    // false outdoor light. A missing grid must never darken the scene.
    let scene_open = if matches!(role, Role::Resolve | Role::ResolveCheckerboard | Role::Miss)
        && crate::rtproxy::voxels_on()
    {
        crate::rtproxy::outdoors().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0))
    } else { None };
    if let Some(open) = scene_open {
        static GRID: Once = Once::new();
        GRID.call_once(|| note_pass(format_args!("GTX enclosure grid ready, open={open:.2}")));
    }
    words[10] = scene_open.unwrap_or(-1.0).to_bits();
    list.keep(&pass.views);
    list.keep(&pass.cells);
    list.keep(&pass.points);
    list.keep(image);
    if let Some(depth) = depth {
        list.keep(depth);
    }
    crate::cardzones::mark(list, 0xA3B1_E470, || "layer: the stand-in for the indirect light".into());
    let l = &list.list;
    // SAFETY: an open list; slots of our heap, the pair not reused while
    // the frames in flight can read it; the title's program has just used
    // both textures, so they are in the states these views need; buffers
    // the list keeps.
    unsafe {
        host.device.CreateShaderResourceView(depth, Some(&depth_view), cpu(0));
        host.device.CreateUnorderedAccessView(image, None::<&ID3D12Resource>, Some(&image_view), cpu(1));
        uav_barrier(l, image);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, table);
        l.SetComputeRootUnorderedAccessView(2, pass.cells.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(3, pass.points.GetGPUVirtualAddress());
        let run = |pso: &ID3D12PipelineState, x, y, z, barrier_target: &ID3D12Resource| {
            l.SetPipelineState(pso);
            l.Dispatch(x, y, z);
            uav_barrier(l, barrier_target);
        };
        match role {
            Role::Radiance => {
                run(&pass.keep, 4, 5, 1, &pass.cells);
                run(&pass.mean, 1, 1, 1, &pass.cells);
                KEPT.store(true, Ordering::Relaxed);
            }
            Role::Resolve | Role::ResolveCheckerboard => {
                if constant == 0.0 {
                    run(&pass.place, 4, 5, 1, &pass.cells);
                    run(&pass.enclosure, 1, 1, 1, &pass.cells);
                    run(&pass.gather, 20, 12, 1, &pass.points);
                    surface::note_resolve();
                    GATHERED.store(true, Ordering::Relaxed);
                }
                run(&pass.raise, of.Width.div_ceil(8) as u32, of.Height.div_ceil(8), 1, image);
            }
            Role::Miss => {
                // The resolve's points of the frame before (its light only:
                // the depth read is this frame's); gathered here only until
                // the resolve has gathered them once.
                if !GATHERED.load(Ordering::Relaxed) {
                    run(&pass.place, 4, 5, 1, &pass.cells);
                    run(&pass.enclosure, 1, 1, 1, &pass.cells);
                    run(&pass.gather, 20, 12, 1, &pass.points);
                }
                run(&pass.reflect, of.Width.div_ceil(8) as u32, of.Height.div_ceil(8), 1, image);
            }
            Role::ScreenSpace => {
                run(&pass.screen, of.Width.div_ceil(8) as u32, of.Height.div_ceil(8), 1, image);
            }
            Role::FogComposite | Role::Scatter | Role::ScatterIndirect | Role::AlphaOit | Role::Diffusion => {
                let pso = if role == Role::Diffusion { &pass.diffusion } else { &pass.composite };
                run(pso, of.Width.div_ceil(8) as u32, of.Height.div_ceil(8), 1, image);
            }
            Role::Air | Role::AirProbe | Role::AlphaSky => {
                if is_3d {
                    let pso = if of.Format == RADIANCE_FORMAT { &pass.air3 } else { &pass.air4 };
                    run(
                        pso,
                        of.Width.div_ceil(8) as u32,
                        of.Height.div_ceil(8),
                        u32::from(of.DepthOrArraySize).div_ceil(4),
                        image,
                    );
                } else {
                    let pso = if of.Format == RADIANCE_FORMAT { &pass.air2_3 } else { &pass.air2_4 };
                    run(pso, of.Width.div_ceil(8) as u32, of.Height.div_ceil(8), 1, image);
                }
            }
        }
    }
    SAID[role as usize].call_once(|| {
        tracing::info!(
            ?role, width = of.Width, height = of.Height, depth = of.DepthOrArraySize,
            format = of.Format.0, level, constant, "a stand-in for the indirect light"
        );
        note_pass(format_args!("{role:?} {}x{}x{} format={} level={level}", of.Width, of.Height, of.DepthOrArraySize, of.Format.0));
    });
    true
}

#[cfg(test)]
mod readback;
#[cfg(test)]
mod voxel_test;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert_eq!(parse(None), Set::Estimate(1.05));
        assert_eq!(parse(Some("")), Set::Off);
        assert_eq!(parse(Some("off")), Set::Off);
        assert_eq!(parse(Some("0")), Set::Off);
        assert_eq!(parse(Some("0.8")), Set::Estimate(0.8));
        assert_eq!(parse(Some(" 1.8 ")), Set::Estimate(1.8));
        assert_eq!(parse(Some("constant:0.3")), Set::Constant(0.3));
        assert_eq!(parse(Some("constant:nan")), Set::Off);
    }

    #[test]
    fn ambient_off_while_host_ray_tracing_is_ready() {
        assert!(!on_with(Set::Estimate(SHARE), true));
        assert!(!on_with(Set::Constant(0.3), true));
        assert!(on_with(Set::Estimate(SHARE), false));
        assert!(!on_with(Set::Off, false));
    }

    #[test]
    fn air_settings() {
        assert_eq!(parse_air(None), Some(AIR_CAP));
        assert_eq!(parse_air(Some("")), None);
        assert_eq!(parse_air(Some("off")), None);
        assert_eq!(parse_air(Some(" 1.5 ")), Some(1.5));
        assert_eq!(parse_air(Some("-1")), None);
        assert_eq!(parse_air(Some("nan")), None);
    }

    #[test]
    fn specular_settings() {
        assert_eq!(parse_reflected(None), REFLECTED);
        assert_eq!(parse_reflected(Some("")), REFLECTED);
        assert_eq!(parse_reflected(Some(" 0.3 ")), 0.3);
        assert_eq!(parse_reflected(Some("0")), 0.0);
        assert_eq!(parse_reflected(Some("-1")), REFLECTED);
        assert_eq!(parse_reflected(Some("nan")), REFLECTED);
        assert!(parse_specular_fill(true, None));
        assert!(!parse_specular_fill(true, Some(" 0 ")));
        assert!(!parse_specular_fill(false, None));
        assert!(parse_specular_fill(false, Some("1")));
        assert!(parse_specular_fill(true, Some("invalid")));
    }

    #[test]
    fn roles_by_name() {
        assert_eq!(role(b"..CS_ScreenProbes_TemporalResolve_a911b49c_Wrapped.."), Some(Role::Resolve));
        assert_eq!(light_at(role(b"CS_ScreenProbes_TemporalResolve_a911b49c_Wrapped").unwrap()), (1, 176));
        assert_eq!(light_at(role(b"CS_ScreenProbes_TemporalResolve_CB_a1c765aa_Wrapped").unwrap()), (1, 184));
        assert_eq!(role(b"..CS_CacheScreenSpaceRadiance_eed2fc35.."), Some(Role::Radiance));
        assert_eq!(role(b"CS_TemporalResolve"), None);
        assert_eq!(role(b"..CS_RayMiss_de6b91a6_Wrapped.."), Some(Role::Miss));
        assert_eq!(role(b"CS_ResolveScreenSpace_ed816b5d_Wrapped"), Some(Role::ScreenSpace));
        assert_eq!(role(b"CS_ResolveScreenSpace_GBufferSSR_ed816b5d_Wrapped"), Some(Role::ScreenSpace));
        assert_eq!(role(b"CS_ResolveScreenSpace_Water_ed816b5d_Wrapped"), None);
        assert_eq!(role(b"CS_ResolveScreenSpace_zzz16b5d_Wrapped"), None);
        assert_eq!(role(b"CS_RayPrePass_Opaque_SSR_a80bdf75_Wrapped"), None);
        assert_eq!(role(b"..CS_SpatialFilterAlpha_08e7839f_Wrapped.."), Some(Role::AirProbe));
        assert_eq!(role(b"..CS_GatherAndShadeAlpha_Fallback_2ac320bb_Wrapped.."), Some(Role::AirProbe));
        assert_eq!(role(b"..CS_RayMiss_Volumetrics_3c5d8c00_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_ResolveVolumetrics_a82a83f4_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_ProcessScatteringVolume_bdc109a3_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"CS_ApplyCombinedDeferred_1e5750b4_Wrapped"), Some(Role::FogComposite));
        assert_eq!(role(b"CS_ApplyCombinedDeferredAddFogMod_1e5750b4_Wrapped"), Some(Role::FogComposite));
        assert_eq!(role(b"CS_GenerateDiffusionMask_9c2d450c_Wrapped"), Some(Role::Diffusion));
        assert_eq!(role(b"CS_ApplyDiffusionInScattering_4d282595_Wrapped"), Some(Role::Scatter));
        assert_eq!(role(b"CS_IndirectApplyDiffusionInScattering_c909c675_Wrapped"), Some(Role::ScatterIndirect));
        assert_eq!(role(b"CS_ApplyDiffusionInScattering_HeatHaze_4d282595_Wrapped"), Some(Role::Scatter));
        assert_eq!(role(b"CS_IndirectApplyDiffusionInScattering_HeatHaze_c909c675_Wrapped"), Some(Role::ScatterIndirect));
        assert_eq!(role(b"CS_AlphaOitResolve_40c4baa3_Wrapped"), Some(Role::AlphaOit));
        assert_eq!(role(b"CS_DeferredFallbacksAlpha_SkyProbe_99ec4412_Wrapped"), Some(Role::AlphaSky));
        assert_eq!(role(b"CS_IndirectApplyDiffusionInScattering_ffffffff_Wrapped"), Some(Role::ScatterIndirect));
        assert_eq!(role(b"CS_IndirectApplyDiffusionInScattering_zzz0c675_Wrapped"), None);
        assert_eq!(role(b"CS_ApplyCombinedDeferredWater_1e5750b4_Wrapped"), None);
        assert_eq!(role(b"CS_ProcessTransmittanceVolume_bdc109a3_Wrapped"), None);
        assert_eq!(role(b"..CS_ProcessTransmittanceVolume_bdc109a3_Wrapped.."), None);
        assert_eq!(role(b"..CS_AccumulateLocalLightInscatteringVolume_12345678.."), Some(Role::Air));
        assert_eq!(role(b"..CS_TransmissionVolumetrics_bd25dcd5_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_TransmissionVolumetrics_Tiled_ff333313_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_TransmissionVolumetrics_ClearTiles_3020842c_Wrapped.."), None);
        assert_eq!(role(b"..CS_TransmissionVolumetrics_GenerateTiles_e21fc394_Wrapped.."), None);
        assert_eq!(role(b"..CS_TransmissionVolumetricsSubmerged_bbfb2953_Wrapped.."), None);
        assert_eq!(role(b"..CS_TransmissionVolumetricsTemporal_f782a03c_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_TransmissionVolumetricsTemporal_Tiled_60c4612a_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_TransmissionVolumetricsTemporal_VolumePortalsOnly_f782a03c_Wrapped.."), Some(Role::Air));
        assert_eq!(role(b"..CS_TransmissionVolumetricsSubmergedTemporal_112a46ae_Wrapped.."), None);
        assert_eq!(role(b"..CS_ScreenProbe_RayMiss_80a88544_Wrapped.."), None);
    }

    #[test]
    fn only_half_size_opaque_and_alpha_reflections_are_eligible() {
        assert!(reflection_layer(Some(0)) && reflection_layer(Some(1)));
        assert!(!reflection_layer(Some(2)) && !reflection_layer(None));
        let image = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Format: RADIANCE_FORMAT,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            Width: 640,
            Height: 360,
            MipLevels: 1,
            DepthOrArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        assert!(screen_target(&image));
        assert!(!screen_target(&D3D12_RESOURCE_DESC { Format: LIGHT_FORMAT, ..image }));
        assert!(!screen_target(&D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..image }));
        assert!(!screen_target(&D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..image }));
        assert!(reflection_size(&image, &D3D12_RESOURCE_DESC { Width: 1280, Height: 720, ..image }));
        assert!(reflection_size(&image, &D3D12_RESOURCE_DESC { Width: 1279, Height: 721, ..image }));
        assert!(!reflection_size(&image, &image));
    }

    #[test]
    fn depth_planes_are_read_as_floats() {
        assert_eq!(depth_read(DXGI_FORMAT_R32_TYPELESS), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(depth_read(DXGI_FORMAT_D32_FLOAT), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(depth_read(DXGI_FORMAT_R32G8X24_TYPELESS), Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS));
        assert_eq!(depth_read(DXGI_FORMAT_R24G8_TYPELESS), Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS));
        assert_eq!(depth_read(DXGI_FORMAT_R11G11B10_FLOAT), None);
    }

    /// The passes compile with the system's compiler and the host takes them.
    #[test]
    fn the_passes_build() {
        for (part, entry) in [
            ("KEEP", s!("keep")),
            ("KEEP", s!("mean")),
            ("PLACE", s!("place")),
            ("PLACE", s!("enclosure")),
            ("GATHER", s!("gather")),
            ("RAISE", s!("raise")),
            ("RAISE_GTX", s!("raise")),
            ("REFLECT", s!("reflect_light")),
            ("REFLECT_FILL", s!("reflect_light")),
            ("SCREEN", s!("screen")),
            ("AIR3", s!("air3")),
            ("AIR4", s!("air4")),
            ("AIR2_3", s!("air2_3")),
            ("AIR2_4", s!("air2_4")),
            ("COMPOSITE", s!("composite")),
            ("DIFFUSION", s!("diffusion")),
        ] {
            crate::host::compile(&format!("#define {part}\n{SOURCE}\n{}", fog::SOURCE), entry, s!("cs_5_1")).expect(part);
        }
        let Some(host) = host() else {
            return;
        };
        make(&host.device, |bytes| host.uav_buffer(crate::hostmem::Pool::RayTracing, bytes)).expect("the passes");
    }
}
