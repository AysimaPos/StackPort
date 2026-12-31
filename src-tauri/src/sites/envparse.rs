//! A phpdotenv-shaped scanner for a project's `.env`: it finds the assignments Laravel would
//! see and remembers which physical lines each one occupies, so the writer can put a value back
//! without touching anything else.
//!
//! The rules come from `vlucas/phpdotenv` v5 — `Lines::process` (joining a double-quoted value
//! that spans lines) and `EntryParser::parse` (the name rules and the value state machine) —
//! which is what `laravel/framework` loads a `.env` with. Two deliberate differences: lines are
//! split on `\n` only (a lone `\r` is not a line break here), and an entry whose value has junk
//! after it (`KEY=hello world`) keeps the part before the junk instead of failing the whole
//! file, so the writer can still repair such a line in place.

/// One assignment phpdotenv would accept, tied to the lines it occupies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub key: String,
    pub value: String,
    /// Index of the entry's first physical line in `text.split_inclusive('\n')`.
    pub first_line: usize,
    /// Index of its last physical line — the same one unless the value spans lines.
    pub last_line: usize,
    /// Byte length of the first line's head: everything up to and including the `=`.
    pub head_len: usize,
}

/// Every assignment in file order, duplicates included.
pub(super) fn entries(text: &str) -> Vec<Entry> {
    scan(text).entries
}

/// The physical lines (0-based) Laravel's own loader would not read as written. Three of them
/// make phpdotenv throw, so nothing at all loads: a value it refuses, a name it refuses, junk
/// after a complete value. The fourth — a double quote still open at the end of the file — does
/// **not** throw: `Lines::process` buffers from the opening quote onwards and then drops the
/// buffer, so Laravel boots with every key from there on silently missing. StackPort refuses to
/// write in either case, because what it would read back is not what the application sees.
pub(super) fn problems(text: &str) -> Vec<usize> {
    scan(text).problems
}

#[derive(Default)]
struct Scan {
    entries: Vec<Entry>,
    problems: Vec<usize>,
}

/// One assignment candidate: what it yields, and whether Laravel would refuse the file over it.
struct Candidate {
    entry: Option<Entry>,
    broken: bool,
}

fn scan(text: &str) -> Scan {
    let mut found = Scan::default();
    let mut buffer: Vec<&str> = Vec::new();
    let mut start = 0usize;
    let mut open = false;
    for (index, physical) in text.split_inclusive('\n').enumerate() {
        let line = strip_eol(physical);
        let starts_here = !open && looks_like_multiline_start(line);
        if starts_here {
            open = true;
            start = index;
            buffer.clear();
        }
        if open {
            buffer.push(line);
            if looks_like_multiline_stop(line, starts_here) {
                open = false;
                collect(
                    &mut found,
                    parse_entry(&buffer.join("\n"), start, index),
                    start,
                );
                buffer.clear();
            }
        } else {
            collect(&mut found, parse_entry(line, index, index), index);
        }
    }
    if open {
        // phpdotenv buffers from the opening quote to the end and yields nothing for any of it
        // (`Lines::process`) — it throws nothing, so Laravel boots with every key from here on
        // simply missing. The line that opened the quote is the one to report.
        found.problems.push(start);
    }
    found
}

fn collect(found: &mut Scan, candidate: Candidate, first_line: usize) {
    if candidate.broken {
        found.problems.push(first_line);
    }
    found.entries.extend(candidate.entry);
}

fn strip_eol(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// PHP's default trim list (`" \n\r\t\0\x0B"`), applied to both halves of an assignment.
fn is_php_trim(c: char) -> bool {
    matches!(c, ' ' | '\n' | '\r' | '\t' | '\0' | '\u{0b}')
}

/// What PHP's `ctype_space` accepts — plain ASCII, so a non-breaking space stays in the value.
fn is_php_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0b}' | '\u{0c}')
}

fn parse_entry(raw: &str, first_line: usize, last_line: usize) -> Candidate {
    let refused = Candidate {
        entry: None,
        broken: true,
    };
    if is_comment_or_whitespace(raw) {
        return Candidate {
            entry: None,
            broken: false,
        };
    }
    let Some(eq) = raw.find('=') else {
        // With no `=` phpdotenv takes the whole raw line as a name and clears that variable —
        // loadable when the name is one, fatal when it is not.
        return Candidate {
            entry: None,
            broken: parse_name(raw).is_none(),
        };
    };
    let Some(key) = parse_name(raw[..eq].trim_matches(is_php_trim)) else {
        return refused;
    };
    let (value, broken) = match parse_value(raw[eq + 1..].trim_matches(is_php_trim)) {
        Parsed::Clean(value) => (value, false),
        Parsed::Trailing(value) => (value, true),
        Parsed::Rejected => return refused,
    };
    Candidate {
        entry: Some(Entry {
            key,
            value,
            first_line,
            last_line,
            head_len: eq + 1,
        }),
        broken,
    }
}

