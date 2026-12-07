//! Event-driven Windows toast notification capture via `SetWinEventHook` +
//! `IUIAutomation` (works for unpackaged Win32 apps with zero extra crates).

use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, SetWinEventHook, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_TextControlTypeId, UnhookWinEvent,
    HWINEVENTHOOK,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowRect, GetWindowTextW, PostMessageW, EVENT_OBJECT_SHOW, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WM_APP,
};

pub const WM_TOAST_ARRIVED: u32 = WM_APP + 1;
pub const PAGE_SIZE: usize = 5;
pub const MAX_NOTIFS: usize = 25;
const DEDUP_WINDOW: Duration = Duration::from_secs(4);

static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);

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

/// Split raw UIA text lines extracted from a Windows toast into `(app, title, body)`.
pub fn parse_toast_lines(lines: &[String]) -> Option<(String, String, String)> {
    let clean: Vec<String> = lines.iter().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()).collect();
    match clean.as_slice() {
        [] => None,
        [only] => Some(("Notification".into(), only.clone(), String::new())),
        [a, b] => Some((a.clone(), b.clone(), String::new())),
        [a, b, rest @ ..] => Some((a.clone(), b.clone(), rest.join(" · "))),
    }
}

fn is_toast_window(hwnd: HWND) -> bool {
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut cls) };
    if n <= 0 || String::from_utf16_lossy(&cls[..n as usize]) != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    let mut title_buf = [0u16; 128];
    let tn = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    let title = if tn > 0 { String::from_utf16_lossy(&title_buf[..tn as usize]) } else { String::new() };
    let lower = title.to_lowercase();
    let looks_like_toast = lower.contains("notification") || title.contains("알림") || title.contains("通知");
    if !looks_like_toast {
        return false;
    }
    let mut r = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return false;
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    w > 100 && w < 800 && h > 40 && h < 500
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != OBJID_WINDOW.0 || hwnd.0.is_null() {
        return;
    }
    if is_toast_window(hwnd) {
        let target = TARGET_HWND.load(Ordering::Relaxed);
        if target != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_TOAST_ARRIVED, WPARAM(hwnd.0 as usize), LPARAM(0));
            }
        }
    }
}

pub struct Listener {
    hook: Option<HWINEVENTHOOK>,
    uia: Option<IUIAutomation>,
}

impl Listener {
    pub fn start(target_hwnd: HWND) -> Self {
        TARGET_HWND.store(target_hwnd.0 as isize, Ordering::Relaxed);
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let uia: Option<IUIAutomation> = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
            let hook = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(win_event_cb), 0, 0, WINEVENT_OUTOFCONTEXT);
            Self { hook: (!hook.is_invalid()).then_some(hook), uia }
        }
    }

    /// Extract visible text nodes from a toast window via UI Automation.
    pub fn read_toast(&self, toast_hwnd: HWND) -> Option<(String, String, String)> {
        let uia = self.uia.as_ref()?;
        unsafe {
            let root = uia.ElementFromHandle(toast_hwnd).ok()?;
            let cond = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TextControlTypeId.0)).ok()?;
            let arr = root.FindAll(TreeScope_Descendants, &cond).ok()?;
            let len = arr.Length().ok()?;
            let mut lines = Vec::new();
            for i in 0..len.min(12) {
                if let Ok(el) = arr.GetElement(i) {
                    if let Ok(name) = el.CurrentName() {
                        let s = name.to_string();
                        if !s.trim().is_empty() {
                            lines.push(s);
                        }
                    }
                }
            }
            parse_toast_lines(&lines)
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(h) = self.hook.take() {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_toast_lines_handles_all_counts() {
        assert_eq!(parse_toast_lines(&[]), None);
        assert_eq!(parse_toast_lines(&["Hello".into()]), Some(("Notification".into(), "Hello".into(), String::new())));
        assert_eq!(
            parse_toast_lines(&["Discord".into(), "New message".into()]),
            Some(("Discord".into(), "New message".into(), String::new()))
        );
        assert_eq!(
            parse_toast_lines(&["Discord".into(), "#general".into(), "hello   there".into(), "second".into()]),
            Some(("Discord".into(), "#general".into(), "hello there · second".into()))
        );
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
