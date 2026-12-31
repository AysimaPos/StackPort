use super::catalog_tests::fixture;
use super::*;
use crate::sites::model::SiteKind;
use std::os::unix::fs::PermissionsExt;

#[test]
fn the_app_log_is_still_last() {
    let f = fixture();
    f.save_sites(&[f.site("shop", "shop.test", SiteKind::Laravel)]);
    let sources = f.sources();

    let php_sources: Vec<&LogSource> = sources.iter().filter(|s| s.group == "php-fpm").collect();
    assert!(!php_sources.is_empty());
    assert!(php_sources
        .iter()
        .all(|s| s.series.as_deref() == Some("8.4")));
    assert!(php_sources.iter().any(|s| s.label_key == "php.fpm"));

    let last = sources.last().unwrap();
    assert_eq!(
        (
            last.group.as_str(),
            last.label_key.as_str(),
            last.series.as_deref()
        ),
        ("app", "app", None)
    );
    let json = serde_json::to_value(last).unwrap();
    assert!(json["labelKey"].is_string() && json["series"].is_null());

    // Order: runtimes, then sites, then the application log.
    let groups: Vec<&str> = sources.iter().map(|s| s.group.as_str()).collect();
    let first_site = groups.iter().position(|g| *g == "site").unwrap();
    assert!(groups[..first_site].iter().all(|g| *g != "app"));
    assert_eq!(groups.last(), Some(&"app"));
}

// ---- Plan 06, Task 8: the rotated application logs ----

/// `tauri-plugin-log` rotates `stackport.log` to `stackport_<date>.log` next to it. Those files
/// hold the reason for whatever went wrong before the last restart, so the Logs page has to be
/// able to reach them.
#[test]
fn rotated_app_logs_are_listed_after_the_live_one() {
    let f = fixture();
    let dir = f.app_log.parent().unwrap();
    for name in ["stackport_2026-09-01.log", "stackport_2026-09-02.log"] {
        std::fs::write(dir.join(name), b"rotated").unwrap();
    }
    // Neither of these is a rotated log: one is a directory, the other is not ours.
    std::fs::create_dir_all(dir.join("stackport_dir.log")).unwrap();
    std::fs::write(dir.join("other.log"), b"someone else's").unwrap();

    let app: Vec<LogSource> = f
        .sources()
        .into_iter()
        .filter(|s| s.group == "app")
        .collect();

    assert_eq!(
        app.iter().map(|s| s.id.clone()).collect::<Vec<String>>(),
        vec![
            APP_SOURCE_ID.to_string(),
            "app:stackport_2026-09-02.log".to_string(),
            "app:stackport_2026-09-01.log".to_string(),
        ],
        "the live log first, then the rotated ones newest first"
    );
    assert_eq!(app[0].label_key, "app");
    assert!(app[1..].iter().all(|s| s.label_key == "app.rotated"));
    assert_eq!(app[1].label, "stackport_2026-09-02.log");
    assert_eq!(app_source_id("stackport_2026-09-02.log"), app[1].id);
}

#[test]
fn a_rotated_app_log_resolves_under_the_app_log_directory() {
    let f = fixture();
    let dir = f.app_log.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("stackport_2026-09-01.log"), b"rotated").unwrap();

    assert_eq!(
        resolve(&f.rt, &f.app_log, "app:stackport_2026-09-01.log"),
        Some((dir.join("stackport_2026-09-01.log"), dir.clone()))
    );
    assert_eq!(
        resolve(&f.rt, &f.app_log, APP_SOURCE_ID),
        Some((f.app_log.clone(), dir)),
        "and the live one still answers"
    );
}

#[test]
fn label_key_for_an_app_file_that_is_not_the_live_log_is_the_rotated_one() {
    assert_eq!(label_key_for("app", "stackport.log"), "app");
    assert_eq!(
        label_key_for("app", "stackport_2026-09-01.log"),
        "app.rotated"
    );
}

/// Fix round 1 (review M7): `resolve` answers the live id from the live entry alone, so the Logs
/// page's once-a-second poll does not pay for a `read_dir` of the log directory.
///
/// There is **no observable behavioural difference** between the two implementations — the
/// equality match would have found the same entry at the head of the rotated family — so this
/// cannot be made to fail by removing the short-circuit. What it does pin is that the
/// short-circuit still answers with exactly the live log: with rotated siblings present, and even
/// when the directory cannot be listed at all.
#[test]
fn the_live_app_log_resolves_from_its_own_entry() {
    let f = fixture();
    let dir = f.app_log.parent().unwrap().to_path_buf();
    std::fs::write(dir.join("stackport_2026-09-01.log"), b"rotated").unwrap();

    assert_eq!(
        resolve(&f.rt, &f.app_log, APP_SOURCE_ID),
        Some((f.app_log.clone(), dir.clone())),
        "with rotated siblings next to it"
    );

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let unlistable = resolve(&f.rt, &f.app_log, APP_SOURCE_ID);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(
        unlistable,
        Some((f.app_log.clone(), dir)),
        "and with no listing to be had"
    );
}
