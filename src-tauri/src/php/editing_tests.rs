use super::*;
use crate::core::paths::Paths;
use crate::php::ini::{ensure_php_config, read_settings};
use crate::php::pool::read_pool;
use crate::services::traits::mark_installed;

/// A PHP "install" whose binaries are scripts: `php` rejects inis containing BROKEN (exit 0
/// plus a warning, like the real thing), `php-fpm` rejects confs containing 4242.
fn fake_php(paths: &Paths, version: &str) {
    let dir = paths.service_dir("php", version);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("sbin")).unwrap();
    std::fs::write(dir.join("bin/php"), "#!/bin/sh\nini=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-c\" ]; then ini=\"$2\"; fi; if [ \"$1\" = \"-m\" ]; then printf '[PHP Modules]\\nCore\\n\\n'; exit 0; fi; shift; done\nif grep -q BROKEN \"$ini\"; then echo 'PHP:  syntax error, unexpected end of file' >&2; fi\nexit 0\n").unwrap();
    std::fs::write(dir.join("sbin/php-fpm"), "#!/bin/sh\nargs=\"$@\"\nconf=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-y\" ]; then conf=\"$2\"; fi; shift; done\necho \"$args\" > \"$(dirname \"$0\")/fpm-args.txt\"\nif grep -q 4242 \"$conf\"; then echo 'ERROR: [pool www] pm.max_requests must be a positive value' >&2; exit 78; fi\necho 'NOTICE: configuration file test is successful' >&2\n").unwrap();
    crate::core::fsx::set_mode(&dir.join("bin/php"), 0o755).unwrap();
    crate::core::fsx::set_mode(&dir.join("sbin/php-fpm"), 0o755).unwrap();
    mark_installed(&dir).unwrap();
}

fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    fake_php(&paths, "8.4.23");
    fake_php(&paths, "8.4.24");
    ensure_php_config(&paths, "8.4", None).unwrap();
    (tmp, paths)
}

#[test]
fn php_binaries_picks_the_newest_version_of_the_series() {
    let (_tmp, paths) = root();
    let bins = php_binaries(&paths, "8.4").unwrap();
    assert_eq!(bins.version, "8.4.24");
    assert!(bins.php.ends_with("services/php/8.4.24/bin/php"));
    assert!(bins.php_fpm.ends_with("services/php/8.4.24/sbin/php-fpm"));
    let missing = php_binaries(&paths, "8.3").unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotInstalled);
    assert_eq!(
        missing.hint.as_deref(),
        Some("Servisler ekranından bir PHP sürümü kur."),
        "a NotInstalled with no way out is a dead end"
    );
}

#[test]
fn save_ini_rejects_a_broken_file_and_leaves_the_original_alone() {
    let (_tmp, paths) = root();
    let bins = php_binaries(&paths, "8.4").unwrap();
    let before = std::fs::read_to_string(ini_path(&paths, "8.4")).unwrap();
    let err = save_ini(&paths, &bins, "8.4", "BROKEN\n").unwrap_err();
    assert_eq!(err.kind, ErrorKind::ConfigInvalid);
    assert_eq!(
        std::fs::read_to_string(ini_path(&paths, "8.4")).unwrap(),
        before
    );
    assert!(!paths.backups().join("php/8.4").exists());
    let remaining: Vec<_> = std::fs::read_dir(paths.php_tmp_dir("8.4").join("validate"))
        .unwrap()
        .flatten()
        .collect();
    assert!(
        remaining.is_empty(),
        "the scratch dir for the rejected candidate must be cleaned up: {remaining:?}"
    );
}

#[test]
fn save_settings_rewrites_the_form_keys_and_backs_up_the_previous_ini() {
    let (_tmp, paths) = root();
    let bins = php_binaries(&paths, "8.4").unwrap();
    let before = std::fs::read_to_string(ini_path(&paths, "8.4")).unwrap();
    let settings = PhpIniSettings {
        memory_limit: "1G".into(),
        display_errors: false,
        ..PhpIniSettings::default()
    };
    save_settings(&paths, &bins, "8.4", &settings).unwrap();
    let after = read_files(&paths, "8.4").unwrap();
    assert!(after.ini.contains("memory_limit = 1G"));
    assert!(after.ini.contains("display_errors = Off"));
    assert_eq!(read_settings(&after.ini), settings);
    let backups: Vec<_> = std::fs::read_dir(paths.backups().join("php/8.4"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), before);
}

