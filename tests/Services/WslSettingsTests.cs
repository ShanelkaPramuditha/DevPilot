using DevPilot.Services.Platform;
using DevPilot.Services.Wsl;

namespace DevPilot.Tests.Services;

public class WslSettingsTests
{
    [Theory]
    [InlineData("4", "4GB")]
    [InlineData("4gb", "4GB")]
    [InlineData("4 GB", "4GB")]
    [InlineData("512MB", "512MB")]
    [InlineData("512m", "512MB")]
    [InlineData("1.5GB", "1.5GB")]
    [InlineData("1TB", "1TB")]
    public void NormalizeSize_AcceptsCommonForms(string input, string expected)
    {
        Assert.Equal(expected, WslSettings.NormalizeSize(input));
    }

    [Theory]
    [InlineData("")]
    [InlineData("four")]
    [InlineData("4 gigs")]
    [InlineData("-4GB")]
    public void NormalizeSize_RejectsInvalidSizes(string input)
    {
        Assert.Null(WslSettings.NormalizeSize(input));
    }

    /// <summary>WSL reads a size without a unit as bytes, so a large number is not gigabytes.</summary>
    [Theory]
    [InlineData("8589934592")]
    [InlineData("1048576")]
    public void NormalizeSize_KeepsByteCounts(string input)
    {
        Assert.Equal(input, WslSettings.NormalizeSize(input));
    }

    /// <summary>Saving the settings window must not rewrite a value the user did not touch.</summary>
    [Theory]
    [InlineData("8589934592")]
    [InlineData("4096")]
    [InlineData("0")]
    [InlineData("8g")]
    public void ResolveSize_KeepsUnchangedValue(string saved)
    {
        Assert.Equal(saved, WslSettings.ResolveSize(saved, saved));
    }

    [Theory]
    [InlineData("4", "8589934592", "4GB")]
    [InlineData("4", null, "4GB")]
    [InlineData("0", "2GB", "0")]
    [InlineData("four", "2GB", null)]
    [InlineData("four", "four", null)]
    public void ResolveSize_NormalizesTypedValue(string input, string? saved, string? expected)
    {
        Assert.Equal(expected, WslSettings.ResolveSize(input, saved));
    }

    [Theory]
    [InlineData("memory=8589934592", 8589934592)]
    [InlineData("memory = 8GB", 8589934592)]
    [InlineData("memory=512MB # small", 536870912L)]
    [InlineData("memory=1048576B", 1048576L)]
    [InlineData("swap=4GB", null)]
    public void ParseWslMemory_ReadsBytes(string line, long? expected)
    {
        Assert.Equal(expected, SystemInfo.ParseWslMemory(["[wsl2]", line]));
    }

    /// <summary>WSL rejects "0GB"; zero has no unit.</summary>
    [Theory]
    [InlineData("0")]
    [InlineData("0GB")]
    [InlineData("0 mb")]
    [InlineData("0.0")]
    public void ZeroIsWrittenWithoutAUnit(string input)
    {
        Assert.Equal("0", WslSettings.NormalizeSize(input));
        Assert.Equal("0", WslSettings.ResolveSize(input, saved: input));
    }

    [Theory]
    [InlineData("memory=\"8GB\"")]
    [InlineData("memory = \"8GB\" # laptop")]
    public void ParseWslMemory_ReadsQuotedSizes(string line) =>
        Assert.Equal(8L << 30, SystemInfo.ParseWslMemory(["[wsl2]", line]));
}
