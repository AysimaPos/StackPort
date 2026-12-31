use super::*;

const SAMPLE: &str = "APP_NAME=Laravel\n\
    # a comment\n\
    APP_ENV=local\n\
    APP_KEY=\n\
    APP_DEBUG=true\n\
    APP_URL=http://localhost\n\
    \n\
    DB_CONNECTION=mysql\n\
    # DB_HOST=commented.out\n\
    DB_HOST=127.0.0.1\n\
    DB_PASSWORD=\"pa ss#word\"\n\
    MAIL_FROM='no reply'\n\
    CACHE_STORE=file # trailing comment\n";

#[test]
fn parse_reads_every_assignment_laravel_would_see() {
    let pairs = parse(SAMPLE);
    let keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys.join(","),
        "APP_NAME,APP_ENV,APP_KEY,APP_DEBUG,APP_URL,DB_CONNECTION,DB_HOST,DB_PASSWORD,\
         MAIL_FROM,CACHE_STORE"
    );
    assert_eq!(get(SAMPLE, "APP_KEY").as_deref(), Some(""));
    assert_eq!(get(SAMPLE, "DB_HOST").as_deref(), Some("127.0.0.1"));
    assert_eq!(get(SAMPLE, "DB_PASSWORD").as_deref(), Some("pa ss#word"));
    assert_eq!(get(SAMPLE, "MAIL_FROM").as_deref(), Some("no reply"));
    assert_eq!(get(SAMPLE, "CACHE_STORE").as_deref(), Some("file"));
    assert_eq!(get(SAMPLE, "NOPE"), None);
}

#[test]
fn the_reader_follows_phpdotenv() {
    // the scanner's rules reach the public reader: an `export` name, a `#` that ends a value,
    // a variable reference left as written, the double-quoted escape set, an entry phpdotenv
    // refuses, and a value that spans lines without its halves becoming entries
    assert_eq!(get("A=1\nexport B=2\n", "B").as_deref(), Some("2"));
    assert_eq!(get("K=abc#def\n", "K").as_deref(), Some("abc"));
    assert_eq!(get("K=hello world\n", "K").as_deref(), Some("hello"));
    assert_eq!(get("K=${APP_NAME}\n", "K").as_deref(), Some("${APP_NAME}"));
    assert_eq!(get("K='raw $x \\n'\n", "K").as_deref(), Some("raw $x \\n"));
    assert_eq!(
        get("K=\"a \\\"b\\\" \\$ \\t\"\n", "K").as_deref(),
        Some("a \"b\" $ \t")
    );
    assert_eq!(get("K=\"bad \\z escape\"\n", "K"), None);
    let multi = "A=\"first\nsecond\"\nB=2\n";
    assert_eq!(get(multi, "A").as_deref(), Some("first\nsecond"));
    assert_eq!(parse(multi).len(), 2);
}

#[test]
fn quote_value_writes_one_canonical_safe_form() {
    assert_eq!(quote_value("mysql"), "mysql");
    assert_eq!(quote_value("https://shop.test"), "https://shop.test");
    assert_eq!(quote_value("no-reply@shop.test"), "no-reply@shop.test");
    assert_eq!(quote_value(""), "\"\"");
    assert_eq!(quote_value("base64:aB+/9c="), "\"base64:aB+/9c=\"");
    assert_eq!(quote_value("pa ss"), "\"pa ss\"");
    assert_eq!(quote_value("has#hash"), "\"has#hash\"");
    assert_eq!(quote_value("quo\"te"), "\"quo\\\"te\"");
    assert_eq!(quote_value("${APP_NAME}"), "\"\\${APP_NAME}\"");
    assert_eq!(
        quote_value("back\\slash and space"),
        "\"back\\\\slash and space\""
    );
    assert_eq!(quote_value("line\nbreak"), "\"line\\nbreak\"");
    assert_eq!(quote_value("crlf\r\n"), "\"crlf\\r\\n\"");
    assert_eq!(quote_value("tab\tsep"), "\"tab\\tsep\"");
}

#[test]
fn apply_rewrites_in_place_and_leaves_everything_else_byte_identical() {
    let changes = [
        change("APP_URL", "http://localhost", "https://shop.test"),
        added("DB_DATABASE", "shop"),
    ];
    let out = apply(SAMPLE, &changes);
    assert_eq!(
        out,
        SAMPLE.replace("APP_URL=http://localhost", "APP_URL=https://shop.test")
            + "DB_DATABASE=shop\n"
    );
}

