use super::*;
use std::process::Command;

// The two best of the three copies' tests (they lived in `shell/shims_quote_tests.rs` while
// `shell_quote` was private to `shell::shims`), now next to the one implementation.

#[test]
fn shell_quote_leaves_safe_paths_bare_and_wraps_everything_else() {
    assert_eq!(
        shell_quote(Path::new("/Applications/StackPort")),
        "/Applications/StackPort"
    );
    assert_eq!(shell_quote(Path::new("/a/b-c_d.e")), "/a/b-c_d.e");
    assert_eq!(shell_quote(Path::new("/a b")), "'/a b'");
    assert_eq!(shell_quote(Path::new("/a$b")), "'/a$b'");
    assert_eq!(shell_quote(Path::new("/a`b")), "'/a`b'");
    assert_eq!(shell_quote(Path::new("/a'b")), r"'/a'\''b'");
}

/// The idiom's whole point: whatever `shell_quote` produces, the shell must hand the ORIGINAL
/// bytes back unchanged when it parses that word — proven by actually running `sh`, not by
/// re-implementing unquoting by hand here.
#[test]
fn shell_quote_round_trips_through_the_shells_own_parsing() {
    for raw in [
        "/plain/path",
        "has space",
        "has$dollar",
        "has`backtick",
        "has'quote",
        "all $of` it ' at once",
    ] {
        let quoted = shell_quote(Path::new(raw));
        let out = Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {quoted}"))
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            raw,
            "quoted form was: {quoted}"
        );
    }
}

/// The `&str` entry point exists for the values that are not paths — `brew services stop
/// <formula>` is the one the three copies never covered.
#[test]
fn shell_quote_str_quotes_a_non_path_value_the_same_way() {
    assert_eq!(shell_quote_str("nginx"), "nginx");
    assert_eq!(shell_quote_str("mysql@8.0"), "'mysql@8.0'");
    assert_eq!(shell_quote_str("a;rm -rf ~"), "'a;rm -rf ~'");
}
