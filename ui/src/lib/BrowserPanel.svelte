<!-- Browser-Assistent: Claude arbeitet über die Chrome-Erweiterung in einem
     eigenen Tab – ausfüllen, zusammenfassen, Fragen, beliebige Aufgaben.
     Abgeschickt wird nur nach „Absenden lassen“. -->
<script lang="ts">
  import { onDestroy } from "svelte";
  import { call, typing } from "./store.svelte";
  import { daily } from "./daily.svelte";
  import ClaudeMark from "./ClaudeMark.svelte";
  import { t } from "./i18n.svelte";

  let { onClose }: { onClose: () => void } = $props();
  let task = $state("");

  const b = $derived(daily.browser);
  const host = $derived.by(() => {
    const u = b?.tab?.url;
    if (!u) return null;
    try {
      return new URL(u).host;
    } catch {
      return u;
    }
  });
  /** Claude stopped before a final click and names it. */
  const offersSubmit = $derived(!!b?.answer?.ok && /absenden|abschicken|senden|bestätigen|klicken soll|\b(submit|send|confirm)\b|should click/i.test(b.answer.text));
  /** Markdown light: drop ** and leading "- ". */
  const plain = (s: string) => s.replace(/\*\*/g, "").replace(/^\s*[-*]\s+/gm, "• ");

  async function run(action: string, followUp = false) {
    const cur = daily.browser;
    if (!cur || cur.busy) return;
    const custom = task.trim();
    if (action === "aufgabe" && !custom) return;
    daily.browser = { ...cur, busy: true, steps: [], answer: null };
    task = "";
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("browser_run", { action, custom, url: cur.tab?.url ?? null, followUp });
    } catch (err) {
      if (daily.browser) daily.browser = { ...daily.browser, busy: false, answer: { ok: false, text: String(err) } };
    }
  }
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(copiedTimer));
  function copy(e: MouseEvent) {
    e.stopPropagation();
    if (!b?.answer?.ok) return;
    call("clip_set_text", { text: plain(b.answer.text) });
    copied = true;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = false), 1200);
  }
  async function stop(e: MouseEvent) {
    e.stopPropagation();
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("browser_stop");
  }
  function submit(e: SubmitEvent) {
    e.preventDefault();
    // After an answer, typed text continues the same session.
    run("aufgabe", !!b?.answer?.ok);
  }
</script>

