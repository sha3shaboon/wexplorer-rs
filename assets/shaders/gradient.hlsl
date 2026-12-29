// Gradient: three soft pools of colour that wander slowly; the nearest
// one follows the pointer and they swell with the music.
float3 shade(float2 uv) {
    float a = aspect();
    float2 p = float2(uv.x * a, uv.y);
    float2 c0 = float2((0.25 + 0.12 * sin(time * 0.07)) * a, 0.3 + 0.1 * cos(time * 0.05));
    float2 c1 = float2((0.75 + 0.1 * cos(time * 0.06)) * a, 0.65 + 0.12 * sin(time * 0.08));
    float2 c2 = lerp(float2((0.5 + 0.15 * sin(time * 0.04 + 2.0)) * a, 0.85), float2(pointer.x * a, pointer.y), 0.35);
    float r = 0.55 + 0.12 * level;
    float w0 = exp(-dot(p - c0, p - c0) / (r * r));
    float w1 = exp(-dot(p - c1, p - c1) / (r * r));
    float w2 = exp(-dot(p - c2, p - c2) / (r * r * 0.7));
    float3 col = surface.rgb;
    col = lerp(col, accent.rgb, saturate(w0 * 0.75 * strength()));
    col = lerp(col, second_colour(), saturate(w1 * 0.7 * strength()));
    col = lerp(col, lerp(accent.rgb, float3(1, 1, 1), 0.35), saturate(w2 * 0.55 * strength()));
    // A little grain keeps wide gradients from banding.
    col += (hash21(uv * float2(width, height) + time) - 0.5) / 255.0;
    return col;
}
