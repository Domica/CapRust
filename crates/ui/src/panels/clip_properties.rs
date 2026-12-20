//! Clip properties panel — Video / Sound / Effects tabs.

use crate::i18n_helper::tr;
use crate::theme::tokens::{space, text};
use crate::widgets::button;
use crate::widgets::chip;
use crate::widgets::switch;
use caprust_core::{
    models::{ModelRegistry, ModelStatus},
    AppSettings, Clip, ClipType, ProjectState,
};
use caprust_media_io::inference_backend::BackendType;
use egui::Ui;
use egui_phosphor::regular as ph;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropertiesTab {
    #[default]
    Video,
    Sound,
    Effects,
    /// Only offered for a clip that carries an `OverlayPlacement`. A
    /// sticker is a still with no speed, no transitions and no audio, so
    /// the video tab's controls are either meaningless or actively wrong
    /// on it.
    Sticker,
    /// Keyframed movement, for text and for stickers. The same tab and
    /// the same keyframes for both.
    Trajectory,
    /// Generic per-property keyframe tracks (scale, rotation, opacity, effect amount, etc.).
    KeyframeTracks,
}

#[derive(Debug, Default)]
pub struct PropertiesState {
    pub tab: PropertiesTab,
    /// The clip whose tab state was last normalised. Keeps that
    /// normalisation from running every frame, which would undo a click
    /// before the frame after it.
    pub tab_normalised_for: Option<uuid::Uuid>,
    /// Pending edits to be committed via SetClipCommand.
    pub pending: Vec<PendingEdit>,
    /// Name typed into the "save effect stack" field. Kept in state so
    /// the text survives repaints while pending edits are drained.
    pub effect_preset_name: String,
    /// Live text buffers for the caption-segment editors, keyed by
    /// (clip_id, segment_idx). Populated on first render, edited in
    /// place, and dropped when the edit commits (blur / Enter).
    pub caption_edit_buffers: std::collections::HashMap<(Uuid, usize), String>,
    /// The (clip_id, idx) currently holding keyboard focus in a caption
    /// editor. Used to detect blur → commit.
    pub caption_edit_focus: Option<(Uuid, usize)>,
    /// Draft text for adding a caption segment by hand, keyed by
    /// clip_id. Lets a clip whisper found no speech in be captioned
    /// without re-running transcription.
    pub caption_new_segment: std::collections::HashMap<Uuid, String>,
    /// Dragged split point in ms relative to the clip, keyed by
    /// (clip_id, segment_idx). Only a click on Split applies it.
    pub caption_split_at: std::collections::HashMap<(Uuid, usize), u64>,
    /// Text buffer for the name field while it has focus.
    pub name_buffer: Option<String>,
    /// True while the name field holds focus (used to detect blur).
    pub name_focus: bool,
    /// Text buffer for the TextOverlay content field while it has focus.
    pub content_buffer: Option<String>,
    /// True while the content field holds focus (used to detect blur).
    pub content_focus: bool,
    /// Set by a timeline double-click on a clip; the next render of
    /// `show` requests keyboard focus on that clip's TextOverlay
    /// content editor. Cleared the moment it is consumed, or on any
    /// frame where the shown clip is not the requested TextOverlay.
    pub focus_content_for: Option<Uuid>,
    /// Last playhead value the panel saw, so "+ Add at playhead" knows
    /// where to drop a new keyframe.
    pub last_playhead_ms: u64,
    /// The inference backend actually in use for the current face-restore
    /// job (after Auto resolution and any CPU fallback).
    pub gfpgan_active_backend: Option<caprust_media_io::inference_backend::BackendType>,
    /// The inference backend actually in use for the current background-removal
    /// job (after Auto resolution and any CPU fallback).
    pub bg_removal_active_backend: Option<BackendType>,
    /// The inference backend actually in use for the current object
    /// segmentation (MobileSAM) job.
    pub segment_active_backend: Option<BackendType>,
    /// The inference backend actually in use for the current inpainting
    /// (LaMa) job.
    pub inpaint_active_backend: Option<BackendType>,
    /// Cached list of clips for the current frame, so dropdowns that
    /// need project-wide candidates (duck-against) do not have to
    /// re-borrow the project while state is mutably borrowed.
    pub last_project_clips: Vec<caprust_core::Clip>,
}

