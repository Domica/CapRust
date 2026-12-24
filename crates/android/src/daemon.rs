//! The daemon: the engine behind a socket.
//!
//! The phone app does not call the engine directly. It starts this
//! program and talks to it over a loopback socket, in the same
//! newline-delimited JSON the desktop's MCP server speaks. Two
//! reasons for that shape and not JNI:
//!
//! - The Kotlin side gets one client, not two. The companion app
//!   already speaks this protocol against the desktop, and the editor
//!   app can speak it against the phone's own engine without a second
//!   implementation of anything.
//! - A renderer that crashes takes the daemon down, not the app. The
//!   app can say so and start it again.
//!
//! The tools are the MCP ones, unchanged: this daemon serves the same
//! `add_media`, `add_clip_to_timeline`, `list_clips` and the rest, so
//! a client cannot tell the two apart.

use anyhow::{Context, Result};
use caprust_core::commands::UndoStack;
use caprust_core::project::ProjectState;
use caprust_core::recent::RecentProject;
use caprust_mcp_core::server::{Ctx, Server, SessionControl};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::stream::StreamBridge;
use crate::{Paths, Session};

/// What the daemon needs to run.
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    pub paths: Paths,
    /// Where the project is saved.
    pub project_path: PathBuf,
    /// The port to listen on. 0 means "any free port".
    pub port: u16,
}

impl DaemonConfig {
    pub fn new(paths: Paths, project_path: PathBuf) -> Self {
        Self {
            paths,
            project_path,
            port: 0,
        }
    }
}

/// The session the MCP tools talk to.
///
/// The preview and the export are the two things the project alone
/// cannot answer, and both need the project. The project is borrowed
/// while the tools run, so this records what was asked for and the
/// daemon does it once the borrow is released -- the same deferral the
/// desktop uses for a project swap.
#[derive(Debug)]
pub struct PhoneSession {
    /// The playhead the preview renders at.
    pub playhead_ms: u64,
    /// Whether the preview transport is playing.
    pub playing: bool,
    /// Wall-clock anchor for advancing [playhead_ms] while playing.
    pub last_tick: Option<std::time::Instant>,
    /// Length of the timeline, refreshed from the project on every call.
    /// Used so pressing play at the end of the timeline restarts at 0
    /// instead of spawning a renderer past the last frame (no output).
    pub total_duration_ms: u64,
    /// Length of one frame at the project's rate, refreshed next to
    /// [total_duration_ms]. A playhead within one frame of the end has no
    /// frame left to show, so playback from there wraps to 0.
    pub frame_ms: u64,
    /// The export that was asked for, and where it goes.
    pub pending_export: Option<PathBuf>,
    /// The export that is running.
    pub export_rx: Option<Receiver<caprust_media_io::exporter::ExportEvent>>,
    /// How far the running export has got.
    pub export_progress: Option<f32>,
    /// The last preview frame, as a JPEG.
    pub last_frame: Option<Vec<u8>>,
    /// The width the last frame was rendered at.
    pub last_frame_w: u32,
}

impl Default for PhoneSession {
    fn default() -> Self {
        Self::new()
    }
}

impl PhoneSession {
    pub fn new() -> Self {
        Self {
            playhead_ms: 0,
            playing: false,
            last_tick: None,
            total_duration_ms: 0,
            frame_ms: 34,
            pending_export: None,
            export_rx: None,
            export_progress: None,
            last_frame: None,
            last_frame_w: 320,
        }
    }

    /// Move the playhead forward by elapsed wall time while playing.
    /// Called on each transport change and before each preview frame.
    pub fn advance(&mut self) {
        if !self.playing {
            return;
        }
        let now = std::time::Instant::now();
        if let Some(prev) = self.last_tick {
            let dt = now.duration_since(prev).as_millis() as u64;
            self.playhead_ms = self.playhead_ms.saturating_add(dt);
        }
        self.last_tick = Some(now);
    }
}

impl SessionControl for PhoneSession {
    fn recent(&self) -> Vec<RecentProject> {
        Vec::new()
    }

