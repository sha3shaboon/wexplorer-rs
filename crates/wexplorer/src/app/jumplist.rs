//! Jump lists (M24): the recent files, pinned items and tasks an app lists
//! for its taskbar button, shown at the top of the button's right-click
//! menu. Its own categories and tasks come from the file Windows keeps for
//! it (see `wex_core::jumplist`); its recent and frequent files from
//! `IApplicationDocumentLists`. Each item is a shell link or shell item,
//! opened as Windows would.

use std::path::PathBuf;
use wex_core::i18n::tr;

use windows::core::{Interface, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_IsDestListSeparator, PKEY_Title};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToBoolean, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IPersistStream, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::{IObjectArray, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    ApplicationDocumentLists, IApplicationDocumentLists, IShellItem, IShellLinkW, SHCreateMemStream, SHGetIDListFromObject,
    SHLoadIndirectString, ShellExecuteExW, ShellLink, ADLT_FREQUENT, ADLT_RECENT, APPDOCLISTTYPE, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, SIGDN_NORMALDISPLAY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use wex_core::jumplist::{self, Known, Section, MAX_ITEMS};
use wex_core::menu::MenuItem;

use super::apps::AppInfo;
use super::log;

/// Commands of jump list items in a button's menu: this plus the item's index.
pub const JUMP_BASE: u32 = 9000;

/// Something a jump list item opens.
pub enum Target {
    Link(IShellLinkW),
    Item(IShellItem),
}

pub struct JumpItem {
    pub title: String,
    pub target: Target,
}

/// A button's jump list: named sections of items.
#[derive(Default)]
pub struct Jump {
    pub sections: Vec<(String, Vec<JumpItem>)>,
}

impl Jump {
    /// Its menu items, with commands from [`JUMP_BASE`], and a separator.
    pub fn menu(&self) -> Vec<MenuItem> {
        let mut out = Vec::new();
        let mut n = 0u32;
        for (name, items) in &self.sections {
            out.push(MenuItem::Header(name.clone()));
            for it in items {
                out.push(MenuItem::action(JUMP_BASE + n, it.title.replace('&', "&&")));
                n += 1;
            }
        }
        if !out.is_empty() {
            out.push(MenuItem::Separator);
        }
        out
    }

    /// The item behind command `id`.
    pub fn item(&self, id: u32) -> Option<&JumpItem> {
        let k = id.checked_sub(JUMP_BASE)? as usize;
        self.sections.iter().flat_map(|(_, items)| items).nth(k)
    }
}

fn recent_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Recent"))
}

fn custom_file(id: &str) -> Option<PathBuf> {
    Some(recent_dir()?.join("CustomDestinations").join(format!("{}.customDestinations-ms", jumplist::app_id_hash(id))))
}

fn automatic_file(id: &str) -> Option<PathBuf> {
    Some(recent_dir()?.join("AutomaticDestinations").join(format!("{}.automaticDestinations-ms", jumplist::app_id_hash(id))))
}

fn guid_text(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

/// The id Windows files an app's lists under: its own AppUserModelID, or
/// the one it was given from its path, whichever has lists on disk.
pub fn app_id(app: &AppInfo) -> Option<String> {
    if let Some(id) = app.aumid.as_deref().filter(|s| !s.is_empty()) {
        return Some(id.to_owned());
    }
    use windows::Win32::UI::Shell::*;
    let exe = app.exe.as_deref()?;
    let ids = [
        FOLDERID_System,
        FOLDERID_SystemX86,
        FOLDERID_ProgramFilesX64,
        FOLDERID_ProgramFilesX86,
        FOLDERID_ProgramFilesCommonX64,
        FOLDERID_ProgramFilesCommonX86,
        FOLDERID_UserProgramFiles,
        FOLDERID_Windows,
    ];
    let folders: Vec<(String, String)> = ids.iter().filter_map(|g| super::deskitems::known_folder(g).map(|p| (guid_text(g), p))).collect();
    let pairs: Vec<(&str, &str)> = folders.iter().map(|(g, p)| (g.as_str(), p.as_str())).collect();
    let candidates = jumplist::implicit_ids(exe, &pairs);
    let on_disk = |id: &String| custom_file(id).is_some_and(|f| f.exists()) || automatic_file(id).is_some_and(|f| f.exists());
    candidates.iter().find(|id| on_disk(id)).or(candidates.first()).cloned()
}

fn string_prop(store: &IPropertyStore, key: &windows::Win32::Foundation::PROPERTYKEY) -> Option<String> {
    unsafe {
        let mut pv = store.GetValue(key).ok()?;
        let s = PropVariantToStringAlloc(&pv).ok().map(|p| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        });
        let _ = PropVariantClear(&mut pv);
        s.filter(|s| !s.is_empty())
    }
}

/// A resource string such as `@shell32.dll,-21787`, read; others as given.
fn indirect(s: &str) -> String {
    if !s.starts_with('@') {
        return s.to_owned();
    }
    let mut buf = [0u16; 260];
    match unsafe { SHLoadIndirectString(&HSTRING::from(s), &mut buf, None) } {
        Ok(()) => {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..n])
        }
        Err(_) => s.to_owned(),
    }
}

