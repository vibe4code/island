// UI language (German/English). Texts are written inline as pairs:
//   t("Beenden", "Quit")
//   t(`${n} Dateien`, `${n} files`)
// `t` reads reactive state, so markup and $derived update when the language
// changes. Module-level constants are evaluated once – wrap them in a function
// or $derived if they contain text.
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";

export type Lang = "de" | "en";

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function guess(): Lang {
  // Browser preview: ?lang=en|de, else the browser language.
  const q = new URLSearchParams(location.search).get("lang");
  if (q === "en" || q === "de") return q;
  return navigator.language.toLowerCase().startsWith("de") ? "de" : "en";
}

export const i18n = $state<{ lang: Lang }>({ lang: guess() });

/** German or English text for the current language. */
export function t(de: string, en: string): string {
  return i18n.lang === "en" ? en : de;
}

/** Locale for numbers and dates (`toLocaleString`, `Intl`). */
export function locale(): string {
  return i18n.lang === "en" ? "en-US" : "de-DE";
}

/** Load the language the Rust side resolved ("auto" → Windows language). */
export async function connectLang() {
  if (!inTauri) return;
  const set = (l: string) => {
    if (l === "de" || l === "en") {
      i18n.lang = l;
      document.documentElement.lang = l;
    }
  };
  set(await invoke<string>("ui_lang").catch(() => i18n.lang));
  await listen<string>("island://lang", (e) => set(e.payload));
}
