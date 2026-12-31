use super::render_tests::{config_root, read_ini, write_ini};
use super::*;

#[test]
fn sync_managed_sockets_preserves_crlf_line_endings_throughout() {
    let (_tmp, paths) = config_root();
    let before =
        "[PHP]\r\nmemory_limit = 512M\r\n\r\n[MySQLi]\r\nmysqli.default_socket = /old/mysql.sock\r\n";
    write_ini(&paths, "8.4", before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let after = read_ini(&paths, "8.4");
    let sock = paths.mysql_sock().display().to_string();
    let expected = format!(
        "[PHP]\r\nmemory_limit = 512M\r\n\r\n[MySQLi]\r\nmysqli.default_socket = {sock}\r\n; StackPort: MySQL soket yolu (DB_HOST=localhost için)\r\npdo_mysql.default_socket = {sock}\r\n"
    );
    assert_eq!(after, expected);
    for raw in after.split_inclusive('\n') {
        assert!(raw.ends_with("\r\n"), "line not CRLF: {raw:?}");
    }
}

#[test]
fn sync_managed_sockets_appends_after_a_file_with_no_trailing_newline() {
    let (_tmp, paths) = config_root();
    let before = "[PHP]\nmemory_limit = 512M\n\n[MySQLi]\n;mysqli.default_socket = old";
    assert!(!before.ends_with('\n'));
    write_ini(&paths, "8.4", before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let after = read_ini(&paths, "8.4");
    let sock = paths.mysql_sock().display().to_string();
    assert!(
        after.starts_with(before),
        "original bytes kept verbatim, including the missing final newline"
    );
    assert_eq!(
        after,
        format!(
            "{before}\n; StackPort: MySQL soket yolu (DB_HOST=localhost için)\nmysqli.default_socket = {sock}\npdo_mysql.default_socket = {sock}\n"
        )
    );
}

#[test]
fn sync_managed_sockets_keeps_a_missing_trailing_newline_when_only_rewriting() {
    let (_tmp, paths) = config_root();
    // Both keys present and active; only pdo's value is stale and it is the last line — no
    // append is triggered, so the file's "no trailing newline" property must survive exactly.
    let sock = paths.mysql_sock().display().to_string();
    let before = format!(
        "[MySQLi]\nmysqli.default_socket = {sock}\n\n[Pdo_mysql]\npdo_mysql.default_socket = /old/mysql.sock"
    );
    assert!(!before.ends_with('\n'));
    write_ini(&paths, "8.4", &before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let after = read_ini(&paths, "8.4");
    assert_eq!(
        after,
        format!("[MySQLi]\nmysqli.default_socket = {sock}\n\n[Pdo_mysql]\npdo_mysql.default_socket = {sock}")
    );
    assert!(
        !after.ends_with('\n'),
        "rewriting the last line must not invent a trailing newline"
    );
}

#[test]
fn sync_managed_sockets_preserves_the_files_permission_bits() {
    use std::os::unix::fs::PermissionsExt;

    let (_tmp, paths) = config_root();
    write_ini(&paths, "8.4", "[MySQLi]\n;mysqli.default_socket = old\n");
    let ini_path = paths.php_config_dir("8.4").join("php.ini");
    std::fs::set_permissions(&ini_path, std::fs::Permissions::from_mode(0o644)).unwrap();

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());

    let mode = std::fs::metadata(&ini_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode, 0o644,
        "sync must not reset the file back to the default 0600"
    );
}

/// Byte-level proof for "not one byte of the user's file changes apart from the two managed
/// keys": split both the input and the output the same way and walk them line by line.
#[test]
fn sync_managed_sockets_touches_only_the_two_managed_lines_line_by_line() {
    let (_tmp, paths) = config_root();
    let before = "; a user comment\n\
[PHP]\n\
memory_limit = 512M\n\
upload_max_filesize = 256M\n\
\n\
[MySQLi]\n\
mysqli.default_socket = /old/path/mysql.sock\n\
\n\
[Pdo_mysql]\n\
; pdo_mysql.default_socket = unused\n\
\n\
[opcache]\n\
opcache.enable = 1\n";
    write_ini(&paths, "8.4", before);

    assert!(sync_managed_sockets(&paths, "8.4").unwrap());
    let after = read_ini(&paths, "8.4");

    let before_lines: Vec<&str> = before.split_inclusive('\n').collect();
    let after_lines: Vec<&str> = after.split_inclusive('\n').collect();
    // one pre-existing line rewritten in place (mysqli); pdo appended together with its comment
    assert_eq!(after_lines.len(), before_lines.len() + 2);
    for (i, before_line) in before_lines.iter().enumerate() {
        if i == 6 {
            assert_ne!(
                after_lines[i], *before_line,
                "mysqli's line is the one allowed to change"
            );
            assert!(after_lines[i].starts_with("mysqli.default_socket = "));
        } else {
            assert_eq!(after_lines[i], *before_line, "line {i} must be untouched");
        }
    }
    assert_eq!(
        after_lines[before_lines.len()],
        "; StackPort: MySQL soket yolu (DB_HOST=localhost için)\n"
    );
    assert!(after_lines[before_lines.len() + 1].starts_with("pdo_mysql.default_socket = "));
}
