//! The settings DevPilot can edit in /etc/wsl.conf and .wslconfig. Keys that are not listed here
//! are kept as they are and can be edited as text.

use std::path::PathBuf;

use super::Wsl;
use crate::core::format;
use crate::core::ini::Ini;
use crate::platform;

/// How a setting is edited and checked. An empty value always means the default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Default, On or Off.
    Bool,
    /// Default or one of a list.
    Choice,
    Text,
    /// A size such as 4GB.
    Size,
    /// A whole number.
    Number,
}

/// One setting, shown as a row.
#[derive(Clone, Debug)]
pub struct Definition {
    /// The heading it is shown under.
    pub group: &'static str,
    pub section: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    /// What WSL uses when it is not set.
    pub default: String,
    pub choices: Vec<String>,
}

type Row = (&'static str, &'static str, &'static str, &'static str, Kind, &'static str, &'static str);

fn define(group: &'static str, rows: &[Row]) -> Vec<Definition> {
    let define = |&(section, key, label, default, kind, choices, description): &Row| Definition {
        group,
        section,
        key,
        label,
        description,
        kind,
        default: default.into(),
        choices: choices.split_whitespace().map(String::from).collect(),
    };
    rows.iter().map(define).collect()
}

/// The settings of one distribution, in /etc/wsl.conf. `users` are offered as the default user.
pub fn for_distro(users: &Users) -> Vec<Definition> {
    use Kind::*;
    let mut all = define(
        "Startup",
        &[
            (
                "boot",
                "systemd",
                "systemd",
                "Off",
                Bool,
                "",
                "Run systemd as PID 1 so services (docker, snap, ssh...) start like on a normal Linux machine.",
            ),
            (
                "boot",
                "command",
                "Startup command",
                "None",
                Text,
                "",
                "Command run as root each time the distribution starts.",
            ),
            (
                "user",
                "default",
                "Default user",
                "User created at install",
                Choice,
                "",
                "User that terminals and commands run as.",
            ),
        ],
    );
    all.extend(define(
        "Windows integration",
        &[
            (
                "interop",
                "enabled",
                "Run Windows programs",
                "On",
                Bool,
                "",
                "Allow starting Windows programs such as explorer.exe or code from Linux.",
            ),
            (
                "interop",
                "appendWindowsPath",
                "Add Windows PATH",
                "On",
                Bool,
                "",
                "Add the Windows PATH to the Linux PATH. Turning it off makes command lookups faster.",
            ),
            ("automount", "enabled", "Mount Windows drives", "On", Bool, "", "Mount drives such as C: under /mnt/c."),
            ("automount", "root", "Drive mount folder", "/mnt/", Text, "", "Folder where Windows drives are mounted."),
            (
                "automount",
                "options",
                "Drive mount options",
                "None",
                Text,
                "",
                "Options for Windows drives, for example metadata,umask=22,fmask=11 to keep Linux file permissions.",
            ),
            (
                "automount",
                "mountFsTab",
                "Apply /etc/fstab",
                "On",
                Bool,
                "",
                "Mount the entries in /etc/fstab at startup. Needed for automatic folder mounts.",
            ),
        ],
    ));
    all.extend(define(
        "Network",
        &[
            ("network", "hostname", "Host name", "Windows computer name", Text, "", "Host name of the distribution."),
            (
                "network",
                "generateHosts",
                "Generate /etc/hosts",
                "On",
                Bool,
                "",
                "Let WSL write /etc/hosts from the Windows hosts file.",
            ),
            (
                "network",
                "generateResolvConf",
                "Generate /etc/resolv.conf",
                "On",
                Bool,
                "",
                "Let WSL write the DNS settings. Turn off to use your own DNS servers.",
            ),
        ],
    ));

    if let Some(user) = all.iter_mut().find(|d| (d.section, d.key) == ("user", "default")) {
        user.choices = users.names.clone();
        if let Some(current) = &users.current {
            user.default = format!("current: {current}");
        }
    }
    all
}

