//! Finds a newer DevPilot on GitHub, downloads its setup and checks it before it runs.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::core::format;
use crate::core::version::Version;
use crate::http;
use crate::platform::{self, InstallKind};

/// "owner/name" of the repository releases come from. The release build sets it; other builds do
/// not look for updates.
pub const REPOSITORY: Option<&str> = option_env!("DEVPILOT_REPOSITORY");

/// The architecture of this program, which an update keeps.
pub const ARCHITECTURE: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };

const SUMS: &str = "SHA256SUMS.txt";

/// The version of this program: that of the release tag it was built from.
pub fn current() -> Version {
    Version::parse(option_env!("DEVPILOT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))).expect("a valid version")
}

pub fn releases_page() -> Option<String> {
    REPOSITORY.map(|repository| format!("https://github.com/{repository}/releases"))
}

/// A published release.
#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    pub pre_release: bool,
    /// In Markdown.
    pub notes: String,
    pub page: String,
    /// "1 Oct 2026"
    pub published: Option<String>,
    pub files: Vec<File>,
}

#[derive(Clone, Debug)]
pub struct File {
    pub name: String,
    pub url: String,
    pub size: u64,
}

impl Release {
    /// The setup for an architecture, such as DevPilot-1.5.0-win-x64-setup.exe.
    pub fn setup(&self, architecture: &str) -> Option<&File> {
        let end = format!("-win-{architecture}-setup.exe");
        self.files.iter().find(|file| file.name.to_lowercase().ends_with(&end))
    }
}

/// Asks GitHub for a newer version. Pre-releases count when asked for, or when one is running.
pub fn check(pre_releases: bool) -> Result<Option<Release>, String> {
    let repository = REPOSITORY.ok_or("This build does not know where its releases are published.")?;
    let releases = http::text(&format!("https://api.github.com/repos/{repository}/releases?per_page=30"))?;
    let current = current();
    Ok(newest(parse(&releases)?, &current, pre_releases || current.is_pre_release()))
}

/// The newest release above `current`.
pub fn newest(releases: Vec<Release>, current: &Version, pre_releases: bool) -> Option<Release> {
    let offered = |release: &Release| release.version > *current && (pre_releases || !release.pre_release);
    releases.into_iter().filter(offered).max_by(|a, b| a.version.cmp(&b.version))
}

/// Reads GitHub's list of releases. Drafts and tags that are not versions are skipped.
pub fn parse(json: &str) -> Result<Vec<Release>, String> {
    let list: Vec<Value> =
        serde_json::from_str(json).map_err(|error| format!("GitHub's answer is unclear: {error}"))?;
    let release = |item: &Value| {
        let text = |name: &str| item[name].as_str().unwrap_or_default().to_string();
        let version = Version::parse(&text("tag_name")).filter(|_| item["draft"] != Value::Bool(true))?;
        let files = item["assets"].as_array().into_iter().flatten().map(|file| File {
            name: file["name"].as_str().unwrap_or_default().into(),
            url: file["browser_download_url"].as_str().unwrap_or_default().into(),
            size: file["size"].as_u64().unwrap_or(0),
        });
        Some(Release {
            pre_release: item["prerelease"] == Value::Bool(true) || version.is_pre_release(),
            version,
            notes: text("body"),
            page: text("html_url"),
            published: format::iso_date(&text("published_at")),
            files: files.collect(),
        })
    };
    Ok(list.iter().filter_map(release).collect())
}

/// The hash of a file in SHA256SUMS.txt: "<hash>  <name>" or "<hash> *<name>" on each line.
pub fn find_hash(sums: &str, file: &str) -> Option<String> {
    let entry = |line: &str| {
        let (hash, name) = line.trim().split_once(char::is_whitespace)?;
        let name = name.trim_start();
        let is_hash = hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit());
        (is_hash && name.strip_prefix('*').unwrap_or(name).eq_ignore_ascii_case(file)).then(|| hash.to_lowercase())
    };
    sums.lines().find_map(entry)
}

fn download_folder() -> PathBuf {
    std::env::temp_dir().join("DevPilot-update")
}

/// Deletes the setups of earlier updates. One that still runs stays until the next time.
pub fn clean_up() {
    for file in std::fs::read_dir(download_folder()).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().ends_with("-setup.exe") {
            // It only frees disk space.
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Downloads the setup of a release and checks it against the published hash.
pub fn download(release: &Release, on_progress: impl FnMut(u64), cancel: &AtomicBool) -> Result<PathBuf, String> {
    let setup = release.setup(ARCHITECTURE).ok_or_else(|| format!("This release has no {ARCHITECTURE} installer."))?;
    let sums = release.files.iter().find(|file| file.name.eq_ignore_ascii_case(SUMS));
    let sums = sums.ok_or("This release has no SHA256SUMS.txt, so the download cannot be verified.")?;
    let expected = find_hash(&http::text(&sums.url)?, &setup.name)
        .ok_or_else(|| format!("{SUMS} has no entry for {}.", setup.name))?;

    clean_up();
    std::fs::create_dir_all(download_folder()).map_err(|error| error.to_string())?;
    let path = download_folder().join(&setup.name);
    http::file(&setup.url, &path, on_progress, cancel)?;

    let hash = || {
        let (mut file, mut hasher) = (std::fs::File::open(&path)?, Sha256::new());
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match file.read(&mut buffer)? {
                0 => break,
                count => hasher.update(&buffer[..count]),
            }
        }
        std::io::Result::Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<String>())
    };
    if hash().map_err(|error| error.to_string())? != expected {
        let _ = std::fs::remove_file(&path);
        return Err(
            "The downloaded installer does not match its published checksum and was deleted. Please try again.".into(),
        );
    }
    Ok(path)
}

/// Runs a checked setup. It shows its progress, and starts DevPilot again when it is done.
pub fn install(setup: &Path, kind: InstallKind) -> Result<(), String> {
    let scope = if kind == InstallKind::AllUsers { "/ALLUSERS" } else { "/CURRENTUSER" };
    platform::start_setup(setup, &format!("/SILENT /SUPPRESSMSGBOXES /NORESTART /LAUNCH {scope}"))
}

/// Release notes without their Markdown and the download table, which the app has no use for.
pub fn clean_notes(markdown: &str) -> String {
    let link = regex_lite::Regex::new(r"\[([^\]]+)\]\([^)]+\)").expect("a valid pattern");
    let mut lines: Vec<String> = Vec::new();
    let mut in_downloads = false;
    for line in markdown.lines() {
        if line.starts_with("## ") {
            in_downloads = line.trim_end() == "## Download";
        }
        if in_downloads {
            continue;
        }

        let line = link.replace_all(line, "$1").replace("**", "").replace('`', "");
        let bullet = line.trim_start().strip_prefix(['*', '-']).filter(|rest| rest.starts_with(' '));
        let line = match bullet {
            Some(text) => format!("•{text}"),
            None if line.starts_with('#') => line.trim_start_matches('#').trim_start().into(),
            None => line,
        };
        // Two empty lines say no more than one.
        if !line.trim().is_empty() || lines.last().is_some_and(|last| !last.trim().is_empty()) {
            lines.push(line);
        }
    }
    lines.join("\n").trim().into()
}
