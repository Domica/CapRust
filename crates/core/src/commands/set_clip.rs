//! Generic command to edit any subset of clip fields.

use crate::clip::{ChromaKeySpec, Clip, ColorGrade};
use crate::commands::Command;
use crate::project::ProjectState;
use anyhow::Result;
use uuid::Uuid;

pub struct SetClipCommand {
    pub clip_id: Uuid,
    pub start_time_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub speed: Option<f32>,
    pub reversed: Option<bool>,
    pub flip_h: Option<bool>,
    pub flip_v: Option<bool>,
    pub volume_db: Option<f32>,
    pub track_index: Option<usize>,
    pub name: Option<Option<String>>,
    /// Only meaningful on TextOverlay clips: sets the drawtext style id.
    /// No-op on other clip kinds.
    pub text_style: Option<String>,
    /// Only meaningful on TextOverlay clips: replaces the text content.
    /// No-op on other clip kinds.
    pub text_content: Option<String>,
    /// Only meaningful on Captions clips: replaces the visual style.
    /// No-op on other clip kinds.
    pub caption_style: Option<crate::clip::CaptionStyle>,
    /// Only meaningful on TextOverlay clips: replaces the motion
    /// transform. No-op on other clip kinds.
    pub text_motion: Option<crate::clip::TextMotion>,
    /// Overlay placement for a sticker. `Some(None)` clears it and puts
    /// the clip back to filling the frame.
    pub overlay: Option<Option<crate::clip::OverlayPlacement>>,
    /// Keyframed movement over the clip's own time. `Some(vec)` replaces
    /// the trajectory, an empty vector meaning "no trajectory".
    pub trajectory: Option<Vec<crate::clip::MotionKeyframe>>,
    /// Generic keyframe tracks per property (scale, rotation, opacity,
    /// effect amount, etc.). `Some(vec)` replaces the tracks, an empty
    /// vector meaning "no keyframe tracks".
    pub keyframe_tracks: Option<Vec<crate::clip::KeyframeTrack>>,
    /// Only meaningful on TextOverlay clips: Some(Some(x)) sets the
    /// effect, Some(None) clears it, None leaves untouched.
    pub text_effect: Option<Option<crate::clip::TextEffect>>,
    pub fade_in_ms: Option<u64>,
    pub fade_out_ms: Option<u64>,
    pub audio_normalize: Option<bool>,
    pub audio_denoise: Option<bool>,
    pub audio_voice_boost: Option<bool>,
    pub audio_telephone: Option<bool>,
    pub audio_bass: Option<bool>,
    pub audio_echo: Option<bool>,
    pub audio_chipmunk: Option<bool>,
    /// Broad 3-band EQ shape. `None` (the outer Option) leaves the
    /// current setting untouched; `Some(AudioEqPreset::None)` clears it.
    pub audio_eq: Option<crate::clip::AudioEqPreset>,
    pub volume_keyframes: Option<Vec<crate::clip::VolumeKeyframe>>,
    pub duck_against: Option<Option<Uuid>>,
    pub duck_reduction_db: Option<f32>,
    /// Some(Some(x)) = ramp from `speed` to `x`.
    /// Some(None) = clear ramp, use static `speed`.
    pub speed_end: Option<Option<f32>>,
    pub speed_ease: Option<crate::clip::EaseCurve>,
    pub speed_range: Option<crate::clip::SpeedRampRange>,
    /// Some(v) = replace the auto-reframe keypoints with `v` (empty
    /// Vec clears them). None = leave untouched.
    pub auto_reframe: Option<Vec<crate::clip::ReframeKeypoint>>,
    /// Some(Some(p)) = set the mask path. Some(None) = clear it.
    /// None = leave untouched.
    pub bg_removal: Option<Option<String>>,
    /// Some(Some(p)) = set the inpainted video path for object removal.
    /// Some(None) = clear it. None = leave untouched.
    pub object_removal_video: Option<Option<String>>,
    /// Some(Some(p)) = set the GFPGAN-restored video path.
    /// Some(None) = clear it. None = leave untouched.
    pub face_restore_video: Option<Option<String>>,
    /// Some(v) = enable/disable object removal for this clip.
    /// None = leave untouched.
    pub object_removal_enabled: Option<bool>,
    /// Some(Some(p)) = set the stab transforms path. Some(None) =
    /// clear it. None = leave untouched.
    pub stab_trf: Option<Option<String>>,
    pub chroma_key: Option<Option<ChromaKeySpec>>,
    /// Some(v) = replace the in-transition easing. None = leave
    /// untouched. Easing is rendered as a timestamp warp inside the
    /// transition window, so it applies to `fade` and every xfade
    /// preset. `EaseCurve::Linear` keeps the old filtergraph.
    pub transition_in_easing: Option<crate::clip::EaseCurve>,
    /// Same as `transition_in_easing`, for the out transition.
    pub transition_out_easing: Option<crate::clip::EaseCurve>,
    /// Some(v) = replace the shared transition duration in ms.
    pub transition_duration_ms: Option<u64>,
    /// Some(Some(x)) = set the LUT reference. Some(None) = clear it.
    /// None = leave untouched.
    pub lut: Option<Option<String>>,
    /// Some(v) = per-clip waveform layout override. None = leave
    /// untouched.
    pub split_display: Option<Option<bool>>,
    /// Some(v) = blend mode override. None = leave untouched.
    pub blend_mode: Option<Option<String>>,
    /// Some(v) = color grade override. None = leave untouched.
    pub color_grade: Option<Option<ColorGrade>>,
    /// Some(v) = anonymize mask override. None = leave untouched.
    pub anon_mask: Option<Option<String>>,
    before: Option<Clip>,
}

