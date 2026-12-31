use super::*;
use crate::installer::manifest::Manifest;
use crate::installer::steps::InstallStep;
use crate::ssl::leaf::DEFAULT_CERT;

/// The phpMyAdmin vhost logs to its own files, so they have to be offered on the Logs
/// page too — otherwise the one site most likely to 500 has no visible error log.
#[test]
fn log_files_cover_every_file_the_templates_write() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = RuntimeCtx {
        config: std::sync::Arc::new(
            crate::core::config::ConfigStore::load_or_default(&paths).unwrap(),
        ),
        paths,
    };
    let rt = NginxRuntime {
        version: "1.30.5".into(),
        path: ctx.paths.service_dir(NGINX_ID, "1.30.5"),
        php_series: vec!["8.4".into()],
    };
    let names: Vec<String> = rt
        .log_files(&ctx)
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    let template = include_str!("../../resources/templates/nginx/phpmyadmin.conf.j2");
    for expected in ["phpmyadmin.access.log", "phpmyadmin.error.log"] {
        assert!(
            template.contains(expected),
            "the template no longer writes {expected}"
        );
        assert!(names.contains(&expected.to_string()), "{names:?}");
    }
    assert!(names.contains(&"error.log".to_string()));
    assert!(names.contains(&"access.log".to_string()));
}

#[test]
fn install_steps_download_extract_and_build_in_order() {
    let paths = Paths::new("/Applications/StackPort");
    let m = Manifest::bundled().unwrap();
    let v = m.default_version("nginx").unwrap();
    let steps = NginxPackage.install_steps(v, &paths).unwrap();
    let downloads = steps
        .iter()
        .filter(|s| matches!(s, InstallStep::Download { .. }))
        .count();
    let extracts = steps
        .iter()
        .filter(|s| matches!(s, InstallStep::ExtractTarGz { .. }))
        .count();
    assert_eq!(downloads, 4);
    assert_eq!(extracts, 4);
    let Some(InstallStep::RunCommands { phases }) = steps
        .iter()
        .find(|s| matches!(s, InstallStep::RunCommands { .. }))
    else {
        panic!("no build step");
    };
    assert_eq!(phases.len(), 3);
    assert!(
        phases[0].program.ends_with("configure"),
        "{}",
        phases[0].program.display()
    );
    assert!(phases[0].cwd.ends_with(&v.build["nginx"].dir));
    assert!(phases[0].args.iter().any(|a| a
        == &format!(
            "--prefix={}",
            paths.service_dir("nginx", &v.version).display()
        )));
    assert!(phases[0]
        .args
        .iter()
        .any(|a| a == &format!("--with-openssl=../{}", v.build["openssl"].dir)));
    assert!(phases[0].args.iter().any(|a| a == "--with-http_ssl_module"));
    assert!(phases[0]
        .env
        .iter()
        .any(|(k, v)| k == "MACOSX_DEPLOYMENT_TARGET" && v == "14.0"));
    assert!(phases[0]
        .env
        .iter()
        .any(|(k, v)| k == "PATH" && v == "/usr/bin:/bin:/usr/sbin:/sbin"));
    assert_eq!(phases[1].program, PathBuf::from("/usr/bin/make"));
    assert!(phases[1].args[0] == "-j");
    assert_eq!(phases[2].args, vec!["install".to_string()]);
    assert!(
        matches!(steps.last(), Some(InstallStep::RemovePaths { .. })),
        "build dir is removed at the end"
    );
}

#[test]
fn installed_requires_binary_and_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let dir = paths.service_dir(NGINX_ID, "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join(NGINX_BIN), b"").unwrap();
    assert!(NginxPackage.installed(&paths).is_empty());
    crate::services::traits::mark_installed(&dir).unwrap();
    assert_eq!(installed_nginx(&paths).unwrap().version, "1.30.5");
}

#[test]
fn nginx_runtime_spec_and_deps() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = crate::core::state::RuntimeCtx {
        config: std::sync::Arc::new(
            crate::core::config::ConfigStore::load_or_default(&paths).unwrap(),
        ),
        paths: paths.clone(),
    };
    let rt = NginxRuntime {
        version: "1.30.5".into(),
        path: paths.service_dir(NGINX_ID, "1.30.5"),
        php_series: vec!["8.4".into()],
    };
    let spec = rt.spawn_spec(&ctx).unwrap();
    assert!(spec.program.ends_with("bin/nginx"));
    assert_eq!(
        spec.args[..6],
        crate::nginx::validate::nginx_args(&paths)[..]
    );
    assert_eq!(
        &spec.args[6..],
        &["-g".to_string(), "daemon off;".to_string()]
    );
    assert_eq!(rt.dependencies(), vec!["php-8.4".to_string()]);
    assert_eq!(rt.endpoint(&ctx).as_deref(), Some("http://localhost"));
    assert_eq!(
        rt.health(&ctx),
        crate::process::health::HealthCheck::TcpConnect("127.0.0.1:80".parse().unwrap())
    );
}

