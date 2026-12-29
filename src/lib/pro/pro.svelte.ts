/** Opens projects: one at a time per window, over whatever is showing (`ProHost.svelte`). */
import { api, asCmdError, type EditSpec, type MediaBrief, type ProjectRow } from "../api";
import { t } from "../i18n.svelte";
import { prefs } from "../prefs.svelte";
import { broadcast } from "../sync";
import { toast } from "../toast.svelte";
import { rotatedSize } from "../edit/geometry";
import { ProEditor, loadAsset, wholeFps } from "./editor.svelte";
import * as M from "./model";

export const pro = $state<{ editor: ProEditor | null; opening: boolean }>({ editor: null, opening: false });

/** The Pro editor is turned on in the settings. */
export const proOn = () => prefs.app?.pro.enabled ?? false;

export async function openProject(uid: string): Promise<boolean> {
  if (pro.opening) return false;
  pro.opening = true;
  try {
    await closeProject();
    const { project, missing } = await api.projectLoad(uid);
    pro.editor = new ProEditor(project, missing);
    return true;
  } catch (e) {
    toast(asCmdError(e).message, "alert");
    return false;
  } finally {
    pro.opening = false;
  }
}

/** Saves and closes the open project. False (still open) when it could not be saved. */
export async function closeProject(force = false): Promise<boolean> {
  const e = pro.editor;
  if (!e) return true;
  e.pause();
  if (!(await e.save()) && !force) return false;
  e.dispose();
  pro.editor = null;
  return true;
}

async function create(p: M.Project): Promise<boolean> {
  try {
    const uid = await api.projectSave(p);
    broadcast("projects");
    return await openProject(uid);
  } catch (e) {
    toast(asCmdError(e).message, "alert");
    return false;
  }
}

const defaults = (): M.Output => {
  const c = prefs.app!.pro;
  return { width: M.evenSize(c.width), height: M.evenSize(c.height), fps: c.fps, background: "#000000" };
};

/** A name no project has yet: "Project 3". */
const freshName = (rows: ProjectRow[]) => {
  const names = new Set(rows.map((r) => r.name));
  let n = rows.length + 1;
  while (names.has(t("pro.untitled", { n }))) n++;
  return t("pro.untitled", { n });
};

export async function newProject(items: number[] = []) {
  const rows = await api.projectList().catch(() => []);
  if ((await create(M.emptyProject(freshName(rows), defaults()))) && items.length) await pro.editor?.add(items.map((id) => ({ id })));
}

/** Projects that were started from item `id`, last changed first. */
export const projectsOf = async (id: number) => (await api.projectList().catch(() => [])).filter((r) => !r.error && r.origin === id);

/** A project from what the simple editor holds: its blocks, crop, rotation and speed. */
export async function projectFromEdit(brief: MediaBrief, blocks: { a: number; b: number }[], spec: EditSpec): Promise<boolean> {
  try {
    const { asset, fps } = await loadAsset(brief.id);
    const p = M.emptyProject(brief.name.replace(/\.[^.]+$/, ""), defaults());
    p.assets.push({ ...asset, id: 1 });
    p.origin = 1;
    if (asset.width && asset.height) {
      const [bw, bh] = rotatedSize(asset.width, asset.height, spec.rotate_deg);
      p.output.width = M.evenSize(bw * (spec.crop?.w ?? 1));
      p.output.height = M.evenSize(bh * (spec.crop?.h ?? 1));
    }
    p.output.fps = wholeFps(fps) ?? p.output.fps;
    const track = M.addTrack(p, "visual");
    let at = 0;
    for (const x of blocks) {
      const c = M.newClip(track.clips.length + 1, 1, at, 0);
      Object.assign(c, { in_ms: x.a, out_ms: x.b, speed: spec.speed, turn_deg: spec.rotate_deg, crop: spec.crop && { ...spec.crop } });
      track.clips.push(c);
      at = M.endOf(c);
    }
    return await create(p);
  } catch (e) {
    toast(asCmdError(e).message, "alert");
    return false;
  }
}
