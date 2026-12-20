//! The first-run welcome dialog.
//!
//! Shown once on the start screen of a fresh install. It says what
//! CapRust is in three lines and offers to walk through it. It is not
//! a marketing splash and it does not ask for anything: both buttons
//! close it, and the difference is only whether the guided tips
//! follow.
//!
//! Phase 3 gives the tour real surfaces and numbered steps, but the
//! copy, the two exits and their events are unchanged.

use egui::Ui;
use egui_phosphor::regular as ph;

use crate::i18n_helper::tr;
use crate::theme::tokens::{radius, space, text};
use crate::theme::Theme;
use crate::widgets::{button, surface};

/// What the user asked for by clicking.
#[derive(Debug, Default)]
pub struct WelcomeEvents {
    /// Show the guided tips in the editor.
    pub start: bool,
    /// Do not show them.
    pub skip: bool,
}

/// The things CapRust does, in the order you do them.
const POINTS: [&str; 4] = [
    "welcome-point-import",
    "welcome-point-timeline",
    "welcome-point-shape",
    "welcome-point-export",
];

/// Draw the body of the dialog. The caller owns the window.
pub fn show(ui: &mut Ui) -> WelcomeEvents {
    let mut ev = WelcomeEvents::default();
    let accent = ui.visuals().selection.bg_fill;
    let number_color = Theme::contrast_on(accent);

    // Hero surface. Elevation comes from the same token-driven helper as
    // cards elsewhere, so a theme change reaches it without new code.
    surface::elevated_frame(ui, surface::Level::Card).show(ui, |ui| {
        ui.label(
            egui::RichText::new(tr("welcome-title"))
                .size(text::XL)
                .strong(),
        );
        ui.add_space(space::XS);
        ui.label(
            egui::RichText::new(tr("welcome-subtitle"))
                .size(text::M)
                .color(ui.visuals().weak_text_color()),
        );
    });

    ui.add_space(space::M);

    // Each step is its own small card. There are only four, so the CPU
    // shadow tessellation cost is negligible and the tour reads as a
    // sequence rather than a bullet list.
    for (i, key) in POINTS.iter().enumerate() {
        surface::elevated_frame(ui, surface::Level::Card).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (badge, _) =
                    ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    badge,
                    radius::cr(radius::SM),
                    accent.gamma_multiply(0.18),
                );
                ui.painter().text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    egui::FontId::proportional(text::XS),
                    number_color,
                );
                ui.add_space(space::XS);
                ui.label(
                    egui::RichText::new(ph::CHECK).color(egui::Color32::from_rgb(120, 200, 120)),
                );
                ui.label(egui::RichText::new(tr(key)).size(text::M));
            });
        });
        ui.add_space(space::XS);
    }

    ui.add_space(space::M);
    ui.horizontal(|ui| {
        if button::primary(ui, tr("welcome-start")).clicked() {
            ev.start = true;
        }
        if button::ghost(ui, tr("welcome-skip")).clicked() {
            ev.skip = true;
        }
    });

    ev
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Render the dialog body and collect every piece of text it drew.
    fn texts() -> Vec<String> {
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = show(ui);
            });
        });
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn it_says_the_three_things_caprust_does() {
        let t = texts();
        for what in [
            "Import your clips, images and audio.",
            "Cut them on the timeline",
            "Export when it looks right.",
        ] {
            assert!(t.iter().any(|x| x.contains(what)), "missing: {what}\n{t:?}");
        }
    }

    #[test]
    fn it_offers_both_ways_out() {
        let t = texts();
        assert!(t.iter().any(|x| x.contains("Show me around")), "{t:?}");
        assert!(t.iter().any(|x| x.contains("Skip")), "{t:?}");
    }

    #[test]
    fn tour_steps_are_numbered() {
        let t = texts();
        for n in ["1", "2", "3", "4"] {
            assert!(t.iter().any(|x| x == n), "missing step number {n}: {t:?}");
        }
    }
}
