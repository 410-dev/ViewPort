<script lang="ts">
  import { t } from "../i18n.svelte";

  /** "Pro" speeding off to the right: continues the edit as a Pro project. */
  let { onclick, busy = false }: { onclick: () => void; busy?: boolean } = $props();
</script>

<button class="pro" class:busy {onclick} disabled={busy} title={t("pro.send")} aria-label={t("pro.send")}>
  <svg viewBox="0 0 80 36" width="80" height="36" aria-hidden="true">
    <defs>
      <clipPath id="pro-pill"><rect x="4" y="5" width="54" height="26" rx="13" /></clipPath>
    </defs>
    <rect class="shell" width="80" height="36" rx="18" />
    <g clip-path="url(#pro-pill)">
      <rect class="pill" x="4" y="5" width="54" height="26" />
      <!-- Slanted stripes, fading in towards the arrow. -->
      <g class="stripes">
        <path d="M42.4 5h4L39.4 31h-4z" opacity="0.3" />
        <path d="M49 5h4L46 31h-4z" opacity="0.55" />
        <path d="M55.6 5h4L52.6 31h-4z" opacity="0.85" />
      </g>
    </g>
    <text x="12" y="22.6">Pro</text>
    <path class="arrow" d="M63.6 12.9c0-1 1.1-1.7 2-1.1l6.6 5.1c.8.6.8 1.7 0 2.3l-6.6 5.1c-.9.6-2-.1-2-1.1z" />
  </svg>
</button>

<style>
  .pro {
    flex-shrink: 0;
    display: block;
    height: 36px;
    padding: 0;
    border: 0;
    border-radius: 999px;
    background: none;
    transition:
      transform var(--t-fast) var(--ease),
      filter var(--t-fast) var(--ease);
  }
  .pro:hover:not(:disabled) {
    filter: brightness(1.1);
  }
  .pro:active:not(:disabled) {
    transform: scale(0.95);
  }
  .pro:focus-visible {
    outline: 2px solid var(--accent-line);
    outline-offset: 2px;
  }
  svg {
    display: block;
  }
  .shell {
    fill: var(--accent);
  }
  .pill {
    fill: color-mix(in srgb, var(--accent) 62%, #0b0d14);
  }
  .stripes {
    fill: color-mix(in srgb, var(--accent) 45%, #fff);
    transition: transform var(--t-pop) var(--ease);
  }
  .pro:hover .stripes {
    transform: translateX(2px);
  }
  text {
    fill: var(--accent-fg);
    font: 700 13px var(--font-ui);
    letter-spacing: 0.01em;
  }
  .arrow {
    fill: var(--accent-fg);
  }
  .busy .stripes {
    animation: run 700ms linear infinite;
  }
  @keyframes run {
    from {
      transform: translateX(-6.6px);
    }
    to {
      transform: translateX(0);
    }
  }
</style>
