//! The daemon is the bridge, so it is tested as one: a socket, JSON in,
//! JSON out, and the same calls the companion app makes against the
//! desktop.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;

use caprust_android::daemon::{Daemon, DaemonConfig};
use caprust_android::Paths;
use serde_json::{json, Value};

/// Whether ffmpeg is there. See the note in engine.rs.
fn have_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("caprust-daemon-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn sample_video(dir: &Path) -> PathBuf {
    let out = dir.join("clip.mp4");
    let o = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&out)
        .output()
        .expect("ffmpeg runs");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    out
}

/// A client that speaks the protocol the companion speaks.
struct Client {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next_id: i64,
    /// The token every call has to carry.
    token: String,
}

impl Client {
    fn connect(port: u16, token: &str) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("the daemon is listening");
        let reader = BufReader::new(stream.try_clone().unwrap());
        Self {
            reader,
            writer: stream,
            next_id: 1,
            token: token.to_string(),
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        // The protocol the desktop's MCP server speaks: a tool goes
        // through `tools/call`, with its name and its arguments in the
        // params. The token rides along there too: this transport has
        // no headers, so the two transports have to stay
        // interchangeable.
        let mut params = json!({
            "name": method,
            "arguments": params,
            "token": self.token,
        });
        if let Some(map) = params.as_object_mut() {
            map.insert("token".into(), Value::String(self.token.clone()));
        }
        let request = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params});
        let line = serde_json::to_string(&request).unwrap();
        self.writer.write_all(line.as_bytes()).unwrap();
        self.writer.write_all(b"\n").unwrap();
        self.writer.flush().unwrap();

        let mut reply = String::new();
        self.reader.read_line(&mut reply).expect("a reply");
        let value: Value = serde_json::from_str(reply.trim()).expect("JSON in the reply");
        assert_eq!(
            value.get("id").and_then(|i| i.as_i64()),
            Some(id),
            "the reply is ours"
        );
        value
    }

    /// The tools answer with JSON *text*, wrapped the way MCP wraps
    /// it: `{"content": [{"type": "text", "text": "..."}]}`. This
    /// unwraps that and parses the text.
    fn result_json(&mut self, method: &str, params: Value) -> Value {
        let raw = self.result(method, params);
        let text = raw
            .get("content")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("text"))
            .and_then(|t| t.as_str())
            .unwrap_or_else(|| panic!("{method} did not answer with text: {raw:?}"));
        serde_json::from_str(text).unwrap_or(Value::Null)
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let reply = self.call(method, params);
        if let Some(err) = reply.get("error") {
            panic!("{method} failed: {err}");
        }
        reply.get("result").cloned().unwrap_or(Value::Null)
    }
}

/// Start the daemon on a free port. Returns the port and the token.
fn start(dir: &Path) -> (u16, String) {
    start_with_probes(dir, PathBuf::from("ffmpeg"), PathBuf::from("ffprobe"))
}

