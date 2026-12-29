<script lang="ts">
  import { untrack } from "svelte";
  import { api, asCmdError, type SourceRow } from "../api";
  import { t } from "../i18n.svelte";
  import MoveDialog from "../MoveDialog.svelte";
  import { pickFolder } from "../pick.svelte";
  import { fraction, tasks } from "../tasks.svelte";
  import { toast } from "../toast.svelte";
  import Icon from "../ui/Icon.svelte";
  import type { ProEditor } from "./editor.svelte";
  import { render } from "./render.svelte";
  import type { Project } from "./model";

  /** Saving the project, rendering it to a video, and exporting it with its files. */
  let { ed }: { ed: ProEditor } = $props();

  let sources = $state<SourceRow[]>([]);
  let target = $state<{ source: number; folder: string } | null>(null);
  let picking = $state(false);
  // svelte-ignore state_referenced_locally
  let name = $state(ed.project.name);
  let exporting = $state(false);
  /** Where the project's first item is, or the first source. */
  api
    .listSources()
    .then((l) => {
      sources = l;
      untrack(() => {
        const p = ed.project;
        const a = p.assets.find((x) => x.id === p.origin && x.source_id !== null) ?? p.assets.find((x) => x.source_id !== null && x.kind !== "audio");
        const source = l.find((s) => s.id === a?.source_id);
        if (a && source) target = { source: source.id, folder: a.rel_path.includes("/") ? a.rel_path.slice(0, a.rel_path.lastIndexOf("/")) : "" };
        else if (l.length) target = { source: l[0].id, folder: "" };
      });
    })
    .catch(() => {});
  const sourceName = $derived(sources.find((s) => s.id === target?.source)?.name ?? "");

  const task = $derived(tasks.list.find((x) => x.kind === "render" && x.state === "running"));
  const done = $derived(task ? fraction(task) : null);
  const exportTask = $derived(tasks.list.find((x) => x.kind === "project_export" && x.state === "running"));

  async function start() {
    if (!target || render.busy) return;
    ed.pause();
    await ed.save();
    render.run($state.snapshot(ed.project) as Project, target.source, target.folder, name.trim() || ed.project.name);
  }
  async function exportProject() {
    if (!(await ed.save())) return;
    const dest = await pickFolder(t("pro.export.pick"));
    if (!dest) return;
    exporting = true;
    try {
      const r = await api.projectExport(ed.project.uid, dest);
      toast(r.missing.length ? t("pro.export.doneMissing", { n: r.missing.length }) : t("pro.export.done", { path: r.path }), r.missing.length ? "alert" : "check");
    } catch (e) {
      const err = asCmdError(e);
      if (err.code !== "cancelled") toast(err.message, "alert");
    } finally {
      exporting = false;
    }
  }
  const Q = [0, 8, 16, 30, 50];
</script>

