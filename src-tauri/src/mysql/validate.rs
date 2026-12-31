//! `mysqld --validate-config` on a candidate my.cnf, plus the one rule every `<series>` string
//! has to obey before it can be used as a path component. The spike showed `--validate-config`
//! only rejects syntax and group errors (exit 1 + `[ERROR]`), so the exit code and the output
//! are both checked.
use std::path::Path;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;
use crate::mysql::admin::{client_error, CLIENT_TIMEOUT};
use crate::process::cmd::CommandRunner;
#[cfg(test)]
use crate::process::cmd::SystemRunner;

/// A MySQL series is used as a path component (`services/mysql/<series>`); refuse anything
/// that is not `^[0-9]+\.[0-9]+$`.
///
/// It reaches the model layer from `config.mysql.active_version` — a JSON file the user can
/// edit by hand — and from every command that carries a series around, so `..`, `/` or a
/// trailing newline must never survive long enough to build a path out of.
pub fn validate_series(series: &str) -> AppResult<()> {
    let mut parts = series.split('.');
    let digits = |part: Option<&str>| {
        part.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    if digits(parts.next()) && digits(parts.next()) && parts.next().is_none() {
        return Ok(());
    }
    Err(AppError::invalid(msg!(
        "Geçersiz MySQL sürümü: {series}",
        "Invalid MySQL version: {series}"
    ))
    .hint(msg!(
        "Sürüm 8.4 ya da 9.1 biçiminde olmalı",
        "The version must look like 8.4 or 9.1"
    )))
}

/// `runner` is the seam the tests drive: every `mysqld`/`mysql` call this crate makes is
/// bounded by [`CLIENT_TIMEOUT`], so a server that stops answering cannot hang a command.
pub fn validate_config(runner: &dyn CommandRunner, mysqld: &Path, cnf: &Path) -> AppResult<String> {
    let out = runner
        .run(
            &mysqld.display().to_string(),
            &[
                format!("--defaults-file={}", cnf.display()),
                "--validate-config".to_string(),
            ],
            None,
            CLIENT_TIMEOUT,
        )
        .map_err(client_error)?;
    let text = format!("{}{}", out.stdout, out.stderr).trim().to_string();
    if !out.success() || text.contains("[ERROR]") {
        Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!("my.cnf geçersiz", "my.cnf is not valid"),
        )
        .details(text)
        .hint(msg!(
            "Hatalı satır çıktıda görünür; düzeltip tekrar kaydet",
            "The output shows the faulty line; fix it and save again"
        )))
    } else {
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fake_mysqld(dir: &Path) -> PathBuf {
        // Mirrors the real binary: syntax errors → exit 1 with [ERROR] lines; the flag
        // "WARNONLY" → exit 0 with a warning; anything else → exit 0 silently.
        let p = dir.join("mysqld");
        std::fs::write(&p, "#!/bin/sh\ncnf=\"\"\nfor a in \"$@\"; do case \"$a\" in --defaults-file=*) cnf=\"${a#--defaults-file=}\";; esac; done\nif grep -q BROKEN \"$cnf\"; then echo \"mysqld: [ERROR] Wrong group definition in config file $cnf at line 3.\" >&2; echo 'mysqld: [ERROR] Fatal error in defaults handling. Program aborted!' >&2; exit 1; fi\nif grep -q SOFTERR \"$cnf\"; then echo \"2026-09-17T08:00:00Z 0 [ERROR] [MY-000067] [Server] unknown variable 'nope=1'.\" >&2; exit 0; fi\nif grep -q WARNONLY \"$cnf\"; then echo \"2026-09-17T08:00:00Z 0 [Warning] [MY-011068] [Server] The syntax 'x' is deprecated.\" >&2; fi\nexit 0\n").unwrap();
        crate::core::fsx::set_mode(&p, 0o755).unwrap();
        p
    }

    #[test]
    fn exit_code_or_error_lines_make_a_config_invalid() {
        let tmp = tempfile::tempdir().unwrap();
        let mysqld = fake_mysqld(tmp.path());
        let good = tmp.path().join("good.cnf");
        std::fs::write(&good, "[mysqld]\nport=3306\n").unwrap();
        assert_eq!(validate_config(&SystemRunner, &mysqld, &good).unwrap(), "");
        let warn = tmp.path().join("warn.cnf");
        std::fs::write(&warn, "[mysqld]\nWARNONLY\n").unwrap();
        assert!(validate_config(&SystemRunner, &mysqld, &warn)
            .unwrap()
            .contains("[Warning]"));
        for (name, body) in [
            ("broken.cnf", "[mysqld\nBROKEN\n"),
            ("soft.cnf", "[mysqld]\nSOFTERR\n"),
        ] {
            let p = tmp.path().join(name);
            std::fs::write(&p, body).unwrap();
            let err = validate_config(&SystemRunner, &mysqld, &p).unwrap_err();
            assert_eq!(err.kind, ErrorKind::ConfigInvalid, "{name}");
            assert!(err.details.unwrap().contains("[ERROR]"));
            assert_eq!(err.message, "my.cnf geçersiz");
        }
    }

    // Item 4: `series` is used as a path component (`services/mysql/<series>`,
    // `config/mysql/<series>`), so anything that is not a plain `<major>.<minor>` is refused
    // before it can build a path.
    #[test]
    fn a_series_with_a_slash_a_dot_dot_or_a_space_is_refused() {
        for bad in [
            "../8.4",
            "8.4/../../etc",
            "8.4/",
            "/8.4",
            "8 4",
            "",
            "8",
            "8.4.11",
            "8.x",
            "8.4\n",
        ] {
            let err = validate_series(bad).unwrap_err();
            assert_eq!(err.kind, ErrorKind::InvalidInput, "series {bad:?}");
            assert_eq!(err.message, format!("Geçersiz MySQL sürümü: {bad}"));
        }
    }

    #[test]
    fn eight_four_and_nine_one_are_accepted() {
        for good in ["8.4", "9.1", "10.11", "0.0"] {
            validate_series(good).unwrap_or_else(|e| panic!("series {good}: {e:?}"));
        }
    }
}