impl SetClipCommand {
    pub fn new(clip_id: Uuid) -> Self {
        Self {
            clip_id,
            start_time_ms: None,
            duration_ms: None,
            speed: None,
            reversed: None,
            flip_h: None,
            flip_v: None,
            volume_db: None,
            track_index: None,
            name: None,
            text_style: None,
            text_content: None,
            caption_style: None,
            text_motion: None,
            overlay: None,
            trajectory: None,
            keyframe_tracks: None,
            text_effect: None,
            fade_in_ms: None,
            fade_out_ms: None,
            audio_normalize: None,
            audio_denoise: None,
            audio_voice_boost: None,
            audio_telephone: None,
            audio_bass: None,
            audio_echo: None,
            audio_chipmunk: None,
            audio_eq: None,
            volume_keyframes: None,
            duck_against: None,
            duck_reduction_db: None,
            speed_end: None,
            speed_ease: None,
            speed_range: None,
            auto_reframe: None,
            bg_removal: None,
            object_removal_video: None,
            face_restore_video: None,
            object_removal_enabled: None,
            stab_trf: None,
            chroma_key: None,
            transition_in_easing: None,
            transition_out_easing: None,
            transition_duration_ms: None,
            lut: None,
            split_display: None,
            blend_mode: None,
            color_grade: None,
            anon_mask: None,
            before: None,
        }
    }

