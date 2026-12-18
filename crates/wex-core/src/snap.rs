//! Window snapping: where Win+arrow sends a window from where it is, the
//! zones as fractions of a monitor's work area, and the snap layouts
//! offered by Win+Z.

use crate::geom::PxRect;
use crate::keys::Arrow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Restored,
    Maximized,
    Minimized,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Where a Win+arrow press goes: a zone, on the monitor `monitor` steps to
/// the right (negative: left) of the current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub zone: Zone,
    pub monitor: i32,
}

fn here(zone: Zone) -> Step {
    Step { zone, monitor: 0 }
}

/// The next zone for a Win+arrow press. Pushing a half or quarter further
/// out moves it to the facing side of the next monitor (nothing when there
/// is none); pushing it back in restores the window.
pub fn next(cur: Zone, a: Arrow) -> Step {
    use Arrow as A;
    use Zone as Z;
    let other = |zone, monitor| Step { zone, monitor };
    match (cur, a) {
        (Z::Restored | Z::Maximized, A::Left) => here(Z::Left),
        (Z::Restored | Z::Maximized, A::Right) => here(Z::Right),
        (Z::Restored | Z::Maximized, A::Up) => here(Z::Maximized),
        (Z::Restored, A::Down) => here(Z::Minimized),
        (Z::Maximized, A::Down) => here(Z::Restored),
        (Z::Minimized, A::Up) => here(Z::Restored),
        (Z::Minimized, _) => here(Z::Minimized),
        (Z::Left, A::Left) => other(Z::Right, -1),
        (Z::Left, A::Right) => here(Z::Restored),
        (Z::Left, A::Up) => here(Z::TopLeft),
        (Z::Left, A::Down) => here(Z::BottomLeft),
        (Z::Right, A::Right) => other(Z::Left, 1),
        (Z::Right, A::Left) => here(Z::Restored),
        (Z::Right, A::Up) => here(Z::TopRight),
        (Z::Right, A::Down) => here(Z::BottomRight),
        (Z::TopLeft | Z::TopRight, A::Up) => here(Z::Maximized),
        (Z::TopLeft, A::Down) => here(Z::Left),
        (Z::TopRight, A::Down) => here(Z::Right),
        (Z::BottomLeft, A::Up) => here(Z::Left),
        (Z::BottomRight, A::Up) => here(Z::Right),
        (Z::BottomLeft | Z::BottomRight, A::Down) => here(Z::Minimized),
        (Z::TopLeft, A::Right) => here(Z::TopRight),
        (Z::TopRight, A::Left) => here(Z::TopLeft),
        (Z::BottomLeft, A::Right) => here(Z::BottomRight),
        (Z::BottomRight, A::Left) => here(Z::BottomLeft),
        (Z::TopLeft, A::Left) => other(Z::TopRight, -1),
        (Z::TopRight, A::Right) => other(Z::TopLeft, 1),
        (Z::BottomLeft, A::Left) => other(Z::BottomRight, -1),
        (Z::BottomRight, A::Right) => other(Z::BottomLeft, 1),
    }
}

/// A zone as fractions of the work area: (left, top, right, bottom).
pub type Frac = (f32, f32, f32, f32);

pub fn zone_frac(z: Zone) -> Option<Frac> {
    Some(match z {
        Zone::Left => (0.0, 0.0, 0.5, 1.0),
        Zone::Right => (0.5, 0.0, 1.0, 1.0),
        Zone::TopLeft => (0.0, 0.0, 0.5, 0.5),
        Zone::TopRight => (0.5, 0.0, 1.0, 0.5),
        Zone::BottomLeft => (0.0, 0.5, 0.5, 1.0),
        Zone::BottomRight => (0.5, 0.5, 1.0, 1.0),
        Zone::Restored | Zone::Maximized | Zone::Minimized => return None,
    })
}

pub fn frac_rect(work: PxRect, f: Frac) -> PxRect {
    let x = |t: f32| work.left + (work.width() as f32 * t).round() as i32;
    let y = |t: f32| work.top + (work.height() as f32 * t).round() as i32;
    PxRect::new(x(f.0), y(f.1), x(f.2), y(f.3))
}

/// Which zone a window is in now, from its visible frame.
pub fn detect(work: PxRect, frame: PxRect, maximized: bool, minimized: bool, tolerance: i32) -> Zone {
    if minimized {
        return Zone::Minimized;
    }
    if maximized {
        return Zone::Maximized;
    }
    let close = |a: PxRect, b: PxRect| {
        (a.left - b.left).abs() <= tolerance
            && (a.top - b.top).abs() <= tolerance
            && (a.right - b.right).abs() <= tolerance
            && (a.bottom - b.bottom).abs() <= tolerance
    };
    [Zone::Left, Zone::Right, Zone::TopLeft, Zone::TopRight, Zone::BottomLeft, Zone::BottomRight]
        .into_iter()
        .find(|&z| zone_frac(z).is_some_and(|f| close(frac_rect(work, f), frame)))
        .unwrap_or(Zone::Restored)
}

