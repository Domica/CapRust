# CapRust 0.9.43

## What's new

### Full-canvas frames

A new **Frames** tab in the asset browser holds six decorative borders with
transparent centres: Neon/Film in 9:16, 16:9 and 1:1. Clicking one drops a
full-frame overlay clip onto the overlay lane at the playhead. Duration and
opacity stay editable; position, scale and rotation do not apply, because the
PNG already matches the project frame.

Frames are **not** bigger stickers. `OverlayPlacement` gained a `full_frame`
flag (default `false`, so old projects are unchanged) that makes the shared
geometry return the whole canvas. Export scales the PNG to the exact output
size and pins it at `x=0:y=0`; the sticker rotation, animation and travel
expressions are skipped. Preview uses the same full-canvas box.

### Safe-zone guides

Settings → Appearance → Preview → **Show safe-zone guides in preview** draws
title and action-area lines plus 5 % side insets over the picture. Portrait
projects keep a larger bottom action area than landscape. The guides are
editor-only and never enter the export.

## Also in this release

- Ducking reduction now invalidates the preview audio cache; the duck-against
  picker no longer offers clips the export would ignore.
- `serde_json` 1.0.157 and `ringbuf` 0.5.2 clear all four RustSec advisories
  reported by dependency scanners.
- The standalone MCP server starts with no `.caprust` argument and answers
  `initialize` / `tools/list` with all 28 tools; explicit paths must exist.
- `PRIVACY.md` and homepage/repository metadata added for directory listings.
- `docs/mcp.md` aligned with the shipped 28 tools (17 mutating).

## Verification

`cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`
and `cargo fmt --check` were run before the release commit. New tests cover the
full-frame geometry, old-project deserialization, the exact export filtergraph,
frame PNG aspects and the portrait/landscape safe-zone thresholds. All five
locales pass the key-parity test.

Windows setups, portable zips, the Linux `.deb` and both Android APKs
(`caprust-0.9.43.apk` editor and `caprust-remote-0.9.43.apk` companion) are
published with this release.
