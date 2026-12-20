//! Reusable surface primitives: elevation, gradients and icon weight.
//!
//! Phase 1 of the UI modernisation pass. Every colour here comes from the
//! current `egui::Style` / theme tokens, so accent, Dark/Light/Custom and
//! the user's custom colours keep working. Nothing in this module stores
//! a palette of its own.
//!
//! Keep these helpers at panel/card level. The timeline paints hundreds of
//! clip rects per frame, so shadows and gradients must never be attached
//! to individual clips.

use std::sync::Arc;

use crate::theme::tokens::{elev, radius, space};
use egui::epaint::Vertex;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Mesh, Painter,
    Rect, Shape, Stroke, Ui,
};

/// Named egui font family for the bold Phosphor face. Registered once in
/// `setup_phosphor_fonts`; referenced only by active toolbar icons.
pub const PHOSPHOR_BOLD_KEY: &str = "phosphor-bold";

/// Elevation tiers mapped onto the token specs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Cards inside a panel: almost flat.
    Card,
    /// Floating transient surfaces such as toasts.
    Floating,
    /// Modal dialogs above the whole editor.
    Dialog,
}

impl Level {
    pub fn spec(self) -> ([i8; 2], u8, u8, u8) {
        match self {
            Self::Card => elev::ELEV_1,
            Self::Floating => elev::ELEV_2,
            Self::Dialog => elev::ELEV_3,
        }
    }
}

/// Shadow for an elevation tier. The token supplies offset/blur/spread/alpha;
/// the colour is theme-agnostic black at that alpha.
pub fn shadow(level: Level) -> egui::epaint::Shadow {
    elev::shadow(level.spec())
}

/// Fade a shadow together with a transient surface (toasts fade in/out).
/// Alpha is applied in gamma space, like the surface fill.
pub fn fade_shadow(mut s: egui::epaint::Shadow, alpha: f32) -> egui::epaint::Shadow {
    s.color = s.color.gamma_multiply(alpha.clamp(0.0, 1.0));
    s
}

/// A card frame whose fill, stroke and shadow all follow the active theme.
///
/// Callers may override `.fill(...)`, `.stroke(...)` or `.shadow(...)` for
/// transient state (for example a fading toast) without losing the radius
/// and inner margin.
pub fn elevated_frame(ui: &Ui, level: Level) -> Frame {
    let visuals = &ui.style().visuals;
    let border = visuals.window_stroke.color.gamma_multiply(0.8);
    Frame::new()
        .fill(visuals.panel_fill)
        .corner_radius(radius::cr(radius::LG))
        .inner_margin(egui::Margin::symmetric(space::L as i8, space::M_PLUS as i8))
        .stroke(Stroke::new(elev::STROKE_HAIRLINE, border))
        .shadow(shadow(level))
}

/// The default frame for `egui::Window` dialogs.
///
/// `Theme::apply` already sets `visuals.window_shadow`; this builder is for
/// the few surfaces that need an explicit frame, and preserves egui's own
/// window margin so dialog content does not shift.
pub fn dialog_frame(style: &egui::Style) -> Frame {
    Frame::window(style)
        .corner_radius(radius::cr(radius::XL))
        .shadow(shadow(Level::Dialog))
}

/// Mesh for a vertical two-stop gradient.
///
/// egui 0.31 has no built-in linear-gradient primitive. A four-vertex mesh
/// is cheaper than a cached texture: no texture memory, no cache key and
/// therefore no way for colours to go stale after a theme switch.
pub fn gradient_mesh(rect: Rect, top: Color32, bottom: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    let i = mesh.vertices.len() as u32;
    mesh.vertices.extend([
        Vertex {
            pos: rect.left_top(),
            uv: egui::pos2(0.0, 0.0),
            color: top,
        },
        Vertex {
            pos: rect.right_top(),
            uv: egui::pos2(1.0, 0.0),
            color: top,
        },
        Vertex {
            pos: rect.right_bottom(),
            uv: egui::pos2(1.0, 1.0),
            color: bottom,
        },
        Vertex {
            pos: rect.left_bottom(),
            uv: egui::pos2(0.0, 1.0),
            color: bottom,
        },
    ]);
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
    mesh
}

/// Paint a vertical gradient over `rect`.
pub fn paint_gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    painter.add(Shape::mesh(gradient_mesh(rect, top, bottom)));
}

/// Lit and shaded edge colours used by the raised-card bevel.
///
/// Derived from the card's own fill rather than a theme colour, so the
/// relief stays visible in both dark and light modes. Exposed as a pure
/// function so the relationship is testable without a painter.
pub fn bevel_colors(card_fill: Color32) -> (Color32, Color32) {
    (
        card_fill.gamma_multiply(1.9),
        card_fill.gamma_multiply(0.35),
    )
}

/// Paint the three-part raised edge: cast shade, accent seam and the lit /
/// shadowed inside strokes.
///
/// This is the bevel that used to be hand-painted only in the Modern
/// layout. Stroke widths come from `elev::STROKE_EMPHASIS`; `raise` is the
/// pixel offset of the lit/dark edges.
pub fn bevel(
    painter: &Painter,
    rect: Rect,
    rounding: CornerRadius,
    card_fill: Color32,
    accent: Color32,
    raise: f32,
) {
    let (lit, shade) = bevel_colors(card_fill);
    let accent_edge = accent.gamma_multiply(0.85);
    let stroke = Stroke::new(elev::STROKE_EMPHASIS, accent_edge);

    painter.rect_filled(rect.expand(0.5), rounding, shade.gamma_multiply(0.45));
    painter.rect_stroke(rect, rounding, stroke, egui::StrokeKind::Middle);
    painter.rect_stroke(
        rect.translate(egui::vec2(-raise, -raise)),
        rounding,
        Stroke::new(elev::STROKE_EMPHASIS, lit),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        rect.translate(egui::vec2(raise, raise)),
        rounding,
        Stroke::new(elev::STROKE_EMPHASIS, shade),
        egui::StrokeKind::Inside,
    );
}

