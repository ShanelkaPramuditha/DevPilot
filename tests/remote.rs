//! Remote access: what a distribution reports, and what is run to set it up.

mod support;

use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use devpilot::remote::{self, Status, network};
use support::ok;

#[test]
fn a_status_has_ssh_and_tailscale() {
    let status = remote::parse_status(
        r#"pm|apt-get
systemd|yes
sshd|yes
sshrunning|yes
sshport|2022
tailscale|yes
--- tailscale ---
{
  "BackendState": "Running",
  "Self": { "DNSName": "ubuntu-mypc.tail1234.ts.net.", "TailscaleIPs": ["fd7a:115c:a1e0::1", "100.101.102.103"] }
}
"#,
    );
    let expected = Status {
        manager: "apt-get".into(),
        systemd: true,
        ssh_installed: true,
        ssh_running: true,
        ssh_port: Some(2022),
        tailscale: true,
        tailscale_state: Some("Running".into()),
        tailscale_name: Some("ubuntu-mypc.tail1234.ts.net".into()),
        tailscale_address: Some("100.101.102.103".into()),
        user: String::new(),
    };
    assert_eq!(status, expected);
    assert!(status.tailscale_connected());
}

#[test]
fn a_status_with_nothing_set_up() {
    let status = remote::parse_status("pm|apt-get\nsystemd|no\nsshd|no\nsshrunning|no\n");
    assert_eq!(status, Status { manager: "apt-get".into(), ..Default::default() });

    let signed_out = "tailscale|yes\n--- tailscale ---\n{ \"BackendState\": \"NeedsLogin\", \"Self\": null }";
    let status = remote::parse_status(signed_out);
    assert_eq!((status.tailscale_state.as_deref(), status.tailscale_name.as_deref()), (Some("NeedsLogin"), None));
    let broken = "tailscale|yes\n--- tailscale ---\nfailed to connect to local tailscaled";
    assert!(!remote::parse_status(broken).tailscale_connected());
}

#[test]
fn sessions_of_ssh_and_tailscale_are_added() {
    assert_eq!(remote::parse_sessions("ssh|2\ntailscale|1\n"), 3);
    assert_eq!(remote::parse_sessions("ssh|0\ntailscale|0\n"), 0);
    assert_eq!(remote::parse_sessions("ssh|\ntailscale|\npgrep: not found\n"), 0);
}

#[test]
fn stopped_distributions_are_not_asked_for_sessions() {
    let list = "  NAME              STATE           VERSION\n* Ubuntu            Running         2\n  \
                Debian            Stopped         2\n  docker-desktop    Running         2\n";
    let (wsl, calls) = support::wsl(move |args, _| ok(if args[0] == "--list" { list } else { "ssh|1\ntailscale|1\n" }));
    assert_eq!(remote::sessions(&wsl), Ok(vec![("Ubuntu".into(), 2)]));
    let calls = calls.lock().unwrap();
    assert!(!calls.iter().any(|call| call.contains("Debian") || call.contains("docker-desktop")), "{calls:?}");
}

#[test]
fn tailscale_names_are_valid_host_names() {
    assert_eq!(remote::tailscale_host_name("Ubuntu-26.04", "MY-PC"), "ubuntu-26-04-my-pc");
    assert_eq!(remote::tailscale_host_name("Debian", "Desk_Top"), "debian-desk-top");
    let name = remote::tailscale_host_name(&"a".repeat(62), "pc-name");
    assert_eq!(name, "a".repeat(62));
}

#[test]
fn keys_are_packed_one_on_each_line() {
    let keys = ["ssh-ed25519 AAAA one@pc\r\n", "", "ssh-rsa BBBB two@pc"].map(String::from);
    let packed = STANDARD.decode(remote::encode_keys(&keys)).unwrap();
    assert_eq!(packed, b"ssh-ed25519 AAAA one@pc\nssh-rsa BBBB two@pc\n");
}

#[test]
fn the_ssh_setup_installs_and_uses_its_own_port() {
    for (manager, install) in
        [("apt-get", "apt-get install -y openssh-server"), ("pacman", "pacman -Syu --noconfirm --needed openssh")]
    {
        let script = remote::ssh_setup_script(manager).unwrap();
        assert!(script.contains(install) && script.contains("Port 2022"), "{script}");
        assert!(script.contains("systemctl disable --now ssh.socket") && !script.contains("@PORT@"));
    }
    assert!(remote::ssh_setup_script("none").is_err());
}

