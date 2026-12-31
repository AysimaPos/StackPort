//! Editing the user-owned `custom/http.conf` and validating candidate nginx settings.
//! Pipeline (spec §4.7): validate the candidate with `nginx -t` → back up → atomic write.
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::core::config::NginxSettings;
use crate::core::errors::AppResult;
use crate::core::fsx;
use crate::core::paths::Paths;
use crate::nginx::conf::{ensure_custom_http, https_layout, render_nginx_conf_at};
use crate::nginx::validate::{nginx_test_conf, validate_dir};

const KEEP_BACKUPS: usize = 5;

/// A file StackPort generates; shown read-only in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedFile {
    pub name: String,
    pub content: String,
}

pub fn custom_http_path(paths: &Paths) -> PathBuf {
    paths.nginx_config_dir().join("custom").join("http.conf")
}

fn backups_dir(paths: &Paths) -> PathBuf {
    paths.backups().join("nginx")
}

pub fn read_custom_http(paths: &Paths) -> AppResult<String> {
    let path = custom_http_path(paths);
    if path.exists() {
        fsx::read_string(&path)
    } else {
        Ok(String::new())
    }
}

/// Renders a throwaway nginx.conf (candidate settings, `custom_http` include) into `dir` and
/// runs `nginx -t` on it. The caller owns `dir` and removes it once done.
fn test_candidate(
    paths: &Paths,
    bin: &Path,
    settings: &NginxSettings,
    custom_http: &Path,
    dir: &Path,
) -> AppResult<String> {
    let conf = dir.join("nginx.conf");
    // Only whether the built-in certificate exists matters here — the candidate never renders
    // `https.port`/`.cert`/`.key`, so the port passed to `https_layout` is never observed.
    let https = https_layout(paths, 0).is_some();
    fsx::write_atomic_str(
        &conf,
        // The settings/custom-http validation always tests against the live site set.
        &render_nginx_conf_at(
            paths,
            settings,
            custom_http,
            &paths.nginx_sites_dir(),
            https,
        )?,
    )?;
    nginx_test_conf(paths, bin, &conf)
}

/// `nginx -t` for the form values, against the real `custom/http.conf` — created on the spot
/// with the standard header if this is the first validation before anything has ever rendered.
pub fn validate_settings(paths: &Paths, bin: &Path, settings: &NginxSettings) -> AppResult<String> {
    let custom_http = ensure_custom_http(paths)?;
    let dir = validate_dir(paths)?;
    let result = test_candidate(paths, bin, settings, &custom_http, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// `nginx -t` for a candidate `custom/http.conf` text, with the current form values.
pub fn validate_custom_http(
    paths: &Paths,
    bin: &Path,
    settings: &NginxSettings,
    text: &str,
) -> AppResult<String> {
    let dir = validate_dir(paths)?;
    let candidate = dir.join("http.conf");
    let result = fsx::write_atomic_str(&candidate, text)
        .and_then(|()| test_candidate(paths, bin, settings, &candidate, &dir));
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Validate → back up → atomic write. A rejected candidate changes nothing on disk.
pub fn save_custom_http(
    paths: &Paths,
    bin: &Path,
    settings: &NginxSettings,
    text: &str,
) -> AppResult<String> {
    let output = validate_custom_http(paths, bin, settings, text)?;
    let target = custom_http_path(paths);
    fsx::backup_file(&target, &backups_dir(paths), KEEP_BACKUPS)?;
    fsx::write_atomic_str(&target, text)?;
    Ok(output)
}

/// Read-only previews: `nginx.conf`, then `sites/*.conf` and `snippets/*.conf`, each sorted.
pub fn generated_files(paths: &Paths) -> AppResult<Vec<GeneratedFile>> {
    let conf = paths.nginx_config_dir();
    let mut out = Vec::new();
    let main = conf.join("nginx.conf");
    if main.exists() {
        out.push(GeneratedFile {
            name: "nginx.conf".into(),
            content: fsx::read_string(&main)?,
        });
    }
    for sub in ["sites", "snippets"] {
        let dir = conf.join(sub);
        let mut names: Vec<String> = match std::fs::read_dir(&dir) {
            Ok(entries) => entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".conf"))
                .collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        for name in names {
            out.push(GeneratedFile {
                name: format!("{sub}/{name}"),
                content: fsx::read_string(&dir.join(&name))?,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;
