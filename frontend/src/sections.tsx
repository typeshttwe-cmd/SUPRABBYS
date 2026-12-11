import { useRef } from "react";
import type { Control, DisplaySettings, GameConfig, KeyMap, PerformanceSettings, Preset, Step } from "./api";

// Editors shared by the launcher pages and the in-game toolbar. They only
// edit a GameConfig; saving and applying is done by the caller.

export const RESOLUTIONS: [number, number][] = [[1280, 720], [1600, 900], [1920, 1080], [2560, 1440], [1280, 960], [1440, 1080]];
export const ASPECTS: [number, number][] = [[16, 9], [16, 10], [4, 3], [21, 9]];
export const PRESETS: { id: Preset; label: string; note: string }[] = [
  { id: "competitive", label: "Competitive", note: "720p, low latency" },
  { id: "balanced", label: "Balanced", note: "900p, synced" },
  { id: "quality", label: "Quality", note: "Native, 120 Hz cap" },
  { id: "custom", label: "Custom", note: "Your values" },
];

const pair = (value: string): [number, number] | null => {
  if (value === "auto") return null;
  const [a, b] = value.split("x").map(Number);
  return [a, b];
};
const pairText = (value: [number, number] | null) => value ? `${value[0]}x${value[1]}` : "auto";

export function DisplayEditor({ display, onChange, compact }: { display: DisplaySettings; onChange: (d: DisplaySettings) => void; compact?: boolean }) {
  const set = <K extends keyof DisplaySettings>(key: K, value: DisplaySettings[K]) => onChange({ ...display, [key]: value });
  const resolutions = display.resolution && !RESOLUTIONS.some(r => pairText(r) === pairText(display.resolution)) ? [...RESOLUTIONS, display.resolution] : RESOLUTIONS;
  return <div className={compact ? "field-stack" : "profile-grid"}>
    <label>Resolution<select value={pairText(display.resolution)} onChange={e => { const r = pair(e.target.value); onChange({ ...display, resolution: r, stretched: r ? display.stretched : false }); }}>
      <option value="auto">Window size (native)</option>
      {resolutions.map(r => <option key={pairText(r)} value={pairText(r)}>{r[0]} × {r[1]}</option>)}
    </select></label>
    <label>DPI<input type="number" min={72} max={640} placeholder="Default" value={display.dpi ?? ""} onChange={e => set("dpi", e.target.value === "" ? null : Number(e.target.value))} /></label>
    <label>Aspect ratio (windowed)<select value={pairText(display.aspect)} onChange={e => set("aspect", pair(e.target.value) ?? [16, 9])}>
      {ASPECTS.map(a => <option key={pairText(a)} value={pairText(a)}>{a[0]}:{a[1]}</option>)}
    </select></label>
    <label>Window mode<select value={display.fullscreen ? "full" : "window"} onChange={e => set("fullscreen", e.target.value === "full")}>
      <option value="full">Fullscreen</option><option value="window">Windowed</option>
    </select></label>
    <label className="check-setting"><input type="checkbox" checked={display.stretched} disabled={!display.resolution} onChange={e => set("stretched", e.target.checked)} /> Stretched resolution <small>(needs a fixed resolution; applies after Android restarts)</small></label>
  </div>;
}

export function PerformanceEditor({ performance, onChange, monitorHz, compact }: { performance: PerformanceSettings; onChange: (p: PerformanceSettings) => void; monitorHz?: number; compact?: boolean }) {
  const set = <K extends keyof PerformanceSettings>(key: K, value: PerformanceSettings[K]) => onChange({ ...performance, [key]: value, preset: "custom" });
  const caps = [30, 60, 90, 120, 144, 165, 240].filter(hz => !monitorHz || hz <= monitorHz);
  return <div className={compact ? "field-stack" : "profile-grid"}>
    <label>FPS limit (refresh reported to Android)<select value={performance.refresh_cap_hz ?? "none"} onChange={e => set("refresh_cap_hz", e.target.value === "none" ? null : Number(e.target.value))}>
      <option value="none">Monitor rate{monitorHz ? ` (${monitorHz} Hz)` : ""}</option>
      {caps.map(hz => <option key={hz} value={hz}>{hz} FPS</option>)}
    </select></label>
    <label className="check-setting"><input type="checkbox" checked={performance.low_latency} onChange={e => set("low_latency", e.target.checked)} /> Low latency (allow tearing) <small>Hyprland only; may tear</small></label>
  </div>;
}

export function PresetPicker({ value, onPick, disabled }: { value: Preset; onPick: (p: Preset) => void; disabled?: boolean }) {
  return <div className="preset-row">{PRESETS.map(p => <button key={p.id} disabled={disabled} className={`preset ${value === p.id ? "active" : ""}`} onClick={() => onPick(p.id)}><strong>{p.label}</strong><span>{p.note}</span></button>)}</div>;
}

