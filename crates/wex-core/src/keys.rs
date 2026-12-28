//! The shell's keyboard shortcuts, decided from the raw key stream that a
//! low-level keyboard hook sees: Win alone (Start), Alt+Tab (the switcher),
//! Win+Tab (Task View), Win+Ctrl+Left/Right/D/F4 (virtual desktops),
//! Win+arrows and Win+Z (snapping).
//!
//! The router says for each key whether to let it through, swallow it, or
//! swallow it and replay it behind an unassigned "mask" key. The mask is
//! for the release of Win or Alt after we swallowed a key pressed with it:
//! otherwise Windows sees Win alone (and opens its own Start) or Alt alone
//! (and opens the app's menu bar).

pub const VK_TAB: u32 = 0x09;
pub const VK_SPACE: u32 = 0x20;
pub const VK_C: u32 = 0x43;
pub const VK_M: u32 = 0x4D;
pub const VK_T: u32 = 0x54;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_SHIFT: u32 = 0x10;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_MENU: u32 = 0x12;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_A: u32 = 0x41;
pub const VK_D: u32 = 0x44;
pub const VK_E: u32 = 0x45;
pub const VK_N: u32 = 0x4E;
pub const VK_R: u32 = 0x52;
pub const VK_S: u32 = 0x53;
pub const VK_V: u32 = 0x56;
pub const VK_W: u32 = 0x57;
pub const VK_Z: u32 = 0x5A;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_SNAPSHOT: u32 = 0x2C;
pub const VK_F4: u32 = 0x73;
pub const VK_OEM_1: u32 = 0xBA;
pub const VK_OEM_PERIOD: u32 = 0xBE;
pub const VK_LSHIFT: u32 = 0xA0;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_LMENU: u32 = 0xA4;
pub const VK_RMENU: u32 = 0xA5;
/// Unassigned; used as the mask key.
pub const VK_MASK: u32 = 0xE8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

impl Arrow {
    fn from_vk(vk: u32) -> Option<Arrow> {
        match vk {
            VK_LEFT => Some(Arrow::Left),
            VK_RIGHT => Some(Arrow::Right),
            VK_UP => Some(Arrow::Up),
            VK_DOWN => Some(Arrow::Down),
            _ => None,
        }
    }
}

/// Keys for the open switcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitcherKey {
    Next,
    Prev,
    Move(Arrow),
    /// Close the selected window (Delete).
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopKey {
    Left,
    Right,
    New,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Win pressed and released alone.
    WinAlone,
    /// Alt+Tab (with Shift: backwards).
    SwitcherOpen {
        back: bool,
    },
    Switcher(SwitcherKey),
    /// Alt released or Enter: switch to the selection.
    SwitcherCommit,
    /// Esc.
    SwitcherCancel,
    /// Win+Tab.
    TaskView,
    /// Win+Ctrl+Left/Right/D/F4.
    Desktop(DesktopKey),
    /// Win+arrow.
    Snap(Arrow),
    /// Win+Shift+Left/Right: to the next monitor.
    MoveMonitor(Arrow),
    /// Win+Z.
    SnapLayouts,
    /// Win+A.
    QuickSettings,
    /// Win+N or Win+Alt+D: the calendar (and notifications).
    Calendar,
    /// Win+V: clipboard history.
    Clipboard,
    /// Win+. or Win+;: emoji and symbols.
    Emoji,
    /// Win+Shift+S, or Print Screen: a screenshot.
    Screenshot,
    /// Win+Shift+R: record the screen (again to stop).
    Record,
    /// Alt+Space: the command palette.
    Palette,
    /// Win+Ctrl+T: keep the foreground window on top (again to stop).
    OnTop,
    /// Win+Shift+C: pick a colour from the screen.
    ColorPicker,
    /// Win+Shift+T: copy the text in a part of the screen.
    TextFromScreen,
    /// Win+Shift+M: the screen ruler.
    Ruler,
    /// Win+W: the widgets panel.
    Widgets,
    /// Win+Shift+D: the drop shelf.
    Shelf,
    /// Win+Shift+N: a note on the window in front.
    Note,
    /// A tiling key (i3's bindings, Win as $mod): while tiling is on, and
    /// Win+Shift+E to turn it on.
    Tile(crate::tiling::TileCmd),
}

