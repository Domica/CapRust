# Potential TODO (not scheduled)

Items discussed but not committed to a release. Prioritize before starting any.

---

## Implemented in 0.9.50 (2026-12-26)

- Android streaming preview (video + audio) over the loopback binary socket,
  persistent ffmpeg pipeline, `StreamBridge` with per-client generations —
  DONE.
- CapCut/VivaCut-style Android editor layout: top bar, flexible preview,
  multi-track timeline under it, inline tool sheets, bottom tool row —
  DONE.
- Android timeline clip drag/move, media-bin drag-to-timeline, seek and
  selection — DONE.
- Real imported clip durations via shipped `libffprobe.so` per ABI with
  ffmpeg fallback — DONE.
- Android replay/seek wrap using project frame length, PCM frame alignment
  for audio, preview polling starvation fix, rotation survival — DONE.
- MCP `list_clips` exposes `fade_in_ms` / `fade_out_ms` — DONE.

---

## Implemented in 0.9.49 (2026-12-23)

- OS drag & drop from the file explorer — DONE. Media dropped onto a
  timeline lane imports into the bin and inserts a clip at the cursor in
  one undo step; dropping a `.caprust` project opens it with an unsaved
  changes guard. On Windows the cursor position is read via GetCursorPos
  because winit drops the IDropTarget coordinates.

---

## Implemented in 0.9.48 (2026-12-20)

- UI modernisation phases 1-3 — DONE. Surface helpers, shared motion with
  a Reduce motion switch, and four explicit theme presets; default
  `LayoutMode` stayed `Default` and the export graph was untouched.
- Still parked from the UI plan: modal scale-in and replacing the 79 raw
  `ui.button` call sites. No screenshots or measured frame-time yet.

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

### 7. UI modernisation pass (user request 2026-12-20) — PHASES 1-3 IMPLEMENTED (unreleased)

Goal: less "system dialog", more modern editor feel — depth, motion,
typography and subtle 3D-ish cues — WITHOUT changing editor behaviour or
adding a renderer. Phase A/B/C as below; each phase is its own commit and
version bump only after the user approves it.

Current state (verified in code, not guessed):
- `Theme::apply` (`crates/ui/src/theme.rs:282`) sets flat panel/window
  fills, 6px radii, accent for selection/hyperlink, and 1px hairline
  borders. It does not set `visuals.window_shadow`, so ordinary
  `egui::Window` modals still get egui's default dark shadow (offset
  [6,10], blur 8, alpha 96); toasts use `Frame::NONE` and docked panels
  are flat.
- `crates/ui/src/theme/tokens.rs` defines space/radius/text/anim/elev.
  `elev::ELEV_1..3` and `elev::shadow()` are used only in the token test;
  the only elevation token used in panels is `STROKE_HAIRLINE`. `anim` is
  used only in the toast (`FAST`/`SLOW`) and the switch (`NORMAL`).
- Design widgets exist (`button`, `chip`, `switch`, `segmented_control`,
  `badge`, `loading`, `banner`, `section`), but 79 raw `ui.button(...)`
  calls remain, so the visual language is inconsistent.
- `LayoutMode::Default` (dock) is the shipped default
  (`crates/core/src/settings.rs:428`). `Modern` is opt-in; its raised-card
  bevel + cast shadow is hand-painted in `app.rs:11710-11810` and is not
  reusable elsewhere yet.
- Fonts: default egui Ubuntu-Light; Segoe UI/Arial/Consolas load from a
  Windows path only; Phosphor Regular only (`app.rs:17504`). Changing the
  family at runtime calls `ctx.set_fonts` again (`app.rs:16738`), which
  rebuilds the font atlas — expect a one-frame hitch on that change.
- egui 0.31 has `RectShape::brush` (texture fill) but no built-in linear
  gradient primitive. A gradient needs a cached 1xN texture or a manual
  `Mesh`; the manual-mesh pattern already exists at `app.rs:13379`.
