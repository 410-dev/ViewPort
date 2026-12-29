/** The render under way. It goes on when the export tab, or the whole editor, is closed. */
import { api, asCmdError } from "../api";
import { t } from "../i18n.svelte";
import { broadcast } from "../sync";
import { toast } from "../toast.svelte";
import type { Project } from "./model";

class Render {
  busy = $state(false);
  error = $state("");
  /** The item the last render made. */
  done = $state<number | null>(null);

  async run(project: Project, source: number, folder: string, name: string) {
    this.busy = true;
    this.error = "";
    this.done = null;
    try {
      this.done = await api.projectRender(project, source, folder, name);
      toast(t("pro.render.done"));
      renderedListeners.forEach((f) => f());
      broadcast("media");
    } catch (e) {
      const err = asCmdError(e);
      if (err.code !== "cancelled") this.error = err.code === "no_ffmpeg" ? t("edit.noVideo") : err.message;
    } finally {
      this.busy = false;
    }
  }
}

export const render = new Render();
/** Told when a new video is in the library (`broadcast` only reaches other windows). */
export const renderedListeners = new Set<() => void>();