impl Command {
    /// A number for a window message's `wParam`.
    pub fn code(self) -> usize {
        let arrow = |a: Arrow| a as usize;
        match self {
            Command::WinAlone => 1,
            Command::SwitcherOpen { back } => 2 + back as usize,
            Command::Switcher(SwitcherKey::Next) => 10,
            Command::Switcher(SwitcherKey::Prev) => 11,
            Command::Switcher(SwitcherKey::Close) => 12,
            Command::Switcher(SwitcherKey::Move(a)) => 20 + arrow(a),
            Command::SwitcherCommit => 30,
            Command::SwitcherCancel => 31,
            Command::TaskView => 40,
            Command::Desktop(d) => 50 + d as usize,
            Command::Snap(a) => 60 + arrow(a),
            Command::MoveMonitor(a) => 70 + arrow(a),
            Command::SnapLayouts => 80,
            Command::QuickSettings => 90,
            Command::Calendar => 91,
            Command::Clipboard => 100,
            Command::Emoji => 101,
            Command::Screenshot => 102,
            Command::Record => 103,
            Command::Palette => 110,
            Command::OnTop => 111,
            Command::ColorPicker => 112,
            Command::TextFromScreen => 113,
            Command::Widgets => 114,
            Command::Ruler => 115,
            Command::Shelf => 116,
            Command::Note => 117,
            Command::Tile(t) => 200 + t.code(),
        }
    }

    pub fn from_code(c: usize) -> Option<Command> {
        let arrow = |n: usize| [Arrow::Left, Arrow::Right, Arrow::Up, Arrow::Down].get(n).copied();
        let desk = |n: usize| [DesktopKey::Left, DesktopKey::Right, DesktopKey::New, DesktopKey::Close].get(n).copied();
        Some(match c {
            1 => Command::WinAlone,
            2 | 3 => Command::SwitcherOpen { back: c == 3 },
            10 => Command::Switcher(SwitcherKey::Next),
            11 => Command::Switcher(SwitcherKey::Prev),
            12 => Command::Switcher(SwitcherKey::Close),
            20..=23 => Command::Switcher(SwitcherKey::Move(arrow(c - 20)?)),
            30 => Command::SwitcherCommit,
            31 => Command::SwitcherCancel,
            40 => Command::TaskView,
            50..=53 => Command::Desktop(desk(c - 50)?),
            60..=63 => Command::Snap(arrow(c - 60)?),
            70..=73 => Command::MoveMonitor(arrow(c - 70)?),
            80 => Command::SnapLayouts,
            90 => Command::QuickSettings,
            91 => Command::Calendar,
            100 => Command::Clipboard,
            101 => Command::Emoji,
            102 => Command::Screenshot,
            103 => Command::Record,
            110 => Command::Palette,
            111 => Command::OnTop,
            112 => Command::ColorPicker,
            113 => Command::TextFromScreen,
            114 => Command::Widgets,
            115 => Command::Ruler,
            116 => Command::Shelf,
            117 => Command::Note,
            200..=299 => Command::Tile(crate::tiling::TileCmd::from_code(c - 200)?),
            _ => return None,
        })
    }
}

/// What to do with the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Swallow,
    /// Swallow this release, then send the mask key and this release again.
    ReplayMasked,
}

/// Which shortcuts are ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyFlags {
    pub win_alone: bool,
    pub alt_tab: bool,
    pub task_view: bool,
    pub desktops: bool,
    pub snap: bool,
    /// Win+A, Win+N, Win+Alt+D.
    pub flyouts: bool,
    /// Win+V, Win+. and Win+;.
    pub clipboard: bool,
    /// Win+Shift+S and Win+Shift+R.
    pub screenshot: bool,
    /// Print Screen alone takes a screenshot too.
    pub print_screen: bool,
    /// Alt+Space opens the command palette.
    pub palette: bool,
    /// Win+Ctrl+T, Win+Shift+C and Win+Shift+T.
    pub tools: bool,
    /// Win+Shift+E toggles tiling; while it's on, i3's keys.
    pub tiling: bool,
}

impl KeyFlags {
    pub const ALL: KeyFlags = KeyFlags {
        win_alone: true,
        alt_tab: true,
        task_view: true,
        desktops: true,
        snap: true,
        flyouts: true,
        clipboard: true,
        screenshot: true,
        print_screen: true,
        palette: true,
        tools: true,
        tiling: true,
    };
}

#[derive(Debug, Clone)]
pub struct Router {
    flags: KeyFlags,
    win: bool,
    /// Win is down and nothing else was pressed since.
    alone: bool,
    alt: bool,
    ctrl: bool,
    shift: bool,
    /// The switcher is open (Alt+Tab until Alt goes up).
    switching: bool,
    mask_win: bool,
    mask_alt: bool,
    /// Keys whose press we swallowed: their release is swallowed too.
    swallowed: [bool; 256],
    /// Tiling is on: Win+keys are i3's.
    tiling: bool,
    /// i3's resize mode: plain arrows and j k l ; resize.
    resize: bool,
}

