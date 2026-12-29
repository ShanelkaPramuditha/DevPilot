//! The version of WSL itself, and whether a newer one is out.

use std::time::Duration;

use serde_json::Value;

use super::{Wsl, check};
use crate::http;

/// What "wsl --update" installs.
const LATEST: &str = "https://api.github.com/repos/microsoft/WSL/releases/latest";

/// Four numbers, so 3.0.3 and 3.0.3.0 are the same.
pub type WslVersion = [u32; 4];

/// Reads "2.6.1", "v2.6.1" or "3.0.3.0".
pub fn parse(text: &str) -> Option<WslVersion> {
    let text = text.trim();
    let parts: Vec<&str> = text.strip_prefix(['v', 'V']).unwrap_or(text).split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return None;
    }
    let mut version = [0; 4];
    for (number, part) in version.iter_mut().zip(parts) {
        *number = part.chars().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())??;
    }
    Some(version)
}

/// The version without a last zero.
pub fn text([major, minor, build, revision]: WslVersion) -> String {
    let short = format!("{major}.{minor}.{build}");
    if revision == 0 { short } else { format!("{short}.{revision}") }
}

/// The first line of "wsl --version" is that of WSL. Its words are translated.
pub fn installed(details: &str) -> Option<WslVersion> {
    parse(details.lines().find(|line| !line.trim().is_empty())?.rsplit([' ', ':', '：']).next()?)
}

/// The newest version on GitHub.
pub fn latest() -> Option<WslVersion> {
    let release: Value = serde_json::from_str(&http::text(LATEST).ok()?).ok()?;
    parse(release["tag_name"].as_str()?)
}

impl Wsl {
    /// What "wsl --version" says; the older WSL that is part of Windows does not know it.
    pub fn version_details(&self) -> Result<String, String> {
        check(self.runner.run(&["--version"], None, Some(Duration::from_secs(15)))?)
    }
}
