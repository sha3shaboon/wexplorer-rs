// What every live wallpaper shader shares: its input (laid out as
// wex_core::livewall::ShaderInput), a full-screen triangle, and noise.
// Each shader defines `float3 shade(float2 uv)`; uv runs 0..1 across and down.

cbuffer Input : register(b0) {
    float time;     // seconds, times the speed
    float level;    // the music, 0..1
    float width;    // pixels
    float height;
    float2 pointer; // 0..1 (0.5 when not followed)
    float dark;     // 1 in dark mode
    float pad;
    float4 accent;
    float4 surface;
};

struct VSOut {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

VSOut vs_main(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = uv;
    return o;
}

float hash21(float2 p) {
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}

float noise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + float2(1, 0));
    float c = hash21(i + float2(0, 1));
    float d = hash21(i + float2(1, 1));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}

float fbm(float2 p) {
    float v = 0.0;
    float a = 0.5;
    [unroll] for (int k = 0; k < 5; k++) {
        v += a * noise(p);
        p = p * 2.03 + float2(17.1, 9.2);
        a *= 0.5;
    }
    return v;
}

// The accent turned a little along the colour wheel, for a second colour.
float3 second_colour() {
    return lerp(accent.rgb, accent.brg, 0.45);
}

// How strongly colour shows over the surface: softer in light mode.
float strength() {
    return dark > 0.5 ? 1.0 : 0.55;
}

float aspect() {
    return width / max(height, 1.0);
}
