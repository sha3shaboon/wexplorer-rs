//! Little-endian readers and writers for the fixed binary layouts that
//! other processes send the shell through `WM_COPYDATA`.

pub fn u32_at(b: &[u8], off: usize) -> u32 {
    b.get(off..off + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0)
}

pub fn i32_at(b: &[u8], off: usize) -> i32 {
    u32_at(b, off) as i32
}

pub fn u64_at(b: &[u8], off: usize) -> u64 {
    u32_at(b, off) as u64 | ((u32_at(b, off + 4) as u64) << 32)
}

pub fn bytes16_at(b: &[u8], off: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    if let Some(s) = b.get(off..off + 16) {
        out.copy_from_slice(s);
    }
    out
}

/// A NUL-terminated UTF-16 string stored in a fixed buffer of `chars` units.
/// Reads whatever part of the buffer is present.
pub fn wstr_at(b: &[u8], off: usize, chars: usize) -> String {
    let end = (off + chars * 2).min(b.len());
    let units: Vec<u16> =
        b.get(off..end).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units)
}

pub fn put_u32(b: &mut [u8], off: usize, v: u32) {
    if let Some(s) = b.get_mut(off..off + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

pub fn put_i32(b: &mut [u8], off: usize, v: i32) {
    put_u32(b, off, v as u32)
}

pub fn put_u64(b: &mut [u8], off: usize, v: u64) {
    put_u32(b, off, v as u32);
    put_u32(b, off + 4, (v >> 32) as u32);
}

/// Write `s` as UTF-16 into a fixed buffer of `chars` units, truncated and
/// always NUL-terminated.
pub fn put_wstr(b: &mut [u8], off: usize, chars: usize, s: &str) {
    let units: Vec<u16> = s.encode_utf16().take(chars.saturating_sub(1)).collect();
    for i in 0..chars {
        let u = units.get(i).copied().unwrap_or(0);
        if let Some(d) = b.get_mut(off + i * 2..off + i * 2 + 2) {
            d.copy_from_slice(&u.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut b = vec![0u8; 64];
        put_u32(&mut b, 0, 0xDEADBEEF);
        put_i32(&mut b, 4, -5);
        put_u64(&mut b, 8, 0x1122334455667788);
        put_wstr(&mut b, 16, 8, "héllo, world");
        assert_eq!(u32_at(&b, 0), 0xDEADBEEF);
        assert_eq!(i32_at(&b, 4), -5);
        assert_eq!(u64_at(&b, 8), 0x1122334455667788);
        assert_eq!(wstr_at(&b, 16, 8), "héllo, ", "truncated to fit with a NUL");
    }

    #[test]
    fn short_buffers_read_as_zero() {
        let b = [1u8, 2];
        assert_eq!(u32_at(&b, 0), 0);
        assert_eq!(wstr_at(&b, 0, 4), "\u{201}");
        assert_eq!(wstr_at(&b, 10, 4), "");
        assert_eq!(bytes16_at(&b, 0), [0; 16]);
    }
}
