//! GitHub Releases metadata parsing and SHA-256 checksum verification for Smooth Life auto-updates.

use crate::compat::SemVer;
use serde::Deserialize;

pub const REPO_SLUG: &str = "cjust689/smooth-life";
pub const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/cjust689/smooth-life/releases/latest";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: SemVer,
    pub tag: String,
    pub html_url: String,
    pub widget_url: Option<String>,
    pub cli_url: Option<String>,
    pub sums_url: Option<String>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

/// Parses a GitHub Releases `/releases/latest` JSON response and returns `Some(ReleaseInfo)`
/// only when it represents a newer stable release than `current`.
pub fn parse_newer_release(json: &str, current: SemVer) -> Option<ReleaseInfo> {
    let rel: GhRelease = serde_json::from_str(json).ok()?;
    if rel.draft || rel.prerelease {
        return None;
    }
    let version = SemVer::parse(&rel.tag_name)?;
    if version <= current {
        return None;
    }
    let find = |name: &str| {
        rel.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| a.browser_download_url.clone())
    };
    Some(ReleaseInfo {
        version,
        tag: rel.tag_name,
        html_url: rel.html_url,
        widget_url: find("smooth-life-widget.exe"),
        cli_url: find("smooth-life.exe"),
        sums_url: find("SHA256SUMS.txt"),
    })
}

/// Looks up the expected lowercase hex SHA-256 digest for `filename` in a standard `sha256sum` file.
pub fn expected_sha256(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && name.eq_ignore_ascii_case(filename)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_and_checksum_manifest() {
        let json = r#"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/cjust689/smooth-life/releases/tag/v0.2.0",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "smooth-life-widget.exe", "browser_download_url": "https://example.com/w.exe"},
                {"name": "smooth-life.exe", "browser_download_url": "https://example.com/c.exe"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/sums.txt"}
            ]
        }"#;
        let newer = parse_newer_release(json, SemVer::new(0, 1, 0)).unwrap();
        assert_eq!(newer.version, SemVer::new(0, 2, 0));
        assert_eq!(
            newer.widget_url.as_deref(),
            Some("https://example.com/w.exe")
        );
        assert_eq!(parse_newer_release(json, SemVer::new(0, 2, 0)), None);

        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  smooth-life-widget.exe\n";
        assert_eq!(
            expected_sha256(sums, "smooth-life-widget.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(expected_sha256(sums, "other.exe"), None);
    }
}
