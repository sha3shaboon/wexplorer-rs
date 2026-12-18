//! Wi-Fi profile XML for joining a network that has no saved profile, as
//! `WlanSetProfile` takes it.

/// What a network asks for, from its default authentication algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    Open,
    WpaPsk,
    Wpa2Psk,
    Wpa3Sae,
    /// 802.1X and anything else: Windows' Settings has to do it.
    Unsupported,
}

impl Security {
    /// From `DOT11_AUTH_ALGORITHM`.
    pub fn from_auth_algorithm(a: i32) -> Security {
        match a {
            1 => Security::Open,
            4 => Security::WpaPsk,
            7 => Security::Wpa2Psk,
            8 | 9 => Security::Wpa3Sae,
            _ => Security::Unsupported,
        }
    }

    pub fn needs_password(self) -> bool {
        matches!(self, Security::WpaPsk | Security::Wpa2Psk | Security::Wpa3Sae)
    }

    /// A pass phrase this network would take (8..=63 characters).
    pub fn password_ok(self, pw: &str) -> bool {
        !self.needs_password() || (8..=63).contains(&pw.chars().count())
    }
}

pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// The profile for `ssid` (raw bytes, shown as `name`), or None when the
/// network's security isn't one we can set up.
pub fn profile_xml(ssid: &[u8], name: &str, sec: Security, password: &str) -> Option<String> {
    let (auth, enc) = match sec {
        Security::Open => ("open", "none"),
        Security::WpaPsk => ("WPAPSK", "TKIP"),
        Security::Wpa2Psk => ("WPA2PSK", "AES"),
        Security::Wpa3Sae => ("WPA3SAE", "AES"),
        Security::Unsupported => return None,
    };
    if !sec.password_ok(password) {
        return None;
    }
    let hex: String = ssid.iter().map(|b| format!("{b:02X}")).collect();
    let name = escape_xml(name);
    let key = if sec.needs_password() {
        format!(
            "<sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            escape_xml(password)
        )
    } else {
        String::new()
    };
    Some(format!(
        "<?xml version=\"1.0\"?>\
<WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
<name>{name}</name>\
<SSIDConfig><SSID><hex>{hex}</hex><name>{name}</name></SSID></SSIDConfig>\
<connectionType>ESS</connectionType><connectionMode>auto</connectionMode>\
<MSM><security><authEncryption><authentication>{auth}</authentication><encryption>{enc}</encryption><useOneX>false</useOneX></authEncryption>{key}</security></MSM>\
</WLANProfile>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toast::parse_xml;

    #[test]
    fn wpa2_profile() {
        let x = profile_xml(b"Caf\xc3\xa9 & Co", "Café & Co", Security::Wpa2Psk, "pa<ss>word").unwrap();
        let root = parse_xml(&x).unwrap();
        assert_eq!(root.name, "WLANProfile");
        assert_eq!(root.child("name").unwrap().text(), "Café & Co");
        let ssid = root.child("SSIDConfig").and_then(|s| s.child("SSID")).unwrap();
        assert_eq!(ssid.child("hex").unwrap().text(), "436166C3A9202620436F");
        let sec = root.child("MSM").and_then(|m| m.child("security")).unwrap();
        assert_eq!(sec.child("authEncryption").and_then(|a| a.child("authentication")).unwrap().text(), "WPA2PSK");
        assert_eq!(sec.child("sharedKey").and_then(|k| k.child("keyMaterial")).unwrap().text(), "pa<ss>word");
    }

    #[test]
    fn open_and_refused() {
        let x = profile_xml(b"guest", "guest", Security::Open, "").unwrap();
        assert!(!x.contains("sharedKey"));
        assert!(profile_xml(b"corp", "corp", Security::Unsupported, "x").is_none());
        assert!(profile_xml(b"home", "home", Security::Wpa2Psk, "short").is_none());
        assert_eq!(Security::from_auth_algorithm(7), Security::Wpa2Psk);
        assert_eq!(Security::from_auth_algorithm(6), Security::Unsupported);
        assert!(Security::Open.password_ok(""));
    }
}
