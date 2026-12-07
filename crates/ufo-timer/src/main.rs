//! UFO Timer — Ultra-lightweight VR countdown timer & stopwatch for UFOverlay.
//!
//! Zero CPU when paused/idle (timer killed). Scroll with stick/wheel to adjust
//! minutes quickly; plays a gentle in-memory WAV chime when countdown finishes.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clock;

use std::time::Instant;

use clock::{Countdown, Stopwatch};
use ufo_kit::theme::{self, rgb, rgba};
use ufo_kit::{Addon, Align, Ctx, Gfx, PointerEvent, PointerKind, WindowConfig, D2D_RECT_F};

const W: i32 = 380;
const H: i32 = 278;
const PAD: f32 = 16.0;
const HEADER_H: f32 = 28.0;
const TABS_Y: f32 = PAD + HEADER_H + 8.0;
const TABS_H: f32 = 28.0;
const FACE_Y: f32 = TABS_Y + TABS_H + 10.0;
const FACE_H: f32 = 96.0;
const PRESETS_Y: f32 = FACE_Y + FACE_H + 10.0;
const PRESETS_H: f32 = 30.0;
const ACTIONS_Y: f32 = PRESETS_Y + PRESETS_H + 10.0;
const ACTIONS_H: f32 = 36.0;

const TIMER_TICK: usize = 1;
const PRESETS: [u32; 4] = [5, 15, 25, 50];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Timer,
    Stopwatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Tab(Mode),
    Preset(usize),
    StartPause,
    Reset,
}

fn tab_rect(m: Mode) -> D2D_RECT_F {
    let gap = 8.0;
    let bw = (W as f32 - PAD * 2.0 - gap) / 2.0;
    let left = match m {
        Mode::Timer => PAD,
        Mode::Stopwatch => PAD + bw + gap,
    };
    D2D_RECT_F { left, top: TABS_Y, right: left + bw, bottom: TABS_Y + TABS_H }
}

fn preset_rect(i: usize) -> D2D_RECT_F {
    let gap = 8.0;
    let n = PRESETS.len() as f32;
    let bw = (W as f32 - PAD * 2.0 - gap * (n - 1.0)) / n;
    let left = PAD + i as f32 * (bw + gap);
    D2D_RECT_F { left, top: PRESETS_Y, right: left + bw, bottom: PRESETS_Y + PRESETS_H }
}

