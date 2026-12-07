<p align="center">
  <img src="assets/ufo-addons.svg" width="128" alt="ufo-addons 아이콘: UI 타일을 비추는 라벤더 UFO">
</p>

<h1 align="center">ufo-addons</h1>
<p align="center"><a href="https://github.com/soumt-r/UFOverlay">UFOverlay</a>를 위한 초경량 네이티브 애드온 모음이에요.<br>
웹 런타임 없이 가볍게 돌아가는 단일 exe 유틸리티 5종을 담았어요.</p>
<p align="center"><a href="README.md">English</a></p>

## 포함된 애드온

모든 애드온은 Win32 + Direct2D / DXGI flip-model로 작성된 단일 `.exe` (~150–190 KB)예요. Electron이나 WebView2 같은 별도 런타임이 필요 없어요.

| 애드온 | 실행 파일 | 크기 | 설명 |
|---|---|---:|---|
| **UFO Perf** | `UfoPerf.exe` | ~170 KB | CPU · RAM · GPU VRAM 사용률과 스파크라인 그래프, 바 뷰 전환, 일시정지(CPU 0%), 갱신 주기 조절(`0.5s`–`5s`, 클릭 또는 스틱 스크롤). |
| **UFO Clip** | `UfoClip.exe` | ~191 KB | 100% 이벤트 기반 클립보드 히스토리(`Recent` 6개) + 별표 영구 저장(`Saved`, 페이지네이션 최대 60개, `ufo_clip_saved.txt`). |
| **UFO Pad** | `UfoPad.exe` | ~147 KB | 양손 동시 필기를 지원하는 레이저 화이트보드. 색상 5종, 지우개, VRChat용 **좌우 반전(`⇄`)**, 굵기(`S`/`M`/`L`), 실행 취소. |
| **UFO Timer** | `UfoTimer.exe` | ~162 KB | 카운트다운 타이머 & 스톱워치. 프리셋(`5m`/`15m`/`25m`/`50m`), 스틱 스크롤 분 조절, 종료 시 부드러운 내장 차임. |
| **UFO Notify** | `UfoNotify.exe` | ~189 KB | `wpndatabase.db-wal` 증분 감시 기반 Windows 알림 뷰어 — VR 전체화면·방해 금지 모드에서도 알림을 놓치지 않아요. |

## 가볍게 유지하기

모든 애드온은 공통 런타임 [`crates/ufo-kit`](crates/ufo-kit)을 공유하며 UFOverlay의 **stay light** 원칙을 지켜요.

- **웹 런타임 제로** — 순수 Win32 + Direct2D / DirectWrite + DXGI flip-model (`Present(0, 0)`).
- **바뀔 때만 리드로우** — 포인터 이동을 코얼레싱하며 대기 중인 애드온(`UfoClip`, `UfoPad`, 일시정지한 `UfoPerf`/`UfoTimer`)은 CPU 0%.
- **포커스·마우스 침해 없음** — `UFOverlay.Pointer`(양손 동시 입력)를 사용해 실제 PC 커서를 움직이거나 게임 포커스를 뺏지 않아요.
- **단독 실행 안내** — `ufoverlay.exe`가 아닌 직접 실행 시 오프스크린 동작을 안내하는 확인 창을 띄워요.

## 설치

필요한 것: Windows 10 (1903+) 또는 11, [UFOverlay](https://github.com/soumt-r/UFOverlay) 0.4.7 이상.

1. [Releases](https://github.com/soumt-r/ufo-addons/releases)에서 zip을 받거나 소스에서 빌드해요.
2. 원하는 `.exe` 파일을 `ufoverlay.exe` 옆 `addons\` 폴더에 복사해요 (VR 메뉴 → ⚙ → **애드온** → **열기**).
3. **설정 → 애드온**에서 스위치를 켜면 UFOverlay가 자동으로 실행·종료해요.

## 소스에서 빌드

```powershell
cargo build --release --workspace    # target\release\Ufo*.exe
cargo test --workspace
```

헤드셋 없이 PC 화면에서 테스트하려면 `--onscreen` 옵션을 붙여 실행해요:

```powershell
cargo run -p ufo-perf -- --onscreen
cargo run -p ufo-clip -- --onscreen
cargo run -p ufo-pad -- --onscreen
cargo run -p ufo-timer -- --onscreen
cargo run -p ufo-notify -- --onscreen
```

## 라이선스

MIT, [LICENSE](LICENSE) 참고.
