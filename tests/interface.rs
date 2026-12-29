//! Clicks through the interface, with a stand-in for WSL.

mod support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use devpilot::platform::Storage;
use devpilot::preferences::{Preferences, StartupWindow};
use devpilot::ui::App;
use eframe::egui::accesskit::Role::{Button, CheckBox, MultilineTextInput, Tab, TextInput};
use eframe::egui::accesskit::Toggled;
use eframe::egui::{Key, Modifiers, Vec2, ViewportEvent, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use support::{failed, ok, wsl, wsl_with_disks, wsl_with_distros};

const LIST: &str = "  NAME      STATE           VERSION\n\
                    * Ubuntu    Running         2\n\
                    \x20 Debian    Stopped         2\n";

type Calls = Arc<Mutex<Vec<String>>>;

fn app(answer: impl Fn(&[&str], &str) -> devpilot::wsl::Output + Send + Sync + 'static) -> (Harness<'static>, Calls) {
    sized_app(vec2(1100.0, 760.0), answer)
}

/// The smallest window there can be.
const SMALL: Vec2 = vec2(760.0, 480.0);

fn sized_app(
    size: Vec2,
    answer: impl Fn(&[&str], &str) -> devpilot::wsl::Output + Send + Sync + 'static,
) -> (Harness<'static>, Calls) {
    let (wsl, calls) = wsl(answer);
    let mut app = App::new(wsl, None, None);
    let harness = Harness::builder().with_size(size).build_ui(move |ui| app.show(ui));
    (harness, calls)
}

/// Runs the interface until something is true, as answers arrive from worker threads. On Windows some
/// come from the real winget and PowerShell, which can take a while to start.
fn wait(harness: &mut Harness, what: &str, condition: impl Fn(&Harness) -> bool) {
    let end = Instant::now() + Duration::from_secs(90);
    while !condition(harness) {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        thread::sleep(Duration::from_millis(5));
        harness.step();
    }
    harness.step();
}

fn wait_for(harness: &mut Harness, label: &str) {
    wait(harness, label, |h| h.query_all_by_label_contains(label).next().is_some());
}

fn called(calls: &Calls, call: &str) -> bool {
    calls.lock().unwrap().iter().any(|c| c == call)
}

#[test]
fn shows_the_installed_distributions() {
    let (mut harness, _) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Debian, stopped, WSL 2");
    wait_for(&mut harness, "Ubuntu, running, WSL 2, default");
}

#[test]
fn each_distribution_has_its_own_buttons() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    // Debian's menu, while Ubuntu is the selected one.
    choose_more(&mut harness, "Debian", "Set as Default");
    wait(&mut harness, "the command", |_| called(&calls, "--set-default Debian"));
    wait(&mut harness, "the end of it", |h| {
        h.query_by_label("Stop Ubuntu").is_some_and(|b| !b.accesskit_node().is_disabled())
    });
    harness.get_by_label("Stop Ubuntu").click();
    wait(&mut harness, "the stop command", |_| called(&calls, "--terminate Ubuntu"));
}

#[test]
fn restart_asks_first() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");

    choose_more(&mut harness, "Ubuntu", "Restart");
    wait_for(&mut harness, "Restart Ubuntu?");
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(!called(&calls, "--terminate Ubuntu"));

    choose_more(&mut harness, "Ubuntu", "Restart");
    wait_for(&mut harness, "Restart Ubuntu?");
    harness.get_by_label("Restart Ubuntu").click();
    wait(&mut harness, "the stop command", |_| called(&calls, "--terminate Ubuntu"));
}

#[test]
fn a_failed_action_shows_what_wsl_said() {
    let (mut harness, _) =
        app(|args, _| if args[0] == "--terminate" { failed("Catastrophic failure") } else { ok(LIST) });
    wait_for(&mut harness, "Ubuntu, running");
    harness.get_by_label("Stop Ubuntu").click();
    wait_for(&mut harness, "Catastrophic failure");
}

#[test]
fn the_palette_runs_the_best_match() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Debian, stopped");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    harness.run_steps(3);
    harness.get_by_role(TextInput).type_text("sdefdeb");
    harness.run_steps(2);
    harness.key_press(Key::Enter);

    wait(&mut harness, "the command", |_| called(&calls, "--set-default Debian"));
}

#[test]
fn usage_is_only_measured_while_its_page_is_open() {
    let (mut harness, calls) =
        app(|args, _| if args[0] == "--list" { ok(LIST) } else { ok("procs 42\nrss 1048576\ndf 100 50 50\n") });
    wait_for(&mut harness, "Ubuntu, running");
    assert!(!calls.lock().unwrap().iter().any(|c| c.contains("sh -s")));

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num3);
    wait_for(&mut harness, "42");
    assert!(calls.lock().unwrap().iter().any(|c| c.contains("--distribution Ubuntu --user root --exec sh -s")));
}

#[test]
fn says_so_when_wsl_is_not_installed() {
    let (mut harness, _) = app(|_, _| failed(""));
    wait_for(&mut harness, "WSL is not installed");
}

fn choose_more(harness: &mut Harness, name: &str, action: &str) {
    harness.get_by_label(&format!("More actions for {name}")).click();
    wait_for(harness, action);
    harness.get_by_label(action).click();
    harness.run_steps(2);
}

#[test]
fn unregister_asks_first() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Ubuntu", "Unregister...");
    wait_for(&mut harness, "permanently DELETES");
    assert!(!called(&calls, "--unregister Ubuntu"));
    harness.get_by_label("Delete Ubuntu").click();
    wait(&mut harness, "the command", |_| called(&calls, "--unregister Ubuntu"));
}

#[test]
fn a_clone_needs_a_free_name() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Ubuntu", "Clone...");
    let name = harness.get_by_role(TextInput);
    assert_eq!(name.value().as_deref(), Some("Ubuntu-copy"));
    name.focus();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.step();
    harness.get_by_role(TextInput).type_text("debian");
    harness.run_steps(2);
    harness.get_by_label("Clone").click();
    wait_for(&mut harness, "already exists");
    assert!(!calls.lock().unwrap().iter().any(|c| c.starts_with("--export")));
}

#[test]
fn mounts_are_listed_and_unmounted() {
    let mounts = "C:\\134Work /home/dev/work drvfs rw 0 0\n--- wsl.conf ---\n--- fstab ---\n";
    let (mut harness, calls) = app(move |args, script| match args {
        ["--list", ..] => ok(LIST),
        _ if script.contains("/proc/mounts\necho") => ok(mounts),
        _ if script.contains("id -g") => ok("1000\n1000\n/home/dev\n"),
        _ if script.contains("umount \"$1\"") => {
            assert!(script.contains("set -- '/home/dev/work'"), "{script}");
            failed("target is busy")
        }
        _ => ok(""),
    });
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Ubuntu", "Folder Mounts...");
    wait_for(&mut harness, r"C:\Work at /home/dev/work");
    harness.get_by_label(r"C:\Work at /home/dev/work").click();
    harness.run_steps(2);
    harness.get_by_label("Unmount").click();
    wait_for(&mut harness, "target is busy");
    assert!(calls.lock().unwrap().iter().any(|c| c.contains("--distribution Ubuntu --exec sh -s")));
}

