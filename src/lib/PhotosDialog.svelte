<script lang="ts">
  import { onMount } from "svelte";
  import { onBack } from "./back.svelte";
  import { api, asCmdError, platformApi, type PhotoAlbum, type PhotoAlbums, type SourceRow } from "./api";
  import { t } from "./i18n.svelte";
  import Icon from "./ui/Icon.svelte";
  import { fade, pop } from "./ui/motion";

  /** iOS: adds albums of the photo library as sources, one each. */
  let { sources, onclose, ondone }: { sources: SourceRow[]; onclose: () => void; ondone: (s: SourceRow) => void } = $props();

  let found = $state<PhotoAlbums | null>(null);
  let picked = $state<string[]>([]);
  let busy = $state(false);
  let error = $state("");

  const added = $derived(new Set(sources.filter((s) => s.driver === "photos").map((s) => s.root)));
  const label = (a: PhotoAlbum) => (a.hidden ? t("photos.hidden") : a.id === "" ? t("photos.all") : a.name);
  const hiddenPicked = $derived(!!found?.albums.some((a) => a.hidden && picked.includes(a.id)));

  const load = () =>
    platformApi
      .photoAlbums()
      .then((r) => (found = r))
      .catch((e) => (error = asCmdError(e).message));

  onMount(() => {
    load();
    // Back from the Settings app, where access may have been changed.
    const again = () => document.visibilityState === "visible" && load();
    document.addEventListener("visibilitychange", again);
    return () => document.removeEventListener("visibilitychange", again);
  });

  function toggle(id: string) {
    picked = picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id];
  }

  async function add() {
    busy = true;
    error = "";
    let last: SourceRow | null = null;
    try {
      for (const a of found?.albums.filter((a) => picked.includes(a.id)) ?? []) last = await api.addSource("photos", label(a), a.id, {});
    } catch (e) {
      error = asCmdError(e).message;
    }
    busy = false;
    if (last) ondone(last);
  }

  $effect(() => onBack(onclose));
</script>

<div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div out:pop class="dialog albums" role="dialog" aria-modal="true" aria-label={t("photos.title")}>
    <header>
      <h2>{t("photos.title")}</h2>
      <button class="icon-btn" onclick={onclose} aria-label={t("common.close")}><Icon name="x" size={15} /></button>
    </header>

    <div class="body">
      {#if error}<p class="note bad">{error}</p>{/if}
      {#if !found}
        {#if !error}<p class="wait"><span class="spinner"></span></p>{/if}
      {:else if found.access === "denied"}
        <p class="note">{t("photos.denied")}</p>
      {:else}
        {#if found.access === "limited"}<p class="note">{t("photos.limited")}</p>{/if}
        {#each found.albums as a (a.id)}
          {@const has = added.has(a.id)}
          {@const locked = a.hidden && a.count === 0}
          <button class="album" class:on={picked.includes(a.id)} disabled={has || locked || busy} aria-pressed={picked.includes(a.id)} onclick={() => toggle(a.id)}>
            <Icon name="image" size={17} />
            <span class="name">{label(a)}</span>
            <span class="count tabular">{has ? t("photos.added") : a.count.toLocaleString()}</span>
            <span class="tick">{#if picked.includes(a.id)}<Icon name="check" size={15} />{/if}</span>
          </button>
          {#if locked && !has}<p class="sub">{t("photos.hiddenLocked")}</p>{/if}
        {/each}
        <p class="sub">{t("photos.readOnly")}</p>
        {#if hiddenPicked}<p class="note">{t("photos.hiddenNote")}</p>{/if}
      {/if}
    </div>

    <footer>
      <span class="grow"></span>
      <button class="btn ghost" onclick={onclose}>{t("common.cancel")}</button>
      <button class="btn primary" disabled={busy || !picked.length} onclick={add}>{t("photos.add", { n: picked.length })}</button>
    </footer>
  </div>
</div>

<style>
  .albums {
    width: min(480px, 100%);
    max-height: min(680px, 100%);
  }
  .album {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 44px;
    padding: 8px 12px;
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--fg);
    text-align: left;
    transition: background var(--t-pop);
  }
  .album.on {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .album:disabled {
    opacity: 0.5;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    font-size: 12px;
    color: var(--muted);
  }
  .tick {
    width: 16px;
    display: inline-flex;
  }
  .sub {
    margin: 0;
    padding: 2px 12px 8px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--faint);
  }
  .note {
    margin: 4px 0 8px;
    padding: 10px 12px;
    border-radius: var(--radius-md);
    font-size: 13px;
    line-height: 1.5;
    background: var(--accent-soft);
  }
  .note.bad {
    color: var(--danger);
    background: color-mix(in srgb, var(--danger) 12%, transparent);
  }
  .wait {
    display: flex;
    justify-content: center;
    padding: 24px;
  }
</style>
