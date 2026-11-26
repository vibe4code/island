// Text tools for clipboard entries. Pure functions; each returns the new
// text or throws an Error with a (translated) message.
import { i18n, locale, t as tr } from "./i18n.svelte";

const utf8ToB64 = (s: string) => btoa(String.fromCharCode(...new TextEncoder().encode(s)));
const b64ToUtf8 = (s: string) =>
  new TextDecoder().decode(Uint8Array.from(atob(s.replace(/\s+/g, "")), (c) => c.charCodeAt(0)));

// `label` is a getter so it follows the UI language.
export const TOOLS: { id: string; readonly label: string; run: (t: string) => string }[] = [
  {
    id: "json",
    get label() {
      return tr("JSON formatieren", "Format JSON");
    },
    run: (t) => {
      try {
        return JSON.stringify(JSON.parse(t), null, 2);
      } catch {
        throw new Error(tr("Kein gültiges JSON", "Not valid JSON"));
      }
    },
  },
  {
    id: "json-min",
    get label() {
      return tr("JSON kompakt", "Minify JSON");
    },
    run: (t) => {
      try {
        return JSON.stringify(JSON.parse(t));
      } catch {
        throw new Error(tr("Kein gültiges JSON", "Not valid JSON"));
      }
    },
  },
  { id: "b64e", get label() { return tr("Base64 kodieren", "Base64 encode"); }, run: utf8ToB64 },
  {
    id: "b64d",
    get label() {
      return tr("Base64 dekodieren", "Base64 decode");
    },
    run: (t) => {
      try {
        return b64ToUtf8(t.trim());
      } catch {
        throw new Error(tr("Kein gültiges Base64", "Not valid Base64"));
      }
    },
  },
  { id: "urle", get label() { return tr("URL kodieren", "URL encode"); }, run: (t) => encodeURIComponent(t) },
  {
    id: "urld",
    get label() {
      return tr("URL dekodieren", "URL decode");
    },
    run: (t) => {
      try {
        return decodeURIComponent(t.replace(/\+/g, " "));
      } catch {
        throw new Error(tr("Ungültige URL-Kodierung", "Invalid URL encoding"));
      }
    },
  },
  { id: "upper", get label() { return tr("GROSS", "UPPER"); }, run: (t) => t.toLocaleUpperCase(locale()) },
  { id: "lower", get label() { return tr("klein", "lower"); }, run: (t) => t.toLocaleLowerCase(locale()) },
  {
    id: "title",
    get label() {
      return tr("Wörter Groß", "Title Case");
    },
    run: (t) => t.toLocaleLowerCase(locale()).replace(/(^|[\s\-_(])(\p{L})/gu, (_, a, b) => a + b.toLocaleUpperCase(locale())),
  },
  { id: "trim", get label() { return tr("Leerzeilen weg", "Drop blank lines"); }, run: (t) => t.split(/\r?\n/).filter((l) => l.trim()).join("\n") },
  { id: "sort", get label() { return tr("Zeilen sortieren", "Sort lines"); }, run: (t) => t.split(/\r?\n/).sort((a, b) => a.localeCompare(b, i18n.lang)).join("\n") },
  { id: "dedupe", get label() { return tr("Doppelte Zeilen weg", "Remove duplicates"); }, run: (t) => [...new Set(t.split(/\r?\n/))].join("\n") },
  { id: "oneline", get label() { return tr("Eine Zeile", "Join lines"); }, run: (t) => t.replace(/\s*\r?\n\s*/g, " ").trim() },
];

/** Fresh random UUID v4. */
export const uuid = () => crypto.randomUUID();