#[test]
fn settings_are_saved_in_the_distribution() {
    let saved: Calls = Arc::default();
    let copy = saved.clone();
    let (mut harness, _) = app(move |args, script| match args {
        ["--list", ..] => ok(LIST),
        _ if script.contains("current ---") => ok("dev\nroot\n--- current ---\ndev\n"),
        _ if script.starts_with("cat /etc/wsl.conf") => ok("[boot]\nsystemd=true\n"),
        _ => {
            copy.lock().unwrap().push(script.into());
            ok("")
        }
    });
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Ubuntu", "Settings...");
    wait_for(&mut harness, "Startup command");
    harness.get_by_label("Startup command").focus();
    harness.step();
    harness.get_by_label("Startup command").type_text("service cron start");
    harness.run_steps(2);

    // Closing asks what to do with the change.
    harness.get_by_label("Close").click();
    wait_for(&mut harness, "Save your changes?");
    harness.get_by_label("Save and Close").click();
    wait_for(&mut harness, "Restart Ubuntu to apply");
    let expected = "set -- '[boot]\nsystemd=true\ncommand=service cron start\n'";
    assert!(saved.lock().unwrap().iter().any(|script| script.starts_with(expected)), "{saved:?}");
    assert!(harness.query_by_label("Startup command").is_none());
}

const TOOLS: &str = "pm|apt-get\nos|Ubuntu 26.04 LTS\nsystemd|yes\ntool|git|/usr/bin/git|git version 2.53.0\n";

#[test]
fn a_tool_is_installed_in_a_distribution() {
    let (mut harness, calls) = app(|args, stdin| match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("apt-get install -y gh") => ok("Setting up gh...\nDone.\n"),
        _ if stdin.contains("os-release") => ok(TOOLS),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num6);
    // What winget finds, if there is one, depends on the PC.
    wait(&mut harness, "the end of the check", |h| {
        h.query_by_value("Windows (winget)").is_some() && h.query_by_label("Checking installed tools...").is_none()
    });
    harness.get_by_value("Windows (winget)").click();
    wait_for(&mut harness, "Debian");
    harness.get_by_label("Ubuntu").click();

    wait_for(&mut harness, "Ubuntu 26.04 LTS");
    wait_for(&mut harness, "Git, installed");
    harness.get_by_label("Install GitHub CLI").click();
    wait_for(&mut harness, "GitHub CLI was installed on Ubuntu.");
    wait_for(&mut harness, "Setting up gh...");
    assert!(called(&calls, "--distribution Ubuntu --user root --exec sh -s -- dev"));

    // Docker Engine is easily the wrong choice, so it asks first.
    harness.get_by_label("Hide").click();
    wait_for(&mut harness, "Docker, not installed");
    harness.get_by_label("Install Docker").click();
    wait_for(&mut harness, "Install Docker Engine in Ubuntu?");
}

