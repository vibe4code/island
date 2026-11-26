import type {
  Alert,
  AudioState,
  ClipItem,
  Edge,
  NowPlaying,
  Repo,
  ServerMessage,
  Snapshot,
  SshState,
  ZentraleStatus,
} from "./types";
import { t as tr } from "./i18n.svelte";

export const HISTORY_MS = 60_000;

export interface Point {
  t: number;
  v: number;
}

interface History {
  cpu: Point[];
  gpu: Point[];
  ram: Point[];
  net: Point[];
}

class AppState {
  connected = $state(false);
  backend = $state("");
  snap = $state<Snapshot | null>(null);
  hist = $state<History>({ cpu: [], gpu: [], ram: [], net: [] });
  alerts = $state<Alert[]>([]);
  hover = $state(false);
  edge = $state<Edge>("top");
  dragging = $state(false);
  ssh = $state<SshState>({ active: [], hosts: [] });
  repos = $state<Repo[]>([]);
  clips = $state<ClipItem[]>([]);
  media = $state<NowPlaying | null>(null);
  audio = $state<AudioState>({ outputs: [], mic: null });
  zentrale = $state<ZentraleStatus | null>(null);
  /** Start time of a running "Neu prüfen" (ms) or null. */
  checkSince = $state<number | null>(null);
  /** Process owning the foreground window (for game FPS). */
  fgPid = $state(0);
  /** Last messages from `island notify` (Claude, builds) for the Dev page. */
  notes = $state<Alert[]>([]);
  /** Focus timer: end time (ms) or null. While running, non-critical alerts wait. */
  focusEnd = $state<number | null>(null);
  focusHeld = $state(0);
  #held: Alert[] = [];

  /** End focus mode: release the alerts that waited. Returns how many. */
  endFocus() {
    const n = this.focusHeld;
    this.focusEnd = null;
    this.focusHeld = 0;
    const held = this.#held;
    this.#held = [];
    for (const a of held) this.handle({ type: "alert", ...a });
    return n;
  }

  /**
   * FPS of the game in the foreground. Every app presents frames (browser,
   * terminal …), so only count it as a game when it is Godot or it is the
   * GPU's busiest process with real load.
   */
  get game() {
    const f = this.snap?.fps?.find((f) => f.pid === this.fgPid);
    if (!f) return null;
    const gpu = this.gpu;
    const gpuHeavy = gpu?.top_process?.pid === f.pid && (gpu?.usage_pct ?? 0) > 20;
    return /godot/i.test(f.name) || gpuHeavy ? f : null;
  }

  get vertical() {
    return this.edge === "left" || this.edge === "right";
  }

  /** GPU with the most VRAM = the "real" one (skips small iGPUs). */
  get gpu() {
    const gpus = this.snap?.gpus ?? [];
    return gpus.reduce<(typeof gpus)[number] | null>(
      (best, g) => (!best || (g.vram_total_bytes ?? 0) > (best.vram_total_bytes ?? 0) ? g : best),
      null,
    );
  }

  handle(msg: ServerMessage) {
    switch (msg.type) {
      case "hello":
        this.backend = msg.backend;
        break;
      case "snapshot": {
        const { type: _, ...snap } = msg;
        this.snap = snap;
        this.#push(snap);
        break;
      }
      case "alert": {
        const { type: _, ...alert } = msg;
        if (alert.source) this.notes = [alert, ...this.notes].slice(0, 20);
        // Focus mode: only critical alerts get through, the rest is counted.
        if (this.focusEnd != null && alert.severity !== "critical") {
          this.focusHeld++;
          this.#held.push(alert);
          break;
        }
        if (!this.alerts.some((a) => a.id === alert.id)) {
          // Critical first, then oldest first.
          this.alerts = [...this.alerts, alert].sort(
            (a, b) => sev(b.severity) - sev(a.severity) || a.ts_ms - b.ts_ms,
          );
        }
        break;
      }
      case "alert_cleared":
        // Condition is over → the alert leaves on its own, even critical ones.
        this.dismiss(msg.id);
        break;
    }
  }

  dismiss(id: string) {
    this.alerts = this.alerts.filter((a) => a.id !== id);
  }

  #push(s: Snapshot) {
    const t = s.ts_ms;
    const cut = t - HISTORY_MS;
    const add = (arr: Point[], v: number) => [...arr.filter((p) => p.t >= cut), { t, v }];
    const gpu = this.gpu;
    this.hist = {
      cpu: add(this.hist.cpu, s.cpu.usage_pct),
      gpu: add(this.hist.gpu, gpu?.usage_pct ?? 0),
      ram: add(this.hist.ram, (s.memory.used_bytes / Math.max(s.memory.total_bytes, 1)) * 100),
      net: add(this.hist.net, s.network.rx_bytes_per_sec),
    };
  }
}

