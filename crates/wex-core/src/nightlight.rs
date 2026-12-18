//! Windows' night light state, as stored in the CloudStore registry value
//! (`…\bluelightreductionstate\…\Data`). Undocumented; the layout follows
//! the `sem-reg` crate's reverse engineering and its test vectors:
//!
//! ```text
//! 43 42 01 00 0a 02 01 00 2a 06 <vlq epoch secs> 2a 2b 0e <vlq body len> 43 42 01
//! body: 00 [10 00 = on] [d0 0a 02 = changed by hand] c6 14 <vlq FILETIME> 00 00 00 00
//! ```
//!
//! Windows only takes a new value whose timestamp is later than the old.

pub const STATE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
pub const SETTINGS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.settings\windows.data.bluelightreduction.settings";

const MAGIC: [u8; 3] = [0x43, 0x42, 0x01];
const PROLOGUE: [u8; 7] = [0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01];

/// Seconds between 1601-01-01 and 1970-01-01.
const FILETIME_UNIX_DIFF: u64 = 11_644_473_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub active: bool,
    /// Set by hand rather than by the schedule.
    pub manual: bool,
    /// The prologue timestamp (Unix seconds).
    pub stamp: u64,
    /// When it last changed (FILETIME, 100 ns since 1601).
    pub changed: u64,
}

pub fn write_vlq(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// Reads a VLQ at `*i`, advancing it.
pub fn read_vlq(data: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *data.get(*i)?;
        *i += 1;
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn expect(data: &[u8], i: &mut usize, bytes: &[u8]) -> Option<()> {
    (data.get(*i..*i + bytes.len())? == bytes).then(|| *i += bytes.len())
}

fn accept(data: &[u8], i: &mut usize, bytes: &[u8]) -> bool {
    expect(data, i, bytes).is_some()
}

pub fn parse_state(data: &[u8]) -> Option<State> {
    let mut i = 0;
    expect(data, &mut i, &PROLOGUE)?;
    expect(data, &mut i, &[0x00, 0x2a, 0x06])?;
    let stamp = read_vlq(data, &mut i)?;
    expect(data, &mut i, &[0x2a, 0x2b, 0x0e])?;
    let len = read_vlq(data, &mut i)? as usize;
    expect(data, &mut i, &MAGIC)?;
    let body = data.get(i..i + len)?;
    let mut j = 0;
    expect(body, &mut j, &[0x00])?;
    let active = accept(body, &mut j, &[0x10, 0x00]);
    let manual = accept(body, &mut j, &[0xd0, 0x0a, 0x02]);
    expect(body, &mut j, &[0xc6, 0x14])?;
    let changed = read_vlq(body, &mut j)?;
    Some(State { active, manual, stamp, changed })
}

pub fn encode_state(s: &State) -> Vec<u8> {
    let mut body = vec![0x00];
    if s.active {
        body.extend([0x10, 0x00]);
    }
    if s.manual {
        body.extend([0xd0, 0x0a, 0x02]);
    }
    body.extend([0xc6, 0x14]);
    write_vlq(&mut body, s.changed);
    body.extend([0, 0, 0, 0]);
    let mut out = PROLOGUE.to_vec();
    out.extend([0x00, 0x2a, 0x06]);
    write_vlq(&mut out, s.stamp);
    out.extend([0x2a, 0x2b, 0x0e]);
    write_vlq(&mut out, body.len() as u64);
    out.extend(MAGIC);
    out.extend(body);
    out
}

/// The value to write to turn night light on or off, given the current one
/// (`None` if it doesn't exist yet) and the time now in Unix seconds.
pub fn toggled(current: Option<&[u8]>, active: bool, now_unix: u64) -> Vec<u8> {
    let old = current.and_then(parse_state);
    let stamp = match old {
        Some(o) => now_unix.max(o.stamp + 2),
        None => now_unix,
    };
    let changed = (stamp + FILETIME_UNIX_DIFF) * 10_000_000;
    encode_state(&State { active, manual: true, stamp, changed })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEDULE_OFF: [u8; 38] = [
        0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, 0xae, 0x81, 0xd2, 0xa9, 0x06, 0x2a, 0x2b, 0x0e, 0x10, 0x43, 0x42, 0x01,
        0x00, 0xc6, 0x14, 0xe6, 0xfd, 0x92, 0xd6, 0xa9, 0x91, 0x81, 0xed, 0x01, 0x00, 0x00, 0x00, 0x00,
    ];
    const MANUAL_ON: [u8; 43] = [
        0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, 0xae, 0x81, 0xd2, 0xa9, 0x06, 0x2a, 0x2b, 0x0e, 0x15, 0x43, 0x42, 0x01,
        0x00, 0x10, 0x00, 0xd0, 0x0a, 0x02, 0xc6, 0x14, 0xe6, 0xfd, 0x92, 0xd6, 0xa9, 0x91, 0x81, 0xed, 0x01, 0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn vlq() {
        let mut v = Vec::new();
        write_vlq(&mut v, 1_697_939_630);
        assert_eq!(v, [0xae, 0x81, 0xd2, 0xa9, 0x06]);
        let mut i = 0;
        assert_eq!(read_vlq(&v, &mut i), Some(1_697_939_630));
        assert_eq!(i, 5);
        let mut v = Vec::new();
        write_vlq(&mut v, 0);
        assert_eq!(v, [0]);
    }

    #[test]
    fn parses_vectors() {
        let s = parse_state(&SCHEDULE_OFF).unwrap();
        assert!(!s.active && !s.manual);
        assert_eq!(s.stamp, 1_697_939_630);
        let s2 = parse_state(&MANUAL_ON).unwrap();
        assert!(s2.active && s2.manual);
        assert_eq!(s2.changed, s.changed);
        assert!(parse_state(&SCHEDULE_OFF[..20]).is_none());
        assert!(parse_state(&[]).is_none());
    }

    #[test]
    fn encodes_vectors() {
        assert_eq!(encode_state(&parse_state(&SCHEDULE_OFF).unwrap()), SCHEDULE_OFF);
        assert_eq!(encode_state(&parse_state(&MANUAL_ON).unwrap()), MANUAL_ON);
    }

    #[test]
    fn toggles_with_a_later_stamp() {
        let on = toggled(Some(&SCHEDULE_OFF), true, 0);
        let s = parse_state(&on).unwrap();
        assert!(s.active && s.manual);
        assert_eq!(s.stamp, 1_697_939_632);
        let off = toggled(Some(&on), false, 1_800_000_000);
        let s = parse_state(&off).unwrap();
        assert!(!s.active);
        assert_eq!(s.stamp, 1_800_000_000);
        assert_eq!(s.changed, (1_800_000_000 + FILETIME_UNIX_DIFF) * 10_000_000);
        assert!(parse_state(&toggled(None, true, 5)).unwrap().active);
    }
}
