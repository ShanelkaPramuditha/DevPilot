//! Cleaning up the user's own caches and old files in Windows, without administrator rights.

use std::fs::{self, DirEntry};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use super::{Cleaned, Found, Kind, WORTH_SHOWING};
use crate::explore::is_within;
use crate::platform;

/// Younger temporary files may still be needed, for example by a setup that waits for a restart.
const OLD: Duration = Duration::from_secs(24 * 3600);

const TEMPORARY: &str = "temporary";
const RECYCLE_BIN: &str = "recycle-bin";

static KINDS: &[Kind] = &[
    Kind { id: TEMPORARY, title: "Temporary files", detail: "Older than a day", safe: true },
    Kind { id: "crashes", title: "Crash dumps", detail: "Left by programs that crashed", safe: true },
    Kind { id: "npm", title: "npm cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "yarn", title: "Yarn cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "pip", title: "pip cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "uv", title: "uv cache", detail: "Downloaded again if needed", safe: true },
    Kind { id: "cargo", title: "Cargo packages", detail: "Downloaded again if needed", safe: true },
    Kind { id: "go-build", title: "Go build cache", detail: "The next builds take longer", safe: true },
    Kind { id: "go-modules", title: "Go modules", detail: "Downloaded again if needed", safe: true },
    Kind { id: "gradle", title: "Gradle caches", detail: "Downloaded again if needed", safe: true },
    Kind { id: "nuget", title: "NuGet packages", detail: "Downloaded again if needed", safe: true },
    Kind {
        id: "huggingface",
        title: "Hugging Face models",
        detail: "Large downloads that programs may still use",
        safe: false,
    },
    Kind { id: RECYCLE_BIN, title: "Recycle Bin", detail: "Files you deleted, on all drives", safe: false },
];

/// The folders of the user that hold caches.
pub struct Folders {
    /// %LocalAppData%
    pub local: PathBuf,
    /// %UserProfile%
    pub home: PathBuf,
    pub temporary: PathBuf,
}

impl Folders {
    /// Those of the user who is signed in.
    pub fn of_user() -> Self {
        let home = std::env::home_dir().unwrap_or_default();
        Self { local: platform::local_data(), home, temporary: std::env::temp_dir() }
    }

    /// Whether the folder for temporary files is one. Windows uses the folder of the user when it is not
    /// set, and it can be set to anything.
    pub fn has_temporary_files(&self) -> bool {
        let is_named_so = |part: Component| {
            let part = part.as_os_str().to_string_lossy().to_lowercase();
            part.contains("temp") || part.contains("tmp")
        };
        self.temporary.components().any(is_named_so) && !is_within(&self.home, &self.temporary)
    }

    fn of(&self, kind: &str) -> Vec<PathBuf> {
        let (local, home) = (&self.local, &self.home);
        let all = match kind {
            TEMPORARY if self.has_temporary_files() => vec![self.temporary.clone()],
            "crashes" => vec![local.join("CrashDumps")],
            "npm" => vec![local.join("npm-cache").join("_cacache")],
            "yarn" => vec![local.join("Yarn").join("Cache")],
            "pip" => vec![local.join("pip").join("cache")],
            "uv" => vec![local.join("uv").join("cache")],
            "cargo" => ["cache", "src"].map(|part| home.join(".cargo").join("registry").join(part)).into(),
            "go-build" => vec![local.join("go-build")],
            "go-modules" => vec![home.join("go").join("pkg").join("mod")],
            "gradle" => vec![home.join(".gradle").join("caches")],
            "nuget" => vec![home.join(".nuget").join("packages"), local.join("NuGet").join("v3-cache")],
            // The login is stored next to these.
            "huggingface" => {
                ["hub", "xet", "datasets"].map(|part| home.join(".cache").join("huggingface").join(part)).into()
            }
            _ => Vec::new(),
        };
        // A variable that is not set would otherwise lead to the current folder. A link may lead to
        // files that are no cache.
        let is_folder = |path: &PathBuf| fs::symlink_metadata(path).is_ok_and(|found| found.is_dir());
        all.into_iter().filter(|path| path.is_absolute() && is_folder(path)).collect()
    }
}

/// Finds what can be cleaned up, the largest first.
pub fn find(folders: &Folders) -> Vec<Found> {
    let mut found: Vec<Found> = thread::scope(|scope| {
        let measure = |kind: &'static Kind| {
            scope.spawn(move || {
                let bytes = match kind.id {
                    RECYCLE_BIN => platform::recycle_bin_size().unwrap_or(0),
                    id => folders.of(id).iter().map(|folder| measure(folder, oldest(id))).sum(),
                };
                Found { kind, bytes }
            })
        };
        let tasks: Vec<_> = KINDS.iter().map(measure).collect();
        tasks.into_iter().filter_map(|task| task.join().ok()).collect()
    });
    found.retain(|found| found.bytes >= WORTH_SHOWING);
    found.sort_by_key(|found| std::cmp::Reverse(found.bytes));
    found
}

