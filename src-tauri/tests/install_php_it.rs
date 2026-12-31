//! Headless end-to-end verification of the real PHP install pipeline (Task 18a).
//!
//! Exercises `install_package` / `uninstall_package` exactly as the Tauri commands do, but
//! without a Tauri runtime: a plain `AppState` built directly over a temporary root (no
//! `bootstrap_runtime`, no pointer file, nothing under `/Applications` or
//! `~/Library/Application Support`). Downloads real PHP binaries (~70 MB total) and the curl
//! CA bundle from the internet, so it only runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test install_php_it \
//!     -- --ignored --nocapture
//! ```
//!
//! Without `STACKPORT_IT=1` the test body returns immediately after printing a note; the
//! `#[ignore]` attribute also keeps a plain `cargo test` from running it at all (it is
//! reported as ignored).

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::events::NullSink;
use stackport_lib::core::jobs::{JobInfo, JobStatus};
use stackport_lib::core::paths::Paths;
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::download::http_client;
use stackport_lib::installer::install::install_package;
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::installer::remove::uninstall_package;
use stackport_lib::services::cacert::DROPIN_NAME;
use stackport_lib::services::registry::Registry;
use stackport_lib::services::traits::INSTALLED_MARKER;

mod common;
use common::it_enabled;

const JOB_TIMEOUT: Duration = Duration::from_secs(600);

struct CapturedOutput {
    stdout: String,
}

