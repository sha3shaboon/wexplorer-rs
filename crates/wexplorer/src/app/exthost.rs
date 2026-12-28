//! Other apps' context-menu entries (`IContextMenu` shell extensions), run
//! in a separate host process: `wexplorer.exe --exthost`.
//!
//! The shell asks the host for a menu and waits at most
//! `extension_timeout_ms`; a slow host means the menu opens with the
//! built-in entries only, a crashed host is started again. Either way the
//! shell itself never runs third-party code for menus. Protocol:
//! [`wex_core::exthost`].

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};
use wex_core::i18n::tr;

use windows::core::{Interface, PCSTR, PCWSTR, PSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::exthost::{decode_reply, decode_request, encode_reply, encode_request, Node, Reply, Request, Target};
use wex_core::menu::{strip_mnemonic, tidy, MenuItem};
use wex_win::util::wide;
use wex_win::window::{self, ClassSpec, CreateSpec};

use super::deskicons::cmd;
use super::log;
use super::popup::{AnchorKind, Purpose};
use super::shell::{Shell, TIMER_EXTMENU, TIMER_EXTMENU_SOON};
use super::shellitem::{item_array, item_from_parsing_name};

/// Posted to the controller: a reply from the host (`lp` = `Box<Reply>`), or
/// with `lp` = 0 the host process with id `wp` ended.
pub const WM_WEX_EXTHOST: u32 = WM_APP + 16;

/// Menu ids of host entries start here.
pub const EXT_BASE: u32 = 10_000;

/// Host verbs the shell does itself (its own clipboard, rename box and file operations).
const INTERCEPT: &[(&str, u32)] = &[
    ("open", cmd::OPEN),
    ("explore", cmd::OPEN),
    ("opennewwindow", super::fm::cmd::OPEN_NEW_WINDOW),
    ("opennewtab", super::fm::cmd::OPEN_NEW_TAB),
    ("cut", cmd::CUT),
    ("copy", cmd::COPY),
    ("paste", cmd::PASTE),
    ("delete", cmd::DELETE),
    ("rename", cmd::RENAME),
    ("newfolder", cmd::NEW_FOLDER),
    ("properties", cmd::PROPERTIES),
];
/// Host entries that make no sense here (undo belongs to the process that did the work).
const DROP_VERBS: &[&str] = &["undo", "redo"];
/// Background entries the shell already has.
const DROP_LABELS: &[&str] = &["view", "sort by", "group by", "refresh", "display settings", "personalize", "customize this folder..."];

pub struct ExtHost {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    pub pid: u32,
    next_req: u64,
    pub starts: u32,
    restarts_recent: Vec<Instant>,
    pub timeouts: u32,
    pub last_menu_ms: Option<f64>,
    /// When the host first missed a deadline without answering since.
    stalled_since: Option<Instant>,
    /// Hosts replaced because they stopped answering.
    pub replaced: u32,
}

/// A host that has answered nothing for this long is replaced.
const STALL_LIMIT: Duration = Duration::from_secs(5);

impl Default for ExtHost {
    fn default() -> Self {
        Self {
            child: None,
            stdin: None,
            pid: 0,
            next_req: 1,
            starts: 0,
            restarts_recent: Vec::new(),
            timeouts: 0,
            last_menu_ms: None,
            stalled_since: None,
            replaced: 0,
        }
    }
}

impl Drop for ExtHost {
    fn drop(&mut self) {
        // Closing stdin tells the host to exit once its dialogs are closed.
        self.stdin = None;
    }
}

impl ExtHost {
    pub fn alive(&mut self) -> bool {
        match &mut self.child {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// The host ended: let `ensure` start a new one.
    pub fn forget(&mut self) {
        self.child = None;
        self.stdin = None;
        self.stalled_since = None;
    }

    /// A request went unanswered past its deadline.
    pub fn missed_deadline(&mut self) {
        self.timeouts += 1;
        self.stalled_since.get_or_insert_with(Instant::now);
    }

    /// The host answered something: it is not stuck.
    pub fn answered(&mut self) {
        self.stalled_since = None;
    }

    /// Start the host (if it is not running). Replies go to `notify`.
    pub fn ensure(&mut self, notify: HWND) -> bool {
        if self.alive() {
            return true;
        }
        self.child = None;
        self.stdin = None;
        // Crashing over and over: give up for a while rather than spin.
        self.restarts_recent.retain(|t| t.elapsed().as_secs() < 60);
        if self.restarts_recent.len() >= 5 {
            return false;
        }
        self.restarts_recent.push(Instant::now());
        let Ok(exe) = std::env::current_exe() else { return false };
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let spawned = Command::new(exe)
            .arg("--exthost")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                log::warn(&format!("cannot start the context-menu host: {e}"));
                return false;
            }
        };
        let pid = child.id();
        let target = notify.0 as isize;
        if let Some(out) = child.stdout.take() {
            log::spawn("exthost", move || {
                for line in BufReader::new(out).lines() {
                    let Ok(line) = line else { break };
                    let Some(reply) = decode_reply(&line) else { continue };
                    let raw = Box::into_raw(Box::new(reply));
                    unsafe {
                        if PostMessageW(Some(HWND(target as *mut _)), WM_WEX_EXTHOST, WPARAM(pid as usize), LPARAM(raw as isize)).is_err() {
                            drop(Box::from_raw(raw));
                        }
                    }
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_EXTHOST, WPARAM(pid as usize), LPARAM(0));
                }
            });
        }
        if let Some(err) = child.stderr.take() {
            log::spawn("exthost", move || {
                for line in BufReader::new(err).lines().map_while(|l| l.ok()) {
                    log::info(&format!("exthost {pid}: {line}"));
                }
            });
        }
        self.stdin = child.stdin.take();
        self.child = Some(child);
        self.pid = pid;
        self.starts += 1;
        log::info(&format!("context-menu host started (pid {pid})"));
        true
    }

    fn send(&mut self, notify: HWND, r: &Request) -> bool {
        for _ in 0..2 {
            if !self.ensure(notify) {
                return false;
            }
            let line = encode_request(r) + "\n";
            let ok = self.stdin.as_mut().is_some_and(|s| s.write_all(line.as_bytes()).and_then(|_| s.flush()).is_ok());
            if ok {
                return true;
            }
            // Broken pipe: the host died. Start it again and retry once.
            self.child = None;
        }
        false
    }

    /// Stop the host now (self-test cleanup).
    pub fn stop(&mut self) {
        self.stdin = None;
        self.stalled_since = None;
        // Its end is then not taken for a crash (which would start it again).
        self.pid = 0;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn next_id(&mut self) -> u64 {
        self.next_req += 1;
        self.next_req
    }

    pub fn request_menu(&mut self, notify: HWND, target: Target) -> Option<u64> {
        if self.stalled_since.is_some_and(|t| t.elapsed() > STALL_LIMIT) {
            log::warn(&format!(
                "context-menu host {} has not answered for {:.1} s; starting a new one",
                self.pid,
                self.stalled_since.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0)
            ));
            self.stop();
            self.replaced += 1;
        }
        let req = self.next_id();
        self.send(notify, &Request::Menu { req, target }).then_some(req)
    }

    pub fn invoke(&mut self, notify: HWND, req: u64, id: u32, at: (i32, i32)) -> bool {
        self.allow_foreground();
        self.send(notify, &Request::Invoke { req, id, x: at.0, y: at.1 })
    }

    pub fn verb(&mut self, notify: HWND, verb: &str, items: Vec<String>) -> bool {
        let req = self.next_id();
        self.allow_foreground();
        self.send(notify, &Request::Verb { req, verb: verb.into(), items })
    }

    /// Self-test: make the host hang or crash.
    pub fn test_request(&mut self, notify: HWND, r: Request) -> bool {
        self.send(notify, &r)
    }

    /// Dialogs the host opens may come to the front (we have the foreground now).
    fn allow_foreground(&self) {
        if self.pid != 0 {
            unsafe {
                let _ = AllowSetForegroundWindow(self.pid);
            }
        }
    }
}

