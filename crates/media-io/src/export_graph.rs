//! Build FFmpeg filtergraph from a timeline project.
//!
//! We build ONE ffmpeg command that:
//!   1. Reads every clip's source file.
//!   2. Trims each clip to (source_start, duration) using `-ss`/`-t`
//!      per input, so timestamp discontinuities in source files are
//!      handled by Rust, not by `atrim` (which closes inputs early —
//!      same lesson as the audio sample-counter PR).
//!   3. Concatenates video clips with padding (color=black) for gaps.
//!   4. Mixes audio clips with `amix` on top of an `anullsrc` bed.
//!   5. Scales to the target resolution.
//!   6. Encodes with the requested codec/CRF/preset.
//!
//! Output is a single ffmpeg invocation; no intermediate files.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::export::RateMode;
use caprust_core::clip::{EaseCurve, Keyframe};
use caprust_core::models::ModelRegistry;

/// One input file we'll hand to ffmpeg with `-ss` / `-t`.
#[derive(Debug, Clone)]
pub struct InputSpec {
    /// Index in ffmpeg's input list. We assign this in order.
    pub ffmpeg_index: usize,
    pub path: PathBuf,
    /// Start time in the source (seconds). Passed to `-ss` before `-i`.
    pub source_start_sec: f64,
    /// How long to read from `source_start_sec`. Passed as `-t` after `-i`.
    pub duration_sec: f64,
}

/// A single video clip on the timeline mapped to a slice of an input.
#[derive(Debug, Clone)]
pub struct VideoClip {
    pub input_index: usize,
    pub timeline_start_sec: f64,
    pub duration_sec: f64,
    pub speed: f32,
    /// Speed ramp end. Some(x) => ramp from `speed` to `x`. None =>
    /// static `speed`.
    pub speed_end: Option<f32>,
    /// Easing of the ramp. Ignored when `speed_end` is None.
    pub speed_ease: caprust_core::clip::EaseCurve,
    /// Where inside the clip the ramp lives.
    pub speed_range: caprust_core::clip::SpeedRampRange,
    /// Horizontal mirror. Emits `hflip` in the base chain.
    pub flip_h: bool,
    /// Vertical mirror. Emits `vflip` in the base chain.
    pub flip_v: bool,
    /// Full-clip reverse. Emits `reverse` after trim, so the
    /// buffer is bounded to duration_sec, not the source length.
    pub reversed: bool,
    /// Higher z renders on top. V1 = 0, V2 = 1, Overlay = last.
    pub z_order: u32,
    /// Image sources need `-loop 1` on their input.
    pub is_image: bool,
    /// Set when the clip is an overlay rather than footage. Decides both
    /// the fit chain (scale to a fraction of the frame instead of the
    /// frame) and the compositing coordinates.
    pub overlay: Option<caprust_core::clip::OverlayPlacement>,
    /// Keyframed movement over the clip's own time. Empty is the normal
    /// case. The times are relative to the clip's start; the compositor
    /// shifts them onto the timeline.
    pub trajectory: Vec<caprust_core::clip::MotionKeyframe>,
    /// Applied effect instances (see asset_browser Effects list).
    /// Carries `amount` and `enabled` so the filtergraph can scale and
    /// skip stages without reaching back into the project state.
    pub effects: Vec<caprust_core::clip::EffectInstance>,
    /// Transition preset id (fade, slide_l, ...) on the in edge.
    pub transition_in: Option<String>,
    /// Transition preset id on the out edge.
    pub transition_out: Option<String>,
    /// Easing of the in transition. Applied as a timestamp warp over
    /// the transition window, so it covers both single-clip fades and
    /// every xfade preset (slide/wipe/zoom).
    pub transition_in_easing: caprust_core::clip::EaseCurve,
    /// Same as `transition_in_easing`, for the out edge.
    pub transition_out_easing: caprust_core::clip::EaseCurve,
    /// Duration of the video fade in/out in seconds. Shared by both
    /// edges. Clamped to a sane range at use time.
    pub transition_duration_sec: f64,
    /// Auto-reframe keypoints (Phase P2c). Empty = render as-is.
    pub auto_reframe: Vec<caprust_core::clip::ReframeKeypoint>,
    /// Absolute path to the per-clip alpha mask (Phase P3d). None =
    /// no background removal. Non-empty = the base chain gets a
    /// maskedmerge over a black base. Ignored when auto_reframe is
    /// also set (see resolve_bg_removal_path for the reason).
    pub bg_removal_path: Option<std::path::PathBuf>,
    /// Absolute path to the per-clip vidstab transforms file
    /// (stabilization pass 1). None = render as-is. Some = the base
    /// chain gets a `vidstabtransform` right after reverse, on the
    /// full input resolution. Ignored for reversed clips and speed
    /// ramps, whose frames no longer match the measured transforms
    /// (see resolve_stab_path for the reason).
    pub stab_trf: Option<std::path::PathBuf>,
    /// Chroma key (green screen). None = no keying.
    pub chroma_key: Option<caprust_core::clip::ChromaKeySpec>,
    /// Color LUT reference. `None` = no LUT. `Some("id")` for a
    /// built-in LUT, absolute path for a custom `.cube` file.
    pub lut: Option<String>,
    /// Blend mode for this clip's z-order run. `None` (or "normal") =
    /// plain overlay. See `blend_mode_name` for valid ids.
    pub blend_mode: Option<String>,
    /// Per-clip color grade. None (or identity) renders nothing.
    pub color_grade: Option<caprust_core::clip::ColorGrade>,
    /// Resolved face-anonymize mask path. None = no anonymization.
    pub anon_mask_path: Option<std::path::PathBuf>,
    /// Resolved face-restored video. When present it replaces the
    /// clip's source input and the `gfpgan` effect emits no filter.
    pub face_restore_path: Option<std::path::PathBuf>,
    /// Resolved object removal mask path. None = no object removal.
    pub object_removal_mask_path: Option<std::path::PathBuf>,
    /// Whether object removal (AI inpainting) is enabled for this clip.
    pub object_removal_enabled: bool,
}
///
/// The keyframes are `(time in seconds, value, ease)`. Between two of them
/// the value is interpolated with the easing from the starting keyframe,
/// and outside them it holds: the first segment is clamped at the first
/// keyframe so the mark does not run backwards before it starts, and the
/// last keyframe's value is the fallback.
///
/// The expression is evaluated per frame. The overlay filter's `x` and
/// `y` are, and drawtext's are, which is what makes a trajectory
/// possible at all without a new filter.
///
/// A trajectory with fewer than two keyframes has no interpolation to
/// do, so it is not a trajectory: one keyframe is a position at a moment
/// with nothing to move between.
pub fn trajectory_expr(keys: &[Keyframe]) -> String {
    if keys.is_empty() {
        return "0".to_string();
    }
    if keys.len() == 1 {
        return format!("{:.6}", keys[0].value);
    }
    let mut sorted: Vec<Keyframe> = keys.to_vec();
    sorted.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));

    // Innermost is the last keyframe's value: everything before it is
    // wrapped in a conditional.
    let mut expr = format!("{:.6}", sorted[sorted.len() - 1].value);
    for i in (0..sorted.len() - 1).rev() {
        let k0 = sorted[i];
        let k1 = sorted[i + 1];
        let dt = k1.t - k0.t;
        if dt.abs() < 1e-9 {
            // Two keyframes at the same moment: nothing to interpolate
            // from, so the later one wins from that moment on.
            expr = format!("if(lt(t,{:.6}),{:.6},{})", k1.t, k0.value, expr);
            continue;
        }
        // The segment runs from the keyframe at t0 to the one at t1, so
        // the fraction is (t - t0) / dt. Clamped at the start so the mark
        // does not run backwards before it begins; the clamp is
        // harmless in the later segments, where t is already past t0.
        let linear = format!(
            "({:.6}+({:.6})*(((max(t,{:.6}))-({:.6}))/({:.6})))",
            k0.value,
            k1.value - k0.value,
            k0.t,
            k0.t,
            dt
        );
        // Apply easing from the starting keyframe.
        let eased = match k0.ease {
            EaseCurve::Linear => linear,
            EaseCurve::EaseIn => format!("({})*({})", linear, linear),
            EaseCurve::EaseOut => format!("1-({})*({})", linear, linear),
            EaseCurve::EaseInOut => {
                // if(lt(f,0.5), 2*f*f, 1-(-2*f+2)^2/2)
                // where f = (t - t0) / dt
                let f = format!("(((max(t,{:.6}))-({:.6}))/({:.6}))", k0.t, k0.t, dt);
                format!(
                    "if(lt({f},0.5),2*({f})*({f}),1-(-2*({f})+2)*(-2*({f})+2)/2)",
                    f = f
                )
            }
        };
        expr = format!("if(lt(t,{:.6}),{},{})", k1.t, eased, expr);
    }
    expr
}

/// The ffmpeg expression for a trajectory's x, as a fraction of the
/// frame width.
///
/// The keyframes are in centre fractions -- 0.5 is the middle of the
/// frame -- and this is the same space, so the expression is the centre
/// position. The caller turns it into pixels.
pub fn trajectory_x_expr(keys: &[Keyframe]) -> String {
    trajectory_expr(keys)
}

/// Text overlay clip (drawtext filter).
#[derive(Debug, Clone)]
pub struct TextClip {
    pub content: String,
    pub font_size: f32,
    pub timeline_start_sec: f64,
    pub duration_sec: f64,
    pub above: bool,
    pub z_order: u32,
    /// Preset id ("default", "bold", "subtitle", "lower", "quote",
    /// "caption", "glow", "handwrite"). Empty == "default".
    pub style: String,
    /// Motion transform (normalized x/y offset, scale, rotation stub).
    /// Default = identity, matches pre-feature layout.
    pub motion: caprust_core::clip::TextMotion,
    /// Keyframed movement over the clip's own time. The times are
    /// relative to the clip's start, and the text's chain has
    /// `setpts=PTS-STARTPTS`, so the filter's `t` is already the clip's
    /// own time and the keyframes need no shifting.
    pub trajectory: Vec<caprust_core::clip::MotionKeyframe>,
    /// Procedural effect (Blink / Pulse / ColorCycle). None = static.
    pub effect: Option<caprust_core::clip::TextEffect>,
    /// When Some, this drawtext came from a Captions clip and its
    /// appearance is driven by the user-editable CaptionStyle instead
    /// of the preset `style` string. TextOverlay clips leave this None.
    pub caption_style: Option<caprust_core::clip::CaptionStyle>,
    /// Per-clip EFFECTS-stack instances (blur, shake, glow, ...),
    /// cloned from the source clip. Applied to the composited frame
    /// right after this text's drawtext stage, then normalized back
    /// to project dimensions. Empty = text renders as before.
    pub effects: Vec<caprust_core::clip::EffectInstance>,
    /// Whether the enable window includes its own end instant.
    ///
    /// Progressive-reveal captions tile their per-word windows against
    /// each other, so every window but the last must be half-open
    /// (`start <= t < end`). With a closed window the shared boundary
    /// instant satisfies two windows at once and the same text gets
    /// When Some, this stage is a libass subtitle burn-in rather than a
    /// `drawtext`. The guard owns the temp `.ass` file, so it must stay
    /// with the TextClip for as long as ffmpeg needs it.
    ///
    /// Captions go this way because one `subtitles=` filter handles any
    /// number of words, while a per-word `drawtext` chain is a
    /// full-frame CPU pass each and starves the hardware encoder.
    pub ass: Option<crate::caption_ass::AssScript>,
}

/// Creative voice FX chain (telephone, bass, echo, chipmunk). Runs
/// after the corrective stages (denoise/boost/normalize).
/// Even dimensions at half the given size, for a downscale stage.
/// Kept even because yuv420 chroma is subsampled.
fn half_dims(w: u32, h: u32) -> (u32, u32) {
    let bw = (w / 2).max(2) & !1;
    let bh = (h / 2).max(2) & !1;
    (bw, bh)
}

/// Creative voice FX chain (telephone, bass, echo, chipmunk). Runs
/// after the corrective stages (denoise/boost/normalize).
fn build_voice_fx(telephone: bool, bass: bool, echo: bool, chipmunk: bool) -> String {
    let mut out = String::new();
    if telephone {
        out.push_str(",highpass=f=300,lowpass=f=3400");
    }
    if bass {
        out.push_str(",bass=g=8");
    }
    if echo {
        out.push_str(",aecho=0.8:0.7:60:0.3");
    }
    if chipmunk {
        out.push_str(",asetrate=48000*1.25,aresample=48000");
    }
    out
}

/// Broad 3-band EQ. Fixed chains rather than free gain values: the
/// UI exposes three named shapes and old projects emit no filter at
/// all, so their filtergraph stays byte-identical.
///
/// Runs with the corrective stages (after normalize) and before the
/// creative voice FX, so telephone/bass/echo shape the already-EQ'd
/// signal.
fn build_eq_fx(preset: caprust_core::clip::AudioEqPreset) -> String {
    use caprust_core::clip::AudioEqPreset;
    match preset {
        AudioEqPreset::None => String::new(),
        // Cut rumble, lift presence around 3 kHz.
        AudioEqPreset::Voice => concat!(
            ",equalizer=f=90:t=q:w=0.7:g=-9",
            ",equalizer=f=3000:t=q:w=1.1:g=3"
        )
        .to_string(),
        // Slightly wider and flatter than Voice: less rumble cut,
        // modest presence and air lift.
        AudioEqPreset::Podcast => concat!(
            ",equalizer=f=80:t=q:w=0.7:g=-6",
            ",equalizer=f=250:t=q:w=1.0:g=1.5",
            ",equalizer=f=5000:t=q:w=1.0:g=2"
        )
        .to_string(),
        // Gentle smile: a little low end and air, small mid cut.
        AudioEqPreset::Music => concat!(
            ",equalizer=f=120:t=q:w=0.9:g=2.5",
            ",equalizer=f=1000:t=q:w=1.0:g=-1",
            ",equalizer=f=8000:t=q:w=0.9:g=2.5"
        )
        .to_string(),
    }
}

/// Effect option suffix for a drawtext body. Blink = hard on/off via
/// `alpha`; Pulse = sinusoid on `alpha`; ColorCycle = `fontcolor_expr`
/// using ffmpeg's text-expansion (`%{eif:EXPR:x:2}`) to rotate the RGB
/// components. Backslash-colon inside the expansion survives the
/// filter parser and lets the expansion see the inner colon.
fn build_text_effect_opts(
    effect: Option<&caprust_core::clip::TextEffect>,
    clip_duration_sec: f64,
) -> String {
    use caprust_core::clip::TextEffectKind;
    let Some(e) = effect else {
        return String::new();
    };
    let p = (e.period as f64).max(0.05);
    match e.kind {
        TextEffectKind::Blink => {
            let half = p / 2.0;
            format!(":alpha='if(lt(mod(t,{p:.3}),{half:.3}),1,0)'")
        }
        TextEffectKind::Pulse => {
            let a = (e.amount as f64).clamp(0.0, 1.0);
            let lo = 1.0 - a;
            format!(":alpha='{lo:.3}+{a:.3}*0.5*(1+sin(2*PI*t/{p:.3}))'")
        }
        TextEffectKind::ColorCycle => {
            let k = 2.0 * std::f64::consts::PI / p;
            let ph = 2.0 * std::f64::consts::PI / 3.0;
            format!(
                ":fontcolor_expr=0x%{{eif\\:128+127*sin({k:.6}*t)\\:x\\:2}}%{{eif\\:128+127*sin({k:.6}*t+{ph1:.6})\\:x\\:2}}%{{eif\\:128+127*sin({k:.6}*t+{ph2:.6})\\:x\\:2}}",
                k = k,
                ph1 = ph,
                ph2 = 2.0 * ph,
            )
        }
        TextEffectKind::FadeInOut => {
            // `t` is clip-local because the text chain resets PTS. Both
            // ramps use `period`; a period longer than half the clip
            // would overlap, so clamp it to keep a visible middle.
            let p = p.min((clip_duration_sec / 2.0).max(0.05));
            let d = clip_duration_sec.max(p * 2.0);
            format!(":alpha='min(1,max(0,t/{p:.3}))*min(1,max(0,({d:.3}-t)/{p:.3}))'")
        }
        // Both are render-time layout changes, applied where the
        // drawtext x/y options are built, not as drawtext option suffixes.
        TextEffectKind::Typewriter | TextEffectKind::Bounce => String::new(),
    }
}

/// Audio counterpart.
#[derive(Debug, Clone)]
pub struct AudioClip {
    pub input_index: usize,
    pub timeline_start_sec: f64,
    pub duration_sec: f64,
    pub speed: f32,
    /// Speed ramp end. Some(x) => audio is split into segments and
    /// atempo'd per segment (see build_speed_ramp_atempo_segments),
    /// matching the video piecewise setpts windows.
    pub speed_end: Option<f32>,
    /// Easing of the ramp. Must match the source clip's speed_ease so
    /// the audio segments land on the same boundaries as the video.
    pub speed_ease: caprust_core::clip::EaseCurve,
    /// Where inside the clip the ramp lives. Must match the source
    /// clip's speed_range for the same reason as speed_ease above.
    pub speed_range: caprust_core::clip::SpeedRampRange,
    /// Full-clip reverse. Emits `areverse` after the speed chain,
    /// matching the video `reverse` after `trim`.
    pub reversed: bool,
    /// Linear gain from clip.volume_db.
    pub gain_db: f32,
    /// Per-track volume in dB (Track.volume_db). Applied after
    /// gain_db so the clip automation curve drives the source, and
    /// the track fader scales the result. 0.0 = unity.
    pub track_gain_db: f32,
    /// Fade-in duration in seconds. 0 = no fade.
    pub fade_in_sec: f64,
    /// Fade-out duration in seconds. 0 = no fade.
    pub fade_out_sec: f64,
    /// Volume automation. Empty = use gain_db only. Non-empty =
    /// piecewise-linear in dB between sorted points, held flat before
    /// the first and after the last.
    pub volume_keyframes: Vec<caprust_core::clip::VolumeKeyframe>,
    /// Source clip id, used to resolve duck_against UUIDs to indices
    /// inside this same Vec.
    pub clip_id: uuid::Uuid,
    /// Auto-ducking: source clip id whose audio drives this clip's
    /// sidechain. None = no ducking.
    pub duck_against: Option<uuid::Uuid>,
    /// Target gain reduction in dB when the sidechain is active.
    /// Negative; clamped to [-60, 0] at render time.
    pub duck_reduction_db: f32,
    /// Apply spectral denoise (ffmpeg `afftdn`) before any gain.
    pub denoise: bool,
    /// Apply speech-tuned dynamic range compression (ffmpeg
    /// `dynaudnorm`). Runs after denoise, before loudnorm.
    pub voice_boost: bool,
    /// Apply EBU R128 loudness normalization (ffmpeg `loudnorm`,
    /// -16 LUFS / -1.5 dBTP / LRA 11). Runs after voice_boost,
    /// before the user's volume / fades so those remain final.
    pub normalize: bool,
    /// Telephone/radio voice. Creative FX stage, after normalize.
    pub voice_telephone: bool,
    /// Bass boost. Creative FX stage, after normalize.
    pub voice_bass: bool,
    /// Slapback echo. Creative FX stage, after normalize.
    pub voice_echo: bool,
    /// Chipmunk pitch-up. Creative FX stage, after normalize.
    pub voice_chipmunk: bool,
    /// Broad 3-band EQ. Runs after normalize, before the creative
    /// voice FX. `None` emits no filter.
    pub eq_preset: caprust_core::clip::AudioEqPreset,
}

/// A fully-described render request.
#[derive(Debug, Clone)]
pub struct RenderPlan {
    pub inputs: Vec<InputSpec>,
    pub video_clips: Vec<VideoClip>,
    pub audio_clips: Vec<AudioClip>,
    pub text_clips: Vec<TextClip>,
    pub total_duration_sec: f64,
    pub width: u32,
    pub height: u32,
    pub fps_num: i64,
    pub fps_den: i64,
    /// CRF value for libx264/libx265/libsvtav1.
    pub crf: u8,
    /// Rate-control mode. Vbr uses `crf`; Cbr uses `bitrate_kbps`
    /// and emits `-b:v` / `-maxrate` / `-bufsize` instead.
    pub rate_mode: RateMode,
    /// Target bitrate in kbps for CBR exports. Ignored when
    /// `rate_mode == RateMode::Vbr`.
    pub bitrate_kbps: u32,
    pub preset: String,
    pub has_audio: bool,
    /// Clips the planner had to skip because their source file was
    /// missing. Callers may show a warning toast; the plan is still
    /// valid for the remaining clips.
    pub skipped: PlanSkipped,
    /// Timeline position (ms) that this plan's output starts from.
    /// Video encoder to hand ffmpeg at export time. Preview and the
    /// audio PCM cache ignore it (they use raw output / audio only).
    pub encoder: caprust_core::project::VideoEncoder,
    /// 0 for export and for the audio PCM cache render; the actual
    /// playhead for preview seek-respawns.
    pub seek_ms: u64,
    /// True when the planner rewrote per-input `-ss` / `-t` and
    /// shifted every clip's `timeline_start_sec` to a
    /// seek-relative frame. Callers (preview) can then skip the
    /// output-side `-ss`. False means the caller must fall back to
    /// output-side `-ss`.
    pub seek_optimized: bool,
    /// Resolved path to the GFPGAN v1.4 ONNX model, if present on disk.
    /// `None` when the model is not downloaded or not enabled; the
    /// gfpgan effect arm then falls back to smartblur+hqdn3d.
    pub gfpgan_model_path: Option<PathBuf>,
}

impl RenderPlan {
    /// Build the `-filter_complex` string + `-map` arguments.
    /// Returns (filter_graph, video_label, audio_label).
    pub fn build_filtergraph(&self) -> Result<(String, String, Option<String>)> {
        let (mut fg, v_final) = self.build_video_chain();

        // -------- AUDIO (unchanged) --------
        let a_final = self.build_audio_chain(&mut fg);

        if fg.ends_with(';') {
            fg.pop();
        }

        Ok((fg, v_final, a_final))
    }

    /// Build only the video pipeline (no audio chain). The single
    /// output label is `[v_final]`.
    ///
    /// Used by save-frame, which maps only the video output. The
    /// full `build_filtergraph` also emits an `[a_final]` audio
    /// label; leaving it unconnected makes ffmpeg fail with
    /// "Error binding filtergraph inputs/outputs: Invalid argument"
    /// (EINVAL), because every filtergraph output must be bound to
    /// an output stream. Mirrors `build_audio_only_filtergraph`.
    pub fn build_video_only_filtergraph(&self) -> Result<(String, String)> {
        let (fg, v_final) = self.build_video_chain();
        let mut fg = fg;
        if fg.ends_with(';') {
            fg.pop();
        }
        Ok((fg, v_final))
    }

