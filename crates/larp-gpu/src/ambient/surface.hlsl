// Linear HDR at render resolution, before the upscaler accumulates history.
// The input is immutable. Depth and colour use the same jittered texel grid.
#define RS "RootConstants(num32BitConstants=3,b0), DescriptorTable(SRV(t0,numDescriptors=2),UAV(u0)), UAV(u1)"
cbuffer Dimensions : register(b0) { uint2 size; uint queue_index; };
Texture2D<float4> scene : register(t0);
Texture2D<float> depth : register(t1);
RWTexture2D<float4> clean : register(u0);
RWStructuredBuffer<float4> cells : register(u1);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Check the exponent directly. FXC can fold away floating-point NaN checks.
bool invalid_color(float3 rgb) {
    return any((asuint(rgb) & 0x7f800000u) == 0x7f800000u);
}

// Protect coloured sources, including amber bulbs and saturated neon.
float daylight(float3 rgb) {
    float peak = max(rgb.r, max(rgb.g, rgb.b));
    float low = min(rgb.g, rgb.b);
    return smoothstep(0.72, 0.97, low / max(rgb.r, 1e-5))
         * smoothstep(0.28, 0.60, min(rgb.r, low) / max(peak, 1e-5));
}

// Glass can warm the exterior light. A strongly coloured bulb or sign
// still has a much weaker smallest channel than transmitted daylight.
float window_white(float3 rgb) {
    float peak = max(rgb.r, max(rgb.g, rgb.b));
    float white = min(rgb.r, min(rgb.g, rgb.b)) / max(peak, 1e-5);
    // A blue cast through glass reduces red, not the intensity of daylight.
    // Keep saturated signs out of the shoulder and retain the original hue.
    float cool = smoothstep(0.85, 1.05, min(rgb.g, rgb.b) / max(rgb.r, 1e-5));
    return smoothstep(0.30, lerp(0.70, 0.50, cool), white);
}

