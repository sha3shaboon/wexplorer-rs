// Waves: soft layered swells that roll across and rise with the music.
float3 shade(float2 uv) {
    float2 p = float2(uv.x * aspect(), uv.y);
    float3 col = surface.rgb;
    float lean = (pointer.x - 0.5) * 0.6;
    [unroll] for (int k = 0; k < 5; k++) {
        float fk = k;
        float amp = 0.035 + 0.02 * fk + 0.04 * level;
        float y = 0.42 + 0.11 * fk
            + amp * sin(p.x * (2.2 - 0.25 * fk) + time * (0.35 + 0.08 * fk) + fk * 1.3 + lean * fk)
            + 0.02 * sin(p.x * 7.0 - time * 0.9 + fk);
        float body = smoothstep(y - 0.004, y + 0.004, uv.y);
        float crest = exp(-pow((uv.y - y) * 90.0, 2.0));
        float3 tint = lerp(accent.rgb, second_colour(), fk / 4.0);
        col = lerp(col, tint * (0.55 + 0.1 * fk), body * 0.32 * strength());
        col += crest * tint * 0.25 * strength();
    }
    return col;
}
