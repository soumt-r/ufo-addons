//! Zero-dependency Windows system metrics: CPU, RAM, and GPU VRAM.

use std::collections::VecDeque;

use ufo_kit::IDXGIAdapter3;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

pub const HISTORY_LEN: usize = 48;

#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    pub cpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
    pub vram_used_gb: f32,
    pub vram_budget_gb: f32,
    pub vram_pct: f32,
    pub has_vram: bool,
}

#[derive(Default)]
pub struct Series {
    buf: VecDeque<f32>,
    pub peak: f32,
}

impl Series {
    pub fn push(&mut self, ratio: f32) {
        let v = ratio.clamp(0.0, 1.0);
        if self.buf.len() >= HISTORY_LEN {
            self.buf.pop_front();
        }
        self.buf.push_back(v);
        if v > self.peak {
            self.peak = v;
        }
    }

    pub fn samples(&self) -> Vec<f32> {
        self.buf.iter().copied().collect()
    }

    pub fn reset_peak(&mut self) {
        self.peak = self.buf.back().copied().unwrap_or(0.0);
    }
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

/// Windows `GetSystemTimes`: `kernel` includes `idle`.
pub fn cpu_pct_from_times(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> f32 {
    let di = cur.0.saturating_sub(prev.0);
    let dk = cur.1.saturating_sub(prev.1);
    let du = cur.2.saturating_sub(prev.2);
    let total = dk.saturating_add(du);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(di);
    (busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32
}

fn read_cpu_times() -> Option<(u64, u64, u64)> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    Some((ft_u64(idle), ft_u64(kernel), ft_u64(user)))
}

fn read_memory() -> (f32, f32, f32) {
    let mut mem = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_err() || mem.ullTotalPhys == 0 {
        return (0.0, 0.0, 0.0);
    }
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let total = mem.ullTotalPhys as f64 / GB;
    let used = mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys) as f64 / GB;
    let pct = (used / total * 100.0).clamp(0.0, 100.0);
    (used as f32, total as f32, pct as f32)
}

fn read_vram(adapter: Option<&IDXGIAdapter3>) -> Option<(f32, f32, f32)> {
    let adapter = adapter?;
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()? };
    if info.Budget == 0 {
        return None;
    }
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let used = info.CurrentUsage as f64 / GB;
    let budget = info.Budget as f64 / GB;
    let pct = (used / budget * 100.0).clamp(0.0, 100.0);
    Some((used as f32, budget as f32, pct as f32))
}

#[derive(Default)]
pub struct Sampler {
    prev_cpu: Option<(u64, u64, u64)>,
    pub latest: Snapshot,
    pub cpu: Series,
    pub ram: Series,
    pub vram: Series,
}

impl Sampler {
    pub fn sample(&mut self, adapter: Option<&IDXGIAdapter3>) -> Snapshot {
        let cpu_pct = match (self.prev_cpu, read_cpu_times()) {
            (Some(prev), Some(cur)) => {
                self.prev_cpu = Some(cur);
                cpu_pct_from_times(prev, cur)
            }
            (None, Some(cur)) => {
                self.prev_cpu = Some(cur);
                0.0
            }
            _ => self.latest.cpu_pct,
        };
        let (ram_used_gb, ram_total_gb, ram_pct) = read_memory();
        let (vram_used_gb, vram_budget_gb, vram_pct, has_vram) = match read_vram(adapter) {
            Some((u, b, p)) => (u, b, p, true),
            None => (0.0, 0.0, 0.0, false),
        };
        let snap = Snapshot { cpu_pct, ram_used_gb, ram_total_gb, ram_pct, vram_used_gb, vram_budget_gb, vram_pct, has_vram };
        self.latest = snap;
        self.cpu.push(cpu_pct / 100.0);
        self.ram.push(ram_pct / 100.0);
        if has_vram {
            self.vram.push(vram_pct / 100.0);
        }
        snap
    }

    pub fn reset_peaks(&mut self) {
        self.cpu.reset_peak();
        self.ram.reset_peak();
        self.vram.reset_peak();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_delta_calculation_is_accurate() {
        // kernel delta = 100 (includes 75 idle), user delta = 0 -> 25% busy
        let pct = cpu_pct_from_times((100, 200, 50), (175, 300, 50));
        assert!((pct - 25.0).abs() < 1e-3, "got {pct}");
        // zero delta -> 0%
        assert_eq!(cpu_pct_from_times((10, 20, 30), (10, 20, 30)), 0.0);
    }

    #[test]
    fn series_caps_history_and_tracks_peak() {
        let mut s = Series::default();
        for i in 0..(HISTORY_LEN + 10) {
            s.push(i as f32 / 100.0);
        }
        assert_eq!(s.samples().len(), HISTORY_LEN);
        assert!((s.peak - (HISTORY_LEN + 9) as f32 / 100.0).abs() < 1e-4);
        s.reset_peak();
        assert!((s.peak - *s.samples().last().unwrap()).abs() < 1e-4);
    }
}
