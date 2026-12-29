<script lang="ts">
  import { t } from "../i18n.svelte";
  import Icon from "../ui/Icon.svelte";
  import type { ProEditor } from "./editor.svelte";
  import { boxOf, hits } from "./layout";
  import { endOf, type Clip } from "./model";
  import ProLayer from "./ProLayer.svelte";

  /**
   * The picture at the playhead, and the transport under it. A tap picks the clip on top;
   * the picked one is dragged, pinched and turned right here.
   */
  let { ed, handles }: { ed: ProEditor; handles: boolean } = $props();

  let areaW = $state(0);
  let areaH = $state(0);
  const out = $derived(ed.project.output);
  /** Screen pixels per output pixel. */
  const k = $derived(Math.max(0.001, Math.min((areaW - 16) / out.width, (areaH - 16) / out.height)));

  // ---- layers: what plays now, what comes next, and the picked clip's neighbours in time
  const layers = $derived.by(() => {
    const ahead = ed.conf.lookahead_ms;
    const pos = Math.min(ed.pos, Math.max(0, ed.total - ed.frameMs / 2));
    return ed.project.tracks.flatMap((track, i) =>
      track.clips
        .filter((c) => pos >= c.start_ms - ahead && pos < endOf(c))
        .flatMap((clip) => {
          const asset = ed.assets.get(clip.asset);
          return asset ? [{ track, clip, asset, z: i + 1 }] : [];
        }),
    );
  });

  const sizeOf = (c: Clip) => {
    const a = ed.assets.get(c.asset);
    return a?.width && a.height ? ([a.width, a.height] as const) : null;
  };
  const visible = (c: Clip) => ed.pos >= c.start_ms && ed.pos <= endOf(c);
  /** The picked clip's box, when it is on screen. */
  const picked = $derived.by(() => {
    const s = ed.sel;
    if (!s || s.track.kind === "audio" || s.track.hidden || !visible(s.clip)) return null;
    const size = sizeOf(s.clip);
    return size ? { clip: s.clip, box: boxOf(s.clip, size[0], size[1], out) } : null;
  });

  // ---- touching the picture
  let stage = $state<HTMLElement | null>(null);
  const points = new Map<number, { x: number; y: number }>();
  let start: { clip: Clip; x: number; y: number; dist: number; angle: number; cx: number; cy: number } | null = null;
  let moved = false;
  let guide = $state<{ x: boolean; y: boolean }>({ x: false, y: false });

  const toOut = (e: { clientX: number; clientY: number }) => {
    const r = stage!.getBoundingClientRect();
    return { x: (e.clientX - r.left) / k, y: (e.clientY - r.top) / k };
  };
  function centre() {
    const p = [...points.values()];
    const [a, b] = [p[0], p[1] ?? p[0]];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, dist: Math.hypot(b.x - a.x, b.y - a.y), angle: (Math.atan2(b.y - a.y, b.x - a.x) * 180) / Math.PI };
  }
  function grab() {
    const c = ed.sel?.clip;
    if (!c || !picked || !points.size) return void (start = null);
    const m = centre();
    start = { clip: $state.snapshot(c) as Clip, x: m.x, y: m.y, dist: m.dist, angle: m.angle, cx: c.x, cy: c.y };
  }

  function down(e: PointerEvent) {
    if (!stage || points.size >= 2) return;
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    points.set(e.pointerId, toOut(e));
    if (points.size === 1) moved = false;
    grab();
  }
  function move(e: PointerEvent) {
    if (!points.has(e.pointerId)) return;
    points.set(e.pointerId, toOut(e));
    if (!start) return;
    const m = centre();
    const s = start;
    if (!moved && Math.hypot(m.x - s.x, m.y - s.y) * k < 6 && points.size < 2) return;
    moved = true;
    ed.pause();
    let x = s.cx + (m.x - s.x) / out.width;
    let y = s.cy + (m.y - s.y) / out.height;
    // Sticks to the middle of the frame.
    const reach = ed.conf.snap ? 8 / k : 0;
    guide = { x: Math.abs(x - 0.5) * out.width < reach, y: Math.abs(y - 0.5) * out.height < reach };
    if (guide.x) x = 0.5;
    if (guide.y) y = 0.5;
    const two = points.size === 2 && s.dist > 1;
    ed.change(() => {
      const c = ed.sel?.clip;
      if (!c || c.id !== s.clip.id) return;
      [c.x, c.y] = [x, y];
      if (two) {
        c.scale = clampScale(s.clip.scale * (m.dist / s.dist));
        c.rotate_deg = stickAngle(s.clip.rotate_deg + m.angle - s.angle);
      }
    });
  }
  function up(e: PointerEvent) {
    if (!points.delete(e.pointerId)) return;
    guide = { x: false, y: false };
    if (!moved && !points.size && e.type === "pointerup") tap(toOut(e));
    grab();
  }
  /** Picks the clip on top there; tapping again goes to the one below. */
  function tap(p: { x: number; y: number }) {
    const under = layers
      .filter((l) => l.asset.kind !== "audio" && !l.track.hidden && visible(l.clip))
      .filter((l) => {
        const size = sizeOf(l.clip);
        return size && hits(l.clip, boxOf(l.clip, size[0], size[1], out), p.x, p.y, 6 / k);
      })
      .sort((a, b) => b.z - a.z)
      .map((l) => l.clip.id);
    const i = under.indexOf(ed.selected ?? -1);
    ed.selected = under.length ? under[(i + 1) % under.length] : null;
  }

  const clampScale = (s: number) => Math.max(0.02, Math.min(20, s));
  /** Between -180 and 180, sticking to quarter turns. */
  function stickAngle(d: number) {
    const a = ((((d + 180) % 360) + 360) % 360) - 180;
    const near = Math.round(a / 90) * 90;
    return ed.conf.snap && Math.abs(a - near) < 3 ? (near === -180 ? 180 : near) : a;
  }

  // ---- handles (mouse): corners scale, the knob turns
  let pull: { kind: "scale" | "turn"; clip: Clip; d: number; a: number } | null = null;
  function pullStart(e: PointerEvent, kind: "scale" | "turn") {
    if (!picked) return;
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    const p = toOut(e);
    const [dx, dy] = [p.x - picked.box.cx, p.y - picked.box.cy];
    pull = { kind, clip: $state.snapshot(picked.clip) as Clip, d: Math.hypot(dx, dy), a: (Math.atan2(dy, dx) * 180) / Math.PI };
  }
  function pullMove(e: PointerEvent) {
    const s = pull;
    if (!s || !picked) return;
    e.stopPropagation();
    const p = toOut(e);
    const [dx, dy] = [p.x - picked.box.cx, p.y - picked.box.cy];
    ed.change(() => {
      const c = ed.sel?.clip;
      if (!c) return;
      if (s.kind === "scale") c.scale = clampScale(s.clip.scale * (Math.hypot(dx, dy) / Math.max(1, s.d)));
      else c.rotate_deg = stickAngle(s.clip.rotate_deg + (Math.atan2(dy, dx) * 180) / Math.PI - s.a);
    });
  }

  function clock(ms: number) {
    const f = Math.floor((ms % 1000) / ed.frameMs + 1e-6);
    const s = Math.floor(ms / 1000);
    const two = (n: number) => String(n).padStart(2, "0");
    return `${s >= 3600 ? Math.floor(s / 3600) + ":" : ""}${two(Math.floor(s / 60) % 60)}:${two(s % 60)}.${two(f)}`;
  }
