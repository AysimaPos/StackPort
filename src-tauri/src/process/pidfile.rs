use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::fsx;
use crate::core::paths::normalize;
use crate::core::text::msg;

/// Whether `pid` can name one process at all.
///
/// `kill(2)` reads 0 as "my own process group", a negative number as "the process group |pid|"
/// and -1 as "every process I may signal" — and a `u32` above `i32::MAX` casts straight into that
/// range. Such a number is not a process id, so every reader here refuses it rather than asking
/// the kernel a question whose answer would be "yes" (review Minor 7). This is the crate's one
/// copy: `doctor::fixes` imports it for the pid a doctor finding carries, rather than encoding
/// the same security-relevant rule a second time.
pub fn is_single_pid(pid: u32) -> bool {
    pid > 0 && pid <= i32::MAX as u32
}

/// `kill(pid, 0)`: alive when it succeeds or fails with EPERM (exists, other owner). A pid no
/// process can have is never alive — see [`is_single_pid`].
pub fn is_alive(pid: u32) -> bool {
    if !is_single_pid(pid) {
        return false;
    }
    let r = unsafe { libc::kill(pid as i32, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

pub fn write_pid(path: &Path, pid: u32) -> AppResult<()> {
    fsx::write_atomic_str(path, &format!("{pid}\n"))
}

pub fn read_pid(path: &Path) -> AppResult<Option<u32>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = fsx::read_string(path)?;
    let invalid = || {
        AppError::new(
            ErrorKind::ConfigInvalid,
            msg!(
                "Geçersiz pid dosyası: {}",
                "Invalid pid file: {}",
                path.display()
            ),
        )
    };
    match text.trim().parse::<u32>() {
        Ok(pid) if is_single_pid(pid) => Ok(Some(pid)),
        // A file naming 0 or a number above `i32::MAX` is as malformed as one naming "abc": it
        // would signal a whole process group, so it is refused here rather than anywhere later.
        _ => Err(invalid()),
    }
}

pub fn remove(path: &Path) -> AppResult<()> {
    fsx::remove_if_exists(path)
}

/// The form an executable path is compared in: symlinks resolved when the file is really there,
/// and lexically normalised either way, so a `..` can never survive into a comparison.
///
/// `canonicalize` alone is not enough. It fails for a path that does not exist (an uninstalled
/// version, a root reached through a link that has since gone), and the fallback every caller
/// wrote was the raw path — `..` included. `<root>/services/../evil/nginx` then still passed a
/// `starts_with(<root>/services)` test, because `Path::starts_with` compares components and `..`
/// is just another component. Both the supervisor's orphan adoption and the doctor's process
/// sweep used that fallback; they share this function now.
pub fn real_path(path: &Path) -> PathBuf {
    normalize(&std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Executable path of a live process, as the kernel recorded it at exec time.
///
/// `ps -o comm=` cannot be trusted for this: nginx and php-fpm overwrite their process title
/// (`nginx: master process …`, `php-fpm: master process (…)`) and macOS reports that title as
/// `comm`, so orphan adoption would never recognise a real daemon. `proc_pidpath` answers from
/// the kernel instead; `ps` only stands in when it cannot (an unexpected failure, or a pid this
/// user may signal but not introspect).
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    exe_via_proc_pidpath(pid).or_else(|| exe_via_ps(pid))
}

/// `proc_pidpath(2)`: the absolute path of the pid's executable image.
fn exe_via_proc_pidpath(pid: u32) -> Option<PathBuf> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: `buf` is a live, owned byte array whose real length is handed over as
    // `buffersize`, so the call can only write inside it. It returns the number of bytes
    // written, or <= 0 when it has no answer (dead pid, not permitted) — never a partial write
    // we would have to guess the length of.
    let written = unsafe {
        libc::proc_pidpath(
            pid as libc::c_int,
            buf.as_mut_ptr().cast::<libc::c_void>(),
            buf.len() as u32,
        )
    };
    if written <= 0 {
        return None;
    }
    let text = std::str::from_utf8(&buf[..written as usize]).ok()?;
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// `ps -p <pid> -o comm=`: the process *title*, which a daemon is free to overwrite — used
/// only as a fallback when the kernel lookup cannot answer.
fn exe_via_ps(pid: u32) -> Option<PathBuf> {
    let out = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// The pid recorded in `path` if that process is alive. A file naming a pid that is gone — or
/// one nothing can be read out of — is deleted on the spot, so a stale pid file never survives a
/// boot for orphan adoption to trip over.
pub fn alive_pid_in(path: &Path) -> Option<u32> {
    match read_pid(path) {
        Ok(Some(pid)) if is_alive(pid) => Some(pid),
        Ok(_) => {
            let _ = remove(path);
            None
        }
        Err(e) => {
            log::warn!("unreadable pid file {}: {e}", path.display());
            let _ = remove(path);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_file_round_trip_and_stale_cleanup() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("x.pid");
        assert!(read_pid(&f).unwrap().is_none());
        write_pid(&f, 4242).unwrap();
        assert_eq!(read_pid(&f).unwrap(), Some(4242));
        std::fs::write(&f, "not-a-pid").unwrap();
        assert!(read_pid(&f).is_err());
        write_pid(&f, 999_999).unwrap(); // surely not alive
        assert_eq!(alive_pid_in(&f), None);
        assert!(!f.exists(), "stale pid file must be removed");
    }

    /// nginx (`nginx: master process …`) and php-fpm (`php-fpm: master process (…)`) rewrite
    /// their process title on macOS, and `ps -o comm=` reports that title instead of the
    /// binary — so orphan adoption could never recognise a real daemon through `ps`.
    /// `proc_pidpath` reads the path the kernel recorded at exec time, which a rewritten
    /// title cannot hide. The perl fixture below rewrites its title exactly the same way.
    #[test]
    fn exe_of_sees_through_a_rewritten_process_title() {
        use std::os::unix::process::CommandExt;

        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("services/fake/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let perl = bin.join("perl");
        std::fs::copy("/usr/bin/perl", &perl).unwrap();
        crate::core::fsx::set_mode(&perl, 0o755).unwrap();
        // In the guard from the very first line: a failed assertion below used to leave the
        // `sleep 30` behind for half a minute (proven by running this test with a deliberate
        // `assert!(false)` and finding `fake: master process` still in `ps` three seconds
        // later). `ChildGuard::drop` also reaps it — this fixture's OS parent is the test
        // process itself, and `kill(pid, 0)` calls a zombie alive.
        let child = crate::process::testkit::ChildGuard(
            std::process::Command::new(&perl)
                .args(["-e", r#"$0 = "fake: master process"; sleep 30"#])
                .process_group(0)
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();

        // Give perl a moment to overwrite its argv area, then prove `ps` really is fooled.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline
            && exe_via_ps(pid).map(|p| p.ends_with("perl")).unwrap_or(true)
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let via_ps = exe_via_ps(pid).expect("ps reports something for a live process");
        assert!(
            !via_ps.starts_with(tmp.path()),
            "the old ps-based lookup must NOT have found the binary (that is the bug): {}",
            via_ps.display()
        );

        let exe = exe_of(pid).expect("proc_pidpath must resolve the real executable");
        assert_eq!(
            exe.canonicalize().unwrap(),
            perl.canonicalize().unwrap(),
            "exe_of must return the executable, not the process title"
        );
    }

    /// Review Minor 7: `kill(2)` reads 0 as "my own process group" and a `u32` above `i32::MAX`
    /// casts into the negative range, where -1 is "every process I may signal". `is_alive` used to
    /// answer "yes" for both, and `RealSignals::send` would have turned that same number into a
    /// `killpg` nobody meant. Such a number is not a process id, so it is refused as malformed.
    #[test]
    fn a_pid_no_process_can_have_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("x.pid");

        for impossible in ["0", "4294967295", "2147483648"] {
            std::fs::write(&f, impossible).unwrap();
            assert!(
                read_pid(&f).is_err(),
                "{impossible} is not a process id, it is a broadcast"
            );
            assert!(alive_pid_in(&f).is_none());
            assert!(!f.exists(), "and the file that claimed it is swept up");
        }
        assert!(!is_alive(0));
        assert!(!is_alive(u32::MAX));
        assert!(is_alive(std::process::id()), "a real one still answers");
    }

    #[test]
    fn alive_and_exe_of_a_real_process() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(is_alive(pid));
        let exe = exe_of(pid).expect("exe path");
        assert!(exe.ends_with("sleep"), "{}", exe.display());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(!is_alive(pid));
        assert!(exe_of(pid).is_none());
    }
}
