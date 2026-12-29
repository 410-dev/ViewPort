<script lang="ts">
  import { onBack } from "../back.svelte";
  import { fade, pop } from "../ui/motion";
  import { portal } from "../ui/portal";
  import BasicSearch from "./BasicSearch.svelte";

  /** The filter form over whatever has the search box (the library, the Pro media browser). */
  let { onquery, onclose }: { onquery: (text: string) => void; onclose: () => void } = $props();
  $effect(() => onBack(() => onclose()));
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />

<div use:portal>
  <div class="pop-scrim" role="presentation" transition:fade onclick={onclose}></div>
  <div class="pop" transition:pop={{ base: "translateX(-50%)" }}>
    <BasicSearch {onquery} {onclose} />
  </div>
</div>

<style>
  /* Over the Pro editor (38), under dialogs (40). */
  .pop-scrim {
    position: fixed;
    inset: 0;
    z-index: 39;
  }
  .pop {
    position: fixed;
    top: calc(env(safe-area-inset-top, 0px) + 50px);
    left: 50%;
    transform: translateX(-50%);
    z-index: 39;
    width: min(520px, calc(100vw - 24px));
    max-height: calc(100dvh - 66px);
    overflow-y: auto;
    overscroll-behavior: contain;
    border-radius: var(--radius-lg);
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow);
  }
</style>