const sev = (s: Alert["severity"]) => (s === "critical" ? 2 : s === "warning" ? 1 : 0);

export const app = new AppState();

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function connect() {
  if (!inTauri) {
    startBrowserMock();
    return;
  }
  const { listen } = await import("@tauri-apps/api/event");
  type Dock = { edge: Edge; dragging: boolean };
  const applyDock = (d: Dock) => {
    app.edge = d.edge;
    app.dragging = d.dragging;
  };
  await listen<boolean>("core://status", (e) => (app.connected = e.payload));
  await listen<ServerMessage>("core://message", (e) => {
    app.connected = true;
    app.handle(e.payload);
  });
  await listen<boolean>("island://hover", (e) => (app.hover = e.payload));
  await listen<Dock>("island://dock", (e) => applyDock(e.payload));
  await listen<SshState>("ssh://state", (e) => (app.ssh = e.payload));
  await listen<Repo[]>("git://repos", (e) => (app.repos = e.payload));
  await listen<ClipItem[]>("clip://items", (e) => (app.clips = e.payload));
  await listen<NowPlaying | null>("media://now", (e) => (app.media = e.payload));
  await listen<AudioState>("audio://state", (e) => (app.audio = e.payload));
  await listen<number>("fg://pid", (e) => (app.fgPid = e.payload));
  await listen<ZentraleStatus>("zentrale://status", (e) => (app.zentrale = e.payload));
  await listen<boolean>("zentrale://checking", (e) => (app.checkSince = e.payload ? Date.now() : null));
  await listen<Alert>("island://alert", (e) => app.handle({ type: "alert", ...e.payload }));
  call<ZentraleStatus>("zentrale_status", {}).then((z) => z && (app.zentrale = z));
  app.clips = (await call<ClipItem[]>("clip_items", {})) ?? [];
  const d = await call<Dock>("get_dock", {});
  if (d) applyDock(d);
}

export async function call<T = unknown>(
  cmd: string,
  args: Record<string, unknown>,
): Promise<T | undefined> {
  if (!inTauri) return undefined;
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    console.warn(cmd, e);
    return undefined;
  }
}

