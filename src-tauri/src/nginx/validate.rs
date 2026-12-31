use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::text::{msg, Pair, Text};
use crate::process::cmd::SYSTEM_PATH;

/// Arguments that make nginx use the StackPort root as its prefix.
pub fn nginx_args(paths: &Paths) -> Vec<String> {
    vec![
        "-p".into(),
        format!("{}/", paths.root().display()),
        "-c".into(),
        "config/nginx/nginx.conf".into(),
        "-e".into(),
        "logs/nginx/error.log".into(),
    ]
}

/// A fresh, uniquely named scratch directory under `tmp/nginx/validate/`, so two overlapping
/// validations (Test and Save clicked quickly, two commands in flight, a settings check racing a
/// site save) never write into the same candidate file. The caller owns the directory and removes
/// the whole thing once it is done with it. One spelling for every validation in this module.
pub(crate) fn validate_dir(paths: &Paths) -> AppResult<PathBuf> {
    let dir = paths
        .nginx_tmp_dir()
        .join("validate")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| {
        AppError::io(
            msg!(
                "Doğrulama klasörü oluşturulamadı",
                "The folder for the validation could not be created"
            ),
            e,
        )
    })?;
    Ok(dir)
}

/// `nginx -t` against the generated configuration. Returns nginx's output on success.
pub fn nginx_test(paths: &Paths, bin: &Path) -> AppResult<String> {
    nginx_test_conf(paths, bin, Path::new("config/nginx/nginx.conf"))
}

/// `nginx -t` against `conf` (absolute, or relative to the root prefix) — the generated file or
/// a candidate rendered into a temp dir while an edit is validated.
pub fn nginx_test_conf(paths: &Paths, bin: &Path, conf: &Path) -> AppResult<String> {
    let out = Command::new(bin)
        .arg("-p")
        .arg(format!("{}/", paths.root().display()))
        .arg("-c")
        .arg(conf)
        .arg("-e")
        .arg("logs/nginx/error.log")
        .arg("-t")
        .env_clear()
        .env("PATH", SYSTEM_PATH)
        .output()
        .map_err(|e| {
            AppError::io(
                msg!("nginx -t çalıştırılamadı", "nginx -t could not be run"),
                e,
            )
        })?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(text.trim().to_string())
    } else {
        let hint = duplicate_hint(paths, &text).unwrap_or_else(|| GENERIC_HINT.into());
        Err(AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                "Nginx yapılandırması geçersiz",
                "The Nginx configuration is not valid"
            ),
        )
        .details(text.trim().to_string())
        .hint(hint))
    }
}

/// The directives the nginx.conf form writes into the generated file. They are the ones — and
/// the only ones — whose duplicate has a one-click cure, so they are the only ones the hint may
/// send the user to the form for. Kept in step with `core::config::NginxSettings` by
/// `nginx::conf`'s `nginx.conf` template, which emits exactly these four.
const FORM_MANAGED: [&str; 4] = [
    "worker_processes",
    "client_max_body_size",
    "gzip",
    "keepalive_timeout",
];

const GENERIC_HINT: Pair = Pair(
    "Hatalı satır çıktıda görünür; custom/http.conf ya da site dosyalarını kontrol et",
    "The output shows the faulty line; check custom/http.conf or the site files",
);

/// The hint for nginx's `"<directive>" directive is duplicate` complaint, or `None` when the
/// output holds no such line. Three answers, because there are three situations and they need
/// different things from the user:
///
/// - a directive the **form owns** — the one with a one-click cure, so the sentence sends them
///   back to the form;
/// - a directive that really **is** in the generated `nginx.conf` — they cannot win that fight,
///   so say where the other copy lives;
/// - a directive that is nowhere in the generated file: it is simply written twice in their own
///   file. The second sentence would be a claim they can check and find false (fix round 1, M4),
///   so it is not made.
///
/// Every answer carries the offending line, which names the real file and line number, so the
/// user never has to go hunting in the details pane.
fn duplicate_hint(paths: &Paths, text: &str) -> Option<Text> {
    let line = text.lines().find(|l| l.contains("is duplicate"))?.trim();
    let directive = line.split('"').nth(1).unwrap_or_default();
    if FORM_MANAGED.contains(&directive) {
        return Some(msg!(
            "Bu yönerge nginx.conf formunda yönetiliyor; custom/http.conf yerine formu kullan. \
             Hatalı satır: {line}",
            "The nginx.conf form manages this directive; use the form instead of \
             custom/http.conf. Faulty line: {line}"
        ));
    }
    Some(match in_generated_conf(paths, directive) {
        true => msg!(
            "Bu direktif üretilen nginx.conf'ta da var; ikisi birden yazılırsa nginx dosyayı \
             reddeder. Hatalı satır: {line}",
            "The generated nginx.conf has this directive too; nginx refuses the file when both \
             are there. Faulty line: {line}"
        ),
        false => {
            msg!(
                "Bu yönerge custom/http.conf içinde iki kez geçiyor. Hatalı satır: {line}",
                "This directive is in custom/http.conf twice. Faulty line: {line}"
            )
        }
    })
}

/// Whether the generated `nginx.conf` carries an active `<directive>` of its own. A file that is
/// not there yet, or cannot be read, answers `false`: the hint then makes the weaker claim, which
/// is the one that cannot be wrong.
fn in_generated_conf(paths: &Paths, directive: &str) -> bool {
    if directive.is_empty() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(paths.nginx_config_dir().join("nginx.conf")) else {
        return false;
    };
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        !trimmed.starts_with('#')
            && trimmed
                .strip_prefix(directive)
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_whitespace() || c == ';'))
    })
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
