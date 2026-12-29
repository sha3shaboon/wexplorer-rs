// Aurora: curtains of light in the accent's colours that sway slowly,
// lean toward the pointer and brighten with the music.
float3 shade(float2 uv) {
    float2 p = float2(uv.x * aspect(), uv.y) + (pointer - 0.5) * float2(0.12, 0.06);
    float3 col = surface.rgb;
    [unroll] for (int k = 0; k < 3; k++) {
        float fk = k;
        float sway = fbm(float2(p.x * 0.9 + fk * 3.1, time * 0.04 + fk * 1.7));
        float y = 0.22 + 0.17 * fk + 0.12 * sin(p.x * 1.6 + time * 0.11 + fk * 2.1) + 0.12 * (sway - 0.5);
        float d = uv.y - y;
        // Sharp at the bottom edge, fading upward, like a curtain.
        float curtain = d < 0 ? exp(d * (9.0 - 3.0 * level)) : exp(-d * d * 900.0);
        float rays = 0.45 + 0.55 * fbm(float2(p.x * 7.0 + fk, time * 0.25 + fk));
        float3 tint = lerp(accent.rgb, second_colour(), fk / 2.0);
        col = lerp(col, tint, saturate(curtain * rays * (0.5 + 0.5 * level) * strength()));
    }
    // Stars in the dark.
    float star = step(0.9975, hash21(floor(uv * float2(width, height) / 2.0)));
    col += star * dark * 0.6 * (0.6 + 0.4 * sin(time * 2.0 + uv.x * 40.0));
    return col;
}
