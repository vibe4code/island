// State for the day-to-day helpers (Alltag, PC, Ablage extras, settings).
// Kept apart from store.svelte.ts so the monitoring store stays small.

import { call } from "./store.svelte";
import { t, i18n } from "./i18n.svelte";
import type {
  Analysis,
  AnalysisState,
  AwakeMode,
  BrowserState,
  BrowserTab,
  Captured,
  ChatMsg,
  ChatPart,
  QuickShareRequest,
  QuickShareState,
  Drivers,
  CalEvent,
  Cleanup,
  Device,
  Energy,
  NetState,
  Received,
  Reminder,
  ScreenTime,
  Settings,
  ShelfItem,
  Updates,
  Weather,
} from "./types";

class Daily {
  settings = $state<Settings>({});
  awake = $state<AwakeMode>({ mode: "off" });
  reminders = $state<Reminder[]>([]);
  events = $state<CalEvent[]>([]);
  weather = $state<Weather | null>(null);
  screen = $state<ScreenTime | null>(null);
  energy = $state<Energy | null>(null);
  updates = $state<Updates>({ apps: [], windows: null, checked_ms: 0 });
  installing = $state("");
  cleanup = $state<Cleanup | null>(null);
  net = $state<NetState | null>(null);
  devices = $state<Device[]>([]);
  shelf = $state<ShelfItem[]>([]);
  received = $state<Received[]>([]);
  /** Text grabbed via the Claude hotkey, waiting for an action. */
  claudeText = $state<string | null>(null);
  /** Claude chat (one long-running Claude Code session). */
  chat = $state<ChatMsg[]>([]);
  chatBusy = $state(false);
  chatModel = $state("");
  /** Index of the Claude message the current turn streams into. */
  chatCur: number | null = null;
  /** Window picked for "App beenden" (waiting for confirmation). */
  killPick = $state<{ pid: number; name: string; title: string } | null>(null);
  killWaiting = $state(false);
  /** Command bar open. */
  palette = $state(false);
  /** Visible rows in the command bar (the island sizes itself to it). */
  paletteRows = $state(7);
  /** Capture just saved: the island offers „An Claude“ / „Ordner“ for a moment. */
  captured = $state<Captured | null>(null);
  /** Quick Share: a phone wants to send / is sending. */
  quickshare = $state<QuickShareState | null>(null);
  drivers = $state<Drivers | null>(null);
  driversScanning = $state(false);
  driversInstalling = $state(false);
  /** Browser assistant panel. */
  browser = $state<BrowserState | null>(null);
  /** Claude looking at a capture. */
  analysis = $state<AnalysisState | null>(null);

  /** Start „An Claude“ for a saved capture. */
  async analyze(c: Captured) {
    this.captured = null;
    this.analysis = { path: c.path, kind: c.kind, busy: true, data: null, error: null, chat: [], done: [] };
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("capture_analyze", { path: c.path });
    } catch (err) {
      if (this.analysis) this.analysis = { ...this.analysis, busy: false, error: String(err) };
    }
  }

  /** Saves one setting. Resolves true when Rust accepted it; on false the
   *  previous value is restored. (`call` swallows errors, so invoke directly.) */
  async setSetting(key: string, value: string | number | boolean): Promise<boolean> {
    const prev = this.settings;
    this.settings = { ...prev, [key]: value };
    if (!("__TAURI_INTERNALS__" in window)) {
      // browser preview: switch the language right here
      if (key === "sprache") i18n.lang = value === "de" || value === "en" ? value : navigator.language.startsWith("de") ? "de" : "en";
      return true;
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("settings_set", { key, value });
      return true;
    } catch (err) {
      console.warn("settings_set", key, err);
      this.settings = { ...this.settings, [key]: prev[key] };
      return false;
    }
  }

  /** Refresh the slow-changing data (polled while the island is open). */
  async poll() {
    const [s, e] = await Promise.all([
      call<ScreenTime>("screen_time", {}),
      call<Energy>("energy_report", {}),
    ]);
    if (s) this.screen = s;
    if (e) this.energy = e;
  }
}

