#!/usr/bin/env python3
"""wexplorer's own wallpaper, "Liquid": a splash of thick molten glass,
pouring and folding, with lobes and tendrils at its edges and droplets
flung off round it, hovering over a satin surface in a studio lit from
orange round to purple.

The glass is path traced with Mitsuba 3. The light reaching the surface
is light traced here first and baked onto it: straight from the lights,
or bent through the glass (red, green and blue each by their own amount),
so the glass's shadows and caustics land on the surface cleanly, rainbow
edged where it folds hard. A dark and a light picture.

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
        # High in the sky only: the glass reflects them, but the surface,
        # seen at a glancing angle, does not.
        panels=[
            (-150, 55, 60, 20, "#FF5A0A", 6.0),  # Orange, behind left.
            (-95, 62, 30, 12, "#FF8A3C", 5.0),  # Amber, left.
            (-30, 70, 40, 12, "#FF3D7A", 5.0),  # Rose, overhead.
            (40, 58, 50, 22, "#B83DFF", 11.0),  # Magenta-violet, right.
            (110, 60, 46, 18, "#6A3DFF", 12.0),  # Purple, right.
            (160, 52, 16, 10, "#3D7BFF", 1.5),  # A touch of cool blue, behind.
            (-60, 78, 10, 6, "#FFFFFF", 25.0),  # White key, small and high.
        ],
        env_gain=1.0,
        floor=("#6A6274", 0.07),  # Colour, gloss roughness.
        ambient=("#3A2E55", 0.02),  # The sky's soft light on the surface.
        lights=[  # Area lights: (position, colour, strength, size).
            ((-10.0, 2.5, 0.6), "#FF6A00", 45.0, 1.7),  # Orange pool, low left, out of frame.
            ((13.0, 4.0, 0.6), "#7A2DFF", 55.0, 1.8),  # Purple pool, low right, out of frame.
            # Spotlights through the glass, throwing its shadow and caustics
            # onto open surface beside it: (position, colour, intensity,
            # cut-off and full-beam angles).
            ("spot", (-6.0, 4.5, 6.2), "#FF8A2A", 260.0, 24.0, 10.0),  # Amber, high left.
            ("spot", (8.0, 5.5, 6.2), "#9A4DFF", 520.0, 24.0, 10.0),  # Violet, high right.
        ],
        exposure=1.5,
    ),
    "light": dict(
        base=("#E9E4F0", "#3E3550"),  # Pale where it shows; dark where the glass reflects.
        panels=[
            (-150, 55, 60, 20, "#FF6A1A", 6.0),
            (-95, 62, 30, 12, "#FF8A3C", 4.5),
            (-30, 70, 40, 12, "#FF3D7A", 5.0),
            (40, 58, 50, 22, "#A83DFF", 10.0),
            (110, 60, 46, 18, "#6A3DFF", 11.0),
            (160, 52, 16, 10, "#6FA0FF", 1.2),
            (-60, 78, 10, 6, "#FFFFFF", 18.0),
        ],
        env_gain=1.0,
        floor=("#D9D2E2", 0.1),
        ambient=("#F4F0FA", 0.9),
        lights=[
            ((-10.0, 2.5, 0.6), "#FF6A1A", 20.0, 1.7),
            ((0.8, 7.0, 1.6), "#FF3D7A", 5.0, 1.8),
            ((13.0, 4.0, 0.6), "#7A3DFF", 30.0, 1.8),
            ("spot", (-6.0, 4.5, 6.2), "#FF8A2A", 200.0, 24.0, 10.0),
            ("spot", (8.0, 5.5, 6.2), "#9A4DFF", 260.0, 24.0, 10.0),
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
    each point is inside its edge. The plane is warped first, so the band
    pours rather than runs straight, and its edge is scalloped into lobes
    and tendrils."""
    X, Y = (
        X + 0.35 * np.sin(1.9 * Y + 0.7) + 0.14 * np.sin(3.7 * Y - 1.1 * X + 0.4),
        Y + 0.40 * np.sin(1.6 * X + 0.3) + 0.16 * np.sin(3.3 * X + 2.1 * Y + 1.2),
    )
    c = 0.95 * np.sin(0.5 * X + 0.6) + 0.35 * X  # The band's spine, y over x.
    across = Y - c
    lobes = 0.30 * np.sin(3.1 * X + 4.0 * np.sign(Y - c) + 0.5) + 0.16 * np.sin(5.3 * X - 1.7) + 0.08 * np.sin(8.9 * X + 2.2)
    hw = (1.35 + 0.45 * np.sin(0.8 * X + 1.0) + 0.25 * np.sin(1.7 * X - 0.4) + lobes) * np.clip((X + 2.6) / 2.2, 0, 1)
    inside = hw - np.abs(across) / np.sqrt(1 + (0.475 * np.cos(0.5 * X + 0.6) + 0.35) ** 2)
    v = across / np.maximum(hw, 0.3)
    mid = (
        0.55 * np.sin(0.95 * X + 0.4)
        + 0.30 * np.sin(1.7 * X + 2.2 * v + 1.0)
        + 0.55 * v**3 * np.cos(0.6 * X)  # The edges roll up here, down there.
        - 0.25 * v**2
        + 0.22 * v**4 * np.sin(4.2 * X + 1.3)  # The rims ripple.
    )
    half = 0.36 + 0.12 * np.sin(1.3 * X - 1.1 * v + 0.6)
    return mid, half, inside


