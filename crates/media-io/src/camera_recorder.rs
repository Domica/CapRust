//! Live camera capture for overlay clips.
//!
//! This deliberately records to a file with the already-shipped ffmpeg
//! instead of adding a live socket input to the export filtergraph. The UI
//! inserts the finished file as an ordinary `Clip::new_video` with an
//! `OverlayPlacement`, so preview and export keep using the same code path
//! as an imported reaction video. No new crate is needed.
//!
//! Supported inputs: the platform's default camera, an explicit device
//! name/path/index, or a stream URL (IP camera / phone cam app over LAN).
//! Audio is not captured here: the microphone path stays separate, so a
//! webcam with a built-in mic does not silently replace voice narration.

use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What ffmpeg should use as input. `Default` is resolved with the
/// platform's usual demuxer; `Device` is a dshow name, a v4l2 path or an
/// avfoundation index; `Url` is passed through unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CameraInput {
    Default,
    Device(String),
    Url(String),
}

impl CameraInput {
    /// Settings text → typed input. Anything with a scheme is a URL;
    /// an empty value means "first camera the OS gives us".
    pub fn from_setting(value: Option<&str>) -> Self {
        match value.map(str::trim).filter(|s| !s.is_empty()) {
            None => Self::Default,
            Some(s) if s.contains("://") => Self::Url(s.to_string()),
            Some(s) => Self::Device(s.to_string()),
        }
    }

    /// Whether this is a network stream rather than a local device.
    pub fn is_url(&self) -> bool {
        matches!(self, Self::Url(_))
    }
}

/// A finished camera take, ready for the media bin and timeline.
#[derive(Debug, Clone)]
pub struct Recording {
    pub path: PathBuf,
    pub duration_ms: u64,
}

/// UI-held handle. Dropping it asks the worker to stop the ffmpeg child.
pub struct RecorderHandle {
    stop: Arc<AtomicBool>,
    rx: Option<Receiver<Result<Recording>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    started_at: Instant,
}

impl RecorderHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// Non-blocking poll. A result consumes the receiver and joins the
    /// worker, exactly like the microphone recorder.
    pub fn try_take(&mut self) -> Option<Result<Recording>> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok(result) => {
                self.rx.take();
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.rx.take();
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
                Some(Err(anyhow!("camera recorder thread vanished")))
            }
        }
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Start recording `input` into `out_path` with the shipped ffmpeg.
///
/// The caller creates the parent directory and chooses the file name.
/// Stopping writes `q` to ffmpeg's stdin so the MP4 moov atom is
/// finalised; a 10 s watchdog kills a child that refuses to exit.
pub fn start(
    ffmpeg: impl AsRef<Path>,
    out_path: impl Into<PathBuf>,
    input: &CameraInput,
) -> Result<RecorderHandle> {
    let ffmpeg = ffmpeg.as_ref().to_path_buf();
    let out_path = out_path.into();
    let input = resolve_input(&ffmpeg, input)?;
    let args = build_args(&input, &out_path);

    let mut child = Command::new(&ffmpeg)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("spawn ffmpeg at {}", ffmpeg.display()))?;
    let stdin = child
        .stdin
        .take()
        .context("ffmpeg camera child has no stdin for the stop command")?;

    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (tx, rx) = channel();
    let started_at = Instant::now();
    let thread = std::thread::Builder::new()
        .name("caprust-camera-recorder".into())
        .spawn(move || record_thread(child, stdin, out_path, worker_stop, started_at, tx))
        .context("spawn camera recorder thread")?;

    Ok(RecorderHandle {
        stop,
        rx: Some(rx),
        thread: Some(thread),
        started_at,
    })
}

