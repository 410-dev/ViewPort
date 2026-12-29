/** Where a clip's picture lands in the output frame (the renderers do the same sums). */
import { rotatedSize } from "../edit/geometry";
import type { Clip, Output } from "./model";

export interface Box {
  /** The cropped picture, in output pixels, before it is turned. */
  w: number;
  h: number;
  /** Its centre. */
  cx: number;
  cy: number;
  /** The whole picture inside it: size, and centre from the box's top left. */
  iw: number;
  ih: number;
  ix: number;
  iy: number;
}

export function boxOf(c: Clip, width: number, height: number, out: Output): Box {
  const [bw, bh] = rotatedSize(width, height, c.turn_deg);
  const k = c.crop ?? { x: 0, y: 0, w: 1, h: 1 };
  const [cw, ch] = [bw * k.w, bh * k.h];
  const f = Math.min(out.width / cw, out.height / ch) * c.scale;
  return {
    w: cw * f,
    h: ch * f,
    cx: c.x * out.width,
    cy: c.y * out.height,
    iw: width * f,
    ih: height * f,
    ix: (0.5 - k.x) * bw * f,
    iy: (0.5 - k.y) * bh * f,
  };
}

/** Scale at which the clip covers the whole output frame, unturned. */
export function coverScale(c: Clip, width: number, height: number, out: Output): number {
  const b = boxOf({ ...c, scale: 1 }, width, height, out);
  return Math.max(out.width / b.w, out.height / b.h);
}

/** Whether output point (`px`, `py`) is on the clip. */
export function hits(c: Clip, b: Box, px: number, py: number, slop = 0): boolean {
  const r = (-c.rotate_deg * Math.PI) / 180;
  const [dx, dy] = [px - b.cx, py - b.cy];
  const x = dx * Math.cos(r) - dy * Math.sin(r);
  const y = dx * Math.sin(r) + dy * Math.cos(r);
  return Math.abs(x) <= b.w / 2 + slop && Math.abs(y) <= b.h / 2 + slop;
}
