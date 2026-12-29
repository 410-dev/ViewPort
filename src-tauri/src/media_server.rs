//! Loopback HTTP server for original media (Android).
//!
//! Android's WebView cannot play video from `vpmedia://`: it applies a request's `Range`
//! to intercepted responses itself, by skipping bytes in the body, so every range but
//! `bytes=0-` fails, and each intercepted body is copied whole into a Java array. There
//! the viewer loads media from `http://127.0.0.1:<port>/<token>/<id>` instead, answered by
//! the same code as `vpmedia://` (`media::answer`). The server binds to loopback only, and
//! the random token in the path keeps other apps on the device out.
//!
//! Android starts it with the app, desktops when a project render needs it (FFmpeg then
//! reads what is not a plain file through it).

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tauri::http::Response;
use tauri::{AppHandle, Runtime};

static BASE: OnceLock<String> = OnceLock::new();

/// Data served from memory while a render reads it, under negative ids (`/<token>/-<n>`).
static BLOBS: Mutex<BTreeMap<i64, Arc<Vec<u8>>>> = Mutex::new(BTreeMap::new());

/// Data on the server until dropped.
pub struct Blob(i64);

impl Blob {
    /// Needs the running server ([`start`]).
    pub fn new(data: Vec<u8>) -> Self {
        let mut blobs = BLOBS.lock().unwrap_or_else(|e| e.into_inner());
        let id = blobs.keys().next().copied().unwrap_or(0).min(0) - 1;
        blobs.insert(id, Arc::new(data));
        Self(id)
    }

