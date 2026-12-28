namespace DevPilot.Models;

/// <summary>
/// One setting in wsl.conf or .wslconfig, shown as a row in the settings window.
/// </summary>
/// <param name="Group">Heading the setting is shown under.</param>
/// <param name="Section">INI section, for example "wsl2".</param>
/// <param name="Key">INI key, for example "memory".</param>
/// <param name="DefaultText">What WSL uses when the setting is absent, as shown to the user.</param>
/// <param name="Choices">The values offered for <see cref="SettingKind.Choice"/>.</param>
public sealed record SettingDefinition(
    string Group,
    string Section,
    string Key,
    string Label,
    string Description,
    SettingKind Kind,
    string DefaultText,
    IReadOnlyList<string>? Choices = null);
