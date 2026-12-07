//! Pure countdown timer, stopwatch, and gentle in-memory WAV chime.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

pub const MIN_MINS: u32 = 1;
pub const MAX_MINS: u32 = 180;

pub struct Countdown {
    pub total: Duration,
    pub remaining: Duration,
    pub running: bool,
    pub finished: bool,
    last_tick: Option<Instant>,
}

impl Default for Countdown {
    fn default() -> Self {
        let d = Duration::from_secs(25 * 60);
        Self { total: d, remaining: d, running: false, finished: false, last_tick: None }
    }
}

impl Countdown {
    pub fn set_minutes(&mut self, mins: u32) {
        let m = mins.clamp(MIN_MINS, MAX_MINS);
        let d = Duration::from_secs(m as u64 * 60);
        self.total = d;
        self.remaining = d;
        self.running = false;
        self.finished = false;
        self.last_tick = None;
    }

    pub fn adjust_minutes(&mut self, delta: i32) {
        let cur = (self.total.as_secs() / 60) as i32;
        let next = (cur + delta).clamp(MIN_MINS as i32, MAX_MINS as i32) as u32;
        self.set_minutes(next);
    }

    pub fn toggle(&mut self) {
        if self.finished {
            self.reset();
            return;
        }
        self.running = !self.running;
        self.last_tick = self.running.then(Instant::now);
    }

    pub fn reset(&mut self) {
        self.remaining = self.total;
        self.running = false;
        self.finished = false;
        self.last_tick = None;
    }

    /// Advance by elapsed wall time. Returns `true` on the tick it reaches zero.
    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.running {
            return false;
        }
        let elapsed = self.last_tick.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        self.last_tick = Some(now);
        if elapsed >= self.remaining {
            self.remaining = Duration::ZERO;
            self.running = false;
            self.finished = true;
            self.last_tick = None;
            return true;
        }
        self.remaining -= elapsed;
        false
    }

    pub fn ratio(&self) -> f32 {
        let tot = self.total.as_secs_f32();
        if tot <= 0.0 {
            return 0.0;
        }
        (self.remaining.as_secs_f32() / tot).clamp(0.0, 1.0)
    }

    pub fn display(&self) -> String {
        let secs = self.remaining.as_secs();
        let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
        if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        }
    }
}

#[derive(Default)]
pub struct Stopwatch {
    pub elapsed: Duration,
    pub running: bool,
    last_tick: Option<Instant>,
}

impl Stopwatch {
    pub fn toggle(&mut self) {
        if self.running {
            self.tick(Instant::now());
            self.running = false;
            self.last_tick = None;
        } else {
            self.running = true;
            self.last_tick = Some(Instant::now());
        }
    }

    pub fn reset(&mut self) {
        self.elapsed = Duration::ZERO;
        self.running = false;
        self.last_tick = None;
    }

    pub fn tick(&mut self, now: Instant) {
        if !self.running {
            return;
        }
        if let Some(prev) = self.last_tick {
            self.elapsed += now.saturating_duration_since(prev);
        }
        self.last_tick = Some(now);
    }

    pub fn display(&self) -> String {
        let ms = self.elapsed.as_millis() as u64;
        let tenths = (ms / 100) % 10;
        let secs = ms / 1000;
        let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
        if h > 0 {
            format!("{h}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}.{tenths}")
        }
    }
}

/// Synthesize a gentle 2-note chime (C5 -> G5) as a 16-bit mono PCM WAV in memory.
pub fn build_chime_wav() -> Vec<u8> {
    const RATE: u32 = 22_050;
    let notes = [(523.25f32, 0.0f32, 0.22f32), (783.99f32, 0.18f32, 0.34f32)];
    let total_samples = (RATE as f32 * 0.56) as usize;
    let data_bytes = (total_samples * 2) as u32;

    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..total_samples {
        let t = i as f32 / RATE as f32;
        let mut s = 0.0f32;
        for &(freq, start, dur) in &notes {
            if t >= start && t < start + dur {
                let lt = t - start;
                let env = (lt / 0.015).min(1.0) * (-lt * 8.0).exp();
                s += (lt * freq * std::f32::consts::TAU).sin() * env * 0.28;
            }
        }
        let pcm = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

pub fn play_chime() {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    let wav = WAV.get_or_init(build_chime_wav);
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_ticks_to_zero_and_signals_finish() {
        let mut c = Countdown::default();
        c.set_minutes(1);
        assert_eq!(c.display(), "01:00");
        c.toggle();
        let start = c.last_tick.unwrap();
        assert!(!c.tick(start + Duration::from_secs(20)));
        assert_eq!(c.display(), "00:40");
        assert!(c.tick(start + Duration::from_secs(65)));
        assert!(c.finished && !c.running);
        assert_eq!(c.display(), "00:00");
    }

    #[test]
    fn stopwatch_accumulates_and_resets() {
        let mut sw = Stopwatch::default();
        sw.toggle();
        let t0 = sw.last_tick.unwrap();
        sw.tick(t0 + Duration::from_millis(12_300));
        assert_eq!(sw.display(), "00:12.3");
        sw.reset();
        assert_eq!(sw.display(), "00:00.0");
    }

    #[test]
    fn chime_wav_has_valid_header() {
        let w = build_chime_wav();
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert!(w.len() > 1000);
    }
}
