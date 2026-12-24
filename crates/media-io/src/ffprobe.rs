//! ffprobe wrapper — extract media metadata via subprocess.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct MediaProbe {
    pub duration_ms: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub has_video: bool,
    pub has_audio: bool,
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    duration: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

/// Probe a media file. Returns Err if ffprobe missing or file unreadable.
pub fn probe(ffprobe: &Path, input: &Path) -> Result<MediaProbe> {
    let output = crate::silent_cmd::silent_command(ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .args(["-protocol_whitelist", "file", "-i"])
        .arg(input)
        .output()
        .with_context(|| format!("spawn ffprobe on {}", input.display()))?;

    if !output.status.success() {
        anyhow::bail!("ffprobe exited {} on {}", output.status, input.display());
    }

    let parsed: FfprobeOutput =
        serde_json::from_slice(&output.stdout).context("parse ffprobe JSON")?;

    let has_video = parsed
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("video"));
    let has_audio = parsed
        .streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("audio"));

    let vstream = parsed
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video"));

    let (width, height, fps) = if let Some(v) = vstream {
        let fps = v.avg_frame_rate.as_deref().and_then(parse_fraction);
        (v.width, v.height, fps)
    } else {
        (None, None, None)
    };

    // Prefer stream duration, fallback to format duration.
    let dur_s: Option<f64> = vstream
        .and_then(|v| v.duration.as_deref())
        .and_then(|s| s.parse().ok())
        .or_else(|| {
            parsed
                .format
                .as_ref()
                .and_then(|f| f.duration.as_deref())
                .and_then(|s| s.parse().ok())
        });

    let duration_ms = dur_s.map(|s| (s * 1000.0) as u64).unwrap_or(0);

    Ok(MediaProbe {
        duration_ms,
        width,
        height,
        fps,
        has_video,
        has_audio,
    })
}

/// Parse the `Duration: HH:MM:SS.xx` line that `ffmpeg -i <file>` prints
/// to stderr, returning milliseconds.
///
/// Used as a fallback when ffprobe is missing or reports no duration: on
/// Android the daemon's `--ffprobe` can fail to spawn (or a container may
/// omit stream/format duration), but `ffmpeg -i` still prints the duration
/// from the demuxer without decoding a single frame. ffmpeg exits with
/// status 1 ("At least one output file must be specified"), so the exit
/// status is intentionally ignored and only the line is parsed.
pub fn parse_ffmpeg_duration(stderr: &str) -> Option<u64> {
    let after = stderr
        .lines()
        .find_map(|line| line.split_once("Duration:").map(|(_, rest)| rest.trim()))?;
    let clock = after.split([',', ' ']).next()?;
    let mut parts = clock.split(':');
    let h: f64 = parts.next()?.parse().ok()?;
    let m: f64 = parts.next()?.parse().ok()?;
    let s: f64 = parts.next()?.parse().ok()?;
    let secs = h * 3600.0 + m * 60.0 + s;
    if secs.is_finite() && secs > 0.0 {
        Some((secs * 1000.0).round() as u64)
    } else {
        None
    }
}

/// Ask ffmpeg itself for a file's duration. Fast (no decoding), and works
/// even when ffprobe is unavailable. Returns None if ffmpeg cannot run or
/// no duration line appears.
pub fn probe_duration_via_ffmpeg(ffmpeg: &Path, input: &Path) -> Option<u64> {
    let output = crate::silent_cmd::silent_command(ffmpeg)
        .args(["-hide_banner", "-protocol_whitelist", "file", "-i"])
        .arg(input)
        .output()
        .ok()?;
    parse_ffmpeg_duration(&String::from_utf8_lossy(&output.stderr))
}

/// Parse "30000/1001" or "30" into f64.
fn parse_fraction(s: &str) -> Option<f64> {
    if let Some((num, den)) = s.split_once('/') {
        let n: f64 = num.parse().ok()?;
        let d: f64 = den.parse().ok()?;
        if d == 0.0 {
            return None;
        }
        Some(n / d)
    } else {
        s.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fraction_handles_ratio_and_int() {
        assert_eq!(parse_fraction("30000/1001"), Some(29.97002997002997));
        assert_eq!(parse_fraction("30"), Some(30.0));
        assert_eq!(parse_fraction("0/0"), None);
    }

    #[test]
    fn parse_ffmpeg_duration_reads_the_stderr_line() {
        let stderr = "ffmpeg version 7.1\n  Duration: 00:00:03.45, start: 0.000000, bitrate: 100 kb/s\n  Stream #0:0: Video: h264\nAt least one output file must be specified\n";
        assert_eq!(parse_ffmpeg_duration(stderr), Some(3450));
        assert_eq!(parse_ffmpeg_duration("ffmpeg version 7.1\n"), None);
        assert_eq!(
            parse_ffmpeg_duration("  Duration: 01:02:03.50, start: 0.0\n"),
            Some(3_723_500)
        );
    }
}
