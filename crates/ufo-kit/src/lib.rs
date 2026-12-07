//! Lightweight Win32 + Direct2D/DXGI flip-model host for UFOverlay add-ons.
//!
//! Handles off-screen window placement, per-monitor DPI awareness,
//! `UFOverlay.Pointer` two-hand input (with desktop mouse fallback), message
//! coalescing, and on-demand redraws (`Present(0, 0)`).

pub mod theme;

use std::cell::RefCell;

use windows::core::{w, Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

pub use windows::Win32::Foundation::{LPARAM as WinLparam, WPARAM as WinWparam};
pub use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
pub use windows::Win32::Graphics::Dxgi::IDXGIAdapter3;

const CLASS_PREFIX: &str = "UFOverlay.Addon.";
const WM_MOUSELEAVE: u32 = 0x02A3;
const EV_MOVE: usize = 1;
const EV_DOWN: usize = 2;
const EV_UP: usize = 3;
const EV_WHEEL: usize = 4;
const EV_LEAVE: usize = 5;

/// Window creation parameters for an add-on.
pub struct WindowConfig {
    /// Suffix appended to `UFOverlay.Addon.` for the Win32 class name.
    pub class_suffix: &'static str,
    /// Window title shown in UFOverlay's Add-ons menu.
    pub title: &'static str,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerId {
    Mouse = 0,
    Left = 1,
    Right = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    Move,
    Down { right: bool },
    Up { right: bool },
    Wheel { delta: i32 },
    Leave,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    pub id: PointerId,
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
    pub held_left: bool,
    pub held_right: bool,
}

/// Text alignment helper for `Gfx::text_aligned`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Shared Direct2D / DirectWrite drawing surface.
pub struct Gfx {
    pub rt: ID2D1DeviceContext,
    pub swap: IDXGISwapChain1,
    pub brush: ID2D1SolidColorBrush,
    pub round_style: ID2D1StrokeStyle,
    pub adapter: Option<IDXGIAdapter3>,
    pub title: IDWriteTextFormat,
    pub headline: IDWriteTextFormat,
    pub body: IDWriteTextFormat,
    pub small: IDWriteTextFormat,
    pub value: IDWriteTextFormat,
    pub big: IDWriteTextFormat,
}

impl Gfx {
    pub fn fill_round_rect(&self, r: D2D_RECT_F, radius: f32, color: D2D1_COLOR_F) {
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&color);
            self.rt.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    pub fn stroke_round_rect(&self, r: D2D_RECT_F, radius: f32, width: f32, color: D2D1_COLOR_F) {
        let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, color: D2D1_COLOR_F) {
        use windows_numerics::Vector2;
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, &self.brush, width, None);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, color: D2D1_COLOR_F) {
        use windows_numerics::Vector2;
        let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&color);
            self.rt.FillEllipse(&e, &self.brush);
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, radius: f32, width: f32, color: D2D1_COLOR_F) {
        use windows_numerics::Vector2;
        let e = D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&color);
            self.rt.DrawEllipse(&e, &self.brush, width, None);
        }
    }

    /// Smooth round-capped polyline (also draws a dot when `pts.len() == 1`).
    pub fn polyline(&self, pts: &[(f32, f32)], width: f32, color: D2D1_COLOR_F) {
        use windows_numerics::Vector2;
        match pts {
            [] => {}
            &[(x, y)] => self.fill_circle(x, y, width / 2.0, color),
            _ => unsafe {
                self.brush.SetColor(&color);
                for w in pts.windows(2) {
                    self.rt.DrawLine(
                        Vector2 { X: w[0].0, Y: w[0].1 },
                        Vector2 { X: w[1].0, Y: w[1].1 },
                        &self.brush,
                        width,
                        &self.round_style,
                    );
                }
            },
        }
    }

    pub fn text(&self, s: &str, fmt: &IDWriteTextFormat, r: D2D_RECT_F, color: D2D1_COLOR_F) {
        self.text_aligned(s, fmt, r, color, Align::Left);
    }

    pub fn text_aligned(&self, s: &str, fmt: &IDWriteTextFormat, r: D2D_RECT_F, color: D2D1_COLOR_F, align: Align) {
        let a = match align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let _ = fmt.SetTextAlignment(a);
            self.brush.SetColor(&color);
            self.rt.DrawText(&wide, fmt, &r, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        }
    }

    /// Horizontal progress bar with rounded pill track & fill.
    pub fn progress_bar(&self, r: D2D_RECT_F, ratio: f32, track: D2D1_COLOR_F, fill: D2D1_COLOR_F) {
        let h = (r.bottom - r.top).max(1.0);
        let rad = h / 2.0;
        self.fill_round_rect(r, rad, track);
        let clamped = ratio.clamp(0.0, 1.0);
        let fw = ((r.right - r.left) * clamped).max(if clamped > 0.0 { h } else { 0.0 });
        if fw > 0.0 {
            let fr = D2D_RECT_F { left: r.left, top: r.top, right: (r.left + fw).min(r.right), bottom: r.bottom };
            self.fill_round_rect(fr, rad, fill);
        }
    }

    /// Lightweight polyline sparkline inside `r`, mapping `0.0..=1.0` values.
    pub fn sparkline(&self, r: D2D_RECT_F, samples: &[f32], stroke_w: f32, color: D2D1_COLOR_F) {
        use windows_numerics::Vector2;
        if samples.len() < 2 {
            return;
        }
        let w = (r.right - r.left).max(1.0);
        let h = (r.bottom - r.top).max(1.0);
        let step = w / (samples.len() - 1) as f32;
        let pt = |i: usize, v: f32| Vector2 { X: r.left + i as f32 * step, Y: r.bottom - v.clamp(0.0, 1.0) * h };
        unsafe {
            self.brush.SetColor(&color);
            for i in 1..samples.len() {
                self.rt.DrawLine(pt(i - 1, samples[i - 1]), pt(i, samples[i]), &self.brush, stroke_w, None);
            }
        }
    }
}

