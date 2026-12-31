use super::*;
use crate::core::paths::Paths;
use std::path::{Path, PathBuf};

fn setup() -> (tempfile::TempDir, Paths, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let app_logs = tmp.path().join("applogs");
    std::fs::create_dir_all(&app_logs).unwrap();
    (tmp, paths, app_logs)
}

fn roots(paths: &Paths, app_logs: &Path) -> Vec<PathBuf> {
    vec![paths.logs(), app_logs.to_path_buf()]
}

fn c_path(path: &Path) -> Option<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).ok()
}

/// A FIFO at `path`, or `None` when the sandbox will not make one (then there is nothing to
/// prove and the test returns early).
fn make_fifo(path: &Path) -> Option<()> {
    let c = c_path(path)?;
    (unsafe { libc::mkfifo(c.as_ptr(), 0o644) } == 0).then_some(())
}

/// Holds a non-blocking reader **and** writer on a FIFO for as long as it lives.
///
/// Without them the test would not fail, it would *hang*: opening a FIFO for reading blocks
/// until a writer appears and opening it for writing blocks until a reader does — which is
/// exactly the harm being guarded against, and a useless way to observe it. With both ends
/// held open, the guarded code reaches its own `open` immediately and the assertion below is
/// about the check, not about timing.
struct FifoEnds(i32, i32);

impl FifoEnds {
    fn open(path: &Path) -> Option<Self> {
        let c = c_path(path)?;
        let reader = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if reader < 0 {
            return None;
        }
        let writer = unsafe { libc::open(c.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK) };
        if writer < 0 {
            unsafe { libc::close(reader) };
            return None;
        }
        Some(Self(reader, writer))
    }
}

impl Drop for FifoEnds {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.0);
            libc::close(self.1);
        }
    }
}

#[test]
fn a_fifo_is_refused_for_read_and_for_clear() {
    let (_tmp, paths, app_logs) = setup();
    // The shape that matters: a project's own `storage/logs/laravel.log` replaced by a pipe.
    let fifo = paths.logs().join("laravel.log");
    if make_fifo(&fifo).is_none() {
        return;
    }
    let Some(_ends) = FifoEnds::open(&fifo) else {
        return;
    };
    let rs = roots(&paths, &app_logs);

    for err in [
        read_log(&rs, &fifo, None, 1024).unwrap_err(),
        clear_log(&rs, &fifo).unwrap_err(),
    ] {
        assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
        assert!(
            err.message.contains("okunabilir bir dosya değil"),
            "{}",
            err.message
        );
    }
}

#[test]
fn a_directory_is_not_a_log_either() {
    let (_tmp, paths, app_logs) = setup();
    let dir = paths.logs().join("nginx");
    std::fs::create_dir_all(&dir).unwrap();
    let rs = roots(&paths, &app_logs);

    assert_eq!(
        read_log(&rs, &dir, None, 1024).unwrap_err().kind,
        crate::core::errors::ErrorKind::InvalidInput
    );
    assert_eq!(
        clear_log(&rs, &dir).unwrap_err().kind,
        crate::core::errors::ErrorKind::InvalidInput
    );
    assert!(dir.is_dir(), "the directory is left exactly as it was");
}

#[test]
fn a_symlinked_log_file_is_rejected_for_read_and_clear_and_its_target_is_untouched() {
    let (_tmp, paths, app_logs) = setup();
    let secret = paths.config().join("stackport.json");
    std::fs::create_dir_all(secret.parent().unwrap()).unwrap();
    std::fs::write(&secret, "{\"secret\":true}").unwrap();
    let evil = paths.logs().join("evil.log");
    std::os::unix::fs::symlink(&secret, &evil).unwrap();
    let rs = roots(&paths, &app_logs);

    let err = read_log(&rs, &evil, None, 1024).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    let err2 = clear_log(&rs, &evil).unwrap_err();
    assert_eq!(err2.kind, crate::core::errors::ErrorKind::InvalidInput);

    assert_eq!(
        std::fs::read_to_string(&secret).unwrap(),
        "{\"secret\":true}",
        "the symlink target must never be read or truncated"
    );
}