    pub fn speed(mut self, v: f32) -> Self {
        self.speed = Some(v);
        self
    }
    pub fn reversed(mut self, v: bool) -> Self {
        self.reversed = Some(v);
        self
    }
    pub fn flip_h(mut self, v: bool) -> Self {
        self.flip_h = Some(v);
        self
    }
    pub fn flip_v(mut self, v: bool) -> Self {
        self.flip_v = Some(v);
        self
    }
    pub fn volume_db(mut self, v: f32) -> Self {
        self.volume_db = Some(v);
        self
    }
    pub fn start_time_ms(mut self, v: u64) -> Self {
        self.start_time_ms = Some(v);
        self
    }
    pub fn duration_ms(mut self, v: u64) -> Self {
        self.duration_ms = Some(v);
        self
    }
    pub fn track_index(mut self, v: usize) -> Self {
        self.track_index = Some(v);
        self
    }
    /// Set the clip name. Pass `None` to clear it back to file-derived.
    pub fn name(mut self, v: Option<String>) -> Self {
        self.name = Some(v);
        self
    }
    /// Set the TextOverlay drawtext style. No-op on other clip kinds.
    pub fn text_style(mut self, v: impl Into<String>) -> Self {
        self.text_style = Some(v.into());
        self
    }
    /// Replace the Captions visual style. No-op on other kinds.
    pub fn caption_style(mut self, v: crate::clip::CaptionStyle) -> Self {
        self.caption_style = Some(v);
        self
    }
    /// Replace the TextOverlay text content. No-op on other kinds.
    pub fn text_content(mut self, v: impl Into<String>) -> Self {
        self.text_content = Some(v.into());
        self
    }
    /// Replace the TextOverlay OR Captions motion transform. No-op on other kinds.
    pub fn overlay(mut self, v: Option<crate::clip::OverlayPlacement>) -> Self {
        self.overlay = Some(v);
        self
    }
    /// Replace the clip's keyframed movement. An empty vector means "no
    /// trajectory".
    pub fn trajectory(mut self, v: Vec<crate::clip::MotionKeyframe>) -> Self {
        self.trajectory = Some(v);
        self
    }
    /// Replace the clip's generic keyframe tracks (scale, rotation,
    /// opacity, effect amount, etc.). An empty vector means "no keyframe tracks".
    pub fn keyframe_tracks(mut self, v: Vec<crate::clip::KeyframeTrack>) -> Self {
        self.keyframe_tracks = Some(v);
        self
    }

    pub fn text_motion(mut self, v: crate::clip::TextMotion) -> Self {
        self.text_motion = Some(v);
        self
    }
    /// Set or clear the TextOverlay OR Captions procedural effect.
    /// No-op on other kinds. Pass None to remove an effect.
    pub fn text_effect(mut self, v: Option<crate::clip::TextEffect>) -> Self {
        self.text_effect = Some(v);
        self
    }
    /// Replace the in-transition easing. Applies to `fade` and all
    /// xfade transitions through the render-side timestamp warp.
    pub fn transition_in_easing(mut self, v: crate::clip::EaseCurve) -> Self {
        self.transition_in_easing = Some(v);
        self
    }
    /// Replace the out-transition easing. Applies to `fade` and all
    /// xfade transitions through the render-side timestamp warp.
    pub fn transition_out_easing(mut self, v: crate::clip::EaseCurve) -> Self {
        self.transition_out_easing = Some(v);
        self
    }
    /// Replace the shared transition duration (ms).
    pub fn transition_duration_ms(mut self, v: u64) -> Self {
        self.transition_duration_ms = Some(v);
        self
    }
    pub fn fade_in_ms(mut self, v: u64) -> Self {
        self.fade_in_ms = Some(v);
        self
    }
    pub fn fade_out_ms(mut self, v: u64) -> Self {
        self.fade_out_ms = Some(v);
        self
    }
    pub fn audio_normalize(mut self, v: bool) -> Self {
        self.audio_normalize = Some(v);
        self
    }
    pub fn audio_denoise(mut self, v: bool) -> Self {
        self.audio_denoise = Some(v);
        self
    }
    pub fn audio_voice_boost(mut self, v: bool) -> Self {
        self.audio_voice_boost = Some(v);
        self
    }
    pub fn audio_telephone(mut self, v: bool) -> Self {
        self.audio_telephone = Some(v);
        self
    }
    pub fn audio_bass(mut self, v: bool) -> Self {
        self.audio_bass = Some(v);
        self
    }
    pub fn audio_echo(mut self, v: bool) -> Self {
        self.audio_echo = Some(v);
        self
    }
    pub fn audio_chipmunk(mut self, v: bool) -> Self {
        self.audio_chipmunk = Some(v);
        self
    }
    /// Replace the clip's broad 3-band EQ preset. Use
    /// `AudioEqPreset::None` to disable EQ without removing the clip.
    pub fn audio_eq(mut self, v: crate::clip::AudioEqPreset) -> Self {
        self.audio_eq = Some(v);
        self
    }
    /// Replace the whole automation curve. Pass an empty Vec to fall
    /// back to the static `volume_db`.
    pub fn volume_keyframes(mut self, v: Vec<crate::clip::VolumeKeyframe>) -> Self {
        self.volume_keyframes = Some(v);
        self
    }
    /// Set or clear the sidechain control clip. `None` disables
    /// ducking on this clip.
    pub fn duck_against(mut self, v: Option<Uuid>) -> Self {
        self.duck_against = Some(v);
        self
    }
    /// Set the target ducking reduction in dB (negative value).
    pub fn duck_reduction_db(mut self, v: f32) -> Self {
        self.duck_reduction_db = Some(v);
        self
    }
    /// Enable or disable the speed ramp end. Pass `Some(x)` for a
    /// ramp, `None` for static speed.
    pub fn speed_end(mut self, v: Option<f32>) -> Self {
        self.speed_end = Some(v);
        self
    }
    pub fn speed_ease(mut self, v: crate::clip::EaseCurve) -> Self {
        self.speed_ease = Some(v);
        self
    }

