import { useCallback, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import {
  Activity, AppWindow, ArrowDownToLine, ArrowUpRight, Check, CircleHelp, Copy, Cpu, Crosshair, Gauge,
  Gamepad2, HardDrive, LayoutDashboard, MemoryStick, MonitorCog, Play, Plus, RefreshCw, Save,
  Settings2, ShieldCheck, Square, Terminal, Trash2, Video, Wifi, X,
} from "lucide-react";
import { call, gib, isRunning, pct, STANDOFF2, stepSummary } from "./api";
import type { AndroidApp, ContainerUsage, Diagnostic, FrameReport, GameConfig, GraphicsReport, InputStatus, Metrics, Preset, RuntimeStatus, Step } from "./api";
import { ControlEditor, DisplayEditor, KeymapCanvas, newControl, PerformanceEditor, PresetPicker, StepList, usedKeys } from "./sections";

type Page = "Dashboard" | "Game Library" | "Android Runtime" | "Performance" | "Keymapping" | "Graphics" | "Settings" | "Diagnostics";
type Act = (label: string, task: () => Promise<string | Step[]>) => Promise<void>;

const navigation: { label: Page; icon: typeof LayoutDashboard; section: string }[] = [
  { label: "Dashboard", icon: LayoutDashboard, section: "Workspace" },
  { label: "Game Library", icon: Gamepad2, section: "Workspace" },
  { label: "Android Runtime", icon: AppWindow, section: "Runtime" },
  { label: "Performance", icon: Activity, section: "Runtime" },
  { label: "Keymapping", icon: Crosshair, section: "Controls" },
  { label: "Graphics", icon: Video, section: "Controls" },
  { label: "Settings", icon: Settings2, section: "System" },
  { label: "Diagnostics", icon: Terminal, section: "System" },
];

const emptyStatus: RuntimeStatus = { installed: false, initialized: null, session: null, ip_address: null, container: null, adb_devices: [], adb_error: null, detail: "Checking runtime…" };
const emptyMetrics: Metrics = { cpu_percent: null, ram_used_bytes: null, ram_total_bytes: null, gpu_name: null, gpu_util_percent: null, gpu_temp_c: null, gpu_memory_used_mib: null, gpu_memory_total_mib: null, android_running: null, fps: null, frame_time_p95_ms: null };

export default function App() {
  const [page, setPage] = useState<Page>("Dashboard");
  const [status, setStatus] = useState<RuntimeStatus>(emptyStatus);
  const [metrics, setMetrics] = useState<Metrics>(emptyMetrics);
  const [apps, setApps] = useState<AndroidApp[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);
  const [steps, setSteps] = useState<Step[]>([]);
  const [pkg, setPkg] = useState(STANDOFF2);

  const refreshing = useRef(false);
  const refresh = useCallback(async () => {
    if (refreshing.current) return;
    refreshing.current = true;
    try {
      const [s, m] = await Promise.all([call<RuntimeStatus>("runtime_status"), call<Metrics>("collect_metrics")]);
      setStatus(s); setMetrics(m);
    } catch { setMessage({ text: "Backend unavailable. Open SUPRABBYS as the Tauri desktop application.", error: true }); }
    finally { refreshing.current = false; }
  }, []);
  useEffect(() => { void refresh(); const t = window.setInterval(() => void refresh(), 4000); return () => window.clearInterval(t); }, [refresh]);

  const act: Act = useCallback(async (label, task) => {
    setBusy(true); setMessage(null); setSteps([]);
    try {
      const result = await task();
      if (Array.isArray(result)) {
        setSteps(result);
        setMessage({ text: `${label}: ${stepSummary(result)}`, error: result.some(s => s.outcome === "failed") });
      } else setMessage({ text: result || `${label} complete.`, error: false });
      void refresh();
    } catch (error) { setMessage({ text: `${label} failed: ${String(error)}`, error: true }); }
    finally { setBusy(false); }
  }, [refresh]);

  const loadApps = useCallback(() => act("App list", async () => { const list = await call<AndroidApp[]>("list_apps"); setApps(list); return `${list.length} Android apps found.`; }), [act]);
  const launch = (p: string) => act("Launch", () => call<Step[]>("launch_game", { package: p }));
  const stop = (p: string) => act("Stop", () => call<Step[]>("stop_game", { package: p }));
  const configure = (p: string) => { setPkg(p); setPage("Settings"); };

  const running = isRunning(status);
  return <div className="app-shell">
    <aside className="sidebar">
      <div className="brand"><div className="brand-mark"><span /></div><div><strong>SUPRABBYS</strong><small>ANDROID GAMING</small></div></div>
      <div className="host-card"><div className="host-symbol"><MonitorCog size={18} /></div><div className="host-copy"><strong>Gaming station</strong><span><i className={running ? "live-dot" : "idle-dot"} /> {running ? "Android running" : "Android stopped"}</span></div></div>
      <nav>{["Workspace", "Runtime", "Controls", "System"].map(section => <div className="nav-section" key={section}><span className="nav-caption">{section}</span>{navigation.filter(n => n.section === section).map(n => { const Icon = n.icon; return <button key={n.label} onClick={() => setPage(n.label)} className={`nav-item ${page === n.label ? "active" : ""}`}><Icon size={17} strokeWidth={1.8} /><span>{n.label}</span></button>; })}</div>)}</nav>
      <div className="sidebar-bottom"><div className="sidebar-note"><ShieldCheck size={16} /><span>Only measured values<br />are shown as facts.</span></div></div>
    </aside>

    <main className="main-area">
      <header className="topbar"><div className="crumb"><span>SUPRABBYS</span><span className="slash">/</span><strong>{page}</strong></div><div className="top-actions"><div className="top-runtime"><i className={running ? "live-dot" : "idle-dot"} />{running ? "Runtime active" : "Runtime stopped"}</div>{busy && <div className="top-runtime"><span className="spinner" /> Working…</div>}</div></header>
      <div className="page-content">
        {message && <div className={`toast ${message.error ? "error" : ""}`}><span>{message.text}</span><button className="icon-button" onClick={() => { setMessage(null); setSteps([]); }}><X size={15} /></button></div>}
        <StepList steps={steps} />
        {page === "Dashboard" && <Dashboard status={status} metrics={metrics} running={running} busy={busy} act={act} apps={apps} loadApps={loadApps} launch={launch} onNavigate={setPage} />}
        {page === "Game Library" && <Library apps={apps} loadApps={loadApps} busy={busy} running={running} act={act} launch={launch} stop={stop} configure={configure} />}
        {page === "Android Runtime" && <RuntimePage status={status} running={running} busy={busy} act={act} />}
        {page === "Performance" && <PerformancePage metrics={metrics} act={act} busy={busy} pkg={pkg} />}
        {page === "Keymapping" && <KeymappingPage pkg={pkg} setPkg={setPkg} apps={apps} act={act} busy={busy} />}
        {page === "Graphics" && <GraphicsPage act={act} busy={busy} />}
        {page === "Settings" && <SettingsPage pkg={pkg} setPkg={setPkg} apps={apps} act={act} busy={busy} />}
        {page === "Diagnostics" && <DiagnosticsPage act={act} busy={busy} />}
      </div>
      <footer className="statusbar"><span><i className={running ? "live-dot" : "idle-dot"} /> {running ? "Waydroid session running" : "Waydroid session stopped"}</span><span>SUPRABBYS 0.1.0</span></footer>
    </main>
  </div>;
}

// ------------------------------------------------------------ shared bits

function PageHeading({ eyebrow, title, subtitle, action }: { eyebrow: string; title: string; subtitle: string; action?: ReactNode }) {
  return <div className="page-heading"><div><span className="eyebrow">{eyebrow}</span><h1>{title}</h1><p>{subtitle}</p></div>{action}</div>;
}

function MetricCard({ icon, label, value, detail, progress }: { icon: ReactNode; label: string; value: string; detail: string; progress: number | null }) {
  return <div className="metric-card"><div className="metric-top"><div className="metric-icon">{icon}</div><span>{label}</span></div><div className="metric-value">{value}</div><div className="metric-detail">{detail}</div><div className="meter"><i style={{ width: `${Math.max(0, Math.min(progress ?? 0, 100))}%` }} /></div></div>;
}

function EmptyState({ icon, title, copy, action, label }: { icon: ReactNode; title: string; copy: string; action: () => void; label: string }) {
  return <div className="empty-state"><div className="empty-large-icon">{icon}</div><h3>{title}</h3><p>{copy}</p><button className="button secondary" onClick={action}><RefreshCw size={14} /> {label}</button></div>;
}

function GamePicker({ pkg, setPkg, apps }: { pkg: string; setPkg: (p: string) => void; apps: AndroidApp[] | null }) {
  const options = apps?.length ? apps : [{ name: "Standoff 2", package: STANDOFF2, categories: [] }];
  const known = options.some(a => a.package === pkg);
  return <label className="game-picker">Game<select value={pkg} onChange={e => setPkg(e.target.value)}>
    {!known && <option value={pkg}>{pkg}</option>}
    {options.map(a => <option key={a.package} value={a.package}>{a.name} ({a.package})</option>)}
  </select></label>;
}

function useGameConfig(pkg: string, act: Act) {
  const [config, setConfig] = useState<GameConfig | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    setConfig(null); setError("");
    call<GameConfig>("game_config", { package: pkg }).then(setConfig).catch(e => setError(String(e)));
  }, [pkg]);
  const save = () => config && act("Save", () => call<string>("save_game_config", { config }));
  return { config, setConfig, error, save };
}

