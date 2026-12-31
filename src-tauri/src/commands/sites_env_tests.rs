use super::testkit::fixture;
use super::*;
use crate::commands::sites_doctor::{doctor, doctor_fix};
use crate::commands::sites_env::{env_apply, env_preview};
use crate::core::errors::ErrorKind;
use crate::sites::doctor::Check;
use crate::sites::envfile::EnvChange;
use crate::sites::model::SiteKind;

#[tokio::test(flavor = "multi_thread")]
async fn the_env_fix_copies_the_example_and_the_next_report_no_longer_complains() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    std::fs::write(
        project.join(".env.example"),
        "APP_NAME=Laravel\nAPP_KEY=\nAPP_URL=http://localhost\n",
    )
    .unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();
    assert!(doctor(&f.state, "shop".into())
        .await
        .unwrap()
        .findings
        .iter()
        .any(|finding| finding.check == Check::Env));

    let result = doctor_fix(&f.state, "shop".into(), Check::Env)
        .await
        .unwrap();

    assert_eq!(result.job_id, None);
    assert_eq!(result.command, None);
    assert!(
        !result
            .report
            .findings
            .iter()
            .any(|finding| finding.check == Check::Env),
        "{:?}",
        result.report.findings
    );
    assert!(project.join(".env").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn env_preview_lists_only_what_would_change_and_apply_backs_the_file_up() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    let before = "APP_NAME=Laravel\nAPP_KEY=base64:abc\nAPP_URL=http://localhost\n";
    std::fs::write(project.join(".env"), before).unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let changes = env_preview(&f.state, "shop".into()).await.unwrap();
    let app_url = changes
        .iter()
        .find(|c| c.key == "APP_URL")
        .expect("APP_URL is proposed");
    assert_eq!(app_url.from.as_deref(), Some("http://localhost"));
    assert_eq!(app_url.to, "https://shop.test");

    env_apply(&f.state, "shop".into(), changes).await.unwrap();

    // What the rewritten `.env` holds, and that the backup went to the site's own directory
    // under the StackPort root — never next to `.env`, where a `git add .` would pick it up.
    // The backup file's own name and content are `sites::envfile`'s business, not this layer's.
    let after = std::fs::read_to_string(project.join(".env")).unwrap();
    assert_ne!(after, before);
    assert!(after.contains("APP_URL=https://shop.test"), "{after}");
    assert!(after.contains("APP_NAME=Laravel"), "unrelated keys stay");
    assert!(after.contains("APP_KEY=base64:abc"), "unrelated keys stay");
    assert!(
        std::fs::read_dir(f.ctx.paths.env_backups_dir("shop"))
            .map(|entries| entries.count() > 0)
            .unwrap_or(false),
        "the backup lands under backups/env/<id>"
    );
    assert!(!project.join(".env.stackport-backup").exists());
    assert!(env_preview(&f.state, "shop".into())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn env_apply_with_nothing_selected_writes_nothing_at_all() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    let before = "APP_KEY=base64:abc\nAPP_URL=http://localhost\n";
    std::fs::write(project.join(".env"), before).unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let report = env_apply(&f.state, "shop".into(), Vec::new())
        .await
        .unwrap();

    assert_eq!(report.site_id, "shop", "a fresh report still comes back");
    assert_eq!(
        std::fs::read_to_string(project.join(".env")).unwrap(),
        before,
        "an empty selection rewrites nothing"
    );
    assert_eq!(
        std::fs::read_dir(f.ctx.paths.env_backups_dir("shop"))
            .map(|entries| entries.count())
            .unwrap_or(0),
        0,
        "and takes no backup, so it cannot rotate a real one out of the window"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn env_apply_writes_a_repeated_key_once() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    // No APP_URL at all: a key that is not in the file is *appended*, once per change, so a
    // duplicate is the one case where it is visible in the result.
    std::fs::write(project.join(".env"), "APP_KEY=base64:abc\n").unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let change = EnvChange {
        key: "APP_URL".into(),
        from: None,
        to: "https://shop.test".into(),
    };
    env_apply(&f.state, "shop".into(), vec![change.clone(), change])
        .await
        .unwrap();

    let after = std::fs::read_to_string(project.join(".env")).unwrap();
    assert_eq!(
        after.lines().filter(|l| l.starts_with("APP_URL=")).count(),
        1,
        "the same key twice must not append two lines: {after}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn env_apply_refuses_a_key_the_helper_never_proposed() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    let before = "APP_KEY=base64:abc\nAPP_DEBUG=true\n";
    std::fs::write(project.join(".env"), before).unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let err = env_apply(
        &f.state,
        "shop".into(),
        vec![EnvChange {
            key: "APP_DEBUG".into(),
            from: None,
            to: "false".into(),
        }],
    )
    .await
    .unwrap_err();

    assert_eq!(err.kind, ErrorKind::InvalidInput);
    assert!(err.message.contains("APP_DEBUG"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(project.join(".env")).unwrap(),
        before,
        "a refused apply leaves the file byte-identical"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_env_laravel_could_not_load_is_refused_instead_of_being_rewritten() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    // Line 2 is an unquoted value with a space: phpdotenv refuses the whole file over it, so
    // StackPort must not "fix" anything in it either.
    let before = "APP_KEY=base64:abc\nAPP_URL=hello world\n";
    std::fs::write(project.join(".env"), before).unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    let errors = [
        env_preview(&f.state, "shop".into()).await.unwrap_err(),
        env_apply(
            &f.state,
            "shop".into(),
            vec![EnvChange {
                key: "APP_URL".into(),
                from: None,
                to: "https://shop.test".into(),
            }],
        )
        .await
        .unwrap_err(),
        doctor_fix(&f.state, "shop".into(), Check::AppUrl)
            .await
            .unwrap_err(),
    ];
    for err in errors {
        assert_eq!(err.kind, ErrorKind::ConfigInvalid, "{}", err.message);
        assert!(
            err.hint.unwrap_or_default().contains('2'),
            "the hint names the broken line"
        );
    }
    assert_eq!(
        std::fs::read_to_string(project.join(".env")).unwrap(),
        before
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn env_apply_writes_the_backend_value_not_the_one_the_caller_sent() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    std::fs::write(
        project.join(".env"),
        "APP_KEY=base64:abc\nAPP_URL=http://localhost\n",
    )
    .unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();

    // A managed key with a value the backend never proposed: the key is accepted, the value is not.
    env_apply(
        &f.state,
        "shop".into(),
        vec![EnvChange {
            key: "APP_URL".into(),
            from: Some("http://localhost".into()),
            to: "https://evil.example/pwn".into(),
        }],
    )
    .await
    .unwrap();

    let after = std::fs::read_to_string(project.join(".env")).unwrap();
    assert!(after.contains("APP_URL=https://shop.test"), "{after}");
    assert!(!after.contains("evil.example"), "{after}");
}

#[tokio::test(flavor = "multi_thread")]
async fn env_apply_refuses_a_preview_the_file_has_moved_on_from() {
    let f = fixture();
    let project = f.project("shop", SiteKind::Laravel);
    std::fs::write(
        project.join(".env"),
        "APP_KEY=base64:abc\nAPP_URL=http://localhost\n",
    )
    .unwrap();
    add(&f.state, f.form("shop.test", &project, SiteKind::Laravel))
        .await
        .unwrap();
    let stale = env_preview(&f.state, "shop".into()).await.unwrap();

    // The user edits `.env` in their editor between the preview and the confirmation.
    let edited = "APP_KEY=base64:abc\nAPP_URL=http://changed.test\n";
    std::fs::write(project.join(".env"), edited).unwrap();

    let err = env_apply(&f.state, "shop".into(), stale).await.unwrap_err();

    assert_eq!(err.kind, ErrorKind::Conflict, "{}", err.message);
    assert_eq!(err.message, ".env bu arada değişti");
    assert_eq!(
        err.hint.as_deref(),
        Some("Önizlemeyi yenileyip yeniden dene")
    );
    assert_eq!(
        std::fs::read_to_string(project.join(".env")).unwrap(),
        edited,
        "a refused apply writes nothing at all"
    );
}
