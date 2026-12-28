mod support;

use std::time::Duration;

use devpilot::wsl::health::{self, Fix, Severity};
use devpilot::wsl::usage::{DistroUsage, Port, Snapshot, VmUsage};
use support::{failed, ok, wsl};

const GB: u64 = 1 << 30;

const LIST: &str = "  NAME      STATE           VERSION\n\
                    * Ubuntu    Running         2\n\
                    \x20 Debian    Running         2\n\
                    \x20 Old       Stopped         2\n";

const DISTRO: &str = "procs 42\nrss 1048576\ndf 1055762868 4194304 1000000000\n";

const VM: &str = "--- vm ---\n\
    cpu  100 0 100 700 100 0 0 0 0 0\n\
    cpu  150 0 150 750 150 0 0 0 0 0\n\
    cores 8\n\
    MemTotal:        8388608 kB\n\
    MemFree:         2097152 kB\n\
    MemAvailable:    6291456 kB\n\
    Buffers:          524288 kB\n\
    Cached:          1048576 kB\n\
    SwapTotal:       2097152 kB\n\
    SwapFree:        1048576 kB\n\
    SReclaimable:     524288 kB\n\
    uptime 11100.25\n\
    load 0.52 0.58 0.59\n";

const DETAILS: &str = "--- processes ---\n\
    \x20   412 262144 12.5 node server\n\
    --- ports ---\n\
    tcp   LISTEN 0      4096   127.0.0.53%lo:53    0.0.0.0:*    users:((\"systemd-resolve\",pid=69,fd=17))\n\
    tcp   LISTEN 0      511          0.0.0.0:3000  0.0.0.0:*    users:((\"node\",pid=412,fd=18))\n\
    tcp   LISTEN 0      511          0.0.0.0:3000  0.0.0.0:*    users:((\"node\",pid=412,fd=19))\n\
    tcp   LISTEN 0      4096            [::]:22       [::]:*\n";

fn snapshot() -> (Snapshot, Vec<String>) {
    let (wsl, calls) = wsl(|args, _| {
        if args.contains(&"--list") {
            return ok(LIST);
        }
        let mut text = DISTRO.to_string();
        if args.contains(&"vm") {
            text += VM;
        }
        if args.contains(&"details") {
            text += DETAILS;
        }
        ok(&text)
    });
    let snapshot = wsl.usage(Some("Debian")).unwrap();
    let calls = calls.lock().unwrap().clone();
    (snapshot, calls)
}

#[test]
fn reads_the_vm_like_the_free_command() {
    let vm = snapshot().0.vm.unwrap();
    // 200 ticks passed, 100 of them idle or waiting for I/O.
    assert_eq!(vm.cpu_percent, 50.0);
    assert_eq!(vm.cores, 8);
    assert_eq!(vm.load, "0.52 0.58 0.59");
    assert_eq!((vm.memory_total, vm.memory_free, vm.memory_cache), (8 * GB, 2 * GB, 2 * GB));
    assert_eq!(vm.memory_used(), 4 * GB);
    assert_eq!((vm.swap_total, vm.swap_used), (2 * GB, GB));
    assert_eq!(vm.uptime, Duration::from_secs(11100));
}

#[test]
fn reads_each_distribution_and_the_selected_ones_details() {
    let snapshot = snapshot().0;
    let rows: Vec<_> =
        snapshot.rows.iter().map(|r| (r.distro.name.as_str(), r.processes, r.memory, r.disk_used)).collect();
    assert_eq!(
        rows,
        [
            ("Ubuntu", Some(42), Some(GB), Some(4 * GB)),
            ("Debian", Some(42), Some(GB), Some(4 * GB)),
            ("Old", None, None, None)
        ]
    );

    let details = snapshot.details.unwrap();
    assert_eq!(details.distro, "Debian");
    let p = &details.processes[0];
    assert_eq!((p.pid, p.name.as_str(), p.memory, p.cpu_percent), (412, "node server", 256 << 20, 12.5));

    let ports: Vec<_> = details.ports.iter().map(|p| (p.port, p.address.as_str(), p.owner())).collect();
    assert_eq!(
        ports,
        [
            (22, "::", "unknown".to_string()),
            (53, "127.0.0.53", "systemd-resolve (69)".to_string()),
            (3000, "0.0.0.0", "node (412)".to_string())
        ],
        "sorted by port, each once"
    );
}

#[test]
fn starts_one_program_per_running_distribution() {
    let calls = snapshot().1;
    assert_eq!(calls.len(), 3, "the list and two running distributions: {calls:?}");
    assert!(!calls.iter().any(|c| c.contains("Old")), "a stopped distribution must not be started");
}

#[test]
fn a_distribution_that_stops_meanwhile_does_not_hide_the_others() {
    let (wsl, _) = wsl(|args, _| {
        if args.contains(&"--list") {
            ok(LIST)
        } else if args.contains(&"Debian") {
            failed("The distribution was terminated.")
        } else {
            ok(&format!("{DISTRO}{VM}"))
        }
    });

    let snapshot = wsl.usage(None).unwrap();

    assert_eq!(snapshot.rows.len(), 3);
    assert_eq!(snapshot.rows[0].processes, Some(42));
    assert_eq!(snapshot.rows[1].processes, None);
    assert!(snapshot.vm.is_some());
}

