/**
 * Keeps a video's picture steady while it is sought over and over (skimming).
 *
 * `seeked` says the video is at the new position, not that its frame is on screen, and a
 * player may present a frame from before the seek once more after it has begun. Starting the
 * next seek on `seeked` could so drop the new frame and leave (or bring back) an old one.
 * Here a seek is over when its own frame has been presented, and while seeking a canvas over
 * the video shows only such frames, whatever the video itself shows in between.
 */

/** After `seeked`: how long the frame may take. None comes when it is the one already shown. */
const FRAME_WAIT_MS = 150;
/** The video has this long to catch up behind the canvas before it is uncovered. */
const SETTLE_MS = 200;
/** Frame times are off the position asked for by a few frames (reordering, edit lists). */
const NEAR_FRAMES = 4;
const NEAR_MS = 150;

export class SteadyFrame {
  /** The canvas is up. */
  covered = $state(false);
  #video: HTMLVideoElement | null = null;
  #canvas: () => HTMLCanvasElement | null;
  #frameMs: () => number;
  #landed: () => void;
  /** The position being sought (ms), and the frame last presented, also when that began (s). */
  #want: number | null = null;
  #last = -1;
  #before = -1;
  #wait: ReturnType<typeof setTimeout> | undefined;
  #hide: ReturnType<typeof setTimeout> | undefined;

  /** `landed` runs when a seek's frame has been shown (or none is to be expected). */
  constructor(canvas: () => HTMLCanvasElement | null, frameMs: () => number, landed: () => void) {
    this.#canvas = canvas;
    this.#frameMs = frameMs;
    this.#landed = landed;
  }

  /** Follows the frames `video` presents; returns how to stop. */
  watch(video: HTMLVideoElement): () => void {
    this.#video = video;
    let handle = 0;
    const next = () => {
      handle = video.requestVideoFrameCallback((_now, meta) => {
        next();
        this.#frame(meta.mediaTime);
      });
    };
    if (this.#tells) next();
    return () => {
      if (this.#tells) video.cancelVideoFrameCallback(handle);
      clearTimeout(this.#wait);
      clearTimeout(this.#hide);
      this.#want = null;
      this.#video = null;
      this.covered = false;
    };
  }

  /** The video tells which frames it presents (old WebViews do not). */
  get #tells() {
    return !!this.#video && "requestVideoFrameCallback" in this.#video;
  }

  /** Call right before the video is sent to `ms`: what it shows now stays on screen. */
  begin(ms: number) {
    clearTimeout(this.#hide);
    clearTimeout(this.#wait);
    if (!this.covered && this.#draw()) this.covered = true;
    this.#want = ms;
    this.#before = this.#last;
  }

  /** The video's `seeked` event. */
  seeked() {
    if (this.#want === null) return;
    clearTimeout(this.#wait);
    this.#wait = setTimeout(
      () => {
        // Not the time asked for, but not the old frame either: a video with few frames.
        if (!this.#tells || this.#last !== this.#before) this.#draw();
        this.#land();
      },
      this.#tells ? FRAME_WAIT_MS : 34,
    );
  }

  /** No more seeks for now: the video takes over once it has settled (at once if playing). */
  rest() {
    clearTimeout(this.#hide);
    if (this.#video && !this.#video.paused) this.covered = false;
    else this.#hide = setTimeout(() => (this.covered = false), SETTLE_MS);
  }

  #frame(time: number) {
    this.#last = time;
    if (this.#want === null || Math.abs(time * 1000 - this.#want) > Math.max(NEAR_MS, NEAR_FRAMES * this.#frameMs())) return;
    this.#draw();
    this.#land();
  }

  #land() {
    clearTimeout(this.#wait);
    this.#want = null;
    this.#landed();
  }

  /** Copies the video's picture, no larger than it is shown. */
  #draw(): boolean {
    const [v, c] = [this.#video, this.#canvas()];
    if (!v || !c || v.readyState < 2 || !v.videoWidth) return false;
    const k = Math.min(1, (Math.max(1, v.offsetWidth) * devicePixelRatio) / v.videoWidth);
    const [w, h] = [Math.round(v.videoWidth * k), Math.round(v.videoHeight * k)];
    if (c.width !== w || c.height !== h) [c.width, c.height] = [w, h];
    const ctx = c.getContext("2d");
    if (!ctx) return false;
    // Videos may be see-through.
    ctx.clearRect(0, 0, w, h);
    ctx.drawImage(v, 0, 0, w, h);
    return true;
  }
}
