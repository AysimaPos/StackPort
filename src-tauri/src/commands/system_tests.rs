use super::*;
use crate::process::cmd::fake::{fail, ok, FakeRunner};

#[test]
fn open_terminal_runs_open_with_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(tmp.path()).unwrap();
    let fake = FakeRunner::new(vec![ok("")]);

    open_terminal_blocking(&fake, &dir.display().to_string()).unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "/usr/bin/open");
    assert_eq!(
        calls[0].args,
        vec![
            "-a".to_string(),
            "Terminal".to_string(),
            dir.display().to_string()
        ],
        "the folder travels as ONE argument, never through a shell"
    );
    assert_eq!(calls[0].stdin, None);
}

#[test]
fn open_terminal_refuses_a_path_that_is_not_a_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("notes.txt");
    std::fs::write(&file, b"x").unwrap();
    let fake = FakeRunner::new(Vec::new());

    for candidate in [file, tmp.path().join("gone")] {
        let err = open_terminal_blocking(&fake, &candidate.display().to_string()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::InvalidInput, "{}", candidate.display());
        assert!(err.message.contains("Klasör bulunamadı"), "{}", err.message);
    }
    assert!(fake.calls().is_empty(), "nothing is run for a bad path");
}

#[test]
fn a_failing_open_is_reported_with_its_stderr() {
    let tmp = tempfile::tempdir().unwrap();
    let fake = FakeRunner::new(vec![fail(1, "Unable to find application named 'Terminal'")]);

    let err = open_terminal_blocking(&fake, &tmp.path().display().to_string()).unwrap_err();

    assert_eq!(err.kind, ErrorKind::ProcessFailed);
    assert!(
        err.details
            .as_deref()
            .unwrap_or_default()
            .contains("Unable to find application"),
        "{:?}",
        err.details
    );
}

#[test]
fn clt_installed_with_accepts_either_the_clt_path_or_an_xcode_developer_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let clang = tmp.path().join("CommandLineTools/usr/bin/clang");
    let dev_dir = tmp.path().join("Xcode.app/Contents/Developer");

    assert!(!clt_installed_with(&clang, None));
    assert!(!clt_installed_with(&clang, Some(dev_dir.clone())));

    std::fs::create_dir_all(clang.parent().unwrap()).unwrap();
    std::fs::write(&clang, b"").unwrap();
    assert!(
        clt_installed_with(&clang, None),
        "the plain CLT clang path is enough on its own"
    );

    let missing_clt = tmp.path().join("nope/usr/bin/clang");
    std::fs::create_dir_all(dev_dir.join("usr/bin")).unwrap();
    std::fs::write(dev_dir.join("usr/bin/clang"), b"").unwrap();
    assert!(
        clt_installed_with(&missing_clt, Some(dev_dir)),
        "an Xcode-provided toolchain counts too"
    );
}

// ---- final fix wave, M4: the webview names a site, never a folder ----

/// A StackPort root holding one site whose project folder really exists.
fn root_with_site(tmp: &std::path::Path) -> (crate::core::paths::Paths, std::path::PathBuf) {
    let paths = crate::core::paths::Paths::new(tmp.join("root"));
    paths.ensure_layout().unwrap();
    let project = tmp.join("projects/shop");
    std::fs::create_dir_all(&project).unwrap();
    let site = crate::sites::model::Site {
        id: "shop".into(),
        name: "Shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: std::fs::canonicalize(&project).unwrap(),
        public_path: "public".into(),
        kind: crate::sites::model::SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: true,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    };
    let path = site.path.clone();
    crate::sites::store::save(&paths, &[site]).unwrap();
    (paths, path)
}

#[test]
fn a_site_id_opens_that_sites_own_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, project) = root_with_site(tmp.path());
    let fake = FakeRunner::new(vec![ok("")]);

    open_site_terminal_blocking(&paths, &fake, "shop").unwrap();

    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].args,
        vec![
            "-a".to_string(),
            "Terminal".to_string(),
            project.display().to_string()
        ],
        "the folder comes from sites.json, as ONE argument"
    );
}

#[test]
fn an_unknown_site_id_is_not_found_and_runs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, _) = root_with_site(tmp.path());
    let fake = FakeRunner::new(Vec::new());

    let err = open_site_terminal_blocking(&paths, &fake, "../../etc").unwrap_err();

    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(err.hint.is_some(), "the user is told what to do next");
    assert!(fake.calls().is_empty(), "nothing is run for an unknown id");
}

#[test]
fn an_unreadable_site_list_keeps_its_own_error() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, _) = root_with_site(tmp.path());
    std::fs::write(paths.sites_file(), b"{ not json").unwrap();
    let fake = FakeRunner::new(Vec::new());

    let err = open_site_terminal_blocking(&paths, &fake, "shop").unwrap_err();

    assert_eq!(
        err.kind,
        ErrorKind::ConfigInvalid,
        "a broken sites.json must not read as 'no such site'"
    );
    assert!(fake.calls().is_empty());
}

/// `df -k` on macOS: the Available column is the fourth field of the row under the header.
#[test]
fn parse_df_k_reads_the_available_column() {
    let out = "Filesystem   1024-blocks      Used Available Capacity iused      ifree %iused  Mounted on\n\
               /dev/disk3s1s1 483816604  10123456 123456789     8%  502345 1234567890    0%   /\n";
    assert_eq!(parse_df_k(out, Path::new("/")), Some(123_456_789u64 * 1024));
}

/// A device name longer than the column wraps onto its own line and the numbers follow on the
/// next one; the row has to be re-joined before the fourth field means anything.
#[test]
fn parse_df_k_joins_a_wrapped_header_row() {
    let out = "Filesystem     1K-blocks    Used Available Use% Mounted on\n\
               /dev/mapper/a-very-long-volume-name-that-wraps\n\
               \x20                1234567  123456    987654  12% /\n";
    assert_eq!(parse_df_k(out, Path::new("/")), Some(987_654u64 * 1024));
}

#[test]
fn parse_df_k_returns_none_for_garbage_for_a_missing_column_and_for_a_one_line_output() {
    assert_eq!(parse_df_k("", Path::new("/")), None);
    assert_eq!(parse_df_k("saçmalık", Path::new("/")), None);
    assert_eq!(
        parse_df_k(
            "Filesystem   1024-blocks      Used Available Capacity iused ifree %iused Mounted on\n",
            Path::new("/")
        ),
        None,
        "a header with no row under it"
    );
    assert_eq!(
        parse_df_k(
            "Filesystem 1024-blocks Used Available\n/dev/disk1 100 200\n",
            Path::new("/")
        ),
        None,
        "a row that never reaches a fourth field"
    );
    assert_eq!(
        parse_df_k(
            "Filesystem 1024-blocks Used Available Capacity iused ifree %iused Mounted on\n\
             /dev/disk1 100 200 çok 5% 1 2 3% /\n",
            Path::new("/")
        ),
        None,
        "a non-numeric Available column"
    );
}
