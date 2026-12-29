<script lang="ts" module>
  /** How late sound starts after a seek on this device (ms), as found out so far. */
  const lead = { ms: 0 };
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { mediaUrl } from "../api";
  import { audible, audio } from "../audio.svelte";
  import { SteadyFrame } from "../edit/steady.svelte";
  import { prefs } from "../prefs.svelte";
  import type { ProEditor } from "./editor.svelte";
  import { boxOf } from "./layout";
  import { endOf, type Asset, type Clip, type Track } from "./model";

  /** One clip in the preview: its picture where it belongs, its sound, both on the project's clock. */
  let { ed, clip, asset, track, k, z }: { ed: ProEditor; clip: Clip; asset: Asset; track: Track; k: number; z: number } = $props();

  let el = $state<HTMLMediaElement | null>(null);
  let natW = $state(0);
  let natH = $state(0);
  const w = $derived(asset.width || natW);
  const h = $derived(asset.height || natH);
  const box = $derived(w && h && asset.kind !== "audio" ? boxOf(clip, w, h, ed.project.output) : null);

  /** At the very end the last frame stays, like in a player. */
  const at = $derived(Math.min(ed.pos, Math.max(0, ed.total - ed.frameMs / 2)));
  const active = $derived(at >= clip.start_ms && at < endOf(clip));
  const shown = $derived(active && !track.hidden && box !== null);

  $effect(() => {
    if (!el) return;
    el.volume = Math.max(0, Math.min(1, audio.volume * track.volume * clip.volume));
    // Muted here and in the project alike: a hidden track still sounds.
    el.muted = !asset.has_audio || track.muted || clip.muted || !audible(true);
  });
  function setRate(r: number) {
    const v = Math.min(16, Math.max(0.0625, r));
    if (el && Math.abs(el.playbackRate - v) > 0.004) el.playbackRate = v;
  }

  // Seeks are chained: a new one starts when the last has shown its frame, so scrubbing
  // shows frames as fast as the device decodes them. Skimming a picture at rest goes through
  // `steady`, which waits for the frame itself and covers the video meanwhile. Seeks that keep
  // time while playing, and those of clips waiting their turn, are over with `seeked`.
  let cover = $state<HTMLCanvasElement | null>(null);
  const steady = new SteadyFrame(
    () => cover,
    () => ed.frameMs,
    () => landed(),
  );
  /** The seek under way is one of `steady`'s. */
  let skimming = false;
  // Only when the element changes: `asset` is a new object each time the playhead moves, and
  // watching anew drops the seek under way.
  const isVideo = $derived(asset.kind === "video");
  $effect(() => {
    if (el && isVideo) return steady.watch(el as HTMLVideoElement);
  });
  let seeking = false;
  let seekAt = 0;
  let want: number | null = null;

  // Sound files. They start late (WebKit: up to half a second, and it takes a second for the
  // position it tells to settle), then keep time by themselves. So where they are is judged
  // by the furthest of a while, and a seek aims ahead by what the last one was short. Their
  // speed is never nudged: WebKit interrupts the sound for each change.
  const JUDGE_MS = 1300;
  let judgeFrom = 0;
  let furthest = -Infinity;
  /** Seeks since playing began. Two put it as right as the player can tell; more would only
   * chase its errors, and each is heard. */
  let tries = 0;
  function keepSound(src: number, off: number, drift: number) {
    const now = performance.now();
    if (!judgeFrom) [judgeFrom, furthest] = [now, -Infinity];
    // At first it is still where it started, which says nothing.
    if (now - judgeFrom > JUDGE_MS / 2) furthest = Math.max(furthest, off);
    if (now - judgeFrom < JUDGE_MS && Math.abs(off) < 1500) return;
    setRate(clip.speed);
    if (furthest === -Infinity) furthest = off;
    if (Math.abs(furthest) > (tries < 2 ? drift : Math.max(400, drift * 2))) {
      tries++;
      if (Math.abs(furthest) < 800) lead.ms = Math.max(0, Math.min(800, lead.ms - furthest));
      seekTo(Math.min(clip.out_ms - 1, src + lead.ms * clip.speed));
    }
    judgeFrom = 0;
  }
  function seekTo(ms: number) {
    if (!el) return;
    if (seeking && performance.now() - seekAt < 4000) {
      want = ms;
      return;
    }
    want = null;
    if (Math.abs(el.currentTime * 1000 - ms) < 1) return;
    seeking = true;
    seekAt = performance.now();
    skimming = active && !ed.playing && isVideo;
    // Untracked: the cover going up or down is no reason for the effect below to seek again.
    if (skimming) untrack(() => steady.begin(ms));
    el.currentTime = ms / 1000;
  }
  function onSeeked() {
    if (skimming) steady.seeked();
    else landed();
  }
  function landed() {
    seeking = false;
    judgeFrom = 0;
    if (want !== null) seekTo(want);
    if (!seeking) steady.rest();
    ready();
  }
  /** The clock waits for a layer that should be playing but has nothing to show. */
  function ready() {
    // Sound alone catches up by itself; stopping the picture for it would show.
    if (active && ed.playing && el && asset.kind !== "audio" && (seeking || el.readyState < 3) && !el.error) ed.stalled.add(clip.id);
    else ed.stalled.delete(clip.id);
  }

  $effect(() => {
    if (!el) return;
    const drift = prefs.app?.pro.drift_ms ?? 120;
    if (!active) {
      // Not its turn yet: wait on the first frame.
      if (!el.paused) el.pause();
      seekTo(clip.in_ms + 1);
    } else {
      const src = Math.min(clip.out_ms - 1, clip.in_ms + (at - clip.start_ms) * clip.speed);
      if (ed.playing) {
        if (!seeking) {
          // How far ahead of the clock it is, in the project's time. A little is made up by
          // playing slower or faster; a seek stops every layer until it is done.
          const off = (el.currentTime * 1000 - src) / clip.speed;
          if (asset.kind === "audio") keepSound(src, off, drift);
          else if (Math.abs(off) > drift * 4) seekTo(src);
          else {
            // Sound that is heard is changed too little to notice.
            const [near, most] = !el.muted && el.volume > 0 ? [drift / 2, 0.04] : [drift / 4, 0.2];
            setRate(clip.speed * (Math.abs(off) > near ? 1 - Math.max(-most, Math.min(most, off / 600)) : 1));
          }
        }
        if (ed.holding) {
          if (!el.paused) el.pause();
        } else if (el.paused) {
          judgeFrom = tries = 0;
          el.play().catch(() => {});
        }
      } else {
        if (!el.paused) el.pause();
        // The middle of the frame: its very start may show the one before.
        seekTo(Math.min(clip.out_ms - 1, src + 4));
      }
    }
    ready();
  });
  $effect(() => {
    const [id, order] = [clip.id, z];
    ed.clocks.set(id, {
      z: order,
      now: () => (el && active && !el.paused && !seeking && el.readyState >= 3 ? clip.start_ms + (el.currentTime * 1000 - clip.in_ms) / clip.speed : null),
    });
    return () => {
      ed.clocks.delete(id);
      ed.stalled.delete(id);
    };
  });

  const ref = $derived(asset.media_id);
  /** Pictures are previewed as copies no larger than this. */
  const PREVIEW_PX = 2048;