export const daily = new Daily();

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function connectDaily() {
  if (!inTauri) return mock();
  const { listen } = await import("@tauri-apps/api/event");
  await listen<Settings>("settings://changed", (e) => (daily.settings = e.payload));
  await listen<AwakeMode>("awake://mode", (e) => (daily.awake = e.payload));
  await listen<Reminder[]>("reminders://list", (e) => (daily.reminders = e.payload));
  await listen<CalEvent[]>("calendar://events", (e) => (daily.events = e.payload));
  await listen<Weather | null>("weather://now", (e) => (daily.weather = e.payload));
  await listen<Updates>("updates://state", (e) => (daily.updates = e.payload));
  await listen<string>("updates://installing", (e) => (daily.installing = e.payload));
  await listen<NetState>("net://state", (e) => (daily.net = e.payload));
  await listen<Device[]>("devices://battery", (e) => (daily.devices = e.payload));
  await listen<Received>("share://received", (e) => (daily.received = [e.payload, ...daily.received].slice(0, 20)));
  await listen<string>("claude://text", (e) => (daily.claudeText = e.payload));
  await listen<ChatEvent>("claudechat://event", (e) => chatEvent(e.payload));
  await listen<{ pid: number; name: string; title: string }>("kill://picked", (e) => {
    daily.killWaiting = false;
    daily.killPick = e.payload;
  });
  await listen("kill://cancel", () => {
    daily.killWaiting = false;
    daily.killPick = null;
  });
  await listen("hotkey://palette", () => (daily.palette = !daily.palette));
  await listen<Drivers>("drivers://state", (e) => {
    daily.drivers = e.payload;
    daily.driversScanning = false;
  });
  await listen<boolean>("drivers://scanning", (e) => (daily.driversScanning = e.payload));
  await listen<boolean>("drivers://installing", (e) => (daily.driversInstalling = e.payload));
  await listen<BrowserTab | null>("browser://open", (e) => {
    if (daily.browser?.busy) return;
    daily.browser = { tab: e.payload, busy: false, steps: [], answer: null };
  });
  await listen<{ text: string }>("browser://step", (e) => {
    if (daily.browser) daily.browser = { ...daily.browser, steps: [...daily.browser.steps, e.payload.text].slice(-6) };
  });
  await listen<{ ok: boolean; text: string }>("browser://done", (e) => {
    if (daily.browser) daily.browser = { ...daily.browser, busy: false, answer: e.payload };
  });
  await listen<QuickShareRequest>("quickshare://request", (e) => (daily.quickshare = { req: e.payload, phase: "ask", done: 0 }));
  await listen<number>("quickshare://accepted", (e) => {
    if (daily.quickshare?.req.id === e.payload) daily.quickshare = { ...daily.quickshare, phase: "receiving" };
  });
  await listen<{ id: number; done: number }>("quickshare://progress", (e) => {
    if (daily.quickshare?.req.id === e.payload.id) daily.quickshare = { ...daily.quickshare, done: e.payload.done };
  });
  await listen<{ id: number }>("quickshare://done", (e) => {
    if (daily.quickshare?.req.id === e.payload.id) daily.quickshare = null;
  });
  await listen<Captured>("capture://saved", (e) => {
    if (!daily.analysis) daily.captured = e.payload;
  });
  await listen<{ path: string; ok: boolean; data?: Analysis; error?: string }>("analyze://result", (e) => {
    const a = daily.analysis;
    if (!a || a.path !== e.payload.path) return;
    daily.analysis = { ...a, busy: false, data: e.payload.data ?? null, error: e.payload.ok ? null : (e.payload.error ?? t("Fehler", "Error")) };
  });
  await listen<{ ok: boolean; text: string }>("analyze://answer", (e) => {
    const a = daily.analysis;
    if (!a) return;
    const chat = [...a.chat];
    const last = chat[chat.length - 1];
    if (last && last.a == null) chat[chat.length - 1] = { ...last, a: e.payload.text, ok: e.payload.ok };
    daily.analysis = { ...a, busy: false, chat };
  });

  const [st, aw, rem, ev, we, up, nt, dv, sh] = await Promise.all([
    call<Settings>("settings_get", {}),
    call<AwakeMode>("awake_get", {}),
    call<Reminder[]>("reminders_list", {}),
    call<CalEvent[]>("calendar_events", {}),
    call<Weather | null>("weather_get", {}),
    call<Updates>("updates_get", {}),
    call<NetState>("net_get", {}),
    call<Device[]>("devices_get", {}),
    call<ShelfItem[]>("shelf_list", {}),
  ]);
  call<Drivers | null>("drivers_get", {}).then((d) => d && (daily.drivers = d));
  if (st) daily.settings = st;
  if (aw) daily.awake = aw;
  if (rem) daily.reminders = rem;
  if (ev) daily.events = ev;
  if (we) daily.weather = we;
  if (up) daily.updates = up;
  if (nt) daily.net = nt;
  if (dv) daily.devices = dv;
  if (sh) daily.shelf = sh;
  daily.poll();
}