    /// Replace the auto-reframe keypoints. Empty Vec = clear.
    pub fn auto_reframe(mut self, v: Vec<crate::clip::ReframeKeypoint>) -> Self {
        self.auto_reframe = Some(v);
        self
    }

    /// Set or clear the background-removal mask path.
    pub fn bg_removal(mut self, v: Option<String>) -> Self {
        self.bg_removal = Some(v);
        self
    }
    /// Set or clear the inpainted video path for object removal.
    pub fn object_removal_video(mut self, v: Option<String>) -> Self {
        self.object_removal_video = Some(v);
        self
    }
    /// Set or clear the GFPGAN-restored video path.
    pub fn face_restore_video(mut self, v: Option<String>) -> Self {
        self.face_restore_video = Some(v);
        self
    }
    /// Enable or disable object removal for this clip.
    pub fn object_removal_enabled(mut self, v: bool) -> Self {
        self.object_removal_enabled = Some(v);
        self
    }
    /// Set or clear the stabilization transforms path.
    pub fn stab_trf(mut self, v: Option<String>) -> Self {
        self.stab_trf = Some(v);
        self
    }
    pub fn chroma_key(mut self, v: Option<ChromaKeySpec>) -> Self {
        self.chroma_key = Some(v);
        self
    }
    pub fn speed_range(mut self, v: crate::clip::SpeedRampRange) -> Self {
        self.speed_range = Some(v);
        self
    }
    /// Set or clear the LUT reference.
    pub fn lut(mut self, v: Option<String>) -> Self {
        self.lut = Some(v);
        self
    }
    /// Set or clear the per-clip waveform layout override.
    pub fn split_display(mut self, v: Option<bool>) -> Self {
        self.split_display = Some(v);
        self
    }
    /// Set or clear the blend mode.
    pub fn blend_mode(mut self, v: Option<String>) -> Self {
        self.blend_mode = Some(v);
        self
    }
    /// Set or clear the color grade.
    pub fn color_grade(mut self, v: Option<ColorGrade>) -> Self {
        self.color_grade = Some(v);
        self
    }
    /// Set or clear the anonymize mask path.
    pub fn anon_mask(mut self, v: Option<String>) -> Self {
        self.anon_mask = Some(v);
        self
    }
}

