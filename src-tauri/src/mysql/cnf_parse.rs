//! Reading a MySQL option file the way mysqld reads one.
//!
//! Split out of `mysql::cnf` (which is `#[path]`-attached to it and re-exports every name
//! below) so that file stays inside the ~300-line rule. Nothing here touches the filesystem:
//! it is the syntax half — group names, option names, values — and `cnf` is the file half.
use crate::mysql::validate::validate_series;

/// Normalizes a raw option-file value the way MySQL itself parses one (verified against
/// 8.4.11's `--validate-config`, review finding M2): a value that starts with `"` or `'` and has
/// a matching closing quote keeps only the text between that pair — a `#` inside it is *not* a
/// comment. Otherwise everything from the first `#` onward is a trailing comment and is dropped.
/// Surrounding whitespace is trimmed here too; this is the only place the comment/quote syntax
/// lives (`core/kvfile.rs` is shared with php.ini parsing, which has neither).
pub(super) fn normalize_value(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(quote) = trimmed.chars().next() {
        if (quote == '"' || quote == '\'') && trimmed.len() > 1 {
            if let Some(close) = trimmed[1..].find(quote) {
                return trimmed[1..1 + close].to_string();
            }
        }
    }
    match trimmed.split_once('#') {
        Some((before, _)) => before.trim().to_string(),
        None => trimmed.to_string(),
    }
}

/// `-` and `_` are interchangeable in a MySQL option name, and a `loose-`/`loose_` prefix only
/// means "apply this, but do not fail if the server does not know it" — the option named is the
/// rest. Normalises both away, for every lookup and comparison.
pub fn normalize_option_key(key: &str) -> String {
    let normalized = key.trim().replace('-', "_");
    match normalized.strip_prefix("loose_") {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => normalized,
    }
}

/// The groups mysqld itself reads a **server** option from: `[mysqld]`, `[server]` and — when
/// the series is known — the version-suffixed `[mysqld-<series>]` that every MySQL upgrade
/// guide shows.
///
/// A reader that knows only `[mysqld]` leaves the `lower_case_table_names` lock one group
/// header away from being walked around, and makes `socket`/`port` invisible when they are set
/// in one of the other two.
pub fn server_groups(series: Option<&str>) -> Vec<String> {
    let mut groups = vec!["mysqld".to_string(), "server".to_string()];
    if let Some(series) = series.filter(|s| validate_series(s).is_ok()) {
        groups.push(format!("mysqld-{series}"));
    }
    groups
}

/// A line that carries an option name and nothing else (`skip-log-bin`) rather than a
/// directive (`!includedir …`), a comment or a blank.
fn is_bare_option(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Every value the file assigns to `key` inside any of `groups`, in file order. The last one is
/// what mysqld uses. A bare flag line (`skip-log-bin`) counts, with an empty value.
///
/// Scanning *every* matching header is the point: an option file may open the same group more
/// than once, and mysqld reads a server option out of several group names — a reader that stops
/// at the first `[mysqld]` is blind to the rest, which is exactly how a locked key would be
/// changed behind the lock's back.
///
/// **What this does not do:** `!include` / `!includedir` are not followed. A file StackPort
/// cannot read whole is one it cannot lock, so `mysql::editing::save_cnf` refuses a candidate
/// that carries either directive rather than half-understanding it
/// ([`has_include_directive`]).
pub fn option_values<'a>(text: &'a str, groups: &[String], key: &str) -> Vec<&'a str> {
    let wanted = normalize_option_key(key);
    let headers: Vec<String> = groups.iter().map(|g| format!("[{g}]")).collect();
    let mut inside = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = headers.iter().any(|h| trimmed == h.as_str());
            continue;
        }
        if !inside
            || trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with(';')
            || trimmed.starts_with('!')
        {
            continue;
        }
        match line.split_once('=') {
            Some((name, value)) if normalize_option_key(name) == wanted => out.push(value.trim()),
            Some(_) => {}
            // A flag with no `=` is an option set to its "on" form, not an absent option.
            None if is_bare_option(trimmed) && normalize_option_key(trimmed) == wanted => {
                out.push("")
            }
            None => {}
        }
    }
    out
}

/// The effective value: the last of [`option_values`], unquoted and comment-stripped.
pub fn option_value(text: &str, groups: &[String], key: &str) -> Option<String> {
    option_values(text, groups, key)
        .last()
        .map(|raw| normalize_value(raw))
}

/// A server option's effective value, read from every group mysqld reads it from
/// ([`server_groups`]).
pub fn server_option(text: &str, series: Option<&str>, key: &str) -> Option<String> {
    option_value(text, &server_groups(series), key)
}

/// `true` when `text` pulls in another option file (`!include`, `!includedir`). StackPort does
/// not follow those: it cannot lock a key whose real value may live in a file it never read, so
/// the save path refuses such a candidate outright.
pub fn has_include_directive(text: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with("!include"))
}
