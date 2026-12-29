<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import { thumbUrl } from "../api";
  import { follow, mixLen, place, ticks, type Span } from "../edit/timeline";
  import { t } from "../i18n.svelte";
  import { prefs } from "../prefs.svelte";
  import { fade, pop, reduced, token } from "../ui/motion";
  import { dismiss } from "../ui/dismiss";
  import { onBack } from "../back.svelte";
  import Icon, { type IconName } from "../ui/Icon.svelte";
  import type { ProEditor } from "./editor.svelte";
  import * as M from "./model";

  /**
   * The tracks. The ruler moves the playhead (held still, it zooms in there while held);
   * clips are picked by a tap, moved by dragging (touch: after a hold) and trimmed at the
   * ends of the picked one. Dragging anything else moves the view, two fingers zoom it.
   */
  let {
    ed,
    full = false,
    onadjust,
    onmedia,
    drop = $bindable(null),
  }: {
    ed: ProEditor;
    /** The tab of its own: taller tracks. */
    full?: boolean;
    /** Opens the picked clip's settings. */
    onadjust?: () => void;
    /** Opens the media browser. */
    onmedia?: () => void;
    /** Where media dragged from the browser would land at a point on screen. */
    drop?: ((x: number, y: number, kind: M.AssetKind) => { track: number | null; at: number } | null) | null;
  } = $props();

  let lanes = $state<HTMLElement | null>(null);
  let body = $state<HTMLElement | null>(null);
  let laneW = $state(0);
  const trackPx = $derived(full ? ed.conf.track_px_full : ed.conf.track_px);
  /** Top to bottom on screen: pictures from the top one down, then sound. */
  const rows = $derived([...ed.project.tracks.filter((x) => x.kind === "visual").reverse(), ...ed.project.tracks.filter((x) => x.kind === "audio")]);

  type Drag =
    | { kind: "press"; x: number; y: number; clip: number | null; touch: boolean }
    | { kind: "pan"; x: number; from: number }
    | { kind: "move"; clip: number; grab: number; tracks: M.Track[]; base: M.Track[] }
    | { kind: "trim"; clip: number; edge: "start" | "end"; grab: number; base: M.Track[] }
    | { kind: "pinch"; at: number; dist: number; len: number };
  // Raw: the tracks in it are plain copies, to be copied again.
  let drag = $state.raw<Drag | null>(null);

  // ---- what part of the project shows
  const MIN_LEN = 200;
  /** Room after the end, so that there is somewhere to drag to. */
  const whole = $derived(Math.max(10_000, ed.total * 1.15));
  let view = $state<Span>({ from: 0, len: untrack(() => whole) });
  /** Showing everything: stays so as the project grows. */
  let fitted = $state(true);
  $effect(() => {
    const len = whole;
    // Not under a finger: what is being dragged would run away from it.
    if (drag) return;
    if (untrack(() => fitted && !held)) view = { from: 0, len };
  });
  const msPerPx = $derived(laneW > 0 ? view.len / laneW : 1);
  const LABEL_PX = 58;
  const ruler = $derived(ticks(view, laneW, LABEL_PX));

  function show(from: number, len: number) {
    const l = Math.max(MIN_LEN, Math.min(Math.max(whole, 10_000) * 1.5, len));
    view = { from: Math.max(0, Math.min(Math.max(0, whole * 1.5 - l), from)), len: l };
    fitted = false;
  }
  /** Zooms by `f` about time `at`, which stays at its place. */
  function zoomAbout(at: number, f: number) {
    const len = Math.max(MIN_LEN, Math.min(whole * 1.5, view.len / f));
    show(at - ((at - view.from) / view.len) * len, len);
  }
  function fit() {
    view = { from: 0, len: whole };
    fitted = true;
  }
  const zoomBy = (f: number) => {
    const seen = ed.pos >= view.from && ed.pos <= view.from + view.len;
    zoomAbout(seen ? ed.pos : view.from + view.len / 2, f);
  };
  // Playing past the end of the view turns the page.
  $effect(() => {
    const pos = ed.pos;
    if (!ed.playing) return;
    untrack(() => {
      if (pos > view.from + view.len || pos < view.from) show(pos - view.len * 0.05, view.len);
    });
  });

  const timeAt = (x: number) => {
    const r = lanes!.getBoundingClientRect();
    return view.from + ((x - r.left) / Math.max(1, r.width)) * view.len;
  };

  // ---- the ruler: moving the playhead
  /** The view to go back to when the finger that zoomed in is lifted. */
  let held = $state<Span | null>(null);
  let finger = -1;
  let rawX = 0;
  let heldX = 0;
  let restX = 0;
  let slack = 0;
  let holdTimer: ReturnType<typeof setTimeout> | undefined;
  let raf = 0;
  /** The zoom opened with the finger already in an end area: only moving on scrolls. */
  let edgeFrom: number | null = null;

  function scrubStart(e: PointerEvent) {
    if (finger !== -1 || !lanes) return;
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    finger = e.pointerId;
    slack = e.pointerType === "mouse" ? 0 : (prefs.app?.viewer.edit_jitter_px ?? 1.5);
    rawX = heldX = e.clientX;
    ed.pause();
    if (held) endZoom(true);
    toFinger();
    rest();
  }
  function scrubMove(e: PointerEvent) {
    if (e.pointerId !== finger) return;
    rawX = e.clientX;
    const x = follow(heldX, rawX, slack);
    if (x === heldX) return;
    heldX = x;
    toFinger();
    if (!held && Math.abs(heldX - restX) > slack * 2) rest();
  }
  function scrubEnd(e: PointerEvent) {
    if (e.pointerId !== finger) return;
    finger = -1;
    clearTimeout(holdTimer);
    if (held) endZoom();
  }
  function toFinger() {
    const r = lanes!.getBoundingClientRect();
    const p = Math.max(0, Math.min(ed.total, timeAt(Math.max(r.left, Math.min(r.right, heldX)))));
    if (p !== ed.pos) ed.seek(p);
  }
  function rest() {
    restX = heldX;
    clearTimeout(holdTimer);
    const secs = ed.conf.hold_zoom_secs;
    if (ed.conf.hold_zoom && secs > 0 && view.len > secs * 1000) holdTimer = setTimeout(startZoom, prefs.app?.viewer.edit_zoom_hold_ms ?? 400);
  }
  function animate(step: (k: number) => void, end: () => void) {
    cancelAnimationFrame(raf);
    const ms = reduced() ? 0 : token("--t-pop", 220);
    const t0 = performance.now();
    const frame = (now: number) => {
      const k = ms > 0 ? Math.max(0, Math.min(1, (now - t0) / ms)) : 1;
      step(1 - (1 - k) ** 3);
      if (k < 1) raf = requestAnimationFrame(frame);
      else end();
    };
    raf = requestAnimationFrame(frame);
  }
  function startZoom() {
    if (finger === -1 || !lanes) return;
    const was = { ...view };
    held = was;
    const [at, x, len] = [ed.pos, heldX, ed.conf.hold_zoom_secs * 1000];
    const frac = (at - was.from) / was.len;
    edgeFrom = edgeDepth(rawX) !== 0 ? rawX : null;
    animate(
      (k) => {
        const l = mixLen(was.len, len, k);
        view = { from: Math.max(0, at - frac * l), len: l };
        if (heldX !== x) toFinger();
      },
      scrollEdges,
    );
  }
  function endZoom(now = false) {
    const back = held;
    if (!back) return;
    cancelAnimationFrame(raf);
    held = null;
    // Back to where it was, or as far along as the playhead went.
    let from = back.from;
    if (ed.pos < from || ed.pos > from + back.len) from = Math.max(0, ed.pos - back.len / 2);
    if (now) return void (view = { from, len: back.len });
    const was = { ...view };
    const at = ed.pos;
    const [f0, f1] = [(at - was.from) / was.len, (at - from) / back.len];
    animate(
      (k) => {
        const l = mixLen(was.len, back.len, k);
        view = { from: Math.max(0, at - (f0 + (f1 - f0) * k) * l), len: l };
      },
      () => (view = { from, len: back.len }),
    );
  }
  function edgeDepth(x: number): number {
    const edge = prefs.app?.viewer.edit_zoom_edge_px ?? 28;
    if (!lanes || edge <= 0) return 0;
    const r = lanes.getBoundingClientRect();
    if (x < r.left + edge) return -Math.min(1, (r.left + edge - x) / edge);
    if (x > r.right - edge) return Math.min(1, (x - r.right + edge) / edge);
    return 0;
  }
  function scrollEdges() {
    let last = performance.now();
    const frame = (now: number) => {
      if (finger === -1 || !held) return;
      raf = requestAnimationFrame(frame);
      const dt = Math.min(100, now - last) / 1000;
      last = now;
      const depth = edgeDepth(rawX);
      if (depth === 0) edgeFrom = null;
      else if (edgeFrom !== null && (rawX - edgeFrom) * Math.sign(depth) > slack * 2) edgeFrom = null;
      if (depth === 0 || edgeFrom !== null) return;
      const by = Math.sign(depth) * depth * depth * (prefs.app?.viewer.edit_zoom_scroll ?? 1) * view.len * dt;
      const from = Math.max(0, Math.min(Math.max(0, ed.total - view.len * 0.5), view.from + by));
      if (from === view.from) return;
      view = { from, len: view.len };
      toFinger();
    };
    raf = requestAnimationFrame(frame);
  }

  // ---- the lanes: picking, moving, trimming, panning, zooming
  const fingers = new Map<number, { x: number; y: number }>();
  let pickTimer: ReturnType<typeof setTimeout> | undefined;
  /** Where a dragged clip sticks: drawn as a line. */
  let snapAt = $state<number | null>(null);

  const snapTracks = () => $state.snapshot(ed.project.tracks) as M.Track[];
  /** Puts the tracks back as they were when the drag began, to redo it from there. */
  const revert = (p: M.Project, base: M.Track[]) => (p.tracks = structuredClone(base));

  function clipOf(e: PointerEvent): number | null {
    const el = (e.target as Element).closest<HTMLElement>("[data-clip]");
    return el ? Number(el.dataset.clip) : null;
  }

  function laneDown(e: PointerEvent) {
    if (e.button !== 0 && e.pointerType === "mouse") return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    lanes!.setPointerCapture(e.pointerId);
    clearTimeout(pickTimer);
    if (fingers.size === 2) {
      const [a, b] = [...fingers.values()];
      drag = { kind: "pinch", at: timeAt((a.x + b.x) / 2), dist: Math.max(20, Math.abs(a.x - b.x)), len: view.len };
      return;
    }
    if (fingers.size > 2) return;
    const edge = (e.target as Element).closest<HTMLElement>("[data-edge]")?.dataset.edge as "start" | "end" | undefined;
    const clip = clipOf(e);
    if (edge && ed.sel) {
      ed.pause();
      const c = ed.sel.clip;
      drag = { kind: "trim", clip: c.id, edge, grab: timeAt(e.clientX) - (edge === "start" ? c.start_ms : M.endOf(c)), base: snapTracks() };
      return;
    }
    const touch = e.pointerType !== "mouse";
    drag = { kind: "press", x: e.clientX, y: e.clientY, clip, touch };
    // Touch: a drag moves the view, unless the clip was held first.
    if (touch && clip !== null) pickTimer = setTimeout(() => pickUp(e.clientX), ed.conf.clip_hold_ms);
  }

  function pickUp(x: number) {
    if (drag?.kind !== "press" || drag.clip === null) return;
    const f = M.findClip(ed.project, drag.clip);
    if (!f) return;
    ed.pause();
    ed.selected = f.clip.id;
    const base = snapTracks();
    drag = { kind: "move", clip: f.clip.id, grab: timeAt(x) - f.clip.start_ms, tracks: base, base };
  }

  function laneMove(e: PointerEvent) {
    if (!fingers.has(e.pointerId) || !drag) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (drag.kind === "pinch") {
      if (fingers.size < 2) return;
      const [a, b] = [...fingers.values()];
      const len = Math.max(MIN_LEN, Math.min(whole * 1.5, (drag.len * drag.dist) / Math.max(20, Math.abs(a.x - b.x))));
      const r = lanes!.getBoundingClientRect();
      show(drag.at - (((a.x + b.x) / 2 - r.left) / r.width) * len, len);
      return;
    }
    if (drag.kind === "press") {
      if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < (drag.touch ? 8 : 4)) return;
      clearTimeout(pickTimer);
      if (!drag.touch && drag.clip !== null) pickUp(drag.x);
      else drag = { kind: "pan", x: drag.x, from: view.from };
    }
    if (drag.kind === "pan") show(drag.from - (e.clientX - drag.x) * msPerPx, view.len);
    else if (drag.kind === "move") moveTo(e.clientX, e.clientY, drag);
    else if (drag.kind === "trim") trimTo(e.clientX, drag);
  }

  function moveTo(x: number, y: number, d: Extract<Drag, { kind: "move" }>) {
    const f = M.findClip({ ...ed.project, tracks: d.base }, d.clip);
    if (!f) return;
    const len = M.lenOf(f.clip);
    let start = Math.max(0, timeAt(x) - d.grab);
    snapAt = null;
    if (ed.conf.snap) {
      const s = M.snapStart(start, len, M.snapPoints({ ...ed.project, tracks: d.base }, d.clip, ed.pos), ed.conf.snap_px * msPerPx);
      [start, snapAt] = [s.start, s.at];
    }
    const over = rowAt(y);
    const to = over && over.kind === f.track.kind ? over.id : (M.findClip(ed.project, d.clip)?.track.id ?? f.track.id);
    ed.change((p) => {
      revert(p, d.base);
      M.moveClip(p, d.clip, to, start);
    });
    ed.selected = d.clip;
    const now = M.findClip(ed.project, d.clip);
    if (now && Math.abs(now.clip.start_ms - start) > 1) snapAt = null;
  }
  function trimTo(x: number, d: Extract<Drag, { kind: "trim" }>) {
    const f = M.findClip({ ...ed.project, tracks: d.base }, d.clip);
    if (!f) return;
    let at = timeAt(x) - d.grab;
    snapAt = null;
    if (ed.conf.snap) {
      const s = M.snapStart(at, 0, M.snapPoints({ ...ed.project, tracks: d.base }, d.clip, ed.pos), ed.conf.snap_px * msPerPx);
      [at, snapAt] = [s.start, s.at];
    }
    ed.change((p) => {
      revert(p, d.base);
      M.trimClip(p, d.clip, d.edge, at, ed.source(f.clip), ed.conf.ripple);
    });
    ed.selected = d.clip;
  }
  /** The track at a height on screen. */
  function rowAt(y: number): M.Track | null {
    for (const el of lanes?.querySelectorAll<HTMLElement>("[data-track]") ?? []) {
      const r = el.getBoundingClientRect();
      if (y >= r.top && y < r.bottom) return ed.project.tracks.find((x) => x.id === Number(el.dataset.track)) ?? null;
    }
    return null;
  }

  function laneUp(e: PointerEvent) {
    if (!fingers.delete(e.pointerId)) return;
    clearTimeout(pickTimer);
    snapAt = null;
    const d = drag;
    if (fingers.size) {
      // One finger of a pinch is left: it goes on moving the view.
      const [a] = [...fingers.values()];
      drag = { kind: "pan", x: a.x, from: view.from };
      return;
    }
    drag = null;
    if (d?.kind !== "press" || e.type !== "pointerup") return;
    if (d.clip !== null) {
      ed.selected = d.clip;
      ed.gap = null;
      return;
    }
    // A tap on an empty place: the playhead goes there; a gap is picked for closing.
    ed.selected = null;
    const at = timeAt(e.clientX);
    const track = rowAt(e.clientY);
    const g = track && M.gapAt(track, at);
    ed.gap = track && g ? { track: track.id, ...g } : null;
    ed.pause();
    ed.seek(at);
  }

  function wheel(e: WheelEvent) {
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      zoomAbout(timeAt(e.clientX), Math.exp(-e.deltaY * 0.01));
    } else if (e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) {
      e.preventDefault();
      show(view.from + (e.deltaX || e.deltaY) * msPerPx, view.len);
    }
  }
  onMount(() => {
    // Not passive: a clip being dragged up or down must not scroll the tracks.
    const hold = (e: TouchEvent) => {
      if (drag && drag.kind !== "press" && drag.kind !== "pan") e.preventDefault();
    };
    body!.addEventListener("touchmove", hold, { passive: false });
    body!.addEventListener("wheel", wheel, { passive: false });
    drop = (x, y, kind) => {
      const r = lanes?.getBoundingClientRect();
      if (!r || x < r.left || x > r.right || y < r.top || y > Math.max(r.bottom, body!.getBoundingClientRect().bottom)) return null;
      const row = rowAt(y);
      return { track: row && M.fits(row, kind) ? row.id : null, at: Math.max(0, timeAt(x)) };
    };
  });
  onDestroy(() => {
    clearTimeout(pickTimer);
    clearTimeout(holdTimer);
    cancelAnimationFrame(raf);
    drop = null;
  });

  // ---- tracks
  let menuFor = $state<number | null>(null);
  const menuTrack = $derived(ed.project.tracks.find((x) => x.id === menuFor) ?? null);
  let menuBtn: HTMLElement | null = null;
  let menuPos = $state({ x: 0, y: 0 });
  let adding = $state(false);
  let addBtn = $state<HTMLElement | null>(null);
  $effect(() => {
    if (menuFor !== null) return onBack(() => (menuFor = null));
  });
  $effect(() => {
    if (adding) return onBack(() => (adding = false));
  });

  function openMenu(e: MouseEvent, id: number) {
    menuBtn = e.currentTarget as HTMLElement;
    if (menuFor === id) return void (menuFor = null);
    const r = menuBtn.getBoundingClientRect();
    const o = root!.getBoundingClientRect();
    menuPos = { x: r.right - o.left + 6, y: Math.max(6, Math.min(r.top - o.top, o.height - 226)) };
    menuFor = id;
  }
  let root = $state<HTMLElement | null>(null);

  function nameOf(x: M.Track): string {
    if (x.name) return x.name;
    const same = ed.project.tracks.filter((y) => y.kind === x.kind);
    return t(x.kind === "audio" ? "pro.audioTrack" : "pro.visualTrack", { n: same.indexOf(x) + 1 });
  }
  const setTrack = (id: number, f: (x: M.Track) => void) => ed.change((p) => f(p.tracks.find((x) => x.id === id)!));
  /** Swaps a track with the next of its kind; `up` is up on screen. */
  function reorder(id: number, up: boolean) {
    const i = rows.findIndex((x) => x.id === id);
    const other = rows[i + (up ? -1 : 1)];
    if (!other || other.kind !== rows[i].kind) return;
    ed.change((p) => {
      const a = p.tracks.findIndex((x) => x.id === id);
      const b = p.tracks.findIndex((x) => x.id === other.id);
      [p.tracks[a], p.tracks[b]] = [p.tracks[b], p.tracks[a]];
    });
  }

  const ICON: Record<M.AssetKind, IconName> = { video: "video", image: "image", audio: "music" };
  const headAt = $derived(((ed.pos - view.from) / view.len) * 100);