impl Router {
    pub fn new(flags: KeyFlags) -> Router {
        Router {
            flags,
            win: false,
            alone: false,
            alt: false,
            ctrl: false,
            shift: false,
            switching: false,
            mask_win: false,
            mask_alt: false,
            swallowed: [false; 256],
            tiling: false,
            resize: false,
        }
    }

    /// Tiling turned on or off (off ends resize mode too).
    pub fn set_tiling(&mut self, on: bool) {
        self.tiling = on && self.flags.tiling;
        if !self.tiling {
            self.resize = false;
        }
    }

    pub fn resizing(&self) -> bool {
        self.resize
    }

    pub fn switching(&self) -> bool {
        self.switching
    }

    /// Whether Win is held now.
    pub fn win_held(&self) -> bool {
        self.win
    }

    /// A mouse click while Win is held (Win+click) is not "Win alone".
    pub fn mouse_click(&mut self) {
        if self.win {
            self.alone = false;
        }
    }

    /// Win+wheel that we took (the tiling strip scrolls): Windows never saw
    /// the wheel, so to it the Win release would be a tap on its own, which
    /// opens its Start or Search. The release goes behind the mask key.
    pub fn wheel_taken(&mut self) {
        if self.win {
            self.alone = false;
            self.mask_win = true;
        }
    }

