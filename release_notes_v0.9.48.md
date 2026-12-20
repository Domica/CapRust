# CapRust 0.9.48

A modern editor shell: surfaces, motion and theme presets. No editor behaviour changed.

## Added

- **Surface phase.** A shared `widgets::surface` module now supplies elevation frames, a four-vertex toolbar gradient, the raised-card bevel and a bold Phosphor face for active timeline icons. Every colour comes from `ui.visuals()` / theme tokens. Dialogs use the elevation tier, toasts get a real shadow that fades with the toast, and the Modern layout calls the same bevel helper as everything else.
- **Motion phase.** `widgets::motion` centralises eased transitions with stable widget IDs. Switch knobs, toast fade/slide and the active tool's accent underline share one curve. A new **Reduce motion** switch in Settings → Appearance makes them jump to their final state and skips egui's animation repaints entirely.
- **Identity phase.** Four curated theme presets — Midnight, Graphite, Violet and Light — in Settings → Appearance. They are applied only on an explicit click and change just mode/accent/custom surface colours; track colours, waveform, playhead, clip border and fonts are never overwritten. The stored preset is metadata that `Theme::apply` never reads.
- **Welcome tour.** The first-run dialog uses elevation surfaces, token typography and numbered step cards. Both exits and their events are unchanged.
- **All five UI languages** (EN, HR, DE, ES, IT) gained the Reduce motion and preset strings.

## Notes

The default `LayoutMode` is still `Default` and the ffmpeg/export graph was not touched. Modal scale-in and the raw `ui.button` cleanups remain parked in `POTENTIAL_TODO.md`. Old settings JSON without `reduce_motion` loads with the switch off; old theme JSON without `preset` loads as `Custom`.

## Install

Windows installer: `CapRust-0.9.48-win64-setup.exe`.
Android: `caprust-0.9.48.apk` (editor) and `caprust-remote-0.9.48.apk` (remote companion).

## Verification

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` and i18n parity (6/6) pass locally. New tests cover the elevation mesh, bold icon registration, ease curves and reduced motion, the legacy theme/settings JSON load paths, preset isolation, and the numbered welcome steps.
