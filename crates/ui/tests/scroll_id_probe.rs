//! Probe: does each zone's panel ScrollArea resolve to a distinct egui
//! persistent id? Replicates the exact hierarchy of render_zone:
//!   SidePanel ui -> allocate_ui(zone) -> Frame -> allocate_ui(body)
//!   -> push_id(zone.slot()) -> panel -> ScrollArea::vertical()
//!
//! ScrollArea without id_salt calls ui.make_persistent_id(Id::new("scroll_area"))
//! which is ui.id().with("scroll_area"). We capture that value at the point
//! render_tab_body would run.

use egui::__run_test_ctx;

fn probe(with_push_id: bool) -> Vec<u64> {
    let mut ids = Vec::new();
    __run_test_ctx(|ctx| {
        egui::SidePanel::left("probe_side").show(ctx, |ui| {
            for slot in 0u8..2 {
                let w = ui.available_width();
                let h = ui.available_height() * 0.5;
                ui.allocate_ui(egui::vec2(w, h), |ui| {
                    let frame = egui::Frame::new().inner_margin(egui::Margin::same(8));
                    frame.show(ui, |ui| {
                        let (_, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 24.0),
                            egui::Sense::hover(),
                        );
                        ui.separator();
                        let bw = ui.available_width();
                        let bh = ui.available_height();
                        ui.allocate_ui(egui::vec2(bw, bh), |ui| {
                            let mut emit = |ui: &mut egui::Ui| {
                                // What a bare ScrollArea::vertical() would use:
                                let id = ui.make_persistent_id(egui::Id::new("scroll_area"));
                                ids.push(id.value());
                            };
                            if with_push_id {
                                ui.push_id(slot, |ui| emit(ui));
                            } else {
                                emit(ui);
                            }
                        });
                    });
                });
            }
        });
    });
    ids
}

#[test]
fn without_push_id_all_zones_share_one_scroll_id() {
    let ids = probe(false);
    eprintln!("WITHOUT push_id, zone scroll ids: {ids:?}");
    assert_eq!(ids.len(), 2);
    assert_eq!(
        ids[0], ids[1],
        "expected the bug: both zones resolve to the same id"
    );
}

#[test]
fn with_push_id_each_zone_gets_its_own_scroll_id() {
    let ids = probe(true);
    eprintln!("WITH push_id(zone.slot()), zone scroll ids: {ids:?}");
    assert_eq!(ids.len(), 2);
    assert_ne!(
        ids[0], ids[1],
        "push_id must separate the zones' scroll ids"
    );
}
