# CapRust 0.9.46

Own-voice narration: import a file, or record live over the preview.

## Added

- **Use my own audio file** in the 🎙 narration modal. The modal now opens even when no Piper voice is installed. Choose a WAV, MP3, M4A, AAC, FLAC, OGG or Opus file; it is added to the media bin, probed for its real duration and inserted as one audio clip at the playhead. Piper TTS is unchanged.
- **Live microphone narration.** Record live / Stop recording in the same modal. Preview playback keeps running so you can speak over the picture. The take is written as 16-bit mono PCM WAV by the existing `cpal` dependency (no new crate) and inserted as one audio clip at the playhead where recording started, not where you stopped it.
- **Voice recordings folder** in Settings → Paths: `voice_recordings_dir`, defaulting to `<recordings_dir>/voice`. Machine-local capture folders stay local when importing settings from an untrusted file.

## Fixed

- The narration modal's `ni-*` strings were referenced by the UI but missing from all locale files, so the window showed raw keys. All ten keys are now translated in EN, HR, DE, ES and IT.

## Install

Windows installer: `CapRust-0.9.46-win64-setup.exe`.
Android: `caprust-0.9.46.apk` (editor) and `caprust-remote-0.9.46.apk` (remote companion).

## Verification

`cargo fmt --all`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` and i18n parity (6/6) pass locally. New tests cover the WAV header/PCM conversion, stereo downmix, duration calculation and the voice-folder defaults.
