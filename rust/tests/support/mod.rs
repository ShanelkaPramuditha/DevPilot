//! A stand-in for wsl.exe that answers from a script instead of starting programs.

// Each test file uses only some of these.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use devpilot::wsl::{Background, Output, Runner, Wsl};

type Answer = dyn Fn(&[&str], &str) -> Output + Send + Sync;

pub struct FakeWsl {
    calls: Arc<Mutex<Vec<String>>>,
    answer: Box<Answer>,
}

impl Runner for FakeWsl {
    fn run(&self, args: &[&str], stdin: Option<&str>, _: Option<Duration>) -> Result<Output, String> {
        self.calls.lock().unwrap().push(args.join(" "));
        Ok((self.answer)(args, stdin.unwrap_or_default()))
    }

    fn start(&self, args: &[&str]) -> Result<Background, String> {
        self.calls.lock().unwrap().push(args.join(" "));
        Ok(Box::new(|| None))
    }
}

/// Returns the service under test and the list of wsl.exe calls it makes.
pub fn wsl(answer: impl Fn(&[&str], &str) -> Output + Send + Sync + 'static) -> (Wsl, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let fake = FakeWsl { calls: calls.clone(), answer: Box::new(answer) };
    (Wsl::new(Box::new(fake)), calls)
}

pub fn ok(stdout: &str) -> Output {
    Output { code: Some(0), stdout: stdout.into(), stderr: String::new() }
}

pub fn failed(stdout: &str) -> Output {
    Output { code: Some(-1), stdout: stdout.into(), stderr: String::new() }
}
