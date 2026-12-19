//! The image viewport: fitting a photo to the window, zooming about the
//! pointer, panning, and keeping the photo where it can be seen.

use crate::{Point, Rect};

pub const ZOOM_MIN: f32 = 0.02;
pub const ZOOM_MAX: f32 = 32.0;
/// The zoom levels the + and − keys step through.
pub const STEPS: &[f32] = &[0.05, 0.1, 0.125, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 32.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Display pixels per photo pixel, when not fitting.
    pub zoom: f32,
    /// The photo point at the view's centre (photo pixels).
    pub cx: f32,
    pub cy: f32,
    /// Fit the photo to the view (and follow resizes).
    pub fit: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { zoom: 1.0, cx: 0.0, cy: 0.0, fit: true }
    }
}

/// The scale that shows all of a w×h photo in `view`, never enlarging a
/// photo smaller than the view.
pub fn fit_scale(w: f32, h: f32, view: Rect) -> f32 {
    if w <= 0.0 || h <= 0.0 {
        return 1.0;
    }
    (view.w / w).min(view.h / h).min(1.0)
}

impl Viewport {
    /// The scale in use.
    pub fn scale(&self, w: f32, h: f32, view: Rect) -> f32 {
        if self.fit {
            fit_scale(w, h, view)
        } else {
            self.zoom
        }
    }

    /// Where the photo draws.
    pub fn dest(&self, w: f32, h: f32, view: Rect) -> Rect {
        let s = self.scale(w, h, view);
        let (cx, cy) = if self.fit { (w / 2.0, h / 2.0) } else { (self.cx, self.cy) };
        let x = view.x + view.w / 2.0 - cx * s;
        let y = view.y + view.h / 2.0 - cy * s;
        Rect::new(x, y, w * s, h * s)
    }

    /// The photo point under view point `p`.
    pub fn to_image(&self, w: f32, h: f32, view: Rect, p: Point) -> Point {
        let d = self.dest(w, h, view);
        let s = self.scale(w, h, view);
        Point::new((p.x - d.x) / s, (p.y - d.y) / s)
    }

    /// Zooms to `zoom`, keeping the photo point under `at` where it is.
    pub fn zoom_to(&mut self, w: f32, h: f32, view: Rect, zoom: f32, at: Point) {
        let before = self.to_image(w, h, view, at);
        if self.fit {
            self.cx = w / 2.0;
            self.cy = h / 2.0;
        }
        self.fit = false;
        self.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        // The view point `at` must show `before`.
        self.cx = before.x - (at.x - (view.x + view.w / 2.0)) / self.zoom;
        self.cy = before.y - (at.y - (view.y + view.h / 2.0)) / self.zoom;
        self.clamp(w, h, view);
    }

    /// Zooms by `factor` about `at` (a wheel notch, a pinch).
    pub fn zoom_by(&mut self, w: f32, h: f32, view: Rect, factor: f32, at: Point) {
        let z = self.scale(w, h, view) * factor;
        self.zoom_to(w, h, view, z, at);
    }

    /// The next zoom level up or down from the current scale, about the centre.
    pub fn step(&mut self, w: f32, h: f32, view: Rect, up: bool) {
        let s = self.scale(w, h, view);
        let z = if up {
            STEPS.iter().copied().find(|&z| z > s * 1.001).unwrap_or(ZOOM_MAX)
        } else {
            STEPS.iter().rev().copied().find(|&z| z < s * 0.999).unwrap_or(ZOOM_MIN)
        };
        let c = Point::new(view.x + view.w / 2.0, view.y + view.h / 2.0);
        self.zoom_to(w, h, view, z, c);
    }

    /// Moves the photo by (dx, dy) display pixels.
    pub fn pan(&mut self, w: f32, h: f32, view: Rect, dx: f32, dy: f32) {
        if self.fit {
            return;
        }
        self.cx -= dx / self.zoom;
        self.cy -= dy / self.zoom;
        self.clamp(w, h, view);
    }