// Screen radiance and the pre-exposed HDR scene can differ by several
// stops. Measure the current scene, ignoring sky and far windows. The
// band around the median resists a large white patch without jumping by
// half a stop when one sample crosses the median.
groupshared uint histogram[64];
groupshared uint openings[64];
groupshared uint overhead;
groupshared uint horizon;
groupshared uint midground;
// One bit per 4x8 block of the existing meter. Count a patch of sun
// only once per tile, even if it spans multiple brightness bins.
groupshared uint leaf_tiles[64];
[RootSignature(RS)]
[numthreads(16, 16, 1)]
void measure(uint3 tid : SV_GroupThreadID, uint i : SV_GroupIndex) {
    if (i < 64) {
        histogram[i] = 0;
        openings[i] = 0;
        leaf_tiles[i] = 0;
    }
    if (i == 0) { overhead = 0; horizon = 0; midground = 0; }
    GroupMemoryBarrierWithGroupSync();
    // Four interleaved quadrants give a 32x32 meter without another
    // dispatch. A high window can span just one row of the old grid.
    [unroll]
    for (uint t = 0; t < 4; ++t) {
        uint2 sample_at = tid.xy + 16u * uint2(t & 1u, t >> 1);
        uint2 p = ((sample_at * 2 + 1) * size) / 64;
        float z = depth.Load(int3(p, 0));
        if (sample_at.y < 4 && z > 0.009) InterlockedAdd(overhead, 1);
        // Reversed depth. Look for the open horizon over the subject,
        // independently of the previous frame's indoor probe history.
        if (sample_at.y < 8 && z >= 0.0 && z < 0.001) InterlockedAdd(horizon, 1);
        float3 rgb = scene.Load(int3(p, 0)).rgb;
        float y = dot(rgb, LUMA);
        if (invalid_color(rgb) || y <= 1e-6) continue;
        uint bin = (uint)clamp(round(2.0 * log2(y)) + 40.0, 0.0, 63.0);
        if (z > 0.003) InterlockedAdd(histogram[bin], 1);
        // A downward camera or a canopy can hide the entire sky. Count
        // world surfaces 4-33 m out independently of the sky estimate.
        if (z > 0.003 && z < 0.025) InterlockedAdd(midground, 1);
        // Scattered yellow-green daylight on geometry, excluding bright
        // sky, neutral panes, near subjects and small handheld displays.
        if (z > 0.002 && z < 0.028 && rgb.g > 0.76 * rgb.r && rgb.g > 1.08 * rgb.b) {
            uint tile = (sample_at.y / 8u) * 8u + sample_at.x / 4u;
            InterlockedOr(leaf_tiles[bin], 1u << tile);
        }
        if (z < 0.033 && window_white(rgb) > 0.5) InterlockedAdd(openings[bin], 1);
    }
    GroupMemoryBarrierWithGroupSync();
    if (i == 0) {
        uint total = 0, n = 0;
        [loop] for (uint b = 0; b < 64; ++b) total += histogram[b];
        float base = max(cells[ROOM_INDEX].z, 0.004);
        float backlit = 0.0;
        float sunlit = 0.0;
        float covered = 0.0;
        float dappled = 0.0;
        if (total >= 128) {
            uint lo = total * 3u / 8u;
            uint hi = total - lo;
            float sum = 0.0;
            [loop] for (uint j = 0; j < 64; ++j) {
                uint start = clamp(n, lo, hi);
                n += histogram[j];
                sum += (float(j) - 40.0) * float(clamp(n, lo, hi) - start);
                if (n >= hi) break;
            }
            base = exp2(0.5 * sum / float(hi - lo));
            // Count distant whites two to four stops above the room.
            // A single hot pixel cannot lift the shadows of the whole frame.
            float mid = sum / float(hi - lo) + 40.0;
            float bright = 0.0;
            float lit = 0.0;
            float deep = 0.0;
            uint seen_tiles = 0;
            float spread = 0.0;
            [loop] for (uint step = 0; step < 64; ++step) {
                uint k = 63u - step;
                uint tiles = leaf_tiles[k];
                spread += float(countbits(tiles & ~seen_tiles))
                        * smoothstep(2.0, 5.0, float(k) - mid);
                seen_tiles |= tiles;
                float high = smoothstep(4.0, 8.0, float(k) - mid);
                bright += openings[k] * high;
                lit += histogram[k] * high;
                deep += histogram[k] * smoothstep(2.0, 5.0, mid - float(k));
            }
            backlit = smoothstep(4.0, 12.0, bright);
            // Require a broad patch of sunlit geometry as well as distant
            // sky. A sign, a headlight or a bright window alone is insufficient.
            sunlit = smoothstep(0.035, 0.12, lit / float(total));
            // Need both substantial shadows and sunlit geometry. A bright
            // sky alone, a dark room, or a close screen cannot trigger it.
            covered = smoothstep(0.035, 0.105, lit / float(total))
                    * smoothstep(0.04, 0.18, deep / float(total))
                    * smoothstep(0.09, 0.26, float(midground) / 1024.0);
            // If most of the view is shaded, the median itself is in
            // shadow. The old deep-tail test then missed the whole street.
            // Use a spread of sunlit foliage and substantial mid-distance
            // geometry as independent evidence, without needing visible sky.
            dappled = smoothstep(2.0, 6.0, spread)
                    * smoothstep(0.12, 0.33, float(midground) / 1024.0)
                    * smoothstep(0.03, 0.085, lit / float(total));
        }
        // A roof over a bright horizon can have an outdoor probe history.
        // Require both overhead geometry and a bright opening in this frame.
        float shelter = backlit * smoothstep(0.45, 0.85, float(overhead) / 128.0);
        float clear_top = 1.0 - smoothstep(0.42, 0.78, float(overhead) / 128.0);
        float daylight_view = sunlit * clear_top * smoothstep(0.10, 0.36, float(horizon) / 256.0);
        cells[ROOM_INDEX + 1 + queue_index] = float4(base, backlit, shelter, daylight_view);
        cells[ROOM_INDEX + 3 + queue_index] = float4(covered, dappled, 0, 0);
    }
}