#[derive(Debug)]
pub enum PendingEdit {
    RemoveEffect(String),
    AddEffect(String),
    SetEffectAmount(String, f32),
    SaveEffectPreset(String),
    ApplyEffectPreset(String),
    DeleteEffectPreset(String),
    ClearTransitionIn,
    ClearTransitionOut,
    Speed(f32),
    Reverse(bool),
    FlipH(bool),
    FlipV(bool),
    VolumeDb(f32),
    TrimStart(u64),
    TrimDuration(u64),
    TrackIndex(usize),
    /// Enable/disable object removal (AI inpainting) for a clip.
    SetObjectRemovalEnabled(bool),
    /// Clear the object removal mask for a clip.
    ClearObjectRemovalMask,
    /// Clear the inpainted video for object removal.
    ClearObjectRemovalVideo,
    /// Start object removal job (MobileSAM + LaMa).
    StartObjectRemoval,
    /// Run the real GFPGAN face-restore pre-pass for this clip.
    StartFaceRestore,
    /// Drop the cached restored video (falls back to smartblur).
    ClearFaceRestoreVideo,
    /// Overlay placement for a sticker. `None` clears it and puts the clip
    /// back to filling the frame.
    Overlay(Option<caprust_core::clip::OverlayPlacement>),
    /// The clip's keyframed movement. An empty vector clears it.
    Trajectory(Vec<caprust_core::clip::MotionKeyframe>),
    /// Edit the text of caption segment `idx` on the currently-selected
    /// Captions clip. Committed once per edit (blur or Enter), never
    /// per keystroke.
    CaptionSegmentText {
        idx: usize,
        text: String,
    },
    /// Insert a new caption segment at `idx` with the given span,
    /// relative to the clip. Used for hand-typed captions on a clip
    /// whisper found no speech in.
    CaptionSegmentAdd {
        idx: usize,
        start_ms: u64,
        end_ms: u64,
        text: String,
    },
    /// Remove caption segment `idx`.
    CaptionSegmentRemove {
        idx: usize,
    },
    /// Split caption segment `idx` at `at_ms` (relative to the clip).
    CaptionSegmentSplit {
        idx: usize,
        at_ms: u64,
    },
    /// Merge caption segment `idx` with the one after it.
    CaptionSegmentMerge {
        idx: usize,
    },
    /// Set or clear the clip's display name. Empty string = clear.
    Name(String),
    /// Set the drawtext style id on a TextOverlay clip.
    TextStyle(String),
    /// Replace the text content of a TextOverlay clip. Committed on
    /// blur, never per keystroke.
    TextContent(String),
    /// Replace the visual style of a Captions clip.
    CaptionStyle(caprust_core::clip::CaptionStyle),
    /// Replace the motion transform on a TextOverlay clip.
    TextMotion(caprust_core::clip::TextMotion),
    /// Set or clear the procedural effect on a TextOverlay clip.
    /// Some(Some(e)) = set, Some(None) = clear, None is not used
    /// because this variant is only pushed with an action.
    TextEffect(Option<caprust_core::clip::TextEffect>),
    /// Replace the whole volume automation curve on a clip.
    VolumeKeyframes(Vec<caprust_core::clip::VolumeKeyframe>),
    /// Replace the generic keyframe tracks on a clip.
    KeyframeTracks(Vec<caprust_core::clip::KeyframeTrack>),
    /// Fade-in duration in seconds. UI works in seconds; converted
    /// to ms in the drain handler (SetClipCommand::fade_in_ms).
    FadeInSec(f32),
    /// Fade-out duration in seconds. Same conversion as FadeInSec.
    FadeOutSec(f32),
    /// Apply EBU R128 loudness normalization on this clip's audio.
    AudioNormalize(bool),
    /// Apply spectral denoise on this clip's audio.
    AudioDenoise(bool),
    /// Apply speech-tuned dynamic range compression on this clip.
    AudioVoiceBoost(bool),
    /// Telephone/radio voice on this clip's audio.
    AudioTelephone(bool),
    /// Bass boost on this clip's audio.
    AudioBass(bool),
    /// Slapback echo on this clip's audio.
    AudioEcho(bool),
    /// Chipmunk pitch-up on this clip's audio.
    AudioChipmunk(bool),
    /// Broad 3-band EQ shape. Rendered after normalize, before the
    /// creative voice FX. `None` keeps the original audio path.
    AudioEq(caprust_core::clip::AudioEqPreset),
    /// Set or clear the chroma-key spec on the selected clip.
    /// Some(spec) = enable keying, None = disable.
    ChromaKey(Option<caprust_core::clip::ChromaKeySpec>),
    /// Set or clear the auto-duck sidechain control clip.
    DuckAgainst(Option<Uuid>),
    /// Ducking reduction in dB (negative).
    DuckReductionDb(f32),
    /// Replace the auto-reframe keypoints on the clip. Empty Vec =
    /// clear the pan path and fall back to source fit.
    AutoReframe(Vec<caprust_core::clip::ReframeKeypoint>),
    /// Set or clear the color LUT on the selected clip. Set means
    /// apply (built-in id or custom .cube path); Clear removes it.
    SetLut(String),
    ClearLut,
    /// Set or clear the blend mode on the selected clip.
    /// Some(id) = composite this clip's run with that blend mode,
    /// None = plain overlay.
    BlendMode(Option<String>),
    /// Replace the color grade on the selected clip.
    ColorGrade(caprust_core::clip::ColorGrade),
    /// Start an auto-reframe analysis for the currently-selected
    /// clip. The dispatcher resolves the clip id from the selection
    /// and hands it to start_reframe_job. No payload because the
    /// result arrives asynchronously through reframe_rx.
    StartReframe,
    /// Start a beat analysis for the currently-selected audio clip.
    /// The dispatcher resolves the clip id from the selection, like
    /// StartReframe.
    StartBeatAnalysis,
    /// Start a face-anonymize job for the currently-selected video
    /// clip. Dispatcher resolves the clip id from the selection.
    StartAnon,
    /// Clear the anonymize mask path. The mask file itself stays in
    /// cache until the user clears the project cache.
    ClearAnon,
    /// Split every video clip at this audio clip's beat markers.
    /// One MacroCommand so Ctrl+Z is a single step. No-op with a toast
    /// when the clip has no analysed grid yet.
    StartBeatAutocut,
    /// Clear the background-removal mask path. The mask file itself
    /// stays in cache until the user clears the project cache.
    ClearBgRemoval,
    /// Start a background-removal job for the currently-selected clip.
    /// Dispatcher resolves the clip id from the selection and hands
    /// it to start_bg_removal_job.
    StartBgRemoval,
    /// Start a stabilization detect job for the currently-selected
    /// clip. Dispatcher resolves the clip id and hands it to
    /// start_stab_job (instant-apply when transforms are cached).
    StartStab,
    /// Clear the stabilization transforms path. The .trf file itself
    /// stays in cache, so re-running applies instantly.
    ClearStab,
    /// Enable or disable the speed ramp end. Some(x) = ramp to x.
    SpeedEnd(Option<f32>),
    /// Set the easing curve of the speed ramp.
    SpeedEase(caprust_core::clip::EaseCurve),
    /// Set the range of the speed ramp (whole clip / first N / last N).
    SpeedRange(caprust_core::clip::SpeedRampRange),
    /// Set the in-transition easing curve. Only meaningful when
    /// `transition_in == Some("fade")`.
    TransitionInEasing(caprust_core::clip::EaseCurve),
    /// Set the out-transition easing curve.
    TransitionOutEasing(caprust_core::clip::EaseCurve),
    /// Set the shared transition duration in milliseconds.
    TransitionDuration(u64),
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    project: &mut ProjectState,
    selected: Option<Uuid>,
    state: &mut PropertiesState,
    playhead_ms: u64,
    settings: &AppSettings,
    segment_rx: &Option<std::sync::mpsc::Receiver<crate::media_jobs::SegmentEvent>>,
    inpaint_rx: &Option<std::sync::mpsc::Receiver<crate::media_jobs::InpaintEvent>>,
    gfpgan_rx: &Option<std::sync::mpsc::Receiver<crate::media_jobs::GfpganEvent>>,
) {
    state.last_playhead_ms = playhead_ms;
    state.last_project_clips = project.clips().to_vec();
    let Some(id) = selected else {
        ui.label(
            egui::RichText::new(tr("props-empty"))
                .italics()
                .color(egui::Color32::from_gray(140)),
        );
        return;
    };
    let Some(clip) = project.clip_by_id_mut(id) else {
        ui.label(
            egui::RichText::new(tr("props-empty"))
                .italics()
                .color(egui::Color32::from_gray(140)),
        );
        return;
    };

    // Clear a stale focus request when the shown clip is not the one
    // the timeline asked us to focus. A TextOverlay clip whose id
    // matches keeps the request alive until its content editor below
    // consumes it.
    if state.focus_content_for != Some(clip.id)
        || !matches!(clip.clip_type, ClipType::TextOverlay { .. })
    {
        state.focus_content_for = None;
    }

    // --- Header ---
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(clip_kind_label(clip))
                .strong()
                .size(13.0),
        );
        ui.separator();
        ui.label(
            egui::RichText::new(format_duration(clip.start_time_ms + clip.duration_ms))
                .monospace()
                .color(egui::Color32::from_gray(180)),
        );
    });

    // --- Name ---
    // Editable display name. Empty clears it, falling back to the file
    // name at render time.
    ui.horizontal(|ui| {
        ui.label(tr("props-name"));
        let current = clip.name.clone().unwrap_or_default();
        let mut buf = state.name_buffer.clone().unwrap_or_else(|| current.clone());
        let resp = ui.add(
            egui::TextEdit::singleline(&mut buf)
                .desired_width(f32::INFINITY)
                .hint_text("(file name)"),
        );
        let had_focus = state.name_focus;
        let has_focus = resp.has_focus();
        if has_focus {
            state.name_focus = true;
            state.name_buffer = Some(buf.clone());
        }
        if (had_focus && !has_focus) || (has_focus && ui.input(|i| i.key_pressed(egui::Key::Enter)))
        {
            if buf != current {
                state.pending.push(PendingEdit::Name(buf.clone()));
            }
            state.name_focus = false;
            state.name_buffer = None;
        }
    });
    ui.separator();

    // --- TextOverlay content editor ---
    // Multiline TextEdit that commits on blur (never per keystroke).
    // The clip's render uses `content` directly, so editing here updates
    // both preview and export on the next render pass.
    if let ClipType::TextOverlay { content, .. } = &clip.clip_type {
        ui.horizontal(|ui| {
            ui.label(tr("props-text-content"));
        });
        let mut buf = state
            .content_buffer
            .clone()
            .unwrap_or_else(|| content.clone());
        let resp = ui.add(
            egui::TextEdit::multiline(&mut buf)
                .id(egui::Id::new(("text_content_edit", clip.id)))
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        if state.focus_content_for == Some(clip.id) {
            resp.request_focus();
            state.focus_content_for = None;
        }
        let had_focus = state.content_focus;
        let has_focus = resp.has_focus();
        if has_focus {
            state.content_focus = true;
            state.content_buffer = Some(buf.clone());
        }
        if had_focus && !has_focus && buf != *content {
            state.pending.push(PendingEdit::TextContent(buf));
            state.content_focus = false;
            state.content_buffer = None;
        } else if !has_focus {
            state.content_focus = false;
            state.content_buffer = None;
        }
        ui.separator();
    }

    // --- TextOverlay style picker ---
    if let ClipType::TextOverlay { style, .. } = &clip.clip_type {
        const STYLES: &[(&str, &str)] = &[
            ("default", "asset-text-default"),
            ("bold", "asset-text-bold"),
            ("subtitle", "asset-text-subtitle"),
            ("lower", "asset-text-lower"),
            ("quote", "asset-text-quote"),
            ("caption", "asset-text-caption"),
            ("glow", "asset-text-glow"),
            ("handwrite", "asset-text-handwrite"),
        ];
        let current = if style.is_empty() {
            "default"
        } else {
            style.as_str()
        };
        let current_label = STYLES
            .iter()
            .find(|(id, _)| *id == current)
            .map(|(_, key)| tr(key))
            .unwrap_or_else(|| current.to_string());
        ui.horizontal(|ui| {
            ui.label(tr("props-text-style"));
            egui::ComboBox::from_id_salt("text_style_combo")
                .selected_text(current_label)
                .width(180.0) // model / language combo; component-specific
                .show_ui(ui, |ui| {
                    for (id, key) in STYLES {
                        let selected = *id == current;
                        if chip::chip(ui, tr(key), selected).clicked() && !selected {
                            state
                                .pending
                                .push(PendingEdit::TextStyle((*id).to_string()));
                        }
                    }
                });
        });
        ui.separator();
    }

    // --- TextOverlay: motion transform + procedural effect ---
    // Both are stored on the TextOverlay variant; the UI shows them
    // only for that kind. Rotation is stored for forward-compat but
    // NOT exposed here because drawtext has no rotate filter — a real
    // rotation needs a PNG-overlay refactor (see DIRECTIVES §30).
    if let ClipType::TextOverlay { motion, effect, .. } = &clip.clip_type {
        use caprust_core::clip::{TextEffect, TextEffectKind, TextMotion};

        // --- Motion ---
        let mut m: TextMotion = *motion;
        let mut motion_changed = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("props-text-motion-header")).strong());
            if ui.small_button(tr("props-text-motion-reset")).clicked() {
                m = TextMotion::default();
                motion_changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(tr("props-text-motion-x"));
            motion_changed |= ui
                .add(
                    egui::DragValue::new(&mut m.x)
                        .speed(0.01)
                        .range(-1.0..=1.0)
                        .fixed_decimals(3),
                )
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label(tr("props-text-motion-y"));
            motion_changed |= ui
                .add(
                    egui::DragValue::new(&mut m.y)
                        .speed(0.01)
                        .range(-1.0..=1.0)
                        .fixed_decimals(3),
                )
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label(tr("props-text-motion-scale"));
            motion_changed |= ui
                .add(
                    egui::DragValue::new(&mut m.scale)
                        .speed(0.05)
                        .range(0.1..=5.0)
                        .fixed_decimals(2),
                )
                .changed();
        });
        if motion_changed {
            state.pending.push(PendingEdit::TextMotion(m));
        }

        ui.separator();

        // --- Effect ---
        let cur_effect: Option<TextEffect> = *effect;
        let current_label = match cur_effect {
            None => tr("props-text-effect-none"),
            Some(e) => match e.kind {
                TextEffectKind::Blink => tr("props-text-effect-blink"),
                TextEffectKind::Pulse => tr("props-text-effect-pulse"),
                TextEffectKind::ColorCycle => tr("props-text-effect-color-cycle"),
                TextEffectKind::Typewriter => tr("props-text-effect-typewriter"),
                TextEffectKind::FadeInOut => tr("props-text-effect-fade-in-out"),
                TextEffectKind::Bounce => tr("props-text-effect-bounce"),
            },
        };
        let mut pending_effect: Option<Option<TextEffect>> = None;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("props-text-effect-header")).strong());
            egui::ComboBox::from_id_salt("text_effect_combo")
                .selected_text(current_label)
                .width(180.0)
                .show_ui(ui, |ui| {
                    if chip::chip(ui, tr("props-text-effect-none"), cur_effect.is_none()).clicked()
                        && cur_effect.is_some()
                    {
                        pending_effect = Some(None);
                    }
                    for (k, key) in [
                        (TextEffectKind::Blink, "props-text-effect-blink"),
                        (TextEffectKind::Pulse, "props-text-effect-pulse"),
                        (TextEffectKind::ColorCycle, "props-text-effect-color-cycle"),
                        (TextEffectKind::Typewriter, "props-text-effect-typewriter"),
                        (TextEffectKind::FadeInOut, "props-text-effect-fade-in-out"),
                        (TextEffectKind::Bounce, "props-text-effect-bounce"),
                    ] {
                        let selected = cur_effect.map(|e| e.kind) == Some(k);
                        if chip::chip(ui, tr(key), selected).clicked() && !selected {
                            let mut base = cur_effect.unwrap_or(TextEffect {
                                kind: k,
                                period: 1.0,
                                amount: 1.0,
                            });
                            base.kind = k;
                            pending_effect = Some(Some(base));
                        }
                    }
                });
        });
        if let Some(v) = pending_effect {
            state.pending.push(PendingEdit::TextEffect(v));
        }

        // Period + amount only when an effect is selected.
        if let Some(cur_e) = cur_effect {
            let mut e = cur_e;
            let mut eff_changed = false;
            ui.horizontal(|ui| {
                ui.label(tr("props-text-effect-period"));
                eff_changed |= ui
                    .add(
                        egui::DragValue::new(&mut e.period)
                            .speed(0.05)
                            .range(0.05..=10.0)
                            .fixed_decimals(2),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(tr("props-text-effect-amount"));
                eff_changed |= ui
                    .add(
                        egui::DragValue::new(&mut e.amount)
                            .speed(0.02)
                            .range(0.0..=1.0)
                            .fixed_decimals(2),
                    )
                    .changed();
            });
            if eff_changed {
                state.pending.push(PendingEdit::TextEffect(Some(e)));
            }
        }

        ui.separator();
    }

    // --- Captions: read-only transcript view ---
    //
    // Captions clips have no editable geometry or effects; the useful
    // information is the transcript itself. Show model, language,
    // segment count, and the segment list with timestamps so the user
    // can verify a transcription without opening the .caprust JSON.
    if let ClipType::Captions {
        model_id,
        language,
        segments,
        style: caption_style,
        motion,
        effect,
    } = &clip.clip_type
    {
        let mut local_edits: Vec<PendingEdit> = Vec::new();
        let clip_id = clip.id;
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("props-captions-model"))
                    .small()
                    .color(egui::Color32::from_gray(140)),
            );
            ui.label(egui::RichText::new(model_id).monospace().size(text::S));
            ui.separator();
            ui.label(
                egui::RichText::new(tr("props-captions-language"))
                    .small()
                    .color(egui::Color32::from_gray(140)),
            );
            ui.label(egui::RichText::new(language).monospace().size(text::S));
        });

        let n = segments.len();
        ui.add_space(space::XXS);
        // Hand-typed captions. A clip whisper found no speech in used
        // to dead-end here with "delete this clip" and no way to enter
        // anything, which made a silent clip unusable.
        let mut new_text = state
            .caption_new_segment
            .get(&clip_id)
            .cloned()
            .unwrap_or_default();
        let add_requested = ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut new_text)
                    .id(egui::Id::new(("cap_add", clip_id)))
                    .hint_text(tr("props-captions-add-hint"))
                    .desired_width(260.0),
            );
            ui.add_enabled_ui(!new_text.trim().is_empty(), |ui| {
                ui.button(tr("props-captions-add")).clicked()
            })
            .inner
        });
        if add_requested.inner {
            // New entries start where the previous one ended so they
            // append in order instead of stacking at zero.
            let start = segments.last().map(|s| s.end_ms).unwrap_or(0);
            local_edits.push(PendingEdit::CaptionSegmentAdd {
                idx: segments.len(),
                start_ms: start,
                end_ms: start.saturating_add(2000),
                text: new_text.clone(),
            });
            new_text.clear();
        }
        state.caption_new_segment.insert(clip_id, new_text);
        ui.add_space(space::XXS);

        if n == 0 {
            ui.label(
                egui::RichText::new(tr("props-captions-empty"))
                    .italics()
                    .color(egui::Color32::from_gray(150)),
            );
        } else {
            ui.label(
                egui::RichText::new(if n == 1 {
                    tr("props-captions-segment-one")
                } else {
                    tr("props-captions-segment-many").replace("{n}", &n.to_string())
                })
                .color(egui::Color32::from_gray(200)),
            );
            ui.label(
                egui::RichText::new(tr("props-captions-edit-hint"))
                    .small()
                    .color(egui::Color32::from_gray(140)),
            );
        }
        // --- Style editor ---
        ui.add_space(space::S);
        ui.label(egui::RichText::new(tr("props-captions-style-header")).strong());
        {
            use caprust_core::clip::{CaptionPosition, CaptionStyle};
            let mut cs: CaptionStyle = *caption_style;
            let mut changed = false;

            // Size is authored in one of two units. Pixel mode means "at a
            // 1080-line frame", which is what every project used
            // before percent mode existed; percent mode means "this
            // much of the frame height" and is resolution-proof.
            // Switching carries the current value across so the
            // caption does not jump under the user.
            ui.horizontal(|ui| {
                ui.label(tr("props-captions-style-font-size"));
                let pct_mode = cs.font_size_pct.is_some();
                let mut want_pct = pct_mode;
                egui::ComboBox::from_id_salt("cap_size_unit")
                    .selected_text(if pct_mode {
                        tr("props-captions-style-size-unit-pct")
                    } else {
                        tr("props-captions-style-size-unit-px")
                    })
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut want_pct,
                            false,
                            tr("props-captions-style-size-unit-px"),
                        );
                        ui.selectable_value(
                            &mut want_pct,
                            true,
                            tr("props-captions-style-size-unit-pct"),
                        );
                    });
                if want_pct != pct_mode {
                    // Seed the incoming unit from the outgoing one at
                    // the 1080-line reference, the only frame height
                    // both units are defined against.
                    cs.font_size_pct = if want_pct {
                        Some((cs.font_size * 100.0 / 1080.0).clamp(0.5, 20.0))
                    } else {
                        let pct = cs.font_size_pct.unwrap_or(3.0);
                        cs.font_size = (pct * 10.8).clamp(8.0, 200.0);
                        None
                    };
                    changed = true;
                }
                changed |= if cs.font_size_pct.is_some() {
                    ui.add(
                        egui::DragValue::new(
                            cs.font_size_pct.as_mut().expect("font_size_pct is Some"),
                        )
                        .speed(0.1)
                        .range(0.5..=20.0)
                        .fixed_decimals(1)
                        .suffix(" %"),
                    )
                    .changed()
                } else {
                    ui.add(
                        egui::DragValue::new(&mut cs.font_size)
                            .speed(0.5)
                            .range(8.0..=200.0)
                            .fixed_decimals(0),
                    )
                    .changed()
                };
            });

            ui.horizontal(|ui| {
                ui.label(tr("props-captions-style-position"));
                let label = match cs.position {
                    CaptionPosition::Top => tr("props-captions-style-position-top"),
                    CaptionPosition::Middle => tr("props-captions-style-position-middle"),
                    CaptionPosition::Bottom => tr("props-captions-style-position-bottom"),
                };
                egui::ComboBox::from_id_salt("cap_pos_combo")
                    .selected_text(label)
                    .width(140.0) // effect/param combo; component-specific
                    .show_ui(ui, |ui| {
                        for (p, key) in [
                            (CaptionPosition::Top, "props-captions-style-position-top"),
                            (
                                CaptionPosition::Middle,
                                "props-captions-style-position-middle",
                            ),
                            (
                                CaptionPosition::Bottom,
                                "props-captions-style-position-bottom",
                            ),
                        ] {
                            let sel = cs.position == p;
                            if chip::chip(ui, tr(key), sel).clicked() && !sel {
                                cs.position = p;
                                changed = true;
                            }
                        }
                    });
            });

            ui.horizontal(|ui| {
                ui.label(tr("props-captions-style-color"));
                let mut c = [
                    cs.color[0] as f32 / 255.0,
                    cs.color[1] as f32 / 255.0,
                    cs.color[2] as f32 / 255.0,
                ];
                if ui.color_edit_button_rgb(&mut c).changed() {
                    cs.color = [
                        (c[0] * 255.0).round() as u8,
                        (c[1] * 255.0).round() as u8,
                        (c[2] * 255.0).round() as u8,
                    ];
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label(tr("props-captions-style-outline-color"));
                let mut c = [
                    cs.outline_color[0] as f32 / 255.0,
                    cs.outline_color[1] as f32 / 255.0,
                    cs.outline_color[2] as f32 / 255.0,
                ];
                if ui.color_edit_button_rgb(&mut c).changed() {
                    cs.outline_color = [
                        (c[0] * 255.0).round() as u8,
                        (c[1] * 255.0).round() as u8,
                        (c[2] * 255.0).round() as u8,
                    ];
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label(tr("props-captions-style-outline-width"));
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut cs.outline_width)
                            .speed(0.2)
                            .range(0.0..=10.0)
                            .fixed_decimals(1),
                    )
                    .changed();
            });

            ui.horizontal(|ui| {
                changed |=
                    switch::switch_labeled(ui, &mut cs.bg_enabled, tr("props-captions-style-bg"))
                        .changed();
            });
            if cs.bg_enabled {
                ui.horizontal(|ui| {
                    ui.label(tr("props-captions-style-bg-opacity"));
                    changed |= ui
                        .add(egui::Slider::new(&mut cs.bg_opacity, 0.0..=1.0).fixed_decimals(2))
                        .changed();
                });
            }

            // Word-by-word reveal. Off by default: the whole segment is held
            // for its duration, which is what a subtitle is supposed
            // to do. Karaoke is opt-in for social-video captions.
            ui.horizontal(|ui| {
                changed |=
                    switch::switch_labeled(ui, &mut cs.karaoke, tr("props-captions-style-karaoke"))
                        .changed();
            });
            if cs.karaoke {
                ui.label(
                    egui::RichText::new(tr("props-captions-style-karaoke-hint"))
                        .small()
                        .italics()
                        .color(egui::Color32::from_gray(130)),
                );
            }

            if changed {
                state.pending.push(PendingEdit::CaptionStyle(cs));
            }
        }

        // --- Motion transform + procedural effect ---
        // Same controls as a TextOverlay clip; both variants carry
        // the same fields now. Shared PendingEdit variants route
        // through SetClipCommand, which applies to either kind.
        ui.add_space(space::S);
        {
            use caprust_core::clip::{TextEffect, TextEffectKind, TextMotion};

            let mut m: TextMotion = *motion;
            let mut m_changed = false;
            ui.horizontal(|ui| {
                ui.label(tr("props-text-motion-x"));
                m_changed |= ui
                    .add(
                        egui::DragValue::new(&mut m.x)
                            .speed(0.005)
                            .range(-1.0..=1.0)
                            .fixed_decimals(3),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(tr("props-text-motion-y"));
                m_changed |= ui
                    .add(
                        egui::DragValue::new(&mut m.y)
                            .speed(0.005)
                            .range(-1.0..=1.0)
                            .fixed_decimals(3),
                    )
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(tr("props-text-motion-scale"));
                m_changed |= ui
                    .add(
                        egui::DragValue::new(&mut m.scale)
                            .speed(0.01)
                            .range(0.3..=3.0)
                            .fixed_decimals(2),
                    )
                    .changed();
            });
            if m_changed {
                state.pending.push(PendingEdit::TextMotion(m));
            }

            // Effect
            ui.add_space(space::XS);
            ui.label(
                egui::RichText::new(tr("props-text-effect-header"))
                    .strong()
                    .size(12.0),
            );
            let mut cur_kind_label = match effect.as_ref().map(|e| e.kind) {
                None => tr("props-text-effect-none").to_string(),
                Some(TextEffectKind::Blink) => tr("props-text-effect-blink").to_string(),
                Some(TextEffectKind::Pulse) => tr("props-text-effect-pulse").to_string(),
                Some(TextEffectKind::ColorCycle) => tr("props-text-effect-color-cycle").to_string(),
                // Captions burn in through libass and already have
                // karaoke; these three are title-only effects.
                Some(
                    TextEffectKind::Typewriter | TextEffectKind::FadeInOut | TextEffectKind::Bounce,
                ) => tr("props-text-effect-title-only").to_string(),
            };
            let mut new_effect: Option<TextEffect> = *effect;
            ui.horizontal(|ui| {
                ui.label(tr("props-text-effect-kind"));
                egui::ComboBox::from_id_salt("cap_effect_combo")
                    .selected_text(cur_kind_label.clone())
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        for (kind, key) in [
                            (None, "props-text-effect-none"),
                            (Some(TextEffectKind::Blink), "props-text-effect-blink"),
                            (Some(TextEffectKind::Pulse), "props-text-effect-pulse"),
                            (
                                Some(TextEffectKind::ColorCycle),
                                "props-text-effect-color-cycle",
                            ),
                        ] {
                            let sel = effect.as_ref().map(|e| e.kind) == kind;
                            if chip::chip(ui, tr(key), sel).clicked() && !sel {
                                new_effect = kind.map(|k| TextEffect {
                                    kind: k,
                                    period: effect.as_ref().map(|e| e.period).unwrap_or(1.0),
                                    amount: effect.as_ref().map(|e| e.amount).unwrap_or(0.8),
                                });
                                cur_kind_label = tr(key).to_string();
                            }
                        }
                    });
            });
            if let Some(mut e) = new_effect {
                let mut e_changed = effect.as_ref().map(|old| old.kind) != Some(e.kind);
                ui.horizontal(|ui| {
                    ui.label(tr("props-text-effect-period"));
                    e_changed |= ui
                        .add(
                            egui::DragValue::new(&mut e.period)
                                .speed(0.05)
                                .range(0.1..=10.0)
                                .fixed_decimals(2),
                        )
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.label(tr("props-text-effect-amount"));
                    e_changed |= ui
                        .add(egui::Slider::new(&mut e.amount, 0.0..=1.0).fixed_decimals(2))
                        .changed();
                });
                if e_changed {
                    state.pending.push(PendingEdit::TextEffect(Some(e)));
                }
            } else if effect.is_some() {
                state.pending.push(PendingEdit::TextEffect(None));
            }
        }

        ui.add_space(space::XS);
        ui.separator();
        ui.add_space(space::XS);

        // local_edits and clip_id are declared at the top of the captions
        // block because the hand-typed-caption field uses both.

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, seg) in segments.iter().enumerate() {
                    let key = (clip_id, i);
                    let original = seg.text.clone();

                    // Initialize the buffer on first render of this
                    // segment in this session.
                    state
                        .caption_edit_buffers
                        .entry(key)
                        .or_insert_with(|| original.clone());

                    // Take the buffer out of the map so we can hand a
                    // `&mut String` to TextEdit without holding a
                    // mutable borrow on `state` for the whole closure.
                    let mut buf = state
                        .caption_edit_buffers
                        .remove(&key)
                        .unwrap_or_else(|| original.clone());

                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{:>2}", i + 1))
                                .monospace()
                                .color(egui::Color32::from_gray(130)),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} → {}",
                                format_duration(seg.start_ms),
                                format_duration(seg.end_ms)
                            ))
                            .monospace()
                            .size(10.5)
                            .color(egui::Color32::from_gray(150)),
                        );
                    });

                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut buf)
                            .id(egui::Id::new(("cap_seg_edit", clip_id, i)))
                            .desired_width(f32::INFINITY),
                    );

                    let had_focus = state.caption_edit_focus == Some(key);
                    let has_focus = resp.has_focus();
                    let enter_pressed =
                        has_focus && ui.input(|inp| inp.key_pressed(egui::Key::Enter));

                    if has_focus {
                        state.caption_edit_focus = Some(key);
                    }

                    // Commit on blur (had focus last frame, lost it now)
                    // or on Enter while focused. Never on every keystroke.
                    let commit = (had_focus && !has_focus) || enter_pressed;
                    if commit {
                        if buf != original {
                            local_edits.push(PendingEdit::CaptionSegmentText {
                                idx: i,
                                text: buf.clone(),
                            });
                        }
                        state.caption_edit_focus = None;
                        // Buffer intentionally dropped: next frame
                        // re-reads from the (now updated) segment.
                    } else {
                        state.caption_edit_buffers.insert(key, buf);
                    }

                    ui.add_space(space::XS);
                    // Split point, dragged in seconds relative to the
                    // clip. Only a click on Split applies it, so
                    // dragging never mutates the project.
                    let split_key = (clip_id, i);
                    let mut split_at = *state
                        .caption_split_at
                        .get(&split_key)
                        .unwrap_or(&((seg.start_ms + seg.end_ms) / 2));
                    split_at = split_at.clamp(seg.start_ms, seg.end_ms);
                    let can_split =
                        caprust_core::commands::caption_segments::SplitCaptionSegmentCommand::can_split(
                            seg, split_at,
                        );
                    let can_merge = i + 1 < segments.len();

                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("props-captions-split-at"))
                                .small()
                                .color(egui::Color32::from_gray(140)),
                        );
                        let mut secs = split_at as f32 / 1000.0;
                        let r = ui.add(
                            egui::DragValue::new(&mut secs)
                                .speed(0.05)
                                .range(0.0..=(seg.end_ms as f32 / 1000.0))
                                .fixed_decimals(2)
                                .suffix(" s"),
                        );
                        if r.changed() {
                            split_at = (secs * 1000.0).round() as u64;
                            state.caption_split_at.insert(split_key, split_at);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button(ph::X)
                                .on_hover_text(tr("props-captions-remove"))
                                .clicked()
                            {
                                local_edits.push(PendingEdit::CaptionSegmentRemove { idx: i });
                            }
                            if ui
                                .small_button(tr("props-captions-merge"))
                                .on_hover_text(tr("props-captions-merge-hint"))
                                .clicked()
                                && can_merge
                            {
                                local_edits.push(PendingEdit::CaptionSegmentMerge { idx: i });
                            }
                            let split_clicked = ui
                                .add_enabled_ui(can_split, |ui| {
                                    ui.small_button(tr("props-captions-split"))
                                        .on_hover_text(tr("props-captions-split-hint"))
                                })
                                .inner
                                .clicked();
                            if split_clicked {
                                local_edits.push(PendingEdit::CaptionSegmentSplit {
                                    idx: i,
                                    at_ms: split_at,
                                });
                            }
                        });
                    });
                    ui.add_space(space::XS);
                    ui.separator();
                    ui.add_space(space::XS);
                }
            });

        state.pending.extend(local_edits);
        return;
    }

    // Audio and Narration clips have no video geometry. Hide the
    // Video tab button below, and route a stale `state.tab == Video`
    // from a previously selected clip into show_sound, so audio clips
    // never surface video-only controls. Do NOT force state.tab every
    // frame: the user must still be able to click Efekti.

    let dims = project.project_dimensions();

    // Borrow clip read-only for the pre-match UI logic. The borrow ends
    // at the close of this block, so `project` is free again for the
    // match arms below (which may need `&mut project.models`).
    let (clip_is_sticker, _clip_is_text, clip_can_trajectory, clip_is_audio, clip_id) = {
        let Some(clip) = project.clips().iter().find(|c| c.id == id) else {
            ui.label(
                egui::RichText::new(tr("props-empty"))
                    .italics()
                    .color(egui::Color32::from_gray(140)),
            );
            return;
        };
        (
            clip.overlay.is_some(),
            matches!(
                clip.clip_type,
                ClipType::TextOverlay { .. } | ClipType::Captions { .. }
            ),
            clip.overlay.is_some()
                || matches!(
                    clip.clip_type,
                    ClipType::TextOverlay { .. } | ClipType::Captions { .. }
                ),
            matches!(
                clip.clip_type,
                ClipType::Audio { .. } | ClipType::Narration { .. }
            ),
            clip.id,
        )
    };
    // A sticker is a still on the frame: no speed, no transitions, no
    // audio. The video tab's controls are meaningless on it and the sound
    // tab has nothing to show, so it gets its own.
    // Text and stickers are the two things that move on their own. A
    // piece of footage does not get a trajectory.
    // Once per clip, not every frame. As a per-frame rule it undid the
    // user's click on the very next frame: `state.tab` was set to Sticker
    // on selection, the click on Efekti set it to Effects, and the next
    // frame put it back -- which reads as a tab that is not clickable.
    if state.tab_normalised_for != Some(clip_id) {
        state.tab_normalised_for = Some(clip_id);
        if clip_is_sticker && state.tab != PropertiesTab::Sticker {
            state.tab = PropertiesTab::Sticker;
        } else if !clip_is_sticker && state.tab == PropertiesTab::Sticker {
            state.tab = PropertiesTab::Video;
        }
    }

    // --- Tabs ---
    ui.horizontal(|ui| {
        if clip_is_sticker {
            // Sticker and Effects only: a still PNG has no sound, and the
            // video tab's geometry and speed controls do not apply to it.
            if chip::chip(
                ui,
                tr("props-tab-sticker"),
                state.tab == PropertiesTab::Sticker,
            )
            .clicked()
            {
                state.tab = PropertiesTab::Sticker;
            }
        } else if !clip_is_audio
            && chip::chip(ui, tr("props-tab-video"), state.tab == PropertiesTab::Video).clicked()
        {
            state.tab = PropertiesTab::Video;
        }
        if !clip_is_sticker
            && chip::chip(ui, tr("props-tab-sound"), state.tab == PropertiesTab::Sound).clicked()
        {
            state.tab = PropertiesTab::Sound;
        }
        if clip_can_trajectory
            && chip::chip(
                ui,
                tr("props-tab-trajectory"),
                state.tab == PropertiesTab::Trajectory,
            )
            .clicked()
        {
            state.tab = PropertiesTab::Trajectory;
        }
        // Keyframe tracks tab: available for clips with overlay (stickers, text)
        // and for video clips that can have effects.
        if (clip_can_trajectory || !clip_is_audio)
            && chip::chip(
                ui,
                tr("props-tab-keyframe-tracks"),
                state.tab == PropertiesTab::KeyframeTracks,
            )
            .clicked()
        {
            state.tab = PropertiesTab::KeyframeTracks;
        }
        if chip::chip(
            ui,
            tr("props-tab-effects"),
            state.tab == PropertiesTab::Effects,
        )
        .clicked()
        {
            state.tab = PropertiesTab::Effects;
        }
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match state.tab {
            PropertiesTab::Video => {
                if clip_is_audio {
                    if let Some(clip) = project.clips().iter().find(|c| c.id == clip_id) {
                        show_sound(ui, clip, state, project);
                    }
                } else {
                    project.with_clip_and_models_mut(clip_id, |clip, models| {
                        show_video(
                            ui, clip, state, models, settings, segment_rx, inpaint_rx, gfpgan_rx,
                        );
                    });
                }
            }
            PropertiesTab::Sound => {
                if let Some(clip) = project.clips().iter().find(|c| c.id == clip_id) {
                    show_sound(ui, clip, state, project);
                }
            }
            PropertiesTab::Effects => {
                project.with_clip_and_models_mut(clip_id, |clip, models| {
                    show_effects(ui, clip, state, models, settings);
                });
            }
            PropertiesTab::Sticker => {
                if let Some(clip) = project.clips().iter().find(|c| c.id == clip_id) {
                    show_sticker(ui, clip, state, dims);
                }
            }
            PropertiesTab::Trajectory => {
                if let Some(clip) = project.clip_by_id_mut(clip_id) {
                    show_trajectory(ui, clip, state, playhead_ms, dims);
                }
            }
            PropertiesTab::KeyframeTracks => {
                if let Some(clip) = project.clips().iter().find(|c| c.id == clip_id) {
                    show_keyframe_tracks(ui, clip, state, playhead_ms, dims)
                }
            }
        });
}

