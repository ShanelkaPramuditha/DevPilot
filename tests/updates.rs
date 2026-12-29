//! Finding, choosing and downloading a new version.

use std::io::Read;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use devpilot::core::version::Version;
use devpilot::{http, process, updates, wsl};

const RELEASES: &str = r###"[
  { "tag_name": "v1.6.0", "draft": true, "assets": [] },
  { "tag_name": "nightly", "assets": [] },
  { "tag_name": "v1.6.0-beta.1", "prerelease": true, "body": "", "assets": [] },
  { "tag_name": "v1.5.0", "prerelease": false, "published_at": "2026-10-01T09:30:00Z",
    "html_url": "https://github.com/x/y/releases/tag/v1.5.0",
    "body": "## New features\r\n* Add **updates** by @me in [#7](https://github.com/x/y/pull/7)\r\n\r\n\r\n## Download\r\n| File | For |\r\n",
    "assets": [
      { "name": "DevPilot-1.5.0-win-arm64-setup.exe", "browser_download_url": "https://a", "size": 5 },
      { "name": "DevPilot-1.5.0-win-x64-setup.exe", "browser_download_url": "https://b", "size": 6 },
      { "name": "DevPilot-1.5.0-win-x64-portable.zip", "browser_download_url": "https://c", "size": 7 }
    ] },
  { "tag_name": "v1.4.0", "assets": [] }
]"###;

#[test]
fn the_newest_release_is_offered() {
    for (current, pre_releases, expected) in [
        ("1.4.0", false, Some("1.5.0")),
        ("1.4.0", true, Some("1.6.0-beta.1")),
        ("1.0.0", false, Some("1.5.0")),
        ("1.5.0", false, None),
        ("1.5.0-beta.1", true, Some("1.6.0-beta.1")),
        ("2.0.0", true, None),
    ] {
        let newest =
            updates::newest(updates::parse(RELEASES).unwrap(), &Version::parse(current).unwrap(), pre_releases);
        assert_eq!(newest.map(|release| release.version.to_string()).as_deref(), expected, "from {current}");
    }
    assert!(updates::parse(r#"{"message":"API rate limit exceeded"}"#).is_err());
}

#[test]
fn a_release_is_described() {
    let releases = updates::parse(RELEASES).unwrap();
    let release = releases.iter().find(|release| release.version.to_string() == "1.5.0").unwrap();
    assert_eq!(release.setup("x64").unwrap().name, "DevPilot-1.5.0-win-x64-setup.exe");
    assert_eq!(release.setup("arm64").unwrap().size, 5);
    assert_eq!(release.published.as_deref(), Some("1 Oct 2026"));
    assert_eq!(updates::clean_notes(&release.notes), "New features\n• Add updates by @me in #7");
}

#[test]
fn hashes_are_found_in_both_formats() {
    let (a, b) = ("a".repeat(64), "B".repeat(64));
    let sums = format!("{a}  DevPilot-1.5.0-win-x64-setup.exe\n{b} *DevPilot-1.5.0-win-arm64-setup.exe\n");
    assert_eq!(updates::find_hash(&sums, "DevPilot-1.5.0-win-x64-setup.exe"), Some(a));
    assert_eq!(updates::find_hash(&sums, "DevPilot-1.5.0-win-arm64-setup.exe"), Some(b.to_lowercase()));
    assert_eq!(updates::find_hash(&sums, "DevPilot-1.5.0-win-x64-portable.zip"), None);
}

/// A connection that stays open without sending anything.
struct Stalled;

impl Read for Stalled {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(Duration::from_secs(60));
        Ok(0)
    }
}

#[test]
fn a_download_ends_when_it_is_complete_stalled_or_cancelled() {
    let (mut target, mut received) = (Vec::new(), 0);
    let minute = Duration::from_secs(60);
    let go = AtomicBool::new(false);
    http::copy(&[1u8, 2, 3, 4][..], &mut target, minute, |bytes| received = bytes, &go).unwrap();
    assert_eq!((target.as_slice(), received), (&[1u8, 2, 3, 4][..], 4));

    let error = http::copy(Stalled, Vec::new(), Duration::from_millis(50), |_| {}, &go).unwrap_err();
    assert!(error.contains("stopped responding"));
    let error = http::copy(Stalled, Vec::new(), minute, |_| {}, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(error, process::CANCELLED);
}

#[test]
fn wsl_versions_are_compared_as_numbers() {
    use wsl::version::{installed, parse, text};
    assert_eq!(parse("3.0.3"), Some([3, 0, 3, 0]));
    assert_eq!(parse("v2.6.1"), Some([2, 6, 1, 0]));
    assert_eq!(parse("2.6"), Some([2, 6, 0, 0]));
    for other in ["", "latest", "3", "3.0.3-preview", "1.2.3.4.5"] {
        assert_eq!(parse(other), None, "{other}");
    }
    assert_eq!(installed("WSL version: 3.0.3.0\r\nKernel version: 6.18.20.1\r\n"), Some([3, 0, 3, 0]));
    assert_eq!(installed("WSL 版本： 2.6.1.0\r\n"), Some([2, 6, 1, 0]));
    assert!(parse("2.10.0") > parse("2.9.9"));
    assert_eq!(text([3, 0, 3, 0]), "3.0.3");
}
