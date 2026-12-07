//! GitHub Releases update checker.
//!
//! Called once per app startup. Two layers of protection against
//! hammering the API:
//!  1. `AppSettings.check_for_updates` (user opt-out).
//!  2. A cache file at `%APPDATA%/CapRust/last_update_check.json` whose
//!     presence within 24 h short-circuits the network call.
//!
//! All failures are silent. The UI shows a toast only when a strictly
//! newer version is available.
//!
//! Version comparison is done with a minimal hand-rolled semver parser:
//! `<major>.<minor>.<patch>` with an optional `-<prerelease>` suffix.
//! Prerelease versions are considered OLDER than the matching release,
//! which matches the practical intent ("don't nag about rc1 if you're
//! on 1.0.0").

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

/// Result of an update check that found something newer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    /// Version we would update to, e.g. "0.2.0".
    pub latest_version: String,
    /// The currently running version (from CARGO_PKG_VERSION).
    pub current_version: String,
    /// HTML page for the release (browser target).
    pub release_url: String,
    /// Direct download URL for the installer.
    #[serde(default)]
    pub download_url: String,
    /// Which build variant `download_url` matches ("standard"/"cuda"/"directml").
    #[serde(default)]
    pub download_variant: String,
    /// ISO 8601 publish timestamp as reported by GitHub (informational).
    pub published_at: String,
}

/// Persistent cache entry. Written after every successful check.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    /// Unix seconds when we last hit the API.
    pub last_check_ts: u64,
    /// Version string we saw at that time (for logging).
    pub latest_version_seen: String,
    /// Release HTML URL we saw at that time.
    pub release_url: String,
    /// Unix seconds before which the UI should NOT show an update toast.
    /// Set by "Remind me later" (now + 7 days). None = no snooze.
    #[serde(default)]
    pub snooze_until: Option<u64>,
    /// Version the user explicitly chose to skip. When this matches the
    /// latest version seen, the UI stays silent. Any newer version
    /// clears this and shows the toast again.
    #[serde(default)]
    pub skipped_version: Option<String>,
}

/// Cache TTL: 24 h. Any successful check refreshes it.
pub const CACHE_TTL_SECS: u64 = 24 * 60 * 60;

/// Default snooze duration for "Remind me later".
pub const SNOOZE_DURATION_SECS: u64 = 7 * 24 * 60 * 60;

/// Which Windows build variant is running.
///
/// The release pipeline ships three variants. The installer asset and the
/// portable zip both carry a suffix (`-cuda`, `-directml`, none for
/// standard), and the installed EXE keeps the same suffix in its file name
/// (`caprust-app-cuda.exe`). The update checker uses this to download the
/// setup EXE matching the installed variant instead of always the plain one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildVariant {
    Standard,
    Cuda,
    DirectMl,
}

impl BuildVariant {
    /// Detect from an EXE file name such as "caprust-app-cuda.exe".
    pub fn from_exe_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.contains("cuda") {
            Self::Cuda
        } else if lower.contains("directml") {
            Self::DirectMl
        } else {
            Self::Standard
        }
    }

    /// Variant of the currently running binary. Falls back to Standard when
    /// the EXE path cannot be read — the plain setup is the safe default.
    pub fn detect() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .map(|n| Self::from_exe_name(&n))
            .unwrap_or(Self::Standard)
    }

    /// Suffix used in release asset names; empty for the standard build.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Standard => "",
            Self::Cuda => "-cuda",
            Self::DirectMl => "-directml",
        }
    }

    /// Installer asset name for a version, e.g.
    /// "CapRust-0.9.38-win64-setup-cuda.exe".
    pub fn setup_asset_name(self, version: &str) -> String {
        format!("CapRust-{version}-win64-setup{}.exe", self.suffix())
    }

    /// Lower-case name used in logs and `UpdateInfo::download_variant`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Cuda => "cuda",
            Self::DirectMl => "directml",
        }
    }
}

