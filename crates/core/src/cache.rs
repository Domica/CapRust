//! Clear project cache — regenerable artwork and waveforms.

use anyhow::Result;
use std::path::Path;

/// Path: <project>/cache/thumbnails/<id>.jpg
pub fn thumbnail_path(project_path: &Path, media_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("thumbnails")
        .join(format!("{media_id}.jpg"))
}

/// Best-effort: does the thumbnail already exist?
pub fn thumbnail_exists(project_path: &Path, media_id: uuid::Uuid) -> bool {
    thumbnail_path(project_path, media_id).is_file()
}

/// Path: <project>/cache/waveforms/<media_id>.bin
///
/// Binary format: 4-byte little-endian bucket count, then that many
/// f32 LE values in 0.0..=1.0. Same file for every clip that
/// references the media item.
pub fn waveform_path(project_path: &Path, media_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("waveforms")
        .join(format!("{media_id}.bin"))
}

/// Best-effort: does the waveform cache already exist?
pub fn waveform_exists(project_path: &Path, media_id: uuid::Uuid) -> bool {
    waveform_path(project_path, media_id).is_file()
}

/// Path: <project>/cache/masks/<clip_id>.mkv
///
/// One alpha-mask sequence per clip, encoded as FFV1 in Matroska so
/// the mask is lossless, alpha-capable, and a single seekable file.
/// Lossless was chosen over PNG sequences because 900 PNGs at 1080p
/// is ~1.8 GB, whereas the same sequence as FFV1 gray is closer to
/// 30-100 MB. Keyed by clip id, not media id: the mask reflects the
/// clip's own trim window, so two clips sharing a source still get
/// their own mask files.
pub fn mask_path(project_path: &Path, clip_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("masks")
        .join(format!("{clip_id}.mkv"))
}

