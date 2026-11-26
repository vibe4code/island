// Calculator + unit/currency conversion for the command bar.
// German number style: "3,5 * 2" and "1.200,50" both work; English
// "1,200.50" too (and "1,200" when the UI is English).
import { i18n, locale } from "./i18n.svelte";

const num = (s: string): number => {
  let t = s.trim();
  // "1.200,50" → 1200.50 ; "1,5" → 1.5 ; "1.5" → 1.5
  // (in English "1.200" stays 1.2)
  if (i18n.lang === "en" ? /^\d{1,3}(\.\d{3})+,\d+$/.test(t) : /^\d{1,3}(\.\d{3})+(,\d+)?$/.test(t)) t = t.replace(/\./g, "").replace(",", ".");
  // "1,200.50" → 1200.50 ; "1,200" → 1200 only in English (German: 1.2)
  else if (/^\d{1,3}(,\d{3})+\.\d+$/.test(t) || (i18n.lang === "en" && /^\d{1,3}(,\d{3})+$/.test(t))) t = t.replace(/,/g, "");
  else t =t.replace(",", ".");
  return Number(t);
};

type Tok = { t: "n"; v: number; pct?: boolean } | { t: "op"; v: string } | { t: "fn"; v: string };

function tokenize(src: string): Tok[] | null {
  const out: Tok[] = [];
  const s = src.replace(/×/g, "*").replace(/÷/g, "/").replace(/−/g, "-");
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    if (/\s/.test(c)) {
      i++;
      continue;
    }
    const m = s.slice(i).match(/^\d+(?:[.,]\d+)*/);
    if (m) {
      out.push({ t: "n", v: num(m[0]) });
      i += m[0].length;
      continue;
    }
    const f = s.slice(i).match(/^(sqrt|wurzel|abs|round|pi)/i);
    if (f) {
      const name = f[0].toLowerCase();
      if (name === "pi") out.push({ t: "n", v: Math.PI });
      else out.push({ t: "fn", v: name === "wurzel" ? "sqrt" : name });
      i += f[0].length;
      continue;
    }
    if ("+-*/^()%".includes(c)) {
      out.push({ t: "op", v: c });
      i++;
      continue;
    }
    return null;
  }
  return out;
}

/** Evaluate an arithmetic expression; null if it isn't one. */
export function calc(src: string): number | null {
  if (!/\d/.test(src) || !/[+\-*/^%()]|sqrt|wurzel|abs|round/i.test(src)) return null;
  const toks = tokenize(src);
  if (!toks || toks.length === 0) return null;
  try {
    const v = evalWithPercent(toks);
    return Number.isFinite(v) ? v : null;
  } catch {
    return null;
  }
}

/**
 * Percent-aware evaluation via a small shunting-yard:
 *  - "a + b %" / "a - b %" → a ± a·b/100   (like a pocket calculator)
 *  - "b %" elsewhere       → b/100
 */
function evalWithPercent(toks: Tok[]): number {
  const prec: Record<string, number> = { "+": 1, "-": 1, "*": 2, "/": 2, "^": 3, neg: 4 };
  const right: Record<string, boolean> = { "^": true, neg: true };
  type V = { v: number; pct: boolean };
  const vals: V[] = [];
  const ops: string[] = [];
  const apply = () => {
    const op = ops.pop()!;
    if (op === "neg") {
      const a = vals.pop()!;
      vals.push({ v: -a.v, pct: a.pct });
      return;
    }
    if (op.startsWith("fn:")) {
      const a = vals.pop()!;
      const f = op.slice(3);
      const x = a.pct ? a.v / 100 : a.v;
      vals.push({ v: f === "sqrt" ? Math.sqrt(x) : f === "abs" ? Math.abs(x) : Math.round(x), pct: false });
      return;
    }
    const b = vals.pop()!;
    const a = vals.pop()!;
    const av = a.pct ? a.v / 100 : a.v;
    let r: number;
    if ((op === "+" || op === "-") && b.pct) r = op === "+" ? av + (av * b.v) / 100 : av - (av * b.v) / 100;
    else {
      const bv = b.pct ? b.v / 100 : b.v;
      r = op === "+" ? av + bv : op === "-" ? av - bv : op === "*" ? av * bv : op === "/" ? av / bv : Math.pow(av, bv);
    }
    vals.push({ v: r, pct: false });
  };
  let expectValue = true;
  for (const t of toks) {
    if (t.t === "n") {
      vals.push({ v: t.v, pct: false });
      expectValue = false;
    } else if (t.t === "fn") {
      ops.push("fn:" + t.v);
    } else if (t.v === "%") {
      const last = vals[vals.length - 1];
      if (!last) throw new Error("%");
      last.pct = true;
    } else if (t.v === "(") {
      ops.push("(");
      expectValue = true;
    } else if (t.v === ")") {
      while (ops.length && ops[ops.length - 1] !== "(") apply();
      if (!ops.length) throw new Error(")");
      ops.pop();
      if (ops.length && ops[ops.length - 1].startsWith("fn:")) apply();
      expectValue = false;
    } else {
      let op = t.v;
      if (expectValue && op === "-") op = "neg";
      else if (expectValue && op === "+") continue;
      while (
        ops.length &&
        ops[ops.length - 1] !== "(" &&
        (prec[ops[ops.length - 1]] ?? 5) > (prec[op] ?? 0) - (right[op] ? 0 : 0.5) &&
        !(right[op] && (prec[ops[ops.length - 1]] ?? 5) === prec[op])
      )
        apply();
      ops.push(op);
      expectValue = true;
    }
  }
  while (ops.length) {
    if (ops[ops.length - 1] === "(") throw new Error("(");
    apply();
  }
  if (vals.length !== 1) throw new Error("rest");
  const r = vals[0];
  return r.pct ? r.v / 100 : r.v;
}

