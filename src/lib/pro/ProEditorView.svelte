<script lang="ts">
  import { onMount } from "svelte";
  import { thumbUrl, type MediaBrief } from "../api";
  import { onBack } from "../back.svelte";
  import { t } from "../i18n.svelte";
  import { isTyping } from "../keys";
  import { isMobile } from "../platform";
  import { fade, pop, slide } from "../ui/motion";
  import Icon, { type IconName } from "../ui/Icon.svelte";
  import type { ProEditor } from "./editor.svelte";
  import type { AssetKind } from "./model";
  import { closeProject } from "./pro.svelte";
  import ProClip from "./ProClip.svelte";
  import ProExport from "./ProExport.svelte";
  import ProMedia from "./ProMedia.svelte";
  import ProOutput from "./ProOutput.svelte";
  import ProPrefs from "./ProPrefs.svelte";
  import ProTimeline from "./ProTimeline.svelte";
  import ProViewport from "./ProViewport.svelte";

  /**
   * One open project. Wide windows show everything at once (media, picture, settings,
   * tracks). Phones show one pane or two, chosen with icon tabs along the short side of the
   * screen: at the bottom upright, at the right lying down.
   */
  let { ed }: { ed: ProEditor } = $props();

  let W = $state(0);
  let H = $state(0);
  const phone = $derived(isMobile || W < 900 || H < 480);
  const wide = $derived(W > H);

  // ---- phone: panes
  type Pane = "view" | "tracks" | "media" | "prefs" | "output" | "export";
  type Tab = "edit" | Exclude<Pane, "view">;
  const TABS: { key: Tab; icon: IconName; label: () => string }[] = [
    { key: "edit", icon: "preview", label: () => t("pro.tab.edit") },
    { key: "media", icon: "image", label: () => t("pro.tab.media") },
    { key: "tracks", icon: "tracks", label: () => t("pro.tab.tracks") },
    { key: "prefs", icon: "settings", label: () => t("pro.tab.prefs") },
    { key: "output", icon: "projectSettings", label: () => t("pro.tab.output") },
    { key: "export", icon: "render", label: () => t("pro.tab.export") },
  ];
  /** One pane, or two: the first is above (or at the left). */
  let panes = $state<Pane[]>(["view", "tracks"]);
  /** The pane a tab changes while the screen is split. */
  let focus = $state(1);
  /** The user split the screen: tabs then change one half instead of the whole. */
  let split = $state(false);
  const isEdit = $derived(panes.length === 2 && panes.includes("view") && panes.includes("tracks"));
  const isOn = (k: Tab) => (k === "edit" ? isEdit : !isEdit && panes.includes(k as Pane));

  function open(k: Tab) {
    adjusting = false;
    if (k === "edit") {
      panes = ["view", "tracks"];
      focus = 1;
      return;
    }
    if (!split) {
      panes = [k];
      focus = 0;
      return;
    }
    const at = panes.indexOf(k);
    if (at >= 0) focus = at;
    else panes[focus] = k;
  }
  function toggleSplit() {
    split = !split;
    if (split && panes.length === 1) {
      // The picture joins what was there.
      panes = ["view", panes[0]];
      focus = 1;
    } else if (!split && !isEdit) {
      panes = [panes[focus]];
      if (panes[0] === "view") panes = ["view", "tracks"];
      focus = panes.length - 1;
    }
  }
  const swap = () => ((panes = [panes[1], panes[0]]), (focus = 1 - focus));

  /** Side by side only where the height is short: a lying phone, not an unfolded one. */
  const beside = $derived(wide && H < 560);
  let ratio = $state(0.5);
  const KEY = "vp-pro-split";
  try {
    ratio = Number(localStorage.getItem(KEY)) || 0.5;
  } catch {
    // Only a convenience.
  }
  let host = $state<HTMLElement | null>(null);
  function divide(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => {
      const r = host!.getBoundingClientRect();
      ratio = Math.max(0.2, Math.min(0.8, beside ? (m.clientX - r.left) / r.width : (m.clientY - r.top) / r.height));
    };
    const end = () => {
      el.removeEventListener("pointermove", move);
      try {
        localStorage.setItem(KEY, String(ratio));
      } catch {
        // Only a convenience.
      }
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", end, { once: true });
    el.addEventListener("pointercancel", end, { once: true });
  }

  /** The picked clip's settings, over the tracks (phone). */
  let adjusting = $state(false);
  $effect(() => {
    if (ed.selected === null) adjusting = false;
  });

  // ---- wide window
  type Side = "clip" | "output" | "prefs" | "export";
  let side = $state<Side>("clip");
  const SIDES: { key: Side; icon: IconName; label: () => string }[] = [
    { key: "clip", icon: "sliders", label: () => t("pro.tab.clip") },
    { key: "output", icon: "projectSettings", label: () => t("pro.tab.output") },
    { key: "prefs", icon: "settings", label: () => t("pro.tab.prefs") },
    { key: "export", icon: "render", label: () => t("pro.tab.export") },
  ];
  let trackH = $state(300);
  let leftW = $state(300);
  let rightW = $state(310);
  function resize(e: PointerEvent, what: "left" | "right" | "bottom") {
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const [x, y, l, r, b] = [e.clientX, e.clientY, leftW, rightW, trackH];
    const move = (m: PointerEvent) => {
      if (what === "left") leftW = Math.max(220, Math.min(W * 0.4, l + m.clientX - x));
      else if (what === "right") rightW = Math.max(270, Math.min(W * 0.4, r - m.clientX + x));
      else trackH = Math.max(170, Math.min(H - 260, b - m.clientY + y));
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", () => el.removeEventListener("pointermove", move), { once: true });
  }

  // ---- dragging media onto the tracks (mouse)
  let drop = $state<((x: number, y: number, kind: AssetKind) => { track: number | null; at: number } | null) | null>(null);
  let carried = $state<{ item: MediaBrief; kind: AssetKind; x: number; y: number; ok: boolean } | null>(null);
  function carry(e: PointerEvent, item: MediaBrief, kind: AssetKind) {
    const follow = (m: PointerEvent) => (carried = { item, kind, x: m.clientX, y: m.clientY, ok: !!drop?.(m.clientX, m.clientY, kind) });
    follow(e);
    const end = (m: PointerEvent) => {
      window.removeEventListener("pointermove", follow);
      const to = m.type === "pointerup" ? drop?.(m.clientX, m.clientY, kind) : null;
      carried = null;
      if (to) ed.add([item], to);
    };
    window.addEventListener("pointermove", follow);
    window.addEventListener("pointerup", end, { once: true });
    window.addEventListener("pointercancel", end, { once: true });
  }

  // ---- closing and keys
  let closing = $state(false);
  let stuck = $state(false);
  async function close() {
    if (closing) return;
    closing = true;
    stuck = !(await closeProject());
    closing = false;
  }
  $effect(() =>
    onBack(() => {
      if (stuck) stuck = false;
      else if (adjusting) adjusting = false;
      else if (ed.relinking !== null) ed.relinking = null;
      else close();
    }),
  );
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      // A dialog over the editor (choosing a folder, the query editor or filter) has its own keys.
      if (isTyping(e) || document.querySelector(".scrim, .pop-scrim")) return;
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (mod && key === "z") e.shiftKey ? ed.redo() : ed.undo();
      else if (mod && key === "y") ed.redo();
      else if (mod && key === "s") ed.save();
      else if (mod && key === "d") ed.duplicate();
      else if (mod) return;
      else if (e.key === " ") ed.toggle();
      else if (e.key === "ArrowLeft") ed.step(-1);
      else if (e.key === "ArrowRight") ed.step(1);
      else if (e.key === "ArrowUp") ed.jump(-1);
      else if (e.key === "ArrowDown") ed.jump(1);
      else if (e.key === "Home") ed.seek(0);
      else if (e.key === "End") ed.seek(ed.total);
      else if (e.key === "Delete" || e.key === "Backspace") ed.remove();
      else if (key === "s") ed.split();
      else if (e.key === "Escape") ed.selected = null;
      // Whatever is under the editor must not act on keys either.
      else return void e.stopPropagation();
      e.preventDefault();
      e.stopPropagation();
    };
    const onHide = () => {
      if (document.visibilityState !== "hidden") return;
      ed.pause();
      ed.save();
    };
    window.addEventListener("keydown", onKey, { capture: true });
    document.addEventListener("visibilitychange", onHide);
    return () => {
      window.removeEventListener("keydown", onKey, { capture: true });
      document.removeEventListener("visibilitychange", onHide);
    };
  });
