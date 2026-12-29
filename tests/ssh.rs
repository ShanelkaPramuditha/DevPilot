//! The SSH config file and key pairs.

use std::fs;
use std::path::Path;

use devpilot::ssh::config::{Document, Edit, Host};
use devpilot::ssh::{self, keys};

const CONFIG: &str = r#"# Global settings
Include ~/.ssh/work/*.conf
AddKeysToAgent yes

# Production web server
Host web prod-web
    HostName 203.0.113.10
    User deploy
    IdentityFile ~/.ssh/id_ed25519
    IdentityFile ~/.ssh/id_rsa

Host github.com
  HostName=github.com
  User git
  IdentityFile "C:\Users\me\My Keys\github"

Match host *.internal exec "test -f ~/.vpn"
    ProxyJump bastion

Host *
    ServerAliveInterval 60
    User me
"#;

fn edit(patterns: &str, values: [&str; 6]) -> Edit {
    Edit { patterns: patterns.into(), values: values.map(String::from) }
}

fn names(document: &Document) -> Vec<String> {
    document.hosts().into_iter().map(|host| host.patterns).collect()
}

#[test]
fn an_unchanged_file_is_written_as_it_was() {
    assert_eq!(Document::parse(CONFIG).to_string(), CONFIG);
    let windows = CONFIG.replace('\n', "\r\n");
    assert_eq!(Document::parse(&windows).to_string(), windows);
}

#[test]
fn hosts_are_read_with_their_options() {
    let document = Document::parse(CONFIG);
    assert_eq!(document.includes(), ["~/.ssh/work/*.conf"]);
    let hosts = document.hosts();
    assert_eq!(names(&document), ["web prod-web", "github.com", r#"host *.internal exec "test -f ~/.vpn""#, "*"]);

    let web = &hosts[0];
    assert_eq!(web.alias(), Some("web"));
    let values = web.values.each_ref().map(|value| value.as_deref());
    assert_eq!(values, [Some("203.0.113.10"), Some("deploy"), None, Some("~/.ssh/id_ed25519"), None, None]);
    assert_eq!(web.other, [("IdentityFile".into(), "~/.ssh/id_rsa".into())]);

    assert_eq!(hosts[1].values[0].as_deref(), Some("github.com"));
    assert_eq!(hosts[1].values[3].as_deref(), Some(r"C:\Users\me\My Keys\github"));
    assert!(hosts[2].is_match && hosts[2].alias().is_none());
    assert_eq!(hosts[3].alias(), None);
    assert!(web.matches("DEPLOY") && web.matches("prod") && !web.matches("git"));
}

#[test]
fn a_new_host_goes_before_the_defaults() {
    let mut document = Document::parse(CONFIG);
    document.add(&edit("db", ["10.0.0.5", "postgres", "2222", "", "bastion", ""]));
    assert_eq!(names(&document)[..3], ["web prod-web", "github.com", "db"]);
    let expected =
        "Host db\n    HostName 10.0.0.5\n    User postgres\n    Port 2222\n    ProxyJump bastion\n\nMatch host";
    assert!(document.to_string().contains(expected));

    let mut empty = Document::parse("");
    empty.add(&edit("pi", ["raspberrypi.local", "pi", "", r"C:\Keys\My Pi", "", "yes"]));
    let expected = "Host pi\n    HostName raspberrypi.local\n    User pi\n    IdentityFile \"C:\\Keys\\My Pi\"\n    \
                    ForwardAgent yes\n";
    assert_eq!(empty.to_string(), expected);
}

#[test]
fn an_update_changes_only_the_edited_lines() {
    let mut document = Document::parse(CONFIG);
    document.update(0, &edit("web prod-web", ["203.0.113.10", "", "2200", "~/.ssh/id_ed25519", "", ""]));
    document.update(1, &edit("github.com", ["github.com", "git", "", r"C:\Users\me\My Keys\github", "", "no"]));
    let text = document.to_string();
    assert!(text.contains(
        "# Production web server\nHost web prod-web\n    HostName 203.0.113.10\n    IdentityFile ~/.ssh/id_ed25519\n    \
         IdentityFile ~/.ssh/id_rsa\n    Port 2200\n"
    ));
    assert!(!text.contains("User deploy"));
    assert!(text.contains("  IdentityFile \"C:\\Users\\me\\My Keys\\github\"\n  ForwardAgent no\n"));
}

#[test]
fn a_removed_host_leaves_no_gaps() {
    let mut document = Document::parse(CONFIG);
    document.remove(0);
    let start = "# Global settings\nInclude ~/.ssh/work/*.conf\nAddKeysToAgent yes\n\nHost github.com\n";
    assert!(document.to_string().starts_with(start));

    let mut document = Document::parse(CONFIG);
    document.remove(3);
    assert!(document.to_string().ends_with("    ProxyJump bastion\n"));
    for _ in 0..3 {
        document.remove(0);
    }
    assert_eq!(document.to_string(), "# Global settings\nInclude ~/.ssh/work/*.conf\nAddKeysToAgent yes\n");

    let mut only = Document::parse("Host a\n    User b\n\n");
    only.remove(0);
    assert_eq!(only.to_string(), "");
}

#[test]
fn a_host_is_found_again_after_an_outside_change() {
    let document = Document::parse(CONFIG);
    let github = document.hosts().swap_remove(1);
    assert_eq!(Document::parse(&format!("Host new\n\n{CONFIG}")).find(&github), Ok(2));
    assert!(Document::parse("Host other\n").find(&github).is_err());
    let twice = Host { block: 7, ..github };
    assert!(Document::parse("Host github.com\nHost github.com\n").find(&twice).is_err());
}

#[test]
fn a_host_form_is_checked() {
    let error = |patterns: &str, values| edit(patterns, values).check(&["web"]).unwrap_err();
    assert!(edit("db", ["db.local", "me", "65535", "", "", ""]).check(&["web"]).is_ok());
    assert!(error(" ", [""; 6]).contains("host name"));
    assert!(error("db", ["a\"b", "", "", "", "", ""]).contains("quotes"));
    assert!(error("db #2", [""; 6]).contains("comment"));
    assert!(error("db", ["a b", "", "", "", "", ""]).contains("spaces"));
    for port in ["0", "65536", "+22", "ssh"] {
        assert!(error("db", ["", "", port, "", "", ""]).contains("Port"), "{port}");
    }
    assert!(error("db WEB", [""; 6]).contains("already called"));
}

#[test]
fn the_previous_config_is_kept() {
    let folder = std::env::temp_dir().join(format!("devpilot-ssh-{}", std::process::id()));
    let path = folder.join("config");
    ssh::save(&path, &Document::parse("Host a\n")).unwrap();
    ssh::save(&path, &Document::parse("Host b\n")).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "Host b\n");
    assert_eq!(fs::read_to_string(ssh::backup(&path)).unwrap(), "Host a\n");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn only_sshs_own_error_is_a_failed_login() {
    assert!(ssh::read_test(Some(0), "").is_ok());
    assert!(ssh::read_test(Some(1), "Invalid command: 'exit'").is_ok());
    assert_eq!(
        ssh::read_test(Some(255), "Permission denied (publickey).\r\n").unwrap_err(),
        "Permission denied (publickey)."
    );
    assert!(ssh::read_test(Some(255), "").is_err());
}

// Throwaway keys; the fingerprints and sizes are what "ssh-keygen -lf" printed for them.
const ED25519: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIODUQKIANA2fOAfCVCFevi2h1sxaJtq27+K/vmojpU0N test@devpilot";
const RSA: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQChg/dBGBSJg9VftUOblwYtMnlzFSqW2QOdVNmO72HxxLG19QicZeCCa3j0fKF3tgs7xy5grVHvaJ3oHnSU93QSaTTslbOOWFQBmM6msmbbzQ82Yeg7BVJceKMautB5mecL/tIKzXMhcvlnT8UtELRo2kErQ5vmyMtTG+JON/JSHCg4PUIor1W6apQdg/hvMk1apl7nXAfcku+PGPLhW68sZrrn4FrTHTD3I3xhW/my+sL0EsQi6Mq0mGg3dtTwhrB2aabW4XOx2QM+fcsoQE3DphVSPXiDGSAXkgzaw1/jsrc/AtUZA/fcZmXMqLX8SKsgQY4y+1qwnPh3BOkp4kqN rsa test";

#[test]
fn public_keys_are_described_like_ssh_keygen_does() {
    let key = keys::parse_public(ED25519).unwrap();
    assert_eq!((key.kind.as_str(), key.comment.as_str()), ("ED25519", "test@devpilot"));
    assert_eq!(key.fingerprint, "SHA256:5CGOhVyLJtW99qJ3xOtzPaFSoGY/tBV2288p4Bz1y7g");
    let key = keys::parse_public(RSA).unwrap();
    assert_eq!((key.kind.as_str(), key.comment.as_str()), ("RSA 2048", "rsa test"));
    assert_eq!(key.fingerprint, "SHA256:AQS9ejnMCyxW2ufLg1gb6gt2jNE1ZNIHgrVNofdB0I4");
    for text in ["", "ssh-ed25519", "ssh-ed25519 not-base64!"] {
        assert_eq!(keys::parse_public(text), None);
    }
}

#[test]
fn key_files_are_paired() {
    let folder = std::env::temp_dir().join(format!("devpilot-keys-{}", std::process::id()));
    let write = |name: &str, text: &str| {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    let private = "-----BEGIN OPENSSH PRIVATE KEY-----\nxxx\n";
    write("id_ed25519", private);
    write("id_ed25519.pub", ED25519);
    write("keys/work/deploy", private);
    write("keys/server.pub", RSA);
    write("config", "Host x\n");
    write("known_hosts", "github.com ssh-ed25519 AAAA\n");

    let found = keys::find(&folder);
    fs::remove_dir_all(&folder).unwrap();
    let names: Vec<String> = found.iter().map(|key| key.name.replace('\\', "/")).collect();
    assert_eq!(names, ["id_ed25519", "keys/server", "keys/work/deploy"]);
    assert!(found[0].private.is_some() && found[0].public.is_some() && found[0].problem().is_none());
    assert!(found[1].problem().unwrap().contains("Public key only"));
    assert!(found[2].problem().unwrap().contains("missing"));
    assert!(keys::find(&folder).is_empty());
}

#[test]
fn agent_keys_are_listed_by_fingerprint() {
    let text = "256 SHA256:abc me@pc (ED25519)\nThe agent has no identities.\n";
    assert_eq!(keys::parse_agent(text).into_iter().collect::<Vec<_>>(), ["SHA256:abc"]);

    let query = |state: &str| {
        format!(
            "\nSERVICE_NAME: ssh-agent\n        TYPE               : 10  WIN32\n        ÉTAT               : {state}\n"
        )
    };
    assert!(keys::is_running(&query("4  RUNNING")));
    assert!(!keys::is_running(&query("1  STOPPED")));
    assert!(!keys::is_running("[SC] EnumQueryServicesStatus:OpenService FAILED 1060:\n"));
}

/// cmd.exe takes the outer quotes off and does not understand \" as a quote.
#[test]
fn cmd_reads_the_quotes_around_paths() {
    let args =
        keys::add_to_agent_arguments(Path::new(r"C:\OpenSSH\ssh-add.exe"), Path::new(r"C:\Users\Jo Doe\.ssh\id_rsa"));
    assert_eq!(args, r#"/s /c ""C:\OpenSSH\ssh-add.exe" "C:\Users\Jo Doe\.ssh\id_rsa" & pause""#);
}

#[test]
fn comments_after_values_are_not_part_of_them() {
    let text =
        "Host web # office\n    HostName 10.0.0.1  # room 2\n    IdentityFile \"C:\\a # b\\key\"\n    User x#y\n";
    let mut document = Document::parse(text);
    let host = document.hosts().remove(0);
    assert_eq!(host.patterns, "web");
    let values = host.values.each_ref().map(|value| value.as_deref());
    assert_eq!(values, [Some("10.0.0.1"), Some("x#y"), None, Some("C:\\a # b\\key"), None, None]);

    let mut changed = Edit::of(&host);
    (changed.values[1], changed.values[3]) = ("dev".into(), "~/.ssh/key".into());
    changed.values[0] = "10.0.0.2".into();
    changed.check(&[]).unwrap();
    document.update(0, &changed);
    let expected = "Host web # office\n    HostName 10.0.0.2 # room 2\n    IdentityFile ~/.ssh/key\n    User dev\n";
    assert_eq!(document.to_string(), expected);
}

#[test]
fn a_new_key_gets_a_name_without_any_files() {
    let folder = std::env::temp_dir().join(format!("devpilot-free-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("id_ed25519.pub"), "").unwrap();
    fs::write(folder.join("id_rsa"), "").unwrap();
    let names = [false, true].map(|rsa| keys::free_name(&folder, rsa));
    fs::remove_dir_all(folder).unwrap();
    assert_eq!(names, ["id_ed25519_2", "id_rsa_2"]);
}

#[test]
fn a_failed_connection_can_be_read() {
    let client = Path::new(r"C:\Windows\System32\OpenSSH\ssh.exe");
    let args = |all: &[&str]| all.iter().map(Into::into).collect::<Vec<_>>();
    assert_eq!(
        ssh::connect_arguments(client, &args(&["-F", r"C:\My Files\config", "a&b"])).unwrap(),
        r#"/s /c ""C:\Windows\System32\OpenSSH\ssh.exe" "-F" "C:\My Files\config" "a&b" & if errorlevel 255 pause""#
    );
    // These could run something else.
    for alias in [r#"a" & calc & ""#, "%PATH%", "a\nb", r"a\"] {
        assert_eq!(ssh::connect_arguments(client, &args(&[alias])), None, "{alias}");
    }
}
