//! The disk files of the distributions, and shrinking them.

mod support;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use devpilot::core::progress::Progress;
use devpilot::platform::Storage;
use devpilot::wsl::storage::{ShrinkError, docker_disk};
use devpilot::wsl::{Output, Wsl};
use support::{failed, ok, wsl_with_disks};

const GB: u64 = 1 << 30;
const LIST: &str = "  NAME              STATE           VERSION\n\
                    * Ubuntu            Running         2\n\
                    \x20 Debian            Stopped         2\n\
                    \x20 Old               Running         1\n\
                    \x20 docker-desktop    Running         2\n";
const VERSION: &str = "WSL version: 3.0.1.0\nKernel version: 6.18.1\n";

/// Ubuntu's disk file has 60 GB, and 20 GB after `--compact` succeeded.
fn disks(
    version: &'static str,
    compact: impl Fn(usize) -> Output + Send + Sync + 'static,
) -> (Wsl, Arc<Mutex<Vec<String>>>) {
    let size = Arc::new(AtomicU64::new(60 * GB));
    let (now, tries) = (size.clone(), AtomicU64::new(0));
    let answer = move |args: &[&str], stdin: &str| match args {
        ["--version"] => ok(version),
        ["--list", ..] => ok(LIST),
        ["--manage", _, "--compact"] => {
            let output = compact(tries.fetch_add(1, Ordering::Relaxed) as usize);
            if output.succeeded() {
                size.store(20 * GB, Ordering::Relaxed);
            }
            output
        }
        _ if stdin.contains("df ") => ok("16777216\n"),
        _ => ok(""),
    };
    let storage = move |name: &str| match name {
        "Ubuntu" => Storage { disk_bytes: Some(now.load(Ordering::Relaxed)), ..Default::default() },
        "Debian" => Storage { disk_bytes: Some(90 * GB), sparse: true, ..Default::default() },
        _ => Storage::default(),
    };
    wsl_with_disks(answer, storage)
}

#[test]
fn shows_what_can_come_back_without_starting_anything() {
    let (wsl, calls) = disks(VERSION, |_| ok(""));
    let disks = wsl.disks().unwrap();
    assert!(disks.can_shrink);
    let names: Vec<_> = disks.rows.iter().map(|row| row.distro.name.as_str()).collect();
    assert_eq!(names, ["Debian", "Ubuntu", "Old"]);

    let [debian, ubuntu, old] = &disks.rows[..] else { panic!() };
    assert_eq!((ubuntu.used, ubuntu.reclaimable()), (Some(16 * GB), Some(44 * GB)));
    assert!(ubuntu.has_much_to_reclaim() && ubuntu.can_shrink());
    // A sparse disk returns its space by itself, and WSL 1 has none.
    assert!(!debian.can_shrink() && !old.can_shrink());
    assert_eq!((debian.reclaimable(), old.reclaimable()), (None, None));
    assert!(!calls.lock().unwrap().iter().any(|call| call.contains("--distribution Debian")));
}

#[test]
fn the_distribution_is_stopped_shrunk_and_started_again_when_it_is_kept_running() {
    for (keep, last) in [("Ubuntu", "--distribution Ubuntu --exec sleep infinity"), ("Debian", "")] {
        let (wsl, calls) = disks(VERSION, |_| ok(""));
        assert_eq!(wsl.shrink("Ubuntu", false, &[keep.into()], &Progress::default()), Ok(40 * GB));
        let calls = calls.lock().unwrap();
        let changes: Vec<_> = calls.iter().filter(|c| !c.starts_with("--list") && *c != "--version").collect();
        let expected = ["--terminate Ubuntu", "--manage Ubuntu --compact", last];
        assert_eq!(changes, expected.iter().filter(|call| !call.is_empty()).collect::<Vec<_>>());
    }
}

#[test]
fn an_older_wsl_stops_nothing() {
    for version in ["WSL version: 2.7.0.0\n", ""] {
        let (wsl, calls) = disks(version, |_| ok(""));
        assert!(!wsl.disks().unwrap().can_shrink);
        assert_eq!(wsl.shrink("Ubuntu", false, &[], &Progress::default()), Err(ShrinkError::TooOld));
        assert!(!calls.lock().unwrap().iter().any(|call| call.starts_with("--terminate")));
    }
}

#[test]
fn a_disk_in_use_can_be_shrunk_after_shutting_down() {
    let in_use = "Die Datei wird verwendet.\nError code: Wsl/Service/ERROR_SHARING_VIOLATION";
    let (wsl, calls) = disks(VERSION, move |tries| if tries == 0 { failed(in_use) } else { ok("") });
    let keep = ["Ubuntu".to_string()];
    assert_eq!(wsl.shrink("Ubuntu", false, &keep, &Progress::default()), Err(ShrinkError::InUse));
    // It is kept running also when shrinking failed.
    assert!(calls.lock().unwrap().iter().any(|call| call.ends_with("sleep infinity")));
    assert!(!calls.lock().unwrap().iter().any(|call| call == "--shutdown"));

    assert_eq!(wsl.shrink("Ubuntu", true, &keep, &Progress::default()), Ok(40 * GB));
    assert!(calls.lock().unwrap().iter().any(|call| call == "--shutdown"));
}

#[test]
fn another_error_is_shown_as_wsl_says_it() {
    let (wsl, _) = disks(VERSION, |_| failed("The disk is damaged."));
    assert_eq!(
        wsl.shrink("Ubuntu", false, &[], &Progress::default()),
        Err(ShrinkError::Failed("The disk is damaged.".into()))
    );
}

#[test]
fn finds_the_data_of_docker_desktop() {
    let root = std::env::temp_dir().join(format!("devpilot-docker-{}", std::process::id()));
    assert_eq!(docker_disk(&root), None);
    for (folder, name) in [("data", "ext4.vhdx"), ("disk", "docker_data.vhdx")] {
        let folder = root.join("Docker").join("wsl").join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), [1; 100_000]).unwrap();
        let (file, size) = docker_disk(&root).unwrap();
        assert_eq!(file, folder.join(name));
        assert!(size >= 90_000, "{size}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn something_that_repairs_wsl_also_runs_when_it_does_not_answer() {
    let wsl = support::broken_wsl("Error code: Wsl/Service/E_UNEXPECTED");
    assert_eq!(wsl.keeping(None, &["Ubuntu".into()], |_| Ok::<_, String>("updated")), Ok("updated"));
}
