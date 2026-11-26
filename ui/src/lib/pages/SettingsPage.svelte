<!-- Einstellungen in fünf Gruppen (Allgemein, Pausen, Aufnahme, Kürzel, Profil).
     Each change is saved immediately; a short ✓ confirms it. -->
<script lang="ts">
  import { typing } from "../store.svelte";
  import { daily } from "../daily.svelte";
  import { t } from "../i18n.svelte";

  let { vertical }: { vertical: boolean } = $props();

  type Group = "allgemein" | "pausen" | "aufnahme" | "kuerzel" | "profil";
  const GROUPS = $derived<[Group, string][]>([
    ["allgemein", t("Allgemein", "General")],
    ["pausen", t("Pausen", "Breaks")],
    ["aufnahme", t("Aufnahme", "Capture")],
    ["kuerzel", t("Kürzel", "Shortcuts")],
    ["profil", t("Profil", "Profile")],
  ]);
  const LANGS = $derived<[string, string][]>([
    ["auto", t("Automatisch (wie Windows)", "Automatic (like Windows)")],
    ["de", "Deutsch"],
    ["en", "English"],
  ]);
  let group = $state<Group>("allgemein");

  const S = $derived(daily.settings);
  const str = (k: string) => String(S[k] ?? "");
  const num = (k: string) => Number(S[k] ?? 0);
  const sprache = $derived(str("sprache") || "auto");

  // ✓ next to the field after a successful save; ✕ (and the old value back)
  // when Rust refused it.
  let saved = $state<string | null>(null);
  let failed = $state(false);
  let savedTimer: ReturnType<typeof setTimeout> | undefined;
  async function set(k: string, v: string | number | boolean) {
    const ok = await daily.setSetting(k, v);
    saved = k;
    failed = !ok;
    clearTimeout(savedTimer);
    savedTimer = setTimeout(() => (saved = null), ok ? 600 : 1600);
  }

  function saveText(k: string, e: Event) {
    const v = (e.target as HTMLInputElement).value.trim();
    if (v !== str(k)) set(k, v);
  }
  function saveNum(k: string, e: Event) {
    const v = Number((e.target as HTMLInputElement).value.replace(",", "."));
    if (Number.isFinite(v) && v >= 0 && v !== num(k)) set(k, v);
  }
  function toggle(e: MouseEvent, k: string) {
    e.stopPropagation();
    set(k, !S[k]);
  }

  // ---- Tastenkürzel: press the keys instead of typing them ----
  let cleared = false;
  const NAMED: Record<string, string> = {
    Space: "Space",
    Enter: "Enter",
    NumpadEnter: "Enter",
    Insert: "Insert",
    Home: "Home",
    End: "End",
    Pause: "Pause",
    PrintScreen: "Print",
  };
  /** KeyboardEvent → "Ctrl+Alt+C" (the format hotkeys.rs parses), or null. */
  function combo(e: KeyboardEvent): string | null {
    let key: string | null = null;
    if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
    else if (/^(Digit|Numpad)[0-9]$/.test(e.code)) key = e.code.slice(-1);
    else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.code)) key = e.code;
    else key = NAMED[e.code] ?? null;
    if (!key) return null;
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Win"].filter(Boolean);
    return mods.length ? [...mods, key].join("+") : null;
  }
  function hkFocus(e: FocusEvent) {
    cleared = false;
    (e.currentTarget as HTMLInputElement).value = ""; // shows "Tasten drücken …"
  }
  function hkKey(k: string, e: KeyboardEvent) {
    const el = e.currentTarget as HTMLInputElement;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      el.value = str(k);
      cleared = false;
      el.blur();
      return;
    }
    if (e.key === "Enter" && !e.ctrlKey && !e.altKey && !e.metaKey) {
      e.preventDefault();
      el.blur();
      return;
    }
    if ((e.key === "Backspace" || e.key === "Delete") && !e.ctrlKey && !e.altKey && !e.metaKey && el.selectionStart === 0 && el.selectionEnd === el.value.length) {
      e.preventDefault();
      el.value = "";
      cleared = true;
      return;
    }
    // Plain typing (also Shift+letter) still edits the field directly.
    const typingKey = !e.ctrlKey && !e.altKey && !e.metaKey && !/^F\d+$/.test(e.code);
    if (typingKey) return;
    const c = combo(e);
    if (!c) return;
    e.preventDefault();
    e.stopPropagation();
    el.value = c;
    cleared = false;
    set(k, c);
  }
  function hkBlur(k: string, e: FocusEvent) {
    const el = e.currentTarget as HTMLInputElement;
    const v = el.value.trim();
    if (!v && !cleared) {
      el.value = str(k); // nothing pressed – keep the old one
      return;
    }
    if (v !== str(k)) set(k, v);
  }

  const zentrale = $derived(str("zentrale"));
