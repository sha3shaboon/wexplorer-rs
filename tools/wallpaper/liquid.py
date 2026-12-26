#!/usr/bin/env python3
"""wexplorer's own wallpaper, "Liquid": a close look at a thick sheet of
molten glass, folding and rolling over at its edges, lit only by coloured
light panels in a dark studio. Path traced with Mitsuba 3: the colour is
the lights, reflected and bent by the glass; red, green and blue each bend
by their own amount, so hard folds split into a spectrum; a thin lens gives
a shallow depth of field. A dark and a light picture.

    pip install mitsuba scikit-image   (in a virtual environment)
    python3 liquid.py OUT_DIR [--width 3840 --height 2160 --spp 512]

The output is deterministic for a given sample count.
"""

import argparse
import os
import tempfile

import mitsuba as mi
import numpy as np
from PIL import Image
from skimage.measure import marching_cubes

mi.set_variant("llvm_ad_rgb")
from mitsuba import ScalarTransform4f as T  # noqa: E402

IOR = (1.46, 1.50, 1.55)  # Red, green, blue.
RIM = 0.32  # How far in from its edge the glass is full thickness.

# The studio: panels as (azimuth, elevation, width, height in degrees;
# colour; strength). Orange round to purple, a cool accent, and a small
# white key for the sharpest highlights.
STUDIO = {
    "dark": dict(
        base=("#000000", "#030206"),  # Below, above.
        panels=[
            (-150, 35, 50, 22, "#FF5A0A", 4.0),  # Orange, behind left.
            (-105, 12, 26, 9, "#FF8A3C", 3.5),  # Amber strip, low left.
            (-30, 55, 40, 16, "#FF3D7A", 6.0),  # Rose, high.
            (40, 25, 46, 30, "#B83DFF", 11.0),  # Magenta-violet, right.
            (95, 8, 34, 10, "#6A3DFF", 12.0),  # Purple strip, low right.
            (115, 52, 44, 20, "#7A3DFF", 7.0),  # Purple, high right.
            (160, 40, 16, 10, "#3D7BFF", 1.5),  # A touch of cool blue, behind.
            (-60, 70, 10, 6, "#FFFFFF", 25.0),  # White key, small and high.
        ],
        exposure=1.0,
    ),
    "light": dict(
        base=("#E9E4F0", "#3E3550"),  # Pale where it shows; dark where the glass reflects.
        panels=[
            (-150, 35, 50, 22, "#FF6A1A", 6.0),
            (-105, 12, 26, 9, "#FF8A3C", 4.5),
            (-30, 55, 40, 16, "#FF3D7A", 5.0),
            (40, 25, 46, 30, "#A83DFF", 10.0),
            (95, 8, 34, 10, "#6A3DFF", 11.0),
            (115, 52, 44, 20, "#7A3DFF", 8.0),
            (160, 40, 16, 10, "#6FA0FF", 1.2),
            (-60, 70, 10, 6, "#FFFFFF", 18.0),
        ],
        exposure=0.62,
    ),
}


def hexrgb(h):
    h = h.lstrip("#")
    c = np.array([int(h[i:i + 2], 16) / 255.0 for i in (0, 2, 4)])
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def band_fields(X, Y):
    """The glass is a broad band of molten glass crossing the frame:
    returns its middle surface (a height), its half thickness, and how far
    each point is inside its edge."""
    c = 0.95 * np.sin(0.5 * X + 0.6) + 0.35 * X  # The band's spine, y over x.
    across = Y - c
    hw = (1.35 + 0.45 * np.sin(0.8 * X + 1.0) + 0.25 * np.sin(1.7 * X - 0.4)) * np.clip((X + 2.6) / 2.2, 0, 1)
    inside = hw - np.abs(across) / np.sqrt(1 + (0.475 * np.cos(0.5 * X + 0.6) + 0.35) ** 2)
    v = across / np.maximum(hw, 0.3)
    mid = (
        0.55 * np.sin(0.95 * X + 0.4)
        + 0.30 * np.sin(1.7 * X + 2.2 * v + 1.0)
        + 0.55 * v**3 * np.cos(0.6 * X)  # The edges roll up here, down there.
        - 0.25 * v**2
    )
    half = 0.24 + 0.09 * np.sin(1.3 * X - 1.1 * v + 0.6)
    return mid, half, inside


def blur3(g, r):
    """A box blur of width 2r+1 along each axis, three times: near a
    Gaussian, rounding every edge of the glass."""
    for _ in range(3):
        for ax in range(3):
            c = np.cumsum(np.pad(g, [(r + 1, r) if a == ax else (0, 0) for a in range(3)], mode="edge"), axis=ax, dtype=np.float32)
            hi = np.take(c, np.arange(2 * r + 1, c.shape[ax]), axis=ax)
            lo = np.take(c, np.arange(0, c.shape[ax] - 2 * r - 1), axis=ax)
            g = (hi - lo) / (2 * r + 1)
    return g


