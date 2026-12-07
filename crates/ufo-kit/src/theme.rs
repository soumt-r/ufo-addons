//! Shared dark theme tokens aligned with UFOverlay / ReUI.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

pub const BG_WINDOW: u32 = 0x0b0b0c;
pub const SURFACE_1: u32 = 0x16171d;
pub const SURFACE_2: u32 = 0x20222b;
pub const SURFACE_3: u32 = 0x2a2d3a;
pub const HAIRLINE: (u32, f32) = (0xffffff, 0.08);
pub const TEXT_PRIMARY: u32 = 0xf4f5fa;
pub const TEXT_SECONDARY: u32 = 0x989cb0;
pub const TEXT_MUTED: u32 = 0x62667a;

// Accent colors matching UFOverlay's palette (mint, lavender, warm bulb, coral).
pub const MINT: u32 = 0x7cf2c9;
pub const LAVENDER: u32 = 0xb9a7ff;
pub const BULB: u32 = 0xffd66b;
pub const WARN: u32 = 0xffaa5a;
pub const ALERT: u32 = 0xe86278;
pub const ON_ACCENT: u32 = 0x141522;
pub const FOCUS_RING: u32 = 0xf4f5fa;

pub const RADIUS_SM: f32 = 8.0;
pub const RADIUS_MD: f32 = 14.0;

pub fn rgb(c: u32) -> D2D1_COLOR_F {
    rgba(c, 1.0)
}

pub fn rgba(c: u32, a: f32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a }
}