fn ease_label(e: caprust_core::clip::EaseCurve) -> String {
    use caprust_core::clip::EaseCurve;
    let key = match e {
        EaseCurve::Linear => "props-ease-linear",
        EaseCurve::EaseIn => "props-ease-in",
        EaseCurve::EaseOut => "props-ease-out",
        EaseCurve::EaseInOut => "props-ease-in-out",
    };
    tr(key)
}

/// Built-in LUT id -> FTL label pairs for the picker dropdown.
fn builtin_luts() -> [(&'static str, String); 4] {
    [
        ("film_kodak", tr("props-lut-film_kodak")),
        ("film_fuji", tr("props-lut-film_fuji")),
        ("bw_contrast", tr("props-lut-bw_contrast")),
        ("vintage_sepia", tr("props-lut-vintage_sepia")),
    ]
}

/// Display label for a clip's current LUT: built-in id maps to its
/// name, a custom .cube path shows its file name, empty = None.
fn builtin_lut_label(lut_id: &str) -> String {
    if lut_id.is_empty() {
        return tr("props-lut-none");
    }
    for (id, label) in builtin_luts() {
        if id == lut_id {
            return label;
        }
    }
    // Custom upload: show the file name instead of the full path.
    let p = std::path::Path::new(lut_id);
    match p.file_name().and_then(|n: &std::ffi::OsStr| n.to_str()) {
        Some(name) => name.to_string(),
        None => lut_id.to_string(),
    }
}

/// Extract the N (ms) from a SpeedRampRange, or the default 2000 for
/// WholeClip so the radio button switch keeps a sensible last value.
fn speed_range_n(r: &caprust_core::clip::SpeedRampRange) -> u64 {
    use caprust_core::clip::SpeedRampRange;
    match r {
        SpeedRampRange::FirstN(n) => *n,
        SpeedRampRange::LastN(n) => *n,
        SpeedRampRange::WholeClip => 2000,
    }
}

fn show_color_grade(ui: &mut Ui, clip: &Clip, state: &mut PropertiesState) {
    let grade_supported = matches!(
        clip.clip_type,
        ClipType::Video { .. } | ClipType::Image { .. }
    );
    if !grade_supported {
        ui.label(
            egui::RichText::new(tr("props-grade-not-video"))
                .small()
                .color(egui::Color32::from_gray(140)),
        );
        return;
    }
    let Some(g) = clip.color_grade else {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("props-grade-none"))
                    .small()
                    .color(egui::Color32::from_gray(140)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button::primary(ui, tr("props-grade-enable")).clicked() {
                    state.pending.push(PendingEdit::ColorGrade(
                        caprust_core::clip::ColorGrade::default(),
                    ));
                }
            });
        });
        return;
    };

    let mut next = g;
    let mut changed = false;
    for (label_key, vals, lo, hi) in [
        ("props-grade-lift", &mut next.lift, -1.0_f32, 1.0_f32),
        ("props-grade-gamma", &mut next.gamma, 0.2_f32, 2.5_f32),
        ("props-grade-gain", &mut next.gain, 0.0_f32, 2.0_f32),
    ] {
        ui.label(tr(label_key));
        for (i, v) in vals.iter_mut().enumerate() {
            let chan = ["R", "G", "B"][i];
            ui.horizontal(|ui| {
                ui.label(chan);
                if ui
                    .add(
                        egui::Slider::new(v, lo..=hi)
                            .fixed_decimals(3)
                            .show_value(true),
                    )
                    .changed()
                {
                    changed = true;
                }
            });
        }
    }
    ui.label(tr("props-grade-temperature"));
    if ui
        .add(
            egui::Slider::new(&mut next.temperature, 2000.0..=12000.0)
                .fixed_decimals(0)
                .suffix(" K"),
        )
        .changed()
    {
        changed = true;
    }
    ui.label(tr("props-grade-tint"));
    if ui
        .add(egui::Slider::new(&mut next.tint, -1.0..=1.0).fixed_decimals(3))
        .changed()
    {
        changed = true;
    }
    ui.label(tr("props-grade-saturation"));
    if ui
        .add(egui::Slider::new(&mut next.saturation, 0.0..=2.0).fixed_decimals(3))
        .changed()
    {
        changed = true;
    }
    ui.label(tr("props-grade-contrast"));
    if ui
        .add(egui::Slider::new(&mut next.contrast, 0.0..=2.0).fixed_decimals(3))
        .changed()
    {
        changed = true;
    }
    if changed {
        state.pending.push(PendingEdit::ColorGrade(next));
    }
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        if button::secondary(ui, tr("props-grade-preset-cinematic")).clicked() {
            state.pending.push(PendingEdit::ColorGrade(
                caprust_core::clip::ColorGrade::preset_cinematic(),
            ));
        }
        if button::secondary(ui, tr("props-grade-preset-warm")).clicked() {
            state.pending.push(PendingEdit::ColorGrade(
                caprust_core::clip::ColorGrade::preset_warm(),
            ));
        }
        if button::ghost(ui, tr("props-grade-clear")).clicked() {
            state.pending.push(PendingEdit::ColorGrade(
                caprust_core::clip::ColorGrade::default(),
            ));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn show_video(
    ui: &mut Ui,
    clip: &Clip,
    state: &mut PropertiesState,
    models: &mut ModelRegistry,
    settings: &AppSettings,
    segment_rx: &Option<std::sync::mpsc::Receiver<crate::media_jobs::SegmentEvent>>,
    inpaint_rx: &Option<std::sync::mpsc::Receiver<crate::media_jobs::InpaintEvent>>,
    gfpgan_rx: &Option<std::sync::mpsc::Receiver<crate::media_jobs::GfpganEvent>>,
) {
    // --- Main ---
    ui.label(egui::RichText::new(tr("props-video-main")).strong());
    ui.add_space(space::XS);
    // (Rotation / Width / Height fields used to live here. They wrote
    // into local f32 bindings that were dropped every frame, so they
    // never affected the render. Real rotation needs a PNG-overlay
    // refactor (drawtext has no rotate filter); size for TextOverlay
    // is already controlled by the motion.scale field in the Text
    // section. Removed to stop showing controls that lie.)

    ui.add_space(space::M_PLUS);
    ui.separator();

    // Auto-reframe and background removal are video/image features.
    // Hide the whole block on TextOverlay clips so the panel does not
    // offer controls that do not apply.
    let is_text_overlay = matches!(clip.clip_type, ClipType::TextOverlay { .. });

    if !is_text_overlay {
        // --- Auto-reframe ---
        ui.label(egui::RichText::new(tr("props-video-auto-reframe")).strong());
        ui.add_space(space::XS);
        ui.label(
            egui::RichText::new(tr("props-auto-reframe-hint"))
                .small()
                .color(egui::Color32::from_gray(150)),
        );
        ui.horizontal(|ui| {
            let can_run = matches!(
                clip.clip_type,
                ClipType::Video { .. } | ClipType::Image { .. }
            );
            let n = clip.auto_reframe.len();
            if n == 0 {
                ui.label(
                    egui::RichText::new(tr("props-auto-reframe-none"))
                        .small()
                        .color(egui::Color32::from_gray(140)),
                );
            } else {
                ui.label(
                    egui::RichText::new(format!("{} ({n})", tr("props-auto-reframe-done")))
                        .small()
                        .color(egui::Color32::from_gray(200)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if n > 0
                    && button::ghost(ui, tr("props-auto-reframe-clear"))
                        .on_hover_text(tr("props-auto-reframe-clear-hint"))
                        .clicked()
                {
                    state.pending.push(PendingEdit::AutoReframe(Vec::new()));
                }
                ui.add_enabled_ui(can_run, |ui| {
                    if button::primary(ui, tr("props-auto-reframe-run"))
                        .on_hover_text(tr("props-auto-reframe-run-hint"))
                        .clicked()
                    {
                        state.pending.push(PendingEdit::StartReframe);
                    }
                });
            });
        });

        ui.add_space(space::M_PLUS);
        ui.separator();

        // --- Background removal ---
        ui.label(egui::RichText::new(tr("props-video-bg-removal")).strong());
        ui.add_space(space::XS);
        ui.label(
            egui::RichText::new(tr("props-bg-removal-hint"))
                .small()
                .color(egui::Color32::from_gray(150)),
        );
        ui.horizontal(|ui| {
            let can_run = matches!(
                clip.clip_type,
                ClipType::Video { .. } | ClipType::Image { .. }
            );
            let has_mask = clip.bg_removal.is_some();
            if has_mask {
                ui.label(
                    egui::RichText::new(tr("props-bg-removal-done"))
                        .small()
                        .color(egui::Color32::from_gray(200)),
                );
            } else {
                ui.label(
                    egui::RichText::new(tr("props-bg-removal-none"))
                        .small()
                        .color(egui::Color32::from_gray(140)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_mask
                    && button::ghost(ui, tr("props-bg-removal-clear"))
                        .on_hover_text(tr("props-bg-removal-clear-hint"))
                        .clicked()
                {
                    state.pending.push(PendingEdit::ClearBgRemoval);
                }
                ui.add_enabled_ui(can_run, |ui| {
                    if button::primary(ui, tr("props-bg-removal-run"))
                        .on_hover_text(tr("props-bg-removal-run-hint"))
                        .clicked()
                    {
                        state.pending.push(PendingEdit::StartBgRemoval);
                    }
                });
            });
        });

        ui.add_space(space::M_PLUS);
        ui.separator();

        // --- Object Removal (AI Inpainting) ---
        // Similar to Background Removal: click-to-mask with MobileSAM, then LaMa inpainting.
        // Ensure models are scanned first to pick up any newly downloaded files
        models.scan_local(&settings.effective_models_dir());

        // Check if MobileSAM encoder + decoder + LaMa models are ready and enabled
        let encoder_model = models.models.iter().find(|m| m.id == "mobile-sam-encoder");
        let decoder_model = models.models.iter().find(|m| m.id == "mobile-sam-decoder");
        let inpainter_model = models.models.iter().find(|m| m.id == "lama-inpainter");
        let segmenter_ready = encoder_model
            .map(|m| m.status == ModelStatus::Ready && m.enabled)
            .unwrap_or(false)
            && decoder_model
                .map(|m| m.status == ModelStatus::Ready && m.enabled)
                .unwrap_or(false);
        let inpainter_ready = inpainter_model
            .map(|m| m.status == ModelStatus::Ready && m.enabled)
            .unwrap_or(false);

        // Fallback: also check if model files exist on disk (in case registry status not updated)
        let models_dir = settings.effective_models_dir();
        let encoder_path = models_dir.join("mobile-sam-encoder.onnx");
        let decoder_path = models_dir.join("mobile-sam-decoder.onnx");
        let inpainter_path = models_dir.join("lama-inpainter.onnx");
        let files_exist =
            encoder_path.is_file() && decoder_path.is_file() && inpainter_path.is_file();

        if (segmenter_ready && inpainter_ready) || files_exist {
            ui.add_space(space::M_PLUS);
            ui.separator();

            ui.label(egui::RichText::new(tr("props-video-object-removal")).strong());
            ui.add_space(space::XS);
            ui.label(
                egui::RichText::new(tr("props-object-removal-hint"))
                    .small()
                    .color(egui::Color32::from_gray(150)),
            );

            let can_run = matches!(
                clip.clip_type,
                ClipType::Video { .. } | ClipType::Image { .. }
            );
            let has_inpainted = clip.object_removal_video.is_some();
            let is_job_running = segment_rx.is_some() || inpaint_rx.is_some();
            let mut obj_removal_enabled = clip.object_removal_enabled;

            ui.horizontal(|ui| {
                if has_inpainted {
                    ui.label(
                        egui::RichText::new(tr("props-object-removal-done"))
                            .small()
                            .color(egui::Color32::from_gray(200)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(tr("props-object-removal-none"))
                            .small()
                            .color(egui::Color32::from_gray(140)),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if has_inpainted
                        && button::ghost(ui, tr("props-object-removal-clear"))
                            .on_hover_text(tr("props-object-removal-clear-hint"))
                            .clicked()
                    {
                        state.pending.push(PendingEdit::ClearObjectRemovalVideo);
                    }
                    ui.add_enabled_ui(can_run && !is_job_running, |ui| {
                        if ui
                            .checkbox(&mut obj_removal_enabled, tr("props-object-removal-enable"))
                            .on_hover_text(tr("props-object-removal-enable-hint"))
                            .changed()
                        {
                            state
                                .pending
                                .push(PendingEdit::SetObjectRemovalEnabled(obj_removal_enabled));
                        }
                    });
                });
            });

            // Show job progress on preview area
            if is_job_running {
                ui.add_space(space::XS);
                ui.label(
                    egui::RichText::new(tr("props-object-removal-processing"))
                        .small()
                        .color(egui::Color32::from_rgb(100, 200, 255)),
                );
            } else if clip.object_removal_enabled
                && clip.object_removal_video.is_none()
                && matches!(
                    clip.clip_type,
                    ClipType::Video { .. } | ClipType::Image { .. }
                )
            {
                ui.add_space(space::XS);
                ui.label(
                    egui::RichText::new(tr("props-object-removal-click-hint"))
                        .small()
                        .color(egui::Color32::from_rgb(100, 200, 100)),
                );
            }
        }

        ui.add_space(space::M_PLUS);
        ui.separator();

        // --- Stabilization (vidstab, 2-pass) ---
        // Video-only: still images have no camera motion to remove.
        ui.label(egui::RichText::new(tr("props-video-stabilization")).strong());
        ui.add_space(space::XS);
        ui.label(
            egui::RichText::new(tr("props-stab-hint"))
                .small()
                .color(egui::Color32::from_gray(150)),
        );
        ui.horizontal(|ui| {
            let can_run = matches!(clip.clip_type, ClipType::Video { .. });
            let has_trf = clip.stab_trf.is_some();
            if has_trf {
                ui.label(
                    egui::RichText::new(tr("props-stab-done"))
                        .small()
                        .color(egui::Color32::from_gray(200)),
                );
            } else {
                ui.label(
                    egui::RichText::new(tr("props-stab-none"))
                        .small()
                        .color(egui::Color32::from_gray(140)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_trf
                    && button::ghost(ui, tr("props-stab-clear"))
                        .on_hover_text(tr("props-stab-clear-hint"))
                        .clicked()
                {
                    state.pending.push(PendingEdit::ClearStab);
                }
                ui.add_enabled_ui(can_run, |ui| {
                    if button::primary(ui, tr("props-stab-run"))
                        .on_hover_text(tr("props-stab-run-hint"))
                        .clicked()
                    {
                        state.pending.push(PendingEdit::StartStab);
                    }
                });
            });
        });

        ui.add_space(space::M_PLUS);
        ui.separator();

        // --- Face anonymize ---
        // Video-only: still images have no moving faces worth a mask job.
        ui.label(egui::RichText::new(tr("props-video-anonymize")).strong());
        ui.add_space(space::XS);
        ui.label(
            egui::RichText::new(tr("props-anon-hint"))
                .small()
                .color(egui::Color32::from_gray(150)),
        );
        ui.horizontal(|ui| {
            let can_run = matches!(clip.clip_type, ClipType::Video { .. });
            let has_mask = clip.anon_mask.is_some();
            if has_mask {
                ui.label(
                    egui::RichText::new(tr("props-anon-done"))
                        .small()
                        .color(egui::Color32::from_gray(200)),
                );
            } else {
                ui.label(
                    egui::RichText::new(tr("props-anon-none"))
                        .small()
                        .color(egui::Color32::from_gray(140)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if has_mask
                    && button::ghost(ui, tr("props-anon-clear"))
                        .on_hover_text(tr("props-anon-clear-hint"))
                        .clicked()
                {
                    state.pending.push(PendingEdit::ClearAnon);
                }
                ui.add_enabled_ui(can_run, |ui| {
                    if button::primary(ui, tr("props-anon-run"))
                        .on_hover_text(tr("props-anon-run-hint"))
                        .clicked()
                    {
                        state.pending.push(PendingEdit::StartAnon);
                    }
                });
            });
        });

        ui.add_space(space::M_PLUS);
        ui.separator();

        // --- Face Restore (real GFPGAN v1.4) ---
        ui.label(egui::RichText::new(tr("props-face-restore")).strong());
        ui.add_space(space::XS);
        ui.label(
            egui::RichText::new(tr("props-face-restore-hint"))
                .small()
                .color(egui::Color32::from_gray(160)),
        );
        models.scan_local(&settings.effective_models_dir());
        let model_ready = |id: &str| {
            models
                .models
                .iter()
                .find(|m| m.id == id)
                .map(|m| m.status == ModelStatus::Ready && m.enabled)
                .unwrap_or(false)
        };
        let gfpgan_ready = model_ready("gfpgan-v1.4");
        let scrfd_ready = model_ready("scrfd-face");
        let both_ready = gfpgan_ready && scrfd_ready;
        let has_result = clip.face_restore_video.is_some();
        let busy = gfpgan_rx.is_some();
        let mut gfpgan_enabled = has_result || busy;
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(both_ready && !busy, |ui| {
                    ui.checkbox(&mut gfpgan_enabled, tr("props-face-restore-enable"))
                        .on_hover_text(tr("props-face-restore-enable-hint"))
                })
                .inner
                .changed()
                && gfpgan_enabled
            {
                state.pending.push(PendingEdit::StartFaceRestore);
            }
            if has_result && button::ghost(ui, tr("props-face-restore-clear")).clicked() {
                state.pending.push(PendingEdit::ClearFaceRestoreVideo);
                state
                    .pending
                    .push(PendingEdit::RemoveEffect("gfpgan".to_string()));
            }
        });
        if busy {
            ui.label(
                egui::RichText::new(tr("props-face-restore-processing"))
                    .small()
                    .color(egui::Color32::from_rgb(100, 200, 255)),
            );
        } else if has_result {
            ui.label(
                egui::RichText::new(tr("props-face-restore-done"))
                    .small()
                    .color(egui::Color32::from_rgb(100, 200, 100)),
            );
        }
        if !both_ready {
            let missing = if !gfpgan_ready && !scrfd_ready {
                tr("props-face-restore-needs-both")
            } else if !gfpgan_ready {
                tr("props-face-restore-needs-gfpgan")
            } else {
                tr("props-face-restore-needs-scrfd")
            };
            ui.label(
                egui::RichText::new(missing)
                    .small()
                    .color(egui::Color32::from_rgb(200, 100, 100)),
            );
        }

        // Show which inference backend is in use so the user can tell
        // whether GPU (CUDA/DirectML) is active or CPU fallback.
        let backend_label = match state.gfpgan_active_backend {
            Some(caprust_media_io::inference_backend::BackendType::Cuda) => {
                tr("props-face-restore-backend-cuda")
            }
            Some(caprust_media_io::inference_backend::BackendType::DirectML) => {
                tr("props-face-restore-backend-directml")
            }
            Some(caprust_media_io::inference_backend::BackendType::ExternalCuda) => {
                tr("props-face-restore-backend-external-cuda")
            }
            Some(caprust_media_io::inference_backend::BackendType::ExternalDirectML) => {
                tr("props-face-restore-backend-external-directml")
            }
            Some(_) | None => tr("props-face-restore-backend-auto"),
        };
        ui.label(
            egui::RichText::new(format!(
                "{}: {}",
                tr("props-face-restore-backend"),
                backend_label
            ))
            .small()
            .monospace()
            .color(egui::Color32::from_gray(140)),
        );

        // Background removal backend
        if let Some(backend) = state.bg_removal_active_backend {
            let backend_label = match backend {
                caprust_media_io::inference_backend::BackendType::Cuda => {
                    tr("props-bg-removal-backend-cuda")
                }
                caprust_media_io::inference_backend::BackendType::DirectML => {
                    tr("props-bg-removal-backend-directml")
                }
                caprust_media_io::inference_backend::BackendType::ExternalCuda => {
                    tr("props-bg-removal-backend-external-cuda")
                }
                caprust_media_io::inference_backend::BackendType::ExternalDirectML => {
                    tr("props-bg-removal-backend-external-directml")
                }
                _ => tr("props-bg-removal-backend-auto"),
            };
            ui.label(
                egui::RichText::new(format!(
                    "{}: {}",
                    tr("props-bg-removal-backend"),
                    backend_label
                ))
                .small()
                .monospace()
                .color(egui::Color32::from_gray(140)),
            );
        }

        // Object segmentation (MobileSAM) backend
        if let Some(backend) = state.segment_active_backend {
            let backend_label = match backend {
                caprust_media_io::inference_backend::BackendType::Cuda => {
                    tr("props-segment-backend-cuda")
                }
                caprust_media_io::inference_backend::BackendType::DirectML => {
                    tr("props-segment-backend-directml")
                }
                caprust_media_io::inference_backend::BackendType::ExternalCuda => {
                    tr("props-segment-backend-external-cuda")
                }
                caprust_media_io::inference_backend::BackendType::ExternalDirectML => {
                    tr("props-segment-backend-external-directml")
                }
                _ => tr("props-segment-backend-auto"),
            };
            ui.label(
                egui::RichText::new(format!(
                    "{}: {}",
                    tr("props-segment-backend"),
                    backend_label
                ))
                .small()
                .monospace()
                .color(egui::Color32::from_gray(140)),
            );
        }

        // Inpainting (LaMa) backend
        if let Some(backend) = state.inpaint_active_backend {
            let backend_label = match backend {
                caprust_media_io::inference_backend::BackendType::Cuda => {
                    tr("props-inpaint-backend-cuda")
                }
                caprust_media_io::inference_backend::BackendType::DirectML => {
                    tr("props-inpaint-backend-directml")
                }
                caprust_media_io::inference_backend::BackendType::ExternalCuda => {
                    tr("props-inpaint-backend-external-cuda")
                }
                caprust_media_io::inference_backend::BackendType::ExternalDirectML => {
                    tr("props-inpaint-backend-external-directml")
                }
                _ => tr("props-inpaint-backend-auto"),
            };
            ui.label(
                egui::RichText::new(format!(
                    "{}: {}",
                    tr("props-inpaint-backend"),
                    backend_label
                ))
                .small()
                .monospace()
                .color(egui::Color32::from_gray(140)),
            );
        }

        ui.add_space(space::M_PLUS);
        ui.separator();
    } // !is_text_overlay
    ui.add_space(space::M_PLUS);
    ui.separator();

    // --- Chroma key (green screen) ---
    ui.label(egui::RichText::new(tr("props-video-chroma-key")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("props-chroma-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    let chroma_supported = matches!(
        clip.clip_type,
        ClipType::Video { .. } | ClipType::Image { .. }
    );
    if !chroma_supported {
        ui.label(
            egui::RichText::new(tr("props-chroma-not-video"))
                .small()
                .color(egui::Color32::from_gray(140)),
        );
    } else if let Some(ck) = clip.chroma_key {
        let mut next = ck;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(tr("props-chroma-color"));
            let mut rgb = [
                next.key_color[0] as f32 / 255.0,
                next.key_color[1] as f32 / 255.0,
                next.key_color[2] as f32 / 255.0,
            ];
            if ui.color_edit_button_rgb(&mut rgb).changed() {
                next.key_color = [
                    (rgb[0] * 255.0).round() as u8,
                    (rgb[1] * 255.0).round() as u8,
                    (rgb[2] * 255.0).round() as u8,
                ];
                changed = true;
            }
        });
        ui.label(tr("props-chroma-similarity"));
        if ui
            .add(egui::Slider::new(&mut next.similarity, 0.01..=0.5).fixed_decimals(3))
            .changed()
        {
            changed = true;
        }
        ui.label(tr("props-chroma-blend"));
        if ui
            .add(egui::Slider::new(&mut next.blend, 0.0..=0.3).fixed_decimals(3))
            .changed()
        {
            changed = true;
        }
        if changed {
            state.pending.push(PendingEdit::ChromaKey(Some(next)));
        }
        if button::ghost(ui, tr("props-chroma-clear")).clicked() {
            state.pending.push(PendingEdit::ChromaKey(None));
        }
    } else {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("props-chroma-none"))
                    .small()
                    .color(egui::Color32::from_gray(140)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button::primary(ui, tr("props-chroma-enable"))
                    .on_hover_text(tr("props-chroma-enable-hint"))
                    .clicked()
                {
                    state.pending.push(PendingEdit::ChromaKey(Some(
                        caprust_core::clip::ChromaKeySpec::default(),
                    )));
                }
            });
        });
    }

    // --- Color grade ---
    ui.label(egui::RichText::new(tr("props-color-grade")).strong());
    ui.add_space(space::XS);
    show_color_grade(ui, clip, state);

    // --- Speed ---
    ui.label(egui::RichText::new(tr("props-video-speed")).strong());
    ui.add_space(space::XS);
    egui::Grid::new("clip_speed_base_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("props-field-speed"));
            let mut speed = clip.speed;
            let combo = egui::ComboBox::from_id_salt("clip_speed")
                .selected_text(format!("{speed:.2}×"))
                .width(120.0); // speed combo; component-specific
            combo.show_ui(ui, |ui| {
                for s in [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0] {
                    if ui
                        .selectable_value(&mut speed, s, format!("{s:.2}×"))
                        .changed()
                    {
                        state.pending.push(PendingEdit::Speed(speed));
                    }
                }
            });
            ui.end_row();

            ui.label(tr("props-field-custom"));
            let mut custom = speed;
            if ui
                .add(
                    egui::DragValue::new(&mut custom)
                        .range(0.1..=10.0)
                        .speed(0.01)
                        .suffix("×"),
                )
                .changed()
            {
                state.pending.push(PendingEdit::Speed(custom));
            }
            ui.end_row();

            ui.label(tr("props-field-reverse"));
            let mut rev = clip.reversed;
            let too_long = (clip.duration_ms as f64 / 1000.0) > caprust_core::clip::REVERSE_MAX_SEC;
            let resp = ui
                .add_enabled_ui(!too_long, |ui| switch::switch(ui, &mut rev))
                .inner;
            if resp.changed() {
                state.pending.push(PendingEdit::Reverse(rev));
            }
            if too_long {
                let _ = resp.on_hover_text(tr("props-field-reverse-too-long"));
            }
            ui.end_row();
        });

    ui.add_space(space::M_PLUS);
    ui.separator();

    // --- Mirror ---
    ui.label(egui::RichText::new(tr("props-video-mirror")).strong());
    ui.add_space(space::XS);
    egui::Grid::new("clip_mirror_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("props-mirror-h"));
            let mut h = clip.flip_h;
            if switch::switch(ui, &mut h).changed() {
                state.pending.push(PendingEdit::FlipH(h));
            }
            ui.end_row();

            ui.label(tr("props-mirror-v"));
            let mut v = clip.flip_v;
            if switch::switch(ui, &mut v).changed() {
                state.pending.push(PendingEdit::FlipV(v));
            }
            ui.end_row();
        });

    ui.add_space(space::M_PLUS);
    ui.separator();

    // --- Trim (read-only info) ---
    ui.label(egui::RichText::new(tr("props-video-trim")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("props-trim-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    egui::Grid::new("clip_trim_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("props-field-start"));
            ui.label(format_duration(clip.start_time_ms));
            ui.end_row();
            ui.label(tr("props-field-duration"));
            ui.label(format_duration(clip.duration_ms));
            ui.end_row();
            ui.label(tr("props-field-source"));
            if clip.source_duration_ms == 0 {
                ui.label(tr("props-value-unlimited"));
            } else {
                ui.label(format_duration(clip.source_duration_ms));
            }
            ui.end_row();
        });
    ui.add_space(space::M_PLUS);
    ui.separator();

    // ---- Speed ramp ----
    ui.label(egui::RichText::new(tr("props-video-speed-ramp")).strong());
    ui.add_space(space::XS);
    egui::Grid::new("clip_speed_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("props-field-speed-start"));
            let mut s_start = clip.speed;
            if ui
                .add(
                    egui::DragValue::new(&mut s_start)
                        .range(0.1..=8.0)
                        .speed(0.05)
                        .suffix(" x"),
                )
                .changed()
            {
                state.pending.push(PendingEdit::Speed(s_start));
            }
            ui.end_row();

            let mut ramp_enabled = clip.speed_end.is_some();
            ui.label(tr("props-field-speed-end"));
            ui.horizontal(|ui| {
                if switch::switch(ui, &mut ramp_enabled).changed() {
                    if ramp_enabled {
                        // Default the ramp end to the current speed,
                        // then the user drags it in the direction they
                        // want. Zero-delta ramps are a no-op anyway.
                        state.pending.push(PendingEdit::SpeedEnd(Some(clip.speed)));
                    } else {
                        state.pending.push(PendingEdit::SpeedEnd(None));
                    }
                }
                let mut s_end = clip.speed_end.unwrap_or(clip.speed);
                if ui
                    .add_enabled(
                        ramp_enabled,
                        egui::DragValue::new(&mut s_end)
                            .range(0.1..=8.0)
                            .speed(0.05)
                            .suffix(" x"),
                    )
                    .changed()
                    && ramp_enabled
                {
                    state.pending.push(PendingEdit::SpeedEnd(Some(s_end)));
                }
            });
            ui.end_row();
        });

    // Ease + range (only meaningful when a ramp is enabled)
    let ramp_on = clip.speed_end.is_some();
    ui.add_enabled_ui(ramp_on, |ui| {
        egui::Grid::new("clip_speed_ease_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr("props-field-speed-ease"));
                egui::ComboBox::from_id_salt("speed_ease_combo")
                    .selected_text(ease_label(clip.speed_ease))
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        for e in [
                            caprust_core::clip::EaseCurve::Linear,
                            caprust_core::clip::EaseCurve::EaseIn,
                            caprust_core::clip::EaseCurve::EaseOut,
                            caprust_core::clip::EaseCurve::EaseInOut,
                        ] {
                            let selected = clip.speed_ease == e;
                            if chip::chip(ui, ease_label(e), selected).clicked() && !selected {
                                state.pending.push(PendingEdit::SpeedEase(e));
                            }
                        }
                    });
                ui.end_row();

                ui.label(tr("props-field-speed-range"));
                ui.horizontal(|ui| {
                    let current_n = speed_range_n(&clip.speed_range);
                    let is_whole = matches!(
                        clip.speed_range,
                        caprust_core::clip::SpeedRampRange::WholeClip
                    );
                    let is_first = matches!(
                        clip.speed_range,
                        caprust_core::clip::SpeedRampRange::FirstN(_)
                    );
                    let is_last = matches!(
                        clip.speed_range,
                        caprust_core::clip::SpeedRampRange::LastN(_)
                    );

                    if chip::chip(ui, tr("props-speed-range-whole"), is_whole).clicked()
                        && !is_whole
                    {
                        state.pending.push(PendingEdit::SpeedRange(
                            caprust_core::clip::SpeedRampRange::WholeClip,
                        ));
                    }
                    if chip::chip(ui, tr("props-speed-range-first"), is_first).clicked()
                        && !is_first
                    {
                        state.pending.push(PendingEdit::SpeedRange(
                            caprust_core::clip::SpeedRampRange::FirstN(current_n),
                        ));
                    }
                    if chip::chip(ui, tr("props-speed-range-last"), is_last).clicked() && !is_last {
                        state.pending.push(PendingEdit::SpeedRange(
                            caprust_core::clip::SpeedRampRange::LastN(current_n),
                        ));
                    }
                });
                ui.end_row();

                if !matches!(
                    clip.speed_range,
                    caprust_core::clip::SpeedRampRange::WholeClip
                ) {
                    ui.label(tr("props-field-speed-n"));
                    let mut n_secs = (speed_range_n(&clip.speed_range) as f32) / 1000.0;
                    if ui
                        .add(
                            egui::Slider::new(&mut n_secs, 0.5..=10.0)
                                .suffix(" s")
                                .show_value(true),
                        )
                        .changed()
                    {
                        let n_ms = (n_secs * 1000.0) as u64;
                        let new_range = match clip.speed_range {
                            caprust_core::clip::SpeedRampRange::FirstN(_) => {
                                caprust_core::clip::SpeedRampRange::FirstN(n_ms)
                            }
                            caprust_core::clip::SpeedRampRange::LastN(_) => {
                                caprust_core::clip::SpeedRampRange::LastN(n_ms)
                            }
                            caprust_core::clip::SpeedRampRange::WholeClip => {
                                caprust_core::clip::SpeedRampRange::WholeClip
                            }
                        };
                        state.pending.push(PendingEdit::SpeedRange(new_range));
                    }
                    ui.end_row();
                }
            });
    });

    // Presets
    ui.horizontal(|ui| {
        ui.label(tr("props-field-speed-preset"));
        use caprust_core::clip::{EaseCurve, SpeedRampRange};
        type Preset = (&'static str, f32, Option<f32>, EaseCurve, SpeedRampRange);
        let presets: &[Preset] = &[
            (
                "1x",
                1.0,
                None,
                EaseCurve::Linear,
                SpeedRampRange::WholeClip,
            ),
            (
                "0.5x",
                0.5,
                None,
                EaseCurve::Linear,
                SpeedRampRange::WholeClip,
            ),
            (
                "2x",
                2.0,
                None,
                EaseCurve::Linear,
                SpeedRampRange::WholeClip,
            ),
            (
                "4x",
                4.0,
                None,
                EaseCurve::Linear,
                SpeedRampRange::WholeClip,
            ),
            (
                "Slow-out",
                1.0,
                Some(0.5),
                EaseCurve::EaseOut,
                SpeedRampRange::LastN(2000),
            ),
            (
                "Fast-in",
                0.5,
                Some(1.0),
                EaseCurve::EaseIn,
                SpeedRampRange::FirstN(2000),
            ),
            (
                "Ramp-up",
                0.5,
                Some(2.0),
                EaseCurve::EaseIn,
                SpeedRampRange::WholeClip,
            ),
            (
                "Ramp-down",
                2.0,
                Some(0.5),
                EaseCurve::EaseOut,
                SpeedRampRange::WholeClip,
            ),
        ];
        for (label, start_v, end_v, e, r) in presets {
            let selected = (clip.speed - *start_v).abs() < 0.01
                && clip.speed_end == *end_v
                && clip.speed_ease == *e
                && clip.speed_range == *r;
            if chip::chip(ui, *label, selected).clicked() && !selected {
                state.pending.push(PendingEdit::Speed(*start_v));
                state.pending.push(PendingEdit::SpeedEnd(*end_v));
                state.pending.push(PendingEdit::SpeedEase(*e));
                state.pending.push(PendingEdit::SpeedRange(*r));
            }
        }
    });
}

