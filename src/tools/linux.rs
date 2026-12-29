//! Tools in a distribution, through its own package manager. Commands run as root through wsl.exe,
//! so no password is asked.

use super::catalog::{TOOLS, Tool, manager_index};
use super::{Change, Status, find_version};
use crate::wsl::Wsl;

/// What a distribution installs with.
#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    /// apt-get, dnf, pacman, zypper or none.
    pub manager: String,
    pub os: String,
    pub systemd: bool,
    /// The user it logs in as, who gets access to docker.
    pub user: String,
}

const STATUS: &str = r#"
. /etc/os-release 2>/dev/null
pm=none
for c in apt-get dnf pacman zypper; do
    if command -v "$c" >/dev/null 2>&1; then pm=$c; break; fi
done
echo "pm|$pm"
echo "os|${PRETTY_NAME:-Linux}"
echo "systemd|$([ -d /run/systemd/system ] && echo yes || echo no)"
check() {
    id=$1; cmd=$2; shift 2
    p=$(command -v "$cmd" 2>/dev/null)
    # PATH has the folders of Windows too. Docker Desktop's "docker" there only says how to set it up.
    case "$p" in /mnt/[a-z]/*|*/"Program Files"/*) p= ;; esac
    if [ -n "$p" ]; then
        v=$("$cmd" "$@" 2>&1 </dev/null | head -n 1)
        echo "tool|$id|$(readlink -f "$p")|$v"
    fi
}
"#;

/// Prints the package manager, the system and each installed tool.
pub fn status_script() -> String {
    let checks = TOOLS.iter().filter_map(|tool| {
        let package = tool.linux.as_ref()?;
        Some(format!("check {} {} {}\n", tool.id, package.command, package.version_arg))
    });
    format!("{STATUS}{}", checks.collect::<String>())
}

/// Reads what is installed. Starts the distribution.
pub fn status(wsl: &Wsl, distro: &str) -> Result<(Info, Vec<Status>), String> {
    let output = wsl.script(distro, &status_script(), &[])?;
    let user = wsl.user_script(distro, "id -un")?;
    Ok(parse_status(&output, user.trim()))
}

pub fn parse_status(output: &str, user: &str) -> (Info, Vec<Status>) {
    let value = |name: &str| {
        output.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('|')).map(|value| value.trim().to_string())
    };
    let info = Info {
        manager: value("pm").unwrap_or_else(|| "none".into()),
        os: value("os").unwrap_or_else(|| "Linux".into()),
        systemd: value("systemd").as_deref() == Some("yes"),
        user: user.into(),
    };

    let status = |tool: &'static Tool| {
        let Some(package) = &tool.linux else {
            return Status::unsupported(tool, tool.linux_note.unwrap_or_default().into());
        };
        if info.manager == "none" {
            let note = "This distribution has no supported package manager (apt, dnf, pacman or zypper).";
            return Status::unsupported(tool, note.into());
        }
        if manager_index(&info.manager).and_then(|index| package.packages[index]).is_none() {
            return Status::unsupported(tool, format!("Not packaged for {} distributions.", info.manager));
        }

        let mut status = Status { note: tool.linux_note.map(String::from), ..Status::new(tool) };
        let found = value(&format!("tool|{}", tool.id));
        if let Some((path, version)) = found.as_deref().and_then(|found| found.split_once('|')) {
            status.installed = true;
            status.version = find_version(version).map(String::from);
            // Docker Desktop's WSL integration links its own docker into the distribution.
            if path.contains("docker-desktop") {
                status.elsewhere = Some("Provided by Docker Desktop's WSL integration. Manage it in Docker Desktop.");
            }
        }
        status
    };
    let rows = TOOLS.iter().map(status).collect();
    (info, rows)
}

/// The shell script for a change. It never asks anything; $1 is the user the distribution logs in as.
pub fn change_script(tool: &Tool, change: Change, manager: &str) -> Result<String, String> {
    let package = tool.linux.as_ref().ok_or_else(|| format!("{} is not offered for WSL.", tool.name))?;
    let index = manager_index(manager);
    let packages = index
        .and_then(|index| package.packages[index])
        .ok_or_else(|| format!("{} is not packaged for {manager}.", tool.name))?;
    let optional = index.and_then(|index| package.optional[index]);

    // Arch does not support installing from a newer package list without upgrading the rest.
    let (install, update, remove) = match manager {
        "apt-get" => ("apt-get install -y", "apt-get install -y --only-upgrade", "apt-get remove -y"),
        "dnf" => ("dnf install -y", "dnf upgrade -y", "dnf remove -y"),
        "pacman" => {
            let sync = "pacman -Syu --noconfirm --needed";
            (sync, sync, "pacman -R --noconfirm")
        }
        _ => ("zypper --non-interactive install", "zypper --non-interactive update", "zypper --non-interactive remove"),
    };

    let mut script = String::from("set -e\n");
    if manager == "apt-get" {
        script += "export DEBIAN_FRONTEND=noninteractive\n";
        if change != Change::Uninstall {
            script += "apt-get update\n";
        }
    }
    if manager == "pacman" && change != Change::Uninstall {
        script += "echo \"Arch Linux does not support partial upgrades, so its other packages are updated too.\"\n";
    }
    match change {
        Change::Install => {
            script += &format!("{install} {packages}\n");
            if let Some(optional) = optional {
                // Not every release has these, so a failure is not fatal.
                script += &format!("{install} {optional} || echo \"Skipped optional packages: {optional}\"\n");
            }
            script += package.post_install;
        }
        Change::Update => script += &format!("{update} {packages}\n"),
        Change::Uninstall => {
            if let Some(optional) = optional {
                // First, because they can need the others. They may never have been installed.
                script += &format!("{remove} {optional} || echo \"Skipped optional packages: {optional}\"\n");
            }
            script += &format!("{remove} {packages}\n");
        }
    }
    script += "echo \"Done.\"\n";
    Ok(script)
}
