//! Semantic versions, such as 1.5.0 or 1.5.0-beta.2.

use std::cmp::Ordering;
use std::fmt;

/// Compared by the Semantic Versioning rules: a pre-release comes before its release, and numbers
/// in it compare as numbers (beta.2 < beta.10). Build metadata after "+" is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    numbers: [u32; 3],
    /// "beta.2"; empty for a release.
    pre_release: String,
}

impl Version {
    /// Reads "1.5.0", "v1.5.0-beta.2" or "1.5.0+abc123".
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (text, build) = text.split_once('+').unwrap_or((text, "0"));
        let (numbers, pre_release) = text.split_once('-').unwrap_or((text, ""));
        let is_label = |label: &str| label.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
        if !is_label(pre_release) || !is_label(build) || (text.contains('-') && pre_release.is_empty()) {
            return None;
        }

        let numbers: Option<Vec<u32>> = numbers.split('.').map(number).collect();
        Some(Self { numbers: numbers?.try_into().ok()?, pre_release: pre_release.into() })
    }

    pub fn is_pre_release(&self) -> bool {
        !self.pre_release.is_empty()
    }
}

/// A number without a sign, which `parse` alone would accept.
fn number(text: &str) -> Option<u32> {
    text.chars().all(|c| c.is_ascii_digit()).then(|| text.parse().ok())?
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        // Numbers come before words.
        let key = |part: &str| match number(part) {
            Some(number) => (0, number, String::new()),
            None => (1, 0, part.to_string()),
        };
        let labels = |version: &Self| version.pre_release.split('.').map(key).collect::<Vec<_>>();
        self.numbers
            .cmp(&other.numbers)
            .then((!self.is_pre_release()).cmp(&!other.is_pre_release()))
            .then_with(|| labels(self).cmp(&labels(other)))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        if self.is_pre_release() { write!(f, "-{}", self.pre_release) } else { Ok(()) }
    }
}
