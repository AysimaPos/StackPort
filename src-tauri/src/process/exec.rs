use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use nix::sys::signal::{killpg, Signal};
use nix::unistd::Pid;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::jobs::JobHandle;
use crate::core::text::msg;

/// Lines of process output are batched into one job-log entry per flush to keep the
/// webview from receiving one event per line of `make` output.
const FLUSH_EVERY: Duration = Duration::from_millis(250);
const TAIL_LINES: usize = 40;
const KILL_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct ExecSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub clear_env: bool,
}

/// `is_alive` lives in `pidfile.rs` (Task 4); re-exported here so exec's own cancellation
/// path and any Task-3-era callers can keep using `process::exec::is_alive`.
pub use super::pidfile::is_alive;

fn tail(lines: &std::collections::VecDeque<String>) -> String {
    lines.iter().cloned().collect::<Vec<_>>().join("\n")
}

/// Runs the command in its own process group, streaming merged stdout/stderr into the job
/// log. Cancelling the job sends SIGTERM to the group and SIGKILL after `KILL_GRACE`.
pub async fn run_streaming(spec: &ExecSpec, job: &JobHandle) -> AppResult<()> {
    job.check_cancelled()?;
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(false);
    if spec.clear_env {
        cmd.env_clear();
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| {
        AppError::io(
            msg!(
                "Komut başlatılamadı: {}",
                "The command could not start: {}",
                spec.program.display()
            ),
            e,
        )
    })?;
    let pid = child.id().ok_or_else(|| {
        AppError::internal(msg!(
            "Süreç kimliği alınamadı",
            "The process id could not be read"
        ))
    })?;
    let pgid = Pid::from_raw(pid as i32);

    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    if let Some(out) = child.stdout.take() {
        forward_lines(out, tx.clone());
    }
    if let Some(err) = child.stderr.take() {
        forward_lines(err, tx.clone());
    }
    drop(tx);

    let cancel = job.cancel_token();
    let mut recent = std::collections::VecDeque::with_capacity(TAIL_LINES + 1);
    let mut pending: Vec<String> = Vec::new();
    let mut flush = tokio::time::interval(FLUSH_EVERY);
    let mut cancelled = false;
    let status = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled(), if !cancelled => {
                cancelled = true;
                let _ = killpg(pgid, Signal::SIGTERM);
                let deadline = tokio::time::Instant::now() + KILL_GRACE;
                tokio::spawn(async move {
                    tokio::time::sleep_until(deadline).await;
                    let _ = killpg(pgid, Signal::SIGKILL);
                });
            }
            line = rx.recv() => {
                match line {
                    Some(line) => {
                        if recent.len() == TAIL_LINES { recent.pop_front(); }
                        recent.push_back(line.clone());
                        pending.push(line);
                    }
                    None => {
                        // Readers closed: the process has exited (or closed its pipes) — reap it.
                        break child.wait().await.map_err(|e| AppError::io(msg!(
                            "Süreç beklenemedi",
                            "Could not wait for the process"
                        ), e))?;
                    }
                }
            }
            _ = flush.tick() => {
                if !pending.is_empty() {
                    job.log(std::mem::take(&mut pending).join("\n"));
                }
            }
        }
    };
    if !pending.is_empty() {
        job.log(pending.join("\n"));
    }
    if cancelled {
        return Err(AppError::new(
            ErrorKind::Cancelled,
            msg!("İşlem iptal edildi", "The operation was cancelled"),
        ));
    }
    if status.success() {
        Ok(())
    } else {
        let code = status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "sinyal".to_string());
        Err(AppError::new(
            ErrorKind::ProcessFailed,
            msg!(
                "Komut başarısız oldu (çıkış kodu {code}): {}",
                "The command failed (exit code {code}): {}",
                name_of(&spec.program)
            ),
        )
        .details(tail(&recent)))
    }
}

/// Forwards one output stream into `tx`, one line at a time.
///
/// Read as raw bytes and decoded lossily on purpose: `AsyncBufReadExt::lines` yields
/// `InvalidData` on the first non-UTF-8 byte, and the old `while let Ok(Some(..))` loop treated
/// that as end-of-stream — it dropped the reader, closed the pipe, and the next write from
/// `make`/`configure` died on SIGPIPE, failing the build for one stray latin-1 byte.
fn forward_lines<R>(stream: R, tx: mpsc::UnboundedSender<String>)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut reader = BufReader::new(stream);
        let mut buf: Vec<u8> = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) => break, // end of stream
                Ok(_) => {}
                Err(e) => {
                    log::debug!("process output stream ended with an I/O error: {e}");
                    break;
                }
            }
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            if tx.send(String::from_utf8_lossy(&buf).into_owned()).is_err() {
                break;
            }
        }
    });
}

