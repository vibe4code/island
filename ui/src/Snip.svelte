<!-- Selection overlay on one monitor, showing the frozen screen.
     Modes: rectangle (drag), window (hover + click), freeform (draw),
     full screen (one click). Esc or right click cancels. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { call } from "./lib/store.svelte";
  import { t } from "./lib/i18n.svelte";

  type Mode = "rect" | "window" | "free" | "full" | "pick";
  type R = { x: number; y: number; w: number; h: number };
  type Info = {
    purpose: "image" | "video" | "monitor" | "text" | "color";
    width: number;
    height: number;
    windows: { rect: R; title: string }[];
  };

  let info = $state<Info | null>(null);
  let mode = $state<Mode>("rect");
  let mon = 0;
  let imgSrc = $state("");
  let busy = false;

  // All geometry below is in CSS px; `dpr` converts to physical px for Rust.
  const dpr = window.devicePixelRatio || 1;
  let cursor = $state({ x: -100, y: -100 });
  let dragStart = $state<{ x: number; y: number } | null>(null);
  let lasso = $state<[number, number][]>([]);

  const video = $derived(info?.purpose === "video");
  const colorPick = $derived(info?.purpose === "color");
  const TITLES: Record<string, string> = $derived({
    image: t("Ausschnitt", "Snip"),
    video: "● Video",
    text: t("Text erkennen", "Recognize text"),
    color: t("Farbe", "Color"),
  });

  // Pixel access for the color loupe (snip:// serves the frame with CORS).
  let pixels: CanvasRenderingContext2D | null = null;
  function loadPixels(img: HTMLImageElement) {
    const c = document.createElement("canvas");
    c.width = img.naturalWidth;
    c.height = img.naturalHeight;
    const ctx = c.getContext("2d", { willReadFrequently: true });
    ctx?.drawImage(img, 0, 0);
    pixels = ctx;
    drawLoupe();
  }
  const LOUPE = 11; // pixels per side
  let loupe = $state<HTMLCanvasElement | null>(null);
  let hex = $state("");
  function drawLoupe() {
    if (!colorPick || !pixels || !loupe) return;
    const px = Math.round(cursor.x * dpr);
    const py = Math.round(cursor.y * dpr);
    const half = (LOUPE - 1) / 2;
    const data = pixels.getImageData(px - half, py - half, LOUPE, LOUPE);
    const ctx = loupe.getContext("2d")!;
    const cell = loupe.width / LOUPE;
    ctx.imageSmoothingEnabled = false;
    for (let y = 0; y < LOUPE; y++)
      for (let x = 0; x < LOUPE; x++) {
        const i = (y * LOUPE + x) * 4;
        ctx.fillStyle = `rgb(${data.data[i]},${data.data[i + 1]},${data.data[i + 2]})`;
        ctx.fillRect(x * cell, y * cell, cell, cell);
      }
    ctx.strokeStyle = "#fff";
    ctx.lineWidth = 2;
    ctx.strokeRect(half * cell, half * cell, cell, cell);
    const c = (half * LOUPE + half) * 4;
    hex = "#" + [0, 1, 2].map((k) => data.data[c + k].toString(16).padStart(2, "0")).join("").toUpperCase();
  }
  $effect(() => {
    void cursor;
    drawLoupe();
  });
  /** Multi-monitor "Bildschirm": just pick which monitor. */
  const picker = $derived(info?.purpose === "monitor");
  /** Cursor is on this monitor's overlay. */
  let inside = $state(false);
  const MODES = $derived(
    (
      [
        ["rect", t("Rechteck", "Rectangle"), "M3 3h10v10H3z"],
        ["window", t("Fenster", "Window"), "M2.5 3.5h11v9h-11zM2.5 6h11"],
        ["free", t("Freiform", "Freeform"), "M3 11c0-5 3-8 6-7s4 4 2 6-6 1-4-2"],
        ["full", t("Vollbild", "Full screen"), "M2 5V2h3M11 2h3v3M14 11v3h-3M5 14H2v-3"],
      ] as const
    ).filter(([m]) => !(video && m === "free")),
  );

  const winRects = $derived(
    (info?.windows ?? []).map((w) => ({
      title: w.title,
      r: { x: w.rect.x / dpr, y: w.rect.y / dpr, w: w.rect.w / dpr, h: w.rect.h / dpr },
    })),
  );
  const hoverWin = $derived(
    mode === "window"
      ? winRects.find(
          ({ r }) => cursor.x >= r.x && cursor.x < r.x + r.w && cursor.y >= r.y && cursor.y < r.y + r.h,
        )
      : undefined,
  );

  /** Current selection rectangle (CSS px) for rect/window modes. */
  const sel: R | null = $derived.by(() => {
    if (mode === "rect" && dragStart) {
      const x = Math.min(dragStart.x, cursor.x);
      const y = Math.min(dragStart.y, cursor.y);
      return { x, y, w: Math.abs(cursor.x - dragStart.x), h: Math.abs(cursor.y - dragStart.y) };
    }
    if (mode === "window" && hoverWin) return hoverWin.r;
    return null;
  });

  const lassoPath = $derived(
    lasso.length ? "M" + lasso.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join("L") + "Z" : "",
  );
  const W = window.innerWidth;
  const H = window.innerHeight;
  /** Dim everything, cut the selection out (even-odd). */
  const dimPath = $derived.by(() => {
    const outer = `M0,0H${W}V${H}H0Z`;
    if (picker) return inside ? "" : outer;
    if (sel && sel.w > 0 && sel.h > 0) return `${outer} M${sel.x},${sel.y}h${sel.w}v${sel.h}h${-sel.w}Z`;
    if (lassoPath) return `${outer} ${lassoPath}`;
    return outer;
  });

  const phys = (v: number) => Math.round(v * dpr);
  const label = $derived.by(() => {
    if (sel) return `${phys(sel.w)} × ${phys(sel.h)}`;
    return "";
  });

  async function finish(r: R, path?: [number, number][]) {
    if (busy) return;
    if (mode !== "pick" && (r.w < 4 || r.h < 4)) return;
    busy = true;
    await call("snip_finish", {
      rect: { x: phys(r.x), y: phys(r.y), w: phys(r.w), h: phys(r.h) },
      lasso: path?.map(([x, y]) => [x * dpr, y * dpr]) ?? null,
    });
  }

  const cancel = () => call("snip_cancel", {});

  function down(e: PointerEvent) {
    if (e.button === 2) return cancel();
    if (e.button !== 0) return;
    (e.target as Element).setPointerCapture?.(e.pointerId);
    cursor = { x: e.clientX, y: e.clientY };
    if (mode === "rect") dragStart = { ...cursor };
    if (mode === "free") lasso = [[e.clientX, e.clientY]];
  }
  function move(e: PointerEvent) {
    cursor = { x: e.clientX, y: e.clientY };
    if (mode === "free" && lasso.length && e.buttons & 1) {
      const [lx, ly] = lasso[lasso.length - 1];
      if (Math.hypot(e.clientX - lx, e.clientY - ly) > 2) lasso = [...lasso, [e.clientX, e.clientY]];
    }
  }
  function up() {
    if (mode === "rect" && sel) {
      const r = sel;
      dragStart = null;
      finish(r);
    } else if (mode === "window" && hoverWin) {
      finish(hoverWin.r);
    } else if (mode === "free" && lasso.length > 2) {
      const xs = lasso.map((p) => p[0]);
      const ys = lasso.map((p) => p[1]);
      const x = Math.min(...xs);
      const y = Math.min(...ys);
      finish({ x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y }, lasso);
    } else if (mode === "full") {
      finish({ x: 0, y: 0, w: W, h: H });
    } else if (mode === "pick") {
      finish({ x: cursor.x, y: cursor.y, w: 1 / dpr, h: 1 / dpr });
    }
    dragStart = null;
  }

  function pick(m: Mode) {
    mode = m;
    lasso = [];
    dragStart = null;
  }

  onMount(() => {
    mon = Number((window as any).__TAURI_INTERNALS__?.metadata?.currentWindow?.label?.split("-")[1] ?? 0);
    imgSrc = `http://snip.localhost/frame/${mon}?t=${Date.now()}`;
    call<Info>("snip_info", {}).then((i) => {
      info = i ?? null;
      if (info?.purpose === "monitor") mode = "full";
      if (info?.purpose === "color") mode = "pick";
    });
    const enter = () => (inside = true);
    const leave = () => (inside = false);
    document.documentElement.addEventListener("pointerenter", enter);
    document.documentElement.addEventListener("pointerleave", leave);
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") cancel();
      const n = ["1", "2", "3", "4"].indexOf(e.key);
      if (n >= 0 && MODES[n]) pick(MODES[n][0]);
    };
    window.addEventListener("keydown", key);
    window.addEventListener("contextmenu", (e) => e.preventDefault());
    return () => window.removeEventListener("keydown", key);
  });
