# ufo-addons

Lightweight native add-ons for [UFOverlay](https://github.com/soumt-r/UFOverlay).

Every add-on follows UFOverlay's **stay light** philosophy:
- No web runtime, no Electron, no WebView2 — pure Win32 + Direct2D / DXGI flip-model.
- Renders off-screen and redraws only when state changes.
- Supports both-hand `UFOverlay.Pointer` input without touching the PC mouse or stealing game focus.

## Add-ons

| Crate | Binary | Description |
|---|---|---|
| `crates/ufo-perf` | `UfoPerf.exe` | Ultra-lightweight CPU / RAM / GPU VRAM monitor with sparklines, compact mode, pause, and adjustable refresh interval |
| `crates/ufo-clip` | `UfoClip.exe` | 100% event-driven clipboard text history & persistent paginated Saved snippets |
| `crates/ufo-pad` | `UfoPad.exe` | Dual-hand laser whiteboard / quick memo with colors, eraser, horizontal mirror, brush size, and undo |
| `crates/ufo-timer` | `UfoTimer.exe` | Ultra-lightweight VR countdown timer & stopwatch with presets, wheel adjustment, and built-in chime |
| `crates/ufo-notify` | `UfoNotify.exe` | Event-driven Windows toast notification mirror with unread tracking, pagination, and quick dismiss |

## Build & Install

```powershell
cargo build --release
# Copy target\release\UfoPerf.exe into <UFOverlay>\addons\
```

Test on the desktop without a headset:

```powershell
cargo run -p ufo-perf -- --onscreen
```
