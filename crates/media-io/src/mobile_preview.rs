//! Streaming preview for the phone editor.
//!
//! The desktop plays the timeline through [`super::preview_render::PreviewRenderer`]:
//! one long-lived ffmpeg process driven by the project's full `RenderPlan`,
//! emitting RGBA frames on stdout plus an s16le PCM audio file. The phone
//! editor used to spawn a fresh ffmpeg for every single JPEG frame on a
//! 400 ms ticker, which could never be a real preview.
//!
//! This module brings the same streaming architecture to Android, with two
//! phone-friendly differences:
//!
//! - Video is emitted as **MJPEG** (`-f image2pipe -c:v mjpeg`) instead of
//!   raw RGBA. A 480x854 RGBA frame is ~1.6 MB; the same frame as JPEG at
//!   q=5 is ~40 KB, and Android's `BitmapFactory.decodeByteArray` decodes
//!   it natively with no RGBA->ARGB conversion in Kotlin.
//! - Audio is emitted as **s16le 48000 Hz stereo PCM** chunks read from the
//!   ffmpeg PCM file at wall-clock pace, so Android's `AudioTrack` can play
//!   them in step with the video frames.
//!
//! The caller gets a [`Receiver<MobilePacket>`] and writes the packets to a
//! dedicated binary socket (framed as `[type:u8][len:u32 BE][payload]`).
//! Keeping sockets out of this module makes the whole streaming path
//! testable on a desktop with the system ffmpeg.

