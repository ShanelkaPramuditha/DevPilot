namespace DevPilot.Models;

/// <summary>Result of a captured wsl.exe run.</summary>
/// <param name="Output">Standard output followed by error messages.</param>
public sealed record WslResult(int ExitCode, string Output)
{
    /// <summary>Standard output only, without error messages.</summary>
    public string StandardOutput { get; init; } = "";

    /// <summary>wsl.exe exited with code 0.</summary>
    public bool Succeeded => ExitCode == 0;
}