/// A link's title: its Title property, else its description, else the
/// file it points at. None for a separator.
fn link_title(link: &IShellLinkW) -> Option<String> {
    if let Ok(store) = link.cast::<IPropertyStore>() {
        unsafe {
            if let Ok(mut pv) = store.GetValue(&PKEY_AppUserModel_IsDestListSeparator) {
                let sep = PropVariantToBoolean(&pv).map(|b| b.as_bool()).unwrap_or(false);
                let _ = PropVariantClear(&mut pv);
                if sep {
                    return None;
                }
            }
        }
        if let Some(t) = string_prop(&store, &PKEY_Title) {
            return Some(indirect(&t));
        }
    }
    let mut buf = [0u16; 520];
    unsafe {
        if link.GetDescription(&mut buf).is_ok() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            if n > 0 {
                return Some(indirect(&String::from_utf16_lossy(&buf[..n])));
            }
        }
        if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_ok() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
            let p = String::from_utf16_lossy(&buf[..n]);
            if let Some(name) = std::path::Path::new(&p).file_stem() {
                return Some(name.to_string_lossy().into_owned());
            }
        }
    }
    Some(String::new())
}

fn item_title(item: &IShellItem) -> String {
    unsafe {
        item.GetDisplayName(SIGDN_NORMALDISPLAY)
            .map(|p: PWSTR| {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            })
            .unwrap_or_default()
    }
}

fn load_link(bytes: &[u8]) -> Option<IShellLinkW> {
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
        Some(link)
    }
}

fn from_objects(objects: &IObjectArray) -> Vec<JumpItem> {
    let n = unsafe { objects.GetCount() }.unwrap_or(0).min(MAX_ITEMS as u32);
    (0..n)
        .filter_map(|i| unsafe {
            if let Ok(item) = objects.GetAt::<IShellItem>(i) {
                let title = item_title(&item);
                return Some(JumpItem { title, target: Target::Item(item) });
            }
            let link = objects.GetAt::<IShellLinkW>(i).ok()?;
            Some(JumpItem { title: link_title(&link)?, target: Target::Link(link) })
        })
        .filter(|it| !it.title.is_empty())
        .collect()
}

fn known_list(id: &str, which: APPDOCLISTTYPE) -> Vec<JumpItem> {
    unsafe {
        let Ok(lists) = CoCreateInstance::<_, IApplicationDocumentLists>(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER) else {
            return Vec::new();
        };
        if lists.SetAppID(&HSTRING::from(id)).is_err() {
            return Vec::new();
        }
        lists.GetList::<IObjectArray>(which, MAX_ITEMS as u32).map(|o| from_objects(&o)).unwrap_or_default()
    }
}

/// The jump list of the app `app`, or an empty one.
pub fn load(app: &AppInfo) -> Jump {
    let t0 = std::time::Instant::now();
    let Some(id) = app_id(app) else { return Jump::default() };
    let data = custom_file(&id).and_then(|f| std::fs::read(f).ok());
    let cats = data.as_deref().map(jumplist::parse_custom);
    let mut jump = Jump::default();
    for section in jumplist::sections(cats.as_deref()) {
        let (name, items) = match &section {
            Section::Known(Known::Recent) => (tr("Recent").to_owned(), known_list(&id, ADLT_RECENT)),
            Section::Known(Known::Frequent) => (tr("Frequent").to_owned(), known_list(&id, ADLT_FREQUENT)),
            Section::Custom(_) | Section::Tasks => {
                let entries = cats.iter().flatten().filter(|c| c.section == section).flat_map(|c| &c.entries);
                let items: Vec<JumpItem> = entries
                    .filter_map(|e| {
                        let link = load_link(data.as_deref()?.get(e.bytes.clone())?)?;
                        Some(JumpItem { title: link_title(&link)?, target: Target::Link(link) })
                    })
                    .filter(|it| !it.title.is_empty())
                    .take(MAX_ITEMS)
                    .collect();
                let name = match &section {
                    Section::Custom(name) => indirect(name),
                    _ => tr("Tasks").to_owned(),
                };
                (name, items)
            }
        };
        if !items.is_empty() {
            jump.sections.push((name, items));
        }
    }
    let n: usize = jump.sections.iter().map(|(_, i)| i.len()).sum();
    if n > 0 {
        log::info(&format!("jump list of {id}: {n} items in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
    }
    jump
}

/// Open a jump list item as Windows would: the link's target with its
/// arguments and folder, or the file.
pub fn open(item: &JumpItem) {
    unsafe {
        let mut args = [0u16; 2048];
        let mut dir = [0u16; 520];
        let mut show = SW_SHOWNORMAL.0;
        let pidl: *mut ITEMIDLIST = match &item.target {
            Target::Link(l) => {
                let _ = l.GetArguments(&mut args);
                let _ = l.GetWorkingDirectory(&mut dir);
                if let Ok(s) = l.GetShowCmd() {
                    show = s.0;
                }
                l.GetIDList().unwrap_or(std::ptr::null_mut())
            }
            Target::Item(i) => SHGetIDListFromObject(i).unwrap_or(std::ptr::null_mut()),
        };
        if pidl.is_null() {
            log::warn(&format!("jump list item {:?}: nothing to open", item.title));
            return;
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI,
            lpIDList: pidl as *mut _,
            lpParameters: if args[0] != 0 { PCWSTR(args.as_ptr()) } else { PCWSTR::null() },
            lpDirectory: if dir[0] != 0 { PCWSTR(dir.as_ptr()) } else { PCWSTR::null() },
            nShow: show,
            ..Default::default()
        };
        if let Err(e) = ShellExecuteExW(&mut info) {
            log::warn(&format!("jump list item {:?}: {e}", item.title));
        }
        CoTaskMemFree(Some(pidl as *const _));
    }
}
