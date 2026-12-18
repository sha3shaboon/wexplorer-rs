//! UI Automation for windows drawn with [`crate::gfx`].
//!
//! One generic provider serves every surface: a window registers nothing but
//! answers `WM_GETOBJECT` through [`on_getobject`], and the elements read
//! their state from an [`a11y::Tree`] that the application builds on demand
//! (through the function given to [`set_source`]). UIA calls providers that
//! do not ask for COM threading on the window's own thread, so the source
//! may read UI state directly; when that state is busy further up the stack
//! the last tree is served instead.
//!
//! What a client asks an element to do (invoke, toggle, set a value...) is
//! queued and posted to the window as [`WM_WEX_UIA`], so it runs on the
//! window's message loop like a click would, never inside a UIA call.

// The UIA constants keep their SDK names, also where they are matched on.
#![allow(non_upper_case_globals)]

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{implement, Error, Result, BSTR, HRESULT, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, PostMessageW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_NORMAL, WM_APP,
};
use windows_core::{IUnknown, IUnknownImpl, BOOL};

use wex_core::a11y::{Action, Node, Role, Tree};

/// Posted to a window when a UIA client asked one of its elements to act:
/// read the requests with [`take_actions`].
pub const WM_WEX_UIA: u32 = WM_APP + 26;

/// Sent to a window by UIA's own threads to read its tree on the window's
/// thread: pass it to [`on_call`] before anything else handles it.
pub const WM_WEX_UIA_CALL: u32 = WM_APP + 27;

/// How long a client's call waits for a busy window before it fails.
const CALL_TIMEOUT_MS: u32 = 2000;

type Job = Box<dyn FnOnce() + Send>;
type Call = Mutex<Option<Job>>;

/// Builds the tree of a window, or None when the window has none (or its
/// state cannot be read right now).
pub type Source = fn(HWND) -> Option<Tree>;

/// How long a built tree answers calls before it is built again. A screen
/// reader asks for many properties in a burst; one tree serves the burst.
const FRESH: Duration = Duration::from_millis(40);

thread_local! {
    static SOURCE: Cell<Option<Source>> = const { Cell::new(None) };
    static CACHE: RefCell<HashMap<isize, (Instant, Rc<Tree>)>> = RefCell::new(HashMap::new());
    static SERVED: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    static ACTIONS: RefCell<Vec<(HWND, u32, Action)>> = const { RefCell::new(Vec::new()) };
}

pub fn set_source(f: Source) {
    SOURCE.with(|s| s.set(Some(f)));
}

/// The current tree of `hwnd`.
pub fn tree(hwnd: HWND) -> Option<Rc<Tree>> {
    let key = hwnd.0 as isize;
    let cached = CACHE.with(|c| c.borrow().get(&key).cloned());
    if let Some((at, t)) = &cached {
        if at.elapsed() < FRESH {
            return Some(t.clone());
        }
    }
    let built = SOURCE.with(|s| s.get()).and_then(|f| f(hwnd));
    match built {
        Some(t) => {
            let t = Rc::new(t);
            CACHE.with(|c| c.borrow_mut().insert(key, (Instant::now(), t.clone())));
            Some(t)
        }
        None => cached.map(|(_, t)| t),
    }
}

/// Build the tree again on the next call (the surface changed).
pub fn invalidate(hwnd: HWND) {
    let key = hwnd.0 as isize;
    CACHE.with(|c| {
        if let Some(e) = c.borrow_mut().get_mut(&key) {
            e.0 = Instant::now() - FRESH * 2;
        }
    });
}

/// Requests from clients since the last call, oldest first.
pub fn take_actions() -> Vec<(HWND, u32, Action)> {
    ACTIONS.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

fn queue(hwnd: HWND, id: u32, action: Action) {
    ACTIONS.with(|a| a.borrow_mut().push((hwnd, id, action)));
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_WEX_UIA, WPARAM(0), LPARAM(0));
    }
}

