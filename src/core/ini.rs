//! A small INI editor for wsl.conf and .wslconfig. Changing a value keeps everything else in the
//! file: comments, order and unknown keys. Names are matched without case, as WSL does.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ini {
    lines: Vec<String>,
}

/// A "key=value # comment" line taken apart.
struct Pair<'a> {
    key: &'a str,
    value: &'a str,
    quoted: bool,
    comment: &'a str,
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        // Blank lines at the end are dropped; `Display` adds one final newline.
        Self { lines: text.trim_end().lines().map(String::from).collect() }
    }

    /// The value without its quotes or the comment after it.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.find_key(section, key).and_then(|index| split(&self.lines[index])).map(|pair| pair.value)
    }

    /// Sets a value, or removes the key when the value is empty. A line that already has the value
    /// is not touched; a changed line keeps its quotes and comment.
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let value = value.trim();
        let found = self.find_key(section, key);
        if value.is_empty() {
            if let Some(index) = found {
                self.lines.remove(index);
                self.remove_section_if_empty(section);
            }
            return;
        }

        let line = format!("{key}={value}");
        if let Some(index) = found {
            if let (Some(old), Some(new)) = (split(&self.lines[index]), split(&line)) {
                if old.value == value {
                    return;
                }
                // A new value can bring its own quotes or comment.
                if !new.quoted && new.comment.is_empty() && !value.contains('"') {
                    let quote = if old.quoted { "\"" } else { "" };
                    let space = if old.comment.is_empty() { "" } else { " " };
                    self.lines[index] = format!("{key}={quote}{value}{quote}{space}{}", old.comment);
                    return;
                }
            }
            self.lines[index] = line;
            return;
        }

        let Some(header) = self.find_section(section) else {
            if !self.lines.is_empty() {
                self.lines.push(String::new());
            }
            self.lines.extend([format!("[{section}]"), line]);
            return;
        };

        // After the last setting, so a comment that introduces the next section stays with it.
        let end = self.section_end(header);
        let last = (header + 1..end).rev().find(|&index| split(&self.lines[index]).is_some());
        self.lines.insert(last.unwrap_or(header) + 1, line);
    }

    fn remove_section_if_empty(&mut self, section: &str) {
        let Some(header) = self.find_section(section) else {
            return;
        };
        let end = self.section_end(header);
        if self.lines[header + 1..end].iter().any(|line| !line.trim().is_empty()) {
            return;
        }

        self.lines.drain(header..end);
        if header > 0 && self.lines[header - 1].trim().is_empty() {
            self.lines.remove(header - 1);
        }
    }

    fn find_section(&self, section: &str) -> Option<usize> {
        self.lines.iter().position(|line| section_name(line).is_some_and(|name| name.eq_ignore_ascii_case(section)))
    }

    fn section_end(&self, header: usize) -> usize {
        let next = self.lines[header + 1..].iter().position(|line| section_name(line).is_some());
        next.map_or(self.lines.len(), |offset| header + 1 + offset)
    }

    fn find_key(&self, section: &str, key: &str) -> Option<usize> {
        let mut current = "";
        for (index, line) in self.lines.iter().enumerate() {
            if let Some(name) = section_name(line) {
                current = name;
            } else if current.eq_ignore_ascii_case(section)
                && split(line).is_some_and(|pair| pair.key.eq_ignore_ascii_case(key))
            {
                return Some(index);
            }
        }
        None
    }
}

/// The whole file with LF line endings and one final newline.
impl std::fmt::Display for Ini {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{}", self.lines.join("\n"))
    }
}

fn section_name(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']').map(str::trim)
}

fn split(line: &str) -> Option<Pair<'_>> {
    let line = line.trim();
    if line.starts_with(['#', ';']) {
        return None;
    }
    let (key, value) = line.split_once('=').filter(|(key, _)| !key.is_empty())?;

    let (value, comment) = split_comment(value.trim());
    let inner = value.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
    Some(Pair { key: key.trim(), value: inner.unwrap_or(value), quoted: inner.is_some(), comment })
}

/// A comment starts at a "#" at the start or after a space, outside quotes.
fn split_comment(value: &str) -> (&str, &str) {
    let mut from = 0;
    if let Some(rest) = value.strip_prefix('"') {
        // Only what follows the closing quote can be a comment.
        let mut escaped = false;
        let closes = |c: char| {
            c == '"' && !std::mem::take(&mut escaped) || {
                escaped = c == '\\' && !escaped;
                false
            }
        };
        let Some(close) = rest.find(closes) else {
            return (value, "");
        };
        from = close + 2;
        if !value[from..].trim_start().starts_with('#') || value[from..].starts_with('#') {
            return (value, "");
        }
    }

    let is_start = |&(index, _): &(usize, &str)| index == 0 || value[..index].ends_with(char::is_whitespace);
    match value.match_indices('#').filter(|(index, _)| *index >= from).find(is_start) {
        Some((index, _)) => (value[..index].trim(), &value[index..]),
        None => (value, ""),
    }
}