fn show_sound(ui: &mut Ui, clip: &Clip, state: &mut PropertiesState, project: &ProjectState) {
    ui.label(egui::RichText::new(tr("props-sound-volume")).strong());
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        let mut vol = clip.volume_db;
        if ui
            .add(
                egui::Slider::new(&mut vol, -30.0..=30.0)
                    .suffix(" dB")
                    .show_value(true),
            )
            .changed()
        {
            state.pending.push(PendingEdit::VolumeDb(vol));
        }
    });

    ui.add_space(space::M_PLUS);
    ui.separator();

    // ---- Auto-ducking ----
    // Only meaningful on audio-bearing clips. The list of candidates
    // is every other audio-bearing clip in the project; picking one
    // makes this clip drop in level whenever that clip's stream plays.
    ui.label(egui::RichText::new(tr("props-sound-ducking")).strong());
    ui.add_space(space::XS);
    // Candidates are every OTHER clip whose audio actually reaches the
    // mix. Use the same helper as the timeline's duck zones; the old
    // local match let a clip on a muted track be selected even though
    // the export skips it, so the choice silently did nothing.
    let mut candidates: Vec<(uuid::Uuid, String)> = Vec::new();
    let mut all_labels: Vec<(uuid::Uuid, String)> = Vec::new();
    for c in &state.last_project_clips {
        if c.id == clip.id {
            continue;
        }
        // Human-readable label: name if set, else "<kind> clip",
        // followed by "@ MM:SS (duration)". Avoids the UUID soup the
        // old version showed when clips had no explicit name.
        let kind_label = match &c.clip_type {
            caprust_core::ClipType::Audio { .. } => "Audio",
            caprust_core::ClipType::Narration { .. } => "Narration",
            caprust_core::ClipType::Video { .. } => "Video",
            _ => "Clip",
        };
        let name = c.name.clone().unwrap_or_else(|| kind_label.to_string());
        let start_s = c.start_time_ms / 1000;
        let dur_s = c.duration_ms / 1000;
        let label = format!(
            "{} @ {:02}:{:02} ({:.1}s)",
            name,
            start_s / 60,
            start_s % 60,
            dur_s as f64,
        );
        all_labels.push((c.id, label.clone()));
        if crate::timeline::contributes_audio(project, c) {
            candidates.push((c.id, label));
        }
    }

    // Resolve the selected label from the full list, not the filtered
    // one: if its track was muted after selection, showing "None" here
    // would lie about what the project actually stores.
    let current_label = clip
        .duck_against
        .and_then(|u| {
            all_labels
                .iter()
                .find(|(id, _)| *id == u)
                .map(|(_, l)| l.clone())
        })
        .unwrap_or_else(|| tr("props-sound-duck-none"));

    ui.horizontal(|ui| {
        ui.label(tr("props-sound-duck-against"));
        egui::ComboBox::from_id_salt("duck_against_combo")
            .selected_text(current_label)
            .width(200.0) // font-family combo; component-specific
            .show_ui(ui, |ui| {
                if chip::chip(ui, tr("props-sound-duck-none"), clip.duck_against.is_none())
                    .clicked()
                {
                    state.pending.push(PendingEdit::DuckAgainst(None));
                }
                for (id, label) in &candidates {
                    let selected = clip.duck_against == Some(*id);
                    if chip::chip(ui, label, selected).clicked() && !selected {
                        state.pending.push(PendingEdit::DuckAgainst(Some(*id)));
                    }
                }
            });
    });
    ui.label(
        egui::RichText::new(tr("props-sound-duck-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    // The control can become invalid after selection (e.g. its track was
    // muted). Say so instead of leaving a combo that looks active but
    // produces no sidechain in the export.
    if clip
        .duck_against
        .is_some_and(|id| !candidates.iter().any(|(cid, _)| *cid == id))
    {
        ui.label(
            egui::RichText::new(tr("props-sound-duck-inactive"))
                .small()
                .color(egui::Color32::from_rgb(230, 170, 80)),
        );
    }

    // Reduction slider: only meaningful with a control clip chosen.
    if clip.duck_against.is_some() {
        ui.horizontal(|ui| {
            ui.label(tr("props-sound-duck-reduction"));
            let mut db = clip.duck_reduction_db;
            let resp = ui.add(
                egui::Slider::new(&mut db, -40.0..=-1.0)
                    .fixed_decimals(1)
                    .suffix(" dB"),
            );
            if resp.changed() {
                state.pending.push(PendingEdit::DuckReductionDb(db));
            }
        });
    }

    ui.add_space(space::M_PLUS);
    ui.separator();

    // ---- Volume automation (keyframes) ----
    ui.label(egui::RichText::new(tr("props-sound-automation")).strong());
    ui.add_space(space::XS);

    let mut kfs = clip.volume_keyframes.clone();
    let mut changed = false;
    let max_kfs = 20usize;

    if kfs.is_empty() {
        ui.label(
            egui::RichText::new(tr("props-sound-no-kf"))
                .italics()
                .color(egui::Color32::from_gray(150)),
        );
        ui.add_space(space::XS);
    } else {
        // Local table header
        egui::Grid::new("kf_header")
            .num_columns(4)
            .spacing([space::S, space::XS])
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(tr("props-sound-kf-time"))
                        .small()
                        .color(egui::Color32::from_gray(140)),
                );
                ui.label(
                    egui::RichText::new(tr("props-sound-kf-gain"))
                        .small()
                        .color(egui::Color32::from_gray(140)),
                );
                ui.label("");
                ui.label("");
                ui.end_row();
            });
    }

    let clip_dur = clip.duration_ms;
    let mut remove_idx: Option<usize> = None;
    egui::ScrollArea::vertical()
        .id_salt("kf_list")
        .max_height(180.0) // keyframe list cap; component-specific
        .show(ui, |ui| {
            egui::Grid::new("kf_rows")
                .num_columns(4)
                .spacing([space::S, space::XS])
                .show(ui, |ui| {
                    for (i, kf) in kfs.iter_mut().enumerate() {
                        let mut t = kf.t_ms as f64;
                        if ui
                            .add(
                                egui::DragValue::new(&mut t)
                                    .range(0.0..=(clip_dur as f64))
                                    .speed(10.0)
                                    .suffix(" ms"),
                            )
                            .changed()
                        {
                            kf.t_ms = t.max(0.0) as u64;
                            changed = true;
                        }
                        let mut g = kf.gain_db;
                        if ui
                            .add(
                                egui::DragValue::new(&mut g)
                                    .range(-40.0..=40.0)
                                    .speed(0.5)
                                    .suffix(" dB"),
                            )
                            .changed()
                        {
                            kf.gain_db = g;
                            changed = true;
                        }
                        if ui.small_button("X").clicked() {
                            remove_idx = Some(i);
                        }
                        ui.label(
                            egui::RichText::new(format!("#{}", i + 1))
                                .small()
                                .color(egui::Color32::from_gray(120)),
                        );
                        ui.end_row();
                    }
                });
        });

    if let Some(i) = remove_idx {
        if i < kfs.len() {
            kfs.remove(i);
            changed = true;
        }
    }

    ui.add_space(space::XS);
    let can_add = kfs.len() < max_kfs;
    let add_resp = ui.add_enabled(can_add, egui::Button::new(tr("props-sound-add-kf")));
    if add_resp.clicked() {
        // Place at the playhead relative to the clip's start, clamped
        // inside [0, duration]. Default gain = static volume_db so the
        // new point does not change the sound until the user edits it.
        let t = state
            .last_playhead_ms
            .saturating_sub(clip.start_time_ms)
            .min(clip.duration_ms);
        kfs.push(caprust_core::clip::VolumeKeyframe {
            t_ms: t,
            gain_db: clip.volume_db,
        });
        changed = true;
    }
    if !can_add {
        add_resp.on_hover_text(tr("props-sound-kf-limit"));
    }

    if changed {
        kfs.sort_by_key(|k| k.t_ms);
        state.pending.push(PendingEdit::VolumeKeyframes(kfs));
    }

    ui.add_space(space::M_PLUS);
    ui.separator();

    ui.label(egui::RichText::new(tr("props-sound-fade")).strong());
    ui.add_space(space::XS);
    // Model stores milliseconds; the slider works in seconds. Max is
    // the smaller of (clip duration, 5 s) so a long clip cannot
    // accept a fade that extends beyond its own length.
    let max_sec = (clip.duration_ms as f32 / 1000.0).min(5.0);
    let mut fade_in_s = clip.fade_in_ms as f32 / 1000.0;
    let mut fade_out_s = clip.fade_out_ms as f32 / 1000.0;
    egui::Grid::new("clip_fade_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr("props-sound-fade-in"));
            if ui
                .add(
                    egui::Slider::new(&mut fade_in_s, 0.0..=max_sec)
                        .suffix(" s")
                        .fixed_decimals(2),
                )
                .changed()
            {
                state.pending.push(PendingEdit::FadeInSec(fade_in_s));
            }
            ui.end_row();
            ui.label(tr("props-sound-fade-out"));
            if ui
                .add(
                    egui::Slider::new(&mut fade_out_s, 0.0..=max_sec)
                        .suffix(" s")
                        .fixed_decimals(2),
                )
                .changed()
            {
                state.pending.push(PendingEdit::FadeOutSec(fade_out_s));
            }
            ui.end_row();
        });

    ui.add_space(space::M_PLUS);
    ui.separator();
    ui.label(egui::RichText::new(tr("props-sound-processing")).strong());
    ui.add_space(space::XS);
    // Order matters in the render graph: denoise runs first (cleans
    // the signal), then voice boost (raises quiet parts), then
    // loudnorm last (targets a final integrated loudness).
    let mut norm = clip.audio_normalize;
    if switch::switch_labeled(ui, &mut norm, tr("props-sound-normalize")).changed() {
        state.pending.push(PendingEdit::AudioNormalize(norm));
    }
    let mut denoise = clip.audio_denoise;
    if switch::switch_labeled(ui, &mut denoise, tr("props-sound-denoise")).changed() {
        state.pending.push(PendingEdit::AudioDenoise(denoise));
    }
    let mut voice_boost = clip.audio_voice_boost;
    if switch::switch_labeled(ui, &mut voice_boost, tr("props-sound-boost")).changed() {
        state
            .pending
            .push(PendingEdit::AudioVoiceBoost(voice_boost));
    }
    let mut telephone = clip.audio_telephone;
    if switch::switch_labeled(ui, &mut telephone, tr("props-sound-telephone")).changed() {
        state.pending.push(PendingEdit::AudioTelephone(telephone));
    }
    let mut bass = clip.audio_bass;
    if switch::switch_labeled(ui, &mut bass, tr("props-sound-bass")).changed() {
        state.pending.push(PendingEdit::AudioBass(bass));
    }
    let mut echo = clip.audio_echo;
    if switch::switch_labeled(ui, &mut echo, tr("props-sound-echo")).changed() {
        state.pending.push(PendingEdit::AudioEcho(echo));
    }
    let mut chipmunk = clip.audio_chipmunk;
    if switch::switch_labeled(ui, &mut chipmunk, tr("props-sound-chipmunk")).changed() {
        state.pending.push(PendingEdit::AudioChipmunk(chipmunk));
    }

    // Broad EQ: three named shapes instead of free gain controls, so
    // the setting is understandable and maps to one ffmpeg chain.
    use caprust_core::clip::AudioEqPreset;
    let current_eq = clip.audio_eq;
    let eq_label = match current_eq {
        AudioEqPreset::None => tr("props-sound-eq-none"),
        AudioEqPreset::Voice => tr("props-sound-eq-voice"),
        AudioEqPreset::Podcast => tr("props-sound-eq-podcast"),
        AudioEqPreset::Music => tr("props-sound-eq-music"),
    };
    let mut pending_eq: Option<AudioEqPreset> = None;
    ui.horizontal(|ui| {
        ui.label(tr("props-sound-eq"));
        egui::ComboBox::from_id_salt("audio_eq_combo")
            .selected_text(eq_label)
            .width(130.0)
            .show_ui(ui, |ui| {
                for (preset, key) in [
                    (AudioEqPreset::None, "props-sound-eq-none"),
                    (AudioEqPreset::Voice, "props-sound-eq-voice"),
                    (AudioEqPreset::Podcast, "props-sound-eq-podcast"),
                    (AudioEqPreset::Music, "props-sound-eq-music"),
                ] {
                    if ui.selectable_label(current_eq == preset, tr(key)).clicked()
                        && current_eq != preset
                    {
                        pending_eq = Some(preset);
                    }
                }
            });
    });
    if let Some(v) = pending_eq {
        state.pending.push(PendingEdit::AudioEq(v));
    }

    ui.add_space(space::XS);
    if button::secondary(ui, tr("props-sound-beats")).clicked() {
        state.pending.push(PendingEdit::StartBeatAnalysis);
    }
    if button::secondary(ui, tr("props-sound-autocut")).clicked() {
        state.pending.push(PendingEdit::StartBeatAutocut);
    }
}