/// Best-effort: does the mask sequence already exist?
pub fn mask_exists(project_path: &Path, clip_id: uuid::Uuid) -> bool {
    let p = mask_path(project_path, clip_id);
    p.is_file() && p.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// Path: <project>/cache/anon/<clip_id>.mkv
///
/// One face-box mask sequence per clip (white filled rects on black),
/// encoded as FFV1 in Matroska like the bg-removal masks. Consumed by
/// the render graph, which blurs the video and merges the blurred copy
/// back through this mask. Keyed by clip id for the same reason as
/// `mask_path` (per-clip trim window).
pub fn anon_path(project_path: &Path, clip_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("anon")
        .join(format!("{clip_id}.mkv"))
}

/// Best-effort: does a non-empty anonymize mask already exist?
pub fn anon_exists(project_path: &Path, clip_id: uuid::Uuid) -> bool {
    let p = anon_path(project_path, clip_id);
    p.is_file() && p.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// Path: <project>/cache/stab/<clip_id>.trf
///
/// One vidstab transforms file per clip, written by the stabilization
/// detect job (pass 1) and consumed by the render graph as
/// `vidstabtransform=input=...` (pass 2). Keyed by clip id, not media
/// id: the transforms reflect the clip's own source window, so two
/// clips sharing a source still get their own files. A plain text
/// file (per-frame transform list), typically tens of KB.
pub fn stab_path(project_path: &Path, clip_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("stab")
        .join(format!("{clip_id}.trf"))
}

/// Best-effort: does a non-empty transforms file already exist?
pub fn stab_exists(project_path: &Path, clip_id: uuid::Uuid) -> bool {
    let p = stab_path(project_path, clip_id);
    p.is_file() && p.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// Path: <project>/cache/inpaint/<clip_id>.mp4
///
/// Inpainted video from LaMa inpainting (object removal Phase 2).
/// Keyed by clip id for the same reason as `mask_path` (per-clip trim window).
/// H.264 MP4 for compatibility with the export pipeline.
pub fn inpaint_path(project_path: &Path, clip_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("inpaint")
        .join(format!("{clip_id}.mp4"))
}

/// Best-effort: does a non-empty inpainted video already exist?
pub fn inpaint_exists(project_path: &Path, clip_id: uuid::Uuid) -> bool {
    let p = inpaint_path(project_path, clip_id);
    p.is_file() && p.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

/// GFPGAN-restored video for one clip, encoded FFV1 in Matroska so the
/// AI-restored faces survive without a second generation of lossy
/// compression. Keyed by clip id because the file covers the clip's
/// own source window.
pub fn face_restore_path(project_path: &Path, clip_id: uuid::Uuid) -> std::path::PathBuf {
    project_path
        .join("cache")
        .join("gfpgan")
        .join(format!("{clip_id}.mkv"))
}

/// Best-effort: does a non-empty restored video already exist?
pub fn face_restore_exists(project_path: &Path, clip_id: uuid::Uuid) -> bool {
    let p = face_restore_path(project_path, clip_id);
    p.is_file() && p.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

pub fn clear_cache(project_path: &Path) -> Result<usize> {
    let cache_dir = project_path.join("cache");
    if !cache_dir.exists() {
        return Ok(0);
    }
    let count = count_files(&cache_dir);
    std::fs::remove_dir_all(&cache_dir)?;
    Ok(count)
}

fn count_files(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(|e| e.ok())
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                count_files(&p)
            } else {
                1
            }
        })
        .sum()
}

/// Recursive size in bytes of everything under `<project>/cache`.
/// Metadata-only walk; missing dir counts as 0.
pub fn cache_size_bytes(project_path: &Path) -> u64 {
    fn dir_size(dir: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        entries
            .filter_map(|e| e.ok())
            .map(|e| {
                let p = e.path();
                if p.is_dir() {
                    dir_size(&p)
                } else {
                    p.metadata().map(|m| m.len()).unwrap_or(0)
                }
            })
            .sum()
    }
    dir_size(&project_path.join("cache"))
}

/// Human-readable byte size ("512 B", "1.2 MB", "3.4 GB").
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// Cache subdirs whose files are keyed by clip id.
const CLIP_CACHE_SUBDIRS: [&str; 5] = ["masks", "anon", "stab", "inpaint", "gfpgan"];
/// Cache subdirs whose files are keyed by media id.
const MEDIA_CACHE_SUBDIRS: [&str; 2] = ["thumbnails", "waveforms"];

/// Remove cache files whose key id is no longer referenced by the
/// project (clip deleted, media item removed). Only regular files
/// named `<uuid>.*` inside the known cache subdirs are considered;
/// anything else is left untouched. Returns the number of files
/// removed. Best-effort: unreadable dirs count as 0, individual
/// removal failures are logged and skipped.
pub fn clean_stale_cache(
    project_path: &Path,
    clip_ids: &std::collections::HashSet<uuid::Uuid>,
    media_ids: &std::collections::HashSet<uuid::Uuid>,
) -> Result<usize> {
    let mut removed = 0;
    for sub in CLIP_CACHE_SUBDIRS {
        removed += clean_stale_subdir(&project_path.join("cache").join(sub), clip_ids)?;
    }
    for sub in MEDIA_CACHE_SUBDIRS {
        removed += clean_stale_subdir(&project_path.join("cache").join(sub), media_ids)?;
    }
    Ok(removed)
}

fn clean_stale_subdir(dir: &Path, keep: &std::collections::HashSet<uuid::Uuid>) -> Result<usize> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(0);
    };
    let mut removed = 0;
    for e in entries.filter_map(|e| e.ok()) {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        // Only touch files named after a uuid — anything else in the
        // cache dir is not ours to judge.
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(id) = uuid::Uuid::parse_str(stem) else {
            continue;
        };
        if !keep.contains(&id) {
            match std::fs::remove_file(&p) {
                Ok(()) => removed += 1,
                Err(e) => tracing::warn!("cache auto-clean: cannot remove {}: {e}", p.display()),
            }
        }
    }
    Ok(removed)
}

// ---------------------------------------------------------------------------
// Narration cache (global, in models_dir)
// ---------------------------------------------------------------------------
//
// TTS output is deterministic for a given (text, voice_id) pair, so we
// cache WAVs by hash rather than per-clip. This keeps the project file
// small and sync-friendly: a regenerable audio asset never needs to be
// committed alongside the .caprust file.
//
// Layout: <models_dir>/narration/<blake3(text|voice_id)>.wav

