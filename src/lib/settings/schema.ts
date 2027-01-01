/**
 * Settings panel layout as data. Each field points at a path in the bundle settings
 * (`bundle`) or the device settings (`app`); the panel renders and saves them. Adding a
 * setting means adding the Rust field (vp-core/settings.rs) and one entry here.
 */
import type { AppSettings } from "../api";
import type { Key } from "../i18n.svelte";
import type { IconName } from "../ui/Icon.svelte";

export type Target = "bundle" | "app";

interface Base {
  path: string;
  target: Target;
  label: Key;
  help?: Key;
}

export type Field =
  | (Base & { kind: "toggle" })
  | (Base & { kind: "number"; min?: number; max?: number; step?: number; scale?: number; unit?: string })
  | (Base & { kind: "select"; options: { value: string; label: Key | { raw: string } }[] })
  | (Base & { kind: "text"; placeholder?: string })
  | (Base & { kind: "list"; placeholder?: string })
  | (Base & { kind: "color" })
  | (Base & { kind: "columns" })
  | { kind: "custom"; id: "cache" | "ffmpeg" | "heif" | "log" | "lock" | "analysis_sources" | "scheduler"; label?: Key };

export interface Group {
  title?: Key;
  note?: Key;
  fields: Field[];
}

export interface Section {
  id: string;
  icon: IconName;
  title: Key;
  groups: Group[];
}

const MB = 1024 ** 2;
const GB = 1024 ** 3;

const app = (f: Omit<Base, "target">) => ({ ...f, target: "app" as const });
const bundle = (f: Omit<Base, "target">) => ({ ...f, target: "bundle" as const });

const key = (path: string, label: Key): Field => ({ kind: "list", ...bundle({ path: `keys.${path}`, label }) });

/** Sections and groups that show only while a setting of this device is on. */
export const ONLY_WITH: Record<string, (app: AppSettings) => boolean> = {
  pro: (a) => a.pro.enabled,
};

/** Settings that tune a feature, hidden until the switch at the given path (device settings) is on. */
export const TUNES: Record<string, string> = {
  "experimental.rating_hold_ms": "experimental.swipe_hold_rating",
  "experimental.rating_arc_px": "experimental.swipe_hold_rating",
  "experimental.tag_recent": "experimental.hold_tags",
  "experimental.tag_rows": "experimental.hold_tags",
  "experimental.tag_side_px": "experimental.hold_tags",
  "experimental.tag_scroll_px": "experimental.hold_tags",
  "experimental.tag_confirm_remove": "experimental.hold_tags",
};

/** Touch gestures: settings with no effect on desktops. */
export const MOBILE_ONLY = new Set(["experimental.swipe_hold_rating", "experimental.hold_tags"]);

/** Settings that only matter on iPhone and iPad. */
export const IOS_ONLY = new Set(["hardware.photo_copies_bytes", "ui.long_press_ms"]);

/** Settings with no effect on phones and tablets (WebView switches, windows, tray, FFmpeg). */
export const DESKTOP_ONLY = new Set([
  "privacy.panic_hide",
  // Phones never zoom the page.
  "ui.page_zoom",
  "ui.page_zoom_step",
  "ui.page_zoom_in_keys",
  "ui.page_zoom_out_keys",
  "ui.page_zoom_reset_keys",
  // Phones show analysis results but do not run the models.
  "ml.runtime_path",
  "ml.providers",
  "ml.device_id",
  "ml.threads",
  "ml.max_edge_px",
  "ml.model_dirs",
  "ml.auto_analyze",
  "ml.priority_items",
  "ml.decode_workers",
  "ml.batch_size",
  "privacy.restore_shortcut",
  "privacy.tray_icon",
  "windows.new_width",
  "windows.new_height",
  "hardware.gpu",
  "hardware.gpu_rasterization",
  "hardware.zero_copy",
  "hardware.ffmpeg_hwaccel",
  "hardware.video_encode",
  "hardware.encoders",
  "playback.ffmpeg_path",
  // Phones decode HEIF with the OS.
  "decoders.heif_offer",
  "decoders.heif_download_urls",
]);

