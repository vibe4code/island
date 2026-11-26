<!-- Zentrale: Sicherheitsampel + server tiles (from the newest security
     report), the Schnell-Eingabe for new ideas on the board, and – behind the
     „Tresor“ segment – the API-key vault. -->
<script lang="ts">
  import { app, call, typing } from "../store.svelte";
  import { join } from "../format";
  import { t } from "../i18n.svelte";
  import ClaudeMark from "../ClaudeMark.svelte";
  import VaultPage from "./VaultPage.svelte";
  import type { ZentraleStatus } from "../types";

  type Befund = ZentraleStatus["befunde"][number];
  /** Hand findings to Claude Code (opens a terminal tab in the Zentrale). */
  function toClaude(e: MouseEvent, befunde: Befund[]) {
    e.stopPropagation();
    call("zentrale_claude", { befunde, zeitpunkt: z?.zeitpunkt ?? "" });
  }

  let { vertical }: { vertical: boolean } = $props();

  let view = $state<"sicherheit" | "tresor">("sicherheit");
  const z = $derived(app.zentrale);
  let idea = $state("");
  let showAll = $state(false);
  const LIMIT = $derived(vertical ? 4 : 2);
  const shown = $derived(z ? (showAll ? z.befunde : z.befunde.slice(0, LIMIT)) : []);
  const more = $derived(z ? z.befunde.length - shown.length : 0);

  // Ticks while a check runs, for the elapsed-time label.
  let tick = $state(Date.now());
  $effect(() => {
    if (app.checkSince == null) return;
    const iv = setInterval(() => (tick = Date.now()), 1000);
    return () => clearInterval(iv);
  });
  const checking = $derived(app.checkSince != null);
  const elapsed = $derived(app.checkSince ? Math.max(0, Math.floor((tick - app.checkSince) / 1000)) : 0);
  function recheck(e: MouseEvent) {
    e.stopPropagation();
    if (checking) return;
    app.checkSince = Date.now(); // optimistic; Rust confirms via event
    // Success resolves to null; undefined means it did not start (error toast comes from Rust).
    call("zentrale_check", {}).then((r) => {
      if (r === undefined) app.checkSince = null;
    });
  }
  let sending = $state(false);
  let result = $state<{ ok: boolean; text: string } | null>(null);

  const AMPEL: Record<string, string> = { gruen: "ok", "grün": "ok", gelb: "warn", rot: "crit" };
  const LABEL: Record<string, string> = $derived({
    gruen: t("Grün", "Green"),
    "grün": t("Grün", "Green"),
    gelb: t("Gelb", "Yellow"),
    rot: t("Rot", "Red"),
  });

  const when = $derived.by(() => {
    if (!z?.zeitpunkt) return "";
    const [d, tm] = z.zeitpunkt.split(" ");
    const today = new Date().toISOString().slice(0, 10);
    const [y, mo, dd] = d.split("-");
    const date = t(d.split("-").reverse().join("."), dd ? `${mo}/${dd}/${y}` : d);
    return (d === today ? `${t("heute", "today")} ${tm ?? ""}` : `${date} ${tm ?? ""}`).trim();
  });
  const summary = $derived.by(() => {
    if (!z) return "";
    return (
      join(
        z.kritisch > 0 && t(`${z.kritisch} kritisch`, `${z.kritisch} critical`),
        z.warnung > 0 && t(`${z.warnung} Warnung${z.warnung === 1 ? "" : "en"}`, `${z.warnung} warning${z.warnung === 1 ? "" : "s"}`),
      ) || t("keine Befunde", "no findings")
    );
  });
  const backup = (h: number | null) =>
    h == null ? "—" : h < 1 ? "< 1 h" : h < 48 ? `${Math.round(h)} h` : t(`${Math.round(h / 24)} T`, `${Math.round(h / 24)} d`);
  const disk = (p: number | null) => (p == null ? "—" : `${p} %`);

  async function send(e: Event) {
    e.preventDefault();
    e.stopPropagation();
    if (!idea.trim() || sending) return;
    sending = true;
    result = null;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const id = await invoke<string>("zentrale_eingabe", { text: idea });
      result = {
        ok: true,
        text: id ? t(`Im Board als ${id} angelegt.`, `Added to the board as ${id}.`) : t("Im Board angelegt.", "Added to the board."),
      };
      idea = "";
    } catch (err) {
      result = { ok: false, text: String(err) };
    } finally {
      sending = false;
    }
  }
