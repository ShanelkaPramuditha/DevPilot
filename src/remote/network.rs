//! The Windows side of remote access: the addresses of this PC, and letting other computers on the
//! network reach the SSH server of a distribution.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::{FORWARDED_PORT, SSH_PORT};
use crate::platform;

/// DevPilot's firewall rules start with this, so they can be found and removed.
const RULE: &str = "DevPilot remote access";

/// The id Windows uses for WSL in the Hyper-V firewall, which guards mirrored networking.
const WSL_VM: &str = "{40E0AC32-46A5-438A-A0B2-2B479E8F2E90}";

/// Windows 10 does not have the Hyper-V firewall, and calling it there ends the script.
const HAS_HYPER_V_FIREWALL: &str = "Get-Command Get-NetFirewallHyperVRule -ErrorAction SilentlyContinue";

/// What other computers need to get through Windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub adapters: Vec<Adapter>,
    /// Windows forwards `FORWARDED_PORT` to `SSH_PORT`.
    pub forwarded: bool,
    /// DevPilot's firewall rules are there.
    pub firewall: bool,
}

/// A connected Wi-Fi or Ethernet adapter.
#[derive(Clone, Debug, PartialEq)]
pub struct Adapter {
    pub address: String,
    pub name: String,
    /// Windows treats its network as public, where DevPilot's rules do not apply.
    pub public: bool,
}

/// Reads everything at once, because PowerShell takes a second to start. Only real adapters count:
/// the addresses of virtual ones and of VPNs cannot be reached from the network.
fn status_script() -> String {
    format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
Get-NetAdapter | Where-Object {{ $_.Status -eq 'Up' -and $_.InterfaceType -in 6, 71 -and $_.Name -notlike 'vEthernet*' -and $_.InterfaceDescription -notlike '*Hyper-V*' }} | ForEach-Object {{
    $name = $_.Name
    Get-NetIPAddress -InterfaceIndex $_.ifIndex -AddressFamily IPv4 | ForEach-Object {{ "address|$($_.IPAddress)|$name" }}
}}
Get-NetConnectionProfile | ForEach-Object {{ "network|$($_.NetworkCategory)|$($_.InterfaceAlias)" }}
$rules = @(Get-NetFirewallRule -DisplayName '{RULE}*').Count
if ({HAS_HYPER_V_FIREWALL}) {{ $rules += @(Get-NetFirewallHyperVRule -Name 'DevPilot-*').Count }}
"rules|$rules"
netsh interface portproxy show v4tov4
exit 0
"#
    )
}

pub fn status() -> Result<Network, String> {
    platform::run_powershell(&status_script()).map(|output| parse(&output))
}

/// Reads "address|192.168.1.5|Wi-Fi", "network|Public|Wi-Fi" and "rules|2", and the rows of netsh:
/// "0.0.0.0  2222  127.0.0.1  2022".
pub fn parse(output: &str) -> Network {
    let rows = |kind: &str| {
        let rows = output.lines().filter_map(|line| line.trim().strip_prefix(kind)?.strip_prefix('|'));
        rows.filter_map(|row| row.split_once('|')).collect::<Vec<_>>()
    };
    let networks: HashMap<&str, &str> = rows("network").into_iter().map(|(kind, name)| (name, kind)).collect();
    let adapters = rows("address").into_iter().filter(|(address, _)| is_reachable(address));
    let ports = [FORWARDED_PORT, SSH_PORT].map(|port| port.to_string());
    let is_ours = |line: &str| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.len() == 4 && fields[1] == ports[0] && fields[3] == ports[1]
    };
    Network {
        adapters: adapters
            .map(|(address, name)| Adapter {
                address: address.into(),
                name: name.into(),
                public: networks.get(name) == Some(&"Public"),
            })
            .collect(),
        forwarded: output.lines().any(is_ours),
        firewall: output
            .lines()
            .find_map(|line| line.trim().strip_prefix("rules|")?.parse::<u32>().ok())
            .is_some_and(|rules| rules > 0),
    }
}

/// Not an address without a network (169.254.x.x), nor of the range that VPNs and proxies use for
/// their own adapters (198.18.0.0/15).
pub fn is_reachable(address: &str) -> bool {
    address.parse::<Ipv4Addr>().is_ok_and(|address| {
        let [a, b, ..] = address.octets();
        !address.is_link_local() && !address.is_loopback() && !(a == 198 && b & 0xFE == 18)
    })
}

/// Connects and reads the greeting of an SSH server, such as "SSH-2.0-OpenSSH_10.2".
pub fn probe_ssh(host: &str, port: u16, timeout: Duration) -> Option<String> {
    let address = (host, port).to_socket_addrs().ok()?.next()?;
    let stream = TcpStream::connect_timeout(&address, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    let mut greeting = String::new();
    BufReader::new(stream).read_line(&mut greeting).ok()?;
    greeting.starts_with("SSH-").then(|| greeting.trim().into())
}

/// PowerShell that lets other computers in. By default WSL has its own network, so Windows listens
/// and forwards to the distribution. With mirrored networking the distribution shares the network
/// of Windows, and firewall rules are enough.
pub fn allow_script(mirrored: bool) -> String {
    let rule = |port| {
        format!(
            "New-NetFirewallRule -DisplayName '{RULE} (SSH {port})' -Direction Inbound -Action Allow -Protocol TCP \
             -LocalPort {port} -Profile Domain,Private | Out-Null"
        )
    };
    let open = if mirrored {
        format!(
            "New-NetFirewallHyperVRule -Name 'DevPilot-SSH-{SSH_PORT}' -DisplayName '{RULE} (SSH {SSH_PORT})' \
             -Direction Inbound -VMCreatorId '{WSL_VM}' -Protocol TCP -LocalPorts {SSH_PORT} -Action Allow | \
             Out-Null\n{}",
            rule(SSH_PORT)
        )
    } else {
        format!(
            "netsh interface portproxy add v4tov4 listenaddress=0.0.0.0 listenport={FORWARDED_PORT} \
             connectaddress=127.0.0.1 connectport={SSH_PORT} | Out-Null\n\
             if ($LASTEXITCODE -ne 0) {{ throw 'Windows could not add the port forward.' }}\n{}",
            rule(FORWARDED_PORT)
        )
    };
    format!("{}\n{open}", remove_script())
}

/// PowerShell that takes back everything `allow_script` adds.
pub fn remove_script() -> String {
    format!(
        "Get-NetFirewallRule -DisplayName '{RULE}*' -ErrorAction SilentlyContinue | Remove-NetFirewallRule\n\
         if ({HAS_HYPER_V_FIREWALL}) {{ Get-NetFirewallHyperVRule -Name 'DevPilot-*' -ErrorAction SilentlyContinue | \
         Remove-NetFirewallHyperVRule }}\n\
         netsh interface portproxy delete v4tov4 listenaddress=0.0.0.0 listenport={FORWARDED_PORT} | Out-Null"
    )
}

/// PowerShell that makes Windows trust the networks of these adapters.
pub fn make_private_script(adapters: &[String]) -> String {
    let command = |name: &String| {
        let name = name.replace('\'', "''");
        format!("Set-NetConnectionProfile -InterfaceAlias '{name}' -NetworkCategory Private")
    };
    adapters.iter().map(command).collect::<Vec<_>>().join("\n")
}
