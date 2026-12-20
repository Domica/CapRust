//! App-wide settings persisted across sessions (not project-specific).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Current version of the on-disk settings export format.
///
/// Bump when the shape of `AppSettings` changes in a way that is not
/// backward-compatible. `import_from_file` refuses to load any file
/// with a higher number so a user cannot accidentally downgrade a
/// newer export into an older binary.
pub const SETTINGS_FILE_VERSION: u32 = 1;

/// A user-saved combination of clip effects and transition length.
///
/// Filters are themselves effect instances (`Clip::effects`), so one
/// list covers both tabs. Only reusable render settings are stored;
/// media paths, timing and keyframes belong to the project, not here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedEffectPreset {
    pub name: String,
    #[serde(default)]
    pub effects: Vec<crate::clip::EffectInstance>,
    #[serde(default = "default_saved_transition_duration_ms")]
    pub transition_duration_ms: u64,
}

fn default_saved_transition_duration_ms() -> u64 {
    500
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    /// UI language: "en" or "hr".
    pub language: String,
    /// Where AI models are downloaded.
    pub models_dir: String,
    /// Optional override for ffmpeg binary path. If None, we look in PATH.
    pub ffmpeg_path: Option<String>,
    /// Optional override for ffprobe binary path.
    pub ffprobe_path: Option<String>,
    /// Keyboard shortcuts on/off (mirrors the old flag).
    pub enable_shortcuts: bool,
    /// Master audio volume for preview playback, 0.0..=1.0.
    /// Applied to the cpal stream on top of any per-clip volume.
    /// Does not affect export (export uses each clip's own volume_db).
    #[serde(default = "default_master_volume")]
    pub master_volume: f32,
    /// When true, the preview audio stream is muted regardless of
    /// master_volume. Persisted so the state survives restarts.
    #[serde(default)]
    pub muted: bool,
    /// When true, the app checks GitHub Releases for a newer version on
    /// startup (throttled to once per 24 h, silent on failure).
    #[serde(default = "default_true")]
    pub check_for_updates: bool,
    /// Accessibility: skip UI transitions (switches, toasts, tool
    /// indicators jump to their final state). Kept in AppSettings rather
    /// than Theme so exported theme files stay purely visual.
    #[serde(default)]
    pub reduce_motion: bool,
    /// When true, dragging a clip's trim edge moves the playhead along
    /// with the edge (head → new start, tail → new end). Off by
    /// default; mirrors the "trim follow" toggle in the timeline tray.
    #[serde(default)]
    pub trim_follow: bool,
    /// Waveform-at-bottom clip layout. When true, video clips with
    /// audio shrink the thumbnail strip to the top ~70% and draw the
    /// waveform in a dedicated bottom band; video without audio shows
    /// a darker empty band. Off = legacy overlay (waveform centered
    /// over the full clip). On by default; toggle in Settings →
    /// Appearance → Timeline.
    #[serde(default = "default_true")]
    pub waveform_bottom: bool,
    /// Draw title/action safe-area guides over the preview. Editor-only:
    /// the guides are never written into the export.
    #[serde(default)]
    pub show_safe_zones: bool,
    /// Where the auto-downloaded FFmpeg lives. None or empty =
    /// `%APPDATA%/CapRust/ffmpeg` (see `ffmpeg::managed_dir`).
    #[serde(default)]
    pub managed_ffmpeg_dir: Option<String>,
    /// Set when the user clicks "Odustani" in the first-run FFmpeg
    /// prompt. Suppresses the modal on subsequent launches until the
    /// user opens Settings → Paths → Download again.
    #[serde(default)]
    pub ffmpeg_prompt_dismissed: bool,
    /// Asset browser tabs that are open as their own floating window,
    /// in addition to the main tab strip. Stored as `AssetTab::id()`
    /// strings ("text", "effects", ...) so the list survives future
    /// enum reordering.
    #[serde(default)]
    pub docked_panels: Vec<String>,
    /// Effect stacks the user saved in Clip properties. App-wide (not
    /// per project), so the same look can be applied in any project.
    /// Missing in older settings exports; `default` keeps them loading.
    #[serde(default)]
    pub effect_presets: Vec<SavedEffectPreset>,
    /// Serialized egui_dock layout tree (`DockState<crate::dock::Tab>`).
    /// Stored as JSON so the core crate does not depend on egui_dock.
    /// None or an unparseable value falls back to
    /// `dock::default_dock_state()`.
    #[serde(default)]
    pub dock_layout: Option<String>,
    /// Which editor to show.
    ///
    /// See [`LayoutMode`]. Defaults to `Default`, which means the dock
    /// and whatever is in `dock_layout` -- so an existing install that
    /// has dragged its panels around opens exactly as it did before this
    /// field existed.
    #[serde(default, deserialize_with = "deserialize_layout_mode")]
    pub layout: LayoutMode,
    #[serde(default, deserialize_with = "deserialize_timeline_size")]
    pub timeline_size: TimelineSize,
    /// Stable id of the dock preset the editor opens on. `None` means
    /// the user has not picked one and the arrangement saved on this
    /// machine stands.
    ///
    /// Only meaningful in `Default`; `Modern` has fixed panels and
    /// nothing to remember. A string rather than the enum itself because
    /// the presets live in the UI crate, which depends on this one and
    /// not the other way round.
    #[serde(default)]
    pub layout_preset: Option<String>,
    /// Captions translation source language. "auto" lets MyMemory
    /// guess; otherwise a two-letter code.
    #[serde(default = "default_translate_source")]
    pub translate_source_lang: String,
    /// Captions translation target language. Defaults to "hr".
    #[serde(default = "default_translate_target")]
    pub translate_target_lang: String,
    /// Optional contact email for MyMemory. The anonymous quota is
    /// ~5k words/day; with a valid address it is ~50k words/day.
    /// Never sent anywhere else.
    #[serde(default)]
    pub translate_email: Option<String>,
    /// Optional folder that cloud clients (Google Drive, OneDrive,
    /// Dropbox, Box, iCloud Drive, Syncthing, Nextcloud) keep in
    /// sync between machines. If set, `save()` writes a snapshot of
    /// this AppSettings to `<sync_folder>/caprust-settings.json` so
    /// the other machine can pick it up on next launch. CapRust does
    /// not talk to any cloud API; the client's folder sync is the
    /// entire transport.
    #[serde(default)]
    pub sync_folder: Option<String>,
    /// Unix seconds of the last successful sync write or load. Used
    /// to decide whether the sync file is newer than what this
    /// machine already knows about. `None` means "this machine has
    /// never synced", which makes any existing sync file newer.
    #[serde(default)]
    pub last_synced_at: Option<u64>,
    /// Optional folder for saved preview frames (PNG). None or empty
    /// = `<Pictures>/CapRust` (see `effective_screenshots_dir`).
    #[serde(default)]
    pub screenshots_dir: Option<String>,
    /// Optional folder for screen recordings. None or empty =
    /// `%APPDATA%/CapRust/recordings` (see
    /// `effective_recordings_dir`).
    #[serde(default)]
    pub recordings_dir: Option<String>,
    /// Optional folder for live voice recordings. None or empty =
    /// `<recordings_dir>/voice` (see `effective_voice_recordings_dir`).
    #[serde(default)]
    pub voice_recordings_dir: Option<String>,
    /// Optional folder for camera overlay takes. None or empty =
    /// `<recordings_dir>/camera` (see `effective_camera_recordings_dir`).
    #[serde(default)]
    pub camera_recordings_dir: Option<String>,
    /// Camera device name, path or stream URL used by live capture.
    /// Empty = platform default. Machine-local, like the capture folders.
    #[serde(default)]
    pub camera_device: Option<String>,
    /// Optional folder for cached custom LUT (.cube) files. None or
    /// empty = `%APPDATA%/CapRust/luts` (see `effective_lut_cache_dir`).
    #[serde(default)]
    pub lut_cache_dir: Option<String>,
    /// Optional extra folder scanned for CLAP plugins, in addition to
    /// the two built-in locations (system CLAP dir + app plugins dir).
    /// None or empty = defaults only. The folder joins the trusted set
    /// for plugin loads (see media-io `clap_host::effective_scan_dirs`).
    #[serde(default)]
    pub clap_dir: Option<String>,
    /// Optional custom path to MobileSAM encoder ONNX model. If set,
    /// overrides the registry-downloaded path for object removal.
    /// Useful for testing alternative ONNX exports with fixed input
    /// dimensions that tract-onnx 0.23 can handle.
    #[serde(default)]
    pub mobile_sam_encoder_path: Option<String>,
    /// Optional custom path to MobileSAM decoder ONNX model. If set,
    /// overrides the registry-downloaded path for object removal.
    #[serde(default)]
    pub mobile_sam_decoder_path: Option<String>,
    /// Minutes between automatic crash-recovery snapshots. `None` or
    /// 0 disables autosave entirely. See `crate::recovery`.
    #[serde(default = "default_autosave_minutes")]
    pub autosave_minutes: Option<u64>,
    /// Whether the autosave interval came from the custom spinner
    /// rather than a preset row.
    ///
    /// Without this the dropdown had no "Custom" entry: a hand-typed
    /// interval still worked, but nothing in the list was selected
    /// and re-opening the dialog gave no sign the value had stuck.
    #[serde(default)]
    pub autosave_custom: bool,
    /// Serve the MCP tool surface over TCP so another device can drive
    /// the open session. Off by default: it opens a port on the
    /// machine. Loopback only; there is no authentication yet.
    #[serde(default)]
    pub remote_control_enabled: bool,
    /// TCP port for remote control. 0 would let the OS pick, but the
    /// user has to be able to tell the phone where to connect, so it is
    /// a fixed, visible number.
    #[serde(default = "default_remote_control_port")]
    pub remote_control_port: u16,
    /// Persistent token a paired device presents. Held here so a
    /// restart does not force the user to pair again. `None` means
    /// nobody has ever paired.
    #[serde(default)]
    pub remote_control_token: Option<String>,
    /// Bind the listener to every interface so other devices on the
    /// network can reach it.
    ///
    /// Off by default: loopback is reachable only from this machine, so
    /// it needs no pairing at all. Turning this on puts the port on the
    /// LAN, which is what a phone needs, and is why the pairing code
    /// exists at all. Never bind to a routable interface without it.
    #[serde(default)]
    pub remote_control_lan: bool,
    /// When true, opening a project that has a newer recovery snapshot
    /// prompts to restore the unsaved session.
    #[serde(default = "default_true")]
    pub autosave_recovery: bool,
    /// When true (default), cache files for clips and media items that
    /// are no longer in the project are removed automatically when the
    /// project loads. See `cache::clean_stale_cache`.
    #[serde(default = "default_true")]
    pub auto_clean_cache: bool,
    /// Whether the first-run welcome dialog has been shown.
    ///
    /// A fresh install has this false, and the dialog appears once on
    /// the start screen. It is set whatever the user clicks: the
    /// welcome is a greeting, not a question they have to answer.
    #[serde(default)]
    pub welcome_seen: bool,
    /// Whether the guided tips have been finished or skipped.
    ///
    /// Separate from `welcome_seen` because the welcome explains what
    /// CapRust is and the tips walk through doing something with it.
    /// Settings -> About can turn them back on.
    #[serde(default)]
    pub tour_completed: bool,
    /// Where the user put the seam in the Modern layout's left column,
    /// as a fraction of the column's height. `None` means the preset
    /// decides.
    #[serde(default)]
    pub modern_left_split: Option<f32>,
    /// The same for the right column.
    #[serde(default)]
    pub modern_right_split: Option<f32>,
    /// The height the user pulled the timeline to, in pixels. `None`
    /// means the size preset (S, M, L) decides.
    #[serde(default)]
    pub modern_timeline_height: Option<f32>,
    /// When true, picking S, M or L leaves the user's own panel sizes
    /// where they are. Off by default: the sizes are there to place the
    /// panels, and they win.
    #[serde(default)]
    pub remember_custom_resize: bool,
    /// When true, the Modern editor remembers which panels (Effects,
    /// Transitions, ...) were stacked in each zone and restores them on
    /// the next launch. Off by default: every session opens with the
    /// built-in arrangement. View -> Modern zones -> Save panel state.
    #[serde(default)]
    pub remember_panel_state: bool,
    /// Serialized `ModernState` (the four zone tab stacks). Stored as
    /// JSON so the core crate does not depend on the UI crate's `Tab`
    /// enum, the same trick `dock_layout` uses. `None` or an
    /// unparseable value falls back to the built-in arrangement.
    #[serde(default)]
    pub modern_panel_state: Option<String>,
    /// ONNX inference backend for AI models (GFPGAN, SCRFD, etc.).
    /// "cpu" = tract-onnx (always available), "cuda" = NVIDIA GPU via
    /// ONNX Runtime, "directml" = AMD GPU via ONNX Runtime.
    /// Falls back to CPU if the requested GPU backend cannot load.
    #[serde(default = "default_ai_backend")]
    pub ai_inference_backend: String,
}

