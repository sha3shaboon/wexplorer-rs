//! The installed apps Start shows, the on-disk caches that let Start show
//! them instantly after a restart, and the Settings pages search finds.

use crate::search::normalize;
use crate::wire::put_u32;

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4).map(|_| crate::wire::u32_at(b, off))
}

/// One app, as the shell's Apps folder lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Parsing name in the Apps folder: an AppUserModelID or a path-like
    /// name. `shell:AppsFolder\<id>` launches it.
    pub id: String,
    pub name: String,
    /// The program a desktop shortcut points to (for "Open file location"
    /// and "Run as administrator").
    pub target: Option<String>,
    /// A Store (MSIX/AppX) app.
    pub packaged: bool,
}

impl App {
    pub fn launch_uri(&self) -> String {
        format!("shell:AppsFolder\\{}", self.id)
    }
}

/// Sort for the All apps list: by name, case- and accent-insensitive,
/// dropping duplicates of the same id.
pub fn sort_apps(apps: &mut Vec<App>) {
    apps.sort_by(|a, b| normalize(&a.name).cmp(&normalize(&b.name)).then_with(|| a.id.cmp(&b.id)));
    apps.dedup_by(|a, b| a.id == b.id);
}

/// The group header an app goes under in the All apps list: its first
/// letter, or `#` for digits and symbols.
pub fn index_letter(name: &str) -> char {
    match normalize(name).chars().find(|c| !c.is_whitespace()) {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ")
}

/// The app list as text, one app per line.
pub fn encode_apps(apps: &[App]) -> String {
    let mut out = String::from("wexplorer-apps 1\n");
    for a in apps {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            clean(&a.id),
            clean(&a.name),
            a.target.as_deref().map(clean).unwrap_or_default(),
            if a.packaged { 1 } else { 0 }
        ));
    }
    out
}

/// Read [`encode_apps`] output. A missing or foreign header gives nothing.
pub fn decode_apps(text: &str) -> Vec<App> {
    let mut lines = text.lines();
    if lines.next() != Some("wexplorer-apps 1") {
        return Vec::new();
    }
    lines
        .filter_map(|l| {
            let mut f = l.split('\t');
            let id = f.next()?.to_owned();
            let name = f.next()?.to_owned();
            let target = f.next().filter(|t| !t.is_empty()).map(str::to_owned);
            let packaged = f.next() == Some("1");
            (!id.is_empty() && !name.is_empty()).then_some(App { id, name, target, packaged })
        })
        .collect()
}

/// An app icon: square, premultiplied BGRA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconPixels {
    pub id: String,
    pub px: u32,
    pub pixels: Vec<u8>,
}

const ICON_MAGIC: u32 = 0x3149_5857; // "WXI1"

/// The icon cache file: magic, count, then per icon the id length, id
/// bytes, size in pixels and `px * px * 4` bytes of pixels.
pub fn encode_icons(icons: &[IconPixels]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + icons.iter().map(|i| 8 + i.id.len() + i.pixels.len()).sum::<usize>());
    let word = |out: &mut Vec<u8>, v: u32| {
        let at = out.len();
        out.resize(at + 4, 0);
        put_u32(out, at, v);
    };
    word(&mut out, ICON_MAGIC);
    word(&mut out, icons.len() as u32);
    for i in icons {
        word(&mut out, i.id.len() as u32);
        out.extend_from_slice(i.id.as_bytes());
        word(&mut out, i.px);
        out.extend_from_slice(&i.pixels);
    }
    out
}

/// Read [`encode_icons`] output, stopping at the first damaged entry.
pub fn decode_icons(b: &[u8]) -> Vec<IconPixels> {
    let mut out = Vec::new();
    if u32_at(b, 0) != Some(ICON_MAGIC) {
        return out;
    }
    let count = u32_at(b, 4).unwrap_or(0) as usize;
    let mut at = 8;
    for _ in 0..count {
        let Some(len) = u32_at(b, at).map(|v| v as usize) else { break };
        let Some(id) = b.get(at + 4..at + 4 + len).and_then(|s| std::str::from_utf8(s).ok()) else { break };
        at += 4 + len;
        let Some(px) = u32_at(b, at).filter(|&p| (1..=512).contains(&p)) else { break };
        at += 4;
        let n = (px * px * 4) as usize;
        let Some(pixels) = b.get(at..at + n) else { break };
        at += n;
        out.push(IconPixels { id: id.to_owned(), px, pixels: pixels.to_vec() });
    }
    out
}

