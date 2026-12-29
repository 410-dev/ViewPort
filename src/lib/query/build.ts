/**
 * Where conditions chosen from the query editor's lists go in the text, and the groups
 * (parentheses) around them. Works on whole pieces of the query, so nothing is ever put in
 * the middle of a word or a condition.
 */
import type { Lang } from "../query";

/** A piece of the query: a condition, a parenthesis, a connective, or stray text. */
export interface Piece {
  kind: "call" | "open" | "close" | "join" | "not" | "other";
  start: number;
  end: number;
  /** A condition whose closing parenthesis is there. */
  closed: boolean;
}

export function pieces(lang: Lang, src: string): Piece[] {
  const out: Piece[] = [];
  const tokens = lang.tokenize(src);
  for (let i = 0; i < tokens.length; i++) {
    const { kind, text, start } = tokens[i];
    const end = start + text.length;
    if (kind === "space") continue;
    if (kind === "field" || kind === "sort") {
      // To its own closing parenthesis, or as far as the text goes.
      let depth = 0;
      let j = i + 1;
      for (; j < tokens.length; j++) {
        if (tokens[j].kind !== "punct") continue;
        if (tokens[j].text === "(") depth++;
        else if (tokens[j].text === ")" && --depth === 0) break;
      }
      const closed = j < tokens.length;
      out.push({ kind: "call", start, end: closed ? tokens[j].start + 1 : src.trimEnd().length, closed });
      i = j;
    } else if (kind === "keyword") out.push({ kind: lang.isNot(text) ? "not" : "join", start, end, closed: true });
    else if (kind === "punct" && text !== ":") out.push({ kind: text === "(" ? "open" : "close", start, end, closed: true });
    else out.push({ kind: "other", start, end, closed: true });
  }
  return out;
}

/** The closing parenthesis of the group opened by `list[i]`, or -1. */
function closeOf(list: Piece[], i: number): number {
  let depth = 0;
  for (let j = i; j < list.length; j++) {
    if (list[j].kind === "open") depth++;
    else if (list[j].kind === "close" && --depth === 0) return j;
  }
  return -1;
}

const ends = (p?: Piece) => !!p && (p.kind === "call" || p.kind === "close" || p.kind === "other");
const begins = (p?: Piece) => !!p && (p.kind === "call" || p.kind === "open" || p.kind === "other" || p.kind === "not");

/** A place a condition can go, and what it takes to connect it there. */
export interface Place {
  at: number;
  /** A connective is needed before it / after it. */
  before: boolean;
  after: boolean;
  /** The condition before it lacks its closing parenthesis. */
  close: boolean;
}

/** The nearest place at or after `caret` where a condition can go. */
export function placeAt(lang: Lang, src: string, caret: number): Place {
  const list = pieces(lang, src);
  // Inside a word or a condition: past it.
  const inside = list.find((p) => p.start < caret && caret < p.end);
  let pos = inside ? inside.end : caret;
  let n = list.findIndex((p) => p.start >= pos);
  if (n < 0) n = list.length;
  // Between "not" and what it negates: past that too, or the "not" would change hands.
  while (n > 0 && list[n - 1].kind === "not" && begins(list[n])) {
    if (list[n].kind === "open") {
      const c = closeOf(list, n);
      n = c < 0 ? list.length : c;
    }
    n = Math.min(list.length, n + 1);
    pos = list[n - 1].end;
  }
  const [prev, next] = [list[n - 1], list[n]];
  const before = ends(prev);
  const after = begins(next);
  const at = before ? prev.end : after ? next.start : Math.max(pos, prev?.end ?? 0);
  return { at, before, after, close: prev?.kind === "call" && !prev.closed };
}

/** Puts `cond` (may still be empty) at `p`, joined by `joiner`; also returns its span. */
export function put(src: string, p: Place, cond: string, joiner: string): { text: string; start: number; end: number } {
  const pre = src.slice(0, p.at);
  const rest = src.slice(p.at);
  const post = rest.trim() ? rest : "";
  const left = (p.close ? ")" : "") + (p.before ? ` ${joiner} ` : pre && !/[\s(]$/.test(pre) ? " " : "");
  const right = !cond ? "" : p.after ? ` ${joiner} ` : post && !/^[\s)]/.test(post) ? " " : "";
  const start = pre.length + left.length;
  return { text: pre + left + cond + right + post, start, end: start + cond.length };
}

/** The innermost group around `pos`. `end` is past its closing parenthesis, null if that is missing. */
export function groupAt(lang: Lang, src: string, pos: number): { start: number; end: number | null; empty: boolean } | null {
  const list = pieces(lang, src);
  const open: number[] = [];
  list.forEach((p, i) => {
    if (p.end > pos) return;
    if (p.kind === "open") open.push(i);
    else if (p.kind === "close") open.pop();
  });
  const i = open.pop();
  if (i === undefined) return null;
  const c = closeOf(list, i);
  return { start: list[i].start, end: c < 0 ? null : list[c].end, empty: i + 1 === (c < 0 ? list.length : c) };
}

/**
 * Parentheses around the conditions a selection touches: whole ones, with their "not".
 * Null when there is nothing to put them around, or a group would be cut in two.
 */
export function wrap(lang: Lang, src: string, from: number, to: number): { text: string; end: number } | null {
  const list = pieces(lang, src);
  let a = list.findIndex((p) => p.end > from);
  let b = list.findLastIndex((p) => p.start < to);
  while (a >= 0 && a <= b && list[a].kind === "join") a++;
  while (b >= a && (list[b].kind === "join" || list[b].kind === "not")) b--;
  if (a < 0 || a > b) return null;
  while (list[a].kind !== "not" && list[a - 1]?.kind === "not") a--;
  let depth = 0;
  for (let i = a; i <= b; i++) {
    if (list[i].kind === "open") depth++;
    else if (list[i].kind === "close" && --depth < 0) return null;
  }
  if (depth) return null;
  const [s, e] = [list[a].start, list[b].end];
  return { text: `${src.slice(0, s)}(${src.slice(s, e)})${src.slice(e)}`, end: e + 2 };
}
