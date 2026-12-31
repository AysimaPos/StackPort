use super::*;

#[test]
fn option_value_normalizes_the_value_and_is_none_outside_the_group() {
    assert_eq!(
        option_value(
            "[mysqld]\nlower_case_table_names = 2 # default\n",
            &server_groups(None),
            "lower_case_table_names"
        ),
        Some("2".to_string())
    );
    assert_eq!(
        option_value(
            "[client]\nlower_case_table_names = 1\n",
            &server_groups(None),
            "lower_case_table_names"
        ),
        None
    );
    assert_eq!(
        option_value("", &server_groups(None), "lower_case_table_names"),
        None
    );
}

// Item 1: MySQL treats `-` and `_` as the same character in an option name, so a lock that
// only ever looks for the underscore spelling is one hyphen away from being bypassed.
#[test]
fn a_dashed_option_name_is_read_as_its_underscore_twin() {
    assert_eq!(
        normalize_option_key("lower-case-table-names"),
        "lower_case_table_names"
    );
    assert_eq!(
        normalize_option_key("lower_case_table_names"),
        "lower_case_table_names"
    );
    assert_eq!(
        option_value(
            "[mysqld]\nlower-case-table-names = 1\n",
            &server_groups(None),
            "lower_case_table_names"
        ),
        Some("1".to_string())
    );
    // …and the other way round: the underscore spelling is found by a dashed lookup too.
    assert_eq!(
        option_value(
            "[mysqld]\nlower_case_table_names = 1\n",
            &server_groups(None),
            "lower-case-table-names"
        ),
        Some("1".to_string())
    );
}

// Item 1: `[mysqld]` may appear more than once in one file; mysqld reads every occurrence and
// the last assignment wins. A reader that stops at the first group header is blind to the
// second one — which is the whole trick.
#[test]
fn a_repeated_mysqld_group_is_scanned_and_the_last_assignment_wins() {
    let text = "[mysqld]\nport = 3306\n\n[client]\nport = 1\n\n[mysqld]\nport = 3399\n";
    assert_eq!(
        option_values(text, &server_groups(None), "port"),
        vec!["3306", "3399"]
    );
    assert_eq!(
        option_value(text, &server_groups(None), "port"),
        Some("3399".to_string())
    );
    assert_eq!(read_port(text), Some(3399));
    // A single group still answers with a single value.
    assert_eq!(
        option_values("[mysqld]\nport = 3306\n", &server_groups(None), "port"),
        vec!["3306"]
    );
    assert!(option_values("[client]\nport = 3306\n", &server_groups(None), "port").is_empty());
}

// --- Plan 07 Task 4, fix round 1 ------------------------------------------------------------

// Review Important #2: mysqld reads a server option from `[mysqld]`, from `[server]` and from
// the version-suffixed `[mysqld-<series>]`. A parser that only knows `[mysqld]` leaves the
// `lower_case_table_names` lock one group header away from being walked around.
#[test]
fn a_server_option_is_read_from_mysqld_server_and_the_series_group() {
    let groups = server_groups(Some("8.4"));
    assert_eq!(groups, vec!["mysqld", "server", "mysqld-8.4"]);

    assert_eq!(
        server_option("[server]\nport = 3399\n", Some("8.4"), "port"),
        Some("3399".to_string())
    );
    assert_eq!(
        server_option("[mysqld-8.4]\nport = 3399\n", Some("8.4"), "port"),
        Some("3399".to_string())
    );
    // …and the last assignment across all of them wins, whichever group it sits in.
    let text = "[mysqld]\nport = 3306\n[server]\nport = 3307\n[mysqld-8.4]\nport = 3399\n";
    assert_eq!(
        server_option(text, Some("8.4"), "port"),
        Some("3399".to_string())
    );
    // Another series' group is not ours to read.
    assert_eq!(
        server_option("[mysqld-9.1]\nport = 3399\n", Some("8.4"), "port"),
        None
    );
    // Without a series, only the two unsuffixed groups.
    assert_eq!(server_groups(None), vec!["mysqld", "server"]);
    assert_eq!(
        server_option("[mysqld-8.4]\nport = 3399\n", None, "port"),
        None
    );
}

// Review Important #2: `loose-` (and `loose_`) means "apply this option, ignore it if the
// server does not know it" — the option name is the rest.
#[test]
fn a_loose_prefixed_option_name_is_read_as_the_plain_one() {
    assert_eq!(
        normalize_option_key("loose-lower-case-table-names"),
        "lower_case_table_names"
    );
    assert_eq!(normalize_option_key("loose_port"), "port");
    assert_eq!(
        server_option("[mysqld]\nloose-port = 3399\n", Some("8.4"), "port"),
        Some("3399".to_string())
    );
    // `loosen_up` is not a `loose-` prefix; only the exact word followed by a separator is.
    assert_eq!(normalize_option_key("loosen_up"), "loosen_up");
}
