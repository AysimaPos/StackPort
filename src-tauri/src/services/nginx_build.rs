//! Building nginx from source: the environment the phases run in, the exact `configure` flags,
//! and the download → extract → configure → make → install step list `NginxPackage::install_steps`
//! hands to the jobs drawer. Plus the one check that proves the result is usable anywhere: the
//! binary must link nothing but libSystem.
//!
//! Split out of `nginx.rs` (CLAUDE.md §4.1): that file is the package and the runtime — what
//! nginx *is* to StackPort — and this is how one gets made. `nginx.rs` re-exports everything
//! here, so every `services::nginx::{build_env, nginx_configure_args, BuildDirs, ...}` path keeps
//! resolving.
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::paths::Paths;
use crate::core::text::msg;
use crate::installer::manifest::VersionManifest;
use crate::installer::steps::{CommandPhase, InstallStep};
use crate::process::cmd::SYSTEM_PATH;
use crate::services::nginx::NGINX_ID;

/// No Homebrew on PATH: a build that picked up `/opt/homebrew/lib` would link against libraries
/// that are not there on any other machine — and `verify_static` is what catches it.
pub(super) const BUILD_PATH: &str = SYSTEM_PATH;

pub struct BuildDirs {
    pub openssl: String,
    pub pcre2: String,
    pub zlib: String,
}

/// Environment for the build phases: no Homebrew on PATH, a fixed deployment target.
pub fn build_env(home: &str) -> Vec<(String, String)> {
    vec![
        ("PATH".into(), BUILD_PATH.into()),
        ("HOME".into(), home.into()),
        ("LANG".into(), "C".into()),
        ("MACOSX_DEPLOYMENT_TARGET".into(), "14.0".into()),
    ]
}

/// The exact flags proven by scripts/build-nginx.sh (keep both in sync).
pub fn nginx_configure_args(prefix: &Path, dirs: &BuildDirs) -> Vec<String> {
    let p = prefix.display();
    vec![
        format!("--prefix={p}"),
        "--sbin-path=bin/nginx".into(),
        "--conf-path=conf/nginx.conf".into(),
        "--pid-path=run/nginx.pid".into(),
        "--error-log-path=logs/error.log".into(),
        "--http-log-path=logs/access.log".into(),
        "--http-client-body-temp-path=tmp/client_body".into(),
        "--http-proxy-temp-path=tmp/proxy".into(),
        "--http-fastcgi-temp-path=tmp/fastcgi".into(),
        "--http-uwsgi-temp-path=tmp/uwsgi".into(),
        "--http-scgi-temp-path=tmp/scgi".into(),
        format!("--with-pcre=../{}", dirs.pcre2),
        "--with-pcre-jit".into(),
        format!("--with-zlib=../{}", dirs.zlib),
        format!("--with-openssl=../{}", dirs.openssl),
        "--with-openssl-opt=no-apps no-docs no-tests no-legacy no-module".into(),
        "--with-http_ssl_module".into(),
        "--with-http_v2_module".into(),
        "--with-http_realip_module".into(),
        "--with-http_gzip_static_module".into(),
        "--with-http_gunzip_module".into(),
        "--with-http_stub_status_module".into(),
        "--with-http_sub_module".into(),
        "--with-threads".into(),
        "--with-cc-opt=-O2".into(),
    ]
}

fn ncpu() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

/// `otool -L` must list only libSystem: the binary has to keep working when the build inputs are gone.
pub(crate) fn verify_static(bin: &Path) -> AppResult<()> {
    verify_static_with(Path::new("/usr/bin/otool"), bin)
}

