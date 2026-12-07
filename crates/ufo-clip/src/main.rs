//! UFO Clip — 100% event-driven clipboard history add-on for UFOverlay.
//!
//! Uses `AddClipboardFormatListener` (zero polling, zero idle CPU). Tap any
//! row to restore it to the system clipboard; right-click to delete an item.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clip;

use std::time::{Duration, Instant};

use clip::{History, MAX_ITEMS, WM_CLIPBOARDUPDATE};
use ufo_kit::theme::{self, rgb, rgba};
use ufo_kit::{Addon, Align, Ctx, Gfx, PointerEvent, PointerKind, WinLparam, WinWparam, WindowConfig, D2D_RECT_F};

const W: i32 = 440;
const H: i32 = 382;
const PAD: f32 = 16.0;
const HEADER_H: f32 = 28.0;
const ROW_H: f32 = 46.0;
const ROW_GAP: f32 = 8.0;
const TIMER_FLASH: usize = 1;
const FLASH_DUR: Duration = Duration::from_millis(220);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Clear,
    Row(usize),
}

fn clear_rect() -> D2D_RECT_F {
    let right = W as f32 - PAD;
    D2D_RECT_F { left: right - 64.0, top: PAD + 1.0, right, bottom: PAD + HEADER_H - 1.0 }
}

fn row_rect(i: usize) -> D2D_RECT_F {
    let top = PAD + HEADER_H + 12.0 + i as f32 * (ROW_H + ROW_GAP);
    D2D_RECT_F { left: PAD, top, right: W as f32 - PAD, bottom: top + ROW_H }
}

fn hit_test(x: f32, y: f32, count: usize) -> Option<Hit> {
    let cr = clear_rect();
    if x >= cr.left && x < cr.right && y >= cr.top && y < cr.bottom {
        return Some(Hit::Clear);
    }
    for i in 0..count {
        let r = row_rect(i);
        if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
            return Some(Hit::Row(i));
        }
    }
    None
}

#[derive(Default)]
struct UfoClip {
    history: History,
    hover: [Option<Hit>; 3],
    flash: Option<(usize, Instant)>,
    /// Ignore the WM_CLIPBOARDUPDATE fired by our own `write_text`.
    ignore_next_update: bool,
}

impl Addon for UfoClip {
    fn on_init(&mut self, ctx: &mut Ctx) {
        clip::register_listener(ctx.hwnd);
        if let Some(txt) = clip::read_text(ctx.hwnd) {
            self.history.push(txt);
        }
    }

    fn on_raw_msg(&mut self, ctx: &mut Ctx, msg: u32, _wp: WinWparam, _lp: WinLparam) -> Option<bool> {
        if msg != WM_CLIPBOARDUPDATE {
            return None;
        }
        if self.ignore_next_update {
            self.ignore_next_update = false;
            return Some(false);
        }
        let changed = clip::read_text(ctx.hwnd).is_some_and(|txt| self.history.push(txt));
        Some(changed)
    }

    fn on_timer(&mut self, ctx: &mut Ctx, id: usize) -> bool {
        if id == TIMER_FLASH {
            ctx.kill_timer(TIMER_FLASH);
            if self.flash.take().is_some() {
                return true;
            }
        }
        false
    }

    fn on_pointer(&mut self, ctx: &mut Ctx, ev: PointerEvent) -> bool {
        let p = ev.id as usize;
        let count = self.history.items.len();
        match ev.kind {
            PointerKind::Move => {
                let h = hit_test(ev.x, ev.y, count);
                std::mem::replace(&mut self.hover[p], h) != h
            }
            PointerKind::Leave => self.hover[p].take().is_some(),
            PointerKind::Down { right } => match hit_test(ev.x, ev.y, count) {
                Some(Hit::Clear) if !right => self.history.clear(),
                Some(Hit::Row(i)) if right => self.history.remove(i),
                Some(Hit::Row(i)) => {
                    if let Some(entry) = self.history.items.get(i) {
                        self.ignore_next_update = true;
                        if clip::write_text(ctx.hwnd, &entry.raw) {
                            self.history.active = Some(i);
                            self.flash = Some((i, Instant::now() + FLASH_DUR));
                            ctx.set_timer(TIMER_FLASH, FLASH_DUR.as_millis() as u32);
                            return true;
                        }
                        self.ignore_next_update = false;
                    }
                    false
                }
                _ => false,
            },
            PointerKind::Up { .. } | PointerKind::Wheel { .. } => false,
        }
    }

