/**
 * State of one open project: the project itself, the playhead, the selection, undo, and
 * saving. Every change goes through `change()`, so none can miss the history or the save.
 */
import { api, asCmdError, mediaUrl, type MediaBrief } from "../api";
import { t } from "../i18n.svelte";
import { prefs, savePrefs } from "../prefs.svelte";
import { broadcast } from "../sync";
import { toast } from "../toast.svelte";
import * as M from "./model";

export type SaveState = "saved" | "dirty" | "saving" | "error";
/** What the undo stack keeps: everything but the identity and dates. */
type Snap = string;

/** Length and size of a file nothing in the backend could read, from the WebView. */
function measure(id: number, kind: "video" | "audio"): Promise<{ ms: number | null; w: number | null; h: number | null }> {
  return new Promise((resolve) => {
    const el = document.createElement(kind);
    const end = (ok: boolean) => {
      clearTimeout(timer);
      const v = el as HTMLVideoElement;
      const ms = ok && isFinite(el.duration) ? el.duration * 1000 : null;
      resolve({ ms, w: (ok && v.videoWidth) || null, h: (ok && v.videoHeight) || null });
      el.removeAttribute("src");
      el.load();
    };
    const timer = setTimeout(() => end(false), 10_000);
    el.preload = "metadata";
    el.muted = true;
    el.onloadedmetadata = () => end(true);
    el.onerror = () => end(false);
    el.src = mediaUrl(id);
  });
}

/** Item `id` as an asset (without its number in the project). */
export async function loadAsset(id: number): Promise<{ asset: M.Asset; fps: number | null }> {
  const { asset, frame_rate } = await api.projectAsset(id);
  if (asset.kind !== "image" && (!asset.duration_ms || (asset.kind === "video" && !asset.width))) {
    const m = await measure(id, asset.kind);
    asset.duration_ms ||= m.ms;
    asset.width ||= m.w;
    asset.height ||= m.h;
  }
  return { asset, fps: frame_rate };
}

/** Frame rate for a project from a video's own: whole numbers (29.97 → 30). */
export const wholeFps = (fps: number | null) => (fps ? Math.max(1, Math.min(120, Math.round(fps))) : null);

export class ProEditor {
  project = $state<M.Project>(M.emptyProject("", { width: 1920, height: 1080, fps: 30, background: "#000000" }));
  /** Assets whose files are gone. */
  missing = $state<number[]>([]);
  selected = $state<number | null>(null);
  /** A gap picked on a track, to close it. */
  gap = $state<{ track: number; from: number; to: number } | null>(null);
  /** The asset the media browser is choosing a new file for. */
  relinking = $state<number | null>(null);
  /** Playhead (ms). */
  pos = $state(0);
  playing = $state(false);
  saveState = $state<SaveState>("saved");
  saveError = $state("");

  readonly conf = $derived(prefs.app!.pro);
  readonly total = $derived(M.totalOf(this.project));
  readonly frameMs = $derived(1000 / this.project.output.fps);
  readonly sel = $derived(M.findClip(this.project, this.selected));
  readonly assets = $derived(new Map(this.project.assets.map((a) => [a.id, a])));

  constructor(project: M.Project, missing: number[]) {
    this.project = project;
    this.missing = missing;
    this.#base = this.#snap();
  }

  // ---- history and saving
  past = $state<Snap[]>([]);
  future = $state<Snap[]>([]);
  /** A change not in the history yet: undo can already take it back. */
  pending = $state(false);
  #base: Snap;
  #histTimer: ReturnType<typeof setTimeout> | undefined;
  #saveTimer: ReturnType<typeof setTimeout> | undefined;
  #saving: Promise<void> | null = null;
  #rev = 0;

