//! Windows folders mounted into a distribution with drvfs. Persistent mounts are lines in
//! /etc/fstab, which WSL applies each time the distribution starts.

use std::collections::BTreeMap;

use super::{Wsl, lines};
use crate::core::ini::Ini;

#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub windows_path: String,
    pub linux_path: String,
    pub mounted: bool,
    /// Listed in /etc/fstab.
    pub persistent: bool,
    pub read_only: bool,
}

/// The user a distribution logs in as, who owns mounted files.
#[derive(Clone, Debug, PartialEq)]
pub struct User {
    pub uid: String,
    pub gid: String,
    pub home: String,
}

// Paths in /proc/mounts and /etc/fstab have backslash, space and tab as octal numbers.
const HELPERS: &str = r#"
esc() { printf '%s' "$1" | sed -e 's/\\/\\134/g' -e 's/ /\\040/g' -e 's/	/\\011/g'; }
is_mounted() { D="$(esc "$1")" awk '$2 == ENVIRON["D"] { f = 1 } END { exit !f }' /proc/mounts; }
in_fstab() { [ -f /etc/fstab ] && D="$(esc "$1")" awk '!/^[[:space:]]*#/ && $3 == "drvfs" && $2 == ENVIRON["D"] { f = 1 } END { exit !f }' /etc/fstab; }
"#;

const LIST: &str = r#"
cat /proc/mounts
echo '--- wsl.conf ---'
cat /etc/wsl.conf 2>/dev/null || true
echo
echo '--- fstab ---'
cat /etc/fstab 2>/dev/null || true
"#;

const USER: &str = r#"
id -u
id -g
printf '%s\n' "$HOME"
"#;

// $1 Windows folder, $2 Linux folder, $3 mount options, $4 1 to add to /etc/fstab, $5 uid, $6 gid
const ADD: &str = r#"
set -e
src="$1"; dst="$2"; opts="$3"; persist="$4"; uid="$5"; gid="$6"

if is_mounted "$dst"; then
    echo "$dst is already a mount point." >&2; exit 1
fi
if [ -e "$dst" ] && [ ! -d "$dst" ]; then
    echo "$dst already exists and is not a folder." >&2; exit 1
fi
if [ -d "$dst" ] && [ -n "$(ls -A "$dst")" ]; then
    echo "The Linux folder $dst is not empty. Choose an empty or new folder so no files are hidden." >&2; exit 1
fi
if [ "$persist" = 1 ] && in_fstab "$dst"; then
    echo "/etc/fstab already has an entry for $dst." >&2; exit 1
fi

# Folders created here belong to the user.
top=""; p="$dst"
while [ ! -e "$p" ]; do top="$p"; p="$(dirname "$p")"; done
mkdir -p "$dst"
if [ -n "$top" ]; then chown -R "$uid:$gid" "$top"; fi

mount -t drvfs "$src" "$dst" -o "$opts"

if [ "$persist" = 1 ]; then
    touch /etc/fstab
    cp /etc/fstab /etc/fstab.devpilot.bak
    if [ -s /etc/fstab ] && [ -n "$(tail -c 1 /etc/fstab)" ]; then echo >> /etc/fstab; fi
    printf '%s %s drvfs %s 0 0\n' "$(esc "$src")" "$(esc "$dst")" "$opts" >> /etc/fstab
fi
"#;

const MOUNT: &str = r#"
set -e
if is_mounted "$1"; then exit 0; fi
mount "$1"
"#;

const UNMOUNT: &str = r#"
set -e
if is_mounted "$1"; then umount "$1"; fi
"#;

const REMOVE: &str = r#"
set -e
dst="$1"
if is_mounted "$dst"; then umount "$dst"; fi
if in_fstab "$dst"; then
    cp /etc/fstab /etc/fstab.devpilot.bak
    tmp="$(mktemp)"
    D="$(esc "$dst")" awk '!(!/^[[:space:]]*#/ && $3 == "drvfs" && $2 == ENVIRON["D"])' /etc/fstab > "$tmp"
    cat "$tmp" > /etc/fstab
    rm -f "$tmp"
fi
# Remove the mount point if it was left empty.
rmdir "$dst" 2>/dev/null || true
"#;

impl Wsl {
    /// The Windows folders mounted now or listed in /etc/fstab. Starts the distribution.
    pub fn mounts(&self, distro: &str) -> Result<Vec<Mount>, String> {
        self.script(distro, LIST, &[]).map(|text| parse(&text))
    }

    /// The user the distribution logs in as; root when it cannot be read.
    pub fn default_user(&self, distro: &str) -> Result<User, String> {
        let text = self.user_script(distro, USER)?;
        let found: Vec<&str> = lines(&text).map(str::trim).collect();
        let [uid, gid, home] = found[..] else {
            return Ok(User { uid: "0".into(), gid: "0".into(), home: "/root".into() });
        };
        Ok(User { uid: uid.into(), gid: gid.into(), home: home.into() })
    }

    /// Mounts a Windows folder at an empty or new Linux folder, owned by `user`. A persistent mount
    /// is also added to /etc/fstab, with the old file kept as fstab.devpilot.bak.
    pub fn add_mount(&self, distro: &str, mount: &Mount, user: &User) -> Result<(), String> {
        let options = format!("uid={},gid={}{}", user.uid, user.gid, if mount.read_only { ",ro" } else { "" });
        // Forward slashes need no escaping in /etc/fstab.
        let source = mount.windows_path.trim_end_matches('\\').replace('\\', "/");
        let persistent = if mount.persistent { "1" } else { "0" };
        self.mount_script(distro, ADD, &[&source, &mount.linux_path, &options, persistent, &user.uid, &user.gid])
    }

