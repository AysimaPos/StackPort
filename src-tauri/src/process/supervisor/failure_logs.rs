//! Failure details for a supervised daemon: the tail of what its logs gained since the
//! supervisor took it on.
use std::path::PathBuf;

use crate::core::logtail::read_tail;
use crate::core::text::{Pair, Text};

/// How many lines of a log end up in a failure's details.
const LOG_TAIL_LINES: usize = 30;
/// The most a failure's details read from one log — far more than `LOG_TAIL_LINES` lines of any
/// daemon's output, and a bound on the work however much the log grew.
const MAX_READ_BYTES: u64 = 64 * 1024;

/// Appended when the daemon's own diagnostics log **and** its stdout/stderr both gained something
/// during this attempt: the details show the diagnostics tail, and this says where the rest is.
const STDOUT_ALSO: Pair = Pair(
    "(stdout çıktısı da var — Loglar ekranından bakabilirsin)",
    " (there is stdout output too: see the Logs page)",
);

/// The last [`LOG_TAIL_LINES`] lines of `text`.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(LOG_TAIL_LINES)..].join("\n")
}

/// A log file and its length at the moment the supervisor took a daemon on (just before
/// spawning it, or on adoption): what the file gains after that belongs to this daemon.
#[derive(Debug)]
struct LogMark {
    path: PathBuf,
    offset: u64,
}

impl LogMark {
    /// Marks `path` at its current length (0 when it does not exist yet).
    fn now(path: PathBuf) -> Self {
        let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, offset }
    }

    /// The text written after the mark — only its last `MAX_READ_BYTES`, from a line boundary,
    /// when more was written. A file now shorter than the mark (cleared since) is all new. A
    /// read error reads as nothing: failure details are a courtesy on top of an error that is
    /// reported either way.
    fn text_since(&self) -> String {
        let size = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        let offset = (size.saturating_sub(self.offset) <= MAX_READ_BYTES).then_some(self.offset);
        read_tail(&self.path, offset, MAX_READ_BYTES)
            .map(|chunk| chunk.text)
            .unwrap_or_default()
    }
}

/// The logs a daemon's failure reason can land in, each marked when the supervisor took the
/// daemon on — so an older failure recorded in the same files is never shown as this one's.
#[derive(Debug)]
pub(super) struct FailureLogs {
    diagnostics: Option<LogMark>,
    output: LogMark,
}

impl FailureLogs {
    /// Marks the daemon's redirected stdout/stderr log and, when its runtime names one
    /// (`Runtime::diagnostics_log`), the file it writes its own diagnostics to.
    pub(super) fn mark(output: PathBuf, diagnostics: Option<PathBuf>) -> Self {
        Self {
            diagnostics: diagnostics.map(LogMark::now),
            output: LogMark::now(output),
        }
    }

    /// The last [`LOG_TAIL_LINES`] lines the diagnostics log gained since its mark or, when there
    /// is no diagnostics log or it gained nothing but whitespace, the ones the output log gained.
    ///
    /// When **both** grew, the diagnostics tail is the answer — that is what a daemon keeps its
    /// own log for — and one line says the other is there too. They are never concatenated: a
    /// mysqld `log-error` can fill these details on its own, and a stdout the user cannot see
    /// mentioned is a reason they never look at the Logs page.
    pub(super) fn details(&self) -> Text {
        let diagnostics = self
            .diagnostics
            .as_ref()
            .map(LogMark::text_since)
            .filter(|text| !text.trim().is_empty());
        let Some(diagnostics) = diagnostics else {
            return tail(&self.output.text_since()).into();
        };
        match self.output.text_since().trim().is_empty() {
            true => tail(&diagnostics).into(),
            false => Text::both(|| format!("{}\n{STDOUT_ALSO}", tail(&diagnostics))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    fn append(path: &Path, text: &str) {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    /// A daemon can die before it gets to write its diagnostics log (a missing dylib, say): the
    /// reason is then in its stdout/stderr, and a diagnostics log that gained nothing — or
    /// nothing but a blank line — must not hide it.
    #[test]
    fn falls_back_to_the_output_log_when_the_diagnostics_log_gained_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (diag, out) = (tmp.path().join("diag.log"), tmp.path().join("out.log"));
        std::fs::write(&diag, "old failure line\n").unwrap();
        std::fs::write(&out, "old output line\n").unwrap();
        let logs = FailureLogs::mark(out.clone(), Some(diag.clone()));
        append(&diag, "\n");
        append(&out, "dyld: Library not loaded\n");
        assert_eq!(logs.details(), "dyld: Library not loaded");
    }

    /// More than the read cap written since the mark: the details are still the burst's last
    /// lines, whole — not the lines at the start of the burst, nor a line cut in half.
    #[test]
    fn a_burst_bigger_than_the_read_cap_yields_its_last_whole_lines() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out.log");
        std::fs::write(&out, "old output line\n").unwrap();
        let logs = FailureLogs::mark(out.clone(), None);
        // 4000 lines of 40 bytes each: 160 000 bytes, well past the 64 KiB cap.
        let line = |n: u32| format!("{n:04} {}", "x".repeat(34));
        let burst: String = (1..=4000).map(|n| format!("{}\n", line(n))).collect();
        append(&out, &burst);
        let expected: Vec<String> = (3971..=4000).map(line).collect();
        assert_eq!(logs.details(), expected.join("\n"));
    }

    /// Both logs gained something: the reason is in the diagnostics one (that is what a daemon
    /// keeps it for), and the details say out loud that there is more in the other rather than
    /// dropping it without a word.
    #[test]
    fn both_grown_shows_the_diagnostics_tail_and_mentions_stdout() {
        let tmp = tempfile::tempdir().unwrap();
        let (diag, out) = (tmp.path().join("diag.log"), tmp.path().join("out.log"));
        std::fs::write(&diag, "old failure line\n").unwrap();
        std::fs::write(&out, "old output line\n").unwrap();
        let logs = FailureLogs::mark(out.clone(), Some(diag.clone()));
        append(&diag, "[ERROR] Can't start server: Bind on TCP/IP port\n");
        append(&out, "mysqld: something on stdout too\n");

        let details = logs.details();

        assert!(
            details.starts_with("[ERROR] Can't start server"),
            "{details}"
        );
        assert!(details.ends_with(&STDOUT_ALSO.to_string()), "{details}");
        assert!(!details.contains("old failure line"), "{details}");
        assert!(!details.contains("old output line"), "{details}");
        assert!(
            !details.contains("something on stdout too"),
            "the two logs are never concatenated: {details}"
        );
    }

    /// The Logs page can clear a log between the spawn and the failure; everything the file
    /// holds afterwards is newer than the mark.
    #[test]
    fn a_log_cleared_after_the_mark_is_read_from_its_start() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("out.log");
        std::fs::write(&out, "a long history of earlier runs\n".repeat(10)).unwrap();
        let logs = FailureLogs::mark(out.clone(), None);
        std::fs::write(&out, "fresh reason\n").unwrap();
        assert_eq!(logs.details(), "fresh reason");
    }
}
