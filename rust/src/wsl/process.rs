//! Starts the real wsl.exe.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::{Background, Output, Runner};
use crate::platform;

/// Path to wsl.exe. Other systems use a program called "wsl" from PATH, for development.
pub fn program() -> PathBuf {
    if cfg!(windows) {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(windows).join("System32").join("wsl.exe")
    } else {
        "wsl".into()
    }
}

pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, args: &[&str], stdin: Option<&str>, timeout: Option<Duration>) -> Result<Output, String> {
        let mut child = hidden(args)
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(could_not_start)?;

        // Read while it runs: a full pipe would stop the program.
        let stdout = read(child.stdout.take());
        let stderr = read(child.stderr.take());
        if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // A program that exits early closes the pipe; its exit code says more than this error.
            let _ = pipe.write_all(text.as_bytes());
        }

        let code = wait(&mut child, timeout).ok_or_else(|| {
            platform::kill_tree(&mut child);
            format!("wsl.exe {} did not respond in time.", args.join(" "))
        })?;
        Ok(Output { code, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
    }

    fn start(&self, args: &[&str]) -> Result<Background, String> {
        let mut child = hidden(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(could_not_start)?;
        Ok(Box::new(move || child.try_wait().ok().flatten().map(|status| status.code().unwrap_or(-1))))
    }
}

fn hidden(args: &[&str]) -> Command {
    let mut command = Command::new(program());
    // Ask for UTF-8. Older versions ignore this and write UTF-16; see `decode`.
    command.args(args).env("WSL_UTF8", "1");
    platform::without_window(&mut command);
    command
}

fn could_not_start(error: std::io::Error) -> String {
    format!("Could not start wsl.exe: {error}")
}

fn read(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // Whatever arrived before an error is still worth showing.
            let _ = pipe.read_to_end(&mut bytes);
        }
        decode(&bytes)
    })
}

/// The exit code (`None` inside when the program was killed), or `None` when the time is up.
fn wait(child: &mut Child, timeout: Option<Duration>) -> Option<Option<i32>> {
    let Some(timeout) = timeout else {
        return Some(child.wait().ok().and_then(|status| status.code()));
    };

    let end = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code()),
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(10)),
            _ => return None,
        }
    }
}

/// Text from wsl.exe: UTF-8, or the UTF-16 that older versions write.
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]) || bytes.get(1) == Some(&0);
    let text = if utf16 {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };

    // Messages from Linux programs can be UTF-8 between UTF-16 ones.
    text.replace(['\0', '\u{feff}'], "")
}
