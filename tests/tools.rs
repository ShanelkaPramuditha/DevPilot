//! Developer tools on Windows and in distributions.

mod support;

use std::collections::BTreeMap;
use std::sync::Mutex;

use devpilot::process;
use devpilot::tools::catalog::{TOOLS, Tool};
use devpilot::tools::{Change, Status, find_version, linux, winget};
use support::{ok, wsl};

fn tool(id: &str) -> &'static Tool {
    TOOLS.iter().find(|tool| tool.id == id).unwrap()
}

fn row<'a>(rows: &'a [Status], id: &str) -> &'a Status {
    rows.iter().find(|row| row.tool.id == id).unwrap()
}

fn versions(all: &[(&str, &str)]) -> BTreeMap<String, String> {
    all.iter().map(|(id, version)| (id.to_string(), version.to_string())).collect()
}

fn split(text: &str) -> Vec<String> {
    let lines = Mutex::new(Vec::new());
    process::split_lines(text.as_bytes(), &|line| lines.lock().unwrap().push(line));
    lines.into_inner().unwrap()
}

#[test]
fn a_progress_line_is_reported_once() {
    assert_eq!(split("one\r\n 10%\r 50%\r100%\r\n\n  two  \nlast"), ["one", "100%", "  two", "last"]);
    assert_eq!(split("a\0b\0\n\0"), ["ab"]);
}

#[cfg(unix)]
#[test]
fn a_running_program_can_be_cancelled() {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let start = std::time::Instant::now();
    let result = process::stream(
        "sh".as_ref(),
        &["-c", "echo started; exec sleep 30"],
        None,
        &|line| {
            assert_eq!(line, "started");
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        },
        &cancel,
    );
    assert_eq!(result.unwrap_err(), process::CANCELLED);
    assert!(start.elapsed().as_secs() < 10);
}

#[test]
fn versions_are_found_in_what_tools_print() {
    for (text, expected) in [
        ("git version 2.53.0", Some("2.53.0")),
        ("go version go1.24.1 linux/amd64", Some("1.24.1")),
        ("openjdk version \"21.0.8\" 2025-07-15", Some("21.0.8")),
        ("v22.17.0", Some("22.17.0")),
        ("Docker version 28.1.1, build 4eba377", Some("28.1.1")),
        ("command not found", None),
    ] {
        assert_eq!(find_version(text), expected);
    }
}

#[test]
fn a_distribution_reports_its_tools() {
    let (wsl, _) = wsl(|args, _| {
        if args.contains(&"root") {
            ok("pm|apt-get\nos|Ubuntu 26.04.1 LTS\nsystemd|yes\n\
                tool|git|/usr/bin/git|git version 2.53.0\n\
                tool|docker|/mnt/wsl/docker-desktop/cli-tools/usr/bin/docker|Docker version 28.1.1, build 4eba377\n")
        } else {
            ok("dev\n")
        }
    });
    let (info, rows) = linux::status(&wsl, "Ubuntu").unwrap();
    assert_eq!((info.manager.as_str(), info.os.as_str()), ("apt-get", "Ubuntu 26.04.1 LTS"));
    assert!(info.systemd);
    assert_eq!(info.user, "dev");

    let git = row(&rows, "git");
    assert!(git.installed && git.can(Change::Update) && git.can(Change::Uninstall) && !git.can(Change::Install));
    assert_eq!(git.version.as_deref(), Some("2.53.0"));
    assert!(row(&rows, "node").can(Change::Install));

    // Docker linked in by Docker Desktop is shown, but left to Docker Desktop.
    let docker = row(&rows, "docker");
    assert!(docker.installed && docker.elsewhere.is_some() && !docker.can(Change::Uninstall));

    let vscode = row(&rows, "vscode");
    assert!(!vscode.supported && vscode.note.as_ref().unwrap().contains("Windows"));
}

#[test]
fn tools_without_a_package_are_unavailable() {
    let (_, rows) = linux::parse_status("pm|zypper\nos|openSUSE Tumbleweed\nsystemd|no\n", "dev");
    assert!(row(&rows, "dotnet").note.as_ref().unwrap().contains("zypper"));
    assert!(row(&rows, "git").supported);

    let (_, rows) = linux::parse_status("pm|none\nos|Alpine Linux\n", "root");
    assert!(rows.iter().all(|row| !row.supported));
}

