//! Material 3 Expressive shapes: the soft, scalloped and petalled outlines
//! that icons and buttons sit in. Each is a closed outline around the unit
//! circle, made from a radius that changes with the angle, so it scales to
//! any square and stays smooth.

use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    Circle,
    /// A rounded square (corners a third of the side).
    Squircle,
    /// Scalloped edges: 4, 6, 9 or 12 soft bumps.
    Cookie4,
    Cookie6,
    Cookie9,
    Cookie12,
    /// Four round leaves.
    Clover4,
    /// Eight soft petals.
    Flower,
    /// Many small rays (a sun's outline).
    SoftBurst,
    /// A pebble: a slightly squashed, tilted circle.
    Pebble,
}

/// Shapes in the order apps get them, so neighbours differ.
pub const CYCLE: [Shape; 6] = [Shape::Circle, Shape::Cookie9, Shape::Squircle, Shape::Clover4, Shape::Cookie12, Shape::Cookie6];

impl Shape {
    /// The outline's radius at angle `a` (radians), for a shape whose
    /// widest point is 1.
    pub fn radius(self, a: f32) -> f32 {
        let wave = |n: f32, depth: f32| (1.0 + depth * (n * a).cos()) / (1.0 + depth);
        match self {
            Shape::Circle => 1.0,
            Shape::Squircle => {
                // Superellipse |x|^4 + |y|^4 = 1.
                let (c, s) = (a.cos().abs(), a.sin().abs());
                1.0 / (c.powi(4) + s.powi(4)).powf(0.25)
            }
            Shape::Cookie4 => wave(4.0, 0.06),
            Shape::Cookie6 => wave(6.0, 0.06),
            Shape::Cookie9 => wave(9.0, 0.055),
            Shape::Cookie12 => wave(12.0, 0.045),
            // Rounded leaves: |cos| keeps the gaps narrow and the lobes full.
            Shape::Clover4 => 0.76 + 0.24 * (2.0 * a).cos().abs().powf(0.7),
            Shape::Flower => wave(8.0, 0.1),
            Shape::SoftBurst => wave(10.0, 0.09),
            Shape::Pebble => {
                let t = a - 0.5;
                1.0 / (t.cos().powi(2) + (t.sin() / 0.88).powi(2)).sqrt()
            }
        }
    }

    /// The outline as `n` points around the unit circle (centre 0,0,
    /// y down), starting at the top.
    pub fn outline(self, n: usize) -> Vec<(f32, f32)> {
        let n = n.max(8);
        // The widest radius, so every shape fills its square.
        let widest = (0..720).map(|i| self.radius(i as f32 / 720.0 * TAU)).fold(0.0f32, f32::max).max(1e-3);
        (0..n)
            .map(|i| {
                let a = i as f32 / n as f32 * TAU - TAU / 4.0;
                let r = self.radius(a) / widest;
                (r * a.cos(), r * a.sin())
            })
            .collect()
    }

    /// A stable shape for `key` (an app's id), from [`CYCLE`].
    pub fn for_key(key: &str) -> Shape {
        CYCLE[(hash(key) % CYCLE.len() as u64) as usize]
    }
}

/// A small, stable hash (FNV-1a) for picking shapes and tints.
pub fn hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.to_ascii_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A stable tint (index into the six tinted families) for `key`.
pub fn tint_for_key(key: &str) -> usize {
    ((hash(key) >> 8) % 6) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_fill_their_square() {
        for s in [
            Shape::Circle,
            Shape::Squircle,
            Shape::Cookie4,
            Shape::Cookie6,
            Shape::Cookie9,
            Shape::Cookie12,
            Shape::Clover4,
            Shape::Flower,
            Shape::SoftBurst,
            Shape::Pebble,
        ] {
            let pts = s.outline(96);
            assert_eq!(pts.len(), 96);
            let far = pts.iter().map(|(x, y)| (x * x + y * y).sqrt()).fold(0.0f32, f32::max);
            assert!((far - 1.0).abs() < 0.02, "{s:?} reaches the edge: {far}");
            let near = pts.iter().map(|(x, y)| (x * x + y * y).sqrt()).fold(9.0f32, f32::min);
            assert!(near > 0.6, "{s:?} is not too thin: {near}");
            // Starts at the top.
            assert!(pts[0].0.abs() < 1e-4 && pts[0].1 < 0.0);
        }
        // A cookie has bumps; a circle does not.
        let spread = |s: Shape| {
            let r: Vec<f32> = s.outline(180).iter().map(|(x, y)| (x * x + y * y).sqrt()).collect();
            r.iter().cloned().fold(0.0f32, f32::max) - r.iter().cloned().fold(9.0f32, f32::min)
        };
        assert!(spread(Shape::Circle) < 1e-3);
        assert!(spread(Shape::Cookie9) > 0.05);
    }

    #[test]
    fn keys_pick_stable_shapes_and_tints() {
        assert_eq!(Shape::for_key("Microsoft.Windows.Explorer"), Shape::for_key("microsoft.windows.explorer"));
        assert!(tint_for_key("notepad") < 6);
        let shapes: std::collections::HashSet<_> = ["a", "b", "c", "d", "e", "f", "g", "h"].iter().map(|k| Shape::for_key(k)).collect();
        assert!(shapes.len() > 2, "keys spread over shapes");
    }
}
