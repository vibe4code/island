<!-- „An Claude“ für eine Aufnahme: Claude liest Screenshot/Video-Standbilder,
     ordnet ein und schlägt vor, was damit passieren soll. Abgelegt wird nur
     per Klick. Rückfragen gehen in dieselbe Claude-Sitzung. -->
<script lang="ts">
  import { onDestroy } from "svelte";
  import { app, call, typing } from "./store.svelte";
  import { daily } from "./daily.svelte";
  import ClaudeMark from "./ClaudeMark.svelte";
  import { t } from "./i18n.svelte";

  let { onClose, onToast }: { onClose: () => void; onToast: (text: string, ok: boolean) => void } = $props();
  let question = $state("");
  let working = $state("");

  const a = $derived(daily.analysis);
  const d = $derived(a?.data ?? null);
  const name = $derived(a ? a.path.split(/[\\/]/).pop() : "");
  const ART = $derived<Record<string, string>>({
    beleg: t("Beleg", "Receipt"),
    termin: t("Termin", "Appointment"),
    fehler: t("Fehler", "Error"),
    notiz: t("Notiz", "Note"),
    code: "Code",
    chat: "Chat",
    dokument: t("Dokument", "Document"),
    sonstiges: t("Sonstiges", "Other"),
  });
  const MANDANT = $derived<Record<string, string>>({ ug: t("Firma", "Business"), privat: t("Privat", "Personal"), unklar: "" });
  /** Firmen-Dinge (Board, Tag „Firma“) nur mit erreichbarer Zentrale. */
  const firma = $derived(app.zentrale?.available === true);
  const boardOk = $derived(firma && d != null && !d.sensibel && d.mandant !== "privat");
  /** Only one filled button: the most useful action. */
  const primary = $derived(d?.beleg ? "beleg" : d?.erinnerung ? "erinnerung" : "");
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(copiedTimer));

  function copyText(e: MouseEvent) {
    e.stopPropagation();
    if (!d || !a) return;
    const parts = [d.titel, d.zusammenfassung, ...(d.felder ?? []).map((f) => `${f.name}: ${f.wert}`)];
    for (const c of a.chat) if (c.ok && c.a) parts.push(`${c.q}\n${c.a}`);
    call("clip_set_text", { text: parts.filter(Boolean).join("\n") });
    copied = true;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = false), 1200);
  }

  async function apply(e: MouseEvent, action: string) {
    e.stopPropagation();
    if (!a || !d || working) return;
    working = action;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const r = await invoke<{ text: string; path: string | null }>("capture_apply", { path: a.path, action, data: d });
      if (daily.analysis) {
        daily.analysis = {
          ...daily.analysis,
          path: r.path ?? daily.analysis.path,
          done: [...daily.analysis.done, action],
        };
      }
      onToast(r.text, true);
    } catch (err) {
      onToast(String(err), false);
    } finally {
      working = "";
    }
  }

  async function ask(e: SubmitEvent) {
    e.preventDefault();
    const q = question.trim();
    if (!q || !a || a.busy) return;
    daily.analysis = { ...a, busy: true, chat: [...a.chat, { q, a: null, ok: true }] };
    question = "";
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("capture_ask", { question: q });
    } catch (err) {
      const cur = daily.analysis;
      if (cur) {
        const chat = [...cur.chat];
        chat[chat.length - 1] = { q, a: String(err), ok: false };
        daily.analysis = { ...cur, busy: false, chat };
      }
    }
  }

  function retry(e: MouseEvent) {
    e.stopPropagation();
    if (a) daily.analyze({ path: a.path, kind: a.kind });
  }
  const done = (k: string) => a?.done.includes(k) ?? false;
</script>

