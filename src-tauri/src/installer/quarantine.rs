use std::path::Path;
use std::process::Command;

use crate::core::errors::AppResult;

/// Removes Gatekeeper attributes recursively. Missing attributes are not an error.
/// Any other failure (the `xattr` binary could not be spawned, or it exited non-zero
/// for a reason other than "attribute absent") is logged as a warning rather than
/// propagated: a partial strip should not block the install, but it must be
/// diagnosable instead of silently swallowed.
pub fn strip_quarantine(path: &Path) -> AppResult<()> {
    for attr in ["com.apple.quarantine", "com.apple.provenance"] {
        match Command::new("/usr/bin/xattr")
            .args(["-rd", attr])
            .arg(path)
            .output()
        {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let stderr = stderr.trim();
                // A missing attribute is expected and not worth logging; anything
                // else (permission denied, read-only volume, ...) is a real problem.
                if !stderr.contains("No such xattr") {
                    log::warn!(
                        "xattr -rd {attr} {} failed ({}): {stderr}",
                        path.display(),
                        output.status
                    );
                }
            }
            Err(e) => {
                log::warn!("failed to spawn xattr -rd {attr} {}: {e}", path.display());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_when_no_attributes_present() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("plain.txt");
        std::fs::write(&f, b"hi").unwrap();
        assert!(strip_quarantine(&f).is_ok());
    }

    #[test]
    fn removes_quarantine_attribute() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("quarantined.txt");
        std::fs::write(&f, b"hi").unwrap();
        let set = Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine", "0081;00000000;Safari;"])
            .arg(&f)
            .status()
            .unwrap();
        assert!(
            set.success(),
            "test setup: could not set com.apple.quarantine"
        );

        assert!(strip_quarantine(&f).is_ok());

        let check = Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&f)
            .output()
            .unwrap();
        assert!(
            !check.status.success(),
            "com.apple.quarantine should be gone after strip_quarantine"
        );
    }
}
