//! Everything that talks to wsl.exe or reads WSL data.

pub mod catalog;
pub mod copies;
pub mod health;
pub mod mounts;
pub mod names;
mod process;
pub mod settings;
pub mod storage;
pub mod usage;
pub mod version;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

pub use crate::process::{Output, decode};
pub use process::{SystemRunner, program};

use crate::platform::{self, Storage};

/// What wsl.exe wrote, or its own words when it failed.
fn check(output: Output) -> Result<String, String> {
    if output.succeeded() {
        return Ok(output.stdout);
    }

    let message = format!("{}\n{}", output.stdout.trim(), output.stderr.trim());
    Err(match (message.trim(), output.code) {
        ("", Some(code)) => format!("wsl.exe exited with code {code}."),
        ("", None) => "wsl.exe was stopped.".into(),
        (text, _) => text.into(),
    })
}

/// Asks a program that was left running for its exit code; `None` while it still runs.
pub type Background = Box<dyn FnMut() -> Option<i32> + Send>;

/// Runs wsl.exe. The tests replace it, so they need neither Windows nor WSL.
pub trait Runner: Send + Sync {
    /// Runs wsl.exe hidden and waits for it. Without a timeout it waits as long as it takes.
    fn run(&self, args: &[&str], stdin: Option<&str>, timeout: Option<Duration>) -> Result<Output, String>;

    /// Runs wsl.exe hidden and hands over its output line by line, until `cancel` is set.
    fn stream(
        &self,
        args: &[&str],
        stdin: &str,
        on_line: &(dyn Fn(String) + Sync),
        cancel: &AtomicBool,
    ) -> Result<i32, String>;

    /// Starts wsl.exe hidden and leaves it running.
    fn start(&self, args: &[&str]) -> Result<Background, String>;

    /// Whether any distribution is registered, also when wsl.exe does not answer.
    fn has_distros(&self) -> bool {
        platform::has_distros()
    }

    /// Where a distribution is stored.
    fn storage(&self, distro: &str) -> Storage {
        platform::storage(distro)
    }
}

/// A distribution registered with WSL.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Distro {
    pub name: String,
    pub running: bool,
    /// The WSL version it uses: 1 or 2.
    pub version: u8,
    pub is_default: bool,
    /// Folder that holds its files.
    pub location: Option<String>,
    /// What its virtual disk file takes on the drive.
    pub disk_bytes: Option<u64>,
    /// Its virtual disk file; none for WSL 1.
    pub disk_file: Option<PathBuf>,
    /// Whether the disk file gives freed space back to Windows by itself.
    pub sparse: bool,
}

/// How long a script may take that only looks something up.
const SHORT: Duration = Duration::from_secs(60);
/// How long a script that reads or deletes many files can take.
const LONG: Duration = Duration::from_secs(30 * 60);

/// The commands DevPilot gives to wsl.exe. They block, so call them from a worker thread.
pub struct Wsl {
    runner: Box<dyn Runner>,
}

impl Wsl {
    pub fn new(runner: Box<dyn Runner>) -> Self {
        Self { runner }
    }

    /// Whether WSL itself is installed: Windows 11 has a wsl.exe even when it is not.
    pub fn is_installed(&self) -> bool {
        // "--version" is unknown to the older WSL that is part of Windows.
        ["--version", "--status"].iter().any(|arg| {
            let timeout = Some(Duration::from_secs(15));
            self.runner.run(&[arg], None, timeout).is_ok_and(|output| output.succeeded())
        })
    }