def droplets(seed=4, count=60):
    """Small blobs of the same glass round the band: some well clear of it,
    some just touching, so they seem to have been flung off or to be
    joining. Each is (centre, half axes, a rotation about z)."""
    rng = np.random.default_rng(seed)
    out = []
    while len(out) < count:
        x, y = rng.uniform(-3.4, 7.0), rng.uniform(-4.8, 6.2)
        mid, _, inside = band_fields(np.array([[x]]), np.array([[y]]))
        gap = -float(inside[0, 0])
        # Clear of the edge: mostly close to it, now and then far out.
        if gap < 0.25 or rng.random() > np.exp(-gap / 0.8):
            continue
        z = float(mid[0, 0]) + rng.uniform(-0.5, 0.5)
        r = rng.uniform(0.08, 0.28) * (1.0 if rng.random() > 0.25 else 1.8)
        stretch = rng.uniform(1.0, 2.6)  # Drawn out, as if still moving.
        out.append(((x, y, z), np.array([r * stretch, r, r * rng.uniform(0.55, 0.9)]), rng.uniform(0, np.pi)))
    return out


def smax(a, b, k):
    """A smooth union of two inside-positive fields: blobs that come close
    flow into each other."""
    h = np.maximum(k - np.abs(a - b), 0) / k
    return np.maximum(a, b) + h * h * k * 0.25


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
    lo = np.array([-4.2, -5.6, -2.4])
    hi = np.array([7.6, 7.0, 2.4])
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
    for (cx, cy, cz), ax, rot in droplets():
        reach = ax.max() + 0.3
        i0, i1 = (np.searchsorted(xs, [cx - reach, cx + reach]))
        j0, j1 = (np.searchsorted(ys, [cy - reach, cy + reach]))
        k0, k1 = (np.searchsorted(zs, [cz - reach, cz + reach]))
        px, py, pz = np.meshgrid(xs[i0:i1] - cx, ys[j0:j1] - cy, zs[k0:k1] - cz, indexing="ij")
        u = (px * np.cos(rot) + py * np.sin(rot)) / ax[0]
        w = (-px * np.sin(rot) + py * np.cos(rot)) / ax[1]
        q = np.sqrt(u * u + w * w + (pz / ax[2]) ** 2)
        blob = (1 - q) * ax.min()  # Roughly the distance inside it.
        g[i0:i1, j0:j1, k0:k1] = smax(g[i0:i1, j0:j1, k0:k1], blob, 0.25)
    g = blur3(g, 1)
    g[0], g[-1], g[:, 0], g[:, -1] = -1, -1, -1, -1
    verts, faces, normals, _ = marching_cubes(g, 0.0, spacing=(res, res, res))
    verts = verts + lo
    # skimage's normals point down the field's slope, outwards here; the
    # winding is turned to match them.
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
    return float(verts[:, 2].min())