{#if a}
  <div class="cpanel">
    <div class="head">
      <ClaudeMark size={14} />
      <span class="title">{d ? d.titel : a.busy ? (a.kind === "video" ? t("Claude schaut sich das Video an", "Claude is looking at the video") : t("Claude schaut sich das Bild an", "Claude is looking at the image")) : t("Auswertung", "Analysis")}</span>
      {#if d}
        <span class="tag">{ART[d.art] ?? d.art}</span>
        {#if MANDANT[d.mandant] && (d.mandant !== "ug" || firma)}<span class="tag">{MANDANT[d.mandant]}</span>{/if}
        {#if d.sensibel}<span class="tag warn" title={t("Enthält sensible Daten – bleibt lokal", "Contains sensitive data – stays local")}>{t("sensibel", "sensitive")}</span>{/if}
      {/if}
      <button class="iconbtn" aria-label={t("Schließen", "Close")} title={t("Schließen", "Close")} onclick={(e) => (e.stopPropagation(), onClose())}>×</button>
    </div>

    <div class="ansbox">
      <div class="body scrollfade" class:pad={!!d}>
        {#if a.error}
          <div class="err">{a.error}</div>
          <button class="btn sm" onclick={retry}>{t("Nochmal", "Retry")}</button>
        {:else if !d}
          <div class="wait"><span class="dim name">{name}</span><span class="dots"><span></span><span></span><span></span></span></div>
        {:else}
          <p class="sum">{d.zusammenfassung}</p>
          {#if d.felder?.length}
            <div class="felder">
              {#each d.felder as f (f.name)}
                <span class="k">{f.name}</span><span class="v">{f.wert}</span>
              {/each}
            </div>
          {/if}
          {#each a.chat as c, i (i)}
            <div class="q">{c.q}</div>
            {#if c.a == null}
              <span class="dots"><span></span><span></span><span></span></span>
            {:else}
              <div class="ans" class:err={!c.ok}>{c.a}</div>
            {/if}
          {/each}
        {/if}
      </div>
      {#if d}
        <button class="iconbtn copy" aria-label={t("Kopieren", "Copy")} title={t("Kopieren", "Copy")} onclick={copyText}>
          {#if copied}✓{:else}<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.8" /><path d="M10.5 3.5v-.2a1.8 1.8 0 0 0-1.8-1.8H4.3a1.8 1.8 0 0 0-1.8 1.8v4.4a1.8 1.8 0 0 0 1.8 1.8h.2" /></svg>{/if}
        </button>
      {/if}
    </div>

    {#if d}
      <div class="foot">
        {#if d.beleg}
          <button class="btn sm" class:primary={primary === "beleg"} disabled={done("beleg") || !!working} onclick={(e) => apply(e, "beleg")}>
            {done("beleg") ? t("✓ Abgelegt", "✓ Filed") : t("Als Beleg ablegen", "File as receipt")}
          </button>
        {/if}
        {#if d.erinnerung}
          <button class="btn sm" class:primary={primary === "erinnerung"} disabled={done("erinnerung") || !!working} title={d.erinnerung} onclick={(e) => apply(e, "erinnerung")}>
            {done("erinnerung") ? t("✓ Erinnerung", "✓ Reminder") : t("Erinnern", "Remind me")}
          </button>
        {/if}
        {#if boardOk}
          <button class="btn sm" disabled={done("board") || !!working} onclick={(e) => apply(e, "board")}>
            {done("board") ? t("✓ Im Board", "✓ On board") : t("Ins Board", "To board")}
          </button>
        {/if}
        <button class="btn sm" disabled={done("umbenennen") || !!working} title={d.dateiname} onclick={(e) => apply(e, "umbenennen")}>
          {done("umbenennen") ? t("✓ Umbenannt", "✓ Renamed") : t("Umbenennen", "Rename")}
        </button>
        <button class="btn sm" onclick={(e) => (e.stopPropagation(), call("file_reveal", { path: a.path }))}>{t("Ordner", "Folder")}</button>
      </div>
      <form class="ask" onsubmit={ask}>
        <input use:typing bind:value={question} placeholder={a.busy ? t("Claude antwortet …", "Claude is answering …") : t("Frage dazu …", "Ask about it …")} disabled={a.busy} spellcheck="false" />
      </form>
    {/if}
  </div>
{/if}

<style>
  .cpanel {
    display: flex;
    flex-direction: column;
    gap: 7px;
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
  .tag.warn {
    background: rgba(255, 159, 10, 0.2);
    color: var(--warn);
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
    background: rgba(255, 255, 255, 0.04);
    border-radius: 10px;
    padding: 7px 10px;
    user-select: text;
    cursor: text;
  }
  .body.pad {
    padding-right: 34px;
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
  .sum {
    margin: 0 0 4px;
    white-space: pre-wrap;
  }
  .felder {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 1px 10px;
    font-size: var(--fs-small, 12px);
  }
  .k {
    color: var(--text-dim);
  }
  .v {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .q {
    margin-top: 8px;
    font-weight: 600;
    color: #e8a088;
  }
  .ans {
    white-space: pre-wrap;
  }
  .err {
    color: var(--crit);
    margin-bottom: 6px;
  }
  .dim {
    color: var(--text-dim);
    font-size: var(--fs-small, 12px);
  }
  .wait {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dots {
    display: inline-flex;
    gap: 5px;
    flex: none;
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
  .foot {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    align-items: center;
    flex: none;
  }
  .ask {
    flex: none;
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
  input:disabled {
    opacity: 0.5;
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
