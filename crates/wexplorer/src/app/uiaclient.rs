//! `wexplorer --test-client uia DIR`: a UI Automation client in its own
//! process, as a screen reader is. It reads requests from
//! `DIR\uia-request.txt`, one a line, and writes what it found to
//! `DIR\uia-client.txt`:
//!
//! - `hwnd 0x1234`: the window the next requests are about.
//! - `dump`: the window's tree, one element a line, as [`a11y::dump`] prints it.
//! - `invoke NAME`, `toggle NAME`, `expand NAME`, `collapse NAME`,
//!   `select NAME`: that pattern's action on the first element with the name.
//! - `setvalue NAME=TEXT`, `setrange NAME=NUMBER`.
//! - `point X Y`: the element at a screen point.
//! - `text NAME`: through the text pattern, the whole text, the second
//!   word (found by moving a caret one word on and expanding it), which it
//!   then selects, and the selection the pattern reports afterwards.
//! - `sleep MS`.
//!
//! Each request's result is one or more lines; the last line is `done`.

use std::io::Write;
use std::path::Path;
use std::time::Instant;

use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;

use wex_core::a11y::{dump_line, Node};

struct Client {
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    out: Vec<String>,
}

fn s(b: windows::core::Result<BSTR>) -> String {
    b.map(|b| b.display().to_string()).unwrap_or_default()
}

impl Client {
    /// The element as a [`Node`] with what the dump shows.
    fn node(&self, e: &IUIAutomationElement) -> Node {
        let mut n = Node::default();
        unsafe {
            n.role = wex_win::uia::role_of(e.CurrentControlType().map(|c| c.0).unwrap_or(0));
            n.name = s(e.CurrentName());
            n.focused = e.CurrentHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false);
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                n.toggle = p.CurrentToggleState().ok().map(|t| t == ToggleState_On);
            }
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                n.expanded = p.CurrentExpandCollapseState().ok().and_then(|t| {
                    if t == ExpandCollapseState_Expanded {
                        Some(true)
                    } else if t == ExpandCollapseState_Collapsed {
                        Some(false)
                    } else {
                        None
                    }
                });
            }
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) {
                n.value = Some((s(p.CurrentValue()), true));
            }
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
                n.range = p.CurrentValue().ok().map(|v| (v, 0.0, 0.0, 0.0));
            }
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                n.selected = p.CurrentIsSelected().ok().map(|b| b.as_bool());
            }
        }
        n
    }

    /// Our own elements only: windows of other frameworks (a child HWND
    /// such as `TrayNotifyWnd`) are left out.
    fn ours(e: &IUIAutomationElement) -> bool {
        s(unsafe { e.CurrentFrameworkId() }) == "wexplorer"
    }

    fn children(&self, e: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        let mut out = Vec::new();
        let mut at = unsafe { self.walker.GetFirstChildElement(e) }.ok();
        while let Some(c) = at {
            at = unsafe { self.walker.GetNextSiblingElement(&c) }.ok();
            if Self::ours(&c) {
                out.push(c);
            }
        }
        out
    }

    fn dump(&mut self, root: &IUIAutomationElement) {
        let t0 = Instant::now();
        let mut lines = Vec::new();
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((e, depth)) = stack.pop() {
            lines.push(dump_line(&self.node(&e), depth));
            let kids = self.children(&e);
            stack.extend(kids.into_iter().rev().map(|k| (k, depth + 1)));
            if lines.len() > 5000 {
                break;
            }
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.out.extend(lines.iter().map(|l| format!("| {l}")));
        self.out.push(format!("count {} walk_ms {ms:.1}", lines.len()));
    }

    fn find(&self, root: &IUIAutomationElement, name: &str) -> Option<IUIAutomationElement> {
        let mut stack = vec![root.clone()];
        while let Some(e) = stack.pop() {
            if s(unsafe { e.CurrentName() }) == name {
                return Some(e);
            }
            let kids = self.children(&e);
            stack.extend(kids.into_iter().rev());
        }
        None
    }

    fn text(&mut self, root: &IUIAutomationElement, name: &str) {
        let Some(e) = self.find(root, name) else {
            self.out.push(format!("text {name}: not found"));
            return;
        };
        let got = (|| -> windows::core::Result<String> {
            unsafe {
                let p = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
                let doc = p.DocumentRange()?;
                let all = doc.GetText(-1).map(|b| b.display().to_string())?;
                let w = doc.Clone()?;
                w.MoveEndpointByRange(TextPatternRangeEndpoint_End, &doc, TextPatternRangeEndpoint_Start)?;
                w.Move(TextUnit_Word, 1)?;
                w.ExpandToEnclosingUnit(TextUnit_Word)?;
                let word = w.GetText(-1).map(|b| b.display().to_string())?;
                w.Select()?;
                // The selection is made on the window's own thread.
                std::thread::sleep(std::time::Duration::from_millis(400));
                let sel = p.GetSelection()?;
                let first =
                    if sel.Length()? > 0 { sel.GetElement(0)?.GetText(-1).map(|b| b.display().to_string())? } else { String::new() };
                Ok(format!("{all:?} word {word:?} selected {first:?}"))
            }
        })();
        match got {
            Ok(t) => self.out.push(format!("text {name}: {t}")),
            Err(e) => self.out.push(format!("text {name}: failed: {e}")),
        }
    }

    fn act(&mut self, root: &IUIAutomationElement, verb: &str, arg: &str) {
        let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
        let Some(e) = self.find(root, name) else {
            self.out.push(format!("{verb} {name}: not found"));
            return;
        };
        let r: windows::core::Result<()> = unsafe {
            match verb {
                "invoke" => e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|p| p.Invoke()),
                "toggle" => e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).and_then(|p| p.Toggle()),
                "expand" => {
                    e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).and_then(|p| p.Expand())
                }
                "collapse" => {
                    e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).and_then(|p| p.Collapse())
                }
                "select" => e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).and_then(|p| p.Select()),
                "setvalue" => {
                    e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|p| p.SetValue(&BSTR::from(value)))
                }
                "setrange" => e
                    .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
                    .and_then(|p| p.SetValue(value.parse().unwrap_or(0.0))),
                _ => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG)),
            }
        };
        match r {
            Ok(()) => self.out.push(format!("{verb} {name}: ok")),
            Err(e) => self.out.push(format!("{verb} {name}: failed: {e}")),
        }
    }
}

