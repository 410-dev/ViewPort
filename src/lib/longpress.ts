/**
 * iOS WebViews send no `contextmenu` event for a long press, which is what every view uses
 * to start a selection or open a menu (Android and right clicks send it). This sends one
 * when a finger rests on an element for `ui.long_press_ms`. As on Android, a press that
 * something answered does not click when the finger leaves.
 */
import { prefs } from "./prefs.svelte";

/** Movement (px) that makes a press a scroll or a drag. */
const SLOP = 10;

export function startLongPress(): () => void {
  let press: { id: number; x: number; y: number; timer: ReturnType<typeof setTimeout> } | null = null;
  let answered = false;

  const end = () => {
    if (press) clearTimeout(press.timer);
    press = null;
  };
  const down = (e: PointerEvent) => {
    // A second finger: a pinch, not a press.
    const first = !press;
    end();
    answered = false;
    if (e.pointerType !== "touch" || !e.isPrimary || !first) return;
    const target = e.target as Element | null;
    // Text fields keep the system's own long press (selection, paste).
    if (!target || target.closest("input, textarea, [contenteditable]")) return;
    const { clientX, clientY } = e;
    press = {
      id: e.pointerId,
      x: clientX,
      y: clientY,
      timer: setTimeout(() => {
        press = null;
        if (!target.isConnected) return;
        answered = !target.dispatchEvent(
          new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true, view: window, clientX, clientY, button: 2 }),
        );
      }, prefs.app?.ui.long_press_ms || 450),
    };
  };
  const move = (e: PointerEvent) => {
    if (press && e.pointerId === press.id && Math.hypot(e.clientX - press.x, e.clientY - press.y) > SLOP) end();
  };
  const click = (e: MouseEvent) => {
    if (!answered) return;
    answered = false;
    e.preventDefault();
    e.stopImmediatePropagation();
  };

  const on = { capture: true, passive: true };
  window.addEventListener("pointerdown", down, on);
  window.addEventListener("pointermove", move, on);
  window.addEventListener("pointerup", end, on);
  window.addEventListener("pointercancel", end, on);
  window.addEventListener("click", click, { capture: true });
  return () => {
    end();
    window.removeEventListener("pointerdown", down, on);
    window.removeEventListener("pointermove", move, on);
    window.removeEventListener("pointerup", end, on);
    window.removeEventListener("pointercancel", end, on);
    window.removeEventListener("click", click, { capture: true });
  };
}