<div class="pane">
  <h3>{t("pro.tab.export")}</h3>
  <div class="card">
    <div class="row">
      <span class="state {ed.saveState}"><Icon name={ed.saveState === "error" ? "alert" : ed.saveState === "saved" ? "check" : "save"} size={15} /></span>
      <span class="grow">
        <b>{t("pro.save.title")}</b>
        <small>{ed.saveState === "error" ? ed.saveError : ed.saveState === "saved" ? t("pro.save.saved") : t("pro.save.dirty")}</small>
      </span>
      <button class="btn" disabled={ed.saveState === "saved" || ed.saveState === "saving"} onclick={() => ed.save()}><Icon name="save" size={14} />{t("common.save")}</button>
    </div>
  </div>

  <div class="card">
    <div class="col">
      <b>{t("pro.render.title")}</b>
      <small>{t("pro.render.help", { w: ed.project.output.width, h: ed.project.output.height, fps: ed.project.output.fps })}</small>
    </div>
    <label class="row"><span class="lb">{t("pro.render.name")}</span><input class="input grow" bind:value={name} /></label>
    <div class="row">
      <span class="lb">{t("pro.render.folder")}</span>
      <button class="btn grow place" disabled={!sources.length} onclick={() => (picking = true)}
        ><Icon name="folder" size={14} /><span>{target ? [sourceName, target.folder].filter(Boolean).join(" / ") : "–"}</span></button
      >
    </div>
    <div class="row">
      <span class="lb">{t("pro.render.quality")}</span>
      <div class="seg grow">
        {#each Q as q (q)}<button class:on={ed.conf.bitrate_mbps === q} onclick={() => ed.set("bitrate_mbps", q)}>{q ? `${q}M` : t("pro.render.auto")}</button>{/each}
      </div>
    </div>
    <div class="col">
      {#if render.busy}
        <div class="progress">
          <span class="bar"><i style:width="{(done ?? 0) * 100}%"></i></span>
          <span class="tabular">{Math.round((done ?? 0) * 100)}%</span>
          <button class="btn sm" disabled={!task?.cancellable} onclick={() => task && api.cancelTask(task.id).catch(() => {})}>{t("common.cancel")}</button>
        </div>
      {:else}
        <button class="btn primary block big" disabled={ed.total <= 0 || !target} onclick={start}><Icon name="render" size={16} />{t("pro.render.start")}</button>
      {/if}
      {#if render.error}<p class="err">{render.error}</p>{/if}
      {#if render.done && !render.busy}<p class="ok"><Icon name="check" size={14} />{t("pro.render.done")}</p>{/if}
    </div>
  </div>

  <div class="card">
    <div class="row">
      <span class="grow"><b>{t("pro.export.title")}</b><small>{t("pro.export.help")}</small></span>
      <button class="btn" disabled={exporting} onclick={exportProject}
        >{#if exporting}<span class="spinner"></span>{exportTask ? `${Math.round((fraction(exportTask) ?? 0) * 100)}%` : ""}{:else}<Icon name="folderPlus" size={14} />{t("pro.export.start")}{/if}</button
      >
    </div>
  </div>
</div>

{#if picking && target}
  <MoveDialog
    sourceId={target.source}
    {sourceName}
    start={target.folder}
    targets={sources.map((s) => ({ id: s.id, name: s.name }))}
    title={t("pro.render.pick")}
    action={t("pro.render.here")}
    onpick={(folder, source) => ((target = { source, folder }), (picking = false))}
    onclose={() => (picking = false)}
  />
{/if}

<style>
  .pane {
    height: 100%;
    overflow-y: auto;
    padding: 14px 14px 20px;
    background: var(--surface);
  }
  h3 {
    margin: 0 2px 10px;
    font-size: 14px;
  }
  .card {
    margin-bottom: 10px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
  }
  .card > * + * {
    border-top: 1px solid var(--border);
  }
  .row,
  .col {
    padding: 10px 14px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .lb {
    width: 62px;
    flex-shrink: 0;
    color: var(--fg-2);
  }
  b {
    display: block;
    font-weight: 500;
  }
  small {
    display: block;
    color: var(--muted);
    font-size: 11.5px;
  }
  .state {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 50%;
    background: var(--surface-3);
    color: var(--muted);
  }
  .state.saved {
    color: var(--ok);
  }
  .state.error {
    color: var(--danger);
  }
  .btn,
  .input {
    background: var(--surface-3);
  }
  .btn.primary {
    background: var(--accent);
  }
  .place {
    justify-content: flex-start;
    overflow: hidden;
  }
  .place span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .seg {
    display: flex;
    background: var(--surface-3);
  }
  .seg button {
    flex: 1;
    padding: 0 4px;
  }
  .seg .on {
    background: var(--accent);
    color: var(--accent-fg);
  }
  .big {
    height: 40px;
  }
  .progress {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 40px;
  }
  .bar {
    flex: 1;
    height: 6px;
    border-radius: 999px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width var(--t-med) linear;
  }
  .err {
    margin: 8px 0 0;
    color: var(--danger);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .ok {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 8px 0 0;
    color: var(--ok);
    font-size: 12px;
  }
</style>