    /// Mounts a folder that is listed in /etc/fstab.
    pub fn mount(&self, distro: &str, linux_path: &str) -> Result<(), String> {
        self.mount_script(distro, MOUNT, &[linux_path])
    }

    /// Unmounts a folder; a persistent one comes back at the next start.
    pub fn unmount(&self, distro: &str, linux_path: &str) -> Result<(), String> {
        self.mount_script(distro, UNMOUNT, &[linux_path])
    }

    /// Unmounts a folder and removes it from /etc/fstab. The Windows files are not touched.
    pub fn remove_mount(&self, distro: &str, linux_path: &str) -> Result<(), String> {
        self.mount_script(distro, REMOVE, &[linux_path])
    }

    fn mount_script(&self, distro: &str, script: &str, args: &[&str]) -> Result<(), String> {
        // wsl.exe changes some characters in arguments, so the paths travel inside the script.
        let args: Vec<String> = args.iter().map(|arg| super::quote(arg)).collect();
        self.script(distro, &format!("set -- {}\n{HELPERS}{script}", args.join(" ")), &[]).map(drop)
    }
}

/// Folders that must never be mounted over.
const PROTECTED: &str =
    "/ /bin /boot /dev /etc /home /lib /lib32 /lib64 /media /mnt /opt /proc /root /run /sbin /srv /sys /tmp /usr /var";

/// Expands "~", tidies the path and checks that it is a safe place to mount.
pub fn check_linux_path(input: &str, user: &User) -> Result<String, String> {
    let input = input.trim();
    let home = user.home.trim_end_matches('/');
    let path = match input.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => input.into(),
    };
    if !path.starts_with('/') {
        return Err("Enter a full Linux path, for example ~/projects or /home/me/projects.".into());
    }

    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if path.contains(char::is_control) || parts.iter().any(|part| matches!(*part, "." | "..")) {
        return Err("The Linux path contains characters or parts that are not allowed.".into());
    }

    let path = format!("/{}", parts.join("/"));
    let is_drive = matches!(parts[..], ["mnt", drive] if drive.len() == 1);
    let in_system = parts.len() > 1 && matches!(parts[0], "proc" | "sys" | "dev");
    if PROTECTED.split(' ').any(|folder| folder == path) || path == home || is_drive || in_system {
        return Err(format!(
            "{path} is a system folder and cannot be used. Choose a new folder, for example ~/projects."
        ));
    }
    Ok(path)
}

/// "~/folder-name" for a Windows folder; empty for a whole drive.
pub fn suggest_linux_path(windows_path: &str) -> String {
    let path = windows_path.trim().trim_end_matches(['\\', '/']);
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    if name.is_empty() || name.contains(':') { String::new() } else { format!("~/{}", name.replace(' ', "-")) }
}

/// Reads what `LIST` prints. Drives that WSL mounts by itself, such as /mnt/c, are left out.
pub fn parse(output: &str) -> Vec<Mount> {
    let (current, fstab) = output.split_once("--- fstab ---").unwrap_or((output, ""));
    let (mounted, conf) = current.split_once("--- wsl.conf ---").unwrap_or((current, ""));
    let conf = Ini::parse(conf);
    let root = conf.get("automount", "root").unwrap_or("/mnt/").trim_end_matches('/');

    let mounted = parse_table(mounted, &["drvfs", "9p", "virtiofs"]);
    let persistent = parse_table(fstab, &["drvfs"]);
    let mut paths: Vec<&String> = mounted.keys().chain(persistent.keys()).collect();
    paths.sort();
    paths.dedup();

    let by_wsl = |source: &str, path: &str| {
        let Some(drive) = source.strip_suffix(":\\") else {
            return false;
        };
        [format!("/mnt/{drive}"), format!("{root}/{drive}")].iter().any(|place| place.eq_ignore_ascii_case(path))
    };
    let mount = |path: &String| {
        let (now, saved) = (mounted.get(path), persistent.get(path));
        let (source, _) = saved.or(now)?;
        if saved.is_none() && by_wsl(source, path) {
            return None;
        }
        Some(Mount {
            windows_path: source.clone(),
            linux_path: path.clone(),
            mounted: now.is_some(),
            persistent: saved.is_some(),
            read_only: now.or(saved)?.1,
        })
    };
    paths.into_iter().filter_map(mount).collect()
}

/// Linux path → Windows path and whether it is read-only, from /proc/mounts or /etc/fstab.
fn parse_table(text: &str, types: &[&str]) -> BTreeMap<String, (String, bool)> {
    let entry = |line: &str| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [source, path, kind, options, ..] = fields[..] else {
            return None;
        };
        if line.trim_start().starts_with('#') || !types.contains(&kind) {
            return None;
        }

        // WSL 1 has the Windows path as the source; WSL 2 can have it in the options.
        let candidates =
            std::iter::once(source).chain(options.split([',', ';']).filter_map(|o| o.strip_prefix("path=")));
        let source = candidates.map(unescape).find(|source| is_windows_path(source))?;
        let mut source = source.replace('/', "\\").trim_end_matches('\\').to_string();
        if source.len() == 2 {
            // "D:" alone would mean the current folder of that drive.
            source.push('\\');
        }
        Some((unescape(path), (source, options.split(',').any(|option| option == "ro"))))
    };
    lines(text).filter_map(entry).collect()
}

fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(r"\\")
        || path.starts_with("//")
        || (bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// Turns "\040" back into a space.
fn unescape(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let octal = tail.get(..3).and_then(|digits| std::str::from_utf8(digits).ok());
        match octal.and_then(|digits| u8::from_str_radix(digits, 8).ok()).filter(|_| *first == b'\\') {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[3..];
            }
            None => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
