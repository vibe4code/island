// Browser preview only (vite dev without Tauri): `?demo=<name>` puts the
// island into a fixed state, e.g. for the README screenshots.
//   ?demo=system|dev|clip|media|alltag|pc|settings → expanded on that page
//   ?demo=claude | quickshare | palette | alert     → that view
import { app } from "./store.svelte";
import { daily } from "./daily.svelte";
import { t } from "./i18n.svelte";

const PAGES = ["system", "dev", "clip", "media", "alltag", "pc", "settings"];

/** Applies `?demo=…`; returns the page to show when it names one. */
export function applyDemo(): string | null {
  const demo = new URLSearchParams(location.search).get("demo");
  if (!demo) return null;
  // Screenshots show only what everyone gets (no personal Zentrale tab).
  app.zentrale = null;
  // A full minute of history so the sparklines aren't empty.
  const now = Date.now();
  const wave = (n: number, p: number, lo: number, hi: number, ph = 0) =>
    Array.from({ length: n }, (_, i) => ({
      t: now - (n - i) * 1000,
      v: lo + (hi - lo) * (Math.sin((i / p) * Math.PI * 2 + ph) * 0.5 + 0.5),
    }));
  app.hist = {
    cpu: wave(60, 23, 18, 64, 1),
    gpu: wave(60, 31, 40, 96, 2),
    ram: wave(60, 90, 41, 46),
    net: wave(60, 13, 0.05e6, 25e6, 3),
  };
  if (PAGES.includes(demo)) {
    app.hover = true;
    return demo;
  }
  if (demo === "claude") {
    daily.claudeText = "";
    daily.chatModel = "claude-opus-5-5";
    daily.chat = [
      { role: "user", text: t("Warum ist mein PC gerade so laut?", "Why is my PC so loud right now?") },
      {
        role: "claude",
        parts: [
          { k: "think" },
          { k: "tool", id: "1", label: t("PowerShell · Prozesse nach CPU-Last sortieren", "PowerShell · Sort processes by CPU load"), state: "ok", sub: false },
          { k: "tool", id: "2", label: t("PowerShell · GPU-Auslastung und Temperatur lesen", "PowerShell · Read GPU load and temperature"), state: "ok", sub: false },
          {
            k: "text",
            text: t(
              "Die Grafikkarte läuft mit 94 % bei 83 °C, verursacht von game.exe – deshalb drehen die Lüfter hoch.\n\n" +
                "Wenn du nicht spielst: Spiel schließen oder im Spiel ein FPS-Limit setzen (z. B. 120), dann wird es deutlich leiser.",
              "Your graphics card is at 94% and 83 °C, driven by game.exe – that's why the fans are spinning up.\n\n" +
                "If you're not playing: close the game or set an FPS limit in it (e.g. 120), and it will get much quieter.",
            ),
          },
        ],
      },
      { role: "user", text: t("Setz mir ein Limit von 120 FPS", "Set a 120 FPS limit for me") },
      {
        role: "claude",
        parts: [{ k: "tool", id: "3", label: "Read · config/graphics.ini", state: "run", sub: false }],
      },
    ];
    daily.chatBusy = true;
  } else if (demo === "quickshare") {
    daily.quickshare = {
      req: {
        id: 1,
        device: "Pixel 9",
        pin: "4821",
        files: [
          { name: "PXL_20261124_183012.jpg", size: 3_900_000, kind: "image" },
          { name: "PXL_20261124_183020.jpg", size: 4_200_000, kind: "image" },
          { name: t("Urlaub.mp4", "Vacation.mp4"), size: 48_000_000, kind: "video" },
        ],
        text: null,
        total: 56_100_000,
      },
      phase: "ask",
      done: 0,
    };
  } else if (demo === "palette") {
    daily.palette = true;
  } else if (demo === "alert") {
    app.handle({
      type: "alert",
      id: "demo-shot",
      ts_ms: Date.now(),
      severity: "warning",
      title: "GPU 86 °C",
      detail: t("Grafikkarte wird heiß – game.exe nutzt 94 %", "Graphics card running hot – game.exe at 94%"),
    });
  }
  return null;
}
