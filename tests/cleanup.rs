//! Cleaning up caches and old files.

mod support;

use std::path::{Path, PathBuf};

use devpilot::cleanup::windows::{self, Folders};
use devpilot::cleanup::{Found, linux};
use devpilot::core::progress::Progress;
#[cfg(unix)]
use devpilot::process;
use support::{ok, wsl};

fn temporary(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("devpilot-clean-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn write(root: &Path, file: &str, kilobytes: usize) -> PathBuf {
    let file = root.join(file);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, vec![7; kilobytes * 1024]).unwrap();
    file
}

/// Runs the script for real, in a home and a system that are only folders.
#[cfg(unix)]
fn run(root: &Path, args: &[&str]) -> String {
    run_with(root, "", args)
}

#[cfg(unix)]
fn run_with(root: &Path, docker: &str, args: &[&str]) -> String {
    let system = root.display().to_string();
    let script = linux::script()
        .replace("/run/user/", &format!("{system}/run/user/"))
        .replace("/var/", &format!("{system}/var/"));
    // Nothing of this PC is cleaned.
    for (program, script) in [("apt-get", ""), ("docker", docker)] {
        use std::os::unix::fs::PermissionsExt;
        let file = write(root, &format!("bin/{program}"), 0);
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(file, PermissionsExt::from_mode(0o755)).unwrap();
    }
    let safe = format!("HOME={system}/home\nPATH={system}/bin:$PATH\n{script}");
    let args: Vec<&str> = ["-s", "--"].iter().chain(args).copied().collect();
    let output = process::run("sh".as_ref(), &args, Some(&safe), None).unwrap();
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    output.stdout
}

fn age(file: &Path, days: u64) {
    let time = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 24 * 3600);
    std::fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
}

