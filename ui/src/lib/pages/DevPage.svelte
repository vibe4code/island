<!-- Dev: listening ports (end a process), git status of recent repos,
     messages from `island notify` (Claude Code hooks, builds). -->
<script lang="ts">
  import { onMount } from "svelte";
  import { app, call } from "../store.svelte";
  import { ago } from "../format";
  import { t } from "../i18n.svelte";
  import type { Listener } from "../types";

  let { vertical }: { vertical: boolean } = $props();

  let ports = $state<Listener[]>([]);
  let showAll = $state(false);
  let armed = $state<number | null>(null);

  // Windows' own services – hidden unless "alle" is on.
  const SYSTEM = /^(system|leerlauf|svchost|lsass|wininit|services|spoolsv|svchost\.exe|lsass\.exe|wininit\.exe|services\.exe|spoolsv\.exe|system idle process|mdnsresponder\.exe|jhi_service\.exe)$/i;
  const visible = $derived(
    showAll ? ports : ports.filter((p) => p.pid > 4 && !SYSTEM.test(p.process)),
  );

  async function refresh() {
    ports = (await call<Listener[]>("ports_list", {})) ?? demoPorts();
  }
  function demoPorts(): Listener[] {
    return [
      { port: 1420, pid: 1001, process: "node.exe", address: t("alle", "all"), local_only: false, web: "http://localhost:1420/" },
      { port: 6006, pid: 1002, process: "Godot_v4.6.3.exe", address: "127.0.0.1", local_only: true, web: null },
      { port: 8765, pid: 1003, process: "python.exe", address: "127.0.0.1", local_only: true, web: "http://localhost:8765/" },
    ];
  }
  onMount(() => {
    refresh();
    const iv = setInterval(refresh, 3000);
    return () => clearInterval(iv);
  });

  async function kill(e: MouseEvent, p: Listener) {
    e.stopPropagation();
    if (armed !== p.pid) {
      armed = p.pid;
      setTimeout(() => (armed = armed === p.pid ? null : armed), 2500);
      return;
    }
    armed = null;
    await call("port_kill", { pid: p.pid });
    refresh();
  }

  const exe = (n: string) => n.replace(/\.exe$/i, "");
  const CI: Record<string, string> = { success: "ok", failure: "crit", running: "run" };
  function portOpen(p: Listener) {
    if (p.web) call("port_open", { url: p.web });
  }

  // ---- SSH: active sessions first, then saved hosts that are not open yet.
  type Chip = { key: string; label: string; active: boolean; pid?: number; host?: string; age?: string };
  const age = (s: number) => (s < 60 ? t("jetzt", "now") : s < 3600 ? `${Math.floor(s / 60)} min` : `${Math.floor(s / 3600)} h`);
  const chips: Chip[] = $derived.by(() => {
    const act = app.ssh.active.map((s) => ({ key: `p${s.pid}`, label: s.target, active: true, pid: s.pid, age: age(s.age_s) }));
    const busy = (h: string) => app.ssh.active.some((s) => s.target === h || s.target.endsWith(`@${h}`));
    const saved = app.ssh.hosts.filter((h) => !busy(h)).map((h) => ({ key: `h${h}`, label: h, active: false, host: h }));
    return [...act, ...saved];
  });
  function chipClick(e: MouseEvent, c: Chip) {
    e.stopPropagation();
    if (c.pid != null) call("ssh_focus", { pid: c.pid });
    else if (c.host) call("ssh_open", { host: c.host });
  }
</script>