/// Like [`verify_static`], with the `otool` binary injectable so tests can point it at a fake.
pub(crate) fn verify_static_with(otool: &Path, bin: &Path) -> AppResult<()> {
    let out = Command::new(otool)
        .arg("-L")
        .arg(bin)
        .output()
        .map_err(|e| AppError::io(msg!("otool çalıştırılamadı", "otool could not be run"), e))?;
    if !out.status.success() {
        return Err(AppError::new(
            ErrorKind::BuildFailed,
            msg!(
                "otool çalıştırılamadı: derleme doğrulanamadı",
                "otool could not be run: the build could not be verified"
            ),
        )
        .details(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let foreign: Vec<&str> = text
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("/usr/lib/libSystem.B.dylib"))
        .collect();
    if foreign.is_empty() {
        Ok(())
    } else {
        Err(AppError::new(
            ErrorKind::BuildFailed,
            msg!(
                "Nginx derlemesi beklenmeyen dinamik bağımlılıklar içeriyor",
                "The Nginx build has unexpected dynamic dependencies"
            ),
        )
        .details(foreign.join("\n")))
    }
}

/// The manifest `build` keys [`install_steps`] looks up: nginx and its static dependencies.
pub(super) const SOURCES: [&str; 4] = ["nginx", "openssl", "pcre2", "zlib"];

/// The download → extract → configure → make → install list for one nginx version. Every source
/// archive is verified against the manifest's sha256 before it is opened (`InstallStep::Download`).
pub(super) fn install_steps(
    version: &VersionManifest,
    paths: &Paths,
) -> AppResult<Vec<InstallStep>> {
    let src = |key: &str| {
        version.build.get(key).cloned().ok_or_else(|| {
            AppError::internal(msg!(
                "Manifest'te bu sürüm için dosya yok",
                "The manifest has no file for this version"
            ))
            .details(format!("manifest: nginx build source missing: {key}"))
        })
    };
    let [nginx, openssl, pcre2, zlib] = SOURCES.map(src);
    let (nginx, openssl, pcre2, zlib) = (nginx?, openssl?, pcre2?, zlib?);
    let work = paths
        .tmp()
        .join("build")
        .join(format!("nginx-{}", version.version));
    let prefix = paths.service_dir(NGINX_ID, &version.version);
    let cache = paths.cache_downloads();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let env = build_env(&home);
    let mut steps = vec![
        InstallStep::RemovePaths {
            paths: vec![work.clone()],
        },
        InstallStep::CreateDirs {
            dirs: vec![work.clone(), cache.clone(), prefix.clone()],
        },
    ];
    for (label, s) in [
        ("nginx", &nginx),
        ("OpenSSL", &openssl),
        ("PCRE2", &pcre2),
        ("zlib", &zlib),
    ] {
        let archive = cache.join(s.file_name());
        steps.push(InstallStep::Download {
            label: msg!("{label} kaynak kodu", "{label} source code"),
            url: s.url.clone(),
            sha256: s.sha256.clone(),
            dest: archive.clone(),
        });
        steps.push(InstallStep::ExtractTarGz {
            archive,
            dest: work.clone(),
            strip_components: s.strip_components,
        });
    }
    let nginx_dir = work.join(&nginx.dir);
    let dirs = BuildDirs {
        openssl: openssl.dir.clone(),
        pcre2: pcre2.dir.clone(),
        zlib: zlib.dir.clone(),
    };
    steps.push(InstallStep::RunCommands {
        phases: vec![
            CommandPhase {
                label: msg!(
                    "Nginx yapılandırılıyor (configure)",
                    "Configuring Nginx (configure)"
                ),
                program: nginx_dir.join("configure"),
                args: nginx_configure_args(&prefix, &dirs),
                cwd: nginx_dir.clone(),
                env: env.clone(),
            },
            CommandPhase {
                label: msg!(
                    "Nginx derleniyor (make) — birkaç dakika sürer",
                    "Building Nginx (make), this takes a few minutes"
                ),
                program: PathBuf::from("/usr/bin/make"),
                args: vec!["-j".into(), ncpu().to_string()],
                cwd: nginx_dir.clone(),
                env: env.clone(),
            },
            CommandPhase {
                label: msg!(
                    "Nginx yükleniyor (make install)",
                    "Installing Nginx (make install)"
                ),
                program: PathBuf::from("/usr/bin/make"),
                args: vec!["install".into()],
                cwd: nginx_dir,
                env,
            },
        ],
    });
    steps.push(InstallStep::RemovePaths { paths: vec![work] });
    Ok(steps)
}
