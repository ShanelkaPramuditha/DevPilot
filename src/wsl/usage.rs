//! Reads usage from inside running distributions. Stopped distributions are never started just
//! to measure them, and each running one is asked once per refresh.

use std::thread;
use std::time::Duration;

use regex_lite::Regex;

use super::{Distro, Wsl, lines};
use crate::platform;

/// $1 is "vm" to add the figures all WSL 2 distributions share, $2 is "details" to add the top
/// processes and the ports. ps and ss are optional: small distributions may not have them.
/// Two /proc/stat samples half a second apart give the current CPU use.
const SCRIPT: &str = r#"
echo "procs $(ls -d /proc/[0-9]* 2>/dev/null | wc -l)"
echo "rss $(cat /proc/[0-9]*/status 2>/dev/null | awk '/^VmRSS:/ { s += $2 } END { print s + 0 }')"
echo "df $(df -kP / 2>/dev/null | awk 'NR == 2 { print $2, $3, $4 }')"
if [ "$1" = vm ]; then
    echo '--- vm ---'
    head -n 1 /proc/stat
    sleep 0.5
    head -n 1 /proc/stat
    echo "cores $(grep -c ^processor /proc/cpuinfo)"
    cat /proc/meminfo
    echo "uptime $(cut -d ' ' -f 1 /proc/uptime)"
    echo "load $(cut -d ' ' -f 1-3 /proc/loadavg)"
fi
if [ "$2" = details ]; then
    echo '--- processes ---'
    if command -v ps >/dev/null 2>&1; then
        ps -eo pid=,rss=,pcpu=,comm= --sort=-rss 2>/dev/null | head -n 8
    fi
    echo '--- ports ---'
    if command -v ss >/dev/null 2>&1; then
        ss -Htulnp 2>/dev/null
    fi
fi
exit 0
"#;

const DROP_CACHES: &str = "sync\necho 3 > /proc/sys/vm/drop_caches\n";

/// Everything the Usage page shows, read at one moment.
pub struct Snapshot {
    /// `None` when no WSL 2 distribution is running: the virtual machine is off.
    pub vm: Option<VmUsage>,
    pub rows: Vec<DistroUsage>,
    pub details: Option<Details>,
    /// What the virtual machine takes from Windows.
    pub windows_memory: Option<u64>,
}

/// Use of the virtual machine that all WSL 2 distributions share. Sizes are in bytes.
#[derive(Clone, Debug, Default)]
pub struct VmUsage {
    /// Use of all cores together, 0 to 100.
    pub cpu_percent: f64,
    pub cores: u32,
    /// The 1, 5 and 15 minute averages.
    pub load: String,
    pub memory_total: u64,
    pub memory_free: u64,
    /// File cache and reclaimable kernel memory, which Linux keeps for speed.
    pub memory_cache: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub uptime: Duration,
}

impl VmUsage {
    /// Memory held by programs, as the free command counts it: neither free nor cache.
    pub fn memory_used(&self) -> u64 {
        self.memory_total.saturating_sub(self.memory_free + self.memory_cache)
    }

    pub fn memory_percent(&self) -> f64 {
        percent(self.memory_used(), self.memory_total)
    }

    pub fn swap_percent(&self) -> f64 {
        percent(self.swap_used, self.swap_total)
    }
}

/// Use of one distribution. What could not be measured is `None`.
#[derive(Clone, Debug, Default)]
pub struct DistroUsage {
    pub distro: Distro,
    pub processes: Option<u32>,
    pub memory: Option<u64>,
    pub disk_used: Option<u64>,
    /// Free space inside the virtual disk, which can be far more than Windows has left.
    pub disk_available: Option<u64>,
    /// Windows drive that holds the virtual disk, for example "C:", and its free space.
    pub host_drive: Option<String>,
    pub host_free: Option<u64>,
    /// Why a running distribution could not be measured.
    pub error: Option<String>,
}

impl DistroUsage {
    /// Space the distribution can still use: its disk file only grows while the drive has room.
    pub fn free_space(&self) -> Option<u64> {
        match (self.disk_available, self.host_free) {
            (Some(inside), Some(host)) => Some(inside.min(host)),
            (inside, host) => inside.or(host),
        }
    }

    /// Used share of the space the distribution can really use.
    pub fn disk_percent(&self) -> Option<f64> {
        let (used, free) = (self.disk_used?, self.free_space()?);
        Some(percent(used, used + free))
    }
}

/// The programs and ports of one distribution.
pub struct Details {
    pub distro: String,
    /// The largest by memory.
    pub processes: Vec<Process>,
    pub ports: Vec<Port>,
}

