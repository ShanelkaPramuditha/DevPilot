//! Cloning, exporting and importing.

mod support;

use std::path::Path;

use devpilot::core::progress::Progress;
use devpilot::wsl::copies::{ClonePlan, copy_size, shortage};
use devpilot::wsl::{Distro, names};
use support::{failed, ok, wsl};

fn drive(name: &str, free: u64) -> Option<(String, u64)> {
    Some((name.into(), free))
}

#[test]
fn names_of_new_distributions() {
    let existing = ["Ubuntu-26.04", "Debian"];
    assert!(names::validate_new("my_distro.2", existing).is_ok());
    for name in ["", "my distro", "ubuntu/dev", "debian"] {
        assert!(names::validate_new(name, existing).is_err(), "{name}");
    }
    assert_eq!(names::suggest_copy("Debian", &existing), "Debian-copy");
    assert_eq!(names::suggest_copy("Debian", &["Debian", "Debian-copy", "debian-copy-2"]), "Debian-copy-3");
}

#[test]
fn a_clone_is_written_twice() {
    assert_eq!(shortage(drive("C:", 15), drive("c:", 15), 7), None);
    assert_eq!(shortage(drive("C:", 15), drive("c:", 15), 8), drive("C:", 16));
    assert_eq!(shortage(drive("C:", 15), drive("D:", 5), 5), None);
    assert_eq!(shortage(drive("C:", 15), drive("D:", 5), 10), drive("D:", 10));
    assert_eq!(shortage(drive("C:", 15), drive("D:", 5), 20), drive("C:", 20));
    assert_eq!(shortage(drive("C:", 15), None, 10), None);
}

fn plan(name: &str) -> (Distro, ClonePlan, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!("devpilot-{name}-{}", std::process::id()));
    let location = folder.join("Ubuntu").to_string_lossy().into_owned();
    let original = Distro { name: "Ubuntu".into(), version: 2, location: Some(location), ..Default::default() };
    let plan = ClonePlan::new(&original, name);
    (original, plan, folder)
}

#[test]
fn a_clone_logs_in_as_the_same_user() {
    let (original, plan, folder) = plan("dev");
    assert_eq!(plan.location, folder.join("dev"));
    let (wsl, calls) = wsl(|args, script| match args {
        [_, "Ubuntu", .., "-s"] if script == "id -un" => ok("shanelka\n"),
        [_, "dev", .., "-s"] if script == "id -un" => ok("root\n"),
        _ if script.contains("printf") => {
            assert!(script.contains("[user]\ndefault=shanelka"), "{script}");
            ok("")
        }
        _ => ok(""),
    });
    wsl.clone_distro(&original, &plan, &Progress::default()).unwrap();

    let calls = calls.lock().unwrap();
    let export = calls.iter().find(|call| call.starts_with("--export Ubuntu ")).unwrap();
    assert!(export.ends_with(".vhdx --vhd"), "{export}");
    assert!(calls.iter().any(|call| call.starts_with("--import dev ") && call.ends_with(" --vhd")));
    assert_eq!(calls.last().unwrap(), "--terminate dev");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_failed_export_is_not_imported() {
    let (original, plan, _) = plan("never");
    let (wsl, calls) = wsl(|args, _| if args[0] == "--export" { failed("disk full") } else { ok("root") });
    assert_eq!(wsl.clone_distro(&original, &plan, &Progress::default()).unwrap_err(), "disk full");
    assert!(!calls.lock().unwrap().iter().any(|call| call.starts_with("--import")));
}

#[test]
fn archives_and_disk_images_are_exported_differently() {
    let (wsl, calls) = wsl(|_, _| ok(""));
    wsl.export("Ubuntu", Path::new("/b/u.tar")).unwrap();
    wsl.export("Ubuntu", Path::new("/b/u.VHDX")).unwrap();
    assert_eq!(*calls.lock().unwrap(), ["--export Ubuntu /b/u.tar", "--export Ubuntu /b/u.VHDX --vhd"]);
}

#[test]
fn disk_changes_stop_the_distribution_first() {
    let (wsl, calls) = wsl(|_, _| ok(""));
    wsl.set_sparse("Ubuntu", true, false).unwrap();
    wsl.set_sparse("Ubuntu", false, true).unwrap();
    wsl.resize("Ubuntu", "256GB").unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "--terminate Ubuntu",
            "--manage Ubuntu --set-sparse true",
            "--terminate Ubuntu",
            "--manage Ubuntu --set-sparse false --allow-unsafe",
            "--terminate Ubuntu",
            "--manage Ubuntu --resize 256GB",
        ]
    );
}