// ---- units ----------------------------------------------------------------

type Unit = { dim: string; f: number; off?: number };
const U: Record<string, Unit> = {};
const def = (dim: string, f: number, ...names: string[]) => names.forEach((n) => (U[n] = { dim, f }));
def("len", 0.001, "mm");
def("len", 0.01, "cm");
def("len", 1, "m", "meter", "meters", "metre", "metres");
def("len", 1000, "km");
def("len", 0.0254, "in", "zoll", "inch", "inches");
def("len", 0.3048, "ft", "fuß", "fuss", "feet", "foot");
def("len", 0.9144, "yd", "yard", "yards");
def("len", 1609.344, "mi", "meile", "meilen", "mile", "miles");
def("mass", 0.001, "g");
def("mass", 1, "kg");
def("mass", 1000, "t", "tonne", "tonnen", "ton", "tons", "tonnes");
def("mass", 0.45359237, "lb", "lbs", "pfund", "pound", "pounds");
def("mass", 0.028349523, "oz", "unze", "ounce", "ounces");
def("data", 1, "b", "byte", "bytes");
def("data", 1000, "kb");
def("data", 1e6, "mb");
def("data", 1e9, "gb");
def("data", 1e12, "tb");
def("data", 1024, "kib");
def("data", 1024 ** 2, "mib");
def("data", 1024 ** 3, "gib");
def("data", 1024 ** 4, "tib");
def("speed", 1 / 3.6, "km/h", "kmh");
def("speed", 1, "m/s");
def("speed", 0.44704, "mph");
def("speed", 0.514444, "kn", "knoten", "knots");
def("time", 1, "s", "sek", "sekunden", "sec", "second", "seconds");
def("time", 60, "min", "minuten", "minute", "minutes");
def("time", 3600, "h", "std", "stunden", "hour", "hours");
def("time", 86400, "d", "tag", "tage", "day", "days");
def("time", 604800, "woche", "wochen", "week", "weeks");
def("vol", 0.001, "ml");
def("vol", 1, "l", "liter", "liters", "litre", "litres");
def("vol", 3.785411784, "gal", "gallon", "gallons");
def("area", 1, "m2", "m²", "qm", "sqm");
def("area", 10000, "ha", "hektar", "hectare", "hectares");
def("area", 4046.8564224, "acre", "acres");
const TEMPS = ["c", "°c", "celsius", "f", "°f", "fahrenheit", "k", "kelvin"];

function temp(v: number, from: string, to: string): number {
  const f = from.replace("°", "")[0];
  const t = to.replace("°", "")[0];
  const c = f === "c" ? v : f === "f" ? ((v - 32) * 5) / 9 : v - 273.15;
  return t === "c" ? c : t === "f" ? (c * 9) / 5 + 32 : c + 273.15;
}

const CUR_ALIAS: Record<string, string> = { "€": "EUR", euro: "EUR", "$": "USD", dollar: "USD", "£": "GBP", pfund: "GBP", pound: "GBP", pounds: "GBP", franken: "CHF", franc: "CHF", francs: "CHF", dollars: "USD", euros: "EUR", yen: "JPY", "¥": "JPY" };

export type Conversion = { text: string; value: number; unit: string; currency: boolean };

/** "10 km in mi", "100 usd in eur", "20 °C in F" … */
export function convert(src: string, rates: [string, number][] | null): Conversion | null {
  const m = src.trim().match(/^([\d.,]+)\s*([^\s\d]+)\s+(?:in|to|nach|zu|=)\s+(\S+)$/i);
  if (!m) return null;
  const v = num(m[1]);
  if (!Number.isFinite(v)) return null;
  const from = m[2].toLowerCase();
  const to = m[3].toLowerCase();
  const fmt = (x: number) => x.toLocaleString(locale(), { maximumFractionDigits: Math.abs(x) < 10 ? 4 : 2 });
  if (TEMPS.includes(from) && TEMPS.includes(to)) {
    const r = temp(v, from, to);
    const unit = to.replace("°", "")[0].toUpperCase();
    return { text: `${fmt(r)} °${unit === "K" ? "" : ""}${unit}`.replace("°K", "K"), value: r, unit, currency: false };
  }
  const a = U[from];
  const b = U[to];
  if (a && b && a.dim === b.dim) {
    const r = (v * a.f) / b.f;
    return { text: `${fmt(r)} ${m[3]}`, value: r, unit: m[3], currency: false };
  }
  if (rates) {
    const code = (s: string) => CUR_ALIAS[s] ?? s.toUpperCase();
    const fa = rates.find(([c]) => c === code(from));
    const fb = rates.find(([c]) => c === code(to));
    if (fa && fb) {
      const r = (v / fa[1]) * fb[1];
      const text = r.toLocaleString(locale(), { style: "currency", currency: fb[0] });
      return { text, value: r, unit: fb[0], currency: true };
    }
  }
  return null;
}

/** Does this look like a currency conversion (so rates are worth loading)? */
export const looksLikeCurrency = (s: string) =>
  /^\s*[\d.,]+\s*([a-z]{3}|€|\$|£|¥|euro|dollar|euros|dollars?|franken|francs?|pfund|pounds?|yen)\s+(in|to|nach|zu|=)\s+\S+\s*$/i.test(s);

export function formatNumber(x: number): string {
  return x.toLocaleString(locale(), { maximumFractionDigits: 10 });
}
