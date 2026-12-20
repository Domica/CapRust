//! Settings dialog — Appearance, AI Models, Shortcuts, Language, Paths.

use crate::i18n_helper::{tr, tr_with};
use crate::theme::tokens::space;
use crate::theme::{Theme, ThemeMode, ACCENT_PRESETS};
use crate::widgets::button;
use crate::widgets::chip;
use crate::widgets::segmented_control;
use crate::widgets::switch;
use caprust_core::models::{ModelKind, ModelStatus};
use caprust_core::{detect_ffmpeg, AppSettings, FfmpegStatus, ModelRegistry};
use caprust_media_io::gpu_plugin;
use egui::Ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Appearance,
    Models,
    Shortcuts,
    Language,
    Paths,
    Audio,
    Autosave,
    Translation,
    Gpu,
    About,
}

pub struct SettingsEvents {
    pub save: bool,
    pub close: bool,
    /// Model id whose Download button was clicked this frame, if any.
    /// The app layer consumes this by calling start_model_download; the
    /// settings panel itself has no way to spawn threads.
    pub download_requested: Option<String>,
    /// Model id whose Cancel button was clicked this frame, if any.
    /// The app layer consumes this by resetting the model status to
    /// NotDownloaded and dropping the in-flight download receiver.
    pub download_cancel_requested: Option<String>,
    /// Model id whose Retry button was clicked this frame, if any.
    /// The app layer consumes this by calling start_model_download again.
    pub download_retry_requested: Option<String>,
    /// User clicked "Export settings" in Paths -> Backup. app.rs opens
    /// a save dialog and writes AppSettings via export_to_file.
    pub export_requested: bool,
    /// User clicked "Import settings" in Paths -> Backup. app.rs opens
    /// a pick dialog and loads AppSettings via import_from_file.
    pub import_requested: bool,
    /// User clicked "Save theme" at the bottom of Appearance. app.rs
    /// opens a save dialog and writes the Theme as JSON.
    pub theme_export_requested: bool,
    /// User clicked "Load theme" at the bottom of Appearance. app.rs
    /// opens a pick dialog and replaces the Theme from JSON.
    pub theme_import_requested: bool,
    /// GPU plugin provider whose Download button was clicked this frame,
    /// if any. Value is "cuda" or "directml". app.rs consumes this by
    /// calling `gpu_plugin::install` in a background thread.
    pub gpu_download_requested: Option<String>,
    /// Mint a fresh pairing code for the remote-control token.
    pub remote_pair_requested: bool,
    /// Forget the token and kill every live remote session.
    pub remote_revoke_requested: bool,
    /// The user picked a dock preset in Appearance -> Layout. The panel
    /// can write the choice into settings, but rebuilding the dock tree
    /// is the app's job -- that is where `dock_state` lives, and doing it
    /// here would mean reaching into it from a panel.
    pub layout_preset_requested: Option<crate::dock::LayoutPreset>,
    /// The user asked to go back to following their own saved
    /// arrangement.
    pub layout_reset_requested: bool,
}

/// Transient status the settings panel renders but the app owns.
///
/// Both values have to outlive the frame they were set on, and neither
/// is worth persisting: the applied interval is already in
/// `AppSettings` and the pairing code expires on its own. Grouping them
/// also keeps `show` from growing an argument per feature.
#[derive(Default)]
pub struct SettingsStatus {
    /// Minutes last applied through the autosave custom spinner.
    pub autosave_applied: Option<u64>,
    /// Live remote-control pairing code. `None` when none has been
    /// issued or the one that was has expired.
    pub remote_pair_code: Option<String>,
    /// GPU backend auto-detected at app startup. `None` until detection
    /// completes, then `Some(Cuda / DirectML / Cpu)`.
    pub detected_gpu_backend: Option<caprust_media_io::inference_backend::BackendType>,
    /// Live project cache size in bytes, memoized by the app. `None`
    /// when no project is open. Shown in the Paths tab.
    pub project_cache_size: Option<u64>,
}

pub fn show(
    ui: &mut Ui,
    theme: &mut Theme,
    models: &mut ModelRegistry,
    settings: &mut AppSettings,
    tab: &mut SettingsTab,
    ffmpeg_status: &mut FfmpegStatus,
    status: &mut SettingsStatus,
) -> SettingsEvents {
    let mut ev = SettingsEvents {
        save: false,
        close: false,
        download_requested: None,
        download_cancel_requested: None,
        download_retry_requested: None,
        export_requested: false,
        import_requested: false,
        theme_export_requested: false,
        theme_import_requested: false,
        gpu_download_requested: None,
        remote_pair_requested: false,
        remote_revoke_requested: false,
        layout_preset_requested: None,
        layout_reset_requested: false,
    };

    ui.horizontal(|ui| {
        ui.selectable_value(tab, SettingsTab::Appearance, tr("set-tab-appearance"));
        ui.selectable_value(tab, SettingsTab::Models, tr("set-tab-models"));
        ui.selectable_value(tab, SettingsTab::Shortcuts, tr("set-tab-shortcuts"));
        ui.selectable_value(tab, SettingsTab::Language, tr("set-tab-language"));
        ui.selectable_value(tab, SettingsTab::Paths, tr("set-tab-paths"));
        ui.selectable_value(tab, SettingsTab::Audio, tr("set-tab-audio"));
        ui.selectable_value(tab, SettingsTab::Autosave, tr("set-tab-autosave"));
        ui.selectable_value(tab, SettingsTab::Translation, tr("set-tab-translation"));
        ui.selectable_value(tab, SettingsTab::Gpu, tr("set-tab-gpu"));
        ui.selectable_value(tab, SettingsTab::About, tr("set-tab-about"));
    });
    ui.separator();

    // Fill the available height of the universal settings window
    // so tabs of different content lengths do not resize the panel.
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match tab {
            SettingsTab::Appearance => show_appearance(ui, theme, settings, &mut ev),
            SettingsTab::Models => {
                let outcome = show_models(ui, models, settings);
                ev.download_requested = outcome.download_requested;
                ev.download_cancel_requested = outcome.cancel_requested;
                ev.download_retry_requested = outcome.retry_requested;
            }
            SettingsTab::Shortcuts => show_shortcuts(ui, &mut settings.enable_shortcuts),
            SettingsTab::Language => show_language(ui, &mut settings.language),
            SettingsTab::Paths => show_paths(
                ui,
                settings,
                ffmpeg_status,
                &mut ev,
                status.remote_pair_code.as_deref(),
                status.project_cache_size,
            ),
            SettingsTab::Audio => show_audio(ui, settings),
            SettingsTab::Autosave => show_autosave(ui, settings, &mut status.autosave_applied),
            SettingsTab::Translation => show_translation(ui, settings),
            SettingsTab::Gpu => show_gpu(ui, settings, &mut ev, status),
            SettingsTab::About => show_about(ui, settings),
        });

    ui.separator();
    ui.horizontal(|ui| {
        let save_btn = egui::Button::new(
            egui::RichText::new(tr("set-save"))
                .color(egui::Color32::WHITE)
                .strong(),
        )
        .fill(egui::Color32::from_rgb(34, 139, 230))
        .min_size(egui::vec2(120.0, 32.0));
        if ui.add(save_btn).clicked() {
            ev.save = true;
        }

        if ui
            .add(egui::Button::new(tr("set-cancel")).min_size(egui::vec2(100.0, 32.0)))
            .clicked()
        {
            ev.close = true;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(tr("set-save-hint"))
                    .small()
                    .color(egui::Color32::from_gray(150)),
            );
        });
    });

    ev
}

