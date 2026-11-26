<!-- Claude in der Insel: a running Claude Code session like the CLI.
     You can keep typing while Claude works (messages queue up), see when it
     thinks and every step it takes. daily.claudeText != "" = text grabbed
     with the hotkey: actions on it go into the same chat. -->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import { call, typing } from "./store.svelte";
  import { daily } from "./daily.svelte";
  import ClaudeMark from "./ClaudeMark.svelte";
  import { t } from "./i18n.svelte";

  let { onClose }: { onClose: () => void } = $props();
  let draft = $state("");
  let input = $state<HTMLTextAreaElement | null>(null);
  let log = $state<HTMLDivElement | null>(null);
  let copied = $state<number | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  /** Grabbed text not yet used in a message. */
  let quote = $state(daily.claudeText || "");
  const full = $derived(!!daily.settings?.claude_volle_rechte);

  // Ids go to Rust unchanged; labels follow the UI language.
  const ACTIONS = $derived<[string, string][]>([
    ["erklaeren", t("Erklären", "Explain")],
    ["uebersetzen", t("Übersetzen", "Translate")],
    ["umformulieren", t("Umformulieren", "Rephrase")],
    ["zusammenfassen", t("Zusammenfassen", "Summarize")],
    ["korrigieren", t("Korrigieren", "Proofread")],
  ]);

  const short = (q: string) => (q.length > 160 ? q.slice(0, 160) + " …" : q);

  async function send(action?: string, label?: string) {
    const text = draft.trim();
    if (!action && !text) return;
    const q = quote;
    const shown = q
      ? t(`${label ?? text}: „${short(q)}“`, `${label ?? text}: “${short(q)}”`)
      : text;
    daily.chat.push({ role: "user", text: shown });
    draft = "";
    quote = "";
    daily.chatBusy = true;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("claudechat_send", { text: action ? "" : text, quote: q || null, action: action ?? (q ? "frage" : null) });
    } catch (err) {
      daily.chatBusy = false;
      daily.chat.push({ role: "error", text: String(err) });
    }
  }

  function onKey(e: KeyboardEvent) {
    // Enter sends, Shift+Enter = new line (like the CLI).
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }

  async function stop(e: MouseEvent) {
    e.stopPropagation();
    await call("claudechat_stop", {});
  }

  async function fresh(e: MouseEvent) {
    e.stopPropagation();
    await call("claudechat_reset", {});
    daily.chat = [];
    daily.chatCur = null;
    daily.chatBusy = false;
    input?.focus({ preventScroll: true });
  }

  async function toggleRights(e: MouseEvent) {
    e.stopPropagation();
    await daily.setSetting("claude_volle_rechte", !full);
  }

  function answerText(i: number) {
    return (daily.chat[i].parts ?? [])
      .filter((p) => p.k === "text")
      .map((p) => (p.k === "text" ? p.text : ""))
      .join("\n\n")
      .trim();
  }
  function copy(e: MouseEvent, i: number) {
    e.stopPropagation();
    call("clip_set_text", { text: answerText(i) });
    copied = i;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = null), 1200);
  }

  // Follow the stream unless the user scrolled up.
  let pinned = true;
  function onScroll() {
    if (log) pinned = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  }
  $effect(() => {
    // Track content changes.
    JSON.stringify(daily.chat);
    if (pinned) tick().then(() => log?.scrollTo({ top: log.scrollHeight }));
  });

  onMount(() => {
    call("set_input_focus", { on: true }).then(() => input?.focus({ preventScroll: true }));
    return () => clearTimeout(copiedTimer);
  });

  /** Last part of the running turn is a thinking block → show "denkt nach". */
  function thinkingNow(i: number, j: number) {
    const parts = daily.chat[i].parts ?? [];
    return daily.chatBusy && i === daily.chat.length - 1 && j === parts.length - 1;
  }
</script>

