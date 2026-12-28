using DevPilot.Models;
using DevPilot.Services.Wsl;

namespace DevPilot.Tests.Services;

public class WslMountsTests
{
    private static readonly DistroUser User = new("1000", "1000", "/home/dev");

    [Theory]
    [InlineData("~/projects", "/home/dev/projects")]
    [InlineData("~/My Project/", "/home/dev/My Project")]
    [InlineData("/srv/www/site", "/srv/www/site")]
    [InlineData("/home/dev//code", "/home/dev/code")]
    public void ValidateLinuxPath_AcceptsAndNormalisesSafePaths(string input, string expected)
    {
        string? error = WslMounts.ValidateLinuxPath(input, User, out string path);

        Assert.Null(error);
        Assert.Equal(expected, path);
    }

    [Theory]
    [InlineData("projects")]          // not absolute
    [InlineData("/")]                 // system folders
    [InlineData("/etc")]
    [InlineData("/mnt")]
    [InlineData("/mnt/c")]            // drive mounted by WSL
    [InlineData("~")]                 // the home folder itself
    [InlineData("/proc/self")]
    [InlineData("/home/dev/../etc")]  // parent references
    public void ValidateLinuxPath_RejectsUnsafePaths(string input)
    {
        Assert.NotNull(WslMounts.ValidateLinuxPath(input, User, out _));
    }

    private const string ProcMounts =
        "C:\\134 /mnt/c 9p rw,noatime,aname=drvfs;path=C:\\;uid=1000 0 0\n" +
        "D:\\134 /home/dev/data 9p rw,noatime,aname=drvfs;path=D:\\;uid=1000 0 0\n";

    [Fact]
    public void ParseMounts_ListsWholeDrivesTheUserMounted()
    {
        var mounts = WslMounts.ParseMounts(
            ProcMounts + "--- wsl.conf ---\n--- fstab ---\nD: /home/dev/data drvfs uid=1000 0 0\nE: /srv/usb drvfs ro 0 0\n");

        Assert.Equal(
            [
                new FolderMount(@"D:\", "/home/dev/data", IsMounted: true, IsPersistent: true, IsReadOnly: false),
                new FolderMount(@"E:\", "/srv/usb", IsMounted: false, IsPersistent: true, IsReadOnly: true)
            ],
            mounts);
    }

    [Theory]
    [InlineData("/")]
    [InlineData("/windows")]
    [InlineData("/windows/")]
    public void ParseMounts_LeavesOutDrivesMountedByWsl(string root)
    {
        string path = root.TrimEnd('/') + "/c";
        var mounts = WslMounts.ParseMounts(
            $"C:\\134 {path} 9p rw,aname=drvfs;path=C:\\ 0 0\n--- wsl.conf ---\n[automount]\nroot={root}\n--- fstab ---\n");

        Assert.Empty(mounts);
    }
}
