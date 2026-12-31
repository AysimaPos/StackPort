use super::install_tests::{ctx, install_fake};
use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::services::traits::Package;
use std::sync::Arc;

#[test]
fn series_and_detection() {
    assert_eq!(mysql_series("8.4.11"), "8.4");
    assert_eq!(mysql_series("9.7.0"), "9.7");
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    assert!(installed_mysql(&paths).is_none());
}

// --- Plan 07 Task 4 ------------------------------------------------------------------

/// Item 5: `runtime_instances` must start the series the user chose, not whichever one
/// happens to sort newest. The choice itself is made here, by `pick_active` /
/// `installed_mysql_for`; `services/runtime.rs` only has to ask with the configured value
/// (Task 3's item 14b writes that line and its supervisor-side tests).
#[test]
fn installed_mysql_for_picks_the_active_series_when_two_are_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    install_fake(&paths, &c, "8.4.11", "8.4");
    install_fake(&paths, &c, "9.1.0", "9.1");

    assert_eq!(
        installed_mysql_for(&paths, Some("8.4")).unwrap().version,
        "8.4.11"
    );
    assert_eq!(
        installed_mysql_for(&paths, Some("9.1")).unwrap().version,
        "9.1.0"
    );
    // No preference at all: the newest installed one.
    assert_eq!(installed_mysql(&paths).unwrap().version, "9.1.0");
    // An empty setting is "unset", not a series named "".
    assert_eq!(
        installed_mysql_for(&paths, Some("")).unwrap().version,
        "9.1.0"
    );
}

#[test]
fn an_active_version_naming_an_uninstalled_series_falls_back_to_the_newest() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    install_fake(&paths, &c, "8.4.11", "8.4");

    assert_eq!(
        installed_mysql_for(&paths, Some("9.9")).unwrap().version,
        "8.4.11",
        "a stale active_version must not leave the runtime with nothing to start"
    );
    // A poisoned series never selects a path either.
    assert!(installed_mysql_for(&paths, Some("../8.4")).is_some_and(|v| v.version == "8.4.11"));
    // Nothing installed at all is still None.
    let empty = tempfile::tempdir().unwrap();
    assert!(installed_mysql_for(&Paths::new(empty.path()), Some("8.4")).is_none());
}

/// Item 6: uninstalling the patch version a series' `my.cnf` names leaves `basedir`
/// pointing at a directory that is gone — and mysqld then refuses to start with an error
/// nobody connects to the uninstall they did last week.
#[test]
fn basedir_is_rewritten_to_the_active_version_after_an_uninstall() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    let v10 = install_fake(&paths, &c, "8.4.10", "8.4");
    let v11 = install_fake(&paths, &c, "8.4.11", "8.4");
    let cnf = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert!(
        cnf.contains(&format!("basedir = {}", v11.path.display())),
        "fixture sanity — the newest install owns basedir: {cnf}"
    );

    MysqlPackage.uninstall(&v11, &c, false).unwrap();

    let cnf = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert!(
        cnf.contains(&format!("basedir = {}", v10.path.display())),
        "basedir must follow the version that is still installed: {cnf}"
    );
    assert!(
        !cnf.contains(&format!("basedir = {}", v11.path.display())),
        "{cnf}"
    );
    // The rewrite went through the validated-save pipeline, so the previous file was kept.
    let backups: Vec<_> = std::fs::read_dir(paths.backups().join("mysql").join("8.4"))
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(!backups.is_empty(), "a backup was rotated before the write");
}

/// Item 6's edge case: a my.cnf the user deleted (or a series that never had one) must not
/// turn an uninstall into an error, and the settings form still opens on the defaults.
#[test]
fn a_missing_my_cnf_leaves_the_settings_form_empty_rather_than_erroring() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let c = ctx(&paths);
    let v10 = install_fake(&paths, &c, "8.4.10", "8.4");
    let v11 = install_fake(&paths, &c, "8.4.11", "8.4");
    std::fs::remove_file(paths.mysql_cnf("8.4")).unwrap();

    MysqlPackage.uninstall(&v11, &c, false).unwrap();

    assert!(!paths.mysql_cnf("8.4").exists(), "nothing was conjured up");
    assert!(v10.path.exists());
    let text = crate::mysql::editing::read_cnf(&paths, "8.4").unwrap_or_default();
    assert_eq!(
        crate::mysql::cnf::read_settings(&text, Some("8.4")),
        crate::mysql::cnf::MysqlSettings::default()
    );
}

/// Triage row 30 is a php-fpm/nginx problem (Task 7): MySQL already names the log mysqld
/// really writes to, and this assertion is here so nobody "fixes" it along with them.
#[test]
fn the_mysql_runtime_already_names_mysql_error_log_as_its_diagnostics_log() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let rt = crate::core::state::RuntimeCtx {
        paths: paths.clone(),
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
    };
    let runtime = crate::services::mysqld::MysqlRuntime {
        series: "8.4".into(),
        version: "8.4.11".into(),
        path: paths.service_dir("mysql", "8.4.11"),
    };
    assert_eq!(
        crate::services::runtime::Runtime::diagnostics_log(&runtime, &rt),
        Some(paths.mysql_error_log())
    );
}
