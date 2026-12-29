//! The SSH client config file and the OpenSSH client.

pub mod config;
pub mod keys;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::Duration;

use crate::{platform, process};
use config::Document;

const MISSING: &str = "The OpenSSH client was not found. Install it from Settings → System → Optional features → OpenSSH \
                       Client.";

/// %UserProfile%\.ssh
pub fn folder() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join(".ssh")
}

/// The file OpenSSH reads by itself.
pub fn default_config() -> PathBuf {
    folder().join("config")
}

/// The Windows OpenSSH client, or another one in PATH.
pub fn client() -> Option<PathBuf> {
    tool("ssh").or_else(|| platform::find_program("ssh.exe"))
}

/// A program of the OpenSSH client that is part of Windows.
fn tool(name: &str) -> Option<PathBuf> {
    if !cfg!(windows) {
        return platform::find_program(name);
    }
    let path = platform::windows_folder().join(r"System32\OpenSSH").join(format!("{name}.exe"));
    path.exists().then_some(path)
}

/// Reads a config file; a missing one is empty.
pub fn load(path: &Path) -> Result<Document, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Document::parse(text.strip_prefix('\u{feff}').unwrap_or(&text))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Document::parse("")),
        Err(error) => Err(format!("{} could not be read: {error}", path.display())),
    }
}

/// Saves a config file. The previous version is kept beside it, with ".devpilot.bak" added.
pub fn save(path: &Path, document: &Document) -> Result<(), String> {
    let write = || {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        if path.exists() {
            std::fs::copy(path, backup(path))?;
        }
        std::fs::write(path, document.to_string())
    };
    write().map_err(|error| format!("{} could not be saved: {error}", path.display()))
}

pub fn backup(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".devpilot.bak");
    name.into()
}

/// The option for a file that ssh does not read by itself.
fn config_arguments(config: &Path) -> Vec<OsString> {
    if config == default_config() { Vec::new() } else { vec!["-F".into(), config.into()] }
}

/// Opens an SSH session in a new window.
pub fn connect(alias: &str, config: &Path) -> Result<Child, String> {
    let mut args = config_arguments(config);
    args.push(alias.into());
    let client = client().ok_or(MISSING)?;
    match connect_arguments(&client, &args).filter(|_| cfg!(windows)) {
        Some(command) => platform::open_command_line(&command),
        None => platform::open_console(&client, &args),
    }
}

/// The arguments of cmd.exe that keep the window open when ssh itself fails, which it tells by 255.
/// `None` when they contain something that cmd.exe would read as its own.
pub fn connect_arguments(client: &Path, args: &[OsString]) -> Option<String> {
    let words = std::iter::once(client.as_os_str()).chain(args.iter().map(OsString::as_os_str));
    let quoted = |word: &OsStr| {
        let word = word.to_str().filter(|word| !word.contains(['"', '%']) && !word.contains(char::is_control))?;
        // A backslash before the closing quote would make it part of the text.
        (!word.ends_with('\\')).then(|| format!("\"{word}\""))
    };
    let command = words.map(quoted).collect::<Option<Vec<_>>>()?.join(" ");
    Some(format!("/s /c \"{command} & if errorlevel 255 pause\""))
}

/// Tries to log in with keys only, without asking anything.
pub fn test(alias: &str, config: &Path) -> Result<(), String> {
    let mut args = config_arguments(config);
    args.extend(["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", alias, "exit"].map(OsString::from));
    let output = process::run(&client().ok_or(MISSING)?, &args, None, Some(Duration::from_secs(30)))?;
    read_test(output.code, &output.stderr)
}

/// ssh exits with 255 when it cannot connect or log in. Any other code comes from the server, so the
/// login worked: GitHub, for example, logs in but refuses to run commands.
pub fn read_test(code: Option<i32>, error: &str) -> Result<(), String> {
    match (code, error.trim()) {
        (Some(255) | None, "") => Err("ssh could not connect and did not say why.".into()),
        (Some(255) | None, error) => Err(error.into()),
        _ => Ok(()),
    }
}

/// The command that connects, for a terminal.
pub fn command(alias: &str, config: &Path) -> String {
    if config == default_config() { format!("ssh {alias}") } else { format!("ssh -F \"{}\" {alias}", config.display()) }
}
