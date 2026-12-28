using Microsoft.Win32;

namespace DevPilot.Services.Platform;

/// <summary>
/// Starts DevPilot when the user signs in to Windows, through the per-user "Run" key
/// (no admin rights needed; Task Manager → Startup apps lists it too).
/// </summary>
public static class StartupRegistration
{
    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string ValueName = "DevPilot";

    /// <summary>
    /// Command-line switch that marks a start by Windows. How DevPilot then appears (hidden, minimized
    /// or open) is the user's choice: <see cref="AppPreferences.EffectiveStartupWindow"/>.
    /// </summary>
    public const string MinimizedSwitch = "--minimized";

    /// <summary>Whether Windows starts this copy of DevPilot (an entry for another folder does not count).</summary>
    public static bool IsEnabled
    {
        get
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return key?.GetValue(ValueName) is string command && command.Contains(ExePath, StringComparison.OrdinalIgnoreCase);
        }
    }

    private static string ExePath => Environment.ProcessPath ?? throw new InvalidOperationException("The DevPilot executable was not found.");

    /// <summary>Starts this copy of DevPilot at sign-in.</summary>
    public static void Enable()
    {
        using var key = Registry.CurrentUser.CreateSubKey(RunKey);
        key.SetValue(ValueName, $"\"{ExePath}\" {MinimizedSwitch}");
    }

    /// <summary>Stops starting DevPilot at sign-in. Does nothing when it was not on.</summary>
    public static void Disable()
    {
        using var key = Registry.CurrentUser.OpenSubKey(RunKey, writable: true);
        key?.DeleteValue(ValueName, throwOnMissingValue: false);
    }
}
