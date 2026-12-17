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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::WallpaperMode;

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
