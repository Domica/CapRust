//! Theme system: light / dark / custom + accent color.

use caprust_core::TrackKind;
use egui::{Color32, CornerRadius, Stroke, Visuals};
use serde::{Deserialize, Serialize};

pub mod tokens;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Dark,
    Light,
    Custom,
}

impl ThemeMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Custom => "Custom",
        }
    }
    pub fn all() -> [Self; 3] {
        [Self::Dark, Self::Light, Self::Custom]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PlayheadSize {
    /// Line only inside the ruler strip (default).
    #[default]
    Compact,
    /// Line runs from the ruler top down through every lane, ending at
    /// the bottom of the last visible track.
    Full,
}

impl PlayheadSize {
    pub fn label_key(&self) -> &'static str {
        match self {
            Self::Compact => "set-appearance-playhead-size-compact",
            Self::Full => "set-appearance-playhead-size-full",
        }
    }
    pub fn all() -> [Self; 2] {
        [Self::Compact, Self::Full]
    }
}

/// Curated colour starting points for the Appearance tab.
///
/// This is metadata only: `Theme::apply` never reads it, so a preset a
/// user applied last week cannot silently repaint their hand-edited
/// colours today. `apply_to` is the only writer and is called from an
/// explicit button click in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreset {
    #[default]
    Custom,
    Midnight,
    Graphite,
    Violet,
    Light,
}

impl ThemePreset {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Custom => "set-appearance-preset-custom",
            Self::Midnight => "set-appearance-preset-midnight",
            Self::Graphite => "set-appearance-preset-graphite",
            Self::Violet => "set-appearance-preset-violet",
            Self::Light => "set-appearance-preset-light",
        }
    }

    /// Presets offered as buttons. `Custom` is the state after any
    /// hand edit and is shown as a label, not as an action.
    pub fn all() -> [Self; 4] {
        [Self::Midnight, Self::Graphite, Self::Violet, Self::Light]
    }

    /// Apply the palette on an explicit user click.
    ///
    /// Deliberately limited to the surface colours: track colours,
    /// overlap/waveform/playhead colours, clip border and every font
    /// setting stay exactly as the user left them.
    pub fn apply_to(self, theme: &mut Theme) {
        let (mode, accent, panel, window, text) = match self {
            Self::Custom => return,
            Self::Midnight => (
                ThemeMode::Dark,
                [59, 130, 246],
                [18, 18, 20],
                [24, 24, 27],
                [220, 220, 224],
            ),
            Self::Graphite => (
                ThemeMode::Dark,
                [156, 163, 175],
                [26, 27, 30],
                [32, 33, 37],
                [214, 216, 220],
            ),
            Self::Violet => (
                ThemeMode::Dark,
                [139, 92, 246],
                [22, 20, 30],
                [29, 26, 40],
                [224, 220, 235],
            ),
            Self::Light => (
                ThemeMode::Light,
                [37, 99, 235],
                [245, 246, 248],
                [255, 255, 255],
                [36, 39, 44],
            ),
        };
        theme.mode = mode;
        theme.accent = accent;
        theme.custom_panel = panel;
        theme.custom_window = window;
        theme.custom_text = text;
        theme.preset = self;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    pub mode: ThemeMode,
    /// Last preset applied by an explicit click. Metadata only: never
    /// read by `apply`, so hand edits cannot be overwritten later.
    #[serde(default)]
    pub preset: ThemePreset,
    /// Accent color as RGB.
    pub accent: [u8; 3],
    /// Custom mode: panel background, window background, main text color.
    pub custom_panel: [u8; 3],
    pub custom_window: [u8; 3],
    pub custom_text: [u8; 3],
    /// Track header/lane colors, one per track family. Headers use the
    /// raw RGB; lanes use a dimmed variant so clips stay readable. All
    /// four are user-editable in Settings → Theme → Track colors.
    #[serde(default = "default_track_video")]
    pub track_video: [u8; 3],
    #[serde(default = "default_track_audio")]
    pub track_audio: [u8; 3],
    #[serde(default = "default_track_captions")]
    pub track_captions: [u8; 3],
    #[serde(default = "default_track_text")]
    pub track_text: [u8; 3],
    /// Playhead line color. Default is a warm red.
    #[serde(default = "default_playhead_color")]
    pub playhead: [u8; 3],
    /// Playhead line extent.
    #[serde(default)]
    pub playhead_size: PlayheadSize,
    /// Overlap shading RGBA used for xfade overlap regions on the
    /// timeline. Alpha channel is honored. Defaults to a soft purple
    /// wash strong enough to read the overlap at a glance.
    #[serde(default = "default_overlap_shading")]
    pub overlap_shading: [u8; 4],
    /// Waveform strip color drawn behind audio/video clips. RGB only.
    #[serde(default = "default_waveform_color")]
    pub waveform: [u8; 3],
    /// Waveform amplitude color for positive dB (above 0 dB). RGB only.
    #[serde(default = "default_waveform_positive")]
    pub waveform_positive: [u8; 3],
    /// Waveform amplitude color for negative dB (below 0 dB). RGB only.
    #[serde(default = "default_waveform_negative")]
    pub waveform_negative: [u8; 3],
    /// Waveform center line color (0 dB reference). RGB only.
    #[serde(default = "default_waveform_center")]
    pub waveform_center: [u8; 3],
    /// Clip border width in px on the timeline. Default 1.5.
    #[serde(default = "default_clip_border_width")]
    pub clip_border_width: f32,
    /// Optional fixed clip border color. None = automatic per-track
    /// pastel (see `clip_border_color`). Some(rgb) paints every clip
    /// border in that color instead.
    #[serde(default)]
    pub clip_border_override: Option<[u8; 3]>,
    /// Global UI scale. Multiplies egui's pixels-per-point, which
    /// scales text, buttons, panels, and the window chrome in one
    /// knob. 1.0 is the default look.
    #[serde(default = "default_font_scale")]
    pub font_scale: f32,
    /// Which font family the UI renders in. EguiDefault uses egui's
    /// bundled Proportional font (Ubuntu-Light). The others load a
    /// system TTF at startup; a missing file falls back to
    /// EguiDefault with a warning so the app never fails to open.
    #[serde(default)]
    pub font_family: UiFontFamily,
}

