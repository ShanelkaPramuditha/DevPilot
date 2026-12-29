//! What fills a drive or folder.

mod support;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use devpilot::explore::{Kind, Node, Progress, Scan, is_within, linux, scan, why_keep};

const MB: usize = 1 << 20;

fn temporary(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("devpilot-explore-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn write(root: &Path, file: &str, size: usize) {
    let file = root.join(file);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, vec![7; size]).unwrap();
}

fn sizes(node: &Node) -> Vec<(&str, Kind, u64)> {
    node.children.iter().map(|child| (&*child.name, child.kind, child.bytes >> 20)).collect()
}

fn example(name: &str) -> (PathBuf, Scan, Progress) {
    let root = temporary(name);
    write(&root, "videos/2026/big.mp4", 5 * MB);
    write(&root, "videos/small.mp4", 2 * MB);
    write(&root, "backup.zip", 3 * MB);
    for index in 0..30 {
        write(&root, &format!("many/{index}/notes.txt"), 50_000);
    }
    let progress = Progress::default();
    let scan = scan(&root, &progress).unwrap().unwrap();
    (root, scan, progress)
}

#[test]
fn folders_and_files_are_measured_largest_first() {
    let (root, scan, progress) = example("sizes");
    // The 30 small folders are combined, but their space counts.
    assert_eq!(
        sizes(&scan.tree),
        [("videos", Kind::Folder, 7), ("backup.zip", Kind::File, 3), ("many", Kind::Folder, 1)]
    );
    assert_eq!(sizes(scan.tree.at(&[2]).unwrap()), [("Small files", Kind::Rest, 1)]);
    assert_eq!(progress.files.load(Ordering::Relaxed), 33);
    assert_eq!(progress.bytes.load(Ordering::Relaxed), scan.tree.bytes);

    let largest: Vec<_> = scan.tree.largest(2).iter().map(|way| scan.path(way).unwrap()).collect();
    assert_eq!(largest, [root.join("videos").join("2026").join("big.mp4"), root.join("backup.zip")]);
    // "Small files" is no file that could be opened or deleted.
    assert_eq!(scan.path(&[2, 0]), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deleting_something_corrects_the_sizes_above_it() {
    let (root, mut scan, _) = example("remove");
    let before = scan.tree.bytes;
    let removed = scan.tree.remove(&[0, 0]).unwrap();
    assert_eq!((&*removed.name, scan.tree.bytes), ("2026", before - removed.bytes));
    // The other files are larger now.
    assert_eq!(sizes(&scan.tree)[..2], [("backup.zip", Kind::File, 3), ("videos", Kind::Folder, 2)]);
    assert_eq!(scan.tree.remove(&[9, 9]), None);
    assert_eq!(scan.tree.remove(&[]), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_scan_can_be_stopped() {
    let root = temporary("stop");
    let progress = Progress::default();
    progress.cancel.store(true, Ordering::Relaxed);
    assert!(scan(&root, &progress).unwrap().is_none());
    assert!(scan(&root.join("missing"), &Progress::default()).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_and_holes_take_no_space() {
    let root = temporary("links");
    write(&root, "real/file", 2 * MB);
    std::os::unix::fs::symlink(&root, root.join("real/loop")).unwrap();
    std::fs::File::create(root.join("sparse")).unwrap().set_len(1 << 40).unwrap();
    let scan = scan(&root, &Progress::default()).unwrap().unwrap();
    assert_eq!(sizes(&scan.tree), [("real", Kind::Folder, 2)]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn folders_are_compared_by_their_parts() {
    assert!(is_within("/a/B/c".as_ref(), "/A/b".as_ref()) && is_within("/a".as_ref(), "/a/".as_ref()));
    assert!(!is_within("/a/bc".as_ref(), "/a/b".as_ref()) && !is_within("/a".as_ref(), "/a/b".as_ref()));
}

#[test]
fn distributions_and_the_system_are_kept() {
    let wsl = [("Ubuntu".to_string(), PathBuf::from("/data/wsl/ubuntu/ext4.vhdx"))];
    let (system, kept) = ([PathBuf::from("/windows")], [PathBuf::from("/users/me")]);
    let reason = |path: &str| why_keep(path.as_ref(), &wsl, &system, &kept);
    for path in ["/data/wsl/ubuntu/ext4.vhdx", "/data/WSL", "/data"] {
        assert!(reason(path).unwrap().contains("Ubuntu"), "{path}");
    }
    assert!(reason("/windows/temp/x").is_some() && reason("/users").is_some() && reason("/users/me").is_some());
    assert_eq!(reason("/users/me/downloads"), None);
    assert_eq!(reason("/data/wsl2"), None);
}

#[cfg(unix)]
#[test]
fn the_script_finds_the_same_in_linux() {
    let (root, scan, _) = example("linux");
    write(&root, "with space/two  words", 4 * MB);
    // Some shells turn "\t" into a tab when they print it.
    write(&root, "back\\tslash", 2 * MB);
    let folder = root.to_string_lossy();
    let args = ["-s", "--", "1024", &folder];
    let output = devpilot::process::run("sh".as_ref(), &args, Some(linux::SCRIPT), None).unwrap();
    let tree = linux::tree("Ubuntu", &folder, output.stdout.lines());

    assert_eq!(&*tree.name, "Ubuntu");
    let names: Vec<_> = tree.children.iter().map(|child| (&*child.name, child.kind)).collect();
    // The last one is the space of the folder itself.
    let expected = ["videos", "with space", "backup.zip", "back\\tslash", "many", "Small files"];
    assert_eq!(names.iter().map(|(name, _)| *name).collect::<Vec<_>>(), expected);
    assert_eq!(names[2].1, Kind::File);
    assert_eq!(&*tree.children[1].children[0].name, "two  words");
    assert_eq!(tree.children[4].children[0].kind, Kind::Rest);
    // Linux also counts the folders themselves.
    let without = scan.tree.bytes + (6 << 20);
    assert!((without..without + (300 << 10)).contains(&tree.bytes), "{} and {without}", tree.bytes);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_distribution_is_scanned_from_inside() {
    let (wsl, calls) = support::wsl(|_, _| {
        support::ok("f 3072 /home/me/film.mp4\nd 4096 /home/me\nd 4096 /home\nd 2048 /usr\nd 8192 /\nnoise\n")
    });
    let scan = linux::scan(&wsl, "Ubuntu", &Progress::default()).unwrap().unwrap();
    assert_eq!(*calls.lock().unwrap(), ["--distribution Ubuntu --user root --exec sh -s -- 1024 /"]);
    assert_eq!(
        sizes(&scan.tree),
        [("home", Kind::Folder, 4), ("usr", Kind::Folder, 2), ("Small files", Kind::Rest, 2)]
    );
    assert_eq!(scan.tree.bytes, 8 << 20);
    assert!(scan.path(&scan.tree.largest(1)[0]).unwrap().ends_with("home/me/film.mp4"));
    assert_eq!(scan.distro.as_deref(), Some("Ubuntu"));
}

#[test]
fn files_on_the_network_and_in_distributions_are_kept() {
    let reason = |path: &str| why_keep(path.as_ref(), &[], &[], &[]);
    for path in [r"\\wsl.localhost\Ubuntu\home", r"\\server\share\x", r"\\?\UNC\server\share\x"] {
        assert!(reason(path).is_some(), "{path}");
    }
    assert_eq!(reason(r"\\?\C:\data"), None);
}

#[cfg(unix)]
#[test]
fn a_link_does_not_lead_around_the_protection() {
    let root = temporary("protected");
    write(&root, "data/wsl/ext4.vhdx", 1);
    write(&root, "data/other", 1);
    std::os::unix::fs::symlink(root.join("data"), root.join("link")).unwrap();
    let wsl = [("Ubuntu".to_string(), root.join("data/wsl/ext4.vhdx"))];
    let reason = |path: &str| why_keep(&root.join(path), &wsl, &[], &[]);
    for path in ["link/wsl/ext4.vhdx", "link/wsl", "data/../data/wsl"] {
        assert!(reason(path).is_some(), "{path}");
    }
    assert_eq!(reason("link/other"), None);
    std::fs::remove_dir_all(root).unwrap();
}
