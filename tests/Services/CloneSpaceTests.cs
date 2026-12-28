using DevPilot.Services.Wsl;

namespace DevPilot.Tests.Services;

public class CloneSpaceTests
{
    private static long? Free(string drive) => drive.ToUpperInvariant() switch
    {
        @"C:\" => 15,
        @"D:\" => 5,
        _ => null
    };

    [Theory]
    [InlineData(@"C:\", @"c:\", 7, null, 0)]      // twice on one drive
    [InlineData(@"C:\", @"c:\", 8, @"C:\", 16)]
    [InlineData(@"C:\", @"D:\", 5, null, 0)]      // once on each drive
    [InlineData(@"C:\", @"D:\", 10, @"D:\", 10)]
    [InlineData(@"C:\", @"D:\", 20, @"C:\", 20)]
    [InlineData(@"C:\", @"\\nas\wsl", 10, null, 0)] // unknown free space does not block
    public void FindShortage_ChecksTheDrivesThatAreWrittenTo(string temp, string target, long size, string? drive, long needed)
    {
        var shortage = CloneSpace.FindShortage(temp, target, size, Free);

        Assert.Equal(drive is null ? null : (drive, needed), shortage);
    }
}
