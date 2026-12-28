using DevPilot.Core;

namespace DevPilot.Tests.Core;

public class IniDocumentTests
{
    private const string WslConf = "[boot]\nsystemd=true\n\n# keep me\n[user]\ndefault=shanelka\n";

    [Fact]
    public void Get_IsCaseInsensitive()
    {
        var doc = IniDocument.Parse(WslConf);

        Assert.Equal("true", doc.Get("BOOT", "Systemd"));
        Assert.Equal("shanelka", doc.Get("user", "DEFAULT"));
        Assert.Null(doc.Get("network", "hostname"));
    }

    [Fact]
    public void Set_ReplacesExistingValue()
    {
        var doc = IniDocument.Parse(WslConf);

        doc.Set("boot", "systemd", "false");

        Assert.Equal("false", doc.Get("boot", "systemd"));
        Assert.Contains("systemd=false", doc.ToString());
        Assert.DoesNotContain("systemd=true", doc.ToString());
    }

    [Fact]
    public void Set_AddsKeyAfterLastSettingOfSection_KeepingComments()
    {
        var doc = IniDocument.Parse(WslConf);

        doc.Set("boot", "command", "service docker start");

        string text = doc.ToString();
        Assert.True(text.IndexOf("command=", StringComparison.Ordinal) < text.IndexOf("# keep me", StringComparison.Ordinal),
            "The new key must stay in [boot], before the comment that introduces [user].");
        Assert.Contains("# keep me", text);
    }

    [Fact]
    public void Set_AddsMissingSection()
    {
        var doc = IniDocument.Parse("");

        doc.Set("wsl2", "memory", "4GB");

        Assert.Equal("[wsl2]\nmemory=4GB\n", doc.ToString());
    }

    [Fact]
    public void Set_WithEmptyValue_RemovesKeyAndEmptySection()
    {
        var doc = IniDocument.Parse(WslConf);

        doc.Set("user", "default", null);

        Assert.Null(doc.Get("user", "default"));
        Assert.DoesNotContain("[user]", doc.ToString());
        Assert.Contains("[boot]", doc.ToString());
    }

    [Fact]
    public void Get_StripsMatchingQuotes()
    {
        var doc = IniDocument.Parse("[wsl2]\nswapFile=\"C:\\\\temp\\\\swap.vhdx\"\n");

        Assert.Equal("C:\\\\temp\\\\swap.vhdx", doc.Get("wsl2", "swapFile"));
    }

    [Theory]
    [InlineData("memory=8GB # laptop", "8GB")]
    [InlineData("memory=8GB\t# laptop", "8GB")]
    [InlineData("memory=\"8GB\" # laptop", "8GB")]
    [InlineData("memory= # nothing set", "")]
    [InlineData("memory=a#b", "a#b")]
    [InlineData("memory=\"a # b\"", "a # b")]
    public void Get_LeavesOutACommentAfterTheValue(string line, string expected) =>
        Assert.Equal(expected, IniDocument.Parse($"[wsl2]\n{line}\n").Get("wsl2", "memory"));

    [Theory]
    [InlineData("memory = \"8GB\"  # laptop")]
    [InlineData("memory=8GB # laptop")]
    public void Set_SameValue_LeavesTheLineAlone(string line)
    {
        var doc = IniDocument.Parse($"[wsl2]\n{line}\n");

        doc.Set("wsl2", "memory", "8GB");

        Assert.Equal($"[wsl2]\n{line}\n", doc.ToString());
    }

    [Theory]
    [InlineData("memory=8GB # laptop", "memory=4GB # laptop")]
    [InlineData("memory=\"8GB\" # laptop", "memory=\"4GB\" # laptop")]
    public void Set_NewValue_KeepsTheCommentAndQuotes(string line, string expected)
    {
        var doc = IniDocument.Parse($"[wsl2]\n{line}\n");

        doc.Set("wsl2", "memory", "4GB");

        Assert.Equal($"[wsl2]\n{expected}\n", doc.ToString());
    }

    [Theory]
    [InlineData("")]
    [InlineData("[boot]\ncommand=old # jobs\n")]
    [InlineData("[boot]\ncommand=\"old\"\n")]
    public void Set_ValueWithItsOwnComment_IsStableWhenRepeated(string text)
    {
        var doc = IniDocument.Parse(text);

        doc.Set("boot", "command", "service cron start # jobs");
        doc.Set("boot", "command", "service cron start # jobs");

        Assert.Equal("[boot]\ncommand=service cron start # jobs\n", doc.ToString());
    }

    [Theory]
    [InlineData("sh -c \"service cron start\"")]
    [InlineData("\"service cron start\"")]
    public void Set_ValueWithQuotes_IsNotQuotedAgain(string value)
    {
        var doc = IniDocument.Parse("[boot]\ncommand=\"old\"\n");

        doc.Set("boot", "command", value);

        Assert.Equal($"[boot]\ncommand={value}\n", doc.ToString());
    }
}