fn default_font_scale() -> f32 {
    1.0
}

/// Font family selector for the whole UI. Values are the enum names
/// (serde snake_case on the wire). The system families are Windows
/// font paths; on other platforms they silently fall back to
/// EguiDefault.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum UiFontFamily {
    #[default]
    EguiDefault,
    SegoeUi,
    Arial,
    Consolas,
}

impl UiFontFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::EguiDefault => "Default",
            Self::SegoeUi => "Segoe UI",
            Self::Arial => "Arial",
            Self::Consolas => "Consolas",
        }
    }

    pub fn all() -> [Self; 4] {
        [
            Self::EguiDefault,
            Self::SegoeUi,
            Self::Arial,
            Self::Consolas,
        ]
    }

    /// Absolute Windows path for the family's regular face. Returns
    /// None for `EguiDefault` and for any family whose file is not on
    /// this machine.
    pub fn system_path(self) -> Option<std::path::PathBuf> {
        let rel = match self {
            Self::EguiDefault => return None,
            Self::SegoeUi => "segoeui.ttf",
            Self::Arial => "arial.ttf",
            Self::Consolas => "consola.ttf",
        };
        let dirs = [std::env::var("WINDIR").unwrap_or_else(|_| "C:/Windows".into())];
        for d in &dirs {
            let p = std::path::PathBuf::from(d).join("Fonts").join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }
}

fn default_playhead_color() -> [u8; 3] {
    [230, 70, 70]
}

fn default_track_video() -> [u8; 3] {
    [128, 170, 232]
}
fn default_overlap_shading() -> [u8; 4] {
    // Soft purple wash; alpha 120 is visible but does not drown the
    // thumbnail below. Tunable in Settings -> Appearance.
    [180, 140, 240, 120]
}
fn default_waveform_color() -> [u8; 3] {
    [120, 200, 255]
}
fn default_waveform_positive() -> [u8; 3] {
    // Bright green for positive amplitude (above 0 dB)
    [80, 220, 100]
}
fn default_waveform_negative() -> [u8; 3] {
    // Warm orange for negative amplitude (below 0 dB)
    [255, 160, 60]
}
fn default_waveform_center() -> [u8; 3] {
    // Subtle white for 0 dB reference line
    [220, 220, 230]
}
fn default_clip_border_width() -> f32 {
    1.5
}
fn default_track_audio() -> [u8; 3] {
    [128, 200, 148]
}
fn default_track_captions() -> [u8; 3] {
    [232, 208, 120]
}
fn default_track_text() -> [u8; 3] {
    [184, 148, 224]
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            preset: ThemePreset::Custom,
            accent: [59, 130, 246], // blue-500
            custom_panel: [18, 18, 20],
            custom_window: [24, 24, 27],
            custom_text: [220, 220, 224],
            track_video: default_track_video(),
            track_audio: default_track_audio(),
            track_captions: default_track_captions(),
            track_text: default_track_text(),
            overlap_shading: default_overlap_shading(),
            waveform: default_waveform_color(),
            waveform_positive: default_waveform_positive(),
            waveform_negative: default_waveform_negative(),
            waveform_center: default_waveform_center(),
            clip_border_width: default_clip_border_width(),
            clip_border_override: None,
            playhead: default_playhead_color(),
            playhead_size: PlayheadSize::default(),
            font_scale: 1.0,
            font_family: UiFontFamily::EguiDefault,
        }
    }
}