impl Command for SetClipCommand {
    fn execute(&mut self, state: &mut ProjectState) -> Result<()> {
        let Some(c) = state.clips.iter_mut().find(|c| c.id == self.clip_id) else {
            return Ok(());
        };
        self.before = Some(c.clone());
        if let Some(v) = self.start_time_ms {
            c.start_time_ms = v;
        }
        if let Some(v) = self.duration_ms {
            c.duration_ms = v;
        }
        if let Some(v) = self.speed {
            c.speed = v;
        }
        if let Some(v) = self.reversed {
            c.reversed = v;
        }
        if let Some(v) = self.flip_h {
            c.flip_h = v;
        }
        if let Some(v) = self.flip_v {
            c.flip_v = v;
        }
        if let Some(v) = self.volume_db {
            c.volume_db = v;
        }
        if let Some(v) = self.track_index {
            c.track_index = v;
        }
        if let Some(v) = self.name.clone() {
            c.name = v;
        }
        if let Some(v) = self.text_style.clone() {
            if let crate::clip::ClipType::TextOverlay { style, .. } = &mut c.clip_type {
                *style = v;
            }
        }
        if let Some(v) = self.caption_style {
            if let crate::clip::ClipType::Captions { style, .. } = &mut c.clip_type {
                *style = v;
            }
        }
        if let Some(v) = self.text_content.clone() {
            if let crate::clip::ClipType::TextOverlay { content, .. } = &mut c.clip_type {
                *content = v;
            }
        }
        if let Some(v) = self.overlay.take() {
            c.overlay = v;
        }
        if let Some(v) = self.trajectory.take() {
            c.trajectory = v;
        }
        if let Some(v) = self.keyframe_tracks.take() {
            c.keyframe_tracks = v;
        }
        if let Some(v) = self.text_motion {
            match &mut c.clip_type {
                crate::clip::ClipType::TextOverlay { motion, .. } => *motion = v,
                crate::clip::ClipType::Captions { motion, .. } => *motion = v,
                _ => {}
            }
        }
        if let Some(v) = self.text_effect {
            match &mut c.clip_type {
                crate::clip::ClipType::TextOverlay { effect, .. } => *effect = v,
                crate::clip::ClipType::Captions { effect, .. } => *effect = v,
                _ => {}
            }
        }
        if let Some(v) = self.fade_in_ms {
            c.fade_in_ms = v;
        }
        if let Some(v) = self.fade_out_ms {
            c.fade_out_ms = v;
        }
        if let Some(v) = self.audio_normalize {
            c.audio_normalize = v;
        }
        if let Some(v) = self.audio_denoise {
            c.audio_denoise = v;
        }
        if let Some(v) = self.audio_voice_boost {
            c.audio_voice_boost = v;
        }
        if let Some(v) = self.audio_telephone {
            c.audio_telephone = v;
        }
        if let Some(v) = self.audio_bass {
            c.audio_bass = v;
        }
        if let Some(v) = self.audio_echo {
            c.audio_echo = v;
        }
        if let Some(v) = self.audio_chipmunk {
            c.audio_chipmunk = v;
        }
        if let Some(v) = self.audio_eq {
            c.audio_eq = v;
        }
        if let Some(v) = self.volume_keyframes.clone() {
            c.volume_keyframes = v;
        }
        if let Some(v) = self.duck_against {
            c.duck_against = v;
        }
        if let Some(v) = self.duck_reduction_db {
            c.duck_reduction_db = v.clamp(-60.0, 0.0);
        }
        if let Some(v) = self.speed_end {
            c.speed_end = v;
        }
        if let Some(v) = self.speed_ease {
            c.speed_ease = v;
        }
        if let Some(v) = self.speed_range {
            c.speed_range = v;
        }
        if let Some(v) = self.auto_reframe.clone() {
            c.auto_reframe = v;
        }
        if let Some(v) = self.bg_removal.clone() {
            c.bg_removal = v;
        }
        if let Some(v) = self.object_removal_video.clone() {
            c.object_removal_video = v;
        }
        if let Some(v) = self.face_restore_video.clone() {
            c.face_restore_video = v;
        }
        if let Some(v) = self.object_removal_enabled {
            c.object_removal_enabled = v;
        }
        if let Some(v) = self.stab_trf.clone() {
            c.stab_trf = v;
        }
        // The transforms file reflects the clip's source window. Any
        // edit that moves that window invalidates it, so the graph
        // never applies stale stabilization. (The command that writes
        // stab_trf itself touches none of these fields.)
        if self.duration_ms.is_some()
            || self.speed.is_some()
            || self.speed_end.is_some()
            || self.speed_range.is_some()
            || self.reversed.is_some()
        {
            c.stab_trf = None;
            // The restored video covers the old source window; it
            // cannot be reused after a trim or speed change.
            c.face_restore_video = None;
        }
        if let Some(v) = self.chroma_key {
            c.chroma_key = v;
        }
        if let Some(v) = self.transition_in_easing {
            c.transition_in_easing = v;
        }
        if let Some(v) = self.transition_out_easing {
            c.transition_out_easing = v;
        }
        if let Some(v) = self.transition_duration_ms {
            c.transition_duration_ms = v;
        }
        if let Some(v) = self.lut.clone() {
            c.lut = v;
        }
        if let Some(v) = self.split_display {
            c.split_display = v;
        }
        if let Some(v) = self.blend_mode.clone() {
            c.blend_mode = v;
        }
        if let Some(v) = self.color_grade {
            c.color_grade = v;
        }
        if let Some(v) = self.anon_mask.clone() {
            c.anon_mask = v;
        }
        Ok(())
    }

