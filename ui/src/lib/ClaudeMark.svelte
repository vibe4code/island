<!-- Small "spark" mark in Claude's orange, used for "an Claude übergeben". -->
<script lang="ts">
  let { size = 14 }: { size?: number } = $props();
  const RAYS = 8;
</script>

<svg viewBox="-10 -10 20 20" width={size} height={size} aria-hidden="true">
  {#each Array.from({ length: RAYS }) as _, i}
    <rect x="-1.15" y="-9" width="2.3" height="7.2" rx="1.15" transform="rotate({(360 / RAYS) * i})" />
  {/each}
</svg>

<style>
  svg {
    display: block;
    fill: #d97757;
  }
</style>