fn action_rect(reset: bool) -> D2D_RECT_F {
    let gap = 8.0;
    let total = W as f32 - PAD * 2.0 - gap;
    let start_w = total * 0.64;
    if !reset {
        D2D_RECT_F { left: PAD, top: ACTIONS_Y, right: PAD + start_w, bottom: ACTIONS_Y + ACTIONS_H }
    } else {
        D2D_RECT_F { left: PAD + start_w + gap, top: ACTIONS_Y, right: W as f32 - PAD, bottom: ACTIONS_Y + ACTIONS_H }
    }
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn hit_test(x: f32, y: f32, mode: Mode) -> Option<Hit> {
    for m in [Mode::Timer, Mode::Stopwatch] {
        if contains(tab_rect(m), x, y) {
            return Some(Hit::Tab(m));
        }
    }
    if mode == Mode::Timer {
        for i in 0..PRESETS.len() {
            if contains(preset_rect(i), x, y) {
                return Some(Hit::Preset(i));
            }
        }
    }
    if contains(action_rect(false), x, y) {
        return Some(Hit::StartPause);
    }
    if contains(action_rect(true), x, y) {
        return Some(Hit::Reset);
    }
    None
}

struct UfoTimer {
    mode: Mode,
    countdown: Countdown,
    stopwatch: Stopwatch,
    hover: [Option<Hit>; 3],
    wheel_acc: i32,
}

impl Default for UfoTimer {
    fn default() -> Self {
        Self { mode: Mode::Timer, countdown: Countdown::default(), stopwatch: Stopwatch::default(), hover: [None; 3], wheel_acc: 0 }
    }
}

impl UfoTimer {
    fn sync_timer(&self, ctx: &Ctx) {
        let need_fast = self.stopwatch.running;
        let need_slow = self.countdown.running;
        if need_fast {
            ctx.set_timer(TIMER_TICK, 100);
        } else if need_slow {
            ctx.set_timer(TIMER_TICK, 250);
        } else {
            ctx.kill_timer(TIMER_TICK);
        }
    }
}

impl Addon for UfoTimer {
    fn on_timer(&mut self, ctx: &mut Ctx, id: usize) -> bool {
        if id != TIMER_TICK {
            return false;
        }
        let now = Instant::now();
        let before_cd = self.countdown.display();
        let before_sw = self.stopwatch.display();
        let finished_now = self.countdown.tick(now);
        self.stopwatch.tick(now);
        if finished_now {
            clock::play_chime();
            self.sync_timer(ctx);
            return true;
        }
        self.sync_timer(ctx);
        match self.mode {
            Mode::Timer => self.countdown.display() != before_cd,
            Mode::Stopwatch => self.stopwatch.display() != before_sw,
        }
    }

    fn on_pointer(&mut self, ctx: &mut Ctx, ev: PointerEvent) -> bool {
        let p = ev.id as usize;
        match ev.kind {
            PointerKind::Move => {
                let h = hit_test(ev.x, ev.y, self.mode);
                std::mem::replace(&mut self.hover[p], h) != h
            }
            PointerKind::Leave => self.hover[p].take().is_some(),
            PointerKind::Wheel { delta } => {
                if self.mode != Mode::Timer || self.countdown.running {
                    return false;
                }
                self.wheel_acc += delta;
                if self.wheel_acc.abs() >= 120 {
                    let step = if self.wheel_acc > 0 { 1 } else { -1 };
                    self.wheel_acc = 0;
                    self.countdown.adjust_minutes(step);
                    return true;
                }
                false
            }
            PointerKind::Down { right } => {
                if right {
                    match self.mode {
                        Mode::Timer => self.countdown.reset(),
                        Mode::Stopwatch => self.stopwatch.reset(),
                    }
                    self.sync_timer(ctx);
                    return true;
                }
                match hit_test(ev.x, ev.y, self.mode) {
                    Some(Hit::Tab(m)) => {
                        if self.mode != m {
                            self.mode = m;
                            self.hover = [None; 3];
                            return true;
                        }
                        false
                    }
                    Some(Hit::Preset(i)) => {
                        self.countdown.set_minutes(PRESETS[i]);
                        self.sync_timer(ctx);
                        true
                    }
                    Some(Hit::StartPause) => {
                        match self.mode {
                            Mode::Timer => self.countdown.toggle(),
                            Mode::Stopwatch => self.stopwatch.toggle(),
                        }
                        self.sync_timer(ctx);
                        true
                    }
                    Some(Hit::Reset) => {
                        match self.mode {
                            Mode::Timer => self.countdown.reset(),
                            Mode::Stopwatch => self.stopwatch.reset(),
                        }
                        self.sync_timer(ctx);
                        true
                    }
                    None => false,
                }
            }
            PointerKind::Up { .. } => false,
        }
    }

    fn draw(&mut self, g: &Gfx, w: f32, _h: f32) {
        unsafe { g.rt.Clear(Some(&rgb(theme::BG_WINDOW))) };

        // Header
        let title_r = D2D_RECT_F { left: PAD, top: PAD, right: w - PAD - 90.0, bottom: PAD + HEADER_H };
        g.text("UFO Timer", &g.title, title_r, rgb(theme::TEXT_PRIMARY));

        let status = if self.countdown.finished {
            ("Done!", theme::ALERT)
        } else if self.countdown.running || self.stopwatch.running {
            ("Running", theme::MINT)
        } else {
            ("Idle", theme::TEXT_MUTED)
        };
        let st_r = D2D_RECT_F { left: w - PAD - 90.0, top: PAD, right: w - PAD, bottom: PAD + HEADER_H };
        g.text_aligned(status.0, &g.small, st_r, rgb(status.1), Align::Right);

        // Mode tabs
        for (m, label) in [(Mode::Timer, "Timer"), (Mode::Stopwatch, "Stopwatch")] {
            let r = tab_rect(m);
            let on = self.mode == m;
            let hovered = self.hover.contains(&Some(Hit::Tab(m)));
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
            g.fill_round_rect(r, TABS_H / 2.0, rgb(fill));
            if hovered && !on {
                g.stroke_round_rect(r, TABS_H / 2.0, 1.5, rgb(theme::FOCUS_RING));
            }
            g.text_aligned(label, &g.small, r, rgb(fg), Align::Center);
        }

        // Clock face card
        let face = D2D_RECT_F { left: PAD, top: FACE_Y, right: w - PAD, bottom: FACE_Y + FACE_H };
        let face_bg = if self.mode == Mode::Timer && self.countdown.finished { theme::ALERT } else { theme::SURFACE_1 };
        g.fill_round_rect(face, theme::RADIUS_MD, rgb(face_bg));
        if face_bg == theme::SURFACE_1 {
            let inset = D2D_RECT_F { left: face.left + 0.5, top: face.top + 0.5, right: face.right - 0.5, bottom: face.bottom - 0.5 };
            g.stroke_round_rect(inset, theme::RADIUS_MD - 0.5, 1.0, rgba(theme::HAIRLINE.0, theme::HAIRLINE.1));
        }

        let (clock_str, clock_col) = match self.mode {
            Mode::Timer => (self.countdown.display(), if self.countdown.finished { theme::ON_ACCENT } else { theme::TEXT_PRIMARY }),
            Mode::Stopwatch => (self.stopwatch.display(), theme::TEXT_PRIMARY),
        };
        let num_r = D2D_RECT_F { left: face.left + 12.0, top: face.top + 8.0, right: face.right - 12.0, bottom: face.bottom - 24.0 };
        g.text_aligned(&clock_str, &g.big, num_r, rgb(clock_col), Align::Center);

        if self.mode == Mode::Timer {
            let bar = D2D_RECT_F { left: face.left + 16.0, top: face.bottom - 18.0, right: face.right - 16.0, bottom: face.bottom - 10.0 };
            let fill_col = if self.countdown.finished { theme::ON_ACCENT } else { theme::MINT };
            g.progress_bar(bar, self.countdown.ratio(), rgb(theme::SURFACE_3), rgb(fill_col));

            // Quick presets
            let cur_mins = (self.countdown.total.as_secs() / 60) as u32;
            for (i, &m) in PRESETS.iter().enumerate() {
                let pr = preset_rect(i);
                let hovered = self.hover.contains(&Some(Hit::Preset(i)));
                let sel = cur_mins == m && !self.countdown.running;
                let fill = if hovered {
                    theme::SURFACE_3
                } else if sel {
                    theme::SURFACE_2
                } else {
                    theme::SURFACE_1
                };
                g.fill_round_rect(pr, theme::RADIUS_SM, rgb(fill));
                if hovered || sel {
                    g.stroke_round_rect(
                        pr,
                        theme::RADIUS_SM,
                        if hovered { 1.5 } else { 1.0 },
                        rgb(if hovered { theme::FOCUS_RING } else { theme::LAVENDER }),
                    );
                }
                g.text_aligned(&format!("{m}m"), &g.small, pr, rgb(theme::TEXT_PRIMARY), Align::Center);
            }
        } else {
            let hint_r = D2D_RECT_F { left: PAD, top: PRESETS_Y, right: w - PAD, bottom: PRESETS_Y + PRESETS_H };
            g.text_aligned("Track elapsed time · Right-click to reset", &g.small, hint_r, rgb(theme::TEXT_MUTED), Align::Center);
        }

        // Start/Pause & Reset buttons
        let running = match self.mode {
            Mode::Timer => self.countdown.running,
            Mode::Stopwatch => self.stopwatch.running,
        };
        let sr = action_rect(false);
        let s_hover = self.hover.contains(&Some(Hit::StartPause));
        let (s_bg, s_fg, s_lbl) = if self.mode == Mode::Timer && self.countdown.finished {
            (theme::MINT, theme::ON_ACCENT, "OK / Reset")
        } else if running {
            (theme::BULB, theme::ON_ACCENT, "Pause")
        } else {
            (theme::MINT, theme::ON_ACCENT, "Start")
        };
        g.fill_round_rect(sr, ACTIONS_H / 2.0, rgb(s_bg));
        if s_hover {
            g.stroke_round_rect(sr, ACTIONS_H / 2.0, 2.0, rgb(theme::FOCUS_RING));
        }
        g.text_aligned(s_lbl, &g.headline, sr, rgb(s_fg), Align::Center);

        let rr = action_rect(true);
        let r_hover = self.hover.contains(&Some(Hit::Reset));
        g.fill_round_rect(rr, ACTIONS_H / 2.0, rgb(if r_hover { theme::SURFACE_3 } else { theme::SURFACE_2 }));
        if r_hover {
            g.stroke_round_rect(rr, ACTIONS_H / 2.0, 1.5, rgb(theme::FOCUS_RING));
        }
        g.text_aligned("Reset", &g.headline, rr, rgb(theme::TEXT_PRIMARY), Align::Center);
    }
}

fn main() {
    ufo_kit::run(WindowConfig { class_suffix: "UfoTimer", title: "UFO Timer", width: W, height: H }, UfoTimer::default());
}
