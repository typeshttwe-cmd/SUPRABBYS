import { useCallback, useEffect, useState } from "react";
import { Crosshair, Gauge, Monitor, Power, Video, X } from "lucide-react";
import { call, gib, stepSummary } from "./api";
import type { ContainerUsage, FrameReport, GameConfig, GraphicsReport, InputStatus, Preset, Step } from "./api";
import { DisplayEditor, PerformanceEditor, PresetPicker, StepList } from "./sections";

// The in-game toolbar: a narrow strip docked beside the Android window with
// exactly four sections. Opening a section widens the window into a panel.

type Section = "controls" | "display" | "graphics" | "performance";
const SECTIONS: { id: Section; label: string; icon: typeof Crosshair }[] = [
  { id: "controls", label: "Controls", icon: Crosshair },
  { id: "display", label: "Display", icon: Monitor },
  { id: "graphics", label: "Graphics", icon: Video },
  { id: "performance", label: "Performance", icon: Gauge },
];

export default function Toolbar() {
  const [open, setOpen] = useState<Section | null>(null);
  const [config, setConfig] = useState<GameConfig | null>(null);
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [steps, setSteps] = useState<Step[]>([]);

  const load = useCallback(async () => {
    try {
      const pkg = await call<string | null>("active_game");
      if (pkg) setConfig(await call<GameConfig>("game_config", { package: pkg }));
      else setMessage("No game launched from SUPRABBYS.");
    } catch (e) { setMessage(String(e)); }
  }, []);
  useEffect(() => { void load(); }, [load]);

  async function toggle(section: Section) {
    const next = open === section ? null : section;
    setSteps([]); setMessage("");
    try { await call("toolbar_expand", { expanded: next !== null }); } catch { /* non-Hyprland: window stays as is */ }
    setOpen(next);
  }

  async function run(task: () => Promise<string | Step[]>) {
    setBusy(true); setMessage(""); setSteps([]);
    try {
      const result = await task();
      if (Array.isArray(result)) { setSteps(result); setMessage(stepSummary(result)); } else setMessage(result);
    } catch (e) { setMessage(String(e)); }
    finally { setBusy(false); }
  }

  return <div className={`toolbar-shell ${open ? "expanded" : ""}`}>
    {open && <div className="toolbar-panel">
      <div className="toolbar-head"><strong>{SECTIONS.find(s => s.id === open)?.label}</strong><button className="icon-button" onClick={() => toggle(open)} aria-label="Close panel"><X size={15} /></button></div>
      {!config ? <p className="panel-copy">{message || "Loading game settings…"}</p> : <>
        {open === "controls" && <ControlsSection config={config} setConfig={setConfig} run={run} busy={busy} />}
        {open === "display" && <div className="toolbar-body"><DisplayEditor compact display={config.display} onChange={display => setConfig({ ...config, display })} /><button className="button primary" disabled={busy} onClick={() => run(() => call<Step[]>("apply_display", { config }))}>Apply display</button></div>}
        {open === "graphics" && <GraphicsSection />}
        {open === "performance" && <PerformanceSection config={config} setConfig={setConfig} run={run} busy={busy} />}
      </>}
      {message && <div className="toolbar-message">{message}</div>}
      <StepList steps={steps} />
    </div>}
    <nav className="toolbar-strip">
      <div className="toolbar-logo"><span /></div>
      {SECTIONS.map(s => { const Icon = s.icon; return <button key={s.id} title={s.label} className={`strip-button ${open === s.id ? "active" : ""}`} onClick={() => toggle(s.id)}><Icon size={20} strokeWidth={1.8} /><span>{s.label.slice(0, 4)}</span></button>; })}
      <div className="strip-spacer" />
      <button className="strip-button" title="Close toolbar" onClick={() => call("toolbar_close")}><Power size={18} /></button>
    </nav>
  </div>;
}

type SectionProps = { config: GameConfig; setConfig: (c: GameConfig) => void; run: (task: () => Promise<string | Step[]>) => Promise<void>; busy: boolean };

