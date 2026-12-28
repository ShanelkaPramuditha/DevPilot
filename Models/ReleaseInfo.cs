using DevPilot.Core;

namespace DevPilot.Models;

/// <summary>A published GitHub release of DevPilot.</summary>
/// <param name="Tag">The git tag, for example "v1.5.0".</param>
/// <param name="Notes">Release notes in Markdown.</param>
/// <param name="PageUrl">The release page on GitHub.</param>
/// <param name="IsPreRelease">Marked as a pre-release on GitHub, or by the version itself.</param>
public sealed record ReleaseInfo(
    SemanticVersion Version,
    string Tag,
    string Title,
    string Notes,
    string PageUrl,
    DateTimeOffset? PublishedAt,
    bool IsPreRelease,
    IReadOnlyList<ReleaseAsset> Assets);