fn show_effects(
    ui: &mut Ui,
    clip: &Clip,
    state: &mut PropertiesState,
    models: &mut ModelRegistry,
    settings: &AppSettings,
) {
    ui.label(egui::RichText::new(tr("props-tab-effects")).strong());
    ui.add_space(space::S);

    // Audio and Narration clips have no picture. Color LUT, blend mode
    // and transitions are meaningless for them and used to render as
    // dead controls on an audio clip, so all three sections are gated
    // off below. Only the Effects list applies.
    let clip_is_audio = matches!(
        clip.clip_type,
        ClipType::Audio { .. } | ClipType::Narration { .. }
    );
    if !clip_is_audio {
        // --- Color LUT ---
        ui.label(egui::RichText::new(tr("props-lut")).strong());
        ui.add_space(space::XS);
        let lut_id = clip.lut.clone().unwrap_or_default();
        let lut_label = if lut_id.is_empty() {
            tr("props-lut-none")
        } else {
            builtin_lut_label(&lut_id)
        };
        egui::Grid::new("clip_lut")
            .num_columns(3)
            .spacing([space::S, space::XS])
            .show(ui, |ui| {
                ui.label(lut_label);
                if ui.small_button(tr("props-lut-clear")).clicked() && clip.lut.is_some() {
                    state.pending.push(PendingEdit::ClearLut);
                }
                ui.end_row();

                ui.label("");
                ui.label("");
                ui.end_row();

                // Built-in picker.
                ui.label(tr("props-lut-builtin"));
                egui::ComboBox::from_id_salt("lut_builtin_combo")
                    .selected_text(if lut_id.is_empty() {
                        tr("props-lut-none")
                    } else {
                        builtin_lut_label(&lut_id)
                    })
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(lut_id.is_empty(), tr("props-lut-none"))
                            .clicked()
                        {
                            state.pending.push(PendingEdit::ClearLut);
                        }
                        for (id, label) in builtin_luts() {
                            let selected = lut_id == id;
                            if ui.selectable_label(selected, label).clicked() && !selected {
                                state.pending.push(PendingEdit::SetLut(id.to_string()));
                            }
                        }
                    });
                ui.end_row();

                // Custom .cube upload.
                ui.label(tr("props-lut-custom"));
                if ui.button(tr("props-lut-upload")).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Cube LUT", &["cube"])
                        .pick_file()
                    {
                        let path_str = path.to_string_lossy().to_string();
                        state.pending.push(PendingEdit::SetLut(path_str));
                    }
                }
                ui.label("");
                ui.end_row();
            });

        ui.add_space(space::S);

        // --- Blend mode ---
        ui.label(egui::RichText::new(tr("props-blend-mode")).strong());
        ui.add_space(space::XS);
        let blend_id = clip.blend_mode.clone().unwrap_or_default();
        egui::ComboBox::from_id_salt("clip_blend_combo")
            .selected_text(if blend_id.is_empty() || blend_id == "normal" {
                tr("props-blend-none")
            } else {
                blend_id.clone()
            })
            .width(160.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        blend_id.is_empty() || blend_id == "normal",
                        tr("props-blend-none"),
                    )
                    .clicked()
                {
                    state.pending.push(PendingEdit::BlendMode(None));
                }
                for id in [
                    "multiply",
                    "screen",
                    "overlay",
                    "darken",
                    "lighten",
                    "difference",
                    "exclusion",
                    "dodge",
                    "burn",
                    "hardlight",
                    "softlight",
                    "addition",
                    "subtract",
                    "average",
                ] {
                    let selected = blend_id == id;
                    if ui.selectable_label(selected, id).clicked() && !selected {
                        state
                            .pending
                            .push(PendingEdit::BlendMode(Some(id.to_string())));
                    }
                }
            });

        ui.add_space(space::S);

        // --- Transitions ---
        ui.label(egui::RichText::new("Transitions").strong());
        egui::Grid::new("clip_transitions")
            .num_columns(3)
            .spacing([space::S, space::XS])
            .show(ui, |ui| {
                ui.label("In");
                ui.label(clip.transition_in.clone().unwrap_or_else(|| "—".into()));
                if clip.transition_in.is_some() && ui.small_button(ph::X).clicked() {
                    state.pending.push(PendingEdit::ClearTransitionIn);
                }
                ui.end_row();

                // Easing row for the in transition. Visible only when
                // there is a transition, and only enabled for the
                // all transitions, now that easing is a timestamp warp.
                if clip.transition_in.is_some() {
                    ui.label(tr("props-transition-easing"));
                    let supports_easing = clip.transition_in.as_deref() == Some("fade");
                    ui.add_enabled_ui(supports_easing, |ui| {
                        egui::ComboBox::from_id_salt("trans_in_ease_combo")
                            .selected_text(ease_label(clip.transition_in_easing))
                            .width(140.0)
                            .show_ui(ui, |ui| {
                                for e in [
                                    caprust_core::clip::EaseCurve::Linear,
                                    caprust_core::clip::EaseCurve::EaseIn,
                                    caprust_core::clip::EaseCurve::EaseOut,
                                    caprust_core::clip::EaseCurve::EaseInOut,
                                ] {
                                    let selected = clip.transition_in_easing == e;
                                    if chip::chip(ui, ease_label(e), selected).clicked()
                                        && !selected
                                    {
                                        state.pending.push(PendingEdit::TransitionInEasing(e));
                                    }
                                }
                            });
                    });
                    ui.label("");
                    ui.end_row();

                    // Shared duration slider on the in row. Applies to
                    // both edges; not duplicated on the out side.
                    ui.label(tr("props-transition-duration"));
                    let mut dur = clip.transition_duration_ms;
                    let resp = ui.add(
                        egui::Slider::new(&mut dur, 100..=3000)
                            .suffix(" ms")
                            .step_by(10.0),
                    );
                    if resp.changed() && dur != clip.transition_duration_ms {
                        state.pending.push(PendingEdit::TransitionDuration(dur));
                    }
                    ui.label("");
                    ui.end_row();
                }

                ui.label("Out");
                ui.label(clip.transition_out.clone().unwrap_or_else(|| "—".into()));
                if clip.transition_out.is_some() && ui.small_button(ph::X).clicked() {
                    state.pending.push(PendingEdit::ClearTransitionOut);
                }
                ui.end_row();

                if clip.transition_out.is_some() {
                    ui.label(tr("props-transition-easing"));
                    let supports_easing = clip.transition_out.as_deref() == Some("fade");
                    ui.add_enabled_ui(supports_easing, |ui| {
                        egui::ComboBox::from_id_salt("trans_out_ease_combo")
                            .selected_text(ease_label(clip.transition_out_easing))
                            .width(140.0)
                            .show_ui(ui, |ui| {
                                for e in [
                                    caprust_core::clip::EaseCurve::Linear,
                                    caprust_core::clip::EaseCurve::EaseIn,
                                    caprust_core::clip::EaseCurve::EaseOut,
                                    caprust_core::clip::EaseCurve::EaseInOut,
                                ] {
                                    let selected = clip.transition_out_easing == e;
                                    if chip::chip(ui, ease_label(e), selected).clicked()
                                        && !selected
                                    {
                                        state.pending.push(PendingEdit::TransitionOutEasing(e));
                                    }
                                }
                            });
                    });
                    ui.label("");
                    ui.end_row();
                }
            });

        ui.add_space(space::M_PLUS);
        ui.separator();
    }

    // --- Applied effects ---
    ui.label(egui::RichText::new("Applied Effects").strong());
    ui.add_space(space::XS);

    if clip.effects.is_empty() {
        ui.label(
            egui::RichText::new(tr("props-effects-empty"))
                .italics()
                .color(egui::Color32::from_gray(140)),
        );
    } else {
        let mut to_remove: Option<String> = None;
        let mut amount_edits: Vec<(String, f32)> = Vec::new();
        for fx in &clip.effects {
            ui.horizontal(|ui| {
                ui.label(format!("{} {}", ph::SPARKLE, fx.effect_id));
                let mut amount = fx.amount;
                if ui
                    .add(
                        egui::Slider::new(&mut amount, 0.0..=4.0)
                            .fixed_decimals(2)
                            .show_value(true),
                    )
                    .on_hover_text(tr("props-fx-amount"))
                    .changed()
                {
                    amount_edits.push((fx.effect_id.clone(), amount));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(ph::X).clicked() {
                        to_remove = Some(fx.effect_id.clone());
                    }
                });
            });
        }
        if let Some(id) = to_remove {
            state.pending.push(PendingEdit::RemoveEffect(id));
        }
        for (id, amount) in amount_edits {
            state.pending.push(PendingEdit::SetEffectAmount(id, amount));
        }
    }

    ui.add_space(space::M);
    ui.label(
        egui::RichText::new(tr("props-effects-hint"))
            .small()
            .color(egui::Color32::from_gray(160)),
    );

    // --- Saved effect stacks ---
    ui.add_space(space::M);
    ui.separator();
    ui.label(egui::RichText::new(tr("props-preset-title")).strong());
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.text_edit_singleline(&mut state.effect_preset_name);
        if ui.button(tr("props-preset-save")).clicked() {
            let name = state.effect_preset_name.clone();
            if !name.trim().is_empty() {
                state.pending.push(PendingEdit::SaveEffectPreset(name));
            }
        }
    });
    if settings.effect_presets.is_empty() {
        ui.label(
            egui::RichText::new(tr("props-preset-empty"))
                .small()
                .color(egui::Color32::from_gray(160)),
        );
    } else {
        for p in &settings.effect_presets {
            ui.horizontal(|ui| {
                ui.label(&p.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(ph::TRASH).clicked() {
                        state
                            .pending
                            .push(PendingEdit::DeleteEffectPreset(p.name.clone()));
                    }
                    if ui.button(tr("props-preset-apply")).clicked() {
                        state
                            .pending
                            .push(PendingEdit::ApplyEffectPreset(p.name.clone()));
                    }
                });
            });
        }
    }

    // --- AI Enhance (Real-ESRGAN) ---
    // Ensure models are scanned first
    models.scan_local(&settings.effective_models_dir());

    // Check if Real-ESRGAN model is ready and enabled
    let enhance_model = models.models.iter().find(|m| m.id == "realesrgan-x4plus");
    if let Some(model) = enhance_model {
        if model.status == ModelStatus::Ready && model.enabled {
            ui.add_space(space::M);
            ui.separator();
            ui.add_space(space::S);
            ui.label(egui::RichText::new(tr("props-ai-enhance")).strong());
            ui.add_space(space::XS);
            ui.label(
                egui::RichText::new(tr("props-ai-enhance-hint"))
                    .small()
                    .color(egui::Color32::from_gray(160)),
            );
            let has_enhance = clip.effects.iter().any(|fx| fx.effect_id == "ai_enhance");
            let mut enhance_enabled = has_enhance;
            if ui
                .checkbox(&mut enhance_enabled, tr("props-ai-enhance-enable"))
                .on_hover_text(tr("props-ai-enhance-enable-hint"))
                .changed()
            {
                if enhance_enabled {
                    state
                        .pending
                        .push(PendingEdit::AddEffect("ai_enhance".to_string()));
                } else {
                    state
                        .pending
                        .push(PendingEdit::RemoveEffect("ai_enhance".to_string()));
                }
            }
        }
    }
}

