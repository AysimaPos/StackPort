//! Every sentence for the user has to exist in both languages. The compiler cannot see a plain
//! Turkish string that reaches the screen, so the shipped sources are read here.
use std::path::{Path, PathBuf};

const TURKISH: &str = "çğıöşüÇĞİÖŞÜ";

/// Sources that hold both languages in a way of their own.
const EXEMPT: [&str; 2] = [
    "tray/labels.rs", // the menu's own two-column table
    "dns/service.rs", // `DNS_NAME`, which that table and `src/lib/names.ts` translate by id
];

/// What takes a sentence for the user as its first argument.
const SPEAKERS: [&str; 5] = [
    ".hint(",
    "AppError::invalid(",
    "AppError::internal(",
    "AppError::not_found(",
    "AppError::io(",
];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn is_test_source(name: &str) -> bool {
    ["test", "harness.rs"]
        .iter()
        .any(|part| name.contains(part))
}

/// `AppError::new(ErrorKind::Io, ` — the message comes next.
fn after_error_kind(call: &str) -> bool {
    let Some((before, kind)) = call.rsplit_once("ErrorKind::") else {
        return false;
    };
    !before.ends_with("io::")
        && kind
            .strip_suffix(',')
            .is_some_and(|k| k.chars().all(char::is_alphanumeric))
}

/// The string literals of `source` with the code in front of each. Comments are left out, and
/// everything from the first inline test module on.
fn literals(source: &str) -> Vec<(String, String)> {
    let source = source.split("#[cfg(any(test,").next().unwrap_or(source);
    let shipped = ["mod ", "pub mod ", "pub(crate) mod "]
        .map(|module| format!("#[cfg(test)]\n{module}"))
        .iter()
        .fold(source, |code, tests| {
            code.split(tests.as_str()).next().unwrap_or(code)
        });
    let code: String = shipped
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let (mut out, mut before, mut chars) = (Vec::new(), String::new(), code.chars().peekable());
    while let Some(c) = chars.next() {
        if c == '\'' && chars.peek() == Some(&'"') {
            chars.next();
            continue;
        }
        if c != '"' {
            before.push(c);
            continue;
        }
        let mut text = String::new();
        while let Some(c) = chars.next().filter(|c| *c != '"') {
            text.push(c);
            if c == '\\' {
                text.extend(chars.next());
            }
        }
        out.push((before.trim_end().to_string(), text));
        before.push('"');
    }
    out
}

#[test]
fn no_sentence_for_the_user_is_in_one_language_only() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Vec::new();
    files(&src, &mut sources);
    let mut found = Vec::new();
    for path in sources {
        let name = path.strip_prefix(&src).unwrap().display().to_string();
        if is_test_source(&name) || EXEMPT.contains(&name.as_str()) {
            continue;
        }
        for (before, text) in literals(&std::fs::read_to_string(&path).unwrap()) {
            let translated = before.ends_with("msg!(") || before.ends_with("Pair(");
            let turkish = text.contains(|c| TURKISH.contains(c));
            let call = before.strip_suffix("format!(").unwrap_or(&before);
            let call = call.trim_end();
            let spoken = after_error_kind(call) || SPEAKERS.iter().any(|s| call.ends_with(s));
            if !translated && (turkish || spoken) {
                found.push(format!("{name}: {text}"));
            }
        }
    }
    assert!(found.is_empty(), "use msg!:\n{}", found.join("\n"));
}

#[test]
fn what_a_template_says_goes_through_t() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
    let mut sources = Vec::new();
    files(&dir, &mut sources);
    for path in sources.iter().filter(|p| !p.ends_with("manifest.json")) {
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let turkish = line.contains(|c| TURKISH.contains(c));
            assert!(
                !turkish || line.contains("{{ t(\""),
                "{}: {line}",
                path.display()
            );
        }
    }
}
