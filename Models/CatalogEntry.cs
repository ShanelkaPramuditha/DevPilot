namespace DevPilot.Models;

/// <summary>
/// Metadata for a distribution in the WSL online catalog.
/// </summary>
/// <param name="Name">The name wsl.exe installs it by, for example "Ubuntu-24.04".</param>
/// <param name="FriendlyName">The name shown to the user, for example "Ubuntu 24.04 LTS".</param>
/// <param name="Version">Release or snapshot; "Rolling" or "Latest" when it has no version number.</param>
/// <param name="Publisher">Who makes the distribution, for example "Canonical".</param>
/// <param name="Amd64">Runs on Intel and AMD PCs.</param>
/// <param name="Arm64">Runs on ARM PCs.</param>
/// <param name="Amd64Url">x64 download, if the catalog lists one.</param>
/// <param name="Arm64Url">ARM64 download, if the catalog lists one.</param>
/// <param name="Support">Support type derived from the name: LTS, Enterprise LTS, Rolling, Development or Stable.</param>
/// <param name="IsRecommended">The distribution "wsl --install" picks when none is named.</param>
public sealed record CatalogEntry(
    string Name,
    string FriendlyName,
    string Version,
    string Publisher,
    bool Amd64,
    bool Arm64,
    string? Amd64Url,
    string? Arm64Url,
    string Support,
    bool IsRecommended);