// A block of bright pixels can supply all eight neighbours of its centre.
// Keep the two-ring budget. If the inner ring is entirely bright on
// this surface, look past the patch rather than sampling its centre twice.
void repair_cluster(int2 p, float z, float y, float base, float cool, inout float3 rgb) {
    float3 sum = 0;
    float weight = 0;
    uint matched = 0, dark = 0;
    [loop]
    for (int ring = 0; ring < 2; ++ring) {
        int radius = ring == 0 ? 3 : (matched >= 6 && dark == 0 ? 12 : 6);
        [unroll]
        for (uint i = 0; i < 8; ++i) {
            uint k = i + (i >= 4u ? 1u : 0u);
            int2 step = int2(k % 3u, k / 3u) - 1;
            int2 q = p + step * radius;
            if (any(q < 0) || any(q >= int2(size))) continue;
            float d = depth.Load(int3(q, 0));
            // Allow vertical perspective gradient on oblique floors and beds while rejecting real depth edges.
            float tol = z * min(0.20, 0.055 + 0.018 * float(abs(step.y) * radius));
            if (abs(d - z) > tol) continue;
            float3 other = scene.Load(int3(q, 0)).rgb;
            if (invalid_color(other)) continue;
            matched++;
            float v = max(0.0, dot(other, LUMA));
            if (v > min(0.46 * y, 2.0 * base)) continue;
            dark++;
            float w = (radius == 3 ? 2.0 : 1.0) * rcp(1.0 + 3.3 * abs(d - z) / max(tol, 1e-6));
            sum += other * w;
            weight += w;
        }
        if (dark >= 4) break;
    }
    if (dark < 3) return;
    float3 local = sum / max(weight, 1e-6);
    float fraction = float(dark) / float(max(matched, 1u));
    // A streak on a shadowed floor can be much brighter than the floor
    // without reaching the room-wide threshold for an HDR outlier.
    float contrast = y / max(dot(local, LUMA), base * 0.30);
    float mix = smoothstep(0.20, 0.68, fraction) * smoothstep(2.5, 5.0, contrast);
    // Partial support should soften the correction, without bringing an
    // arbitrarily bright specular sample back over the shaded material.
    float a = mix * cool;
    float ref_y = max(dot(local, LUMA), 0.25 * base);
    rgb = lerp(rgb, local, saturate(a * y / lerp(ref_y, y, a)));
}

float3 nearby(int2 p, float3 rgb, float y, float z, float base, float opening_view) {
    float3 sum = 0.0;
    float weights = 0.0;
    uint count = 0, support = 0;
    [unroll]
    for (int i = 0; i < 9; ++i) {
        if (i == 4) continue;
        int2 step = int2(i % 3, i / 3) - 1;
        int2 q = p + step;
        if (any(q < 0) || any(q >= int2(size))) continue;
        float dz = depth.Load(int3(q, 0));
        if (abs(dz - z) > z * (0.045 + 0.022 * abs(float(step.y)))) continue;
        float3 other = scene.Load(int3(q, 0)).rgb;
        if (invalid_color(other)) continue;
        float v = max(dot(other, LUMA), 0.0);
        // A line has support on both sides. A solitary sparkle does not.
        support += v >= 0.45 * y ? 1 : 0;
        float w = rcp(max(v, base));
        sum += other * w;
        weights += w;
        count++;
    }
    float3 result = rgb;
    if (count >= 3 && support < 2) {
        float3 local = sum / max(weights, 1e-6);
        float reference = max(dot(local, LUMA), base * 0.5);
        float spike = smoothstep(2.5, 6.0, y / reference);
        result = lerp(rgb, local, spike);
    }

    float neutral = daylight(result);
    float lum = dot(result, LUMA);
    if (neutral > 0.0 && lum > base * 1.5) {
        repair_cluster(p, z, lum, base, neutral, result);
        lum = dot(result, LUMA);
    }
    float knee = base * 1.85;
    if (lum > knee && neutral > 0.0) {
        float excess = lum - knee;
        float range = base * 1.35;
        // A broad sun patch can fill both sample rings. Interpolating
        // back to raw HDR used to restore 65% of that patch at 6 m.
        // Fade the shoulder itself on distant panes, preserving contrast.
        float pane = opening_view * (1.0 - smoothstep(0.010, 0.017, z));
        float strength = neutral * (1.0 - 0.65 * pane);
        float limit = knee + excess * range / (range + strength * excess);
        result *= limit / lum;
    }
    return result;
}

