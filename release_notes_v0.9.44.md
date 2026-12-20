# CapRust 0.9.44

Saved effect stacks and three new title animations.

## Added

- **Saved effect stacks** in Clip properties: name the current look, press Save, then Apply or Delete it later. A stack carries the effect list (including filter effects), each effect's strength and the transition length. Presets are app-wide and persist in settings.
- **Effect strength slider** for every applied effect (0–4), with one undo step per change.
- **Title text animations**: Typewriter (character-by-character reveal), Fade In / Out and Bounce. Preview and export use the same ffmpeg graph. Captions keep their existing karaoke reveal.

## Changed

- README/full_readme now say 45 effects, matching the code.
- All five UI languages (EN, HR, DE, ES, IT) updated.

## Install

Windows installer: `CapRust-0.9.44-win64-setup.exe`.
Android: `caprust-0.9.44.apk` (editor) and `caprust-remote-0.9.44.apk` (remote companion).

## Verification

`cargo fmt --all`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` and i18n parity (6/6) pass locally.
