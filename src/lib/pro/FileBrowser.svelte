<script lang="ts" module>
  export type FileKind = "all" | "media" | "audio" | "other";
  /** Where the browser was, while the app runs. */
  const at = $state<{ source: number | null; folder: string; kind: FileKind }>({ source: null, folder: "", kind: "all" });
</script>

<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { api, asCmdError, mediaUrl, thumbUrl, type MediaBrief, type SourceRow } from "../api";
  import { audio, setMuted } from "../audio.svelte";
  import { onBack } from "../back.svelte";
  import { fmtBytes, fmtDate, fmtDuration } from "../format";
  import { t } from "../i18n.svelte";
  import { quoteParam } from "../query";
  import { onSync } from "../sync";
  import { toast } from "../toast.svelte";
  import { fade, slide } from "../ui/motion";
  import Icon, { type IconName } from "../ui/Icon.svelte";
  import { isAudioFile } from "./editor.svelte";
  import { audioQuery } from "./files";
  import { newProject, pro } from "./pro.svelte";

  /**
   * Every file of the library's sources, folder by folder: also the ones that are neither
   * pictures nor videos. Sound files play here.
   */
  let {
    sources,
    scanning,
    hidden = false,
    onopen,
    onclose,
  }: {
    sources: SourceRow[];
    /** Files are still being found. */
    scanning: boolean;
    /** Kept but not drawn (the viewer is open over it). */
    hidden?: boolean;
    onopen: (id: number, list: number[]) => void;
    onclose: () => void;
  } = $props();

  const PAGE = 120;
  let find = $state("");
  let folders = $state<{ name: string; count: number }[]>([]);
  let ids = $state<number[]>([]);
  let items = $state<MediaBrief[]>([]);
  let busy = $state(false);
  let error = $state("");
  let picked = $state<number[]>([]);

  const source = $derived(sources.find((s) => s.id === at.source) ?? null);
  const parts = $derived(at.folder ? at.folder.split("/") : []);
  const KINDS: { key: FileKind; icon: IconName; label: () => string }[] = [
    { key: "all", icon: "grid", label: () => t("files.all") },
    { key: "media", icon: "image", label: () => t("files.media") },
    { key: "audio", icon: "music", label: () => t("files.audio") },
    { key: "other", icon: "file", label: () => t("files.other") },
  ];

  function enter(id: number | null, folder = "") {
    at.source = id;
    at.folder = folder;
    find = "";
    picked = [];
  }
  const up = () => (at.folder ? enter(at.source, parts.slice(0, -1).join("/")) : enter(null));

  const query = $derived.by(() => {
    const kind = { all: "", media: "NOT type(nonmedia)", audio: audioQuery(), other: `type(nonmedia) AND NOT ${audioQuery()}` }[at.kind];
    const name = find.trim() && `name(contains:${quoteParam(find.trim())})`;
    return [name, kind].filter(Boolean).join(" AND ");
  });

  let seq = 0;
  let version = $state(0);
  $effect(() => {
    const [q, src, folder, words] = [query, at.source, at.folder, !!find.trim()];
    version;
    const timer = setTimeout(() => untrack(() => load(q, src, folder, words)), words ? 250 : 0);
    return () => clearTimeout(timer);
  });
  // Files show up while a scan runs, and once more when it ends.
  $effect(() => {
    if (!scanning) return void untrack(() => version++);
    const timer = setInterval(() => version++, 3000);
    return () => clearInterval(timer);
  });
  const off = onSync("media", () => version++);
  onDestroy(() => off.then((f) => f()));

  async function load(q: string, src: number | null, folder: string, words: boolean) {
    const n = ++seq;
    if (src === null && !words) {
      [folders, ids, items, error] = [[], [], [], ""];
      return;
    }
    busy = true;
    try {
      const [sub, found] = await Promise.all([
        words || src === null ? [] : api.childFolders(src, folder),
        // Words look in everything below; without them the folder shows its own files.
        api.search(q, src, src === null ? null : folder, words, { field: "name", desc: false }),
      ]);
      if (n !== seq) return;
      const first = await api.mediaBrief(found.ids.slice(0, Math.max(PAGE, items.length)));
      if (n !== seq) return;
      [folders, ids, items, error] = [sub, found.ids, first, ""];
    } catch (e) {
      if (n === seq) error = asCmdError(e).message;
    } finally {
      if (n === seq) busy = false;
    }
  }
  let loading = false;
  async function onscroll(e: Event) {
    const el = e.currentTarget as HTMLElement;
    if (loading || items.length >= ids.length || el.scrollTop + el.clientHeight < el.scrollHeight - 500) return;
    loading = true;
    const n = seq;
    const next = await api.mediaBrief(ids.slice(items.length, items.length + PAGE)).catch(() => []);
    if (n === seq) {
      if (!next.length) ids = ids.slice(0, items.length);
      items = [...items, ...next];
    }
    loading = false;
  }

  const usable = (b: MediaBrief) => b.kind !== "nonmedia" || isAudioFile(b);
  const iconOf = (b: MediaBrief): IconName => (isAudioFile(b) ? "music" : b.kind === "nonmedia" ? "file" : b.kind);
  function press(b: MediaBrief) {
    if (picked.length) return toggle(b);
    if (isAudioFile(b)) play(b);
    else if (b.kind !== "nonmedia") onopen(b.id, items.filter((x) => x.kind !== "nonmedia").map((x) => x.id));
    else toast(t("files.noPreview", { ext: b.ext.toUpperCase() || t("files.other") }), "file");
  }
  function toggle(b: MediaBrief) {
    if (!usable(b)) return;
    picked = picked.includes(b.id) ? picked.filter((x) => x !== b.id) : [...picked, b.id];
  }
  async function start() {
    const list = picked;
    stop();
    await newProject(list);
    picked = [];
  }

  // ---- sound
  let playing = $state<MediaBrief | null>(null);
  let el = $state<HTMLAudioElement | null>(null);
  let paused = $state(true);
  let time = $state(0);
  let length = $state(0);
  $effect(() => {
    if (!el) return;
    el.volume = audio.volume;
    el.muted = audio.muted;
  });
  function play(b: MediaBrief) {
    if (playing?.id === b.id) return void (el?.paused ? el.play().catch(() => {}) : el?.pause());
    [playing, time, length] = [b, 0, 0];
  }
  const stop = () => (playing = null);
  $effect(() => {
    if (hidden || pro.editor) el?.pause();
  });

  $effect(() => {
    if (hidden || pro.editor) return;
    return onBack(() => {
      if (picked.length) picked = [];
      else if (playing) stop();
      else if (find) find = "";
      else if (at.source !== null) up();
      else onclose();
    });
  });
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && !hidden && !pro.editor && onclose()} />

