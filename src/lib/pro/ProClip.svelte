<script lang="ts">
  import { t } from "../i18n.svelte";
  import Icon from "../ui/Icon.svelte";
  import type { ProEditor } from "./editor.svelte";
  import { coverScale } from "./layout";
  import * as M from "./model";

  /** Settings of the picked clip. */
  let { ed, onclose }: { ed: ProEditor; onclose?: () => void } = $props();

  const clip = $derived(ed.sel?.clip ?? null);
  const asset = $derived(clip ? (ed.assets.get(clip.asset) ?? null) : null);
  const set = (f: (c: M.Clip) => void) =>
    ed.change(() => {
      const c = ed.sel?.clip;
      if (c) f(c);
    });

  /** The scale and speed sliders move in equal steps of ratio, 1× in the middle. */
  const toLog = (v: number, span: number) => (Math.log2(v) / span) * 100;
  const fromLog = (p: number, span: number) => 2 ** ((p / 100) * span);
  const near = (v: number, to: number, by: number) => (Math.abs(v - to) < by ? to : v);

  const crop = $derived(clip?.crop ?? { x: 0, y: 0, w: 1, h: 1 });
  type Side = "l" | "r" | "t" | "b";
  const cut = $derived({ l: crop.x, r: 1 - crop.x - crop.w, t: crop.y, b: 1 - crop.y - crop.h });
  function setCrop(side: Side, v: number) {
    const c = { ...cut, [side]: v };
    // Some of the picture is always left.
    const other: Side = { l: "r", r: "l", t: "b", b: "t" }[side] as Side;
    c[side] = Math.max(0, Math.min(v, 0.95 - c[other]));
    set((x) => (x.crop = c.l + c.r + c.t + c.b < 1e-6 ? null : { x: c.l, y: c.t, w: 1 - c.l - c.r, h: 1 - c.t - c.b }));
  }
  const pct = (v: number) => `${Math.round(v * 100)}%`;
  const reset = () => set((c) => Object.assign(c, { x: 0.5, y: 0.5, scale: 1, rotate_deg: 0, opacity: 1, turn_deg: 0, crop: null }));
  function cover() {
    const a = asset;
    if (a?.width && a.height) set((c) => Object.assign(c, { x: 0.5, y: 0.5, rotate_deg: 0, scale: coverScale(c, a.width!, a.height!, ed.project.output) }));
  }
  const SPEEDS = [0.25, 0.5, 1, 1.5, 2, 4];
</script>