/// Context passed into `Addon` callbacks.
pub struct Ctx {
    pub hwnd: HWND,
    pub width: f32,
    pub height: f32,
    pub onscreen: bool,
    dirty: bool,
    adapter: Option<IDXGIAdapter3>,
}

impl Ctx {
    pub fn request_redraw(&mut self) {
        self.dirty = true;
    }

    pub fn set_timer(&self, id: usize, ms: u32) {
        unsafe {
            let _ = SetTimer(Some(self.hwnd), id, ms, None);
        }
    }

    pub fn kill_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), id);
        }
    }

    /// DXGI adapter backing the swap chain (for VRAM queries without creating another device).
    pub fn dxgi_adapter(&self) -> Option<&IDXGIAdapter3> {
        self.adapter.as_ref()
    }
}

/// Implement this trait to build a lightweight UFOverlay add-on.
pub trait Addon {
    fn on_init(&mut self, _ctx: &mut Ctx) {}
    fn on_pointer(&mut self, _ctx: &mut Ctx, _ev: PointerEvent) -> bool {
        false
    }
    fn on_timer(&mut self, _ctx: &mut Ctx, _id: usize) -> bool {
        false
    }
    fn on_raw_msg(&mut self, _ctx: &mut Ctx, _msg: u32, _wp: WPARAM, _lp: LPARAM) -> Option<bool> {
        None
    }
    fn draw(&mut self, g: &Gfx, w: f32, h: f32);
}

struct Host {
    addon: Box<dyn Addon>,
    ctx: Ctx,
    gfx: Option<Gfx>,
    w: i32,
    h: i32,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

fn pointer_msg() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("UFOverlay.Pointer")) })
}

fn xy(lp: LPARAM) -> (f32, f32) {
    (((lp.0 & 0xffff) as i16) as f32, (((lp.0 >> 16) & 0xffff) as i16) as f32)
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Check whether our parent process is `ufoverlay.exe`.
fn launched_by_ufoverlay() -> bool {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let my_pid = GetCurrentProcessId();
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut parent_pid = None;
        let mut names: Vec<(u32, String)> = Vec::new();
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if entry.th32ProcessID == my_pid {
                    parent_pid = Some(entry.th32ParentProcessID);
                }
                names.push((entry.th32ProcessID, name));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        let Some(ppid) = parent_pid else { return false };
        names.iter().any(|(pid, name)| *pid == ppid && name.eq_ignore_ascii_case("ufoverlay.exe"))
    }
}

/// Ask before running standalone (off-screen add-ons are invisible without UFOverlay).
fn confirm_standalone(title: &str) -> bool {
    let body = format!(
        "{title} is a UFOverlay add-on.\n\
         Normally UFOverlay starts it automatically when enabled under Settings \u{2192} Add-ons. \
         Without UFOverlay running, it will not appear anywhere on screen.\n\n\
         Run it directly anyway?"
    );
    let body_w = wide_nul(&body);
    let title_w = wide_nul(title);
    let res = unsafe { MessageBoxW(None, PCWSTR(body_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) };
    res == IDYES
}

unsafe fn pick_family(dw: &IDWriteFactory, names: &[PCWSTR]) -> PCWSTR {
    let mut coll = None;
    if unsafe { dw.GetSystemFontCollection(&mut coll, false) }.is_ok() {
        if let Some(coll) = coll {
            for &n in names {
                let (mut idx, mut found) = (0u32, BOOL(0));
                if unsafe { coll.FindFamilyName(n, &mut idx, &mut found) }.is_ok() && found.as_bool() {
                    return n;
                }
            }
        }
    }
    *names.last().unwrap()
}

unsafe fn text_format(dw: &IDWriteFactory, family: PCWSTR, weight: i32, size: f32) -> IDWriteTextFormat {
    unsafe {
        let f = dw
            .CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("ko-kr"),
            )
            .expect("CreateTextFormat");
        let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        f
    }
}

