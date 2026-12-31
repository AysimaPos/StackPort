use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::{msg, Text};

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Apple Silicon Mac OS X) StackPort/0.1";

/// How many redirects one request may follow (GitHub releases take two).
const MAX_REDIRECTS: usize = 10;

/// HTTPS, or plain HTTP to the loopback interface only (a test server on this machine).
pub(super) fn is_trusted_transport(url: &reqwest::Url) -> bool {
    let loopback = matches!(
        url.host_str(),
        Some("127.0.0.1" | "localhost" | "::1" | "[::1]")
    );
    url.scheme() == "https" || (url.scheme() == "http" && loopback)
}

/// reqwest's own policy follows a redirect from https to http without a word; here every hop has
/// to satisfy the rule the first address did.
fn redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if is_trusted_transport(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("redirected to an address that is not HTTPS")
        }
    })
}

pub fn http_client() -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(redirect_policy())
        .connect_timeout(Duration::from_secs(20))
        // No overall timeout: a 60 MB PHP archive may legitimately take minutes. A stalled
        // socket is caught by the read timeout instead.
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| {
            AppError::internal(msg!(
                "HTTP istemcisi oluşturulamadı: {e}",
                "The HTTP client could not be created: {e}"
            ))
        })
}

#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
    /// Which attempt of [`DOWNLOAD_ATTEMPTS`] produced this report (1-based). A retry streams the
    /// body from the start, so `downloaded` restarts with it; the caller needs to know that so its
    /// percentage restarts too instead of running backwards.
    pub attempt: u32,
}

/// How many times a connect-level failure is retried before the job fails.
pub const DOWNLOAD_ATTEMPTS: u32 = 3;

/// Sleep before attempt n (1-based): 1 s, 3 s. Public so the test can assert the schedule.
pub fn backoff_for(attempt: u32) -> Duration {
    match attempt {
        1 => Duration::from_secs(1),
        _ => Duration::from_secs(3),
    }
}

/// A dropped connection deserves another try; a 404, a full disk or a cancellation does not —
/// retrying those only makes the user wait three times for the same answer.
enum Failure {
    Dropped(AppError),
    Final(AppError),
}

impl From<AppError> for Failure {
    fn from(e: AppError) -> Self {
        Failure::Final(e)
    }
}

fn dropped(message: Text, cause: reqwest::Error) -> Failure {
    Failure::Dropped(AppError::new(ErrorKind::DownloadFailed, message).details(cause.to_string()))
}

fn cancelled() -> AppError {
    AppError::new(
        ErrorKind::Cancelled,
        msg!("İndirme iptal edildi", "The download was cancelled"),
    )
}

/// The error the user finally sees once every attempt has failed: the last attempt's own
/// `details`, how many tries it took, and the one thing they can act on.
fn exhausted(mut e: AppError, attempts: u32) -> AppError {
    e.details = Some(match e.details.take() {
        Some(d) => format!("{d} ({attempts} attempts)").into(),
        None => format!("({attempts} attempts)").into(),
    });
    e.hint = Some(msg!(
        "Bağlantını kontrol edip tekrar dene.",
        "Check your connection and try again."
    ));
    e
}

/// Streams `url` into `dest` (via `dest.part`), hashing on the fly. Returns the sha256 hex digest.
/// A connection that drops is retried [`DOWNLOAD_ATTEMPTS`] times with [`backoff_for`] in between;
/// everything else fails on the spot.
pub async fn download_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    cancel: &CancellationToken,
    mut on_progress: impl FnMut(Progress),
) -> AppResult<String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|e| {
            AppError::io(
                msg!(
                    "İndirme klasörü oluşturulamadı",
                    "The download folder could not be created"
                ),
                e,
            )
        })?;
    }
    // A 0-byte file is never a valid archive: it is what a killed or out-of-space run leaves
    // behind, and `steps.rs` would carry it forward as a cache entry that then fails
    // verification. Drop it before anything else touches it.
    if matches!(tokio::fs::metadata(dest).await, Ok(m) if m.is_file() && m.len() == 0) {
        let _ = tokio::fs::remove_file(dest).await;
    }
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let mut attempt: u32 = 1;
    loop {
        match stream_to(client, url, &part, cancel, attempt, &mut on_progress).await {
            Ok(sha) => {
                tokio::fs::rename(&part, dest).await.map_err(|e| {
                    AppError::io(
                        msg!(
                            "İndirilen dosya taşınamadı",
                            "The downloaded file could not be moved"
                        ),
                        e,
                    )
                })?;
                return Ok(sha);
            }
            Err(failure) => {
                // Never resumed: the hash is computed over the stream, so a retry starts clean.
                let _ = tokio::fs::remove_file(&part).await;
                let e = match failure {
                    Failure::Dropped(e) => e,
                    Failure::Final(e) => return Err(e),
                };
                if attempt >= DOWNLOAD_ATTEMPTS {
                    return Err(exhausted(e, DOWNLOAD_ATTEMPTS));
                }
                log::warn!("download attempt {attempt}/{DOWNLOAD_ATTEMPTS} of {url} failed: {e}");
                tokio::select! {
                    _ = cancel.cancelled() => {
                        return Err(cancelled())
                    }
                    _ = tokio::time::sleep(backoff_for(attempt)) => {}
                }
                attempt += 1;
            }
        }
    }
}

async fn stream_to(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    cancel: &CancellationToken,
    attempt: u32,
    on_progress: &mut impl FnMut(Progress),
) -> Result<String, Failure> {
    let mut response = client.get(url).send().await.map_err(|e| {
        dropped(
            msg!(
                "İndirme başlatılamadı: {url}",
                "The download could not start: {url}"
            ),
            e,
        )
    })?;
    if !response.status().is_success() {
        return Err(AppError::new(
            ErrorKind::DownloadFailed,
            msg!(
                "Sunucu {} döndürdü: {url}",
                "The server returned {}: {url}",
                response.status().as_u16()
            ),
        )
        .into());
    }
    let total = response.content_length();
    let mut file = tokio::fs::File::create(part).await.map_err(|e| {
        AppError::io(
            msg!(
                "İndirme dosyası oluşturulamadı",
                "The download file could not be created"
            ),
            e,
        )
    })?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(cancelled().into());
        }
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(cancelled().into()),
            chunk = response.chunk() => chunk.map_err(|e| {
                dropped(msg!("İndirme kesildi", "The download was cut off"), e)
            })?,
        };
        let Some(bytes) = chunk else { break };
        hasher.update(&bytes);
        file.write_all(&bytes).await.map_err(|e| {
            AppError::io(
                msg!("İndirme yazılamadı", "The download could not be written"),
                e,
            )
        })?;
        downloaded += bytes.len() as u64;
        on_progress(Progress {
            downloaded,
            total,
            attempt,
        });
    }
    file.flush().await.map_err(|e| {
        AppError::io(
            msg!(
                "İndirme tamamlanamadı",
                "The download could not be finished"
            ),
            e,
        )
    })?;
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
#[path = "download_retry_tests.rs"]
mod retry_tests;
#[cfg(test)]
#[path = "download_tests.rs"]
mod tests;