#[test]
fn scripts_run_unattended() {
    let script = linux::change_script(tool("docker"), Change::Install, "apt-get").unwrap();
    assert!(script.starts_with(
        "set -e\nexport DEBIAN_FRONTEND=noninteractive\napt-get update\napt-get install -y docker.io\n\
         apt-get install -y docker-compose-v2 || echo"
    ));
    assert!(script.contains("usermod -aG docker \"$1\""));
    assert!(script.ends_with("systemctl enable --now docker; fi\necho \"Done.\"\n"));

    for (manager, change, expected) in [
        ("dnf", Change::Install, "dnf install -y git\n"),
        ("pacman", Change::Install, "pacman -Syu --noconfirm --needed git\n"),
        ("pacman", Change::Update, "pacman -Syu --noconfirm --needed git\n"),
        ("zypper", Change::Update, "zypper --non-interactive update git\n"),
        ("apt-get", Change::Update, "apt-get install -y --only-upgrade git\n"),
        ("apt-get", Change::Uninstall, "noninteractive\napt-get remove -y git\n"),
    ] {
        let script = linux::change_script(tool("git"), change, manager).unwrap();
        assert!(script.contains(expected), "{script}");
    }
    assert!(linux::change_script(tool("dotnet"), Change::Install, "zypper").is_err());
    assert!(linux::change_script(tool("vscode"), Change::Install, "apt-get").is_err());
}

/// The status script is real shell: run it here.
#[cfg(unix)]
#[test]
fn the_status_script_works() {
    let output = process::run("sh".as_ref(), &["-s"], Some(&linux::status_script()), None).unwrap();
    assert!(output.succeeded(), "{}", output.stderr);
    assert!(output.stdout.contains("\nsystemd|"), "{}", output.stdout);
    let (_, rows) = linux::parse_status(&output.stdout, "root");
    assert_eq!(rows.len(), TOOLS.len());
}

#[test]
fn winget_export_lists_ids_and_versions() {
    let json = r#"{ "Sources": [ { "Packages": [
        { "PackageIdentifier": "Git.Git", "Version": "2.54.0" },
        { "PackageIdentifier": "Some.App" } ], "SourceDetails": { "Name": "winget" } } ] }"#;
    assert_eq!(winget::parse_export(json), versions(&[("Git.Git", "2.54.0"), ("Some.App", "")]));
    assert!(winget::parse_export("{}").is_empty());
}

#[test]
fn winget_upgrades_are_read_by_column() {
    let table =
        "   - \r     \rName                 Id                    Version             Available           Source
--------------------------------------------------------------------------------------------------
Git                  Git.Git               2.54.0              2.55.0.5            winget
Microsoft Teams      Microsoft.Teams       26058.713.4529.5861 26198.304.4946.9672 winget
Visual Studio Code   Microsoft.VisualStud… 1.142.0             1.143.0             winget
3 upgrades available.
";
    let expected =
        [("Git.Git", "2.55.0.5"), ("Microsoft.Teams", "26198.304.4946.9672"), ("Microsoft.VisualStud…", "1.143.0")];
    assert_eq!(winget::parse_upgrades(table), versions(&expected));
    assert!(winget::parse_upgrades("No installed package found matching input criteria.").is_empty());
}

#[test]
fn a_translated_winget_table_is_read_too() {
    for (header, footer) in [
        ("Name                ID                    Version    Verfügbar  Quelle", "2 Aktualisierungen verfügbar."),
        ("名前                ID                    バージョン 利用可能   ソース", "2 アップグレードを利用できます。"),
    ] {
        let table = format!(
            "{header}\n---------------------------------------------\n\
             Git                 Git.Git               2.54.0     2.55.0.5   winget\n\
             Python 3.12 (x64)   Python.Python.3.12    < 3.12.3   3.12.10    winget\n{footer}\n\
             1 Paket(e) haben Versionsnummern, die nicht ermittelt werden können. Verwenden Sie --include-unknown."
        );
        let expected = versions(&[("Git.Git", "2.55.0.5"), ("Python.Python.3.12", "3.12.10")]);
        assert_eq!(winget::parse_upgrades(&table), expected);
    }
}