unsafe fn make_gfx(hwnd: HWND, w: u32, h: u32) -> Gfx {
    unsafe {
        let mut dev = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )
        .expect("D3D11CreateDevice");
        let dev: ID3D11Device = dev.unwrap();
        let dxgi_dev: IDXGIDevice = dev.cast().expect("IDXGIDevice");
        let adapter: Option<IDXGIAdapter3> = dxgi_dev.GetAdapter().ok().and_then(|a| a.cast::<IDXGIAdapter3>().ok());
        let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory1().expect("CreateDXGIFactory1");
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            ..Default::default()
        };
        let swap = dxgi_factory.CreateSwapChainForHwnd(&dev, hwnd, &desc, None, None).expect("CreateSwapChainForHwnd");
        let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).expect("D2D1CreateFactory");
        let rt =
            d2d.CreateDevice(&dxgi_dev).and_then(|d| d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)).expect("D2D device context");
        let surface: IDXGISurface = swap.GetBuffer(0).expect("GetBuffer");
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let target = rt.CreateBitmapFromDxgiSurface(&surface, Some(&props)).expect("target bitmap");
        rt.SetTarget(&target);
        rt.SetDpi(96.0, 96.0);
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = rt.CreateSolidColorBrush(&theme::rgb(theme::TEXT_PRIMARY), None).expect("brush");
        let style_props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        let round_style = d2d.CreateStrokeStyle(&style_props, None).expect("CreateStrokeStyle").into();
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).expect("DWriteCreateFactory");
        let sans = pick_family(&dw, &[w!("Pretendard JP"), w!("Pretendard"), w!("Segoe UI")]);
        let mono = pick_family(&dw, &[w!("Cascadia Mono"), w!("Consolas"), w!("Segoe UI")]);
        Gfx {
            title: text_format(&dw, sans, 700, 16.0),
            headline: text_format(&dw, sans, 600, 14.0),
            body: text_format(&dw, sans, 400, 13.0),
            small: text_format(&dw, sans, 500, 11.5),
            value: text_format(&dw, mono, 600, 20.0),
            big: text_format(&dw, mono, 700, 44.0),
            rt,
            swap,
            brush,
            round_style,
            adapter,
        }
    }
}

fn draw_now() {
    HOST.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return };
        let Some(host) = slot.as_mut() else { return };
        host.ctx.dirty = false;
        let Some(g) = host.gfx.as_ref() else { return };
        unsafe {
            g.rt.BeginDraw();
            host.addon.draw(g, host.w as f32, host.h as f32);
            let _ = g.rt.EndDraw(None, None);
            let _ = g.swap.Present(0, DXGI_PRESENT(0));
        }
    });
}