def glass_mesh(path, res=0.025):
    lo = np.array([-3.2, -4.6, -1.6])
    hi = np.array([6.4, 5.4, 1.6])
    n = np.ceil((hi - lo) / res).astype(int) + 1
    xs, ys, zs = (np.linspace(lo[i], hi[i], n[i], dtype=np.float32) for i in range(3))
    X, Y = np.meshgrid(xs, ys, indexing="ij")
    mid, half, inside = band_fields(X, Y)
    # A rounded rim: within RIM of the edge the thickness falls on a
    # quarter ellipse, so the edge is a bullnose, not a knife.
    u = np.clip(inside / RIM, -1, 1)
    half = np.where(u > 0, half * np.sqrt(np.clip(1 - (1 - u) ** 2, 0, 1)), -0.05 + 0.3 * u)
    g = np.empty((n[0], n[1], n[2]), dtype=np.float32)
    for k, z in enumerate(zs):
        g[:, :, k] = half - np.abs(z - mid)
    g = blur3(g, 1)
    g[0], g[-1], g[:, 0], g[:, -1] = -1, -1, -1, -1
    verts, faces, normals, _ = marching_cubes(g, 0.0, spacing=(res, res, res))
    verts = verts + lo
    # The field grows inwards, so its gradient points in: flip the normals
    # outwards, and the winding to match them.
    normals = -normals
    a, b, c = verts[faces[:, 0]], verts[faces[:, 1]], verts[faces[:, 2]]
    if np.mean(np.sum(np.cross(b - a, c - a) * normals[faces[:, 0]], axis=1)) < 0:
        faces = faces[:, [0, 2, 1]]
    with open(path, "wb") as fh:
        fh.write(
            (
                "ply\nformat binary_little_endian 1.0\n"
                f"element vertex {len(verts)}\n"
                "property float x\nproperty float y\nproperty float z\n"
                "property float nx\nproperty float ny\nproperty float nz\n"
                f"element face {len(faces)}\n"
                "property list uchar int vertex_indices\nend_header\n"
            ).encode()
        )
        fh.write(np.hstack([verts, normals]).astype("<f4").tobytes())
        rec = np.zeros(len(faces), dtype=[("n", "u1"), ("i", "<i4", 3)])
        rec["n"], rec["i"] = 3, faces
        fh.write(rec.tobytes())


def studio(look):
    """The environment, equirectangular: dark (or pale) with soft-edged
    light panels. z is up after the scene's rotation."""
    L = STUDIO[look]
    lo, hi = (hexrgb(c) for c in L["base"])
    h, w = 512, 1024
    el = np.linspace(90, -90, h)[:, None]
    az = np.linspace(-180, 180, w)[None, :]
    up = np.clip((el + 10) / 100, 0, 1)[..., None]
    img = lo * (1 - up) + hi * up
    for a0, e0, pw, ph, col, s in L["panels"]:
        da = (az - a0 + 180) % 360 - 180
        m = np.exp(-((np.abs(da) / (pw / 2)) ** 6 + (np.abs(el - e0) / (ph / 2)) ** 6))
        img = img + m[..., None] * hexrgb(col) * s
    return mi.Bitmap(img.astype(np.float32))


def render_pass(look, w, h, spp, mesh, ior):
    scene = mi.load_dict({
        "type": "scene",
        "integrator": {"type": "path", "max_depth": 24},
        "sensor": {
            "type": "thinlens",
            "fov": 44,
            "fov_axis": "x",
            "aperture_radius": 0.04,
            "focus_distance": 9.6,
            "to_world": T().look_at(origin=[-0.2, -7.4, 6.6], target=[0.5, 0.6, 0.0], up=[0, 0, 1]),
            "film": {"type": "hdrfilm", "width": w, "height": h, "rfilter": {"type": "gaussian"}},
            "sampler": {"type": "independent", "sample_count": spp},
        },
        "env": {"type": "envmap", "bitmap": studio(look), "to_world": T().rotate([1, 0, 0], 90)},
        "glass": {"type": "ply", "filename": mesh, "bsdf": {"type": "dielectric", "int_ior": ior, "ext_ior": 1.0}},
    })
    return np.array(mi.render(scene, spp=spp, seed=7), dtype=np.float32)


def render(look, w, h, spp, mesh):
    img = np.empty((h, w, 3), dtype=np.float32)
    for ch, ior in enumerate(IOR):
        img[..., ch] = render_pass(look, w, h, spp, mesh, ior)[..., ch]
    return finish(img, STUDIO[look]["exposure"])


def despeckle(img):
    """Single pixels far brighter than their neighbourhood (a rare path that
    found a light) take its median."""
    lum = img.mean(2)
    h, w = lum.shape
    pad = np.pad(img, ((1, 1), (1, 1), (0, 0)), mode="edge")
    med = np.median(np.stack([pad[dy:dy + h, dx:dx + w] for dy in range(3) for dx in range(3)]), axis=0)
    hot = lum > med.mean(2) * 3.0 + 0.1
    img = img.copy()
    img[hot] = med[hot]
    return img


def finish(img, exposure):
    img = despeckle(img)
    h, w = img.shape[:2]
    # A soft glow round the brightest highlights.
    bright = np.clip(img - 1.0, 0, 8)
    glow = [
        np.asarray(
            Image.fromarray(bright[..., c]).resize((max(1, w // 24), max(1, h // 24)), Image.BILINEAR).resize((w, h), Image.BILINEAR),
            np.float32,
        )
        for c in range(3)
    ]
    x = (img + np.stack(glow, 2) * 0.1) * exposure
    x = np.clip(x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14), 0, 1)
    s = np.where(x <= 0.0031308, x * 12.92, 1.055 * np.power(x, 1 / 2.4) - 0.055)
    s = s + np.random.default_rng(5).normal(0, 1.0 / 255, (h, w, 1))
    return Image.fromarray((np.clip(s, 0, 1) * 255 + 0.5).astype(np.uint8), "RGB")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--width", type=int, default=3840)
    ap.add_argument("--height", type=int, default=2160)
    ap.add_argument("--spp", type=int, default=512)
    ap.add_argument("--look", choices=list(STUDIO), action="append")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        mesh = os.path.join(tmp, "glass.ply")
        glass_mesh(mesh)
        for look in a.look or STUDIO:
            p = os.path.join(a.out, f"liquid-{look}.jpg")
            render(look, a.width, a.height, a.spp, mesh).save(p, quality=93, subsampling=0, optimize=True)
            print(p)


if __name__ == "__main__":
    main()
