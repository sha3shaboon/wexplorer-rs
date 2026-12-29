// Nebula: slow clouds of gas in the accent's colours over a starfield,
// drifting toward the pointer and glowing with the music.
float3 shade(float2 uv) {
    float2 p = float2(uv.x * aspect(), uv.y) * 2.2;
    p += (pointer - 0.5) * 0.35;
    float2 q = float2(fbm(p + time * 0.02), fbm(p + float2(5.2, 1.3) - time * 0.015));
    float n = fbm(p + 3.0 * q + time * 0.01);
    float3 col = surface.rgb;
    float3 gas = lerp(accent.rgb, second_colour(), saturate(q.x * 1.4));
    col = lerp(col, gas, saturate(pow(n, 2.2) * (1.4 + 0.8 * level) * strength()));
    col += gas * pow(saturate(n - 0.55), 2.0) * 2.0 * strength();
    float2 cell = floor(uv * float2(width, height) / 3.0);
    float star = step(0.997, hash21(cell)) * (0.5 + 0.5 * sin(time * 1.5 + hash21(cell + 7.0) * 30.0));
    col += star * (dark > 0.5 ? 0.8 : 0.0);
    return col;
}
