<script lang="ts" module>
  import type { AssetKind } from "./model";
  export type MediaFilter = "all" | AssetKind;
  /** Kept while the app runs, so changing tabs does not lose the place. */
  const last = $state<{ query: string; filter: MediaFilter; source: number | null }>({ query: "", filter: "all", source: null });
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { api, asCmdError, thumbUrl, type MediaBrief, type SourceRow } from "../api";
  import { fmtDuration } from "../format";
  import { t } from "../i18n.svelte";
  import { quoteParam } from "../query";
  import FilterPopover from "../query/FilterPopover.svelte";
  import QueryModal from "../query/QueryModal.svelte";
  import { broadcastAll } from "../sync";
  import { portal } from "../ui/portal";
  import Icon, { type IconName } from "../ui/Icon.svelte";
  import Select from "../ui/Select.svelte";
  import { isAudioFile, type ProEditor } from "./editor.svelte";
  import { audioQuery } from "./files";

  /** The library, to put items on the tracks. Takes plain words or a query, like the library's own search. */
  let {
    ed,
    ondrag,
  }: {
    ed: ProEditor;
    /** A mouse drag of an item: over the tracks it can be dropped there. */
    ondrag?: (e: PointerEvent, item: MediaBrief, kind: AssetKind) => void;
  } = $props();

  const PAGE = 90;
  let ids = $state<number[]>([]);
  let items = $state<MediaBrief[]>([]);
  let error = $state("");
  let busy = $state(false);
  let sources = $state<SourceRow[]>([]);
  api.listSources().then((l) => (sources = l)).catch(() => {});

  const relink = $derived(ed.relinking === null ? null : (ed.assets.get(ed.relinking) ?? null));
  const filter = $derived<MediaFilter>(relink?.kind ?? last.filter);
  const FILTERS: { key: MediaFilter; icon: IconName; label: () => string }[] = [
    { key: "all", icon: "grid", label: () => t("pro.media.all") },
    { key: "video", icon: "video", label: () => t("pro.media.video") },
    { key: "image", icon: "image", label: () => t("pro.media.image") },
    { key: "audio", icon: "music", label: () => t("pro.media.audio") },
  ];

  const full = $derived.by(() => {
    const kinds = { video: "type(video)", image: "type(image)", audio: audioQuery() };
    const kind = filter === "all" ? `(NOT type(nonmedia) OR ${kinds.audio})` : kinds[filter];
    let q = last.query.trim();
    if (q && !/[()]/.test(q)) q = `name(contains:${quoteParam(q)})`;
    return q ? `(${q}) AND ${kind}` : kind;
  });

  /** The library's own filter form and query editor, on this search. */
  let filtering = $state(false);
  let editingQuery = $state(false);

  let seq = 0;
  $effect(() => {
    const [q, source] = [full, last.source];
    // Typing waits a moment; the first listing does not. (Only the query is followed here:
    // following the results would search again and again.)
    const timer = setTimeout(() => untrack(() => search(q, source)), untrack(() => ids.length) ? 250 : 0);
    return () => clearTimeout(timer);
  });
  async function search(q: string, source: number | null) {
    const n = ++seq;
    busy = true;
    try {
      const r = await api.search(q, source, source === null ? null : "", true, { field: "added", desc: true });
      if (n !== seq) return;
      ids = r.ids;
      items = [];
      error = "";
      await more();
    } catch (e) {
      if (n === seq) error = asCmdError(e).message;
    } finally {
      if (n === seq) busy = false;
    }
  }
  let loading = false;
  async function more() {
    if (loading || items.length >= ids.length) return;
    loading = true;
    const n = seq;
    try {
      const next = ids.slice(items.length, items.length + PAGE);
      const got = new Map((await api.mediaBrief(next)).map((b) => [b.id, b]));
      if (n === seq) {
        const list = next.map((id) => got.get(id)).filter((b): b is MediaBrief => !!b);
        // Ids without an item would ask for the same page again and again.
        if (list.length < next.length) ids = [...ids.slice(0, items.length), ...list.map((b) => b.id), ...ids.slice(items.length + next.length)];
        items = [...items, ...list];
      }
    } finally {
      loading = false;
    }
  }
  function onscroll(e: Event) {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollTop + el.clientHeight > el.scrollHeight - 400) more();
  }

  const kindOf = (b: MediaBrief): AssetKind => (isAudioFile(b) ? "audio" : b.kind === "image" ? "image" : "video");
  let adding = $state<number | null>(null);
  async function add(b: MediaBrief, how: "append" | "over") {
    if (adding !== null) return;
    adding = b.id;
    if (ed.relinking !== null) await ed.relink(ed.relinking, b.id);
    else await ed.add([b], how);
    adding = null;
  }

  // ---- dragging onto the tracks (mouse)
  let press: { x: number; y: number; item: MediaBrief } | null = null;
  let dragged = false;
  function down(e: PointerEvent, item: MediaBrief) {
    dragged = false;
    if (e.pointerType !== "mouse" || e.button !== 0 || !ondrag || relink) return;
    press = { x: e.clientX, y: e.clientY, item };
  }
  function move(e: PointerEvent) {
    if (!press || Math.hypot(e.clientX - press.x, e.clientY - press.y) < 6) return;
    dragged = true;
    ondrag?.(e, press.item, kindOf(press.item));
    press = null;
  }
