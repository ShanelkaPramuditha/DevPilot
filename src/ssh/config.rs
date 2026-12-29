//! An OpenSSH client config file (~/.ssh/config) that can be edited without losing anything: lines
//! that are not changed (comments, blank lines, indentation, Match blocks, unknown options) are
//! written back exactly as they were.

use std::fmt;

use regex_lite::Regex;

/// The options the host form edits, in the order they are written for new hosts.
pub const KEYWORDS: [&str; 6] = ["HostName", "User", "Port", "IdentityFile", "ProxyJump", "ForwardAgent"];

/// Positions in `KEYWORDS`.
pub const HOST_NAME: usize = 0;
pub const USER: usize = 1;
pub const PORT: usize = 2;
pub const IDENTITY_FILE: usize = 3;
pub const PROXY_JUMP: usize = 4;
pub const FORWARD_AGENT: usize = 5;

/// A "Host" or "Match" block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Host {
    /// Its position among the blocks of the file.
    pub block: usize,
    /// The text after "Host" or "Match": names and wildcards, or the conditions.
    pub patterns: String,
    pub is_match: bool,
    /// One value for each of `KEYWORDS`.
    pub values: [Option<String>; 6],
    /// Everything else, including repeats of an option.
    pub other: Vec<(String, String)>,
}

impl Host {
    /// The name to connect with: the first one without wildcards.
    pub fn alias(&self) -> Option<&str> {
        let is_name = |name: &&str| !name.starts_with('!') && !name.contains(['*', '?']);
        self.patterns.split_whitespace().find(is_name).filter(|_| !self.is_match)
    }

    pub fn title(&self) -> String {
        match self.alias() {
            _ if self.is_match => format!("Match {}", self.patterns),
            None => format!("{} (defaults)", self.patterns),
            Some(_) => self.patterns.clone(),
        }
    }

    pub fn value(&self, keyword: usize) -> &str {
        self.values[keyword].as_deref().unwrap_or_default()
    }

    /// The text can be found in the names, address, user or jump host.
    pub fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        let values = [HOST_NAME, USER, PROXY_JUMP].map(|keyword| self.value(keyword));
        values.iter().chain([&self.patterns.as_str()]).any(|text| text.to_lowercase().contains(&search))
    }
}

/// The values to write. An empty one removes the option.
#[derive(Clone, Default)]
pub struct Edit {
    pub patterns: String,
    pub values: [String; 6],
}

impl Edit {
    pub fn of(host: &Host) -> Self {
        Self { patterns: host.patterns.clone(), values: host.values.clone().map(Option::unwrap_or_default) }
    }

    /// Whether this can be written. `others` are the names of the other hosts.
    pub fn check(&self, others: &[&str]) -> Result<(), String> {
        let names: Vec<&str> = self.patterns.split_whitespace().collect();
        if names.is_empty() {
            return Err("Enter a host name to connect with.".into());
        }
        if self.values.iter().chain([&self.patterns]).any(|text| text.contains(['\r', '\n', '"'])) {
            return Err("Values cannot contain line breaks or quotes (\").".into());
        }
        if names.iter().any(|name| name.starts_with('#')) {
            return Err("A host name cannot start with #, which begins a comment.".into());
        }
        if [HOST_NAME, USER].iter().any(|&keyword| self.values[keyword].trim().contains(' ')) {
            return Err("Address and user cannot contain spaces.".into());
        }

        let port = self.values[PORT].trim();
        let is_port = port.chars().all(|c| c.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|port| port > 0);
        if !port.is_empty() && !is_port {
            return Err("Port must be a number from 1 to 65535.".into());
        }
        match names.iter().find(|name| others.iter().any(|other| other.eq_ignore_ascii_case(name))) {
            Some(taken) => {
                Err(format!("Another host is already called \"{taken}\". SSH would only use the first one."))
            }
            None => Ok(()),
        }
    }

