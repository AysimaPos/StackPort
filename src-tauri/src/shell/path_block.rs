//! The pure-text half of the StackPort block: what it looks like, where it is in a file, and how
//! it is put in or taken out again.
//!
//! Split out of `shell/path.rs` (Plan 07) along the seam the Plan 06 review named — everything
//! above `read_or_empty`, which is where that file starts touching the disk. Nothing here changed
//! in the move, and `shell::path` re-exports every public name, so no caller is aware of it.
use std::path::Path;

use serde::Serialize;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::normalize;
use crate::core::text::{msg, Pair, Text};

pub const BEGIN: &str = "# >>> StackPort >>>";
pub const END: &str = "# <<< StackPort <<<";
const NOTE: Pair = Pair(
    "# Bu blok StackPort tarafından yönetilir; elle düzenleme.",
    "# StackPort manages this block; do not edit it by hand.",
);
/// The name used in the generic (file-less) `ConfigInvalid` message that `with_block` and
/// `without_block` return to a direct caller that has no real filename to report (fix round 1,
/// M5) — `rewrite_each` never sees this constant, because it always has a real file and builds
/// its own error with `broken_error`.
const GENERIC_FILE: Pair = Pair("dosya", "the file");

/// The `export PATH=…` line's `{root}` is written through [`crate::shell::shims::dquote_escape`]
/// (fix round 1, F1): the root reaches this function from `commands::setup::validate_root` (an
/// ordinary path today) and, more importantly, from every *existing* installation's already-saved
/// config, which `validate_root`'s tightened character rule cannot retroactively re-validate. An
/// ordinary root (no `\ " $` or backtick) escapes to itself, so the block is byte-identical to
/// before for the only root that has ever really existed on this machine
/// (`/Applications/StackPort`).
pub fn block_body(root: &Path) -> String {
    format!(
        "{BEGIN}\n{NOTE}\nexport PATH=\"{}/bin:$PATH\"\n{END}",
        crate::shell::shims::dquote_escape(root)
    )
}

/// Where our block sits, as inclusive line indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockRange {
    None,
    Found(usize, usize),
    /// The markers do not form exactly one balanced block — StackPort will not guess.
    Broken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum BlockState {
    Missing,
    Ok,
    /// Our block, but exporting a different StackPort root (an older install).
    Stale {
        root: String,
    },
    Broken,
    /// The startup file is a symlink whose target does not exist. There is nothing to read and
    /// nothing StackPort may write: [`write_target`] refuses to replace a broken link with a
    /// regular file, so an "enable" over this would fail every time it was offered. Reported as
    /// its own state rather than as `Missing` so the UI can say what is actually wrong.
    BrokenLink,
}

/// Splits `text` into segments that each keep their own line terminator (`\n`, or `\r\n` since
/// we only split on `\n`), so rebuilding a subrange of them reproduces the untouched parts of the
/// file byte for byte (fix round 1, M4) — unlike `str::lines()`, which strips every terminator
/// and cannot tell a file that ends with a newline from one that does not, nor keep a `\r`.
/// `split_inclusive('\n')` yields exactly the same number of segments, in the same order, as
/// `str::lines()` would for the same text (both split on the same `\n` boundaries and neither
/// manufactures a trailing empty entry for a final terminator), so an index from [`block_range`]
/// is equally valid against either view.
fn segments(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

pub fn block_range(text: &str) -> BlockRange {
    let mut begins = Vec::new();
    let mut ends = Vec::new();
    for (i, line) in segments(text).iter().enumerate() {
        match line.trim() {
            BEGIN => begins.push(i),
            END => ends.push(i),
            _ => {}
        }
    }
    match (begins.as_slice(), ends.as_slice()) {
        ([], []) => BlockRange::None,
        ([b], [e]) if e > b => BlockRange::Found(*b, *e),
        _ => BlockRange::Broken,
    }
}

/// Reverses [`crate::shell::shims::dquote_escape`]: that function only ever inserts a single `\`
/// immediately before one of `\ " $` or a backtick, so a left-to-right scan that drops every `\`
/// and keeps the character after it is an exact inverse — including for a root that never had
/// any of those characters, where it is a no-op.
fn dquote_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().unwrap_or('\\')),
            other => out.push(other),
        }
    }
    out
}

/// The root the block's `export PATH` line points at, unescaped back to the value it was built
/// from. Scanning with `.lines()` here (rather than [`segments`]) is safe: trimming a segment
/// that still carries its own line terminator finds the same content either way, and this
/// function only reads, never reconstructs the file.
pub fn exported_root(text: &str) -> Option<String> {
    let BlockRange::Found(start, end) = block_range(text) else {
        return None;
    };
    text.lines()
        .skip(start)
        .take(end - start + 1)
        .find_map(|line| {
            let rest = line.trim().strip_prefix("export PATH=\"")?;
            let escaped = rest.strip_suffix("/bin:$PATH\"")?;
            Some(dquote_unescape(escaped))
        })
}

pub fn state_of(text: &str, root: &Path) -> BlockState {
    match block_range(text) {
        BlockRange::None => BlockState::Missing,
        BlockRange::Broken => BlockState::Broken,
        BlockRange::Found(..) => match exported_root(text) {
            Some(found) if normalize(Path::new(&found)) == normalize(root) => BlockState::Ok,
            Some(found) => BlockState::Stale { root: found },
            // Our markers, but no export line we recognise: someone edited the inside of the
            // block. Treated as broken so it is reported rather than silently overwritten.
            None => BlockState::Broken,
        },
    }
}

