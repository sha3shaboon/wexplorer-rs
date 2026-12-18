//! Registry access for setup.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;

use super::wide;

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub fn open(root: HKEY, path: &str) -> Option<Key> {
    let p = wide(path);
    let mut h = HKEY::default();
    let r = unsafe { RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY, &mut h) };
    if r == ERROR_SUCCESS {
        return Some(Key(h));
    }
    let r = unsafe { RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, KEY_READ | KEY_WOW64_64KEY, &mut h) };
    (r == ERROR_SUCCESS).then_some(Key(h))
}

pub fn create(root: HKEY, path: &str) -> Result<Key, String> {
    let p = wide(path);
    let mut h = HKEY::default();
    let r = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(p.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            None,
            &mut h,
            None,
        )
    };
    if r == ERROR_SUCCESS {
        Ok(Key(h))
    } else {
        Err(format!("cannot open {path} for writing (error {})", r.0))
    }
}

/// Delete a key and everything under it; a missing key is fine.
pub fn delete_tree(root: HKEY, path: &str) -> bool {
    let p = wide(path);
    let r = unsafe { RegDeleteTreeW(root, PCWSTR(p.as_ptr())) };
    if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
        return false;
    }
    let r = unsafe { RegDeleteKeyExW(root, PCWSTR(p.as_ptr()), KEY_WOW64_64KEY.0, None) };
    r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND
}

impl Key {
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

    /// A string value; `""` names the default value.
    pub fn string(&self, name: &str) -> Option<String> {
        let d = self.get(name)?;
        let w: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        Some(String::from_utf16_lossy(&w[..end]))
    }

    pub fn set_string(&self, name: &str, value: &str) -> Result<(), String> {
        let n = wide(name);
        let v = wide(value);
        let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
        let r = unsafe { RegSetValueExW(self.0, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes)) };
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("cannot set {name} (error {})", r.0))
        }
    }

    pub fn set_dword(&self, name: &str, value: u32) -> Result<(), String> {
        let n = wide(name);
        let r = unsafe { RegSetValueExW(self.0, PCWSTR(n.as_ptr()), None, REG_DWORD, Some(&value.to_le_bytes())) };
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("cannot set {name} (error {})", r.0))
        }
    }

    pub fn delete(&self, name: &str) -> bool {
        let n = wide(name);
        let r = unsafe { RegDeleteValueW(self.0, PCWSTR(n.as_ptr())) };
        r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND
    }
}