/// Deletes what was found. Files in use are left alone.
pub fn clean(folders: &Folders, chosen: &[Found]) -> Cleaned {
    let mut cleaned = Cleaned::default();
    for found in chosen {
        if found.kind.id == RECYCLE_BIN {
            match platform::empty_recycle_bin() {
                Ok(()) => cleaned.freed += found.bytes,
                Err(error) => cleaned.problems.push(format!("{}: {error}", found.kind.title)),
            }
            continue;
        }
        for folder in folders.of(found.kind.id) {
            empty(&folder, oldest(found.kind.id), &mut cleaned);
        }
    }
    cleaned
}

/// Only files from before this time are cleaned up; `None` for all.
fn oldest(kind: &str) -> Option<SystemTime> {
    (kind == TEMPORARY).then(|| SystemTime::now() - OLD)
}

fn entries(folder: &Path) -> impl Iterator<Item = (DirEntry, fs::Metadata)> {
    // The details are those of a link itself, not of what it leads to.
    let details = |entry: io::Result<DirEntry>| {
        let entry = entry.ok()?;
        let metadata = entry.metadata().ok()?;
        Some((entry, metadata))
    };
    fs::read_dir(folder).into_iter().flatten().filter_map(details)
}

/// A file that was unpacked just now can have an old date of change, but not of creation.
fn is_old(file: &fs::Metadata, before: Option<SystemTime>) -> bool {
    let times = [file.modified(), file.created()];
    before.is_none_or(|before| times.into_iter().flatten().all(|time| time < before))
}

fn measure(folder: &Path, before: Option<SystemTime>) -> u64 {
    let size = |(entry, metadata): (DirEntry, fs::Metadata)| match metadata.is_dir() {
        true => measure(&entry.path(), before),
        false if is_old(&metadata, before) => platform::space_of(&entry.path(), &metadata),
        false => 0,
    };
    entries(folder).map(size).sum()
}

fn empty(folder: &Path, before: Option<SystemTime>, cleaned: &mut Cleaned) {
    for (entry, metadata) in entries(folder) {
        let path = entry.path();
        if metadata.is_dir() {
            empty(&path, before, cleaned);
            // Fails when something is left in it, which is right.
            if is_old(&metadata, before) {
                let _ = fs::remove_dir(&path);
            }
        } else if is_old(&metadata, before) {
            let size = platform::space_of(&path, &metadata);
            match remove(&path, &metadata) {
                Ok(()) => cleaned.freed += size,
                Err(_) => cleaned.skipped += 1,
            }
        }
    }
}

fn remove(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    // Links to folders are removed like folders. Go makes its modules read-only.
    #[allow(clippy::permissions_set_readonly_false)]
    let writable = |_| {
        let mut permissions = metadata.permissions();
        if metadata.is_symlink() || !permissions.readonly() {
            return fs::remove_dir(path);
        }
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
        fs::remove_file(path)
    };
    fs::remove_file(path).or_else(writable)
}
