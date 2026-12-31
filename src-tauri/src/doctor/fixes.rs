//! One-click fixes — every one of them a call into code that already exists.
//!
//! The dispatch lives in `commands::doctor`; what is here is the one fix with rules of its own:
//! signalling a process. It is allowed only for a pid whose executable is (still, at fix time)
//! inside `<root>/services/` — StackPort never signals something it did not start.
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::text::msg;
// One definition of each of these, shared with the facts that produced the finding (fix round 1,
// ruled minor M2): two copies of a security-relevant helper drift apart silently.
use crate::doctor::facts::network::canonical;
use crate::doctor::facts::processes::is_supervised_daemon;
use crate::process::pidfile::{exe_of, is_alive, is_single_pid};
use crate::process::signals::{signal_pid, Signal};

pub fn parse_pid(key: Option<&str>) -> AppResult<u32> {
    key.and_then(|k| k.parse().ok()).ok_or_else(|| {
        AppError::invalid(msg!(
            "Süreç numarası okunamadı",
            "The process number could not be read"
        ))
    })
}

fn not_ours(pid: u32) -> AppError {
    AppError::new(
        ErrorKind::PermissionDenied,
        msg!(
            "pid {pid} StackPort'a ait değil",
            "pid {pid} does not belong to StackPort"
        ),
    )
    .hint(msg!(
        "StackPort yalnızca kendi klasöründen çalışan süreçleri durdurur",
        "StackPort only stops processes that run from its own folder"
    ))
}

/// SIGTERM — exactly one signal, no KILL escalation — to a process that is provably one of
/// ours. A pid that is gone is a success (the finding is stale); anything else is refused.
///
/// "Ours" is re-proved here, at fix time, and by the same rule the orphan sweep used to produce
/// the finding (fix round 1, I2): the kernel's own answer for the executable has to be a
/// [`is_supervised_daemon`] binary **under `<root>/services/`**. A `php artisan queue:work` the
/// user started through the PATH shims passes the directory test and fails the name test, so one
/// click can never kill it. Re-resolving the executable also narrows the window in which the pid
/// has been recycled since the finding was rendered.
pub fn stop_process(paths: &Paths, pid: u32) -> AppResult<()> {
    if !is_single_pid(pid) {
        return Err(AppError::invalid(msg!(
            "Geçersiz süreç numarası: {pid}",
            "Invalid process number: {pid}"
        )));
    }
    if !is_alive(pid) {
        return Ok(());
    }
    let services = canonical(&paths.services());
    let ours = exe_of(pid)
        .map(|exe| {
            let exe = canonical(&exe);
            exe.starts_with(&services) && is_supervised_daemon(&exe)
        })
        .unwrap_or(false);
    if !ours {
        return Err(not_ours(pid));
    }
    signal_pid(pid, Signal::SIGTERM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::errors::ErrorKind;
    use crate::process::testkit::ChildGuard;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};

    /// Plants a long-running executable at `<root>/services/<rel>/<name>` and returns its path.
    ///
    /// macOS AMFI SIGKILLs a bare copy of `/bin/sleep` the moment it execs: the copy still
    /// carries Apple's `com.apple.sleep` signature, which no longer matches where the file now
    /// lives (verified on this machine: a plain copy exits 137, an ad-hoc re-signed one exits
    /// 0). `codesign --force -s -` turns it back into an ordinary user binary; it writes only
    /// this temp file and never touches the keychain.
    fn plant_binary(paths: &Paths, rel: &str, name: &str) -> PathBuf {
        let dir = paths.services().join(rel);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(name);
        std::fs::copy("/bin/sleep", &exe).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let signed = Command::new("/usr/bin/codesign")
            .args(["--force", "-s", "-"])
            .arg(&exe)
            .status()
            .expect("codesign should be runnable");
        assert!(signed.success(), "ad-hoc signing the planted binary failed");
        exe
    }

    fn spawn_running(exe: &PathBuf) -> ChildGuard {
        let mut guard = ChildGuard(Command::new(exe).arg("300").spawn().unwrap());
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            guard.0.try_wait().unwrap().is_none(),
            "the planted binary died on its own — the test would prove nothing"
        );
        guard
    }

    #[test]
    fn a_pid_key_is_required_and_has_to_be_a_number() {
        assert_eq!(parse_pid(Some("42")).unwrap(), 42);
        assert_eq!(parse_pid(None).unwrap_err().kind, ErrorKind::InvalidInput);
        assert_eq!(
            parse_pid(Some("")).unwrap_err().kind,
            ErrorKind::InvalidInput
        );
        assert_eq!(
            parse_pid(Some("nginx")).unwrap_err().kind,
            ErrorKind::InvalidInput
        );
    }

    #[test]
    fn a_dead_pid_is_nothing_to_do_and_a_foreign_one_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        assert!(
            stop_process(&paths, reaped_pid()).is_ok(),
            "a pid that is gone is stale, not an error"
        );
        // launchd: alive, certainly not under our services directory.
        let err = stop_process(&paths, 1).unwrap_err();
        assert_eq!(err.kind, ErrorKind::PermissionDenied);
        assert!(err.message.contains("ait değil"), "{}", err.message);
    }

    /// A pid that is certainly gone: our own child, already waited for.
    fn reaped_pid() -> u32 {
        let mut child = Command::new("/usr/bin/true")
            .spawn()
            .expect("/usr/bin/true should be spawnable");
        let pid = child.id();
        let _ = child.wait();
        pid
    }

    /// `u32::MAX as i32 == -1`, which `kill` reads as "every process you may signal". Nothing
    /// in that range is ever a single process of ours, and it is a malformed number rather than
    /// somebody else's process — so the kind is `InvalidInput` (fix round 1, ruled minor).
    #[test]
    fn a_pid_kill_would_read_as_a_group_or_a_broadcast_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        for pid in [0, i32::MAX as u32 + 1, u32::MAX] {
            let err = stop_process(&paths, pid).unwrap_err();
            assert_eq!(err.kind, ErrorKind::InvalidInput, "pid {pid}");
        }
    }

    /// The one path that actually signals, exercised in the "yes" direction (fix round 1, I1).
    /// `stop_process` sends exactly one SIGTERM and returns; there is no KILL escalation, so
    /// this asserts the whole sequence the code path implements.
    #[test]
    fn stop_process_stops_a_daemon_of_ours() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        let exe = plant_binary(&paths, "nginx/1.0/sbin", "nginx");
        let mut guard = spawn_running(&exe);
        let pid = guard.0.id();

        stop_process(&paths, pid).expect("a supervised daemon under our root is ours to stop");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut exited = None;
        while Instant::now() < deadline {
            if let Some(status) = guard.0.try_wait().unwrap() {
                exited = Some(status);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(exited.is_some(), "SIGTERM did not stop it within 3 s");
    }

    /// The same rule the orphan sweep applies, re-checked at stop time (fix round 1, I2): a
    /// `php artisan queue:work` really does run out of `<root>/services/`, and one click must
    /// never kill it.
    #[test]
    fn stop_process_refuses_a_non_daemon_under_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        paths.ensure_layout().unwrap();
        let exe = plant_binary(&paths, "php/8.4.24/bin", "php");
        let mut guard = spawn_running(&exe);

        let err = stop_process(&paths, guard.0.id()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::PermissionDenied);
        assert!(
            guard.0.try_wait().unwrap().is_none(),
            "the user's CLI is still running"
        );
    }
}