    fn undo(&mut self, state: &mut ProjectState) -> Result<()> {
        if let Some(orig) = self.before.take() {
            if let Some(c) = state.clips.iter_mut().find(|c| c.id == self.clip_id) {
                *c = orig;
            }
        }
        Ok(())
    }

    fn description(&self) -> String {
        format!("Edit clip {}", self.clip_id)
    }
}

#[cfg(test)]
mod text_motion_cmd_tests {
    use super::*;
    use crate::clip::{Clip, ClipType, TextEffect, TextEffectKind, TextMotion};
    use crate::commands::UndoStack;
    use crate::project::ProjectState;

    fn project_with_text() -> (ProjectState, Uuid) {
        let mut p = ProjectState::default();
        let c = Clip::new_text("hi", 0, 0, 1000, false);
        let id = c.id;
        p.clips.push(c);
        (p, id)
    }

    fn motion_of(p: &ProjectState, id: Uuid) -> TextMotion {
        let c = p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip not found in project");
        match &c.clip_type {
            ClipType::TextOverlay { motion, .. } => *motion,
            _ => panic!("not a TextOverlay"),
        }
    }

    fn effect_of(p: &ProjectState, id: Uuid) -> Option<TextEffect> {
        let c = p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip not found in project");
        match &c.clip_type {
            ClipType::TextOverlay { effect, .. } => *effect,
            _ => panic!("not a TextOverlay"),
        }
    }

    #[test]
    fn transition_easing_set_and_undo() {
        use crate::clip::{Clip, EaseCurve};
        let mut p = ProjectState::default();
        let clip = Clip::new_video("a.mp4", 0, 0, 1000);
        let id = clip.id;
        p.add_clip(clip);

        // Before: Linear (default).
        let before = p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip exists after add_clip")
            .clone();
        assert_eq!(before.transition_in_easing, EaseCurve::Linear);
        assert_eq!(before.transition_out_easing, EaseCurve::Linear);

        let mut stack = crate::commands::UndoStack::default();
        let cmd = SetClipCommand::new(id)
            .transition_in_easing(EaseCurve::EaseIn)
            .transition_out_easing(EaseCurve::EaseInOut);
        stack
            .execute(Box::new(cmd), &mut p)
            .expect("execute SetClipCommand");

        let after = p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip exists after execute");
        assert_eq!(after.transition_in_easing, EaseCurve::EaseIn);
        assert_eq!(after.transition_out_easing, EaseCurve::EaseInOut);

        stack.undo(&mut p).expect("undo SetClipCommand");
        let back = p.clips.iter().find(|c| c.id == id).expect("test unwrap");
        assert_eq!(back.transition_in_easing, EaseCurve::Linear);
        assert_eq!(back.transition_out_easing, EaseCurve::Linear);
    }

    #[test]
    fn transition_duration_set_and_undo() {
        use crate::clip::Clip;
        let mut p = ProjectState::default();
        let clip = Clip::new_video("a.mp4", 0, 0, 1000);
        let id = clip.id;
        p.add_clip(clip);

        let before = p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip exists")
            .transition_duration_ms;
        assert_eq!(before, 500, "default is 500 ms");

        let mut stack = crate::commands::UndoStack::default();
        stack
            .execute(
                Box::new(SetClipCommand::new(id).transition_duration_ms(1500)),
                &mut p,
            )
            .expect("test unwrap");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .transition_duration_ms,
            1500
        );