/// Start the daemon with explicit ffmpeg/ffprobe paths, so a test can
/// simulate a missing libffprobe.so (as shipped in an older APK).
fn start_with_probes(dir: &Path, ffmpeg: PathBuf, ffprobe: PathBuf) -> (u16, String) {
    let paths = Paths {
        ffmpeg,
        ffprobe,
        models_dir: dir.join("models"),
        work_dir: dir.join("work"),
    };
    let mut config = DaemonConfig::new(paths, dir.join("project.caprust"));
    config.port = 0;

    // A free port, found by taking one and letting it go. The race
    // with another process taking it is the kind that does not happen
    // on a test machine.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a port");
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let token = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let token_for_thread = token.clone();
    std::thread::spawn(move || {
        // The daemon logs what goes wrong. Without this the test can
        // only see that the export did not finish, not why.
        let _ = tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_max_level(tracing::Level::INFO)
            .try_init();
        let daemon = Daemon::new(config).expect("the daemon starts");
        *token_for_thread.lock().unwrap() = daemon.token().to_string();
        let _ = daemon.serve(port);
    });
    // Wait for the daemon to have its token.
    for _ in 0..100 {
        let t = token.lock().unwrap().clone();
        if !t.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let t = token.lock().unwrap().clone();
    (port, t)
}

#[test]
fn the_daemon_answers_the_calls_the_companion_makes() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("calls");
    let clip = sample_video(&dir);
    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));

    let mut c = Client::connect(port, &token);

    // The project is empty to begin with.
    let clips = c.result_json("list_clips", json!({}));
    let clips: Vec<Value> = serde_json::from_value(clips).unwrap_or_default();
    assert!(clips.is_empty(), "a fresh project has no clips: {clips:?}");

    // Bring the file in.
    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media
        .get("media_id")
        .and_then(|i| i.as_str())
        .expect("the media has an id");
    // The tool itself does not probe; the daemon does it right after,
    // the way the desktop's background job does. Ask for the media
    // again and the length is there.
    let listed = c.result_json("list_media", json!({}));
    let listed: Vec<Value> = serde_json::from_value(listed).unwrap_or_default();
    assert_eq!(listed.len(), 1, "the media is in the library: {listed:?}");
    assert!(
        listed[0]
            .get("duration_ms")
            .and_then(|d| d.as_u64())
            .unwrap_or(0)
            > 0,
        "the media was probed: {listed:?}"
    );

    // Put it on the timeline.
    let added = c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 1, "start_ms": 0}),
    );
    assert!(
        added.is_string() || added.is_object(),
        "a clip came back: {added:?}"
    );

    let clips = c.result_json("list_clips", json!({}));
    let clips: Vec<Value> = serde_json::from_value(clips).unwrap_or_default();
    assert_eq!(clips.len(), 1, "the clip is on the timeline: {clips:?}");

    // A frame of the preview, as a JPEG in base64, in the same shape
    // every other answer comes in.
    let frame = c.result("preview_frame", json!({"width": 320}));
    let b64 = frame
        .get("content")
        .and_then(|v| v.get(0))
        .and_then(|v| v.get("text"))
        .and_then(|v| v.as_str())
        .expect("a frame");
    assert!(
        b64.len() > 1000,
        "the frame is a picture: {} bytes",
        b64.len()
    );
    assert!(
        b64.starts_with("/9j/"),
        "the frame is a JPEG: {}",
        &b64[..12.min(b64.len())]
    );
}

#[test]
fn the_daemon_drives_the_preview_transport() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("transport");
    let clip = sample_video(&dir);
    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));

    let mut c = Client::connect(port, &token);
    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media
        .get("media_id")
        .and_then(|i| i.as_str())
        .unwrap()
        .to_string();
    c.result_json(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 0, "start_ms": 0}),
    );

    // Play/pause must be handled by the phone's own session, not fall
    // through to the trait default "this host has no preview transport".
    let status = c.result_json("preview_status", json!({}));
    assert_eq!(status.get("playing").and_then(|v| v.as_bool()), Some(false));

    let played = c.result_json("preview_transport", json!({"action": "play"}));
    assert_eq!(played.get("handled").and_then(|v| v.as_bool()), Some(true));
    let status = c.result_json("preview_status", json!({}));
    assert_eq!(status.get("playing").and_then(|v| v.as_bool()), Some(true));

    // A frame advances the playhead while playing.
    let frame = c.result("preview_frame", json!({"width": 320}));
    assert!(
        frame.get("error").is_none(),
        "preview_frame did not fail: {frame:?}"
    );
    std::thread::sleep(std::time::Duration::from_millis(120));
    let frame = c.result("preview_frame", json!({"width": 320}));
    assert!(
        frame.get("error").is_none(),
        "preview_frame did not fail: {frame:?}"
    );
    let status = c.result_json("preview_status", json!({}));
    assert!(
        status.get("at_ms").and_then(|v| v.as_u64()).unwrap_or(0) > 0,
        "the playhead moved while playing: {status:?}"
    );

    let paused = c.result_json("preview_transport", json!({"action": "pause"}));
    assert_eq!(paused.get("handled").and_then(|v| v.as_bool()), Some(true));
    let status = c.result_json("preview_status", json!({}));
    assert_eq!(status.get("playing").and_then(|v| v.as_bool()), Some(false));

    let sought = c.result_json("preview_transport", json!({"action": "seek", "at_ms": 0}));
    assert_eq!(sought.get("handled").and_then(|v| v.as_bool()), Some(true));
    let status = c.result_json("preview_status", json!({}));
    assert_eq!(status.get("at_ms").and_then(|v| v.as_u64()), Some(0));
}

