// SPDX-License-Identifier: GPL-3.0-or-later
// Primary_GatherVBuffer_WithFar, Tier 1.0 fallback. Adapted from
// KevinVenancio's AURA #55 (nogueiraaaabb/aura, 1c6ac1a).
// Rebuild alongside this file with the Windows SDK DXC:
// dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect 3592426e3e9142d8.compute.hlsl -Fo 3592426e3e9142d8.compute.dxil
//
// When there is no usable ray query, an empty probe must not become sky.
// Keep the native dispatch, user-data layout and mirrored atlas borders.
// Write the invalid surface branch of shaders/replace/3592426e3e9142d8.compute.hlsl.
// No ray, streaming feedback, atomic counter or material writes are needed.

#include "../replace/view_heap_layout.hlsli"

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);
cbuffer UserData : register(b0, space0) { uint4 words[5]; };

static const uint LAST_ELEMENT = 134217727u;

uint slot(uint table, uint offset)
{
    return table_lists.Load(((table + offset) >> 5u) << 2u);
}

[WaveSize(32)]
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID)
{
    uint table0 = words[1].x, table1 = words[1].y;
    uint wave = words[3].x + group.x; // USER_GROUP_BASE, including split indirect dispatches.
    uint lane = WaveGetLaneIndex();

    uint config_slot = slot(table0, 640u);
    uint shift = view_shifts.Load(min(config_slot, 2097151u) << 2u);
    ByteAddressBuffer config = ResourceDescriptorHeap[min(config_slot, NULL_SLOT)];
    uint side = config.Load((shift + 1416u) & ~3u);
    uint waves_per_probe = side * side / 32u;
    uint waves_per_row = side / 8u;
    if (waves_per_probe == 0u || waves_per_row == 0u) return;

    // Each wave covers one 8 by 4 block of the probe from the active list.
    Buffer<float4> active = ResourceDescriptorHeap[min(slot(table1, 0u), NULL_SLOT)];
    uint probe = asuint(active.Load(min(wave / waves_per_probe, LAST_ELEMENT)).y);
    uint block = wave % waves_per_probe;
    uint x = (block % waves_per_row) * 8u + lane % 8u;
    uint y = (block / waves_per_row) * 4u + lane / 8u;
    uint texel = (side * probe + y) * side + x;

    // Preserve the packed bits of the two native records (six and three words).
    RWBuffer<float4> surface = ResourceDescriptorHeap[min(slot(table1, 320u), NULL_SLOT)];
    uint first = texel * 6u;
    surface[min(first, LAST_ELEMENT)] = 0.0f.xxxx;
    surface[min(first + 1u, LAST_ELEMENT)] = 0.0f.xxxx;
    surface[min(first + 2u, LAST_ELEMENT)] = asfloat(33u).xxxx;
    surface[min(first + 3u, LAST_ELEMENT)] = asfloat(132u).xxxx;
    surface[min(first + 4u, LAST_ELEMENT)] = 0.0f.xxxx;
    surface[min(first + 5u, LAST_ELEMENT)] = 0.0f.xxxx;

    // The depth atlas has 128 probes per row. Mirror each edge and write
    // its opposite corners so no previous-frame depth survives filtering.
    RWTexture2D<float4> atlas = ResourceDescriptorHeap[min(slot(table1, 480u), NULL_SLOT)];
    uint2 origin = uint2(probe % 128u, probe / 128u) * (side + 2u);
    atlas[origin + uint2(x + 1u, y + 1u)] = 0.0f.xxxx;
    if (x == 0u || x == side - 1u) {
        atlas[origin + uint2(x == 0u ? 0u : side + 1u, side - y)] = 0.0f.xxxx;
        if (y == 0u || y == side - 1u)
            atlas[origin + uint2(x == 0u ? side + 1u : 0u, y == 0u ? side + 1u : 0u)] = 0.0f.xxxx;
    }
    if (y == 0u || y == side - 1u)
        atlas[origin + uint2(side - x, y == 0u ? 0u : side + 1u)] = 0.0f.xxxx;

    // No-hit V-buffer: invalid material 1023, invalid instance, no flags.
    RWBuffer<float4> visibility = ResourceDescriptorHeap[min(slot(table1, 224u), NULL_SLOT)];
    uint base = texel * 3u;
    visibility[min(base, LAST_ELEMENT)] = asfloat(0xf8003c00u).xxxx;
    visibility[min(base + 1u, LAST_ELEMENT)] = asfloat(0xfffe03ffu).xxxx;
    visibility[min(base + 2u, LAST_ELEMENT)] = asfloat(0x0ffff800u).xxxx;
}
