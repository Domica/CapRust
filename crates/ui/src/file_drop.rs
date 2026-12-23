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
}
