//! Keep awake (M21): the PC doesn't sleep (and, if chosen, neither does
//! the screen) for a while, until a time, or until turned off. A quick
//! settings tile, a coffee activity on the island, and the palette.

use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use wex_core::i18n::{tr, tr_fmt};
use wex_core::menu::MenuItem;
use wex_core::utilities::{self, Awake, AWAKE_CHOICES};

use super::log;
use super::osd::OsdKind;
use super::shell::Shell;

/// Checks whether keep awake has run out (on the controller).
pub const TIMER_AWAKE: usize = 42;

/// Menu ids: a duration (index into the choices), until a time (hours
/// from now, rounded to the hour), the screen option, off.
pub const MENU_FOR: u32 = 9500;
pub const MENU_UNTIL: u32 = 9510;
pub const MENU_SCREEN: u32 = 9520;
pub const MENU_OFF: u32 = 9521;

fn now() -> u64 {
    super::startmenu::unix_now()
}

/// Minutes since local midnight.
fn local_minutes() -> u32 {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    st.wHour as u32 * 60 + st.wMinute as u32
}

/// The "until" choices: the next three whole hours at least an hour away.
fn until_choices() -> [u32; 3] {
    let next = (local_minutes() / 60 + 2) * 60;
    [next % 1440, (next + 120) % 1440, (next + 240) % 1440]
}