/// Where the cache lives. Uses %APPDATA%/CapRust on Windows,
/// ~/.caprust on Unix-like.
pub fn cache_path() -> PathBuf {
    let base = std::env::var("APPDATA")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    Path::new(&base)
        .join("CapRust")
        .join("last_update_check.json")
}

/// Read the cache if it exists and is parseable. Err only on I/O that
/// is not "file missing"; missing files return Ok(None).
pub fn read_cache() -> Result<Option<CacheEntry>> {
    let path = cache_path();
    if !path.is_file() {
        return Ok(None);
    }
    let data =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    match serde_json::from_str::<CacheEntry>(&data) {
        Ok(entry) => Ok(Some(entry)),
        Err(e) => {
            // Corrupt cache is not fatal — treat as missing.
            tracing::warn!("update_checker: ignoring corrupt cache: {e}");
            Ok(None)
        }
    }
}

/// Write the cache after a successful check. Best-effort.
pub fn write_cache(entry: &CacheEntry) -> Result<()> {
    let path = cache_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(entry).context("serialize cache")?;
    std::fs::write(&path, json).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Snooze the update toast for the default duration. Preserves any
/// other cache fields. Called by the UI when the user picks
/// "Remind me later".
pub fn snooze_default(latest_version: &str, release_url: &str) -> Result<()> {
    let mut entry = read_cache()?.unwrap_or_else(|| CacheEntry {
        last_check_ts: now_secs(),
        latest_version_seen: latest_version.to_string(),
        release_url: release_url.to_string(),
        snooze_until: None,
        skipped_version: None,
    });
    entry.latest_version_seen = latest_version.to_string();
    entry.release_url = release_url.to_string();
    entry.snooze_until = Some(now_secs() + SNOOZE_DURATION_SECS);
    write_cache(&entry)
}

/// Mark a version as skipped. The UI stays silent for that exact
/// version until a newer one appears. Called by "Skip this version".
pub fn skip_version(version: &str) -> Result<()> {
    let mut entry = read_cache()?.unwrap_or_else(|| CacheEntry {
        last_check_ts: now_secs(),
        latest_version_seen: version.to_string(),
        release_url: String::new(),
        snooze_until: None,
        skipped_version: None,
    });
    entry.skipped_version = Some(version.to_string());
    write_cache(&entry)
}

/// Should the UI show a toast for `info`, given the current cache?
/// False when the user is snoozing, or has skipped exactly this version.
pub fn should_notify(info: &UpdateInfo) -> bool {
    let Ok(Some(entry)) = read_cache() else {
        return true;
    };
    if let Some(until) = entry.snooze_until {
        if now_secs() < until {
            tracing::debug!(
                "update_checker: snoozed for {} more seconds",
                until.saturating_sub(now_secs())
            );
            return false;
        }
    }
    if let Some(skipped) = entry.skipped_version {
        if skipped == info.latest_version {
            tracing::debug!(
                "update_checker: user skipped version {}",
                info.latest_version
            );
            return false;
        }
    }
    true
}

/// Pick the newest non-draft release from a `/releases` response.
/// Returns `(tag_name, html_url, published_at)`. Prerelease entries
/// are accepted -- CapRust ships every release as a prerelease
/// until 1.0.
fn pick_latest_release(
    body: &str,
    variant: BuildVariant,
) -> Result<(String, String, String, String)> {
    let parsed: serde_json::Value =
        serde_json::from_str(body).context("parse GitHub releases JSON")?;
    let releases = parsed
        .as_array()
        .ok_or_else(|| anyhow!("GitHub releases response is not an array"))?;
    let release = releases
        .iter()
        .find(|r| !r.get("draft").and_then(|v| v.as_bool()).unwrap_or(false))
        .ok_or_else(|| anyhow!("no non-draft releases found"))?;
    let tag = release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("GitHub release missing tag_name"))?
        .to_string();
    let html_url = release
        .get("html_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("GitHub release missing html_url"))?
        .to_string();
    if !is_release_url(&html_url) {
        return Err(anyhow!("unexpected release URL: {html_url}"));
    }
    let published_at = release
        .get("published_at")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let version = tag.trim_start_matches('v');
    let download_url = release
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|assets| pick_setup_asset(assets, version, variant))
        .unwrap_or_default();
    Ok((tag, html_url, published_at, download_url))
}

