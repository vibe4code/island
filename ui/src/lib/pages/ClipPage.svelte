<!-- Ablage: Verlauf (Zwischenablage + Text-Werkzeuge), Regal (geparkte
     Dateien), Handy (senden per QR, empfangen wie AirDrop). -->
<script lang="ts">
  import { app, call, typing } from "../store.svelte";
  import { daily } from "../daily.svelte";
  import { ago, bytes, join } from "../format";
  import { TOOLS } from "../textTools";
  import { t, i18n } from "../i18n.svelte";
  import type { ClipItem, ShareOffer } from "../types";

  let { vertical }: { vertical: boolean } = $props();
  type Sub = "verlauf" | "regal" | "handy";
  let sub = $state<Sub>("verlauf");
  let query = $state("");
  let toolsFor = $state<number | null>(null);
  let toolMsg = $state<string | null>(null);

  const items = $derived(
    query.trim()
      ? app.clips.filter((c) => c.kind === "text" && c.preview.toLowerCase().includes(query.toLowerCase()))
      : app.clips,
  );

  async function fullText(c: ClipItem) {
    // The list only carries a preview; the full text comes from Rust.
    return (await call<string | null>("clip_text", { id: c.id })) ?? c.preview;
  }
  async function runTool(e: MouseEvent, c: ClipItem, id: string) {
    e.stopPropagation();
    const tool = TOOLS.find((x) => x.id === id)!;
    try {
      const out = tool.run(await fullText(c));
      await call("clip_set_text", { text: out });
      toolMsg = t(`${tool.label} → in der Zwischenablage`, `${tool.label} → copied to clipboard`);
    } catch (err) {
      toolMsg = (err as Error).message;
    }
    toolsFor = null;
    setTimeout(() => (toolMsg = null), 2500);
  }
  // Row feedback: "Kopiert ✓" instead of the time for 1.2 s.
  let copied = $state<number | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  function copy(c: ClipItem) {
    call("clip_copy", { id: c.id });
    copied = c.id;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = null), 1200);
  }
  /** Enter / Space on a focused row does the same as a click. */
  function onKey(e: KeyboardEvent, run: () => unknown) {
    if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
    e.preventDefault();
    e.stopPropagation();
    run();
  }
  // "Leeren" asks once more (3 s) before it deletes the whole history.
  let confirmClear = $state(false);
  let clearTimer: ReturnType<typeof setTimeout> | undefined;
  function clearAll(e: MouseEvent) {
    e.stopPropagation();
    clearTimeout(clearTimer);
    if (!confirmClear) {
      confirmClear = true;
      clearTimer = setTimeout(() => (confirmClear = false), 3000);
      return;
    }
    confirmClear = false;
    call("clip_delete", { id: null });
  }

  // --- Handy ---
  let offer = $state<ShareOffer | null>(null);
  let offerKind = $state<"send" | "receive" | null>(null);
  let shareErr = $state<string | null>(null);
  async function receive(e: MouseEvent) {
    e.stopPropagation();
    shareErr = null;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      offer = await invoke<ShareOffer>("receive_start");
      offerKind = "receive";
    } catch (err) {
      shareErr = String(err);
      if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) {
        // Browser preview: fake offer so the layout can be checked.
        const cells = Array.from({ length: 21 * 21 }, (_, i) => ((i * 7919) % 3 === 0 ? `<rect x="${i % 21}" y="${Math.floor(i / 21)}" width="1" height="1"/>` : "")).join("");
        offer = { url: "http://192.168.178.24:52814/k3Jd9sQ/", expires_s: 900, qr_svg: `<svg viewBox="-2 -2 25 25"><rect x="-2" y="-2" width="25" height="25" fill="#fff"/>${cells}</svg>` } as ShareOffer;
        offerKind = "receive";
        shareErr = null;
      }
    }
  }
  async function sendClip(e: MouseEvent, c: ClipItem) {
    e.stopPropagation();
    shareErr = null;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      offer = await invoke<ShareOffer>("share_text", { text: await fullText(c) });
      offerKind = "send";
      sub = "handy";
    } catch (err) {
      shareErr = String(err);
    }
  }
  async function sendFile(e: MouseEvent, path: string) {
    e.stopPropagation();
    shareErr = null;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      offer = await invoke<ShareOffer>("share_file", { path });
      offerKind = "send";
      sub = "handy";
    } catch (err) {
      shareErr = String(err);
    }
  }
  function stopShare(e: MouseEvent) {
    e.stopPropagation();
    call(offerKind === "receive" ? "receive_stop" : "share_stop", {});
    offer = null;
    offerKind = null;
  }
  async function shelfMove(e: MouseEvent, target: string) {
    e.stopPropagation();
    const r = await call<typeof daily.shelf>("shelf_move", { target });
    if (r) daily.shelf = r;
  }
  async function shelfRemove(e: MouseEvent, path: string | null) {
    e.stopPropagation();
    daily.shelf = (await call<typeof daily.shelf>("shelf_remove", { path })) ?? daily.shelf.filter((x) => path && x.path !== path);
  }
