use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};

use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;

use super::cmd;
use super::pidfile::is_alive;

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub log_path: PathBuf,
}

/// A daemon we spawned (`child` present) or adopted from a previous run (`child` absent).
pub struct Managed {
    pub pid: u32,
    pub child: Option<Child>,
}

impl Managed {
    pub fn adopted(pid: u32) -> Self {
        Self { pid, child: None }
    }

    /// Waits for the process to exit. Owned children are reaped and return their exit code;
    /// adopted processes are polled and return `None`.
    pub async fn wait_exit(&mut self) -> Option<i32> {
        match self.child.as_mut() {
            Some(child) => child.wait().await.ok().and_then(|s| s.code()),
            None => {
                while is_alive(self.pid) {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                None
            }
        }
    }
}

/// Spawns a foreground daemon as the leader of its own process group, with stdout/stderr
/// appended to `log_path` (the kernel writes straight to the file: nothing is lost if we crash).
pub async fn spawn_daemon(spec: &SpawnSpec) -> AppResult<Managed> {
    if let Some(parent) = spec.log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::io(
                msg!(
                    "Log klasörü oluşturulamadı",
                    "The log folder could not be created"
                ),
                e,
            )
        })?;
    }
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&spec.log_path)
        .map_err(|e| {
            AppError::io(
                msg!(
                    "Log açılamadı: {}",
                    "Could not open the log: {}",
                    spec.log_path.display()
                ),
                e,
            )
        })?;
    let err = out
        .try_clone()
        .map_err(|e| AppError::io(msg!("Log açılamadı", "The log could not be opened"), e))?;
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .env("PATH", cmd::SYSTEM_PATH)
        .env("HOME", home)
        .env("LANG", "en_US.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .process_group(0)
        .kill_on_drop(false);
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    let child = cmd.spawn().map_err(|e| {
        AppError::io(
            msg!(
                "Servis başlatılamadı: {}",
                "The service could not start: {}",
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
    Ok(Managed {
        pid,
        child: Some(child),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn spawns_in_own_group_and_logs_output() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("svc.out.log");
        let spec = SpawnSpec {
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "echo started; echo oops >&2; echo $HOME; exit 0".into(),
            ],
            env: vec![("HOME".into(), "/tmp/fake-home".into())],
            cwd: tmp.path().to_path_buf(),
            log_path: log.clone(),
        };
        let mut managed = spawn_daemon(&spec).await.unwrap();
        let code = managed.wait_exit().await;
        assert_eq!(code, Some(0));
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(
            text.contains("started") && text.contains("oops") && text.contains("/tmp/fake-home")
        );
    }

    #[tokio::test]
    async fn group_signal_stops_children_too() {
        let tmp = tempfile::tempdir().unwrap();
        let spec = SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 30 & wait".into()],
            env: vec![],
            cwd: tmp.path().to_path_buf(),
            log_path: tmp.path().join("g.log"),
        };
        let mut managed = spawn_daemon(&spec).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        crate::process::signals::signal_group(
            managed.pid,
            crate::process::signals::Signal::SIGTERM,
        )
        .unwrap();
        let code = tokio::time::timeout(Duration::from_secs(5), managed.wait_exit())
            .await
            .expect("exits after SIGTERM");
        assert!(code.is_none() || code != Some(0));
    }
}
