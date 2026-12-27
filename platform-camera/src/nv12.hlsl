// Draws the source letterboxed as one NV12 picture: rows 0..719 luma, 720..1079 interleaved chroma. BT.709, limited range.
cbuffer C : register(b0) {
    float2 boxPos; float2 boxSize;   // where the picture goes, in output pixels
    float2 uvPos;  float2 uvSize;    // which part of the texture it is
    float taps; float isLinear; float2 unused;
};
Texture2D<float4> tex : register(t0);
SamplerState smp : register(s0);

float4 vs(uint i : SV_VertexID) : SV_Position {
    return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0, 1);
}

float3 pick(float2 p, float foot) {
    float2 q = (p - boxPos) / boxSize;
    if (any(q < 0) || any(q > 1)) return float3(16, 20, 43) / 255;
    float2 span = foot / boxSize;
    int n = (int)min(taps * foot, 8);
    float3 sum = 0;
    for (int y = 0; y < n; y++) for (int x = 0; x < n; x++) {
        float2 o = (float2(x, y) + 0.5) / n - 0.5;
        float3 c = tex.SampleLevel(smp, uvPos + saturate(q + o * span) * uvSize, 0).rgb;
        sum += saturate(c);
    }
    float3 c = sum / (n * n);
    if (isLinear > 0.5) c = c <= 0.0031308 ? c * 12.92 : 1.055 * pow(abs(c), 1 / 2.4) - 0.055;
    return c;
}

float ps(float4 pos : SV_Position) : SV_Target {
    float2 p = pos.xy;
    if (p.y < 720) return (16 + 219 * dot(pick(p, 1), float3(0.2126, 0.7152, 0.0722))) / 255;
    float cx = floor(p.x / 2), cy = p.y - 720.5;
    float3 c = pick(float2(cx * 2 + 1, cy * 2 + 1), 2);
    float y = dot(c, float3(0.2126, 0.7152, 0.0722));
    bool isCr = frac(p.x / 2) >= 0.5;
    return (128 + 224 * (isCr ? (c.r - y) / 1.5748 : (c.b - y) / 1.8556)) / 255;
}