export function StepList({ steps }: { steps: Step[] }) {
  if (!steps.length) return null;
  return <div className="step-list">{steps.map((s, i) => <div key={i} className="step-row"><span className={`state-pill ${s.outcome}`}>{s.outcome.replace("_", " ")}</span><strong>{s.step}</strong><span>{s.detail}</span></div>)}</div>;
}

// ------------------------------------------------------------ key mapping

const controlLabel = (c: Control) => c.kind === "look" ? "Camera" : c.label || (c.kind === "tap" ? c.key : "Move");
const controlKeys = (c: Control) => c.kind === "tap" ? c.key : c.kind === "joystick" ? `${c.up}${c.left}${c.down}${c.right}` : "Mouse";

/// 16:9 preview of the Android screen; controls are dragged into place.
export function KeymapCanvas({ keymap, onChange, selected, onSelect }: { keymap: KeyMap; onChange: (k: KeyMap) => void; selected: number | null; onSelect: (i: number | null) => void }) {
  const area = useRef<HTMLDivElement>(null);
  const drag = useRef<number | null>(null);
  const move = (event: React.PointerEvent) => {
    if (drag.current == null || !area.current) return;
    const box = area.current.getBoundingClientRect();
    const x = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    const y = Math.min(1, Math.max(0, (event.clientY - box.top) / box.height));
    const controls = keymap.controls.map((c, i) => i === drag.current ? { ...c, x: Number(x.toFixed(3)), y: Number(y.toFixed(3)) } : c);
    onChange({ ...keymap, controls });
  };
  return <div className="keymap-canvas" ref={area} onPointerMove={move} onPointerUp={() => { drag.current = null; }} onPointerLeave={() => { drag.current = null; }} onPointerDown={e => { if (e.target === area.current) onSelect(null); }}>
    {keymap.controls.map((c, i) => {
      const size = c.kind === "joystick" ? `${c.radius * 2 * 100}%` : undefined;
      return <div key={i} className={`map-point ${c.kind} ${selected === i ? "selected" : ""}`} style={{ left: `${c.x * 100}%`, top: `${c.y * 100}%`, width: size, aspectRatio: size ? "1" : undefined }}
        onPointerDown={e => { e.stopPropagation(); (e.target as HTMLElement).setPointerCapture?.(e.pointerId); drag.current = i; onSelect(i); }}>
        <b>{controlKeys(c)}</b><small>{controlLabel(c)}</small>
      </div>;
    })}
  </div>;
}

export function ControlEditor({ control, keyNames, onChange, onDelete }: { control: Control; keyNames: string[]; onChange: (c: Control) => void; onDelete: () => void }) {
  const keySelect = (value: string, set: (v: string) => void) => <select value={value} onChange={e => set(e.target.value)}>{keyNames.map(k => <option key={k}>{k}</option>)}</select>;
  return <div className="control-editor">
    {control.kind !== "look" && <label>Label<input value={control.label} onChange={e => onChange({ ...control, label: e.target.value })} /></label>}
    {control.kind === "tap" && <label>Key{keySelect(control.key, key => onChange({ ...control, key }))}</label>}
    {control.kind === "joystick" && <div className="key-quad">
      <label>Up{keySelect(control.up, up => onChange({ ...control, up }))}</label>
      <label>Left{keySelect(control.left, left => onChange({ ...control, left }))}</label>
      <label>Down{keySelect(control.down, down => onChange({ ...control, down }))}</label>
      <label>Right{keySelect(control.right, right => onChange({ ...control, right }))}</label>
      <label>Radius<input type="number" step={0.01} min={0.02} max={0.5} value={control.radius} onChange={e => onChange({ ...control, radius: Number(e.target.value) })} /></label>
    </div>}
    {control.kind === "look" && <label>Re-centre span<input type="number" step={0.01} min={0.02} max={0.5} value={control.span} onChange={e => onChange({ ...control, span: Number(e.target.value) })} /></label>}
    <div className="coords">x {control.x.toFixed(3)} · y {control.y.toFixed(3)}</div>
    <button className="button danger small-button" onClick={onDelete}>Remove control</button>
  </div>;
}

export const newControl = (kind: Control["kind"], used: Set<string>, keyNames: string[]): Control => {
  const free = keyNames.find(k => !used.has(k) && /^[A-Z]$/.test(k)) ?? "F";
  if (kind === "tap") return { kind, key: free, x: 0.5, y: 0.5, label: "Button" };
  if (kind === "joystick") return { kind, up: "UP", down: "DOWN", left: "LEFT", right: "RIGHT", x: 0.2, y: 0.7, radius: 0.07, label: "Move" };
  return { kind, x: 0.65, y: 0.45, span: 0.2 };
};

export const usedKeys = (keymap: KeyMap) => {
  const used = new Set<string>([keymap.toggle_key]);
  for (const c of keymap.controls) {
    if (c.kind === "tap") used.add(c.key);
    if (c.kind === "joystick") [c.up, c.down, c.left, c.right].forEach(k => used.add(k));
  }
  return used;
};

export const withConfig = (config: GameConfig, patch: Partial<GameConfig>): GameConfig => ({ ...config, ...patch });
