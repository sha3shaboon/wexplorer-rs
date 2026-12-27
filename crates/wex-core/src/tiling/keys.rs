//! i3's default key bindings, with the Windows key as `$mod`.
//!
//! Taken from i3's user guide, as its setup wizard writes them: focus on
//! j k l ; (left, down, up, right) and the arrows, Shift to move, h and v
//! to split, f fullscreen, s/w/e for stacking, tabbed and toggle split,
//! space and Shift+space for floating, a for the parent, 1–0 for
//! workspaces, Enter for a terminal, d for the launcher, Shift+q to close,
//! Shift+c/r/e to reload, restart and exit, r for resize mode.
//!
//! Windows keeps Win+L for locking the PC, so $mod+l (focus up) can't be
//! had: $mod+Up and $mod+k still are. One addition of wexplorer's own:
//! $mod+Shift+w cycles the four layouts.

use super::Dir;

pub const VK_RETURN: u32 = 0x0D;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_SPACE: u32 = 0x20;
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
/// `;` on US layouts (VK_OEM_1).
pub const VK_SEMICOLON: u32 = 0xBA;

fn letter(c: u8) -> u32 {
    c.to_ascii_uppercase() as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileCmd {
    Focus(Dir),
    Move(Dir),
    SplitH,
    SplitV,
    Fullscreen,
    Stacked,
    Tabbed,
    ToggleSplit,
    ToggleFloating,
    FocusModeToggle,
    FocusParent,
    /// 1–10 ($mod+1 … $mod+0).
    Workspace(u8),
    MoveToWorkspace(u8),
    Terminal,
    Launcher,
    Kill,
    Reload,
    Restart,
    /// $mod+Shift+e: tiling off (and on again, the one key that works
    /// while it's off).
    Exit,
    ResizeMode,
    /// In resize mode: `Right` grows the width, `Left` shrinks it, `Down`
    /// grows the height, `Up` shrinks it.
    Resize(Dir),
    ResizeEnd,
    /// $mod+Shift+w: the next layout.
    NextLayout,
}

fn dir_key(vk: u32) -> Option<Dir> {
    match vk {
        _ if vk == letter(b'j') || vk == VK_LEFT => Some(Dir::Left),
        _ if vk == letter(b'k') || vk == VK_DOWN => Some(Dir::Down),
        _ if vk == letter(b'l') || vk == VK_UP => Some(Dir::Up),
        VK_SEMICOLON | VK_RIGHT => Some(Dir::Right),
        _ => None,
    }
}

fn digit(vk: u32) -> Option<u8> {
    match vk {
        0x31..=0x39 => Some((vk - 0x30) as u8),
        0x30 => Some(10),
        _ => None,
    }
}

/// What $mod (Win) with `vk` does, with Shift or not. Ctrl and Alt combos
/// stay Windows' own (Win+Ctrl+arrows switch desktops).
pub fn bind(vk: u32, shift: bool) -> Option<TileCmd> {
    let vk = vk & 0xFF;
    if vk == letter(b'l') {
        // Win+L locks the PC whatever a hook does: leave it to Windows.
        return None;
    }
    if let Some(d) = dir_key(vk) {
        return Some(if shift { TileCmd::Move(d) } else { TileCmd::Focus(d) });
    }
    if let Some(n) = digit(vk) {
        return Some(if shift { TileCmd::MoveToWorkspace(n) } else { TileCmd::Workspace(n) });
    }
    let c = char::from_u32(vk).filter(|c| c.is_ascii_uppercase()).map(|c| c.to_ascii_lowercase());
    Some(match (vk, c, shift) {
        (VK_RETURN, _, false) => TileCmd::Terminal,
        (VK_SPACE, _, false) => TileCmd::FocusModeToggle,
        (VK_SPACE, _, true) => TileCmd::ToggleFloating,
        (_, Some('d'), false) => TileCmd::Launcher,
        (_, Some('h'), false) => TileCmd::SplitH,
        (_, Some('v'), false) => TileCmd::SplitV,
        (_, Some('f'), false) => TileCmd::Fullscreen,
        (_, Some('s'), false) => TileCmd::Stacked,
        (_, Some('w'), false) => TileCmd::Tabbed,
        (_, Some('e'), false) => TileCmd::ToggleSplit,
        (_, Some('a'), false) => TileCmd::FocusParent,
        (_, Some('r'), false) => TileCmd::ResizeMode,
        (_, Some('q'), true) => TileCmd::Kill,
        (_, Some('c'), true) => TileCmd::Reload,
        (_, Some('r'), true) => TileCmd::Restart,
        (_, Some('e'), true) => TileCmd::Exit,
        (_, Some('w'), true) => TileCmd::NextLayout,
        _ => return None,
    })
}

/// In resize mode, a key without $mod: i3's j/k/l/; and arrows, and
/// Enter or Escape to leave.
pub fn bind_resize(vk: u32) -> Option<TileCmd> {
    let vk = vk & 0xFF;
    if vk == VK_RETURN || vk == VK_ESCAPE {
        return Some(TileCmd::ResizeEnd);
    }
    // i3: j and Left shrink the width, k and Down grow the height, l
    // and Up shrink it, ; and Right grow the width: Resize's own meaning.
    dir_key(vk).map(TileCmd::Resize)
}

impl TileCmd {
    /// A number for a window message (keys::Command keeps 200 and up).
    pub fn code(self) -> usize {
        let d = |d: Dir| Dir::ALL.iter().position(|x| *x == d).unwrap_or(0);
        match self {
            TileCmd::Focus(x) => d(x),
            TileCmd::Move(x) => 4 + d(x),
            TileCmd::Resize(x) => 8 + d(x),
            TileCmd::Workspace(n) => 20 + n as usize,
            TileCmd::MoveToWorkspace(n) => 40 + n as usize,
            TileCmd::SplitH => 60,
            TileCmd::SplitV => 61,
            TileCmd::Fullscreen => 62,
            TileCmd::Stacked => 63,
            TileCmd::Tabbed => 64,
            TileCmd::ToggleSplit => 65,
            TileCmd::ToggleFloating => 66,
            TileCmd::FocusModeToggle => 67,
            TileCmd::FocusParent => 68,
            TileCmd::Terminal => 69,
            TileCmd::Launcher => 70,
            TileCmd::Kill => 71,
            TileCmd::Reload => 72,
            TileCmd::Restart => 73,
            TileCmd::Exit => 74,
            TileCmd::ResizeMode => 75,
            TileCmd::ResizeEnd => 76,
            TileCmd::NextLayout => 77,
        }
    }

    pub fn from_code(c: usize) -> Option<TileCmd> {
        let d = |n: usize| Dir::ALL.get(n).copied();
        Some(match c {
            0..=3 => TileCmd::Focus(d(c)?),
            4..=7 => TileCmd::Move(d(c - 4)?),
            8..=11 => TileCmd::Resize(d(c - 8)?),
            21..=30 => TileCmd::Workspace((c - 20) as u8),
            41..=50 => TileCmd::MoveToWorkspace((c - 40) as u8),
            60 => TileCmd::SplitH,
            61 => TileCmd::SplitV,
            62 => TileCmd::Fullscreen,
            63 => TileCmd::Stacked,
            64 => TileCmd::Tabbed,
            65 => TileCmd::ToggleSplit,
            66 => TileCmd::ToggleFloating,
            67 => TileCmd::FocusModeToggle,
            68 => TileCmd::FocusParent,
            69 => TileCmd::Terminal,
            70 => TileCmd::Launcher,
            71 => TileCmd::Kill,
            72 => TileCmd::Reload,
            73 => TileCmd::Restart,
            74 => TileCmd::Exit,
            75 => TileCmd::ResizeMode,
            76 => TileCmd::ResizeEnd,
            77 => TileCmd::NextLayout,
            _ => return None,
        })
    }
}
