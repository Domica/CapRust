//! Live microphone capture for ad-hoc narration.
//!
//! `cpal` is already a workspace dependency for output playback; this
//! module only adds the input side. Audio callbacks stay allocation-free
//! apart from extending one shared buffer under a short mutex. The
//! recorded file is plain 16-bit mono PCM WAV, written by hand so no new
//! crate is needed. The WAV is later imported as an ordinary `Audio`
//! clip by the UI, so preview and export use the existing audio graph.
//!
//! Threading note: `cpal::Stream` is `!Send` on some platforms, so the
//! stream is built and owned entirely on the worker thread. The UI only
//! holds a stop flag, a result receiver and a join handle.

use anyhow::{anyhow, bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A finished recording, ready for the media bin and timeline.
#[derive(Debug, Clone)]
pub struct Recording {
    pub path: PathBuf,
    pub duration_ms: u64,
    /// Mono PCM frames written to the WAV.
    pub frames: usize,
}

/// Handle held by the UI. Dropping it asks the worker to stop.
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

    /// Non-blocking poll. Once a result (or error) is returned, the
    /// receiver and worker thread are consumed.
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
                Some(Err(anyhow!("microphone recorder thread vanished")))
            }
        }
    }
}

impl Drop for RecorderHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Start recording from the default input device into `out_path`.
///
/// The caller chooses the path (normally under Settings → Paths → voice
/// recordings), so it can also choose the file name.
pub fn start(out_path: impl Into<PathBuf>) -> Result<RecorderHandle> {
    let out_path = out_path.into();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let (tx, rx) = channel();
    let thread = std::thread::Builder::new()
        .name("caprust-mic-recorder".into())
        .spawn(move || record_thread(out_path, worker_stop, tx))
        .context("spawn microphone recorder thread")?;

    Ok(RecorderHandle {
        stop,
        rx: Some(rx),
        thread: Some(thread),
        started_at: Instant::now(),
    })
}

fn record_thread(
    out_path: PathBuf,
    stop: Arc<AtomicBool>,
    tx: std::sync::mpsc::Sender<Result<Recording>>,
) {
    let result = (|| -> Result<Recording> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| anyhow!("no default microphone found"))?;
        let name = device.name().unwrap_or_else(|_| "<unknown>".into());
        let supported = device
            .default_input_config()
            .with_context(|| format!("no default input config for {name}"))?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let sample_rate = config.sample_rate.0;
        let channels = config.channels.max(1) as usize;

        let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
        let cb_samples = samples.clone();
        let err_fn = |err| tracing::error!("microphone input stream error: {err}");

        // Callback bodies only copy samples into the shared buffer;
        // no device work happens on the UI thread.
        let stream = match format {
            SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _| push_samples(&cb_samples, data.iter().copied()),
                err_fn,
                None,
            )?,
            SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    push_samples(&cb_samples, data.iter().map(|s| *s as f32 / 32768.0))
                },
                err_fn,
                None,
            )?,
            SampleFormat::U16 => device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    push_samples(
                        &cb_samples,
                        data.iter().map(|s| (*s as f32 - 32768.0) / 32768.0),
                    )
                },
                err_fn,
                None,
            )?,
            other => return Err(anyhow!("unsupported microphone sample format: {other:?}")),
        };
        stream.play().context("microphone stream.play()")?;
        tracing::info!("mic recorder: device={name} rate={sample_rate} ch={channels}");

        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(stream);

        let interleaved = samples
            .lock()
            .map_err(|_| anyhow!("microphone sample buffer poisoned"))?;
        let mono = downmix_to_mono(&interleaved, channels);
        drop(interleaved);

        let duration_ms = duration_ms_for(mono.len(), sample_rate);
        write_wav(&out_path, &mono, sample_rate)?;
        tracing::info!(
            "mic recorder: wrote {} frames to {}",
            mono.len(),
            out_path.display()
        );
        Ok(Recording {
            path: out_path,
            duration_ms,
            frames: mono.len(),
        })
    })();
    let _ = tx.send(result);
}

