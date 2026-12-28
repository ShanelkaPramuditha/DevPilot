using System.Text.RegularExpressions;

namespace DevPilot.Core;

/// <summary>
/// A minimal INI file editor for wsl.conf and .wslconfig. Changing a value
/// keeps everything else in the file (comments, ordering, unknown keys).
/// Section and key names are matched case-insensitively, as WSL does.
/// </summary>
public sealed partial class IniDocument
{
    private readonly List<string> _lines;

    private IniDocument(List<string> lines)
    {
        _lines = lines;
    }

    /// <summary>Reads the text of an INI file; null is an empty file.</summary>
    public static IniDocument Parse(string? text)
    {
        var lines = (text ?? "").Replace("\r\n", "\n").Split('\n').ToList();

        // Drop trailing blank lines; ToString adds one final newline.
        while (lines.Count > 0 && lines[^1].Trim().Length == 0)
        {
            lines.RemoveAt(lines.Count - 1);
        }

        return new IniDocument(lines);
    }

    /// <summary>The value without surrounding quotes or a comment after it, or null when the key is not set.</summary>
    public string? Get(string section, string key)
    {
        int index = FindKey(section, key);
        return index < 0 ? null : SplitKeyValue(_lines[index])?.Value;
    }

    /// <summary>
    /// Sets a value, or removes the key when the value is null or empty. A line that already has
    /// the value is not touched; a changed line keeps its quotes and the comment after the value.
    /// </summary>
    public void Set(string section, string key, string? value)
    {
        int index = FindKey(section, key);

        if (string.IsNullOrWhiteSpace(value))
        {
            if (index >= 0)
            {
                _lines.RemoveAt(index);
                RemoveSectionIfEmpty(section);
            }

            return;
        }

        string line = $"{key}={value.Trim()}";
        if (index >= 0)
        {
            var old = SplitKeyValue(_lines[index])!.Value;
            var changed = SplitKeyValue(line)!.Value;
            if (old.Value == value.Trim())
            {
                return;
            }

            if (changed.Quoted || changed.Comment.Length > 0 || value.Contains('"', StringComparison.Ordinal))
            {
                // The new value brings its own quotes or comment.
                _lines[index] = line;
            }
            else
            {
                string quote = old.Quoted ? "\"" : "";
                string comment = old.Comment.Length > 0 ? $" {old.Comment}" : "";
                _lines[index] = $"{key}={quote}{changed.Value}{quote}{comment}";
            }

            return;
        }

        int header = FindSection(section);
        if (header < 0)
        {
            if (_lines.Count > 0)
            {
                _lines.Add("");
            }

            _lines.Add($"[{section}]");
            _lines.Add(line);
            return;
        }

        // Insert after the last setting of the section, so comments that
        // introduce the next section stay with it.
        int insertAt = header + 1;
        for (int i = header + 1; i < _lines.Count && !IsSectionHeader(_lines[i], out _); i++)
        {
            if (SplitKeyValue(_lines[i]) is not null)
            {
                insertAt = i + 1;
            }
        }

        _lines.Insert(insertAt, line);
    }

    /// <summary>
    /// Removes a section header that no longer has any lines under it
    /// (written by this app when its last setting was cleared).
    /// </summary>
    private void RemoveSectionIfEmpty(string section)
    {
        int header = FindSection(section);
        if (header < 0)
        {
            return;
        }

        int end = header + 1;
        while (end < _lines.Count && !IsSectionHeader(_lines[end], out _))
        {
            if (_lines[end].Trim().Length > 0)
            {
                return;
            }

            end++;
        }

        _lines.RemoveRange(header, end - header);
        if (header > 0 && header <= _lines.Count && _lines[header - 1].Trim().Length == 0)
        {
            _lines.RemoveAt(header - 1);
        }
    }

    /// <summary>The whole file with LF line endings and one final newline.</summary>
    public override string ToString() => string.Join("\n", _lines) + "\n";

    private int FindSection(string section)
    {
        for (int i = 0; i < _lines.Count; i++)
        {
            if (IsSectionHeader(_lines[i], out string name) && name.Equals(section, StringComparison.OrdinalIgnoreCase))
            {
                return i;
            }
        }

        return -1;
    }

    private int FindKey(string section, string key)
    {
        string current = "";
        for (int i = 0; i < _lines.Count; i++)
        {
            if (IsSectionHeader(_lines[i], out string name))
            {
                current = name;
                continue;
            }

            if (current.Equals(section, StringComparison.OrdinalIgnoreCase)
                && SplitKeyValue(_lines[i]) is { } pair
                && pair.Key.Equals(key, StringComparison.OrdinalIgnoreCase))
            {
                return i;
            }
        }

        return -1;
    }

    private static bool IsSectionHeader(string line, out string name)
    {
        string trimmed = line.Trim();
        if (trimmed.StartsWith('[') && trimmed.EndsWith(']'))
        {
            name = trimmed[1..^1].Trim();
            return true;
        }

        name = "";
        return false;
    }

    private static (string Key, string Value, bool Quoted, string Comment)? SplitKeyValue(string line)
    {
        string trimmed = line.Trim();
        if (trimmed.Length == 0 || trimmed.StartsWith('#') || trimmed.StartsWith(';'))
        {
            return null;
        }

        int equals = trimmed.IndexOf('=');
        if (equals <= 0)
        {
            return null;
        }

        string value = trimmed[(equals + 1)..].Trim();

        // A comment starts at a "#" after a space, outside quotes.
        string comment = "";
        if (TrailingComment().Match(value) is { Success: true } match)
        {
            comment = match.Groups["comment"].Value;
            value = match.Groups["value"].Value.Trim();
        }

        // Strip matching quotes, which WSL also accepts.
        bool quoted = value.Length >= 2 && value[0] == '"' && value[^1] == '"';
        if (quoted)
        {
            value = value[1..^1];
        }

        return (trimmed[..equals].Trim(), value, quoted, comment);
    }

    [GeneratedRegex(@"^(?<value>""[^""]*""\s+|(?!"")(?:.*?\s)?)(?<comment>#.*)$")]
    private static partial Regex TrailingComment();
}