pub struct Process {
    pub pid: u32,
    pub name: String,
    pub memory: u64,
    /// CPU time over the program's whole life, not its current use.
    pub cpu_percent: f64,
}

/// A port a program is listening on.
#[derive(Debug)]
pub struct Port {
    /// "TCP" or "UDP".
    pub protocol: String,
    pub port: u16,
    pub address: String,
    /// Empty when ss does not name it, as for WSL's own DNS proxy.
    pub process: String,
    pub pid: Option<u32>,
}

impl Port {
    pub fn on_all_interfaces(&self) -> bool {
        matches!(self.address.as_str(), "0.0.0.0" | "*" | "::" | "")
    }

    /// TCP ports on all interfaces or on localhost can be reached from Windows at localhost.
    pub fn opens_in_browser(&self) -> bool {
        let reachable = self.on_all_interfaces() || matches!(self.address.as_str(), "127.0.0.1" | "::1");
        self.protocol == "TCP" && self.port != 53 && reachable
    }

    pub fn owner(&self) -> String {
        match self.pid {
            Some(pid) => format!("{} ({pid})", self.process),
            None if self.process.is_empty() => "unknown".into(),
            None => self.process.clone(),
        }
    }
}

impl Wsl {
    /// Measures every running distribution at the same time, with the details of one of them.
    pub fn usage(&self, details_of: Option<&str>) -> Result<Snapshot, String> {
        let distros = self.list()?;
        let vm_host = distros.iter().position(|d| d.running && d.version == 2);

        // `None` for a stopped distribution.
        let outputs: Vec<Option<Result<String, String>>> = thread::scope(|scope| {
            let tasks: Vec<_> = distros
                .iter()
                .enumerate()
                .map(|(index, distro)| {
                    let vm = if Some(index) == vm_host { "vm" } else { "-" };
                    let details = if Some(distro.name.as_str()) == details_of { "details" } else { "-" };
                    distro.running.then(|| scope.spawn(move || self.script(&distro.name, SCRIPT, &[vm, details])))
                })
                .collect();
            let stopped = |_| Err("The measurement stopped unexpectedly.".into());
            tasks.into_iter().map(|task| task.map(|task| task.join().unwrap_or_else(stopped))).collect()
        });

        // One distribution can fail, for example because it was just stopped; the others still count.
        let mut snapshot = Snapshot { vm: None, rows: Vec::new(), details: None, windows_memory: None };
        for (distro, output) in distros.into_iter().zip(outputs) {
            let (output, error) = match output {
                Some(Ok(output)) => (output, None),
                Some(Err(error)) => (String::new(), Some(error)),
                None => (String::new(), None),
            };
            snapshot.vm = snapshot.vm.or_else(|| section(&output, "vm").map(parse_vm));
            if let (Some(processes), Some(ports)) = (section(&output, "processes"), section(&output, "ports")) {
                snapshot.details = Some(Details {
                    distro: distro.name.clone(),
                    processes: lines(processes).filter_map(parse_process).collect(),
                    ports: parse_ports(ports),
                });
            }
            snapshot.rows.push(DistroUsage { error, ..parse_distro(distro, &output) });
        }

        if snapshot.vm.is_none() && vm_host.is_some() {
            snapshot.vm = self.vm_from_another(&snapshot.rows)?;
        }
        if snapshot.vm.is_some() {
            snapshot.windows_memory = platform::vm_memory();
        }
        Ok(snapshot)
    }

    /// Reads the figures of the virtual machine through a distribution that did answer, after the
    /// first one did not. `None` when the machine turns out to be off.
    fn vm_from_another(&self, rows: &[DistroUsage]) -> Result<Option<VmUsage>, String> {
        let other = rows.iter().find(|r| r.distro.running && r.distro.version == 2 && r.error.is_none());
        if let Some(row) = other {
            let output = self.script(&row.distro.name, SCRIPT, &["vm", "-"])?;
            return Ok(section(&output, "vm").map(parse_vm));
        }

        // Every one failed: either they were all stopped meanwhile, or none can be measured.
        if self.list()?.iter().any(|d| d.running && d.version == 2) {
            let error = rows.iter().find_map(|r| r.error.as_deref()).unwrap_or("No distribution answered.");
            return Err(format!("The running distributions could not be measured: {error}"));
        }
        Ok(None)
    }

    /// Asks Linux to drop its file cache, so the memory can go back to Windows.
    pub fn free_cache(&self) -> Result<(), String> {
        let distros = self.list()?;
        let host = distros.iter().find(|d| d.running && d.version == 2).ok_or("No WSL 2 distribution is running.")?;
        self.script(&host.name, DROP_CACHES, &[]).map(drop)
    }
}

