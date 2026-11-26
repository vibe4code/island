<!-- Tresor: store an API key in Bitwarden Secrets Manager through the
     Zentrale's script. The value lives only in this component's local state,
     is masked, never logged or copied, and cleared right after saving.
     Only key NAMES are ever listed – never values. -->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { call, typing } from "../store.svelte";
  import { t } from "../i18n.svelte";

  let { vertical }: { vertical: boolean } = $props();

  type KeyName = { project: string; key: string };

  let available = $state(true);
  let projects = $state<string[]>([]);
  let project = $state("");
  let key = $state("");
  let value = $state("");
  let names = $state<KeyName[] | null>(null);
  let loading = $state(false);
  let busy = $state(false);
  let confirm = $state<string | null>(null);
  let result = $state<{ ok: boolean; text: string } | null>(null);

  const KEY_RE = /^[A-Z0-9]+(?:_[A-Z0-9]+)*__[A-Z0-9]+(?:_[A-Z0-9]+)*$/;
  const keyOk = $derived(KEY_RE.test(key));
  const canSave = $derived(!busy && !!project && keyOk && value.length > 0);
  const projectNames = $derived((names ?? []).filter((n) => n.project === project).map((n) => n.key));

  onMount(async () => {
    const info = await call<{ available: boolean; projects: string[] }>("vault_info", {});
    if (info) {
      available = info.available;
      projects = info.projects;
    } else {
      projects = ["server-infra", "business", "kunden"]; // browser preview
    }
    project = projects[0] ?? "";
    if (available) loadNames();
  });

  // Never keep the secret around longer than needed.
  onDestroy(() => (value = ""));

  async function loadNames() {
    loading = true;
    names = (await call<KeyName[]>("vault_list", {})) ?? null;
    if (names == null && !("__TAURI_INTERNALS__" in window)) {
      // Browser preview: example names (never values) so the layout can be checked.
      names = ["FAL__API_KEY", "HETZNER__API_TOKEN", "CLOUDFLARE__DNS_TOKEN", "BACKUP__S3_KEY"].map((key) => ({ project: projects[0] ?? "", key }));
    }
    loading = false;
  }

  async function save(e: MouseEvent, overwrite = false) {
    e.stopPropagation();
    if (!canSave) return;
    result = null;
    if (!overwrite) {
      busy = true;
      if (names == null) await loadNames();
      busy = false;
      const exists = names?.some((n) => n.project === project && n.key === key);
      if (exists || names == null) {
        confirm = exists
          ? t(`${key} gibt es in „${project}“ schon – überschreiben?`, `${key} already exists in "${project}" – overwrite?`)
          : t(
              "Die Liste ließ sich nicht prüfen. Falls der Key schon existiert, wird er überschrieben.",
              "Couldn't check the list. If the key already exists, it will be overwritten.",
            );
        return;
      }
    }
    confirm = null;
    busy = true;
    const v = value;
    value = ""; // cleared immediately, whatever happens next
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const r = await invoke<"created" | "updated">("vault_save", { key, value: v, project });
      result = {
        ok: true,
        text:
          r === "created"
            ? t(`${key} wurde in „${project}“ angelegt und geprüft.`, `${key} was created in "${project}" and verified.`)
            : t(`${key} wurde in „${project}“ aktualisiert und geprüft.`, `${key} was updated in "${project}" and verified.`),
      };
      key = "";
      await loadNames(); // list is stale now
    } catch (err) {
      result = { ok: false, text: String(err) };
    } finally {
      busy = false;
    }
  }
</script>

