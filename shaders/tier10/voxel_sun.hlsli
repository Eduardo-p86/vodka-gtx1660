// Shadow test adapted from AURA v1.1.2 (nogueiraaaabb/aura 9e62925,
// emit/intersect.rs, voxel_march), GPL-3.0-or-later. Build from repository root:
// dxc -T cs_6_6 -E main -O3 -Qstrip_debug -Qstrip_reflect -DGTX_VOXEL_SUN=1 -Fo shaders/tier10/f607780aa8e502d0.compute.dxil shaders/replace/f607780aa8e502d0.compute.hlsl
// Layout comes from rtproxy.rs. On initial frames, disabled mode and
// missing grids the zero header selects the original Tier 1.0 miss.
ByteAddressBuffer scene_grid : register(t247, space1);

bool sun_blocked(float3 origin, float3 direction, float extent) {
    uint4 header = scene_grid.Load4(0);
    [branch] if (header.w != 1u) return false;
    float3 config = asfloat(scene_grid.Load3(16));
    float step_m = max(config.y, 0.05);
    float end_m = min(min(config.z, extent), 64.0);
    float3 start = origin + asfloat(header.xyz);
    // Clip the ray to the box before marching. A probe can be far outside it.
    if (!all(abs(start) < 1e6) || !all(abs(direction) <= 1.01) || !(extent > 0)) return false;
    const float3 half_box = float3(32.0, 32.0, 16.0);
    float3 inv = rcp(float3(abs(direction.x) < 1e-7 ? 1e-7 : direction.x,
                            abs(direction.y) < 1e-7 ? 1e-7 : direction.y,
                            abs(direction.z) < 1e-7 ? 1e-7 : direction.z));
    float3 lo = (-half_box - start) * inv;
    float3 hi = (half_box - start) * inv;
    float3 near_t = min(lo,hi), far_t = max(lo,hi);
    float t = max(config.x, max(near_t.x, max(near_t.y, near_t.z)));
    end_m = min(end_m, min(far_t.x, min(far_t.y, far_t.z)));
    [loop] for (; t < end_m; t += step_m) {
        int3 cell = int3(floor((start + t * direction) * 2.0)) + int3(64,64,32);
        if (any(uint3(cell) >= uint3(128,128,64))) continue;
        uint i = (uint(cell.z) << 14) | (uint(cell.y) << 7) | uint(cell.x);
        if ((scene_grid.Load(32u + 4u * (i >> 5)) & (1u << (i & 31u))) != 0u) return true;
    }
    return false;
}