#[test]
fn a_clone_is_not_kept_in_the_folder_of_a_store_app() {
    let data = devpilot::platform::local_data();
    let folder = data.join("Packages").join("CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc").join("LocalState");
    let original = Distro { location: Some(folder.to_string_lossy().into_owned()), ..Default::default() };
    assert_eq!(ClonePlan::new(&original, "copy").location, data.join("wsl").join("copy"));
}

#[test]
fn a_backup_suggests_its_whole_name() {
    for (file, name) in [
        ("Ubuntu-24.04.tar", "Ubuntu-24.04"),
        ("Ubuntu-24.04.tar.gz", "Ubuntu-24.04"),
        ("Debian.TAR.XZ", "Debian"),
        ("openSUSE-Leap-15.6.vhdx", "openSUSE-Leap-15.6"),
        ("backup", "backup"),
    ] {
        assert_eq!(names::of_backup(file), name, "{file}");
    }
}

#[test]
fn a_failed_import_or_move_leaves_no_new_folder() {
    let (_, _, root) = plan("left");
    let (new, own) = (root.join("new"), root.join("own"));
    std::fs::create_dir_all(&own).unwrap();
    let (wsl, _) = wsl(|args, _| if args[0] == "--terminate" { ok("") } else { failed("The file is damaged.") });

    // A folder that was there already is the user's own.
    for (folder, stays) in [(&new, false), (&own, true)] {
        assert!(wsl.import("Copy", folder, Path::new("backup.tar")).is_err());
        assert_eq!(folder.exists(), stays, "import to {}", folder.display());
        assert!(wsl.move_to("Copy", folder).is_err());
        assert_eq!(folder.exists(), stays, "move to {}", folder.display());
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_copy_needs_the_whole_length_of_a_sparse_disk() {
    let file = std::env::temp_dir().join(format!("devpilot-sparse-{}.vhdx", std::process::id()));
    std::fs::File::create(&file).unwrap().set_len(1 << 30).unwrap();
    let distro = Distro { disk_file: Some(file.clone()), disk_bytes: Some(4096), ..Default::default() };
    assert_eq!(copy_size(&distro), Some(1 << 30));
    std::fs::remove_file(file).unwrap();
    assert_eq!(copy_size(&Distro::default()), None);
}

#[test]
fn an_export_shows_how_much_is_written() {
    let folder = std::env::temp_dir().join(format!("devpilot-export-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let disk = folder.join("ext4.vhdx");
    std::fs::write(&disk, vec![0; 4 << 20]).unwrap();
    let original = Distro { name: "Ubuntu".into(), version: 2, disk_file: Some(disk), ..Default::default() };

    // An archive has another size than the disk, so there is no telling how much is left.
    for (name, text, done) in [("copy.vhdx", "1 MB of 4 MB written", Some(0.25)), ("copy.tar", "1 MB written", None)] {
        let progress = Progress::default();
        let (file, shown) = (folder.join(name), progress.clone());
        let to = file.clone();
        let (wsl, _) = wsl(move |_, _| {
            std::fs::write(&to, vec![0; 1 << 20]).unwrap();
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while shown.step().text.is_empty() && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            ok("")
        });
        wsl.export_with_progress(&original, &file, &progress).unwrap();
        assert_eq!((progress.step().text.as_str(), progress.step().done), (text, done));
    }
    std::fs::remove_dir_all(folder).unwrap();
}
