//! Where everything goes in the window, in DIPs, independent of Windows:
//! a title bar, the add bar (a link field and Download), a summary line
//! with filters, then the list or the settings.

use wex_core::i18n::{tr, tx};
use wex_core::Rect;

pub const TITLE_H: f32 = 48.0;
pub const PAD: f32 = 20.0;
pub const ADD_H: f32 = 44.0;
pub const ROW_H: f32 = 76.0;
pub const ROW_GAP: f32 = 8.0;
pub const CAPTION_W: f32 = 46.0;
pub const BTN: f32 = 36.0;
pub const SETTING_H: f32 = 64.0;

/// The filters over the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Active,
    Done,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::All, Filter::Active, Filter::Done];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => tr("All"),
            Filter::Active => tr("In progress"),
            Filter::Done => tr("Finished"),
        }
    }

    pub fn keeps(self, st: wex_core::downloads::State) -> bool {
        use wex_core::downloads::State;
        match self {
            Filter::All => true,
            Filter::Active => st != State::Done,
            Filter::Done => st == State::Done,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub title: Rect,
    /// Minimize, maximize, close.
    pub caption: [Rect; 3],
    pub settings: Rect,
    pub pause_all: Rect,
    pub field: Rect,
    pub add: Rect,
    pub summary: Rect,
    pub filters: [Rect; 3],
    pub clear: Rect,
    /// The list's (or the settings') area.
    pub body: Rect,
}

pub fn frame(w: f32, h: f32) -> Frame {
    let mut f = Frame { w, h, ..Default::default() };
    f.title = Rect::new(0.0, 0.0, w, TITLE_H);
    for (i, c) in f.caption.iter_mut().enumerate() {
        *c = Rect::new(w - CAPTION_W * (3 - i) as f32, 0.0, CAPTION_W, 36.0);
    }
    let right = w - PAD;
    f.settings = Rect::new(f.caption[0].x - 8.0 - BTN, 6.0, BTN, BTN);
    f.pause_all = Rect::new(f.settings.x - 8.0 - 128.0, 6.0, 128.0, BTN);
    let y = TITLE_H + 4.0;
    let add_w = 124.0;
    f.add = Rect::new(right - add_w, y, add_w, ADD_H);
    f.field = Rect::new(PAD, y, (f.add.x - 10.0 - PAD).max(80.0), ADD_H);
    let y = y + ADD_H + 14.0;
    let mut x = PAD;
    for (i, flt) in Filter::ALL.iter().enumerate() {
        let cw = 40.0 + 7.4 * flt.label().chars().count() as f32;
        f.filters[i] = Rect::new(x, y, cw, 32.0);
        x += cw + 8.0;
    }
    f.clear = Rect::new(right - 150.0, y, 150.0, 32.0);
    f.summary = Rect::new(x + 8.0, y, (f.clear.x - x - 16.0).max(0.0), 32.0);
    let top = y + 32.0 + 12.0;
    f.body = Rect::new(PAD, top, (w - 2.0 * PAD).max(0.0), (h - top - PAD).max(0.0));
    f
}

/// The rows on screen: (first index, how many) for a scroll offset.
pub fn visible(n: usize, scroll: f32, body_h: f32) -> (usize, usize) {
    let step = ROW_H + ROW_GAP;
    let first = ((scroll / step).floor().max(0.0) as usize).min(n);
    let count = (((body_h + scroll) / step).ceil() as usize + 1).saturating_sub(first).min(n - first);
    (first, count)
}

pub fn max_scroll(n: usize, body_h: f32) -> f32 {
    (n as f32 * (ROW_H + ROW_GAP) - ROW_GAP - body_h).max(0.0)
}

/// Row `i`'s card, in window DIPs.
pub fn row_rect(body: Rect, i: usize, scroll: f32) -> Rect {
    Rect::new(body.x, body.y + i as f32 * (ROW_H + ROW_GAP) - scroll, body.w, ROW_H)
}

/// The pieces of a row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowParts {
    pub icon: Rect,
    pub name: Rect,
    pub status: Rect,
    pub bar: Rect,
    /// Up to three buttons, right to left: the main action (pause, resume,
    /// retry or open), show in folder, remove.
    pub buttons: [Rect; 3],
}

pub fn row_parts(r: Rect) -> RowParts {
    let icon = Rect::new(r.x + 16.0, r.y + (r.h - 40.0) / 2.0, 40.0, 40.0);
    let bx = r.right() - 12.0;
    let by = r.y + (r.h - BTN) / 2.0;
    let buttons =
        [Rect::new(bx - 3.0 * BTN - 8.0, by, BTN, BTN), Rect::new(bx - 2.0 * BTN - 4.0, by, BTN, BTN), Rect::new(bx - BTN, by, BTN, BTN)];
    let tx = icon.right() + 14.0;
    let tw = (buttons[0].x - 16.0 - tx).max(40.0);
    RowParts {
        icon,
        name: Rect::new(tx, r.y + 12.0, tw, 22.0),
        status: Rect::new(tx, r.y + 34.0, tw, 18.0),
        bar: Rect::new(tx, r.y + r.h - 16.0, tw, 4.0),
        buttons,
    }
}

/// The settings page's rows.
pub const SETTINGS: [&str; 8] = [
    tx("Save downloads to"),
    tx("Connections per file"),
    tx("Downloads at once"),
    tx("Speed limit"),
    tx("Download only between"),
    tx("Take over browser downloads"),
    tx("Sites the browser keeps"),
    tx("Tell me when a download finishes"),
];

pub const CONNECTIONS: [u32; 5] = [1, 2, 4, 8, 16];
pub const AT_ONCE: [u32; 5] = [1, 2, 3, 4, 6];

