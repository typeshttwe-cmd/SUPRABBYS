import { invoke } from "@tauri-apps/api/core";

export const STANDOFF2 = "com.axlebolt.standoff2";

export type RuntimeStatus = { installed: boolean; initialized: boolean | null; session: string | null; ip_address: string | null; container: string | null; adb_devices: string[]; adb_error: string | null; detail: string };
export type Metrics = { cpu_percent: number | null; ram_used_bytes: number | null; ram_total_bytes: number | null; gpu_name: string | null; gpu_util_percent: number | null; gpu_temp_c: number | null; gpu_memory_used_mib: number | null; gpu_memory_total_mib: number | null; android_running: boolean | null; fps: number | null; frame_time_p95_ms: number | null };
export type Diagnostic = { label: string; state: string; detail: string };
export type AndroidApp = { name: string; package: string; categories: string[] };

export type Preset = "competitive" | "balanced" | "quality" | "custom";
export type DisplaySettings = { resolution: [number, number] | null; dpi: number | null; aspect: [number, number]; window_size: [number, number] | null; fullscreen: boolean; stretched: boolean };
export type PerformanceSettings = { preset: Preset; refresh_cap_hz: number | null; low_latency: boolean };
export type Control =
  | { kind: "tap"; key: string; x: number; y: number; label: string }
  | { kind: "joystick"; up: string; down: string; left: string; right: string; x: number; y: number; radius: number; label: string }
  | { kind: "look"; x: number; y: number; span: number };
export type KeyMap = { controls: Control[]; sensitivity: number; invert_y: boolean; toggle_key: string };
export type GameConfig = { package: string; display: DisplaySettings; performance: PerformanceSettings; keymap: KeyMap };

export type Outcome = "applied" | "needs_restart" | "skipped" | "failed";
export type Step = { step: string; outcome: Outcome; detail: string };

export type Backend = { id: string; name: string; description: string; available: boolean; active: boolean; switch_command: string | null };
export type AndroidGraphics = { gles: string | null; acceleration: "nvidia" | "software" | "other_hardware" | "unknown"; egl_driver: string | null; vulkan_driver: string | null };
export type GraphicsReport = { waydroid_nvidia_installed: boolean; config: { driver_mode: string | null; native_gl: string | null } | null; backends: Backend[]; android: AndroidGraphics | null; android_error: string | null };

export type ContainerUsage = { cgroup: string; cpu_percent_of_core: number | null; host_cpus: number; memory_bytes: number | null; cpu_limit_cpus: number | null; memory_limit_bytes: number | null; processes: number | null };
export type FrameTimeStats = { intervals: number; total_ms: number; average_fps: number; min_ms: number; p50_ms: number; p95_ms: number; p99_ms: number; max_ms: number; budget: { target_fps: number; budget_ms: number; late_frames: number; missed_frames: number } | null };
export type FrameReport = { layer: string; stats: FrameTimeStats; refresh_hz: number | null; verified: boolean; note: string };

export type InputStatus = { running: boolean; captured: boolean; keyboards: string[]; mice: string[]; android_window: boolean; android_focused: boolean; active_touches: number; touch_frames: number; toggle_key: string; last_error: string | null; last_event: string | null };

export const call = <T,>(command: string, args?: Record<string, unknown>) => invoke<T>(command, args);

export const pct = (value: number | null | undefined) => value == null ? "—" : `${value.toFixed(0)}%`;
export const gib = (value: number | null | undefined) => value == null ? "—" : `${(value / 1073741824).toFixed(1)} GB`;
export const isRunning = (status: RuntimeStatus) => status.session?.toLowerCase() === "running";

export const stepSummary = (steps: Step[]) => {
  const failed = steps.filter(s => s.outcome === "failed").length;
  const restart = steps.some(s => s.outcome === "needs_restart");
  if (failed) return `${failed} of ${steps.length} steps failed.`;
  return restart ? "Applied. Some changes take effect after Android restarts." : "All settings applied.";
};
