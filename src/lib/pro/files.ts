import { prefs } from "../prefs.svelte";

/** Query matching the sound files of `pro.audio_extensions`. */
export function audioQuery(): string {
  const exts = (prefs.app?.pro.audio_extensions ?? []).map((e) => e.trim().replace(/^\./, "").toLowerCase()).filter((e) => /^[a-z0-9]+$/.test(e));
  return exts.length ? `(${exts.map((e) => `ext(is:${e})`).join(" OR ")})` : "(type(nonmedia) AND type(image))";
}

/** What the library's own listing adds to a query while the Pro editor is on: files other
 * than pictures and videos have a browser of their own, unless the library records them itself. */
export function libraryFilter(mediaOnly: boolean, recordsAll: boolean): string | null {
  const p = prefs.app?.pro;
  if (!mediaOnly && (recordsAll || !p?.enabled)) return null;
  return p?.enabled && p.show_audio ? `(NOT type(nonmedia) OR ${audioQuery()})` : "NOT type(nonmedia)";
}