/// Autosave cadence in minutes. Every 5 minutes is short enough that
/// a crash costs little work, long enough that the JSON write is not
/// felt while dragging clips.
fn default_autosave_minutes() -> Option<u64> {
    Some(5)
}

fn default_ai_backend() -> String {
    "auto".to_string()
}

fn default_true() -> bool {
    true
}

/// Fixed rather than 0 so the phone has a number to type.
fn default_remote_control_port() -> u16 {
    4711
}

fn default_master_volume() -> f32 {
    1.0
}

fn default_translate_source() -> String {
    "auto".to_string()
}

fn default_translate_target() -> String {
    "hr".to_string()
}

/// How the editor arranges its panels.
///
/// Two editors, not two settings. `Default` is the dock: every panel is
/// a tab in a tree that can be dragged anywhere. `Modern` is fixed --
/// media on the left, preview in the middle, properties on the right,
/// timeline across the bottom -- with nothing to drag. That is the shape
/// a clip editor is expected to have, and it costs nothing to keep on a
/// second screen.
///
/// Default because that is what the app has always done. Putting
/// everyone on a layout they never chose on upgrade is not a default, it
/// is an interruption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TimelineSize {
    #[default]
    S,
    M,
    L,
}

impl TimelineSize {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::S => "s",
            Self::M => "m",
            Self::L => "l",
        }
    }
    pub fn default_height(self) -> f32 {
        match self {
            Self::S => 180.0,
            Self::M => 280.0,
            Self::L => 420.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutMode {
    /// The rearrangeable dock, using the tree saved on this machine or
    /// the preset in [`AppSettings::layout_preset`].
    #[default]
    Default,
    /// Fixed panels.
    Modern,
}

/// Tolerant `Deserialize` for [`LayoutMode`].
///
/// A settings file is a user's file: it gets hand-edited, synced between
/// machines running different CapRust versions, and restored from
/// backups taken months apart. An unrecognised mode name is therefore a
/// normal condition, not corruption. Deriving would fail the entire
/// load and cost the user every other setting over one they cannot even
/// see the effect of; falling back costs them the preset, which they can
/// pick again in a click.
///
/// Serialisation stays strict -- the file this build writes always
/// contains a name this build understands.
fn deserialize_timeline_size<'de, D>(d: D) -> Result<TimelineSize, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(d)?;
    Ok(match raw.as_str() {
        "m" => TimelineSize::M,
        "l" => TimelineSize::L,
        _ => TimelineSize::S,
    })
}

fn deserialize_layout_mode<'de, D>(d: D) -> Result<LayoutMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = String::deserialize(d)?;
    Ok(match raw.as_str() {
        "modern" => LayoutMode::Modern,
        _ => {
            tracing::warn!("unknown layout mode {raw:?}; falling back to Default");
            LayoutMode::Default
        }
    })
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: sys_locale::get_locale()
                .map(|l| l.split('-').next().unwrap_or("en").to_string())
                .filter(|l| matches!(l.as_str(), "en" | "hr" | "es" | "it" | "de"))
                .unwrap_or_else(|| "en".into()),
            models_dir: default_models_dir(),
            ffmpeg_path: None,
            ffprobe_path: None,
            enable_shortcuts: true,
            master_volume: default_master_volume(),
            muted: false,
            check_for_updates: true,
            reduce_motion: false,
            trim_follow: false,
            waveform_bottom: true,
            show_safe_zones: false,
            managed_ffmpeg_dir: None,
            ffmpeg_prompt_dismissed: false,
            docked_panels: Vec::new(),
            effect_presets: Vec::new(),
            dock_layout: None,
            layout: LayoutMode::Default,
            layout_preset: None,
            timeline_size: TimelineSize::S,
            translate_source_lang: default_translate_source(),
            translate_target_lang: default_translate_target(),
            translate_email: None,
            sync_folder: None,
            last_synced_at: None,
            screenshots_dir: None,
            recordings_dir: None,
            voice_recordings_dir: None,
            camera_recordings_dir: None,
            camera_device: None,
            lut_cache_dir: None,
            clap_dir: None,
            autosave_minutes: default_autosave_minutes(),
            autosave_custom: false,
            remote_control_enabled: false,
            remote_control_port: default_remote_control_port(),
            remote_control_token: None,
            remote_control_lan: false,
            autosave_recovery: true,
            auto_clean_cache: true,
            welcome_seen: false,
            tour_completed: false,
            modern_left_split: None,
            modern_right_split: None,
            modern_timeline_height: None,
            remember_custom_resize: false,
            remember_panel_state: false,
            modern_panel_state: None,
            mobile_sam_encoder_path: None,
            mobile_sam_decoder_path: None,
            ai_inference_backend: default_ai_backend(),
        }
    }
}