    /// The installed distributions; empty when there are none.
    pub fn list(&self) -> Result<Vec<Distro>, String> {
        let timeout = Some(Duration::from_secs(30));
        let output = self.runner.run(&["--list", "--verbose"], None, timeout)?;
        if !output.succeeded() {
            // wsl.exe also reports an error when nothing is installed.
            return if self.runner.has_distros() { check(output).map(|_| Vec::new()) } else { Ok(Vec::new()) };
        }

        let rows = parse_list(&output.stdout);

        // The state is translated on some systems; the names of the running ones are not.
        const KNOWN: [&str; 5] = ["Running", "Stopped", "Installing", "Uninstalling", "Converting"];
        let running = if rows.iter().all(|(_, state)| KNOWN.contains(&state.as_str())) {
            None
        } else {
            Some(self.runner.run(&["--list", "--running", "--quiet"], None, timeout)?.stdout)
        };

        Ok(rows
            .into_iter()
            .map(|(mut distro, state)| {
                distro.running = match &running {
                    Some(names) => names.lines().any(|name| name.trim().eq_ignore_ascii_case(&distro.name)),
                    None => state == "Running",
                };
                let storage = self.runner.storage(&distro.name);
                Distro {
                    location: storage.location,
                    disk_bytes: storage.disk_bytes,
                    disk_file: storage.disk_file,
                    sparse: storage.sparse,
                    ..distro
                }
            })
            .collect())
    }

    /// Name and friendly name of the distributions WSL offers to install.
    pub fn online(&self) -> Result<Vec<(String, String)>, String> {
        let timeout = Some(Duration::from_secs(60));
        let text = check(self.runner.run(&["--list", "--online"], None, timeout)?)?;

        // The table starts at the first line with columns separated by several spaces;
        // the introduction above it has none.
        let is_header = |line: &str| {
            let name = line.split(' ').next().unwrap_or_default();
            !name.is_empty() && line[name.len()..].starts_with("  ") && !line[name.len()..].trim().is_empty()
        };
        Ok(lines(&text)
            .skip_while(|line| !is_header(line))
            .skip(1)
            .filter_map(|line| line.trim().split_once(char::is_whitespace))
            .map(|(name, friendly)| (name.to_string(), friendly.trim().to_string()))
            .collect())
    }

    pub fn stop(&self, distro: &str) -> Result<(), String> {
        self.command(&["--terminate", distro])
    }

    pub fn set_default(&self, distro: &str) -> Result<(), String> {
        self.command(&["--set-default", distro])
    }

    /// Starts a distribution without a window and returns once it runs. WSL stops a distribution
    /// shortly after its last program exits, so a hidden "sleep infinity" keeps it running.
    pub fn start(&self, distro: &str) -> Result<(), String> {
        let mut exit_code = self.runner.start(&["--distribution", distro, "--exec", "sleep", "infinity"])?;
        for _ in 0..30 {
            thread::sleep(Duration::from_millis(500));
            if let Some(code) = exit_code() {
                return Err(format!("{distro} could not be started (wsl.exe exited with code {code})."));
            }

            if self.list()?.iter().any(|d| d.running && d.name.eq_ignore_ascii_case(distro)) {
                return Ok(());
            }
        }

        Err(format!("{distro} did not start within 15 seconds."))
    }

    /// Does something that stops one distribution, or all of them without `stops`. Those in `keep` that ran
    /// before are started again afterwards, also when it failed.
    pub fn keeping<T, E: From<String>>(
        &self,
        stops: Option<&str>,
        keep: &[String],
        task: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let is_stopped = |d: &Distro| d.running && stops.is_none_or(|name| name == d.name) && keep.contains(&d.name);
        // Without a list the task is still worth trying: an update of WSL can be what repairs it.
        let installed = if keep.is_empty() { Vec::new() } else { self.list().unwrap_or_default() };
        let ran: Vec<Distro> = installed.into_iter().filter(is_stopped).collect();
        let result = task(self);
        let started = ran.iter().map(|d| self.start(&d.name)).collect::<Result<Vec<_>, _>>();
        let value = result?;
        started.map_err(|error| E::from(format!("It is done, but then: {error}")))?;
        Ok(value)
    }

    pub fn restart(&self, distro: &str) -> Result<(), String> {
        self.stop(distro)?;
        self.start(distro)
    }

