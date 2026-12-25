// Test "game": pillars, a flying ball, a moving camera. load = how many times to render the frame.
cbuffer P : register(b0) { float2 res; float time; uint load; };

float4 vs(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3 : -1, id == 2 ? -3 : 1, 0, 1);
}
float hash(float2 p) { return frac(sin(dot(p, float2(127.1, 311.7))) * 43758.5453); }
float map(float3 p, out float mat) {
    float d = p.y; mat = 0;
    float2 c = floor(p.xz / 4), q = (frac(p.xz / 4) - 0.5) * 4;
    float h = 1 + 4 * hash(c);
    float3 b = abs(float3(q.x, p.y - h * 0.5, q.y)) - float3(0.7, h * 0.5, 0.7);
    float box = length(max(b, 0)) + min(max(b.x, max(b.y, b.z)), 0);
    if (abs(c.x + 0.5) < 1) box = 1.3;          // road
    if (box < d) { d = box; mat = 1 + hash(c + 7); }
    float3 s = p - float3(1.6 * sin(time * 1.7), 1.2 + 0.4 * sin(time * 3), time * 5 + 9);
    float ball = length(s) - 0.7;
    if (ball < d) { d = ball; mat = 3; }
    return d;
}
float3 shade(float2 px, float j) {
    float2 uv = (px * 2 - res) / res.y; uv.y = -uv.y;
    float yaw = 0.45 * sin(time * 0.8);
    float3 ro = float3(0, 1.7, time * 5), rd = normalize(float3(uv, 1.6));
    rd = float3(rd.x * cos(yaw) + rd.z * sin(yaw), rd.y, rd.z * cos(yaw) - rd.x * sin(yaw));
    float d = 0, m = 0; bool hit = false;
    [loop] for (int i = 0; i < 110; i++) {
        float s = map(ro + rd * d, m);
        if (s < 0.002 * d) { hit = true; break; }
        d += s * 0.8; if (d > 70) break;
    }
    float3 sky = lerp(float3(0.95, 0.6, 0.4), float3(0.15, 0.25, 0.55), saturate(rd.y * 2 + 0.2));
    if (!hit) return sky;
    float3 p = ro + rd * d; float mm; float2 e = float2(0.004, 0);
    float3 n = normalize(float3(map(p + e.xyy, mm) - map(p - e.xyy, mm), map(p + e.yxy, mm) - map(p - e.yxy, mm), map(p + e.yyx, mm) - map(p - e.yyx, mm)));
    float3 col;
    if (m < 0.5) { float2 g = floor(p.xz); col = fmod(abs(g.x + g.y), 2) < 1 ? 0.32 : 0.2; if (abs(p.x) < 0.08) col = float3(0.9, 0.8, 0.2); }
    else if (m < 2.5) { float2 w = floor(float2(p.x + p.z, p.y) * 3); col = 0.35 + 0.5 * float3(m - 1, 0.4, 2 - m); if (hash(w) > 0.6) col = float3(1, 0.85, 0.5); }
    else col = float3(1, 0.15, 0.1);
    float l = saturate(dot(n, normalize(float3(0.6, 0.8, -0.4)))) * 0.8 + 0.25;
    return lerp(col * l, sky, 1 - exp(-d * 0.025)) + j * 1e-7;
}
float4 ps(float4 pos : SV_Position) : SV_Target {
    float3 c = 0;
    [loop] for (uint i = 0; i < load; i++) c += shade(pos.xy, i);
    c /= load;
    // Static "UI": checks that generation does not smear it.
    float2 u = pos.xy - float2(40, res.y - 90);
    if (all(u > 0) && u.x < 400 && u.y < 44) c = (u.x < 280 && fmod(u.x, 20) < 16 && abs(u.y - 22) < 14) ? float3(0.2, 0.9, 0.4) : 0.05;
    float r = length(pos.xy - res * 0.5);
    if (r < 11 && r > 8) c = 1;
    return float4(pow(saturate(c), 0.8), 1);
}