</script>

<div class="wrap" class:vertical>
  <div class="top">
    <div class="seg" role="tablist">
      <button role="tab" aria-selected={view === "sicherheit"} class:on={view === "sicherheit"}
        onclick={(e) => (e.stopPropagation(), (view = "sicherheit"))}>{t("Sicherheit", "Security")}</button>
      <button role="tab" aria-selected={view === "tresor"} class:on={view === "tresor"}
        onclick={(e) => (e.stopPropagation(), (view = "tresor"))}>{t("Tresor", "Vault")}</button>
    </div>
  </div>

  {#if view === "tresor"}
    <div class="body"><VaultPage {vertical} /></div>
  {:else if !z || !z.available}
    <div class="body blank">
      <div class="btitle">{t("Zentrale ist nicht eingerichtet", "Hub is not set up")}</div>
      <div class="dim" title={t("Pfad steht in %APPDATA%\\Island\\settings.json („zentrale“)", "Path is set in %APPDATA%\\Island\\settings.json (\"zentrale\")")}>{t("Der Zentrale-Ordner wurde nicht gefunden.", "The hub folder was not found.")}</div>
    </div>
  {:else}
    <div class="z body">
      <section class="ampel">
        <header class="sec-head hrow">
          <span class="ht">{t("Sicherheit", "Security")}</span>
          <span class="hbtns">
            <button class="btn sm recheck" class:busy={checking} disabled={checking}
              title={t("Sicherheits-Check jetzt laufen lassen (nur lesend, ca. 1 Minute)", "Run the security check now (read-only, about 1 minute)")} onclick={recheck}>
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13.5 8A5.5 5.5 0 1 1 11.8 4M13.5 2.5V5h-2.5" /></svg>
              {checking ? t(`prüft … ${elapsed} s`, `checking … ${elapsed} s`) : t("Neu prüfen", "Recheck")}
            </button>
            {#if z.befunde.length}
              <button class="btn sm claude" title={t(`Alle ${z.befunde.length} Befunde an Claude Code übergeben`, `Hand all ${z.befunde.length} findings to Claude Code`)}
                onclick={(e) => toClaude(e, z.befunde)}><ClaudeMark size={12} />{t("Alle an Claude", "All to Claude")}</button>
            {/if}
          </span>
        </header>
        <div class="lamp">
          <span class="light {AMPEL[z.ampel] ?? 'idle'}"></span>
          <div class="lt">
            <div class="state">{LABEL[z.ampel] ?? t("Kein Bericht", "No report")}</div>
            <div class="sub">{join(summary, when && t(`Stand ${when}`, `As of ${when}`))}</div>
          </div>
        </div>
        <div class="befunde" class:scrollfade={showAll}>
          {#each shown as b}
            <div class="befund" title={b.was_tun ? t(`Was tun: ${b.was_tun}`, `What to do: ${b.was_tun}`) : ""}>
              <span class="sev {b.schwere}"></span>
              <span class="bz">{b.ziel}</span>
              <span class="bt">{b.text}</span>
              <button class="btn sm claude toc" title={t("An Claude Code übergeben – öffnet ein Terminal in der Zentrale", "Hand to Claude Code – opens a terminal in the hub")}
                onclick={(e) => toClaude(e, [b])}>{t("An Claude", "To Claude")}</button>
            </div>
          {/each}
          {#if more > 0}
            <button class="more" onclick={(e) => (e.stopPropagation(), (showAll = true))}>{t(`+${more} weitere`, `+${more} more`)}</button>
          {:else if showAll && z.befunde.length > LIMIT}
            <button class="more" onclick={(e) => (e.stopPropagation(), (showAll = false))}>{t("Weniger", "Less")}</button>
          {/if}
        </div>
      </section>

      <section class="servers">
        <header class="sec-head">Server</header>
        <div class="tiles" class:scrollfade={vertical || z.server.length > 3}>
          {#each z.server as s (s.name)}
            <div class="tile" class:down={!s.erreichbar}>
              <div class="sname"><span class="sdot" class:off={!s.erreichbar}></span>{s.name}</div>
              {#if vertical}
                <div class="line">{join(t(`Platte ${disk(s.platte_prozent)}`, `Disk ${disk(s.platte_prozent)}`), `Backup ${backup(s.backup_alter_stunden)}`, `Updates ${s.updates}`)}{#if s.updates_sicherheit}{" · "}<b class="warnc">{t(`${s.updates_sicherheit} Sicherheit`, `${s.updates_sicherheit} security`)}</b>{/if}</div>
              {:else}
                <div class="kv"><span>{t("Platte", "Disk")}</span><b class:warnc={(s.platte_prozent ?? 0) > 85}>{disk(s.platte_prozent)}</b></div>
                <div class="kv"><span>Backup</span><b class:warnc={s.backup_alter_stunden != null && s.backup_alter_stunden > 30}>{backup(s.backup_alter_stunden)}</b></div>
                <div class="kv"><span>Updates</span><b>{s.updates}</b></div>
                {#if s.updates_sicherheit}
                  <div class="kv" title={t(`${s.updates_sicherheit} Sicherheitsupdates offen`, `${s.updates_sicherheit} security updates pending`)}><span>{t("Sicherheit", "Security")}</span><b class="warnc">{s.updates_sicherheit}</b></div>
                {/if}
              {/if}
              {#if s.neustart_noetig}
                <div class="tags"><span class="tag">{t("Neustart nötig", "Restart needed")}</span></div>
              {/if}
            </div>
          {/each}
        </div>
      </section>

      {#if z.leitstand_online}
        <form class="eingabe" onsubmit={send}>
          <input class="field" use:typing bind:value={idea} spellcheck="false" autocomplete="off"
            placeholder={t("Idee fürs Board …", "Idea for the board …")} aria-label={t("Idee fürs Board", "Idea for the board")} />
          <button class="btn primary" type="submit" disabled={!idea.trim() || sending}>{sending ? t("sendet …", "sending …") : t("Senden", "Send")}</button>
          <button type="button" class="btn" title={t("Leitstand im Browser öffnen", "Open the dashboard in the browser")}
            onclick={(e) => (e.stopPropagation(), call("zentrale_open", {}))}>{t("Leitstand", "Dashboard")}</button>
        </form>
      {:else}
        <div class="offline"><span class="odot"></span>{t("Leitstand offline", "Dashboard offline")}</div>
      {/if}
      {#if result}<div class="res" class:ok={result.ok} class:err={!result.ok}>{result.text}</div>{/if}
    </div>
  {/if}
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .wrap {
    display: flex;
    flex-direction: column;
    gap: 6px;
    height: 100%;
    min-height: 0;
    min-width: 0;
  }
  .top {
    display: flex;
    align-items: center;
    flex: none;
  }
  .body {
    flex: 1;
    min-height: 0;
    min-width: 0;
  }
  .blank {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    text-align: center;
  }
  .btitle {
    font-size: var(--fs-title, 14px);
    font-weight: 600;
  }
  .dim {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
  }
  .z {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr);
    grid-template-rows: minmax(0, 1fr) auto auto;
    gap: 6px 18px;
  }
  .vertical .z {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto minmax(0, 1fr) auto auto;
  }
  section {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    overflow: hidden;
  }
  .hrow {
    justify-content: space-between;
    gap: 6px;
    flex: none;
  }
  .vertical .hrow {
    flex-wrap: wrap;
    height: auto;
    min-height: 22px;
  }
  .hbtns {
    display: flex;
    gap: 4px;
    align-items: center;
    text-transform: none;
    letter-spacing: 0;
  }
  .lamp {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: none;
  }
  .lt {
    min-width: 0;
  }
  .light {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--idle);
    flex: none;
  }
  .light.ok {
    background: var(--ok);
    box-shadow: 0 0 12px rgba(52, 199, 89, 0.5);
  }
  .light.warn {
    background: var(--warn);
    box-shadow: 0 0 12px rgba(255, 159, 10, 0.5);
  }
  .light.crit {
    background: var(--crit);
    box-shadow: 0 0 12px rgba(255, 69, 58, 0.6);
    animation: pulse 1.4s ease-in-out infinite;
  }
  .state {
    font-family: var(--font-display);
    font-size: var(--fs-title, 14px);
    font-weight: 600;
  }
  .sub {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .befunde {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
  }
  .befund {
    position: relative;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 22px;
    font-size: var(--fs-body, 12px);
    min-width: 0;
    flex: none;
  }
  .sev {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--warn);
    flex: none;
  }
  .sev.kritisch {
    background: var(--crit);
  }
  .bz {
    color: var(--text-dim);
    flex: none;
    max-width: 40%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bt {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  /* "An Claude" only shows on row hover or keyboard focus. */
  .toc {
    position: absolute;
    right: 0;
    top: 50%;
    translate: 0 -50%;
    opacity: 0;
    pointer-events: none;
    box-shadow: -10px 0 10px 2px #000;
  }
  .befund:hover .toc,
  .befund:focus-within .toc {
    opacity: 1;
    pointer-events: auto;
  }
  .more {
    align-self: flex-start;
    flex: none;
    height: 22px;
    padding: 0 2px;
    background: transparent;
    color: var(--text-dim);
    font-size: var(--fs-small, 11px);
    font-weight: 600;
  }
  .more:hover {
    color: var(--text);
  }
  .recheck svg {
    width: 11px;
    height: 11px;
  }
  .recheck.busy svg {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .tiles {
    min-height: 0;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    align-content: start;
    gap: 6px;
  }
  .vertical .tiles {
    grid-template-columns: minmax(0, 1fr);
  }
  .tile {
    background: rgba(255, 255, 255, 0.05);
    border-radius: 10px;
    padding: 5px 9px;
    display: flex;
    flex-direction: column;
    gap: 0;
    min-width: 0;
  }
  .tile.down {
    background: rgba(255, 69, 58, 0.14);
  }
  .sname {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-body, 12px);
    font-weight: 600;
    line-height: 16px;
    margin-bottom: 1px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .sdot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--ok);
    flex: none;
  }
  .sdot.off {
    background: var(--crit);
  }
  .kv {
    display: flex;
    justify-content: space-between;
    gap: 6px;
    font-size: var(--fs-small, 11px);
    line-height: 15px;
    color: var(--text-dim);
  }
  .kv b {
    color: var(--text);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .warnc,
  .kv b.warnc {
    color: var(--warn);
    font-weight: 600;
  }
  .line {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 3px;
    margin-top: 2px;
  }
  .tag {
    font-size: var(--fs-caption, 10px);
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 5px;
    background: rgba(255, 159, 10, 0.18);
    color: var(--warn);
    white-space: nowrap;
  }
  .eingabe {
    grid-column: 1 / -1;
    display: flex;
    gap: 6px;
    min-width: 0;
  }
  .eingabe input {
    flex: 1;
    min-width: 0;
  }
  .offline {
    grid-column: 1 / -1;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
  }
  .odot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--idle);
  }
  .res {
    grid-column: 1 / -1;
    font-size: var(--fs-small, 11px);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ok {
    color: var(--ok);
  }
  .err {
    color: var(--crit);
  }
  @keyframes pulse {
    50% {
      opacity: 0.5;
    }
  }
</style>