/// Pick the setup EXE download URL from a release's asset list.
///
/// Preference order:
///  1. the exact asset for `variant` — `CapRust-<v>-win64-setup<variant>.exe`
///  2. the plain asset — releases from before the GPU variants existed have
///     only this one, and a standard update still beats none
///  3. any other `*-win64-setup*.exe` asset
fn pick_setup_asset(
    assets: &[serde_json::Value],
    version: &str,
    variant: BuildVariant,
) -> Option<String> {
    let exact = variant.setup_asset_name(version);
    let plain = BuildVariant::Standard.setup_asset_name(version);
    let is_setup = |name: &str| name.ends_with(".exe") && name.contains("-win64-setup");
    let url_of = |a: &serde_json::Value| {
        a.get("browser_download_url")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    let mut plain_url = None;
    for a in assets {
        let Some(name) = a.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        if !is_setup(name) {
            continue;
        }
        let Some(url) = url_of(a) else { continue };
        if name == exact {
            return Some(url);
        }
        if name == plain {
            plain_url = Some(url);
        }
    }
    if let Some(url) = plain_url {
        return Some(url);
    }
    assets.iter().find_map(|a| {
        let name = a.get("name").and_then(|v| v.as_str())?;
        if is_setup(name) {
            url_of(a)
        } else {
            None
        }
    })
}

/// Check GitHub Releases for the latest version.
///
/// Returns `Ok(Some(info))` only if a strictly newer version exists.
/// Returns `Ok(None)` if already up to date, cache is fresh, or the
/// user has disabled checks (the caller passes `enabled=false`).
/// Returns Err on network / parse failures — the UI is expected to
/// log and ignore.
pub fn check(current_version: &str, enabled: bool) -> Result<Option<UpdateInfo>> {
    check_with_variant(current_version, enabled, BuildVariant::detect())
}

/// Same as [`check`], but with an explicit build variant. Split out so the
/// variant-dependent asset picking can be exercised in tests without
/// depending on the running EXE's file name.
pub fn check_with_variant(
    current_version: &str,
    enabled: bool,
    variant: BuildVariant,
) -> Result<Option<UpdateInfo>> {
    if !enabled {
        return Ok(None);
    }

    // Throttle: return early if cache is fresh. Even if the cache
    // recorded a newer version previously, we don't want to re-nag more
    // than once a day. The UI can show a persistent badge separately
    // if it wants.
    if let Ok(Some(entry)) = read_cache() {
        let age = now_secs().saturating_sub(entry.last_check_ts);
        if age < CACHE_TTL_SECS {
            tracing::debug!(
                "update_checker: cache fresh ({}s old), skipping network",
                age
            );
            return Ok(None);
        }
    }

    // /releases/latest excludes prereleases, and every CapRust
    // release is a prerelease until 1.0. Fetch the list and take
    // the newest non-draft entry instead.
    let url = "https://api.github.com/repos/Domica/CapRust/releases?per_page=20";
    tracing::debug!("update_checker: GET {url}");

    let resp = ureq::get(url)
        .set("User-Agent", "CapRust-update-checker")
        .set("Accept", "application/vnd.github+json")
        .call()
        .with_context(|| format!("GET {url}"))?;

    let body = resp
        .into_string()
        .context("read GitHub releases response")?;
    let (tag, html_url, published_at, download_url) = pick_latest_release(&body, variant)?;
    if !download_url.is_empty() {
        tracing::debug!(
            "update_checker: picked {} asset for variant {} ({})",
            download_url,
            variant.name(),
            tag
        );
    }

    // Tags are typically prefixed with 'v'. Strip it if present.
    let latest = tag.trim_start_matches('v').to_string();

    // Always record the check time, even if we are up to date — the
    // throttle depends on it.
    let _ = write_cache(&CacheEntry {
        last_check_ts: now_secs(),
        latest_version_seen: latest.clone(),
        release_url: html_url.to_string(),
        // Fresh check overwrites ts but preserves any existing snooze /
        // skip. Read what was there before and carry it forward.
        snooze_until: read_cache().ok().flatten().and_then(|c| c.snooze_until),
        skipped_version: read_cache().ok().flatten().and_then(|c| c.skipped_version),
    });

    match parse_version(&latest).zip(parse_version(current_version)) {
        Some((latest_v, current_v)) => {
            if latest_v > current_v {
                Ok(Some(UpdateInfo {
                    latest_version: latest,
                    current_version: current_version.to_string(),
                    release_url: html_url.to_string(),
                    download_url: download_url.to_string(),
                    download_variant: variant.name().to_string(),
                    published_at,
                }))
            } else {
                tracing::info!(
                    "update_checker: up to date (current={current_version}, latest={latest})"
                );
                Ok(None)
            }
        }
        None => {
            tracing::warn!(
                "update_checker: could not parse versions (current={current_version}, latest={latest})"
            );
            Ok(None)
        }
    }
}

/// The URL is handed to the OS browser opener, so only accept pages on
/// this repo (never `file:`, other hosts, or local paths).
fn is_release_url(url: &str) -> bool {
    url.starts_with("https://github.com/Domica/CapRust/")
}

// ---------------------------------------------------------------------------
// Minimal semver parser
// ---------------------------------------------------------------------------

/// Parsed version. Prerelease is deliberately coarse: any suffix makes
/// the version sort BEFORE the equivalent release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// 0 for stable, 1 for prerelease (sorts lower than stable).
    pub prerelease_rank: u8,
}