    fn request_open(&mut self, path: &Path) -> Result<(), String> {
        let _ = path;
        Err("the phone app edits one project at a time".into())
    }

    fn preview_frame(&self, _max_w: u32) -> Result<Option<String>, String> {
        match &self.last_frame {
            Some(jpeg) => Ok(Some(base64(jpeg))),
            None => Ok(None),
        }
    }

    /// The phone has no background playback thread: the app polls
    /// `preview_frame` on a ticker, and each poll advances the playhead
    /// by the wall-clock time since the last one. That keeps play/pause
    /// and seek honest without a second thread in the daemon.
    fn preview_transport(&mut self, action: &str, at_ms: Option<u64>) -> Result<bool, String> {
        let now = std::time::Instant::now();
        // Starting playback when the playhead is at or past the end of the
        // timeline (e.g. pressing play again after the first play finished)
        // would spawn ffmpeg at a timestamp with no frames. That emits
        // PACKET_END immediately, so the app looks like it can never replay.
        // Wrap to the beginning, the same rule render_preview() uses.
        //
        // A clamped seek lands at most one millisecond before the end
        // (`total - 1`), which is still inside the last frame's span: ffmpeg
        // has no frame to emit from there either. Treat the length of one
        // frame at the project's rate as "the end" so a replay from a
        // clamped seek wraps just like one from an unclamped seek past the
        // end.
        let frame_ms = self.frame_ms.max(1);
        let mut start_from_zero = || {
            if self.total_duration_ms > 0
                && self.playhead_ms.saturating_add(frame_ms) >= self.total_duration_ms
            {
                self.playhead_ms = 0;
            }
        };
        match action {
            "play" => {
                start_from_zero();
                self.playing = true;
                self.last_tick = Some(now);
            }
            "pause" => {
                self.advance();
                self.playing = false;
                self.last_tick = None;
            }
            "toggle" => {
                if self.playing {
                    self.advance();
                    self.playing = false;
                    self.last_tick = None;
                } else {
                    start_from_zero();
                    self.playing = true;
                    self.last_tick = Some(now);
                }
            }
            "seek" | "seek_back" | "seek_fwd" => {
                // The MCP layer resolves seek_back/seek_fwd into an absolute
                // at_ms before it reaches the host, so all three land here
                // with a concrete target. Clamp it inside the project so a
                // seek past the end does not render a frame that is not there;
                // a seek with no target (an older client) leaves the playhead
                // where it was rather than jumping to 0.
                let mut target = at_ms.unwrap_or(self.playhead_ms);
                if self.total_duration_ms > 0 {
                    target = target.min(self.total_duration_ms.saturating_sub(1));
                }
                self.playhead_ms = target;
                self.last_tick = if self.playing { Some(now) } else { None };
            }
            other => return Err(format!("unknown transport action: {other}")),
        }
        Ok(true)
    }

    fn preview_status(&self) -> Option<(bool, u64)> {
        // While the streaming preview plays, no preview_frame ticks call
        // advance(), so report the live wall-clock position here. Relative
        // seeks (seek_back/seek_fwd) compute their target from this value,
        // and the paused still frame after a pause uses the last advance().
        let at = if self.playing {
            self.last_tick
                .map(|t| {
                    self.playhead_ms
                        .saturating_add(t.elapsed().as_millis() as u64)
                })
                .unwrap_or(self.playhead_ms)
        } else {
            self.playhead_ms
        };
        Some((self.playing, at))
    }

    fn export_progress(&self) -> Option<f32> {
        self.export_progress
    }

    fn request_export(&mut self, destination: &str) -> Result<(), String> {
        if destination.trim().is_empty() {
            return Err("the export needs a destination".into());
        }
        self.pending_export = Some(PathBuf::from(destination));
        Ok(())
    }
}

