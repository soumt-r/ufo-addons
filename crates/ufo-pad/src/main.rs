//! UFO Pad — Ultra-lightweight dual-hand laser whiteboard for UFOverlay.
//!
//! Both hands can draw simultaneously via `UFOverlay.Pointer`. Zero timers,
//! zero idle CPU; redraws only on stroke points or toolbar clicks.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod canvas;

use canvas::Board;
use ufo_kit::theme::{self, rgb, rgba};
use ufo_kit::{Addon, Align, Ctx, Gfx, PointerEvent, PointerKind, WindowConfig, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;

const W: i32 = 560;
const H: i32 = 420;
const PAD: f32 = 14.0;
const BAR_H: f32 = 34.0;
const CANVAS_TOP: f32 = PAD + BAR_H + 10.0;

const PALETTE: [u32; 5] = [theme::TEXT_PRIMARY, theme::MINT, theme::LAVENDER, theme::BULB, theme::ALERT];
const SIZES: [f32; 3] = [2.8, 5.5, 11.0];
const SIZE_LABELS: [&str; 3] = ["S", "M", "L"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Color(usize),
    Eraser,
    Mirror,
    Size,
    Undo,
    Clear,
    Canvas,
}

fn canvas_rect() -> D2D_RECT_F {
    D2D_RECT_F { left: PAD, top: CANVAS_TOP, right: W as f32 - PAD, bottom: H as f32 - PAD }
}

fn color_rect(i: usize) -> D2D_RECT_F {
    let x = PAD + 92.0 + i as f32 * 32.0;
    let cy = PAD + BAR_H / 2.0;
    D2D_RECT_F { left: x, top: cy - 13.0, right: x + 26.0, bottom: cy + 13.0 }
}

fn eraser_rect() -> D2D_RECT_F {
    let x = PAD + 92.0 + PALETTE.len() as f32 * 32.0 + 4.0;
    D2D_RECT_F { left: x, top: PAD + 3.0, right: x + 52.0, bottom: PAD + BAR_H - 3.0 }
}

fn mirror_rect() -> D2D_RECT_F {
    let er = eraser_rect();
    D2D_RECT_F { left: er.right + 6.0, top: er.top, right: er.right + 44.0, bottom: er.bottom }
}

fn right_btn_rect(slot_from_right: usize) -> D2D_RECT_F {
    let right = W as f32 - PAD;
    let widths = [52.0, 52.0, 34.0]; // Clear, Undo, Size
    let gap = 6.0;
    let mut r = right;
    for &bw in widths.iter().take(slot_from_right) {
        r -= bw + gap;
    }
    let bw = widths[slot_from_right];
    D2D_RECT_F { left: r - bw, top: PAD + 3.0, right: r, bottom: PAD + BAR_H - 3.0 }
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(x: f32, y: f32) -> Option<Hit> {
    if contains(canvas_rect(), x, y) {
        return Some(Hit::Canvas);
    }
    for i in 0..PALETTE.len() {
        if contains(color_rect(i), x, y) {
            return Some(Hit::Color(i));
        }
    }
    if contains(eraser_rect(), x, y) {
        return Some(Hit::Eraser);
    }
    if contains(mirror_rect(), x, y) {
        return Some(Hit::Mirror);
    }
    if contains(right_btn_rect(2), x, y) {
        return Some(Hit::Size);
    }
    if contains(right_btn_rect(1), x, y) {
        return Some(Hit::Undo);
    }
    if contains(right_btn_rect(0), x, y) {
        return Some(Hit::Clear);
    }
    None
}

struct UfoPad {
    board: Board,
    color_idx: usize,
    eraser: bool,
    mirror: bool,
    size_idx: usize,
    hover: [Option<Hit>; 3],
    wheel_acc: i32,
}

impl Default for UfoPad {
    fn default() -> Self {
        Self { board: Board::default(), color_idx: 0, eraser: false, mirror: false, size_idx: 1, hover: [None; 3], wheel_acc: 0 }
    }
}

impl UfoPad {
    fn map_x(&self, x: f32) -> f32 {
        if self.mirror {
            W as f32 - x
        } else {
            x
        }
    }

    fn ink_color(&self) -> u32 {
        if self.eraser {
            theme::SURFACE_1
        } else {
            PALETTE[self.color_idx]
        }
    }

    fn ink_width(&self) -> f32 {
        let base = SIZES[self.size_idx];
        if self.eraser {
            base * 2.6
        } else {
            base
        }
    }
}

impl Addon for UfoPad {
    fn on_pointer(&mut self, _ctx: &mut Ctx, ev: PointerEvent) -> bool {
        let p = ev.id as usize;
        match ev.kind {
            PointerKind::Move => {
                if self.board.active[p].is_some() {
                    let x = self.map_x(ev.x);
                    return self.board.push(p, x, ev.y);
                }
                let h = hit_test(ev.x, ev.y);
                std::mem::replace(&mut self.hover[p], h) != h
            }
            PointerKind::Leave => {
                let f = self.board.finish(p);
                let h = self.hover[p].take().is_some();
                f || h
            }
            PointerKind::Up { .. } => self.board.finish(p),
            PointerKind::Wheel { delta } => {
                self.wheel_acc += delta;
                if self.wheel_acc.abs() >= 120 {
                    let step = if self.wheel_acc > 0 { 1 } else { -1 };
                    self.wheel_acc = 0;
                    self.size_idx = (self.size_idx as i32 + step).rem_euclid(SIZES.len() as i32) as usize;
                    return true;
                }
                false
            }
            PointerKind::Down { right } => {
                if right {
                    return self.board.undo();
                }
                match hit_test(ev.x, ev.y) {
                    Some(Hit::Canvas) => {
                        let (col, w) = (self.ink_color(), self.ink_width());
                        let x = self.map_x(ev.x);
                        self.board.begin(p, x, ev.y, col, w);
                        true
                    }
                    Some(Hit::Color(i)) => {
                        self.color_idx = i;
                        self.eraser = false;
                        true
                    }
                    Some(Hit::Eraser) => {
                        self.eraser = !self.eraser;
                        true
                    }
                    Some(Hit::Mirror) => {
                        self.mirror = !self.mirror;
                        true
                    }
                    Some(Hit::Size) => {
                        self.size_idx = (self.size_idx + 1) % SIZES.len();
                        true
                    }
                    Some(Hit::Undo) => self.board.undo(),
                    Some(Hit::Clear) => self.board.clear(),
                    None => false,
                }
            }
        }
    }

    fn draw(&mut self, g: &Gfx, _w: f32, _h: f32) {
        unsafe { g.rt.Clear(Some(&rgb(theme::BG_WINDOW))) };

        // Header title
        let title_r = D2D_RECT_F { left: PAD, top: PAD, right: PAD + 88.0, bottom: PAD + BAR_H };
        g.text("UFO Pad", &g.title, title_r, rgb(theme::TEXT_PRIMARY));

        // Color swatches
        for (i, &col) in PALETTE.iter().enumerate() {
            let r = color_rect(i);
            let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
            let selected = !self.eraser && self.color_idx == i;
            let hovered = self.hover.contains(&Some(Hit::Color(i)));
            g.fill_circle(cx, cy, if selected { 10.5 } else { 8.5 }, rgb(col));
            if selected || hovered {
                g.stroke_circle(cx, cy, 12.5, if selected { 2.0 } else { 1.3 }, rgb(theme::FOCUS_RING));
            }
        }

        // Eraser toggle
        let er = eraser_rect();
        let er_hover = self.hover.contains(&Some(Hit::Eraser));
        g.fill_round_rect(
            er,
            theme::RADIUS_SM,
            rgb(if self.eraser {
                theme::MINT
            } else if er_hover {
                theme::SURFACE_3
            } else {
                theme::SURFACE_2
            }),
        );
        if er_hover && !self.eraser {
            g.stroke_round_rect(er, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
        }
        g.text_aligned("지우개", &g.small, er, rgb(if self.eraser { theme::ON_ACCENT } else { theme::TEXT_PRIMARY }), Align::Center);

        // Mirror (horizontal flip) toggle
        let mr = mirror_rect();
        let mr_hover = self.hover.contains(&Some(Hit::Mirror));
        g.fill_round_rect(
            mr,
            theme::RADIUS_SM,
            rgb(if self.mirror {
                theme::LAVENDER
            } else if mr_hover {
                theme::SURFACE_3
            } else {
                theme::SURFACE_2
            }),
        );
        if mr_hover && !self.mirror {
            g.stroke_round_rect(mr, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
        }
        g.text_aligned("⇄", &g.headline, mr, rgb(if self.mirror { theme::ON_ACCENT } else { theme::TEXT_PRIMARY }), Align::Center);

        // Right buttons: [S/M/L] [Undo] [Clear]
        let has_strokes = !self.board.is_empty();
        for (slot, hit, label, enabled) in [
            (2, Hit::Size, SIZE_LABELS[self.size_idx], true),
            (1, Hit::Undo, "Undo", !self.board.done.is_empty()),
            (0, Hit::Clear, "Clear", has_strokes),
        ] {
            let r = right_btn_rect(slot);
            let hovered = enabled && self.hover.contains(&Some(hit));
            g.fill_round_rect(r, theme::RADIUS_SM, rgb(if hovered { theme::SURFACE_3 } else { theme::SURFACE_2 }));
            if hovered {
                g.stroke_round_rect(r, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
            }
            g.text_aligned(label, &g.small, r, rgb(if enabled { theme::TEXT_PRIMARY } else { theme::TEXT_MUTED }), Align::Center);
        }

        // Drawing canvas
        let cr = canvas_rect();
        g.fill_round_rect(cr, theme::RADIUS_MD, rgb(theme::SURFACE_1));
        let inset = D2D_RECT_F { left: cr.left + 0.5, top: cr.top + 0.5, right: cr.right - 0.5, bottom: cr.bottom - 0.5 };
        g.stroke_round_rect(inset, theme::RADIUS_MD - 0.5, 1.0, rgba(theme::HAIRLINE.0, theme::HAIRLINE.1));

        if self.board.is_empty() {
            g.text_aligned(
                "여기에 바로 필기하세요 (양손 동시 지원 · 우클릭 실행 취소)",
                &g.body,
                cr,
                rgb(theme::TEXT_MUTED),
                Align::Center,
            );
            return;
        }

        // Clip strokes strictly to the canvas interior.
        let clip_r = D2D_RECT_F { left: cr.left + 2.0, top: cr.top + 2.0, right: cr.right - 2.0, bottom: cr.bottom - 2.0 };
        unsafe { g.rt.PushAxisAlignedClip(&clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        let draw_stroke = |st: &canvas::Stroke| {
            if self.mirror {
                let flipped: Vec<(f32, f32)> = st.pts.iter().map(|&(x, y)| (W as f32 - x, y)).collect();
                g.polyline(&flipped, st.width, rgb(st.color));
            } else {
                g.polyline(&st.pts, st.width, rgb(st.color));
            }
        };
        for st in &self.board.done {
            draw_stroke(st);
        }
        for st in self.board.active.iter().flatten() {
            draw_stroke(st);
        }
        unsafe { g.rt.PopAxisAlignedClip() };
    }
}

fn main() {
    ufo_kit::run(WindowConfig { class_suffix: "UfoPad", title: "UFO Pad", width: W, height: H }, UfoPad::default());
}