// ---------------------------------------------------------------------------
// Appearance
// ---------------------------------------------------------------------------

fn show_appearance(
    ui: &mut Ui,
    theme: &mut Theme,
    settings: &mut AppSettings,
    ev: &mut SettingsEvents,
) {
    ui.label(egui::RichText::new(tr("set-tab-appearance")).strong());
    ui.add_space(space::XS);

    ui.horizontal(|ui| {
        ui.label(tr("set-appearance-mode"));
        let all = ThemeMode::all();
        let labels: Vec<_> = all.iter().map(|m| m.label()).collect();
        let selected = all.iter().position(|m| *m == theme.mode).unwrap_or(0);
        let (_, clicked) = segmented_control::segmented_control(ui, &labels, selected);
        if let Some(i) = clicked {
            if i != selected {
                theme.mode = all[i];
            }
        }
    });

    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-appearance-preset")).strong());
    ui.label(
        egui::RichText::new(format!(
            "{}: {}",
            tr("set-appearance-preset"),
            tr(theme.preset.label_key())
        ))
        .small()
        .color(egui::Color32::from_gray(150)),
    );
    ui.horizontal_wrapped(|ui| {
        for p in crate::theme::ThemePreset::all() {
            if button::secondary(ui, tr(p.label_key())).clicked() {
                // Explicit click only. Theme::apply never reads this
                // field, so hand-edited colours stay hand-edited.
                p.apply_to(theme);
            }
        }
    });
    ui.label(
        egui::RichText::new(tr("set-appearance-preset-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );

    ui.add_space(space::M);

    ui.horizontal(|ui| {
        ui.label(tr("set-appearance-accent"));
        for (name, rgb) in ACCENT_PRESETS {
            let color = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let selected = theme.accent == *rgb;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
            ui.painter().rect_filled(rect, 4.0, color);
            if selected {
                ui.painter().rect_stroke(
                    rect,
                    4.0,
                    egui::Stroke::new(2.0_f32, egui::Color32::WHITE),
                    egui::StrokeKind::Outside,
                );
            }
            if resp.clicked() {
                theme.accent = *rgb;
            }
            resp.on_hover_text(*name);
        }
        ui.separator();
        let mut rgb = theme.accent;
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            theme.accent = rgb;
        }
    });

    ui.add_space(space::L);

    // --- Layout ---
    ui.label(egui::RichText::new(tr("set-appearance-layout")).strong());
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.label(tr("set-appearance-layout-mode"));
        let modes = [
            caprust_core::LayoutMode::Default,
            caprust_core::LayoutMode::Modern,
        ];
        let labels: Vec<_> = modes
            .iter()
            .map(|m| tr(crate::app::layout_mode_key(*m)))
            .collect();
        let selected = modes
            .iter()
            .position(|m| *m == settings.layout)
            .unwrap_or(0);
        let (_, clicked) = segmented_control::segmented_control(ui, &labels, selected);
        if let Some(i) = clicked {
            if i != selected {
                settings.layout = modes[i];
            }
        }
    });
    ui.label(
        egui::RichText::new(match settings.layout {
            caprust_core::LayoutMode::Default => tr("set-appearance-layout-default-hint"),
            caprust_core::LayoutMode::Modern => tr("set-appearance-layout-modern-hint"),
        })
        .small()
        .color(egui::Color32::from_gray(150)),
    );

    // The dock arrangements only mean something in the dock. Showing a
    // picker that does nothing reads as broken, so it appears with the
    // mode it belongs to.
    if settings.layout == caprust_core::LayoutMode::Default {
        ui.horizontal(|ui| {
            ui.label(tr("set-appearance-layout-preset"));
            let current = settings
                .layout_preset
                .as_deref()
                .and_then(crate::dock::LayoutPreset::from_id);
            let label = current
                .map(|p| tr(p.label_key()))
                .unwrap_or_else(|| tr("menu-view-layout-my-arrangement"));
            egui::ComboBox::from_id_salt("layout_preset_combo")
                .selected_text(label)
                .width(200.0)
                .show_ui(ui, |ui| {
                    let following_saved = settings.layout_preset.is_none();
                    if ui
                        .selectable_label(following_saved, tr("menu-view-layout-my-arrangement"))
                        .clicked()
                    {
                        settings.layout_preset = None;
                        ev.layout_reset_requested = true;
                    }
                    ui.separator();
                    for p in crate::dock::LayoutPreset::all() {
                        let sel = settings.layout_preset.as_deref() == Some(p.id());
                        if ui.selectable_label(sel, tr(p.label_key())).clicked() {
                            settings.layout_preset = Some(p.id().to_string());
                            ev.layout_preset_requested = Some(p);
                        }
                    }
                });
        });
    }

    ui.add_space(space::L);

    // --- Preview ---
    ui.label(egui::RichText::new(tr("set-appearance-preview")).strong());
    ui.add_space(space::XS);
    let mut safe_zones = settings.show_safe_zones;
    if ui
        .checkbox(&mut safe_zones, tr("set-preview-safe-zones"))
        .changed()
    {
        settings.show_safe_zones = safe_zones;
    }
    ui.label(
        egui::RichText::new(tr("set-preview-safe-zones-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );

    ui.add_space(space::L);

    // --- Font ---
    ui.label(egui::RichText::new(tr("set-appearance-font")).strong());
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.label(tr("set-appearance-font-family"));
        egui::ComboBox::from_id_salt("font_family_combo")
            .selected_text(theme.font_family.label())
            .width(180.0)
            .show_ui(ui, |ui| {
                for f in crate::theme::UiFontFamily::all() {
                    ui.selectable_value(&mut theme.font_family, f, f.label());
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("set-appearance-font-scale"));
        ui.add(
            egui::Slider::new(&mut theme.font_scale, 0.8..=1.5)
                .fixed_decimals(2)
                .suffix("\u{00d7}"),
        );
        if button::ghost(ui, "1.0").clicked() {
            theme.font_scale = 1.0;
        }
    });
    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-appearance-tracks")).strong());
    ui.label(
        egui::RichText::new(tr("set-appearance-tracks-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);
    egui::Grid::new("track_colors_grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("set-appearance-track-video"));
            ui.color_edit_button_srgb(&mut theme.track_video);
            ui.end_row();
            ui.label(tr("set-appearance-track-audio"));
            ui.color_edit_button_srgb(&mut theme.track_audio);
            ui.end_row();
            ui.label(tr("set-appearance-track-captions"));
            ui.color_edit_button_srgb(&mut theme.track_captions);
            ui.end_row();
            ui.label(tr("set-appearance-track-text"));
            ui.color_edit_button_srgb(&mut theme.track_text);
            ui.end_row();
        });

    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-appearance-timeline")).strong());
    ui.add_space(space::S);
    egui::Grid::new("timeline_colors_grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("set-appearance-overlap"));
            let mut c = egui::Color32::from_rgba_unmultiplied(
                theme.overlap_shading[0],
                theme.overlap_shading[1],
                theme.overlap_shading[2],
                theme.overlap_shading[3],
            );
            if ui.color_edit_button_srgba(&mut c).changed() {
                theme.overlap_shading = [c.r(), c.g(), c.b(), c.a()];
            }
            ui.end_row();
            ui.label(tr("set-appearance-waveform"));
            ui.color_edit_button_srgb(&mut theme.waveform);
            ui.end_row();
            ui.label(tr("set-appearance-waveform-positive"));
            ui.color_edit_button_srgb(&mut theme.waveform_positive);
            ui.end_row();
            ui.label(tr("set-appearance-waveform-negative"));
            ui.color_edit_button_srgb(&mut theme.waveform_negative);
            ui.end_row();
            ui.label(tr("set-appearance-waveform-center"));
            ui.color_edit_button_srgb(&mut theme.waveform_center);
            ui.end_row();
            ui.label(tr("set-appearance-waveform-bottom"));
            switch::switch_labeled(ui, &mut settings.waveform_bottom, "");
            ui.end_row();
            ui.label(tr("set-appearance-clip-border-width"));
            ui.add(
                egui::Slider::new(&mut theme.clip_border_width, 0.5..=6.0)
                    .step_by(0.5)
                    .suffix(" px"),
            );
            ui.end_row();
            ui.label(tr("set-appearance-clip-border-color"));
            ui.horizontal(|ui| {
                let mut rgb: [u8; 3] = match theme.clip_border_override {
                    Some(v) => v,
                    // Picker starting point when on automatic: the
                    // current video-track border color.
                    None => {
                        let c = theme.clip_border_color(caprust_core::TrackKind::Video);
                        [c.r(), c.g(), c.b()]
                    }
                };
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    theme.clip_border_override = Some(rgb);
                }
                if theme.clip_border_override.is_some()
                    && ui
                        .small_button(tr("set-appearance-clip-border-auto"))
                        .clicked()
                {
                    theme.clip_border_override = None;
                }
            });
            ui.end_row();
        });

    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-appearance-playhead")).strong());
    ui.add_space(space::S);
    egui::Grid::new("playhead_grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("set-appearance-playhead-color"));
            ui.color_edit_button_srgb(&mut theme.playhead);
            ui.end_row();
            ui.label(tr("set-appearance-playhead-size"));
            ui.horizontal(|ui| {
                let all = crate::theme::PlayheadSize::all();
                let labels: Vec<_> = all.iter().map(|s| tr(s.label_key())).collect();
                let selected = all
                    .iter()
                    .position(|s| *s == theme.playhead_size)
                    .unwrap_or(0);
                let (_, clicked) = segmented_control::segmented_control(ui, &labels, selected);
                if let Some(i) = clicked {
                    if i != selected {
                        theme.playhead_size = all[i];
                    }
                }
            });
            ui.end_row();
        });

    if theme.mode == ThemeMode::Custom {
        ui.add_space(space::L);
        ui.label(egui::RichText::new(tr("set-appearance-custom")).strong());
        egui::Grid::new("custom_theme_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr("set-appearance-panel"));
                ui.color_edit_button_srgb(&mut theme.custom_panel);
                ui.end_row();
                ui.label(tr("set-appearance-window"));
                ui.color_edit_button_srgb(&mut theme.custom_window);
                ui.end_row();
                ui.label(tr("set-appearance-text"));
                ui.color_edit_button_srgb(&mut theme.custom_text);
                ui.end_row();
            });
    }

    ui.add_space(space::L);
    ui.separator();
    if button::ghost(ui, tr("set-appearance-reset")).clicked() {
        *theme = Theme::default();
    }

    ui.add_space(space::S);
    ui.horizontal(|ui| {
        if button::primary(ui, tr("set-appearance-theme-save")).clicked() {
            ev.theme_export_requested = true;
        }
        if button::secondary(ui, tr("set-appearance-theme-load")).clicked() {
            ev.theme_import_requested = true;
        }
    });
}

// ---------------------------------------------------------------------------
// AI Models
// ---------------------------------------------------------------------------

/// Outcome of rendering one model group: which (if any) Download,
/// Cancel, or Retry button was clicked this frame.
#[derive(Default)]
struct ModelGroupOutcome {
    download_requested: Option<String>,
    cancel_requested: Option<String>,
    retry_requested: Option<String>,
}

/// Returns the id of a model whose Download button was clicked this
/// frame, if any. The caller (app.rs) hands it to start_model_download;
/// this panel cannot spawn threads itself.
fn show_models(
    ui: &mut Ui,
    models: &mut ModelRegistry,
    settings: &mut AppSettings,
) -> ModelGroupOutcome {
    // Backfill registry entries added since this project was saved,
    // so a model introduced in a later build appears in Settings
    // without requiring a project reopen. Rescan right away: merged
    // entries start as NotDownloaded even when the file is on disk,
    // and the models dir may have changed in the Paths tab.
    models.merge_missing_defaults();
    models.scan_local(&settings.effective_models_dir());
    ui.label(egui::RichText::new(tr("set-models-heading")).strong());
    ui.label(
        egui::RichText::new(format!(
            "Models are downloaded on first use and stored in {}",
            settings.effective_models_dir().display()
        ))
        .small()
        .color(egui::Color32::from_gray(140)),
    );
    ui.add_space(space::M);

    let mut outcome = ModelGroupOutcome::default();

    // Captions (collapsible, multiple models)
    egui::CollapsingHeader::new(tr("set-models-captions"))
        .default_open(false)
        .show(ui, |ui| {
            outcome.merge(show_model_group(ui, models, ModelKind::Caption));
        });

    // Narration (collapsible, multiple models)
    egui::CollapsingHeader::new(tr("set-models-narration"))
        .default_open(false)
        .show(ui, |ui| {
            outcome.merge(show_model_group(ui, models, ModelKind::Narration));
        });

    // Face detection (single model, always open)
    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-models-face")).strong());
    outcome.merge(show_model_group(ui, models, ModelKind::FaceDetector));

    // Background removal (single model, always open)
    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-models-bg")).strong());
    outcome.merge(show_model_group(ui, models, ModelKind::BackgroundRemover));

    // SCRFD detector (single model, always open)
    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-models-scrfd")).strong());
    outcome.merge(show_model_group(ui, models, ModelKind::ScrfdDetector));

    // AI Enhance (single model, always open)
    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-models-enhance")).strong());
    outcome.merge(show_model_group(ui, models, ModelKind::Enhancer));

    // Object Segmentation (single model, always open)
    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-models-segmenter")).strong());
    outcome.merge(show_model_group(ui, models, ModelKind::Segmenter));

    // AI Inpainting (single model, always open)
    ui.add_space(space::L);
    ui.label(egui::RichText::new(tr("set-models-inpainter")).strong());
    outcome.merge(show_model_group(ui, models, ModelKind::Inpainter));

    // AI inference backend (CPU / CUDA / DirectML / Auto / External CUDA / External DirectML)
    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-ai-backend-heading")).strong());
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        ui.label(tr("set-ai-backend-label"));
        let mut backends: Vec<(&str, String)> = vec![
            ("auto", tr("set-ai-backend-auto")),
            ("cpu", tr("set-ai-backend-cpu")),
        ];
        // Built-in GPU backends are always listed (they fall back to CPU if unavailable).
        backends.push(("cuda", tr("set-ai-backend-cuda")));
        backends.push(("directml", tr("set-ai-backend-directml")));
        // External backends only appear when the plugin is actually installed.
        if gpu_plugin::cuda_binary_path().is_some() {
            backends.push(("external-cuda", tr("set-ai-backend-external-cuda")));
        }
        if gpu_plugin::directml_binary_path().is_some() {
            backends.push(("external-directml", tr("set-ai-backend-external-directml")));
        }
        let selected = backends
            .iter()
            .position(|(v, _)| *v == settings.ai_inference_backend)
            .unwrap_or(0);
        let labels: Vec<_> = backends.iter().map(|(_, l)| l.clone()).collect();
        let (_, clicked) = segmented_control::segmented_control(ui, &labels, selected);
        if let Some(i) = clicked {
            if i != selected {
                settings.ai_inference_backend = backends[i].0.to_string();
            }
        }
    });
    ui.label(
        egui::RichText::new(if settings.ai_inference_backend.starts_with("external") {
            tr("set-ai-backend-external-hint")
        } else {
            tr("set-ai-backend-hint")
        })
        .small()
        .color(egui::Color32::from_gray(140)),
    );

    outcome
}