/// A settings row and its control: chips laid out from the right edge, a
/// field, a switch or a button.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SettingRow {
    pub rect: Rect,
    pub text: Rect,
    pub control: Rect,
    pub chips: Vec<Rect>,
}

pub fn chip_w(label: &str) -> f32 {
    (28.0 + 7.2 * label.chars().count() as f32).round()
}

pub fn settings_rows(body: Rect, scroll: f32, chips: &[Vec<&str>]) -> Vec<SettingRow> {
    let mut out = Vec::new();
    let mut y = body.y - scroll;
    for (i, _) in SETTINGS.iter().enumerate() {
        let labels = chips.get(i).cloned().unwrap_or_default();
        let total: f32 = labels.iter().map(|l| chip_w(l)).sum::<f32>() + 6.0 * labels.len().saturating_sub(1) as f32;
        let inner = Rect::new(body.x + 16.0, y, body.w - 32.0, SETTING_H);
        let wide = labels.is_empty() || total <= inner.w * 0.6;
        let text = Rect::new(inner.x, y + 10.0, if wide { inner.w * 0.42 } else { inner.w }, 44.0);
        let (control, chips, h) = if labels.is_empty() {
            let cw = match i {
                0 => (inner.w * 0.5).min(380.0),
                4 | 6 => (inner.w * 0.5).min(300.0),
                _ => 52.0,
            };
            let ch = if matches!(i, 5 | 7) { 30.0 } else { 38.0 };
            (Rect::new(inner.right() - cw, y + (SETTING_H - ch) / 2.0, cw, ch), Vec::new(), SETTING_H)
        } else if wide {
            let mut x = inner.right() - total;
            let cy = y + (SETTING_H - 32.0) / 2.0;
            let start = x;
            let chips: Vec<Rect> = labels
                .iter()
                .map(|l| {
                    let r = Rect::new(x, cy, chip_w(l), 32.0);
                    x += r.w + 6.0;
                    r
                })
                .collect();
            (Rect::new(start, cy, total, 32.0), chips, SETTING_H)
        } else {
            // Under the text, wrapping onto more lines.
            let (mut x, mut cy) = (inner.x, y + SETTING_H - 6.0);
            let chips: Vec<Rect> = labels
                .iter()
                .map(|l| {
                    let w = chip_w(l);
                    if x > inner.x && x + w > inner.right() {
                        x = inner.x;
                        cy += 38.0;
                    }
                    let r = Rect::new(x, cy, w, 32.0);
                    x += w + 6.0;
                    r
                })
                .collect();
            let bottom = chips.last().map_or(cy + 32.0, |c| c.bottom());
            (Rect::new(inner.x, y + SETTING_H - 6.0, inner.w, bottom - (y + SETTING_H - 6.0)), chips, bottom - y + 10.0)
        };
        let rect = Rect::new(body.x, y, body.w, h);
        out.push(SettingRow { rect, text, control, chips });
        y += h + 6.0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_fits() {
        let f = frame(900.0, 620.0);
        assert!(f.field.right() < f.add.x);
        assert!(f.pause_all.right() < f.settings.x && f.settings.right() < f.caption[0].x);
        assert!(f.body.y > f.filters[0].bottom());
        assert!(f.body.bottom() <= 620.0);
        assert!(f.summary.x > f.filters[2].right() && f.summary.right() < f.clear.x);
        let tiny = frame(200.0, 100.0);
        assert!(tiny.body.h >= 0.0 && tiny.field.w >= 80.0);
    }

    #[test]
    fn rows_scroll() {
        assert_eq!(visible(0, 0.0, 400.0), (0, 0));
        let (first, n) = visible(100, 0.0, 400.0);
        assert_eq!(first, 0);
        assert!((5..=7).contains(&n));
        let (first, _) = visible(100, 3.0 * (ROW_H + ROW_GAP) + 1.0, 400.0);
        assert_eq!(first, 3);
        assert_eq!(visible(4, 0.0, 4000.0), (0, 4));
        assert_eq!(max_scroll(2, 400.0), 0.0);
        assert!(max_scroll(20, 400.0) > 0.0);
        let r = row_rect(Rect::new(20.0, 100.0, 800.0, 400.0), 2, 10.0);
        assert_eq!(r.y, 100.0 + 2.0 * (ROW_H + ROW_GAP) - 10.0);
    }

    #[test]
    fn row_parts_stay_inside() {
        let r = Rect::new(20.0, 100.0, 800.0, ROW_H);
        let p = row_parts(r);
        assert!(p.name.right() < p.buttons[0].x);
        assert!(p.buttons[2].right() <= r.right());
        assert!(p.bar.bottom() <= r.bottom());
        for w in p.buttons.windows(2) {
            assert!(w[0].right() <= w[1].x);
        }
    }

    #[test]
    fn settings_rows_wrap_chips_when_narrow() {
        let chips: Vec<Vec<&str>> =
            vec![vec![], vec!["1", "2", "4", "8", "16"], vec![], wex_core::downloads::LIMITS.iter().map(|l| l.1).collect()];
        let wide = settings_rows(Rect::new(0.0, 0.0, 1200.0, 600.0), 0.0, &chips);
        assert_eq!(wide.len(), SETTINGS.len());
        assert_eq!(wide[3].rect.h, SETTING_H);
        let narrow = settings_rows(Rect::new(0.0, 0.0, 500.0, 600.0), 0.0, &chips);
        assert!(narrow[3].rect.h > SETTING_H, "limits wrap under the text");
        for r in &narrow {
            for c in &r.chips {
                assert!(c.right() <= 500.0, "{c:?}");
            }
        }
        for w in narrow.windows(2) {
            assert!(w[0].rect.bottom() <= w[1].rect.y);
        }
    }
}
