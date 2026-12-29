//! Matches typed text against command names the way editor command palettes do: the typed
//! characters must appear in order, and matches that are contiguous, at the start of words,
//! or at the start of the text rank higher.

/// A score (higher is better), or `None` when the text does not match.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> = query.trim().chars().map(fold).collect();
    if query.is_empty() {
        return Some(0);
    }

    let text: Vec<char> = text.chars().collect();
    let folded: Vec<char> = text.iter().copied().map(fold).collect();

    // A plain substring is the strongest signal; earlier is better.
    if let Some(index) = folded.windows(query.len()).position(|part| part == query) {
        let bonus = if is_word_start(&text, index) { 200 } else { 0 };
        return Some(1000 - index as i32 + bonus);
    }

    let mut score = 0;
    let mut position = 0;
    let mut previous = None;
    for &c in query.iter().filter(|c| !c.is_whitespace()) {
        let found = position + folded[position..].iter().position(|&t| t == c)?;
        score += 10;
        if previous.is_some_and(|p| found == p + 1) {
            score += 15; // continues the previous match
        }
        if is_word_start(&text, found) {
            score += 20; // "ot" → "Open Terminal"
        }

        score -= (found - position).min(10) as i32; // characters skipped
        previous = Some(found);
        position = found + 1;
    }

    Some(score)
}

/// One character in, one out, so positions in the folded text match the original.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn is_word_start(text: &[char], index: usize) -> bool {
    index == 0 || !text[index - 1].is_alphanumeric() || (text[index].is_uppercase() && text[index - 1].is_lowercase())
}
