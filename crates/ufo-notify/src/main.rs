//! UFO Notify — Ultra-lightweight Windows toast notification mirror for UFOverlay.
//!
//! Watches `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db-wal`
//! once per second (metadata-only when idle; reads only newly appended bytes),
//! so notifications are captured even during fullscreen VR / Focus Assist.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod toast;

use toast::{Inbox, WalWatcher, PAGE_SIZE};
use ufo_kit::theme::{self, rgb, rgba};
use ufo_kit::{Addon, Align, Ctx, Gfx, PointerEvent, PointerKind, WindowConfig, D2D_RECT_F};

const TIMER_POLL: usize = 1;

const W: i32 = 460;
const H: i32 = 446;
const PAD: f32 = 16.0;
const HEADER_H: f32 = 28.0;
const CARDS_Y: f32 = PAD + HEADER_H + 12.0;
const CARD_H: f32 = 62.0;
const CARD_GAP: f32 = 8.0;
const FOOTER_Y: f32 = CARDS_Y + PAGE_SIZE as f32 * (CARD_H + CARD_GAP);
const FOOTER_H: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Test,
    Clear,
    Card(usize),
    PrevPage,
    NextPage,
}

fn header_btn_rect(slot_from_right: usize) -> D2D_RECT_F {
    let right = W as f32 - PAD;
    let (bw, gap) = (58.0, 6.0);
    let r = right - slot_from_right as f32 * (bw + gap);
    D2D_RECT_F { left: r - bw, top: PAD + 1.0, right: r, bottom: PAD + HEADER_H - 1.0 }
}

fn card_rect(slot: usize) -> D2D_RECT_F {
    let top = CARDS_Y + slot as f32 * (CARD_H + CARD_GAP);
    D2D_RECT_F { left: PAD, top, right: W as f32 - PAD, bottom: top + CARD_H }
}

