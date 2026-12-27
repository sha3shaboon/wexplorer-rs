//! Bluetooth devices and wireless displays for quick settings: what kind a
//! device is (from its class of device or LE appearance), how it is listed,
//! and what its row offers.
use crate::i18n::tr;

/// What a device is, for its symbol and whether it can be connected here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevKind {
    Headphones,
    Speaker,
    Headset,
    Mouse,
    Keyboard,
    Gamepad,
    Pen,
    Phone,
    Computer,
    Watch,
    #[default]
    Other,
}

impl DevKind {
    /// Audio devices: Windows connects and disconnects these on request.
    pub fn audio(self) -> bool {
        matches!(self, DevKind::Headphones | DevKind::Speaker | DevKind::Headset)
    }

    pub fn label(self) -> &'static str {
        match self {
            DevKind::Headphones => tr("Headphones"),
            DevKind::Speaker => tr("Speaker"),
            DevKind::Headset => tr("Headset"),
            DevKind::Mouse => tr("Mouse"),
            DevKind::Keyboard => tr("Keyboard"),
            DevKind::Gamepad => tr("Controller"),
            DevKind::Pen => tr("Pen"),
            DevKind::Phone => tr("Phone"),
            DevKind::Computer => tr("Computer"),
            DevKind::Watch => tr("Watch"),
            DevKind::Other => tr("Device"),
        }
    }

    /// Its Material symbol.
    pub fn symbol(self) -> char {
        use crate::symbols as s;
        match self {
            DevKind::Headphones | DevKind::Headset => s::HEADPHONES,
            DevKind::Speaker => s::SPEAKER,
            DevKind::Mouse => s::MOUSE,
            DevKind::Keyboard => s::KEYBOARD,
            DevKind::Gamepad => s::SPORTS_ESPORTS,
            DevKind::Phone => s::SMARTPHONE,
            DevKind::Computer => s::COMPUTER,
            DevKind::Watch => s::WATCH,
            DevKind::Pen | DevKind::Other => s::BLUETOOTH,
        }
    }
}

/// A classic device's kind from its 24-bit class of device.
pub fn kind_from_class(cod: u32) -> DevKind {
    let major = (cod >> 8) & 0x1F;
    let minor = (cod >> 2) & 0x3F;
    match major {
        0x01 => DevKind::Computer,
        0x02 => DevKind::Phone,
        0x04 => match minor {
            0x01 | 0x02 => DevKind::Headset,
            0x05 | 0x07 | 0x0A => DevKind::Speaker,
            _ => DevKind::Headphones,
        },
        0x05 => match minor & 0x30 {
            0x10 => DevKind::Keyboard,
            0x20 | 0x30 => DevKind::Mouse,
            _ => match minor & 0x0F {
                0x01 | 0x02 => DevKind::Gamepad,
                0x05 => DevKind::Pen,
                _ => DevKind::Other,
            },
        },
        0x07 => DevKind::Watch,
        _ => DevKind::Other,
    }
}

/// An LE device's kind from its appearance category (the appearance's
/// upper 10 bits).
pub fn kind_from_appearance(category: u16) -> DevKind {
    match category {
        0x0001 => DevKind::Phone,
        0x0002 => DevKind::Computer,
        0x0003 => DevKind::Watch,
        0x0021 => DevKind::Speaker,
        0x0025 | 0x0026 => DevKind::Headphones,
        _ => DevKind::Other,
    }
}

/// HID appearances: the category is 0x0F and the subcategory says which.
pub fn kind_from_appearance_full(appearance: u16) -> DevKind {
    let (cat, sub) = (appearance >> 6, appearance & 0x3F);
    match (cat, sub) {
        (0x0F, 0x01) => DevKind::Keyboard,
        (0x0F, 0x02) => DevKind::Mouse,
        (0x0F, 0x03 | 0x04) => DevKind::Gamepad,
        (0x0F, 0x07) => DevKind::Pen,
        (c, _) => kind_from_appearance(c),
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    /// Windows' device id (to pair, connect, remove).
    pub id: String,
    pub name: String,
    /// The Bluetooth address, 48 bits.
    pub address: u64,
    pub kind: DevKind,
    pub paired: bool,
    pub connected: bool,
    /// Low energy (no connect/disconnect on request).
    pub le: bool,
}

/// What a device's row offers when open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevAction {
    Pair,
    Connect,
    Disconnect,
    Remove,
}