    fn draw(&mut self, g: &Gfx, w: f32, h: f32) {
        unsafe { g.rt.Clear(Some(&rgb(theme::BG_WINDOW))) };
        let now = Instant::now();

        // Header
        let title_r = D2D_RECT_F { left: PAD, top: PAD, right: w - PAD - 130.0, bottom: PAD + HEADER_H };
        g.text("UFO Clip", &g.title, title_r, rgb(theme::TEXT_PRIMARY));

        let cnt_r = D2D_RECT_F { left: w - PAD - 130.0, top: PAD, right: w - PAD - 72.0, bottom: PAD + HEADER_H };
        g.text_aligned(&format!("{} / {MAX_ITEMS}", self.history.items.len()), &g.small, cnt_r, rgb(theme::TEXT_SECONDARY), Align::Right);

        let cr = clear_rect();
        let clear_hover = self.hover.contains(&Some(Hit::Clear));
        let has_items = !self.history.items.is_empty();
        g.fill_round_rect(cr, theme::RADIUS_SM, rgb(if clear_hover && has_items { theme::SURFACE_3 } else { theme::SURFACE_2 }));
        if clear_hover && has_items {
            g.stroke_round_rect(cr, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
        }
        g.text_aligned("Clear", &g.small, cr, rgb(if has_items { theme::TEXT_PRIMARY } else { theme::TEXT_MUTED }), Align::Center);

        if self.history.items.is_empty() {
            let empty_r = D2D_RECT_F { left: PAD, top: PAD + HEADER_H + 12.0, right: w - PAD, bottom: h - PAD };
            g.fill_round_rect(empty_r, theme::RADIUS_MD, rgb(theme::SURFACE_1));
            g.text_aligned("복사(Ctrl+C)하면 여기에 기록됩니다", &g.body, empty_r, rgb(theme::TEXT_SECONDARY), Align::Center);
            return;
        }

        for (i, entry) in self.history.items.iter().enumerate() {
            let r = row_rect(i);
            let hovered = self.hover.contains(&Some(Hit::Row(i)));
            let flashing = self.flash.is_some_and(|(fi, until)| fi == i && now < until);
            let active = self.history.active == Some(i);

            let surface = if flashing {
                theme::MINT
            } else if hovered {
                theme::SURFACE_2
            } else {
                theme::SURFACE_1
            };
            g.fill_round_rect(r, theme::RADIUS_MD, rgb(surface));
            if !flashing {
                let inset = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
                let border = if active { rgba(theme::MINT, 0.55) } else { rgba(theme::HAIRLINE.0, theme::HAIRLINE.1) };
                g.stroke_round_rect(inset, theme::RADIUS_MD - 0.5, if active { 1.5 } else { 1.0 }, border);
            }
            if hovered {
                g.stroke_round_rect(r, theme::RADIUS_MD, 1.8, rgb(theme::FOCUS_RING));
            }

            // Index badge on the left
            let badge = D2D_RECT_F { left: r.left + 10.0, top: r.top + 11.0, right: r.left + 34.0, bottom: r.bottom - 11.0 };
            let (b_bg, b_fg) = if flashing {
                (theme::ON_ACCENT, theme::MINT)
            } else if active {
                (theme::MINT, theme::ON_ACCENT)
            } else {
                (theme::SURFACE_3, theme::TEXT_SECONDARY)
            };
            g.fill_round_rect(badge, 6.0, rgb(b_bg));
            g.text_aligned(&(i + 1).to_string(), &g.small, badge, rgb(b_fg), Align::Center);

            // Preview text & metadata
            let text_col = if flashing { theme::ON_ACCENT } else { theme::TEXT_PRIMARY };
            let meta_col = if flashing { theme::ON_ACCENT } else { theme::TEXT_MUTED };
            let txt_r = D2D_RECT_F { left: r.left + 44.0, top: r.top + 4.0, right: r.right - 78.0, bottom: r.bottom - 4.0 };
            g.text(&entry.preview, &g.body, txt_r, rgb(text_col));

            let meta_r = D2D_RECT_F { left: r.right - 76.0, top: r.top + 4.0, right: r.right - 12.0, bottom: r.bottom - 4.0 };
            g.text_aligned(&entry.meta, &g.small, meta_r, rgb(meta_col), Align::Right);
        }
    }
}

fn main() {
    ufo_kit::run(WindowConfig { class_suffix: "UfoClip", title: "UFO Clip", width: W, height: H }, UfoClip::default());
}
