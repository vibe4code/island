<!-- 60-second history as a thin white line with a faint fill. While less
     than 60 s are recorded, a dashed baseline fills the empty left part.
     Height follows the container (height: 100%). -->
<script lang="ts">
  import { HISTORY_MS, type Point } from "./store.svelte";

  let { points, max }: { points: Point[]; max?: number } = $props();

  const W = 120;
  const H = 26;

  const paths = $derived.by(() => {
    if (points.length < 2) return null;
    const end = points[points.length - 1].t;
    const start = end - HISTORY_MS;
    const top = max ?? Math.max(...points.map((p) => p.v), 1) * 1.15;
    const xy = points.map((p) => {
      const x = ((p.t - start) / HISTORY_MS) * W;
      const y = H - 1.5 - (Math.min(p.v, top) / top) * (H - 3);
      return [Math.max(0, x), y] as const;
    });
    const line = xy.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
    const area = `${line} L${xy[xy.length - 1][0].toFixed(1)},${H} L${xy[0][0].toFixed(1)},${H} Z`;
    // Warm-up: data covers less than the window → dashed lead-in.
    const lead = end - points[0].t < HISTORY_MS - 1000 && xy[0][0] > 2 ? xy[0][0] : 0;
    return { line, area, lead };
  });
</script>

<svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-hidden="true">
  {#if paths}
    {#if paths.lead}
      <line x1="0" y1={H - 1.5} x2={paths.lead} y2={H - 1.5} class="lead" />
    {/if}
    <path d={paths.area} class="area" />
    <path d={paths.line} class="line" />
  {:else}
    <line x1="0" y1={H - 1.5} x2={W} y2={H - 1.5} class="line idle" />
  {/if}
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    height: 100%;
    min-height: 20px;
    overflow: visible;
  }
  .line {
    fill: none;
    stroke: var(--text);
    stroke-width: 1.5;
    stroke-linejoin: round;
    stroke-linecap: round;
    vector-effect: non-scaling-stroke;
  }
  .idle {
    stroke: var(--track);
  }
  .lead {
    fill: none;
    stroke: rgba(255, 255, 255, 0.12);
    stroke-width: 1;
    stroke-dasharray: 2 3;
    vector-effect: non-scaling-stroke;
  }
  .area {
    fill: rgba(255, 255, 255, 0.06);
  }
</style>
