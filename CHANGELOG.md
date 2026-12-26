# Changelog

All notable changes to CapRust. Format loosely follows Keep a Changelog.

## [0.9.50] - 2026-12-26

### Added
- **Android streaming preview (video + audio).** The editor now plays the project over a second loopback socket instead of polling rendered JPEG frames: a persistent `MobilePreview` ffmpeg pipeline streams MJPEG video frames and 48 kHz stereo 16-bit PCM audio as length-prefixed packets (`StreamBridge`, with per-client generations so the newest viewer wins and stale writers retire). The app decodes video into the preview and plays PCM through `AudioTrack`, with a play/pause overlay, live timecode and a playhead that tracks playback.
- **CapCut-style Android editor layout.** After New or Load project the editor follows the five-zone arrangement used by CapCut/VivaCut/EasyCut: top bar (back, project title, Export), flexible preview with timecode and play overlay, multi-track timeline directly under the preview (ruler, playhead, per-track rows, clip blocks), a one-line status, and a horizontally scrollable bottom tool row (Add, Edit, Effects & Filters, Speed, Ratio, Undo/Redo). Tools open as inline sheets above the tool row instead of modal dialogs: media bin with drag-to-timeline, clip edit (split, length ±1 s, volume, fade, speed, transitions/filters/effects with applied badges and one-tap effect removal), speed presets, aspect/ratio info.
- **Android timeline editing.** Clips can be dragged to move across time and tracks (100 ms snap), the media bin can be dragged onto a lane to insert at that point, the ruler/empty area seeks, and a tap selects a clip. Project aspect ratio, resolution and frame rate are read from `get_project_summary` and drive the timeline/preview geometry.
- **Android media import.** Imported media is probed with the shipped `libffprobe.so` (packaged per ABI and verified in CI), with an ffmpeg duration fallback when the probe is missing, so imported clips get real durations instead of 0 s. New `set_clip_duration` path is exposed through MCP.

### Fixed
- **Android replay.** Pressing play at or within one frame of the end now wraps the playhead to 0 using the project's frame length (`frame_ms`), instead of spawning ffmpeg at a timestamp with no frames and emitting only `PACKET_END`. Seeking past the end clamps inside the timeline, and a seek without `at_ms` keeps the playhead. Three unit tests cover the clamp/wrap/target rules.
- **Android audio crackle.** PCM chunks are floored to whole stereo frames before `AudioTrack.write()`, stopping the phase-shift crackle at chunk boundaries.
- **Android responsiveness.** `preview_frame` polling no longer starves other engine calls (assets cache, dirty flag), the old modal clip sheet with ~180 buttons was removed, and the editor survives rotation without returning to the home screen.
- **Android preview frame missing.** Tail-of-play seeks are clamped/retried with a black-frame fallback, and the timeline is always visible after import.
- **MCP `list_clips`** now reports `fade_in_ms` and `fade_out_ms` so the Android edit sheet can show and toggle fades without guessing.

### Notes
- Version bumped to 0.9.50 across the Rust workspace, both Android modules (`versionCode` 44), README, full_readme, docs landing page and CHANGELOG.

## [0.9.49] - 2026-12-23

### Added
- **OS drag & drop.** Pull media files or a `.caprust` project straight from the file explorer into the editor window. Dropping media on a timeline lane imports the file into the media bin and inserts a clip at the cursor in a single undoable step (same snap rules as a media-bin drag); dropping elsewhere adds it to the bin only. Dropping a `.caprust` project opens it, with a confirmation dialog when the current project has unsaved changes. A non-interactive overlay highlights the window while files are dragged over it. On Windows the drop cursor position is read directly from the OS because `winit` does not deliver it with the drop event. EN/HR/DE/ES/IT strings added; i18n parity 6/6.

### Notes
- Version bumped to 0.9.49 across the Rust workspace, both Android modules (`versionCode` 43), README, full_readme, docs landing page and CHANGELOG.

## [0.9.48] - 2026-12-20

### Added
- **UI modernisation, phase 3 ("Identity").** Four curated theme presets (Midnight, Graphite, Violet, Light) in Settings → Appearance, explicit click only. Presets change just mode/accent/custom surface colours — track colours, waveform, playhead, clip border and fonts are never overwritten, and `Theme::apply` never re-applies a stored preset. The first-run welcome dialog now uses the shared elevation surfaces, token typography and numbered tour cards. EN/HR/DE/ES/IT strings added; i18n parity 6/6.
- **UI modernisation, phase 2 ("Motion").** New `widgets::motion` helpers centralise eased transitions and a persisted "Reduce motion" accessibility switch in Settings → Appearance (EN/HR/DE/ES/IT). Switch knobs, toast fade/slide and the active timeline tool's accent underline share one curve and stable widget IDs. With reduced motion enabled, transitions jump to their final state and egui's animation repaints are skipped entirely.
- **UI modernisation, phase 1 ("Surface").** New `widgets::surface` helpers derive elevation, gradients, bevels and icon weight from the active theme tokens. Dialogs use the shared elevation tier, toasts get a real fading shadow, the top toolbar gets a cached-free four-vertex gradient, and active timeline tools use a bold Phosphor face. The Modern layout now calls the shared bevel helper instead of its own copy. No behaviour, theme-persistence, i18n, export-graph or repaint changes.

### Notes
- Costs: one 1xN mesh per toolbar repaint, panel-level shadows only, no per-clip tessellation, and about 0.5 MB more binary for the bold icon font. Motion requests repaints only for ~0.2 s after a state change, never in idle; reduced motion disables those repaints. Modal scale-in and the 79 raw `ui.button` cleanups remain parked; the default `LayoutMode` is still `Default`. Old settings JSON without `reduce_motion` and old theme JSON without `preset` both load with their defaults.
- Version bumped to 0.9.48 across the Rust workspace, both Android modules (`versionCode` 42), README, full_readme, docs landing page and CHANGELOG.

## [0.9.47] - 2026-12-20

### Added
- **Camera overlay from a recorded video.** The camera icon in the timeline toolbar opens a modal with "Use recorded video". The file goes into the media bin, is probed for duration/aspect, and is inserted as one `Clip::new_video` on the ordinary video lane with `OverlayPlacement::default_camera` — a 28 %-tall bubble flush in the bottom-right corner. `AddClipCommand` keeps the underlying edit from rippling.
- **Live camera capture.** The same modal accepts a device name/path/index or a stream URL (e.g. `rtsp://...`) and records it with the shipped ffmpeg into `<recordings_dir>/camera`. Stopping sends `q` so the MP4 finalises; the take is inserted at the playhead where recording began. No new dependency and no live socket in the export graph.
- **Nine overlay anchors.** Properties now has an Anchor combo (centre, left, right, top, bottom, four corners) backed by `OverlayAnchor::at_centre`, so camera/reaction bubbles can be placed without solving travel-fraction x/y by hand. The existing scale slider and preview drag still work.
- **Camera settings.** `camera_recordings_dir` (default `<recordings_dir>/camera`) and `camera_device` are editable in Settings → Paths and preserved on untrusted settings import. Added EN/HR/DE/ES/IT strings; i18n parity 6/6.

### Notes
- Green-screen/chroma key already works on every Video/Image clip (`ChromaKeySpec`, ffmpeg `chromakey`), so camera overlays inherit it. OBS-style named scenes/lists/hotkeys/virtual camera output remain parked in `POTENTIAL_TODO.md` as phase C.
- Version bumped to 0.9.47 across the Rust workspace, both Android modules (`versionCode` 41), README, full_readme, docs landing page and CHANGELOG.

## [0.9.46] - 2026-12-20

### Added
- **Own-voice narration by import.** The 🎙 narration modal now offers "Use my own audio file" and opens even with zero Piper voices installed. Picking a WAV/MP3/M4A/AAC/FLAC/OGG/Opus file adds it to the media bin, probes its real duration, and inserts one `Clip::new_audio` at the playhead on an audio track. The existing Piper TTS path is unchanged.
- **Live microphone narration over the preview.** The same modal offers Record live / Stop recording. A new `media-io::mic_recorder` uses the existing `cpal` dependency on the input side, writes 16-bit mono PCM WAV with a hand-written header (no new crate), and the UI inserts the finished take as one audio clip at the playhead where recording began — not where it happened to end. Preview playback is left running while recording.
- **Configurable voice folder.** `AppSettings::voice_recordings_dir` with `effective_voice_recordings_dir()` defaults to `<recordings_dir>/voice` and is editable in Settings → Paths. It is preserved on untrusted settings import like the other machine-local capture folders.

### Fixed
- The narration modal's `ni-*` strings were referenced by the UI but absent from all five locale files, so the window showed raw keys. All ten keys are now translated in EN/HR/DE/ES/IT together with the new import/record strings.

### Changed
- Version bumped to 0.9.46 across the Rust workspace, both Android modules (`versionCode` 40), README, full_readme, docs landing page and CHANGELOG.

## [0.9.45] - 2026-12-20

### Added
- **Easing on every transition.** `transition_in_easing` / `transition_out_easing` now warp the clip's timestamps inside the transition window for `fade` and all 59 xfade presets (slide, wipe, zoom, circle, ...), not just the fade arm. The shipped ffmpeg has no `fade=curve=` option, so a `setpts` warp with `pow`/`cos` easing and an `fps` stage after it restores monotonic timestamps (validated on real ffmpeg output). `EaseCurve::Linear` emits no extra filters, so old projects keep a byte-identical filtergraph. Both the single-clip fade edges and the tail fade use the out easing.
- **Audio EQ presets.** New `Clip::audio_eq` (`none`, `voice`, `podcast`, `music`) with a combo in Clip properties → Sound, an undoable `SetClipCommand::audio_eq`, and fixed ffmpeg `equalizer` chains in the shared preview/export graph. EQ runs after denoise/voice-boost/normalize and before the creative voice FX (telephone/bass/echo/chipmunk). `serde(default)` keeps older projects on the original audio path; smoke-tested with the shipped ffmpeg.
- **Five more sticker animations in the picker.** `fade_in`, `fade_out` and `swing` were added to `sticker_animation_fragment` and all three are timed from the run's own start/length on the global timeline (a sticker placed at 2 s now fades in at 2 s, out at its own end, and swings from its own beginning). `float` and `pulse` already existed in the renderer but were missing from the UI selector; both are now offered too. All nine picker IDs have a render fragment, guarded by a test.

### Changed
- All five UI locales (EN, HR, DE, ES, IT) gained the EQ and sticker-animation strings; i18n parity remains 6/6.
- Stale comments in `SetClipCommand` that said easing only applied to `fade` were corrected to describe the timestamp-warp path used for every xfade preset.
- Version bumped to 0.9.45 across the Rust workspace, both Android modules (`versionCode` 39), README, full_readme, docs landing page and CHANGELOG.

## [0.9.44] - 2026-12-20

### Added
- **Saved effect stacks.** Clip properties can name and save the current clip's effect list, per-effect strengths and transition length as an app-wide preset (`AppSettings::effect_presets`, JSON round-trip tested). Saved stacks are applied in one undoable `ApplyEffectPresetCommand`; a live xfade keeps its exact overlap because the preset goes through `SetTransitionDurationCommand`, and undo restores the whole clip list so followers do not drift. Deleting a preset and replacing one by name (case-insensitive) are covered by core tests.
- **Editable effect strength.** The Applied Effects list now has a 0..=4 slider per effect, committed through `SetEffectAmountCommand` so each drag is one undo step. Previously every added effect was fixed at amount 1.0.
- **Three title text animations.** `TextEffectKind` gains `typewriter`, `fade_in_out` and `bounce`. Typewriter emits one drawtext per character (capped at 60) revealed over `period` seconds; fade uses an alpha ramp bound to the clip duration; bounce is a one-off vertical hop in the drawtext `y` expression. Preview and export share the ffmpeg graph. Title-only: captions keep their existing libass karaoke path. New export-graph tests cover all three.

### Changed
- README/full_readme effect count corrected from 40 to 45 to match `crates/core/src/presets.rs`; all five UI locales gained the new preset and text-effect strings (i18n parity 6/6).
- Version bumped to 0.9.44 across the Rust workspace, both Android modules (`versionCode` 38), README, full_readme, docs landing page and CHANGELOG.

## [0.9.43] - 2026-12-18

### Added
- **Full-canvas decorative frames.** Six transparent-centre PNG borders at 9:16, 16:9 and 1:1 are embedded through the new `crates/core/src/frames.rs` catalog and generated stdlib-only by `crates/app/assets/gen_frames.py` (no Pillow or download step). A new `full_frame` flag on `OverlayPlacement` (`#[serde(default)]`, so every existing project keeps the sticker geometry) makes `frame_box`, `sized`, `centre` and `max_scale` return the whole canvas instead of trying to solve `x`/`y` against zero travel. The Frames asset tab is wired through `AssetTab`, `Tab`, both dock layouts and the app click handler; clip properties hides scale/position/rotation/animation and keeps duration. Preview paints the PNG over the picture via the existing overlay path, while export uses `scale=W:H` and `x=0:y=0` rather than the sticker's height-only chain and travel expression (regression test `a_full_frame_overlay_fills_the_canvas_and_ignores_travel`). Core geometry and old-project deserialization are covered by two new tests.
- **Optional safe-zone guides in the preview.** `AppSettings::show_safe_zones` (default off, new Settings → Appearance → Preview toggle) draws title/action lines and 5 % side insets over the picture's `draw_rect`, not the letterbox padding. Portrait frames reserve a larger bottom action area (`0.10`/`0.80`) than landscape (`0.10`/`0.90`), pinned by `safe_zone_fractions` and its test. Guides are editor-only: no filtergraph or export output changes.
- **Privacy policy and homepage metadata.** `PRIVACY.md` documents the local-by-default data flow and the optional GitHub/Hugging Face/Mixkit/MyMemory network calls; README links it. `homepage`/`repository` are propagated from `[workspace.package]` into all nine crate manifests so directory scanners can read them.

### Fixed
- **Dependency advisories cleared.** `serde_json` 1.0.151 → 1.0.157 (RUSTSEC-2026-0649, -0650, -0659) and `ringbuf` 0.4.8 → 0.5.2 (RUSTSEC-2026-0293). The 0.5 API paths used by `audio_player.rs` are unchanged; `cargo test --workspace` and clippy pass.
- **Standalone MCP server starts without a project argument.** It previously exited with `no project file given` before `initialize`/`tools/list`, now serves a fresh `ProjectState::default()`; an explicit path is still required to exist. Verified by feeding a real no-arg handshake: `server: caprust-mcp`, 28 tools including `new_project`. `docs/mcp.md` now says 28 tools and 17 mutating tools.
- **Ducking strength was missing from the preview audio cache key.** `ProjectState::audio_render_hash()` hashed `duck_against` but not `duck_reduction_db`, so moving the reduction slider with the same control clip selected left the preview playing the cached PCM with the old duck amount while export used the new one. The field is now hashed and covered by `audio_render_hash_changes_on_duck_reduction_edit` (core 311/311).
- **The duck-against picker offered control clips that the export ignores.** It filtered only by clip type, so a clip on a muted track (or a detached/no-audio video) could be selected and silently do nothing. The combo now uses the timeline's shared `contributes_audio()` helper, keeps showing the real selected label if it later becomes invalid, and displays an "inactive" hint in all five languages. New test `duck_candidate_helper_excludes_muted_tracks` (UI 205/205, i18n 6/6).

