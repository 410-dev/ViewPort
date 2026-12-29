//! Video projects of the Pro editor: several pictures, videos and sounds on tracks,
//! shared by the UI (`src/lib/pro/model.ts` mirrors these types), the project files and
//! the two renderers (FFmpeg, Android's Media3).
//!
//! A project only refers to library items ([`Asset`]); it never holds copies of them. Times are milliseconds and may
//! be fractional (a frame at 30 fps lasts 33.3 ms). Fields this build does not know are
//! kept (`extra`), so a project saved by a newer one loses nothing here.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::edit::Crop;

/// Raised when older builds could no longer show a project correctly.
pub const PROJECT_VERSION: u32 = 1;

/// Shortest clip (ms): less than a frame at any supported rate would be nothing.
pub const MIN_CLIP_MS: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub version: u32,
    pub uid: String,
    pub name: String,
    pub created_ms: i64,
    pub modified_ms: i64,
    /// Asset the project was started from (the video "Pro" was pressed on).
    pub origin: Option<u32>,
    pub output: Output,
    pub assets: Vec<Asset>,
    /// Bottom to top: a later visual track covers the earlier ones.
    pub tracks: Vec<Track>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            version: PROJECT_VERSION,
            uid: String::new(),
            name: String::new(),
            created_ms: 0,
            modified_ms: 0,
            origin: None,
            output: Output::default(),
            assets: Vec::new(),
            tracks: Vec::new(),
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Behind everything, `#rrggbb`.
    pub background: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Output {
    fn default() -> Self {
        Self { width: 1920, height: 1080, fps: 30.0, background: "#000000".into(), extra: Map::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssetKind {
    #[default]
    Video,
    Image,
    Audio,
}

/// A library item a project uses. `(source_id, rel_path)` identifies it, like everywhere;
/// `media_id` finds it again after it was moved or renamed in the app.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub id: u32,
    pub media_id: Option<i64>,
    pub source_id: Option<i64>,
    pub rel_path: String,
    pub name: String,
    pub kind: AssetKind,
    pub size: u64,
    pub duration_ms: Option<f64>,
    /// As shown (rotation tags applied).
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub has_audio: bool,
    /// Exported projects only: the file inside the project folder, and its SHA-256.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Pictures and videos (with their sound).
    #[default]
    Visual,
    Audio,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: u32,
    pub kind: TrackKind,
    pub name: String,
    pub muted: bool,
    pub hidden: bool,
    /// 0..1
    pub volume: f64,
    /// In time order, never overlapping.
    pub clips: Vec<Clip>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            id: 0,
            kind: TrackKind::Visual,
            name: String::new(),
            muted: false,
            hidden: false,
            volume: 1.0,
            clips: Vec::new(),
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: u32,
    pub asset: u32,
    /// Where it starts on the timeline.
    pub start_ms: f64,
    /// Part of the asset that plays. A picture's starts at 0.
    pub in_ms: f64,
    pub out_ms: f64,
    pub speed: f64,
    /// The picture itself, before it is placed: turned about its centre onto the bounding
    /// box, then cropped in fractions of that box (as in [`crate::edit::EditSpec`]).
    pub turn_deg: f64,
    pub crop: Option<Crop>,
    /// Centre in the output frame, in fractions of its size.
    pub x: f64,
    pub y: f64,
    /// 1 = as large as fits the output frame.
    pub scale: f64,
    /// Clockwise.
    pub rotate_deg: f64,
    pub opacity: f64,
    pub volume: f64,
    pub muted: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Clip {
    fn default() -> Self {
        Self {
            id: 0,
            asset: 0,
            start_ms: 0.0,
            in_ms: 0.0,
            out_ms: 0.0,
            speed: 1.0,
            turn_deg: 0.0,
            crop: None,
            x: 0.5,
            y: 0.5,
            scale: 1.0,
            rotate_deg: 0.0,
            opacity: 1.0,
            volume: 1.0,
            muted: false,
            extra: Map::new(),
        }
    }
}

impl Clip {
    /// Length on the timeline.
    pub fn len_ms(&self) -> f64 {
        (self.out_ms - self.in_ms) / self.speed
    }
    pub fn end_ms(&self) -> f64 {
        self.start_ms + self.len_ms()
    }
}

impl Project {
    pub fn duration_ms(&self) -> f64 {
        self.tracks.iter().flat_map(|t| &t.clips).map(Clip::end_ms).fold(0.0, f64::max)
    }

    pub fn asset(&self, id: u32) -> Option<&Asset> {
        self.assets.iter().find(|a| a.id == id)
    }

    /// Clips of a track in time order (also when a file has them otherwise).
    fn ordered(track: &Track) -> Vec<&Clip> {
        let mut clips: Vec<&Clip> = track.clips.iter().collect();
        clips.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
        clips
    }

    /// Checks what a renderer relies on; the message names the problem.
    pub fn validate(&self) -> Result<(), String> {
        if self.version > PROJECT_VERSION {
            return Err(format!("project version {} is newer than this app supports ({PROJECT_VERSION})", self.version));
        }
        let o = &self.output;
        if !(16..=8192).contains(&o.width) || !(16..=8192).contains(&o.height) || o.width % 2 != 0 || o.height % 2 != 0 {
            return Err(format!("output size {}x{} is not supported", o.width, o.height));
        }
        if !(1.0..=240.0).contains(&o.fps) {
            return Err(format!("{} frames per second are not supported", o.fps));
        }
        if background_rgb(&o.background).is_none() {
            return Err(format!("background colour '{}' is not #rrggbb", o.background));
        }
        for t in &self.tracks {
            if !(0.0..=1.0).contains(&t.volume) {
                return Err(format!("track volume {} is out of range", t.volume));
            }
            let mut end = 0.0f64;
            for c in Self::ordered(t) {
                let bad = |what: &str| Err(format!("clip {} of track {}: {what}", c.id, t.id));
                let numbers =
                    [c.start_ms, c.in_ms, c.out_ms, c.speed, c.turn_deg, c.x, c.y, c.scale, c.rotate_deg, c.opacity, c.volume];
                if numbers.iter().any(|n| !n.is_finite()) {
                    return bad("not a number");
                }
                if !(0.05..=20.0).contains(&c.speed) {
                    return bad("speed out of range");
                }
                if c.in_ms < 0.0 || c.start_ms < 0.0 || c.len_ms() < MIN_CLIP_MS {
                    return bad("empty or before the start");
                }
                // Half a millisecond of rounding is not an overlap.
                if c.start_ms < end - 0.5 {
                    return bad("overlaps the one before");
                }
                if !(0.001..=100.0).contains(&c.scale) || !(0.0..=1.0).contains(&c.opacity) || !(0.0..=1.0).contains(&c.volume) {
                    return bad("scale, opacity or volume out of range");
                }
                if let Some(k) = c.crop
                    && (k.w <= 0.0 || k.h <= 0.0 || k.x < -1e-6 || k.y < -1e-6 || k.x + k.w > 1.0 + 1e-6 || k.y + k.h > 1.0 + 1e-6)
                {
                    return bad("crop outside the picture");
                }
                if self.asset(c.asset).is_none() {
                    return bad("uses a file the project does not list");
                }
                end = c.end_ms();
            }
        }
        Ok(())
    }
}

/// `#rrggbb` as numbers.
pub fn background_rgb(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let c = |i| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((c(0)?, c(2)?, c(4)?))
}

// ---- rendering

/// What a renderer draws and plays: no library, only files or URLs and exact times
/// (microseconds). Every track is a run of items and gaps that ends with the project.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderPlan {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub background: String,
    pub duration_us: i64,
    /// Bottom to top.
    pub visual: Vec<Vec<VisualItem>>,
    pub audio: Vec<Vec<AudioItem>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualItem {
    /// None: nothing for `len_us`.
    pub input: Option<String>,
    pub image: bool,
    pub at_us: i64,
    pub len_us: i64,
    pub in_us: i64,
    pub out_us: i64,
    /// How much of a video there is after `out_us`.
    pub spare_us: i64,
    pub speed: f64,
    pub turn_deg: f64,
    pub crop: Option<Crop>,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub rotate_deg: f64,
    pub opacity: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioItem {
    pub input: Option<String>,
    pub at_us: i64,
    pub len_us: i64,
    pub in_us: i64,
    pub out_us: i64,
    pub speed: f64,
    pub volume: f64,
}

const fn gap_visual(at_us: i64, len_us: i64) -> VisualItem {
    VisualItem {
        input: None,
        image: true,
        at_us,
        len_us,
        in_us: 0,
        out_us: len_us,
        spare_us: 0,
        speed: 1.0,
        turn_deg: 0.0,
        crop: None,
        x: 0.5,
        y: 0.5,
        scale: 1.0,
        rotate_deg: 0.0,
        opacity: 0.0,
    }
}

fn us(ms: f64) -> i64 {
    (ms * 1000.0).round() as i64
}

impl Project {
    /// Lays the project out for rendering. `input` gives the file or URL of an asset.
    pub fn plan<E>(&self, mut input: impl FnMut(&Asset) -> Result<String, E>) -> Result<RenderPlan, E> {
        let duration_us = us(self.duration_ms());
        let mut visual = Vec::new();
        let mut audio = Vec::new();
        for t in &self.tracks {
            let clips = Self::ordered(t);
            if t.kind == TrackKind::Visual && !t.hidden {
                let mut run = Vec::new();
                let mut at = 0i64;
                for c in &clips {
                    let Some(a) = self.asset(c.asset).filter(|a| a.kind != AssetKind::Audio) else { continue };
                    if c.opacity <= 0.0 {
                        continue;
                    }
                    let start = us(c.start_ms).max(at);
                    if start > at {
                        run.push(gap_visual(at, start - at));
                    }
                    let end = us(c.end_ms()).max(start + 1);
                    run.push(VisualItem {
                        input: Some(input(a)?),
                        image: a.kind == AssetKind::Image,
                        at_us: start,
                        len_us: end - start,
                        in_us: us(c.in_ms),
                        out_us: us(c.out_ms),
                        spare_us: a.duration_ms.map_or(0, |d| us(d - c.out_ms).max(0)),
                        speed: c.speed,
                        turn_deg: c.turn_deg,
                        crop: c.crop,
                        x: c.x,
                        y: c.y,
                        scale: c.scale,
                        rotate_deg: c.rotate_deg,
                        opacity: c.opacity,
                    });
                    at = end;
                }
                if !run.is_empty() {
                    if at < duration_us {
                        run.push(gap_visual(at, duration_us - at));
                    }
                    visual.push(run);
                }
            }
            if !t.muted && t.volume > 0.0 {
                let mut run = Vec::new();
                let mut at = 0i64;
                for c in &clips {
                    let Some(a) = self.asset(c.asset).filter(|a| a.kind != AssetKind::Image && a.has_audio) else { continue };
                    let volume = c.volume * t.volume;
                    if c.muted || volume <= 0.0 {
                        continue;
                    }
                    let start = us(c.start_ms).max(at);
                    let quiet = |at_us, len_us| AudioItem { input: None, at_us, len_us, in_us: 0, out_us: len_us, speed: 1.0, volume: 0.0 };
                    if start > at {
                        run.push(quiet(at, start - at));
                    }
                    let end = us(c.end_ms()).max(start + 1);
                    run.push(AudioItem {
                        input: Some(input(a)?),
                        at_us: start,
                        len_us: end - start,
                        in_us: us(c.in_ms),
                        out_us: us(c.out_ms),
                        speed: c.speed,
                        volume,
                    });
                    at = end;
                }
                if !run.is_empty() {
                    audio.push(run);
                }
            }
        }
        Ok(RenderPlan {
            width: self.output.width,
            height: self.output.height,
            fps: self.output.fps,
            background: self.output.background.clone(),
            duration_us,
            visual,
            audio,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Project {
        let asset = |id, kind, has_audio| Asset { id, kind, has_audio, name: format!("{id}"), ..Default::default() };
        let clip = |id, asset, start_ms, out_ms| Clip { id, asset, start_ms, out_ms, ..Default::default() };
        Project {
            uid: "u".into(),
            assets: vec![asset(1, AssetKind::Video, true), asset(2, AssetKind::Image, false), asset(3, AssetKind::Audio, true)],
            tracks: vec![
                Track { id: 1, clips: vec![clip(1, 1, 0.0, 2000.0), Clip { speed: 2.0, ..clip(2, 1, 3000.0, 2000.0) }], ..Default::default() },
                Track { id: 2, clips: vec![Clip { opacity: 0.5, ..clip(3, 2, 1000.0, 1500.0) }], ..Default::default() },
                Track { id: 3, kind: TrackKind::Audio, volume: 0.5, clips: vec![clip(4, 3, 500.0, 5000.0)], ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn plans_gaps_and_ends_together() {
        let p = sample();
        p.validate().unwrap();
        assert_eq!(p.duration_ms(), 5500.0);
        let plan = p.plan(|a| Ok::<_, ()>(format!("f{}", a.id))).unwrap();
        assert_eq!(plan.visual.len(), 2);
        let runs: Vec<Vec<(bool, i64)>> = plan.visual.iter().map(|r| r.iter().map(|i| (i.input.is_some(), i.len_us)).collect()).collect();
        // A clip, a gap, a clip at double speed, and a gap to the end of the project.
        assert_eq!(runs[0], [(true, 2_000_000), (false, 1_000_000), (true, 1_000_000), (false, 1_500_000)]);
        assert_eq!(runs[1], [(false, 1_000_000), (true, 1_500_000), (false, 3_000_000)]);
        for run in &plan.visual {
            assert_eq!(run.iter().map(|i| i.len_us).sum::<i64>(), plan.duration_us);
        }
        // The picture has no sound; the sound track plays at its track's volume.
        assert_eq!(plan.audio.len(), 2);
        assert_eq!(plan.audio[1][1].volume, 0.5);
    }

    #[test]
    fn hidden_and_muted_tracks_are_left_out() {
        let mut p = sample();
        p.tracks[0].hidden = true;
        p.tracks[2].muted = true;
        let plan = p.plan(|a| Ok::<_, ()>(format!("f{}", a.id))).unwrap();
        // The hidden video still sounds.
        assert_eq!((plan.visual.len(), plan.audio.len()), (1, 1));
        assert_eq!(plan.duration_us, 5_500_000);
    }

    #[test]
    fn rejects_what_cannot_render() {
        let broken: [fn(&mut Project); 8] = [
            |p| p.version = PROJECT_VERSION + 1,
            |p| p.output.width = 1921,
            |p| p.output.background = "red".into(),
            |p| p.tracks[0].clips[1].start_ms = 1500.0,
            |p| p.tracks[0].clips[0].speed = 0.0,
            |p| p.tracks[0].clips[0].out_ms = 0.0,
            |p| p.tracks[0].clips[0].x = f64::NAN,
            |p| p.tracks[0].clips[0].asset = 9,
        ];
        for (i, f) in broken.iter().enumerate() {
            let mut p = sample();
            f(&mut p);
            assert!(p.validate().is_err(), "case {i}");
        }
    }

    #[test]
    fn unknown_fields_survive() {
        let json = r##"{"uid":"a","future":[1],"output":{"width":640,"height":360,"hdr":true},"tracks":[{"id":1,"clips":[{"id":1,"keyframes":[2]}]}]}"##;
        let p: Project = serde_json::from_str(json).unwrap();
        assert_eq!((p.output.fps, p.tracks[0].clips[0].scale), (30.0, 1.0));
        let back = serde_json::to_value(&p).unwrap();
        assert_eq!(back["future"][0], 1);
        assert_eq!(back["output"]["hdr"], true);
        assert_eq!(back["tracks"][0]["clips"][0]["keyframes"][0], 2);
    }
}