/// A context menu waiting for the host's entries.
pub struct PendingMenu {
    pub req: u64,
    pub purpose: Purpose,
    pub builtin: Vec<MenuItem>,
    pub at: (i32, i32),
    pub asked: Instant,
    /// The menu window already showing the built-in entries while the host
    /// is still busy; its answer is then merged into that menu.
    pub shown: Option<HWND>,
}

/// How long a right-click waits for the host before the menu opens with
/// the built-in entries (the host's join it when they come).
const SHOW_BUILTIN_AFTER_MS: u32 = 40;

/// The host entries of the menu on screen.
pub struct OpenExtMenu {
    pub req: u64,
    pub at: (i32, i32),
}

/// Host entries as menu items: shell-handled verbs get the shell's ids.
fn host_items(nodes: &[Node], background: bool) -> Vec<MenuItem> {
    let items = nodes
        .iter()
        .filter_map(|n| match n {
            Node::Item { id, label, verb, enabled, checked } => {
                let verb = verb.to_ascii_lowercase();
                let plain = strip_mnemonic(label).0.trim().to_lowercase();
                if label.trim().is_empty() || DROP_VERBS.contains(&verb.as_str()) || (background && DROP_LABELS.contains(&plain.as_str())) {
                    return None;
                }
                let own = INTERCEPT.iter().find(|(v, _)| *v == verb).map(|(_, id)| *id);
                // The background already has the shell's own Paste.
                if background && own == Some(cmd::PASTE) {
                    return None;
                }
                Some(MenuItem::action(own.unwrap_or(EXT_BASE + id), label.clone()).enabled(*enabled).checked(*checked))
            }
            Node::Sub { label, enabled, children } => {
                let plain = strip_mnemonic(label).0.trim().to_lowercase();
                if background && DROP_LABELS.contains(&plain.as_str()) {
                    return None;
                }
                Some(MenuItem::submenu(label.clone(), host_items(children, false)).enabled(*enabled))
            }
            Node::Separator => Some(MenuItem::Separator),
        })
        .collect();
    tidy(items)
}