fn default_models_dir() -> String {
    let base = std::env::var("APPDATA")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    format!("{base}/CapRust/models")
}

/// User-visible pictures folder: `%USERPROFILE%/Pictures` on Windows,
/// `~/Pictures` elsewhere, temp dir as a last resort.
fn default_pictures_dir() -> String {
    std::env::var("USERPROFILE")
        .map(|u| format!("{u}/Pictures"))
        .or_else(|_| std::env::var("HOME").map(|h| format!("{h}/Pictures")))
        .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned())
}

/// Historical screen-recordings home. Kept as the default so existing
/// installs keep writing where they always did.
fn default_recordings_dir() -> std::path::PathBuf {
    let base = std::env::var("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("CapRust").join("recordings")
}

/// Default LUT cache dir (`%APPDATA%/CapRust/luts`). Built-in LUTs
/// are always extracted here on startup (see media-io
/// `ensure_builtin_luts`); the user-overridable `lut_cache_dir`
/// setting is reserved for future user-LUT imports.
pub fn default_lut_cache_dir() -> std::path::PathBuf {
    let base = std::env::var("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("CapRust").join("luts")
}

/// Parsed 3D LUT from a `.cube` file.
#[derive(Debug, Clone)]
pub struct CubeLut {
    pub size: u32,
    pub data: Vec<[f32; 3]>,
}

impl CubeLut {
    /// Parse a `.cube` 3D LUT file.
    ///
    /// Format reference: https://wwwimages.adobe.com/content/dam/acom/en/products/speedgrade/cc/pdfs/cube-lut-specification-1.0.pdf
    ///
    /// Lines starting with `#` are comments, `TITLE` is optional,
    /// `LUT_3D_SIZE N` is required, `DOMAIN_MIN`/`DOMAIN_MAX` default
    /// to `[0.0, 1.0]`. The remaining lines are N*N*N RGB triples
    /// ordered B-major (blue fastest).
    pub fn parse(content: &str) -> Result<Self> {
        let mut size: Option<u32> = None;
        let mut domain_min = [0.0_f32; 3];
        let mut domain_max = [1.0_f32; 3];
        let mut data = Vec::new();

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // TITLE is optional; skip it.
            if line.starts_with("TITLE") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("LUT_3D_SIZE") {
                size = Some(rest.trim().parse().context("invalid LUT_3D_SIZE")?);
                continue;
            }
            if let Some(rest) = line.strip_prefix("DOMAIN_MIN") {
                let parts: Vec<f32> = rest
                    .split_whitespace()
                    .map(|s| s.parse::<f32>().context("invalid DOMAIN_MIN value"))
                    .collect::<Result<Vec<_>, _>>()?;
                if parts.len() != 3 {
                    anyhow::bail!("DOMAIN_MIN must have 3 components");
                }
                domain_min[0] = parts[0];
                domain_min[1] = parts[1];
                domain_min[2] = parts[2];
                continue;
            }
            if let Some(rest) = line.strip_prefix("DOMAIN_MAX") {
                let parts: Vec<f32> = rest
                    .split_whitespace()
                    .map(|s| s.parse::<f32>().context("invalid DOMAIN_MAX value"))
                    .collect::<Result<Vec<_>, _>>()?;
                if parts.len() != 3 {
                    anyhow::bail!("DOMAIN_MAX must have 3 components");
                }
                domain_max[0] = parts[0];
                domain_max[1] = parts[1];
                domain_max[2] = parts[2];
                continue;
            }
            // RGB triple line.
            let parts: Vec<f32> = line
                .split_whitespace()
                .map(|s| s.parse::<f32>().context("invalid LUT data value"))
                .collect::<Result<Vec<_>, _>>()?;
            if parts.len() != 3 {
                anyhow::bail!("LUT data line must have 3 components, got {}", parts.len());
            }
            data.push([parts[0], parts[1], parts[2]]);
        }

        let size = size.context("missing LUT_3D_SIZE")?;
        let expected = (size * size * size) as usize;
        if data.len() != expected {
            anyhow::bail!(
                "LUT data has {} entries, expected {} for size {}",
                data.len(),
                expected,
                size
            );
        }
        let _ = (domain_min, domain_max); // validated but not stored yet

        Ok(Self { size, data })
    }
}

impl AppSettings {
    /// Save (or replace) a named effect stack. Names are trimmed and
    /// matched case-insensitively so a second save updates the same
    /// preset instead of creating a near-duplicate.
    pub fn save_effect_preset(
        &mut self,
        name: &str,
        effects: Vec<crate::clip::EffectInstance>,
        transition_duration_ms: u64,
    ) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some(p) = self
            .effect_presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(name))
        {
            p.effects = effects;
            p.transition_duration_ms = transition_duration_ms;
        } else {
            self.effect_presets.push(SavedEffectPreset {
                name: name.to_string(),
                effects,
                transition_duration_ms,
            });
        }
    }

    /// Delete a preset by name. Returns true when something was removed.
    pub fn delete_effect_preset(&mut self, name: &str) -> bool {
        let before = self.effect_presets.len();
        self.effect_presets
            .retain(|p| !p.name.eq_ignore_ascii_case(name.trim()));
        self.effect_presets.len() != before
    }

    /// Resolved models path (falls back to default if empty).
    pub fn effective_models_dir(&self) -> std::path::PathBuf {
        if self.models_dir.trim().is_empty() {
            std::path::PathBuf::from(default_models_dir())
        } else {
            std::path::PathBuf::from(&self.models_dir)
        }
    }

    /// Resolved screenshots path: user override, else
    /// `<Pictures>/CapRust`, else the OS temp dir. Never empty.
    pub fn effective_screenshots_dir(&self) -> std::path::PathBuf {
        if let Some(d) = self.screenshots_dir.as_ref() {
            if !d.trim().is_empty() {
                return std::path::PathBuf::from(d);
            }
        }
        std::path::PathBuf::from(default_pictures_dir()).join("CapRust")
    }

    /// Resolved screen-recordings path: user override, else
    /// `%APPDATA%/CapRust/recordings` (temp dir fallback).
    pub fn effective_recordings_dir(&self) -> std::path::PathBuf {
        if let Some(d) = self.recordings_dir.as_ref() {
            if !d.trim().is_empty() {
                return std::path::PathBuf::from(d);
            }
        }
        default_recordings_dir()
    }

    /// Resolved voice-recording path: user override, else a `voice`
    /// subfolder of the screen-recordings directory. Never empty.
    pub fn effective_voice_recordings_dir(&self) -> std::path::PathBuf {
        if let Some(d) = self.voice_recordings_dir.as_ref() {
            if !d.trim().is_empty() {
                return std::path::PathBuf::from(d);
            }
        }
        self.effective_recordings_dir().join("voice")
    }

    /// Resolved camera-take path: user override, else a `camera`
    /// subfolder of the screen-recordings directory. Never empty.
    pub fn effective_camera_recordings_dir(&self) -> std::path::PathBuf {
        if let Some(d) = self.camera_recordings_dir.as_ref() {
            if !d.trim().is_empty() {
                return std::path::PathBuf::from(d);
            }
        }
        self.effective_recordings_dir().join("camera")
    }

    /// Custom LUT (.cube) cache directory. Falls back to
    /// `%APPDATA%/CapRust/luts` when unset.
    pub fn effective_lut_cache_dir(&self) -> std::path::PathBuf {
        if let Some(d) = self.lut_cache_dir.as_ref() {
            if !d.trim().is_empty() {
                return std::path::PathBuf::from(d);
            }
        }
        default_lut_cache_dir()
    }

    /// Write this settings snapshot to `path` as JSON.
    ///
    /// Creates parent directories. The file is wrapped in a
    /// [`SettingsFile`] envelope so future migrations have a version
    /// field and the metadata to reason about (app version, format
    /// version). Overwrites an existing file.
    pub fn export_to_file(&self, path: &Path) -> Result<()> {
        let file = SettingsFile {
            caprust_settings_version: SETTINGS_FILE_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at: now_unix_secs(),
            settings: self.clone(),
        };
        let json = serde_json::to_string_pretty(&file).context("serialize AppSettings to JSON")?;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("create dir {}", parent.display()))?;
            }
        }
        fs::write(path, json).with_context(|| format!("write {}", path.display()))?;
        tracing::info!("settings exported to {}", path.display());
        Ok(())
    }

    /// Absolute path to the sync file when a sync folder is set.
    /// `None` if `sync_folder` is unset or blank.
    pub fn sync_path(&self) -> Option<PathBuf> {
        let f = self.sync_folder.as_ref()?.trim();
        if f.is_empty() {
            return None;
        }
        Some(PathBuf::from(f).join("caprust-settings.json"))
    }

    /// Write the current settings snapshot to the sync folder, if
    /// one is set. Updates `last_synced_at` on success. Safe to call
    /// on every save tick; callers can guard with a hash check to
    /// avoid spamming a cloud client with identical writes.
    ///
    /// Returns the `exported_at` value on success, or `None` when no
    /// sync folder is configured.
    pub fn sync_now(&mut self) -> Result<Option<u64>> {
        let Some(path) = self.sync_path() else {
            return Ok(None);
        };
        let now = now_unix_secs();
        let file = SettingsFile {
            caprust_settings_version: SETTINGS_FILE_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at: now,
            settings: self.clone(),
        };
        let json = serde_json::to_string_pretty(&file).context("serialize sync snapshot")?;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("create sync dir {}", parent.display()))?;
            }
        }
        fs::write(&path, json).with_context(|| format!("write sync {}", path.display()))?;
        self.last_synced_at = Some(now);
        Ok(Some(now))
    }

    /// Return the sync file path and its `exported_at` if the file
    /// exists and is newer than `last_synced_at`. `None` when no
    /// sync folder is set, the file is missing, unparseable, or not
    /// newer. Failures are silent: a broken sync file must not block
    /// startup.
    pub fn check_sync_newer(&self) -> Option<(PathBuf, u64)> {
        let path = self.sync_path()?;
        if !path.is_file() {
            return None;
        }
        let text = fs::read_to_string(&path).ok()?;
        let file: SettingsFile = serde_json::from_str(&text).ok()?;
        let last = self.last_synced_at.unwrap_or(0);
        if file.exported_at > last {
            Some((path, file.exported_at))
        } else {
            None
        }
    }

    /// Load the settings snapshot from a sync file, ignoring nothing.
    /// Returns the parsed AppSettings and the file's `exported_at` so
    /// the caller can stamp `last_synced_at` after applying.
    pub fn load_sync_file(path: &Path) -> Result<(Self, u64)> {
        let text =
            fs::read_to_string(path).with_context(|| format!("read sync {}", path.display()))?;
        let file: SettingsFile = serde_json::from_str(&text).context("parse sync JSON")?;
        if file.caprust_settings_version > SETTINGS_FILE_VERSION {
            bail!(
                "sync file is version {} but this build knows only up to {}",
                file.caprust_settings_version,
                SETTINGS_FILE_VERSION
            );
        }
        Ok((file.settings, file.exported_at))
    }

    /// Replace `self` with settings loaded from an untrusted file (a
    /// backup import or the sync folder), keeping this machine's
    /// executable paths. `ffmpeg_path` / `ffprobe_path` name binaries
    /// we spawn, so a settings file must not be able to choose them.
    pub fn replace_from_untrusted(&mut self, mut loaded: AppSettings) {
        loaded.ffmpeg_path = self.ffmpeg_path.take();
        loaded.ffprobe_path = self.ffprobe_path.take();
        // Capture folders are machine-local absolute paths; keep ours.
        loaded.screenshots_dir = self.screenshots_dir.take();
        loaded.recordings_dir = self.recordings_dir.take();
        loaded.voice_recordings_dir = self.voice_recordings_dir.take();
        loaded.camera_recordings_dir = self.camera_recordings_dir.take();
        loaded.camera_device = self.camera_device.take();
        *self = loaded;
    }

    /// Read a settings snapshot from `path`.
    ///
    /// Returns a fresh `AppSettings`; the caller decides whether to
    /// apply it. Errors if the file is not valid JSON, if the
    /// envelope is missing `settings`, or if the file was written by
    /// a newer format version than this binary knows about.
    ///
    /// A missing `caprust_settings_version` field is treated as
    /// version 1: hand-authored files and exports from before the
    /// version field existed still load.
    pub fn import_from_file(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let file: SettingsFile = serde_json::from_str(&text).context("parse settings JSON")?;

        if file.caprust_settings_version > SETTINGS_FILE_VERSION {
            bail!(
                "settings file is version {} but this build knows only up to {}; \
                 upgrade CapRust to import it",
                file.caprust_settings_version,
                SETTINGS_FILE_VERSION
            );
        }

        tracing::info!(
            "settings imported from {} (version {}, app {})",
            path.display(),
            file.caprust_settings_version,
            file.app_version,
        );
        Ok(file.settings)
    }
}

