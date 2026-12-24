//! Timeline-level preview renderer.
//!
//! Strategy:
//!  - No `-re` on input (that would force real-time decode from t=0,
//!    making a 30s seek wait 30 real seconds).
//!  - Use `-ss <start>` as an OUTPUT option, so ffmpeg decodes as fast
//!    as it can and just discards frames before `start`.
//!  - Reader thread THROTTLES its own emission to the target fps using
//!    `std::thread::sleep`, so the consumer sees exactly fps frames/sec.

use crate::export_graph::{escape_output_path, RenderPlan};
use anyhow::{Context, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Number of decoded frames to buffer between the ffmpeg stdout reader
/// and the UI. Previously 3 (~125 ms at 24 fps), which was not enough to
/// survive a UI thread stall: when the UI was busy, the reader blocked on
/// `tx.send`, ffmpeg blocked on the stdout pipe, audio also stopped being
/// written to the PCM file, and the ringbuf drained to silence. The result
/// was an audible dropout and a frozen playhead for several hundred ms.
///
/// 24 frames gives ~1 second of slack at 24 fps (a bit under 2 s at 12 fps),
/// which comfortably covers typical scheduler hiccups.
/// Channel capacity between the stdout reader and the UI, in frames.
/// Must comfortably cover the audio priming window (ffmpeg needs ~1-4 s
/// before the first audio byte hits the PCM file). During that window
/// the reader is producing at fps and the UI is not consuming, so the
/// channel has to hold priming_time * fps frames without blocking the
/// reader. 180 frames = 7.5 s at 24 fps, which covers observed cases
/// with a wide margin.
const BUFFER_FRAMES: usize = 180;

/// A/V output delay compensation, in milliseconds.
///
/// The cpal / WASAPI audio path buffers a few hundred ms between what we
/// hand to the device and what the listener actually hears. The video
/// path has no equivalent buffer. Result: even when our sample counter
/// is perfectly in step with the wall clock (max drift ~10 ms in the
/// current logs), the user perceives audio as lagging video by
/// 200-500 ms.
///
/// Fix: delay the video stream by the same amount. The reader still
/// drains stdout at fps (so ffmpeg is never blocked), but it holds the
/// first `AV_OUTPUT_DELAY_MS` worth of frames in a local queue before
/// forwarding them to the UI. The queue then acts as a fixed-delay
/// pipeline: one frame in, one frame out, always `AV_OUTPUT_DELAY_MS`
/// behind.
///
/// Tunable via the CAPRUST_AV_DELAY_MS environment variable for testing
/// on different hardware.
///
/// Default 650 ms was calibrated on the reference Windows machine
/// (FxSound Audio Enhancer + Windows WASAPI). The perceived A/V gap
/// there was ~950 ms total, of which 300 ms was the initial estimate
/// and the remaining 650 ms came from the WASAPI output buffer plus
/// the cpal stream's internal latency. Users on different audio
/// hardware can tune via env var without a rebuild.
///
/// A UI calibration slider is planned for Phase H5 (mute/volume) so
/// end users can adjust this without touching env vars.
fn av_delay_ms() -> u64 {
    std::env::var("CAPRUST_AV_DELAY_MS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(650)
}

pub struct PreviewRenderer {
    child: Child,
    rx: Receiver<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Mirrors RenderPlan::seek_optimized. When true, the child's
    /// audio PCM output starts at the seek point, not t=0.
    pub seek_optimized: bool,
    pub started_at_ms: u64,
    /// Path to the s16le PCM file written by ffmpeg (None if no audio track).
    pub pcm_path: Option<PathBuf>,
    /// Owns the `-filter_complex_script` tempfile while the child runs.
    /// Must outlive `child`: ffmpeg reads the script at startup, after
    /// spawn() already returned.
    _filter_script: Option<crate::filter_script::FilterScript>,
    /// Owns the ASS files the filtergraph references.
    ///
    /// `spawn` takes the plan by reference and the caller drops it as
    /// soon as this returns, so without taking the guards here the
    /// `RenderPlan` would delete the .ass files mid-flight and ffmpeg
    /// would fail with "Unable to open ...ass", killing the preview as
    /// soon as any caption clip exists.
    _caption_ass: Vec<crate::caption_ass::AssScript>,
}

/// Shared input block for preview-family renders: images get
/// `-loop 1`, everything else a fast input-side `-ss` + `-t` window.
/// One source of truth so the streaming preview and single-frame
/// captures seek identically.
pub(crate) fn push_plan_inputs(args: &mut Vec<String>, plan: &RenderPlan, fps: f64) {
    // Images need -loop 1; everything else is plain -i.
    let image_indices: std::collections::HashSet<usize> = plan
        .video_clips
        .iter()
        .filter(|c| c.is_image)
        .map(|c| c.input_index)
        .collect();

    for inp in &plan.inputs {
        if image_indices.contains(&inp.ffmpeg_index) {
            // Two demuxer quirks:
            // 1. JPG/PNG/WebP output frames through image2, which needs
            //    `-loop 1`; `-stream_loop -1` emits zero bytes for them.
            // 2. The HEIC demuxer rejects `-loop`/`-framerate`, but the
            //    plan normally feeds preview the cached JPEG instead of
            //    HEIC. If it still gets raw HEIC, use `-stream_loop`.
            let is_heic_family = matches!(
                inp.path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("heic") | Some("heif") | Some("avif")
            );
            if is_heic_family {
                args.push("-stream_loop".into());
                args.push("-1".into());
            } else {
                args.push("-loop".into());
                args.push("1".into());
                args.push("-framerate".into());
                args.push(format!("{fps:.6}"));
            }
        } else if inp.source_start_sec > 0.0001 {
            // Seek optimization (2a): ffmpeg jumps to the offset
            // at demuxer level, skipping decode of everything
            // before it. Turns a 5-second seek into ~200 ms.
            //
            // The `-t` matches the exporter arg shape: without it
            // ffmpeg decodes to end-of-file and the filtergraph
            // trim ends up looking at PTS it does not expect.
            args.push("-ss".into());
            args.push(format!("{:.6}", inp.source_start_sec));
            args.push("-t".into());
            args.push(format!("{:.6}", inp.duration_sec));
        }
        args.push("-protocol_whitelist".into());
        args.push("file".into());
        args.push("-i".into());
        args.push(inp.path.to_string_lossy().to_string());
    }
}

/// Render one frame through the full plan and write it as PNG.
/// Used by Save frame: same filtergraph the paused preview shows,
/// seeked to `at_ms`, at the plan's own resolution. Synchronous;
/// the caller runs it off the UI thread.
pub fn render_single_frame(
    ffmpeg: &Path,
    plan: &RenderPlan,
    at_ms: u64,
    out: &Path,
    fps: f64,
) -> Result<()> {
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create screenshots dir {}", parent.display()))?;
        }
    }
    // An empty or not-yet-probed timeline has `total_duration_sec == 0`,
    // so the black base in the plan's filtergraph has `d=0` and emits no
    // frame: ffmpeg exits 0 without writing the file, and the caller sees
    // "frame file missing" (os error 2) on every preview tick. Render one
    // plain black frame instead so a freshly opened / just-imported project
    // shows a clean blank preview rather than an error.
    let blank = plan.total_duration_sec <= 0.0;
    let (fg, v_label) = if blank {
        (
            format!(
                "color=c=black:s={}x{}:r={}/{}:d=1[v_blank]",
                plan.width, plan.height, plan.fps_num, plan.fps_den
            ),
            "v_blank".to_string(),
        )
    } else {
        plan.build_video_only_filtergraph()?
    };

    // Output-side `-ss` drops decoded frames until `at_ms`, then
    // `-frames:v 1` writes one. When the playhead sits past the last
    // frame the graph emits -- which happens on every playback near the
    // end of a clip, because the playhead is clocked in wall time while
    // the last frame's PTS is one frame before the clip's nominal end --
    // ffmpeg exits 0 having written nothing and the caller sees
    // "frame file missing" (os error 2). Clamp the seek one frame
    // inside the graph's duration, and step back a frame at a time if
    // the graph still emits nothing at that timestamp.
    let fps = if fps > 0.0 {
        fps
    } else {
        plan.fps_num as f64 / plan.fps_den as f64
    };
    let frame_sec = 1.0 / fps.max(1.0);
    let max_seek_sec = (plan.total_duration_sec - 1.5 * frame_sec).max(0.0);

    // Build and run one single-frame capture. Returns true when a
    // non-empty frame file landed on disk, false when ffmpeg succeeded
    // but emitted no frame (the seek landed past the last frame).
    let run_capture =
        |graph: &str, label: &str, with_inputs: bool, seek_sec: f64| -> Result<bool> {
            let mut args: Vec<String> = vec!["-y".into(), "-hide_banner".into()];
            if with_inputs {
                push_plan_inputs(&mut args, plan, fps);
            }
            args.push("-filter_complex".into());
            args.push(graph.to_string());
            // Same output-seek rule as the streaming preview: only when the
            // planner did not already rewrite the inputs seek-relative.
            if !plan.seek_optimized && seek_sec > 0.0 {
                args.push("-ss".into());
                args.push(format!("{:.6}", seek_sec));
            }
            args.push("-map".into());
            args.push(format!("[{label}]"));
            args.push("-frames:v".into());
            args.push("1".into());
            // Force RGBA pixel format for PNG encoder compatibility.
            args.push("-pix_fmt".into());
            args.push("rgba".into());
            // Single-image write: without this the image2 muxer warns
            // that the filename lacks a %03d sequence pattern.
            // -update 1 tells it to overwrite one file, which is
            // exactly what a single-frame capture wants.
            args.push("-update".into());
            args.push("1".into());
            // Output path: escape for ffmpeg output (Windows quoting, not filter escaping).
            args.push(escape_output_path(out));

            tracing::debug!(
                "save-frame: ffmpeg args: {}",
                args.iter()
                    .map(|a| if a.contains(' ') {
                        format!("{a:?}")
                    } else {
                        a.clone()
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            );

            let output = {
                // Same 32K argv protection as export (big non-seek-optimized
                // previews carry every input).
                let _script_guard = crate::filter_script::swap_filter_complex(&mut args)?;
                crate::silent_cmd::silent_command(ffmpeg)
                    .args(&args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .output()
                    .with_context(|| "spawn frame-capture ffmpeg".to_string())?
            };
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                tracing::error!(
                    "save-frame: ffmpeg failed with status {}: stderr={}",
                    output.status,
                    stderr
                );
                anyhow::bail!(
                    "frame capture exited with {}: {}",
                    output.status,
                    stderr.lines().last().unwrap_or("")
                );
            }
            Ok(std::fs::metadata(out).map(|m| m.len() > 0).unwrap_or(false))
        };

    if !blank {
        let mut seek_sec = (at_ms as f64 / 1000.0).min(max_seek_sec);
        for _ in 0..6 {
            if run_capture(&fg, &v_label, true, seek_sec)? {
                return Ok(());
            }
            if seek_sec <= 0.0 {
                break;
            }
            seek_sec = (seek_sec - frame_sec).max(0.0);
        }
    }

    // Last resort: one plain black frame so the preview never fails with
    // "frame file missing" even if the graph emitted nothing at all.
    let blank_fg = format!(
        "color=c=black:s={}x{}:r={}/{}:d=1[v_blank]",
        plan.width, plan.height, plan.fps_num, plan.fps_den
    );
    if run_capture(&blank_fg, "v_blank", false, 0.0)? {
        return Ok(());
    }
    anyhow::bail!("frame file missing: {}", out.display())
}

impl PreviewRenderer {
    pub fn spawn(
        ffmpeg: &Path,
        plan: &RenderPlan,
        start_ms: u64,
        width: u32,
        height: u32,
        fps: f64,
    ) -> Result<Self> {
        Self::spawn_inner(ffmpeg, plan, start_ms, width, height, fps, false)
    }

    /// Render exactly one frame through the full *video* filtergraph.
    ///
    /// A paused edit used to go through `spawn` — a continuous playback
    /// renderer with an audio chain, a PCM file, an A/V delay queue
    /// (up to `av_delay_ms()`) and fps throttling — only to kill it
    /// after the first frame arrived. All of that is pure latency for
    /// a single still (6.6): on a non-seek-optimized plan the delay
    /// queue alone held the one frame back for ~650 ms.
    ///
    /// `one_shot` keeps the identical video filtergraph (same pixels)
    /// but drops the audio output, uses `-frames:v 1` so ffmpeg exits
    /// on its own, and forwards the single frame immediately with no
    /// delay and no throttle.
    pub fn spawn_still(
        ffmpeg: &Path,
        plan: &RenderPlan,
        start_ms: u64,
        width: u32,
        height: u32,
        fps: f64,
    ) -> Result<Self> {
        Self::spawn_inner(ffmpeg, plan, start_ms, width, height, fps, true)
    }

    fn spawn_inner(
        ffmpeg: &Path,
        plan: &RenderPlan,
        start_ms: u64,
        width: u32,
        height: u32,
        fps: f64,
        one_shot: bool,
    ) -> Result<Self> {
        if matches!(
            crate::disk::free_bytes(&std::env::temp_dir()),
            Some(free) if free < crate::disk::PREVIEW_MIN_FREE_BYTES
        ) {
            anyhow::bail!("disk full: temp dir has less than 256 MiB free");
        }
        let w = width.max(2) & !1;
        let h = height.max(2) & !1;
        let fps = if fps > 1.0 { fps } else { 30.0 };

        // A still maps only the video chain. The full filtergraph also
        // emits `[a_final]`; leaving it unbound makes ffmpeg fail with
        // EINVAL, so the audio chain must not be built at all here.
        // build_video_only_filtergraph uses the same build_video_chain,
        // hence identical pixels to playback.
        let (fg, v_label, a_label) = if one_shot {
            let (fg, v_label) = plan.build_video_only_filtergraph()?;
            (fg, v_label, None)
        } else {
            plan.build_filtergraph()?
        };

        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "info".into(),
        ];

        // Inputs: images need -loop 1; everything else is plain -i.
        push_plan_inputs(&mut args, plan, fps);

        args.push("-filter_complex".into());
        args.push(fg.clone());

        // OUTPUT-side seek. Ffmpeg decodes everything as fast as it can,
        // discards the first `start_ms / 1000` seconds of the video output.
        // Audio is NOT seeked here — the full PCM file is written from t=0,
        // and AudioPlayer::play_pcm_file(path, start_from) seeks the reader
        // by byte offset instead. This keeps the ffmpeg arg list simple
        // (one -ss, one output) and avoids duplicating -ss per output.
        // Only fall back to output-side -ss when seek optimization
        // was disabled (transitions present). Otherwise the -ss is
        // already on each input above and ffmpeg output is seek-
        // relative from frame zero.
        if !plan.seek_optimized && start_ms > 0 {
            args.push("-ss".into());
            args.push(format!("{:.6}", start_ms as f64 / 1000.0));
        }

        // ---- OUTPUT 1: video to stdout ----
        // Every -map / -f / target combination must be adjacent, otherwise
        // ffmpeg lumps all preceding -map options into whichever output
        // target appears next — which previously sent [v] into the PCM file.
        args.push("-map".into());
        args.push(format!("[{v_label}]"));
        args.push("-f".into());
        args.push("rawvideo".into());
        args.push("-pix_fmt".into());
        args.push("rgba".into());
        args.push("-s".into());
        args.push(format!("{w}x{h}"));
        args.push("-r".into());
        args.push(format!("{fps:.6}"));
        if one_shot {
            // Stop after a single frame so ffmpeg exits on its own. The
            // UI can then drop the renderer without `kill()`/wait and
            // without waiting for an 8 s deadline to expire.
            args.push("-frames:v".into());
            args.push("1".into());
        }
        args.push("-".into());

        // ---- OUTPUT 2: audio PCM file (optional) ----
        // A one-shot still never has an audio label, so this is skipped.
        let mut pcm_path: Option<PathBuf> = None;
        if let Some(a) = &a_label {
            let path = std::env::temp_dir().join(format!(
                "caprust-audio-{}-{}.pcm",
                std::process::id(),
                start_ms
            ));
            std::fs::File::create(&path).ok();
            args.push("-map".into());
            args.push(format!("[{a}]"));
            args.push("-f".into());
            args.push("s16le".into());
            args.push("-ar".into());
            args.push("48000".into());
            args.push("-ac".into());
            args.push("2".into());
            args.push(path.to_string_lossy().to_string());
            pcm_path = Some(path);
        }

        tracing::debug!(
            "preview: ffmpeg args: {}",
            args.iter()
                .map(|a| if a.contains(' ') {
                    format!("{a:?}")
                } else {
                    a.clone()
                })
                .collect::<Vec<_>>()
                .join(" ")
        );

        // DIAGNOSTIC: dump full ffmpeg invocation + filtergraph
        // to temp files. Remove after debugging the seek path.
        let _ = std::fs::write(
            std::env::temp_dir().join("caprust-last-preview-args.txt"),
            args.join("\n"),
        );
        let _ = std::fs::write(
            std::env::temp_dir().join("caprust-last-preview-filtergraph.txt"),
            &fg,
        );
        // Same 32K argv protection as export: non-seek-optimized plans
        // carry every input. The guard MUST outlive the child — ffmpeg
        // reads the script at startup, after spawn() already returned —
        // so it is stored on the renderer, not dropped here.
        let script_guard = crate::filter_script::swap_filter_complex(&mut args)?;
        let mut child = crate::silent_cmd::silent_command(ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("spawn preview ffmpeg ({} inputs)", plan.inputs.len()))?;

        // Forward ffmpeg stderr to tracing.
        if let Some(mut err) = child.stderr.take() {
            std::thread::spawn(move || {
                use std::io::BufRead;
                let reader = std::io::BufReader::new(&mut err);
                for line in reader.lines().map_while(Result::ok) {
                    let t = line.trim();
                    if t.is_empty() {
                        continue;
                    }
                    // Some Windows ffmpeg builds ship libfontconfig
                    // but not its config file, so it writes this
                    // warning directly to stderr on every frame,
                    // bypassing -loglevel. Filter it here rather than
                    // spamming the log.
                    if line.contains("Fontconfig error:") {
                        continue;
                    }
                    tracing::warn!("preview ffmpeg: {line}");
                }
            });
        }

        let mut stdout = child.stdout.take().context("ffmpeg stdout missing")?;
        let (tx, rx) = sync_channel::<Vec<u8>>(BUFFER_FRAMES);
        let frame_size = (w * h * 4) as usize;
        let frame_interval = Duration::from_secs_f64(1.0 / fps);

        // Seek-optimized plans start audio and video at the same wall
        // clock: the audio cache (or preview PCM at seek-optimized
        // offset 0) has no cpal startup to compensate for, and the
        // video is already seeked at the input level. Applying the
        // fixed delay here just pushes video 650 ms behind audio.
        // A one-shot still has no audio at all, so it never delays.
        let av_delay = if one_shot || plan.seek_optimized {
            0
        } else {
            av_delay_ms()
        };
        tracing::info!(
            "preview: A/V output delay compensation = {av_delay} ms (seek_optimized={})",
            plan.seek_optimized
        );

        std::thread::spawn(move || {
            let mut buf = vec![0u8; frame_size];

            if one_shot {
                // Exactly one frame, no A/V pairing, no fps pacing.
                // Move it out instead of cloning -- this is the whole
                // point of the still path (6.6).
                if stdout.read_exact(&mut buf).is_ok() {
                    let _ = tx.send(buf);
                }
                return;
            }

            // Delayed forward queue. See AV_OUTPUT_DELAY_MS docs above.
            // During the first `av_delay` ms after the first decoded frame
            // we accumulate frames here without forwarding; after that we
            // forward one per iteration while keeping the queue length
            // constant, so the video stream stays exactly `av_delay` ms
            // behind real time.
            let mut delay_queue: std::collections::VecDeque<Vec<u8>> =
                std::collections::VecDeque::new();
            let mut first_frame_at: Option<Instant> = None;

            let mut next_emit = Instant::now();
            loop {
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                // Throttle: sleep so we emit at exactly `fps` frames/sec.
                let now = Instant::now();
                if next_emit > now {
                    std::thread::sleep(next_emit - now);
                }
                next_emit = Instant::now() + frame_interval;

                let t0 = *first_frame_at.get_or_insert_with(Instant::now);
                let held_ms = t0.elapsed().as_millis() as u64;

                if held_ms < av_delay {
                    // Still in the initial hold window — buffer locally.
                    delay_queue.push_back(buf.clone());
                } else if let Some(old) = delay_queue.pop_front() {
                    // Normal operation: forward oldest held frame, keep the
                    // newest one in the queue to preserve the fixed delay.
                    delay_queue.push_back(buf.clone());
                    if tx.send(old).is_err() {
                        break;
                    }
                } else {
                    // No held frames (e.g. av_delay == 0). Forward directly.
                    if tx.send(buf.clone()).is_err() {
                        break;
                    }
                }
            }

            // Flush the delay queue on EOF. ffmpeg has finished
            // producing frames, but the queue still holds `av_delay`
            // worth of frames that were being held back for A/V sync.
            // Without this drain the tail of the clip never reaches
            // the UI and playback appears to stall ~650 ms before the
            // end. This only fires when the main loop exits normally
            // (EOF); a `break` from a failed `tx.send` leaves the
            // queue untouched because the UI is already gone.
            while let Some(f) = delay_queue.pop_front() {
                if tx.send(f).is_err() {
                    break;
                }
            }
        });

        tracing::info!(
            "preview: renderer spawn from {start_ms}ms ({} inputs @ {fps:.2}fps, {})",
            plan.inputs.len(),
            if one_shot {
                "one-shot still"
            } else {
                "continuous"
            }
        );

        // Take ownership of every ASS guard the filtergraph references so the
        // temp files survive as long as the child process.
        let caption_ass = plan
            .text_clips
            .iter()
            .filter_map(|t| t.ass.clone())
            .collect();

        Ok(Self {
            child,
            rx,
            pcm_path,
            width: w,
            height: h,
            seek_optimized: plan.seek_optimized,
            fps,
            started_at_ms: start_ms,
            _filter_script: script_guard,
            _caption_ass: caption_ass,
        })
    }

    pub fn try_next(&self) -> Option<Vec<u8>> {
        match self.rx.try_recv() {
            Ok(b) => Some(b),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for PreviewRenderer {
    fn drop(&mut self) {
        self.kill();
        if let Some(p) = &self.pcm_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::export::RateMode;
    use crate::export_graph::plan_from_project;
    use caprust_core::project::VideoEncoder;

    /// 6.6: the paused one-shot renders through `build_video_only_filtergraph`
    /// instead of the full playback graph. Both must produce the *same*
    /// video chain -- only the audio chain may differ. If they diverge,
    /// a paused edit would show different pixels from playback.
    #[test]
    fn one_shot_video_graph_matches_playback_video_graph() {
        let dir = std::env::temp_dir().join(format!("caprust-graph-parity-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The planner skips video clips whose source is not a file, so
        // give it a real (empty is fine -- no ffmpeg is run here) path.
        let source = dir.join("source.mp4");
        std::fs::write(&source, b"").unwrap();
        let mut project = caprust_core::ProjectState::default();
        project.add_clip_for_test(caprust_core::Clip::new_video(
            source.to_string_lossy().as_ref(),
            0,
            0,
            2000,
        ));
        let plan = plan_from_project(
            &project,
            64,
            64,
            24,
            1,
            18,
            RateMode::Vbr,
            8000,
            "veryfast",
            &dir,
            0,
            VideoEncoder::H264Cpu,
        )
        .expect("plan builds with an empty project");

        let (still_fg, still_label) = plan.build_video_only_filtergraph().expect("video graph");
        let (full_fg, full_label, _audio) = plan.build_filtergraph().expect("full graph");

        assert_eq!(still_label, full_label, "video output label diverged");
        // The full graph is the video chain followed by the audio chain;
        // the still graph is that same video chain with its trailing ';'
        // removed. So it must be a prefix of the full graph.
        assert!(
            full_fg.starts_with(&still_fg),
            "still graph is not the playback video chain:\nstill={still_fg}\nfull={full_fg}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// An empty / not-yet-probed project has `total_duration_sec == 0`.
    /// The plan's black base would then be `d=0` and emit no frame, so
    /// `render_single_frame` must fall back to one plain black frame
    /// instead of failing with "frame file missing" (os error 2).
    #[test]
    fn zero_duration_plan_still_writes_a_black_frame() {
        let ffmpeg = std::path::PathBuf::from("ffmpeg");
        if !std::process::Command::new(&ffmpeg)
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            eprintln!("no ffmpeg on this machine: the test has nothing to say");
            return;
        }
        let dir = std::env::temp_dir().join(format!("caprust-blank-frame-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.mp4");
        std::fs::write(&source, b"").unwrap();
        let mut project = caprust_core::ProjectState::default();
        // A 0 ms clip stands in for media that was imported before its
        // probe finished; total_duration_sec stays 0.
        project.add_clip_for_test(caprust_core::Clip::new_video(
            source.to_string_lossy().as_ref(),
            0,
            0,
            0,
        ));
        let plan = plan_from_project(
            &project,
            64,
            64,
            24,
            1,
            18,
            RateMode::Vbr,
            8000,
            "veryfast",
            &dir,
            0,
            VideoEncoder::H264Cpu,
        )
        .expect("plan builds with a zero-length clip");
        assert_eq!(plan.total_duration_sec, 0.0);

        let out = dir.join("frame-0.jpg");
        super::render_single_frame(&ffmpeg, &plan, 0, &out, 24.0)
            .expect("a blank preview frame is rendered");
        let bytes = std::fs::read(&out).expect("the frame file exists");
        assert_eq!(&bytes[0..2], &[0xff, 0xd8], "the frame is a JPEG");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Playback clocks the playhead in wall time, so `at_ms` can land
    /// within the last frame interval (or past the end) of a clip. The
    /// output-side `-ss` then drops every frame and ffmpeg exits 0
    /// without writing a file -> "frame file missing" (os error 2).
    /// Capturing anywhere from 0 ms through past the end must always
    /// yield a real JPEG.
    #[test]
    fn frame_capture_near_the_end_never_fails_with_missing_file() {
        let ffmpeg = std::path::PathBuf::from("ffmpeg");
        if !std::process::Command::new(&ffmpeg)
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            eprintln!("no ffmpeg on this machine: the test has nothing to say");
            return;
        }
        let dir = std::env::temp_dir().join(format!("caprust-tail-frame-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.mp4");
        let made = std::process::Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=64x64:rate=10:duration=2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&source)
            .output()
            .expect("ffmpeg runs");
        assert!(made.status.success(), "sample clip failed");

        let mut project = caprust_core::ProjectState::default();
        project.add_clip_for_test(caprust_core::Clip::new_video(
            source.to_string_lossy().as_ref(),
            0,
            0,
            2_000,
        ));
        let plan = plan_from_project(
            &project,
            64,
            64,
            30,
            1,
            18,
            RateMode::Vbr,
            8000,
            "veryfast",
            &dir,
            0,
            VideoEncoder::H264Cpu,
        )
        .expect("plan builds");

        for at_ms in [0u64, 400, 1_900, 1_950, 1_990, 1_999, 2_000, 2_500] {
            let out = dir.join(format!("frame-{at_ms}.jpg"));
            super::render_single_frame(&ffmpeg, &plan, at_ms, &out, 30.0)
                .unwrap_or_else(|e| panic!("at {at_ms} ms: {e:#}"));
            let bytes = std::fs::read(&out).expect("the frame file exists");
            assert_eq!(&bytes[0..2], &[0xff, 0xd8], "at {at_ms} ms not a JPEG");
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