def grain_normals(n=1024, seed=3):
    """A tileable normal map for the surface: a fine satin grain over long,
    shallow ripples. Encoded (n + 1) / 2."""
    rng = np.random.default_rng(seed)
    f = np.fft.fftfreq(n)[:, None], np.fft.fftfreq(n)[None, :]
    k = np.sqrt(f[0] ** 2 + f[1] ** 2) + 1e-6
    noise = np.fft.fft2(rng.normal(size=(n, n)))
    grain = np.real(np.fft.ifft2(noise * np.exp(-((k / 0.12) ** 2)) * (k > 0.02)))
    ripple = np.real(np.fft.ifft2(noise * np.exp(-((k / 0.006) ** 2)) * (k > 0.0015)))
    hgt = grain / grain.std() * 0.6 + ripple / ripple.std() * 6.0
    gy, gx = np.gradient(hgt)
    nrm = np.stack([-gx * 0.25, -gy * 0.25, np.ones_like(hgt)], 2)
    nrm /= np.linalg.norm(nrm, axis=2, keepdims=True)
    return mi.Bitmap(((nrm + 1) / 2).astype(np.float32))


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
        img = img + m[..., None] * hexrgb(col) * s * L["env_gain"]
    return mi.Bitmap(img.astype(np.float32))


def light_frame(pos, size):
    """A light's rectangle as Mitsuba's look_at places it: its centre,
    half extents along its two sides, and the way it faces."""
    pos = np.asarray(pos, float)
    z = LIGHT_TARGET - pos
    z /= np.linalg.norm(z)
    x = np.cross([0.0, 0.0, 1.0], z)
    x /= np.linalg.norm(x)
    y = np.cross(z, x)
    return pos, x * size, y * size * 0.6, z


LIGHT_TARGET = np.array([1.0, 0.5, 0.0])


def rect_light(pos, colour, power, size):
    """A soft rectangular light at `pos`, facing the glass."""
    return {
        "type": "rectangle",
        "to_world": T().look_at(origin=list(pos), target=LIGHT_TARGET.tolist(), up=[0, 0, 1]) @ T().scale([size, size * 0.6, 1]),
        "emitter": {"type": "area", "radiance": {"type": "rgb", "value": (hexrgb(colour) * power).tolist()}},
        "bsdf": {"type": "diffuse", "reflectance": {"type": "rgb", "value": [0, 0, 0]}},
    }


SPOT_AIM = np.array([1.0, 0.5, 0.2])  # The glass's middle.


def spot_falloff(cos_t, cutoff, beam):
    """Mitsuba's spotlight profile: full within the beam, easing to nothing
    at the cut-off."""
    t = np.degrees(np.arccos(np.clip(cos_t, -1, 1)))
    x = np.clip((cutoff - t) / (cutoff - beam), 0, 1)
    return x * x * (3 - 2 * x)


def spot_light(pos, colour, intensity, cutoff, beam):
    return {
        "type": "spot",
        "to_world": T().look_at(origin=list(pos), target=SPOT_AIM.tolist(), up=[0, 0, 1]),
        "intensity": {"type": "rgb", "value": (hexrgb(colour) * intensity).tolist()},
        "cutoff_angle": cutoff,
        "beam_width": beam,
    }


def add_light(d, i, light):
    if light[0] == "spot":
        d[f"light{i}"] = spot_light(*light[1:])
    else:
        d[f"light{i}"] = rect_light(*light)


CAMERA = dict(origin=[-0.6, -9.6, 12.0], target=[1.2, 0.5, -0.2], fov=21.0)
TILE = 5.7  # The surface's grain repeats every this many units.


