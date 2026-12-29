//! Editing INI files without losing anything.

use devpilot::core::ini::Ini;

const WSL_CONF: &str = "[boot]\nsystemd=true\n\n# keep me\n[user]\ndefault=shanelka\n";

fn set(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut ini = Ini::parse(text);
    ini.set(section, key, value);
    ini.to_string()
}

#[test]
fn names_are_matched_without_case() {
    let ini = Ini::parse(WSL_CONF);
    assert_eq!(ini.get("BOOT", "Systemd"), Some("true"));
    assert_eq!(ini.get("user", "DEFAULT"), Some("shanelka"));
    assert_eq!(ini.get("network", "hostname"), None);
}

#[test]
fn a_new_key_goes_before_the_comment_of_the_next_section() {
    let text = set(WSL_CONF, "boot", "command", "service docker start");
    assert_eq!(text, "[boot]\nsystemd=true\ncommand=service docker start\n\n# keep me\n[user]\ndefault=shanelka\n");
}

#[test]
fn a_missing_section_is_added() {
    assert_eq!(set("", "wsl2", "memory", "4GB"), "[wsl2]\nmemory=4GB\n");
    assert_eq!(set("[a]\nb=1\n", "wsl2", "memory", "4GB"), "[a]\nb=1\n\n[wsl2]\nmemory=4GB\n");
}

#[test]
fn an_empty_value_removes_the_key_and_a_section_left_empty() {
    assert_eq!(set(WSL_CONF, "user", "default", ""), "[boot]\nsystemd=true\n\n# keep me\n");
}

#[test]
fn quotes_and_comments_are_not_part_of_the_value() {
    for (line, expected) in [
        ("memory=8GB # laptop", "8GB"),
        ("memory=8GB\t# laptop", "8GB"),
        ("memory=\"8GB\" # laptop", "8GB"),
        ("memory= # nothing set", ""),
        ("memory=a#b", "a#b"),
        ("memory=\"a # b\"", "a # b"),
        (r#"memory="C:\\temp\\swap.vhdx""#, r"C:\\temp\\swap.vhdx"),
    ] {
        assert_eq!(Ini::parse(&format!("[wsl2]\n{line}\n")).get("wsl2", "memory"), Some(expected), "{line}");
    }
}

#[test]
fn a_changed_line_keeps_its_quotes_and_comment() {
    for (line, value, expected) in [
        ("memory = \"8GB\"  # laptop", "8GB", "memory = \"8GB\"  # laptop"),
        ("memory=8GB # laptop", "8GB", "memory=8GB # laptop"),
        ("memory=8GB # laptop", "4GB", "memory=4GB # laptop"),
        ("memory=\"8GB\" # laptop", "4GB", "memory=\"4GB\" # laptop"),
    ] {
        assert_eq!(set(&format!("[wsl2]\n{line}\n"), "wsl2", "memory", value), format!("[wsl2]\n{expected}\n"));
    }
}

#[test]
fn a_value_with_its_own_comment_or_quotes_is_stable() {
    for text in ["", "[boot]\ncommand=old # jobs\n", "[boot]\ncommand=\"old\"\n"] {
        for value in ["service cron start # jobs", "sh -c \"service cron start\"", "\"service cron start\""] {
            let once = set(text, "boot", "command", value);
            assert_eq!(once, format!("[boot]\ncommand={value}\n"));
            assert_eq!(set(&once, "boot", "command", value), once);
        }
    }
}