impl ModelGroupOutcome {
    fn merge(&mut self, other: ModelGroupOutcome) {
        // First non-None wins for each field; only one model group can
        // realistically have an actionable button per frame anyway.
        self.download_requested = self.download_requested.take().or(other.download_requested);
        self.cancel_requested = self.cancel_requested.take().or(other.cancel_requested);
        self.retry_requested = self.retry_requested.take().or(other.retry_requested);
    }
}

/// Returns the outcome of rendering one model row: which (if any)
/// Download, Cancel, or Retry button was clicked this frame. Does not
/// mutate `status` itself -- the real downloader in app.rs owns the
/// state transition (see the note in the NotDownloaded arm).
fn show_model_group(ui: &mut Ui, models: &mut ModelRegistry, kind: ModelKind) -> ModelGroupOutcome {
    let ids: Vec<String> = models
        .models
        .iter()
        .filter(|m| m.kind == kind)
        .map(|m| m.id.clone())
        .collect();

    let mut outcome = ModelGroupOutcome::default();
    for id in ids {
        let Some(m) = models.models.iter_mut().find(|m| m.id == id) else {
            continue;
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&m.name).strong());
                        ui.label(
                            egui::RichText::new(format!("· {} MB · {}", m.size_mb, m.language))
                                .small()
                                .color(egui::Color32::from_gray(140)),
                        );
                    });
                    ui.label(
                        egui::RichText::new(&m.description)
                            .small()
                            .color(egui::Color32::from_gray(170)),
                    );
                });

                ui.with_layout(
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| match m.status {
                        ModelStatus::NotDownloaded => {
                            if button::primary(ui, tr("set-models-download")).clicked() {
                                // Only report the click. Flipping status
                                // here used to leave the button gone and
                                // a fake 0% progress bar behind, because
                                // nothing actually started a download.
                                // start_model_download in app.rs owns
                                // the state transition now.
                                outcome.download_requested = Some(id.clone());
                            }
                        }
                        ModelStatus::Downloading => {
                            ui.add(
                                egui::ProgressBar::new(m.progress)
                                    .desired_width(120.0)
                                    .show_percentage(),
                            );
                            if button::secondary(ui, "✕").clicked() {
                                outcome.cancel_requested = Some(id.clone());
                            }
                        }
                        ModelStatus::Ready => {
                            switch::switch_labeled(ui, &mut m.enabled, tr("set-models-enabled"));
                        }
                        ModelStatus::Error => {
                            ui.label(
                                egui::RichText::new("Error")
                                    .color(egui::Color32::from_rgb(230, 90, 90)),
                            );
                            if button::secondary(ui, tr("set-models-retry")).clicked() {
                                outcome.retry_requested = Some(id.clone());
                            }
                        }
                    },
                );
            });
        });
    }
    outcome
}