  #snap(): Snap {
    const { output, assets, tracks, name, origin } = $state.snapshot(this.project) as M.Project;
    return JSON.stringify({ output, assets, tracks, name, origin });
  }

  /** Changes the project. Changes in quick succession (a drag) are one step to undo. */
  change(f: (p: M.Project) => void) {
    f(this.project);
    this.pending = true;
    clearTimeout(this.#histTimer);
    this.#histTimer = setTimeout(() => this.#commit(), prefs.app?.viewer.edit_undo_quiet_ms ?? 400);
    this.#touched();
  }

  #touched() {
    this.#rev++;
    this.saveState = "dirty";
    if (this.selected !== null && !M.findClip(this.project, this.selected)) this.selected = null;
    this.gap = null;
    clearTimeout(this.#saveTimer);
    this.#saveTimer = setTimeout(() => void this.save(), this.conf.autosave_ms);
  }

  /** Ends the current undo step here. */
  #commit() {
    clearTimeout(this.#histTimer);
    this.pending = false;
    const now = this.#snap();
    if (now === this.#base) return;
    this.past = [...this.past.slice(-(Math.max(1, this.conf.undo_steps) - 1)), this.#base];
    this.future = [];
    this.#base = now;
  }

  #restore(s: Snap) {
    Object.assign(this.project, JSON.parse(s));
    this.#base = s;
    this.pos = Math.min(this.pos, this.total);
    this.#touched();
  }
  undo() {
    if (this.pending) this.#commit();
    const s = this.past.at(-1);
    if (!s) return;
    this.future = [...this.future, this.#base];
    this.past = this.past.slice(0, -1);
    this.#restore(s);
  }
  redo() {
    if (this.pending) this.#commit();
    const s = this.future.at(-1);
    if (!s) return;
    this.past = [...this.past, this.#base];
    this.future = this.future.slice(0, -1);
    this.#restore(s);
  }

  /** Saves now. Only one save runs at a time; changes made meanwhile are saved after it. */
  async save(): Promise<boolean> {
    clearTimeout(this.#saveTimer);
    while (this.#saving) await this.#saving;
    if (this.saveState === "saved") return true;
    const rev = this.#rev;
    this.saveState = "saving";
    let done = () => {};
    this.#saving = new Promise((r) => (done = r));
    try {
      this.project.uid = await api.projectSave($state.snapshot(this.project) as M.Project);
      this.saveError = "";
      this.saveState = rev === this.#rev ? "saved" : "dirty";
      broadcast("projects");
      return true;
    } catch (e) {
      this.saveError = asCmdError(e).message;
      this.saveState = "error";
      return false;
    } finally {
      this.#saving = null;
      done();
    }
  }

  /** Stops playing and timers. Call `save()` first. */
  dispose() {
    this.pause();
    clearTimeout(this.#histTimer);
    clearTimeout(this.#saveTimer);
  }

  // ---- playing: one clock, which the layers follow. It keeps to the lowest layer that is
  // playing, so a slow device shows everything a little slower instead of out of step.
  /** By clip: its track's place, and where in the project its video or sound is now. */
  clocks = new Map<number, { z: number; now: () => number | null }>();
  #leader(): number | null {
    let best: { z: number; at: number } | null = null;
    for (const c of this.clocks.values()) {
      if (best && c.z >= best.z) continue;
      const at = c.now();
      if (at !== null) best = { z: c.z, at };
    }
    return best?.at ?? null;
  }
  /** Layers that have no picture yet for where the clock is; it waits for them. */
  stalled = new Set<number>();
  /** The clock stands still for a layer: the others wait with it instead of running ahead. */
  holding = $state(false);
  #raf = 0;

  play() {
    if (this.playing || this.total <= 0) return;
    if (this.pos >= this.total - this.frameMs / 2) this.pos = 0;
    this.playing = true;
    let last = performance.now();
    let waited = 0;
    const tick = (now: number) => {
      if (!this.playing) return;
      this.#raf = requestAnimationFrame(tick);
      const dt = Math.min(250, now - last);
      last = now;
      // A file that never comes must not hold the rest for good.
      this.holding = this.stalled.size > 0 && waited < 3000;
      if (this.holding) {
        waited += dt;
        return;
      }
      if (!this.stalled.size) waited = 0;
      const lead = this.#leader();
      // Never backwards, and not by leaps: those are left to the layers' own seeks.
      const off = lead === null ? 0 : lead - (this.pos + dt);
      const next = this.pos + (Math.abs(off) < 1000 ? Math.max(0, dt + off * 0.5) : dt);
      if (next >= this.total) {
        this.pos = this.total;
        this.pause();
      } else this.pos = next;
    };
    this.#raf = requestAnimationFrame(tick);
  }
  pause() {
    this.playing = false;
    this.holding = false;
    cancelAnimationFrame(this.#raf);
  }
  toggle() {
    if (this.playing) this.pause();
    else this.play();
  }
  seek(ms: number) {
    this.pos = Math.max(0, Math.min(this.total, ms));
  }
  /** To the next or previous frame of the output. */
  step(dir: 1 | -1) {
    this.pause();
    this.seek((Math.round(this.pos / this.frameMs) + dir) * this.frameMs);
  }
  /** To the nearest clip end before or after the playhead. */
  jump(dir: 1 | -1) {
    this.pause();
    const points = M.snapPoints(this.project, null, 0).sort((a, b) => a - b);
    const to = dir > 0 ? points.find((x) => x > this.pos + 1) : points.findLast((x) => x < this.pos - 1);
    if (to !== undefined) this.seek(to);
  }

  // ---- edits
  /** Clips "split" acts on: the selected one if the playhead is in it, else all under it. */
  readonly splitTargets = $derived.by(() => {
    const id = this.selected;
    if (id !== null && M.canSplit(this.project, [id], this.pos, this.frameMs)) return [id];
    const all = this.project.tracks.flatMap((x) => x.clips.map((c) => c.id));
    return M.canSplit(this.project, all, this.pos, this.frameMs) ? all : [];
  });
  /** The gap "close" acts on: the picked one, or the one before the selected clip. */
  readonly closable = $derived.by(() => {
    const g = this.gap;
    const track = g && this.project.tracks.find((x) => x.id === g.track);
    return g && track ? { track, from: g.from, to: g.to } : M.gapBefore(this.project, this.selected);
  });

  split() {
    // On a frame, so that both halves are whole frames.
    const at = Math.round(this.pos / this.frameMs) * this.frameMs;
    const ids = this.splitTargets;
    if (ids.length) this.change((p) => M.splitAt(p, ids, at, this.frameMs / 2));
  }
  remove() {
    const id = this.selected;
    if (id !== null) this.change((p) => M.removeClip(p, id, this.conf.ripple));
  }
  duplicate() {
    const id = this.selected;
    if (id !== null) this.change((p) => (this.selected = M.duplicateClip(p, id)));
  }
  closeGap() {
    const g = this.closable;
    if (g) this.change(() => M.closeGap(g.track, g.from, g.to));
  }
  source(c: M.Clip): number | null {
    const a = this.assets.get(c.asset);
    return !a || a.kind === "image" ? null : (a.duration_ms ?? null);
  }

  /**
   * Puts library items on the tracks: one after another at the end of a track ("append"),
   * or over everything at the playhead ("over"). Sound goes to a sound track at the playhead.
   */
  async add(items: { id: number }[], how: "append" | "over" | { track: number | null; at: number } = "append") {
    let at = typeof how === "object" ? how.at : this.pos;
    for (const { id } of items) {
      try {
        const { asset, fps } = await loadAsset(id);
        const len = asset.kind === "image" ? this.conf.image_secs * 1000 : asset.duration_ms;
        if (!len) throw { code: "probe_failed", message: t("pro.unreadable", { name: asset.name }), detail: null };
        this.change((p) => {
          // The first picture decides the size of a project nobody set up yet.
          const first = asset.kind !== "audio" && !p.tracks.some((x) => x.kind === "visual" && x.clips.length);
          if (first && asset.kind === "video" && asset.width && asset.height) this.#matchTo(p, asset, fps);
          let a = p.assets.find((x) => x.media_id === asset.media_id);
          if (!a) {
            p.assets.push({ ...asset, id: M.nextAssetId(p) });
            a = p.assets[p.assets.length - 1];
          }
          // Sound added with pictures plays under them, not after.
          const under = asset.kind === "audio" && typeof how !== "object";
          const clip = M.newClip(M.nextClipId(p), a.id, under ? this.pos : at, len);
          this.selected = M.place(this.#trackFor(p, asset.kind, how, clip), clip).id;
          if (!under) at = clip.start_ms + len;
        });
      } catch (e) {
        toast(asCmdError(e).message, "alert");
      }
    }
  }

  #trackFor(p: M.Project, kind: M.AssetKind, how: "append" | "over" | { track: number | null; at: number }, clip: M.Clip): M.Track {
    const mine = p.tracks.filter((x) => M.fits(x, kind));
    const len = M.lenOf(clip);
    if (typeof how === "object") {
      const picked = mine.find((x) => x.id === how.track);
      if (picked) return picked;
    } else if (how === "append" && kind !== "audio") {
      const at = mine.find((x) => x.clips.some((c) => c.id === this.selected)) ?? mine[0];
      if (at) {
        clip.start_ms = at.clips.reduce((m, c) => Math.max(m, M.endOf(c)), 0);
        return at;
      }
      clip.start_ms = 0;
    }
    // The first track with room there that covers all the others, or a new one.
    const above = kind === "audio" ? mine : mine.slice(mine.findLastIndex((x) => !M.isFree(x, clip.start_ms, len)) + 1);
    return above.find((x) => M.isFree(x, clip.start_ms, len)) ?? M.addTrack(p, kind === "audio" ? "audio" : "visual");
  }

  #matchTo(p: M.Project, a: M.Asset, fps: number | null) {
    p.output.width = M.evenSize(a.width!);
    p.output.height = M.evenSize(a.height!);
    p.output.fps = wholeFps(fps) ?? p.output.fps;
  }
  /** Gives the project the size and frame rate of its first video. */
  async matchFirst() {
    const clips = this.project.tracks.filter((x) => x.kind === "visual").flatMap((x) => x.clips);
    clips.sort((a, b) => a.start_ms - b.start_ms);
    const a = clips.map((c) => this.assets.get(c.asset)).find((x) => x?.kind === "video" && x.media_id !== null);
    if (!a) return;
    const { asset, fps } = await loadAsset(a.media_id!).catch(() => ({ asset: a, fps: null }));
    if (asset.width && asset.height) this.change((p) => this.#matchTo(p, asset, fps));
  }

  /** Uses library item `id` for an asset whose file is gone. */
  async relink(assetId: number, id: number) {
    try {
      const { asset } = await loadAsset(id);
      const old = this.assets.get(assetId);
      if (!old || old.kind !== asset.kind) throw { code: "kind", message: t("pro.relinkKind"), detail: null };
      this.change((p) => {
        const i = p.assets.findIndex((a) => a.id === assetId);
        p.assets[i] = { ...asset, id: assetId };
        // Clips cannot play more than the new file has.
        const source = asset.kind === "image" ? null : asset.duration_ms;
        for (const x of p.tracks)
          for (const c of x.clips)
            if (c.asset === assetId && source && c.out_ms > source) {
              c.in_ms = Math.min(c.in_ms, Math.max(0, source - M.MIN_MS));
              c.out_ms = source;
            }
      });
      this.missing = this.missing.filter((x) => x !== assetId);
      this.relinking = null;
    } catch (e) {
      toast(asCmdError(e).message, "alert");
    }
  }

  /** Changes a setting of the Pro editor on this device. */
  set<K extends keyof typeof this.conf>(key: K, value: (typeof this.conf)[K]) {
    prefs.app!.pro[key] = value;
    savePrefs();
  }
}

/** Which items the Pro editor can use. */
export const isAudioFile = (b: Pick<MediaBrief, "kind" | "ext">) =>
  b.kind === "nonmedia" && !!prefs.app?.pro.audio_extensions.includes(b.ext.toLowerCase());
