<p align="center">
  <img src="assets/ufo-addons.svg" width="128" alt="ufo-addons icon: lavender UFO beaming floating UI tiles">
</p>

<h1 align="center">ufo-addons</h1>
<p align="center">Lightweight native add-ons for <a href="https://github.com/soumt-r/UFOverlay">UFOverlay</a>.<br>
Five tiny single-file utilities built to stay light and out of the way in VR.</p>
<p align="center"><a href="README.ko.md">한국어</a></p>

## What's included

Each add-on is a standalone native Windows `.exe` (~150–190 KB) built with Win32 + Direct2D / DXGI flip-model. No web runtime, no Electron, no extra DLLs to install.

| Add-on | Binary | Size | What it does |
|---|---|---:|---|
| **UFO Perf** | `UfoPerf.exe` | ~170 KB | CPU, RAM, and GPU VRAM usage with 48-sample sparklines, bar view, pause (0% CPU), and adjustable interval (`0.5s`–`5s`, click or stick scroll). |
| **UFO Clip** | `UfoClip.exe` | ~191 KB | 100% event-driven clipboard text history (`Recent`, 6 items) + persistent paginated `Saved` snippets (up to 60 items in `ufo_clip_saved.txt`). |
| **UFO Pad** | `UfoPad.exe` | ~147 KB | Dual-hand laser whiteboard / quick memo with 5 colors, eraser, **horizontal mirror (`⇄`)** for VRChat, brush sizes (`S`/`M`/`L`), and undo. |
| **UFO Timer** | `UfoTimer.exe` | ~162 KB | Countdown timer & stopwatch with presets (`5m`/`15m`/`25m`/`50m`), stick-scroll minute adjustment, and a gentle built-in WAV chime. |
| **UFO Notify** | `UfoNotify.exe` | ~189 KB | Windows toast notification mirror reading `wpndatabase.db-wal` incrementally — works even during fullscreen VR / Focus Assist. |

## Keeping it light

Every add-on shares [`crates/ufo-kit`](crates/ufo-kit) and follows UFOverlay's **stay light** rules:

- **Zero web runtimes** — pure Win32 + Direct2D / DirectWrite + DXGI flip-model (`Present(0, 0)`).
- **Redraw only on change** — bursts of pointer moves are coalesced; idle add-ons (`UfoClip`, `UfoPad`, paused `UfoPerf`/`UfoTimer`) use 0% CPU.
- **No cursor or focus stealing** — uses `UFOverlay.Pointer` (both hands at once) and never activates or moves the real PC mouse.
- **Safe standalone guard** — if launched directly instead of by `ufoverlay.exe`, asks before starting off-screen.

## Install

Requirements: Windows 10 (1903+) or 11, [UFOverlay](https://github.com/soumt-r/UFOverlay) 0.4.7+.

1. Download the zip from [Releases](https://github.com/soumt-r/ufo-addons/releases) (or build from source).
2. Copy the `.exe` files you want into the `addons\` folder next to `ufoverlay.exe` (in VR: menu → ⚙ → **Add-ons** → **Open**).
3. Turn each add-on on under **Settings → Add-ons**. UFOverlay will start and stop them automatically.

## Build from source

```powershell
cargo build --release --workspace    # target\release\Ufo*.exe
cargo test --workspace
```

Test any add-on on the desktop without a headset using `--onscreen`:

```powershell
cargo run -p ufo-perf -- --onscreen
cargo run -p ufo-clip -- --onscreen
cargo run -p ufo-pad -- --onscreen
cargo run -p ufo-timer -- --onscreen
cargo run -p ufo-notify -- --onscreen
```

<details>
<summary>Workspace layout</summary>

```
crates/ufo-kit      shared Win32 + Direct2D/DXGI host, theme, two-hand UFOverlay.Pointer, standalone guard
crates/ufo-perf     CPU / RAM / GPU VRAM monitor (UfoPerf.exe)
crates/ufo-clip     event-driven clipboard history & persistent saved snippets (UfoClip.exe)
crates/ufo-pad      dual-hand laser whiteboard with horizontal mirror (UfoPad.exe)
crates/ufo-timer    countdown timer, stopwatch & in-memory WAV chime (UfoTimer.exe)
crates/ufo-notify   Windows toast notification mirror via wpndatabase.db-wal (UfoNotify.exe)
```
</details>

## License

MIT, see [LICENSE](LICENSE).