/// Run `f` on the thread that owns `hwnd`. UIA calls a provider on its own
/// worker threads, while the trees (and the state they are built from) live
/// on the window's thread; this hands the call over with a sent message.
fn on_ui<R: Send + 'static>(hwnd: HWND, f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let owner = unsafe { GetWindowThreadProcessId(hwnd, None) };
    if owner == 0 {
        return None;
    }
    if owner == unsafe { GetCurrentThreadId() } {
        return Some(f());
    }
    let out: Arc<Mutex<Option<R>>> = Arc::new(Mutex::new(None));
    let slot = out.clone();
    let job: Job = Box::new(move || {
        if let Ok(mut s) = slot.lock() {
            *s = Some(f());
        }
    });
    let call: Arc<Call> = Arc::new(Mutex::new(Some(job)));
    // The window's reference: released by `on_call`, or leaked if the
    // window never gets the message (a window going away).
    let ptr = Arc::into_raw(call.clone());
    let mut res = 0usize;
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_WEX_UIA_CALL,
            WPARAM(0),
            LPARAM(ptr as isize),
            SMTO_NORMAL | SMTO_ABORTIFHUNG,
            CALL_TIMEOUT_MS,
            Some(&mut res),
        );
    }
    // Timed out and not started: make sure it never runs late.
    if let Ok(mut j) = call.lock() {
        j.take();
    }
    out.lock().ok().and_then(|mut o| o.take())
}

/// Handle [`WM_WEX_UIA_CALL`] (on the window's thread).
pub fn on_call(lp: LPARAM) -> LRESULT {
    if lp.0 == 0 {
        return LRESULT(0);
    }
    let call = unsafe { Arc::from_raw(lp.0 as *const Call) };
    let job = call.lock().ok().and_then(|mut j| j.take());
    match job {
        Some(job) => {
            job();
            LRESULT(1)
        }
        None => LRESULT(0),
    }
}

/// Answer `WM_GETOBJECT` for a window that has a tree.
pub fn on_getobject(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp.0 as i32 != UiaRootObjectId {
        return None;
    }
    tree(hwnd)?;
    let el: IRawElementProviderSimple = Element { hwnd: hwnd.0 as isize, id: 0 }.into();
    SERVED.with(|s| s.borrow_mut().insert(hwnd.0 as isize));
    Some(unsafe { UiaReturnRawElementProvider(hwnd, wp, lp, &el) })
}

/// The window is going away: release what UIA holds for it.
pub fn forget(hwnd: HWND) {
    let key = hwnd.0 as isize;
    CACHE.with(|c| c.borrow_mut().remove(&key));
    if SERVED.with(|s| s.borrow_mut().remove(&key)) {
        unsafe {
            UiaReturnRawElementProvider(hwnd, WPARAM(0), LPARAM(0), None::<&IRawElementProviderSimple>);
        }
    }
}

/// Whether any UIA client (a screen reader, an inspector) listens for events.
pub fn listening() -> bool {
    unsafe { UiaClientsAreListening().as_bool() }
}

/// Tell clients that keyboard focus moved to element `id` of `hwnd`.
pub fn focus_changed(hwnd: HWND, id: u32) {
    invalidate(hwnd);
    if !listening() {
        return;
    }
    let el: IRawElementProviderSimple = Element { hwnd: hwnd.0 as isize, id }.into();
    unsafe {
        let _ = UiaRaiseAutomationEvent(&el, UIA_AutomationFocusChangedEventId);
    }
}

/// Tell clients that the children of `hwnd`'s tree changed (a list was
/// rebuilt, a page switched).
pub fn structure_changed(hwnd: HWND) {
    invalidate(hwnd);
    if !listening() {
        return;
    }
    let el: IRawElementProviderSimple = Element { hwnd: hwnd.0 as isize, id: 0 }.into();
    let mut rid = [UiaAppendRuntimeId as i32, 0];
    unsafe {
        let _ = UiaRaiseStructureChangedEvent(&el, StructureChangeType_ChildrenInvalidated, rid.as_mut_ptr(), 2);
    }
}

/// The role a UIA control type stands for (clients read it back this way).
pub fn role_of(ct: i32) -> Role {
    Role::ALL.iter().copied().find(|r| control_type(*r).0 == ct).unwrap_or(Role::Custom)
}

pub fn control_type(role: Role) -> UIA_CONTROLTYPE_ID {
    match role {
        Role::Pane => UIA_PaneControlTypeId,
        Role::Window => UIA_WindowControlTypeId,
        Role::Button | Role::ToggleButton => UIA_ButtonControlTypeId,
        Role::SplitButton => UIA_SplitButtonControlTypeId,
        Role::MenuBar => UIA_MenuBarControlTypeId,
        Role::Menu => UIA_MenuControlTypeId,
        Role::MenuItem => UIA_MenuItemControlTypeId,
        Role::List => UIA_ListControlTypeId,
        Role::ListItem => UIA_ListItemControlTypeId,
        Role::Tree => UIA_TreeControlTypeId,
        Role::TreeItem => UIA_TreeItemControlTypeId,
        Role::Edit => UIA_EditControlTypeId,
        Role::Text => UIA_TextControlTypeId,
        Role::ToolBar => UIA_ToolBarControlTypeId,
        Role::Group => UIA_GroupControlTypeId,
        Role::Slider => UIA_SliderControlTypeId,
        Role::Tab => UIA_TabControlTypeId,
        Role::TabItem => UIA_TabItemControlTypeId,
        Role::Image => UIA_ImageControlTypeId,
        Role::Calendar => UIA_CalendarControlTypeId,
        Role::DataItem => UIA_DataItemControlTypeId,
        Role::Header => UIA_HeaderControlTypeId,
        Role::StatusBar => UIA_StatusBarControlTypeId,
        Role::TitleBar => UIA_TitleBarControlTypeId,
        Role::Custom => UIA_CustomControlTypeId,
    }
}