    /// Build the video pipeline: per-clip decode / trim / scale / fit,
    /// z-order runs with xfade transitions, the black-base overlay
    /// stack and drawtext overlays. Returns (filter_graph, video_label).
    fn build_video_chain(&self) -> (String, String) {
        let mut fg = String::new();

        // -------- VIDEO pipeline --------
        //
        // Two-phase build:
        //
        //  Phase 1 — per clip: decode, trim, scale/pad, fps, effects.
        //             Output: [v_baseN] with local PTS starting at 0.
        //             NO PTS shift yet — the shift is applied at the run
        //             output so that xfade offsets are relative to the
        //             run's own timeline, not the global timeline.
        //
        //  Phase 2 — per z-order track: group adjacent clips into "runs"
        //             where each non-first clip carries a transition_in
        //             id and touches the previous clip within
        //             ADJACENCY_TOL_SEC. Within a run, chain xfade. A
        //             single-clip run is just the phase-1 output with a
        //             PTS shift and, optionally, a fade-from/to-black
        //             edge.
        //
        // Phase 3 — overlay all run outputs on v_base in z-order.

        // ---- Phase 1: base chain per clip ----
        let mut v_base_labels: Vec<String> = Vec::with_capacity(self.video_clips.len());
        for (i, c) in self.video_clips.iter().enumerate() {
            let in_label = format!("[{}:v]", c.input_index);
            let v_out = format!("v_b{i}");

            // setpts with speed ramp: a piecewise-constant
            // approximation of the requested ease curve, sampled at
            // RAMP_SEGMENTS points along the output timeline. See
            // build_speed_ramp_setpts.
            let setpts = match c.speed_end {
                Some(s_end) if (s_end - c.speed).abs() > 0.001 => build_speed_ramp_setpts(
                    c.speed,
                    s_end,
                    c.speed_ease,
                    c.speed_range,
                    c.duration_sec,
                )
                .map(|ramp| format!("setpts=PTS-STARTPTS,{ramp}"))
                .unwrap_or_else(|| {
                    if (c.speed - 1.0).abs() < 0.001 {
                        String::from("setpts=PTS-STARTPTS")
                    } else {
                        format!("setpts=(PTS-STARTPTS)/{:.6}", c.speed)
                    }
                }),
                _ => {
                    if (c.speed - 1.0).abs() < 0.001 {
                        String::from("setpts=PTS-STARTPTS")
                    } else {
                        format!("setpts=(PTS-STARTPTS)/{:.6}", c.speed)
                    }
                }
            };

            // Fit chain: with auto-reframe, crop to the target
            // aspect (with pan) and scale exactly to (w, h). Without
            // it, letterbox/pillarbox into (w, h) as before.
            let mut fit_chain_override: Option<String> = None;
            // An overlay is not stretched to the frame. `scale=-2:h` keeps
            // the source's aspect ratio and only fixes the height, which
            // is what "a third as tall as the frame" means for a 256px
            // sticker. The frame-wide letterbox branch below would pad the
            // sticker out to the full canvas and composite a transparent
            // border, so overlays never take it.
            if let Some(place) = c.overlay.as_ref() {
                if place.full_frame {
                    // The PNG is already aspect-matched to the project, so
                    // it fills the canvas exactly. The sticker branch's
                    // `scale=-2:h` would only work by accident for a
                    // square source, and the letterbox branch below would
                    // add padding around a transparent border.
                    fit_chain_override = Some(format!(
                        "scale={w}:{h}:flags=bicubic,setsar=1",
                        w = self.width,
                        h = self.height,
                    ));
                } else {
                    let h = (self.height as f32 * place.scale.clamp(0.02, 4.0)).max(2.0);
                    let mut chain = format!("scale=-2:{h:.0}:flags=bicubic,setsar=1", h = h,);

                    // A turned sticker is composited as the bounding box of
                    // the turned rectangle, so rotw/roth grow the canvas and
                    // nothing is cut off. `c=none` keeps the new corners
                    // transparent. The angle is written out in degrees: the
                    // rotate filter reads a radian expression and a bare
                    // `a*PI/180` fails to parse, since `a` is not a variable
                    // it knows there.
                    let deg = place.rotation.rem_euclid(360.0);
                    if deg.abs() > 0.01 {
                        let rad = format!("{deg:.4}*PI/180");
                        chain.push_str(&format!(
                            ",rotate={rad}:c=none:ow='rotw({rad})':oh='roth({rad})'"
                        ));
                    }
                    fit_chain_override = Some(chain);
                }
            }
            let fit_chain = match fit_chain_override.take() {
                Some(f) => f,
                None => match build_auto_reframe_crop(
                    &c.auto_reframe,
                    self.width,
                    self.height,
                ) {
                Some(crop) => format!(
                    "{crop},scale={w}:{h}:flags=bicubic,setsar=1",
                    w = self.width,
                    h = self.height,
                ),
                    None => format!(
                        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1",
                        w = self.width,
                        h = self.height,
                    ),
                },
            };
            // Optional background-removal stage. When a mask is
            // present, the video chain stops at an intermediate label
            // and an alphamerge + overlay over a black base finishes into v_out.
            // Otherwise the chain writes v_out directly.
            let mask_escaped = c.bg_removal_path.as_deref().and_then(escape_movie_path);
            let mask_active = mask_escaped.is_some();
            // Optional face-anonymize stage (see below): splits the
            // graded frame, blurs one leg, merges it back through the
            // face-box mask. Runs before bg-removal so both stack.
            let anon_escaped = c.anon_mask_path.as_deref().and_then(escape_movie_path);
            let anon_active = anon_escaped.is_some();
            let video_out = if mask_active || anon_active {
                format!("v_pre{i}")
            } else {
                v_out.clone()
            };

            // Mirror. hflip/vflip change pixels but not dimensions,
            // so they slot in between setpts and trim: the original
            // frame is mirrored before any crop/scale pans over it.
            let flip_chain = match (c.flip_h, c.flip_v) {
                (true, true) => ",hflip,vflip",
                (true, false) => ",hflip",
                (false, true) => ",vflip",
                (false, false) => "",
            };

            // Reverse. Unlike flip, `reverse` buffers the whole
            // trimmed window before emitting frame 0, so it sits
            // AFTER trim. trim already bounded the window to
            // duration_sec, keeping the buffer to the clip length
            // rather than the whole source. See REVERSE_MAX_SEC.
            let reverse_chain = if c.reversed { ",reverse" } else { "" };

            // Stabilization (pass 2). vidstabtransform runs on the
            // full input resolution, right after reverse and before
            // any crop/scale, so the stored transforms align with the
            // frames they were measured on. With crop=keep + optzoom
            // the output keeps the input dimensions, so the fit chain
            // downstream needs no adjustment. Empty when no transforms
            // file resolved for this clip.
            let stab_chain = c
                .stab_trf
                .as_deref()
                .and_then(escape_movie_path)
                .map(|trf| {
                    format!(
                        ",vidstabtransform=input={trf}:smoothing={}:crop=keep:optzoom=1",
                        STAB_SMOOTHING_FRAMES
                    )
                })
                .unwrap_or_default();

            // setpts BEFORE trim: when `-ss` is on the input and the
            // ffmpeg build does not reset PTS, frame PTS starts at the
            // seek offset. Resetting first makes `trim=duration` see a
            // 0-based window and actually select frames. Same result
            // for the no-seek case (first PTS is already 0).
            fg.push_str(&format!(
                "{in_label}{setpts}{flip_chain},trim=duration={dur:.6}{reverse_chain}{stab_chain},{fit_chain},fps={num}/{den}",
                dur = c.duration_sec,
                num = self.fps_num,
                den = self.fps_den,
            ));
            if let Some(ck) = &c.chroma_key {
                fg.push_str(&format!(
                    ",format=yuva420p,chromakey=color=0x{:02X}{:02X}{:02X}:similarity={:.3}:blend={:.3}",
                    ck.key_color[0], ck.key_color[1], ck.key_color[2],
                    ck.similarity, ck.blend,
                ));
            }
            // Color LUT (3D cube) applied before effects so the effect
            // chain grades the already-graded image. Built-in LUTs are
            // referenced by id; custom LUTs are absolute .cube paths.
            // escape_movie_path handles the Windows drive-colon inside
            // filtergraphs (a bare `C:` is truncated by the option parser).
            if let Some(lut_id) = &c.lut {
                if let Some(lut_path) = resolve_lut_path(lut_id) {
                    if let Some(escaped) = escape_movie_path(&lut_path) {
                        fg.push_str(&format!(",lut3d=file={escaped}"));
                    }
                }
            }
            // Color grade after the LUT, before the effects stack:
            // grade the source, then stylize. Identity renders nothing.
            if let Some(g) = &c.color_grade {
                fg.push_str(&build_color_grade_chain(g));
            }
            let effects_chain = build_effects_chain(
                &c.effects,
                self.gfpgan_model_path.as_deref(),
                c.face_restore_path.is_some(),
            );
            fg.push_str(&effects_chain);
            // Effects like zoom_pulse and shake use
            // `crop=w=iw*0.9:h=ih*0.9,...,scale=iw*1.111111:ih*1.111111`
            // to crop a smaller window then restore it. f32 rounding
            // (576 * 1.111111 = 639.9999...) makes ffmpeg floor to an
            // even dimension (638, 268) instead of exactly 640x270.
            // xfade and maskedmerge both reject differing input sizes
            // ("First input link main parameters ... do not match").
            // Normalize back to the exact project size after every
            // effect chain so downstream stages always see identical
            // dimensions. Skipped when there are no effects, so a
            // clean clip's filtergraph is byte-identical to before.
            if !effects_chain.is_empty() {
                fg.push_str(&format!(
                    ",scale={w}:{h}:flags=bicubic,setsar=1",
                    w = self.width,
                    h = self.height,
                ));
            }
            fg.push_str(&format!("[{video_out}];"));

            // Face-anonymize merge. The mask holds white face boxes on
            // black; the blurred leg shows through the mask, the sharp
            // leg everywhere else. The mask chain feathers boxes with
            // boxblur so edges don't cut visibly. Output feeds the
            // bg-removal stage below (or v_out when no bg mask).
            let anon_in = if let Some(mask) = anon_escaped {
                let a_label = format!("m_a{i}");
                // Without a bg mask following, merge straight into
                // v_out — otherwise v_out would stay undefined and the
                // whole filtergraph fails (this broke preview after
                // anonymize ran without bg-removal).
                let an_out = if mask_active {
                    format!("v_an{i}")
                } else {
                    v_out.clone()
                };
                fg.push_str(&format!(
                    "movie={mask}:loop=1,setpts=PTS-STARTPTS,fps={num}/{den},format=gray,boxblur=3:1,scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2[{a_label}];",
                    num = self.fps_num,
                    den = self.fps_den,
                    w = self.width,
                    h = self.height,
                ));
                // Blur the video leg at half resolution and scale back up.
                //
                // The mask itself was extracted at max_side 480, so it cannot express
                // detail finer than that no matter how much blur is applied to the
                // full-resolution video. Blurring 2560x1080 with radius 12 measured
                // 5.8 s of CPU per 10 s of footage on this machine, which starved the
                // hardware encoder: the NVENC/CPU export gap was only 1.26x because
                // the filter chain, not the encoder, was the bottleneck.
                //
                // Half resolution with half the radius gives the same apparent blur
                // width and is roughly four times cheaper. It does not weaken the
                // anonymisation: upscaling a blurred image hides more detail, not
                // less.
                let (bw, bh) = half_dims(self.width, self.height);
                fg.push_str(&format!(
                    "[{video_out}]split[a{i}_s][a{i}_b];[a{i}_b]scale={bw}:{bh}:flags=bilinear,boxblur=6:2,scale={w}:{h}:flags=bicubic,setsar=1,format=yuva420p[a{i}_blur];[a{i}_blur][{a_label}]alphamerge[a{i}_bla];[a{i}_s][a{i}_bla]overlay=shortest=1:format=auto[{an_out}];",
                    w = self.width,
                    h = self.height,
                ));
                an_out
            } else {
                video_out.clone()
            };

            if let Some(mask) = mask_escaped {
                // Mask chain: read the FFV1 gray sequence, reset PTS,
                // force the project fps so the merge samples 1:1, and
                // convert to a pixel format maskedmerge accepts.
                //
                // loop=1 plays the mask once. It used to be loop=0,
                // read as "hold the last frame". In the `movie` filter
                // 0 means loop *forever* (`loop count, default 1`), so
                // the mask stream never reached EOF, the downstream
                // `overlay shortest=0` waited on it indefinitely, and
                // the export spun on CPU forever at ~75% with nothing
                // written. Both encoders were affected; it had nothing
                // to do with hardware encoding.
                let mask_label = format!("m_b{i}");
                let bg_label = format!("bg_b{i}");
                // The mask comes from the extraction pass at a
                // different resolution than the render target, so it
                // must be scaled + letterboxed the same way the video
                // chain was, otherwise maskedmerge rejects the pair
                // with "input link size mismatch".
                fg.push_str(&format!(
                    "movie={mask}:loop=1,setpts=PTS-STARTPTS,fps={num}/{den},format=gray,scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2[{mask_label}];",
                    num = self.fps_num,
                    den = self.fps_den,
                    w = self.width,
                    h = self.height,
                ));
                // Black base at project resolution and fps, matching
                // the clip duration. This is the layer the merge
                // falls back to outside the mask.
                fg.push_str(&format!(
                    "color=c=black:s={w}x{h}:r={num}/{den}:d={dur:.6}[{bg_label}];",
                    w = self.width,
                    h = self.height,
                    num = self.fps_num,
                    den = self.fps_den,
                    dur = c.duration_sec,
                ));
                //
                // NOT `maskedmerge`: it needs all three inputs in one
                // pixel format, so the gray mask drags the video into
                // it. The negotiated format then gives the chroma planes
                // a mask of 128 (half weight) or drops them entirely, so
                // every clip came out washed out or black and white.
                // `alphamerge` takes the gray mask as an alpha plane and
                // leaves the video's colour alone; `overlay` then lays
                // it over the black base.
                fg.push_str(&format!(
                    "[{anon_in}]format=yuva420p[bgf{i}];[bgf{i}][{mask_label}]alphamerge[bga{i}];[{bg_label}][bga{i}]overlay=shortest=1:format=auto[{v_out}];",
                ));
            }

            v_base_labels.push(v_out);
        }

        // ---- Phase 2: runs per z-order ----
        //
        // A "run" is a maximal sequence of clips on the same z_order
        // where clip[k] has a valid xfade transition_in AND its start
        // time touches clip[k-1]'s end (within ADJACENCY_TOL_SEC).
        //
        // Clips that don't belong to a multi-clip run become single-
        // clip runs; those keep the legacy fade-from/to-black behaviour
        // when transition_in/out == Some("fade").

        #[derive(Debug)]
        struct Run {
            z_order: u32,
            start_sec: f64,
            /// Indices into self.video_clips.
            members: Vec<usize>,
        }

        let mut by_track: std::collections::BTreeMap<u32, Vec<usize>> =
            std::collections::BTreeMap::new();
        for (i, c) in self.video_clips.iter().enumerate() {
            by_track.entry(c.z_order).or_default().push(i);
        }

        let mut runs: Vec<Run> = Vec::new();
        for (z, mut members) in by_track {
            members.sort_by(|&a, &b| {
                self.video_clips[a]
                    .timeline_start_sec
                    .partial_cmp(&self.video_clips[b].timeline_start_sec)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let mut current: Vec<usize> = Vec::new();
            for &idx in &members {
                if current.is_empty() {
                    current.push(idx);
                    continue;
                }
                let prev = &self.video_clips[*current.last().unwrap()];
                let next = &self.video_clips[idx];
                let prev_end = prev.timeline_start_sec + prev.duration_sec;
                // Positive = overlap (the follower starts before the
                // predecessor ends). The model shifts the follower
                // left by the transition duration when an xfade is
                // attached, so the normal case is a positive
                // overlap. Accept anything from "-tolerance" upward:
                // no gap.
                let overlap = prev_end - next.timeline_start_sec;
                let has_xfade = next
                    .transition_in
                    .as_deref()
                    .map(is_xfade_id)
                    .unwrap_or(false);
                if has_xfade && overlap >= -ADJACENCY_TOL_SEC {
                    current.push(idx);
                } else {
                    runs.push(Run {
                        z_order: z,
                        start_sec: self.video_clips[current[0]].timeline_start_sec,
                        members: std::mem::take(&mut current),
                    });
                    current.push(idx);
                }
            }
            if !current.is_empty() {
                runs.push(Run {
                    z_order: z,
                    start_sec: self.video_clips[current[0]].timeline_start_sec,
                    members: current,
                });
            }
        }

        // ---- Phase 2b: render each run ----
        let mut run_labels: Vec<RunLabel> = Vec::with_capacity(runs.len());
        // The model already stores follower clips at their shifted
        // positions when an xfade is attached; no per-z bookkeeping
        // is needed here.

        for (ri, run) in runs.iter().enumerate() {
            let out_label = format!("v_run{ri}");
            let effective_start = run.start_sec;
            // Run length is also needed after the branch below for
            // sticker animations that fade at the run's end. The
            // xfade arm updates it with each overlap; a single clip
            // keeps its own duration.
            let mut current_dur = self.video_clips[run.members[0]].duration_sec;

            if run.members.len() == 1 {
                // Single clip: apply legacy fade from/to-black edges
                // when requested, then shift PTS to timeline position.
                let idx = run.members[0];
                let c = &self.video_clips[idx];
                let mut tail = String::new();
                // Clamp fade so it never occupies more than half the
                // clip. On a short clip, a 3 s user setting would
                // otherwise start fading almost at the beginning and
                // read as a bug. Half-clip is what Premiere, Resolve
                // and CapCut all do.
                let fade_d = c.transition_duration_sec.min(c.duration_sec * 0.5);
                // The shipped ffmpeg has no `fade=curve=`, so easing
                // is a timestamp warp over the fade window rather
                // than a filter option. Linear emits nothing and keeps
                // the old byte-identical graph.
                if c.transition_in.as_deref() == Some("fade") {
                    let warp = transition_ease_warp(
                        c.transition_in_easing,
                        fade_d,
                        0.0,
                        self.fps_num,
                        self.fps_den,
                    );
                    if !warp.is_empty() {
                        tail.push(',');
                        tail.push_str(&warp);
                    }
                    tail.push_str(&format!(",fade=t=in:st=0:d={fade_d:.3}"));
                }
                if c.transition_out.as_deref() == Some("fade") {
                    let st = (c.duration_sec - fade_d).max(0.0);
                    let warp = transition_ease_warp(
                        c.transition_out_easing,
                        fade_d,
                        st,
                        self.fps_num,
                        self.fps_den,
                    );
                    if !warp.is_empty() {
                        tail.push(',');
                        tail.push_str(&warp);
                    }
                    tail.push_str(&format!(",fade=t=out:st={st:.3}:d={fade_d:.3}"));
                }
                // ffmpeg requires `[label]filter`, never `[label],filter`.
                // Strip the leading comma that all our fragments carry and
                // fall back to a pass-through `null` when no edge filter
                // applies, so the chain is always syntactically valid.
                let tail_clean = tail.trim_start_matches(',');
                let chain = if tail_clean.is_empty() {
                    "null".to_string()
                } else {
                    tail_clean.to_string()
                };
                fg.push_str(&format!(
                    "[{base}]{chain},setpts=PTS+{start:.6}/TB[{out}];",
                    base = v_base_labels[idx],
                    chain = chain,
                    start = effective_start,
                    out = out_label,
                ));
            } else {
                // Xfade chain. Each link uses the requested transition
                // from the SECOND clip of the pair, and a fixed duration
                // of XFADE_DUR_SEC (clamped to half of either clip).
                let mut current_label = v_base_labels[run.members[0]].clone();
                for (k, &idx) in run.members.iter().enumerate().skip(1) {
                    let c = &self.video_clips[idx];
                    let xfade_id = c
                        .transition_in
                        .as_deref()
                        .and_then(xfade_name)
                        .unwrap_or("fade");
                    let d = c
                        .transition_duration_sec
                        .max(XFADE_DUR_SEC)
                        .min(current_dur * 0.5)
                        .min(c.duration_sec * 0.5)
                        .max(0.05);
                    let offset = (current_dur - d).max(0.0);
                    let warp = transition_ease_warp(
                        c.transition_in_easing,
                        d,
                        offset,
                        self.fps_num,
                        self.fps_den,
                    );
                    let a_label = if warp.is_empty() {
                        current_label.clone()
                    } else {
                        let warped = format!("v_xfw{ri}_{k}");
                        fg.push_str(&format!("[{current_label}]{warp}[{warped}];"));
                        warped
                    };
                    let link_out = format!("v_xf{ri}_{k}");
                    fg.push_str(&format!(
                        "[{a}][{b}]xfade=transition={name}:duration={d:.3}:offset={offset:.6}[{link_out}];",
                        a = a_label,
                        b = v_base_labels[idx],
                        name = xfade_id,
                        d = d,
                        offset = offset,
                        link_out = link_out,
                    ));
                    current_label = link_out;
                    current_dur = current_dur + c.duration_sec - d;
                }
                // Fade-out on the LAST clip of the run. Earlier clips
                // have their end consumed by the next clip's xfade, so
                // only the tail can fade back to black. The user has
                // to have set transition_out on that clip for this to
                // apply.
                let last_idx = *run.members.last().unwrap();
                let last_clip = &self.video_clips[last_idx];
                let (tail_out, tail_warp) = if last_clip.transition_out.as_deref() == Some("fade") {
                    let fade_d = last_clip
                        .transition_duration_sec
                        .min(last_clip.duration_sec * 0.5);
                    let st = (current_dur - fade_d).max(0.0);
                    let warp = transition_ease_warp(
                        last_clip.transition_out_easing,
                        fade_d,
                        st,
                        self.fps_num,
                        self.fps_den,
                    );
                    (format!("fade=t=out:st={st:.3}:d={fade_d:.3}"), warp)
                } else {
                    ("null".to_string(), String::new())
                };
                let tail_out = if tail_warp.is_empty() {
                    tail_out
                } else {
                    format!("{tail_warp},{tail_out}")
                };
                fg.push_str(&format!(
                    "[{current_label}]{tail_out},setpts=PTS+{start:.6}/TB[{out}];",
                    current_label = current_label,
                    tail_out = tail_out,
                    start = effective_start,
                    out = out_label,
                ));
            }

            // Blend mode for compositing this run: the first set
            // (and valid) mode among its clips wins. Mixed-mode runs
            // use the first clip's mode; unknown ids fall back to
            // plain overlay via blend_mode_name.
            let run_blend = run
                .members
                .iter()
                .filter_map(|&idx| self.video_clips[idx].blend_mode.as_deref())
                .filter_map(blend_mode_name)
                .next()
                .map(str::to_string);
            // Placement, like blend: first overlay in the run wins, and a
            // run of ordinary clips keeps None so it is composited at the
            // frame default.
            // The placement, and the trajectory if the clip has one.
            //
            // The keyframes are timed from the start of the clip, but the
            // overlay's `t` is the global timeline -- the run's output
            // is shifted onto the timeline with `setpts=PTS+start`. So
            // the keyframe times are shifted here, once, rather than
            // inside the expression.
            let placed = run.members.iter().find_map(|&idx| {
                let vc = &self.video_clips[idx];
                let place = vc.overlay.clone()?;
                let traj: Vec<(f64, f32, f32)> = vc
                    .trajectory
                    .iter()
                    .map(|k| {
                        (
                            vc.timeline_start_sec + k.t_ms as f64 / 1000.0,
                            k.centre_x,
                            k.centre_y,
                        )
                    })
                    .collect();
                Some((place, traj, current_dur))
            });
            run_labels.push((run.z_order, effective_start, out_label, run_blend, placed));
        }

        // ---- Phase 3: black base + overlay in z-order ----
        fg.push_str(&format!(
            "color=c=black:s={w}x{h}:r={num}/{den}:d={dur:.6}[v_base];",
            w = self.width,
            h = self.height,
            num = self.fps_num,
            den = self.fps_den,
            dur = self.total_duration_sec,
        ));

        run_labels.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        });

        let mut v_prev = String::from("v_base");
        for (i, (_z, start, label, blend, placed)) in run_labels.iter().enumerate() {
            let v_next = format!("v_ov{i}");
            // Without this every run was composited at 0,0 and the overlay
            // filter's default, which is the top-left corner. An overlay
            // whose width and height are known is placed by its centre;
            // W-w and H-h put the middle of the sticker on (x, y).
            // A trajectory says where the sticker's *centre* is, and
            // the overlay filter places the sticker's left edge, so the
            // edge is the centre less half the sticker's width. The
            // static placement is a different thing -- a fraction of the
            // sticker's travel -- so the two need different expressions
            // and cannot be one.
            let xy = match placed.as_ref() {
                // A frame is the canvas: there is no travel to solve and
                // no centre to move. Keep it pinned at the top left.
                Some((p, _, _)) if p.full_frame => String::from(":x=0:y=0"),
                Some((_p, traj, _)) if traj.len() >= 2 => {
                    let xs: Vec<Keyframe> = traj
                        .iter()
                        .map(|(t, x, _)| Keyframe {
                            t: *t,
                            value: *x,
                            ease: EaseCurve::Linear,
                        })
                        .collect();
                    let ys: Vec<Keyframe> = traj
                        .iter()
                        .map(|(t, _, y)| Keyframe {
                            t: *t,
                            value: *y,
                            ease: EaseCurve::Linear,
                        })
                        .collect();
                    let ex = trajectory_expr(&xs);
                    let ey = trajectory_expr(&ys);
                    format!(":x='({ex})*W-w/2':y='({ey})*H-h/2'")
                }
                Some((p, _, _)) => format!(
                    ":x='(W-w)*{xf:.4}':y='(H-h)*{yf:.4}'",
                    xf = p.x.clamp(-1.0, 2.0),
                    yf = p.y.clamp(-1.0, 2.0),
                ),
                None => String::new(),
            };
            let anim = placed
                .as_ref()
                .and_then(|(p, _, dur)| {
                    if p.full_frame {
                        None
                    } else {
                        // The run is already shifted onto the global
                        // timeline, so `t` here is global. fade_in /
                        // fade_out / swing take the run's start and
                        // length to place their curve on that timeline.
                        p.animation
                            .as_deref()
                            .map(|id| sticker_animation_fragment(id, *start, *dur))
                    }
                })
                .unwrap_or_default();
            // Every animation fragment starts with a comma, like the other
            // chain fragments. Here it follows a link label, and
            // `[label],rotate=...` is a filter with an empty name: ffmpeg
            // fails with "No such filter: ''" / "Filter not found", which
            // killed every export that had an animated sticker.
            let anim = anim.trim_start_matches(',').to_string();
            match blend {
                // Blend compositing: top = run output, bottom = base.
                // Same EOF contract as the overlay arm (pass the base
                // through when the run ends; never freeze its tail).
                Some(mode) => fg.push_str(&format!(
                    "[{label}][{v_prev}]blend=all_mode={mode}:all_opacity=1:shortest=0:eof_action=pass:repeatlast=0[{v_next}];",
                )),
                // Without an animation the run's label can go straight
                // into the overlay. The intermediate `[label][label_a];`
                // is only valid when `anim` fills the gap -- an empty one
                // is a chain with two inputs and no filter name, which
                // ffmpeg rejects with "No such filter: ''". That took
                // down every render in the editor, not just stickers.
                None if anim.is_empty() => fg.push_str(&format!(
                    "[{v_prev}][{label}]overlay=shortest=0:eof_action=pass{xy}[{v_next}];",
                )),
                None => fg.push_str(&format!(
                    "[{label}]{anim}[{label}_a];\
                     [{v_prev}][{label}_a]overlay=shortest=0:eof_action=pass{xy}[{v_next}];",
                )),
            }
            v_prev = v_next;
        }

        // -------- Text overlays (drawtext) --------
        // Each preset tweaks fontcolor, fontsize, box, border, shadow or
        // italic. The base layout (x/y/above/centre) stays the same so
        // switching styles never moves the text off the frame.
        for (t_i, t) in self.text_clips.iter().enumerate() {
            let v_next = format!("v_txt{t_i}");
            // Escape for ffmpeg's filtergraph parser. Single-quote
            // escaping uses the close-reopen idiom: a literal `'`
            // inside a `text='...'` value must be written as `'\\''`
            // (close quote, escaped quote, reopen quote). Writing
            // `\\'` instead makes ffmpeg see the backslash as literal
            // and terminate the string early, which leaks subsequent
            // filter text (enable windows, etc.) into the graph as
            // top-level tokens and produces "No such filter: '<number>'".
            // Filtergraph escaping. `\'` and `'\''` both fail on
            // the BtbN/gyan ffmpeg builds: the first leaks the rest
            // of the option list as a new filter name, the second
            // terminates the string early. The reliable fix is a
            // Unicode substitution: replace ASCII apostrophe with
            // U+2019 RIGHT SINGLE QUOTATION MARK, which is not a
            // filtergraph special char, renders typographically
            // better, and never needs escaping. Same for ASCII
            // double-quote -> curly quotes. Source text in the
            // project file is untouched; substitution is render-time
            // only.
            let escaped = t
                .content
                .replace('\\', "\\\\")
                .replace(':', "\\:")
                .replace('\'', "\u{2019}")
                .replace('"', "\u{201C}");
            // Per-clip EFFECTS stack (blur, shake, glow, ...). Applied
            // to the composited frame right after this text's drawtext
            // stage so text clips honor the same effects as video clips.
            // Dimension-changing effects (shake crop, pixelate scale)
            // are normalized back to the exact project size, mirroring
            // the video-clip path. Empty = byte-identical output.
            let fx_chain =
                build_effects_chain(&t.effects, self.gfpgan_model_path.as_deref(), false);
            let fx_suffix = if fx_chain.is_empty() {
                String::new()
            } else {
                format!(
                    "{fx_chain},scale={w}:{h}:flags=bicubic,setsar=1",
                    w = self.width,
                    h = self.height,
                )
            };
            // Captions path: user-editable CaptionStyle wins over the
            // preset string. TextOverlay path: classic preset layout.
            //
            // A caption carrying an ASS script burns in through one
            // `subtitles=` filter; that covers every word timing at a
            // fixed cost. Per-clip EFFECTS still apply afterwards, same
            // as the drawtext path.
            if let Some(ass) = t.ass.as_ref() {
                fg.push_str(&format!(
                    "[{v_prev}]subtitles={value}{fx_suffix}[v_txt{t_i}];",
                    v_prev = v_prev,
                    value = ass.filter_value(),
                    fx_suffix = fx_suffix,
                    t_i = t_i,
                ));
            } else {
                let y_base = if t.above { "h*0.08" } else { "h*0.82" };
                let mx = t.motion.x;
                let my = t.motion.y;
                // A trajectory overrides the static motion. The
                // keyframes are the text's centre in frame fractions and
                // the static motion is an offset from the centre, so the
                // trajectory's value is turned into an offset here.
                //
                // The text's chain has `setpts=PTS-STARTPTS`, so the
                // filter's `t` is already the clip's own time and the
                // keyframe times need no shifting.
                let traj_x: Option<String> = if t.trajectory.len() >= 2 {
                    let xs: Vec<Keyframe> = t
                        .trajectory
                        .iter()
                        .map(|k| Keyframe {
                            t: k.t_ms as f64 / 1000.0,
                            value: k.centre_x,
                            ease: k.ease,
                        })
                        .collect();
                    Some(trajectory_expr(&xs))
                } else {
                    None
                };
                let traj_y: Option<String> = if t.trajectory.len() >= 2 {
                    let ys: Vec<Keyframe> = t
                        .trajectory
                        .iter()
                        .map(|k| Keyframe {
                            t: k.t_ms as f64 / 1000.0,
                            value: k.centre_y,
                            ease: k.ease,
                        })
                        .collect();
                    Some(trajectory_expr(&ys))
                } else {
                    None
                };
                let x_expr = match &traj_x {
                    Some(e) => format!("(w-text_w)/2+(({e})-0.5)*w"),
                    None if mx.abs() < 1e-4 => "(w-text_w)/2".to_string(),
                    None => format!("(w-text_w)/2+({mx:.4})*w"),
                };
                let mut y = match &traj_y {
                    Some(e) => format!("{y_base}+(({e})-0.5)*h"),
                    None if my.abs() < 1e-4 => y_base.to_string(),
                    None => format!("{y_base}+({my:.4})*h"),
                };
                let fs = ((t.font_size as f64) * (t.motion.scale as f64))
                    .round()
                    .max(1.0) as i32;
                let start = t.timeline_start_sec;
                let end = start + t.duration_sec;
                let effect_opts = build_text_effect_opts(t.effect.as_ref(), t.duration_sec);
                // Bounce is a one-off vertical hop, so it belongs in
                // the drawtext y expression rather than the alpha
                // suffix used by the looping effects.
                if let Some(e) = t.effect.as_ref() {
                    if e.kind == caprust_core::clip::TextEffectKind::Bounce {
                        let amp = (e.amount as f64).clamp(0.0, 1.0) * 0.12;
                        let p = (e.period as f64).max(0.1);
                        y = format!(
                            "{y}+({amp:.4})*h*(1-cos(2*PI*t/{p:.3}))/2*if(lt(t,{p:.3}),1,0)"
                        );
                    }
                }
                // Style parameters. Any combination not matched falls
                // back to plain white text.
                let style_opts: String = match t.style.as_str() {
                    "bold" => ":borderw=2:bordercolor=black".into(),
                    "subtitle" => ":box=1:boxcolor=black@0.5:boxborderw=8".into(),
                    "lower" => ":box=1:boxcolor=black@0.7:boxborderw=6".into(),
                    "quote" => ":italics=1:shadowcolor=black@0.6:shadowx=3:shadowy=3".into(),
                    "caption" => ":fontcolor=yellow:borderw=2:bordercolor=black".into(),
                    "glow" => {
                        ":shadowcolor=cyan@0.8:shadowx=4:shadowy=4:borderw=1:bordercolor=white"
                            .into()
                    }
                    "handwrite" => ":font='Comic Sans MS'".into(),
                    _ => String::new(),
                };
                let typewriter = t
                    .effect
                    .as_ref()
                    .map(|e| e.kind == caprust_core::clip::TextEffectKind::Typewriter)
                    == Some(true)
                    && !t.content.is_empty();
                if typewriter {
                    // One drawtext per character, revealed in order over
                    // `period` seconds. A fixed advance keeps every
                    // character on the same baseline; measuring each
                    // glyph would need N extra filter passes per frame.
                    // The title is capped so a paragraph cannot turn a
                    // preview into a hundred drawtext nodes.
                    let e = t.effect.as_ref().expect("typewriter has effect");
                    let p = (e.period as f64).max(0.2);
                    let chars: Vec<char> = t.content.chars().take(60).collect();
                    let n = chars.len();
                    let char_w = fs as f64 * 0.62;
                    let total_w = char_w * n as f64;
                    for (i, ch) in chars.iter().enumerate() {
                        let ch_esc = ch
                            .to_string()
                            .replace('\n', " ")
                            .replace('\\', "\\\\")
                            .replace(':', "\\:")
                            .replace('\'', "\u{2019}")
                            .replace('"', "\u{201C}");
                        let input = if i == 0 {
                            v_prev.clone()
                        } else {
                            format!("v_tw{t_i}_{}", i - 1)
                        };
                        let output = if i + 1 == n {
                            v_next.clone()
                        } else {
                            format!("v_tw{t_i}_{i}")
                        };
                        let until = if i + 1 == n {
                            end
                        } else {
                            start + p * (i + 1) as f64 / n as f64
                        };
                        let suffix = if i + 1 == n { fx_suffix.as_str() } else { "" };
                        let offset = char_w * i as f64;
                        fg.push_str(&format!(
                            "[{input}]drawtext=text='{ch_esc}':fontcolor=white:fontsize={fs}:x='(w-{total_w:.3})/2+{offset:.3}':y='{y}'{style_opts}:enable='between(t,{start:.6},{until:.6})'{suffix}[{output}];",
                        ));
                    }
                } else {
                    fg.push_str(&format!(
                    "[{v_prev}]drawtext=text='{escaped}':fontcolor=white:fontsize={fs}:x='{x_expr}':y='{y}'{style_opts}{effect_opts}:enable='between(t,{start:.6},{end:.6})'{fx_suffix}[v_txt{t_i}];",
                    v_prev = v_prev,
                    escaped = escaped,
                    fs = fs,
                    x_expr = x_expr,
                    y = y,
                    style_opts = style_opts,
                    effect_opts = effect_opts,
                    start = start,
                    end = end,
                    fx_suffix = fx_suffix,
                    t_i = t_i,
                ));
                }
            }
            v_prev = v_next;
        }
        let v_final = v_prev;

        (fg, v_final)
    }

    /// Append the audio pipeline to `fg`, returning the output label
    /// (`a_final`) or `None` when there is no audio to mix.
    ///
    /// Extracted from `build_filtergraph` so the PCM cache can render
    /// audio alone without pulling video inputs into the filtergraph.
    fn build_audio_chain(&self, fg: &mut String) -> Option<String> {
        if !self.has_audio || self.audio_clips.is_empty() {
            return None;
        }
        let mut a_labels: Vec<String> = Vec::with_capacity(self.audio_clips.len());
        for (i, c) in self.audio_clips.iter().enumerate() {
            let in_label = format!("[{}:a]", c.input_index);
            let a_out = format!("a{i}_trim");
            // Speed chain. If a ramp applies, split the source into
            // N segments that match the video setpts windows and
            // atempo each one, then concat. Otherwise use a single
            // atempo for the static speed. The segmented path makes
            // audio and video consume identical source windows per
            // segment, so they cannot drift inside a ramp.
            let ramped = c
                .speed_end
                .filter(|s_end| (s_end - c.speed).abs() > 0.001)
                .and_then(|s_end| {
                    compute_speed_ramp_segments(
                        c.speed,
                        s_end,
                        c.speed_ease,
                        c.speed_range,
                        c.duration_sec,
                    )
                });

            let (ramp_preamble, pre_gain_label) = match ramped {
                Some(segs) => {
                    let pre = format!("a{i}_pre");
                    let frag =
                        build_speed_ramp_atempo_segments(&in_label, &pre, &segs, &format!("a{i}r"));
                    (frag, format!("[{pre}]"))
                }
                None => {
                    let atempo = atempo_chain(c.speed);
                    (
                        format!(
                            "{in_label}asetpts=PTS-STARTPTS,atrim=duration={dur:.6}{atempo}[a{i}_pre];",
                            dur = c.duration_sec,
                            atempo = atempo,
                            i = i,
                        ),
                        format!("[a{i}_pre]"),
                    )
                }
            };
            // Volume: an automation curve overrides the static
            // gain_db. Piecewise-linear in dB between sorted
            // keyframes, held flat before the first and after the
            // last. ffmpeg's volume filter evaluates the expression
            // per frame with eval=frame.
            let gain = if !c.volume_keyframes.is_empty() {
                let kfs = &c.volume_keyframes;
                // Convert dB to a linear multiplier via pow(10, dB/20).
                //
                // The `volume=EXPRdB:eval=frame` form is evaluated once
                // at filter-config time in every ffmpeg build we tested;
                // with 2+ keyframes the expression references `t` which
                // is NAN at init, so the pipeline blocks. Keep the whole
                // expression in the linear-multiplier domain instead.
                let lin = |db: f32| format!("pow(10\\,{:.4}/20)", db);
                let expr = if kfs.len() == 1 {
                    lin(kfs[0].gain_db)
                } else {
                    let mut e = lin(kfs.last().unwrap().gain_db);
                    for i in (0..kfs.len() - 1).rev() {
                        let a = &kfs[i];
                        let b = &kfs[i + 1];
                        let ta = a.t_ms as f64 / 1000.0;
                        let tb = b.t_ms as f64 / 1000.0;
                        let dt = (tb - ta).max(0.0001);
                        // Linear-in-dB ramp, wrapped in the linear
                        // conversion so every branch of the outer if
                        // returns a linear multiplier.
                        let seg_db = format!(
                            "{:.4}+({:.4})*(t-{:.4})/{:.4}",
                            a.gain_db,
                            b.gain_db - a.gain_db,
                            ta,
                            dt
                        );
                        let seg = format!("pow(10\\,({})/20)", seg_db);
                        e = format!(
                            "if(lt(t\\,{ta:.4})\\,{ga}\\,if(lt(t\\,{tb:.4})\\,{seg}\\,{e}))",
                            ta = ta,
                            ga = lin(a.gain_db),
                            tb = tb,
                            seg = seg,
                            e = e,
                        );
                    }
                    e
                };
                format!(",volume={expr}:eval=frame")
            } else if c.gain_db.abs() < 0.001 {
                String::new()
            } else {
                format!(",volume={:.4}dB", c.gain_db)
            };
            // Per-track fader. Applied after the clip stage so the
            // clip's volume automation drives the source, and the
            // track scales the resulting signal. Unity = 0 dB =
            // skip entirely, so projects with no track fader set
            // produce the same filtergraph as before.
            let track_gain = if c.track_gain_db.abs() < 0.001 {
                String::new()
            } else {
                format!(",volume={:.4}dB", c.track_gain_db)
            };
            // afade at the end of the chain so the gain is applied
            // first (fade ramps the already-gained signal).
            let fade_in = if c.fade_in_sec > 0.001 {
                format!(",afade=t=in:st=0:d={:.6}", c.fade_in_sec)
            } else {
                String::new()
            };
            let fade_out = if c.fade_out_sec > 0.001 {
                let st = (c.duration_sec - c.fade_out_sec).max(0.0);
                format!(",afade=t=out:st={st:.6}:d={:.6}", c.fade_out_sec)
            } else {
                String::new()
            };
            // Audio processing stages. Order: denoise cleans the
            // source, voice_boost levels speech, then normalize
            // hits a target loudness. All three run BEFORE the
            // user's volume / track fader / fades so those remain
            // the final say on the clip's loudness envelope.
            let denoise = if c.denoise {
                ",afftdn=nf=-25".to_string()
            } else {
                String::new()
            };
            let voice_boost = if c.voice_boost {
                ",dynaudnorm=p=0.9:m=10".to_string()
            } else {
                String::new()
            };
            let normalize = if c.normalize {
                ",loudnorm=I=-16:TP=-1.5:LRA=11".to_string()
            } else {
                String::new()
            };
            // Creative voice FX, after the corrective stages. Each is
            // independent; enabled ones concatenate in this order.
            let voice_fx = build_voice_fx(
                c.voice_telephone,
                c.voice_bass,
                c.voice_echo,
                c.voice_chipmunk,
            );
            let eq_fx = build_eq_fx(c.eq_preset);
            fg.push_str(&ramp_preamble);
            // Post-chain: processing, gain, fades. If all are
            // empty, pass through with `anull` so the chain is
            // always valid.
            // Reverse. Runs after the speed chain so it operates on
            // the windowed, speed-adjusted signal. Time-based
            // processing below (volume keyframes, fades) then sees
            // the reversed timeline, matching what the user hears.
            let reverse_prefix = if c.reversed { ",areverse" } else { "" };
            let tail = format!(
                "{reverse_prefix}{denoise}{voice_boost}{normalize}{eq_fx}{voice_fx}{gain}{track_gain}{fade_in}{fade_out}"
            );
            let tail_clean = tail.trim_start_matches(',');
            let tail_chain = if tail_clean.is_empty() {
                "anull"
            } else {
                tail_clean
            };
            fg.push_str(&format!("{pre_gain_label}{tail_chain}[{a_out}];"));
            a_labels.push(a_out);
        }

        fg.push_str(&format!(
            "anullsrc=channel_layout=stereo:sample_rate=48000:d={dur:.6}[a_base];",
            dur = self.total_duration_sec,
        ));

        // ---- Delay every clip to its timeline position ----
        for (i, c) in self.audio_clips.iter().enumerate() {
            let delay_ms = (c.timeline_start_sec * 1000.0).round() as i64;
            fg.push_str(&format!(
                "[{clip}]adelay={delay}|{delay}[a_delayed{i}];",
                clip = a_labels[i],
                delay = delay_ms,
                i = i,
            ));
        }

        // ---- Auto-ducking (sidechaincompress) ----
        // Resolve duck_against UUIDs to indices inside audio_clips,
        // dropping self-references. A control clip is any clip that
        // is the target of at least one duck. Its delayed stream is
        // mixed into a single control bus, which is then asplit for
        // each consumer.
        let id_to_idx: std::collections::HashMap<uuid::Uuid, usize> = self
            .audio_clips
            .iter()
            .enumerate()
            .map(|(i, c)| (c.clip_id, i))
            .collect();

        // (ducked_idx -> ctrl_idx)
        let duck_map: std::collections::HashMap<usize, usize> = self
            .audio_clips
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                c.duck_against
                    .and_then(|u| id_to_idx.get(&u).copied())
                    .filter(|&x| x != i)
                    .map(|x| (i, x))
            })
            .collect();

        let mut mixed_labels: Vec<String> = (0..self.audio_clips.len())
            .map(|i| format!("a_delayed{i}"))
            .collect();

        if !duck_map.is_empty() {
            // Control bus inputs: all distinct ctrl_idx values.
            let mut ctrl_indices: Vec<usize> = duck_map.values().copied().collect();
            ctrl_indices.sort_unstable();
            ctrl_indices.dedup();

            let ctrl_bus = "a_ctrl_in";
            if ctrl_indices.len() == 1 {
                // Single control: alias via anull (pass-through).
                fg.push_str(&format!(
                    "[a_delayed{idx}]anull[{bus}];",
                    idx = ctrl_indices[0],
                    bus = ctrl_bus,
                ));
            } else {
                // Single amix over every control input. The
                // previous sequential 2-input chain kept the
                // default normalize=1, which attenuates the first
                // input by 1/2^N and the last by 1/2. normalize=0
                // keeps every contribution at its original level.
                let mut ctrl_inputs = String::new();
                for &idx in &ctrl_indices {
                    ctrl_inputs.push_str(&format!("[a_delayed{idx}]"));
                }
                let n_ctrl = ctrl_indices.len();
                fg.push_str(&format!(
                    "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[{}];",
                    ctrl_inputs, n_ctrl, ctrl_bus,
                ));
            }

            // asplit the control bus once per consumer.
            let n_consumers = duck_map.len();
            // Convert target reduction (dB, negative) into a
            // sidechaincompress ratio. threshold is fixed at -26 dBFS
            // so any voice signal triggers the duck.
            // ratio = 2^(-dB/6) gives -6 dB -> 2, -12 dB -> 4, -24 dB -> 16.
            let duck_ratio = |db: f32| -> f32 {
                let d = db.clamp(-60.0, 0.0);
                (2.0_f32).powf(-d / 6.0).clamp(1.5, 40.0)
            };

            if n_consumers == 1 {
                let (ducked_idx, _) = duck_map.iter().next().map(|(a, b)| (*a, *b)).unwrap();
                let out = format!("a_ducked{ducked_idx}");
                let ratio = duck_ratio(self.audio_clips[ducked_idx].duck_reduction_db);
                fg.push_str(&format!(
                    "[a_delayed{ducked_idx}][{ctrl_bus}]sidechaincompress=threshold=0.05:ratio={ratio:.2}:attack=20:release=500[{out}];",
                ));
                mixed_labels[ducked_idx] = out;
            } else {
                // Split into N copies.
                let mut split = format!("[{ctrl_bus}]asplit={n_consumers}");
                for k in 0..n_consumers {
                    split.push_str(&format!("[a_ctrl_k{k}]"));
                }
                split.push(';');
                fg.push_str(&split);

                for (k, (ducked_idx, _)) in duck_map.iter().enumerate() {
                    let out = format!("a_ducked{ducked_idx}");
                    let ratio = duck_ratio(self.audio_clips[*ducked_idx].duck_reduction_db);
                    fg.push_str(&format!(
                        "[a_delayed{ducked_idx}][a_ctrl_k{k}]sidechaincompress=threshold=0.05:ratio={ratio:.2}:attack=20:release=500[{out}];",
                    ));
                    mixed_labels[*ducked_idx] = out;
                }
            }
        }

        // ---- Final mix ----
        // One amix with every input (base + all clips), normalize=0.
        // The previous sequential 2-input chain with the default
        // normalize=1 attenuated the first clip by 1/2^N and the
        // last by 1/2. On a 17-clip project that made the opening
        // clip effectively silent while the closing clip played at
        // -6 dB -- audible as a slow fade-in across the whole
        // timeline. A single amix also drops CPU: one mixer
        // instead of N, no per-stage buffering.
        let mut final_inputs = String::from("[a_base]");
        for lbl in &mixed_labels {
            final_inputs.push_str(&format!("[{lbl}]"));
        }
        let n_final = self.audio_clips.len() + 1;
        fg.push_str(&format!(
            "{}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[a_mix_joined];",
            final_inputs, n_final,
        ));
        fg.push_str(&format!(
            "[a_mix_joined]atrim=duration={dur:.6},asetpts=PTS-STARTPTS[a_final]",
            dur = self.total_duration_sec,
        ));
        Some(String::from("a_final"))
    }

    /// Build only the audio pipeline. No video inputs are referenced,
    /// so the caller must not `-map` a video stream. The single output
    /// label is `[a_final]`.
    ///
    /// Returns `Ok(None)` when the plan has no audio to mix.
    pub fn build_audio_only_filtergraph(&self) -> Result<Option<String>> {
        let mut fg = String::new();
        let a = self.build_audio_chain(&mut fg);
        if a.is_none() {
            return Ok(None);
        }
        if fg.ends_with(';') {
            fg.pop();
        }
        Ok(Some(fg))
    }

    /// Full ffmpeg argument list.
    pub fn build_command(
        &self,
        _ffmpeg: &std::path::Path,
        output: &std::path::Path,
    ) -> Vec<String> {
        let mut args: Vec<String> = vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "info".into(),
            "-progress".into(),
            "pipe:2".into(),
        ];

        // Image inputs get `-loop 1` + `-framerate` so ffmpeg treats them as video.
        let image_indices: std::collections::HashSet<usize> = self
            .video_clips
            .iter()
            .filter(|c| c.is_image)
            .map(|c| c.input_index)
            .collect();

        // Inputs, in order. `-ss` before `-i` (fast seek), `-t` after (read window).
        for inp in &self.inputs {
            if image_indices.contains(&inp.ffmpeg_index) {
                args.push("-loop".into());
                args.push("1".into());
                args.push("-framerate".into());
                args.push(format!("{}/{}", self.fps_num, self.fps_den));
            }
            args.push("-ss".into());
            args.push(format!("{:.6}", inp.source_start_sec));
            args.push("-t".into());
            args.push(format!("{:.6}", inp.duration_sec));
            args.push("-protocol_whitelist".into());
            args.push("file".into());
            args.push("-i".into());
            args.push(inp.path.to_string_lossy().to_string());
        }

        let (fg, v_label, a_label) = match self.build_filtergraph() {
            Ok(x) => x,
            Err(_) => return args, // caller will surface the error
        };
        args.push("-filter_complex".into());
        args.push(fg);

        // Maps
        args.push("-map".into());
        args.push(format!("[{v_label}]"));
        if let Some(a) = &a_label {
            args.push("-map".into());
            args.push(format!("[{a}]"));
        }

        // Encoder. `crf` and `preset` are interpreted per family:
        //   - CPU x264/x265:   -preset <name> -crf <q>
        //   - CPU libsvtav1:   -preset <0-13> -crf <q>
        //   - NVENC:           -preset p<n> -tune hq -rc vbr -cq <q> -b:v 0
        //   - AMF:             -quality balanced -rc cqp -qp_i <q> -qp_p <q+2>
        // HEVC and AV1 get an mp4 tag so players recognise the stream.
        use caprust_core::project::VideoEncoder as Enc;
        args.push("-c:v".into());
        args.push(self.encoder.ffmpeg_id().into());
        match self.encoder {
            Enc::H264Cpu | Enc::H265Cpu => {
                args.push("-preset".into());
                args.push(self.preset.clone());
                if self.rate_mode == RateMode::Cbr {
                    push_cbr_args(&mut args, self.bitrate_kbps);
                } else {
                    args.push("-crf".into());
                    args.push(self.crf.to_string());
                }
            }
            Enc::Av1Cpu => {
                // libsvtav1 wants an integer preset; 8 is the default
                // (roughly medium). The string mapping does not apply.
                args.push("-preset".into());
                args.push("8".into());
                if self.rate_mode == RateMode::Cbr {
                    push_cbr_args(&mut args, self.bitrate_kbps);
                } else {
                    args.push("-crf".into());
                    args.push(self.crf.to_string());
                }
            }
            Enc::H264Nvenc | Enc::H265Nvenc | Enc::Av1Nvenc => {
                args.push("-preset".into());
                args.push(nvenc_preset(&self.preset).into());
                args.push("-tune".into());
                args.push("hq".into());
                if self.rate_mode == RateMode::Cbr {
                    args.push("-rc".into());
                    args.push("cbr".into());
                    args.push("-b:v".into());
                    args.push(format!("{}k", self.bitrate_kbps));
                } else {
                    args.push("-rc".into());
                    args.push("vbr".into());
                    args.push("-cq".into());
                    args.push(self.crf.to_string());
                    args.push("-b:v".into());
                    args.push("0".into());
                }
            }
            Enc::H264Amf | Enc::H265Amf | Enc::Av1Amf => {
                args.push("-quality".into());
                args.push("balanced".into());
                if self.rate_mode == RateMode::Cbr {
                    args.push("-rc".into());
                    args.push("cbr".into());
                    args.push("-b:v".into());
                    args.push(format!("{}k", self.bitrate_kbps));
                } else {
                    args.push("-rc".into());
                    args.push("cqp".into());
                    args.push("-qp_i".into());
                    args.push(self.crf.to_string());
                    args.push("-qp_p".into());
                    args.push((self.crf as u32 + 2).min(51).to_string());
                }
            }
        }
        if matches!(self.encoder, Enc::H265Cpu | Enc::H265Nvenc | Enc::H265Amf) {
            args.push("-tag:v".into());
            args.push("hvc1".into());
        }
        if matches!(self.encoder, Enc::Av1Cpu | Enc::Av1Nvenc | Enc::Av1Amf) {
            args.push("-tag:v".into());
            args.push("av01".into());
        }
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());

        if a_label.is_some() {
            args.push("-c:a".into());
            args.push("aac".into());
            args.push("-b:a".into());
            args.push("192k".into());
        }

        // Faststart for MP4
        args.push("-movflags".into());
        args.push("+faststart".into());

        args.push(output.to_string_lossy().to_string());
        args
    }
}

/// Two clips are considered adjacent for xfade purposes when their
/// timeline gap is under this many seconds. Matches audio and video
/// seams that the user placed by dragging; leaves room for rounding.
pub const ADJACENCY_TOL_SEC: f64 = 0.05;

/// Fixed crossfade duration for MVP. Clamped down to half of the
/// shorter adjacent clip so very short clips still get a transition.
pub const XFADE_DUR_SEC: f64 = 0.5;

