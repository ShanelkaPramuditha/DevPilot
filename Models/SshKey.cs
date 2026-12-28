namespace DevPilot.Models;

/// <summary>
/// An SSH key pair in the .ssh folder. Either file can be missing: a private key without
/// its .pub, or a public key on its own.
/// </summary>
/// <param name="Name">Path of the private key relative to the .ssh folder, for example "id_ed25519".</param>
/// <param name="Type">ED25519, RSA, ECDSA...; "Unknown" when there is no public key to read.</param>
/// <param name="Bits">Key size, when known.</param>
/// <param name="Fingerprint">"SHA256:..." as ssh-keygen prints it; null when there is no public key.</param>
public sealed record SshKey(
    string Name,
    string? PrivatePath,
    string? PublicPath,
    string Type,
    int? Bits,
    string? Fingerprint,
    string Comment,
    DateTime Created)
{
    /// <summary>The key is loaded in ssh-agent (set after asking the agent).</summary>
    public bool InAgent { get; init; }

    public string TypeText => Bits is { } bits && !Type.Equals("ED25519", StringComparison.OrdinalIgnoreCase) ? $"{Type} {bits}" : Type;

    public string AgentText => InAgent ? "Loaded" : "";

    public string CreatedText => Created.ToString("d MMM yyyy", System.Globalization.CultureInfo.CurrentCulture);

    /// <summary>What is wrong with the pair, for the tooltip; null when both files are there.</summary>
    public string? Problem => (PrivatePath, PublicPath) switch
    {
        (null, _) => "Public key only: the private key is not in this folder.",
        (_, null) => "The public key (.pub) is missing. Right-click → Create Public Key.",
        _ => null
    };
}
