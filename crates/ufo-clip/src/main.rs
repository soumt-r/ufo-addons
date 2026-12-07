//! UFO Clip — 100% event-driven clipboard history & saved snippets for UFOverlay.
//!
//! Uses `AddClipboardFormatListener` (zero polling, zero idle CPU).
//! - Recent tab: last 6 copied texts; star any row to keep it in Saved.
//! - Saved tab: persistent pinned snippets stored in `ufo_clip_saved.txt`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clip;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clip::{History, MAX_ITEMS, WM_CLIPBOARDUPDATE};
use ufo_kit::theme::{self, rgb, rgba};
use ufo_kit::{Addon, Align, Ctx, Gfx, PointerEvent, PointerKind, WinLparam, WinWparam, WindowConfig, D2D_RECT_F};

const W: i32 = 440;
const H: i32 = 418;
const PAD: f32 = 16.0;
const HEADER_H: f32 = 28.0;
const TABS_Y: f32 = PAD + HEADER_H + 10.0;
const TABS_H: f32 = 30.0;
const ROWS_Y: f32 = TABS_Y + TABS_H + 10.0;
const ROW_H: f32 = 46.0;
const ROW_GAP: f32 = 8.0;
const STAR_W: f32 = 34.0;
const TIMER_FLASH: usize = 1;
const FLASH_DUR: Duration = Duration::from_millis(220);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Recent,
    Saved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Clear,
    Tab(Tab),
    Row(usize),
    Star(usize),
}

fn clear_rect() -> D2D_RECT_F {
    let right = W as f32 - PAD;
    D2D_RECT_F { left: right - 64.0, top: PAD + 1.0, right, bottom: PAD + HEADER_H - 1.0 }
}

fn tab_rect(t: Tab) -> D2D_RECT_F {
    let gap = 8.0;
    let bw = (W as f32 - PAD * 2.0 - gap) / 2.0;
    let left = match t {
        Tab::Recent => PAD,
        Tab::Saved => PAD + bw + gap,
    };
    D2D_RECT_F { left, top: TABS_Y, right: left + bw, bottom: TABS_Y + TABS_H }
}

fn row_rect(i: usize) -> D2D_RECT_F {
    let top = ROWS_Y + i as f32 * (ROW_H + ROW_GAP);
    D2D_RECT_F { left: PAD, top, right: W as f32 - PAD, bottom: top + ROW_H }
}