<div class="cpanel">
  <div class="head">
    <ClaudeMark size={14} />
    <span class="title">Claude</span>
    {#if daily.chatModel}<span class="model">{daily.chatModel.replace(/^claude-/, "")}</span>{/if}
    <span class="grow"></span>
    <button class="rights" class:on={full} onclick={toggleRights}
      title={full
        ? t("Claude darf ohne Rückfrage Befehle ausführen, Dateien ändern und Apps bedienen. Klicken zum Abschalten.", "Claude may run commands, change files and use apps without asking. Click to turn off.")
        : t("Nur lesen und antworten. Klicken: Claude darf ohne Rückfrage handeln (wie --dangerously-skip-permissions).", "Read and answer only. Click: Claude may act without asking (like --dangerously-skip-permissions).")}>
      {full ? t("Volle Rechte", "Full access") : t("Nur lesen", "Read only")}
    </button>
    {#if daily.chat.length}
      <button class="iconbtn" aria-label={t("Neuer Chat", "New chat")} title={t("Neuer Chat", "New chat")} onclick={fresh}>
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
      </button>
    {/if}
    <button class="iconbtn" aria-label={t("Schließen", "Close")} title={t("Schließen (Chat bleibt)", "Close (chat stays)")} onclick={(e) => (e.stopPropagation(), onClose())}>×</button>
  </div>

  <div class="log scrollfade" bind:this={log} onscroll={onScroll}>
    {#each daily.chat as m, i (i)}
      {#if m.role === "user"}
        <div class="msg user">{m.text}</div>
      {:else if m.role === "error"}
        <div class="msg err">{m.text}</div>
      {:else}
        <div class="msg claude">
          {#each m.parts ?? [] as p, j (j)}
            {#if p.k === "text"}
              <div class="txt">{p.text}</div>
            {:else if p.k === "think"}
              <div class="think" class:now={thinkingNow(i, j)}>
                <span class="sym">✻</span>{thinkingNow(i, j) ? t("denkt nach …", "thinking …") : t("hat nachgedacht", "thought")}
              </div>
            {:else}
              <div class="tool {p.state}" class:sub={p.sub} title={p.label}>
                <span class="dot"></span><span class="lbl">{p.label}</span>
              </div>
            {/if}
          {/each}
          {#if !daily.chatBusy || i !== daily.chatCur}
            {#if answerText(i)}
              <button class="iconbtn copy" aria-label={t("Antwort kopieren", "Copy answer")} title={t("Antwort kopieren", "Copy answer")} onclick={(e) => copy(e, i)}>
                {#if copied === i}✓{:else}<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="8" height="8" rx="1.8" /><path d="M10.5 3.5v-.2a1.8 1.8 0 0 0-1.8-1.8H4.3a1.8 1.8 0 0 0-1.8 1.8v4.4a1.8 1.8 0 0 0 1.8 1.8h.2" /></svg>{/if}
              </button>
            {/if}
          {/if}
        </div>
      {/if}
    {:else}
      <div class="empty">
        {#if quote}
          <span class="quote" title={quote.slice(0, 400)}>{t(`„${quote}“`, `“${quote}”`)}</span>
          {t("Was soll Claude mit dem markierten Text machen?", "What should Claude do with the selected text?")}
        {:else}
          {t("Frag Claude oder gib eine Aufgabe – wie in der Kommandozeile, auch für Dateien und Apps auf diesem PC.", "Ask Claude or give it a task – like in the command line, also for files and apps on this PC.")}
          {#if !full}<br /><span class="dim">{t("„Nur lesen“: Claude ändert nichts. Für Aufgaben oben auf „Volle Rechte“ stellen.", "“Read only”: Claude changes nothing. For tasks, switch to “Full access” above.")}</span>{/if}
        {/if}
      </div>
    {/each}
    {#if daily.chatBusy && daily.chatCur == null}
      <div class="msg claude"><div class="think now"><span class="sym">✻</span>{t("startet …", "starting …")}</div></div>
    {/if}
  </div>

  {#if quote && !daily.chat.length}
    <div class="actions">
      {#each ACTIONS as [id, label] (id)}
        <button class="btn sm" onclick={(e) => (e.stopPropagation(), send(id, label))}>{label}</button>
      {/each}
    </div>
  {/if}

  <form class="ask" onsubmit={(e) => (e.preventDefault(), send())}>
    <textarea bind:this={input} use:typing bind:value={draft} rows="1" spellcheck="false" onkeydown={onKey}
      placeholder={daily.chatBusy ? t("Weiterschreiben – kommt nach dem aktuellen Schritt dran …", "Keep typing – it's sent after the current step …") : quote ? t("Eigene Frage zum Text …", "Your own question about the text …") : t("Nachricht an Claude …", "Message Claude …")}></textarea>
    {#if daily.chatBusy}
      <button type="button" class="btn sm" onclick={stop} title={t("Aktuellen Schritt abbrechen (Esc in der CLI)", "Cancel the current step (Esc in the CLI)")}>{t("Stopp", "Stop")}</button>
    {/if}
    <button type="submit" class="btn sm claude" disabled={!draft.trim()} onclick={(e) => e.stopPropagation()}>{t("Senden", "Send")}</button>
  </form>
</div>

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
    font-weight: 600;
    font-size: var(--fs-body, 13px);
  }
  .model {
    color: var(--text-dim);
    font-size: var(--fs-caption, 11px);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .grow {
    flex: 1;
  }
  .rights {
    flex: none;
    height: 22px;
    padding: 0 9px;
    border-radius: 11px;
    font-size: var(--fs-caption, 11px);
    font-weight: 600;
    background: rgba(255, 255, 255, 0.08);
    color: var(--text-dim);
    white-space: nowrap;
  }
  .rights.on {
    background: rgba(217, 119, 87, 0.22);
    color: #f0a284;
  }
  .rights:hover {
    background: rgba(255, 255, 255, 0.16);
  }
  .iconbtn svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
  }
  .log {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-right: 2px;
    user-select: text;
  }
  .msg {
    font-size: var(--fs-body, 13px);
    line-height: 1.45;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .msg.user {
    align-self: flex-end;
    max-width: 85%;
    background: rgba(255, 255, 255, 0.1);
    border-radius: 12px 12px 4px 12px;
    padding: 6px 10px;
  }
  .msg.err {
    color: var(--crit);
    font-size: var(--fs-small, 12px);
  }
  .msg.claude {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-right: 28px;
  }
  .copy {
    position: absolute;
    top: -2px;
    right: 0;
  }
  .copy svg {
    width: 13px;
    height: 13px;
    stroke-width: 1.4;
  }
  .think,
  .tool {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-small, 12px);
    color: var(--text-dim);
    min-width: 0;
  }
  .think .sym {
    color: #d97757;
  }
  .think.now .sym {
    animation: spin 2.4s linear infinite;
    display: inline-block;
  }
  .tool.sub {
    padding-left: 14px;
  }
  .tool .lbl {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .tool .dot {
    width: 6px;
    height: 6px;
    border-radius: 3px;
    flex: none;
    background: rgba(255, 255, 255, 0.35);
  }
  .tool.run .dot {
    background: #d97757;
    animation: blink 1.2s ease-in-out infinite;
  }
  .tool.ok .dot {
    background: var(--ok, #4cd964);
  }
  .tool.err .dot {
    background: var(--crit);
  }
  .empty {
    margin: auto 0;
    color: var(--text-dim);
    font-size: var(--fs-small, 12px);
    line-height: 1.45;
  }
  .empty .quote {
    display: block;
    color: var(--text);
    margin-bottom: 4px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dim {
    color: var(--text-dim);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    flex: none;
  }
  .ask {
    display: flex;
    gap: 5px;
    align-items: flex-end;
    flex: none;
  }
  textarea {
    flex: 1;
    min-width: 0;
    box-sizing: border-box;
    min-height: 28px;
    max-height: 84px;
    field-sizing: content;
    resize: none;
    border-radius: 14px;
    border: 1px solid var(--edge);
    background: rgba(255, 255, 255, 0.06);
    color: var(--text);
    padding: 5px 10px;
    font: inherit;
    font-size: var(--fs-small, 12px);
    line-height: 1.4;
    outline: none;
  }
  textarea:focus {
    border-color: rgba(217, 119, 87, 0.55);
  }
  @keyframes blink {
    50% {
      opacity: 0.25;
    }
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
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
    height: 28px;
    padding: 0 11px;
    border-radius: 14px;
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
