use super::passwords::{change_password_blocking, reset_password_blocking};
use super::view_tests::{ctx_with_fake_mysql, state_sharing};
use super::*;
use crate::core::paths::Paths;
use crate::services::traits::mark_installed;

#[test]
fn password_change_persists_and_rerenders_only_after_the_server_accepted_it() {
    let (tmp, ctx) = ctx_with_fake_mysql();
    // fake mysql that fails when the SQL contains FAIL (see mysql::admin tests)
    let dir = ctx.paths.service_dir("mysql", "8.4.11");
    std::fs::write(dir.join("bin/mysql"), "#!/bin/sh\nsql=$(cat)\ncase \"$sql\" in *FAIL*) echo 'ERROR 1045' >&2; exit 1;; esac\nexit 0\n").unwrap();
    let err = change_password_blocking(&ctx, "old", "FAIL_pw").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ProcessFailed);
    assert_eq!(ctx.config.get().mysql.root_password, "");
    change_password_blocking(&ctx, "", "s3cret").unwrap();
    assert_eq!(ctx.config.get().mysql.root_password, "s3cret");
    drop(tmp);
}

/// The fake nginx `configure_all` needs before it renders a vhost — and therefore before it
/// runs spec §4.8's site-certificate pass at all (`installed_nginx` gates the whole branch).
fn fake_nginx(paths: &Paths) {
    let dir = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("conf")).unwrap();
    std::fs::write(dir.join("bin/nginx"), b"").unwrap();
    std::fs::write(dir.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(dir.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    mark_installed(&dir).unwrap();
}

fn ssl_site() -> crate::sites::model::Site {
    crate::sites::model::Site {
        id: "shop".into(),
        name: "Shop".into(),
        domain: "shop.test".into(),
        aliases: Vec::new(),
        path: "/projects/shop".into(),
        public_path: "public".into(),
        kind: crate::sites::model::SiteKind::Laravel,
        php: Some("8.4".into()),
        ssl: true,
        force_https: false,
        max_body_size: "256m".into(),
        created_at: "2026-09-17T10:00:00+03:00".into(),
    }
}

/// Review forward-look: the re-render this command runs is also spec §4.8's certificate
/// renewal pass, so a password change can be the moment a site certificate is reissued —
/// and a certificate a running nginx never re-reads is not a renewal. The blocking body
/// reports it so the command can reload nginx.
#[test]
fn a_password_change_reports_the_site_certificate_its_re_render_issued() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    fake_nginx(&ctx.paths);
    crate::sites::store::save(&ctx.paths, &[ssl_site()]).unwrap();

    assert!(
        change_password_blocking(&ctx, "", "s3cret").unwrap(),
        "the site had no certificate at all, so this pass minted one"
    );
    assert!(
        !change_password_blocking(&ctx, "s3cret", "t0ps3cret").unwrap(),
        "an unchanged pass reissues nothing, so there is nothing to reload for"
    );
    // `reset_password_blocking` shares the very same `rerender` tail, but it cannot be
    // driven here: it starts a real `mysqld --skip-grant-tables`, which the stub binary of
    // this fixture cannot stand in for.
}

#[test]
fn password_commands_reject_control_characters_before_touching_mysql() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    for bad in ["bad\npass", "bad\0pass", "bad\tpass"] {
        let err = change_password_blocking(&ctx, "old", bad).unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
        let err = reset_password_blocking(&ctx, bad).unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    }
    // a control character in `current` is rejected too, even though `new` is perfectly fine
    let err = change_password_blocking(&ctx, "bad\ncurrent", "s3cret").unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    // never persisted, and the fake mysql/mysqld were never even invoked with bad input
    assert_eq!(ctx.config.get().mysql.root_password, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn change_root_password_refuses_when_mysql_is_not_running() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let state = state_sharing(&ctx);

    let err = change_root_password_checked(&state, "old".to_string(), "s3cret".to_string())
        .await
        .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::NotRunning);
    assert_eq!(
        err.hint.as_deref(),
        Some("Servisler sayfasından MySQL'i başlat")
    );
    assert_eq!(ctx.config.get().mysql.root_password, "");
}

/// Item 8: the command refuses a reset while a server still holds the datadir. The
/// supervisor answers first (`is_running` on the `mysql-<series>` slot), and `mysql::reset`
/// re-checks `my.cnf`'s own `pid-file` underneath for a server the supervisor never knew
/// about — an adopted orphan, or a `bin/mysqld` started by hand. This drives the second
/// one, because a `Running` supervisor slot cannot be faked from outside the supervisor.
#[tokio::test(flavor = "multi_thread")]
async fn reset_refuses_while_a_server_still_holds_the_datadir() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let state = state_sharing(&ctx);
    // Our own pid: alive by definition, never signalled by this path.
    crate::process::pidfile::write_pid(&ctx.paths.mysql_pid(), std::process::id()).unwrap();

    let err = reset_root_password_checked(&state, "s3cretpw".to_string())
        .await
        .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(err.message, "Önce MySQL servisini durdur");
    assert_eq!(ctx.config.get().mysql.root_password, "");
}

