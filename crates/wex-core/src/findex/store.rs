//! The index on disk, so a restart reads the journal from where it stopped
//! instead of listing every volume again.
//!
//! Little-endian: `WEXFIDX` and a version byte; the volume count and, for
//! each, its prefix, root key, serial, journal id and next change; then the
//! names: volume, key, parent key, folder flag and name.

use super::index::{Index, VolMeta};

const MAGIC: &[u8; 7] = b"WEXFIDX";
const VERSION: u8 = 1;

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u16).to_le_bytes());
    out.extend(s.as_bytes());
}

pub fn save(ix: &Index) -> Vec<u8> {
    let mut out = Vec::with_capacity(ix.len() * 40 + 64);
    out.extend(MAGIC);
    out.push(VERSION);
    out.extend((ix.volumes().len() as u32).to_le_bytes());
    for v in ix.volumes() {
        put_str(&mut out, &v.prefix);
        out.extend(v.root_key.to_le_bytes());
        out.extend(v.meta.serial.to_le_bytes());
        out.extend(v.meta.journal.to_le_bytes());
        out.extend(v.meta.usn.to_le_bytes());
    }
    let count_at = out.len();
    out.extend(0u32.to_le_bytes());
    let mut count = 0u32;
    ix.each(|vol, key, parent, dir, name| {
        out.extend(vol.to_le_bytes());
        out.extend(key.to_le_bytes());
        out.extend(parent.to_le_bytes());
        out.push(dir as u8);
        put_str(&mut out, name);
        count += 1;
    });
    out[count_at..count_at + 4].copy_from_slice(&count.to_le_bytes());
    out
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn str(&mut self) -> Option<&'a str> {
        let n = self.u16()? as usize;
        std::str::from_utf8(self.take(n)?).ok()
    }
}

/// The index saved by [`save`], or `None` if the bytes are not one.
pub fn load(bytes: &[u8]) -> Option<Index> {
    let mut r = Reader { b: bytes, at: 0 };
    if r.take(7)? != MAGIC || r.u8()? != VERSION {
        return None;
    }
    let mut ix = Index::new();
    let vols = r.u32()?;
    for _ in 0..vols {
        let prefix = r.str()?;
        let root = r.u64()?;
        let meta = VolMeta { serial: r.u64()?, journal: r.u64()?, usn: r.u64()? as i64 };
        let v = ix.add_volume(prefix, root);
        ix.set_meta(v, meta);
    }
    let count = r.u32()?;
    for _ in 0..count {
        let vol = r.u16()?;
        let key = r.u64()?;
        let parent = r.u64()?;
        let dir = r.u8()? != 0;
        let name = r.str()?;
        if vol as u32 >= vols {
            return None;
        }
        ix.upsert(vol, key, parent, name, dir);
    }
    (r.at == bytes.len()).then_some(ix)
}

#[cfg(test)]
mod tests {
    use super::super::query::parse;
    use super::*;

    #[test]
    fn round_trip() {
        let mut ix = Index::new();
        let c = ix.add_volume("C:", 5);
        ix.set_meta(c, VolMeta { serial: 0xABCD, journal: 42, usn: 123_456 });
        ix.upsert(c, 10, 5, "Users", true);
        ix.upsert(c, 11, 10, "Ünïcode file.txt", false);
        ix.upsert(c, 12, 10, "gone", false);
        ix.remove(c, 12);
        let d = ix.add_volume("D:", 5);
        ix.upsert(d, 10, 5, "Media", true);
        let bytes = save(&ix);
        let back = load(&bytes).unwrap();
        assert_eq!(back.len(), 3);
        assert_eq!(back.meta(c), ix.meta(c));
        let f = back.search(&parse("unicode"), None, 5);
        assert_eq!(back.path(f.hits[0].id).unwrap(), r"C:\Users\Ünïcode file.txt");
        assert_eq!(back.resolve(r"D:\Media"), back.find(1, 10));
        // Damaged or foreign bytes are refused.
        assert!(load(&bytes[..bytes.len() - 1]).is_none());
        assert!(load(b"nope").is_none());
        let mut bad = bytes.clone();
        bad[7] = 9;
        assert!(load(&bad).is_none());
    }
}