fn has_new_submenu(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| matches!(n, Node::Sub { label, .. } if strip_mnemonic(label).0.trim().eq_ignore_ascii_case("new")))
}

/// The menu to show: built-in entries merged with the host's (`None`: the host did not answer).
pub fn merge(purpose: &Purpose, builtin: Vec<MenuItem>, nodes: Option<&[Node]>) -> Vec<MenuItem> {
    let background = matches!(purpose, Purpose::DeskBackground | Purpose::FolderBackground(..));
    if !background {
        return match nodes {
            Some(n) if !n.is_empty() => host_items(n, false),
            _ => builtin,
        };
    }
    // Background: host entries go after Paste.
    let at = builtin.iter().position(|m| m.id() == Some(cmd::PASTE)).map(|i| i + 1).unwrap_or(builtin.len());
    let mut extra = nodes.map(|n| host_items(n, true)).unwrap_or_default();
    if !nodes.is_some_and(has_new_submenu) {
        extra.insert(0, MenuItem::submenu(tr("Ne&w"), vec![MenuItem::action(cmd::NEW_FOLDER, tr("&Folder"))]));
    }
    let mut out = builtin;
    out.splice(at..at, std::iter::once(MenuItem::Separator).chain(extra));
    tidy(out)
}

impl Shell {
    /// Open a context menu, with the host's entries for `target` if they come in time.
    pub fn open_context_menu(&mut self, purpose: Purpose, builtin: Vec<MenuItem>, target: Option<Target>, at: (i32, i32)) {
        self.close_menu();
        self.ext_pending = None;
        if let (true, Some(target)) = (self.cfg.shell.shell_extensions, target) {
            let notify = self.controller;
            if let Some(req) = self.ext.request_menu(notify, target) {
                self.ext_pending = Some(PendingMenu { req, purpose, builtin, at, asked: Instant::now(), shown: None });
                unsafe {
                    SetTimer(Some(self.controller), TIMER_EXTMENU, self.cfg.shell.extension_timeout_ms as u32, None);
                    SetTimer(Some(self.controller), TIMER_EXTMENU_SOON, SHOW_BUILTIN_AFTER_MS, None);
                }
                return;
            }
        }
        self.ext_menu = None;
        let items = merge(&purpose, builtin, None);
        self.show_menu(purpose, items, at, AnchorKind::AtPoint);
    }

