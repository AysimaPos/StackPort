//! What StackPort wrote into files it does not generate again, in the language chosen now.
//!
//! `php.ini`, `my.cnf` and `custom/http.conf` are the user's once they exist, so nothing here
//! renders them: a line changes only while it still reads exactly as StackPort wrote it.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::core::errors::AppResult;
use crate::core::fsx;
use crate::core::lang::{self, Language};
use crate::core::paths::Paths;
use crate::core::text::{Pair, Text};
use crate::nginx::conf::CUSTOM_HTTP_HEADER;
use crate::nginx::sites::{CUSTOM_README, CUSTOM_README_TEXT};
use crate::php::ini::{ADDED_COMMENT, SOCKET_SYNC_COMMENT};
use crate::shell::shims::COMPOSER_SHIM;
use crate::templates::worded_lines;

fn lines_of(pair: Pair) -> impl Iterator<Item = Text> {
    pair.0
        .lines()
        .zip(pair.1.lines())
        .map(|(tr, en)| Text::build(|| tr.into(), || en.into()))
}

fn dirs_in(dir: PathBuf) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// Each file with the lines StackPort may have put into it.
fn worded_files(paths: &Paths) -> Vec<(PathBuf, Vec<Text>)> {
    let mut ini = worded_lines("php.ini");
    ini.extend([ADDED_COMMENT.into(), SOCKET_SYNC_COMMENT.into()]);
    let mut out = Vec::new();
    for dir in dirs_in(paths.config().join("php")) {
        for (name, lines) in [
            ("php.ini", ini.clone()),
            ("php-fpm.conf", worded_lines("php-fpm.conf")),
        ] {
            out.push((dir.join(format!("{name}.default")), lines.clone()));
            out.push((dir.join(name), lines));
        }
    }
    for dir in dirs_in(paths.config().join("mysql")) {
        for name in ["my.cnf", "my.cnf.default"] {
            out.push((dir.join(name), worded_lines("my.cnf")));
        }
    }
    let readme: Vec<Text> = lines_of(CUSTOM_README_TEXT).collect();
    for dir in dirs_in(paths.nginx_sites_dir()) {
        out.push((dir.join(CUSTOM_README), readme.clone()));
    }
    let http = paths.nginx_config_dir().join("custom").join("http.conf");
    out.push((http, lines_of(CUSTOM_HTTP_HEADER).collect()));
    let composer = paths.bin().join(COMPOSER_SHIM);
    out.push((composer, worded_lines("shim-composer")));
    // Only regular files: a rename would put a copy in the place of a link the user made.
    out.retain(|(file, _)| std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file()));
    out
}

fn reworded(text: &str, lines: &[Text]) -> String {
    let reads = |line: &Text, body: &str| {
        [Language::Tr, Language::En]
            .iter()
            .any(|language| lang::with(*language, || line.as_str() == body))
    };
    text.split_inclusive('\n')
        .map(|found| {
            let body = found.trim_end_matches(['\r', '\n']);
            match lines.iter().find(|line| reads(line, body)) {
                Some(line) => format!("{line}{}", &found[body.len()..]),
                None => found.to_string(),
            }
        })
        .collect()
}

/// Keeps the file's mode and its date: "restart MySQL" is decided by comparing the date of
/// `my.cnf` with the start of mysqld, and a comment is no reason to restart anything. No backup
/// either: nothing is lost, and going back and forth would push the user's own ones out.
fn refresh_file(file: &Path, lines: &[Text]) -> AppResult<()> {
    let text = fsx::read_string(file)?;
    let new = reworded(&text, lines);
    if new == text {
        return Ok(());
    }
    let before = std::fs::metadata(file)?;
    let mode = before.permissions().mode() & 0o777;
    fsx::write_atomic_with_mode(file, new.as_bytes(), mode)?;
    let written = std::fs::File::options().write(true).open(file)?;
    Ok(written.set_modified(before.modified()?)?)
}

/// Best effort: a file that cannot be rewritten only keeps the language it was written in.
pub fn refresh(paths: &Paths) {
    for (file, lines) in worded_files(paths) {
        if let Err(e) = refresh_file(&file, &lines) {
            log::warn!("{} keeps its previous language: {e}", file.display());
        }
    }
}

#[cfg(test)]
#[path = "wording_tests.rs"]
mod tests;