#[test]
fn save_pool_checks_ranges_before_running_php_fpm_and_then_trusts_php_fpm() {
    let (_tmp, paths) = root();
    let bins = php_binaries(&paths, "8.4").unwrap();
    let bad_ranges = FpmPoolSettings {
        min_spare_servers: 9,
        ..FpmPoolSettings::default()
    };
    assert_eq!(
        save_pool(&paths, &bins, "8.4", &bad_ranges)
            .unwrap_err()
            .kind,
        ErrorKind::InvalidInput
    );
    assert!(
        !bins.php_fpm.with_file_name("fpm-args.txt").exists(),
        "php-fpm never ran"
    );
    let rejected = FpmPoolSettings {
        max_requests: 4242,
        ..FpmPoolSettings::default()
    };
    let err = save_pool(&paths, &bins, "8.4", &rejected).unwrap_err();
    assert_eq!(err.kind, ErrorKind::ConfigInvalid);
    assert!(std::fs::read_to_string(fpm_path(&paths, "8.4"))
        .unwrap()
        .contains("pm.max_requests = 500"));
    let args = std::fs::read_to_string(bins.php_fpm.with_file_name("fpm-args.txt")).unwrap();
    assert!(
        args.contains("-t")
            && args.contains(&format!("-c {}", ini_path(&paths, "8.4").display()))
            && args.contains(&format!("-p {}", paths.root().display()))
    );
    let accepted = FpmPoolSettings {
        max_children: 20,
        max_spare_servers: 6,
        ..FpmPoolSettings::default()
    };
    save_pool(&paths, &bins, "8.4", &accepted).unwrap();
    assert_eq!(read_pool(&read_files(&paths, "8.4").unwrap().fpm), accepted);
}

#[test]
fn reset_ini_restores_the_default_copy_through_the_validated_path() {
    let (_tmp, paths) = root();
    let bins = php_binaries(&paths, "8.4").unwrap();
    std::fs::write(ini_path(&paths, "8.4"), "memory_limit = 9G\n").unwrap();
    reset_ini(&paths, &bins, "8.4").unwrap();
    let default =
        std::fs::read_to_string(paths.php_config_dir("8.4").join("php.ini.default")).unwrap();
    assert_eq!(
        std::fs::read_to_string(ini_path(&paths, "8.4")).unwrap(),
        default
    );
    assert!(paths.backups().join("php/8.4").exists());
}

/// Two overlapping validations (e.g. Test and Save clicked quickly) must not write into
/// the same scratch file, and neither must leave anything behind once it is done.
#[test]
fn each_validation_gets_its_own_scratch_dir_and_cleans_up_afterwards() {
    let (_tmp, paths) = root();
    let dir = paths.service_dir("php", "8.4.24");
    std::fs::write(dir.join("bin/php"), "#!/bin/sh\nini=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-c\" ]; then ini=\"$2\"; fi; if [ \"$1\" = \"-m\" ]; then printf '[PHP Modules]\\nCore\\n\\n'; exit 0; fi; shift; done\necho \"$ini\" >> \"$(dirname \"$0\")/seen-paths.txt\"\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&dir.join("bin/php"), 0o755).unwrap();
    let bins = php_binaries(&paths, "8.4").unwrap();

    save_ini(&paths, &bins, "8.4", "memory_limit = 256M\n").unwrap();
    save_ini(&paths, &bins, "8.4", "memory_limit = 128M\n").unwrap();

    let seen = std::fs::read_to_string(dir.join("bin/seen-paths.txt")).unwrap();
    let seen_paths: Vec<&str> = seen.lines().collect();
    assert_eq!(seen_paths.len(), 2);
    assert_ne!(
        seen_paths[0], seen_paths[1],
        "each validation must use its own -c path"
    );
    assert!(seen_paths.iter().all(|p| p.contains("/validate/")));

    let validate_root = paths.php_tmp_dir("8.4").join("validate");
    let remaining: Vec<_> = std::fs::read_dir(&validate_root)
        .unwrap()
        .flatten()
        .collect();
    assert!(
        remaining.is_empty(),
        "scratch dirs must be removed after use: {remaining:?}"
    );
}
