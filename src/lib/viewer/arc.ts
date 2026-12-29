/**
 * Geometry of the rating arc (`RatingArc.svelte`), in stage coordinates.
 *
 * The arc wraps around the held finger, which is its centre: the middle star (3 of 5) is
 * straight beside the finger, higher ratings above it, lower ones below, and 0 (no rating)
 * past the first star. A rating is read from the direction the finger went, so going
 * straight to a star and following the arc both work, at any distance.
 */
export interface Arc {
  /** Centre of the circle the arc is part of: the finger, unless a screen edge is near. */
  cx: number;
  cy: number;
  r: number;
  /** 1: the arc is right of the finger, -1: left. */
  side: 1 | -1;
  max: number;
  /** Finger height minus centre height: not 0 when the screen's edge pushed the arc away. */
  offset: number;
}

/** Angle between the first and the last star, and how far past an end still counts. */
const SPREAD = (112 * Math.PI) / 180;
const PAST_END = (45 * Math.PI) / 180;
/** Half the arc's thickness (CSS px). */
export const HALF = 22;
/** From the arc's middle line out to the middle of the number, and the room that needs. */
const OUTSIDE = 54;
const ROOM = 26;
/** In radii: closer than this the finger has not chosen yet, further away it has left. */
const NEAR = 0.3;
const FAR = 2;

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), Math.max(lo, hi));
/** Above (+) or below (-) the horizontal through the centre. */
const angle = (max: number, v: number) => ((v - (1 + max) / 2) * SPREAD) / (max - 1);

/** Opens an arc for a finger resting at `press`; the exact middle (within a pixel:
 *  stage sizes are rounded) puts it on the left. */
export function openArc(press: { x: number; y: number }, stage: { w: number; h: number }, radius: number, max: number): Arc {
  // From the middle of the screen, the arc and the number beside it still fit.
  const r = Math.min(radius, stage.h * 0.3, Math.max(60, stage.w / 2 - OUTSIDE - ROOM));
  const reach = (v: number) => (r + OUTSIDE) * Math.sin(Math.abs(angle(max, v))) + ROOM;
  const cy = clamp(press.y, reach(max), stage.h - reach(0));
  return { cx: press.x, cy, r, side: press.x < stage.w / 2 - 1 ? 1 : -1, max, offset: press.y - cy };
}

/** Where rating `v` sits on the arc, or `out` px outside it. */
export function arcPoint(a: Arc, v: number, out = 0): { x: number; y: number } {
  const t = angle(a.max, v);
  return { x: a.cx + a.side * (a.r + out) * Math.cos(t), y: a.cy - (a.r + out) * Math.sin(t) };
}

/** Where the number goes for rating `v`: outside the arc, next to it. */
export const arcLabel = (a: Arc, v: number) => arcPoint(a, v, OUTSIDE);

/**
 * The rating (in `step`s) in the finger's direction. `start` while it is still about where
 * it was pressed, null when it went too far or to the side away from the arc.
 */
export function arcValue(a: Arc, finger: { x: number; y: number }, step: number, start: number): number | null {
  const up = a.cy + a.offset - finger.y;
  const across = (finger.x - a.cx) * a.side;
  const dist = Math.hypot(up, across);
  if (dist < a.r * NEAR) return start;
  const t = Math.atan2(up, across);
  const [lo, hi] = [angle(a.max, 0), angle(a.max, a.max)];
  if (dist > a.r * FAR || t < lo - PAST_END || t > hi + PAST_END) return null;
  const v = (clamp(t, lo, hi) * (a.max - 1)) / SPREAD + (1 + a.max) / 2;
  return Math.round(v / step) * step;
}

/** SVG path along the arc from rating 0 to `v`. */
export function arcPath(a: Arc, v: number): string {
  const p = arcPoint(a, 0);
  const q = arcPoint(a, v);
  return `M${p.x} ${p.y}A${a.r} ${a.r} 0 0 ${a.side > 0 ? 0 : 1} ${q.x} ${q.y}`;
}
