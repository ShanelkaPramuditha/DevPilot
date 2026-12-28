namespace DevPilot.Models;

/// <summary>What a distribution offers for installing tools: its package manager, name, whether systemd runs, and the default user.</summary>
/// <param name="PackageManager">apt-get, dnf, pacman or zypper; "none" when the distribution has none of them.</param>
public sealed record DistroToolInfo(string PackageManager, string OsName, bool HasSystemd, string DefaultUser);