/// The settings all WSL 2 distributions share, in %UserProfile%\.wslconfig.
pub fn shared() -> Vec<Definition> {
    use Kind::*;
    let mut all = define(
        "Resource limits",
        &[
            (
                "wsl2",
                "memory",
                "Memory limit",
                "50% of RAM",
                Size,
                "",
                "Most memory the WSL 2 VM may use, for example 4GB.",
            ),
            ("wsl2", "processors", "Processors", "all", Choice, "", "Number of logical processors the VM may use."),
            (
                "wsl2",
                "swap",
                "Swap size",
                "25% of memory",
                Size,
                "",
                "Size of the swap file, for example 2GB. 0 turns swap off.",
            ),
            ("wsl2", "swapFile", "Swap file", r"%Temp%\swap.vhdx", Text, "", "Windows path of the swap file."),
            (
                "experimental",
                "autoMemoryReclaim",
                "Reclaim memory",
                "WSL default",
                Choice,
                "disabled gradual dropCache",
                "Give unused cached memory back to Windows. gradual frees it slowly, dropCache frees it all when idle.",
            ),
            (
                "wsl2",
                "vmIdleTimeout",
                "Idle shutdown (ms)",
                "60000",
                Number,
                "",
                "Milliseconds the VM stays on with nothing running before it shuts down. -1 keeps it on.",
            ),
        ],
    );
    all.extend(define(
        "Disks",
        &[
            (
                "wsl2",
                "defaultVhdSize",
                "Default disk size",
                "1TB",
                Size,
                "",
                "Maximum size of virtual disks for newly installed distributions, for example 512GB.",
            ),
            (
                "experimental",
                "sparseVhd",
                "Sparse disks",
                "Off",
                Bool,
                "",
                "New distributions use disk files that give freed space back to Windows automatically.",
            ),
        ],
    ));
    all.extend(define(
        "Networking",
        &[
            (
                "wsl2",
                "networkingMode",
                "Networking mode",
                "nat",
                Choice,
                "nat mirrored",
                "nat uses a private network; mirrored shares the Windows network (better VPN and IPv6 support).",
            ),
            (
                "wsl2",
                "localhostForwarding",
                "Localhost forwarding",
                "On",
                Bool,
                "",
                "Reach servers running in Linux from Windows at localhost.",
            ),
            ("wsl2", "dnsTunneling", "DNS tunneling", "On", Bool, "", "Resolve DNS through Windows. Helps with VPNs."),
            ("wsl2", "firewall", "Windows Firewall", "On", Bool, "", "Apply Windows Firewall rules to WSL traffic."),
            ("wsl2", "autoProxy", "Use Windows proxy", "On", Bool, "", "Use the proxy configured in Windows."),
        ],
    ));
    all.extend(define(
        "Features",
        &[
            ("wsl2", "guiApplications", "Linux GUI apps", "On", Bool, "", "Run Linux GUI applications (WSLg)."),
            (
                "wsl2",
                "nestedVirtualization",
                "Nested virtualization",
                "On",
                Bool,
                "",
                "Allow running virtual machines inside WSL, for example for Android emulators.",
            ),
        ],
    ));

    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    for definition in &mut all {
        match definition.key {
            "memory" => {
                if let Some(total) = platform::total_memory() {
                    definition.default = format!("50% of RAM, {}", format::size(Some(total / 2)));
                }
            }
            "processors" => {
                definition.default = format!("all {cores}");
                definition.choices = (1..=cores).map(|n| n.to_string()).collect();
            }
            _ => {}
        }
    }
    all
}

/// A config file being edited: its text, and the values as typed in the form.
pub struct Config {
    pub definitions: Vec<Definition>,
    /// One per definition; empty means the default.
    pub values: Vec<String>,
    document: Ini,
    saved: String,
}

