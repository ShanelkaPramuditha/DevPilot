//! Runs PowerShell scripts, for the parts of Windows that have no simpler way in.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::{run_elevated, windows_folder};
use crate::process;

/// A script is passed as Base64 of its UTF-16 text, which needs no quoting.
fn arguments(script: &str) -> Vec<String> {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let options = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"];
    options.map(String::from).into_iter().chain([STANDARD.encode(bytes)]).collect()
}

fn program() -> PathBuf {
    windows_folder().join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Runs a script without a window and returns what it wrote.
pub fn run_powershell(script: &str) -> Result<String, String> {
    let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8\n{script}");
    let output = process::run(&program(), &arguments(&script), None, Some(Duration::from_secs(60)))?;
    if output.succeeded() { Ok(output.stdout) } else { Err(output.stderr) }
}

/// Runs a script as administrator, after Windows asked the user, and waits for it.
pub fn run_powershell_elevated(script: &str) -> Result<(), String> {
    // An elevated program has no pipe to this one, so it leaves its error in a file.
    // Its name cannot be guessed, so nothing can wait there for the administrator to write to it.
    let name = format!("devpilot-{:016x}.log", RandomState::new().build_hasher().finish());
    let log = std::env::temp_dir().join(name);
    let result = run_elevated(&program(), &arguments(&with_log(script, &log.to_string_lossy())).join(" "), false);
    let message = std::fs::read(&log).map(|bytes| process::decode(&bytes)).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    match result? {
        0 => Ok(()),
        code if message.trim().is_empty() => Err(format!("PowerShell exited with code {code}.")),
        _ => Err(message.trim().into()),
    }
}

/// It ends with "exit 0", because PowerShell would otherwise pass on that the last program failed,
/// such as netsh when there is nothing to delete. What matters is thrown.
fn with_log(script: &str, log: &str) -> String {
    let log = log.replace('\'', "''");
    format!(
        "$ErrorActionPreference = 'Stop'\ntry {{\n{script}\n}} catch {{\n    $_.Exception.Message | Out-File \
         -LiteralPath '{log}' -Encoding utf8\n    exit 1\n}}\nexit 0"
    )
}
