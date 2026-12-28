//! Version numbers of releases.

use devpilot::core::version::Version;

fn version(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|| panic!("{text} is a version"))
}

#[test]
fn versions_are_read_and_written() {
    for (text, expected) in [
        ("1.5.0", "1.5.0"),
        ("v1.5.0", "1.5.0"),
        ("1.5.0-beta.2", "1.5.0-beta.2"),
        ("1.5.0+abc123", "1.5.0"),
        ("v10.20.30-rc.1+build.5", "10.20.30-rc.1"),
    ] {
        assert_eq!(version(text).to_string(), expected);
    }
    for text in ["", "1.5", "1.5.0.1", "release-1.5.0", "1.5.0-", "1.+5.0", "1..0"] {
        assert_eq!(Version::parse(text), None, "{text}");
    }
}

#[test]
fn versions_follow_the_semantic_versioning_order() {
    for (older, newer) in [
        ("1.0.0", "2.0.0"),
        ("1.4.9", "1.5.0"),
        ("1.5.0", "1.5.1"),
        ("1.5.0-alpha.1", "1.5.0-beta.1"),
        ("1.5.0-beta.2", "1.5.0-beta.10"),
        ("1.5.0-beta.10", "1.5.0-rc.1"),
        ("1.5.0-rc.1", "1.5.0"),
        ("1.5.0-1", "1.5.0-alpha"),
        ("1.5.0-beta", "1.5.0-beta.1"),
    ] {
        assert!(version(older) < version(newer), "{older} is older than {newer}");
    }
}
