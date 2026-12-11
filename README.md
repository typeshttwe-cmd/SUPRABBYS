# SUPRABBYS

Linux-native Android gaming manager, initially targeting Standoff 2 on
Arch-based Linux. SUPRABBYS uses an existing Android runtime; it does not
implement Android. The current application is an early, unverified MVP.

## Implemented

- Rust CLI for Waydroid session start/stop/status and health checks.
- ADB device enumeration, Android build properties, and APK installation.
- Waydroid log tailing, host CPU/RAM sampling, and NVIDIA `nvidia-smi` metrics.
- CSV benchmark samples with unavailable metrics left blank.
- Standoff 2 profile persistence and Android resolution/DPI application.
- Tauri 2 + React + TypeScript desktop shell with eight pages. Runtime, install,
  game-list, diagnostic, profile, and benchmark controls invoke backend commands.
- Graphics status explicitly stays unverified; no FPS or acceleration claim.
- `Runtime` interface with a Waydroid adapter (selected by `SUPRABBYS_RUNTIME`,
  default `waydroid`). No other runtime is implemented yet.
- `suprabbys validate`: read-only host detection plus evidence levels 1–5,
  saved as a dated report. Detected hardware is never reported as a verified
  runtime capability.
- Frame-time statistics (average, p50/p95/p99, late/missed frames) and
  `suprabbys bench capture`, which reads SurfaceFlinger present timestamps
  over ADB. This frame source is **unverified** on Waydroid until hardware
  gate G0, and every result is labelled as such.

Keyboard/mouse injection, fullscreen/stretched scaling, game FPS settings,
Android CPU/RAM controls, actual Android rendering validation, and frame-time
measurement are not implemented.

## CLI

```sh
cargo run -- doctor
cargo run -- status
cargo run -- start
cargo run -- stop
cargo run -- install /path/to/game.apk
cargo run -- info
cargo run -- logs
cargo run -- metrics
cargo run -- profile save standoff2
cargo run -- profile show standoff2
cargo run -- profile apply standoff2
cargo run -- adb devices -l
cargo run -- validate                # add --interactive to record level 4
cargo run -- bench layers
cargo run -- bench capture '<layer>' 30 --target-fps 120 --package <package>
```

`bench capture` appends to `~/.local/share/suprabbys/benchmarks/frames.csv`
(format v2: source, verification status, runtime, Android fingerprint, host
GPU/driver, p50/p95/p99). Unknown values are left empty. `validate` writes to
`~/.local/state/suprabbys/validation/`.

`profile apply` changes the Android virtual display resolution and density over
ADB. It does not change the host monitor mode or game files. `profile save`
currently saves the default profile; profiles can be edited as key/value text
under `$XDG_CONFIG_HOME/suprabbys/profiles/` (or `~/.config/...`).

`metrics` records one CSV sample. The desktop Performance page also has an
explicit **Record benchmark sample** action. CPU and RAM are host metrics;
GPU metrics require a working `nvidia-smi`. FPS and frame-time data remain
unavailable until a validated Android measurement source is added.

## Build

Run the tests with `cargo test` (covers the whole workspace except the
separately built Tauri crate).

Rust/Cargo and serde are needed for the CLI/backend. The desktop app additionally
needs Node.js/npm, Rust, Tauri's Linux development libraries (WebKitGTK and
GTK), and the installed Waydroid/ADB tools to operate a runtime.

```sh
cargo build --release
cd frontend
npm install
npm run tauri dev
```

No package installation or privileged host modification is performed by the
application. See [architecture](docs/ARCHITECTURE.md),
[graphics research](GRAPHICS_RESEARCH.md), and [GitHub setup](GITHUB_SETUP.md).
