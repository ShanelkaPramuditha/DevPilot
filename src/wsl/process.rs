//! Starts the real wsl.exe.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::{Background, Output, Runner};
use crate::{platform, process};

/// Path to wsl.exe. Other systems use a program called "wsl" from PATH, for development.
pub fn program() -> PathBuf {
    if cfg!(windows) { platform::windows_folder().join(r"System32\wsl.exe") } else { "wsl".into() }
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, args: &[&str], stdin: Option<&str>, timeout: Option<Duration>) -> Result<Output, String> {
        process::run(&program(), args, stdin, timeout)
    }

    fn stream(
        &self,
        args: &[&str],
        stdin: &str,
        on_line: &(dyn Fn(String) + Sync),
        cancel: &AtomicBool,
    ) -> Result<i32, String> {
        process::stream(&program(), args, Some(stdin), on_line, cancel)
    }

    fn start(&self, args: &[&str]) -> Result<Background, String> {
        let mut child = process::hidden(&program(), args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Could not start wsl.exe: {error}"))?;
        Ok(Box::new(move || child.try_wait().ok().flatten().map(|status| status.code().unwrap_or(-1))))
    }
}