/// Hash used as the narration cache key. Deterministic across runs.
pub fn narration_hash(text: &str, voice_id: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(voice_id.as_bytes());
    hasher.update(b"|");
    hasher.update(text.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// Path where the TTS WAV for this (text, voice_id) lives.
pub fn narration_path(
    models_dir: &std::path::Path,
    text: &str,
    voice_id: &str,
) -> std::path::PathBuf {
    models_dir
        .join("narration")
        .join(format!("{}.wav", narration_hash(text, voice_id)))
}

/// Best-effort: has this narration already been synthesized?
pub fn narration_exists(models_dir: &std::path::Path, text: &str, voice_id: &str) -> bool {
    narration_path(models_dir, text, voice_id).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_path_is_under_cache_masks() {
        let p = mask_path(std::path::Path::new("/proj"), uuid::Uuid::nil());
        let s = p.to_string_lossy();
        assert!(s.contains("cache"), "path missing cache/: {s}");
        assert!(s.contains("masks"), "path missing masks/: {s}");
        assert!(s.ends_with(".mkv"), "path should end in .mkv: {s}");
    }

    #[test]
    fn mask_path_keys_on_clip_id() {
        let a = uuid::Uuid::new_v4();
        let b = uuid::Uuid::new_v4();
        let pa = mask_path(std::path::Path::new("/p"), a);
        let pb = mask_path(std::path::Path::new("/p"), b);
        assert_ne!(pa, pb);
        assert!(pa.to_string_lossy().contains(&a.to_string()));
    }

    #[test]
    fn stab_path_is_under_cache_stab() {
        let id = uuid::Uuid::new_v4();
        let p = stab_path(std::path::Path::new("/proj"), id);
        let s = p.to_string_lossy();
        assert!(s.contains("cache"), "path missing cache/: {s}");
        assert!(s.contains("stab"), "path missing stab/: {s}");
        assert!(s.ends_with(".trf"), "path should end in .trf: {s}");
        assert!(s.contains(&id.to_string()));
        assert!(!stab_exists(std::path::Path::new("/proj"), id));
    }

    /// Unique temp project dir per test; removed at the end.
    fn temp_project() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("caprust-cache-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cache_size_sums_files_recursively() {
        let proj = temp_project();
        let masks = proj.join("cache").join("masks");
        let thumbs = proj.join("cache").join("thumbnails");
        std::fs::create_dir_all(&masks).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        std::fs::write(masks.join("a.mkv"), vec![0u8; 100]).unwrap();
        std::fs::write(thumbs.join("b.jpg"), vec![0u8; 28]).unwrap();
        assert_eq!(cache_size_bytes(&proj), 128);
        assert_eq!(cache_size_bytes(&proj.join("nonexistent")), 0);
        std::fs::remove_dir_all(&proj).unwrap();
    }

    #[test]
    fn format_size_picks_unit() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_size(3u64 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn clean_stale_removes_only_unreferenced_uuid_files() {
        let proj = temp_project();
        let keep_clip = uuid::Uuid::new_v4();
        let gone_clip = uuid::Uuid::new_v4();
        let keep_media = uuid::Uuid::new_v4();
        let gone_media = uuid::Uuid::new_v4();

        let masks = proj.join("cache").join("masks");
        let thumbs = proj.join("cache").join("thumbnails");
        let stab = proj.join("cache").join("stab");
        std::fs::create_dir_all(&masks).unwrap();
        std::fs::create_dir_all(&thumbs).unwrap();
        std::fs::create_dir_all(&stab).unwrap();
        std::fs::write(masks.join(format!("{keep_clip}.mkv")), b"x").unwrap();
        std::fs::write(masks.join(format!("{gone_clip}.mkv")), b"x").unwrap();
        std::fs::write(thumbs.join(format!("{keep_media}.jpg")), b"x").unwrap();
        std::fs::write(thumbs.join(format!("{gone_media}.jpg")), b"x").unwrap();
        // Non-uuid file must survive.
        std::fs::write(stab.join("notes.txt"), b"x").unwrap();
        std::fs::write(stab.join(format!("{gone_clip}.trf")), b"x").unwrap();

        let clip_ids = [keep_clip].into_iter().collect();
        let media_ids = [keep_media].into_iter().collect();
        let removed = clean_stale_cache(&proj, &clip_ids, &media_ids).unwrap();
        assert_eq!(removed, 3);

        assert!(masks.join(format!("{keep_clip}.mkv")).is_file());
        assert!(!masks.join(format!("{gone_clip}.mkv")).exists());
        assert!(thumbs.join(format!("{keep_media}.jpg")).is_file());
        assert!(!thumbs.join(format!("{gone_media}.jpg")).exists());
        assert!(
            stab.join("notes.txt").is_file(),
            "non-uuid file must survive"
        );
        assert!(!stab.join(format!("{gone_clip}.trf")).exists());

        // Second run is a no-op.
        let removed = clean_stale_cache(&proj, &clip_ids, &media_ids).unwrap();
        assert_eq!(removed, 0);
        std::fs::remove_dir_all(&proj).unwrap();
    }
}