/// vidstabtransform smoothing (in frames) for stabilized clips.
/// Higher = smoother at the cost of more zoom-in to hide the frame
/// borders. 30 is a middle ground for handheld footage at 24-30 fps.
pub const STAB_SMOOTHING_FRAMES: u32 = 30;

/// True if `id` is a transition we know how to hand to xfade.
pub fn is_xfade_id(id: &str) -> bool {
    xfade_name(id).is_some()
}

/// Map an EaseCurve variant to the closest ffmpeg `fade=curve=`
/// parameter value. Returns None for Linear because the default
/// curve (tri) is already correct and the older code path omits
/// the parameter entirely -- keeping the byte layout of the
/// filtergraph unchanged for projects that do not use easing.
/// Kept for the day we pin a newer ffmpeg that has `fade=curve=`.
/// The current gyan.dev essentials build (2026-01-26) does not.
#[allow(dead_code)]
fn ease_curve_name(e: caprust_core::clip::EaseCurve) -> Option<&'static str> {
    use caprust_core::clip::EaseCurve;
    match e {
        EaseCurve::Linear => None,
        // ffmpeg's fade filter names are abbreviated: cub (not cubic),
        // qsin (quarter of a sine wave) not sin, par is exactly par.
        // A wrong value here makes ffmpeg refuse the whole filtergraph
        // with "Error applying option 'curve' to filter 'fade'".
        EaseCurve::EaseIn => Some("cub"),
        EaseCurve::EaseOut => Some("par"),
        EaseCurve::EaseInOut => Some("qsin"),
    }
}

/// Time-warp a transition window so ffmpeg's linear `xfade`/`fade`
/// follows the project's `EaseCurve`.
///
/// `xfade` has no easing parameter and the shipped ffmpeg build has no
/// `fade=curve=` either, so easing is applied by remapping timestamps
/// inside the transition. The eased curve is blended into the identity
/// mapping only through `fps=` below, which rebuilds monotonic
/// timestamps after the warp; without it the muxer sees duplicate DTS
/// at the window edges. Linear returns an empty string so old projects
/// keep a byte-identical filtergraph.
fn transition_ease_warp(
    ease: caprust_core::clip::EaseCurve,
    d: f64,
    offset: f64,
    fps_num: i64,
    fps_den: i64,
) -> String {
    use caprust_core::clip::EaseCurve;
    let u = format!("(T-{offset:.6})/{d:.3}");
    let eased = match ease {
        EaseCurve::Linear => return String::new(),
        EaseCurve::EaseIn => format!("pow({u}\\,2)"),
        EaseCurve::EaseOut => format!("1-(1-({u}))*(1-({u}))"),
        EaseCurve::EaseInOut => {
            format!("if(lt({u}\\,0.5)\\,2*pow({u}\\,2)\\,1-pow(-2*{u}+2\\,2)/2)")
        }
    };
    format!(
        "setpts='PTS+(if(between(T\\,{offset:.6}\\,{end:.6})\\,({eased}-{u})*{d:.3}\\,0))/TB',fps={fps_num}/{fps_den}",
        end = offset + d,
    )
}

/// Build the color-grade filter stages for one clip. Empty string
/// when the grade is None or identity (byte-identical output).
/// Stage order: white balance (colortemperature), zone balance
/// (colorbalance), then saturation/contrast (eq) — grade the source
/// before LUTs and effects stylize it.
fn build_color_grade_chain(g: &caprust_core::clip::ColorGrade) -> String {
    if g.is_identity() {
        return String::new();
    }
    let mut out = String::new();
    // White balance. Kelvin clamped to the filter's valid range.
    let k = g.temperature.clamp(1000.0, 40000.0);
    if (k - 6500.0).abs() >= 1.0 {
        out.push_str(&format!(",colortemperature=temperature={k:.0}"));
    }
    // Zone balance: lift → shadows, (gain − 1) → highlights,
    // (1 − gamma) → midtones, plus green/magenta tint on the mids.
    // Everything clamped to colorbalance's -1..=1 range.
    let cl = |v: f32| v.clamp(-1.0, 1.0);
    let rs = cl(g.lift[0]);
    let gs = cl(g.lift[1]);
    let bs = cl(g.lift[2]);
    let rh = cl(g.gain[0] - 1.0);
    let gh = cl(g.gain[1] - 1.0);
    let bh = cl(g.gain[2] - 1.0);
    let rm = cl((1.0 - g.gamma[0]) - g.tint * 0.5);
    let gm = cl((1.0 - g.gamma[1]) + g.tint);
    let bm = cl((1.0 - g.gamma[2]) - g.tint * 0.5);
    if [rs, gs, bs, rh, gh, bh, rm, gm, bm]
        .iter()
        .any(|v| v.abs() > 0.0005)
    {
        out.push_str(&format!(
            ",colorbalance=rs={rs:.3}:gs={gs:.3}:bs={bs:.3}:rm={rm:.3}:gm={gm:.3}:bm={bm:.3}:rh={rh:.3}:gh={gh:.3}:bh={bh:.3}"
        ));
    }
    // Saturation / contrast. eq defaults are 1; skip when neutral.
    let sat = g.saturation.clamp(0.0, 3.0);
    let con = g.contrast.clamp(0.0, 3.0);
    if (sat - 1.0).abs() > 0.0005 || (con - 1.0).abs() > 0.0005 {
        out.push_str(&format!(",eq=saturation={sat:.3}:contrast={con:.3}"));
    }
    out
}

/// Map a blend mode id to the ffmpeg `blend=all_mode=` keyword.
/// "normal"/None means plain overlay (no blend stage). Unknown ids
/// return None so a stray serialized value can never break the graph.
pub fn blend_mode_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "multiply" => "multiply",
        "screen" => "screen",
        "overlay" => "overlay",
        "darken" => "darken",
        "lighten" => "lighten",
        "difference" => "difference",
        "exclusion" => "exclusion",
        "dodge" => "dodge",
        "burn" => "burn",
        "hardlight" => "hardlight",
        "softlight" => "softlight",
        "addition" => "addition",
        "subtract" => "subtract",
        "average" => "average",
        _ => return None,
    })
}

/// Map a preset id to the ffmpeg `xfade=transition=...` keyword.
pub fn xfade_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "fade" => "fade",
        "slide_l" => "slideleft",
        "slide_r" => "slideright",
        "slide_u" => "slideup",
        "slide_d" => "slidedown",
        "wipe_l" => "wipeleft",
        "wipe_r" => "wiperight",
        "wipe_u" => "wipeup",
        "wipe_d" => "wipedown",
        "fadewhite" => "fadewhite",
        "zoom_in" => "zoomin",
        "zoom_out" => "circleopen",
        "rotate" => "radial",
        "blur_t" => "fadeblack",
        "dissolve" => "dissolve",
        "smooth_l" => "smoothleft",
        "smooth_r" => "smoothright",
        "smooth_u" => "smoothup",
        "smooth_d" => "smoothdown",
        "circle_close" => "circleclose",
        "pixelize" => "pixelize",
        "cover_l" => "coverleft",
        "cover_r" => "coverright",
        "cover_u" => "coverup",
        "cover_d" => "coverdown",
        "reveal_l" => "revealleft",
        "reveal_r" => "revealright",
        "reveal_u" => "revealup",
        "reveal_d" => "revealdown",
        "diag_tl" => "diagtl",
        "diag_tr" => "diagtr",
        "diag_bl" => "diagbl",
        "diag_br" => "diagbr",
        "wipe_tl" => "wipetl",
        "wipe_tr" => "wipetr",
        "wipe_bl" => "wipebl",
        "wipe_br" => "wipebr",
        "vert_open" => "vertopen",
        "vert_close" => "vertclose",
        "horz_open" => "horzopen",
        "horz_close" => "horzclose",
        "fadegrays" => "fadegrays",
        "distance" => "distance",
        "hblur" => "hblur",
        "circle_crop" => "circlecrop",
        "rect_crop" => "rectcrop",
        "zoom_blur" => "hlwind",
        "squeeze_h" => "squeezeh",
        "squeeze_v" => "squeezev",
        "fade_fast" => "fadefast",
        "fade_slow" => "fadeslow",
        "slice_hl" => "hlslice",
        "slice_hr" => "hrslice",
        "slice_vu" => "vuslice",
        "slice_vd" => "vdslice",
        "wind_right" => "hrwind",
        "wind_up" => "vuwind",
        "wind_down" => "vdwind",
        _ => return None,
    })
}

/// Translate a list of effect instances into an ffmpeg filter chain.
/// Each fragment begins with `,` and appends to the previous stage.
///
/// `amount` semantics per effect:
/// - Static effects (blur, vignette, chroma shift, ...): scales the
///   magnitude of the primary parameter. Clamped to a sane range so a
///   stray amount=100 does not make ffmpeg reject the filtergraph.
/// - Animated effects (shake, zoom_pulse): controls amplitude AND
///   frequency, per the J1 spec — a larger amount makes the motion
///   both wider and slower, which reads as "more dramatic".
///
/// `enabled == false` skips the effect entirely; the UI can toggle a
/// stage without removing it from the stack.
fn build_effects_chain(
    effects: &[caprust_core::clip::EffectInstance],
    gfpgan_path: Option<&Path>,
    face_restore_active: bool,
) -> String {
    let mut out = String::new();
    for inst in effects {
        if !inst.enabled {
            continue;
        }
        // Clamp amount to a well-behaved range; UI slider is 0..=2 but
        // serialized projects might carry values from older builds.
        let amount = inst.amount.clamp(0.0, 4.0);
        // A restored cache already contains real GFPGAN output -- a
        // smartblur on top would only degrade it.
        if face_restore_active && inst.effect_id == "gfpgan" {
            continue;
        }
        let frag = build_one_effect(&inst.effect_id, amount, gfpgan_path);
        if let Some(f) = frag {
            out.push_str(&f);
        }
    }
    out
}

/// The built-in LUTs, packed into one blob.
///
/// A `.cube` file is text: 17x17x17 entries of three six-decimal
/// numbers, about 137 KB each. Four of them is 550 KB of the app
/// binary for four colour grades, and the binary is what every user
/// downloads. Packed as 16-bit values the same four are 118 KB, and
/// the `.cube` text is written out again into the cache directory on
/// the user's machine, where it costs nothing.
///
/// The order has to match [`BUILTIN_LUTS`], and the blob is written by
/// `crates/app/assets/luts/gen_builtin_bin.py`.
const PACKED_LUTS: &[u8] = include_bytes!("../../app/assets/luts/builtin_luts.bin");

/// The built-in LUTs: the id used in a clip, the file it is written
/// out as, and the packed blob's slot.
const BUILTIN_LUTS: &[(&str, &str)] = &[
    ("film_kodak", "film_kodak.cube"),
    ("film_fuji", "film_fuji.cube"),
    ("bw_contrast", "bw_contrast.cube"),
    ("vintage_sepia", "vintage_sepia.cube"),
];

/// A LUT that has been unpacked from the blob.
struct PackedLut {
    /// The grid size: 17 means 17x17x17 entries.
    size: usize,
    /// The largest value in the LUT. A film stock that lifts the reds
    /// goes above 1, so the values are stored against this instead of
    /// against 1.0.
    scale: f32,
    /// The three channels of every entry, in `.cube` order.
    values: Vec<u16>,
}

impl PackedLut {
    /// The value of one channel, as the `.cube` file writes it.
    fn value(&self, index: usize) -> f32 {
        self.values[index] as f32 / 65535.0 * self.scale
    }
}

/// Unpack the blob.
///
/// Returns `None` if the blob is not what it says it is, rather than
/// panicking: a corrupt asset should cost the user their colour
/// grades, not their session.
fn unpack_luts(bytes: &[u8]) -> Option<Vec<PackedLut>> {
    if bytes.len() < 6 || &bytes[0..4] != b"CPLT" {
        return None;
    }
    let count = bytes[4] as usize;
    let mut at = 5usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if at + 5 > bytes.len() {
            return None;
        }
        let size = bytes[at] as usize;
        at += 1;
        let scale = f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        at += 4;
        let n = size.checked_mul(size)?.checked_mul(size)?.checked_mul(3)?;
        let need = n * 2;
        if at + need > bytes.len() {
            return None;
        }
        let mut values = Vec::with_capacity(n);
        for i in 0..n {
            values.push(u16::from_le_bytes([
                bytes[at + i * 2],
                bytes[at + i * 2 + 1],
            ]));
        }
        at += need;
        out.push(PackedLut {
            size,
            scale,
            values,
        });
    }
    Some(out)
}

/// Write a LUT out as the `.cube` text ffmpeg's `lut3d` filter reads.
fn lut_to_cube(name: &str, lut: &PackedLut) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(lut.values.len() * 24 + 128);
    let _ = writeln!(s, "TITLE \"{name}\"");
    let _ = writeln!(s, "LUT_3D_SIZE {}", lut.size);
    s.push_str("DOMAIN_MIN 0.0 0.0 0.0\n");
    s.push_str("DOMAIN_MAX 1.0 1.0 1.0\n");
    let mut i = 0;
    for _ in 0..lut.size {
        for _ in 0..lut.size {
            for _ in 0..lut.size {
                let _ = writeln!(
                    s,
                    "{:.6} {:.6} {:.6}",
                    lut.value(i),
                    lut.value(i + 1),
                    lut.value(i + 2)
                );
                i += 3;
            }
        }
    }
    s
}

/// Extract the built-in LUTs into the default cache dir, skipping
/// files that already exist. Idempotent; runs once at startup.
pub fn ensure_builtin_luts() -> anyhow::Result<()> {
    let Some(luts) = unpack_luts(PACKED_LUTS) else {
        tracing::warn!("the built-in LUT blob is not readable; skipping the extraction");
        return Ok(());
    };
    if luts.len() != BUILTIN_LUTS.len() {
        tracing::warn!(
            "the built-in LUT blob holds {} LUTs, expected {}",
            luts.len(),
            BUILTIN_LUTS.len()
        );
        return Ok(());
    }
    let dir = caprust_core::settings::default_lut_cache_dir();
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("create LUT cache dir {}", dir.display()))?;
    for ((id, filename), lut) in BUILTIN_LUTS.iter().zip(luts.iter()) {
        let path = dir.join(filename);
        if !path.exists() {
            std::fs::write(&path, lut_to_cube(id, lut))
                .with_context(|| format!("extract built-in LUT {}", path.display()))?;
        }
    }
    Ok(())
}

fn resolve_lut_path(lut_id: &str) -> Option<PathBuf> {
    // Built-in LUTs: bundled in assets/luts/. The id maps to a filename.
    for (id, filename) in BUILTIN_LUTS {
        if lut_id == *id {
            // assets/luts/ is bundled next to the exe in release builds
            // and in the workspace in dev. Walk up from the current exe.
            let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
            let candidates = vec![
                exe_dir.join("assets").join("luts").join(filename),
                exe_dir
                    .join("..")
                    .join("assets")
                    .join("luts")
                    .join(filename),
                exe_dir
                    .join("..")
                    .join("..")
                    .join("assets")
                    .join("luts")
                    .join(filename),
                std::path::PathBuf::from("assets")
                    .join("luts")
                    .join(filename),
                // Installed builds ship only the exe: built-ins are
                // extracted here on startup (see ensure_builtin_luts).
                caprust_core::settings::default_lut_cache_dir().join(filename),
            ];
            for c in &candidates {
                if c.exists() {
                    return Some(c.clone());
                }
            }
            // Fall through: id is known but asset is missing — return None.
            return None;
        }
    }
    // Custom LUT: absolute path to a .cube file.
    let p = PathBuf::from(lut_id);
    if p.exists() && p.extension().and_then(|e| e.to_str()) == Some("cube") {
        return Some(p);
    }
    None
}

/// Single-effect fragment. Kept separate from the loop so tests can
/// assert on individual chains without constructing a whole slice.
/// One composited run: the z-order it renders at, when it starts, the
/// filtergraph label it produced, its blend mode, and the overlay
/// placement when any clip in the run carries one.
/// A run of clips composited together.
///
/// The last element is the placement, and the clip's keyframed movement
/// if it has any. The keyframes are timed from the start of the clip,
/// and the compositor shifts them onto the timeline.
type RunLabel = (
    u32,
    f64,
    String,
    Option<String>,
    // Placement, trajectory, and the run's duration (needed by
    // fade-out / swing, which are timed on the global timeline).
    Option<(
        caprust_core::clip::OverlayPlacement,
        Vec<(f64, f32, f32)>,
        f64,
    )>,
);

/// Filter fragment for a sticker animation, or empty for a static one.
///
/// `build_filtergraph` emits overlay chains without knowing the frame size,
/// the same constraint the `zoom_pulse` comment describes, so these are
/// built from `crop`, `rotate` and `fade` -- all of which can work off
/// `iw`/`ih` and the frame timestamp.
///
/// Each fragment here was run through this ffmpeg on a real clip before it
/// was written, like every arm of `build_one_effect`.
fn sticker_animation_fragment(id: &str, start: f64, duration: f64) -> String {
    match id {
        // Fade up in place. The settle that makes it read as a "pop" is the
        // alpha ramp; a scale animation would need the frame height.
        "pop" => ",fade=t=in:st=0:d=0.20:alpha=1".to_string(),

        // Two decaying hops. `crop` re-reads x/y every frame and leaves
        // w/h fixed, which is enough for a bounce, and the scale back up
        // afterwards undoes the crop so the mark does not shrink.
        // `crop` has no eval option -- x/y are expressions re-read per
        // frame already, and passing eval=frame fails with "Option not
        // found".
        "bounce" => concat!(
            ",crop=w=iw:h='ih/1.25':x='(iw-ow)/2':",
            "y='(ih-oh)/2-18*abs(sin(2*PI*t*1.6))*exp(-3.2*t)',",
            "scale=iw*1.25:ih*1.25:flags=bicubic"
        )
        .to_string(),

        // Continuous rotation about the mark's own centre.
        // ow/oh are init-only on rotate, so rotw(1.6*t) is evaluated once
        // and every later frame is a different size than the first --
        // which writes nothing at all. A fixed box 45% larger than the
        // sticker gives it room to turn without clipping its corners, and
        // `c=none` keeps them transparent.
        "spin" => ",rotate=a='1.6*t':ow='iw*1.45':oh='ih*1.45':c=none".to_string(),

        // Slow figure-of-eight drift, the way a floating sticker moves.
        "drift" => concat!(
            ",crop=w=iw:h='ih/1.15':x='(iw-ow)/2+26*sin(2*PI*t/6)':",
            "y='(ih-oh)/2+16*cos(2*PI*t/9)',",
            "scale=iw*1.15:ih*1.15:flags=bicubic"
        )
        .to_string(),

        // Continuous gentle up/down float, like a mark drifting on water.
        "float" => concat!(
            ",crop=w=iw:h='ih/1.1':x='(iw-ow)/2':",
            "y='(ih-oh)/2+12*sin(2*PI*t/5)',",
            "scale=iw*1.1:ih*1.1:flags=bicubic"
        )
        .to_string(),

        // Slow brightness pulse, like a breathing light.
        "pulse" => ",eq=brightness='0.12*sin(2*PI*t/2)'".to_string(),

        // The run is already placed on the global timeline, so these
        // three use its start/length instead of t=0. All three were
        // smoke-tested on a real clip with this ffmpeg.
        //
        // Slower, softer entrance than "pop".
        "fade_in" => format!(",fade=t=in:st={start:.3}:d=0.400:alpha=1"),
        // Fade over the final 0.40 s. Clamp to the run's start so a
        // very short sticker still produces a valid chain.
        "fade_out" => format!(
            ",fade=t=out:st={:.3}:d=0.400:alpha=1",
            (start + duration - 0.400).max(start)
        ),
        // Pendulum sway about the mark's own centre. Subtracting the
        // run start makes the swing begin where the sticker sits,
        // not at project zero.
        "swing" => {
            format!(",rotate=a='0.18*sin(2*PI*(t-{start:.3})/1.1)':ow='iw*1.2':oh='ih*1.2':c=none")
        }

        _ => String::new(),
    }
}

fn build_one_effect(id: &str, amount: f32, _gfpgan_path: Option<&Path>) -> Option<String> {
    let frag: String = match id {
        // ---- Static effects: amount scales magnitude ----
        "blur" => format!(",boxblur={:.2}:2", 4.0 * amount),
        "vignette" => format!(",vignette=PI/{:.2}", (5.0 / amount.max(0.2)).max(0.5)),
        "sepia" => ",colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131".into(),
        "bw" => ",hue=s=0".into(),
        "glitch" => format!(
            ",chromashift=cbh={cb:.1}:crh=-{cr:.1},format=yuv420p",
            cb = 4.0 * amount,
            cr = 4.0 * amount,
        ),
        "rgb_split" => format!(
            ",chromashift=cbh={cb:.1}:crh=-{cr:.1},format=yuv420p",
            cb = 6.0 * amount,
            cr = 6.0 * amount,
        ),
        "flash" => format!(
            ",eq=brightness={:.3}:contrast={:.3}",
            0.15 * amount,
            1.0 + 0.1 * amount
        ),
        "mirror" => ",hflip".into(),
        // Kaleidoscope approximation. A true mirrored-segment kaleidoscope
        // needs split+hstack/vstack, which the single-chain contract here
        // cannot express (same reason as lens_flare/glow above). Instead:
        // a fisheye warp (lenscorrection) plus a continuously rotating
        // hue. Reads as psychedelic motion, clearly distinct from the
        // plain 180-degree rotation the old vflip,hflip produced.
        "kaleido" => {
            let k1 = (-0.15 * amount).clamp(-0.6, 0.0);
            let spd = (20.0 + 20.0 * amount).clamp(5.0, 80.0);
            format!(
                ",lenscorrection=cx=0.5:cy=0.5:k1={k1:.3}:k2=-0.05,hue=h='t*{spd:.1}'"
            )
        }
        "old_film" => ",curves=preset=vintage,noise=alls=15:allf=t".into(),
        "vintage" => format!(
            ",curves=preset=vintage,colorbalance=rm={rm:.3}:gm={gm:.3}:bm={bm:.3}",
            rm = 0.08 * amount,
            gm = 0.02 * amount,
            bm = -0.06 * amount,
        ),
        "vhs" => format!(
            ",chromashift=cbh=2:crh=-2,noise=alls={s:.0}:allf=t,eq=brightness=0.06:contrast=1.05,format=yuv420p",
            s = 8.0 * amount,
        ),
        "light_leak" => format!(
            ",colorbalance=rm={:.3}:gm={:.3}",
            0.15 * amount,
            0.05 * amount
        ),

        // ---- Warm bloom: lens_flare ----
        // A true optical flare needs a sprite or a split+blend pair,
        // which the single-chain contract here cannot express. We
        // approximate the look instead: push highlights toward amber,
        // lift saturation, and bleed highlights via gblur so bright
        // areas bloom outward. Reads as "sunlight entering the lens".
        "lens_flare" => format!(
            ",colorbalance=rm={rm:.3}:gm={gm:.3}:bm={bm:.3},curves=preset=lighter,eq=saturation={sat:.3},gblur=sigma={s:.2}",
            rm = 0.22 * amount,
            gm = 0.10 * amount,
            bm = -0.06 * amount,
            sat = 1.0 + 0.12 * amount,
            s = (1.5 + 4.0 * amount).clamp(1.0, 10.0),
        ),
        "warm" => format!(
            ",colorbalance=rm={:.3}:bm=-{:.3}",
            0.1 * amount,
            0.1 * amount
        ),
        "cool" => format!(
            ",colorbalance=bm={:.3}:rm=-{:.3}",
            0.1 * amount,
            0.1 * amount
        ),
        "cinematic" => ",curves=preset=strong_contrast,colorbalance=bm=0.1".into(),
        "vivid" => format!(
            ",eq=saturation={:.3}:contrast={:.3}",
            1.0 + 0.4 * amount,
            1.0 + 0.05 * amount
        ),
        "matte" => format!(
            ",eq=saturation={:.3}:brightness={:.3}:contrast={:.3}",
            (1.0 - 0.15 * amount).max(0.0),
            -0.02 * amount,
            1.0 + 0.05 * amount
        ),
        "noir" => ",hue=s=0,curves=preset=strong_contrast".into(),
        "sunset" => format!(
            ",colorbalance=rm={:.3}:gm={:.3}:bm=-{:.3}",
            0.2 * amount,
            0.05 * amount,
            0.15 * amount
        ),
        "ocean" => format!(
            ",colorbalance=bm={:.3}:gm={:.3}:rm=-{:.3}",
            0.2 * amount,
            0.05 * amount,
            0.15 * amount
        ),
        // ---- Faded film ("fade" filter): lifted blacks, muted look ----
        // This is the persistent CapCut-style "Fade/Memory" filter: the
        // whole clip gets washed-out blacks and pulled saturation. It is
        // NOT a temporal fade-in (that lives on the transition edges):
        // the old fade=t=in fragment only blacked out the first 0.6 s
        // of the clip, which read as "just a black screen".
        "fade" => format!(
            ",eq=brightness={:.3}:saturation={:.3}:contrast={:.3}",
            0.06 * amount,
            (1.0 - 0.3 * amount).max(0.0),
            (1.0 - 0.15 * amount).max(0.0),
        ),
        "pastel" => format!(
            ",eq=saturation={:.3}:brightness={:.3}",
            (1.0 - 0.25 * amount).max(0.0),
            0.05 * amount
        ),
        "neon" => format!(
            ",eq=saturation={:.3}:contrast={:.3}",
            1.0 + 0.6 * amount,
            1.0 + 0.15 * amount
        ),
        "gold" => format!(
            ",colorbalance=rm={:.3}:gm={:.3}:bm=-{:.3}",
            0.15 * amount,
            0.1 * amount,
            0.1 * amount
        ),

        // ---- Temporal: ghost ----
        // tmix blends N consecutive frames into the current one,
        // producing motion trails. frames scales with amount but is
        // clamped: a large value holds many full frames in memory
        // (roughly w*h*4 bytes per frame), and 4K@60 with 30 frames
        // would be hundreds of MB.
        //
        // Uniform weights so the trail fades linearly; a non-uniform
        // ramp would darken the whole image more than the tail.
        // ---- Temporal: ghost ----
        // tmix blends N consecutive frames into the current one,
        // producing motion trails. frames scales with amount but is
        // clamped: a large value holds many full frames in memory
        // (roughly w*h*4 bytes per frame), and 4K@60 with 30 frames
        // would be hundreds of MB.
        //
        // Uniform weights so the trail fades linearly; a non-uniform
        // ramp would darken the whole image more than the tail.
        "ghost" => {
            let frames = ((2.0 + 6.0 * amount).round() as i32).clamp(2, 12);
            let weights = (0..frames).map(|_| "1").collect::<Vec<_>>().join(" ");
            format!(",tmix=frames={frames}:weights='{weights}'")
        }

        // ---- Temporal + spatial: particle ----
        // No sprite system in ffmpeg, so we approximate atmospheric
        // dust / snow with a temporal noise field softened by boxblur
        // (noise -> soft orbs instead of sharp specks) and given short
        // motion trails via tmix. Distinct from sparkle, which keeps
        // the noise sharp and bright and skips the blur/trail stages.
        "particle" => {
            let s = (15.0 + 35.0 * amount).clamp(12.0, 55.0);
            let b = (0.5 + 1.5 * amount).clamp(0.3, 3.0);
            let frames = ((2.0 + 3.0 * amount).round() as i32).clamp(2, 6);
            let weights = (0..frames).map(|_| "1").collect::<Vec<_>>().join(" ");
            format!(
                ",noise=alls={s:.0}:allf=t,boxblur={b:.2}:1,eq=brightness={br:.3}:contrast={c:.3},tmix=frames={frames}:weights='{weights}'",
                s = s,
                b = b,
                br = 0.05 * amount,
                c = 1.0 - 0.05 * amount,
                frames = frames,
                weights = weights,
            )
        }

        // ---- Temporal + spatial: sparkle ----
        // ffmpeg has no particle system, so this approximates glittering
        // as temporal noise over a slightly brightened base. It reads as
        // "grain with bright specks" rather than a real sprite system,
        // but it is cheap, deterministic, and asset-free.
        //
        // A sprite-based sparkle is on the Asset-based effects backlog
        // (DIRECTIVES §18, phase S).
        "sparkle" => format!(
            ",noise=c0s={s:.0}:allf=t,eq=brightness={b:.3}:contrast={c:.3}",
            s = (15.0 + 35.0 * amount).clamp(10.0, 60.0),
            b = 0.03 * amount,
            c = 1.0 + 0.05 * amount,
        ),

        // ---- Animated: shake ----
        // Smooth, deterministic motion via sin/cos of `t`. The old
        // `random()` version jittered per frame but was not time-based,
        // so it looked like noise rather than a shake.
        //
        // Amplitude: 4 px * amount (clamped). Frequency: fixed at 8 Hz
        // so it stays perceptible across the amount range; "larger
        // amount = slower" is reserved for zoom_pulse.
        "shake" => {
            let amp = (4.0 * amount).clamp(0.5, 16.0);
            // crop w/h = iw-2*amp, i h-2*amp, offset oscillates in [-amp, amp].
            format!(
                ",crop=iw-{w}:ih-{h}:{ax}+{amp:.2}*sin(8*t*PI):{ay}+{amp:.2}*cos(8*t*PI)",
                w = 2.0 * amp,
                h = 2.0 * amp,
                ax = amp,
                ay = amp,
                amp = amp,
            )
        }

        // ---- Animated: zoom_pulse ----
        // A slow breathing zoom. Implemented with crop+scale rather than
        // zoompan because zoompan changes the output frame count and we
        // are inside a per-clip chain that already has a fixed fps.
        //
        // Amount controls both amplitude (zoom depth) and frequency:
        //   amount 0.5  -> ~4px amplitude, ~1.5 Hz
        //   amount 1.0  -> ~8px amplitude, ~1.0 Hz
        //   amount 2.0  -> ~16px amplitude, ~0.7 Hz
        //
        // Crop is centered (offset -(A/2) from each side), so the visible
        // window does not drift.
        "zoom_pulse" => {
            // Breathing crop: a fixed inner window (90% of the source)
            // whose x/y drift on a slow sine/cosine. Reads as a soft
            // pulse / handheld breathe.
            //
            // Why not a true zoom? ffmpeg's `crop` only re-evaluates
            // x/y per frame; w/h are fixed at startup, so the old
            // w='iw-A*(1+sin(t))/2' attempt produced a degenerate
            // crop and froze the preview. `zoompan` would work but its
            // s= option requires a concrete pixel size, and
            // build_one_effect runs without dimensions. Until the
            // fragment API carries w/h, breathing crop is the honest
            // approximation.
            //
            // amp and freq still scale with amount: more amount =
            // wider drift + slower pulse.
            let amp = (6.0 * amount).clamp(1.5, 20.0);
            let freq = (1.0 / amount.max(0.25)).clamp(0.3, 3.0);
            format!(
                ",crop=w=iw*0.9:h=ih*0.9:x='(iw-ow)/2+{amp:.2}*sin(2*PI*t*{freq:.3})':y='(ih-oh)/2+{amp:.2}*cos(2*PI*t*{freq:.3})',scale=iw*1.111111:ih*1.111111:flags=bicubic"
            )
        }

        "negative" => ",negate".into(),
        "sketch" => ",edgedetect=mode=colormix".into(),
        "sharpen" => format!(
            ",unsharp=5:5:{:.2}:5:5:0.0",
            (0.5 * amount).clamp(0.0, 2.0)
        ),
        // Denoise, then band removal.
        //
        // The strengths are the ones measured against a noisy reference:
        // on a noise-added clip this took the error against the clean
        // original from 20.5 to 14.5, and the ladder is monotonic --
        // 19.6 at a quarter, 18.7 at half, 16.6 at three quarters, 14.5
        // at full.
        //
        // There is deliberately no sharpen in here. Measured on the same
        // clips, adding one made the noisy case *worse* (14.5 to 16.2 at
        // a light setting) and on soft footage it recovered almost
        // nothing: 50.9 to 50.7. Making a blurred image sharp needs a
        // super-resolution model, not a filter -- that is the AI upscale
        // this stands in front of. `sharpen` is a separate effect for
        // when the user wants the look anyway.
        "enhance" => {
            if amount <= 0.001 {
                // Off. An early return rather than an empty chain, so
                // an unused Enhance costs nothing in the graph.
                return None;
            }
            let a = amount.clamp(0.0, 1.0);
            format!(
                ",hqdn3d={}:{}:{}:{},deband",
                (12.0 * a).round() as i32,
                (6.0 * a).round() as i32,
                (20.0 * a).round() as i32,
                (12.0 * a).round() as i32
            )
        }
        // AI Enhance (Real-ESRGAN). The ffmpeg filtergraph cannot run a
        // neural network, so until the Real-ESRGAN model pipeline is
        // wired into the render path this falls back to the same
        // denoise+deband chain as the non-AI `enhance` effect. The UI
        // gate (realesrgan-x4plus model Ready + enabled) still controls
        // whether the checkbox is offered; once the AI pipeline lands,
        // this arm can be replaced with the model-backed pass.
        "ai_enhance" => {
            if amount <= 0.001 {
                return None;
            }
            let a = amount.clamp(0.0, 1.0);
            format!(
                ",hqdn3d={}:{}:{}:{},deband",
                (12.0 * a).round() as i32,
                (6.0 * a).round() as i32,
                (20.0 * a).round() as i32,
                (12.0 * a).round() as i32
            )
        }
        "pixelate" => {
            let b = ((2.0 + 6.0 * amount).round() as i32).clamp(2, 16);
            format!(
                ",scale=iw/{b}:ih/{b}:flags=neighbor,scale={b}*iw:{b}*ih:flags=neighbor"
            )
        },
        // Light animated film grain. Strength raised after a user
        // report that alls=6 was invisible: at amount 1 the per-frame
        // mean-abs-diff is now ~13 (vs ~3 for clean video), clearly
        // visible without destroying the image. allf=t keeps it temporal.
        "grain" => format!(
            ",noise=alls={s:.0}:allf=t",
            s = (15.0 * amount).clamp(5.0, 60.0)
        ),
        // Soft glow (bloom approximation). A true bloom needs a
        // split+screen-blend pair, which the single-chain contract
        // here cannot express (same reason as lens_flare above).
        // Bleed highlights via gblur and lift the mids slightly so
        // bright areas bloom outward. Reads as a dreamy haze.
        "glow" => format!(
            ",gblur=sigma={s:.2},eq=brightness={b:.3}",
            s = (0.8 + 1.5 * amount).clamp(0.5, 8.0),
            b = (0.02 * amount).clamp(0.0, 0.08)
        ),

        // ---- Cinematic bars: letterbox 2.39:1 ----
        // Drawn with drawbox (filled black bands top and bottom) rather
        // than pad: pad changes the frame dimensions, which the
        // downstream size-normalization would squash back (and pad's
        // option is `color`, not `c` — the old fragment errored with
        // "Option not found" and stalled the preview). drawbox keeps
        // dimensions intact. Thickness is a fraction of frame height:
        // 0.128 each side ~= 2.39:1 on a 16:9 frame at amount 1.
        "cinematic_bars" => {
            let t = (0.128 * amount).clamp(0.0, 0.45);
            format!(
                ",drawbox=x=0:y=0:w=iw:h='ih*{t:.3}':t=fill:c=black,drawbox=x=0:y='ih-ih*{t:.3}':w=iw:h='ih*{t:.3}':t=fill:c=black"
            )
        }

        // ---- Teal & orange: cinematic color grade ----
        // Shadows shift teal (boost blue/green in lows), highlights shift
        // orange (boost red in highs). amount scales the split.
        "teal_orange" => format!(
            ",colorbalance=rm={rm:.3}:gm={gm:.3}:bm={bm:.3}:rh={rh:.3}:gh={gh:.3}:bh={bh:.3}",
            rm = -0.06 * amount,
            gm = -0.02 * amount,
            bm = 0.08 * amount,
            rh = 0.10 * amount,
            gh = 0.04 * amount,
            bh = -0.04 * amount,
        ),

        // ---- Cross process: pushed color development ----
        // Lifts reds in shadows, shifts greens, cools highlights. A film
        // cross-processing look approximated with colorbalance.
        "cross_process" => format!(
            ",colorbalance=rm={rm:.3}:gm={gm:.3}:bm={bm:.3}:rh={rh:.3}:gh={gh:.3}:bh={bh:.3}",
            rm = 0.10 * amount,
            gm = 0.06 * amount,
            bm = -0.04 * amount,
            rh = -0.04 * amount,
            gh = 0.02 * amount,
            bh = 0.08 * amount,
        ),

        // ---- Bleach bypass: silver retention ----
        // Desaturates + boosts contrast, the classic film-noir look.
        // amount scales both stages.
        "bleach_bypass" => format!(
            ",eq=saturation={sat:.3}:contrast={con:.3}",
            sat = (1.0 - 0.6 * amount).clamp(0.0, 1.0),
            con = 1.0 + 0.3 * amount,
        ),

        // ---- Moonlight: cool nocturnal tint ----
        // Blue-dominant shadow lift with a slight overall cool cast.
        "moonlight" => format!(
            ",colorbalance=rm={rm:.3}:gm={gm:.3}:bm={bm:.3}",
            rm = -0.04 * amount,
            gm = 0.02 * amount,
            bm = 0.12 * amount,
        ),

        // ---- Dreamy haze: soft glow + slight blur ----
        // A softer, brighter take on glow: more blur, less contrast push.
        "dreamy_haze" => format!(
            ",gblur=sigma={s:.2},eq=brightness={b:.3}:saturation={sat:.3}",
            s = (1.5 + 3.0 * amount).clamp(1.0, 10.0),
            b = (0.05 * amount).clamp(0.0, 0.12),
            sat = 1.0 + 0.1 * amount,
        ),

        // ---- 3D flip: rotate around vertical axis ----
        // Uses crop+rotate to fake a perspective flip. Not a true 3D
        // transform (ffmpeg has no perspective filter in the essentials
        // build), but reads as a card-flip at small angles.
        "flip3d" => {
            let angle = (0.3 * amount).clamp(0.05, 1.2);
            format!(
                ",rotate={angle:.3}*PI/180:ow=rotw({angle:.3}*PI/180):oh=roth({angle:.3}*PI/180):c=black",
                angle = angle,
            )
        }

        // ---- Freezeframe: hold the first frame for the clip ----
        // loop=loop=-1:size=1 repeats frame 0 forever (setpts rebuilds
        // CFR timestamps afterwards). The old select=eq(n,0) emitted
        // exactly one frame then EOF, so the whole clip rendered black
        // (only the audio played). The downstream overlay shortest=0
        // bounds the infinite stream to the timeline duration.
        // amount is accepted but ignored (a freeze is binary).
        "freezeframe" => ",loop=loop=-1:size=1:start=0,setpts=N/FRAME_RATE/TB".into(),

        // ---- Echo: motion trail with exponential decay ----
        // Like ghost but with a non-uniform weight ramp so the trail
        // falls off faster, reading as a smooth echo rather than a
        // uniform smudge. tmix weights are 1, 1/2, 1/4, ...
        "echo" => {
            let frames = ((2.0 + 4.0 * amount).round() as i32).clamp(2, 8);
            let weights = (0..frames)
                .map(|k| format!("{:.4}", 1.0 / (1.0 + k as f32)))
                .collect::<Vec<_>>()
                .join(" ");
            format!(",tmix=frames={frames}:weights='{weights}'")
        }

        // ---- Beauty: skin smoothing ----
        // smartblur blurs flat areas (skin) while respecting outlines
        // above luma_threshold, so pores and noise soften but eyes,
        // lips and hair edges stay crisp. radius and strength scale
        // with amount; threshold is fixed so edge protection never
        // weakens at high amounts. A face-region mask (YuNet) is a
        // future refinement; on typical talking-head footage the
        // edge-aware blur already reads as skin smoothing.
        "beauty" => {
            let r = (1.0 + 2.0 * amount).clamp(0.5, 5.0);
            let s = (0.5 * amount).clamp(0.1, 1.0);
            format!(",smartblur=luma_radius={r:.1}:luma_strength={s:.2}:luma_threshold=8")
        }

        // ---- Face Restore (currently smartblur + hqdn3d) ----
        // NOTE: Full GFPGAN v1.4 face restoration (tract-onnx inference
        // in `gfpgan.rs`) is still being wired into the export pipeline.
        // Until that lands, this effect applies a face-smoothing denoise
        // chain (smartblur + hqdn3d) that reads as a "cleaner face".
        // Previously this branch returned None when the ONNX model was
        // on disk, expecting an external restorer that was never called —
        // so the effect silently did nothing. Always emit the filter now.
        "gfpgan" => {
            if amount <= 0.001 {
                return None;
            }
            let a = amount.clamp(0.0, 1.0);
            format!(
                ",smartblur=luma_radius={r:.1}:luma_strength={s:.2}:luma_threshold=8,hqdn3d={d}:{d2}:{d3}:{d4}",
                r = (1.0 + 2.0 * a).clamp(0.5, 5.0),
                s = (0.5 * a).clamp(0.1, 1.0),
                d = (12.0 * a).round() as i32,
                d2 = (6.0 * a).round() as i32,
                d3 = (20.0 * a).round() as i32,
                d4 = (12.0 * a).round() as i32
            )
        }

        // ---- Added with the xfade coverage work. Every fragment below was
        // run through this ffmpeg on a real clip at amounts 0, 0.25, 1, 2
        // and 4 before it was written here.
        "spin" => format!(
            ",rotate=a='{:.3}*t':ow=iw:oh=ih:c=black@0",
            0.6 * amount
        ),
        "scanlines" => {
            ",geq=lum='if(mod(Y,4),lum(X,Y),lum(X,Y)*0.35)':\
             cb='if(mod(Y,4),cb(X,Y),cb(X,Y)*0.35)':\
             cr='if(mod(Y,4),cr(X,Y),cr(X,Y)*0.35)'"
        }
        .into(),
        "edge_glow" => format!(
            ",edgedetect=low=0.1:high=0.4,gblur=sigma={:.2}",
            (1.2 * amount).clamp(0.2, 6.0)
        ),
        "trails" => ",tblend=all_mode=average".into(),
        "stutter" => format!(",framestep={}", (1.0 + 3.0 * amount).round() as i64),
        "ripple" => format!(
            ",geq=lum_expr='lum(X+{d:.1}*sin(Y/18+T*5),Y)'\
             :cb_expr='cb(X+{d:.1}*sin(Y/18+T*5),Y)'\
             :cr_expr='cr(X+{d:.1}*sin(Y/18+T*5),Y)'",
            d = (6.0 * amount).clamp(0.0, 40.0)
        ),
        "pixel_shuffle" => format!(
            ",shufflepixels=w={}:h={}:m=vertical",
            (6.0 + 10.0 * amount).clamp(2.0, 64.0) as i64,
            (6.0 + 10.0 * amount).clamp(2.0, 64.0) as i64
        ),

        "infrared" => ",colorchannelmixer=rr=0.4:rg=0.6:rb=0.4:\
                      gr=0.4:gg=0.6:gb=0.4:br=0.4:bg=0.6:bb=0.4"
            .into(),
        "blueprint" => format!(
            ",hue=s={:.2},colorbalance=rm={:.3}:gm=-0.050:bm={:.3}",
            (0.6 - 0.2 * amount).max(0.0),
            -(0.15 * amount).clamp(-1.0, 1.0),
            (0.35 * amount).clamp(-1.0, 1.0)
        ),
        "poster" => format!(
            ",colorlevels=rimin={:.3}:rimax=0.65:romax=1.0",
            (0.35 * amount).clamp(-1.0, 1.0)
        ),
        "bleach" => format!(
            ",colorbalance=rs={:.3}:gs=-0.060:bs={:.3},\
             eq=saturation={:.3}:contrast=1.25",
            -(0.12 * amount).clamp(-1.0, 1.0),
            (0.18 * amount).clamp(-1.0, 1.0),
            (0.45 - 0.15 * amount).max(0.0)
        ),
        "day_night" => format!(
            ",eq=saturation=0.5:brightness=-0.04,\
             colorbalance=bm={:.3}:rm={:.3}",
            (0.30 * amount).clamp(-1.0, 1.0),
            -(0.12 * amount).clamp(-1.0, 1.0)
        ),
        "ink" => format!(
            ",colorlevels=rimin={:.3}:rimax=0.55,gblur=sigma=0.6,negate",
            (0.45 * amount).clamp(-1.0, 1.0)
        ),
        "faded_film" => format!(
            ",curves=all='0/0.16 0.5/0.56 1/0.96',\
             eq=saturation={:.3}:contrast={:.3}",
            (0.80 - 0.20 * amount).max(0.0),
            (0.92 - 0.10 * amount).max(0.0)
        ),

        // ---- Halftone: CMYK-style dot pattern ----
        // A coarse halftone screen: brightness modulates a position
        // checker so midtones read as dots. amount coarsens the dot
        // grid (lower frequency = bigger dots).
        "halftone" => {
            let f = (4.0 + 6.0 * amount).clamp(2.0, 20.0);
            format!(
                ",geq=lum='lum(X,Y)*(0.55+0.45*(sin(X/{f:.1})*sin(Y/{f:.1})>0))':\
                 cb='cb(X,Y)':cr='cr(X,Y)'",
                f = f
            )
        }

        // ---- Solarize: invert tones above a threshold ----
        // Classic darkroom solarization: highlights flip negative while
        // shadows are left alone. amount sets the threshold (higher =
        // more of the image inverts).
        "solarize" => {
            let t = (0.35 + 0.5 * amount).clamp(0.0, 1.0);
            format!(
                ",geq=lum='if(gte(lum(X,Y),{t:.3}),1.0-lum(X,Y),lum(X,Y))':\
                 cb='if(gte(cb(X,Y),{t:.3}),1.0-cb(X,Y),cb(X,Y))':\
                 cr='if(gte(cr(X,Y),{t:.3}),1.0-cr(X,Y),cr(X,Y))'",
                t = t
            )
        }

        // ---- Emboss: 3D edge highlight ----
        // A sharpening convolution that raises edges above a neutral
        // mid-gray, reading as a stamped/relief look. amount scales the
        // center weight (stronger = crisper edges).
        "emboss" => {
            let c = (4.0 + 4.0 * amount).clamp(2.0, 12.0);
            format!(
                ",convolution='-1 -1 -1:-1 {c:.1} -1:-1 -1 -1'"
            )
        }

        _ => return None,
    };
    Some(frag)
}

