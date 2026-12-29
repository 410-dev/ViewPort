/**
 * Video projects of the Pro editor: mirrors `vp_core::project`, plus the edits themselves as
 * plain functions on a project (no UI, no state). Times are milliseconds.
 */
import type { Rect } from "../edit/geometry";

export type AssetKind = "video" | "image" | "audio";

export interface Asset {
  id: number;
  media_id: number | null;
  source_id: number | null;
  rel_path: string;
  name: string;
  kind: AssetKind;
  size: number;
  duration_ms: number | null;
  width: number | null;
  height: number | null;
  has_audio: boolean;
}

export interface Clip {
  id: number;
  asset: number;
  start_ms: number;
  in_ms: number;
  out_ms: number;
  speed: number;
  turn_deg: number;
  crop: Rect | null;
  x: number;
  y: number;
  scale: number;
  rotate_deg: number;
  opacity: number;
  volume: number;
  muted: boolean;
}

export type TrackKind = "visual" | "audio";

export interface Track {
  id: number;
  kind: TrackKind;
  name: string;
  muted: boolean;
  hidden: boolean;
  volume: number;
  clips: Clip[];
}

export interface Output {
  width: number;
  height: number;
  fps: number;
  background: string;
}

export interface Project {
  version: number;
  uid: string;
  name: string;
  created_ms: number;
  modified_ms: number;
  origin: number | null;
  output: Output;
  assets: Asset[];
  /** Bottom to top. */
  tracks: Track[];
}

/** Shortest a clip can be made by hand. */
export const MIN_MS = 40;
/** Two times closer than this are the same (rounding). */
const EPS = 0.01;

export const emptyProject = (name: string, output: Output): Project => ({
  version: 1,
  uid: "",
  name,
  created_ms: 0,
  modified_ms: 0,
  origin: null,
  output,
  assets: [],
  tracks: [],
});

export const lenOf = (c: Clip) => (c.out_ms - c.in_ms) / c.speed;
export const endOf = (c: Clip) => c.start_ms + lenOf(c);
export const totalOf = (p: Project) => p.tracks.reduce((m, t) => t.clips.reduce((n, c) => Math.max(n, endOf(c)), m), 0);

const maxId = (ids: number[]) => ids.reduce((m, x) => Math.max(m, x), 0);
export const nextClipId = (p: Project) => maxId(p.tracks.flatMap((t) => t.clips.map((c) => c.id))) + 1;
export const nextTrackId = (p: Project) => maxId(p.tracks.map((t) => t.id)) + 1;
export const nextAssetId = (p: Project) => maxId(p.assets.map((a) => a.id)) + 1;

export const newClip = (id: number, asset: number, start: number, len: number): Clip => ({
  id,
  asset,
  start_ms: start,
  in_ms: 0,
  out_ms: len,
  speed: 1,
  turn_deg: 0,
  crop: null,
  x: 0.5,
  y: 0.5,
  scale: 1,
  rotate_deg: 0,
  opacity: 1,
  volume: 1,
  muted: false,
});

/** Adds a track: pictures above the others, sound after the last one. */
export function addTrack(p: Project, kind: TrackKind): Track {
  const t: Track = { id: nextTrackId(p), kind, name: "", muted: false, hidden: false, volume: 1, clips: [] };
  p.tracks.push(t);
  return p.tracks[p.tracks.length - 1];
}

export function findClip(p: Project, id: number | null): { track: Track; clip: Clip; index: number } | null {
  if (id === null) return null;
  for (const track of p.tracks) {
    const index = track.clips.findIndex((c) => c.id === id);
    if (index >= 0) return { track, clip: track.clips[index], index };
  }
  return null;
}

/** Whether a track takes an asset of this kind. */
export const fits = (t: Track, kind: AssetKind) => (t.kind === "audio") === (kind === "audio");

const sort = (t: Track) => t.clips.sort((a, b) => a.start_ms - b.start_ms);

/** Free stretches of a track, without clip `skip`; the last one never ends. */
export function gaps(t: Track, skip: number | null = null): { from: number; to: number }[] {
  const out: { from: number; to: number }[] = [];
  let at = 0;
  for (const c of t.clips) {
    if (c.id === skip) continue;
    if (c.start_ms > at + EPS) out.push({ from: at, to: c.start_ms });
    at = Math.max(at, endOf(c));
  }
  out.push({ from: at, to: Infinity });
  return out;
}

