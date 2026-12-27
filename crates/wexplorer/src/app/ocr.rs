//! Text from the screen (Win+Shift+T): the area dragged out on the frozen
//! screen is read by Windows' own OCR engine (Windows.Media.Ocr, in the
//! languages the user has installed), and the text goes on the clipboard.

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::i18n::tr;
use wex_core::{symbols, tools};
use wex_win::capture::Shot;

use super::log;
use super::osd::OsdKind;
use super::shell::Shell;

/// Text read (lParam: a `Box<Read>`).
pub const WM_WEX_OCR: u32 = WM_APP + 0x65;

pub struct Read {
    pub result: Result<String, String>,
    pub ms: f64,
}

/// `pic` enlarged by `k` (nearest pixel: sharp edges read best).
fn scaled(pic: &Shot, k: f32) -> Shot {
    if (k - 1.0).abs() < 0.01 {
        return pic.clone();
    }
    let w = ((pic.width as f32 * k).round() as u32).max(1);
    let h = ((pic.height as f32 * k).round() as u32).max(1);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let sy = ((y as f32 / k) as u32).min(pic.height - 1);
        for x in 0..w {
            let sx = ((x as f32 / k) as u32).min(pic.width - 1);
            let s = ((sy * pic.width + sx) * 4) as usize;
            let d = ((y * w + x) * 4) as usize;
            pixels[d..d + 4].copy_from_slice(&pic.pixels[s..s + 4]);
        }
    }
    Shot { width: w, height: h, pixels }
}

/// The engine for `lang` (a BCP-47 tag), else the user's languages.
fn engine(lang: &str) -> Result<OcrEngine, String> {
    if !lang.trim().is_empty() {
        let l = Language::CreateLanguage(&HSTRING::from(lang.trim())).map_err(|e| format!("language {lang}: {e}"))?;
        if OcrEngine::IsLanguageSupported(&l).unwrap_or(false) {
            return OcrEngine::TryCreateFromLanguage(&l).map_err(|e| format!("OCR for {lang}: {e}"));
        }
        log::warn(&format!("text from screen: no OCR language pack for {lang}; using the profile's"));
    }
    OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| "no OCR language is installed (Settings > Time & language)".to_owned())
}

/// Read the text in `pic`.
pub fn recognize(pic: &Shot, lang: &str) -> Result<String, String> {
    let engine = engine(lang)?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600);
    let pic = scaled(pic, tools::ocr_scale(pic.width, pic.height, max));
    let buf = CryptographicBuffer::CreateFromByteArray(&pic.pixels).map_err(|e| format!("buffer: {e}"))?;
    let bmp = SoftwareBitmap::CreateCopyFromBuffer(&buf, BitmapPixelFormat::Bgra8, pic.width as i32, pic.height as i32)
        .map_err(|e| format!("bitmap: {e}"))?;
    let result = engine.RecognizeAsync(&bmp).and_then(|op| op.join()).map_err(|e| format!("recognize: {e}"))?;
    let mut lines = Vec::new();
    for line in result.Lines().map_err(|e| e.to_string())? {
        lines.push(line.Text().map(|t| t.to_string_lossy()).unwrap_or_default());
    }
    Ok(tools::ocr_text(&lines))
}

impl Shell {
    /// Read `pic` on a worker thread; the text goes on the clipboard.
    pub fn recognize_text(&mut self, pic: Shot) {
        let lang = self.cfg.tools.ocr_language.clone();
        let notify = self.controller.0 as isize;
        std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            // WinRT on this thread.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let result = recognize(&pic, &lang);
            let read = Box::new(Read { result, ms: t0.elapsed().as_secs_f64() * 1000.0 });
            let raw = Box::into_raw(read);
            unsafe {
                if PostMessageW(Some(HWND(notify as *mut _)), WM_WEX_OCR, WPARAM(0), LPARAM(raw as isize)).is_err() {
                    drop(Box::from_raw(raw));
                }
            }
        });
    }

    pub fn text_read(&mut self, read: Read) {
        self.last_ocr = Some(read.result.clone());
        match read.result {
            Ok(text) if !text.is_empty() => {
                let copied = wex_win::clipboard::set_text(self.controller, &text);
                log::info(&format!("text from screen: {} characters in {:.0} ms, copied {copied}", text.chars().count(), read.ms));
                let note = if copied { tr("Text copied") } else { tr("Text read, but the clipboard is busy") };
                self.show_osd(OsdKind::Note(symbols::DOCUMENT_SCANNER, note.into()));
            }
            Ok(_) => {
                log::info(&format!("text from screen: none found in {:.0} ms", read.ms));
                self.show_osd(OsdKind::Note(symbols::DOCUMENT_SCANNER, tr("No text found").into()));
            }
            Err(e) => {
                log::warn(&format!("text from screen: {e}"));
                self.show_osd(OsdKind::Note(symbols::DOCUMENT_SCANNER, tr("Couldn't read text").into()));
            }
        }
    }
}
