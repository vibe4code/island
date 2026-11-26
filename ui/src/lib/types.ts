// Mirrors crates/proto (Rust). Keep in sync with PROTOCOL_VERSION.

export interface ProcessUsage {
  pid: number;
  name: string;
  value: number;
}

export interface CpuStats {
  name: string;
  usage_pct: number;
  per_core_pct: number[];
  freq_mhz: number;
  temp_c: number | null;
  power_w: number | null;
  perf_limit_pct: number | null;
  top_process: ProcessUsage | null;
}

export interface GpuStats {
  name: string;
  vendor: "nvidia" | "amd" | "intel" | "other";
  usage_pct: number;
  vram_used_bytes: number | null;
  vram_total_bytes: number | null;
  temp_c: number | null;
  hotspot_c: number | null;
  power_w: number | null;
  fan_rpm: number | null;
  top_process: ProcessUsage | null;
}

export type SensorStatus = "full" | "limited" | "unavailable";

export interface Snapshot {
  ts_ms: number;
  cpu: CpuStats;
  gpus: GpuStats[];
  memory: { used_bytes: number; total_bytes: number; top_process: ProcessUsage | null };
  network: { rx_bytes_per_sec: number; tx_bytes_per_sec: number; top_process: ProcessUsage | null };
  drives: { name: string; temp_c: number | null; life_pct: number | null }[];
  volumes: { mount: string; label: string; free_bytes: number; total_bytes: number }[];
  fans: { name: string; rpm: number }[];
  battery: { charge_pct: number | null; health_pct: number | null } | null;
  sensor_status: SensorStatus;
  fps: ProcessFps[];
}

export type Severity = "info" | "warning" | "critical";

export interface Alert {
  id: string;
  severity: Severity;
  title: string;
  detail: string;
  ts_ms: number;
  /** Set for `island notify` messages ("claude", "build", …). */
  source?: string | null;
  /** Optional link for the primary button (e.g. meeting join URL). */
  action_url?: string | null;
}

export type Edge = "top" | "bottom" | "left" | "right";

export interface SshSession {
  pid: number;
  target: string;
  age_s: number;
}

export interface SshState {
  active: SshSession[];
  hosts: string[];
}

export type ServerMessage =
  | { type: "hello"; protocol: number; version: string; backend: string }
  | ({ type: "snapshot" } & Snapshot)
  | ({ type: "alert" } & Alert)
  | { type: "alert_cleared"; id: string }
  | { type: "sensors"; status: SensorStatus; sensors: unknown[] };

export interface ProcessFps {
  pid: number;
  name: string;
  fps: number;
}

export interface Listener {
  port: number;
  pid: number;
  process: string;
  address: string;
  local_only: boolean;
  /** URL when the port answers HTTP. */
  web: string | null;
}

export interface Repo {
  name: string;
  path: string;
  branch: string;
  changes: number;
  ahead: number;
  behind: number;
  ci: string | null;
  ci_url: string | null;
}

export interface ClipItem {
  id: number;
  ts_ms: number;
  kind: "text" | "image";
  preview: string;
  thumb: string | null;
}

export interface NowPlaying {
  title: string;
  artist: string;
  app: string;
  playing: boolean;
  can_next: boolean;
  can_prev: boolean;
  cover: string | null;
}

export interface AudioState {
  outputs: { id: string; name: string; default: boolean }[];
  mic: { name: string; muted: boolean } | null;
}

export interface ZentraleServer {
  name: string;
  erreichbar: boolean;
  platte_prozent: number | null;
  backup_alter_stunden: number | null;
  neustart_noetig: boolean;
  updates: number;
  updates_sicherheit: number;
}

export interface ZentraleStatus {
  available: boolean;
  leitstand_online: boolean;
  ampel: string;
  zeitpunkt: string;
  kritisch: number;
  warnung: number;
  server: ZentraleServer[];
  befunde: { schwere: string; ziel: string; text: string; was_tun: string }[];
}

// ---- Alltag & PC -------------------------------------------------------------

export type AwakeMode =
  | { mode: "off" }
  | { mode: "on" }
  | { mode: "until"; until_ms: number }
  | { mode: "process"; pid: number; name: string };

