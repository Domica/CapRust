# CapRust 0.9.42

## Security and MCP trust fixes

This release addresses the two concrete findings behind the M8ven Trust Index
grade drop from B to D. Both were verified against the source and upstream
advisories rather than inferred from the grade itself.

### 1. `zip` dependency upgraded to 9.9.0

The runtime dependency `zip@2.4.2` carried one critical, one high and three low
advisories:

- `GHSA-m665-v7pm-7grj` (critical, dual-header parser differential / arbitrary
  file overwrite; patched in 9.0.5)
- `GHSA-q7v9-x93c-xqv3` (high, unbounded symlink-target handling; patched in
  9.0.0)
- `GHSA-8hxf-qr8p-62x4`, `RUSTSEC-2026-0367`, `RUSTSEC-2026-0369` (low; patched
  in 9.0.0)

The workspace pin is now `zip` 9.9.0 with the pure-Rust
`deflate-flate2-zlib-rs` backend. `caprust-core` no longer declares its own
`zip = "2"` — it uses the workspace pin — so `Cargo.lock` contains only 9.9.0.
Affected call sites (`crates/core/src/ffmpeg.rs`,
`crates/media-io/src/gpu_plugin.rs`, `crates/media-io/src/piper.rs`) are
unchanged and covered by the existing test suites.

### 2. MCP tool hints are now visible in the source

`c313643` added all four hints to all tools, but they were attached by a
post-processing loop in `tools::definitions()`. M8ven reads the source
statically (it reported that it could not run the server) and therefore
reported 28/28 tools as missing `readOnlyHint`, `destructiveHint`,
`idempotentHint` and `openWorldHint`.

All four hints now appear literally in each of the 28 `json!` tool
definitions. `annotations_for()` remains as the single source of truth and a
drift guard with assertions, so the static and runtime views cannot diverge.

M8ven's third note — "Live reading: We tried to run this server and could not"
— is a limitation of its checker, not a code finding.

## Verification

- `cargo check --workspace` and `cargo fmt --all -- --check`: pass
- `caprust-mcp`: 119/119 tests
- `caprust-core`: 310/310 tests
- `caprust-media-io`: 207 passed, 11 ignored
- `caprust-android` daemon: 4/4 tests
- CI (`50175703785`): green on Ubuntu, Windows and macOS
- Nightly (`50175703861`): green on all jobs, including both Android APKs

## Other platforms

Windows setup EXEs (standard, CUDA, DirectML), portable zips, GPU plugin zips,
the Linux `.deb` and both Android APKs (`caprust-0.9.42.apk` editor and
`caprust-remote-0.9.42.apk` companion) are published with this release.
