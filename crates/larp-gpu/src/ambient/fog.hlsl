#if defined(COMPOSITE) || defined(DIFFUSION)
// Fade out toward the exterior, including the far side of windows. The
// depth weights from place() are interpolated to avoid a visible tile grid.
float interior(float2 uv) {
    float4 room = cells[3 * CELLS + 1];
    float2 p = uv * float2(CX, CY) - 0.5;
    int2 corner = int2(floor(p));
    float2 f = frac(p);
    float weight = 0;
    [unroll]
    for (int k = 0; k < 4; ++k) {
        int2 step = int2(k & 1, k >> 1);
        int2 q = clamp(corner + step, int2(0, 0), int2(CX-1, CY-1));
        float cell_weight = cells[2 * CELLS + 1 + q.y * CX + q.x].z;
        float2 w = lerp(1.0 - f, f, float2(step));
        weight += w.x * w.y * cell_weight;
    }
    return room.w > 0.0 ? weight * (1.0 - smoothstep(0.15, 0.90, room.x)) : 0.0;
}
#endif

#ifdef COMPOSITE
RWTexture2D<float4> fogged : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void composite(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    if (cells[3 * CELLS + 1].x >= 0.90) return;
    float4 prior = input_image.Load(int3(at.xy, 0));
    float4 current = fogged[at.xy];
    // Indirect dispatches can touch only a few tiles. Do not write
    // untouched pixels back or change their half-float representation.
    if (all(asuint(prior) == asuint(current))) return;
    float indoor = interior((at.xy + 0.5) / float2(width, height));
    if (indoor <= 0.0) return;
    if (any((asuint(prior.rgb) & 0x7f800000u) == 0x7f800000u)) return;
    if (any((asuint(current.rgb) & 0x7f800000u) == 0x7f800000u)) {
        fogged[at.xy] = prior;
        return;
    }
    // Scale both the loss of contrast and the added light. A bright shaft
    // over a dark subject must not dominate the original surface colour.
    float before = max(dot(prior.rgb, LUMA), 0.0);
    float added = dot(current.rgb, LUMA) - before;
    float base = max(cells[3 * CELLS + 1].z, 0.004);
    float allowance = level * (0.065 * base + 0.045 * before);
    // Blend the weight first. Mixing the original HDR result back in after
    // the limit let unbounded shafts through when a doorway was partly open.
    float amount = lerp(1.0, saturate(0.22 * level), indoor);
    if (added > 0.0) amount *= allowance / max(allowance + indoor * amount * added, 1e-6);
    // Alpha carries the corresponding luminance blend on this pass.
    fogged[at.xy] = lerp(prior, current, amount);
}
#endif

#ifdef DIFFUSION
RWTexture2D<float> blur_weight : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void diffusion(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    float indoor = interior((at.xy + 0.5) / float2(width, height));
    if (indoor <= 0.0) return;
    float w = blur_weight[at.xy];
    float cap = 0.11 * level;
    if (w > 0.0) blur_weight[at.xy] = lerp(w, w * cap / max(cap + w, 1e-6), indoor);
}
#endif
