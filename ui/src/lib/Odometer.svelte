<!-- Rolling digits: each digit is a 0–9 strip that slides vertically. -->
<script lang="ts">
  let { value }: { value: string } = $props();
  const DIGITS = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
  const chars = $derived([...value]);
</script>

<span class="odo" aria-label={value}>
  {#each chars as ch, i (chars.length - i)}
    {#if ch >= "0" && ch <= "9"}
      <span class="digit" aria-hidden="true">
        <span class="strip" style:transform="translateY({-Number(ch)}em)">
          {#each DIGITS as d}<span>{d}</span>{/each}
        </span>
      </span>
    {:else}
      <span class="ch" aria-hidden="true">{ch}</span>
    {/if}
  {/each}
</span>

<style>
  .odo {
    display: inline-flex;
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }
  /* Digits and separators share one box model so "18,8" lines up. */
  .digit,
  .ch {
    display: inline-block;
    height: 1em;
    line-height: 1em;
    overflow: hidden;
  }
  .ch {
    overflow: visible;
  }
  .strip {
    display: flex;
    flex-direction: column;
    transition: transform 380ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }
  .strip span {
    height: 1em;
    line-height: 1em;
  }
  @media (prefers-reduced-motion: reduce) {
    .strip {
      transition: none;
    }
  }
</style>