<div class="dev" class:vertical>
  <section>
    <header class="sec-head">
      <span>Ports</span>
      <button class="btn sm" class:on={showAll} aria-pressed={showAll} onclick={(e) => (e.stopPropagation(), (showAll = !showAll))}
        title={t("Auch Windows-Dienste zeigen", "Also show Windows services")}>{t("alle", "all")}</button>
    </header>
    <div class="list scrollfade">
      {#each visible as p (p.port + "-" + p.pid)}
        <div class="row" class:web={p.web} role="button" tabindex="0"
          title={p.web
            ? t(`${p.web} im Browser öffnen`, `Open ${p.web} in browser`)
            : t(`${p.process} · PID ${p.pid} · ${p.address} – keine Webseite`, `${p.process} · PID ${p.pid} · ${p.address} – no web page`)}
          onkeydown={(e) => {
            if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
            e.preventDefault();
            portOpen(p);
          }}
          onclick={(e) => (e.stopPropagation(), portOpen(p))}>
          {#if p.web}
            <svg class="globe" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6" /><path d="M2 8h12M8 2c2 2 2 10 0 12M8 2c-2 2-2 10 0 12" /></svg>
          {:else}
            <span class="globe none"></span>
          {/if}
          <span class="port">:{p.port}</span>
          <span class="name">{exe(p.process)}</span>
          {#if p.local_only}<span class="tag">{t("lokal", "local")}</span>{/if}
          {#if armed === p.pid}
            <button class="btn sm danger" onclick={(e) => kill(e, p)} title={t("Nochmal klicken zum Beenden", "Click again to end")}>{t("Beenden?", "End?")}</button>
          {:else}
            <button class="iconbtn x" onclick={(e) => kill(e, p)} aria-label={t(`Prozess ${exe(p.process)} beenden`, `End process ${exe(p.process)}`)}
              title={t("Prozess beenden", "End process")}>×</button>
          {/if}
        </div>
      {:else}
        <div class="none">{t("Keine offenen Ports", "No open ports")}</div>
      {/each}
    </div>
  </section>

  <section>
    <header class="sec-head">Git</header>
    <div class="list scrollfade">
      {#each app.repos as r (r.path)}
        <button class="row link" onclick={(e) => (e.stopPropagation(), call("git_open", { path: r.path }))}
          title={t(`Terminal in ${r.path} öffnen`, `Open terminal in ${r.path}`)}>
          <span class="name strong">{r.name}</span>
          <span class="branch">{r.branch}</span>
          {#if r.changes}<span class="tag warn">{r.changes} ±</span>{/if}
          {#if r.ahead}<span class="tag">↑{r.ahead}</span>{/if}
          {#if r.behind}<span class="tag">↓{r.behind}</span>{/if}
          {#if r.ci}<span class="ci {CI[r.ci] ?? ''}" title="CI: {r.ci}"></span>{/if}
        </button>
      {:else}
        <div class="none">{t("Keine Repositories gefunden", "No repositories found")}</div>
      {/each}
    </div>
  </section>

  <div class="col3">
    <section class="ssh">
      <header class="sec-head">SSH</header>
      <div class="chips scrollfade">
        {#each chips as c (c.key)}
          <button class="chip" class:live={c.active} title={c.active ? t("Zum Terminal wechseln", "Switch to terminal") : `ssh ${c.host}`}
            onclick={(e) => chipClick(e, c)}>
            <span class="cdot"></span>
            <span class="clabel">{c.label}</span>
            {#if c.age}<span class="cage">{c.age}</span>{/if}
          </button>
        {:else}
          <div class="none">{t("Keine SSH-Hosts", "No SSH hosts")}</div>
        {/each}
      </div>
    </section>

    <section class="notes">
      <header class="sec-head">{t("Meldungen", "Messages")}</header>
      <div class="list scrollfade">
        {#each app.notes as n (n.id)}
          <div class="row note" title={n.detail}>
            <span class="src {n.severity}">{n.source}</span>
            <span class="name">{n.title}</span>
            <span class="when">{ago(n.ts_ms)}</span>
          </div>
        {:else}
          <div class="none">{t("Noch nichts", "Nothing yet")} – <code>island notify</code></div>
        {/each}
      </div>
    </section>
  </div>
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .dev {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.15fr) minmax(0, 1fr);
    gap: 16px;
    height: 100%;
    min-height: 0;
  }
  .dev.vertical {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, auto) minmax(0, auto) minmax(0, 1fr);
    gap: 10px;
  }
  section {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .col3 {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
    min-height: 0;
  }
  .ssh {
    flex: 0 1 auto;
    max-height: 55%;
  }
  .notes {
    flex: 1;
  }
  .sec-head {
    justify-content: space-between;
    gap: 6px;
    flex: none;
    margin-bottom: 2px;
  }
  .sec-head .btn {
    text-transform: none;
    letter-spacing: 0;
  }
  .btn.on {
    background: #fff;
    color: #000;
  }
  .list {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 26px;
    padding: 0 2px 0 6px;
    border-radius: 7px;
    font-size: var(--fs-body, 12px);
    background: transparent;
    text-align: left;
    width: 100%;
    box-sizing: border-box;
    flex: none;
  }
  .row:hover {
    background: rgba(255, 255, 255, 0.07);
  }
  .row.web {
    cursor: pointer;
  }
  .row.web .port {
    color: var(--info);
  }
  .globe {
    width: 12px;
    height: 12px;
    flex: none;
    fill: none;
    stroke: var(--info);
    stroke-width: 1.3;
  }
  .globe.none {
    display: inline-block;
  }
  .port {
    font-family: var(--font-display);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    min-width: 40px;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-dim);
  }
  .strong {
    color: var(--text);
    font-weight: 600;
    flex: none;
    max-width: 45%;
  }
  .branch {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-dim);
  }
  .tag {
    font-size: var(--fs-caption, 10px);
    padding: 1px 5px;
    border-radius: 5px;
    background: rgba(255, 255, 255, 0.08);
    color: var(--text-dim);
    flex: none;
  }
  .tag.warn {
    color: var(--warn);
  }
  .ci {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--idle);
    flex: none;
  }
  .ci.ok {
    background: var(--ok);
  }
  .ci.crit {
    background: var(--crit);
  }
  .ci.run {
    background: var(--warn);
    animation: blink 1s ease-in-out infinite;
  }
  .x {
    background: transparent;
    color: var(--text-dim);
    font-size: var(--fs-title, 14px);
    opacity: 0.45;
  }
  .row:hover .x,
  .row:focus-within .x,
  .x:focus-visible {
    opacity: 1;
  }
  .x:hover:not(:disabled) {
    background: var(--crit);
    color: #fff;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-content: flex-start;
    gap: 4px;
    min-height: 0;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 24px;
    max-width: 100%;
    padding: 0 9px 0 8px;
    border-radius: 12px;
    background: rgba(255, 255, 255, 0.07);
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    box-sizing: border-box;
  }
  .chip:hover {
    background: rgba(255, 255, 255, 0.14);
    color: var(--text);
  }
  .chip.live {
    color: var(--text);
  }
  .cdot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--idle);
    flex: none;
  }
  .chip.live .cdot {
    background: var(--ok);
    box-shadow: 0 0 6px rgba(52, 199, 89, 0.7);
  }
  .clabel {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cage {
    color: var(--text-dim);
    font-variant-numeric: tabular-nums;
    flex: none;
  }
  .src {
    font-size: var(--fs-caption, 10px);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--info);
    flex: none;
  }
  .src.warning {
    color: var(--warn);
  }
  .src.critical {
    color: var(--crit);
  }
  .when {
    color: var(--text-dim);
    font-size: var(--fs-small, 11px);
    flex: none;
  }
  .none {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    padding: 4px 6px;
  }
  code {
    font-size: var(--fs-small, 11px);
  }
  @keyframes blink {
    50% {
      opacity: 0.35;
    }
  }
</style>