impl DevAction {
    pub fn label(self) -> &'static str {
        match self {
            DevAction::Pair => tr("Pair"),
            DevAction::Connect => tr("Connect"),
            DevAction::Disconnect => tr("Disconnect"),
            DevAction::Remove => tr("Remove"),
        }
    }
}

impl Device {
    /// The address as twelve hex digits, as Windows' device paths have it.
    pub fn address_hex(&self) -> String {
        format!("{:012x}", self.address & 0xFFFF_FFFF_FFFF)
    }

    /// "Connected · Headphones", "Paired", "Ready to pair".
    pub fn status(&self) -> String {
        let state = match (self.paired, self.connected) {
            (true, true) => "Connected",
            (true, false) => "Paired",
            (false, _) => "Ready to pair",
        };
        if self.kind == DevKind::Other {
            state.to_owned()
        } else {
            format!("{state} \u{00B7} {}", self.kind.label())
        }
    }

    /// The open row's buttons, the main one first.
    pub fn actions(&self) -> Vec<DevAction> {
        if !self.paired {
            return vec![DevAction::Pair];
        }
        let mut out = Vec::new();
        if self.kind.audio() && !self.le {
            out.push(if self.connected { DevAction::Disconnect } else { DevAction::Connect });
        }
        out.push(DevAction::Remove);
        out
    }
}

/// The list as shown: connected first, then paired, then the rest, each by
/// name; one entry per address (a device seen both ways keeps its paired one).
pub fn arrange(mut list: Vec<Device>) -> Vec<Device> {
    list.sort_by(|a, b| {
        (!a.connected, !a.paired, a.name.to_lowercase(), a.le).cmp(&(!b.connected, !b.paired, b.name.to_lowercase(), b.le))
    });
    let mut seen = std::collections::HashSet::new();
    list.retain(|d| d.address == 0 || seen.insert(d.address));
    list.retain(|d| !d.name.trim().is_empty());
    list
}

/// A wireless display (Miracast) or cast target.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Display {
    pub id: String,
    pub name: String,
    /// Paired with Windows: it is projecting or can be disconnected.
    pub connected: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_class_and_appearance() {
        // Headphones: major audio/video (0x04), minor 0x06.
        assert_eq!(kind_from_class(0x240418), DevKind::Headphones);
        assert_eq!(kind_from_class(0x240404), DevKind::Headset);
        assert_eq!(kind_from_class(0x240414), DevKind::Speaker);
        assert_eq!(kind_from_class(0x002540), DevKind::Keyboard);
        assert_eq!(kind_from_class(0x002580), DevKind::Mouse);
        assert_eq!(kind_from_class(0x002508), DevKind::Gamepad);
        assert_eq!(kind_from_class(0x5a020c), DevKind::Phone);
        assert_eq!(kind_from_class(0x3e010c), DevKind::Computer);
        assert_eq!(kind_from_appearance_full(0x03C2), DevKind::Mouse);
        assert_eq!(kind_from_appearance_full(0x03C1), DevKind::Keyboard);
        assert_eq!(kind_from_appearance_full(0x0941), DevKind::Headphones);
        assert_eq!(kind_from_appearance_full(0x00C0), DevKind::Watch);
        assert!(DevKind::Speaker.audio() && !DevKind::Mouse.audio());
    }

    #[test]
    fn devices_are_listed_and_offer_actions() {
        let d = |name: &str, addr: u64, paired, connected, kind| Device {
            id: name.into(),
            name: name.into(),
            address: addr,
            kind,
            paired,
            connected,
            le: false,
        };
        let list = arrange(vec![
            d("zeta", 1, false, false, DevKind::Other),
            d("Buds", 2, true, false, DevKind::Headphones),
            d("Mouse", 3, true, true, DevKind::Mouse),
            d("Buds again", 2, false, false, DevKind::Headphones),
            d(" ", 4, false, false, DevKind::Other),
        ]);
        assert_eq!(list.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Mouse", "Buds", "zeta"]);
        assert_eq!(list[1].actions(), vec![DevAction::Connect, DevAction::Remove]);
        assert_eq!(list[0].actions(), vec![DevAction::Remove], "a mouse connects by itself");
        assert_eq!(list[2].actions(), vec![DevAction::Pair]);
        assert_eq!(list[0].status(), "Connected \u{00B7} Mouse");
        assert_eq!(list[2].status(), "Ready to pair");
        let mut c = list[1].clone();
        c.connected = true;
        assert_eq!(c.actions()[0], DevAction::Disconnect);
        c.address = 0x00_1A_7D_DA_71_13;
        assert_eq!(c.address_hex(), "001a7dda7113");
    }
}
