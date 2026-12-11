use std::{path::PathBuf, sync::Mutex, thread, time::Duration};
use suprabbys_backend::{
    adb,
    android::validate_apk_path,
    android::AndroidApp,
    android_info as read_android_info, append_benchmark, collect_metrics as read_metrics,
    game::{self, GameConfig, Preset},
    gaming::{self, FrameReport, Outcome, Step},
    graphics::{self, GraphicsReport},
    input::{evdev, keys, InputSession, InputStatus, KeyMap},
    inspect_details, log,
    resources::{self, ContainerUsage},
    runtime_status as read_status, selected_runtime,
    window::{self, Rect},
    Diagnostic, Metrics, RuntimeStatus,
};
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};

/// Width of the docked toolbar strip and of its expanded panel, in layout px.
const TOOLBAR_WIDTH: i32 = 64;
const TOOLBAR_EXPANDED: i32 = 380;
const TOOLBAR_HEIGHT: i32 = 560;
const TOOLBAR_LABEL: &str = "toolbar";

#[derive(Default)]
struct AppState {
    input: Mutex<Option<InputSession>>,
    /// The user's `allow_tearing` before low latency changed it.
    tearing_before: Mutex<Option<bool>>,
    /// Package of the game launched through SUPRABBYS.
    active_game: Mutex<Option<String>>,
    /// Where the toolbar strip sits; the expanded panel grows leftwards.
    toolbar_rect: Mutex<Option<Rect>>,
}

// Every command runs child processes, sleeps or does file I/O. Synchronous
// Tauri commands execute on the main thread and would freeze the window, so
// each command is async and moves its work onto the blocking thread pool.
async fn blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("Background task failed: {error}"))?
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn step(name: &str, outcome: Outcome, detail: impl Into<String>) -> Step {
    Step {
        step: name.into(),
        outcome,
        detail: detail.into(),
    }
}

fn result_step(name: &str, result: Result<String, String>) -> Step {
    match result {
        Ok(detail) => step(name, Outcome::Applied, detail),
        Err(error) => {
            log::error("apply", &format!("{name}: {error}"));
            step(name, Outcome::Failed, error)
        }
    }
}

// ---------------------------------------------------------------- runtime

#[tauri::command]
async fn runtime_status() -> Result<RuntimeStatus, String> {
    blocking(|| Ok(read_status())).await
}

#[tauri::command]
async fn collect_metrics() -> Result<Metrics, String> {
    blocking(|| Ok(read_metrics())).await
}

#[tauri::command]
async fn record_benchmark() -> Result<String, String> {
    blocking(|| {
        let path = append_benchmark(&read_metrics())?;
        Ok(format!("Saved benchmark sample to {}", path.display()))
    })
    .await
}

#[tauri::command]
async fn diagnostics() -> Result<Vec<Diagnostic>, String> {
    blocking(|| Ok(inspect_details())).await
}

#[tauri::command]
async fn runtime_action(action: String) -> Result<String, String> {
    blocking(move || {
        let runtime = selected_runtime()?;
        let result = match action.as_str() {
            "start" => runtime.start(),
            "stop" => runtime.stop(),
            "show" => runtime.show_display(),
            _ => Err(format!("Unsupported runtime action: {action}")),
        };
        log::logged("runtime", &action, result)
    })
    .await
}

#[tauri::command]
async fn android_info() -> Result<String, String> {
    blocking(read_android_info).await
}

#[tauri::command]
async fn runtime_logs() -> Result<String, String> {
    blocking(|| selected_runtime()?.logs()).await
}

#[tauri::command]
async fn app_log() -> Result<String, String> {
    blocking(|| log::tail(200)).await
}

