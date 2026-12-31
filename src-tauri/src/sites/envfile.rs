//! A project's `.env`: reading the values Laravel would see, and rewriting the few keys
//! StackPort manages without disturbing a single other byte. Every write takes a backup first
//! (spec §3.5) — inside the StackPort root, never next to the file, so no `git add .` can
//! publish it — a file Laravel itself could not load is never written at all, and nothing here
//! runs unless the user clicked a fix. No value ever reaches a log line or an error message.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sites::envparse;

pub const ENV_FILE: &str = ".env";
pub const ENV_EXAMPLE: &str = ".env.example";

/// One line the `.env` helper proposes to change. `from` is `None` when the key is not there
/// yet, which is how the UI tells "değiştirilecek" apart from "eklenecek".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvChange {
    pub key: String,
    pub from: Option<String>,
    pub to: String,
}

pub fn env_path(site_path: &Path) -> PathBuf {
    site_path.join(ENV_FILE)
}

/// Every assignment Laravel would see, in file order, values already unquoted.
pub fn parse(text: &str) -> Vec<(String, String)> {
    envparse::entries(text)
        .into_iter()
        .map(|entry| (entry.key, entry.value))
        .collect()
}

/// The first value of `key` — the one Laravel's immutable loader keeps.
pub fn get(text: &str, key: &str) -> Option<String> {
    envparse::entries(text)
        .into_iter()
        .find(|entry| entry.key == key)
        .map(|entry| entry.value)
}

/// Characters that mean nothing special to phpdotenv: they neither end the value, nor start a
/// comment, nor open a variable reference.
fn is_bare_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '/' | '@' | '%' | '+' | ',' | '-')
}

/// One canonical safe spelling. Bare when every character is harmless, double-quoted otherwise —
/// with `\`, `"`, `$` and the line breaks escaped, so Laravel reads back exactly the string we
/// were given. The single-quoted form is never produced: it cannot carry a `'`.
pub fn quote_value(value: &str) -> String {
    if !value.is_empty() && value.chars().all(is_bare_safe) {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The line terminator a physical line carries, if any.
fn eol_of(line: &str) -> &str {
    ["\r\n", "\n"]
        .into_iter()
        .find(|eol| line.ends_with(eol))
        .unwrap_or("")
}

/// True when the file uses CRLF more often than a bare LF.
fn crlf_dominant(text: &str) -> bool {
    text.matches("\r\n").count() * 2 > text.matches('\n').count()
}

/// Rewrites the first line of each key and appends the ones that are not there yet. A rewritten
/// line keeps its indentation, its `export` prefix and its own terminator, and loses only the
/// old value with any comment that trailed it; every other byte of the file — comments, blank
/// lines, order, CRLF endings, a missing final newline — comes back unchanged.
pub fn apply(text: &str, changes: &[EnvChange]) -> String {
    // Laravel refuses this file, so everything after the damage is invisible to it and to the
    // scanner: an appended key would land where nobody reads it and be appended again on the
    // next run. Nothing is touched until the user has repaired the file.
    if !unloadable_lines(text).is_empty() {
        return text.to_string();
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let entries = envparse::entries(text);
    // `Some("")` means "drop this line"; a real replacement always carries at least `KEY=`.
    let mut rewritten: Vec<Option<String>> = vec![None; lines.len()];
    let mut appended: Vec<String> = Vec::new();
    for change in changes {
        // `EnvChange` crosses IPC, so the key can be anything; one that is not a phpdotenv name
        // could only ever be appended, and would come back as a change on every run.
        if !envparse::is_valid_name(&change.key) {
            continue;
        }
        let Some(entry) = entries.iter().find(|entry| entry.key == change.key) else {
            appended.push(format!("{}={}", change.key, quote_value(&change.to)));
            continue;
        };
        if entry.value == change.to {
            continue;
        }
        let (Some(first), Some(last)) = (lines.get(entry.first_line), lines.get(entry.last_line))
        else {
            continue;
        };
        let head = first.get(..entry.head_len).unwrap_or(first);
        let line = format!("{head}{}{}", quote_value(&change.to), eol_of(last));
        if let Some(slot) = rewritten.get_mut(entry.first_line) {
            *slot = Some(line);
        }
        // A value that spanned several lines leaves no orphan halves behind.
        for slot in rewritten
            .iter_mut()
            .take(entry.last_line + 1)
            .skip(entry.first_line + 1)
        {
            *slot = Some(String::new());
        }
    }
    let mut out = String::with_capacity(text.len() + 64);
    for (index, line) in lines.iter().enumerate() {
        match rewritten.get(index).and_then(Option::as_deref) {
            Some(replacement) => out.push_str(replacement),
            None => out.push_str(line),
        }
    }
    if !appended.is_empty() {
        let eol = if crlf_dominant(text) { "\r\n" } else { "\n" };
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        for line in &appended {
            out.push_str(line);
            out.push_str(eol);
        }
    }
    out
}

/// The 1-based physical lines Laravel's own loader would refuse the file on, ascending and
/// without repeats. An empty result means the file loads.
pub fn unloadable_lines(text: &str) -> Vec<usize> {
    let mut lines: Vec<usize> = envparse::problems(text)
        .into_iter()
        .map(|i| i + 1)
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// The changes that would turn `text` into `desired`; keys that already hold the wanted value
/// are left out, so an empty result means "nothing to do".
pub fn diff(text: &str, desired: &[(String, String)]) -> Vec<EnvChange> {
    if !unloadable_lines(text).is_empty() {
        return Vec::new();
    }
    desired
        .iter()
        .filter_map(|(key, want)| {
            let current = get(text, key);
            (current.as_deref() != Some(want.as_str())).then(|| EnvChange {
                key: key.clone(),
                from: current,
                to: want.clone(),
            })
        })
        .collect()
}

/// The disk half: `read`, `write_with_backup` and `copy_example` live in `envfile_io.rs` and are
/// re-exported here, so `envfile::read` keeps resolving.
#[path = "envfile_io.rs"]
mod io;
pub use io::*;

#[cfg(test)]
#[path = "envfile_tests.rs"]
mod tests;
