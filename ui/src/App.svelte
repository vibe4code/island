<script lang="ts">
  import { onMount } from "svelte";
  import { app, call, connect } from "./lib/store.svelte";
  import { Spring } from "./lib/spring.svelte";
  import { bytes, ghz, gb, pct, procName, rate, temp } from "./lib/format";
  import Odometer from "./lib/Odometer.svelte";
  import Sparkline from "./lib/Sparkline.svelte";
  import NetWave from "./lib/NetWave.svelte";
  import DevPage from "./lib/pages/DevPage.svelte";
  import ClipPage from "./lib/pages/ClipPage.svelte";
  import MediaPage from "./lib/pages/MediaPage.svelte";
  import ZentralePage from "./lib/pages/ZentralePage.svelte";
  import AlltagPage from "./lib/pages/AlltagPage.svelte";
  import PcPage from "./lib/pages/PcPage.svelte";
  import SettingsPage from "./lib/pages/SettingsPage.svelte";
  import Palette from "./lib/Palette.svelte";
  import ClaudePanel from "./lib/ClaudePanel.svelte";
  import CapturePanel from "./lib/CapturePanel.svelte";
  import BrowserPanel from "./lib/BrowserPanel.svelte";
  import ClaudeMark from "./lib/ClaudeMark.svelte";
  import { daily, connectDaily } from "./lib/daily.svelte";
  import { uuid } from "./lib/textTools";
  import { applyDemo } from "./lib/demo";
  import { t } from "./lib/i18n.svelte";

  type Page = "system" | "zentrale" | "dev" | "clip" | "media" | "alltag" | "pc" | "settings";
  /** Tab icons (16×16 strokes). */
  const ICON: Record<Page, string> = {
    system: "M2 12l3-4 3 2 3-5 3 3",
    zentrale: "M2.5 2.5h11v4.5h-11zM2.5 9h11v4.5h-11zM5 4.75h.01M5 11.25h.01M8 4.75h3M8 11.25h3",
    dev: "M5.5 4L2 8l3.5 4M10.5 4L14 8l-3.5 4",
    clip: "M5 2.5h6v2H5zM4 3.5H3v10h10v-10h-1",
    media: "M6 12V3l7-1.5V10M6 12a2 2 0 11-4 0 2 2 0 014 0zM13 10a2 2 0 11-4 0 2 2 0 014 0z",
    alltag: "M2.5 3.5h11v10h-11zM2.5 6.5h11M5.5 2v3M10.5 2v3",
    pc: "M2 3h12v8H2zM6 14h4M8 11v3",
    settings:
      "M8 5.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4",
  };
  const LABEL: Record<Page, string> = $derived({
    system: "System",
    zentrale: t("Zentrale", "Hub"),
    dev: "Dev",
    clip: t("Ablage", "Clipboard"),
    media: t("Medien", "Media"),
    alltag: t("Alltag", "Daily"),
    pc: "PC",
    settings: t("Einstellungen", "Settings"),
  });
  /** Visible tabs in order (Einstellungen sits apart as a gear button). */
  const PAGES: [Page, string, string][] = $derived(
    (["system", "zentrale", "dev", "clip", "media", "alltag", "pc"] as Page[])
      .filter((p) => p !== "zentrale" || app.zentrale?.available === true)
      .map((p) => [p, LABEL[p], ICON[p]]),
  );
  let page = $state<Page>("system");
  const pageVisible = (p: string) => p === "settings" || PAGES.some(([q]) => q === p);
  // Remembered page points at a hidden tab → back to System.
  $effect(() => {
    if (!pageVisible(page)) page = "system";
  });
  /** Jump to a page and keep the island open for a moment. */
  let holdTimer: ReturnType<typeof setTimeout> | undefined;
  function holdOpen(ms: number) {
    typingOpen = true;
    clearTimeout(holdTimer);
    holdTimer = setTimeout(() => (typingOpen = false), ms);
  }
  function goPage(p: Page, ms = 1500) {
    page = p;
    holdOpen(ms);
  }
  /** Free question to Claude (empty text = no grabbed text). */
  function askClaude() {
    daily.claudeText = "";
  }

  type Mode = "offline" | "compact" | "expanded" | "alert" | "toast" | "recording" | "palette" | "claude" | "kill" | "captured" | "analyze" | "browser" | "quickshare";
  type Box = { w: number; h: number; r: number };

  const MARGIN = 10; // distance from the screen edge – keep in sync with dock.rs
  const AUTO_DISMISS_MS = 8000;
  const DRAG_THRESHOLD = 5;

  /** A text field inside the island has keyboard focus → stay open while typing. */
  let typingOpen = $state(false);
  let hoverExpanded = $state(false);
  let winW = $state(window.innerWidth);
  let winH = $state(window.innerHeight);

  /** Short confirmation ("In Zwischenablage") after a capture. */
  let toast = $state<{ text: string; ok: boolean } | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  function showToast(text: string, ok = true) {
    toast = { text, ok };
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = null), ok ? 1800 : 3500);
  }

  /** Browser preview has no Rust hover thread – use plain pointer hover there. */
  const inTauri = "__TAURI_INTERNALS__" in window;
  const vertical = $derived(app.vertical);
  const alert = $derived(app.alerts[0]);
  /** Region recording in progress (start time for the timer). */
  let recStart = $state<number | null>(null);
  let now = $state(Date.now());
  $effect(() => {
    const fast = recStart != null || app.focusEnd != null;
    const t = setInterval(() => (now = Date.now()), fast ? 250 : 30_000);
    return () => clearInterval(t);
  });
  const recTime = $derived.by(() => {
    if (recStart == null) return "0:00";
    const s = Math.max(0, Math.floor((now - recStart) / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  });

  // Focus timer ran out → release held alerts.
  $effect(() => {
    if (app.focusEnd != null && now >= app.focusEnd) {
      const n = app.endFocus();
      showToast(
        n
          ? t(`Fokus vorbei · ${n} Meldung${n === 1 ? "" : "en"}`, `Focus over · ${n} alert${n === 1 ? "" : "s"}`)
          : t("Fokus vorbei", "Focus over"),
      );
    }
  });
  const focusLeft = $derived.by(() => {
    if (app.focusEnd == null) return "";
    if (app.focusEnd === Number.MAX_SAFE_INTEGER) return t("Spiel", "Game");
    const s = Math.max(0, Math.ceil((app.focusEnd - now) / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  });

  const mode: Mode = $derived(
    app.dragging
      ? "compact"
      : daily.quickshare
        ? "quickshare"
        : daily.palette
        ? "palette"
        : daily.claudeText != null
          ? "claude"
          : daily.analysis != null
            ? "analyze"
            : daily.browser != null
              ? "browser"
              : daily.killWaiting || daily.killPick
            ? "kill"
            : toast
        ? "toast"
        : recStart != null
          ? "recording"
          : !app.connected
            ? "offline"
            : alert
              ? "alert"
              : daily.captured
                ? "captured"
                : typingOpen || hoverExpanded
                ? "expanded"
                : "compact",
  );

  // ---- capture -------------------------------------------------------------
  let capturing = $state(false);
  async function capture(e: MouseEvent | null, kind: "screen" | "snip" | "video" | "text" | "color" | "qr") {
    e?.stopPropagation();
    if (capturing) return;
    capturing = true;
    typingOpen = false;
    hoverExpanded = false;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (kind === "screen") {
        const size = await invoke<string | null>("capture_screen");
        // null = several monitors: the picker opens, the result comes as a toast.
        if (size) showToast(t(`Bildschirm kopiert · ${size}`, `Screen copied · ${size}`));
      } else {
        // Opens Island's own selection overlay; the result arrives as an event.
        const purpose = { snip: "image", video: "video", text: "text", color: "color", qr: "qr" }[kind];
        await invoke("snip_start", { purpose });
      }
    } catch (err) {
      showToast(String(err), false);
    } finally {
      capturing = false;
    }
  }

  async function stopRecording(e: MouseEvent) {
    e.stopPropagation();
    const { invoke } = await import("@tauri-apps/api/core");
    try {
      await invoke("record_stop");
    } catch (err) {
      showToast(String(err), false);
    }
  }

  // ---- saved capture: offer „An Claude“ for a few seconds --------------------
  $effect(() => {
    if (!daily.captured || app.hover) return;
    const t = setTimeout(() => (daily.captured = null), 7000);
    return () => clearTimeout(t);
  });

  // ---- capture tools (footer + command bar) --------------------------------
  type Tool = "screen" | "snip" | "text" | "color" | "qr" | "video";
  const TOOLS: [Tool, string, string][] = $derived([
    ["screen", t("Bildschirm", "Screen"), "M1.5 2.5h13v9h-13zM5.5 14h5M8 11.5V14"],
    ["snip", t("Ausschnitt", "Snip"), "M4 1.5v10.5h10.5M1.5 4H12v10.5"],
    ["text", t("Text erkennen", "Recognize text"), "M3 3.5h10M8 3.5v9M5.5 12.5h5"],
    // Pipette: cap top right, collar, slanted tube, drip tip.
    ["color", t("Farbe", "Color"), "M10.2 3.4l1.3-1.3a1.6 1.6 0 012.4 2.4l-1.3 1.3M8.6 4.1l3.3 3.3M9.6 4.9L4 10.5V12h1.5l5.6-5.6M4 12l-1.6 1.6"],
    ["qr", t("QR-Code", "QR code"), "M2 2h4v4H2zM10 2h4v4h-4zM2 10h4v4H2zM10 10h1.5M13 10v1.5M10 13h4M12 12v2"],
    ["video", "Video", "M1.5 3.5h9v9h-9zM10.5 7l4-2.5v7l-4-2.5z"],
  ]);
  const TOOL_ICON = $derived(Object.fromEntries(TOOLS.map(([k, , d]) => [k, d])) as Record<Tool, string>);

  // ---- command bar ---------------------------------------------------------
  type CmdGroup = "Aufnahme" | "Claude" | "Modus" | "System" | "Seite";
  type Command = { id: string; label: string; keys: string; group: CmdGroup; icon: string };
  const I = {
    replay: "M3 8a5 5 0 1 0 1.5-3.6M3 2.5V5h2.5",
    cup: "M3 6h8v4a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3zM11 7h1.2a1.8 1.8 0 0 1 0 3.6H11M5.5 2.5v1.5M8 2v2",
    cross: "M8 3a5 5 0 1 0 0 10A5 5 0 0 0 8 3zM8 1v3.5M8 11.5V15M1 8h3.5M11.5 8H15",
    timer: "M8 4a5 5 0 1 0 0 10A5 5 0 0 0 8 4zM8 6.5V9l1.5 1M6.5 1.5h3",
    mic: "M6 4a2 2 0 0 1 4 0v4a2 2 0 0 1-4 0zM3.5 8a4.5 4.5 0 0 0 9 0M8 12.5V14",
    phone: "M5 1.5h6v13H5zM7.5 12.5h1",
    globe: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM2 8h12M8 2c-2.2 2.2-2.2 9.8 0 12M8 2c2.2 2.2 2.2 9.8 0 12",
    spark: "M8 1.5v13M1.5 8h13M3.4 3.4l9.2 9.2M12.6 3.4l-9.2 9.2",
    chip: "M4.5 4.5h7v7h-7zM6.5 2v2.5M9.5 2v2.5M6.5 11.5V14M9.5 11.5V14M2 6.5h2.5M2 9.5h2.5M11.5 6.5H14M11.5 9.5H14",
    gauge: "M2.5 11.5a5.5 5.5 0 1 1 11 0M8 11.5l3-3.5",
    braces: "M5.5 2.5C4 2.5 4 3.5 4 5s-.5 2.5-1.5 3c1 .5 1.5 1.5 1.5 3s0 2.5 1.5 2.5M10.5 2.5c1.5 0 1.5 1 1.5 2.5s.5 2.5 1.5 3c-1 .5-1.5 1.5-1.5 3s0 2.5-1.5 2.5",
    search: "M7 2.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9zM10.3 10.3l3.2 3.2",
  };
  const COMMANDS: Command[] = $derived([
    { id: "snip", label: t("Ausschnitt aufnehmen", "Capture snip"), keys: "screenshot snip bild region", group: "Aufnahme", icon: TOOL_ICON.snip },
    { id: "screen", label: t("Ganzen Bildschirm kopieren", "Copy full screen"), keys: "screenshot bildschirm screen", group: "Aufnahme", icon: TOOL_ICON.screen },
    { id: "text", label: t("Text erkennen (OCR)", "Recognize text (OCR)"), keys: "ocr text lesen read", group: "Aufnahme", icon: TOOL_ICON.text },
    { id: "qr", label: t("QR-Code lesen", "Read QR code"), keys: "qr code scannen scan", group: "Aufnahme", icon: TOOL_ICON.qr },
    { id: "color", label: t("Farbe aufnehmen", "Pick color"), keys: "farbe pipette hex color picker", group: "Aufnahme", icon: TOOL_ICON.color },
    { id: "video", label: t("Video aufnehmen", "Record video"), keys: "video aufnahme record", group: "Aufnahme", icon: TOOL_ICON.video },
    { id: "replay", label: t("Sofort-Wiederholung speichern", "Save instant replay"), keys: "replay clip wiederholung letzte sekunden instant save", group: "Aufnahme", icon: I.replay },
    { id: "claude", label: t("Claude fragen …", "Ask Claude …"), keys: "claude ki frage ai assistent ask", group: "Claude", icon: I.spark },
    { id: "browser", label: t("Claude im Browser", "Claude in the browser"), keys: "browser chrome ausfüllen formular webseite assistent fill form website", group: "Claude", icon: I.globe },
    { id: "awake1", label: t("Wach bleiben 1 Stunde", "Stay awake 1 hour"), keys: "wach standby kaffee awake coffee", group: "Modus", icon: I.cup },
    { id: "awakeoff", label: t("Wach bleiben aus", "Stay awake off"), keys: "wach standby awake", group: "Modus", icon: I.cup },
    { id: "focus25", label: t("Fokus 25 Minuten", "Focus 25 minutes"), keys: "fokus pomodoro timer focus", group: "Modus", icon: I.timer },
    { id: "mic", label: t("Mikrofon stumm / an", "Mute / unmute mic"), keys: "mikro mute microphone", group: "Modus", icon: I.mic },
    { id: "kill", label: t("Hängende App beenden", "Kill frozen app"), keys: "beenden kill hängt frozen hung", group: "System", icon: I.cross },
    { id: "receive", label: t("Vom Handy empfangen", "Receive from phone"), keys: "handy airdrop senden empfangen phone receive send", group: "System", icon: I.phone },
    { id: "drivers", label: t("Treiber prüfen", "Check drivers"), keys: "treiber driver grafik update graphics", group: "System", icon: I.chip },
    { id: "recheck", label: t("Server neu prüfen", "Recheck server"), keys: "zentrale sicherheit check security hub", group: "System", icon: ICON.zentrale },
    { id: "speed", label: "Speedtest", keys: "internet speed", group: "System", icon: I.gauge },
    { id: "uuid", label: t("Neue UUID kopieren", "Copy new UUID"), keys: "uuid guid id zufall random", group: "System", icon: I.braces },
    ...[...PAGES, ["settings", LABEL.settings, ICON.settings] as [Page, string, string]].map(([p, label, d]) => ({
      id: "page:" + p,
      label: t(`Seite ${label}`, `${label} page`),
      keys: label.toLowerCase(),
      group: "Seite" as const,
      icon: d,
    })),
  ]);

  function runCommand(id: string) {
    daily.palette = false;
    if (id.startsWith("page:")) {
      const p = id.slice(5);
      if (pageVisible(p)) goPage(p as Page); // keep it open until the mouse leaves
      return;
    }
    switch (id) {
      case "snip":
      case "screen":
      case "text":
      case "qr":
      case "color":
      case "video":
        return capture(null, id);
      case "awake1":
        return call("awake_set", { mode: { mode: "until", until_ms: Date.now() + 3600_000 } });
      case "awakeoff":
        return call("awake_set", { mode: { mode: "off" } });
      case "kill":
        daily.killWaiting = true;
        return call("kill_pick", {});
      case "focus25":
        app.focusHeld = 0;
        app.focusEnd = Date.now() + 25 * 60_000;
        return;
      case "claude":
        return askClaude();
      case "uuid":
        return call("clip_set_text", { text: uuid() }).then(() => showToast(t("UUID kopiert", "UUID copied")));
      case "browser":
        call<import("./lib/types").BrowserTab | null>("browser_tab", {}).then((tab) => {
          daily.browser = { tab: tab ?? null, busy: false, steps: [], answer: null };
        });
        return;
      case "drivers":
        return goPage("pc");
      case "replay":
        return call("replay_save", {});
      case "mic":
        return call("mic_toggle", {});
      case "receive":
        page = "clip";
        return;
      case "recheck":
        return call("zentrale_check", {});
      case "speed":
        return call("net_speed", {}).then((v) => v != null && showToast(`${Math.round(v as number)} Mbit/s`));
    }
  }

  async function confirmKill(e: MouseEvent, yes: boolean) {
    e.stopPropagation();
    const p = daily.killPick;
    daily.killPick = null;
    if (yes && p) await call("kill_process", { pid: p.pid });
  }

  // ---- Spielmodus: game in front → focus mode (+ power plan if enabled) ---
  let gameFocus = false;
  $effect(() => {
    const g = app.game != null;
    if (g && !gameFocus) {
      gameFocus = true;
      if (daily.settings.spiel_fokus && app.focusEnd == null) {
        app.focusHeld = 0;
        app.focusEnd = Number.MAX_SAFE_INTEGER; // until the game ends
      }
      call("game_power", { on: true });
    } else if (!g && gameFocus) {
      gameFocus = false;
      if (app.focusEnd === Number.MAX_SAFE_INTEGER) {
        const n = app.endFocus();
        if (n) showToast(t(`Spiel beendet · ${n} Meldung${n === 1 ? "" : "en"}`, `Game ended · ${n} alert${n === 1 ? "" : "s"}`));
      }
      call("game_power", { on: false });
    }
  });

  // ---- badges --------------------------------------------------------------
  const sshActive = $derived(app.ssh.active.length);
  const game = $derived(app.game);
  const micMuted = $derived(app.audio.mic?.muted ?? false);
  const awake = $derived(daily.awake.mode !== "off");
  /** Extra width (H) / height (V) of the compact pill for optional badges. */
  const extras = $derived(
    (sshActive ? 52 : 0) + (game ? 72 : 0) + (micMuted ? 26 : 0) + (app.focusEnd ? 62 : 0) + (awake ? 26 : 0),
  );

  // ---- geometry ------------------------------------------------------------
  /** Island size per state and orientation (CSS px). */
  const size = (m: Mode): Box => {
    if (!vertical) {
      return {
        offline: { w: 196, h: 36, r: 18 },
        compact: { w: 232 + extras, h: 36, r: 18 },
        expanded: { w: 680, h: 320, r: 28 },
        palette: { w: 620, h: Math.min(360, 94 + daily.paletteRows * 30), r: 26 },
        claude: { w: 620, h: daily.chat.length || daily.chatBusy ? 420 : 230, r: 26 },
        analyze: { w: 600, h: daily.analysis?.data ? 300 : daily.analysis?.error ? 124 : 96, r: 26 },
        captured: { w: 330, h: 40, r: 20 },
        quickshare: { w: 460, h: daily.quickshare?.phase === "receiving" ? 74 : 108, r: 24 },
        browser: { w: 560, h: daily.browser?.busy || daily.browser?.answer ? 240 : 128, r: 26 },
        kill: { w: daily.killPick ? 490 : 380, h: daily.killPick ? 76 : 36, r: daily.killPick ? 24 : 18 },
        alert: { w: 480, h: 88, r: 24 },
        toast: { w: toast?.ok === false ? 420 : 260, h: 36, r: 18 },
        recording: { w: 176, h: 36, r: 18 },
      }[m];
    }
    return {
      offline: { w: 36, h: 140, r: 18 },
      compact: { w: 44, h: 178 + Math.round(extras * 0.8), r: 22 },
      expanded: { w: 268, h: 660, r: 28 },
      palette: { w: 300, h: Math.min(560, 102 + daily.paletteRows * 30), r: 26 },
      claude: { w: 300, h: daily.chat.length || daily.chatBusy ? 600 : 360, r: 26 },
      analyze: { w: 300, h: daily.analysis?.data ? 460 : daily.analysis?.error ? 170 : 110, r: 26 },
      captured: { w: 150, h: 104, r: 22 },
      quickshare: { w: 300, h: daily.quickshare?.phase === "receiving" ? 112 : 178, r: 24 },
      browser: { w: 300, h: daily.browser?.busy || daily.browser?.answer ? 420 : 196, r: 26 },
      kill: { w: 300, h: daily.killPick ? 140 : 90, r: 24 },
      alert: { w: 300, h: 140, r: 24 },
      toast: { w: 44, h: 150, r: 22 },
      recording: { w: 44, h: 132, r: 22 },
    }[m];
  };
  const target = $derived(size(mode));

  /** Top-left of the island inside the window, given its size. */
  function origin(b: Box) {
    switch (app.edge) {
      case "top":
        return { x: (winW - b.w) / 2, y: MARGIN };
      case "bottom":
        return { x: (winW - b.w) / 2, y: winH - MARGIN - b.h };
      case "left":
        return { x: MARGIN, y: (winH - b.h) / 2 };
      case "right":
        return { x: winW - MARGIN - b.w, y: (winH - b.h) / 2 };
    }
  }

  const w = new Spring(232);
  const h = new Spring(36);
  const r = new Spring(18);

  // Morph to the target shape and tell Rust where the clickable area is.
  $effect(() => {
    const t = target;
    w.set(t.w);
    h.set(t.h);
    r.set(t.r);
    const o = origin(t);
    call("set_island_rect", { x: o.x, y: o.y, w: t.w, h: t.h });
  });

  // Collapsing ends keyboard focus (text fields are only usable while open).
  $effect(() => {
    if (mode !== "expanded" && mode !== "palette" && mode !== "claude" && mode !== "analyze" && mode !== "browser") call("set_input_focus", { on: false });
  });

  // Faster sampling only while details are visible.
  $effect(() => {
    call("set_active", { active: mode === "expanded" });
  });

  // Browser preview: ?demo=… shows a fixed state (README screenshots).
  if (!inTauri && import.meta.env.DEV) {
    setTimeout(() => {
      const p = applyDemo();
      if (p) page = p as Page;
    }, 300);
  }

  // Hover → expand after a short intent delay, collapse a bit later.
  $effect(() => {
    const hovering = app.hover && !app.dragging;
    const t = setTimeout(() => (hoverExpanded = hovering), hovering ? 120 : 320);
    return () => clearTimeout(t);
  });

  // Info/warning alerts disappear on their own (paused while hovered);
  // critical ones stay until acknowledged or cleared by the core.
  $effect(() => {
    const a = alert;
    if (!a || a.severity === "critical" || app.hover) return;
    const t = setTimeout(() => app.dismiss(a.id), AUTO_DISMISS_MS);
    return () => clearTimeout(t);
  });

  // ---- drag vs. click ------------------------------------------------------
  let press: { x: number; y: number; dragged: boolean } | null = null;

  function onPointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    press = { x: e.screenX, y: e.screenY, dragged: false };
  }
  function onPointerMove(e: PointerEvent) {
    if (!press || press.dragged) return;
    if (Math.hypot(e.screenX - press.x, e.screenY - press.y) > DRAG_THRESHOLD) {
      press.dragged = true;
      typingOpen = false;
      app.dragging = true; // Rust confirms via island://dock
      call("begin_drag", {});
    }
  }
  function onPointerUp() {
    press = null;
  }

  onMount(() => {
    connect();
    connectDaily();
    if (inTauri) {
      // Files dropped onto the island go to the shelf (Ablage → Regal).
      import("@tauri-apps/api/webviewWindow").then(({ getCurrentWebviewWindow }) =>
        getCurrentWebviewWindow().onDragDropEvent(async (ev) => {
          if (ev.payload.type === "over" || ev.payload.type === "enter") {
            page = "clip";
          } else if (ev.payload.type === "drop" && ev.payload.paths.length) {
            daily.shelf = (await call<typeof daily.shelf>("shelf_add", { paths: ev.payload.paths })) ?? daily.shelf;
            showToast(t(`${ev.payload.paths.length} im Regal`, `${ev.payload.paths.length} on the shelf`));
          }
        }),
      );
    }
    // Results of snips/recordings handled in Rust.
    if ("__TAURI_INTERNALS__" in window) {
      import("@tauri-apps/api/event").then(({ listen }) => {
        listen<{ text: string; ok: boolean }>("island://toast", (e) => showToast(e.payload.text, e.payload.ok));
        listen<{ active: boolean }>("island://recording", (e) => {
          recStart = e.payload.active ? Date.now() : null;
          now = Date.now();
        });
      });
    }
    const onResize = () => {
      winW = window.innerWidth;
      winH = window.innerHeight;
    };
    // Pages and panels jump to a page via window 'island:page' (detail = page name).
    const onPage = (e: Event) => {
      const p = (e as CustomEvent<string>).detail;
      if (typeof p === "string" && pageVisible(p)) goPage(p as Page);
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("island:page", onPage);
    return () => {
      window.removeEventListener("resize", onResize);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("island:page", onPage);
    };
  });

  // ---- derived display values ---------------------------------------------
  const snap = $derived(app.snap);
  const gpu = $derived(app.gpu);
  const ramPct = $derived(
    snap ? (snap.memory.used_bytes / Math.max(snap.memory.total_bytes, 1)) * 100 : 0,
  );
  /** Zentrale's Sicherheitsampel as status level. */
  const ampel = $derived(
    ({ rot: "crit", gelb: "warn", gruen: "ok", "grün": "ok" } as Record<string, string>)[app.zentrale?.ampel ?? ""] ?? "ok",
  );
  /** Status dot = the worse of this PC's state and the server ampel. */
  const status = $derived.by(() => {
    if (!app.connected) return "idle";
    const pc = app.alerts.some((a) => a.severity === "critical")
      ? "crit"
      : (snap?.cpu.usage_pct ?? 0) > 90 || (gpu?.usage_pct ?? 0) > 95 || ramPct > 90
        ? "warn"
        : "ok";
    const rank = { ok: 0, warn: 1, crit: 2 } as Record<string, number>;
    return rank[ampel] > rank[pc] ? ampel : pc;
  });
  const statusTitle = $derived(
    app.zentrale?.ampel
      ? t(
          `Server-Ampel: ${app.zentrale.ampel} · ${app.zentrale.warnung} Warnungen, ${app.zentrale.kritisch} kritisch`,
          `Server status: ${({ rot: "red", gelb: "yellow", gruen: "green", "grün": "green" } as Record<string, string>)[app.zentrale.ampel] ?? app.zentrale.ampel} · ${app.zentrale.warnung} warnings, ${app.zentrale.kritisch} critical`,
        )
      : "",
  );
  const cpuCompact = $derived(
    snap?.cpu.temp_c != null ? { num: temp(snap.cpu.temp_c), unit: "" } : pct(snap?.cpu.usage_pct ?? 0),
  );
  const gpuCompact = $derived(
    gpu?.temp_c != null ? { num: temp(gpu.temp_c), unit: "" } : pct(gpu?.usage_pct ?? 0),
  );
  const cpuSub = $derived.by(() => {
    if (!snap) return "";
    const p: string[] = [];
    if (snap.cpu.temp_c != null) p.push(`${temp(snap.cpu.temp_c)}C`);
    if (snap.cpu.power_w != null) p.push(`${Math.round(snap.cpu.power_w)} W`);
    p.push(ghz(snap.cpu.freq_mhz));
    return p.join(" · ");
  });
  const gpuSub = $derived.by(() => {
    if (!gpu) return t("keine Daten", "no data");
    const p: string[] = [];
    if (gpu.temp_c != null) p.push(`${temp(gpu.temp_c)}C`);
    if (gpu.power_w != null) p.push(`${Math.round(gpu.power_w)} W`);
    if (gpu.vram_used_bytes != null && gpu.vram_total_bytes)
      p.push(`${gb(gpu.vram_used_bytes)}/${gb(gpu.vram_total_bytes)} GB`);
    return p.join(" · ");
  });
  const rx = $derived(rate(snap?.network.rx_bytes_per_sec ?? 0));
  const tx = $derived(rate(snap?.network.tx_bytes_per_sec ?? 0));
  const cpuTitle = $derived(
    snap?.cpu.temp_c == null && snap?.sensor_status === "limited"
      ? t(
          "CPU-Temperatur braucht Adminrechte – Island als Dienst installieren",
          "CPU temperature needs admin rights – install Island as a service",
        )
      : (snap?.cpu.name ?? ""),
  );

  const SEV_ICON = { info: "i", warning: "!", critical: "!" } as const;

  /** Where „Details“ of the current alert leads (null = just „OK“). */
  const alertTarget = $derived.by((): Page | null => {
    if (!alert || alert.action_url) return null;
    const src = (alert.source ?? "").toLowerCase();
    if (src.includes("zentrale") && app.zentrale?.available) return "zentrale";
    if (/claude|build|git|ssh/.test(src)) return "dev";
    if (!src && alert.severity === "info") return null;
    return "system";
  });
  function alertDetails(e: MouseEvent) {
    e.stopPropagation();
    if (!alert) return;
    const t = alertTarget;
    app.dismiss(alert.id);
    if (t) goPage(t, 3000);
  }

  /** „Chrome beenden?“ – name without .exe, first letter upper case. */
  const killName = $derived.by(() => {
    const n = (daily.killPick?.name ?? "").replace(/\.exe$/i, "");
    return n.charAt(0).toUpperCase() + n.slice(1);
  });

  // ---- keyboard ------------------------------------------------------------
  function onIslandKey(e: KeyboardEvent) {
    const el = document.activeElement as HTMLElement | null;
    if (e.key === "Escape") {
      // A text field first only loses focus; the island then collapses as usual.
      if (el?.matches?.("input, select, textarea")) return el.blur();
      // The chat keeps running in the background; the island reopens it.
      if (mode === "claude") daily.claudeText = null;
      else if (mode === "analyze") daily.analysis = null;
      else if (mode === "browser") {
        if (daily.browser && !daily.browser.busy) daily.browser = null;
      } else if (mode === "captured") daily.captured = null;
      else el?.blur();
      return;
    }
    // ←/→ switch pages while a tab has focus.
    if ((e.key === "ArrowLeft" || e.key === "ArrowRight") && el?.dataset?.page != null) {
      e.preventDefault();
      const order: Page[] = [...PAGES.map(([p]) => p), "settings"];
      const i = Math.max(0, order.indexOf(page));
      const next = order[(i + (e.key === "ArrowRight" ? 1 : order.length - 1)) % order.length];
      page = next;
      requestAnimationFrame(() => (document.querySelector(`[role="tab"][data-page="${next}"]`) as HTMLElement | null)?.focus());
    }
  }

  type Col = {
    key: string;
    label: string;
    big: { num: string; unit: string };
    sub: string;
    points: typeof app.hist.cpu;
    max?: number;
    proc: string;
    title: string;
  };
  const cols: Col[] = $derived(
    snap
      ? [
          {
            key: "cpu",
            label: "CPU",
            big: pct(snap.cpu.usage_pct),
            sub: cpuSub,
            points: app.hist.cpu,
            max: 100,
            proc: snap.cpu.top_process ? procName(snap.cpu.top_process.name) : "—",
            title: cpuTitle,
          },
          {
            key: "gpu",
            label: "GPU",
            big: pct(gpu?.usage_pct ?? 0),
            sub: gpuSub,
            points: app.hist.gpu,
            max: 100,
            proc: gpu?.top_process ? procName(gpu.top_process.name) : "—",
            title: gpu?.name ?? "",
          },
          {
            key: "ram",
            label: "RAM",
            big: { num: gb(snap.memory.used_bytes), unit: "GB" },
            sub: t(`von ${gb(snap.memory.total_bytes)} GB · ${pct(ramPct).num} %`, `of ${gb(snap.memory.total_bytes)} GB · ${pct(ramPct).num} %`),
            points: app.hist.ram,
            max: 100,
            proc: snap.memory.top_process
              ? `${procName(snap.memory.top_process.name)} · ${gb(snap.memory.top_process.value)} GB`
              : "—",
            title: "",
          },
          {
            key: "net",
            label: t("NETZ ↓", "NET ↓"),
            big: rx,
            sub: `↑ ${tx.num} ${tx.unit}`,
            points: app.hist.net,
            proc: "—",
            title: "",
          },
        ]
      : [],
  );
</script>

<div
  class="island edge-{app.edge}"
  class:vertical
  class:dragging={app.dragging}
  class:crit={alert?.severity === "critical"}
  style:width="{w.current}px"
  style:height="{h.current}px"
  style:border-radius="{r.current}px"
  style:--m="{MARGIN}px"
  role="button"
  tabindex="-1"
  aria-label={mode === "compact" ? `Island – CPU ${cpuCompact.num}${cpuCompact.unit}, GPU ${gpuCompact.num}${gpuCompact.unit}` : "Island"}
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerenter={() => !inTauri && (app.hover = true)}
  onpointerleave={() => !inTauri && (app.hover = false)}
  onkeydown={onIslandKey}
  onfocusin={(e) => {
    const t = e.target as HTMLElement;
    if (t.matches("input, select, textarea")) typingOpen = true;
  }}
  onfocusout={(e) => {
    // Still inside another field of the island? Then keep it open.
    const next = e.relatedTarget as HTMLElement | null;
    if (!next?.matches?.("input, select, textarea")) typingOpen = false;
  }}
>
  <!-- OFFLINE -->
  <div class="view compact" class:on={mode === "offline"} style:width="{size('offline').w}px" style:height="{size('offline').h}px">
    <span class="dot idle"></span>
    <span class="offline-text">{vertical ? "offline" : t("Dienst offline", "Service offline")}</span>
  </div>

  <!-- COMPACT -->
  <div class="view compact" class:on={mode === "compact"} style:width="{size('compact').w}px" style:height="{size('compact').h}px">
    <span class="dot {status}" title={statusTitle}></span>
    <span class="metric" title={cpuTitle}>
      <span class="lbl">CPU</span>
      <span class="val"><Odometer value={cpuCompact.num} /><small>{cpuCompact.unit}</small></span>
    </span>
    <span class="metric">
      <span class="lbl">GPU</span>
      <span class="val"><Odometer value={gpuCompact.num} /><small>{gpuCompact.unit}</small></span>
    </span>
    <span class="spacer"></span>
    {#if game}
      <span class="fps" title={t(`${game.name} im Vordergrund`, `${game.name} in the foreground`)}>
        <Odometer value={String(Math.round(game.fps))} /><small>FPS</small>
      </span>
    {/if}
    {#if app.focusEnd}
      <span class="focus" title={t("Fokus läuft – Meldungen warten", "Focus on – alerts are held")}>{focusLeft}</span>
    {/if}
    {#if awake}
      <span class="cup" title={t("Wach bleiben ist an", "Stay awake is on")}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d={I.cup} /></svg>
      </span>
    {/if}
    {#if micMuted}
      <span class="micoff" title={t("Mikrofon stumm", "Mic muted")}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="6" y="2" width="4" height="8" rx="2" /><path d="M3.5 8a4.5 4.5 0 009 0M8 12.5V14M2 2l12 12" /></svg>
      </span>
    {/if}
    {#if sshActive}
      <span class="ssh-badge" title={t(`${sshActive} aktive SSH-Verbindung(en)`, `${sshActive} active SSH connection${sshActive === 1 ? "" : "s"}`)}>
        <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2 3l3 3-3 3M6.5 9.5H10" /></svg>{sshActive}
      </span>
    {/if}
    <span class="wave"><NetWave rate={snap?.network.rx_bytes_per_sec ?? 0} /></span>
  </div>

  <!-- EXPANDED -->
  <div class="view expanded" class:on={mode === "expanded"} style:width="{size('expanded').w}px" style:height="{size('expanded').h}px">
    {#snippet claudeBtn()}
      <button class="iconbtn claude navbtn" aria-label={t("Claude fragen", "Ask Claude")} title={t("Claude fragen", "Ask Claude")}
        onpointerdown={(e) => e.stopPropagation()} onclick={(e) => (e.stopPropagation(), askClaude())}>
        <ClaudeMark size={14} />
      </button>
    {/snippet}
    {#snippet gearBtn()}
      <button class="tab gear" class:on={page === "settings"} role="tab" data-page="settings"
        aria-selected={page === "settings"} aria-label={LABEL.settings} title={LABEL.settings}
        tabindex={page === "settings" ? 0 : -1}
        onpointerdown={(e) => e.stopPropagation()} onclick={(e) => (e.stopPropagation(), (page = "settings"))}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d={ICON.settings} /></svg>
      </button>
    {/snippet}
    <div class="tabs" role="tablist" aria-label={t("Seiten", "Pages")}>
      {#each PAGES as [p, label, d] (p)}
        <button class="tab" class:on={page === p} role="tab" data-page={p}
          aria-selected={page === p} aria-label={label} title={label}
          tabindex={page === p ? 0 : -1}
          onpointerdown={(e) => e.stopPropagation()} onclick={(e) => (e.stopPropagation(), (page = p))}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path {d} /></svg>{#if !vertical}<span>{label}</span>{/if}
        </button>
      {/each}
      {#if !vertical}
        <span class="spacer"></span>
        {@render claudeBtn()}
        {@render gearBtn()}
      {/if}
    </div>
    {#if vertical}
      <!-- Hochkant: 7 icons fill the row, so title + Claude + gear share the next one. -->
      <div class="titlerow">
        <div class="pagetitle">{LABEL[page]}</div>
        {@render claudeBtn()}
        {@render gearBtn()}
      </div>
    {/if}
    <div class="page" role="presentation" onpointerdown={(e) => page !== "system" && e.stopPropagation()}>
      {#if page === "system"}
        <div class="grid">
          {#each cols as c (c.key)}
            <section title={c.title}>
              <div class="head">
                <header>{c.label}</header>
                <div class="big"><Odometer value={c.big.num} /><small>{c.big.unit}</small></div>
              </div>
              <div class="sub">{c.sub}</div>
              <div class="spark"><Sparkline points={c.points} max={c.max} /></div>
              <div class="proc">{c.proc}</div>
            </section>
          {/each}
        </div>
      {:else if page === "zentrale"}
        <ZentralePage {vertical} />
      {:else if page === "dev"}
        <DevPage {vertical} />
      {:else if page === "clip"}
        <ClipPage {vertical} />
      {:else if page === "media"}
        <MediaPage {vertical} {now} />
      {:else if page === "alltag"}
        <AlltagPage {vertical} {now} />
      {:else if page === "pc"}
        <PcPage {vertical} />
      {:else if page === "settings"}
        <SettingsPage {vertical} />
      {/if}
    </div>
    <div class="footer">
      {#if !vertical}
        <button class="btn sm" title={t("Befehlsleiste öffnen", "Open command bar")} onpointerdown={(e) => e.stopPropagation()}
          onclick={(e) => (e.stopPropagation(), (daily.palette = true))}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d={I.search} /></svg>{t("Befehle", "Commands")}
        </button>
      {/if}
      {#if sshActive}
        <button class="sshbtn" title={t(`${sshActive} aktive SSH-Verbindung${sshActive === 1 ? "" : "en"} – Dev öffnen`, `${sshActive} active SSH connection${sshActive === 1 ? "" : "s"} – open Dev`)}
          aria-label={t(`${sshActive} SSH aktiv`, `${sshActive} SSH active`)} onpointerdown={(e) => e.stopPropagation()}
          onclick={(e) => (e.stopPropagation(), (page = "dev"))}>
          <span class="prompt">&gt;_</span>{sshActive}
        </button>
      {/if}
      {#if !vertical}
        <span class="spacer"></span>
        <span class="sec-head">{t("Aufnahme", "Capture")}</span>
      {/if}
      <div class="tools">
        {#each TOOLS as [k, label, d] (k)}
          <button class="tool" title={label} aria-label={label} disabled={capturing}
            onpointerdown={(e) => e.stopPropagation()} onclick={(e) => capture(e, k)}>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path {d} />{#if k === "video"}<circle cx="6" cy="8" r="1.4" class="rec" />{/if}</svg>
          </button>
        {/each}
      </div>
    </div>
  </div>

  <!-- COMMAND BAR -->
  <div class="view panel" class:on={mode === "palette"} style:width="{size('palette').w}px" style:height="{size('palette').h}px">
    {#if mode === "palette"}
      <Palette commands={COMMANDS} onCommand={runCommand} onClose={() => (daily.palette = false)} {vertical} />
    {/if}
  </div>

  <!-- CLAUDE -->
  <div class="view panel" class:on={mode === "claude"} style:width="{size('claude').w}px" style:height="{size('claude').h}px">
    {#if daily.claudeText != null}
      <ClaudePanel onClose={() => (daily.claudeText = null)} />
    {/if}
  </div>

  <!-- AUFNAHME GESPEICHERT -->
  <div class="view captured" class:on={mode === "captured"} style:width="{size('captured').w}px" style:height="{size('captured').h}px">
    {#if daily.captured}
      {@const c = daily.captured}
      <span class="tick">✓</span>
      {#if !vertical}<span class="toast-text">{c.from ? t(`Von ${c.from}`, `From ${c.from}`) : c.kind === "video" ? t("Video gespeichert", "Video saved") : t("Gespeichert", "Saved")}</span>{/if}
      <button class="btn claude" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => (e.stopPropagation(), daily.analyze(c))}>
        <ClaudeMark size={12} /> {t("An Claude", "To Claude")}
      </button>
      <button class="btn" onpointerdown={(e) => e.stopPropagation()}
        onclick={(e) => (e.stopPropagation(), call("file_reveal", { path: c.path }), (daily.captured = null))}>{t("Ordner", "Folder")}</button>
    {/if}
  </div>

  <!-- QUICK SHARE -->
  <div class="view qs" class:on={mode === "quickshare"} style:width="{size('quickshare').w}px" style:height="{size('quickshare').h}px">
    {#if daily.quickshare}
      {@const q = daily.quickshare}
      {@const what = q.req.text != null ? t(`„${q.req.text}“`, `“${q.req.text}”`) : q.req.files.length === 1 ? q.req.files[0].name : t(`${q.req.files.length} Dateien`, `${q.req.files.length} files`)}
      <div class="qs-head">
        <svg class="qs-ico" viewBox="0 0 16 16" aria-hidden="true"><path d={I.phone} /></svg>
        <span class="qs-dev">{q.req.device}</span>
        <span class="qs-verb">{q.phase === "ask" ? t("möchte senden", "wants to send") : t("sendet", "is sending")}</span>
        {#if q.phase === "ask"}<span class="qs-pin" title={t("Muss mit der PIN auf dem Handy übereinstimmen", "Must match the PIN on the phone")}>PIN {q.req.pin}</span>{/if}
      </div>
      <div class="qs-what" title={q.req.files.map((f) => f.name).join("\n")}>
        <span class="qs-name">{what}</span>
        {#if q.req.total}<span class="qs-size">{bytes(q.req.total)}</span>{/if}
      </div>
      {#if q.phase === "ask"}
        <div class="qs-actions">
          <button class="btn" onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => (e.stopPropagation(), call("quickshare_answer", { id: q.req.id, accept: false }), (daily.quickshare = null))}>{t("Ablehnen", "Decline")}</button>
          <button class="btn primary" onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => (e.stopPropagation(), call("quickshare_answer", { id: q.req.id, accept: true }))}>{t("Annehmen", "Accept")}</button>
        </div>
      {:else}
        <div class="qs-bar"><span style:width="{q.req.total ? Math.min(100, (q.done / q.req.total) * 100) : 100}%"></span></div>
      {/if}
    {/if}
  </div>

  <!-- AUFNAHME AUSWERTEN -->
  <div class="view panel" class:on={mode === "analyze"} style:width="{size('analyze').w}px" style:height="{size('analyze').h}px">
    {#if daily.analysis}
      <CapturePanel onClose={() => (daily.analysis = null)} onToast={showToast} />
    {/if}
  </div>

  <!-- BROWSER-ASSISTENT -->
  <div class="view panel" class:on={mode === "browser"} style:width="{size('browser').w}px" style:height="{size('browser').h}px">
    {#if daily.browser}
      <BrowserPanel onClose={() => { if (!daily.browser?.busy) daily.browser = null; }} />
    {/if}
  </div>

  <!-- APP BEENDEN -->
  <div class="view kill" class:on={mode === "kill"} style:width="{size('kill').w}px" style:height="{size('kill').h}px">
    {#if daily.killPick}
      <span class="icon critical soft">!</span>
      <div class="text">
        <div class="title">{t(`${killName} beenden?`, `Quit ${killName}?`)}</div>
        <div class="detail" title={daily.killPick.title || `PID ${daily.killPick.pid}`}>{t("Nicht gespeicherte Daten gehen verloren.", "Unsaved data will be lost.")}</div>
      </div>
      <div class="actions">
        <button class="primary danger" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => confirmKill(e, true)}>{t("Beenden", "Quit")}</button>
        <button class="secondary" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => confirmKill(e, false)}>{t("Abbrechen", "Cancel")}</button>
      </div>
    {:else}
      <svg class="crosshair" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9zM8 1v3.5M8 11.5V15M1 8h3.5M11.5 8H15" /></svg>
      <span class="toast-text">{vertical ? t("Fenster anklicken", "Click a window") : t("Klicke auf das Fenster, das hängt · Esc bricht ab", "Click the frozen window · Esc cancels")}</span>
    {/if}
  </div>

  <!-- RECORDING -->
  <div class="view rec" class:on={mode === "recording"} style:width="{size('recording').w}px" style:height="{size('recording').h}px">
    <span class="recdot"></span>
    <span class="rectime"><Odometer value={recTime} /></span>
    <button class="stop" title={t("Aufnahme beenden und kopieren", "Stop recording and copy")} aria-label={t("Aufnahme beenden", "Stop recording")}
      onpointerdown={(e) => e.stopPropagation()} onclick={stopRecording}>
      <span></span>
    </button>
  </div>

  <!-- TOAST -->
  <div class="view toast" class:on={mode === "toast"} style:width="{size('toast').w}px" style:height="{size('toast').h}px">
    {#if toast}
      <span class="tick" class:fail={!toast.ok}>{toast.ok ? "✓" : "!"}</span>
      <span class="toast-text" title={toast.text}>{toast.ok && vertical ? t("Kopiert", "Copied") : toast.text}</span>
    {/if}
  </div>

  <!-- ALERT -->
  <div class="view alert" class:on={mode === "alert"} style:width="{size('alert').w}px" style:height="{size('alert').h}px">
    {#if alert}
      <span class="stripe {alert.severity}"></span>
      <span class="icon {alert.severity}">{SEV_ICON[alert.severity]}</span>
      <div class="text">
        <div class="title" title={alert.title}>{alert.title}</div>
        <div class="detail" title={alert.detail}>{alert.detail}</div>
      </div>
      <div class="actions">
        {#if alert.action_url}
          <button class="primary" onpointerdown={(e) => e.stopPropagation()}
            onclick={(e) => (e.stopPropagation(), call("open_url", { url: alert.action_url }), app.dismiss(alert.id))}>
            {t("Beitreten", "Join")}
          </button>
        {:else if alertTarget}
          <button class="primary" onpointerdown={(e) => e.stopPropagation()} onclick={alertDetails}>Details</button>
        {:else}
          <button class="primary" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => (e.stopPropagation(), app.dismiss(alert.id))}>OK</button>
        {/if}
        {#if alert.action_url || alertTarget}
          <button class="secondary" onpointerdown={(e) => e.stopPropagation()} onclick={(e) => (e.stopPropagation(), app.dismiss(alert.id))}>
            {t("Ignorieren", "Dismiss")}
          </button>
        {/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .island {
    position: absolute;
    background: var(--bg);
    border: 1px solid var(--edge);
    box-sizing: border-box;
    box-shadow: 0 8px 32px rgba(0, 0, 0, 0.45);
    /* clip, not hidden: a hidden box can still be scrolled by focus() or
       scrollIntoView while the island is smaller than its panel. */
    overflow: clip;
    outline: none;
    touch-action: none;
  }
  .island.dragging {
    cursor: grabbing;
    box-shadow: 0 14px 44px rgba(0, 0, 0, 0.6);
  }
  /* The island hugs its dock edge and grows away from it. */
  .edge-top {
    top: var(--m);
    left: 50%;
    transform: translateX(-50%);
  }
  .edge-bottom {
    bottom: var(--m);
    left: 50%;
    transform: translateX(-50%);
  }
  .edge-left {
    left: var(--m);
    top: 50%;
    transform: translateY(-50%);
  }
  .edge-right {
    right: var(--m);
    top: 50%;
    transform: translateY(-50%);
  }

  /* Each state's content is laid out at its final size and anchored at the
     dock edge, so the morphing shape simply reveals or clips it.
     Shape first, content 80 ms later. */
  .view {
    position: absolute;
    box-sizing: border-box;
    opacity: 0;
    pointer-events: none;
    transition: opacity 110ms ease-out;
  }
  .view.on {
    opacity: 1;
    pointer-events: auto;
    transition: opacity 220ms ease-out 80ms;
  }
  .edge-top .view {
    top: 0;
    left: 50%;
    translate: -50% 0;
  }
  .edge-bottom .view {
    bottom: 0;
    left: 50%;
    translate: -50% 0;
  }
  .edge-left .view {
    left: 0;
    top: 50%;
    translate: 0 -50%;
  }
  .edge-right .view {
    right: 0;
    top: 50%;
    translate: 0 -50%;
  }

  /* ---- compact ---- */
  .compact {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 14px;
  }
  .vertical .compact {
    flex-direction: column;
    gap: 12px;
    padding: 14px 0;
  }
  .spacer {
    flex: 1;
  }
  .metric {
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
  }
  .vertical .metric {
    flex-direction: column;
    align-items: center;
    gap: 3px;
  }
  .lbl,
  header {
    font-size: var(--fs-caption);
    font-weight: 500;
    letter-spacing: 0.07em;
    color: var(--text-dim);
  }
  .vertical .lbl {
    font-size: 9px;
  }
  .val {
    font-family: var(--font-display);
    font-size: 15px;
    font-weight: 600;
    display: inline-flex;
    align-items: baseline;
  }
  .vertical .val {
    font-size: 13px;
  }
  small {
    font-size: 0.68em;
    font-weight: 500;
    color: var(--text-dim);
    margin-left: 2px;
  }
  .vertical .val small {
    margin-left: 1px;
  }
  .vertical .wave {
    rotate: 90deg;
  }
  .wave {
    display: inline-flex;
  }
  .offline-text {
    font-size: var(--fs-body);
    font-weight: 500;
    color: var(--text-dim);
  }
  .vertical .offline-text {
    writing-mode: vertical-rl;
    font-size: var(--fs-small);
  }
  .ssh-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: var(--fs-small);
    font-weight: 600;
    color: var(--ok);
    font-variant-numeric: tabular-nums;
  }
  .ssh-badge svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .vertical .ssh-badge {
    flex-direction: column;
    gap: 1px;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
    transition: background-color 300ms;
  }
  .dot.ok {
    background: var(--ok);
  }
  .dot.warn {
    background: var(--warn);
  }
  .dot.crit {
    background: var(--crit);
    animation: pulse 1.6s ease-in-out infinite;
  }
  .dot.idle {
    background: var(--idle);
  }

  /* ---- expanded ---- */
  .expanded {
    padding: 18px 22px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 18px;
  }
  .vertical .expanded {
    padding: 18px;
  }
  .vertical .grid {
    grid-template-columns: 1fr;
    gap: 14px;
  }
  section {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .vertical .head {
    flex-direction: row;
    justify-content: space-between;
    align-items: baseline;
  }
  .big {
    font-family: var(--font-display);
    font-size: 26px;
    font-weight: 600;
    display: flex;
    align-items: baseline;
    height: 28px;
  }
  .vertical .big {
    font-size: 22px;
    height: 24px;
  }
  .big small {
    font-size: 13px;
    margin-left: 3px;
  }
  .sub {
    font-size: 11.5px;
    color: var(--text-dim);
    margin: 5px 0 8px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
  }
  .vertical .sub {
    margin: 2px 0 6px;
  }
  .proc {
    font-size: var(--fs-small);
    color: var(--text-dim);
    margin-top: 7px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vertical .proc {
    margin-top: 5px;
  }
  .grid .spark :global(svg) {
    height: 36px;
  }
  /* Waagerecht: the history graphs take the free height down to the footer. */
  .island:not(.vertical) .grid {
    height: 100%;
  }
  .island:not(.vertical) .spark {
    flex: 1;
    min-height: 36px;
    max-height: 56px;
  }
  .island:not(.vertical) .grid .spark :global(svg) {
    height: 100%;
  }

  /* ---- panels: command bar, Claude, kill ---- */
  .panel {
    padding: 14px 16px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
  }
  .kill {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 14px 0 16px;
  }
  .vertical .kill {
    display: grid;
    grid-template-columns: 24px 1fr;
    align-content: center;
    column-gap: 10px;
    row-gap: 12px;
    padding: 14px 16px;
  }
  .vertical .kill .actions {
    grid-column: 1 / -1;
    justify-content: flex-end;
  }
  .crosshair {
    width: 14px;
    height: 14px;
    flex: none;
    fill: none;
    stroke: var(--crit);
    stroke-width: 1.5;
    stroke-linecap: round;
    animation: pulse 1.2s ease-in-out infinite;
  }
  .vertical .kill .crosshair {
    justify-self: center;
  }
  .primary.danger {
    background: var(--crit);
    color: #fff;
  }
  .cup svg {
    width: 15px;
    height: 15px;
    fill: none;
    stroke: var(--warn);
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
    display: block;
  }

  /* ---- tabs & pages ---- */
  .tabs {
    display: flex;
    align-items: center;
    gap: 2px;
    margin: -6px -6px 0 -8px;
    min-width: 0;
  }
  .vertical .tabs {
    margin: -6px -6px 0;
    gap: 0;
    justify-content: space-between;
  }
  .tab {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    height: 28px;
    min-width: 28px;
    padding: 0 9px;
    border-radius: 14px;
    background: transparent;
    color: var(--text-dim);
    font-size: var(--fs-small);
    font-weight: 500;
    white-space: nowrap;
    flex: none;
    box-sizing: border-box;
    transition:
      background 120ms,
      color 120ms;
  }
  .vertical .tab,
  .tab.gear {
    width: 28px;
    padding: 0;
  }
  .tab:hover {
    color: var(--text);
    background: rgba(255, 255, 255, 0.07);
  }
  .tab.on {
    background: #fff;
    color: #000;
  }
  .tab svg {
    width: 14px;
    height: 14px;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .navbtn {
    width: 28px;
    height: 28px;
    margin-right: 2px;
  }
  .titlerow {
    display: flex;
    align-items: center;
    gap: 4px;
    margin: -4px -6px -4px 0;
  }
  .pagetitle {
    flex: 1;
    min-width: 0;
    height: 22px;
    line-height: 22px;
    font-size: var(--fs-title);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .page {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .fps {
    display: inline-flex;
    align-items: baseline;
    font-family: var(--font-display);
    font-size: var(--fs-title);
    font-weight: 600;
    color: var(--ok);
  }
  .vertical .fps {
    flex-direction: column;
    align-items: center;
    font-size: 12px;
  }
  .focus {
    font-family: var(--font-display);
    font-size: 12.5px;
    font-weight: 600;
    color: var(--info);
    font-variant-numeric: tabular-nums;
  }
  .vertical .focus {
    font-size: 10.5px;
  }
  .micoff svg {
    width: 15px;
    height: 15px;
    fill: none;
    stroke: var(--crit);
    stroke-width: 1.5;
    stroke-linecap: round;
    display: block;
  }

  /* ---- footer: commands, ssh badge, capture tools ---- */
  .footer {
    display: flex;
    align-items: center;
    gap: 8px;
    border-top: 1px solid var(--edge);
    padding-top: 10px;
    min-width: 0;
    flex: none;
  }
  .vertical .footer {
    gap: 4px;
  }
  .footer .sec-head {
    margin-right: 2px;
  }
  .sshbtn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 22px;
    padding: 0 8px;
    border-radius: 11px;
    background: rgba(52, 199, 89, 0.14);
    color: var(--ok);
    font-size: var(--fs-small);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    flex: none;
    transition: background 120ms;
  }
  .sshbtn:hover {
    background: rgba(52, 199, 89, 0.24);
  }
  .sshbtn .prompt {
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: var(--fs-caption);
  }
  .vertical .sshbtn {
    height: 30px;
    padding: 0 7px;
    border-radius: 15px;
  }
  .tools {
    display: flex;
    gap: 6px;
    flex: none;
  }
  .vertical .tools {
    flex: 1;
    gap: 4px;
    justify-content: space-between;
  }
  .tool {
    display: inline-grid;
    place-items: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.1);
    flex: none;
    transition:
      background 120ms,
      transform 120ms;
  }
  .vertical .tool {
    width: 28px;
    height: 28px;
  }
  .tool:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.18);
  }
  .tool:active:not(:disabled) {
    transform: scale(0.94);
  }
  .tool:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .tool svg {
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .tool svg .rec {
    fill: var(--crit);
    stroke: none;
  }

  /* ---- recording ---- */
  .rec {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 5px 0 14px;
  }
  .vertical .rec {
    flex-direction: column;
    padding: 14px 0 5px;
  }
  .recdot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--crit);
    animation: pulse 1.2s ease-in-out infinite;
    flex: none;
  }
  .rectime {
    font-family: var(--font-display);
    font-size: var(--fs-title);
    font-weight: 600;
    flex: 1;
  }
  .vertical .rectime {
    font-size: var(--fs-body);
    flex: none;
  }
  .stop {
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: rgba(255, 255, 255, 0.14);
    display: grid;
    place-items: center;
    flex: none;
    transition: background 120ms, transform 120ms;
  }
  .vertical .stop {
    margin-top: auto;
  }
  .stop:hover {
    background: var(--crit);
  }
  .stop:active {
    transform: scale(0.92);
  }
  .stop span {
    width: 10px;
    height: 10px;
    border-radius: 2px;
    background: #fff;
  }

  /* ---- toast ---- */
  .toast {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 16px 0 10px;
  }
  .vertical .toast {
    flex-direction: column;
    padding: 12px 0;
  }
  .tick {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--ok);
    color: #000;
    display: grid;
    place-items: center;
    font-size: var(--fs-body);
    font-weight: 700;
    flex: none;
  }
  .tick.fail {
    background: var(--crit);
  }
  .toast-text {
    font-size: var(--fs-body);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .vertical .toast-text {
    writing-mode: vertical-rl;
    font-size: var(--fs-small);
  }
  .qs {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 8px;
    padding: 12px 16px;
    box-sizing: border-box;
  }
  .qs-head,
  .qs-what {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }
  .qs-ico {
    width: 15px;
    height: 15px;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
  }
  .qs-dev {
    font-weight: 600;
    font-size: var(--fs-body, 13px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .qs-verb {
    color: var(--text-dim);
    font-size: var(--fs-small, 12px);
    white-space: nowrap;
  }
  .qs-pin {
    margin-left: auto;
    flex: none;
    font-size: var(--fs-caption, 11px);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    padding: 2px 8px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.1);
  }
  .qs-name {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-small, 12px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .qs-size {
    flex: none;
    color: var(--text-dim);
    font-size: var(--fs-caption, 11px);
    font-variant-numeric: tabular-nums;
  }
  .qs-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }
  .qs-bar {
    height: 4px;
    border-radius: 2px;
    background: rgba(255, 255, 255, 0.12);
    overflow: hidden;
  }
  .qs-bar span {
    display: block;
    height: 100%;
    background: #fff;
    transition: width 0.25s;
  }
  .vertical .qs-head {
    flex-wrap: wrap;
  }
  .vertical .qs-actions .btn {
    flex: 1;
  }
  .captured {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 6px 0 10px;
  }
  .captured .toast-text {
    flex: 1;
  }
  .vertical .captured {
    flex-direction: column;
    justify-content: center;
    padding: 10px;
    gap: 6px;
  }
  .vertical .kill .toast-text {
    writing-mode: horizontal-tb;
    white-space: normal;
  }
  /* ---- alert ---- */
  .alert {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 14px 0 20px;
  }
  .vertical .alert {
    display: grid;
    grid-template-columns: 24px 1fr;
    grid-template-rows: auto 1fr auto;
    align-items: start;
    column-gap: 10px;
    padding: 16px 16px 14px 20px;
  }
  .vertical .alert .actions {
    grid-column: 1 / -1;
    justify-content: flex-end;
  }
  .vertical .title,
  .vertical .detail {
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .stripe {
    position: absolute;
    left: 0;
    top: 16px;
    bottom: 16px;
    width: 3px;
    border-radius: 0 3px 3px 0;
  }
  .icon {
    width: 24px;
    height: 24px;
    flex: none;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-family: var(--font-display);
    font-weight: 700;
    font-size: var(--fs-title);
    color: #000;
  }
  .stripe.info,
  .icon.info {
    background: var(--info);
  }
  .stripe.warning,
  .icon.warning {
    background: var(--warn);
  }
  .stripe.critical,
  .icon.critical {
    background: var(--crit);
  }
  .icon.critical {
    animation: pulse 1.6s ease-in-out infinite;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  .title {
    font-size: var(--fs-title);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .detail {
    font-size: var(--fs-body);
    line-height: 1.35;
    color: var(--text-dim);
    margin-top: 2px;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow-wrap: anywhere;
  }
  .kill .detail {
    display: block;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .actions {
    display: flex;
    gap: 8px;
    flex: none;
  }
  .actions button {
    height: 28px;
    padding: 0 13px;
    border-radius: 14px;
    font-size: var(--fs-body);
    font-weight: 600;
    transition:
      transform 120ms,
      filter 120ms;
  }
  .actions button:hover {
    filter: brightness(0.9);
  }
  .actions button:active {
    transform: scale(0.96);
  }
  .primary {
    background: #fff;
    color: #000;
  }
  .secondary {
    background: rgba(255, 255, 255, 0.12);
  }

  .icon.critical.soft {
    animation: pulse-soft 1.6s ease-in-out infinite;
  }
  @keyframes pulse-soft {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.7;
    }
  }
  @keyframes pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.45;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .dot.crit,
    .icon.critical,
    .icon.critical.soft,
    .crosshair {
      animation: none;
    }
  }
</style>
