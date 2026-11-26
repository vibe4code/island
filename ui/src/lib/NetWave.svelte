<!-- Tiny network activity wave. Amplitude scales with download rate;
     the only thing that moves while the island is idle. -->
<script lang="ts">
  let { rate }: { rate: number } = $props();

  // 1 KB/s → ~0, 100 MB/s → 1 (log scale).
  const amp = $derived(Math.min(1, Math.max(0, Math.log10(Math.max(rate, 1) / 1024) / 5)));
  const active = $derived(rate > 2048);

  // Two periods of a sine, drawn twice the visible width so it can scroll.
  const path = $derived.by(() => {
    const a = 1 + amp * 4.5;
    let d = "M0,7";
    for (let x = 0; x <= 44; x += 1) {
      d += ` L${x},${(7 - Math.sin((x / 11) * Math.PI * 2) * a).toFixed(2)}`;
    }
    return d;
  });
</script>

<svg viewBox="0 0 22 14" aria-hidden="true">
  {#if active}
    <path d={path} class="wave" style:animation-duration="{1.6 - amp * 0.9}s" />
  {:else}
    <line x1="0" y1="7" x2="22" y2="7" class="flat" />
  {/if}
</svg>

<style>
  svg {
    width: 22px;
    height: 14px;
    overflow: hidden;
  }
  .wave,
  .flat {
    fill: none;
    stroke: var(--text-dim);
    stroke-width: 1.5;
    stroke-linecap: round;
  }
  .wave {
    animation: scroll linear infinite;
  }
  @keyframes scroll {
    from {
      transform: translateX(0);
    }
    to {
      transform: translateX(-22px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .wave {
      animation: none;
    }
  }
</style>
