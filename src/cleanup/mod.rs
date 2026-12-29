//! Caches and old files that can be deleted, in a distribution or in Windows.

pub mod linux;
pub mod windows;

/// Smaller finds are not worth showing.
const WORTH_SHOWING: u64 = 1 << 20;

/// How many things of one kind are listed by name.
pub const LARGEST: usize = 10;

/// About the caches of package managers.
const DOWNLOADS: &str = "Copies of packages from the internet. Your projects are not in here. The next install or build \
                         downloads what it needs again; without the internet, or if a package was taken offline, it fails.";

/// Something that can be cleaned up.
pub struct Kind {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// What the user should know before it is deleted.
    pub about: &'static str,
    /// Chosen from the start: it comes back by itself when it is needed.
    pub safe: bool,
}

/// What was found of one kind.
#[derive(Clone)]
pub struct Found {
    pub kind: &'static Kind,
    pub bytes: u64,
    /// The folders that are emptied.
    pub folders: Vec<String>,
    /// What takes the most space there, the largest first: a path or a name, and its size.
    pub largest: Vec<(String, u64)>,
}

impl Found {
    fn new(kind: &'static Kind) -> Self {
        Self { kind, bytes: 0, folders: Vec::new(), largest: Vec::new() }
    }

    fn sort(&mut self) {
        self.largest.retain(|(_, bytes)| *bytes > 0);
        self.largest.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
        self.largest.truncate(LARGEST);
    }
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