fn hr(code: u32) -> Error {
    HRESULT(code as i32).into()
}

fn gone() -> Error {
    hr(UIA_E_ELEMENTNOTAVAILABLE)
}

/// A null interface pointer with S_OK.
fn none<T>() -> Result<T> {
    Err(Error::empty())
}

fn bstr(s: &str) -> VARIANT {
    VARIANT::from(BSTR::from(s))
}

/// One element of a window's tree. Holds only the window and the id: its
/// state is read from the window's current tree on every call.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    IExpandCollapseProvider,
    IValueProvider,
    IRangeValueProvider,
    ISelectionItemProvider
)]
struct Element {
    hwnd: isize,
    id: u32,
}

fn fragment(hwnd: isize, id: u32) -> IRawElementProviderFragment {
    Element { hwnd, id }.into()
}

impl Element {
    fn window(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
    /// Read this element's window tree, on the window's thread.
    fn read<R: Send + 'static>(&self, f: impl FnOnce(&Tree, u32) -> Option<R> + Send + 'static) -> Result<R> {
        let (hwnd, id) = (self.hwnd, self.id);
        on_ui(self.window(), move || tree(HWND(hwnd as *mut _)).and_then(|t| f(&t, id))).flatten().ok_or_else(gone)
    }
    fn node(&self) -> Result<Node> {
        self.read(|t, id| t.find(id).cloned())
    }
    /// The id of a related element (None: there is none).
    fn related(&self, f: impl FnOnce(&Tree, u32) -> Option<u32> + Send + 'static) -> Result<Option<u32>> {
        self.read(move |t, id| {
            t.find(id)?;
            Some(f(t, id))
        })
    }
    fn act(&self, action: Action) -> Result<()> {
        let hwnd = self.hwnd;
        let enabled = self.read(move |t, id| {
            let n = t.find(id)?;
            if !n.disabled {
                queue(HWND(hwnd as *mut _), id, action);
            }
            Some(!n.disabled)
        })?;
        if enabled {
            Ok(())
        } else {
            Err(hr(UIA_E_ELEMENTNOTENABLED))
        }
    }
}