fn clip_kind_label(clip: &Clip) -> &'static str {
    match &clip.clip_type {
        ClipType::Video { .. } => "Video Clip",
        ClipType::Audio { .. } => "Audio Clip",
        ClipType::Image { .. } => "Image Clip",
        ClipType::TextOverlay { .. } => "Text Overlay",
        ClipType::Captions { .. } => "Captions",
        ClipType::Narration { .. } => "Narration",
    }
}

fn format_duration(ms: u64) -> String {
    let s = ms / 1000;
    let m = s / 60;
    let sec = s % 60;
    let millis = ms % 1000;
    format!("{m:02}:{sec:02}.{millis:03}")
}

/// The Sticker tab: everything about where the mark sits and how it
/// behaves, and nothing that belongs to footage.
/// The Trajectory tab: keyframed movement over the clip's own time.
///
/// The same tab for text and for stickers, and the same keyframes mean
/// the same thing on both -- a point in frame fractions, where 0.5, 0.5 is
/// the middle of the frame. The static placement is in a different space
/// (a fraction of the thing's travel, which depends on how big it is),
/// which is why the tab converts rather than sharing the numbers.
fn show_trajectory(
    ui: &mut Ui,
    clip: &mut Clip,
    state: &mut PropertiesState,
    playhead_ms: u64,
    project_dimensions: (u32, u32),
) {
    let (fw, fh) = project_dimensions;
    let fa = fw as f32 / fh.max(1) as f32;

    // Where the thing is right now, in the trajectory's space.
    let current_centre = match &clip.clip_type {
        ClipType::Image { .. } => clip
            .overlay
            .as_ref()
            .map(|p| p.centre(fa))
            .unwrap_or((0.5, 0.5)),
        ClipType::TextOverlay { motion, .. } | ClipType::Captions { motion, .. } => {
            (0.5 + motion.x, 0.5 + motion.y)
        }
        _ => (0.5, 0.5),
    };

    ui.label(egui::RichText::new(tr("props-trajectory")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("props-trajectory-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);

    // The editor paints from the live clip so a drag gives immediate
    // visual feedback, but only SetClipCommand may write the project.
    // Otherwise the command snapshots the already-dragged trajectory as
    // its `before` (set_clip.rs:383) and undo becomes a no-op. Remember
    // the pre-edit value and restore it just before emitting the command;
    // the command is drained and executed later in this same frame
    // (app.rs:10904), so the next frame already shows the new value.
    let before = clip.trajectory.clone();

    // --- Curve editor (KeyframeEditor) ---
    // Show editor even with 0/1 keyframes (shows grid + points)
    let mut dirty = false;
    ui.group(|ui| {
        ui.set_min_height(140.0);
        if crate::panels::keyframes::KeyframeEditor::show(ui, clip, playhead_ms) {
            dirty = true;
        }
    });
    ui.add_space(space::S);

    // Use clip.trajectory directly for immediate visual feedback during drag
    let keys = &mut clip.trajectory;

    // Guidance for keyframe count
    match keys.len() {
        0 => {
            ui.label(
                egui::RichText::new(tr("props-trajectory-empty"))
                    .small()
                    .color(egui::Color32::from_gray(130)),
            );
            ui.add_space(space::XS);
            ui.label(tr("props-trajectory-need-more"));
        }
        1 => {
            ui.label(
                egui::RichText::new(tr("props-trajectory-empty"))
                    .small()
                    .color(egui::Color32::from_gray(130)),
            );
            ui.add_space(space::XS);
            ui.label(tr("props-trajectory-need-second"));
        }
        _ => {}
    }

    // One row per keyframe: when, where, and a way to remove it.
    let mut remove: Option<usize> = None;
    for (i, k) in keys.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let mut t = k.t_ms as f32 / 1000.0;
            if ui
                .add(
                    egui::Slider::new(&mut t, 0.0..=60.0)
                        .suffix(" s")
                        .text(tr("props-trajectory-time")),
                )
                .changed()
            {
                k.t_ms = (t * 1000.0).round() as u64;
                dirty = true;
            }
            if ui.button("x").clicked() {
                remove = Some(i);
            }
        });
        ui.horizontal(|ui| {
            let mut x = k.centre_x;
            if ui
                .add(egui::Slider::new(&mut x, 0.0..=1.0).text("x"))
                .changed()
            {
                k.centre_x = x;
                dirty = true;
            }
            let mut y = k.centre_y;
            if ui
                .add(egui::Slider::new(&mut y, 0.0..=1.0).text("y"))
                .changed()
            {
                k.centre_y = y;
                dirty = true;
            }
        });
    }
    if let Some(i) = remove {
        keys.remove(i);
        dirty = true;
    }

    // Add a keyframe where the thing is now, at the playhead.
    if ui.button(tr("props-trajectory-add")).clicked() {
        let t = playhead_ms.saturating_sub(clip.start_time_ms);
        keys.push(caprust_core::clip::MotionKeyframe::new(
            t,
            current_centre.0,
            current_centre.1,
        ));
        keys.sort_by_key(|k| k.t_ms);
        dirty = true;
    }

    if dirty {
        let next = keys.clone();
        clip.trajectory = before;
        state.pending.push(PendingEdit::Trajectory(next));
    }
}

