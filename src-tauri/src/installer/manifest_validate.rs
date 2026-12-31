//! What a manifest must satisfy before it is trusted. Split out of `manifest.rs`, which keeps the
//! model and its lookups.

use super::manifest::Manifest;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::{msg, Text};

impl Manifest {
    /// Checks a manifest before it is trusted — the bundled file passes, a remote one must.
    ///
    /// Everything a remote manifest feeds into a filesystem path, a download or a build comes
    /// out of an untrusted document: the version becomes a directory name (`services/<id>/<v>`),
    /// the URL's last segment becomes a cache file name, and the build `dir` is the top-level
    /// folder extracted from a source tarball. Each is held to a token alphabet that admits no
    /// path separator, no `..` and no leading dot; every download URL must be HTTPS, and every
    /// checksum must be a full 64-hex sha256.
    pub fn validate(&self) -> AppResult<()> {
        if self.version != 1 {
            return Err(invalid_manifest(msg!(
                "desteklenmeyen şema sürümü: {}",
                "unsupported schema version: {}",
                self.version
            )));
        }
        if self.packages.is_empty() {
            return Err(invalid_manifest(msg!(
                "paket listesi boş",
                "the package list is empty"
            )));
        }
        for (id, pkg) in &self.packages {
            if !is_token(id, 32, false) {
                return Err(invalid_manifest(msg!(
                    "geçersiz paket kimliği: {id}",
                    "invalid package id: {id}"
                )));
            }
            let name = pkg.name.trim();
            if name.is_empty() || name.chars().count() > 80 {
                return Err(invalid_manifest(msg!(
                    "geçersiz paket adı: {id}",
                    "invalid package name: {id}"
                )));
            }
            if pkg.versions.is_empty() {
                return Err(invalid_manifest(msg!(
                    "{id}: sürüm listesi boş",
                    "{id}: the version list is empty"
                )));
            }
            let mut seen = std::collections::BTreeSet::new();
            let mut defaults = 0usize;
            for v in &pkg.versions {
                if !is_token(&v.version, 64, true) {
                    return Err(invalid_manifest(msg!(
                        "{id}: geçersiz sürüm: {}",
                        "{id}: invalid version: {}",
                        v.version
                    )));
                }
                if !seen.insert(v.version.as_str()) {
                    return Err(invalid_manifest(msg!(
                        "{id}: sürüm iki kez listelenmiş: {}",
                        "{id}: a version is listed twice: {}",
                        v.version
                    )));
                }
                if let Some(series) = &v.series {
                    if !is_token(series, 32, false) || !is_series_of(series, &v.version) {
                        return Err(invalid_manifest(msg!(
                            "{id} {}: geçersiz seri: {series}",
                            "{id} {}: invalid series: {series}",
                            v.version
                        )));
                    }
                }
                if v.default {
                    defaults += 1;
                }
                if v.assets.is_empty() && v.build.is_empty() {
                    return Err(invalid_manifest(msg!(
                        "{id} {}: ne indirme ne derleme kaynağı var",
                        "{id} {}: neither a download nor a build source",
                        v.version
                    )));
                }
                for (key, asset) in &v.assets {
                    if !is_token(key, 32, false) {
                        return Err(invalid_manifest(msg!(
                            "{id} {}: geçersiz varlık anahtarı: {key}",
                            "{id} {}: invalid asset key: {key}",
                            v.version
                        )));
                    }
                    validate_shape(
                        id,
                        &v.version,
                        msg!("varlık", "asset"),
                        &asset.url,
                        asset.strip_components,
                        None,
                    )?;
                    validate_sha(&asset.sha256, id, &v.version, key)?;
                    if matches!(asset.size, Some(0)) {
                        return Err(invalid_manifest(msg!(
                            "{id} {} {key}: boyut sıfır olamaz",
                            "{id} {} {key}: the size cannot be zero",
                            v.version
                        )));
                    }
                }
                for (key, src) in &v.build {
                    if !is_token(key, 32, false) {
                        return Err(invalid_manifest(msg!(
                            "{id} {}: geçersiz derleme anahtarı: {key}",
                            "{id} {}: invalid build key: {key}",
                            v.version
                        )));
                    }
                    validate_shape(
                        id,
                        &v.version,
                        msg!("derleme", "build source"),
                        &src.url,
                        src.strip_components,
                        Some(&src.dir),
                    )?;
                    validate_sha(&src.sha256, id, &v.version, key)?;
                }
            }
            if defaults > 1 {
                return Err(invalid_manifest(msg!(
                    "{id}: birden fazla varsayılan sürüm işaretli",
                    "{id}: more than one default version"
                )));
            }
        }
        Ok(())
    }
}

