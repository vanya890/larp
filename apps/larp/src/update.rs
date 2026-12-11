//! Read-only release notifications for an actual launch.
//!
//! The check is deliberately best-effort: offline machines, missing curl,
//! and GitHub errors must never prevent a launch. A successful result is
//! cached under the user's cache directory for six hours.

use std::{
    cmp::Ordering,
    fs,
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::header;

const LATEST_RELEASE_URL: &str = "https://github.com/larpcity/larp/releases/latest";
const RELEASE_TAG_PREFIX: &str = "https://github.com/larpcity/larp/releases/tag/";
const CACHE_TTL_SECS: u64 = 6 * 60 * 60;

/// A small SemVer representation for the release tags used by this project.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<String>,
}

impl Version {
    fn parse(raw: &str) -> Option<Self> {
        let raw = raw.strip_prefix('v').unwrap_or(raw);
        let raw = raw.split_once('+').map_or(raw, |(version, _)| version);
        let (core, prerelease) = raw
            .split_once('-')
            .map_or((raw, None), |(core, prerelease)| (core, Some(prerelease)));

        let mut parts = core.split('.');
        let major = parse_number(parts.next()?)?;
        let minor = parse_number(parts.next()?)?;
        let patch = parse_number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }

        if prerelease.is_some_and(|value| {
            value.is_empty()
                || value.split('.').any(|part| {
                    part.is_empty()
                        || !part
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                        || (part.len() > 1
                            && part.starts_with('0')
                            && part.bytes().all(|byte| byte.is_ascii_digit()))
                })
        }) {
            return None;
        }

        Some(Self {
            major,
            minor,
            patch,
            prerelease: prerelease.map(str::to_owned),
        })
    }
}

fn parse_number(value: &str) -> Option<u64> {
    if value.is_empty() || (value.len() > 1 && value.starts_with('0')) {
        return None;
    }
    value.parse().ok()
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let core =
            (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != Ordering::Equal {
            return core;
        }

        match (&self.prerelease, &other.prerelease) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left), Some(right)) => compare_prerelease(left, right),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(left: &str, right: &str) -> Ordering {
    let mut left = left.split('.');
    let mut right = right.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) => {
                let a_numeric = a.bytes().all(|byte| byte.is_ascii_digit());
                let b_numeric = b.bytes().all(|byte| byte.is_ascii_digit());
                let order = match (a_numeric, b_numeric) {
                    (true, true) => {
                        let a = a.trim_start_matches('0');
                        let b = b.trim_start_matches('0');
                        a.len().cmp(&b.len()).then_with(|| a.cmp(b))
                    }
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => a.cmp(b),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

fn version_from_build_name(build: &str) -> Option<Version> {
    let start = build
        .as_bytes()
        .windows(2)
        .position(|pair| pair[0] == b'v' && pair[1].is_ascii_digit())?;
    let mut version = &build[start..];

    // These suffixes identify release builds, not SemVer prereleases.
    for flavor in ["-amd", "-linux", "-nv", "-nvidia"] {
        if let Some(stripped) = version.strip_suffix(flavor) {
            version = stripped;
            break;
        }
    }

    Version::parse(version)
}

fn tag_from_url(url: &str) -> Option<&str> {
    let tag = url
        .trim()
        .trim_end_matches('/')
        .strip_prefix(RELEASE_TAG_PREFIX)?;
    if tag.is_empty()
        || tag
            .chars()
            .any(|character| matches!(character, '/' | '?' | '#'))
    {
        return None;
    }
    Some(tag)
}

fn fetch_latest_release() -> Option<(String, String)> {
    let sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--connect-timeout",
            "1",
            "--max-time",
            "2",
            "--max-filesize",
            "1048576",
            "--output",
            sink,
            "--write-out",
            "%{url_effective}",
            LATEST_RELEASE_URL,
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let url = String::from_utf8(output.stdout).ok()?;
    let url = url.trim();
    let tag = tag_from_url(url)?.to_owned();
    Version::parse(&tag)?;
    Some((tag, url.to_owned()))
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read_cache(path: &Path, build: &str, now: u64) -> Option<(String, String)> {
    let content = fs::read_to_string(path).ok()?;
    let mut lines = content.lines();
    let checked_at = lines.next()?.parse::<u64>().ok()?;
    if now.saturating_sub(checked_at) > CACHE_TTL_SECS || lines.next()? != build {
        return None;
    }

    let tag = lines.next()?.trim();
    let url = lines.next()?.trim();
    Version::parse(tag)?;
    tag_from_url(url)?;
    Some((tag.to_owned(), url.to_owned()))
}

fn write_cache(path: &Path, build: &str, now: u64, tag: &str, url: &str) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let content = format!("{now}\n{build}\n{tag}\n{url}\n");
    let _ = fs::write(path, content);
}

/// Print a release link when a newer stable build exists. All failures are
/// intentionally ignored so an unavailable network never blocks execution.
pub fn notify_if_available() {
    let build = header::build_name();
    let Some(current) = version_from_build_name(build) else {
        return;
    };
    let Ok(config) = larp_core::Config::load() else {
        return;
    };
    let Ok(cache_dir) = config.cache_subdir("update-check") else {
        return;
    };

    let cache_path = cache_dir.join("latest-release.txt");
    let now = now_unix();
    let (tag, url) = match read_cache(&cache_path, build, now) {
        Some(cached) => cached,
        None => {
            let Some((tag, url)) = fetch_latest_release() else {
                return;
            };
            write_cache(&cache_path, build, now, &tag, &url);
            (tag, url)
        }
    };
    let Some(latest) = Version::parse(&tag) else {
        return;
    };

    if latest > current {
        println!("update available: {tag} (current build {build}); download: {url}");
    }
}

#[cfg(test)]
mod tests {
    use super::{RELEASE_TAG_PREFIX, Version, tag_from_url, version_from_build_name};

    #[test]
    fn release_build_names_parse_without_their_flavor_suffix() {
        assert_eq!(
            version_from_build_name("v1.3.1-amd"),
            Version::parse("1.3.1")
        );
        assert_eq!(
            version_from_build_name("linux-v1.3.1"),
            Version::parse("1.3.1")
        );
        assert_eq!(
            version_from_build_name("nv-v1.1.9"),
            Version::parse("1.1.9")
        );
        assert_eq!(
            version_from_build_name("v1.3.1-rc.3-amd"),
            Version::parse("1.3.1-rc.3")
        );
        assert!(version_from_build_name("dev").is_none());
    }

    #[test]
    fn stable_releases_sort_after_prereleases_and_numeric_identifiers_sort_numerically() {
        let stable = Version::parse("v1.3.1").unwrap();
        let rc_two = Version::parse("v1.3.1-rc.2").unwrap();
        let rc_ten = Version::parse("v1.3.1-rc.10").unwrap();
        let next_patch = Version::parse("v1.3.2").unwrap();

        assert!(stable > rc_ten);
        assert!(rc_ten > rc_two);
        assert!(next_patch > stable);
    }

    #[test]
    fn only_the_official_latest_release_redirect_is_accepted() {
        assert_eq!(
            tag_from_url("https://github.com/larpcity/larp/releases/tag/v1.3.1"),
            Some("v1.3.1")
        );
        assert_eq!(
            tag_from_url(&format!("{RELEASE_TAG_PREFIX}v1.3.1")),
            Some("v1.3.1")
        );
        assert!(tag_from_url("https://github.com/other/repo/releases/tag/v1.3.1").is_none());
        assert!(tag_from_url("https://github.com/larpcity/larp/releases/latest").is_none());
    }
}