#[allow(non_snake_case)]
impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let n = self.node()?;
        let has = match pattern {
            UIA_InvokePatternId => n.invoke,
            UIA_TogglePatternId => n.toggle.is_some(),
            UIA_ExpandCollapsePatternId => n.expanded.is_some(),
            UIA_ValuePatternId => n.value.is_some(),
            UIA_RangeValuePatternId => n.range.is_some(),
            UIA_SelectionItemPatternId => n.selected.is_some(),
            _ => false,
        };
        if has {
            Ok(self.to_interface::<IUnknown>())
        } else {
            none()
        }
    }

    fn GetPropertyValue(&self, prop: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let n = self.node()?;
        let v = match prop {
            UIA_ControlTypePropertyId => VARIANT::from(control_type(n.role).0),
            UIA_NamePropertyId => bstr(&n.name),
            UIA_HelpTextPropertyId if !n.help.is_empty() => bstr(&n.help),
            UIA_AcceleratorKeyPropertyId if !n.shortcut.is_empty() => bstr(&n.shortcut),
            UIA_AutomationIdPropertyId if n.id != 0 => bstr(&format!("{:08x}", n.id)),
            UIA_FrameworkIdPropertyId => bstr("wexplorer"),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(n.focusable),
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(n.focused),
            UIA_IsEnabledPropertyId => VARIANT::from(!n.disabled),
            UIA_IsOffscreenPropertyId if n.id != 0 => VARIANT::from(n.rect.is_empty()),
            _ => VARIANT::default(),
        };
        Ok(v)
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.id == 0 {
            unsafe { UiaHostProviderFromHwnd(self.window()) }
        } else {
            none()
        }
    }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let to = self.related(move |t, id| {
            match direction {
                NavigateDirection_Parent => t.parent(id),
                NavigateDirection_NextSibling => t.next_sibling(id),
                NavigateDirection_PreviousSibling => t.previous_sibling(id),
                NavigateDirection_FirstChild => t.first_child(id),
                NavigateDirection_LastChild => t.last_child(id),
                _ => None,
            }
            .map(|n| n.id)
        })?;
        match to {
            Some(n) => Ok(fragment(self.hwnd, n)),
            None => none(),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        if self.id == 0 {
            // The host window's provider supplies the root's id.
            return Ok(std::ptr::null_mut());
        }
        unsafe {
            let sa = SafeArrayCreateVector(VT_I4, 0, 2);
            if sa.is_null() {
                return Err(hr(0x8007000E));
            }
            for (i, v) in [UiaAppendRuntimeId as i32, self.id as i32].iter().enumerate() {
                SafeArrayPutElement(sa, &(i as i32), (v as *const i32).cast())?;
            }
            Ok(sa)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let n = self.node()?;
        if n.id == 0 {
            return Ok(UiaRect::default());
        }
        let r = n.rect;
        Ok(UiaRect { left: r.left as f64, top: r.top as f64, width: r.width().max(0) as f64, height: r.height().max(0) as f64 })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.act(Action::Focus)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Element { hwnd: self.hwnd, id: 0 }.into())
    }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        match self.related(move |t, _| t.hit(x as i32, y as i32).map(|n| n.id))? {
            Some(n) => Ok(fragment(self.hwnd, n)),
            None => none(),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        match self.related(|t, _| t.focused().map(|n| n.id))? {
            Some(n) => Ok(fragment(self.hwnd, n)),
            None => none(),
        }
    }
}

#[allow(non_snake_case)]
impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.act(Action::Invoke)
    }
}

#[allow(non_snake_case)]
impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.act(Action::Toggle)
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(match self.node()?.toggle {
            Some(true) => ToggleState_On,
            _ => ToggleState_Off,
        })
    }
}

#[allow(non_snake_case)]
impl IExpandCollapseProvider_Impl for Element_Impl {
    fn Expand(&self) -> Result<()> {
        self.act(Action::Expand)
    }
    fn Collapse(&self) -> Result<()> {
        self.act(Action::Collapse)
    }
    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        Ok(match self.node()?.expanded {
            Some(true) => ExpandCollapseState_Expanded,
            Some(false) => ExpandCollapseState_Collapsed,
            None => ExpandCollapseState_LeafNode,
        })
    }
}

#[allow(non_snake_case)]
impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, val: &PCWSTR) -> Result<()> {
        let n = self.node()?;
        if !n.value.as_ref().is_some_and(|v| v.1) {
            return Err(hr(UIA_E_INVALIDOPERATION));
        }
        let text = unsafe { val.to_string() }.unwrap_or_default();
        self.act(Action::SetValue(text))
    }
    fn Value(&self) -> Result<BSTR> {
        Ok(BSTR::from(self.node()?.value.map(|v| v.0).unwrap_or_default()))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.node()?.value.is_some_and(|v| v.1)).into())
    }
}

#[allow(non_snake_case)]
impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        let (_, min, max, _) = self.node()?.range.ok_or_else(|| hr(UIA_E_INVALIDOPERATION))?;
        if !(min..=max).contains(&val) {
            // COR_E_ARGUMENTOUTOFRANGE, what UIA clients expect here.
            return Err(hr(0x80131502));
        }
        self.act(Action::SetRange(val))
    }
    fn Value(&self) -> Result<f64> {
        Ok(self.node()?.range.map(|r| r.0).unwrap_or(0.0))
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(self.node()?.disabled.into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.node()?.range.map(|r| r.2).unwrap_or(0.0))
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.node()?.range.map(|r| r.1).unwrap_or(0.0))
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(self.node()?.range.map(|r| r.3 * 10.0).unwrap_or(0.0))
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(self.node()?.range.map(|r| r.3).unwrap_or(0.0))
    }
}

#[allow(non_snake_case)]
impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.act(Action::Select)
    }
    fn AddToSelection(&self) -> Result<()> {
        self.act(Action::Select)
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(hr(UIA_E_INVALIDOPERATION))
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok((self.node()?.selected == Some(true)).into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        match self.related(|t, id| t.parent(id).map(|p| p.id))? {
            Some(p) => Ok(Element { hwnd: self.hwnd, id: p }.into()),
            None => none(),
        }
    }
}
