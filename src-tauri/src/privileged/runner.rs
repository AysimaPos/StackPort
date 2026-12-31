//! The single entry point for StackPort's one privileged operation: running a bundled shell
//! script as root through `osascript … with administrator privileges`. macOS shows the
//! password dialog; StackPort never sees the password and never keeps root.
use std::path::Path;
use std::time::Duration;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::process::cmd::CommandRunner;

const OSASCRIPT: &str = "/usr/bin/osascript";
const RUN_ADMIN: &str = include_str!("../../resources/scripts/run-admin.applescript");
const RUN_ADMIN_FILE: &str = "run-admin.applescript";
/// The dialog waits for the user; give them time before giving up.
pub const ADMIN_TIMEOUT: Duration = Duration::from_secs(300);

pub struct AdminScript<'a> {
    pub file_name: &'a str,
    pub body: &'a str,
}

/// A plain file name and nothing else: no separator to escape the scratch directory with, no
/// directory entry (`.`/`..`), and never the wrapper's own name — a script written over
/// `run-admin.applescript` would be the file `osascript` is handed as the wrapper.
fn valid_script_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name != RUN_ADMIN_FILE
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Writes the wrapper and `script` into a fresh private directory under `tmp/privileged/`,
/// runs them, and removes the directory on every path. Arguments travel as argv — nothing is
/// spliced into a shell or AppleScript string here.
pub fn run_admin_script(
    runner: &dyn CommandRunner,
    paths: &Paths,
    script: &AdminScript<'_>,
    args: &[String],
    prompt: &str,
) -> AppResult<String> {
    // Before the scratch directory exists, let alone anything in it.
    if !valid_script_name(script.file_name) {
        return Err(
            AppError::internal(msg!("Geçersiz betik adı", "Invalid script name"))
                .details(script.file_name.to_string()),
        );
    }
    let dir = paths
        .privileged_tmp_dir()
        .join(uuid::Uuid::new_v4().to_string());
    let result = run_in(runner, &dir, script, args, prompt);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn run_in(
    runner: &dyn CommandRunner,
    dir: &Path,
    script: &AdminScript<'_>,
    args: &[String],
    prompt: &str,
) -> AppResult<String> {
    std::fs::create_dir_all(dir).map_err(|e| {
        AppError::io(
            msg!(
                "Yönetici işlemi için geçici klasör oluşturulamadı",
                "The temporary folder for the administrator task could not be created"
            ),
            e,
        )
    })?;
    fsx::set_mode(dir, 0o700)?;
    let wrapper = dir.join(RUN_ADMIN_FILE);
    let target = dir.join(script.file_name);
    fsx::write_atomic_with_mode(&wrapper, RUN_ADMIN.as_bytes(), 0o400)?;
    fsx::write_atomic_with_mode(&target, script.body.as_bytes(), 0o500)?;
    let mut argv = vec![
        wrapper.display().to_string(),
        prompt.to_string(),
        target.display().to_string(),
    ];
    argv.extend(args.iter().cloned());
    // Audit trail for StackPort's one privileged operation: the script and its arguments, never
    // the prompt text (there's nothing secret in the args — TLDs, ports, add/remove).
    log::info!(
        "running privileged script {:?} with args {:?}",
        script.file_name,
        args
    );
    let out = runner.run(OSASCRIPT, &argv, None, ADMIN_TIMEOUT)?;
    if out.success() {
        // AppleScript's `do shell script` turns the script's LF line endings into CR.
        return Ok(out.stdout.replace('\r', "\n"));
    }
    Err(classify_failure(&out.stderr))
}

/// `osascript` exits 1 for every failure; the reason is only in stderr — `(-128)` is the
/// user pressing Cancel in the password dialog, `(<n>)` a script exit code.
fn classify_failure(stderr: &str) -> AppError {
    if stderr.contains("(-128)") || stderr.contains("User canceled") {
        return AppError::new(
            ErrorKind::AdminCancelled,
            msg!(
                "Yönetici izni verilmedi",
                "Administrator permission was not given"
            ),
        )
        .hint(msg!(
            "İşlem iptal edildi; hazır olduğunda yeniden deneyebilirsin",
            "The task was cancelled; try again when you are ready"
        ));
    }
    AppError::new(
        ErrorKind::ProcessFailed,
        msg!(
            "Yönetici işlemi başarısız oldu",
            "The administrator task failed"
        ),
    )
    .details(stderr.trim().to_string())
    .hint(msg!(
        "Ayrıntılar bölümündeki çıktıya bak; işlemi yeniden deneyebilirsin",
        "Look at the output under Details; you can try again"
    ))
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