#[test]
fn the_daemon_starts_an_export_and_reports_the_progress() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("export");
    let clip = sample_video(&dir);
    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));

    let mut c = Client::connect(port, &token);
    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media.get("media_id").and_then(|i| i.as_str()).unwrap();
    c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 1, "start_ms": 0}),
    );

    let out = dir.join("story.mp4");
    c.result(
        "start_export",
        json!({"destination": out.to_string_lossy()}),
    );

    // The export runs in the daemon; give it a moment and ask.
    let mut finished = false;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let status = c.result_json("export_status", json!({}));
        let progress = status.get("progress").and_then(|p| p.as_f64());
        if progress.is_some_and(|p| p >= 1.0) {
            finished = true;
            break;
        }
    }
    assert!(finished, "the export finished");
    assert!(out.exists(), "the video is at {}", out.display());
    assert!(std::fs::metadata(&out).unwrap().len() > 1000);
}

#[test]
fn the_daemon_reloads_the_pinned_project_and_new_project_persists() {
    let dir = scratch("reload");
    // A project saved by a previous app run, at the pinned path.
    let mut saved = caprust_core::project::ProjectState::default();
    saved.name = "My Phone Project".into();
    caprust_core::project_io::save_project(&saved, &dir.join("project.caprust")).unwrap();

    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mut c = Client::connect(port, &token);
    let summary = c.result_json("get_project_summary", json!({}));
    assert_eq!(
        summary["name"], "My Phone Project",
        "the daemon loaded the pinned file: {summary:?}"
    );

    // new_project replaces it and writes the pinned file...
    let out = c.result_json(
        "new_project",
        json!({ "name": "Second Cut", "aspect": "16:9", "fps": 30, "base_resolution": 1080 }),
    );
    assert_eq!(out["ok"], true, "{out:?}");
    assert_eq!(out["name"], "Second Cut");
    assert!(dir.join("project.caprust").exists());

    // ...so a restarted daemon on the same path comes up with it.
    let (port2, token2) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mut c2 = Client::connect(port2, &token2);
    let summary2 = c2.result_json("get_project_summary", json!({}));
    assert_eq!(
        summary2["name"], "Second Cut",
        "a restart reloads what new_project saved: {summary2:?}"
    );
    assert_eq!(summary2["aspect_ratio"], "Landscape16x9");
}

#[test]
fn the_daemon_starts_empty_when_there_is_no_project_file() {
    let dir = scratch("fresh");
    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mut c = Client::connect(port, &token);
    let summary = c.result_json("get_project_summary", json!({}));
    assert_eq!(summary["clip_count"], 0, "{summary:?}");
    assert_eq!(summary["aspect_ratio"], "Portrait9x16", "{summary:?}");
    assert!(
        !dir.join("project.caprust").exists(),
        "nothing is written until new_project"
    );
}

/// The phone imports media and immediately adds it to the timeline, so the
/// clip is created with the media's initial 0 ms duration before the probe
/// lands. Probing must then update the clip too, or its duration stays 0,
/// `total_duration_sec` stays 0, and `preview_frame` fails with
/// "frame file missing" (os error 2) on every poll.
#[test]
fn probing_updates_a_clip_added_before_the_probe_finished() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("probe-clip");
    let clip = sample_video(&dir);
    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mut c = Client::connect(port, &token);

    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media
        .get("media_id")
        .and_then(|i| i.as_str())
        .expect("the media has an id");
    c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 1, "start_ms": 0}),
    );

    // The clip now has a real length once the daemon probes the media.
    let clips = c.result_json("list_clips", json!({}));
    let clips: Vec<Value> = serde_json::from_value(clips).unwrap_or_default();
    assert_eq!(clips.len(), 1, "one clip: {clips:?}");
    let dur = clips[0]
        .get("duration_ms")
        .and_then(|d| d.as_u64())
        .unwrap_or(0);
    assert!(dur > 0, "the clip got its probed duration: {clips:?}");

    // And the preview renders a real frame, not a "frame file missing" error.
    let frame = c.result("preview_frame", json!({"width": 320}));
    let b64 = frame
        .get("content")
        .and_then(|v| v.get(0))
        .and_then(|v| v.get("text"))
        .and_then(|v| v.as_str())
        .expect("a frame");
    assert!(
        b64.len() > 1000,
        "the frame is a picture: {} bytes",
        b64.len()
    );
}