<div class="view" class:hidden transition:fade role="dialog" aria-modal="true" aria-label={t("side.files")}>
  <header>
    {#if at.source !== null}
      <button class="icon-btn" onclick={up} aria-label={t("files.up")} title={t("files.up")}><Icon name="chevronLeft" size={18} /></button>
    {/if}
    <h2>{t("side.files")}</h2>
    <button class="icon-btn" onclick={onclose} aria-label={t("common.close")}><Icon name="x" size={17} /></button>
  </header>
  <div class="findbar">
    <label class="input find">
      <Icon name="search" size={14} />
      <input placeholder={source ? t("files.findIn", { name: parts.at(-1) ?? source.name }) : t("files.find")} aria-label={t("files.find")} bind:value={find} spellcheck="false" autocapitalize="off" />
      {#if find}<button class="clear" onclick={() => (find = "")} aria-label={t("pro.media.clear")}><Icon name="x" size={12} /></button>{/if}
    </label>
    <div class="seg icons">
      {#each KINDS as k (k.key)}
        <button class:on={at.kind === k.key} onclick={() => ((at.kind = k.key), (picked = []))} title={k.label()} aria-label={k.label()} aria-pressed={at.kind === k.key}><Icon name={k.icon} size={15} /></button>
      {/each}
    </div>
  </div>
  <nav class="crumbs" aria-label={t("files.path")}>
    <button onclick={() => enter(null)} class:here={at.source === null}><Icon name="home" size={13} /></button>
    {#if source}
      <Icon name="chevronRight" size={12} /><button class:here={!parts.length} onclick={() => enter(source.id)}>{source.name}</button>
      {#each parts as p, i (i)}
        <Icon name="chevronRight" size={12} /><button class:here={i === parts.length - 1} onclick={() => enter(source.id, parts.slice(0, i + 1).join("/"))}>{p}</button>
      {/each}
    {/if}
    {#if scanning}<span class="scan"><span class="spinner"></span>{t("files.scanning")}</span>{/if}
  </nav>

  <div class="scroll" {onscroll}>
    {#if error}<p class="err">{error}</p>{/if}
    {#if at.source === null && !find.trim()}
      {#each sources as s (s.id)}
        <button class="row" onclick={() => enter(s.id)}>
          <span class="ic folder"><Icon name={s.driver === "shard" ? "archive" : s.driver === "smb" ? "server" : "hardDrive"} size={19} /></span>
          <span class="text"><b>{s.name}</b><small>{s.root}</small></span>
          <Icon name="chevronRight" size={15} />
        </button>
      {/each}
    {/if}
    {#each folders as f (f.name)}
      <button class="row" onclick={() => enter(at.source, at.folder ? `${at.folder}/${f.name}` : f.name)}>
        <span class="ic folder"><Icon name="folder" size={19} /></span>
        <span class="text"><b>{f.name}</b><small class="tabular">{t("files.count", { n: f.count.toLocaleString() })}</small></span>
        <Icon name="chevronRight" size={15} />
      </button>
    {/each}
    {#each items as b (b.id)}
      <div class="row file" class:on={picked.includes(b.id)} class:playing={playing?.id === b.id}>
        <button class="main" onclick={() => press(b)} oncontextmenu={(e) => (e.preventDefault(), toggle(b))}>
          <span class="ic {isAudioFile(b) ? 'audio' : b.kind}">
            {#if b.kind !== "nonmedia"}<img src={thumbUrl(b.id)} alt="" loading="lazy" draggable="false" />{:else}<Icon name={playing?.id === b.id && !paused ? "pause" : iconOf(b)} size={19} />{/if}
          </span>
          <span class="text">
            <b>{b.name}</b>
            <small class="tabular">{[b.duration_ms ? fmtDuration(b.duration_ms) : "", fmtBytes(b.size), fmtDate(b.modified_ms, false), find.trim() ? b.folder : ""].filter(Boolean).join(" · ")}</small>
          </span>
        </button>
        {#if usable(b)}
          <button class="check" class:on={picked.includes(b.id)} role="checkbox" aria-checked={picked.includes(b.id)} aria-label={t("files.pick", { name: b.name })} onclick={() => toggle(b)}
            >{#if picked.includes(b.id)}<Icon name="check" size={13} stroke={2.6} />{/if}</button
          >
        {/if}
      </div>
    {/each}
    {#if (at.source !== null || find.trim()) && !folders.length && !items.length}
      <div class="none">{#if busy || scanning}<span class="spinner"></span>{:else}<Icon name="folder" size={30} stroke={1.2} /><p>{t("files.empty")}</p>{/if}</div>
    {/if}
  </div>

  {#if picked.length}
    <div class="dock" transition:slide={{ y: 20 }}>
      <button class="icon-btn" onclick={() => (picked = [])} aria-label={t("sel.clear")}><Icon name="x" size={16} /></button>
      <span class="grow tabular">{t("sel.count", { n: picked.length })}</span>
      <button class="btn primary" onclick={start} disabled={pro.opening}><Icon name="film" size={14} />{t("files.toProject")}</button>
    </div>
  {:else if playing}
    <div class="dock" transition:slide={{ y: 20 }}>
      {#key playing.id}
        <audio
          bind:this={el}
          src={mediaUrl(playing.id)}
          autoplay
          onplay={() => (paused = false)}
          onpause={() => (paused = true)}
          ontimeupdate={(e) => (time = e.currentTarget.currentTime)}
          onloadedmetadata={(e) => (length = isFinite(e.currentTarget.duration) ? e.currentTarget.duration : 0)}
          onerror={() => (toast(t("files.cannotPlay", { name: playing?.name ?? "" }), "alert"), stop())}
        ></audio>
      {/key}
      <button class="icon-btn go" onclick={() => playing && play(playing)} aria-label={paused ? t("viewer.play") : t("viewer.pause")}><Icon name={paused ? "play" : "pause"} size={17} /></button>
      <span class="now">
        <b>{playing.name}</b>
        <input type="range" min="0" max={length || 1} step="0.1" value={time} aria-label={t("files.position")} oninput={(e) => el && (el.currentTime = Number(e.currentTarget.value))} />
      </span>
      <span class="tabular time">{fmtDuration(time * 1000)} / {fmtDuration(length * 1000)}</span>
      <button class="icon-btn" class:on={audio.muted} onclick={() => setMuted(!audio.muted)} aria-label={audio.muted ? t("pro.unmuteTrack") : t("pro.muteTrack")}><Icon name={audio.muted ? "volumeMute" : "volume"} size={16} /></button>
      <button class="icon-btn" onclick={stop} aria-label={t("common.close")}><Icon name="x" size={15} /></button>
    </div>
  {/if}
</div>

<style>
  .view {
    position: fixed;
    inset: 0;
    z-index: 36;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .view.hidden {
    visibility: hidden;
  }
  header {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 50px;
    padding: 0 10px;
  }
  h2 {
    flex: 1;
    margin: 0 4px;
    font-size: 16px;
  }
  .findbar {
    flex-shrink: 0;
    display: flex;
    gap: 8px;
    padding: 0 12px;
  }
  .find {
    flex: 1;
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
  .clear {
    display: grid;
    place-items: center;
    padding: 4px;
    border: 0;
    background: none;
    color: var(--muted);
  }
  .findbar .seg button {
    width: 34px;
  }
  .crumbs {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 38px;
    padding: 0 12px;
    overflow-x: auto;
    scrollbar-width: none;
    color: var(--faint);
    white-space: nowrap;
  }
  .crumbs button {
    display: flex;
    align-items: center;
    height: 26px;
    padding: 0 7px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--muted);
  }
  .crumbs .here {
    color: var(--fg);
    font-weight: 600;
  }
  .scan {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
    padding-left: 12px;
    font-size: 11.5px;
    color: var(--muted);
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 8px 16px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 56px;
    padding: 6px 10px;
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    color: var(--faint);
    text-align: left;
    transition: background var(--t-fast) var(--ease);
  }
  .row:hover {
    background: var(--surface-2);
  }
  .row.on,
  .row.playing {
    background: var(--accent-soft);
  }
  .file {
    padding: 0 4px 0 0;
  }
  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 56px;
    padding: 6px 10px;
    border: 0;
    background: none;
    color: inherit;
    text-align: left;
  }
  .ic {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 10px;
    overflow: hidden;
    background: var(--tile);
    color: var(--muted);
  }
  .ic.folder {
    color: var(--accent);
  }
  .ic.audio {
    color: #35b27c;
  }
  .ic img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  b,
  small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  b {
    font-weight: 500;
    color: var(--fg);
  }
  small {
    font-size: 11.5px;
    color: var(--muted);
  }
  .check {
    flex-shrink: 0;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    margin: 10px;
    padding: 0;
    border: 1.5px solid var(--border-strong);
    border-radius: 50%;
    background: none;
    color: var(--accent-fg);
  }
  .check.on {
    border-color: var(--accent);
    background: var(--accent);
  }
  .none {
    display: grid;
    place-items: center;
    gap: 8px;
    padding: 60px 20px;
    color: var(--muted);
  }
  .err {
    margin: 8px;
    color: var(--danger);
  }
  .dock {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 58px;
    padding: 8px 12px;
    border-top: 1px solid var(--border);
    background: var(--surface);
  }
  .go {
    width: 38px;
    height: 38px;
    background: var(--accent);
    color: var(--accent-fg);
  }
  .now {
    flex: 1;
    min-width: 0;
  }
  .now input {
    display: block;
    width: 100%;
    accent-color: var(--accent);
  }
  .time {
    font-size: 11.5px;
    color: var(--muted);
  }
  .grow {
    flex: 1;
  }
</style>
