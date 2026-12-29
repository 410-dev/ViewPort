<script lang="ts">
  import Icon from "./Icon.svelte";

  /** A star filled from the left: `fill` 0 (outline), 0.5 (half) or 1. */
  let { fill, size = 17 }: { fill: number; size?: number } = $props();
</script>

<span class="s" style:width="{size}px" style:height="{size}px">
  <Icon name="star" {size} />
  {#if fill > 0}
    <span class="f" style:clip-path="inset(0 {(1 - Math.min(1, fill)) * 100}% 0 0)"><Icon name="star" {size} /></span>
  {/if}
</span>

<style>
  .s {
    position: relative;
    display: inline-grid;
    flex-shrink: 0;
  }
  .f {
    position: absolute;
    inset: 0;
    display: grid;
    color: #f5b301;
  }
  .f :global(path) {
    fill: currentColor;
  }
</style>
