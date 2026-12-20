//! Modal dialog for camera overlays.
//!
//! Opened by the camera icon in the timeline toolbar. Two independent
//! paths share one destination: importing an already recorded video, or
//! recording a live device/stream and inserting the finished take. Both
//! end up as one video clip with an `OverlayPlacement`, so preview and
//! export do not need a live socket input.

use crate::i18n_helper::tr;
use crate::theme::tokens::space;
use crate::widgets::button;
use egui::{Align2, Color32, RichText};

#[derive(Default)]
pub struct CameraInputState {
    pub open: bool,
    pub recording: bool,
    /// Wall-clock length of the current take, set by the app each frame.
    pub record_elapsed_ms: Option<u64>,
    /// Device name, path or stream URL. Empty = platform default.
    pub device: String,
}

#[derive(Default)]
pub struct CameraInputEvents {
    /// User chose a recorded video file. The caller opens the picker.
    pub import_clicked: bool,
    /// User toggled live camera capture (start or stop).
    pub record_clicked: bool,
    /// User closed the window or pressed Esc.
    pub closed: bool,
}

pub fn show(ctx: &egui::Context, state: &mut CameraInputState) -> CameraInputEvents {
    let mut ev = CameraInputEvents::default();
    if !state.open {
        return ev;
    }

    let mut open = true;
    egui::Window::new(tr("ci-title"))
        .open(&mut open)
        .resizable(true)
        .collapsible(false)
        .default_width(460.0)
        .default_height(240.0)
        .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(tr("ci-hint"))
                    .small()
                    .color(Color32::from_gray(180)),
            );
            ui.add_space(space::S);

            ui.horizontal(|ui| {
                if button::secondary(ui, tr("ci-import-video")).clicked() {
                    ev.import_clicked = true;
                }
                let label = if state.recording {
                    tr("ci-record-stop")
                } else {
                    tr("ci-record-live")
                };
                if button::secondary(ui, &label).clicked() {
                    ev.record_clicked = true;
                }
                if state.recording {
                    if let Some(ms) = state.record_elapsed_ms {
                        ui.label(format!("{:.1}s", ms as f64 / 1000.0));
                    }
                }
            });

            ui.add_space(space::S);
            ui.separator();
            ui.add_space(space::S);

            ui.label(tr("ci-device-label"));
            ui.add(
                egui::TextEdit::singleline(&mut state.device)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr("ci-device-hint")),
            );
            ui.label(RichText::new(tr("ci-device-note")).small().weak());

            ui.add_space(space::M);
            ui.horizontal(|ui| {
                if button::secondary(ui, tr("ci-close")).clicked() {
                    ev.closed = true;
                }
            });
        });

    if !open || ev.closed {
        state.open = false;
        ev.closed = true;
    }

    ev
}
