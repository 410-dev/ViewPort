<script lang="ts">
  import { pro } from "./pro.svelte";
  import ProEditorView from "./ProEditorView.svelte";
</script>

{#if pro.editor}
  {#key pro.editor}
    <ProEditorView ed={pro.editor} />
  {/key}
{/if}
