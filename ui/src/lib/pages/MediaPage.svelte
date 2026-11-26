<!-- Media: now playing + controls (left), output device + microphone and the
     modes Fokus / Wach bleiben (right). -->
<script lang="ts">
  import { app, call } from "../store.svelte";
  import { daily } from "../daily.svelte";
  import { clock, join } from "../format";
  import { t } from "../i18n.svelte";
  import type { AwakeMode } from "../types";

  let { vertical, now }: { vertical: boolean; now: number } = $props();

  const m = $derived(app.media);
  const appName = $derived(
    (m?.app ?? "").replace(/\.exe$/i, "").split(/[!._]/).filter(Boolean).pop() ?? "",
  );
  const left = $derived(app.focusEnd ? Math.max(0, app.focusEnd - now) : 0);
  const mmss = (ms: number) => {
    const s = Math.ceil(ms / 1000);
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  };

  const act = (e: MouseEvent, a: string) => (e.stopPropagation(), call("media_control", { action: a }));
  function startFocus(e: MouseEvent, min: number) {
    e.stopPropagation();
    app.focusHeld = 0;
    app.focusEnd = Date.now() + min * 60_000;
  }
  function stopFocus(e: MouseEvent) {
    e.stopPropagation();
    app.focusEnd = null;
  }

  // --- Wach bleiben (moved here from Alltag) ---
  let procs = $state<[number, string][]>([]);
  let showProcs = $state(false);
  const awakeLabel = $derived.by(() => {
    const a = daily.awake;
    if (a.mode === "on") return t("an, bis du es ausschaltest", "on until you turn it off");
    if (a.mode === "until") return t(`an bis ${clock(a.until_ms)}`, `on until ${clock(a.until_ms)}`);
    if (a.mode === "process") {
      const p = a.name.replace(/\.exe$/i, "");
      return t(`bis ${p} fertig ist`, `until ${p} is done`);
    }
    return t("aus – Standby normal", "off – normal standby");
  });
  /** Which segment is lit. "until" ≤ 1 h left counts as "1 h". */
  const awakeSeg = $derived.by(() => {
    const a = daily.awake;
    if (a.mode === "until") return a.until_ms - now <= 3600_000 ? "1h" : "3h";
    return a.mode;
  });
  function setAwake(e: MouseEvent, mode: AwakeMode) {
    e.stopPropagation();
    daily.awake = mode;
    showProcs = false;
    call("awake_set", { mode });
  }
  async function pickProcess(e: MouseEvent) {
    e.stopPropagation();
    showProcs = !showProcs;
    if (showProcs) procs = (await call<[number, string][]>("busy_processes", {})) ?? [[4711, "blender.exe"]];
  }
</script>

