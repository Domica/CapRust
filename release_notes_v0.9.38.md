## CapRust 0.9.38

### Desktop
- **Project cache size is now visible.** File → "Clear Project Cache" shows the current size (e.g. `Clear Project Cache (1.2 GB)`), and Settings → Paths has a new "Project cache" section with the size on disk. The size is memoized for 5 s, so the UI never walks the cache directory every frame.
- **Stale cache auto-clean.** When a project loads, cache files whose clip or media id is no longer in the project (deleted clips, removed media) are removed automatically. Only `<uuid>.*` files inside the known cache subdirs (masks / anon / stab / inpaint / gfpgan / thumbnails / waveforms) are considered — anything else is left alone. Toggle in Settings → Paths (`auto_clean_cache`, default on); a toast reports how many files were removed.

### Release artifacts
- `caprust-app.exe` — portable EXE
- `CapRust-0.9.38-win64-setup.exe` — Inno Setup installer
- `caprust-0.9.38-windows` — portable ZIP
- `caprust_0.9.38_amd64.deb` — Debian/Ubuntu package
- `caprust-0.9.38.apk` — Android APK

### Other changes
- Version bumped to 0.9.38 across the Rust workspace, Android `versionName`/`versionCode`, README, docs, and CHANGELOG.
- i18n: `set-cache-*` / `toast-cache-cleaned` in all 5 locales (en/hr/de/es/it); locale key-parity test passes.
- `cargo fmt --all -- --check`, `cargo clippy -- -D warnings`, CI and Nightly green on the feature commit (`1099a3a`); cache unit tests pass.