<div class="vault" class:vertical>
  {#if !available}
    <div class="blank">
      <div class="btitle">{t("Tresor ist nicht eingerichtet", "Vault is not set up")}</div>
      <div class="dim" title={t("Pfad steht in %APPDATA%\\Island\\settings.json („zentrale_tresor“)", "Path is set in %APPDATA%\\Island\\settings.json (\"zentrale_tresor\")")}>{t("Er braucht die Zentrale mit ihrem Tresor-Skript.", "It needs the hub with its vault script.")}</div>
    </div>
  {:else}
    <div class="intro">{t("API-Schlüssel sicher in Bitwarden ablegen – der Wert wird nie angezeigt oder kopiert.", "Store API keys safely in Bitwarden – the value is never shown or copied.")}</div>
    <div class="form">
      <label class="proj">
        <span>{t("Projekt", "Project")}</span>
        <span class="sel">
          <select class="field" use:typing bind:value={project}>
            {#each projects as p}<option value={p}>{p}</option>{/each}
          </select>
          <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M3 4.5l3 3 3-3" /></svg>
        </span>
      </label>
      <label class="grow">
        <span>Name</span>
        <input class="field" use:typing bind:value={key} placeholder="FAL__API_KEY" spellcheck="false" autocomplete="off"
          oninput={() => (key = key.toUpperCase())} class:bad={key.length > 0 && !keyOk} />
        <span class="hint" class:warn={key.length > 0 && !keyOk}>{t("z. B. STRIPE__LESE_KEY", "e.g. STRIPE__READ_KEY")}</span>
      </label>
      <label class="grow">
        <span>{t("Wert", "Value")}</span>
        <input class="field" use:typing type="password" bind:value placeholder="••••••••" spellcheck="false"
          autocomplete="new-password" data-1p-ignore data-lpignore="true" />
        <span class="hint">&nbsp;</span>
      </label>
      <button class="btn primary save" disabled={!canSave} onclick={(e) => save(e)}>{busy ? t("speichert …", "saving …") : t("Speichern", "Save")}</button>
    </div>

    {#if confirm}
      <div class="msg warn">
        <span>{confirm}</span>
        <button class="btn sm danger" onclick={(e) => save(e, true)}>{t("Überschreiben", "Overwrite")}</button>
        <button class="btn sm" onclick={(e) => (e.stopPropagation(), (confirm = null))}>{t("Abbrechen", "Cancel")}</button>
      </div>
    {:else if result}
      <div class="msg" class:ok={result.ok} class:err={!result.ok}>{result.text}</div>
    {/if}

    <div class="names">
      <header class="sec-head">{t(`Vorhanden in ${project}`, `Existing in ${project}`)}</header>
      <div class="chips scrollfade">
        {#each projectNames as n}
          <button class="chip" class:picked={n === key} title={t("Namen übernehmen", "Use name")}
            onclick={(e) => (e.stopPropagation(), (key = n), (result = null))}>{n}</button>
        {:else}
          <span class="dim">{loading ? t("lädt …", "loading …") : names == null ? t("Liste nicht verfügbar", "List not available") : t("Noch keine Schlüssel", "No keys yet")}</span>
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .vault {
    display: flex;
    flex-direction: column;
    gap: 6px;
    height: 100%;
    min-height: 0;
    min-width: 0;
    overflow-y: auto;
  }
  .blank {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 100%;
    text-align: center;
  }
  .btitle {
    font-size: var(--fs-title, 14px);
    font-weight: 600;
  }
  .intro {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    flex: none;
  }
  .form {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    flex: none;
  }
  .vertical .form {
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .proj {
    flex: 0 1 150px;
  }
  .vertical .proj {
    flex: none;
  }
  .grow {
    flex: 1;
  }
  label > span:first-child {
    font-size: var(--fs-caption, 10px);
    font-weight: 500;
    letter-spacing: 0.07em;
    text-transform: uppercase;
    color: var(--text-dim);
  }
  .field {
    width: 100%;
    min-width: 0;
    height: 28px;
    font-size: var(--fs-body, 12px);
    outline: none;
    border: 1px solid transparent;
  }
  .field:focus {
    border-color: rgba(255, 255, 255, 0.3);
  }
  .sel {
    position: relative;
    display: block;
  }
  select {
    appearance: none;
    -webkit-appearance: none;
    color-scheme: dark;
    padding-right: 26px;
    cursor: pointer;
  }
  select option {
    background: #111;
    color: var(--text);
  }
  .sel svg {
    position: absolute;
    right: 9px;
    top: 50%;
    width: 12px;
    height: 12px;
    translate: 0 -50%;
    fill: none;
    stroke: var(--text-dim);
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
    pointer-events: none;
  }
  input.bad {
    border-color: var(--warn);
  }
  .hint {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .hint.warn {
    color: var(--warn);
  }
  .vertical label:not(.grow) .hint,
  .vertical .grow:last-of-type .hint {
    display: none;
  }
  .save {
    margin-top: 17px;
    height: 28px;
    border-radius: 14px;
    padding: 0 14px;
  }
  .vertical .save {
    margin-top: 4px;
  }
  .msg {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--fs-small, 11px);
    padding: 6px 10px;
    border-radius: 9px;
    background: rgba(255, 255, 255, 0.06);
    flex-wrap: wrap;
    flex: none;
  }
  .msg span {
    flex: 1;
    min-width: 0;
  }
  .ok {
    color: var(--ok);
  }
  .err {
    color: var(--crit);
  }
  .warn {
    color: var(--warn);
  }
  .names {
    min-height: 0;
    display: flex;
    flex-direction: column;
    flex: 1;
  }
  .names .sec-head {
    flex: none;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    display: block;
    line-height: 22px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-content: flex-start;
    gap: 4px;
    min-height: 0;
  }
  .chip {
    height: 22px;
    font-size: var(--fs-small, 11px);
    padding: 0 8px;
    border-radius: 6px;
    background: rgba(255, 255, 255, 0.07);
    color: var(--text);
    font-variant-numeric: tabular-nums;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip:hover {
    background: rgba(255, 255, 255, 0.16);
  }
  .chip.picked {
    background: rgba(255, 255, 255, 0.22);
  }
  .dim {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
  }
</style>