</script>

<div class="stage" class:crosshair={mode !== "window" && mode !== "full"}>
  {#if imgSrc}<img src={imgSrc} alt="" draggable="false" crossorigin="anonymous" onload={(e) => loadPixels(e.currentTarget as HTMLImageElement)} />{/if}

  <svg
    width={W}
    height={H}
    role="presentation"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
  >
    <path d={dimPath} fill-rule="evenodd" class="dim" />
    {#if sel && sel.w > 0}
      <rect x={sel.x} y={sel.y} width={sel.w} height={sel.h} class="outline" class:rec={video} />
    {/if}
    {#if lassoPath}
      <path d={lassoPath} class="outline" />
    {/if}
    {#if picker && inside}
      <rect x="2" y="2" width={W - 4} height={H - 4} class="outline pick" />
    {/if}
    {#if (mode === "rect" && !dragStart) || mode === "pick"}
      <line x1={cursor.x} y1="0" x2={cursor.x} y2={H} class="guide" />
      <line x1="0" y1={cursor.y} x2={W} y2={cursor.y} class="guide" />
    {/if}
  </svg>

  {#if colorPick && inside}
    <div class="loupe" style:left="{cursor.x + 24}px" style:top="{cursor.y + 24}px">
      <canvas bind:this={loupe} width="132" height="132"></canvas>
      <div class="hex"><span class="swatch" style:background={hex}></span>{hex}</div>
    </div>
  {/if}

  {#if label && sel}
    <div class="size" style:left="{sel.x}px" style:top="{Math.max(sel.y - 30, 6)}px">
      {label}{#if mode === "window" && hoverWin}<span class="wt"> · {hoverWin.title}</span>{/if}
    </div>
  {/if}

  <div class="bar" role="toolbar">
    {#if picker}
      <span class="what pickhint">{inside ? t(`Klicken: diesen Monitor kopieren · ${phys(W)} × ${phys(H)}`, `Click to copy this monitor · ${phys(W)} × ${phys(H)}`) : t("Monitor wählen", "Choose a monitor")}</span>
    {:else}
      <span class="what" class:rec={video}>{TITLES[info?.purpose ?? "image"]}</span>
    {/if}
    {#each picker || colorPick ? [] : MODES as [m, text, d], i (m)}
      <button class:on={mode === m} onclick={() => (m === "full" ? finish({ x: 0, y: 0, w: W, h: H }) : pick(m))}
        title="{text} ({i + 1})">
        <svg viewBox="0 0 16 16" aria-hidden="true"><path {d} /></svg>{text}
      </button>
    {/each}
    <button class="close" onclick={cancel} title={t("Abbrechen (Esc)", "Cancel (Esc)")}>✕</button>
  </div>
</div>

<style>
  :global(body) {
    background: #000 !important;
  }
  .stage {
    position: fixed;
    inset: 0;
    overflow: hidden;
    user-select: none;
  }
  .stage.crosshair svg {
    cursor: crosshair;
  }
  img {
    position: absolute;
    inset: 0;
    width: 100vw;
    height: 100vh;
    pointer-events: none;
  }
  svg {
    position: absolute;
    inset: 0;
    touch-action: none;
  }
  .dim {
    fill: rgba(0, 0, 0, 0.45);
  }
  .outline {
    fill: none;
    stroke: #fff;
    stroke-width: 1.5;
    vector-effect: non-scaling-stroke;
  }
  .loupe {
    position: absolute;
    pointer-events: none;
    background: #000;
    border: 1px solid var(--edge);
    border-radius: 14px;
    padding: 6px;
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.5);
  }
  .loupe canvas {
    display: block;
    width: 132px;
    height: 132px;
    border-radius: 9px;
    image-rendering: pixelated;
  }
  .hex {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 6px 4px 2px;
    font-size: 12.5px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .swatch {
    width: 14px;
    height: 14px;
    border-radius: 4px;
    border: 1px solid rgba(255, 255, 255, 0.3);
  }
  .outline.pick {
    stroke-width: 4;
    stroke: #fff;
  }
  .pickhint {
    color: var(--text);
    padding: 0 12px;
  }
  .stage:has(.pick) {
    cursor: pointer;
  }
  .outline.rec {
    stroke: var(--crit);
    stroke-width: 2;
  }
  .guide {
    stroke: rgba(255, 255, 255, 0.35);
    stroke-width: 1;
    stroke-dasharray: 4 4;
    pointer-events: none;
  }
  .size {
    position: absolute;
    padding: 4px 9px;
    border-radius: 9px;
    background: #000;
    border: 1px solid var(--edge);
    font-size: 11.5px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    pointer-events: none;
    white-space: nowrap;
    max-width: 420px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .wt {
    color: var(--text-dim);
    font-weight: 500;
  }
  /* Toolbar in the island's own look. */
  .bar {
    position: absolute;
    top: 14px;
    left: 50%;
    translate: -50% 0;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 5px;
    background: #000;
    border: 1px solid var(--edge);
    border-radius: 22px;
    box-shadow: 0 8px 32px rgba(0, 0, 0, 0.5);
  }
  .what {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text-dim);
    padding: 0 10px 0 9px;
  }
  .what.rec {
    color: var(--crit);
  }
  .bar button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 12px;
    border-radius: 15px;
    background: transparent;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-dim);
    transition: background 120ms, color 120ms;
  }
  .bar button:hover {
    background: rgba(255, 255, 255, 0.1);
    color: var(--text);
  }
  .bar button.on {
    background: #fff;
    color: #000;
  }
  .bar svg {
    position: static;
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .close {
    width: 30px;
    padding: 0 !important;
    justify-content: center;
  }
</style>
