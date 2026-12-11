# SUPRABBYS Phase 1 proposal: architecture, runtime, roadmap

Status: **approved 2026-12-11; M1 implemented (see §7). G0 awaits approval.** Nothing here is implemented unless it
is marked *existing*. Written 2026-12-11 from repository and host inspection
plus web research. Each claim is labelled **verified** (checked on this host),
**sourced** (from a cited source, not tested here) or **untested**.

---

## 0. Findings that shape everything

### 0.1 Repository baseline (verified)

- There are no commits on `main` yet. Everything is staged, and some files
  have unstaged edits on top.
- `backend/` is the `suprabbys-backend` library (about 1,500 lines in one
  `lib.rs`) and `backend/src/main.rs` is the CLI. It covers the Waydroid session
  lifecycle, ADB, diagnostics (GLX/Vulkan/nvidia-smi parsing), CPU/RAM/GPU
  metrics, key/value profiles and benchmark CSV.
- `frontend/` is a Tauri 2 + React desktop shell. `cargo check` passes.
- Tests: **24 backend tests pass**, but only with `cargo test --workspace`.
  Plain `cargo test` runs **0 tests**, because the root package is just the
  CLI binary. This should be fixed in M1 (`default-members`).

### 0.2 Host (verified, read-only probes)

| Item | Result |
|---|---|
| CPU | Ryzen 5 8400F, 6C/12T, `performance` governor |
| KVM | `kvm_amd` loaded, `/dev/kvm` world-rw |
| binder | `binder` filesystem supported by the kernel (binderfs) |
| GPU | RTX 5060, driver 620.85.02, OpenGL 4.6 + Vulkan 1.4 enumerate on host |
| Waydroid | 1.6.3 installed, **not initialized** (left untouched) |
| Monitor | HDMI-A-1, **1920x1080 at 165 Hz** (not 144), VRR not capable |
| Tearing | Not enabled in the Hyprland config |
| Input | user is in the `input` group; `/dev/uinput` is root-only plus an ACL |
| Tooling | adb, gamescope present; no QEMU, Android SDK/emulator, Java or MangoHud |

### 0.3 Standoff 2 constraints (sourced, need confirmation here)