// ------------------------------------------------------------- dashboard

function Dashboard({ status, metrics, running, busy, act, apps, loadApps, launch, onNavigate }: { status: RuntimeStatus; metrics: Metrics; running: boolean; busy: boolean; act: Act; apps: AndroidApp[] | null; loadApps: () => void; launch: (p: string) => void; onNavigate: (p: Page) => void }) {
  const standoff = apps?.find(a => a.package === STANDOFF2);
  return <section className="page-stack dashboard">
    <div className="welcome-row"><div><span className="eyebrow">ANDROID GAMING ON LINUX</span><h1>Ready when you are<span className="green-period">.</span></h1><p>{status.detail}</p></div><button className="button secondary" onClick={loadApps} disabled={busy || !running}><RefreshCw size={15} /> Sync library</button></div>
    <div className="hero-card"><div className="hero-text"><span className="hero-kicker"><i className={running ? "live-dot" : "idle-dot"} /> ANDROID ENVIRONMENT</span><h2>{running ? (standoff ? "Standoff 2 is ready." : "Your session is live.") : "Start Android to play."}</h2><p>{running ? "Launch a game to open the gaming window with its toolbar." : "SUPRABBYS starts the Waydroid session; nothing is installed automatically."}</p><div className="hero-buttons">
      {!running && <button className="button primary" onClick={() => act("Start", () => call<string>("runtime_action", { action: "start" }))} disabled={busy || !status.installed || status.initialized === false}><Play size={15} fill="currentColor" /> Start Android</button>}
      {running && standoff && <button className="button primary" onClick={() => launch(STANDOFF2)} disabled={busy}><Play size={15} fill="currentColor" /> Play Standoff 2</button>}
      {running && !standoff && <button className="button primary" onClick={() => onNavigate("Game Library")}><Gamepad2 size={15} /> Open library</button>}
      {running && <button className="button danger" onClick={() => act("Stop", () => call<string>("runtime_action", { action: "stop" }))} disabled={busy}><Square size={13} fill="currentColor" /> Stop Android</button>}
      <button className="button ghost" onClick={() => onNavigate("Android Runtime")}>Runtime details <ArrowUpRight size={14} /></button></div>
      {!status.installed && <p className="error-copy">Waydroid is not installed on this host. See docs/G0_INSTALLATION_PLAN.md.</p>}
    </div><div className="hero-art"><div className="orbit orbit-one" /><div className="orbit orbit-two" /><div className="hero-chip chip-one"><span>ADB</span><b>{status.adb_devices.length ? "CONNECTED" : "DISCONNECTED"}</b></div><div className="hero-device"><div className="device-screen"><div className="screen-top"><span /><span /></div><div className="screen-glow"><Gamepad2 size={31} /></div><div className="screen-lines"><i /><i /><i /></div></div><div className="device-edge" /></div><div className="hero-chip chip-two"><span>GPU</span><b>{metrics.gpu_name ? "DETECTED" : "UNAVAILABLE"}</b></div></div></div>
    <div className="section-title"><div><span className="eyebrow">LIVE SYSTEM</span><h2>Host snapshot</h2></div><button className="text-button" onClick={() => onNavigate("Performance")}>View performance <ArrowUpRight size={14} /></button></div>
    <div className="metric-grid">
      <MetricCard icon={<Cpu />} label="CPU load" value={pct(metrics.cpu_percent)} detail="Host processor" progress={metrics.cpu_percent} />
      <MetricCard icon={<MemoryStick />} label="Memory" value={gib(metrics.ram_used_bytes)} detail={metrics.ram_total_bytes == null ? "Total unavailable" : `of ${gib(metrics.ram_total_bytes)}`} progress={metrics.ram_used_bytes != null && metrics.ram_total_bytes ? metrics.ram_used_bytes / metrics.ram_total_bytes * 100 : null} />
      <MetricCard icon={<Gauge />} label="GPU load" value={pct(metrics.gpu_util_percent)} detail={metrics.gpu_name ?? "NVIDIA driver unavailable"} progress={metrics.gpu_util_percent} />
      <MetricCard icon={<Video />} label="GPU temperature" value={metrics.gpu_temp_c == null ? "—" : `${metrics.gpu_temp_c.toFixed(0)}°C`} detail="NVIDIA driver telemetry" progress={null} />
    </div>
  </section>;
}

