//! Geometry in device-independent pixels (DIPs) unless noted otherwise.

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Half-open containment: the right and bottom edges are outside.
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    /// True if the two rects overlap (touching edges do not count).
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }

    /// The part both cover, or `None` when they don't overlap.
    pub fn intersection(&self, o: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
    }

    /// Whether `o` lies wholly inside.
    pub fn holds(&self, o: &Rect) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }

    /// The smallest rect holding both (an empty one adds nothing).
    pub fn union(&self, o: Rect) -> Rect {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        let w = (self.w - 2.0 * dx).max(0.0);
        let h = (self.h - 2.0 * dy).max(0.0);
        Rect::new(self.x + dx, self.y + dy, w, h)
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    pub fn scale(&self, s: f32) -> Rect {
        Rect::new(self.x * s, self.y * s, self.w * s, self.h * s)
    }

    /// Scale an image of `src_w` x `src_h` into this rect.
    pub fn place_image(&self, src_w: f32, src_h: f32, mode: crate::config::WallpaperMode) -> Rect {
        use crate::config::WallpaperMode::*;
        if src_w <= 0.0 || src_h <= 0.0 {
            return *self;
        }
        match mode {
            Stretch | Tile => *self,
            Center => Rect::new(self.x + (self.w - src_w) / 2.0, self.y + (self.h - src_h) / 2.0, src_w, src_h),
            Fit | Fill | Span => {
                let sx = self.w / src_w;
                let sy = self.h / src_h;
                let s = if mode == Fit { sx.min(sy) } else { sx.max(sy) };
                let (w, h) = (src_w * s, src_h * s);
                Rect::new(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
            }
        }
    }
}

/// Integer rectangle in physical pixels (`RECT`-like, right/bottom exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    /// True when `self` covers all of `other`.
    pub fn covers(&self, other: &PxRect) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }
    pub fn intersects(&self, other: &PxRect) -> bool {
        self.left < other.right && other.left < self.right && self.top < other.bottom && other.top < self.bottom
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

/// Factor (never above 1) that shrinks an `iw` x `ih` image until it just
/// covers (`cover`) or fits inside a `w` x `h` box. Images are never enlarged
/// here: the renderer scales up for free, but decoding big is costly.
pub fn shrink_factor(iw: u32, ih: u32, w: u32, h: u32, cover: bool) -> f64 {
    let (iw, ih) = (iw.max(1) as f64, ih.max(1) as f64);
    let (sx, sy) = (w as f64 / iw, h as f64 / ih);
    let s = if cover { sx.max(sy) } else { sx.min(sy) };
    s.min(1.0)
}

/// How much of pixel (`x`, `y`) a disc filling a `size` x `size` square
/// covers, 0 to 1, with a one-pixel soft edge (to cut round pictures).
pub fn disc_coverage(x: u32, y: u32, size: u32) -> f32 {
    let r = size as f32 / 2.0;
    let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WallpaperMode;

    #[test]
    fn intersection_and_holding() {
        let a = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert_eq!(a.intersection(&Rect::new(80.0, 40.0, 50.0, 50.0)), Some(Rect::new(80.0, 40.0, 20.0, 10.0)));
        assert_eq!(a.intersection(&Rect::new(100.0, 0.0, 10.0, 10.0)), None);
        assert!(a.holds(&Rect::new(10.0, 10.0, 90.0, 40.0)));
        assert!(!a.holds(&Rect::new(10.0, 10.0, 90.0, 41.0)));
    }

    #[test]
    fn disc_edges() {
        assert_eq!(disc_coverage(32, 32, 64), 1.0);
        assert_eq!(disc_coverage(0, 0, 64), 0.0);
        assert_eq!(disc_coverage(63, 63, 64), 0.0);
        let edge = disc_coverage(0, 32, 64);
        assert!(edge > 0.0 && edge <= 1.0, "{edge}");
    }

    #[test]
    fn shrink_factor_cases() {
        // 4K wallpaper on a 1080p screen: halve it.
        assert_eq!(shrink_factor(3840, 2160, 1920, 1080, true), 0.5);
        // Covering a portrait screen keeps more of a landscape image.
        assert_eq!(shrink_factor(4000, 2000, 1000, 1000, true), 0.5);
        assert_eq!(shrink_factor(4000, 2000, 1000, 1000, false), 0.25);
        // Small images are never enlarged.
        assert_eq!(shrink_factor(800, 600, 1920, 1080, true), 1.0);
        assert_eq!(shrink_factor(0, 0, 10, 10, true), 1.0);
    }

    #[test]
    fn contains_is_half_open() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(r.contains(Point::new(0.0, 0.0)));
        assert!(r.contains(Point::new(9.9, 9.9)));
        assert!(!r.contains(Point::new(10.0, 5.0)));
    }

    #[test]
    fn fill_covers_and_fit_is_inside() {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let fill = screen.place_image(1000.0, 1000.0, WallpaperMode::Fill);
        assert!(fill.w >= screen.w && fill.h >= screen.h);
        let fit = screen.place_image(1000.0, 1000.0, WallpaperMode::Fit);
        assert!(fit.w <= screen.w && fit.h <= screen.h);
        assert_eq!(fit.h, 1080.0);
        assert_eq!(fit.x, (1920.0 - 1080.0) / 2.0);
    }

    #[test]
    fn center_keeps_size() {
        let screen = Rect::new(100.0, 0.0, 200.0, 100.0);
        let c = screen.place_image(50.0, 20.0, WallpaperMode::Center);
        assert_eq!(c, Rect::new(175.0, 40.0, 50.0, 20.0));
    }

    #[test]
    fn covers() {
        let mon = PxRect::new(0, 0, 1920, 1080);
        assert!(PxRect::new(-8, -8, 1928, 1088).covers(&mon));
        assert!(!PxRect::new(0, 0, 1920, 1040).covers(&mon));
    }
}
