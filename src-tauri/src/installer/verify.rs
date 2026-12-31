use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;

pub fn sha256_file(path: &Path) -> AppResult<String> {
    let mut file = std::fs::File::open(path).map_err(|e| {
        AppError::io(
            msg!("Açılamadı: {}", "Could not open: {}", path.display()),
            e,
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| AppError::io(msg!("Okuma hatası", "Read error"), e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// The one `ChecksumMismatch` in the crate. Both places that compare a digest — this module's
/// `verify_sha256` and the streaming download in `installer::steps` (which already has the
/// actual digest and must not re-read the file to get it) — build their error here, so the
/// message, the details and the hint cannot drift apart.
pub fn checksum_mismatch(name: &str, expected: &str, actual: &str) -> AppError {
    AppError::new(
        ErrorKind::ChecksumMismatch,
        msg!(
            "Dosya doğrulaması başarısız: {name}",
            "The file did not pass verification: {name}"
        ),
    )
    .details(msg!(
        "beklenen {expected}, bulunan {actual}",
        "expected {expected}, found {actual}"
    ))
    .hint(msg!(
        "Kaynak dosya değişmiş olabilir. Manifest güncellenmeli ya da 'Dosyadan kur' kullanılmalı.",
        "The source file may have changed. Update the manifest or use 'Install from file'."
    ))
}

pub fn verify_sha256(path: &Path, expected: &str) -> AppResult<()> {
    let actual = sha256_file(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Err(checksum_mismatch(&name, expected, &actual))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One construction of the mismatch error, so the `verify_sha256` path and the streaming
    /// download in `installer::steps` can no longer word it, hint at it or detail it
    /// differently — they used to carry two hand-copied `AppError::new(…)` chains.
    #[test]
    fn checksum_mismatch_carries_the_name_in_the_message_and_both_digests_in_the_details() {
        let err = checksum_mismatch("php-8.4.24.tar.gz", "aa", "bb");
        assert_eq!(err.kind, ErrorKind::ChecksumMismatch);
        assert_eq!(
            err.message,
            "Dosya doğrulaması başarısız: php-8.4.24.tar.gz"
        );
        assert_eq!(err.details.as_deref(), Some("beklenen aa, bulunan bb"));
        assert!(
            err.hint.as_deref().is_some_and(|h| h.contains("Manifest")),
            "{:?}",
            err.hint
        );
    }

    #[test]
    fn hashes_file_contents() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.bin");
        std::fs::write(&f, b"abc").unwrap();
        assert_eq!(
            sha256_file(&f).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(verify_sha256(
            &f,
            "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
        )
        .is_ok());
        let err = verify_sha256(&f, "00").unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::ChecksumMismatch);
        assert!(err.details.unwrap().contains("ba7816bf"));
    }
}
