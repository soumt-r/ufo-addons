//! Event-driven Win32 clipboard reader/writer and deduplicated text history.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};

pub const WM_CLIPBOARDUPDATE: u32 = 0x031D;
pub const PAGE_SIZE: usize = 6;
pub const MAX_RECENT: usize = 6;
pub const MAX_SAVED: usize = 60;
const CF_UNICODETEXT: u32 = 13;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub raw: String,
    pub preview: String,
    pub meta: String,
}

impl Entry {
    pub fn new(raw: String) -> Self {
        let preview = make_preview(&raw);
        let chars = raw.chars().count();
        let lines = raw.lines().count().max(1);
        let meta = if lines > 1 { format!("{chars}ch · {lines}L") } else { format!("{chars}ch") };
        Self { raw, preview, meta }
    }
}

/// Flatten newlines and collapse runs of whitespace into a single readable line.
pub fn make_preview(raw: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for ch in raw.trim().chars() {
        if ch.is_whitespace() {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(ch);
            space = false;
        }
        if out.chars().count() >= 64 {
            out.push('…');
            break;
        }
    }
    out
}

pub struct History {
    pub items: Vec<Entry>,
    /// Index currently matching the system clipboard (0 after a fresh copy/select).
    pub active: Option<usize>,
    max_items: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::new(MAX_RECENT)
    }
}

impl History {
    pub fn new(max_items: usize) -> Self {
        Self { items: Vec::new(), active: None, max_items }
    }

    /// Insert or promote `text` to the top. Returns true if history changed.
    pub fn push(&mut self, text: String) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        if let Some(pos) = self.items.iter().position(|e| e.raw == text) {
            if pos == 0 && self.active == Some(0) {
                return false;
            }
            let e = self.items.remove(pos);
            self.items.insert(0, e);
            self.active = Some(0);
            return true;
        }
        self.items.insert(0, Entry::new(text));
        self.items.truncate(self.max_items);
        self.active = Some(0);
        true
    }

    pub fn remove(&mut self, idx: usize) -> bool {
        if idx >= self.items.len() {
            return false;
        }
        self.items.remove(idx);
        self.active = match self.active {
            Some(a) if a == idx => None,
            Some(a) if a > idx => Some(a - 1),
            other => other,
        };
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.items.clear();
        self.active = None;
        true
    }

    pub fn contains(&self, raw: &str) -> bool {
        self.items.iter().any(|e| e.raw == raw)
    }

    /// Toggle `raw` in a saved list (add if missing, remove if present).
    pub fn toggle(&mut self, raw: String) -> bool {
        if let Some(pos) = self.items.iter().position(|e| e.raw == raw) {
            self.remove(pos);
            return true;
        }
        self.push(raw)
    }
}

pub fn saved_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("ufo_clip_saved.txt")))
        .unwrap_or_else(|| PathBuf::from("ufo_clip_saved.txt"))
}

fn escape_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn encode_saved(items: &[Entry]) -> String {
    let mut out = String::from("# UfoClip saved items\n");
    for e in items {
        out.push_str(&escape_line(&e.raw));
        out.push('\n');
    }
    out
}

pub fn decode_saved(txt: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for line in txt.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let raw = unescape_line(line);
        if !raw.trim().is_empty() && !out.iter().any(|e: &Entry| e.raw == raw) {
            out.push(Entry::new(raw));
            if out.len() >= MAX_SAVED {
                break;
            }
        }
    }
    out
}

pub fn load_saved(path: &Path) -> History {
    let items = std::fs::read_to_string(path).map(|t| decode_saved(&t)).unwrap_or_default();
    History { items, active: None, max_items: MAX_SAVED }
}

pub fn save_saved(path: &Path, history: &History) {
    let _ = std::fs::write(path, encode_saved(&history.items));
}

pub fn register_listener(hwnd: HWND) {
    unsafe {
        let _ = AddClipboardFormatListener(hwnd);
    }
}

fn open_clipboard_retry(hwnd: HWND) -> bool {
    for _ in 0..4 {
        if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

/// Read current UTF-16 text from the Windows clipboard, if any.
pub fn read_text(hwnd: HWND) -> Option<String> {
    if !open_clipboard_retry(hwnd) {
        return None;
    }
    let result = unsafe {
        GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
            let hg = HGLOBAL(h.0);
            let bytes = GlobalSize(hg);
            let ptr = GlobalLock(hg) as *const u16;
            if ptr.is_null() || bytes < 2 {
                return None;
            }
            let max_u16 = bytes / 2;
            let slice = std::slice::from_raw_parts(ptr, max_u16);
            let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let s = String::from_utf16_lossy(&slice[..len]);
            let _ = GlobalUnlock(hg);
            Some(s)
        })
    };
    unsafe {
        let _ = CloseClipboard();
    }
    result
}

/// Write UTF-16 text to the Windows clipboard.
pub fn write_text(hwnd: HWND, text: &str) -> bool {
    if !open_clipboard_retry(hwnd) {
        return false;
    }
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * 2;
    let ok = unsafe {
        if EmptyClipboard().is_err() {
            false
        } else if let Ok(hg) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            let dst = GlobalLock(hg) as *mut u16;
            if dst.is_null() {
                let _ = GlobalFree(Some(hg));
                false
            } else {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                let _ = GlobalUnlock(hg);
                if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hg.0))).is_ok() {
                    true
                } else {
                    let _ = GlobalFree(Some(hg));
                    false
                }
            }
        } else {
            false
        }
    };
    unsafe {
        let _ = CloseClipboard();
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_deduplicates_promotes_and_caps() {
        let mut h = History::default();
        assert!(!h.push("   \n\t  ".into()));
        for i in 0..8 {
            assert!(h.push(format!("item {i}")));
        }
        assert_eq!(h.items.len(), MAX_RECENT);
        assert_eq!(h.items[0].raw, "item 7");
        // Promoting an older item moves it to the top without duplicating.
        assert!(h.push("item 4".into()));
        assert_eq!(h.items.len(), MAX_RECENT);
        assert_eq!(h.items[0].raw, "item 4");
        assert_eq!(h.active, Some(0));
        // Duplicate of top item is a no-op.
        assert!(!h.push("item 4".into()));
    }

    #[test]
    fn history_remove_and_clear_update_active() {
        let mut h = History::default();
        h.push("a".into());
        h.push("b".into());
        h.active = Some(1);
        assert!(h.remove(0));
        assert_eq!(h.active, Some(0));
        assert!(h.remove(0));
        assert_eq!(h.active, None);
        assert!(!h.clear());
    }

    #[test]
    fn preview_flattens_whitespace_and_truncates() {
        assert_eq!(make_preview("  hello\r\n   world\t! "), "hello world !");
        let long = "a".repeat(80);
        assert!(make_preview(&long).ends_with('…'));
    }

    #[test]
    fn saved_encode_decode_preserves_newlines_and_backslashes() {
        let items = vec![Entry::new("line1\r\nline2\\path".into()), Entry::new("한글 스니펫".into())];
        let back = decode_saved(&encode_saved(&items));
        assert_eq!(back, items);
    }
}