/// Show the generic keyframe tracks for a clip (scale, rotation, opacity, effect amount, etc.).
fn show_keyframe_tracks(
    ui: &mut Ui,
    clip: &Clip,
    state: &mut PropertiesState,
    playhead_ms: u64,
    project_dimensions: (u32, u32),
) {
    let (fw, fh) = project_dimensions;
    let _fa = fw as f32 / fh.max(1) as f32;

    ui.label(egui::RichText::new(tr("props-keyframe-tracks")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("props-keyframe-tracks-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);

    let mut tracks = clip.keyframe_tracks.clone();
    let mut dirty = false;

    // Always render the track list area (handles 0 tracks gracefully)
    // Add track button
    ui.horizontal(|ui| {
        if ui.button(tr("props-keyframe-tracks-add")).clicked() {
            tracks.push(caprust_core::clip::KeyframeTrack {
                property: "scale".to_string(),
                keyframes: vec![],
            });
            dirty = true;
        }
    });
    ui.add_space(space::S);

    // Show empty hint when no tracks
    if tracks.is_empty() {
        ui.label(
            egui::RichText::new(tr("props-keyframe-tracks-empty"))
                .small()
                .color(egui::Color32::from_gray(130)),
        );
        ui.add_space(space::S);
        ui.label(tr("props-keyframe-tracks-add-hint"));
        ui.add_space(space::S);
    }

    // Show each track
    let mut remove_track: Option<usize> = None;
    for (track_idx, track) in tracks.iter_mut().enumerate() {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&track.property).strong());
                if ui.small_button("x").clicked() {
                    remove_track = Some(track_idx);
                }
            });
            ui.add_space(space::XS);

            // Property name editor
            ui.horizontal(|ui| {
                ui.label(tr("props-keyframe-property"));
                let mut prop = track.property.clone();
                if ui.text_edit_singleline(&mut prop).changed() {
                    track.property = prop;
                    dirty = true;
                }
            });

            // Keyframe editor for this track - uses Keyframe directly.
            // `tracks` above is a clone: without this flag a dragged
            // point is never written back to the clip and the bullet
            // snaps back on the next frame (3.0.1).
            ui.add_space(space::XS);
            // Keyframe times are relative to the clip, and the curve's
            // time axis is the clip duration (not the first/last point).
            // A per-track Id keeps drag state from leaking between the
            // three open editors (3.0.3 / 3.1).
            let changed = crate::panels::keyframes::KeyframeEditor::show_keyframe_track(
                ui,
                track,
                playhead_ms.saturating_sub(clip.start_time_ms),
                clip.duration_ms,
                egui::Id::new(("kf-track", clip.id.to_string(), track_idx)),
            );
            if changed {
                dirty = true;
            }

            // Guidance for keyframe count
            match track.keyframes.len() {
                0 => {
                    ui.label(
                        egui::RichText::new(tr("props-keyframe-need-more"))
                            .small()
                            .color(egui::Color32::from_gray(130)),
                    );
                }
                1 => {
                    ui.label(
                        egui::RichText::new(tr("props-keyframe-need-second"))
                            .small()
                            .color(egui::Color32::from_gray(130)),
                    );
                }
                _ => {}
            }

            // Add keyframe at playhead
            ui.add_space(space::XS);
            ui.horizontal(|ui| {
                if ui.button(tr("props-keyframe-add-at-playhead")).clicked() {
                    track.keyframes.push(caprust_core::clip::Keyframe {
                        t: (playhead_ms.saturating_sub(clip.start_time_ms) as f64) / 1000.0,
                        value: 1.0,
                        ease: caprust_core::clip::EaseCurve::default(),
                    });
                    track
                        .keyframes
                        .sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
                    dirty = true;
                }
            });
        });
    }

    if let Some(idx) = remove_track {
        tracks.remove(idx);
        dirty = true;
    }

    if dirty {
        state.pending.push(PendingEdit::KeyframeTracks(tracks));
    }
}