    pub fn url(&self) -> Option<String> {
        Some(format!("{}/{}", BASE.get()?, self.0))
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        BLOBS.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

fn answer_blob(id: i64, range: Option<&str>) -> Response<Vec<u8>> {
    let blob = BLOBS.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned();
    let Some(data) = blob else { return Response::builder().status(404).body(Vec::new()).unwrap() };
    let mime = if data.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
    let r = Response::builder().header("Content-Type", mime).header("Accept-Ranges", "bytes");
    match range.map(|r| crate::media::parse_range(r, data.len() as u64)) {
        None => r.body(data.to_vec()).unwrap(),
        Some(None) => r.status(416).body(Vec::new()).unwrap(),
        Some(Some((a, b))) => r
            .status(206)
            .header("Content-Range", format!("bytes {a}-{b}/{}", data.len()))
            .body(data[a as usize..=b as usize].to_vec())
            .unwrap(),
    }
}

/// Failed accepts in a row after which the server listens again.
const REBIND_AFTER: u32 = 5;

/// Largest request head accepted.
const MAX_HEAD: usize = 16 * 1024;

/// Starts the server once. Returns the base URL (`http://127.0.0.1:<port>/<token>`).
pub fn start<R: Runtime>(app: &AppHandle<R>) -> std::io::Result<String> {
    if let Some(base) = BASE.get() {
        return Ok(base.clone());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let token = vp_crypto::random_hex(16).map_err(std::io::Error::other)?;
    let base = format!("http://127.0.0.1:{}/{token}", listener.local_addr()?.port());
    let app = app.clone();
    let prefix = format!("/{token}/");
    let addr = listener.local_addr()?;
    std::thread::spawn(move || {
        let mut listener = Some(listener);
        let mut failures = 0u32;
        loop {
            let Some(l) = &listener else {
                // Listen again on the same port: the WebView keeps using the same base URL.
                std::thread::sleep(Duration::from_millis(200));
                match TcpListener::bind(addr) {
                    Ok(fresh) => {
                        crate::applog::info("media-server", "listening again");
                        listener = Some(fresh);
                        failures = 0;
                    }
                    Err(e) if failures == REBIND_AFTER => {
                        crate::applog::warn("media-server", format!("cannot listen again: {e}"));
                        failures += 1;
                    }
                    Err(_) => {}
                }
                continue;
            };
            match l.accept() {
                Ok((stream, _)) => {
                    failures = 0;
                    let (app, prefix) = (app.clone(), prefix.clone());
                    std::thread::spawn(move || {
                        let _ = serve_connection(stream, &prefix, |id, range, fit| match id {
                            Some(id) if id < 0 => answer_blob(id, range.as_deref()),
                            _ => crate::media::answer(&app, id, range, fit),
                        });
                    });
                }
                Err(e) => {
                    // One failed accept is usually a client that gave up; a run of them means
                    // the socket went bad (it can while the app is in the background).
                    failures += 1;
                    if failures == 1 {
                        crate::applog::warn("media-server", format!("accept failed: {e}"));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    if failures >= REBIND_AFTER {
                        listener = None; // closed before binding the port again
                    }
                }
            }
        }
    });
    Ok(BASE.get_or_init(|| base).clone())
}

/// The base URL if the server runs.
pub fn base() -> Option<String> {
    BASE.get().cloned()
}

/// A parsed request: method, path and `Range` header.
struct Head {
    method: String,
    path: String,
    range: Option<String>,
    keep_alive: bool,
}

fn read_head(reader: &mut impl BufRead) -> std::io::Result<Option<Head>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(path), version) = (parts.next(), parts.next(), parts.next()) else {
        return Err(std::io::ErrorKind::InvalidData.into());
    };
    let mut head = Head {
        method: method.to_string(),
        path: path.to_string(),
        range: None,
        keep_alive: version != Some("HTTP/1.0"),
    };
    let mut size = line.len();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        size += n;
        if n == 0 || size > MAX_HEAD {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        let l = line.trim_end();
        if l.is_empty() {
            return Ok(Some(head));
        }
        if let Some((name, value)) = l.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("range") {
                head.range = Some(value.to_string());
            } else if name.eq_ignore_ascii_case("connection") {
                head.keep_alive = !value.eq_ignore_ascii_case("close");
            }
        }
    }
}

/// Answers requests on one connection (keep-alive) with `answer(id, range)`.
fn serve_connection(
    stream: TcpStream,
    prefix: &str,
    answer: impl Fn(Option<i64>, Option<String>, Option<u32>) -> Response<Vec<u8>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    while let Some(head) = read_head(&mut reader)? {
        let response = match head.path.strip_prefix(prefix) {
            Some(rest) if head.method == "GET" || head.method == "HEAD" => {
                let (path, query) = rest.split_once('?').map_or((rest, None), |(p, q)| (p, Some(q)));
                answer(path.parse::<i64>().ok(), head.range, crate::media::fit_param(query))
            }
            Some(_) => Response::builder().status(405).body(Vec::new()).unwrap(),
            None => Response::builder().status(404).body(Vec::new()).unwrap(),
        };
        write_response(&mut writer, &response, head.method == "HEAD", head.keep_alive)?;
        if !head.keep_alive {
            break;
        }
    }
    Ok(())
}

fn write_response(w: &mut impl Write, r: &Response<Vec<u8>>, head_only: bool, keep_alive: bool) -> std::io::Result<()> {
    let status = r.status();
    let mut out = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), status.canonical_reason().unwrap_or(""));
    for (name, value) in r.headers() {
        if name != tauri::http::header::CONTENT_LENGTH {
            out.push_str(&format!("{}: {}\r\n", name, value.to_str().unwrap_or("")));
        }
    }
    out.push_str(&format!("Content-Length: {}\r\n", r.body().len()));
    out.push_str("Cache-Control: no-store\r\n");
    out.push_str(if keep_alive { "Connection: keep-alive\r\n\r\n" } else { "Connection: close\r\n\r\n" });
    w.write_all(out.as_bytes())?;
    if !head_only {
        w.write_all(r.body())?;
    }
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn run(requests: &str) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve_connection(stream, "/tok/", |id, range, fit| {
                let body = format!("id={id:?} range={range:?} fit={fit:?}").into_bytes();
                Response::builder().status(206).header("Content-Range", "bytes 0-1/2").body(body).unwrap()
            })
            .unwrap();
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.write_all(requests.as_bytes()).unwrap();
        let mut out = String::new();
        client.read_to_string(&mut out).unwrap();
        server.join().unwrap();
        out
    }

    #[test]
    fn answers_ranges_and_keeps_alive() {
        let out = run(
            "GET /tok/27?v=1 HTTP/1.1\r\nHost: x\r\nRange: bytes=5-\r\n\r\nGET /tok/3?fit=4096 HTTP/1.1\r\nConnection: close\r\n\r\n",
        );
        assert!(out.starts_with("HTTP/1.1 206 Partial Content\r\n"), "{out}");
        assert!(out.contains("id=Some(27) range=Some(\"bytes=5-\") fit=None"));
        assert!(out.contains("id=Some(3) range=None fit=Some(4096)"));
        assert!(out.contains("Connection: close"));
        assert!(out.to_ascii_lowercase().contains("content-range: bytes 0-1/2"));
    }

    #[test]
    fn blobs_are_served_until_dropped() {
        let blob = Blob::new(b"0123456789".to_vec());
        let other = Blob::new(b"x".to_vec());
        assert!(blob.0 < 0 && other.0 < 0 && blob.0 != other.0);
        assert_eq!(answer_blob(blob.0, None).body(), b"0123456789");
        let part = answer_blob(blob.0, Some("bytes=2-4"));
        assert_eq!((part.status().as_u16(), part.body().as_slice()), (206, &b"234"[..]));
        let id = blob.0;
        drop(blob);
        assert_eq!(answer_blob(id, None).status(), 404);
        assert_eq!(answer_blob(other.0, None).status(), 200);
    }

    #[test]
    fn rejects_other_paths_and_methods() {
        let out = run("GET /other/1 HTTP/1.1\r\n\r\nPOST /tok/1 HTTP/1.1\r\nConnection: close\r\n\r\n");
        assert!(out.starts_with("HTTP/1.1 404"));
        assert!(out.contains("HTTP/1.1 405"));
        assert!(!out.contains("id="));
    }

    /// The server answers long files in pieces; FFmpeg has to read on (`VP_TEST_FFMPEG`).
    #[test]
    fn real_ffmpeg_reads_a_video_in_pieces() {
        let Ok(dir) = std::env::var("VP_TEST_FFMPEG") else { return };
        const PIECE: u64 = 50_000;
        let ff = vp_media::Ffmpeg::locate(&dir, &[]).expect("ffmpeg in VP_TEST_FFMPEG");
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("v.mp4");
        let made = std::process::Command::new(std::path::Path::new(&dir).join("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x480:rate=30", "-t", "4", "-pix_fmt", "yuv420p"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(made.success());
        let data = Arc::new(std::fs::read(&src).unwrap());
        assert!(data.len() as u64 > 6 * PIECE);
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/tok/7", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let data = data.clone();
                std::thread::spawn(move || {
                    let _ = serve_connection(stream, "/tok/", |_, range, _| {
                        let total = data.len() as u64;
                        let (a, b) = crate::media::parse_range(range.as_deref().unwrap_or("bytes=0-"), total).unwrap();
                        let b = b.min(a + PIECE - 1);
                        Response::builder()
                            .status(206)
                            .header("Accept-Ranges", "bytes")
                            .header("Content-Range", format!("bytes {a}-{b}/{total}"))
                            .body(data[a as usize..=b as usize].to_vec())
                            .unwrap()
                    });
                });
            }
        });
        use vp_core::project::{Asset, Clip, Output, Project, Track};
        let p = Project {
            output: Output { width: 320, height: 240, fps: 30.0, ..Default::default() },
            assets: vec![Asset { id: 1, ..Default::default() }],
            tracks: vec![Track { id: 1, clips: vec![Clip { id: 1, asset: 1, in_ms: 500.0, out_ms: 3500.0, ..Default::default() }], ..Default::default() }],
            ..Default::default()
        };
        let plan = p.plan(|_| Ok::<_, ()>(url.clone())).unwrap();
        let out = tmp.path().join("o.mp4");
        ff.render_project(&plan, &out, 0, &[], &mut |_| {}, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        // The last frame is the video's own at 3.4 s, not one held from where a piece ended.
        let grab = |f: &std::path::Path, t: f64| ff.frame(vp_media::Input::File(f.to_path_buf()), t, 320, None).unwrap();
        let px = |jpg: Vec<u8>| image::load_from_memory(&jpg).unwrap().to_rgb8().into_raw();
        let (a, b) = (px(grab(&out, 2.9)), px(grab(&src, 3.4)));
        let diff = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y) as u64).sum::<u64>() / a.len() as u64;
        assert!(diff < 12, "average difference {diff}");
    }

    #[test]
    fn head_has_no_body() {
        let out = run("HEAD /tok/9 HTTP/1.0\r\n\r\n");
        assert!(out.contains("Content-Length: "));
        assert!(!out.contains("id="));
    }
}
