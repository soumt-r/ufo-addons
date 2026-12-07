//! Zero-dependency Windows toast notification reader via `wpndatabase.db-wal`.
//!
//! Windows writes every toast notification (even during fullscreen VR games /
//! Focus Assist) as plain UTF-8 `<toast>…</toast>` XML into
//! `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db-wal`.
//! We check `metadata()` once per second and read only newly appended bytes.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::System::SystemInformation::GetLocalTime;

pub const PAGE_SIZE: usize = 5;
pub const MAX_NOTIFS: usize = 25;
const DEDUP_WINDOW: Duration = Duration::from_secs(4);
const MAX_READ_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub app: String,
    pub title: String,
    pub body: String,
    pub time: String,
    pub read: bool,
}

#[derive(Default)]
pub struct Inbox {
    pub items: Vec<Notice>,
    last_key: Option<(String, Instant)>,
}

impl Inbox {
    pub fn push(&mut self, app: String, title: String, body: String, time: String) -> bool {
        if title.trim().is_empty() && body.trim().is_empty() {
            return false;
        }
        let now = Instant::now();
        let key = format!("{app}\0{title}\0{body}");
        if let Some((prev, at)) = &self.last_key {
            if prev == &key && now.saturating_duration_since(*at) < DEDUP_WINDOW {
                return false;
            }
        }
        self.last_key = Some((key, now));
        self.items.insert(0, Notice { app, title, body, time, read: false });
        self.items.truncate(MAX_NOTIFS);
        true
    }

    pub fn toggle_read(&mut self, idx: usize) -> bool {
        let Some(it) = self.items.get_mut(idx) else { return false };
        it.read = !it.read;
        true
    }

    pub fn remove(&mut self, idx: usize) -> bool {
        if idx >= self.items.len() {
            return false;
        }
        self.items.remove(idx);
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.items.clear();
        true
    }

    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|n| !n.read).count()
    }
}

pub fn now_hhmm() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}

fn decode_xml_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        if let Some(semi) = rest.find(';') {
            let ent = &rest[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &rest[semi + 1..];
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(rest);
    out
}

/// Extract `(app, title, body)` tuples from raw bytes containing `<toast>…</toast>` XML.
pub fn extract_toasts(bytes: &[u8]) -> Vec<(String, String, String)> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    let mut cursor = text.as_ref();
    while let Some(start) = cursor.find("<toast") {
        cursor = &cursor[start..];
        let Some(end) = cursor.find("</toast>") else { break };
        let xml = &cursor[..end + 8];
        cursor = &cursor[end + 8..];

        let mut lines = Vec::new();
        let mut scan = xml;
        let mut app = String::from("Windows");
        while let Some(ts) = scan.find("<text") {
            scan = &scan[ts + 5..];
            let Some(gt) = scan.find('>') else { break };
            let attrs = &scan[..gt];
            scan = &scan[gt + 1..];
            let Some(te) = scan.find("</text>") else { break };
            let raw = decode_xml_entities(&scan[..te]);
            let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            scan = &scan[te + 7..];
            if clean.is_empty() {
                continue;
            }
            if attrs.contains("attribution") {
                app = clean;
            } else {
                lines.push(clean);
            }
        }
        match lines.as_slice() {
            [] => {}
            [title] => out.push((app, title.clone(), String::new())),
            [title, rest @ ..] => out.push((app, title.clone(), rest.join(" · "))),
        }
    }
    out
}

/// Watches `wpndatabase.db-wal` and yields newly appended toast notifications.
pub struct WalWatcher {
    path: PathBuf,
    last_len: u64,
    last_mtime: Option<SystemTime>,
}

impl WalWatcher {
    pub fn new() -> Self {
        let path = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Microsoft")
            .join("Windows")
            .join("Notifications")
            .join("wpndatabase.db-wal");
        let meta = std::fs::metadata(&path).ok();
        let last_len = meta.as_ref().map_or(0, |m| m.len());
        let last_mtime = meta.as_ref().and_then(|m| m.modified().ok());
        Self { path, last_len, last_mtime }
    }

    /// Check `metadata()` first; read only newly appended bytes when changed.
    pub fn poll(&mut self) -> Vec<(String, String, String)> {
        let Ok(meta) = std::fs::metadata(&self.path) else { return Vec::new() };
        let len = meta.len();
        let mtime = meta.modified().ok();
        if len == self.last_len && mtime == self.last_mtime {
            return Vec::new();
        }
        // If WAL was checkpointed/truncated, scan from the start; otherwise read only the tail.
        let start = if len < self.last_len { 0 } else { self.last_len };
        let to_read = (len.saturating_sub(start)).min(MAX_READ_BYTES);
        let seek_pos = len.saturating_sub(to_read);
        self.last_len = len;
        self.last_mtime = mtime;
        if to_read == 0 {
            return Vec::new();
        }
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE = 7
        let Ok(mut f) = OpenOptions::new().read(true).share_mode(7).open(&self.path) else {
            return Vec::new();
        };
        if f.seek(SeekFrom::Start(seek_pos)).is_err() {
            return Vec::new();
        }
        let mut buf = vec![0u8; to_read as usize];
        let Ok(n) = f.read(&mut buf) else { return Vec::new() };
        extract_toasts(&buf[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_toasts_parses_xml_and_entities() {
        let sample = b"junk<toast><visual><binding template=\"ToastText02\"><text id=\"1\">UFOverlay &amp; VR</text><text id=\"2\">Line &lt;1&gt;</text><text placement=\"attribution\">Discord</text></binding></visual></toast>tail";
        let got = extract_toasts(sample);
        assert_eq!(got, vec![("Discord".into(), "UFOverlay & VR".into(), "Line <1>".into())]);
    }

    #[test]
    fn inbox_dedups_and_tracks_unread() {
        let mut inbox = Inbox::default();
        assert!(inbox.push("Discord".into(), "Ping".into(), "hi".into(), "12:00".into()));
        assert!(!inbox.push("Discord".into(), "Ping".into(), "hi".into(), "12:00".into()));
        assert_eq!(inbox.unread_count(), 1);
        assert!(inbox.toggle_read(0));
        assert_eq!(inbox.unread_count(), 0);
        assert!(inbox.remove(0));
        assert!(inbox.items.is_empty());
    }
}