</script>

<div class="clip" class:vertical>
  <div class="top">
    <div class="seg" role="tablist">
      <button role="tab" aria-selected={sub === "verlauf"} class:on={sub === "verlauf"} onclick={(e) => (e.stopPropagation(), (sub = "verlauf"))}>{t("Verlauf", "History")}</button>
      <button role="tab" aria-selected={sub === "regal"} class:on={sub === "regal"} onclick={(e) => (e.stopPropagation(), (sub = "regal"))}>
        {t("Regal", "Shelf")}{#if daily.shelf.length}<span class="badge">{daily.shelf.length}</span>{/if}
      </button>
      <button role="tab" aria-selected={sub === "handy"} class:on={sub === "handy"} onclick={(e) => (e.stopPropagation(), (sub = "handy"))}>{t("Handy", "Phone")}</button>
    </div>
    {#if sub === "verlauf"}
      <input class="field search" use:typing bind:value={query} placeholder={t("Suchen …", "Search …")} spellcheck="false" autocomplete="off" aria-label={t("Verlauf durchsuchen", "Search history")} />
      {#if app.clips.length}
        <button class="btn sm" class:sure={confirmClear} onclick={clearAll}>{confirmClear ? t("Wirklich leeren?", "Really clear?") : t("Leeren", "Clear")}</button>
      {/if}
    {/if}
  </div>
  {#if toolMsg}<div class="msg">{toolMsg}</div>{/if}

  {#if sub === "verlauf"}
    <div class="list scrollfade">
      {#each items as c (c.id)}
        <div class="item" role="button" tabindex="0" title={t("Erneut kopieren", "Copy again")}
          onkeydown={(e) => onKey(e, () => copy(c))}
          onclick={(e) => (e.stopPropagation(), copy(c))}>
          {#if c.kind === "image"}
            {#if c.thumb}<img src={c.thumb} alt="" />{:else}<span class="ph">{t("Bild", "Image")}</span>{/if}
            <span class="txt dim">{c.preview}</span>
          {:else}
            <span class="txt">{c.preview}</span>
          {/if}
          {#if copied === c.id}
            <span class="when done">{t("Kopiert ✓", "Copied ✓")}</span>
          {:else}
            <span class="when">{ago(c.ts_ms)}</span>
          {/if}
          <span class="acts">
          {#if c.kind === "text"}
            <button class="iconbtn act" aria-label={t("Text-Werkzeuge", "Text tools")} title={t("Text-Werkzeuge", "Text tools")} aria-expanded={toolsFor === c.id}
              onclick={(e) => (e.stopPropagation(), (toolsFor = toolsFor === c.id ? null : c.id))}>⋯</button>
            <button class="iconbtn act" aria-label={t("Ans Handy (QR)", "To phone (QR)")} title={t("Ans Handy (QR)", "To phone (QR)")} onclick={(e) => sendClip(e, c)}>
              <svg viewBox="0 0 16 16"><rect x="4.5" y="1.5" width="7" height="13" rx="1.5" /><path d="M7 12h2" /></svg>
            </button>
          {/if}
          <button class="iconbtn act x" aria-label={t("Entfernen", "Remove")} title={t("Entfernen", "Remove")} onclick={(e) => (e.stopPropagation(), call("clip_delete", { id: c.id }))}>×</button>
          </span>
        </div>
        {#if toolsFor === c.id}
          <div class="tools">
            {#each TOOLS as tool (tool.id)}<button class="btn sm" onclick={(e) => runTool(e, c, tool.id)}>{tool.label}</button>{/each}
          </div>
        {/if}
      {:else}
        {#if query}
          <div class="none">{t("Nichts gefunden", "Nothing found")}</div>
        {:else}
          <div class="drop">{t("Kopiere etwas – es erscheint hier.", "Copy something – it shows up here.")}<br />{t("Nur im Speicher, Passwörter werden nie aufgenommen.", "Memory only, passwords are never recorded.")}</div>
        {/if}
      {/each}
    </div>
  {:else if sub === "regal"}
    {#if daily.shelf.length}
      <div class="bar">
        <button class="btn sm" onclick={(e) => (e.stopPropagation(), call("shelf_copy", {}))}>{t("Alle kopieren", "Copy all")}</button>
        <span class="lab">{t("Verschieben nach:", "Move to:")}</span>
        <button class="btn sm" onclick={(e) => shelfMove(e, "desktop")}>Desktop</button>
        <button class="btn sm" onclick={(e) => shelfMove(e, "downloads")}>Downloads</button>
        <button class="btn sm" onclick={(e) => shelfMove(e, "documents")}>{t("Dokumente", "Documents")}</button>
        <button class="btn sm ghost" onclick={(e) => shelfRemove(e, null)} title={t("Alle vom Regal nehmen (Dateien bleiben)", "Take all off the shelf (files stay)")}>{t("Leeren", "Clear")}</button>
      </div>
    {/if}
    <div class="list scrollfade">
      {#each daily.shelf as f (f.path)}
        <div class="item" title={f.path}>
          <span class="ficon">{f.is_dir ? "▤" : (f.name.split(".").pop() ?? "").slice(0, 4).toUpperCase()}</span>
          <span class="txt">{f.name}</span>
          <span class="when">{f.is_dir ? t("Ordner", "Folder") : bytes(f.bytes)}</span>
          <span class="acts">
          <button class="iconbtn act" aria-label={t("Im Explorer zeigen", "Show in Explorer")} title={t("Im Explorer zeigen", "Show in Explorer")} onclick={(e) => (e.stopPropagation(), call("file_reveal", { path: f.path }))}>↗</button>
          {#if !f.is_dir}
            <button class="iconbtn act" aria-label={t("Ans Handy (QR)", "To phone (QR)")} title={t("Ans Handy (QR)", "To phone (QR)")} onclick={(e) => sendFile(e, f.path)}>
              <svg viewBox="0 0 16 16"><rect x="4.5" y="1.5" width="7" height="13" rx="1.5" /><path d="M7 12h2" /></svg>
            </button>
          {/if}
          <button class="iconbtn act x" aria-label={t("Vom Regal nehmen", "Take off shelf")} title={t("Vom Regal nehmen", "Take off shelf")} onclick={(e) => shelfRemove(e, f.path)}>×</button>
          </span>
        </div>
      {:else}
        <div class="drop">{t("Dateien hierher auf die Insel ziehen, um sie zu parken.", "Drag files onto the island to park them here.")}</div>
      {/each}
    </div>
  {:else}
    <div class="handy">
      {#if offer}
        <div class="qr">{@html offer.qr_svg}</div>
        <div class="info">
          <div class="title">{offerKind === "receive" ? t("Vom Handy senden", "Send from phone") : t("Aufs Handy holen", "Get it on your phone")}</div>
          <div class="dim small">{t(`QR-Code mit der Handy-Kamera scannen (gleiches WLAN). Gilt ${Math.round(offer.expires_s / 60)} min.`, `Scan the QR code with your phone camera (same Wi-Fi). Valid ${Math.round(offer.expires_s / 60)} min.`)}</div>
          {#if offerKind === "receive"}<div class="dim small">{t("Dateien → Downloads\\Island · Text → Zwischenablage", "Files → Downloads\\Island · Text → clipboard")}</div>{/if}
          <div class="url">{offer.url}</div>
          <div class="bar">
            <button class="btn sm" onclick={stopShare}>{t("Beenden", "Stop")}</button>
            {#if offerKind === "receive"}<button class="btn sm" onclick={(e) => (e.stopPropagation(), call("receive_open", {}))}>{t("Ordner öffnen", "Open folder")}</button>{/if}
          </div>
        </div>
      {:else}
        <div class="info">
          <div class="title">{t("Wie AirDrop – nur im eigenen WLAN", "Like AirDrop – only on your own Wi-Fi")}</div>
          {#if i18n.lang === "en"}
            <div class="dim small">Android: just <b>Share → Quick Share</b> and pick this PC. iPhone and others: the phone scans the code and sends photos, files or text. To send: tap the phone icon in History or Shelf.</div>
          {:else}
            <div class="dim small">Android: einfach <b>Teilen → Quick Share</b> und diesen PC wählen. iPhone und andere: Handy scannt den Code und schickt Fotos, Dateien oder Text. Senden: im Verlauf oder Regal auf das Handy-Symbol tippen.</div>
          {/if}
          <div class="bar"><button class="btn primary" onclick={receive}>{t("Vom Handy empfangen", "Receive from phone")}</button></div>
          {#if shareErr}<div class="err small">{shareErr}</div>{/if}
        </div>
      {/if}
      {#if daily.received.length}
        <div class="recv scrollfade">
          <header class="sec-head">{t("Empfangen", "Received")}</header>
          {#each daily.received.slice(0, 5) as r (r.ts_ms + r.name)}
            <div class="item" role="button" tabindex="0" title={r.path ? t("Im Explorer zeigen", "Show in Explorer") : ""}
              onkeydown={(e) => onKey(e, () => r.path && call("file_reveal", { path: r.path }))}
              onclick={(e) => (e.stopPropagation(), r.path && call("file_reveal", { path: r.path }))}>
              <span class="txt">{r.kind === "text" ? t(`„${r.name}“`, `"${r.name}"`) : r.name}</span>
              <span class="when">{join(r.kind === "file" ? bytes(r.bytes) : "Text", ago(r.ts_ms))}</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .clip {
    display: flex;
    flex-direction: column;
    gap: 7px;
    height: 100%;
    min-height: 0;
    min-width: 0;
  }
  .top {
    display: flex;
    gap: 6px;
    align-items: center;
    flex: none;
    min-width: 0;
  }
  .vertical .top {
    flex-wrap: wrap;
  }
  .badge {
    display: inline-grid;
    place-items: center;
    min-width: 16px;
    height: 16px;
    margin-left: 5px;
    padding: 0 4px;
    box-sizing: border-box;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.18);
    font-size: var(--fs-caption, 10px);
    font-variant-numeric: tabular-nums;
    vertical-align: 1px;
  }
  .seg > button.on .badge {
    background: rgba(0, 0, 0, 0.14);
  }
  .search {
    flex: 1;
    min-width: 80px;
    outline: none;
    border: 1px solid transparent;
    border-radius: 13px;
    padding: 0 12px;
  }
  .search:focus {
    border-color: rgba(255, 255, 255, 0.3);
  }
  .btn.sure {
    background: var(--crit);
    color: #fff;
  }
  .msg {
    font-size: var(--fs-small, 11px);
    color: var(--ok);
    flex: none;
  }
  .list {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 30px;
    padding: 2px 3px 2px 9px;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.05);
    font-size: var(--fs-body, 12px);
    min-width: 0;
    cursor: pointer;
    flex: none;
    box-sizing: border-box;
  }
  .item:hover {
    background: rgba(255, 255, 255, 0.11);
  }
  img,
  .ph {
    height: 22px;
    max-width: 44px;
    border-radius: 4px;
    object-fit: cover;
    flex: none;
  }
  .ph,
  .ficon {
    display: grid;
    place-items: center;
    width: 34px;
    height: 20px;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.1);
    font-size: var(--fs-caption, 10px);
    font-weight: 700;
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
  .dim,
  .when {
    color: var(--text-dim);
  }
  .when {
    margin-left: auto;
    padding: 0 4px 0 6px;
    font-size: var(--fs-small, 11px);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    flex: none;
  }
  .when.done {
    color: var(--ok);
    font-weight: 600;
  }
  .small {
    font-size: var(--fs-small, 11px);
  }
  .err {
    color: var(--crit);
  }
  .acts {
    display: flex;
    justify-content: flex-end;
    gap: 2px;
    width: 76px;
    flex: none;
  }
  .act {
    background: transparent;
    color: var(--text-dim);
    opacity: 0.45;
    font-size: var(--fs-title, 14px);
  }
  .item:hover .act,
  .item:focus-within .act,
  .item:focus-visible .act {
    opacity: 1;
  }
  .act:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.16);
    color: var(--text);
  }
  .act.x:hover:not(:disabled) {
    background: var(--crit);
    color: #fff;
  }
  .act svg {
    width: 13px;
    height: 13px;
    stroke-width: 1.4;
  }
  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 2px 0 4px;
    flex: none;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
    flex: none;
  }
  .lab {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    margin-left: 6px;
  }
  .btn.ghost {
    background: transparent;
    color: var(--text-dim);
    margin-left: auto;
  }
  .btn.ghost:hover:not(:disabled) {
    color: var(--text);
  }
  .drop {
    flex: 1;
    min-height: 60px;
    display: grid;
    place-items: center;
    font-size: var(--fs-small, 11px);
    line-height: 1.5;
    color: var(--text-dim);
    padding: 10px;
    border: 1px dashed rgba(255, 255, 255, 0.18);
    border-radius: 10px;
    text-align: center;
    box-sizing: border-box;
  }
  .none {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    padding: 6px 4px;
  }
  .handy {
    display: flex;
    gap: 14px;
    min-height: 0;
    flex: 1;
  }
  .vertical .handy {
    flex-direction: column;
  }
  .qr {
    width: 120px;
    height: 120px;
    flex: none;
    background: #fff;
    border-radius: 12px;
    padding: 6px;
    box-sizing: border-box;
  }
  .qr :global(svg) {
    width: 100%;
    height: 100%;
    display: block;
  }
  .info {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
    flex: 1;
  }
  .title {
    font-family: var(--font-display);
    font-size: var(--fs-title, 14px);
    font-weight: 600;
  }
  .url {
    font-size: var(--fs-caption, 10px);
    color: var(--text-dim);
    word-break: break-all;
    font-family: ui-monospace, monospace;
  }
  .recv {
    display: flex;
    flex-direction: column;
    gap: 3px;
    width: 220px;
    flex: none;
    min-height: 0;
  }
  .vertical .recv {
    width: auto;
  }
</style>