    /// The host is taking a while: open the menu with the built-in entries
    /// now, so a right-click is answered at once.
    pub fn ext_soon(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_EXTMENU_SOON);
        }
        let Some(p) = &self.ext_pending else { return };
        if p.shown.is_some() {
            return;
        }
        let (purpose, items, at) = (p.purpose.clone(), merge(&p.purpose, p.builtin.clone(), None), p.at);
        self.ext_menu = None;
        self.show_menu(purpose, items, at, AnchorKind::AtPoint);
        let hwnd = self.menu_hwnd();
        if let Some(p) = &mut self.ext_pending {
            p.shown = hwnd;
        }
    }

    /// Show the pending menu now, with whatever the host sent.
    fn finish_pending_menu(&mut self, nodes: Option<Vec<Node>>) {
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_EXTMENU);
            let _ = KillTimer(Some(self.controller), TIMER_EXTMENU_SOON);
        }
        let Some(p) = self.ext_pending.take() else { return };
        match p.shown {
            // Already on screen with the built-in entries: add the host's
            // if that menu is still open, else they are not wanted now.
            Some(hwnd) => {
                if let (Some(nodes), true) = (nodes, self.menu_hwnd() == Some(hwnd)) {
                    let items = merge(&p.purpose, p.builtin, Some(&nodes));
                    self.ext_menu = Some(OpenExtMenu { req: p.req, at: p.at });
                    self.refill_menu(items, p.at);
                }
            }
            None => {
                let items = merge(&p.purpose, p.builtin, nodes.as_deref());
                self.ext_menu = nodes.is_some().then_some(OpenExtMenu { req: p.req, at: p.at });
                self.show_menu(p.purpose, items, p.at, AnchorKind::AtPoint);
            }
        }
    }

    pub fn ext_timer(&mut self) {
        if let Some(p) = &self.ext_pending {
            self.ext.missed_deadline();
            log::warn(&format!("context-menu host did not answer in {} ms; showing the built-in entries", p.asked.elapsed().as_millis()));
        }
        self.finish_pending_menu(None);
    }

    pub fn ext_message(&mut self, wp: WPARAM, lp: LPARAM) {
        if lp.0 == 0 {
            let pid = wp.0 as u32;
            log::warn(&format!("context-menu host {pid} ended"));
            if pid == self.ext.pid {
                // Its output closed: it is gone even if the process has not
                // quite finished exiting yet.
                self.ext.forget();
                // Do not wait for the timeout of a menu it will never send.
                if self.ext_pending.is_some() {
                    self.finish_pending_menu(None);
                }
                if self.cfg.shell.shell_extensions && self.desk.is_some() {
                    let notify = self.controller;
                    self.ext.ensure(notify);
                }
            }
            return;
        }
        let reply = unsafe { Box::from_raw(lp.0 as *mut Reply) };
        if wp.0 as u32 == self.ext.pid {
            self.ext.answered();
        }
        match *reply {
            Reply::Ready { pid } => log::info(&format!("context-menu host {pid} ready")),
            Reply::Menu { req, ms, nodes, error } => {
                if let Some(e) = &error {
                    log::warn(&format!("context menu {req}: {e}"));
                }
                if self.ext_pending.as_ref().is_some_and(|p| p.req == req) {
                    self.ext.last_menu_ms = Some(ms as f64);
                    self.finish_pending_menu(if error.is_some() { None } else { Some(nodes) });
                } else {
                    log::info(&format!("context menu {req} came too late ({ms} ms); ignored"));
                }
            }
            Reply::Invoked { req, id, error } => {
                match error {
                    Some(e) => log::warn(&format!("context menu {req} command {id} failed: {e}")),
                    None => log::info(&format!("context menu {req} command {id} done")),
                }
                // Whatever it did may have changed the desktop.
                self.desk_rescan();
            }
        }
    }

    /// A host entry was chosen.
    pub fn ext_command(&mut self, id: u32) {
        let Some(m) = &self.ext_menu else { return };
        let (req, at) = (m.req, m.at);
        let notify = self.controller;
        if !self.ext.invoke(notify, req, id - EXT_BASE, at) {
            log::warn("context-menu host is not running; command dropped");
        }
    }

    /// The Properties window of items (in the host, or here if it is off).
    /// Properties: our sheet for files, folders and drives; Windows' own
    /// dialog for anything else (and from the sheet's More button).
    pub fn show_properties(&mut self, keys: Vec<String>) {
        if super::props::ours(&keys) && self.open_props(keys.clone()).is_some() {
            return;
        }
        self.classic_properties(keys);
    }

    /// Windows' own Properties dialog, with every tab.
    pub fn classic_properties(&mut self, keys: Vec<String>) {
        let notify = self.controller;
        if self.cfg.shell.shell_extensions && self.ext.verb(notify, "properties", keys.clone()) {
            return;
        }
        if let Some(k) = keys.first() {
            let w = wide(k);
            let kind = if k.starts_with("::") { SHOP_VOLUMEGUID } else { SHOP_FILEPATH };
            unsafe {
                let _ = SHObjectProperties(None, kind, PCWSTR(w.as_ptr()), PCWSTR::null());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The host process.

const ID_FIRST: u32 = 1;
const ID_LAST: u32 = 0x7FFF;
const WM_HOST_REQUEST: u32 = WM_APP + 1;
const WM_HOST_EOF: u32 = WM_APP + 2;
const TIMER_IDLE: usize = 1;
const CMIC_MASK_UNICODE: u32 = 0x0000_4000;
const CMIC_MASK_ASYNCOK: u32 = 0x0010_0000;

struct HostMenu {
    menu: IContextMenu,
    hmenu: HMENU,
}

impl Drop for HostMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.hmenu);
        }
    }
}

