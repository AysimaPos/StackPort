use super::*;
use crate::process::testkit::ChildGuard;
use std::path::PathBuf;

#[test]
fn pgrep_output_becomes_pids() {
    let out =
        "442 /Applications/StackPort/services/nginx/1.30.5/bin/nginx -p /Applications/StackPort/\n\
               1568 /Applications/StackPort/services/php/8.4.24/sbin/php-fpm -F\n";
    assert_eq!(parse_pgrep_pids(out), vec![442, 1568]);
    assert!(parse_pgrep_pids("").is_empty());
    assert!(parse_pgrep_pids("not a pid line\n").is_empty());
}

/// With PATH integration on — the state the doctor itself pushes for — a CLI the user starts in
/// Terminal really does run out of `<root>/services/`, and `pgrep -fl "<root>/services/"` really
/// does match its command line. Offering a one-click SIGTERM for it would kill the user's queue
/// worker or dev server.
#[test]
fn a_php_cli_started_through_the_shims_is_not_an_orphan() {
    // `php artisan queue:work`: argv[0] is the shim's target under `services/`.
    let php = Path::new("/Applications/StackPort/services/php/8.4.24/bin/php");
    assert!(
        !is_supervised_daemon(php),
        "the user's queue worker is not ours to stop"
    );
    for cli in [
        "node",
        "npm",
        "npx",
        "corepack",
        "composer",
        "mysql",
        "mysqladmin",
    ] {
        let exe = PathBuf::from(format!("/Applications/StackPort/services/x/1.0/bin/{cli}"));
        assert!(!is_supervised_daemon(&exe), "{cli}");
    }
    assert!(!is_supervised_daemon(Path::new(
        "/Applications/StackPort/services"
    )));
}

#[test]
fn a_supervised_daemon_binary_outside_the_supervisor_is_an_orphan() {
    for exe in [
        "/Applications/StackPort/services/nginx/1.30.5/sbin/nginx",
        "/Applications/StackPort/services/php/8.4.24/sbin/php-fpm",
        "/Applications/StackPort/services/mysql/8.4.6/bin/mysqld",
    ] {
        assert!(is_supervised_daemon(Path::new(exe)), "{exe}");
    }
}

// --- Plan 07, Task 3 --------------------------------------------------------------------------

use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::services::registry::Registry;
use crate::services::runtime::runtime_instances;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::Arc;

/// Plants an installed package version whose `marker` file is the binary the package looks for.
fn installed(paths: &Paths, id: &str, version: &str, marker: &str) {
    let dir = paths.service_dir(id, version);
    std::fs::create_dir_all(dir.join(marker).parent().unwrap()).unwrap();
    std::fs::write(dir.join(marker), b"").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
}

/// How to install one registry package: the version to plant, and the file its own `installed()`
/// looks for under `services/<id>/<version>/`.
///
/// The test below **fails on a package this table does not know**, which is the whole point
/// (review I3): a Redis added to the registry cannot slip past by simply not being installed by a
/// hand-picked fixture.
fn fixture_for(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "cacert" => Some(("2026.09.09", "cacert.pem")),
        "php" => Some(("8.4.24", "sbin/php-fpm")),
        "nginx" => Some(("1.30.5", "bin/nginx")),
        "mysql" => Some(("8.4.11", "bin/mysqld")),
        "phpmyadmin" => Some(("5.2.2", "index.php")),
        "composer" => Some(("2.8.12", "composer.phar")),
        "node" => Some(("22.9.0", "bin/node")),
        _ => None,
    }
}

/// The hand-kept copy of this list in `doctor/facts` is exactly how a daemon added later (Redis,
/// Mailpit) would silently drop out of the orphan sweep: it would run out of `<root>/services/`,
/// `pgrep` would find it, and this filter would throw it away again. The list therefore lives next
/// to the table that registers the runtimes — and this test drives its fixture from the **package
/// registry**, so every package StackPort can install is on disk before the runtimes are asked for.
/// A new package fails it twice over: once here for the missing fixture, and once below if the
/// runtime it registers spawns a binary the list does not name.
#[test]
fn the_supervised_daemon_list_names_every_binary_the_registry_can_spawn() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let registry = Registry::default_registry();
    for pkg in registry.all() {
        let (version, marker) = fixture_for(pkg.id()).unwrap_or_else(|| {
            panic!(
                "the registry lists `{}`, which this fixture cannot install yet — add it to \
                 `fixture_for`, and if it registers a runtime, add its daemon binary to \
                 SUPERVISED_DAEMON_BINARIES",
                pkg.id()
            )
        });
        installed(&paths, pkg.id(), version, marker);
        assert!(
            !pkg.installed(&paths).is_empty(),
            "the fixture for `{}` does not satisfy its own `installed()`",
            pkg.id()
        );
    }
    let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
    let ctx = RuntimeCtx {
        paths: paths.clone(),
        config,
    };

    let registered = runtime_instances(&paths);

    assert!(
        !registered.is_empty(),
        "a root with every package installed registers runtimes"
    );
    for rt in registered {
        let program = rt.spawn_spec(&ctx).expect("a spawn spec").program;
        let name = program.file_name().unwrap().to_str().unwrap().to_string();
        assert!(
            is_supervised_daemon(&program),
            "{} spawns {name}, which the sweep would ignore",
            rt.id()
        );
    }
}

/// Plants a long-running executable at `<root>/services/<rel>/<name>`.
///
/// macOS AMFI SIGKILLs a bare copy of `/bin/sleep` the moment it execs: the copy still carries
/// Apple's signature, which no longer matches where the file now lives. `codesign --force -s -`
/// turns it back into an ordinary user binary; it writes only this temp file and never touches
/// the keychain (same fixture as `doctor::fixes`'s tests).
fn plant_binary(paths: &Paths, rel: &str, name: &str) -> std::path::PathBuf {
    let dir = paths.services().join(rel);
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join(name);
    std::fs::copy("/bin/sleep", &exe).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let signed = Command::new("/usr/bin/codesign")
        .args(["--force", "-s", "-"])
        .arg(&exe)
        .status()
        .expect("codesign should be runnable");
    assert!(signed.success(), "ad-hoc signing the planted binary failed");
    exe
}

/// The uninstall's stop step has to see the processes the supervisor never adopted — a php-fpm
/// left over from a previous session still holds its socket, and deleting the binaries out from
/// under it leaves a daemon nobody can stop through the app.
#[test]
fn the_orphan_sweep_finds_a_daemon_the_supervisor_never_adopted() {
    use crate::process::cmd::fake::{ok, FakeRunner};

    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let exe = plant_binary(&paths, "php/8.4.24/sbin", "php-fpm");
    let child = ChildGuard(Command::new(&exe).arg("300").spawn().unwrap());
    let pid = child.0.id();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let runner = FakeRunner::new(vec![ok(&format!("{pid} {} 300\n", exe.display()))]);

    let found = sweep_orphans(&paths, &runner);

    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].pid, pid);
    assert!(found[0].exe.ends_with("sbin/php-fpm"), "{found:?}");
}
