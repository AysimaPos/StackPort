use super::*;
use crate::core::config::ConfigStore;
use crate::core::paths::Paths;
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallCtx;
use std::sync::Arc;

fn ctx_with_fake_nginx() -> (tempfile::TempDir, InstallCtx, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir("nginx", "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::create_dir_all(dir.join("conf")).unwrap();
    std::fs::write(dir.join("conf/mime.types"), "types {}\n").unwrap();
    std::fs::write(dir.join("conf/fastcgi_params"), "").unwrap();
    let bin = dir.join("bin/nginx");
    std::fs::write(&bin, "#!/bin/sh\nconf=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-c\" ]; then conf=\"$2\"; fi; shift; done\nif grep -q 'worker_processes 13;' \"$conf\"; then echo 'nginx: [emerg] unlucky' >&2; exit 1; fi\necho 'syntax is ok' >&2\n").unwrap();
    crate::core::fsx::set_mode(&bin, 0o755).unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
    let ctx = InstallCtx {
        config: Arc::new(ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    };
    (tmp, ctx, bin)
}

#[test]
fn saving_settings_validates_persists_and_rerenders() {
    let (_tmp, ctx, bin) = ctx_with_fake_nginx();
    let settings = NginxSettings {
        worker_processes: 4,
        ..NginxSettings::default()
    };
    let out = save_nginx_settings(&ctx, Some(&bin), &settings).unwrap();
    assert!(out.output.contains("syntax is ok"));
    assert!(out.render_error.is_none());
    assert_eq!(ctx.config.get().nginx.worker_processes, 4);
    let rendered =
        std::fs::read_to_string(ctx.paths.nginx_config_dir().join("nginx.conf")).unwrap();
    assert!(rendered.contains("worker_processes 4;"));
}

#[test]
fn rejected_settings_change_nothing() {
    let (_tmp, ctx, bin) = ctx_with_fake_nginx();
    let before = ctx.config.get();
    let unlucky = NginxSettings {
        worker_processes: 13,
        ..NginxSettings::default()
    };
    let err = save_nginx_settings(&ctx, Some(&bin), &unlucky).unwrap_err();
    assert_eq!(err.kind, ErrorKind::ConfigInvalid);
    assert_eq!(ctx.config.get(), before);
    assert!(!ctx.paths.nginx_config_dir().join("nginx.conf").exists());
    let bad = NginxSettings {
        worker_processes: 0,
        ..NginxSettings::default()
    };
    assert_eq!(
        save_nginx_settings(&ctx, Some(&bin), &bad)
            .unwrap_err()
            .kind,
        ErrorKind::InvalidInput
    );
}

#[test]
fn without_nginx_installed_only_the_config_is_saved() {
    let (_tmp, ctx, _bin) = ctx_with_fake_nginx();
    let settings = NginxSettings {
        gzip: false,
        ..NginxSettings::default()
    };
    let out = save_nginx_settings(&ctx, None, &settings).unwrap();
    assert!(out.output.is_empty());
    assert!(!ctx.config.get().nginx.gzip);
}

#[test]
fn view_reports_install_state_custom_file_and_generated_files() {
    let (_tmp, ctx, bin) = ctx_with_fake_nginx();
    save_nginx_settings(&ctx, Some(&bin), &NginxSettings::default()).unwrap();
    let v = view_blocking(&ctx, true, false).unwrap();
    assert!(v.installed && !v.running);
    assert_eq!(v.http_port, 80);
    assert!(v.generated.iter().any(|g| g.name == "nginx.conf"));
    assert!(v.custom_path.ends_with("config/nginx/custom/http.conf"));
    let json = serde_json::to_value(&v).unwrap();
    assert!(
        json["customHttp"].is_string()
            && json["httpPort"] == 80
            && json["settings"]["workerProcesses"] == 2
    );
}

/// An `AppState` over a temp root with a fake nginx that accepts every `nginx -t`.
fn state_with_fake_nginx() -> (tempfile::TempDir, AppState, Paths) {
    let (tmp, ctx, _bin) = ctx_with_fake_nginx();
    let state = AppState::new(
        Arc::new(crate::core::events::RecordingSink::default()),
        ctx.manifest.clone(),
        Arc::new(crate::services::registry::Registry::default_registry()),
        ctx.http.clone(),
    );
    state.set_runtime(crate::core::state::RuntimeCtx {
        paths: ctx.paths.clone(),
        config: ctx.config.clone(),
    });
    let paths = ctx.paths.clone();
    (tmp, state, paths)
}

/// Ruling Q4/A2-1: the settings really are on disk, so the command must not answer `Err` —
/// that reads as "nothing was saved" and sends the user back to save again over a good file.
/// The failure travels as `reloadError`, the one signal for "saved but not applied".
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_render_after_a_successful_persist_returns_ok_with_reload_error_set() {
    let (_tmp, state, paths) = state_with_fake_nginx();
    // A regular file where `render_all` has to create `config/nginx/html/`: the re-render fails
    // after the settings have already been stored.
    std::fs::create_dir_all(paths.nginx_config_dir()).unwrap();
    std::fs::write(paths.nginx_config_dir().join("html"), b"not a directory").unwrap();
    let settings = NginxSettings {
        worker_processes: 6,
        ..NginxSettings::default()
    };

    let result = save_settings(&state, settings).await.unwrap();

    assert!(!result.reloaded);
    let error = result
        .reload_error
        .clone()
        .expect("a render that failed after the persist is reported, not swallowed");
    assert!(!error.message.is_empty());
    assert_eq!(
        ConfigStore::load_or_default(&paths)
            .unwrap()
            .get()
            .nginx
            .worker_processes,
        6,
        "the save itself went through: that is why this is not an Err"
    );
    let json = serde_json::to_value(&result).unwrap();
    assert!(json["reloadError"]["kind"].is_string());
    assert_eq!(json["reloaded"], false);
}

/// The second shape of the same field: the render was fine and the reload was not. Only the
/// error's own `kind` tells the two apart — never an extra boolean (ruling Q4).
#[test]
fn a_save_whose_render_succeeded_but_whose_reload_failed_is_the_same_shape_with_a_different_kind() {
    let reload_failed = AppError::new(ErrorKind::ProcessFailed, "Nginx yeniden yüklenemedi");

    let (reloaded, error) = save_signal(None, Err(reload_failed));

    assert!(!reloaded);
    let error = error.expect("a failed reload is reported through the same field");
    assert_ne!(
        error.kind,
        ErrorKind::ConfigInvalid,
        "a rejected candidate and a failed reload must stay distinguishable"
    );
    // And the other half, for contrast: a rejected render keeps its own kind.
    let (_, rejected) = save_signal(
        Some(AppError::new(
            ErrorKind::ConfigInvalid,
            "Nginx yapılandırması geçersiz",
        )),
        Ok(true),
    );
    assert_eq!(rejected.map(|e| e.kind), Some(ErrorKind::ConfigInvalid));
}

#[test]
fn a_save_that_reloaded_leaves_reload_error_null() {
    assert!(save_signal(None, Ok(true)).0);
    assert!(save_signal(None, Ok(true)).1.is_none());
    // Nothing was running to reload: still no error to show.
    assert_eq!(save_signal(None, Ok(false)), (false, None));
}

/// `nginx_test_config`'s body: `installed_nginx` walks `services/nginx/` and reads a marker per
/// version, so it belongs on the blocking pool with the `nginx -t` it feeds — not on a runtime
/// worker thread shared with the DNS server and every other in-flight command (item 5, I2).
#[tokio::test(flavor = "multi_thread")]
async fn testing_the_config_reads_the_install_and_runs_nginx_off_the_runtime() {
    let (_tmp, state, paths) = state_with_fake_nginx();
    save_settings(&state, NginxSettings::default())
        .await
        .unwrap();

    let out = test_config(&state).await.unwrap();

    assert!(out.contains("syntax is ok"), "{out}");
    // And with no nginx installed it is the same error the command always gave.
    std::fs::remove_dir_all(paths.service_root("nginx")).unwrap();
    let err = test_config(&state).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotInstalled);
    assert_eq!(err.message, "Nginx kurulu değil");
}
