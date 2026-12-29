//! Reaching a distribution from other computers: its SSH server for those on the same network, and
//! Tailscale for those elsewhere.

pub mod network;

use std::sync::atomic::AtomicBool;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::core::ini::Ini;
use crate::wsl::Wsl;

/// Where the SSH server of a distribution listens. Not 22, which an SSH server on Windows may use.
pub const SSH_PORT: u16 = 2022;

/// What other computers use when Windows forwards to that port.
pub const FORWARDED_PORT: u16 = 2222;

/// What a distribution has for remote access.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// apt-get, dnf, pacman, zypper or none.
    pub manager: String,
    pub systemd: bool,
    pub ssh_installed: bool,
    pub ssh_running: bool,
    pub ssh_port: Option<u16>,
    pub tailscale: bool,
    /// Tailscale's own word, such as "Running" or "NeedsLogin".
    pub tailscale_state: Option<String>,
    pub tailscale_name: Option<String>,
    pub tailscale_address: Option<String>,
    /// The user it logs in as.
    pub user: String,
}

impl Status {
    pub fn tailscale_connected(&self) -> bool {
        self.tailscale_state.as_deref() == Some("Running")
    }
}

const STATUS: &str = r#"
pm=none
for c in apt-get dnf pacman zypper; do
    if command -v "$c" >/dev/null 2>&1; then pm=$c; break; fi
done
echo "pm|$pm"
echo "systemd|$([ -d /run/systemd/system ] && echo yes || echo no)"
echo "sshd|$([ -x /usr/sbin/sshd ] && echo yes || echo no)"
echo "sshrunning|$(pgrep -x sshd >/dev/null 2>&1 && echo yes || echo no)"
if [ -x /usr/sbin/sshd ]; then
    echo "sshport|$(/usr/sbin/sshd -T 2>/dev/null | awk '$1 == "port" { print $2; exit }')"
fi
if command -v tailscale >/dev/null 2>&1; then
    echo "tailscale|yes"
    echo "--- tailscale ---"
    tailscale status --json 2>/dev/null
fi
exit 0
"#;

/// Sessions of OpenSSH are named after the user ("sshd-session: dev@pts/0", or "sshd: dev@notty"
/// before 9.8) once they signed in; Tailscale runs each as "tailscaled be-child ssh".
const SESSIONS: &str = r#"
echo "ssh|$(pgrep -fc '^sshd(-session)?: [^[ ]+@' 2>/dev/null)"
echo "tailscale|$(pgrep -fc 'be-child ssh' 2>/dev/null)"
"#;

/// Reads what a distribution has. Starts it.
pub fn status(wsl: &Wsl, distro: &str) -> Result<Status, String> {
    let output = wsl.script(distro, STATUS, &[])?;
    let user = wsl.user_script(distro, "id -un")?;
    Ok(Status { user: user.trim().into(), ..parse_status(&output) })
}

pub fn parse_status(output: &str) -> Status {
    let (values, tailscale) = output.split_once("--- tailscale ---").unwrap_or((output, ""));
    let value = |name: &str| {
        values.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('|')).map(str::trim).unwrap_or_default()
    };
    let yes = |name: &str| value(name) == "yes";

    let tailscale: Value = serde_json::from_str(tailscale).unwrap_or_default();
    let me = &tailscale["Self"];
    let text = |value: &Value| value.as_str().map(|text| text.trim_end_matches('.').to_string());
    let mut addresses = me["TailscaleIPs"].as_array().into_iter().flatten().filter_map(text);
    Status {
        manager: if value("pm").is_empty() { "none".into() } else { value("pm").into() },
        systemd: yes("systemd"),
        ssh_installed: yes("sshd"),
        ssh_running: yes("sshrunning"),
        ssh_port: value("sshport").parse().ok(),
        tailscale: yes("tailscale"),
        tailscale_state: text(&tailscale["BackendState"]),
        tailscale_name: text(&me["DNSName"]).filter(|name| !name.is_empty()),
        tailscale_address: addresses.find(|address| address.contains('.')),
        user: String::new(),
    }
}

