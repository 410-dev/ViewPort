import { getCurrentWindow } from "@tauri-apps/api/window";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";

/** iPadOS WebViews call themselves a Mac; Macs have no touch screen, so touch points tell them apart. */
const isIPad = /iPad/i.test(ua) || (/Macintosh/i.test(ua) && navigator.maxTouchPoints > 1);
/** Phones and tablets: no extra windows there; split view replaces them. */
export const isMobile = isIPad || /Android|iPhone|iPod/i.test(ua);
/** Android: native folder dialogs are missing (see `pick.svelte.ts`) and there is a back button. */
export const isAndroid = /Android/i.test(ua);

/** iPhone and iPad: folders outside the app through the Files picker, the photo library as a source. */
export const isIOS = isMobile && !isAndroid;

let label: string | null = null;
/** Label of this window: `main`, `viewer-N` or `library-N`. */
export function windowLabel(): string {
  if (label === null) {
    try {
      label = getCurrentWindow().label;
    } catch {
      label = "main";
    }
  }
  return label;
}
