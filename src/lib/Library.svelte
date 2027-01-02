<script lang="ts" module>
  import type { SortSpec as Sort } from "./views/columns";
  /** What the library is browsing: restored on the next start, and used by split-view explorers. */
  export type BrowseState = {
    sourceId: number | null;
    folder: string;
    query: string;
    /** No longer used: each folder's sort is kept in the library (`views/sorts.svelte.ts`). */
    sort?: Sort | null;
    /** A split-view explorer only: the temporary group it shows (instead of the source). */
    group?: string | null;
    /** A split-view explorer only: the item to select and scroll to once it is listed. */
    reveal?: number | null;
  };
  /** A listing already searched, handed to a split-view explorer that starts on it. */
  export type Listing = { key: string; ids: number[]; sections: import("./api").Sections; elapsed: number };
</script>

<script lang="ts">
  import { fade, pop, slide } from "./ui/motion";
  import { ask } from "@tauri-apps/plugin-dialog";
  import { pickFolder } from "./pick.svelte";
  import { tasks } from "./tasks.svelte";
  import { onBack, PASS } from "./back.svelte";
  import { onDestroy, untrack } from "svelte";
  import {
    api,
    asCmdError,
    onScan,
    type BundleSummary,
    type MediaBrief,
    type SavedQuery,
    type ScanEvent,
    type Sections,
    type Settings,
    type ShardStatus,
    type SourceRow,
  } from "./api";
  import { i18n, t } from "./i18n.svelte";
  import { done } from "./toast.svelte";
  import { isTyping, matches } from "./keys";
  import RightPanel from "./panel/RightPanel.svelte";
  import { prefs, savePrefs, ui } from "./prefs.svelte";
  import { quoteParam } from "./query";
  import QueryModal from "./query/QueryModal.svelte";
  import SettingsPanel from "./settings/SettingsPanel.svelte";
  import PeopleView from "./people/PeopleView.svelte";
  import FileBrowser from "./pro/FileBrowser.svelte";
  import ProjectsView from "./pro/ProjectsView.svelte";
  import { libraryFilter } from "./pro/files";
  import { proOn } from "./pro/pro.svelte";
  import { renderedListeners } from "./pro/render.svelte";
  import ShardDialog from "./shard/ShardDialog.svelte";
  import ShardPanel from "./shard/ShardPanel.svelte";
  import Sidebar from "./shell/Sidebar.svelte";
  import Toolbar from "./shell/Toolbar.svelte";
  import SourceDialog from "./SourceDialog.svelte";
  import MoveDialog from "./MoveDialog.svelte";
  import StatusBar from "./StatusBar.svelte";
  import HeifBanner from "./HeifBanner.svelte";
  import CopyConflict from "./CopyConflict.svelte";
  import MirrorDialog from "./shard/MirrorDialog.svelte";
  import DedupDialog from "./dedup/DedupDialog.svelte";
  import ContextMenu, { type MenuItem } from "./ui/ContextMenu.svelte";
  import Icon from "./ui/Icon.svelte";
  import ViewerShell from "./ViewerShell.svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { isIOS, isMobile } from "./platform";
  import PhotosDialog from "./PhotosDialog.svelte";
  import { broadcast, onSync } from "./sync";
  import { briefs, goneListeners, invalidate } from "./views/briefs.svelte";
  import { groups, type TempGroup } from "./groups.svelte";
  import { columnsFor, type SortSpec } from "./views/columns";
  import { folderSort, inheritedSort, loadSorts, setFolderSort, sortsReady } from "./views/sorts.svelte";
  import { VIEWS } from "./views";
  import { Selection, type FolderRef } from "./views/selection.svelte";
  import type { FolderItem } from "./views/types";
  import type { SectionMark } from "./views/scroll";

  let {
    bundle,
    onclose,
    onbundle,
    secondary = false,
    initial = null,
    seed = null,
    embedded = null,
  }: {
    bundle: BundleSummary;
    onclose: () => void;
    onbundle: (b: BundleSummary) => void;
    /** An extra explorer window: "close" closes the window, not the bundle. */
    secondary?: boolean;
    initial?: BrowseState | null;
    /** The listing `initial` shows, when the opener has it: used instead of searching again. */
    seed?: Listing | null;
    /** An explorer inside a viewer split pane: opening items hands them to the pane. */
    embedded?: { active: boolean; onopen: (ids: number[], index: number, state: BrowseState, group: string | null) => void } | null;
  } = $props();

  /** Only the main window's library is restored on the next start. */
  // svelte-ignore state_referenced_locally
  const persist = !secondary && !embedded;

  let settings = $state<Settings | null>(null);
  let sources = $state<SourceRow[]>([]);
  /** The source list has been read once (until then "no sources" would be a guess). */
  let sourcesLoaded = $state(false);
  // svelte-ignore state_referenced_locally
  let selected = $state<number | null>(initial?.sourceId ?? null);
  // svelte-ignore state_referenced_locally
  let folder = $state(initial?.folder ?? "");
  // svelte-ignore state_referenced_locally
  let query = $state(initial?.query ?? "");
  // svelte-ignore state_referenced_locally
  loadSorts(bundle.path);
  /** The temporary group being shown (instead of a source or search), by id. */
  // svelte-ignore state_referenced_locally
  let group = $state<string | null>(initial?.group ?? null);
  /** The folder's sort (its own or the one it follows); none for a temporary group. */
  const viewSort = $derived(group ? null : folderSort(selected, folder));
  /** A sort was chosen while the query was shown: it goes over the query's own sort. */
  let sortOver = $state(false);
  /** The last listing's query sorts by itself. */
  let querySorted = $state(false);
  /** The sort the headers and toolbar show: the query's own sort hides the folder's. */
  const sort = $derived(querySorted && query.trim() && !sortOver ? null : viewSort);
  // A new query text starts without a sort over it.
  $effect(() => {
    query;
    untrack(() => (sortOver = false));
  });
  // svelte-ignore state_referenced_locally
  groups.open(bundle.path);
  /** False until the last browsing state is restored, so nothing is searched twice. */
  // svelte-ignore state_referenced_locally
  let restored = $state(!persist || !!initial);
  let ids = $state<number[]>([]);
  let elapsed = $state(0);
  let queryError = $state<string | null>(null);
  let subfolders = $state<{ name: string; count: number }[]>([]);
  let scans = $state<Record<number, ScanEvent>>({});
  let saved = $state<SavedQuery[]>([]);
  let resetKey = $state(0);
  /** Set with the results it names, so a view never applies one listing's position to another's items. */
  let scrollKey = $state("");
  let sections = $state<Sections>({ kind: "none", marks: [] });
  const sectionMarks = $derived<SectionMark[]>(sections.marks.map((m) => ({ index: m.index, label: sectionLabel(sections.kind, m.key) })));

  let viewing = $state<{ list: number[]; index: number; group: string | null } | null>(null);
  let modal = $state<{ editing: SavedQuery | null } | null>(null);
  let showSettings = $state(false);
  let showPeople = $state(false);
  let showDedup = $state(false);
  let showProjects = $state(false);
  let showFiles = $state(false);
  let sourceDialog = $state<{ source: SourceRow | null } | null>(null);
  let shardDialog = $state(false);
  let photosDialog = $state(false);
  /** Source id of the shard being managed (or unlocked). */
  let shardPanel = $state<number | null>(null);
  let shards = $state<Record<number, ShardStatus>>({});

  /** Sources whose storage is not connected (struck through, items hidden). */
  let offline = $state<number[]>([]);
  /** Copying between sources is offered only while the bundle has a shard. */
  const hasShard = $derived(sources.some((s) => s.driver === "shard"));
  // svelte-ignore state_referenced_locally
  let localPanel = $state(false);
  /** Panel visibility: a device preference, but per pane for split-view explorers. */
  const panelVisible = $derived(embedded ? localPanel : ui().panel_visible);

  const selection = new Selection();
  const selectedIds = $derived([...selection.set]);
  /** A temporary group has no folders to walk: the tree shows it as a list. */
  const view = $derived(VIEWS.find((v) => v.key === (group && ui().view_mode === "tree" ? "list" : ui().view_mode)) ?? VIEWS[0]);
  const columns = $derived(columnsFor(ui().columns));
  /** The source whose mirrors are being set up. */
  let mirroring = $state<SourceRow | null>(null);
  /** Sources holding a replica mirror: target id → name of the source it copies. */
  let replicas = $state<Record<number, string>>({});
  /** Bumped when a new image decoder arrives: views remount and drop thumbnails they gave up on. */
  let decoderEpoch = $state(0);

  /** A section key as shown on the scrollbar: days as "2026년 10월 24일", folders as paths. */
  function sectionLabel(kind: Sections["kind"], key: string): string {
    if (kind === "day") {
      if (!key) return t("lib.noDate");
      return new Date(Number(key) * 86_400_000).toLocaleDateString(i18n.locale, { timeZone: "UTC", year: "numeric", month: "long", day: "numeric" });
    }
    return key || "–";
  }

  // ---- data
  async function refreshSources() {
    try {
      sources = await api.listSources();
    } finally {
      sourcesLoaded = true;
    }
    refreshShards();
    refreshOffline();
    refreshReplicas();
  }
  async function refreshReplicas() {
    const mirrors = await api.mirrorList().catch(() => null);
    if (!mirrors) return;
    const next: Record<number, string> = {};
    for (const m of mirrors.filter((m) => m.replica)) next[m.target_id] = sources.find((s) => s.id === m.source_id)?.name ?? `#${m.source_id}`;
    replicas = next;
  }
  async function refreshOffline() {
    const list = await api.offlineSources().catch(() => offline);
    if (list.join() === offline.join()) return;
    offline = list;
    invalidate();
    runSearch(false);
  }
  // Drives come and go: check on focus and every `ui.source_check_secs`.
  // A split-view explorer leaves that to the library behind the viewer.
  $effect(() => {
    if (embedded) return;
    const secs = ui().source_check_secs;
    const timer = secs > 0 ? setInterval(refreshOffline, secs * 1000) : undefined;
    window.addEventListener("focus", refreshOffline);
    return () => {
      clearInterval(timer);
      window.removeEventListener("focus", refreshOffline);
    };
  });

  // ---- last browsing state (main window only)
  // svelte-ignore state_referenced_locally
  if (!restored)
    api
      .lastView(bundle.path)
      .then((v) => {
        const last = v as BrowseState | null;
        if (last && typeof last === "object") {
          selected = last.sourceId ?? null;
          lastSource = selected;
          folder = last.folder ?? "";
          query = last.query ?? "";
        }
      })
      .catch(() => {})
      .finally(() => (restored = true));
  function browseState(): BrowseState {
    return { sourceId: selected, folder, query };
  }
  $effect(() => {
    if (!persist || !restored) return;
    const state = browseState();
    const timer = setTimeout(() => api.saveLastView(bundle.path, state).catch(() => {}), 400);
    return () => clearTimeout(timer);
  });
  async function refreshShards() {
    if (!sources.some((s) => s.driver === "shard")) {
      shards = {};
      return;
    }
    const list = await api.shardStatus().catch(() => []);
    shards = Object.fromEntries(list.map((s) => [s.source_id, s]));
  }
  /** A locked shard opens its panel (to unlock it) when chosen. */
  function selectSource(id: number | null) {
    selected = id;
    const st = id === null ? undefined : shards[id];
    if (st && st.found && st.encrypted && !st.unlocked) shardPanel = id;
  }
  async function refreshSaved() {
    saved = await api.listSavedQueries(i18n.queryLocale).catch(() => []);
  }

  /** What is sent to the engine: plain words search names; header sorting is appended. */
  const effectiveQuery = $derived.by(() => {
    let q = query.trim();
    if (q && !/[()]/.test(q)) q = `name(contains:${quoteParam(q)})`;
    const only = libraryFilter(ui().media_only, settings?.scan.include_nonmedia ?? false);
    if (only) q = q ? `(${q}) AND ${only}` : only;
    return q;
  });

  // Turning the Pro editor on makes scans record every file: look again at once. A video
  // it rendered is new in the library.
  // svelte-ignore state_referenced_locally
  if (!embedded) {
    let was = proOn();
    $effect(() => {
      const now = proOn();
      if (now && !was && !secondary) for (const s of untrack(() => sources)) if (s.enabled) api.scanSource(s.id).catch(() => {});
      was = now;
    });
    const rendered = () => runSearch(false);
    renderedListeners.add(rendered);
    onDestroy(() => renderedListeners.delete(rendered));
  }

  let searchSeq = 0;
  /** A search is running whose results will replace the listing. */
  let searching = $state(false);
  /** A search has finished at least once: before that an empty listing means "not yet". */
  let searched = $state(false);
  /** Selected and scrolled to once a search lists it (`revealInLibrary`). */
  // svelte-ignore state_referenced_locally
  let revealAfterSearch: number | null = initial?.reveal ?? null;
  /** A new search (not a refresh) is running over results still shown: the view shows a spinner. */
  let researching = $state(false);
  const sortKey = () => (viewSort ? `${viewSort.desc ? "-" : "+"}${viewSort.field}${sortOver ? "!" : ""}` : "");
  const listingKey = () => (group ? `group:${group}` : `${selected}|${folder}|${ui().recursive}|${effectiveQuery}|${sortKey()}`);
  /** The opener's listing, when it is this one: the first search is skipped. */
  const seedNow = untrack(() => seed);
  let seeded = !!seedNow && seedNow.key === listingKey();
  if (seeded && seedNow) {
    ids = seedNow.ids;
    sections = seedNow.sections;
    scrollKey = seedNow.key;
    elapsed = seedNow.elapsed;
    searched = true;
    // Back from a viewer pane: no search runs, so go to the item it showed now.
    const reveal = revealAfterSearch;
    if (reveal != null && seedNow.ids.includes(reveal)) {
      revealAfterSearch = null;
      showClosed(reveal);
    }
  }

  /**
   * A split pane's viewer closed on item `id`: like the main viewer closing, the listing
   * goes to it and focuses it. Only a mouse selects it: on touch a selection means
   * selection mode. This explorer is new, so its own pointer history cannot tell.
   */
  function showClosed(id: number) {
    selection.set.clear();
    if (!isMobile && !matchMedia("(pointer: coarse)").matches) selection.set.add(id);
    selection.focus = id;
    selection.revealing = id;
  }
  /** The reveal asked for by `initial` (a split pane back from its viewer), not by "go to folder". */
  // svelte-ignore state_referenced_locally
  let revealIsClosed = initial?.reveal != null;
  async function runSearch(reset: boolean) {
    const seq = ++searchSeq;
    const key = listingKey();
    searching = true;
    researching = reset;
    try {
      const r = group
        ? await groupListing(group)
        : await api.search(effectiveQuery, selected, selected === null ? null : folder, ui().recursive, viewSort, sortOver);
      if (seq !== searchSeq) return;
      querySorted = r.query_sorted;
      ids = r.ids;
      sections = r.sections;
      scrollKey = key;
      elapsed = r.elapsed_ms;
      queryError = null;
      selection.retain(r.ids);
      if (reset) resetKey++;
      const reveal = revealAfterSearch;
      if (reveal != null && r.ids.includes(reveal)) {
        revealAfterSearch = null;
        if (revealIsClosed) showClosed(reveal);
        else {
          selection.set.clear();
          selection.set.add(reveal);
          selection.focus = reveal;
          selection.revealing = reveal;
        }
        revealIsClosed = false;
      }
    } catch (e) {
      if (seq === searchSeq) queryError = asCmdError(e).message;
    } finally {
      if (seq === searchSeq) {
        searching = false;
        researching = false;
        searched = true;
      }
    }
  }

  /** A temporary group's items in their order, without those no longer in the library. */
  async function groupListing(id: string) {
    const list = groups.get(id)?.ids ?? [];
    const found = new Set((list.length ? await api.mediaBrief(list) : []).map((b) => b.id));
    return { ids: list.filter((x) => found.has(x)), sections: { kind: "none", marks: [] } as Sections, elapsed_ms: 0, query_sorted: false };
  }

  /** Shows temporary group `g`: the viewer opened there goes round that group only. */
  function showGroup(g: TempGroup) {
    query = "";
    selected = null;
    lastSource = null;
    folder = "";
    group = g.id;
  }
  // Choosing anything else, or typing a search, leaves the group.
  $effect(() => {
    if (query.trim()) untrack(() => (group = null));
  });
  // A deleted group (here or in another window) is left too.
  $effect(() => {
    if (group && !groups.get(group)) group = null;
  });

  /** The selected items as a new temporary group, in the order they were selected. */
  function makeGroup() {
    const list = [...selection.set];
    if (!list.length) return;
    groups.add(list, (n) => t("group.name", { n }));
    selection.clear();
  }
  /** Items being added to a temporary group (the dialog choosing which). */
  let addingToGroup = $state<number[] | null>(null);
  $effect(() => {
    if (addingToGroup) return onBack(() => (addingToGroup = null));
  });
  // The group's own changes (items added, taken out, moved; here or in another window).
  $effect(() => {
    const g = groups.get(group);
    if (!g) return;
    g.ids;
    untrack(() => {
      if (scrollKey === listingKey()) runSearch(false);
    });
  });
  /** A drag in the view moved item `id` to position `to` of the group as shown. */
  function reorderGroup(id: number, to: number) {
    if (!group) return;
    const next = ids.filter((x) => x !== id);
    next.splice(Math.max(0, Math.min(to, next.length)), 0, id);
    ids = next;
    groups.reorder(group, next);
  }
  let confirmGroup = $state<TempGroup | null>(null);
  $effect(() => {
    if (confirmGroup) return onBack(() => (confirmGroup = null));
  });

  /** Goes to item `id`'s folder (no search, no sorting) and selects it there. */
  async function revealInLibrary(id: number) {
    const b = (await api.mediaBrief([id]).catch(() => []))[0];
    if (!b) return;
    showPeople = false;
    revealAfterSearch = id;
    revealIsClosed = false;
    const same = selected === b.source_id && folder === b.folder && !query;
    group = null;
    selected = b.source_id;
    lastSource = b.source_id;
    folder = b.folder;
    query = "";
    // Otherwise the changes above start a search.
    if (same) runSearch(false);
  }

  // svelte-ignore state_referenced_locally
  let lastSource: number | null = selected;
  $effect(() => {
    if (selected !== lastSource) {
      lastSource = selected;
      folder = "";
    }
  });

  $effect(() => {
    const src = selected;
    const f = folder;
    subfolders = [];
    if (src !== null) api.childFolders(src, f).then((list) => (subfolders = list)).catch(() => {});
  });

  // Image analysis works through what is shown first (desktop; phones do not analyse).
  $effect(() => {
    const shown = ids;
    if (isMobile || embedded) return;
    const timer = setTimeout(() => api.mlPrioritize(shown.slice(0, prefs.app?.ml.priority_items ?? 500)).catch(() => {}), ui().search_debounce_ms);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    effectiveQuery;
    selected;
    folder;
    ui().recursive;
    group;
    viewSort;
    sortOver;
    if (!restored || !sortsReady()) return;
    if (seeded) return void (seeded = false);
    const timer = setTimeout(() => runSearch(true), ui().search_debounce_ms);
    return () => clearTimeout(timer);
  });

  const folders = $derived<FolderItem[]>(
    selected !== null && !query.trim()
      ? subfolders.map((s) => ({ ...s, sourceId: selected!, path: folder ? `${folder}/${s.name}` : s.name }))
      : [],
  );

  // While scanning, refresh now and then so new files show up: at most every
  // `ui.scan_refresh_ms`, never while the last one runs or sooner than `scan_refresh_cost_factor`
  // times its duration (a large library's search holds the database for seconds), and not
  // while the viewer is open (once when it closes).
  let lastRefresh = 0;
  let scanSearching = false;
  let refreshAfterViewer = false;
  /** Files each running scan has recorded as new or changed (refreshes wait for more). */
  const scanRecorded = new Map<number, number>();
  async function scanRefresh() {
    scanSearching = true;
    const started = performance.now();
    try {
      await runSearch(false);
    } finally {
      scanSearching = false;
      lastRefresh = performance.now();
      lastSearchMs = lastRefresh - started;
    }
  }
  let lastSearchMs = 0;
  const unlisten = [
    onScan((e) => {
      scans[e.source_id] = e;
      // Only what the scan changed is looked up again: a scan that found everything as
      // it was leaves the view (and its cached details) alone.
      const recorded = e.added + e.updated;
      const before = scanRecorded.get(e.source_id) ?? 0;
      scanRecorded.set(e.source_id, recorded);
      if (e.done) {
        scanRecorded.delete(e.source_id);
        const changed = e.added + e.updated + e.moved + e.back + e.gone > 0 || e.changed_all || e.changed.length > 0;
        if (shards[e.source_id]) refreshShards();
        if (!changed) return;
        invalidate(e.changed_all ? undefined : e.changed);
        if (selected === e.source_id && e.added + e.moved + e.back + e.gone > 0)
          api.childFolders(e.source_id, folder).then((l) => (subfolders = l)).catch(() => {});
      } else if (recorded === before) return;
      if (viewing) {
        refreshAfterViewer = true;
        return;
      }
      const gap = Math.max(ui().scan_refresh_ms ?? 1500, lastSearchMs * (ui().scan_refresh_cost_factor ?? 4));
      if (e.done || (!scanSearching && performance.now() - lastRefresh > gap)) scanRefresh();
    }),
  ];
  // Other windows on the same workspace changed something.
  unlisten.push(
    onSync("media", (changed) => {
      invalidate(changed);
      runSearch(false);
    }),
    onSync("sources", () => refreshSources().then(() => runSearch(false))),
    onSync("saved", () => refreshSaved()),
    onSync("sorts", () => loadSorts(bundle.path, true)),
    onSync("settings", () => api.getSettings().then((s) => (settings = s))),
  );
  // Items found gone (failed to load, file missing): drop them from this and other windows.
  const onGone = (gone: number[]) => {
    broadcast("media", gone);
    runSearch(false);
  };
  goneListeners.add(onGone);
  onDestroy(() => {
    unlisten.forEach((p) => p.then((f) => f()));
    goneListeners.delete(onGone);
  });

  $effect(() => {
    refreshSources();
    api.getSettings().then((s) => (settings = s));
  });
  $effect(() => {
    i18n.queryLocale;
    refreshSaved();
  });

  // ---- actions
  async function addFolder() {
    const path = await pickFolder(t("side.addFolder"));
    if (!path) return;
    try {
      const s = await api.addLocalSource(path);
      await refreshSources();
      broadcast("sources");
      selected = s.id;
    } catch (e) {
      alert(asCmdError(e).message);
    }
  }

  async function removeSource(s: SourceRow) {
    if (!(await ask(t("side.removeConfirm", { name: s.name }), { kind: "warning" }))) return;
    const shardPath = s.driver === "shard" ? shards[s.id]?.path : undefined;
    const deleteData = !!shardPath && (await ask(t("side.removeShardData", { path: shardPath }), { kind: "warning" }));
    try {
      await api.removeSource(s.id, deleteData);
    } catch (e) {
      alert(asCmdError(e).message);
    }
    broadcast("sources");
    loadSorts(bundle.path, true);
    if (selected === s.id) selected = null;
    delete scans[s.id];
    await refreshSources();
    invalidate();
    runSearch(false);
  }

  async function deleteSaved(q: SavedQuery) {
    if (!(await ask(t("side.deleteSaved", { name: q.label }), { kind: "warning" }))) return;
    await api.deleteSavedQuery(q.id);
    refreshSaved();
    broadcast("saved");
  }

  /** The viewer shows media only: non-media files are left out, and opening one shows its panel. */
  function viewable(id: number, list: number[]): number[] | null {
    if (briefs.get(id)?.kind === "nonmedia") {
      setPanel(true);
      return null;
    }
    return list.filter((x) => x === id || briefs.get(x)?.kind !== "nonmedia");
  }

  function openViewer(id: number, all: number[]) {
    const list = viewable(id, all);
    const index = list ? list.indexOf(id) : -1;
    if (!list || index < 0) return;
    if (embedded) embedded.onopen(list, index, browseState(), group);
    else viewing = { list, index, group };
  }

  /** Desktop: the item in its own viewer window (falls back to the in-window viewer on mobile). */
  function openViewerWindow(id: number, all: number[]) {
    if (isMobile) return openViewer(id, all);
    const list = viewable(id, all);
    if (!list) return;
    const index = list.indexOf(id);
    if (index >= 0) api.openWindow({ kind: "viewer", ids: list, index }).catch((e) => alert(asCmdError(e).message));
  }

  function openExplorerWindow() {
    api.openWindow({ kind: "library", sourceId: selected, folder, query }).catch((e) => alert(asCmdError(e).message));
  }

  /** Chooses the shown folder's sort (kept in the library; see `views/sorts.svelte.ts`). */
  function setSort(s: SortSpec | null) {
    if (group) return;
    if (query.trim()) sortOver = !!s;
    setFolderSort(selected, folder, s);
  }

  /** A header: another field sorts ascending, the same one flips; descending goes back to what
   *  the folder follows when that is nothing (otherwise ascending again). */
  function toggleSort(field: string) {
    if (sort?.field !== field) setSort({ field, desc: false });
    else if (!sort.desc) setSort({ field, desc: true });
    else setSort(inheritedSort(selected, folder) ? { field, desc: false } : null);
  }

  function setView(key: "grid" | "list" | "tree") {
    ui().view_mode = key;
    savePrefs();
  }

  let tileTimer: ReturnType<typeof setTimeout> | undefined;
  function setTile(px: number) {
    if (!settings) return;
    settings.grid.tile_px = px;
    clearTimeout(tileTimer);
    tileTimer = setTimeout(() => api.saveSettings($state.snapshot(settings!) as Settings), settings.general.autosave_debounce_ms);
  }

  async function close() {
    if (embedded) return onclose();
    if (secondary) return getCurrentWindow().close();
    await api.closeBundle();
    onclose();
  }

  // ---- resizable columns
  function drag(e: PointerEvent, which: "sidebar" | "panel") {
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const start = which === "sidebar" ? ui().sidebar_width : ui().panel_width;
    const move = (ev: PointerEvent) => {
      const dx = ev.clientX - startX;
      if (which === "sidebar") ui().sidebar_width = Math.round(Math.min(420, Math.max(180, start + dx)));
      else ui().panel_width = Math.round(Math.min(720, Math.max(260, start - dx)));
    };
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      savePrefs();
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
  }

  // ---- keyboard
  let toolbar: Toolbar;
  function onKey(e: KeyboardEvent) {
    if (embedded && !embedded.active) return;
    if (!settings || viewing || modal || savingCurrent || copying || showSettings || showPeople || showDedup || sourceDialog || shardDialog || photosDialog || shardPanel !== null) return;
    const k = settings.keys;
    if (matches(e, k.focus_search)) toolbar?.focusSearch();
    else if (matches(e, k.query_editor)) modal = { editing: null };
    else if (matches(e, k.open_new_window) && selection.focus != null && !isTyping(e))
      openViewerWindow(selection.focus, ids.includes(selection.focus) ? ids : [selection.focus]);
    else if (isTyping(e)) return;
    else if (matches(e, k.toggle_panel)) setPanel(!panelVisible);
    else if (matches(e, k.view_grid)) setView("grid");
    else if (matches(e, k.view_list)) setView("list");
    else if (matches(e, k.view_tree)) setView("tree");
    else if (e.key === "Backspace" && selected !== null && folder) folder = folder.split("/").slice(0, -1).join("/");
    else return;
    e.preventDefault();
  }

  const scope = $derived(selected === null ? null : (sources.find((s) => s.id === selected) ?? null));

  // ---- narrow screens (phones): the sidebar is a drawer, the panel a bottom sheet, and
  // a touch selection gets its own action bar.
  // Measured on the library itself, which may be a split-view pane.
  let rootWidth = $state(0);
  const compact = $derived(rootWidth > 0 ? rootWidth <= 760 : matchMedia("(max-width: 760px)").matches);
  let drawer = $state(false);
  $effect(() => {
    if (!compact) drawer = false;
  });
  // ---- selection actions (selection bar, context menu)
  let confirmDelete = $state<number[] | null>(null);
  let deleting = $state(false);
  $effect(() => {
    if (confirmDelete) return onBack(() => (confirmDelete = null));
  });

  /** Albums of the photo library: their items can be copied, not renamed, moved or deleted. */
  const readOnlySources = $derived(new Set(sources.filter((s) => s.driver === "photos").map((s) => s.id)));
  const readOnlySelection = $derived(
    readOnlySources.size > 0 &&
      selection.set.size > 0 &&
      ((selected !== null && readOnlySources.has(selected)) ||
        [...selection.set].every((id) => {
          const b = briefs.get(id);
          return !!b && readOnlySources.has(b.source_id);
        })),
  );

  const menuItems = $derived<MenuItem[]>([
    { label: t("sel.info"), icon: "info", action: () => setPanel(true) },
    {
      label: t("sel.goToFolder"),
      icon: "folder",
      action: () => {
        const id = selection.focus != null && selection.set.has(selection.focus) ? selection.focus : [...selection.set][0];
        if (id != null) revealInLibrary(id);
      },
    },
    ...(selection.set.size === 1 && !readOnlySelection ? [{ label: t("sel.rename"), icon: "pencil" as const, action: () => startRename([...selection.set][0]) }] : []),
    ...(readOnlySelection ? [] : [{ label: t("sel.move"), icon: "folder" as const, action: () => startMove([...selection.set]) }]),
    ...(hasShard ? [{ label: t("sel.copyTo"), icon: "copy" as const, action: () => startCopy([...selection.set], []) }] : []),
    { label: t("sel.export"), icon: "download", action: () => exportSelected([...selection.set]) },
    { label: t("sel.makeGroup"), icon: "copy", action: makeGroup },
    ...(groups.list.length ? [{ label: t("sel.addToGroup"), icon: "plus" as const, action: () => (addingToGroup = [...selection.set]) }] : []),
    { label: t("sel.all"), icon: "checkSquare", action: () => selection.selectAll(ids) },
    { label: t("sel.clear"), icon: "x", action: () => selection.clear() },
    ...(readOnlySelection ? [] : [{ label: t("sel.delete"), icon: "trash" as const, danger: true, action: () => (confirmDelete = [...selection.set]) }]),
  ]);

  // ---- rename / move (within the item's own source; shards included)
  /** Renaming an item (`id`) or a folder (`folder`). */
  let renaming = $state<{ id?: number; folder?: FolderRef; name: string; error: string } | null>(null);
  let moving = $state<{ ids: number[]; folder?: FolderRef; sourceId: number; start: string } | null>(null);
  $effect(() => {
    if (renaming) return onBack(() => (renaming = null));
  });

  async function briefsOf(list: number[]): Promise<MediaBrief[]> {
    const missing = list.filter((id) => !briefs.has(id));
    if (missing.length) for (const b of await api.mediaBrief(missing)) briefs.set(b.id, b);
    return list.map((id) => briefs.get(id)).filter((b): b is MediaBrief => !!b);
  }

  function relocateError(e: unknown): string {
    const err = asCmdError(e);
    return err.code === "exists" ? t("rename.exists") : err.code === "unsupported" ? t("rename.unsupported") : err.message;
  }

  async function startRename(id: number) {
    const [b] = await briefsOf([id]);
    if (b) renaming = { id, name: b.name, error: "" };
  }

  async function commitRename() {
    if (!renaming) return;
    const { id, folder: f, name } = renaming;
    try {
      if (f) {
        const r = await api.renameFolder(f.sourceId, f.path, name);
        renaming = null;
        afterFolderChange();
        if (r.failed.length) alert(`${t("move.failed", { n: r.failed.length })}\n\n${r.failed.slice(0, 5).join("\n")}`);
        return;
      }
      if (id === undefined) return;
      await api.renameMedia(id, name);
      done(t("toast.rename"));
      renaming = null;
      afterRelocate([id]);
    } catch (e) {
      if (renaming) renaming.error = relocateError(e);
    }
  }

  async function startMove(list: number[]) {
    const bs = await briefsOf(list);
    const src = new Set(bs.map((b) => b.source_id));
    if (src.size !== 1) return alert(t("move.mixed"));
    moving = { ids: list, sourceId: bs[0].source_id, start: bs[0].folder };
  }

  async function commitMove(target: string) {
    if (!moving) return;
    const { ids: list, folder: f } = moving;
    moving = null;
    if (f) {
      try {
        const r = await api.moveFolder(f.sourceId, f.path, target);
        afterFolderChange();
        if (r.failed.length) alert(`${t("move.failed", { n: r.failed.length })}\n\n${r.failed.slice(0, 5).join("\n")}`);
      } catch (e) {
        alert(relocateError(e));
      }
      return;
    }
    try {
      const r = await api.moveMediaTo(list, target);
      afterRelocate(list);
      if (r.failed.length) alert(`${t("move.failed", { n: r.failed.length })}\n\n${r.failed.slice(0, 5).join("\n")}`);
    } catch (e) {
      alert(relocateError(e));
    }
  }

  function afterRelocate(list: number[]) {
    invalidate(list);
    broadcast("media", list);
    runSearch(false);
    if (selected !== null) api.childFolders(selected, folder).then((l) => (subfolders = l)).catch(() => {});
  }

  // ---- copy to another source: into a shard, or out of one (only while the bundle has a shard)
  type FolderPick = { sourceId: number; path: string };
  let copying = $state<{
    ids: number[];
    folders: FolderPick[];
    targets: { id: number; name: string }[];
    /** The items are deleted where they were once copied. */
    move?: boolean;
    /** Told whether the copy started (the duplicate finder waits for it). */
    started?: (ok: boolean) => void;
  } | null>(null);
  $effect(() => {
    if (copying) return onBack(() => cancelCopy());
  });

  function cancelCopy() {
    copying?.started?.(false);
    copying = null;
  }

  /** Writable sources an item can go to from the duplicate finder: any but its own. */
  async function startTransfer(list: number[], move: boolean): Promise<boolean> {
    const origin = new Set((await briefsOf(list)).map((b) => b.source_id));
    const targets = sources
      .filter((s) => !origin.has(s.id) && s.enabled && !offline.includes(s.id) && ["shard", "local", "bundle"].includes(s.driver))
      .map((s) => ({ id: s.id, name: s.name }));
    if (targets.length === 0) {
      alert(t("copy.noTargetAny"));
      return false;
    }
    return new Promise((started) => (copying = { ids: list, folders: [], targets, move, started }));
  }

  // A move deletes the originals after copying: look again once it is done.
  let pendingMove = false;
  let moveRunning = false;
  $effect(() => {
    const now = tasks.list.some((x) => x.kind === "copy_to_source" && x.state === "running");
    if (moveRunning && !now) {
      moveRunning = false;
      runSearch(false);
    }
    if (now && pendingMove) {
      pendingMove = false;
      moveRunning = true;
    }
  });

  /** Items of shards may go anywhere else; anything else only into a shard. */
  async function startCopy(list: number[], folders: FolderPick[]) {
    const origin = new Set([...(await briefsOf(list)).map((b) => b.source_id), ...folders.map((f) => f.sourceId)]);
    const isShard = (id: number) => sources.find((s) => s.id === id)?.driver === "shard";
    const fromShards = [...origin].every(isShard);
    const targets = sources
      .filter((s) => !origin.has(s.id) && s.enabled && !offline.includes(s.id) && (fromShards || s.driver === "shard"))
      .map((s) => ({ id: s.id, name: s.name }));
    if (targets.length === 0) return alert(t("copy.noTarget"));
    copying = { ids: list, folders, targets };
  }

  async function commitCopy(dest: string, to: number) {
    const c = copying;
    copying = null;
    if (!c) return;
    // Runs in the background (status bar); the target's rescan brings the copies in.
    try {
      await api.copyToSource(c.ids, c.folders, to, dest, c.move);
      if (c.move) {
        pendingMove = true;
        broadcast("media", c.ids);
      }
      c.started?.(true);
    } catch (e) {
      c.started?.(false);
      alert(asCmdError(e).message);
    }
  }

  // ---- folder actions (a folder's context menu)
  const parentOf = (path: string) => path.split("/").slice(0, -1).join("/");
  const baseName = (path: string) => path.split("/").at(-1) ?? path;

  /** Shows a folder of any source (the tree lists every source). */
  function openFolder(f: FolderRef) {
    if (selected !== f.sourceId) {
      selected = f.sourceId;
      lastSource = f.sourceId;
    }
    folder = f.path;
    selection.clear();
  }

  /** Goes to the folder holding folder `f` (no search, no sorting) and selects `f` there. */
  function revealFolder(f: FolderRef) {
    showPeople = false;
    selected = f.sourceId;
    lastSource = f.sourceId;
    folder = parentOf(f.path);
    query = "";
    selection.selectFolder(f);
  }

  function folderAction(run: (f: FolderRef) => void) {
    return () => {
      if (selection.folder) run(selection.folder);
    };
  }

  /** Several folders selected: only what applies to all of them at once. */
  const foldersMenuItems = $derived<MenuItem[]>([
    { label: t("sel.info"), icon: "info", action: () => setPanel(true) },
    { label: t("sel.export"), icon: "download", action: () => exportFolders([...selection.folders]) },
    ...(hasShard
      ? [{ label: t("sel.copyTo"), icon: "copy" as const, action: () => startCopy([], selection.folders.map((f) => ({ sourceId: f.sourceId, path: f.path }))) }]
      : []),
    { label: t("sel.delete"), icon: "trash", danger: true, action: () => (confirmFolderDelete = [...selection.folders]) },
  ]);

  const folderMenuItems = $derived<MenuItem[]>([
    { label: t("folder.open"), icon: "folder", action: folderAction(openFolder) },
    { label: t("sel.goToFolder"), icon: "arrowUp", action: folderAction(revealFolder) },
    { label: t("sel.info"), icon: "info", action: () => setPanel(true) },
    ...(isMobile
      ? []
      : [
          {
            label: t("folder.openWindow"),
            icon: "external" as const,
            action: folderAction((f) =>
              api.openWindow({ kind: "library", sourceId: f.sourceId, folder: f.path, query: "" }).catch((e) => alert(asCmdError(e).message)),
            ),
          },
        ]),
    { label: t("sel.rename"), icon: "pencil", action: folderAction((f) => (renaming = { folder: f, name: baseName(f.path), error: "" })) },
    { label: t("sel.move"), icon: "folder", action: folderAction((f) => (moving = { ids: [], folder: f, sourceId: f.sourceId, start: parentOf(f.path) })) },
    { label: t("sel.export"), icon: "download", action: folderAction(exportFolder) },
    ...(hasShard ? [{ label: t("sel.copyTo"), icon: "copy" as const, action: folderAction((f) => startCopy([], [{ sourceId: f.sourceId, path: f.path }])) }] : []),
    { label: t("sel.delete"), icon: "trash", danger: true, action: folderAction((f) => (confirmFolderDelete = [f])) },
  ]);

  let confirmFolderDelete = $state<FolderRef[] | null>(null);
  $effect(() => {
    if (confirmFolderDelete) return onBack(() => (confirmFolderDelete = null));
  });

  async function deleteFolderConfirmed() {
    const list = confirmFolderDelete;
    if (!list) return;
    deleting = true;
    try {
      const failed: string[] = [];
      for (const f of list) failed.push(...(await api.deleteFolder(f.sourceId, f.path)).failed);
      afterFolderChange();
      if (failed.length) alert(`${t("del.failed", { n: failed.length })}\n\n${failed.slice(0, 5).join("\n")}`);
    } catch (e) {
      alert(asCmdError(e).message);
    } finally {
      deleting = false;
      confirmFolderDelete = null;
    }
  }

  /** Paths changed under a folder: everything cached about paths is stale. */
  function afterFolderChange() {
    loadSorts(bundle.path, true);
    selection.clear();
    invalidate();
    broadcast("media");
    runSearch(false);
    if (selected !== null) api.childFolders(selected, folder).then((l) => (subfolders = l)).catch(() => {});
    resetKey++;
  }

  async function exportSelected(list: number[]) {
    const dest = await pickFolder(t("panel.exportTo"));
    if (dest) api.exportMedia(list, dest).catch((e) => alert(asCmdError(e).message));
  }

  async function exportFolder(f: FolderRef) {
    return exportFolders([f]);
  }

  async function exportFolders(list: FolderRef[]) {
    const dest = await pickFolder(t("panel.exportTo"));
    if (!dest) return;
    for (const f of list) api.exportFolder(f.sourceId, f.path, dest).catch((e) => alert(asCmdError(e).message));
  }

  async function deleteConfirmed() {
    if (!confirmDelete) return;
    const list = confirmDelete;
    deleting = true;
    try {
      const r = await api.deleteMedia(list);
      selection.clear();
      broadcast("media", list);
      runSearch(false);
      if (r.failed.length) alert(`${t("del.failed", { n: r.failed.length })}\n\n${r.failed.slice(0, 5).join("\n")}`);
    } catch (e) {
      alert(asCmdError(e).message);
    } finally {
      deleting = false;
      confirmDelete = null;
    }
  }

  function setPanel(on: boolean) {
    if (embedded) return void (localPanel = on);
    ui().panel_visible = on;
    savePrefs();
  }

  // ---- save the current search
  /** The query as it would be saved: plain words become a name search, the header sort is kept. */
  const currentText = $derived.by(() => {
    let q = query.trim();
    if (q && !/[()]/.test(q)) q = `name(contains:${quoteParam(q)})`;
    if (sort && sortOver) q = `${q ? q + " AND " : ""}${sort.desc ? "sort desc" : "sort asc"}(${sort.field})`;
    return q;
  });
  const canSaveCurrent = $derived(!!query.trim() && !queryError && !saved.some((q) => q.text === query));
  let savingCurrent = $state<{ label: string; error: string } | null>(null);
  $effect(() => {
    if (savingCurrent) return onBack(() => (savingCurrent = null));
  });
  async function commitSaveCurrent() {
    if (!savingCurrent) return;
    try {
      const id = await api.saveQuery(null, savingCurrent.label.trim(), currentText);
      savingCurrent = null;
      await refreshSaved();
      broadcast("saved");
      // Show the saved search as the active one (its text is the normalized form).
      const q = saved.find((x) => x.id === id);
      if (q) query = q.text;
    } catch (e) {
      if (savingCurrent) savingCurrent.error = asCmdError(e).message;
    }
  }

  // Back button: open layers first (registered later, so they run first), then up a folder.
  $effect(() =>
    onBack(() => {
      if (selected !== null && folder) folder = folder.split("/").slice(0, -1).join("/");
      else return PASS;
    }),
  );
  $effect(() => {
    if (drawer) return onBack(() => (drawer = false));
  });
  $effect(() => {
    if (compact && panelVisible && !viewing) return onBack(() => setPanel(false));
  });
  // Only when selection mode starts or ends: registering again on every toggle would put
  // it above the info sheet opened meanwhile, and Back would clear instead of closing that.
  const selecting = $derived(compact && (selection.set.size > 0 || selection.folders.length > 0));
  $effect(() => {
    if (selecting) return onBack(() => selection.clear());
  });
