//! Login-keychain trust for the local CA via `security add-trusted-cert`/`verify-cert` (Plan 04, Task 6).
use std::path::{Path, PathBuf};
use std::time::Duration;

use x509_parser::certificate::X509Certificate;
use x509_parser::pem::Pem;
use x509_parser::x509::AttributeTypeAndValue;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::home;
use crate::core::text::{msg, Text};
use crate::process::cmd::{CmdOutput, CommandRunner};

const SECURITY_BIN: &str = "/usr/bin/security";
/// `verify-cert` and `find-certificate` are quick, read-only lookups.
const READ_TIMEOUT: Duration = Duration::from_secs(20);
/// `add-trusted-cert`/`delete-certificate` block on macOS's own authentication dialog.
const TRUST_TIMEOUT: Duration = Duration::from_secs(300);

/// The user's login keychain. Never the admin/system domain (`-d`) — StackPort runs without root.
pub fn login_keychain() -> PathBuf {
    home().join("Library/Keychains/login.keychain-db")
}

fn keychain_arg() -> String {
    login_keychain().to_string_lossy().into_owned()
}

fn security(runner: &dyn CommandRunner, args: &[&str], timeout: Duration) -> AppResult<CmdOutput> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    runner.run(SECURITY_BIN, &args, None, timeout)
}

/// `true` iff the leaf validates against the CA for the `ssl` policy through the login keychain's
/// trust settings. No `-r` — that flag would check the CA file itself and bypass the keychain.
pub fn is_trusted(
    runner: &dyn CommandRunner,
    leaf_pem: &Path,
    ca_pem: &Path,
    name: &str,
) -> AppResult<bool> {
    let leaf = leaf_pem.to_string_lossy().into_owned();
    let ca = ca_pem.to_string_lossy().into_owned();
    let out = security(
        runner,
        &[
            "verify-cert",
            "-c",
            leaf.as_str(),
            "-c",
            ca.as_str(),
            "-p",
            "ssl",
            "-n",
            name,
        ],
        READ_TIMEOUT,
    )?;
    Ok(out.success())
}

/// Adds the CA to the login keychain's user trust settings. macOS shows its own authentication
/// dialog for this — StackPort never sees a password, only whether the dialog was cancelled.
pub fn trust(runner: &dyn CommandRunner, ca_pem: &Path) -> AppResult<()> {
    let keychain = keychain_arg();
    let ca = ca_pem.to_string_lossy().into_owned();
    let out = security(
        runner,
        &[
            "add-trusted-cert",
            "-r",
            "trustRoot",
            "-p",
            "ssl",
            "-k",
            keychain.as_str(),
            ca.as_str(),
        ],
        TRUST_TIMEOUT,
    )?;
    if out.success() {
        Ok(())
    } else {
        Err(classify_security_failure(
            out,
            msg!(
                "CA keychain'e eklenemedi",
                "The CA could not be added to the keychain"
            ),
        ))
    }
}

/// The fingerprints of StackPort's **own** CAs in the login keychain. Empty when there are none
/// — `find-certificate` exits 0 either way.
///
/// `-c` is a case-insensitive **substring** match on the label, so what the command returns is a
/// set of candidates, not an answer: "My StackPort Local CA Backup" matches just as well. `-p`
/// makes it print each candidate's PEM next to its hashes, and every block is parsed and checked
/// here (see [`is_stackport_ca`]) before its fingerprint is handed out. Callers use this list to
/// decide what to delete, so a certificate that only looks like ours must never survive it.
pub fn keychain_fingerprints(runner: &dyn CommandRunner) -> AppResult<Vec<String>> {
    let keychain = keychain_arg();
    let out = security(
        runner,
        &[
            "find-certificate",
            "-c",
            super::ca::CA_COMMON_NAME,
            "-a",
            "-Z",
            "-p",
            keychain.as_str(),
        ],
        READ_TIMEOUT,
    )?;
    Ok(stackport_ca_fingerprints(&out.stdout))
}

/// Exactly StackPort's own root: the one common name and the one organization it writes, issued
/// by itself, and a CA. A leaf, a differently-organised namesake or a certificate that merely
/// carries the phrase in its label fails at least one of these.
fn is_stackport_ca(cert: &X509Certificate) -> bool {
    only_value(cert.subject().iter_common_name()) == Some(super::ca::CA_COMMON_NAME)
        && only_value(cert.subject().iter_organization()) == Some(super::ca::CA_ORGANIZATION)
        && cert.issuer().as_raw() == cert.subject().as_raw()
        && cert.is_ca()
}