        stack.undo(&mut p).expect("undo SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .transition_duration_ms,
            500
        );
    }

    #[test]
    fn transition_easing_builders_are_noop_when_unset() {
        use crate::clip::{Clip, EaseCurve};
        let mut p = ProjectState::default();
        let mut clip = Clip::new_video("a.mp4", 0, 0, 1000);
        clip.transition_in_easing = EaseCurve::EaseIn;
        clip.transition_out_easing = EaseCurve::EaseOut;
        let id = clip.id;
        p.add_clip(clip);

        // Command with no builders set touches nothing.
        let mut stack = crate::commands::UndoStack::default();
        stack
            .execute(Box::new(SetClipCommand::new(id)), &mut p)
            .expect("execute SetClipCommand");

        let after = p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip exists after execute");
        assert_eq!(after.transition_in_easing, EaseCurve::EaseIn);
        assert_eq!(after.transition_out_easing, EaseCurve::EaseOut);
    }

    #[test]
    fn text_motion_set_and_undo() {
        let (mut p, id) = project_with_text();
        let mut stack = UndoStack::default();
        let before = motion_of(&p, id);

        let new_motion = TextMotion {
            x: 0.3,
            y: -0.2,
            rotation: 0.0,
            scale: 1.5,
        };
        let cmd = SetClipCommand::new(id).text_motion(new_motion);
        stack
            .execute(Box::new(cmd), &mut p)
            .expect("execute SetClipCommand");
        assert_eq!(motion_of(&p, id), new_motion);

        stack.undo(&mut p).expect("undo SetClipCommand");
        assert_eq!(motion_of(&p, id), before);
    }

    #[test]
    fn text_effect_set_and_clear_roundtrip() {
        let (mut p, id) = project_with_text();
        let mut stack = UndoStack::default();

        let e = TextEffect {
            kind: TextEffectKind::Pulse,
            period: 0.8,
            amount: 0.5,
        };
        stack
            .execute(
                Box::new(SetClipCommand::new(id).text_effect(Some(e))),
                &mut p,
            )
            .expect("execute SetClipCommand");
        assert_eq!(effect_of(&p, id), Some(e));

        stack
            .execute(Box::new(SetClipCommand::new(id).text_effect(None)), &mut p)
            .expect("execute SetClipCommand");
        assert_eq!(effect_of(&p, id), None);

        stack.undo(&mut p).expect("undo SetClipCommand");
        assert_eq!(effect_of(&p, id), Some(e));
    }

    #[test]
    fn text_motion_noop_on_video_clip() {
        let mut p = ProjectState::default();
        let c = Clip::new_video("x.mp4", 0, 0, 1000);
        let id = c.id;
        p.clips.push(c);
        let mut stack = UndoStack::default();

        let before = p.clips[0].clone();
        let cmd = SetClipCommand::new(id).text_motion(TextMotion {
            x: 0.5,
            y: 0.5,
            rotation: 0.0,
            scale: 2.0,
        });
        stack
            .execute(Box::new(cmd), &mut p)
            .expect("execute SetClipCommand");
        assert_eq!(p.clips[0].clip_type, before.clip_type);
    }
}

#[cfg(test)]
mod chroma_key_cmd_tests {
    use super::*;
    use crate::clip::{ChromaKeySpec, Clip};
    use crate::commands::UndoStack;
    use crate::project::ProjectState;

    #[test]
    fn set_clear_undo() {
        let mut p = ProjectState::default();
        let clip = Clip::new_video("a.mp4", 0, 0, 1000);
        let id = clip.id;
        p.add_clip(clip);
        let spec = ChromaKeySpec::default();
        let mut stack = UndoStack::default();
        stack
            .execute(
                Box::new(SetClipCommand::new(id).chroma_key(Some(spec))),
                &mut p,
            )
            .expect("execute SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .chroma_key,
            Some(spec)
        );
        stack
            .execute(Box::new(SetClipCommand::new(id).chroma_key(None)), &mut p)
            .expect("execute SetClipCommand");
        assert!(p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("clip exists")
            .chroma_key
            .is_none());
        stack.undo(&mut p).expect("undo SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .chroma_key,
            Some(spec)
        );
    }