/// The snap layouts offered by Win+Z, each a set of zones.
pub const LAYOUTS: &[&[Frac]] = &[
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 1.0, 1.0)],
    &[(0.0, 0.0, 2.0 / 3.0, 1.0), (2.0 / 3.0, 0.0, 1.0, 1.0)],
    &[(0.0, 0.0, 1.0 / 3.0, 1.0), (1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0), (2.0 / 3.0, 0.0, 1.0, 1.0)],
    &[(0.0, 0.0, 0.5, 1.0), (0.5, 0.0, 1.0, 0.5), (0.5, 0.5, 1.0, 1.0)],
    &[(0.0, 0.0, 0.5, 0.5), (0.5, 0.0, 1.0, 0.5), (0.0, 0.5, 0.5, 1.0), (0.5, 0.5, 1.0, 1.0)],
    &[(0.0, 0.0, 0.25, 1.0), (0.25, 0.0, 0.75, 1.0), (0.75, 0.0, 1.0, 1.0)],
];

/// The (layout, zone) pairs in reading order, for keyboard navigation.
pub fn all_zones() -> Vec<(usize, usize)> {
    LAYOUTS.iter().enumerate().flat_map(|(l, zs)| (0..zs.len()).map(move |z| (l, z))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win_arrow_rules() {
        use Arrow::{Down, Left, Right, Up};
        assert_eq!(next(Zone::Restored, Left), here(Zone::Left));
        assert_eq!(next(Zone::Restored, Up), here(Zone::Maximized));
        assert_eq!(next(Zone::Restored, Down), here(Zone::Minimized));
        assert_eq!(next(Zone::Maximized, Down), here(Zone::Restored));
        assert_eq!(next(Zone::Minimized, Up), here(Zone::Restored));
        assert_eq!(next(Zone::Left, Up), here(Zone::TopLeft));
        assert_eq!(next(Zone::Left, Right), here(Zone::Restored));
        assert_eq!(next(Zone::Left, Left), Step { zone: Zone::Right, monitor: -1 });
        assert_eq!(next(Zone::Right, Right), Step { zone: Zone::Left, monitor: 1 });
        assert_eq!(next(Zone::TopLeft, Right), here(Zone::TopRight));
        assert_eq!(next(Zone::TopRight, Down), here(Zone::Right));
        assert_eq!(next(Zone::BottomLeft, Down), here(Zone::Minimized));
        assert_eq!(next(Zone::BottomRight, Up), here(Zone::Right));
        // Every zone and arrow has an answer.
        for z in [
            Zone::Restored,
            Zone::Maximized,
            Zone::Minimized,
            Zone::Left,
            Zone::Right,
            Zone::TopLeft,
            Zone::TopRight,
            Zone::BottomLeft,
            Zone::BottomRight,
        ] {
            for a in [Left, Right, Up, Down] {
                let s = next(z, a);
                assert!(s.monitor.abs() <= 1);
            }
        }
    }

    #[test]
    fn zones_and_detection() {
        let work = PxRect::new(0, 0, 1920, 1032);
        assert_eq!(frac_rect(work, zone_frac(Zone::Left).unwrap()), PxRect::new(0, 0, 960, 1032));
        assert_eq!(frac_rect(work, zone_frac(Zone::BottomRight).unwrap()), PxRect::new(960, 516, 1920, 1032));
        let off = PxRect::new(100, 0, 2020, 1032);
        assert_eq!(frac_rect(off, zone_frac(Zone::Right).unwrap()), PxRect::new(1060, 0, 2020, 1032));
        assert_eq!(detect(work, PxRect::new(2, 1, 959, 1030), false, false, 8), Zone::Left);
        assert_eq!(detect(work, PxRect::new(960, 0, 1920, 516), false, false, 8), Zone::TopRight);
        assert_eq!(detect(work, PxRect::new(300, 200, 900, 700), false, false, 8), Zone::Restored);
        assert_eq!(detect(work, PxRect::new(0, 0, 960, 1032), true, false, 8), Zone::Maximized);
        assert_eq!(detect(work, PxRect::new(0, 0, 960, 1032), false, true, 8), Zone::Minimized);
        assert!(zone_frac(Zone::Restored).is_none());
    }

    #[test]
    fn layouts_cover_the_screen() {
        for zs in LAYOUTS {
            let area: f32 = zs.iter().map(|z| (z.2 - z.0) * (z.3 - z.1)).sum();
            assert!((area - 1.0).abs() < 0.001, "{zs:?}");
        }
        let all = all_zones();
        assert_eq!(all.len(), LAYOUTS.iter().map(|l| l.len()).sum::<usize>());
        assert_eq!(all[0], (0, 0));
    }
}
