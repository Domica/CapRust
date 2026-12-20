# CapRust 0.9.47

Camera overlay: import a recorded video, or capture a live camera/stream as a picture-in-picture bubble.

## Added

- **Camera overlay from a recorded video.** The new camera icon in the timeline toolbar opens the camera modal. "Use recorded video" picks an MP4/MOV/MKV/WEBM/AVI/M4V/WMV file, adds it to the media bin, probes its real duration and aspect, and inserts one `Clip::new_video` at the playhead. It is placed on the video lane with `OverlayPlacement::default_camera` — a 28 %-tall bubble flush in the bottom-right corner — using `AddClipCommand` so the underlying edit does not ripple.
- **Live camera capture.** The same modal accepts a device name/path/index or a stream URL such as `rtsp://192.168.1.50/cam`. The shipped ffmpeg records an MP4 into `<recordings_dir>/camera`; stopping sends `q` so the file finalises, and the take is inserted at the playhead where recording began. No new dependency and no live socket input in the export graph.
- **Nine overlay anchors.** Clip properties now has an Anchor combo: centre, left, right, top, bottom and the four corners. Anchors are solved through `OverlayPlacement::at_centre`, so the stored x/y stay compatible with the preview drag and ffmpeg `overlay=x=(W-w)*x:y=(H-h)*y`. The existing size slider, rotation, animation and drag handles still work.
- **Camera settings.** `camera_recordings_dir` (default `<recordings_dir>/camera`) and `camera_device` are editable in Settings → Paths and preserved on untrusted settings import, like the other machine-local capture folders.
- **All five UI languages** (EN, HR, DE, ES, IT) gained the camera modal, toolbar, anchor, toast and settings strings.

## Notes

Green-screen/chroma key already works on every Video/Image clip through `ChromaKeySpec` and the ffmpeg `chromakey` stage, so a camera overlay inherits it from Clip properties. OBS-style named scenes, source lists, hotkeys and virtual-camera output are parked in `POTENTIAL_TODO.md` as phase C and are not part of this release.

## Install

Windows installer: `CapRust-0.9.47-win64-setup.exe`.
Android: `caprust-0.9.47.apk` (editor) and `caprust-remote-0.9.47.apk` (remote companion).

## Verification

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` and i18n parity (6/6) pass locally. New tests cover the nine anchors, the camera-folder defaults, the dshow device parser and the ffmpeg input arguments for device vs URL sources.
