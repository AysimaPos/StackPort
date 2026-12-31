use super::*;
use crate::core::paths::Paths;
use crate::nginx::testkit::conf_layout as layout;

#[test]
fn main_conf_is_loopback_only_and_includes_user_files() {
    let paths = Paths::new("/Applications/StackPort");
    let conf = render_nginx_conf(&paths, &NginxSettings::default(), false).unwrap();
    assert!(conf.contains("pid /Applications/StackPort/run/nginx.pid;"));
    assert!(
        conf.contains("allow 127.0.0.0/8;")
            && conf.contains("allow ::1;")
            && conf.contains("deny all;")
    );
    assert!(conf.contains("include /Applications/StackPort/config/nginx/custom/http.conf;"));
    assert!(conf.contains("include /Applications/StackPort/config/nginx/sites/*.conf;"));
    assert!(conf.contains("client_body_temp_path /Applications/StackPort/tmp/nginx/client_body;"));
    assert!(conf.contains("server_tokens off;"));
}

#[test]
fn main_conf_raises_the_worker_file_limit_above_the_gui_default() {
    // GUI-launched processes inherit `launchctl limit maxfiles` = 256 on macOS, and nginx
    // warns "1024 worker_connections exceed open file resource limit: 256" on every start.
    let paths = Paths::new("/Applications/StackPort");
    let conf = render_nginx_conf(&paths, &NginxSettings::default(), false).unwrap();
    assert!(conf.contains("worker_rlimit_nofile 4096;"));
    assert!(conf.contains("worker_connections 1024;"));
}

#[test]
fn main_conf_renders_the_form_settings() {
    let paths = Paths::new("/Applications/StackPort");
    let settings = NginxSettings {
        worker_processes: 4,
        client_max_body_size: "1g".into(),
        gzip: false,
        keepalive_timeout: 30,
        ..NginxSettings::default()
    };
    let conf = render_nginx_conf(&paths, &settings, false).unwrap();
    assert!(conf.contains("worker_processes 4;"));
    assert!(conf.contains("client_max_body_size 1g;"));
    assert!(conf.contains("gzip off;"));
    assert!(conf.contains("keepalive_timeout 30;"));
    assert!(conf.contains("include /Applications/StackPort/config/nginx/custom/http.conf;"));
    let default = render_nginx_conf(&paths, &NginxSettings::default(), false).unwrap();
    assert!(default.contains("worker_processes 2;") && default.contains("gzip on;"));
}

#[test]
fn main_conf_can_point_at_a_candidate_custom_file() {
    let paths = Paths::new("/Applications/StackPort");
    let conf = render_nginx_conf_at(
        &paths,
        &NginxSettings::default(),
        Path::new("/private/tmp/x/http.conf"),
        Path::new("/Applications/StackPort/config/nginx/sites"),
        false,
    )
    .unwrap();
    assert!(conf.contains("include /private/tmp/x/http.conf;"));
    assert!(!conf.contains("custom/http.conf"));
}

#[test]
fn php_snippet_targets_the_series_socket() {
    let paths = Paths::new("/Applications/StackPort");
    let s = render_php_snippet(&paths, "8.4").unwrap();
    assert!(s.contains("fastcgi_pass unix:/Applications/StackPort/run/php-8.4.sock;"));
    assert!(s.contains("SCRIPT_FILENAME $realpath_root$fastcgi_script_name"));
    assert!(s.contains("include /Applications/StackPort/config/nginx/fastcgi_params;"));
    assert!(
        !s.contains("location"),
        "the snippet is the inside of a location block"
    );
}

#[test]
fn render_all_writes_removes_stale_and_keeps_user_files() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    render_all(&paths, &layout(&["8.4", "8.3"], true)).unwrap();
    let conf = paths.nginx_config_dir();
    for f in [
        "nginx.conf",
        "snippets/php-8.4.conf",
        "snippets/php-8.3.conf",
        "sites/00-default.conf",
        "sites/10-phpmyadmin.conf",
        "custom/http.conf",
        "html/index.html",
    ] {
        assert!(conf.join(f).is_file(), "{f} missing");
    }
    for d in ["client_body", "proxy", "fastcgi", "uwsgi", "scgi"] {
        assert!(paths.nginx_tmp_dir().join(d).is_dir(), "{d}");
    }
    assert!(paths.nginx_log_dir().is_dir());
    std::fs::write(conf.join("custom/http.conf"), "# mine\n").unwrap();
    render_all(&paths, &layout(&["8.4"], false)).unwrap();
    assert!(
        !conf.join("snippets/php-8.3.conf").exists(),
        "stale snippet removed"
    );
    assert!(
        !conf.join("sites/10-phpmyadmin.conf").exists(),
        "site removed when phpMyAdmin is gone"
    );
    assert_eq!(
        std::fs::read_to_string(conf.join("custom/http.conf")).unwrap(),
        "# mine\n"
    );
}

#[test]
fn the_sites_include_follows_the_directory_it_is_given() {
    let paths = Paths::new("/Applications/StackPort");
    let live = render_nginx_conf(&paths, &NginxSettings::default(), false).unwrap();
    assert!(live.contains("include /Applications/StackPort/config/nginx/sites/*.conf;"));

    let candidate = render_nginx_conf_at(
        &paths,
        &NginxSettings::default(),
        Path::new("/private/tmp/x/http.conf"),
        Path::new("/private/tmp/x/sites"),
        false,
    )
    .unwrap();
    assert!(candidate.contains("include /private/tmp/x/sites/*.conf;"));
    assert!(!candidate.contains("config/nginx/sites"));
}

/// A snippets directory that cannot be *listed* (no read bit) but can still be written to: the
/// stale-snippet prune is skipped and said out loud, and everything else in the pass still
/// lands. A render that threw itself away over a prune would leave nginx without the very
/// snippet a site's `fastcgi_pass` includes.
#[test]
fn an_unlistable_snippets_directory_does_not_stop_the_render() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    let snippets = paths.nginx_config_dir().join("snippets");
    std::fs::create_dir_all(&snippets).unwrap();
    // write + execute, no read: `read_dir` fails, `create`/`rename` still work.
    crate::core::fsx::set_mode(&snippets, 0o300).unwrap();

    let result = render_all(&paths, &layout(&["8.4"], false));

    crate::core::fsx::set_mode(&snippets, 0o755).unwrap();
    result.unwrap();
    assert!(snippets.join("php-8.4.conf").is_file());
    assert!(paths.nginx_config_dir().join("nginx.conf").is_file());
}
