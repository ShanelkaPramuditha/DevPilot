//! Caches and old files that can be deleted, in a distribution or in Windows.

pub mod linux;
pub mod windows;

/// Smaller finds are not worth showing.
const WORTH_SHOWING: u64 = 1 << 20;

/// Something that can be cleaned up.
pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// Chosen from the start: it comes back by itself when it is needed.
    pub safe: bool,
}

/// What was found of one kind.
#[derive(Clone)]
pub struct Found {
    pub kind: &'static Kind,
    pub bytes: u64,
}

/// What a cleanup did.
#[derive(Debug, Default, PartialEq)]
pub struct Cleaned {
    pub freed: u64,
    /// How many files are in use and were left alone.
    pub skipped: u32,
    /// What went wrong, for the user to read.
    pub problems: Vec<String>,
}
