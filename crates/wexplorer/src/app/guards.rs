//! Guarded internals (M26): the shell's side of [`wex_core::guard`].
//!
//! Each undocumented piece is checked at start (or when the part that
//! needs it first answers); a failed check hides only its feature. The
//! Windows compatibility page in Settings reads [`Shell::guards`], and
//! the first time a feature hides one notification points there.

use std::time::Instant;

use wex_core::guard::{notice_text, Guard, Noticed, Status};

use super::log;
use super::paths;
use super::shell::{Mode, Shell};

/// `WEX_BREAK`: checks forced to fail, for tests (`all`, or keys).
pub fn break_spec() -> Option<String> {
    std::env::var("WEX_BREAK").ok().filter(|s| !s.trim().is_empty())
}

/// Whether a test forces `g` off, before the shell (and its guards) exist.
pub fn forced_early(g: Guard) -> bool {
    break_spec().is_some_and(|s| wex_core::guard::forced(&s).contains(&g))
}

thread_local! {
    /// The statuses as last recorded, for the Settings page to lay out.
    static SNAPSHOT: std::cell::RefCell<Vec<(Guard, Status)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Every guard and its status, as last recorded.
pub fn snapshot() -> Vec<(Guard, Status)> {
    let v = SNAPSHOT.with(|s| s.borrow().clone());
    if v.is_empty() {
        Guard::ALL.into_iter().map(|g| (g, Status::Untested)).collect()
    } else {
        v
    }
}

fn noticed_file() -> std::path::PathBuf {
    paths::state_dir().join("compat-noticed.txt")
}

impl Shell {
    /// The checks that cost little, at the end of start-up. Virtual
    /// desktops wait for whoever hosts the immersive shell (Explorer, or
    /// the Store-app host once it is ready); airplane mode and the
    /// notification store answer from their own threads.
    pub fn run_guards(&mut self) {
        let t0 = Instant::now();
        // Forced ones fail from the start, whatever answers later.
        for g in Guard::ALL {
            if self.guards.is_forced(g) {
                self.guard(g, Err(String::new()));
            }
        }
        self.guard(Guard::GlassBlur, wex_win::backdrop::probe_blur());
        wex_win::backdrop::set_blur_allowed(!self.guards.hidden(Guard::GlassBlur));
        self.guard(Guard::AudioOutput, wex_win::audio::probe_output_switching());
        self.guard(Guard::TouchKeyboard, wex_win::touch::probe_keyboard());
        self.guard(Guard::NightLight, super::sysset::probe_night_light());
        if self.mode == Mode::Shell {
            self.guard(Guard::ToastBanner, Ok("recognised by its shape and owner, in any language".into()));
        }
        super::leftover::set_banners(!self.guards.hidden(Guard::ToastBanner));
        self.guard_store_apps();
        // With Explorer there, the immersive shell answers now.
        if self.mode == Mode::Dev {
            let _ = self.vdesks();
        }
        log::info(&format!("compatibility checks took {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        self.guards_changed();
    }

    /// Record one check's answer; a change is logged.
    pub fn guard(&mut self, g: Guard, found: Result<String, String>) {
        let was = self.guards.status(g).clone();
        let now = self.guards.record(g, found).clone();
        SNAPSHOT.with(|s| *s.borrow_mut() = self.guards.all().map(|(g, st)| (g, st.clone())).collect());
        if was != now {
            match &now {
                Status::Working(d) => log::info(&format!("compatibility: {} works ({d})", g.key())),
                Status::Hidden { reason, .. } => log::warn(&format!("compatibility: {} hidden: {reason}", g.key())),
                Status::Untested => {}
            }
        }
    }

    /// Store apps: the host's state (Explorer hosts them in dev mode).
    pub fn guard_store_apps(&mut self) {
        use super::apphost::State;
        if self.mode != Mode::Shell {
            return;
        }
        let found = match self.apphost.state {
            State::Ready => Ok(format!("ShellAppRuntime hosts them (ready in {:.0} ms)", self.apphost.ready_ms.unwrap_or(0.0))),
            State::Starting(_) => return,
            State::Off => Err(self.apphost.note.clone()),
        };
        let was_hidden = self.guards.hidden(Guard::StoreApps);
        self.guard(Guard::StoreApps, found);
        // Once the host answers, the immersive shell (and its desktops) is there.
        if self.apphost.state == State::Ready && self.guards.status(Guard::VirtualDesktops) == &Status::Untested {
            self.vdesk_error = None;
            let _ = self.vdesks();
        }
        if was_hidden != self.guards.hidden(Guard::StoreApps) {
            self.guards_changed();
        }
    }

    /// Airplane mode, from the radio thread's first answer.
    pub fn guard_airplane(&mut self) {
        let Some(b) = self.quick.backends.as_ref() else { return };
        let r = b.radios.snapshot();
        if !r.ready {
            return;
        }
        let found = match (r.airplane_manager, r.airplane) {
            (false, _) => Err("Windows' radio manager could not be made".into()),
            (true, None) => Err("Windows' radio manager did not answer a read".into()),
            (true, Some(on)) => Ok(format!("reads the radio state (airplane mode {})", if on { "on" } else { "off" })),
        };
        let before = self.guards.status(Guard::Airplane).clone();
        self.guard(Guard::Airplane, found);
        if &before != self.guards.status(Guard::Airplane) {
            self.guards_changed();
        }
    }

    /// The notification store, from the reader thread's latest answer. A
    /// store not made yet (a new profile) says nothing about its form.
    pub fn guard_notifications(&mut self, error: Option<&str>, count: usize) {
        let found = match error {
            None => Ok(format!("reads the store ({count} notifications)")),
            Some(e) if e.starts_with("copy wpndatabase.db:") => return,
            Some(e) => Err(format!("cannot read the store: {e}")),
        };
        let before = self.guards.status(Guard::NotificationStore).clone();
        self.guard(Guard::NotificationStore, found);
        if before.is_hidden() != self.guards.hidden(Guard::NotificationStore) {
            self.guards_changed();
        }
    }

    /// After statuses change: tell once about features that just hid, and
    /// refresh what shows them.
    pub fn guards_changed(&mut self) {
        let file = noticed_file();
        let mut noticed = Noticed::parse(&std::fs::read_to_string(&file).unwrap_or_default());
        let (tell, changed) = noticed.update(&self.guards);
        if changed && self.selftest.is_none() {
            let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
            let _ = std::fs::write(&file, noticed.to_text());
        }
        if let Some((title, body)) = notice_text(&tell) {
            log::info(&format!("compatibility notice: {title}"));
            self.stats.compat_notices += 1;
            self.show_local_toast(&title, &body, None, "compat:open", &[("Open Settings", "compat:open".into())]);
        }
        self.settings_compat_changed();
    }
}