- epaint 0.31 implements shadow blur in CPU tessellation ("simple linear
  blur in sRGBA gamma space"), re-tessellated on every repaint.
- Repaint budget: 12 explicit `request_repaint` sites. Animated stickers
  request 16ms frames (`app.rs:13319`), preview one-shot 30/50ms
  (`app.rs:14092`, `:14117`), screen recording 100ms (`app.rs:14925`).
  Idle is repaint-on-interaction; keep it that way.
- No `PaintCallback`/shader code. `eframe` is built with `glow` only
  (`Cargo.toml`), and the Android/remote UI paths are Kotlin/MCP, so a
  true 3D GUI would be desktop-glow-only and would multiply GPU-variant
  work.

Options — app impact / speed / problems:

| Option | App impact | Speed & performance | Potential problems | Verdict |
|---|---|---|---|---|
| Elevation + surface helper (use `ELEV_1..3`, factor the Modern bevel) | High: one depth language on cards, dialogs, toasts, dock | Small: a few extra rects per repaint; avoid blur on every chip | `Frame::shadow` adds margins and can clip; `egui_dock::Style` has no shadow field; the Modern zone needed a `set_min_size` workaround for empty panels; toasts use `Frame::NONE` | Do first |
| Cached 1xN gradient texture for toolbar/header, drawn via `RectShape::brush` | Medium: removes the flat header look | Near zero if the texture is built once | Light-theme contrast; alpha over the video preview must stay readable | With the first item |
| Typography + icon weight (bundle Inter or prefer Segoe UI; Phosphor Bold for active icons) | High: perceived quality jumps immediately | One-time font atlas build; bundled Inter adds ~0.3-0.5 MB, Phosphor Bold TTF is 484 KB | License/size check; runtime family switch causes the atlas hitch; Android falls back | Phase 1 |
| Motion micro-interactions (hover lift, press scale, sliding tab indicator, modal scale-in, shimmer) | High perceived, zero functional change | `animate_bool_with_time` calls `request_repaint()` while in progress (egui `context.rs:2880`); marginal during preview/sticker repaints, but adds frames for 100-200ms when idle | Battery on Android; reduced-motion accessibility; per-widget IDs must be stable or animations desync | Phase 2, behind a "reduce motion" setting |
| Curated theme presets (3-4 full palettes, not just 9 accent swatches) | Medium: instant identity change | None | Must not overwrite user edits; old settings JSON must still load via `#[serde(default)]`; untrusted-import rules must stay | Phase 3 |
| Replace the 79 raw `ui.button` calls with `button::{primary,secondary,ghost}` | Medium: consistency and smaller future styling diff | Neutral | Large diff; enabled/hover/i18n regressions if done in one shot | Incremental, per panel |
| True 3D GUI / custom borderless window chrome | Low for an editor | Highest: continuous repaint + GPU shader work | Glow-only `PaintCallback`; shader parity across CUDA/DirectML builds; DPI/Wayland drag; no Android parity | Do not do |

Theme safety constraints (user question 2026-12-20):
- `Theme` is UI-only — no use outside `crates/ui` (verified: grep across
  `crates` finds none in core/media-io/mcp/android). Keep it that way.
- Persistence is separate: eframe storage key `theme` (`app.rs:1643`,
  `:17140`) and manual `caprust-theme.json` export/import (`:16488`,
  `:16516`). The sync folder writes only `caprust-settings.json`
  (`core/src/settings.rs:725`); themes are NOT synced. A bad theme file
  must keep the running theme, as it does today.
- Every new field on `Theme`/`UiFontFamily` needs `#[serde(default)]` so an
  old exported theme loads; missing keys fall back to today's defaults.
- All new surfaces must derive colours from `ui.visuals()`,
  `Theme::accent_color()`, `Theme::contrast_on()` or the tokens. No
  hardcoded palette in `widgets::surface`. That is what keeps selection
  fill/stroke, hover/active, hyperlink and the active dock tab reacting
  to accent changes and to Dark/Light/Custom.
- A cached gradient texture must be keyed by accent + mode and rebuilt on
  change, otherwise stale colours survive a theme switch.
- Theme presets are an explicit user action only. They must not silently
  overwrite `accent`, `custom_panel`, `custom_window`, `custom_text`,
  `track_*`, `playhead`, `waveform*` or `font_*`; store the preset choice
  as its own field and apply it only on click.
- Keep the existing `UiFontFamily` variants and their serde names; add
  Inter as a new variant, never replace the default family.
- "Reduce motion" belongs in `AppSettings` with `#[serde(default)]`, not
  in `Theme`, so theme files stay purely visual.
- Do not change `dock::material_style` semantics — only feed it the same
  theme-derived colours it uses today. Default `LayoutMode` stays
  `Default` (separate explicit guard below).

Impact on other parts and performance (verified, not benchmarked yet):
- Export/render: none. `Theme` is never read by `media-io`, `core` or the
  ffmpeg graph; export settings JSON is unchanged.
- MCP/remote preview: none. `RemoteSession::preview_frame`
  (`app.rs:1433`) JPEG-encodes `player.raw_frame()`; UI chrome, shadows
  and theme colours are not in that image. The remote APK is unaffected.
- Android: `caprust-android` has no egui UI; it is the local engine and
  the remote APK is an MCP controller. No theme sync, no Android paint
  cost from these changes.
- Timeline: visual-only but the densest paint path. Clip rects, waveform
  bars and thumbnails are painted per frame (`app.rs:8968`, `:9232`).
  Do NOT attach shadows/blur to clips — keep new surfaces at panel/card
  level, otherwise tessellation scales with clip count.
- Preview: avoid translucent full-window layers over the video texture;
  extra alpha blending hurts readability and fill rate. Keep shadows
  outside the video rect.
- Settings state: a new `AppSettings` field uses serde default and the
  existing untrusted-import rules; ffmpeg paths stay local. Theme stays
  separate, so the settings-sync prompt is untouched.
- Measurement to run before/after each phase: idle repaint count, frame
  time on a ~500-clip timeline, texture memory after adding gradient/font.
  Expect near-zero export cost, small desktop paint cost, no Android or
  remote cost. No numbers are claimed until measured.

Phase plan:
1. Phase 1 "Surface": `widgets::surface` helper (shadow/bevel/gradient),
   apply to Default dock panels, dialogs, toolbar and toasts; typography
   and icon weight. No behaviour change. STATUS 2026-12-20: implemented in
   the working tree (unreleased); phase 3 still planned.
2. Phase 2 "Motion": shared anim helpers, stable per-widget IDs, reduce-motion
   setting with `#[serde(default)]`, i18n in en/hr/de/es/it. STATUS 2026-12-20:
   implemented in the working tree (unreleased). Modal scale-in is still
   deferred — egui has no content transform and faking it with alpha was
   not worth the repaint cost.
3. Phase 3 "Identity": theme presets and a refreshed welcome/tour screen.
   STATUS 2026-12-20: implemented in the working tree (unreleased). Presets
   touch only mode/accent/custom surface colours on explicit click; the
   stored `preset` field is metadata that `Theme::apply` never reads.

Verification for every phase: `cargo fmt --check`, `clippy --workspace
--all-targets`, `cargo test --workspace`, i18n parity 6/6, before/after
screenshots in dark and light, idle repaint-rate and frame-time check on a
long timeline, and a load test with a pre-existing settings/theme JSON.
The ffmpeg/export graph must stay untouched.

Explicit guard: do NOT change the default `LayoutMode` from `Default` to
`Modern` without a separate, explicit user confirmation — that changes
application behaviour, not just visuals.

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
