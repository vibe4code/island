<!-- Thin red frame around the area being recorded. The window sits 4 px
     outside the region and is excluded from capture, so it never shows up
     in the video itself. -->
<script lang="ts">
  // Purely visual; no logic.
</script>

<div class="frame"></div>

<style>
  :global(html),
  :global(body) {
    background: transparent !important;
  }
  .frame {
    position: fixed;
    inset: 1px;
    border: 2px solid var(--crit);
    border-radius: 3px;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.35);
    animation: breathe 2.4s ease-in-out infinite;
  }
  @keyframes breathe {
    50% {
      border-color: rgba(255, 69, 58, 0.55);
    }
  }
</style>