1. **The game is ARM-only.** APKMirror lists arm64-v8a and armeabi-v7a builds
   and no x86/x86_64 build. On this x86 host every runtime needs **ARM→x86
   binary translation** (libndk / libhoudini / Google's ndk_translation). The
   game's native code, including the Unity IL2CPP engine and game logic, runs
   translated. This is the biggest CPU cost and the biggest compatibility
   risk.
2. **The in-game frame cap looks like 120 FPS.** Guides list Target FPS
   options of 60/90/120, and BlueStacks support recommends setting Target FPS
   to 120. One older BlueStacks page mentions 144. No source shows options
   above that, and the options seem to depend on the refresh rate the device
   reports.
3. **The developer does not support emulators.** The official rules ban
   third-party software that changes game files or gives an advantage. A
   third-party summary says Axlebolt does not support emulators. SUPRABBYS
   will not modify the game, hide the runtime, or bypass anti-cheat.
   Detection or bans of emulator players are a **user risk we cannot remove**.

### 0.4 What this means for the 250–300 FPS target

**250–300 FPS at 1080p cannot be reached by legitimate means if the game caps
at 120.** Going past a game-side cap would mean editing game files or memory,
which breaks the game rules and our own rules. Other limits:

- The monitor refreshes at 165 Hz. Frames above that only cut latency, and
  only if tearing is allowed.
- The Unity main thread runs under ARM translation on 6 Zen 4 cores with
  single-channel memory. Whether this stays at a sustained 120 is **untested**.

Proposed KPI: **the game's highest offered Target FPS (expected 120), held
with a low p99 frame time, plus the lowest measured input latency.** We report
the real measured number either way.

One legitimate thing to test: if the game builds its Target FPS list from the
display modes Android reports, a virtual display that honestly reports 165 Hz
might unlock a higher option. That is a runtime display setting, not a game
change. **Untested.**

---

## 1. Proposed architecture

```
┌──────────────────────────── Host: CachyOS + Hyprland (Wayland) ───────────────────────────┐
│                                                                                            │
│  suprabbys-launcher (Tauri, existing)         suprabbys-player (NEW, Rust)                  │
│  library, runtime mgmt, diagnostics,  ──IPC──► gaming window = nested Wayland compositor    │
│  profiles, benchmarks history                  (Smithay) as a client of Hyprland           │
│                                                ┌────────────────────────────┬───────────┐   │
│                                                │  Android surface(s)        │ KEY MAP   │   │
│                                                │  (Waydroid connects to     │ DISPLAY   │   │
│                                                │   our WAYLAND_DISPLAY)     │ GRAPHICS  │   │
│                                                │                            │ PERFORM.  │   │
│                                                └────────────────────────────┴───────────┘   │
│                    │ frame commit timestamps → perf      │ pointer lock + raw KB/M → input  │
│                    ▼                                     ▼                                  │
│   suprabbys-core: runtime │ perf │ input mapper │ profiles │ diagnostics (existing lib)     │
│                    │                                     │ touch events (socket)           │
└────────────────────┼─────────────────────────────────────┼─────────────────────────────────┘
                     ▼                                     ▼
          Android runtime (adapter)            suprabbys-agent (inside Android, started via
          Waydroid (primary) / AVD (fallback)  `adb shell app_process`, shell privileges):
          NVIDIA via waydroid-nvidia / gfxstream   injects multi-touch MotionEvents
```

### Why a nested compositor for the gaming window

Waydroid draws Wayland surfaces itself. If they go straight to Hyprland,
SUPRABBYS cannot own the window, lock the pointer, or see frames. If Waydroid
draws into **our own small Wayland compositor** instead (`WAYLAND_DISPLAY`
pointed at it):

- **Pointer lock and raw mouse input** for aiming come from
  `pointer-constraints` and `relative-pointer` on our own surface. No global
  evdev reading is needed.
- **Real presented-FPS and frame times** come from the timestamps of Android
  surface commits. This is a frame source we observe, not an estimate.
- **Scaling, stretch and fullscreen** are under our control, and the
  four-section toolbar sits in the same window.
- **Tearing** can be requested for our surface through `wp_tearing_control`,
  which Hyprland honours when `allow_tearing` is enabled.

Costs and risks (**untested**): one extra composition step, which can add
latency unless we pass dmabufs through as subsurfaces. It is also unknown
whether the waydroid-nvidia buffer path works under a nested compositor. A
cheap early check is running Waydroid inside `gamescope`, which is already
installed and is also a nested compositor.

### Input path

KB/M events go through the mapper (per-game layout: keys → tap points,
WASD → virtual joystick, mouse delta → drag in the aim region with
sensitivity) and become multi-touch events. They travel over a local socket to
`suprabbys-agent`, a small Java program started with
`adb shell app_process`. This is the same documented technique scrcpy uses,
and it calls `InputManager.injectInputEvent`. Nothing is injected on the host
side, no root is needed, and nothing is hidden from the game. Latency is
measured from host event timestamp to the agent's injection time; true
input-to-photon latency needs a camera or hardware tester.

---

## 2. Technology comparison

### 2.1 Android runtime

| | Waydroid (LXC container) | Google Android Emulator (QEMU/KVM, gfxstream) | Cuttlefish (crosvm/KVM) | KVM + GPU passthrough |
|---|---|---|---|---|
| CPU overhead | None for virtualization (host kernel) | KVM, low | KVM, low | KVM, low |
| GPU on RTX 5060 | Needs the third-party **waydroid-nvidia** vendor image. It claims RTX 50 support and about 93% of native Vulkan speed in its own benchmark (sourced, **untested**). Stock Waydroid falls back to SwiftShader on NVIDIA. | gfxstream forwards GLES/Vulkan to the **host** driver, so no Android NVIDIA driver is needed (sourced, **untested** on this card) | gfxstream / virgl (sourced) | Not viable: the 8400F has no iGPU, so the RTX is the only display GPU |
| ARM translation | libndk / libhoudini through community scripts. Mixed reports for game crashes. | Built-in ndk_translation in Android 11+ x86_64 images (sourced) | Needs a custom image | n/a |
| Display/latency path | Native Wayland buffers; works with our nested compositor | Emulator's own window and composition; harder to embed | WebRTC/VNC-oriented; poor fit | n/a |
| Integration effort | Low: existing adapter, 24 tests | Medium: SDK download, no root | High | n/a |
| Privileges | `waydroid init` and the vendor image need root, so the **user approves and runs them** | None (user is in `kvm` via world-rw `/dev/kvm`) | Groups/setup | Root, VFIO |
| Production fit | Best latency potential | Developer tool; SDK licence limits bundling, so it must be user-installed | Developer/CI tool | No |

**Overall:** Waydroid has the best ceiling and the lowest overhead, but its
NVIDIA path is third-party. The Android Emulator has the more conventional
NVIDIA path (host driver) and built-in ARM translation, with more layers in
the display path. Neither has been shown to run Standoff 2 here, so the choice
is settled by a gate test (§3).

### 2.2 Launcher UI: Tauri (existing) or Slint

| | Tauri 2 + React (existing) | Slint |
|---|---|---|
| State | Works, compiles, about 150 lines of command bridge plus 8 pages | Nothing written |
| Cost | WebKitGTK memory (~100+ MB); off the game's hot path | Small native footprint |
| In-game toolbar | Unsuitable: a webview cannot live inside a Smithay compositor | Suitable: the software renderer can draw into a buffer we composite |

**Recommendation:** keep Tauri for the launcher, since rewriting it gains
nothing on the gaming hot path. Use **Slint only for the toolbar inside
`suprabbys-player`**. Close the launcher, or keep it idle, while playing.

### 2.3 Rendering path

Unity on Android picks GLES 3 or Vulkan. Under waydroid-nvidia both run on the
NVIDIA driver through the community vendor stack. Under the Android Emulator
both are serialised over gfxstream to host GL/Vulkan. Which API the game picks
and whether it renders correctly are **untested**. We record the renderer
Android reports (`dumpsys SurfaceFlinger`, `GLES:` line, Vulkan properties) as
evidence level 3.

---

## 3. Recommended Android runtime

**Primary: Waydroid with the waydroid-nvidia vendor image, and libndk (AMD
host) for ARM translation, with libhoudini as the alternative.**
**Fallback: Google Android Emulator (x86_64 Android 11+ image) with
`-gpu host` / gfxstream on KVM.**

Code goes behind a `Runtime` trait so both adapters exist.

**Gate G0** (needs your approval and hardware time; nothing is installed until
you say so):

1. You run `waydroid init` and install a reviewed, pinned waydroid-nvidia
   release plus the ARM translation layer. All of these need sudo and are
   done by you.
2. Evidence level 3: Android reports the NVIDIA-backed renderer.
3. Evidence level 4: Standoff 2, from a legitimate source, launches, renders
   and plays a match.
4. Record which Target FPS options the game offers, and whether more appear
   if the display reports 165 Hz.
5. If it fails: run the same checklist on the Android Emulator (no root, user
   download).

If neither passes level 4, the project must change direction, and that is
reported honestly.

---

## 4. Proposed Rust project structure

Changes are made step by step and existing paths are kept. The 1,500-line
`lib.rs` is split into modules **inside the same crate** first, with the
existing tests moving along with their code.

```
SUPRABBYS/
├── Cargo.toml                 # workspace; add default-members so `cargo test` runs everything
├── backend/                   # suprabbys-backend (existing crate name kept)
│   └── src/
│       ├── lib.rs             # re-exports, so existing callers keep compiling
│       ├── process.rs         # run/checked_output/command_exists   (moved, unchanged)
│       ├── runtime/
│       │   ├── mod.rs         # trait Runtime { status, start, stop, adb_serial, display, ... }
│       │   ├── waydroid.rs    # existing Waydroid code + tests (moved)
│       │   └── avd.rs         # Android Emulator adapter (M5, after G0)
│       ├── adb.rs             # existing
│       ├── diagnostics.rs     # existing GLX/Vulkan/nvidia probes + evidence levels
│       ├── metrics.rs         # existing CPU/RAM/GPU
│       ├── perf/              # NEW: frame sources, frame-time stats (p50/p95/p99, dropped), benchmark CSV v2
│       ├── profile/           # existing key/value format, extended (keymap, display, graphics)
│       └── input/             # NEW: keymap model + mapper (pure, unit-tested)
├── backend/src/main.rs        # CLI (existing), gains `validate`, `bench`, `keymap` subcommands
├── player/                    # NEW crate suprabbys-player: Smithay nested compositor + Slint toolbar
├── android-agent/             # NEW: Java touch injector (needs a JDK + d8; neither installed yet)
└── frontend/                  # existing Tauri launcher
```

---

## 5. Gaming window toolbar: four sections, real settings only

A setting appears only when it has a working effect. Settings that need root
are not exposed as toggles.

| Section | Settings and their real effect |
|---|---|
| **KEY MAPPING** | Mapping on/off; layout editor (drag tap points, joystick, aim area onto the live view); mouse sensitivity X/Y; aim-mode toggle key and pointer lock; per-game save → mapper and agent |
| **DISPLAY** | Android resolution/DPI (`wm size`/`wm density`, *existing*); window mode windowed/borderless/fullscreen; scaling fit/stretch/integer → compositor; reported refresh rate (if the runtime allows it, tested in G0) |
| **GRAPHICS** | Live renderer evidence (host GPU, Android GLES/Vulkan renderer, runtime GPU mode, read-only and verified); tearing on/off → `wp_tearing_control` (needs Hyprland `allow_tearing`, which we detect and explain); frame-limit pass-through |
| **PERFORMANCE** | Overlay of presented FPS and a frame-time graph from compositor commits; CPU/GPU/RAM (*existing*); record benchmark with p50/p95/p99 to CSV; affinity of our own processes (no root) |

---

## 6. Roadmap

| Milestone | Content | Depends on |
|---|---|---|
| **M1** Foundation and measurement | See §7 | nothing; runs now |
| **G0** Hardware gate | §3 checklist, run by you with approval | your OK for `waydroid init` and installs |
| **M2** Input engine | keymap model + mapper (pure Rust, tested); Java agent; injection latency timestamps | JDK + Android build-tools (user installs); G0 for the end-to-end test |
| **M3** Gaming window | Smithay nested compositor hosting Waydroid; pointer lock; commit-based FPS; Slint toolbar shell | G0 |
| **M4** Toolbar and profiles | All four sections wired; profile format v2 (backward-compatible); Standoff 2 default layout (user-editable) | M2, M3 |
| **M5** Optimisation | Tearing path, dmabuf passthrough, CPU affinity, libndk vs libhoudini A/B, AVD comparison benchmark | M4 |
| **M6** Packaging | Arch PKGBUILD, docs, release | M5 |

---

## 7. First implementation milestone (M1): foundation and measurement

Goal: make every later performance claim measurable, and get the codebase
ready for two runtimes, **without a running Android**. Scope:

1. Fix test discovery: add `default-members` so plain `cargo test` runs the
   24 backend tests.
2. Split `lib.rs` into modules with no behaviour change and the same public
   API. Tests must stay green throughout.
3. Add a `Runtime` trait with `WaydroidRuntime` as the only implementation,
   and route the CLI and Tauri commands through it.
4. Add the `perf` module: a `FrameSource` trait, a frame-time statistics
   engine (median/p95/p99, late/dropped frames against a target interval) and
   a CSV v2 that records host, driver, runtime, game version and the source of
   each metric. First source: SurfaceFlinger `--latency` parsing through ADB.
   The parser is unit-tested with captured fixtures, and whether it works on
   Waydroid is **unverified** until G0. Unknown values stay blank.
5. Add `suprabbys validate`: run evidence levels 1–3 automatically, prompt for
   4–5 and save a dated evidence report. G0 uses this.
6. Update the docs. All tests pass, `cargo check` passes for the Tauri crate,
   and the UI shows FPS only from a real source.

Not part of M1: no Waydroid init, no installs, no sudo, no compositor work.

**M1 result:** items 1–6 are done. Deviations: (a) the SurfaceFlinger parser is
tested with inputs written from the AOSP format, because there is no device to
capture real output from yet, so G0 must capture real fixtures; (b) level 2
is never auto-verified, because no render test is performed; (c) `validate
--interactive` records level 4 only as *operator reported*, which never counts
as verified.

---

## Sources

- [APKMirror: Standoff 2 builds and ABIs](https://www.apkmirror.com/apk/axlebolt/standoff-2/)
- [BlueStacks: Standoff 2 at 120 FPS](https://support.bluestacks.com/hc/en-us/articles/13128073960845-How-to-play-Standoff-2-at-120-FPS-on-BlueStacks-5)
- [BlueStacks: recommended Standoff 2 settings](https://support.bluestacks.com/hc/en-us/articles/4413387584781-Recommended-settings-for-Standoff-2-on-BlueStacks-5)
- [Offstage: Standoff 2 settings 2026](https://www.offstage.gg/industry/articles/best-standoff-2-settings-for-2026-graphics-controls-and-sound)
- [Standoff 2 game rules](https://help.standoff2.com/en/articles/8446575-game-rules)
- [LaiCai: developer stance on emulators (third-party)](https://www.laicaiapp.com/en/blog/play-standoff-2-on-pc-without-emulator/)
- [waydroid-nvidia (Shiro836)](https://github.com/Shiro836/waydroid-nvidia) and [v0.2.0-rc13 notes](https://github.com/Shiro836/waydroid-nvidia/releases/tag/v0.2.0-rc13)
- [RTX 5060 Waydroid Vulkan report (xbwwj)](https://github.com/xbwwj/linux-nvidia-waydroid-games)
- [Arch Wiki: Waydroid (libndk vs libhoudini)](https://wiki.archlinux.org/title/Waydroid)
- [Waydroid ARM-translation crash reports](https://github.com/waydroid/waydroid/issues/2091)
- [Cuttlefish / gfxstream GPU acceleration](https://source.android.com/docs/devices/cuttlefish/gpu)
- Existing: [GRAPHICS_RESEARCH.md](../GRAPHICS_RESEARCH.md)
