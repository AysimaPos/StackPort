//! Runs the real PHP binaries against candidate files (spec §4.7 "doğrula").
use std::path::Path;
use std::process::{Command, Output};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;
use crate::process::cmd::SYSTEM_PATH;

const INI_PROBLEMS: [&str; 5] = [
    "syntax error",
    "Warning:",
    "PHP Warning",
    "Fatal error",
    "PHP Fatal",
];

fn text_of(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .trim()
    .to_string()
}

/// `php -n -c <ini> -r 'exit(0);'`. PHP keeps running after a broken ini and only prints a
/// startup warning, so the output is scanned as well as the exit code.
pub fn php_ini_check(php: &Path, ini: &Path) -> AppResult<String> {
    let out = Command::new(php)
        .arg("-n")
        .arg("-c")
        .arg(ini)
        .arg("-d")
        .arg("display_startup_errors=1")
        .arg("-d")
        .arg("display_errors=1")
        .arg("-d")
        .arg("log_errors=0")
        .arg("-r")
        .arg("exit(0);")
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .output()
        .map_err(|e| AppError::io(msg!("php çalıştırılamadı", "php could not be run"), e))?;
    let text = text_of(&out);
    let problem = !out.status.success() || INI_PROBLEMS.iter().any(|m| text.contains(m));
    if problem {
        Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!("php.ini geçersiz", "php.ini is not valid"),
        )
        .details(text)
        .hint(msg!(
            "Hatalı satır çıktıda görünür; değeri düzeltip tekrar kaydet",
            "The output shows the faulty line; fix the value and save again"
        )))
    } else {
        Ok(text)
    }
}

/// `php-fpm -t -y <conf> -c <ini> -p <root>`; php-fpm reports problems as `ERROR:` lines.
pub fn php_fpm_check(php_fpm: &Path, conf: &Path, ini: &Path, root: &Path) -> AppResult<String> {
    let out = Command::new(php_fpm)
        .arg("-t")
        .arg("-y")
        .arg(conf)
        .arg("-c")
        .arg(ini)
        .arg("-p")
        .arg(root)
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .output()
        .map_err(|e| {
            AppError::io(
                msg!("php-fpm çalıştırılamadı", "php-fpm could not be run"),
                e,
            )
        })?;
    let text = text_of(&out);
    if !out.status.success() || text.contains("ERROR:") {
        Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!("php-fpm.conf geçersiz", "php-fpm.conf is not valid"),
        )
        .details(text)
        .hint(msg!(
            "pm.* değerlerini kontrol et; ayrıntı çıktıda",
            "Check the pm.* values; the output has the details"
        )))
    } else {
        Ok(text)
    }
}

/// `php -n -m`: the "[PHP Modules]" block, sorted case-insensitively.
pub fn php_modules(php: &Path) -> AppResult<Vec<String>> {
    let out = Command::new(php)
        .arg("-n")
        .arg("-m")
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .output()
        .map_err(|e| AppError::io(msg!("php -m çalıştırılamadı", "php -m could not be run"), e))?;
    if !out.status.success() {
        return Err(AppError::new(
            ErrorKind::ProcessFailed,
            msg!("php -m başarısız oldu", "php -m failed"),
        )
        .details(text_of(&out)));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut modules: Vec<String> = text
        .lines()
        .skip_while(|l| l.trim() != "[PHP Modules]")
        .skip(1)
        .take_while(|l| !l.trim().is_empty() && !l.trim().starts_with('['))
        .map(|l| l.trim().to_string())
        .collect();
    modules.sort_by_key(|m| m.to_lowercase());
    Ok(modules)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        crate::core::fsx::set_mode(&p, 0o755).unwrap();
        p
    }

    #[test]
    fn php_ini_check_treats_startup_warnings_as_invalid_even_with_exit_zero() {
        let tmp = tempfile::tempdir().unwrap();
        // Mirrors real PHP: a broken ini prints a warning but still exits 0.
        let php = script(tmp.path(), "php", "ini=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-c\" ]; then ini=\"$2\"; fi; shift; done\nif grep -q BROKEN \"$ini\"; then echo \"PHP:  syntax error, unexpected end of file in $ini on line 2\" >&2; fi\nexit 0\n");
        let good = tmp.path().join("good.ini");
        std::fs::write(&good, "memory_limit = 512M\n").unwrap();
        assert_eq!(php_ini_check(&php, &good).unwrap(), "");
        let bad = tmp.path().join("bad.ini");
        std::fs::write(&bad, "BROKEN\n").unwrap();
        let err = php_ini_check(&php, &bad).unwrap_err();
        assert_eq!(err.kind, ErrorKind::ConfigInvalid);
        assert!(err.details.unwrap().contains("syntax error"));
    }

    #[test]
    fn php_fpm_check_fails_on_error_lines_or_exit_code() {
        let tmp = tempfile::tempdir().unwrap();
        let fpm = script(tmp.path(), "php-fpm", "conf=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-y\" ]; then conf=\"$2\"; fi; shift; done\nif grep -q 4242 \"$conf\"; then echo \"[17-Sep-2026 09:00:00] ERROR: [pool www] pm.max_requests must be a positive value\" >&2; exit 78; fi\necho \"[17-Sep-2026 09:00:00] NOTICE: configuration file $conf test is successful\" >&2\n");
        let ok = tmp.path().join("ok.conf");
        std::fs::write(&ok, "[www]\npm.max_requests = 500\n").unwrap();
        let out = php_fpm_check(&fpm, &ok, Path::new("/x/php.ini"), tmp.path()).unwrap();
        assert!(out.contains("test is successful"));
        let bad = tmp.path().join("bad.conf");
        std::fs::write(&bad, "[www]\npm.max_requests = 4242\n").unwrap();
        let err = php_fpm_check(&fpm, &bad, Path::new("/x/php.ini"), tmp.path()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::ConfigInvalid);
        assert!(err.details.unwrap().contains("ERROR:"));
    }

    #[test]
    fn php_modules_parses_the_php_modules_section_sorted() {
        let tmp = tempfile::tempdir().unwrap();
        let php = script(tmp.path(), "php", "printf '[PHP Modules]\\nzip\\nCore\\nmbstring\\n\\n[Zend Modules]\\nZend OPcache\\n'\n");
        assert_eq!(php_modules(&php).unwrap(), vec!["Core", "mbstring", "zip"]);
    }
}
