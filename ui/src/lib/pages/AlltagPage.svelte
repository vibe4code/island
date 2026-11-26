<!-- Alltag: Notiz, Erinnerungen, Termine, Wetter, Strom, Bildschirmzeit.
     Three columns (horizontal) or one (vertical). -->
<script lang="ts">
  import { onMount } from "svelte";
  import { call, typing } from "../store.svelte";
  import { daily } from "../daily.svelte";
  import { clock, dur, eur, join, until } from "../format";
  import { t } from "../i18n.svelte";

  let { vertical, now }: { vertical: boolean; now: number } = $props();

  // --- note (saved shortly after typing stops) ---
  let note = $state("");
  let noteTimer: ReturnType<typeof setTimeout> | undefined;
  function onNote() {
    clearTimeout(noteTimer);
    noteTimer = setTimeout(() => call("note_set", { text: note }), 600);
  }

  // --- reminders ---
  let remInput = $state("");
  let remMsg = $state<{ ok: boolean; text: string } | null>(null);
  async function addReminder(e: Event) {
    e.preventDefault();
    if (!remInput.trim()) return;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      remMsg = { ok: true, text: await invoke<string>("reminder_add", { text: remInput }) };
      remInput = "";
    } catch (err) {
      remMsg = { ok: false, text: String(err) };
    }
  }

  onMount(() => {
    call<string>("note_get", {}).then((n) => (note = n ?? t("Einkaufen: Kaffee, Hafermilch", "Shopping: coffee, oat milk")));
    daily.poll();
    const iv = setInterval(() => daily.poll(), 30_000);
    return () => clearInterval(iv);
  });

  const W = $derived(daily.weather);
  const E = $derived(daily.energy);
  const S = $derived(daily.screen);
  const weekMax = $derived(Math.max(1, ...(S?.week ?? []).map((w) => w[1])));
  const DAYS = $derived(
    t("So Mo Di Mi Do Fr Sa", "Su Mo Tu We Th Fr Sa").split(" "),
  );
  const dayName = (d: string) => DAYS[new Date(`${d}T12:00:00`).getDay()] ?? "";
  const deDate = (d: string) => {
    const [y, m, day] = d.split("-");
    return t(d.split("-").reverse().join("."), day ? `${m}/${day}/${y}` : d);
  };
  const todayIso = $derived.by(() => {
    const n = new Date(now);
    return `${n.getFullYear()}-${String(n.getMonth() + 1).padStart(2, "0")}-${String(n.getDate()).padStart(2, "0")}`;
  });
  function goSettings(e: MouseEvent) {
    e.stopPropagation();
    window.dispatchEvent(new CustomEvent("island:page", { detail: "settings" }));
  }
  const ICON: Record<string, string> = {
    sun: "M8 4.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7zM8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15M3 3l1 1M12 12l1 1M3 13l1-1M12 4l1-1",
    partly: "M5.5 4a2.5 2.5 0 0 1 4.6 1.3M4 12.5h7.5a2.5 2.5 0 0 0 0-5 3.5 3.5 0 0 0-6.8 1A2 2 0 0 0 4 12.5z",
    cloud: "M4 12.5h8a3 3 0 0 0 .3-6 4 4 0 0 0-7.7 1.2A2.5 2.5 0 0 0 4 12.5z",
    rain: "M4 10h8a3 3 0 0 0 .3-6 4 4 0 0 0-7.7 1.2A2.5 2.5 0 0 0 4 10zM5 12l-1 2M8 12l-1 2M11 12l-1 2",
    drizzle: "M4 10h8a3 3 0 0 0 .3-6 4 4 0 0 0-7.7 1.2A2.5 2.5 0 0 0 4 10zM6 12.5v1M10 12.5v1",
    snow: "M4 10h8a3 3 0 0 0 .3-6 4 4 0 0 0-7.7 1.2A2.5 2.5 0 0 0 4 10zM6 12.5h.01M10 12.5h.01M8 14h.01",
    storm: "M4 10h8a3 3 0 0 0 .3-6 4 4 0 0 0-7.7 1.2A2.5 2.5 0 0 0 4 10zM8.5 10.5 7 13h2l-1.5 2.5",
    fog: "M3 6h10M2 9h12M4 12h8",
  };
