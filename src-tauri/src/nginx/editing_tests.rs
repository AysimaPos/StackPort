use super::*;
use crate::core::paths::Paths;

/// A stand-in for `nginx -t`: finds the `-c` file, follows its `include …http.conf;` line
/// and fails when that file contains BROKEN. It also keeps a copy of the tested nginx.conf.
const FAKE_NGINX: &str = r#"#!/bin/sh
conf=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-c" ]; then conf="$2"; fi
  shift
done
cp "$conf" "$(dirname "$0")/seen.conf"
inc=$(sed -n 's/^ *include \(.*http\.conf\);$/\1/p' "$conf" | head -1)
if [ -n "$inc" ] && [ -f "$inc" ] && grep -q BROKEN "$inc"; then
  echo "nginx: [emerg] unknown directive \"BROKEN\" in $inc:1" >&2
  exit 1
fi
echo "nginx: the configuration file $conf syntax is ok" >&2
"#;

fn root_with_fake() -> (tempfile::TempDir, Paths, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::create_dir_all(paths.nginx_config_dir().join("custom")).unwrap();
    std::fs::write(custom_http_path(&paths), "# mine\n").unwrap();
    let fake = tmp.path().join("nginx");
    std::fs::write(&fake, FAKE_NGINX).unwrap();
    crate::core::fsx::set_mode(&fake, 0o755).unwrap();
    (tmp, paths, fake)
}

#[test]
fn a_broken_custom_file_is_rejected_and_nothing_changes() {
    let (tmp, paths, fake) = root_with_fake();
    let err = save_custom_http(&paths, &fake, &NginxSettings::default(), "BROKEN;\n").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
    assert!(err.details.unwrap().contains("unknown directive"));
    assert_eq!(
        std::fs::read_to_string(custom_http_path(&paths)).unwrap(),
        "# mine\n"
    );
    assert!(!paths.backups().join("nginx").exists());
    let remaining: Vec<_> = std::fs::read_dir(paths.nginx_tmp_dir().join("validate"))
        .unwrap()
        .flatten()
        .collect();
    assert!(
        remaining.is_empty(),
        "the scratch dir for the rejected candidate must be cleaned up: {remaining:?}"
    );
    drop(tmp);
}

#[test]
fn a_valid_custom_file_is_written_with_a_backup_of_the_old_one() {
    let (_tmp, paths, fake) = root_with_fake();
    let out = save_custom_http(
        &paths,
        &fake,
        &NginxSettings::default(),
        "client_max_body_size 1m;\n",
    )
    .unwrap();
    assert!(out.contains("syntax is ok"));
    assert_eq!(
        std::fs::read_to_string(custom_http_path(&paths)).unwrap(),
        "client_max_body_size 1m;\n"
    );
    let backups: Vec<_> = std::fs::read_dir(paths.backups().join("nginx"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0]
        .file_name()
        .to_string_lossy()
        .starts_with("http.conf.bak-"));
    assert_eq!(
        std::fs::read_to_string(backups[0].path()).unwrap(),
        "# mine\n"
    );
}

#[test]
fn validate_settings_tests_a_rendered_candidate_without_touching_the_real_conf() {
    let (tmp, paths, fake) = root_with_fake();
    std::fs::write(paths.nginx_config_dir().join("nginx.conf"), "REAL\n").unwrap();
    let settings = NginxSettings {
        worker_processes: 7,
        ..NginxSettings::default()
    };
    validate_settings(&paths, &fake, &settings).unwrap();
    let seen = std::fs::read_to_string(tmp.path().join("seen.conf")).unwrap();
    assert!(seen.contains("worker_processes 7;"));
    assert!(seen.contains(&format!("include {};", custom_http_path(&paths).display())));
    assert_eq!(
        std::fs::read_to_string(paths.nginx_config_dir().join("nginx.conf")).unwrap(),
        "REAL\n"
    );
    // scratch-dir cleanup for `validate_settings` is covered in full by
    // `each_validation_gets_its_own_scratch_dir_and_cleans_up_afterwards` below.
}

#[test]
fn validate_settings_creates_the_custom_http_file_when_it_is_missing() {
    let (_tmp, paths, fake) = root_with_fake();
    std::fs::remove_file(custom_http_path(&paths)).unwrap();
    assert!(!custom_http_path(&paths).exists());

    let out = validate_settings(&paths, &fake, &NginxSettings::default()).unwrap();

    assert!(out.contains("syntax is ok"));
    let content = std::fs::read_to_string(custom_http_path(&paths)).unwrap();
    assert!(
        content.starts_with("# StackPort:"),
        "the bootstrapped file must carry the standard header: {content:?}"
    );
}

#[test]
fn generated_files_lists_main_sites_and_snippets_sorted() {
    let (_tmp, paths, _fake) = root_with_fake();
    let conf = paths.nginx_config_dir();
    std::fs::create_dir_all(conf.join("sites")).unwrap();
    std::fs::create_dir_all(conf.join("snippets")).unwrap();
    std::fs::write(conf.join("nginx.conf"), "main\n").unwrap();
    std::fs::write(conf.join("sites/10-phpmyadmin.conf"), "pma\n").unwrap();
    std::fs::write(conf.join("sites/00-default.conf"), "default\n").unwrap();
    std::fs::write(conf.join("sites/notes.txt"), "ignored\n").unwrap();
    std::fs::write(conf.join("snippets/php-8.4.conf"), "snippet\n").unwrap();
    let files = generated_files(&paths).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "nginx.conf",
            "sites/00-default.conf",
            "sites/10-phpmyadmin.conf",
            "snippets/php-8.4.conf"
        ]
    );
    assert_eq!(files[2].content, "pma\n");
    assert_eq!(read_custom_http(&paths).unwrap(), "# mine\n");
}

/// Two overlapping validations (e.g. Test and Save clicked quickly) must not write into
/// the same scratch file, and neither must leave anything behind once it is done.
#[test]
fn each_validation_gets_its_own_scratch_dir_and_cleans_up_afterwards() {
    let (tmp, paths, _fake) = root_with_fake();
    let logger = tmp.path().join("nginx-logger");
    std::fs::write(
        &logger,
        "#!/bin/sh\nconf=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-c\" ]; then conf=\"$2\"; fi; shift; done\necho \"$conf\" >> \"$(dirname \"$0\")/seen-paths.txt\"\necho 'syntax is ok' >&2\n",
    )
    .unwrap();
    crate::core::fsx::set_mode(&logger, 0o755).unwrap();

    validate_settings(&paths, &logger, &NginxSettings::default()).unwrap();
    validate_settings(&paths, &logger, &NginxSettings::default()).unwrap();

    let seen = std::fs::read_to_string(tmp.path().join("seen-paths.txt")).unwrap();
    let seen_paths: Vec<&str> = seen.lines().collect();
    assert_eq!(seen_paths.len(), 2);
    assert_ne!(
        seen_paths[0], seen_paths[1],
        "each validation must use its own -c path"
    );
    assert!(seen_paths.iter().all(|p| p.contains("/validate/")));

    let validate_root = paths.nginx_tmp_dir().join("validate");
    let remaining: Vec<_> = std::fs::read_dir(&validate_root)
        .unwrap()
        .flatten()
        .collect();
    assert!(
        remaining.is_empty(),
        "scratch dirs must be removed after use: {remaining:?}"
    );
}
