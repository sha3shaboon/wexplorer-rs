//! Photo edits: quarter turns and mirroring, cropping (free or to an
//! aspect ratio, by dragging edges and corners), and brightness, contrast
//! and saturation; applied to BGRA pixels for both the preview and the
//! saved file.

use crate::i18n::tr;

/// A quarter-turn rotation and mirror: the eight ways a photo can face.
/// The source is mirrored first (if `flip`), then turned `rot` quarter
/// turns clockwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orient {
    pub rot: u8,
    pub flip: bool,
}

impl Orient {
    /// From an EXIF orientation tag (1–8; anything else is upright).
    pub fn from_exif(v: u16) -> Orient {
        let (rot, flip) = match v {
            2 => (0, true),
            3 => (2, false),
            4 => (2, true),
            5 => (3, true),
            6 => (1, false),
            7 => (1, true),
            8 => (3, false),
            _ => (0, false),
        };
        Orient { rot, flip }
    }

    pub fn rotate(self, clockwise: bool) -> Orient {
        Orient { rot: (self.rot + if clockwise { 1 } else { 3 }) % 4, flip: self.flip }
    }

    /// Mirrors left to right, as the photo now faces.
    pub fn flip_h(self) -> Orient {
        Orient { rot: (4 - self.rot) % 4, flip: !self.flip }
    }

    /// Mirrors top to bottom, as the photo now faces.
    pub fn flip_v(self) -> Orient {
        Orient { rot: (6 - self.rot) % 4, flip: !self.flip }
    }

    /// Composes: `self` then `next`.
    pub fn then(self, next: Orient) -> Orient {
        // next = R^b F^g; self = R^a F^f. R^b F^g R^a F^f: moving F past
        // R^a reverses it.
        let a = if next.flip { (4 - self.rot) % 4 } else { self.rot };
        Orient { rot: (next.rot + a) % 4, flip: self.flip ^ next.flip }
    }

    pub fn is_identity(self) -> bool {
        self == Orient::default()
    }

    /// The size after turning.
    pub fn size(self, w: u32, h: u32) -> (u32, u32) {
        if self.rot % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// Where source pixel (x, y) of a w×h image lands.
    pub fn map(self, x: u32, y: u32, w: u32, h: u32) -> (u32, u32) {
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        if self.flip {
            x = w - 1 - x;
        }
        for _ in 0..self.rot {
            let nx = h - 1 - y;
            y = x;
            x = nx;
            std::mem::swap(&mut w, &mut h);
        }
        (x, y)
    }

    /// Turns BGRA pixels (rows of `w * 4` bytes).
    pub fn apply(self, px: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
        if self.is_identity() {
            return (px.to_vec(), w, h);
        }
        let (nw, nh) = self.size(w, h);
        let mut out = vec![0u8; px.len()];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = self.map(x, y, w, h);
                let s = ((y * w + x) * 4) as usize;
                let d = ((dy * nw + dx) * 4) as usize;
                out[d..d + 4].copy_from_slice(&px[s..s + 4]);
            }
        }
        (out, nw, nh)
    }
}

/// A crop, as fractions (0–1) of the turned photo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Default for Crop {
    fn default() -> Self {
        Crop::FULL
    }
}

/// What part of the crop frame is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    /// The inside: moves the whole frame.
    Move,
}

/// The aspect ratios the crop offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Aspect {
    #[default]
    Free,
    Original,
    Square,
    FourThree,
    SixteenNine,
    ThreeTwo,
}

impl Aspect {
    pub const ALL: [Aspect; 6] = [Aspect::Free, Aspect::Original, Aspect::Square, Aspect::FourThree, Aspect::SixteenNine, Aspect::ThreeTwo];

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Free => tr("Free"),
            Aspect::Original => tr("Original"),
            Aspect::Square => tr("Square"),
            Aspect::FourThree => "4:3",
            Aspect::SixteenNine => "16:9",
            Aspect::ThreeTwo => "3:2",
        }
    }

    /// Width over height in pixels, for a photo of w×h; None when free.
    /// Ratios follow the photo's own direction (a portrait photo gets 3:4).
    pub fn ratio(self, w: u32, h: u32) -> Option<f64> {
        let r = match self {
            Aspect::Free => return None,
            Aspect::Original => return Some(w as f64 / h.max(1) as f64),
            Aspect::Square => 1.0,
            Aspect::FourThree => 4.0 / 3.0,
            Aspect::SixteenNine => 16.0 / 9.0,
            Aspect::ThreeTwo => 1.5,
        };
        Some(if h > w { 1.0 / r } else { r })
    }
}