fn dispatch_pointer(ev: PointerEvent) {
    HOST.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return };
        let Some(host) = slot.as_mut() else { return };
        if host.addon.on_pointer(&mut host.ctx, ev) {
            host.ctx.dirty = true;
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == pointer_msg() {
        let w = wp.0;
        let id = if (w & 0xf) == 0 { PointerId::Left } else { PointerId::Right };
        let ev_code = (w >> 4) & 0xf;
        let held = (w >> 8) & 0xf;
        let changed = (w >> 12) & 0xf;
        let delta = ((w >> 16) as u16 as i16) as i32;
        let (x, y) = xy(lp);
        let kind = match ev_code {
            EV_MOVE => Some(PointerKind::Move),
            EV_DOWN => Some(PointerKind::Down { right: changed == 2 }),
            EV_UP => Some(PointerKind::Up { right: changed == 2 }),
            EV_WHEEL => Some(PointerKind::Wheel { delta }),
            EV_LEAVE => Some(PointerKind::Leave),
            _ => None,
        };
        if let Some(kind) = kind {
            dispatch_pointer(PointerEvent { id, kind, x, y, held_left: held & 1 != 0, held_right: held & 2 != 0 });
        }
        return LRESULT(0);
    }

    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let (x, y) = xy(lp);
            let mk = wp.0;
            dispatch_pointer(PointerEvent {
                id: PointerId::Mouse,
                kind: PointerKind::Move,
                x,
                y,
                held_left: mk & 0x0001 != 0,
                held_right: mk & 0x0002 != 0,
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (x, y) = xy(lp);
            let right = msg == WM_RBUTTONDOWN;
            let mk = wp.0;
            dispatch_pointer(PointerEvent {
                id: PointerId::Mouse,
                kind: PointerKind::Down { right },
                x,
                y,
                held_left: (mk & 0x0001 != 0) || !right,
                held_right: (mk & 0x0002 != 0) || right,
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (x, y) = xy(lp);
            let right = msg == WM_RBUTTONUP;
            let mk = wp.0;
            dispatch_pointer(PointerEvent {
                id: PointerId::Mouse,
                kind: PointerKind::Up { right },
                x,
                y,
                held_left: mk & 0x0001 != 0,
                held_right: mk & 0x0002 != 0,
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) as u16 as i16) as i32;
            let (x, y) = xy(lp);
            let mk = wp.0;
            dispatch_pointer(PointerEvent {
                id: PointerId::Mouse,
                kind: PointerKind::Wheel { delta },
                x,
                y,
                held_left: mk & 0x0001 != 0,
                held_right: mk & 0x0002 != 0,
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            dispatch_pointer(PointerEvent {
                id: PointerId::Mouse,
                kind: PointerKind::Leave,
                x: -1.0,
                y: -1.0,
                held_left: false,
                held_right: false,
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            HOST.with(|cell| {
                if let Ok(mut slot) = cell.try_borrow_mut() {
                    if let Some(host) = slot.as_mut() {
                        if host.addon.on_timer(&mut host.ctx, wp.0) {
                            host.ctx.dirty = true;
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
                let _ = EndPaint(hwnd, &ps);
            }
            HOST.with(|cell| {
                if let Ok(mut slot) = cell.try_borrow_mut() {
                    if let Some(host) = slot.as_mut() {
                        host.ctx.dirty = true;
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {
            // Re-entrant Win32 messages (e.g. WM_DESTROYCLIPBOARD during EmptyClipboard)
            // arrive while HOST is already borrowed; fall through safely to DefWindowProcW.
            let handled = HOST.with(|cell| {
                let mut slot = cell.try_borrow_mut().ok()?;
                let host = slot.as_mut()?;
                let dirty = host.addon.on_raw_msg(&mut host.ctx, msg, wp, lp)?;
                if dirty {
                    host.ctx.dirty = true;
                }
                Some(())
            });
            if handled.is_some() {
                return LRESULT(0);
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Start an add-on window and run its event loop until closed.
pub fn run<A: Addon + 'static>(cfg: WindowConfig, addon: A) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let onscreen = args.iter().any(|a| a == "--onscreen");
    let mouse_only = args.iter().any(|a| a == "--mouse-only");

    if !onscreen && !launched_by_ufoverlay() && !confirm_standalone(cfg.title) {
        return;
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let class_name = format!("{CLASS_PREFIX}{}", cfg.class_suffix);
        let class_w = wide_nul(&class_name);
        let title_w = wide_nul(cfg.title);

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let (x, y) = if onscreen {
            (120, 120)
        } else {
            let right = GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN) + 100;
            (right + 200, top)
        };
        let ex = if onscreen { WS_EX_TOPMOST } else { WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE };
        let hwnd = CreateWindowExW(
            ex,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            cfg.width,
            cfg.height,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("CreateWindowExW");

        if !mouse_only {
            let _ = SetPropW(hwnd, w!("UFOverlay.Pointer"), Some(HANDLE(1 as _)));
        }

        let gfx = make_gfx(hwnd, cfg.width as u32, cfg.height as u32);
        let adapter = gfx.adapter.clone();
        let ctx = Ctx { hwnd, width: cfg.width as f32, height: cfg.height as f32, onscreen, dirty: true, adapter };

        HOST.with_borrow_mut(|slot| {
            let mut host = Host { addon: Box::new(addon), ctx, gfx: Some(gfx), w: cfg.width, h: cfg.height };
            host.addon.on_init(&mut host.ctx);
            *slot = Some(host);
        });

        // Paint the first frame immediately (off-screen windows receive no WM_PAINT).
        draw_now();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            // Coalesce bursts of pointer moves into a single draw.
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let dirty = HOST.with_borrow(|slot| slot.as_ref().is_some_and(|h| h.ctx.dirty));
            if dirty {
                draw_now();
            }
        }
    }
}
