using DevPilot.Services.Ssh;

namespace DevPilot.Tests.Services;

public class SshServiceTests
{
    [Theory]
    [InlineData(0, "", true, "Connected and logged in.")]
    [InlineData(1, "Invalid command: 'exit'", true, "Connected and logged in.")] // GitHub
    [InlineData(255, "Permission denied (publickey).", false, "Permission denied (publickey).")]
    [InlineData(255, "", false, "ssh exited with code 255.")]
    public void ReadTestResult_OnlySshsOwnErrorIsAFailedLogin(int exitCode, string error, bool success, string message) =>
        Assert.Equal((success, message), SshService.ReadTestResult(exitCode, error));
}
