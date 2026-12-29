//! Tools on Windows, through winget (the Windows Package Manager).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use regex_lite::Regex;
use serde_json::Value;

use super::catalog::{TOOLS, Tool};
use super::{Change, Status};
use crate::{platform, process};

const COMMON: [&str; 2] = ["--accept-source-agreements", "--disable-interactivity"];

/// winget.exe; an error that says what to do when it is missing.
pub fn program() -> Result<PathBuf, String> {
    let store = platform::local_data().join(r"Microsoft\WindowsApps\winget.exe");
    if store.exists() { Some(store) } else { platform::find_program("winget.exe") }.ok_or_else(|| {
        "winget (the Windows Package Manager) was not found. Install or update \"App Installer\" from the Microsoft \
         Store."
            .into()
    })
}

/// Reads what is installed, and which newer versions there are.
pub fn status() -> Result<Vec<Status>, String> {
    let winget = program()?;
    let timeout = Some(Duration::from_secs(120));

    // "winget export" lists the installed packages with exact ids and versions as JSON.
    let file = std::env::temp_dir().join(format!("devpilot-winget-{}.json", std::process::id()));
    let path = file.to_string_lossy();
    let exported = process::run(
        &winget,
        &[&["export", "--output", &path, "--include-versions"][..], &COMMON].concat(),
        None,
        timeout,
    );
    let json = std::fs::read(&file).map(|bytes| process::decode(&bytes));
    let _ = std::fs::remove_file(&file);
    // winget reports a failure when one package is not in its catalog, but still writes the file.
    let output = exported?;
    let json =
        json.map_err(|_| format!("winget could not list the installed packages.\n\n{}", output.stdout.trim()))?;

    let upgrades = process::run(&winget, &[&["upgrade", "--include-unknown"][..], &COMMON].concat(), None, timeout)?;
    let upgrades = parse_upgrades(&upgrades.stdout);
    let installed = parse_export(&json);
    Ok(TOOLS.iter().map(|tool| status_of(tool, &installed, &upgrades)).collect())
}

/// The winget arguments for a change. They never lead to a question.
pub fn arguments(status: &Status, change: Change) -> Result<Vec<String>, String> {
    let default = status.tool.windows.map(|(id, _)| id);
    let id = status.package.as_deref().filter(|_| change != Change::Install).or(default);
    let id = id.ok_or_else(|| format!("{} is not offered for Windows.", status.tool.name))?;
    let args: &[&str] = match change {
        Change::Install => {
            &["install", "--id", id, "--exact", "--source", "winget", "--silent", "--accept-package-agreements"]
        }
        // Also when winget does not know which version is installed.
        Change::Update => {
            &["upgrade", "--id", id, "--exact", "--include-unknown", "--silent", "--accept-package-agreements"]
        }
        Change::Uninstall => &["uninstall", "--id", id, "--exact", "--silent"],
    };
    Ok(args.iter().chain(&COMMON).map(|arg| arg.to_string()).collect())
}

/// Package id → version.
type Versions = BTreeMap<String, String>;

/// "Python.Python.3.12" → 3, 12
fn numbers(id: &str) -> Vec<u32> {
    id.split(|c: char| !c.is_ascii_digit()).filter_map(|number| number.parse().ok()).collect()
}

/// The state of one tool. When several packages match, the one DevPilot installs comes first, then
/// the one with the highest number in its name.
pub fn status_of(tool: &'static Tool, installed: &Versions, upgrades: &Versions) -> Status {
    let Some((default, pattern)) = tool.windows else {
        let note = "Not offered for Windows; install it inside a WSL distribution.";
        return Status::unsupported(tool, note.into());
    };

    let pattern = Regex::new(&format!("(?i){pattern}")).expect("the catalog has valid patterns");
    let found = installed
        .iter()
        .filter(|(id, _)| pattern.is_match(id))
        .max_by_key(|(id, _)| (id.eq_ignore_ascii_case(default), numbers(id), id.to_lowercase()));
    let Some((id, version)) = found else {
        return Status::new(tool);
    };

    // winget shortens long ids in its table: "Microsoft.VisualStud…".
    let is_same = |listed: &str| match listed.strip_suffix('…') {
        Some(start) => id.to_lowercase().starts_with(&start.to_lowercase()),
        None => listed.eq_ignore_ascii_case(id),
    };
    Status {
        installed: true,
        version: Some(version.clone()).filter(|version| !version.is_empty()),
        update: upgrades.iter().find(|(listed, _)| is_same(listed)).map(|(_, version)| version.clone()),
        package: Some(id.clone()),
        ..Status::new(tool)
    }
}

/// Reads the file of "winget export --include-versions".
pub fn parse_export(json: &str) -> Versions {
    let root: Value = serde_json::from_str(json).unwrap_or_default();
    let list = |value: &Value, name: &str| value[name].as_array().cloned().unwrap_or_default();
    list(&root, "Sources")
        .iter()
        .flat_map(|source| list(source, "Packages"))
        .filter_map(|package| {
            let id = package["PackageIdentifier"].as_str()?;
            Some((id.to_string(), package["Version"].as_str().unwrap_or_default().to_string()))
        })
        .collect()
}

/// The characters of a line by their place on the screen. winget aligns its columns that way, and
/// Chinese, Japanese and Korean characters and emoji take two places: the second one is `None`.
fn cells(line: &str) -> Vec<Option<char>> {
    let is_wide = |c: char| {
        matches!(u32::from(c), 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD)
    };
    line.chars().flat_map(|c| [Some(Some(c)), is_wide(c).then_some(None)]).flatten().collect()
}

/// Reads the table of "winget upgrade". Columns are found from the English header; when winget
/// translated it, rows are recognised by their shape.
pub fn parse_upgrades(output: &str) -> Versions {
    // Progress is drawn on the line of the header.
    let mut lines = output.lines().map(|line| line.rsplit('\r').next().unwrap_or(line));
    let english = Regex::new(r"^\S.*?\s+(Id)\s+(Version)\s+(Available)(?:\s+(Source))?\s*$").expect("valid");
    let mut columns = None;
    for line in lines.by_ref() {
        if line.starts_with("---") {
            break;
        }
        if let Some(header) = english.captures(line) {
            let start = |group| header.get(group).map(|found| cells(&line[..found.start()]).len());
            columns = Some((start(1), start(2), start(3), start(4)));
        }
    }

    let mut upgrades = Versions::new();
    if let Some((Some(id), Some(version), Some(available), source)) = columns {
        for line in lines {
            let line = cells(line);
            // The table ends at the first line that is too short, such as "9 upgrades available."
            if line.len() <= available {
                break;
            }
            let column = |from: usize, to: usize| {
                let text: String = line[from..to].iter().flatten().collect();
                text.trim().to_string()
            };
            let end = source.unwrap_or(line.len()).min(line.len());
            let (id, available) = (column(id, version), column(available, end));
            if !id.is_empty() && !available.is_empty() {
                upgrades.insert(id, available);
            }
        }
        return upgrades;
    }

    // "Name  Publisher.Package  1.0  1.1  winget": the last columns have no spaces, except for a "< "
    // before a version. The id has a dot and the version a digit, unlike other text.
    let row = Regex::new(r"\s([^\s.]+\.\S+)\s+(?:[<>]\s+)?\S+\s+(\S*\d\S*)(?:\s+[a-z]\S*)?\s*$").expect("valid");
    for line in lines {
        if let Some(found) = row.captures(line) {
            upgrades.insert(found[1].into(), found[2].into());
        }
    }
    upgrades
}