function ControlsSection({ config, setConfig, run, busy }: SectionProps) {
  const [status, setStatus] = useState<InputStatus | null>(null);
  useEffect(() => {
    const poll = () => call<InputStatus>("input_status").then(setStatus).catch(() => setStatus(null));
    poll(); const timer = window.setInterval(poll, 1000); return () => window.clearInterval(timer);
  }, []);
  const keymap = config.keymap;
  const saveSensitivity = () => run(async () => {
    await call("save_game_config", { config });
    if (status?.running) await call("input_start", { keymap });
    return "Sensitivity saved.";
  });
  return <div className="toolbar-body">
    <div className="kv"><span>Key mapping</span><b className={status?.running ? "healthy" : "muted"}>{status?.running ? (status.captured ? "Captured" : "Ready") : "Off"}</b></div>
    <div className="kv"><span>Capture toggle</span><b>{keymap.toggle_key}</b></div>
    <div className="kv"><span>Controls</span><b>{keymap.controls.length}</b></div>
    {status?.running && <div className="kv"><span>Active touches</span><b>{status.active_touches}</b></div>}
    {status?.last_error && <p className="error-copy">{status.last_error}</p>}
    {!status?.running
      ? <button className="button primary" disabled={busy} onClick={() => run(() => call<string>("input_start", { keymap }))}>Enable key mapping</button>
      : <div className="button-pair">
          {status.captured
            ? <button className="button secondary" disabled={busy} onClick={() => run(() => call<string>("input_capture", { capture: false }))}>Release mouse</button>
            : <button className="button primary" disabled={busy} onClick={() => run(() => call<string>("input_capture", { capture: true }))}>Capture mouse</button>}
          <button className="button danger" disabled={busy} onClick={() => run(() => call<string>("input_stop"))}>Disable</button>
        </div>}
    <label className="slider">Mouse sensitivity <b>{keymap.sensitivity.toFixed(2)}</b>
      <input type="range" min={0.1} max={5} step={0.05} value={keymap.sensitivity} onChange={e => setConfig({ ...config, keymap: { ...keymap, sensitivity: Number(e.target.value) } })} onPointerUp={saveSensitivity} />
    </label>
    <label className="check-setting"><input type="checkbox" checked={keymap.invert_y} onChange={e => setConfig({ ...config, keymap: { ...keymap, invert_y: e.target.checked } })} /> Invert vertical look</label>
    <p className="muted-copy">Edit control positions on the launcher's Keymapping page.</p>
  </div>;
}

function GraphicsSection() {
  const [report, setReport] = useState<GraphicsReport | null>(null);
  const [error, setError] = useState("");
  useEffect(() => { call<GraphicsReport>("graphics_report").then(setReport).catch(e => setError(String(e))); }, []);
  if (error) return <p className="error-copy">{error}</p>;
  if (!report) return <p className="panel-copy">Reading renderer…</p>;
  const active = report.backends.find(b => b.active);
  const accel = report.android?.acceleration;
  return <div className="toolbar-body">
    <div className="kv"><span>Backend</span><b>{active?.name ?? "Unknown"}</b></div>
    <div className="kv"><span>Android renderer</span><b>{report.android?.gles ?? "Unavailable"}</b></div>
    <div className="kv"><span>GPU acceleration</span><b className={accel === "nvidia" ? "healthy" : accel === "software" ? "danger-text" : "muted"}>{accel === "nvidia" ? "NVIDIA (in Android)" : accel === "software" ? "Software rendering" : accel === "other_hardware" ? "Other GPU" : "Unknown"}</b></div>
    {report.android_error && <p className="muted-copy">{report.android_error}</p>}
    <p className="muted-copy">In-game quality is set inside the game. Switching backends needs root; the launcher's Graphics page lists the exact commands.</p>
  </div>;
}

function PerformanceSection({ config, setConfig, run, busy }: SectionProps) {
  const [usage, setUsage] = useState<ContainerUsage | null>(null);
  const [frames, setFrames] = useState<FrameReport | null>(null);
  useEffect(() => {
    const poll = () => call<ContainerUsage | null>("container_usage").then(setUsage).catch(() => setUsage(null));
    poll(); const timer = window.setInterval(poll, 3000); return () => window.clearInterval(timer);
  }, []);
  const pick = (preset: Preset) => run(async () => {
    const next = await call<GameConfig>("preset_config", { config, preset });
    setConfig(next);
    const steps = [...await call<Step[]>("apply_display", { config: next }), ...await call<Step[]>("apply_performance", { config: next })];
    return steps;
  });
  const measure = () => run(async () => {
    const report = await call<FrameReport>("frame_stats", { package: config.package, seconds: 2, targetFps: config.performance.refresh_cap_hz });
    setFrames(report);
    return "Measured 2 s of presented frames.";
  });
  return <div className="toolbar-body">
    <PresetPicker value={config.performance.preset} onPick={pick} disabled={busy} />
    <PerformanceEditor compact performance={config.performance} onChange={performance => setConfig({ ...config, performance })} />
    <button className="button primary" disabled={busy} onClick={() => run(() => call<Step[]>("apply_performance", { config }))}>Apply performance</button>
    <div className="kv"><span>Android CPU</span><b>{usage?.cpu_percent_of_core == null ? "—" : `${(usage.cpu_percent_of_core / usage.host_cpus).toFixed(0)}% of host`}</b></div>
    <div className="kv"><span>Android RAM</span><b>{gib(usage?.memory_bytes)}</b></div>
    <button className="button secondary" disabled={busy} onClick={measure}>Measure FPS (2 s)</button>
    {frames && <div className="frame-mini"><strong>{frames.stats.average_fps.toFixed(1)} FPS</strong><span>p50 {frames.stats.p50_ms.toFixed(2)} ms · p95 {frames.stats.p95_ms.toFixed(2)} ms · max {frames.stats.max_ms.toFixed(1)} ms</span>{!frames.verified && <small>Source unverified on this runtime</small>}</div>}
  </div>;
}
