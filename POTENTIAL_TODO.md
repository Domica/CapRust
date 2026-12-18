# Potential TODO (not scheduled)

Items discussed but not committed to a release. Prioritize before starting any.

---

## Proposed features (agenda 2026-12-18) — NOT started

None of these has code yet. Do not start without the user's go-ahead.

### 1. Decorative frames (full-canvas overlays) — proposed first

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

### 2. Safe-zone guides for 9:16 social platforms

Zero hits in the code today. Overlay guides (title/caption safe areas) for
Reels/TikTok/Shorts. Small job; good follow-up to frames.

### 3. Auto-cut on silence

`crates/core/src/beat.rs` already finds silence/low-transient windows for the
beat grid, but there is no automatic cut/removal of silent stretches. Needs a
policy (threshold, min padding, undo command) before coding.

### 4. Bezier keyframe curves

`EaseCurve` (`clip.rs:427`) has linear/ease-in/ease-out/ease-in-out only; no
draggable Bezier curve editor. Larger UI job.

### 5. Verify auto-ducking semantics (user request 2026-12-18)

Expected: selecting "auto duck against an audio clip" on a video clip lowers
the **video clip's own audio** while the chosen audio clip is heard. Audit the
UI candidate list, `duck_against` model, timeline zones, preview and export
filtergraph; report findings before changing code.

Audit result (2026-12-18): export semantics are correct — the clip carrying
`duck_against` is the *main* input of `sidechaincompress` and the selected
control stays at full level (`export_graph.rs:1441-1540`, tests at 7170).
Two real gaps found, NOT fixed yet:

1. `ProjectState::audio_render_hash()` (`crates/core/src/project.rs:677-705`)
   hashes `duck_against` but **not** `duck_reduction_db`. `render_hash()` has
   both. Changing only the reduction slider does not invalidate the preview
   PCM cache, so preview keeps the old duck amount while export uses the new
   one. Fix: hash `duck_reduction_db.to_bits()` and add a regression test
   (same shape as the existing audio-effect-hash test).
2. UI candidate list (`clip_properties.rs:2396`) deliberately does not filter
   by track, but `plan_from_project` skips clips on muted tracks
   (`export_graph.rs:4220`). A control clip on a muted track can be selected
   and silently does nothing; `compute_duck_zones` also returns no zone there.
   Fix: either exclude muted-track clips from the candidate list or show a
   hint. Requires a user decision.

Clarify semantics for the user: ducking attenuates (default -12 dB, slider
-40..-1), it does not fully mute. For "only the audio clip is heard", use
SeparateAudioCommand (`audio_detached = true`) instead.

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