</script>

{#snippet head()}
  <button class="icon-btn" onclick={close} disabled={closing} title={t("pro.close")} aria-label={t("pro.close")}><Icon name={phone ? "chevronLeft" : "x"} size={18} /></button>
  <span class="title">{ed.project.name}</span>
  <button class="saved {ed.saveState}" onclick={() => ed.save()} title={ed.saveState === "error" ? ed.saveError : ed.saveState === "saved" ? t("pro.save.saved") : t("pro.save.dirty")} aria-label={t("pro.save.title")}>
    <Icon name={ed.saveState === "error" ? "alert" : ed.saveState === "saved" ? "check" : "save"} size={14} />
  </button>
{/snippet}

{#snippet pane(p: Pane)}
  {#if p === "view"}<ProViewport {ed} handles={!isMobile} />
  {:else if p === "tracks"}<ProTimeline {ed} full={!isEdit} onadjust={() => (adjusting = !adjusting)} onmedia={() => open("media")} />
  {:else if p === "media"}<ProMedia {ed} />
  {:else if p === "prefs"}<ProPrefs {ed} />
  {:else if p === "output"}<ProOutput {ed} onrelink={() => open("media")} />
  {:else}<ProExport {ed} />{/if}
{/snippet}

<div class="pro" class:phone class:wide role="dialog" aria-modal="true" aria-label={t("pro.title")} tabindex="-1" transition:fade bind:clientWidth={W} bind:clientHeight={H}>
  {#if !W}
    <!-- Measured first. -->
  {:else if phone}
    <div class="main">
      <header class="head" class:slim={beside}>{@render head()}</header>
      <div class="panes" class:beside bind:this={host}>
        {#each panes as p, i (p)}
          {#if i === 1}
            <div class="divider" role="separator" aria-orientation={beside ? "vertical" : "horizontal"} onpointerdown={divide}><i></i></div>
          {/if}
          <div
            class="pane"
            class:focus={split && panes.length === 2 && focus === i}
            style:flex={panes.length === 2 ? `${i === 0 ? ratio : 1 - ratio} 1 0` : "1 1 0"}
            role="presentation"
            onpointerdowncapture={() => (focus = i)}
          >
            {@render pane(p)}
            {#if p === "tracks" && adjusting && ed.sel}
              <div class="sheet" transition:slide={{ y: 30 }}><ProClip {ed} onclose={() => (adjusting = false)} /></div>
            {/if}
          </div>
        {/each}
      </div>
    </div>
    <nav class="tabs" aria-label={t("pro.title")}>
      {#each TABS as x (x.key)}
        <button class:on={isOn(x.key)} onclick={() => open(x.key)} title={x.label()} aria-label={x.label()} aria-pressed={isOn(x.key)}><Icon name={x.icon} size={21} /></button>
      {/each}
      <span class="line"></span>
      <button class="tool" class:on={split} onclick={toggleSplit} title={t("pro.split")} aria-label={t("pro.split")} aria-pressed={split}><Icon name={beside ? "split2v" : "split2"} size={20} /></button>
      <!-- Always there, so that splitting does not move the tabs. -->
      <button class="tool" disabled={panes.length < 2} onclick={swap} title={t("pro.swap")} aria-label={t("pro.swap")}><Icon name="swap" size={18} /></button>
    </nav>
  {:else}
    <header class="head">{@render head()}</header>
    <div class="desk" style:grid-template-columns="{leftW}px minmax(0, 1fr) {rightW}px" style:grid-template-rows="minmax(0, 1fr) {trackH}px">
      <div class="cell"><ProMedia {ed} ondrag={carry} /><span class="grab right" role="separator" aria-orientation="vertical" onpointerdown={(e) => resize(e, "left")}></span></div>
      <div class="cell"><ProViewport {ed} handles /></div>
      <div class="cell side">
        <span class="grab left" role="separator" aria-orientation="vertical" onpointerdown={(e) => resize(e, "right")}></span>
        <div class="seg icons sides">
          {#each SIDES as x (x.key)}
            <button class:on={side === x.key} onclick={() => (side = x.key)} title={x.label()} aria-label={x.label()}><Icon name={x.icon} size={16} /></button>
          {/each}
        </div>
        <div class="fill">
          {#if side === "clip"}<ProClip {ed} />
          {:else if side === "output"}<ProOutput {ed} onrelink={() => {}} />
          {:else if side === "prefs"}<ProPrefs {ed} />
          {:else}<ProExport {ed} />{/if}
        </div>
      </div>
      <div class="cell bottom">
        <span class="grab top" role="separator" aria-orientation="horizontal" onpointerdown={(e) => resize(e, "bottom")}></span>
        <ProTimeline {ed} bind:drop />
      </div>
    </div>
  {/if}

  {#if carried}
    <div class="carried" class:ok={carried.ok} style:left="{carried.x}px" style:top="{carried.y}px">
      {#if carried.kind === "audio"}<Icon name="music" size={20} />{:else}<img src={thumbUrl(carried.item.id)} alt="" />{/if}
    </div>
  {/if}

  {#if stuck}
    <div class="scrim" out:fade role="presentation">
      <div class="dialog confirm" out:pop role="alertdialog" aria-modal="true" aria-labelledby="pro-stuck">
        <header><h2 id="pro-stuck">{t("pro.stuck.title")}</h2></header>
        <div class="body"><p class="text">{ed.saveError}</p></div>
        <footer>
          <button class="btn ghost" onclick={() => (stuck = false)}>{t("common.cancel")}</button>
          <span class="grow"></span>
          <button class="btn danger" onclick={() => closeProject(true)}>{t("pro.stuck.discard")}</button>
          <button class="btn primary" onclick={() => ((stuck = false), close())}>{t("pro.stuck.retry")}</button>
        </footer>
      </div>
    </div>
  {/if}
</div>

<style>
  .pro {
    position: fixed;
    inset: 0;
    /* Over the viewer and its editor, under dialogs. */
    z-index: 38;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    outline: none;
  }
  .pro.phone.wide {
    flex-direction: row;
  }
  .main {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .head {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 44px;
    padding: 0 8px;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
  }
  .head.slim {
    height: 34px;
  }
  .title {
    flex: 1;
    min-width: 0;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .saved {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--warn);
    transition: color var(--t-med) var(--ease);
  }
  .saved.saved {
    color: var(--ok);
  }
  .saved.error {
    color: var(--danger);
  }
  .panes {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .panes.beside {
    flex-direction: row;
  }
  .pane {
    position: relative;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
  .pane.focus::after {
    content: "";
    position: absolute;
    inset: 0;
    z-index: 9;
    box-shadow: inset 0 0 0 1.5px var(--accent-line);
    pointer-events: none;
  }
  .divider {
    position: relative;
    z-index: 10;
    flex-shrink: 0;
    display: grid;
    place-items: center;
    height: 9px;
    background: var(--border);
    touch-action: none;
    cursor: ns-resize;
  }
  /* A finger needs more than the line. */
  .divider::before {
    content: "";
    position: absolute;
    inset: -7px 0;
  }
  .divider i {
    width: 34px;
    height: 3px;
    border-radius: 3px;
    background: var(--faint);
  }
  .beside .divider {
    width: 9px;
    height: auto;
    cursor: ew-resize;
  }
  .beside .divider::before {
    inset: 0 -7px;
  }
  .beside .divider i {
    width: 3px;
    height: 34px;
  }
  .sheet {
    position: absolute;
    inset: 40px 0 0;
    z-index: 7;
    border-top: 1px solid var(--border-strong);
    box-shadow: var(--shadow);
  }
  .tabs {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-around;
    height: 54px;
    padding: 0 4px;
    background: var(--surface);
    border-top: 1px solid var(--border);
  }
  .wide .tabs {
    flex-direction: column;
    width: 54px;
    height: auto;
    padding: 4px 0;
    border-top: 0;
    border-left: 1px solid var(--border);
  }
  .tabs button {
    position: relative;
    display: grid;
    place-items: center;
    width: 46px;
    height: 44px;
    min-height: 0;
    padding: 0;
    border: 0;
    border-radius: 14px;
    background: transparent;
    color: var(--muted);
    transition:
      color var(--t-fast) var(--ease),
      background var(--t-med) var(--ease),
      transform var(--t-fast) var(--ease);
  }
  .wide .tabs button {
    flex: 0 1 44px;
  }
  .tabs button:active {
    transform: scale(0.9);
  }
  .tabs .on {
    color: var(--accent);
    background: var(--accent-soft);
  }
  .tabs .tool {
    width: 38px;
  }
  .tabs .tool:disabled {
    color: var(--faint);
  }
  .line {
    width: 1px;
    height: 22px;
    background: var(--border-strong);
  }
  .wide .line {
    width: 22px;
    height: 1px;
  }

  .desk {
    flex: 1;
    min-height: 0;
    display: grid;
    gap: 1px;
    background: var(--border);
  }
  .cell {
    position: relative;
    min-width: 0;
    min-height: 0;
    background: var(--surface);
  }
  .side {
    display: flex;
    flex-direction: column;
  }
  .sides {
    margin: 8px 10px;
  }
  .sides button {
    flex: 1;
    height: 28px;
  }
  .fill {
    flex: 1;
    min-height: 0;
  }
  .bottom {
    grid-column: 1 / -1;
  }
  .grab {
    position: absolute;
    z-index: 11;
    touch-action: none;
  }
  .grab.left,
  .grab.right {
    top: 0;
    bottom: 0;
    width: 9px;
    cursor: col-resize;
  }
  .grab.left {
    left: -5px;
  }
  .grab.right {
    right: -5px;
  }
  .grab.top {
    left: 0;
    right: 0;
    top: -5px;
    height: 9px;
    cursor: row-resize;
  }
  .carried {
    position: fixed;
    z-index: 20;
    display: grid;
    place-items: center;
    width: 92px;
    height: 62px;
    margin: 8px;
    border-radius: 9px;
    overflow: hidden;
    background: var(--surface-3);
    color: #35b27c;
    opacity: 0.6;
    box-shadow: var(--shadow);
    pointer-events: none;
    transition: opacity var(--t-fast) var(--ease);
  }
  .carried.ok {
    opacity: 1;
    outline: 2px solid var(--accent);
  }
  .carried img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .grow {
    flex: 1;
  }
</style>