use crate::export_graph::{escape_output_path, RenderPlan};
use crate::preview_render::push_plan_inputs;
use anyhow::{Context, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

/// One packet on the phone's preview stream.
#[derive(Debug)]
pub enum MobilePacket {
    /// A complete JPEG bitstream (SOI..EOI).
    Video(Vec<u8>),
    /// A chunk of s16le 48000 Hz stereo PCM.
    Audio(Vec<u8>),
    /// The ffmpeg process has finished producing frames.
    End,
}

/// PCM format the stream promises to Kotlin's AudioTrack.
pub const PCM_SAMPLE_RATE: u32 = 48000;
pub const PCM_CHANNELS: u16 = 2;
pub const PCM_BYTES_PER_SEC: u64 = PCM_SAMPLE_RATE as u64 * PCM_CHANNELS as u64 * 2;

/// Bounded channel between the ffmpeg reader and the socket writer.
const CHANNEL_FRAMES: usize = 32;

/// One stereo s16le sample frame: 2 channels * 2 bytes. Every PCM chunk sent
/// to AudioTrack must be a whole number of frames, otherwise the trailing
/// 1-3 bytes are dropped by AudioTrack while our read offset advances past
/// them, shifting every subsequent sample out of phase (audible crackle).
const PCM_FRAME_BYTES: u64 = PCM_CHANNELS as u64 * 2;

/// A persistent ffmpeg process streaming the project's timeline.
///
/// Dropping it kills ffmpeg and deletes the PCM file, so a seek or a new
/// project can never leave an orphan renderer behind.
pub struct MobilePreview {
    child: Child,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub pcm_path: Option<PathBuf>,
    _filter_script: Option<crate::filter_script::FilterScript>,
    _caption_ass: Vec<crate::caption_ass::AssScript>,
}

impl MobilePreview {
    /// Spawn a streaming preview of `plan` starting at `start_ms`.
    ///
    /// Returns the renderer (owning ffmpeg) and the receiver of framed
    /// packets. The renderer must stay alive while the receiver is drained.
    pub fn spawn(
        ffmpeg: &Path,
        plan: &RenderPlan,
        start_ms: u64,
        pcm_path: &Path,
    ) -> Result<(Self, Receiver<MobilePacket>)> {
        let width = plan.width.max(2) & !1;
        let height = plan.height.max(2) & !1;
        let fps = if plan.fps_num > 0 && plan.fps_den > 0 {
            plan.fps_num as f64 / plan.fps_den as f64
        } else {
            30.0
        };
        let fps = if fps.is_finite() && fps > 1.0 {
            fps
        } else {
            30.0
        };

        let (fg, v_label, a_label) = plan.build_filtergraph()?;

        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
        ];
        push_plan_inputs(&mut args, plan, fps);
        args.push("-filter_complex".into());
        args.push(fg.clone());

        // Output-side seek when the planner did not rewrite the inputs
        // seek-relative (same rule as the desktop streaming preview).
        if !plan.seek_optimized && start_ms > 0 {
            args.push("-ss".into());
            args.push(format!("{:.6}", start_ms as f64 / 1000.0));
        }

        // ---- OUTPUT 1: MJPEG frames to stdout ----
        args.push("-map".into());
        args.push(format!("[{v_label}]"));
        args.push("-c:v".into());
        args.push("mjpeg".into());
        args.push("-q:v".into());
        args.push("5".into());
        args.push("-s".into());
        args.push(format!("{width}x{height}"));
        args.push("-r".into());
        args.push(format!("{fps:.6}"));
        args.push("-f".into());
        args.push("image2pipe".into());
        args.push("-".into());

        // ---- OUTPUT 2: audio PCM file (optional) ----
        let pcm_path = if let Some(a) = &a_label {
            if let Some(parent) = pcm_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).ok();
                }
            }
            std::fs::File::create(pcm_path)
                .with_context(|| format!("create {}", pcm_path.display()))?;
            args.push("-map".into());
            args.push(format!("[{a}]"));
            args.push("-c:a".into());
            args.push("pcm_s16le".into());
            args.push("-ar".into());
            args.push(PCM_SAMPLE_RATE.to_string());
            args.push("-ac".into());
            args.push(PCM_CHANNELS.to_string());
            args.push("-f".into());
            args.push("s16le".into());
            args.push(escape_output_path(pcm_path));
            Some(pcm_path.to_path_buf())
        } else {
            None
        };

        let script_guard = crate::filter_script::swap_filter_complex(&mut args)?;
        let mut child = crate::silent_cmd::silent_command(ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| {
                format!("spawn mobile preview ffmpeg ({} inputs)", plan.inputs.len())
            })?;

        if let Some(mut err) = child.stderr.take() {
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(&mut err)
                    .lines()
                    .map_while(Result::ok)
                {
                    if !line.trim().is_empty() && !line.contains("Fontconfig error:") {
                        tracing::warn!("mobile preview ffmpeg: {line}");
                    }
                }
            });
        }

        let mut stdout = child.stdout.take().context("ffmpeg stdout missing")?;
        let (tx, rx) = sync_channel::<MobilePacket>(CHANNEL_FRAMES);
        let frame_interval = Duration::from_secs_f64(1.0 / fps);
        let audio_file = pcm_path.clone();

        std::thread::spawn(move || {
            let mut splitter = JpegSplitter::default();
            let mut chunk = vec![0u8; 64 * 1024];
            let mut next_emit = Instant::now();
            let mut audio_start: Option<Instant> = None;
            let mut audio_offset: u64 = 0;

            loop {
                let n = match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                for jpeg in splitter.push(&chunk[..n]) {
                    // Pace frames to the timeline fps so ffmpeg decodes in
                    // real time instead of bursting into the buffer.
                    let now = Instant::now();
                    if next_emit > now {
                        std::thread::sleep(next_emit - now);
                    }
                    next_emit = Instant::now() + frame_interval;

                    if tx.send(MobilePacket::Video(jpeg)).is_err() {
                        return;
                    }

                    // Audio is read up to the wall-clock target so it stays
                    // in step with the video frames, regardless of how far
                    // ahead ffmpeg has written the PCM file.
                    if let Some(ref path) = audio_file {
                        let t0 = *audio_start.get_or_insert_with(Instant::now);
                        let target = ((t0.elapsed().as_secs_f64() * PCM_BYTES_PER_SEC as f64)
                            as u64)
                            .max(audio_offset);
                        if let Some(pcm) = read_pcm_up_to(path, &mut audio_offset, target) {
                            if tx.send(MobilePacket::Audio(pcm)).is_err() {
                                return;
                            }
                        }
                    }
                }
            }

            // Flush any audio the timeline produced after the last frame.
            if let Some(ref path) = audio_file {
                let target = u64::MAX;
                while let Some(pcm) = read_pcm_up_to(path, &mut audio_offset, target) {
                    if tx.send(MobilePacket::Audio(pcm)).is_err() {
                        return;
                    }
                }
            }
            let _ = tx.send(MobilePacket::End);
        });

        let caption_ass = plan
            .text_clips
            .iter()
            .filter_map(|t| t.ass.clone())
            .collect();

        Ok((
            Self {
                child,
                width,
                height,
                fps,
                pcm_path,
                _filter_script: script_guard,
                _caption_ass: caption_ass,
            },
            rx,
        ))
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for MobilePreview {
    fn drop(&mut self) {
        self.kill();
        if let Some(p) = &self.pcm_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Read newly written PCM bytes from `offset` up to `target` (capped by the
/// file's current length), rounded down to a whole stereo frame. Returns
/// `None` when nothing new is available.
fn read_pcm_up_to(path: &Path, offset: &mut u64, target: u64) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // Floor to a 4-byte frame boundary so AudioTrack never receives a
    // half-sample chunk. Both `offset` and `end` stay frame-aligned.
    let end = target.min(len) / PCM_FRAME_BYTES * PCM_FRAME_BYTES;
    if end <= *offset {
        return None;
    }
    f.seek(SeekFrom::Start(*offset)).ok()?;
    let mut buf = vec![0u8; (end - *offset) as usize];
    f.read_exact(&mut buf).ok()?;
    *offset = end;
    Some(buf)
}

/// Split a byte stream of concatenated JPEG bitstreams into frames.
///
/// JPEG byte-stuffing inserts `0x00` after `0xFF` inside entropy-coded
/// data, so `FF D9` (EOI) cannot appear inside a valid image: the first
/// EOI after an SOI (`FF D8`) terminates a complete frame. Keeping the
/// unconsumed tail across reads means partial frames are reassembled
/// without copying the whole stream.
#[derive(Default)]
struct JpegSplitter {
    buf: Vec<u8>,
}

impl JpegSplitter {
    fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();
        loop {
            let Some(soi) = self.buf.windows(2).position(|w| w == [0xFF, 0xD8]) else {
                // The final byte could be the first half of an SOI marker.
                if self.buf.len() > 1 {
                    self.buf.drain(..self.buf.len() - 1);
                }
                break;
            };
            if soi > 0 {
                self.buf.drain(..soi);
            }
            let Some(eoi) = self.buf[2..].windows(2).position(|w| w == [0xFF, 0xD9]) else {
                break;
            };
            let end = eoi + 4; // 2 bytes skipped before the search + FF D9
            frames.push(self.buf[..end].to_vec());
            self.buf.drain(..end);
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::RateMode;
    use crate::export_graph::plan_from_project;
    use caprust_core::project::VideoEncoder;

    #[test]
    fn pcm_chunks_are_always_frame_aligned() {
        let dir = std::env::temp_dir().join(format!("caprust-pcm-align-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pcm = dir.join("audio.pcm");
        // 10 frames = 40 bytes, deliberately not a multiple of the wall-clock
        // target steps we ask for below.
        std::fs::write(&pcm, vec![0u8; 40]).unwrap();
        let mut offset = 0u64;
        let mut total = 0u64;
        for target in [1, 3, 7, 13, 19, 27, 39, 40, 41, u64::MAX] {
            if let Some(chunk) = read_pcm_up_to(&pcm, &mut offset, target) {
                assert_eq!(
                    chunk.len() as u64 % PCM_FRAME_BYTES,
                    0,
                    "chunk for target {target} must be frame-aligned"
                );
                total += chunk.len() as u64;
            }
        }
        assert_eq!(offset, 40, "all bytes were consumed");
        assert_eq!(total, 40, "no bytes were skipped or duplicated");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn jpeg_splitter_handles_partial_and_concatenated_frames() {
        let frame = vec![0xFF, 0xD8, 0x11, 0xFF, 0x00, 0xD9, 0x22, 0xFF, 0xD9];
        let mut two = frame.clone();
        two.extend_from_slice(&frame);
        let mut splitter = JpegSplitter::default();
        let mut got = Vec::new();
        // Feed one byte at a time to exercise reassembly across chunks.
        for b in two {
            got.extend(splitter.push(&[b]));
        }
        assert_eq!(got, vec![frame.clone(), frame]);
    }

    /// A real streaming preview emits JPEG frames and PCM audio (when the
    /// clip has an audio stream) and ends cleanly.
    #[test]
    fn mobile_preview_streams_video_and_audio() {
        let Some(ffmpeg) = std::env::var("CAPRUST_FFMPEG")
            .ok()
            .map(PathBuf::from)
            .filter(|p| p.exists())
            .or_else(|| {
                std::process::Command::new("ffmpeg")
                    .arg("-version")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|_| PathBuf::from("ffmpeg"))
            })
        else {
            eprintln!("no ffmpeg on this machine: the test has nothing to say");
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("caprust-mobile-stream-{}", std::process::id()));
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
                "sine=frequency=440:duration=2",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=64x64:rate=10:duration=2",
                "-map",
                "1:v",
                "-map",
                "0:a",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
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
            10,
            1,
            18,
            RateMode::Vbr,
            0,
            "veryfast",
            &dir,
            0,
            VideoEncoder::H264Cpu,
        )
        .expect("plan");
        let pcm = dir.join("audio.pcm");
        let (mut preview, rx) =
            MobilePreview::spawn(&ffmpeg, &plan, 0, &pcm).expect("spawn streaming preview");
        let mut videos = 0;
        let mut audios = 0;
        let mut ended = false;
        for pkt in rx {
            match pkt {
                MobilePacket::Video(jpeg) => {
                    assert_eq!(&jpeg[0..2], &[0xFF, 0xD8], "frame starts with SOI");
                    assert_eq!(
                        &jpeg[jpeg.len() - 2..],
                        &[0xFF, 0xD9],
                        "frame ends with EOI"
                    );
                    videos += 1;
                }
                MobilePacket::Audio(pcm) => {
                    assert!(!pcm.is_empty(), "audio chunk is non-empty");
                    assert_eq!(
                        pcm.len() as u64 % PCM_FRAME_BYTES,
                        0,
                        "audio chunk is a whole number of stereo s16le frames"
                    );
                    audios += 1;
                }
                MobilePacket::End => {
                    ended = true;
                    break;
                }
            }
        }
        preview.kill();
        std::fs::remove_dir_all(&dir).ok();
        assert!(videos >= 5, "streamed {videos} JPEG frames");
        assert!(audios >= 1, "streamed {audios} audio chunks");
        assert!(ended, "the stream ended cleanly");
    }
}
