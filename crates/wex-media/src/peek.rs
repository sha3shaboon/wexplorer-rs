//! Quick Look's extra kinds: PDF pages (rendered by Windows' own PDF
//! engine) and text files. Both load on a thread and arrive in the inbox.

use std::path::Path;
use wex_core::i18n::tr_fmt;

use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

use crate::library::{post, Event};

/// Pages rendered at most.
const MAX_PAGES: u32 = 24;
/// Text read at most.
const MAX_TEXT: usize = 512 * 1024;

/// Renders a PDF's pages `width` pixels wide.
pub fn load_pdf(hwnd: isize, path: &Path, width: u32) {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        match render_pdf(&path, width) {
            Ok(pages) => post(hwnd, Event::Pages(pages)),
            Err(e) => {
                crate::log(&format!("PDF {}: {e}", path.display()));
                post(hwnd, Event::Text(tr_fmt("This PDF can't be shown: {error}", &[("error", &e.message())])));
            }
        }
    });
}

fn render_pdf(path: &Path, width: u32) -> windows::core::Result<Vec<crate::image::Photo>> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let doc = PdfDocument::LoadFromFileAsync(&file)?.join()?;
    let n = doc.PageCount()?.min(MAX_PAGES);
    let mut pages = Vec::new();
    for i in 0..n {
        let page = doc.GetPage(i)?;
        let stream = InMemoryRandomAccessStream::new()?;
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth(width)?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts)?.join()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf)?;
        if let Some(p) = crate::image::load_bytes(&buf, width) {
            pages.push(p);
        }
    }
    Ok(pages)
}

/// Reads the start of a text file (UTF-8, or UTF-16 with its mark).
pub fn load_text(hwnd: isize, path: &Path) {
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let text = match read_text(&path) {
            Ok(t) => t,
            Err(e) => tr_fmt("This file can't be read: {error}", &[("error", &e)]),
        };
        post(hwnd, Event::Text(text));
    });
}

pub fn read_text(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    f.by_ref().take(MAX_TEXT as u64).read_to_end(&mut buf)?;
    Ok(decode_text(&buf))
}

pub fn decode_text(buf: &[u8]) -> String {
    let text = if buf.starts_with(&[0xFF, 0xFE]) || buf.starts_with(&[0xFE, 0xFF]) {
        let le = buf[0] == 0xFF;
        let units: Vec<u16> = buf[2..]
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(buf)).into_owned()
    };
    text.replace("\r\n", "\n").replace('\t', "    ")
}