    #[test]
    fn unset_is_noop() {
        let mut p = ProjectState::default();
        let mut clip = Clip::new_video("a.mp4", 0, 0, 1000);
        let spec = ChromaKeySpec::default();
        clip.chroma_key = Some(spec);
        let id = clip.id;
        p.add_clip(clip);
        let mut stack = UndoStack::default();
        stack
            .execute(Box::new(SetClipCommand::new(id)), &mut p)
            .expect("execute SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .chroma_key,
            Some(spec)
        );
    }
}

#[cfg(test)]
mod stab_trf_cmd_tests {
    use super::*;
    use crate::clip::Clip;
    use crate::commands::UndoStack;
    use crate::project::ProjectState;

    #[test]
    fn set_clear_undo() {
        let mut p = ProjectState::default();
        let clip = Clip::new_video("a.mp4", 0, 0, 1000);
        let id = clip.id;
        p.add_clip(clip);
        let mut stack = UndoStack::default();
        let rel = "cache/stab/x.trf".to_string();
        stack
            .execute(
                Box::new(SetClipCommand::new(id).stab_trf(Some(rel.clone()))),
                &mut p,
            )
            .expect("test unwrap");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("test unwrap")
                .stab_trf,
            Some(rel)
        );
        stack
            .execute(Box::new(SetClipCommand::new(id).stab_trf(None)), &mut p)
            .expect("test unwrap");
        assert!(p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("test unwrap")
            .stab_trf
            .is_none());
        stack.undo(&mut p).expect("undo SetClipCommand");
        assert!(p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("test unwrap")
            .stab_trf
            .is_some());
    }

    #[test]
    fn trim_and_speed_invalidate_but_timeline_move_does_not() {
        let mut p = ProjectState::default();
        let mut clip = Clip::new_video("a.mp4", 0, 0, 1000);
        clip.stab_trf = Some("cache/stab/x.trf".into());
        let id = clip.id;
        p.add_clip(clip);
        let mut stack = UndoStack::default();
        // Timeline move: source window unchanged, transforms stay.
        stack
            .execute(Box::new(SetClipCommand::new(id).start_time_ms(500)), &mut p)
            .expect("test unwrap");
        assert!(p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("test unwrap")
            .stab_trf
            .is_some());
        // Trim: source window moved, transforms are stale.
        stack
            .execute(Box::new(SetClipCommand::new(id).duration_ms(800)), &mut p)
            .expect("test unwrap");
        assert!(p
            .clips
            .iter()
            .find(|c| c.id == id)
            .expect("test unwrap")
            .stab_trf
            .is_none());
    }
}

#[cfg(test)]
mod audio_eq_cmd_tests {
    use super::*;
    use crate::clip::{AudioEqPreset, Clip};
    use crate::commands::UndoStack;
    use crate::project::ProjectState;

    #[test]
    fn audio_eq_set_clear_and_undo() {
        let mut p = ProjectState::default();
        let clip = Clip::new_video("a.mp4", 0, 0, 1000);
        let id = clip.id;
        p.add_clip(clip);
        let mut stack = UndoStack::default();

        stack
            .execute(
                Box::new(SetClipCommand::new(id).audio_eq(AudioEqPreset::Voice)),
                &mut p,
            )
            .expect("execute SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .audio_eq,
            AudioEqPreset::Voice
        );

        stack
            .execute(
                Box::new(SetClipCommand::new(id).audio_eq(AudioEqPreset::None)),
                &mut p,
            )
            .expect("execute SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .audio_eq,
            AudioEqPreset::None
        );

        stack.undo(&mut p).expect("undo SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .audio_eq,
            AudioEqPreset::Voice
        );
    }

    #[test]
    fn audio_eq_unset_is_noop() {
        let mut p = ProjectState::default();
        let mut clip = Clip::new_video("a.mp4", 0, 0, 1000);
        clip.audio_eq = AudioEqPreset::Music;
        let id = clip.id;
        p.add_clip(clip);
        let mut stack = UndoStack::default();

        stack
            .execute(Box::new(SetClipCommand::new(id)), &mut p)
            .expect("execute SetClipCommand");
        assert_eq!(
            p.clips
                .iter()
                .find(|c| c.id == id)
                .expect("clip exists")
                .audio_eq,
            AudioEqPreset::Music
        );
    }
}