/** Plain-browser preview (vite dev without Tauri): fake data + demo alerts. */
function startBrowserMock() {
  const GIB = 1024 ** 3;
  const t0 = performance.now();
  const wave = (t: number, p: number, lo: number, hi: number) =>
    lo + (hi - lo) * (Math.sin((t / p) * Math.PI * 2) * 0.5 + 0.5);
  app.connected = true;
  app.backend = "browser-mock";
  // Preview other docks with ?edge=right etc.
  const edge = new URLSearchParams(location.search).get("edge");
  if (edge === "bottom" || edge === "left" || edge === "right") app.edge = edge;
  app.ssh = {
    active: [
      { pid: 1, target: "pi@raspi", age_s: 340 },
      { pid: 2, target: "root@vps", age_s: 7400 },
    ],
    hosts: ["nas", "raspi", "vps", "gitlab"],
  };
  app.repos = [
    { name: "Island", path: "D:/Projects/Island", branch: "feat/phase-2", changes: 3, ahead: 1, behind: 0, ci: "success", ci_url: null },
    { name: "Game", path: "D:/Projects/Game", branch: "main", changes: 0, ahead: 0, behind: 2, ci: "failure", ci_url: null },
  ];
  app.clips = [
    { id: 1, ts_ms: Date.now() - 60_000, kind: "text", preview: "cargo build --release -p island-core", thumb: null },
    { id: 2, ts_ms: Date.now() - 300_000, kind: "image", preview: "1920 × 1200", thumb: null },
    { id: 3, ts_ms: Date.now() - 900_000, kind: "text", preview: "https://learn.microsoft.com/windows/apps", thumb: null },
  ];
  app.media = { title: "Midnight City", artist: "M83", app: "Spotify.exe", playing: true, can_next: true, can_prev: true, cover: null };
  app.audio = {
    outputs: [
      { id: "a", name: tr("Lautsprecher (Realtek)", "Speakers (Realtek)"), default: true },
      { id: "b", name: tr("Kopfhörer (Arctis 7)", "Headphones (Arctis 7)"), default: false },
    ],
    mic: { name: tr("Mikrofon (Arctis 7)", "Microphone (Arctis 7)"), muted: false },
  };
  app.notes = [
    { id: "n1", severity: "info", title: tr("Claude ist fertig", "Claude is done"), detail: tr("Island · 12 Dateien geändert", "Island · 12 files changed"), ts_ms: Date.now() - 120_000, source: "claude" },
    { id: "n2", severity: "warning", title: "✗ cargo test", detail: tr("Exit-Code 101 nach 41,2 s", "Exit code 101 after 41.2 s"), ts_ms: Date.now() - 600_000, source: "build" },
  ];
  app.fgPid = 777;
  app.zentrale = {
    available: true,
    leitstand_online: false,
    ampel: "gelb",
    zeitpunkt: "2026-11-24 06:41",
    kritisch: 0,
    warnung: 6,
    server: [
      { name: "web", erreichbar: true, platte_prozent: 1, backup_alter_stunden: null, neustart_noetig: true, updates: 26, updates_sicherheit: 0 },
      { name: "server-1", erreichbar: true, platte_prozent: 14, backup_alter_stunden: 3.2, neustart_noetig: false, updates: 44, updates_sicherheit: 0 },
      { name: "server-2", erreichbar: true, platte_prozent: 12, backup_alter_stunden: null, neustart_noetig: true, updates: 67, updates_sicherheit: 3 },
    ],
    befunde: [
      { schwere: "warnung", ziel: "server-2", text: tr("3 Sicherheitsupdates offen", "3 security updates pending"), was_tun: "apt upgrade" },
      { schwere: "warnung", ziel: "server-2", text: tr("Neustart nötig", "Reboot required"), was_tun: "reboot" },
      { schwere: "warnung", ziel: "web", text: tr("Neustart nötig", "Reboot required"), was_tun: "reboot" },
    ],
  };
  let n = 0;
  const tick = () => {
    const t = (performance.now() - t0) / 1000;
    const cpu = wave(t, 23, 8, 64);
    const gpu = wave(t, 41, 12, 96);
    app.handle({
      type: "snapshot",
      ts_ms: Date.now(),
      fps: [],
      cpu: {
        name: "Mock CPU",
        usage_pct: cpu,
        per_core_pct: [],
        freq_mhz: wave(t, 11, 3600, 5200),
        temp_c: wave(t, 23, 44, 78),
        power_w: wave(t, 23, 25, 110),
        perf_limit_pct: 100,
        top_process: { pid: 1, name: "chrome.exe", value: cpu * 0.4 },
      },
      gpus: [
        {
          name: "Mock GPU",
          vendor: "other",
          usage_pct: gpu,
          vram_used_bytes: wave(t, 41, 2, 11) * GIB,
          vram_total_bytes: 16 * GIB,
          temp_c: wave(t, 41, 38, 83),
          hotspot_c: wave(t, 41, 45, 95),
          power_w: wave(t, 41, 20, 260),
          fan_rpm: wave(t, 41, 0, 1900),
          top_process: { pid: 2, name: "game.exe", value: gpu },
        },
      ],
      drives: [{ name: "Mock NVMe", temp_c: 41, life_pct: 97 }],
      volumes: [{ mount: "C:", label: "System", free_bytes: 120 * GIB, total_bytes: 1000 * GIB }],
      fans: [],
      battery: null,
      sensor_status: "full",
      memory: {
        used_bytes: wave(t, 60, 9, 15) * GIB,
        total_bytes: 32 * GIB,
        top_process: { pid: 1, name: "chrome.exe", value: 2.3 * GIB },
      },
      network: {
        rx_bytes_per_sec: wave(t, 13, 0.05, 24) * 1024 * 1024,
        tx_bytes_per_sec: wave(t, 17, 0.01, 1.5) * 1024 * 1024,
        top_process: null,
      },
    });
  };
  tick();
  // ?demo=… (screenshots): one still frame, no demo alerts.
  if (new URLSearchParams(location.search).has("demo")) return;
  setInterval(tick, 1000);
  setInterval(() => {
    n++;
    const demo = [
      { severity: "warning", title: "GPU 86 °C", detail: tr("Grafikkarte wird heiß – game.exe nutzt 94 %", "Graphics card running hot – game.exe at 94%") },
      { severity: "critical", title: tr("GPU 89 °C – Grafikkarte überhitzt", "GPU 89 °C – graphics card overheating"), detail: tr("Seit 30 s über dem Grenzwert", "Above the limit for 30 s") },
      { severity: "info", title: tr("Laufwerk C: fast voll", "Drive C: almost full"), detail: tr("Bei aktuellem Verbrauch in ca. 9 Tagen voll", "Full in about 9 days at the current rate") },
    ] as const;
    const d = demo[n % 3];
    app.handle({ type: "alert", id: `demo-${n}`, ts_ms: Date.now(), ...d });
  }, 20_000);
}

/**
 * Svelte action for text inputs: the island normally never takes keyboard
 * focus (it would steal it from your game/editor). Pressing into a field
 * makes the window focusable just for typing; leaving the field undoes it.
 */
export function typing(el: HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement) {
  const down = async () => {
    await call("set_input_focus", { on: true });
    el.focus();
  };
  const blur = () => call("set_input_focus", { on: false });
  el.addEventListener("pointerdown", down);
  el.addEventListener("blur", blur);
  return {
    destroy() {
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("blur", blur);
      call("set_input_focus", { on: false });
    },
  };
}
