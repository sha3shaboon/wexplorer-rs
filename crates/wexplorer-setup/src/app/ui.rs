//! The task dialogs setup shows when it is double-clicked.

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
        dwFlags: TDF_USE_COMMAND_LINKS | TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT,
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
    let now = install::installed();
    let elevated = is_elevated();
    let mut buttons = vec![
        (
            INSTALL_ALL,
            format!(
                "{} for everyone\nEvery account on this PC starts wexplorer in place of the Windows desktop and taskbar. Asks for administrator rights.",
                if now.machine_any() { "Update" } else { "Install" }
            ),
        ),
        (
            INSTALL_ME,
            format!(
                "{} for me only\nOnly your account changes; the others keep the Windows shell. No administrator rights needed.",
                if now.user.is_some() { "Update" } else { "Install" }
            ),
        ),
    ];
    if now.any() {
        buttons.push((UNINSTALL, "Uninstall\nGive the shell back to explorer.exe and remove wexplorer's files.".to_owned()));
    }
    unsafe {
        SHIELDED = [if elevated { 0 } else { INSTALL_ALL }, if !elevated && now.machine_any() { UNINSTALL } else { 0 }];
    }
    let content = format!(
        "{}\n\nThis setup: wexplorer {}. Files in use are replaced; the new version starts at the next sign-in.",
        now.describe(),
        plan::VERSION
    );
    let choice = show(&Dialog {
        title: "wexplorer setup",
        instruction: "wexplorer: a fast native shell for Windows 11",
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
        INSTALL_ALL => (install(Scope::Machine, true, &mut out), "wexplorer is installed for everyone"),
        INSTALL_ME => (install(Scope::User, true, &mut out), "wexplorer is installed for your account"),
        UNINSTALL => (super::uninstall(&mut out), "wexplorer is removed"),
        _ => return 0,
    };
    match result {
        Ok(()) => {
            let pressed = show(&Dialog {
                title: "wexplorer setup",
                instruction: done,
                content: &out.text(),
                buttons: vec![(SIGN_OUT, "Sign out now\nSave your work first. The change takes effect when you sign back in.".to_owned())],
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
            message("wexplorer setup did not finish", &text, true);
            if text.contains("declined") {
                super::EXIT_DECLINED
            } else {
                1
            }
        }
    }
}