/// The single value of a distinguished-name attribute — `None` when there is none, more than
/// one, or one that is not a readable string. An identity check must not pass just because one
/// of several common names happens to match.
fn only_value<'a, 'b>(
    mut values: impl Iterator<Item = &'a AttributeTypeAndValue<'b>>,
) -> Option<&'b str>
where
    'b: 'a,
{
    let first = values.next()?;
    values
        .next()
        .is_none()
        .then(|| first.as_str().ok())
        .flatten()
}

/// The certificates in a `-Z -p` listing that really are StackPort CAs, by fingerprint.
///
/// A block that cannot be read is logged and skipped, never turned into an error: one damaged
/// entry in the keychain must not hide every other anchor from the caller.
fn stackport_ca_fingerprints(stdout: &str) -> Vec<String> {
    let printed = parse_sha256_fingerprints(stdout);
    let mut kept = Vec::new();
    for (index, block) in Pem::iter_from_buffer(stdout.as_bytes()).enumerate() {
        let pem = match block {
            Ok(pem) => pem,
            Err(e) => {
                log::warn!("ssl: keychain listing block {index} is not readable PEM: {e}");
                continue;
            }
        };
        let cert = match pem.parse_x509() {
            Ok(cert) => cert,
            Err(e) => {
                log::warn!("ssl: keychain listing block {index} is not a certificate: {e}");
                continue;
            }
        };
        if !is_stackport_ca(&cert) {
            continue;
        }
        let fingerprint = super::ca::fingerprint_of_der(&pem.contents);
        // Nothing `security` did not print itself may reach `delete-certificate`. If the two
        // ever disagreed about the form of a fingerprint, StackPort deletes nothing.
        if printed.iter().any(|p| p.eq_ignore_ascii_case(&fingerprint)) {
            kept.push(fingerprint);
        } else {
            log::warn!(
                "ssl: keychain listing block {index} hashes to {fingerprint}, which the keychain did not print; skipped"
            );
        }
    }
    kept
}

fn parse_sha256_fingerprints(stdout: &str) -> Vec<String> {
    const PREFIX: &str = "SHA-256 hash: ";
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix(PREFIX))
        .map(|hash| hash.trim().to_string())
        .collect()
}

/// Deletes a certificate and its trust settings by fingerprint, but only when
/// [`keychain_fingerprints`] lists it — so the only thing that can ever be deleted is a
/// certificate this module parsed and recognised as StackPort's own CA, and a CA that is
/// already gone costs no (dialog-prompting) call. `fingerprint` may be in any case: it is
/// matched case-insensitively against that filtered listing, and the listing's own spelling —
/// not the caller's — is what gets passed to `-Z`.
pub fn untrust(runner: &dyn CommandRunner, fingerprint: &str) -> AppResult<()> {
    let Some(actual) = keychain_fingerprints(runner)?
        .into_iter()
        .find(|f| f.eq_ignore_ascii_case(fingerprint))
    else {
        return Ok(());
    };
    let keychain = keychain_arg();
    let out = security(
        runner,
        &[
            "delete-certificate",
            "-Z",
            actual.as_str(),
            "-t",
            keychain.as_str(),
        ],
        TRUST_TIMEOUT,
    )?;
    if out.success() {
        Ok(())
    } else {
        Err(classify_security_failure(
            out,
            msg!(
                "CA keychain'den kaldırılamadı",
                "The CA could not be removed from the keychain"
            ),
        ))
    }
}

/// `security`'s only user-recoverable failure is a cancelled authentication dialog; everything
/// else is unexpected and keeps its stderr for the log.
fn classify_security_failure(out: CmdOutput, message: Text) -> AppError {
    if out.stderr.to_lowercase().contains("cancel") {
        AppError::new(
            ErrorKind::Cancelled,
            msg!(
                "Keychain güven adımı iptal edildi",
                "The keychain trust step was cancelled"
            ),
        )
        .hint(msg!(
            "CA güvenilmeden siteler HTTPS'te uyarı verir; SSL sayfasından yeniden deneyebilirsin",
            "Sites show a warning over HTTPS until the CA is trusted; you can try again on the \
             SSL page"
        ))
    } else {
        AppError::new(ErrorKind::ProcessFailed, message).details(out.stderr)
    }
}

#[cfg(test)]
#[path = "keychain_tests.rs"]
mod tests;