<div class="media" class:vertical>
  <section class="np">
    {#if m}
      {#if m.cover}
        <img src={m.cover} alt="" />
      {:else}
        <div class="cover" aria-hidden="true">
          <svg viewBox="0 0 16 16"><path d="M6 12.5V3.5l7-1.5v9" /><circle cx="4.5" cy="12.5" r="1.5" /><circle cx="11.5" cy="11" r="1.5" /></svg>
        </div>
      {/if}
      <div class="meta">
        <div class="title" title={m.title}>{m.title}</div>
        <div class="artist">{join(m.artist, appName)}</div>
        <div class="ctl">
          <button class="iconbtn" disabled={!m.can_prev} onclick={(e) => act(e, "prev")} aria-label={t("Zurück", "Previous")} title={t("Zurück", "Previous")}>
            <svg viewBox="0 0 16 16"><path d="M4 3v10M13 3L6 8l7 5z" /></svg>
          </button>
          <button class="iconbtn play" onclick={(e) => act(e, "toggle")} aria-label={m.playing ? "Pause" : t("Abspielen", "Play")} title={m.playing ? "Pause" : t("Abspielen", "Play")}>
            {#if m.playing}
              <svg viewBox="0 0 16 16"><path d="M5 3h2v10H5zM9 3h2v10H9z" /></svg>
            {:else}
              <svg viewBox="0 0 16 16"><path d="M5 3l8 5-8 5z" /></svg>
            {/if}
          </button>
          <button class="iconbtn" disabled={!m.can_next} onclick={(e) => act(e, "next")} aria-label={t("Weiter", "Next")} title={t("Weiter", "Next")}>
            <svg viewBox="0 0 16 16"><path d="M12 3v10M3 3l7 5-7 5z" /></svg>
          </button>
        </div>
      </div>
    {:else}
      <div class="cover" aria-hidden="true">
        <svg viewBox="0 0 16 16"><path d="M6 12.5V3.5l7-1.5v9" /><circle cx="4.5" cy="12.5" r="1.5" /><circle cx="11.5" cy="11" r="1.5" /></svg>
      </div>
      <div class="meta"><div class="artist">{t("Gerade läuft nichts", "Nothing playing")}</div></div>
    {/if}
  </section>

  <section class="side scrollfade">
    <header class="sec-head">{t("Ausgabe", "Output")}</header>
    {#each app.audio.outputs as d (d.id)}
      <button class="dev" class:on={d.default}
        onclick={(e) => (e.stopPropagation(), !d.default && call("audio_set_output", { id: d.id }))}>
        <span class="radio"></span><span class="dn">{d.name}</span>
      </button>
    {/each}
    {#if app.audio.mic}
      {@const muted = app.audio.mic.muted}
      <button class="dev mic" role="switch" aria-checked={!muted} title={app.audio.mic.name}
        onclick={(e) => (e.stopPropagation(), call("mic_toggle", {}))}>
        <span class="dn">{t("Mikrofon", "Microphone")}</span>
        {#if muted}<span class="stumm">{t("stumm", "muted")}</span>{/if}
        <span class="knob" class:on={!muted}></span>
      </button>
    {/if}
  </section>

  <section class="modes" class:scrollfade={showProcs}>
    <header class="sec-head">{t("Modi", "Modes")}</header>
    {#if app.focusEnd}
      <div class="mrow">
        <span class="timer">{mmss(left)}</span>
        <span class="mtxt">{join(t("Fokus – nur Kritisches", "Focus – critical only"), app.focusHeld > 0 && t(`${app.focusHeld} wartend`, `${app.focusHeld} waiting`))}</span>
        <button class="btn sm" onclick={stopFocus}>{t("Beenden", "End")}</button>
      </div>
    {:else}
      <div class="mrow">
        <span class="mlab">{t("Fokus", "Focus")}</span>
        <div class="pills">
          <button class="btn sm" onclick={(e) => startFocus(e, 25)}>25</button>
          <button class="btn sm" onclick={(e) => startFocus(e, 50)}>50</button>
          <button class="btn sm" onclick={(e) => startFocus(e, 90)}>90</button>
        </div>
      </div>
      <div class="unter">{t("Minuten · Meldungen pausieren", "Minutes · pause alerts")}</div>
    {/if}
    <div class="mrow wrap">
      <span class="mlab">{t("Wach", "Awake")}</span>
      <div class="seg" role="radiogroup" aria-label={t("Wach bleiben", "Stay awake")}>
        <button role="radio" aria-checked={awakeSeg === "off"} class:on={awakeSeg === "off"} onclick={(e) => setAwake(e, { mode: "off" })}>{t("Aus", "Off")}</button>
        <button role="radio" aria-checked={awakeSeg === "1h"} class:on={awakeSeg === "1h"} onclick={(e) => setAwake(e, { mode: "until", until_ms: Date.now() + 3600_000 })}>1 h</button>
        <button role="radio" aria-checked={awakeSeg === "3h"} class:on={awakeSeg === "3h"} onclick={(e) => setAwake(e, { mode: "until", until_ms: Date.now() + 3 * 3600_000 })}>3 h</button>
        <button role="radio" aria-checked={awakeSeg === "on"} class:on={awakeSeg === "on"} onclick={(e) => setAwake(e, { mode: "on" })}>{t("Immer", "Always")}</button>
        <button role="radio" aria-checked={awakeSeg === "process"} class:on={awakeSeg === "process"} onclick={pickProcess} title={t("Bis ein Programm fertig ist", "Until an app is done")}>{t("Bis fertig", "Until done")}</button>
      </div>
    </div>
    <div class="unter" class:active={daily.awake.mode !== "off"}>{awakeLabel}</div>
    {#if showProcs}
      <div class="procs">
        {#each procs as [pid, name] (pid)}
          <button class="btn sm" onclick={(e) => setAwake(e, { mode: "process", pid, name })}>{name.replace(/\.exe$/i, "")}</button>
        {:else}
          <span class="unter">{t("Gerade arbeitet kein Programm", "No app is busy right now")}</span>
        {/each}
      </div>
    {/if}
  </section>
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .media {
    display: grid;
    grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
    grid-template-rows: auto minmax(0, 1fr);
    grid-template-areas: "np side" "modes side";
    gap: 6px 18px;
    height: 100%;
    min-height: 0;
  }
  .media.vertical {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto auto minmax(0, 1fr);
    grid-template-areas: "np" "side" "modes";
    gap: 12px;
  }
  .np {
    grid-area: np;
  }
  .side {
    grid-area: side;
  }
  .modes {
    grid-area: modes;
  }
  section {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    gap: 2px;
  }
  .sec-head {
    flex: none;
  }
  .np {
    flex-direction: row;
    align-items: flex-start;
    gap: 12px;
    padding-top: 2px;
  }
  img,
  .cover {
    width: 72px;
    height: 72px;
    border-radius: 12px;
    object-fit: cover;
    flex: none;
  }
  .cover {
    display: grid;
    place-items: center;
    background: linear-gradient(135deg, rgba(255, 255, 255, 0.12), rgba(255, 255, 255, 0.03));
  }
  .cover svg {
    width: 26px;
    height: 26px;
    opacity: 0.3;
    fill: none;
    stroke: #fff;
    stroke-width: 1.2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .meta {
    min-width: 0;
    flex: 1;
    padding-top: 2px;
  }
  .title {
    font-family: var(--font-display);
    font-size: var(--fs-title, 14px);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .artist {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ctl {
    display: flex;
    gap: 6px;
    margin-top: 10px;
  }
  .ctl .iconbtn {
    width: 30px;
    height: 30px;
  }
  .ctl .iconbtn.play {
    background: #fff;
    color: #000;
  }
  .ctl .iconbtn.play:hover:not(:disabled) {
    background: #fff;
    filter: brightness(0.88);
  }
  .ctl svg {
    width: 13px;
    height: 13px;
    fill: currentColor;
    stroke: currentColor;
    stroke-width: 1.2;
    stroke-linejoin: round;
  }
  .dev {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 24px;
    padding: 0 6px;
    border-radius: 7px;
    background: transparent;
    font-size: var(--fs-body, 12px);
    color: var(--text-dim);
    text-align: left;
    flex: none;
    min-width: 0;
  }
  .dev:hover {
    background: rgba(255, 255, 255, 0.07);
  }
  .dev.on,
  .mic {
    color: var(--text);
  }
  .dn {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .radio {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    border: 1.5px solid var(--text-dim);
    flex: none;
    box-sizing: border-box;
  }
  .dev.on .radio {
    background: var(--ok);
    border-color: var(--ok);
  }
  .mic {
    border-top: 1px solid var(--edge);
    border-radius: 0 0 7px 7px;
    margin-top: 2px;
  }
  .stumm {
    color: var(--crit);
    font-size: var(--fs-small, 11px);
    font-weight: 600;
    flex: none;
  }
  .knob {
    width: 26px;
    height: 15px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.15);
    position: relative;
    flex: none;
    transition: background 150ms;
  }
  .knob::after {
    content: "";
    position: absolute;
    top: 2px;
    left: 2px;
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: #fff;
    transition: transform 150ms;
  }
  .knob.on {
    background: var(--ok);
  }
  .knob.on::after {
    transform: translateX(11px);
  }
  .mrow {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 26px;
    min-width: 0;
    flex: none;
  }
  .mrow.wrap {
    flex-wrap: wrap;
    row-gap: 4px;
    margin-top: 4px;
  }
  .mlab {
    width: 38px;
    flex: none;
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
  }
  .vertical .mrow.wrap .mlab {
    width: 100%;
  }
  .pills {
    display: flex;
    flex-wrap: nowrap;
    gap: 6px;
  }
  .pills .btn {
    min-width: 36px;
  }
  .unter {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    flex: none;
    padding-left: 46px;
  }
  .vertical .unter {
    padding-left: 0;
  }
  .unter.active {
    color: var(--ok);
  }
  .timer {
    font-family: var(--font-display);
    font-size: var(--fs-big, 22px);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    flex: none;
  }
  .mtxt {
    flex: 1;
    min-width: 0;
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .seg {
    max-width: 100%;
  }
  .vertical .seg {
    display: flex;
    flex-wrap: wrap;
  }
  .seg > button {
    padding: 0 8px;
  }
  .procs {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding-left: 46px;
    flex: none;
  }
  .vertical .procs {
    padding-left: 0;
  }
</style>
