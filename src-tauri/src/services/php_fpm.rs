use std::path::PathBuf;
use std::process::Command;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::kvfile;
use crate::core::state::RuntimeCtx;
use crate::core::text::msg;
use crate::process::child::SpawnSpec;
use crate::process::cmd::SYSTEM_PATH;
use crate::process::health::HealthCheck;
use crate::process::signals::Signal;
use crate::services::runtime::Runtime;

pub struct PhpFpmRuntime {
    pub series: String,
    pub version: String,
    pub path: PathBuf,
}

impl PhpFpmRuntime {
    fn conf(&self, ctx: &RuntimeCtx) -> PathBuf {
        ctx.paths.php_config_dir(&self.series).join("php-fpm.conf")
    }
    fn ini(&self, ctx: &RuntimeCtx) -> PathBuf {
        ctx.paths.php_config_dir(&self.series).join("php.ini")
    }
    fn scan_dir(&self, ctx: &RuntimeCtx) -> PathBuf {
        ctx.paths.php_config_dir(&self.series).join("conf.d")
    }
    fn binary(&self) -> PathBuf {
        self.path.join("sbin/php-fpm")
    }
    fn base_args(&self, ctx: &RuntimeCtx) -> Vec<String> {
        vec![
            "-y".into(),
            self.conf(ctx).display().to_string(),
            "-c".into(),
            self.ini(ctx).display().to_string(),
            "-p".into(),
            ctx.paths.root().display().to_string(),
        ]
    }
}

/// `[global] error_log`, read the way php-fpm itself reads it: `;` starts a comment anywhere on
/// the line, and a key that repeats inside the group resolves to its **last** assignment.
/// `kvfile::lookup` gives neither (it returns everything after `=`, from the first match), and
/// this is the one value in the file StackPort reads back rather than writes — a hand-edited
/// `php-fpm.conf` is exactly the case it exists for. `None` when the group, the key or the value
/// is missing (fix round 1, M8).
fn global_error_log(text: &str) -> Option<String> {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let (start, end) = kvfile::section_range(&lines, "global")?;
    let raw = lines[start..end]
        .iter()
        .rev()
        .find(|line| kvfile::is_active_key(line, "error_log"))?
        .split_once('=')?
        .1;
    let value = raw
        .split(';')
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_matches('"')
        .to_string();
    (!value.is_empty()).then_some(value)
}

impl Runtime for PhpFpmRuntime {
    fn id(&self) -> String {
        format!("php-{}", self.series)
    }
    fn display_name(&self) -> String {
        format!("PHP-FPM {}", self.series)
    }
    fn kind(&self) -> &'static str {
        "php-fpm"
    }
    fn version(&self) -> Option<String> {
        Some(self.version.clone())
    }
    fn endpoint(&self, ctx: &RuntimeCtx) -> Option<String> {
        Some(format!(
            "unix:{}",
            ctx.paths.php_sock(&self.series).display()
        ))
    }
    fn dependencies(&self) -> Vec<String> {
        Vec::new()
    }
    fn preflight(&self, ctx: &RuntimeCtx) -> AppResult<()> {
        for f in [self.conf(ctx), self.ini(ctx)] {
            if !f.is_file() {
                return Err(AppError::new(
                    ErrorKind::ConfigInvalid,
                    msg!(
                        "PHP {} yapılandırması eksik: {}",
                        "The PHP {} configuration is incomplete: {}",
                        self.series,
                        f.display()
                    ),
                )
                .hint(msg!(
                    "Servisler ekranından bu PHP sürümünü kaldırıp yeniden kur",
                    "Uninstall this PHP version on the Services page and install it again"
                )));
            }
        }
        let sock = ctx.paths.php_sock(&self.series);
        if sock.exists() && std::os::unix::net::UnixStream::connect(&sock).is_err() {
            fsx::remove_if_exists(&sock)?;
        }
        self.pre_reload(ctx)
    }
    /// `php-fpm -t`.
    fn pre_reload(&self, ctx: &RuntimeCtx) -> AppResult<()> {
        let out = Command::new(self.binary())
            .args(self.base_args(ctx))
            .arg("-t")
            .env_clear()
            .env("PATH", SYSTEM_PATH)
            .env("PHP_INI_SCAN_DIR", self.scan_dir(ctx))
            .output()
            .map_err(|e| {
                AppError::io(
                    msg!("php-fpm -t çalıştırılamadı", "php-fpm -t could not be run"),
                    e,
                )
            })?;
        if out.status.success() {
            Ok(())
        } else {
            Err(AppError::new(
                ErrorKind::ConfigInvalid,
                msg!(
                    "PHP-FPM {} yapılandırması geçersiz",
                    "The PHP-FPM {} configuration is not valid",
                    self.series
                ),
            )
            .details(
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                )
                .trim()
                .to_string(),
            ))
        }
    }
    fn spawn_spec(&self, ctx: &RuntimeCtx) -> AppResult<SpawnSpec> {
        let mut args = vec!["-F".to_string()];
        args.extend(self.base_args(ctx));
        Ok(SpawnSpec {
            program: self.binary(),
            args,
            env: vec![
                (
                    "PHP_INI_SCAN_DIR".into(),
                    self.scan_dir(ctx).display().to_string(),
                ),
                ("PHPRC".into(), self.ini(ctx).display().to_string()),
            ],
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log(&self.id()),
        })
    }
    fn health(&self, ctx: &RuntimeCtx) -> HealthCheck {
        HealthCheck::UnixSocket(ctx.paths.php_sock(&self.series))
    }
    fn reload_signal(&self) -> Option<Signal> {
        Some(Signal::SIGUSR2)
    }
    fn config_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf> {
        vec![self.conf(ctx), self.ini(ctx)]
    }
    fn log_files(&self, ctx: &RuntimeCtx) -> Vec<PathBuf> {
        let dir = ctx.paths.php_log_dir(&self.series);
        vec![
            dir.join("php-fpm.log"),
            dir.join("php-error.log"),
            ctx.paths.service_out_log(&self.id()),
        ]
    }
    /// php-fpm writes its startup diagnostics — the socket it could not bind, the pool value it
    /// refuses — to the `[global] error_log` of the file it was handed, and not to the stdout the
    /// supervisor redirects. So that is the file a failed start has to tail.
    ///
    /// The path is **read back from the generated `php-fpm.conf`** rather than rebuilt from
    /// `Paths`: the file is the user's to edit, and a rebuilt path would quietly tail a file
    /// nothing writes to the moment they moved it. A relative value is resolved against the
    /// prefix php-fpm is started with (`-p <root>`), exactly as php-fpm resolves it.
    ///
    /// `None` when the file cannot be read, has no `[global] error_log`, or names something that
    /// is not a plain file (`syslog`, `/dev/stderr`): `FailureLogs` then falls back to the spawn
    /// log, which is where php-fpm's output really goes in those cases.
    fn diagnostics_log(&self, ctx: &RuntimeCtx) -> Option<PathBuf> {
        let text = fsx::read_string(&self.conf(ctx)).ok()?;
        let value = global_error_log(&text)?;
        if value.starts_with("syslog") || value.starts_with("/dev/") {
            return None;
        }
        let path = PathBuf::from(value);
        Some(match path.is_absolute() {
            true => path,
            false => ctx.paths.root().join(path),
        })
    }
}

#[cfg(test)]
#[path = "php_fpm_tests.rs"]
mod tests;