// --------------------------------------------------------------- library

function Library({ apps, loadApps, busy, running, act, launch, stop, configure }: { apps: AndroidApp[] | null; loadApps: () => void; busy: boolean; running: boolean; act: Act; launch: (p: string) => void; stop: (p: string) => void; configure: (p: string) => void }) {
  const [apk, setApk] = useState("");
  const [filter, setFilter] = useState("");
  useEffect(() => { if (running && apps == null) loadApps(); }, [running]); // eslint-disable-line react-hooks/exhaustive-deps
  const shown = (apps ?? []).filter(a => `${a.name} ${a.package}`.toLowerCase().includes(filter.toLowerCase()))
    .sort((a, b) => (a.package === STANDOFF2 ? -1 : b.package === STANDOFF2 ? 1 : a.name.localeCompare(b.name)));
  const uninstall = (a: AndroidApp) => { if (window.confirm(`Uninstall ${a.name}? Its data inside Android is deleted.`)) void act("Uninstall", () => call<string>("uninstall_app", { package: a.package })).then(loadApps); };
  return <section className="page-stack">
    <PageHeading eyebrow="YOUR ANDROID COLLECTION" title="Game library" subtitle="Launcher apps of the running Android instance." action={<button className="button secondary" onClick={loadApps} disabled={busy || !running}><RefreshCw size={15} /> Refresh</button>} />
    <div className="install-row"><div><strong>Install an APK</strong><span>Installs or updates through ADB. Only files you choose are installed.</span></div><input value={apk} onChange={e => setApk(e.target.value)} placeholder="/home/you/Downloads/standoff2.apk" /><button className="button primary" disabled={busy || !running || !apk.trim().endsWith(".apk")} onClick={() => void act("APK install", () => call<string>("install_apk", { path: apk })).then(loadApps)}><ArrowDownToLine size={15} /> Install</button></div>
    {!running ? <div className="panel"><p className="panel-copy">Start Android to list and launch apps.</p></div>
      : apps == null ? <EmptyState icon={<Gamepad2 />} title="Library not loaded" copy="Read the launcher apps from Android." action={loadApps} label="Load apps" />
      : <>
        <input className="search" placeholder="Filter apps" value={filter} onChange={e => setFilter(e.target.value)} />
        <div className="app-grid">{shown.map(a => <div key={a.package} className={`app-card ${a.package === STANDOFF2 ? "featured" : ""}`}>
          <div className="app-icon"><Gamepad2 size={22} /></div>
          <div className="app-copy"><strong>{a.name}</strong><span>{a.package}</span></div>
          <div className="app-actions">
            <button className="button primary small-button" disabled={busy} onClick={() => launch(a.package)}><Play size={13} fill="currentColor" /> Play</button>
            <button className="button secondary small-button" disabled={busy} onClick={() => stop(a.package)}><Square size={11} fill="currentColor" /> Stop</button>
            <button className="icon-button" title="Settings" onClick={() => configure(a.package)}><Settings2 size={15} /></button>
            <button className="icon-button" title="Uninstall" disabled={busy} onClick={() => uninstall(a)}><Trash2 size={15} /></button>
          </div>
        </div>)}</div>
        {!shown.length && <p className="panel-copy">No apps match.</p>}
      </>}
  </section>;
}