/** Browser preview data. */
function mock() {
  const now = Date.now();
  daily.drivers = {
    gpu: [
      { name: "AMD Radeon RX 7900 GRE", version: "32.0.21030.2001", date: "2025-09-25", vendor: "Advanced Micro Devices, Inc." },
      { name: "AMD Radeon(TM) Graphics", version: "32.0.21030.2001", date: "2025-09-25", vendor: "Advanced Micro Devices, Inc." },
    ],
    updates: [
      { id: "a", title: "Intel Corporation Bluetooth Driver Update (24.80.0.2)", klass: "OtherHardware", date: "2026-09-01", size: 986793, installed: "2024-10-18", installed_version: "23.90.0.8" },
      { id: "b", title: "Intel net Driver Update (24.40.0.4)", klass: "Networking", date: "2026-04-13", size: 24467933, installed: "", installed_version: "" },
      { id: "c", title: "Advanced Micro Devices, Inc. - Display - 32.0.11024.2", klass: "Video", date: "2024-06-25", size: 693648114, installed: "2025-09-25", installed_version: "32.0.21030.2001" },
    ],
    old: [{ name: "Realtek PCIe GbE Family Controller", provider: "Realtek", version: "10.1", date: "2022-01-19", klass: "Net" }],
    checked_ms: now,
  };
  daily.settings = {
    strompreis_cent: 35,
    grundlast_watt: 60,
    kalender_ics: "",
    wetter_ort: "Berlin",
    aufnahmen_speichern: true,
    hotkey_browser: "Ctrl+Alt+B",
    profil_name: "",
    profil_email: "",
    profil_land: "Deutschland",
    profil_firma_zentrale: true,
    pausen_augen: true,
    pausen_aufstehen: true,
    pausen_trinken: false,
    spiel_fokus: true,
    spiel_energieplan: false,
    hotkey_palette: "Alt+Space",
    hotkey_claude: "Ctrl+Alt+C",
    hotkey_replay: "Ctrl+Alt+R",
    replay_aktiv: false,
    replay_sekunden: 30,
  };
  daily.awake = { mode: "until", until_ms: now + 47 * 60_000 };
  daily.reminders = [
    { id: 1, due_ms: now + 18 * 60_000, text: t("Pizza raus", "Take out the pizza") },
    { id: 2, due_ms: now + 26 * 3600_000, text: t("Steuererklärung", "Tax return") },
  ];
  daily.events = [
    { start_ms: now + 35 * 60_000, end_ms: now + 65 * 60_000, title: "Standup", location: "Teams", join_url: "https://teams.microsoft.com/l/x", all_day: false },
    { start_ms: now + 5 * 3600_000, end_ms: now + 6 * 3600_000, title: t("Kundentermin, Abnahme", "Client meeting, sign-off"), location: t("Büro", "Office"), join_url: null, all_day: false },
  ];
  daily.weather = { place: "Berlin", temp_c: 6.4, code: 61, text: t("Regen", "Rain"), icon: "rain", wind_kmh: 18, rain_in_min: 15, today_min: 3, today_max: 8 };
  daily.screen = {
    today: [["Code", 11800], ["chrome", 6400], ["Godot_v4.6.3-stable_win64", 5100], ["WindowsTerminal", 3600], ["Discord", 1500]],
    today_total: 29500,
    week: [["2026-11-20", 21000], ["2026-11-21", 18000], ["2026-11-22", 9000], ["2026-11-23", 26000], ["2026-11-24", 31000], ["2026-11-25", 28000], ["2026-11-26", 29500]],
  };
  daily.energy = { watts: 186, price_cent: 35, today_kwh: 2.1, today_eur: 0.74, game_eur: 0.31, month_eur: 18.4, week: [["2026-11-20", 0.6], ["2026-11-21", 0.9], ["2026-11-22", 1.4], ["2026-11-23", 0.5], ["2026-11-24", 0.8], ["2026-11-25", 1.1], ["2026-11-26", 0.74]] };
  daily.updates = {
    apps: [
      { name: "Godot Engine", id: "GodotEngine.GodotEngine", version: "4.6.3", available: "4.7.2" },
      { name: "Python Launcher", id: "Python.Launcher", version: "3.12.10", available: "3.15.2" },
      { name: "App Installer", id: "Microsoft.AppInstaller", version: "1.29.379.0", available: "1.29.380" },
    ],
    windows: [t("2026-11 Kumulatives Update für Windows 11", "2026-11 Cumulative Update for Windows 11")],
    checked_ms: now - 600_000,
  };
  daily.cleanup = {
    bin_bytes: 2.4e9,
    bin_items: 312,
    temp_bytes: 1.1e9,
    temp_files: 5400,
    old_dl_bytes: 6.8e9,
    old_dl_files: 41,
    big: [
      { path: "C:/x/a.mp4", name: t("Aufnahme-Final.mp4", "Recording-Final.mp4"), bytes: 4.2e9 },
      { path: "C:/x/b.zip", name: "godot-export.zip", bytes: 1.6e9 },
    ],
  };
  daily.net = { online: true, latency_ms: 14, vpn: ["Tailscale"], public_ip: null, speed_mbit: null, offline_since_ms: null };
  daily.devices = [{ name: "Jabra Evolve 75", percent: 90 }, { name: "MX Master 3", percent: 12 }];
  daily.shelf = [
    { path: "C:/x/logo.png", name: "logo.png", bytes: 182000, is_dir: false },
    { path: "C:/x/vertrag.pdf", name: t("Vertrag.pdf", "Contract.pdf"), bytes: 1_200_000, is_dir: false },
  ];
  daily.received = [{ kind: "file", name: "IMG_2041.HEIC", path: "C:/x", bytes: 3_400_000, ts_ms: now - 120_000 }];
}

