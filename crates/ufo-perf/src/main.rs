//! UFO Perf — Ultra-lightweight CPU / RAM / GPU VRAM monitor add-on for UFOverlay.
//!
//! Redraws only on its sampling timer (default 1 s) or on pointer interaction.
//! When paused, CPU usage drops to zero.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod metrics;

use metrics::Sampler;
use ufo_kit::theme::{self, rgb, rgba};
use ufo_kit::{Addon, Align, Ctx, Gfx, PointerEvent, PointerKind, WindowConfig, D2D_RECT_F};

const W: i32 = 440;
const H: i32 = 316;
const PAD: f32 = 16.0;
const HEADER_H: f32 = 28.0;
const TIMER_SAMPLE: usize = 1;

const INTERVALS_MS: [u32; 4] = [500, 1000, 2000, 5000];
const INTERVAL_LABELS: [&str; 4] = ["0.5s", "1s", "2s", "5s"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Btn {
    Interval,
    Pause,
    Mode,
}

const BTNS: [Btn; 3] = [Btn::Interval, Btn::Pause, Btn::Mode];

fn btn_rect(b: Btn) -> D2D_RECT_F {
    let top = PAD + 1.0;
    let bottom = PAD + HEADER_H - 1.0;
    let right = W as f32 - PAD;
    let (bw, gap) = (64.0, 6.0);
    match b {
        Btn::Mode => D2D_RECT_F { left: right - bw, top, right, bottom },
        Btn::Pause => D2D_RECT_F { left: right - bw * 2.0 - gap, top, right: right - bw - gap, bottom },
        Btn::Interval => D2D_RECT_F { left: right - bw * 3.0 - gap * 2.0, top, right: right - bw * 2.0 - gap * 2.0, bottom },
    }
}

fn hit_btn(x: f32, y: f32) -> Option<Btn> {
    BTNS.into_iter().find(|&b| {
        let r = btn_rect(b);
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    })
}

fn metric_color(pct: f32, base: u32) -> u32 {
    if pct >= 90.0 {
        theme::ALERT
    } else if pct >= 75.0 {
        theme::WARN
    } else {
        base
    }
}

struct Card<'a> {
    label: &'a str,
    pct: f32,
    detail: &'a str,
    samples: &'a [f32],
    peak: f32,
    base_col: u32,
}

struct UfoPerf {
    sampler: Sampler,
    interval_idx: usize,
    paused: bool,
    graph_mode: bool,
    hover: [Option<Btn>; 3],
    wheel_acc: i32,
}

impl Default for UfoPerf {
    fn default() -> Self {
        Self { sampler: Sampler::default(), interval_idx: 1, paused: false, graph_mode: true, hover: [None; 3], wheel_acc: 0 }
    }
}

impl UfoPerf {
    fn apply_timer(&self, ctx: &Ctx) {
        if self.paused {
            ctx.kill_timer(TIMER_SAMPLE);
        } else {
            ctx.set_timer(TIMER_SAMPLE, INTERVALS_MS[self.interval_idx]);
        }
    }

    fn step_interval(&mut self, ctx: &Ctx, delta: i32) {
        let len = INTERVALS_MS.len() as i32;
        self.interval_idx = (self.interval_idx as i32 + delta).rem_euclid(len) as usize;
        self.apply_timer(ctx);
    }

    fn draw_card(&self, g: &Gfx, r: D2D_RECT_F, card: &Card<'_>) {
        g.fill_round_rect(r, theme::RADIUS_MD, rgb(theme::SURFACE_1));
        let inset = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
        g.stroke_round_rect(inset, theme::RADIUS_MD - 0.5, 1.0, rgba(theme::HAIRLINE.0, theme::HAIRLINE.1));

        let col = metric_color(card.pct, card.base_col);
        let pad_x = 14.0;
        let left = r.left + pad_x;
        let right = r.right - pad_x;

        // Top row: metric name + detail on the left, live percentage on the right.
        let top_r = D2D_RECT_F { left, top: r.top + 8.0, right: right - 74.0, bottom: r.top + 28.0 };
        g.text(card.label, &g.headline, top_r, rgb(col));

        let det_r = D2D_RECT_F { left: left + 56.0, top: r.top + 8.0, right: right - 74.0, bottom: r.top + 28.0 };
        g.text(card.detail, &g.small, det_r, rgb(theme::TEXT_SECONDARY));

        let val_r = D2D_RECT_F { left: right - 76.0, top: r.top + 6.0, right, bottom: r.top + 30.0 };
        g.text_aligned(&format!("{:>4.0}%", card.pct), &g.value, val_r, rgb(theme::TEXT_PRIMARY), Align::Right);

        // Bottom area: either sparkline graph or clean progress bar + peak label.
        if self.graph_mode {
            let gr = D2D_RECT_F { left, top: r.top + 35.0, right, bottom: r.bottom - 10.0 };
            g.fill_round_rect(gr, 6.0, rgb(theme::BG_WINDOW));
            let mid_y = (gr.top + gr.bottom) / 2.0;
            g.line((gr.left + 4.0, mid_y), (gr.right - 4.0, mid_y), 1.0, rgba(0xffffff, 0.05));
            let plot = D2D_RECT_F { left: gr.left + 4.0, top: gr.top + 4.0, right: gr.right - 4.0, bottom: gr.bottom - 4.0 };
            g.sparkline(plot, card.samples, 2.0, rgb(col));
        } else {
            let bar = D2D_RECT_F { left, top: r.top + 42.0, right: right - 68.0, bottom: r.top + 52.0 };
            g.progress_bar(bar, card.pct / 100.0, rgb(theme::SURFACE_3), rgb(col));
            let pk_r = D2D_RECT_F { left: right - 64.0, top: r.top + 37.0, right, bottom: r.top + 57.0 };
            g.text_aligned(&format!("pk {:>2.0}%", card.peak * 100.0), &g.small, pk_r, rgb(theme::TEXT_MUTED), Align::Right);
        }
    }
}