// --------------------------------------------------------------- runtime

function RuntimePage({ status, running, busy, act }: { status: RuntimeStatus; running: boolean; busy: boolean; act: Act }) {
  const [info, setInfo] = useState<string | null>(null);
  const [logs, setLogs] = useState<string | null>(null);
  return <section className="page-stack">
    <PageHeading eyebrow="WAYDROID SESSION" title="Android runtime" subtitle="Start, stop and inspect the Android instance." />
    <div className="runtime-hero panel"><div className="runtime-orb"><AppWindow size={28} /></div><div className="runtime-main"><span className="eyebrow">SESSION STATE</span><h2>{running ? "Android is running" : "Android is stopped"}</h2><p>{status.detail}</p></div><div className="runtime-actions">
      {!running ? <button className="button primary" onClick={() => act("Start", () => call<string>("runtime_action", { action: "start" }))} disabled={busy || !status.installed || status.initialized === false}><Play size={16} fill="currentColor" /> Start Android</button>
        : <><button className="button secondary" onClick={() => act("Show", () => call<string>("runtime_action", { action: "show" }))} disabled={busy}><AppWindow size={15} /> Show Android</button><button className="button danger" onClick={() => act("Stop", () => call<string>("runtime_action", { action: "stop" }))} disabled={busy}><Square size={14} fill="currentColor" /> Stop</button></>}
    </div></div>
    <div className="two-col">
      <div className="panel info-panel"><div className="panel-heading"><div><span className="eyebrow">CONNECTED DEVICE</span><h3>ADB connection</h3></div><Wifi size={18} /></div><p>{status.adb_devices.length ? status.adb_devices.join(", ") : status.adb_error ?? "No ready Android device"}</p><button className="text-button" onClick={() => act("ADB", () => call<string>("adb_devices"))}>Check ADB <ArrowUpRight size={14} /></button></div>
      <div className="panel info-panel"><div className="panel-heading"><div><span className="eyebrow">ANDROID BUILD</span><h3>System information</h3></div><HardDrive size={18} /></div><pre>{info ?? "Not queried"}</pre><button className="text-button" disabled={!running} onClick={() => act("Android info", async () => { setInfo(await call<string>("android_info")); return "Android properties read."; })}>Read properties <ArrowUpRight size={14} /></button></div>
    </div>
    <div className="panel logs-panel"><div className="panel-heading"><div><span className="eyebrow">TROUBLESHOOTING</span><h3>Runtime log</h3></div><button className="button secondary small-button" onClick={() => act("Logs", async () => { setLogs(await call<string>("runtime_logs")); return "Runtime log loaded."; })}><Terminal size={14} /> Load</button></div><pre>{logs ?? "Loaded on request."}</pre></div>
  </section>;
}