#[test]
fn other_editions_of_a_tool_are_recognised() {
    let installed = versions(&[("Python.Python.3.12", "3.12.3"), ("Python.Launcher", "3.13")]);
    let status = winget::status_of(tool("python"), &installed, &versions(&[("Python.Python.3.12", "3.12.10")]));
    assert_eq!(status.package.as_deref(), Some("Python.Python.3.12"));
    assert_eq!(status.update.as_deref(), Some("3.12.10"));
    assert_eq!(status.text(), "Update available");
    assert_eq!(winget::arguments(&status, Change::Update).unwrap()[..3], ["upgrade", "--id", "Python.Python.3.12"]);
    assert!(winget::arguments(&status, Change::Update).unwrap().contains(&"--include-unknown".to_string()));

    let installed = versions(&[("Microsoft.VisualStudioCode", "1.142.0")]);
    let status = winget::status_of(tool("vscode"), &installed, &versions(&[("Microsoft.VisualStud…", "1.143.0")]));
    assert_eq!(status.update.as_deref(), Some("1.143.0"));

    // An upgrade for the .NET 9 SDK is not one for the .NET 10 SDK.
    let installed = versions(&[("Microsoft.DotNet.SDK.10", "10.0.402")]);
    let status = winget::status_of(tool("dotnet"), &installed, &versions(&[("Microsoft.DotNet.SDK.9", "9.0.500")]));
    assert_eq!((status.text(), status.update), ("Installed", None));

    assert!(!winget::status_of(tool("build"), &versions(&[]), &versions(&[])).supported);
}

#[test]
fn winget_never_asks_and_matches_exactly() {
    let status = winget::status_of(tool("git"), &versions(&[]), &versions(&[]));
    let args = winget::arguments(&status, Change::Install).unwrap();
    assert_eq!(args[..4], ["install", "--id", "Git.Git", "--exact"]);
    for arg in ["--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"] {
        assert!(args.iter().any(|a| a == arg), "{arg}");
    }
}

#[test]
fn docker_is_removed_also_without_its_optional_packages() {
    let script = linux::change_script(tool("docker"), Change::Uninstall, "apt-get").unwrap();
    assert!(script.contains("apt-get remove -y docker-compose-v2 || echo"), "{script}");
    assert!(script.contains("\napt-get remove -y docker.io\n"), "{script}");
}

/// winget lines its columns up by width on screen, where these characters take two places.
#[test]
fn a_program_with_a_wide_name_does_not_end_the_table() {
    let table = "Name        Id              Version Available Source
----------------------------------------------------
微信输入法  Tencent.WeType  1.0     1.1       winget
Git         Git.Git         2.54.0  2.55.0    winget
2 upgrades available.
";
    assert_eq!(winget::parse_upgrades(table), versions(&[("Git.Git", "2.55.0"), ("Tencent.WeType", "1.1")]));
}

#[test]
fn the_newest_edition_is_shown() {
    let installed = versions(&[("Python.Python.3.9", "3.9.1"), ("Python.Python.3.12", "3.12.1")]);
    let status = winget::status_of(tool("python"), &installed, &versions(&[]));
    assert_eq!(status.package.as_deref(), Some("Python.Python.3.12"));
}

/// Docker Desktop puts a "docker" for Windows in PATH, which only explains how to turn on its WSL integration.
#[cfg(unix)]
#[test]
fn a_program_of_windows_is_not_installed_in_the_distribution() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("devpilot-path-{}", std::process::id()));
    let folder = root.join("Program Files/Docker/Docker/resources/bin");
    std::fs::create_dir_all(&folder).unwrap();
    // A name no real program has, because this PC can have docker.
    let program = folder.join("docker-of-windows");
    std::fs::write(&program, "#!/bin/sh\necho 'could not be found in this WSL 2 distro. 2.0'\n").unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
    let script = linux::status_script().replace("check docker docker ", "check docker docker-of-windows ");
    let script = format!("PATH=\"$PATH:{}\"\n{script}", folder.display());
    let output = process::run("sh".as_ref(), &["-s"], Some(&script), None).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    assert!(!output.stdout.contains("tool|docker|"), "{}", output.stdout);
}

#[test]
fn a_doubled_carriage_return_does_not_lose_the_line() {
    assert_eq!(split("first\r\r\nsecond\r\n"), ["first", "second"]);
}
