# Architecture and implementation status

SUPRABBYS manages an external Android runtime and does not build an Android OS.
The Rust library is shared by a CLI and a Tauri 2 desktop application. The UI
calls Rust commands for runtime status/actions, ADB, Android information, logs,
host diagnostics, metrics, profiles, and benchmark recording.

## Runtime choice

Waydroid is the initial runtime adapter because its container model avoids a
guest kernel and virtual device stack. Stock Waydroid documents SwiftShader as
the software-rendered workaround for unsupported NVIDIA cards. The optional
community `waydroid-nvidia` vendor path is an experimental candidate, not an
upstream-supported feature and not yet validated by SUPRABBYS.

QEMU/KVM with virtio-gpu is a separate fallback experiment. QEMU documents
VirGL and Rutabaga accelerated backends but notes 3D is evolving and requires
host/guest graphics support. PCI passthrough would dedicate the GPU to Android;
on the target Ryzen 5 8400F + RTX 5060 workstation, the RTX is the only display
GPU, making this unsuitable as the default architecture.

See [GRAPHICS_RESEARCH.md](../GRAPHICS_RESEARCH.md) for sources and the test
plan.

## Implemented modules

- `backend/` (`suprabbys-backend`), one module per concern, all re-exported at
  the crate root so existing paths keep working:
  - `process`: child processes (argument arrays only);
  - `adb`: device list, properties, APK install;
  - `runtime`: the `Runtime` trait, registry (`SUPRABBYS_RUNTIME`, default
    `waydroid`) and `runtime::waydroid` adapter. Only implemented runtimes are
    registered, with no stubs;
  - `diagnostics`: host executable, binder, GLX, Vulkan and NVIDIA probes;
  - `metrics` / `benchmark`: host CPU/RAM/GPU sampling and `metrics.csv` v1;
  - `perf`: `FrameSource` trait, nearest-rank frame-time statistics,
    SurfaceFlinger `--latency` source with gap-aware stitching, `frames.csv` v2;
  - `validate`: detected host facts kept separate from evidence levels 1–5;
  - `profile`, `paths`, `cli`.
- `frontend/src-tauri/`: desktop command bridge.
- `frontend/src/`: React/TypeScript shell and Dashboard, Game Library, Android
  Runtime, Performance, Keymapping, Graphics, Settings, and Diagnostics pages.
- `configuration/`: profile format notes and profile storage support.
- `performance/`: CPU/RAM/GPU metrics and benchmark CSV.
- `android-runtime/`: Waydroid adapter behavior.

## Runtime process model

- `waydroid session start` does not return while the session lives (Waydroid
  1.6.3 runs a GLib main loop in `tools/actions/session_manager.py`, and stops
  the container on SIGINT/SIGTERM/SIGHUP). SUPRABBYS therefore spawns it in
  its own process group with stdin closed and output appended to
  `$XDG_STATE_HOME/suprabbys/waydroid-session.log`, polls `waydroid status`
  until `Session: RUNNING` (30 s limit), and reaps the child on a helper
  thread. The session intentionally outlives SUPRABBYS; Stop runs
  `waydroid session stop`. Start is refused before spawning when Waydroid
  reports it is not initialized.
- Every Tauri command is `async` and runs its work through
  `tauri::async_runtime::spawn_blocking`: they all run child processes, sleep
  or do file I/O, and synchronous commands would run on the main thread and
  freeze the window. The UI skips a status poll while the previous poll is
  still running.

## Known implementation limits

- Waydroid start/stop and ADB installation need the host programs and a working
  session. No system package installation or privileged operation is invoked.
- Runtime health uses Waydroid's status output and ready `adb devices` entries.
- Logs read the last 100 lines from `/var/lib/waydroid/waydroid.log`; set
  `SUPRABBYS_WAYDROID_LOG` for a non-default path. Host permissions may prevent
  reading that file.
- CPU usage is a short `/proc/stat` sample. RAM is read from `/proc/meminfo`.
  NVIDIA utilization, temperature, and VRAM use `nvidia-smi`; other vendors are
  currently unavailable.
- Live FPS in the desktop UI and in `metrics` is always unavailable. Frame
  statistics exist only from an explicit `bench capture`, whose SurfaceFlinger
  source is untested on Waydroid (parser tests use inputs written from the
  AOSP format, not captured output). Results carry `source_verified=false`. No anti-cheat or game file
  changes are attempted.
- Keymapping is an informational page only. Fullscreen, stretched resolution,
  FPS configuration, mouse sensitivity application, stretched output, Android
  resource allocation, and instance management are incomplete.
- `profile apply` only sends `wm size` and `wm density` through ADB. These may
  affect the Android virtual display and do not alter the host monitor mode.
- Graphics diagnostics check executable presence and NVIDIA query health; they
  do not prove Vulkan/OpenGL device enumeration or Android hardware rendering.

## Security boundaries

Commands are passed as argument arrays to child processes; user text is not
interpolated into a shell command. The runtime never installs packages or
changes system configuration. Profile names are restricted to simple filename
characters. Do not add privileged host input injection or direct game-file
changes without a separate design review.
