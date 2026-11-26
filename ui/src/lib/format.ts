import { locale, t } from "./i18n.svelte";

const GIB = 1024 ** 3;
const MIB = 1024 ** 2;

// Formatters follow the UI language; cached per locale.
const fmts = new Map<string, Intl.NumberFormat>();
const nf = (key: string, opts: Intl.NumberFormatOptions): Intl.NumberFormat => {
  const k = locale() + key;
  let f = fmts.get(k);
  if (!f) fmts.set(k, (f = new Intl.NumberFormat(locale(), opts)));
  return f;
};
const de1 = { format: (x: number) => nf("1", { minimumFractionDigits: 1, maximumFractionDigits: 1 }).format(x) };
const de0 = { format: (x: number) => nf("0", { maximumFractionDigits: 0 }).format(x) };

/** Number + unit, split so the unit can be styled smaller. */
export interface Value {
  num: string;
  unit: string;
}

export const pct = (v: number): Value => ({ num: de0.format(Math.round(v)), unit: "%" });

export const gb = (bytes: number): string => {
  const g = bytes / GIB;
  return g >= 100 ? de0.format(g) : de1.format(g);
};

export const rate = (bytesPerSec: number): Value => {
  if (bytesPerSec >= MIB) {
    const m = bytesPerSec / MIB;
    return { num: m >= 100 ? de0.format(m) : de1.format(m), unit: "MB/s" };
  }
  return { num: de0.format(bytesPerSec / 1024), unit: "KB/s" };
};

export const ghz = (mhz: number): string => `${de1.format(mhz / 1000)} GHz`;

export const temp = (c: number): string => `${Math.round(c)}°`;

/** "chrome.exe" → "chrome" for compact display. */
export const procName = (name: string): string => name.replace(/\.exe$/i, "");

/** "jetzt", "5 min", "2 h", "3 T" (en: "now" … "3 d") */
export const ago = (ts: number, now = Date.now()): string => {
  const s = Math.max(0, Math.floor((now - ts) / 1000));
  if (s < 60) return t("jetzt", "now");
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} ${t("T", "d")}`;
};

/** 11800 s → "3 h 17 min", 300 → "5 min" */
export const dur = (secs: number): string => {
  const m = Math.round(secs / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}`;
};

const eurFmt = { format: (x: number) => nf("eur", { style: "currency", currency: "EUR" }).format(x) };
export const eur = (x: number): string => eurFmt.format(x);

/** Bytes → "1,4 GB" / "320 MB" / "12 KB" */
export const bytes = (b: number): string => {
  if (b >= 1024 ** 3) return `${de1.format(b / 1024 ** 3)} GB`;
  if (b >= 1024 ** 2) return `${de0.format(b / 1024 ** 2)} MB`;
  return `${de0.format(Math.max(1, b / 1024))} KB`;
};

/** Time of day "14:30" or "morgen 09:00" / "Do 09:00". */
export const clock = (ms: number): string => {
  const d = new Date(ms);
  const hm = d.toLocaleTimeString(locale(), { hour: "2-digit", minute: "2-digit" });
  const today = new Date();
  const tomorrow = new Date(today.getTime() + 86_400_000);
  if (d.toDateString() === today.toDateString()) return hm;
  if (d.toDateString() === tomorrow.toDateString()) return `${t("morgen", "tomorrow")} ${hm}`;
  return `${d.toLocaleDateString(locale(), { weekday: "short" })} ${hm}`;
};

/** "in 18 min" / "in 2 h" / "jetzt" */
export const until = (ms: number, now = Date.now()): string => {
  const m = Math.round((ms - now) / 60_000);
  if (m <= 0) return t("jetzt", "now");
  if (m < 60) return `in ${m} min`;
  return `in ${Math.round(m / 60)} h`;
};

/** Joins the non-empty parts with " · " – no stray separators or spaces. */
export const join = (...parts: (string | number | null | undefined | false)[]): string =>
  parts.filter((p) => p !== "" && p != null && p !== false).join(" · ");