{#if b}
  <div class="cpanel">
    <div class="head">
      <ClaudeMark size={14} />
      <span class="title">{b.tab?.title || t("Browser-Assistent", "Browser assistant")}</span>
      {#if host}<span class="tag host" title={b.tab?.url ?? ""}>{host}</span>{/if}
      <button class="iconbtn" aria-label={t("Schließen", "Close")} title={t("Schließen", "Close")} onclick={(e) => (e.stopPropagation(), onClose())}>×</button>
    </div>

    {#if b.busy}
      <div class="ansbox">
        <div class="body scrollfade">
          {#each b.steps as s, i (i)}
            <div class="step" class:now={i === b.steps.length - 1}>{s}</div>
          {:else}
            <div class="step now">{t("Claude startet in Chrome …", "Claude is starting in Chrome …")}</div>
          {/each}
        </div>
      </div>
      <div class="foot"><span class="dots"><span></span><span></span><span></span></span><span class="grow"></span><button class="btn sm" onclick={stop}>{t("Stopp", "Stop")}</button></div>
    {:else}
      {#if b.answer}
        <div class="ansbox">
          <div class="body answer scrollfade" class:err={!b.answer.ok}>{plain(b.answer.text)}</div>
          {#if b.answer.ok}
            <button class="iconbtn copy" aria-label={t("Kopieren", "Copy")} title={t("Kopieren", "Copy")} onclick={copy}>
              {#if copied}✓{:else}<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.8" /><path d="M10.5 3.5v-.2a1.8 1.8 0 0 0-1.8-1.8H4.3a1.8 1.8 0 0 0-1.8 1.8v4.4a1.8 1.8 0 0 0 1.8 1.8h.2" /></svg>{/if}
            </button>
          {/if}
        </div>
      {:else if !b.tab?.url}
        <div class="hint">{t("Keine Browserseite erkannt – sag Claude, welche Seite (z. B. „Öffne dhl.de und verfolge 1234“).", "No browser page detected – tell Claude which page (e.g. “Open dhl.de and track 1234”).")}</div>
      {:else}
        <div class="hint">{t("Claude öffnet die Seite in einem eigenen Chrome-Tab (deine Anmeldungen gelten). Passwörter und Zahlungsdaten trägt es nie ein, abgeschickt wird erst auf deinen Klick.", "Claude opens the page in its own Chrome tab (your sign-ins apply). It never enters passwords or payment details, and nothing is submitted until you click.")}</div>
      {/if}
      <div class="foot">
        {#if offersSubmit}
          <button class="btn sm primary" onclick={(e) => (e.stopPropagation(), run("absenden", true))}>{t("Absenden lassen", "Let it submit")}</button>
        {/if}
        {#if b.tab?.url && !b.answer}
          <button class="btn sm" onclick={(e) => (e.stopPropagation(), run("ausfuellen"))}>{t("Ausfüllen", "Fill in")}</button>
          <button class="btn sm" onclick={(e) => (e.stopPropagation(), run("zusammenfassen"))}>{t("Zusammenfassen", "Summarize")}</button>
        {/if}
        <form class="ask" onsubmit={submit}>
          <input use:typing bind:value={task} spellcheck="false"
            placeholder={b.answer ? t("Weiter …", "Follow up …") : t("Was soll Claude hier tun?", "What should Claude do here?")} />
        </form>
      </div>
    {/if}
  </div>
{/if}

<style>
  .cpanel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    height: 100%;
    min-height: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    flex: none;
  }
  .title {
    flex: 1;
    min-width: 0;
    font-weight: 600;
    font-size: var(--fs-body, 13px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tag {
    flex: none;
    font-size: var(--fs-caption, 11px);
    font-weight: 600;
    padding: 2px 7px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.1);
    color: var(--text-dim);
  }
  .host {
    flex: 0 1 auto;
    max-width: 40%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ansbox {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    font-size: var(--fs-body, 13px);
    line-height: 1.45;
    white-space: pre-wrap;
    background: rgba(255, 255, 255, 0.04);
    border-radius: 10px;
    padding: 8px 10px;
    user-select: text;
    cursor: text;
  }
  .body.answer {
    padding-right: 34px;
  }
  .body.err {
    color: var(--crit);
  }
  .copy {
    position: absolute;
    top: 5px;
    right: 5px;
  }
  .copy svg {
    width: 13px;
    height: 13px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
  }
  .hint {
    font-size: var(--fs-small, 12px);
    line-height: 1.4;
    color: var(--text-dim);
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .step {
    color: var(--text-dim);
    font-size: var(--fs-small, 12px);
  }
  .step.now {
    color: var(--text);
  }
  .step.now::before {
    content: "› ";
    color: #d97757;
  }
  .foot {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    align-items: center;
    flex: none;
  }
  .grow {
    flex: 1;
  }
  .ask {
    flex: 1;
    min-width: 140px;
    display: flex;
  }
  input {
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    height: 26px;
    border-radius: 13px;
    border: 1px solid var(--edge);
    background: rgba(255, 255, 255, 0.06);
    color: var(--text);
    padding: 0 10px;
    font: inherit;
    font-size: var(--fs-small, 12px);
    outline: none;
  }
  input:focus {
    border-color: rgba(217, 119, 87, 0.55);
  }
  .dots {
    display: inline-flex;
    gap: 5px;
    padding-left: 4px;
  }
  .dots span {
    width: 6px;
    height: 6px;
    border-radius: 3px;
    background: #d97757;
    animation: blink 1.2s ease-in-out infinite;
  }
  .dots span:nth-child(2) {
    animation-delay: 0.2s;
  }
  .dots span:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes blink {
    50% {
      opacity: 0.25;
    }
  }

  /* Fallbacks for the global button classes (zero specificity: app.css wins). */
  :global(:where(.cpanel) :where(.btn)) {
    height: 26px;
    padding: 0 11px;
    border-radius: 13px;
    background: rgba(255, 255, 255, 0.1);
    color: var(--text);
    font-size: var(--fs-small, 12px);
    font-weight: 600;
    flex: none;
    white-space: nowrap;
  }
  :global(:where(.cpanel) :where(.btn:hover:not(:disabled))) {
    background: rgba(255, 255, 255, 0.18);
  }
  :global(:where(.cpanel) :where(.btn:disabled)) {
    opacity: 0.45;
  }
  :global(:where(.cpanel) :where(.btn.sm)) {
    height: 24px;
    padding: 0 10px;
    border-radius: 12px;
  }
  :global(:where(.cpanel) :where(.btn.primary)) {
    background: #fff;
    color: #000;
  }
  :global(:where(.cpanel) :where(.btn.claude)) {
    background: #d97757;
    color: #fff;
  }
  :global(:where(.cpanel) :where(.iconbtn)) {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 12px;
    background: transparent;
    color: var(--text-dim);
    flex: none;
  }
  :global(:where(.cpanel) :where(.iconbtn:hover)) {
    background: rgba(255, 255, 255, 0.14);
    color: var(--text);
  }
</style>