fn show_sticker(
    ui: &mut Ui,
    clip: &Clip,
    state: &mut PropertiesState,
    project_dimensions: (u32, u32),
) {
    let heading = if clip.overlay.as_ref().is_some_and(|p| p.full_frame) {
        "props-frame"
    } else {
        "props-sticker"
    };
    ui.label(egui::RichText::new(tr(heading)).strong());
    ui.add_space(space::XS);
    show_sticker_placement(ui, clip, state, project_dimensions);

    // Duration is how long the mark stays up, which for a still is the
    // only timing there is.
    ui.separator();
    ui.label(egui::RichText::new(tr("props-sticker-timing")).strong());
    ui.add_space(space::XS);
    let mut secs = clip.duration_ms as f32 / 1000.0;
    if ui
        .add(
            egui::Slider::new(&mut secs, 0.2..=15.0)
                .suffix(" s")
                .text(tr("props-sticker-duration")),
        )
        .changed()
    {
        state
            .pending
            .push(PendingEdit::TrimDuration((secs * 1000.0).round() as u64));
    }
}

/// Scale, position and animation for a clip that sits on the frame
/// instead of filling it.
///
/// The values are fractions rather than pixels so a sticker keeps its
/// proportions when the project changes resolution -- a percentage of the
/// frame is the only number that means the same thing on a 720p phone
/// export and a 4K master.
fn show_sticker_placement(
    ui: &mut Ui,
    clip: &Clip,
    state: &mut PropertiesState,
    project_dimensions: (u32, u32),
) {
    let Some(place) = clip.overlay.clone() else {
        return;
    };

    // A full-canvas frame has no travel: x/y/scale/rotation are all
    // determined by the PNG and the project geometry. Showing sliders
    // here would let the user type numbers the render ignores.
    if place.full_frame {
        ui.label(
            egui::RichText::new(tr("props-frame-fixed-hint"))
                .small()
                .weak(),
        );
        return;
    }

    // The top of the range is what fits in this project's frame at this
    // sticker's angle, not a constant. A slider that lets you go past it
    // shows you a number the render cannot use.
    let (fw, fh) = project_dimensions;
    let fa = fw as f32 / fh.max(1) as f32;
    let max_scale = place.max_scale(fa);
    let mut scale = place.scale;
    if ui
        .add(
            egui::Slider::new(&mut scale, 0.02..=max_scale)
                .suffix(" x H")
                .text(tr("props-sticker-scale")),
        )
        .changed()
    {
        set_overlay(
            clip,
            state,
            Some(caprust_core::clip::OverlayPlacement {
                scale,
                x: place.x,
                y: place.y,
                aspect: place.aspect,
                rotation: place.rotation,
                animation: place.animation.clone(),
                full_frame: false,
            }),
        );
    }

    // Named anchors are the camera-PiP workflow: pick a corner or edge
    // instead of solving the travel-fraction x/y sliders by hand. The
    // combo only writes the same OverlayPlacement a drag would write.
    let active_anchor = caprust_core::clip::OverlayAnchor::ALL
        .into_iter()
        .find(|a| a.matches(&place, fa));
    egui::ComboBox::from_label(tr("props-overlay-anchor"))
        .selected_text(overlay_anchor_name(active_anchor))
        .show_ui(ui, |ui| {
            // Custom only labels an existing drag/value; it deliberately
            // writes nothing back into the placement.
            let _ = ui.selectable_label(active_anchor.is_none(), tr("props-overlay-anchor-custom"));
            for anchor in caprust_core::clip::OverlayAnchor::ALL {
                if ui
                    .selectable_label(
                        active_anchor == Some(anchor),
                        overlay_anchor_name(Some(anchor)),
                    )
                    .clicked()
                {
                    set_overlay(
                        clip,
                        state,
                        Some(anchor.placement(scale, place.aspect, fa, place.rotation)),
                    );
                }
            }
        });

    let mut rotation = place.rotation;
    if ui
        .add(
            egui::Slider::new(&mut rotation, -180.0..=180.0)
                .suffix("°")
                .text(tr("props-sticker-rotation")),
        )
        .changed()
    {
        set_overlay(
            clip,
            state,
            Some(caprust_core::clip::OverlayPlacement {
                scale: place.scale,
                x: place.x,
                y: place.y,
                aspect: place.aspect,
                rotation,
                animation: place.animation.clone(),
                full_frame: false,
            }),
        );
    }

    let (mut x, mut y) = (place.x, place.y);
    // `x`/`y` are fractions of the sticker's own travel, not of the
    // frame, which is not obvious from the numbers. Say so once rather
    // than leaving a slider that reads as "72% down" and lands elsewhere.
    ui.label(
        egui::RichText::new(tr("props-sticker-position-hint"))
            .small()
            .weak(),
    );
    let mut moved = false;
    egui::Grid::new("clip_sticker_pos_grid")
        .num_columns(2)
        .spacing([space::S, space::S])
        .show(ui, |ui| {
            ui.label(tr("props-sticker-x"));
            if ui
                .add(egui::Slider::new(&mut x, -0.5..=1.5).text("x"))
                .changed()
            {
                moved = true;
            }
            ui.end_row();
            ui.label(tr("props-sticker-y"));
            if ui
                .add(egui::Slider::new(&mut y, -0.5..=1.5).text("y"))
                .changed()
            {
                moved = true;
            }
            ui.end_row();
        });
    if moved {
        set_overlay(
            clip,
            state,
            Some(caprust_core::clip::OverlayPlacement {
                scale,
                x,
                y,
                aspect: place.aspect,
                rotation: place.rotation,
                animation: place.animation.clone(),
                full_frame: false,
            }),
        );
    }

    // Animation. None is "static", which is what every clip that had no
    // `animation` field means.
    let anims = [
        None,
        Some("pop"),
        Some("fade_in"),
        Some("fade_out"),
        Some("bounce"),
        Some("swing"),
        Some("spin"),
        Some("drift"),
        Some("float"),
        Some("pulse"),
    ];
    egui::ComboBox::from_label(tr("props-sticker-animation"))
        .selected_text(
            place
                .animation
                .as_deref()
                .map(sticker_anim_name)
                .unwrap_or_else(|| tr("props-sticker-none")),
        )
        .show_ui(ui, |ui| {
            for a in anims {
                let label = a
                    .map(sticker_anim_name)
                    .unwrap_or_else(|| tr("props-sticker-none"));
                let want: Option<String> = a.map(str::to_string);
                if ui
                    .selectable_label(place.animation == want, label)
                    .clicked()
                {
                    set_overlay(
                        clip,
                        state,
                        Some(caprust_core::clip::OverlayPlacement {
                            scale,
                            x,
                            y,
                            aspect: place.aspect,
                            rotation: place.rotation,
                            animation: want,
                            full_frame: false,
                        }),
                    );
                }
            }
        });
}

/// UI label for an overlay anchor. `None` means the placement is a
/// custom drag/value that does not match any named preset.
fn overlay_anchor_name(anchor: Option<caprust_core::clip::OverlayAnchor>) -> String {
    use caprust_core::clip::OverlayAnchor as A;
    match anchor {
        None => tr("props-overlay-anchor-custom").to_string(),
        Some(A::Centre) => tr("props-overlay-anchor-centre").to_string(),
        Some(A::Left) => tr("props-overlay-anchor-left").to_string(),
        Some(A::Right) => tr("props-overlay-anchor-right").to_string(),
        Some(A::Top) => tr("props-overlay-anchor-top").to_string(),
        Some(A::Bottom) => tr("props-overlay-anchor-bottom").to_string(),
        Some(A::TopLeft) => tr("props-overlay-anchor-top-left").to_string(),
        Some(A::TopRight) => tr("props-overlay-anchor-top-right").to_string(),
        Some(A::BottomLeft) => tr("props-overlay-anchor-bottom-left").to_string(),
        Some(A::BottomRight) => tr("props-overlay-anchor-bottom-right").to_string(),
    }
}

/// The animations the render path knows. Anything else is stored but
/// emits nothing, so the list here is the contract with
/// `sticker_animation_fragment`.
fn sticker_anim_name(id: &str) -> String {
    match id {
        "pop" => tr("props-sticker-anim-pop").to_string(),
        "bounce" => tr("props-sticker-anim-bounce").to_string(),
        "spin" => tr("props-sticker-anim-spin").to_string(),
        "drift" => tr("props-sticker-anim-drift").to_string(),
        "float" => tr("props-sticker-anim-float").to_string(),
        "pulse" => tr("props-sticker-anim-pulse").to_string(),
        "fade_in" => tr("props-sticker-anim-fade-in").to_string(),
        "fade_out" => tr("props-sticker-anim-fade-out").to_string(),
        "swing" => tr("props-sticker-anim-swing").to_string(),
        other => other.to_string(),
    }
}

fn set_overlay(
    _clip: &Clip,
    state: &mut PropertiesState,
    v: Option<caprust_core::clip::OverlayPlacement>,
) {
    state.pending.push(PendingEdit::Overlay(v));
}
