//! Notes that stick to things (M22): documents, folders, apps and sites.

use windows::Win32::Foundation::HWND;

use super::shell::Shell;

impl Shell {
    /// Notes for the palette to search.
    pub fn note_refs(&mut self) -> Vec<wex_core::palette::NoteRef> {
        Vec::new()
    }

    /// Add a note to the window in front (or `prev`), with `text`.
    pub fn add_note_here(&mut self, _on: Option<(HWND, String)>) {}

    pub fn open_note(&mut self, _id: u64) {}

    pub fn open_notes_list(&mut self) {}

    pub fn notes_renamed(&mut self, _from: &str, _to: &str) {}
}