</script>

{#snippet tick(k: string)}
  {#if saved === k}
    {#if failed}<span class="tick bad" title={t("Nicht gespeichert", "Not saved")} aria-label={t("nicht gespeichert", "not saved")}>✕</span>
    {:else}<span class="tick" aria-label={t("gespeichert", "saved")}>✓</span>{/if}
  {/if}
{/snippet}

{#snippet text(k: string, label: string, placeholder = "", auto = false)}
  <label>
    <span class="lab">{label}{@render tick(k)}</span>
    <input class="field" use:typing value={str(k)} onchange={(e) => saveText(k, e)} {placeholder}
      autocomplete={auto ? "on" : "off"} spellcheck="false" />
  </label>
{/snippet}

{#snippet number(k: string, label: string)}
  <label>
    <span class="lab">{label}{@render tick(k)}</span>
    <input class="field" use:typing value={num(k)} onchange={(e) => saveNum(k, e)} inputmode="decimal" />
  </label>
{/snippet}

{#snippet hotkey(k: string, label: string)}
  <label>
    <span class="lab">{label}{@render tick(k)}</span>
    <input class="field hk" use:typing value={str(k)} placeholder={t("Tasten drücken …", "Press keys …")} spellcheck="false" autocomplete="off"
      onfocus={hkFocus} onkeydown={(e) => hkKey(k, e)} onblur={(e) => hkBlur(k, e)} />
  </label>
{/snippet}

{#snippet sw(k: string, label: string, hint = "")}
  <button class="sw" class:on={!!S[k]} role="switch" aria-checked={!!S[k]} onclick={(e) => toggle(e, k)}>
    <span class="knob"></span>
    <span class="swt">
      <span class="swl">{label}{@render tick(k)}</span>
      {#if hint}<span class="swh">{hint}</span>{/if}
    </span>
  </button>
{/snippet}

<div class="set" class:vertical>
  <div class="segrow">
    <div class="seg" role="tablist">
      {#each GROUPS as [id, label] (id)}
        <button role="tab" aria-selected={group === id} class:on={group === id}
          onclick={(e) => (e.stopPropagation(), (group = id))}>{label}</button>
      {/each}
    </div>
  </div>

  <div class="body scrollfade">
    {#if group === "allgemein"}
      <div class="stack">
        <span class="lab">{t("Sprache", "Language")}{@render tick("sprache")}</span>
        <div class="seg lang" role="radiogroup" aria-label={t("Sprache", "Language")}>
          {#each LANGS as [id, label] (id)}
            <button role="radio" aria-checked={sprache === id} class:on={sprache === id}
              onclick={(e) => (e.stopPropagation(), sprache !== id && set("sprache", id))}>{label}</button>
          {/each}
        </div>
      </div>
      {@render sw("autostart", t("Mit Windows starten", "Start with Windows"), t("Island startet nach der Anmeldung automatisch", "Island starts automatically when you sign in"))}
      <div class="grid two">
        {@render text("wetter_ort", t("Wetter-Ort", "Weather location"), t("z. B. Berlin", "e.g. London"))}
        {@render text("kalender_ics", t("Kalender (iCal-Link)", "Calendar (iCal link)"), "https://…/basic.ics")}
        {@render number("strompreis_cent", t("Strompreis (ct/kWh)", "Electricity price (ct/kWh)"))}
        {@render number("grundlast_watt", t("Grundlast PC ohne CPU/GPU (W)", "PC base load without CPU/GPU (W)"))}
      </div>
      <div class="info" title={t("Steht in %APPDATA%\\Island\\settings.json („zentrale“)", "Set in %APPDATA%\\Island\\settings.json (\"zentrale\")")}>
        {t("Zentrale", "Hub")}: <span>{zentrale || t("Standardordner", "Default folder")}</span>
      </div>
    {:else if group === "pausen"}
      <div class="grid two">
        <div class="stack">
          <div class="sec-head">{t("Pausen", "Breaks")}</div>
          {@render sw("pausen_augen", t("Augenpause alle 20 min", "Eye break every 20 min"))}
          {@render sw("pausen_aufstehen", t("Aufstehen jede Stunde", "Stand up every hour"))}
          {@render sw("pausen_trinken", t("Trinken alle 90 min", "Drink every 90 min"))}
        </div>
        <div class="stack">
          <div class="sec-head">{t("Spiele", "Games")}</div>
          {@render sw("spiel_fokus", t("Beim Spielen nur Kritisches melden", "Only critical alerts while gaming"))}
          {@render sw("spiel_energieplan", t("Beim Spielen Höchstleistung", "High performance while gaming"), t("Schaltet den Energieplan um und danach zurück", "Switches the power plan, then back"))}
        </div>
      </div>
    {:else if group === "aufnahme"}
      <div class="grid two">
        <div class="stack">
          {@render sw("aufnahmen_speichern", t("Screenshots auch als Datei speichern", "Also save screenshots as files"), t("In Bilder\\Island – dann gibt es „An Claude“", "In Pictures\\Island – enables \"To Claude\""))}
        </div>
        <div class="stack">
          {@render sw("replay_aktiv", t("Sofort-Wiederholung aktiv", "Instant replay on"), t("Hält die letzten Sekunden im Speicher", "Keeps the last seconds in memory"))}
          {@render number("replay_sekunden", t("Länge (Sekunden)", "Length (seconds)"))}
        </div>
        <div class="stack">
          {@render sw("quickshare_aktiv", "Quick Share", t("Android-Handys im WLAN sehen diesen PC beim Teilen", "Android phones on your Wi-Fi see this PC when sharing"))}
          {@render text("quickshare_name", t("Name auf dem Handy", "Name on the phone"), t("Gerätename von Windows", "Windows device name"))}
        </div>
      </div>
    {:else if group === "kuerzel"}
      <div class="grid two">
        {@render hotkey("hotkey_palette", t("Befehlsleiste", "Command bar"))}
        {@render hotkey("hotkey_claude", t("Markierten Text an Claude", "Selected text to Claude"))}
        {@render hotkey("hotkey_browser", t("Browser-Assistent", "Browser assistant"))}
        {@render hotkey("hotkey_replay", t("Sofort-Wiederholung speichern", "Save instant replay"))}
      </div>
      <div class="info">{t("Feld anklicken, Tasten drücken. Esc bricht ab, Rücktaste leert.", "Click a field, press the keys. Esc cancels, Backspace clears.")}</div>
    {:else}
      <div class="grid four">
        {@render text("profil_name", "Name")}
        {@render text("profil_email", t("E-Mail", "Email"))}
        {@render text("profil_telefon", t("Telefon", "Phone"))}
        {@render text("profil_strasse", t("Straße und Nr.", "Street and no."))}
        {@render text("profil_plz", t("PLZ", "Postcode"))}
        {@render text("profil_ort", t("Ort", "City"))}
        {@render text("profil_land", t("Land", "Country"))}
      </div>
      {@render sw("profil_firma_zentrale", t("Firmendaten aus der Zentrale", "Company data from the hub"), t("Firma, Anschrift, Telefon, E-Mail, Web", "Company, address, phone, email, web"))}
      <div class="info">{t("Für Formulare im Browser-Assistenten. Passwörter, Bank-, Ausweis- und Steuerdaten gibt Island nie weiter.", "For forms in the browser assistant. Island never passes on passwords, bank, ID or tax data.")}</div>
    {/if}
  </div>
</div>

<style>
  /* Last row stays clear of the fade at the bottom of .scrollfade. */
  .scrollfade {
    padding-bottom: 14px;
    box-sizing: border-box;
  }
  .set {
    display: flex;
    flex-direction: column;
    gap: 8px;
    height: 100%;
    min-height: 0;
    min-width: 0;
  }
  .segrow {
    flex: none;
    min-width: 0;
  }
  .vertical .seg {
    display: flex;
    flex-wrap: wrap;
    border-radius: 12px;
  }
  .seg.lang {
    align-self: flex-start;
  }
  .vertical .seg > button {
    padding: 0 8px;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .grid {
    display: grid;
    gap: 6px 14px;
    align-items: start;
  }
  .grid.two {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .grid.four {
    grid-template-columns: repeat(4, minmax(0, 1fr));
  }
  .vertical .grid {
    grid-template-columns: minmax(0, 1fr);
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .info {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    flex: none;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .vertical .info {
    white-space: normal;
  }
  .info span {
    color: var(--text);
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .lab {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .field {
    width: 100%;
    min-width: 0;
    outline: none;
    border: 1px solid transparent;
  }
  .field:focus {
    border-color: rgba(255, 255, 255, 0.3);
  }
  .hk {
    font-variant-numeric: tabular-nums;
  }
  .tick {
    color: var(--ok);
    font-weight: 700;
    font-size: var(--fs-small, 11px);
  }
  .tick.bad {
    color: var(--crit);
  }
  .sw {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    background: transparent;
    color: var(--text-dim);
    font-size: var(--fs-body, 12px);
    text-align: left;
    padding: 3px 0;
    min-width: 0;
  }
  .sw.on {
    color: var(--text);
  }
  .swt {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .swl {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .swh {
    font-size: var(--fs-small, 11px);
    color: var(--text-dim);
  }
  .knob {
    width: 26px;
    height: 15px;
    margin-top: 1px;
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
  .sw.on .knob {
    background: var(--ok);
  }
  .sw.on .knob::after {
    transform: translateX(11px);
  }
</style>