</script>

<div class="timeline" bind:this={root}>
  <div class="tools">
    <button class="icon-btn" disabled={!ed.past.length && !ed.pending} onclick={() => ed.undo()} title={t("edit.undo")} aria-label={t("edit.undo")}><Icon name="undo" size={16} /></button>
    <button class="icon-btn" disabled={!ed.future.length} onclick={() => ed.redo()} title={t("edit.redo")} aria-label={t("edit.redo")}><Icon name="redo" size={16} /></button>
    <span class="sep"></span>
    <button class="icon-btn" disabled={!ed.splitTargets.length} onclick={() => ed.split()} title={t("edit.split")} aria-label={t("edit.split")}><Icon name="scissors" size={16} /></button>
    <button class="icon-btn del" disabled={ed.selected === null} onclick={() => ed.remove()} title={t("pro.remove")} aria-label={t("pro.remove")}><Icon name="trash" size={16} /></button>
    <button class="icon-btn" disabled={ed.selected === null} onclick={() => ed.duplicate()} title={t("pro.duplicateClip")} aria-label={t("pro.duplicateClip")}><Icon name="copy" size={16} /></button>
    <button class="icon-btn" disabled={!ed.closable} onclick={() => ed.closeGap()} title={t("pro.closeGap")} aria-label={t("pro.closeGap")}><Icon name="closeGap" size={16} /></button>
    {#if onadjust}
      <button class="icon-btn" disabled={ed.selected === null} onclick={onadjust} title={t("pro.adjust")} aria-label={t("pro.adjust")}><Icon name="sliders" size={16} /></button>
    {/if}
    <span class="sep"></span>
    <button class="icon-btn" class:on={adding} bind:this={addBtn} onclick={() => (adding = !adding)} title={t("pro.add")} aria-label={t("pro.add")}><Icon name="plus" size={17} /></button>
    <span class="grow"></span>
    <button class="icon-btn" onclick={() => zoomBy(1 / 1.6)} title={t("pro.zoomOut")} aria-label={t("pro.zoomOut")}><Icon name="minus" size={15} /></button>
    <button class="icon-btn" class:on={fitted} onclick={fit} title={t("pro.zoomFit")} aria-label={t("pro.zoomFit")}><Icon name="fitWidth" size={16} /></button>
    <button class="icon-btn" onclick={() => zoomBy(1.6)} title={t("pro.zoomIn")} aria-label={t("pro.zoomIn")}><Icon name="plus" size={15} /></button>
  </div>

  <div class="top">
    <span class="corner"></span>
    <div
      class="ruler"
      class:zoomed={held !== null}
      role="presentation"
      onpointerdown={scrubStart}
      onpointermove={scrubMove}
      onpointerup={scrubEnd}
      onpointercancel={scrubEnd}
      onlostpointercapture={scrubEnd}
    >
      {#each ruler as k (k.at)}
        <span class="tick" class:major={k.label !== null} class:first={(k.left / 100) * laneW < 16} style:left="{k.left}%">{#if k.label !== null}<i class="tabular">{k.label}</i>{/if}</span>
      {/each}
      {#if headAt >= -1 && headAt <= 101}<span class="flag" style:left="{headAt}%"></span>{/if}
    </div>
  </div>

  <div class="body" bind:this={body}>
    <div class="heads">
      {#each rows as x (x.id)}
        <div class="head" class:off={x.kind === "audio" ? x.muted : x.hidden} style:height="{trackPx}px">
          <button class="name" onclick={(e) => openMenu(e, x.id)} title={nameOf(x)} aria-label={t("pro.trackMenu", { name: nameOf(x) })}>
            <Icon name={x.kind === "audio" ? "music" : "film"} size={14} />
          </button>
          <button
            class="mini"
            class:on={x.muted}
            aria-pressed={x.muted}
            onclick={() => setTrack(x.id, (y) => (y.muted = !y.muted))}
            title={x.muted ? t("pro.unmuteTrack") : t("pro.muteTrack")}
            aria-label={x.muted ? t("pro.unmuteTrack") : t("pro.muteTrack")}><Icon name={x.muted ? "volumeMute" : x.volume < 0.5 ? "volumeLow" : "volume"} size={13} /></button
          >
        </div>
      {/each}
    </div>
    <div
      class="lanes"
      class:dragging={drag?.kind === "move"}
      bind:this={lanes}
      bind:clientWidth={laneW}
      role="presentation"
      onpointerdown={laneDown}
      onpointermove={laneMove}
      onpointerup={laneUp}
      onpointercancel={laneUp}
      oncontextmenu={(e) => e.preventDefault()}
    >
      {#each rows as x (x.id)}
        <div class="lane" class:off={x.kind === "audio" ? x.muted : x.hidden} class:audio={x.kind === "audio"} data-track={x.id} style:height="{trackPx}px">
          {#if ed.gap?.track === x.id}
            {@const at = place(ed.gap.from, ed.gap.to - ed.gap.from, view)}
            {#if at}<span class="gap" style:left="{at.left}%" style:width="{at.width}%"></span>{/if}
          {/if}
          {#each x.clips as c (c.id)}
            {@const at = place(c.start_ms, M.lenOf(c), view)}
            {@const a = ed.assets.get(c.asset)}
            {#if at && a}
              <div
                class="clip {a.kind}"
                class:on={ed.selected === c.id}
                class:lifted={drag?.kind === "move" && drag.clip === c.id}
                class:gone={ed.missing.includes(a.id)}
                data-clip={c.id}
                style:left="{at.left}%"
                style:width="{at.width}%"
                out:fade={{ duration: 120 }}
              >
                {#if a.kind !== "audio" && a.media_id !== null}
                  <span class="film" style:--pic="url('{thumbUrl(a.media_id)}')"></span>
                {/if}
                <!-- The name stays in view while the start of the clip is off screen. -->
                <span class="label" style:left="{Math.max(0, (-at.left / 100) * laneW)}px"
                  ><Icon name={ed.missing.includes(a.id) ? "alert" : ICON[a.kind]} size={11} />
                  <span>{a.name}</span>
                  {#if c.speed !== 1}<b class="tabular">{Number(c.speed.toFixed(2))}×</b>{/if}
                  {#if (c.muted || c.volume === 0) && a.has_audio}<Icon name="volumeMute" size={11} />{/if}</span
                >
                {#if ed.selected === c.id}
                  <span class="grip start" data-edge="start"></span>
                  <span class="grip end" data-edge="end"></span>
                {/if}
              </div>
            {/if}
          {/each}
        </div>
      {/each}
      {#if !rows.length}
        <button class="hint" onpointerdown={(e) => e.stopPropagation()} onclick={() => onmedia?.()}><Icon name="plus" size={15} />{t("pro.addFirst")}</button>
      {/if}
      {#if snapAt !== null}
        {@const at = ((snapAt - view.from) / view.len) * 100}
        {#if at >= 0 && at <= 100}<span class="snap" style:left="{at}%"></span>{/if}
      {/if}
      {#if headAt >= 0 && headAt <= 100}<span class="playhead" style:left="{headAt}%"></span>{/if}
    </div>
  </div>

  <!-- Which part of the project shows. -->
  <div class="overview" aria-hidden="true">
    <span style:left="{Math.min(99, (view.from / Math.max(whole, view.from + view.len)) * 100)}%" style:width="{Math.min(100, (view.len / Math.max(whole, view.from + view.len)) * 100)}%"></span>
  </div>

  {#if adding}
    <div class="menu add" transition:pop use:dismiss={{ onclose: () => (adding = false), keep: () => [addBtn] }}>
      {#if onmedia}<button onclick={() => ((adding = false), onmedia())}><Icon name="image" size={15} />{t("pro.addMedia")}</button>{/if}
      <button onclick={() => ((adding = false), ed.change((p) => void M.addTrack(p, "visual")))}><Icon name="film" size={15} />{t("pro.addVisual")}</button>
      <button onclick={() => ((adding = false), ed.change((p) => void M.addTrack(p, "audio")))}><Icon name="music" size={15} />{t("pro.addAudio")}</button>
    </div>
  {/if}

  {#if menuTrack}
    {@const x = menuTrack}
    <div class="menu track" style:left="{menuPos.x}px" style:top="{menuPos.y}px" transition:pop use:dismiss={{ onclose: () => (menuFor = null), keep: () => [menuBtn] }}>
      <input class="input" value={x.name} placeholder={nameOf(x)} aria-label={t("pro.trackName")} onchange={(e) => setTrack(x.id, (y) => (y.name = e.currentTarget.value.trim()))} />
      <label class="vol">
        <Icon name={x.muted ? "volumeMute" : "volume"} size={14} />
        <input
          type="range"
          min="0"
          max="100"
          value={Math.round(x.volume * 100)}
          aria-label={t("pro.volume")}
          oninput={(e) => setTrack(x.id, (y) => ((y.volume = Number(e.currentTarget.value) / 100), (y.muted = false)))}
        />
        <span class="tabular">{Math.round(x.volume * 100)}%</span>
      </label>
      {#if x.kind === "visual"}
        <button onclick={() => setTrack(x.id, (y) => (y.hidden = !y.hidden))}><Icon name={x.hidden ? "eye" : "eyeOff"} size={15} />{x.hidden ? t("pro.showTrack") : t("pro.hideTrack")}</button>
      {/if}
      <span class="pair">
        <button onclick={() => reorder(x.id, true)} disabled={rows[rows.indexOf(x) - 1]?.kind !== x.kind}><Icon name="arrowUp" size={15} />{t("pro.trackUp")}</button>
        <button onclick={() => reorder(x.id, false)} disabled={rows[rows.indexOf(x) + 1]?.kind !== x.kind}><Icon name="arrowDown" size={15} />{t("pro.trackDown")}</button>
      </span>
      <button class="danger" onclick={() => ((menuFor = null), ed.change((p) => (p.tracks = p.tracks.filter((y) => y.id !== x.id))))}><Icon name="trash" size={15} />{t("pro.removeTrack")}</button>
    </div>
  {/if}
</div>

<style>
  .timeline {
    --heads: 62px;
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    background: var(--surface);
    user-select: none;
  }
  .tools {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 1px;
    height: 40px;
    padding: 0 6px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .tools::-webkit-scrollbar {
    display: none;
  }
  .tools .icon-btn {
    width: 32px;
    height: 34px;
    color: var(--fg-2);
  }
  /* Dimmed by color: see .film about translucency. */
  .tools .icon-btn:disabled {
    opacity: 1;
    color: var(--faint);
  }
  .tools .icon-btn.on {
    color: var(--accent);
  }
  .tools .del:not(:disabled) {
    color: var(--danger);
  }
  .sep {
    flex-shrink: 0;
    width: 1px;
    height: 18px;
    margin: 0 3px;
    background: var(--border-strong);
  }
  .grow {
    flex: 1;
  }
  .top {
    flex-shrink: 0;
    display: flex;
    height: 28px;
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
  }
  .corner {
    width: var(--heads);
    flex-shrink: 0;
  }
  .ruler {
    position: relative;
    flex: 1;
    min-width: 0;
    overflow: hidden;
    touch-action: none;
    cursor: ew-resize;
    transition: background var(--t-med) var(--ease);
  }
  .ruler.zoomed {
    background: var(--accent-soft);
  }
  .tick {
    position: absolute;
    bottom: 0;
    width: 1px;
    height: 4px;
    background: var(--border-strong);
    pointer-events: none;
  }
  .tick.major {
    height: 7px;
    background: var(--muted);
  }
  .tick i {
    position: absolute;
    bottom: 8px;
    left: 0;
    transform: translateX(-50%);
    font-size: 10px;
    font-style: normal;
    line-height: 1.2;
    color: var(--muted);
    white-space: nowrap;
  }
  /* Not cut off at the edge. */
  .tick.first i {
    left: 2px;
    transform: none;
  }
  .flag {
    position: absolute;
    bottom: 0;
    width: 11px;
    height: 12px;
    margin-left: -5.5px;
    background: var(--fg);
    clip-path: polygon(0 0, 100% 0, 100% 55%, 50% 100%, 0 55%);
    pointer-events: none;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: flex-start;
    overflow: hidden auto;
  }
  .heads {
    flex-shrink: 0;
    width: var(--heads);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 2px;
    border-bottom: 1px solid var(--border);
  }
  .name,
  .mini {
    display: grid;
    place-items: center;
    width: 28px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: var(--fg-2);
  }
  .name:hover,
  .mini:hover {
    background: var(--hover);
  }
  .mini.on {
    color: var(--danger);
  }
  .head.off .name {
    opacity: 0.4;
  }
  .lanes {
    position: relative;
    flex: 1;
    min-width: 0;
    min-height: 100%;
    overflow: hidden;
    touch-action: pan-y;
  }
  .lane {
    position: relative;
    border-bottom: 1px solid var(--border);
    background: rgb(127 135 160 / 0.05);
  }
  .lane.audio {
    background: rgb(62 207 142 / 0.04);
  }
  .clip {
    --tone: var(--accent);
    --veil: color-mix(in srgb, color-mix(in srgb, var(--tone) 34%, var(--surface)) 52%, transparent);
    position: absolute;
    top: 3px;
    bottom: 3px;
    overflow: hidden;
    border-radius: 7px;
    background: color-mix(in srgb, var(--tone) 34%, var(--surface));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--tone) 60%, transparent);
    cursor: grab;
    transition: box-shadow var(--t-fast) var(--ease);
  }
  .clip.image {
    --tone: #d99b3d;
  }
  .clip.audio {
    --tone: #35b27c;
  }
  .clip.gone {
    --tone: var(--danger);
  }
  .lane.off .clip {
    --tone: var(--faint);
    --veil: color-mix(in srgb, var(--surface) 80%, transparent);
  }
  .clip.on {
    z-index: 1;
    box-shadow:
      inset 0 0 0 2px var(--tone),
      0 0 0 1px var(--fg);
  }
  .clip.lifted {
    z-index: 2;
    cursor: grabbing;
    box-shadow:
      inset 0 0 0 2px var(--tone),
      0 6px 16px rgb(0 0 0 / 0.45);
  }
  .film {
    position: absolute;
    inset: 1px;
    /* The color lies over an opaque picture. A translucent picture with round corners made
       Android's WebView leave out other parts of the same layer (the ruler, icons). */
    background-image: linear-gradient(var(--veil), var(--veil)), var(--pic);
    background-repeat: repeat, repeat-x;
    background-size: auto, auto 100%;
    pointer-events: none;
  }
  .label {
    position: absolute;
    top: 0;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    height: 18px;
    padding: 0 7px;
    margin: 1px;
    border-radius: 6px 0 6px 0;
    background: color-mix(in srgb, var(--surface) 62%, transparent);
    font-size: 10.5px;
    color: var(--fg);
    pointer-events: none;
  }
  /* Clear of the grip. */
  .clip.on .label {
    margin-left: min(16px, 30%);
  }
  .label > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .label b {
    font-weight: 600;
    color: var(--tone);
  }
  .grip {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 16px;
    max-width: 30%;
    background: var(--tone);
    cursor: ew-resize;
    touch-action: none;
  }
  .grip::after {
    content: "";
    position: absolute;
    left: 50%;
    top: 50%;
    width: 2px;
    height: 14px;
    margin: -7px -1px;
    border-radius: 2px;
    background: rgb(255 255 255 / 0.85);
  }
  .grip.start {
    left: 0;
  }
  .grip.end {
    right: 0;
  }
  .gap {
    position: absolute;
    top: 3px;
    bottom: 3px;
    border-radius: 7px;
    border: 1.5px dashed var(--accent-line);
    background: var(--accent-soft);
    pointer-events: none;
  }
  .playhead,
  .snap {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 3;
    width: 2px;
    margin-left: -1px;
    background: var(--fg);
    pointer-events: none;
  }
  .snap {
    width: 1px;
    background: var(--warn);
  }
  .hint {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: calc(100% - 24px);
    height: 64px;
    margin: 14px 12px;
    border: 1.5px dashed var(--border-strong);
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--muted);
  }
  .overview {
    position: relative;
    flex-shrink: 0;
    height: 4px;
    margin: 4px 10px 5px calc(var(--heads) + 2px);
    border-radius: 999px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .overview span {
    position: absolute;
    top: 0;
    bottom: 0;
    min-width: 6px;
    border-radius: 999px;
    background: var(--accent);
  }
  .menu {
    position: absolute;
    z-index: 8;
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 218px;
    padding: 6px;
    border-radius: var(--radius-lg);
    border: 1px solid var(--border-strong);
    background: var(--surface-2);
    box-shadow: var(--shadow);
  }
  .menu.add {
    top: 42px;
    left: 50%;
    margin-left: -109px;
  }
  .menu button {
    display: flex;
    align-items: center;
    gap: 9px;
    height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: 9px;
    background: transparent;
    color: var(--fg);
    text-align: left;
    white-space: nowrap;
  }
  .menu button:hover:not(:disabled) {
    background: var(--hover);
  }
  .menu button:disabled {
    opacity: 0.35;
  }
  .menu .danger {
    color: var(--danger);
  }
  .menu .input {
    background: var(--surface-3);
    border-radius: 9px;
  }
  .pair {
    display: flex;
  }
  .pair button {
    flex: 1;
  }
  .vol {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 10px;
    font-size: 12px;
    color: var(--fg-2);
  }
  .vol input {
    flex: 1;
    min-width: 0;
    accent-color: var(--accent);
  }
  .vol span {
    width: 34px;
    text-align: right;
  }
</style>