fn is_comment_or_whitespace(line: &str) -> bool {
    let line = line.trim_matches(is_php_trim);
    line.is_empty() || line.starts_with('#')
}

/// Strips an `export ` prefix and a quoted name, then checks phpdotenv's name character set.
fn parse_name(name: &str) -> Option<String> {
    let mut name = name;
    if let Some(rest) = name.strip_prefix("export") {
        if rest.starts_with(is_php_space) {
            name = rest.trim_start_matches(is_php_space);
        }
    }
    for quote in ['"', '\''] {
        if name.len() >= 3 && name.starts_with(quote) && name.ends_with(quote) {
            name = &name[1..name.len() - 1];
            break;
        }
    }
    is_valid_name(name).then(|| name.to_string())
}

/// `[a-zA-Z0-9_.]` or, outside ASCII, a letter or a number — phpdotenv's
/// `[\p{Ll}\p{Lu}\p{M}\p{N}_.]` without a regex engine (combining marks are the one gap).
pub(super) fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || c == '_'
                || c == '.'
                || (!c.is_ascii() && (c.is_alphabetic() || c.is_numeric()))
        })
}

#[derive(Debug, Clone, Copy)]
enum State {
    Initial,
    Unquoted,
    SingleQuoted,
    DoubleQuoted,
    Escape,
    /// The value is complete; only whitespace or a comment may follow.
    Trailing,
    Comment,
}

/// What a value turned out to be.
enum Parsed {
    /// Exactly what Laravel would read.
    Clean(String),
    /// Readable, but phpdotenv fails the file on the junk that follows (`KEY=hello world`).
    Trailing(String),
    /// Unknown: an escape phpdotenv refuses, or a quote that never closes.
    Rejected,
}

/// `EntryParser::processToken` as a character machine.
fn parse_value(value: &str) -> Parsed {
    let mut out = String::with_capacity(value.len());
    let mut junk = false;
    let mut state = State::Initial;
    for c in value.chars() {
        state = match (state, c) {
            (State::Initial, '\'') => State::SingleQuoted,
            (State::Initial, '"') => State::DoubleQuoted,
            (State::Initial | State::Unquoted, '#') => State::Comment,
            (State::Unquoted, c) if is_php_space(c) => State::Trailing,
            (State::Initial | State::Unquoted, c) => {
                out.push(c);
                State::Unquoted
            }
            (State::SingleQuoted, '\'') => State::Trailing,
            (State::SingleQuoted, c) => {
                out.push(c);
                State::SingleQuoted
            }
            (State::DoubleQuoted, '"') => State::Trailing,
            (State::DoubleQuoted, '\\') => State::Escape,
            (State::DoubleQuoted, c) => {
                out.push(c);
                State::DoubleQuoted
            }
            (State::Escape, c) => match unescape(c) {
                Some(escaped) => {
                    out.push(escaped);
                    State::DoubleQuoted
                }
                None => return Parsed::Rejected,
            },
            (State::Trailing, c) if is_php_space(c) => State::Trailing,
            (State::Trailing, '#') => State::Comment,
            // phpdotenv fails the whole file here; the value itself is still readable, so we
            // keep it (a hand-edited `KEY=hello world` reads as `hello`) and flag the line.
            (State::Trailing, _) => {
                junk = true;
                State::Comment
            }
            (State::Comment, _) => State::Comment,
        };
    }
    match state {
        State::SingleQuoted | State::DoubleQuoted | State::Escape => Parsed::Rejected,
        _ if junk => Parsed::Trailing(out),
        _ => Parsed::Clean(out),
    }
}

/// The escape set of a double-quoted value; anything else is an error in phpdotenv.
fn unescape(c: char) -> Option<char> {
    match c {
        '"' | '\\' | '$' => Some(c),
        'f' => Some('\u{0c}'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\u{0b}'),
        _ => None,
    }
}

/// `Lines::looksLikeMultilineStart`: a `="` that no `#` precedes, with no closing quote yet.
fn looks_like_multiline_start(line: &str) -> bool {
    let Some(pos) = line.find("=\"") else {
        return false;
    };
    if line.find('#').is_some_and(|hash| hash < pos) {
        return false;
    }
    !looks_like_multiline_stop(line, true)
}

/// `Lines::looksLikeMultilineStop`: counts the quotes that are not escaped, after dropping
/// doubled backslashes — one closes a value that started earlier, two close one that started here.
fn looks_like_multiline_stop(line: &str, started: bool) -> bool {
    if line == "\"" {
        return true;
    }
    let stripped = line.replace("\\\\", "");
    let count = stripped
        .as_bytes()
        .windows(2)
        .filter(|w| w[0] != b'\\' && w[1] == b'"')
        .count();
    if started {
        count > 1
    } else {
        count >= 1
    }
}

#[cfg(test)]
#[path = "envparse_tests.rs"]
mod tests;