impl Shell {
    fn awake_file(&self) -> std::path::PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("awake.txt"),
            None => super::paths::state_dir().join("awake.txt"),
        }
    }

    /// Keep awake as it was before a restart (once, at start).
    pub fn awake_restore(&mut self) {
        let saved = Awake::from_saved(std::fs::read_to_string(self.awake_file()).unwrap_or_default().trim());
        if saved.is_on(now()) {
            self.set_awake(saved, false);
        }
    }

    pub fn awake_on(&self) -> bool {
        self.awake.is_on(now())
    }

    /// What the island shows: seconds left (none: no end), screen on.
    pub fn awake_view(&self) -> Option<(Option<u64>, bool)> {
        self.awake_on().then(|| (self.awake.left(now()), self.cfg.tools.awake_screen))
    }

    /// Ask Windows to stay awake, or let it sleep again, as `self.awake` says.
    fn apply_awake(&self) {
        let on = self.awake_on();
        let flags = match (on, self.cfg.tools.awake_screen) {
            (false, _) => ES_CONTINUOUS,
            (true, false) => ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
            (true, true) => ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED,
        };
        // The controller's thread lives as long as the shell: the request
        // holds until changed here.
        let before = unsafe { SetThreadExecutionState(flags) };
        if before.0 == 0 {
            log::warn("awake: SetThreadExecutionState failed");
        }
        unsafe {
            if on {
                let _ = SetTimer(Some(self.controller), TIMER_AWAKE, 15_000, None);
            } else {
                let _ = KillTimer(Some(self.controller), TIMER_AWAKE);
            }
        }
    }

    fn set_awake(&mut self, a: Awake, announce: bool) {
        self.awake = a;
        let _ = std::fs::create_dir_all(self.awake_file().parent().unwrap_or(std::path::Path::new(".")));
        let _ = std::fs::write(self.awake_file(), a.to_saved());
        self.apply_awake();
        let label = a.label(now());
        log::info(&format!("awake: {label}"));
        if announce {
            let text = if self.awake_on() {
                tr_fmt("Keep awake \u{00B7} {what}", &[("what", &label.to_lowercase())])
            } else {
                tr("Keep awake off").into()
            };
            self.show_osd(OsdKind::Note(wex_core::symbols::COFFEE, text));
        }
        self.island_sync();
        if self.flyout.is_some() {
            self.refresh_flyout();
        }
    }

    /// Keep awake for `min` minutes (0: until turned off).
    pub fn keep_awake_for(&mut self, min: u32) {
        self.set_awake(Awake::for_minutes(min, now()), true);
    }

    /// Keep awake until `at` (minutes since local midnight).
    pub fn keep_awake_until(&mut self, at: u32) {
        let min = utilities::minutes_until(local_minutes(), at);
        self.set_awake(Awake::Until(now() + min as u64 * 60), true);
    }

    pub fn keep_awake_for_off(&mut self) {
        self.set_awake(Awake::Off, true);
    }

    /// Half an hour more (from now, if it had no end).
    pub fn keep_awake_more(&mut self) {
        let t = now();
        let a = match self.awake.at(t) {
            Awake::Until(end) => Awake::Until(end + 30 * 60),
            Awake::On => Awake::On,
            Awake::Off => Awake::for_minutes(30, t),
        };
        self.set_awake(a, true);
    }

    /// The tile: off turns it on until turned off; on turns it off.
    pub fn toggle_awake(&mut self) {
        if self.awake_on() {
            self.keep_awake_for_off();
        } else {
            self.keep_awake_for(0);
        }
    }

    /// Every 15 s while on: ran out?
    pub fn awake_timer(&mut self) {
        if !self.awake_on() {
            self.set_awake(Awake::Off, false);
            self.show_osd(OsdKind::Note(wex_core::symbols::COFFEE, tr("Keep awake ended").into()));
        } else {
            self.island_sync();
        }
    }

    /// The screen option changed in the config: ask again.
    pub fn awake_config_changed(&self) {
        if self.awake_on() {
            self.apply_awake();
        }
    }

    /// Keep awake's choices, as a submenu.
    pub fn awake_menu(&self) -> MenuItem {
        let mut items: Vec<MenuItem> = AWAKE_CHOICES
            .iter()
            .enumerate()
            .map(|(i, &m)| {
                let label = if m == 0 {
                    tr("Until turned off").to_string()
                } else {
                    tr_fmt("For {time}", &[("time", &utilities::awake_choice_label(m))])
                };
                MenuItem::action(MENU_FOR + i as u32, label).checked(m == 0 && self.awake == Awake::On)
            })
            .collect();
        items.push(MenuItem::Separator);
        for (i, at) in until_choices().into_iter().enumerate() {
            items.push(MenuItem::action(MENU_UNTIL + i as u32, tr_fmt("Until {time}", &[("time", &utilities::clock_label(at))])));
        }
        items.push(MenuItem::Separator);
        items.push(MenuItem::action(MENU_SCREEN, tr("Keep the screen on too")).checked(self.cfg.tools.awake_screen));
        if self.awake_on() {
            items.push(MenuItem::action(MENU_OFF, tr("Turn off")));
        }
        MenuItem::submenu(tr("&Keep awake"), items)
    }

    /// The choices on their own, near `at` (the tile's chevron).
    pub fn open_awake_menu(&mut self, at: (i32, i32)) {
        let MenuItem::Submenu { items, .. } = self.awake_menu() else { return };
        self.show_menu(super::popup::Purpose::Awake, items, at, super::popup::AnchorKind::AtPoint);
    }

    /// A choice from keep awake's menu; false when `id` isn't one.
    pub fn awake_menu_command(&mut self, id: u32) -> bool {
        match id {
            i if (MENU_FOR..MENU_FOR + AWAKE_CHOICES.len() as u32).contains(&i) => {
                self.keep_awake_for(AWAKE_CHOICES[(i - MENU_FOR) as usize]);
            }
            i if (MENU_UNTIL..MENU_UNTIL + 3).contains(&i) => {
                self.keep_awake_until(until_choices()[(i - MENU_UNTIL) as usize]);
            }
            MENU_SCREEN => {
                let on = !self.cfg.tools.awake_screen;
                if let Some(s) = wex_core::settings::find("tools.awake_screen") {
                    self.set_setting(s, wex_core::settings::Value::Bool(on));
                }
                self.cfg.tools.awake_screen = on;
                self.awake_config_changed();
                self.island_sync();
            }
            MENU_OFF => self.keep_awake_for_off(),
            _ => return false,
        }
        true
    }
}