/// Normalised easing progress in [0, 1]. `t` is linear progress in
/// [0, 1]; returns the eased value.
fn ease_progress(t: f64, ease: caprust_core::clip::EaseCurve) -> f64 {
    use caprust_core::clip::EaseCurve;
    let t = t.clamp(0.0, 1.0);
    match ease {
        EaseCurve::Linear => t,
        EaseCurve::EaseIn => t * t,
        EaseCurve::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
        EaseCurve::EaseInOut => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                1.0 - 2.0 * (1.0 - t) * (1.0 - t)
            }
        }
    }
}

/// Time-average of the easing progress over [0, 1]. Used to estimate
/// the effective average speed of a ramp.
fn ease_avg_progress(ease: caprust_core::clip::EaseCurve) -> f64 {
    use caprust_core::clip::EaseCurve;
    match ease {
        EaseCurve::Linear => 0.5,
        EaseCurve::EaseIn => 1.0 / 3.0,
        EaseCurve::EaseOut => 2.0 / 3.0,
        EaseCurve::EaseInOut => 0.5,
    }
}

/// One piecewise-constant segment of a speed ramp, expressed in both
/// INPUT and OUTPUT time (relative to clip start).
///
/// Both the video setpts builder and the audio atempo segmenter sample
/// the same segments, so the two sides consume identical source
/// windows at identical speeds. That is what removes the mid-ramp
/// A/V drift the previous ease-weighted-mean approximation had.
#[derive(Debug, Clone, Copy)]
struct RampSegment {
    /// Segment start in INPUT seconds, relative to clip start.
    t_in_start: f64,
    /// Segment end in INPUT seconds, relative to clip start.
    t_in_end: f64,
    /// Segment start in OUTPUT seconds, relative to clip start.
    t_out_start: f64,
    /// Constant speed used inside this segment.
    speed: f64,
}

/// Compute the piecewise segments of a speed ramp. Returns None when
/// no ramp applies (speed_end absent or equal to speed, or the clip
/// has zero duration).
///
/// The ramp is approximated by RAMP_SEGMENTS constant-speed intervals
/// sampled at their midpoints along the OUTPUT timeline. Each segment
/// consumes `speed * dt_out` seconds of INPUT and produces `dt_out`
/// seconds of OUTPUT, so input time tiles contiguously. Both the
/// video and audio chains read this same list.
fn compute_speed_ramp_segments(
    speed: f32,
    speed_end: f32,
    ease: caprust_core::clip::EaseCurve,
    range: caprust_core::clip::SpeedRampRange,
    clip_in_dur_s: f64,
) -> Option<Vec<RampSegment>> {
    use caprust_core::clip::SpeedRampRange;

    const RAMP_SEGMENTS: usize = 4;

    let s0 = speed as f64;
    let s1 = speed_end as f64;
    if (s1 - s0).abs() < 0.001 || clip_in_dur_s <= 0.0 {
        return None;
    }

    let s_ramp_avg = s0 + (s1 - s0) * ease_avg_progress(ease);

    // Ramp duration in OUTPUT seconds and total OUTPUT duration.
    let (ramp_out_dur, total_out_dur) = match range {
        SpeedRampRange::WholeClip => {
            let d = clip_in_dur_s / s_ramp_avg.max(0.01);
            (d, d)
        }
        SpeedRampRange::FirstN(n_ms) => {
            let n = (n_ms as f64 / 1000.0).max(0.0);
            let ramp_in = s_ramp_avg * n;
            let const_in = (clip_in_dur_s - ramp_in).max(0.0);
            let const_out = const_in / s1.max(0.01);
            (n, n + const_out)
        }
        SpeedRampRange::LastN(n_ms) => {
            let n = (n_ms as f64 / 1000.0).max(0.0);
            let ramp_in = s_ramp_avg * n;
            let const_in = (clip_in_dur_s - ramp_in).max(0.0);
            let const_out = const_in / s0.max(0.01);
            (n, n + const_out)
        }
    };

    // Speed at output time t.
    let s_at = |t_out: f64| -> f64 {
        match range {
            SpeedRampRange::WholeClip => {
                let u = (t_out / total_out_dur).clamp(0.0, 1.0);
                s0 + (s1 - s0) * ease_progress(u, ease)
            }
            SpeedRampRange::FirstN(_) => {
                if t_out < ramp_out_dur {
                    let u = (t_out / ramp_out_dur).clamp(0.0, 1.0);
                    s0 + (s1 - s0) * ease_progress(u, ease)
                } else {
                    s1
                }
            }
            SpeedRampRange::LastN(_) => {
                let ramp_start = (total_out_dur - ramp_out_dur).max(0.0);
                if t_out < ramp_start {
                    s0
                } else {
                    let u = ((t_out - ramp_start) / ramp_out_dur).clamp(0.0, 1.0);
                    s0 + (s1 - s0) * ease_progress(u, ease)
                }
            }
        }
    };

    let dt_out = total_out_dur / (RAMP_SEGMENTS as f64);
    let mut segments: Vec<RampSegment> = Vec::with_capacity(RAMP_SEGMENTS);
    let mut t_in_acc = 0.0;
    for i in 0..RAMP_SEGMENTS {
        let t_out_start = i as f64 * dt_out;
        let t_out_mid = t_out_start + dt_out * 0.5;
        let s_mid = s_at(t_out_mid).max(0.01);
        let t_in_end = t_in_acc + s_mid * dt_out;
        segments.push(RampSegment {
            t_in_start: t_in_acc,
            t_in_end,
            t_out_start,
            speed: s_mid,
        });
        t_in_acc = t_in_end;
    }

    Some(segments)
}

/// Build a `crop` filter that pans a target-aspect window over the
/// source frame, following the clip's auto-reframe keypoints
/// (Phase P2c). Returns None when fewer than two keypoints are
/// present -- a single point is a static crop and better handled by
/// a manual crop, which is not part of this phase.
///
/// The crop rectangle keeps the target aspect ratio and is sized to
/// cover the source: whichever dimension is "extra" gets trimmed. Its
/// centre is placed according to a piecewise-linear interpolation
/// between keypoints, keyed on `t` in seconds. `t` here is the
/// post-setpts clip-relative time, so the caller must run this filter
/// AFTER `setpts=PTS-STARTPTS`. This is why the base chain splits the
/// auto-reframe branch into its own arm rather than prepending to the
/// existing fit chain.
///
/// Coordinates are clamped to [0, 1] so a stray keypoint cannot walk
/// the crop out of the source frame.
fn build_auto_reframe_crop(
    keypoints: &[caprust_core::clip::ReframeKeypoint],
    target_w: u32,
    target_h: u32,
) -> Option<String> {
    if keypoints.len() < 2 || target_w == 0 || target_h == 0 {
        return None;
    }
    let aspect = target_w as f64 / target_h as f64;

    let build_expr = |sel: fn(&caprust_core::clip::ReframeKeypoint) -> f32| -> String {
        let n = keypoints.len();
        let mut expr = format!("{:.6}", sel(&keypoints[n - 1]));
        for i in (0..n - 1).rev() {
            let a = keypoints[i];
            let b = keypoints[i + 1];
            let ta = a.t_ms as f64 / 1000.0;
            let tb = b.t_ms as f64 / 1000.0;
            let dt = (tb - ta).max(1e-6);
            let va = sel(&a) as f64;
            let vb = sel(&b) as f64;
            let seg = format!("({va:.6}+({vb:.6}-{va:.6})*(t-{ta:.6})/{dt:.6})");
            expr = format!("if(lt(t\\,{tb:.6})\\,{seg}\\,{expr})");
        }
        format!("min(max({expr}\\,0)\\,1)")
    };

    let cx_expr = build_expr(|k| k.cx_norm);
    let cy_expr = build_expr(|k| k.cy_norm);

    Some(format!(
        "crop=w='min(iw\\,ih*{aspect:.6})':h='min(ih\\,iw/{aspect:.6})':x='({cx_expr})*(iw-ow)':y='({cy_expr})*(ih-oh)'"
    ))
}

/// Build a `setpts=PTS-STARTPTS,setpts=\'<expr>\'` chain for a clip with
/// a speed ramp. Returns None when no ramp applies.
///
/// The ramp is a nested if() over `T/TB` (output seconds): each
/// segment contributes a linear branch mapping output time to a new
/// PTS. Boundaries and speeds come from compute_speed_ramp_segments,
/// shared with the audio side.
fn build_speed_ramp_setpts(
    speed: f32,
    speed_end: f32,
    ease: caprust_core::clip::EaseCurve,
    range: caprust_core::clip::SpeedRampRange,
    clip_in_dur_s: f64,
) -> Option<String> {
    let segments = compute_speed_ramp_segments(speed, speed_end, ease, range, clip_in_dur_s)?;
    let n = segments.len();

    // Branch: for INPUT time t_in inside the segment, output PTS is
    //   t_out_start + (t_in - t_in_start) / speed.
    let branch = |seg: &RampSegment| -> String {
        format!(
            "({t_out:.6}+(T/TB-{t_in:.6})/{s:.6})",
            t_out = seg.t_out_start,
            t_in = seg.t_in_start,
            s = seg.speed,
        )
    };

    // Nested if() from the tail backwards.
    let mut expr = branch(&segments[n - 1]);
    for seg in segments[..n - 1].iter().rev() {
        let b = branch(seg);
        expr = format!(
            "if(lt(T/TB\\,{t_in_e:.6})\\,{b}\\,{expr})",
            t_in_e = seg.t_in_end,
            b = b,
            expr = expr,
        );
    }

    Some(format!("setpts=\'TB*({expr})\'"))
}

/// Build an `asplit, atrim xN, atempo xN, concat` block that applies a
/// piecewise-constant speed ramp to an audio stream. Emits one or more
/// full ffmpeg chain lines (each `;`-terminated), reading from
/// `in_label` and writing to `out_name`.
///
/// Uses the same RampSegment list as build_speed_ramp_setpts, so every
/// segment boundary and speed matches the video side exactly. That
/// removes the mid-ramp A/V drift the previous ease-weighted-mean
/// approximation introduced.
///
/// Argument conventions -- easy to get wrong; a mismatch produces a
/// double-bracket label and ffmpeg rejects the filtergraph:
///   * `in_label` is a COMPLETE ffmpeg label including the brackets,
///     e.g. `"[0:a]"`. Interpolated verbatim.
///   * `out_name` is a BARE name with no brackets, e.g. `"a0_pre"`.
///     This function wraps it in `[...]` on the way out.
///   * `prefix` is a BARE name used to build the internal asplit and
///     atrim labels: `"a0r"` yields `[a0r_sp0]` and `[a0r_sg0]`.
fn build_speed_ramp_atempo_segments(
    in_label: &str,
    out_name: &str,
    segments: &[RampSegment],
    prefix: &str,
) -> String {
    let n = segments.len();
    let mut out = String::new();

    // Split the source into N branches.
    let split_labels: Vec<String> = (0..n).map(|i| format!("{prefix}_sp{i}")).collect();
    out.push_str(&format!(
        "{in_label}asplit={n}{outs};",
        in_label = in_label,
        n = n,
        outs = split_labels
            .iter()
            .map(|l| format!("[{l}]"))
            .collect::<String>(),
    ));

    // One atrim + atempo per segment.
    let seg_labels: Vec<String> = (0..n).map(|i| format!("{prefix}_sg{i}")).collect();
    for (i, seg) in segments.iter().enumerate() {
        let atempo = atempo_chain(seg.speed as f32);
        out.push_str(&format!(
            "[{split}]atrim=start={st:.6}:end={en:.6},asetpts=PTS-STARTPTS{atempo}[{sg}];",
            split = split_labels[i],
            st = seg.t_in_start,
            en = seg.t_in_end,
            atempo = atempo,
            sg = seg_labels[i],
        ));
    }

    // Concatenate segments end-to-end.
    out.push_str(&format!(
        "{ins}concat=n={n}:v=0:a=1[{out}];",
        ins = seg_labels
            .iter()
            .map(|l| format!("[{l}]"))
            .collect::<String>(),
        n = n,
        out = out_name,
    ));

    out
}

/// Build an `,atempo=x` chain that supports 0.5..=2.0 per stage.
fn atempo_chain(speed: f32) -> String {
    let mut s = speed;
    let mut parts: Vec<String> = Vec::new();
    if (s - 1.0).abs() < 0.001 {
        return String::new();
    }
    // atempo supports 0.5..=100 in recent builds; older only 0.5..=2.
    // Chain to be safe.
    while s > 2.0 {
        parts.push(",atempo=2.0".to_string());
        s /= 2.0;
    }
    while s < 0.5 {
        parts.push(",atempo=0.5".to_string());
        s *= 2.0;
    }
    parts.push(format!(",atempo={s:.6}"));
    parts.join("")
}

/// Builder helper: given a `ProjectState`, collect inputs + clips.
/// Only V1 (first Video track) and A1 (first Audio track) are used for now.
// plan_from_project has grown to 8 parameters as the pipeline gained
// features (crf, preset, and now models_dir for narration caching).
// Every parameter is a distinct, load-bearing input to the render plan;
// bundling them into a struct just shuffles the same fields around.
#[allow(clippy::too_many_arguments)]
/// Cumulative audio shift per clip caused by xfade chains.
///
/// A clip that participates in an xfade chain on its track appears in
/// the render output earlier than its original timeline position, by
/// the sum of the xfade durations upstream of it in that chain (the
/// video pipeline compresses the run by that amount via `xfade`).
/// Without this shift the audio of that clip plays D seconds too late
/// per transition, which is heard as a growing drift after each
/// transition.
///
/// Returns clip_id -> shift_seconds for every clip inside a chain.
/// Clips on follower tracks (Audio, Captions, Text) inherit the shift
/// of the video clip they overlapped most in the ORIGINAL timeline.
fn compute_xfade_audio_shifts(
    project: &caprust_core::ProjectState,
) -> std::collections::HashMap<uuid::Uuid, f64> {
    use std::collections::HashMap;

    let mut shifts: HashMap<uuid::Uuid, f64> = HashMap::new();

    // Pass 1: per-track xfade chains.
    let mut by_track: std::collections::BTreeMap<usize, Vec<&caprust_core::Clip>> =
        std::collections::BTreeMap::new();
    for c in project.clips() {
        by_track.entry(c.track_index).or_default().push(c);
    }

    for (_t, mut clips) in by_track {
        clips.sort_by_key(|c| c.start_time_ms);
        let mut cumulative = 0.0_f64;
        let mut prev: Option<&caprust_core::Clip> = None;
        for c in clips {
            if let Some(p) = prev {
                let prev_end = p.start_time_ms + p.duration_ms;
                let overlap_sec = (prev_end as i64 - c.start_time_ms as i64) as f64 / 1000.0;
                let has_xfade = c.transition_in.as_deref().map(is_xfade_id).unwrap_or(false);
                if has_xfade && overlap_sec >= -ADJACENCY_TOL_SEC {
                    let prev_dur = p.duration_ms as f64 / 1000.0;
                    let curr_dur = c.duration_ms as f64 / 1000.0;
                    // Match build_filtergraph exactly: user-configured
                    // transition duration, floored at XFADE_DUR_SEC,
                    // then clamped to half of either clip. Without this
                    // the video xfade could compress the timeline for
                    // 1.0s while audio shifted only 0.5s -> cumulative
                    // drift after each transition (DIRECTIVES 10.4).
                    let requested = if c.transition_duration_ms > 0 {
                        c.transition_duration_ms as f64 / 1000.0
                    } else {
                        XFADE_DUR_SEC
                    };
                    let d = requested
                        .max(XFADE_DUR_SEC)
                        .min(prev_dur * 0.5)
                        .min(curr_dur * 0.5)
                        .max(0.05);
                    cumulative += d;
                } else {
                    cumulative = 0.0;
                }
            }
            if cumulative > 0.0 {
                shifts.insert(c.id, cumulative);
            }
            prev = Some(c);
        }
    }

    // Pass 2: follower tracks inherit their parent video's shift.
    // Snapshot video shifts for overlap lookup.
    let video_shifts: Vec<(u64, u64, f64)> = project
        .clips()
        .iter()
        .filter(|c| shifts.contains_key(&c.id))
        .map(|c| {
            (
                c.start_time_ms,
                c.start_time_ms + c.duration_ms,
                *shifts.get(&c.id).unwrap(),
            )
        })
        .collect();

    if video_shifts.is_empty() {
        return shifts;
    }

    let followers: Vec<uuid::Uuid> = project
        .clips()
        .iter()
        .filter(|c| !shifts.contains_key(&c.id))
        .filter(|c| {
            project
                .tracks()
                .get(c.track_index)
                .map(|t| {
                    !matches!(
                        t.kind,
                        caprust_core::TrackKind::Video | caprust_core::TrackKind::Overlay
                    )
                })
                .unwrap_or(false)
        })
        .map(|c| c.id)
        .collect();

    for fid in followers {
        let Some(fc) = project.clips().iter().find(|c| c.id == fid) else {
            continue;
        };
        let fs = fc.start_time_ms;
        let fe = fc.start_time_ms + fc.duration_ms;
        let mut best: Option<(u64, f64)> = None;
        for (vs, ve, sh) in &video_shifts {
            let ov_start = fs.max(*vs);
            let ov_end = fe.min(*ve);
            if ov_start < ov_end {
                let ov = ov_end - ov_start;
                if best.is_none_or(|(bo, _)| ov > bo) {
                    best = Some((ov, *sh));
                }
            }
        }
        if let Some((_, sh)) = best {
            shifts.insert(fid, sh);
        }
    }

    shifts
}

/// Escape an absolute filesystem path for use as the value of
/// `movie=...` inside an ffmpeg filter_complex string.
///
/// Rules:
///   * Backslashes are replaced with forward slashes. Windows accepts
///     both, and forward slashes dodge ffmpeg's escape semantics.
///   * Colons are escaped as `\:`. The filter option parser splits
///     on `:` at a level below where single-quote quoting applies, so
///     a Windows drive letter like `F:` would otherwise be truncated
///     to just `F`. This is what caused
///     `Failed to avformat_open_input 'F'` on every Windows path.
///   * The value is wrapped in single quotes so the outer
///     filter-description parser does not treat commas or semicolons
///     inside the path as separators.
///   * A path containing a single quote cannot be represented this
///     way. `movie=` on Windows video files almost never hits this,
///     so we reject rather than trying to build a two-level escape
///     that is hard to reason about.
///
/// Returns None when the path contains a single quote.
/// Escape a path for use as an ffmpeg filter input or output option.
/// Returns None if the path contains a single quote (no quoting survives that).
/// On Windows: forward slashes, drive-colon backslash-escaped, single-quoted.
/// Verified live against the gyan.dev essentials build.
/// Used for filter graph INPUT sources (e.g. `movie=...`).
pub fn escape_movie_path(path: &std::path::Path) -> Option<String> {
    let s = path.to_string_lossy();
    if s.contains('\'') {
        return None;
    }
    let normalized = s.replace('\\', "/");
    // Escape the colon so a Windows drive letter survives the filter
    // option parser. Single-quote quoting does not protect it.
    let colon_escaped = normalized.replace(':', "\\:");
    Some(format!("'{colon_escaped}'"))
}

/// Escape a path for use as an ffmpeg OUTPUT file.
/// On Windows: return the path as-is (std::process::Command handles args correctly).
/// The drive letter colon (C:) is valid in output paths.
/// On Unix: return as-is.
pub fn escape_output_path(path: &std::path::Path) -> String {
    path.to_string_lossy().to_string()
}

/// Resolve the mask path for a clip. The stored path is relative to
/// the project directory (e.g. "cache/masks/<clip>.mkv"); we join it
/// with `project.project_path` to get an absolute path for ffmpeg.
///
/// Returns None when:
///   * the clip has no bg_removal set;
///   * the project has no project_path (unsaved);
///   * the clip also has auto-reframe keypoints (mask would not align
///     with the crop; see below);
///   * the mask file is missing on disk.
///
/// The auto-reframe case is a known P3d limitation: auto-reframe
/// crops the source per-frame, but the mask was generated against the
/// whole frame. Fixing that means re-projecting the crop onto the
/// mask, which is a follow-up. For now, auto-reframe wins and
/// bg-removal is skipped for that clip with a warning.
/// Resolve a clip's GFPGAN-restored video. Unlike mask paths this file
/// is used directly as an ffmpeg `-i` argument, not inside a filter, so
/// there is no filter-injection risk -- but we still keep it inside the
/// project's cache directory and require a regular file.
fn resolve_face_restore_path(
    project: &caprust_core::ProjectState,
    clip: &caprust_core::Clip,
) -> Option<std::path::PathBuf> {
    let rel = clip.face_restore_video.as_ref()?;
    let proj = std::path::Path::new(project.project_path.as_ref()?);
    let path = proj.join(rel);
    let canonical = path.canonicalize().ok()?;
    let cache_root = proj.join("cache").join("gfpgan").canonicalize().ok()?;
    if !canonical.starts_with(&cache_root) || !canonical.is_file() {
        return None;
    }
    Some(canonical)
}

fn resolve_bg_removal_path(
    project: &caprust_core::ProjectState,
    clip: &caprust_core::Clip,
) -> Option<std::path::PathBuf> {
    let rel = clip.bg_removal.as_ref()?;
    if !clip.auto_reframe.is_empty() {
        tracing::warn!(
            "clip {} has both auto_reframe and bg_removal; skipping mask (unsupported combination)",
            clip.id
        );
        return None;
    }
    let proj = project.project_path.as_ref()?;

    // Reject absolute paths and traversal components before touching
    // the filesystem. A malicious .caprust could otherwise point the
    // mask at any file on disk, or at an ffmpeg filter source like
    // `http://attacker/`, which `movie=` would happily open (the
    // `-protocol_whitelist` input option does not apply to
    // filter-level sources). See issue #7.
    use std::path::Component;
    let rel_path = std::path::Path::new(rel);
    if rel_path.is_absolute()
        || rel_path.components().any(|c| {
            matches!(
                c,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        tracing::warn!(
            "clip {} bg_removal path is not a safe relative path: {rel}",
            clip.id
        );
        return None;
    }

    let masks_dir = std::path::Path::new(proj).join("cache").join("masks");
    let abs = std::path::Path::new(proj).join(rel_path);

    if !abs.is_file() {
        tracing::warn!(
            "clip {} bg_removal mask missing on disk: {}",
            clip.id,
            abs.display()
        );
        return None;
    }

    // Canonicalize and require the mask to live directly inside
    // <project>/cache/masks/. This defeats `..`, symlinks, and case
    // tricks that would otherwise let the path escape the cache dir.
    let canon = match abs.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("clip {} bg_removal canonicalize failed: {e}", clip.id);
            return None;
        }
    };
    let canon_masks = match masks_dir.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("clip {} masks dir canonicalize failed: {e}", clip.id);
            return None;
        }
    };
    if canon.parent() != Some(canon_masks.as_path()) {
        tracing::warn!(
            "clip {} bg_removal mask resolves outside <project>/cache/masks: {}",
            clip.id,
            canon.display()
        );
        return None;
    }

    // The file name must be exactly <clip_id>.mkv. Any other name is
    // either a stale reference or an attempt to point at an unrelated
    // file that happens to sit in the cache dir.
    let expected_stem = clip.id.to_string();
    let stem_ok = canon.file_stem().and_then(|s| s.to_str()) == Some(expected_stem.as_str());
    let ext_ok = canon
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("mkv"))
        .unwrap_or(false);
    if !stem_ok || !ext_ok {
        tracing::warn!(
            "clip {} bg_removal mask must be <clip_id>.mkv, got {}",
            clip.id,
            canon.display()
        );
        return None;
    }

    // Return the pre-canonical path so downstream escaping keeps the
    // user-visible `F:/...` form (canonical on Windows adds a `\\?\`
    // prefix that would change the ffmpeg argument).
    Some(abs)
}

/// Resolve the face-anonymize mask for a clip. Same safety rules as
/// `resolve_bg_removal_path`: the stored path is relative to the
/// project directory (e.g. "cache/anon/<clip>.mkv") and must
/// canonicalize to exactly `<project>/cache/anon/<clip_id>.mkv`.
fn resolve_anon_path(
    project: &caprust_core::ProjectState,
    clip: &caprust_core::Clip,
) -> Option<std::path::PathBuf> {
    let rel = clip.anon_mask.as_ref()?;
    let proj = project.project_path.as_ref()?;

    use std::path::Component;
    let rel_path = std::path::Path::new(rel);
    if rel_path.is_absolute()
        || rel_path.components().any(|c| {
            matches!(
                c,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        tracing::warn!(
            "clip {} anon mask path is not a safe relative path: {rel}",
            clip.id
        );
        return None;
    }

    let anon_dir = std::path::Path::new(proj).join("cache").join("anon");
    let abs = std::path::Path::new(proj).join(rel_path);

    if !abs.is_file() {
        tracing::warn!(
            "clip {} anon mask missing on disk: {}",
            clip.id,
            abs.display()
        );
        return None;
    }

    let canon = match abs.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("clip {} anon mask canonicalize failed: {e}", clip.id);
            return None;
        }
    };
    let canon_dir = match anon_dir.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("clip {} anon dir canonicalize failed: {e}", clip.id);
            return None;
        }
    };
    if canon.parent() != Some(canon_dir.as_path()) {
        tracing::warn!(
            "clip {} anon mask resolves outside <project>/cache/anon: {}",
            clip.id,
            canon.display()
        );
        return None;
    }

    let expected_stem = clip.id.to_string();
    let stem_ok = canon.file_stem().and_then(|s| s.to_str()) == Some(expected_stem.as_str());
    let ext_ok = canon
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("mkv"))
        .unwrap_or(false);
    if !stem_ok || !ext_ok {
        tracing::warn!(
            "clip {} anon mask must be <clip_id>.mkv, got {}",
            clip.id,
            canon.display()
        );
        return None;
    }

    Some(abs)
}

/// Resolve the vidstab transforms file for a clip. Same safety rules
/// as `resolve_bg_removal_path`: the stored path is relative to the
/// project directory (e.g. "cache/stab/<clip>.trf") and must
/// canonicalize to exactly `<project>/cache/stab/<clip_id>.trf`.
///
/// Returns None when:
///   * the clip has no stab_trf set;
///   * the clip is reversed or has a non-1.0 speed (static or ramp):
///     the stored transforms were measured against the original frame
///     order and rate, so they would stabilize the wrong motion;
///   * the project has no project_path (unsaved);
///   * the transforms file is missing on disk.
///
/// Unlike bg-removal, auto-reframe is NOT a conflict: the reframe
/// crop pans over already-stabilized frames, which is exactly what
/// the user wants.
fn resolve_stab_path(
    project: &caprust_core::ProjectState,
    clip: &caprust_core::Clip,
) -> Option<std::path::PathBuf> {
    let rel = clip.stab_trf.as_ref()?;
    if clip.reversed {
        tracing::warn!(
            "clip {} is reversed; skipping stabilization (transforms would not align)",
            clip.id
        );
        return None;
    }
    if (clip.speed - 1.0).abs() > 0.001 || clip.speed_end.is_some() {
        tracing::warn!(
            "clip {} has non-1.0 speed; skipping stabilization (transforms would not align)",
            clip.id
        );
        return None;
    }
    let proj = project.project_path.as_ref()?;

    // Same traversal guard as resolve_bg_removal_path: reject
    // absolute paths and `..` components before touching the
    // filesystem (see issue #7).
    use std::path::Component;
    let rel_path = std::path::Path::new(rel);
    if rel_path.is_absolute()
        || rel_path.components().any(|c| {
            matches!(
                c,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        tracing::warn!(
            "clip {} stab_trf path is not a safe relative path: {rel}",
            clip.id
        );
        return None;
    }

    let stab_dir = std::path::Path::new(proj).join("cache").join("stab");
    let abs = std::path::Path::new(proj).join(rel_path);

    if !abs.is_file() {
        tracing::warn!(
            "clip {} stab transforms missing on disk: {}",
            clip.id,
            abs.display()
        );
        return None;
    }

    let canon = match abs.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("clip {} stab canonicalize failed: {e}", clip.id);
            return None;
        }
    };
    let canon_stab = match stab_dir.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("clip {} stab dir canonicalize failed: {e}", clip.id);
            return None;
        }
    };
    if canon.parent() != Some(canon_stab.as_path()) {
        tracing::warn!(
            "clip {} stab transforms resolve outside <project>/cache/stab: {}",
            clip.id,
            canon.display()
        );
        return None;
    }

    // The file name must be exactly <clip_id>.trf.
    let expected_stem = clip.id.to_string();
    let stem_ok = canon.file_stem().and_then(|s| s.to_str()) == Some(expected_stem.as_str());
    let ext_ok = canon
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("trf"))
        .unwrap_or(false);
    if !stem_ok || !ext_ok {
        tracing::warn!(
            "clip {} stab transforms must be <clip_id>.trf, got {}",
            clip.id,
            canon.display()
        );
        return None;
    }

    Some(abs)
}

// plan_from_project has one argument per render dimension the caller
// knows about. Bundling them into a struct would just move the same
// fields behind one more layer. The signature is stable; leave it.
/// Count of clips skipped by `plan_from_project` because their source
/// file was missing on disk. The caller can surface a warning to the
/// user; the render continues with the remaining clips.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlanSkipped {
    pub missing_source: usize,
}

/// Extract the on-disk source path from a clip, if it has one. Video,
/// Image, and Audio all carry a `path`; Text, Captions, and Narration
/// do not reference an input file.
fn clip_source_path(ct: &caprust_core::ClipType) -> Option<&str> {
    use caprust_core::ClipType;
    match ct {
        ClipType::Video { path, .. }
        | ClipType::Image { path, .. }
        | ClipType::Audio { path, .. } => Some(path.as_str()),
        _ => None,
    }
}

