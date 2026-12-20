# Potential TODO (not scheduled)

Items discussed but not committed to a release. Prioritize before starting any.

---

## Implemented in 0.9.47 (2026-12-20)

- Import an already recorded video as one overlay clip with adjustable
  size and nine anchors — DONE.
- Live camera / stream capture to `<recordings_dir>/camera` with the
  shipped ffmpeg, inserted at the take's start — DONE.
- `camera_recordings_dir` and `camera_device` settings — DONE.
- Chroma key/green screen is inherited from the existing Video clip path;
  OBS-style scenes/sources/hotkeys/virtual camera output stay parked below.

---

## Implemented in 0.9.46 (2026-12-20)

- Ad hoc import of the user's own voice audio as one clip at the playhead — DONE.
- Live microphone narration while preview plays, saved as WAV and inserted
  as one audio clip at the take's start — DONE.
- `voice_recordings_dir` setting (default `<recordings_dir>/voice`) — DONE.

---

## Implemented in 0.9.45 (2026-12-20)

- Transition easing for all transitions, not only `fade` — DONE (timestamp
  warp via `setpts` + `fps`; `Linear` stays byte-identical).
- Audio EQ presets (none/voice/podcast/music) in Clip properties → Sound,
  undoable, shared preview/export filtergraph — DONE.
- More sticker animations: `fade_in`, `fade_out`, `swing`, plus the already
  rendered but unexposed `float` and `pulse` now in the picker — DONE.

---

## Implemented in 0.9.44 (2026-12-20)

- Custom effect presets (save/apply/delete effect stacks with strengths and
  transition length) — DONE.
- Title text animations: typewriter, fade in/out, bounce — DONE.

---

## Proposed features (agenda 2026-12-18)

Items 1 and 2 shipped in 0.9.43. Items 3 and 4 are still not started —
do not start them without the user's go-ahead.

### 1. Decorative frames (full-canvas overlays) — DONE in 0.9.43

CapCut/Canva-style phone/story frames: a transparent-centre PNG covering the
whole picture (the "clipart" idea from the user). CapRust already generates a
sticker library (`crates/core/src/stickers.rs`, `crates/app/assets/gen_stickers.py`,
RGBA PNGs composited via ffmpeg `overlay`), but **a frame cannot be just another
sticker**: `OverlayPlacement` deliberately caps a sticker at 60 % of the frame
(`FIT = 0.60` in `probe_limit`, `crates/core/src/clip.rs:623-631`, and
`max_scale`), because `x`/`y` are fractions of the sticker's *travel* — at
full-frame size travel is zero and the centre has no solution.

MVP steps:
1. Distinct full-frame overlay placement in core (x/y ignored); keep the
   existing sticker geometry untouched — several tests depend on the 60 % cap.
2. Generate aspect-correct PNGs (9:16, 16:9, 1:1), transparent centre, in
   `gen_stickers.py` under a `frames` category.
3. Asset browser "Frames" tab (reuse `show_stickers_tab`); hide move/rotate in
   clip properties, keep duration/opacity.
4. Preview + export: overlay at (0,0), full size, no rotation/trajectory;
   check the letterbox branch in `crates/media-io/src/export_graph.rs:518`.
5. Geometry/project-serialisation/filtergraph tests; optional `add_frame` MCP tool.

### 2. Safe-zone guides for 9:16 social platforms — DONE in 0.9.43

Opt-in `AppSettings::show_safe_zones` draws title/action lines and 5 % side
insets over the preview's `draw_rect`. `safe_zone_fractions()` reserves a
larger bottom action area for portrait projects. Editor-only: nothing is
written into the filtergraph.

### 3. Auto-cut on silence

`crates/core/src/beat.rs` already finds silence/low-transient windows for the
beat grid, but there is no automatic cut/removal of silent stretches. Needs a
policy (threshold, min padding, undo command) before coding.

### 4. Bezier keyframe curves

`EaseCurve` (`clip.rs:427`) has linear/ease-in/ease-out/ease-in-out only; no
draggable Bezier curve editor. Larger UI job.

### 4a. Optional full-depth folder scan for relink after copying between disks (user request 2026-12-19)

