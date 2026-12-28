namespace DevPilot.Core;

/// <summary>Turns values into text for the UI.</summary>
public static class Format
{
    /// <summary>A size in 1024-based units, such as "512 MB" or "3.9 GB"; "—" when it is unknown, zero or negative.</summary>
    public static string Size(long? bytes)
    {
        if (bytes is not { } value || value <= 0)
        {
            return "—";
        }

        string[] units = ["B", "KB", "MB", "GB", "TB"];
        double size = value;
        int unit = 0;
        while (size >= 1024 && unit < units.Length - 1)
        {
            size /= 1024;
            unit++;
        }

        return unit >= 3 ? $"{size:0.0} {units[unit]}" : $"{size:0} {units[unit]}";
    }
}
