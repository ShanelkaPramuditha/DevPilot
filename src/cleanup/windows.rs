//! Cleaning up the user's own caches and old files in Windows, without administrator rights.

use std::fs::{self, DirEntry};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use super::{Cleaned, DOWNLOADS, Found, Kind, WORTH_SHOWING};
use crate::core::progress::{Progress, part};
use crate::explore::is_within;
use crate::platform;

/// Younger temporary files may still be needed, for example by a setup that waits for a restart.
const OLD: Duration = Duration::from_secs(24 * 3600);

pub const TEMPORARY: &str = "temporary";
pub const RECYCLE_BIN: &str = "recycle-bin";

static KINDS: &[Kind] = &[
    Kind {
        id: TEMPORARY,
        title: "Temporary files",
        detail: "Older than a day",
        about: "Programs leave these behind. If one crashed, a copy of your unsaved work can be among them, so look through the largest ones first. Files in use and those of the last day are kept.",
        safe: false,
    },
    Kind {
        id: "crashes",
        title: "Crash dumps",
        detail: "Left by programs that crashed",
        about: "Copies of the memory of programs at the moment they crashed. Only needed to find out why, for example for the maker of the program.",
        safe: true,
    },
    Kind { id: "npm", title: "npm cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "yarn", title: "Yarn cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "pip", title: "pip cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "uv", title: "uv cache", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "cargo", title: "Cargo packages", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind {
        id: "go-build",
        title: "Go build cache",
        detail: "The next builds take longer",
        about: "Go makes these again. Your code and your programs are not in here.",
        safe: true,
    },
    Kind { id: "go-modules", title: "Go modules", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "gradle", title: "Gradle caches", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind { id: "nuget", title: "NuGet packages", detail: "Downloaded again if needed", about: DOWNLOADS, safe: true },
    Kind {
        id: "huggingface",
        title: "Hugging Face models",
        detail: "Large downloads that programs may still use",
        about: "Programs that use these models and datasets have to download them again, which can take hours. One that is no longer offered, or that you put there yourself, is gone for good. Your login is kept.",
        safe: false,
    },
    Kind {
        id: RECYCLE_BIN,
        title: "Recycle Bin",
        detail: "Files you deleted, on all drives",
        about: "Files you deleted cannot be restored after this. Open it to see what is in there and to bring back what you still need.",
        safe: false,
    },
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
pub fn find(folders: &Folders, progress: &Progress) -> Vec<Found> {
    let looked = AtomicUsize::new(0);
    let looked = &looked;
    progress.set("Looking at the folders", Some(0.0));
    let mut found: Vec<Found> = thread::scope(|scope| {
        let measure = |kind: &'static Kind| {
            scope.spawn(move || {
                let found = look(folders, kind);
                let count = looked.fetch_add(1, Ordering::Relaxed) + 1;
                progress.set("Looking at the folders", part(count as u64, KINDS.len() as u64));
                found
            })
        };
        let tasks: Vec<_> = KINDS.iter().map(measure).collect();
        tasks.into_iter().filter_map(|task| task.join().ok()).collect()
    });
    found.retain(|found| found.bytes >= WORTH_SHOWING);
    found.sort_by_key(|found| std::cmp::Reverse(found.bytes));
    found
}

fn look(folders: &Folders, kind: &'static Kind) -> Found {
    let mut found = Found::new(kind);
    if kind.id == RECYCLE_BIN {
        found.bytes = platform::recycle_bin_size().unwrap_or(0);
        return found;
    }
    let before = oldest(kind.id);
    for folder in folders.of(kind.id) {
        for entry in entries(&folder) {
            let path = entry.0.path().to_string_lossy().into_owned();
            let size = size(entry, before);
            found.bytes += size;
            found.largest.push((path, size));
        }
        found.folders.push(folder.to_string_lossy().into_owned());
    }
    found.sort();
    found
}

/// Deletes what was found. Files in use are left alone.
pub fn clean(folders: &Folders, chosen: &[Found], progress: &Progress) -> Cleaned {
    let mut cleaned = Cleaned::default();
    let total = chosen.iter().map(|found| found.bytes).sum();
    let mut before = 0;
    for found in chosen {
        let text = format!("Deleting: {}", found.kind.title);
        let (start, freed) = (before, cleaned.freed);
        // What could not be deleted counts as done after its kind.
        let show = |now: u64| progress.set(&*text, part(start + (now - freed).min(found.bytes), total));
        show(freed);
        before += found.bytes;
        if found.kind.id == RECYCLE_BIN {
            match platform::empty_recycle_bin() {
                Ok(()) => cleaned.freed += found.bytes,
                Err(error) => cleaned.problems.push(format!("{}: {error}", found.kind.title)),
            }
            continue;
        }
        for folder in folders.of(found.kind.id) {
            empty(&folder, oldest(found.kind.id), &mut cleaned, &show);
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

/// What is deleted of a file or folder.
fn size((entry, metadata): (DirEntry, fs::Metadata), before: Option<SystemTime>) -> u64 {
    match metadata.is_dir() {
        true => entries(&entry.path()).map(|entry| size(entry, before)).sum(),
        false if is_old(&metadata, before) => platform::space_of(&entry.path(), &metadata),
        false => 0,
    }
}

/// Calls `show` with the bytes that were freed so far.
fn empty(folder: &Path, before: Option<SystemTime>, cleaned: &mut Cleaned, show: &dyn Fn(u64)) {
    for (entry, metadata) in entries(folder) {
        let path = entry.path();
        if metadata.is_dir() {
            empty(&path, before, cleaned, show);
            // Fails when something is left in it, which is right.
            if is_old(&metadata, before) {
                let _ = fs::remove_dir(&path);
            }
        } else if is_old(&metadata, before) {
            let size = platform::space_of(&path, &metadata);
            match remove(&path, &metadata) {
                Ok(()) => {
                    cleaned.freed += size;
                    show(cleaned.freed);
                }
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