pub(super) fn broken_error_named(name: impl Into<Text>) -> AppError {
    let name = name.into();
    AppError::new(
        ErrorKind::ConfigInvalid,
        msg!(
            "{name} içindeki StackPort bloğu bozuk",
            "The StackPort block in {name} is damaged"
        ),
    )
    .hint(msg!(
        "Dosyadaki '{BEGIN}' ve '{END}' satırlarını elle düzelt; StackPort anlamadığı bir dosyayı \
         değiştirmez",
        "Fix the '{BEGIN}' and '{END}' lines in the file by hand; StackPort does not change a \
         file it does not understand"
    ))
}

/// The actual rewrite for `enable`, computed without knowing (or fabricating) a filename: `None`
/// when the markers do not form exactly one balanced block. Fix round 1, M5: this used to live
/// directly inside the public `with_block` (returning `Err(broken_error(Path::new("dosya")))`),
/// and `rewrite_each` then discarded whatever it got back with `.map_err(|_| broken_error(&file))`
/// — lossless only because "broken" was the only error `with_block` could ever produce. Splitting
/// the *decision* (this function, `Option`-returning, no error value to mislabel) from the two
/// places that turn it into a real `AppError` (the public wrapper below, and `rewrite_each`,
/// which has the real file name) removes that silent-relabelling trap without changing either
/// caller's observable behaviour.
pub(super) fn rewrite_block(text: &str, root: &Path) -> Option<String> {
    let block = block_body(root);
    match block_range(text) {
        BlockRange::Broken => None,
        BlockRange::None => Some(append_block(text, &block)),
        BlockRange::Found(start, end) => Some(replace_block(text, start, end, &block)),
    }
}

/// Appends `block` after everything in `text`: a non-empty file gains exactly one blank
/// separator line above the block regardless of how many blank lines it already ended with
/// (fix round 1, M4) — nothing already in `text` is trimmed or rewritten, only added to, which is
/// what lets [`remove_block`] undo exactly this and nothing more. A file with no trailing newline
/// gains exactly one before the separator, documented and one-way: undoing it restores the
/// separator and the block, not the missing final newline.
///
/// The separator and the block are written with `\n`, so a startup file that uses CRLF ends up
/// with an LF-terminated block at the bottom and CRLF everywhere it already had it. That is
/// deliberate (Plan 07): a `.zshrc` with CRLF line endings is not a file zsh reads happily to
/// begin with, and rewriting the user's own line endings for them would be the larger surprise —
/// while keeping them byte for byte is what makes `enable` + `disable` an exact round trip.
fn append_block(text: &str, block: &str) -> String {
    if text.is_empty() {
        return format!("{block}\n");
    }
    let mut out = String::with_capacity(text.len() + block.len() + 2);
    out.push_str(text);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    out.push_str(block);
    out.push('\n');
    out
}

/// Replaces the segments `start..=end` with `block`; every other segment keeps its exact bytes,
/// terminator included (fix round 1, M4).
fn replace_block(text: &str, start: usize, end: usize, block: &str) -> String {
    let seg = segments(text);
    let mut out = String::with_capacity(text.len() + block.len());
    for s in &seg[..start] {
        out.push_str(s);
    }
    out.push_str(block);
    out.push('\n');
    for s in &seg[end + 1..] {
        out.push_str(s);
    }
    out
}

/// The actual rewrite for `disable` — the `remove_block` counterpart of [`rewrite_block`]; see
/// its doc comment for why this returns `Option` rather than a fabricated `AppError`.
pub(super) fn remove_block(text: &str) -> Option<String> {
    match block_range(text) {
        BlockRange::Broken => None,
        BlockRange::None => Some(text.to_string()),
        BlockRange::Found(start, end) => {
            let seg = segments(text);
            // The one blank separator line `append_block` inserts above the block is removed
            // with it, so an enable/disable cycle cannot grow the file (fix round 1, M4: this is
            // now an exact inverse of `append_block`, not an approximation that also happens to
            // eat every other trailing blank line).
            let cut_from = if start > 0 && seg[start - 1] == "\n" {
                start - 1
            } else {
                start
            };
            let mut out = String::new();
            for s in seg[..cut_from].iter().chain(seg[end + 1..].iter()) {
                out.push_str(s);
            }
            Some(out)
        }
    }
}

/// Inserts or replaces the block. Everything outside it is kept; the file ends with one newline.
/// A direct call (no real file behind it) gets the generic `"dosya"` name in the error; the
/// per-file wrapper `rewrite_each` uses is [`rewrite_block`] itself, not this function.
pub fn with_block(text: &str, root: &Path) -> AppResult<String> {
    rewrite_block(text, root).ok_or_else(|| broken_error_named(GENERIC_FILE))
}

/// Removes exactly the block, plus the one blank separator line [`append_block`] inserts above it
/// when it appends — so enable/disable cycles cannot grow the file.
pub fn without_block(text: &str) -> AppResult<String> {
    remove_block(text).ok_or_else(|| broken_error_named(GENERIC_FILE))
}
