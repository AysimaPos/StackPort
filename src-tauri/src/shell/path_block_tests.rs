use super::*;
use std::path::{Path, PathBuf};

pub(super) const ROOT: &str = "/Applications/StackPort";

pub(super) fn tmp_home() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn the_block_is_exactly_four_lines_and_exports_the_root_bin() {
    let block = block_body(Path::new(ROOT));
    let lines: Vec<&str> = block.lines().collect();
    assert_eq!(lines.len(), 4, "{block}");
    assert_eq!(lines[0], BEGIN);
    assert!(lines[1].starts_with('#'));
    assert_eq!(
        lines[2],
        r#"export PATH="/Applications/StackPort/bin:$PATH""#
    );
    assert_eq!(lines[3], END);
}

#[test]
fn an_empty_or_unmarked_file_has_no_block() {
    assert_eq!(block_range(""), BlockRange::None);
    assert_eq!(state_of("", Path::new(ROOT)), BlockState::Missing);
    assert_eq!(
        state_of("export PATH=\"/opt/homebrew/bin:$PATH\"\n", Path::new(ROOT)),
        BlockState::Missing
    );
}

#[test]
fn a_block_for_this_root_is_ok_and_one_for_another_root_is_stale() {
    let mine = format!("# top\n\n{}\n", block_body(Path::new(ROOT)));
    assert_eq!(state_of(&mine, Path::new(ROOT)), BlockState::Ok);
    assert_eq!(exported_root(&mine).as_deref(), Some(ROOT));

    let elsewhere = block_body(Path::new("/Users/h/StackPort"));
    assert_eq!(
        state_of(&elsewhere, Path::new(ROOT)),
        BlockState::Stale {
            root: "/Users/h/StackPort".into()
        }
    );
}

#[test]
fn unbalanced_markers_are_broken_and_are_never_rewritten() {
    let only_begin = format!("{BEGIN}\nexport PATH=\"x\"\n");
    let only_end = format!("export PATH=\"x\"\n{END}\n");
    let twice = format!(
        "{}\n{}\n",
        block_body(Path::new(ROOT)),
        block_body(Path::new(ROOT))
    );
    let reversed = format!("{END}\nexport PATH=\"x\"\n{BEGIN}\n");
    for text in [&only_begin, &only_end, &twice, &reversed] {
        assert_eq!(block_range(text), BlockRange::Broken, "{text}");
        assert_eq!(state_of(text, Path::new(ROOT)), BlockState::Broken);
        let err = with_block(text, Path::new(ROOT)).unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::ConfigInvalid);
        assert!(without_block(text).is_err());
    }
}

#[test]
fn adding_a_block_keeps_the_rest_of_the_file_and_is_idempotent() {
    let before = "# my zshrc\nalias ll='ls -la'\n";
    let once = with_block(before, Path::new(ROOT)).unwrap();
    assert!(once.starts_with("# my zshrc\nalias ll='ls -la'\n\n"));
    assert!(once.ends_with(&format!("{END}\n")));
    let twice = with_block(&once, Path::new(ROOT)).unwrap();
    assert_eq!(twice, once, "a second enable changes nothing");
}

#[test]
fn a_stale_block_is_replaced_in_place_without_moving_its_neighbours() {
    let before = format!(
        "# top\n{}\n# bottom\n",
        block_body(Path::new("/Users/h/Old StackPort"))
    );
    let after = with_block(&before, Path::new(ROOT)).unwrap();
    assert!(after.starts_with("# top\n"));
    assert!(after.ends_with("# bottom\n"));
    assert_eq!(state_of(&after, Path::new(ROOT)), BlockState::Ok);
    assert!(!after.contains("Old StackPort"));
}

#[test]
fn removing_the_block_takes_its_blank_separator_with_it() {
    let before = "# my zshrc\n";
    let with = with_block(before, Path::new(ROOT)).unwrap();
    assert_eq!(without_block(&with).unwrap(), before);
    // and a file that held nothing else comes back empty rather than as a lone newline
    let only = format!("{}\n", block_body(Path::new(ROOT)));
    assert_eq!(without_block(&only).unwrap(), "");
    // nothing to remove is not an error
    assert_eq!(without_block("alias ll='ls'\n").unwrap(), "alias ll='ls'\n");
}

#[test]
fn block_state_serialises_as_a_tagged_object() {
    let json = serde_json::to_value(BlockState::Stale { root: "/x".into() }).unwrap();
    assert_eq!(json["state"], "stale");
    assert_eq!(json["root"], "/x");
    assert_eq!(serde_json::to_value(BlockState::Ok).unwrap()["state"], "ok");
}

// --- Fix round 1 ---------------------------------------------------------------------------

#[test]
fn an_ordinary_root_renders_the_same_four_lines_as_before() {
    let expected = format!(
        "{BEGIN}\n# Bu blok StackPort tarafından yönetilir; elle düzenleme.\nexport PATH=\"{ROOT}/bin:$PATH\"\n{END}"
    );
    assert_eq!(block_body(Path::new(ROOT)), expected);
}

#[test]
fn a_root_with_shell_metacharacters_is_written_escaped_and_still_recognised() {
    let nasty = "/tmp/x/St$HOME\"q`id`";
    let root = Path::new(nasty);
    let block = block_body(root);
    // the dangerous characters must not reach the file unescaped
    assert!(block.contains(r"\$HOME"), "{block}");
    assert!(block.contains("\\\""), "{block}");
    assert!(block.contains("\\`"), "{block}");

    // the rendered line is still a single, syntactically valid shell statement
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("zshrc");
    std::fs::write(&file, format!("{block}\n")).unwrap();
    let status = std::process::Command::new("/bin/sh")
        .arg("-n")
        .arg(&file)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "rendered block is not valid shell: {block}"
    );

    let text = format!("{block}\n");
    assert_eq!(state_of(&text, root), BlockState::Ok);
    assert_eq!(exported_root(&text).as_deref(), Some(nasty));
}

#[test]
fn a_root_with_a_newline_is_refused_and_nothing_is_written() {
    let home = tmp_home();
    let root_dir = tempfile::tempdir().unwrap();
    let backups = root_dir.path().join("backups/shell");
    std::fs::write(home.path().join(".zshrc"), "# mine\n").unwrap();

    let bad_root = PathBuf::from("/tmp/x/St\nAck");
    let err = enable(home.path(), &bad_root, &backups).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(
        std::fs::read_to_string(home.path().join(".zshrc")).unwrap(),
        "# mine\n",
        "nothing is written when the root itself cannot be rendered"
    );
    assert!(!backups.exists());
}

/// `append_block` writes its separator and its block with `\n`, so a CRLF startup file ends up
/// with one LF-separated block at the bottom and every line that was already in it keeps its
/// `\r\n`. Documented rather than "fixed": zsh does not read a CRLF `.zshrc` happily in the first
/// place, and rewriting the user's own line endings for them would be the bigger surprise.
#[test]
fn append_block_into_a_crlf_file_is_documented_not_silently_mixed() {
    let before = "# windows profile\r\nalias ll='ls -la'\r\n";

    let with = with_block(before, Path::new(ROOT)).unwrap();

    assert!(
        with.starts_with(before),
        "nothing already in the file is rewritten: {with:?}"
    );
    assert_eq!(
        &with[before.len()..],
        &format!("\n{}\n", block_body(Path::new(ROOT))),
        "one LF separator and the block, both in LF"
    );
    assert_eq!(
        without_block(&with).unwrap(),
        before,
        "and taking it out again restores the file byte for byte"
    );
}