/// The remote sessions open in a running distribution.
pub fn count_sessions(wsl: &Wsl, distro: &str) -> Result<u32, String> {
    Ok(parse_sessions(&wsl.script(distro, SESSIONS, &[])?))
}

/// Adds up lines such as "ssh|2".
pub fn parse_sessions(output: &str) -> u32 {
    output.lines().filter_map(|line| line.split_once('|')?.1.trim().parse::<u32>().ok()).sum()
}

/// Every running distribution with open sessions, and how many. Stopped ones are not started.
pub fn sessions(wsl: &Wsl) -> Result<Vec<(String, u32)>, String> {
    let running = wsl.list()?.into_iter().filter(|d| d.running && !d.name.starts_with("docker-desktop"));
    let counted = running.map(|d| (count_sessions(wsl, &d.name).unwrap_or(0), d.name));
    Ok(counted.filter(|(count, _)| *count > 0).map(|(count, name)| (name, count)).collect())
}

/// Installs the SSH server and starts it on `SSH_PORT`. Ubuntu starts it through a socket that
/// ignores the configured port, so that is switched off.
pub fn ssh_setup_script(manager: &str) -> Result<String, String> {
    let install = match manager {
        "apt-get" => "export DEBIAN_FRONTEND=noninteractive\napt-get update\napt-get install -y openssh-server",
        "dnf" => "dnf install -y openssh-server",
        "pacman" => "pacman -Syu --noconfirm --needed openssh",
        "zypper" => "zypper --non-interactive install openssh-server",
        _ => return Err("This distribution has no supported package manager (apt, dnf, pacman or zypper).".into()),
    };
    Ok(format!("set -e\n{install}\n{}", SSH_SETUP.replace("@PORT@", &SSH_PORT.to_string())))
}

const SSH_SETUP: &str = r#"
# Our settings live in their own file; make sure the main config reads that folder. openSUSE has its
# main config in /usr/etc, where it does.
mkdir -p /etc/ssh/sshd_config.d
if [ -f /etc/ssh/sshd_config ] && ! grep -qE '^[[:space:]]*Include[[:space:]]+/etc/ssh/sshd_config.d' /etc/ssh/sshd_config; then
    sed -i '1i Include /etc/ssh/sshd_config.d/*.conf' /etc/ssh/sshd_config
fi
printf '# Added by DevPilot (remote access)\nPort @PORT@\n' > /etc/ssh/sshd_config.d/10-devpilot.conf
ssh-keygen -A
mkdir -p /run/sshd
/usr/sbin/sshd -t

if [ -d /run/systemd/system ]; then
    if systemctl is-enabled ssh.socket >/dev/null 2>&1; then systemctl disable --now ssh.socket; fi
    if systemctl cat ssh.service >/dev/null 2>&1; then svc=ssh; else svc=sshd; fi
    systemctl enable "$svc"
    systemctl restart "$svc"
else
    pkill -x sshd || true
    /usr/sbin/sshd
fi
echo "SSH server is listening on port @PORT@."
"#;

/// Sets up the SSH server, also to start with the distribution. Returns the exit code.
pub fn set_up_ssh(
    wsl: &Wsl,
    distro: &str,
    status: &Status,
    on_line: &(dyn Fn(String) + Sync),
    cancel: &AtomicBool,
) -> Result<i32, String> {
    let code = wsl.stream_script(distro, &ssh_setup_script(&status.manager)?, &[], on_line, cancel)?;
    if code != 0 || status.systemd {
        return Ok(code);
    }

    // Without systemd nothing starts it with the distribution, except the boot command.
    let mut conf = Ini::parse(&wsl.read_conf(distro)?);
    let command = conf.get("boot", "command").unwrap_or_default().to_string();
    if !command.contains("sshd") {
        const START: &str = "mkdir -p /run/sshd && /usr/sbin/sshd";
        let command = if command.trim().is_empty() { START.into() } else { format!("{command}; {START}") };
        conf.set("boot", "command", &command);
        wsl.write_conf(distro, &conf.to_string())?;
        on_line("Added the SSH server to wsl.conf's boot command, so it starts with the distribution.".into());
    }
    Ok(0)
}