impl Theme {
    /// Perceived-luminance-based text color for a filled background.
    /// Bright accents get dark text, dark accents get white text.
    pub fn contrast_on(bg: Color32) -> Color32 {
        let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
        if lum > 140.0 {
            Color32::from_gray(20)
        } else {
            Color32::WHITE
        }
    }

    pub fn accent_color(&self) -> Color32 {
        Color32::from_rgb(self.accent[0], self.accent[1], self.accent[2])
    }

    /// Overlap shading as RGBA; alpha is honored.
    pub fn overlap_shading_color(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(
            self.overlap_shading[0],
            self.overlap_shading[1],
            self.overlap_shading[2],
            self.overlap_shading[3],
        )
    }

    /// Waveform strip color (legacy, used for simple strips).
    pub fn waveform_color(&self) -> Color32 {
        Color32::from_rgb(self.waveform[0], self.waveform[1], self.waveform[2])
    }
    /// Waveform amplitude color for positive dB (above 0 dB).
    pub fn waveform_positive_color(&self) -> Color32 {
        Color32::from_rgb(
            self.waveform_positive[0],
            self.waveform_positive[1],
            self.waveform_positive[2],
        )
    }
    /// Waveform amplitude color for negative dB (below 0 dB).
    pub fn waveform_negative_color(&self) -> Color32 {
        Color32::from_rgb(
            self.waveform_negative[0],
            self.waveform_negative[1],
            self.waveform_negative[2],
        )
    }
    /// Waveform center line color (0 dB reference).
    pub fn waveform_center_color(&self) -> Color32 {
        Color32::from_rgb(
            self.waveform_center[0],
            self.waveform_center[1],
            self.waveform_center[2],
        )
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = match self.mode {
            ThemeMode::Dark | ThemeMode::Custom => Visuals::dark(),
            ThemeMode::Light => Visuals::light(),
        };

        if self.mode == ThemeMode::Custom {
            v.panel_fill = Color32::from_rgb(
                self.custom_panel[0],
                self.custom_panel[1],
                self.custom_panel[2],
            );
            v.window_fill = Color32::from_rgb(
                self.custom_window[0],
                self.custom_window[1],
                self.custom_window[2],
            );
            v.extreme_bg_color = darken(v.panel_fill, 0.6);
            v.override_text_color = Some(Color32::from_rgb(
                self.custom_text[0],
                self.custom_text[1],
                self.custom_text[2],
            ));
        } else if self.mode == ThemeMode::Dark {
            v.panel_fill = Color32::from_rgb(18, 18, 20);
            v.window_fill = Color32::from_rgb(24, 24, 27);
            v.extreme_bg_color = Color32::from_rgb(10, 10, 12);
        }

        let accent = self.accent_color();
        v.selection.bg_fill = accent;
        // egui 0.31 uses selection.stroke.color as the fg color of
        // any selectable widget (selectable_value, selectable_label,
        // etc). Setting Stroke::NONE makes the selected item's text
        // invisible because NONE's color is transparent. Compute a
        // readable text color based on the accent's luminance.
        v.selection.stroke = Stroke::new(1.0_f32, Self::contrast_on(accent));
        v.hyperlink_color = accent;

        let r = CornerRadius::same(6);
        v.window_corner_radius = r;
        v.menu_corner_radius = r;
        v.widgets.noninteractive.corner_radius = r;
        v.widgets.inactive.corner_radius = r;
        v.widgets.hovered.corner_radius = r;
        v.widgets.active.corner_radius = r;

        v.widgets.hovered.bg_fill = accent.gamma_multiply(0.4);
        v.widgets.active.bg_fill = accent.gamma_multiply(0.6);
        // Open menu buttons (egui fills them from widgets.open and
        // keeps the fill while the dropdown is open, hover or not).
        // Same language as toolbar toggles: persistent gray fill +
        // accent stroke in the selected theme's accent color.
        v.widgets.open.weak_bg_fill = Color32::from_gray(45);
        v.widgets.open.bg_stroke = Stroke::new(1.0_f32, accent);
        v.widgets.open.corner_radius = r;

        let border = darken(v.window_fill, 0.85);
        v.window_stroke = Stroke::new(1.0_f32, border);
        // Dialogs get the same elevation tier as every other floating
        // surface. The token supplies the geometry and a theme-agnostic
        // black alpha, so accent / Dark / Light / Custom keep working.
        v.window_shadow = tokens::elev::shadow(tokens::elev::ELEV_3);

        ctx.set_visuals(v);
        tokens::apply_style(ctx);
    }

