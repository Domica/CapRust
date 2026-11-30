## CapRust 0.9.36

### Desktop
- **Sidebar scroll fix.** The sidebar zones on the desktop editor now scroll properly. `show_zone_column()` and `show_zone_full()` in `crates/ui/src/app.rs` use `ui.allocate_ui()` instead of `ui.allocate_ui_with_layout(..., Layout::top_down(Align::Min), ...)`, so inner `ScrollArea` zones claim their full allocated height.

### Android
- **File-picker crash guard.** Folder picker and media picker now check `packageManager.resolveActivity()` before calling `startActivityForResult()`. Devices without a system file picker app silently no-op instead of crashing; the manual text field remains as fallback.
- **Kotlin compile fixes.** All `compileDebugKotlin` errors resolved:
  - `optLong()` long defaults (`-1L` instead of `-1`)
  - `dp()` mixed-type arithmetic (`v.toFloat() * density` instead of `v * density`)
  - `Toast.makeText(this@Activity, ...)` instead of `this` inside `setOnClickListener` lambdas (Context shadowing fix)

### Release artifacts
- `caprust-app.exe` — portable EXE
- `CapRust-0.9.36-win64-setup.exe` — Inno Setup installer
- `caprust-0.9.36-windows` — portable ZIP
- `caprust_0.9.36_amd64.deb` — Debian/Ubuntu package
- `caprust-0.9.36.apk` — Android APK

### Other fixes
- Version bumped to 0.9.36 across the Rust workspace, Android `versionName`/`versionCode`, README, docs, and CHANGELOG.
- `cargo fmt --all -- --check`, `cargo clippy -- -D warnings`, and `cargo check` all pass on the full workspace.
