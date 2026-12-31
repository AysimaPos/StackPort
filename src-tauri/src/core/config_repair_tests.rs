use super::*;
use crate::core::paths::Paths;

#[test]
fn unreadable_config_is_backed_up_and_replaced_by_defaults() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(paths.config_file(), "{ this is not json").unwrap();

    let store = ConfigStore::load_or_default(&paths).unwrap();

    assert_eq!(store.get(), AppConfig::default());
    let backups: Vec<String> = std::fs::read_dir(paths.backups())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(backups.len(), 1, "expected the broken file to be kept");
    assert!(backups[0].starts_with("stackport.json.bak-"), "{backups:?}");
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("backups/config").join(&backups[0])).unwrap(),
        "{ this is not json"
    );
    // the store rewrote a valid file, so the next load is clean
    assert_eq!(
        ConfigStore::load_or_default(&paths).unwrap().get().language,
        "tr"
    );
}

/// A hand edit that upper-cases a TLD used to be silently fatal: `ssl::leaf::default_sans` and
/// `nginx::conf` both compare lower-case names, so `TEST` produced a certificate and a vhost for
/// a suffix nothing ever matched — HTTPS simply stopped working for it, with no message anywhere.
/// Load repairs the list instead of rejecting the file.
#[test]
fn an_upper_case_tld_is_lower_cased_on_load_and_logged() {
    let mut two_defects: AppConfig =
        serde_json::from_str(r#"{"version":1,"tlds":["TEST","bad tld"]}"#).unwrap();
    assert_eq!(repair_in_place(&mut two_defects), 2);
    assert_eq!(two_defects.tlds, vec!["test".to_string()]);

    // The same list with the lower-case twin spelled out as well: three entries, three repairs
    // (one lower-cased, one duplicate dropped, one invalid dropped), same surviving list.
    let mut three_defects: AppConfig =
        serde_json::from_str(r#"{"version":1,"tlds":["TEST","test","bad tld"]}"#).unwrap();
    assert_eq!(repair_in_place(&mut three_defects), 3);
    assert_eq!(three_defects.tlds, vec!["test".to_string()]);

    let mut clean = AppConfig::default();
    assert_eq!(repair_in_place(&mut clean), 0);
    assert_eq!(clean, AppConfig::default());
}

#[test]
fn a_repaired_config_is_written_back() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    std::fs::write(
        paths.config_file(),
        r#"{"version":1,"tlds":["TEST","bad tld"],"restartPolicy":{"maxRestarts":99}}"#,
    )
    .unwrap();

    let store = ConfigStore::load_or_default(&paths).unwrap();

    assert_eq!(store.get().tlds, vec!["test".to_string()]);
    let on_disk: AppConfig =
        serde_json::from_str(&std::fs::read_to_string(paths.config_file()).unwrap()).unwrap();
    assert_eq!(on_disk.tlds, vec!["test".to_string()]);
    assert_eq!(on_disk.restart_policy.max_restarts, 20);
}

/// Loading is not a write. The file the user is editing keeps its bytes (and its mtime) unless
/// load actually had to repair something.
#[test]
fn a_config_that_needs_no_repair_is_not_rewritten() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let hand_written = r#"{"version":1,"language":"en"}"#;
    std::fs::write(paths.config_file(), hand_written).unwrap();
    let before = std::fs::metadata(paths.config_file())
        .unwrap()
        .modified()
        .unwrap();

    let store = ConfigStore::load_or_default(&paths).unwrap();

    assert_eq!(store.get().language, "en");
    assert_eq!(
        std::fs::read_to_string(paths.config_file()).unwrap(),
        hand_written,
        "load must not rewrite a file it had nothing to repair"
    );
    assert_eq!(
        std::fs::metadata(paths.config_file())
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
}

#[test]
fn restart_policy_values_outside_the_range_are_clamped() {
    let mut too_many: AppConfig = serde_json::from_str(
        r#"{"version":1,"restartPolicy":{"maxRestarts":9999,"windowSeconds":1}}"#,
    )
    .unwrap();
    assert_eq!(repair_in_place(&mut too_many), 2);
    assert_eq!(too_many.restart_policy.max_restarts, 20);
    assert_eq!(too_many.restart_policy.window_seconds, 10);

    let mut too_long: AppConfig =
        serde_json::from_str(r#"{"version":1,"restartPolicy":{"windowSeconds":100000}}"#).unwrap();
    assert_eq!(repair_in_place(&mut too_long), 1);
    assert_eq!(too_long.restart_policy.window_seconds, 3600);
}

fn mode_of(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Review I1: the repair branch is the only write in the store that replaces bytes the user
/// typed. Overwriting `"Local Dev"` out of existence with nothing but a `log::warn!` line to show
/// for it turns a recoverable hand-edit mistake into an unrecoverable one — CLAUDE.md §4.3 wants
/// a `*.bak-<timestamp>` for exactly this file class.
#[test]
fn a_repaired_config_is_backed_up_before_it_is_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let original = r#"{"version":1,"tlds":["TEST","Local Dev"]}"#;
    std::fs::write(paths.config_file(), original).unwrap();

    let store = ConfigStore::load_or_default(&paths).unwrap();

    assert_eq!(store.get().tlds, vec!["test".to_string()]);
    let backups: Vec<std::path::PathBuf> = std::fs::read_dir(paths.backups())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert_eq!(backups.len(), 1, "exactly one new backup: {backups:?}");
    assert!(
        backups[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("stackport.json.bak-"),
        "{backups:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&backups[0]).unwrap(),
        original,
        "the backup holds the user's own bytes, not the repaired ones"
    );
}

/// A list every entry of which is invalid would otherwise be persisted empty: the user loses
/// `.test` and the Sites page offers only `.localhost`, silently. A list the user emptied *on
/// purpose* — `dns_remove_tld` lets the last suffix go — is not a defect and must survive a
/// restart, so the fallback fires only when the repair pass is what emptied it.
#[test]
fn a_repair_that_empties_the_tld_list_falls_back_to_the_default() {
    let mut all_bad: AppConfig =
        serde_json::from_str(r#"{"version":1,"tlds":["Test Sitesi","local"]}"#).unwrap();
    assert_eq!(repair_in_place(&mut all_bad), 3);
    assert_eq!(all_bad.tlds, vec!["test".to_string()]);

    let mut deliberately_empty: AppConfig =
        serde_json::from_str(r#"{"version":1,"tlds":[]}"#).unwrap();
    assert_eq!(repair_in_place(&mut deliberately_empty), 0);
    assert!(deliberately_empty.tlds.is_empty());
}

/// `stackport.json` holds `mysql.rootPassword` in plaintext and every write goes out `0o600`.
/// Load used to rewrite the file on every start and so re-applied the mode; now that a healthy
/// config is left alone, a file recreated by `cp` or `>` under the default umask would keep
/// `0644` — readable by any other local account — until the next settings save. Tightening the
/// mode is not a content rewrite, so the bytes and the mtime still stand.
#[test]
fn a_config_file_other_accounts_can_read_is_tightened_at_load() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let hand_written = r#"{"version":1,"language":"en"}"#;
    std::fs::write(paths.config_file(), hand_written).unwrap();
    fsx::set_mode(&paths.config_file(), 0o644).unwrap();

    let store = ConfigStore::load_or_default(&paths).unwrap();

    assert_eq!(store.get().language, "en");
    assert_eq!(mode_of(&paths.config_file()), 0o600);
    assert_eq!(
        std::fs::read_to_string(paths.config_file()).unwrap(),
        hand_written,
        "tightening the mode is not a rewrite"
    );
    assert_eq!(
        std::fs::read_dir(paths.backups()).unwrap().count(),
        0,
        "and not a backup either"
    );
}

/// Both nginx size values are pasted verbatim into a config file, so a hand edit like
/// `"256 mb"` would make every `nginx -t` and every start fail. Load repairs them instead.
#[test]
fn invalid_nginx_sizes_are_repaired_on_load() {
    let mut c: AppConfig = serde_json::from_str(
        r#"{"version":1,"nginx":{"clientMaxBodySize":"256 mb","phpMyAdminClientMaxBodySize":"big"}}"#,
    )
    .unwrap();
    assert_eq!(repair_in_place(&mut c), 2);
    assert_eq!(c.nginx.client_max_body_size, "256m");
    assert_eq!(c.nginx.php_my_admin_client_max_body_size, "256m");
}

/// nginx parses a size into an `off_t` and rejects one that overflows it, so a value with
/// twenty digits is not a size — it makes every `nginx -t` and every start fail. Load repairs
/// it like any other invalid size.
#[test]
fn an_oversized_nginx_body_size_is_repaired_on_load() {
    let mut c: AppConfig = serde_json::from_str(
        r#"{"version":1,"nginx":{"phpMyAdminClientMaxBodySize":"99999999999999999999"}}"#,
    )
    .unwrap();
    assert_eq!(repair_in_place(&mut c), 1);
    assert_eq!(c.nginx.php_my_admin_client_max_body_size, "256m");
}
