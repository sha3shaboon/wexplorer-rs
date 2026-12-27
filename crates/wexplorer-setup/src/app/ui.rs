//! The task dialogs setup shows when it is double-clicked.

use wex_core::i18n::{tr, tr_fmt};
use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

use super::{install, is_elevated, wide, Out, Scope};
use crate::plan;

const INSTALL_ALL: i32 = 101;
const INSTALL_ME: i32 = 102;
const UNINSTALL: i32 = 103;
const SIGN_OUT: i32 = 201;

/// Button ids that get the administrator shield, read by the callback.
static mut SHIELDED: [i32; 2] = [0, 0];

unsafe extern "system" fn callback(hwnd: HWND, msg: u32, _w: WPARAM, _l: LPARAM, _data: isize) -> HRESULT {
    if msg == TDN_CREATED.0 as u32 {
        let shielded = unsafe { *std::ptr::addr_of!(SHIELDED) };
        for id in shielded.into_iter().filter(|&id| id != 0) {
            unsafe {
                SendMessageW(hwnd, TDM_SET_BUTTON_ELEVATION_REQUIRED_STATE.0 as u32, Some(WPARAM(id as usize)), Some(LPARAM(1)));
            }
        }
    }
    S_OK
}

struct Dialog<'a> {
    title: &'a str,
    instruction: &'a str,
    content: &'a str,
    /// (id, "Title\nexplanation") command links.
    buttons: Vec<(i32, String)>,
    icon: PCWSTR,
    close_text: bool,
}

fn show(d: &Dialog) -> i32 {
    let title = wide(d.title);
    let instruction = wide(d.instruction);
    let content = wide(d.content);
    let texts: Vec<Vec<u16>> = d.buttons.iter().map(|(_, t)| wide(t)).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> =
        d.buttons.iter().zip(&texts).map(|((id, _), t)| TASKDIALOG_BUTTON { nButtonID: *id, pszButtonText: PCWSTR(t.as_ptr()) }).collect();
    let mut cfg = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_USE_COMMAND_LINKS
            | TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_SIZE_TO_CONTENT
            | if wex_core::i18n::lang().rtl() { TDF_RTL_LAYOUT } else { Default::default() },
        dwCommonButtons: if d.close_text { TDCBF_CLOSE_BUTTON } else { TDCBF_CANCEL_BUTTON },
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(instruction.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        pfCallback: Some(callback),
        ..Default::default()
    };
    cfg.Anonymous1.pszMainIcon = d.icon;
    let mut pressed = 0i32;
    match unsafe { TaskDialogIndirect(&cfg, Some(&mut pressed), None, None) } {
        Ok(()) => pressed,
        Err(_) => 0,
    }
}

/// A plain message (usage, results from the command line).
pub fn message(title: &str, text: &str, error: bool) {
    show(&Dialog {
        title,
        instruction: title,
        content: text,
        buttons: Vec::new(),
        icon: if error { TD_ERROR_ICON } else { TD_INFORMATION_ICON },
        close_text: true,
    });
}

/// The double-click flow: choose, do it, show what happened.
pub fn run() -> u32 {
    apply_language();
    let now = install::installed();
    let elevated = is_elevated();
    let mut buttons = vec![
        (
            INSTALL_ALL,
            if now.machine_any() {
                tr("Update for everyone\nEvery account on this PC starts wexplorer in place of the Windows desktop and taskbar. Asks for administrator rights.")
            } else {
                tr("Install for everyone\nEvery account on this PC starts wexplorer in place of the Windows desktop and taskbar. Asks for administrator rights.")
            }
            .to_owned(),
        ),
        (
            INSTALL_ME,
            if now.user.is_some() {
                tr("Update for me only\nOnly your account changes; the others keep the Windows shell. No administrator rights needed.")
            } else {
                tr("Install for me only\nOnly your account changes; the others keep the Windows shell. No administrator rights needed.")
            }
            .to_owned(),
        ),
    ];
    if now.any() {
        buttons.push((UNINSTALL, tr("Uninstall\nGive the shell back to explorer.exe and remove wexplorer's files.").to_owned()));
    }
    unsafe {
        SHIELDED = [if elevated { 0 } else { INSTALL_ALL }, if !elevated && now.machine_any() { UNINSTALL } else { 0 }];
    }
    let content = format!(
        "{}\n\n{}",
        now.describe(),
        tr_fmt(
            "This setup: wexplorer {version}. Files in use are replaced; the new version starts at the next sign-in.",
            &[("version", &plan::VERSION)]
        )
    );
    let choice = show(&Dialog {
        title: tr("wexplorer setup"),
        instruction: tr("wexplorer: a fast native shell for Windows 11"),
        content: &content,
        buttons,
        icon: TD_SHIELD_ICON,
        close_text: false,
    });
    unsafe {
        SHIELDED = [0, 0];
    }
    let mut out = Out::new(false);
    let (result, done) = match choice {
        INSTALL_ALL => (install(Scope::Machine, true, &mut out), tr("wexplorer is installed for everyone")),
        INSTALL_ME => (install(Scope::User, true, &mut out), tr("wexplorer is installed for your account")),
        UNINSTALL => (super::uninstall(&mut out), tr("wexplorer is removed")),
        _ => return 0,
    };
    match result {
        Ok(()) => {
            let pressed = show(&Dialog {
                title: tr("wexplorer setup"),
                instruction: done,
                content: &out.text(),
                buttons: vec![(
                    SIGN_OUT,
                    tr("Sign out now\nSave your work first. The change takes effect when you sign back in.").to_owned(),
                )],
                icon: TD_INFORMATION_ICON,
                close_text: true,
            });
            if pressed == SIGN_OUT {
                super::sign_out();
            }
            0
        }
        Err(e) => {
            let text = if out.text().is_empty() { e } else { format!("{e}\n\n{}", out.text()) };
            message(tr("wexplorer setup did not finish"), &text, true);
            if text.contains("declined") {
                super::EXIT_DECLINED
            } else {
                1
            }
        }
    }
}

/// The dialog follows Windows' display language (`WEX_LANG` wins, for
/// tests). Only the dialog: the command line and the step log stay English
/// for scripts.
fn apply_language() {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let mut langs = Vec::new();
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_ok() && len > 0 {
            let mut buf = vec![0u16; len as usize];
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_ok() {
                langs = buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect();
            }
        }
    }
    let forced = std::env::var("WEX_LANG").ok().filter(|s| !s.trim().is_empty());
    wex_core::i18n::set_lang(wex_core::i18n::Lang::resolve(forced.as_deref().unwrap_or("auto"), &langs));
}