    fn patterns(&self) -> String {
        self.patterns.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

pub struct Document {
    lines: Vec<String>,
    newline: &'static str,
}

impl Document {
    /// Reads the file's text. Its line endings are kept.
    pub fn parse(text: &str) -> Self {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        Self { lines: text.lines().map(String::from).collect(), newline }
    }

    /// Files pulled in with Include; their hosts are not part of this document.
    pub fn includes(&self) -> Vec<String> {
        let includes = self.lines.iter().filter_map(|line| Line::parse(line)).filter(|line| line.is("Include"));
        includes.map(|line| line.value).collect()
    }

    /// The Host and Match blocks, in file order.
    pub fn hosts(&self) -> Vec<Host> {
        let host = |(block, (start, end)): (usize, (usize, usize))| {
            let header = Line::parse(&self.lines[start]).expect("a block starts with Host or Match");
            let mut other: Vec<(String, String)> = self.lines[start + 1..end]
                .iter()
                .filter_map(|line| Line::parse(line))
                .map(|line| (line.keyword, line.value))
                .collect();
            // SSH uses the first value of an option. Repeats, such as a second IdentityFile, stay
            // with the other options.
            let values = KEYWORDS.map(|keyword| {
                let index = other.iter().position(|(name, _)| name.eq_ignore_ascii_case(keyword))?;
                Some(other.remove(index).1)
            });
            Host { block, is_match: header.is("Match"), patterns: header.value, values, other }
        };
        self.blocks().into_iter().enumerate().map(host).collect()
    }

    /// Adds a host before the first "Host *" or Match block: SSH uses the first value it finds, so
    /// after those a host would get their values instead of its own.
    pub fn add(&mut self, edit: &Edit) {
        let mut block = vec![format!("Host {}", edit.patterns())];
        for (keyword, value) in KEYWORDS.iter().zip(&edit.values).filter(|(_, value)| !value.trim().is_empty()) {
            block.push(format!("    {keyword} {}", quote(value)));
        }
        self.insert(block);
    }

    /// Adds a host with everything that is in another one, except for what was edited.
    pub fn duplicate(&mut self, block: usize, edit: &Edit) {
        let (start, end) = self.blocks()[block];
        let mut copy = self.lines[start..end].to_vec();
        while copy.last().is_some_and(|line| line.trim().is_empty()) {
            copy.pop();
        }
        let start = self.insert(copy);
        let block = self.blocks().iter().position(|(header, _)| *header == start);
        self.update(block.expect("the copy starts with Host"), edit);
    }

    /// Puts a block where new hosts go, and returns its first line.
    fn insert(&mut self, mut block: Vec<String>) -> usize {
        let catches_all = |&start: &usize| {
            let header = Line::parse(&self.lines[start]).expect("a block starts with Host or Match");
            header.is("Match") || header.value.split_whitespace().any(|name| name == "*")
        };
        let first = self.blocks().into_iter().map(|(start, _)| start).find(catches_all);
        let at = first.map_or(self.lines.len(), |start| self.comment_start(start));

        // One blank line between blocks.
        let gap = at > 0 && !self.is_blank(at - 1);
        if gap {
            block.insert(0, String::new());
        }
        if at < self.lines.len() && !self.is_blank(at) {
            block.push(String::new());
        }
        self.lines.splice(at..at, block);
        at + usize::from(gap)
    }

    /// Changes the names and edited options of a block. Its other lines stay.
    pub fn update(&mut self, block: usize, edit: &Edit) {
        let start = self.blocks()[block].0;
        let header = Line::parse(&self.lines[start]).expect("a block starts with Host or Match");
        self.lines[start] = header.with(&edit.patterns());

        for (keyword, value) in KEYWORDS.iter().zip(&edit.values) {
            let (start, end) = self.blocks()[block];
            let options: Vec<(usize, Line)> =
                (start + 1..end).filter_map(|index| Some((index, Line::parse(&self.lines[index])?))).collect();
            let existing = options.iter().find(|(_, line)| line.is(keyword));
            match (existing, value.trim().is_empty()) {
                (Some(&(index, _)), true) => drop(self.lines.remove(index)),
                (None, true) => {}
                (Some((index, line)), false) => self.lines[*index] = line.with(&quote(value)),
                (None, false) => {
                    // After the last option, indented like it.
                    let last = options.last().map(|(index, line)| (*index, line.indent.as_str()));
                    let (last, indent) = last.unwrap_or((start, "    "));
                    self.lines.insert(last + 1, format!("{indent}{keyword} {}", quote(value)));
                }
            }
        }
    }

    /// Removes a block with the comment lines directly above it.
    pub fn remove(&mut self, block: usize) {
        let (start, mut end) = self.blocks()[block];
        let from = self.comment_start(start);
        while end > start + 1 && self.is_blank(end - 1) {
            end -= 1;
        }
        self.lines.drain(from..end);

        // No double gap where it was, and none at the start or end of the file.
        while from < self.lines.len() && self.is_blank(from) && (from == 0 || self.is_blank(from - 1)) {
            self.lines.remove(from);
        }
        while from >= self.lines.len() && !self.lines.is_empty() && self.is_blank(self.lines.len() - 1) {
            self.lines.pop();
        }
    }

    /// Finds a host again in a file that may have changed since it was shown: by its position,
    /// then by its names.
    pub fn find(&self, host: &Host) -> Result<usize, String> {
        let hosts = self.hosts();
        let same: Vec<usize> = hosts.iter().filter(|h| h.patterns == host.patterns).map(|h| h.block).collect();
        match same[..] {
            _ if same.contains(&host.block) => Ok(host.block),
            [only] => Ok(only),
            _ => Err(format!(
                "The SSH config file was changed outside DevPilot and \"{}\" could not be found reliably. The list has \
                 been reloaded; please try again.",
                host.patterns
            )),
        }
    }

    fn is_blank(&self, line: usize) -> bool {
        self.lines[line].trim().is_empty()
    }

    /// Start and end of each block: from its Host or Match line to the next one.
    fn blocks(&self) -> Vec<(usize, usize)> {
        let is_header = |line: &String| Line::parse(line).is_some_and(|line| line.is("Host") || line.is("Match"));
        let starts: Vec<usize> = (0..self.lines.len()).filter(|&index| is_header(&self.lines[index])).collect();
        let end = |index: usize| starts.get(index + 1).map_or(self.lines.len(), |&next| self.comment_start(next));
        starts.iter().enumerate().map(|(index, &start)| (start, end(index))).collect()
    }

    /// The first of the comment lines directly above a line.
    fn comment_start(&self, line: usize) -> usize {
        let comments = self.lines[..line].iter().rev().take_while(|line| line.trim_start().starts_with('#'));
        line - comments.count()
    }
}

impl fmt::Display for Document {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.lines.iter().try_for_each(|line| write!(f, "{line}{}", self.newline))
    }
}

/// An option: its indentation, keyword as written, value without quotes, and the comment after it.
struct Line {
    indent: String,
    keyword: String,
    value: String,
    comment: String,
}

impl Line {
    fn parse(text: &str) -> Option<Self> {
        // "Keyword value" or "Keyword=value"
        static PATTERN: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let pattern = PATTERN
            .get_or_init(|| Regex::new(r"^(\s*)([A-Za-z][A-Za-z0-9]*)(?:\s*=\s*|\s+)(.*)$").expect("a valid pattern"));
        let found = pattern.captures(text)?;
        // These are commands, and everything after them belongs to the command.
        let is_command =
            ["ProxyCommand", "LocalCommand", "RemoteCommand"].iter().any(|k| k.eq_ignore_ascii_case(&found[2]));
        let (value, comment) = if is_command { (&found[3], "") } else { split_comment(&found[3]) };
        let value = value.trim();
        let unquoted = value.strip_prefix('"').and_then(|value| value.strip_suffix('"'));
        let value = unquoted.filter(|value| !value.contains('"')).unwrap_or(value);
        Some(Self {
            indent: found[1].into(),
            keyword: found[2].into(),
            value: value.into(),
            comment: comment.trim_end().into(),
        })
    }

    /// The line with another value.
    fn with(&self, value: &str) -> String {
        let space = if self.comment.is_empty() { "" } else { " " };
        format!("{}{} {value}{space}{}", self.indent, self.keyword, self.comment)
    }

    fn is(&self, keyword: &str) -> bool {
        self.keyword.eq_ignore_ascii_case(keyword)
    }
}

/// A comment starts at a word that begins with "#", outside quotes.
fn split_comment(text: &str) -> (&str, &str) {
    let (mut quoted, mut word_start) = (false, true);
    for (index, c) in text.char_indices() {
        if c == '#' && word_start && !quoted {
            return text.split_at(index);
        }
        quoted ^= c == '"';
        word_start = c.is_whitespace();
    }
    (text, "")
}

/// Values with spaces, such as Windows paths, need quotes, and so does a "#".
fn quote(value: &str) -> String {
    let value = value.trim();
    if value.contains(|c: char| c.is_whitespace() || c == '#') { format!("\"{value}\"") } else { value.into() }
}
