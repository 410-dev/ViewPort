<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { ProEditor } from "./editor.svelte";

  /** How the editor behaves, for every project on this device (also in the app's settings). */
  let { ed }: { ed: ProEditor } = $props();
  const c = $derived(ed.conf);
  type Toggle = "ripple" | "snap" | "hold_zoom";
  const num = (v: string, min: number, max: number, old: number) => {
    const n = Number(v);
    return v.trim() && Number.isFinite(n) ? Math.max(min, Math.min(max, n)) : old;
  };
</script>

{#snippet toggle(key: Toggle, label: string, help: string)}
  <div class="row">
    <span class="text"><b>{label}</b><small>{help}</small></span>
    <button class="switch" class:on={c[key]} role="switch" aria-checked={c[key]} aria-label={label} onclick={() => ed.set(key, !c[key])}></button>
  </div>
{/snippet}

<div class="pane">
  <h3>{t("pro.tab.prefs")}</h3>
  <div class="card">
    {@render toggle("ripple", t("set.pro.ripple"), t("set.pro.ripple.help"))}
    {@render toggle("snap", t("set.pro.snap"), t("set.pro.snap.help"))}
  </div>
  <div class="card">
    {@render toggle("hold_zoom", t("set.pro.holdZoom"), t("set.pro.holdZoom.help"))}
    <div class="row" class:off={!c.hold_zoom}>
      <span class="text"><b>{t("set.pro.holdZoomSecs")}</b></span>
      <input type="range" min="1" max="60" step="1" disabled={!c.hold_zoom} value={Math.min(60, c.hold_zoom_secs)} aria-label={t("set.pro.holdZoomSecs")} oninput={(e) => ed.set("hold_zoom_secs", Number(e.currentTarget.value))} />
      <span class="field"
        ><input
          class="input num"
          type="number"
          min="1"
          max="600"
          disabled={!c.hold_zoom}
          value={c.hold_zoom_secs}
          aria-label={t("set.pro.holdZoomSecs")}
          onchange={(e) => ((ed.set("hold_zoom_secs", num(e.currentTarget.value, 1, 600, c.hold_zoom_secs))), (e.currentTarget.value = String(c.hold_zoom_secs)))}
        />s</span
      >
    </div>
  </div>
  <div class="card">
    <div class="row">
      <span class="text"><b>{t("set.pro.imageSecs")}</b></span>
      <span class="field"
        ><input
          class="input num"
          type="number"
          min="0.1"
          max="600"
          step="0.5"
          value={c.image_secs}
          aria-label={t("set.pro.imageSecs")}
          onchange={(e) => (ed.set("image_secs", num(e.currentTarget.value, 0.1, 600, c.image_secs)), (e.currentTarget.value = String(c.image_secs)))}
        />s</span
      >
    </div>
  </div>
</div>

<style>
  .pane {
    height: 100%;
    overflow-y: auto;
    padding: 14px 14px 20px;
    background: var(--surface);
  }
  h3 {
    margin: 0 2px 10px;
    font-size: 14px;
  }
  .card {
    margin-bottom: 10px;
    border-radius: var(--radius-lg);
    background: var(--surface-2);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 48px;
    padding: 8px 14px;
    transition: opacity var(--t-med) var(--ease);
  }
  .row + .row {
    border-top: 1px solid var(--border);
  }
  .row.off {
    opacity: 0.45;
  }
  .text {
    flex: 1;
    min-width: 0;
  }
  b {
    display: block;
    font-weight: 500;
  }
  small {
    display: block;
    color: var(--muted);
    font-size: 11.5px;
  }
  .row > input[type="range"] {
    flex: 1;
    min-width: 60px;
    accent-color: var(--accent);
  }
  .field {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
  }
  .num {
    width: 66px;
    text-align: right;
    background: var(--surface-3);
  }
  .switch:not(.on) {
    background: var(--border-strong);
  }
</style>