export interface Reminder {
  id: number;
  due_ms: number;
  text: string;
}

export interface CalEvent {
  start_ms: number;
  end_ms: number;
  title: string;
  location: string;
  join_url: string | null;
  all_day: boolean;
}

export interface Weather {
  place: string;
  temp_c: number;
  code: number;
  text: string;
  icon: string;
  wind_kmh: number;
  rain_in_min: number | null;
  today_min: number;
  today_max: number;
}

export interface ScreenTime {
  today: [string, number][];
  today_total: number;
  week: [string, number][];
}

export interface Energy {
  watts: number;
  price_cent: number;
  today_kwh: number;
  today_eur: number;
  game_eur: number;
  month_eur: number;
  week: [string, number][];
}

export interface Updates {
  apps: { name: string; id: string; version: string; available: string }[];
  windows: string[] | null;
  checked_ms: number;
}

export interface Cleanup {
  bin_bytes: number;
  bin_items: number;
  temp_bytes: number;
  temp_files: number;
  old_dl_bytes: number;
  old_dl_files: number;
  big: { path: string; name: string; bytes: number }[];
}

export interface NetState {
  online: boolean;
  latency_ms: number | null;
  vpn: string[];
  public_ip: string | null;
  speed_mbit: number | null;
  offline_since_ms: number | null;
}

export interface Device {
  name: string;
  percent: number;
}

export interface ShelfItem {
  path: string;
  name: string;
  bytes: number;
  is_dir: boolean;
}

export interface ShareOffer {
  url: string;
  qr_svg: string;
  expires_s: number;
}

export interface Received {
  kind: "file" | "text";
  name: string;
  path: string | null;
  bytes: number;
  ts_ms: number;
}

export interface PaletteHit {
  kind: "app" | "file" | "recent";
  title: string;
  sub: string;
  path: string;
  score: number;
}

export type Settings = Record<string, string | number | boolean>;

/** A screenshot or video Island just saved. */
export interface Captured {
  path: string;
  kind: "image" | "video";
  /** Sender device when received via Quick Share. */
  from?: string;
}

export interface QuickShareRequest {
  id: number;
  device: string;
  pin: string;
  files: { name: string; size: number; kind: string }[];
  text: string | null;
  total: number;
}

export interface QuickShareState {
  req: QuickShareRequest;
  phase: "ask" | "receiving";
  done: number;
}

export interface Analysis {
  art: string;
  mandant: "ug" | "privat" | "unklar" | string;
  sensibel: boolean;
  titel: string;
  zusammenfassung: string;
  felder: { name: string; wert: string }[];
  beleg?: { datum: string; lieferant: string; betrag: string; waehrung: string; nummer: string; kategorie: string } | null;
  erinnerung?: string | null;
  dateiname: string;
}

/** "An Claude" for a capture: running, done or failed. */
export interface AnalysisState {
  path: string;
  kind: "image" | "video";
  busy: boolean;
  data: Analysis | null;
  error: string | null;
  /** Follow-up questions and answers, newest last. */
  chat: { q: string; a: string | null; ok: boolean }[];
  /** Actions already carried out (button shows ✓). */
  done: string[];
}

/** Browser tab in front when the assistant was opened. */
export interface BrowserTab {
  url: string | null;
  title: string;
  browser: string;
}

export interface BrowserState {
  tab: BrowserTab | null;
  busy: boolean;
  steps: string[];
  answer: { ok: boolean; text: string } | null;
}

export interface DriverUpdate {
  id: string;
  title: string;
  klass: string;
  date: string;
  size: number;
  installed: string;
  installed_version: string;
}

export interface Drivers {
  gpu: { name: string; version: string; date: string; vendor: string }[];
  updates: DriverUpdate[] | null;
  old: { name: string; provider: string; version: string; date: string; klass: string }[];
  checked_ms: number;
}

/** One piece of a Claude answer in the chat. */
export type ChatPart =
  | { k: "text"; text: string }
  | { k: "think" }
  | { k: "tool"; id: string; label: string; state: "run" | "ok" | "err"; sub: boolean };

export interface ChatMsg {
  role: "user" | "claude" | "error";
  /** user/error text */
  text?: string;
  parts?: ChatPart[];
}
