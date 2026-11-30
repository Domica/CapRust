## CapRust 0.9.37

### Desktop
- **Sidebar scroll fixed, both symptoms.**
  - Removed the redundant outer `ScrollArea` around each sidebar zone body — panels already own their own `ScrollArea`, so the wrapper produced a double scrollbar.
  - Each zone body is now wrapped in `ui.push_id(zone.slot(), ...)`. Most panels use a bare `ScrollArea::vertical()` with no `id_salt`, and every zone's child ui shares the same `"child"` id salt, so all zones previously resolved to one persistent scroll id: the longest panel dominated the shared offset and the other zone sat pinned at its max, unable to scroll.
  - Regression test `crates/ui/tests/scroll_id_probe.rs` runs the exact zone hierarchy in egui's test context and asserts each zone gets a distinct scroll id (without the scope both zones resolved to `16756713509965243445`).

### Release artifacts
- `caprust-app.exe` — portable EXE
- `CapRust-0.9.37-win64-setup.exe` — Inno Setup installer
- `caprust-0.9.37-windows` — portable ZIP
- `caprust_0.9.37_amd64.deb` — Debian/Ubuntu package
- `caprust-0.9.37.apk` — Android APK

### Other changes
- Version bumped to 0.9.37 across the Rust workspace, Android `versionName`/`versionCode`, README, docs, and CHANGELOG.
- `cargo fmt --all -- --check` and `cargo clippy -p caprust-ui --all-targets -- -D warnings` pass; scroll-id probe test passes 2/2.
