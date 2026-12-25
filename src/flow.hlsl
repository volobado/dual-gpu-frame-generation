// Frame generation: bidirectional motion search over a luma pyramid.
// A block's vector v is the full shift over one source frame (in pixels of its level),
// searched symmetrically: old frame at p - v/2, new frame at p + v/2.
cbuffer P : register(b0) {
    uint2 size;      // output size (for the search: luma level size)
    uint2 src;       // input size / parent grid size
    float t;         // position between frames 0..1
    float splitX;    // compare line in pixels, <0 = off
    uint flags;      // 1 = has parent level, 2 = show vectors
    float sharp;     // upscaling sharpness
    float4 hudRect;  // text x, y, width, height
};
SamplerState lin : register(s0);
#define BLOCK 4

float lum(float3 c) { return dot(c, float3(0.299, 0.587, 0.114)); }

#ifdef K_LUMA
Texture2D<float4> A : register(t0);
RWTexture2D<float> O : register(u0);
[numthreads(8,8,1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    O[p] = lum(A.SampleLevel(lin, (float2(p) + 0.5) / float2(size), 0).rgb);
}
#endif

#ifdef K_DOWN
Texture2D<float> A : register(t0);
RWTexture2D<float> O : register(u0);
[numthreads(8,8,1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    O[p] = A.SampleLevel(lin, (float2(p) + 0.5) / float2(size), 0);
}
#endif

#ifdef K_SEARCH
Texture2D<float> A : register(t0);
Texture2D<float> B : register(t1);
Texture2D<float2> Parent : register(t2);
RWTexture2D<float2> O : register(u0);

// 8x8 window around a 4x4 block: the overlap makes the motion field smoother.
float sad(float2 c, float2 v) {
    float2 inv = 1.0 / float2(size);
    float2 a = (c - v * 0.5) * inv, b = (c + v * 0.5) * inv;
    float s = 0;
    [unroll] for (int y = 0; y < 4; y++) [unroll] for (int x = 0; x < 4; x++) {
        float2 d = (float2(x, y) * 2 - 3) * inv;
        s += abs(A.SampleLevel(lin, a + d, 0) - B.SampleLevel(lin, b + d, 0));
    }
    return s / 16.0;
}
[numthreads(8,8,1)] void main(uint2 g : SV_DispatchThreadID) {
    uint2 grid = (size + BLOCK - 1) / BLOCK;
    if (any(g >= grid)) return;
    float2 c = (float2(g) + 0.5) * BLOCK;
    float2 best = 0, pred = 0;
    float cost = sad(c, 0) - 0.002;             // prefer no motion: keeps the game UI steady
    if (flags & 1) {
        int2 pg = int2(g / 2);
        pred = 2 * Parent[min(uint2(pg), src - 1)];
        [unroll] for (int j = -1; j <= 1; j++) [unroll] for (int i = -1; i <= 1; i++) {
            float2 v = 2 * Parent[uint2(clamp(pg + int2(i, j), int2(0, 0), int2(src) - 1))];
            float s = sad(c, v) + 0.0004 * length(v - pred);
            if (s < cost) { cost = s; best = v; }
        }
    } else {
        // Coarsest level: full search.
        [loop] for (int j = -7; j <= 7; j++) [loop] for (int i = -10; i <= 10; i++) {
            float2 v = float2(i, j);
            float s = sad(c, v) + 0.0006 * length(v);
            if (s < cost) { cost = s; best = v; }
        }
    }
    [loop] for (float st = 1.0; st > 0.4; st *= 0.5) {
        float2 o = best;
        [loop] for (int k = 0; k < 9; k++) {
            if (k == 4) continue;
            float2 v = o + st * float2(k % 3 - 1, k / 3 - 1);
            float s = sad(c, v) + 0.0004 * length(v - pred);
            if (s < cost) { cost = s; best = v; }
        }
    }
    O[g] = best;
}
#endif

#ifdef K_MEDIAN
Texture2D<float2> A : register(t0);
RWTexture2D<float2> O : register(u0);
[numthreads(8,8,1)] void main(uint2 g : SV_DispatchThreadID) {
    if (any(g >= size)) return;
    float2 n[9];
    [unroll] for (int i = 0; i < 9; i++)
        n[i] = A[uint2(clamp(int2(g) + int2(i % 3 - 1, i / 3 - 1), int2(0, 0), int2(size) - 1))];
    float low = 1e9; float2 r = n[4];
    [unroll] for (int a = 0; a < 9; a++) {
        float s = 0;
        [unroll] for (int b = 0; b < 9; b++) s += length(n[a] - n[b]);
        if (s < low) { low = s; r = n[a]; }
    }
    O[g] = r;
}
#endif

#ifdef K_WARP
Texture2D<float4> A : register(t0);
Texture2D<float4> B : register(t1);
Texture2D<float2> F : register(t2);
RWTexture2D<unorm float4> O : register(u0);
[numthreads(8,8,1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    float3 olda = A[p].rgb, newb = B[p].rgb;
    if (splitX >= 0 && float(p.x) < splitX) { O[p] = float4(olda, 1); return; }
    if (t <= 0.0) { O[p] = float4(olda, 1); return; }
    if (t >= 1.0) { O[p] = float4(newb, 1); return; }
    float2 inv = 1.0 / float2(size), pos = float2(p) + 0.5;
    float2 cell = pos / (2.0 * BLOCK);          // the field is at half resolution
    float bestCost = 1e9; float3 ca = olda, cb = newb; float2 bv = 0;
    // Candidates: nearest blocks, the smooth field and "nothing moves".
    [unroll] for (int i = 0; i < 6; i++) {
        float2 v; float pen = 0.02;
        if (i < 4) v = 2 * F[uint2(clamp(int2(floor(cell - 0.5)) + int2(i & 1, i >> 1), int2(0, 0), int2(src) - 1))];
        else if (i == 4) { v = 2 * F.SampleLevel(lin, cell / float2(src), 0); pen = 0; }
        else { v = 0; pen = 0.01; }
        float3 a = A.SampleLevel(lin, (pos - t * v) * inv, 0).rgb;
        float3 b = B.SampleLevel(lin, (pos + (1 - t) * v) * inv, 0).rgb;
        float3 d = abs(a - b);
        float cst = max(d.r, max(d.g, d.b)) + pen;
        if (cst < bestCost) { bestCost = cst; ca = a; cb = b; bv = v; }
    }
    // Where the frames disagree (occlusions, flashes), use the closer one instead of mixing both.
    float bad = smoothstep(0.08, 0.25, bestCost);
    float3 r = lerp(lerp(ca, cb, t), t < 0.5 ? ca : cb, bad);
    if (all(abs(olda - newb) < 0.004)) r = newb;
    if (flags & 2) r = lerp(r, float3(0.5 + bv.x * 0.02, 0.5 + bv.y * 0.02, 0.5), 0.6);
    O[p] = float4(r, 1);
}
#endif

#ifdef K_FINAL
// Output: Catmull-Rom + adaptive sharpening when sizes differ, text on top.
Texture2D<float4> A : register(t0);
Texture2D<float4> Hud : register(t1);
RWTexture2D<unorm float4> O : register(u0);
float3 cubic(float2 uv) {
    float2 ts = float2(src), p = uv * ts, c = floor(p - 0.5) + 0.5, f = p - c;
    float2 w0 = f * (-0.5 + f * (1 - 0.5 * f)), w1 = 1 + f * f * (-2.5 + 1.5 * f);
    float2 w2 = f * (0.5 + f * (2 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w12 = w1 + w2, p0 = (c - 1) / ts, p3 = (c + 2) / ts, p12 = (c + w2 / w12) / ts;
    float3 r = A.SampleLevel(lin, p12, 0).rgb * w12.x * w12.y;
    r += A.SampleLevel(lin, float2(p0.x, p12.y), 0).rgb * w0.x * w12.y;
    r += A.SampleLevel(lin, float2(p3.x, p12.y), 0).rgb * w3.x * w12.y;
    r += A.SampleLevel(lin, float2(p12.x, p0.y), 0).rgb * w12.x * w0.y;
    r += A.SampleLevel(lin, float2(p12.x, p3.y), 0).rgb * w12.x * w3.y;
    float sum = w12.x * w12.y + w0.x * w12.y + w3.x * w12.y + w12.x * w0.y + w12.x * w3.y;
    return r / sum;
}
[numthreads(8,8,1)] void main(uint2 p : SV_DispatchThreadID) {
    if (any(p >= size)) return;
    float3 r;
    if (all(size == src)) r = A[p].rgb;
    else {
        float2 uv = (float2(p) + 0.5) / float2(size), e = 1.0 / float2(src);
        r = cubic(uv);
        float3 n = A.SampleLevel(lin, uv - float2(0, e.y), 0).rgb, s = A.SampleLevel(lin, uv + float2(0, e.y), 0).rgb;
        float3 w = A.SampleLevel(lin, uv - float2(e.x, 0), 0).rgb, o = A.SampleLevel(lin, uv + float2(e.x, 0), 0).rgb;
        float3 lo = min(r, min(min(n, s), min(w, o))), hi = max(r, max(max(n, s), max(w, o)));
        float3 amp = sqrt(saturate(min(lo, 1 - hi) / max(hi, 1e-4)));
        r = clamp(r + (r - (n + s + w + o) * 0.25) * amp * sharp, lo, hi);
    }
    if (splitX >= 0 && abs(float(p.x) - splitX) < 1.5) r = float3(1, 0.8, 0.1);
    float2 h = float2(p) - hudRect.xy;
    if (hudRect.z > 0 && all(h >= 0) && all(h < hudRect.zw)) {
        float3 k = Hud[uint2(h)].rgb;
        r = r * 0.3 + k * 0.95;
    }
    O[p] = float4(saturate(r), 1);
}
#endif