impl Config {
    pub fn new(definitions: Vec<Definition>, text: &str) -> Self {
        let document = Ini::parse(text);
        let saved = document.to_string();
        let mut config = Self { definitions, values: Vec::new(), document, saved };
        config.load_values();
        config
    }

    fn load_values(&mut self) {
        let value = |d: &Definition| {
            let saved = self.document.get(d.section, d.key).unwrap_or_default();
            let text = Some(d.kind).filter(|kind| *kind == Kind::Text).and_then(|_| read_text(saved));
            text.unwrap_or_else(|| saved.into())
        };
        self.values = self.definitions.iter().map(value).collect();
    }

    pub fn text(&self) -> String {
        self.document.to_string()
    }

    /// Replaces the file by text the user typed.
    pub fn set_text(&mut self, text: &str) {
        self.document = Ini::parse(text);
        self.load_values();
    }

    /// Copies the form into the file. Returns what is wrong; those values are left out.
    pub fn apply(&mut self) -> Vec<String> {
        let mut problems = Vec::new();
        for (definition, value) in self.definitions.iter().zip(&self.values) {
            let value = value.trim();
            let saved = self.document.get(definition.section, definition.key).unwrap_or_default();
            // A wrong value that was already in the file is kept and is not the user's mistake, except
            // for the ones that earlier versions of DevPilot wrote.
            let unchanged = match definition.kind {
                Kind::Size => {
                    let wrong = |size: String| size == "0" || value.contains('.');
                    value == saved && !normalize_size(value).is_some_and(wrong)
                }
                Kind::Text => match read_text(saved) {
                    Some(text) => value == text,
                    None => value == saved && !saved.contains('\\'),
                },
                _ => value == saved,
            };
            if unchanged {
                continue;
            }

            let checked = match definition.kind {
                _ if value.is_empty() => Ok(String::new()),
                Kind::Size => normalize_size(value).ok_or("enter a size such as 4GB or 512MB."),
                Kind::Number if value.parse::<i32>().is_ok() => Ok(value.into()),
                Kind::Number => Err("enter a whole number."),
                Kind::Text => Ok(write_text(value)),
                _ => Ok(value.into()),
            };
            match checked {
                Ok(value) => self.document.set(definition.section, definition.key, &value),
                Err(problem) => problems.push(format!("{}: {problem}", definition.label)),
            }
        }
        problems
    }

    pub fn changed(&self) -> bool {
        self.text() != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.text();
        self.load_values();
    }
}

/// A text from a config file as it was meant: there, a backslash marks a backslash or quote as part
/// of the text. `None` when it is not written that way.
fn read_text(saved: &str) -> Option<String> {
    let mut text = String::new();
    let mut chars = saved.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.push(chars.next().filter(|next| matches!(next, '\\' | '"'))?),
            '"' => return None,
            _ => text.push(c),
        }
    }
    Some(text)
}

/// A text the way WSL reads it. It ignores the whole line when a backslash is not doubled, and starts
/// a comment at each "#" outside quotes. What was typed in that form already is not changed twice.
fn write_text(typed: &str) -> String {
    let inner = typed.strip_prefix('"').and_then(|text| text.strip_suffix('"'));
    let (typed, meant) = match inner.and_then(read_text) {
        Some(meant) => (inner.unwrap_or(typed), Some(meant)),
        None => (typed, read_text(typed)),
    };
    let text = meant.unwrap_or_else(|| typed.into()).replace('\\', r"\\").replace('"', "\\\"");
    if text.contains('#') { format!("\"{text}\"") } else { text }
}

/// Nobody means this many gigabytes, so a number without a unit is bytes from here on.
const SMALLEST_BYTE_COUNT: f64 = 1048576.0;