/// Runs `bin` with `args` to completion, printing what it produced (visible under
/// `--nocapture`), and panics with the full stdout/stderr if it does not exit successfully.
fn run_ok(bin: &Path, args: &[&str]) -> CapturedOutput {
    let result = Command::new(bin)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn {}: {e}", bin.display()));
    let stdout = String::from_utf8_lossy(&result.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
    println!(
        "$ {} {args:?}\nstdout: {stdout}\nstderr: {stderr}",
        bin.display()
    );
    assert!(
        result.status.success(),
        "{} {args:?} exited {:?}\nstdout: {stdout}\nstderr: {stderr}",
        bin.display(),
        result.status
    );
    CapturedOutput { stdout }
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Waits for job `id` to finish; on anything but `Succeeded`, prints the full job log (and
/// error, if any) before panicking, so the failure is diagnosable from `--nocapture` output.
async fn wait_for_success(state: &AppState, id: &str, label: &str) -> JobInfo {
    let info = state
        .jobs
        .wait(id, JOB_TIMEOUT)
        .await
        .unwrap_or_else(|| panic!("{label}: job {id} vanished from the job manager"));
    if info.status != JobStatus::Succeeded {
        eprintln!("--- {label}: job log ({:?}) ---", info.status);
        for line in &info.log {
            eprintln!("{line}");
        }
        if let Some(err) = &info.error {
            eprintln!("error: [{:?}] {}", err.kind, err.message);
        }
        panic!(
            "{label}: expected JobStatus::Succeeded, got {:?}",
            info.status
        );
    }
    println!("{label}: succeeded ({} log lines)", info.log.len());
    for line in &info.log {
        println!("  {line}");
    }
    info
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn install_php_pipeline_end_to_end() {
    if !it_enabled() {
        return;
    }

    let tmp = tempfile::tempdir().expect("create tempdir");
    // Canonicalize so every path we compute matches what PHP itself reports: macOS's
    // $TMPDIR lives under the /var -> /private/var symlink, and without this our expected
    // strings could disagree with a realpath'd php_ini_loaded_file().
    let root = tmp
        .path()
        .canonicalize()
        .expect("canonicalize tempdir root");

    let paths = Paths::new(&root);
    paths.ensure_layout().expect("ensure_layout");
    let config = Arc::new(ConfigStore::load_or_default(&paths).expect("load_or_default"));
    let manifest = Arc::new(Manifest::bundled().expect("Manifest::bundled"));
    let registry = Arc::new(Registry::default_registry());
    let http = http_client().expect("http_client");
    let sink = Arc::new(NullSink);

    let state = AppState::new(sink, manifest.clone(), registry, http);
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config: config.clone(),
    });

    // --- install cacert (default version) ---
    let cacert_version = manifest
        .package("cacert")
        .expect("cacert package in bundled manifest")
        .versions
        .iter()
        .find(|v| v.default)
        .expect("cacert has a default version in the manifest")
        .version
        .clone();
    println!("=== installing cacert {cacert_version} ===");
    let job_id =
        install_package(&state, "cacert", &cacert_version).expect("install_package(cacert)");
    wait_for_success(&state, &job_id, "cacert install").await;

    // --- install php 8.4.28 ---
    println!("=== installing php 8.4.28 ===");
    let job_id = install_package(&state, "php", "8.4.28").expect("install_package(php, 8.4.28)");
    wait_for_success(&state, &job_id, "php 8.4.28 install").await;

    // --- on-disk layout ---
    let php84_dir = paths.service_dir("php", "8.4.28");
    let php_cli = php84_dir.join("bin/php");
    let php_fpm = php84_dir.join("sbin/php-fpm");
    assert!(php_cli.is_file(), "missing {}", php_cli.display());
    assert!(php_fpm.is_file(), "missing {}", php_fpm.display());
    assert!(
        is_executable(&php_cli),
        "not executable: {}",
        php_cli.display()
    );
    assert!(
        is_executable(&php_fpm),
        "not executable: {}",
        php_fpm.display()
    );

    assert!(
        php84_dir.join(INSTALLED_MARKER).is_file(),
        "missing completion marker in {}",
        php84_dir.display()
    );

    let cfg84 = paths.php_config_dir("8.4");
    for name in [
        "php.ini",
        "php.ini.default",
        "php-fpm.conf",
        "php-fpm.conf.default",
    ] {
        let p = cfg84.join(name);
        assert!(p.is_file(), "missing {}", p.display());
    }
    assert!(
        cfg84.join("conf.d").is_dir(),
        "missing {}/conf.d",
        cfg84.display()
    );

    let shim84 = paths.bin().join("php84");
    let shim_default = paths.bin().join("php");
    assert!(shim84.is_file(), "missing {}", shim84.display());
    assert!(
        is_executable(&shim84),
        "not executable: {}",
        shim84.display()
    );
    assert!(shim_default.is_file(), "missing {}", shim_default.display());
    assert!(
        is_executable(&shim_default),
        "not executable: {}",
        shim_default.display()
    );

    let app_config = config.get();
    assert_eq!(
        app_config.default_php.as_deref(),
        Some("8.4"),
        "default_php not set to 8.4 after install"
    );
    assert!(
        app_config
            .services
            .get("php-8.4")
            .map(|s| s.autostart)
            .unwrap_or(false),
        "services[\"php-8.4\"].autostart is not true"
    );

    let cacert_bundle = paths
        .service_dir("cacert", &cacert_version)
        .join("cacert.pem");
    assert!(
        cacert_bundle.is_file(),
        "missing {}",
        cacert_bundle.display()
    );
    let ini_contents = std::fs::read_to_string(cfg84.join("php.ini")).expect("read php.ini");
    let cainfo_line = ini_contents
        .lines()
        .find(|l| l.trim_start().starts_with("curl.cainfo"))
        .unwrap_or_else(|| panic!("php.ini has no curl.cainfo line:\n{ini_contents}"));
    assert!(
        cainfo_line.contains(&cacert_bundle.display().to_string()),
        "curl.cainfo does not point at the installed cacert bundle: {cainfo_line}"
    );
    println!("php.ini curl.cainfo line: {cainfo_line}");

    // The conf.d drop-in is what makes the CA bundle stick no matter which package was
    // installed first, so php.ini alone is not enough to call this done.
    let dropin = cfg84.join("conf.d").join(DROPIN_NAME);
    let dropin_contents = std::fs::read_to_string(&dropin)
        .unwrap_or_else(|e| panic!("read {}: {e}", dropin.display()));
    println!("{}:\n{dropin_contents}", dropin.display());
    for key in ["curl.cainfo", "openssl.cafile"] {
        assert!(
            dropin_contents.contains(&format!("{key} = {}", cacert_bundle.display())),
            "{} does not set {key} to the installed bundle:\n{dropin_contents}",
            dropin.display()
        );
    }

    // --- run the real binaries ---
    let v84 = run_ok(&shim84, &["-v"]);
    assert!(
        v84.stdout.starts_with("PHP 8.4.28"),
        "unexpected `php84 -v` output: {}",
        v84.stdout
    );
    // Item 7: the file assertions above say what php.ini and the drop-in *contain*; this says
    // what PHP itself, having parsed them, actually reports — the only form of the claim that
    // survives a scan-dir that is not read or a drop-in that is shadowed.
    let cainfo = run_ok(&shim84, &["-r", r#"echo ini_get("curl.cainfo");"#]);
    assert_eq!(
        cainfo.stdout.trim(),
        cacert_bundle.display().to_string(),
        "php -r ini_get(\"curl.cainfo\") does not report the bundled cacert.pem"
    );
    let cafile = run_ok(&shim84, &["-r", r#"echo ini_get("openssl.cafile");"#]);
    assert_eq!(cafile.stdout.trim(), cacert_bundle.display().to_string());

    let v_default = run_ok(&shim_default, &["-v"]);
    assert!(
        v_default.stdout.starts_with("PHP 8.4.28"),
        "unexpected `php -v` output: {}",
        v_default.stdout
    );

    let probe_script = r#"echo ini_get("memory_limit"), "|", ini_get("opcache.enable"), "|", php_ini_loaded_file();"#;
    let probe = run_ok(&shim84, &["-r", probe_script]);
    let expected_probe = format!("512M|1|{}", cfg84.join("php.ini").display());
    assert_eq!(
        probe.stdout.trim(),
        expected_probe,
        "php.ini values via ini_get() did not match"
    );

    let modules = run_ok(&shim84, &["-m"]);
    for module in [
        "pdo_mysql",
        "mysqli",
        "intl",
        "mbstring",
        "openssl",
        "curl",
        "zip",
        "gd",
        "redis",
        "Zend OPcache",
    ] {
        assert!(
            modules.stdout.contains(module),
            "`php -m` is missing module `{module}`:\n{}",
            modules.stdout
        );
    }

    let fpm_conf = cfg84.join("php-fpm.conf");
    let fpm_ini = cfg84.join("php.ini");
    let fpm_output = Command::new(&php_fpm)
        .args([
            "-y",
            fpm_conf.to_str().expect("utf8 path"),
            "-c",
            fpm_ini.to_str().expect("utf8 path"),
            "-p",
            root.to_str().expect("utf8 path"),
            "-t",
        ])
        .env(
            "PHP_INI_SCAN_DIR",
            cfg84.join("conf.d").to_str().expect("utf8 path"),
        )
        .output()
        .expect("spawn php-fpm -t");
    let fpm_stdout = String::from_utf8_lossy(&fpm_output.stdout).into_owned();
    let fpm_stderr = String::from_utf8_lossy(&fpm_output.stderr).into_owned();
    println!(
        "$ {} -y {} -c {} -p {} -t\nstdout: {fpm_stdout}\nstderr: {fpm_stderr}",
        php_fpm.display(),
        fpm_conf.display(),
        fpm_ini.display(),
        root.display()
    );
    assert!(
        fpm_output.status.success(),
        "php-fpm -t exited {:?}\nstdout: {fpm_stdout}\nstderr: {fpm_stderr}",
        fpm_output.status
    );
    assert!(
        fpm_stdout.contains("test is successful") || fpm_stderr.contains("test is successful"),
        "php-fpm -t output missing 'test is successful':\nstdout: {fpm_stdout}\nstderr: {fpm_stderr}"
    );

    // --- php 8.3.37 install / uninstall round trip ---
    println!("=== installing php 8.3.37 ===");
    let job_id = install_package(&state, "php", "8.3.37").expect("install_package(php, 8.3.37)");
    wait_for_success(&state, &job_id, "php 8.3.37 install").await;

    let shim83 = paths.bin().join("php83");
    assert!(
        shim83.is_file(),
        "missing {} after installing php 8.3.37",
        shim83.display()
    );

    uninstall_package(&state, "php", "8.3.37", true)
        .await
        .expect("uninstall_package(php, 8.3.37, purge_data=true)");

    let php83_dir = paths.service_dir("php", "8.3.37");
    assert!(
        !php83_dir.join(INSTALLED_MARKER).exists(),
        "completion marker survived the uninstall of 8.3.37"
    );
    let cfg83 = paths.php_config_dir("8.3");
    assert!(
        !php83_dir.exists(),
        "{} still exists after uninstall",
        php83_dir.display()
    );
    assert!(
        !cfg83.exists(),
        "{} still exists after uninstall",
        cfg83.display()
    );
    assert!(
        !shim83.exists(),
        "{} still exists after uninstall",
        shim83.display()
    );

    let v_after_uninstall = run_ok(&shim_default, &["-v"]);
    assert!(
        v_after_uninstall.stdout.starts_with("PHP 8.4.28"),
        "`php -v` should still dispatch to 8.4 after uninstalling 8.3: {}",
        v_after_uninstall.stdout
    );

    println!("install_php_pipeline_end_to_end: all assertions passed");
}