type ChatEvent = {
  t: "init" | "busy" | "text" | "think" | "tool" | "tool_done" | "done" | "exit";
  d?: string;
  id?: string;
  label?: string;
  sub?: boolean;
  error?: boolean;
  ok?: boolean;
  text?: string | null;
  model?: string;
};

/** The parts of the Claude message of the running turn (created on demand). */
function curParts(): ChatPart[] {
  if (daily.chatCur == null || daily.chat[daily.chatCur]?.role !== "claude") {
    daily.chat.push({ role: "claude", parts: [] });
    daily.chatCur = daily.chat.length - 1;
  }
  return daily.chat[daily.chatCur].parts!;
}

function chatEvent(ev: ChatEvent) {
  switch (ev.t) {
    case "init":
      daily.chatModel = ev.model ?? "";
      break;
    case "busy":
      daily.chatBusy = true;
      curParts();
      break;
    case "text": {
      daily.chatBusy = true;
      const p = curParts();
      const last = p[p.length - 1];
      if (last?.k === "text") last.text += ev.d ?? "";
      else p.push({ k: "text", text: ev.d ?? "" });
      break;
    }
    case "think": {
      const p = curParts();
      if (p[p.length - 1]?.k !== "think") p.push({ k: "think" });
      break;
    }
    case "tool":
      curParts().push({ k: "tool", id: ev.id ?? "", label: ev.label ?? t("Werkzeug", "Tool"), state: "run", sub: !!ev.sub });
      break;
    case "tool_done":
      for (const m of daily.chat)
        for (const part of m.parts ?? []) if (part.k === "tool" && part.id === ev.id) part.state = ev.error ? "err" : "ok";
      break;
    case "done":
      daily.chatBusy = false;
      daily.chatCur = null;
      if (!ev.ok) daily.chat.push({ role: "error", text: ev.text === "error_during_execution" ? t("Gestoppt", "Stopped") : t(`Abgebrochen (${ev.text ?? "Fehler"})`, `Aborted (${ev.text ?? "error"})`) });
      break;
    case "exit":
      daily.chatBusy = false;
      daily.chatCur = null;
      daily.chat.push({ role: "error", text: ev.text ? t(`Claude beendet: ${ev.text}`, `Claude exited: ${ev.text}`) : t("Sitzung beendet – die nächste Nachricht startet neu.", "Session ended – the next message starts a new one.") });
      break;
  }
}
