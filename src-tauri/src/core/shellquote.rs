//! One home for the single-quote idiom three modules each carried a byte-identical private copy
//! of (`shell::shims`, `sites::fixspecs`, `doctor::facts::leftovers`), each with a comment
//! saying it could not import the others.
//!
//! What it is for: a value spliced, **unquoted**, into a shell word — either a template whose
//! interpolation does not already sit inside `"…"` (`composer.sh.j2`) or a command line
//! StackPort only ever *shows* the user to paste (`sudo chown …`, `rm -rf …`, `brew services
//! stop …`). The double-quoted case is a different escape and lives in
//! [`crate::shell::shims::dquote_escape`].
use std::path::Path;

/// Renders `text` as a single shell word that is always safe to splice unquoted: bare when
/// every character is already shell-safe (so the line a user reads stays readable), otherwise
/// wrapped in single quotes with embedded single quotes escaped (`'…'\''…'`).
pub(crate) fn shell_quote_str(text: &str) -> String {
    if text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
    {
        return text.to_string();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// [`shell_quote_str`] for a path — the form all three original copies had. A bare space would
/// turn `rm -rf /Users/John Doe/Library/FlyEnv` into a recursive delete of `/Users/John`.
pub(crate) fn shell_quote(path: &Path) -> String {
    shell_quote_str(&path.display().to_string())
}

#[cfg(test)]
#[path = "shellquote_tests.rs"]
mod tests;