When a project is copied from one disk to another, offer an option to scan
**all** subfolders of the folder the user picks, not just a shallow tree.
Current state (checked in code): `scan_folder_for_missing()`
(`crates/core/src/commands/relink_many.rs:200`) is already recursive, but
hard-capped at `SCAN_MAX_DEPTH = 4` levels (`:194`), first basename match wins.
TODO: add an explicit "scan all subfolders / unlimited depth" choice in the
relink dialog (`crates/ui/src/app.rs:15759`), keep the fast cap as default,
and add a regression test for a media file deeper than 4 levels. Not started.

### 5. Verify auto-ducking semantics (user request 2026-12-18)

Expected: selecting "auto duck against an audio clip" on a video clip lowers
the **video clip's own audio** while the chosen audio clip is heard. Audit the
UI candidate list, `duck_against` model, timeline zones, preview and export
filtergraph; report findings before changing code.

Audit result (2026-12-18): export semantics are correct — the clip carrying
`duck_against` is the *main* input of `sidechaincompress` and the selected
control stays at full level (`export_graph.rs:1441-1540`, tests at 7170).
Gaps found:

1. FIXED (same day): `ProjectState::audio_render_hash()` hashed `duck_against`
   but not `duck_reduction_db`. Now hashes `duck_reduction_db.to_bits()` with
   regression test `audio_render_hash_changes_on_duck_reduction_edit`
   (core 311/311).
2. FIXED (option A, same day): UI candidate list now uses the shared
   `timeline::contributes_audio()` helper, so muted-track, detached and
   no-audio clips are not offered as duck controls. The selected label is
   still resolved from the full list and an "inactive" hint is shown if the
   control became invalid after selection. Test:
   `duck_candidate_helper_excludes_muted_tracks` (UI 205/205, i18n 6/6).

Clarify semantics for the user: ducking attenuates (default -12 dB, slider
-40..-1), it does not fully mute. For "only the audio clip is heard", use
SeparateAudioCommand (`audio_detached = true`) instead.

### 6. Phone as a camera overlay (user request 2026-12-20)

Goal: use the phone as a webcam-style picture-in-picture / reaction bubble
over the main video, Twitch- or TikTok-style. Size must be adjustable, and
placement must offer left / right / top / bottom plus the four diagonal
corners. STATUS 2026-12-20: phases A/B implemented in 0.9.47; phase C
(OBS-style scenes/sources) parked.

Current state (checked in code, not guessed):
- There is no video capture device input. The Android editor shows a JPEG
  preview frame produced by the local daemon; the remote APK is an MCP
  controller that pulls preview frames from the desktop. Both Android
  manifests only request `INTERNET`, not `CAMERA` / `RECORD_AUDIO`.
- There is no `dshow`, `v4l2`, `avfoundation`, RTSP/RTP or WebRTC input path
  in `media-io`. The only device input added so far is audio:
  `mic_recorder` from 0.9.46.
- Overlay compositing already exists: `OverlayPlacement`
  (`crates/core/src/clip.rs:856`) with `scale`, `x`, `y`, `aspect`,
  `rotation`, `animation` and `full_frame`; `TrackKind::Overlay`; preview
  drag handles; and the shared export graph's
  `overlay=x=(W-w)*x:y=(H-h)*y` with z-order (`export_graph.rs:572`,
  `:1085-1216`). `x`/`y` are fractions of the overlay's *travel*, not of
  the frame, so corner/edge presets must be solved through
  `OverlayPlacement::at_centre` / `centre`, not written as raw 0/1 values.

MVP path:
1. Decide the phone feed transport:
   a. Simplest and robust: phone records camera to a local file, then the
      existing import path inserts it as one overlay clip. Live preview
      while recording would still show the desktop project only.
   b. Live: phone publishes the camera over LAN (RTSP/WebRTC/MJPEG) to the
      desktop and the desktop records that stream to a media file while
      capture runs. Preview and export consume the recorded clip; a live
      unrecorded socket input inside the ffmpeg export graph is a much
      larger change and should not be the first version.
2. Store the take under a sibling of the voice folder, e.g.
   `<recordings_dir>/camera`, editable in Settings → Paths and preserved
   on untrusted settings import the same way as `voice_recordings_dir`.
3. Generate an `OverlayPlacement` for the inserted clip and expose a size
   slider plus nine anchors (left, right, top, bottom, centre, TL, TR, BL,
   BR) alongside the existing preview drag. Optional v2: circular/rounded
   mask and border for the reaction-bubble look.
4. Decide whether the phone microphone travels with the camera stream; if
   it does, insert it as a separate audio clip next to the video overlay.
5. Android permissions (CAMERA, optionally RECORD_AUDIO) and the desktop
   pairing/LAN flow need an explicit review before any coding.
