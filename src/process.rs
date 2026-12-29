//! Runs console programs without a window.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::platform;

/// What a finished program returned.
pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn succeeded(&self) -> bool {
        self.code == Some(0)
    }
}

/// A command that runs without a window. wsl.exe is asked for UTF-8; other programs ignore that.
pub fn hidden(program: &Path, args: &[impl AsRef<OsStr>]) -> Command {
    let mut command = Command::new(program);
    command.args(args).env("WSL_UTF8", "1");
    platform::without_window(&mut command);
    command
}

fn start(program: &Path, args: &[impl AsRef<OsStr>], stdin: Option<&str>) -> Result<Child, String> {
    let mut child = hidden(program, args)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start {}: {error}", name(program)))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // On its own thread, so a program that writes before it reads does not block. One that
        // exits early closes the pipe; its exit code says more than that error.
        let text = text.to_string();
        thread::spawn(move || pipe.write_all(text.as_bytes()));
    }
    Ok(child)
}

fn name(program: &Path) -> std::borrow::Cow<'_, str> {
    program.file_name().unwrap_or(program.as_os_str()).to_string_lossy()
}

/// Runs a program and returns everything it wrote. Without a timeout it waits as long as it takes.
pub fn run(
    program: &Path,
    args: &[impl AsRef<OsStr>],
    stdin: Option<&str>,
    timeout: Option<Duration>,
) -> Result<Output, String> {
    let mut child = start(program, args, stdin)?;
    // Read while it runs: a full pipe would stop the program.
    let stdout = read(child.stdout.take());
    let stderr = read(child.stderr.take());
    let end = timeout.map(|timeout| Instant::now() + timeout);
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if end.is_none_or(|end| Instant::now() < end) => thread::sleep(Duration::from_millis(10)),
            _ => {
                platform::kill_tree(&mut child);
                return Err(format!("{} did not respond in time.", name(program)));
            }
        }
    };
    Ok(Output { code, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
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

/// Runs a program and hands over each line it writes, as it is written. Setting `cancel` ends the
/// program and everything it started. Returns its exit code.
pub fn stream(
    program: &Path,
    args: &[impl AsRef<OsStr>],
    stdin: Option<&str>,
    on_line: &(dyn Fn(String) + Sync),
    cancel: &AtomicBool,
) -> Result<i32, String> {
    let mut child = start(program, args, stdin)?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    thread::scope(|scope| {
        scope.spawn(|| stdout.map(|pipe| split_lines(pipe, on_line)));
        scope.spawn(|| stderr.map(|pipe| split_lines(pipe, on_line)));
        loop {
            if cancel.load(Ordering::Relaxed) {
                platform::kill_tree(&mut child);
                let _ = child.wait();
                return Err(CANCELLED.into());
            }
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.code().unwrap_or(-1)),
                Ok(None) => thread::sleep(Duration::from_millis(30)),
                Err(error) => return Err(error.to_string()),
            }
        }
    })
}

/// What `stream` returns when it was cancelled.
pub const CANCELLED: &str = "Cancelled.";

/// Reports complete lines. A carriage return without a line feed draws a progress line again, so
/// only the newest text of such a line is reported.
pub fn split_lines(mut from: impl Read, on_line: &(dyn Fn(String) + Sync)) {
    let mut line = Vec::new();
    let mut returned = false;
    let flush = |line: &mut Vec<u8>| {
        let text = String::from_utf8_lossy(line).trim_end().to_string();
        line.clear();
        if !text.is_empty() {
            on_line(text);
        }
    };

    let mut buffer = [0; 4096];
    while let Ok(count @ 1..) = from.read(&mut buffer) {
        // Some programs write UTF-16, which is ASCII with zeros in between.
        for &byte in buffer[..count].iter().filter(|&&byte| byte != 0) {
            // Some programs end their lines with two of them.
            if byte != b'\r' && std::mem::take(&mut returned) && byte != b'\n' {
                line.clear();
            }
            match byte {
                b'\n' => flush(&mut line),
                b'\r' => returned = true,
                _ => line.push(byte),
            }
        }
    }
    flush(&mut line);
}

/// Text from a Windows program: UTF-8, or the UTF-16 that older versions of wsl.exe write.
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
