//! Rules for distribution names.

/// Says why a name cannot be used. WSL accepts letters, digits, '.', '-' and '_'.
/// Names that pass are also safe to put in a command line.
pub fn validate(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() {
        return Err("Enter a name for the distribution.");
    }

    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if name.len() > 64 || !name.chars().all(allowed) {
        return Err("Use only letters, digits, dots (.), hyphens (-) and underscores (_).");
    }

    Ok(())
}

/// `validate`, and that no distribution has the name yet. WSL compares names without case.
pub fn validate_new<'a>(name: &str, existing: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    validate(name)?;
    if existing.into_iter().any(|taken| taken.eq_ignore_ascii_case(name)) {
        return Err(format!("A distribution named {name} already exists."));
    }
    Ok(())
}

/// The name to suggest for a backup file: Ubuntu-24.04.tar.gz → Ubuntu-24.04
pub fn of_backup(mut file: &str) -> &str {
    let is_known = |extension: &str| ["tar", "gz", "xz", "vhdx"].iter().any(|e| e.eq_ignore_ascii_case(extension));
    while let Some((name, _)) = file.rsplit_once('.').filter(|(_, extension)| is_known(extension)) {
        file = name;
    }
    file
}

/// A free name for a copy: Ubuntu → Ubuntu-copy, Ubuntu-copy-2...
pub fn suggest_copy(original: &str, existing: &[&str]) -> String {
    let free = |name: &String| !existing.iter().any(|taken| taken.eq_ignore_ascii_case(name));
    let first = format!("{original}-copy");
    if free(&first) {
        return first;
    }
    (2..).map(|number| format!("{first}-{number}")).find(free).unwrap_or(first)
}