/// A size in WSL's form: "4", "4 gb" → "4GB". A small number means gigabytes; a large one is a
/// byte count, as WSL reads it. WSL rejects "0GB", so zero has no unit, and "1.5GB", which is written
/// as "1536MB".
pub fn normalize_size(input: &str) -> Option<String> {
    let input = input.trim();
    let split = input.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(input.len());
    let (number, unit) = input.split_at(split);
    let digits_around_dot = number.split('.').all(|part| !part.is_empty()) && number.matches('.').count() <= 1;
    let amount: f64 = number.parse().ok().filter(|_| digits_around_dot)?;
    let unit = match unit.trim().to_ascii_uppercase().as_str() {
        "" if amount >= SMALLEST_BYTE_COUNT => "",
        "" | "G" | "GB" => "GB",
        "K" | "KB" => "KB",
        "M" | "MB" => "MB",
        "T" | "TB" => "TB",
        "B" => "B",
        _ => return None,
    };
    if amount == 0.0 {
        return Some("0".into());
    }
    if amount.fract() == 0.0 {
        return Some(format!("{}{unit}", number.split('.').next().unwrap_or(number)));
    }
    let smaller = match unit {
        "TB" => "GB",
        "GB" => "MB",
        "MB" => "KB",
        "KB" => "B",
        _ => return None,
    };
    Some(format!("{}{smaller}", (amount * 1024.0).round()))
}

/// The people who can log in to a distribution, and the one it starts as.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Users {
    pub names: Vec<String>,
    pub current: Option<String>,
}

// $1: the new file
const WRITE: &str = r#"
set -e
if [ -f /etc/wsl.conf ]; then cp /etc/wsl.conf /etc/wsl.conf.devpilot.bak; fi
printf '%s' "$1" > /etc/wsl.conf
chmod 644 /etc/wsl.conf
"#;

const USERS: &str = r#"
awk -F: '$3 >= 1000 && $3 < 60000 { print $1 }' /etc/passwd
echo root
echo '--- current ---'
id -un
"#;

impl Wsl {
    /// The text of /etc/wsl.conf; empty when there is none. Starts the distribution.
    pub fn read_conf(&self, distro: &str) -> Result<String, String> {
        self.script(distro, "cat /etc/wsl.conf 2>/dev/null || true", &[])
    }

    /// Replaces /etc/wsl.conf and keeps the old one as wsl.conf.devpilot.bak. It applies after a restart.
    pub fn write_conf(&self, distro: &str, text: &str) -> Result<(), String> {
        let script = format!("set -- {}\n{WRITE}", super::quote(text));
        self.script(distro, &script, &[]).map(drop)
    }

    pub fn users(&self, distro: &str) -> Result<Users, String> {
        let text = self.user_script(distro, USERS)?;
        let (names, current) = text.split_once("--- current ---").unwrap_or((&text, ""));
        let mut users = Users::default();
        for name in super::lines(names).map(str::trim) {
            if !users.names.iter().any(|known| known == name) {
                users.names.push(name.into());
            }
        }
        users.current = Some(current.trim().to_string()).filter(|name| !name.is_empty());
        Ok(users)
    }
}

/// %UserProfile%\.wslconfig, which may not exist.
pub fn shared_path() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".wslconfig"))
}

/// The text of the shared config file; empty when there is none.
pub fn read_shared(path: &std::path::Path) -> Result<String, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error.to_string()),
    };
    let text = super::decode(&bytes);
    // Saving would write the replacement characters over the original ones.
    if text.contains('\u{FFFD}') { Err("It is not a UTF-8 text file.".into()) } else { Ok(text) }
}

/// Replaces the shared config file and keeps the old one as .wslconfig.devpilot.bak.
pub fn write_shared(path: &std::path::Path, text: &str) -> Result<(), String> {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".devpilot.bak");
    if path.exists() {
        std::fs::copy(path, backup).map_err(|error| error.to_string())?;
    }
    std::fs::write(path, text.replace("\r\n", "\n").replace('\n', "\r\n")).map_err(|error| error.to_string())
}