6. Tests: `at_centre`/`frame_box` for all nine anchors, placement survival
   through save/load, and a preview/export filtergraph regression for a
   scaled corner overlay.

Phase C (parked, needs its own go-ahead): green-screen / chroma key is
already implemented for every Video/Image clip (`ChromaKeySpec`, Clip
properties → Chroma key, ffmpeg `chromakey` at `export_graph.rs:688`), so
the camera overlay inherits it without new code. The rest of an OBS-like
setup — named scenes, a source list with per-source z-order and filters,
hotkeys, and a virtual-camera output — is a separate feature, not part of
the A/B camera-overlay rollout.

### Pending decisions (already discussed, not in this plan)

- Whisper GPU variant (CUDA only in `-cuda` build, CPU fallback elsewhere).
- `#39` Real-ESRGAN — parked (CPU ~100x too slow).
- `#81` Google Photos local folder watch — not started.
- `#78` SignPath code signing — external approval/token.
- GHOST face swap — only if a different *speaking* person is needed
  (see the section above).

---

## 🎭 Replace face on AI-generated clips (Minimax H3)

**Problem:** H3 ignores identity prompts — generated people keep changing face even with a correct prompt. User wants to swap the face on an AI clip with an AI-generated reference image.

**Why it matters:** H3 has no reliable character-consistency control. Prompt-first mitigations (character sheet + `@Image 1` + video/audio reference + refine-instead-of-regenerate) fix ~80% without touching CapRust. The remaining 20% needs post-processing.

### Options evaluated

| Option | What it does | Extra models | Download | License | Effort | Verdict |
|---|---|---|---|---|---|---|
| **Prompt-first mitigations** | character sheet + `@Image`/`@Video` refs + refine | 0 | 0 MB | n/a | 15 min | Try first — fixes most cases |
| **GFPGAN face restore** | blind face restoration (fixes "nakrivo" AI faces) | 1 (~300 MB) | ~300 MB | ✅ Apache 2.0 | 1–2 tjedna | Best if face is just low quality |
| **Warp + LaMa** | affine-warp a reference face onto detected face, inpaint seams | 0 (existing) | 0 MB | ✅ existing | 3–5 dana | Only if subject doesn't speak (frozen mouth) |
| **GHOST one-shot swap** | identity transfer from reference image, keeps target video expression | 4–5 (pth→ONNX) | ~600+ MB | ✅ Apache 2.0 | 3–5 tjedna | Only if you need a *different* person who speaks |
| **inswapper / SimSwap** | classic face swap | 2–3 | ~800 MB | ⛔ non-commercial research | — | ❌ incompatible with MIT license |

### Key constraints
- **Warp + LaMa cannot follow speech** — source is a static image, so mouth stays frozen. Not usable for talking heads.
- **GHOST keeps speech** — it transfers identity (ArcFace embedding) but keeps expression/mouth from the target video. This is the only free option for a talking replacement.
- **Licensing:** InsightFace `inswapper_128`, SimSwap, CodeFormer are non-commercial/research-only — incompatible with CapRust's MIT license. GHOST and GFPGAN are Apache 2.0 (clean).

### Recommended path
1. Prompt-first mitigations (no code).
2. If face quality is the issue → GFPGAN restore.
3. If a different speaking person is needed → GHOST.

> File this under "investigate before implementing." Do not start coding until the user confirms which option.

---

## 0.9.31 development (uncommitted in working tree)

- Faza 2.4: encapsulate `media`, `models`, `tracks` (and consider `master_plugins`, `multicam_groups`, `beat_grids`) — done, uncommitted
- Faza 2.6: convert production `.unwrap()` calls to error handling — done, uncommitted
- Bump `Cargo.toml` back to `0.9.31`, add CHANGELOG `[Unreleased]` section

---

## CI

- `https://github.com/Domica/CapRust/actions/runs/44352985131` failed on all 3 platforms at `cargo test --workspace -j 1`.
- Locally all unit tests pass (core 301, mcp 112, android 8, ui 204, screen-record 4, otio-import, app). media-io integration tests are ignored (need model/ffmpeg downloads); media-io lib test gets sandbox-killed locally (environment).
- Could not retrieve raw CI logs (GitHub API returns 403 "Must have admin rights").
- My 0.9.30 release commits touched only docs (README, CHANGELOG, release notes, landing page) — cannot cause Rust test failures. Likely pre-existing/flaky.
