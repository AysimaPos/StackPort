use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;

use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogChunk {
    pub text: String,
    pub next_offset: u64,
    /// Bytes read into this chunk; equal to next_offset today because every read starts at
    /// the caller's offset. Kept as its own field so a future partial read can differ.
    pub size: u64,
    pub truncated: bool,
}

/// Reads log bytes for a tail view. `offset == None`, or an offset past the file's current
/// size (a previous read whose file has since been rotated/cleared shorter), re-tails the last
/// `max_bytes` from a line boundary; otherwise everything after `offset` (capped). A missing
/// file is an empty chunk.
///
/// Uses `seek` + `Read::take(..).read_to_end(..)` rather than `metadata().len()` +
/// `read_exact`: a concurrent clear/rotate between the initial size check and the read then
/// just yields fewer bytes than requested instead of an `UnexpectedEof` error, and `size` in
/// the result reflects exactly what was read, not a possibly-already-stale stat().
pub fn read_tail(path: &Path, offset: Option<u64>, max_bytes: u64) -> AppResult<LogChunk> {
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LogChunk {
                text: String::new(),
                next_offset: 0,
                size: 0,
                truncated: false,
            });
        }
        Err(e) => {
            return Err(AppError::io(
                msg!(
                    "Log açılamadı: {}",
                    "Could not open the log: {}",
                    path.display()
                ),
                e,
            ))
        }
    };
    let size = file.seek(SeekFrom::End(0)).map_err(|e| {
        AppError::io(
            msg!(
                "Log boyutu okunamadı",
                "The size of the log could not be read"
            ),
            e,
        )
    })?;
    let (start, truncated) = match offset {
        Some(o) if o <= size => (o, false),
        _ if size > max_bytes => (size - max_bytes, true),
        _ => (0, false),
    };
    file.seek(SeekFrom::Start(start)).map_err(|e| {
        AppError::io(
            msg!(
                "Log konumlanamadı",
                "Could not move to the position in the log"
            ),
            e,
        )
    })?;
    let mut buf = Vec::new();
    file.by_ref()
        .take(max_bytes)
        .read_to_end(&mut buf)
        .map_err(|e| AppError::io(msg!("Log okunamadı", "The log could not be read"), e))?;

    // When the window doesn't start at the file's very beginning, its first byte(s) may be the
    // trailing continuation bytes (0x80-0xBF) of a character whose lead byte fell just before
    // `start` — skip at most 3 of them (the longest run a UTF-8 character can have) before
    // validating. Without this, `from_utf8` fails at byte 0, `valid_up_to()` is 0, the chunk
    // comes back empty and `next_offset` never moves past `start` — a follow poll resuming
    // there would then stay stuck forever instead of picking up whatever comes after.
    let skip = if start > 0 {
        buf.iter()
            .take(3)
            .take_while(|&&b| (b & 0xC0) == 0x80)
            .count()
    } else {
        0
    };

    // Never hand back a split UTF-8 character: keep only the longest valid prefix (after the
    // skipped continuation bytes) and let the next poll pick up any dangling bytes together
    // with whatever gets appended after them.
    let valid_len = match std::str::from_utf8(&buf[skip..]) {
        Ok(_) => buf.len() - skip,
        Err(e) => e.valid_up_to(),
    };
    buf.truncate(skip + valid_len);
    // Safe: `buf[skip..]` was just truncated to its own longest valid-UTF-8 prefix, and the
    // skipped leading bytes are excluded below — so this can never actually replace anything;
    // using `_lossy` here only to avoid an unreachable error arm.
    let mut text = String::from_utf8_lossy(&buf[skip..]).into_owned();
    if truncated {
        if let Some(nl) = text.find('\n') {
            text = text[nl + 1..].to_string();
        }
    }
    let end = start + skip as u64 + valid_len as u64;
    Ok(LogChunk {
        text,
        next_offset: end,
        size: end,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_without_offset_returns_the_end_at_a_line_boundary() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.log");
        std::fs::write(&f, "line1\nline2\nline3\n").unwrap();
        let chunk = read_tail(&f, None, 9).unwrap();
        assert!(chunk.truncated);
        assert_eq!(chunk.text, "line3\n");
        assert_eq!(chunk.next_offset, 18);
        assert_eq!(chunk.size, 18);
        let full = read_tail(&f, None, 1024).unwrap();
        assert!(!full.truncated);
        assert_eq!(full.text, "line1\nline2\nline3\n");
    }

    #[test]
    fn follow_reads_only_new_bytes_and_restarts_after_truncate() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("b.log");
        std::fs::write(&f, "a\n").unwrap();
        let first = read_tail(&f, None, 1024).unwrap();
        std::fs::write(&f, "a\nb\n").unwrap();
        let next = read_tail(&f, Some(first.next_offset), 1024).unwrap();
        assert_eq!(next.text, "b\n");
        std::fs::write(&f, "z\n").unwrap();
        let restarted = read_tail(&f, Some(next.next_offset), 1024).unwrap();
        assert_eq!(restarted.text, "z\n");
        let missing = read_tail(&tmp.path().join("none.log"), None, 1024).unwrap();
        assert_eq!(missing.size, 0);
        assert!(missing.text.is_empty());
    }

    #[test]
    fn offset_equal_to_size_is_an_empty_chunk_at_the_same_offset() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("c.log");
        std::fs::write(&f, "line1\nline2\n").unwrap();
        let chunk = read_tail(&f, Some(12), 1024).unwrap();
        assert_eq!(chunk.text, "");
        assert_eq!(chunk.next_offset, 12);
        assert_eq!(chunk.size, 12);
        assert!(!chunk.truncated);
    }

    #[test]
    fn offset_past_the_current_size_on_a_file_bigger_than_max_bytes_retails_with_truncation() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("d.log");
        // 20 bytes; an offset from a since-rotated-shorter previous read (e.g. 999) is now
        // past the end, and the current file is itself bigger than max_bytes (6).
        std::fs::write(&f, "aaaaa\nbbbbb\nccccc\nd\n").unwrap();
        let chunk = read_tail(&f, Some(999), 6).unwrap();
        assert!(chunk.truncated);
        assert_eq!(chunk.text, "d\n");
        assert_eq!(chunk.next_offset, 20);
        assert_eq!(chunk.size, 20);
    }

    #[test]
    fn a_file_without_a_trailing_newline_reads_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("e.log");
        std::fs::write(&f, "line1\nline2").unwrap();
        let chunk = read_tail(&f, None, 1024).unwrap();
        assert_eq!(chunk.text, "line1\nline2");
        assert_eq!(chunk.next_offset, 11);
        assert_eq!(chunk.size, 11);
        assert!(!chunk.truncated);
    }

    #[test]
    fn tail_never_splits_a_utf8_character_and_recovers_on_the_next_poll() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("utf8.log");
        let content = "şğüçöı";
        std::fs::write(&f, content).unwrap();
        // A window covering the whole first character plus one dangling byte of the second.
        let window = content.chars().next().unwrap().len_utf8() + 1;
        let first = read_tail(&f, Some(0), window as u64).unwrap();
        assert!(!first.text.contains('\u{FFFD}'), "{:?}", first.text);
        assert!(content.as_bytes().starts_with(first.text.as_bytes()));
        assert!(
            (first.next_offset as usize) < window || first.text.is_empty(),
            "a dangling byte must never be consumed as if it were a whole character"
        );
        let second = read_tail(&f, Some(first.next_offset), 1024).unwrap();
        assert!(!second.text.contains('\u{FFFD}'), "{:?}", second.text);
        assert_eq!(format!("{}{}", first.text, second.text), content);
    }

    // Final-touchup item 4 (the core/logtail.rs UTF-8 observation): a window whose *start* — not
    // just its end — lands on a continuation byte must not come back empty. Before the fix,
    // `from_utf8` failed at byte 0 of the read buffer, so `valid_up_to() == 0`, the chunk was
    // empty and `next_offset` never advanced past `start` — a follow poll resuming there would
    // stay empty forever.
    #[test]
    fn an_explicit_offset_landing_inside_a_utf8_character_skips_it_and_advances() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("utf8-offset.log");
        // "aaaa" (4 bytes) + "ş" (2 bytes: 0xC5 0x9F) + "tail\n" (5 bytes) = 11 bytes. Offset 5
        // lands exactly on the second (continuation) byte of "ş".
        let content = "aaaaştail\n";
        std::fs::write(&f, content).unwrap();
        let chunk = read_tail(&f, Some(5), 1024).unwrap();
        assert_eq!(chunk.text, "tail\n");
        assert_eq!(chunk.next_offset, content.len() as u64);
        assert_eq!(chunk.size, content.len() as u64);
    }

    #[test]
    fn a_computed_tail_start_landing_inside_a_utf8_character_skips_it_and_is_not_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("utf8-tail.log");
        // "aaaa" (4 bytes) + "ş" (2 bytes) + "tail" (4 bytes) = 10 bytes; max_bytes 5 makes
        // `size - max_bytes == 5` — the same continuation byte as above, but reached through
        // the `None`/re-tail path instead of an explicit offset.
        let content = "aaaaştail";
        std::fs::write(&f, content).unwrap();
        let chunk = read_tail(&f, None, 5).unwrap();
        assert!(chunk.truncated);
        assert!(
            !chunk.text.is_empty(),
            "must not come back empty: {chunk:?}"
        );
        assert_eq!(chunk.text, "tail");
        assert_eq!(chunk.next_offset, content.len() as u64);
    }
}
