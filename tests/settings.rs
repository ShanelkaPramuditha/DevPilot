//! The settings forms and files.

mod support;

use devpilot::wsl::settings::{self, Config, Users, normalize_size};
use support::{ok, wsl};

fn shared(text: &str) -> Config {
    Config::new(settings::shared(), text)
}

fn put(config: &mut Config, key: &str, value: &str) {
    let index = config.definitions.iter().position(|d| d.key == key).unwrap();
    config.values[index] = value.into();
}

#[test]
fn sizes_are_written_the_way_wsl_reads_them() {
    for (input, expected) in [
        ("4", "4GB"),
        ("4gb", "4GB"),
        ("4 GB", "4GB"),
        ("512MB", "512MB"),
        ("512m", "512MB"),
        // WSL only reads whole numbers.
        ("1.5GB", "1536MB"),
        ("0.5", "512MB"),
        ("1.5 tb", "1536GB"),
        ("1TB", "1TB"),
        // Without a unit WSL reads bytes, so a large number is not gigabytes.
        ("8589934592", "8589934592"),
        ("1048576", "1048576"),
        // WSL rejects "0GB".
        ("0", "0"),
        ("0GB", "0"),
        ("0 mb", "0"),
        ("0.0", "0"),
    ] {
        assert_eq!(normalize_size(input).as_deref(), Some(expected), "{input}");
    }
    for input in ["", "four", "4 gigs", "-4GB", ".", "1.", "1.2.3", "GB"] {
        assert_eq!(normalize_size(input), None, "{input}");
    }
}

#[test]
fn saving_leaves_untouched_values_alone() {
    let text = "[wsl2]\nmemory=8g # laptop\nswap=not.right\nvmIdleTimeout=never\nunknown=1\n";
    let mut config = shared(text);
    assert!(config.apply().is_empty());
    assert!(!config.changed());

    put(&mut config, "memory", "4");
    assert!(config.apply().is_empty());
    assert!(config.changed());
    assert_eq!(config.text(), text.replace("8g", "4GB"));
}

#[test]
fn wrong_values_are_reported_and_not_saved() {
    let mut config = shared("[wsl2]\nmemory=8GB\n");
    put(&mut config, "memory", "lots");
    put(&mut config, "vmIdleTimeout", "soon");
    let problems = config.apply();
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].starts_with("Memory limit"));
    assert!(!config.changed());
}

#[test]
fn clearing_a_value_restores_the_default() {
    let mut config = shared("[wsl2]\nmemory=8GB\nswap=0\n");
    put(&mut config, "memory", "");
    assert!(config.apply().is_empty());
    assert_eq!(config.text(), "[wsl2]\nswap=0\n");
}

#[test]
fn users_are_offered_once_with_the_current_one_as_default() {
    let (wsl, _) = wsl(|_, _| ok("dev\nroot\nroot\n--- current ---\ndev\n"));
    let users = wsl.users("Ubuntu").unwrap();
    assert_eq!(users, Users { names: vec!["dev".into(), "root".into()], current: Some("dev".into()) });
    let user = settings::for_distro(&users).into_iter().find(|d| d.section == "user").unwrap();
    assert_eq!(user.default, "current: dev");
    assert_eq!(user.choices, ["dev", "root"]);
}

#[test]
fn the_shared_file_is_saved_with_a_backup() {
    let folder = std::env::temp_dir().join(format!("devpilot-settings-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(".wslconfig");
    assert_eq!(settings::read_shared(&path).unwrap(), "");

    std::fs::write(&path, "\u{feff}[wsl2]\r\nmemory=8GB\r\n").unwrap();
    assert_eq!(settings::read_shared(&path).unwrap(), "[wsl2]\r\nmemory=8GB\r\n");
    settings::write_shared(&path, "[wsl2]\nmemory=4GB\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[wsl2]\r\nmemory=4GB\r\n");
    assert!(std::fs::read_to_string(folder.join(".wslconfig.devpilot.bak")).unwrap().contains("8GB"));

    // Text that cannot be read exactly must not be saved over.
    std::fs::write(&path, b"[wsl2]\n# caf\xE9\n").unwrap();
    assert!(settings::read_shared(&path).is_err());
    std::fs::remove_dir_all(folder).unwrap();
}

/// WSL ignores a value with a backslash that is not doubled, and reads quotes and "#" as its own.
#[test]
fn texts_are_written_the_way_wsl_reads_them() {
    for (typed, line) in [
        (r"D:\Temp\swap.vhdx", r"swapFile=D:\\Temp\\swap.vhdx"),
        // As Microsoft's page tells to write it.
        (r"D:\\Temp\\swap.vhdx", r"swapFile=D:\\Temp\\swap.vhdx"),
        (r#""D:\\My Files\\swap.vhdx""#, r"swapFile=D:\\My Files\\swap.vhdx"),
        (r"\\server\share\swap.vhdx", r"swapFile=\\\\server\\share\\swap.vhdx"),
        (r#"sh -c "a # b""#, r#"swapFile="sh -c \"a # b\"""#),
    ] {
        let mut config = shared("");
        put(&mut config, "swapFile", typed);
        assert!(config.apply().is_empty());
        assert_eq!(config.text(), format!("[wsl2]\n{line}\n"));

        // It is shown as it was meant, and saving it again changes nothing.
        let mut again = shared(&config.text());
        let index = again.definitions.iter().position(|d| d.key == "swapFile").unwrap();
        let meant = typed.trim_matches(|c| c == '"' && !typed.starts_with("sh"));
        let meant =
            if typed.starts_with("D:") || typed.starts_with('"') { meant.replace(r"\\", r"\") } else { meant.into() };
        assert_eq!(again.values[index], meant);
        assert!(again.apply().is_empty() && !again.changed(), "{}", again.text());
    }

    // Written by an earlier DevPilot.
    let mut config = shared("[wsl2]\nswapFile=C:\\temp\\swap.vhdx\nmemory=1.5GB\n");
    assert!(config.apply().is_empty());
    assert_eq!(config.text(), "[wsl2]\nswapFile=C:\\\\temp\\\\swap.vhdx\nmemory=1536MB\n");
}

#[test]
fn the_vm_can_be_kept_on() {
    let mut config = shared("");
    put(&mut config, "vmIdleTimeout", "-1");
    assert!(config.apply().is_empty());
    assert_eq!(config.text(), "[wsl2]\nvmIdleTimeout=-1\n");
}
