//! Minimal registry access.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

use wex_win::util::{from_wide, wide};

pub struct Key(pub HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Value {
    pub name: String,
    pub kind: REG_VALUE_TYPE,
    pub data: Vec<u8>,
}

impl Value {
    /// REG_SZ / REG_EXPAND_SZ data as a string (`%VARS%` not expanded).
    pub fn string(&self) -> Option<String> {
        if self.kind != REG_SZ && self.kind != REG_EXPAND_SZ {
            return None;
        }
        let units: Vec<u16> = self.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(from_wide(&units))
    }
}

pub fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
    let p = wide(path);
    let mut h = HKEY::default();
    let r = unsafe { RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, access, &mut h) };
    (r == ERROR_SUCCESS).then_some(Key(h))
}

/// Delete a key and everything under it.
pub fn delete_tree(root: HKEY, path: &str) -> bool {
    let p = wide(path);
    unsafe { RegDeleteTreeW(root, PCWSTR(p.as_ptr())) == ERROR_SUCCESS }
}

/// Create (or open) a key. Returns the key and whether it was newly created.
pub fn create(root: HKEY, path: &str, volatile: bool) -> Option<(Key, bool)> {
    let p = wide(path);
    let mut h = HKEY::default();
    let mut disposition = REG_CREATE_KEY_DISPOSITION(0);
    let opts = if volatile { REG_OPTION_VOLATILE } else { REG_OPTION_NON_VOLATILE };
    let r = unsafe {
        RegCreateKeyExW(root, PCWSTR(p.as_ptr()), None, PCWSTR::null(), opts, KEY_READ | KEY_WRITE, None, &mut h, Some(&mut disposition))
    };
    (r == ERROR_SUCCESS).then(|| (Key(h), disposition == REG_CREATED_NEW_KEY))
}

impl Key {
    pub fn values(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for index in 0.. {
            let mut name = vec![0u16; 16384];
            let mut name_len = name.len() as u32;
            let mut kind = 0u32;
            let mut data = vec![0u8; 64 * 1024];
            let mut data_len = data.len() as u32;
            let r = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut kind),
                    Some(data.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };
            if r != ERROR_SUCCESS {
                break;
            }
            data.truncate(data_len as usize);
            out.push(Value { name: String::from_utf16_lossy(&name[..name_len as usize]), kind: REG_VALUE_TYPE(kind), data });
        }
        out
    }

    /// The names of the subkeys.
    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        for index in 0.. {
            let mut name = vec![0u16; 256];
            let mut name_len = name.len() as u32;
            let r = unsafe { RegEnumKeyExW(self.0, index, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, None, None) };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..name_len as usize]));
        }
        out
    }

    /// A string value (REG_SZ or REG_EXPAND_SZ, not expanded). `""` names the default value.
    pub fn string(&self, name: &str) -> Option<String> {
        let d = self.get(name)?;
        let w: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        Some(String::from_utf16_lossy(&w[..end]))
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let n = wide(name);
        let mut len = 0u32;
        unsafe {
            if RegQueryValueExW(self.0, PCWSTR(n.as_ptr()), None, None, None, Some(&mut len)) != ERROR_SUCCESS {
                return None;
            }
            let mut data = vec![0u8; len as usize];
            if RegQueryValueExW(self.0, PCWSTR(n.as_ptr()), None, None, Some(data.as_mut_ptr()), Some(&mut len)) != ERROR_SUCCESS {
                return None;
            }
            data.truncate(len as usize);
            Some(data)
        }
    }

    pub fn set_string(&self, name: &str, value: &str) -> bool {
        let n = wide(name);
        let v = wide(value);
        let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
        unsafe { RegSetValueExW(self.0, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes)) == ERROR_SUCCESS }
    }

    pub fn set_binary(&self, name: &str, value: &[u8]) -> bool {
        let n = wide(name);
        unsafe { RegSetValueExW(self.0, PCWSTR(n.as_ptr()), None, REG_BINARY, Some(value)) == ERROR_SUCCESS }
    }

    pub fn set_dword(&self, name: &str, value: u32) -> bool {
        let n = wide(name);
        unsafe { RegSetValueExW(self.0, PCWSTR(n.as_ptr()), None, REG_DWORD, Some(&value.to_le_bytes())) == ERROR_SUCCESS }
    }

    pub fn dword(&self, name: &str) -> Option<u32> {
        let d = self.get(name)?;
        Some(u32::from_le_bytes(d.get(..4)?.try_into().ok()?))
    }

    pub fn delete(&self, name: &str) -> bool {
        let n = wide(name);
        unsafe { RegDeleteValueW(self.0, PCWSTR(n.as_ptr())) == ERROR_SUCCESS }
    }
}
