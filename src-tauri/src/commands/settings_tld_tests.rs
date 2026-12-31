use super::testkit::{events, root_with_nginx, scratch, site, state_for, APP_VERSION};
use super::*;
use crate::autostart::LoginItemState;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallCtx;
use crate::services::configure::configure_all;
use crate::services::traits::mark_installed;
use std::sync::Arc;
use std::time::Duration;

/// Controller ruling I1: the TLD list has exactly **one** door, and it is the DNS page — only
/// that one also installs the `/etc/resolver/<tld>` file that makes a suffix resolve. The
/// refusal therefore lives at the lowest level every settings save goes through, so no caller
/// can reach the old "a TLD added through settings gets rendered" path at all.
#[test]
fn a_tld_change_through_settings_is_refused_before_anything_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths: paths.clone(),
    };
    let php = paths.service_dir("php", "8.4.24");
    std::fs::create_dir_all(php.join("sbin")).unwrap();
    std::fs::write(php.join("sbin/php-fpm"), b"").unwrap();
    mark_installed(&php).unwrap();
    let nginx = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(nginx.join("conf")).unwrap();
    std::fs::create_dir_all(nginx.join("bin")).unwrap();
    std::fs::write(nginx.join("bin/nginx"), b"").unwrap();
    std::fs::write(nginx.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(nginx.join("conf/fastcgi_params"), "fastcgi_param X y;\n").unwrap();
    mark_installed(&nginx).unwrap();
    let pma = paths.service_dir("phpmyadmin", "5.2.3");
    std::fs::create_dir_all(&pma).unwrap();
    std::fs::write(pma.join("index.php"), "<?php").unwrap();
    mark_installed(&pma).unwrap();
    configure_all(&ctx).unwrap();
    let site = paths.nginx_config_dir().join("sites/10-phpmyadmin.conf");
    let rendered = std::fs::read_to_string(&site).unwrap();
    let stored = std::fs::read_to_string(paths.config_file()).unwrap();
    let backups = std::fs::read_dir(paths.backups()).unwrap().count();

    let err = update_blocking(
        &ctx.config,
        &serde_json::json!({ "tlds": ["test", "localdev"] }),
    )
    .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert_eq!(err.message, "TLD listesi DNS sayfasından yönetilir");
    assert!(err.hint.is_some());
    assert_eq!(ctx.config.get().tlds, ["test"]);
    assert_eq!(
        std::fs::read_to_string(paths.config_file()).unwrap(),
        stored,
        "nothing is saved"
    );
    assert_eq!(
        std::fs::read_dir(paths.backups()).unwrap().count(),
        backups,
        "and no config backup is rotated for a patch that never got as far as the store"
    );
    configure_all(&ctx).unwrap();
    assert_eq!(
        std::fs::read_to_string(&site).unwrap(),
        rendered,
        "nothing was rendered for the refused suffix"
    );
}

/// Review I1, the settings door. `configure_all` reads `sites.json` and then prunes every
/// `20-*.conf` whose id is not in the list it read, so a re-render that runs next to a site
/// mutation can delete a vhost that was just written. The whole command therefore waits for
/// `sites_ops` — and, because the list is read *after* the lock, the site that was added while
/// it waited is rendered rather than pruned.
#[tokio::test(flavor = "multi_thread")]
async fn a_settings_re_render_waits_for_the_sites_lock_and_renders_what_it_finds_after_it() {
    let (_tmp, paths) = root_with_nginx();
    let (state, _sink) = state_for(&paths);
    let (home, resolver) = scratch();
    let vhost = paths.nginx_site_conf("shop");

    let held = state.sites_ops.lock().await;
    let blocked = tokio::time::timeout(
        Duration::from_millis(250),
        update_checked(
            &state,
            serde_json::json!({ "ports": { "http": 8080 } }),
            APP_VERSION,
            home.path(),
            resolver.path(),
            LoginItemState::default(),
        ),
    )
    .await;

    assert!(
        blocked.is_err(),
        "a re-render must wait for whatever mutation holds sites_ops"
    );
    assert_eq!(
        state.runtime().unwrap().config.get().ports.http,
        80,
        "and it must not have saved anything while it waited"
    );
    // The window review I1 is about: a site lands while the re-render is still shut out.
    crate::sites::store::save(&paths, &[site("shop", "shop.test", &[])]).unwrap();
    drop(held);

    let saved = tokio::time::timeout(
        Duration::from_secs(10),
        update_checked(
            &state,
            serde_json::json!({ "ports": { "http": 8080 } }),
            APP_VERSION,
            home.path(),
            resolver.path(),
            LoginItemState::default(),
        ),
    )
    .await
    .expect("the door opens once the lock is free")
    .unwrap();

    assert_eq!(saved.view.config.ports.http, 8080);
    assert!(
        vhost.is_file(),
        "the pass read the list it found after taking the lock, so the new site is rendered, \
         not pruned"
    );
}

/// Controller ruling Q7: the TLD list has one door, and it is the DNS page — only that one also
/// installs the `/etc/resolver/<tld>` file that makes the suffix resolve.
#[tokio::test(flavor = "multi_thread")]
async fn a_tld_change_through_settings_is_refused() {
    let (_tmp, paths) = root_with_nginx();
    let (state, sink) = state_for(&paths);
    let (home, resolver) = scratch();

    let err = update_checked(
        &state,
        serde_json::json!({ "tlds": ["test", "localdev"] }),
        APP_VERSION,
        home.path(),
        resolver.path(),
        LoginItemState::default(),
    )
    .await
    .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::InvalidInput);
    assert!(err.message.contains("TLD listesi"), "{}", err.message);
    assert_eq!(state.runtime().unwrap().config.get().tlds, ["test"]);
    assert!(events(&sink).is_empty(), "nothing happened, nothing said");
}

// ---- Fix round 1 ----

/// Review M1: the consequences are planned against `before`, so `before` has to be read **under**
/// the sites lock. Read outside it, a `dns_add_tld` that wins the lock first would make the next
/// settings save plan a certificate reissue and an nginx re-render for a change it did not make —
/// and tell the user so.
#[tokio::test(flavor = "multi_thread")]
async fn a_tld_added_while_settings_waits_is_not_blamed_on_the_save() {
    let (_tmp, paths) = root_with_nginx();
    let (state, sink) = state_for(&paths);
    let state = Arc::new(state);
    let (home, resolver) = scratch();
    let config = state.runtime().unwrap().config.clone();

    let held = state.sites_ops.lock().await;
    let save = tokio::spawn({
        let (handle, home, resolver) = (
            state.clone(),
            home.path().to_path_buf(),
            resolver.path().to_path_buf(),
        );
        async move {
            update_checked(
                &handle,
                serde_json::json!({ "theme": "dark" }),
                APP_VERSION,
                &home,
                &resolver,
                LoginItemState::default(),
            )
            .await
        }
    });
    // The DNS door wins the lock and adds a suffix while the save is shut out.
    tokio::time::sleep(Duration::from_millis(50)).await;
    config.update(|c| c.tlds.push("localdev".into())).unwrap();
    drop(held);

    let saved = tokio::time::timeout(Duration::from_secs(20), save)
        .await
        .expect("the door opens once the lock is free")
        .unwrap()
        .unwrap();

    assert_eq!(saved.view.config.tlds, ["test", "localdev"]);
    assert!(
        saved.consequences.is_empty(),
        "a theme change causes nothing; the TLD was somebody else's: {:?}",
        saved.consequences
    );
    assert_eq!(
        events(&sink),
        [crate::core::events::SETTINGS_CHANGED],
        "and no phantom sites:changed either"
    );
}