// ----------------------------------------------------------- performance

function PerformancePage({ metrics, act, busy, pkg }: { metrics: Metrics; act: Act; busy: boolean; pkg: string }) {
  const [usage, setUsage] = useState<ContainerUsage | null | undefined>(undefined);
  const [frames, setFrames] = useState<FrameReport | null>(null);
  const [seconds, setSeconds] = useState(3);
  useEffect(() => {
    const poll = () => call<ContainerUsage | null>("container_usage").then(setUsage).catch(() => setUsage(null));
    poll(); const t = window.setInterval(poll, 3000); return () => window.clearInterval(t);
  }, []);
  const androidCpu = usage?.cpu_percent_of_core == null ? null : usage.cpu_percent_of_core / usage.host_cpus;
  const cpuCmd = (cpus: number) => `sudo systemctl set-property waydroid-container.service CPUQuota=${cpus * 100}%`;
  return <section className="page-stack">
    <PageHeading eyebrow="HOST AND ANDROID TELEMETRY" title="Performance" subtitle="Measured values only; a missing source shows a dash, never a false zero." action={<button className="button secondary" onClick={() => act("Benchmark", () => call<string>("record_benchmark"))}><HardDrive size={15} /> Record host sample</button>} />
    <div className="metric-grid performance-grid">
      <MetricCard icon={<Cpu />} label="Host CPU" value={pct(metrics.cpu_percent)} detail="/proc/stat" progress={metrics.cpu_percent} />
      <MetricCard icon={<MemoryStick />} label="Host RAM" value={gib(metrics.ram_used_bytes)} detail={metrics.ram_total_bytes == null ? "Total unavailable" : `of ${gib(metrics.ram_total_bytes)}`} progress={metrics.ram_used_bytes != null && metrics.ram_total_bytes ? metrics.ram_used_bytes / metrics.ram_total_bytes * 100 : null} />
      <MetricCard icon={<Gauge />} label="GPU" value={pct(metrics.gpu_util_percent)} detail={metrics.gpu_name ?? "nvidia-smi unavailable"} progress={metrics.gpu_util_percent} />
      <MetricCard icon={<AppWindow />} label="Android CPU" value={pct(androidCpu)} detail={usage === null ? "Container not running" : usage ? `${usage.processes ?? "?"} processes` : "Sampling…"} progress={androidCpu} />
    </div>
    <div className="two-col">
      <div className="panel"><div className="panel-heading"><div><span className="eyebrow">FRAME DELIVERY</span><h3>Game frame times</h3></div><Activity size={18} /></div>
        <div className="inline-form"><span>Capture</span><select value={seconds} onChange={e => setSeconds(Number(e.target.value))}>{[2, 3, 5, 10].map(s => <option key={s} value={s}>{s} s</option>)}</select><span className="muted-copy">of {pkg}</span><button className="button primary small-button" disabled={busy} onClick={() => act("Frame capture", async () => { setFrames(await call<FrameReport>("frame_stats", { package: pkg, seconds, targetFps: null })); return "Frame capture finished."; })}><Play size={13} /> Measure</button></div>
        {frames ? <><div className="timing-grid"><div><span>Average</span><strong>{frames.stats.average_fps.toFixed(1)} FPS</strong></div><div><span>p50 / p95</span><strong>{frames.stats.p50_ms.toFixed(2)} / {frames.stats.p95_ms.toFixed(2)} ms</strong></div><div><span>p99 / max</span><strong>{frames.stats.p99_ms.toFixed(2)} / {frames.stats.max_ms.toFixed(1)} ms</strong></div><div><span>Display refresh</span><strong>{frames.refresh_hz ? `${frames.refresh_hz.toFixed(0)} Hz` : "—"}</strong></div></div><p className="muted-copy">{frames.stats.intervals} intervals from {frames.layer}. {frames.verified ? "" : "Source not yet validated on this runtime."}</p></>
          : <p className="panel-copy">Start the game, then measure. Frame times come from SurfaceFlinger present timestamps over ADB.</p>}
      </div>
      <div className="panel"><div className="panel-heading"><div><span className="eyebrow">RESOURCE ALLOCATION</span><h3>Android container</h3></div><MemoryStick size={18} /></div>
        <div className="kv"><span>Memory in use</span><b>{gib(usage?.memory_bytes)}</b></div>
        <div className="kv"><span>CPU limit</span><b>{usage ? usage.cpu_limit_cpus == null ? "None (all cores)" : `${usage.cpu_limit_cpus.toFixed(1)} cores` : "—"}</b></div>
        <div className="kv"><span>Memory limit</span><b>{usage ? usage.memory_limit_bytes == null ? "None" : gib(usage.memory_limit_bytes) : "—"}</b></div>
        <p className="muted-copy">Limits are systemd properties and need root, so SUPRABBYS shows the command instead of running it. For the best FPS leave both unlimited.</p>
        <CommandLine command={cpuCmd(4)} />
        <CommandLine command="sudo systemctl set-property waydroid-container.service MemoryMax=8G" />
      </div>
    </div>
  </section>;
}

