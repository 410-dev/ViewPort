/**
 * Geometry of the rating arc (`RatingArc.svelte`), in stage coordinates.
 *
 * The arc bulges around the held finger on the side with more room. A rating is read from
 * how high the finger is: the mark is always level with it, so moving along the arc and
 * moving straight up or down beside it (without covering it) both work, and nothing jumps
 * when the arc opens because it is placed with the current rating level with the finger.
 */
export interface Arc {
  /** Centre of the circle the arc is part of. */
  cx: number;
  cy: number;
  r: number;
  /** 1: the arc is right of the finger, -1: left. */
  side: 1 | -1;
  max: number;
  /** Finger height minus mark height: not 0 when the screen's edge pushed the arc away. */
  offset: number;
}

/** Half the angle the arc spans. */
const SPAN = (62 * Math.PI) / 180;
/** Room above the arc for the number, and around it for its own thickness. */
const HEAD = 92;
const FOOT = 40;
/** How far the finger may stray, in radii, before letting go changes nothing. */
const PAST_END = 0.8;
const AWAY = 0.8;
const ACROSS = 1.7;

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), Math.max(lo, hi));
const angle = (max: number, v: number) => -SPAN + (2 * SPAN * v) / max;

/** Opens an arc for a finger resting at `press`; the exact middle puts it on the left. */
export function openArc(press: { x: number; y: number }, stage: { w: number; h: number }, radius: number, value: number, max: number): Arc {
  const r = Math.min(radius, stage.w * 0.4, stage.h * 0.3);
  const side = press.x < stage.w / 2 ? 1 : -1;
  const reach = r * Math.sin(SPAN);
  const level = press.y + r * Math.sin(angle(max, value));
  const cy = clamp(level, HEAD + reach, stage.h - FOOT - reach);
  return { cx: press.x, cy, r, side, max, offset: level - cy };
}

/** Where rating `v` sits on the arc. */
export function arcPoint(a: Arc, v: number): { x: number; y: number } {
  const t = angle(a.max, v);
  return { x: a.cx + a.side * a.r * Math.cos(t), y: a.cy - a.r * Math.sin(t) };
}

/** The rating (in `step`s) level with the finger, or null when it has strayed too far. */
export function arcValue(a: Arc, finger: { x: number; y: number }, step: number): number | null {
  const up = a.cy + a.offset - finger.y;
  const across = (finger.x - a.cx) * a.side;
  const reach = a.r * Math.sin(SPAN);
  if (Math.abs(up) > reach + a.r * PAST_END || across < -a.r * AWAY || across > a.r * ACROSS) return null;
  const t = Math.asin(clamp(up / a.r, -Math.sin(SPAN), Math.sin(SPAN)));
  return Math.round((((t + SPAN) / (2 * SPAN)) * a.max) / step) * step;
}

/** SVG path along the arc from rating 0 to `v`. */
export function arcPath(a: Arc, v: number): string {
  const p = arcPoint(a, 0);
  const q = arcPoint(a, v);
  return `M${p.x} ${p.y}A${a.r} ${a.r} 0 0 ${a.side > 0 ? 0 : 1} ${q.x} ${q.y}`;
}