</script>

{#if ref !== null}
  {#if asset.kind === "audio"}
    <audio bind:this={el} src={mediaUrl(ref)} preload="auto" onseeked={onSeeked} oncanplay={ready} onwaiting={ready} onerror={ready}></audio>
  {:else}
    <div
      class="layer"
      class:shown
      style:z-index={z}
      style:width="{(box?.w ?? 0) * k}px"
      style:height="{(box?.h ?? 0) * k}px"
      style:left="{(box?.cx ?? 0) * k}px"
      style:top="{(box?.cy ?? 0) * k}px"
      style:opacity={clip.opacity}
      style:transform="translate(-50%, -50%) rotate({clip.rotate_deg}deg)"
    >
      {#if asset.kind === "video"}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          bind:this={el}
          src={mediaUrl(ref)}
          playsinline
          preload="auto"
          style:width="{(box?.iw ?? 0) * k}px"
          style:height="{(box?.ih ?? 0) * k}px"
          style:left="{(box?.ix ?? 0) * k}px"
          style:top="{(box?.iy ?? 0) * k}px"
          style:transform="translate(-50%, -50%) rotate({clip.turn_deg}deg)"
          onloadedmetadata={(e) => ((natW = e.currentTarget.videoWidth), (natH = e.currentTarget.videoHeight))}
          onseeked={onSeeked}
          onplay={() => !seeking && steady.rest()}
          oncanplay={ready}
          onwaiting={ready}
          onerror={ready}
        ></video>
        <canvas
          bind:this={cover}
          class:off={!steady.covered}
          aria-hidden="true"
          style:width="{(box?.iw ?? 0) * k}px"
          style:height="{(box?.ih ?? 0) * k}px"
          style:left="{(box?.ix ?? 0) * k}px"
          style:top="{(box?.iy ?? 0) * k}px"
          style:transform="translate(-50%, -50%) rotate({clip.turn_deg}deg)"
        ></canvas>
      {:else}
        <img
          src={mediaUrl(ref, PREVIEW_PX)}
          alt=""
          draggable="false"
          style:width="{(box?.iw ?? 0) * k}px"
          style:height="{(box?.ih ?? 0) * k}px"
          style:left="{(box?.ix ?? 0) * k}px"
          style:top="{(box?.iy ?? 0) * k}px"
          style:transform="translate(-50%, -50%) rotate({clip.turn_deg}deg)"
          onload={(e) => {
            const img = e.currentTarget as HTMLImageElement;
            natW = img.naturalWidth;
            natH = img.naturalHeight;
          }}
        />
      {/if}
    </div>
  {/if}
{:else if asset.kind !== "audio" && shown && box}
  <div
    class="layer shown gone"
    style:z-index={z}
    style:width="{box.w * k}px"
    style:height="{box.h * k}px"
    style:left="{box.cx * k}px"
    style:top="{box.cy * k}px"
    style:transform="translate(-50%, -50%) rotate({clip.rotate_deg}deg)"
  >
    <span>{asset.name}</span>
  </div>
{/if}

<style>
  .layer {
    position: absolute;
    overflow: hidden;
    /* Kept laid out: a video that is not drawn at all may not decode. */
    visibility: hidden;
    pointer-events: none;
  }
  .layer.shown {
    visibility: visible;
  }
  .layer canvas.off {
    visibility: hidden;
  }
  .layer video,
  .layer canvas,
  .layer img {
    position: absolute;
    max-width: none;
    object-fit: fill;
  }
  .gone {
    display: grid;
    place-items: center;
    background: repeating-linear-gradient(45deg, #2a1c20 0 12px, #1d1518 12px 24px);
    color: var(--danger);
    font-size: 11px;
    text-align: center;
  }
</style>
