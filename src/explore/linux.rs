//! Finds out what fills a distribution, from inside Linux.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use super::{Kind, Node, Progress, SMALL, Scan};
use crate::process::CANCELLED;
use crate::wsl::Wsl;

/// Lists what takes at least $1 kilobytes, as "d <kilobytes> <path>" for a folder and "f ..." for a
/// file. Only its own file system counts, not the Windows drives in it. $2 is the folder.
pub const SCRIPT: &str = r#"
du -akx "$2" 2>/dev/null | awk -v small="$1" '$1 >= small' | while IFS='	' read -r size path; do
    if [ -d "$path" ] && [ ! -L "$path" ]; then kind=d; else kind=f; fi
    printf '%s\n' "$kind $size $path"
done
exit 0
"#;

/// Measures all files of a distribution. `None` when it was stopped.
pub fn scan(wsl: &Wsl, distro: &str, progress: &Progress) -> Result<Option<Scan>, String> {
    let found = Mutex::new(Vec::new());
    let add = |line: String| found.lock().unwrap_or_else(|error| error.into_inner()).push(line);
    let small = (SMALL / 1024).to_string();
    match wsl.stream_script(distro, SCRIPT, &[&small, "/"], &add, &progress.cancel) {
        Err(error) if error == CANCELLED => return Ok(None),
        Err(error) => return Err(error),
        Ok(0) => {}
        Ok(code) => return Err(format!("{distro} could not be read (exit code {code}).")),
    }
    let lines = found.into_inner().unwrap_or_default();
    // Windows opens the files of a distribution here.
    let root = PathBuf::from(format!(r"\\wsl.localhost\{distro}"));
    let tree = tree(distro, "/", lines.iter().map(String::as_str));
    Ok(Some(Scan { root, tree, unreadable: 0, distro: Some(distro.into()) }))
}

#[derive(Default)]
struct Draft {
    is_folder: bool,
    bytes: u64,
    children: BTreeMap<String, Draft>,
}

impl Draft {
    fn finish(self, name: &str) -> Node {
        if !self.is_folder && self.children.is_empty() {
            return Node::new(name, Kind::File, self.bytes);
        }
        let children: Vec<Node> = self.children.into_iter().map(|(name, draft)| draft.finish(&name)).collect();
        let listed: u64 = children.iter().map(|child| child.bytes).sum();
        // What was too small to be listed is only in the size of the folder.
        Node::folder(name, children, self.bytes.saturating_sub(listed))
    }
}

/// Builds the tree from what the script printed about `folder`.
pub fn tree<'a>(name: &str, folder: &str, lines: impl Iterator<Item = &'a str>) -> Node {
    let mut root = Draft { is_folder: true, ..Default::default() };
    for line in lines {
        let mut parts = line.splitn(3, ' ');
        let (Some(kind), Some(size), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let (Ok(size), Some(path)) = (size.parse::<u64>(), path.strip_prefix(folder)) else { continue };
        let mut draft = &mut root;
        for part in path.split('/').filter(|part| !part.is_empty()) {
            draft.is_folder = true;
            draft = draft.children.entry(part.into()).or_default();
        }
        draft.is_folder |= kind == "d";
        draft.bytes = size * 1024;
    }
    root.finish(name)
}