#[cfg(unix)]
#[test]
fn only_the_chosen_caches_are_emptied() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = temporary("caches");
    write(&root, "home/.npm/_cacache/a/b", 3000);
    let npm = write(&root, "home/.npm/config", 1);
    let pip = write(&root, "home/.cache/pip/wheel", 2000);
    // Go's folders are read-only.
    let module = write(&root, "home/go/pkg/mod/x@v1/x.go", 1000);
    std::fs::set_permissions(module.parent().unwrap(), PermissionsExt::from_mode(0o555)).unwrap();
    // Links lead to files that are no cache.
    let precious = write(&root, "precious/file", 4000);
    symlink(root.join("precious"), root.join("home/.npm/_cacache/link")).unwrap();
    symlink(root.join("precious"), root.join("home/.cache/uv")).unwrap();

    let [_, user] = linux::kinds();
    let ids: Vec<&str> = std::iter::once("measure").chain(user.iter().map(|kind| kind.id)).collect();
    let found = linux::parse(&run(&root, &ids), user);
    let size = |id: &str| found.iter().find(|f| f.kind.id == id).unwrap().bytes / 1024;
    assert!(
        (3000..3200).contains(&size("npm")) && (2000..2100).contains(&size("pip")),
        "{} {}",
        size("npm"),
        size("pip")
    );
    assert_eq!((size("uv"), size("gradle")), (0, 0));
    let pip_cache = found.iter().find(|f| f.kind.id == "pip").unwrap();
    assert_eq!(pip_cache.folders, [root.join("home/.cache/pip").to_string_lossy()]);
    assert_eq!(pip_cache.largest, [(pip.to_string_lossy().into_owned(), 2000 << 10)]);

    assert_eq!(run(&root, &["clean", "npm", "go-modules", "uv"]), "now npm\nnow go-modules\nnow uv\n");
    assert!(!root.join("home/.npm/_cacache/a").exists() && !module.exists());
    assert!(precious.exists() && npm.exists() && pip.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn the_login_of_hugging_face_is_kept() {
    let root = temporary("huggingface");
    let model = write(&root, "home/.cache/huggingface/hub/model", 3000);
    let token = write(&root, "home/.cache/huggingface/token", 1);
    assert_eq!(run(&root, &["clean", "huggingface"]), "now huggingface\n");
    assert!(!model.exists() && token.exists());

    let model = write(&root, "home/.cache/huggingface/xet/model", 3000);
    let folders = Folders { local: root.join("local"), home: root.join("home"), temporary: root.join("temp") };
    let found = windows::find(&folders, &Progress::default());
    assert_eq!(found.iter().map(|f| f.kind.id).collect::<Vec<_>>(), ["huggingface"]);
    windows::clean(&folders, &found, &Progress::default());
    assert!(!model.exists() && token.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn docker_desktop_is_not_part_of_a_distribution() {
    for (system, expected) in
        [("Ubuntu 24.04", "now docker-images\ndocker Images|2GB\n"), ("Docker Desktop", "now docker-images\n")]
    {
        let root = temporary("docker");
        let docker = format!("case $1 in info) echo '{system}' ;; system) echo 'docker Images|2GB' ;; esac");
        assert_eq!(run_with(&root, &docker, &["measure", "docker-images"]), expected, "{system}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// It listens in a folder of its user, whose own bin folder can have the program.
#[cfg(unix)]
#[test]
fn docker_in_rootless_mode_is_found() {
    use std::os::unix::fs::PermissionsExt;
    let root = temporary("rootless");
    let folder = root.join("run/user/1000");
    std::fs::create_dir_all(&folder).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(folder.join("docker.sock")).unwrap();
    let address = format!("unix://{}/docker.sock", folder.display());
    let docker = format!(
        "[ \"$DOCKER_HOST\" = '{address}' ] || exit 1\n\
         case $1 in info) echo Ubuntu ;; system) echo 'docker Images|2GB' ;; image) echo pruned >'{}/pruned' ;; esac",
        root.display()
    );
    let programs = [
        ("home/bin/docker", docker.clone()),
        ("bin/getent", format!("[ \"$2\" = 1000 ] && echo 'dev:x:1000:1000::{}/home:/bin/sh'", root.display())),
    ];
    for (file, script) in programs {
        let file = write(&root, file, 0);
        std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(file, PermissionsExt::from_mode(0o755)).unwrap();
    }
    let measured = "now docker-images\ndocker Images|2GB\n";
    assert_eq!(run_with(&root, &docker, &["measure", "docker-images"]), measured);
    run_with(&root, &docker, &["clean", "docker-images"]);
    assert!(root.join("pruned").exists());

    // Only the bin folder of the user has it.
    let system = root.display();
    let script = devpilot::docker::FIND.replace("/run/user/", &format!("{system}/run/user/"));
    let script = format!("PATH={system}/bin:/nowhere:$PATH\nrm {system}/bin/docker\n{script}\necho \"$PATH\"");
    let output = process::run("sh".as_ref(), &["-s"], Some(&script), None).unwrap();
    assert!(output.stdout.trim().ends_with(&format!(":{system}/home/bin")), "{}", output.stdout);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn only_old_closed_logs_and_package_downloads_are_deleted() {
    let root = temporary("system");
    let listed = |found: &[Found]| found[0].largest.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>();
    let old = ["log/syslog.2.gz", "log/dpkg.log.1", "log/journal/id/system@0a-1.journal"];
    let kept = ["log/syslog", "log/journal/id/system.journal", "log/today.log.1", "cache/dnf/x_lock.pid"];
    for file in old.iter().chain(&kept).map(|file| write(&root, &format!("var/{file}"), 100)) {
        age(&file, if file.ends_with("today.log.1") { 1 } else { 30 });
    }
    let package = write(&root, "var/cache/dnf/repo/a.rpm", 500);

    let [system, _] = linux::kinds();
    let found = linux::parse(&run(&root, &["measure", "logs", "packages"]), system);
    let sizes: Vec<_> = found.iter().map(|found| (found.kind.id, found.bytes / 1024)).collect();
    assert!(matches!(sizes[..], [("logs", 300..320), ("packages", 600..640)]), "{sizes:?}");
    // The list has what is deleted and nothing that is kept.
    let mut logs = listed(&found);
    logs.sort();
    let mut expected = old.map(|file| root.join("var").join(file).to_string_lossy().into_owned());
    expected.sort();
    assert_eq!(logs, expected);

    assert_eq!(run(&root, &["clean", "logs", "packages"]), "now logs\nnow packages\n");
    assert!(!package.exists());
    assert!(old.iter().all(|file| !root.join("var").join(file).exists()));
    assert!(kept.iter().all(|file| root.join("var").join(file).exists()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn docker_says_what_is_unused() {
    let output = "docker Images|1.5GB (60%)\ndocker Containers|0B (0%)\ndocker Local Volumes|9GB (100%)\n\
                  docker Build Cache|250.5MB\n";
    let [system, _] = linux::kinds();
    let found: Vec<_> = linux::parse(output, system).iter().map(|f| (f.kind.id, f.bytes, f.kind.safe)).collect();
    // Volumes can hold databases.
    assert_eq!(found, [("docker-images", 1_500_000_000, false), ("docker-cache", 250_500_000, false)]);
    assert!(!linux::script().contains("volume"));
}

#[test]
fn says_what_was_freed_and_what_failed() {
    let cleaned = std::sync::atomic::AtomicBool::new(false);
    let (wsl, calls) = wsl(move |args, _| {
        use std::sync::atomic::Ordering::Relaxed;
        let is_root = args.contains(&"root");
        if args.contains(&"clean") {
            cleaned.store(true, Relaxed);
            return ok(if is_root { "failed logs rm: denied\n" } else { "" });
        }
        ok(match (is_root, cleaned.load(Relaxed)) {
            (true, _) => "found packages 100\nfound logs 5120\n",
            (false, false) => "found npm 20480\nfound pip 0\n",
            (false, true) => "found npm 0\n",
        })
    });
    let found = linux::find(&wsl, "Ubuntu", &Progress::default()).unwrap();
    // 100 KB of packages are not worth it.
    assert_eq!(found.iter().map(|f| f.kind.id).collect::<Vec<_>>(), ["npm", "logs"]);

    let chosen: Vec<Found> = found;
    let cleaned = linux::clean(&wsl, "Ubuntu", &chosen, &Progress::default()).unwrap();
    assert_eq!((cleaned.freed, &cleaned.problems[..]), (20 << 20, &["Old logs: rm: denied".to_string()][..]));
    let calls = calls.lock().unwrap();
    // Files in the home folder are deleted as their owner.
    assert!(calls.iter().any(|call| call == "--distribution Ubuntu --exec sh -s -- clean npm"));
    assert!(calls.iter().any(|call| call == "--distribution Ubuntu --user root --exec sh -s -- clean logs"));
}

#[test]
fn windows_caches_are_emptied_and_young_temporary_files_stay() {
    let root = temporary("windows");
    let folders = Folders { local: root.join("local"), home: root.join("home"), temporary: root.join("temp") };
    let npm = write(&root, "local/npm-cache/_cacache/a/b", 3000);
    let settings = write(&root, "local/npm-cache/settings", 1);
    let module = write(&root, "home/go/pkg/mod/x.go", 2000);
    let mut permissions = std::fs::metadata(&module).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&module, permissions).unwrap();
    let young = write(&root, "temp/setup/young.tmp", 5000);
    age(&young, 30);

    let mut found = windows::find(&folders, &Progress::default());
    found.retain(|found| found.kind.id != "recycle-bin");
    let sizes: Vec<_> = found.iter().map(|f| (f.kind.id, f.bytes / 1024)).collect();
    let paths = |index: usize| found[index].largest.iter().map(|(path, _)| PathBuf::from(path)).collect::<Vec<_>>();
    assert_eq!((paths(0), paths(1)), (vec![root.join("local/npm-cache/_cacache/a")], vec![module.clone()]));
    assert_eq!(found[1].folders.iter().map(PathBuf::from).collect::<Vec<_>>(), [module.parent().unwrap()]);
    // The young file only looks old: it was unpacked just now with its old date.
    assert!(matches!(sizes[..], [("npm", 3000..3100), ("go-modules", 2000..2100)]), "{sizes:?}");

    let cleaned = windows::clean(&folders, &found, &Progress::default());
    assert_eq!((cleaned.skipped, cleaned.problems.len()), (0, 0));
    assert!((5000..5200).contains(&(cleaned.freed / 1024)), "{}", cleaned.freed);
    assert!(!npm.exists() && !module.exists() && settings.exists() && young.exists());
    assert!(root.join("local/npm-cache/_cacache").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn links_in_windows_caches_are_not_followed() {
    use std::os::unix::fs::symlink;
    let root = temporary("links");
    let folders = Folders { local: root.join("local"), home: root.join("home"), temporary: root.join("temp") };
    let precious = write(&root, "precious/file", 4000);
    write(&root, "local/pip/cache/wheel", 2000);
    symlink(root.join("precious"), root.join("local/pip/cache/link")).unwrap();
    std::fs::create_dir_all(root.join("local/uv")).unwrap();
    symlink(root.join("precious"), root.join("local/uv/cache")).unwrap();

    let found = windows::find(&folders, &Progress::default());
    assert_eq!(found.iter().map(|f| f.kind.id).collect::<Vec<_>>(), ["pip"]);
    windows::clean(&folders, &found, &Progress::default());
    assert!(precious.exists() && !root.join("local/pip/cache/link").is_symlink());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_missing_variable_does_not_lead_to_the_current_folder() {
    let nothing = || std::path::PathBuf::new();
    let folders = Folders { local: nothing(), home: nothing(), temporary: nothing() };
    assert!(windows::find(&folders, &Progress::default()).iter().all(|found| found.kind.id == "recycle-bin"));
}

#[test]
fn a_folder_that_is_not_for_temporary_files_is_left_alone() {
    let has_temporary_files = |temporary: &str| {
        let (local, home) = ("/users/me/local".into(), "/users/me".into());
        Folders { local, home, temporary: temporary.into() }.has_temporary_files()
    };
    // Windows names the first when TEMP is missing; the others are what it can be set to.
    for folder in ["/users/me", "/", "/users/me/documents", "/work"] {
        assert!(!has_temporary_files(folder), "{folder}");
    }
    assert!(has_temporary_files("/users/me/local/Temp/2") && has_temporary_files("/tmp"));
}

#[cfg(unix)]
#[test]
fn the_list_of_images_leaves_out_those_with_a_container() {
    let root = temporary("images");
    let docker = "case $1 in
        info) echo 'Ubuntu 24.04' ;;
        system) echo 'docker Images|3GB (60%)' ;;
        ps) echo c1 ;;
        inspect) echo sha256:aaa ;;
        image) printf '%s\\n' 'sha256:aaa 2GB|postgres:17' 'sha256:bbb 1GB|my/app:dev' 'sha256:ccc 2GB|<none>:<none>' ;;
        esac";
    let [system, _] = linux::kinds();
    let found = linux::parse(&run_with(&root, docker, &["measure", "docker-images"]), system);
    assert_eq!(found[0].bytes, 3_000_000_000);
    assert_eq!(found[0].largest, [("<none>:<none>".into(), 2_000_000_000), ("my/app:dev".into(), 1_000_000_000)]);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn the_trash_is_listed_and_emptied() {
    let root = temporary("trash");
    let file = write(&root, "home/.local/share/Trash/files/old report.pdf", 3000);
    write(&root, "home/.local/share/Trash/info/old report.pdf.trashinfo", 1);
    let [_, user] = linux::kinds();
    let found = linux::parse(&run(&root, &["measure", "trash"]), user);
    assert_eq!(found[0].largest[0], (file.to_string_lossy().into_owned(), 3000 << 10));
    assert_eq!(run(&root, &["clean", "trash"]), "now trash\n");
    assert!(!file.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn everything_explains_what_deleting_it_means() {
    let [system, user] = linux::kinds();
    for kind in system.iter().chain(user) {
        assert!(kind.about.ends_with('.'), "{}", kind.id);
    }
}

#[test]
fn a_cleanup_tells_how_far_it_is() {
    let progress = Progress::default();
    let steps = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (shown, seen) = (progress.clone(), steps.clone());
    let (wsl, _) = wsl(move |args, _| {
        let step = shown.step();
        seen.lock().unwrap().push((step.text, step.done.map(|done| (done * 100.0).round())));
        ok(match (args.contains(&"clean"), args.contains(&"root")) {
            (false, true) => "now packages\nnow logs\nfound logs 10240\n",
            (false, false) => "now npm\nfound npm 30720\n",
            _ => "",
        })
    });
    let mut found = linux::find(&wsl, "Ubuntu", &progress).unwrap();
    // The second kind of all is looked at.
    let kinds = linux::kinds().iter().map(|kinds| kinds.len()).sum::<usize>() as f32;
    let expected = [(String::new(), None), ("Looking at: Old logs".into(), Some((100.0_f32 / kinds).round()))];
    assert_eq!(steps.lock().unwrap()[..], expected);

    steps.lock().unwrap().clear();
    found.sort_by_key(|found| found.bytes);
    linux::clean(&wsl, "Ubuntu", &found, &progress).unwrap();
    // The logs are a quarter of what is deleted.
    let steps: Vec<_> = steps.lock().unwrap().iter().map(|(_, done)| *done).collect();
    assert_eq!(steps[1..], [Some(25.0), Some(25.0), Some(100.0)]);
}

#[test]
fn cleaning_up_windows_ends_at_all_of_it() {
    let root = temporary("progress");
    let folders = Folders { local: root.join("local"), home: root.join("home"), temporary: root.join("temp") };
    write(&root, "local/npm-cache/_cacache/a", 3000);
    let progress = Progress::default();
    let mut found = windows::find(&folders, &progress);
    assert_eq!(progress.step().done, Some(1.0));
    found.retain(|found| found.kind.id == "npm");
    windows::clean(&folders, &found, &progress);
    assert_eq!((progress.step().text.as_str(), progress.step().done), ("Deleting: npm cache", Some(1.0)));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_error_leaves_out_what_was_reported_before() {
    for (output, expected) in [
        ("now npm\nfound npm 5\nThe disk is damaged.\n", "The disk is damaged."),
        ("now npm\n", "The cleanup of Ubuntu stopped before it was done."),
    ] {
        let (wsl, _) = wsl(move |_, _| support::failed(output));
        assert_eq!(linux::find(&wsl, "Ubuntu", &Progress::default()).err().unwrap(), expected);
    }
}