/// Resolve `Default` to a concrete device where the OS needs one.
/// Windows dshow cannot use an empty name, so the first video device is
/// discovered from `ffmpeg -list_devices`.
pub fn resolve_input(ffmpeg: &Path, input: &CameraInput) -> Result<CameraInput> {
    if !matches!(input, CameraInput::Default) || !cfg!(target_os = "windows") {
        return Ok(input.clone());
    }
    let output = Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .output()
        .with_context(|| format!("list dshow devices with {}", ffmpeg.display()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let devices = parse_dshow_video_devices(&stderr);
    let first = devices
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("no dshow video device found"))?;
    Ok(CameraInput::Device(first))
}

/// Parse the quoted video device names out of ffmpeg's dshow device
/// listing. ffmpeg exits non-zero for this command intentionally, so
/// only stderr is useful. Kept pure for tests on machines with no camera.
pub fn parse_dshow_video_devices(stderr: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in stderr.lines() {
        if !line.contains("(video)") {
            continue;
        }
        let Some(start) = line.find('"') else {
            continue;
        };
        let Some(end) = line.rfind('"') else { continue };
        if end > start + 1 {
            let name = line[start + 1..end].to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Build the exact ffmpeg argument list. Pure so the input handling is
/// testable without a physical camera.
pub fn build_args(input: &CameraInput, out_path: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
    ];
    match input {
        CameraInput::Default => {
            if cfg!(target_os = "windows") {
                // `Default` is resolved before this is reached on Windows.
                args.extend(["-f".into(), "dshow".into(), "-i".into(), "video=".into()]);
            } else if cfg!(target_os = "linux") {
                args.extend([
                    "-f".into(),
                    "v4l2".into(),
                    "-i".into(),
                    "/dev/video0".into(),
                ]);
            } else {
                args.extend(["-f".into(), "avfoundation".into(), "-i".into(), "0".into()]);
            }
        }
        CameraInput::Device(device) => {
            if cfg!(target_os = "windows") {
                args.extend([
                    "-f".into(),
                    "dshow".into(),
                    "-i".into(),
                    format!("video={device}"),
                ]);
            } else if cfg!(target_os = "linux") {
                args.extend(["-f".into(), "v4l2".into(), "-i".into(), device.clone()]);
            } else {
                args.extend([
                    "-f".into(),
                    "avfoundation".into(),
                    "-i".into(),
                    device.clone(),
                ]);
            }
        }
        CameraInput::Url(url) => {
            args.extend(["-i".into(), url.clone()]);
        }
    }
    args.extend([
        "-an".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-crf".into(),
        "28".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        out_path.to_string_lossy().into_owned(),
    ]);
    args
}

fn record_thread(
    mut child: Child,
    mut stdin: std::process::ChildStdin,
    out_path: PathBuf,
    stop: Arc<AtomicBool>,
    started_at: Instant,
    tx: std::sync::mpsc::Sender<Result<Recording>>,
) {
    let result = (|| -> Result<Recording> {
        loop {
            if let Some(status) = child.try_wait()? {
                return finish(status, &out_path, started_at);
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        // `q` lets ffmpeg finalise the MP4 instead of leaving an
        // unreadable file behind when the process is killed.
        let _ = stdin.write_all(b"q\n");
        let _ = stdin.flush();
        drop(stdin);
        let status = wait_up_to(&mut child, Duration::from_secs(10))?;
        finish(status, &out_path, started_at)
    })();
    let _ = tx.send(result);
}

fn wait_up_to(child: &mut Child, timeout: Duration) -> Result<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return child.wait().context("wait for killed ffmpeg camera child");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn finish(
    status: std::process::ExitStatus,
    out_path: &Path,
    started_at: Instant,
) -> Result<Recording> {
    if !status.success() {
        bail!("ffmpeg camera capture exited with {status}");
    }
    let len = std::fs::metadata(out_path)
        .with_context(|| format!("missing camera take {}", out_path.display()))?
        .len();
    if len == 0 {
        bail!(
            "ffmpeg produced an empty camera take {}",
            out_path.display()
        );
    }
    Ok(Recording {
        path: out_path.to_path_buf(),
        duration_ms: started_at.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_setting_splits_default_device_and_url() {
        assert_eq!(CameraInput::from_setting(None), CameraInput::Default);
        assert_eq!(CameraInput::from_setting(Some("  ")), CameraInput::Default);
        assert_eq!(
            CameraInput::from_setting(Some(" rtsp://192.168.1.50/cam ")),
            CameraInput::Url("rtsp://192.168.1.50/cam".into())
        );
        assert_eq!(
            CameraInput::from_setting(Some("Integrated Camera")),
            CameraInput::Device("Integrated Camera".into())
        );
        assert!(CameraInput::from_setting(Some("http://x")).is_url());
    }

    #[test]
    fn url_input_is_passed_through_without_a_demuxer() {
        let args = build_args(
            &CameraInput::Url("rtsp://cam.local/live".into()),
            Path::new("D:/takes/camera-1.mp4"),
        );
        assert!(args
            .windows(2)
            .any(|w| w[0] == "-i" && w[1] == "rtsp://cam.local/live"));
        assert!(!args.iter().any(|a| a == "-f"));
        assert_eq!(arg_after(&args, "-c:v").as_deref(), Some("libx264"));
        assert_eq!(
            args.last().map(String::as_str),
            Some("D:/takes/camera-1.mp4")
        );
    }

    #[test]
    fn device_input_uses_the_platform_demuxer() {
        let args = build_args(&CameraInput::Device("cam".into()), Path::new("take.mp4"));
        let demuxer = if cfg!(target_os = "windows") {
            "dshow"
        } else if cfg!(target_os = "linux") {
            "v4l2"
        } else {
            "avfoundation"
        };
        assert_eq!(arg_after(&args, "-f").as_deref(), Some(demuxer));
        assert!(args.iter().any(|a| a.contains("cam")));
        assert!(args.iter().any(|a| a == "-an"), "audio stays separate");
    }

    #[test]
    fn dshow_device_parser_reads_quoted_video_names() {
        let stderr = "\
[dshow @ 000001] \"Integrated Camera\" (video)\n\
[dshow @ 000001] \"Microphone\" (audio)\n\
[dshow @ 000001] \"USB Cam\" (video)\n";
        assert_eq!(
            parse_dshow_video_devices(stderr),
            vec!["Integrated Camera".to_string(), "USB Cam".to_string()]
        );
    }

    fn arg_after(args: &[String], flag: &str) -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        args.get(i + 1).cloned()
    }
}
