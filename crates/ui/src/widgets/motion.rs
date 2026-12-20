//! Shared micro-interaction helpers for Phase 2 of the UI refresh.
//!
//! One accessibility switch (`AppSettings::reduce_motion`) is mirrored
//! into the egui `Context` once per update, so widgets never need the
//! settings struct passed through their call chains. When motion is
//! reduced the helpers return the final value immediately and do NOT
//! call egui's animation API — that also avoids its per-frame repaint
//! requests while an animation would be running.
//!
//! IDs must be stable across frames. Use a widget's semantic key (icon
//! glyph, tooltip, widget id) instead of an array index.

use egui::{Context, Id};

const REDUCE_MOTION_ID: &str = "caprust-reduce-motion";

/// Mirror the persisted accessibility preference into `ctx`.
pub fn set_reduced(ctx: &Context, reduced: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::new(REDUCE_MOTION_ID), reduced));
}

/// Current accessibility preference. Defaults to motion enabled, which
/// is the shipped behaviour and matches `AppSettings::default()`.
pub fn reduced(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::new(REDUCE_MOTION_ID)))
        .unwrap_or(false)
}

/// Cubic ease-out: fast start, slow end. Shared with toast animation so
/// every surface uses the same curve.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    1.0 - inv * inv * inv
}

/// Eased 0..1 transition for `target`.
///
/// `egui::Context::animate_bool_with_time` is linear; passing our own
/// easing function gives a responsive start and a slow settle. Egui
/// requests repaints only while the value is strictly between 0 and 1.
pub fn animate_eased(
    ctx: &Context,
    id: Id,
    target: bool,
    duration: f32,
    easing: fn(f32) -> f32,
) -> f32 {
    if reduced(ctx) {
        return if target { 1.0 } else { 0.0 };
    }
    ctx.animate_bool_with_time_and_easing(id, target, duration, easing)
}

/// Default eased transition. Use for indicator widths, presence alphas
/// and any other 0..1 state.
pub fn animate(ctx: &Context, id: Id, target: bool, duration: f32) -> f32 {
    animate_eased(ctx, id, target, duration, ease_out_cubic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::CentralPanel;

    /// One frame on an existing context, with an advancing clock so egui's
    /// animation manager actually progresses between calls.
    fn run_frame<F: FnOnce(&mut egui::Ui)>(ctx: &Context, time: f64, f: F) {
        let mut f = Some(f);
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            if let Some(f) = f.take() {
                CentralPanel::default().show(ctx, f);
            }
        });
    }

    #[test]
    fn reduce_flag_defaults_to_false() {
        let ctx = Context::default();
        assert!(!reduced(&ctx));
    }

    #[test]
    fn reduce_flag_round_trips_through_context() {
        let ctx = Context::default();
        set_reduced(&ctx, true);
        assert!(reduced(&ctx));
        set_reduced(&ctx, false);
        assert!(!reduced(&ctx));
    }

    #[test]
    fn reduced_motion_returns_final_value_without_animation() {
        let ctx = Context::default();
        set_reduced(&ctx, true);
        assert_eq!(animate(&ctx, Id::new("x"), true, 10.0), 1.0);
        assert_eq!(animate(&ctx, Id::new("x"), false, 10.0), 0.0);
    }

    #[test]
    fn motion_enabled_starts_at_zero_and_reaches_one() {
        let ctx = Context::default();
        let id = Id::new("motion-probe");
        let mut seen = Vec::new();
        // Egui seeds a new animation at its target; seed it at 0 first,
        // then flip to true and advance with realistic frame deltas.
        for i in 0..20 {
            let time = i as f64 / 60.0;
            let target = i > 0;
            run_frame(&ctx, time, |ui| {
                seen.push(animate(ui.ctx(), id, target, 0.2));
            });
        }
        assert_eq!(seen[0], 0.0, "seeded frame must start at zero: {seen:?}");
        assert!(
            seen[1] > 0.0 && seen[1] < 1.0,
            "second frame must animate: {seen:?}"
        );
        assert_eq!(seen[19], 1.0, "final frame must settle at one: {seen:?}");
    }

    #[test]
    fn easing_endpoints_and_midpoint() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-6);
        assert_eq!(ease_out_cubic(-4.0), 0.0);
        assert_eq!(ease_out_cubic(9.0), 1.0);
    }

    #[test]
    fn stable_id_keeps_one_animation_per_widget() {
        let ctx = Context::default();
        let id = Id::new(("tool-indicator", "play"));
        let mut values = Vec::new();
        for i in 0..20 {
            let time = i as f64 / 60.0;
            let target = i > 0;
            run_frame(&ctx, time, |ui| {
                values.push(animate(ui.ctx(), id, target, 0.2));
            });
        }
        assert_eq!(values.len(), 20);
        assert!(
            values[19] > values[1],
            "no progress across frames: {values:?}"
        );
    }
}
