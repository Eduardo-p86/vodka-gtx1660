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
    return smoothstep(0.30, 0.70, min(rgb.r, min(rgb.g, rgb.b)) / max(peak, 1e-5));
}

// Screen radiance and the pre-exposed HDR scene can differ by several
// stops. Measure the current scene, ignoring sky and far windows. The
// band around the median resists a large white patch without jumping by
// half a stop when one sample crosses the median.
groupshared uint histogram[64];
groupshared uint openings[64];
[RootSignature(RS)]
[numthreads(16, 16, 1)]
void measure(uint3 tid : SV_GroupThreadID, uint i : SV_GroupIndex) {
    if (i < 64) {
        histogram[i] = 0;
        openings[i] = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    uint2 p = ((tid.xy * 2 + 1) * size) / 32;
    float3 rgb = scene.Load(int3(p, 0)).rgb;
    float y = dot(rgb, LUMA);
    if (!invalid_color(rgb) && y > 1e-6) {
        uint bin = (uint)clamp(round(2.0 * log2(y)) + 40.0, 0.0, 63.0);
        float z = depth.Load(int3(p, 0));
        if (z > 0.003) {
            InterlockedAdd(histogram[bin], 1);
        }
        // A glass pane or a sunlit terrace may have its own depth.
        if (z < 0.033 && window_white(rgb) > 0.5) {
            InterlockedAdd(openings[bin], 1);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (i == 0) {
        uint total = 0, n = 0;
        [loop] for (uint b = 0; b < 64; ++b) total += histogram[b];
        float base = max(cells[ROOM_INDEX].z, 0.004);
        float backlit = 0.0;
        if (total >= 32) {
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
            [loop] for (uint k = 0; k < 64; ++k)
                bright += openings[k] * smoothstep(4.0, 8.0, float(k) - mid);
            backlit = smoothstep(1.0, 10.0, bright);
        }
        cells[ROOM_INDEX + 1 + queue_index] = float4(base, backlit, 0, 1);
    }
}

// A block of bright pixels can supply all eight neighbours of its centre.
// Take two wider rings and reconstruct only from darker samples at a
// matching depth. Never sample a bright window behind the foreground.
void repair_cluster(int2 p, float z, float y, float base, float cool, inout float3 rgb) {
    float3 sum = 0;
    float weight = 0;
    uint matched = 0, dark = 0;
    [loop]
    for (int radius = 3; radius <= 6; radius += 3) {
        [unroll]
        for (uint i = 0; i < 8; ++i) {
            uint k = i + (i >= 4u ? 1u : 0u);
            int2 step = int2(k % 3u, k / 3u) - 1;
            int2 q = p + step * radius;
            if (any(q < 0) || any(q >= int2(size))) continue;
            float d = depth.Load(int3(q, 0));
            // Allow vertical perspective gradient on oblique floors and beds while rejecting real depth edges.
            float tol = z * (0.055 + 0.018 * float(abs(step.y) * radius));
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
    float contrast = y / max(dot(local, LUMA), base * 0.55);
    float mix = smoothstep(0.20, 0.68, fraction) * smoothstep(2.5, 5.0, contrast);
    rgb = lerp(rgb, local, mix * cool);
}

void filter_color(int2 p, inout float3 rgb, float4 room, float2 exposure) {
    if (invalid_color(rgb)) { rgb = 0.0; return; }
    // Stop immediately on an outdoor cut even while the probe history settles.
    float indoor = 1.0 - smoothstep(0.15, 0.90, max(room.x, room.y));
    if (room.w <= 0.0 || indoor < 0.01) return;
    float base = exposure.x;
    float y = dot(rgb, LUMA);
    if (exposure.y > 0.0 && y < base) {
        // Lift a backlit subject without raising black or flattening the
        // middle tones. Keep the curve monotone even at full strength.
        float shadow = saturate(1.0 - y / base);
        rgb *= 1.0 + 1.70 * indoor * exposure.y * shadow * shadow;
        return;
    }
    // Low and middle tones do not need a neighbourhood search.
    if (y <= 1.5 * base) return;
    float z = depth.Load(int3(p, 0));
    // Reversed Z, nominal near plane 0.1 m. Window glass panes and sunlit terraces (z < 0.036, >2.8 m)
    // still get daylight compression while skipping neighbourhood inpainting below 16..40 m.
    float near_surface = smoothstep(0.0025, 0.00625, z);
    float opening_view = 1.0 - smoothstep(0.020, 0.036, z);
    float3 distant = rgb;
    if (opening_view > 0.0 && y > 4.0 * base) {
        float excess = y - 4.0 * base;
        float range = 4.5 * base;
        float strength = indoor * opening_view * window_white(rgb);
        if (strength > 0.0) {
            float limited = 4.0 * base + excess * range / (range + strength * excess);
            distant *= limited / y;
        }
    }
    if (near_surface <= 0.0) { rgb = distant; return; }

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
    if (neutral > 0.0 && lum > base * 2.0) {
        repair_cluster(p, z, lum, base, neutral, result);
        lum = dot(result, LUMA);
    }
    float knee = base * 1.85;
    if (lum > knee && neutral > 0.0) {
        float excess = lum - knee;
        float range = base * 1.35;
        float limit = knee + excess * range / (range + excess);
        result *= lerp(1.0, limit / lum, neutral * (1.0 - 0.65 * opening_view));
        lum = dot(result, LUMA);
    }
    if (opening_view > 0.0 && lum > 4.0 * base) {
        float excess = lum - 4.0 * base;
        float range = 4.5 * base;
        float strength = opening_view * window_white(result);
        if (strength > 0.0) {
            float limited = 4.0 * base + excess * range / (range + strength * excess);
            result *= limited / lum;
        }
    }
    rgb = lerp(distant, lerp(rgb, result, indoor), near_surface);
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (any(at.xy >= size)) return;
    float4 c = scene.Load(int3(at.xy, 0));
    filter_color(at.xy, c.rgb, cells[ROOM_INDEX], cells[ROOM_INDEX + 1 + queue_index].xy);
    clean[at.xy] = c;
}