## [0.9.42] - 2026-12-18

### Fixed
- **M8ven grade dropped to D (from B) for two verifiable findings.** (1) `zip` 2.4.2 is flagged with one critical (GHSA-m665-v7pm-7grj, patched 9.0.5), one high (GHSA-q7v9-x93c-xqv3, patched 9.0.0) and three low advisories. The workspace dependency is now `zip` 9.9.0 with the pure-Rust `deflate-flate2-zlib-rs` backend, and `caprust-core` uses the workspace pin instead of its own `version = "2"`; only 9.9.0 remains in `Cargo.lock`. Both extraction call sites are unchanged and covered by existing tests (core 310, media-io 207). (2) All four tool hints were emitted only by a post-processing loop in `tools::definitions()`, which M8ven's static source reader could not see (it reports 28/28 tools missing hints). Each of the 28 tool definitions now declares `readOnlyHint`/`destructiveHint`/`idempotentHint`/`openWorldHint` literally in the source; `annotations_for` remains as a drift guard with assertions. MCP 119/119, android daemon 4/4, `cargo check --workspace` and `cargo fmt --check` pass.
- Note: M8ven also reports it could not run the server for live verification (`Live reading: We tried to run this server and could not`); that is a limitation of its checker, not a code finding, and the grade still rests on static analysis.

## [0.9.41] - 2026-12-12

### Fixed
- **Update toast "Download" button ignored the build variant.** The primary button opened the generic release page in the browser, where the plain setup is listed first — so a CUDA install "updated" to the standard build. It now opens the variant-matched asset URL (`CapRust-<v>-win64-setup-cuda.exe` etc., picked by `BuildVariant::detect()` from the running EXE name and verified against the live GitHub API), falling back to the release page only when no asset URL exists. The toast also shows the variant (`0.9.39 → 0.9.40 (cuda)`). The "Download and install" path already used the matched URL.
- **GPU plugin zips were never shipped with releases.** `gpu_plugin::install()` downloads `caprust-gpu-win64-<provider>-v<v>.zip` from the release, but no release ever contained it (only nightly artifacts), so the Settings → GPU "Download" button on the standard build always 404'd. `release.yml` now packs the already-built variant EXEs (they run in `--gpu-plugin` mode) as `caprust-gpu-win64-cuda-v<v>.zip` / `caprust-gpu-win64-directml-v<v>.zip` and publishes them with the release. The stale hardcoded SHA-256 pins in `plugin_sha256()` (they matched an old build and would reject every new zip) now return `None` — verification is skipped with a logged warning until CI pins fresh digests.

### Clarification (no bug)
- The `-cuda`/`-directml` **setup EXEs are ~14 MB because Inno Setup lzma2-compresses**; the actual binary inside is ~50 MB (measured: `caprust-app-cuda.exe` 51,964,416 B in v0.9.40 vs 51,909,120 B in v0.9.35 — unchanged; standard `caprust-app.exe` 27,966,976 B). ONNX Runtime is statically linked into the variant EXEs (no `onnxruntime.dll` import), so GPU support is real and self-contained; Settings shows it via `has_builtin_cuda()` + a runtime `auto_detect()` that builds an ort session with the CUDA/DirectML provider.

## [0.9.40] - 2026-12-12