</script>

<svelte:window onpointermove={move} onpointerup={() => (press = null)} />

<div class="media">
  {#if relink}
    <div class="relink">
      <Icon name="alert" size={15} /><span>{t("pro.relinkPick", { name: relink.name })}</span>
      <button class="btn sm ghost" onclick={() => (ed.relinking = null)}>{t("common.cancel")}</button>
    </div>
  {/if}
  <div class="findbar">
    <div class="input find">
      <Icon name="search" size={14} />
      <input placeholder={t("pro.media.search")} aria-label={t("pro.media.search")} bind:value={last.query} spellcheck="false" autocapitalize="off" />
      {#if last.query}<button class="clear" onclick={() => (last.query = "")} aria-label={t("pro.media.clear")}><Icon name="x" size={12} /></button>{/if}
      <button class="icon-btn sm" class:on={filtering} title={t("tb.basic")} aria-label={t("tb.basic")} onclick={() => (filtering = !filtering)}><Icon name="filter" size={14} /></button>
      <button class="icon-btn sm" title={t("tb.advanced")} aria-label={t("tb.advanced")} onclick={() => (editingQuery = true)}><Icon name="code" size={15} /></button>
    </div>
    <Select
      value={String(last.source ?? "")}
      options={[{ value: "", label: t("side.all") }, ...sources.map((s) => ({ value: String(s.id), label: s.name }))]}
      label={t("copy.target")}
      onchange={(v) => (last.source = v ? Number(v) : null)}
    />
  </div>
  {#if !relink}
    <div class="seg icons kinds" role="tablist">
      {#each FILTERS as f (f.key)}
        <button class:on={filter === f.key} role="tab" aria-selected={filter === f.key} onclick={() => (last.filter = f.key)} title={f.label()} aria-label={f.label()}><Icon name={f.icon} size={15} /></button>
      {/each}
    </div>
  {/if}
  {#if error}<p class="err">{error}</p>{/if}

  <div class="scroll" {onscroll}>
    {#if !items.length}
      <div class="none">{#if busy}<span class="spinner"></span>{:else}<Icon name="search" size={24} stroke={1.3} /><p>{filter === "audio" ? t("pro.media.noAudio") : t("lib.noResults")}</p>{/if}</div>
    {/if}
    <div class="grid">
      {#each items as b (b.id)}
        {@const kind = kindOf(b)}
        <div class="card" class:busy={adding === b.id} role="presentation" onpointerdown={(e) => down(e, b)}>
          <button class="pick" onclick={() => !dragged && add(b, "append")} title={relink ? t("pro.relinkHere") : t("pro.media.append")} aria-label={`${b.name}: ${relink ? t("pro.relinkHere") : t("pro.media.append")}`}>
            {#if kind === "audio"}
              <span class="tone"><Icon name="music" size={26} stroke={1.4} /></span>
            {:else}
              <img src={thumbUrl(b.id)} alt="" loading="lazy" draggable="false" />
            {/if}
            {#if b.duration_ms}<span class="dur tabular">{fmtDuration(b.duration_ms)}</span>{/if}
          </button>
          {#if !relink && kind !== "audio"}
            <button class="over" onclick={() => add(b, "over")} title={t("pro.media.over")} aria-label={`${b.name}: ${t("pro.media.over")}`}><Icon name="layers" size={14} /></button>
          {/if}
          <span class="name">{b.name}</span>
        </div>
      {/each}
    </div>
  </div>
</div>

{#if filtering}
  <FilterPopover onquery={(text) => (last.query = text)} onclose={() => (filtering = false)} />
{/if}
{#if editingQuery}
  <div use:portal>
    <QueryModal
      initial={last.query}
      onapply={(text) => {
        last.query = text;
        editingQuery = false;
      }}
      onclose={() => (editingQuery = false)}
      onsaved={() => broadcastAll("saved")}
    />
  </div>
{/if}

<style>
  .media {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    padding: 10px 10px 0;
    gap: 8px;
    background: var(--surface);
  }
  .findbar {
    flex-shrink: 0;
    display: flex;
    gap: 6px;
  }
  .find {
    flex: 1;
    min-width: 0;
    padding-right: 4px;
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .find input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: none;
    color: inherit;
    font: inherit;
  }
  .find .icon-btn {
    margin-left: -4px;
  }
  .clear {
    display: grid;
    place-items: center;
    padding: 4px;
    border: 0;
    background: none;
    color: var(--muted);
  }
  .kinds {
    flex-shrink: 0;
    align-self: stretch;
  }
  .kinds button {
    flex: 1;
    height: 30px;
  }
  .err {
    margin: 0;
    color: var(--danger);
    font-size: 12px;
  }
  .relink {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 6px 12px;
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--warn) 16%, transparent);
    font-size: 12px;
  }
  .relink span {
    flex: 1;
    min-width: 0;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    margin: 0 -10px;
    padding: 0 10px 12px;
  }
  .none {
    display: grid;
    place-items: center;
    gap: 6px;
    padding: 34px 12px;
    color: var(--muted);
    text-align: center;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(98px, 1fr));
    gap: 8px;
  }
  .card {
    position: relative;
    min-width: 0;
    transition: opacity var(--t-med) var(--ease);
  }
  .card.busy {
    opacity: 0.5;
  }
  .pick {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 4 / 3;
    padding: 0;
    border: 0;
    border-radius: var(--radius-md);
    overflow: hidden;
    background: var(--tile);
    transition: transform var(--t-fast) var(--ease);
  }
  .pick:active {
    transform: scale(0.96);
  }
  .pick img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .tone {
    display: grid;
    place-items: center;
    height: 100%;
    color: #35b27c;
    background: color-mix(in srgb, #35b27c 12%, var(--tile));
  }
  .dur {
    position: absolute;
    left: 5px;
    bottom: 5px;
    padding: 1px 6px;
    border-radius: 999px;
    background: rgb(0 0 0 / 0.62);
    color: #fff;
    font-size: 10.5px;
  }
  .over {
    position: absolute;
    top: 4px;
    right: 4px;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border: 0;
    border-radius: 50%;
    background: rgb(0 0 0 / 0.55);
    color: #fff;
  }
  .over:hover {
    background: var(--accent);
  }
  .name {
    display: block;
    padding: 3px 2px 0;
    font-size: 11px;
    color: var(--fg-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
