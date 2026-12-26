#!/usr/bin/env python3
"""wexplorer's own wallpaper, "Folds": layers of cut paper rising to the
right, lit from behind by a low sun. One dark (dusk) and one light (dawn)
picture; the shell shows the one that matches Windows' mode.

    python3 folds.py OUT_DIR [--width 3840 --height 2160]

Needs numpy and Pillow. The output is deterministic.
"""

import argparse
import math
import os

import numpy as np
from PIL import Image


def hexrgb(h):
    h = h.lstrip("#")
    return np.array([int(h[i:i + 2], 16) / 255.0 for i in (0, 2, 4)], dtype=np.float32)


def to_lin(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c):
    c = np.clip(c, 0.0, 1.0)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(c, 1 / 2.4) - 0.055)


def mix(a, b, t):
    return a + (b - a) * t


# Each look: the sky from top to horizon, the sun, and the layers from the
# back (closest to the sky) to the front.
LOOKS = {
    "dark": dict(
        sky_top="#070A18",
        sky_low="#2A1D4D",
        glow="#E0607E",
        glow_strength=0.30,
        disc=("#FFD2A8", "#FF7E7A"),
        halo=0.55,
        layers=["#5A3E86", "#3A2A68", "#241C4A", "#141232", "#09091C"],
        shadow=0.6,
        rim="#FFC2A0",
        rim_strength=1.0,
    ),
    "light": dict(
        sky_top="#E6EBF7",
        sky_low="#FBE3DC",
        glow="#FFB3A6",
        glow_strength=0.22,
        disc=("#FFF8F0", "#FF9F8A"),
        halo=0.45,
        layers=["#EEDDEC", "#D8C6E3", "#B9ACD8", "#968DC6", "#7369AC"],
        shadow=0.24,
        rim="#FFFFFF",
        rim_strength=0.85,
    ),
}

# The ridge lines, in units of the picture's height, as functions of
# u = x / width. They rise to the right, so the left (the clock, the icons)
# stays calm.
SUN = (0.71, 0.405)  # The disc's centre (u, v).
SUN_R = 0.085  # Its radius, in heights.
# Where each ridge starts on the left, and how far it climbs to the right:
# the layers open up towards the front.
BASES = [0.56, 0.635, 0.72, 0.82, 0.93]
RISES = [0.24, 0.24, 0.22, 0.20, 0.17]


def ridge(i, u):
    waves = (
        0.034 * math.sin(0.9 + i * 1.9) * np.sin(2 * np.pi * (0.5 * u + 0.17 * i))
        + 0.020 * np.sin(2 * np.pi * (1.1 * u + 0.37 * i + 0.2))
        + 0.007 * np.sin(2 * np.pi * (2.7 * u + 0.61 * i))
    )
    return BASES[i] - RISES[i] * u ** 1.4 + waves


def render(look, w, h):
    L = LOOKS[look]
    k = h / 2160.0  # Sizes below are for 2160 lines.
    y, x = np.mgrid[0:h, 0:w].astype(np.float32)
    u, v = x / w, y / h
    aspect = w / h

    # Sky: a slow vertical fall, then the sun's glow.
    sky_t = np.clip(v / 0.75, 0, 1) ** 1.3
    img = mix(to_lin(hexrgb(L["sky_top"])), to_lin(hexrgb(L["sky_low"])), sky_t[..., None])
    dx = (u - SUN[0]) * aspect
    dy = v - SUN[1]
    r = np.sqrt(dx * dx + dy * dy)
    # A wide low glow along the horizon, a halo, then the disc itself.
    wide = np.exp(-((dx / 0.9) ** 2 + (dy / 0.22) ** 2)) * np.clip(v / 0.42, 0, 1) ** 1.6
    img = img + to_lin(hexrgb(L["glow"])) * (wide * L["glow_strength"])[..., None]
    top, low = (to_lin(hexrgb(c)) for c in L["disc"])
    halo = np.exp(-np.clip(r - SUN_R, 0, None) / 0.05) * (r > SUN_R - 0.002)
    img = img + low * (halo * L["halo"] * 0.35)[..., None]
    t = np.clip((dy + SUN_R) / (2 * SUN_R), 0, 1)[..., None]
    disc = mix(top, low, t)
    edge = np.clip((SUN_R - r) * h + 0.5, 0, 1)[..., None]
    img = mix(img, disc, edge)

    rim_col = to_lin(hexrgb(L["rim"]))
    n = len(L["layers"])
    for i, col in enumerate(L["layers"]):
        f = ridge(i, u[0]) * h  # One row: the ridge for every column.
        df = np.gradient(f)  # px per px
        norm = np.sqrt(1 + df * df)
        sd = (y - f[None, :]) / norm[None, :]  # > 0 below the ridge: inside.

        # This layer's shadow on everything behind it, above its edge.
        above = np.clip(-sd, 0, None)
        shade = 1 - L["shadow"] * np.exp(-above / (46 * k)) * (sd < 0.5)
        img = img * shade[..., None]

        # The layer: lit at its edge, darker further down, a little warmer
        # towards the sun.
        c = to_lin(hexrgb(col))
        depth = np.clip(sd / (420 * k), 0, 1)
        body = c * (1 - 0.28 * depth)[..., None]
        near_sun = np.exp(-((u - SUN[0]) * aspect / 0.5) ** 2)
        if i < 2:  # Only the far layers catch the sun's colour.
            body = body + to_lin(hexrgb(L["glow"])) * (0.08 * near_sun * (1 - depth))[..., None]
        # A thin rim of light along the edge, strongest towards the sun.
        rim = np.exp(-np.clip(sd, 0, None) / (2.0 * k)) * (sd > -1)
        rim = rim * (0.08 + 0.92 * near_sun ** 1.5) * L["rim_strength"] * (1.0 - 0.15 * i)
        body = mix(body, rim_col, np.clip(rim, 0, 1)[..., None] * 0.6)

        alpha = np.clip(sd + 0.5, 0, 1)[..., None]  # Anti-aliased edge.
        img = mix(img, body, alpha)

    # A soft vignette and a fine grain (no banding, under glass or JPEG).
    vig = 1 - 0.18 * np.clip((np.sqrt(((u - 0.5) * aspect) ** 2 + (v - 0.45) ** 2) - 0.55) / 0.6, 0, 1)
    img = img * vig[..., None]
    out = to_srgb(img)
    rng = np.random.default_rng(7)
    out = out + rng.normal(0, 1.1 / 255, (h, w, 1)).astype(np.float32)
    return Image.fromarray((np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8), "RGB")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--width", type=int, default=3840)
    ap.add_argument("--height", type=int, default=2160)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    for look in LOOKS:
        p = os.path.join(a.out, f"folds-{look}.jpg")
        render(look, a.width, a.height).save(p, quality=92, subsampling=0, optimize=True)
        print(p)


if __name__ == "__main__":
    main()