/// Register the bold icon face under a named family.
///
/// `egui_phosphor::add_to_fonts` owns the key `"phosphor"` in
/// Proportional, so the bold face must use a separate named key to avoid
/// replacing the regular icons everywhere.
pub fn add_phosphor_bold(fonts: &mut FontDefinitions) {
    fonts.font_data.insert(
        PHOSPHOR_BOLD_KEY.to_owned(),
        Arc::new(FontData::from_static(
            egui_phosphor::Variant::Bold.font_bytes(),
        )),
    );
    // epaint panics on a FontFamily::Name that is not bound in
    // `families`, so the named family must be registered explicitly.
    fonts.families.insert(
        FontFamily::Name(PHOSPHOR_BOLD_KEY.into()),
        vec![PHOSPHOR_BOLD_KEY.to_owned()],
    );
}

/// Font id for an icon: bold only for the active state, regular otherwise.
pub fn icon_font_id(size: f32, bold: bool) -> FontId {
    if bold {
        FontId::new(size, FontFamily::Name(PHOSPHOR_BOLD_KEY.into()))
    } else {
        FontId::proportional(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Context;

    fn run_ui<F: FnOnce(&mut Ui)>(f: F) {
        let ctx = Context::default();
        let mut f = Some(f);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            if let Some(f) = f.take() {
                egui::CentralPanel::default().show(ctx, f);
            }
        });
    }

    #[test]
    fn elevation_specs_are_ordered() {
        let (_, a, _, aa) = Level::Card.spec();
        let (_, b, _, ba) = Level::Floating.spec();
        let (_, c, _, ca) = Level::Dialog.spec();
        assert!(a < b && b < c, "blur not ascending");
        assert!(aa < ba && ba < ca, "alpha not ascending");
    }

    #[test]
    fn fade_shadow_only_changes_alpha() {
        let s = shadow(Level::Floating);
        let faded = fade_shadow(s, 0.5);
        assert_eq!(faded.offset, s.offset);
        assert_eq!(faded.blur, s.blur);
        assert_eq!(faded.spread, s.spread);
        assert!(faded.color.a() < s.color.a());
    }

    #[test]
    fn fade_shadow_clamps_out_of_range_alpha() {
        assert_eq!(fade_shadow(shadow(Level::Card), -1.0).color.a(), 0);
        assert_eq!(fade_shadow(shadow(Level::Card), 9.0).color.a(), 38);
    }

    #[test]
    fn gradient_mesh_is_two_triangles() {
        let rect = Rect::from_min_max(egui::pos2(0.0, 4.0), egui::pos2(100.0, 30.0));
        let mesh = gradient_mesh(rect, Color32::RED, Color32::BLUE);
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.vertices[0].color, Color32::RED);
        assert_eq!(mesh.vertices[3].color, Color32::BLUE);
    }

    #[test]
    fn bevel_edges_bracket_the_card_fill() {
        let fill = Color32::from_gray(40);
        let (lit, shade) = bevel_colors(fill);
        assert!(lit.r() > fill.r() && lit.g() > fill.g() && lit.b() > fill.b());
        assert!(shade.r() < fill.r() && shade.g() < fill.g() && shade.b() < fill.b());
    }

    #[test]
    fn elevated_frame_renders_in_both_levels() {
        run_ui(|ui| {
            for level in [Level::Card, Level::Floating, Level::Dialog] {
                elevated_frame(ui, level).show(ui, |ui| {
                    ui.label("surface");
                });
            }
        });
    }

    #[test]
    fn bold_font_is_registered_under_a_named_family() {
        let mut fonts = FontDefinitions::default();
        add_phosphor_bold(&mut fonts);
        assert!(fonts.font_data.contains_key(PHOSPHOR_BOLD_KEY));
        assert_eq!(
            fonts.families[&FontFamily::Name(PHOSPHOR_BOLD_KEY.into())],
            vec![PHOSPHOR_BOLD_KEY.to_owned()]
        );
        // Regular icons must remain in Proportional and untouched.
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        let proportional = &fonts.families[&FontFamily::Proportional];
        assert!(proportional.iter().any(|k| k == "phosphor"));
    }

    #[test]
    fn bold_icon_renders_after_font_registration() {
        // `FontFamily::Name` panics inside epaint when it is not bound in
        // `families`; painting here proves the whole registration path.
        let ctx = Context::default();
        let mut fonts = FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        add_phosphor_bold(&mut fonts);
        ctx.set_fonts(fonts);

        let mut f = Some(|ui: &mut Ui| {
            ui.painter().text(
                egui::pos2(10.0, 10.0),
                egui::Align2::LEFT_TOP,
                egui_phosphor::regular::PLAY,
                icon_font_id(15.0, true),
                Color32::WHITE,
            );
        });
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            if let Some(f) = f.take() {
                egui::CentralPanel::default().show(ctx, f);
            }
        });
    }

    #[test]
    fn icon_font_id_switches_only_for_bold() {
        assert_eq!(icon_font_id(15.0, false), FontId::proportional(15.0));
        assert_eq!(
            icon_font_id(15.0, true),
            FontId::new(15.0, FontFamily::Name(PHOSPHOR_BOLD_KEY.into()))
        );
    }
}