/// The phone plays by calling `preview_transport(play)` and then polling
/// `preview_frame` on a 400 ms ticker. The playhead advances in wall
/// time, so it lands inside the last frame interval of the clip before
/// wrapping to 0. Output-side `-ss` past the last frame used to make
/// ffmpeg exit 0 without writing a file -> "-32000 frame file missing"
/// on play. Polling across the whole clip must never return an error.
#[test]
fn playing_through_the_end_never_reports_frame_file_missing() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("play-tail");
    let clip = sample_video(&dir);
    let (port, token) = start(&dir);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let mut c = Client::connect(port, &token);

    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media.get("media_id").and_then(|i| i.as_str()).unwrap();
    c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 1, "start_ms": 0}),
    );
    let started = c.result_json("preview_transport", json!({"action": "play"}));
    assert_eq!(started.get("handled").and_then(|v| v.as_bool()), Some(true));

    // 400 ms ticks across a 2 s clip, long enough to cross the tail.
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(400));
        let reply = c.call("preview_frame", json!({"width": 320}));
        assert!(
            reply.get("error").is_none(),
            "preview_frame failed while playing: {reply:?}"
        );
        let text = reply
            .get("result")
            .and_then(|v| v.get("content"))
            .and_then(|v| v.get(0))
            .and_then(|v| v.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        assert!(!text.is_empty(), "a frame came back on tick");
    }
}

/// The real streaming preview: play the timeline, then read the binary
/// stream socket the phone app uses and confirm JPEG frames arrive.
#[test]
fn play_streams_jpeg_frames_over_the_binary_socket() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("stream_socket");
    let clip = sample_video(&dir);
    let bin = env!("CARGO_BIN_EXE_caprust-androidd");
    let mut child = std::process::Command::new(bin)
        .args([
            "--ffmpeg",
            "ffmpeg",
            "--ffprobe",
            "ffprobe",
            "--models",
            dir.join("models").to_string_lossy().as_ref(),
            "--work",
            dir.join("work").to_string_lossy().as_ref(),
            "--project",
            dir.join("project.caprust").to_string_lossy().as_ref(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the daemon binary runs");
    use std::io::BufRead;
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .expect("the daemon prints its startup line");
    let parts: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(
        parts.len(),
        3,
        "startup line is 'port token stream_port': {line:?}"
    );
    let port: u16 = parts[0].parse().unwrap();
    let token = parts[1];
    let stream_port: u16 = parts[2].parse().unwrap();

    let mut c = Client::connect(port, token);
    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media.get("media_id").and_then(|i| i.as_str()).unwrap();
    c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 1, "start_ms": 0}),
    );

    // Connect the binary stream socket before pressing play, just like the
    // Kotlin editor does.
    let stream =
        TcpStream::connect(("127.0.0.1", stream_port)).expect("stream socket is listening");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(15)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    c.result_json("preview_transport", json!({"action": "play"}));

    let mut videos = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while videos < 3 && std::time::Instant::now() < deadline {
        let mut head = [0u8; 5];
        reader
            .read_exact(&mut head)
            .expect("a framed packet header");
        let kind = head[0];
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let mut payload = vec![0u8; len];
        reader
            .read_exact(&mut payload)
            .expect("a framed packet payload");
        if kind == 1 {
            assert_eq!(&payload[0..2], &[0xFF, 0xD8], "video packet is a JPEG");
            videos += 1;
        }
    }
    c.result_json("preview_transport", json!({"action": "pause"}));
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        videos >= 3,
        "expected at least 3 streamed JPEG frames, got {videos}"
    );
}

/// An APK that forgot to ship libffprobe.so has a daemon whose --ffprobe
/// path points at a missing file. Importing and adding a clip must still
/// give the clip a real, non-zero duration via the ffmpeg fallback, so the
/// timeline can play instead of sitting at 0 s.
#[test]
fn a_missing_ffprobe_still_gives_imported_clips_a_real_duration() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("missing-ffprobe");
    let clip = sample_video(&dir);
    let (port, token) = start_with_probes(
        &dir,
        PathBuf::from("ffmpeg"),
        dir.join("no-such-libffprobe.so"),
    );
    std::thread::sleep(std::time::Duration::from_millis(200));
    let mut c = Client::connect(port, &token);

    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media
        .get("media_id")
        .and_then(|i| i.as_str())
        .expect("the media has an id");
    c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 0, "start_ms": 0}),
    );

    let clips = c.result_json("list_clips", json!({}));
    let clips: Vec<Value> = serde_json::from_value(clips).unwrap_or_default();
    assert_eq!(clips.len(), 1, "one clip: {clips:?}");
    let dur = clips[0]
        .get("duration_ms")
        .and_then(|d| d.as_u64())
        .unwrap_or(0);
    assert_eq!(
        dur, 2000,
        "the ffmpeg fallback probed the 2 s clip: {clips:?}"
    );
}

