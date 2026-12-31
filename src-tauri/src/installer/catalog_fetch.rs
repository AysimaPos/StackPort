//! Getting the online catalog's bytes: which address, over which transport, and how many of them.
//! What they mean and whether they are adopted is `catalog.rs`'s business.

use std::time::Duration;

use super::download::is_trusted_transport;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;

/// Default catalog URL: the copy of `resources/manifest.json` published in a public repository of
/// its own, because the app asks without credentials and the source repository is private. When it
/// cannot be reached the fetch fails cleanly and the bundled/cached manifest stays active.
pub const DEFAULT_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/AysimaPos/stackport-guncelleme/main/manifest.json";

/// Environment override for the catalog URL (a mirror, a local test server during development).
const MANIFEST_URL_ENV: &str = "STACKPORT_MANIFEST_URL";

/// A manifest is a few tens of kilobytes; anything past 1 MiB is not a manifest we asked for.
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;

/// How long one catalog request may take in total (connect + headers + 1 MiB body).
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// The configured catalog URL: the env override when it is a valid HTTPS URL, else the default.
pub fn manifest_url() -> String {
    resolve_manifest_url(std::env::var(MANIFEST_URL_ENV).ok()).unwrap_or_else(|e| {
        log::warn!("ignoring STACKPORT_MANIFEST_URL: {:?}", e.details);
        DEFAULT_MANIFEST_URL.to_string()
    })
}

/// Testable half of [`manifest_url`]: `None`/blank picks the default, a non-HTTPS override is
/// an error (never silently followed).
pub(crate) fn resolve_manifest_url(raw: Option<String>) -> AppResult<String> {
    let Some(raw) = raw else {
        return Ok(DEFAULT_MANIFEST_URL.to_string());
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_MANIFEST_URL.to_string());
    }
    check_url(trimmed)?;
    Ok(trimmed.to_string())
}

/// HTTPS, or plain HTTP only to the loopback interface (local test servers); no userinfo.
fn check_url(url: &str) -> AppResult<reqwest::Url> {
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        AppError::invalid(msg!(
            "Katalog adresi geçersiz",
            "The catalog address is not valid"
        ))
        .details(e.to_string())
    })?;
    if !is_trusted_transport(&parsed) {
        return Err(AppError::invalid(msg!(
            "Katalog adresi HTTPS olmalı",
            "The catalog address must be HTTPS"
        ))
        .hint(msg!(
            "Güncelleme adresi https:// ile başlamalı",
            "The update address must start with https://"
        )));
    }
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::invalid(msg!(
            "Katalog adresi geçersiz",
            "The catalog address is not valid"
        )));
    }
    Ok(parsed)
}

/// The body behind `url`, bounded to [`MAX_MANIFEST_BYTES`].
pub(super) async fn fetch(http: &reqwest::Client, url: &str) -> AppResult<Vec<u8>> {
    let response = http
        .get(check_url(url)?)
        .header(reqwest::header::ACCEPT, "application/json")
        .timeout(FETCH_TIMEOUT)
        .send()
        .await
        .map_err(|e| {
            AppError::new(
                ErrorKind::DownloadFailed,
                msg!(
                    "Katalog sunucusuna ulaşılamadı",
                    "The catalog server could not be reached"
                ),
            )
            .hint(msg!(
                "İnternet bağlantını kontrol edip tekrar dene; mevcut katalog çalışmaya devam eder",
                "Check your internet connection and try again; the current catalog keeps working"
            ))
            .details(e.to_string())
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::new(
            ErrorKind::DownloadFailed,
            msg!(
                "Katalog güncellenemedi (HTTP {status})",
                "The catalog could not be updated (HTTP {status})"
            ),
        )
        .hint(msg!(
            "Sunucu yeni katalog sunmuyor; mevcut katalog çalışmaya devam eder",
            "The server offers no new catalog; the current catalog keeps working"
        ))
        .details(format!("GET {url} -> {status}")));
    }
    read_bounded(response).await
}

/// Streams the body chunk by chunk, stopping the moment it grows past the cap.
async fn read_bounded(mut response: reqwest::Response) -> AppResult<Vec<u8>> {
    if let Some(len) = response.content_length() {
        if len > MAX_MANIFEST_BYTES as u64 {
            return Err(too_large(len));
        }
    }
    let mut body =
        Vec::with_capacity(response.content_length().unwrap_or(0).min(64 * 1024) as usize);
    loop {
        let chunk = response.chunk().await.map_err(|e| {
            AppError::new(
                ErrorKind::DownloadFailed,
                msg!("Katalog okunamadı", "The catalog could not be read"),
            )
            .hint(msg!(
                "İndirme yarıda kaldı; tekrar dene",
                "The download was cut off; try again"
            ))
            .details(e.to_string())
        })?;
        let Some(chunk) = chunk else { break };
        if body.len() + chunk.len() > MAX_MANIFEST_BYTES {
            return Err(too_large((body.len() + chunk.len()) as u64));
        }
        body.extend_from_slice(&chunk);
    }
    if body.is_empty() {
        return Err(AppError::new(
            ErrorKind::InvalidInput,
            msg!("Katalog dosyası boş", "The catalog file is empty"),
        )
        .hint(msg!(
            "Sunucudaki manifest.json bozuk; mevcut katalog çalışmaya devam eder",
            "The manifest.json on the server is broken; the current catalog keeps working"
        )));
    }
    Ok(body)
}

fn too_large(bytes: u64) -> AppError {
    AppError::new(
        ErrorKind::DownloadFailed,
        msg!(
            "Katalog dosyası çok büyük ({bytes} bayt)",
            "The catalog file is too large ({bytes} bytes)"
        ),
    )
    .hint(msg!(
        "Sınır 1 MB; mevcut katalog çalışmaya devam eder",
        "The limit is 1 MB; the current catalog keeps working"
    ))
}
