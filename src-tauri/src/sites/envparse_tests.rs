use super::*;
use crate::sites::envfile::{get, quote_value};

/// Values that have to survive a write/read round trip unchanged.
const AWKWARD: &[&str] = &[
    "",
    " ",
    "plain",
    "https://shop.test",
    "base64:aB+/9c=",
    "pa ss",
    "has#hash",
    "#leading",
    "trailing ",
    "quo\"te",
    "sin'gle",
    "dollar$sign",
    "${APP_NAME}",
    "back\\slash",
    "eq=uals",
    "line\nbreak",
    "crlf\r\nvalue",
    "tab\tsep",
    "Türkçe ığüşöç",
    "a=b#c d 'x' \"y\" $z\\",
];

/// `(key, value, first_line, last_line, head_len)` — easier to read than a wall of structs.
fn scan(text: &str) -> Vec<(String, String, usize, usize, usize)> {
    entries(text)
        .into_iter()
        .map(|e| (e.key, e.value, e.first_line, e.last_line, e.head_len))
        .collect()
}

fn at(
    key: &str,
    value: &str,
    first: usize,
    last: usize,
    head: usize,
) -> (String, String, usize, usize, usize) {
    (key.to_string(), value.to_string(), first, last, head)
}

#[test]
fn assignments_carry_the_lines_they_sit_on() {
    let text = "A=1\n# a comment\n\nB = two\nC=3";
    assert_eq!(
        scan(text),
        vec![
            at("A", "1", 0, 0, 2),
            at("B", "two", 3, 3, 3),
            at("C", "3", 4, 4, 2),
        ]
    );
    assert_eq!(
        scan("A=1\r\nB=2\r\n"),
        vec![at("A", "1", 0, 0, 2), at("B", "2", 1, 1, 2)]
    );
}

#[test]
fn a_name_may_carry_export_indentation_or_quotes() {
    assert_eq!(scan("  export A=1\n"), vec![at("A", "1", 0, 0, 11)]);
    assert_eq!(scan("export\tA=1\n"), vec![at("A", "1", 0, 0, 9)]);
    assert_eq!(scan("\"A.b\"=1\n"), vec![at("A.b", "1", 0, 0, 6)]);
    assert_eq!(scan("'A'=1\n"), vec![at("A", "1", 0, 0, 4)]);
    assert_eq!(scan("export=1\n"), vec![at("export", "1", 0, 0, 7)]);
    for line in ["A-B=1\n", "=1\n", "NOEQUALS\n", "# A=1\n", "   \n"] {
        assert!(scan(line).is_empty(), "not an assignment: {line:?}");
    }
}

#[test]
fn the_value_state_machine_matches_phpdotenv() {
    let cases = [
        ("A=\n", ""),
        ("A=   \n", ""),
        ("A=#only a comment\n", ""),
        ("A=plain\n", "plain"),
        ("A=hello world\n", "hello"),
        ("A=abc#def\n", "abc"),
        ("A=abc #def\n", "abc"),
        ("A=a=b\n", "a=b"),
        ("A=${APP_NAME}/x\n", "${APP_NAME}/x"),
        ("A='raw $HOME \\n #hash'\n", "raw $HOME \\n #hash"),
        ("A='keeps' # comment\n", "keeps"),
        ("A=\"a \\\"b\\\" \\\\ c\"\n", "a \"b\" \\ c"),
        (
            "A=\"\\t|\\n|\\r|\\v|\\f|\\$\"\n",
            "\t|\n|\r|\u{0b}|\u{0c}|$",
        ),
        ("A=\"${APP_NAME}\"\n", "${APP_NAME}"),
        ("A=\"  padded  \"\n", "  padded  "),
        ("A=\"closed\" then junk\n", "closed"),
    ];
    for (text, want) in cases {
        assert_eq!(scan(text), vec![at("A", want, 0, 0, 2)], "on {text:?}");
    }
}

#[test]
fn a_double_quoted_value_may_span_lines() {
    let text = "A=\"one\ntwo\"\nB=2\n";
    assert_eq!(
        scan(text),
        vec![at("A", "one\ntwo", 0, 1, 2), at("B", "2", 2, 2, 2)]
    );
    // a backslash-escaped quote does not close the value
    let escaped = "A=\"one\\\"\ntwo\"\nB=2\n";
    assert_eq!(
        scan(escaped),
        vec![at("A", "one\"\ntwo", 0, 1, 2), at("B", "2", 2, 2, 2)]
    );
}

#[test]
fn an_unterminated_quote_swallows_the_rest_of_the_file() {
    // phpdotenv buffers from the opening quote to the end and yields nothing for it
    assert_eq!(scan("A=1\nB=\"open\nC=3\n"), vec![at("A", "1", 0, 0, 2)]);
}

#[test]
fn an_entry_phpdotenv_would_reject_is_left_alone() {
    for line in [
        "A=\"bad \\z escape\"\n",
        "A= \"unterminated\n",
        "A='unterminated\n",
    ] {
        assert!(scan(line).is_empty(), "rejected entry: {line:?}");
    }
}

#[test]
fn duplicate_keys_are_all_reported_in_file_order() {
    assert_eq!(
        scan("A=1\nA=2\n"),
        vec![at("A", "1", 0, 0, 2), at("A", "2", 1, 1, 2)]
    );
}

#[test]
fn everything_the_writer_emits_reads_back_unchanged() {
    for value in AWKWARD {
        assert!(
            !quote_value(value).starts_with('\''),
            "the single-quoted form is never produced: {value:?}"
        );
        let alone = format!("K={}\n", quote_value(value));
        assert_eq!(
            get(&alone, "K").as_deref(),
            Some(*value),
            "round trip of {value:?} through {alone:?}"
        );
        let followed = format!("K={}\nZ=last\n", quote_value(value));
        assert_eq!(
            get(&followed, "Z").as_deref(),
            Some("last"),
            "the next line stays an entry of its own after {value:?}"
        );
    }
}

#[test]
fn the_lines_laravel_would_fail_on_are_reported() {
    assert_eq!(problems("A=1\nB=\"bad \\z\"\nC=3\n"), vec![1]);
    assert_eq!(
        problems("A=1\nB=\"oops\nC=3\n"),
        vec![1],
        "an open quote is reported on the line that opened it"
    );
    assert_eq!(problems("A=hello world\n"), vec![0]);
    assert_eq!(problems("A=\"closed\" junk\n"), vec![0]);
    assert_eq!(problems("A-B=1\n"), vec![0]);
    assert_eq!(problems("  stray words\n"), vec![0]);
    assert_eq!(problems("A=1\nB-C=2\nD=x y\n"), vec![1, 2]);
    assert!(
        problems("A=1\n# c\n\nNOEQUALS\nB='ok' # fine\n").is_empty(),
        "a bare valid name only clears a variable; Laravel still loads the file"
    );
    assert!(problems("A=\"one\ntwo\"\nB=2\n").is_empty());
}

#[test]
fn only_a_phpdotenv_name_is_a_name() {
    for good in ["APP_URL", "a.b", "Ünvan", "x9"] {
        assert!(is_valid_name(good), "{good:?}");
    }
    for bad in ["", "A B", "A-B", "A\nB", "A=B", "$A"] {
        assert!(!is_valid_name(bad), "{bad:?}");
    }
}
