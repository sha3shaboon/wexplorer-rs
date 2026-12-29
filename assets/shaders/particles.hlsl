// Particles: soft points of light drifting upward, pushed aside by the
// pointer and pulsing with the music.
float3 shade(float2 uv) {
    float a = aspect();
    float2 p = float2(uv.x * a, uv.y);
    float3 col = surface.rgb;
    float glow = 0.0;
    float3 tint = 0;
    [unroll] for (int layer = 0; layer < 3; layer++) {
        float fl = layer;
        float scale = 7.0 + fl * 5.0;
        float2 g = p * scale + float2(0.0, time * (0.12 + 0.05 * fl));
        float2 cell = floor(g);
        float2 f = frac(g);
        float2 jitter = float2(hash21(cell), hash21(cell + 13.7));
        float2 dot_at = 0.2 + 0.6 * jitter + 0.15 * float2(sin(time * 0.5 + jitter.y * 6.28), cos(time * 0.4 + jitter.x * 6.28));
        float2 away = p - float2(pointer.x * a, pointer.y);
        dot_at += normalize(away + 1e-4) * 0.25 * exp(-dot(away, away) * 30.0) * scale * 0.1;
        float d = length(f - dot_at);
        float size = (0.05 + 0.04 * hash21(cell + 3.1)) * (1.0 + 0.8 * level);
        float s = exp(-d * d / (size * size)) * (0.5 + 0.5 * sin(time * (1.0 + jitter.x) + jitter.y * 6.28));
        glow += s / (1.0 + fl);
        tint += lerp(accent.rgb, second_colour(), jitter.x) * s / (1.0 + fl);
    }
    col = lerp(col, tint / max(glow, 1e-3), saturate(glow * 0.9 * strength()));
    return col;
}