#[tauri::command]
async fn adb_devices() -> Result<String, String> {
    blocking(|| {
        let output = adb(&["devices", "-l"])?;
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .await
}

// ------------------------------------------------------------------- apps

#[tauri::command]
async fn list_apps() -> Result<Vec<AndroidApp>, String> {
    blocking(|| selected_runtime()?.apps()).await
}

#[tauri::command]
async fn install_apk(path: String) -> Result<String, String> {
    blocking(move || {
        let path = PathBuf::from(path.trim());
        validate_apk_path(&path)?;
        log::logged("apps", "install", selected_runtime()?.install_apk(&path))
    })
    .await
}

#[tauri::command]
async fn uninstall_app(package: String) -> Result<String, String> {
    blocking(move || {
        log::logged(
            "apps",
            "uninstall",
            selected_runtime()?.uninstall_app(&package),
        )
    })
    .await
}

// ----------------------------------------------------------- game config

#[tauri::command]
async fn game_config(package: String) -> Result<GameConfig, String> {
    blocking(move || game::load_config(&package)).await
}

#[tauri::command]
async fn save_game_config(config: GameConfig) -> Result<String, String> {
    blocking(move || {
        let path = game::save_config(&config)?;
        Ok(format!("Saved settings to {}", path.display()))
    })
    .await
}

/// Returns `config` with `preset` applied for the current monitor; nothing
/// is saved or applied.
#[tauri::command]
async fn preset_config(mut config: GameConfig, preset: Preset) -> Result<GameConfig, String> {
    blocking(move || {
        let (w, h, hz) = gaming::preset_monitor();
        config.apply_preset(preset, (w, h), hz);
        config.validate()?;
        Ok(config)
    })
    .await
}

#[tauri::command]
async fn active_game(state: State<'_, AppState>) -> Result<Option<String>, String> {
    Ok(lock(&state.active_game).clone())
}

// ------------------------------------------------------ toolbar placement

/// The toolbar's Hyprland window, waiting briefly for it to map.
fn toolbar_client() -> Result<window::Client, String> {
    let pid = std::process::id();
    for _ in 0..40 {
        if let Some(c) = window::find_toolbar(&window::clients()?, pid) {
            return Ok(c.clone());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("The toolbar window did not appear in Hyprland".into())
}

/// Puts the toolbar next to (windowed) or over the right edge of
/// (fullscreen) the Android window.
fn place_toolbar(
    state: &AppState,
    layout: Option<window::Layout>,
    expanded: bool,
) -> Result<String, String> {
    if !window::available() {
        return Ok("Toolbar opened as a normal window (automatic placement needs Hyprland)".into());
    }
    let strip = match layout {
        Some(layout) => layout.toolbar,
        None => {
            let android = window::android_window()?.ok_or("The Android window is not open")?;
            let monitor = window::monitor_of(&android)?;
            let (mw, mh) = monitor.logical_size();
            window::fullscreen_toolbar(
                (monitor.x, monitor.y, mw, mh),
                TOOLBAR_WIDTH,
                TOOLBAR_HEIGHT,
            )
        }
    };
    *lock(&state.toolbar_rect) = Some(strip);
    resize_toolbar(strip, expanded)
}

fn resize_toolbar(strip: Rect, expanded: bool) -> Result<String, String> {
    let client = toolbar_client()?;
    window::set_floating(&client.address, true)?;
    let rect = if expanded {
        Rect {
            x: strip.x + strip.width - TOOLBAR_EXPANDED,
            width: TOOLBAR_EXPANDED,
            ..strip
        }
    } else {
        strip
    };
    window::place(&client.address, rect)?;
    // Pinned floating windows stay above the fullscreen game.
    window::set_pinned(&client.address, true)?;
    Ok(format!(
        "Toolbar docked at {},{} ({}x{})",
        rect.x, rect.y, rect.width, rect.height
    ))
}

fn open_toolbar_window(app: &tauri::AppHandle) -> Result<(), String> {
    if app.get_webview_window(TOOLBAR_LABEL).is_some() {
        return Ok(());
    }
    WebviewWindowBuilder::new(
        app,
        TOOLBAR_LABEL,
        WebviewUrl::App("index.html#toolbar".into()),
    )
    .title(window::TOOLBAR_TITLE)
    .inner_size(TOOLBAR_WIDTH as f64, TOOLBAR_HEIGHT as f64)
    .decorations(false)
    .resizable(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .focused(false)
    .build()
    .map(|_| ())
    .map_err(|e| format!("Could not open the toolbar: {e}"))
}

fn close_toolbar_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window(TOOLBAR_LABEL) {
        let _ = w.close();
    }
}

#[tauri::command]
async fn toolbar_expand(expanded: bool, state: State<'_, AppState>) -> Result<String, String> {
    let strip = lock(&state.toolbar_rect).ok_or("The toolbar is not docked")?;
    blocking(move || resize_toolbar(strip, expanded)).await
}

#[tauri::command]
async fn toolbar_close(app: tauri::AppHandle) -> Result<(), String> {
    close_toolbar_window(&app);
    Ok(())
}

// ------------------------------------------------------ launch and apply

fn display_steps(app: &tauri::AppHandle, config: &GameConfig) -> Vec<Step> {
    let state = app.state::<AppState>();
    let mut steps = match selected_runtime() {
        Ok(runtime) => gaming::apply_android_display(runtime.as_ref(), &config.display),
        Err(e) => vec![step("Android display", Outcome::Failed, e)],
    };
    if !window::available() {
        steps.push(step(
            "Game window",
            Outcome::Skipped,
            "Window control needs Hyprland",
        ));
        return steps;
    }
    match gaming::arrange_android_window(&config.display, TOOLBAR_WIDTH) {
        Ok((_, layout)) => {
            steps.push(step(
                "Game window",
                Outcome::Applied,
                if config.display.fullscreen {
                    "Fullscreen".to_owned()
                } else {
                    "Windowed at the chosen aspect ratio".to_owned()
                },
            ));
            if app.get_webview_window(TOOLBAR_LABEL).is_some() {
                steps.push(result_step("Toolbar", place_toolbar(&state, layout, false)));
            }
        }
        Err(e) => steps.push(step("Game window", Outcome::Failed, e)),
    }
    steps
}

fn performance_steps(app: &tauri::AppHandle, config: &GameConfig) -> Vec<Step> {
    let state = app.state::<AppState>();
    match selected_runtime() {
        Ok(runtime) => {
            let mut tearing = lock(&state.tearing_before);
            gaming::apply_performance(runtime.as_ref(), &config.performance, &mut tearing)
        }
        Err(e) => vec![step("Performance", Outcome::Failed, e)],
    }
}

/// Shows Android, starts the game, applies its saved settings and opens
/// the toolbar.
#[tauri::command]
async fn launch_game(package: String, app: tauri::AppHandle) -> Result<Vec<Step>, String> {
    let config = blocking({
        let package = package.clone();
        move || game::load_config(&package)
    })
    .await?;
    let worker = app.clone();
    let mut steps = blocking(move || {
        let runtime = selected_runtime()?;
        let mut steps = vec![result_step(
            "Android display window",
            runtime.show_display(),
        )];
        let launched = runtime.launch_app(&config.package);
        let ok = launched.is_ok();
        steps.push(result_step("Launch", launched));
        if ok {
            // The game window needs a moment to map before it can be arranged.
            thread::sleep(Duration::from_millis(800));
            steps.extend(display_steps(&worker, &config));
            steps.extend(performance_steps(&worker, &config));
        }
        Ok(steps)
    })
    .await?;
    if steps
        .iter()
        .any(|s| s.step == "Launch" && s.outcome == Outcome::Applied)
    {
        *lock(&app.state::<AppState>().active_game) = Some(package);
        match open_toolbar_window(&app) {
            Ok(()) => {
                let worker = app.clone();
                let placed = blocking(move || {
                    // Fresh layout for the toolbar now that its window exists.
                    let config_layout = window::android_window()
                        .ok()
                        .flatten()
                        .filter(|c| !c.is_fullscreen())
                        .map(|c| {
                            let r = c.rect();
                            window::Layout {
                                game: r,
                                toolbar: Rect {
                                    x: r.x + r.width,
                                    y: r.y,
                                    width: TOOLBAR_WIDTH,
                                    height: r.height,
                                },
                            }
                        });
                    place_toolbar(&worker.state::<AppState>(), config_layout, false)
                })
                .await;
                steps.push(result_step("Toolbar", placed));
            }
            Err(e) => steps.push(step("Toolbar", Outcome::Failed, e)),
        }
    }
    Ok(steps)
}

#[tauri::command]
async fn stop_game(package: String, app: tauri::AppHandle) -> Result<Vec<Step>, String> {
    let state = app.state::<AppState>();
    let mut steps = Vec::new();
    if let Some(session) = lock(&state.input).take() {
        session.stop();
        steps.push(step(
            "Key mapping",
            Outcome::Applied,
            "Input released and virtual devices removed",
        ));
    }
    close_toolbar_window(&app);
    *lock(&state.active_game) = None;
    let worker = app.clone();
    steps.extend(
        blocking(move || {
            let state = worker.state::<AppState>();
            let mut steps = vec![result_step("Stop", selected_runtime()?.stop_app(&package))];
            let mut tearing = lock(&state.tearing_before);
            if tearing.is_some() {
                steps.push(gaming::apply_low_latency(false, &mut tearing));
            }
            Ok(steps)
        })
        .await?,
    );
    Ok(steps)
}

/// Saves `config` and applies its DISPLAY settings now.
#[tauri::command]
async fn apply_display(config: GameConfig, app: tauri::AppHandle) -> Result<Vec<Step>, String> {
    blocking(move || {
        game::save_config(&config)?;
        Ok(display_steps(&app, &config))
    })
    .await
}

/// Saves `config` and applies its PERFORMANCE settings now.
#[tauri::command]
async fn apply_performance(config: GameConfig, app: tauri::AppHandle) -> Result<Vec<Step>, String> {
    blocking(move || {
        game::save_config(&config)?;
        Ok(performance_steps(&app, &config))
    })
    .await
}

// ---------------------------------------------- graphics and performance

#[tauri::command]
async fn graphics_report() -> Result<GraphicsReport, String> {
    blocking(|| {
        let device = selected_runtime().and_then(|r| r.device());
        Ok(graphics::report(device))
    })
    .await
}

#[tauri::command]
async fn container_usage() -> Result<Option<ContainerUsage>, String> {
    blocking(|| resources::container_usage(Duration::from_millis(500))).await
}

#[tauri::command]
async fn frame_stats(
    package: String,
    seconds: f64,
    target_fps: Option<f64>,
) -> Result<FrameReport, String> {
    blocking(move || gaming::frame_report(&package, seconds, target_fps)).await
}

// ------------------------------------------------------------- key mapping

#[tauri::command]
async fn key_names() -> Result<Vec<String>, String> {
    Ok(keys::all_names().into_iter().map(str::to_owned).collect())
}

#[tauri::command]
async fn input_devices() -> Result<Vec<(String, String)>, String> {
    blocking(|| {
        Ok(evdev::list_devices()?
            .into_iter()
            .map(|d| (d.name.clone(), format!("{:?}", d.kind)))
            .collect())
    })
    .await
}

#[tauri::command]
async fn input_status(state: State<'_, AppState>) -> Result<InputStatus, String> {
    Ok(lock(&state.input)
        .as_ref()
        .map(InputSession::status)
        .unwrap_or_default())
}

#[tauri::command]
async fn input_start(keymap: KeyMap, app: tauri::AppHandle) -> Result<String, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let mut slot = lock(&state.input);
        if let Some(session) = slot.as_ref() {
            session.set_keymap(keymap)?;
            return Ok("Key map updated in the running session.".into());
        }
        let toggle = keymap.toggle_key.clone();
        *slot = Some(log::logged("input", "start", InputSession::start(keymap))?);
        Ok(format!(
            "Key mapping ready. Press {toggle} in the game window to capture or release the mouse."
        ))
    })
    .await
}

#[tauri::command]
async fn input_stop(state: State<'_, AppState>) -> Result<String, String> {
    let session = lock(&state.input).take();
    match session {
        Some(session) => {
            blocking(move || {
                session.stop();
                Ok("Key mapping stopped; input released.".into())
            })
            .await
        }
        None => Ok("Key mapping was not running.".into()),
    }
}

/// Focuses the Android window, then captures (focus loss would release it
/// again immediately).
#[tauri::command]
async fn input_capture(capture: bool, app: tauri::AppHandle) -> Result<String, String> {
    blocking(move || {
        let state = app.state::<AppState>();
        let slot = lock(&state.input);
        let session = slot.as_ref().ok_or("Key mapping is not running")?;
        if capture {
            let android = window::android_window()?.ok_or("The Android window is not open")?;
            window::focus(&android.address)?;
            thread::sleep(Duration::from_millis(150));
            session.capture()?;
            Ok("Mouse and keyboard captured by the game.".into())
        } else {
            session.release()?;
            Ok("Mouse and keyboard released.".into())
        }
    })
    .await
}

fn main() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            runtime_status,
            collect_metrics,
            record_benchmark,
            diagnostics,
            runtime_action,
            android_info,
            runtime_logs,
            app_log,
            adb_devices,
            list_apps,
            install_apk,
            uninstall_app,
            game_config,
            save_game_config,
            preset_config,
            active_game,
            toolbar_expand,
            toolbar_close,
            launch_game,
            stop_game,
            apply_display,
            apply_performance,
            graphics_report,
            container_usage,
            frame_stats,
            key_names,
            input_devices,
            input_status,
            input_start,
            input_stop,
            input_capture,
        ])
        .on_window_event(|window, event| {
            // Closing the launcher must never leave input grabbed.
            if window.label() == "main" {
                if let tauri::WindowEvent::Destroyed = event {
                    if let Some(session) = lock(&window.state::<AppState>().input).take() {
                        session.stop();
                    }
                    close_toolbar_window(window.app_handle());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("SUPRABBYS desktop application failed to start");
}
