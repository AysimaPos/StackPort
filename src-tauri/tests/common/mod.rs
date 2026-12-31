//! What the six real-binary suites all need.
//!
//! Each suite is its own `--test` binary, so before this module every one of them carried its
//! own copy of the same three things: the `STACKPORT_IT=1` guard, the `cache/downloads` symlink
//! into the shared persistent download folder, and an `install` that drives a real install job
//! to completion. Five byte-identical copies of `install` is five places to edit when
//! `install_package` grows a parameter.
//!
//! **No ports live here.** Each suite binds ports of its own (18080/18443, 18081/18444,
//! 18082/18445, 18083/18446, 13307) so two of them can run at the same time; a helper that
//! picked one would silently put them back on top of each other.
#![allow(dead_code)] // not every suite uses every helper; each is its own crate

use std::path::Path;
use std::time::Duration;

use stackport_lib::core::jobs::JobStatus;
use stackport_lib::core::paths::Paths;
use stackport_lib::core::state::AppState;
use stackport_lib::installer::install::install_package;

/// Where every suite keeps its downloads between runs, so a second run hits the cache instead of
/// pulling PHP, MySQL, nginx's sources and the CA bundle over the network again.
pub const DOWNLOAD_CACHE: &str = "Library/Caches/stackport-it-downloads";

/// Whether the real-binary suites should actually run. Each test body returns immediately after
/// printing a note when this is false, so the suite still compiles and still reports its tests.
pub fn it_enabled() -> bool {
    if std::env::var("STACKPORT_IT").as_deref() == Ok("1") {
        return true;
    }
    eprintln!("STACKPORT_IT=1 not set; skipping");
    false
}

/// Replaces `paths.cache_downloads()` with a symlink to the persistent shared folder.
pub fn link_download_cache(paths: &Paths) {
    let persistent = stackport_lib::core::paths::home().join(DOWNLOAD_CACHE);
    std::fs::create_dir_all(&persistent).unwrap();
    std::fs::remove_dir(paths.cache_downloads()).unwrap();
    std::os::unix::fs::symlink(&persistent, paths.cache_downloads()).unwrap();
}

/// A laid-out root under `dir/root`, sharing the download cache.
pub fn prepared_root(dir: &Path) -> Paths {
    let paths = Paths::new(dir.join("root"));
    paths.ensure_layout().unwrap();
    link_download_cache(&paths);
    paths
}

/// Runs a real install job to completion and fails with its whole log if it did not succeed.
/// Half an hour, because building nginx from source on an M1 is minutes, not seconds.
pub async fn install(state: &AppState, id: &str, version: &str) {
    let job = install_package(state, id, version).expect("install job");
    let info = state
        .jobs
        .wait(&job, Duration::from_secs(1800))
        .await
        .expect("job");
    assert_eq!(
        info.status,
        JobStatus::Succeeded,
        "{id} {version}: {:?}\n{}",
        info.error,
        info.log
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Writes `text` to `path`, creating its parent directories.
pub fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("{}: {e}", parent.display()));
    }
    // Named, because the panic location is always this line whichever call site failed.
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}