impl Crop {
    pub const FULL: Crop = Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

    pub fn is_full(&self) -> bool {
        self.x <= 1e-6 && self.y <= 1e-6 && self.w >= 1.0 - 1e-6 && self.h >= 1.0 - 1e-6
    }

    /// In pixels of a w×h photo: (x, y, width, height), at least 1×1.
    pub fn pixels(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let x = ((self.x * w as f64).round() as u32).min(w.saturating_sub(1));
        let y = ((self.y * h as f64).round() as u32).min(h.saturating_sub(1));
        let cw = ((self.w * w as f64).round() as u32).clamp(1, w - x);
        let ch = ((self.h * h as f64).round() as u32).clamp(1, h - y);
        (x, y, cw, ch)
    }

    /// The largest crop of pixel ratio `ratio` centred on this one's
    /// centre, inside the photo (w×h pixels).
    pub fn to_ratio(&self, ratio: f64, w: u32, h: u32) -> Crop {
        let fr = frac_ratio(ratio, w, h);
        let (cx, cy) = (self.x + self.w / 2.0, self.y + self.h / 2.0);
        let (mut nw, mut nh) = (self.w, self.w / fr);
        if nh > self.h {
            nh = self.h;
            nw = nh * fr;
        }
        let mut c = Crop { x: cx - nw / 2.0, y: cy - nh / 2.0, w: nw, h: nh };
        c.x = c.x.clamp(0.0, 1.0 - c.w);
        c.y = c.y.clamp(0.0, 1.0 - c.h);
        c
    }

    /// Drags `handle` by (dx, dy) fractions. The frame stays inside the
    /// photo and at least `min` across; with a `ratio` (of fractions:
    /// see [`frac_ratio`]) corners keep it (edges are then ignored).
    pub fn drag(&self, handle: Handle, (dx, dy): (f64, f64), min: f64, ratio: Option<f64>) -> Crop {
        let (mut l, mut t, mut r, mut b) = (self.x, self.y, self.x + self.w, self.y + self.h);
        match handle {
            Handle::Move => {
                let mx = dx.clamp(-l, 1.0 - r);
                let my = dy.clamp(-t, 1.0 - b);
                return Crop { x: l + mx, y: t + my, w: self.w, h: self.h };
            }
            _ if ratio.is_some() && matches!(handle, Handle::Top | Handle::Bottom | Handle::Left | Handle::Right) => return *self,
            _ => {}
        }
        let left = matches!(handle, Handle::TopLeft | Handle::BottomLeft | Handle::Left);
        let right = matches!(handle, Handle::TopRight | Handle::BottomRight | Handle::Right);
        let top = matches!(handle, Handle::TopLeft | Handle::TopRight | Handle::Top);
        let bottom = matches!(handle, Handle::BottomLeft | Handle::BottomRight | Handle::Bottom);
        if left {
            l = (l + dx).clamp(0.0, r - min);
        }
        if right {
            r = (r + dx).clamp(l + min, 1.0);
        }
        if top {
            t = (t + dy).clamp(0.0, b - min);
        }
        if bottom {
            b = (b + dy).clamp(t + min, 1.0);
        }
        if let Some(ratio) = ratio {
            // Keep the ratio from the dragged corner's opposite corner:
            // height follows width, shrinking both if that would leave the photo.
            let fr = ratio;
            let mut nw = r - l;
            let mut nh = nw / fr;
            let room_h = if top { b } else { 1.0 - t };
            if nh > room_h {
                nh = room_h;
                nw = nh * fr;
            }
            if left {
                l = r - nw;
            } else {
                r = l + nw;
            }
            if top {
                t = b - nh;
            } else {
                b = t + nh;
            }
        }
        Crop { x: l, y: t, w: r - l, h: b - t }
    }

    /// Cuts BGRA pixels.
    pub fn apply(&self, px: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
        if self.is_full() {
            return (px.to_vec(), w, h);
        }
        let (x, y, cw, ch) = self.pixels(w, h);
        let mut out = Vec::with_capacity((cw * ch * 4) as usize);
        for row in y..y + ch {
            let s = ((row * w + x) * 4) as usize;
            out.extend_from_slice(&px[s..s + (cw * 4) as usize]);
        }
        (out, cw, ch)
    }
}

