# CapRust 0.9.49

Drag & drop from the file explorer, end to end. No existing editor behaviour changed.

## Added

- **OS drag & drop.** Pull media files or a `.caprust` project straight from Windows Explorer into the editor window. A drop overlay highlights the window while files are hovering over it.
  - **Media dropped on a timeline lane** is imported into the media bin *and* inserted as a clip at the cursor position in a single undoable step, using the same snap rules and `RippleInsertCommand` / `MacroCommand` path as a media-bin drag.
  - **Media dropped anywhere else** is imported into the media bin only.
  - **A `.caprust` project** opens that project; if the current project has unsaved changes, a confirmation dialog protects against losing work.
  - On Windows, `winit` discards the `IDropTarget::Drop` coordinates and `egui-winit` emits no `CursorMoved` for the drop, so CapRust reads the OS cursor position directly with `GetCursorPos` and maps it into egui window-local points. That is what makes lane hit-testing work on drop.
- **All five UI languages** (EN, HR, DE, ES, IT) gained the drop overlay, toast and project-open confirmation strings.

## Notes

No changes to the theme system, export graph, settings persistence or existing editor shortcuts. Unsupported files are ignored and reported in the import toast; duplicate media paths are skipped.

## Install

Windows installer: `CapRust-0.9.49-win64-setup.exe`.
Android: `caprust-0.9.49.apk` (editor) and `caprust-remote-0.9.49.apk` (remote companion).

## Verification

`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace -j 1` (971 passed, 0 failed, 16 ignored) and i18n parity (6/6) pass locally. New tests cover the drop classifier and the screen-pixel-to-egui coordinate mapping at 100% and 150% DPI.
