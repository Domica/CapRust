//! Classification of OS-level file drops onto the editor window.
//!
//! Pulling a file from the file explorer into CapRust arrives through
//! `egui`'s `raw.dropped_files` as a list of paths. This module turns that
//! unstructured list into two clean buckets: `.caprust` projects and media
//! files the app can import. Everything else is counted as ignored so the
//! caller can report a single honest toast.
//!
//! Media detection reuses `caprust_core::media::guess_kind`, which checks
//! the extension first and then magic bytes, so a file with a generic name
//! (for example a phone import called `import-1759000000.bin`) still lands
//! in the right bucket.

use std::path::{Path, PathBuf};

use caprust_core::media::guess_kind;
use caprust_core::MediaKind;

/// Result of splitting one OS drop into actionable paths.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DroppedPaths {
    /// Media files to add to the project's media bin.
    pub media: Vec<(PathBuf, MediaKind)>,
    /// `.caprust` project files to open (first one wins).
    pub projects: Vec<PathBuf>,
    /// Files that were neither a project nor a supported media type.
    pub ignored: usize,
}

impl DroppedPaths {
    pub fn is_empty(&self) -> bool {
        self.media.is_empty() && self.projects.is_empty() && self.ignored == 0
    }
}

/// Is this path a CapRust project file? Extension check only, case-insensitive.
pub fn is_project(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("caprust"))
}

/// Classify a batch of dropped paths.
pub fn classify(paths: impl IntoIterator<Item = PathBuf>) -> DroppedPaths {
    let mut out = DroppedPaths::default();
    for path in paths {
        if is_project(&path) {
            out.projects.push(path);
            continue;
        }
        let s = path.to_string_lossy();
        if let Some(kind) = guess_kind(&s) {
            out.media.push((path, kind));
        } else {
            out.ignored += 1;
        }
    }
    out
}

/// Best-effort pointer position in egui points at the moment an OS file drop
/// is processed.
///
/// On Windows, `winit`'s `IDropTarget::Drop` discards the drop coordinates
/// (`_pt`) and `egui-winit` does not emit a `CursorMoved` event for the drop,
/// so `pointer.hover_pos()` is usually `None` during an Explorer drag. That
/// made a drop onto a timeline lane look like a drop anywhere else: the media
/// was imported into the bin, but no clip was inserted on the lane. Querying
/// the OS cursor directly and mapping it into the window's egui coordinate
/// space lets the caller hit-test the actual drop lane.
pub fn os_drop_pointer_pos(ctx: &egui::Context) -> Option<egui::Pos2> {
    #[cfg(target_os = "windows")]
    {
        if let Some(screen_px) = win32_cursor_screen_px() {
            let ppp = ctx.pixels_per_point();
            if let Some(inner) = ctx.input(|i| i.viewport().inner_rect) {
                return Some(screen_px_to_egui_pos(screen_px, inner, ppp));
            }
        }
    }
    ctx.input(|i| i.pointer.hover_pos())
}

/// Map a physical screen-pixel cursor position into egui window-local points.
///
/// `viewport().inner_rect` is the window's client area in *screen points*
/// (physical px / `pixels_per_point`), while egui pointer coordinates are
/// relative to the client area's top-left corner. Dividing by `ppp` first and
/// subtracting `inner.min` therefore yields the same space as `hover_pos()`.
#[cfg(any(target_os = "windows", test))]
fn screen_px_to_egui_pos(screen_px: (f32, f32), inner: egui::Rect, ppp: f32) -> egui::Pos2 {
    egui::pos2(
        screen_px.0 / ppp - inner.min.x,
        screen_px.1 / ppp - inner.min.y,
    )
}

#[cfg(target_os = "windows")]
fn win32_cursor_screen_px() -> Option<(f32, f32)> {
    #[repr(C)]
    struct WinPoint {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    extern "system" {
        #[link_name = "GetCursorPos"]
        fn get_cursor_pos(lp_point: *mut WinPoint) -> i32;
    }
    let mut pt = WinPoint { x: 0, y: 0 };
    // SAFETY: `pt` is a valid, writable pointer to a `WinPoint`.
    if unsafe { get_cursor_pos(&mut pt) } == 0 {
        return None;
    }
    Some((pt.x as f32, pt.y as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_extension_is_case_insensitive() {
        assert!(is_project(Path::new("E:/work/My Film.CAPRUST")));
        assert!(is_project(Path::new("project.caprust")));
        assert!(!is_project(Path::new("project.mp4")));
    }

    #[test]
    fn classifies_projects_media_and_ignored() {
        let drops = classify([
            PathBuf::from("a.caprust"),
            PathBuf::from("clip.mp4"),
            PathBuf::from("photo.JPG"),
            PathBuf::from("voice.wav"),
            PathBuf::from("notes.txt"),
            PathBuf::from("folder"),
        ]);
        assert_eq!(drops.projects, vec![PathBuf::from("a.caprust")]);
        assert_eq!(drops.media.len(), 3);
        assert_eq!(drops.media[0].1, MediaKind::Video);
        assert_eq!(drops.media[1].1, MediaKind::Image);
        assert_eq!(drops.media[2].1, MediaKind::Audio);
        assert_eq!(drops.ignored, 2);
    }

    #[test]
    fn magic_bytes_recognise_generic_filenames() {
        let dir = std::env::temp_dir().join("caprust-file-drop-tests");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("import-1759000000.bin");
        // Minimal MP4 header: size + "ftyp".
        std::fs::write(
            &p,
            [0, 0, 0, 24, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm'],
        )
        .unwrap();
        let drops = classify([p.clone()]);
        assert_eq!(drops.media.len(), 1);
        assert_eq!(drops.media[0].1, MediaKind::Video);
        assert_eq!(drops.media[0].0, p);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn empty_drop_is_empty() {
        assert!(classify(std::iter::empty()).is_empty());
    }

    #[test]
    fn screen_px_maps_to_egui_local_points_at_100_percent() {
        let inner = egui::Rect::from_min_size(egui::pos2(100.0, 200.0), egui::vec2(800.0, 600.0));
        let pos = screen_px_to_egui_pos((300.0, 500.0), inner, 1.0);
        assert!((pos.x - 200.0).abs() < 1e-3);
        assert!((pos.y - 300.0).abs() < 1e-3);
    }

    #[test]
    fn screen_px_maps_to_egui_local_points_at_150_percent() {
        let inner = egui::Rect::from_min_size(egui::pos2(100.0, 200.0), egui::vec2(800.0, 600.0));
        let pos = screen_px_to_egui_pos((450.0, 750.0), inner, 1.5);
        assert!((pos.x - 200.0).abs() < 1e-3);
        assert!((pos.y - 300.0).abs() < 1e-3);
    }
}
