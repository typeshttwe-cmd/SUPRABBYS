use std::{
    io::{self, BufRead, IsTerminal, Write},
    process::ExitCode,
    time::Duration,
};
use suprabbys_backend::{
    adb, append_benchmark, collect_metrics, inspect, list_profiles, load_profile, parse_args,
    perf::{
        append_frames_csv, parse_version_name,
        surfaceflinger::{list_layers, SurfaceFlingerSource},
        valid_package_name, CaptureContext, FrameSource, FrameTimeStats,
    },
    runtime_status, save_profile, selected_runtime,
    validate::{self, parse_operator_answer},
    BenchCapture, Check, CliCommand, Runtime,
};

fn print_process(result: Result<std::process::Output, String>) -> ExitCode {
    match result {
        Ok(output) => {
            print!("{}", String::from_utf8_lossy(&output.stdout));
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn print_check(label: &str, check: Check) -> bool {
    match check {
        Check::Available(detail) => {
            println!("[ OK ] {label}: {detail}");
            true
        }
        Check::Missing(detail) => {
            println!("[ -- ] {label}: {detail}");
            false
        }
        Check::Failed(detail) => {
            println!("[ !! ] {label}: {detail}");
            false
        }
    }
}

fn info() -> ExitCode {
    match adb(&["shell", "getprop"]) {
        Ok(output) => {
            let props = String::from_utf8_lossy(&output.stdout);
            let wanted = [
                "ro.product.model",
                "ro.build.version.release",
                "ro.build.version.sdk",
                "ro.product.cpu.abi",
            ];
            let mut found = false;
            for line in props.lines() {
                if wanted.iter().any(|key| line.contains(key)) {
                    println!("{line}");
                    found = true;
                }
            }
            if found {
                ExitCode::SUCCESS
            } else {
                eprintln!("ADB responded, but Android properties were not returned");
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("Cannot retrieve Android info: {error}");
            ExitCode::FAILURE
        }
    }
}

fn status() -> ExitCode {
    let runtime = match selected_runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let (lines, running) = runtime.status_report();
    for (label, value) in lines {
        println!("{label}: {value}");
    }
    if running {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs one operation on the selected runtime and prints its message.
fn with_runtime(operation: impl FnOnce(&dyn Runtime) -> Result<String, String>) -> ExitCode {
    match selected_runtime().and_then(|runtime| operation(runtime.as_ref())) {
        Ok(message) => {
            let message = message.trim_end();
            if !message.is_empty() {
                println!("{message}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn print_metrics() -> ExitCode {
    let metrics = collect_metrics();
    let display = |value: Option<String>| value.unwrap_or_else(|| "unavailable".into());
    println!(
        "CPU: {}",
        display(metrics.cpu_percent.map(|value| format!("{value:.1}%")))
    );
    println!(
        "RAM: {}",
        match (metrics.ram_used_bytes, metrics.ram_total_bytes) {
            (Some(used), Some(total)) => format!(
                "{:.2}/{:.2} GiB",
                used as f64 / 1073741824.0,
                total as f64 / 1073741824.0
            ),
            _ => "unavailable".into(),
        }
    );
    println!(
        "GPU: {}",
        metrics.gpu_name.as_deref().unwrap_or("unavailable")
    );
    println!(
        "GPU utilization: {}",
        display(metrics.gpu_util_percent.map(|value| format!("{value:.0}%")))
    );
    println!(
        "GPU temperature: {}",
        display(metrics.gpu_temp_c.map(|value| format!("{value:.0} °C")))
    );
    println!(
        "Android process: {}",
        display(
            metrics
                .android_running
                .map(|value| if value { "running" } else { "stopped" }.into())
        )
    );
    println!("FPS: unavailable (no verified Android frame-time source configured)");
    println!("Frame-time stability: unavailable");
    match append_benchmark(&metrics) {
        Ok(path) => {
            println!("Benchmark sample saved: {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Metrics collected, but benchmark sample could not be saved: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_profile(command: CliCommand) -> ExitCode {
    match command {
        CliCommand::ProfileList => match list_profiles() {
            Ok(names) if names.is_empty() => {
                println!("No profiles saved yet.");
                ExitCode::SUCCESS
            }
            Ok(names) => {
                for name in names {
                    println!("{name}");
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        CliCommand::ProfileShow(name) => match load_profile(&name) {
            Ok(profile) => {
                print!("{}", profile.serialize());
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        CliCommand::ProfileSave(name) => {
            let profile = suprabbys_backend::GameProfile::default();
            match save_profile(&name, &profile) {
                Ok(path) => {
                    println!("Saved default Standoff 2 profile to {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("Could not save profile: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        CliCommand::ProfileApply(name) => match load_profile(&name) {
            Ok(profile) => {
                if let Err(error) = profile.validate() {
                    eprintln!("Invalid profile: {error}");
                    return ExitCode::FAILURE;
                }
                let (width, height) = profile
                    .resolution
                    .split_once('x')
                    .expect("validated resolution");
                let size = format!("{width}x{height}");
                let dpi = profile.dpi.to_string();
                if !suprabbys_backend::command_exists("adb") {
                    eprintln!("Cannot apply display settings: adb is not installed");
                    return ExitCode::FAILURE;
                }
                let commands = [
                    ["shell", "wm", "size", size.as_str()],
                    ["shell", "wm", "density", dpi.as_str()],
                ];
                for args in commands {
                    if let Err(error) = suprabbys_backend::checked_output(
                        suprabbys_backend::run("adb", &args),
                        "adb",
                    ) {
                        eprintln!("Could not apply profile display setting: {error}");
                        return ExitCode::FAILURE;
                    }
                }
                println!("Applied Android resolution {size} and density {dpi}.");
                println!("Fullscreen, stretched scaling, FPS cap and mouse sensitivity are saved in the profile but cannot be applied by the current CLI backend.");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Could not load profile: {error}");
                ExitCode::FAILURE
            }
        },
        _ => ExitCode::FAILURE,
    }
}

fn run_validate(interactive: bool) -> ExitCode {
    let runtime = match selected_runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    println!("Running read-only checks (nothing is installed, initialized or changed)...\n");
    let mut report = validate::collect(runtime.as_ref());
    if interactive {
        if !io::stdin().is_terminal() {
            eprintln!("--interactive needs a terminal on standard input");
            return ExitCode::FAILURE;
        }
        let stdin = io::stdin();
        let ask = |question: &str| -> String {
            print!("{question}");
            let _ = io::stdout().flush();
            let mut line = String::new();
            let _ = stdin.lock().read_line(&mut line);
            line
        };
        println!("Manual check for evidence level 4 (answers are recorded as operator-reported, never as verified).");
        let answer = parse_operator_answer(&ask(
            "Did the game launch, render correctly and stay stable for a full match? [y/n/skip]: ",
        ));
        let note = ask("Note (game version, map, duration; empty for none): ");
        report.record_operator_answer(4, answer, &note);
        println!();
    }
    print!("{}", report.render());
    match report.save() {
        Ok(path) => {
            println!("\nReport saved: {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("\nReport could not be saved: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_bench_layers() -> ExitCode {
    match list_layers() {
        Ok(layers) if layers.is_empty() => {
            eprintln!("SurfaceFlinger listed no layers");
            ExitCode::FAILURE
        }
        Ok(layers) => {
            for layer in layers {
                println!("{layer}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Could not list SurfaceFlinger layers: {error}");
            ExitCode::FAILURE
        }
    }
}

/// First stdout line of a successful command, trimmed.
fn first_line(result: Result<std::process::Output, String>) -> Option<String> {
    let output = result.ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
}

fn run_bench_capture(args: BenchCapture) -> ExitCode {
    if let Some(package) = args.package.as_deref() {
        if !valid_package_name(package) {
            eprintln!("Invalid Android package name: {package}");
            return ExitCode::FAILURE;
        }
    }
    let runtime = selected_runtime()
        .map(|runtime| runtime.id().to_owned())
        .unwrap_or_default();
    let mut source = SurfaceFlingerSource::new(args.layer.clone());
    let verification = source.verification();
    println!("Source: {}", source.describe());
    if !verification.is_verified() {
        println!("WARNING: source UNVERIFIED: {}", verification.note());
    }
    println!("Capturing for {} s...", args.seconds);
    let capture = match source.capture(Duration::from_secs(args.seconds)) {
        Ok(capture) => capture,
        Err(error) => {
            eprintln!("Capture failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    let stats = match capture.intervals_ms().and_then(|intervals| {
        FrameTimeStats::from_intervals_ms(&intervals, args.target_fps.map(f64::from))
    }) {
        Ok(stats) => stats,
        Err(error) => {
            eprintln!("No frame statistics: {error}");
            return ExitCode::FAILURE;
        }
    };
    let gpu = first_line(suprabbys_backend::run(
        "nvidia-smi",
        &["--query-gpu=name,driver_version", "--format=csv,noheader"],
    ));
    let (host_gpu, host_driver) = match gpu.as_deref().and_then(|line| line.rsplit_once(',')) {
        Some((name, driver)) => (Some(name.trim().to_owned()), Some(driver.trim().to_owned())),
        None => (None, None),
    };
    let context = CaptureContext {
        runtime,
        layer: args.layer.clone(),
        requested_seconds: args.seconds,
        game_version: args.package.as_deref().and_then(|package| {
            let output = adb(&["shell", "dumpsys", "package", package]).ok()?;
            parse_version_name(&String::from_utf8_lossy(&output.stdout))
        }),
        game_package: args.package.clone(),
        android_fingerprint: first_line(adb(&["shell", "getprop", "ro.build.fingerprint"])),
        host_gpu,
        host_driver,
    };
    println!(
        "\nPresented frames on this layer ({} intervals, {} polls, {} gap(s) with lost frames):",
        stats.intervals, capture.polls, capture.gaps
    );
    println!("  Average: {:.1} FPS", stats.average_fps);
    println!(
        "  Frame time: min {:.2} / p50 {:.2} / p95 {:.2} / p99 {:.2} / max {:.2} ms",
        stats.min_ms, stats.p50_ms, stats.p95_ms, stats.p99_ms, stats.max_ms
    );
    if !stats.p99_is_reliable() {
        println!(
            "  Note: fewer than {} intervals; p99 is not a reliable 1% tail.",
            suprabbys_backend::perf::MIN_INTERVALS_FOR_P99
        );
    }
    if let Some(budget) = &stats.budget {
        println!(
            "  Target {:.0} FPS ({:.2} ms): {} late frame(s), ~{} missed frame slot(s)",
            budget.target_fps, budget.budget_ms, budget.late_frames, budget.missed_frames
        );
    }
    if let Some(period) = capture.refresh_period_ns {
        println!(
            "  Display refresh reported by SurfaceFlinger: {:.2} Hz",
            1e9 / period as f64
        );
    }
    match append_frames_csv(&context, &capture, &stats) {
        Ok(path) => {
            println!("\nSaved to {}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("\nStatistics computed but not saved: {error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let parsed = parse_args(std::env::args().skip(1));
    let command = match parsed {
        Ok(command) => command,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::FAILURE;
        }
    };
    match command {
        CliCommand::Doctor => {
            let mut healthy = true;
            for (label, check) in inspect() {
                let available = print_check(label, check);
                if label != "Optional QEMU" {
                    healthy &= available;
                }
            }
            let runtime = runtime_status();
            println!("\nRuntime: {}", runtime.detail);
            println!(
                "ADB devices: {}",
                if runtime.adb_devices.is_empty() {
                    "none".into()
                } else {
                    runtime.adb_devices.join(", ")
                }
            );
            if let Some(error) = runtime.adb_error.as_deref() {
                println!("ADB detail: {error}");
            }
            println!(
                "Graphics acceleration: NOT VERIFIED; Android workload validation is required."
            );
            if healthy {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        CliCommand::Status => status(),
        CliCommand::Start => with_runtime(|runtime| runtime.start()),
        CliCommand::Stop => with_runtime(|runtime| runtime.stop()),
        CliCommand::Install(apk) => {
            if !apk.is_file() {
                eprintln!(
                    "APK file does not exist or is not a regular file: {}",
                    apk.display()
                );
                return ExitCode::FAILURE;
            }
            if apk
                .extension()
                .is_none_or(|extension| !extension.to_string_lossy().eq_ignore_ascii_case("apk"))
            {
                eprintln!("Expected an .apk file: {}", apk.display());
                return ExitCode::FAILURE;
            }
            let path = apk.to_string_lossy().into_owned();
            print_process(adb(&["install", &path]))
        }
        CliCommand::Logs => with_runtime(|runtime| runtime.logs()),
        CliCommand::Info => info(),
        CliCommand::Metrics => print_metrics(),
        CliCommand::Adb(args) => {
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            print_process(adb(&refs))
        }
        profile @ (CliCommand::ProfileList
        | CliCommand::ProfileShow(_)
        | CliCommand::ProfileSave(_)
        | CliCommand::ProfileApply(_)) => run_profile(profile),
        CliCommand::Validate { interactive } => run_validate(interactive),
        CliCommand::BenchLayers => run_bench_layers(),
        CliCommand::BenchCapture(args) => run_bench_capture(args),
    }
}
