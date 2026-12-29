//! A stand-in for wsl.exe that answers from a script instead of starting programs.

// Each test file uses only some of these.
#![allow(dead_code)]

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devpilot::platform::Storage;
use devpilot::wsl::{Background, Output, Runner, Wsl};

type Answer = dyn Fn(&[&str], &str) -> Output + Send + Sync;

pub struct FakeWsl {
    calls: Arc<Mutex<Vec<String>>>,
    answer: Box<Answer>,
    has_distros: bool,
    storage: Box<dyn Fn(&str) -> Storage + Send + Sync>,
}

impl Runner for FakeWsl {
    fn run(&self, args: &[&str], stdin: Option<&str>, _: Option<Duration>) -> Result<Output, String> {
        self.calls.lock().unwrap().push(args.join(" "));
        Ok((self.answer)(args, stdin.unwrap_or_default()))
    }

    fn stream(
        &self,
        args: &[&str],
        stdin: &str,
        on_line: &(dyn Fn(String) + Sync),
        _: &AtomicBool,
    ) -> Result<i32, String> {
        let output = self.run(args, Some(stdin), None)?;
        output.stdout.lines().for_each(|line| on_line(line.into()));
        Ok(output.code.unwrap_or(-1))
    }

    fn start(&self, args: &[&str]) -> Result<Background, String> {
        self.calls.lock().unwrap().push(args.join(" "));
        Ok(Box::new(|| None))
    }

    fn has_distros(&self) -> bool {
        self.has_distros
    }

    fn storage(&self, distro: &str) -> Storage {
        (self.storage)(distro)
    }
}

/// Returns the service under test and the list of wsl.exe calls it makes.
pub fn wsl(answer: impl Fn(&[&str], &str) -> Output + Send + Sync + 'static) -> (Wsl, Arc<Mutex<Vec<String>>>) {
    wsl_with_disks(answer, |_| Storage::default())
}

/// The same, with disk files.
pub fn wsl_with_disks(
    answer: impl Fn(&[&str], &str) -> Output + Send + Sync + 'static,
    storage: impl Fn(&str) -> Storage + Send + Sync + 'static,
) -> (Wsl, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (answer, storage) = (Box::new(answer), Box::new(storage));
    let fake = FakeWsl { calls: calls.clone(), answer, has_distros: false, storage };
    (Wsl::new(Box::new(fake)), calls)
}

/// The same as `wsl`, but an error of `--list` is one, as distributions are there.
pub fn wsl_with_distros(
    answer: impl Fn(&[&str], &str) -> Output + Send + Sync + 'static,
) -> (Wsl, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let storage = Box::new(|_: &str| Storage::default());
    let fake = FakeWsl { calls: calls.clone(), answer: Box::new(answer), has_distros: true, storage };
    (Wsl::new(Box::new(fake)), calls)
}

/// A WSL that has distributions but only answers with an error.
pub fn broken_wsl(error: &'static str) -> Wsl {
    let answer = Box::new(move |_: &[&str], _: &str| failed(error));
    Wsl::new(Box::new(FakeWsl {
        calls: Arc::default(),
        answer,
        has_distros: true,
        storage: Box::new(|_| Storage::default()),
    }))
}

pub fn ok(stdout: &str) -> Output {
    Output { code: Some(0), stdout: stdout.into(), stderr: String::new() }
}

pub fn failed(stdout: &str) -> Output {
    Output { code: Some(-1), stdout: stdout.into(), stderr: String::new() }
}
