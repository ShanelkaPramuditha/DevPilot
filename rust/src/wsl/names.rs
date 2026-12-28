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
