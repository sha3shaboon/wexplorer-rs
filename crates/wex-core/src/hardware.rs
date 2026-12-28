//! Removable drives, as the notification area's "Safely Remove Hardware"
//! and AutoPlay showed them: which devices can be ejected, how each is
//! named, why an eject was refused, and what a new drive does.

/// A volume on a device that can be taken out (USB, SD, FireWire).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub letter: char,
    /// The disk it is on (`IOCTL_STORAGE_GET_DEVICE_NUMBER`): volumes on one
    /// disk are one device to eject.
    pub disk: u32,
    /// The device's own name ("SanDisk Cruzer Blade"), or empty.
    pub product: String,
    /// The volume's label ("BACKUP"), or empty.
    pub label: String,
}

/// One device to eject, with every drive letter on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub disk: u32,
    pub name: String,
    pub letters: Vec<char>,
}

impl Device {
    /// "Eject SanDisk Cruzer Blade (E:, F:)".
    pub fn menu_label(&self, eject: &str) -> String {
        let letters: Vec<String> = self.letters.iter().map(|l| format!("{l}:")).collect();
        format!("{eject} {} ({})", self.name, letters.join(", "))
    }
}

/// Volumes grouped by disk, in drive-letter order.
pub fn devices(mut volumes: Vec<Volume>, fallback: &str) -> Vec<Device> {
    volumes.sort_by_key(|v| v.letter);
    let mut out: Vec<Device> = Vec::new();
    for v in volumes {
        if let Some(d) = out.iter_mut().find(|d| d.disk == v.disk) {
            d.letters.push(v.letter);
            continue;
        }
        let name = [v.product.trim(), v.label.trim()].into_iter().find(|s| !s.is_empty()).unwrap_or(fallback).to_string();
        out.push(Device { disk: v.disk, name, letters: vec![v.letter] });
    }
    out
}

/// The drive letters in a `DEV_BROADCAST_VOLUME`'s unit mask.
pub fn letters(mask: u32) -> Vec<char> {
    (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i) as char).collect()
}

/// Why an eject was refused, from its `PNP_VETO_TYPE`.
pub fn veto_reason(veto: i32) -> &'static str {
    match veto {
        // Open files, a window on it, a service using it.
        2 | 3 | 5 => crate::i18n::tx("Something is still using it. Close any files or windows on it and try again."),
        4 => crate::i18n::tx("A service is using it. Try again in a moment."),
        6 | 7 | 11 => crate::i18n::tx("Another device or driver is using it."),
        9 => crate::i18n::tx("It needs the power it has."),
        10 => crate::i18n::tx("Windows can't stop this device."),
        12 => crate::i18n::tx("You don't have permission to eject it."),
        _ => crate::i18n::tx("Windows can't stop it right now. Try again in a moment."),
    }
}

/// What a newly inserted drive does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    /// Ask, in a notification (Windows' "Select to choose what happens").
    Ask,
    OpenFolder,
    Nothing,
}

/// From Windows' own AutoPlay settings: `DisableAutoplay` and the choice
/// remembered for removable drives (`UserChosenExecuteHandlers\StorageOnArrival`).
pub fn arrival(enabled_here: bool, disabled_in_windows: bool, chosen: Option<&str>) -> Arrival {
    if !enabled_here || disabled_in_windows {
        return Arrival::Nothing;
    }
    match chosen.map(str::trim) {
        Some("MSOpenFolder") => Arrival::OpenFolder,
        Some("MSTakeNoAction") => Arrival::Nothing,
        // Asking each time, or a handler we can't start ourselves: ask.
        _ => Arrival::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(letter: char, disk: u32, product: &str, label: &str) -> Volume {
        Volume { letter, disk, product: product.into(), label: label.into() }
    }

    #[test]
    fn one_device_per_disk_named_by_what_it_is() {
        let d = devices(
            vec![
                vol('F', 3, "SanDisk Cruzer", "DATA"),
                vol('E', 3, "SanDisk Cruzer", "BOOT"),
                vol('G', 4, " ", "CAMERA"),
                vol('H', 5, "", ""),
            ],
            "USB drive",
        );
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].letters, vec!['E', 'F']);
        assert_eq!(d[0].menu_label("Eject"), "Eject SanDisk Cruzer (E:, F:)");
        assert_eq!(d[1].name, "CAMERA", "no product name: the label");
        assert_eq!(d[2].name, "USB drive");
    }

    #[test]
    fn unit_masks_and_vetoes() {
        assert_eq!(letters(0b10000), vec!['E']);
        assert_eq!(letters((1 << 4) | (1 << 25)), vec!['E', 'Z']);
        assert!(veto_reason(5).contains("using it"));
        assert!(!veto_reason(99).is_empty());
    }

    #[test]
    fn autoplay_follows_windows() {
        assert_eq!(arrival(true, false, None), Arrival::Ask);
        assert_eq!(arrival(true, false, Some("MSPromptEachTime")), Arrival::Ask);
        assert_eq!(arrival(true, false, Some("MSOpenFolder")), Arrival::OpenFolder);
        assert_eq!(arrival(true, false, Some("MSTakeNoAction")), Arrival::Nothing);
        assert_eq!(arrival(true, true, Some("MSOpenFolder")), Arrival::Nothing, "AutoPlay off in Windows");
        assert_eq!(arrival(false, false, None), Arrival::Nothing, "off here");
    }
}