    pub fn key(&mut self, vk: u32, down: bool) -> (Verdict, Option<Command>) {
        let vk = vk & 0xFF;
        match vk {
            VK_LWIN | VK_RWIN => return self.win_key(down),
            VK_LMENU | VK_RMENU | VK_MENU => return self.alt_key(down),
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                self.shift = down;
                return (Verdict::Pass, None);
            }
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                self.ctrl = down;
                return (Verdict::Pass, None);
            }
            _ => {}
        }
        if !down {
            let swallowed = std::mem::take(&mut self.swallowed[vk as usize]);
            return (if swallowed { Verdict::Swallow } else { Verdict::Pass }, None);
        }
        if self.win {
            self.alone = false;
        }
        if self.switching {
            let cmd = match vk {
                VK_TAB => Some(Command::Switcher(if self.shift { SwitcherKey::Prev } else { SwitcherKey::Next })),
                VK_DELETE => Some(Command::Switcher(SwitcherKey::Close)),
                VK_ESCAPE => {
                    self.switching = false;
                    self.mask_alt = true;
                    Some(Command::SwitcherCancel)
                }
                VK_RETURN => {
                    self.switching = false;
                    self.mask_alt = true;
                    Some(Command::SwitcherCommit)
                }
                _ => Arrow::from_vk(vk).map(|a| Command::Switcher(SwitcherKey::Move(a))),
            };
            return self.swallow(vk, cmd);
        }
        if self.resize && !self.win && !self.ctrl && !self.alt {
            if let Some(t) = crate::tiling::keys::bind_resize(vk) {
                if t == crate::tiling::TileCmd::ResizeEnd {
                    self.resize = false;
                }
                return self.swallow(vk, Some(Command::Tile(t)));
            }
        }
        if vk == VK_SNAPSHOT && !self.win && !self.alt && !self.ctrl && !self.shift && self.flags.print_screen {
            return self.swallow(vk, Some(Command::Screenshot));
        }
        if vk == VK_SPACE && self.alt && !self.win && !self.ctrl && !self.shift && self.flags.palette {
            self.mask_alt = true;
            return self.swallow(vk, Some(Command::Palette));
        }
        if vk == VK_TAB && self.alt && !self.win && self.flags.alt_tab {
            self.switching = true;
            return self.swallow(vk, Some(Command::SwitcherOpen { back: self.shift }));
        }
        if self.win && self.flags.tiling && !self.ctrl && !self.alt {
            use crate::tiling::TileCmd;
            let t = if self.shift && vk == VK_E {
                Some(TileCmd::Exit)
            } else if self.tiling {
                crate::tiling::keys::bind(vk, self.shift)
            } else {
                None
            };
            let t = match t {
                Some(TileCmd::ResizeMode) if self.resize => Some(TileCmd::ResizeEnd),
                x => x,
            };
            if let Some(t) = t {
                match t {
                    TileCmd::ResizeMode => self.resize = true,
                    TileCmd::ResizeEnd => self.resize = false,
                    TileCmd::Exit if self.tiling => self.resize = false,
                    _ => {}
                }
                self.mask_win = true;
                return self.swallow(vk, Some(Command::Tile(t)));
            }
        }
        if self.win {
            let f = self.flags;
            let arrow = Arrow::from_vk(vk);
            let cmd = match (vk, self.ctrl, self.shift) {
                (VK_D, false, false) if self.alt && f.flyouts => Some(Command::Calendar),
                _ if self.alt => None,
                (VK_A, false, false) if f.flyouts => Some(Command::QuickSettings),
                (VK_N, false, false) if f.flyouts => Some(Command::Calendar),
                (VK_W, false, false) if f.flyouts => Some(Command::Widgets),
                (VK_TAB, false, _) if f.task_view => Some(Command::TaskView),
                (VK_LEFT, true, false) if f.desktops => Some(Command::Desktop(DesktopKey::Left)),
                (VK_RIGHT, true, false) if f.desktops => Some(Command::Desktop(DesktopKey::Right)),
                (VK_D, true, false) if f.desktops => Some(Command::Desktop(DesktopKey::New)),
                (VK_F4, true, false) if f.desktops => Some(Command::Desktop(DesktopKey::Close)),
                (VK_Z, false, false) if f.snap => Some(Command::SnapLayouts),
                (VK_V, false, false) if f.clipboard => Some(Command::Clipboard),
                (VK_OEM_PERIOD | VK_OEM_1, false, false) if f.clipboard => Some(Command::Emoji),
                (VK_S, false, true) if f.screenshot => Some(Command::Screenshot),
                (VK_R, false, true) if f.screenshot => Some(Command::Record),
                (VK_T, true, false) if f.tools => Some(Command::OnTop),
                (VK_C, false, true) if f.tools => Some(Command::ColorPicker),
                (VK_T, false, true) if f.tools => Some(Command::TextFromScreen),
                (VK_M, false, true) if f.tools => Some(Command::Ruler),
                (VK_D, false, true) if f.tools => Some(Command::Shelf),
                (VK_N, false, true) if f.tools => Some(Command::Note),
                (_, false, false) if f.snap && arrow.is_some() => arrow.map(Command::Snap),
                (VK_LEFT | VK_RIGHT, false, true) if f.snap => arrow.map(Command::MoveMonitor),
                _ => None,
            };
            if cmd.is_some() {
                self.mask_win = true;
                if self.alt {
                    self.mask_alt = true;
                }
                return self.swallow(vk, cmd);
            }
        }
        (Verdict::Pass, None)
    }

    fn swallow(&mut self, vk: u32, cmd: Option<Command>) -> (Verdict, Option<Command>) {
        self.swallowed[vk as usize] = true;
        (Verdict::Swallow, cmd)
    }

    fn win_key(&mut self, down: bool) -> (Verdict, Option<Command>) {
        if down {
            // Auto-repeat keeps the state.
            if !self.win {
                self.win = true;
                self.alone = true;
            }
            return (Verdict::Pass, None);
        }
        self.win = false;
        let alone = std::mem::take(&mut self.alone);
        let mask = std::mem::take(&mut self.mask_win);
        if alone && self.flags.win_alone {
            (Verdict::ReplayMasked, Some(Command::WinAlone))
        } else if mask {
            (Verdict::ReplayMasked, None)
        } else {
            (Verdict::Pass, None)
        }
    }

    fn alt_key(&mut self, down: bool) -> (Verdict, Option<Command>) {
        if down {
            self.alt = true;
            return (Verdict::Pass, None);
        }
        self.alt = false;
        let mut cmd = None;
        if std::mem::take(&mut self.switching) {
            cmd = Some(Command::SwitcherCommit);
            self.mask_alt = true;
        }
        let verdict = if std::mem::take(&mut self.mask_alt) { Verdict::ReplayMasked } else { Verdict::Pass };
        (verdict, cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(r: &mut Router, keys: &[(u32, bool)]) -> Vec<(Verdict, Option<Command>)> {
        keys.iter().map(|&(vk, down)| r.key(vk, down)).collect()
    }

    const D: bool = true;
    const U: bool = false;

    #[test]
    fn win_alone_opens_start_and_is_masked() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LWIN, D), (VK_LWIN, U)]);
        assert_eq!(out[0], (Verdict::Pass, None));
        assert_eq!(out[2], (Verdict::ReplayMasked, Some(Command::WinAlone)));
    }

    #[test]
    fn win_with_other_keys_passes() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LWIN, D), (0x45, D), (0x45, U), (VK_LWIN, U)]);
        assert!(out.iter().all(|o| *o == (Verdict::Pass, None)), "{out:?}");
        // A click also cancels "alone".
        r.key(VK_LWIN, D);
        r.mouse_click();
        assert_eq!(r.key(VK_LWIN, U), (Verdict::Pass, None));
    }

    #[test]
    fn win_alone_off_passes() {
        let mut r = Router::new(KeyFlags { win_alone: false, ..KeyFlags::ALL });
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LWIN, U)]);
        assert_eq!(out[1], (Verdict::Pass, None));
    }

    #[test]
    fn alt_tab_session() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(
            &mut r,
            &[
                (VK_LMENU, D),
                (VK_TAB, D),
                (VK_TAB, U),
                (VK_TAB, D),
                (VK_TAB, U),
                (VK_LSHIFT, D),
                (VK_TAB, D),
                (VK_TAB, U),
                (VK_LSHIFT, U),
                (VK_RIGHT, D),
                (VK_RIGHT, U),
                (VK_DELETE, D),
                (VK_DELETE, U),
                (0x41, D),
                (0x41, U),
                (VK_LMENU, U),
            ],
        );
        assert_eq!(out[0], (Verdict::Pass, None));
        assert_eq!(out[1], (Verdict::Swallow, Some(Command::SwitcherOpen { back: false })));
        assert_eq!(out[2], (Verdict::Swallow, None));
        assert_eq!(out[3], (Verdict::Swallow, Some(Command::Switcher(SwitcherKey::Next))));
        assert_eq!(out[6], (Verdict::Swallow, Some(Command::Switcher(SwitcherKey::Prev))));
        assert_eq!(out[9], (Verdict::Swallow, Some(Command::Switcher(SwitcherKey::Move(Arrow::Right)))));
        assert_eq!(out[11], (Verdict::Swallow, Some(Command::Switcher(SwitcherKey::Close))));
        // Other keys are swallowed while it is open.
        assert_eq!(out[13], (Verdict::Swallow, None));
        assert_eq!(out[14], (Verdict::Swallow, None));
        assert_eq!(out[15], (Verdict::ReplayMasked, Some(Command::SwitcherCommit)));
        assert!(!r.switching());
        // Next Alt alone is untouched.
        assert_eq!(run(&mut r, &[(VK_LMENU, D), (VK_LMENU, U)]), vec![(Verdict::Pass, None); 2]);
    }

    #[test]
    fn shift_alt_tab_opens_backwards() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LSHIFT, D), (VK_LMENU, D), (VK_TAB, D)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::SwitcherOpen { back: true })));
    }

    #[test]
    fn escape_cancels_and_alt_release_is_still_masked() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LMENU, D), (VK_TAB, D), (VK_TAB, U), (VK_ESCAPE, D), (VK_ESCAPE, U), (VK_TAB, D), (VK_LMENU, U)]);
        assert_eq!(out[3], (Verdict::Swallow, Some(Command::SwitcherCancel)));
        assert_eq!(out[4], (Verdict::Swallow, None));
        // Alt still held: Tab opens it again.
        assert_eq!(out[5], (Verdict::Swallow, Some(Command::SwitcherOpen { back: false })));
        assert_eq!(out[6], (Verdict::ReplayMasked, Some(Command::SwitcherCommit)));
    }

    #[test]
    fn enter_commits() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LMENU, D), (VK_TAB, D), (VK_RETURN, D), (VK_RETURN, U), (VK_LMENU, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::SwitcherCommit)));
        assert_eq!(out[3], (Verdict::Swallow, None));
        assert_eq!(out[4], (Verdict::ReplayMasked, None));
    }

    #[test]
    fn alt_tab_off_passes() {
        let mut r = Router::new(KeyFlags { alt_tab: false, ..KeyFlags::ALL });
        let out = run(&mut r, &[(VK_LMENU, D), (VK_TAB, D), (VK_TAB, U), (VK_LMENU, U)]);
        assert!(out.iter().all(|o| *o == (Verdict::Pass, None)));
    }

    #[test]
    fn win_combos() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LWIN, D), (VK_TAB, D), (VK_TAB, U), (VK_LWIN, U)]);
        assert_eq!(out[1], (Verdict::Swallow, Some(Command::TaskView)));
        assert_eq!(out[2], (Verdict::Swallow, None));
        // Not "alone", but masked so Windows' Start does not open.
        assert_eq!(out[3], (Verdict::ReplayMasked, None));

        let out = run(&mut r, &[(VK_LWIN, D), (VK_LCONTROL, D), (VK_RIGHT, D), (VK_RIGHT, U), (VK_D, D), (VK_D, U), (VK_F4, D)]);
        assert_eq!(out[2].1, Some(Command::Desktop(DesktopKey::Right)));
        assert_eq!(out[4].1, Some(Command::Desktop(DesktopKey::New)));
        assert_eq!(out[6].1, Some(Command::Desktop(DesktopKey::Close)));
        run(&mut r, &[(VK_F4, U), (VK_LCONTROL, U)]);
        let out = run(&mut r, &[(VK_LEFT, D), (VK_LEFT, U), (VK_Z, D), (VK_Z, U), (VK_LSHIFT, D), (VK_RIGHT, D)]);
        assert_eq!(out[0].1, Some(Command::Snap(Arrow::Left)));
        assert_eq!(out[2].1, Some(Command::SnapLayouts));
        assert_eq!(out[5].1, Some(Command::MoveMonitor(Arrow::Right)));
        // Win+D (no Ctrl) is a registered hotkey, not ours: it passes.
        run(&mut r, &[(VK_RIGHT, U), (VK_LSHIFT, U)]);
        assert_eq!(r.key(VK_D, D), (Verdict::Pass, None));
        assert_eq!(r.key(VK_D, U), (Verdict::Pass, None));
        assert_eq!(r.key(VK_LWIN, U), (Verdict::ReplayMasked, None));
    }

    #[test]
    fn disabled_win_combos_pass() {
        let mut r = Router::new(KeyFlags { task_view: false, desktops: false, snap: false, ..KeyFlags::ALL });
        let out = run(&mut r, &[(VK_LWIN, D), (VK_TAB, D), (VK_TAB, U), (VK_LEFT, D), (VK_LEFT, U), (VK_LWIN, U)]);
        assert!(out.iter().all(|o| *o == (Verdict::Pass, None)), "{out:?}");
    }

    #[test]
    fn command_codes_round_trip() {
        let all = [
            Command::WinAlone,
            Command::SwitcherOpen { back: false },
            Command::SwitcherOpen { back: true },
            Command::Switcher(SwitcherKey::Next),
            Command::Switcher(SwitcherKey::Prev),
            Command::Switcher(SwitcherKey::Close),
            Command::Switcher(SwitcherKey::Move(Arrow::Down)),
            Command::SwitcherCommit,
            Command::SwitcherCancel,
            Command::TaskView,
            Command::Desktop(DesktopKey::Close),
            Command::Snap(Arrow::Up),
            Command::MoveMonitor(Arrow::Left),
            Command::SnapLayouts,
            Command::Palette,
            Command::OnTop,
            Command::ColorPicker,
            Command::TextFromScreen,
            Command::Widgets,
            Command::Ruler,
            Command::Shelf,
            Command::Note,
        ];
        for c in all {
            assert_eq!(Command::from_code(c.code()), Some(c));
        }
        assert_eq!(Command::from_code(0), None);
        assert_eq!(Command::from_code(99), None);
    }

    #[test]
    fn flyout_shortcuts() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LWIN, D), (VK_A, D), (VK_A, U), (VK_LWIN, U)]);
        assert_eq!(out[1], (Verdict::Swallow, Some(Command::QuickSettings)));
        assert_eq!(out[2], (Verdict::Swallow, None));
        assert_eq!(out[3], (Verdict::ReplayMasked, None));
        let out = run(&mut r, &[(VK_LWIN, D), (VK_N, D), (VK_N, U), (VK_LWIN, U)]);
        assert_eq!(out[1].1, Some(Command::Calendar));
        let out = run(&mut r, &[(VK_LWIN, D), (VK_W, D), (VK_W, U), (VK_LWIN, U)]);
        assert_eq!(out[1], (Verdict::Swallow, Some(Command::Widgets)));
        // Win+Alt+D masks both releases.
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LMENU, D), (VK_D, D), (VK_D, U), (VK_LMENU, U), (VK_LWIN, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::Calendar)));
        assert_eq!(out[4].0, Verdict::ReplayMasked);
        assert_eq!(out[5].0, Verdict::ReplayMasked);
        // Win+Alt+other passes.
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LMENU, D), (VK_A, D)]);
        assert_eq!(out[2], (Verdict::Pass, None));
        run(&mut r, &[(VK_A, U), (VK_LMENU, U), (VK_LWIN, U)]);
        let mut off = Router::new(KeyFlags { flyouts: false, ..KeyFlags::ALL });
        assert_eq!(run(&mut off, &[(VK_LWIN, D), (VK_A, D)])[1], (Verdict::Pass, None));
        for c in [Command::QuickSettings, Command::Calendar] {
            assert_eq!(Command::from_code(c.code()), Some(c));
        }
    }

    #[test]
    fn clipboard_emoji_and_screenshots() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LWIN, D), (VK_V, D), (VK_V, U), (VK_LWIN, U)]);
        assert_eq!(out[1], (Verdict::Swallow, Some(Command::Clipboard)));
        assert_eq!(out[2].0, Verdict::Swallow);
        assert_eq!(out[3].0, Verdict::ReplayMasked);
        for k in [VK_OEM_PERIOD, VK_OEM_1] {
            let out = run(&mut r, &[(VK_LWIN, D), (k, D), (k, U), (VK_LWIN, U)]);
            assert_eq!(out[1], (Verdict::Swallow, Some(Command::Emoji)));
        }
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LSHIFT, D), (VK_S, D), (VK_S, U), (VK_LSHIFT, U), (VK_LWIN, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::Screenshot)));
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LSHIFT, D), (VK_R, D), (VK_R, U), (VK_LSHIFT, U), (VK_LWIN, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::Record)));
        // Win+S alone is not ours; Print Screen alone is, with modifiers not.
        assert_eq!(run(&mut r, &[(VK_LWIN, D), (VK_S, D), (VK_S, U), (VK_LWIN, U)])[1], (Verdict::Pass, None));
        let out = run(&mut r, &[(VK_SNAPSHOT, D), (VK_SNAPSHOT, U)]);
        assert_eq!(out, vec![(Verdict::Swallow, Some(Command::Screenshot)), (Verdict::Swallow, None)]);
        assert_eq!(run(&mut r, &[(VK_LMENU, D), (VK_SNAPSHOT, D), (VK_SNAPSHOT, U), (VK_LMENU, U)])[1], (Verdict::Pass, None));
        let mut off = Router::new(KeyFlags { clipboard: false, screenshot: false, print_screen: false, ..KeyFlags::ALL });
        assert_eq!(run(&mut off, &[(VK_LWIN, D), (VK_V, D)])[1], (Verdict::Pass, None));
        assert_eq!(run(&mut off, &[(VK_SNAPSHOT, D)])[0], (Verdict::Pass, None));
        for c in [Command::Clipboard, Command::Emoji, Command::Screenshot, Command::Record] {
            assert_eq!(Command::from_code(c.code()), Some(c));
        }
    }

    #[test]
    fn palette_and_tools() {
        let mut r = Router::new(KeyFlags::ALL);
        let out = run(&mut r, &[(VK_LMENU, D), (VK_SPACE, D), (VK_SPACE, U), (VK_LMENU, U)]);
        assert_eq!(out[1], (Verdict::Swallow, Some(Command::Palette)));
        assert_eq!(out[2].0, Verdict::Swallow);
        assert_eq!(out[3].0, Verdict::ReplayMasked, "Alt's release must not open the menu bar");
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LCONTROL, D), (VK_T, D), (VK_T, U), (VK_LCONTROL, U), (VK_LWIN, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::OnTop)));
        let out = run(&mut r, &[(VK_LWIN, D), (VK_LSHIFT, D), (VK_C, D), (VK_C, U), (VK_T, D), (VK_LSHIFT, U), (VK_LWIN, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::ColorPicker)));
        assert_eq!(out[4], (Verdict::Swallow, Some(Command::TextFromScreen)));
        let mut off = Router::new(KeyFlags { palette: false, tools: false, ..KeyFlags::ALL });
        let out = run(&mut off, &[(VK_LMENU, D), (VK_SPACE, D), (VK_SPACE, U), (VK_LMENU, U)]);
        assert!(out.iter().all(|o| o.0 == Verdict::Pass), "{out:?}");
    }

    const SHIFT: u32 = VK_LSHIFT;
    const J: u32 = 0x4A;

    #[test]
    fn win_wheel_we_take_masks_the_win_release() {
        let mut r = Router::new(KeyFlags::ALL);
        assert_eq!(r.key(VK_LWIN, D), (Verdict::Pass, None));
        r.mouse_click();
        r.wheel_taken();
        assert_eq!(r.key(VK_LWIN, U), (Verdict::ReplayMasked, None), "not Start, and Windows must not see a tap");
        // A wheel without Win changes nothing.
        r.wheel_taken();
        assert_eq!(run(&mut r, &[(VK_LWIN, D), (VK_LWIN, U)])[1], (Verdict::ReplayMasked, Some(Command::WinAlone)));
    }

    #[test]
    fn win_shift_e_turns_tiling_on_and_i3s_keys_wait_for_it() {
        use crate::tiling::{Dir, TileCmd};
        let mut r = Router::new(KeyFlags::ALL);
        assert_eq!(run(&mut r, &[(VK_LWIN, D), (J, D)])[1], (Verdict::Pass, None), "tiling off: Win+J is Windows'");
        run(&mut r, &[(J, U), (VK_LWIN, U)]);
        let out = run(&mut r, &[(VK_LWIN, D), (SHIFT, D), (VK_E, D), (VK_E, U), (SHIFT, U), (VK_LWIN, U)]);
        assert_eq!(out[2], (Verdict::Swallow, Some(Command::Tile(TileCmd::Exit))));
        assert_eq!(out[3].0, Verdict::Swallow);
        assert_eq!(out[5], (Verdict::ReplayMasked, None), "no Start after it");
        r.set_tiling(true);
        assert_eq!(run(&mut r, &[(VK_LWIN, D), (J, D)])[1], (Verdict::Swallow, Some(Command::Tile(TileCmd::Focus(Dir::Left)))));
        run(&mut r, &[(J, U), (VK_LWIN, U)]);
        // Win+Ctrl+arrows stay the desktops' even while tiling.
        let out = run(&mut r, &[(VK_LWIN, D), (VK_CONTROL, D), (VK_RIGHT, D)]);
        assert_eq!(out[2].1, Some(Command::Desktop(DesktopKey::Right)));
        run(&mut r, &[(VK_RIGHT, U), (VK_CONTROL, U), (VK_LWIN, U)]);
        // And Win+L is never taken.
        assert_eq!(run(&mut r, &[(VK_LWIN, D), (0x4C, D)])[1], (Verdict::Pass, None));
        run(&mut r, &[(0x4C, U), (VK_LWIN, U)]);
        assert!(Command::from_code(Command::Tile(TileCmd::Workspace(10)).code()) == Some(Command::Tile(TileCmd::Workspace(10))));
    }

    #[test]
    fn resize_mode_takes_plain_keys_until_enter() {
        use crate::tiling::{Dir, TileCmd};
        let mut r = Router::new(KeyFlags::ALL);
        r.set_tiling(true);
        let out = run(&mut r, &[(VK_LWIN, D), (VK_R, D), (VK_R, U), (VK_LWIN, U)]);
        assert_eq!(out[1].1, Some(Command::Tile(TileCmd::ResizeMode)));
        assert!(r.resizing());
        assert_eq!(r.key(J, D), (Verdict::Swallow, Some(Command::Tile(TileCmd::Resize(Dir::Left)))));
        assert_eq!(r.key(J, U).0, Verdict::Swallow);
        assert_eq!(r.key(0x51, D), (Verdict::Pass, None), "unbound keys still type");
        r.key(0x51, U);
        assert_eq!(r.key(VK_RETURN, D).1, Some(Command::Tile(TileCmd::ResizeEnd)));
        r.key(VK_RETURN, U);
        assert!(!r.resizing());
        assert_eq!(r.key(J, D), (Verdict::Pass, None), "typing again");
        // $mod+r leaves it too, and turning tiling off ends it.
        run(&mut r, &[(J, U), (VK_LWIN, D), (VK_R, D), (VK_R, U)]);
        assert_eq!(r.key(VK_R, D).1, Some(Command::Tile(TileCmd::ResizeEnd)));
        run(&mut r, &[(VK_R, U), (VK_LWIN, U)]);
        run(&mut r, &[(VK_LWIN, D), (VK_R, D), (VK_R, U), (VK_LWIN, U)]);
        r.set_tiling(false);
        assert!(!r.resizing());
    }

    #[test]
    fn tiling_keys_can_be_turned_off() {
        let mut r = Router::new(KeyFlags { tiling: false, ..KeyFlags::ALL });
        r.set_tiling(true);
        assert_eq!(run(&mut r, &[(VK_LWIN, D), (J, D)])[1], (Verdict::Pass, None));
        assert_eq!(run(&mut r, &[(J, U), (SHIFT, D), (VK_E, D)])[2], (Verdict::Pass, None));
    }
}
