namespace DevPilot.Models;

/// <summary>What a distribution has for remote access: its SSH server and Tailscale.</summary>
/// <param name="PackageManager">apt-get, dnf, pacman or zypper; "none" when the distribution has none of them.</param>
/// <param name="HasSystemd">systemd is running; without it, the SSH server is started by the boot command in wsl.conf.</param>
/// <param name="SshPort">The port sshd is configured to use, or null when it is not installed or did not report one.</param>
/// <param name="TailscaleState">Tailscale's own state, such as "Running" or "NeedsLogin"; null when it is not installed or not answering.</param>
/// <param name="TailscaleName">Full machine name in the Tailscale network, without a trailing dot.</param>
/// <param name="TailscaleAddress">Tailscale IPv4 address.</param>
public sealed record RemoteAccessStatus(
    string PackageManager,
    bool HasSystemd,
    bool SshInstalled,
    bool SshRunning,
    int? SshPort,
    bool TailscaleInstalled,
    string? TailscaleState,
    string? TailscaleName,
    string? TailscaleAddress)
{
    /// <summary>Tailscale is signed in and connected.</summary>
    public bool TailscaleConnected => TailscaleState == "Running";
}