</script>

<div class="viewport">
  <div class="area" bind:clientWidth={areaW} bind:clientHeight={areaH} role="presentation" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}>
    <div class="stage" bind:this={stage} style:width="{out.width * k}px" style:height="{out.height * k}px" style:background={out.background}>
      <div class="layers">
        {#each layers as l (l.clip.id)}
          <ProLayer {ed} clip={l.clip} asset={l.asset} track={l.track} {k} z={l.z} />
        {/each}
      </div>
      {#if guide.x}<span class="guide v"></span>{/if}
      {#if guide.y}<span class="guide h"></span>{/if}
      {#if picked && !ed.playing}
        <div
          class="outline"
          style:width="{picked.box.w * k}px"
          style:height="{picked.box.h * k}px"
          style:left="{picked.box.cx * k}px"
          style:top="{picked.box.cy * k}px"
          style:transform="translate(-50%, -50%) rotate({picked.clip.rotate_deg}deg)"
        >
          {#if handles}
            {#each ["nw", "ne", "sw", "se"] as c (c)}
              <span class="corner {c}" role="presentation" onpointerdown={(e) => pullStart(e, "scale")} onpointermove={pullMove} onpointerup={() => (pull = null)}></span>
            {/each}
            <span class="knob" role="presentation" onpointerdown={(e) => pullStart(e, "turn")} onpointermove={pullMove} onpointerup={() => (pull = null)}></span>
          {/if}
        </div>
      {/if}
    </div>
    {#if ed.total <= 0}
      <div class="empty"><Icon name="film" size={26} stroke={1.3} /><span>{t("pro.empty")}</span></div>
    {/if}
  </div>
  <div class="transport">
    <span class="time tabular">{clock(ed.pos)}</span>
    <button class="icon-btn" onclick={() => ed.jump(-1)} title={t("pro.prevCut")} aria-label={t("pro.prevCut")}><Icon name="rewind" size={16} /></button>
    <button class="icon-btn" onclick={() => ed.step(-1)} title={t("edit.frameBack")} aria-label={t("edit.frameBack")}><Icon name="frameBack" size={16} /></button>
    <button class="icon-btn play" onclick={() => ed.toggle()} title={ed.playing ? t("viewer.pause") : t("viewer.play")} aria-label={ed.playing ? t("viewer.pause") : t("viewer.play")}
      ><Icon name={ed.playing ? "pause" : "play"} size={18} /></button
    >
    <button class="icon-btn" onclick={() => ed.step(1)} title={t("edit.frameForward")} aria-label={t("edit.frameForward")}><Icon name="frameForward" size={16} /></button>
    <button class="icon-btn" onclick={() => ed.jump(1)} title={t("pro.nextCut")} aria-label={t("pro.nextCut")}><Icon name="fastForward" size={16} /></button>
    <span class="time total tabular">{clock(ed.total)}</span>
  </div>
</div>

<style>
  .viewport {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    background: #0b0d11;
  }
  .area {
    position: relative;
    flex: 1;
    min-height: 0;
    display: grid;
    place-items: center;
    overflow: hidden;
    touch-action: none;
  }
  .stage {
    position: relative;
    box-shadow: 0 0 0 1px rgb(255 255 255 / 0.09);
  }
  .layers {
    position: absolute;
    inset: 0;
    overflow: hidden;
    /* The layers' order stays among themselves. */
    isolation: isolate;
  }
  .outline {
    position: absolute;
    box-shadow:
      0 0 0 1.5px var(--accent),
      0 0 0 2.5px rgb(0 0 0 / 0.4);
    pointer-events: none;
  }
  .corner,
  .knob {
    position: absolute;
    width: 12px;
    height: 12px;
    margin: -6px;
    border-radius: 3px;
    background: #fff;
    box-shadow: 0 0 0 1.5px var(--accent);
    pointer-events: auto;
    touch-action: none;
  }
  .nw {
    left: 0;
    top: 0;
    cursor: nwse-resize;
  }
  .ne {
    left: 100%;
    top: 0;
    cursor: nesw-resize;
  }
  .sw {
    left: 0;
    top: 100%;
    cursor: nesw-resize;
  }
  .se {
    left: 100%;
    top: 100%;
    cursor: nwse-resize;
  }
  .knob {
    left: 50%;
    top: -22px;
    border-radius: 50%;
    cursor: grab;
  }
  .guide {
    position: absolute;
    background: var(--accent);
    pointer-events: none;
  }
  .guide.v {
    left: 50%;
    top: 0;
    bottom: 0;
    width: 1px;
  }
  .guide.h {
    top: 50%;
    left: 0;
    right: 0;
    height: 1px;
  }
  .empty {
    position: absolute;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 0 24px;
    color: #8a90a0;
    font-size: 12px;
    text-align: center;
    pointer-events: none;
  }
  .transport {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 2px;
    height: 42px;
    padding: 0 10px;
    background: var(--surface);
  }
  .icon-btn {
    width: 36px;
    height: 36px;
    color: var(--fg-2);
  }
  .play {
    background: var(--surface-3);
    color: var(--fg);
  }
  .time {
    flex: 1;
    min-width: 0;
    font-size: 12px;
    font-weight: 600;
  }
  .total {
    text-align: right;
    font-weight: 400;
    color: var(--muted);
  }
</style>
