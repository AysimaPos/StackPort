use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use std::sync::Arc;

fn ctx(root: &std::path::Path) -> RuntimeCtx {
    let paths = Paths::new(root);
    paths.ensure_layout().unwrap();
    RuntimeCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        paths,
    }
}

#[test]
fn spawn_spec_runs_fpm_in_the_foreground_with_our_ini() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let rt = PhpFpmRuntime {
        series: "8.4".into(),
        version: "8.4.24".into(),
        path: c.paths.service_dir("php", "8.4.24"),
    };
    let spec = rt.spawn_spec(&c).unwrap();
    assert!(spec.program.ends_with("services/php/8.4.24/sbin/php-fpm"));
    let args = spec.args.join(" ");
    assert!(args.starts_with("-F -y "), "{args}");
    assert!(args.contains(
        &c.paths
            .php_config_dir("8.4")
            .join("php-fpm.conf")
            .display()
            .to_string()
    ));
    assert!(args.contains(" -c ") && args.contains("php.ini"));
    assert!(spec
        .env
        .iter()
        .any(|(k, v)| k == "PHP_INI_SCAN_DIR" && v.ends_with("config/php/8.4/conf.d")));
    assert_eq!(spec.log_path, c.paths.service_out_log("php-8.4"));
    assert_eq!(rt.id(), "php-8.4");
    assert_eq!(
        rt.health(&c),
        crate::process::health::HealthCheck::UnixSocket(c.paths.php_sock("8.4"))
    );
    assert_eq!(
        rt.reload_signal(),
        Some(crate::process::signals::Signal::SIGUSR2)
    );
}

#[test]
fn preflight_requires_config_and_clears_a_dead_socket() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let rt = PhpFpmRuntime {
        series: "8.4".into(),
        version: "8.4.24".into(),
        path: c.paths.service_dir("php", "8.4.24"),
    };
    let err = rt.preflight(&c).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    // config present but binary is a fake that accepts -t
    let cfg = c.paths.php_config_dir("8.4");
    std::fs::create_dir_all(cfg.join("conf.d")).unwrap();
    std::fs::write(cfg.join("php-fpm.conf"), "[global]\n").unwrap();
    std::fs::write(cfg.join("php.ini"), "").unwrap();
    std::fs::create_dir_all(rt.path.join("sbin")).unwrap();
    std::fs::write(
        rt.path.join("sbin/php-fpm"),
        "#!/bin/sh\necho 'test is successful' >&2\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&rt.path.join("sbin/php-fpm"), 0o755).unwrap();
    let sock = c.paths.php_sock("8.4");
    std::fs::write(&sock, b"").unwrap(); // stale regular file standing in for a dead socket
    rt.preflight(&c).unwrap();
    assert!(!sock.exists(), "dead socket removed");
}

/// php-fpm writes its startup diagnostics — a socket it cannot bind, a pool value it
/// refuses — to the `[global] error_log` of the file it was handed, not to the stdout the
/// supervisor redirects. The path is **read back from the generated `php-fpm.conf`** rather
/// than rebuilt from `Paths`, because the file is the user's to edit: a rebuilt path would
/// silently tail a file nothing writes to as soon as they moved it.
///
/// `None` when the file cannot be read, has no `[global] error_log`, or names something that
/// is not a plain file (`syslog`, `/dev/stderr`) — `FailureLogs` then falls back to the
/// spawn log, which is exactly where php-fpm's output goes in those cases.
#[test]
fn the_php_fpm_runtime_names_the_pool_error_log_as_its_diagnostics_log() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let rt = PhpFpmRuntime {
        series: "8.4".into(),
        version: "8.4.24".into(),
        path: c.paths.service_dir("php", "8.4.24"),
    };
    assert_eq!(
        rt.diagnostics_log(&c),
        None,
        "no php-fpm.conf yet: nothing to name"
    );

    crate::php::ini::ensure_php_config(&c.paths, "8.4", None).unwrap();

    assert_eq!(
        rt.diagnostics_log(&c),
        Some(c.paths.php_log_dir("8.4").join("php-fpm.log")),
        "the generated conf's [global] error_log is what php-fpm really writes to"
    );

    // The file is the user's: a moved error_log is followed, not silently ignored.
    let moved = tmp.path().join("elsewhere/fpm.log");
    let conf = c.paths.php_config_dir("8.4").join("php-fpm.conf");
    let text = std::fs::read_to_string(&conf).unwrap();
    let text = text.replace(
        &c.paths
            .php_log_dir("8.4")
            .join("php-fpm.log")
            .display()
            .to_string(),
        &moved.display().to_string(),
    );
    std::fs::write(&conf, text).unwrap();
    assert_eq!(rt.diagnostics_log(&c), Some(moved));

    // `syslog` is not a file anything can tail.
    std::fs::write(&conf, "[global]\nerror_log = syslog\n").unwrap();
    assert_eq!(rt.diagnostics_log(&c), None);
}

/// php-fpm's own parser treats `;` as a comment marker anywhere on a line and takes the **last**
/// assignment when a key repeats, so a hand-edited `[global]` must be read its way — otherwise the
/// failure tail points at a path with a comment glued to it, or at the line php-fpm overrode
/// (fix round 1, M8).
#[test]
fn the_diagnostics_log_follows_php_fpms_own_reading_of_a_hand_edited_global() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let rt = PhpFpmRuntime {
        series: "8.4".into(),
        version: "8.4.24".into(),
        path: c.paths.service_dir("php", "8.4.24"),
    };
    let conf = c.paths.php_config_dir("8.4").join("php-fpm.conf");
    std::fs::create_dir_all(conf.parent().unwrap()).unwrap();

    std::fs::write(&conf, "[global]\nerror_log = /x/fpm.log ; eskisi\n").unwrap();
    assert_eq!(
        rt.diagnostics_log(&c),
        Some(std::path::PathBuf::from("/x/fpm.log")),
        "a trailing ; comment is not part of the path"
    );

    std::fs::write(
        &conf,
        "[global]\nerror_log = /x/first.log\nerror_log = /x/last.log\n\n[www]\nerror_log = /x/pool.log\n",
    )
    .unwrap();
    assert_eq!(
        rt.diagnostics_log(&c),
        Some(std::path::PathBuf::from("/x/last.log")),
        "php-fpm takes the last assignment, so the tail has to as well"
    );

    // A value that is nothing but a comment is no path at all.
    std::fs::write(&conf, "[global]\nerror_log = ; hiç\n").unwrap();
    assert_eq!(rt.diagnostics_log(&c), None);
}

/// The same check `preflight` ends with, on its own: a reload and an update ask it while the old
/// process still serves, so it must leave that process's socket alone.
#[test]
fn pre_reload_runs_the_new_binarys_check_and_nothing_else() {
    let tmp = tempfile::tempdir().unwrap();
    let c = ctx(tmp.path());
    let rt = PhpFpmRuntime {
        series: "8.4".into(),
        version: "8.4.24".into(),
        path: c.paths.service_dir("php", "8.4.24"),
    };
    let binary = rt.path.join("sbin/php-fpm");
    std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
    std::fs::write(&binary, "#!/bin/sh\necho 'unknown entry' >&2\nexit 78\n").unwrap();
    crate::core::fsx::set_mode(&binary, 0o755).unwrap();
    let sock = c.paths.php_sock("8.4");
    std::fs::write(&sock, b"").unwrap();

    let err = rt.pre_reload(&c).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.details.unwrap().contains("unknown entry"));
    assert!(sock.exists());
}