/// After the first play reaches the end of the timeline, pressing play
/// again must restart from 0 and stream fresh frames. Two things break
/// replay if either is missing: the transport leaving the playhead at or
/// past the end (so ffmpeg starts past the last frame and emits nothing),
/// and the old stream writer stealing the new client's first packets.
#[test]
fn replay_after_the_first_play_streams_fresh_frames() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg on this machine: the test has nothing to say");
        return;
    }
    let dir = scratch("replay");
    let clip = sample_video(&dir);
    let bin = env!("CARGO_BIN_EXE_caprust-androidd");
    let mut child = std::process::Command::new(bin)
        .args([
            "--ffmpeg",
            "ffmpeg",
            "--ffprobe",
            "ffprobe",
            "--models",
            dir.join("models").to_string_lossy().as_ref(),
            "--work",
            dir.join("work").to_string_lossy().as_ref(),
            "--project",
            dir.join("project.caprust").to_string_lossy().as_ref(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the daemon binary runs");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .expect("the daemon prints its startup line");
    let parts: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(
        parts.len(),
        3,
        "startup line is 'port token stream_port': {line:?}"
    );
    let port: u16 = parts[0].parse().unwrap();
    let token = parts[1];
    let stream_port: u16 = parts[2].parse().unwrap();

    let mut c = Client::connect(port, token);
    let media = c.result_json("add_media", json!({"path": clip.to_string_lossy()}));
    let media_id = media.get("media_id").and_then(|i| i.as_str()).unwrap();
    c.result(
        "add_clip_to_timeline",
        json!({"media_id": media_id, "track_index": 0, "start_ms": 0}),
    );

    // Read framed packets until the stream ends or we have enough frames.
    fn drain(sock: TcpStream, stop_after: usize, stop_at_end: bool) -> (usize, bool) {
        let mut reader = BufReader::new(sock);
        let mut videos = 0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            let mut head = [0u8; 5];
            if reader.read_exact(&mut head).is_err() {
                break;
            }
            let kind = head[0];
            let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
            let mut payload = vec![0u8; len];
            if reader.read_exact(&mut payload).is_err() {
                break;
            }
            match kind {
                1 => {
                    assert_eq!(&payload[0..2], &[0xFF, 0xD8], "video packet is a JPEG");
                    videos += 1;
                }
                3 => return (videos, true),
                _ => {}
            }
            if !stop_at_end && videos >= stop_after {
                return (videos, false);
            }
        }
        (videos, false)
    }

    // First play: connect, play, drain through the end of the stream.
    let stream1 =
        TcpStream::connect(("127.0.0.1", stream_port)).expect("stream socket is listening");
    c.result_json("preview_transport", json!({"action": "play"}));
    let (first, ended) = drain(stream1, usize::MAX, true);
    assert!(
        first >= 3 && ended,
        "first play streamed {first} frames, ended={ended}"
    );
    c.result_json("preview_transport", json!({"action": "pause"}));

    // Put the playhead past the end of the 2 s timeline, the way a real
    // pause after a full play leaves it (and a bit beyond, as audio pacing
    // can overshoot). A fresh play must wrap back to 0.
    c.result_json(
        "preview_transport",
        json!({"action": "seek", "at_ms": 5000}),
    );

    // Replay: a brand-new client socket, just like StreamPreview stop/start.
    let stream2 =
        TcpStream::connect(("127.0.0.1", stream_port)).expect("stream socket accepts replay");
    c.result_json("preview_transport", json!({"action": "play"}));
    let (second, _) = drain(stream2, 3, false);
    c.result_json("preview_transport", json!({"action": "pause"}));
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        second >= 3,
        "replay after the first play must stream fresh frames, got {second}"
    );
}
