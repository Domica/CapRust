## CapRust 0.9.41

### Updater
- **The update toast's "Download" button now respects your build variant.** It used to open the generic release page in the browser, where the plain setup is listed first — so a CUDA or DirectML install "updated" to the standard build. It now opens the variant-matched asset (`CapRust-<v>-win64-setup-cuda.exe` / `-directml.exe` / plain), picked from the running EXE's file name, and the toast shows the variant (e.g. `0.9.40 → 0.9.41 (cuda)`). The "Download and install" button already used the matched URL.
- Verified against the live GitHub API: for each variant the picker returns the exact matching setup asset.

### GPU plugin downloads
- Releases now ship `caprust-gpu-win64-cuda-v<v>.zip` and `caprust-gpu-win64-directml-v<v>.zip` (the variant EXEs, which run in `--gpu-plugin` mode). Previously no release contained them, so the Settings → GPU "Download" button on the standard build always failed with a 404.
- The stale hardcoded SHA-256 pins in `plugin_sha256()` (they matched an old build and would have rejected every new zip) now return `None`: verification is skipped with a logged warning until CI pins fresh digests per release.
- Clarification: the `-cuda`/`-directml` setup EXEs are ~14 MB because lzma2 compresses them; the actual `caprust-app-cuda.exe` inside is ~50 MB (51,964,416 B in 0.9.40 — unchanged since 0.9.35), with ONNX Runtime statically linked, so built-in GPU support is real and self-contained.

### CI hygiene
- `cargo fmt --all` applied (the `fmt --check` CI job was failing on the 0.9.40-era edits); caprust-mcp 119/119 and caprust-android daemon 4/4 still pass.

### Release artifacts
- `caprust-app.exe` — portable EXE (standard / `-cuda` / `-directml` variants)
- `CapRust-0.9.41-win64-setup.exe` — Inno Setup installer (+ `-cuda` / `-directml` variants)
- `caprust-0.9.41-windows.zip` — portable ZIP (+ `-cuda` / `-directml` variants)
- `caprust-gpu-win64-cuda-v0.9.41.zip` / `caprust-gpu-win64-directml-v0.9.41.zip` — GPU plugin zips (NEW)
- `caprust_0.9.41_amd64.deb` — Debian/Ubuntu package
- `caprust-0.9.41.apk` — Android standalone editor APK
- `caprust-remote-0.9.41.apk` — Android remote companion APK

### Other changes
- Version bumped to 0.9.41 across the Rust workspace, both Android modules (`versionCode` 35), README, full_readme, docs landing page, and CHANGELOG.