</script>

<svelte:window onkeydown={onKey} />

<div class="lib-root" class:embedded={!!embedded} bind:clientWidth={rootWidth}>
  <div
    class="app"
    class:compact
    style:--sidebar="{ui().sidebar_width}px"
    style:--panel="{panelVisible ? ui().panel_width : 0}px"
    class:no-panel={!panelVisible}
  >
    {#if drawer}
      <div class="drawer-scrim" role="presentation" transition:fade onclick={() => (drawer = false)}></div>
    {/if}
    <!-- In the drawer, picking anything in the sidebar closes it. -->
    <div
      class="sidebar"
      class:open={drawer}
      role="presentation"
      onclick={(e) => {
        if (compact && (e.target as Element).closest("button.item")) drawer = false;
      }}
    >
      <Sidebar
        {bundle}
        {sources}
        {selected}
        {scans}
        {saved}
        activeQuery={query}
        {offline}
        {replicas}
        cansavecurrent={canSaveCurrent}
        closeLabel={embedded ? t("side.closeSplit") : undefined}
        onsavecurrent={() => (savingCurrent = { label: "", error: "" })}
        {secondary}
        {shards}
        onselect={(id) => {
          // "All media" starts over: no query left from before.
          if (id === null) query = "";
          group = null;
          selectSource(id);
        }}
        groups={groups.list}
        activeGroup={group}
        onshowgroup={showGroup}
        ondeletegroup={(g) => (confirmGroup = g)}
        onaddfolder={addFolder}
        onaddnetwork={() => (sourceDialog = { source: null })}
        onaddshard={() => (shardDialog = true)}
        onaddphotos={isIOS ? () => (photosDialog = true) : undefined}
        onrescan={(s) => api.scanSource(s.id)}
        onedit={(s) => (s.driver === "shard" ? (shardPanel = s.id) : (sourceDialog = { source: s }))}
        onremove={removeSource}
      oncopy={hasShard ? (s) => startCopy([], [{ sourceId: s.id, path: "" }]) : undefined}
      onmirror={embedded ? undefined : (s) => (mirroring = s)}
        onrunsaved={(q) => ((group = null), (query = q.text))}
        oneditsaved={(q) => (modal = { editing: q })}
        ondeletesaved={deleteSaved}
        onsettings={() => (showSettings = true)}
        onpeople={embedded ? undefined : () => (showPeople = true)}
        ondedup={embedded ? undefined : () => (showDedup = true)}
        onprojects={embedded || !proOn() ? undefined : () => (showProjects = true)}
        onfiles={embedded || !proOn() ? undefined : () => (showFiles = true)}
        onclose={close}
        onsave={() => api.saveBundle().catch((e) => alert(asCmdError(e).message))}
        onrename={async (name) => {
          try {
            onbundle(await api.renameBundle(name));
          } catch (e) {
            throw asCmdError(e).message;
          }
        }}
      />
      <div class="resizer" role="separator" aria-orientation="vertical" onpointerdown={(e) => drag(e, "sidebar")}></div>
    </div>

    <main>
      <Toolbar
        bind:this={toolbar}
        bind:query
        {scope}
        groupName={groups.get(group)?.name ?? null}
        {folder}
        {settings}
        error={queryError}
        viewKey={view.key}
        {sort}
        onsetsort={setSort}
        onfolder={(f) => (folder = f)}
        onview={setView}
        ontile={setTile}
        onadvanced={() => (modal = { editing: null })}
        onnewwindow={isMobile ? undefined : openExplorerWindow}
        onmenu={compact ? () => (drawer = true) : undefined}
        {panelVisible}
        onpanel={() => setPanel(!panelVisible)}
      />
      {#if compact && selection.set.size > 0}
        <div class="selbar" transition:slide={{ y: -8 }}>
          <button class="icon-btn" aria-label={t("sel.clear")} onclick={() => selection.clear()}><Icon name="x" size={16} /></button>
          <span class="grow tabular">{t("sel.count", { n: selection.set.size })}</span>
          <button class="btn sm ghost" onclick={() => selection.selectAll(ids)}><Icon name="checkSquare" size={14} />{t("sel.all")}</button>
          <button class="btn sm primary" onclick={() => setPanel(true)}><Icon name="info" size={14} />{t("sel.info")}</button>
          {#if !readOnlySelection}
            <button class="btn sm danger" onclick={() => (confirmDelete = [...selection.set])}><Icon name="trash" size={14} />{t("sel.delete")}</button>
          {/if}
        </div>
      {:else if compact && selection.folders.length > 0}
        <div class="selbar" transition:slide={{ y: -8 }}>
          <button class="icon-btn" aria-label={t("sel.clear")} onclick={() => selection.clear()}><Icon name="x" size={16} /></button>
          <span class="grow tabular">{t("sel.folders", { n: selection.folders.length })}</span>
          <button class="btn sm primary" onclick={() => setPanel(true)}><Icon name="info" size={14} />{t("sel.info")}</button>
          <button class="btn sm danger" onclick={() => (confirmFolderDelete = [...selection.folders])}><Icon name="trash" size={14} />{t("sel.delete")}</button>
        </div>
      {/if}
      {#if queryError}
        <div class="qerror"><Icon name="alert" size={13} /><span>{queryError}</span></div>
      {/if}
      <div class="view">
        {#if !sourcesLoaded}
          <div class="empty"><span class="spinner"></span><p>{t("lib.loading")}</p></div>
        {:else if sources.length === 0}
          <div class="empty">
            <Icon name="folderPlus" size={36} stroke={1.2} />
            <p>{t("lib.empty")}</p>
            <button class="btn primary" onclick={addFolder}><Icon name="plus" size={14} />{t("side.addFolder")}</button>
            {#if isIOS}<button class="btn" onclick={() => (photosDialog = true)}><Icon name="image" size={14} />{t("side.addPhotos")}</button>{/if}
          </div>
        {:else if settings}
          {#if ids.length === 0 && folders.length === 0 && view.key !== "tree" && (searching || !searched)}
            <div class="empty"><span class="spinner"></span><p>{t("lib.loading")}</p></div>
          {:else if ids.length === 0 && folders.length === 0 && view.key !== "tree"}
            <div class="empty"><Icon name="search" size={30} stroke={1.3} /><p>{t("lib.noResults")}</p></div>
          {:else}
            {#key decoderEpoch}
            <view.component
              {ids}
              {folders}
              {selection}
              {resetKey}
              {scrollKey}
              sections={sectionMarks}
              tile={settings.grid.tile_px}
              showNames={settings.grid.show_names}
              folderPreview={settings.grid.folder_preview ?? 2}
              overscan={settings.grid.overscan_rows}
              {columns}
              rowPx={ui().row_px}
              {sort}
              tree={{ sources: sources.map((s) => ({ id: s.id, name: s.name })), sourceId: selected, folder, query: effectiveQuery, sortOver }}
              onsort={toggleSort}
              onopen={openViewer}
              onopenwindow={openViewerWindow}
              onfolder={(p) => (folder = p)}
              reorder={group ? { holdMs: settings.grid.reorder_hold_ms ?? 400, onmove: reorderGroup } : undefined}
            />
            {/key}
            {#if researching}
              <div class="researching" transition:fade><span class="spinner"></span></div>
            {/if}
          {/if}
        {/if}
      </div>
    </main>

    <!-- Narrow screens: the panel is a sheet over everything, so it makes way for the viewer. -->
    {#if panelVisible && !(compact && viewing)}
      <div class="panel" out:slide={{ y: compact ? 80 : 0, duration: compact ? undefined : 0 }}>
        <div class="resizer left" role="separator" aria-orientation="vertical" onpointerdown={(e) => drag(e, "panel")}></div>
        <RightPanel
          focus={selection.focus}
          selected={selectedIds}
          folders={selection.folders}
          onopen={(id) => openViewer(id, ids.includes(id) ? ids : [id])}
          onopenwindow={isMobile ? undefined : (id) => openViewerWindow(id, ids.includes(id) ? ids : [id])}
          onclose={compact ? () => setPanel(false) : undefined}
          onchanged={() => {
            // Folder edits may have reached every item inside.
            const changed = selection.folders.length ? undefined : selectedIds;
            invalidate(changed);
            broadcast("media", changed);
            runSearch(false);
          }}
        />
      </div>
    {/if}

    <div class="status">
      <HeifBanner
        oninstalled={() => {
          // Thumbnails that could not be made before get another try.
          invalidate();
          broadcast("media");
          decoderEpoch++;
        }}
      />
      <StatusBar count={ids.length} {elapsed} selected={selection.set.size} />
    </div>
  </div>
</div>

{#if savingCurrent}
  <div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (savingCurrent = null)}>
    <div out:pop class="dialog confirm" role="dialog" aria-modal="true" aria-labelledby="savecur-title">
      <header><h2 id="savecur-title">{t("side.saveCurrent.title")}</h2></header>
      <div class="body form">
        <p class="query-text">{currentText}</p>
        <!-- svelte-ignore a11y_autofocus -->
        <input
          class="input"
          placeholder={t("side.saveCurrent.name")}
          bind:value={savingCurrent.label}
          autofocus
          onkeydown={(e) => e.key === "Enter" && savingCurrent?.label.trim() && commitSaveCurrent()}
        />
        {#if savingCurrent.error}<p class="err">{savingCurrent.error}</p>{/if}
      </div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" onclick={() => (savingCurrent = null)}>{t("common.cancel")}</button>
        <button class="btn primary" disabled={!savingCurrent.label.trim()} onclick={commitSaveCurrent}>{t("common.save")}</button>
      </footer>
    </div>
  </div>
{/if}

{#if modal}
  <QueryModal
    initial={modal.editing?.text ?? query}
    editing={modal.editing}
    onapply={(text) => {
      query = text;
      modal = null;
    }}
    onclose={() => (modal = null)}
    onsaved={() => {
      refreshSaved();
      broadcast("saved");
    }}
  />
{/if}

{#if selection.folderMenu && selection.folders.length}
  <ContextMenu
    x={selection.folderMenu.x}
    y={selection.folderMenu.y}
    items={selection.folder ? folderMenuItems : foldersMenuItems}
    onclose={() => (selection.folderMenu = null)}
  />
{/if}

{#if selection.menu && selection.set.size > 0}
  <ContextMenu x={selection.menu.x} y={selection.menu.y} items={menuItems} onclose={() => (selection.menu = null)} />
{/if}

{#if renaming}
  <div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (renaming = null)}>
    <div out:pop class="dialog confirm" role="dialog" aria-modal="true" aria-labelledby="ren-title">
      <header><h2 id="ren-title">{t("rename.title")}</h2></header>
      <div class="body form">
        <!-- svelte-ignore a11y_autofocus -->
        <input
          class="input"
          bind:value={renaming.name}
          autofocus
          onfocus={(e) => {
            const dot = renaming?.folder ? -1 : e.currentTarget.value.lastIndexOf(".");
            e.currentTarget.setSelectionRange(0, dot > 0 ? dot : e.currentTarget.value.length);
          }}
          onkeydown={(e) => e.key === "Enter" && renaming?.name.trim() && commitRename()}
        />
        {#if renaming.error}<p class="err">{renaming.error}</p>{/if}
      </div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" onclick={() => (renaming = null)}>{t("common.cancel")}</button>
        <button class="btn primary" disabled={!renaming.name.trim()} onclick={commitRename}>{t("common.save")}</button>
      </footer>
    </div>
  </div>
{/if}


{#if moving}
  <MoveDialog
    sourceId={moving.sourceId}
    sourceName={sources.find((s) => s.id === moving!.sourceId)?.name ?? ""}
    start={moving.start}
    exclude={moving.folder?.path ?? null}
    onpick={commitMove}
    onclose={() => (moving = null)}
  />
{/if}

{#if confirmDelete}
  <div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && !deleting && (confirmDelete = null)}>
    <div out:pop class="dialog confirm" role="alertdialog" aria-modal="true" aria-labelledby="del-title">
      <header><h2 id="del-title">{t("del.title")}</h2></header>
      <div class="body"><p class="text">{t("del.body", { n: confirmDelete.length.toLocaleString() })}</p></div>
      <footer class:choices={!!group}>
        <span class="grow"></span>
        <button class="btn ghost" disabled={deleting} onclick={() => (confirmDelete = null)}>{t("common.cancel")}</button>
        {#if group}
          <button
            class="btn"
            disabled={deleting}
            onclick={() => {
              if (group && confirmDelete) groups.removeItems(group, confirmDelete);
              confirmDelete = null;
              selection.clear();
            }}><Icon name="minus" size={14} />{t("group.removeFrom")}</button
          >
        {/if}
        <button class="btn danger" disabled={deleting} onclick={deleteConfirmed}>
          {#if deleting}<span class="spinner"></span>{:else}<Icon name="trash" size={14} />{/if}{t("del.confirm")}
        </button>
      </footer>
    </div>
  </div>
{/if}

{#if addingToGroup}
  {@const list = addingToGroup}
  <div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (addingToGroup = null)}>
    <div out:pop class="dialog confirm" role="dialog" aria-modal="true" aria-labelledby="group-add-title">
      <header><h2 id="group-add-title">{t("group.addTitle")}</h2></header>
      <div class="body">
        <p class="text">{t("group.addBody", { n: list.length.toLocaleString() })}</p>
        <div class="group-pick">
          {#each groups.list as g (g.id)}
            <button
              class="btn ghost"
              onclick={() => {
                groups.addItems(g.id, list);
                addingToGroup = null;
                selection.clear();
              }}><Icon name="copy" size={14} /><span class="grow">{g.name}</span><span class="tabular faint">{g.ids.length}</span></button
            >
          {/each}
        </div>
      </div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" onclick={() => (addingToGroup = null)}>{t("common.cancel")}</button>
      </footer>
    </div>
  </div>
{/if}

{#if confirmGroup}
  {@const g = confirmGroup}
  <div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (confirmGroup = null)}>
    <div out:pop class="dialog confirm" role="alertdialog" aria-modal="true" aria-labelledby="group-del-title">
      <header><h2 id="group-del-title">{t("group.deleteTitle")}</h2></header>
      <div class="body"><p class="text">{t("group.deleteBody", { name: g.name, n: g.ids.length.toLocaleString() })}</p></div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" onclick={() => (confirmGroup = null)}>{t("common.cancel")}</button>
        <button
          class="btn danger"
          onclick={() => {
            groups.remove(g.id);
            confirmGroup = null;
          }}><Icon name="trash" size={14} />{t("common.remove")}</button
        >
      </footer>
    </div>
  </div>
{/if}

{#if confirmFolderDelete}
  {@const list = confirmFolderDelete}
  {@const n = list.reduce((a, f) => a + f.count, 0).toLocaleString()}
  <div out:fade class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && !deleting && (confirmFolderDelete = null)}>
    <div out:pop class="dialog confirm" role="alertdialog" aria-modal="true" aria-labelledby="fdel-title">
      <header><h2 id="fdel-title">{t("folder.delTitle")}</h2></header>
      <div class="body"><p class="text">
          {list.length === 1 ? t("folder.delBody", { name: baseName(list[0].path), n }) : t("folder.delBodyMany", { folders: list.length, n })}
        </p></div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" disabled={deleting} onclick={() => (confirmFolderDelete = null)}>{t("common.cancel")}</button>
        <button class="btn danger" disabled={deleting} onclick={deleteFolderConfirmed}>
          {#if deleting}<span class="spinner"></span>{:else}<Icon name="trash" size={14} />{/if}{t("del.confirm")}
        </button>
      </footer>
    </div>
  </div>
{/if}

{#if sourceDialog}
  <SourceDialog
    source={sourceDialog.source}
    onclose={() => (sourceDialog = null)}
    ondone={async (s) => {
      sourceDialog = null;
      await refreshSources();
      broadcast("sources");
      selected = s.id;
      runSearch(false);
    }}
  />
{/if}

{#if photosDialog}
  <PhotosDialog
    {sources}
    onclose={() => (photosDialog = false)}
    ondone={async (s) => {
      photosDialog = false;
      await refreshSources();
      broadcast("sources");
      selected = s.id;
      runSearch(false);
    }}
  />
{/if}

{#if shardDialog}
  <ShardDialog
    {bundle}
    {sources}
    onclose={() => (shardDialog = false)}
    ondone={async (s) => {
      shardDialog = false;
      await refreshSources();
      broadcast("sources");
      selected = s.id;
      runSearch(false);
    }}
  />
{/if}

{#if shardPanel !== null}
  {@const src = sources.find((s) => s.id === shardPanel)}
  {#if src}
    <ShardPanel
      source={src}
      status={shards[src.id] ?? null}
      {bundle}
      {sources}
      onclose={() => (shardPanel = null)}
      onchanged={async () => {
        await refreshSources();
        broadcast("sources");
        invalidate();
        runSearch(false);
      }}
    />
  {/if}
{/if}

{#if showSettings && settings}
  <SettingsPanel {settings} {bundle} {onbundle} onclose={() => (showSettings = false)} />
{/if}


{#if mirroring}
  <MirrorDialog
    source={mirroring}
    {sources}
    onclose={() => (mirroring = null)}
    onchange={() => {
      // Replica mode decides what searches show: here and in other windows.
      refreshReplicas();
      invalidate();
      runSearch(false);
      broadcast("sources");
    }}
  />
{/if}

{#if showDedup}
  <DedupDialog
    {sources}
    initial={selected}
    onchange={() => runSearch(false)}
    onclose={() => (showDedup = false)}
    onreveal={(id) => {
      showDedup = false;
      revealInLibrary(id);
    }}
    onexport={exportSelected}
    ontransfer={startTransfer}
  />
{/if}

<!-- Above the duplicate finder, which can start a copy. -->
{#if copying}
  <MoveDialog
    sourceId={copying.targets[0].id}
    sourceName={copying.targets[0].name}
    start=""
    targets={copying.targets}
    title={copying.move ? t("copy.moveTitle") : t("copy.title")}
    action={copying.move ? t("copy.moveHere") : t("copy.here")}
    onpick={commitCopy}
    onclose={cancelCopy}
  />
{/if}

{#if !embedded}
  <CopyConflict />
{/if}

{#if showPeople}
  <PeopleView
    hidden={viewing != null}
    onopen={openViewer}
    onreveal={revealInLibrary}
    onclose={() => (showPeople = false)}
    onshow={(q) => {
      // A person's photos: everything with their name, in every source.
      selected = null;
      lastSource = null;
      folder = "";
      query = q;
      showPeople = false;
    }}
  />
{/if}

{#if showProjects && proOn()}
  <ProjectsView {sources} onclose={() => (showProjects = false)} onimported={() => runSearch(false)} />
{/if}

{#if showFiles && proOn()}
  <FileBrowser
    {sources}
    scanning={Object.values(scans).some((s) => !s.done)}
    hidden={viewing != null}
    onopen={openViewer}
    onclose={() => (showFiles = false)}
  />
{/if}

{#if viewing && settings}
  <ViewerShell
    panes={[{ ids: viewing.list, index: viewing.index, group: viewing.group }]}
    {settings}
    {bundle}
    browseFrom={browseState()}
    browseSeed={{ key: scrollKey, ids, sections, elapsed }}
    onclose={(id) => {
      viewing = null;
      let refreshed: Promise<void> = Promise.resolve();
      if (refreshAfterViewer) {
        refreshAfterViewer = false;
        // The viewer's info panel may have edited any item it showed.
        invalidate();
        refreshed = scanRefresh().catch(() => {});
      }
      if (id !== undefined) {
        // A multiple selection (or, on touch, selection mode) made before the viewer opened
        // stays as it was; otherwise the last viewed item becomes the selection.
        const keep = selection.set.size > 1 || (selection.touch && selection.set.size > 0);
        if (!keep) {
          selection.set.clear();
          // On touch a selection means selection mode; just remember where the viewer was.
          if (!selection.touch) selection.set.add(id);
        }
        selection.focus = id;
        // Back to where the last viewed item is in the listing, not where the viewer opened.
        // Only once the listing is current, and only if it lists the item: otherwise the
        // request would stay pending and jump the listing much later.
        refreshed.then(() => {
          if (ids.includes(id)) selection.revealing = id;
        });
      }
    }}
    onchanged={() => {
      broadcast("media");
      // The listing is hidden behind the viewer: search again when it closes, not while
      // the viewer is reading (a search can hold the database for seconds).
      refreshAfterViewer = true;
    }}
  />
{/if}

<style>
  .lib-root {
    height: 100vh;
  }
  .lib-root.embedded {
    height: 100%;
  }
  .app {
    display: grid;
    grid-template-columns: var(--sidebar) minmax(0, 1fr) var(--panel);
    grid-template-rows: minmax(0, 1fr) auto;
    height: 100%;
  }
  .sidebar,
  .panel {
    position: relative;
    min-width: 0;
    min-height: 0;
  }
  .status {
    grid-column: 1 / -1;
  }
  main {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .view {
    flex: 1;
    min-height: 0;
    position: relative;
  }
  /* A new search over the results still shown. */
  .researching {
    position: absolute;
    inset: 0;
    z-index: 4;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--bg) 40%, transparent);
    pointer-events: none;
  }
  .researching .spinner {
    width: 28px;
    height: 28px;
  }
  .resizer {
    position: absolute;
    top: 0;
    bottom: 0;
    right: -4px;
    width: 8px;
    z-index: 5;
    cursor: col-resize;
  }
  .resizer.left {
    left: -4px;
    right: auto;
  }
  .resizer:hover,
  .resizer:active {
    background: linear-gradient(to right, transparent 3px, var(--accent-line) 3px, var(--accent-line) 5px, transparent 5px);
  }
  .qerror {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 16px 6px;
    padding: 6px 12px;
    border-radius: var(--radius-pill);
    background: color-mix(in srgb, var(--danger) 12%, transparent);
    color: var(--danger);
    font-size: 12px;
  }
  .qerror span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty {
    height: 100%;
    display: grid;
    place-items: center;
    align-content: center;
    gap: 12px;
    color: var(--faint);
  }
  .empty p {
    margin: 0;
    color: var(--muted);
  }
  .confirm {
    width: min(420px, 100%);
  }
  .confirm .err {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
  .confirm .query-text {
    margin: 0;
    font-family: var(--font-editor);
    font-size: 12px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .group-pick {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-top: 10px;
    max-height: 50vh;
    overflow-y: auto;
  }
  .group-pick .btn {
    justify-content: flex-start;
  }
  .group-pick .faint {
    color: var(--faint);
    font-size: 12px;
  }
  .confirm .text {
    margin: 0;
    line-height: 1.5;
  }
  .selbar {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 8px 6px;
    padding: 4px 6px;
    border-radius: var(--radius-pill);
    background: var(--accent-soft);
    color: var(--fg);
    font-weight: 500;
  }
  .drawer-scrim {
    position: fixed;
    inset: 0;
    z-index: 34;
    background: var(--scrim);
    animation: vp-fade var(--t-med) var(--ease);
  }
  .app.compact {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr) auto;
  }
  .compact .sidebar {
    position: fixed;
    top: 0;
    bottom: 0;
    left: 0;
    width: min(320px, 86%);
    z-index: 35;
    transform: translateX(-102%);
    transition: transform var(--t-med) var(--ease);
  }
  .compact .sidebar.open {
    transform: none;
    box-shadow: var(--shadow);
  }
  .compact .panel {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    height: 64%;
    z-index: 33;
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
    overflow: hidden;
    background: var(--surface);
    border-top: 1px solid var(--border);
    box-shadow: var(--shadow);
    animation: vp-sheet var(--t-med) var(--ease);
  }
  .compact .resizer {
    display: none;
  }
  @keyframes vp-sheet {
    from {
      transform: translateY(30%);
      opacity: 0;
    }
  }
</style>