#[test]
fn a_host_is_added_to_the_chosen_ssh_config() {
    let folder = std::env::temp_dir().join(format!("devpilot-ui-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (config, settings) = (folder.join("config"), folder.join("settings.json"));
    std::fs::write(&config, "Host web\n    HostName 10.0.0.1\n").unwrap();
    let preferences =
        Preferences { ssh_config: Some(config.clone()), start_page: Some("SSH".into()), ..Default::default() };
    preferences.save(Some(&settings)).unwrap();

    let (wsl, _) = wsl(|_, _| ok(LIST));
    let mut app = App::new(wsl, Some(settings), None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    wait_for(&mut harness, "web");
    harness.get_by_label("Add Host...").click();
    wait_for(&mut harness, "Address (HostName)");
    let fill = |harness: &mut Harness, label: &str, text: &str| {
        harness.get_by_role_and_label(TextInput, label).focus();
        harness.run_steps(2);
        harness.get_by_role_and_label(TextInput, label).type_text(text);
        harness.run_steps(2);
    };
    fill(&mut harness, "Host", "web");
    fill(&mut harness, "Address (HostName)", "10.0.0.2");
    harness.get_by_label("Save").click();
    wait_for(&mut harness, "Another host is already called");
    fill(&mut harness, "Host", "2");
    harness.get_by_label("Save").click();
    wait_for(&mut harness, "Added web2.");

    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(text, "Host web\n    HostName 10.0.0.1\n\nHost web2\n    HostName 10.0.0.2\n");
}

#[test]
fn remote_access_says_what_is_missing() {
    let (mut harness, calls) = app(|args, stdin| match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("pgrep -x sshd") => ok("pm|apt-get\nsystemd|yes\nsshd|no\nsshrunning|no\n"),
        _ if stdin.contains("openssh-server") => ok("SSH server is listening on port 2022.\n"),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    wait_for(&mut harness, "Turn on the SSH server");
    wait_for(&mut harness, "Not set up");
    harness.get_by_label("Set Up SSH Server").click();
    wait_for(&mut harness, "The SSH server in Ubuntu is running on port 2022.");
    assert!(called(&calls, "--distribution Ubuntu --user root --exec sh -s --"));
}

#[test]
fn settings_are_applied_at_once() {
    let (mut harness, _) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    wait_for(&mut harness, "Show the sidebar as icons only");
    wait_for(&mut harness, "1 of 2 running");
    harness.get_by_role_and_label(CheckBox, "Show the sidebar as icons only").click();
    wait(&mut harness, "a narrow sidebar", |h| h.query_all_by_value("WSL").next().is_none());

    harness.get_by_label("Check Now").scroll_to_me();
    harness.run_steps(5);
    harness.get_by_label("Check Now").click();
    wait_for(&mut harness, "Updates are off");
}

#[test]
fn shutting_down_does_not_start_the_distribution_again() {
    let (mut harness, calls) = app(|args, stdin| match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("pgrep -x sshd") => ok("pm|apt-get\nsystemd|yes\nsshd|no\nsshrunning|no\n"),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    wait_for(&mut harness, "Not set up");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    harness.run_steps(3);
    harness.get_by_role(TextInput).type_text("shutdown");
    harness.run_steps(2);
    harness.key_press(Key::Enter);
    wait_for(&mut harness, "Shut down WSL?");
    harness.get_by_label("Shut down").click();
    wait(&mut harness, "the list after it", |_| {
        let calls = calls.lock().unwrap();
        let down = calls.iter().position(|call| call == "--shutdown");
        down.is_some_and(|down| calls[down..].iter().any(|call| call.starts_with("--list")))
    });
    thread::sleep(Duration::from_millis(100));
    harness.run_steps(3);
    let calls = calls.lock().unwrap();
    let down = calls.iter().position(|call| call == "--shutdown").unwrap();
    assert!(!calls[down..].iter().any(|call| call.contains("--distribution")), "{calls:?}");
}

#[test]
fn remote_access_leaves_docker_desktop_alone() {
    const DOCKER: &str = "  NAME              STATE     VERSION\n\
                          * docker-desktop    Running   2\n\
                          \x20 Debian            Stopped   2\n";
    let (mut harness, calls) = app(|args, stdin| match args {
        ["--list", ..] => ok(DOCKER),
        _ if stdin.contains("pgrep -x sshd") => ok("pm|apt-get\nsystemd|yes\nsshd|no\nsshrunning|no\n"),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "docker-desktop, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    wait_for(&mut harness, "Not set up");
    let calls = calls.lock().unwrap();
    assert!(calls.iter().any(|call| call.contains("--distribution Debian")), "{calls:?}");
    assert!(!calls.iter().any(|call| call.contains("docker-desktop")), "{calls:?}");
}

#[test]
fn of_two_hosts_with_one_name_the_clicked_one_is_deleted() {
    let folder = std::env::temp_dir().join(format!("devpilot-same-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (config, settings) = (folder.join("config"), folder.join("settings.json"));
    std::fs::write(&config, "Host web\n    User first\n\nHost web\n    User second\n").unwrap();
    let preferences =
        Preferences { ssh_config: Some(config.clone()), start_page: Some("SSH".into()), ..Default::default() };
    preferences.save(Some(&settings)).unwrap();

    let (wsl, _) = wsl(|_, _| ok(LIST));
    let mut app = App::new(wsl, Some(settings), None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    wait_for(&mut harness, "web");
    harness.get_all_by_label("More actions for web").last().unwrap().click();
    harness.run_steps(2);
    harness.get_by_label("Delete...").click();
    wait_for(&mut harness, "Delete web from the SSH config?");
    harness.get_by_label("Delete Host").click();
    wait_for(&mut harness, "Deleted web.");

    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(text, "Host web\n    User first\n");
}

#[test]
fn a_key_form_stays_open_while_something_else_runs() {
    let (mut harness, _) = app(|args, _| {
        if args[0] == "--terminate" {
            thread::sleep(Duration::from_secs(3));
        }
        ok(LIST)
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num8);
    wait_for(&mut harness, "Generate Key...");
    harness.get_by_label("Generate Key...").click();
    wait_for(&mut harness, "Generate an SSH key");
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);

    harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    harness.run_steps(3);
    harness.get_by_role(TextInput).type_text("stopubuntu");
    harness.run_steps(2);
    harness.key_press(Key::Enter);
    wait_for(&mut harness, "Stopping Ubuntu...");
    harness.get_by_label("Generate Key...").click();
    wait_for(&mut harness, "Generate an SSH key");
    harness.get_by_role_and_label(TextInput, "File name").focus();
    harness.run_steps(2);
    harness.get_by_role_and_label(TextInput, "File name").type_text("-devpilot-test-never-made");
    harness.run_steps(2);
    harness.get_by_label("Generate").click();
    wait_for(&mut harness, "DevPilot is still working");
}

#[test]
fn the_buttons_of_a_form_fit_in_a_small_window() {
    let (mut harness, _) = sized_app(SMALL, |_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num8);
    wait_for(&mut harness, "Generate Key...");
    harness.get_by_label("Generate Key...").click();
    wait_for(&mut harness, "Generate an SSH key");
    harness.run_steps(3);
    let button = harness.get_by_label("Generate").rect();
    assert!(button.bottom() < SMALL.y - 20.0, "{button:?}");
}

#[test]
fn the_keyboard_scrolls_to_the_selected_distribution() {
    let rows: String = (0..10).map(|number| format!("  D{number}  Stopped  2\n")).collect();
    let (mut harness, _) = sized_app(SMALL, move |_, _| ok(&format!("  NAME  STATE  VERSION\n{rows}")));
    wait_for(&mut harness, "D9, stopped");
    assert!(harness.get_by_label("D9, stopped, WSL 2").rect().top() > SMALL.y);
    for _ in 0..9 {
        harness.key_press(Key::ArrowDown);
        harness.run_steps(2);
    }
    harness.run_steps(60);
    let last = harness.get_by_label("D9, stopped, WSL 2").rect();
    assert!(last.bottom() <= SMALL.y, "{last:?}");
}

#[test]
fn the_import_folder_can_be_cleared() {
    let (mut harness, _) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    harness.get_by_label("Manage WSL").click();
    wait_for(&mut harness, "Import...");
    harness.get_by_label("Import...").click();
    wait_for(&mut harness, "Store it in");
    harness.get_by_role_and_label(TextInput, "Store it in").focus();
    harness.run_steps(2);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.step();
    harness.key_press(Key::Delete);
    harness.run_steps(3);
    let folder = harness.get_by_role_and_label(TextInput, "Store it in").value();
    assert_eq!(folder.unwrap_or_default(), "");
}

#[test]
fn closing_asks_first_while_something_runs() {
    let (mut harness, _) = app(|args, _| {
        if args[0] == "--terminate" {
            thread::sleep(Duration::from_secs(1));
        }
        ok(LIST)
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.get_by_label("Stop Ubuntu").click();
    wait_for(&mut harness, "Stopping Ubuntu...");
    harness.input_mut().viewports.get_mut(&ViewportId::ROOT).unwrap().events.push(ViewportEvent::Close);
    wait_for(&mut harness, "Exit DevPilot?");
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Exit DevPilot?").is_none());
}

#[test]
fn a_distribution_that_runs_already_is_kept_running_too() {
    let (mut harness, calls) = app(|args, stdin| match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("pgrep -x sshd") => ok("pm|apt-get\nsystemd|yes\nsshd|no\nsshrunning|no\n"),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    wait_for(&mut harness, "Not set up");
    harness.get_by_role_and_label(CheckBox, "Keep Ubuntu running").click();
    harness.run_steps(3);
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end && !called(&calls, "--distribution Ubuntu --exec sleep infinity") {
        thread::sleep(Duration::from_millis(5));
        harness.step();
    }
    assert!(called(&calls, "--distribution Ubuntu --exec sleep infinity"), "{:?}", calls.lock().unwrap());
}

#[test]
fn remote_access_does_not_claim_a_port_it_could_not_read() {
    let (mut harness, _) = app(|args, stdin| match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("pgrep -x sshd") => ok("pm|apt-get\nsystemd|yes\nsshd|yes\nsshrunning|yes\nsshport|\n"),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    wait_for(&mut harness, "Repair and Restart");
    assert!(harness.query_by_label_contains("Running on port 2022 ·").is_none());
}

#[test]
fn an_open_menu_keeps_the_keyboard() {
    let (mut harness, _) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    let selected = |h: &Harness| h.get_by_label("Ubuntu, running, WSL 2, default").accesskit_node().toggled();
    harness.run_steps(3);
    assert_eq!(selected(&harness), Some(Toggled::True));
    harness.get_by_label("More actions for Ubuntu").click();
    wait_for(&mut harness, "Restart");
    harness.key_press(Key::ArrowDown);
    harness.run_steps(3);
    assert_eq!(selected(&harness), Some(Toggled::True));
}

#[test]
fn refresh_asks_again_what_can_be_installed() {
    const ONLINE: &str = "Install one of these:\n\nNAME      FRIENDLY NAME\nNew       New\n";
    let (mut harness, calls) = app(|args, _| ok(if args.contains(&"--online") { ONLINE } else { LIST }));
    let asked = |calls: &Calls| calls.lock().unwrap().iter().filter(|call| *call == "--list --online").count();
    wait_for(&mut harness, "Debian, stopped");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num2);
    wait_for(&mut harness, "Install New");
    assert_eq!(asked(&calls), 1);
    harness.key_press(Key::F5);
    harness.run_steps(3);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(asked(&calls), 2);
}

#[test]
fn a_duplicated_host_has_all_options() {
    let folder = std::env::temp_dir().join(format!("devpilot-duplicate-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (config, settings) = (folder.join("config"), folder.join("settings.json"));
    let host =
        "    HostName 10.0.0.1\n    LocalForward 8080 localhost:80\n    IdentityFile ~/a\n    IdentityFile ~/b\n";
    std::fs::write(&config, format!("# The web server\nHost web\n{host}\nHost *\n    User me\n")).unwrap();
    let preferences =
        Preferences { ssh_config: Some(config.clone()), start_page: Some("SSH".into()), ..Default::default() };
    preferences.save(Some(&settings)).unwrap();

    let (wsl, _) = wsl(|_, _| ok(LIST));
    let mut app = App::new(wsl, Some(settings), None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    wait_for(&mut harness, "web");
    choose_more(&mut harness, "web", "Duplicate...");
    wait_for(&mut harness, "Address (HostName)");
    harness.get_by_label("Save").click();
    wait_for(&mut harness, "Added web-copy.");

    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(text, format!("# The web server\nHost web\n{host}\nHost web-copy\n{host}\nHost *\n    User me\n"));
}

#[test]
fn distributions_to_keep_running_are_kept_from_the_start() {
    let settings = std::env::temp_dir().join(format!("devpilot-keep-{}.json", std::process::id()));
    Preferences { keep_running: vec!["Ubuntu".into()], ..Default::default() }.save(Some(&settings)).unwrap();
    let (wsl, calls) = wsl(|_, _| ok(LIST));
    let mut app = App::new(wsl, Some(settings.clone()), None);
    let mut started = false;
    let mut harness = Harness::builder().build_ui(move |ui| {
        if !std::mem::replace(&mut started, true) {
            app.start(ui.ctx(), StartupWindow::Open, false);
        }
        app.show(ui);
    });
    // It runs already, but only as long as a program in it does.
    wait(&mut harness, "the start", |_| called(&calls, "--distribution Ubuntu --exec sleep infinity"));
    std::fs::remove_file(settings).unwrap();
}

#[test]
fn a_short_message_is_seen_while_something_runs() {
    let finish = Arc::new(AtomicBool::new(false));
    let finished = finish.clone();
    let (mut harness, _) = app(move |args, stdin| match args {
        ["--terminate", ..] => {
            while !finished.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
            }
            ok("")
        }
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("pgrep -x sshd") => ok(CONNECTED),
        _ => ok("dev\n"),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.get_by_label("Stop Ubuntu").click();
    wait_for(&mut harness, "Stopping Ubuntu...");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num5);
    wait_for(&mut harness, "Copy ssh dev@pc");
    harness.get_by_label("Copy ssh dev@pc").scroll_to_me();
    harness.run_steps(5);
    harness.get_by_label("Copy ssh dev@pc").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Copied: ssh dev@pc").is_some());
    // Then the work is shown again.
    wait(&mut harness, "the end of the message", |h| h.query_by_label("Copied: ssh dev@pc").is_none());
    assert!(harness.query_by_label("Stopping Ubuntu...").is_some());
    finish.store(true, Ordering::Relaxed);
}

const CONNECTED: &str = "pm|apt-get\nsystemd|yes\nsshd|no\nsshrunning|no\ntailscale|yes\n--- tailscale ---\n\
                         {\"BackendState\": \"Running\", \"Self\": {\"DNSName\": \"pc.tail.ts.net.\"}}\n";

const GB: u64 = 1 << 30;

/// The Storage page with a disk file of 60 GB that has 1 GB of files and shrinks to 20 GB.
fn storage_page(version: &'static str, in_use: bool) -> (Harness<'static>, Calls) {
    let shrunk = Arc::new(AtomicBool::new(false));
    let is_shrunk = shrunk.clone();
    let is_down = AtomicBool::new(false);
    let answer = move |args: &[&str], stdin: &str| match args {
        ["--version"] => ok(version),
        ["--shutdown"] => {
            is_down.store(true, Ordering::Relaxed);
            ok("")
        }
        ["--manage", _, "--compact"] if in_use && !is_down.load(Ordering::Relaxed) => {
            failed("Error code: Wsl/ERROR_SHARING_VIOLATION")
        }
        ["--manage", _, "--compact"] => {
            shrunk.store(true, Ordering::Relaxed);
            ok("")
        }
        _ if stdin.contains("df ") => ok("1048576\n"),
        _ => ok(LIST),
    };
    let (wsl, calls) = wsl_with_disks(answer, move |_| Storage {
        disk_bytes: Some(if is_shrunk.load(Ordering::Relaxed) { 20 } else { 60 } * GB),
        ..Default::default()
    });
    let mut app = App::new(wsl, None, None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    wait_for(&mut harness, "Ubuntu, 60.0 GB");
    (harness, calls)
}

#[test]
fn a_disk_is_shrunk_after_a_question() {
    let (mut harness, calls) = storage_page("WSL version: 3.0.1.0\n", false);
    wait_for(&mut harness, "About 59.0 GB to get back");
    wait_for(&mut harness, "start it to see how much can come back");
    harness.get_by_label("Shrink Ubuntu").click();
    wait_for(&mut harness, "Shrink the disk of Ubuntu?");
    assert!(!called(&calls, "--terminate Ubuntu"));
    harness.get_by_label("Stop and Shrink").click();
    wait_for(&mut harness, "Windows got 40.0 GB back from Ubuntu.");
    wait_for(&mut harness, "Ubuntu, 20.0 GB");
}

#[test]
fn shutting_down_for_a_disk_in_use_is_asked_first() {
    let (mut harness, calls) = storage_page("WSL version: 3.0.1.0\n", true);
    harness.get_by_label("Shrink Ubuntu").click();
    wait_for(&mut harness, "Stop and Shrink");
    harness.get_by_label("Stop and Shrink").click();
    wait_for(&mut harness, "Shut down WSL and try again?");
    assert!(!called(&calls, "--shutdown"));
    harness.get_by_label("Shut Down and Shrink").click();
    wait_for(&mut harness, "Windows got 40.0 GB back from Ubuntu.");
}

#[test]
fn an_old_wsl_has_to_be_updated_to_shrink() {
    let (harness, _) = storage_page("WSL version: 2.7.0.0\n", false);
    assert!(harness.get_by_label("Shrink Ubuntu").accesskit_node().is_disabled());
    assert!(harness.query_by_label("Your version of WSL cannot shrink disk files yet.").is_some());
    assert!(harness.query_by_label("Update WSL").is_some());
}

#[test]
fn cleaning_up_asks_first_and_then_shrinks() {
    let (mut harness, calls) = app(|args, _| match args {
        ["--version"] => ok("WSL version: 3.0.1.0\n"),
        ["--list", ..] => ok(LIST),
        _ if args.contains(&"measure") && args.contains(&"root") => ok("docker Images|2GB (100%)\n"),
        _ if args.contains(&"measure") => ok("found npm 3145728\nfolder npm /home/me/.npm/_cacache\n\
                                              item npm 3000000 /home/me/.npm/_cacache/content-v2\n"),
        _ => ok(""),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    wait_for(&mut harness, "Clean up Ubuntu");
    harness.get_by_label("Clean up Ubuntu").click();
    // What cannot be downloaded again so easily is not chosen.
    wait_for(&mut harness, "3.0 GB chosen");
    let is_chosen = |h: &Harness, title| h.get_by_role_and_label(CheckBox, title).accesskit_node().toggled();
    assert_eq!(is_chosen(&harness, "npm cache"), Some(Toggled::True));
    assert_eq!(is_chosen(&harness, "Unused Docker images"), Some(Toggled::False));

    // What is risky says so at once, and everything shows what is deleted.
    assert!(harness.query_by_label_contains("is gone for good").is_some());
    assert!(harness.query_by_label_contains("/home/me/.npm/_cacache").is_none());
    harness.run_steps(5);
    harness.get_by_label("Details of npm cache").click();
    wait_for(&mut harness, "Everything in /home/me/.npm/_cacache");
    assert!(harness.query_by_label("content-v2").is_some());
    // The dialog moves when it grows.
    harness.run_steps(5);
    harness.get_by_role_and_label(CheckBox, "Unused Docker images").click();
    harness.run_steps(3);
    harness.get_by_label("Clean Up").click();
    harness.run_steps(5);
    assert!(harness.query_by_label_contains("Unused Docker images: All images without a container").is_some());
    harness.get_all_by_label("Cancel").last().unwrap().click();
    harness.run_steps(3);
    harness.get_by_role_and_label(CheckBox, "Unused Docker images").click();
    harness.run_steps(3);

    harness.get_by_label("Clean Up and Shrink").click();
    wait_for(&mut harness, "Delete 3.0 GB from Ubuntu?");
    assert!(!calls.lock().unwrap().iter().any(|call| call.contains("clean")));
    harness.get_by_label("Delete and Shrink").click();
    wait(&mut harness, "the shrinking", |_| called(&calls, "--manage Ubuntu --compact"));
    let calls = calls.lock().unwrap();
    let cleaned = calls.iter().position(|call| call.ends_with("clean npm")).unwrap();
    assert!(cleaned < calls.iter().position(|call| call == "--terminate Ubuntu").unwrap());
    assert!(!calls.iter().any(|call| call.contains("clean docker")));
    drop(calls);
    wait_for(&mut harness, "Nothing was freed in Ubuntu. The disk file of Ubuntu is already as small as it can be.");
}

/// The explorer with the result of a scanned folder: videos/film.mp4 has 4 MB, backup.zip 2 MB.
fn explorer(name: &str) -> (Harness<'static>, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("devpilot-ui-{name}-{}", std::process::id()));
    std::fs::create_dir_all(root.join("videos")).unwrap();
    std::fs::write(root.join("videos/film.mp4"), vec![7; 4 << 20]).unwrap();
    std::fs::write(root.join("backup.zip"), vec![7; 2 << 20]).unwrap();

    let (mut harness, _) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    harness.run_steps(3);
    harness.get_by_label("Explore").click();
    harness.run_steps(3);
    harness.get_by_role(TextInput).focus();
    harness.run_steps(2);
    harness.get_by_role(TextInput).type_text(&root.to_string_lossy());
    harness.run_steps(2);
    harness.get_by_label("Scan the folder").click();
    wait_for(&mut harness, "videos, folder, 4 MB");
    (harness, root)
}

#[test]
fn the_explorer_shows_what_fills_a_folder() {
    let (mut harness, root) = explorer("explore");
    assert!(harness.query_by_label("backup.zip, 2 MB").is_some());
    harness.get_by_label("videos, folder, 4 MB").click();
    harness.run_steps(2);
    harness.get_by_label("Open the selected folder").click();
    wait_for(&mut harness, "film.mp4, 4 MB");
    assert!(harness.query_by_label("backup.zip, 2 MB").is_none());
    harness.get_by_label("Largest Files").click();
    wait_for(&mut harness, "backup.zip, 2 MB, in ");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deleting_from_the_explorer_asks_first() {
    let (mut harness, root) = explorer("delete");
    assert!(harness.get_by_label("Delete...").accesskit_node().is_disabled());
    harness.get_by_label("backup.zip, 2 MB").click();
    harness.run_steps(2);
    harness.get_by_label("Delete...").click();
    wait_for(&mut harness, "Delete backup.zip (2 MB)?");
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(root.join("backup.zip").exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_distribution_can_be_explored_but_not_changed() {
    let (mut harness, _) = app(|args, stdin| match args {
        _ if stdin.contains("du -akx") => ok("f 3072 /home/film.mp4\nd 3072 /home\nd 3072 /\n"),
        _ => ok(LIST),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    harness.run_steps(3);
    harness.get_by_label("Explore").click();
    wait_for(&mut harness, "Scan Ubuntu");
    // Scanning would start Debian.
    assert!(harness.query_by_label("Scan Debian").is_none());
    harness.get_by_label("Scan Ubuntu").click();
    wait_for(&mut harness, "home, folder, 3 MB");
    assert!(harness.query_by_label("Show in File Explorer").is_some());
    assert!(harness.query_by_label("Delete...").is_none());
}

#[test]
fn windows_can_be_cleaned_up_when_wsl_does_not_answer() {
    let (wsl, _) = wsl_with_disks(|_, _| failed("The service does not answer."), |_| Storage::default());
    let mut app = App::new(wsl, None, None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    harness.run_steps(3);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    harness.run_steps(5);
    assert!(harness.query_by_label("Clean up Windows").is_some());
}

#[test]
fn a_page_that_starts_a_distribution_waits_until_the_window_is_seen() {
    let settings = std::env::temp_dir().join(format!("devpilot-unseen-{}.json", std::process::id()));
    Preferences { start_page: Some("Remote Access".into()), ..Default::default() }.save(Some(&settings)).unwrap();
    let (wsl, calls) = wsl(|args, stdin| match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("pgrep -x sshd") => ok("pm|apt-get\nsystemd|yes\nsshd|no\nsshrunning|no\n"),
        _ => ok("dev\n"),
    });
    let mut app = App::new(wsl, Some(settings.clone()), None);
    let mut started = false;
    let mut harness = Harness::builder().build_ui(move |ui| {
        if !std::mem::replace(&mut started, true) {
            app.start(ui.ctx(), StartupWindow::Minimized, false);
        }
        app.show(ui);
    });
    wait(&mut harness, "the list", |_| called(&calls, "--list --verbose"));
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(10));
        harness.step();
    }
    assert!(!calls.lock().unwrap().iter().any(|call| call.contains("--distribution")), "{:?}", calls.lock().unwrap());

    harness.input_mut().viewports.get_mut(&ViewportId::ROOT).unwrap().focused = Some(true);
    wait_for(&mut harness, "Not set up");
    std::fs::remove_file(settings).unwrap();
}

#[test]
fn a_distribution_that_is_kept_running_is_started_again_after_a_conversion() {
    let settings = std::env::temp_dir().join(format!("devpilot-again-{}.json", std::process::id()));
    Preferences { keep_running: vec!["Ubuntu".into()], ..Default::default() }.save(Some(&settings)).unwrap();
    let (wsl, calls) = wsl(|_, _| ok(LIST));
    let mut app = App::new(wsl, Some(settings.clone()), None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Ubuntu", "Convert to WSL 1");
    wait_for(&mut harness, "Convert Ubuntu to WSL 1?");
    harness.get_by_label("Convert Ubuntu").click();
    wait_for(&mut harness, "Ubuntu uses WSL 1");
    let calls = calls.lock().unwrap();
    let converted = calls.iter().position(|call| call == "--set-version Ubuntu 1").unwrap();
    assert!(calls[converted..].iter().any(|call| call.contains("sleep infinity")), "{calls:?}");
    std::fs::remove_file(settings).unwrap();
}

#[test]
fn a_restarted_distribution_starts_also_when_another_one_does_not() {
    const BOTH: &str = "  NAME      STATE           VERSION\n\
                        * Ubuntu    Running         2\n\
                        \x20 Debian    Running         2\n";
    let folder = std::env::temp_dir().join(format!("devpilot-restart-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let settings = folder.join("settings.json");
    Preferences { keep_running: vec!["Debian".into()], ..Default::default() }.save(Some(&settings)).unwrap();
    let is_broken = AtomicBool::new(false);
    let (wsl, calls) = wsl_with_distros(move |args, _| match args {
        ["--shutdown"] => {
            is_broken.store(true, Ordering::Relaxed);
            ok("")
        }
        // Once, while Debian starts.
        ["--list", ..] if is_broken.swap(false, Ordering::Relaxed) => failed("Debian is damaged."),
        ["--list", ..] => ok(BOTH),
        _ => ok(""),
    });
    let mut app = App::new(wsl, Some(settings), Some(folder.join(".wslconfig")));
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Ubuntu", "Settings...");
    wait_for(&mut harness, "Config files");
    harness.run_steps(5);
    harness.get_by_label("Config files").click();
    harness.run_steps(3);
    harness.get_by_label(".wslconfig").click();
    harness.run_steps(3);
    let editor = harness.get_by_role(MultilineTextInput);
    editor.focus();
    editor.type_text("[wsl2]\nmemory=4GB\n");
    harness.run_steps(3);
    harness.get_by_label("Save and Restart").click();
    wait_for(&mut harness, "Restart WSL?");
    harness.get_by_label("Save and restart WSL").click();
    wait(&mut harness, "the start of Ubuntu", |_| called(&calls, "--distribution Ubuntu --exec sleep infinity"));
    assert!(called(&calls, "--distribution Debian --exec sleep infinity"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_running_task_shows_how_far_it_is() {
    let go_on = Arc::new(AtomicBool::new(false));
    let waits = go_on.clone();
    let (mut harness, _) = app(move |args, _| match args {
        ["--version"] => ok("WSL version: 3.0.1.0\n"),
        ["--list", ..] => ok(LIST),
        _ if args.contains(&"measure") && args.contains(&"root") => ok("now packages\nnow logs\n"),
        _ if args.contains(&"measure") => {
            while !waits.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
            ok("")
        }
        _ => ok(""),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num4);
    wait_for(&mut harness, "Clean up Ubuntu");
    harness.get_by_label("Clean up Ubuntu").click();
    wait(&mut harness, "the step", |h| h.query_by_label_contains("Looking at: Old logs").is_some());
    assert!(harness.query_by_label_contains("%").is_some());
    assert!(harness.query_by_label("Looking for files to clean up in Ubuntu...").is_some());
    go_on.store(true, Ordering::Relaxed);
    wait_for(&mut harness, "There is nothing worth cleaning up.");
    assert!(harness.query_by_label_contains("Looking at").is_none());
}

/// Ubuntu and Debian run after signing in, until they are stopped. Debian is kept running if `keep` says so.
fn after_signing_in(name: &str, keep: bool, countdown: Duration) -> (Harness<'static>, Calls) {
    let settings = std::env::temp_dir().join(format!("devpilot-off-{name}-{}.json", std::process::id()));
    let keep_running = if keep { vec!["Debian".into()] } else { Vec::new() };
    Preferences { keep_running, turn_wsl_off: true, ..Default::default() }.save(Some(&settings)).unwrap();
    let stopped = Mutex::new(Vec::new());
    let (wsl, calls) = wsl(move |args, _| {
        let mut stopped = stopped.lock().unwrap();
        if let ["--terminate", name] = args {
            stopped.push(name.to_string());
        }
        let state = |name: &str| if stopped.iter().any(|s| s == name) { "Stopped" } else { "Running" };
        match args {
            ["--list", ..] => {
                let (ubuntu, debian) = (state("Ubuntu"), state("Debian"));
                ok(&format!("  NAME STATE VERSION\n* Ubuntu {ubuntu} 2\n  Debian {debian} 2\n"))
            }
            _ => ok(""),
        }
    });
    let mut app = App::new(wsl, Some(settings.clone()), None);
    std::fs::remove_file(settings).unwrap();
    let mut started = false;
    let harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| {
        if !std::mem::replace(&mut started, true) {
            app.turn_wsl_off_after(ui.ctx(), Duration::from_millis(300), countdown);
        }
        app.show(ui);
    });
    (harness, calls)
}

#[test]
fn wsl_is_turned_off_after_the_countdown() {
    let (mut harness, calls) = after_signing_in("all", false, Duration::from_millis(500));
    wait_for(&mut harness, "WSL was turned off.");
    let calls = calls.lock().unwrap();
    let changes: Vec<_> = calls.iter().filter(|c| c.starts_with("--terminate") || *c == "--shutdown").collect();
    assert_eq!(changes, ["--terminate Ubuntu", "--terminate Debian", "--shutdown"]);
}

#[test]
fn a_distribution_that_is_kept_running_stays_on() {
    let (mut harness, calls) = after_signing_in("kept", true, Duration::from_secs(60));
    wait_for(&mut harness, "Running since Windows started: Ubuntu");
    harness.run_steps(5);
    harness.get_by_label("Turn Off Now").click();
    wait_for(&mut harness, "Stopped: Ubuntu. Another distribution still runs.");
    assert!(!called(&calls, "--terminate Debian") && !called(&calls, "--shutdown"));
}

#[test]
fn wsl_stays_on_when_the_user_wants_it() {
    let (mut harness, calls) = after_signing_in("wanted", false, Duration::from_millis(1500));
    wait_for(&mut harness, "Keep WSL On");
    harness.run_steps(5);
    harness.get_by_label("Keep WSL On").click();
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
        harness.step();
    }
    assert!(harness.query_by_label("Keep WSL On").is_none());
    assert!(!called(&calls, "--terminate Ubuntu") && !called(&calls, "--shutdown"));
}

#[test]
fn each_distribution_can_be_on_or_off_after_signing_in() {
    let (mut harness, calls) = after_signing_in("each", false, Duration::from_secs(60));
    wait_for(&mut harness, "Keep WSL On");
    harness.run_steps(5);
    harness.get_by_label("Keep WSL On").click();
    harness.run_steps(3);
    // It is chosen, but without DevPilot nothing is started or turned off, so it is shown as off.
    let choose = "Choose which distributions run after I sign in";
    let debian = "Run Debian after I sign in";
    assert!(harness.query_by_label(debian).is_none());
    harness.get_by_role_and_label(CheckBox, choose).click();
    wait_for(&mut harness, debian);
    assert!(!called(&calls, "--distribution Debian --exec sleep infinity"));
    harness.get_by_label(debian).click();
    wait(&mut harness, "the start", |_| called(&calls, "--distribution Debian --exec sleep infinity"));
    harness.run_steps(5);
    assert_eq!(harness.get_by_label(debian).accesskit_node().toggled(), Some(Toggled::True));

    harness.get_by_role_and_label(CheckBox, choose).click();
    harness.run_steps(5);
    assert!(harness.query_by_label(debian).is_none());
}

#[test]
fn the_buttons_of_a_distribution_say_what_they_do_when_the_mouse_is_over_them() {
    let (mut harness, _) = app(|args, _| if args[0] == "--list" { ok(LIST) } else { ok("") });
    wait_for(&mut harness, "Ubuntu, running");
    for name in ["Open Terminal in Ubuntu", "Stop Ubuntu"] {
        harness.get_by_role_and_label(Button, name).hover();
        wait(&mut harness, name, |harness| harness.query_all_by_label(name).count() == 2);
    }
}

const DOCKER: &str = r#"--- info ---
29.10.2|4|16868573184|Ubuntu 24.04.5 LTS
--- containers ---
{"Command":"\"nginx\"","ID":"f482b7ac","Image":"nginx:1.29","Mounts":"pgdata","Names":"web","Networks":"bridge","Ports":"0.0.0.0:8080->80/tcp","Status":"Up 5 minutes"}
{"Command":"\"job\"","ID":"3f6781ef","Image":"demo/app:1.0","Mounts":"","Names":"job","Networks":"none","Ports":"","Status":"Exited (3) 2 hours ago"}
--- stats ---
{"BlockIO":"0B / 0B","CPUPerc":"40.00%","ID":"f482b7ac","MemUsage":"120MiB / 15.71GiB","NetIO":"1.2kB / 3MB","PIDs":"7"}
--- networks ---
{"Driver":"bridge","ID":"05b2","Name":"bridge","Scope":"local"}
"#;
const DOCKER_SIZES: &str = r#"{"Active":"1","Reclaimable":"0B (0%)","Size":"5GB","TotalCount":"2","Type":"Local Volumes"}
{"Images":[{"Containers":"1","CreatedSince":"2 weeks ago","ID":"sha256:85","Repository":"nginx","Size":"190MB","Tag":"1.29"}],"Volumes":[{"Driver":"local","Links":"0","Name":"olddata","Size":"2GB"},{"Driver":"local","Links":"1","Name":"pgdata","Size":"5GB"}]}
"#;

fn docker_answer(args: &[&str], stdin: &str) -> devpilot::wsl::Output {
    match args {
        ["--list", ..] => ok(LIST),
        _ if stdin.contains("docker logs") => ok(&format!("ready\nid {}\n", args[args.len() - 1])),
        _ if stdin.contains("docker system df") => ok(DOCKER_SIZES),
        _ if stdin.contains("docker stats") => ok(DOCKER),
        _ => ok(""),
    }
}

#[test]
fn containers_volumes_and_logs_of_docker_are_shown() {
    let (mut harness, _) = app(docker_answer);
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "web, Up 5 minutes");
    wait_for(&mut harness, "job, Exited (3) 2 hours ago");
    assert!(harness.query_by_label_contains("pgdata").is_none());
    harness.get_by_role_and_label(Tab, "Volumes").click();
    wait_for(&mut harness, "pgdata, 4.7 GB, web");
    harness.get_by_role_and_label(Tab, "Containers").click();
    harness.run_steps(3);

    harness.get_by_role_and_label(Button, "Logs of web").click();
    wait_for(&mut harness, "id f482b7ac");
    harness.run_steps(5);
    harness.get_by_label("Close").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("id f482b7ac").is_none());
}

#[test]
fn a_stopped_distribution_is_only_asked_about_docker_after_a_click() {
    let (mut harness, calls) = app(|args, stdin| match args {
        ["--list", ..] => ok("  NAME STATE VERSION\n* Debian Stopped 2\n"),
        _ => docker_answer(args, stdin),
    });
    wait_for(&mut harness, "Debian, stopped");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "Debian is stopped");
    assert!(!calls.lock().unwrap().iter().any(|call| call.contains("--distribution")));
    harness.get_by_label("Start Debian").click();
    wait(&mut harness, "the start", |_| called(&calls, "--distribution Debian --exec sleep infinity"));
}

#[test]
fn unused_volumes_are_only_removed_when_chosen() {
    let removed = AtomicBool::new(false);
    let (mut harness, calls) = sized_app(vec2(1100.0, 1400.0), move |args, stdin| match args {
        _ if stdin.contains("docker \"$kind\" rm") => {
            removed.store(true, Ordering::Relaxed);
            ok("now olddata\nremoved olddata\n")
        }
        _ if stdin.contains("docker system df") && removed.load(Ordering::Relaxed) => {
            thread::sleep(Duration::from_secs(1));
            ok(DOCKER_SIZES)
        }
        _ => docker_answer(args, stdin),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "web, Up 5 minutes");
    harness.get_by_role_and_label(Tab, "Volumes").click();
    wait_for(&mut harness, "olddata, 1.9 GB, No container");
    assert!(harness.query_by_label("Remove pgdata").is_none());

    // Volumes hold data, so none of them is chosen beforehand.
    harness.get_by_label("Remove Unused...").click();
    wait_for(&mut harness, "Remove unused volumes from Ubuntu");
    assert!(harness.get_by_label("Remove").accesskit_node().is_disabled());
    harness.get_by_role_and_label(CheckBox, "olddata").click();
    harness.run_steps(3);
    harness.get_by_label("Remove").click();
    wait(&mut harness, "the command", |_| {
        called(&calls, "--distribution Ubuntu --user root --exec sh -s -- volume olddata")
    });
    wait_for(&mut harness, "Removed 1 volume from Ubuntu.");
    // The others stay in view while Docker measures again, which can take minutes.
    assert!(harness.query_by_label("pgdata, 4.7 GB, web").is_some());
    assert!(harness.query_by_label("olddata, 1.9 GB, No container").is_none());
}

#[test]
fn long_names_leave_the_buttons_in_the_window() {
    let name = "registry.example.com/".to_string() + &"a-long-name/".repeat(18);
    let sizes = DOCKER_SIZES.replace("olddata", &name);
    let (mut harness, _) = sized_app(vec2(760.0, 1600.0), move |args, stdin| match args {
        _ if stdin.contains("docker system df") => ok(&sizes),
        _ => docker_answer(args, stdin),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "web, Up 5 minutes");
    harness.get_by_role_and_label(Tab, "Volumes").click();
    wait_for(&mut harness, "pgdata, 4.7 GB, web");
    harness.get_by_label("Remove Unused...").click();
    wait_for(&mut harness, "Remove unused volumes from Ubuntu");
    harness.run_steps(5);
    let row = harness.get_by_role_and_label(CheckBox, &name).rect();
    // The table behind the dialog has it too.
    let mut sizes = harness.query_all_by_label("1.9 GB").map(|size| size.rect());
    let size = sizes.find(|size| row.y_range().contains(size.center().y)).unwrap();
    assert!(row.right() <= size.left(), "{row} {size}");
    let button = harness.get_by_label("Remove").rect();
    assert!(button.right() < 760.0 && button.left() > 0.0, "{button}");
}

#[test]
fn a_stopped_container_has_its_own_button_to_remove_it() {
    let (mut harness, calls) = app(|args, stdin| match args {
        _ if stdin.contains("docker \"$kind\" rm") => ok("now 3f6781ef\nfailed 3f6781ef It is in use\n"),
        _ => docker_answer(args, stdin),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "job, Exited (3) 2 hours ago");
    assert!(harness.query_by_label("Remove web").is_none());

    harness.get_by_label("Remove job").click();
    wait_for(&mut harness, "Remove job from Ubuntu?");
    assert!(!calls.lock().unwrap().iter().any(|call| call.contains("-- container")));
    harness.get_by_label("Remove").click();
    wait(&mut harness, "the command", |_| {
        called(&calls, "--distribution Ubuntu --user root --exec sh -s -- container 3f6781ef")
    });
    // Its name says more than its ID.
    wait_for(&mut harness, "job: It is in use");
}

#[test]
fn the_docker_page_keeps_its_distribution_while_wsl_does_not_answer() {
    let broken = Arc::new(AtomicBool::new(false));
    let breaks = broken.clone();
    let (wsl, calls) = wsl_with_distros(move |args, stdin| match args {
        ["--list", ..] if breaks.load(Ordering::Relaxed) => failed("The service does not answer."),
        ["--list", ..] => ok("  NAME STATE VERSION\n* Ubuntu Running 2\n  Debian Running 2\n"),
        _ => docker_answer(args, stdin),
    });
    let mut app = App::new(wsl, None, None);
    let mut harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    harness.step();
    assert!(harness.query_by_label("Install a distribution first").is_none());
    wait_for(&mut harness, "web, Up 5 minutes");
    harness.get_by_label("Distribution").click();
    harness.run_steps(5);
    harness.get_by_label("Debian").click();
    wait(&mut harness, "Debian", |_| calls.lock().unwrap().iter().any(|call| call.contains("--distribution Debian")));

    broken.store(true, Ordering::Relaxed);
    harness.key_press(Key::F5);
    wait_for(&mut harness, "WSL does not answer");
    broken.store(false, Ordering::Relaxed);
    calls.lock().unwrap().clear();
    harness.key_press(Key::F5);
    wait_for(&mut harness, "web, Up 5 minutes");
    wait(&mut harness, "the next read", |_| calls.lock().unwrap().iter().any(|call| call.contains("--distribution")));
    assert!(!calls.lock().unwrap().iter().any(|call| call.contains("--distribution Ubuntu")));
}

#[test]
fn docker_is_not_asked_while_a_distribution_is_being_stopped() {
    let release = Arc::new(AtomicBool::new(false));
    let released = release.clone();
    let (mut harness, calls) = app(move |args, stdin| {
        while args[0] == "--terminate" && !released.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(5));
        }
        docker_answer(args, stdin)
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "web, Up 5 minutes");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    harness.run_steps(3);
    harness.get_all_by_role(TextInput).last().unwrap().type_text("stopubuntu");
    harness.run_steps(2);
    harness.key_press(Key::Enter);
    wait(&mut harness, "the stop", |_| called(&calls, "--terminate Ubuntu"));
    calls.lock().unwrap().clear();
    harness.key_press(Key::F5);
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(10));
        harness.step();
    }
    let during = calls.lock().unwrap().iter().any(|call| call.contains("--distribution"));
    release.store(true, Ordering::Relaxed);
    assert!(!during);
    // It goes on when that is done.
    wait(&mut harness, "the next read", |_| calls.lock().unwrap().iter().any(|call| call.contains("--distribution")));
}

/// The Docker page with a second unused volume, in a window that shows all of it. A dialog still moves
/// in the first frames after its content came, so the tests take some steps before they click in it.
fn docker_page() -> (Harness<'static>, Calls) {
    let more = r#""Volumes":[{"Driver":"local","Links":"0","Name":"scratch","Size":"1GB"},"#;
    let sizes = DOCKER_SIZES.replace(r#""Volumes":["#, more);
    let (mut harness, calls) = sized_app(vec2(1100.0, 1500.0), move |args, stdin| match args {
        _ if stdin.contains("docker system df") => ok(&sizes),
        _ if stdin.contains("docker \"$1\" inspect") && args.contains(&"container") => {
            ok(r#"{"Name":"/web","State":{"Status":"running"},"Config":{"Image":"nginx:1.29"}}"#)
        }
        _ if stdin.contains("docker \"$1\" inspect") => {
            ok(r#"{"Name":"pgdata","Driver":"local","Mountpoint":"/var/lib/docker/volumes/pgdata/_data"}
--- containers ---
{"Id":"f482b7ac","Name":"/web","State":{"Status":"running"},"Mounts":[{"Type":"volume","Name":"pgdata","Destination":"/data","RW":true}]}
"#)
        }
        _ => docker_answer(args, stdin),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "web, Up 5 minutes");
    harness.get_by_role_and_label(Tab, "Volumes").click();
    wait_for(&mut harness, "scratch, 954 MB, No container");
    (harness, calls)
}

#[test]
fn several_things_are_chosen_in_the_table_and_removed_together() {
    let (mut harness, calls) = docker_page();
    assert!(harness.query_by_label("Choose pgdata").is_none());
    harness.get_by_label("Choose scratch").click();
    harness.run_steps(2);
    assert!(harness.query_by_label("1 volume chosen").is_some());
    assert!(harness.query_by_label("Frees 954 MB").is_some());
    harness.get_by_label("Choose olddata").click();
    harness.run_steps(2);
    harness.get_by_label("Remove 2 Volumes...").click();
    wait_for(&mut harness, "2 of 2 chosen");
    harness.run_steps(5);
    harness.get_by_label("Remove").click();
    wait(&mut harness, "the command", |_| {
        called(&calls, "--distribution Ubuntu --user root --exec sh -s -- volume olddata scratch")
    });
}

#[test]
fn the_docker_page_is_filtered_by_words_and_use() {
    let (mut harness, _) = docker_page();
    harness.get_by_label("Choose scratch").click();
    harness.get_by_role_and_label(TextInput, "Filter").focus();
    harness.run_steps(2);
    harness.get_by_role_and_label(TextInput, "Filter").type_text("OLD");
    harness.run_steps(3);
    assert!(harness.query_by_label("olddata, 1.9 GB, No container").is_some());
    assert!(harness.query_by_label("scratch, 954 MB, No container").is_none());
    // What cannot be seen is not removed either.
    assert!(harness.query_by_label("Remove 1 Volume...").is_none());
    harness.get_by_label("Remove Unused...").click();
    wait_for(&mut harness, "0 of 1 chosen");
    harness.run_steps(5);
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);

    harness.get_by_label("Clear the filter").click();
    harness.run_steps(3);
    harness.get_by_label("In use").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("pgdata, 4.7 GB, web").is_some());
    assert!(harness.query_by_label("olddata, 1.9 GB, No container").is_none());
    harness.get_by_role_and_label(Tab, "Containers").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("web, Up 5 minutes").is_some());
    assert!(harness.query_by_label("job, Exited (3) 2 hours ago").is_none());
}

#[test]
fn a_click_on_a_row_shows_what_uses_it() {
    let (mut harness, _) = docker_page();
    harness.get_by_label("pgdata, 4.7 GB, web").click();
    wait_for(&mut harness, "/var/lib/docker/volumes/pgdata/_data");
    wait_for(&mut harness, "at /data");
    // From there to the container, and to its logs.
    harness.run_steps(5);
    harness.get_by_label("Details of web").click();
    wait_for(&mut harness, "1.2kB / 3MB");
    harness.run_steps(5);
    harness.get_by_label("Show Logs").click();
    wait_for(&mut harness, "id f482b7ac");
}

#[test]
fn an_unused_volume_is_removed_from_its_details() {
    let (mut harness, calls) = docker_page();
    harness.get_by_label("scratch, 954 MB, No container").click();
    wait_for(&mut harness, "Volume in Ubuntu: 954 MB");
    harness.run_steps(5);
    harness.get_by_label("Remove...").click();
    wait_for(&mut harness, "Cancel");
    // Reading the details has the same command line, only with another script.
    let count =
        |calls: &Calls| calls.lock().unwrap().iter().filter(|call| call.ends_with("sh -s -- volume scratch")).count();
    assert_eq!(count(&calls), 1);
    harness.run_steps(5);
    harness.get_by_label("Remove").click();
    wait(&mut harness, "the command", |_| count(&calls) == 2);
}

#[test]
fn containers_are_shown_by_project() {
    let stopped = |name: &str, code: u32, labels: &str| {
        format!(
            r#"{{"ID":"{name}","Image":"postgres:17","Mounts":"","Names":"{name}","Networks":"","Ports":"","Status":"Exited ({code}) 4 days ago","Labels":"{labels}"}}"#
        )
    };
    let of = |service: &str| format!("com.docker.compose.project=shop,com.docker.compose.service={service}");
    let containers =
        [stopped("shop-db-1", 0, &of("db")), stopped("shop-web-1", 255, &of("web")), stopped("job", 143, "")];
    let docker = format!("--- info ---\n29.0.0|4|1000|Ubuntu\n--- containers ---\n{}\n", containers.join("\n"));
    let (mut harness, _) = app(move |args, stdin| match args {
        _ if stdin.contains("docker stats") => ok(&docker),
        _ => docker_answer(args, stdin),
    });
    wait_for(&mut harness, "Ubuntu, running");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num9);
    wait_for(&mut harness, "shop-db-1, Exited (0) 4 days ago");
    for text in ["shop", "2 containers, all stopped", "db", "web", "Without a project", "Ended with code 255"] {
        assert!(harness.query_by_label(text).is_some(), "{text}");
    }
    // One was asked to stop, the other had nothing left to do.
    assert_eq!(harness.query_all_by_label("Stopped 4 days ago").count(), 2);
    // Nothing runs, so there is nothing to say about that.
    assert!(harness.query_by_label("Ports").is_none());
}