#[test]
fn apply_keeps_line_endings_the_export_prefix_and_a_missing_final_newline() {
    let crlf = "A=1\r\nB=2\r\n";
    assert_eq!(
        apply(crlf, &[change("B", "2", "3")]),
        "A=1\r\nB=3\r\n",
        "a CRLF file stays CRLF"
    );
    assert_eq!(
        apply(crlf, &[added("C", "4")]),
        "A=1\r\nB=2\r\nC=4\r\n",
        "an appended key uses the file's dominant line ending"
    );
    let no_eol = "A=1\nB=2";
    assert_eq!(apply(no_eol, &[change("B", "2", "3")]), "A=1\nB=3");
    assert_eq!(apply(no_eol, &[added("C", "4")]), "A=1\nB=2\nC=4\n");
    assert_eq!(
        apply(
            "  export APP_URL=old # why\nB=2\n",
            &[change("APP_URL", "old", "https://shop.test")]
        ),
        "  export APP_URL=https://shop.test\nB=2\n",
        "indentation and the export prefix stay, the old value and its comment go"
    );
}

#[test]
fn apply_changes_nothing_it_does_not_have_to() {
    let samples = [
        SAMPLE,
        "A=1\r\nB=2\r\n",
        "A=1\nB=2",
        "A=\"first\nsecond\"\nB=2\n",
        "A=1\nA=2\n",
        "",
    ];
    for text in samples {
        assert_eq!(apply(text, &[]), text, "empty change list on {text:?}");
    }
    assert_eq!(
        apply("A=1\r\n", &[change("A", "1", "1")]),
        "A=1\r\n",
        "a change that asks for the value already there is a no-op"
    );
    assert_eq!(
        apply("A=\"1\"\r\n", &[change("A", "1", "1")]),
        "A=\"1\"\r\n",
        "and so is one the file already satisfies in another spelling"
    );
}

#[test]
fn apply_replaces_every_physical_line_of_a_multi_line_value() {
    let text = "A=\"first\nsecond\"\nB=2\n";
    assert_eq!(
        apply(text, &[change("A", "first\nsecond", "new")]),
        "A=new\nB=2\n"
    );
}

#[test]
fn apply_touches_only_the_first_active_occurrence() {
    assert_eq!(apply("A=1\nA=2\n", &[change("A", "1", "3")]), "A=3\nA=2\n");
}

#[test]
fn a_file_laravel_cannot_load_is_reported_by_line() {
    // junk after a value, a name phpdotenv refuses, an escape it refuses
    assert_eq!(
        unloadable_lines("A=hello world\nB-C=1\nD=\"bad \\z\"\n"),
        vec![1, 2, 3]
    );
    // a double quote that never closes is reported where it opened
    assert_eq!(unloadable_lines("A=1\nB=\"oops\nC=3\n"), vec![2]);
    assert!(unloadable_lines(SAMPLE).is_empty());
    assert!(unloadable_lines("").is_empty());
}

#[test]
fn nothing_is_written_into_a_file_laravel_cannot_load() {
    // the typo that made every click append the MySQL root password again
    let broken = "APP_NAME=\"Acme Store\nAPP_URL=https://acmestore.test\nDB_PASSWORD=\n";
    let changes = [
        added("DB_PASSWORD", "s3cret"),
        added("DB_HOST", "127.0.0.1"),
    ];
    assert_eq!(apply(broken, &changes), broken);
    assert_eq!(
        apply(&apply(broken, &changes), &changes),
        broken,
        "and it stays put on the next click too"
    );
    assert!(diff(broken, &[("DB_PASSWORD".to_string(), "s3cret".to_string())]).is_empty());
    assert_eq!(
        apply("A=1\nB=\"oops\nC=3\n", &[added("C", "3")]),
        "A=1\nB=\"oops\nC=3\n"
    );
}

#[test]
fn apply_never_writes_a_key_that_is_not_a_name() {
    for key in ["A\nEVIL=1", "", "B-C", "A B", "A=B"] {
        assert_eq!(apply("A=1\n", &[added(key, "x")]), "A=1\n", "key {key:?}");
    }
}

#[test]
fn diff_skips_keys_that_already_match() {
    let desired = vec![
        ("APP_URL".to_string(), "https://shop.test".to_string()),
        ("DB_HOST".to_string(), "127.0.0.1".to_string()),
        ("DB_DATABASE".to_string(), "shop".to_string()),
    ];
    assert_eq!(
        diff(SAMPLE, &desired),
        vec![
            change("APP_URL", "http://localhost", "https://shop.test"),
            added("DB_DATABASE", "shop"),
        ]
    );
    assert!(diff(SAMPLE, &[("DB_HOST".into(), "127.0.0.1".into())]).is_empty());
    let want = [("APP_URL".to_string(), "https://shop.test".to_string())];
    assert!(
        diff("export APP_URL=\"https://shop.test\"\n", &want).is_empty(),
        "an export line already holding the value is no change"
    );
}

fn change(key: &str, from: &str, to: &str) -> EnvChange {
    EnvChange {
        key: key.to_string(),
        from: Some(from.to_string()),
        to: to.to_string(),
    }
}

fn added(key: &str, to: &str) -> EnvChange {
    EnvChange {
        key: key.to_string(),
        from: None,
        to: to.to_string(),
    }
}