    /// Raw RGB chosen for a track kind.
    pub fn track_color(&self, kind: TrackKind) -> [u8; 3] {
        match kind {
            TrackKind::Video | TrackKind::Overlay => self.track_video,
            TrackKind::Audio => self.track_audio,
            TrackKind::Captions => self.track_captions,
            TrackKind::Text => self.track_text,
        }
    }

    /// Header background. Uses the raw track color in every mode — the
    /// palette is already pastel enough to stay legible on both dark and
    /// light chrome.
    pub fn track_header_bg(&self, kind: TrackKind) -> Color32 {
        let [r, g, b] = self.track_color(kind);
        Color32::from_rgb(r, g, b)
    }

    /// Ink color for the header's text and icons. Dark on every mode
    /// because the pastel backgrounds are always light.
    pub fn track_header_fg(&self, _kind: TrackKind) -> Color32 {
        Color32::from_rgb(24, 24, 30)
    }

    /// Playhead line color as Color32.
    pub fn playhead_color(&self) -> Color32 {
        Color32::from_rgb(self.playhead[0], self.playhead[1], self.playhead[2])
    }

    /// Border color drawn around every clip on the timeline. Uses the
    /// pastel track color so the border is always a different hue from
    /// the clip's own saturated fill, which is what makes two adjacent
    /// clips distinguishable at a glance. A user-set
    /// `clip_border_override` wins over the automatic color.
    ///
    /// Dark theme: pastel kept bright — reads as a light outline on the
    /// dark clip fill.
    /// Light theme: pastel darkened — reads as a deeper outline so it
    /// still contrasts on a lighter lane.
    pub fn clip_border_color(&self, kind: TrackKind) -> Color32 {
        if let Some([r, g, b]) = self.clip_border_override {
            return Color32::from_rgb(r, g, b);
        }
        let [r, g, b] = self.track_color(kind);
        let base = Color32::from_rgb(r, g, b);
        match self.mode {
            ThemeMode::Light => base.gamma_multiply(0.55),
            ThemeMode::Dark | ThemeMode::Custom => base.gamma_multiply(1.15),
        }
    }

    /// Clip border width in px. Clamped to a sane range so a stray
    /// serialized value cannot make borders invisible or huge.
    pub fn clip_border_width(&self) -> f32 {
        self.clip_border_width.clamp(0.5, 6.0)
    }

    /// Lane background. Pastel tint that respects theme mode: brighter
    /// wash on light chrome, darker wash on dark. Hidden tracks are
    /// dimmed further so the difference between visible/hidden is
    /// obvious without a separate pattern.
    pub fn track_lane_bg(&self, kind: TrackKind, visible: bool) -> Color32 {
        let [r, g, b] = self.track_color(kind);
        let base = match self.mode {
            ThemeMode::Light => 0.78,
            ThemeMode::Dark => 0.16,
            ThemeMode::Custom => 0.16,
        };
        let f = if visible { base } else { base * 0.55 };
        Color32::from_rgb(
            (r as f32 * f) as u8,
            (g as f32 * f) as u8,
            (b as f32 * f) as u8,
        )
    }
}

fn darken(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 * factor) as u8,
        (c.g() as f32 * factor) as u8,
        (c.b() as f32 * factor) as u8,
    )
}