/// Longest `stripComponents` a manifest may ask for; deeper than this an archive would be
/// stripped down to nothing or to levels the install steps never expect.
const MAX_STRIP_COMPONENTS: usize = 8;

pub(super) fn invalid_manifest(detail: impl Into<Text>) -> AppError {
    let detail = detail.into();
    AppError::new(
        ErrorKind::InvalidInput,
        msg!("Katalog dosyası geçersiz", "The catalog file is not valid"),
    )
    .hint(msg!(
        "Güncelleme adresindeki manifest.json bozuk; şimdilik mevcut katalog kullanılıyor",
        "The manifest.json at the update address is broken; the current catalog is used for now"
    ))
    .details(detail)
}

/// Token alphabet for everything that becomes a path segment: no `/`, no `\`, no `..`, no NUL,
/// and no leading dot — a lone `.` would name the parent folder itself.
fn is_token(raw: &str, max: usize, allow_plus: bool) -> bool {
    !raw.is_empty()
        && !raw.starts_with('.')
        && raw.len() <= max
        && !raw.contains("..")
        && raw.chars().all(|c| {
            matches!(c, 'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '_' | '-')
                || (allow_plus && c == '+')
        })
}

/// `8.4` is a series of `8.4.28`; `8.3`, `8.40` and `8.4.28.1` are not.
fn is_series_of(series: &str, version: &str) -> bool {
    version
        .strip_prefix(series)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn validate_sha(sha: &str, id: &str, version: &str, key: &str) -> AppResult<()> {
    if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(invalid_manifest(msg!(
            "{id} {version} {key}: sha256 64 haneli onaltılık olmalı",
            "{id} {version} {key}: sha256 must be 64 hexadecimal digits"
        )))
    }
}

fn validate_shape(
    id: &str,
    version: &str,
    what: Text,
    url: &str,
    strip_components: usize,
    dir: Option<&str>,
) -> AppResult<()> {
    if url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid_manifest(msg!(
            "{id} {version}: {what} adresi geçersiz",
            "{id} {version}: the address of the {what} is not valid"
        )));
    }
    let parsed = reqwest::Url::parse(url).map_err(|e| {
        invalid_manifest(msg!(
            "{id} {version}: {what} adresi çözülemedi: {e}",
            "{id} {version}: the address of the {what} could not be parsed: {e}"
        ))
    })?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return Err(invalid_manifest(msg!(
            "{id} {version}: {what} adresi HTTPS olmalı",
            "{id} {version}: the address of the {what} must be HTTPS"
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(invalid_manifest(msg!(
            "{id} {version}: {what} adresinde kullanıcı bilgisi olamaz",
            "{id} {version}: the address of the {what} cannot hold user information"
        )));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(invalid_manifest(msg!(
            "{id} {version}: {what} adresinde sorgu ya da çapa olamaz",
            "{id} {version}: the address of the {what} cannot hold a query or a fragment"
        )));
    }
    let file = parsed.path().rsplit('/').next().unwrap_or("");
    if !is_token(file, 128, true) {
        return Err(invalid_manifest(msg!(
            "{id} {version}: {what} dosya adı güvenli değil: {file}",
            "{id} {version}: the file name of the {what} is not safe: {file}"
        )));
    }
    if strip_components > MAX_STRIP_COMPONENTS {
        return Err(invalid_manifest(msg!(
            "{id} {version}: stripComponents en fazla {MAX_STRIP_COMPONENTS} olabilir",
            "{id} {version}: stripComponents can be at most {MAX_STRIP_COMPONENTS}"
        )));
    }
    if let Some(dir) = dir {
        if !is_token(dir, 128, true) {
            return Err(invalid_manifest(msg!(
                "{id} {version}: derleme klasörü güvenli değil: {dir}",
                "{id} {version}: the build folder is not safe: {dir}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "manifest_validate_tests.rs"]
mod tests;