    /// Runs a shell script as root inside a distribution. It is sent on standard input, so it
    /// needs no quoting; the arguments become $1, $2...
    pub fn script(&self, distro: &str, script: &str, args: &[&str]) -> Result<String, String> {
        let mut all = vec!["--distribution", distro, "--user", "root", "--exec", "sh", "-s", "--"];
        all.extend(args);
        self.shell(&all, script, SHORT)
    }

    /// Runs a shell script that has to read or delete many files, as root or as the user. Each line is
    /// also handed over as it is written.
    pub fn long_script(
        &self,
        distro: &str,
        as_root: bool,
        script: &str,
        args: &[&str],
        on_line: &(dyn Fn(&str) + Sync),
    ) -> Result<String, String> {
        let mut all = vec!["--distribution", distro];
        if as_root {
            all.extend(["--user", "root"]);
        }
        all.extend(["--exec", "sh", "-s", "--"]);
        all.extend(args);

        let output = Mutex::new(String::new());
        let add = |line: String| {
            on_line(&line);
            let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
            output.push_str(&line);
            output.push('\n');
        };
        let too_long = AtomicBool::new(false);
        let code = thread::scope(|scope| {
            let (finished, wait) = channel::<()>();
            scope.spawn(|| {
                let wait = wait;
                if wait.recv_timeout(LONG) == Err(RecvTimeoutError::Timeout) {
                    too_long.store(true, Ordering::Relaxed);
                }
            });
            let code = self.runner.stream(&all, &script.replace("\r\n", "\n"), &add, &too_long);
            drop(finished);
            code
        });
        if too_long.load(Ordering::Relaxed) {
            return Err("wsl.exe did not respond in time.".into());
        }
        let stdout = output.into_inner().unwrap_or_else(PoisonError::into_inner);
        check(Output { code: Some(code?), stdout, stderr: String::new() })
    }

    /// Runs a shell script as the user the distribution logs in as.
    pub fn user_script(&self, distro: &str, script: &str) -> Result<String, String> {
        self.shell(&["--distribution", distro, "--exec", "sh", "-s"], script, SHORT)
    }

    fn shell(&self, args: &[&str], script: &str, timeout: Duration) -> Result<String, String> {
        // Linux shells need LF line endings.
        let script = script.replace("\r\n", "\n");
        check(self.runner.run(args, Some(&script), Some(timeout))?)
    }

    /// Runs a shell script as root and hands over its output line by line. It can take long, so
    /// only `cancel` ends it. Returns the exit code.
    pub fn stream_script(
        &self,
        distro: &str,
        script: &str,
        args: &[&str],
        on_line: &(dyn Fn(String) + Sync),
        cancel: &AtomicBool,
    ) -> Result<i32, String> {
        let mut all = vec!["--distribution", distro, "--user", "root", "--exec", "sh", "-s", "--"];
        all.extend(args);
        // Read as a whole and without the pipe as input, so no command in it can swallow the rest.
        self.runner.stream(&all, &format!("{{\n{script}\n}} </dev/null\n"), on_line, cancel)
    }

    fn command(&self, args: &[&str]) -> Result<(), String> {
        check(self.runner.run(args, None, None)?).map(drop)
    }
}

/// Text as one word of a shell script, whatever is in it.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Reads the "NAME STATE VERSION" table into distributions and their state as printed.
fn parse_list(text: &str) -> Vec<(Distro, String)> {
    lines(text)
        .skip(1)
        .filter_map(|line| {
            let line = line.trim();
            let (is_default, line) = match line.strip_prefix('*') {
                Some(rest) => (true, rest.trim_start()),
                None => (false, line),
            };

            // A name has no spaces, but a translated state can: "Wird ausgeführt".
            let (name, rest) = line.split_once(char::is_whitespace)?;
            let (state, version) = rest.trim().rsplit_once(char::is_whitespace)?;
            let distro = Distro { name: name.into(), version: version.parse().ok()?, is_default, ..Default::default() };
            Some((distro, state.trim().to_string()))
        })
        .collect()
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| !line.trim().is_empty())
}
