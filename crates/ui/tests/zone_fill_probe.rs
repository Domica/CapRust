//! Probe: does a zone card fill its allocated cell when the panel body is
//! a one-line empty state (no ScrollArea claiming the height)?
//!
//! Replicates the exact hierarchy of show_zone_column + render_zone:
//!   SidePanel ui -> allocate_ui(cell) -> Frame -> header -> separator
//!   -> allocate_ui(body) -> panel body
//!
//! egui's allocate_ui advances the parent by the child's min_rect (the
//! content), not the requested max_rect, and Frame paints around the
//! content's min_rect. So a Frame whose body is a bare label paints a
//! small card that does not fill its cell -- dragging the column seam
//! then looks like it only shrinks the other zone. render_zone guards
//! against this with ui.set_min_size(available); this test pins both the
//! bug (without it) and the fix (with it).

use egui::__run_test_ctx;

fn card_height(with_min_size: bool) -> f32 {
    let mut h = 0.0;
    __run_test_ctx(|ctx| {
        egui::SidePanel::right("probe_side").show(ctx, |ui| {
            // The cell show_zone_column hands one zone.
            let cell = egui::vec2(300.0, 200.0);
            ui.allocate_ui(cell, |ui| {
                let frame = egui::Frame::new()
                    .inner_margin(egui::Margin::same(8))
                    .outer_margin(egui::Margin::same(4));
                let outer = frame.show(ui, |ui| {
                    if with_min_size {
                        // What render_zone does after the fix.
                        ui.set_min_size(egui::vec2(ui.available_width(), ui.available_height()));
                    }
                    let _ = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 24.0),
                        egui::Sense::hover(),
                    );
                    ui.separator();
                    let bw = ui.available_width();
                    let bh = ui.available_height();
                    ui.allocate_ui(egui::vec2(bw, bh), |ui| {
                        // Empty-state panel: one label, no ScrollArea.
                        ui.label("Empty slot. Pick a panel from the menu above.");
                    });
                });
                h = outer.response.rect.height();
            });
        });
    });
    h
}

#[test]
fn without_min_size_an_empty_body_shrinks_the_card() {
    let h = card_height(false);
    eprintln!("WITHOUT set_min_size, card height in a 200px cell: {h}");
    assert!(
        h < 100.0,
        "expected the bug: the card paints at {h}px in a 200px cell"
    );
}

#[test]
fn with_min_size_the_card_fills_the_cell() {
    let h = card_height(true);
    eprintln!("WITH set_min_size, card height in a 200px cell: {h}");
    assert!(
        (h - 200.0).abs() < 1.0,
        "the card should fill the 200px cell, got {h}px"
    );
}
