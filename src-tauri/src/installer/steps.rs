use std::path::PathBuf;
use std::sync::Arc;

use crate::core::config::ConfigStore;
use crate::core::errors::{AppError, AppResult};
use crate::core::fsx;
use crate::core::jobs::JobHandle;
use crate::core::paths::Paths;
use crate::core::text::{msg, Text};
use crate::installer::download::{download_file, Progress};
use crate::installer::extract::{extract_tar_gz, extract_zip};
use crate::installer::manifest::Manifest;
use crate::installer::quarantine::strip_quarantine;
use crate::installer::verify::verify_sha256;
use crate::process::exec::{run_streaming, ExecSpec};

#[derive(Debug, Clone)]
pub struct CommandPhase {
    pub label: Text,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub enum InstallStep {
    Download {
        label: Text,
        url: String,
        sha256: String,
        dest: PathBuf,
    },
    ExtractTarGz {
        archive: PathBuf,
        dest: PathBuf,
        strip_components: usize,
    },
    ExtractZip {
        archive: PathBuf,
        dest: PathBuf,
        strip_components: usize,
    },
    CopyFile {
        src: PathBuf,
        dest: PathBuf,
        mode: u32,
    },
    StripQuarantine {
        path: PathBuf,
    },
    CreateDirs {
        dirs: Vec<PathBuf>,
    },
    RemovePaths {
        paths: Vec<PathBuf>,
    },
    RunCommands {
        phases: Vec<CommandPhase>,
    },
}

#[derive(Clone)]
pub struct InstallCtx {
    pub paths: Paths,
    pub config: Arc<ConfigStore>,
    pub manifest: Arc<Manifest>,
    pub http: reqwest::Client,
}

/// Percent reporting across download attempts. A retry streams the body again from zero, so the
/// tracker restarts with it — otherwise the job bar would sit at the percentage a dropped attempt
/// reached and then jump backwards without explanation.
#[derive(Default)]
struct PercentTracker {
    attempt: u32,
    last: u8,
}

impl PercentTracker {
    /// `Some((pct, restarted))` when the whole percent moved. `restarted` is true on the first
    /// report of a *later* attempt, which is the moment worth saying out loud in the job log.
    fn step(&mut self, progress: &Progress, total: u64) -> Option<(u8, bool)> {
        let restarted = self.attempt != 0 && progress.attempt != self.attempt;
        if progress.attempt != self.attempt {
            self.attempt = progress.attempt;
            self.last = u8::MAX;
        }
        percent_step(progress.downloaded, total, &mut self.last).map(|pct| (pct, restarted))
    }
}

/// Integer percent of `downloaded`/`total`, or `None` when it has not moved since `last`.
/// Keeps a download to at most 101 progress events instead of one per network chunk.
fn percent_step(downloaded: u64, total: u64, last: &mut u8) -> Option<u8> {
    let pct = ((downloaded as f64 / total as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    (pct != *last).then(|| {
        *last = pct;
        pct
    })
}

fn name_of(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub async fn run_install_steps(
    steps: &[InstallStep],
    ctx: &InstallCtx,
    job: &JobHandle,
) -> AppResult<()> {
    let total = steps.len().max(1) as f32;
    for (index, step) in steps.iter().enumerate() {
        job.check_cancelled()?;
        let base = index as f32 / total;
        match step {
            InstallStep::Download {
                label,
                url,
                sha256,
                dest,
            } => {
                if dest.exists() && verify_sha256(dest, sha256).is_ok() {
                    job.log(msg!(
                        "Önbellekten kullanılıyor: {}",
                        "Using the cached copy: {}",
                        name_of(dest)
                    ));
                    continue;
                }
                job.log(msg!("İndiriliyor: {url}", "Downloading: {url}"));
                let label = label.clone();
                // One `job:update` per network chunk would flood the webview, so report only
                // when the whole percent changes — and restart the count when a dropped
                // connection restarts the body.
                let mut pct_tracker = PercentTracker::default();
                let actual = download_file(&ctx.http, url, dest, &job.cancel_token(), |p| {
                    if let Some(t) = p.total.filter(|t| *t > 0) {
                        if let Some((pct, restarted)) = pct_tracker.step(&p, t) {
                            if restarted {
                                job.log(msg!(
                                    "Bağlantı koptu, yeniden deneniyor ({}/{})",
                                    "The connection was lost, trying again ({}/{})",
                                    p.attempt,
                                    crate::installer::download::DOWNLOAD_ATTEMPTS
                                ));
                            }
                            let frac = p.downloaded as f32 / t as f32;
                            job.progress(
                                base + frac / total,
                                msg!(
                                    "{label} indiriliyor (%{pct})",
                                    "Downloading {label} ({pct}%)"
                                ),
                            );
                        }
                    }
                })
                .await?;
                if !actual.eq_ignore_ascii_case(sha256) {
                    let _ = fsx::remove_if_exists(dest);
                    return Err(crate::installer::verify::checksum_mismatch(
                        &name_of(dest),
                        sha256,
                        &actual,
                    ));
                }
                job.log(msg!("Doğrulandı (sha256)", "Verified (sha256)"));
            }
            InstallStep::ExtractTarGz {
                archive,
                dest,
                strip_components,
            } => {
                job.progress(
                    base,
                    msg!("Açılıyor: {}", "Unpacking: {}", name_of(archive)),
                );
                let (a, d, s) = (archive.clone(), dest.clone(), *strip_components);
                tokio::task::spawn_blocking(move || extract_tar_gz(&a, &d, s))
                    .await
                    .map_err(|e| AppError::internal(e.to_string()))??;
            }
            InstallStep::ExtractZip {
                archive,
                dest,
                strip_components,
            } => {
                job.progress(
                    base,
                    msg!("Açılıyor: {}", "Unpacking: {}", name_of(archive)),
                );
                let (a, d, s) = (archive.clone(), dest.clone(), *strip_components);
                tokio::task::spawn_blocking(move || extract_zip(&a, &d, s))
                    .await
                    .map_err(|e| AppError::internal(e.to_string()))??;
            }
            InstallStep::CopyFile { src, dest, mode } => {
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(src, dest).map_err(|e| {
                    AppError::io(
                        msg!("Kopyalanamadı: {}", "Could not copy: {}", name_of(src)),
                        e,
                    )
                })?;
                fsx::set_mode(dest, *mode)?;
            }
            InstallStep::StripQuarantine { path } => strip_quarantine(path)?,
            InstallStep::CreateDirs { dirs } => {
                for dir in dirs {
                    std::fs::create_dir_all(dir).map_err(|e| {
                        AppError::io(
                            msg!(
                                "Klasör oluşturulamadı: {}",
                                "Could not create the folder: {}",
                                dir.display()
                            ),
                            e,
                        )
                    })?;
                }
            }
            InstallStep::RemovePaths { paths } => {
                for p in paths {
                    if p.is_dir() {
                        fsx::remove_dir_if_exists(p)?;
                    } else {
                        fsx::remove_if_exists(p)?;
                    }
                }
            }
            InstallStep::RunCommands { phases } => {
                let n = phases.len().max(1) as f32;
                for (i, phase) in phases.iter().enumerate() {
                    job.check_cancelled()?;
                    job.progress(base + (i as f32 / n) / total, phase.label.clone());
                    job.log(format!("▶ {}", phase.label));
                    let spec = ExecSpec {
                        program: phase.program.clone(),
                        args: phase.args.clone(),
                        cwd: phase.cwd.clone(),
                        env: phase.env.clone(),
                        clear_env: true,
                    };
                    run_streaming(&spec, job).await?;
                }
            }
        }
    }
    job.progress(1.0, msg!("Tamamlandı", "Done"));
    Ok(())
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
