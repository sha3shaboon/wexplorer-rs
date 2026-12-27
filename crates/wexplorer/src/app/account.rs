//! The signed-in user's picture and account line for Start's footer. Read
//! once, off the UI thread: Start shows initials until the picture is in.

use std::sync::OnceLock;
use wex_core::i18n::tr;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use wex_win::gfx::{decode_image, DecodeFit, DecodedImage};

use super::reg;

pub struct Account {
    /// Square, cut round (transparent corners), premultiplied BGRA.
    pub picture: Option<DecodedImage>,
    /// The Microsoft account's e-mail address, or "Local account".
    pub subtitle: String,
}

static ACCOUNT: OnceLock<Account> = OnceLock::new();

/// Start reading the account in the background (`px`: picture size wanted).
pub fn load_in_background(px: u32) {
    if ACCOUNT.get().is_some() {
        return;
    }
    let _ = std::thread::Builder::new().name("account".into()).spawn(move || {
        let _ = ACCOUNT.set(read(px));
    });
}

pub fn get() -> Option<&'static Account> {
    ACCOUNT.get()
}

fn read(px: u32) -> Account {
    let picture = user_sid().and_then(|sid| picture_path(&sid)).and_then(|p| round_picture(&p, px));
    Account { picture, subtitle: microsoft_account().unwrap_or_else(|| tr("Local account").into()) }
}

/// The account picture Settings stores for this user (sizes near Start's first).
fn picture_path(sid: &str) -> Option<String> {
    let key = reg::open(HKEY_LOCAL_MACHINE, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{sid}"), KEY_READ)?;
    ["Image192", "Image240", "Image96", "Image448"].iter().filter_map(|n| key.string(n)).find(|p| std::path::Path::new(p).is_file())
}

/// A signed-in Microsoft account's address, as Settings shows it.
fn microsoft_account() -> Option<String> {
    let key = reg::open(HKEY_CURRENT_USER, r"Software\Microsoft\IdentityCRL\UserExtendedProperties", KEY_READ)?;
    key.subkeys().into_iter().find(|k| k.contains('@'))
}

fn user_sid() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        let ok = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len).is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = windows::core::PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).ok()?;
        let out = s.to_string().ok();
        let _ = windows::Win32::Foundation::LocalFree(Some(HLOCAL(s.0.cast())));
        out
    }
}

/// Decode the picture, crop it square and cut it round.
fn round_picture(path: &str, px: u32) -> Option<DecodedImage> {
    let img = decode_image(path, DecodeFit::Cover(px, px)).ok()?;
    let size = img.width.min(img.height);
    if size == 0 {
        return None;
    }
    let (x0, y0) = ((img.width - size) / 2, (img.height - size) / 2);
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let a = wex_core::geom::disc_coverage(x, y, size);
            let src = ((y0 + y) * img.stride + (x0 + x) * 4) as usize;
            let dst = ((y * size + x) * 4) as usize;
            for c in 0..4 {
                // Premultiplied: every channel scales with the coverage.
                pixels[dst + c] = (img.pixels[src + c] as f32 * a).round() as u8;
            }
        }
    }
    Some(DecodedImage { width: size, height: size, stride: size * 4, pixels, source_size: img.source_size })
}
