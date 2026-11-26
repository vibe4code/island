<!-- PC: Updates, Treiber, Aufräumen (+ hängende App beenden), Internet, Geräte-Akkus. -->
<script lang="ts">
  import { call } from "../store.svelte";
  import { daily } from "../daily.svelte";
  import { bytes } from "../format";
  import { t, i18n } from "../i18n.svelte";
  import { onMount } from "svelte";
  import type { Cleanup, DriverUpdate } from "../types";

  let { vertical }: { vertical: boolean } = $props();

  let scanning = $state(false);
  let confirm = $state<string | null>(null);
  let ipBusy = $state(false);
  let speedBusy = $state(false);
  let updAll = $state(false);
  let drvAll = $state(false);
  const UPD_MAX = 3; // + the Windows Update row = 4 lines
  const DRV_MAX = 2;

  async function scan(e: MouseEvent) {
    e.stopPropagation();
    scanning = true;
    daily.cleanup = (await call<Cleanup>("cleanup_scan", {})) ?? daily.cleanup;
    scanning = false;
  }
  async function clean(e: MouseEvent, what: string) {
    e.stopPropagation();
    if (confirm !== what) {
      confirm = what;
      setTimeout(() => (confirm = confirm === what ? null : confirm), 3000);
      return;
    }
    confirm = null;
    await call("cleanup_clean", { what });
    daily.cleanup = (await call<Cleanup>("cleanup_scan", {})) ?? daily.cleanup;
  }
  async function ip(e: MouseEvent) {
    e.stopPropagation();
    ipBusy = true;
    const v = await call<string>("net_ip", {});
    if (v && daily.net) daily.net = { ...daily.net, public_ip: v };
    ipBusy = false;
  }
  async function speed(e: MouseEvent) {
    e.stopPropagation();
    speedBusy = true;
    const v = await call<number>("net_speed", {});
    if (v != null && daily.net) daily.net = { ...daily.net, speed_mbit: v };
    speedBusy = false;
  }
  function killPick(e: MouseEvent) {
    e.stopPropagation();
    daily.killWaiting = true;
    call("kill_pick", {});
  }
  // ---- Treiber
  onMount(() => {
    if (!daily.drivers && !daily.driversScanning) call("drivers_scan", {});
  });
  const D = $derived(daily.drivers);
  const newer = $derived((D?.updates ?? []).filter((u) => !older(u)));
  const olderOnes = $derived((D?.updates ?? []).filter(older));
  /** Unique graphics cards, the discrete one first (integrated ones say "Graphics"). */
  const gpus = $derived.by(() => {
    const all = [...new Map((D?.gpu ?? []).map((g) => [g.name, g])).values()];
    const discrete = all.filter((g) => !integrated(g.name));
    return discrete.length ? discrete : all;
  });
  const integrated = (name: string) => /\bgraphics\b/i.test(name);
  const vendorLabel = (v: string) => (/amd|advanced micro/i.test(v) ? t("AMD-App", "AMD app") : /nvidia/i.test(v) ? t("NVIDIA-App", "NVIDIA app") : t("Hersteller", "Vendor"));
  function older(u: DriverUpdate) {
    return !!u.installed && !!u.date && u.date < u.installed;
  }
  function months(date: string) {
    const d = new Date(date);
    if (Number.isNaN(d.getTime())) return "";
    const m = Math.max(0, Math.round((Date.now() - d.getTime()) / (30.44 * 86400_000)));
    return m < 1
      ? t("neu", "new")
      : m < 24
        ? t(`vor ${m} Mon.`, `${m} mo ago`)
        : t(`vor ${Math.round(m / 12)} J.`, `${Math.round(m / 12)} yr ago`);
  }
  const de = (date: string) => {
    if (i18n.lang !== "en") return date.split("-").reverse().join(".");
    const [y, m, d] = date.split("-");
    return d ? `${m}/${d}/${y}` : date;
  };
  /** "Intel Corporation Bluetooth Driver Update (24.80.0.2)" → "Intel Bluetooth 24.80.0.2" */
  function short(t: string) {
    return t
      .replace(/\(Europe\)/gi, "")
      .replace(/Advanced Micro Devices/gi, "AMD")
      .replace(/\b(Corporation|Inc\.?|GmbH|Driver Update|International)\b/gi, "")
      .replace(/\s+-\s+\d{1,2}\/\d{1,2}\/\d{4}.*?(?=\s-\s|$)/, "")
      .replace(/[(),]/g, " ")
      .replace(/\s+-\s+/g, " · ")
      .replace(/\s+/g, " ")
      .trim();
  }
  async function install(e: MouseEvent, ids: string[]) {
    e.stopPropagation();
    await call("drivers_install", { ids });
  }
  const U = $derived(daily.updates);
  const C = $derived(daily.cleanup);
  const N = $derived(daily.net);
  const apps = $derived(updAll ? U.apps : U.apps.slice(0, UPD_MAX));
  const appsMore = $derived(U.apps.length - apps.length);
  /** GPUs and newer driver offers in one capped list. */
  type Gpu = { name: string; version: string; date: string; vendor: string };
  type Drv = { kind: "gpu"; g: Gpu } | { kind: "upd"; u: DriverUpdate };
  const drvRows = $derived<Drv[]>([
    ...gpus.map((g) => ({ kind: "gpu" as const, g })),
    ...newer.map((u) => ({ kind: "upd" as const, u })),
  ]);
  const drvShown = $derived(drvAll ? drvRows : drvRows.slice(0, DRV_MAX));
  const drvMore = $derived(drvRows.length - drvShown.length);
  const stop = (e: Event) => e.stopPropagation();