export const SECTIONS: Section[] = [
  {
    id: "general",
    icon: "globe",
    title: "set.general",
    groups: [
      {
        title: "set.language",
        fields: [
          { kind: "select", ...app({ path: "ui.locale", label: "set.uiLocale", help: "set.uiLocale.help" }), options: [] },
          { kind: "select", ...app({ path: "ui.query_locale", label: "set.queryLocale", help: "set.queryLocale.help" }), options: [] },
        ],
      },
      {
        title: "set.startup",
        fields: [
          { kind: "toggle", ...app({ path: "reopen_last_bundle", label: "set.reopen", help: "set.reopen.help" }) },
          { kind: "toggle", ...app({ path: "hide_missing_recent", label: "start.hideMissing" }) },
          { kind: "number", ...bundle({ path: "general.autosave_debounce_ms", label: "set.autosaveDelay" }), min: 0, step: 100, unit: "ms" },
          { kind: "number", ...bundle({ path: "general.encrypted_save_cost_factor", label: "set.encSaveFactor", help: "set.encSaveFactor.help" }), min: 1, max: 200, step: 1, unit: "×" },
          { kind: "number", ...bundle({ path: "general.encrypted_save_max_defer_secs", label: "set.encSaveDefer", help: "set.encSaveDefer.help" }), min: 0, max: 600, step: 5, unit: "s" },
        ],
      },
      {
        title: "set.log",
        note: "set.log.note",
        fields: [
          { kind: "custom", id: "log" },
          { kind: "number", ...app({ path: "log.max_bytes", label: "set.logMax" }), min: 1, max: 64, step: 1, scale: MB, unit: "MB" },
          { kind: "number", ...app({ path: "log.slow_view_ms", label: "set.slowView", help: "set.slowView.help" }), min: 0, max: 10000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "log.slow_db_ms", label: "set.slowDb", help: "set.slowDb.help" }), min: 0, max: 60000, step: 100, unit: "ms" },
        ],
      },
      {
        title: "set.export",
        fields: [{ kind: "toggle", ...app({ path: "export.keep_dates", label: "set.exportKeepDates", help: "set.exportKeepDates.help" }) }],
      },
      {
        title: "set.stats",
        fields: [
          { kind: "number", ...bundle({ path: "stats.half_life_days", label: "set.halfLife", help: "set.halfLife.help" }), min: 1, step: 1, unit: "d" },
          { kind: "number", ...bundle({ path: "stats.min_view_ms", label: "set.minView" }), min: 0, step: 100, unit: "ms" },
        ],
      },
    ],
  },
  {
    id: "appearance",
    icon: "palette",
    title: "set.appearance",
    groups: [
      {
        fields: [
          {
            kind: "select",
            ...app({ path: "ui.theme", label: "set.theme" }),
            options: [
              { value: "dark", label: "set.theme.dark" },
              { value: "light", label: "set.theme.light" },
              { value: "system", label: "set.theme.system" },
            ],
          },
          { kind: "color", ...app({ path: "ui.accent", label: "set.accent" }) },
          { kind: "toggle", ...app({ path: "ui.reduce_motion", label: "set.reduceMotion" }) },
          { kind: "number", ...app({ path: "ui.toast_ms", label: "set.toastMs", help: "set.toastMs.help" }), min: 500, step: 500, unit: "ms" },
          { kind: "number", ...app({ path: "ui.toast_max", label: "set.toastMax" }), min: 1, max: 10, step: 1 },
          { kind: "toggle", ...app({ path: "viewer.edit_timeline_thumbs", label: "set.timelineThumbs", help: "set.timelineThumbs.help" }) },
        ],
      },
      {
        title: "set.fonts",
        note: "set.fonts.note",
        fields: [
          { kind: "text", ...app({ path: "ui.font_ui", label: "set.fontUi" }), placeholder: "Segoe UI, Malgun Gothic" },
          { kind: "text", ...app({ path: "ui.font_editor", label: "set.fontEditor", help: "set.fontEditor.help" }), placeholder: "—" },
          { kind: "number", ...app({ path: "ui.font_size", label: "set.fontSize" }), min: 11, max: 20, step: 1, unit: "px" },
        ],
      },
      {
        title: "set.pageZoom.group",
        fields: [
          { kind: "number", ...app({ path: "ui.page_zoom", label: "set.pageZoom", help: "set.pageZoom.help" }), min: 50, max: 200, step: 10, unit: "%" },
          { kind: "number", ...app({ path: "ui.page_zoom_step", label: "set.pageZoomStep" }), min: 1, max: 50, step: 1, unit: "%" },
          { kind: "list", ...app({ path: "ui.page_zoom_in_keys", label: "set.pageZoomIn" }) },
          { kind: "list", ...app({ path: "ui.page_zoom_out_keys", label: "set.pageZoomOut" }) },
          { kind: "list", ...app({ path: "ui.page_zoom_reset_keys", label: "set.pageZoomReset" }) },
        ],
      },
    ],
  },
  {
    id: "browse",
    icon: "grid",
    title: "set.browse",
    groups: [
      {
        title: "set.views",
        fields: [
          {
            kind: "select",
            ...app({ path: "ui.view_mode", label: "set.viewMode" }),
            options: [
              { value: "grid", label: "view.grid" },
              { value: "list", label: "view.list" },
              { value: "tree", label: "view.tree" },
            ],
          },
          { kind: "toggle", ...app({ path: "ui.recursive", label: "set.recursive", help: "set.recursive.help" }) },
          { kind: "toggle", ...app({ path: "ui.media_only", label: "set.mediaOnly", help: "set.mediaOnly.help" }) },
          { kind: "number", ...app({ path: "ui.search_debounce_ms", label: "set.searchDelay" }), min: 0, max: 2000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "ui.scan_refresh_ms", label: "set.scanRefresh", help: "set.scanRefresh.help" }), min: 250, max: 60000, step: 250, unit: "ms" },
          { kind: "number", ...app({ path: "ui.scan_refresh_cost_factor", label: "set.scanRefreshFactor", help: "set.scanRefreshFactor.help" }), min: 1, max: 50, step: 1, unit: "×" },
          { kind: "number", ...app({ path: "ui.suggest_limit", label: "set.suggestLimit" }), min: 1, max: 200, step: 1 },
          { kind: "number", ...app({ path: "ui.value_list_limit", label: "set.valueListLimit", help: "set.valueListLimit.help" }), min: 10, max: 5000, step: 10 },
          {
            kind: "number",
            ...app({ path: "ui.long_press_ms", label: "set.longPress", help: "set.longPress.help" }),
            min: 200,
            step: 50,
            unit: "ms",
          },
          {
            kind: "number",
            ...app({ path: "ui.source_check_secs", label: "set.sourceCheck", help: "set.sourceCheck.help" }),
            min: 0,
            max: 600,
            step: 1,
            unit: "s",
          },
          { kind: "text", ...bundle({ path: "grid.default_sort", label: "set.defaultSort", help: "set.defaultSort.help" }) },
        ],
      },
      {
        title: "set.grid",
        fields: [
          { kind: "toggle", ...bundle({ path: "grid.show_names", label: "set.showNames" }) },
          { kind: "number", ...bundle({ path: "grid.folder_preview", label: "set.folderPreview", help: "set.folderPreview.help" }), min: 0, max: 4, step: 1 },
          { kind: "number", ...bundle({ path: "grid.min_tile_px", label: "set.minTile" }), min: 48, max: 400, step: 8, unit: "px" },
          { kind: "number", ...bundle({ path: "grid.max_tile_px", label: "set.maxTile" }), min: 96, max: 1024, step: 8, unit: "px" },
          { kind: "number", ...bundle({ path: "grid.reorder_hold_ms", label: "set.reorderHold", help: "set.reorderHold.help" }), min: 100, max: 2000, step: 50, unit: "ms" },
          { kind: "number", ...bundle({ path: "grid.overscan_rows", label: "set.overscan", help: "set.overscan.help" }), min: 0, max: 20, step: 1 },
        ],
      },
      {
        title: "set.listTree",
        fields: [
          { kind: "number", ...app({ path: "ui.row_px", label: "set.rowHeight" }), min: 22, max: 56, step: 2, unit: "px" },
          { kind: "columns", ...app({ path: "ui.columns", label: "set.columns" }) },
        ],
      },
    ],
  },
  {
    id: "preview",
    icon: "eye",
    title: "set.preview",
    groups: [
      {
        fields: [
          { kind: "toggle", ...app({ path: "ui.preview_autoplay", label: "set.previewAutoplay" }) },
          { kind: "number", ...app({ path: "ui.preview_delay_ms", label: "set.previewDelay", help: "set.previewDelay.help" }), min: 0, max: 2000, step: 50, unit: "ms" },
          {
            kind: "number",
            ...app({ path: "ui.preview_max_bytes", label: "set.previewMax", help: "set.previewMax.help" }),
            min: 0,
            step: 10,
            scale: MB,
            unit: "MB",
          },
        ],
      },
    ],
  },
  {
    id: "playback",
    icon: "play",
    title: "set.playback",
    groups: [
      {
        fields: [
          { kind: "number", ...bundle({ path: "playback.seek_step_secs", label: "set.seekStep" }), min: 1, step: 1, unit: "s" },
          { kind: "number", ...bundle({ path: "playback.seek_back_secs", label: "set.seekBack" }), min: 1, step: 1, unit: "s" },
        ],
      },
      {
        title: "set.compat",
        fields: [
          { kind: "custom", id: "ffmpeg" },
          {
            kind: "select",
            ...bundle({ path: "playback.fallback_mode", label: "set.fallback" }),
            options: [
              { value: "auto", label: "set.fallback.auto" },
              { value: "always", label: "set.fallback.always" },
              { value: "never", label: "set.fallback.never" },
            ],
          },
          { kind: "toggle", ...bundle({ path: "playback.suggest_conversion", label: "set.suggestConvert" }) },
          { kind: "text", ...bundle({ path: "playback.ffmpeg_path", label: "set.ffmpegPath", help: "set.ffmpegPath.help" }), placeholder: "auto" },
        ],
      },
    ],
  },
  {
    id: "audio",
    icon: "volume",
    title: "set.audio",
    groups: [
      {
        note: "set.audio.note",
        fields: [
          { kind: "toggle", ...app({ path: "audio.start_muted", label: "set.startMuted", help: "set.startMuted.help" }) },
          { kind: "toggle", ...app({ path: "audio.focus_only", label: "set.focusOnly", help: "set.focusOnly.help" }) },
        ],
      },
    ],
  },
  {
    id: "privacy",
    icon: "eyeOff",
    title: "set.privacy",
    groups: [
      {
        note: "set.privacy.note",
        fields: [
          { kind: "list", ...app({ path: "privacy.panic_keys", label: "set.panicKeys", help: "set.panicKeys.help" }) },
          { kind: "number", ...app({ path: "privacy.panic_double_ms", label: "set.panicDouble", help: "set.panicDouble.help" }), min: 150, max: 1500, step: 50, unit: "ms" },
          { kind: "toggle", ...app({ path: "privacy.panic_mute", label: "set.panicMute" }) },
          { kind: "toggle", ...app({ path: "privacy.panic_hide", label: "set.panicHide" }) },
          { kind: "text", ...app({ path: "privacy.restore_shortcut", label: "set.restoreShortcut", help: "set.restoreShortcut.help" }), placeholder: "CommandOrControl+Shift+Space" },
          { kind: "toggle", ...app({ path: "privacy.tray_icon", label: "set.trayIcon", help: "set.trayIcon.help" }) },
        ],
      },
    ],
  },
  {
    id: "windows",
    icon: "columns",
    title: "set.windows",
    groups: [
      {
        title: "set.split",
        fields: [
          { kind: "number", ...app({ path: "windows.max_viewer_panes", label: "set.maxPanes" }), min: 1, max: 3, step: 1 },
          {
            kind: "select",
            ...app({ path: "windows.split_layout", label: "set.splitLayout" }),
            options: [
              { value: "auto", label: "set.splitLayout.auto" },
              { value: "columns", label: "set.splitLayout.columns" },
              { value: "rows", label: "set.splitLayout.rows" },
            ],
          },
          { kind: "number", ...app({ path: "windows.switch_at_percent", label: "set.switchAt", help: "set.switchAt.hint" }), min: 60, max: 99, step: 1, unit: "%" },
          { kind: "number", ...app({ path: "windows.switch_main_percent", label: "set.switchMain" }), min: 60, max: 99, step: 1, unit: "%" },
          { kind: "number", ...app({ path: "windows.close_at_percent", label: "set.closeAt", help: "set.closeAt.hint" }), min: 60, max: 100, step: 1, unit: "%" },
          { kind: "number", ...app({ path: "windows.switch_anim_ms", label: "set.switchAnim" }), min: 0, max: 2000, step: 20, unit: "ms" },
        ],
      },
      {
        title: "set.newWindows",
        note: "set.newWindows.note",
        fields: [
          { kind: "number", ...app({ path: "windows.new_width", label: "set.newWidth" }), min: 480, step: 20, unit: "px" },
          { kind: "number", ...app({ path: "windows.new_height", label: "set.newHeight" }), min: 360, step: 20, unit: "px" },
        ],
      },
    ],
  },
  {
    id: "viewer",
    icon: "eye",
    title: "set.viewer",
    groups: [
      {
        title: "set.immersive",
        note: "set.immersive.note",
        fields: [{ kind: "toggle", ...app({ path: "viewer.immersive_on_fullscreen", label: "set.immersiveOnFullscreen" }) }],
      },
      {
        title: "set.zoom",
        fields: [
          { kind: "number", ...app({ path: "viewer.zoom_step", label: "set.zoomStep" }), min: 1.05, max: 3, step: 0.05, unit: "×" },
          { kind: "number", ...app({ path: "viewer.max_zoom", label: "set.maxZoom" }), min: 1.5, max: 32, step: 0.5, unit: "×" },
          { kind: "number", ...app({ path: "viewer.double_click_zoom", label: "set.doubleClickZoom" }), min: 1.25, max: 16, step: 0.25, unit: "×" },
          { kind: "toggle", ...app({ path: "viewer.wheel_zoom", label: "set.wheelZoom" }) },
          { kind: "toggle", ...app({ path: "viewer.show_name", label: "set.showName" }) },
          { kind: "toggle", ...app({ path: "viewer.show_nav_buttons", label: "set.showNavButtons", help: "set.showNavButtons.help" }) },
          { kind: "toggle", ...app({ path: "viewer.tap_to_advance", label: "set.tapAdvance", help: "set.tapAdvance.help" }) },
          { kind: "toggle", ...app({ path: "viewer.swipe_favorite_up", label: "set.swipeFavoriteUp", help: "set.swipeFavoriteUp.help" }) },
          { kind: "toggle", ...app({ path: "viewer.swipe_favorite_down", label: "set.swipeFavoriteDown", help: "set.swipeFavoriteDown.help" }) },
          { kind: "toggle", ...app({ path: "viewer.pull_close", label: "set.pullClose", help: "set.pullClose.help" }) },
          { kind: "number", ...app({ path: "viewer.pull_close_threshold", label: "set.pullCloseThreshold", help: "set.pullCloseThreshold.help" }), min: 20, max: 80, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...app({ path: "viewer.pull_close_min_scale", label: "set.pullCloseMinScale" }), min: 10, max: 90, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...app({ path: "viewer.hold_rate", label: "set.holdRate", help: "set.holdRate.help" }), min: 0.25, max: 8, step: 0.25, unit: "×" },
          { kind: "number", ...app({ path: "viewer.hold_ms", label: "set.holdMs" }), min: 150, max: 2000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "viewer.rate_min", label: "set.rateMin" }), min: 0.0625, max: 1, step: 0.0625, unit: "×" },
          { kind: "number", ...app({ path: "viewer.rate_max", label: "set.rateMax" }), min: 1, max: 16, step: 0.25, unit: "×" },
          { kind: "number", ...app({ path: "viewer.double_tap_ms", label: "set.doubleTap", help: "set.doubleTap.help" }), min: 120, max: 800, step: 20, unit: "ms" },
          { kind: "number", ...app({ path: "viewer.swipe_threshold", label: "set.swipeThreshold", help: "set.swipeThreshold.help" }), min: 5, max: 60, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...app({ path: "viewer.swipe_ms", label: "set.swipeMs" }), min: 0, max: 1000, step: 20, unit: "ms" },
          { kind: "number", ...app({ path: "viewer.brief_window", label: "set.briefWindow", help: "set.briefWindow.help" }), min: 1, max: 500, step: 1 },
          { kind: "number", ...app({ path: "viewer.display_copy_workers", label: "set.copyWorkers", help: "set.copyWorkers.help" }), min: 1, max: 8, step: 1 },
          { kind: "number", ...app({ path: "viewer.display_max_px", label: "set.displayMax", help: "set.displayMax.help" }), min: 0, max: 16384, step: 256, unit: "px" },
          { kind: "toggle", ...app({ path: "viewer.fit_screen", label: "set.fitScreen", help: "set.fitScreen.help" }) },
          { kind: "number", ...app({ path: "viewer.display_quality", label: "set.displayQuality" }), min: 1, max: 100, step: 1 },
          { kind: "list", ...app({ path: "viewer.convert_image_extensions", label: "set.convertImageExt", help: "set.convertImageExt.help" }) },
          { kind: "number", ...app({ path: "viewer.load_retries", label: "set.loadRetries", help: "set.loadRetries.help" }), min: 0, max: 10, step: 1 },
          { kind: "number", ...app({ path: "viewer.load_retry_ms", label: "set.loadRetryMs" }), min: 100, max: 10000, step: 100, unit: "ms" },
          { kind: "number", ...app({ path: "viewer.frame_quality", label: "set.frameQuality", help: "set.frameQuality.help" }), min: 1, max: 100, step: 1 },
          { kind: "number", ...app({ path: "viewer.edit_quality", label: "set.editQuality", help: "set.editQuality.help" }), min: 1, max: 100, step: 1 },
          { kind: "toggle", ...app({ path: "viewer.edit_live_scrub", label: "set.editLiveScrub", help: "set.editLiveScrub.help" }) },
          { kind: "number", ...app({ path: "viewer.edit_fallback_fps", label: "set.editFallbackFps", help: "set.editFallbackFps.help" }), min: 1, max: 240, step: 1 },
          { kind: "number", ...app({ path: "viewer.edit_undo_quiet_ms", label: "set.editUndoQuiet", help: "set.editUndoQuiet.help" }), min: 50, max: 5000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "viewer.edit_undo_steps", label: "set.editUndoSteps" }), min: 1, max: 10000, step: 10 },
          { kind: "number", ...app({ path: "viewer.edit_seek_back_secs", label: "set.editSeekBack" }), min: 0.5, max: 60, step: 0.5, unit: "s" },
          { kind: "number", ...app({ path: "viewer.edit_seek_secs", label: "set.editSeek" }), min: 0.5, max: 60, step: 0.5, unit: "s" },
        ],
      },
      {
        title: "set.timeline",
        note: "set.timeline.note",
        fields: [
          { kind: "number", ...app({ path: "viewer.edit_zoom_secs", label: "set.editZoomSecs", help: "set.editZoomSecs.help" }), min: 0, max: 600, step: 1, unit: "s" },
          { kind: "number", ...app({ path: "viewer.edit_zoom_hold_ms", label: "set.editZoomHold", help: "set.editZoomHold.help" }), min: 100, max: 3000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "viewer.edit_zoom_scroll", label: "set.editZoomScroll", help: "set.editZoomScroll.help" }), min: 0.1, max: 10, step: 0.1, unit: "×" },
          { kind: "number", ...app({ path: "viewer.edit_zoom_edge_px", label: "set.editZoomEdge" }), min: 0, max: 120, step: 1, unit: "px" },
          { kind: "number", ...app({ path: "viewer.edit_jitter_px", label: "set.editJitter", help: "set.editJitter.help" }), min: 0, max: 10, step: 0.5, unit: "px" },
          { kind: "number", ...app({ path: "viewer.edit_thumb_px", label: "set.editThumbPx" }), min: 64, max: 512, step: 32, unit: "px" },
        ],
      },
      {
        title: "set.heif",
        fields: [
          { kind: "custom", id: "heif" },
          { kind: "toggle", ...app({ path: "decoders.heif_offer", label: "set.heifOffer", help: "set.heifOffer.help" }) },
          { kind: "list", ...app({ path: "decoders.heif_download_urls", label: "set.heifUrls", help: "set.heifUrls.help" }) },
        ],
      },
    ],
  },
  {
    id: "analysis",
    icon: "cpu",
    title: "set.analysis",
    groups: [
      {
        title: "set.analysis.what",
        note: "set.analysis.note",
        fields: [
          { kind: "toggle", ...bundle({ path: "analysis.faces", label: "set.analysis.faces", help: "set.analysis.faces.help" }) },
          { kind: "toggle", ...bundle({ path: "analysis.characters", label: "set.analysis.characters", help: "set.analysis.characters.help" }) },
          { kind: "toggle", ...bundle({ path: "analysis.tagger", label: "set.analysis.tagger", help: "set.analysis.tagger.help" }) },
          { kind: "toggle", ...app({ path: "ml.auto_analyze", label: "set.analysis.auto", help: "set.analysis.auto.help" }) },
        ],
      },
      {
        title: "set.analysis.sources",
        note: "set.analysis.sources.note",
        fields: [{ kind: "custom", id: "analysis_sources" }],
      },
      {
        title: "set.analysis.runtime",
        note: "set.analysis.runtime.note",
        fields: [
          { kind: "text", ...app({ path: "ml.runtime_path", label: "set.analysis.runtimePath", help: "set.analysis.runtimePath.help" }), placeholder: "onnxruntime.dll" },
          { kind: "list", ...app({ path: "ml.providers", label: "set.analysis.providers", help: "set.analysis.providers.help" }) },
          { kind: "number", ...app({ path: "ml.device_id", label: "set.analysis.device" }), min: 0, max: 16, step: 1 },
          { kind: "number", ...app({ path: "ml.threads", label: "set.analysis.threads", help: "set.analysis.threads.help" }), min: 0, max: 64, step: 1 },
          { kind: "number", ...app({ path: "ml.decode_workers", label: "set.analysis.decodeWorkers", help: "set.analysis.decodeWorkers.help" }), min: 0, max: 64, step: 1 },
          { kind: "number", ...app({ path: "ml.batch_size", label: "set.analysis.batch", help: "set.analysis.batch.help" }), min: 1, max: 256, step: 1 },
          { kind: "number", ...app({ path: "ml.max_edge_px", label: "set.analysis.maxEdge" }), min: 320, max: 4096, step: 64, unit: "px" },
          { kind: "number", ...app({ path: "ml.priority_items", label: "set.analysis.priority", help: "set.analysis.priority.help" }), min: 0, max: 10000, step: 100 },
          { kind: "list", ...app({ path: "ml.model_dirs", label: "set.analysis.modelDirs", help: "set.analysis.modelDirs.help" }) },
        ],
      },
      {
        title: "set.analysis.packs",
        note: "set.analysis.packs.note",
        fields: [
          { kind: "text", ...bundle({ path: "analysis.face_detector", label: "set.analysis.faceDetector" }), placeholder: "—" },
          { kind: "text", ...bundle({ path: "analysis.face_embedder", label: "set.analysis.faceEmbedder" }), placeholder: "—" },
          { kind: "text", ...bundle({ path: "analysis.anime_detector", label: "set.analysis.animeDetector" }), placeholder: "—" },
          { kind: "text", ...bundle({ path: "analysis.anime_embedder", label: "set.analysis.animeEmbedder" }), placeholder: "—" },
          { kind: "text", ...bundle({ path: "analysis.tagger_pack", label: "set.analysis.taggerPack" }), placeholder: "—" },
        ],
      },
      {
        title: "set.analysis.tuning",
        fields: [
          { kind: "number", ...bundle({ path: "analysis.detect_score", label: "set.analysis.detectScore" }), min: 5, max: 99, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...bundle({ path: "analysis.min_face_px", label: "set.analysis.minFace" }), min: 8, max: 512, step: 4, unit: "px" },
          { kind: "number", ...bundle({ path: "analysis.group_similarity", label: "set.analysis.groupSim", help: "set.analysis.groupSim.help" }), min: 10, max: 95, step: 1, scale: 0.01, unit: "%" },
          { kind: "number", ...bundle({ path: "analysis.assign_similarity", label: "set.analysis.assignSim", help: "set.analysis.assignSim.help" }), min: 10, max: 95, step: 1, scale: 0.01, unit: "%" },
          { kind: "number", ...bundle({ path: "analysis.min_group_size", label: "set.analysis.minGroup" }), min: 1, max: 100, step: 1 },
          { kind: "number", ...bundle({ path: "analysis.tag_threshold", label: "set.analysis.tagThreshold" }), min: 5, max: 99, step: 1, scale: 0.01, unit: "%" },
          { kind: "number", ...bundle({ path: "analysis.character_threshold", label: "set.analysis.charThreshold" }), min: 5, max: 99, step: 1, scale: 0.01, unit: "%" },
          { kind: "number", ...bundle({ path: "analysis.character_crop_scale", label: "set.analysis.cropScale", help: "set.analysis.cropScale.help" }), min: 1, max: 6, step: 0.1, unit: "×" },
          { kind: "number", ...bundle({ path: "analysis.same_face_iou", label: "set.analysis.sameFace", help: "set.analysis.sameFace.help" }), min: 10, max: 95, step: 5, scale: 0.01, unit: "%" },
        ],
      },
    ],
  },
  {
    // Features to try out, each a group of its own with the switch that turns it on.
    id: "experimental",
    icon: "flask",
    title: "set.experimental",
    groups: [
      {
        title: "set.exp.rating",
        fields: [
          { kind: "toggle", ...app({ path: "experimental.half_ratings", label: "set.exp.half", help: "set.exp.half.help" }) },
          { kind: "toggle", ...app({ path: "experimental.swipe_hold_rating", label: "set.exp.swipeRate", help: "set.exp.swipeRate.help" }) },
          { kind: "number", ...app({ path: "experimental.rating_hold_ms", label: "set.exp.rateHold" }), min: 100, max: 2000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "experimental.rating_arc_px", label: "set.exp.rateArc" }), min: 70, max: 200, step: 5, unit: "px" },
        ],
      },
      {
        title: "set.exp.tags",
        fields: [
          { kind: "toggle", ...app({ path: "experimental.hold_tags", label: "set.exp.holdTags", help: "set.exp.holdTags.help" }) },
          { kind: "toggle", ...app({ path: "experimental.tag_confirm_remove", label: "set.exp.tagConfirm", help: "set.exp.tagConfirm.help" }) },
          { kind: "number", ...app({ path: "experimental.tag_recent", label: "set.exp.tagRecent" }), min: 0, max: 30, step: 1 },
          { kind: "number", ...app({ path: "experimental.tag_rows", label: "set.exp.tagRows" }), min: 3, max: 15, step: 1 },
          { kind: "number", ...app({ path: "experimental.tag_scroll_px", label: "set.exp.tagScroll", help: "set.exp.tagScroll.help" }), min: 60, max: 2000, step: 20, unit: "px/s" },
          { kind: "number", ...app({ path: "experimental.tag_side_px", label: "set.exp.tagSide", help: "set.exp.tagSide.help" }), min: 8, max: 120, step: 2, unit: "px" },
        ],
      },
      {
        title: "set.pro",
        note: "set.pro.note",
        fields: [{ kind: "toggle", ...app({ path: "pro.enabled", label: "set.pro.enabled", help: "set.pro.enabled.help" }) }],
      },
    ],
  },
  {
    id: "pro",
    icon: "sliders",
    title: "set.proEditor",
    groups: [
      {
        title: "set.pro.files",
        fields: [
          { kind: "toggle", ...app({ path: "pro.show_audio", label: "set.pro.showAudio", help: "set.pro.showAudio.help" }) },
          { kind: "list", ...app({ path: "pro.audio_extensions", label: "set.pro.audioExt" }) },
        ],
      },
      {
        title: "set.pro.editing",
        fields: [
          { kind: "toggle", ...app({ path: "pro.ripple", label: "set.pro.ripple", help: "set.pro.ripple.help" }) },
          { kind: "toggle", ...app({ path: "pro.snap", label: "set.pro.snap", help: "set.pro.snap.help" }) },
          { kind: "number", ...app({ path: "pro.snap_px", label: "set.pro.snapPx" }), min: 1, max: 60, step: 1, unit: "px" },
          { kind: "toggle", ...app({ path: "pro.hold_zoom", label: "set.pro.holdZoom", help: "set.pro.holdZoom.help" }) },
          { kind: "number", ...app({ path: "pro.hold_zoom_secs", label: "set.pro.holdZoomSecs" }), min: 1, max: 600, step: 1, unit: "s" },
          { kind: "number", ...app({ path: "pro.clip_hold_ms", label: "set.pro.clipHold", help: "set.pro.clipHold.help" }), min: 100, max: 1500, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "pro.image_secs", label: "set.pro.imageSecs" }), min: 0.1, max: 600, step: 0.5, unit: "s" },
          { kind: "number", ...app({ path: "pro.track_px", label: "set.pro.trackPx" }), min: 36, max: 160, step: 4, unit: "px" },
          { kind: "number", ...app({ path: "pro.track_px_full", label: "set.pro.trackPxFull" }), min: 36, max: 240, step: 4, unit: "px" },
          { kind: "number", ...app({ path: "pro.undo_steps", label: "set.editUndoSteps" }), min: 1, max: 10000, step: 10 },
          { kind: "number", ...app({ path: "pro.autosave_ms", label: "set.pro.autosave" }), min: 200, max: 60000, step: 100, unit: "ms" },
        ],
      },
      {
        title: "set.pro.newProjects",
        fields: [
          { kind: "number", ...app({ path: "pro.width", label: "pro.width" }), min: 16, max: 8192, step: 2, unit: "px" },
          { kind: "number", ...app({ path: "pro.height", label: "pro.height" }), min: 16, max: 8192, step: 2, unit: "px" },
          { kind: "number", ...app({ path: "pro.fps", label: "pro.fps" }), min: 1, max: 120, step: 1 },
        ],
      },
      {
        title: "set.pro.output",
        fields: [
          { kind: "number", ...app({ path: "pro.bitrate_mbps", label: "set.pro.bitrate", help: "set.pro.bitrate.help" }), min: 0, max: 200, step: 1, unit: "Mbps" },
          { kind: "number", ...app({ path: "pro.lookahead_ms", label: "set.pro.lookahead", help: "set.pro.lookahead.help" }), min: 0, max: 10000, step: 100, unit: "ms" },
          { kind: "number", ...app({ path: "pro.drift_ms", label: "set.pro.drift", help: "set.pro.drift.help" }), min: 30, max: 1000, step: 10, unit: "ms" },
        ],
      },
    ],
  },
  {
    id: "slideshow",
    icon: "film",
    title: "set.slideshow",
    groups: [
      {
        fields: [
          { kind: "number", ...bundle({ path: "slideshow.image_interval_secs", label: "set.ssImage" }), min: 0.5, step: 0.5, unit: "s" },
          {
            kind: "select",
            ...bundle({ path: "slideshow.video_mode", label: "set.ssVideo" }),
            options: [
              { value: "play_count", label: "set.ssVideo.count" },
              { value: "clip", label: "set.ssVideo.clip" },
            ],
          },
          { kind: "number", ...bundle({ path: "slideshow.video_play_count", label: "set.ssPlays" }), min: 1, step: 1 },
          { kind: "number", ...bundle({ path: "slideshow.clip_start_secs", label: "set.ssClipStart", help: "set.ssClipStart.help" }), step: 1, unit: "s" },
          { kind: "number", ...bundle({ path: "slideshow.clip_secs", label: "set.ssClipLen" }), min: 1, step: 1, unit: "s" },
          { kind: "toggle", ...bundle({ path: "slideshow.wrap_around", label: "set.ssWrap" }) },
        ],
      },
    ],
  },
  {
    id: "thumbs",
    icon: "image",
    title: "set.thumbs",
    groups: [
      {
        fields: [
          { kind: "number", ...bundle({ path: "thumbnails.max_edge_px", label: "set.thumbSize" }), min: 64, max: 1024, step: 32, unit: "px" },
          { kind: "number", ...bundle({ path: "thumbnails.quality", label: "set.thumbQuality" }), min: 1, max: 100, step: 1 },
          { kind: "number", ...bundle({ path: "thumbnails.workers", label: "set.thumbWorkers", help: "set.thumbWorkers.help" }), min: 0, max: 64, step: 1 },
          {
            kind: "number",
            ...bundle({ path: "thumbnails.video_frame_position", label: "set.thumbFrame" }),
            min: 0,
            max: 100,
            step: 5,
            scale: 0.01,
            unit: "%",
          },
          { kind: "number", ...bundle({ path: "thumbnails.max_source_bytes", label: "set.thumbMaxSource" }), min: 1, step: 16, scale: MB, unit: "MB" },
        ],
      },
    ],
  },
  {
    id: "scan",
    icon: "scan",
    title: "set.scan",
    groups: [
      {
        fields: [
          { kind: "list", ...bundle({ path: "scan.image_extensions", label: "set.imageExt" }) },
          { kind: "list", ...bundle({ path: "scan.video_extensions", label: "set.videoExt" }) },
          { kind: "toggle", ...bundle({ path: "scan.skip_hidden", label: "set.skipHidden" }) },
          { kind: "toggle", ...bundle({ path: "scan.include_nonmedia", label: "set.includeNonmedia", help: "set.includeNonmedia.help" }) },
          { kind: "toggle", ...bundle({ path: "scan.rescan_on_open", label: "set.rescanOnOpen", help: "set.rescanOnOpen.help" }) },
          { kind: "toggle", ...bundle({ path: "scan.watch", label: "set.scanWatch", help: "set.scanWatch.help" }) },
          { kind: "number", ...bundle({ path: "scan.watch_debounce_ms", label: "set.scanWatchDebounce", help: "set.scanWatchDebounce.help" }), min: 100, max: 60000, step: 100, unit: "ms" },
          { kind: "number", ...bundle({ path: "scan.watch_max_delay_ms", label: "set.scanWatchMaxDelay", help: "set.scanWatchMaxDelay.help" }), min: 500, max: 600000, step: 500, unit: "ms" },
          { kind: "toggle", ...bundle({ path: "scan.thumbnails_after_scan", label: "set.thumbsAfterScan" }) },
          { kind: "number", ...bundle({ path: "scan.batch_size", label: "set.batchSize", help: "set.batchSize.help" }), min: 10, step: 50 },
          { kind: "number", ...bundle({ path: "scan.header_probe_bytes", label: "set.probeBytes" }), min: 4, step: 4, scale: 1024, unit: "KB" },
          { kind: "number", ...bundle({ path: "scan.list_workers", label: "set.listWorkers", help: "set.listWorkers.help" }), min: 1, max: 32, step: 1 },
          { kind: "number", ...bundle({ path: "scan.list_lookahead", label: "set.listLookahead", help: "set.listLookahead.help" }), min: 1, max: 4096, step: 16 },
          { kind: "number", ...bundle({ path: "scan.report_ids_max", label: "set.reportIdsMax", help: "set.reportIdsMax.help" }), min: 0, max: 1000000, step: 1000 },
        ],
      },
    ],
  },
  {
    id: "shard",
    icon: "archive",
    title: "set.shard",
    groups: [
      {
        title: "set.shardNew",
        fields: [
          {
            kind: "number",
            ...bundle({ path: "shard.chunk_bytes", label: "set.shardChunk", help: "set.shardChunk.help" }),
            min: 1,
            max: 4095,
            step: 64,
            scale: MB,
            unit: "MB",
          },
          {
            kind: "number",
            ...bundle({ path: "shard.segment_bytes", label: "set.shardSegment", help: "set.shardSegment.help" }),
            min: 1,
            max: 1024,
            step: 16,
            scale: 1024,
            unit: "KB",
          },
        ],
      },
      {
        title: "set.shardUpkeep",
        fields: [
          { kind: "toggle", ...bundle({ path: "shard.verify_moves", label: "set.shardVerifyMoves", help: "set.shardVerifyMoves.help" }) },
          { kind: "toggle", ...bundle({ path: "shard.auto_compact", label: "set.shardAutoCompact" }) },
          { kind: "number", ...bundle({ path: "shard.props_flush_secs", label: "set.shardPropsFlush", help: "set.shardPropsFlush.help" }), min: 1, step: 1, unit: "s" },
          { kind: "number", ...bundle({ path: "mirror.check_secs", label: "set.mirrorCheck", help: "set.mirrorCheck.help" }), min: 5, step: 5, unit: "s" },
          { kind: "number", ...bundle({ path: "mirror.resync_mins", label: "set.mirrorResync", help: "set.mirrorResync.help" }), min: 0, step: 5, unit: "min" },
          {
            kind: "number",
            ...bundle({ path: "shard.compact_garbage_ratio", label: "set.shardCompactRatio", help: "set.shardCompactRatio.help" }),
            min: 5,
            max: 90,
            step: 5,
            scale: 0.01,
            unit: "%",
          },
          {
            kind: "number",
            ...bundle({ path: "shard.snapshot_min_records", label: "set.shardSnapshot", help: "set.shardSnapshot.help" }),
            min: 100,
            step: 500,
          },
        ],
      },
      {
        title: "set.dedup",
        fields: [
          { kind: "number", ...bundle({ path: "dedup.workers", label: "set.dedupWorkers", help: "set.dedupWorkers.help" }), min: 0, max: 256, step: 1 },
          { kind: "number", ...bundle({ path: "dedup.network_workers", label: "set.dedupNetWorkers", help: "set.dedupNetWorkers.help" }), min: 1, max: 64, step: 1 },
          { kind: "number", ...bundle({ path: "dedup.partial_bytes", label: "set.dedupPartial", help: "set.dedupPartial.help" }), min: 4, max: 4096, step: 16, scale: 1024, unit: "KB" },
          { kind: "number", ...bundle({ path: "dedup.read_bytes", label: "set.dedupRead" }), min: 1, max: 64, step: 1, scale: MB, unit: "MB" },
          { kind: "toggle", ...bundle({ path: "dedup.compact_after", label: "set.dedupCompact", help: "set.dedupCompact.help" }) },
        ],
      },
    ],
  },
  {
    id: "cache",
    icon: "database",
    title: "set.cache",
    groups: [
      { fields: [{ kind: "custom", id: "cache" }] },
      {
        title: "set.memory",
        note: "set.memory.note",
        fields: [
          { kind: "number", ...bundle({ path: "cache.memory_bytes", label: "set.cacheSize" }), min: 0.25, step: 0.25, scale: GB, unit: "GB" },
          {
            kind: "number",
            ...app({ path: "hardware.cache_limit_bytes", label: "set.cacheLimit", help: "set.cacheLimit.help" }),
            min: 0,
            step: 64,
            scale: 1024 ** 2,
            unit: "MB",
          },
          {
            kind: "number",
            ...app({ path: "hardware.photo_copies_bytes", label: "set.photoCopies", help: "set.photoCopies.help" }),
            min: 0,
            step: 128,
            scale: 1024 ** 2,
            unit: "MB",
          },
          { kind: "toggle", ...bundle({ path: "cache.preallocate", label: "set.preallocate", help: "set.preallocate.help" }) },
          { kind: "number", ...bundle({ path: "cache.chunk_bytes", label: "set.chunk" }), min: 64, step: 64, scale: 1024, unit: "KB" },
          { kind: "number", ...bundle({ path: "cache.max_item_bytes", label: "set.maxItem" }), min: 1, step: 16, scale: MB, unit: "MB" },
          { kind: "number", ...bundle({ path: "cache.stream_chunk_bytes", label: "set.streamChunk" }), min: 0.25, step: 0.25, scale: MB, unit: "MB" },
        ],
      },
      {
        title: "set.prefetch",
        fields: [
          { kind: "number", ...bundle({ path: "cache.autoload_top_n", label: "set.autoloadN" }), min: 0, step: 5 },
          { kind: "number", ...bundle({ path: "cache.autoload_ratio", label: "set.autoloadRatio" }), min: 0, max: 100, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...bundle({ path: "cache.prefetch_ahead", label: "set.prefetchAhead" }), min: 0, max: 20, step: 1 },
          { kind: "number", ...bundle({ path: "cache.prefetch_behind", label: "set.prefetchBehind" }), min: 0, max: 20, step: 1 },
          { kind: "number", ...bundle({ path: "cache.prefetch_workers", label: "set.prefetchWorkers" }), min: 1, max: 16, step: 1 },
          { kind: "number", ...bundle({ path: "cache.prefetch_ratio", label: "set.prefetchRatio", help: "set.prefetchRatio.help" }), min: 0, max: 100, step: 5, scale: 0.01, unit: "%" },
        ],
      },
    ],
  },
  {
    id: "hardware",
    icon: "cpu",
    title: "set.hardware",
    groups: [
      {
        title: "set.scheduler",
        note: "set.scheduler.note",
        fields: [
          {
            kind: "select",
            ...app({ path: "hardware.scheduler", label: "set.schedulerMode" }),
            options: [
              { value: "performance", label: "set.scheduler.performance" },
              { value: "predictive", label: "set.scheduler.predictive" },
              { value: "preprocess", label: "set.scheduler.preprocess" },
            ],
          },
          { kind: "custom", id: "scheduler" },
          { kind: "toggle", ...app({ path: "hardware.pause_in_viewer", label: "set.pauseInViewer", help: "set.pauseInViewer.help" }) },
          { kind: "toggle", ...app({ path: "hardware.pause_background", label: "set.pauseBackground", help: "set.pauseBackground.help" }) },
          { kind: "number", ...app({ path: "hardware.thumb_share", label: "set.thumbShare", help: "set.thumbShare.help" }), min: 5, max: 95, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...app({ path: "hardware.sched_idle_ms", label: "set.schedIdle", help: "set.schedIdle.help" }), min: 50, max: 5000, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "hardware.predict_decay", label: "set.predictDecay", help: "set.predictDecay.help" }), min: 0, max: 95, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...app({ path: "hardware.predict_min_side", label: "set.predictMinSide", help: "set.predictMinSide.help" }), min: 0, max: 50, step: 5, scale: 0.01, unit: "%" },
          { kind: "number", ...app({ path: "hardware.prefetch_max_items", label: "set.prefetchMax", help: "set.prefetchMax.help" }), min: 1, max: 5000, step: 10 },
        ],
      },
      {
        title: "set.hwRender",
        note: "set.restartNote",
        fields: [
          { kind: "toggle", ...app({ path: "hardware.gpu", label: "set.gpu", help: "set.gpu.help" }) },
          { kind: "toggle", ...app({ path: "hardware.gpu_rasterization", label: "set.gpuRaster", help: "set.gpuRaster.help" }) },
          { kind: "toggle", ...app({ path: "hardware.zero_copy", label: "set.zeroCopy", help: "set.zeroCopy.help" }) },
        ],
      },
      {
        title: "set.hwVideo",
        fields: [
          { kind: "toggle", ...app({ path: "hardware.video_decode", label: "set.hwDecode", help: "set.hwDecode.help" }) },
          {
            kind: "select",
            ...app({ path: "hardware.ffmpeg_hwaccel", label: "set.hwaccel", help: "set.hwaccel.help" }),
            options: [
              { value: "auto", label: "set.hwaccel.auto" },
              { value: "none", label: "set.hwaccel.none" },
              { value: "d3d11va", label: { raw: "D3D11VA (Windows)" } },
              { value: "dxva2", label: { raw: "DXVA2 (Windows)" } },
              { value: "cuda", label: { raw: "CUDA (NVIDIA)" } },
              { value: "qsv", label: { raw: "Quick Sync (Intel)" } },
              { value: "videotoolbox", label: { raw: "VideoToolbox (macOS)" } },
              { value: "vaapi", label: { raw: "VA-API (Linux)" } },
            ],
          },
          { kind: "toggle", ...app({ path: "hardware.video_encode", label: "set.hwEncode" }) },
          { kind: "list", ...app({ path: "hardware.encoders", label: "set.encoders", help: "set.encoders.help" }) },
        ],
      },
    ],
  },
  {
    id: "progress",
    icon: "activity",
    title: "set.progress",
    groups: [
      {
        fields: [
          { kind: "number", ...app({ path: "progress.slow_read_ms", label: "set.slowRead", help: "set.slowRead.help" }), min: 0, step: 50, unit: "ms" },
          { kind: "number", ...app({ path: "progress.read_piece_bytes", label: "set.readPiece", help: "set.readPiece.help" }), min: 0.25, step: 0.25, scale: MB, unit: "MB" },
          { kind: "number", ...app({ path: "progress.emit_interval_ms", label: "set.emitInterval" }), min: 16, step: 10, unit: "ms" },
          { kind: "number", ...app({ path: "progress.keep_finished_secs", label: "set.keepFinished" }), min: 0, step: 1, unit: "s" },
        ],
      },
    ],
  },
  {
    id: "keys",
    icon: "keyboard",
    title: "set.keys",
    groups: [
      {
        title: "set.keysLibrary",
        note: "set.keys.note",
        fields: [
          key("focus_search", "key.focus_search"),
          key("query_editor", "key.query_editor"),
          key("toggle_panel", "key.toggle_panel"),
          key("view_grid", "key.view_grid"),
          key("view_list", "key.view_list"),
          key("view_tree", "key.view_tree"),
          key("open_new_window", "key.open_new_window"),
        ],
      },
      {
        title: "set.keysViewer",
        fields: [
          key("next", "key.next"),
          key("prev", "key.prev"),
          key("seek_forward", "key.seek_forward"),
          key("seek_backward", "key.seek_backward"),
          key("toggle_play", "key.toggle_play"),
          key("toggle_fullscreen", "key.toggle_fullscreen"),
          key("toggle_slideshow", "key.toggle_slideshow"),
          key("toggle_info", "key.toggle_info"),
          key("toggle_loops", "key.toggle_loops"),
          key("close_viewer", "key.close_viewer"),
          key("toggle_mute", "key.toggle_mute"),
          key("split_view", "key.split_view"),
          key("next_pane", "key.next_pane"),
          key("zoom_in", "key.zoom_in"),
          key("zoom_out", "key.zoom_out"),
          key("zoom_reset", "key.zoom_reset"),
          key("toggle_immersive", "key.toggle_immersive"),
          key("save_frame", "key.save_frame"),
          key("delete_item", "key.delete_item"),
          key("edit_undo", "key.edit_undo"),
          key("edit_redo", "key.edit_redo"),
        ],
      },
    ],
  },
  {
    id: "security",
    icon: "shield",
    title: "set.security",
    groups: [{ fields: [{ kind: "custom", id: "lock" }] }],
  },
];
