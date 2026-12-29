//! Turns the usage figures into plain-language findings, with a fix where there is one.

use super::usage::{DistroUsage, VmUsage};
use crate::core::format;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Good,
    Info,
    Warning,
}

/// What a finding's button does.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    BrowseAvailable,
    Start(String),
    FreeCache,
    /// Opens the settings all WSL 2 distributions share.
    Settings,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub severity: Severity,
    pub text: String,
    pub fix: Option<Fix>,
}

const GB: u64 = 1 << 30;

/// The findings, most important first, or one line saying all is well.
/// `busy_cpu` is the average CPU use of the last minute, once a minute of it is known.
pub fn check(vm: Option<&VmUsage>, rows: &[DistroUsage], busy_cpu: Option<f64>) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut add = |severity, text: String, fix| findings.push(Finding { severity, text, fix });

    match vm {
        None => match rows.iter().find(|r| r.distro.is_default).or(rows.first()) {
            None => add(Severity::Info, "No distributions are installed yet.".into(), Some(Fix::BrowseAvailable)),
            Some(row) => add(
                Severity::Info,
                "The WSL 2 virtual machine is not running, so there is no live usage to show.".into(),
                Some(Fix::Start(row.distro.name.clone())),
            ),
        },
        Some(vm) => {
            if let Some(average) = busy_cpu.filter(|&average| average >= 85.0) {
                add(
                    Severity::Warning,
                    format!(
                        "The CPU has been busy for the last minute (average {average:.0}%). Check Top processes below."
                    ),
                    None,
                );
            }

            if vm.memory_percent() >= 85.0 {
                add(
                    Severity::Warning,
                    format!(
                        "Memory is {:.0}% full ({} of {}). Programs may slow down or be stopped. You can raise the \
                         memory limit.",
                        vm.memory_percent(),
                        format::size(Some(vm.memory_used())),
                        format::size(Some(vm.memory_total))
                    ),
                    Some(Fix::Settings),
                );
            }

            if vm.swap_percent() >= 25.0 {
                add(
                    Severity::Warning,
                    format!(
                        "Linux is swapping ({} of swap in use), which is much slower than memory.",
                        format::size(Some(vm.swap_used))
                    ),
                    Some(Fix::Settings),
                );
            }

            if vm.memory_cache >= GB && vm.memory_cache >= vm.memory_total / 4 {
                add(
                    Severity::Info,
                    format!(
                        "Linux is keeping {} of file cache. Windows cannot use this memory until it is freed.",
                        format::size(Some(vm.memory_cache))
                    ),
                    Some(Fix::FreeCache),
                );
            }
        }
    }

    let mut drives: Vec<&str> = Vec::new();
    for row in rows {
        if let (Some(drive), Some(free)) = (row.host_drive.as_deref(), row.host_free)
            && free < 10 * GB
            && !drives.contains(&drive)
        {
            drives.push(drive);
            add(
                Severity::Warning,
                format!(
                    "Only {} is free on {drive}. Distributions stop working when the drive is full.",
                    format::size(Some(free))
                ),
                None,
            );
        }

        if let Some(percent) = row.disk_percent().filter(|&percent| percent >= 90.0) {
            add(
                Severity::Warning,
                format!("{} has used {percent:.0}% of the space it can use.", row.distro.name),
                None,
            );
        }
    }

    if let Some(vm) = vm
        && !findings.iter().any(|f| f.severity == Severity::Warning)
    {
        findings.push(Finding {
            severity: Severity::Good,
            text: format!(
                "Everything looks healthy. CPU {:.0}%, memory {:.0}% used.",
                vm.cpu_percent,
                vm.memory_percent()
            ),
            fix: None,
        });
    }

    findings.sort_by_key(|f| std::cmp::Reverse(f.severity));
    findings
}