</script>

{#snippet scanIcon()}
  <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13.5 8A5.5 5.5 0 1 1 11.8 4M13.5 2.5V5h-2.5" /></svg>
{/snippet}

<div class="pc" class:vertical class:scrollfade={vertical}>
  <section class="upd" class:scrollfade={!vertical}>
    <header class="sec-head">
      <span class="ht">Updates</span>
      <span class="hb">
        {#if U.apps.length > 1}<button class="btn sm" disabled={!!daily.installing} onclick={(e) => (stop(e), call("updates_all", {}))}>{t("Alle", "All")}</button>{/if}
        <button class="iconbtn" aria-label={t("Neu suchen", "Check again")} title={t("Neu suchen", "Check again")} onclick={(e) => (stop(e), call("updates_refresh", {}))}>{@render scanIcon()}</button>
      </span>
    </header>
    {#each apps as u (u.id)}
      <div class="row" title="{u.name}: {u.version} → {u.available}">
        <span class="txt">{u.name}</span>
        <span class="ver"><span class="old">{u.version} → </span><b>{u.available}</b></span>
        <button class="btn sm" disabled={!!daily.installing}
          onclick={(e) => (stop(e), call("update_install", { id: u.id }))}>
          {daily.installing === u.id ? t("lädt …", "loading …") : t("Installieren", "Install")}
        </button>
      </div>
    {:else}
      <div class="note">{U.checked_ms ? t("Alle Programme aktuell", "All apps up to date") : t("Wird gleich geprüft …", "Checking shortly …")}</div>
    {/each}
    {#if appsMore > 0}
      <button class="more" onclick={(e) => (stop(e), (updAll = true))}>{t(`+${appsMore} weitere`, `+${appsMore} more`)}</button>
    {:else if updAll && U.apps.length > UPD_MAX}
      <button class="more" onclick={(e) => (stop(e), (updAll = false))}>{t("Weniger", "Less")}</button>
    {/if}
    <button class="row rowbtn" onclick={(e) => (stop(e), call("open_ms_settings", { page: "windowsupdate" }))}
      title={t("Windows Update öffnen", "Open Windows Update")}>
      <span class="txt">Windows Update</span>
      <span class="ver">{U.windows == null ? t("lädt …", "loading …") : U.windows.length ? t(`${U.windows.length} ausstehend`, `${U.windows.length} pending`) : t("aktuell", "up to date")}</span>
    </button>

    <header class="sec-head gap">
      <span class="ht">{t("Treiber", "Drivers")}</span>
      <span class="hb">
        {#if newer.length > 1}
          <button class="btn sm" disabled={daily.driversInstalling} onclick={(e) => install(e, newer.map((u) => u.id))}>{t("Alle", "All")}</button>
        {/if}
        {#if D || daily.driversScanning}
          <button class="iconbtn" class:spin={daily.driversScanning} aria-label={t("Treiber neu prüfen", "Recheck drivers")} title={t("Treiber neu prüfen", "Recheck drivers")}
            onclick={(e) => (stop(e), call("drivers_scan", {}))} disabled={daily.driversScanning}>{@render scanIcon()}</button>
        {:else}
          <button class="btn sm" onclick={(e) => (stop(e), call("drivers_scan", {}))}>{t("Prüfen", "Check")}</button>
        {/if}
      </span>
    </header>
    {#each drvShown as r (r.kind === "gpu" ? `g${r.g.name}` : `u${r.u.id}`)}
      {#if r.kind === "gpu"}
        {@const g = r.g}
        <div class="row" title="{g.name} · {g.version} · {de(g.date)}">
          <span class="txt">{g.name.replace(/^(AMD|NVIDIA|Intel\(R\))\s+/i, "")}</span>
          <span class="ver">{months(g.date)}</span>
          {#if !integrated(g.name)}
            <button class="btn sm" onclick={(e) => (stop(e), call("drivers_vendor", { vendor: g.vendor }))}
              title={t("Neuere Grafiktreiber gibt es beim Hersteller", "Newer graphics drivers are available from the vendor")}>{vendorLabel(g.vendor)}</button>
          {/if}
        </div>
      {:else}
        {@const u = r.u}
        <div class="row" title="{u.title}{u.installed ? ` · ${t('installiert', 'installed')}: ${de(u.installed)} ${u.installed_version}` : ''}">
          <span class="txt">{short(u.title)}</span>
          <span class="ver">{de(u.date)}</span>
          <button class="btn sm" disabled={daily.driversInstalling} onclick={(e) => install(e, [u.id])}>
            {daily.driversInstalling ? t("lädt …", "loading …") : t("Installieren", "Install")}
          </button>
        </div>
      {/if}
    {/each}
    {#if drvMore > 0}
      <button class="more" onclick={(e) => (stop(e), (drvAll = true))}>{t(`+${drvMore} weitere`, `+${drvMore} more`)}</button>
    {:else if drvAll && drvRows.length > DRV_MAX}
      <button class="more" onclick={(e) => (stop(e), (drvAll = false))}>{t("Weniger", "Less")}</button>
    {/if}
    {#if D}
      {#if D.updates == null}
        <div class="note">{t("Windows Update nicht erreichbar", "Windows Update not reachable")}</div>
      {:else if !newer.length}
        <div class="note">{t("Keine neueren Treiber über Windows Update", "No newer drivers via Windows Update")}</div>
      {/if}
      {#if olderOnes.length}
        <div class="note" title={olderOnes.map((u) => `${u.title} (${de(u.date)}, ${t("installiert", "installed")} ${de(u.installed)})`).join("\n")}>
          {t(
            `${olderOnes.length} Angebot${olderOnes.length === 1 ? "" : "e"} älter als installiert – ausgeblendet`,
            `${olderOnes.length} offer${olderOnes.length === 1 ? "" : "s"} older than installed – hidden`,
          )}
        </div>
      {/if}
      {#if D.old.length}
        <div class="note" title={D.old.map((o) => `${o.name} · ${o.provider} · ${de(o.date)}`).join("\n")}>
          {t(`${D.old.length} Treiber älter als 3 Jahre (nur zur Info)`, `${D.old.length} driver${D.old.length === 1 ? "" : "s"} older than 3 years (info only)`)}
        </div>
      {/if}
    {:else if daily.driversScanning}
      <div class="note">{t("prüft …", "checking …")}</div>
    {:else}
      <div class="note">{t("Treiber aus Windows Update und vom Grafikkarten-Hersteller", "Drivers from Windows Update and the graphics card vendor")}</div>
    {/if}
  </section>

  <section class:scrollfade={!vertical}>
    <header class="sec-head">
      <span class="ht">{t("Aufräumen", "Cleanup")}</span>
      <button class="btn sm kill" onclick={killPick} title={t("Danach auf das hängende Fenster klicken", "Then click the frozen window")}>
        {daily.killWaiting ? t("Fenster anklicken … (Esc)", "Click the window … (Esc)") : t("Hängende App beenden", "End frozen app")}
      </button>
    </header>
    {#if C}
      <div class="row">
        <span class="txt">{t("Papierkorb", "Recycle Bin")}</span><span class="ver">{bytes(C.bin_bytes)}</span>
        {#if C.bin_items}<button class="btn sm" onclick={(e) => (stop(e), call("bin_empty", {}))} title={t("Windows fragt nach", "Windows will ask")}>{t("Leeren", "Empty")}</button>{/if}
      </div>
      <div class="row">
        <span class="txt">{t("Temp-Dateien", "Temp files")}</span>
        {#if confirm !== "temp"}<span class="ver">{bytes(C.temp_bytes)}</span>{/if}
        {#if C.temp_files}<button class="btn sm" class:sure={confirm === "temp"} onclick={(e) => clean(e, "temp")}>{confirm === "temp" ? t("Wirklich löschen?", "Really delete?") : t("Löschen", "Delete")}</button>{/if}
      </div>
      <div class="row">
        <span class="txt two">{t("Downloads (alt)", "Downloads (old)")}<small>{t("älter als 30 Tage", "older than 30 days")}</small></span>
        {#if confirm !== "downloads"}<span class="ver">{bytes(C.old_dl_bytes)}</span>{/if}
        {#if C.old_dl_files}<button class="btn sm" class:sure={confirm === "downloads"} onclick={(e) => clean(e, "downloads")}>{confirm === "downloads" ? t("Wirklich löschen?", "Really delete?") : t("Löschen", "Delete")}</button>{/if}
      </div>
      {#each C.big.slice(0, 2) as b (b.path)}
        <div class="row" title={b.path}>
          <span class="txt">{b.name}</span><span class="ver">{bytes(b.bytes)}</span>
          <button class="btn sm" onclick={(e) => (stop(e), call("file_reveal", { path: b.path }))}>{t("Im Ordner", "Show in folder")}</button>
        </div>
      {/each}
      <div class="row foot">
        <span class="note txt">{t("Gelöschtes landet im Papierkorb.", "Deleted items go to the Recycle Bin.")}</span>
        <button class="iconbtn" class:spin={scanning} aria-label={t("Neu prüfen", "Check again")} title={t("Neu prüfen", "Check again")} onclick={scan}>{@render scanIcon()}</button>
      </div>
    {:else}
      <div class="note">{t("Zeigt, was Platz frisst. Gelöscht wird nur auf Klick.", "Shows what eats space. Deletes only on click.")}</div>
      <button class="btn sm start" onclick={scan}>{scanning ? t("prüft …", "checking …") : t("Prüfen", "Check")}</button>
    {/if}
  </section>

  <section class:scrollfade={!vertical}>
    <header class="sec-head">Internet</header>
    {#if N}
      <div class="row">
        <span class="dot" class:off={!N.online}></span>
        <span class="txt">{N.online ? `Online · ${N.latency_ms ?? "–"} ms` : "Offline"}</span>
      </div>
      {#if N.vpn.length}<div class="row"><span class="txt dim">VPN: {N.vpn.join(", ")}</span></div>{/if}
      <div class="btns">
        <button class="btn sm" onclick={ip}>{ipBusy ? t("lädt …", "loading …") : N.public_ip ?? t("Öffentliche IP", "Public IP")}</button>
        <button class="btn sm" onclick={speed}>{speedBusy ? t("misst …", "measuring …") : N.speed_mbit != null ? `${Math.round(N.speed_mbit)} Mbit/s` : "Speedtest"}</button>
      </div>
    {:else}
      <div class="note">{t("lädt …", "loading …")}</div>
    {/if}
    <header class="sec-head gap">{t("Geräte", "Devices")}</header>
    {#each daily.devices as d (d.name)}
      <div class="row">
        <span class="txt">{d.name}</span>
        <span class="batt" class:low={d.percent <= 15}><span style:width="{d.percent}%"></span></span>
        <span class="ver pct">{d.percent} %</span>
      </div>
    {:else}
      <div class="note">{t("Keine Bluetooth-Akkus gefunden", "No Bluetooth batteries found")}</div>
    {/each}
  </section>
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .pc {
    display: grid;
    grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.15fr) minmax(0, 0.85fr);
    gap: 14px;
    height: 100%;
    min-height: 0;
  }
  .pc.vertical {
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    align-content: start;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    min-height: 0;
  }
  .vertical section {
    min-height: auto;
  }
  .upd {
    container-type: inline-size;
  }
  .sec-head {
    justify-content: space-between;
    gap: 6px;
    flex: none;
    height: 24px;
  }
  .sec-head.gap {
    margin-top: 6px;
  }
  .ht {
    white-space: nowrap;
  }
  .hb {
    display: flex;
    gap: 4px;
    text-transform: none;
    letter-spacing: 0;
  }
  .iconbtn svg {
    width: 12px;
    height: 12px;
  }
  .spin svg {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-body, 12px);
    min-height: 24px;
    min-width: 0;
    flex: none;
  }
  .rowbtn {
    background: transparent;
    text-align: left;
    width: 100%;
    padding: 0;
    margin-top: 2px;
    border-top: 1px solid var(--edge);
  }
  .rowbtn:hover .txt {
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .txt {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .txt.two {
    display: flex;
    flex-direction: column;
    line-height: 1.2;
    padding: 2px 0;
  }
  .txt small {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
  }
  .ver {
    flex-shrink: 2;
    min-width: 0;
    max-width: 50%;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .ver b {
    color: var(--ok);
    font-weight: 600;
  }
  /* Narrow column: only the new version; the full one is in the row title. */
  @container (max-width: 300px) {
    .old {
      display: none;
    }
  }
  .dim {
    color: var(--text-dim);
  }
  .note {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    flex: none;
  }
  .foot {
    margin-top: 2px;
  }
  .more {
    align-self: flex-start;
    flex: none;
    height: 22px;
    padding: 0;
    background: transparent;
    color: var(--text-dim);
    font-size: var(--fs-small, 11px);
    font-weight: 600;
  }
  .more:hover {
    color: var(--text);
  }
  .btn.sure {
    background: var(--crit);
    color: #fff;
  }
  .btn.kill {
    background: rgba(255, 69, 58, 0.18);
    text-transform: none;
    letter-spacing: 0;
  }
  .btn.kill:hover {
    background: rgba(255, 69, 58, 0.35);
  }
  .start {
    align-self: flex-start;
    margin-top: 4px;
  }
  .btns {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 2px;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--ok);
    flex: none;
  }
  .dot.off {
    background: var(--crit);
  }
  .batt {
    width: 34px;
    height: 9px;
    border-radius: 3px;
    border: 1px solid rgba(255, 255, 255, 0.35);
    padding: 1px;
    box-sizing: border-box;
    flex: none;
    display: flex;
  }
  .batt span {
    background: var(--ok);
    border-radius: 1px;
  }
  .batt.low span {
    background: var(--crit);
  }
  .pct {
    width: 32px;
    flex: none;
    text-align: right;
  }
</style>