struct Host {
    hwnd: HWND,
    menus: HashMap<u64, HostMenu>,
    order: Vec<u64>,
    stdin_closed: bool,
}

thread_local! {
    static HOST: std::cell::RefCell<Option<Host>> = const { std::cell::RefCell::new(None) };
}

fn reply(r: &Reply) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", encode_reply(r));
    let _ = out.flush();
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOST_REQUEST => {
            let req = unsafe { Box::from_raw(lp.0 as *mut Request) };
            handle(*req);
            LRESULT(0)
        }
        WM_HOST_EOF => {
            HOST.with(|h| {
                if let Some(h) = h.borrow_mut().as_mut() {
                    h.stdin_closed = true;
                }
            });
            // Stay while a dialog we opened (Properties...) is still up.
            unsafe { SetTimer(Some(hwnd), TIMER_IDLE, 1000, None) };
            exit_if_idle();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_IDLE => {
            exit_if_idle();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Any visible dialog-like window of this process other than the host window.
fn has_open_windows(host: HWND) -> bool {
    struct Ctx {
        pid: u32,
        host: HWND,
        found: bool,
    }
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let ctx = unsafe { &mut *(lp.0 as *mut Ctx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        // Dialogs and property sheets have a caption; helper windows do not.
        let captioned = unsafe { GetWindowLongW(h, GWL_STYLE) } as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        if pid == ctx.pid && h != ctx.host && captioned && unsafe { IsWindowVisible(h) }.as_bool() {
            ctx.found = true;
            return false.into();
        }
        true.into()
    }
    let mut ctx = Ctx { pid: std::process::id(), host, found: false };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.found
}

fn exit_if_idle() {
    let quit = HOST.with(|h| h.borrow().as_ref().is_some_and(|h| h.stdin_closed && !has_open_windows(h.hwnd)));
    if quit {
        unsafe { PostQuitMessage(0) };
    }
}

/// The context menu object for a target.
unsafe fn context_menu(owner: HWND, target: &Target) -> windows::core::Result<IContextMenu> {
    unsafe {
        match target {
            Target::Items(keys) => item_array(keys)?.BindToHandler(None, &BHID_SFUIObject),
            Target::Background(folder) => {
                let sf: IShellFolder = if folder.eq_ignore_ascii_case("desktop") {
                    SHGetDesktopFolder()?
                } else {
                    item_from_parsing_name(folder)?.BindToHandler(None, &BHID_SFObject)?
                };
                sf.CreateViewObject(owner)
            }
        }
    }
}

unsafe fn verb_of(cm: &IContextMenu, id: u32) -> String {
    let mut buf = [0u16; 128];
    unsafe {
        if cm.GetCommandString(id as usize, GCS_VERBW, None, PSTR(buf.as_mut_ptr() as *mut u8), buf.len() as u32).is_ok() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            return String::from_utf16_lossy(&buf[..n]);
        }
    }
    String::new()
}

/// Read a built menu into nodes. Submenus that fill themselves on demand
/// ("New", "Send to") are asked to do so first.
unsafe fn walk(hmenu: HMENU, cm: &IContextMenu, depth: u32) -> Vec<Node> {
    let mut out = Vec::new();
    let n = unsafe { GetMenuItemCount(Some(hmenu)) };
    for i in 0..n.max(0) {
        let mut buf = [0u16; 260];
        let mut mii = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING,
            dwTypeData: PWSTR(buf.as_mut_ptr()),
            cch: (buf.len() - 1) as u32,
            ..Default::default()
        };
        if unsafe { GetMenuItemInfoW(hmenu, i as u32, true, &mut mii) }.is_err() {
            continue;
        }
        if mii.fType.0 & MFT_SEPARATOR.0 != 0 {
            out.push(Node::Separator);
            continue;
        }
        let label = String::from_utf16_lossy(&buf[..(mii.cch as usize).min(buf.len())]);
        let enabled = mii.fState.0 & (MFS_DISABLED.0 | MFS_GRAYED.0) == 0;
        let checked = mii.fState.0 & MFS_CHECKED.0 != 0;
        if !mii.hSubMenu.is_invalid() {
            if depth < 4 {
                unsafe {
                    let (w, l) = (WPARAM(mii.hSubMenu.0 as usize), LPARAM(i as isize));
                    if let Ok(cm3) = cm.cast::<IContextMenu3>() {
                        let mut r = LRESULT(0);
                        let _ = cm3.HandleMenuMsg2(WM_INITMENUPOPUP, w, l, Some(&mut r));
                    } else if let Ok(cm2) = cm.cast::<IContextMenu2>() {
                        let _ = cm2.HandleMenuMsg(WM_INITMENUPOPUP, w, l);
                    }
                }
            }
            let children = if depth < 4 { unsafe { walk(mii.hSubMenu, cm, depth + 1) } } else { Vec::new() };
            out.push(Node::Sub { label, enabled, children });
        } else if (ID_FIRST..=ID_LAST).contains(&mii.wID) {
            let id = mii.wID - ID_FIRST;
            let verb = unsafe { verb_of(cm, id) };
            out.push(Node::Item { id, label, verb, enabled, checked });
        }
    }
    out
}

fn handle(req: Request) {
    let hwnd = HOST.with(|h| h.borrow().as_ref().map(|h| h.hwnd)).unwrap_or_default();
    match req {
        Request::Menu { req, target } => {
            let t0 = Instant::now();
            let result = unsafe {
                (|| -> windows::core::Result<(Vec<Node>, HostMenu)> {
                    let menu = context_menu(hwnd, &target)?;
                    let hmenu = CreatePopupMenu()?;
                    let host_menu = HostMenu { menu, hmenu };
                    let flags = CMF_NORMAL | if matches!(target, Target::Items(_)) { CMF_CANRENAME } else { 0 };
                    host_menu.menu.QueryContextMenu(hmenu, 0, ID_FIRST, ID_LAST, flags).ok()?;
                    let nodes = walk(hmenu, &host_menu.menu, 0);
                    Ok((nodes, host_menu))
                })()
            };
            let ms = t0.elapsed().as_millis() as u32;
            match result {
                Ok((nodes, hm)) => {
                    HOST.with(|h| {
                        if let Some(h) = h.borrow_mut().as_mut() {
                            h.menus.insert(req, hm);
                            h.order.push(req);
                            // Keep the last few menus only.
                            while h.order.len() > 3 {
                                let old = h.order.remove(0);
                                h.menus.remove(&old);
                            }
                        }
                    });
                    reply(&Reply::Menu { req, ms, nodes, error: None });
                }
                Err(e) => reply(&Reply::Menu { req, ms, nodes: Vec::new(), error: Some(e.message().to_string()) }),
            }
        }
        Request::Invoke { req, id, x, y } => {
            let menu = HOST.with(|h| h.borrow().as_ref().and_then(|h| h.menus.get(&req).map(|m| m.menu.clone())));
            let error = match menu {
                None => Some("menu no longer available".to_owned()),
                Some(cm) => unsafe {
                    let _ = SetForegroundWindow(hwnd);
                    let info = CMINVOKECOMMANDINFOEX {
                        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                        fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE | CMIC_MASK_ASYNCOK,
                        hwnd,
                        lpVerb: PCSTR(id as usize as *const u8),
                        lpVerbW: PCWSTR(id as usize as *const u16),
                        nShow: SW_SHOWNORMAL.0,
                        ptInvoke: POINT { x, y },
                        ..Default::default()
                    };
                    cm.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO).err().map(|e| e.message().to_string())
                },
            };
            reply(&Reply::Invoked { req, id, error });
        }
        Request::Verb { req, verb, items } => {
            let error = unsafe {
                (|| -> windows::core::Result<()> {
                    let cm = context_menu(hwnd, &Target::Items(items))?;
                    let hmenu = CreatePopupMenu()?;
                    let _hm = HostMenu { menu: cm.clone(), hmenu };
                    cm.QueryContextMenu(hmenu, 0, ID_FIRST, ID_LAST, CMF_NORMAL).ok()?;
                    let _ = SetForegroundWindow(hwnd);
                    let a: Vec<u8> = verb.bytes().chain(std::iter::once(0)).collect();
                    let w = wide(&verb);
                    let info = CMINVOKECOMMANDINFOEX {
                        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                        fMask: CMIC_MASK_UNICODE | CMIC_MASK_ASYNCOK,
                        hwnd,
                        lpVerb: PCSTR(a.as_ptr()),
                        lpVerbW: PCWSTR(w.as_ptr()),
                        nShow: SW_SHOWNORMAL.0,
                        ..Default::default()
                    };
                    cm.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO)
                })()
            }
            .err()
            .map(|e| e.message().to_string());
            reply(&Reply::Invoked { req, id: 0, error });
        }
        Request::Release { req } => HOST.with(|h| {
            if let Some(h) = h.borrow_mut().as_mut() {
                h.menus.remove(&req);
                h.order.retain(|r| *r != req);
            }
        }),
        Request::Hang { ms } => {
            eprintln!("hanging for {ms} ms (self-test)");
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        Request::Crash => {
            eprintln!("crashing (self-test)");
            // Like a real crash: no DLL unloading, which a shell extension may hold up.
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), 3);
            }
            std::process::exit(3);
        }
    }
}

