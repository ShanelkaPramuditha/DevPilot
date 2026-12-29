//! Expected values come from the tests of the earlier C# app, so this one behaves the same.

use std::time::{Duration, UNIX_EPOCH};

use devpilot::core::{format, fuzzy};
use devpilot::wsl::names;

#[test]
fn size_uses_the_largest_fitting_unit() {
    for (bytes, expected) in [
        (None, "—"),
        (Some(0), "—"),
        (Some(512), "512 B"),
        (Some(1536), "2 KB"),
        (Some(5 * 1024 * 1024), "5 MB"),
        (Some(1_610_612_736), "1.5 GB"),
        (Some(2_199_023_255_552), "2.0 TB"),
    ] {
        assert_eq!(format::size(bytes), expected, "{bytes:?}");
    }
}

#[test]
fn duration_shows_the_two_largest_units() {
    for (seconds, expected) in
        [(42, "42 s"), (60, "1 min"), (3 * 3600 + 5 * 60, "3 h 5 min"), (2 * 86400 + 4 * 3600 + 59, "2 d 4 h")]
    {
        assert_eq!(format::duration(Duration::from_secs(seconds)), expected);
    }
}

#[test]
fn an_empty_query_matches_everything() {
    assert_eq!(fuzzy::score("", "Anything"), Some(0));
}

#[test]
fn query_characters_must_appear_in_order() {
    for (query, text) in [
        ("termub", "Open terminal: Ubuntu"),
        ("ot", "Open Terminal"),
        ("wsls", "WSL Settings"),
        ("sshweb", "SSH: web"),
        ("TERMINAL", "open terminal"),
    ] {
        assert!(fuzzy::score(query, text).is_some(), "{query} in {text}");
    }

    for (query, text) in [("ubterm", "Open terminal: Ubuntu"), ("xyz", "Open Terminal"), ("termo", "Open Terminal")] {
        assert_eq!(fuzzy::score(query, text), None, "{query} in {text}");
    }
}

#[test]
fn better_matches_rank_higher() {
    let start = fuzzy::score("set", "Settings: Ubuntu").unwrap();
    let middle = fuzzy::score("set", "Reset view").unwrap();
    let scattered = fuzzy::score("set", "Start Ubuntu-Experimental Terminal").unwrap();
    assert!(start > middle && middle > scattered);

    assert!(fuzzy::score("term", "Open Terminal") > fuzzy::score("term", "Determine"));
    assert!(fuzzy::score("otu", "Open Terminal: Ubuntu") > fuzzy::score("otu", "Docker output"));
}

#[test]
fn only_wsl_names_are_accepted() {
    for name in ["Ubuntu-dev", "my_distro.2", "Ubuntu-24.04"] {
        assert!(names::validate(name).is_ok(), "{name}");
    }
    for name in ["", "  ", "my distro", "ubuntu/dev", "x&calc", "a\"b"] {
        assert!(names::validate(name).is_err(), "{name:?}");
    }
}

#[test]
fn dates_are_in_local_time() {
    let at = |seconds: u64, offset| format::date(UNIX_EPOCH + Duration::from_secs(seconds), offset);
    assert_eq!(at(0, 0), "1 Jan 1970");
    assert_eq!(at(1_709_164_800, 0), "29 Feb 2024");
    assert_eq!(at(1_709_251_200, 0), "1 Mar 2024");
    assert_eq!(at(1_798_761_599, 0), "31 Dec 2026");
    assert_eq!(at(1_798_761_599, 19_800), "1 Jan 2027");
    assert_eq!(at(0, -3600), "31 Dec 1969");
}

#[test]
fn blocks_of_a_map_fill_the_area_and_match_the_sizes() {
    use devpilot::core::treemap::layout;
    let sizes = [600, 600, 400, 300, 200, 200, 100, 1, 0];
    for area in [[10.0, 20.0, 600.0, 400.0], [0.0, 0.0, 90.0, 900.0]] {
        let blocks = layout(&sizes, area);
        let [left, top, width, height] = area;
        assert_eq!(blocks.len(), sizes.len());
        for (index, ([x, y, w, h], size)) in blocks.iter().zip(sizes).enumerate() {
            let expected = width * height * size as f32 / 2401.0;
            assert!((w * h - expected).abs() < 1.0, "block {index}: {} instead of {expected}", w * h);
            assert!(*x >= left - 0.01 && *y >= top - 0.01);
            assert!(x + w <= left + width + 0.01 && y + h <= top + height + 0.01);
            for [x2, y2, w2, h2] in &blocks[..index] {
                let (across, down) = ((x + w).min(x2 + w2) - x.max(*x2), (y + h).min(y2 + h2) - y.max(*y2));
                assert!(across < 0.01 || down < 0.01, "block {index} overlaps another one");
            }
            // The ones to compare are no thin strips.
            assert!(size < 100 || w.max(*h) / w.min(*h) < 4.0, "block {index} is {w} by {h}");
        }
    }
    assert_eq!(layout(&[], [0.0, 0.0, 10.0, 10.0]).len(), 0);
    assert_eq!(layout(&[5, 5], [0.0; 4]), [[0.0; 4]; 2]);
    assert_eq!(layout(&[0, 0], [1.0, 2.0, 10.0, 10.0]), [[1.0, 2.0, 0.0, 0.0]; 2]);
}

#[test]
fn elapsed_counts_like_a_clock() {
    for (seconds, expected) in [(5, "0:05"), (65, "1:05"), (3729, "1:02:09")] {
        assert_eq!(format::elapsed(Duration::from_secs(seconds)), expected);
    }
}