/// Base64, without pulling in a crate for it.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The daemon: a project, an undo stack and a socket.
pub struct Daemon {
    server: Server,
    project: ProjectState,
    undo: UndoStack,
    session: PhoneSession,
    project_path: PathBuf,
    paths: Paths,
    /// The token the client has to send.
    ///
    /// The MCP protocol asks every call to carry one, and the server
    /// refuses the ones that do not. On a phone the daemon and the app
    /// are the same device on loopback, so there is nobody to pair --
    /// but the check is the server's, not the app's, so the daemon
    /// mints a token at startup and hands it to the app. It never
    /// leaves the device.
    token: String,
    /// The binary streaming preview socket, kept in sync with the
    /// transport: play publishes a `MobilePreview`, pause/seek replace it.
    stream: Arc<StreamBridge>,
    /// The playhead the current `MobilePreview` was started at, so a
    /// plain time-advance tick does not respawn the renderer.
    stream_started_at_ms: Option<u64>,
}

/// The project a phone starts with when there is no saved one: empty,
/// portrait-first, since the editor is built for vertical video.
fn fresh_phone_project() -> ProjectState {
    let mut project = ProjectState::default();
    project.aspect_ratio = caprust_core::aspect_ratio::AspectRatio::Portrait9x16;
    project
}