/// On-disk envelope for a settings export.
///
/// The `settings` field is the payload. The two fields above it are
/// metadata: the format version lets a future build detect and migrate
/// older exports, and `app_version` records which release wrote the
/// file. Keeping these separate from `AppSettings` means the payload
/// struct does not carry versioning noise of its own.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsFile {
    #[serde(default = "default_settings_version")]
    pub caprust_settings_version: u32,
    #[serde(default)]
    pub app_version: String,
    /// Unix seconds when this snapshot was written. Used by the
    /// sync feature to decide whether a file is newer than the
    /// local `last_synced_at`. Older exports without this field
    /// load with 0, which means "never newer than anything else".
    #[serde(default)]
    pub exported_at: u64,
    pub settings: AppSettings,
}

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn default_settings_version() -> u32 {
    SETTINGS_FILE_VERSION
}

/// Path helper: where the app would put a user-facing export by
/// default if the user does not choose a location. Not used by the
/// export itself (that goes through the file dialog) but handy for
/// tests and future CLI tooling.
pub fn default_export_path() -> PathBuf {
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("caprust-settings.json")
}

/// Detect `ffmpeg` and `ffprobe` on the system.
#[derive(Debug, Clone, Default)]
pub struct FfmpegStatus {
    pub ffmpeg: Option<String>,
    pub ffprobe: Option<String>,
}