def floor_region(w, h, floor_z, margin=1.5):
    """The part of the surface the camera sees, as (x0, x1, y0, y1)."""
    o, t = np.array(CAMERA["origin"]), np.array(CAMERA["target"])
    f = (t - o) / np.linalg.norm(t - o)
    r = np.cross(f, [0, 0, 1.0])
    r /= np.linalg.norm(r)
    u = np.cross(r, f)
    tw = np.tan(np.radians(CAMERA["fov"]) / 2)
    th = tw * h / w
    pts = []
    for sx in (-1, 1):
        for sy in (-1, 1):
            d = f + r * tw * sx + u * th * sy
            pts.append(o + d * (floor_z - o[2]) / d[2])
    pts = np.array(pts)
    return pts[:, 0].min() - margin, pts[:, 0].max() + margin, pts[:, 1].min() - margin, pts[:, 1].max() + margin


def grain_at(nmap, x, y, x0, y0):
    """The surface's grain normal under world points (x, y)."""
    n = nmap.shape[0]
    i = (((y - y0) / TILE) % 1.0 * n).astype(int) % n
    j = (((x - x0) / TILE) % 1.0 * n).astype(int) % n
    return nmap[i, j] * 2 - 1


def fresnel(cosi, eta):
    """Unpolarised reflectance going from a medium into one `1 / eta` times
    as dense (eta = n1 / n2); 1 where the light reflects totally."""
    k = 1 - eta**2 * (1 - cosi**2)
    ct = np.sqrt(np.maximum(k, 0))
    rs = (eta * cosi - ct) / (eta * cosi + ct)
    rp = (cosi - eta * ct) / (cosi + eta * ct)
    return np.where(k <= 0, 1.0, 0.5 * (rs**2 + rp**2)), ct


