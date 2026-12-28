//! Files' tools (M21) in one dialog: batch rename with a live preview of
//! every new name, picture resize, what's using a file, and finding
//! duplicates to review before deleting.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::filetools::{self, Case, Dup, Fit, Format, Outcome, Part, RenameIn, RenameSpec, ResizeSpec, Size};
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt, tx};
use wex_core::{symbols, Point, Rect};
use wex_win::calm::{self, Kind, State};
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::filework::{self, Holder, Msg, News};
use super::log;
use super::mat;
use super::osd::OsdKind;
use super::shell::{self, Shell, CLASS_FILETOOL, TIMER_CARET};

const W: f32 = 660.0;
const H: f32 = 600.0;
const PAD: f32 = 24.0;
const FIELD_H: f32 = 36.0;
const CHIP_H: f32 = 30.0;
const ROW: f32 = 30.0;
const BTN_H: f32 = 36.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Rename,
    Resize,
    Holders,
    Duplicates,
}

impl Tool {
    fn title(self) -> &'static str {
        match self {
            Tool::Rename => tr("Rename"),
            Tool::Resize => tr("Resize pictures"),
            Tool::Holders => tr("What's using this"),
            Tool::Duplicates => tr("Find duplicates"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Field(usize),
    Chip(usize),
    Check(usize),
    Button(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Cancel,
    Go,
    Refresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Normal,
    Dim,
    Bad,
    Head,
}

struct Row {
    left: String,
    right: String,
    tone: Tone,
    /// A checkbox (duplicates: marked for deleting).
    check: Option<bool>,
}

pub struct FileTool {
    pub hwnd: HWND,
    id: u64,
    surface: Surface,
    /// The folder window it was opened from.
    owner: HWND,
    pub tool: Tool,
    dir: String,
    paths: Vec<String>,
    // Rename.
    pub fields: [TextBox; 2],
    focus: usize,
    pub spec: RenameSpec,
    ins: Vec<RenameIn>,
    others: HashSet<String>,
    pub outcomes: Result<Vec<Outcome>, String>,
    // Resize.
    pub rspec: ResizeSpec,
    pub sizes: HashMap<String, (u32, u32)>,
    pub progress: Option<(usize, usize)>,
    failed: Vec<String>,
    // What's using it.
    pub holders: Option<Result<Vec<Holder>, String>>,
    busy: bool,
    // Duplicates.
    pub scanned: usize,
    pub groups: Option<Vec<Vec<Dup>>>,
    pub marked: HashSet<String>,
    scroll: f32,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    caret_on: bool,
}

/// A chip: its label, whether it's on, and where.
struct Chip {
    label: String,
    on: bool,
    rect: Rect,
}

fn chip_w(gfx: &wex_win::gfx::Gfx, label: &str, font: &TextStyle) -> f32 {
    (gfx.measure(label, font).0 + 28.0).ceil()
}

/// Chips laid out in rows, each row starting at `y`.
fn flow(gfx: &wex_win::gfx::Gfx, font: &TextStyle, rows: Vec<(f32, Vec<(String, bool)>)>) -> Vec<Chip> {
    let mut out = Vec::new();
    for (y, chips) in rows {
        let mut x = PAD;
        for (label, on) in chips {
            let w = chip_w(gfx, &label, font);
            if label.is_empty() {
                x += 14.0;
                continue;
            }
            out.push(Chip { label, on, rect: Rect::new(x, y, w, CHIP_H) });
            x += w + 8.0;
        }
    }
    out
}

const SIZES: [Size; 4] = Size::PRESETS;
const FITS: [(Fit, &str); 3] = [(Fit::Fit, tx("Fit inside")), (Fit::Fill, tx("Fill and crop")), (Fit::Stretch, tx("Stretch"))];
const FORMATS: [(Format, &str); 3] = [(Format::Keep, tx("Same format")), (Format::Jpeg, "JPEG"), (Format::Png, "PNG")];
const PARTS: [(Part, &str); 3] = [(Part::Stem, tx("Name")), (Part::Ext, tx("Extension")), (Part::Whole, tx("Whole name"))];

fn size_text(bytes: u64) -> String {
    wex_core::files::entry::size_short(bytes)
}

impl FileTool {
    fn chips(&self, gfx: &wex_win::gfx::Gfx, font: &TextStyle) -> Vec<Chip> {
        let s = &self.spec;
        let r = &self.rspec;
        match self.tool {
            Tool::Rename => {
                let mut one = vec![
                    (tr("Regex").to_string(), s.regex),
                    (tr("Match case").into(), s.match_case),
                    (tr("First match only").into(), s.first_only),
                    (String::new(), false),
                ];
                one.extend(PARTS.iter().map(|(p, l)| (tr(l).to_string(), s.part == *p)));
                let two = Case::ALL.iter().map(|c| (c.label().to_string(), s.case == *c)).collect();
                flow(gfx, font, vec![(96.0 + FIELD_H + 12.0, one), (96.0 + FIELD_H + 12.0 + CHIP_H + 8.0, two)])
            }
            Tool::Resize => {
                let one = SIZES.iter().map(|z| (z.label(), r.size == *z)).collect();
                let mut two: Vec<(String, bool)> = FITS.iter().map(|(f, l)| (tr(l).to_string(), r.fit == *f)).collect();
                two.push((String::new(), false));
                two.extend(FORMATS.iter().map(|(f, l)| (tr(l).to_string(), r.format == *f)));
                let three =
                    vec![(tr("Only make them smaller").to_string(), r.shrink_only), (tr("Replace the originals").into(), r.in_place)];
                flow(gfx, font, vec![(96.0, one), (96.0 + CHIP_H + 8.0, two), (96.0 + 2.0 * (CHIP_H + 8.0), three)])
            }
            _ => Vec::new(),
        }
    }

    fn list_top(&self) -> f32 {
        match self.tool {
            Tool::Rename => 96.0 + FIELD_H + 12.0 + 2.0 * (CHIP_H + 8.0) + 34.0,
            Tool::Resize => 96.0 + 3.0 * (CHIP_H + 8.0) + 12.0,
            Tool::Holders | Tool::Duplicates => 96.0,
        }
    }

    fn list_rect(&self) -> Rect {
        let top = self.list_top();
        Rect::new(PAD, top, W - 2.0 * PAD, H - PAD - BTN_H - 16.0 - top)
    }

    fn field_rect(i: usize) -> Rect {
        let w = (W - 2.0 * PAD - 12.0) / 2.0;
        Rect::new(PAD + i as f32 * (w + 12.0), 96.0, w, FIELD_H)
    }

    fn subtitle(&self) -> String {
        let n = self.paths.len();
        let items = |n: usize| if n == 1 { tr("1 item").to_string() } else { tr_fmt("{n} items", &[("n", &n)]) };
        match self.tool {
            Tool::Rename => match &self.outcomes {
                Ok(o) => {
                    let changes = o.iter().filter(|x| matches!(x, Outcome::Rename(_))).count();
                    let problems = o.iter().filter(|x| x.is_problem()).count();
                    if problems > 0 {
                        tr_fmt(
                            "{items} \u{b7} {changes} renamed \u{b7} {problems} can't be",
                            &[("items", &items(n)), ("changes", &changes), ("problems", &problems)],
                        )
                    } else {
                        tr_fmt("{items} \u{b7} {changes} renamed", &[("items", &items(n)), ("changes", &changes)])
                    }
                }
                Err(e) => tr_fmt("The pattern doesn't read: {error}", &[("error", &e)]),
            },
            Tool::Resize => match self.progress {
                Some((d, of)) if d < of => tr_fmt("Resizing {d} of {of}\u{2026}", &[("d", &d), ("of", &of)]),
                Some((_, of)) if !self.failed.is_empty() => {
                    tr_fmt("{n} of {of} couldn't be resized", &[("n", &self.failed.len()), ("of", &of)])
                }
                _ => tr_fmt("{items} \u{b7} copies are made beside them unless you replace the originals", &[("items", &items(n))]),
            },
            Tool::Holders => match &self.holders {
                None => tr("Looking\u{2026}").into(),
                Some(Ok(h)) if h.is_empty() => tr("Nothing has it open").into(),
                Some(Ok(h)) if h.len() == 1 => tr("1 program has it open").into(),
                Some(Ok(h)) => tr_fmt("{n} programs have it open", &[("n", &h.len())]),
                Some(Err(e)) => e.clone(),
            },
            Tool::Duplicates => match &self.groups {
                None => tr_fmt("Looking through {n} files\u{2026}", &[("n", &self.scanned)]),
                Some(g) if g.is_empty() => tr_fmt("No duplicates among {n} files", &[("n", &self.scanned)]),
                Some(g) => {
                    let wasted = filetools::wasted(g);
                    tr_fmt("{n} sets of duplicates \u{b7} {size} could be freed", &[("n", &g.len()), ("size", &size_text(wasted))])
                }
            },
        }
    }

    fn rows(&self) -> Vec<Row> {
        let row = |left: String, right: String, tone: Tone| Row { left, right, tone, check: None };
        match self.tool {
            Tool::Rename => {
                let Ok(outs) = &self.outcomes else { return Vec::new() };
                self.ins
                    .iter()
                    .zip(outs)
                    .map(|(i, o)| match o {
                        Outcome::Rename(n) => row(i.name.clone(), format!("\u{2192} {n}"), Tone::Normal),
                        Outcome::Same => row(i.name.clone(), tr("unchanged").into(), Tone::Dim),
                        Outcome::Invalid(n, why) => row(i.name.clone(), format!("{n} \u{b7} {why}"), Tone::Bad),
                        Outcome::Clash(n) => row(i.name.clone(), tr_fmt("{name} \u{b7} name taken", &[("name", &n)]), Tone::Bad),
                    })
                    .collect()
            }
            Tool::Resize => {
                if !self.failed.is_empty() && self.progress.is_some_and(|(d, of)| d >= of) {
                    return self.failed.iter().map(|f| row(f.clone(), String::new(), Tone::Bad)).collect();
                }
                self.paths
                    .iter()
                    .map(|p| {
                        let name = wex_core::props::name_of(p);
                        match self.sizes.get(p) {
                            None => row(name, "reading\u{2026}".into(), Tone::Dim),
                            Some(&(0, _)) => row(name, "can't read this picture".into(), Tone::Bad),
                            Some(&(w, h)) => match filetools::target(w, h, &self.rspec) {
                                Some((_, (_, _, cw, ch))) => row(name, format!("{w} \u{d7} {h} \u{2192} {cw} \u{d7} {ch}"), Tone::Normal),
                                None => row(name, tr_fmt("{w} \u{d7} {h} \u{b7} stays as it is", &[("w", &w), ("h", &h)]), Tone::Dim),
                            },
                        }
                    })
                    .collect()
            }
            Tool::Holders => match &self.holders {
                Some(Ok(h)) => h
                    .iter()
                    .map(|x| {
                        row(x.name.clone(), tr_fmt("{kind} \u{b7} process {pid}", &[("kind", &tr(x.kind)), ("pid", &x.pid)]), Tone::Normal)
                    })
                    .collect(),
                _ => Vec::new(),
            },
            Tool::Duplicates => {
                let mut out = Vec::new();
                for g in self.groups.iter().flatten() {
                    let size = g.first().map(|d| d.size).unwrap_or(0);
                    out.push(row(
                        tr_fmt("{n} alike", &[("n", &g.len())]),
                        tr_fmt("{size} each", &[("size", &size_text(size))]),
                        Tone::Head,
                    ));
                    for d in g {
                        let marked = self.marked.contains(&d.path);
                        out.push(Row {
                            left: d.path.clone(),
                            right: if marked { "delete".into() } else { "keep".into() },
                            tone: if marked { Tone::Normal } else { Tone::Dim },
                            check: Some(marked),
                        });
                    }
                }
                out
            }
        }
    }

    /// Duplicates' rows that are files, in order (row index → path).
    fn dup_at(&self, row: usize) -> Option<String> {
        let mut i = 0;
        for g in self.groups.iter().flatten() {
            if i == row {
                return None;
            }
            i += 1;
            for d in g {
                if i == row {
                    return Some(d.path.clone());
                }
                i += 1;
            }
        }
        None
    }

    fn renames(&self) -> Vec<(String, String)> {
        match &self.outcomes {
            Ok(o) => self
                .ins
                .iter()
                .zip(o)
                .filter_map(|(i, o)| match o {
                    Outcome::Rename(n) => Some((i.name.clone(), n.clone())),
                    _ => None,
                })
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The buttons, left to right: label, kind, usable, what it does.
    fn buttons(&self) -> Vec<(String, Kind, bool, Act)> {
        let cancel = (tr("Cancel").to_string(), Kind::Quiet, true, Act::Cancel);
        match self.tool {
            Tool::Rename => {
                let ok = self.outcomes.as_ref().is_ok_and(|o| !o.iter().any(Outcome::is_problem));
                let n = self.renames().len();
                vec![
                    cancel,
                    (if n > 0 { tr_fmt("Rename {n}", &[("n", &n)]) } else { tr("Rename").into() }, Kind::Primary, ok && n > 0, Act::Go),
                ]
            }
            Tool::Resize => {
                let running = self.progress.is_some_and(|(d, of)| d < of);
                if self.progress.is_some() && !running {
                    return vec![(tr("Close").into(), Kind::Primary, true, Act::Cancel)];
                }
                let n = self
                    .paths
                    .iter()
                    .filter(|p| self.sizes.get(*p).is_some_and(|&(w, h)| w > 0 && filetools::target(w, h, &self.rspec).is_some()))
                    .count();
                let label = if n > 0 { tr_fmt("Resize {n}", &[("n", &n)]) } else { tr("Resize").into() };
                vec![cancel, (label, Kind::Primary, n > 0 && !running, Act::Go)]
            }
            Tool::Holders => {
                let any = self
                    .holders
                    .as_ref()
                    .is_some_and(|h| h.as_ref().is_ok_and(|h| h.iter().any(|x| x.kind != "Critical" && x.kind != "This shell")));
                vec![
                    (tr("Look again").into(), Kind::Secondary, !self.busy, Act::Refresh),
                    (tr("Close").into(), Kind::Quiet, true, Act::Cancel),
                    (tr("Ask them to close").into(), Kind::Primary, any && !self.busy, Act::Go),
                ]
            }
            Tool::Duplicates => {
                let n = self.marked.len();
                let label = if n > 0 { tr_fmt("Delete {n}", &[("n", &n)]) } else { tr("Delete").into() };
                vec![cancel, (label, Kind::Danger, n > 0, Act::Go)]
            }
        }
    }

    fn button_rects(&self, gfx: &wex_win::gfx::Gfx, font: &TextStyle) -> Vec<Rect> {
        let b = self.buttons();
        let mut x = W - PAD;
        let mut out = vec![Rect::default(); b.len()];
        for (i, (label, ..)) in b.iter().enumerate().rev() {
            let w = (gfx.measure(label, font).0 + 40.0).max(96.0).ceil();
            x -= w;
            out[i] = Rect::new(x, H - PAD - BTN_H, w, BTN_H);
            x -= 8.0;
        }
        out
    }

    fn refresh_preview(&mut self) {
        self.spec.find = self.fields[0].edit.text().to_owned();
        self.spec.replace = self.fields[1].edit.text().to_owned();
        self.outcomes = filetools::preview(&self.ins, &self.spec, &self.others);
    }
}

fn unix_of(ft: u64) -> u64 {
    (ft / 10_000_000).saturating_sub(11_644_473_600)
}

impl Shell {
    /// Open a tool for `paths` (in the folder `dir`) from folder window `owner`.
    pub fn open_file_tool(&mut self, owner: HWND, tool: Tool, dir: String, paths: Vec<String>) {
        self.close_file_tool();
        let Some(mon) = window::monitor_of_window(owner).or_else(window::primary_monitor) else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let x = mon.work.left + (mon.work.width() - w) / 2;
        let y = mon.work.top + (mon.work.height() - h) / 2;
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_FILETOOL,
            title: tool.title(),
            style: WS_POPUP,
            ex_style: WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(x, y, x + w, y + h),
            owner: Some(owner),
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("file tool: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("filetool");
                s
            }
            Err(e) => {
                log::error(&format!("file tool surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        let id = self.next_sheet;
        self.next_sheet += 1;
        let theme = &self.cfg.theme;
        let style = TextStyle::new(&theme.font_family, theme.font_size);
        let mut fields = [TextBox::new(style.clone()), TextBox::new(style)];
        fields[0].placeholder = tr("Find (empty: the whole name)").into();
        fields[1].placeholder = tr("Replace with \u{b7} {name} {n} {n:3} {date} {ext}").into();
        fields[0].a11y = Some((hwnd, wex_core::a11y::id(2, 0)));
        fields[1].a11y = Some((hwnd, wex_core::a11y::id(2, 1)));
        let to = self.controller.0 as isize;
        // What each tool needs before it can show anything.
        let mut ins = Vec::new();
        let mut others = HashSet::new();
        match tool {
            Tool::Rename => {
                let chosen: HashSet<String> = paths.iter().map(|p| wex_core::props::name_of(p).to_lowercase()).collect();
                for p in &paths {
                    let m = std::fs::metadata(p).ok();
                    use std::os::windows::fs::MetadataExt;
                    ins.push(RenameIn {
                        name: wex_core::props::name_of(p),
                        modified: m.as_ref().map(|m| unix_of(m.last_write_time())).unwrap_or(0),
                        dir: m.as_ref().is_some_and(|m| m.is_dir()),
                    });
                }
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    others = rd.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).filter(|n| !chosen.contains(n)).collect();
                }
            }
            Tool::Resize => filework::spawn_sizes(to, id, paths.clone()),
            Tool::Holders => filework::spawn_holders(to, id, paths.clone(), false),
            Tool::Duplicates => filework::spawn_duplicates(to, id, paths.clone()),
        }
        let spec = RenameSpec { start: 1, step: 1, ..Default::default() };
        log::info(&format!("file tool: {:?} for {} item(s) in {dir}", tool, paths.len()));
        let mut ft = FileTool {
            hwnd,
            id,
            surface,
            owner,
            tool,
            dir,
            paths,
            fields,
            focus: 0,
            spec,
            ins,
            others,
            outcomes: Ok(Vec::new()),
            rspec: ResizeSpec::default(),
            sizes: HashMap::new(),
            progress: None,
            failed: Vec::new(),
            holders: None,
            busy: tool == Tool::Holders,
            scanned: 0,
            groups: None,
            marked: HashSet::new(),
            scroll: 0.0,
            hover: None,
            pressed: None,
            caret_on: true,
        };
        if tool == Tool::Rename {
            ft.refresh_preview();
        }
        self.file_tool = Some(ft);
        self.paint_file_tool();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            if tool == Tool::Rename {
                SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
            }
        }
    }

    pub fn close_file_tool(&mut self) {
        if let Some(t) = self.file_tool.take() {
            unsafe {
                let _ = DestroyWindow(t.hwnd);
            }
        }
    }

    pub fn file_tool_news(&mut self, m: Msg) {
        let Some(t) = self.file_tool.as_mut().filter(|t| t.id == m.id) else { return };
        match m.news {
            News::Sizes(s) => {
                t.sizes = s.into_iter().map(|(p, w, h)| (p, (w, h))).collect();
            }
            News::Resized { done, of, failed } => {
                t.progress = Some((done, of));
                t.failed = failed;
                if done >= of {
                    let ok = of - t.failed.len();
                    let owner = t.owner;
                    log::info(&format!("file tool: resized {ok} of {of}"));
                    self.fm_refresh(owner);
                    if self.file_tool.as_ref().is_some_and(|t| t.failed.is_empty()) {
                        self.close_file_tool();
                        self.show_osd(OsdKind::Note(
                            symbols::PHOTO_SIZE_SELECT_LARGE,
                            if ok == 1 { tr("Resized 1 picture").into() } else { tr_fmt("Resized {n} pictures", &[("n", &ok)]) },
                        ));
                        return;
                    }
                }
            }
            News::Holders(h) => {
                t.holders = Some(h);
                t.busy = false;
            }
            News::Scanning(n) => t.scanned = n,
            News::Duplicates(g) => {
                // Everything but each set's keeper is marked.
                t.marked = g
                    .iter()
                    .flat_map(|set| {
                        let keep = filetools::keeper(set);
                        set.iter().enumerate().filter(move |(i, _)| *i != keep).map(|(_, d)| d.path.clone())
                    })
                    .collect();
                t.groups = Some(g);
            }
        }
        if let Some(t) = &self.file_tool {
            shell::invalidate(t.hwnd);
        }
    }

    fn file_tool_go(&mut self) {
        let Some(t) = self.file_tool.as_mut() else { return };
        let to = self.controller.0 as isize;
        match t.tool {
            Tool::Rename => {
                let pairs = t.renames();
                let (dir, owner) = (t.dir.clone(), t.owner);
                let (done, err) = filework::rename_all(&dir, &pairs);
                log::info(&format!("file tool: renamed {} of {} in {dir}", done.len(), pairs.len()));
                self.close_file_tool();
                if !done.is_empty() {
                    self.rename_undo = Some((dir, done.clone()));
                }
                self.fm_refresh(owner);
                let text = match err {
                    Some(e) => tr_fmt("Renamed {n} \u{b7} stopped at {error}", &[("n", &done.len()), ("error", &e)]),
                    None => tr_fmt("Renamed {n} \u{b7} Ctrl+Z in Files undoes it", &[("n", &done.len())]),
                };
                self.show_osd(OsdKind::Note(symbols::FIND_REPLACE, text));
            }
            Tool::Resize => {
                let paths: Vec<String> = t
                    .paths
                    .iter()
                    .filter(|p| t.sizes.get(*p).is_some_and(|&(w, h)| w > 0 && filetools::target(w, h, &t.rspec).is_some()))
                    .cloned()
                    .collect();
                t.progress = Some((0, paths.len()));
                filework::spawn_resize(to, t.id, paths, t.rspec);
                shell::invalidate(t.hwnd);
            }
            Tool::Holders => {
                t.busy = true;
                t.holders = None;
                filework::spawn_holders(to, t.id, t.paths.clone(), true);
                shell::invalidate(t.hwnd);
            }
            Tool::Duplicates => {
                let keys: Vec<String> = t.marked.iter().cloned().collect();
                let owner = t.owner;
                log::info(&format!("file tool: deleting {} duplicates", keys.len()));
                self.close_file_tool();
                self.fm_delete_keys(owner, keys);
            }
        }
    }

    fn file_tool_refresh(&mut self) {
        let Some(t) = self.file_tool.as_mut() else { return };
        if t.tool == Tool::Holders {
            t.busy = true;
            t.holders = None;
            filework::spawn_holders(self.controller.0 as isize, t.id, t.paths.clone(), false);
            shell::invalidate(t.hwnd);
        }
    }

    fn file_tool_act(&mut self, i: usize) {
        let Some(t) = self.file_tool.as_ref() else { return };
        let Some((_, _, on, act)) = t.buttons().get(i).cloned() else { return };
        if !on {
            return;
        }
        match act {
            Act::Cancel => self.close_file_tool(),
            Act::Go => self.file_tool_go(),
            Act::Refresh => self.file_tool_refresh(),
        }
    }

    /// A chip clicked (by its index in the tool's chips).
    pub fn file_tool_chip(&mut self, i: usize) {
        let Some(t) = self.file_tool.as_mut() else { return };
        match t.tool {
            Tool::Rename => {
                let s = &mut t.spec;
                match i {
                    0 => s.regex = !s.regex,
                    1 => s.match_case = !s.match_case,
                    2 => s.first_only = !s.first_only,
                    3..=5 => s.part = PARTS[i - 3].0,
                    6..=9 => s.case = Case::ALL[i - 6],
                    _ => {}
                }
                t.refresh_preview();
            }
            Tool::Resize => {
                let r = &mut t.rspec;
                match i {
                    0..=3 => r.size = SIZES[i],
                    4..=6 => r.fit = FITS[i - 4].0,
                    7..=9 => r.format = FORMATS[i - 7].0,
                    10 => r.shrink_only = !r.shrink_only,
                    11 => r.in_place = !r.in_place,
                    _ => {}
                }
            }
            _ => {}
        }
        shell::invalidate(t.hwnd);
    }

    fn file_tool_check(&mut self, row: usize) {
        let Some(t) = self.file_tool.as_mut() else { return };
        if let Some(p) = t.dup_at(row) {
            if !t.marked.remove(&p) {
                t.marked.insert(p);
            }
            shell::invalidate(t.hwnd);
        }
    }

    /// Type into the rename fields (the self-test).
    pub fn file_tool_set_fields(&mut self, find: &str, replace: &str) {
        let Some(t) = self.file_tool.as_mut() else { return };
        t.fields[0].edit.set_text(find);
        t.fields[1].edit.set_text(replace);
        t.refresh_preview();
        shell::invalidate(t.hwnd);
    }

    /// Press the main button (the self-test and screen readers).
    pub fn file_tool_press_go(&mut self) {
        let i = self.file_tool.as_ref().and_then(|t| t.buttons().iter().position(|b| b.3 == Act::Go));
        if let Some(i) = i {
            self.file_tool_act(i);
        }
    }

    /// Undo the last batch rename (Ctrl+Z in Files).
    pub fn undo_batch_rename(&mut self) -> bool {
        let Some((dir, done)) = self.rename_undo.take() else { return false };
        let back: Vec<(String, String)> = done.iter().map(|(a, b)| (b.clone(), a.clone())).collect();
        let (undone, err) = filework::rename_all(&dir, &back);
        log::info(&format!("file tool: undid {} rename(s) in {dir}", undone.len()));
        let text = match err {
            Some(e) => tr_fmt("Undid {n} renames \u{b7} stopped at {error}", &[("n", &undone.len()), ("error", &e)]),
            None => {
                if undone.len() == 1 {
                    tr("Undid 1 rename").into()
                } else {
                    tr_fmt("Undid {n} renames", &[("n", &undone.len())])
                }
            }
        };
        self.show_osd(OsdKind::Note(symbols::FIND_REPLACE, text));
        let owners: Vec<HWND> = self.folders.iter().filter(|f| f.tab().loc.eq_ignore_ascii_case(&dir)).map(|f| f.hwnd).collect();
        for h in owners {
            self.fm_refresh(h);
        }
        true
    }

    fn file_tool_hit(&self, pt: Point) -> Option<Hit> {
        let t = self.file_tool.as_ref()?;
        let theme = &self.cfg.theme;
        let chip_font = calm::label(&theme.font_family, theme.font_size - 1.0);
        let btn = calm::label(&theme.font_family, theme.font_size);
        if let Some(i) = t.button_rects(&self.gfx, &btn).iter().position(|r| r.contains(pt)) {
            return Some(Hit::Button(i));
        }
        if t.tool == Tool::Rename {
            for i in 0..2 {
                if FileTool::field_rect(i).contains(pt) {
                    return Some(Hit::Field(i));
                }
            }
        }
        if let Some(i) = t.chips(&self.gfx, &chip_font).iter().position(|c| c.rect.contains(pt)) {
            return Some(Hit::Chip(i));
        }
        let list = t.list_rect();
        if t.tool == Tool::Duplicates && list.contains(pt) {
            let row = ((pt.y - list.y + t.scroll) / ROW) as usize;
            return t.dup_at(row).map(|_| Hit::Check(row));
        }
        None
    }

    pub fn paint_file_tool(&mut self) {
        let theme = self.cfg.theme.clone();
        let t = &theme.tokens;
        let gfx = self.gfx.clone();
        let Some(ft) = &mut self.file_tool else { return };
        shell::validate_paint(ft.hwnd);
        let title = mat::text(&theme.font_family, theme.font_size + 6.0, Weight::SemiBold);
        let body = TextStyle::new(&theme.font_family, theme.font_size);
        let small = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size - 1.0));
        let head = mat::text(&theme.font_family, theme.font_size, Weight::SemiBold);
        let chip_font = calm::label(&theme.font_family, theme.font_size - 1.0);
        let btn = calm::label(&theme.font_family, theme.font_size);
        let chips = ft.chips(&gfx, &chip_font);
        let rows = ft.rows();
        let buttons = ft.buttons();
        let brects = ft.button_rects(&gfx, &btn);
        let list = ft.list_rect();
        let subtitle = ft.subtitle();
        let (hover, pressed, tool, focus, caret_on) = (ft.hover, ft.pressed, ft.tool, ft.focus, ft.caret_on);
        let max_scroll = (rows.len() as f32 * ROW - list.h).max(0.0);
        ft.scroll = ft.scroll.clamp(0.0, max_scroll);
        let scroll = ft.scroll;
        let glyph = match tool {
            Tool::Rename => symbols::FIND_REPLACE,
            Tool::Resize => symbols::PHOTO_SIZE_SELECT_LARGE,
            Tool::Holders => symbols::LOCK_OPEN,
            Tool::Duplicates => symbols::FILE_COPY,
        };
        let fields = &mut ft.fields;
        let result = ft.surface.draw(|p| {
            calm::window(p, Rect::new(0.0, 0.0, W, H), t);
            p.text(&glyph.to_string(), Rect::new(PAD, 22.0, 32.0, 32.0), &calm::sym(24.0), t.text_accent);
            p.text(tool.title(), Rect::new(PAD + 40.0, 22.0, W - 2.0 * PAD - 40.0, 32.0), &title, t.text);
            p.text(&subtitle, Rect::new(PAD, 58.0, W - 2.0 * PAD, 22.0), &body, t.text_secondary);
            if tool == Tool::Rename {
                for (i, f) in fields.iter_mut().enumerate() {
                    let r = FileTool::field_rect(i);
                    calm::field(p, r, 8.0, focus == i, hover == Some(Hit::Field(i)), t);
                    f.paint_text(p, r.inset(2.0, 6.0), &theme, focus == i, caret_on && focus == i);
                }
                let y = list.y - 26.0;
                p.text(tr("Tokens: {name} {n} {n:3} {date} {ext}"), Rect::new(PAD, y, W - 2.0 * PAD, 20.0), &small, t.text_secondary);
            }
            for (i, c) in chips.iter().enumerate() {
                let st = State::new(hover == Some(Hit::Chip(i)), pressed == Some(Hit::Chip(i)));
                calm::chip(p, c.rect, &c.label, &chip_font, None, c.on, st, t);
            }
            calm::surface(p, list, 10.0, t);
            p.push_clip(list);
            let first = (scroll / ROW) as usize;
            let shown = (list.h / ROW).ceil() as usize + 1;
            for (i, r) in rows.iter().enumerate().skip(first).take(shown) {
                let y = list.y + i as f32 * ROW - scroll;
                let mut x = list.x + 12.0;
                if let Some(on) = r.check {
                    let b = Rect::new(x + 2.0, y + 7.0, 16.0, 16.0);
                    if on {
                        p.fill_round(b, 4.0, t.accent);
                        p.text(&symbols::CHECK.to_string(), b, &calm::sym(14.0), t.text_on_accent);
                    } else {
                        p.stroke_round(b.inset(0.5, 0.5), 3.5, t.text_secondary, 1.0);
                    }
                    x += 28.0;
                }
                let (lc, font) = match r.tone {
                    Tone::Head => (t.text, &head),
                    Tone::Dim => (t.text_secondary, &body),
                    _ => (t.text, &body),
                };
                let rc = match r.tone {
                    Tone::Bad => t.critical,
                    Tone::Normal => t.text,
                    _ => t.text_secondary,
                };
                let half = (list.right() - x - 12.0) * 0.5;
                p.text(&r.left, Rect::new(x, y, half - 8.0, ROW), font, lc);
                p.text(&r.right, Rect::new(x + half, y, half, ROW), &body.clone().align(Align::Trailing), rc);
            }
            if rows.is_empty() {
                let note = match tool {
                    Tool::Holders | Tool::Duplicates => "",
                    _ => tr("Nothing to show"),
                };
                p.text(note, Rect::new(list.x + 12.0, list.y + 8.0, list.w - 24.0, ROW), &body, t.text_secondary);
            }
            p.pop_clip();
            for (i, ((label, kind, on, _), r)) in buttons.iter().zip(&brects).enumerate() {
                let st = State::new(hover == Some(Hit::Button(i)), pressed == Some(Hit::Button(i))).off(!on);
                calm::button(p, *r, label, &btn, *kind, st, t);
            }
        });
        if let Err(e) = result {
            self.render_failed("file tool", &e);
        }
    }

    pub fn file_tool_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let t = self.file_tool.as_mut().filter(|t| t.hwnd == hwnd)?;
        let s = t.surface.scale();
        let pt = Point::new(x_of(lp) as f32 / s, y_of(lp) as f32 / s);
        match msg {
            WM_PAINT => self.paint_file_tool(),
            WM_TIMER if wp.0 == TIMER_CARET => {
                t.caret_on = !t.caret_on;
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                match vk {
                    VK_ESCAPE => self.close_file_tool(),
                    VK_RETURN => self.file_tool_press_go(),
                    VK_TAB if t.tool == Tool::Rename => {
                        t.focus = 1 - t.focus;
                        t.caret_on = true;
                        shell::invalidate(hwnd);
                    }
                    _ if t.tool == Tool::Rename => {
                        let f = t.focus;
                        let input = t.fields[f].key(hwnd, vk);
                        if input == TextInput::Changed {
                            t.refresh_preview();
                        }
                        t.caret_on = true;
                        shell::invalidate(hwnd);
                    }
                    _ => {}
                }
            }
            WM_CHAR if t.tool == Tool::Rename => {
                let unit = wp.0 as u16;
                if unit < 0x20 && unit != VK_BACK.0 {
                    return Some(LRESULT(0));
                }
                let f = t.focus;
                if t.fields[f].char(unit) == TextInput::Changed {
                    t.refresh_preview();
                }
                t.caret_on = true;
                shell::invalidate(hwnd);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
                t.scroll -= delta as f32 / 120.0 * ROW * 3.0;
                shell::invalidate(hwnd);
            }
            WM_MOUSEMOVE => {
                let dragging = t.fields.iter().any(|f| f.is_dragging());
                if dragging {
                    let gfx = self.gfx.clone();
                    let t = self.file_tool.as_mut()?;
                    let f = t.focus;
                    t.fields[f].mouse_move(&gfx, pt);
                    shell::invalidate(hwnd);
                } else {
                    let hover = self.file_tool_hit(pt);
                    let t = self.file_tool.as_mut()?;
                    if hover != t.hover {
                        t.hover = hover;
                        shell::invalidate(hwnd);
                    }
                }
            }
            WM_LBUTTONDOWN => {
                let hit = self.file_tool_hit(pt);
                let gfx = self.gfx.clone();
                let t = self.file_tool.as_mut()?;
                match hit {
                    Some(Hit::Field(i)) => {
                        t.focus = i;
                        t.caret_on = true;
                        t.fields[i].mouse_down(&gfx, pt, false, false);
                        unsafe { SetCapture(hwnd) };
                    }
                    Some(h) => {
                        t.pressed = Some(h);
                        unsafe { SetCapture(hwnd) };
                    }
                    None if pt.y < 90.0 => {
                        let raw = hwnd.0 as isize;
                        window::defer(move || unsafe {
                            let _ = ReleaseCapture();
                            SendMessageW(HWND(raw as *mut _), WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                        });
                    }
                    None => {}
                }
                shell::invalidate(hwnd);
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let hit = self.file_tool_hit(pt);
                let t = self.file_tool.as_mut()?;
                t.fields.iter_mut().for_each(|f| f.mouse_up());
                let pressed = t.pressed.take();
                shell::invalidate(hwnd);
                if pressed.is_some() && pressed == hit {
                    match hit {
                        Some(Hit::Button(i)) => self.file_tool_act(i),
                        Some(Hit::Chip(i)) => self.file_tool_chip(i),
                        Some(Hit::Check(r)) => self.file_tool_check(r),
                        _ => {}
                    }
                }
            }
            WM_SETCURSOR => {
                let over_field = t.tool == Tool::Rename && t.hover.is_some_and(|h| matches!(h, Hit::Field(_)));
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, if over_field { IDC_IBEAM } else { IDC_ARROW }) {
                        SetCursor(Some(cur));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_CLOSE => self.close_file_tool(),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    pub fn file_tool_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let theme = self.cfg.theme.clone();
        let t = self.file_tool.as_ref()?;
        let origin = window::window_rect(t.hwnd);
        let scale = t.surface.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut tree = Tree::new(Role::Window, t.tool.title(), origin);
        tree.add(0, Node::new(id(1, 0), Role::Text, t.subtitle(), px(Rect::new(PAD, 58.0, W - 2.0 * PAD, 22.0))));
        if t.tool == Tool::Rename {
            for (i, f) in t.fields.iter().enumerate() {
                let n = Node::new(id(2, i), Role::Edit, f.placeholder.clone(), px(FileTool::field_rect(i)));
                tree.add(0, Node { focusable: true, ..n.with_value(f.edit.text(), true) });
            }
        }
        let chip_font = calm::label(&theme.font_family, theme.font_size - 1.0);
        for (i, c) in t.chips(&self.gfx, &chip_font).iter().enumerate() {
            tree.add(0, Node::button(id(3, i), c.label.clone(), px(c.rect)).with_toggle(c.on));
        }
        let list = t.list_rect();
        for (i, r) in t.rows().iter().enumerate().take(200) {
            let y = list.y + i as f32 * ROW - t.scroll;
            let rect = Rect::new(list.x, y, list.w, ROW);
            let name = if r.right.is_empty() { r.left.clone() } else { format!("{}, {}", r.left, r.right) };
            let mut n = Node::new(id(4, i), Role::ListItem, name, px(rect));
            n.toggle = r.check;
            tree.add(0, n);
        }
        let btn = calm::label(&theme.font_family, theme.font_size);
        for (i, ((label, ..), r)) in t.buttons().iter().zip(t.button_rects(&self.gfx, &btn)).enumerate() {
            tree.add(0, Node::button(id(5, i), label.clone(), px(r)));
        }
        Some(tree)
    }

    pub fn file_tool_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::{split_id, Action};
        match (split_id(node), action) {
            ((3, i), Action::Invoke | Action::Toggle) => self.file_tool_chip(i),
            ((4, i), Action::Toggle | Action::Invoke) => self.file_tool_check(i),
            ((5, i), Action::Invoke) => self.file_tool_act(i),
            ((2, i), Action::SetValue(v)) => {
                if let Some(t) = self.file_tool.as_mut() {
                    if let Some(f) = t.fields.get_mut(i) {
                        f.edit.set_text(&v);
                    }
                    t.refresh_preview();
                    shell::invalidate(t.hwnd);
                }
            }
            _ => {}
        }
    }
}