#[test]
fn another_distribution_answers_for_the_vm_when_the_first_cannot() {
    let (wsl, _) = wsl(|args, _| {
        if args.contains(&"--list") {
            ok(LIST)
        } else if args.contains(&"Ubuntu") {
            failed("sh: not found")
        } else if args.contains(&"vm") {
            ok(&format!("{DISTRO}{VM}"))
        } else {
            ok(DISTRO)
        }
    });

    let snapshot = wsl.usage(Some("Ubuntu")).unwrap();

    assert_eq!(snapshot.vm.unwrap().cores, 8);
    assert_eq!(snapshot.rows[0].error.as_deref(), Some("sh: not found"));
    assert_eq!(snapshot.rows[1].processes, Some(42));
}

#[test]
fn a_vm_that_cannot_be_measured_is_not_reported_as_off() {
    let (wsl, _) = wsl(|args, _| if args.contains(&"--list") { ok(LIST) } else { failed("sh: not found") });
    let error = wsl.usage(None).err().expect("nothing could be measured");
    assert!(error.contains("sh: not found"), "{error}");
}

#[test]
fn only_tcp_ports_reachable_at_localhost_open_in_a_browser() {
    for (protocol, port, address, expected) in [
        ("TCP", 3000, "0.0.0.0", true),
        ("TCP", 8080, "::", true),
        ("TCP", 5173, "127.0.0.1", true),
        ("TCP", 53, "0.0.0.0", false),
        ("UDP", 3000, "0.0.0.0", false),
        ("TCP", 3000, "10.255.255.254", false),
    ] {
        let port = Port { protocol: protocol.into(), port, address: address.into(), process: String::new(), pid: None };
        assert_eq!(port.opens_in_browser(), expected, "{port:?}");
    }
}

/// The real scripts, run by the shell of this machine.
#[cfg(unix)]
#[test]
fn the_scripts_work_in_a_real_shell() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let (wsl, _) = wsl(|args, stdin| {
        if args.contains(&"--list") {
            return ok("NAME STATE VERSION\n* Here Running 2\n");
        }
        let shell = args.iter().position(|a| *a == "sh").unwrap();
        let mut child =
            Command::new("sh").args(&args[shell + 1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        ok(&String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap())
    });

    let snapshot = wsl.usage(Some("Here")).unwrap();

    let vm = snapshot.vm.unwrap();
    assert!(vm.cores > 0 && vm.memory_total > 0 && !vm.uptime.is_zero());
    let row = &snapshot.rows[0];
    assert!(row.processes.unwrap() > 0 && row.memory.unwrap() > 0 && row.disk_used.unwrap() > 0);
    assert!(snapshot.details.is_some());
}

fn vm(used: u64, cache: u64) -> VmUsage {
    VmUsage {
        cpu_percent: 5.0,
        memory_total: 8 * GB,
        memory_cache: cache,
        memory_free: 8 * GB - used - cache,
        ..Default::default()
    }
}

fn rows(host_free: u64) -> Vec<DistroUsage> {
    let (wsl, _) = wsl(|args, _| if args.contains(&"--list") { ok(LIST) } else { ok(DISTRO) });
    let mut rows = wsl.usage(None).unwrap().rows;
    for row in &mut rows {
        row.host_drive = Some("C:".into());
        row.host_free = Some(host_free);
    }
    rows
}

#[test]
fn free_space_is_limited_by_the_windows_drive() {
    let row = &rows(12 * GB)[0];
    assert_eq!(row.free_space(), Some(12 * GB));
    assert_eq!(row.disk_percent(), Some(25.0));
}

#[test]
fn a_healthy_system_gets_one_line() {
    let findings = health::check(Some(&vm(GB, 0)), &rows(100 * GB), None);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].severity, Severity::Good);
}

#[test]
fn problems_are_listed_with_warnings_first() {
    // 7 of 8 GB used, the drive nearly full, and the CPU busy for a minute.
    let findings = health::check(Some(&vm(7 * GB, 0)), &rows(5 * GB), Some(93.0));
    let text: Vec<_> = findings.iter().map(|f| f.text.as_str()).collect();
    assert!(findings.iter().all(|f| f.severity == Severity::Warning));
    assert!(text.iter().any(|t| t.contains("CPU") && t.contains("93%")), "{text:?}");
    assert!(text.iter().any(|t| t.contains("Memory is 88% full")), "{text:?}");
    assert_eq!(text.iter().filter(|t| t.contains("Only 5.0 GB is free on C:")).count(), 1, "once per drive: {text:?}");

    let findings = health::check(Some(&vm(GB, 3 * GB)), &rows(5 * GB), None);
    assert_eq!(findings[0].severity, Severity::Warning);
    assert_eq!(findings.last().unwrap().fix, Some(Fix::FreeCache));
}

#[test]
fn a_stopped_vm_offers_to_start_the_default_distribution() {
    let findings = health::check(None, &rows(100 * GB), None);
    assert_eq!(findings[0].fix, Some(Fix::Start("Ubuntu".into())));
}
