<!-- Befehlsleiste: rechnen, umrechnen, Island-Befehle (max. 3), Apps &
     Dateien, Erinnerung anlegen, im Web suchen. ↑/↓ wählen, Enter ausführen,
     Esc schließt. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { call } from "./store.svelte";
  import { calc, convert, formatNumber, looksLikeCurrency } from "./calc";
  import { daily } from "./daily.svelte";
  import type { PaletteHit } from "./types";
  import { t as tr } from "./i18n.svelte";

  /** Display name of a command group (the group keys stay German). */
  const groupLabel = (g?: string) =>
    g == null
      ? undefined
      : ({ Aufnahme: tr("Aufnahme", "Capture"), Modus: tr("Modus", "Mode"), Seite: tr("Seite", "Page") } as Record<string, string>)[g] ?? g;

  type Cmd = { id: string; label: string; keys: string; group?: string; icon?: string };
  let { commands, onCommand, onClose, vertical }: {
    commands: Cmd[];
    onCommand: (id: string) => void;
    onClose: () => void;
    vertical: boolean;
  } = $props();

  /** `icon` is a one-character glyph, `d` an SVG path (16×16, stroked). */
  type Row = { key: string; icon: string; d?: string; title: string; sub: string; run: () => void | Promise<void> };

  const RECENT_KEY = "island.palette.recent";
  const ROW_H = 30;
  const maxRows = $derived(vertical ? 14 : 9);

  let q = $state("");
  let sel = $state(0);
  let hits = $state<PaletteHit[]>([]);
  let rates = $state<[string, number][] | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  let rowEls = $state<HTMLElement[]>([]);
  let recent = $state<string[]>(loadRecent());
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  function loadRecent(): string[] {
    try {
      const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
      return Array.isArray(v) ? v.filter((x) => typeof x === "string").slice(0, 3) : [];
    } catch {
      return [];
    }
  }
  function remember(id: string) {
    const next = [id, ...recent.filter((x) => x !== id)].slice(0, 3);
    recent = next;
    try {
      localStorage.setItem(RECENT_KEY, JSON.stringify(next));
    } catch {
      /* storage blocked: the list only lives until the palette closes */
    }
  }

  $effect(() => {
    const text = q;
    clearTimeout(searchTimer);
    if (text.trim().length < 2) {
      hits = [];
      return;
    }
    searchTimer = setTimeout(async () => {
      hits = (await call<PaletteHit[]>("palette_search", { q: text })) ?? [];
    }, 120);
    if (!rates && looksLikeCurrency(text)) {
      call<[string, number][]>("fx_rates", {}).then((r) => (rates = r ?? null));
    }
  });

  const done = (msg?: string) => {
    if (msg) call("clip_set_text", { text: msg });
    onClose();
  };

  const cmdRow = (c: Cmd, sub?: string): Row => ({
    key: c.id,
    icon: "›",
    d: c.icon,
    title: c.label,
    sub: sub ?? groupLabel(c.group) ?? tr("Befehl", "Command"),
    run: () => {
      remember(c.id);
      onCommand(c.id);
    },
  });

  /** Every token must start a word in label or keys ("bild kop" finds
   *  "Ganzen Bildschirm kopieren"); a plain substring is the fallback. */
  function matches(c: Cmd, low: string, tokens: string[]): boolean {
    const words = `${c.label} ${c.keys}`.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
    if (tokens.every((t) => words.some((w) => w.startsWith(t)))) return true;
    return c.label.toLowerCase().includes(low) || c.keys.toLowerCase().includes(low);
  }

  /** Empty field: recently used, the Claude commands, then a mix of every group. */
  const startRows = $derived.by(() => {
    const out: Row[] = [];
    const seen = new Set<string>();
    const add = (c: Cmd | undefined, sub?: string) => {
      if (!c || seen.has(c.id)) return;
      seen.add(c.id);
      out.push(cmdRow(c, sub));
    };
    for (const id of recent) add(commands.find((c) => c.id === id), tr("Zuletzt", "Recent"));
    if (!commands.some((c) => c.group)) {
      commands.slice(0, 7).forEach((c) => add(c));
      return out;
    }
    commands.filter((c) => c.group === "Claude").forEach((c) => add(c));
    const PER: [string, number][] = [["Aufnahme", 2], ["Modus", 1], ["System", 2], ["Seite", 1]];
    for (const [g, n] of PER) {
      commands
        .filter((c) => c.group === g && !seen.has(c.id))
        .slice(0, n)
        .forEach((c) => add(c));
    }
    return out;
  });

  const rows: Row[] = $derived.by(() => {
    const t = q.trim();
    if (!t) return startRows;
    const out: Row[] = [];
    const value = calc(t);
    if (value != null) {
      const s = formatNumber(value);
      out.push({ key: "calc", icon: "=", title: s, sub: tr("Ergebnis kopieren", "Copy result"), run: () => done(s) });
    }
    const conv = convert(t, rates);
    if (conv) {
      out.push({ key: "conv", icon: "⇄", title: conv.text, sub: conv.currency ? tr("EZB-Kurs · kopieren", "ECB rate · copy") : tr("kopieren", "copy"), run: () => done(conv.text) });
    }
    if (/^(in\s+[\d,.]+\s*\w+|(um|at)\s+\d|(morgen|tomorrow)\s)/i.test(t)) {
      out.push({
        key: "rem",
        icon: "⏰",
        title: tr(`Erinnerung: ${t}`, `Reminder: ${t}`),
        sub: tr("Enter zum Anlegen", "Enter to create"),
        run: async () => {
          await call("reminder_add", { text: t });
          onClose();
        },
      });
    }
    const low = t.toLowerCase();
    const tokens = low.split(/\s+/).filter(Boolean);
    commands
      .filter((c) => matches(c, low, tokens))
      .slice(0, 3)
      .forEach((c) => out.push(cmdRow(c)));
    for (const h of hits) {
      out.push({
        key: h.path,
        icon: h.kind === "app" ? "◆" : "▤",
        title: h.title,
        sub: h.kind === "app" ? "App" : tr("Datei", "File"),
        run: async () => {
          await call("palette_open", { path: h.path });
          onClose();
        },
      });
    }
    out.push({
      key: "web",
      icon: "⌕",
      title: tr(`„${t}“ im Web suchen`, `Search the web for “${t}”`),
      sub: "Web",
      run: async () => {
        await call("web_search", { q: t });
        onClose();
      },
    });
    return out;
  });

  $effect(() => {
    daily.paletteRows = Math.min(rows.length, maxRows);
    if (sel >= rows.length) sel = 0;
  });
  $effect(() => {
    rowEls[sel]?.scrollIntoView({ block: "nearest" });
  });

  function key(e: KeyboardEvent) {
    if (e.key === "ArrowDown") {
      sel = (sel + 1) % Math.max(rows.length, 1);
      e.preventDefault();
    } else if (e.key === "ArrowUp") {
      sel = (sel - 1 + rows.length) % Math.max(rows.length, 1);
      e.preventDefault();
    } else if (e.key === "Enter") {
      rows[sel]?.run();
      e.preventDefault();
    } else if (e.key === "Escape") {
      onClose();
    }
  }

  onMount(() => {
    call("set_input_focus", { on: true }).then(() => input?.focus({ preventScroll: true }));
    return () => void call("set_input_focus", { on: false });
  });
