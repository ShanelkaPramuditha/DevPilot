//! Finds out what fills a drive or folder.

pub mod linux;

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::thread;

use crate::platform;

/// Smaller files and folders are only counted, so that the result of a full drive stays small.
pub const SMALL: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Folder,
    File,
    /// All small files and folders of a folder together.
    Rest,
}

/// A folder or file and the space it takes.
#[derive(Debug, PartialEq)]
pub struct Node {
    pub name: Box<str>,
    pub kind: Kind,
    pub bytes: u64,
    /// The largest first.
    pub children: Vec<Node>,
}

/// The way to a node: which child to take, from the root on.
pub type Way = Vec<usize>;

impl Node {
    fn new(name: &str, kind: Kind, bytes: u64) -> Self {
        Self { name: name.into(), kind, bytes, children: Vec::new() }
    }

    /// A folder of these children, of which the small ones are combined.
    fn folder(name: &str, mut children: Vec<Node>, mut small: u64) -> Self {
        children.retain(|child| {
            let is_small = child.bytes < SMALL;
            small += if is_small { child.bytes } else { 0 };
            !is_small
        });
        if small > 0 {
            children.push(Self::new("Small files", Kind::Rest, small));
        }
        children.sort_by_key(|child| std::cmp::Reverse(child.bytes));
        children.shrink_to_fit();
        Self { bytes: children.iter().map(|child| child.bytes).sum(), children, ..Self::new(name, Kind::Folder, 0) }
    }

    pub fn at(&self, way: &[usize]) -> Option<&Node> {
        way.iter().try_fold(self, |node, &index| node.children.get(index))
    }

    /// Takes out a node, for example because it was deleted, and corrects the sizes above it.
    pub fn remove(&mut self, way: &[usize]) -> Option<Node> {
        let (&index, rest) = way.split_first()?;
        let removed = match rest {
            [] if index < self.children.len() => self.children.remove(index),
            [] => return None,
            _ => self.children.get_mut(index)?.remove(rest)?,
        };
        self.bytes -= removed.bytes;
        self.children.sort_by_key(|child| std::cmp::Reverse(child.bytes));
        Some(removed)
    }

    /// The ways to the largest files.
    pub fn largest(&self, count: usize) -> Vec<Way> {
        fn collect(node: &Node, way: &mut Way, found: &mut Vec<(u64, Way)>) {
            for (index, child) in node.children.iter().enumerate() {
                way.push(index);
                match child.kind {
                    Kind::File => found.push((child.bytes, way.clone())),
                    Kind::Folder => collect(child, way, found),
                    Kind::Rest => {}
                }
                way.pop();
            }
        }
        let mut found = Vec::new();
        collect(self, &mut Way::new(), &mut found);
        found.sort_by_key(|(bytes, _)| std::cmp::Reverse(*bytes));
        found.truncate(count);
        found.into_iter().map(|(_, way)| way).collect()
    }
}

/// What a scan has done so far, and the way to stop it.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    /// Folders that could not be read, mostly because they belong to the system or another user.
    pub unreadable: AtomicU32,
    pub cancel: AtomicBool,
}

/// What a finished scan found.
pub struct Scan {
    pub root: PathBuf,
    pub tree: Node,
    pub unreadable: u32,
    /// The distribution that was scanned; none for a folder of Windows.
    pub distro: Option<String>,
}

impl Scan {
    /// The path of a node; `None` for one that stands for several files.
    pub fn path(&self, way: &[usize]) -> Option<PathBuf> {
        let mut path = self.root.clone();
        let mut node = &self.tree;
        for &index in way {
            node = node.children.get(index).filter(|node| node.kind != Kind::Rest)?;
            path.push(&*node.name);
        }
        Some(path)
    }
}

/// Measures a folder with everything in it. `None` when it was stopped.
pub fn scan(root: &Path, progress: &Progress) -> Result<Option<Scan>, String> {
    // A link to a folder is only followed here, where the user chose it.
    let root = &std::path::absolute(root).map_err(|error| error.to_string())?;
    fs::read_dir(root).map_err(|error| format!("{} could not be read: {error}", root.display()))?;
    // Waiting for the drive takes longer than the work, so some more threads than cores help.
    let helpers = AtomicIsize::new(thread::available_parallelism().map_or(4, |cores| cores.get().min(16) as isize));
    let tree = Scanner { progress, helpers }.folder(root, &root.to_string_lossy());
    if progress.cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    Ok(Some(Scan { root: root.into(), tree, unreadable: progress.unreadable.load(Ordering::Relaxed), distro: None }))
}

