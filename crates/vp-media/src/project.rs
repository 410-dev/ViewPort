//! Renders a video project (`vp_core::project`) with FFmpeg: every clip is an input,
//! placed on a canvas with `overlay`, and the sounds are mixed.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use vp_core::project::{AudioItem, RenderPlan, VisualItem};

use crate::{Ffmpeg, Input, MediaError, Result, tempo_filters};

fn secs(us: i64) -> String {
    format!("{:.6}", us as f64 / 1e6)
}

/// Options before `-i` for a URL of the app's own server, which answers in pieces: FFmpeg
/// asks for the next one where a piece ended.
fn url_options(input: &str) -> Vec<String> {
    if input.starts_with("http://") {
        ["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "2"].map(String::from).to_vec()
    } else {
        Vec::new()
    }
}

/// Filters that make one clip's picture: its frames at the output's rate, turned, cropped,
/// scaled to fit the canvas times `scale`, turned again and made transparent.
fn picture(i: &VisualItem, plan: &RenderPlan) -> String {
    let mut f: Vec<String> = Vec::new();
    let (w, h) = (plan.width, plan.height);
    f.push("settb=AVTB".into());
    if i.image {
        f.push("loop=loop=-1:size=1:start=0".into());
        f.push(format!("setpts=N/({}*TB)", plan.fps));
    } else {
        f.push(format!("setpts=(PTS-STARTPTS)/{}", i.speed));
        f.push(format!("fps={}", plan.fps));
        // A video that ends a little early holds its last frame instead of flashing what is below.
        f.push("tpad=stop_mode=clone:stop=-1".into());
    }
    f.push(format!("trim=duration={}", secs(i.len_us)));
    f.push("format=rgba".into());
    let turn = |deg: f64| {
        let a = deg.to_radians();
        format!("rotate=a={a:.9}:ow=rotw({a:.9}):oh=roth({a:.9}):c=black@0")
    };
    let angle = |deg: f64| (deg.rem_euclid(360.0) * 1e6).round() / 1e6;
    match angle(i.turn_deg) {
        0.0 => {}
        90.0 => f.push("transpose=clock".into()),
        180.0 => f.push("hflip,vflip".into()),
        270.0 => f.push("transpose=cclock".into()),
        a => f.push(turn(a)),
    }
    if let Some(c) = i.crop.filter(|c| c.x > 0.0 || c.y > 0.0 || c.w < 1.0 || c.h < 1.0) {
        f.push(format!("crop=w=iw*{:.6}:h=ih*{:.6}:x=iw*{:.6}:y=ih*{:.6}", c.w, c.h, c.x, c.y));
    }
    let k = format!("min({w}/iw\\,{h}/ih)*{:.6}", i.scale);
    f.push(format!("scale=w=max(2\\,round(iw*{k})):h=max(2\\,round(ih*{k}))"));
    match angle(i.rotate_deg) {
        0.0 => {}
        a => f.push(turn(a)),
    }
    if i.opacity < 1.0 {
        f.push(format!("colorchannelmixer=aa={:.4}", i.opacity));
    }
    f.push(format!("setpts=PTS+{}/TB", secs(i.at_us)));
    f.join(",")
}

fn sound(a: &AudioItem) -> String {
    let mut f = vec!["asetpts=PTS-STARTPTS".to_string(), "aresample=48000".into(), "aformat=channel_layouts=stereo".into()];
    f.extend(tempo_filters(a.speed));
    f.push(format!("atrim=duration={}", secs(a.len_us)));
    if (a.volume - 1.0).abs() > 1e-6 {
        f.push(format!("volume={:.4}", a.volume));
    }
    if a.at_us > 0 {
        f.push(format!("adelay=delays={}:all=1", (a.at_us as f64 / 1000.0).round() as i64));
    }
    f.join(",")
}

/// Inputs and filtergraph of `plan`; its outputs are `[vo]` and `[ao]`.
pub fn render_graph(plan: &RenderPlan) -> (Vec<String>, String) {
    let mut inputs: Vec<String> = Vec::new();
    let mut graph: Vec<String> = Vec::new();
    let total = secs(plan.duration_us);
    let mut n = 0;
    graph.push(format!(
        "color=c=0x{}:s={}x{}:r={}:d={total},format=yuv420p[c0]",
        plan.background.trim_start_matches('#'),
        plan.width,
        plan.height,
        plan.fps
    ));
    let mut canvas = 0;
    for i in plan.visual.iter().flatten() {
        let Some(input) = &i.input else { continue };
        inputs.extend(url_options(input));
        if !i.image {
            // A little more than needed: the frame rate conversion looks ahead.
            inputs.extend(["-ss".into(), secs(i.in_us), "-t".into(), secs(i.out_us - i.in_us + 100_000)]);
        }
        inputs.extend(["-i".into(), input.clone()]);
        graph.push(format!("[{n}:v:0]{}[p{n}]", picture(i, plan)));
        graph.push(format!(
            "[c{canvas}][p{n}]overlay=x={:.4}*W-w/2:y={:.4}*H-h/2:eof_action=pass:enable='between(t,{},{})'[c{}]",
            i.x,
            i.y,
            secs(i.at_us),
            // Frames are at whole steps: the one at the clip's end belongs to what follows.
            secs(i.at_us + i.len_us - (0.5e6 / plan.fps) as i64),
            canvas + 1
        ));
        canvas += 1;
        n += 1;
    }
    graph.push(format!("[c{canvas}]format=yuv420p[vo]"));
    // Silence of the whole length: the sound track is there and as long as the picture.
    graph.push(format!("anullsrc=r=48000:cl=stereo,atrim=duration={total}[s0]"));
    let mut mixed = String::from("[s0]");
    let mut count = 1;
    for a in plan.audio.iter().flatten() {
        let Some(input) = &a.input else { continue };
        inputs.extend(url_options(input));
        inputs.extend(["-ss".into(), secs(a.in_us), "-t".into(), secs(a.out_us - a.in_us), "-i".into(), input.clone()]);
        graph.push(format!("[{n}:a:0]{}[s{count}]", sound(a)));
        mixed.push_str(&format!("[s{count}]"));
        count += 1;
        n += 1;
    }
    graph.push(format!("{mixed}amix=inputs={count}:duration=first:dropout_transition=0:normalize=0,alimiter=limit=0.98:level=0[ao]"));
    (inputs, graph.join(";"))
}

impl Ffmpeg {
    /// Renders `plan` into an MP4 (H.264/AAC) at `output`, `bitrate` bits per second (0:
    /// by quality with libx264, a default otherwise). `hw_encoders` are tried first.
    pub fn render_project(
        &self,
        plan: &RenderPlan,
        output: &Path,
        bitrate: u64,
        hw_encoders: &[String],
        progress: &mut dyn FnMut(f64),
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut last_err = None;
        for enc in hw_encoders.iter().map(String::as_str).filter(|e| *e != "libx264").chain(["libx264"]) {
            let (inputs, graph) = render_graph(plan);
            let mut args: Vec<String> = ["-v", "error", "-y", "-nostats", "-progress", "pipe:1"].map(String::from).to_vec();
            args.extend(inputs);
            args.extend(["-filter_complex", &graph, "-map", "[vo]", "-map", "[ao]", "-t", &secs(plan.duration_us)].map(String::from));
            args.extend(["-r".into(), plan.fps.to_string(), "-c:v".into(), enc.into()]);
            match (enc, bitrate) {
                ("libx264", 0) => args.extend(["-preset", "medium", "-crf", "18"].map(String::from)),
                (_, 0) => args.extend(["-b:v", "12M"].map(String::from)),
                (_, b) => args.extend(["-b:v".into(), b.to_string()]),
            }
            args.extend(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "mp4"].map(String::from));
            args.push(output.display().to_string());
            // Every input is named in the arguments; none comes through a pipe.
            match self.run_convert(args, Input::File(output.to_path_buf()), Some(plan.duration_us / 1000), enc, progress, cancel) {
                Ok(()) => return Ok(()),
                Err(MediaError::Cancelled) => {
                    let _ = std::fs::remove_file(output);
                    return Err(MediaError::Cancelled);
                }
                Err(e) => last_err = Some(e),
            }
        }
        let _ = std::fs::remove_file(output);
        Err(last_err.unwrap_or_else(|| MediaError::Failed("no encoder".into())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command;
    use vp_core::edit::Crop;
    use vp_core::project::{Asset, AssetKind, Clip, Output, Project, Track, TrackKind};

    /// Red video for 2 s, a gap, then blue at double speed; a green picture at half size and
    /// opacity from 1 s to 2 s; a quiet tone throughout.
    fn sample() -> Project {
        let asset = |id, kind, has_audio, name: &str| Asset { id, kind, has_audio, name: name.into(), ..Default::default() };
        let clip = |id, asset, start_ms, in_ms, out_ms| Clip { id, asset, start_ms, in_ms, out_ms, ..Default::default() };
        Project {
            output: Output { width: 320, height: 240, fps: 25.0, ..Default::default() },
            assets: vec![
                asset(1, AssetKind::Video, true, "red.mp4"),
                asset(2, AssetKind::Video, false, "blue.mp4"),
                asset(3, AssetKind::Image, false, "green.png"),
                asset(4, AssetKind::Audio, true, "tone.wav"),
            ],
            tracks: vec![
                Track { id: 1, clips: vec![clip(1, 1, 0.0, 500.0, 2500.0), Clip { speed: 2.0, ..clip(2, 2, 3000.0, 0.0, 2000.0) }], ..Default::default() },
                Track { id: 2, clips: vec![Clip { scale: 0.5, opacity: 0.5, ..clip(3, 3, 1000.0, 0.0, 1000.0) }], ..Default::default() },
                Track { id: 3, kind: TrackKind::Audio, clips: vec![Clip { volume: 0.25, ..clip(4, 4, 500.0, 0.0, 3000.0) }], ..Default::default() },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn graph_places_and_mixes() {
        let mut p = sample();
        p.tracks[1].clips[0].rotate_deg = 30.0;
        p.tracks[1].clips[0].turn_deg = -90.0;
        p.tracks[1].clips[0].crop = Some(Crop { x: 0.25, y: 0.0, w: 0.5, h: 1.0 });
        let plan = p.plan(|a| Ok::<_, ()>(if a.id == 4 { "http://127.0.0.1:1/t/4".into() } else { a.name.clone() })).unwrap();
        let (inputs, graph) = render_graph(&plan);
        assert_eq!(inputs.iter().filter(|a| *a == "-i").count(), 5);
        assert_eq!(inputs.iter().filter(|a| *a == "-reconnect").count(), 1);
        assert!(graph.contains("color=c=0x000000:s=320x240:r=25:d=4.000000"), "{graph}");
        assert!(graph.contains("transpose=cclock,crop=w=iw*0.500000") && graph.contains("rotate=a=0.523598776"), "{graph}");
        assert!(graph.contains("colorchannelmixer=aa=0.5000") && graph.contains("adelay=delays=500:all=1"), "{graph}");
        assert!(graph.contains("amix=inputs=3:"), "silence, the red video and the tone: {graph}");
    }

    #[test]
    fn real_ffmpeg_renders_a_project() {
        let Ok(dir) = std::env::var("VP_TEST_FFMPEG") else { return };
        let ff = Ffmpeg::locate(&dir, &[]).expect("ffmpeg in VP_TEST_FFMPEG");
        let tmp = std::env::temp_dir().join(format!("vp-project-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let make = |args: &[&str], name: &str| {
            assert!(command(&ff.ffmpeg).args(["-v", "error", "-y"]).args(args).arg(tmp.join(name)).status().unwrap().success(), "{name}");
        };
        make(&["-f", "lavfi", "-i", "color=red:s=320x240:r=25:d=3", "-f", "lavfi", "-i", "sine=440:d=3", "-pix_fmt", "yuv420p"], "red.mp4");
        make(&["-f", "lavfi", "-i", "color=blue:s=640x480:r=30:d=2", "-pix_fmt", "yuv420p"], "blue.mp4");
        make(&["-f", "lavfi", "-i", "color=lime:s=64x48", "-frames:v", "1"], "green.png");
        make(&["-f", "lavfi", "-i", "sine=880:d=3"], "tone.wav");
        let p = sample();
        p.validate().unwrap();
        let plan = p.plan(|a| Ok::<_, ()>(tmp.join(&a.name).display().to_string())).unwrap();
        let out = tmp.join("out.mp4");
        ff.render_project(&plan, &out, 0, &[], &mut |_| {}, &AtomicBool::new(false)).unwrap();
        let probe = ff.probe(Input::File(out.clone())).unwrap();
        assert_eq!((probe.width, probe.height), (Some(320), Some(240)));
        assert_eq!(probe.audio_codec.as_deref(), Some("aac"));
        assert!((probe.duration_ms.unwrap() - 4000).abs() < 80, "{:?}", probe.duration_ms);
        // Colours at the centre and near a corner.
        let pixel = |t: f64, x: u32, y: u32| {
            let o = command(&ff.ffmpeg)
                .args(["-v", "error", "-ss", &t.to_string(), "-i"])
                .arg(&out)
                .args(["-frames:v", "1", "-vf", &format!("crop=2:2:{x}:{y},scale=1:1"), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                .output()
                .unwrap();
            [o.stdout[0], o.stdout[1], o.stdout[2]]
        };
        let is = |p: [u8; 3], want: [u8; 3]| p.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 40);
        assert!(is(pixel(0.5, 160, 120), [255, 0, 0]));
        assert!(is(pixel(1.5, 160, 120), [128, 128, 0]), "half green over red: {:?}", pixel(1.5, 160, 120));
        assert!(is(pixel(1.5, 10, 10), [255, 0, 0]), "outside the smaller picture");
        assert!(is(pixel(2.5, 160, 120), [0, 0, 0]), "the gap");
        assert!(is(pixel(3.8, 160, 120), [0, 0, 255]), "the end of the faster clip: {:?}", pixel(3.8, 160, 120));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
