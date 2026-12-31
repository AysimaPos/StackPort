use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use super::child::Managed;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthCheck {
    TcpConnect(SocketAddr),
    UnixSocket(PathBuf),
    PidAlive(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthOutcome {
    Healthy,
    Exited,
    Timeout,
}

/// One poll slice of [`wait_healthy_reaping`].
const HEALTH_POLL: Duration = Duration::from_millis(200);

pub async fn probe(check: &HealthCheck) -> bool {
    match check {
        HealthCheck::TcpConnect(addr) => tokio::time::timeout(
            Duration::from_millis(500),
            tokio::net::TcpStream::connect(addr),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false),
        HealthCheck::UnixSocket(path) => tokio::net::UnixStream::connect(path).await.is_ok(),
        HealthCheck::PidAlive(pid) => super::pidfile::is_alive(*pid),
    }
}

/// Polls `check` every [`HEALTH_POLL`], reaping `managed` as it waits instead of trusting
/// `kill(pid, 0)` to notice an exit.
///
/// A process that has exited but has not yet been `wait()`-ed on is still "alive" by that
/// check (a zombie), so a callback built on `kill(pid, 0)` can never resolve that ambiguity on
/// its own: nothing reaps the child concurrently, so it stays a zombie — and therefore
/// "alive" — until *something* awaits it. Worse, for a `PidAlive` check specifically, `probe`
/// is checked first and is a bare `kill(pid, 0)`: a process is definitionally still alive the
/// instant after it is spawned, so the very first probe would always report "healthy", even
/// for a process that is about to crash — no amount of racing a second future against it
/// changes that, since it resolves synchronously on its very first poll.
///
/// Interleaving each poll slice with a bounded, real `wait()` on the child fixes both: an exit
/// is reaped — and therefore reliably detectable — within one slice of happening, before any
/// probe gets a chance to trust a zombie or a too-early instant.
pub async fn wait_healthy_reaping(
    check: &HealthCheck,
    timeout: Duration,
    managed: &mut Managed,
) -> (HealthOutcome, Option<i32>) {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return (HealthOutcome::Timeout, None);
        }
        if let Ok(code) =
            tokio::time::timeout(HEALTH_POLL.min(remaining), managed.wait_exit()).await
        {
            return (HealthOutcome::Exited, code);
        }
        if probe(check).await {
            return (HealthOutcome::Healthy, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::child::{spawn_daemon, SpawnSpec};
    use crate::process::signals::{signal_group, Signal};

    #[tokio::test]
    async fn tcp_and_unix_probes() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(probe(&HealthCheck::TcpConnect(addr)).await);
        // Not re-probing the dropped listener's own address here: once its ephemeral port is
        // freed, another test running concurrently in this same process binary can rebind it
        // before this assertion runs, which made this test intermittently flaky. Port 1 cannot
        // be bound without root, so it is a reliable "definitely nothing is listening" target.
        drop(listener);
        let unreachable = HealthCheck::TcpConnect("127.0.0.1:1".parse().unwrap());
        assert!(!probe(&unreachable).await);

        let tmp = tempfile::tempdir().unwrap();
        let sock = tmp.path().join("s.sock");
        let ul = tokio::net::UnixListener::bind(&sock).unwrap();
        assert!(probe(&HealthCheck::UnixSocket(sock.clone())).await);
        drop(ul);
        std::fs::remove_file(&sock).unwrap();
        assert!(!probe(&HealthCheck::UnixSocket(sock)).await);
    }

    fn sleeper(cwd: &std::path::Path, log_name: &str) -> SpawnSpec {
        SpawnSpec {
            program: "/bin/sleep".into(),
            args: vec!["5".into()],
            env: vec![],
            cwd: cwd.to_path_buf(),
            log_path: cwd.join(log_name),
        }
    }

    #[tokio::test]
    async fn wait_healthy_reaping_reports_healthy() {
        let tmp = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut managed = spawn_daemon(&sleeper(tmp.path(), "healthy.log"))
            .await
            .unwrap();
        let (outcome, code) = wait_healthy_reaping(
            &HealthCheck::TcpConnect(addr),
            Duration::from_secs(5),
            &mut managed,
        )
        .await;
        assert_eq!(outcome, HealthOutcome::Healthy);
        assert_eq!(code, None);
        let _ = signal_group(managed.pid, Signal::SIGKILL);
        let _ = managed.wait_exit().await;
    }

    #[tokio::test]
    async fn wait_healthy_reaping_reports_exit_with_the_real_code() {
        // A process that exits almost immediately must be reported `Exited` with its exit
        // code — not `Healthy`, which a bare `kill(pid, 0)`-based check would report, since
        // the process is definitionally still alive the instant after it is spawned.
        let tmp = tempfile::tempdir().unwrap();
        let spec = SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "exit 7".into()],
            env: vec![],
            cwd: tmp.path().to_path_buf(),
            log_path: tmp.path().join("exited.log"),
        };
        let mut managed = spawn_daemon(&spec).await.unwrap();
        let never = HealthCheck::UnixSocket(tmp.path().join("never.sock"));
        let (outcome, code) =
            wait_healthy_reaping(&never, Duration::from_secs(5), &mut managed).await;
        assert_eq!(outcome, HealthOutcome::Exited);
        assert_eq!(code, Some(7));
    }

    #[tokio::test]
    async fn wait_healthy_reaping_reports_timeout() {
        let tmp = tempfile::tempdir().unwrap();
        let mut managed = spawn_daemon(&sleeper(tmp.path(), "timeout.log"))
            .await
            .unwrap();
        let never = HealthCheck::UnixSocket(tmp.path().join("never.sock"));
        let (outcome, code) =
            wait_healthy_reaping(&never, Duration::from_millis(450), &mut managed).await;
        assert_eq!(outcome, HealthOutcome::Timeout);
        assert_eq!(code, None);
        let _ = signal_group(managed.pid, Signal::SIGKILL);
        let _ = managed.wait_exit().await;
    }
}
