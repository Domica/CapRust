<p align="center">
  <img src="docs/logo.png" alt="CapRust" width="128" height="128">
</p>

<h1 align="center">CapRust</h1>

<p align="center"><em>Social-first video editor in Rust. Native Windows .exe, built for short-form creators.</em></p>

[![CI](https://github.com/Domica/CapRust/actions/workflows/ci.yml/badge.svg)](https://github.com/Domica/CapRust/actions/workflows/ci.yml)
[![Nightly](https://github.com/Domica/CapRust/actions/workflows/nightly.yml/badge.svg)](https://github.com/Domica/CapRust/actions/workflows/nightly.yml)
[![Downloads](https://img.shields.io/github/downloads-pre/Domica/CapRust/total?label=downloads&color=blue)](https://github.com/Domica/CapRust/releases)
[![Version](https://img.shields.io/badge/version-0.9.50-blue.svg)](CHANGELOG.md)
[![Website](https://img.shields.io/badge/website-caprust-4ade80)](https://domica.github.io/CapRust/)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Rust](https://img.shields.io/badge/rust-1.91%2B-orange.svg)](https://www.rust-lang.org/)
[![AI: local](https://img.shields.io/badge/AI-Whisper%20%2B%20Piper%20%2B%20ONNX%20(local)-purple.svg)](#what-is-caprust)
[![M8ven Score](https://m8ven.ai/badge/mcp/domica-caprust-lj9jq5)](https://m8ven.ai/mcp/domica/caprust?s=readme)

**Not another Electron wrapper.** Native binary, starts in under 500 ms. No cloud needed for editing, no telemetry, MIT licensed.

*I started building it in my free time with AI assistance while playing with AI-generated videos (Minimax H3) — I wanted an editor that's fully customizable and works my way. If you like it, enjoy and use it. :) If you like the app, please star it to get a wider reach.*

📖 **Full documentation: [full_readme.md](full_readme.md)** with every feature, architecture, status table, testing and contributing.

🔒 **Privacy: [PRIVACY.md](PRIVACY.md)** — what stays on-device and which optional features contact third-party services.

---

## Install

**Windows 10 / 11, 64-bit.** Grab the latest installer from the
[Releases page](https://github.com/Domica/CapRust/releases/latest):

1. Run `CapRust-0.9.50-win64-setup.exe`.
2. The wizard installs per-user by default (no UAC prompt). Pick
   "Install for all users" if you prefer Program Files.
3. Launch CapRust from the Start Menu.

On first run CapRust offers to download a static FFmpeg build
(~110 MB) if neither `ffmpeg` nor `ffprobe` is on your `PATH`.
AI models (Whisper, Piper, ONNX) download on demand from
**Settings → AI Models**.

---

## What is CapRust?

A modern video editor focused on **short-form social content** (9:16, Reels, Shorts, TikTok). Rust + egui UI, ffmpeg under the hood, local AI (Whisper captions, Piper narration, face detection, background removal). Preview and export share the same filtergraph, so what you see is what renders.

## Highlights

- 🆓 **No watermarks. No payments.** MIT licensed, no telemetry, no account.
- 📴 **Local-first, works offline.** AI runs on your machine, cloud sync is just a folder.
- 🗨️ **Auto-captions.** Local Whisper (tiny→medium), styled + progressive-reveal captions, SRT export.
- 🎙️ **Text-to-speech.** Free local Piper voices, straight onto the timeline.
- 🪄 **Background removal.** One click per clip, cached masks, preview = export.
- 🎬 **59 transitions, 45 effects, blend modes, film LUTs.** Live preview, same graph renders export.
- ⚡ **Cut fast.** Split, trim, ripple, freeze frame, 0.1x–10x speed ramps, magnetic timeline, auto-cut to beats.
- 🎛️ **Multi-track audio.** Volume keyframes, auto-ducking, beat detection, one-switch cleanup (denoise/boost/normalize) + voice FX.
- 🎨 **Fully customizable UI.** Window colors, accents, UI + font size, fonts, layouts, clip borders, waveform and overlap colors, plus dark/light/custom themes.
- ✍️ **Titles.** 15 text styles, stroke, shadow, boxes, captions translation.
- 🎨 **Stickers.** 108 bundled PNGs you place, size and turn on the frame, with four
  animations and keyframed movement.
- 🚀 **Export.** H.264, HEVC, AV1 (CPU or hardware: NVENC/AMF). Up to 4K 60.
- 🦀 **Native Rust engine.** Sub-500 ms startup, ffmpeg subprocess (never linked), full undo/redo.
- 🧠 **Scriptable.** MCP server (JSON-RPC over stdio), so AI agents can drive the editor.
- 💻 **Windows + Linux. 5 UI languages.** EN, HR, ES, IT, DE with runtime switching, no restart.

---

## Screenshots

<p align="center">
  <img src="docs/screenshots/editor-modern.png" alt="CapRust editor, Modern layout" width="900">
  <br>
  <em>Modern: fixed zones for the media bin, the preview, the asset browser and the timeline.</em>
</p>

<details>
<summary><strong>Default layout</strong> — the rearrangeable dock</summary>
<br>
<p align="center">
  <img src="docs/screenshots/editor.png" alt="CapRust editor, Default layout" width="900">
  <br>
  <em>Default: a rearrangeable dock. Media bin, preview, magnetic timeline, clip properties.</em>
</p>
</details>

<details>
<summary><strong>More screenshots</strong> (start screen, captions, properties, effects, transitions, filters, master chain, settings)</summary>
<br>
<p align="center">
  <a href="docs/screenshots/start-screen.png"><img src="docs/screenshots/start-screen.png" alt="Start screen" width="280"></a>
  <a href="docs/screenshots/editor-tracks-caption.png"><img src="docs/screenshots/editor-tracks-caption.png" alt="Captions on timeline" width="280"></a>
  <a href="docs/screenshots/editor-clip-properties.png"><img src="docs/screenshots/editor-clip-properties.png" alt="Clip properties" width="280"></a>
</p>
<p align="center">
  <a href="docs/screenshots/editor-effects.png"><img src="docs/screenshots/editor-effects.png" alt="Effects browser" width="280"></a>
  <a href="docs/screenshots/editor-transitions.png"><img src="docs/screenshots/editor-transitions.png" alt="Transitions" width="280"></a>
  <a href="docs/screenshots/editor-master.png"><img src="docs/screenshots/editor-master.png" alt="Master chain" width="280"></a>
</p>
<p align="center">
  <a href="docs/screenshots/editor-settings.png"><img src="docs/screenshots/editor-settings.png" alt="Settings" width="280"></a>
  <a href="docs/screenshots/editor-settings-backup.png"><img src="docs/screenshots/editor-settings-backup.png" alt="Settings backup" width="280"></a>
  <a href="docs/screenshots/editor-filters.png"><img src="docs/screenshots/editor-filters.png" alt="Filters" width="280"></a>
</p>
</details>

---

## Features

- **Magnetic multi-track timeline:** V1/V2, audio, text, overlay, captions; snap, ripple, trim, split, auto-cut to beats
- **Stickers and keyframed movement:** 108 bundled PNGs placed and turned on the frame, and a
  Trajectory tab that moves text or a sticker over time
- **59 transitions, 45 effects, 23 filters, 15 text styles**, plus blend modes and per-clip color LUTs (`.cube` upload)
- **Local AI:** Whisper captions + SRT, Piper narration, auto-reframe, background removal
- **Pro audio:** volume automation, auto-ducking, beat detection, fade handles, CLAP plugins
- **Chroma key, multicam with audio sync, screen recording**, hardware encode (NVENC/AMF)
- **Fully customizable UI** (window colors, accents, UI + font size, fonts, layouts, clip borders, waveform and overlap colors)

---

> [!NOTE]
> 🌍 **Want CapRust in your language?** See [TRANSLATING.md](TRANSLATING.md): copy `en.ftl`, translate the values, open a PR. Untranslated keys render as raw keys, so even partial translations help.

## Quick Start

### Build from source

Prerequisites: Rust 1.91+, FFmpeg 5.1+ in PATH, Visual Studio Build Tools (Windows) / GTK+X11+ALSA (Linux).

    git clone https://github.com/Domica/CapRust
    cd CapRust
    cargo build --release -p caprust-app --no-default-features
    ./target/release/caprust-app

FFmpeg is called as a **subprocess**, never linked. See [full_readme.md](full_readme.md) for architecture, testing (`cargo nextest`), and contributing (read DIRECTIVES.md first).

---

## What's next

Each item is its own issue, so it can be picked up and closed on its
own.

| | Issue | What it is |
|---|---|---|
| 👁 | [#81](https://github.com/Domica/CapRust/issues/81) | Google Photos: watch a local folder for new imports |
| 🔏 | [#39](https://github.com/Domica/CapRust/issues/39) | AI Enhance (Real-ESRGAN): needs a runtime that can run it |
| 🔐 | [#78](https://github.com/Domica/CapRust/issues/78) | Code signing, so SmartScreen stops saying "unknown publisher" |

**The binary is 26.1 MB, and that is the number.** The AI runtime -- the
face detection and the background removal -- is 7.8 MB of it, and it
is why the 20 MB target is out of reach: getting under it means
dropping the offline AI, or `panic = "abort"`, which would let a
panic in a background thread take the whole app down instead of only
that thread. Both were decided against.
`cargo-bloat` says where every byte is
([`.github/workflows/size-audit.yml`](.github/workflows/size-audit.yml)).

---

## Version History

See [CHANGELOG.md](CHANGELOG.md) for full per-release notes.

| Version | Date | Highlights |
|---|---|---|
| **0.9.50** | 2026-12-26 | Android editor overhaul: real streaming preview with video and audio, a CapCut/VivaCut-style layout (top bar, preview, multi-track timeline, inline tool sheets), clip drag/move and media-bin drag-to-timeline, real imported clip durations via `libffprobe.so`, and replay/audio/tap fixes. |
| **0.9.49** | 2026-12-23 | OS drag & drop from the file explorer now works end-to-end: drop media onto the timeline to import it and insert a clip at the cursor in one undo step, or drop a `.caprust` project to open it (with an unsaved-changes guard). |
| **0.9.48** | 2026-12-20 | UI modernisation in three phases: shared elevation surfaces, gradients and bold active icons; eased micro-interactions with a Reduce motion switch; four curated theme presets that never overwrite hand-edited colours, plus a refreshed first-run welcome tour. Default layout and all editor behaviour unchanged. |
| **0.9.47** | 2026-12-20 | Camera overlay: import an already recorded video as a picture-in-picture bubble, or record a live camera / RTSP stream with the shipped ffmpeg into `<recordings_dir>/camera`. Adjustable size and nine anchors (centre, four edges, four corners); chroma key/green screen works because the overlay is a normal Video clip. New `camera_recordings_dir` and `camera_device` settings in Paths, all five UI languages updated. |
| **0.9.46** | 2026-12-20 | Own-voice narration: one-click import of a local audio file as a clip at the playhead, plus live microphone recording over the playing preview, saved as WAV under a configurable `recordings_dir/voice` folder and inserted as one audio clip. All five UI languages updated. |
| **0.9.45** | 2026-12-20 | Transition easing on every transition (linear/ease-in/ease-out/ease-in-out via timestamp warping, including slide/wipe/zoom xfades), audio EQ presets (Off/Voice/Podcast/Music) and five new sticker animations (fade in, fade out, swing, plus float and pulse now exposed in the picker). All five UI languages updated. |
| **0.9.44** | 2026-12-20 | Saved effect stacks in Clip properties (name, save, apply, delete; effects with editable strength, filter effects and transition length in one undoable step) and three new title text animations: typewriter, fade in/out and bounce. All five UI languages updated. |
| **0.9.43** | 2026-12-18 | Full-canvas decorative frames (transparent-centre PNGs at 9:16 / 16:9 / 1:1) as a new Frames asset tab with their own core placement, preview and export path; optional safe-zone guides in the preview (title/action lines, not exported). Also ships the ducking preview-cache and picker fixes, dependency/RustSec patches (`serde_json` 1.0.157, `ringbuf` 0.5.2), a no-argument MCP server fallback, and a privacy policy + homepage metadata for directory listings |
| **0.9.42** | 2026-12-18 | Security/trust: `zip` upgraded 2.4.2 → 9.9.0 (critical + high + 3 low CVEs removed, only 9.9.0 in the lockfile); all four MCP tool hints now declared literally in each of the 28 tool definitions so static checkers (M8ven) see them; drift guard assertions. All test suites and CI green |
| **0.9.41** | 2026-12-12 | Update toast "Download" button now opens the variant-matched setup EXE (cuda/directml installs no longer get the plain one from the release page); toast shows the variant; releases now ship the GPU plugin zips (`caprust-gpu-win64-{cuda,directml}-v0.9.41.zip`) so the Settings GPU download button works on the standard build; cargo fmt CI fix |
| **0.9.40** | 2026-12-12 | Android ships as TWO APKs: `caprust-<v>.apk` is the standalone editor (own Rust engine + ffmpeg, `domica.caprust.editor`) and `caprust-remote-<v>.apk` is the MCP remote companion for controlling the desktop app (`domica.caprust.remote`, no engine bundled); shared JSON-RPC client + timeline view live in a `:common` library module. Editor fixed end-to-end: it now connects to its loopback daemon (`127.0.0.1`, was a literal `[IP_ADDRESS]` placeholder so every engine call failed and the timeline stayed empty), "New project" actually calls the new `new_project` MCP tool (28 tools now) which writes the project file, and the daemon reloads that pinned project on start; the SAF folder picker (content:// paths the engine can't read under scoped storage) is replaced by an honest toast + app-private default location. Mobile editor UI: timeline with tap-to-select clips, transport row (play/pause, ±5 s), and a per-clip sheet with split, transitions in/out, effects, filters, volume, speed, fade, remove-effect, plus undo/redo/save/export. CI verifies and uploads both APKs (release + nightly) |
| **0.9.39** | 2026-12-07 | MCP: all 27 tools now declare the four tool annotations (m8ven.ai / OpenAI directory compliant); auto-update downloads the setup EXE matching the installed variant (standard/cuda/directml) instead of always the plain one; remote-bridge race fixed (evicted connection could clear the connected status); sidebar zone cards always fill their cell, so the split-seam drag works even with no clip selected |
| **0.9.38** | 2026-12-06 | Project cache size shown in File menu and Settings > Paths, plus automatic removal of stale cache files (deleted clips / removed media) on project load; new `auto_clean_cache` setting; i18n in all 5 locales |
| **0.9.37** | 2026-11-30 | Desktop sidebar scroll fixed for good — redundant outer ScrollArea removed (no more double scrollbar) and per-zone scroll ids via `push_id(zone.slot())` so every zone scrolls independently; regression test proves distinct scroll ids per zone |
| **0.9.36** | 2026-11-22 | Desktop sidebar scroll fix (ScrollArea claims full zone height); Android file-picker guard (resolveActivity check before startActivityForResult, silent no-op on devices without a picker); Kotlin compile fixes (optLong long defaults, dp() mixed-type arithmetic, Toast.makeText Context shadowing); version bump across desktop and Android |
| **0.9.35** | 2026-11-22 | MobileSAM and LaMa ported to `InferenceSession` with CUDA/DirectML GPU backends; three Windows variants (standard/cuda/directml); backend toasts + Properties panel display; CI `--target-dir` fix so GPU variants actually include GPU support |
| **0.9.33** | 2026-11-21 | Slide (scrub) tool + ruler drag-to-seek; Face Restore fallback (smartblur + hqdn3d) now actually applies — full GFPGAN ONNX restore still in implementation; corrected GFPGAN model URL + SHA-256 so the model downloads |
| **0.9.32** | 2026-11-20 | Bug fixes: downloaded file no longer vanishes on SHA-256 mismatch (.part kept for inspection, error toast reports actual vs expected hash); stranded Downloading status self-heals on restart when neither .onnx nor .part exists; Cancel/Retry buttons in Settings → AI Models |
| **0.9.31** | 2026-11-20 | GFPGAN face restore/enhance (new `gfpgan-v1.4` model), export cancel button, model download progress in jobs bar, six new visual effects (halftone, solarize, emboss, gfpgan, ai_enhance, sticker float/pulse), cargo fmt CI fix |
| **0.9.30** | 2026-11-18 | Faza 2.1 UndoStack atomic batch execution, Faza 2.2 clips privatization (pub → pub(crate) with controlled accessors), Faza 2.3 panics → bail!, Faza 2.5 production .unwrap() → error handling |
| **0.9.29** | 2026-11-15 | Phase 0 repo hygiene + MCP hardening (clip.rs.bak removed, bounded request-line reads, dead `initialized` removed, Kotlin `!!` replaced), Phase 4 (hr.ftl `\u` escapes normalized, ISCC hardening, PCM cache cleanup), Phase 6.9 (zero-copy RGBA via Arc<[u8]>) |
| **0.9.28** | 2026-11-14 | Preview playback robustness: streamed frames no longer rejected as stale (6.2), playing→paused teardown runs once on the transition instead of every repaint (6.5), the per-frame copy for the remote/MCP phone preview is skipped unless a phone is actually connected (6.10), exact paused one-shot seek (6.11), removed the unused lock inside the double buffer (6.3) |
| **0.9.27** | 2026-11-11 | Trajectory & keyframe graph now follows the dragged cursor (3.0.1), preview/export invalidated on trajectory or keyframe change (3.0.4), double-buffer preview no longer freezes on backwards seek (6.1), playback/scrub performance: stable preview texture + zero-copy frame upload (6.x) |
| **0.9.26** | 2026-11-04 | Trajectory & keyframe drag visual feedback fixes (točka prati miš na grafu), drag persistence fix (thread-local storage), right-click delete on keyframes, trajectory Y coordinate bug fix (`centre_y`), CI passes on 3 platforms |
| **0.9.25** | 2026-10-30 | Keyframe system: generic `KeyframeTrack` per property (scale, rotation, opacity, blur.amount, etc.), `EaseCurve` (Linear/EaseIn/EaseOut/EaseInOut), curve editor with draggable points, trajectory graph shows with 0/1 keyframes, no-flicker Add Track UX; Windows binary stripped (~10 MB); CI passes on 3 platforms |
| **0.9.24** | 2026-10-29 | Alpha Android client (engine + daemon + Kotlin editor, APK for arm64-v8a/armeabi-v7a/x86/x86_64 with ffmpeg, import + preview + export + timeline drag); Debian .deb package; Linux file dialogs via GTK3; platform-aware FFmpeg download (Linux: tar.xz with exec bit); fixed FFmpeg "installed" detection; keyframe curve editor (basic); AI model download in Settings; Android import + preview + export timeline; default duration fix for unprobed clips; mask_gen auto-generation for anonymize; blend/overlay extract graph fix |
| **0.9.23** | 2026-10-27 | Alpha Android client (engine + daemon + Kotlin editor, APK for arm64-v8a/armeabi-v7a/x86/x86_64 with ffmpeg, import + preview + export + timeline drag); Debian .deb package; Linux file dialogs via GTK3; platform-aware FFmpeg download (Linux: tar.xz with exec bit); fixed FFmpeg "installed" detection; keyframe curve editor (basic); AI model download in Settings. |
| **0.9.22** | 2026-10-25 | Alpha Android client (engine + daemon + Kotlin editor, APK for arm64-v8a/armeabi-v7a/x86/x86_64 with ffmpeg); Debian .deb package; Linux file dialogs via GTK3; platform-aware FFmpeg download (Linux: tar.xz with exec bit); fixed FFmpeg "installed" detection. |
| **0.9.20** | 2026-10-21 | A first-run welcome and three guided tips; the Enhance effect (denoise + deband, measured); a smaller binary -- the icon and the built-in LUTs travel packed; the release is built in CI, ready for code signing. |
| **0.9.19** | 2026-10-19 | Stickers (108 bundled PNGs) placed, sized and turned on the frame; keyframed movement for text and stickers; 14 more effects and filters; every ffmpeg transition reachable. |
| **0.9.18** | 2026-10-18 | A second editor (Modern) with dock-style zones, stacked containers and S/M/L timeline sizes; importer plugins as separate programs, with an OTIO importer and *Import plugin* to load any of them from disk. Plus nine Modern-layout defects, preview and thumbnail fixes for still images, and remote-reply routing. |
| **0.9.17** | 2026-10-12 | Crash-recovery autosave, custom autosave interval, caption size proportional to frame height, one-click face anonymize; plus fixes for custom spinner persistence, preset click confirmation, Custom row visibility. |
| **0.9.16** | 2026-10-12 | Face anonymize per clip, caption segment editing, color grading panel, built-in sound-effects library. |
| **0.9.15** | 2026-10-11 | Timeline templates (bundled + save/import/apply), theme save/load files, export 32K command-line fix, preview A/V restart on seek. |
| **0.9.14** | 2026-10-10 | Spanish, Italian, German UI; slim README + full_readme; landing screenshot carousel; LUT + CLAP folder pickers in Settings; models rescan fix. |
| **0.9.13** | 2026-10-09 | Text effects, blend modes, clip rename, refresh imports, split display, border options. |
| **0.9.12** | 2026-10-09 | Save Frame fix, 27 transitions, 10 effects, LUT pipeline, beat snap + auto-cut. |
| **0.9.11** | 2026-10-08 | Three-color waveform, media bin sidebar, 8 text styles, waveform pickers. |

---

## License

MIT - see [LICENSE](LICENSE). Icons: Phosphor. ONNX: tract. Face: YuNet. BG removal: u2netp. CLAP: clack-host.

---

Made with Rust + AI assistance.

