//! Clicks through the interface, with a stand-in for WSL.

mod support;

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use devpilot::ui::App;
use eframe::egui::accesskit::Role::TextInput;
use eframe::egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use support::{failed, ok, wsl};

const LIST: &str = "  NAME      STATE           VERSION\n\
                    * Ubuntu    Running         2\n\
                    \x20 Debian    Stopped         2\n";

type Calls = Arc<Mutex<Vec<String>>>;

fn app(answer: impl Fn(&[&str], &str) -> devpilot::wsl::Output + Send + Sync + 'static) -> (Harness<'static>, Calls) {
    let (wsl, calls) = wsl(answer);
    let mut app = App::new(wsl, None, None);
    let harness = Harness::builder().with_size(vec2(1100.0, 760.0)).build_ui(move |ui| app.show(ui));
    (harness, calls)
}

/// Runs the interface until something is true, as answers arrive from worker threads.
fn wait(harness: &mut Harness, what: &str, condition: impl Fn(&Harness) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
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
fn stop_acts_on_the_selected_distribution() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    harness.get_by_label_contains("Ubuntu, running").click();
    harness.step();
    harness.get_by_label("Stop").click();
    wait(&mut harness, "the stop command", |_| called(&calls, "--terminate Ubuntu"));
}

#[test]
fn restart_asks_first() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");

    harness.get_by_label("Restart").click();
    wait_for(&mut harness, "Restart Ubuntu?");
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(!called(&calls, "--terminate Ubuntu"));

    harness.get_by_label("Restart").click();
    wait_for(&mut harness, "Restart Ubuntu?");
    harness.get_by_label("Restart Ubuntu").click();
    wait(&mut harness, "the stop command", |_| called(&calls, "--terminate Ubuntu"));
}

#[test]
fn a_failed_action_shows_what_wsl_said() {
    let (mut harness, _) =
        app(|args, _| if args[0] == "--terminate" { failed("Catastrophic failure") } else { ok(LIST) });
    wait_for(&mut harness, "Ubuntu, running");
    harness.get_by_label("Stop").click();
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

fn choose_more(harness: &mut Harness, action: &str) {
    harness.get_by_label("More").click();
    wait_for(harness, action);
    harness.get_by_label(action).click();
    harness.run_steps(2);
}

#[test]
fn unregister_asks_first() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Unregister...");
    wait_for(&mut harness, "permanently DELETES");
    assert!(!called(&calls, "--unregister Ubuntu"));
    harness.get_by_label("Delete Ubuntu").click();
    wait(&mut harness, "the command", |_| called(&calls, "--unregister Ubuntu"));
}

#[test]
fn a_clone_needs_a_free_name() {
    let (mut harness, calls) = app(|_, _| ok(LIST));
    wait_for(&mut harness, "Ubuntu, running");
    choose_more(&mut harness, "Clone...");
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
    choose_more(&mut harness, "Folder Mounts...");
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
    choose_more(&mut harness, "Settings...");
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