/// A pixel width-over-height ratio as a ratio of crop fractions, for a
/// w×h photo.
pub fn frac_ratio(ratio: f64, w: u32, h: u32) -> f64 {
    ratio * h as f64 / w.max(1) as f64
}

/// Light and colour, each from -1 to 1 (0 leaves the photo alone).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Adjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
}

impl Adjust {
    pub fn is_identity(&self) -> bool {
        self.brightness.abs() < 1e-4 && self.contrast.abs() < 1e-4 && self.saturation.abs() < 1e-4
    }

    /// Adjusts BGRA pixels in place (alpha is kept).
    pub fn apply(&self, px: &mut [u8]) {
        if self.is_identity() {
            return;
        }
        // Brightness and contrast are per channel: a table.
        let gain = 1.0 + self.contrast.clamp(-1.0, 1.0);
        let lift = self.brightness.clamp(-1.0, 1.0) * 0.5;
        let mut lut = [0f32; 256];
        for (i, v) in lut.iter_mut().enumerate() {
            *v = ((i as f32 / 255.0 - 0.5) * gain + 0.5 + lift).clamp(0.0, 1.0) * 255.0;
        }
        let sat = 1.0 + self.saturation.clamp(-1.0, 1.0);
        for p in px.chunks_exact_mut(4) {
            let (b, g, r) = (lut[p[0] as usize], lut[p[1] as usize], lut[p[2] as usize]);
            let y = 0.0722 * b + 0.7152 * g + 0.2126 * r;
            let f = |c: f32| (y + (c - y) * sat).round().clamp(0.0, 255.0) as u8;
            p[0] = f(b);
            p[1] = f(g);
            p[2] = f(r);
        }
    }
}

/// Every edit made to a photo.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edits {
    pub orient: Orient,
    pub crop: Crop,
    pub adjust: Adjust,
}

impl Edits {
    pub fn is_identity(&self) -> bool {
        self.orient.is_identity() && self.crop.is_full() && self.adjust.is_identity()
    }

    /// Turns, crops and adjusts BGRA pixels.
    pub fn apply(&self, px: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
        let (p, w, h) = self.orient.apply(px, w, h);
        let (mut p, w, h) = self.crop.apply(&p, w, h);
        self.adjust.apply(&mut p);
        (p, w, h)
    }
}