/// Preset accent colors for the picker.
pub const ACCENT_PRESETS: &[(&str, [u8; 3])] = &[
    ("Blue", [59, 130, 246]),
    ("Violet", [139, 92, 246]),
    ("Pink", [236, 72, 153]),
    ("Red", [239, 68, 68]),
    ("Orange", [249, 115, 22]),
    ("Amber", [245, 158, 11]),
    ("Green", [34, 197, 94]),
    ("Teal", [20, 184, 166]),
    ("Cyan", [6, 182, 212]),
];

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn clip_border_defaults_to_auto_pastel() {
        let t = Theme::default();
        assert!(t.clip_border_override.is_none());
        assert!((t.clip_border_width() - 1.5).abs() < 0.001);
        // Automatic color differs per track (pastel of the track color).
        let v = t.clip_border_color(TrackKind::Video);
        let a = t.clip_border_color(TrackKind::Audio);
        assert_ne!((v.r(), v.g(), v.b()), (a.r(), a.g(), a.b()));
    }

    #[test]
    fn clip_border_override_wins_for_every_track() {
        let t = Theme {
            clip_border_override: Some([10, 20, 30]),
            ..Theme::default()
        };
        for kind in [
            TrackKind::Video,
            TrackKind::Audio,
            TrackKind::Captions,
            TrackKind::Text,
        ] {
            let c = t.clip_border_color(kind);
            assert_eq!((c.r(), c.g(), c.b()), (10, 20, 30));
        }
    }

    #[test]
    fn preset_changes_only_surface_colours() {
        let mut t = Theme {
            accent: [1, 2, 3],
            track_video: [9, 9, 9],
            waveform: [8, 8, 8],
            playhead: [7, 7, 7],
            clip_border_width: 3.0,
            font_scale: 1.3,
            font_family: UiFontFamily::Consolas,
            ..Theme::default()
        };
        let (tracks, wave, playhead, border, scale, font) = (
            t.track_video,
            t.waveform,
            t.playhead,
            t.clip_border_width,
            t.font_scale,
            t.font_family,
        );

        ThemePreset::Violet.apply_to(&mut t);
        assert_eq!(t.mode, ThemeMode::Dark);
        assert_eq!(t.accent, [139, 92, 246]);
        assert_eq!(t.custom_panel, [22, 20, 30]);
        assert_eq!(t.preset, ThemePreset::Violet);
        assert_eq!(t.track_video, tracks);
        assert_eq!(t.waveform, wave);
        assert_eq!(t.playhead, playhead);
        assert_eq!(t.clip_border_width, border);
        assert_eq!(t.font_scale, scale);
        assert_eq!(t.font_family, font);
    }

    #[test]
    fn apply_never_reapplies_a_stored_preset() {
        // Metadata only: no apply_to() call, so this must not change the
        // accent that apply() reads.
        let t = Theme {
            preset: ThemePreset::Violet,
            ..Theme::default()
        };
        let ctx = egui::Context::default();
        t.apply(&ctx);
        assert_eq!(
            ctx.style().visuals.selection.bg_fill,
            Color32::from_rgb(59, 130, 246),
            "accent must stay whatever the user has now"
        );
    }

    #[test]
    fn dialog_shadow_uses_elevation_token_in_every_mode() {
        let ctx = egui::Context::default();
        let expected = tokens::elev::shadow(tokens::elev::ELEV_3);
        for mode in ThemeMode::all() {
            Theme {
                mode,
                ..Theme::default()
            }
            .apply(&ctx);
            let got = ctx.style().visuals.window_shadow;
            assert_eq!(got.offset, expected.offset);
            assert_eq!(got.blur, expected.blur);
            assert_eq!(got.spread, expected.spread);
            assert_eq!(got.color, expected.color);
        }
    }

    #[test]
    fn legacy_theme_json_loads_and_applies_new_surfaces() {
        // Only the five fields an old `caprust-theme.json` had. Every
        // later field is serde-defaulted, so adding surface tokens must
        // never make an exported theme unreadable.
        let json = r#"{
            "mode": "Dark",
            "accent": [59, 130, 246],
            "custom_panel": [24, 24, 27],
            "custom_window": [24, 24, 27],
            "custom_text": [230, 230, 230]
        }"#;
        let theme: Theme = serde_json::from_str(json).expect("legacy theme must load");
        assert_eq!(theme.preset, ThemePreset::Custom);
        let ctx = egui::Context::default();
        theme.apply(&ctx);
        assert_eq!(
            ctx.style().visuals.window_shadow.color,
            tokens::elev::shadow(tokens::elev::ELEV_3).color
        );
    }

    #[test]
    fn clip_border_width_clamps_stray_values() {
        let thin = Theme {
            clip_border_width: 0.0,
            ..Theme::default()
        };
        assert!((thin.clip_border_width() - 0.5).abs() < 0.001);
        let thick = Theme {
            clip_border_width: 99.0,
            ..Theme::default()
        };
        assert!((thick.clip_border_width() - 6.0).abs() < 0.001);
    }
}