    /// Whether panning does anything (the photo is larger than the view).
    pub fn can_pan(&self, w: f32, h: f32, view: Rect) -> bool {
        let d = self.dest(w, h, view);
        d.w > view.w + 0.5 || d.h > view.h + 0.5
    }

    /// Keeps a photo smaller than the view centred, and a larger one
    /// covering it.
    pub fn clamp(&mut self, w: f32, h: f32, view: Rect) {
        if self.fit {
            return;
        }
        let half_w = view.w / 2.0 / self.zoom;
        let half_h = view.h / 2.0 / self.zoom;
        self.cx = if w * self.zoom <= view.w { w / 2.0 } else { self.cx.clamp(half_w, w - half_w) };
        self.cy = if h * self.zoom <= view.h { h / 2.0 } else { self.cy.clamp(half_h, h - half_h) };
    }

    /// Zoom as the toolbar shows it: "100%".
    pub fn label(&self, w: f32, h: f32, view: Rect) -> String {
        format!("{}%", (self.scale(w, h, view) * 100.0).round() as i32)
    }
}

/// Where a video of w×h draws in `view`: as large as fits, centred.
pub fn letterbox(w: f32, h: f32, view: Rect) -> Rect {
    if w <= 0.0 || h <= 0.0 {
        return view;
    }
    let s = (view.w / w).min(view.h / h);
    let (dw, dh) = (w * s, h * s);
    Rect::new(view.x + (view.w - dw) / 2.0, view.y + (view.h - dh) / 2.0, dw, dh)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect::new(0.0, 0.0, 800.0, 600.0);

    #[test]
    fn fits() {
        let v = Viewport::default();
        assert_eq!(v.scale(1600.0, 600.0, VIEW), 0.5);
        assert_eq!(v.dest(1600.0, 600.0, VIEW), Rect::new(0.0, 150.0, 800.0, 300.0));
        // Small photos stay at 100 %.
        assert_eq!(v.dest(100.0, 100.0, VIEW), Rect::new(350.0, 250.0, 100.0, 100.0));
        assert_eq!(v.label(1600.0, 600.0, VIEW), "50%");
    }

    #[test]
    fn zoom_keeps_point_under_pointer() {
        let mut v = Viewport::default();
        let (w, h) = (4000.0, 3000.0);
        let at = Point::new(600.0, 200.0);
        let before = v.to_image(w, h, VIEW, at);
        v.zoom_by(w, h, VIEW, 4.0, at);
        assert!(!v.fit);
        let after = v.to_image(w, h, VIEW, at);
        assert!((before.x - after.x).abs() < 0.5 && (before.y - after.y).abs() < 0.5, "{before:?} {after:?}");
    }

    #[test]
    fn steps_and_pan_clamp() {
        let mut v = Viewport::default();
        let (w, h) = (4000.0, 3000.0);
        v.step(w, h, VIEW, true); // fit is 0.2 → 0.25
        assert_eq!(v.zoom, 0.25);
        v.step(w, h, VIEW, false);
        assert_eq!(v.zoom, 0.125);
        // Smaller than the view: always centred.
        v.pan(w, h, VIEW, 300.0, 0.0);
        assert_eq!((v.cx, v.cy), (2000.0, 1500.0));
        assert!(!v.can_pan(w, h, VIEW));
        v.zoom_to(w, h, VIEW, 1.0, Point::new(400.0, 300.0));
        assert!(v.can_pan(w, h, VIEW));
        v.pan(w, h, VIEW, 1e6, 1e6);
        // Top-left corner reached, not past it.
        assert_eq!(v.dest(w, h, VIEW).x, 0.0);
        assert_eq!(v.dest(w, h, VIEW).y, 0.0);
    }

    #[test]
    fn letterboxes() {
        assert_eq!(letterbox(1920.0, 1080.0, VIEW), Rect::new(0.0, 75.0, 800.0, 450.0));
        assert_eq!(letterbox(0.0, 0.0, VIEW), VIEW);
    }
}
