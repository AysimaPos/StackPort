use super::render_tests::{config_root, read_ini, write_ini};
use super::*;

#[test]
fn sync_managed_sockets_is_ok_and_a_noop_when_the_live_file_is_missing() {
    let (_tmp, paths) = config_root();
    assert!(!sync_managed_sockets(&paths, "8.4").unwrap());
}

#[test]
fn sync_managed_sockets_appends_both_keys_once_when_absent() {
    let (_tmp, paths) = config_root();
    let before = "[PHP]\nmemory_limit = 512M\n\n[MySQLi]\n; nothing here yet\n";
    write_ini(&paths, "8.4", before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let after = read_ini(&paths, "8.4");
    let sock = paths.mysql_sock().display().to_string();
    assert_eq!(
        after,
        format!(
            "{before}; StackPort: MySQL soket yolu (DB_HOST=localhost için)\nmysqli.default_socket = {sock}\npdo_mysql.default_socket = {sock}\n"
        )
    );

    let backups_dir = paths.backups().join("php").join("8.4");
    let backups: Vec<_> = std::fs::read_dir(&backups_dir).unwrap().flatten().collect();
    assert_eq!(backups.len(), 1, "the pre-change file is backed up once");
    assert_eq!(std::fs::read_to_string(backups[0].path()).unwrap(), before);

    // idempotent: a second run changes nothing and takes no further backup
    assert!(!sync_managed_sockets(&paths, "8.4").unwrap());
    assert_eq!(read_ini(&paths, "8.4"), after);
    let backups_after: Vec<_> = std::fs::read_dir(&backups_dir).unwrap().flatten().collect();
    assert_eq!(backups_after.len(), 1, "a no-op run takes no backup");
}

#[test]
fn sync_managed_sockets_is_a_noop_when_already_correct_and_byte_identical() {
    let (_tmp, paths) = config_root();
    let sock = paths.mysql_sock().display().to_string();
    let before = format!(
        "[PHP]\nmemory_limit = 512M\n\n[MySQLi]\nmysqli.default_socket = {sock}\n\n[Pdo_mysql]\npdo_mysql.default_socket = {sock}\n"
    );
    write_ini(&paths, "8.4", &before);

    assert!(!sync_managed_sockets(&paths, "8.4").unwrap());

    assert_eq!(read_ini(&paths, "8.4"), before, "byte-identical");
    assert!(
        !paths.backups().join("php").join("8.4").exists(),
        "no backup on a no-op"
    );
}

#[test]
fn sync_managed_sockets_rewrites_a_stale_value_in_place_and_keeps_neighbours() {
    let (_tmp, paths) = config_root();
    let before = "[PHP]\nmemory_limit = 512M\n\n[MySQLi]\nmysqli.default_socket = /old/mysql.sock\n\n[Pdo_mysql]\npdo_mysql.default_socket = /old/mysql.sock\n\n[opcache]\nopcache.enable = 1\n";
    write_ini(&paths, "8.4", before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let after = read_ini(&paths, "8.4");
    let sock = paths.mysql_sock().display().to_string();
    let expected = before
        .replace(
            "mysqli.default_socket = /old/mysql.sock",
            &format!("mysqli.default_socket = {sock}"),
        )
        .replace(
            "pdo_mysql.default_socket = /old/mysql.sock",
            &format!("pdo_mysql.default_socket = {sock}"),
        );
    assert_eq!(
        after, expected,
        "only the two value lines change; memory_limit and the opcache section stay put"
    );
}

#[test]
fn sync_managed_sockets_appends_when_only_commented_out_and_leaves_the_comment_alone() {
    let (_tmp, paths) = config_root();
    let before =
        "[MySQLi]\n;mysqli.default_socket = /old/mysql.sock\n\n[Pdo_mysql]\n; pdo_mysql.default_socket = /old/mysql.sock\n";
    write_ini(&paths, "8.4", before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let after = read_ini(&paths, "8.4");
    let sock = paths.mysql_sock().display().to_string();
    assert!(
        after.starts_with(before),
        "the commented-out lines are left alone, not toggled on"
    );
    assert_eq!(
        after,
        format!(
            "{before}; StackPort: MySQL soket yolu (DB_HOST=localhost için)\nmysqli.default_socket = {sock}\npdo_mysql.default_socket = {sock}\n"
        )
    );
}

#[test]
fn sync_managed_sockets_treats_each_series_independently() {
    let (_tmp, paths) = config_root();
    write_ini(&paths, "8.4", "[MySQLi]\n;mysqli.default_socket = old\n");
    write_ini(&paths, "8.3", "[MySQLi]\n;mysqli.default_socket = old\n");

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    assert!(read_ini(&paths, "8.4").contains("mysqli.default_socket ="));
    assert_eq!(
        read_ini(&paths, "8.3"),
        "[MySQLi]\n;mysqli.default_socket = old\n",
        "the other series is untouched"
    );

    assert!(sync_managed_sockets(&paths, "8.3").unwrap());
    assert!(read_ini(&paths, "8.3").contains("mysqli.default_socket ="));
}

#[test]
fn a_sync_that_cannot_back_up_does_not_fail_the_install_step() {
    // `ensure_php_config` runs inside `post_install`; an error there makes the installer delete
    // the freshly extracted version directory. The socket sync is a convenience on a file the
    // user owns — it must never be the reason a PHP install is rolled back.
    let (_tmp, paths) = config_root();
    write_ini(&paths, "8.4", "memory_limit = 512M\n");
    // a regular FILE where the backup directory tree should go: backup_file cannot succeed
    std::fs::create_dir_all(paths.backups()).unwrap();
    std::fs::write(paths.backups().join("php"), b"not a directory").unwrap();

    ensure_php_config(&paths, "8.4", None).unwrap();

    assert_eq!(read_ini(&paths, "8.4"), "memory_limit = 512M\n");
    assert!(paths
        .php_config_dir("8.4")
        .join("php.ini.default")
        .is_file());
    assert!(paths.php_config_dir("8.4").join("php-fpm.conf").is_file());
}

#[test]
fn sync_managed_sockets_rewrites_every_active_occurrence_because_php_takes_the_last() {
    let (_tmp, paths) = config_root();
    let sock = paths.mysql_sock().display().to_string();
    write_ini(
        &paths,
        "8.4",
        "mysqli.default_socket = /tmp/first.sock\npdo_mysql.default_socket = /tmp/a.sock\n\
         mysqli.default_socket = /tmp/last.sock\n",
    );

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    assert_eq!(
        read_ini(&paths, "8.4"),
        format!(
            "mysqli.default_socket = {sock}\npdo_mysql.default_socket = {sock}\n\
             mysqli.default_socket = {sock}\n"
        )
    );
}

#[test]
fn sync_managed_sockets_appends_before_a_per_directory_section_not_inside_it() {
    // Keys after a `[PATH=…]` or `[HOST=…]` header only apply to that path/host, so an append
    // at the end of such a file would silently scope the socket to one directory.
    let (_tmp, paths) = config_root();
    let sock = paths.mysql_sock().display().to_string();
    write_ini(
        &paths,
        "8.4",
        "memory_limit = 512M\n[PATH=/Users/x/legacy]\ndisplay_errors = Off\n",
    );

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let text = read_ini(&paths, "8.4");
    let section = text.find("[PATH=").unwrap();
    assert!(
        text.find("mysqli.default_socket").unwrap() < section,
        "{text}"
    );
    assert!(
        text.find("pdo_mysql.default_socket").unwrap() < section,
        "{text}"
    );
    assert!(text.starts_with("memory_limit = 512M\n"), "{text}");
    assert!(
        text.ends_with("[PATH=/Users/x/legacy]\ndisplay_errors = Off\n"),
        "the per-directory section is left exactly as it was: {text}"
    );
    assert!(text.contains(&format!("mysqli.default_socket = {sock}\n")));
    // idempotent
    assert!(!sync_managed_sockets(&paths, "8.4").unwrap());
}