#[test]
fn windows_details_are_read() {
    let output = "address|192.168.1.5|Wi-Fi\r\naddress|169.254.3.4|Ethernet\r\naddress|198.18.0.1|Clash\r\n\
                  network|Public|Wi-Fi\r\nrules|2\r\n\r\nListen on ipv4:             Connect to ipv4:\r\n\r\n\
                  Address         Port        Address         Port\r\n\
                  --------------- ----------  --------------- ----------\r\n\
                  0.0.0.0         2222        127.0.0.1       2022\r\n";
    let network = network::parse(output);
    let adapters: Vec<_> = network.adapters.iter().map(|a| (a.address.as_str(), a.name.as_str(), a.public)).collect();
    assert_eq!(adapters, [("192.168.1.5", "Wi-Fi", true)]);
    assert!(network.forwarded && network.firewall);

    let network =
        network::parse("address|10.0.0.2|Ethernet 2\nnetwork|Private|Ethernet 2\nrules|0\n0.0.0.0 80 10.0.0.9 80\n");
    assert!(!network.adapters[0].public && !network.forwarded && !network.firewall);
}

#[test]
fn only_what_the_network_mode_needs_is_opened() {
    let nat = network::allow_script(false);
    assert!(nat.contains("portproxy add v4tov4 listenaddress=0.0.0.0 listenport=2222"));
    assert!(nat.contains("connectport=2022") && nat.contains("-LocalPort 2222 -Profile Domain,Private"));
    assert!(!nat.contains("New-NetFirewallHyperVRule"));

    let mirrored = network::allow_script(true);
    assert!(mirrored.contains("New-NetFirewallHyperVRule") && mirrored.contains("-LocalPort 2022"));
    assert!(!mirrored.contains("portproxy add"));
    for script in [&nat, &mirrored] {
        assert!(script.starts_with(&network::remove_script()), "the rules of an earlier setup are replaced");
    }

    let script = network::make_private_script(&["Wi-Fi".into(), "Bob's".into()]);
    assert!(script.contains("-InterfaceAlias 'Wi-Fi'") && script.contains("-InterfaceAlias 'Bob''s'"));
}

#[test]
fn only_an_ssh_server_answers_the_probe() {
    let probe = |greeting: &'static [u8]| {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let answer = std::thread::spawn(move || server.accept().unwrap().0.write_all(greeting).unwrap());
        let found = network::probe_ssh("127.0.0.1", port, Duration::from_secs(5));
        answer.join().unwrap();
        found
    };
    assert_eq!(probe(b"SSH-2.0-OpenSSH_10.2\r\n").as_deref(), Some("SSH-2.0-OpenSSH_10.2"));
    assert_eq!(probe(b"HTTP/1.1 400 Bad Request\r\n"), None);
}

/// openSUSE has its main file in /usr/etc, which reads the folder in /etc too.
#[cfg(unix)]
#[test]
fn the_ssh_setup_works_without_a_config_file_in_etc() {
    let root = std::env::temp_dir().join(format!("devpilot-sshd-{}", std::process::id()));
    std::fs::create_dir_all(root.join("etc/ssh")).unwrap();
    let script = remote::ssh_setup_script("zypper").unwrap();
    // Only the part that writes the configuration.
    let start = script.find("mkdir -p /etc/ssh").unwrap();
    let end = script.find("ssh-keygen -A").unwrap();
    let script = script[start..end].replace("/etc/ssh", &format!("{}/etc/ssh", root.display()));
    let output = devpilot::process::run("sh".as_ref(), &["-s"], Some(&format!("set -e\n{script}")), None).unwrap();
    let written = std::fs::read_to_string(root.join("etc/ssh/sshd_config.d/10-devpilot.conf")).unwrap_or_default();
    std::fs::remove_dir_all(root).unwrap();
    assert!(output.succeeded() && written.contains("Port 2022"), "{}", output.stderr);
}

/// The window closes with the script, so nobody could read what went wrong.
#[cfg(unix)]
#[test]
fn a_failed_tailscale_setup_waits_before_its_window_closes() {
    // Everything it calls is replaced by something harmless; signing in fails.
    let fakes = "curl() { :; }\ntailscaled() { :; }\npgrep() { :; }\nsystemctl() { :; }\nmkdir() { :; }\nsleep() { :; }\n\
                 tailscale() { echo 'cannot sign in'; return 3; }\n";
    let script = format!("{fakes}{}", remote::tailscale_script("none"));
    let args = ["-c", script.as_str(), "sh", "pc"];
    let output = devpilot::process::run("sh".as_ref(), &args, Some("\n"), None).unwrap();
    assert_eq!(output.code, Some(3));
    let (_, after) = output.stdout.split_once("cannot sign in").unwrap();
    assert!(after.contains("Press Enter to close this window."), "{}", output.stdout);
}