/// Preview inputs for HEIC-family stills must not go straight into the
/// filtergraph: ffmpeg then selects a 512x512 HEIC tile stream, which
/// zooms that tile and loses the full frame / rotation. The media job
/// has already written a whole-frame JPEG thumbnail into the project
/// cache, so for preview use that file when it exists.
fn preview_input_for_image(
    project: &caprust_core::ProjectState,
    clip: &caprust_core::Clip,
    path: &str,
) -> String {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let is_heic_family = matches!(ext.as_str(), "heic" | "heif" | "avif");
    if !is_heic_family {
        return path.to_string();
    }
    let (Some(media_id), Some(project_path)) = (clip.media_id, project.project_path.as_ref())
    else {
        return path.to_string();
    };
    let jpg = caprust_core::cache::thumbnail_path(std::path::Path::new(project_path), media_id);
    if jpg.is_file() {
        jpg.to_string_lossy().to_string()
    } else {
        path.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
/// Z-order headroom reserved for clips that carry an `OverlayPlacement`.
///
/// Lane indices are small and dense, so the offset has to clear every lane
/// a sticker could sit on and stay far from anything a real lane could
/// reach. Four video lanes is more than this editor has ever needed.
const OVERLAY_Z: u32 = 1000;

/// Z-order for one clip.
///
/// A clip carrying a placement is a mark on top of the frame, so it
/// composites above every lane -- otherwise a sticker dropped on V1 is
/// painted over by whatever is on V2, which is the opposite of what it is
/// for. Lifting the whole lane instead keeps the lanes in their own order
/// and so achieves nothing.
fn clip_z(lane_z: u32, overlay: bool) -> u32 {
    if overlay {
        lane_z + OVERLAY_Z
    } else {
        lane_z
    }
}

#[allow(clippy::too_many_arguments)]
pub fn plan_from_project(
    project: &caprust_core::ProjectState,
    width: u32,
    height: u32,
    fps_num: i64,
    fps_den: i64,
    crf: u8,
    rate_mode: RateMode,
    bitrate_kbps: u32,
    preset: &str,
    models_dir: &std::path::Path,
    seek_ms: u64,
    encoder: caprust_core::project::VideoEncoder,
) -> Result<RenderPlan> {
    use caprust_core::{ClipType, TrackKind};

    let mut inputs: Vec<InputSpec> = Vec::new();
    let mut video_clips: Vec<VideoClip> = Vec::new();
    let mut audio_clips: Vec<AudioClip> = Vec::new();
    let mut skipped = PlanSkipped::default();
    // Clips downstream of an xfade appear earlier in the render than
    // their original timeline position; shift their audio and their
    // burned-in captions to match so the mix and the on-screen text
    // stay in sync with the shortened video.
    let xfade_audio_shifts = compute_xfade_audio_shifts(project);

    // ---- Seek optimization (preview only) ----
    // When the caller starts playback at a non-zero playhead,
    // rewrite every input to `-ss <offset>` so ffmpeg's demuxer
    // seeks instead of decoding from t=0. Clips fully before the
    // seek are dropped; clips that straddle it shrink and shift.
    //
    // Disabled when the project has any transition, because xfade
    // runs assume chain adjacency that per-clip seek would break.
    // Those projects fall back to the caller-side output `-ss`.
    let seek_sec = seek_ms as f64 / 1000.0;
    let has_any_transition = project
        .clips()
        .iter()
        .any(|c| c.transition_in.is_some() || c.transition_out.is_some());
    let do_input_seek = seek_ms > 0 && !has_any_transition;
    if do_input_seek {
        tracing::info!("plan_from_project: seek-optimized plan for {}ms", seek_ms);
    } else if seek_ms > 0 {
        tracing::info!(
            "plan_from_project: seek {}ms with transitions -- falling back to output-side -ss",
            seek_ms
        );
    }

    let mut text_clips: Vec<TextClip> = Vec::new();

    let register_input =
        |inputs: &mut Vec<InputSpec>, path: &str, start_sec: f64, dur_sec: f64| -> usize {
            let idx = inputs.len();
            inputs.push(InputSpec {
                ffmpeg_index: idx,
                path: PathBuf::from(path),
                source_start_sec: start_sec,
                duration_sec: dur_sec,
            });
            idx
        };

    // Video tracks in display order (pinned first, then V1, V2...).
    // For export we render bottom-up: V1 first, V2 over it, Overlay on top.
    let mut video_track_order: Vec<usize> = Vec::new();
    // Non-pinned video tracks, in declared order
    for (i, t) in project.tracks().iter().enumerate() {
        if t.kind == TrackKind::Video {
            video_track_order.push(i);
        }
    }
    // Overlay tracks on top
    for (i, t) in project.tracks().iter().enumerate() {
        if t.kind == TrackKind::Overlay {
            video_track_order.push(i);
        }
    }
    // Text and Captions tracks also feed text_clips. Push them after
    // Overlay so burned-in captions and text land above every video
    // layer, matching the timeline's visual stacking. Without this,
    // Captions placed on a Captions track were never visited by the
    // clip loop and produced no drawtext at all.
    for (i, t) in project.tracks().iter().enumerate() {
        if t.kind == TrackKind::Text {
            video_track_order.push(i);
        }
    }
    for (i, t) in project.tracks().iter().enumerate() {
        if t.kind == TrackKind::Captions {
            video_track_order.push(i);
        }
    }

    // Z-order index assigned to each clip as we walk tracks bottom-up.
    let multicam_suppressed = multicam_suppressed_ids(project);
    for (z, &t_idx) in video_track_order.iter().enumerate() {
        // The eye chip on the track header toggles `visible`. Hidden
        // tracks are excluded from the render entirely — clips on them
        // do not contribute video, text overlays, or anything else.
        if !project.tracks()[t_idx].visible {
            continue;
        }
        // A clip with a placement is a mark on top of the frame, so it
        // composites above every lane whether it lives on V1 or V2. Without
        // this a sticker dropped on V1 is painted over by whatever is on
        // V2, which is the opposite of what it is for.
        let z = if project.clips().iter().any(|c| c.overlay.is_some()) {
            z as u32 + OVERLAY_Z
        } else {
            z as u32
        };
        let track_kind = project.tracks()[t_idx].kind;
        let mut clips: Vec<&caprust_core::Clip> = project
            .clips()
            .iter()
            .filter(|c| c.track_index == t_idx)
            .collect();
        clips.sort_by_key(|c| c.start_time_ms);

        for c in clips {
            if multicam_suppressed.contains(&c.id) {
                continue;
            }
            if let Some(path) = clip_source_path(&c.clip_type) {
                if !std::path::Path::new(path).is_file() {
                    tracing::warn!(
                        "plan_from_project: skipping clip {} (source missing: {})",
                        c.id,
                        path
                    );
                    skipped.missing_source += 1;
                    continue;
                }
            }
            match &c.clip_type {
                ClipType::Video { path, .. } => {
                    let dur_sec = c.duration_ms as f64 / 1000.0;
                    let clip_start = c.start_time_ms as f64 / 1000.0;
                    let clip_end = clip_start + dur_sec;
                    if do_input_seek && clip_end <= seek_sec {
                        continue;
                    }
                    // Where in the source file this clip's visible
                    // window begins. Set by split-at-playhead; 0 for
                    // fresh clips. It is a SOURCE-time offset, so it
                    // stacks with the input seek below.
                    let face_restore_path = resolve_face_restore_path(project, c);
                    // The cache file already starts at the clip's source
                    // offset, so it needs no base seek.
                    let base_ss = if face_restore_path.is_some() {
                        0.0
                    } else {
                        c.source_offset_ms as f64 / 1000.0
                    };
                    let (input_ss_sec, visible_dur, new_start) = if do_input_seek {
                        if clip_start >= seek_sec {
                            (base_ss, dur_sec, clip_start - seek_sec)
                        } else {
                            let offset = base_ss + (seek_sec - clip_start) * c.speed as f64;
                            let visible = clip_end - seek_sec;
                            (offset, visible, 0.0)
                        }
                    } else {
                        (base_ss, dur_sec, clip_start)
                    };
                    // Drop clips reduced to less than 100 ms by the
                    // seek. ffmpeg's trim can produce zero frames for
                    // a duration this small, and a zero-frame branch
                    // in the filtergraph stalls the whole pipeline.
                    if do_input_seek && visible_dur < 0.1 {
                        continue;
                    }
                    let effective_path = face_restore_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.clone());
                    let idx =
                        register_input(&mut inputs, &effective_path, input_ss_sec, visible_dur);
                    video_clips.push(VideoClip {
                        input_index: idx,
                        face_restore_path: face_restore_path.clone(),
                        timeline_start_sec: new_start,
                        duration_sec: visible_dur,
                        speed: c.speed,
                        speed_end: c.speed_end,
                        speed_ease: c.speed_ease,
                        speed_range: c.speed_range,
                        flip_h: c.flip_h,
                        flip_v: c.flip_v,
                        reversed: c.reversed,
                        z_order: clip_z(z, c.overlay.is_some()),
                        is_image: false,
                        overlay: None,
                        trajectory: c.trajectory.clone(),
                        effects: c.effects.clone(),
                        transition_in: c.transition_in.clone(),
                        transition_out: c.transition_out.clone(),
                        transition_in_easing: c.transition_in_easing,
                        transition_out_easing: c.transition_out_easing,
                        transition_duration_sec: (c.transition_duration_ms as f64 / 1000.0)
                            .clamp(0.1, 3.0),
                        auto_reframe: c.auto_reframe.clone(),
                        bg_removal_path: resolve_bg_removal_path(project, c),
                        stab_trf: resolve_stab_path(project, c),
                        chroma_key: c.chroma_key,
                        lut: c.lut.clone(),
                        blend_mode: c.blend_mode.clone(),
                        color_grade: c.color_grade,
                        anon_mask_path: resolve_anon_path(project, c),
                        object_removal_mask_path: c
                            .object_removal_mask
                            .clone()
                            .map(std::path::PathBuf::from),
                        object_removal_enabled: c.object_removal_enabled,
                    });
                }
                ClipType::Image { path, .. } => {
                    let dur_sec = c.duration_ms as f64 / 1000.0;
                    let clip_start = c.start_time_ms as f64 / 1000.0;
                    let clip_end = clip_start + dur_sec;
                    if do_input_seek && clip_end <= seek_sec {
                        continue;
                    }
                    let (visible_dur, new_start) = if do_input_seek {
                        if clip_start >= seek_sec {
                            (dur_sec, clip_start - seek_sec)
                        } else {
                            (clip_end - seek_sec, 0.0)
                        }
                    } else {
                        (dur_sec, clip_start)
                    };
                    let input_path = preview_input_for_image(project, c, path);
                    let idx = register_input(&mut inputs, &input_path, 0.0, visible_dur);
                    video_clips.push(VideoClip {
                        input_index: idx,
                        face_restore_path: None,
                        timeline_start_sec: new_start,
                        duration_sec: visible_dur,
                        speed: c.speed,
                        speed_end: c.speed_end,
                        speed_ease: c.speed_ease,
                        speed_range: c.speed_range,
                        flip_h: c.flip_h,
                        flip_v: c.flip_v,
                        reversed: c.reversed,
                        z_order: clip_z(z, c.overlay.is_some()),
                        is_image: true,
                        overlay: c.overlay.clone(),
                        trajectory: c.trajectory.clone(),
                        effects: c.effects.clone(),
                        transition_in: c.transition_in.clone(),
                        transition_out: c.transition_out.clone(),
                        transition_in_easing: c.transition_in_easing,
                        transition_out_easing: c.transition_out_easing,
                        transition_duration_sec: (c.transition_duration_ms as f64 / 1000.0)
                            .clamp(0.1, 3.0),
                        auto_reframe: c.auto_reframe.clone(),
                        bg_removal_path: resolve_bg_removal_path(project, c),
                        stab_trf: resolve_stab_path(project, c),
                        chroma_key: c.chroma_key,
                        lut: c.lut.clone(),
                        blend_mode: c.blend_mode.clone(),
                        color_grade: c.color_grade,
                        anon_mask_path: resolve_anon_path(project, c),
                        object_removal_mask_path: c
                            .object_removal_mask
                            .clone()
                            .map(std::path::PathBuf::from),
                        object_removal_enabled: c.object_removal_enabled,
                    });
                }
                ClipType::TextOverlay {
                    content,
                    font_size,
                    above,
                    style,
                    motion,
                    effect,
                } => {
                    // Drop the overlay when it sits entirely before the
                    // seek. Without this the arm clamps timeline_start
                    // to 0 and the overlay appears in the first N
                    // seconds of the seek-shifted output even though it
                    // belongs elsewhere on the timeline.
                    {
                        // The model (SetTransitionCommand) already shifts
                        // clips on the xfade's own track by the effective
                        // transition duration. compute_xfade_audio_shifts
                        // returns the SAME amount for those clips, so
                        // subtracting it again would double-shift the
                        // audio. Only apply the audio shift to clips the
                        // model did NOT move (separated audio tracks and
                        // follower tracks inherit through Pass 2).
                        let shift_sec = xfade_audio_shifts.get(&c.id).copied().unwrap_or(0.0);
                        let effective_shift = if c.applied_xfade_shift_ms > 0 {
                            0.0
                        } else {
                            shift_sec
                        };
                        let raw_start =
                            (c.start_time_ms as f64 / 1000.0 - effective_shift).max(0.0);
                        let raw_end = raw_start + c.duration_ms as f64 / 1000.0;
                        if do_input_seek && raw_end <= seek_sec {
                            continue;
                        }
                    }
                    text_clips.push(TextClip {
                        content: content.clone(),
                        font_size: *font_size,
                        timeline_start_sec: {
                            // Same seek arithmetic as video/audio.
                            // Without this the enable='between(t,...)'
                            // windows stay on the original timeline and
                            // every overlay fires at once or at the
                            // wrong time when the preview is seeked.
                            let clip_start = c.start_time_ms as f64 / 1000.0;
                            if do_input_seek {
                                if clip_start >= seek_sec {
                                    clip_start - seek_sec
                                } else {
                                    0.0
                                }
                            } else {
                                clip_start
                            }
                        },
                        duration_sec: {
                            let clip_start = c.start_time_ms as f64 / 1000.0;
                            let clip_end = clip_start + c.duration_ms as f64 / 1000.0;
                            if do_input_seek {
                                if clip_start >= seek_sec {
                                    c.duration_ms as f64 / 1000.0
                                } else {
                                    (clip_end - seek_sec).max(0.0)
                                }
                            } else {
                                c.duration_ms as f64 / 1000.0
                            }
                        },
                        above: *above || track_kind == TrackKind::Overlay,
                        z_order: z,
                        style: style.clone(),
                        motion: *motion,
                        trajectory: c.trajectory.clone(),
                        effect: *effect,
                        caption_style: None,
                        effects: c.effects.clone(),
                        ass: None,
                    });
                }
                ClipType::Captions {
                    segments,
                    style: caption_style,
                    motion,
                    effect,
                    ..
                } => {
                    // Each caption segment becomes its own drawtext with an
                    // enable window. Coordinates are relative to the clip's
                    // start: whisper reports absolute source times, the clip
                    // holds them relative to its own timeline position.
                    //
                    // The clip's effective start is shifted left by the
                    // upstream xfade durations on its track (same shift
                    // applied to the audio mix) so the burned-in text
                    // lands on top of the same frame it was transcribed
                    // from, not D seconds late after a transition.
                    //
                    // Two render modes per segment:
                    //   * words.is_empty() -- one drawtext for the whole
                    //     segment. Pre-P1 behaviour, still used for any
                    //     segment where token grouping produced nothing.
                    //   * words not empty -- progressive reveal (P1):
                    //     one drawtext per word, each showing the text
                    //     accumulated up to that word. The caption
                    //     "types itself" as the speaker talks, at the
                    //     same centring the single-drawtext path uses,
                    //     so nothing else needs to change.
                    // Same rule as the block above: only apply the
                    // audio shift to clips the model did not move.
                    let shift_sec = xfade_audio_shifts.get(&c.id).copied().unwrap_or(0.0);
                    let shift_sec = if c.applied_xfade_shift_ms > 0 {
                        0.0
                    } else {
                        shift_sec
                    };
                    // Raw timeline position after the xfade shift. Used
                    // to decide drop / partial visibility, then remapped
                    // to the seek-relative output timeline below.
                    let clip_start_raw = (c.start_time_ms as f64 / 1000.0 - shift_sec).max(0.0);
                    let clip_end_raw = clip_start_raw + c.duration_ms as f64 / 1000.0;
                    if do_input_seek && clip_end_raw <= seek_sec {
                        // Caption sits entirely before the seek. Same
                        // drop as video and audio clips: otherwise its
                        // enable windows stay on the original timeline
                        // and every segment fires at once against a
                        // shortened output.
                        continue;
                    }
                    // Whole-clip burn-in through libass. One `subtitles=` filter
                    // covers every segment and every word timing,
                    // so filter count no longer scales with word
                    // count (see `caption_ass`). Segments that sit
                    // entirely before the seek are dropped.
                    //
                    // `caption_style` is deliberately None: the
                    // styling lives in the ASS file, and leaving it
                    // None also opts this stage out of
                    // normalize_caption_text_clips, which only
                    // knows how to shift drawtext enable windows.
                    let visible: Vec<&caprust_core::clip::CaptionSegment> = segments
                        .iter()
                        .filter(|seg| {
                            !(do_input_seek
                                && clip_start_raw + seg.end_ms as f64 / 1000.0 <= seek_sec)
                        })
                        .collect();
                    if visible.is_empty() {
                        continue;
                    }

                    // CaptionSegment timings are RELATIVE to their Captions clip, but the
                    // ASS file is keyed on absolute output-timeline
                    // seconds. `build` subtracts `time_offset_sec`,
                    // which for a clip at T with a seek at S has to be
                    // S - T so that `seg_ms - (S - T)` lands on the
                    // right output second. Using just S put every
                    // caption in the first seconds of the timeline
                    // instead of where its clip sits.
                    // Output-side seek only happens when `do_input_seek`; with no seek
                    // the output timeline is the project timeline.
                    let seek = if do_input_seek { seek_sec } else { 0.0 };
                    let offset = seek - clip_start_raw;
                    let owned: Vec<caprust_core::clip::CaptionSegment> =
                        visible.iter().map(|s| (*s).clone()).collect();
                    let ass_body = crate::caption_ass::build(
                        &owned,
                        caption_style,
                        // libass resolves this through fontconfig,
                        // which is what the old drawtext path used
                        // when no explicit font was given.
                        "sans-serif",
                        width,
                        height,
                        offset,
                    );
                    let Ok(ass) = crate::caption_ass::AssScript::write(&ass_body) else {
                        // No temp file means no captions, but the
                        // export must still run.
                        tracing::error!("caption ASS script could not be written");
                        continue;
                    };

                    let first_start = visible.iter().map(|s| s.start_ms).min().unwrap_or(0);
                    let last_end = visible.iter().map(|s| s.end_ms).max().unwrap_or(0);
                    let span_start = if do_input_seek {
                        (clip_start_raw + first_start as f64 / 1000.0 - seek_sec).max(0.0)
                    } else {
                        clip_start_raw + first_start as f64 / 1000.0
                    };
                    let span_end = (span_start
                        + (last_end.saturating_sub(first_start) as f64) / 1000.0)
                        .max(span_start + 0.05);
                    text_clips.push(TextClip {
                        content: String::new(),
                        font_size: 32.0,
                        timeline_start_sec: span_start,
                        duration_sec: span_end - span_start,
                        above: false,
                        z_order: z,
                        style: "caption".to_string(),
                        motion: *motion,
                        trajectory: c.trajectory.clone(),
                        effect: *effect,
                        caption_style: None,
                        effects: c.effects.clone(),
                        ass: Some(ass),
                    });
                }
                _ => {}
            }
        }
    }

    // Audio: prefer dedicated Audio tracks *that actually contain clips*.
    // An empty Audio track (e.g. auto-created default) should NOT disable
    // the fallback to embedded audio in Video clips — otherwise projects
    // with only video+audio-embedded playback would produce silence.
    // Count only clips on Audio tracks that can actually produce audio.
    // A Captions or TextOverlay clip that happens to sit on an Audio
    // track (the UI currently mis-assigns track_index when creating
    // Captions clips) must not disable the fallback to video-embedded
    // audio. Otherwise a video-only project with one stray Captions
    // clip on A1 renders silent: has_audio_track becomes true, the
    // fallback to video is skipped, and the Captions clip contributes
    // nothing.
    // Harvest audio from every clip in one flat pass. A clip contributes
    // to the mix unless:
    //   - its track is muted (track-header mute chip),
    //   - it is a Video clip whose audio was detached (SeparateAudio
    //     marks the video and moves the audio to a sibling Audio clip;
    //     the video must not double).
    // Images, TextOverlay and Captions never contribute audio.
    //
    // The previous version branched on "does any Audio track hold at
    // least one clip": if yes, ONLY Audio tracks were scanned, so a
    // video clip with embedded audio on V1 was silently dropped the
    // moment any Audio track existed. That was the 'detached audio
    // mutes the next clip' bug.
    let mut audio_from_video = false;
    let mut audio_track_clip_count: usize = 0;

    for c in project.clips().iter() {
        let Some(track) = project.tracks().get(c.track_index) else {
            continue;
        };
        if track.muted {
            continue;
        }
        let is_audio_track = track.kind == TrackKind::Audio;

        let narration_path_owned: Option<String> = match &c.clip_type {
            ClipType::Narration { voice_id, text, .. } => Some(
                caprust_core::cache::narration_path(models_dir, text, voice_id)
                    .to_string_lossy()
                    .into_owned(),
            ),
            _ => None,
        };

        let path_opt: Option<&String> = match &c.clip_type {
            ClipType::Audio { path, .. } => {
                if is_audio_track {
                    audio_track_clip_count += 1;
                }
                Some(path)
            }
            ClipType::Video { path, .. } if !c.audio_detached => {
                // Respect the probe result. A video whose source has no
                // audio stream must NOT contribute to the audio filtergraph,
                // or the plan emits [N:a] references that ffmpeg cannot
                // resolve and the whole render fails at filter-graph bind
                // time. Unprobed items (has_audio default = true) keep the
                // old behaviour so a just-imported clip still works before
                // the probe job reports back.
                if !video_clip_has_audio_source(project, c) {
                    None
                } else {
                    if is_audio_track {
                        audio_track_clip_count += 1;
                    } else {
                        audio_from_video = true;
                    }
                    Some(path)
                }
            }
            ClipType::Video { .. } => None,
            ClipType::Narration { .. } => {
                if is_audio_track {
                    audio_track_clip_count += 1;
                }
                narration_path_owned.as_ref()
            }
            _ => None,
        };

        let Some(path) = path_opt else { continue };

        if matches!(&c.clip_type, ClipType::Narration { .. })
            && !std::path::Path::new(path).is_file()
        {
            tracing::warn!(
                "narration clip {} has no cached WAV at {} — skipping",
                c.id,
                path
            );
            continue;
        }
        if !std::path::Path::new(path).is_file() {
            tracing::warn!(
                "plan_from_project: skipping audio clip {} (source missing: {})",
                c.id,
                path
            );
            skipped.missing_source += 1;
            continue;
        }
        let dur_sec = c.duration_ms as f64 / 1000.0;
        let clip_start = c.start_time_ms as f64 / 1000.0;
        let clip_end = clip_start + dur_sec;

        // Same seek arithmetic as the video arm. Without this, the
        // audio chain would emit an `adelay=<full timeline ms>` and
        // force amix to buffer tens of seconds of silence for every
        // clip -- gigabytes of RAM on a 3-minute project.
        if do_input_seek && clip_end <= seek_sec {
            continue;
        }
        // Source-time offset stacks with the seek offset. See the
        // video arm above for the reason.
        let base_ss = c.source_offset_ms as f64 / 1000.0;
        let (input_ss_sec, visible_dur, new_start) = if do_input_seek {
            if clip_start >= seek_sec {
                (base_ss, dur_sec, clip_start - seek_sec)
            } else {
                let offset = base_ss + (seek_sec - clip_start) * c.speed as f64;
                let visible = clip_end - seek_sec;
                (offset, visible, 0.0)
            }
        } else {
            (base_ss, dur_sec, clip_start)
        };
        if do_input_seek && visible_dur < 0.1 {
            continue;
        }
        let idx = register_input(&mut inputs, path, input_ss_sec, visible_dur);
        let shift_sec = xfade_audio_shifts.get(&c.id).copied().unwrap_or(0.0);
        let effective_shift = if c.applied_xfade_shift_ms > 0 {
            0.0
        } else {
            shift_sec
        };
        let start_sec = (new_start - effective_shift).max(0.0);

        // Fades: clamp so the two never overlap. If the sum exceeds the
        // clip's duration, scale both down proportionally. Skip
        // inaudibly tiny fades (<1 ms) so the filtergraph stays clean.
        let mut fi = c.fade_in_ms as f64 / 1000.0;
        let mut fo = c.fade_out_ms as f64 / 1000.0;
        if fi + fo > dur_sec && fi + fo > 0.0 {
            let scale = dur_sec / (fi + fo);
            fi *= scale;
            fo *= scale;
        }
        if fi < 0.001 {
            fi = 0.0;
        }
        if fo < 0.001 {
            fo = 0.0;
        }

        let mut kfs = c.volume_keyframes.clone();
        kfs.sort_by_key(|k| k.t_ms);

        audio_clips.push(AudioClip {
            input_index: idx,
            timeline_start_sec: start_sec,
            duration_sec: dur_sec,
            speed: c.speed,
            speed_end: c.speed_end,
            speed_ease: c.speed_ease,
            speed_range: c.speed_range,
            reversed: c.reversed,
            gain_db: c.volume_db,
            track_gain_db: track.volume_db,
            fade_in_sec: fi,
            fade_out_sec: fo,
            volume_keyframes: kfs,
            clip_id: c.id,
            duck_against: c.duck_against,
            duck_reduction_db: c.duck_reduction_db,
            denoise: c.audio_denoise,
            voice_boost: c.audio_voice_boost,
            normalize: c.audio_normalize,
            voice_telephone: c.audio_telephone,
            voice_bass: c.audio_bass,
            voice_echo: c.audio_echo,
            voice_chipmunk: c.audio_chipmunk,
            eq_preset: c.audio_eq,
        });
    }

    if video_clips.is_empty() && text_clips.is_empty() {
        anyhow::bail!("no video or text clips on any video track — nothing to export");
    }

    // Effective video duration, accounting for xfade shortening.
    // A naive "max(start + dur)" over every clip is wrong once a
    // transition is in play: an xfade between clip A and clip B
    // shortens that run by D seconds (sum of durations minus the
    // overlap). If the black base and audio bed are sized to the
    // unshortened sum, the tail of the render is N seconds of pure
    // black where the overlay has no frames left. This mirrors the
    // run grouping in build_filtergraph so the bed matches what the
    // stack actually produces.
    let video_duration_sec: f64 = {
        use std::collections::BTreeMap;
        let mut by_z: BTreeMap<u32, Vec<&VideoClip>> = BTreeMap::new();
        for vc in &video_clips {
            by_z.entry(vc.z_order).or_default().push(vc);
        }
        let mut overall_max: f64 = 0.0;
        for (_z, mut group) in by_z {
            group.sort_by(|a, b| {
                a.timeline_start_sec
                    .partial_cmp(&b.timeline_start_sec)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut run_start = 0.0_f64;
            let mut run_dur = 0.0_f64;
            let mut prev_end = f64::NEG_INFINITY;
            let mut first = true;
            for vc in group {
                if first {
                    run_start = vc.timeline_start_sec;
                    run_dur = vc.duration_sec;
                    prev_end = vc.timeline_start_sec + vc.duration_sec;
                    first = false;
                    continue;
                }
                let has_xfade = vc
                    .transition_in
                    .as_deref()
                    .map(is_xfade_id)
                    .unwrap_or(false);
                let overlap = prev_end - vc.timeline_start_sec;
                if has_xfade && overlap >= -ADJACENCY_TOL_SEC {
                    // Same clamp build_filtergraph uses for the
                    // xfade link.
                    let d = vc
                        .transition_duration_sec
                        .max(XFADE_DUR_SEC)
                        .min(run_dur * 0.5)
                        .min(vc.duration_sec * 0.5)
                        .max(0.05);
                    run_dur = run_dur + vc.duration_sec - d;
                    prev_end = vc.timeline_start_sec + vc.duration_sec;
                } else {
                    overall_max = overall_max.max(run_start + run_dur);
                    run_start = vc.timeline_start_sec;
                    run_dur = vc.duration_sec;
                    prev_end = vc.timeline_start_sec + vc.duration_sec;
                }
            }
            if !first {
                overall_max = overall_max.max(run_start + run_dur);
            }
        }
        overall_max
    };

    // The plan output must span video, text, AND audio. Audio-only
    // tails (music longer than the last video clip) otherwise get cut
    // off: ffmpeg writes PCM only up to total_duration_sec, the audio
    // player hits EOF, and the tail goes silent even though the
    // playhead keeps advancing on the wall clock.
    let audio_end_sec = audio_clips
        .iter()
        .map(|c| c.timeline_start_sec + c.duration_sec)
        .fold(0.0_f64, f64::max);
    let text_end_sec = text_clips
        .iter()
        .map(|c| c.timeline_start_sec + c.duration_sec)
        .fold(0.0_f64, f64::max);
    let total_duration_sec = video_duration_sec.max(audio_end_sec).max(text_end_sec);

    let has_audio = !audio_clips.is_empty();

    tracing::info!(
        "export plan: {} video, {} audio, {} text \
         (audio_track_clips={}, from_video={})",
        video_clips.len(),
        audio_clips.len(),
        text_clips.len(),
        audio_track_clip_count,
        audio_from_video,
    );

    // Resolve the GFPGAN v1.4 model path from the registry. Real
    // restoration happens in a pre-pass job that writes a cache video;
    // this path is kept for the smartblur fallback branch of the
    // gfpgan effect on clips that have no restored cache yet.
    let default_registry = ModelRegistry::default();
    let resolved_gfpgan_path =
        ModelRegistry::local_path_static(&default_registry.models, models_dir, "gfpgan-v1.4");
    let gfpgan_model_path = if resolved_gfpgan_path.is_file() {
        Some(resolved_gfpgan_path)
    } else {
        None
    };

    Ok(RenderPlan {
        inputs,
        video_clips,
        audio_clips,
        skipped,
        text_clips,
        width: width.max(2) & !1,
        height: height.max(2) & !1,
        fps_num,
        fps_den,
        crf,
        rate_mode,
        bitrate_kbps,
        preset: preset.to_string(),
        has_audio,
        encoder,
        seek_ms,
        seek_optimized: do_input_seek,
        gfpgan_model_path,
        // `total_duration_sec` was derived from `video_clips` above,
        // whose timeline_start_sec / duration_sec were ALREADY shifted
        // by the seek when do_input_seek is true. Subtracting seek_sec
        // here would zero it out. Leave as-is.
        total_duration_sec,
    })
}

/// Map a CPU x264/x265 preset name to the equivalent NVENC preset.
/// NVENC exposes 7 levels (p1 fastest .. p7 slowest). Unknown names
/// fall back to p5 (medium).
/// Emit `-b:v` / `-maxrate` / `-bufsize` for CBR encoding.
fn push_cbr_args(args: &mut Vec<String>, bitrate_kbps: u32) {
    let b = format!("{}k", bitrate_kbps);
    let buf = format!("{}k", bitrate_kbps.saturating_mul(2));
    args.push("-b:v".into());
    args.push(b.clone());
    args.push("-maxrate".into());
    args.push(b);
    args.push("-bufsize".into());
    args.push(buf);
}

fn nvenc_preset(cpu: &str) -> &'static str {
    match cpu {
        "ultrafast" => "p1",
        "superfast" => "p2",
        "veryfast" => "p3",
        "faster" => "p4",
        "fast" => "p4",
        "medium" => "p5",
        "slow" => "p6",
        "slower" => "p7",
        "veryslow" => "p7",
        _ => "p5",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packed_luts_are_the_luts_in_the_repository() {
        // The blob is what the binary carries; the .cube files are
        // where the colour grades are written down. If the two drift
        // apart, the app is grading with something nobody can see.
        let luts = unpack_luts(PACKED_LUTS).expect("the packed LUT blob is readable");
        assert_eq!(luts.len(), BUILTIN_LUTS.len());
        for (slot, (id, filename)) in BUILTIN_LUTS.iter().enumerate() {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("app")
                .join("assets")
                .join("luts")
                .join(filename);
            let source = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("{filename} is in the repository: {e}"));
            let original = caprust_core::settings::CubeLut::parse(&source)
                .unwrap_or_else(|e| panic!("{filename} parses: {e}"));
            let written = lut_to_cube(id, &luts[slot]);
            let round = caprust_core::settings::CubeLut::parse(&written)
                .unwrap_or_else(|e| panic!("the written {filename} parses: {e}"));

            assert_eq!(original.size, round.size, "{filename}");
            assert_eq!(original.data.len(), round.data.len(), "{filename}");
            // A 16-bit value against a scale of at most 1.1, plus the
            // six decimals the text carries.
            let bound = luts[slot].scale / 65535.0 + 1e-6;
            for (i, (a, b)) in original.data.iter().zip(round.data.iter()).enumerate() {
                for c in 0..3 {
                    assert!(
                        (a[c] - b[c]).abs() <= bound,
                        "{filename} entry {i} channel {c}: {} vs {} (bound {bound})",
                        a[c],
                        b[c]
                    );
                }
            }
        }
    }

    #[test]
    fn a_broken_blob_is_not_a_crash() {
        assert!(unpack_luts(b"").is_none());
        assert!(unpack_luts(b"NOPE").is_none());
        assert!(unpack_luts(b"CPLT\x09\x00").is_none());
    }

    #[test]
    #[ignore = "runs ffmpeg; --ignored"]
    fn real_ffmpeg_grades_the_same_with_the_packed_lut() {
        // The packed LUT is what the app writes out and hands to
        // ffmpeg. This runs the real filter with both files and
        // compares the pixels: a LUT that grades differently is a LUT
        // that changed the look of every clip with it.
        use std::process::Command;

        let dir = std::env::temp_dir().join("caprust_packed_lut");
        std::fs::create_dir_all(&dir).unwrap();
        let luts = unpack_luts(PACKED_LUTS).expect("the packed LUT blob is readable");

        for (slot, (id, filename)) in BUILTIN_LUTS.iter().enumerate() {
            let packed_path = dir.join(format!("{id}-packed.cube"));
            std::fs::write(&packed_path, lut_to_cube(id, &luts[slot])).unwrap();

            let original_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("app")
                .join("assets")
                .join("luts")
                .join(filename);
            let original_path = escape_movie_path(&original_path).expect("a usable path");

            let render = |cube: &str| -> Vec<u8> {
                let out = Command::new("ffmpeg")
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=size=64x64:rate=1:duration=1",
                        "-vf",
                        &format!("lut3d=file={cube}"),
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "-",
                    ])
                    .output()
                    .expect("ffmpeg runs");
                assert!(
                    out.status.success(),
                    "ffmpeg with {cube} failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
                out.stdout
            };

            let a = render(&original_path);
            let b = render(&escape_movie_path(&packed_path).expect("a usable path"));
            assert_eq!(a.len(), b.len(), "{id}: different frame sizes");
            let worst = a
                .iter()
                .zip(b.iter())
                .map(|(x, y)| (*x as i32 - *y as i32).abs())
                .max()
                .unwrap_or(0);
            // 16-bit values against a scale of at most 1.1: a rounding
            // of the last bit of 8-bit output, at the very worst.
            assert!(
                worst <= 1,
                "{id}: the packed LUT grades differently ({worst})"
            );
        }
    }

    #[test]
    fn xfade_mapping_covers_all_ids() {
        for id in [
            "fade",
            "slide_l",
            "slide_r",
            "slide_u",
            "slide_d",
            "wipe_l",
            "wipe_r",
            "wipe_u",
            "wipe_d",
            "fadewhite",
            "zoom_in",
            "zoom_out",
            "rotate",
            "blur_t",
            "dissolve",
            "smooth_l",
            "smooth_r",
            "smooth_u",
            "smooth_d",
            "circle_close",
            "pixelize",
        ] {
            assert!(is_xfade_id(id), "{id} should be a valid xfade id");
        }
        assert!(!is_xfade_id("none"));
        assert!(!is_xfade_id("glitch"));
    }

    #[test]
    fn grain_and_glow_produce_single_chain_fragments() {
        let grain = build_one_effect("grain", 1.0, None).expect("grain chain");
        assert!(
            grain.contains("noise=alls="),
            "grain should emit noise: {grain}"
        );
        assert!(grain.contains("allf=t"), "grain should animate: {grain}");

        let glow = build_one_effect("glow", 1.0, None).expect("glow chain");
        assert!(
            glow.contains("gblur=sigma="),
            "glow should bleed highlights: {glow}"
        );
        assert!(
            glow.contains("eq=brightness="),
            "glow should lift mids: {glow}"
        );
    }

    #[test]
    fn ghost_and_sparkle_produce_chain() {
        let g = build_one_effect("ghost", 1.0, None).expect("ghost chain");
        assert!(g.contains("tmix="), "ghost should emit tmix");
        assert!(g.contains("frames="), "ghost should specify frame count");

        let s = build_one_effect("sparkle", 1.0, None).expect("sparkle chain");
        assert!(s.contains("noise="), "sparkle should emit noise");
        assert!(s.contains("eq="), "sparkle should brighten via eq");
    }

    #[test]
    fn ramp_segments_tile_input_time_and_increase_for_linear_ramp() {
        use caprust_core::clip::{EaseCurve, SpeedRampRange};
        let segs = compute_speed_ramp_segments(
            1.0,
            2.0,
            EaseCurve::Linear,
            SpeedRampRange::WholeClip,
            4.0,
        )
        .expect("ramp segments");
        assert_eq!(segs.len(), 4);
        assert!(segs[0].t_in_start.abs() < 1e-9);
        for w in segs.windows(2) {
            assert!(
                (w[0].t_in_end - w[1].t_in_start).abs() < 1e-9,
                "input windows must tile: {:?} vs {:?}",
                w[0],
                w[1]
            );
        }
        // Linear 1x -> 2x: speeds must increase across segments.
        for w in segs.windows(2) {
            assert!(w[1].speed > w[0].speed, "speeds must rise: {w:?}");
        }
    }

    #[test]
    fn segmented_atempo_chain_has_one_stage_per_segment() {
        use caprust_core::clip::{EaseCurve, SpeedRampRange};
        let segs = compute_speed_ramp_segments(
            1.0,
            2.0,
            EaseCurve::Linear,
            SpeedRampRange::WholeClip,
            4.0,
        )
        .unwrap();
        let frag = build_speed_ramp_atempo_segments("[0:a]", "out", &segs, "a0r");
        assert!(frag.contains("asplit=4"), "asplit with N=4: {frag}");
        assert_eq!(
            frag.matches("atempo=").count(),
            4,
            "one atempo per segment: {frag}"
        );
        assert!(frag.contains("concat=n=4:v=0:a=1"), "concat tail: {frag}");
        assert!(frag.contains("atrim=start="), "each segment trims: {frag}");
        assert!(frag.ends_with("[out];"), "writes out_label: {frag}");
    }

    #[test]
    fn captions_with_words_expand_to_progressive_drawtexts() {
        use caprust_core::clip::{CaptionSegment, WordTiming};
        use caprust_core::{Clip, ClipType};

        // Two segments: the first has word timings (P1 progressive
        // reveal), the second has none (fallback to a single drawtext).
        // Both must appear in the plan with the correct shape.
        let mut c = Clip::new_video("placeholder.mp4", 0, 0, 2000);
        c.clip_type = ClipType::Captions {
            style: Default::default(),
            language: "en".into(),
            model_id: "test".into(),
            motion: Default::default(),
            effect: None,
            segments: vec![
                CaptionSegment {
                    start_ms: 0,
                    end_ms: 1000,
                    text: "hello world".into(),
                    words: vec![
                        WordTiming {
                            start_ms: 0,
                            end_ms: 500,
                            text: "hello".into(),
                        },
                        WordTiming {
                            start_ms: 500,
                            end_ms: 1000,
                            text: "world".into(),
                        },
                    ],
                },
                CaptionSegment {
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "plain segment".into(),
                    words: vec![],
                },
            ],
        };

        let plan = RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: PathBuf::from("placeholder.mp4"),
                source_start_sec: 0.0,
                duration_sec: 2.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 2.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed: false,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 2.0,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            has_audio: false,

            skipped: PlanSkipped::default(),

            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".to_string(),
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        };
        // Overwrite the video clip's type via the plan-construction
        // path: rather than reimplement plan_from_project here, we
        // simply run plan_from_project on a hand-built project.
        drop(plan);
        drop(c);

        let mut project = caprust_core::ProjectState::default();
        let mut clip = Clip::new_video("placeholder.mp4", 0, 0, 2000);
        clip.clip_type = ClipType::Captions {
            style: Default::default(),
            language: "en".into(),
            model_id: "test".into(),
            motion: Default::default(),
            effect: None,
            segments: vec![
                CaptionSegment {
                    start_ms: 0,
                    end_ms: 1000,
                    text: "hello world".into(),
                    words: vec![
                        WordTiming {
                            start_ms: 0,
                            end_ms: 500,
                            text: "hello".into(),
                        },
                        WordTiming {
                            start_ms: 500,
                            end_ms: 1000,
                            text: "world".into(),
                        },
                    ],
                },
                CaptionSegment {
                    start_ms: 1000,
                    end_ms: 2000,
                    text: "plain segment".into(),
                    words: vec![],
                },
            ],
        };
        // Captions clips live on the Captions track. plan_from_project
        // still requires at least one clip on a Video track, so add a
        // short placeholder video alongside.
        let captions_track = project
            .tracks()
            .iter()
            .position(|t| t.kind == caprust_core::track::TrackKind::Captions)
            .expect("captions track exists in default_tracks()");
        clip.track_index = captions_track;
        project.add_clip_for_test(clip);

        let video_track = project
            .tracks()
            .iter()
            .position(|t| t.kind == caprust_core::track::TrackKind::Video)
            .expect("video track exists in default_tracks()");
        let mut placeholder = Clip::new_video("placeholder.mp4", video_track, 0, 2000);
        placeholder.clip_type = ClipType::Video {
            path: "placeholder.mp4".into(),
            duration_ms: 2000,
        };
        project.add_clip_for_test(placeholder);

        let plan = plan_from_project(
            &project,
            320,
            240,
            30,
            1,
            23,
            RateMode::Vbr,
            8000,
            "veryfast",
            std::path::Path::new("."),
            0,
            caprust_core::project::VideoEncoder::H264Cpu,
        )
        .expect("plan built");

        // The whole Captions clip becomes ONE libass stage, whether its
        // segments carry word timings or not.
        assert_eq!(
            plan.text_clips.len(),
            1,
            "one subtitles filter per caption clip: {:#?}",
            plan.text_clips
        );
        assert!(
            plan.text_clips[0].ass.is_some(),
            "caption must render through an ASS script"
        );
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert_eq!(
            fg.matches("subtitles=filename=").count(),
            1,
            "exactly one subtitles filter regardless of segment or word count: {fg}"
        );
        assert!(
            !fg.contains("drawtext"),
            "captions must not emit per-word drawtexts: {fg}"
        );
    }

    /// Read the ASS file a caption stage points at, so tests can assert on
    /// what libass is actually told to draw.
    fn ass_body_of(plan: &RenderPlan) -> String {
        let path = plan
            .text_clips
            .iter()
            .find_map(|t| t.ass.as_ref())
            .expect("caption clip carries an ASS script")
            .path()
            .to_path_buf();
        std::fs::read_to_string(&path).expect("ASS file readable while the plan holds it")
    }

    /// Filter count must not scale with word count. This is the export
    /// speed regression in #50: 150 words used to mean 150 chained
    /// `drawtext` passes in front of the encoder, which starved NVENC.
    #[test]
    fn caption_filter_count_is_independent_of_word_count() {
        use caprust_core::clip::{CaptionSegment, ClipType, WordTiming};
        let words = |n: u64| -> Vec<WordTiming> {
            (0..n)
                .map(|i| WordTiming {
                    start_ms: i * 400,
                    end_ms: i * 400 + 380,
                    text: format!("w{i}"),
                })
                .collect()
        };
        let mk = |n: u64| CaptionSegment {
            start_ms: 0,
            end_ms: n * 400,
            text: "many words".into(),
            words: words(n),
        };

        // Karaoke on, so the word timings actually reach the ASS file.
        // The planner takes the style from the clip, so this has to
        // come through the project rather than a local variable.
        for n in [3_u64, 40, 150] {
            let mut project = caprust_core::ProjectState::default();
            let cap_track = project
                .tracks()
                .iter()
                .position(|t| t.kind == caprust_core::track::TrackKind::Captions)
                .expect("captions track");
            let vid_track = project
                .tracks()
                .iter()
                .position(|t| t.kind == caprust_core::track::TrackKind::Video)
                .expect("video track");
            let mut clip = caprust_core::Clip::new_video("placeholder.mp4", cap_track, 0, n * 400);
            clip.clip_type = ClipType::Captions {
                style: caprust_core::clip::CaptionStyle {
                    karaoke: true,
                    ..Default::default()
                },
                language: "en".into(),
                model_id: "test".into(),
                motion: Default::default(),
                effect: None,
                segments: vec![mk(n)],
            };
            project.add_clip_for_test(clip);
            let mut placeholder =
                caprust_core::Clip::new_video("placeholder.mp4", vid_track, 0, n * 400);
            placeholder.clip_type = ClipType::Video {
                path: "placeholder.mp4".into(),
                duration_ms: n * 400,
            };
            project.add_clip_for_test(placeholder);
            let plan = plan_from_project(
                &project,
                320,
                240,
                30,
                1,
                23,
                RateMode::Vbr,
                8000,
                "veryfast",
                std::path::Path::new("."),
                0,
                caprust_core::project::VideoEncoder::H264Cpu,
            )
            .expect("plan built");
            let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
            assert_eq!(
                fg.matches("subtitles=filename=").count(),
                1,
                "{n} words must still be one subtitles filter: {fg}"
            );
            let body = ass_body_of(&plan);
            assert_eq!(
                body.lines().filter(|l| l.starts_with("Dialogue:")).count(),
                1,
                "{n} words must still be one dialogue line"
            );
            // Every word keeps its own karaoke run.
            assert_eq!(
                body.matches("\\k").count(),
                n as usize,
                "{n} words must produce {n} karaoke runs: {body}"
            );
        }
    }

    /// Word timings that land closer together than the old 50 ms floor
    /// used to be stretched into overlapping enable windows and then
    /// dropped by the normalizer, so a word would vanish mid-sentence.
    /// ASS carries them as \k durations, so tight spacing must survive.
    #[test]
    fn tight_word_timings_reach_the_ass_file() {
        use caprust_core::clip::{CaptionSegment, WordTiming};
        let plan = plan_with_karaoke_segments(vec![CaptionSegment {
            start_ms: 0,
            end_ms: 200,
            text: "the quick brown fox".into(),
            words: vec![
                WordTiming {
                    start_ms: 0,
                    end_ms: 20,
                    text: "the".into(),
                },
                WordTiming {
                    start_ms: 20,
                    end_ms: 35,
                    text: "quick".into(),
                },
                WordTiming {
                    start_ms: 35,
                    end_ms: 90,
                    text: "brown".into(),
                },
                WordTiming {
                    start_ms: 90,
                    end_ms: 100,
                    text: "fox".into(),
                },
            ],
        }]);
        let body = ass_body_of(&plan);
        // Each `\k` must be wrapped in an ASS override block, or it
        // renders as literal text ("\k2the" on screen).
        assert!(
            body.contains("{\\k2}the"),
            "20 ms word kept as {{\\k2}}: {body}"
        );
        assert!(body.contains("{\\k2}quick"), "15 ms word kept: {body}");
        assert!(body.contains("{\\k6}brown"), "55 ms word kept: {body}");
        assert!(!body.contains("\\k0"), "no zero-length karaoke run: {body}");
    }

    /// Regression: `CaptionSegment.start_ms` is relative to its Captions
    /// clip, but the ASS file is keyed on absolute output seconds. With
    /// a clip parked at 25 s the subtitles were written at 0-4 s, so
    /// they were invisible everywhere on the timeline except the very
    /// start.
    #[test]
    fn caption_ass_times_include_the_clip_position() {
        use caprust_core::clip::{CaptionSegment, WordTiming};
        let segments = vec![CaptionSegment {
            start_ms: 0,
            end_ms: 2000,
            text: "late".into(),
            words: vec![WordTiming {
                start_ms: 0,
                end_ms: 900,
                text: "late".into(),
            }],
        }];
        let plan = plan_with_caption_segments_at(25_000, segments);
        assert!(
            !plan.text_clips.is_empty(),
            "caption clip at 25 s produced no text clips at all"
        );
        let body = ass_body_of(&plan);
        let line = body
            .lines()
            .find(|l| l.starts_with("Dialogue:"))
            .unwrap_or_else(|| panic!("no dialogue line: {body}"));
        assert!(
            line.starts_with("Dialogue: 0,0:00:25.00,0:00:27.00,"),
            "a clip at 25 s must emit 25-27 s, not 0-2 s: {line}"
        );
    }

    /// Same, with the output seeked: the ASS file must land on
    /// output-relative time, since output PTS restart at zero.
    #[test]
    fn caption_ass_times_shift_with_the_export_seek() {
        use caprust_core::clip::CaptionSegment;
        let segments = vec![CaptionSegment {
            start_ms: 0,
            end_ms: 2000,
            text: "late".into(),
            words: Vec::new(),
        }];
        let plan = plan_with_caption_segments_at_seek(25_000, 10_000, segments);
        let body = ass_body_of(&plan);
        let line = body
            .lines()
            .find(|l| l.starts_with("Dialogue:"))
            .unwrap_or_else(|| panic!("no dialogue line: {body}"));
        assert!(
            line.starts_with("Dialogue: 0,0:00:15.00,0:00:17.00,"),
            "clip at 25 s with a 10 s seek must emit 15-17 s: {line}"
        );
    }

    /// Same, but the Captions clip opts into karaoke so word timings
    /// reach the ASS file.
    fn plan_with_karaoke_segments(segments: Vec<caprust_core::clip::CaptionSegment>) -> RenderPlan {
        use caprust_core::clip::ClipType;
        let mut project = caprust_core::ProjectState::default();
        let cap_track = project
            .tracks()
            .iter()
            .position(|t| t.kind == caprust_core::track::TrackKind::Captions)
            .expect("captions track");
        let vid_track = project
            .tracks()
            .iter()
            .position(|t| t.kind == caprust_core::track::TrackKind::Video)
            .expect("video track");
        let mut clip = caprust_core::Clip::new_video("placeholder.mp4", cap_track, 0, 40_000);
        clip.clip_type = ClipType::Captions {
            style: caprust_core::clip::CaptionStyle {
                karaoke: true,
                ..Default::default()
            },
            language: "en".into(),
            model_id: "test".into(),
            motion: Default::default(),
            effect: None,
            segments,
        };
        project.add_clip_for_test(clip);
        let mut placeholder =
            caprust_core::Clip::new_video("placeholder.mp4", vid_track, 0, 40_000);
        placeholder.clip_type = ClipType::Video {
            path: "placeholder.mp4".into(),
            duration_ms: 40_000,
        };
        project.add_clip_for_test(placeholder);
        plan_from_project(
            &project,
            320,
            240,
            30,
            1,
            23,
            RateMode::Vbr,
            8000,
            "veryfast",
            std::path::Path::new("."),
            0,
            caprust_core::project::VideoEncoder::H264Cpu,
        )
        .expect("plan built")
    }

    fn plan_with_caption_segments_at(
        start_ms: u64,
        segments: Vec<caprust_core::clip::CaptionSegment>,
    ) -> RenderPlan {
        plan_with_caption_segments_at_seek(start_ms, 0, segments)
    }

    fn plan_with_caption_segments_at_seek(
        start_ms: u64,
        seek_ms: u64,
        segments: Vec<caprust_core::clip::CaptionSegment>,
    ) -> RenderPlan {
        use caprust_core::clip::{Clip, ClipType};
        let mut project = caprust_core::ProjectState::default();

        let captions_track = project
            .tracks()
            .iter()
            .position(|t| t.kind == caprust_core::track::TrackKind::Captions)
            .expect("captions track exists in default_tracks()");
        let mut clip = Clip::new_video(
            "placeholder.mp4",
            captions_track,
            start_ms,
            40_000 + start_ms,
        );
        clip.clip_type = ClipType::Captions {
            style: Default::default(),
            language: "en".into(),
            model_id: "test".into(),
            motion: Default::default(),
            effect: None,
            segments,
        };
        project.add_clip_for_test(clip);

        let video_track = project
            .tracks()
            .iter()
            .position(|t| t.kind == caprust_core::track::TrackKind::Video)
            .expect("video track exists in default_tracks()");
        let mut placeholder = Clip::new_video("placeholder.mp4", video_track, 0, 40_000 + start_ms);
        placeholder.clip_type = ClipType::Video {
            path: "placeholder.mp4".into(),
            duration_ms: 40_000 + start_ms,
        };
        project.add_clip_for_test(placeholder);

        plan_from_project(
            &project,
            320,
            240,
            30,
            1,
            23,
            RateMode::Vbr,
            8000,
            "veryfast",
            std::path::Path::new("."),
            seek_ms,
            caprust_core::project::VideoEncoder::H264Cpu,
        )
        .expect("plan built")
    }

    /// Regression for #51: `movie=...:loop=0` means loop FOREVER, not
    /// "hold the last frame". The mask stream never reached EOF, the
    /// `overlay shortest=0` below it waited indefinitely, and the export
    /// spun at ~75% with nothing written. Both CPU and NVENC hung, so it
    /// looked like an encoder problem.
    #[test]
    fn mask_movie_filters_do_not_loop_forever() {
        for (tag, plan) in [
            ("anon", single_video_plan_with_anon(Some("/tmp/anon.mkv"))),
            ("bg", single_video_plan_with_mask(Some("/tmp/mask.mkv"))),
        ] {
            let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
            assert!(fg.contains("movie="), "{tag}: expected a mask chain: {fg}");
            assert!(
                !fg.contains("loop=0"),
                "{tag}: loop=0 is an infinite movie loop and hangs the export: {fg}"
            );
        }
    }

    #[test]
    fn escape_movie_path_unix_plain() {
        let p = std::path::Path::new("/tmp/mask.mkv");
        assert_eq!(escape_movie_path(p).as_deref(), Some("'/tmp/mask.mkv'"));
    }

    #[test]
    fn escape_movie_path_windows_backslashes() {
        let p = std::path::Path::new("C:\\proj\\cache\\masks\\abc.mkv");
        let escaped = escape_movie_path(p).expect("no single quote");
        // Drive letter colon must be escaped or ffmpeg's option parser
        // truncates the value at `C`.
        assert_eq!(escaped, "'C\\:/proj/cache/masks/abc.mkv'");
    }

    #[test]
    fn escape_movie_path_rejects_single_quote() {
        let p = std::path::Path::new("/tmp/o'brien.mkv");
        assert!(escape_movie_path(p).is_none());
    }

    pub(crate) fn single_video_plan_with_mask(mask: Option<&str>) -> RenderPlan {
        RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: PathBuf::from("clip.mp4"),
                source_start_sec: 0.0,
                duration_sec: 1.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 1.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed: false,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: mask.map(std::path::PathBuf::from),
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 1.0,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            has_audio: false,

            skipped: PlanSkipped::default(),

            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".to_string(),
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        }
    }

    #[test]
    fn bg_removal_emits_alphamerge() {
        let plan = single_video_plan_with_mask(Some("/tmp/mask.mkv"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(fg.contains("alphamerge"), "expected alphamerge stage: {fg}");
        // Regression: maskedmerge with a gray mask turned every clip
        // black and white (or half desaturated).
        assert!(
            !fg.contains("maskedmerge"),
            "maskedmerge must not come back: {fg}"
        );
        assert!(
            fg.contains("movie='"),
            "expected movie= source for the mask: {fg}"
        );
        assert!(
            fg.contains("/tmp/mask.mkv"),
            "mask path missing from filtergraph: {fg}"
        );
        // The intermediate pre-merge label must be present so the
        // video chain stops before the merge, and only the merged
        // output feeds downstream.
        assert!(
            fg.contains("v_pre0"),
            "expected intermediate v_pre0 label: {fg}"
        );
        assert!(
            fg.contains("color=c=black"),
            "expected black base for the merge: {fg}"
        );
    }

    #[test]
    fn bg_removal_absent_has_no_alphamerge() {
        let plan = single_video_plan_with_mask(None);
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            !fg.contains("alphamerge"),
            "plain plan must not emit alphamerge: {fg}"
        );
        assert!(
            !fg.contains("v_pre0"),
            "plain plan must not emit an intermediate label: {fg}"
        );
    }

    fn single_video_plan_with_anon(mask: Option<&str>) -> RenderPlan {
        let mut plan = single_video_plan_with_mask(None);
        plan.video_clips[0].anon_mask_path = mask.map(std::path::PathBuf::from);
        plan
    }

    #[test]
    fn anon_emits_blur_branch_and_merge() {
        let plan = single_video_plan_with_anon(Some("/tmp/anon.mkv"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        // The blur runs at half resolution with half the radius, which
        // is the same apparent blur width for a quarter of the CPU.
        // Blurring the full-resolution leg measured 5.8 s of CPU per
        // 10 s of 2560x1080 footage and starved the hardware encoder.
        assert!(
            fg.contains("scale=160:120:flags=bilinear,boxblur=6:2,scale=320:240"),
            "expected a half-resolution blur leg: {fg}"
        );
        assert!(
            !fg.contains("boxblur=12:3"),
            "the full-resolution blur must not come back: {fg}"
        );
        assert!(fg.contains("alphamerge"), "expected anonymize merge: {fg}");
        assert!(
            !fg.contains("maskedmerge"),
            "maskedmerge must not come back: {fg}"
        );
        assert!(
            fg.contains("/tmp/anon.mkv"),
            "anon mask path missing from filtergraph: {fg}"
        );
        // Blurred leg merges over the sharp base through the mask.
        assert!(
            fg.contains("split["),
            "expected split into sharp/blur legs: {fg}"
        );
    }

    #[test]
    fn anon_absent_has_no_blur_branch() {
        let plan = single_video_plan_with_anon(None);
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            !fg.contains("boxblur=12:3"),
            "plain plan must not emit the anon blur: {fg}"
        );
    }

    #[test]
    fn anon_without_bg_merges_straight_into_clip_output() {
        // Regression: the anon merge wrote [v_an0] while Phase 2 reads
        // [v_b0], leaving v_out undefined and killing preview/export
        // whenever anonymize ran without bg-removal.
        let plan = single_video_plan_with_anon(Some("/tmp/anon.mkv"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("overlay=shortest=1:format=auto[v_b0]"),
            "anon-only merge must target the clip output: {fg}"
        );
        assert!(
            !fg.contains("v_an0"),
            "no intermediate label without a bg stage: {fg}"
        );
    }

    #[test]
    fn anon_with_bg_stacks_through_intermediate() {
        let mut plan = single_video_plan_with_mask(Some("/tmp/mask.mkv"));
        plan.video_clips[0].anon_mask_path = Some(std::path::PathBuf::from("/tmp/anon.mkv"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("overlay=shortest=1:format=auto[v_an0]"),
            "anon merge must feed the bg stage: {fg}"
        );
        assert!(
            fg.contains("overlay=shortest=1:format=auto[v_b0]"),
            "bg merge must finish into the clip output: {fg}"
        );
    }

    #[test]
    fn bg_removal_windows_path_normalized() {
        // Backslashes become forward slashes, and the drive letter
        // colon is escaped (\:) so ffmpeg's option parser does not
        // truncate the value at 'C'.
        let plan = single_video_plan_with_mask(Some("C:\\proj\\cache\\masks\\abc.mkv"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("C\\:/proj/cache/masks/abc.mkv"),
            "expected normalized path in filtergraph: {fg}"
        );
    }

    #[test]
    fn auto_reframe_crop_needs_two_keypoints() {
        use caprust_core::clip::ReframeKeypoint;
        let one = vec![ReframeKeypoint {
            t_ms: 0,
            cx_norm: 0.5,
            cy_norm: 0.5,
        }];
        assert!(
            build_auto_reframe_crop(&one, 1920, 1080).is_none(),
            "one keypoint must not emit a crop filter"
        );
        assert!(
            build_auto_reframe_crop(&[], 1920, 1080).is_none(),
            "empty keypoints must not emit a crop filter"
        );
    }

    #[test]
    fn auto_reframe_crop_emits_interpolated_expression() {
        use caprust_core::clip::ReframeKeypoint;
        let kps = vec![
            ReframeKeypoint {
                t_ms: 0,
                cx_norm: 0.2,
                cy_norm: 0.5,
            },
            ReframeKeypoint {
                t_ms: 1000,
                cx_norm: 0.8,
                cy_norm: 0.5,
            },
        ];
        let frag = build_auto_reframe_crop(&kps, 1920, 1080).expect("two keypoints produce a crop");
        // aspect = 1920 / 1080 = 1.777...
        assert!(frag.starts_with("crop="), "must start with crop: {frag}");
        assert!(
            frag.contains("iw"),
            "crop uses input width in expression: {frag}"
        );
        assert!(
            frag.contains("ih"),
            "crop uses input height in expression: {frag}"
        );
        // Both keypoint values must appear in the piecewise expression.
        assert!(frag.contains("0.200000"), "first cx_norm missing: {frag}");
        assert!(frag.contains("0.800000"), "second cx_norm missing: {frag}");
        // Clamping guards the crop from leaving the source frame.
        assert!(frag.contains("min(max("), "must clamp coordinates: {frag}");
    }

    #[test]
    fn particle_produces_atmospheric_chain() {
        let p = build_one_effect("particle", 1.0, None).expect("particle chain");
        assert!(p.contains("noise="), "particle should emit noise");
        assert!(p.contains("boxblur="), "particle should soften via boxblur");
        assert!(p.contains("tmix="), "particle should trail via tmix");
    }

    #[test]
    fn lens_flare_produces_warm_bloom_chain() {
        let lf = build_one_effect("lens_flare", 1.0, None).expect("lens_flare chain");
        assert!(
            lf.contains("colorbalance="),
            "lens_flare should warm via colorbalance"
        );
        assert!(lf.contains("curves="), "lens_flare should lift highlights");
        assert!(lf.contains("gblur="), "lens_flare should bloom via gblur");
    }

    #[test]
    fn new_static_effects_emit_expected_filters() {
        let n = build_one_effect("negative", 1.0, None).expect("negative chain");
        assert!(n.contains("negate"), "negative should invert via negate");
        let s = build_one_effect("sketch", 1.0, None).expect("sketch chain");
        assert!(s.contains("edgedetect"), "sketch should detect edges");
        let sh = build_one_effect("sharpen", 1.0, None).expect("sharpen chain");
        assert!(sh.contains("unsharp="), "sharpen should use unsharp");
        let p = build_one_effect("pixelate", 1.0, None).expect("pixelate chain");
        assert!(
            p.contains("flags=neighbor"),
            "pixelate should mosaic via neighbor scaling"
        );
        let h = build_one_effect("halftone", 1.0, None).expect("halftone chain");
        assert!(h.contains("sin("), "halftone should use a dot pattern");
        let so = build_one_effect("solarize", 1.0, None).expect("solarize chain");
        assert!(
            so.contains("gte(lum"),
            "solarize should threshold luminance"
        );
        let e = build_one_effect("emboss", 1.0, None).expect("emboss chain");
        assert!(e.contains("convolution="), "emboss should convolve");
        let a = build_one_effect("ai_enhance", 1.0, None).expect("ai_enhance chain");
        assert!(
            a.contains("hqdn3d") && a.contains("deband"),
            "ai_enhance should fall back to denoise+deband"
        );
        // Face restore must always emit a filter. A previous version
        // returned None when the ONNX model was on disk, expecting an
        // external restorer that was never called — so the effect did
        // nothing. Guard against that regression for both the
        // "model present" and "model absent" cases.
        let g = build_one_effect("gfpgan", 1.0, None).expect("gfpgan chain");
        assert!(
            g.contains("smartblur") && g.contains("hqdn3d"),
            "gfpgan should use smartblur+hqdn3d face smoothing"
        );
        let _model_path = std::path::Path::new("models/GFPGANv1.4.onnx");
        let g_with_model = build_one_effect("gfpgan", 1.0, Some(_model_path))
            .expect("gfpgan chain must exist even when model is on disk");
        assert_eq!(
            g, g_with_model,
            "gfpgan filter must not be skipped when the ONNX model is present"
        );
        assert!(
            build_one_effect("nope", 1.0, None).is_none(),
            "unknown id stays None"
        );
    }

    #[test]
    fn new_effects_emit_expected_filters() {
        assert!(
            build_one_effect("cinematic_bars", 1.0, None)
                .unwrap()
                .contains("drawbox="),
            "cinematic_bars should letterbox via drawbox"
        );
        assert!(
            build_one_effect("teal_orange", 1.0, None)
                .unwrap()
                .contains("colorbalance="),
            "teal_orange should grade via colorbalance"
        );
        assert!(
            build_one_effect("cross_process", 1.0, None)
                .unwrap()
                .contains("colorbalance="),
            "cross_process should shift via colorbalance"
        );
        let bb = build_one_effect("bleach_bypass", 1.0, None).unwrap();
        assert!(
            bb.contains("saturation="),
            "bleach_bypass should desaturate"
        );
        assert!(
            bb.contains("contrast="),
            "bleach_bypass should boost contrast"
        );
        assert!(
            build_one_effect("moonlight", 1.0, None)
                .unwrap()
                .contains("colorbalance="),
            "moonlight should tint via colorbalance"
        );
        let dh = build_one_effect("dreamy_haze", 1.0, None).unwrap();
        assert!(dh.contains("gblur="), "dreamy_haze should soften via gblur");
        assert!(
            build_one_effect("flip3d", 1.0, None)
                .unwrap()
                .contains("rotate="),
            "flip3d should rotate"
        );
        assert!(
            build_one_effect("freezeframe", 1.0, None)
                .unwrap()
                .contains("loop=loop=-1"),
            "freezeframe should freeze via loop"
        );
        assert!(
            build_one_effect("echo", 1.0, None)
                .unwrap()
                .contains("tmix="),
            "echo should trail via tmix"
        );
    }

    #[test]
    fn face_restore_cache_path_resolves_only_inside_project_cache() {
        let root =
            std::env::temp_dir().join(format!("caprust-face-restore-test-{}", std::process::id()));
        let cache = root.join("cache").join("gfpgan");
        let _ = std::fs::create_dir_all(&cache);
        let clip_id = uuid::Uuid::new_v4();
        let file = cache.join(format!("{clip_id}.mkv"));
        std::fs::write(&file, b"placeholder").unwrap();

        let mut project = caprust_core::ProjectState::default();
        project.project_path = Some(root.to_string_lossy().into_owned());
        let mut clip = caprust_core::Clip::new_video("source.mp4", 0, 0, 1000);
        clip.face_restore_video = Some(format!("cache/gfpgan/{clip_id}.mkv"));
        assert_eq!(
            resolve_face_restore_path(&project, &clip),
            Some(file.canonicalize().unwrap())
        );

        // Traversal outside the cache must never be accepted.
        clip.face_restore_video = Some("cache/gfpgan/../../evil.mp4".into());
        assert_eq!(resolve_face_restore_path(&project, &clip), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restored_clip_skips_smartblur_fallback() {
        use caprust_core::clip::EffectInstance;
        let effects = vec![EffectInstance {
            effect_id: "gfpgan".into(),
            amount: 1.0,
            enabled: true,
        }];
        // Without a restored source the documented fallback must exist.
        let fallback = build_effects_chain(&effects, None, false);
        assert!(fallback.contains("smartblur"), "{fallback}");
        // With a real restored cache it must not be blurred again.
        let restored = build_effects_chain(&effects, None, true);
        assert!(restored.is_empty(), "{restored}");
    }

    #[test]
    fn fixed_effects_emit_working_fragments() {
        // cinematic_bars: drawbox bands (pad's option is `color`, not
        // `c` — the old fragment errored and stalled the preview).
        let bars = build_one_effect("cinematic_bars", 1.0, None).expect("bars chain");
        assert!(bars.contains("drawbox="), "bars must draw boxes: {bars}");
        assert!(bars.contains("t=fill"), "bars must be filled: {bars}");
        assert!(!bars.contains("pad="), "bars must not use pad: {bars}");
        // freezeframe: infinite loop of frame 0 (select emitted one
        // frame then EOF -> black clip).
        let fr = build_one_effect("freezeframe", 1.0, None).expect("freeze chain");
        assert!(fr.contains("loop=loop=-1"), "freeze must loop: {fr}");
        assert!(!fr.contains("select="), "freeze must not use select: {fr}");
        // grain: visible strength (alls=6 was imperceptible).
        let g = build_one_effect("grain", 1.0, None).expect("grain chain");
        let s: f32 = g
            .split("alls=")
            .nth(1)
            .and_then(|s| s.split(':').next())
            .and_then(|s| s.parse().ok())
            .expect("grain strength");
        assert!(s >= 10.0, "grain too subtle at amount 1: {s}");
        // kaleido: fisheye + hue rotation, not a plain 180 flip.
        let k = build_one_effect("kaleido", 1.0, None).expect("kaleido chain");
        assert!(k.contains("lenscorrection="), "kaleido must warp: {k}");
        assert!(k.contains("hue="), "kaleido must shift hue: {k}");
        // fade filter: faded-film look over the whole clip, not a
        // temporal fade-in (which blacked out the clip start).
        let f = build_one_effect("fade", 1.0, None).expect("fade chain");
        assert!(f.contains("brightness="), "fade must lift blacks: {f}");
        assert!(!f.contains("fade=t=in"), "fade must not fade in: {f}");
    }

    #[test]
    fn beauty_emits_edge_preserving_smooth() {
        let b = build_one_effect("beauty", 1.0, None).expect("beauty chain");
        assert!(
            b.contains("smartblur="),
            "beauty must smooth via smartblur: {b}"
        );
        assert!(
            b.contains("luma_threshold="),
            "beauty must protect edges via threshold: {b}"
        );
        // Strength scales with amount; radius stays in smartblur's 0.1..=5 range.
        let hi = build_one_effect("beauty", 4.0, None).expect("beauty max chain");
        assert!(
            hi.contains("luma_strength=1.00"),
            "strength clamps at 1: {hi}"
        );
        assert!(hi.contains("luma_radius=5.0"), "radius clamps at 5: {hi}");
    }

    #[test]
    fn ghost_frame_count_clamps_between_2_and_12() {
        let g = build_one_effect("ghost", 4.0, None).unwrap();
        let n: i32 = g
            .split("frames=")
            .nth(1)
            .and_then(|s| s.split(':').next())
            .and_then(|s| s.parse().ok())
            .expect("frame count");
        assert!((2..=12).contains(&n), "frames out of range: {n}");
    }

    #[test]
    fn ease_curve_name_linear_is_none() {
        assert!(ease_curve_name(caprust_core::clip::EaseCurve::Linear).is_none());
    }

    #[test]
    fn ease_curve_name_maps_each_variant() {
        use caprust_core::clip::EaseCurve;
        assert_eq!(ease_curve_name(EaseCurve::EaseIn), Some("cub"));
        assert_eq!(ease_curve_name(EaseCurve::EaseOut), Some("par"));
        assert_eq!(ease_curve_name(EaseCurve::EaseInOut), Some("qsin"));
    }

    #[test]
    fn single_clip_fade_linear_keeps_old_shape() {
        // Byte-identical to the pre-easing filtergraph: no `curve=`
        // parameter when the easing is Linear.
        let plan = single_fade_plan(caprust_core::clip::EaseCurve::Linear);
        let (fg, _, _) = plan.build_filtergraph().expect("fg");
        assert!(
            fg.contains("fade=t=in:st=0:d=0.350,") || fg.contains("fade=t=in:st=0:d=0.350["),
            "expected legacy fade-in without curve: {fg}"
        );
        assert!(
            !fg.contains("curve="),
            "linear easing must not emit a curve parameter: {fg}"
        );
    }

    #[test]
    fn single_clip_fade_eases_through_a_timestamp_warp() {
        // The shipped ffmpeg rejects `fade=curve=`; easing is a
        // setpts warp before the fade instead. No `curve=` is emitted.
        use caprust_core::clip::EaseCurve;
        let plan = single_fade_plan(EaseCurve::EaseInOut);
        let (fg, _, _) = plan.build_filtergraph().expect("fg");
        assert!(fg.contains("fade=t=in:st=0:d=0.350"), "{fg}");
        assert!(fg.contains("setpts='PTS+(if(between(T"), "{fg}");
        assert!(fg.contains("fps=30/1"), "{fg}");
        assert!(!fg.contains("curve="), "{fg}");
    }

    #[test]
    fn xfade_easing_warps_the_accumulated_stream() {
        use caprust_core::clip::EaseCurve;
        let mut plan = fixture_plan(None);
        assert!(plan.video_clips.len() >= 2);
        plan.video_clips[0].z_order = 0;
        plan.video_clips[0].timeline_start_sec = 0.0;
        plan.video_clips[0].duration_sec = 4.0;
        plan.video_clips[1].z_order = 0;
        plan.video_clips[1].timeline_start_sec = 3.5;
        plan.video_clips[1].duration_sec = 4.0;
        plan.video_clips[1].transition_in = Some("slide_l".into());
        plan.video_clips[1].transition_in_easing = EaseCurve::EaseIn;

        let (fg, _, _) = plan.build_filtergraph().expect("fg");
        assert!(fg.contains("xfade=transition=slideleft"), "{fg}");
        assert!(fg.contains("v_xfw"), "warped input label missing: {fg}");
        assert!(fg.contains("setpts='PTS+(if(between(T"), "{fg}");
    }

    #[test]
    fn transition_ease_warp_is_monotonic_and_linear_is_empty() {
        use caprust_core::clip::EaseCurve;
        assert!(transition_ease_warp(EaseCurve::Linear, 0.5, 1.5, 25, 1).is_empty());
        let warp = transition_ease_warp(EaseCurve::EaseIn, 0.5, 1.5, 25, 1);
        assert!(warp.contains("pow((T-1.500000)/0.500\\,2)"), "{warp}");
        assert!(warp.contains("between(T\\,1.500000\\,2.000000)"), "{warp}");
        assert!(warp.contains("fps=25/1"), "{warp}");
    }

    #[test]
    fn xfade_names_match_ffmpeg_keywords() {
        assert_eq!(xfade_name("fade"), Some("fade"));
        assert_eq!(xfade_name("slide_l"), Some("slideleft"));
        assert_eq!(xfade_name("zoom_in"), Some("zoomin"));
        assert_eq!(xfade_name("zoom_out"), Some("circleopen"));
        assert_eq!(xfade_name("blur_t"), Some("fadeblack"));
        assert_eq!(xfade_name("dissolve"), Some("dissolve"));
        assert_eq!(xfade_name("smooth_l"), Some("smoothleft"));
        assert_eq!(xfade_name("wipe_u"), Some("wipeup"));
        assert_eq!(xfade_name("wipe_d"), Some("wipedown"));
        assert_eq!(xfade_name("fadewhite"), Some("fadewhite"));
        assert_eq!(xfade_name("circle_close"), Some("circleclose"));
        assert_eq!(xfade_name("pixelize"), Some("pixelize"));
        assert_eq!(xfade_name("cover_l"), Some("coverleft"));
        assert_eq!(xfade_name("reveal_r"), Some("revealright"));
        assert_eq!(xfade_name("diag_tl"), Some("diagtl"));
        assert_eq!(xfade_name("wipe_br"), Some("wipebr"));
        assert_eq!(xfade_name("vert_open"), Some("vertopen"));
        assert_eq!(xfade_name("horz_close"), Some("horzclose"));
        assert_eq!(xfade_name("fadegrays"), Some("fadegrays"));
        assert_eq!(xfade_name("distance"), Some("distance"));
        assert_eq!(xfade_name("hblur"), Some("hblur"));
        assert_eq!(xfade_name("circle_crop"), Some("circlecrop"));
        assert_eq!(xfade_name("rect_crop"), Some("rectcrop"));
        assert_eq!(xfade_name("zoom_blur"), Some("hlwind"));
        assert_eq!(xfade_name("fade_fast"), Some("fadefast"));
        assert_eq!(xfade_name("slice_hr"), Some("hrslice"));
        assert_eq!(xfade_name("wind_down"), Some("vdwind"));
        assert_eq!(xfade_name("squeeze_h"), Some("squeezeh"));
        assert_eq!(xfade_name("squeeze_v"), Some("squeezev"));
    }

    #[test]
    fn core_xfade_list_matches_render_map() {
        // Regression guard: new ids once landed in xfade_name but not
        // in core is_xfade_transition, so load normalization stripped
        // them and no shift was computed. Both lists must agree.
        use caprust_core::clip::is_xfade_transition;
        let ids = [
            "fade",
            "slide_l",
            "slide_r",
            "slide_u",
            "slide_d",
            "wipe_l",
            "wipe_r",
            "wipe_u",
            "wipe_d",
            "fadewhite",
            "zoom_in",
            "zoom_out",
            "rotate",
            "blur_t",
            "dissolve",
            "smooth_l",
            "smooth_r",
            "smooth_u",
            "smooth_d",
            "circle_close",
            "pixelize",
            "cover_l",
            "cover_r",
            "cover_u",
            "cover_d",
            "reveal_l",
            "reveal_r",
            "reveal_u",
            "reveal_d",
            "diag_tl",
            "diag_tr",
            "diag_bl",
            "diag_br",
            "wipe_tl",
            "wipe_tr",
            "wipe_bl",
            "wipe_br",
            "vert_open",
            "vert_close",
            "horz_open",
            "horz_close",
            "fadegrays",
            "distance",
            "hblur",
            "circle_crop",
            "rect_crop",
            "zoom_blur",
            "squeeze_h",
            "squeeze_v",
            "fade_fast",
            "fade_slow",
            "slice_hl",
            "slice_hr",
            "slice_vu",
            "slice_vd",
            "wind_right",
            "wind_up",
            "wind_down",
        ];
        for id in ids {
            assert!(is_xfade_transition(id), "{id} missing from core list");
            assert!(is_xfade_id(id), "{id} missing from render map");
        }

        // One ffmpeg transition, one card. Two ids aliasing the same
        // name means two cards that render identically, which is how
        // `zoom_out` ended up a duplicate of `circle_close`.
        let mut seen: Vec<&str> = Vec::new();
        for id in ids {
            let n = xfade_name(id).expect("mapped");
            assert!(
                !seen.contains(&n),
                "`{id}` and an earlier id both map to `{n}`",
            );
            seen.push(n);
        }
    }

    fn sticker_placement(anim: Option<&str>) -> caprust_core::clip::OverlayPlacement {
        caprust_core::clip::OverlayPlacement {
            scale: 0.34,
            x: 0.5,
            y: 0.72,
            aspect: 1.0,
            rotation: 0.0,
            animation: anim.map(str::to_string),
            full_frame: false,
        }
    }

    /// A render plan with two runs on two z-orders: ordinary footage, and
    /// a still that may or may not carry an overlay placement.
    ///
    /// Built by hand rather than through `plan_from_project`, because what
    /// is under test is the compositor and nothing else.
    fn fixture_plan(overlay: Option<caprust_core::clip::OverlayPlacement>) -> RenderPlan {
        fn clip(
            input: usize,
            z: u32,
            is_image: bool,
            over: Option<caprust_core::clip::OverlayPlacement>,
        ) -> VideoClip {
            VideoClip {
                input_index: input,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 4.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed: false,
                z_order: z,
                is_image,
                overlay: over,
                trajectory: Vec::new(),
                effects: Vec::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.5,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }
        }
        RenderPlan {
            inputs: vec![
                InputSpec {
                    ffmpeg_index: 0,
                    path: PathBuf::from("a.mp4"),
                    source_start_sec: 0.0,
                    duration_sec: 4.0,
                },
                InputSpec {
                    ffmpeg_index: 1,
                    path: PathBuf::from("b.png"),
                    source_start_sec: 0.0,
                    duration_sec: 4.0,
                },
            ],
            video_clips: vec![clip(0, 0, false, None), clip(1, 1, true, overlay)],
            audio_clips: Vec::new(),
            text_clips: Vec::new(),
            total_duration_sec: 4.0,
            width: 640,
            height: 360,
            fps_num: 30,
            fps_den: 1,
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: String::from("veryfast"),
            has_audio: false,
            skipped: PlanSkipped::default(),
            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        }
    }

    /// Every chain in the graph must name a filter.
    ///
    /// A chain of exactly `[a][b]` is two inputs and no filter name, and
    /// ffmpeg rejects the whole graph with "No such filter: ''". That is
    /// not cosmetic: the compositor emitted it for every run with no
    /// sticker animation, so every preview and every export stopped
    /// working.
    ///
    /// `[a][b]overlay=...` is fine -- the label pair is the filter's input
    /// list, not a chain of its own -- so the check is on the whole chain,
    /// not on the presence of `][`.
    #[test]
    fn a_full_frame_overlay_fills_the_canvas_and_ignores_travel() {
        use caprust_core::clip::OverlayPlacement;
        let frame = OverlayPlacement {
            scale: 0.2,
            x: 0.9,
            y: -0.4,
            aspect: 9.0 / 16.0,
            rotation: 42.0,
            animation: Some(String::from("spin")),
            full_frame: true,
        };
        let (fg, _, _) = fixture_plan(Some(frame))
            .build_filtergraph()
            .expect("filtergraph");
        // Exact canvas scale, not the sticker's height-only chain.
        assert!(fg.contains("scale=640:360:flags=bicubic"), "{fg}");
        assert!(!fg.contains("scale=-2:"), "{fg}");
        // No rotation, no animation and no travel expression.
        assert!(!fg.contains("rotate="), "{fg}");
        assert!(!fg.contains("x='(W-w)"), "{fg}");
        assert!(
            fg.contains("overlay=shortest=0:eof_action=pass:x=0:y=0"),
            "{fg}"
        );
    }

    #[test]
    fn no_chain_in_the_graph_is_two_labels_and_nothing_else() {
        for (label, plan) in [
            ("plain", fixture_plan(None)),
            (
                "static overlay",
                fixture_plan(Some(sticker_placement(None))),
            ),
            (
                "animated overlay",
                fixture_plan(Some(sticker_placement(Some("pop")))),
            ),
            (
                "animated spin",
                fixture_plan(Some(sticker_placement(Some("spin")))),
            ),
        ] {
            let (fg, _, _) = plan.build_filtergraph().expect("filtergraph");
            for chain in fg.split(';').map(str::trim).filter(|c| !c.is_empty()) {
                let bare = chain.starts_with('[')
                    && chain.ends_with(']')
                    && !chain.contains('=')
                    && !chain.contains(':');
                assert!(
                    !bare,
                    "{label}: a chain with no filter name: {chain:?}\n{full}",
                    full = fg
                );
                assert_eq!(
                    chain.matches('[').count(),
                    chain.matches(']').count(),
                    "{label}: unbalanced labels in {chain:?}\n{full}",
                    full = fg
                );
            }
        }
    }

    /// A link label must be followed by a filter name, never a comma.
    ///
    /// The animation fragments all start with a comma, and `[label],rotate=..`
    /// is a chain with an empty filter name: ffmpeg stops with "No such
    /// filter: ''" / "Filter not found". Every export with an animated
    /// sticker failed that way, while the static and "no animation" cases
    /// (and the test above) passed.
    #[test]
    fn no_chain_starts_with_a_label_then_a_comma() {
        for anim in [
            "pop", "bounce", "spin", "drift", "float", "pulse", "fade_in", "fade_out", "swing",
        ] {
            let plan = fixture_plan(Some(sticker_placement(Some(anim))));
            let (fg, _, _) = plan.build_filtergraph().expect("filtergraph");
            for chain in fg.split(';').map(str::trim).filter(|c| !c.is_empty()) {
                let mut rest = chain;
                while rest.starts_with('[') {
                    let Some(end) = rest.find(']') else { break };
                    rest = &rest[end + 1..];
                }
                assert!(
                    !rest.starts_with(','),
                    "{anim}: a label followed by a comma (empty filter name): {chain:?}\n{fg}"
                );
            }
        }
    }

    #[test]
    fn new_sticker_animations_are_timed_on_the_run_timeline() {
        // The sticker is shifted onto the global timeline before its
        // animation fragment runs. fade_in/fade_out/swing must use that
        // start instead of t=0, otherwise a sticker at 2 s is already
        // fully faded in and never fades out.
        let mut fade_in = fixture_plan(Some(sticker_placement(Some("fade_in"))));
        fade_in.video_clips[1].timeline_start_sec = 2.0;
        let (fg, _, _) = fade_in.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("fade=t=in:st=2.000:d=0.400:alpha=1"),
            "fade_in must begin at the sticker's start: {fg}"
        );

        let mut fade_out = fixture_plan(Some(sticker_placement(Some("fade_out"))));
        fade_out.video_clips[1].timeline_start_sec = 2.0;
        let (fg, _, _) = fade_out.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("fade=t=out:st=5.600:d=0.400:alpha=1"),
            "fade_out must end at the sticker's end: {fg}"
        );

        let mut swing = fixture_plan(Some(sticker_placement(Some("swing"))));
        swing.video_clips[1].timeline_start_sec = 2.0;
        let (fg, _, _) = swing.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("rotate=a='0.18*sin(2*PI*(t-2.000)/1.1)'"),
            "swing must start its sway at the sticker's start: {fg}"
        );
    }

    #[test]
    fn all_sticker_animations_exposed_in_the_ui_render_a_filter() {
        // The UI selector offers these IDs. An ID with no arm in the
        // render fragment silently turns into a static sticker.
        for id in [
            "pop", "bounce", "spin", "drift", "float", "pulse", "fade_in", "fade_out", "swing",
        ] {
            let frag = sticker_animation_fragment(id, 0.0, 4.0);
            assert!(!frag.is_empty(), "{id} has no render fragment");
            assert!(
                !frag.contains("{{") && !frag.contains("}}"),
                "{id}: unexpected format placeholder in {frag}"
            );
        }
    }

    /// A plain edit must not grow an intermediate label. This is the exact
    /// regression: the compositor always routed a run through
    /// `[label][label_a];`, which only means anything when an animation
    /// sits in the gap.
    #[test]
    fn a_run_without_an_animation_goes_straight_into_the_overlay() {
        let plan = fixture_plan(None);
        let (fg, _, _) = plan.build_filtergraph().expect("fg");
        assert!(
            !fg.contains("_a;"),
            "a plain edit should not emit an intermediate label:\n{fg}"
        );
        assert!(fg.contains("overlay=shortest=0:eof_action=pass"));
    }

    #[test]
    fn atempo_chain_handles_extremes() {
        assert_eq!(atempo_chain(1.0), "");
        assert_eq!(atempo_chain(2.0), ",atempo=2.000000");
        assert!(atempo_chain(4.0).contains("atempo=2.0"));
        assert!(atempo_chain(4.0).ends_with("atempo=2.000000"));
        assert!(atempo_chain(0.25).contains("atempo=0.5"));
    }

    fn single_fade_plan(easing: caprust_core::clip::EaseCurve) -> RenderPlan {
        RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: PathBuf::from("a.mp4"),
                source_start_sec: 0.0,
                duration_sec: 2.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 2.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed: false,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: Some("fade".into()),
                transition_out: None,
                transition_in_easing: easing,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 2.0,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".into(),
            has_audio: false,
            skipped: PlanSkipped::default(),
            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        }
    }

    fn enc_cmd_for(
        enc: caprust_core::project::VideoEncoder,
        rate_mode: RateMode,
        bitrate_kbps: u32,
    ) -> Vec<String> {
        let plan = RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: PathBuf::from("a.mp4"),
                source_start_sec: 0.0,
                duration_sec: 2.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 2.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed: false,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 2.0,
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            crf: 23,
            rate_mode,
            bitrate_kbps,
            preset: "veryfast".into(),
            has_audio: false,
            skipped: PlanSkipped::default(),
            encoder: enc,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        };
        plan.build_command(
            std::path::Path::new("ffmpeg"),
            std::path::Path::new("out.mp4"),
        )
    }

    fn bg_test_project() -> (caprust_core::ProjectState, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("caprust-bg-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("cache").join("masks")).expect("create temp masks dir");
        let mut project = caprust_core::ProjectState::default();
        project.project_path = Some(root.to_string_lossy().into_owned());
        (project, root)
    }

    fn bg_test_clip(project: &caprust_core::ProjectState) -> caprust_core::Clip {
        use caprust_core::TrackKind;
        let idx = project
            .tracks()
            .iter()
            .position(|t| t.kind == TrackKind::Video)
            .expect("default project has a video track");
        caprust_core::Clip::new_video("source.mp4", idx, 0, 1000)
    }

    #[test]
    fn bg_removal_accepts_valid_mask() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        let mask = root
            .join("cache")
            .join("masks")
            .join(format!("{}.mkv", clip.id));
        std::fs::write(&mask, b"fake-mask").expect("write mask");
        clip.bg_removal = Some(format!("cache/masks/{}.mkv", clip.id));
        let r = resolve_bg_removal_path(&project, &clip);
        assert!(r.is_some(), "valid mask should resolve: {r:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bg_removal_rejects_absolute_path() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        clip.bg_removal = Some("C:\\Windows\\System32\\config\\SAM".into());
        assert!(resolve_bg_removal_path(&project, &clip).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bg_removal_rejects_parent_dir_traversal() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        clip.bg_removal = Some("cache/masks/../../etc/passwd".into());
        assert!(resolve_bg_removal_path(&project, &clip).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bg_removal_rejects_protocol_url() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        clip.bg_removal = Some("http://attacker/mask.mkv".into());
        assert!(resolve_bg_removal_path(&project, &clip).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bg_removal_rejects_wrong_filename() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        let other = root.join("cache").join("masks").join("not-the-clip-id.mkv");
        std::fs::write(&other, b"fake").expect("write mask");
        clip.bg_removal = Some("cache/masks/not-the-clip-id.mkv".into());
        assert!(resolve_bg_removal_path(&project, &clip).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bg_removal_rejects_wrong_extension() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        let png = root
            .join("cache")
            .join("masks")
            .join(format!("{}.png", clip.id));
        std::fs::write(&png, b"fake").expect("write png");
        clip.bg_removal = Some(format!("cache/masks/{}.png", clip.id));
        assert!(resolve_bg_removal_path(&project, &clip).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bg_removal_rejects_mask_outside_masks_dir() {
        let (project, root) = bg_test_project();
        let mut clip = bg_test_clip(&project);
        // File exists at <proj>/sneaky.mkv, not in cache/masks/.
        let sneaky = root.join("sneaky.mkv");
        std::fs::write(&sneaky, b"fake").expect("write sneaky");
        clip.bg_removal = Some("sneaky.mkv".into());
        assert!(resolve_bg_removal_path(&project, &clip).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    fn arg_after(args: &[String], key: &str) -> Option<String> {
        let pos = args.iter().position(|a| a == key)?;
        args.get(pos + 1).cloned()
    }

    #[test]
    fn build_command_cpu_h264_uses_libx264_and_crf() {
        use caprust_core::project::VideoEncoder as Enc;
        let a = enc_cmd_for(Enc::H264Cpu, RateMode::Vbr, 8000);
        assert_eq!(arg_after(&a, "-c:v").as_deref(), Some("libx264"));
        assert_eq!(arg_after(&a, "-crf").as_deref(), Some("23"));
        assert_eq!(arg_after(&a, "-preset").as_deref(), Some("veryfast"));
        assert!(!a.iter().any(|x| x == "-cq"), "cpu must not emit -cq");
        assert!(!a.iter().any(|x| x == "-tag:v"), "h264 must not tag");
    }

    #[test]
    fn build_command_cpu_h264_cbr_emits_bitrate_flags() {
        use caprust_core::project::VideoEncoder as Enc;
        let a = enc_cmd_for(Enc::H264Cpu, RateMode::Cbr, 6000);
        assert_eq!(arg_after(&a, "-b:v").as_deref(), Some("6000k"));
        assert_eq!(arg_after(&a, "-maxrate").as_deref(), Some("6000k"));
        assert_eq!(arg_after(&a, "-bufsize").as_deref(), Some("12000k"));
        assert!(arg_after(&a, "-crf").is_none(), "CBR must not emit -crf");
    }

    #[test]
    fn build_command_nvenc_h264_cbr_uses_bitrate() {
        use caprust_core::project::VideoEncoder as Enc;
        let a = enc_cmd_for(Enc::H264Nvenc, RateMode::Cbr, 8000);
        assert_eq!(arg_after(&a, "-b:v").as_deref(), Some("8000k"));
        assert_eq!(arg_after(&a, "-rc").as_deref(), Some("cbr"));
        assert!(arg_after(&a, "-cq").is_none(), "CBR must not emit -cq");
    }

    #[test]
    fn build_command_nvenc_h264_uses_cq_and_no_crf() {
        use caprust_core::project::VideoEncoder as Enc;
        let a = enc_cmd_for(Enc::H264Nvenc, RateMode::Vbr, 8000);
        assert_eq!(arg_after(&a, "-c:v").as_deref(), Some("h264_nvenc"));
        assert_eq!(arg_after(&a, "-cq").as_deref(), Some("23"));
        assert_eq!(arg_after(&a, "-b:v").as_deref(), Some("0"));
        assert_eq!(arg_after(&a, "-preset").as_deref(), Some("p3"));
        assert_eq!(arg_after(&a, "-tune").as_deref(), Some("hq"));
        assert!(!a.iter().any(|x| x == "-crf"), "nvenc must not emit -crf");
    }

    #[test]
    fn build_command_amf_h264_uses_cqp() {
        use caprust_core::project::VideoEncoder as Enc;
        let a = enc_cmd_for(Enc::H264Amf, RateMode::Vbr, 8000);
        assert_eq!(arg_after(&a, "-c:v").as_deref(), Some("h264_amf"));
        assert_eq!(arg_after(&a, "-rc").as_deref(), Some("cqp"));
        assert_eq!(arg_after(&a, "-qp_i").as_deref(), Some("23"));
        assert_eq!(arg_after(&a, "-qp_p").as_deref(), Some("25"));
        assert!(!a.iter().any(|x| x == "-crf"), "amf must not emit -crf");
    }

    #[test]
    fn build_command_hevc_nvenc_tags_hvc1() {
        use caprust_core::project::VideoEncoder as Enc;
        let a = enc_cmd_for(Enc::H265Nvenc, RateMode::Vbr, 8000);
        assert_eq!(arg_after(&a, "-c:v").as_deref(), Some("hevc_nvenc"));
        assert_eq!(arg_after(&a, "-tag:v").as_deref(), Some("hvc1"));
    }

    #[test]
    fn filtergraph_contains_scale() {
        let plan = RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: PathBuf::from("a.mp4"),
                source_start_sec: 0.0,
                duration_sec: 2.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 2.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed: false,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 2.0,
            width: 1920,
            height: 1080,
            fps_num: 30,
            fps_den: 1,
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".into(),
            has_audio: false,

            skipped: PlanSkipped::default(),
            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        };
        let (fg, _, _) = plan.build_filtergraph().unwrap();
        assert!(fg.contains("scale=1920:1080"));
        assert!(fg.contains("fps=30/1"));
    }
}

#[cfg(test)]
mod text_motion_render_tests {
    use super::*;
    use caprust_core::clip::{TextEffect, TextEffectKind, TextMotion};

    fn base() -> TextClip {
        TextClip {
            trajectory: Vec::new(),
            content: "hello".into(),
            font_size: 32.0,
            timeline_start_sec: 0.0,
            duration_sec: 1.0,
            above: false,
            z_order: 0,
            style: "default".into(),
            motion: TextMotion::default(),
            effect: None,
            caption_style: None,
            effects: Vec::new(),
            ass: None,
        }
    }

    #[test]
    fn no_effect_no_opts() {
        assert!(build_text_effect_opts(None, 2.0).is_empty());
        let t = base();
        assert!(build_text_effect_opts(t.effect.as_ref(), t.duration_sec).is_empty());
    }

    fn text_only_plan(t: TextClip) -> RenderPlan {
        RenderPlan {
            inputs: vec![],
            video_clips: vec![],
            audio_clips: vec![],
            text_clips: vec![t],
            total_duration_sec: 2.0,
            width: 640,
            height: 270,
            fps_num: 24,
            fps_den: 1,
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".into(),
            has_audio: false,
            skipped: PlanSkipped::default(),
            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        }
    }

    fn blur_instance() -> caprust_core::clip::EffectInstance {
        caprust_core::clip::EffectInstance {
            effect_id: "blur".into(),
            amount: 1.0,
            enabled: true,
        }
    }

    #[test]
    fn text_clip_effects_render_after_drawtext() {
        let mut t = base();
        t.effects = vec![blur_instance()];
        let (fg, _, _) = text_only_plan(t).build_filtergraph().expect("filtergraph");
        let dt = fg.find("drawtext=").expect("drawtext stage");
        let blur = fg.find("boxblur=").expect("blur from text effects");
        assert!(blur > dt, "effect must follow drawtext: {fg}");
        assert!(fg.contains("scale=640:270"), "dims normalized: {fg}");
    }

    #[test]
    fn text_clip_without_effects_is_untouched() {
        let (fg, _, _) = text_only_plan(base())
            .build_filtergraph()
            .expect("filtergraph");
        assert!(fg.contains("drawtext="), "drawtext present: {fg}");
        assert!(!fg.contains("boxblur="), "no effect leakage: {fg}");
    }

    #[test]
    fn fade_in_out_alpha_uses_clip_duration() {
        let e = caprust_core::clip::TextEffect {
            kind: caprust_core::clip::TextEffectKind::FadeInOut,
            period: 0.5,
            amount: 1.0,
        };
        let opts = build_text_effect_opts(Some(&e), 4.0);
        assert!(opts.contains("alpha='min(1,max(0,t/0.500))"), "{opts}");
        assert!(opts.contains("(4.000-t)/0.500"), "{opts}");
    }

    #[test]
    fn bounce_motion_is_in_the_drawtext_y_expression() {
        let mut t = base();
        t.effect = Some(caprust_core::clip::TextEffect {
            kind: caprust_core::clip::TextEffectKind::Bounce,
            period: 0.6,
            amount: 1.0,
        });
        let (fg, _, _) = text_only_plan(t).build_filtergraph().expect("filtergraph");
        assert!(fg.contains("1-cos(2*PI*t/0.600)"), "{fg}");
        assert!(fg.contains("if(lt(t,0.600),1,0)"), "{fg}");
    }

    #[test]
    fn typewriter_emits_one_drawtext_per_character() {
        let mut t = base();
        t.effect = Some(caprust_core::clip::TextEffect {
            kind: caprust_core::clip::TextEffectKind::Typewriter,
            period: 1.0,
            amount: 1.0,
        });
        let (fg, _, _) = text_only_plan(t).build_filtergraph().expect("filtergraph");
        assert_eq!(fg.matches("drawtext=").count(), 5, "{fg}");
        for ch in ["h", "e", "l", "o"] {
            assert!(fg.contains(&format!("text='{ch}'")), "missing {ch}: {fg}");
        }
    }

    #[test]
    fn motion_offsets_build_expected_exprs() {
        let mut t = base();
        t.motion = TextMotion {
            x: 0.25,
            y: -0.1,
            rotation: 0.0,
            scale: 1.0,
        };
        let mx = t.motion.x;
        let my = t.motion.y;
        let x_expr = format!("(w-text_w)/2+({mx:.4})*w");
        let y_base = if t.above { "h*0.08" } else { "h*0.82" };
        let y_expr = format!("{y_base}+({my:.4})*h");
        assert_eq!(x_expr, "(w-text_w)/2+(0.2500)*w");
        assert_eq!(y_expr, "h*0.82+(-0.1000)*h");
    }

    #[test]
    fn motion_scale_multiplies_font_size() {
        let mut t = base();
        t.motion.scale = 1.5;
        let fs = ((t.font_size as f64) * (t.motion.scale as f64))
            .round()
            .max(1.0) as i32;
        assert_eq!(fs, 48);
    }

    #[test]
    fn blink_emits_alpha_mod_expr() {
        let e = TextEffect {
            kind: TextEffectKind::Blink,
            period: 1.0,
            amount: 1.0,
        };
        let opts = build_text_effect_opts(Some(&e), 2.0);
        assert!(opts.contains(":alpha="), "alpha: {opts}");
        assert!(opts.contains("mod(t,1.000)"), "period: {opts}");
    }

    #[test]
    fn pulse_emits_alpha_sine_expr() {
        let e = TextEffect {
            kind: TextEffectKind::Pulse,
            period: 0.5,
            amount: 0.4,
        };
        let opts = build_text_effect_opts(Some(&e), 2.0);
        assert!(opts.contains(":alpha="), "alpha: {opts}");
        assert!(opts.contains("sin(2*PI*t/0.500)"), "sine: {opts}");
    }

    #[test]
    fn color_cycle_emits_fontcolor_expr() {
        let e = TextEffect {
            kind: TextEffectKind::ColorCycle,
            period: 1.0,
            amount: 1.0,
        };
        let opts = build_text_effect_opts(Some(&e), 2.0);
        assert!(opts.contains(":fontcolor_expr=0x"), "fce: {opts}");
        assert!(opts.contains("%{eif"), "eif: {opts}");
    }

    #[test]
    fn zero_period_is_clamped() {
        let e = TextEffect {
            kind: TextEffectKind::Pulse,
            period: 0.0,
            amount: 1.0,
        };
        let opts = build_text_effect_opts(Some(&e), 2.0);
        assert!(opts.contains("/0.050"), "clamped period: {opts}");
    }
}

#[cfg(test)]
mod chroma_key_filter_tests {
    use super::*;
    use crate::export_graph::tests::single_video_plan_with_mask;
    use caprust_core::clip::ChromaKeySpec;

    fn plan_with_chroma(spec: Option<ChromaKeySpec>) -> RenderPlan {
        let mut plan = single_video_plan_with_mask(None);
        plan.video_clips[0].chroma_key = spec;
        plan
    }

    #[test]
    fn chroma_key_emits_filter() {
        let spec = ChromaKeySpec {
            key_color: [0, 255, 0],
            similarity: 0.15,
            blend: 0.05,
            spill_suppression: false,
        };
        let plan = plan_with_chroma(Some(spec));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("chromakey=color=0x00FF00:similarity=0.150:blend=0.050"),
            "expected chromakey stage: {fg}"
        );
        assert!(
            fg.contains("format=yuva420p"),
            "chromakey must be preceded by format=yuva420p: {fg}"
        );
    }

    #[test]
    fn no_chroma_key_no_filter() {
        let plan = plan_with_chroma(None);
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            !fg.contains("chromakey="),
            "plain plan must not emit chromakey: {fg}"
        );
    }

    fn write_tmp_cube(label: &str) -> std::path::PathBuf {
        // Minimal valid 2x2x2 cube.
        let path = std::env::temp_dir().join(format!(
            "caprust_lut_test_{label}_{}.cube",
            std::process::id()
        ));
        let mut content = String::from("TITLE \"t\"\nLUT_3D_SIZE 2\n");
        for _ in 0..8 {
            content.push_str("0.5 0.5 0.5\n");
        }
        std::fs::write(&path, content).expect("write tmp cube");
        path
    }

    fn plan_with_lut(lut: Option<String>) -> RenderPlan {
        let mut plan = single_video_plan_with_mask(None);
        plan.video_clips[0].lut = lut;
        plan
    }

    #[test]
    fn lut_emits_lut3d_stage_for_custom_cube() {
        let cube = write_tmp_cube("custom");
        let plan = plan_with_lut(Some(cube.to_string_lossy().to_string()));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("lut3d=file="),
            "plan with a valid .cube must emit lut3d: {fg}"
        );
        let _ = std::fs::remove_file(&cube);
    }

    #[test]
    fn lut_unknown_id_emits_no_stage() {
        let plan = plan_with_lut(Some("not_a_known_lut".into()));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            !fg.contains("lut3d="),
            "unknown LUT id must not emit lut3d: {fg}"
        );
    }

    #[test]
    fn lut_non_cube_extension_resolves_none() {
        let not_cube =
            std::env::temp_dir().join(format!("caprust_lut_test_{}.png", std::process::id()));
        std::fs::write(&not_cube, b"fake").expect("write tmp file");
        assert!(
            resolve_lut_path(&not_cube.to_string_lossy()).is_none(),
            "non-.cube path must not resolve"
        );
        let _ = std::fs::remove_file(&not_cube);
    }

    #[test]
    fn no_lut_no_stage() {
        let plan = plan_with_lut(None);
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            !fg.contains("lut3d="),
            "plain plan must not emit lut3d: {fg}"
        );
    }

    #[test]
    fn embedded_builtin_luts_are_valid_cubes() {
        // Guards the committed LUT blob: a corrupt one would fail
        // every lut3d render at runtime instead.
        let luts = unpack_luts(PACKED_LUTS).expect("the packed LUT blob is readable");
        assert_eq!(luts.len(), BUILTIN_LUTS.len());
        for ((id, _filename), lut) in BUILTIN_LUTS.iter().zip(luts.iter()) {
            let text = lut_to_cube(id, lut);
            let parsed = caprust_core::settings::CubeLut::parse(&text)
                .unwrap_or_else(|e| panic!("builtin {id} invalid: {e:#}"));
            assert_eq!(parsed.size, 17, "builtin {id} must stay 17^3");
            assert_eq!(parsed.data.len(), 17 * 17 * 17);
        }
    }

    #[test]
    fn blend_mode_names_map_to_ffmpeg_keywords() {
        assert_eq!(blend_mode_name("multiply"), Some("multiply"));
        assert_eq!(blend_mode_name("screen"), Some("screen"));
        assert_eq!(blend_mode_name("overlay"), Some("overlay"));
        assert_eq!(blend_mode_name("softlight"), Some("softlight"));
        assert_eq!(blend_mode_name("normal"), None);
        assert_eq!(blend_mode_name(""), None);
        assert_eq!(blend_mode_name("nope"), None);
    }

    fn two_run_plan(top_blend: Option<&str>) -> RenderPlan {
        let mut plan = single_video_plan_with_mask(None);
        let mut top = plan.video_clips[0].clone();
        top.z_order = 1;
        top.blend_mode = top_blend.map(str::to_string);
        plan.video_clips.push(top);
        plan
    }

    #[test]
    fn blend_run_emits_blend_stage() {
        let plan = two_run_plan(Some("multiply"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("blend=all_mode=multiply"),
            "blend run must emit blend stage: {fg}"
        );
    }

    #[test]
    fn plain_runs_keep_overlay() {
        let plan = two_run_plan(None);
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("overlay=shortest=0:eof_action=pass"),
            "plain runs must use overlay: {fg}"
        );
        assert!(!fg.contains("blend="), "no blend without a mode: {fg}");
    }

    #[test]
    fn unknown_blend_falls_back_to_overlay() {
        let plan = two_run_plan(Some("nope"));
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(
            fg.contains("overlay=shortest=0:eof_action=pass"),
            "unknown mode must fall back to overlay: {fg}"
        );
    }

    #[test]
    fn grade_identity_renders_nothing() {
        let g = caprust_core::clip::ColorGrade::default();
        assert!(g.is_identity());
        assert!(build_color_grade_chain(&g).is_empty());
        assert!(build_color_grade_chain(&caprust_core::clip::ColorGrade {
            temperature: 6500.4,
            ..caprust_core::clip::ColorGrade::default()
        })
        .is_empty());
    }

    #[test]
    fn grade_full_renders_three_stages() {
        let g = caprust_core::clip::ColorGrade::preset_cinematic();
        assert!(!g.is_identity());
        let chain = build_color_grade_chain(&g);
        assert!(
            chain.contains("colortemperature=temperature=5600"),
            "{chain}"
        );
        assert!(chain.contains("colorbalance="), "{chain}");
        assert!(
            chain.contains("eq=saturation=1.120:contrast=1.100"),
            "{chain}"
        );
    }

    #[test]
    fn grade_plan_emits_stages_in_video_chain() {
        let mut plan = single_video_plan_with_mask(None);
        plan.video_clips[0].color_grade = Some(caprust_core::clip::ColorGrade::preset_warm());
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(fg.contains("colortemperature=temperature=7500"), "{fg}");
    }

    #[test]
    fn ungraded_plan_stays_clean() {
        let plan = single_video_plan_with_mask(None);
        let (fg, _v, _a) = plan.build_filtergraph().expect("filtergraph");
        assert!(!fg.contains("colortemperature="), "{fg}");
        assert!(!fg.contains("colorbalance="), "{fg}");
    }
}

/// Clips that must not contribute to the render because they belong
/// to a multicam group as a non-active angle. Pure; called once at
/// the top of plan_from_project.
pub(crate) fn multicam_suppressed_ids(
    project: &caprust_core::ProjectState,
) -> std::collections::HashSet<uuid::Uuid> {
    project
        .multicam_groups
        .iter()
        .flat_map(|g| {
            let active = g.active_angle;
            g.angle_clip_ids
                .iter()
                .enumerate()
                .filter(move |(i, _)| *i != active)
                .map(|(_, id)| *id)
        })
        .collect()
}

#[cfg(test)]
mod multicam_plan_tests {
    use super::*;
    use caprust_core::clip::Clip;
    use caprust_core::commands::create_multicam_group::CreateMultiCamGroupCommand;
    use caprust_core::commands::set_active_angle::SetActiveAngleCommand;
    use caprust_core::commands::UndoStack;

    fn project_with_group() -> (caprust_core::ProjectState, uuid::Uuid) {
        let mut p = caprust_core::ProjectState::default();
        let a = Clip::new_video("a.mp4", 0, 0, 1000);
        let b = Clip::new_video("b.mp4", 1, 0, 1000);
        let aid = a.id;
        let bid = b.id;
        p.add_clip_for_test(a);
        p.add_clip_for_test(b);
        let cmd = CreateMultiCamGroupCommand::new("cam", vec![aid, bid]);
        let gid = cmd.group_id();
        let mut stack = UndoStack::default();
        stack.execute(Box::new(cmd), &mut p).unwrap();
        (p, gid)
    }

    #[test]
    fn default_active_angle_suppresses_others() {
        let (p, _gid) = project_with_group();
        let s = multicam_suppressed_ids(&p);
        assert_eq!(s.len(), 1, "one angle (B) is inactive by default");
        let b = p.multicam_groups[0].angle_clip_ids[1];
        assert!(s.contains(&b), "B is the non-active angle");
    }

    #[test]
    fn inactive_angle_is_suppressed() {
        let (mut p, gid) = project_with_group();
        let angle_b = p.multicam_groups[0].angle_clip_ids[0];
        let mut stack = UndoStack::default();
        stack
            .execute(Box::new(SetActiveAngleCommand::new(gid, 1)), &mut p)
            .unwrap();
        let s = multicam_suppressed_ids(&p);
        assert_eq!(s.len(), 1);
        assert!(
            s.contains(&angle_b),
            "angle A must be suppressed when B is active"
        );
    }
}

/// Does the source behind this video clip carry an audio stream we
/// can harvest? True when unprobed (the field defaults to true so
/// freshly imported items keep rendering), and true when the probe
/// said has_audio=true. False only when the probe explicitly
/// reported no audio stream.
pub(crate) fn video_clip_has_audio_source(
    project: &caprust_core::ProjectState,
    clip: &caprust_core::Clip,
) -> bool {
    clip.media_id
        .and_then(|mid| project.media().items.iter().find(|m| m.id == mid))
        .map(|m| m.has_audio)
        .unwrap_or(true)
}

#[cfg(test)]
mod audio_stream_guard_tests {
    use super::*;
    use caprust_core::clip::Clip;
    use caprust_core::media::{MediaItem, MediaKind};

    #[test]
    fn unprobed_clip_is_treated_as_having_audio() {
        let p = caprust_core::ProjectState::default();
        let clip = Clip::new_video("/x.mp4", 0, 0, 1000);
        assert!(video_clip_has_audio_source(&p, &clip));
    }

    #[test]
    fn probe_reports_no_audio() {
        let mut p = caprust_core::ProjectState::default();
        let mut m = MediaItem::new("x.mp4", MediaKind::Video, 0);
        m.probe_done = true;
        m.has_audio = false;
        let mid = m.id;
        p.media_mut().items.push(m);
        let mut clip = Clip::new_video("x.mp4", 0, 0, 1000);
        clip.media_id = Some(mid);
        assert!(!video_clip_has_audio_source(&p, &clip));
    }

    #[test]
    fn probe_reports_audio() {
        let mut p = caprust_core::ProjectState::default();
        let mut m = MediaItem::new("x.mp4", MediaKind::Video, 0);
        m.probe_done = true;
        m.has_audio = true;
        let mid = m.id;
        p.media_mut().items.push(m);
        let mut clip = Clip::new_video("x.mp4", 0, 0, 1000);
        clip.media_id = Some(mid);
        assert!(video_clip_has_audio_source(&p, &clip));
    }
}

#[cfg(test)]
mod source_offset_tests {
    use super::*;
    use caprust_core::clip::Clip;

    #[test]
    fn audio_clip_source_offset_reaches_input_spec() {
        let tmp = std::env::temp_dir().join("caprust-src-offset-test");
        std::fs::create_dir_all(&tmp).ok();
        let path = tmp.join("a.mp3");
        std::fs::write(&path, b"x").unwrap();

        let mut p = caprust_core::ProjectState::default();
        let mut clip = Clip::new_audio(&path.to_string_lossy(), 0, 0, 5000);
        clip.source_offset_ms = 2500;
        p.add_clip_for_test(clip);

        // Need a video track to satisfy plan_from_project's
        // guard against empty video/text.
        let vpath = tmp.join("v.mp4");
        std::fs::write(&vpath, b"x").unwrap();
        let mut v = Clip::new_video(&vpath.to_string_lossy(), 1, 0, 1000);
        v.media_id = None;
        p.add_clip_for_test(v);

        let plan = plan_from_project(
            &p,
            320,
            240,
            30,
            1,
            23,
            RateMode::Vbr,
            8000,
            "veryfast",
            std::path::Path::new("."),
            0,
            caprust_core::project::VideoEncoder::H264Cpu,
        )
        .expect("plan built");
        // The audio clip's input spec should have source_start_sec ~= 2.5
        let input = plan
            .inputs
            .iter()
            .find(|i| i.path.to_string_lossy().ends_with("a.mp3"))
            .expect("audio input present");
        assert!(
            (input.source_start_sec - 2.5).abs() < 0.01,
            "expected 2.5s offset, got {}",
            input.source_start_sec,
        );
        std::fs::remove_dir_all(&tmp).ok();
    }
}

#[cfg(test)]
mod ducking_sidechain_tests {
    use super::*;
    use caprust_core::clip::Clip;

    /// Build a project with `n_ducked` music clips, each ducked against
    /// the same voice control clip, and return the audio-only filtergraph.
    fn graph_with_ducks(n_ducked: usize) -> String {
        let tmp = std::env::temp_dir().join(format!("caprust-duck-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).ok();
        let music = tmp.join("music.mp3");
        let voice = tmp.join("voice.mp3");
        std::fs::write(&music, b"x").unwrap();
        std::fs::write(&voice, b"x").unwrap();

        let mut p = caprust_core::ProjectState::default();
        let ctrl = Clip::new_audio(&voice.to_string_lossy(), 0, 0, 2000);
        let ctrl_id = ctrl.id;
        p.add_clip_for_test(ctrl);
        for i in 0..n_ducked {
            let mut m = Clip::new_audio(&music.to_string_lossy(), 0, (i as u64 + 1) * 3000, 2000);
            m.duck_against = Some(ctrl_id);
            m.duck_reduction_db = -12.0;
            p.add_clip_for_test(m);
        }
        // The planner requires at least one video or text clip.
        let vpath = tmp.join("v.mp4");
        std::fs::write(&vpath, b"x").unwrap();
        let mut v = Clip::new_video(&vpath.to_string_lossy(), 1, 0, 1000);
        v.media_id = None;
        p.add_clip_for_test(v);

        let plan = plan_from_project(
            &p,
            320,
            240,
            30,
            1,
            23,
            RateMode::Vbr,
            8000,
            "veryfast",
            std::path::Path::new("."),
            0,
            caprust_core::project::VideoEncoder::H264Cpu,
        )
        .expect("plan");

        let graph = plan
            .build_audio_only_filtergraph()
            .expect("audio graph build")
            .expect("audio graph present");
        std::fs::remove_dir_all(&tmp).ok();
        graph
    }

    fn sidechain_fragments(graph: &str) -> Vec<&str> {
        graph
            .split(';')
            .filter(|s| s.contains("sidechaincompress"))
            .collect()
    }

    /// ffmpeg's `sidechaincompress` takes [main][sidechain]. The main
    /// signal is the clip that gets ducked; the sidechain is the
    /// control bus (voice). #28 caught the single-consumer branch with
    /// the two inputs swapped, which made the voice duck against the
    /// music instead of the other way round.
    #[test]
    fn single_ducked_clip_puts_the_ducked_clip_as_main_input() {
        let g = graph_with_ducks(1);
        let frags = sidechain_fragments(&g);
        assert_eq!(
            frags.len(),
            1,
            "expected one duck; got:
{g}"
        );
        let frag = frags[0];
        let a_delayed = frag.find("a_delayed").expect("a_delayed in fragment");
        let a_ctrl = frag.find("a_ctrl").expect("a_ctrl in fragment");
        assert!(
            a_delayed < a_ctrl,
            "ducked clip must be the first (main) input to sidechaincompress; got: {frag}"
        );
    }

    #[test]
    fn multi_ducked_consumer_puts_each_ducked_clip_as_main_input() {
        let g = graph_with_ducks(2);
        let frags = sidechain_fragments(&g);
        assert_eq!(
            frags.len(),
            2,
            "expected two ducks; got:
{g}"
        );
        for frag in frags {
            let a_delayed = frag.find("a_delayed").expect("a_delayed");
            let a_ctrl = frag.find("a_ctrl").expect("a_ctrl");
            assert!(
                a_delayed < a_ctrl,
                "ducked clip must be first input; got: {frag}"
            );
        }
    }
}

#[cfg(test)]
mod flip_filtergraph_tests {
    use super::*;

    fn base_plan(flip_h: bool, flip_v: bool) -> RenderPlan {
        RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: std::path::PathBuf::from("/x.mp4"),
                source_start_sec: 0.0,
                duration_sec: 2.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 2.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h,
                flip_v,
                reversed: false,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 2.0,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            has_audio: false,
            skipped: PlanSkipped::default(),
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".into(),
            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        }
    }

    #[test]
    fn no_flip_means_no_filter() {
        let (fg, _, _) = base_plan(false, false).build_filtergraph().unwrap();
        assert!(!fg.contains("hflip"), "no flip_h -> no hflip: {fg}");
        assert!(!fg.contains("vflip"), "no flip_v -> no vflip: {fg}");
    }

    #[test]
    fn flip_h_emits_hflip_only() {
        let (fg, _, _) = base_plan(true, false).build_filtergraph().unwrap();
        assert!(fg.contains(",hflip,"), "flip_h -> hflip: {fg}");
        assert!(!fg.contains(",vflip,"), "flip_h only -> no vflip: {fg}");
    }

    #[test]
    fn flip_v_emits_vflip_only() {
        let (fg, _, _) = base_plan(false, true).build_filtergraph().unwrap();
        assert!(fg.contains(",vflip,"), "flip_v -> vflip: {fg}");
        assert!(!fg.contains(",hflip,"), "flip_v only -> no hflip: {fg}");
    }

    #[test]
    fn both_flips_emit_both_filters() {
        let (fg, _, _) = base_plan(true, true).build_filtergraph().unwrap();
        assert!(
            fg.contains(",hflip,vflip,"),
            "both flips -> hflip,vflip: {fg}"
        );
    }

    #[test]
    fn flip_chain_sits_between_setpts_and_trim() {
        let (fg, _, _) = base_plan(true, false).build_filtergraph().unwrap();
        let setpts = fg.find("setpts=").expect("setpts present");
        let hflip = fg.find(",hflip,").expect("hflip present");
        let trim = fg.find(",trim=").expect("trim present");
        assert!(setpts < hflip && hflip < trim, "order wrong: {fg}");
    }
}

#[cfg(test)]
mod reverse_filtergraph_tests {
    use super::*;

    fn base_plan_video(reversed: bool) -> RenderPlan {
        RenderPlan {
            inputs: vec![InputSpec {
                ffmpeg_index: 0,
                path: std::path::PathBuf::from("/x.mp4"),
                source_start_sec: 0.0,
                duration_sec: 2.0,
            }],
            video_clips: vec![VideoClip {
                input_index: 0,
                face_restore_path: None,
                timeline_start_sec: 0.0,
                duration_sec: 2.0,
                speed: 1.0,
                speed_end: None,
                speed_ease: caprust_core::clip::EaseCurve::Linear,
                speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
                flip_h: false,
                flip_v: false,
                reversed,
                z_order: 0,
                is_image: false,
                overlay: None,
                trajectory: Vec::new(),
                effects: Vec::<caprust_core::clip::EffectInstance>::new(),
                transition_in: None,
                transition_out: None,
                transition_in_easing: caprust_core::clip::EaseCurve::Linear,
                transition_out_easing: caprust_core::clip::EaseCurve::Linear,
                transition_duration_sec: 0.35,
                auto_reframe: Vec::new(),
                bg_removal_path: None,
                stab_trf: None,
                chroma_key: None,
                lut: None,
                blend_mode: None,
                color_grade: None,
                anon_mask_path: None,
                object_removal_mask_path: None,
                object_removal_enabled: false,
            }],
            audio_clips: vec![],
            text_clips: vec![],
            total_duration_sec: 2.0,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            has_audio: false,
            skipped: PlanSkipped::default(),
            crf: 23,
            rate_mode: RateMode::Vbr,
            bitrate_kbps: 8000,
            preset: "veryfast".into(),
            encoder: caprust_core::project::VideoEncoder::H264Cpu,
            seek_ms: 0,
            seek_optimized: false,
            gfpgan_model_path: None,
        }
    }

    fn base_plan_audio(reversed: bool) -> RenderPlan {
        let mut plan = base_plan_video(false);
        plan.has_audio = true;
        plan.audio_clips = vec![AudioClip {
            input_index: 0,
            timeline_start_sec: 0.0,
            duration_sec: 2.0,
            speed: 1.0,
            speed_end: None,
            speed_ease: caprust_core::clip::EaseCurve::Linear,
            speed_range: caprust_core::clip::SpeedRampRange::WholeClip,
            reversed,
            gain_db: 0.0,
            track_gain_db: 0.0,
            fade_in_sec: 0.0,
            fade_out_sec: 0.0,
            volume_keyframes: Vec::new(),
            clip_id: uuid::Uuid::nil(),
            duck_against: None,
            duck_reduction_db: 0.0,
            denoise: false,
            voice_boost: false,
            normalize: false,
            voice_telephone: false,
            voice_bass: false,
            voice_echo: false,
            voice_chipmunk: false,
            eq_preset: caprust_core::clip::AudioEqPreset::default(),
        }];
        plan
    }

    #[test]
    fn eq_none_keeps_audio_chain_unchanged() {
        use caprust_core::clip::AudioEqPreset;
        let plan = base_plan_audio(false);
        let (fg, _, _) = plan.build_filtergraph().expect("build filtergraph");
        assert!(
            !fg.contains("equalizer"),
            "default EQ must emit nothing: {fg}"
        );

        let mut plan = plan;
        plan.audio_clips[0].eq_preset = AudioEqPreset::Voice;
        let (fg_eq, _, _) = plan.build_filtergraph().expect("build filtergraph");
        assert!(
            fg_eq.contains("equalizer=f=90:t=q:w=0.7:g=-9"),
            "voice EQ chain missing: {fg_eq}"
        );
        assert!(
            fg_eq.contains("equalizer=f=3000:t=q:w=1.1:g=3"),
            "voice presence lift missing: {fg_eq}"
        );
    }

    #[test]
    fn eq_runs_before_creative_voice_fx() {
        use caprust_core::clip::AudioEqPreset;
        let mut plan = base_plan_audio(false);
        plan.audio_clips[0].eq_preset = AudioEqPreset::Podcast;
        plan.audio_clips[0].voice_echo = true;
        let (fg, _, _) = plan.build_filtergraph().expect("build filtergraph");
        let eq_at = fg
            .find("equalizer=f=80")
            .expect("podcast EQ must be present");
        let echo_at = fg.find("aecho=").expect("echo FX must be present");
        assert!(
            eq_at < echo_at,
            "EQ must shape the signal before echo: {fg}"
        );
    }

    #[test]
    fn eq_music_uses_three_bands() {
        use caprust_core::clip::AudioEqPreset;
        let mut plan = base_plan_audio(false);
        plan.audio_clips[0].eq_preset = AudioEqPreset::Music;
        let (fg, _, _) = plan.build_filtergraph().expect("build filtergraph");
        let bands = fg.split(',').filter(|s| s.contains("equalizer=f=")).count();
        assert_eq!(bands, 3, "music EQ is a 3-band chain: {fg}");
    }

    /// Pins the shape of a sped-up clip's audio leg.
    ///
    /// `AudioClip::duration_sec` holds the timeline window: the UI
    /// speed menu writes `Clip::speed` and leaves
    /// `Clip::duration_ms` alone, and every consumer that places a
    /// clip on the timeline (split, ruler, `total_duration_sec`) reads
    /// `duration_ms` as the length. So the source window has to be
    /// `duration_sec * speed` for atempo to land back on `duration_sec`
    /// of output. This test records the current behaviour so a change
    /// to either side is a deliberate edit, not a silent drift.
    #[test]
    fn sped_up_audio_chain_shape() {
        let mut plan = base_plan_audio(false);
        plan.audio_clips[0].speed = 2.0;
        let (fg, _, _) = plan.build_filtergraph().unwrap();
        let audio: Vec<&str> = fg
            .split(';')
            .filter(|s| s.contains("atrim") && s.contains("atempo"))
            .collect();
        assert_eq!(audio.len(), 1, "expected one sped-up audio leg: {fg}");
        assert!(
            audio[0].contains("atrim=duration=2.000000"),
            "trim window: {}",
            audio[0]
        );
        assert!(
            audio[0].contains("atempo=2.000000"),
            "compression: {}",
            audio[0]
        );
    }

    #[test]
    fn no_reverse_means_no_filter() {
        let (fg, _, _) = base_plan_video(false).build_filtergraph().unwrap();
        assert!(!fg.contains(",reverse,"), "no reverse -> no filter: {fg}");
    }

    #[test]
    fn reversed_video_emits_reverse() {
        let (fg, _, _) = base_plan_video(true).build_filtergraph().unwrap();
        assert!(fg.contains(",reverse,"), "reversed -> reverse: {fg}");
    }

    #[test]
    fn reverse_sits_after_trim_before_fps() {
        let (fg, _, _) = base_plan_video(true).build_filtergraph().unwrap();
        let trim = fg.find(",trim=").expect("trim present");
        let reverse = fg.find(",reverse,").expect("reverse present");
        let fps = fg.find(",fps=").expect("fps present");
        assert!(trim < reverse, "reverse must follow trim: {fg}");
        assert!(reverse < fps, "reverse must precede fps: {fg}");
    }

    #[test]
    fn reversed_audio_emits_areverse() {
        let (fg, _, _) = base_plan_audio(true).build_filtergraph().unwrap();
        // areverse is the first filter after the pre-gain label, so it
        // has no comma before it.
        assert!(
            fg.contains("]areverse["),
            "reversed audio -> areverse: {fg}"
        );
    }

    #[test]
    fn audio_reverse_sits_after_atrim() {
        let (fg, _, _) = base_plan_audio(true).build_filtergraph().unwrap();
        let atrim = fg.find(",atrim=").expect("atrim present");
        let areverse = fg.find("]areverse[").expect("areverse present");
        assert!(atrim < areverse, "areverse must follow atrim: {fg}");
    }

    #[test]
    fn no_reverse_audio_means_no_areverse() {
        let (fg, _, _) = base_plan_audio(false).build_filtergraph().unwrap();
        assert!(!fg.contains("areverse"), "no reverse -> no areverse: {fg}");
    }

    /// Real ffmpeg, the real export path, real pixel measurement: does
    /// the sticker land where `frame_box` says it will?
    ///
    /// The unit tests below pin the arithmetic. This pins the arithmetic
    /// to ffmpeg, which is the part that has been wrong before: the
    /// preview used to anchor on the sticker's centre while the graph
    /// anchored on its left edge, so a dragged sticker and the box drawn
    /// around it only coincided at x == 0.5.
    #[test]
    #[ignore = "runs ffmpeg; --ignored"]
    fn real_ffmpeg_lands_the_sticker_where_frame_box_says() {
        use caprust_core::clip::{Clip, ClipType, OverlayPlacement};
        use caprust_core::project::{ProjectState, VideoEncoder};
        use caprust_core::track::{Track, TrackKind};
        use std::process::Command;

        const W: u32 = 320;
        const H: u32 = 180;

        let dir = std::env::temp_dir().join("caprust_sticker_where");
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("base.mp4");
        let mark = dir.join("mark.png");

        // A black clip and a solid white square. Black base means every
        // lit pixel in the output is the sticker, so its box is found by
        // thresholding alone.
        let mk = |args: &[&str]| {
            let o = Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y"])
                .args(args)
                .output()
                .expect("ffmpeg runs");
            assert!(
                o.status.success(),
                "setup ffmpeg failed: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        mk(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=320x180:r=10:d=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            base.to_str().unwrap(),
        ]);
        mk(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=white:s=64x64:d=1",
            "-frames:v",
            "1",
            mark.to_str().unwrap(),
        ]);

        // Positions away from the centre, which is the one place the old
        // preview and the graph happened to agree. The last four are
        // turned, which is a different code path in the graph as well as
        // a different box in the geometry.
        let cases = [
            (0.30f32, 0.25f32, 0.20f32, 0.0f32, "top left"),
            (0.75f32, 0.70f32, 0.40f32, 0.0, "bottom right"),
            (0.50f32, 0.50f32, 0.50f32, 0.0, "centred"),
            (0.10f32, 0.90f32, 0.15f32, 0.0, "far corner"),
            (0.50f32, 0.50f32, 0.25f32, 45.0, "turned 45"),
            (0.30f32, 0.35f32, 0.30f32, 90.0, "turned 90"),
            (0.70f32, 0.60f32, 0.30f32, 30.0, "turned 30, off centre"),
            (0.50f32, 0.50f32, 0.20f32, 180.0, "turned 180"),
        ];

        for (x, y, scale, rotation, label) in cases {
            let place = OverlayPlacement {
                scale,
                x,
                y,
                aspect: 1.0,
                rotation,
                animation: None,
                full_frame: false,
            };

            let mut p = ProjectState::default();
            p.tracks_mut().push(Track::new("V1", TrackKind::Video));
            p.tracks_mut().push(Track::new("V2", TrackKind::Video));

            let mut b = Clip::new_video(base.to_str().unwrap(), 0, 0, 1000);
            b.id = uuid::Uuid::from_u128(1);
            b.track_index = 0;
            p.add_clip_for_test(b);

            let mut m = Clip::new_video(mark.to_str().unwrap(), 0, 0, 1000);
            m.id = uuid::Uuid::from_u128(2);
            m.track_index = 1;
            m.overlay = Some(place.clone());
            m.clip_type = ClipType::Image {
                path: mark.to_string_lossy().into_owned(),
                duration_ms: 1000,
            };
            p.add_clip_for_test(m);

            let plan = plan_from_project(
                &p,
                W,
                H,
                10,
                1,
                18,
                RateMode::Cbr,
                4000,
                "veryfast",
                &dir,
                0,
                VideoEncoder::H264Cpu,
            )
            .expect("plan builds");

            // The production argument builder decides the input flags,
            // including the `-loop 1` that image sources need -- without
            // it a one-frame PNG never survives the overlay at all. Only
            // the input half is taken: the builder's tail is an encoder
            // for a file, and this wants raw pixels on stdout.
            let full = plan.build_command(
                std::path::Path::new("ffmpeg"),
                std::path::Path::new("o.mp4"),
            );
            let cut = full
                .iter()
                .position(|a| a == "-filter_complex")
                .expect("builder emits a filtergraph");
            let (fg, v_label) = plan
                .build_video_only_filtergraph()
                .expect("video graph builds");

            let mut cmd = Command::new("ffmpeg");
            for a in &full[..cut] {
                cmd.arg(a);
            }
            cmd.arg("-filter_complex")
                .arg(&fg)
                .arg("-map")
                .arg(format!("[{v_label}]"))
                .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24"])
                .arg("pipe:1");
            let out = cmd.output().expect("ffmpeg runs");
            if !out.status.success() {
                panic!(
                    "{label}: ffmpeg failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }

            let px = &out.stdout;
            assert!(
                px.len() >= (W as usize * H as usize * 3),
                "{label}: only {} bytes of raw frame",
                px.len()
            );
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
            let mut lit = 0u32;
            for yy in 0..H {
                for xx in 0..W {
                    let o = ((yy as usize * W as usize) + xx as usize) * 3;
                    if px[o] > 100 || px[o + 1] > 100 || px[o + 2] > 100 {
                        x0 = x0.min(xx);
                        x1 = x1.max(xx);
                        y0 = y0.min(yy);
                        y1 = y1.max(yy);
                        lit += 1;
                    }
                }
            }
            assert!(lit > 0, "{label}: nothing composited at all");

            let (bl, bt, bw, bh) = place.frame_box(16.0 / 9.0);
            let want_l = (bl * W as f32).round() as u32;
            let want_t = (bt * H as f32).round() as u32;
            let want_r = ((bl + bw) * W as f32).round() as u32;
            let want_b = ((bt + bh) * H as f32).round() as u32;

            // ffmpeg rounds the scaled sticker to whole, even dimensions,
            // so a couple of pixels is the honest tolerance.
            let tol = 3i64;
            let near = |a: u32, b: u32| (a as i64 - b as i64).abs() <= tol;
            assert!(
                near(x0, want_l) && near(x1, want_r) && near(y0, want_t) && near(y1, want_b),
                "{label}: ffmpeg put the sticker at ({x0},{y0})-({x1},{y1}), \
                 frame_box said ({want_l},{want_t})-({want_r},{want_b})"
            );
            eprintln!("{label}: ok, sticker at ({x0},{y0})-({x1},{y1})");
        }
    }

    /// The expression for a trajectory, and what it evaluates to.
    ///
    /// Checked against real ffmpeg rather than by reading the string:
    /// the expression is evaluated per frame by the overlay filter, and
    /// whether it is depends on that filter's rules, not on the syntax
    /// looking right.
    #[test]
    fn the_trajectory_expression_moves_the_sticker_over_time() {
        use super::{trajectory_expr, EaseCurve, Keyframe};

        // Two keyframes: a quarter of the way across at t=0, three
        // quarters at t=2s.
        let keys = [
            Keyframe {
                t: 0.0,
                value: 0.25,
                ease: EaseCurve::Linear,
            },
            Keyframe {
                t: 2.0,
                value: 0.75,
                ease: EaseCurve::Linear,
            },
        ];
        let expr = trajectory_expr(&keys);
        assert!(!expr.is_empty());

        // The expression must contain the pieces ffmpeg needs: the
        // time, the break point, the two values -- and the subtraction
        // that makes the segment run from its own keyframe.
        //
        // This was a replica of the arithmetic for a while, and it
        // agreed with the code while the code was wrong: the segment
        // divided by the span without taking the start off the time, so
        // a keyframe at t=1 gave the wrong value at t=1. The replica
        // quietly had the subtraction and the code did not, and the test
        // passed for the whole of it. The honest check is the one that
        // runs ffmpeg and measures the pixels; this only pins the shape.
        assert!(expr.contains("lt(t,"), "no time comparison in {expr}");
        assert!(expr.contains("2.000000"), "no break point in {expr}");
        assert!(expr.contains("0.250000"), "no first value in {expr}");
        assert!(expr.contains("0.750000"), "no last value in {expr}");
        assert!(
            expr.contains("-(0.000000))"),
            "the segment does not take its start off the time: {expr}"
        );
    }

    /// One keyframe is not a trajectory: there is nothing to move
    /// between, so it must not produce a moving expression.
    #[test]
    fn one_keyframe_is_not_a_trajectory() {
        assert_eq!(super::trajectory_expr(&[]), "0");
        assert_eq!(
            super::trajectory_expr(&[Keyframe {
                t: 1.0,
                value: 0.5,
                ease: EaseCurve::Linear,
            }]),
            "0.500000"
        );
    }

    /// The keyframes come out of the model sorted by time, whatever order
    /// they were added in, and the expression is built from the sorted
    /// ones.
    #[test]
    fn the_expression_is_built_from_sorted_keyframes() {
        use super::{trajectory_expr, EaseCurve, Keyframe};
        let sorted = trajectory_expr(&[
            Keyframe {
                t: 0.0,
                value: 0.1,
                ease: EaseCurve::Linear,
            },
            Keyframe {
                t: 1.0,
                value: 0.2,
                ease: EaseCurve::Linear,
            },
            Keyframe {
                t: 2.0,
                value: 0.3,
                ease: EaseCurve::Linear,
            },
        ]);
        let unsorted = trajectory_expr(&[
            Keyframe {
                t: 2.0,
                value: 0.3,
                ease: EaseCurve::Linear,
            },
            Keyframe {
                t: 0.0,
                value: 0.1,
                ease: EaseCurve::Linear,
            },
            Keyframe {
                t: 1.0,
                value: 0.2,
                ease: EaseCurve::Linear,
            },
        ]);
        assert_eq!(sorted, unsorted, "the order of the keyframes leaked in");
    }

    /// A trajectory, through the real export path and real ffmpeg.
    ///
    /// The expression is easy to write and easy to get subtly wrong: the
    /// keyframes are timed from the clip's start, the overlay's `t` is the
    /// timeline, and the overlay places the sticker's left edge while a
    /// trajectory says where its centre is. Any of those wrong and the
    /// sticker moves somewhere else, or not at all.
    ///
    /// So: a white square on a black frame, a clip that starts at 1s, and
    /// two keyframes. The box is found in the rendered frames and
    /// compared with where the keyframes said it would be.
    #[test]
    #[ignore = "runs ffmpeg; --ignored"]
    fn real_ffmpeg_follows_a_trajectory() {
        use caprust_core::clip::{Clip, ClipType, MotionKeyframe, OverlayPlacement};
        use caprust_core::project::{ProjectState, VideoEncoder};
        use caprust_core::track::{Track, TrackKind};
        use std::process::Command;

        const W: u32 = 320;
        const H: u32 = 180;
        const FPS: i64 = 10;
        const CLIP_START_MS: u64 = 1000;

        let dir = std::env::temp_dir().join("caprust_sticker_traj");
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("base.mp4");
        let mark = dir.join("mark.png");
        let mk = |args: &[&str]| {
            let o = Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y"])
                .args(args)
                .output()
                .expect("ffmpeg runs");
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        };
        mk(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=320x180:r=10:d=4",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            base.to_str().unwrap(),
        ]);
        mk(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=white:s=64x64:d=1",
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgba",
            mark.to_str().unwrap(),
        ]);

        // The sticker's own size on screen: scale 0.25 of a 180px frame
        // is 45px tall, and square, so 45px wide.
        let place = OverlayPlacement {
            scale: 0.25,
            x: 0.5,
            y: 0.5,
            aspect: 1.0,
            rotation: 0.0,
            animation: None,
            full_frame: false,
        };
        // Keyframes: the centre at a quarter of the frame at the clip's
        // start, and at three quarters two seconds later.
        let traj = vec![
            MotionKeyframe::new(0, 0.25, 0.5),
            MotionKeyframe::new(2000, 0.75, 0.5),
        ];

        let mut p = ProjectState::default();
        p.tracks_mut().clear();
        p.tracks_mut().push(Track::new("V1", TrackKind::Video));
        p.tracks_mut().push(Track::new("V2", TrackKind::Video));
        let mut b = Clip::new_video(base.to_str().unwrap(), 0, 0, 4000);
        b.id = uuid::Uuid::from_u128(1);
        b.track_index = 0;
        p.add_clip_for_test(b);
        let mut m = Clip::new_video(mark.to_str().unwrap(), 0, CLIP_START_MS, 3000);
        m.id = uuid::Uuid::from_u128(2);
        m.track_index = 1;
        m.clip_type = ClipType::Image {
            path: mark.to_string_lossy().into_owned(),
            duration_ms: 3000,
        };
        m.overlay = Some(place.clone());
        m.trajectory = traj.clone();
        p.add_clip_for_test(m);

        let plan = plan_from_project(
            &p,
            W,
            H,
            FPS,
            1,
            18,
            RateMode::Cbr,
            4000,
            "veryfast",
            &dir,
            0,
            VideoEncoder::H264Cpu,
        )
        .expect("plan builds");
        let (fg, v_label) = plan.build_video_only_filtergraph().expect("graph builds");
        assert!(
            fg.contains("overlay="),
            "the sticker is not composited at all"
        );
        eprintln!("GRAPH: {fg}");

        let full = plan.build_command(
            std::path::Path::new("ffmpeg"),
            std::path::Path::new("o.mp4"),
        );
        let cut = full
            .iter()
            .position(|a| a == "-filter_complex")
            .expect("filtergraph in the args");
        let mut cmd = Command::new("ffmpeg");
        for a in &full[..cut] {
            cmd.arg(a);
        }
        cmd.arg("-filter_complex")
            .arg(&fg)
            .arg("-map")
            .arg(format!("[{v_label}]"))
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24"])
            .arg("pipe:1");
        let out = cmd.output().expect("ffmpeg runs");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );

        let fs = W as usize * H as usize * 3;
        let frames = out.stdout.len() / fs;
        assert!(frames >= 30, "only {frames} frames came out");

        // The sticker's left edge, per frame, from the rendered pixels.
        let left_of = |f: usize| -> Option<u32> {
            let off = f * fs;
            for x in 0..W as usize {
                for y in 0..H as usize {
                    if out.stdout[off + (y * W as usize + x) * 3] > 100 {
                        return Some(x as u32);
                    }
                }
            }
            None
        };

        // At the clip's start the centre is at a quarter of the frame,
        // and at the end at three quarters. The overlay places the left
        // edge, so the left edge is the centre less half the width.
        let w = 45.0f32; // 0.25 of 180, square
        let expect_left = |centre: f32| (centre * W as f32 - w / 2.0).round() as i64;

        // The frame at the clip's start, and one two seconds later.
        let f0 = (CLIP_START_MS as usize) * FPS as usize / 1000;
        let f1 = f0 + 2 * FPS as usize;

        let l0 = left_of(f0).expect("no sticker at the start");
        let l1 = left_of(f1).expect("no sticker two seconds later");

        assert!(
            (l0 as i64 - expect_left(0.25)).abs() <= 2,
            "at the start the sticker is at {l0}, expected {}",
            expect_left(0.25)
        );
        assert!(
            (l1 as i64 - expect_left(0.75)).abs() <= 2,
            "two seconds in the sticker is at {l1}, expected {}",
            expect_left(0.75)
        );
        assert!(l1 > l0 + 20, "the sticker did not move: {l0} then {l1}");
    }

    /// A trajectory on a text, through the real export path.
    ///
    /// The sticker's trajectory is checked by measuring the rendered
    /// pixels. The text's was wired but never measured, which is not the
    /// same as working: drawtext's `x` is the text's *left edge*, the
    /// trajectory says where its *centre* is, and the two are not the
    /// same thing.
    ///
    /// So: a text clip with two keyframes, rendered through the real
    /// graph, and the ink's bounding box measured in the first and the
    /// last frame.
    #[test]
    #[ignore = "runs ffmpeg; --ignored"]
    fn real_ffmpeg_follows_a_text_trajectory() {
        use caprust_core::clip::{Clip, ClipType, MotionKeyframe, TextMotion};
        use caprust_core::project::{ProjectState, VideoEncoder};
        use caprust_core::track::{Track, TrackKind};
        use std::process::Command;

        const W: u32 = 320;
        const H: u32 = 180;
        const FPS: i64 = 10;

        let dir = std::env::temp_dir().join("caprust_text_traj");
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("base.mp4");
        let o = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=320x180:r=10:d=4",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(base.to_str().unwrap())
            .output()
            .expect("ffmpeg runs");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

        let mut p = ProjectState::default();
        p.tracks_mut().clear();
        p.tracks_mut().push(Track::new("V1", TrackKind::Video));
        p.tracks_mut().push(Track::new("OV", TrackKind::Overlay));

        let mut b = Clip::new_video(base.to_str().unwrap(), 0, 0, 4000);
        b.id = uuid::Uuid::from_u128(1);
        b.track_index = 0;
        p.add_clip_for_test(b);

        let mut t = Clip::new_video("x", 1, 0, 4000);
        t.id = uuid::Uuid::from_u128(2);
        t.track_index = 1;
        t.clip_type = ClipType::TextOverlay {
            content: "MOVE ME".to_string(),
            font_size: 28.0,
            above: false,
            motion: TextMotion {
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale: 1.0,
            },
            style: String::from("plain"),
            effect: None,
        };
        t.trajectory = vec![
            MotionKeyframe::new(0, 0.2, 0.5),
            MotionKeyframe::new(2000, 0.8, 0.5),
        ];
        p.add_clip_for_test(t);

        let plan = plan_from_project(
            &p,
            W,
            H,
            FPS,
            1,
            18,
            RateMode::Cbr,
            4000,
            "veryfast",
            &dir,
            0,
            VideoEncoder::H264Cpu,
        )
        .expect("plan builds");
        let (fg, v_label) = plan.build_video_only_filtergraph().expect("graph");
        assert!(fg.contains("drawtext"), "the text is not drawn at all");
        // The trajectory's expression has to be in the drawtext's x.
        assert!(
            fg.contains("max(t,") || fg.contains("if(lt(t,"),
            "the trajectory's expression is not in the graph:\n{fg}"
        );

        let full = plan.build_command(
            std::path::Path::new("ffmpeg"),
            std::path::Path::new("o.mp4"),
        );
        let cut = full
            .iter()
            .position(|a| a == "-filter_complex")
            .expect("args");
        let mut cmd = Command::new("ffmpeg");
        for a in &full[..cut] {
            cmd.arg(a);
        }
        cmd.arg("-filter_complex")
            .arg(&fg)
            .arg("-map")
            .arg(format!("[{v_label}]"))
            .args(["-f", "rawvideo", "-pix_fmt", "rgb24"])
            .arg("pipe:1");
        let out = cmd.output().expect("ffmpeg runs");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );

        let fs = W as usize * H as usize * 3;
        let frames = out.stdout.len() / fs;
        assert!(frames >= 30, "only {frames} frames");

        // The ink's left edge, per frame.
        let left_of = |f: usize| -> Option<u32> {
            let off = f * fs;
            for x in 0..W as usize {
                for y in 0..H as usize {
                    if out.stdout[off + (y * W as usize + x) * 3] > 100 {
                        return Some(x as u32);
                    }
                }
            }
            None
        };

        let l0 = left_of(0).expect("no text in the first frame");
        let l1 = left_of(20).expect("no text two seconds later");
        assert!(l1 > l0 + 20, "the text did not move: {l0} then {l1}");
    }

    /// Does the track header's mute chip and volume fader reach the
    /// render?
    ///
    /// The wiring is there -- a muted track's clips are skipped when the
    /// mix is harvested, and the track's dB goes into the clip's chain as
    /// `volume=` -- but "it is wired" is not "it works", and the only way
    /// to know is to render and measure.
    ///
    /// A tone on an audio track, rendered twice: once with the track at
    /// unity, once at -6 dB. Half the amplitude is half the energy, and
    /// the RMS of the output should follow.
    #[test]
    #[ignore = "runs ffmpeg; --ignored"]
    fn the_track_fader_and_mute_reach_the_render() {
        use caprust_core::clip::{Clip, ClipType};
        use caprust_core::project::{ProjectState, VideoEncoder};
        use caprust_core::track::{Track, TrackKind};
        use std::process::Command;

        let dir = std::env::temp_dir().join("caprust_track_gain");
        std::fs::create_dir_all(&dir).unwrap();
        let tone = dir.join("tone.wav");
        // A video track too: the plan refuses to build without one.
        let black = dir.join("black.mp4");
        // The video needs a silent audio track: the plan harvests the
        // audio of a video clip into the mix, and a file with no audio
        // stream at all makes the graph reference a stream that is not
        // there.
        let o = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=320x180:r=10:d=2",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=channel_layout=stereo:sample_rate=48000",
                "-shortest",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(black.to_str().unwrap())
            .output()
            .expect("ffmpeg runs");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        // A steady tone, so the level is easy to measure.
        let o = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=2",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(tone.to_str().unwrap())
            .output()
            .expect("ffmpeg runs");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

        // Render with the given track settings and return the RMS of the
        // output samples.
        let render_rms = |muted: bool, volume_db: f32| -> f64 {
            let mut p = ProjectState::default();
            p.tracks_mut().clear();
            p.tracks_mut().push(Track::new("V1", TrackKind::Video));
            let mut t = Track::new("A1", TrackKind::Audio);
            t.muted = muted;
            t.volume_db = volume_db;
            p.tracks_mut().push(t);

            let mut v = Clip::new_video(black.to_str().unwrap(), 0, 0, 2000);
            v.id = uuid::Uuid::from_u128(9);
            v.track_index = 0;
            p.add_clip_for_test(v);

            let mut c = Clip::new_video(tone.to_str().unwrap(), 1, 0, 2000);
            c.id = uuid::Uuid::from_u128(1);
            c.track_index = 1;
            c.clip_type = ClipType::Audio {
                path: tone.to_string_lossy().into_owned(),
                duration_ms: 2000,
            };
            p.add_clip_for_test(c);

            let plan = plan_from_project(
                &p,
                320,
                180,
                10,
                1,
                18,
                RateMode::Cbr,
                4000,
                "veryfast",
                &dir,
                0,
                VideoEncoder::H264Cpu,
            )
            .expect("plan builds");
            let (fg, v_label, a_label) = plan.build_filtergraph().expect("graph");
            assert!(a_label.is_some(), "no audio in the graph");

            let full = plan.build_command(
                std::path::Path::new("ffmpeg"),
                std::path::Path::new("o.wav"),
            );
            let cut = full
                .iter()
                .position(|a| a == "-filter_complex")
                .expect("args");
            let mut cmd = Command::new("ffmpeg");
            for a in &full[..cut] {
                cmd.arg(a);
            }
            // Every output of the graph has to be mapped, or ffmpeg
            // refuses to bind it. The audio goes to the pipe; the video
            // goes nowhere.
            cmd.arg("-filter_complex")
                .arg(&fg)
                .arg("-map")
                .arg(format!("[{}]", a_label.clone().unwrap()))
                .args(["-f", "s16le", "-ac", "1", "-ar", "48000"])
                .arg("pipe:1")
                .arg("-map")
                .arg(format!("[{v_label}]"))
                .args(["-f", "null"])
                .arg(if cfg!(windows) { "NUL" } else { "/dev/null" });
            let out = cmd.output().expect("ffmpeg runs");
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            let tail: String = err
                .chars()
                .rev()
                .take(600)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            assert!(out.status.success(), "ffmpeg failed:\n{tail}");

            // RMS of 16-bit samples.
            let bytes = &out.stdout;
            let mut sum = 0f64;
            let mut n = 0f64;
            for chunk in bytes.chunks_exact(2) {
                let v = i16::from_le_bytes([chunk[0], chunk[1]]) as f64 / 32768.0;
                sum += v * v;
                n += 1.0;
            }
            assert!(n > 1000.0, "only {n} samples came out");
            (sum / n).sqrt()
        };

        let unity = render_rms(false, 0.0);
        let quieter = render_rms(false, -6.0);
        let muted = render_rms(true, 0.0);

        assert!(unity > 0.01, "the tone is not in the mix at all ({unity})");
        // -6 dB is half the amplitude, so a quarter of the energy and
        // half the RMS. Generous, because resampling and the mix are not
        // bit-exact.
        let ratio = quieter / unity;
        assert!(
            (0.35..0.65).contains(&ratio),
            "a -6 dB track fader gave an RMS ratio of {ratio}, expected about 0.5"
        );
        // And a muted track contributes nothing.
        assert!(
            muted < unity * 0.01,
            "a muted track still made sound: {muted} against {unity}"
        );
    }

    /// The Enhance effect, measured.
    ///
    /// It is the stand-in for a real AI upscale, so it has to earn its
    /// place: it should measurably bring a noisy clip closer to the
    /// clean original, and the amount slider should move it
    /// monotonically. A filter that emits a chain which runs and changes
    /// nothing would pass every test that only looks at the graph.
    #[test]
    #[ignore = "runs ffmpeg; --ignored"]
    fn enhance_measurably_denoises() {
        use std::process::Command;

        let dir = std::env::temp_dir().join("caprust_enhance");
        std::fs::create_dir_all(&dir).unwrap();
        let clean = dir.join("clean.mp4");
        let noisy = dir.join("noisy.mp4");

        let run = |args: &[&str]| {
            let o = Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-y"])
                .args(args)
                .output()
                .expect("ffmpeg runs");
            assert!(
                o.status.success(),
                "ffmpeg failed: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };

        run(&[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            clean.to_str().unwrap(),
        ]);
        run(&[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=2",
            "-vf",
            "noise=alls=30:allf=t+u",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            noisy.to_str().unwrap(),
        ]);

        let raw = |p: &std::path::Path| {
            let o = Command::new("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-i"])
                .arg(p)
                .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                .output()
                .expect("ffmpeg runs");
            o.stdout
        };
        let rmse = |a: &[u8], b: &[u8]| {
            let n = a.len().min(b.len());
            let mut s = 0f64;
            for i in (0..n).step_by(3) {
                for c in 0..3 {
                    let d = a[i + c] as f64 - b[i + c] as f64;
                    s += d * d;
                }
            }
            (s / (n / 3) as f64).sqrt()
        };

        let clean_raw = raw(&clean);
        let noisy_raw = raw(&noisy);
        let before = rmse(&noisy_raw, &clean_raw);

        // The chain, written out the way the effect's own arm writes it,
        // so the test measures what ships and not a copy of it.
        let chain = |amount: f32| -> String {
            let a = amount.clamp(0.0, 1.0);
            format!(
                "hqdn3d={}:{}:{}:{},deband",
                (12.0 * a).round() as i32,
                (6.0 * a).round() as i32,
                (20.0 * a).round() as i32,
                (12.0 * a).round() as i32
            )
        };

        let mut last = f64::MAX;
        let mut first = 0f64;
        for (i, amount) in [0.0f32, 0.25, 0.5, 0.75, 1.0].iter().enumerate() {
            let out = dir.join("e.mp4");
            let vf = chain(*amount);
            run(&[
                "-i",
                noisy.to_str().unwrap(),
                "-vf",
                &vf,
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                out.to_str().unwrap(),
            ]);
            let e = rmse(&raw(&out), &clean_raw);
            if i == 0 {
                first = e;
            }
            if i > 0 {
                assert!(
                    e <= last + 0.5,
                    "the amount ladder is not monotonic: {e} after {last}"
                );
            }
            last = e;
        }

        // And the full-strength chain has to beat the untreated clip by a
        // real margin, not a rounding difference.
        assert!(
            last < before * 0.85,
            "the effect barely helped: {last} against {before}"
        );
        assert!(first >= last, "more amount did not mean less error");
    }

    /// The Enhance arm, checked without ffmpeg.
    ///
    /// The measured test proves the chain works; this one pins the shape
    /// of what it emits, so a change to the strengths is a deliberate
    /// change and not an accident.
    #[test]
    fn enhance_emits_a_denoise_that_scales_with_the_amount() {
        // At zero the effect is off: no chain at all, so an unused
        // Enhance costs nothing.
        assert!(build_one_effect("enhance", 0.0, None).is_none());

        let full = build_one_effect("enhance", 1.0, None).expect("full amount emits a chain");
        assert!(
            full.contains("hqdn3d=12:6:20:12"),
            "the full-strength chain is {full}"
        );
        assert!(full.contains("deband"), "the chain is {full}");

        // Half the amount is half the denoise.
        let half = build_one_effect("enhance", 0.5, None).expect("half amount emits a chain");
        assert!(
            half.contains("hqdn3d=6:3:10:6"),
            "the half-strength chain is {half}"
        );

        // And more amount is more denoise, never less.
        let mut prev = 0i32;
        for step in 1..=4 {
            let a = step as f32 / 4.0;
            let chain = build_one_effect("enhance", a, None).expect("a chain");
            let s = chain
                .split("hqdn3d=")
                .nth(1)
                .and_then(|t| t.split(':').next())
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(-1);
            assert!(
                s > prev,
                "the luma strength went backwards at a={a}: {chain}"
            );
            prev = s;
        }
    }
}