fn name_of(p: &std::path::Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::events::RecordingSink;
    use crate::core::jobs::{JobManager, JobStatus};
    use std::sync::Arc;
    use std::time::Duration;

    fn sh(script: &str, cwd: &std::path::Path) -> ExecSpec {
        ExecSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: cwd.to_path_buf(),
            env: vec![("STACKPORT_TEST".into(), "1".into())],
            clear_env: true,
        }
    }

    #[tokio::test]
    async fn streams_output_lines_into_the_job_log() {
        let tmp = tempfile::tempdir().unwrap();
        let jobs = JobManager::new(Arc::new(RecordingSink::default()));
        let spec = sh(
            "echo one; echo two >&2; echo \"env=$STACKPORT_TEST\"; pwd",
            tmp.path(),
        );
        let cwd = tmp.path().to_path_buf();
        let id = jobs.spawn("test", "exec", move |job| async move {
            run_streaming(&spec, &job).await
        });
        let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
        assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);
        let joined = crate::core::text::Text::join(&info.log, "\n");
        assert!(joined.contains("one"));
        assert!(joined.contains("two"));
        assert!(joined.contains("env=1"));
        assert!(joined.contains(&cwd.canonicalize().unwrap().display().to_string()));
    }

    /// A build tool that emits one byte of latin-1 (a filename, a compiler diagnostic) must
    /// not silently take the whole job down: the reader used to stop at the first `InvalidData`
    /// line, closing the pipe, after which the next write from `make` died on SIGPIPE.
    #[tokio::test]
    async fn non_utf8_output_is_lossy_but_never_ends_the_stream() {
        let tmp = tempfile::tempdir().unwrap();
        let jobs = JobManager::new(Arc::new(RecordingSink::default()));
        let spec = sh(r#"printf "ok\n\xff\xfe bad\nafter\n""#, tmp.path());
        let id = jobs.spawn("test", "exec", move |job| async move {
            run_streaming(&spec, &job).await
        });
        let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
        assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);
        let joined = crate::core::text::Text::join(&info.log, "\n");
        assert!(joined.contains("ok"), "{joined:?}");
        assert!(
            joined.contains("bad"),
            "the lossy line must still arrive: {joined:?}"
        );
        assert!(
            joined.contains("after"),
            "output after a non-UTF-8 line must keep flowing: {joined:?}"
        );
    }

    #[tokio::test]
    async fn non_zero_exit_is_process_failed_with_tail_in_details() {
        let tmp = tempfile::tempdir().unwrap();
        let jobs = JobManager::new(Arc::new(RecordingSink::default()));
        let spec = sh("echo before; echo boom >&2; exit 3", tmp.path());
        let id = jobs.spawn("test", "exec", move |job| async move {
            run_streaming(&spec, &job).await
        });
        let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
        assert_eq!(info.status, JobStatus::Failed);
        let err = info.error.unwrap();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::ProcessFailed);
        assert!(err.message.contains('3'), "{}", err.message);
        assert!(err.details.unwrap().contains("boom"));
    }

    #[tokio::test]
    async fn cancellation_kills_the_process_group() {
        let tmp = tempfile::tempdir().unwrap();
        let jobs = JobManager::new(Arc::new(RecordingSink::default()));
        let marker = tmp.path().join("pid");
        let script = format!("echo $$ > {}; sleep 30; echo unreachable", marker.display());
        let spec = sh(&script, tmp.path());
        let id = jobs.spawn("test", "exec", move |job| async move {
            run_streaming(&spec, &job).await
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        jobs.cancel(&id).unwrap();
        let info = jobs.wait(&id, Duration::from_secs(15)).await.unwrap();
        assert_eq!(info.status, JobStatus::Cancelled);
        let pid: i32 = std::fs::read_to_string(&marker)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(
            !crate::process::pidfile::is_alive(pid as u32),
            "shell must be dead after cancel"
        );
    }
}