/// The file name "Save a copy" uses: "photo (edited).jpg", then
/// "photo (edited 2).jpg" if that is taken (`taken` says whether a name
/// exists).
pub fn copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (name, String::new()),
    };
    let mut n = format!("{stem} (edited){ext}");
    let mut k = 2;
    while taken(&n) {
        n = format!("{stem} (edited {k}){ext}");
        k += 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3×2 image whose pixel bytes are its index.
    fn img() -> Vec<u8> {
        (0..6u8).flat_map(|i| [i, i, i, 255]).collect()
    }

    fn ids(px: &[u8]) -> Vec<u8> {
        px.chunks(4).map(|p| p[0]).collect()
    }

    #[test]
    fn rotations() {
        // 0 1 2
        // 3 4 5
        let (p, w, h) = Orient::default().rotate(true).apply(&img(), 3, 2);
        assert_eq!((w, h), (2, 3));
        assert_eq!(ids(&p), vec![3, 0, 4, 1, 5, 2]);
        let (p, _, _) = Orient::default().rotate(false).apply(&img(), 3, 2);
        assert_eq!(ids(&p), vec![2, 5, 1, 4, 0, 3]);
        let (p, _, _) = Orient::default().flip_h().apply(&img(), 3, 2);
        assert_eq!(ids(&p), vec![2, 1, 0, 5, 4, 3]);
        let (p, _, _) = Orient::default().flip_v().apply(&img(), 3, 2);
        assert_eq!(ids(&p), vec![3, 4, 5, 0, 1, 2]);
        // Turned, then mirrored as it now faces.
        let (p, _, _) = Orient::default().rotate(true).flip_h().apply(&img(), 3, 2);
        assert_eq!(ids(&p), vec![0, 3, 1, 4, 2, 5]);
        let (p, _, _) = Orient::default().rotate(true).flip_v().apply(&img(), 3, 2);
        assert_eq!(ids(&p), vec![5, 2, 4, 1, 3, 0]);
        assert!(Orient::default().rotate(true).rotate(false).is_identity());
        assert!(Orient::default().flip_h().flip_h().is_identity());
    }

    #[test]
    fn composition_matches_steps() {
        let all: Vec<Orient> = (0..8).map(|i| Orient { rot: i % 4, flip: i >= 4 }).collect();
        for &a in &all {
            for &b in &all {
                let (p1, w1, h1) = a.apply(&img(), 3, 2);
                let (p1, _, _) = b.apply(&p1, w1, h1);
                let (p2, _, _) = a.then(b).apply(&img(), 3, 2);
                assert_eq!(ids(&p1), ids(&p2), "{a:?} then {b:?}");
            }
        }
    }

    #[test]
    fn exif() {
        assert_eq!(Orient::from_exif(6), Orient { rot: 1, flip: false });
        assert_eq!(Orient::from_exif(1), Orient::default());
        assert_eq!(Orient::from_exif(99), Orient::default());
        // 5 is the transpose: rows become columns.
        let (p, _, _) = Orient::from_exif(5).apply(&img(), 3, 2);
        assert_eq!(ids(&p), vec![0, 3, 1, 4, 2, 5]);
    }

    #[test]
    fn crops() {
        let c = Crop { x: 1.0 / 3.0, y: 0.5, w: 2.0 / 3.0, h: 0.5 };
        assert_eq!(c.pixels(3, 2), (1, 1, 2, 1));
        let (p, w, h) = c.apply(&img(), 3, 2);
        assert_eq!((w, h, ids(&p)), (2, 1, vec![4, 5]));
        assert!(Crop::FULL.is_full());
        let sq = Crop::FULL.to_ratio(1.0, 400, 200);
        assert!((sq.w - 0.5).abs() < 1e-9 && (sq.h - 1.0).abs() < 1e-9 && (sq.x - 0.25).abs() < 1e-9);
        assert_eq!(Aspect::FourThree.ratio(300, 400), Some(0.75));
        assert_eq!(Aspect::Free.ratio(1, 1), None);
    }

    #[test]
    fn dragging() {
        let c = Crop::FULL;
        let d = c.drag(Handle::TopLeft, (0.2, 0.1), 0.05, None);
        assert!((d.x - 0.2).abs() < 1e-9 && (d.y - 0.1).abs() < 1e-9 && (d.w - 0.8).abs() < 1e-9);
        // Can't leave the photo or invert.
        let d2 = d.drag(Handle::Move, (-1.0, 5.0), 0.05, None);
        assert!((d2.x - 0.0).abs() < 1e-9 && (d2.y + d2.h - 1.0).abs() < 1e-9);
        let d3 = d.drag(Handle::Right, (-5.0, 0.0), 0.05, None);
        assert!((d3.w - 0.05).abs() < 1e-9);
        // A corner keeps a square square.
        let s = c.to_ratio(1.0, 100, 100).drag(Handle::BottomRight, (-0.3, 0.0), 0.05, Some(1.0));
        assert!((s.w - s.h).abs() < 1e-9 && (s.w - 0.7).abs() < 1e-9);
        // Edges are ignored with a ratio.
        assert_eq!(c.drag(Handle::Top, (0.0, 0.3), 0.05, Some(1.0)), c);
    }

    #[test]
    fn adjustments() {
        let mut px = vec![100, 150, 200, 255];
        Adjust::default().apply(&mut px);
        assert_eq!(px, vec![100, 150, 200, 255]);
        let mut b = px.clone();
        Adjust { brightness: 0.2, ..Default::default() }.apply(&mut b);
        assert!(b[0] > 100 && b[1] > 150 && b[2] > 200 && b[3] == 255);
        let mut g = px.clone();
        Adjust { saturation: -1.0, ..Default::default() }.apply(&mut g);
        assert!(g[0] == g[1] && g[1] == g[2]);
        let mut c = px.clone();
        Adjust { contrast: 1.0, ..Default::default() }.apply(&mut c);
        assert!(c[0] < 100 && c[2] > 200);
    }

    #[test]
    fn whole_pipeline_and_names() {
        let e = Edits { orient: Orient::default().rotate(true), crop: Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 / 3.0 }, ..Default::default() };
        let (p, w, h) = e.apply(&img(), 3, 2);
        assert_eq!((w, h, ids(&p)), (2, 1, vec![3, 0]));
        assert!(!e.is_identity());
        assert!(Edits::default().is_identity());
        assert_eq!(copy_name("a.b.jpg", |_| false), "a.b (edited).jpg");
        assert_eq!(copy_name("x.png", |n| n == "x (edited).png"), "x (edited 2).png");
    }
}
