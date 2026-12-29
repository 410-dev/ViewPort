<script lang="ts">
  import { ICONS } from "../ui/Icon.svelte";
  import { popFrom } from "../ui/motion";
  import { t } from "../i18n.svelte";
  import { arcLabel, arcPath, arcPoint, HALF, type Arc } from "./arc";

  /**
   * Stars on an arc around a held finger, with the rating outside it (experimental: swipe up
   * and hold). It only draws: the viewer follows the finger. `value` null: the finger is
   * too far away, and letting go changes nothing.
   */
  let { arc, press, value, start, width }: { arc: Arc; press: { x: number; y: number }; value: number | null; start: number; width: number } = $props();

  const uid = $props.id();
  const shown = $derived(value ?? start);
  const stars = $derived(Array.from({ length: arc.max }, (_, i) => ({ n: i + 1, ...arcPoint(arc, i + 1) })));
  const zero = $derived(arcPoint(arc, 0));
  const knob = $derived(arcPoint(arc, shown));
  const label = $derived(arcLabel(arc, shown));
  /** The number stays on screen beside an edge. */
  const labelX = $derived(Math.min(width - 30, Math.max(30, label.x)));
</script>

<div class="arc" class:far={value === null} transition:popFrom={press} style:transform-origin="{press.x}px {press.y}px" style:--thick="{HALF * 2}px">
  <svg width="100%" height="100%" aria-hidden="true">
    <defs><clipPath id="{uid}-half"><rect width="12" height="24" /></clipPath></defs>
    <path class="track" d={arcPath(arc, arc.max)} />
    {#if shown > 0}<path class="fill" d={arcPath(arc, shown)} />{/if}
    <circle class="zero" class:on={shown === 0} cx={zero.x} cy={zero.y} r="4" />
    {#each stars as s (s.n)}
      <g transform="translate({s.x - 12} {s.y - 12})">
        <path class="star" d={ICONS.star} />
        {#if shown >= s.n}<path class="star on" d={ICONS.star} />
        {:else if shown >= s.n - 0.5}<path class="star on" d={ICONS.star} clip-path="url(#{uid}-half)" />{/if}
      </g>
    {/each}
    <circle class="knob" cx={knob.x} cy={knob.y} r="19" />
  </svg>
  <div class="label tabular" role="status" style:transform="translate({labelX}px, {label.y}px) translate(-50%, -50%)">
    {#if value === null}<small>{t("viewer.rateCancel")}</small>{:else}{shown}{/if}
  </div>
</div>

<style>
  .arc {
    position: absolute;
    inset: 0;
    z-index: 6;
    pointer-events: none;
  }
  .arc > svg {
    display: block;
    overflow: visible;
    transition: opacity var(--t-med) var(--ease);
  }
  .far > svg {
    opacity: 0.45;
  }
  path,
  circle {
    fill: none;
  }
  .track {
    stroke: rgb(20 22 28 / 0.82);
    stroke-width: var(--thick);
    stroke-linecap: round;
  }
  .fill {
    stroke: rgb(245 179 1 / 0.22);
    stroke-width: var(--thick);
    stroke-linecap: round;
  }
  .star {
    stroke: #8b90a0;
    stroke-width: 1.75;
    stroke-linejoin: round;
  }
  .star.on {
    stroke: #f5b301;
    fill: #f5b301;
  }
  .zero {
    fill: #8b90a0;
  }
  .zero.on {
    fill: #fff;
  }
  .knob {
    stroke: #fff;
    stroke-width: 2.5;
  }
  .label {
    position: absolute;
    top: 0;
    left: 0;
    display: grid;
    place-items: center;
    min-width: 48px;
    height: 40px;
    padding: 0 8px;
    border-radius: var(--radius-pill);
    background: rgb(20 22 28 / 0.88);
    color: #fff;
    font-size: 22px;
    font-weight: 700;
    white-space: nowrap;
    transition: transform var(--t-fast) var(--ease);
  }
  .label small {
    font-size: 13px;
    font-weight: 600;
  }
</style>