#[test]
fn verify_static_with_checks_otool_exit_status_and_dependency_list() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("nginx");
    std::fs::write(&bin, b"").unwrap();

    // otool itself fails: this must be reported, not silently treated as "no dependencies".
    let broken = tmp.path().join("otool-broken");
    std::fs::write(&broken, "#!/bin/sh\necho 'otool: broken' >&2\nexit 1\n").unwrap();
    fsx::set_mode(&broken, 0o755).unwrap();
    let err = verify_static_with(&broken, &bin).unwrap_err();
    assert_eq!(err.kind, ErrorKind::BuildFailed);
    assert!(err.details.unwrap().contains("broken"));

    // Only libSystem: static build confirmed.
    let static_only = tmp.path().join("otool-static");
    std::fs::write(
        &static_only,
        "#!/bin/sh\necho \"$2:\"\necho '\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1.0.0)'\n",
    )
    .unwrap();
    fsx::set_mode(&static_only, 0o755).unwrap();
    assert!(verify_static_with(&static_only, &bin).is_ok());

    // An extra dynamic dependency must fail, with its path in the details.
    let dynamic = tmp.path().join("otool-dynamic");
    std::fs::write(
        &dynamic,
        "#!/bin/sh\necho \"$2:\"\necho '\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1.0.0)'\necho '\t/opt/homebrew/lib/libpcre2-8.0.dylib (compatibility version 1.0.0, current version 1.0.0)'\n",
    )
    .unwrap();
    fsx::set_mode(&dynamic, 0o755).unwrap();
    let err = verify_static_with(&dynamic, &bin).unwrap_err();
    assert_eq!(err.kind, ErrorKind::BuildFailed);
    assert!(err
        .details
        .unwrap()
        .contains("/opt/homebrew/lib/libpcre2-8.0.dylib"));
}

#[test]
fn preflight_checks_the_https_port_only_when_https_is_rendered() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let dir = paths.service_dir(NGINX_ID, "1.30.5");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join(NGINX_BIN), "#!/bin/sh\nexit 0\n").unwrap();
    fsx::set_mode(&dir.join(NGINX_BIN), 0o755).unwrap();

    let config =
        std::sync::Arc::new(crate::core::config::ConfigStore::load_or_default(&paths).unwrap());
    // A free ephemeral port stands in for `ports.http`, so this test's "no HTTPS yet"
    // branch does not depend on the real machine's port 80 happening to be free (a real
    // StackPort, or anything else, may well be listening on it).
    let free_http = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // Something is already listening on this ephemeral port; configured as `ports.https`.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy_port = listener.local_addr().unwrap().port();
    config
        .update(|c| {
            c.ports.http = free_http;
            c.ports.https = busy_port;
        })
        .unwrap();
    let ctx = RuntimeCtx {
        paths: paths.clone(),
        config,
    };
    let rt = NginxRuntime {
        version: "1.30.5".into(),
        path: dir,
        php_series: vec![],
    };

    // No `_default` certificate on disk yet: `render_all` would not put HTTPS into
    // nginx.conf, so preflight must not look at the (busy) HTTPS port at all.
    rt.preflight(&ctx).unwrap();

    // Once the certificate exists, HTTPS is rendered — preflight must now catch the busy
    // port before nginx is ever started into it.
    std::fs::create_dir_all(paths.ssl_site_dir(DEFAULT_CERT)).unwrap();
    std::fs::write(paths.ssl_site_cert(DEFAULT_CERT), "cert").unwrap();
    std::fs::write(paths.ssl_site_key(DEFAULT_CERT), "key").unwrap();
    let err = rt.preflight(&ctx).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::PortInUse);
    assert!(
        err.message.contains(&busy_port.to_string()),
        "{}",
        err.message
    );

    drop(listener);
}

/// nginx is started with `-e logs/nginx/error.log`, and a bind failure *after* the configuration
/// has parsed lands there rather than on the redirected stdout — so that is the file a failed
/// start has to tail (`process::supervisor::failure_logs`). It is read off `nginx_args`, so the
/// two cannot drift apart.
#[test]
fn the_nginx_runtime_names_logs_nginx_error_log_as_its_diagnostics_log() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let ctx = RuntimeCtx {
        config: std::sync::Arc::new(
            crate::core::config::ConfigStore::load_or_default(&paths).unwrap(),
        ),
        paths,
    };
    let rt = NginxRuntime {
        version: "1.30.5".into(),
        path: ctx.paths.service_dir(NGINX_ID, "1.30.5"),
        php_series: Vec::new(),
    };

    assert_eq!(
        rt.diagnostics_log(&ctx),
        Some(ctx.paths.nginx_log_dir().join("error.log"))
    );
    assert!(
        crate::nginx::validate::nginx_args(&ctx.paths)
            .contains(&"logs/nginx/error.log".to_string()),
        "the diagnostics log has to stay the file nginx is actually pointed at"
    );
}