fn push_samples<I: Iterator<Item = f32>>(buffer: &Arc<Mutex<Vec<f32>>>, samples: I) {
    if let Ok(mut buf) = buffer.lock() {
        buf.extend(samples);
    }
}

/// Average interleaved channels into one mono stream. Microphones are
/// normally mono; on stereo inputs this keeps the file compact and
/// avoids a phantom centred voice recording.
pub fn downmix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

pub fn duration_ms_for(frames: usize, sample_rate: u32) -> u64 {
    if sample_rate == 0 {
        return 0;
    }
    ((frames as f64 / sample_rate as f64) * 1000.0).round() as u64
}

/// Write a minimal PCM WAV (RIFF/WAVE, mono, 16-bit). No external crate.
pub fn write_wav(path: &Path, samples: &[f32], sample_rate: u32) -> Result<()> {
    let data_len = samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| anyhow!("recording too large for WAV"))?;
    if data_len > u32::MAX as usize {
        bail!("recording exceeds the 4 GB WAV data limit");
    }
    let data_len = data_len as u32;
    let file_len = 36u32
        .checked_add(data_len)
        .ok_or_else(|| anyhow!("recording too large for WAV"))?;
    let byte_rate = sample_rate
        .checked_mul(2)
        .ok_or_else(|| anyhow!("invalid sample rate"))?;

    let mut out = BufWriter::new(
        File::create(path).with_context(|| format!("create recording {}", path.display()))?,
    );
    out.write_all(b"RIFF")?;
    out.write_all(&file_len.to_le_bytes())?;
    out.write_all(b"WAVE")?;
    out.write_all(b"fmt ")?;
    out.write_all(&16u32.to_le_bytes())?; // PCM chunk size
    out.write_all(&1u16.to_le_bytes())?; // PCM
    out.write_all(&1u16.to_le_bytes())?; // mono
    out.write_all(&sample_rate.to_le_bytes())?;
    out.write_all(&byte_rate.to_le_bytes())?;
    out.write_all(&2u16.to_le_bytes())?; // block align
    out.write_all(&16u16.to_le_bytes())?; // bits per sample
    out.write_all(b"data")?;
    out.write_all(&data_len.to_le_bytes())?;
    for sample in samples {
        let v = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.write_all(&v.to_le_bytes())?;
    }
    out.flush().context("flush WAV")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_pcm16_mono() {
        let dir = std::env::temp_dir().join(format!("caprust-wav-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("tone.wav");
        write_wav(&path, &[0.0, 1.0, -1.0], 48000).expect("write WAV");
        let bytes = std::fs::read(&path).expect("read WAV");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(&bytes[20..22], &1u16.to_le_bytes(), "PCM format");
        assert_eq!(&bytes[22..24], &1u16.to_le_bytes(), "mono");
        assert_eq!(&bytes[24..28], &48000u32.to_le_bytes());
        assert_eq!(&bytes[34..36], &16u16.to_le_bytes(), "16-bit");
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(&bytes[40..44], &6u32.to_le_bytes(), "three i16 samples");
        assert_eq!(&bytes[44..46], &0i16.to_le_bytes());
        assert_eq!(&bytes[46..48], &32767i16.to_le_bytes());
        assert_eq!(&bytes[48..50], &(-32767i16).to_le_bytes());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn downmix_averages_stereo_frames() {
        let mixed = downmix_to_mono(&[1.0, -1.0, 0.5, 0.25], 2);
        assert_eq!(mixed.len(), 2);
        assert!((mixed[0] - 0.0).abs() < 0.001);
        assert!((mixed[1] - 0.375).abs() < 0.001);
    }

    #[test]
    fn duration_uses_sample_rate() {
        assert_eq!(duration_ms_for(48_000, 48_000), 1_000);
        assert_eq!(duration_ms_for(24_000, 48_000), 500);
        assert_eq!(duration_ms_for(100, 0), 0);
    }
}
