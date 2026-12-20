# CapRust 0.9.45

Easing on every transition, audio EQ presets, and five more sticker animations.

## Added

- **Transition easing everywhere.** In and out easing now applies to `fade` and all 59 xfade presets (slide, wipe, zoom, circle, ...). The shipped ffmpeg does not support `fade=curve=`, so CapRust warps timestamps inside the transition window with `setpts` and restores monotonic timestamps with `fps`. `EaseCurve::Linear` emits no extra filters, so existing projects render exactly as before.
- **Audio EQ presets** in Clip properties → Sound: Off, Voice, Podcast and Music. Each preset maps to a fixed ffmpeg `equalizer` chain after denoise/boost/normalize and before telephone/bass/echo/chipmunk. Changing the preset is one undo step; projects saved before 0.9.45 keep their original audio path.
- **Five more sticker animations in the picker**: Fade in, Fade out and Swing (all timed from the sticker's own position and length on the timeline), plus Float and Pulse, which were already rendered but missing from the selector.

## Also included since v0.9.43

No public `v0.9.44` release was published, so this release also carries the 0.9.44 work:

- **Saved effect stacks** in Clip properties: name, save, apply and delete a stack with the clip's effects, per-effect strengths and transition length in one undoable step.
- **Editable effect strength** (0–4) for every applied effect.
- **Three title text animations**: Typewriter, Fade In/Out and Bounce (captions keep their libass karaoke reveal).

## Changed

- All five UI languages (EN, HR, DE, ES, IT) updated; i18n parity remains 6/6.
- Stale comments claiming easing only worked for `fade` were corrected.
- Version bumped to 0.9.45 (`versionCode` 39 on both Android modules), with README, full_readme, docs landing page and CHANGELOG updated.

## Install

Windows installer: `CapRust-0.9.45-win64-setup.exe`.
Android: `caprust-0.9.45.apk` (editor) and `caprust-remote-0.9.45.apk` (remote companion).

## Verification

`cargo fmt --all`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` and i18n parity (6/6) pass locally. The EQ and new sticker filter chains were also smoke-tested with the shipped ffmpeg.