fn star_rect(r: D2D_RECT_F) -> D2D_RECT_F {
    D2D_RECT_F { left: r.right - STAR_W - 6.0, top: r.top + 6.0, right: r.right - 6.0, bottom: r.bottom - 6.0 }
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(x: f32, y: f32, count: usize) -> Option<Hit> {
    if contains(clear_rect(), x, y) {
        return Some(Hit::Clear);
    }
    for t in [Tab::Recent, Tab::Saved] {
        if contains(tab_rect(t), x, y) {
            return Some(Hit::Tab(t));
        }
    }
    for i in 0..count {
        let r = row_rect(i);
        if contains(r, x, y) {
            return Some(if contains(star_rect(r), x, y) { Hit::Star(i) } else { Hit::Row(i) });
        }
    }
    None
}

struct UfoClip {
    tab: Tab,
    recent: History,
    saved: History,
    saved_file: PathBuf,
    hover: [Option<Hit>; 3],
    flash: Option<(Tab, usize, Instant)>,
    /// Ignore the WM_CLIPBOARDUPDATE fired by our own `write_text`.
    ignore_next_update: bool,
}

impl Default for UfoClip {
    fn default() -> Self {
        let saved_file = clip::saved_path();
        let saved = clip::load_saved(&saved_file);
        Self { tab: Tab::Recent, recent: History::default(), saved, saved_file, hover: [None; 3], flash: None, ignore_next_update: false }
    }
}

impl UfoClip {
    fn list(&self) -> &History {
        match self.tab {
            Tab::Recent => &self.recent,
            Tab::Saved => &self.saved,
        }
    }

    fn list_mut(&mut self) -> &mut History {
        match self.tab {
            Tab::Recent => &mut self.recent,
            Tab::Saved => &mut self.saved,
        }
    }

    fn sync_active(&mut self, text: &str) {
        self.recent.active = self.recent.items.iter().position(|e| e.raw == text);
        self.saved.active = self.saved.items.iter().position(|e| e.raw == text);
    }

    fn persist_saved(&self) {
        clip::save_saved(&self.saved_file, &self.saved);
    }
}

impl Addon for UfoClip {
    fn on_init(&mut self, ctx: &mut Ctx) {
        clip::register_listener(ctx.hwnd);
        if let Some(txt) = clip::read_text(ctx.hwnd) {
            self.recent.push(txt.clone());
            self.sync_active(&txt);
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
        let changed = clip::read_text(ctx.hwnd).is_some_and(|txt| {
            let c = self.recent.push(txt.clone());
            self.sync_active(&txt);
            c
        });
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
        let count = self.list().items.len();
        match ev.kind {
            PointerKind::Move => {
                let h = hit_test(ev.x, ev.y, count);
                std::mem::replace(&mut self.hover[p], h) != h
            }
            PointerKind::Leave => self.hover[p].take().is_some(),
            PointerKind::Down { right } => match hit_test(ev.x, ev.y, count) {
                Some(Hit::Tab(t)) if !right => {
                    if self.tab != t {
                        self.tab = t;
                        self.hover = [None; 3];
                        return true;
                    }
                    false
                }
                Some(Hit::Clear) if !right => {
                    let changed = self.list_mut().clear();
                    if changed && self.tab == Tab::Saved {
                        self.persist_saved();
                    }
                    changed
                }
                Some(Hit::Star(i)) if !right => {
                    let changed = match self.tab {
                        Tab::Recent => {
                            if let Some(raw) = self.recent.items.get(i).map(|e| e.raw.clone()) {
                                self.saved.toggle(raw)
                            } else {
                                false
                            }
                        }
                        Tab::Saved => self.saved.remove(i),
                    };
                    if changed {
                        self.persist_saved();
                    }
                    changed
                }
                Some(Hit::Row(i)) if right => {
                    let changed = self.list_mut().remove(i);
                    if changed && self.tab == Tab::Saved {
                        self.persist_saved();
                    }
                    changed
                }
                Some(Hit::Row(i)) => {
                    if let Some(raw) = self.list().items.get(i).map(|e| e.raw.clone()) {
                        self.ignore_next_update = true;
                        if clip::write_text(ctx.hwnd, &raw) {
                            self.sync_active(&raw);
                            self.flash = Some((self.tab, i, Instant::now() + FLASH_DUR));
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
        let title_r = D2D_RECT_F { left: PAD, top: PAD, right: w - PAD - 80.0, bottom: PAD + HEADER_H };
        g.text("UFO Clip", &g.title, title_r, rgb(theme::TEXT_PRIMARY));

        let cr = clear_rect();
        let clear_hover = self.hover.contains(&Some(Hit::Clear));
        let has_items = !self.list().items.is_empty();
        g.fill_round_rect(cr, theme::RADIUS_SM, rgb(if clear_hover && has_items { theme::SURFACE_3 } else { theme::SURFACE_2 }));
        if clear_hover && has_items {
            g.stroke_round_rect(cr, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
        }
        g.text_aligned("Clear", &g.small, cr, rgb(if has_items { theme::TEXT_PRIMARY } else { theme::TEXT_MUTED }), Align::Center);

        // Tabs: Recent (N) | Saved (M)
        for (t, label) in [
            (Tab::Recent, format!("최근 ({}/{MAX_ITEMS})", self.recent.items.len())),
            (Tab::Saved, format!("★ 저장 ({}/{MAX_ITEMS})", self.saved.items.len())),
        ] {
            let tr = tab_rect(t);
            let on = self.tab == t;
            let hovered = self.hover.contains(&Some(Hit::Tab(t)));
            let fill = if on {
                theme::MINT
            } else if hovered {
                theme::SURFACE_3
            } else {
                theme::SURFACE_2
            };
            let fg = if on {
                theme::ON_ACCENT
            } else if hovered {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            };
            g.fill_round_rect(tr, TABS_H / 2.0, rgb(fill));
            if hovered && !on {
                g.stroke_round_rect(tr, TABS_H / 2.0, 1.5, rgb(theme::FOCUS_RING));
            }
            g.text_aligned(&label, &g.small, tr, rgb(fg), Align::Center);
        }

        let items = &self.list().items;
        let active_idx = self.list().active;
        if items.is_empty() {
            let empty_r = D2D_RECT_F { left: PAD, top: ROWS_Y, right: w - PAD, bottom: h - PAD };
            g.fill_round_rect(empty_r, theme::RADIUS_MD, rgb(theme::SURFACE_1));
            let msg = match self.tab {
                Tab::Recent => "복사(Ctrl+C)하면 여기에 기록됩니다",
                Tab::Saved => "최근 탭에서 ☆를 눌러 자주 쓰는 문구를 저장하세요",
            };
            g.text_aligned(msg, &g.body, empty_r, rgb(theme::TEXT_SECONDARY), Align::Center);
            return;
        }

        for (i, entry) in items.iter().enumerate() {
            let r = row_rect(i);
            let row_hovered = self.hover.contains(&Some(Hit::Row(i)));
            let star_hovered = self.hover.contains(&Some(Hit::Star(i)));
            let flashing = self.flash.is_some_and(|(ft, fi, until)| ft == self.tab && fi == i && now < until);
            let active = active_idx == Some(i);
            let is_saved = self.tab == Tab::Saved || self.saved.contains(&entry.raw);

            let surface = if flashing {
                theme::MINT
            } else if row_hovered || star_hovered {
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
            if row_hovered {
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
            let sr = star_rect(r);
            let txt_r = D2D_RECT_F { left: r.left + 44.0, top: r.top + 4.0, right: sr.left - 58.0, bottom: r.bottom - 4.0 };
            g.text(&entry.preview, &g.body, txt_r, rgb(text_col));

            let meta_r = D2D_RECT_F { left: sr.left - 56.0, top: r.top + 4.0, right: sr.left - 6.0, bottom: r.bottom - 4.0 };
            g.text_aligned(&entry.meta, &g.small, meta_r, rgb(meta_col), Align::Right);

            // Star save/unsave button on the right
            let star_bg = if star_hovered { theme::SURFACE_3 } else { surface };
            if star_hovered {
                g.fill_round_rect(sr, 8.0, rgb(star_bg));
                g.stroke_round_rect(sr, 8.0, 1.5, rgb(theme::FOCUS_RING));
            }
            let star_glyph = if is_saved { "★" } else { "☆" };
            let star_col = if flashing {
                theme::ON_ACCENT
            } else if is_saved {
                theme::BULB
            } else {
                theme::TEXT_MUTED
            };
            g.text_aligned(star_glyph, &g.headline, sr, rgb(star_col), Align::Center);
        }
    }
}

fn main() {
    ufo_kit::run(WindowConfig { class_suffix: "UfoClip", title: "UFO Clip", width: W, height: H }, UfoClip::default());
}
