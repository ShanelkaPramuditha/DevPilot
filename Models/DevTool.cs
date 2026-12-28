namespace DevPilot.Models;

/// <summary>
/// A developer tool DevPilot can install, on Windows (<see cref="Windows"/>) and/or inside
/// WSL distributions (<see cref="Wsl"/>). A null package means "not offered there".
/// </summary>
/// <param name="Id">Short unique id used in status scripts, for example "git".</param>
/// <param name="Name">Name shown in the list.</param>
/// <param name="Description">One line about what the tool is for.</param>
/// <param name="Website">The tool's home page.</param>
/// <param name="Windows">How winget installs it, or null.</param>
/// <param name="Wsl">How a distribution installs it, or null.</param>
/// <param name="WslNote">A hint shown for distributions, or why the tool is not offered there.</param>
public sealed record DevTool(
    string Id,
    string Name,
    string Description,
    string Website,
    WindowsPackage? Windows,
    WslPackage? Wsl,
    string? WslNote = null);
