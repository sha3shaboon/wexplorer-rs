//! Active Setup at sign-in, which explorer does and nothing else would:
//! each component registered for the machine that this user has not run
//! (or ran at an older version) runs its `StubPath`, one at a time, before
//! the startup apps. See [`wex_core::activesetup`].

use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS};

use wex_core::activesetup::{plan, Component, UserRecord};
use wex_win::util::expand_env;

use super::{log, reg, startup};

pub const COMPONENTS: &str = r"Software\Microsoft\Active Setup\Installed Components";
/// Where a user's records of 32-bit components live.
pub const COMPONENTS_32_USER: &str = r"Software\Wow6432Node\Microsoft\Active Setup\Installed Components";

/// How long one step may take before the next one starts. Explorer waits
/// for each; a step that hangs must not hold up the rest of the sign-in.
const STEP_TIMEOUT_MS: u32 = 120_000;

fn components(view: REG_SAM_FLAGS) -> Vec<(Component, Option<String>)> {
    let Some(root) = reg::open(HKEY_LOCAL_MACHINE, COMPONENTS, KEY_READ | view) else { return Vec::new() };
    root.subkeys()
        .into_iter()
        .filter_map(|id| {
            let k = reg::open(HKEY_LOCAL_MACHINE, &format!(r"{COMPONENTS}\{id}"), KEY_READ | view)?;
            let c = Component {
                stub_path: expand_env(&k.string("StubPath").unwrap_or_default()),
                version: k.string("Version"),
                is_installed: k.dword("IsInstalled").unwrap_or(1) != 0,
                id,
            };
            Some((c, k.string("Locale")))
        })
        .collect()
}

fn record(user_path: &str, id: &str) -> Option<UserRecord> {
    let k = reg::open(HKEY_CURRENT_USER, &format!(r"{user_path}\{id}"), KEY_READ)?;
    Some(UserRecord { version: k.string("Version") })
}

fn remember(user_path: &str, c: &Component, locale: Option<&str>) {
    let Some((k, _)) = reg::create(HKEY_CURRENT_USER, &format!(r"{user_path}\{}", c.id), false) else {
        log::warn(&format!("active setup: cannot record {}", c.id));
        return;
    };
    if let Some(v) = &c.version {
        k.set_string("Version", v);
    }
    if let Some(l) = locale {
        k.set_string("Locale", l);
    }
}

/// Run what this user has not run yet. `name_filter` keeps only components
/// whose id starts with it (the self-test's own).
pub fn run(name_filter: Option<&str>) {
    let t0 = std::time::Instant::now();
    let mut ran = 0;
    let views: &[(REG_SAM_FLAGS, &str)] = if cfg!(target_pointer_width = "64") {
        &[(KEY_WOW64_64KEY, COMPONENTS), (KEY_WOW64_32KEY, COMPONENTS_32_USER)]
    } else {
        &[(KEY_WOW64_64KEY, COMPONENTS)]
    };
    for &(view, user_path) in views {
        let all = components(view);
        let comps: Vec<Component> = all.iter().map(|(c, _)| c.clone()).collect();
        for c in plan(&comps, |id| record(user_path, id), name_filter) {
            let locale = all.iter().find(|(a, _)| a.id == c.id).and_then(|(_, l)| l.as_deref());
            // Recorded first, as explorer does, so a step that crashes is not retried at every sign-in.
            remember(user_path, c, locale);
            match startup::create_process(&c.stub_path, Some(STEP_TIMEOUT_MS)) {
                Ok(Some(code)) => log::info(&format!("active setup: {} ran (exit {code})", c.id)),
                Ok(None) => log::warn(&format!("active setup: {} still running after {} s, going on", c.id, STEP_TIMEOUT_MS / 1000)),
                Err(e) => log::warn(&format!("active setup: {} ({:?}) failed: {e}", c.id, c.stub_path)),
            }
            ran += 1;
        }
    }
    log::info(&format!("active setup: {ran} components ran in {} ms", t0.elapsed().as_millis()));
}
