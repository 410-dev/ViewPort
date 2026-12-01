<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { api, asCmdError, type EditSpec, type KeyBindings, type LoopSegment, type MediaBrief, type SaveMode } from "../api";
  import { t } from "../i18n.svelte";
  import { done } from "../toast.svelte";
  import Icon from "../ui/Icon.svelte";
  import { fade, pop } from "../ui/motion";
  import { dismiss } from "../ui/dismiss";
  import { onBack } from "../back.svelte";
  import { prefs } from "../prefs.svelte";
  import { isTyping, matches } from "../keys";
  import { tasks } from "../tasks.svelte";
  import { audible, audio } from "../audio.svelte";
  import { FULL, fitCrop, isFull, largestCrop, rotatedSize, towards, turnCrop, type Rect } from "./geometry";

  /**
   * Edits the item shown in a viewer pane: crop and rotation (pictures and videos), cut and
   * speed (videos). Saves through `edit_media` as a copy or over the original.
   */
  let {
    brief,
    src,
    poster,
    keys,
    startMs = 0,
    onclose,
    onsaved,
  }: {
    brief: MediaBrief;
    /** URL of the picture or video to show while editing. */
    src: string;
    /** A video's thumbnail, shown until its first frame is decoded. */
    poster?: string;
    /** The bundle's key bindings (undo, redo). */
    keys?: KeyBindings;
    /** Where a video opens (ms of the original): the viewer's position. */
    startMs?: number;
    onclose: () => void;
    /** Saved: `id` holds the result (a new item for a copy). */
    onsaved: (id: number, mode: SaveMode) => void;
  } = $props();

  const isVideo = untrack(() => brief.kind === "video");
  type Tab = "crop" | "trim" | "speed";
  // A video opens on its first tab, the cut.
  let tab = $state<Tab>(isVideo ? "trim" : "crop");

  // ---- picture geometry. Sizes are the item's as shown (EXIF orientation applied).
  let natW = $state(0);
  let natH = $state(0);
  /** Quarter turns clockwise (0..3) plus a fine angle (-45..45). */
  let quarter = $state(0);
  let fine = $state(0);
  let expand = $state(false);
  let crop = $state<Rect>(FULL);
  /** The crop was set by hand (drag or ratio); otherwise it follows the angle. */
  let touched = $state(false);
  const RATIOS = ["free", "original", "1:1", "4:3", "3:4", "16:9", "9:16"] as const;
  type Ratio = (typeof RATIOS)[number];
  let ratio = $state<Ratio>("free");
  const deg = $derived(quarter * 90 + fine);

  function ratioValue(r: Ratio): number | null {
    if (r === "free") return null;
    if (r === "original") return quarter % 2 ? natH / natW : natW / natH;
    const [a, b] = r.split(":").map(Number);
    return a / b;
  }

  /** The crop when nobody set it: the whole box, or the largest part of the picture's
   * shape inside it (turned without filling). */
  function defaultCrop(): Rect {
    if (!natW || !natH) return FULL;
    const r = ratioValue(ratio);
    if (expand && r === null) return FULL;
    return largestCrop(natW, natH, deg, expand, r ?? (quarter % 2 ? natH / natW : natW / natH));
  }

  function refit() {
    crop = touched ? fitCrop(natW, natH, deg, expand, crop) : defaultCrop();
  }

  function setFine(v: number) {
    fine = Math.max(-45, Math.min(45, Math.round(v * 10) / 10));
    refit();
  }

  function turn(dir: 1 | -1) {
    quarter = (quarter + dir + 4) % 4;
    crop = turnCrop(crop, dir);
    const swap: Partial<Record<Ratio, Ratio>> = { "4:3": "3:4", "3:4": "4:3", "16:9": "9:16", "9:16": "16:9" };
    ratio = swap[ratio] ?? ratio;
    refit();
  }

  function setExpand(on: boolean) {
    expand = on;
    refit();
  }

  function setRatio(r: Ratio) {
    ratio = r;
    touched = r !== "free";
    crop = defaultCrop();
  }

  function reset() {
    quarter = 0;
    fine = 0;
    expand = false;
    ratio = "free";
    touched = false;
    crop = FULL;
    blocks = duration > 0 ? [{ a: 0, b: duration, key: nextKey++ }] : [];
    speed = 1;
    if (isVideo) seekPos(0);
    refit();
  }


  // ---- undo / redo. Every change to the edit state is noticed here (no handler has to
  // know): once the state has been still for a moment, the previous state is pushed on the
  // undo stack. Dragging a handle or a slider therefore makes one step, not hundreds.
  type Snap = { quarter: number; fine: number; expand: boolean; crop: Rect; touched: boolean; ratio: Ratio; blocks: Block[]; speed: number };
  const takeSnap = (): Snap => ({
    quarter, fine, expand, crop: { ...crop }, touched, ratio, speed,
    blocks: blocks.map((x) => ({ ...x })),
  });
  const sameSnap = (a: Snap, b: Snap) => JSON.stringify(a) === JSON.stringify(b);
  let past = $state<Snap[]>([]);
  let future = $state<Snap[]>([]);
  let histBase: Snap | null = null;
  let histTimer: ReturnType<typeof setTimeout> | undefined;
  /** A change is waiting out the quiet time: undo can already take it back. */
  let histPending = $state(false);
  const histQuietMs = () => prefs.app?.viewer.edit_undo_quiet_ms ?? 400;
  const histSteps = () => Math.max(1, prefs.app?.viewer.edit_undo_steps ?? 200);

  function commitHist() {
    clearTimeout(histTimer);
    histTimer = undefined;
    histPending = false;
    const now = takeSnap();
    if (!histBase) histBase = now;
    else if (!sameSnap(histBase, now)) {
      past = [...past.slice(-(histSteps() - 1)), histBase];
      future = [];
      histBase = now;
    }
  }

  $effect(() => {
    takeSnap(); // tracked: any edit restarts the quiet timer
    const ready = natW > 0 && (!isVideo || duration > 0);
    if (!ready) return;
    untrack(() => {
      if (!histBase) return commitHist();
      clearTimeout(histTimer);
      histTimer = setTimeout(commitHist, histQuietMs());
      histPending = !sameSnap(histBase, takeSnap());
    });
  });
  onDestroy(() => clearTimeout(histTimer));

  function restoreSnap(sn: Snap) {
    quarter = sn.quarter;
    fine = sn.fine;
    expand = sn.expand;
    crop = { ...sn.crop };
    touched = sn.touched;
    ratio = sn.ratio;
    speed = sn.speed;
    blocks = sn.blocks.map((x) => ({ ...x }));
    histBase = takeSnap();
    if (isVideo) {
      video?.pause();
      seekPos(Math.max(0, Math.min(pos, total - frameMs / 2)));
    }
  }

  function undo() {
    if (histTimer !== undefined) commitHist();
    const sn = past[past.length - 1];
    if (!sn || !histBase) return;
    future = [...future, histBase];
    past = past.slice(0, -1);
    restoreSnap(sn);
  }

  function redo() {
    if (histTimer !== undefined) commitHist();
    const sn = future[future.length - 1];
    if (!sn || !histBase) return;
    past = [...past, histBase];
    future = future.slice(0, -1);
    restoreSnap(sn);
  }

  // ---- stage layout
  let stageW = $state(0);
  let stageH = $state(0);
  const box = $derived.by(() => {
    if (!natW || !natH || !stageW || !stageH) return null;
    const [bw, bh] = rotatedSize(natW, natH, deg);
    const pad = stageW < 640 ? 20 : 36;
    const k = Math.max(0.01, Math.min((stageW - pad * 2) / bw, (stageH - pad * 2) / bh));
    return { w: bw * k, h: bh * k, k };
  });

  // ---- crop dragging
  type Handle = "move" | "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
  let drag: { handle: Handle; x: number; y: number; start: Rect } | null = $state(null);
  const MIN = 0.04;

  function startDrag(e: PointerEvent, handle: Handle) {
    e.preventDefault();
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    drag = { handle, x: e.clientX, y: e.clientY, start: { ...crop } };
  }

  function moveDrag(e: PointerEvent) {
    if (!drag || !box) return;
    const dx = (e.clientX - drag.x) / box.w;
    const dy = (e.clientY - drag.y) / box.h;
    const s = drag.start;
    const h = drag.handle;
    let c: Rect;
    if (h === "move") {
      c = { ...s, x: Math.min(1 - s.w, Math.max(0, s.x + dx)), y: Math.min(1 - s.h, Math.max(0, s.y + dy)) };
      // Slide along an edge that stops the diagonal move.
      const both = towards(natW, natH, deg, expand, crop, c);
      const alongX = towards(natW, natH, deg, expand, both, { ...both, x: c.x });
      crop = towards(natW, natH, deg, expand, alongX, { ...alongX, y: c.y });
      return;
    }
    let { x, y, w, h: ht } = s;
    if (h.includes("w")) {
      const nx = Math.min(s.x + s.w - MIN, Math.max(0, s.x + dx));
      w = s.x + s.w - nx;
      x = nx;
    }
    if (h.includes("e")) w = Math.min(1 - s.x, Math.max(MIN, s.w + dx));
    if (h.includes("n")) {
      const ny = Math.min(s.y + s.h - MIN, Math.max(0, s.y + dy));
      ht = s.y + s.h - ny;
      y = ny;
    }
    if (h.includes("s")) ht = Math.min(1 - s.y, Math.max(MIN, s.h + dy));
    const r = ratioValue(ratio);
    if (r !== null) {
      // Keep the ratio (in pixels): the dragged side leads, the other follows.
      const [bw, bh] = rotatedSize(natW, natH, deg);
      const toH = (cw: number) => (cw * bw) / r / bh;
      const toW = (ch: number) => (ch * bh * r) / bw;
      if (h === "n" || h === "s") {
        const nw = toW(ht);
        x = s.x + (s.w - nw) / 2;
        w = nw;
      } else if (h === "e" || h === "w") {
        const nh = toH(w);
        y = s.y + (s.h - nh) / 2;
        ht = nh;
      } else {
        const nh = toH(w);
        if (h.includes("n")) y = s.y + s.h - nh;
        ht = nh;
      }
    }
    c = { x, y, w, h: ht };
    crop = towards(natW, natH, deg, expand, crop, c);
    touched = true;
  }

  function endDrag() {
    if (drag && drag.handle === "move") touched = true;
    drag = null;
  }

  // ---- video: the cut is a list of blocks (spans of the original, in playing order).
  // Times are "source" (ms of the original) or "pos" (ms of the result, blocks joined).
  let video = $state<HTMLVideoElement | null>(null);
  let duration = $state(0);
  type Block = { a: number; b: number; key: number };
  let blocks = $state<Block[]>([]);
  let nextKey = 1;
  let speed = $state(1);
  /** Playhead in the result. */
  let pos = $state(0);
  let playing = $state(false);
  const speeds = $derived(prefs.app?.viewer.edit_speeds ?? [0.25, 0.5, 1, 2, 4]);
  let fps = $state<number | null>(null);
  const frameMs = $derived(1000 / (fps ?? prefs.app?.viewer.edit_fallback_fps ?? 30));

  $effect(() => {
    if (!isVideo) return;
    const id = brief.id;
    api
      .videoFrameRate(id)
      .then((r) => {
        if (id === brief.id && r) fps = r;
      })
      .catch(() => {});
  });

  const total = $derived(blocks.reduce((n, x) => n + (x.b - x.a), 0));
  /** Where each block starts in the result. */
  const offsets = $derived.by(() => {
    let o = 0;
    return blocks.map((x) => ((o += x.b - x.a), o - (x.b - x.a)));
  });
  /** The block under the playhead (the selected one); the end of the result selects the last. */
  function blockAt(p: number): number {
    for (let i = 0; i < blocks.length; i++) if (p < offsets[i] + (blocks[i].b - blocks[i].a)) return i;
    return blocks.length - 1;
  }
  const sel = $derived(blocks.length ? blockAt(pos) : -1);
  /** Snaps a source time to the start of its frame (blocks always hold whole frames). */
  const snap = (ms: number) => Math.round(ms / frameMs) * frameMs;

  function onMeta(e: Event) {
    const v = e.currentTarget as HTMLVideoElement;
    natW = v.videoWidth;
    natH = v.videoHeight;
    duration = isFinite(v.duration) ? v.duration * 1000 : (brief.duration_ms ?? 0);
    blocks = [{ a: 0, b: duration, key: nextKey++ }];
    refit();
    const start = untrack(() => startMs);
    // Android's WebView shows nothing until a frame is decoded: ask for one (the first, or
    // the frame the viewer was showing).
    if (start > 0 && start < duration) seekPos(start);
    else v.currentTime = 0.001;
  }

  // ---- loop segments: drawn in lanes on the cut track, and offered as cut spans
  let segments = $state<LoopSegment[]>([]);
  $effect(() => {
    if (!isVideo) return;
    const id = brief.id;
    api
      .loopSegments(id)
      .then((list) => {
        if (id === brief.id) segments = list;
      })
      .catch(() => {});
  });
  /** Lanes the track is laid out for at least; more overlapping segments add lanes and
   * every line gets thinner. */
  const LANES = 3;
  /** Each segment with its lane: the first whose segments all end before it starts. */
  const laned = $derived.by(() => {
    const ends: number[] = [];
    return [...segments]
      .sort((a, b) => a.start_ms - b.start_ms || a.end_ms - b.end_ms)
      .map((seg) => {
        let lane = ends.findIndex((e) => e <= seg.start_ms);
        if (lane < 0) lane = ends.length;
        ends[lane] = seg.end_ms;
        return { seg, lane };
      });
  });
  /** The parts of each segment that are kept, where they land in the result. */
  const lanePieces = $derived.by(() => {
    const out: { key: string; lane: number; auto: boolean; from: number; len: number }[] = [];
    for (const { seg, lane } of laned)
      blocks.forEach((x, i) => {
        const a = Math.max(x.a, seg.start_ms);
        const b = Math.min(x.b, seg.end_ms);
        if (b > a) out.push({ key: `${seg.id}-${x.key}`, lane, auto: seg.autoplay, from: offsets[i] + a - x.a, len: b - a });
      });
    return out;
  });
  /** Height unit of the lanes, in % of the track: a line is two units, the gaps between
   * lines and at the edges one (three lanes: fifths of the track for the lines). */
  const laneUnit = $derived(100 / (3 * Math.max(LANES, ...laned.map((x) => x.lane + 1)) + 1));
  let loopMenu = $state(false);
  let loopBtn = $state<HTMLElement | null>(null);
  const segName = (seg: LoopSegment, i: number) => seg.label.trim() || t("edit.loopNamed", { n: i + 1 });

  function pickLoop(i: number) {
    loopMenu = false;
    const seg = segments[i];
    if (!seg || duration <= 0) return;
    const b = Math.min(duration, seg.end_ms);
    const a = Math.max(0, Math.min(snap(seg.start_ms), b - frameMs));
    blocks = [{ a, b, key: nextKey++ }];
    video?.pause();
    seekPos(0);
  }

  // ---- playing: the blocks one after another, over and over
  /** The block the video is playing (or was last sought into). */
  let playIdx = 0;

  function onTime() {
    if (!video || seeking || pendingSeek !== null || !blocks.length) return;
    const src = video.currentTime * 1000;
    let i = Math.min(playIdx, blocks.length - 1);
    const x = blocks[i];
    if (!video.paused && (src >= x.b - 20 || src < x.a - 250)) {
      // Next block (or back to the first), jumped to at once.
      i = src < x.a - 250 ? i : (i + 1) % blocks.length;
      playIdx = i;
      pos = offsets[i];
      video.currentTime = blocks[i].a / 1000;
      return;
    }
    pos = Math.min(total, offsets[i] + Math.max(0, Math.min(x.b - x.a, src - x.a)));
  }

  $effect(() => {
    if (!video) return;
    video.volume = audio.volume;
    video.muted = !audible(true);
  });
  $effect(() => {
    if (video) video.playbackRate = Math.min(16, Math.max(0.0625, speed));
  });

  function togglePlay() {
    if (!video) return;
    if (video.paused) {
      if (pos >= total - frameMs / 2) seekPos(0);
      video.play().catch(() => {});
    } else video.pause();
  }

  let track = $state<HTMLElement | null>(null);
  let scrubbing = false;

  function posAt(e: PointerEvent): number {
    const r = track!.getBoundingClientRect();
    return Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * total;
  }

  function startScrub(e: PointerEvent) {
    e.preventDefault();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    scrubbing = true;
    video?.pause();
    moveScrub(e);
  }

  function moveScrub(e: PointerEvent) {
    if (!scrubbing || !track) return;
    seekPos(posAt(e));
  }

  function endScrub() {
    if (!scrubbing) return;
    scrubbing = false;
    if (pendingSeek !== null && !seeking) seekTo(pendingSeek);
  }

  // Seeks are chained: a new one starts when the last has shown its frame, so a drag shows
  // frames as fast as the device decodes them instead of restarting a seek on every move.
  // Without live skimming a drag seeks only when it ends.
  const liveScrub = $derived(prefs.app?.viewer.edit_live_scrub ?? true);
  let seeking = false;
  let seekStarted = 0;
  let pendingSeek: number | null = null;
  /** A seek that never reports back (it happens) stops holding the next one after this. */
  const SEEK_STUCK_MS = 4000;

  /** Moves the playhead to `p` in the result and shows that frame. */
  function seekPos(p: number) {
    if (!blocks.length) return;
    pos = Math.max(0, Math.min(total, p));
    const i = blockAt(pos);
    playIdx = i;
    const x = blocks[i];
    // The middle of the frame: a seek to its very start may show the one before.
    const src = Math.min(x.b - 1, x.a + (pos - offsets[i]) + frameMs / 2);
    seekTo(Math.max(x.a, src));
  }

  /** Seeks the video to `ms` of the original. */
  function seekTo(ms: number) {
    if (!video) return;
    if ((scrubbing && !liveScrub) || (seeking && performance.now() - seekStarted < SEEK_STUCK_MS)) {
      pendingSeek = ms;
      return;
    }
    pendingSeek = null;
    seeking = true;
    seekStarted = performance.now();
    video.currentTime = ms / 1000;
  }

  function onSeeked() {
    seeking = false;
    if (pendingSeek !== null && (liveScrub || !scrubbing)) seekTo(pendingSeek);
  }

  /** One frame forward or back, on the frame grid of the result. */
  function stepFrame(dir: 1 | -1) {
    video?.pause();
    const k = Math.round(pos / frameMs) + dir;
    seekPos(Math.max(0, Math.min(total - frameMs / 2, k * frameMs)));
  }

  /** Seconds the step buttons move: back a little further than forward, by default. */
  const secBack = $derived(prefs.app?.viewer.edit_seek_back_secs ?? 2);
  const secFwd = $derived(prefs.app?.viewer.edit_seek_secs ?? 1);
  /** A few seconds forward or back in the result. */
  function stepSec(dir: 1 | -1) {
    video?.pause();
    const ms = (dir < 0 ? secBack : secFwd) * 1000;
    seekPos(Math.max(0, Math.min(total - frameMs / 2, Math.round((pos + dir * ms) / frameMs) * frameMs)));
  }

  /** To the start of the selected block, or of the one before (back); to the next block (forward). */
  function stepCut(dir: 1 | -1) {
    video?.pause();
    if (sel < 0) return;
    if (dir > 0) seekPos(sel + 1 < blocks.length ? offsets[sel + 1] : total - frameMs / 2);
    else seekPos(pos - offsets[sel] > frameMs / 2 ? offsets[sel] : offsets[Math.max(0, sel - 1)]);
  }

  /** Where the playhead splits the selected block (source ms), if it leaves a frame on each side. */
  const splitAt = $derived.by(() => {
    if (sel < 0) return null;
    const x = blocks[sel];
    const at = snap(x.a + (pos - offsets[sel]));
    return at - x.a >= frameMs - 0.5 && x.b - at >= frameMs - 0.5 ? at : null;
  });

  function split() {
    const at = splitAt;
    if (at === null) return;
    const i = sel;
    const x = blocks[i];
    blocks = [...blocks.slice(0, i), { a: x.a, b: at, key: x.key }, { a: at, b: x.b, key: nextKey++ }, ...blocks.slice(i + 1)];
    // The playhead stays, now on the start of the second half.
    pos = offsets[i] + (at - x.a);
  }

  function deleteBlock() {
    if (sel < 0 || blocks.length < 2) return;
    video?.pause();
    const i = sel;
    const start = offsets[i];
    blocks = blocks.filter((_, j) => j !== i);
    // The neighbours join: the next block now starts where the deleted one did.
    seekPos(i < blocks.length ? start : offsets[blocks.length - 1]);
  }

  function moveBlock(dir: 1 | -1) {
    const i = sel;
    const j = i + dir;
    if (i < 0 || j < 0 || j >= blocks.length) return;
    video?.pause();
    const into = pos - offsets[i];
    const next = [...blocks];
    [next[i], next[j]] = [next[j], next[i]];
    blocks = next;
    // The playhead goes with the moved block, so it stays selected.
    seekPos(offsets[j] + into);
  }

  /** Drops everything before the playhead ("start here"). */
  function startHere() {
    if (sel < 0) return;
    if (splitAt !== null) split();
    const i = blockAt(pos);
    if (i === 0) return;
    blocks = blocks.slice(i);
    seekPos(0);
  }

  /** Drops the playhead's frame and everything after it ("end here"). */
  function endHere() {
    if (sel < 0) return;
    if (splitAt !== null) split();
    const i = blockAt(pos);
    if (i === 0) return;
    blocks = blocks.slice(0, i);
    seekPos(total - frameMs / 2);
  }

  function fmt(ms: number) {
    const s = Math.max(0, ms / 1000);
    const m = Math.floor(s / 60);
    return `${m}:${(s % 60).toFixed(2).padStart(5, "0")}`;
  }

  // ---- saving
  function spec(): EditSpec {
    const cut = isVideo && duration > 0 && cutChanged;
    return {
      rotate_deg: deg,
      expand,
      // A free rotation always sends its crop: the inside is what the editor showed.
      crop: isFull(crop) && (fine === 0 || expand) ? null : { ...crop },
      trim: null,
      cuts: cut ? blocks.map((x) => ({ start_ms: Math.round(x.a), end_ms: Math.round(x.b) })) : [],
      speed: isVideo ? speed : 1,
    };
  }

  const cutChanged = $derived(blocks.length !== 1 || (blocks.length === 1 && (blocks[0].a > 1 || blocks[0].b < duration - 1)));
  const changed = $derived(quarter !== 0 || fine !== 0 || !isFull(crop) || (isVideo && duration > 0 && (speed !== 1 || cutChanged)));

  let menu = $state(false);
  let menuBtn = $state<HTMLElement | null>(null);
  let confirming = $state(false);
  let saving = $state(false);
  let error = $state<string | null>(null);
  const task = $derived(tasks.list.find((x) => x.kind === "edit" && x.media_id === brief.id && x.state === "running"));

  async function save(mode: SaveMode) {
    menu = false;
    confirming = false;
    saving = true;
    error = null;
    video?.pause();
    try {
      const id = await api.editMedia(brief.id, spec(), mode);
      done(t(mode === "copy" ? "toast.editCopy" : "toast.editOverwrite"));
      onsaved(id, mode);
    } catch (e) {
      const err = asCmdError(e);
      if (err.code !== "cancelled") error = `${t("edit.failed")}: ${err.message}`;
    } finally {
      saving = false;
    }
  }

  function cancelSave() {
    if (task) api.cancelTask(task.id).catch(() => {});
  }

  $effect(() =>
    onBack(() => {
      if (saving) return;
      if (confirming) confirming = false;
      else if (menu) menu = false;
      else if (loopMenu) loopMenu = false;
      else onclose();
    }),
  );

  function onKey(e: KeyboardEvent) {
    // The angle slider keeps focus after a drag; undo still applies there.
    const typing = isTyping(e) && !(e.target instanceof HTMLInputElement && e.target.type === "range");
    if (!saving && !confirming && !typing && (matches(e, keys?.edit_undo) || matches(e, keys?.edit_redo))) {
      e.preventDefault();
      e.stopPropagation();
      if (matches(e, keys?.edit_redo)) redo();
      else undo();
      return;
    }
    if (tab === "trim" && !saving && !confirming && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
      e.preventDefault();
      e.stopPropagation();
      stepFrame(e.key === "ArrowRight" ? 1 : -1);
      return;
    }
    if (e.key === "Escape" && !saving) {
      e.stopPropagation();
      if (confirming) confirming = false;
      else if (menu) menu = false;
      else if (loopMenu) loopMenu = false;
      else onclose();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div
  class="editor"
  role="dialog"
  tabindex="-1"
  aria-modal="true"
  aria-label={t("edit.title")}
  transition:fade
  onpointerdown={(e) => e.stopPropagation()}
  onpointerup={(e) => e.stopPropagation()}
  onwheel={(e) => e.stopPropagation()}
>
  <header class="topbar">
    <button class="pill" onclick={onclose} disabled={saving}><Icon name="x" size={15} /><span class="label">{t("common.cancel")}</span></button>
    <span class="title">{t("edit.title")}</span>
    <button class="pill" onclick={undo} disabled={saving || (!past.length && !histPending)} title={t("edit.undo")} aria-label={t("edit.undo")}><Icon name="undo" size={15} /></button>
    <button class="pill" onclick={redo} disabled={saving || !future.length} title={t("edit.redo")} aria-label={t("edit.redo")}><Icon name="redo" size={15} /></button>
    <button class="pill" onclick={reset} disabled={saving || !changed} title={t("edit.reset")}><Icon name="refresh" size={15} /><span class="label">{t("edit.reset")}</span></button>
    <span class="save-wrap">
      <button class="pill primary" bind:this={menuBtn} disabled={saving || !changed} onclick={() => (menu = !menu)}>
        <Icon name="save" size={15} /><span>{t("edit.save")}</span><Icon name="chevronDown" size={13} />
      </button>
      {#if menu}
        <div class="menu" transition:pop use:dismiss={{ onclose: () => (menu = false), keep: () => [menuBtn] }}>
          <button onclick={() => save("copy")}><Icon name="copy" size={15} />{t("edit.saveCopy")}</button>
          <button class="danger" onclick={() => ((menu = false), (confirming = true))}><Icon name="save" size={15} />{t("edit.overwrite")}</button>
        </div>
      {/if}
    </span>
  </header>

  <div class="stage" bind:clientWidth={stageW} bind:clientHeight={stageH}>
    <div class="box" class:expand class:ready={!!box} style:width="{box?.w ?? 0}px" style:height="{box?.h ?? 0}px">
      {#if isVideo}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          bind:this={video}
          class="media"
          {src}
          {poster}
          playsinline
          preload="auto"
          style:width="{natW * (box?.k ?? 0)}px"
          style:height="{natH * (box?.k ?? 0)}px"
          style:transform="translate(-50%, -50%) rotate({deg}deg)"
          onloadedmetadata={onMeta}
          ontimeupdate={onTime}
          onseeked={onSeeked}
          onplay={() => (playing = true)}
          onpause={() => (playing = false)}
        ></video>
      {:else}
        <img
          class="media"
          {src}
          alt=""
          draggable="false"
          style:width="{natW * (box?.k ?? 0)}px"
          style:height="{natH * (box?.k ?? 0)}px"
          style:transform="translate(-50%, -50%) rotate({deg}deg)"
          onload={(e) => {
            const img = e.currentTarget as HTMLImageElement;
            natW = img.naturalWidth;
            natH = img.naturalHeight;
            refit();
          }}
        />
      {/if}
      {#if box && tab === "crop"}
        <div
          class="crop"
          class:dragging={!!drag}
          style:left="{crop.x * 100}%"
          style:top="{crop.y * 100}%"
          style:width="{crop.w * 100}%"
          style:height="{crop.h * 100}%"
          role="presentation"
          onpointerdown={(e) => startDrag(e, "move")}
          onpointermove={moveDrag}
          onpointerup={endDrag}
          onpointercancel={endDrag}
        >
          <i class="third v1"></i><i class="third v2"></i><i class="third h1"></i><i class="third h2"></i>
          {#each ["n", "s", "e", "w", "ne", "nw", "se", "sw"] as const as h (h)}
            <span
              class="handle {h}"
              role="presentation"
              onpointerdown={(e) => startDrag(e, h)}
              onpointermove={moveDrag}
              onpointerup={endDrag}
              onpointercancel={endDrag}
            ></span>
          {/each}
        </div>
      {:else if box}
        <div class="crop still" style:left="{crop.x * 100}%" style:top="{crop.y * 100}%" style:width="{crop.w * 100}%" style:height="{crop.h * 100}%"></div>
      {/if}
    </div>
    {#if isVideo}
      <button class="play" onclick={togglePlay} aria-label={playing ? t("viewer.pause") : t("viewer.play")}><Icon name={playing ? "pause" : "play"} size={20} /></button>
    {/if}
  </div>

  <footer class="tools" class:video={isVideo}>
    <div class="panel">
      {#if tab === "crop"}
        <div class="row angle">
          <button class="icon" onclick={() => turn(-1)} title={t("edit.rotateLeft")} aria-label={t("edit.rotateLeft")}><Icon name="rotateLeft" size={17} /></button>
          <label class="dial">
            <span class="val tabular" role="button" tabindex="-1" ondblclick={() => setFine(0)}>{fine.toFixed(1)}°</span>
            <input type="range" min="-45" max="45" step="0.1" value={fine} aria-label={t("edit.angle")} oninput={(e) => setFine(Number(e.currentTarget.value))} />
          </label>
          <button class="icon" onclick={() => turn(1)} title={t("edit.rotateRight")} aria-label={t("edit.rotateRight")}><Icon name="rotateRight" size={17} /></button>
        </div>
        <div class="row chips">
          <button class="chip toggle" class:on={expand} aria-pressed={expand} onclick={() => setExpand(!expand)}>
            <span class="switch" class:on={expand}></span>{t("edit.expand")}
          </button>
          <span class="divider"></span>
          {#each RATIOS as r (r)}
            <button class="chip" class:on={ratio === r} onclick={() => setRatio(r)}>{r === "free" ? t("edit.ratioFree") : r === "original" ? t("edit.ratioOriginal") : r}</button>
          {/each}
        </div>
      {:else if tab === "trim"}
        <div class="row times tabular">
          <span>{sel >= 0 ? t("edit.block", { n: sel + 1, total: blocks.length }) : ""}</span>
          <span class="mid">{fmt(pos)}</span>
          <span>{fmt(total)}</span>
        </div>
        <div
          class="track"
          bind:this={track}
          role="presentation"
          onpointerdown={startScrub}
          onpointermove={moveScrub}
          onpointerup={endScrub}
          onpointercancel={endScrub}
        >
          {#if total > 0}
            {#each blocks as x, i (x.key)}
              <span
                class="block"
                class:on={i === sel}
                style:left="{(offsets[i] / total) * 100}%"
                style:width="{((x.b - x.a) / total) * 100}%"
              ></span>
            {/each}
            {#each lanePieces as p (p.key)}
              <span class="lane" class:auto={p.auto} style:top="{laneUnit * (1 + 3 * p.lane)}%" style:height="{laneUnit * 2}%" style:left="{(p.from / total) * 100}%" style:width="{(p.len / total) * 100}%"></span>
            {/each}
            <span class="head" style:left="{(pos / total) * 100}%"></span>
          {/if}
        </div>
        <!-- Two rows: moving the playhead, then changing the blocks. -->
        <div class="row tools-row transport">
          <button class="icon sm" onclick={() => stepCut(-1)} title={t("edit.prevCut")} aria-label={t("edit.prevCut")}><Icon name="rewind" size={16} /></button>
          <button class="icon sm sec" onclick={() => stepSec(-1)} title={t("edit.secBack", { n: secBack })} aria-label={t("edit.secBack", { n: secBack })}>−{secBack}s</button>
          <button class="icon sm" onclick={() => stepFrame(-1)} title={t("edit.frameBack")} aria-label={t("edit.frameBack")}><Icon name="frameBack" size={16} /></button>
          <button class="icon sm" onclick={togglePlay} title={playing ? t("viewer.pause") : t("viewer.play")} aria-label={playing ? t("viewer.pause") : t("viewer.play")}><Icon name={playing ? "pause" : "play"} size={16} /></button>
          <button class="icon sm" onclick={() => stepFrame(1)} title={t("edit.frameForward")} aria-label={t("edit.frameForward")}><Icon name="frameForward" size={16} /></button>
          <button class="icon sm sec" onclick={() => stepSec(1)} title={t("edit.secForward", { n: secFwd })} aria-label={t("edit.secForward", { n: secFwd })}>+{secFwd}s</button>
          <button class="icon sm" onclick={() => stepCut(1)} title={t("edit.nextCut")} aria-label={t("edit.nextCut")}><Icon name="fastForward" size={16} /></button>
          <span class="sep"></span>
          <span class="note tabular">{t("edit.result", { t: fmt(total / speed) })}</span>
        </div>
        <div class="row tools-row">
          <button class="icon sm" disabled={splitAt === null} onclick={split} title={t("edit.split")} aria-label={t("edit.split")}><Icon name="scissors" size={16} /></button>
          <button class="icon sm danger" disabled={blocks.length < 2} onclick={deleteBlock} title={t("edit.deleteBlock")} aria-label={t("edit.deleteBlock")}><Icon name="trash" size={16} /></button>
          <button class="icon sm" disabled={sel <= 0} onclick={() => moveBlock(-1)} title={t("edit.moveLeft")} aria-label={t("edit.moveLeft")}><Icon name="blockLeft" size={16} /></button>
          <button class="icon sm" disabled={sel < 0 || sel >= blocks.length - 1} onclick={() => moveBlock(1)} title={t("edit.moveRight")} aria-label={t("edit.moveRight")}><Icon name="blockRight" size={16} /></button>
          <span class="divider"></span>
          <button class="icon sm" onclick={startHere} title={t("edit.setStart")} aria-label={t("edit.setStart")}><Icon name="cutBefore" size={16} /></button>
          <button class="icon sm" onclick={endHere} title={t("edit.setEnd")} aria-label={t("edit.setEnd")}><Icon name="cutAfter" size={16} /></button>
          {#if segments.length}
            <button class="icon sm" class:on={loopMenu} bind:this={loopBtn} onclick={() => (loopMenu = !loopMenu)} title={t("edit.fromLoop")} aria-label={t("edit.fromLoop")}><Icon name="loop" size={16} /></button>
          {/if}
        </div>
        {#if loopMenu}
          <div class="loops" transition:pop use:dismiss={{ onclose: () => (loopMenu = false), keep: () => [loopBtn] }}>
            {#each segments as seg, i (seg.id)}
              {@const picked = blocks.length === 1 && Math.abs(snap(seg.start_ms) - blocks[0].a) < 1 && Math.abs(Math.min(duration, seg.end_ms) - blocks[0].b) < 1}
              <button class:on={picked} onclick={() => pickLoop(i)}>
                <span class="name">{segName(seg, i)}</span>
                <span class="range tabular">{fmt(seg.start_ms)} – {fmt(seg.end_ms)}</span>
                {#if seg.autoplay}<span class="badge">{t("viewer.auto")}</span>{/if}
                {#if picked}<Icon name="check" size={14} />{/if}
              </button>
            {/each}
          </div>
        {/if}
      {:else}
        <div class="row chips speeds">
          {#each speeds as s (s)}
            <button class="chip" class:on={speed === s} onclick={() => (speed = s)}>{s}×</button>
          {/each}
        </div>
        <div class="row">
          <span class="note tabular">{t("edit.result", { t: fmt(total / speed) })}</span>
        </div>
      {/if}
    </div>
    {#if isVideo}
      <nav class="tabs" aria-label={t("edit.title")}>
        <button class:on={tab === "trim"} onclick={() => (tab = "trim")}><Icon name="scissors" size={16} />{t("edit.tabTrim")}</button>
        <button class:on={tab === "crop"} onclick={() => (tab = "crop")}><Icon name="crop" size={16} />{t("edit.tabCrop")}</button>
        <button class:on={tab === "speed"} onclick={() => (tab = "speed")}><Icon name="gauge" size={16} />{t("edit.tabSpeed")}</button>
      </nav>
    {/if}
  </footer>

  {#if saving}
    <div class="busy" transition:fade>
      <div class="busy-card">
        <span class="spinner"></span>
        <span>{t("edit.saving")}</span>
        {#if task && task.total}
          <span class="bar"><i style:width="{(task.done / task.total) * 100}%"></i></span>
          <span class="tabular">{Math.round((task.done / task.total) * 100)}%</span>
        {/if}
        {#if task?.cancellable}
          <button class="btn sm" onclick={cancelSave}>{t("common.cancel")}</button>
        {/if}
      </div>
    </div>
  {/if}
  {#if error}
    <div class="error" role="alert" transition:pop>
      <span>{error}</span>
      <button class="icon" aria-label={t("common.close")} onclick={() => (error = null)}><Icon name="x" size={13} /></button>
    </div>
  {/if}
  {#if confirming}
    <div class="scrim" out:fade role="presentation" onclick={(e) => e.target === e.currentTarget && (confirming = false)}>
      <div out:pop class="dialog confirm" role="alertdialog" aria-modal="true" aria-labelledby="edit-ow-title">
        <header><h2 id="edit-ow-title">{t("edit.overwriteTitle")}</h2></header>
        <div class="body">
          <p class="text"><strong>{brief.name}</strong></p>
          <p class="text">{t("edit.overwriteBody")}</p>
        </div>
        <footer>
          <span class="grow"></span>
          <button class="btn ghost" onclick={() => (confirming = false)}>{t("common.cancel")}</button>
          <button class="btn danger" onclick={() => save("overwrite")}><Icon name="save" size={14} />{t("edit.overwrite")}</button>
        </footer>
      </div>
    </div>
  {/if}
</div>

<style>
  .editor {
    position: absolute;
    inset: 0;
    z-index: 20;
    display: flex;
    flex-direction: column;
    background: #0b0c0f;
    color: var(--fg);
    touch-action: none;
    user-select: none;
  }
  .topbar {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: calc(10px + env(safe-area-inset-top, 0px)) 12px 10px;
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: center;
    font-weight: 600;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-pill);
    background: rgb(255 255 255 / 0.08);
    color: var(--fg);
    font-weight: 500;
    white-space: nowrap;
  }
  .pill:hover:not(:disabled) {
    background: rgb(255 255 255 / 0.14);
  }
  .pill:disabled {
    opacity: 0.4;
  }
  .pill.primary {
    background: var(--accent);
    color: var(--accent-fg);
  }
  .pill.primary:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 88%, white);
  }
  .save-wrap {
    position: relative;
  }
  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    z-index: 5;
    display: flex;
    flex-direction: column;
    min-width: 180px;
    padding: 4px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    border: 1px solid var(--border);
    box-shadow: 0 10px 30px rgb(0 0 0 / 0.5);
  }
  .menu button {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 40px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    color: var(--fg);
    text-align: left;
    white-space: nowrap;
  }
  .menu button:hover {
    background: var(--hover);
  }
  .menu button.danger {
    color: var(--danger);
  }

  .stage {
    position: relative;
    flex: 1 1 0;
    min-height: 0;
    display: grid;
    place-items: center;
    overflow: hidden;
  }
  .box {
    position: relative;
    visibility: hidden;
  }
  .box.ready {
    visibility: visible;
  }
  /* The fill a turned picture leaves when filling is on. */
  .box.expand {
    background: #000;
    outline: 1px dashed rgb(255 255 255 / 0.25);
  }
  .media {
    position: absolute;
    left: 50%;
    top: 50%;
    max-width: none;
    pointer-events: none;
    transition: transform var(--t-med) var(--ease);
  }
  .crop {
    position: absolute;
    box-shadow: 0 0 0 9999px rgb(0 0 0 / 0.6);
    outline: 1px solid rgb(255 255 255 / 0.9);
    cursor: move;
    touch-action: none;
  }
  .crop.still {
    outline-color: rgb(255 255 255 / 0.35);
    pointer-events: none;
  }
  .third {
    position: absolute;
    background: rgb(255 255 255 / 0.35);
    opacity: 0;
    transition: opacity var(--t-med) var(--ease);
    pointer-events: none;
  }
  .crop.dragging .third {
    opacity: 1;
  }
  .third.v1,
  .third.v2 {
    top: 0;
    bottom: 0;
    width: 1px;
  }
  .third.v1 {
    left: 33.33%;
  }
  .third.v2 {
    left: 66.66%;
  }
  .third.h1,
  .third.h2 {
    left: 0;
    right: 0;
    height: 1px;
  }
  .third.h1 {
    top: 33.33%;
  }
  .third.h2 {
    top: 66.66%;
  }
  .handle {
    position: absolute;
    width: 28px;
    height: 28px;
    margin: -14px 0 0 -14px;
    touch-action: none;
  }
  .handle::after {
    content: "";
    position: absolute;
    inset: 9px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.6);
  }
  .handle.n,
  .handle.s {
    left: 50%;
    cursor: ns-resize;
  }
  .handle.e,
  .handle.w {
    top: 50%;
    cursor: ew-resize;
  }
  .handle.n,
  .handle.ne,
  .handle.nw {
    top: 0;
  }
  .handle.s,
  .handle.se,
  .handle.sw {
    top: 100%;
  }
  .handle.w,
  .handle.nw,
  .handle.sw {
    left: 0;
  }
  .handle.e,
  .handle.ne,
  .handle.se {
    left: 100%;
  }
  .handle.ne,
  .handle.sw {
    cursor: nesw-resize;
  }
  .handle.nw,
  .handle.se {
    cursor: nwse-resize;
  }
  .play {
    position: absolute;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border: 0;
    border-radius: 50%;
    background: rgb(23 25 31 / 0.75);
    backdrop-filter: blur(8px);
    color: #fff;
  }

  .tools {
    flex-shrink: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px 12px calc(10px + env(safe-area-inset-bottom, 0px));
    background: #111318;
    border-top: 1px solid var(--border);
  }
  /* Every tab takes the same height, so the picture does not jump when switching. */
  .panel {
    position: relative;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 10px;
    min-height: 108px;
  }
  /* The cut tab is the tallest of a video's tabs: times, track and two rows of buttons. */
  .tools.video .panel {
    min-height: 166px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .angle {
    gap: 12px;
  }
  .dial {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
  }
  .dial input {
    width: 100%;
    accent-color: var(--accent);
  }
  .val {
    font-size: 12px;
    color: var(--fg-2);
  }
  .icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 40px;
    height: 40px;
    border: 0;
    border-radius: 50%;
    background: rgb(255 255 255 / 0.08);
    color: var(--fg);
  }
  .icon:hover {
    background: rgb(255 255 255 / 0.14);
  }
  .chips {
    overflow-x: auto;
    scrollbar-width: none;
    touch-action: pan-x;
  }
  .chips::-webkit-scrollbar {
    display: none;
  }
  /* Loop segments to cut to, above the panel: full width on a phone. */
  .loops {
    position: absolute;
    right: 0;
    bottom: calc(100% + 8px);
    z-index: 5;
    width: min(100%, 420px);
    max-height: 50vh;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    padding: 4px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    border: 1px solid var(--border);
    box-shadow: 0 10px 30px rgb(0 0 0 / 0.5);
  }
  .loops button {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 44px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius);
    background: transparent;
    color: var(--fg);
    text-align: left;
  }
  .loops button:hover,
  .loops button.on {
    background: var(--hover);
  }
  .loops .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .loops .range {
    color: var(--fg-2);
    font-size: 12px;
    white-space: nowrap;
  }
  .loops .badge {
    padding: 2px 8px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 25%, transparent);
    color: var(--accent);
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
  }
  .speeds {
    flex-wrap: wrap;
    overflow: visible;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
    height: 32px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-pill);
    background: rgb(255 255 255 / 0.07);
    color: var(--fg-2);
    font-size: 13px;
    white-space: nowrap;
  }
  .chip.on:not(.toggle) {
    background: var(--accent);
    color: var(--accent-fg);
  }
  .chip.toggle .switch {
    pointer-events: none;
  }
  .sep {
    flex: 1;
    min-width: 8px;
  }
  .divider {
    flex-shrink: 0;
    width: 1px;
    height: 20px;
    background: var(--border);
  }
  .note {
    flex-shrink: 0;
    font-size: 12px;
    color: var(--muted);
  }
  .times {
    justify-content: space-between;
    font-size: 12px;
    color: var(--fg-2);
  }
  .times .mid {
    color: var(--fg);
    font-weight: 600;
  }
  /* Far enough from the screen edges that dragging a grip is not the system back gesture. */
  .track {
    position: relative;
    height: 40px;
    margin: 0 28px;
    border-radius: 8px;
    background: rgb(255 255 255 / 0.06);
    touch-action: none;
  }
  .lane {
    position: absolute;
    min-width: 6px;
    border-radius: 999px;
    background: rgb(255 255 255 / 0.32);
    pointer-events: none;
  }
  .lane.auto {
    background: color-mix(in srgb, var(--accent) 75%, #fff);
  }
  .block {
    position: absolute;
    top: 0;
    bottom: 0;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    box-shadow:
      inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent),
      inset -2px 0 0 #111318;
    pointer-events: none;
  }
  .block.on {
    background: color-mix(in srgb, var(--accent) 42%, transparent);
    box-shadow:
      inset 0 0 0 2px var(--accent),
      inset -2px 0 0 #111318;
  }
  .head {
    position: absolute;
    top: -4px;
    bottom: -4px;
    width: 2px;
    margin-left: -1px;
    background: #fff;
    pointer-events: none;
  }
  .tools-row {
    gap: 6px;
    justify-content: flex-start;
  }
  /* The playhead buttons stay on one line; on a narrow screen the result length moves
     to a line of its own under them, at the right. */
  .transport {
    flex-wrap: wrap;
    row-gap: 4px;
  }
  .transport .note {
    margin-left: auto;
  }
  .icon.sm {
    width: 36px;
    height: 36px;
  }
  .icon.sec {
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .icon:disabled {
    opacity: 0.35;
  }
  .icon:disabled:hover {
    background: rgb(255 255 255 / 0.08);
  }
  .icon.danger:not(:disabled) {
    color: var(--danger);
  }
  .icon.on {
    background: var(--accent);
    color: var(--accent-fg);
  }
  .tabs {
    display: flex;
    gap: 4px;
    padding: 3px;
    border-radius: var(--radius-pill);
    background: rgb(255 255 255 / 0.05);
  }
  .tabs button {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 36px;
    border: 0;
    border-radius: var(--radius-pill);
    background: transparent;
    color: var(--muted);
    font-weight: 500;
    white-space: nowrap;
  }
  .tabs button.on {
    background: rgb(255 255 255 / 0.12);
    color: var(--fg);
  }

  .busy {
    position: absolute;
    inset: 0;
    z-index: 6;
    display: grid;
    place-items: center;
    background: rgb(0 0 0 / 0.55);
  }
  .busy-card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 16px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  .busy-card .bar {
    width: 120px;
  }
  .busy-card .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .error {
    position: absolute;
    left: 50%;
    top: 64px;
    z-index: 7;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: calc(100% - 24px);
    padding: 8px 8px 8px 14px;
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--danger) 22%, var(--surface-2));
    color: var(--fg);
  }
  .error .icon {
    width: 28px;
    height: 28px;
  }
  @media (max-width: 600px) {
    .pill .label {
      display: none;
    }
    .pill {
      padding: 0 11px;
    }
  }
  @media (max-width: 380px) {
    .topbar {
      gap: 6px;
      padding-left: 10px;
      padding-right: 10px;
    }
    .pill {
      padding: 0 9px;
    }
  }
</style>