impl FfmpegStatus {
    pub fn is_available(&self) -> bool {
        self.ffmpeg.is_some() && self.ffprobe.is_some()
    }
}

/// Try to locate ffmpeg/ffprobe. Priority: user override, PATH, then
/// the auto-downloaded managed dir (`crate::ffmpeg::managed_dir`).
pub fn detect_ffmpeg(settings: &AppSettings) -> FfmpegStatus {
    FfmpegStatus {
        ffmpeg: crate::ffmpeg::find_ffmpeg(settings).map(|p| p.to_string_lossy().to_string()),
        ffprobe: crate::ffmpeg::find_ffprobe(settings).map(|p| p.to_string_lossy().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The custom autosave interval has to survive a save/reload.
    /// Without the flag, a hand-typed interval left no row selected in
    /// the preset dropdown and re-opening Settings gave no sign the
    /// value had stuck.
    #[test]
    fn autosave_custom_flag_round_trips() {
        let mut s = AppSettings::default();
        assert!(!s.autosave_custom, "a fresh install is on a preset");
        s.autosave_custom = true;
        s.autosave_minutes = Some(7);

        let json = serde_json::to_string(&s).expect("serialise settings");
        let back: AppSettings = serde_json::from_str(&json).expect("reload settings");
        assert!(
            back.autosave_custom,
            "the custom flag must survive a round trip"
        );
        assert_eq!(back.autosave_minutes, Some(7));
    }

    fn tmp_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "caprust_settings_{}_{}.json",
            label,
            uuid::Uuid::new_v4()
        ))
    }

    #[test]
    fn cube_lut_parses_minimal_file() {
        let content = "# comment\nTITLE \"test\"\nLUT_3D_SIZE 2\n1.0 0.0 0.0\n0.0 1.0 0.0\n0.0 0.0 1.0\n1.0 1.0 1.0\n0.5 0.5 0.5\n0.0 0.0 0.0\n1.0 0.5 0.0\n0.0 1.0 0.5\n";
        let lut = CubeLut::parse(content).expect("valid 2x2x2 cube");
        assert_eq!(lut.size, 2);
        assert_eq!(lut.data.len(), 8);
        assert_eq!(lut.data[0], [1.0, 0.0, 0.0]);
    }

    #[test]
    fn cube_lut_rejects_wrong_entry_count() {
        let content = "LUT_3D_SIZE 2\n1.0 0.0 0.0\n";
        assert!(CubeLut::parse(content).is_err());
    }

    #[test]
    fn cube_lut_rejects_missing_size() {
        let content = "1.0 0.0 0.0\n";
        assert!(CubeLut::parse(content).is_err());
    }

    #[test]
    fn cube_lut_parses_generated_builtin() {
        // The generator emits 17^3 = 4913 entries after 4 header lines.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("app")
            .join("assets")
            .join("luts")
            .join("film_kodak.cube");
        let content = fs::read_to_string(&path).expect("bundled film_kodak.cube exists");
        let lut = CubeLut::parse(&content).expect("generated cube must parse");
        assert_eq!(lut.size, 17);
        assert_eq!(lut.data.len(), 17 * 17 * 17);
    }

    #[test]
    fn export_import_roundtrip_preserves_all_fields() {
        let a = AppSettings {
            language: "hr".into(),
            master_volume: 0.42,
            muted: true,
            translate_source_lang: "en".into(),
            translate_target_lang: "de".into(),
            translate_email: Some("user@example.com".into()),
            dock_layout: Some(r#"{"x":1}"#.into()),
            docked_panels: vec!["text".into(), "effects".into()],
            layout: LayoutMode::Modern,
            layout_preset: Some("timeline-focus".into()),
            modern_left_split: Some(0.42),
            modern_right_split: Some(0.61),
            modern_timeline_height: Some(310.0),
            remember_custom_resize: true,
            remember_panel_state: true,
            modern_panel_state: Some(r#"{"left_top":["AssetEffects"]}"#.into()),
            ..Default::default()
        };

        let p = tmp_path("roundtrip");
        a.export_to_file(&p).unwrap();
        let b = AppSettings::import_from_file(&p).unwrap();

        assert_eq!(a.language, b.language);
        assert_eq!(a.master_volume, b.master_volume);
        assert_eq!(a.muted, b.muted);
        assert_eq!(a.translate_source_lang, b.translate_source_lang);
        assert_eq!(a.translate_target_lang, b.translate_target_lang);
        assert_eq!(a.translate_email, b.translate_email);
        assert_eq!(a.dock_layout, b.dock_layout);
        assert_eq!(a.docked_panels, b.docked_panels);
        assert_eq!(a.layout, b.layout);
        assert_eq!(a.layout_preset, b.layout_preset);
        // The panel sizes the user dragged have to survive a restart.
        assert_eq!(a.modern_left_split, b.modern_left_split);
        assert_eq!(a.modern_right_split, b.modern_right_split);
        assert_eq!(a.modern_timeline_height, b.modern_timeline_height);
        assert_eq!(a.remember_custom_resize, b.remember_custom_resize);
        // The panels the user left open in each Modern zone have to
        // survive an export/import too.
        assert_eq!(a.remember_panel_state, b.remember_panel_state);
        assert_eq!(a.modern_panel_state, b.modern_panel_state);

        let _ = fs::remove_file(&p);
    }

    /// An install from before the panel sizes existed has no such keys
    /// in its settings file. It must open with the presets, not with a
    /// split of zero.
    #[test]
    fn settings_without_panel_sizes_open_with_the_presets() {
        let old = AppSettings::default();
        let mut json = serde_json::to_value(&old).unwrap();
        let map = json.as_object_mut().unwrap();
        map.remove("modern_left_split");
        map.remove("modern_right_split");
        map.remove("modern_timeline_height");
        map.remove("remember_custom_resize");

        let back: AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back.modern_left_split, None);
        assert_eq!(back.modern_right_split, None);
        assert_eq!(back.modern_timeline_height, None);
        assert!(!back.remember_custom_resize);
    }

    /// An install from before "Save panel state" existed has neither
    /// key. It must open with the built-in Modern arrangement, not an
    /// empty editor or a deserialization error.
    #[test]
    fn settings_without_panel_state_open_with_the_defaults() {
        let old = AppSettings::default();
        let mut json = serde_json::to_value(&old).unwrap();
        let map = json.as_object_mut().unwrap();
        map.remove("remember_panel_state");
        map.remove("modern_panel_state");

        let back: AppSettings = serde_json::from_value(json).unwrap();
        assert!(!back.remember_panel_state);
        assert_eq!(back.modern_panel_state, None);
    }

    /// An install that predates these fields must open on exactly the
    /// layout it had, not on a reset one. This is the whole reason the
    /// mode defaults to `Default`.
    #[test]
    fn settings_without_layout_fields_keep_the_existing_dock() {
        let old = AppSettings {
            dock_layout: Some(r#"{"main":["Preview"]}"#.into()),
            ..Default::default()
        };
        let mut json = serde_json::to_value(&old).unwrap();
        // A file written before these fields existed has no such keys.
        let map = json.as_object_mut().unwrap();
        map.remove("layout");
        map.remove("layout_preset");

        let back: AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back.layout, LayoutMode::Default);
        assert_eq!(back.layout_preset, None);
        assert_eq!(back.dock_layout.as_deref(), Some(r#"{"main":["Preview"]}"#));
    }

    #[test]
    fn layout_mode_round_trips_through_its_stored_names() {
        for (mode, text) in [
            (LayoutMode::Default, r#""default""#),
            (LayoutMode::Modern, r#""modern""#),
        ] {
            let s = AppSettings {
                layout: mode,
                ..Default::default()
            };
            let json = serde_json::to_string(&s).unwrap();
            assert!(
                json.contains(text),
                "{mode:?} should serialise as {text}, got {json}"
            );
            assert_eq!(
                serde_json::from_str::<AppSettings>(&json).unwrap().layout,
                mode
            );
        }
    }

    /// An unknown mode in a hand-edited or newer settings file must not
    /// take the editor down with it. Falling back to `Default` costs the
    /// user their preset; failing to load costs them every other setting.
    #[test]
    fn an_unknown_layout_mode_falls_back_instead_of_failing() {
        let mut json = serde_json::to_value(AppSettings::default()).unwrap();
        json["layout"] = serde_json::json!("hyperdrive");
        let back: AppSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back.layout, LayoutMode::Default);
    }

    #[test]
    fn reduce_motion_defaults_off_and_old_json_still_loads() {
        assert!(!AppSettings::default().reduce_motion);

        // Simulate a file written before the field existed: take a full
        // current export and remove only the new key.
        let mut old = serde_json::to_value(AppSettings::default()).unwrap();
        old.as_object_mut().unwrap().remove("reduce_motion");
        let s: AppSettings = serde_json::from_value(old).expect("old settings must load");
        assert!(!s.reduce_motion);

        let mut new = serde_json::to_value(AppSettings::default()).unwrap();
        new["reduce_motion"] = serde_json::json!(true);
        let s: AppSettings = serde_json::from_value(new).expect("new settings must load");
        assert!(s.reduce_motion);
    }

    #[test]
    fn untrusted_replace_keeps_local_executable_paths() {
        let mut local = AppSettings {
            ffmpeg_path: Some("/usr/bin/ffmpeg".into()),
            ffprobe_path: None,
            ..Default::default()
        };
        let loaded = AppSettings {
            language: "hr".into(),
            ffmpeg_path: Some("\\\\evil\\share\\ffmpeg.exe".into()),
            ffprobe_path: Some("/tmp/evil".into()),
            ..Default::default()
        };
        local.replace_from_untrusted(loaded);
        assert_eq!(local.language, "hr", "other settings are taken");
        assert_eq!(local.ffmpeg_path.as_deref(), Some("/usr/bin/ffmpeg"));
        assert_eq!(local.ffprobe_path, None);
    }

    #[test]
    fn export_creates_parent_directories() {
        let dir =
            std::env::temp_dir().join(format!("caprust_settings_nested_{}", uuid::Uuid::new_v4()));
        let p = dir.join("sub").join("settings.json");

        let a = AppSettings::default();
        a.export_to_file(&p).unwrap();
        assert!(p.is_file(), "file should exist after export");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_rejects_newer_version() {
        let p = tmp_path("newer");
        let body = format!(
            r#"{{"caprust_settings_version": 999, "app_version": "future", "settings": {}}}"#,
            serde_json::to_string(&AppSettings::default()).unwrap(),
        );
        fs::write(&p, body).unwrap();

        let err = AppSettings::import_from_file(&p).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("version 999") && msg.contains("upgrade"),
            "unexpected message: {msg}"
        );

        let _ = fs::remove_file(&p);
    }

    #[test]
    fn import_accepts_missing_version_field() {
        let p = tmp_path("noversion");
        let body = format!(
            r#"{{"settings": {}}}"#,
            serde_json::to_string(&AppSettings::default()).unwrap(),
        );
        fs::write(&p, body).unwrap();

        let s = AppSettings::import_from_file(&p).unwrap();
        assert_eq!(s.language, AppSettings::default().language);

        let _ = fs::remove_file(&p);
    }

    #[test]
    fn import_rejects_malformed_json() {
        let p = tmp_path("malformed");
        fs::write(&p, b"this is not json").unwrap();

        let err = AppSettings::import_from_file(&p).unwrap_err();
        assert!(
            err.to_string().contains("parse settings JSON"),
            "unexpected message: {err}"
        );

        let _ = fs::remove_file(&p);
    }

    #[test]
    fn import_rejects_missing_settings_key() {
        let p = tmp_path("nosettings");
        fs::write(&p, br#"{"caprust_settings_version": 1}"#).unwrap();

        // `settings` has no #[serde(default)] — the field is mandatory.
        let err = AppSettings::import_from_file(&p).unwrap_err();
        assert!(err.to_string().contains("parse settings JSON"));

        let _ = fs::remove_file(&p);
    }

    #[test]
    fn import_rejects_nonexistent_file() {
        let err =
            AppSettings::import_from_file(Path::new("Z:/caprust_missing_xyz.json")).unwrap_err();
        assert!(err.to_string().contains("read"));
    }

    #[test]
    fn default_export_path_is_under_home() {
        let p = default_export_path();
        assert!(p.to_string_lossy().ends_with("caprust-settings.json"));
    }

    fn tmp_sync_dir(label: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("caprust_sync_{}_{}", label, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn sync_path_none_when_unset_or_blank() {
        let mut a = AppSettings::default();
        assert!(a.sync_path().is_none());
        a.sync_folder = Some("".into());
        assert!(a.sync_path().is_none());
        a.sync_folder = Some("   ".into());
        assert!(a.sync_path().is_none());
    }

    #[test]
    fn sync_now_writes_file_and_stamps_last_synced() {
        let dir = tmp_sync_dir("write");
        let mut a = AppSettings {
            sync_folder: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        };

        assert!(a.last_synced_at.is_none());
        let stamp = a.sync_now().unwrap().expect("stamp on success");
        assert!(stamp > 0);
        assert_eq!(a.last_synced_at, Some(stamp));
        assert!(dir.join("caprust-settings.json").is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_now_noop_without_folder() {
        let mut a = AppSettings::default();
        assert!(a.sync_now().unwrap().is_none());
        assert!(a.last_synced_at.is_none());
    }

    #[test]
    fn check_sync_newer_detects_external_write() {
        let dir = tmp_sync_dir("newer");
        let mut a = AppSettings {
            sync_folder: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        };

        // No file yet.
        assert!(a.check_sync_newer().is_none());

        // Simulate a snapshot written by another machine: future stamp.
        let future = now_unix_secs() + 10_000;
        let body = format!(
            r#"{{"caprust_settings_version": 1, "app_version": "x", "exported_at": {}, "settings": {}}}"#,
            future,
            serde_json::to_string(&AppSettings::default()).unwrap(),
        );
        fs::write(dir.join("caprust-settings.json"), body).unwrap();

        let (path, stamp) = a.check_sync_newer().expect("newer file detected");
        assert!(path.to_string_lossy().ends_with("caprust-settings.json"));
        assert_eq!(stamp, future);

        // Once we acknowledge (stamp last_synced_at), it stops prompting.
        a.last_synced_at = Some(future);
        assert!(a.check_sync_newer().is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_sync_file_round_trips_settings_and_stamp() {
        let dir = tmp_sync_dir("load");
        let mut a = AppSettings {
            language: "hr".into(),
            sync_folder: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        };
        a.sync_now().unwrap();

        let path = dir.join("caprust-settings.json");
        let (b, stamp) = AppSettings::load_sync_file(&path).unwrap();
        assert_eq!(b.language, "hr");
        assert!(stamp > 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_sync_newer_ignores_corrupt_file() {
        let dir = tmp_sync_dir("corrupt");
        let a = AppSettings {
            sync_folder: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        };
        fs::write(dir.join("caprust-settings.json"), b"not json").unwrap();

        // Corrupt file -> silent None, no panic.
        assert!(a.check_sync_newer().is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn capture_dirs_fall_back_to_defaults() {
        let s = AppSettings::default();
        let shots = s.effective_screenshots_dir().to_string_lossy().into_owned();
        assert!(shots.contains("CapRust"), "screenshots default: {shots}");
        let rec = s.effective_recordings_dir().to_string_lossy().into_owned();
        assert!(rec.contains("recordings"), "recordings default: {rec}");
    }

    #[test]
    fn voice_recordings_dir_defaults_to_recordings_subfolder() {
        let s = AppSettings {
            recordings_dir: Some("D:/rec".into()),
            ..Default::default()
        };
        assert_eq!(
            s.effective_voice_recordings_dir(),
            std::path::PathBuf::from("D:/rec").join("voice")
        );

        let custom = AppSettings {
            recordings_dir: Some("D:/rec".into()),
            voice_recordings_dir: Some("D:/voice".into()),
            ..Default::default()
        };
        assert_eq!(
            custom.effective_voice_recordings_dir(),
            std::path::PathBuf::from("D:/voice")
        );
    }

    #[test]
    fn camera_recordings_dir_defaults_to_recordings_subfolder() {
        let s = AppSettings {
            recordings_dir: Some("D:/rec".into()),
            ..Default::default()
        };
        assert_eq!(
            s.effective_camera_recordings_dir(),
            std::path::PathBuf::from("D:/rec").join("camera")
        );

        let custom = AppSettings {
            recordings_dir: Some("D:/rec".into()),
            camera_recordings_dir: Some("D:/camera".into()),
            ..Default::default()
        };
        assert_eq!(
            custom.effective_camera_recordings_dir(),
            std::path::PathBuf::from("D:/camera")
        );
    }

    #[test]
    fn capture_dir_override_wins_blank_falls_back() {
        let s = AppSettings {
            screenshots_dir: Some("D:/shots".into()),
            recordings_dir: Some("   ".into()),
            ..Default::default()
        };
        assert_eq!(
            s.effective_screenshots_dir(),
            std::path::PathBuf::from("D:/shots")
        );
        assert!(s
            .effective_recordings_dir()
            .to_string_lossy()
            .contains("recordings"));
    }

    #[test]
    fn import_keeps_local_capture_dirs() {
        let mut local = AppSettings {
            screenshots_dir: Some("D:/shots".into()),
            recordings_dir: Some("D:/rec".into()),
            voice_recordings_dir: Some("D:/voice".into()),
            camera_recordings_dir: Some("D:/camera".into()),
            camera_device: Some("rtsp://192.168.1.50/stream".into()),
            ..Default::default()
        };
        let loaded = AppSettings {
            screenshots_dir: Some("/tmp/evil".into()),
            recordings_dir: None,
            voice_recordings_dir: None,
            camera_recordings_dir: None,
            camera_device: None,
            ..Default::default()
        };
        local.replace_from_untrusted(loaded);
        assert_eq!(local.screenshots_dir.as_deref(), Some("D:/shots"));
        assert_eq!(local.recordings_dir.as_deref(), Some("D:/rec"));
        assert_eq!(local.voice_recordings_dir.as_deref(), Some("D:/voice"));
        assert_eq!(local.camera_recordings_dir.as_deref(), Some("D:/camera"));
        assert_eq!(
            local.camera_device.as_deref(),
            Some("rtsp://192.168.1.50/stream")
        );
    }

    #[test]
    fn effect_preset_save_replaces_case_insensitively() {
        let mut s = AppSettings::default();
        let fx = vec![crate::clip::EffectInstance {
            effect_id: "glow".into(),
            amount: 1.5,
            enabled: true,
        }];
        s.save_effect_preset("  Social Look ", fx.clone(), 700);
        s.save_effect_preset("SOCIAL LOOK", fx.clone(), 900);
        assert_eq!(s.effect_presets.len(), 1);
        assert_eq!(s.effect_presets[0].name, "Social Look");
        assert_eq!(s.effect_presets[0].transition_duration_ms, 900);
        assert_eq!(s.effect_presets[0].effects[0].amount, 1.5);
    }

    #[test]
    fn effect_preset_round_trips_through_json() {
        let mut s = AppSettings::default();
        s.save_effect_preset(
            "Warm",
            vec![crate::clip::EffectInstance {
                effect_id: "warm".into(),
                amount: 0.75,
                enabled: false,
            }],
            1200,
        );
        let json = serde_json::to_string(&s).unwrap();
        let back: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.effect_presets, s.effect_presets);
        assert!(s.delete_effect_preset("warm"));
        assert!(s.effect_presets.is_empty());
        assert!(!s.delete_effect_preset("warm"));
    }
}