</script>

<div class="pal">
  <div class="field">
    <svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5 14 14" /></svg>
    <input bind:this={input} bind:value={q} onkeydown={key} spellcheck="false" autocomplete="off"
      placeholder={vertical ? tr("Rechnen, App, Befehl …", "Math, app, command …") : tr("Rechnen, umrechnen, App starten, Befehl …", "Calculate, convert, launch app, command …")} />
    <kbd>Esc</kbd>
  </div>
  <div class="rows" style:max-height="{maxRows * ROW_H}px">
    {#each rows as r, i (r.key)}
      <button class="row" class:on={i === sel} bind:this={rowEls[i]} onmouseenter={() => (sel = i)}
        onclick={(e) => (e.stopPropagation(), r.run())}>
        <span class="ic">
          {#if r.d}<svg viewBox="0 0 16 16" aria-hidden="true"><path d={r.d} /></svg>{:else}{r.icon}{/if}
        </span>
        <span class="t">{r.title}</span>
        <span class="s">{r.sub}</span>
      </button>
    {/each}
  </div>
  <div class="hint">{vertical ? "↑↓ · Enter · Esc" : tr("↑↓ wählen · Enter ausführen · Esc schließen", "↑↓ select · Enter run · Esc close")}</div>
</div>

<style>
  .pal {
    display: flex;
    flex-direction: column;
    gap: 8px;
    height: 100%;
    min-height: 0;
  }
  .field {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 40px;
    padding: 0 12px;
    border-radius: 14px;
    background: rgba(255, 255, 255, 0.07);
    flex: none;
  }
  .field svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: var(--text-dim);
    stroke-width: 1.6;
    stroke-linecap: round;
    flex: none;
  }
  input {
    flex: 1;
    min-width: 0;
    background: transparent;
    border: 0;
    outline: none;
    color: var(--text);
    font: inherit;
    font-family: var(--font-display);
    font-size: 16px;
  }
  kbd {
    font: inherit;
    font-size: var(--fs-caption, 11px);
    color: var(--text-dim);
    border: 1px solid var(--edge);
    border-radius: 5px;
    padding: 1px 5px;
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: none;
    height: 28px;
    padding: 0 10px;
    border-radius: 9px;
    background: transparent;
    text-align: left;
    font-size: var(--fs-body, 13px);
    width: 100%;
  }
  .row.on {
    background: rgba(255, 255, 255, 0.12);
  }
  .ic {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    color: var(--text-dim);
    flex: none;
  }
  .ic svg {
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .row.on .ic {
    color: var(--text);
  }
  .t {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .s {
    flex: none;
    font-size: var(--fs-caption, 11px);
    color: var(--text-dim);
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hint {
    flex: none;
    height: 14px;
    line-height: 14px;
    margin-top: -2px;
    padding: 0 10px;
    font-size: var(--fs-caption, 11px);
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
