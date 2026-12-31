use super::parse::normalize_value;
use super::*;
use crate::core::paths::Paths;
use std::path::Path;

#[test]
fn read_port_reads_the_mysqld_section_and_is_none_without_it() {
    assert_eq!(read_port("[mysqld]\nport = 3399\n"), Some(3399));
    assert_eq!(read_port("[client]\nport = 3306\n"), None);
    assert_eq!(read_port(""), None);
    assert_eq!(read_port("not an ini file"), None);
}

#[test]
fn read_settings_on_garbage_or_missing_section_returns_defaults() {
    assert_eq!(
        read_settings("not an ini file at all", None),
        MysqlSettings::default()
    );
    assert_eq!(read_settings("", None), MysqlSettings::default());
    assert_eq!(
        read_settings("[client]\nport=3306\n", None),
        MysqlSettings::default()
    );
}

// M2: my.cnf values follow MySQL's own option-file syntax — a trailing unquoted `#…`
// comment, or a value wrapped in one matching pair of quotes (whose own `#`, if any, is not
// a comment).
#[test]
fn normalize_value_strips_trailing_comments_and_unwraps_one_pair_of_matching_quotes() {
    assert_eq!(normalize_value("13399 # mine"), "13399");
    assert_eq!(normalize_value("\"1G\""), "1G");
    assert_eq!(normalize_value("'512M' # c"), "512M");
    assert_eq!(normalize_value("256M"), "256M");
    assert_eq!(normalize_value("ON"), "ON");
    // An unmatched quote is not a pair — fall back to the comment-cut behaviour.
    assert_eq!(normalize_value("\"unterminated # x"), "\"unterminated");
}

#[test]
fn read_port_follows_mysqls_comment_rule() {
    assert_eq!(read_port("[mysqld]\nport = 13399 # mine\n"), Some(13399));
    assert_eq!(read_port("[mysqld]\nport = 3306\n"), Some(3306));
}

#[test]
fn read_settings_follows_mysqls_comment_and_quote_rules() {
    let quoted = read_settings("[mysqld]\ninnodb_buffer_pool_size = \"1G\"\n", None);
    assert_eq!(quoted.innodb_buffer_pool_size, "1G");
    let single_quoted_with_comment =
        read_settings("[mysqld]\ninnodb_buffer_pool_size = '512M' # c\n", None);
    assert_eq!(single_quoted_with_comment.innodb_buffer_pool_size, "512M");
    let commented = read_settings(
        "[mysqld]\nmax_connections = 70 # note\ninnodb_flush_log_at_trx_commit = 1 # note\nperformance_schema = ON # note\n",
        None,
    );
    assert_eq!(commented.max_connections, 70);
    assert_eq!(commented.innodb_flush_log_at_trx_commit, 1);
    assert!(commented.performance_schema);
}

#[test]
fn an_inline_comment_and_surrounding_quotes_are_stripped() {
    assert_eq!(
        option_value(
            "[mysqld]\nsocket = \"/tmp/x with space.sock\" # mine\n",
            &server_groups(None),
            "socket"
        ),
        Some("/tmp/x with space.sock".to_string())
    );
    assert_eq!(
        option_value(
            "[mysqld]\nmax_connections = 70 # note\n",
            &server_groups(None),
            "max_connections"
        ),
        Some("70".to_string())
    );
    // `option_values` hands back the raw text; only `option_value` normalizes it.
    assert_eq!(
        option_values(
            "[mysqld]\nmax_connections = 70 # note\n",
            &server_groups(None),
            "max_connections"
        ),
        vec!["70 # note"]
    );
}

// Item 1, the consequence that matters: the M3 lock reads through `option_value` now, so
// neither the dashed spelling nor a second `[mysqld]` group can smuggle a changed
// `lower_case_table_names` past it.
#[test]
fn the_lower_case_table_names_lock_cannot_be_bypassed_with_a_dash_or_a_second_group() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    let before = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();
    assert!(before.contains("lower_case_table_names = 2"));

    let dashed = before.replace("lower_case_table_names = 2", "lower-case-table-names = 1");
    let err = crate::mysql::editing::save_cnf(&paths, &mysqld, "8.4", &dashed).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);

    let second_group = format!("{before}\n[mysqld]\nlower_case_table_names = 1\n");
    let err = crate::mysql::editing::save_cnf(&paths, &mysqld, "8.4", &second_group).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);

    assert_eq!(
        std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap(),
        before,
        "live file must be byte-identical after both refusals"
    );
}

// Review Minor #11: a bare flag line is an option with an empty value, not an absent option —
// the template writes `skip-log-bin` exactly that way.
#[test]
fn a_bare_flag_line_reads_as_an_empty_value() {
    assert_eq!(
        server_option("[mysqld]\nskip-log-bin\n", Some("8.4"), "skip_log_bin"),
        Some(String::new())
    );
    assert_eq!(
        server_option("[mysqld]\nskip-name-resolve\n", None, "skip_name_resolve"),
        Some(String::new())
    );
    // A directive line is not an option name.
    assert_eq!(
        server_option("[mysqld]\n!includedir /etc/my.cnf.d\n", None, "includedir"),
        None
    );
    assert_eq!(
        server_option("[mysqld]\nskip-log-bin\n", None, "port"),
        None
    );
}

// Review Important #2, the consequence: the two spellings the first round's lock did not see.
#[test]
fn the_lower_case_table_names_lock_cannot_be_bypassed_with_a_series_group_or_a_loose_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    ensure_my_cnf(&paths, "8.4", Path::new("/b"), 3306).unwrap();
    let mysqld = tmp.path().join("mysqld");
    std::fs::write(&mysqld, "#!/bin/sh\nexit 0\n").unwrap();
    crate::core::fsx::set_mode(&mysqld, 0o755).unwrap();
    let before = std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap();

    for tail in [
        "\n[mysqld-8.4]\nlower_case_table_names = 1\n",
        "\n[server]\nlower_case_table_names = 1\n",
        "\n[mysqld]\nloose-lower-case-table-names = 1\n",
    ] {
        let candidate = format!("{before}{tail}");
        let err = crate::mysql::editing::save_cnf(&paths, &mysqld, "8.4", &candidate).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::ConfigInvalid,
            "{tail}"
        );
        assert_eq!(
            std::fs::read_to_string(paths.mysql_cnf("8.4")).unwrap(),
            before,
            "live file must be byte-identical: {tail}"
        );
    }
}