impl Daemon {
    pub fn new(config: DaemonConfig) -> Result<Self> {
        // The phone edits one pinned project, and that project survives
        // app restarts through this file: load it when it is there. A
        // missing file starts empty (the first `new_project` call
        // writes it); a corrupt one must not take the daemon down, so it
        // starts empty too, with a warning in the log.
        let project = if config.project_path.exists() {
            match caprust_core::project_io::load_project(&config.project_path) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        "could not load {}: {e:#}; starting with an empty project",
                        config.project_path.display()
                    );
                    fresh_phone_project()
                }
            }
        } else {
            fresh_phone_project()
        };
        let token = uuid::Uuid::new_v4().to_string();
        let mut server = Server::new();
        server.load_token(Some(token.clone()));
        Ok(Self {
            server,
            project,
            undo: UndoStack::default(),
            session: PhoneSession::new(),
            project_path: config.project_path,
            paths: config.paths,
            token,
            stream: Arc::new(StreamBridge::new()),
            stream_started_at_ms: None,
        })
    }

    /// Length of one frame at `rate`, rounded up to a whole millisecond
    /// (never zero), so playback can tell "the last frame is done" from
    /// "the playhead sits inside the last frame".
    fn frame_ms(rate: &caprust_core::frame_rate::FrameRate) -> u64 {
        let num = rate.num.max(1) as u64;
        let den = rate.den.max(1) as u64;
        (den * 1000).div_ceil(num).max(1)
    }

    /// The token the client has to send with every call.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Listen and serve, one control client at a time plus a binary
    /// preview stream socket.
    ///
    /// The control port, the token and the stream port are printed on
    /// stdout the moment they are known, so the app that starts this
    /// does not have to guess either: one line, `port token stream_port`.
    pub fn serve(mut self, port: u16) -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .with_context(|| format!("listen on 127.0.0.1:{port}"))?;
        let actual = listener.local_addr()?.port();
        let (stream_port, _stream_thread) = self.stream.serve()?;
        println!("{} {} {}", actual, self.token, stream_port);
        use std::io::Write as _;
        std::io::stdout().flush().ok();

        for stream in listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("the daemon could not accept a connection: {e}");
                    continue;
                }
            };
            if let Err(e) = self.serve_one(stream) {
                tracing::warn!("the daemon closed a connection: {e}");
            }
        }
        Ok(())
    }

    /// Serve one client until it goes away.
    fn serve_one(&mut self, stream: std::net::TcpStream) -> Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut writer = stream;
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return Ok(()),
                Ok(_) => {}
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let reply = self.handle(trimmed);
            writer.write_all(reply.as_bytes())?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
    }

    /// Answer one request.
    pub fn handle(&mut self, line: &str) -> String {
        // The preview is answered here, not by the tool: it needs the
        // project, and the project is borrowed while the tools run.
        if let Some(reply) = self.answer_preview(line) {
            return reply.to_string();
        }

        let request: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {"code": -32700, "message": format!("bad JSON: {e}")},
                })
                .to_string()
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);

        let reply = {
            let mut ctx = Ctx {
                project: &mut self.project,
                undo: &mut self.undo,
                project_path: &self.project_path,
                session: Some(&mut self.session),
            };
            self.server.handle_line(line, &mut ctx)
        };

        let reply = match reply {
            Some(r) => r,
            None => return String::new(),
        };
        // Anything the session recorded is done now, with the project
        // free.
        self.run_pending();
        // Keep the binary streaming preview in step with the transport.
        // Only transport actions drive it: play/toggle/seek while playing
        // (re)spawn the renderer at the playhead; pause tears it down.
        let transport_action = request
            .get("params")
            .and_then(|p| p.get("arguments"))
            .and_then(|a| a.get("action"))
            .and_then(Value::as_str)
            .filter(|_| {
                request
                    .get("params")
                    .and_then(|p| p.get("name"))
                    .and_then(|n| n.as_str())
                    == Some("preview_transport")
            });
        self.sync_stream(transport_action);
        let _ = id;
        reply
    }

    /// Start, restart or stop the streaming preview after a transport
    /// action. Play/seek spawn one long-lived ffmpeg at the playhead;
    /// pause drops it so no renderer keeps burning CPU.
    fn sync_stream(&mut self, action: Option<&str>) {
        let Some(_action) = action else { return };
        if !self.session.playing {
            self.stream.clear();
            self.stream_started_at_ms = None;
            return;
        }
        let at = self.session.playhead_ms;
        match self.start_stream(at) {
            Ok(()) => self.stream_started_at_ms = Some(at),
            Err(e) => {
                tracing::warn!("could not start the streaming preview: {e:#}");
                self.stream.clear();
                self.stream_started_at_ms = None;
            }
        }
    }

    /// Build the plan at the playhead and publish a `MobilePreview` into
    /// the stream bridge.
    fn start_stream(&mut self, at_ms: u64) -> Result<()> {
        use caprust_core::project::VideoEncoder;
        use caprust_media_io::export::RateMode;
        use caprust_media_io::export_graph::plan_from_project;

        let (pw, ph) = self.project.project_dimensions();
        // Cap the long side at 360 px for phone CPU: portrait 9:16 becomes
        // ~202x360, portrait MJPEG at q=5 is a few KB per frame.
        let (w, h) = caprust_media_io::player::preview_size(pw, ph, 360);
        let (fps_num, fps_den) = (
            self.project.frame_rate.num as i64,
            self.project.frame_rate.den as i64,
        );
        let plan = plan_from_project(
            &self.project,
            w,
            h,
            fps_num,
            fps_den,
            23,
            RateMode::Vbr,
            8000,
            "veryfast",
            &self.paths.models_dir,
            at_ms,
            VideoEncoder::H264Cpu,
        )?;
        let pcm = self
            .paths
            .work_dir
            .join("preview")
            .join(format!("stream-{}.pcm", std::process::id()));
        let (preview, rx) = caprust_media_io::mobile_preview::MobilePreview::spawn(
            &self.paths.ffmpeg,
            &plan,
            at_ms,
            &pcm,
        )?;
        self.stream.publish(preview, rx);
        Ok(())
    }

    /// The preview, answered with the project to ourselves.
    ///
    /// Returns the result value, which is wrapped in the content array
    /// the protocol uses.
    fn answer_preview(&mut self, line: &str) -> Option<Value> {
        let request: Value = serde_json::from_str(line).ok()?;
        if request.get("method").and_then(|m| m.as_str()) != Some("tools/call") {
            return None;
        }
        let name = request
            .get("params")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str());
        if name != Some("preview_frame") {
            return None;
        }
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let width = request
            .get("params")
            .and_then(|p| p.get("arguments"))
            .and_then(|a| a.get("width"))
            .and_then(|w| w.as_u64())
            .unwrap_or(320)
            .clamp(64, 1280) as u32;

        match self.render_preview(width) {
            Ok(Some(jpeg)) => {
                let b64 = base64(&jpeg);
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{"type": "text", "text": b64}],
                        "isError": false,
                    },
                }))
            }
            Ok(None) => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": ""}],
                    "isError": false,
                },
            })),
            Err(e) => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32000, "message": format!("{e:#}")},
            })),
        }
    }

    /// Render the preview frame at the playhead.
    fn render_preview(&mut self, width: u32) -> Result<Option<Vec<u8>>> {
        let (w, h) = self.project.project_dimensions();
        self.session.advance();
        let at = self.session.playhead_ms;
        // Clamp the playhead to the project so a seek past the end does
        // not render a black frame forever.
        let total_ms = self
            .project
            .clips()
            .iter()
            .map(|c| c.start_time_ms.saturating_add(c.duration_ms))
            .max()
            .unwrap_or(0);
        self.session.total_duration_ms = total_ms;
        self.session.frame_ms = Self::frame_ms(&self.project.frame_rate);
        let at = if total_ms > 0 && at >= total_ms {
            self.session.playhead_ms = 0;
            self.session.last_tick = Some(std::time::Instant::now());
            0
        } else {
            at
        };
        let frame = crate::render_preview_frame(&self.project, &self.paths, w, h, at)?;
        let bytes = std::fs::read(&frame)?;
        self.session.last_frame = Some(bytes.clone());
        self.session.last_frame_w = width;
        Ok(Some(bytes))
    }

    /// Probe the media that has not been probed yet.
    ///
    /// The desktop does this in a background job. The daemon has no
    /// background, so it does it between calls: a file that arrived
    /// without a length is a clip without a length, and the export
    /// would render nothing.
    fn probe_new_media(&mut self) {
        let pending: Vec<(uuid::Uuid, String)> = self
            .project
            .media()
            .items
            .iter()
            .filter(|m| !m.probe_done)
            .map(|m| (m.id, m.path.clone()))
            .collect();
        for (id, path) in pending {
            let mut probe = caprust_media_io::ffprobe::probe(&self.paths.ffprobe, Path::new(&path));
            // ffprobe can fail to spawn (a missing libffprobe.so in an older
            // APK) or return no duration for a container whose length only
            // the demuxer knows. ffmpeg -i prints `Duration: HH:MM:SS.xx`
            // without decoding, so fall back to it rather than leaving the
            // clip at 0 ms -- a 0 ms clip makes total_duration_sec 0 and the
            // preview produces nothing.
            let duration_ms = match &probe {
                Ok(p) if p.duration_ms > 0 => p.duration_ms,
                _ => caprust_media_io::ffprobe::probe_duration_via_ffmpeg(
                    &self.paths.ffmpeg,
                    Path::new(&path),
                )
                .unwrap_or(0),
            };
            let probe = match &mut probe {
                Ok(p) => {
                    p.duration_ms = duration_ms;
                    Some(p.clone())
                }
                Err(_) if duration_ms > 0 => Some(caprust_media_io::ffprobe::MediaProbe {
                    duration_ms,
                    width: None,
                    height: None,
                    fps: None,
                    has_video: false,
                    has_audio: true,
                }),
                Err(_) => None,
            };
            let Some(probe) = probe else { continue };
            if let Some(item) = self
                .project
                .media_mut()
                .items
                .iter_mut()
                .find(|m| m.id == id)
            {
                item.duration_ms = probe.duration_ms;
                item.has_audio = probe.has_audio;
                item.probe_done = true;
            }
            // A clip placed right after `add_media` was built with the
            // media's initial 0 ms duration, before the probe finished.
            // The desktop does this in `media_jobs::drain`; the daemon has
            // no background job, so update the clips here. Otherwise the
            // clip stays 0 ms, `total_duration_sec` is 0, and the preview
            // renders no frame at all ("frame file missing", os error 2).
            if probe.duration_ms > 0 {
                let target_ids: Vec<uuid::Uuid> = self
                    .project
                    .clips()
                    .iter()
                    .filter(|c| c.media_id == Some(id))
                    .map(|c| c.id)
                    .collect();
                for cid in target_ids {
                    self.project.modify_clip_by_id(cid, |c| {
                        let was_placeholder = c.source_duration_ms == 0;
                        c.source_duration_ms = c.source_duration_ms.max(probe.duration_ms);
                        if was_placeholder {
                            // Replace the 3 s placeholder with the exact probe
                            // length, even when the source is shorter than 3 s.
                            c.duration_ms = probe.duration_ms;
                        }
                    });
                }
            }
        }
    }

    /// Do what the session recorded: probe the new media, start the
    /// export, keep the progress fresh.
    fn run_pending(&mut self) {
        self.probe_new_media();
        // Keep the timeline length current for the transport's end-of-timeline
        // wrap. Clips added or resized in the tool calls just before this run
        // are already in self.project by the time we get here.
        self.session.total_duration_ms = self
            .project
            .clips()
            .iter()
            .map(|c| c.start_time_ms.saturating_add(c.duration_ms))
            .max()
            .unwrap_or(0);
        self.session.frame_ms = Self::frame_ms(&self.project.frame_rate);

        if let Some(destination) = self.session.pending_export.take() {
            let (w, h) = self.project.project_dimensions();
            let engine = Session::with_render_size(self.project.clone(), self.paths.clone(), w, h);
            match engine.export(&destination) {
                Ok(rx) => {
                    self.session.export_rx = Some(rx);
                    self.session.export_progress = Some(0.0);
                }
                Err(e) => {
                    tracing::warn!("the export did not start: {e:#}");
                    self.session.export_progress = None;
                }
            }
        }

        // Drain whatever the export has to say.
        let mut done = false;
        if let Some(rx) = &self.session.export_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    caprust_media_io::exporter::ExportEvent::Progress(p) => {
                        self.session.export_progress = Some(p)
                    }
                    caprust_media_io::exporter::ExportEvent::Finished { .. } => {
                        self.session.export_progress = Some(1.0);
                        done = true;
                    }
                    caprust_media_io::exporter::ExportEvent::Failed(msg) => {
                        tracing::warn!("the export failed: {msg}");
                        self.session.export_progress = None;
                        done = true;
                    }
                    caprust_media_io::exporter::ExportEvent::Log(line) => {
                        tracing::info!("ffmpeg: {line}");
                    }
                    _ => {}
                }
            }
        }
        if done {
            self.session.export_rx = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seeking past the end clamps inside the timeline, so the paused still
    /// frame lands on the last frame instead of failing to render. Playing
    /// from that clamped position wraps to 0 (the last frame has nothing
    /// left to stream), so replay keeps working.
    #[test]
    fn seek_past_the_end_clamps_and_play_from_the_clamped_end_wraps() {
        let mut s = PhoneSession::new();
        s.total_duration_ms = 2000;
        s.frame_ms = 34;

        s.preview_transport("seek", Some(5000)).unwrap();
        assert_eq!(s.playhead_ms, 1999, "seek clamps to the last millisecond");

        s.preview_transport("play", None).unwrap();
        assert_eq!(
            s.playhead_ms, 0,
            "playing from inside the last frame wraps to the start"
        );
    }

    /// A seek with no target does not jump to 0; it leaves the playhead
    /// where it was (an older client sending no at_ms).
    #[test]
    fn seek_without_a_target_keeps_the_playhead() {
        let mut s = PhoneSession::new();
        s.total_duration_ms = 2000;
        s.frame_ms = 34;
        s.preview_transport("seek", Some(700)).unwrap();
        s.preview_transport("seek", None).unwrap();
        assert_eq!(s.playhead_ms, 700);
    }

    /// Starting from a spot with frames ahead does not wrap.
    #[test]
    fn play_from_the_start_stays_at_zero() {
        let mut s = PhoneSession::new();
        s.total_duration_ms = 2000;
        s.frame_ms = 34;
        s.preview_transport("play", None).unwrap();
        assert_eq!(s.playhead_ms, 0);
        assert!(s.playing);
    }
}
