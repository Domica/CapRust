## CapRust 0.9.39

### Desktop
- **Sidebar split seam works with no clip selected.** Zone cards now always fill their allocated cell (`render_zone` sets the frame min size to the full cell). Previously an empty-state panel (one label, no scroll area) painted a small card — egui sizes a `Frame` around the content's `min_rect` and `allocate_ui` advances the parent by `min_rect` only — so dragging the seam between the two sidebar zones looked like it only shrank the bottom one. It appeared to work only after selecting a clip, because the properties panel's `ScrollArea` then claimed the full height. Probe test `crates/ui/tests/zone_fill_probe.rs` pins both sides (60px collapse vs 200px fill in a 200px cell).

### Updater
- **The updater now downloads the setup EXE matching your installed variant.** It used to take the first `*-win64-setup.exe` asset, so a CUDA or DirectML install always got the plain CPU installer. The variant is detected from the running EXE name (`caprust-app-cuda.exe` / `caprust-app-directml.exe`, same names in the installer and the portable zip) and the exact `CapRust-<v>-win64-setup<variant>.exe` asset is preferred, with fallback to the plain setup (older releases) and then any setup EXE.

### MCP server (remote control)
- **All 27 tools now declare the four tool annotations** (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) in `tools/list` — required by the OpenAI tool directory and reported missing by m8ven.ai. Read-only inspection tools are marked `(true, false, true)`, mutating tools `(false, true, false)`, `preview_transport` `(false, false, false)`; `openWorldHint` is false everywhere (all tools act locally). Regression tests pin the full 27-tool set and per-tool values.
- **Fixed a status race in the remote bridge.** An evicted connection could clear the `connected` flag after the replacement client had set it, so the settings panel reported "no client" while one was attached and being served (flaky CI test). `connected` + generation are now packed into a single atomic updated via CAS on both sides.

### Release artifacts
- `caprust-app.exe` — portable EXE (standard / `-cuda` / `-directml` variants)
- `CapRust-0.9.39-win64-setup.exe` — Inno Setup installer (+ `-cuda` / `-directml` variants)
- `caprust-0.9.39-windows.zip` — portable ZIP (+ `-cuda` / `-directml` variants)
- `caprust_0.9.39_amd64.deb` — Debian/Ubuntu package
- `caprust-0.9.39.apk` — Android APK

### Other changes
- Version bumped to 0.9.39 across the Rust workspace, Android `versionName`/`versionCode` (33), README, full_readme, docs landing page, and CHANGELOG.
- `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, CI and Nightly green on the fix commits (`c313643`, `e2de0a4`, `02f9bfd`, `69f861c`); caprust-core 310/310, caprust-mcp 114/114, caprust-ui 204/204 + probe tests.
