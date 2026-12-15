// Linear HDR at render resolution, before the upscaler accumulates history.
// The input is immutable. Depth and colour use the same jittered texel grid.
#define RS "RootConstants(num32BitConstants=2,b0), DescriptorTable(SRV(t0,numDescriptors=2),UAV(u0)), UAV(u1)"
cbuffer Dimensions : register(b0) { uint2 size; };
Texture2D<float4> scene : register(t0);
Texture2D<float> depth : register(t1);
RWTexture2D<float4> clean : register(u0);
RWStructuredBuffer<float4> cells : register(u1);
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Check the exponent directly. FXC can fold away floating-point NaN checks.
bool invalid_color(float3 rgb) {
    return any((asuint(rgb) & 0x7f800000u) == 0x7f800000u);
}

void filter_color(int2 p, inout float3 rgb, float4 room) {
    if (invalid_color(rgb)) { rgb = 0.0; return; }
    float indoor = 1.0 - saturate(room.x);
    if (room.w <= 0.0 || indoor < 0.01) return;
    float y = dot(rgb, LUMA);
    float base = max(room.z, 0.004);
    // Low and middle tones do not need a neighbourhood search.
    if (y <= 1.5 * base) return;
    float z = depth.Load(int3(p, 0));
    // Reversed Z, nominal near plane 0.1 m. Do not darken the sky or
    // a distant view through an opening.
    float near_surface = smoothstep(0.0025, 0.00625, z);
    if (near_surface <= 0.0) return;

    float3 sum = 0.0;
    float weights = 0.0;
    uint count = 0, support = 0;
    [unroll]
    for (int i = 0; i < 9; ++i) {
        if (i == 4) continue;
        int2 q = p + int2(i % 3, i / 3) - 1;
        if (any(q < 0) || any(q >= int2(size))) continue;
        float dz = depth.Load(int3(q, 0));
        if (abs(dz - z) > z * 0.045) continue;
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

    // Broad cool-white patches can pass a spatial outlier test. Compress
    // just their excess energy, keeping fabric gradients and warm light.
    float lum = dot(result, LUMA);
    float knee = base * 3.5;
    if (lum > knee) {
        float neutral = smoothstep(0.72, 0.98, min(result.g, result.b) / max(result.r, 1e-5));
        float excess = lum - knee;
        float limit = knee + excess * knee / (knee + excess);
        result *= lerp(1.0, limit / lum, neutral);
    }
    rgb = lerp(rgb, result, indoor * near_surface);
}

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    if (any(at.xy >= size)) return;
    float4 c = scene.Load(int3(at.xy, 0));
    filter_color(at.xy, c.rgb, cells[ROOM_INDEX]);
    clean[at.xy] = c;
}
