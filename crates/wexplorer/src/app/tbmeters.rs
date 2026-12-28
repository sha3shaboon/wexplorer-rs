//! The taskbar's live meters: a capsule beside the tray with a tiny moving
//! graph and the reading of each meter. It shares the system monitor
//! widget's sampler, which runs only while something on screen shows a
//! meter; a click opens the widget (or Task Manager's Performance page).

use wex_core::design::Tokens;
use wex_core::meters::Meters;
use wex_core::tbtools::{self, MeterKind};
use wex_core::{Color, Rect};
use wex_win::gfx::{Align, Painter, Weight};

use super::launch::Origin;
use super::mat;
use super::shell::Shell;
use wex_core::board::Kind;

/// A meter's graph colour (the system monitor widget's, so they match).
pub(super) fn tint(kind: MeterKind, t: &Tokens) -> Color {
    match kind {
        MeterKind::Cpu => t.tints[1].fill,
        MeterKind::Memory => t.tints[4].fill,
        MeterKind::Gpu => t.tints[3].fill,
        MeterKind::Disk => t.tints[5].fill,
        MeterKind::Network => t.tints[0].fill,
    }
}

/// Draw the capsule in `r`, the meters' place in the layout. `back` puts
/// it on a veil of its own (the islands style has drawn an island).
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    p: &mut Painter,
    r: Rect,
    kinds: &[MeterKind],
    m: &Meters,
    t: &Tokens,
    family: &str,
    vertical: bool,
    back: bool,
    hover: f32,
) {
    if kinds.is_empty() || r.is_empty() {
        return;
    }
    let shape = if vertical { r.inset(3.0, 0.0) } else { r.inset(0.0, (r.h * 0.12).round()) };
    let radius = (shape.w.min(shape.h) * 0.32).round().min(12.0);
    if back {
        p.fill_round(shape, radius, t.group);
        p.stroke_round(shape.inset(0.5, 0.5), radius - 0.5, t.stroke, 1.0);
    }
    if hover > 0.0 {
        p.fill_round(shape, radius, t.m.on_surface.with_alpha(0.08 * hover));
    }
    let ink = t.m.on_surface;
    let ink2 = t.m.on_surface_variant;
    let cells = tbtools::cells(shape, kinds.len(), vertical);
    for (k, cell) in kinds.iter().zip(cells) {
        let (text, graph) = tbtools::cell_parts(cell);
        let hot = tbtools::load(*k, m) > 0.85;
        let colour = if hot { t.warm } else { tint(*k, t) };
        let value = tbtools::short_value(*k, m);
        if vertical {
            // No room for the name: the value, its graph in the meter's colour.
            p.text(&value, text, &mat::text(family, wex_core::design::ty::CAPTION, Weight::SemiBold).align(Align::Center), ink);
        } else {
            p.text(k.label(), text, &mat::text(family, 9.5, Weight::SemiBold), ink2);
            p.text(&value, text, &mat::text(family, wex_core::design::ty::CAPTION, Weight::SemiBold).align(Align::Trailing), ink);
        }
        let (series, full) = tbtools::series(*k, m);
        super::board::spark(p, graph, series, full, colour, 1.0);
    }
}

impl Shell {
    /// The meters the main taskbar shows (none on the other monitors').
    pub(super) fn taskbar_meter_kinds(&self) -> Vec<MeterKind> {
        if self.taskbar.monitor.is_some() {
            return Vec::new();
        }
        tbtools::chosen(&self.cfg.taskbar.meters)
    }

    /// Whether the taskbar wants the meters sampled.
    pub(super) fn taskbar_wants_meters(&self) -> bool {
        !tbtools::chosen(&self.cfg.taskbar.meters).is_empty()
    }

    /// A reading arrived: the capsule moves along.
    pub(super) fn taskbar_meters_arrived(&mut self) {
        if self.taskbar_wants_meters() && self.taskbar.monitor.is_none() {
            self.taskbar.invalidate();
        }
    }

    /// The capsule was clicked: the system monitor widget in the widgets
    /// panel, or Task Manager's Performance page without one.
    pub(super) fn open_meters(&mut self) {
        if self.cfg.widgets.panel && self.wpanel.host.has(Kind::System) {
            if self.wpanel.win.is_some() {
                self.close_widget_panel();
            } else {
                self.open_widget_panel();
            }
            return;
        }
        let ours = std::env::current_exe().ok().map(|p| p.with_file_name("wex-taskmgr.exe")).filter(|p| p.exists());
        match ours {
            Some(p) => self.launch_simple(&p.to_string_lossy(), "--page performance", Origin::Menu),
            None => self.launch_simple("taskmgr.exe", "/7 /startup", Origin::Menu),
        }
    }

    /// What the capsule says to a screen reader and in its tooltip.
    pub(super) fn meters_text(&self) -> String {
        tbtools::describe(&self.taskbar_meter_kinds(), &self.wdata.meters)
    }
}
