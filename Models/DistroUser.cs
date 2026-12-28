namespace DevPilot.Models;

/// <summary>Default user of a distribution, used to own mounted files.</summary>
/// <param name="Uid">Numeric user id, as text.</param>
/// <param name="Gid">Numeric group id, as text.</param>
/// <param name="Home">Home folder, for example "/home/dev".</param>
public sealed record DistroUser(string Uid, string Gid, string Home);