/** The start nearest to `start` where `len` fits between the clips of a track. */
export function fitStart(t: Track, start: number, len: number, skip: number | null = null): number {
  let best = 0;
  let dist = Infinity;
  for (const g of gaps(t, skip)) {
    if (g.to - g.from < len - EPS) continue;
    const s = Math.max(g.from, Math.min(start, g.to - len));
    if (Math.abs(s - start) < dist) [best, dist] = [s, Math.abs(s - start)];
  }
  return best;
}

export const isFree = (t: Track, start: number, len: number) => Math.abs(fitStart(t, start, len) - start) < EPS;

/** Puts a clip on a track, where it fits nearest to its start. */
export function place(t: Track, c: Clip): Clip {
  c.start_ms = fitStart(t, Math.max(0, c.start_ms), lenOf(c));
  t.clips.push(c);
  sort(t);
  return t.clips.find((x) => x.id === c.id)!;
}

/** Moves clip `id` to `start` on track `to` (which must take its kind), where it fits. */
export function moveClip(p: Project, id: number, to: number, start: number) {
  const f = findClip(p, id);
  const target = p.tracks.find((t) => t.id === to);
  if (!f || !target || target.kind !== f.track.kind) return;
  f.track.clips.splice(f.index, 1);
  f.clip.start_ms = start;
  place(target, f.clip);
}

/** Moves the clips of a track that start at or after `from` by `by`, never over earlier ones. */
function shift(t: Track, from: number, by: number) {
  if (Math.abs(by) < EPS) return;
  const later = t.clips.filter((c) => c.start_ms >= from - EPS);
  if (!later.length) return;
  const before = t.clips.filter((c) => c.start_ms < from - EPS).reduce((m, c) => Math.max(m, endOf(c)), 0);
  const d = Math.max(by, before - Math.min(...later.map((c) => c.start_ms)));
  for (const c of later) c.start_ms += d;
}

/** Pushes clips later until none overlaps the one before. */
function pushApart(t: Track) {
  sort(t);
  let at = 0;
  for (const c of t.clips) {
    if (c.start_ms < at - EPS) c.start_ms = at;
    at = endOf(c);
  }
}

/** Splits every clip of `ids` that plays at `at`, `frame` ms or more from its ends. Returns the new halves. */
export function splitAt(p: Project, ids: number[], at: number, frame: number): number[] {
  const made: number[] = [];
  for (const t of p.tracks) {
    for (const c of [...t.clips]) {
      if (!ids.includes(c.id) || at < c.start_ms + frame - EPS || at > endOf(c) - frame + EPS) continue;
      const cut = c.in_ms + (at - c.start_ms) * c.speed;
      const right: Clip = { ...c, crop: c.crop && { ...c.crop }, id: nextClipId(p), start_ms: at, in_ms: cut };
      c.out_ms = cut;
      t.clips.splice(t.clips.indexOf(c) + 1, 0, right);
      made.push(right.id);
    }
  }
  return made;
}

/** Whether `splitAt` would split any of `ids`. */
export const canSplit = (p: Project, ids: number[], at: number, frame: number) =>
  p.tracks.some((t) => t.clips.some((c) => ids.includes(c.id) && at >= c.start_ms + frame - EPS && at <= endOf(c) - frame + EPS));

/** Removes a clip; `ripple` pulls the later ones of its track forward by its length. */
export function removeClip(p: Project, id: number, ripple: boolean) {
  const f = findClip(p, id);
  if (!f) return;
  f.track.clips.splice(f.index, 1);
  if (ripple) shift(f.track, f.clip.start_ms, -lenOf(f.clip));
}

/** The gap of a track at `at`, if something comes after it. */
export function gapAt(t: Track, at: number): { from: number; to: number } | null {
  return gaps(t).find((g) => at >= g.from - EPS && at < g.to && g.to !== Infinity) ?? null;
}

