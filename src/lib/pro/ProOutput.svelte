<script lang="ts">
  import { fmtDuration } from "../format";
  import { t } from "../i18n.svelte";
  import Icon from "../ui/Icon.svelte";
  import type { ProEditor } from "./editor.svelte";
  import { evenSize } from "./model";

  /** Project settings: name, picture size and shape, frame rate, background, lost files. */
  let { ed, onrelink }: { ed: ProEditor; onrelink: () => void } = $props();
  const o = $derived(ed.project.output);

  const RATIOS: [number, number][] = [[16, 9], [9, 16], [1, 1], [4, 3], [3, 4], [21, 9]];
  const SIZES = [480, 720, 1080, 1440, 2160];
  const FPS = [24, 25, 30, 50, 60];
  const short = $derived(Math.min(o.width, o.height));
  const isRatio = (a: number, b: number) => Math.abs(o.width / o.height - a / b) < 0.01;

  /** `side` is the shorter one: "1080p" upright is 1080 wide. */
  function resize(ratio: number, side: number) {
    ed.change((p) => {
      p.output.width = evenSize(ratio >= 1 ? side * ratio : side);
      p.output.height = evenSize(ratio >= 1 ? side : side / ratio);
    });
  }
  function custom(key: "width" | "height", el: HTMLInputElement) {
    const n = Number(el.value);
    if (n >= 16) ed.change((p) => (p.output[key] = evenSize(n)));
    el.value = String(o[key]);
  }
  const lost = $derived(ed.project.assets.filter((a) => ed.missing.includes(a.id) && ed.project.tracks.some((x) => x.clips.some((c) => c.asset === a.id))));
</script>

<div class="pane">
  <h3>{t("pro.tab.output")}</h3>
  <div class="card">
    <label class="row"
      ><b>{t("pro.name")}</b>
      <input class="input grow" value={ed.project.name} onchange={(e) => ed.change((p) => (p.name = e.currentTarget.value.trim() || p.name))} /></label
    >
  </div>
  <div class="card">
    <div class="col">
      <b>{t("pro.ratio")}</b>
      <div class="ratios">
        {#each RATIOS as [a, b] (`${a}:${b}`)}
          <button class:on={isRatio(a, b)} onclick={() => resize(a / b, short)}>
            <span class="shape" style:width="{a >= b ? 24 : (24 * a) / b}px" style:height="{a >= b ? (24 * b) / a : 24}px"></span>{a}:{b}
          </button>
        {/each}
      </div>
    </div>
    <div class="col">
      <b>{t("pro.size")}</b>
      <div class="seg">
        {#each SIZES as s (s)}<button class:on={short === s} onclick={() => resize(o.width / o.height, s)}>{s === 2160 ? "4K" : `${s}p`}</button>{/each}
      </div>
      <div class="custom">
        <input class="input num" type="number" value={o.width} aria-label={t("pro.width")} onchange={(e) => custom("width", e.currentTarget)} />
        <span>×</span>
        <input class="input num" type="number" value={o.height} aria-label={t("pro.height")} onchange={(e) => custom("height", e.currentTarget)} />
        <span class="grow"></span>
        <button class="btn sm" onclick={() => ed.matchFirst()}><Icon name="film" size={13} />{t("pro.match")}</button>
      </div>
    </div>
  </div>
  <div class="card">
    <div class="col">
      <b>{t("pro.fps")}</b>
      <div class="seg">
        {#each FPS as f (f)}<button class:on={o.fps === f} onclick={() => ed.change((p) => (p.output.fps = f))}>{f}</button>{/each}
        {#if !FPS.includes(o.fps)}<button class="on">{o.fps}</button>{/if}
      </div>
    </div>
    <label class="row"
      ><b class="grow">{t("pro.background")}</b>
      <input type="color" value={o.background} oninput={(e) => ed.change((p) => (p.output.background = e.currentTarget.value))} /></label
    >
  </div>
  {#if lost.length}
    <div class="card">
      <div class="col"><b class="warn"><Icon name="alert" size={14} />{t("pro.lost", { n: lost.length })}</b></div>
      {#each lost as a (a.id)}
        <div class="row">
          <span class="grow lostname">{a.name}</span>
          <button class="btn sm" onclick={() => ((ed.relinking = a.id), onrelink())}>{t("pro.relink")}</button>
        </div>
      {/each}
    </div>
  {/if}
  <p class="sum tabular">{o.width}×{o.height} · {o.fps} fps · {fmtDuration(ed.total)} · {t("pro.clipCount", { n: ed.project.tracks.reduce((n, x) => n + x.clips.length, 0) })}</p>
</div>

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
  .row,
  .col {
    padding: 10px 14px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .card > * + * {
    border-top: 1px solid var(--border);
  }
  b {
    font-weight: 500;
  }
  .col > b {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 8px;
  }
  .warn {
    color: var(--warn);
    margin: 0 !important;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .input {
    background: var(--surface-3);
  }
  .ratios {
    display: grid;
    grid-template-columns: repeat(6, 1fr);
    gap: 4px;
  }
  .ratios button {
    display: grid;
    grid-template-rows: 28px auto;
    place-items: center;
    gap: 4px;
    padding: 6px 0;
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--muted);
    font-size: 11px;
    transition: background var(--t-fast) var(--ease);
  }
  .ratios button:hover {
    background: var(--hover);
  }
  .ratios .on {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .shape {
    border: 1.5px solid currentColor;
    border-radius: 3px;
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
  .custom {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 8px;
    color: var(--muted);
  }
  .num {
    width: 74px;
    text-align: center;
  }
  input[type="color"] {
    width: 46px;
    height: 28px;
    padding: 0;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: none;
  }
  .lostname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sum {
    margin: 4px;
    color: var(--muted);
    font-size: 12px;
  }
</style>