impl Addon for UfoPerf {
    fn on_init(&mut self, ctx: &mut Ctx) {
        // Take two initial samples (first primes GetSystemTimes baseline).
        self.sampler.sample(ctx.dxgi_adapter());
        self.apply_timer(ctx);
    }

    fn on_timer(&mut self, ctx: &mut Ctx, id: usize) -> bool {
        if id == TIMER_SAMPLE && !self.paused {
            self.sampler.sample(ctx.dxgi_adapter());
            return true;
        }
        false
    }

    fn on_pointer(&mut self, ctx: &mut Ctx, ev: PointerEvent) -> bool {
        let p = ev.id as usize;
        match ev.kind {
            PointerKind::Move => {
                let h = hit_btn(ev.x, ev.y);
                std::mem::replace(&mut self.hover[p], h) != h
            }
            PointerKind::Leave => self.hover[p].take().is_some(),
            PointerKind::Down { right } => {
                if right {
                    self.sampler.reset_peaks();
                    return true;
                }
                match hit_btn(ev.x, ev.y) {
                    Some(Btn::Interval) => {
                        self.step_interval(ctx, 1);
                        true
                    }
                    Some(Btn::Pause) => {
                        self.paused = !self.paused;
                        self.apply_timer(ctx);
                        true
                    }
                    Some(Btn::Mode) => {
                        self.graph_mode = !self.graph_mode;
                        true
                    }
                    None => false,
                }
            }
            PointerKind::Wheel { delta } => {
                self.wheel_acc += delta;
                if self.wheel_acc.abs() >= 120 {
                    let step = if self.wheel_acc > 0 { -1 } else { 1 };
                    self.wheel_acc = 0;
                    self.step_interval(ctx, step);
                    return true;
                }
                false
            }
            PointerKind::Up { .. } => false,
        }
    }

    fn draw(&mut self, g: &Gfx, w: f32, h: f32) {
        unsafe { g.rt.Clear(Some(&rgb(theme::BG_WINDOW))) };

        // Header title
        let title_r = D2D_RECT_F { left: PAD, top: PAD, right: w - PAD - 210.0, bottom: PAD + HEADER_H };
        g.text("UFO Perf", &g.title, title_r, rgb(theme::TEXT_PRIMARY));

        // Header pill controls: [1s] [Live] [Graph]
        for b in BTNS {
            let r = btn_rect(b);
            let hovered = self.hover.contains(&Some(b));
            let active = matches!(b, Btn::Pause) && self.paused;
            let fill = if active {
                theme::BULB
            } else if hovered {
                theme::SURFACE_3
            } else {
                theme::SURFACE_2
            };
            let fg = if active { theme::ON_ACCENT } else { theme::TEXT_PRIMARY };
            g.fill_round_rect(r, theme::RADIUS_SM, rgb(fill));
            if hovered {
                g.stroke_round_rect(r, theme::RADIUS_SM, 1.5, rgb(theme::FOCUS_RING));
            }
            let text = match b {
                Btn::Interval => INTERVAL_LABELS[self.interval_idx],
                Btn::Pause => {
                    if self.paused {
                        "Paused"
                    } else {
                        "Live"
                    }
                }
                Btn::Mode => {
                    if self.graph_mode {
                        "Graph"
                    } else {
                        "Bars"
                    }
                }
            };
            g.text_aligned(text, &g.small, r, rgb(fg), Align::Center);
        }

        // Three stacked metric cards: CPU, RAM, VRAM
        let snap = self.sampler.latest;
        let top0 = PAD + HEADER_H + 12.0;
        let gap = 10.0;
        let card_h = (h - top0 - PAD - gap * 2.0) / 3.0;
        let card_rect = |row: usize| {
            let y = top0 + row as f32 * (card_h + gap);
            D2D_RECT_F { left: PAD, top: y, right: w - PAD, bottom: y + card_h }
        };

        let cpu_s = self.sampler.cpu.samples();
        let cpu_det = format!("peak {:.0}%", self.sampler.cpu.peak * 100.0);
        self.draw_card(
            g,
            card_rect(0),
            &Card {
                label: "CPU",
                pct: snap.cpu_pct,
                detail: &cpu_det,
                samples: &cpu_s,
                peak: self.sampler.cpu.peak,
                base_col: theme::MINT,
            },
        );

        let ram_s = self.sampler.ram.samples();
        let ram_det = format!("{:.1} / {:.1} GB", snap.ram_used_gb, snap.ram_total_gb);
        self.draw_card(
            g,
            card_rect(1),
            &Card {
                label: "RAM",
                pct: snap.ram_pct,
                detail: &ram_det,
                samples: &ram_s,
                peak: self.sampler.ram.peak,
                base_col: theme::LAVENDER,
            },
        );

        let vram_s = self.sampler.vram.samples();
        let vram_det = if snap.has_vram { format!("{:.1} / {:.1} GB", snap.vram_used_gb, snap.vram_budget_gb) } else { "N/A".into() };
        self.draw_card(
            g,
            card_rect(2),
            &Card {
                label: "VRAM",
                pct: snap.vram_pct,
                detail: &vram_det,
                samples: &vram_s,
                peak: self.sampler.vram.peak,
                base_col: theme::BULB,
            },
        );
    }
}

fn main() {
    ufo_kit::run(WindowConfig { class_suffix: "UfoPerf", title: "UFO Perf", width: W, height: H }, UfoPerf::default());
}