/// A Settings page search can find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsPage {
    pub name: &'static str,
    /// Comma-separated words that also find it.
    pub keywords: &'static str,
    pub uri: &'static str,
}

const fn page(name: &'static str, keywords: &'static str, uri: &'static str) -> SettingsPage {
    SettingsPage { name, keywords, uri }
}

/// Settings pages and classic control panel tools, by what people call them.
pub const SETTINGS_PAGES: &[SettingsPage] = &[
    page("Display", "screen, resolution, brightness, scale, monitor, night light, hdr", "ms-settings:display"),
    page("Sound", "audio, volume, speakers, microphone, output, input", "ms-settings:sound"),
    page("Volume mixer", "app volume, sound levels", "ms-settings:apps-volume"),
    page("Notifications", "alerts, do not disturb, focus", "ms-settings:notifications"),
    page("Power & battery", "sleep, battery saver, power mode, energy", "ms-settings:powersleep"),
    page("Storage", "disk space, cleanup, drives, storage sense", "ms-settings:storagesense"),
    page("Multitasking", "snap, virtual desktops, alt tab", "ms-settings:multitasking"),
    page("About this PC", "system, computer name, rename, specs, windows version, product key", "ms-settings:about"),
    page("Bluetooth & devices", "bluetooth, pair, devices", "ms-settings:bluetooth"),
    page("Printers & scanners", "printer, print, scanner", "ms-settings:printers"),
    page("Mouse", "pointer, cursor, scroll, wheel, buttons", "ms-settings:mousetouchpad"),
    page("Touchpad", "trackpad, gestures", "ms-settings:devices-touchpad"),
    page("Typing", "keyboard, autocorrect, spelling", "ms-settings:typing"),
    page("Network & internet", "network, internet, connection, ethernet", "ms-settings:network-status"),
    page("Wi-Fi", "wifi, wireless, wlan, hotspot", "ms-settings:network-wifi"),
    page("VPN", "vpn, virtual private network", "ms-settings:network-vpn"),
    page("Proxy", "proxy server", "ms-settings:network-proxy"),
    page("Background", "wallpaper, desktop picture, slideshow", "ms-settings:personalization-background"),
    page("Colors", "dark mode, light mode, accent color, theme, transparency", "ms-settings:colors"),
    page("Themes", "theme, cursor, desktop icons", "ms-settings:themes"),
    page("Lock screen", "lock screen picture", "ms-settings:lockscreen"),
    page("Fonts", "font, typeface", "ms-settings:fonts"),
    page("Installed apps", "uninstall, remove program, apps and features, programs", "ms-settings:appsfeatures"),
    page("Default apps", "default browser, file associations, open with", "ms-settings:defaultapps"),
    page("Startup apps", "startup, autostart, run at login", "ms-settings:startupapps"),
    page("Optional features", "features, add feature", "ms-settings:optionalfeatures"),
    page("Your info", "account, profile picture, microsoft account", "ms-settings:yourinfo"),
    page("Sign-in options", "password, pin, windows hello, fingerprint", "ms-settings:signinoptions"),
    page("Other users", "family, add user, accounts", "ms-settings:otherusers"),
    page("Date & time", "clock, time zone, timezone, date", "ms-settings:dateandtime"),
    page("Language & region", "language, region, locale, keyboard layout, input method", "ms-settings:regionlanguage"),
    page("Speech", "voice, speech recognition", "ms-settings:speech"),
    page("Gaming", "game mode, game bar, xbox", "ms-settings:gaming-gamemode"),
    page("Accessibility", "ease of access, narrator, magnifier, contrast, text size", "ms-settings:easeofaccess"),
    page("Text size", "font size, larger text", "ms-settings:easeofaccess-display"),
    page("Privacy & security", "privacy, permissions, location, camera, microphone access", "ms-settings:privacy"),
    page("Windows Security", "defender, antivirus, firewall, virus", "windowsdefender:"),
    page("Windows Update", "update, upgrade, patches, check for updates", "ms-settings:windowsupdate"),
    page("Recovery", "reset this pc, recovery, advanced startup", "ms-settings:recovery"),
    page("Activation", "activate windows, product key, license", "ms-settings:activation"),
    page("For developers", "developer mode, dev", "ms-settings:developers"),
    page("Control Panel", "control panel, classic settings", "control.exe"),
    page("Device Manager", "drivers, hardware, devices", "devmgmt.msc"),
    page("Disk Management", "partitions, volumes, format disk", "diskmgmt.msc"),
    page("Computer Management", "management, services, users and groups", "compmgmt.msc"),
    page("Event Viewer", "events, logs, errors", "eventvwr.msc"),
    page("Services", "windows services", "services.msc"),
    page("Network Connections", "adapters, ncpa, network adapter", "ncpa.cpl"),
    page("Environment variables", "path, environment, system variables", "rundll32.exe sysdm.cpl,EditEnvironmentVariables"),
    page("Task Manager", "processes, performance, end task", "taskmgr.exe"),
    page("Registry Editor", "regedit, registry", "regedit.exe"),
    page("System Information", "msinfo, hardware info", "msinfo32.exe"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> App {
        App { id: id.into(), name: name.into(), target: None, packaged: false }
    }

    #[test]
    fn sorting_and_dedup() {
        let mut v = vec![app("b", "Zebra"), app("a", "apple"), app("c", "Éclair"), app("a", "apple")];
        sort_apps(&mut v);
        let names: Vec<&str> = v.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["apple", "Éclair", "Zebra"]);
    }

    #[test]
    fn letters() {
        assert_eq!(index_letter("notepad"), 'N');
        assert_eq!(index_letter("Éclair"), 'E');
        assert_eq!(index_letter("7-Zip"), '#');
        assert_eq!(index_letter(""), '#');
    }

    #[test]
    fn app_list_round_trip() {
        let apps = vec![
            App { id: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(), name: "Calculator".into(), target: None, packaged: true },
            App {
                id: "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\notepad.exe".into(),
                name: "Notepad\twith tab".into(),
                target: Some("C:\\Windows\\System32\\notepad.exe".into()),
                packaged: false,
            },
        ];
        let back = decode_apps(&encode_apps(&apps));
        assert_eq!(back.len(), 2);
        assert_eq!(back[0], apps[0]);
        assert_eq!(back[1].name, "Notepad with tab");
        assert_eq!(back[1].target, apps[1].target);
        assert!(decode_apps("something else\na\tb\t\t0").is_empty());
    }

    #[test]
    fn icon_cache_round_trip_and_damage() {
        let icons = vec![
            IconPixels { id: "a".into(), px: 2, pixels: (0..16).collect() },
            IconPixels { id: "béta".into(), px: 1, pixels: vec![1, 2, 3, 4] },
        ];
        let bytes = encode_icons(&icons);
        assert_eq!(decode_icons(&bytes), icons);
        // Truncated: the complete first entry survives.
        assert_eq!(decode_icons(&bytes[..bytes.len() - 2]), icons[..1].to_vec());
        assert!(decode_icons(b"nope").is_empty());
    }

    #[test]
    fn settings_pages_are_findable() {
        use crate::search::{rank, Candidate};
        let c: Vec<Candidate> = SETTINGS_PAGES.iter().map(|p| Candidate { name: p.name, keywords: p.keywords, boost: 0 }).collect();
        let top = |q: &str| SETTINGS_PAGES[rank(q, &c, 1)[0].0].name;
        assert_eq!(top("resolution"), "Display");
        assert_eq!(top("uninstall"), "Installed apps");
        assert_eq!(top("wallpaper"), "Background");
        assert_eq!(top("dark mode"), "Colors");
        assert_eq!(top("device manager"), "Device Manager");
    }
}