/// The text between "--- name ---" and the next such line.
fn section<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    let (_, text) = output.split_once(&format!("--- {name} ---\n"))?;
    Some(text.split("--- ").next().unwrap_or(text))
}

/// The text after a line's first word.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    lines(text).find_map(|line| line.trim().strip_prefix(key)?.strip_prefix(' ')).map(str::trim)
}

fn kilobytes(text: &str) -> Option<u64> {
    text.split_whitespace().next()?.parse::<u64>().ok().map(|kb| kb * 1024)
}

fn parse_vm(text: &str) -> VmUsage {
    let memory = |key: &str| value(text, key).and_then(kilobytes).unwrap_or(0);
    let samples: Vec<_> = lines(text).filter(|line| line.starts_with("cpu ")).map(cpu_times).collect();
    let cpu_percent = match samples[..] {
        [(busy1, total1), (busy2, total2), ..] => percent(busy2.saturating_sub(busy1), total2.saturating_sub(total1)),
        _ => 0.0,
    };

    VmUsage {
        cpu_percent,
        cores: value(text, "cores").and_then(|v| v.parse().ok()).unwrap_or(0),
        load: value(text, "load").unwrap_or("—").into(),
        memory_total: memory("MemTotal:"),
        memory_free: memory("MemFree:"),
        memory_cache: memory("Buffers:") + memory("Cached:") + memory("SReclaimable:"),
        swap_total: memory("SwapTotal:"),
        swap_used: memory("SwapTotal:").saturating_sub(memory("SwapFree:")),
        uptime: Duration::from_secs(value(text, "uptime").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) as u64),
    }
}

/// Busy and total time of a "cpu ..." line in /proc/stat. Idle and waiting for I/O are not busy.
fn cpu_times(line: &str) -> (u64, u64) {
    let times: Vec<u64> = line.split_whitespace().skip(1).take(8).map(|t| t.parse().unwrap_or(0)).collect();
    let total = times.iter().sum();
    let idle: u64 = times.iter().skip(3).take(2).sum();
    (total - idle, total)
}

fn parse_distro(distro: Distro, output: &str) -> DistroUsage {
    let df: Vec<&str> = value(output, "df").unwrap_or_default().split_whitespace().collect();
    let host = distro.location.as_deref().and_then(platform::drive_space);
    DistroUsage {
        processes: value(output, "procs").and_then(|v| v.parse().ok()),
        memory: value(output, "rss").and_then(kilobytes),
        disk_used: df.get(1).copied().and_then(kilobytes),
        disk_available: df.get(2).copied().and_then(kilobytes),
        host_free: host.as_ref().map(|(_, free)| *free),
        host_drive: host.map(|(drive, _)| drive),
        error: None,
        distro,
    }
}

/// "  412 262144 12.5 node server"; the name can contain spaces.
fn parse_process(line: &str) -> Option<Process> {
    let (pid, rest) = line.trim().split_once(char::is_whitespace)?;
    let (rss, rest) = rest.trim_start().split_once(char::is_whitespace)?;
    let (cpu, name) = rest.trim_start().split_once(char::is_whitespace)?;
    Some(Process {
        pid: pid.parse().ok()?,
        name: name.trim().into(),
        memory: kilobytes(rss)?,
        cpu_percent: cpu.parse().ok()?,
    })
}

/// Lines of `ss -Htulnp`, sorted by port, without repeats:
/// `tcp LISTEN 0 4096 127.0.0.53%lo:53 0.0.0.0:* users:(("systemd-resolve",pid=69,fd=17))`
fn parse_ports(text: &str) -> Vec<Port> {
    let owner = Regex::new(r#"users:\(\("([^"]+)",pid=(\d+)"#).expect("the pattern is valid");
    let mut ports: Vec<Port> = lines(text)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let protocol = fields.next()?.to_uppercase();
            let (address, port) = fields.nth(3)?.rsplit_once(':')?;
            let address = address.split('%').next()?.trim_matches(['[', ']']);
            let owner = owner.captures(line);
            Some(Port {
                protocol,
                port: port.parse().ok()?,
                address: address.into(),
                process: owner.as_ref().map(|o| o[1].to_string()).unwrap_or_default(),
                pid: owner.and_then(|o| o[2].parse().ok()),
            })
        })
        .collect();

    let key = |p: &Port| (p.port, p.protocol.clone(), p.address.clone());
    ports.sort_by_key(key);
    ports.dedup_by_key(|p| key(p));
    ports
}

fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 { 0.0 } else { (100.0 * part as f64 / whole as f64).clamp(0.0, 100.0) }
}
