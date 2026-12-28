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

/// The snap bar comes up once a dragged window's pointer is this close
/// to the top of its screen (DIPs)…
pub const BAR_SHOW: f32 = 24.0;
/// …and goes when it is this far below the bar.
pub const BAR_HIDE: f32 = 96.0;

/// Whether the snap bar shows while dragging: `from_top` is the pointer's
/// distance below the top of the work area, `bar_bottom` the bar's height
/// from there (DIPs).
pub fn bar_shown(shown: bool, from_top: f32, bar_bottom: f32) -> bool {
    if shown {
        from_top < bar_bottom + BAR_HIDE
    } else {
        from_top < BAR_SHOW
    }
}

/// The (layout, zone) pairs in reading order, for keyboard navigation.
pub fn all_zones() -> Vec<(usize, usize)> {
    LAYOUTS.iter().enumerate().flat_map(|(l, zs)| (0..zs.len()).map(move |z| (l, z))).collect()
}

/// Whether two zones cover any of the same area.
pub fn overlaps(a: Frac, b: Frac) -> bool {
    const E: f32 = 0.001;
    a.0 < b.2 - E && b.0 < a.2 - E && a.1 < b.3 - E && b.1 < a.3 - E
}

/// The snap layout a zone belongs to, for snap assist: the one of
/// [`LAYOUTS`] that has it (the first; halves before thirds), else None.
pub fn layout_of(f: Frac) -> Option<usize> {
    LAYOUTS.iter().position(|zs| zs.iter().any(|&z| same(z, f)))
}

fn same(a: Frac, b: Frac) -> bool {
    const E: f32 = 0.001;
    (a.0 - b.0).abs() < E && (a.1 - b.1).abs() < E && (a.2 - b.2).abs() < E && (a.3 - b.3).abs() < E
}

/// A window in a zone, by an id the caller chooses (a window handle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub id: isize,
    /// The work area it is on.
    pub work: PxRect,
    pub frac: Frac,
}

/// Windows snapped together: they fill zones of one layout on one monitor
/// without overlapping, and come back together (Alt-Tab, the taskbar).
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// The members in the order they were snapped.
    pub members: Vec<Placed>,
}

impl Group {
    pub fn has(&self, id: isize) -> bool {
        self.members.iter().any(|m| m.id == id)
    }
}

/// Every snapped window and the groups they form.
#[derive(Debug, Clone, Default)]
pub struct Snapped {
    /// Snapped windows, the latest last.
    pub placed: Vec<Placed>,
    pub groups: Vec<Group>,
}

impl Snapped {
    /// Window `id` went into zone `frac` of `work`. Windows it covers there
    /// are no longer snapped; it joins the windows snapped beside it (zones
    /// not overlapping its own, latest first) as a group, when there are any.
    pub fn snapped(&mut self, id: isize, work: PxRect, frac: Frac) {
        self.forget(id);
        // Windows it now covers are no longer beside anything.
        let covered: Vec<isize> = self.placed.iter().filter(|p| p.work == work && overlaps(p.frac, frac)).map(|p| p.id).collect();
        for c in covered {
            self.forget(c);
        }
        let mut members = vec![Placed { id, work, frac }];
        for p in self.placed.iter().rev() {
            if p.work == work && members.iter().all(|m| !overlaps(m.frac, p.frac)) {
                members.push(*p);
            }
        }
        self.placed.push(Placed { id, work, frac });
        if members.len() < 2 {
            return;
        }
        // Members leave the groups they were in.
        for m in &members {
            for g in &mut self.groups {
                g.members.retain(|x| x.id != m.id);
            }
        }
        self.groups.retain(|g| g.members.len() >= 2);
        // Snapping order: the earlier windows first.
        members.reverse();
        self.groups.push(Group { members });
    }

    /// Window `id` left its zone (moved, restored, closed).
    pub fn forget(&mut self, id: isize) {
        self.placed.retain(|p| p.id != id);
        for g in &mut self.groups {
            g.members.retain(|m| m.id != id);
        }
        self.groups.retain(|g| g.members.len() >= 2);
    }

    /// Keep only the windows `still` says are where they were snapped.
    pub fn validate(&mut self, still: impl Fn(&Placed) -> bool) {
        let gone: Vec<isize> = self.placed.iter().filter(|p| !still(p)).map(|p| p.id).collect();
        for id in gone {
            self.forget(id);
        }
    }

    pub fn group_of(&self, id: isize) -> Option<&Group> {
        self.groups.iter().find(|g| g.has(id))
    }

    /// The zones snap assist offers after `frac` was filled on `work`: the
    /// other zones of its layout that no snapped window covers yet.
    pub fn assist_zones(&self, work: PxRect, frac: Frac) -> Vec<Frac> {
        let Some(l) = layout_of(frac) else { return Vec::new() };
        LAYOUTS[l]
            .iter()
            .copied()
            .filter(|&z| !overlaps(z, frac))
            .filter(|&z| !self.placed.iter().any(|p| p.work == work && overlaps(p.frac, z)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_snap_bar_comes_at_the_top_and_stays_while_used() {
        assert!(!bar_shown(false, 200.0, 180.0), "not until the pointer nears the top");
        assert!(bar_shown(false, 10.0, 180.0));
        assert!(bar_shown(true, 150.0, 180.0), "down into the bar to pick a zone");
        assert!(bar_shown(true, 250.0, 180.0));
        assert!(!bar_shown(true, 300.0, 180.0), "well below it: gone");
    }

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

    #[test]
    fn snap_groups_form_and_break() {
        let work = PxRect::new(0, 0, 1000, 800);
        let other = PxRect::new(1000, 0, 2000, 800);
        let left = zone_frac(Zone::Left).unwrap();
        let right = zone_frac(Zone::Right).unwrap();
        let tr = zone_frac(Zone::TopRight).unwrap();
        let br = zone_frac(Zone::BottomRight).unwrap();
        let mut s = Snapped::default();
        s.snapped(1, work, left);
        assert!(s.groups.is_empty());
        assert_eq!(s.assist_zones(work, left), vec![right], "the right half is offered");
        s.snapped(9, other, right);
        assert!(s.groups.is_empty(), "another monitor is not beside it");
        s.snapped(2, work, tr);
        assert_eq!(s.groups.len(), 1);
        assert_eq!(s.groups[0].members.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(s.assist_zones(work, tr), vec![br], "quarters: only the empty bottom right");
        s.snapped(3, work, br);
        assert_eq!(s.groups.len(), 1);
        assert_eq!(s.group_of(3).unwrap().members.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(s.assist_zones(work, br).is_empty());
        // A window snapped over another's zone takes it out of the group.
        s.snapped(4, work, right);
        let g = s.group_of(4).unwrap();
        assert_eq!(g.members.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1, 4]);
        assert!(s.group_of(2).is_none() && s.group_of(3).is_none());
        // Moved away: the pair is no group any more.
        s.validate(|p| p.id != 1);
        assert!(s.groups.is_empty());
        assert!(overlaps(left, (0.25, 0.0, 0.75, 1.0)) && !overlaps(left, right));
        assert_eq!(layout_of((0.0, 0.0, 1.0 / 3.0, 1.0)), Some(2));
        assert_eq!(layout_of((0.1, 0.0, 0.2, 1.0)), None);
    }
}