/** The gap right before a clip. */
export function gapBefore(p: Project, id: number | null): { track: Track; from: number; to: number } | null {
  const f = findClip(p, id);
  if (!f) return null;
  const from = f.index > 0 ? endOf(f.track.clips[f.index - 1]) : 0;
  return f.clip.start_ms > from + EPS ? { track: f.track, from, to: f.clip.start_ms } : null;
}

export const closeGap = (t: Track, from: number, to: number) => shift(t, to, from - to);

/**
 * Drags an end of a clip to `time`. Bounded by the source (`source` ms long, null for a
 * picture) and, without `ripple`, by the neighbours; with it the later clips follow.
 */
export function trimClip(p: Project, id: number, edge: "start" | "end", time: number, source: number | null, ripple: boolean) {
  const f = findClip(p, id);
  if (!f) return;
  const { track, clip: c, index } = f;
  const end = endOf(c);
  if (edge === "end") {
    let to = Math.max(time, c.start_ms + MIN_MS);
    if (source !== null) to = Math.min(to, c.start_ms + (source - c.in_ms) / c.speed);
    const next = track.clips[index + 1];
    if (!ripple && next) to = Math.min(to, next.start_ms);
    c.out_ms = c.in_ms + (to - c.start_ms) * c.speed;
    if (ripple) shift(track, end, to - end);
    return;
  }
  // The most of the source that can be taken back at the front.
  const room = source === null ? Infinity : c.in_ms / c.speed;
  let by = Math.min(time - c.start_ms, end - c.start_ms - MIN_MS);
  by = Math.max(by, -room);
  if (ripple) {
    // It stays where it is and gets shorter (or longer) towards the later clips.
    if (source === null) c.out_ms -= by * c.speed;
    else c.in_ms += by * c.speed;
    shift(track, end, -by);
    return;
  }
  const prev = index > 0 ? endOf(track.clips[index - 1]) : 0;
  by = Math.max(by, prev - c.start_ms);
  c.start_ms += by;
  if (source === null) c.out_ms -= by * c.speed;
  else c.in_ms += by * c.speed;
}

/** Changes a clip's speed. Longer, it pushes the later clips on; shorter, `ripple` pulls them. */
export function setSpeed(p: Project, id: number, speed: number, ripple: boolean) {
  const f = findClip(p, id);
  if (!f) return;
  const end = endOf(f.clip);
  f.clip.speed = speed;
  if (ripple) shift(f.track, end, endOf(f.clip) - end);
  pushApart(f.track);
}

/** Changes how long a picture shows. */
export function setLength(p: Project, id: number, len: number, ripple: boolean) {
  const f = findClip(p, id);
  if (!f) return;
  const end = endOf(f.clip);
  f.clip.out_ms = f.clip.in_ms + Math.max(MIN_MS, len) * f.clip.speed;
  if (ripple) shift(f.track, end, endOf(f.clip) - end);
  pushApart(f.track);
}

/** Copies a clip right after itself, pushing the later ones on if needed. */
export function duplicateClip(p: Project, id: number): number | null {
  const f = findClip(p, id);
  if (!f) return null;
  const copy: Clip = { ...f.clip, crop: f.clip.crop && { ...f.clip.crop }, id: nextClipId(p), start_ms: endOf(f.clip) };
  f.track.clips.splice(f.index + 1, 0, copy);
  pushApart(f.track);
  return copy.id;
}

/** Times a dragged clip sticks to: the start, the playhead, and every other clip's ends. */
export function snapPoints(p: Project, skip: number | null, playhead: number): number[] {
  const out = [0, playhead];
  for (const t of p.tracks) for (const c of t.clips) if (c.id !== skip) out.push(c.start_ms, endOf(c));
  return out;
}

/** Moves `start` so that the start or end of a clip `len` long sits on a point within `reach`. */
export function snapStart(start: number, len: number, points: number[], reach: number): { start: number; at: number | null } {
  let best = { start, at: null as number | null };
  let dist = reach;
  for (const x of points) {
    for (const s of [x, x - len]) {
      const d = Math.abs(s - start);
      if (d < dist && s >= -EPS) [best, dist] = [{ start: Math.max(0, s), at: x }, d];
    }
  }
  return best;
}

/** Even, and within what the renderers take. */
export const evenSize = (n: number) => Math.max(16, Math.min(8192, Math.round(n / 2) * 2));
