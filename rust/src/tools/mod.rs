//! Developer tools: what is installed on Windows or in a distribution, and how to change that.

pub mod catalog;
pub mod linux;
pub mod winget;

use catalog::Tool;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Install,
    Update,
    Uninstall,
}

/// A tool and its state on one target.
#[derive(Clone, Debug)]
pub struct Status {
    pub tool: &'static Tool,
    /// It can be installed on this target.
    pub supported: bool,
    pub installed: bool,
    pub version: Option<String>,
    /// A newer version, when the package manager reports one.
    pub update: Option<String>,
    /// The installed winget id, which can differ from the default (Python.Python.3.12).
    pub package: Option<String>,
    /// Installed by something else, so shown but not managed.
    pub elsewhere: Option<&'static str>,
    /// Why it cannot be installed here, or a hint.
    pub note: Option<String>,
}

impl Status {
    fn new(tool: &'static Tool) -> Self {
        Self {
            tool,
            supported: true,
            installed: false,
            version: None,
            update: None,
            package: None,
            elsewhere: None,
            note: None,
        }
    }

    fn unsupported(tool: &'static Tool, note: String) -> Self {
        Self { supported: false, note: Some(note), ..Self::new(tool) }
    }

    pub fn text(&self) -> &'static str {
        match self {
            Self { supported: false, .. } => "Not available here",
            Self { elsewhere: Some(_), .. } => "Installed",
            Self { update: Some(_), .. } => "Update available",
            Self { installed: true, .. } => "Installed",
            _ => "Not installed",
        }
    }

    /// Whether a change makes sense. Distributions do not report newer versions, so an update can
    /// always be tried.
    pub fn can(&self, change: Change) -> bool {
        self.supported && self.elsewhere.is_none() && self.installed != (change == Change::Install)
    }
}

/// The version in a text: "git version 2.53.0" → "2.53.0".
pub fn find_version(text: &str) -> Option<&str> {
    text.split(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|part| part.trim_matches('.'))
        .find(|part| part.contains('.') && !part.contains(".."))
}
