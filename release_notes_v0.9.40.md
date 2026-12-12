## CapRust 0.9.40

### Android: two APKs
- The single APK with two activities is now two apps:
  - `caprust-<v>.apk` — the **standalone editor** (`domica.caprust.editor`). Bundles the Rust engine (`libcaprust-androidd.so`) and ffmpeg; creates/opens/edits/exports projects entirely on the phone.
  - `caprust-remote-<v>.apk` — the **remote companion** (`domica.caprust.remote`, own launcher icon). Connects to the desktop app's MCP bridge over the network and drives the desktop session. No engine bundled, so it is much smaller.
- Shared code (JSON-RPC `Client`, canvas `TimelineView`, timeline colors) lives in a new `android/common` library module used by both apps.
- Release and nightly CI build both APKs, verify them (editor must contain the engine, remote must not) and upload `caprust-<v>.apk` + `caprust-remote-<v>.apk`.

### Android editor, fixed end-to-end
- **Loopback connect fixed.** The editor tried `client.connect("[IP_ADDRESS]", port)` — a literal placeholder — so every engine call failed and the timeline was always empty. It now connects to its on-device daemon at `127.0.0.1`.
- **"New project" actually creates a project.** It used to write only SharedPreferences and empty folders. It now calls the new `new_project` MCP tool, which builds a fresh project state (name, aspect, resolution, fps), saves the `.caprust` file immediately and resets undo. The daemon reloads that pinned project on restart, so the editor reopens on your last project.
- **No more silent SAF failure.** The folder picker handed out `content://` URIs the engine cannot read under scoped storage. The Browse button now explains this in a toast; the default location is the app-private folder.
- **Mobile editing UI.** Timeline with tap-to-select clips, transport row (play/pause, −5 s / +5 s), undo / redo / save / export, and a per-clip sheet: info, split at midpoint, transition-in/out, effects, filters, volume ±6 dB, speed 0.5x/2x, fade in/out 1 s, remove individual effects.

### MCP server
- **28 tools** (was 27): new `new_project` tool — `new_project {name, aspect?, base_resolution?, fps?, path?}`. Aspect accepts 16:9 / 9:16 / 4:5 / 1:1 / 2:1 / 21:9 or `WxH`; fps accepts 24 / 25 / 29.97 / 30 / 60. Omitted fields keep the current project's values. The tool writes the project file at once and clears the undo stack. All tools keep their annotations; `new_project` is mutating `(false, true, false)`.

### Release artifacts
- `caprust-app.exe` — portable EXE (standard / `-cuda` / `-directml` variants)
- `CapRust-0.9.40-win64-setup.exe` — Inno Setup installer (+ `-cuda` / `-directml` variants)
- `caprust-0.9.40-windows.zip` — portable ZIP (+ `-cuda` / `-directml` variants)
- `caprust_0.9.40_amd64.deb` — Debian/Ubuntu package
- `caprust-0.9.40.apk` — Android standalone editor APK
- `caprust-remote-0.9.40.apk` — Android remote companion APK

### Other changes
- Version bumped to 0.9.40 across the Rust workspace, both Android modules (`versionCode` 34), README, full_readme, docs landing page, and CHANGELOG.
- Tests: caprust-mcp 119/119 (5 new `new_project` tests), android daemon socket tests 4/4 (reload-after-restart, empty start), nightly `Android APKs (editor + remote companion)` job green on `b74575a` (split) and `370b9c5` (editor fixes after the first compile-error pass).