void filter_color(int2 p, inout float3 rgb, float4 room, float4 exposure, float2 shade_meter) {
    float covered = shade_meter.x;
    float dappled = shade_meter.y;
    if (invalid_color(rgb)) { rgb = 0.0; return; }
    // Stop immediately on an outdoor cut even while the probe history settles.
    // The sky probe can lag a move outside. Cross-check current depth
    // before removing the indoor shoulder over a visible horizon.
    float exterior = exposure.w * smoothstep(0.015, 0.085, room.y);
    float indoor = (1.0 - smoothstep(0.15, 0.90, max(room.x, room.y))) * (1.0 - exterior);
    // Shaded ground can need fill even while windows still need clipping.
    // Do not turn off the indoor highlight repair to lift these shadows.
    float shadow = max(exterior, max(covered, dappled));
    if (room.w <= 0.0 || max(shadow, max(indoor, exposure.z)) < 0.01) return;
    float base = exposure.x;
    float y = dot(rgb, LUMA);
    // Raise the pivot only for shaded surfaces. It never passes the
    // highlight knee at 4x the median. Keep exposure and black unchanged.
    float shade_base = base * lerp(1.0 + 0.45 * covered, 4.0, dappled);
    if (y > 0.0 && y < shade_base && (shadow > 0.0 || indoor * exposure.y > 0.0)) {
        // Monotone fill, anchored at black and at the shadow pivot. Keep
        // distant scenery out of the foreground lift and preserve hue.
        float z = depth.Load(int3(p, 0));
        float world = 1.0 - smoothstep(0.135, 0.20, z);
        float foreground = smoothstep(0.008, 0.028, z);
        float fill = rcp(0.19 + 0.81 * saturate(y / base));
        // Fade out past the road and before a handheld screen. The curve
        // stays monotone, preserves hue and adds no light to pure black.
        float toe = 0.27 - 0.10 * max(covered, dappled);
        float shade = rcp(toe + (1.0 - toe) * (y / shade_base));
        // Include the far curb and hull, fading out before the horizon.
        float near_road = lerp(smoothstep(0.003, 0.012, z),
                               smoothstep(0.002, 0.006, z), dappled);
        // Use the stronger of two monotone curves instead of adding
        // both gains when the camera looks from a porch towards daylight.
        float recovery = max((fill - 1.0) * foreground * indoor * exposure.y,
                             (shade - 1.0) * near_road * shadow);
        rgb *= 1.0 + world * recovery;
        return;
    }
    if (y <= 1.5 * base) return;
    float z = depth.Load(int3(p, 0));
    // Reversed depth with the 0.1 m near plane used by the probe pass.
    // A handheld display inside half a metre has isolated white strokes
    // on a dark plane. The glare filter would replace them with the panel.
    float world = 1.0 - smoothstep(0.135, 0.20, z);
    if (world <= 0.0) return;
    // A bright, nearby subject can stand against a nearly black street.
    // Roll off only its upper range. Keep coloured lamps and the near UI.
    if (covered > 0.0 && z > 0.025 && y > 6.0 * base) {
        float strength = covered * world * smoothstep(0.025, 0.04, z) * window_white(rgb);
        float over = y - 6.0 * base;
        float span = 5.0 * base;
        float limited = 6.0 * base + over * span / (span + over);
        rgb *= lerp(1.0, limited / y, strength);
        y = dot(rgb, LUMA);
    }
    // Under an awning, only correct nearby geometry. Water and sky
    // outside the railing retain the outdoor response.
    float cover = max(indoor, exposure.z * smoothstep(0.008, 0.020, z));
    float near_surface = smoothstep(0.0025, 0.00625, z) * cover;
    float opening_view = 1.0 - smoothstep(0.020, 0.036, z);
    // The isolated-pixel test runs before the cluster test. Reject saturated
    // sources here too, before eight neighbour reads can replace a small
    // coloured detail with the surrounding material.
    if (near_surface > 0.0 && daylight(rgb) > 0.0) {
        // Keep the local outlier threshold above the raised shadow pivot.
        // The distant window shoulder below still uses the original median.
        float local_base = base * (1.0 + 3.0 * dappled);
        float3 repaired = nearby(p, rgb, y, z, local_base, opening_view);
        // Interpolate in reciprocal luminance across the coverage boundary.
        // A tiny fraction of the unbounded HDR sample otherwise dominates
        // an already repaired patch on the floor just inside a doorway.
        float fixed_y = max(dot(repaired, LUMA), base * 0.25);
        float weight = near_surface * y / lerp(min(y, fixed_y), y, near_surface);
        rgb = lerp(rgb, repaired, saturate(weight) * world);
    }
    // A glass pane has depth even when it shows the same sky as an open door.
    // Compress once, after the geometry blend. Blending unbounded HDR back
    // afterwards made panes flash white whenever the room was partly open.
    if (opening_view <= 0.0 || indoor < 0.01) return;
    float lum = dot(rgb, LUMA);
    float excess = lum - 4.0 * base;
    if (excess <= 0.0) return;
    float strength = indoor * opening_view * window_white(rgb);
    if (strength <= 0.0) return;
    // Compress the top of the range more for a backlit interior, leaving
    // moderate daylight and the full outdoor curve unchanged.
    float range = lerp(3.0, 1.4, exposure.y) * base;
    float limited = 4.0 * base + excess * range / (range + strength * excess);
    rgb *= limited / lum;
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (any(at.xy >= size)) return;
    float4 c = scene.Load(int3(at.xy, 0));
    filter_color(at.xy, c.rgb, cells[ROOM_INDEX], cells[ROOM_INDEX + 1 + queue_index],
                 cells[ROOM_INDEX + 3 + queue_index].xy);
    clean[at.xy] = c;
}