// ---------------------------------------------------------------------------
// Shortcuts
// ---------------------------------------------------------------------------

fn show_shortcuts(ui: &mut Ui, enable_shortcuts: &mut bool) {
    ui.label(egui::RichText::new(tr("set-shortcuts-heading")).strong());
    ui.add_space(space::S);
    switch::switch_labeled(ui, enable_shortcuts, tr("set-shortcuts-enable"));
    ui.add_space(space::M_PLUS);

    egui::Grid::new("kbd_shortcuts")
        .num_columns(2)
        .spacing([20.0, 6.0])
        .show(ui, |ui| {
            ui.label("R");
            ui.label("Reverse selected clip");
            ui.end_row();
            ui.label("H");
            ui.label("Mirror horizontally");
            ui.end_row();
            ui.label("V");
            ui.label("Mirror vertically");
            ui.end_row();
            ui.label("Ctrl+A");
            ui.label("Select all clips");
            ui.end_row();
            ui.label("Delete");
            ui.label("Delete selected clip");
            ui.end_row();
            ui.label("S");
            ui.label("Split at playhead");
            ui.end_row();
        });
}

// ---------------------------------------------------------------------------
// Language
// ---------------------------------------------------------------------------

fn show_language(ui: &mut Ui, language: &mut String) {
    ui.label(egui::RichText::new(tr("set-language-heading")).strong());
    ui.add_space(space::S);
    ui.label(
        egui::RichText::new(tr("set-language-applied"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::M);

    let current_name = caprust_i18n::LANGUAGES
        .iter()
        .find(|(c, _)| c == language)
        .map(|(_, n)| *n)
        .unwrap_or("English");

    egui::ComboBox::from_id_salt("language_picker")
        .selected_text(current_name)
        .width(200.0)
        .show_ui(ui, |ui| {
            for (code, name) in caprust_i18n::LANGUAGES {
                ui.selectable_value(language, code.to_string(), *name);
            }
        });
}

// ---------------------------------------------------------------------------
// Paths (models dir + ffmpeg)
// ---------------------------------------------------------------------------

fn show_paths(
    ui: &mut Ui,
    settings: &mut AppSettings,
    status: &mut FfmpegStatus,
    ev: &mut SettingsEvents,
    remote_pair_code: Option<&str>,
    cache_size: Option<u64>,
) {
    ui.label(egui::RichText::new(tr("set-paths-models")).strong());
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut settings.models_dir)
                .desired_width(360.0)
                .hint_text("Where AI models are stored…"),
        );
        if button::secondary(ui, tr("new-button-browse")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                settings.models_dir = dir.to_string_lossy().to_string();
            }
        }
        // AI model download: u2netp for reframe / background / face
        let model_file = std::path::Path::new(&settings.models_dir).join("u2netp.onnx");
        if !model_file.is_file() && button::primary(ui, tr("set-models-download")).clicked() {
            let dst = settings.models_dir.clone();
            std::thread::spawn(move || {
                let _ = std::fs::create_dir_all(&dst);
                let _ = std::fs::write(
                    std::path::Path::new(&dst).join("u2netp.onnx"),
                    ureq::get("https://github.com/xuebinqin/U-2-Net/raw/master/models/u2netp.onnx")
                        .call()
                        .map(|r| {
                            let mut b = Vec::new();
                            std::io::copy(&mut r.into_reader(), &mut std::io::Cursor::new(&mut b))
                                .ok();
                            b
                        })
                        .unwrap_or_default(),
                );
            });
            ui.label(tr("set-models-download-started"));
        }
    });

    ui.add_space(space::XL);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-cache-title")).strong());
    ui.horizontal(|ui| {
        ui.label(tr("set-cache-size"));
        let size_txt = cache_size
            .map(caprust_core::cache::format_size)
            .unwrap_or_else(|| "—".to_string());
        ui.label(egui::RichText::new(size_txt).strong());
    });
    let mut autoclean = settings.auto_clean_cache;
    if ui
        .checkbox(&mut autoclean, tr("set-cache-autoclean"))
        .changed()
    {
        settings.auto_clean_cache = autoclean;
    }
    ui.label(
        egui::RichText::new(tr("set-cache-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );

    ui.add_space(space::XL);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-paths-captures")).strong());
    ui.label(
        egui::RichText::new(tr("set-paths-captures-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);

    egui::Grid::new("capture_folders")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("set-paths-screenshots"));
            ui.horizontal(|ui| {
                let mut d = settings.screenshots_dir.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-paths-folder-auto")),
                    )
                    .changed()
                {
                    settings.screenshots_dir = if d.trim().is_empty() { None } else { Some(d) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        settings.screenshots_dir = Some(dir.to_string_lossy().to_string());
                    }
                }
                if settings.screenshots_dir.is_some()
                    && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear"))
                        .clicked()
                {
                    settings.screenshots_dir = None;
                }
            });
            ui.end_row();

            ui.label(tr("set-paths-recordings"));
            ui.horizontal(|ui| {
                let mut d = settings.recordings_dir.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-paths-folder-auto")),
                    )
                    .changed()
                {
                    settings.recordings_dir = if d.trim().is_empty() { None } else { Some(d) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        settings.recordings_dir = Some(dir.to_string_lossy().to_string());
                    }
                }
                if settings.recordings_dir.is_some()
                    && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear"))
                        .clicked()
                {
                    settings.recordings_dir = None;
                }
            });
            ui.end_row();

            ui.label(tr("set-paths-voice-recordings"));
            ui.horizontal(|ui| {
                let mut d = settings.voice_recordings_dir.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-paths-voice-folder-auto")),
                    )
                    .changed()
                {
                    settings.voice_recordings_dir =
                        if d.trim().is_empty() { None } else { Some(d) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        settings.voice_recordings_dir = Some(dir.to_string_lossy().to_string());
                    }
                }
                if settings.voice_recordings_dir.is_some()
                    && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear"))
                        .clicked()
                {
                    settings.voice_recordings_dir = None;
                }
            });
            ui.end_row();

            ui.label(tr("set-paths-camera-recordings"));
            ui.horizontal(|ui| {
                let mut d = settings.camera_recordings_dir.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-paths-camera-folder-auto")),
                    )
                    .changed()
                {
                    settings.camera_recordings_dir =
                        if d.trim().is_empty() { None } else { Some(d) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        settings.camera_recordings_dir = Some(dir.to_string_lossy().to_string());
                    }
                }
                if settings.camera_recordings_dir.is_some()
                    && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear"))
                        .clicked()
                {
                    settings.camera_recordings_dir = None;
                }
            });
            ui.end_row();

            ui.label(tr("set-camera-device"));
            ui.horizontal(|ui| {
                let mut d = settings.camera_device.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-camera-device-hint")),
                    )
                    .changed()
                {
                    settings.camera_device = if d.trim().is_empty() { None } else { Some(d) };
                }
            });
            ui.end_row();

            ui.label(tr("set-paths-luts"));
            ui.horizontal(|ui| {
                let mut d = settings.lut_cache_dir.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-paths-folder-auto")),
                    )
                    .changed()
                {
                    settings.lut_cache_dir = if d.trim().is_empty() { None } else { Some(d) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        settings.lut_cache_dir = Some(dir.to_string_lossy().to_string());
                    }
                }
                if settings.lut_cache_dir.is_some()
                    && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear"))
                        .clicked()
                {
                    settings.lut_cache_dir = None;
                }
            });
            ui.end_row();

            ui.label(tr("set-paths-clap"));
            ui.horizontal(|ui| {
                let mut d = settings.clap_dir.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut d)
                            .desired_width(280.0)
                            .hint_text(tr("set-paths-folder-auto")),
                    )
                    .changed()
                {
                    settings.clap_dir = if d.trim().is_empty() { None } else { Some(d) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        settings.clap_dir = Some(dir.to_string_lossy().to_string());
                    }
                }
                if settings.clap_dir.is_some()
                    && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear"))
                        .clicked()
                {
                    settings.clap_dir = None;
                }
            });
            ui.end_row();
        });

    ui.add_space(space::XL);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-paths-ffmpeg")).strong());
    ui.label(
        egui::RichText::new(tr("set-paths-ffmpeg-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);

    egui::Grid::new("ffmpeg_paths")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label("ffmpeg");
            ui.horizontal(|ui| {
                let mut p = settings.ffmpeg_path.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut p)
                            .desired_width(280.0)
                            .hint_text("auto"),
                    )
                    .changed()
                {
                    settings.ffmpeg_path = if p.trim().is_empty() { None } else { Some(p) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_file() {
                        settings.ffmpeg_path = Some(f.to_string_lossy().to_string());
                    }
                }
            });
            ui.end_row();

            ui.label("ffprobe");
            ui.horizontal(|ui| {
                let mut p = settings.ffprobe_path.clone().unwrap_or_default();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut p)
                            .desired_width(280.0)
                            .hint_text("auto"),
                    )
                    .changed()
                {
                    settings.ffprobe_path = if p.trim().is_empty() { None } else { Some(p) };
                }
                if button::secondary(ui, tr("new-button-browse")).clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_file() {
                        settings.ffprobe_path = Some(f.to_string_lossy().to_string());
                    }
                }
            });
            ui.end_row();
        });

    ui.add_space(space::M);
    ui.horizontal(|ui| {
        if button::secondary(ui, tr("set-paths-detect")).clicked() {
            *status = detect_ffmpeg(settings);
        }
        ui.separator();
        match (&status.ffmpeg, &status.ffprobe) {
            (Some(_), Some(_)) => {
                ui.label(
                    egui::RichText::new(tr("set-paths-detected"))
                        .color(egui::Color32::from_rgb(80, 200, 120)),
                );
            }
            (Some(_), None) => {
                ui.label(
                    egui::RichText::new(tr("set-paths-partial"))
                        .color(egui::Color32::from_rgb(230, 180, 90)),
                );
            }
            (None, Some(_)) => {
                ui.label(
                    egui::RichText::new(tr("set-paths-partial"))
                        .color(egui::Color32::from_rgb(230, 180, 90)),
                );
            }
            (None, None) => {
                ui.label(
                    egui::RichText::new(tr("set-paths-not-detected"))
                        .color(egui::Color32::from_rgb(230, 90, 90)),
                );
            }
        }
    });

    if let (Some(p), _) = (&status.ffmpeg, &status.ffprobe) {
        ui.add_space(space::S);
        ui.label(
            egui::RichText::new(p)
                .small()
                .monospace()
                .color(egui::Color32::from_gray(140)),
        );
    }

    ui.add_space(space::XL);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-backup-heading")).strong());
    ui.label(
        egui::RichText::new(tr("set-backup-sync-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::XS);
    ui.horizontal(|ui| {
        let mut f = settings.sync_folder.clone().unwrap_or_default();
        if ui
            .add(
                egui::TextEdit::singleline(&mut f)
                    .desired_width(280.0)
                    .hint_text(tr("set-backup-sync-none")),
            )
            .changed()
        {
            settings.sync_folder = if f.trim().is_empty() { None } else { Some(f) };
        }
        if button::secondary(ui, tr("new-button-browse")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                settings.sync_folder = Some(dir.to_string_lossy().to_string());
            }
        }
        if settings.sync_folder.is_some()
            && button::icon(ui, egui_phosphor::regular::X, &tr("set-backup-sync-clear")).clicked()
        {
            settings.sync_folder = None;
        }
    });
    if let Some(ts) = settings.last_synced_at {
        ui.add_space(space::XXS);
        ui.label(
            egui::RichText::new(format!("{} {}", tr("set-backup-sync-last"), ts))
                .small()
                .color(egui::Color32::from_gray(150)),
        );
    } else if settings.sync_path().is_some() {
        ui.add_space(space::XXS);
        ui.label(
            egui::RichText::new(tr("set-backup-sync-never"))
                .small()
                .color(egui::Color32::from_gray(150)),
        );
    }
    ui.add_space(space::M);
    ui.label(
        egui::RichText::new(tr("set-backup-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        if button::primary(ui, tr("set-backup-export")).clicked() {
            ev.export_requested = true;
        }
        if button::secondary(ui, tr("set-backup-import")).clicked() {
            ev.import_requested = true;
        }
    });

    ui.add_space(space::XL);
    ui.separator();
    show_remote_control(ui, settings, ev, remote_pair_code);
}

/// Remote control: a phone driving this open session over MCP.
///
/// Loopback only. Opening the port to the network is a separate,
/// deliberate action because there is no authentication yet.
fn show_remote_control(
    ui: &mut Ui,
    settings: &mut AppSettings,
    ev: &mut SettingsEvents,
    remote_pair_code: Option<&str>,
) {
    ui.label(egui::RichText::new(tr("set-remote-header")).strong());
    ui.label(
        egui::RichText::new(tr("set-remote-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::S);

    // The checkbox must never be disabled. An earlier version passed
    // `enabled` -- its own current value -- as the enable flag, so an
    // unchecked box was greyed out and could never be ticked, and the
    // port field below it stayed disabled for the same reason. The
    // control that turns a feature on is the one thing that can never
    // depend on that feature already being on.
    let mut enabled = settings.remote_control_enabled;
    if ui.checkbox(&mut enabled, tr("set-remote-enable")).changed() {
        settings.remote_control_enabled = enabled;
    }

    ui.add_space(space::S);
    let mut lan = settings.remote_control_lan;
    if ui
        .checkbox(&mut lan, tr("set-remote-lan"))
        .on_hover_text(tr("set-remote-lan-hint"))
        .changed()
    {
        settings.remote_control_lan = lan;
    }

    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.label(tr("set-remote-port"));
        ui.add_enabled(
            settings.remote_control_enabled,
            egui::DragValue::new(&mut settings.remote_control_port)
                .range(1024..=65535)
                .fixed_decimals(0),
        );
    });

    if settings.remote_control_enabled {
        let port = settings.remote_control_port;
        if settings.remote_control_lan {
            // Show the address to type, not 0.0.0.0. A phone cannot
            // connect to a wildcard, and typing it is the single most
            // likely reason a first attempt fails.
            match local_ip_address::local_ip() {
                Ok(ip) => ui.label(
                    egui::RichText::new(format!("{} {ip}:{port}", tr("set-remote-type-on-phone")))
                        .small()
                        .monospace()
                        .color(egui::Color32::from_rgb(120, 200, 140)),
                ),
                Err(e) => ui.label(
                    egui::RichText::new(format!("{}: {e}", tr("set-remote-no-ip")))
                        .small()
                        .color(egui::Color32::from_rgb(220, 140, 120)),
                ),
            };
        } else {
            ui.label(
                egui::RichText::new(format!("{} 127.0.0.1:{port}", tr("set-remote-listen")))
                    .small()
                    .monospace()
                    .color(egui::Color32::from_gray(150)),
            );
        }

        ui.add_space(space::S);
        if let Some(code) = remote_pair_code {
            ui.label(
                egui::RichText::new(format!("{} {code}", tr("set-remote-code")))
                    .size(26.0)
                    .monospace()
                    .color(egui::Color32::from_rgb(255, 200, 80)),
            );
            ui.label(
                egui::RichText::new(tr("set-remote-code-hint"))
                    .small()
                    .color(egui::Color32::from_gray(150)),
            );
        } else if settings.remote_control_token.is_some() {
            ui.label(
                egui::RichText::new(tr("set-remote-paired"))
                    .small()
                    .color(egui::Color32::from_rgb(120, 200, 140)),
            );
        } else {
            ui.label(
                egui::RichText::new(tr("set-remote-unpaired"))
                    .small()
                    .color(egui::Color32::from_gray(150)),
            );
        }

        ui.add_space(space::S);
        ui.horizontal(|ui| {
            if button::secondary(ui, tr("set-remote-new-code")).clicked() {
                ev.remote_pair_requested = true;
            }
            if button::secondary(ui, tr("set-remote-revoke")).clicked() {
                ev.remote_revoke_requested = true;
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Audio tab
// ---------------------------------------------------------------------------

fn show_audio(ui: &mut Ui, settings: &mut AppSettings) {
    ui.label(egui::RichText::new(tr("set-tab-audio")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("set-audio-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::L);

    ui.horizontal(|ui| {
        // Mute toggle on the left, matching the transport bar order.
        let mute_label = if settings.muted {
            tr("set-audio-unmute")
        } else {
            tr("set-audio-mute")
        };
        if chip::chip(ui, mute_label, settings.muted).clicked() {
            settings.muted = !settings.muted;
        }

        ui.separator();

        // Master volume slider. Disabled while muted (visual cue only;
        // the value is preserved so unmuting restores the previous level).
        ui.add_enabled_ui(!settings.muted, |ui| {
            ui.label(tr("set-audio-volume"));
            let slider =
                egui::Slider::new(&mut settings.master_volume, 0.0..=1.0).show_value(false);
            ui.add_sized([200.0, 20.0], slider);

            // Show as integer percent so the user sees a stable value.
            let pct = (settings.master_volume * 100.0).round() as i32;
            ui.label(format!("{pct}%"));
        });
    });

    ui.add_space(space::M);
    ui.label(
        egui::RichText::new(tr("set-audio-preview-only"))
            .small()
            .italics()
            .color(egui::Color32::from_gray(130)),
    );
}

/// Autosave intervals offered in Settings. `0` means off. Values
/// outside this list are still honored (the user can type one), they
/// just render as their raw number.
const AUTOSAVE_PRESETS: &[u64] = &[0, 1, 5, 15, 30, 60];

/// Requests applied per frame by the remote-control bridge.
///
/// A client that floods the socket must not be able to turn one frame
/// into unbounded work and stall the render loop. The remainder is
/// picked up on the next frame.
pub const REMOTE_MAX_PER_FRAME: usize = 16;

/// A row in the autosave interval dropdown.
#[derive(Clone, Copy, PartialEq)]
enum IntervalRow {
    /// One of the fixed presets; 0 means off.
    Preset(u64),
    /// The hand-typed interval, edited by the spinner below.
    Custom,
}

// Persistent draft value for the Custom spinner. Lives in a thread-local
// so it survives frame-to-frame while the user types. Initialised from
// settings when Custom becomes active; otherwise left alone so typing
// isn't wiped on the next frame.
thread_local! {
    static DRAFT_CUSTOM_MINS: std::cell::RefCell<u64> = const { std::cell::RefCell::new(5) };
    static DRAFT_CUSTOM_ACTIVE: std::cell::RefCell<bool> = const { std::cell::RefCell::new(false) };
}

fn show_autosave(ui: &mut Ui, settings: &mut AppSettings, autosave_applied: &mut Option<u64>) {
    ui.label(egui::RichText::new(tr("set-tab-autosave")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("set-autosave-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::M_PLUS);

    let current = settings.autosave_minutes.unwrap_or(0);
    let is_custom =
        settings.autosave_custom || (current > 0 && !AUTOSAVE_PRESETS.contains(&current));
    // What the Custom row would apply, so its label is never empty
    // even while the interval is still "off".
    let custom_value = if current == 0 { 5 } else { current };

    // Persistent draft value for the Custom spinner. Lives in a thread-local
    // so it survives frame-to-frame while the user types. Initialised from
    // settings when Custom becomes active; otherwise left alone so typing
    // isn't wiped on the next frame.
    DRAFT_CUSTOM_MINS.with(|cell| {
        DRAFT_CUSTOM_ACTIVE.with(|active| {
            let mut mins = cell.borrow_mut();
            let mut act = active.borrow_mut();
            if is_custom && !*act {
                *mins = settings.autosave_minutes.unwrap_or(5);
                *act = true;
            } else if !is_custom {
                *act = false;
            }
        });
    });

    let label_for = |row: IntervalRow| -> String {
        match row {
            IntervalRow::Custom => tr_with(
                "set-autosave-custom-row",
                &[("v", &custom_value.to_string())],
            ),
            IntervalRow::Preset(0) => tr("set-autosave-off"),
            IntervalRow::Preset(m) => tr_with("set-autosave-interval", &[("v", &m.to_string())]),
        }
    };
    let mut selected_row = if is_custom {
        IntervalRow::Custom
    } else {
        IntervalRow::Preset(current)
    };

    // Custom is listed below the presets on every open. It used to be
    // added only once the stored value was already off-preset, so
    // there was no way to reach it from the UI at all.
    let mut rows: Vec<IntervalRow> = AUTOSAVE_PRESETS
        .iter()
        .map(|&m| IntervalRow::Preset(m))
        .collect();
    rows.push(IntervalRow::Custom);

    egui::ComboBox::from_id_salt("autosave_interval")
        .selected_text(label_for(selected_row))
        .width(180.0)
        .show_ui(ui, |ui| {
            for row in rows {
                let label = label_for(row);
                if ui.selectable_value(&mut selected_row, row, label).clicked() {
                    match row {
                        IntervalRow::Preset(m) => {
                            settings.autosave_minutes = Some(m);
                            settings.autosave_custom = false;
                        }
                        IntervalRow::Custom => {
                            settings.autosave_custom = true;
                            if settings.autosave_minutes.unwrap_or(0) == 0 {
                                settings.autosave_minutes = Some(5);
                            }
                        }
                    }
                    // Say so on screen. A preset click used to produce
                    // no visible change, which is how this control came
                    // to be reported as dead.
                    *autosave_applied = Some(settings.autosave_minutes.unwrap_or(0));
                }
            }
        });

    // The spinner is the custom entry's editor, so it is only
    // meaningful once Custom has been picked.
    let spinner_enabled = is_custom;
    ui.horizontal(|ui| {
        ui.label(tr("set-autosave-custom"));
        DRAFT_CUSTOM_MINS.with(|cell| {
            ui.add_enabled(
                spinner_enabled,
                egui::DragValue::new(&mut *cell.borrow_mut())
                    .range(1..=240)
                    .suffix(" min"),
            )
            .on_hover_text(tr("set-autosave-custom-hint"));
        });
        if ui
            .add_enabled(spinner_enabled, egui::Button::new(tr("set-autosave-set")))
            .clicked()
        {
            let draft = DRAFT_CUSTOM_MINS.with(|c| *c.borrow());
            settings.autosave_minutes = Some(draft);
            settings.autosave_custom = true;
            // Nothing on screen changes otherwise, so the user had no
            // way to tell whether the click registered.
            *autosave_applied = Some(draft);
        }
    });

    // The confirmation covers a preset click too, not just the custom
    // spinner, so any selection is visibly acknowledged.
    if let Some(mins) = *autosave_applied {
        let msg = if mins == 0 {
            tr("set-autosave-off")
        } else {
            tr_with("set-autosave-applied", &[("v", &mins.to_string())])
        };
        ui.label(
            egui::RichText::new(msg)
                .small()
                .color(egui::Color32::from_rgb(120, 200, 140)),
        );
    }

    ui.add_space(space::M);
    if chip::chip(ui, tr("set-autosave-restore"), settings.autosave_recovery).clicked() {
        settings.autosave_recovery = !settings.autosave_recovery;
    }
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("set-autosave-location"))
            .small()
            .italics()
            .color(egui::Color32::from_gray(130)),
    );
}

/// Supported languages for the translation feature. Source allows
/// "auto" so MyMemory can pick; target must be concrete.
const TRANSLATE_SOURCE_LANGS: &[&str] = &["auto", "en", "hr", "de", "fr", "es", "it"];
const TRANSLATE_TARGET_LANGS: &[&str] = &["en", "hr", "de", "fr", "es", "it"];

fn show_translation(ui: &mut Ui, settings: &mut AppSettings) {
    ui.label(egui::RichText::new(tr("set-tab-translation")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("set-translation-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::M_PLUS);

    ui.horizontal(|ui| {
        ui.label(tr("set-translation-source"));
        egui::ComboBox::from_id_salt("translate_source")
            .selected_text(&settings.translate_source_lang)
            .width(100.0)
            .show_ui(ui, |ui| {
                for code in TRANSLATE_SOURCE_LANGS {
                    ui.selectable_value(
                        &mut settings.translate_source_lang,
                        (*code).to_string(),
                        *code,
                    );
                }
            });
    });

    ui.add_space(space::XS);

    ui.horizontal(|ui| {
        ui.label(tr("set-translation-target"));
        egui::ComboBox::from_id_salt("translate_target")
            .selected_text(&settings.translate_target_lang)
            .width(100.0)
            .show_ui(ui, |ui| {
                for code in TRANSLATE_TARGET_LANGS {
                    ui.selectable_value(
                        &mut settings.translate_target_lang,
                        (*code).to_string(),
                        *code,
                    );
                }
            });
    });

    ui.add_space(space::L);
    ui.label(
        egui::RichText::new(tr("set-translation-privacy"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::XS);
    ui.label(egui::RichText::new(tr("set-translation-email")).strong());
    ui.label(
        egui::RichText::new(tr("set-translation-email-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::XS);
    let mut email = settings.translate_email.clone().unwrap_or_default();
    if ui
        .add(
            egui::TextEdit::singleline(&mut email)
                .desired_width(280.0)
                .hint_text("(optional)"),
        )
        .changed()
    {
        settings.translate_email = if email.trim().is_empty() {
            None
        } else {
            Some(email.clone())
        };
    }

    ui.add_space(space::L);
    ui.separator();
    ui.add_space(space::S);
    ui.label(
        egui::RichText::new(tr("set-translation-provider-note"))
            .small()
            .italics()
            .color(egui::Color32::from_gray(130)),
    );
}

// ---------------------------------------------------------------------------
// About tab
// ---------------------------------------------------------------------------

/// Build identity: version + commit so a screenshot of this tab always
/// tells which binary is under test.
fn show_about(ui: &mut Ui, settings: &mut AppSettings) {
    ui.label(egui::RichText::new(tr("set-tab-about")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("about-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    ui.add_space(space::M);

    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let build = format!(
        "{profile} / {}-{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    egui::Grid::new("about_grid")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr("about-version"));
            ui.label(egui::RichText::new(env!("CARGO_PKG_VERSION")).monospace());
            ui.end_row();
            ui.label(tr("about-commit"));
            ui.label(
                egui::RichText::new(option_env!("CAPRUST_COMMIT").unwrap_or("unknown")).monospace(),
            );
            ui.end_row();
            ui.label(tr("about-build"));
            ui.label(egui::RichText::new(build).monospace());
            ui.end_row();
            ui.label(tr("about-author"));
            ui.label("Domica / CapRust contributors");
            ui.end_row();
            ui.label(tr("about-license"));
            ui.label("MIT");
            ui.end_row();
        });

    // Logs live here (moved from Appearance): diagnostics belong with
    // the build identity above, not with theme colors.
    ui.add_space(space::L);
    ui.separator();

    // The guided tips are a one-time thing. Putting the button here
    // means the user can ask for them again -- a beta tester who
    // skipped them, or a new user who closed them by accident.
    ui.label(egui::RichText::new(tr("tour-title")).strong());
    ui.label(
        egui::RichText::new(tr("settings-show-tips-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    if button::secondary(ui, tr("settings-show-tips")).clicked() {
        settings.tour_completed = false;
        settings.welcome_seen = true;
    }

    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-appearance-logs")).strong());
    ui.label(
        egui::RichText::new(tr("set-appearance-logs-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
    if button::secondary(ui, tr("set-appearance-open-logs")).clicked() {
        let dir = logs_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = open::that(&dir) {
            tracing::warn!("open logs dir: {e}");
        }
    }

    // Motion accessibility lives with the appearance controls. It is an
    // AppSettings field, not part of Theme, so exporting or importing a
    // theme never changes it.
    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-appearance-motion")).strong());
    switch::switch_labeled(
        ui,
        &mut settings.reduce_motion,
        tr("set-appearance-reduce-motion"),
    );
    ui.label(
        egui::RichText::new(tr("set-appearance-reduce-motion-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );

    // Update checks live here too: version-related, next to the
    // version/commit identity.
    ui.add_space(space::L);
    ui.separator();
    ui.label(egui::RichText::new(tr("set-appearance-updates")).strong());
    switch::switch_labeled(
        ui,
        &mut settings.check_for_updates,
        tr("set-appearance-check-updates"),
    );
    ui.label(
        egui::RichText::new(tr("set-appearance-updates-hint"))
            .small()
            .color(egui::Color32::from_gray(150)),
    );
}

/// Where the app writes its log files. Duplicated from the app
/// crate so the Settings dialog can open the folder without
/// depending on the binary.
fn logs_dir() -> std::path::PathBuf {
    let base = std::env::var("APPDATA")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    std::path::Path::new(&base).join("CapRust").join("logs")
}

// ---------------------------------------------------------------------------
// GPU plugin management (Settings -> GPU)
// ---------------------------------------------------------------------------

/// GPU plugin management panel: Settings -> GPU.
///
/// Shows install status for CUDA and DirectML plugins and download
/// buttons. The actual download runs in app.rs (this panel cannot
/// spawn threads), so it reports `gpu_download_requested` and lets
/// the app layer own the background thread and status transitions.
fn show_gpu(
    ui: &mut Ui,
    _settings: &mut AppSettings,
    ev: &mut SettingsEvents,
    status: &SettingsStatus,
) {
    ui.label(egui::RichText::new(tr("set-gpu-heading")).strong());
    ui.add_space(space::XS);
    ui.label(
        egui::RichText::new(tr("set-gpu-hint"))
            .small()
            .color(egui::Color32::from_gray(140)),
    );
    ui.add_space(space::M);

    // Detected hardware info
    if let Some(backend) = status.detected_gpu_backend {
        let detected_label = match backend {
            caprust_media_io::inference_backend::BackendType::Cuda => tr("set-gpu-detected-cuda"),
            caprust_media_io::inference_backend::BackendType::DirectML => {
                tr("set-gpu-detected-directml")
            }
            caprust_media_io::inference_backend::BackendType::Cpu => tr("set-gpu-detected-cpu"),
            _ => tr("set-gpu-detected-unknown"),
        };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("set-gpu-detected")).strong());
            ui.label(egui::RichText::new(detected_label).monospace());
        });
        ui.add_space(space::M);
    }

    // CUDA plugin row
    let cuda_label = tr("set-gpu-provider-cuda");
    let cuda_hint = tr("set-gpu-cuda-hint");
    show_gpu_provider_row(
        ui,
        "cuda",
        &cuda_label,
        &cuda_hint,
        caprust_media_io::inference_backend::has_builtin_cuda(),
        ev,
    );

    ui.add_space(space::L);

    // DirectML plugin row
    let dml_label = tr("set-gpu-provider-directml");
    let dml_hint = tr("set-gpu-directml-hint");
    show_gpu_provider_row(
        ui,
        "directml",
        &dml_label,
        &dml_hint,
        caprust_media_io::inference_backend::has_builtin_directml(),
        ev,
    );

    ui.add_space(space::L);
    ui.separator();
    ui.label(
        egui::RichText::new(tr("set-ai-backend-external-hint"))
            .small()
            .color(egui::Color32::from_gray(140)),
    );
}

/// Renders one GPU provider row: label, hint, status, download button.
///
/// `has_builtin` indicates whether this provider is compiled into the
/// running EXE. When true, no external plugin download is offered.
fn show_gpu_provider_row(
    ui: &mut Ui,
    provider: &str,
    label: &str,
    hint: &str,
    has_builtin: bool,
    ev: &mut SettingsEvents,
) {
    let installed = match provider {
        "cuda" => gpu_plugin::cuda_binary_path().is_some(),
        "directml" => gpu_plugin::directml_binary_path().is_some(),
        _ => false,
    };

    let bin_path = match provider {
        "cuda" => gpu_plugin::cuda_binary_path(),
        "directml" => gpu_plugin::directml_binary_path(),
        _ => None,
    };

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).strong());
            ui.label(
                egui::RichText::new(hint)
                    .small()
                    .color(egui::Color32::from_gray(140)),
            );
        });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if has_builtin {
                ui.label(
                    egui::RichText::new(tr("set-gpu-status-builtin"))
                        .color(egui::Color32::from_rgb(80, 200, 120)),
                );
            } else if installed {
                ui.label(
                    egui::RichText::new(tr("set-gpu-status-installed"))
                        .color(egui::Color32::from_rgb(80, 200, 120)),
                );
                if let Some(p) = bin_path {
                    ui.label(
                        egui::RichText::new(p.to_string_lossy().to_string())
                            .small()
                            .monospace()
                            .color(egui::Color32::from_gray(140)),
                    );
                }
            } else if button::primary(ui, tr("set-gpu-download")).clicked() {
                ev.gpu_download_requested = Some(provider.to_string());
            }
        });
    });
}