</script>

<div class="alltag" class:vertical class:scrollfade={vertical}>
  <!-- column 1 -->
  <div class="col" class:scrollfade={!vertical}>
    <section>
      <header class="sec-head">{t("Notiz", "Note")}</header>
      <textarea class="field" use:typing bind:value={note} oninput={onNote} spellcheck="false" placeholder={t("Schnell was aufschreiben …", "Jot something down …")} aria-label={t("Notiz", "Note")}></textarea>
    </section>
    <section>
      <header class="sec-head">{t("Erinnerungen", "Reminders")}</header>
      <form onsubmit={addReminder}>
        <input class="field" use:typing bind:value={remInput} placeholder={t("in 20 min Pizza · um 14:30 Anruf", "in 20 min pizza · 14:30 call")} spellcheck="false" aria-label={t("Neue Erinnerung", "New reminder")} />
      </form>
      {#if remMsg}<div class="msg" class:err={!remMsg.ok}>{remMsg.text}</div>{/if}
      {#each daily.reminders.slice(0, 4) as r (r.id)}
        <div class="row">
          <span class="time">{clock(r.due_ms)}</span>
          <span class="txt">{r.text}</span>
          <button class="iconbtn x" aria-label={t("Erinnerung löschen", "Delete reminder")} title={t("Löschen", "Delete")} onclick={(e) => (e.stopPropagation(), call("reminder_remove", { id: r.id }))}>×</button>
        </div>
      {/each}
    </section>
  </div>

  <!-- column 2 -->
  <div class="col" class:scrollfade={!vertical}>
    <section>
      <header class="sec-head">{t("Termine", "Events")}</header>
      {#each daily.events.slice(0, 3) as ev (ev.start_ms + ev.title)}
        <div class="row">
          <span class="time">{ev.all_day ? t("ganztags", "all day") : clock(ev.start_ms)}</span>
          <span class="txt" title={ev.location}>{ev.title}</span>
          {#if ev.join_url}
            <button class="btn sm" onclick={(e) => (e.stopPropagation(), call("open_url", { url: ev.join_url }))}>{t("Beitreten", "Join")}</button>
          {:else if !ev.all_day}
            <span class="dim small num">{until(ev.start_ms, now)}</span>
          {/if}
        </div>
      {:else}
        {#if daily.settings.kalender_ics}
          <div class="dim small">{t("Nichts in den nächsten 2 Tagen", "Nothing in the next 2 days")}</div>
        {:else}
          <button class="btn sm cta" onclick={goSettings}>{t("Kalender verbinden", "Connect calendar")}</button>
        {/if}
      {/each}
    </section>
    <section>
      <header class="sec-head">{t("Wetter", "Weather")}</header>
      {#if W}
        <div class="weather">
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d={ICON[W.icon] ?? ICON.cloud} /></svg>
          <div class="wt">
            <div class="wline"><span class="big">{Math.round(W.temp_c)}°</span><span class="dim cond">{W.text}</span></div>
            <div class="dim small">{join(W.place, `${Math.round(W.today_min)}° / ${Math.round(W.today_max)}°`, `Wind ${Math.round(W.wind_kmh)} km/h`)}</div>
            {#if W.rain_in_min != null}<div class="rain">{t(`Regen in ~${W.rain_in_min} min`, `Rain in ~${W.rain_in_min} min`)}</div>{/if}
          </div>
        </div>
      {:else if daily.settings.wetter_ort}
        <div class="dim small">{t("lädt …", "loading …")}</div>
      {:else}
        <button class="btn sm cta" onclick={goSettings}>{t("Ort festlegen", "Set location")}</button>
      {/if}
    </section>
  </div>

  <!-- column 3 -->
  <div class="col" class:scrollfade={!vertical}>
    <section>
      <header class="sec-head">{t("Strom heute", "Power today")}</header>
      {#if E}
        <div class="power" title="{E.price_cent} ct/kWh">
          <span class="big">{eur(E.today_eur)}</span>
          <span class="dim small num">{Math.round(E.watts)} W</span>
        </div>
        <div class="dim small" title="{E.price_cent} ct/kWh">{join(t(`Monat ${eur(E.month_eur)}`, `Month ${eur(E.month_eur)}`), E.game_eur > 0.005 && t(`Spiele ${eur(E.game_eur)}`, `Games ${eur(E.game_eur)}`))}</div>
      {:else}
        <div class="dim small">{t("Sammelt Daten …", "Collecting data …")}</div>
      {/if}
    </section>
    <section>
      <header class="sec-head">{join(t("Bildschirmzeit", "Screen time"), S && dur(S.today_total))}</header>
      {#if S}
        {#each S.today.slice(0, vertical ? 5 : 2) as [name, secs] (name)}
          <div class="row"><span class="txt">{name}</span><span class="dim small num">{dur(secs)}</span></div>
        {/each}
        <div class="bars" title={t("Letzte 7 Tage", "Last 7 days")}>
          {#each S.week as [d, secs] (d)}
            <div class="bar" class:today={d === todayIso} title="{deDate(d)}: {dur(secs)}">
              <span class="fill"><span style:height="{Math.max(6, (secs / weekMax) * 100)}%"></span></span>
              <span class="day">{dayName(d)}</span>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  </div>
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .alltag {
    display: grid;
    grid-template-columns: minmax(0, 1.05fr) minmax(0, 1.15fr) minmax(0, 0.95fr);
    gap: 16px;
    height: 100%;
    min-height: 0;
  }
  .alltag.vertical {
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    gap: 10px;
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    min-height: 0;
  }
  .vertical .col {
    min-height: auto;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    flex: none;
  }
  .sec-head {
    flex: none;
  }
  .field {
    width: 100%;
    outline: none;
    border: 1px solid transparent;
  }
  .field:focus {
    border-color: rgba(255, 255, 255, 0.3);
  }
  textarea.field {
    height: 46px;
    resize: none;
    padding: 6px 8px;
    display: block;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: var(--fs-body, 12px);
    min-height: 22px;
    min-width: 0;
  }
  .time {
    font-variant-numeric: tabular-nums;
    color: var(--text-dim);
    flex: none;
  }
  .txt {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dim {
    color: var(--text-dim);
  }
  .small {
    font-size: var(--fs-small, 11px);
  }
  .num {
    font-variant-numeric: tabular-nums;
    flex: none;
  }
  .msg {
    font-size: var(--fs-small, 11px);
    color: var(--ok);
  }
  .msg.err {
    color: var(--warn);
  }
  .x {
    background: transparent;
    color: var(--text-dim);
    font-size: var(--fs-title, 14px);
    opacity: 0.45;
  }
  .row:hover .x,
  .x:focus-visible {
    opacity: 1;
  }
  .x:hover:not(:disabled) {
    background: var(--crit);
    color: #fff;
  }
  .cta {
    align-self: flex-start;
  }
  .big {
    font-family: var(--font-display);
    font-size: var(--fs-big, 22px);
    font-weight: 600;
    line-height: 1.1;
    font-variant-numeric: tabular-nums;
  }
  .power {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
  }
  .weather {
    display: flex;
    gap: 10px;
    align-items: center;
    min-width: 0;
  }
  .wt {
    min-width: 0;
  }
  .wt .small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .wline {
    display: flex;
    align-items: baseline;
    gap: 6px;
    min-width: 0;
  }
  .weather svg {
    width: 30px;
    height: 30px;
    flex: none;
    fill: none;
    stroke: var(--text);
    stroke-width: 1.2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .cond {
    font-size: var(--fs-body, 12px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rain {
    font-size: var(--fs-small, 11px);
    color: var(--info);
    font-weight: 600;
  }
  .bars {
    display: flex;
    gap: 4px;
    margin-top: 4px;
  }
  .bar {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 2px;
    min-width: 0;
  }
  .fill {
    height: 18px;
    display: flex;
    align-items: flex-end;
  }
  .fill span {
    width: 100%;
    background: rgba(255, 255, 255, 0.18);
    border-radius: 3px 3px 1px 1px;
  }
  .bar.today .fill span {
    background: var(--info);
  }
  .day {
    font-size: var(--fs-caption, 10px);
    color: var(--text-dim);
    text-align: center;
  }
  .bar.today .day {
    color: var(--text);
    font-weight: 700;
  }
</style>