{#snippet slider(label: string, value: number, min: number, max: number, step: number, shown: string, on: (v: number) => void, home: number)}
  <label class="row">
    <span class="lb">{label}</span>
    <input type="range" {min} {max} {step} {value} aria-label={label} aria-valuetext={shown} oninput={(e) => on(Number(e.currentTarget.value))} />
    <button class="val tabular" onclick={(e) => (e.preventDefault(), on(home))} title={t("pro.clip.home")}>{shown}</button>
  </label>
{/snippet}

<div class="inspector">
  {#if !clip || !asset}
    <div class="none"><Icon name="sliders" size={24} stroke={1.3} /><p>{t("pro.clip.none")}</p></div>
  {:else}
    <header>
      <Icon name={asset.kind === "audio" ? "music" : asset.kind} size={14} />
      <span class="title">{asset.name}</span>
      {#if onclose}<button class="icon-btn sm" onclick={onclose} aria-label={t("common.close")}><Icon name="x" size={14} /></button>{/if}
    </header>
    <div class="scroll">
      {#if asset.kind !== "audio"}
        <section>
          <h4>{t("pro.clip.picture")}</h4>
          {@render slider(t("pro.clip.scale"), toLog(clip.scale, 4), -100, 100, 0.5, pct(clip.scale), (v) => set((c) => (c.scale = near(fromLog(v, 4), 1, 0.02))), 0)}
          {@render slider(t("pro.clip.rotate"), clip.rotate_deg, -180, 180, 1, `${Math.round(clip.rotate_deg)}°`, (v) => set((c) => (c.rotate_deg = near(v, 0, 2.5))), 0)}
          {@render slider(t("pro.clip.opacity"), clip.opacity, 0, 1, 0.01, pct(clip.opacity), (v) => set((c) => (c.opacity = v)), 1)}
          {@render slider(t("pro.clip.x"), clip.x, -0.5, 1.5, 0.005, pct(clip.x - 0.5), (v) => set((c) => (c.x = near(v, 0.5, 0.012))), 0.5)}
          {@render slider(t("pro.clip.y"), clip.y, -0.5, 1.5, 0.005, pct(clip.y - 0.5), (v) => set((c) => (c.y = near(v, 0.5, 0.012))), 0.5)}
          <div class="btns">
            <button class="btn sm" onclick={() => set((c) => (c.turn_deg = (((c.turn_deg - 90) % 360) + 360) % 360))} title={t("edit.rotateLeft")} aria-label={t("edit.rotateLeft")}><Icon name="rotateLeft" size={14} /></button>
            <button class="btn sm" onclick={() => set((c) => (c.turn_deg = (c.turn_deg + 90) % 360))} title={t("edit.rotateRight")} aria-label={t("edit.rotateRight")}><Icon name="rotateRight" size={14} /></button>
            <button class="btn sm" onclick={cover}><Icon name="maximize" size={13} />{t("pro.clip.cover")}</button>
            <button class="btn sm" onclick={reset}><Icon name="refresh" size={13} />{t("pro.clip.reset")}</button>
          </div>
        </section>
      {/if}
      {#if asset.kind === "image"}
        <section>
          <h4>{t("pro.clip.time")}</h4>
          {@render slider(t("pro.clip.length"), Math.min(30, M.lenOf(clip) / 1000), 0.1, 30, 0.1, `${(M.lenOf(clip) / 1000).toFixed(1)}s`, (v) => ed.change((p) => M.setLength(p, clip!.id, v * 1000, ed.conf.ripple)), ed.conf.image_secs)}
        </section>
      {:else}
        <section>
          <h4>{t("pro.clip.speed")}</h4>
          {@render slider(t("pro.clip.speed"), toLog(clip.speed, 3), -100, 100, 0.5, `${Number(clip.speed.toFixed(2))}×`, (v) => ed.change((p) => M.setSpeed(p, clip!.id, near(Math.round(fromLog(v, 3) * 100) / 100, 1, 0.04), ed.conf.ripple)), 0)}
          <div class="btns">
            {#each SPEEDS as s (s)}
              <button class="btn sm" class:primary={Math.abs(clip.speed - s) < 1e-6} onclick={() => ed.change((p) => M.setSpeed(p, clip!.id, s, ed.conf.ripple))}>{s}×</button>
            {/each}
          </div>
        </section>
      {/if}
      {#if asset.has_audio}
        <section>
          <h4>{t("pro.clip.sound")}</h4>
          {@render slider(t("pro.volume"), clip.muted ? 0 : clip.volume, 0, 1, 0.01, clip.muted ? t("pro.muted") : pct(clip.volume), (v) => set((c) => ((c.volume = v), (c.muted = false))), 1)}
          <div class="btns">
            <button class="btn sm" class:primary={clip.muted} aria-pressed={clip.muted} onclick={() => set((c) => (c.muted = !c.muted))}
              ><Icon name={clip.muted ? "volumeMute" : "volume"} size={14} />{clip.muted ? t("pro.unmuteTrack") : t("pro.muteTrack")}</button
            >
          </div>
        </section>
      {/if}
      {#if asset.kind !== "audio"}
        <section>
          <h4>{t("pro.clip.crop")}</h4>
          {@render slider(t("pro.clip.left"), cut.l, 0, 0.95, 0.005, pct(cut.l), (v) => setCrop("l", v), 0)}
          {@render slider(t("pro.clip.right"), cut.r, 0, 0.95, 0.005, pct(cut.r), (v) => setCrop("r", v), 0)}
          {@render slider(t("pro.clip.top"), cut.t, 0, 0.95, 0.005, pct(cut.t), (v) => setCrop("t", v), 0)}
          {@render slider(t("pro.clip.bottom"), cut.b, 0, 0.95, 0.005, pct(cut.b), (v) => setCrop("b", v), 0)}
        </section>
      {/if}
    </div>
  {/if}
</div>

<style>
  .inspector {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    background: var(--surface);
  }
  header {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 40px;
    padding: 0 8px 0 14px;
    border-bottom: 1px solid var(--border);
    color: var(--fg-2);
  }
  .title {
    flex: 1;
    min-width: 0;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 4px 14px 16px;
  }
  section {
    padding: 10px 0 6px;
  }
  section + section {
    border-top: 1px solid var(--border);
  }
  h4 {
    margin: 0 0 4px;
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    font-size: 12px;
  }
  .lb {
    width: 58px;
    flex-shrink: 0;
    color: var(--fg-2);
  }
  .row input {
    flex: 1;
    min-width: 0;
    accent-color: var(--accent);
    touch-action: pan-y;
  }
  .val {
    width: 50px;
    padding: 3px 0;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--fg);
    font: inherit;
    text-align: right;
  }
  .val:hover {
    color: var(--accent);
  }
  .btns {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 4px 0;
  }
  .none {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 8px;
    height: 100%;
    padding: 20px;
    color: var(--muted);
    text-align: center;
  }
</style>
