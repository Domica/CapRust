# CapRust 0.9.50

Android editor overhaul: a real streaming preview, a CapCut/VivaCut-style layout, and the fixes that make editing on a phone usable. Desktop behaviour is unchanged.

## Added

- **Streaming preview with video and audio.** The editor now plays the project over a second loopback socket instead of polling rendered JPEG frames: a persistent ffmpeg pipeline streams MJPEG video and 48 kHz stereo 16-bit PCM audio as length-prefixed packets. The newest viewer wins (stale writers retire), video decodes into the preview, PCM plays through `AudioTrack`, and the playhead and timecode track playback live.
- **CapCut/VivaCut-style editor layout.** After New or Load project the screen follows the five-zone arrangement: top bar (back, project title, Export), flexible preview with timecode and play overlay, multi-track timeline directly under the preview (ruler, playhead, per-track rows, clip blocks), a one-line status, and a horizontally scrollable bottom tool row (Add, Edit, Effects & Filters, Speed, Ratio, Undo/Redo). Tools open as inline sheets above the tool row instead of modal dialogs.
- **Clip editing on the phone.** The Edit sheet offers split, length ±1 s, volume ±6 dB, fade toggle, speed ×0.5/×2 and a link to Effects & Filters, which lists transitions (in/out), effects and filters from the engine with applied badges and one-tap effect removal. The Speed sheet has 0.25×–2× presets; the Ratio sheet shows the project's aspect ratio, resolution and frame rate.
- **Timeline editing.** Drag a clip to move it across time and tracks (100 ms snap), drag media from the Add sheet's bin onto a lane to insert it there, tap the ruler or empty area to seek, tap a clip to select it.
- **Real imported clip durations.** `libffprobe.so` is shipped per ABI and verified in CI, with an ffmpeg duration fallback when the probe is missing, so imported clips no longer show 0 s.

## Fixed

- **Replay.** Play from the end (or within one frame of it) wraps the playhead to 0 using the project's frame length, instead of spawning ffmpeg at a timestamp with no frames. Seeking past the end clamps inside the timeline; a seek without `at_ms` keeps the playhead.
- **Audio crackle.** PCM chunks are floored to whole stereo frames before being written, removing the phase-shift crackle at chunk boundaries.
- **Responsiveness.** `preview_frame` polling no longer starves other engine calls, the old modal clip sheet was removed, and the editor survives rotation without dropping back to the home screen.
- **Preview frame missing.** Tail-of-play seeks are clamped and retried with a black-frame fallback, and the timeline stays visible after import.
- **MCP `list_clips`** now reports `fade_in_ms` and `fade_out_ms`.

## Notes

No changes to the desktop theme system, export graph, settings persistence or shortcuts.

## Install

Windows installer: `CapRust-0.9.50-win64-setup.exe`.
Android: `caprust-0.9.50.apk` (editor) and `caprust-remote-0.9.50.apk` (remote companion).

## Verification

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace -j 1` pass locally; the Android APK is compiled and verified by the nightly workflow (Gradle `assembleDebug` plus per-ABI `libffprobe.so` check).