function CommandLine({ command }: { command: string }) {
  return <div className="command-line"><code>{command}</code><button className="icon-button" title="Copy" onClick={() => void navigator.clipboard?.writeText(command)}><Copy size={14} /></button></div>;
}

// ------------------------------------------------------------ keymapping

function KeymappingPage({ pkg, setPkg, apps, act, busy }: { pkg: string; setPkg: (p: string) => void; apps: AndroidApp[] | null; act: Act; busy: boolean }) {
  const { config, setConfig, error, save } = useGameConfig(pkg, act);
  const [keyNames, setKeyNames] = useState<string[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [status, setStatus] = useState<InputStatus | null>(null);
  useEffect(() => { call<string[]>("key_names").then(setKeyNames).catch(() => setKeyNames([])); }, []);
  useEffect(() => {
    const poll = () => call<InputStatus>("input_status").then(setStatus).catch(() => setStatus(null));
    poll(); const t = window.setInterval(poll, 1000); return () => window.clearInterval(t);
  }, []);
  if (error) return <section className="page-stack"><p className="error-copy">{error}</p></section>;
  if (!config) return <section className="page-stack"><p className="panel-copy">Loading…</p></section>;
  const keymap = config.keymap;
  const setKeymap = (k: typeof keymap) => setConfig({ ...config, keymap: k });
  const add = (kind: "tap" | "joystick" | "look") => { setKeymap({ ...keymap, controls: [...keymap.controls, newControl(kind, usedKeys(keymap), keyNames)] }); setSelected(keymap.controls.length); };
  const hasLook = keymap.controls.some(c => c.kind === "look");
  const sel = selected != null ? keymap.controls[selected] : null;
  return <section className="page-stack">
    <PageHeading eyebrow="KEYBOARD AND MOUSE TO TOUCH" title="Keymapping" subtitle="Drag controls onto the game layout. Keys become touches on a virtual touchscreen; nothing inside Android is modified." action={<GamePicker pkg={pkg} setPkg={p => { setPkg(p); setSelected(null); }} apps={apps} />} />
    <div className="keymap-layout">
      <div className="panel">
        <div className="panel-heading"><div><span className="eyebrow">LAYOUT</span><h3>{keymap.controls.length} controls</h3></div><div className="button-pair">
          <button className="button secondary small-button" onClick={() => add("tap")}><Plus size={13} /> Button</button>
          <button className="button secondary small-button" onClick={() => add("joystick")}><Plus size={13} /> Joystick</button>
          <button className="button secondary small-button" disabled={hasLook} onClick={() => add("look")}><Plus size={13} /> Camera</button>
        </div></div>
        <KeymapCanvas keymap={keymap} onChange={setKeymap} selected={selected} onSelect={setSelected} />
      </div>
      <div className="page-stack">
        <div className="panel">
          <span className="eyebrow">{sel ? "SELECTED CONTROL" : "PROFILE"}</span>
          {sel ? <ControlEditor control={sel} keyNames={keyNames} onChange={c => setKeymap({ ...keymap, controls: keymap.controls.map((x, i) => i === selected ? c : x) })} onDelete={() => { setKeymap({ ...keymap, controls: keymap.controls.filter((_, i) => i !== selected) }); setSelected(null); }} />
            : <div className="field-stack">
              <label className="slider">Mouse sensitivity <b>{keymap.sensitivity.toFixed(2)}</b><input type="range" min={0.1} max={5} step={0.05} value={keymap.sensitivity} onChange={e => setKeymap({ ...keymap, sensitivity: Number(e.target.value) })} /></label>
              <label className="check-setting"><input type="checkbox" checked={keymap.invert_y} onChange={e => setKeymap({ ...keymap, invert_y: e.target.checked })} /> Invert vertical look</label>
              <label>Capture toggle key<select value={keymap.toggle_key} onChange={e => setKeymap({ ...keymap, toggle_key: e.target.value })}>{keyNames.filter(k => !k.startsWith("MOUSE") && !k.startsWith("WHEEL")).map(k => <option key={k}>{k}</option>)}</select></label>
            </div>}
          <div className="button-pair"><button className="button primary" disabled={busy} onClick={save}><Save size={14} /> Save profile</button></div>
        </div>
        <div className="panel">
          <span className="eyebrow">LIVE SESSION</span>
          <div className="kv"><span>State</span><b className={status?.running ? "healthy" : "muted"}>{status?.running ? (status.captured ? "Captured" : "Ready, not captured") : "Off"}</b></div>
          {status?.running && <><div className="kv"><span>Game window</span><b>{status.android_window ? (status.android_focused ? "Focused" : "Open") : "Not open"}</b></div><div className="kv"><span>Keyboards / mice</span><b>{status.keyboards.length} / {status.mice.length}</b></div><div className="kv"><span>Touch frames sent</span><b>{status.touch_frames}</b></div></>}
          {status?.last_error && <p className="error-copy">{status.last_error}</p>}
          <div className="button-pair">
            {!status?.running ? <button className="button primary" disabled={busy} onClick={() => act("Key mapping", () => call<string>("input_start", { keymap }))}><Play size={13} /> Enable</button>
              : <><button className="button secondary" disabled={busy} onClick={() => act("Key mapping", () => call<string>("input_start", { keymap }))}>Push layout</button><button className="button danger" disabled={busy} onClick={() => act("Key mapping", () => call<string>("input_stop"))}>Disable</button></>}
          </div>
          <p className="muted-copy">Press {keymap.toggle_key} in the game window to capture or release. Focus leaving the game always releases. Needs read access to /dev/input (the <code>input</code> group) and /dev/uinput.</p>
        </div>
      </div>
    </div>
  </section>;
}

// -------------------------------------------------------------- graphics

function GraphicsPage({ act, busy }: { act: Act; busy: boolean }) {
  const [report, setReport] = useState<GraphicsReport | null>(null);
  const load = useCallback(() => act("Graphics", async () => { setReport(await call<GraphicsReport>("graphics_report")); return "Renderer information refreshed."; }), [act]);
  useEffect(() => { void load(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const a = report?.android;
  return <section className="page-stack">
    <PageHeading eyebrow="RENDERING BACKENDS" title="Graphics" subtitle="Acceleration is read from inside Android, not assumed from the host." action={<button className="button secondary" onClick={load} disabled={busy}><RefreshCw size={15} /> Re-check</button>} />
    <div className="panel"><div className="panel-heading"><div><span className="eyebrow">INSIDE ANDROID</span><h3>Active renderer</h3></div><Video size={18} /></div>
      {a ? <><div className="kv"><span>GLES renderer</span><b>{a.gles ?? "Not reported"}</b></div><div className="kv"><span>GPU acceleration</span><b className={a.acceleration === "nvidia" ? "healthy" : a.acceleration === "software" ? "danger-text" : "muted"}>{{ nvidia: "NVIDIA hardware", software: "Software rendering", other_hardware: "Other hardware", unknown: "Unknown" }[a.acceleration]}</b></div><div className="kv"><span>EGL / Vulkan driver</span><b>{a.egl_driver ?? "—"} / {a.vulkan_driver ?? "—"}</b></div></>
        : <p className="panel-copy">{report?.android_error ?? "Start Android to read its renderer."}</p>}
    </div>
    <div className="panel"><div className="panel-heading"><div><span className="eyebrow">WAYDROID BACKENDS</span><h3>{report?.waydroid_nvidia_installed ? "waydroid-nvidia installed" : "waydroid-nvidia not installed"}</h3></div></div>
      <div className="backend-list">{(report?.backends ?? []).map(b => <div key={b.id} className={`backend-row ${b.active ? "active" : ""}`}>
        <div><strong>{b.name}</strong><span>{b.description}</span>{b.switch_command && <CommandLine command={b.switch_command} />}</div>
        <span className={`state-pill ${b.active ? "available" : b.available ? "skipped" : "missing"}`}>{b.active ? "active" : b.available ? "available" : "unavailable"}</span>
      </div>)}</div>
      <p className="muted-copy">Switching needs root and a restart of the Android session; run the command in a terminal, then restart Android here.</p>
    </div>
    <div className="caution-panel"><CircleHelp size={17} /><p><strong>Graphics quality is chosen inside the game.</strong> SUPRABBYS does not modify game files. Lower in-game quality and resolution (Display) are the supported ways to trade quality for FPS.</p></div>
  </section>;
}

// -------------------------------------------------------------- settings

function SettingsPage({ pkg, setPkg, apps, act, busy }: { pkg: string; setPkg: (p: string) => void; apps: AndroidApp[] | null; act: Act; busy: boolean }) {
  const { config, setConfig, error, save } = useGameConfig(pkg, act);
  if (error) return <section className="page-stack"><p className="error-copy">{error}</p></section>;
  if (!config) return <section className="page-stack"><p className="panel-copy">Loading…</p></section>;
  const preset = (p: Preset) => act("Preset", async () => { setConfig(await call<GameConfig>("preset_config", { config, preset: p })); return `${p} preset loaded. Save or apply to use it.`; });
  return <section className="page-stack">
    <PageHeading eyebrow="PER-GAME SETTINGS" title="Game settings" subtitle="Display and performance for each game. Applied automatically at launch; apply now while the game runs." action={<GamePicker pkg={pkg} setPkg={setPkg} apps={apps} />} />
    <div className="panel"><span className="eyebrow">PRESET</span><PresetPicker value={config.performance.preset} onPick={preset} disabled={busy} /></div>
    <div className="two-col">
      <div className="panel settings-col"><span className="eyebrow">DISPLAY</span><DisplayEditor display={config.display} onChange={display => setConfig({ ...config, display, performance: { ...config.performance, preset: "custom" } })} /><button className="button secondary" disabled={busy} onClick={() => act("Display", () => call<Step[]>("apply_display", { config }))}>Save + apply display</button></div>
      <div className="panel settings-col"><span className="eyebrow">PERFORMANCE</span><PerformanceEditor performance={config.performance} onChange={performance => setConfig({ ...config, performance })} /><button className="button secondary" disabled={busy} onClick={() => act("Performance", () => call<Step[]>("apply_performance", { config }))}>Save + apply performance</button></div>
    </div>
    <div className="button-pair"><button className="button primary" disabled={busy} onClick={save}><Check size={14} /> Save settings</button></div>
    <div className="caution-panel"><CircleHelp size={17} /><p><strong>Standoff 2 caps its own frame rate.</strong> The FPS limit here is the refresh rate Android sees; the game never renders faster than its in-game limit, whatever the monitor rate.</p></div>
  </section>;
}

// ----------------------------------------------------------- diagnostics

function DiagnosticsPage({ act, busy }: { act: Act; busy: boolean }) {
  const [items, setItems] = useState<Diagnostic[]>([]);
  const [log, setLog] = useState<string | null>(null);
  const run = () => act("Diagnostics", async () => { setItems(await call<Diagnostic[]>("diagnostics")); return "Host checks refreshed."; });
  return <section className="page-stack">
    <PageHeading eyebrow="HOST READINESS" title="Diagnostics" subtitle="Missing dependencies and unsupported configurations." action={<button className="button primary" onClick={run} disabled={busy}><RefreshCw size={15} /> Run checks</button>} />
    <div className="panel diagnostics-list">{items.length ? items.map(item => <div key={item.label} className="diagnostic-row"><div className={`check-icon ${item.state}`}>{item.state === "available" ? <Check size={15} /> : <X size={15} />}</div><div className="diagnostic-name"><strong>{item.label}</strong><span>{item.detail}</span></div><span className={`state-pill ${item.state}`}>{item.state}</span></div>)
      : <EmptyState icon={<Terminal />} title="No checks run yet" copy="Checks host tools, Wayland, binder and the NVIDIA driver." action={run} label="Run diagnostics" />}</div>
    <div className="panel logs-panel"><div className="panel-heading"><div><span className="eyebrow">APPLICATION LOG</span><h3>SUPRABBYS log</h3></div><button className="button secondary small-button" onClick={() => act("Log", async () => { setLog(await call<string>("app_log")); return "Log loaded."; })}><Terminal size={14} /> Load last 200 lines</button></div><pre>{log ?? "~/.local/state/suprabbys/suprabbys.log"}</pre></div>
  </section>;
}