/// Parse `MAJOR.MINOR.PATCH[-anything]`. Returns None on malformed input.
pub fn parse_version(s: &str) -> Option<Version> {
    let (core, suffix) = match s.split_once('-') {
        Some((c, _)) => (c, true),
        None => (s, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(Version {
        major,
        minor,
        patch,
        // Stable (no suffix) sorts AFTER prerelease with identical numbers.
        prerelease_rank: if suffix { 0 } else { 1 },
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn release_url_must_be_this_repo_over_https() {
        assert!(is_release_url(
            "https://github.com/Domica/CapRust/releases/tag/v1.0.0"
        ));
        assert!(!is_release_url("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_release_url("http://github.com/Domica/CapRust/releases"));
        assert!(!is_release_url("https://github.com/Domica/CapRustEvil/x"));
        assert!(!is_release_url("https://evil.example/Domica/CapRust/"));
        assert!(!is_release_url("calc.exe"));
    }

    use super::*;

    #[test]
    fn parse_basic_semver() {
        let v = parse_version("1.2.3").unwrap();
        assert_eq!(v.major, 1);
        assert_eq!(v.minor, 2);
        assert_eq!(v.patch, 3);
        assert_eq!(v.prerelease_rank, 1);
    }

    #[test]
    fn parse_prerelease() {
        let v = parse_version("1.2.3-rc.1").unwrap();
        assert_eq!(v.prerelease_rank, 0);
        assert!(v < parse_version("1.2.3").unwrap());
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse_version("").is_none());
        assert!(parse_version("1.2").is_none());
        assert!(parse_version("1.2.3.4").is_none());
        assert!(parse_version("v1.2.3").is_none()); // 'v' prefix handled by caller
        assert!(parse_version("a.b.c").is_none());
    }

    #[test]
    fn comparison_is_numeric_not_lexicographic() {
        // "10" must beat "9" even though "1" < "9" as strings.
        assert!(parse_version("1.10.0").unwrap() > parse_version("1.9.0").unwrap());
        // And the inverse must also hold numerically.
        assert!(parse_version("0.2.0").unwrap() < parse_version("0.10.0").unwrap());
    }

    #[test]
    fn picks_first_non_draft_from_release_list() {
        let body = r#"[
            {"draft": true,  "tag_name": "v9.9.9", "html_url": "https://github.com/Domica/CapRust/releases/tag/v9.9.9"},
            {"draft": false, "prerelease": true, "tag_name": "v0.9.0", "published_at": "2026-10-05T08:00:00Z", "html_url": "https://github.com/Domica/CapRust/releases/tag/v0.9.0"},
            {"draft": false, "tag_name": "v0.8.4", "html_url": "https://github.com/Domica/CapRust/releases/tag/v0.8.4"}
        ]"#;
        let (tag, url, published, _) = pick_latest_release(body, BuildVariant::Standard).unwrap();
        assert_eq!(tag, "v0.9.0");
        assert_eq!(url, "https://github.com/Domica/CapRust/releases/tag/v0.9.0");
        assert_eq!(published, "2026-10-05T08:00:00Z");
    }

    #[test]
    fn reject_non_array_response() {
        let body = r#"{"message":"Not Found"}"#;
        assert!(pick_latest_release(body, BuildVariant::Standard).is_err());
    }

    #[test]
    fn reject_empty_release_list() {
        assert!(pick_latest_release("[]", BuildVariant::Standard).is_err());
    }

    #[test]
    fn reject_all_drafts() {
        let body = r#"[{"draft": true, "tag_name": "v1", "html_url": "https://github.com/Domica/CapRust/releases/tag/v1"}]"#;
        assert!(pick_latest_release(body, BuildVariant::Standard).is_err());
    }

    #[test]
    fn reject_foreign_release_url() {
        let body = r#"[{"draft": false, "tag_name": "v1", "html_url": "https://evil.example/x"}]"#;
        assert!(pick_latest_release(body, BuildVariant::Standard).is_err());
    }

    #[test]
    fn cache_path_lives_under_caprust_dir() {
        let p = cache_path();
        assert!(p.to_string_lossy().contains("CapRust"));
        assert!(p.to_string_lossy().ends_with("last_update_check.json"));
    }

    #[test]
    fn cache_entry_deserializes_without_snooze_or_skip() {
        // Old-format cache from a previous install must still load.
        let json = r#"{
            "last_check_ts": 100,
            "latest_version_seen": "0.1.0",
            "release_url": "https://x"
        }"#;
        let entry: CacheEntry = serde_json::from_str(json).unwrap();
        assert_eq!(entry.last_check_ts, 100);
        assert!(entry.snooze_until.is_none());
        assert!(entry.skipped_version.is_none());
    }

    #[test]
    fn cache_entry_roundtrips_snooze_and_skip() {
        let entry = CacheEntry {
            last_check_ts: 42,
            latest_version_seen: "0.2.0".into(),
            release_url: "https://x".into(),
            snooze_until: Some(1000),
            skipped_version: Some("0.2.0".into()),
        };
        let json = serde_json::to_string(&entry).unwrap();
        let back: CacheEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back.snooze_until, Some(1000));
        assert_eq!(back.skipped_version.as_deref(), Some("0.2.0"));
    }

    #[test]
    fn variant_detects_from_exe_name() {
        assert_eq!(
            BuildVariant::from_exe_name("caprust-app.exe"),
            BuildVariant::Standard
        );
        assert_eq!(
            BuildVariant::from_exe_name("caprust-app-cuda.exe"),
            BuildVariant::Cuda
        );
        assert_eq!(
            BuildVariant::from_exe_name("caprust-app-directml.exe"),
            BuildVariant::DirectMl
        );
        // Case-insensitive, and only the file name matters.
        assert_eq!(
            BuildVariant::from_exe_name("CapRust-App-CUDA.exe"),
            BuildVariant::Cuda
        );
        assert_eq!(
            BuildVariant::from_exe_name("C:\\tools\\DIRECTML\\caprust-app.exe"),
            BuildVariant::DirectMl
        );
    }

    #[test]
    fn setup_asset_names_carry_the_variant_suffix() {
        assert_eq!(
            BuildVariant::Standard.setup_asset_name("0.9.38"),
            "CapRust-0.9.38-win64-setup.exe"
        );
        assert_eq!(
            BuildVariant::Cuda.setup_asset_name("0.9.38"),
            "CapRust-0.9.38-win64-setup-cuda.exe"
        );
        assert_eq!(
            BuildVariant::DirectMl.setup_asset_name("0.9.38"),
            "CapRust-0.9.38-win64-setup-directml.exe"
        );
    }

    fn assets_json(names: &[&str]) -> Vec<serde_json::Value> {
        names
            .iter()
            .map(|n| {
                serde_json::json!({
                    "name": n,
                    "browser_download_url": format!(
                        "https://github.com/Domica/CapRust/releases/download/v0.9.39/{n}"
                    ),
                })
            })
            .collect()
    }

    #[test]
    fn setup_pick_prefers_the_matching_variant_asset() {
        let assets = assets_json(&[
            "CapRust-0.9.39-win64-setup.exe",
            "CapRust-0.9.39-win64-setup-cuda.exe",
            "CapRust-0.9.39-win64-setup-directml.exe",
            "caprust-0.9.39-windows.zip",
            "caprust-0.9.39-windows-cuda.zip",
        ]);
        let url = pick_setup_asset(&assets, "0.9.39", BuildVariant::Cuda).unwrap();
        assert!(
            url.ends_with("CapRust-0.9.39-win64-setup-cuda.exe"),
            "{url}"
        );
        let url = pick_setup_asset(&assets, "0.9.39", BuildVariant::DirectMl).unwrap();
        assert!(
            url.ends_with("CapRust-0.9.39-win64-setup-directml.exe"),
            "{url}"
        );
        let url = pick_setup_asset(&assets, "0.9.39", BuildVariant::Standard).unwrap();
        assert!(url.ends_with("CapRust-0.9.39-win64-setup.exe"), "{url}");
    }

    #[test]
    fn setup_pick_falls_back_to_plain_when_variant_asset_is_missing() {
        // Releases from before the GPU variants existed ship only the plain
        // setup EXE; a cuda user must still get an update, not an empty URL.
        let assets = assets_json(&[
            "CapRust-0.9.39-win64-setup.exe",
            "caprust-0.9.39-windows.zip",
        ]);
        let url = pick_setup_asset(&assets, "0.9.39", BuildVariant::Cuda).unwrap();
        assert!(url.ends_with("CapRust-0.9.39-win64-setup.exe"), "{url}");
    }

    #[test]
    fn setup_pick_ignores_non_setup_assets() {
        let assets = assets_json(&[
            "caprust-0.9.39-windows-cuda.zip",
            "CapRust-0.9.39.deb",
            "CapRust-0.9.39.apk",
        ]);
        assert!(pick_setup_asset(&assets, "0.9.39", BuildVariant::Cuda).is_none());
    }

    #[test]
    fn pick_latest_release_returns_the_variant_setup_url() {
        let body = r#"[{
            "draft": false, "tag_name": "v0.9.39", "published_at": "2026-12-07T08:00:00Z",
            "html_url": "https://github.com/Domica/CapRust/releases/tag/v0.9.39",
            "assets": [
                {"name": "CapRust-0.9.39-win64-setup.exe",          "browser_download_url": "https://x/setup.exe"},
                {"name": "CapRust-0.9.39-win64-setup-cuda.exe",     "browser_download_url": "https://x/setup-cuda.exe"},
                {"name": "CapRust-0.9.39-win64-setup-directml.exe", "browser_download_url": "https://x/setup-directml.exe"}
            ]
        }]"#;
        let (_, _, _, url) = pick_latest_release(body, BuildVariant::Cuda).unwrap();
        assert_eq!(url, "https://x/setup-cuda.exe");
        let (_, _, _, url) = pick_latest_release(body, BuildVariant::DirectMl).unwrap();
        assert_eq!(url, "https://x/setup-directml.exe");
        let (_, _, _, url) = pick_latest_release(body, BuildVariant::Standard).unwrap();
        assert_eq!(url, "https://x/setup.exe");
    }
}
