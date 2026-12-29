<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../ui/Icon.svelte";
  import { popFrom } from "../ui/motion";
  import { t } from "../i18n.svelte";

  /**
   * The tag list beside a held finger (experimental: hold to tag). The finger never leaves
   * the viewer: it marks the tag level with it once it moves to the list, scrolls by going
   * above or below it, and the viewer asks for `choice()` when it lets go. The list opens
   * on the left and moves to the side the finger first clearly goes to.
   */
  export interface TagLists {
    /** Tags not on the item, most recently used first. */
    recent: string[];
    /** Every tag; the ones on the item last. */
    all: string[];
    /** The ones on the item. */
    on: Set<string>;
  }
  interface Point {
    x: number;
    y: number;
  }
  let {
    press,
    finger,
    stage,
    lists,
    rows,
    sidePx,
    scrollPx,
  }: { press: Point; finger: Point; stage: { w: number; h: number }; lists: TagLists | null; rows: number; sidePx: number; scrollPx: number } = $props();

  const ROW = 42;
  const HEAD = 30;
  const PAD = 6;
  /** Between the pressed point and the list. */
  const GAP = 30;
  const EDGE = 8;
  const [MIN_W, MAX_W] = [150, 230];
  /** Kept free above and below, so there is always somewhere to pull the list from. */
  const [ABOVE, BELOW] = [84, 104];
  /** Distance past the list's end at which it scrolls fastest. */
  const RAMP = 90;

  type Row = { key: string; top: number; h: number; text: string; tag: boolean; on: boolean };
  const items = $derived.by(() => {
    const out: Row[] = [];
    let top = 0;
    const add = (key: string, text: string, tag: boolean, on = false) => {
      const h = tag ? ROW : HEAD;
      out.push({ key, top, h, text, tag, on });
      top += h;
    };
    if (!lists) return out;
    if (lists.recent.length) {
      add("h:recent", t("viewer.tagsRecent"), false);
      for (const v of lists.recent) add(`r:${v}`, v, true);
    }
    if (lists.all.length) add("h:all", t("viewer.tagsAll"), false);
    for (const v of lists.all) add(`a:${v}`, v, true, lists.on.has(v));
    return out;
  });
  const total = $derived(items.length ? items[items.length - 1].top + items[items.length - 1].h : 0);

  // ---- place
  const room = $derived({ left: press.x - GAP - EDGE, right: stage.w - press.x - GAP - EDGE });
  /** Set once, by the first clear move sideways. */
  let decided = $state<1 | -1 | null>(null);
  const side = $derived(decided ?? (room.left >= MIN_W || room.left >= room.right ? -1 : 1));
  const width = $derived(Math.min(MAX_W, stage.w - EDGE * 2, Math.max(MIN_W, side < 0 ? room.left : room.right)));
  const left = $derived(Math.min(stage.w - EDGE - width, Math.max(EDGE, side < 0 ? press.x - GAP - width : press.x + GAP)));
  const height = $derived(Math.max(ROW * 2, Math.min(ROW * rows + PAD * 2, (items.length ? total : ROW * 2) + PAD * 2, stage.h - ABOVE - BELOW)));
  const top = $derived(Math.max(EDGE, Math.min(press.y - height / 2, stage.h - BELOW - height), Math.min(ABOVE, stage.h - BELOW - height)));

  $effect(() => {
    const dx = finger.x - press.x;
    if (decided === null && Math.abs(dx) >= sidePx) decided = dx < 0 ? -1 : 1;
  });

  // ---- marked tag and scrolling
  let scroll = $state(0);
  const view = $derived(height - PAD * 2);
  const maxScroll = $derived(Math.max(0, total - view));
  /** The finger is over at the list's side (however far above or below it). */
  const reached = $derived(side < 0 ? finger.x < left + width + GAP / 2 : finger.x > left - GAP / 2);
  const past = $derived(finger.y < top ? finger.y - top : finger.y > top + height ? finger.y - top - height : 0);
  const marked = $derived.by(() => {
    if (!reached) return null;
    // Beyond an end, the tag nearest to it on screen stays marked while the list moves.
    const y = Math.min(view - ROW / 2, Math.max(ROW / 2, finger.y - top - PAD)) + scroll;
    const i = items.findIndex((r) => y < r.top + r.h);
    if (i < 0) return items.findLast((r) => r.tag) ?? null;
    if (items[i].tag) return items[i];
    return past !== 0 ? (items[i + 1] ?? null) : null;
  });
  const visible = $derived(items.filter((r) => r.top + r.h > scroll - ROW && r.top < scroll + view + ROW));

  /** The tag under the finger, if any. */
  export function choice(): { tag: string; on: boolean } | null {
    return marked ? { tag: marked.text, on: marked.on } : null;
  }

  onMount(() => {
    let last = performance.now();
    let frame = requestAnimationFrame(function step(now) {
      const dt = Math.min(0.1, (now - last) / 1000);
      last = now;
      if (reached && past !== 0) {
        const speed = scrollPx * Math.min(1, Math.abs(past) / RAMP);
        scroll = Math.min(maxScroll, Math.max(0, scroll + Math.sign(past) * speed * dt));
      }
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  });
</script>

<div class="place" style:width="{width}px" style:height="{height}px" style:transform="translate({left}px, {top}px)">
  <div class="menu" transition:popFrom={{ x: press.x - left, y: press.y - top }} style:transform-origin="{press.x - left}px {press.y - top}px">
    {#if !lists}
      <p><span class="spinner"></span></p>
    {:else if !items.length}
      <p>{t("viewer.tagsNone")}</p>
    {:else}
      <div class="view" role="listbox" aria-label={t("viewer.tags")}>
        <div class="list" style:transform="translateY({-scroll}px)">
          {#each visible as r (r.key)}
            {#if r.tag}
              <div class="row" class:marked={marked?.key === r.key} role="option" aria-selected={r.on} style:top="{r.top}px" style:height="{r.h}px">
                <span>{r.text}</span>
                {#if r.on}<Icon name="check" size={16} stroke={2.4} />{/if}
              </div>
            {:else}
              <div class="head" class:rule={r.top > 0} style:top="{r.top}px" style:height="{r.h}px">{r.text}</div>
            {/if}
          {/each}
        </div>
      </div>
      {#if maxScroll > 0}
        <i class="bar" style:height="{(view / total) * view}px" style:transform="translateY({(scroll / total) * view}px)"></i>
      {/if}
    {/if}
  </div>
</div>

<style>
  .place {
    position: absolute;
    top: 0;
    left: 0;
    z-index: 6;
    pointer-events: none;
    transition:
      transform var(--t-pop) var(--ease),
      width var(--t-pop) var(--ease);
  }
  .menu {
    position: relative;
    height: 100%;
    padding: 6px;
    border-radius: var(--radius-lg);
    border: 1px solid var(--border);
    background: rgb(23 25 31 / 0.95);
    color: var(--fg);
    box-shadow: 0 12px 36px rgb(0 0 0 / 0.5);
  }
  .view {
    position: relative;
    height: 100%;
    overflow: hidden;
    border-radius: var(--radius-md);
  }
  .list {
    will-change: transform;
  }
  .row,
  .head {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
  }
  .row {
    border-radius: var(--radius-md);
    font-size: 14px;
    text-align: left;
    transition: background var(--t-fast) var(--ease);
  }
  .row span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row :global(svg) {
    color: var(--accent);
  }
  .row.marked {
    background: var(--accent);
    color: var(--accent-fg);
  }
  .row.marked :global(svg) {
    color: inherit;
  }
  .head {
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
  }
  .head.rule {
    border-top: 1px solid var(--border);
  }
  .bar {
    position: absolute;
    top: 6px;
    right: 2px;
    width: 3px;
    border-radius: var(--radius-pill);
    background: rgb(255 255 255 / 0.3);
  }
  p {
    display: grid;
    place-items: center;
    height: 100%;
    margin: 0;
    padding: 0 10px;
    color: var(--muted);
    font-size: 12px;
    text-align: center;
  }
</style>