// Review ruling on the >=6 rule: a new password shorter than `MIN_REDACT_LEN` cannot be
// scrubbed out of an error's `details` (`redact_password` is a no-op below it), and
// `reset_failed` puts the reset.log tail — which can carry `IDENTIFIED BY '1234'` — straight
// into `details`, which the UI renders. So the short password is refused at the door instead.
#[test]
fn a_new_password_shorter_than_six_characters_is_refused_at_both_doors() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    for short in ["1234", "root", "a", "beş"] {
        let err = change_password_blocking(&ctx, "", short).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{short}"
        );
        assert_eq!(err.message, "Şifre en az 6 karakter olmalı");
        let err = reset_password_blocking(&ctx, short).unwrap_err();
        assert_eq!(
            err.kind,
            crate::core::errors::ErrorKind::InvalidInput,
            "{short}"
        );
    }
    assert_eq!(ctx.config.get().mysql.root_password, "");
    // An empty new password is "no password", not a short one — it stays allowed.
    change_password_blocking(&ctx, "", "").unwrap();
    // Six characters is enough, and `chars()` counts characters, not bytes.
    change_password_blocking(&ctx, "", "şifre6").unwrap();
    assert_eq!(ctx.config.get().mysql.root_password, "şifre6");
}

/// The mirror rule: a datadir initialised outside StackPort may legitimately have a
/// four-character root password, so refusing it as `current` would break change/reset exactly
/// when they are needed.
#[test]
fn a_short_current_password_is_not_refused() {
    let (_tmp, ctx) = ctx_with_fake_mysql();

    change_password_blocking(&ctx, "1234", "s3cretpw").unwrap();

    assert_eq!(ctx.config.get().mysql.root_password, "s3cretpw");
}

/// Item 8, the other half: the reset runs inside `Supervisor::run_while_stopped`, which holds
/// the supervisor's `ops` lock for the whole one-shot. Refusing up front only narrowed the
/// window in which a start could race the `mysqld --init-file`; holding the lock closes it.
#[tokio::test(flavor = "multi_thread")]
async fn the_reset_runs_under_the_supervisors_ops_guard() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let state = state_sharing(&ctx);
    let sup = state.supervisor().unwrap();
    // Stands in for whatever else takes that lock — an uninstall, a start, a stop.
    let guard = sup.uninstall_guard("mysql", Some("8.4"), "0.0.0").unwrap();

    let err = reset_root_password_checked(&state, "s3cretpw".to_string())
        .await
        .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Conflict);
    assert_eq!(err.message, "Şu anda başka bir servis işlemi sürüyor");
    assert_eq!(ctx.config.get().mysql.root_password, "");
    drop(guard);
}

/// A fake nginx installed *without* its `conf/mime.types`/`conf/fastcgi_params` source
/// files: `configure_all`'s phpMyAdmin step swallows a broken config internally (see
/// `services::configure::tests::a_broken_phpmyadmin_config_does_not_fail_the_rest_of_configure_all`
/// — it never even reaches this test, since no phpMyAdmin is installed here), but its
/// `copy_factory_files` step propagates a missing-source read with `?`, so `configure_all`
/// itself genuinely returns `Err`. The password change must still be reported as a success:
/// the password is already changed and persisted by the time `configure_all` runs.
#[test]
fn password_change_survives_a_broken_configure_all() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let nginx = ctx.paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(nginx.join("bin")).unwrap();
    std::fs::write(nginx.join("bin/nginx"), b"").unwrap();
    // conf/mime.types and conf/fastcgi_params deliberately absent, and StackPort's own
    // nginx config dir has neither yet either, so `copy_factory_files` runs and fails
    // reading a source that was never installed.
    mark_installed(&nginx).unwrap();
    assert!(
        configure_all(&ctx).is_err(),
        "fixture sanity: configure_all must actually fail here, or the rest of this test \
         proves nothing"
    );

    change_password_blocking(&ctx, "", "s3cret").unwrap();
    assert_eq!(ctx.config.get().mysql.root_password, "s3cret");
}

#[test]
fn password_change_switches_phpmyadmin_to_its_login_form_without_writing_the_password() {
    let (_tmp, ctx) = ctx_with_fake_mysql();
    let pma = ctx.paths.service_dir("phpmyadmin", "5.2.3");
    std::fs::create_dir_all(&pma).unwrap();
    std::fs::write(pma.join("index.php"), "<?php").unwrap();
    mark_installed(&pma).unwrap();

    change_password_blocking(&ctx, "", "s3cret").unwrap();

    let rendered =
        std::fs::read_to_string(ctx.paths.phpmyadmin_config_dir().join("config.inc.php")).unwrap();
    assert!(
        rendered.contains("$cfg['Servers'][$i]['auth_type'] = 'cookie';"),
        "{rendered}"
    );
    assert!(!rendered.contains("s3cret"), "{rendered}");
}