/// Adds public keys to the authorized_keys of user $1. $2 are the keys, made by `encode_keys`.
pub const AUTHORIZE_KEYS: &str = r#"
set -e
home=$(getent passwd "$1" | cut -d: -f6)
group=$(id -gn "$1")
mkdir -p "$home/.ssh"
touch "$home/.ssh/authorized_keys"
# Without a final line break, the first new key would be glued to the last one.
if [ -n "$(tail -c 1 "$home/.ssh/authorized_keys")" ]; then echo >> "$home/.ssh/authorized_keys"; fi
printf '%s' "$2" | base64 -d | while IFS= read -r key; do
    if [ -n "$key" ] && ! grep -qxF "$key" "$home/.ssh/authorized_keys"; then
        printf '%s\n' "$key" >> "$home/.ssh/authorized_keys"
        echo "Added: ${key##* }"
    fi
done
chown -R "$1:$group" "$home/.ssh"
chmod 700 "$home/.ssh"
chmod 600 "$home/.ssh/authorized_keys"
echo "$(grep -c . "$home/.ssh/authorized_keys") key(s) can now log in as $1."
"#;

/// Packs public keys for `AUTHORIZE_KEYS`, one on each line.
pub fn encode_keys(keys: &[String]) -> String {
    let lines = keys.iter().map(|key| key.trim()).filter(|key| !key.is_empty()).map(|key| format!("{key}\n"));
    STANDARD.encode(lines.collect::<String>())
}

/// Installs Tailscale with its own script and signs in, with Tailscale SSH turned on. It needs a
/// terminal, because signing in shows a link to open. $1 is the name of the machine.
pub fn tailscale_script(manager: &str) -> String {
    let curl = match manager {
        "apt-get" => "apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y curl",
        "dnf" => "dnf install -y curl",
        "pacman" => "pacman -Syu --noconfirm --needed curl",
        "zypper" => "zypper --non-interactive install curl",
        _ => "true",
    };
    TAILSCALE.replace("@CURL@", curl)
}

const TAILSCALE: &str = r#"set -e
# The window closes with this script, so an error has to wait until it was read.
trap 'if [ $? != 0 ]; then echo; printf "It failed. Press Enter to close this window."; read -r _ || true; fi' EXIT
command -v curl >/dev/null 2>&1 || { @CURL@; }
if ! command -v tailscale >/dev/null 2>&1; then
    curl -fsSL https://tailscale.com/install.sh | sh
fi
if [ -d /run/systemd/system ]; then
    systemctl enable --now tailscaled
elif ! pgrep -x tailscaled >/dev/null 2>&1; then
    mkdir -p /var/lib/tailscale
    (tailscaled --state=/var/lib/tailscale/tailscaled.state >/var/log/tailscaled.log 2>&1 &)
    sleep 3
fi
echo
echo "Sign in to Tailscale with the link below (Ctrl+click it). Tailscale SSH is turned on."
tailscale up --ssh --hostname "$1"
echo
tailscale status
echo
printf 'Done. Press Enter to close this window.'
read -r _
"#;

/// A machine name for Tailscale from those of the distribution and the PC: "ubuntu-26-04-mypc".
pub fn tailscale_host_name(distro: &str, computer: &str) -> String {
    let name = format!("{distro}-{computer}").to_lowercase();
    let parts = name.split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit()).filter(|part| !part.is_empty());
    let name = parts.collect::<Vec<_>>().join("-");
    name[..name.len().min(63)].trim_end_matches('-').into()
}