/// `wexplorer --exthost`: serve menu requests until the shell goes away.
pub fn host_main() -> u32 {
    unsafe {
        let _ = OleInitialize(None);
    }
    let class = "WexExtHost";
    if window::register_class(&ClassSpec { name: class, wndproc: Some(host_proc), style: WNDCLASS_STYLES(0) }).is_err() {
        return 1;
    }
    let Ok(hwnd) = window::create_window(&CreateSpec {
        class,
        title: "wexplorer context menu host",
        style: WS_POPUP,
        ex_style: WS_EX_TOOLWINDOW,
        rect: Default::default(),
        owner: None,
    }) else {
        return 1;
    };
    HOST.with(|h| *h.borrow_mut() = Some(Host { hwnd, menus: HashMap::new(), order: Vec::new(), stdin_closed: false }));
    let target = hwnd.0 as isize;
    log::spawn("exthost", move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let Some(req) = decode_request(&line) else { continue };
            let raw = Box::into_raw(Box::new(req));
            unsafe {
                if PostMessageW(Some(HWND(target as *mut _)), WM_HOST_REQUEST, WPARAM(0), LPARAM(raw as isize)).is_err() {
                    drop(Box::from_raw(raw));
                }
            }
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_HOST_EOF, WPARAM(0), LPARAM(0));
        }
    });
    reply(&Reply::Ready { pid: std::process::id() });
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    HOST.with(|h| h.borrow_mut().take());
    unsafe { OleUninitialize() };
    0
}