pub fn run(dir: &Path) -> u32 {
    let out_path = dir.join("uia-client.txt");
    let _ = std::fs::remove_file(&out_path);
    let requests = std::fs::read_to_string(dir.join("uia-request.txt")).unwrap_or_default();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let made = unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .and_then(|uia| unsafe { uia.RawViewWalker() }.map(|w| (uia, w)));
    let (uia, walker) = match made {
        Ok(x) => x,
        Err(e) => {
            let _ = std::fs::write(&out_path, format!("uia: {e}\ndone\n"));
            return 1;
        }
    };
    let mut c = Client { uia, walker, out: Vec::new() };
    let mut root: Option<IUIAutomationElement> = None;
    for line in requests.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (verb, arg) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            "hwnd" => {
                let h = isize::from_str_radix(arg.trim_start_matches("0x"), 16).unwrap_or(0);
                c.out.push(format!("tree {arg}"));
                root = match unsafe { c.uia.ElementFromHandle(HWND(h as *mut _)) } {
                    Ok(e) => Some(e),
                    Err(e) => {
                        c.out.push(format!("element: {e}"));
                        None
                    }
                };
            }
            "sleep" => std::thread::sleep(std::time::Duration::from_millis(arg.parse().unwrap_or(100))),
            "point" => {
                let mut it = arg.split_whitespace().filter_map(|v| v.parse::<i32>().ok());
                let pt = POINT { x: it.next().unwrap_or(0), y: it.next().unwrap_or(0) };
                match unsafe { c.uia.ElementFromPoint(pt) } {
                    Ok(e) => {
                        let n = c.node(&e);
                        c.out.push(format!("point {} {}: {}", pt.x, pt.y, dump_line(&n, 0)));
                    }
                    Err(e) => c.out.push(format!("point: {e}")),
                }
            }
            _ => {
                let Some(r) = root.clone() else {
                    c.out.push(format!("{verb}: no window"));
                    continue;
                };
                if verb == "dump" {
                    c.dump(&r);
                } else if verb == "text" {
                    c.text(&r, arg);
                } else {
                    c.act(&r, verb, arg);
                }
            }
        }
    }
    c.out.push("done".into());
    // Written in one go, so a reader never sees half of it.
    let tmp = dir.join("uia-client.tmp");
    if let Ok(mut f) = std::fs::File::create(&tmp) {
        let _ = f.write_all(c.out.join("\n").as_bytes());
        let _ = f.write_all(b"\n");
    }
    let _ = std::fs::rename(&tmp, &out_path);
    0
}