def bake(look, mesh, floor_z, region, res, photons, seed=1):
    """The light that reaches the surface: from each area light, straight
    or through the glass (bent per colour, reflected or refracted by its
    Fresnel odds), as irradiance on a res-wide grid over `region`, shaded
    by the grain. Light tracing: rays leave the lights aimed at points on
    the surface, weighted so the sum is unbiased wherever the glass bends
    them."""
    L = STUDIO[look]
    x0, x1, y0, y1 = region
    W = res
    H = int(round(res * (y1 - y0) / (x1 - x0)))
    E = np.zeros((3, H * W))
    nmap = np.asarray(GRAIN, np.float32)
    scene = mi.load_dict({"type": "scene", "glass": {"type": "ply", "filename": mesh}})
    rng = np.random.default_rng(seed)
    ax0, ax1, ay0, ay1 = x0 - 3, x1 + 3, y0 - 3, y1 + 3  # Aim wider than the grid.
    area_aim = (ax1 - ax0) * (ay1 - ay0)
    batch = 2_000_000
    for light in L["lights"]:
        spot = light[0] == "spot"
        if spot:
            _, pos, colour, power, cutoff, beam = light
            c = np.asarray(pos, float)
            nl = (SPOT_AIM - c) / np.linalg.norm(SPOT_AIM - c)
            # Aim within the cone's footprint on the surface (a disc round
            # where the axis lands), not over the whole grid.
            hit = c + nl * (floor_z - c[2]) / nl[2]
            rad = np.linalg.norm(hit - c) * np.tan(np.radians(cutoff)) * 2.2
        else:
            pos, colour, power, size = light
            c, hx, hy, nl = light_frame(pos, size)
            area_l = 4 * np.linalg.norm(hx) * np.linalg.norm(hy)
        le = hexrgb(colour) * power
        rounds = max(1, photons // batch)
        for ch, ior in enumerate(IOR):
            for _ in range(rounds):
                n = batch
                if spot:
                    o = np.broadcast_to(c, (n, 3)).copy()
                    rr = rad * np.sqrt(rng.random(n))
                    ph = rng.uniform(0, 2 * np.pi, n)
                    q = np.stack([hit[0] + rr * np.cos(ph), hit[1] + rr * np.sin(ph), np.full(n, floor_z)], 1)
                    area = np.pi * rad**2
                else:
                    o = c + hx * rng.uniform(-1, 1, (n, 1)) + hy * rng.uniform(-1, 1, (n, 1))
                    q = np.stack([rng.uniform(ax0, ax1, n), rng.uniform(ay0, ay1, n), np.full(n, floor_z)], 1)
                    area = area_aim
                v = q - o
                d2 = np.sum(v * v, 1)
                d = v / np.sqrt(d2)[:, None]
                cos_l = d @ nl
                if spot:
                    keep = cos_l > np.cos(np.radians(cutoff))
                    wt = le[ch] * spot_falloff(cos_l, cutoff, beam) * (-d[:, 2]) * area / d2 / (batch * rounds)
                else:
                    keep = cos_l > 0
                    wt = le[ch] * cos_l * (-d[:, 2]) * area_l * area / d2 / (batch * rounds)
                o, d, wt = o[keep], d[keep], wt[keep]
                for _bounce in range(16):
                    if len(o) == 0:
                        break
                    ray = mi.Ray3f(mi.Point3f(*o.T.astype(np.float32)), mi.Vector3f(*d.T.astype(np.float32)))
                    si = scene.ray_intersect(ray)
                    tg = np.array(si.t, dtype=float)
                    tg[~np.array(si.is_valid())] = np.inf
                    with np.errstate(divide="ignore", invalid="ignore"):
                        tf = np.where(d[:, 2] < 0, (floor_z - o[:, 2]) / d[:, 2], np.inf)
                    on_floor = tf < tg
                    if on_floor.any():
                        p = o[on_floor] + d[on_floor] * tf[on_floor, None]
                        dd = d[on_floor]
                        col = ((p[:, 0] - x0) / (x1 - x0) * W).astype(int)
                        row = ((p[:, 1] - y0) / (y1 - y0) * H).astype(int)
                        ok = (col >= 0) & (col < W) & (row >= 0) & (row < H)
                        g = grain_at(nmap, p[ok, 0], p[ok, 1], x0, y0)
                        shade = np.maximum(0, -np.sum(dd[ok] * g, 1)) / np.maximum(1e-3, -dd[ok, 2])
                        E[ch] += np.bincount(row[ok] * W + col[ok], weights=wt[on_floor][ok] * shade, minlength=H * W)
                    hit = np.isfinite(tg) & ~on_floor
                    o, d, wt = o[hit], d[hit], wt[hit]
                    p = o + d * tg[hit, None]
                    nrm = np.stack([np.array(si.sh_frame.n.x), np.array(si.sh_frame.n.y), np.array(si.sh_frame.n.z)], 1)[hit].astype(float)
                    out = np.sum(d * nrm, 1) > 0  # Leaving the glass.
                    nrm[out] *= -1
                    eta = np.where(out, ior, 1 / ior)
                    cosi = np.clip(-np.sum(d * nrm, 1), 0, 1)
                    fr, ct = fresnel(cosi, eta)
                    refl = rng.random(len(d)) < fr
                    d = np.where(
                        refl[:, None],
                        d + 2 * cosi[:, None] * nrm,
                        eta[:, None] * d + (eta * cosi - ct)[:, None] * nrm,
                    )
                    d /= np.linalg.norm(d, axis=1, keepdims=True)
                    o = p + d * 3e-4
    texel = (x1 - x0) / W * (y1 - y0) / H
    E = E.reshape(3, H, W).transpose(1, 2, 0) / texel
    # A little density smoothing, then the sky's soft light all over.
    E = blur2(E, 1) + hexrgb(L["ambient"][0]) * L["ambient"][1]
    return E


def blur2(img, r):
    for _ in range(2):
        for ax in (0, 1):
            pad = [(r + 1, r) if a == ax else (0, 0) for a in range(img.ndim)]
            c = np.cumsum(np.pad(img, pad, mode="edge"), axis=ax)
            hi = np.take(c, np.arange(2 * r + 1, c.shape[ax]), axis=ax)
            lo = np.take(c, np.arange(0, c.shape[ax] - 2 * r - 1), axis=ax)
            img = (hi - lo) / (2 * r + 1)
    return img


def scene_dict(look, w, h, spp, mesh, floor_z, ior, region, lit):
    L = STUDIO[look]
    x0, x1, y0, y1 = region
    d = {
        "type": "scene",
        "integrator": {"type": "path", "max_depth": 24},
        "sensor": {
            "type": "perspective",
            "fov": CAMERA["fov"],
            "fov_axis": "x",
            "to_world": T().look_at(origin=CAMERA["origin"], target=CAMERA["target"], up=[0, 0, 1]),
            "film": {"type": "hdrfilm", "width": w, "height": h, "rfilter": {"type": "gaussian"}},
            "sampler": {"type": "independent", "sample_count": spp},
        },
        "env": {"type": "envmap", "bitmap": studio(look), "to_world": T().rotate([1, 0, 0], 90)},
    }
    _, rough = L["floor"]
    # The surface glows with the light baked onto it (its diffuse part);
    # its satin coat reflects the lights, the studio and the glass.
    d["floor"] = {
        "type": "rectangle",
        "to_world": T().translate([(x0 + x1) / 2, (y0 + y1) / 2, floor_z]) @ T().scale([(x1 - x0) / 2, (y1 - y0) / 2, 1]),
        "emitter": {"type": "area", "radiance": {"type": "bitmap", "bitmap": lit, "raw": True, "filter_type": "bilinear", "wrap_mode": "clamp"}},
        "bsdf": {
            "type": "normalmap",
            "normalmap": {"type": "bitmap", "bitmap": GRAIN, "raw": True, "to_uv": T().scale([(x1 - x0) / TILE, (y1 - y0) / TILE, 1])},
            "bsdf": {
                "type": "roughplastic",
                "distribution": "ggx",
                "alpha": rough,
                "specular_reflectance": {"type": "rgb", "value": [0.25, 0.25, 0.25]},
                "diffuse_reflectance": {"type": "rgb", "value": [0, 0, 0]},
            },
        },
    }
    d["glass"] = {"type": "ply", "filename": mesh, "bsdf": {"type": "dielectric", "int_ior": ior, "ext_ior": 1.0}}
    # Only the spotlights: what the broad lights give the surface is baked
    # onto it, and seen through the glass they would only add sparkle.
    for i, light in enumerate(L["lights"]):
        if light[0] == "spot":
            add_light(d, i, light)
    return d


GRAIN = None


def render(look, w, h, spp, mesh, floor_z, photons):
    global GRAIN
    if GRAIN is None:
        GRAIN = grain_normals()
    region = floor_region(w, h, floor_z)
    E = bake(look, mesh, floor_z, region, 1280 if photons >= 8_000_000 else 640, photons)
    radiance = E * hexrgb(STUDIO[look]["floor"][0]) / np.pi
    # Rows run with v; the bitmap's first row is v = 0.
    lit = mi.Bitmap(np.ascontiguousarray(radiance.astype(np.float32)))
    img = np.empty((h, w, 3), np.float32)
    for ch, ior in enumerate(IOR):
        scene = mi.load_dict(scene_dict(look, w, h, spp, mesh, floor_z, ior, region, lit))
        img[..., ch] = np.array(mi.render(scene, seed=7), np.float32)[..., ch]
    return finish(despeckle(img), STUDIO[look]["exposure"])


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
    ap.add_argument("--mesh-res", type=float, default=0.016, help="the glass's voxel size")
    ap.add_argument("--photons", type=int, default=16_000_000, help="light rays per light and colour")
    ap.add_argument("--look", choices=list(STUDIO), action="append")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        mesh = os.path.join(tmp, "glass.ply")
        # The glass hovers over the surface, so what it throws lands beside it.
        floor_z = glass_mesh(mesh, a.mesh_res) - 1.6
        for look in a.look or STUDIO:
            p = os.path.join(a.out, f"liquid-{look}.jpg")
            render(look, a.width, a.height, a.spp, mesh, floor_z, a.photons).save(p, quality=93, subsampling=0, optimize=True)
            print(p)


if __name__ == "__main__":
    main()
