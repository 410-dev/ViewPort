<script lang="ts">
  import { onDestroy } from "svelte";
  import { api, asCmdError, thumbUrl, type ProjectRow, type SourceRow } from "../api";
  import { onBack } from "../back.svelte";
  import { fmtDate, fmtDuration } from "../format";
  import { t } from "../i18n.svelte";
  import MoveDialog from "../MoveDialog.svelte";
  import { pickFolder } from "../pick.svelte";
  import { broadcast, onSync } from "../sync";
  import { fraction, tasks } from "../tasks.svelte";
  import { toast } from "../toast.svelte";
  import ContextMenu, { type MenuItem } from "../ui/ContextMenu.svelte";
  import { fade, pop } from "../ui/motion";
  import Icon from "../ui/Icon.svelte";
  import { newProject, openProject, pro } from "./pro.svelte";

  /** The library's video projects: new, open, rename, copy, delete, export, import. */
  let { onclose, sources, onimported }: { onclose: () => void; sources: SourceRow[]; onimported: () => void } = $props();

  let rows = $state<ProjectRow[]>([]);
  let loaded = $state(false);
  async function refresh() {
    rows = await api.projectList().catch((e) => (toast(asCmdError(e).message, "alert"), []));
    loaded = true;
  }
  // Also after a project was closed: its name, length and picture may be new.
  $effect(() => {
    if (!pro.editor) refresh();
  });
  const off = onSync("projects", refresh);
  onDestroy(() => off.then((f) => f()));
  $effect(() => {
    if (!pro.editor) return onBack(onclose);
  });

  let menu = $state<{ x: number; y: number; row: ProjectRow } | null>(null);
  const items = $derived.by<MenuItem[]>(() => {
    const r = menu?.row;
    if (!r) return [];
    const del: MenuItem = { label: t("pro.delete"), icon: "trash", danger: true, action: () => (deleting = r) };
    if (r.error) return [del];
    return [
      { label: t("pro.open"), icon: "film", action: () => openProject(r.uid) },
      { label: t("pro.rename"), icon: "pencil", action: () => ((renaming = r), (newName = r.name)) },
      { label: t("pro.copy"), icon: "copy", action: () => copy(r) },
      { label: t("pro.export.menu"), icon: "folderPlus", action: () => exportRow(r) },
      del,
    ];
  });

  async function edit(r: ProjectRow, f: (p: import("./model").Project) => void) {
    try {
      const { project } = await api.projectLoad(r.uid);
      f(project);
      await api.projectSave(project);
      broadcast("projects");
    } catch (e) {
      toast(asCmdError(e).message, "alert");
    }
    refresh();
  }
  const copy = (r: ProjectRow) =>
    edit(r, (p) => {
      p.uid = "";
      p.created_ms = 0;
      p.name = t("pro.copyName", { name: p.name });
    });
  let renaming = $state<ProjectRow | null>(null);
  let newName = $state("");
  function rename() {
    const [r, name] = [renaming, newName.trim()];
    renaming = null;
    if (r && name && name !== r.name) edit(r, (p) => (p.name = name));
  }
  let deleting = $state<ProjectRow | null>(null);
  async function remove() {
    const r = deleting;
    deleting = null;
    if (!r) return;
    await api.projectDelete(r.uid).catch((e) => toast(asCmdError(e).message, "alert"));
    broadcast("projects");
    refresh();
  }
  $effect(() => {
    if (renaming || deleting) return onBack(() => ((renaming = null), (deleting = null)));
  });

  let busy = $state(false);
  const work = $derived(tasks.list.find((x) => (x.kind === "project_import" || x.kind === "project_export") && x.state === "running"));
  async function exportRow(r: ProjectRow) {
    const dest = await pickFolder(t("pro.export.pick"));
    if (!dest) return;
    busy = true;
    try {
      const x = await api.projectExport(r.uid, dest);
      toast(x.missing.length ? t("pro.export.doneMissing", { n: x.missing.length }) : t("pro.export.done", { path: x.path }), x.missing.length ? "alert" : "check");
    } catch (e) {
      const err = asCmdError(e);
      if (err.code !== "cancelled") toast(err.message, "alert");
    } finally {
      busy = false;
    }
  }

  /** The exported folder picked, while its place in the library is being chosen. */
  let importing = $state<string | null>(null);
  const writable = $derived(sources.filter((s) => s.enabled));
  async function startImport() {
    const p = await pickFolder(t("pro.import.pick"));
    if (!p) return;
    if (!writable.length) return void toast(t("pro.import.noSource"), "alert");
    importing = p;
  }
  async function finishImport(folder: string, source: number) {
    const path = importing;
    importing = null;
    if (!path) return;
    busy = true;
    try {
      const r = await api.projectImport(path, source, folder);
      toast(t("pro.import.done", { copied: r.copied, linked: r.linked }));
      if (r.missing.length) toast(t("pro.import.missing", { n: r.missing.length }), "alert");
      broadcast("projects");
      if (r.copied) onimported();
    } catch (e) {
      const err = asCmdError(e);
      if (err.code === "not_a_project") toast(t("pro.import.notProject"), "alert");
      else if (err.code !== "cancelled") toast(err.message, "alert");
    } finally {
      busy = false;
      refresh();
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && !pro.editor && !menu && !renaming && !deleting && !importing && onclose()} />

<div class="view" transition:fade role="dialog" aria-modal="true" aria-label={t("side.projects")}>
  <header>
    <button class="btn primary new" onclick={() => newProject()} disabled={pro.opening} title={t("pro.new")} aria-label={t("pro.new")}><Icon name="plus" size={18} /></button>
    <h2>{t("side.projects")}</h2>
    <button class="btn" onclick={startImport} disabled={busy}><Icon name="download" size={14} />{t("pro.import.start")}</button>
    <button class="icon-btn" onclick={onclose} aria-label={t("common.close")}><Icon name="x" size={17} /></button>
  </header>
  {#if work}
    <div class="work" transition:pop>
      <span class="spinner"></span><span class="what">{work.kind === "project_import" ? t("pro.import.busy") : t("pro.export.busy")} {work.detail}</span>
      <span class="tabular">{Math.round((fraction(work) ?? 0) * 100)}%</span>
      <button class="btn sm" onclick={() => work && api.cancelTask(work.id).catch(() => {})}>{t("common.cancel")}</button>
    </div>
  {/if}
  <div class="scroll">
    {#if !loaded}
      <div class="none"><span class="spinner"></span></div>
    {:else if !rows.length}
      <div class="none">
        <Icon name="projects" size={38} stroke={1.2} />
        <p>{t("pro.none")}</p>
        <button class="btn primary" onclick={() => newProject()}><Icon name="plus" size={14} />{t("pro.new")}</button>
      </div>
    {/if}
    <div class="grid">
      {#each rows as r (r.uid)}
        <div
          class="card"
          class:bad={!!r.error}
          role="presentation"
          transition:pop
          oncontextmenu={(e) => {
            e.preventDefault();
            menu = { x: e.clientX, y: e.clientY, row: r };
          }}
        >
          <button class="open" onclick={() => !r.error && openProject(r.uid)} disabled={pro.opening}>
            <span class="pic">
              {#if r.thumb !== null}<img src={thumbUrl(r.thumb)} alt="" loading="lazy" draggable="false" />{:else}<Icon name={r.error ? "alert" : "film"} size={28} stroke={1.2} />{/if}
              {#if !r.error}<span class="dur tabular">{fmtDuration(r.duration_ms)}</span>{/if}
              {#if r.missing}<span class="lost" title={t("pro.lost", { n: r.missing })}><Icon name="alert" size={12} />{r.missing}</span>{/if}
            </span>
            <span class="name">{r.error ? t("pro.broken") : r.name}</span>
            <small class="tabular">{r.error ?? `${fmtDate(r.modified_ms)} · ${r.width}×${r.height}`}</small>
          </button>
          <button
            class="icon-btn sm more"
            aria-label={t("pro.more", { name: r.name })}
            onclick={(e) => {
              const b = e.currentTarget.getBoundingClientRect();
              menu = { x: b.left, y: b.bottom + 4, row: r };
            }}><Icon name="dots" size={16} /></button
          >
        </div>
      {/each}
    </div>
  </div>
</div>

{#if menu}<ContextMenu x={menu.x} y={menu.y} {items} onclose={() => (menu = null)} />{/if}

{#if importing}
  <MoveDialog
    sourceId={writable[0].id}
    sourceName={writable[0].name}
    start=""
    targets={writable.map((s) => ({ id: s.id, name: s.name }))}
    title={t("pro.import.where")}
    action={t("pro.import.here")}
    onpick={finishImport}
    onclose={() => (importing = null)}
  />
{/if}

{#if renaming}
  <div class="scrim" out:fade role="presentation" onclick={(e) => e.target === e.currentTarget && (renaming = null)}>
    <div class="dialog confirm" out:pop role="dialog" aria-modal="true" aria-labelledby="pro-rename">
      <header><h2 id="pro-rename">{t("pro.rename")}</h2></header>
      <div class="body">
        <!-- svelte-ignore a11y_autofocus -->
        <input class="input wide" bind:value={newName} autofocus aria-label={t("pro.name")} onkeydown={(e) => e.key === "Enter" && rename()} />
      </div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" onclick={() => (renaming = null)}>{t("common.cancel")}</button>
        <button class="btn primary" disabled={!newName.trim()} onclick={rename}>{t("common.save")}</button>
      </footer>
    </div>
  </div>
{/if}

{#if deleting}
  <div class="scrim" out:fade role="presentation" onclick={(e) => e.target === e.currentTarget && (deleting = null)}>
    <div class="dialog confirm" out:pop role="alertdialog" aria-modal="true" aria-labelledby="pro-del">
      <header><h2 id="pro-del">{t("pro.deleteTitle")}</h2></header>
      <div class="body"><p class="text"><strong>{deleting.name}</strong></p><p class="text">{t("pro.deleteBody")}</p></div>
      <footer>
        <span class="grow"></span>
        <button class="btn ghost" onclick={() => (deleting = null)}>{t("common.cancel")}</button>
        <button class="btn danger" onclick={remove}><Icon name="trash" size={14} />{t("pro.delete")}</button>
      </footer>
    </div>
  </div>
{/if}

<style>
  .view {
    position: fixed;
    inset: 0;
    z-index: 36;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  header {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
  }
  .new {
    width: 38px;
    height: 38px;
    padding: 0;
    justify-content: center;
  }
  h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 16px;
  }
  .work {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 12px 8px;
    padding: 7px 8px 7px 14px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    font-size: 12px;
  }
  .what {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 4px 12px 24px;
  }
  .none {
    display: grid;
    place-items: center;
    gap: 12px;
    padding: 70px 20px;
    color: var(--muted);
    text-align: center;
  }
  .none p {
    margin: 0;
    max-width: 320px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 14px 12px;
  }
  .card {
    position: relative;
    min-width: 0;
  }
  .open {
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    text-align: left;
  }
  .pic {
    position: relative;
    display: grid;
    place-items: center;
    aspect-ratio: 16 / 10;
    border-radius: var(--radius-lg);
    overflow: hidden;
    background: var(--tile);
    color: var(--faint);
    transition: transform var(--t-fast) var(--ease);
  }
  .open:active .pic {
    transform: scale(0.97);
  }
  .pic img {
    position: absolute;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .dur,
  .lost {
    position: absolute;
    bottom: 7px;
    padding: 1px 7px;
    border-radius: 999px;
    background: rgb(0 0 0 / 0.62);
    color: #fff;
    font-size: 11px;
  }
  .dur {
    right: 7px;
  }
  .lost {
    left: 7px;
    display: flex;
    align-items: center;
    gap: 3px;
    color: var(--warn);
  }
  .name {
    display: block;
    padding: 7px 30px 0 2px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  small {
    display: block;
    padding: 0 30px 0 2px;
    color: var(--muted);
    font-size: 11px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bad .name {
    color: var(--danger);
  }
  .more {
    position: absolute;
    right: 0;
    bottom: 5px;
  }
  .wide {
    width: 100%;
  }
  .grow {
    flex: 1;
  }
</style>
