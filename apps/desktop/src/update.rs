//! Tells you when a newer Gume is out: at startup the app asks GitHub
//! for this repository's releases and compares the newest `desktop-v*` tag
//! with its own version. Nothing is downloaded or installed by itself; the
//! banner links to the installer for this platform.

use serde::Deserialize;

/// This build's version, from the release tag (see build.rs).
pub(crate) const VERSION: &str = env!("GUME_VERSION");

/// Where releases are published.
const RELEASES_API: &str = "https://api.github.com/repos/gume-app/gume/releases?per_page=30";
const TAG_PREFIX: &str = "desktop-v";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Update {
    pub version: String,
    /// The installer for this platform, or the release page.
    pub url: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// `1.2.3` → (1, 2, 3); anything unparsable is 0.
fn parse(version: &str) -> (u64, u64, u64) {
    let mut parts = version
        .trim_start_matches(TAG_PREFIX)
        .trim_start_matches('v')
        .split(['.', '-'])
        .map(|part| part.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// The file a user on this platform wants: the installer.
fn installer_suffix() -> &'static str {
    if cfg!(target_os = "windows") {
        "-setup.exe"
    } else if cfg!(target_os = "macos") {
        ".dmg"
    } else {
        ".tar.gz"
    }
}

/// The newest release above `current` that has a file for this system (the
/// Mac's can join a release hours later), from the API's JSON.
fn newest(json: &str, current: &str) -> Option<Update> {
    let releases: Vec<Release> = serde_json::from_str(json).ok()?;
    releases
        .into_iter()
        .filter(|release| !release.draft && release.tag_name.starts_with(TAG_PREFIX))
        .filter(|release| parse(&release.tag_name) > parse(current))
        .filter_map(|release| {
            let file = release.assets.iter().find(|asset| asset.name.ends_with(installer_suffix()))?;
            Some((parse(&release.tag_name), Update {
                version: release.tag_name.trim_start_matches(TAG_PREFIX).to_string(),
                url: file.browser_download_url.clone(),
            }))
        })
        .max_by_key(|(version, _)| *version)
        .map(|(_, update)| update)
}

/// Installed by the Microsoft Store or the Mac App Store, which update the
/// app by themselves.
fn from_store() -> bool {
    cfg!(feature = "mac-store") || cfg!(target_os = "windows")
        && std::env::current_exe()
            .is_ok_and(|exe| exe.components().any(|part| part.as_os_str().eq_ignore_ascii_case("WindowsApps")))
}

/// Asks GitHub (blocking; run it in the background). Any failure, like
/// being offline, just means no banner.
pub(crate) fn check() -> Option<Update> {
    if from_store() {
        return None;
    }
    let mut response = ureq::get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "Gume-Desktop")
        .call()
        .ok()?;
    let json = response.body_mut().read_to_string().ok()?;
    newest(&json, VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASES: &str = r#"[
        {"tag_name": "ffmpeg-8.1.3-2", "html_url": "https://x/ffmpeg", "draft": false, "assets": []},
        {"tag_name": "desktop-v0.10.0", "html_url": "https://x/0.10.0", "draft": false, "assets": [
            {"name": "Gume-0.10.0-macos-universal.dmg", "browser_download_url": "https://x/a.dmg"},
            {"name": "Gume-0.10.0-windows-x86_64-setup.exe", "browser_download_url": "https://x/a.exe"},
            {"name": "Gume-0.10.0-windows-x86_64.zip", "browser_download_url": "https://x/a.zip"},
            {"name": "Gume-0.10.0-linux-x86_64.tar.gz", "browser_download_url": "https://x/a.tar.gz"}
        ]},
        {"tag_name": "desktop-v0.9.0", "html_url": "https://x/0.9.0", "draft": false, "assets": []},
        {"tag_name": "desktop-v0.11.0", "html_url": "https://x/0.11.0", "draft": true, "assets": []},
        {"tag_name": "desktop-v0.12.0", "html_url": "https://x/0.12.0", "draft": false, "assets": []}
    ]"#;

    #[test]
    fn finds_the_newest_published_release() {
        let update = newest(RELEASES, "0.8.0").unwrap();
        assert_eq!(update.version, "0.10.0", "0.10 beats 0.9; drafts and releases without a file for this system don't count");
        if cfg!(target_os = "macos") {
            assert_eq!(update.url, "https://x/a.dmg");
        } else if cfg!(target_os = "windows") {
            assert_eq!(update.url, "https://x/a.exe");
        } else {
            assert_eq!(update.url, "https://x/a.tar.gz");
        }
    }

    #[test]
    fn nothing_when_up_to_date() {
        assert!(newest(RELEASES, "0.10.0").is_none());
        assert!(newest(RELEASES, "1.0.0").is_none());
        assert!(newest("not json", "0.1.0").is_none());
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(parse("desktop-v0.10.0") > parse("0.9.9"));
        assert_eq!(parse("v1.2.3"), (1, 2, 3));
    }

    /// Asks GitHub for real (network), so only on request.
    #[test]
    #[ignore]
    fn asks_github() {
        let mut response = ureq::get(RELEASES_API)
            .header("User-Agent", "Gume-Desktop")
            .call()
            .unwrap();
        let json = response.body_mut().read_to_string().unwrap();
        let update = newest(&json, "0.1.0").expect("there are newer releases than 0.1.0");
        eprintln!("newest: {} at {}", update.version, update.url);
        assert!(newest(&json, "99.0.0").is_none());
    }
}
