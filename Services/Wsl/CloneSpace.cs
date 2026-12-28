using System.IO;

namespace DevPilot.Services.Wsl;

/// <summary>
/// Checks the free space for cloning a distribution, which is written twice: to a temporary
/// file, and then to the new distribution's folder, which can be on another drive.
/// </summary>
public static class CloneSpace
{
    /// <summary>The first drive without enough free space and the bytes it needs, or null when there is enough.</summary>
    /// <param name="freeSpace">Free bytes on a drive; null when unknown, which does not count as a shortage.</param>
    public static (string Drive, long Needed)? FindShortage(
        string tempDrive, string targetDrive, long size, Func<string, long?> freeSpace)
    {
        if (tempDrive.Equals(targetDrive, StringComparison.OrdinalIgnoreCase))
        {
            return freeSpace(tempDrive) < size * 2 ? (tempDrive, size * 2) : null;
        }

        foreach (string drive in new[] { tempDrive, targetDrive })
        {
            if (freeSpace(drive) < size)
            {
                return (drive, size);
            }
        }

        return null;
    }

    /// <summary>Free bytes on a drive, or null when they cannot be read (such as on a network folder).</summary>
    public static long? FreeSpace(string drive)
    {
        try
        {
            return new DriveInfo(drive).AvailableFreeSpace;
        }
        catch (Exception ex) when (ex is ArgumentException or IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }
}