struct Scanner<'a> {
    progress: &'a Progress,
    /// How many more threads may be started.
    helpers: AtomicIsize,
}

impl Scanner<'_> {
    fn folder(&self, path: &Path, name: &str) -> Node {
        let entries = match fs::read_dir(path) {
            _ if self.progress.cancel.load(Ordering::Relaxed) => return Node::new(name, Kind::Folder, 0),
            Ok(entries) => entries,
            Err(_) => {
                self.progress.unreadable.fetch_add(1, Ordering::Relaxed);
                return Node::new(name, Kind::Folder, 0);
            }
        };

        let (mut children, mut folders, mut small, mut files, mut bytes) = (Vec::new(), Vec::new(), 0, 0, 0);
        for entry in entries.flatten() {
            // The details are those of a link itself. What it leads to is counted where it is.
            let Ok(metadata) = entry.metadata() else { continue };
            if metadata.is_dir() {
                folders.push(entry);
                continue;
            }
            let size = platform::space_of(&entry.path(), &metadata);
            files += 1;
            bytes += size;
            if size < SMALL {
                small += size;
            } else {
                children.push(Node::new(&entry.file_name().to_string_lossy(), Kind::File, size));
            }
        }
        self.progress.files.fetch_add(files, Ordering::Relaxed);
        self.progress.bytes.fetch_add(bytes, Ordering::Relaxed);

        let visit = |entry: &fs::DirEntry| self.folder(&entry.path(), &entry.file_name().to_string_lossy());
        thread::scope(|scope| {
            let mut started = Vec::new();
            for (index, entry) in folders.iter().enumerate() {
                // The last one is for this thread, which would only wait otherwise.
                if index + 1 < folders.len() && self.take_helper() {
                    started.push(scope.spawn(move || {
                        let node = visit(entry);
                        self.helpers.fetch_add(1, Ordering::Relaxed);
                        node
                    }));
                } else {
                    children.push(visit(entry));
                }
            }
            children.extend(started.into_iter().filter_map(|helper| helper.join().ok()));
        });
        Node::folder(name, children, small)
    }

    fn take_helper(&self) -> bool {
        let is_free = self.helpers.fetch_sub(1, Ordering::Relaxed) > 0;
        if !is_free {
            self.helpers.fetch_add(1, Ordering::Relaxed);
        }
        is_free
    }
}

/// Whether a path is a folder itself or something in it. Windows does not tell upper from lower case.
pub fn is_within(path: &Path, folder: &Path) -> bool {
    let parts = |path: &Path| -> Vec<String> {
        let normal = |part: Component| match part {
            Component::CurDir => None,
            part => Some(part.as_os_str().to_string_lossy().to_lowercase()),
        };
        path.components().filter_map(normal).collect()
    };
    parts(path).starts_with(&parts(folder))
}

/// Whether a path is like "\\\\server\\share". Files of distributions have such paths too.
fn is_on_network(path: &Path) -> bool {
    let path = path.to_string_lossy();
    match path.strip_prefix(r"\\?\") {
        Some(path) => path.to_ascii_uppercase().starts_with(r"UNC\"),
        None => path.starts_with(r"\\"),
    }
}

/// Why something must not be deleted from the explorer. `wsl_files` are the distributions and where
/// they are stored; `system` are folders in which nothing is deleted and `kept` those that are only
/// protected themselves.
pub fn why_keep(path: &Path, wsl_files: &[(String, PathBuf)], system: &[PathBuf], kept: &[PathBuf]) -> Option<String> {
    // The same place can have several names, for example through a link.
    let real = |path: &Path| fs::canonicalize(path).unwrap_or(path.into());
    let real_path = real(path);
    let holds = |folder: &Path, real_folder: &Path, other: &Path| {
        is_within(other, folder) || is_within(&real(other), real_folder)
    };
    let related = |other: &PathBuf| holds(path, &real_path, other) || holds(other, &real(other), path);
    if [path, &real_path].into_iter().any(is_on_network) {
        return Some("It is on the network or in a distribution, where there is no Recycle Bin.".into());
    }
    if let Some((name, _)) = wsl_files.iter().find(|(_, file)| related(file)) {
        return Some(format!("The files of {name} are in it. Shrink it, or unregister it on the Installed page."));
    }
    if system.iter().any(related) {
        return Some("It belongs to Windows or to an installed program. Uninstall the program instead.".into());
    }
    kept.iter()
        .any(|kept| holds(path, &real_path, kept))
        .then(|| "Your own folders are in it. Choose something inside.".into())
}
