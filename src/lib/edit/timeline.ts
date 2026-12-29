/** Time axis of the cut timeline: what part of the result it shows, ticks, and finger input. */

/** Part of the result on screen (ms). */
export interface Span {
  from: number;
  len: number;
}

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** The part `len` long that has time `at` at fraction `frac` of its width, kept within the result. */
export function spanAround(at: number, frac: number, len: number, total: number): Span {
  const l = Math.min(len, total);
  return { from: clamp(at - frac * l, 0, total - l), len: l };
}

/** Between two lengths, evenly in zoom factor rather than in time (`k` 0..1). */
export const mixLen = (a: number, b: number, k: number) => (a > 0 && b > 0 ? a * (b / a) ** k : b);

/** How far outside the shown part things are still drawn, in %: keeps their edges off screen. */
const OVER = 4;

/** Where `[from, from + len)` lands in the shown part, in % of the width; null when outside. */
export function place(from: number, len: number, view: Span): { left: number; width: number } | null {
  if (view.len <= 0) return null;
  const a = ((from - view.from) / view.len) * 100;
  const l = Math.max(-OVER, a);
  const r = Math.min(100 + OVER, a + (len / view.len) * 100);
  return r > l ? { left: l, width: r - l } : null;
}

/**
 * Follows `x` with `slack` px of play: movements back and forth within it are ignored, and a
 * drag one way is followed without steps (that far behind).
 */
export const follow = (held: number, x: number, slack: number) => clamp(held, x - slack, x + slack);

/** Labelled steps of the ruler with the plain ticks between them (ms). */
const STEPS: [number, number][] = [
  [100, 20], [200, 50], [500, 100], [1000, 200], [2000, 500], [5000, 1000], [10_000, 2000], [15_000, 5000],
  [30_000, 5000], [60_000, 10_000], [120_000, 30_000], [300_000, 60_000], [600_000, 120_000], [900_000, 300_000],
  [1_800_000, 300_000], [3_600_000, 600_000], [7_200_000, 1_800_000], [21_600_000, 3_600_000],
];

export interface Tick {
  at: number;
  left: number;
  /** Time shown; the ticks between labels have none. */
  label: string | null;
}

export function tickLabel(ms: number, step: number): string {
  const s = Math.round(ms / 100) / 10;
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = step < 1000 ? (s % 60).toFixed(1).padStart(4, "0") : String(Math.floor(s % 60)).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

/** Ticks of the shown part, labels at least `minPx` apart on a track `width` px wide. */
export function ticks(view: Span, width: number, minPx: number): Tick[] {
  if (view.len <= 0 || width <= 0) return [];
  const need = (view.len / width) * minPx;
  const [step, minor] = STEPS.find(([s]) => s >= need) ?? STEPS[STEPS.length - 1];
  const out: Tick[] = [];
  const end = view.from + view.len;
  for (let k = Math.ceil(view.from / minor - 1e-6); k * minor <= end + 1e-6; k++) {
    const at = k * minor;
    out.push({ at, left: ((at - view.from) / view.len) * 100, label: at % step === 0 ? tickLabel(at, step) : null });
  }
  return out;
}

/** Length of video one picture covers so that it is at least `minPx` wide: doubling steps, so
 * a small change of scale keeps the same pictures. */
export function tileStep(len: number, width: number, minPx: number): number {
  let step = 250;
  if (width > 0) while (step < (len / width) * minPx) step *= 2;
  return step;
}