#[test]
fn a_dangling_symlink_is_rejected() {
    let (_tmp, paths, app_logs) = setup();
    let evil = paths.logs().join("dangling.log");
    std::os::unix::fs::symlink(paths.root().join("nope"), &evil).unwrap();
    let rs = roots(&paths, &app_logs);
    assert!(read_log(&rs, &evil, None, 1024).is_err());
}

#[test]
fn a_symlinked_directory_is_rejected() {
    let (tmp, paths, app_logs) = setup();
    let outside = tmp.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("x.log"), "secret data").unwrap();
    std::os::unix::fs::symlink(&outside, paths.logs().join("dir")).unwrap();
    let rs = roots(&paths, &app_logs);
    let candidate = paths.logs().join("dir").join("x.log");
    assert!(read_log(&rs, &candidate, None, 1024).is_err());
}

#[test]
fn a_sibling_directory_whose_name_merely_starts_with_logs_is_rejected() {
    let (_tmp, paths, app_logs) = setup();
    let sneaky = paths.root().join("logs-evil");
    std::fs::create_dir_all(&sneaky).unwrap();
    std::fs::write(sneaky.join("x.log"), "nope").unwrap();
    let rs = roots(&paths, &app_logs);
    assert!(read_log(&rs, &sneaky.join("x.log"), None, 1024).is_err());
}

#[test]
fn a_literal_dotdot_escape_is_rejected() {
    let (_tmp, paths, app_logs) = setup();
    std::fs::write(paths.config().join("stackport.json"), "{}").unwrap();
    let rs = roots(&paths, &app_logs);
    let escaped = paths.logs().join("../config/stackport.json");
    assert!(read_log(&rs, &escaped, None, 1024).is_err());
}

#[test]
fn a_not_yet_existing_log_under_a_real_subdirectory_is_allowed() {
    let (_tmp, paths, app_logs) = setup();
    std::fs::create_dir_all(paths.logs().join("nginx")).unwrap();
    let rs = roots(&paths, &app_logs);
    let chunk = read_log(&rs, &paths.logs().join("nginx/not-yet.log"), None, 1024).unwrap();
    assert_eq!(chunk.size, 0);
    assert!(chunk.text.is_empty());
}

#[test]
fn a_regular_file_in_the_app_log_dir_is_allowed_for_read_and_clear() {
    let (_tmp, paths, app_logs) = setup();
    let f = app_logs.join("stackport.log");
    std::fs::write(&f, "hello\n").unwrap();
    let rs = roots(&paths, &app_logs);
    let chunk = read_log(&rs, &f, None, 1024).unwrap();
    assert_eq!(chunk.text, "hello\n");
    clear_log(&rs, &f).unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "");
}

#[test]
fn a_relative_path_is_rejected() {
    let (_tmp, paths, app_logs) = setup();
    let rs = roots(&paths, &app_logs);
    assert!(read_log(&rs, Path::new("logs/nginx/error.log"), None, 1024).is_err());
}

/// The application log directory does not exist until `tauri-plugin-log` first writes to it, and
/// `services::logsources::resolve` hands that directory over as the source's only root. A root
/// that cannot be canonicalised used to be dropped silently, leaving the caller with none — so
/// every read of that source was refused as "not a StackPort log file".
#[test]
fn a_root_that_has_not_been_created_yet_still_confines() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Library/Logs/com.stackport.app");
    assert!(!root.exists());

    let confined =
        confine_log_path(&root.join("stackport.log"), std::slice::from_ref(&root)).unwrap();
    assert!(confined.ends_with("Library/Logs/com.stackport.app/stackport.log"));

    // …and it still refuses everything outside it.
    let outside = tmp.path().join("Library/Logs/other.app/stackport.log");
    assert!(confine_log_path(&outside, std::slice::from_ref(&root)).is_err());
    assert!(confine_log_path(&tmp.path().join("Library/Logs"), &[root]).is_err());
}