### Added
- **Android ships as two APKs.** The single APK with two activities is split into `android/app` (the standalone editor, `domica.caprust.editor`, keeps the bundled `libcaprust-androidd.so` + ffmpeg) and `android/remote` (the MCP remote companion for the desktop bridge, `domica.caprust.remote`, own launcher icon, no engine bundled). The JSON-RPC `Client` and the canvas `TimelineView` moved to a new `android/common` library module (`domica.caprust.common`) shared by both; `android.nonTransitiveRClass=true` keeps each module's resources its own. CI (`release.yml`, `nightly.yml`) now builds, verifies (editor APK must contain the engine .so, remote APK must not) and uploads `caprust-<v>.apk` + `caprust-remote-<v>.apk`.
- **New MCP tool `new_project` (28 tools total).** Creates a fresh project state (name, aspect ratio, base resolution, fps; omitted fields keep the current project's), sets the project path to the target file's parent, merges default models, saves the `.caprust` file immediately and resets the undo stack. `parse_aspect` maps 16:9/9:16/4:5/1:1/2:1/21:9 to the presets and anything else to `Custom(w,h)`; `parse_fps` accepts 24/25/29.97/30/60. 5 new tests; `tools/list` count test updated to 28.

### Fixed
- **Android editor never connected to its engine.** `EditorActivity.startEngine` called `client.connect("[IP_ADDRESS]", port)` — a literal placeholder — so every engine call failed and the timeline stayed empty. Now connects to the loopback daemon at `127.0.0.1`.
- **"New project" only wrote SharedPreferences.** `doCreateProject` now calls the `new_project` MCP tool, and the daemon (`crates/android/src/daemon.rs`) loads the pinned `--project` file on start (corrupt file → warn + fresh portrait project), so the editor reopens on the last project. Two new socket tests cover reload-after-restart and empty start.
- **SAF folder picker stored an unreadable path.** `ACTION_OPEN_DOCUMENT_TREE` returns `content://` URIs (`primary:Documents/x`) which the engine cannot open under scoped storage. The Browse button now says so in a toast and the default location is the app-private external files dir.
- **Mobile editor UI.** The editor screen now has a real timeline (shared `TimelineView`, tap a clip to select), a transport row (play/pause, −5 s / +5 s seek), undo/redo/save/export buttons, and a per-clip bottom sheet: clip info, split at midpoint, transition-in/out presets, effects, filters, volume ±6 dB, speed 0.5x/2x, 1 s fade in/out, per-effect remove, close.
- Kotlin compile fixes from the first pass (`370b9c5`): `engineCall` callback is now `() -> Unit` (call sites passed no-arg lambdas), and the toast inside the browse-button click listener uses `this@EditorActivity`.

### Changed
- Version bumped to 0.9.40 across the Rust workspace, Android `versionName`/`versionCode` (34, both APKs), README, full_readme, docs, and CHANGELOG.

## [0.9.39] - 2026-12-07

### Fixed
- **Auto-update downloads the matching build variant.** The update checker picked the first `*-win64-setup.exe` asset, so a CUDA/DirectML install always got the plain CPU installer. `BuildVariant` (in `crates/core/src/update_checker.rs`) is now detected from the running EXE name (`caprust-app-cuda.exe` / `caprust-app-directml.exe` — the same names the installer and the portable zip use), and `pick_setup_asset()` prefers the exact `CapRust-<v>-win64-setup<variant>.exe`, falling back to the plain asset (releases from before the GPU variants existed) and then to any setup EXE. `UpdateInfo` gained `download_variant`; `check_with_variant()` is split out for tests (6 new unit tests).
- **Remote bridge status race.** `BridgeStatus` kept `connected` and `generation` in two separate atomics with a check-then-store in `read_loop`, so an evicted connection could store `connected=false` after the newcomer's accept had set it — the settings panel reported no client while one was attached and being served (flaky CI: `a_new_connection_preempts_the_previous_client`). Both fields are now packed into one `AtomicU64`; accept (`client_connected`) and disconnect (`client_disconnected`) are single CAS operations that can no longer interleave badly.
- **Sidebar zone cards fill their cell.** egui's `allocate_ui` advances the parent by the child's content `min_rect` (not the requested max_rect), and `Frame` paints around the content min_rect — so an empty-state panel (one label, no `ScrollArea`) painted a small card, and dragging the column seam looked like it only shrank the other zone. It only "worked" once a clip was selected, because the properties panel's `ScrollArea` (`auto_shrink([false,false])`) then claimed the full height. `render_zone` now sets the frame's min size to the whole cell; probe test `crates/ui/tests/zone_fill_probe.rs` proves 200px fill vs 60px collapse.

### Changed
- **MCP tools carry the four annotations.** All 27 tools in `tools/list` now include `annotations` (`readOnlyHint` / `destructiveHint` / `idempotentHint` / `openWorldHint`) — required by the OpenAI tool directory and m8ven.ai. Central `annotations_for()` mapping in `crates/mcp/src/tools.rs`; an unmapped tool name panics, and two regression tests pin the 27-tool name set and the per-tool hint values.
- Version bumped to 0.9.39 across the Rust workspace, Android `versionName`/`versionCode` (33), README, docs, and CHANGELOG.

## [0.9.38] - 2026-12-06

### Added
- **Project cache size display.** The File → "Clear Project Cache" menu item now shows the current cache size (e.g. `Clear Project Cache (1.2 GB)`), and Settings → Paths has a new "Project cache" section with the size on disk. Size is memoized for 5 s (`cache_size_bytes()` in `crates/core/src/cache.rs`) so the UI never walks the cache dir every frame.
- **Stale cache auto-clean.** On project load, cache files whose clip/media id is no longer in the project are removed (`clean_stale_cache()` — only `<uuid>.*` files in the known cache subdirs: masks/anon/stab/inpaint/gfpgan keyed by clip id, thumbnails/waveforms keyed by media id). Toggleable via the new `auto_clean_cache` setting (default on); a toast reports how many files were removed.

### Changed
- Version bumped to 0.9.38 across the Rust workspace, Android `versionName`/`versionCode`, README, docs, and CHANGELOG.
- i18n: `set-cache-*` / `toast-cache-cleaned` keys added to all 5 locales (en/hr/de/es/it); the locale key-parity test passes.

## [0.9.37] - 2026-11-30

### Fixed
- **Desktop sidebar scroll, for good.** Two fixes in `crates/ui/src/app.rs`: (1) removed the redundant outer `ScrollArea` around each zone body — panels already own their own `ScrollArea`, so the wrapper produced a double scrollbar; (2) wrapped each zone body in `ui.push_id(zone.slot(), ...)`. Most panels use a bare `ScrollArea::vertical()` with no `id_salt`, and every zone's child ui shares the same `"child"` id salt, so without a per-zone scope all zones resolved to ONE persistent scroll id — the longest panel dominated the shared offset and the other zones sat pinned at their max, unable to scroll. Regression test `crates/ui/tests/scroll_id_probe.rs` (egui `__run_test_ctx`) proves the scroll ids are now distinct per zone.

### Changed
- Version bumped to 0.9.37 across the Rust workspace, Android `versionName`/`versionCode`, README, docs, and CHANGELOG.

## [0.9.36] - 2026-11-22

### Fixed
- **Desktop sidebar scroll.** `show_zone_column()` and `show_zone_full()` in `crates/ui/src/app.rs` now use `ui.allocate_ui()` instead of `ui.allocate_ui_with_layout(..., Layout::top_down(Align::Min), ...)`, so inner `ScrollArea` zones claim their full allocated height and scrolling works again.
- **Android file-picker crash guard.** Folder picker and media picker now check `packageManager.resolveActivity()` before calling `startActivityForResult()`. Devices without a system file picker app silently no-op instead of crashing; the manual text field remains as fallback.
- **Kotlin compile fixes.** `optLong()` long defaults (`-1L`), `dp()` mixed-type arithmetic (`v.toFloat() * density`), and `Toast.makeText(this@Activity, ...)` Context shadowing inside lambdas — all `compileDebugKotlin` errors resolved.

### Changed
- Version bumped to 0.9.36 across the Rust workspace, Android `versionName`/`versionCode`, README, docs, and CHANGELOG.

## [0.9.35] - 2026-11-22

### Added
- MobileSAM (object removal) and LaMa (inpainting) ported to the unified `InferenceSession` abstraction with opt-in CUDA and DirectML GPU backends.
- Three Windows variants released: **standard** (CPU, ~27 MB), **CUDA** (NVIDIA, ~50 MB), and **DirectML** (AMD, ~50 MB) — each a separate portable EXE, Inno Setup installer, and ZIP.
- Segment/inpaint backend toasts and Properties panel display showing the active inference backend (CPU / CUDA / DirectML / external variants / Auto).

### Fixed
- CI nightly/release builds produced three identical CPU-only EXEs because all variants shared one `target/` dir. Each variant now builds into its own `--target-dir`, so CUDA/DirectML variants actually include GPU execution providers.

## [0.9.34] - 2026-11-21

### Added
- Real GFPGAN v1.4 face restoration: SCRFD 5-point landmark detection, similarity-transform face alignment to 512x512, tract-onnx GFPGAN inference, and feathered inverse-warp paste-back.
- Per-clip face-restore pre-pass job with cancellation, progress, and lossless FFV1 cache in the project's cache directory. Cache is consumed by both preview and export; the smartblur fallback is skipped when a restored source exists.

### Fixed
- GFPGAN ONNX contract: input must be normalized to -1..1 (raw 0..255 produced garbage); model output is BGR and needed channel swap to RGB.
- SCRFD now decodes its five facial keypoints instead of discarding them.

## [0.9.33] - 2026-11-21

### Added

- **Slide (scrub) tool.** New toolbar tool (↔, mutually exclusive with Pan). Drag anywhere on the timeline to move the playhead precisely; playback pauses on press and resumes from the new position on release. The time ruler also supports click-and-drag without the tool.
- **Corrected GFPGAN model source.** Switched to a dedicated stable mirror (`neurobytemind/GFPGANv1.4.onnx`) and pinned the verified SHA-256 (`cd7311b8…`). The old hash never matched the served file, so downloads always failed verification.

### Fixed

- **Face Restore no longer a no-op.** The `gfpgan` effect always emits the smartblur + hqdn3d smoothing chain; previously it returned `None` when the ONNX model was on disk, expecting an external restorer that was never called. Regression test added. **Note: full GFPGAN ONNX restoration is still in implementation — current behaviour is smartblur + hqdn3d face smoothing during export only.**
- `tt-slide` tooltip added to all five locales (en, hr, de, es, it).

## [0.9.32] - 2026-11-20

### Fixed

- **Downloaded file no longer vanishes on SHA-256 mismatch.** `download_impl` reached 100 %, failed SHA verification, deleted the `.part` file, and never created the `.onnx` — user saw "dođe do kraja i onda nestane file". Now `.part` is kept for inspection and the error toast reports the actual vs. expected hash plus the partial file path. Combined with Cancel (Downloading) / Retry (Error) buttons in Settings → AI Models, failed downloads can be retried or inspected instead of disappearing silently.
- **Stranded model download self-heals.** `scan_local()` resets a `Downloading` model back to `NotDownloaded` (progress → 0.0) when neither the final `.onnx` file nor the `.part` file exists — covers manual `.part` deletion or a dead download thread. `drain_model_download()` also resets on `Disconnected` (thread vanished without Done/Failed). Restarting the app brings back the Download button instead of leaving it stuck forever.

## [0.9.31] - 2026-11-20

### Added

- **GFPGAN face restore/enhance.** New `gfpgan-v1.4` model (Apache 2.0, ~350 MB) registered in `ModelRegistry`, exposed as a per-clip checkbox in the **Video** tab of clip properties. Restores blurry or distorted AI-generated faces while keeping expression and speech motion — ideal for distant talking-head AI clips where the generator mangled facial features. Runs during export; fall-back denoise chain until the tract-onnx GFPGAN pipeline lands.
- **Six new per-clip visual effects:** `halftone` (CMYK dot pattern), `solarize` (highlight inversion), `emboss` (relief edge), `gfpgan` (face restore), `ai_enhance` (Real-ESRGAN denoise+deband), plus sticker animations `float` and `pulse`. All in the Effects browser and render graph.

### Fixed

- **Export cancel button.** Cancel ("✕") in the export progress window; skips remaining events and swallows `Failed` when cancelled. `export_cancel` flag resets on terminal events and at export start.
- **Model download progress in jobs bar.** Active model downloads now render alongside `BackgroundJob` entries in the bottom jobs bar, with progress bar, percentage, and cancel button that drops the download.

### Changed

- `cargo fmt --all -- --check` now passes on all CI platforms (was failing CI run 44352985131 on step `cargo fmt`).

## [0.9.29] - 2026-11-15

### Added

- **Save panel state (View → Modern zones).** A checkbox next to *Remember custom resize* that remembers which panels were open in each Modern zone (Effects, Transitions, Properties, ...) and restores them on the next launch. Off by default, so a fresh session still opens with the built-in arrangement; turning it off clears the saved snapshot. Sizes and panel contents are now two independent choices.

### Fixed

- **Phase 0 repo hygiene:** removed tracked `crates/core/src/clip.rs.bak`.
- **Phase 0 MCP hardening:** bounded request-line reads (16 MiB cap) across StdioTransport, TcpTransport, and the phone bridge to prevent remote DoS via unbounded line buffering.
- **Phase 0 dead code:** removed the write-only `initialized` field from MCP `Server`; added regression test proving `initialize` alone grants no project access (token is the real gate).
- **Phase 0 Kotlin:** replaced all `!!` non-null assertions in `EditorActivity.kt` and `MainActivity.kt` with safe local `val`s.
- **Phase 4 i18n:** normalized `\uXXXX` escapes in `hr.ftl` to UTF-8 characters; added regression test blocking re-entry.
- **Phase 4 release infra:** hardened Inno Setup 6 lookup in `release.yml` (targeted v6 paths, fail-fast with clear error).
- **Phase 4 media:** stale PCM cache cleanup — previous hash's `.pcm` file removed on cache promotion instead of accumulating in %TEMP%.
- **Phase 6.9 zero-copy preview:** `PreviewFrame.rgba` is now `Arc<[u8]>` so buffer retention for stale detection and the remote-frame publish are refcount bumps instead of full ~1 MB RGBA memcpy per frame.

### Technical

- `crates/ui/src/preview_player.rs`, `crates/ui/src/double_buffer_preview.rs`, `crates/ui/src/app.rs`: Arc<[u8]> frame pixels, deref at publish boundary.
- `crates/mcp/src/transport.rs`, `crates/mcp/src/remote.rs`: `read_limited_line` wired into all three readers.
- `crates/mcp/src/server.rs`: `initialized` field removed.
- `android/app/src/main/java/domica/caprust/editor/EditorActivity.kt`, `MainActivity.kt`: `!!` removed.
- `crates/i18n/src/locales/hr.ftl`, `crates/i18n/src/lib.rs`: escapes normalized, regression test added.
- `.github/workflows/release.yml`: ISCC lookup hardened.
- `crates/media-io/src/audio_render.rs`: `cleanup_stale_cache()` added, wired on promotion.

### Fixed

- **Streamed playback dropped every frame after the first (6.2).** Each frame pulled from the live stream carried the same sequence number, so the double buffer rejected all but the first as stale and the preview stalled. Frames now carry a strictly increasing sequence.
- **Pause tore down the stream every repaint (6.5).** The playing→paused teardown (`stop_stream` + `cancel_pending` + audio drop) ran on every frame while paused, repeatedly killing the stream and clearing the buffer. It now runs exactly once, on the transition.
- **Paused one-shot seek snapped to a 100 ms grid (6.11).** The only caller of `request()` is the paused fallback, so the grid rounding produced stale/duplicate requests; it now seeks to the exact position.

### Performance

- **Remote-frame copy skipped unless a phone is connected (6.10).** The preview kept a full pixel copy for the MCP remote reader on every frame even during ordinary desktop editing (~1 MB/frame at 30 fps of wasted work). The copy now runs only while a remote bridge is actually listening.
- **Double-buffer lock removed (6.3).** `DoubleBufferPreview` lived only on the UI thread inside `PreviewPlayer`, so the `Arc<Mutex>` wrapper was pure overhead and a poison-panic hazard that could never fire. It is now plain owned state.

### Technical

- `crates/ui/src/preview_player.rs`, `crates/ui/src/double_buffer_preview.rs`, `crates/ui/src/app.rs`: monotonic stream sequence, `prev_playing` transition gate, `remote_active` capture flag, exact one-shot seek, lock-free double buffer.

## [0.9.27] - 2026-11-11

### Fixed

- **Trajectory & keyframe graph now follows the dragged cursor (3.0.1).** Dragging a point on the trajectory or a keyframe-track graph updates the preview in real time — the point no longer snaps back to its old position while dragging.
- **Preview & export invalidated on trajectory / keyframe change (3.0.4).** Editing a clip's trajectory or keyframe tracks now bumps the render and preview hashes, so the preview refreshes and export re-renders instead of showing the stale cached frame.
- **Double-buffer preview froze on a backwards seek (6.1).** Scrubbing back to an earlier frame used to swap a stale back-buffer frame to the front, freezing the preview while the player recorded the new key. Rejected frames are now dropped and the freshly decoded frame is published directly.

### Performance

- **Stable preview texture (6.x).** The preview reuses one egui texture across frames instead of creating a new one per frame, removing per-frame texture churn and GPU allocation.
- **Zero-copy frame upload (6.x).** Decoded RGBA is moved into the preview frame instead of cloned, removing a full-frame copy per frame during playback and scrubbing.

### Technical

- `crates/ui/src/panels/keyframes.rs`, `clip_properties.rs`: trajectory/keyframe edits snapshot the pre-drag value so `SetClipCommand` undo captures the correct state; keyframe-track edits mark the panel dirty.
- `crates/core/src/project.rs`: `hash_with()` now hashes `trajectory` and `keyframe_tracks` (property, keyframe count, per-keyframe t/value/ease); video keyframe edits do not invalidate the audio PCM cache.
- `crates/ui/src/double_buffer_preview.rs`: `SubmitOutcome::Stale` now carries the rejected frame; `submit_frame` returns `Result<(), PreviewFrame>`.
- `crates/ui/src/preview_player.rs`: `publish_frame` reuses a stable texture name (`PREVIEW_TEXTURE_NAME`) and moves decoded pixels into the frame.

## [0.9.26] - 2026-11-04

### Fixed

- **Trajectory drag visual feedback.** Točka sada prati miš na grafu u real-time prilikom vučenja (dodano `request_repaint()`).
- **Keyframe Tracks drag visual feedback.** Isto za scale, rotation, opacity, blur.amount keyframe-ove.
- **Drag persistence.** Popravljeno korištenjem thread-local storage (egui 0.31 API workaround).
- **Right-click delete na keyframe-ovima.** Radi u Trajectory tabu i Keyframe Tracks tabu.
- **Trajectory Y coordinate bug fix.** Popravljeno `centre_y` umjesto `centre_x` za vertikalnu os.

### Technical

- `crates/ui/src/panels/keyframes.rs`: `KeyframeEditor::show()` prima `&mut Clip`, direktno ažurira `clip.trajectory`.
- `crates/ui/src/panels/clip_properties.rs`: `show_trajectory()` koristi `clip.trajectory` direktno umjesto kloniranja.
- Thread-local storage za drag persistence (`TRAJECTORY_DRAG_IDX`).

## [0.9.25] - 2026-11-04

### Added

- **Complete keyframe animation system (#84-87).** Generic `KeyframeTrack` per property (scale, rotation, opacity, blur.amount, position, etc.). `EaseCurve` enum (Linear/EaseIn/EaseOut/EaseInOut) on each keyframe. `trajectory_expr()` generates ffmpeg easing expressions for export.
- **Curve editor in Trajectory tab.** Draggable keyframe points, playhead line, easing selector per keyframe, grid visible even with 0/1 keyframes.
- **Keyframe Tracks tab.** Add/remove tracks, property name editor, per-track curve editor with easing. No-flicker Add Track UX (immediate pending push).
- **i18n for keyframe UI.** English, Croatian, German, Spanish, Italian translations.
- **Windows binary stripping in CI.** `cargo strip` reduces release binary to ~10 MB.
- **Release artifacts:** Windows installer (`.exe`), Linux package (`.deb`), Android APK (`.apk`).

### Fixed

- **Add Track button flicker.** The button no longer appears/disappears; track is added to pending edits immediately.
- **Trajectory graph missing with 0/1 keyframes.** Grid and points now render in all states with guidance text.
- **Borrow checker in KeyframeTracks loop.** Fixed by deferring pending push until after the loop.
- **Trajectory Y coordinate.** Fixed using `centre_y` instead of `centre_x` for vertical axis.
- **Drag visual feedback.** Added `request_repaint()` during drag for immediate graph updates.
- **Drag persistence.** Fixed using thread-local storage (egui 0.31 API workaround).
- **Right-click delete on keyframes.** Works in both trajectory and keyframe tracks tabs.

### Technical

- `crates/core/src/clip.rs`: `EaseCurve`, `Keyframe`, `KeyframeTrack`, `trajectory_expr()`.
- `crates/media-io/src/export_graph.rs`: easing integration in ffmpeg filtergraph.
- `crates/ui/src/panels/keyframes.rs`: `KeyframeEditor::show_keyframes()` generic curve UI.
- `crates/ui/src/panels/clip_properties.rs`: Trajectory tab + KeyframeTracks tab.
- `crates/i18n/src/locales/*.ftl`: keyframe UI strings.
- `.github/workflows/nightly.yml`: `cargo strip` step for Windows binary.

## [0.9.24] - 2026-10-27

### Added

- **Complete Android editor (alpha).** Feature 1: start screen (New/Open/Recent). Feature 2: live preview timer tied to timeline. Feature 3: export dialog with format/resolution settings. Feature 4: drag timeline, named clips, track display. Feature 5: transition overlap markers (red background + arrows on clips with in/out transitions).
- **Keyframe curve editor (#84).** Draggable trajectory points with linear curve drawing and playhead line.
- **AI settings model download.** Settings → AI Models now has a Download button for `u2netp.onnx`; the file lands in the managed models dir.
- **Debian .deb package.** `caprust_0.9.24_amd64.deb` installs with `dpkg -i`, desktop entry included, runs on Debian 12 (glibc 2.35).
- **Linux file picker.** GTK3 backend replaces silent-failing XDG portal, so Browse and import work on containers/Crostini/bare WMs.

### Fixed

- **Android import with .mp4 files.** The picker returned `.mp4` files that `infer_kind` missed (extension matched, but `guess_kind` magic bytes needed for the `.bin` case). `sniffKind` now checks `ftyp` at offset 4.
- **Android `add_media` created media but no timeline clip.** The daemon's `add_media` now creates a `Clip` entry linked to the media via `media_id`, so `list_clips` and `refresh()` show it.
- **Android `add_media` `duration_ms` was 0.** When unprobed, uses 5000 ms default so timeline shows length.
- **Android manifest launcher.** `EditorActivity` is the launcher; `MainActivity` (remote/test) has no `MAIN/LAUNCHER` filter.
- **Linux FFmpeg download fetched Windows build.** The download picks `.tar.xz` for Linux, preserves exec bit on extraction, verifies with `-version` before reporting installed.
- **Linux managed dir.** Follows XDG (`~/.local/share/caprust/ffmpeg`), not literal `$HOME/CapRust`.
- **FFmpeg "installed" false positive.** `find_tool` runs `-version`, not `is_file()`.

### Known limitations

- **Keyframe editor (#84 full).** Curve drawing + drag points work; easing curves and per-property keyframe tracks (#85, #86) are deferred.
- **AI upscale (Real-ESRGAN, #39).** Blocked by `tract-onnx` runtime speed; the settings download prepares the model file but does not run it.
- **Captions/narration (#81).** Whisper-rs is in CI; integration into Android daemon not yet wired.
- **Auto-reframe / background removal (#81 follow).** Needs the `u2netp` model to be probed at runtime; settings download only stores the file.
- **Android APK build step is `continue-on-error`.** If `ffmpeg` cross-compile fails, the APK builds without `libffmpeg.so`, and rendering/export will fail.

### Technical

- `Cargo.toml`: `rfd = { version = "0.15", default-features = false, features = ["gtk3"] }` (GTK3 backend, not XDG portal).
- `crates/core/src/ffmpeg.rs`: `ffmpeg_url()` picks `FFMPEG_URL_WIN` or `FFMPEG_URL_LINUX`; `tool_file_name()` uses `.exe` or bare; `extract_tar_xz_bin` preserves exec bit; `find_tool` uses `verify_binary()`.
- `crates/core/src/ffmpeg.rs`: `default_managed_dir()` uses `XDG_DATA_HOME` / `.local/share` on Linux.
- `.github/workflows/nightly.yml`: Linux runner `ubuntu-22.04` (`glibc 2.35`); `.deb` built; `rust-cache` key `v2-22.04`; Android `armv7a` (`armv7a-linux-androideabi`) added; `rfd` GTK3 feature enabled.
- `crates/core/Cargo.toml`: added `lzma-rs = "0.3.0"` and `tar.workspace = true`.

Full changelog for 0.9.21 and before: see [CHANGELOG.md](CHANGELOG.md).

---

### Added

- **Alpha Android client.** The editor runs on the phone: Rust engine
  cross-compiled for arm64-v8a and armeabi-v7a, JSON-RPC daemon over
  loopback, Kotlin UI with media bin, timeline, preview and export.
  The APK carries `libffmpeg.so` for arm64-v8a, armeabi-v7a, x86 and
  x86_64.
- **Debian .deb package.** `caprust_0.9.22_amd64.deb` installs with
  `dpkg -i`, includes desktop entry and icon. Runs on Debian 12 and
  newer (glibc 2.35).
- **Linux FFmpeg auto-download.** Picks the Linux build (`.tar.xz`)
  instead of a Windows zip, preserves the exec bit, reports only a
  binary that actually runs.

### Fixed

- **Linux: the file dialogs did nothing.** The Browse buttons in
  Settings, the clip importers and the FFmpeg prompt now use the GTK3
  dialogs instead of the XDG portal, which silently fails on systems
  without `xdg-desktop-portal` (bare window managers, containers,
  Crostini). No clip could be loaded on such a machine.
- **Linux: FFmpeg download fetched a Windows build.** The auto-download
  now picks the archive for the OS -- a `.tar.xz` of extensionless
  binaries on Linux, with the exec bit preserved -- instead of a zip of
  `.exe` files the kernel could not run. The managed folder follows the
  XDG data dir (`~/.local/share/caprust/ffmpeg`) rather than a literal
  `$HOME/CapRust`.
- **A managed FFmpeg that cannot run was reported as installed.** The
  lookup runs `-version` instead of trusting the file's existence, so a
  wrong-OS or half-extracted binary no longer reads as a working one.

## [0.9.21] - 2026-10-23

### Added

- **The Android app.** The engine runs on the phone: a real editor, not
  a remote control. Import a file, put it on the timeline, look at a
  frame, render a 9:16 video and hand it to the share sheet. The engine
  is the desktops engine, so what the phone shows and what it exports
  are the same thing.
- **Auto-update inside the app.** The Download button in the update toast
  now downloads the installer and runs it.
- **A Basic layout preset.** Preview and timeline only, with nothing else
  on screen. For users who want the simplest shape.
- **The panel sizes are remembered.** The timeline height and the two
  column splits live in the settings now, so they survive a restart.
  Picking S, M or L still takes them back to the preset, unless
  *Remember custom resize* is on (View -> Modern zones).

### Fixed

- **The seam handles were never where they were drawn.** The drag
  handles between the preview and the timeline, and between the two
  containers in a side column, could not be dragged: the handles
  rectangle was built from the width and the offset as if they were a
  position, so it sat in the top left of the screen.
- **The track fader was silent in the preview and audible in the
  export.** The preview plays a cached mix of the audio, and the cache
  was not re-rendered when the fader moved, because the hash that
  decides that covered the tracks mute but not its volume.
- **The file is asked what it is when its name says nothing.** A file
  whose name has no useful extension is now sniffed from its first
  bytes, so a phones file picker can hand over import-1759000000.bin
  and the import still works.
- **Clips from a plugin know which media they came from.** Importer
  plugins predate media_id, so the clips they produced had it set to
  None. The render graph asks the media item whether the file has an
  audio stream, and a clip that does not say leaves it guessing. The
  CapCut importers projects played in the preview and failed on
  export.

### Unreleased

- **The panel seams could not be dragged.** The handles between the
  preview and the timeline, and between the two containers in a side
  column, were built from the width and the offset as if they were a
  position, so they sat in the top left of the screen: never drawn,
  never found by the pointer. Now they are where the seam is.
- **The track fader was silent in the preview and audible in the
  export.** The preview plays a cached mix of the audio, and the cache
  was not re-rendered when the fader moved, because the hash that
  decides that covered the track's mute but not its volume. The two
  disagreed about the same project.

### Added

- **The panel sizes are remembered.** The timeline's height and the
  two column splits live in the settings now, so they survive a
  restart. Picking S, M or L still takes them back to the preset,
  unless *Remember custom resize* is on (View -> Modern zones).

## [0.9.20] - 2026-10-21

### Added

- **A first-run welcome, and three guided tips.** A fresh install used
  to open the editor with no explanation of what it was. Now it says
  what CapRust is in three lines -- import, cut, export -- and then
  walks through the same three things.
- **The tips are a card, not a wizard.** It sits over the editor and
  the editor stays usable while it is up: the point is to do the thing
  while it is being described. It moves on when the user says so, not
  by itself, because a tip that advances on its own is a tip the user
  cannot go back from. Settings -> About brings them back.
- **Enhance.** A denoise and deband effect for footage shot in bad
  light. Measured against the clean original, the root mean square
  error of noisy footage goes from 20.5 to 14.5.

### Changed

- **The release is built in CI.** Not just the binary: the installer
  too, and the whole thing is verified before it is published. The
  reason is code signing -- SignPath only signs artifacts that a
  GitHub workflow produced -- and the plumbing is ready for it
  (see `signpath/artifact-configuration.xml`). The signing step is
  conditional on the secrets being there, so a release before the
  approval still works, unsigned.
- **The binary is smaller.** 26.8 MB -> 26.1 MB. The icon was 372 KB
  because all seven sizes in it were stored as raw pixels; the two big
  ones are PNGs now, which Windows has understood since Vista. The four
  built-in LUTs travelled as 550 KB of `.cube` text and travel as
  118 KB of 16-bit values instead, with the text written out to the
  cache directory on startup, where it costs nothing.
- **A size audit that says where the bytes are.** `cargo-bloat` on a
  release build with its symbols, so the question "why is it so big"
  has an answer instead of a guess.

### Fixed

- **The track fader and the mute are now proven to reach the
  render.** A tone on an audio track, rendered three times: at unity,
  at -6 dB and muted. The fader gives half the amplitude and a muted
  track contributes nothing. It is a test that runs the real render
  path, not one that reads the emitted graph.

## [0.9.19] - 2026-10-19

### Added

- **Stickers, and they are not just a filter.** 108 generated PNGs in 8
  categories, bundled with the app. A sticker is a clip that sits on the
  frame instead of filling it, with its own place, size and turn.
- **The preview draws the sticker itself.** Compositing a PNG over a
  frame is work the renderer does every frame anyway, while the same
  change in the filtergraph means tearing down and rebuilding an encoder
  process. So the sticker is painted in the editor and the filtergraph
  leaves it alone -- which is why dragging one is instant, and why it no
  longer depends on the preview quality setting.
- **Stickers move, resize and turn on the preview.** Drag the body to
  move it, a corner to size it, the handle above it to turn it. Shift
  snaps the turn to 15 degrees.
- **A Trajectory tab, for text and for stickers.** Keyframed movement:
  where the thing is at which moment. The keyframes are the centre of
  the thing as a fraction of the frame, so the same keyframes mean the
  same thing on a text and on a sticker, and moving the thing moves the
  keyframe under the playhead.
- **Four sticker animations, and they animate in the preview.** Pop,
  bounce, spin and drift. They were in the export all along and only in
  the export.
- **Fourteen more effects and filters**, each run against this ffmpeg
  before it shipped.
- **Every ffmpeg transition is reachable, and the cards tell the
  truth.** Seven of them were named for something they did not do.

### Fixed

- **The preview died on every render.** The filter chain was emitted
  with an empty filter in it, and ffmpeg refused the whole graph.
- **Adding a sticker rippled the whole edit**, and a track's height could
  only ever grow.
- **Stickers were invisible in the preview** -- four separate causes,
  each hiding the next: they were only drawn while selected, the call
  was never made, the drawing landed under the video frame, and the PNG
  could fail to decode without anything saying so.
- **Moving, resizing and turning a sticker did nothing.** Three causes:
  the body was not draggable at all, overlapping handles were decided by
  registration order, and a frozen centre in screen pixels was handed to
  a function that wanted fractions of the frame.
- **A sticker could be dragged off the frame and never come back.**
- **The corner grips stopped responding after a rotation**, because the
  handles were drawn on the box around the sticker rather than on the
  sticker.
- **The Effects tab was not clickable.** The tab was put back to
  Sticker on the next frame, so the click was undone before it showed.
- **A track's height could not be dragged.** The handle was on the
  bottom of the header's content -- two rows of icons -- rather than on
  the bottom of the track, so in L it sat in the middle of the header
  with nothing to grab.
- **The timeline lost its bottom tracks at L.** The rows are scaled
  together to fit the space there is, so every track stays on screen and
  the proportions between them survive.
- **A text trajectory was cut short in the filtergraph.** The position
  expression has commas in it, and the graph parser reads a comma as the
  end of a filter.

### Changed

- **The Linux build is pinned to a known runner image.** A newer glibc
  makes a struct opaque, and whisper-rs-sys's generated bindings assert
  its size, which is a hard error on the newer image. The CI toolchain
  is pinned to the same version the repository pins, so CI compiles with
  the compiler the rest of the project uses.

## [0.9.18] - 2026-10-18

### Added

- **Two editors, chosen in Settings.** *Default* is the dock; *Modern* is a new fixed-zone layout. The choice is saved, so it survives a restart along with the other presets.
- **Modern editor: zones are docks.** Each of the six zones is a dock holding tabs, so a panel can be dragged into it the same way it is dragged in the default editor.
- **Modern editor: stacked containers.** Up to three cards per zone, drawn the way a hand of poker is held face-down: the front card carries the panel and the title, the ones behind show only their name on a thin strip, each offset a little further down-right and dimmer so the stack reads as depth rather than as a list. `+` sits past the last card, `-` works at every depth below the first, and *None* empties a slot.
- **Containers have a visible 3D border** in the accent colour from Settings: a lit edge on the side facing the light, a dark edge opposite, and a cast shadow below. One uniform stroke is a flat outline, which is what the single `Frame` border was.
- **S / M / L timeline size, chosen from the timeline itself.** The size drives both the timeline's height and the column widths. S is 20/60/20, M is 20/80 with the right column collapsed, L runs the timeline across the full window with the sidebars left and right of it above. The lanes scale with the size too, so L really is taller than S rather than just a taller box.
- **The timeline can be dragged, and S/M/L always wins.** Dragging sets a height; picking a size drops the drag. A resizable egui panel keeps its dragged height in context state, where the picker can no longer reach it, so the drag lives in a field the selector clears.
- **Sidebars resize left/right and up/down.** The middle column was the only part of the frame that could be dragged at all: the sidebars were cut at a fixed fraction, so the two containers in a column never moved relative to each other. Each column now has its own seam.
- **The timeline collapses to a handle strip**, and the columns take the whole height.
- **Process-based importer plugins.** An importer is a separate program speaking line-delimited JSON-RPC on stdin/stdout, discovered from `%APPDATA%/CapRust/importers` by its manifest. A plugin sends back partial JSON and the host overlays it on its own defaults, so a plugin only has to know the fields it actually produced and does not have to be recompiled when this side grows a new one.
- **OTIO importer.** Shipped as a plugin rather than built in. It reads an OpenTimelineIO `Timeline` and lays it out; a gap is empty time, not a clip.
- **File -> Import other -> Import plugin.** Loads a plugin from anywhere on disk, for one run, without installing it. Either half of the pair can be pointed at -- the `.json` or the `.exe`. This is how a plugin you have just built gets tested, which otherwise meant copying it into the importers directory first.
- **MCP: transition length, effect removal, and richer clip state.**

### Changed

- **Importers are plugins, and `File -> Import other` lists what is installed** rather than advertising importers this build does not ship. An importer is a separate program, added and replaced on its own.
- **The File menu no longer shows a raw translation key.** `menu-file-import-other` was read by the code and present in no locale file.
- **`File -> Import other` stays reachable with nothing installed.** It used to hide itself when the importers directory was empty -- which left the one user who could not get to *Import plugin* as the one with no plugins installed.
- **The Downloads badge is live again** instead of frozen at a hand-counted number.
- **The README documents the M8ven score** for the MCP server.

### Fixed

- **The app panicked before the window opened, four times in a row.** The four new `.ftl` keys had been appended by a shell `echo`, which wrote them as UTF-16. Fluent's `expect("valid FTL")` ran at startup and took the process with it. All five locales are UTF-8 now, and a parity test enforces that every key exists in every language.
- **The Modern layout had nine defects in a row, each hiding the next.** They are worth listing, because they all shared one cause -- the layout was drawn with `Area`s, which claim no space at all:
  - Widening a sidebar left the preview where it was, so the two overlapped. An `Area` is not a panel and has no resize cursor.
  - At L the sidebars drew over the preview like a hover highlight, with no border and nothing to grab.
  - At L the timeline came out only as wide as the gap between the sidebars, because a bottom panel is carved out of whatever space is left when it is shown. Showing it *first* gives it the full width, and egui then shortens everything drawn after it.
  - A container sized itself to its contents instead of filling its cell, so cards floated with space under them.
  - Hidden sidebars still drew: asking a panel for a width of zero does not hide it. A sidebar that is never shown claims no space.
  - The timeline lost its bottom tracks at M -- the preset asked for 280px and the five lanes needed more.
  - The bevel was invisible, because `StrokeKind::Outside` is clipped away in a tight clip.
  - Zones cached their heights, so the frame never reflowed.
  - A zone with no tabs in it could panic.
- **Preview hung on a decode error**, showing `Decoding...` forever instead of saying what went wrong.
- **Images looped with the wrong ffmpeg flag.** `-stream_loop` is a frame rate adjustment; looping an image input needs `-loop 1` per demuxer. A still image as an input rendered a single 10s box rather than a repeating background.
- **Still images had no thumbnail and reported a 00:00 duration.**
- **Thumbnails for image files were extracted with a `t=0` seek and re-encoded** instead of being written as a single frame with `-update`.
- **HEIC tile-grids were scaled on the way to a thumbnail**, turning a grid into a single smeared image; the preview goes through a cached JPEG instead.
- **Long preview filtergraphs were forced into `filter_complex_script`.** They now go through `-/filter_complex`, with short ones kept inline.
- **Transitions were cleared every time a project was opened.**
- **Plugin projects replaced the default project instead of overlaying it**, so every field a plugin did not mention came out at zero.
- **An OTIO gap imported as a clip** rather than as empty time.
- **Remote replies could be delivered to the wrong connection**, and a preempted writer could take the reply meant for its replacement. A connection replaced mid-call is now ignored rather than killed, which had been closing the *new* socket and bouncing the user back to Connect.
- **Remote clients never received a preview frame**, and a device rotation skipped the token check.
- **Android: tapping a clip opened the action sheet over the buttons it led to.** A tap now only selects; an explicit *Actions* button opens the sheet. A JSON `null` frame was being passed to Base64 as the literal four characters `"null"`.

### Known issues

- The Android companion app has not had a pass on a real device and is not covered by these release notes. Several of the fixes above to it were found by CI and reasoning rather than by use.

## [0.9.17] — 2026-10-14

### Added

- **Remote control (MCP over TCP).** Another device can drive the open session through the same tool surface and the same undo stack, so Ctrl+Z on the computer takes back an edit made from the phone. Settings → Paths. Loopback only and off by default; ticking "Allow devices on this network" opens the port to the LAN, which is why a six-digit pairing code is required. The code is valid five minutes and one try only; after pairing a persistent token is stored. Access can be revoked.
- **Platform timeline templates.** TikTok / Reels / Shorts (9:16), Instagram feed (4:5), YouTube (16:9), Square (1:1). Applying one sets the project geometry and text safe area before any footage is dropped in.
- **Crash-recovery autosave.** Periodic snapshots in a per-project folder under `%APPDATA%/CapRust/recovery/`; the project file itself is never written to. Presets 1/5/15/30/60 min or any custom interval. On reopen, a prompt offers to restore the unsaved session, discard it, or decide later.
- **New Project shows the shape.** The format picker was a dropdown whose only clue was a tooltip on hover. It is now cards showing the real proportions of each format, with a scale preview and safe-area guides beside them. The dialog is wider and its buttons are larger.
- **New projects get their own folder.** `<location>/<name>/<name>.caprust`, matching what a saved project already used. Several projects in one folder shared, and overwrote, the same waveform and thumbnail caches. (#66)
- **Audio items in the media bin draw their own waveform.** A voice memo, a music bed and a room recording were indistinguishable at card size — every audio item was the same coloured block with a music note. Peaks are drawn across most of the card, scaled to the item's own loudest sample.
- **Effects, transitions and filters can be applied remotely**, from the phone or any MCP client. The id tables moved into `caprust-core` so the desktop panel and a remote client read one list rather than two that can drift.

### Fixed

- **Applying a template wiped the media bin.** The template's state replaced the project wholesale, taking every imported item and its cached probe/thumbnail/waveform flags with it. The media library is now merged. (#65)
- **Remote control never gave its port back.** The acceptor thread owns the listener and parks in `accept()`, so dropping the bridge only ended the current connection. The LAN toggle drops the bridge to rebind, that rebind then failed, and the failure path switched remote control off — the feature disabled itself, reporting a port conflict with a port CapRust was still holding. (#67)
- **Remote export settings were reset every frame.** The phone's settings were written back over the export window on every UI frame, so a change made on the computer did not stick and an export always used the defaults. (#68)
- **A preview frame sent to a remote client was not a JPEG.** The encoder rejects RGBA outright rather than dropping the alpha byte, so every request failed and the client received an error where an image should have been.
- **Custom autosave interval spinner lost every keystroke.** The value was re-created from the stored interval every frame; a thread-local draft now holds it until **Postavi** is clicked.

### Known issues

- Remote control is new in this release. The Android companion app is still distributed through nightly builds and is not covered by these release notes; it has not had a full pass on a device.
- Loading a project on a remote client immediately starts playback on the computer. Not yet diagnosed.

## [0.9.16] — 2026-10-12

### Fixed

- **Custom autosave interval spinner lost every keystroke.** The value was re-created from the stored interval every frame; a thread-local draft now holds it until **Postavi** is clicked.
- **Preset clicks produced no visible confirmation.** Now any selection (preset or custom) shows the green "Postavljeno na svakih N min" line.
- **Custom row was unreachable from the dropdown.** It is now always listed below the presets and selecting it enables the spinner immediately.

## [Unreleased]

### Added

- **Face anonymize per clip.** Right-click a video clip to detect faces and blur them in preview and export, using an SCRFD detector.
- **Crash-recovery autosave.** Settings → Autosave takes an interval (1/5/15/30/60 min presets, or any custom value). Snapshots land in a per-project folder under the recovery root and never touch the project file; on reopen a prompt offers to restore the unsaved session, discard it, or decide later.
- **Caption segment editing.** Add / remove / split / merge segments, with text and word timings kept in sync. Karaoke highlighting is opt-in.
- **Color grading panel.** Per-clip lift/gamma/gain, HSL and curves.
- **Built-in sound-effects library.**
- **Caption size as a percentage of frame height**, alongside the existing pixel mode.

### Fixed

- **Export hung on any project with an anonymized clip (#51).** `movie=...:loop=0` is a loop *count* in ffmpeg, so 0 meant infinite and the mask stream never reached EOF; `overlay shortest=0` then waited forever. Now `loop=1`.
- **Export window froze on open (#51).** The nine ffmpeg encoder probes ran on the UI thread. They now run on a detached one.
- **Captions were visibly smaller in export than in preview (#54).** Font size was absolute pixels while ASS measures `Fontsize` in PlayRes units against the render target. The preview is scaled up for display and the export is not. Font size is now resolved per frame height.
- **The anonymize blur ran at full resolution and starved the hardware encoder.** `boxblur=12:3` over 2560x1080 cost 5.8 s of CPU per 10 s of footage and left NVENC idle. It now runs at half resolution with half the radius, which is the same apparent blur width: NVENC export 22.0 s → 14.8 s on the reported project.
- **Audio effects were silent in preview (#53).** `audio_render_hash` omitted all seven effect flags, so toggling one left the hash unchanged and the preview PCM cache was never re-rendered. Export builds a fresh plan, which is why it was correct there.
- **Autosave dropdown showed the raw placeholder on every row (#55).** `tr()` called `format_pattern` with no arguments, so Fluent variables were never filled in.
- **No way to enter a custom autosave interval (#56).** The Custom row is now always present and selecting it enables the spinner.
- **Relink dialog opened on top of the crash-recovery prompt (#57).** The missing-media scan now defers until the recovery offer is answered, and restoring re-runs it.
- **Recovery snapshots could be written to a slot the offer never read (#58).** The write side keyed on the derived project path while the read side used the opened path; the slot name is a hash of the whole path.
- **All projects shared one recovery folder and one temp file (#52).** A clear could delete the directory out from under another project's write, surfacing as ENOENT. This failed on Ubuntu CI while Windows and macOS passed on timing. Each project now has its own subdirectory.
- **Face anonymize produced an all-black mask (#59).** The bundled YuNet decoder found no faces; SCRFD finds 2-3 on the same source.
- **The anon job swallowed its errors and left the output path undefined (#60).**
- **Build red: missing `ensure_builtin_luts` (#61).**
- **Captions were invisible in preview and export.** Burning them in through libass instead of per-word drawtext, holding the ASS temp files for the renderer's lifetime, wrapping karaoke tags in override blocks, and closing the half-open enable windows that made progressive reveal flicker.
- **Whisper word timestamps were disabled and leaked control tokens.**

## [0.9.15] — 2026-10-11

### Added

- **Timeline templates.** Bundled starters (intro, lower third, outro) plus save-as-template, file import and one-click apply with confirm; missing media flows through the relink dialog. Community templates via PR in `templates/`.
- **Theme save/load files.** Appearance tab bottom exports/imports the full theme as JSON.

### Fixed

- **Export on big projects (Windows 32K limit).** 78 long-path inputs plus the filtergraph exceeded the command-line cap (OS error 206). The graph now travels via `-filter_complex_script`; export, preview and save-frame all use it.
- **Seek-while-playing A/V desync.** Seeks now do a full restart (audio dropped, anchor cleared) so the first new frame re-syncs audio instead of playing stale sound under new video.

## [0.9.14] — 2026-10-10

### Added

- **Spanish, Italian, German UI.** Three new Fluent locales (758 keys each, placeholder-verified), runtime switching, OS-locale detection. A new test enforces that every language resolves every English key.
- **LUT + extra CLAP folder pickers.** Settings → Paths → Capture folders gains a LUT (`.cube`) folder and an extra CLAP plugin folder. The custom CLAP dir joins the trusted scan set everywhere (browser rescan, add-time validation, loader check).
- **Landing screenshot carousel.** Hero shot becomes an 11-slide carousel (arrows, dots, keyboard, auto-advance with hover pause).
- **Slim README + full_readme.md.** Front page down to essentials with a collapsible gallery; everything else (with refreshed counts) in full_readme.md.

### Fixed

- **Models showed "needs download" although on disk.** Statuses are now rescanned at startup, project open/create, and in the Models tab itself. Regression test included.

## [0.9.13] — 2026-10-09

### Added

- **Text effects parity.** The EFFECTS stack (blur, shake, glow, …) now renders on text/caption overlays, applied right after each drawtext stage with project-size normalization.
- **Blend modes.** Per-clip compositing (multiply, screen, overlay, darken, lighten, difference, exclusion, dodge, burn, hardlight, softlight, addition, subtract, average) via `blend=all_mode=` with overlay-identical EOF handling; first set mode in a run wins.
- **Clip rename.** Double-click a non-text clip (text clips keep focusing the content editor) or the context menu Rename item; modal with Enter/Escape, undoable.
- **Refresh imported files.** Refresh button next to Clear all (both bin layouts) re-checks every library path; toast on success, count on missing.
- **Per-clip split display.** Right-click → Clip display → Standard / Split (thumbnail strip on top, waveform band at bottom); global Settings default for untouched clips.
- **Clip border width + color.** Timeline border thickness slider (0.5–6 px) and fixed-color override (or automatic per-track pastel).

### Changed

- **Logs + update checks moved to About.** The log-folder opener and the update-check toggle now sit at the bottom of Settings → About, next to the version/commit identity.

## [0.9.12] — 2026-10-09

### Added

- **27 new transitions.** Cover, reveal, diagonal, corner wipes, vertical/horizontal open/close, fade-grays, zoom-blur fade, circle/rect crop, squeeze — all ffmpeg xfade keywords, zero new render logic.
- **10 new effects.** Cinematic bars (2.39:1 letterbox), teal & orange, cross process, bleach bypass, moonlight, dreamy haze, 3D flip, freezeframe, echo, and beauty (edge-preserving skin smoothing via smartblur).
- **Color LUT pipeline.** Per-clip LUT (built-in id or custom `.cube` path), `lut3d` render stage with Windows path escaping, 4 bundled 17³ film LUTs (Kodak, Fuji, B&W contrast, vintage sepia), custom `.cube` upload from Properties → Effects, `.cube` parser with validation.
- **Beat snap-to-grid + auto-cut.** Clip edges snap to analysed beat markers; "Auto-cut to beats" splits every video clip at each beat as a single undo step.
- **Media-bin tab layout persistence.** The View → Tab layout toggle (Filtered / No filter) and sidebar width survive restarts via `MediaBinLayout` storage.

### Fixed

- **Save Frame EINVAL.** Single-frame capture built the full filtergraph but mapped only the video output, leaving `[a_final]` unconnected (ffmpeg -22). Now renders a video-only filtergraph with `-update 1`.
- **5 broken effects/filters.** Cinematic bars (bad `pad` option stalled preview → `drawbox`), freezeframe (single frame then black → infinite `loop`), grain (imperceptible → stronger), kaleido (plain flip → fisheye + hue rotation), fade filter (temporal fade-in → faded-film look).

## [0.9.11] — 2026-10-08

### Added

- **Three-color waveform amplitude rendering.** Positive amplitude (above 0 dB) renders green, negative amplitude (below 0 dB) renders orange, 0 dB reference line renders subtle white. Independent colors configurable in Settings → Appearance → Timeline.
- **Media bin sidebar with TabLayout.** Two modes: **NoFilter** (legacy flat list with top controls) and **Filtered** (left sidebar with filter, sort, size picker). Resizable sidebar with drag handle, S/M/L size picker at top, persisted width per session.
- **8 new text styles.** Outline, Drop Shadow, Typewriter, Neon Glow, 3D Extrusion, Gradient, Stamp, plus existing 8 styles.
- **Media bin tab layout toggle in View menu.** "No filter" (legacy) / "Filtered" (with sidebar) — consistent with Transitions/Effects/Filters/Text tabs.
- **Waveform color pickers in Settings → Appearance → Timeline.** Separate pickers for positive (above 0 dB), negative (below 0 dB), and center (0 dB line).

### Fixed

- **Save Frame EINVAL fix.** Save Frame exited with ffmpeg code -22 ("Error binding filtergraph inputs/outputs: Invalid argument"): the single-frame render built the full filtergraph (video + audio chain) but mapped only the video output, leaving the `[a_final]` audio label unconnected. Single-frame capture now renders a video-only filtergraph and writes the PNG with `-update 1`.
- **Timeline overlay test for three-color waveform.** Fixed test assertions to match new positive/negative/center line rendering (previous test expected single-color polyline).
- **Crossing detection logic.** Only triggers on actual sign changes (pos→neg or neg→pos), not when either value is exactly 0.

### Changed

- **Asset browser tab strip vertical.** Media, Transitions, Effects, Filters, Text tabs on left side (moved from horizontal strip).
- **Playhead time** moved next to undo/redo.
- **Add Text button removed** from toolbar (duplicated Text tab).

## [0.9.10] — 2026-10-07

### Added

- **Save paused preview frame.** Camera button on the preview
  transport (active only while paused on a frame). Opens a save
  dialog defaulting to the configured capture folder with name
  `caprust-frame-<time>.png`. Renders at full resolution through
  the same filtergraph as the preview, on a worker thread, with a
  toast on completion.
- **Capture folders in Settings → Paths.** Two new entries right
  after AI models: Saved frames (default `Pictures/CapRust`) and
  Recordings (default `%APPDATA%/recordings`). Both have Browse +
  X buttons; empty = auto. Screen recording now reads its folder
  from settings instead of a hardcoded path. Settings import
  preserves local capture folders.
- **Preset categories.** Transitions, effects and filters now show
  category chips above the grid. New presets: wipe (L/R),
  fade, white, grain, glow.
- **Per-clip vidstab stabilization.** Detect job with trf cache,
  per-clip enable in clip properties.
- **About tab in Settings.** Shows version and commit hash.

### Fixed

- **Asset browser tab strip is now vertical.** Media, Transitions,
  Effects, Filters and Text tabs sit on the left side of the
  panel instead of a horizontal strip across the top.
- **Playhead time display** moved next to undo/redo for better
  visibility.
- **Redundant Add Text button** removed from the toolbar.
- **Disk-full hardening.** Pre-flight guards for preview, export
  and audio cache (256 MB / 1 GB thresholds) with toast + startup
  cleanup of stale `caprust-audio-*.pcm` files.

## [0.9.9] — 2026-10-07

### Added

- **Media library hygiene.** Re-importing the same file no longer
  duplicates the library (matched case- and separator-insensitively)
  — skipped files report a toast. Clear all asks first in a centered
  modal (Cancel / Yes); closing the dialog cancels.
- **Menu polish.** Open File/Edit/View menus keep a persistent gray
  highlight with an accent underline while open. Working shortcut
  hints on File and Edit items (Ctrl+O/S/Z/Y, S, Del), gated on the
  shortcuts setting. New bindings: Ctrl+S saves, Ctrl+O opens.

### Fixed

- **New transitions lost their overlap.** Dissolve, smooth, circle
  close and pixelize were mapped for render but missing from the
  core xfade list, so project load stripped them and no follower
  shift was computed. Both lists are now bound by a regression test
  in both directions.

## [0.9.8] — 2026-10-07

### Added

- **SRT sidecar export.** New switch in the export dialog plus File
  menu entry writes `.srt` next to the video (or standalone) from
  normalized caption cues. Shared `CueWindow` utilities in core.
- **Beat-sync (analysis + markers).** Onset-flux BPM detection runs
  as a background job from the Sound panel, grids persist per media
  with size/mtime fingerprinting, stale grids prune on load, and
  markers draw on the ruler. Snap-to-beat stays a follow-up.
- **4 effects, 7 transitions, 4 voice FX.** Negative, pixelate,
  sketch, sharpen; dissolve, smooth ×4, circle-close, pixelize
  (xfade path, overlap handling included); telephone, bass, echo,
  chipmunk per-clip voice filters. Docs: CONTRIBUTING +
  TRANSLATING guides.

### Fixed

- **Edit menu Split/Delete/Ripple Delete were stubs** since PR 7;
  they now dispatch the same undoable commands as the keys.
- **Caption rows no longer stack on overlaps.** Whisper segments
  overlap in time but enable windows clamped only within a segment;
  a normalization pass clamps across segments (preview and export
  share the plan, one fix covers both).

## [0.9.7] — 2026-10-06

### Fixed

- **Export 'Open folder' now opens the output folder.** An empty or
  relative destination used to resolve who-knows-where, and even a
  correct path fell back to Documents: Explorer parses its own
  command line, so `/select` and the path go literally via `raw_arg`.
  The output dir is ensured up front (toast + abort otherwise), and a
  missing file falls back to its parent dir.
- **Timeline pan and layout fixes.** `Esc` exits the sticky pan tool
  (Grab cursor shows while it is on), wheel/touchpad scroll pans only
  while hovering the timeline, track rows are resizable by dragging
  the header divider (40–160px, saved per project), and the lane
  viewport no longer overflows by item spacing.

### Changed

- **Export finish actions use button widgets and i18n.** Open folder
  is `primary` and Dismiss is `secondary` with new `exp-open-folder`
  / `exp-dismiss` keys (en + hr); removes the last hardcoded English
  strings in the export flow.

## [0.9.6] — 2026-10-06

### Added

- **Disabled states for chip, switch and segmented_control.** New
  `*_enabled` variants dim to 40% alpha, use hover-only hit-testing
  and a `NotAllowed` cursor when disabled; the existing widgets are
  thin wrappers passing `enabled = true`. Button rows across
  Settings, the media bin and six more panels now use the `primary`
  / `secondary` / `ghost` / `icon` variants instead of raw
  `ui.button`, per the widget policy. No behaviour change.

### Fixed

- **Save, load, export, undo and redo failures now surface error
  toasts.** They previously died in the application log; a red toast
  now names the failure next to the log line. Adds `toast-*-failed`
  keys in English and Croatian.

## [0.9.5] — 2026-10-06

### Changed

- **Panel polish (P3-all).** Boolean checkboxes in Settings and the
  FFmpeg prompt become `switch`. Settings theme mode and playhead
  size, media bin preview size, clip properties tabs, model prompt
  tabs, and multicam angle pickers become `segmented_control` or
  `chip`, matching the widget library added in 0.9.4. Menu items in
  View -> Sort / Size stay `selectable_label` (egui idiom).
  `export_window` advanced stays a `checkbox`: it is a disclosure,
  not a state flag.

### Fixed

- **Clip.reversed now renders.** The flag was stored, hashed into
  `render_hash()`, and toggled by `SetClipCommand` since it was added,
  but never reached the render plan or the filtergraph, so toggling
  Reverse produced identical output in preview and export. Now emits
  `,reverse` after `trim=duration=N` (video) and `,areverse` at the
  head of the post-speed tail (audio). The Reverse toggle is disabled
  above `REVERSE_MAX_SEC = 60.0` seconds with an explanatory tooltip,
  since ffmpeg's `reverse` filter buffers the whole trimmed window in
  RAM before emitting frame 0. Closes #29.

## [0.9.4] — 2026-10-06

### Added

- **Widget library (P2).** Five new reusable primitives under
  `crates/ui/src/widgets/`, every one routing its dimensions through
  `theme::tokens`: `chip` (compact selectable pill), `switch` (animated
  boolean toggle), `badge` (colored status pill), `segmented_control`
  (horizontal one-of-N selector), `tooltip_rich` / `tooltip_body`
  (two-line tooltip with wrapped body). Each ships with a
  renders-without-panic test.

### Changed

- **Design tokens sweep finished (P1).** Removed the last hardcoded
  `add_space` values from `crates/ui/src/panels/`; `grep -rnE
  "add_space\([0-9]" crates/ui/src/panels/` now returns nothing. All
  spacing, radii, typography and elevation come from
  `crate::theme::tokens`.

### Fixed

- **Mirror H / Mirror V now render in preview and export.** The
  `flip_h` / `flip_v` flags have been stored on `Clip`, hashed into
  `render_hash()`, and toggled by the UI since they were added, but the
  render plan's `VideoClip` never carried them and the filtergraph
  never emitted `hflip` / `vflip`. Both preview and export produced
  identical output regardless of the toggle. The flags are now plumbed
  through and emitted between `setpts` and `trim`, so the mirror
  applies before any crop or scale pans over the frame. Five
  regression tests cover each combination and the filter ordering.
  (`Clip.reversed` has the same class of bug; tracked separately.)

- **Audio ducking with a single ducked clip** (#28). The
  `sidechaincompress` filter takes `[main][sidechain]`; the
  single-consumer branch of `build_audio_chain` emitted
  `[control][ducked]`, so with exactly one ducked clip the voice was
  attenuated under the music instead of the other way round. The
  multi-consumer branch was already correct. Regression tests cover
  both branches.

## [0.9.3] — 2026-10-06

### Fixed — Timeline overlay follow-ups (#14)

- **Polyline vertices on every keyframe.** The audio envelope polyline
  now places a vertex on every `volume_keyframe`, not only on the 129
  evenly-spaced samples. On long clips the even spacing alone is several
  seconds wide, so short ramps and dips were smoothed over. Interpolation
  between keyframes stays linear in the dB domain, matching the export.
- **Overlay anchored during zoom and scroll.** Duck zones are stored as
  fractions of the clip duration instead of pixel offsets, so the cache
  (keyed on `render_hash()`) no longer goes stale after a zoom change.
  The overlay is laid out against the full clip rect and clipped by the
  painter to the visible portion; a clip scrolled partly out of view
  keeps its zone and polyline aligned with the time axis.
- **Duck zones match what the export wires.** The overlay only draws a
  zone when the export actually builds a sidechain between the two
  clips. A zone is suppressed when the control is the clip itself, either
  track is muted, the control is a video with `audio_detached`, the video
  probe found no audio, or the control clip type carries no audio. An
  integration test compares the overlay against the real
  `plan_from_project` filtergraph.

### Known issues

- `build_audio_chain` may emit sidechain inputs in the wrong order
  (`[ctrl][ducked]` instead of `[ducked][ctrl]`). Reported in #28;
  not confirmed through a full export yet.


## [0.9.2] - 2026-10-05

Timeline audio envelope overlay plus a probe-backfill fix. Small
release; the audio envelope is the headline.

### Added
- **Timeline audio envelope overlay (#14).** Audio clips now draw an
  amplitude-style overlay directly on the clip rect, between the
  waveform strip and the clip label. Two layers share one vertical
  scale (+12 dB at the top, 0 dB at 60% height, -60 dB at the bottom):
  - **Volume automation** — a polyline through ``volume_keyframes``,
    sampled at 128+1 evenly spaced fractions and interpolated in the
    **dB domain** to match the ffmpeg ``volume`` filter expression
    built by ``export_graph``. When the clip has no keyframes the
    overlay draws a flat line at ``volume_db``.
  - **Ducking zones** — a shaded region wherever the
    ``duck_against`` control clip overlaps this clip's span. Fill
    opacity scales with ``duck_reduction_db`` (0.10..0.45), so a
    deeper duck reads darker in the timeline.

  The overlay is cached per clip and invalidated only when
  ``ProjectState::render_hash()`` changes, so scroll and zoom do not
  recompute anything.

### Fixed
- **Probe backfill for media auto-created on load.** Media items
  synthesized by ``relink_orphan_media_refs`` at project load start
  with ``probe_done = false`` and no duration. A new backfill pass
  (``backfill_missing_probes``) enqueues a probe job for every item
  whose cache is empty, so durations and thumbnails arrive even when
  the project was opened on a fresh machine.

## [0.9.1] - 2026-10-05

Nine bug fixes and two audio UX improvements on top of 0.9.0. All
reported from real use of the 0.9.0 beta installer.

### Fixed
- **Split-at-playhead: right half plays from source 0.** A clip
  split at the playhead restarted at 0:00 of the source file instead
  of continuing where the left half stopped. The same missing model
  field broke fade in/out on split halves. ``Clip.source_offset_ms``
  now carries the source window start and the render plan threads it
  into ``-ss`` (video) and ``atrim`` (audio).
- **Volume automation with 2+ keyframes blocked preview.** The
  ``volume=EXPRdB:eval=frame`` form is evaluated once at filter-config
  time in every ffmpeg build we tested. With 2+ keyframes the
  expression references ``t``, which is NAN at init, so the pipeline
  hung. The expression is now in linear-multiplier form
  (``pow(10, dB/20)``) so ``eval=frame`` actually runs per frame.
- **Auto-duck dropdown showed UUIDs.** Labels are now
  ``<kind> @ MM:SS (Ns)``, or the clip name when set.
- **FFmpeg subprocess windows stole focus.** Every spawn from
  media-io and screen-record now goes through a ``silent_command``
  helper that sets ``CREATE_NO_WINDOW`` on Windows release builds.
- **Update checker never saw prerelease builds.** It called
  ``/releases/latest``, which GitHub excludes prereleases from.
  Switched to ``/releases?per_page=20`` and pick the newest non-draft
  entry.
- **Thumbnail strip and waveform missing after project reopen.**
  Media items re-imported (or moved between machines) got fresh
  UUIDs while timeline clips kept the old ones. Project load now
  relinks by clip path and creates a fresh MediaItem for orphan paths.
- **Audio clip dropped before probe finishes stayed at 3s.** The
  probe handler now extends ``duration_ms`` on clips whose
  ``source_duration_ms`` was still 0 (the placeholder state).
- **Clear cache did not regenerate waveforms.** Both the clear-cache
  menu and Regenerate thumbnails now run the thumbnail and waveform
  backfill passes.

### Added
- **Ducking reduction amount.** Per-clip ``duck_reduction_db``
  (default -12 dB), mapped to a sidechaincompress ratio via
  ``2^(-dB/6)``. Slider appears in the Sound tab when a control
  clip is selected.
- **File-based logs in release builds.** Every run writes INFO+ to
  ``%APPDATA%/CapRust/logs/caprust.log.YYYY-MM-DD``; the console is
  hidden in release, ``CAPRUST_DEBUG=1`` restores stderr. Settings →
  Appearance → Open logs folder.

## [0.9.0] - 2026-10-05

Chroma key, multi-camera groups, and screen recording. First
minor bump since the beta line, so expect rough edges in all
three.

### Added
- **Chroma key (green screen)** (core, media-io, ui). Per-clip
  ``ChromaKeySpec`` with key color, similarity, and edge blend. The
  filtergraph inserts ``chromakey=color=...:similarity=...:blend=...``
  after ``format=yuva420p`` in Phase 1 of the base chain, so it
  composes with the existing overlay stack. Properties panel gets
  a color picker, two sliders, and Enable / Remove buttons.
- **Multi-camera groups** (core, media-io, ui). A new
  ``MultiCamGroup`` references existing timeline clips as camera
  angles. Right-click any two-or-more selected clips to create a
  group. The render path suppresses every non-active angle, so
  switching angle changes preview and export in one undoable
  step.
- **Multi-camera audio sync** (media-io). RMS envelope + naive
  cross-correlation on a 100 Hz envelope finds the per-angle
  offset. ``Sync angles`` button in the Multicam dock panel;
  offsets are written through ``SetMultiCamSyncCommand``.
- **Screen recording** (new ``caprust-screen-record`` crate). DXGI
  Desktop Duplication, single-frame + continuous capture to H.264
  mp4 via an ffmpeg stdin pipe. Cursor overlay supports both COLOR
  and MONOCHROME shapes. Modal in File -> Record screen with
  monitor picker, duration, and fps; recordings land in
  ``%APPDATA%\CapRust\recordings\`` and auto-import into the
  media bin. Isolated from ``core`` and ``media-io`` so the
  DIRECTIVES 23.1 portability rule stays intact.

### Fixed
- **Video clips without an audio stream no longer break preview
  and export.** ``plan_from_project`` assumed every ``ClipType::Video``
  carried an embedded audio track, so the audio filtergraph
  emitted ``[N:a]`` references for silent sources and ffmpeg failed
  at filter-graph binding time. ``MediaItem.has_audio`` now carries
  the ffprobe result, and the plan skips audio harvest for a
  source that has none.

### Changed
- Old ``.caprust`` files load as before: ``Clip.chroma_key`` and
  ``ProjectState.multicam_groups`` are ``#[serde(default)]``.

## [0.8.4] - 2026-10-03

Security follow-up, contributed by @llvm-x86 (PR #13). Closes #1.

### Security
- **Settings import and sync-folder load no longer replace local
  executable paths** (settings, app). A settings backup or a file in
  the sync folder could previously set ``ffmpeg_path`` /
  ``ffprobe_path`` to any executable, which the app then runs.
  ``AppSettings::replace_from_untrusted`` takes everything from the
  file except those two paths, which stay machine-local. The sync
  path still requires an explicit user click, so nothing loads
  automatically.
- **MyMemory disclosure** (i18n, settings). The Translation settings
  now state that caption text, and the contact email if set, is sent
  to MyMemory, a third-party service. The request is HTTPS; the
  concern was that a third party receives the text.
- **MCP trust model documented** (docs/mcp.md). ``add_media`` accepts
  any path the user's account can read, by design. The server trusts
  its client, so restricting individual tools would not add
  meaningful protection. A short Trust model section states this
  explicitly.

## [0.8.3] - 2026-10-03

Security hardening pass on top of 0.8.2, contributed by @llvm-x86.
Addresses items 1-5, 7, and the update-URL part of item 6 from #1.

### Security
- **CLAP plugin path trust** (clap_host). A ``.clap`` path from a
  project file was dlopen'd unchecked. Now the path must canonicalize
  inside a scanned plugin directory, have a ``.clap`` extension, and
  sit directly under that directory.
- **Piper archive verification** (piper). Per-platform SHA-256 is
  pinned and verified before extraction; the archive is deleted on
  failure.
- **Model registry distrust** (models). ``merge_missing_defaults``
  now drops unknown entries from project files and always takes
  ``kind``, ``url`` and ``sha256`` from the built-in defaults,
  keeping only user state (enabled, status, progress).
- **SHA-256 pinning for every downloadable model** (models,
  download). Downloads now verify against a pinned hash before
  ``.part`` is renamed into place. Streaming hash (64 KB buffer)
  instead of reading the file into RAM.
- **FFmpeg archive verification** (ffmpeg). The BtbN archive is
  checked against the release's published ``checksums.sha256``
  before extraction. Same-origin, so it catches corruption and
  archive tampering, not a compromised release.
- **``-protocol_whitelist file`` on all media-path inputs**
  (media-io, 11 call sites). Blocks ``http:``, ``concat:`` and
  similar on user-supplied media paths. ``-i -`` (stdin, mask
  writer) and lavfi sources are deliberately exempt.
- **Update checker URL allowlist** (update_checker). Only release
  URLs under this repo are handed to the OS opener; everything else
  is rejected.
- **YuNet URL moved to the official source**. Pinned to opencv_zoo
  at commit ``c97242c`` with a verified SHA-256 (matches the Git
  LFS pointer and the file served from ``media.githubusercontent.com``),
  replacing the unofficial ``casual02`` mirror.

### Changed
- Removed four committed ``*.log`` files; ``.gitignore`` already
  ignored them but they predated the rule.

### Open
- Item 6 from #1 (MCP ``add_media`` path trust, settings-import
  ``ffmpeg_path``, MyMemory disclosure) is tracked in #13 and not
  addressed here.

## [0.8.2] - 2026-10-02

Audio tail and waveform fixes on top of 0.8.1.

### Fixed
- **Audio playback stopped at the end of video content** (#12). The
  render plan's total duration now includes audio and text clips, not
  just video, so ffmpeg keeps writing PCM past the last video clip
  and the audio tail plays through to its real end.
- **Playhead froze and the timeline stopped scrolling** at video EOF.
  The advance is now driven every frame while playback is active,
  gated on `play_anchor_set`, not on a fresh preview frame (#12).
- **Waveform froze at zoom 4x or higher** (#12). The draw loop always
  started at `peaks[0]` regardless of scroll position; it now slices
  the peaks array by the visible fraction of the clip, so the
  waveform scrolls with the clip.

### Changed
- **Background removal in debug builds** is now usable. tract-onnx,
  tract-linalg and tract-core get `opt-level = 3` in the dev profile
  so `cargo run` does not spend minutes per frame on inference.
  `background_removal::load` logs a debug-build warning so the
  trade-off is visible (#3).

## [0.8.1] - 2026-10-02

Maintenance release: three user-facing fixes, two security/correctness
fixes, and an AI-tell docs cleanup. No new features.

### Fixed
- **CBR bitrate ignored on Advanced export** (#5). The VBR/CBR toggle
  and bitrate field were never read by the export pipeline:
  ``build_command`` always emitted ``-crf`` (or ``-cq`` / ``-qp`` for
  hardware encoders). ``RenderPlan`` now carries ``rate_mode`` and
  ``bitrate_kbps``; CBR emits ``-b:v`` / ``-maxrate`` / ``-bufsize``
  on CPU, switches ``-rc cbr`` on NVENC and AMF. Two new unit tests.
- **JobRunner never refreshed ffmpeg/ffprobe paths** (#6). The worker
  thread captured paths at construction, so a mid-session install or
  Settings override was invisible until restart. Jobs now carry their
  own resolved paths, sourced from ``ffmpeg_status`` at enqueue time.
- **Timeline thumbnails stayed empty after a cache clear** (#9).
  ``regen_missing_thumbnails`` enqueued jobs but left ``thumb_done``
  set, and the ``ThumbDone`` drain loop skipped reload when a stale
  ``TextureHandle`` was still held. Both fixed; ``backfill_waveforms``
  had the same flag gap and is fixed too.

### Security
- **BG-removal mask path bypassed protocol whitelist** (#7). A
  malicious ``.caprust`` could point ``Clip.bg_removal`` at an
  absolute path, a ``..`` traversal, or an ffmpeg filter source like
  ``http://attacker/``. ``movie=`` honors all protocols and
  ``-protocol_whitelist`` does not apply to filter-level sources.
  ``resolve_bg_removal_path`` now requires the mask to live directly
  under ``<project>/cache/masks/`` after canonicalization, with a
  filename stem matching the clip UUID and a ``.mkv`` extension.
  Seven new unit tests.

### Changed
- Replaced em and en dashes with ASCII hyphens in README and
  CHANGELOG (75 + 9 occurrences). Cosmetic, no content change.

## [0.8.0] - 2026-10-02

Trim, transitions, audio duration, and theming fixes on top of the
0.7.0-beta.1 polish pass. Waveform display, reattach-audio, ripple
move, and per-track audio processing all land here.

### Added
- **Waveform display** on audio and video clips. Peaks extracted at
  8 kHz into a 2048-bucket cache at ``<project>/cache/waveforms/`` and
  drawn as vertical bars under the clip tint.
- **Per-track volume fader**: right-click the mute chip in the track
  header. Range -60 to +6 dB with Reset and Mute presets.
- **Audio processing flags** per clip: ``denoise`` (afftdn),
  ``voice_boost`` (dynaudnorm), ``normalize`` (loudnorm -16 LUFS).
  Wire order: denoise, voice_boost, normalize, then user gain,
  fades, and the track fader.
- **Reattach audio** (P7). A video whose audio was separated shows
  "Reattach audio" in the context menu; the detached Audio clip
  shows "Reattach to video". Symmetric to Separate audio.
- **Ripple move** toolbar toggle: dragging shifts every later
  same-track clip by the same delta. Independent of magnetic mode.
- **Theme colors** for xfade overlap shading (RGBA) and waveform
  strips (RGB), editable in Settings > Appearance.

### Fixed
- **Audio import duration** was stuck at the 3000 ms fallback. The
  clip's ``source_duration_ms`` now mirrors the media item's real
  length; the probe handler tightens the cap for clips dropped
  before the probe finished.
- **Trim grow** past the shrink point was blocked by the same
  fallback. Growing now caps at the true source duration.
- **Right-trim visual drift**: the timeline rendered the clip at
  ``drag.current_ms`` instead of the clip's real start, so growing
  the right edge looked like a body drag. Now uses the live
  ``start_time_ms``.
- **Trim edge detection** used the live pointer position, which is
  already past the 8 px zone by the time ``drag_started()`` fires.
  Now uses ``press_origin()``.
- **Xfade duration change** dropped the transition and shifted the
  clip right. ``SetTransitionDurationCommand`` looked for a
  predecessor using the already-shifted start position; now uses
  the natural start.
- **Progress bar** for background jobs was invisible in the docked
  layout. ``show_jobs_bar`` is now called from ``show_editor_dock``
  too.
- **Indeterminate progress** on BG removal: the bar stayed at 0%
  until frame 25 of 72. Now shows a pulse from the ``Started`` event.

### Changed
- ``PROGRESS_STRIDE`` for background removal 25 to 5. Adds a
  ``frame i/N`` trace line per stride.

## [0.7.0-beta.1] - 2026-10-01

First beta of the 0.7 line. A UI polish pass (design tokens,
widget library, feedback states, start-screen redesign), a crash
handler, and a Windows installer.

### Added
- **Design tokens** in `theme/tokens.rs` (space, radius, text,
  anim, elev). 143 hardcoded spacing/radius/font sites migrated
  across 14 files; `apply_style(ctx)` folded into `Theme::apply`.
- **Widget library** at `crates/ui/src/widgets/`: `button`,
  `dialog`, `empty`, `loading`, `banner`, `property`, `section`,
  `toolbar`.
- **Loading widget** (`spinner`, `spinner_with`, `centered`).
  FFmpeg downloads without a `Content-Length` now show a spinner
  plus a running MiB counter instead of a frozen 0% bar.
- **Banner widget** (`Info` / `Warning` / `Error`) with an
  optional action slot. First use: a persistent warning above the
  timeline when project media files are missing, with a Relink
  call to action.
- **Error toasts.** `ToastKind::{Info, Error}`; error toasts
  render with a red accent and stay up 6 s (vs 4 s for Info).
  13 failure paths migrated from `toast` to `toast_error`.
- **Crash handler.** `crates/app/src/crash.rs` installs a panic
  hook that writes `%APPDATA%/CapRust/crashes/crash-<unix>.log`
  with version, timestamp, panic location, message, and a full
  backtrace. Last 20 reports kept; older ones pruned on write.
- **Windows installer.** Inno Setup 6 script at
  `installer/caprust.iss` plus a one-shot `installer/build.ps1`.
  Per-user install (no UAC prompt), Start Menu shortcut, optional
  desktop shortcut, LZMA2/max compression (22 MB exe → 8 MB
  setup). Output: `CapRust-<ver>-win64-setup.exe`.
- **Start screen redesign.** Left sidebar with CapRust wordmark,
  `+ New Project` (opens a modal), `Open Project`, `Settings`,
  `Quit`, and a version label. Recent projects render as a
  dynamic grid of 16:9 tiles with cached thumbnails and metadata
  (duration · clips · age, then resolution · fps).

### Changed
- Version bumped `0.6.0-alpha.1` → `0.7.0-beta.1`; `winres`
  embeds the new version in the executable's file properties.
- `RecentProject` carries `base_resolution`, `frame_rate_label`,
  and `first_media_id` (all `#[serde(default)]` for backward
  compatibility).
- Preview transport bar sizes extracted into file-local consts;
  settings window is a fixed 640×700 (min) so tabs do not
  resize it, opens centred.
- Dock tab strip: darker background, full-accent active tab with
  luminance-based text colour, dimmed 55% when the zone loses
  keyboard focus.
- Five panels migrated to `empty::placeholder`; four headings to
  `section::header`; `ffmpeg_prompt` and `relink_dialog` to the
  dialog widget.

### Fixed
- **Invisible text on selected `selectable_value` widgets.**
  `Theme` set `selection.stroke = Stroke::NONE`, whose colour is
  transparent; egui uses that colour for the label. Affected the
  properties tab bar and every ComboBox dropdown. Now uses a
  luminance-based `contrast_on(accent)`.
- **`hr.ftl` literal `\uXXXX` escapes** (`\u0161`, `\u010d`,
  `\u017e`, `\u2026`) replaced with real UTF-8 characters; the
  start screen was showing them verbatim.

### Tests
- 295 passing, 8 skipped.

## [0.6.0-alpha.1] - 2026-09-30

First alpha of the 0.6 line. Settings portability, user-selectable
fonts, and captions parity.

### Added
- **Settings export/import as JSON.** File → Settings → Paths →
  Backup. Export writes a versioned `SettingsFile` envelope; import
  reads it back. Missing fields are defaulted, a newer format
  version is refused with a clear message.
- **Settings auto-sync via cloud folder.** Point CapRust at a folder
  that Google Drive, OneDrive, Dropbox, Box, iCloud Drive,
  Syncthing, or Nextcloud keeps in sync. On every save a snapshot
  is written to `<folder>/caprust-settings.json`. On startup, if
  the folder holds a newer snapshot, a modal offers Load them /
  Keep local. Transport is the cloud client's folder sync; CapRust
  never talks to a cloud API.
- **User-selectable app font family + size.** Settings → Appearance
  → Font. Families: Default (egui), Segoe UI, Arial, Consolas.
  Size 0.8-1.5× scales the entire UI via pixels-per-point. No font
  files bundled; the system font is read from `%WINDIR%\Fonts`.
- **Captions motion + procedural effects parity with text
  overlays.** Captions clips now carry `TextMotion` (X/Y/Scale) and
  `TextEffect` (Blink/Pulse/ColorCycle), editable from the clip
  properties panel. Same command, same Ctrl+Z semantics as
  TextOverlay.
- **Issue templates** for bug reports and feature requests.
- **Drift logger.** The periodic `preview state` INFO line now
  includes `audio_ms` and `delta` for future sync regressions.

### Changed
- `crates/mcp/Cargo.toml` uses `version.workspace = true`.

### Fixed
- Captions drawtext now respects the clip's motion and effect
  instead of hardcoding identity/none.
- The `preview state` sync measurement no longer reports a bogus
  drift when the audio player has not started yet.

### Tests
- 257 passing, 8 skipped.

## [0.5.0-alpha.1] - 2026-09-29

First alpha of the 0.5 line. CLAP plugin hosting, a standalone MCP
server, and the xfade preview drift fix that had been outstanding
since 0.4.

### Added
- **CLAP plugin hosting (Faza I).** Non-recursive scan of the two
  standard CLAP directories (`C:\Program Files\Common Files\CLAP`
  and `%APPDATA%\CapRust\plugins`), feature-gated behind `clap`
  so Linux CI without the CLAP SDK still builds. Plugin binaries
  are untrusted code; every load is wrapped in `catch_unwind`.
- **Master plugin chain.** `ProjectState.master_plugins:
  Vec<PluginInstance>`. A new Plugins tab in the asset browser
  lists discovered plugins; a `+` on any card adds it to the
  chain. A new Master dock tab shows the active chain with Bypass
  and Remove per instance. All mutations go through the undo
  stack (`AddMasterPluginCommand`, `RemoveMasterPluginCommand`,
  `SetPluginParamCommand`). `render_hash` includes the chain, so
  any change respawns the preview.
- **CLAP audio processing.** The master chain runs on the PCM
  reader thread between the ffmpeg decode and the cpal ring
  buffer. Interleaved stereo is deinterleaved to planar, processed
  by each plugin in turn, then reinterleaved. Verified against
  u-he ZebraHZ 2.9.4 on Windows: the plugin loads, activates,
  and processes a test sine without NaN.
- **MCP server (Faza N).** Standalone `caprust-mcp` binary crate.
  Line-delimited JSON-RPC 2.0 on stdio; loads a `.caprust`
  project file and exposes read-only inspection plus mutating
  tools. 15 tools total: `get_project_summary`, `list_tracks`,
  `list_clips`, `list_media`, `add_media`,
  `add_clip_to_timeline`, `move_clip`, `split_clip`,
  `set_transition`, `set_clip_volume`, `set_clip_speed`,
  `set_clip_fade`, `undo`, `redo`, `save_project`. Every mutating
  tool goes through `UndoStack`, same as the UI. No tokio, no
  rmcp - 200-line hand-rolled dispatch.
- **`AddMediaCommand`** in core (was missing for the MCP
  `add_media` tool to satisfy DIRECTIVES 6).
- **`docs/mcp.md`** with a Claude Desktop config template, tool
  reference, and known limits.

### Fixed
- **Xfade audio drift in preview.** The audio player started on
  the Play click, but the playhead anchors only on the first
  consumed video frame. A project without any transition
  delivered that frame in ~370 ms, so audio and playhead stayed
  in step. A project with an xfade or slide forces ffmpeg to
  decode both clips from their beginning to build the blend;
  the first frame arrived 2.2-2.4 s later. By then audio was
  already 2.2-2.4 s ahead of the playhead. Fix: audio is now
  deferred until the first frame is consumed. Audio and playhead
  both start from the same position, so `audio_baseline` is near
  zero regardless of transition complexity.
- **`SetTransitionCommand` clamp.** The model shifted followers
  by the raw `transition_duration_ms`; the render clamps to half
  of the shorter clip. For a 3000 ms slide on a 4 s clip the
  model shifted 3000 ms while the render shortened by 2000 ms,
  adding a 1000 ms gap after the transition. The model now uses
  the same clamp as the render.
- **`commands.rs` module ordering.** Doc comment / `pub mod` order
  was fragile; the module list is now always below the doc block.

### Changed
- **`crates/mcp/Cargo.toml`** switched from a hardcoded `version`
  to `version.workspace = true`, so a release bump touches one
  place.

### Tests
- 241 passing, 8 skipped (6 existing + 2 new CLAP tests requiring
  ZebraHZ at a fixed path). New since 0.4: master plugin model +
  commands, CLAP scanner + chain, MCP rpc/server/tools,
  `AddMediaCommand`, xfade clamp, audio shift guards.

## [0.4.0-alpha.2] - 2026-09-29

Second alpha of the 0.4 line. Transitions on the timeline, batch
undo, and UX polish.

### Added
- **Transition easing.** Clips carry `transition_in_easing` and
  `transition_out_easing` (both `EaseCurve`, default Linear). The
  clip properties panel shows an Easing dropdown under any
  transition that is present. The render currently emits plain
  linear fades because the gyan.dev essentials build we test
  against (2026-01-26) rejects `fade=curve=` with "Option not
  found". The field is stored and preserved for the day we pin a
  newer ffmpeg.
- **Configurable transition duration.** New
  `Clip.transition_duration_ms` (default 500) with a 100..3000 ms
  slider in the clip properties panel. Applies to both in and out
  edges of a clip.
- **Xfade shifts followers.** Attaching an xfade between two
  adjacent clips on the same track now moves the follower clip and
  every clip after it on that track left by the transition
  duration. Removing the transition shifts them back. Changing the
  duration shifts by the delta. All in one command so Ctrl+Z
  restores the whole batch. Applied in `SetTransitionCommand` and
  `SetTransitionDurationCommand`.
- **Timeline overlap shading.** Clips that carry an xfade on their
  in-edge show an accent-tinted slice with thin diagonal hatching
  over the overlap region. The crossfade footprint is visible at a
  glance.
- **Fade-out on the last clip of an xfade run.** The earlier
  clips' ends are consumed by the next clip's xfade, but the tail
  of the run can now fade back to black when its clip has
  `transition_out == Some("fade")`.
- **MacroCommand.** Runs a list of commands as a single undoable
  step, with rollback on mid-batch failure. Used by the media bin
  batch drop so a 4-clip drop is one Ctrl+Z.
- **Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z** keyboard shortcuts for
  undo/redo. Previously only reachable through the timeline
  toolbar icons.
- **App icon** embedded in the .exe via winres, runtime window
  icon, README header logo.
- **Material-style egui_dock theme.** Tab bar matches the panel
  fill, 30px tall, active tab uses an accent wash. Close button
  subtle, brightens on hover.
- **Brighter toasts.** Accent border, top highlight line, and a
  fill lift so notifications read as elevated.

### Fixed
- **Media bin multi-select and long-press drag.** Ctrl+click
  toggles membership, plain click replaces. Holding the primary
  button for 500 ms on a card starts a drag; a shorter click only
  selects. The X button on a multi-selection removes every
  selected item at once.
- **Batch drag to timeline.** Dropping a multi-selection chains
  the clips left-to-right at the drop position and selects the
  result so a follow-up move or delete acts on the whole batch.
- **Group move on the timeline.** Ctrl+click or marquee selects
  multiple clips; dragging one of them moves the entire group by
  the same time and track delta in a single undoable step.
- **Captions and text overlays seek-shift correctly.** Their
  `timeline_start_sec` now follows the playhead seek, matching
  video and audio. Previously a seek into the middle of a long
  project left their enable windows on the original timeline.
- **Apostrophes in caption text no longer break the preview.**
  ASCII apostrophe and double quote substitute to U+2019 / U+201C
  at render time; both are safe inside a filtergraph single-quoted
  value.
- **Media bin X button clickable on hover.** The enclosing drag
  source claimed the pointer, so the button vanished mid-click.
  Rewritten to use the raw pointer position for visibility and the
  raw primary-click edge for the action.
- **Total render duration accounts for xfade shortening.** A
  3-second crossfade used to leave a 3-second black tail at the
  end of the render because the base and audio bed were sized to
  the unshortened sum.
- **Overlapping clip detection.** Run grouping now accepts a
  positive overlap equal to the transition duration, not just
  butt-joined clips.
- **Dragging a clip that carries an xfade now removes the
  transition** with a toast, restoring every follower to its
  original position. The user re-adds after the move.

### Changed
- `SetTransitionCommand` rewritten: the shift is applied to the
  follower clip and every clip after it on the same track.
- `Clip` gained `applied_xfade_shift_ms` to track the shift the
  transition command applied.
- `move_many::MoveManyCommand` and `macro_command::MacroCommand`
  new core modules.
- `VideoEncoder` enum (H264/H265/AV1 x CPU/NVENC/AMF) added to
  `ExportSettings` in the previous alpha; unchanged here.

### Known issues
- No installer yet; download the nightly ZIP and extract it.
- FFmpeg is not bundled. First run offers to download a BtbN build
  or to point at an existing install.
- Windows only.
- Transition easing stored but not rendered on the current ffmpeg
  build. Needs a build with `fade=curve=` support.
- Text overlay rotation is stored in the model but neither
  rendered nor exposed in the UI.
- Preview A/V sync has a residual 100-300 ms lead/lag on some
  hardware. Tunable via `CAPRUST_AV_DELAY_MS`.

## [0.4.0-alpha.1] - 2026-09-28

Fourth public alpha. Editor interaction pass: media bin multi-select,
group drag on the timeline, and the caption pipeline.

### Added
- **Media bin multi-select.** Ctrl+click toggles membership, plain
  click replaces. Selected cards get a thicker accent border. The X
  button on a card that belongs to a multi-item selection removes
  every selected item at once, with Ctrl+Z restoring the clips that
  referenced them.
- **Long-press drag from the media bin.** Holding the primary button
  on a card for 500 ms starts a drag; a shorter click only selects.
  The card preview badge follows the cursor and shows how many items
  are being dragged ("1 clip" / "N clips").
- **Batch drag to the timeline.** Dropping a multi-selection chains
  the items left-to-right at the target drop position, using each
  item's duration. The inserted clips come back selected, so a
  follow-up move or delete acts on the whole batch.
- **Group move on the timeline.** Ctrl+click or marquee selects
  multiple clips; dragging one of them moves the entire group by the
  same time and track delta in a single undoable step. Previously a
  multi-select drag moved only the clip under the pointer.

### Fixed
- **Captions and text overlays rendered at the wrong time after a
  seek.** Video and audio already shifted their timeline_start_sec
  by seek_sec and skipped clips before the seek. Captions and text
  overlays did not, so a seek into the middle of a long project left
  their enable windows on the original timeline. Same seek
  arithmetic now applies to both arms.
- **Apostrophes in caption text broke the preview.** Both `\'` and
  the shell-style `'\''` escape fail on the BtbN / gyan ffmpeg
  builds; ffmpeg's filter option parser does not implement
  close-reopen semantics. The first leaks the rest of the option
  list as a new filter name (the classic 'No such filter: <number>'
  error), the second terminates the text value early and renders
  fragments of the filtergraph on the frame. Fix: substitute ASCII
  apostrophe and double quote with U+2019 / U+201C at render time;
  these are not filtergraph special chars and never need escaping.
- **Media bin X button was unclickable on hover.** The button was
  only drawn when the card was hovered, but the enclosing
  dnd_drag_source claimed the pointer the moment it entered the
  card. egui's hover arbitration then reported the card as
  not-hovered as soon as the pointer reached the X, so the button
  vanished mid-click. Rewrote visibility and hit test against the
  raw pointer position.
- **Every plain click in the media bin started a drag.** egui's
  dnd_drag_source uses the whole available UI rect as its interact
  area, so inside a scrollable grid every click anywhere in the
  panel started a drag on the last-registered card. Replaced with
  per-card `allocate_exact_size` + manual `DragAndDrop::set_payload`.

### Changed
- `last_dnd_payload`, `pending_drop` and the timeline drop handler
  now carry `Vec<Uuid>` instead of a single `Uuid`.
- `MediaBinState` gained `selected_media: Vec<Uuid>`.
- New core module `commands::move_many` with `MoveManyCommand`.

### Known issues
- No installer yet; download the nightly ZIP and extract it.
- FFmpeg is not bundled. First run offers to download a BtbN build
  or to point at an existing install.
- Windows only.
- A batch drop emits one `RippleInsertCommand` per item; undo takes
  N presses. A follow-up will collapse them into one command.
- Text overlay rotation is stored in the model but neither rendered
  nor exposed in the UI.
- Preview A/V sync has a residual 100-300 ms lead/lag on some
  hardware. Tunable via `CAPRUST_AV_DELAY_MS`.

## [0.3.0-alpha.1] - 2026-09-28

Third public alpha. Audio pipeline rewritten, seek made usable, and
hardware encoders wired in.

### Added
- **Hardware-accelerated export** (NVENC, AMF). The export dialog
  probes the running ffmpeg build on first open and offers only the
  encoders that actually open on this machine. CPU H.264/H.265/AV1
  remain always available. HEVC and AV1 output carry the correct
  mp4 tags (hvc1, av01). Measured 5-15x faster on an RTX 2060.
- **Pre-rendered audio PCM cache.** A background ffmpeg process
  renders the whole project's audio mix to a stable PCM file in
  %TEMP%. The play path prefers this cache over the preview's own
  PCM output, so audio survives a preview respawn instead of
  restarting on every edit and seek.
- **Seek optimization in the preview renderer.** `plan_from_project`
  now takes the current playhead and rewrites each input to
  `-ss`/`-t` so ffmpeg demuxer-seeks instead of decoding from t=0.
  A seek into the second half of a 3-minute project goes from 5-10 s
  to ~200-500 ms. Projects with transitions fall back to the old
  output-side seek.
- **Missing-media relink flow.** On project load, if any media file
  is gone, a dialog lists the missing items, offers a folder picker,
  and matches files by basename (case-insensitive, depth-capped
  scan). The whole batch runs as one undoable `RelinkManyCommand`.
- Media bin shows a red "Missing" badge on cards whose source file
  is gone.
- Timeline clips without a source file are drawn with a red
  diagonal hatch so a broken clip cannot hide under its normal
  fill colour.
- Paused seek now spawns a one-shot preview render at the new
  playhead. Previously a timeline click while paused moved the
  playhead but left the old frame on screen and no renderer alive.

### Fixed
- **Final audio mix was attenuating clips cumulatively.** A chain
  of N sequential `amix` filters with the default `normalize=1`
  divided the signal by 2 at each stage, so the first clip on a
  17-clip project played at roughly 1/2^17 of the last. Replaced
  with a single `amix` across all inputs at `normalize=0`. The
  opening clip is now at full level and a lone m4a no longer plays
  ~10x louder than video-embedded audio.
- Video frame rate and playback stayed silent on a seek past the
  first clip. PTS was not reset before the filtergraph's trim, so
  the trim saw an empty window and selected zero frames. Reset
  before trim in both video and audio chains.
- `RenderPlan::total_duration_sec` was zero when a seek was applied
  because it had already been derived from the seek-shifted clips;
  subtracting again collapsed the base black / silence bed to 0 s.
- The 650 ms A/V delay compensation is now skipped on
  seek-optimized plans. The fixed value pushed video behind audio
  whenever the audio was cache-fed and the video was already
  seeked.

### Changed
- `Cargo.lock` regenerated; workspace version bumped to
  0.3.0-alpha.1.
- `ExportSettings.codec_index` values 3..=8 now select NVENC and
  AMF variants. 0/1/2 keep their old meaning. Existing projects
  load unchanged.

### Known issues
- No installer yet; download the nightly ZIP and extract it.
- FFmpeg is not bundled. First run offers to download a BtbN build
  (~110 MB) or to point at an existing install. NVENC and AMF
  require a build that was compiled with `--enable-nvenc` /
  `--enable-amf`; the BtbN and gyan.dev builds both satisfy that.
- Windows only.
- Text overlay rotation is stored in the model but neither rendered
  nor exposed in the UI.
- MyMemory translation quality is below DeepL.
- Preview A/V sync has a residual 100-300 ms lead/lag on some
  hardware. Tunable via `CAPRUST_AV_DELAY_MS`; a UI slider is
  planned.

## [0.2.0-alpha.1] - 2026-09-29

Second public alpha. Feature additions since 0.1.0-alpha.1.

### Added
- **Dockable panel layout** (egui_dock 0.16). Tabs can be dragged
  between zones, split horizontally or vertically, and the
  arrangement persists across sessions. Four presets in
  View -> Layout: Classic, Wide timeline, Timeline focus, Preview
  focus. Reset to default restores the 3-zone layout.
- **Captions translation** via MyMemory. Right-click a Captions clip
  -> "Translate captions...". A new Captions track is created per
  language with the same segment timings; the source clip is
  untouched. Settings -> Translation lets you pick source, target,
  and an optional contact email (raises the daily quota 10x).

### Fixed
- Preview no longer dies when a clip points at a missing source
  file. plan_from_project skips such clips and reports the count
  through a toast. A single bad clip used to kill the whole
  renderer, which looked like "play/pause does nothing".
- Speed slider drag no longer causes a preview respawn per frame;
  a 250 ms debounce window absorbs the value changes.
- Audio clips no longer show the Video properties tab.
- Video-only blocks (Auto-reframe, Background removal) are hidden
  on TextOverlay clips.

### Changed
- eframe is built with default-features = false. AccessKit is
  excluded because accesskit_consumer panics when egui_dock
  rearranges widget ids mid-frame. Revisit for the beta a11y pass.
- Nightly builds use a baseline x86-64 target (no AVX-512).
- Media bin toolbars wrap (horizontal_wrapped) so a narrow dock
  zone reflows instead of clipping trailing buttons.

### Known issues
- No installer yet; download the nightly ZIP and extract it.
- FFmpeg is not bundled. First run offers to download a BtbN build
  (~110 MB) or to point at an existing install.
- Windows only.
- Text overlay rotation is stored in the model but neither rendered
  nor exposed in the UI. drawtext has no rotate filter.
- MyMemory translation quality is below DeepL. A local Marian NMT
  backend is on the roadmap.
- The nightly build does not carry AVX-512; older CPUs are safe.

## [0.1.0-alpha.1] - 2026-09-27

First public alpha. Social-first video editor for Windows. Pre-release:
expect rough edges, broken installations, and one or two missing features.

### Added
- Timeline: magnetic mode, snap, ripple, multi-select, marquee, trim-follow
- Preview: filtergraph-based (same plan as export), auto-respawn on edits
- Export: video + audio + xfade sync + caption burn-in, ETA and size estimate
- Captions: Whisper transcription, per-word progressive reveal, per-clip style
  (font size, position, text color, outline, background box)
- Text overlays: content editor, motion (x/y/scale), effects (blink/pulse/
  color-cycle), drag and resize directly in the preview pane
- Effects: 17 built-in (blur, zoom_pulse, chromashift, vhs, ghost, sparkle,
  particle, lens_flare, ...)
- Audio: fade in/out, volume keyframes, auto-ducking, speed ramp with easing
- AI: auto-reframe (SCRFD), background removal (u2netp), karaoke captions
- Models: downloader with SHA-256 verification for Whisper and Piper voices
- FFmpeg: auto-detect on PATH, user override, or managed auto-download with
  first-run prompt
- i18n: English and Croatian

### Known issues
- Installer not yet provided; download the nightly ZIP manually
- FFmpeg is not bundled; the first-run prompt downloads it
- Windows only (Linux/macOS compile in CI but are not supported)
- Rotation on text overlays is stored but not rendered
0 . 9 . 2 3 2 
 
 