fn page_btn_rect(next: bool) -> D2D_RECT_F {
    let bw = 72.0;
    let cx = W as f32 / 2.0;
    if next {
        D2D_RECT_F { left: cx + 44.0, top: FOOTER_Y, right: cx + 44.0 + bw, bottom: FOOTER_Y + FOOTER_H }
    } else {
        D2D_RECT_F { left: cx - 44.0 - bw, top: FOOTER_Y, right: cx - 44.0, bottom: FOOTER_Y + FOOTER_H }
    }
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(x: f32, y: f32, visible: usize, offset: usize) -> Option<Hit> {
    if contains(header_btn_rect(0), x, y) {
        return Some(Hit::Clear);
    }
    if contains(header_btn_rect(1), x, y) {
        return Some(Hit::Test);
    }
    for slot in 0..visible {
        if contains(card_rect(slot), x, y) {
            return Some(Hit::Card(offset + slot));
        }
    }
    if contains(page_btn_rect(false), x, y) {
        return Some(Hit::PrevPage);
    }
    if contains(page_btn_rect(true), x, y) {
        return Some(Hit::NextPage);
    }
    None
}

#[derive(Default)]
struct UfoNotify {
    inbox: Inbox,
    watcher: Option<WalWatcher>,
    page: usize,
    wheel_acc: i32,
    hover: [Option<Hit>; 3],
    sample_seq: u32,
}

impl UfoNotify {
    fn pages(&self) -> usize {
        self.inbox.items.len().div_ceil(PAGE_SIZE).max(1)
    }

    fn clamp_page(&mut self) {
        let max_p = self.pages().saturating_sub(1);
        if self.page > max_p {
            self.page = max_p;
        }
    }

    fn page_slice(&self) -> (usize, usize) {
        let offset = self.page * PAGE_SIZE;
        let count = self.inbox.items.len().saturating_sub(offset).min(PAGE_SIZE);
        (offset, count)
    }

    fn step_page(&mut self, delta: i32) -> bool {
        let pages = self.pages();
        if pages <= 1 {
            return false;
        }
        let next = (self.page as i32 + delta).clamp(0, pages as i32 - 1) as usize;
        if next != self.page {
            self.page = next;
            self.hover = [None; 3];
            return true;
        }
        false
    }
}

impl Addon for UfoNotify {
    fn on_init(&mut self, ctx: &mut Ctx) {
        self.watcher = Some(WalWatcher::new());
        ctx.set_timer(TIMER_POLL, 1000);
    }

    fn on_timer(&mut self, _ctx: &mut Ctx, id: usize) -> bool {
        if id != TIMER_POLL {
            return false;
        }
        let Some(w) = self.watcher.as_mut() else { return false };
        let mut changed = false;
        for (app, title, body) in w.poll() {
            if self.inbox.push(app, title, body, toast::now_hhmm()) {
                changed = true;
            }
        }
        changed
    }

    fn on_pointer(&mut self, _ctx: &mut Ctx, ev: PointerEvent) -> bool {
        let p = ev.id as usize;
        let (offset, visible) = self.page_slice();
        match ev.kind {
            PointerKind::Move => {
                let h = hit_test(ev.x, ev.y, visible, offset);
                std::mem::replace(&mut self.hover[p], h) != h
            }
            PointerKind::Leave => self.hover[p].take().is_some(),
            PointerKind::Wheel { delta } => {
                self.wheel_acc += delta;
                if self.wheel_acc.abs() >= 120 {
                    let step = if self.wheel_acc > 0 { -1 } else { 1 };
                    self.wheel_acc = 0;
                    return self.step_page(step);
                }
                false
            }
            PointerKind::Down { right } => match hit_test(ev.x, ev.y, visible, offset) {
                Some(Hit::Clear) if !right => {
                    let c = self.inbox.clear();
                    self.clamp_page();
                    c
                }
                Some(Hit::Test) if !right => {
                    self.sample_seq += 1;
                    let n = self.sample_seq;
                    self.page = 0;
                    self.inbox.push(
                        "UFOverlay".into(),
                        format!("Sample notification #{n}"),
                        "Click to mark read · Right-click to dismiss".into(),
                        toast::now_hhmm(),
                    )
                }
                Some(Hit::PrevPage) if !right => self.step_page(-1),
                Some(Hit::NextPage) if !right => self.step_page(1),
                Some(Hit::Card(i)) if right => {
                    let c = self.inbox.remove(i);
                    self.clamp_page();
                    c
                }
                Some(Hit::Card(i)) => self.inbox.toggle_read(i),
                _ => false,
            },
            PointerKind::Up { .. } => false,
        }
    }

    fn draw(&mut self, g: &Gfx, w: f32, _h: f32) {
        unsafe { g.rt.Clear(Some(&rgb(theme::BG_WINDOW))) };

        // Header: title + unread badge + [Test] [Clear]
        let title_r = D2D_RECT_F { left: PAD, top: PAD, right: PAD + 110.0, bottom: PAD + HEADER_H };
        g.text("UFO Notify", &g.title, title_r, rgb(theme::TEXT_PRIMARY));

        let unread = self.inbox.unread_count();
        if unread > 0 {
            let br = D2D_RECT_F { left: PAD + 106.0, top: PAD + 4.0, right: PAD + 178.0, bottom: PAD + HEADER_H - 4.0 };
            g.fill_round_rect(br, 10.0, rgb(theme::MINT));
            g.text_aligned(&format!("{unread} new"), &g.small, br, rgb(theme::ON_ACCENT), Align::Center);
        }

        let has_items = !self.inbox.items.is_empty();
        for (slot, hit, label, enabled) in [(1, Hit::Test, "Test", true), (0, Hit::Clear, "Clear", has_items)] {
            let r = header_btn_rect(slot);
            let hovered = enabled && self.hover.contains(&Some(hit));
            g.fill_round_rect(r, theme::RADIUS_SM, rgb(if hovered { theme::SURFACE_3 } else { theme::SURFACE_2 }));
            if hovered {
                g.stroke_round_rect(r, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
            }
            g.text_aligned(label, &g.small, r, rgb(if enabled { theme::TEXT_PRIMARY } else { theme::TEXT_MUTED }), Align::Center);
        }

        // Notification cards
        let (offset, visible) = self.page_slice();
        if visible == 0 {
            let empty_r = D2D_RECT_F { left: PAD, top: CARDS_Y, right: w - PAD, bottom: FOOTER_Y - 8.0 };
            g.fill_round_rect(empty_r, theme::RADIUS_MD, rgb(theme::SURFACE_1));
            g.text_aligned("Waiting for Windows notifications…", &g.body, empty_r, rgb(theme::TEXT_SECONDARY), Align::Center);
        } else {
            for slot in 0..visible {
                let i = offset + slot;
                let item = &self.inbox.items[i];
                let r = card_rect(slot);
                let hovered = self.hover.contains(&Some(Hit::Card(i)));

                g.fill_round_rect(r, theme::RADIUS_MD, rgb(if hovered { theme::SURFACE_2 } else { theme::SURFACE_1 }));
                let inset = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
                let border = if !item.read { rgba(theme::MINT, 0.45) } else { rgba(theme::HAIRLINE.0, theme::HAIRLINE.1) };
                g.stroke_round_rect(inset, theme::RADIUS_MD - 0.5, if !item.read { 1.3 } else { 1.0 }, border);
                if hovered {
                    g.stroke_round_rect(r, theme::RADIUS_MD, 1.8, rgb(theme::FOCUS_RING));
                }

                // Unread dot
                let dot_col = if item.read { theme::SURFACE_3 } else { theme::MINT };
                g.fill_circle(r.left + 15.0, r.top + 16.0, 4.0, rgb(dot_col));

                // App name + timestamp
                let app_r = D2D_RECT_F { left: r.left + 26.0, top: r.top + 6.0, right: r.right - 64.0, bottom: r.top + 24.0 };
                g.text(&item.app, &g.small, app_r, rgb(if item.read { theme::TEXT_MUTED } else { theme::LAVENDER }));

                let tm_r = D2D_RECT_F { left: r.right - 62.0, top: r.top + 6.0, right: r.right - 12.0, bottom: r.top + 24.0 };
                g.text_aligned(&item.time, &g.small, tm_r, rgb(theme::TEXT_MUTED), Align::Right);

                // Title + body
                let title_r = D2D_RECT_F { left: r.left + 14.0, top: r.top + 23.0, right: r.right - 14.0, bottom: r.top + 41.0 };
                g.text(&item.title, &g.headline, title_r, rgb(if item.read { theme::TEXT_SECONDARY } else { theme::TEXT_PRIMARY }));

                if !item.body.is_empty() {
                    let body_r = D2D_RECT_F { left: r.left + 14.0, top: r.top + 41.0, right: r.right - 14.0, bottom: r.bottom - 4.0 };
                    g.text(&item.body, &g.small, body_r, rgb(theme::TEXT_SECONDARY));
                }
            }
        }

        // Pagination footer
        let pages = self.pages();
        let can_prev = self.page > 0;
        let can_next = self.page + 1 < pages;
        for (next, enabled, hit, glyph) in [(false, can_prev, Hit::PrevPage, "◀"), (true, can_next, Hit::NextPage, "▶")] {
            let pr = page_btn_rect(next);
            let hovered = enabled && self.hover.contains(&Some(hit));
            g.fill_round_rect(pr, FOOTER_H / 2.0, rgb(if hovered { theme::SURFACE_3 } else { theme::SURFACE_2 }));
            if hovered {
                g.stroke_round_rect(pr, FOOTER_H / 2.0, 1.5, rgb(theme::FOCUS_RING));
            }
            g.text_aligned(glyph, &g.small, pr, rgb(if enabled { theme::TEXT_PRIMARY } else { theme::TEXT_MUTED }), Align::Center);
        }
        let page_r = D2D_RECT_F { left: w / 2.0 - 44.0, top: FOOTER_Y, right: w / 2.0 + 44.0, bottom: FOOTER_Y + FOOTER_H };
        g.text_aligned(&format!("{} / {pages}", self.page + 1), &g.small, page_r, rgb(theme::TEXT_SECONDARY), Align::Center);
    }
}

fn main() {
    ufo_kit::run(WindowConfig { class_suffix: "UfoNotify", title: "UFO Notify", width: W, height: H }, UfoNotify::default());
}
