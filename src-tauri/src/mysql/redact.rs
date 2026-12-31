//! Strips a MySQL root password out of `AppError` text before it reaches the UI.
//!
//! A failing `mysql`/`mysqld` invocation can echo the failing statement back on stderr or into
//! `--log-error` (`near '...'`), and for the five-statement password batch
//! (`mysql::admin::change_password_sql`) that statement carries the new password — both in its
//! literal form and in its `escape_sql_literal`d form, which is what actually appears inside the
//! SQL text itself (e.g. a `'` in the password becomes `\'`). `run_sql` puts that text into
//! `AppError.details`, which the UI shows, so both forms must be redacted before the error
//! leaves `mysql::admin::change_root_password` or `mysql::reset::reset_root_password`.
use crate::core::errors::AppError;
use crate::core::text::Text;
use crate::mysql::admin::escape_sql_literal;

const REDACTED: &str = "***";

/// Below this length a substring replacement does more harm than good — `root` or `1234` would
/// blank unrelated text (`mysqlroot`, `port 1234`). A password shorter than this is not
/// redacted from free text at all, because it cannot leak through argv: every client call goes
/// through `--defaults-file` (`admin.rs`'s `run_sql_with`/`ping_with`), so a password never
/// reaches a command line and there is no argument position to redact either. That is also why
/// there is no second, positional function here — do not add one back.
pub const MIN_REDACT_LEN: usize = 6;

/// Replaces every occurrence of `password` and of its SQL-escaped form in `err`'s `message`,
/// `hint` and `details` with `***`. A no-op when `password` is empty — nothing meaningful to
/// redact, and an empty needle would otherwise match (and mangle) everywhere — and a no-op
/// below [`MIN_REDACT_LEN`], for the reason written there.
pub(crate) fn redact_password(err: AppError, password: &str) -> AppError {
    if password.len() < MIN_REDACT_LEN {
        return err;
    }
    let redact = |text: Text| text.map(|t| redact_text(t.to_string(), password));
    AppError {
        message: redact(err.message),
        hint: err.hint.map(redact),
        details: err.details.map(redact),
        ..err
    }
}

/// The same two substitutions on plain text, for the files StackPort owns and points the user
/// at — `logs/mysql/reset.log`, where a failing `--init-file` statement is echoed verbatim.
/// Same [`MIN_REDACT_LEN`] rule, for the same reason.
pub(crate) fn redact_text(text: String, password: &str) -> String {
    if password.len() < MIN_REDACT_LEN {
        return text;
    }
    let escaped = escape_sql_literal(password);
    let text = if escaped != password {
        text.replace(&escaped, REDACTED)
    } else {
        text
    };
    text.replace(password, REDACTED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::errors::ErrorKind;

    #[test]
    fn redacts_both_the_plain_and_escaped_forms_from_message_and_details() {
        let err = AppError::new(ErrorKind::ProcessFailed, "near 'sec\\'ret'")
            .details("full dump: ...sec\\'ret... and a stray sec'ret too");
        let out = redact_password(err, "sec'ret");
        assert!(!out.message.contains("sec\\'ret"), "{}", out.message);
        let details = out.details.unwrap();
        assert!(!details.contains("sec\\'ret"), "{details}");
        assert!(!details.contains("sec'ret"), "{details}");
        assert!(details.contains("***"));
    }

    #[test]
    fn a_password_without_special_characters_is_still_redacted() {
        let err = AppError::new(ErrorKind::ProcessFailed, "x").details("password was plainpw");
        let out = redact_password(err, "plainpw");
        assert_eq!(out.details.as_deref(), Some("password was ***"));
    }

    #[test]
    fn empty_password_is_a_no_op() {
        let err = AppError::new(ErrorKind::ProcessFailed, "x").details("y");
        let out = redact_password(err, "");
        assert_eq!(out.message, "x");
        assert_eq!(out.details.as_deref(), Some("y"));
    }

    // Item 9: below `MIN_REDACT_LEN` a substring replacement does more harm than good — it
    // would blank text that has nothing to do with the password.
    #[test]
    fn a_short_password_redacts_nothing() {
        let err = AppError::new(ErrorKind::PortInUse, "port 1234 is busy")
            .details("mysqlroot could not bind 1234")
            .hint("1234 portunu boşalt");
        let out = redact_password(err, "1234");
        assert_eq!(out.message, "port 1234 is busy");
        assert_eq!(
            out.details.as_deref(),
            Some("mysqlroot could not bind 1234")
        );
        assert_eq!(out.hint.as_deref(), Some("1234 portunu boşalt"));
        // `root` would otherwise eat the `root` inside `mysqlroot`.
        let err = AppError::new(ErrorKind::ProcessFailed, "mysqlroot failed");
        assert_eq!(redact_password(err, "root").message, "mysqlroot failed");
        assert_eq!(MIN_REDACT_LEN, 6);
    }

    #[test]
    fn a_long_password_is_removed_from_the_message_the_hint_and_the_details() {
        let err = AppError::new(ErrorKind::ProcessFailed, "near 'topsecret'")
            .details("batch: IDENTIFIED BY 'topsecret'")
            .hint("topsecret şifresini kontrol et");
        let out = redact_password(err, "topsecret");
        assert!(!out.message.contains("topsecret"), "{}", out.message);
        assert!(!out.details.clone().unwrap().contains("topsecret"));
        assert!(
            !out.hint.clone().unwrap().contains("topsecret"),
            "{:?}",
            out.hint
        );
        assert!(out.hint.unwrap().contains("***"));
    }
}
