use super::*;
use crate::core::paths::Paths;
use crate::nginx::testkit::conf_layout as layout;

/// `render_nginx_conf(&Paths::new("/Applications/StackPort"), &NginxSettings::default(),
/// false)`'s output before Task 7 touched the template — captured verbatim so
/// `http_only_render_is_unchanged` proves the `{%- if https %}` blocks added to
/// `nginx.conf.j2` really are no-ops when HTTPS is off.
const HTTP_ONLY_NGINX_CONF: &str = r#"# StackPort tarafından üretildi; her yapılandırma geçişinde yeniden yazılır.
# Kendi ayarların için: custom klasöründeki http.conf (http bloğunun içine dahil edilir) ve sites/<site>.custom/*.conf
worker_processes 2;
# GUI-launched processes inherit a 256 open-file soft limit on macOS; raise it for the workers
# so `worker_connections 1024` does not trigger a warning on every start.
worker_rlimit_nofile 4096;
error_log /Applications/StackPort/logs/nginx/error.log warn;
pid /Applications/StackPort/run/nginx.pid;

events {
    worker_connections 1024;
}

http {
    include /Applications/StackPort/config/nginx/mime.types;
    default_type application/octet-stream;
    server_tokens off;
    sendfile on;
    tcp_nopush on;
    keepalive_timeout 65;
    types_hash_max_size 2048;
    server_names_hash_bucket_size 128;
    client_max_body_size 256m;
    client_body_temp_path /Applications/StackPort/tmp/nginx/client_body;
    proxy_temp_path /Applications/StackPort/tmp/nginx/proxy;
    fastcgi_temp_path /Applications/StackPort/tmp/nginx/fastcgi;
    uwsgi_temp_path /Applications/StackPort/tmp/nginx/uwsgi;
    scgi_temp_path /Applications/StackPort/tmp/nginx/scgi;
    access_log /Applications/StackPort/logs/nginx/access.log;
    gzip on;
    gzip_types text/plain text/css application/json application/javascript text/xml application/xml image/svg+xml;

    # The sockets bind the wildcard address (macOS needs that below port 1024 without root),
    # so refuse every client that is not loopback.
    allow 127.0.0.0/8;
    allow ::1;
    deny all;

    include /Applications/StackPort/config/nginx/custom/http.conf;
    include /Applications/StackPort/config/nginx/sites/*.conf;
}"#;

#[test]
fn default_and_phpmyadmin_servers_listen_on_the_wildcard() {
    let paths = Paths::new("/Applications/StackPort");
    let d = render_default_server(&paths, 8080, None).unwrap();
    assert!(
        d.contains("listen 8080 default_server;") && d.contains("listen [::]:8080 default_server;")
    );
    assert!(!d.contains("127.0.0.1:8080"));
    let site = layout(&["8.4"], true).phpmyadmin.unwrap();
    let p = render_phpmyadmin_site(&paths, 8080, &site, None, &["test".to_string()]).unwrap();
    assert!(p.contains("server_name phpmyadmin.localhost phpmyadmin.test;"));
    assert!(p.contains("root /Applications/StackPort/services/phpmyadmin/5.2.3;"));
    assert!(p.contains("include /Applications/StackPort/config/nginx/snippets/php-8.4.conf;"));
    assert!(p.contains("error_reporting=8191"));
}

#[test]
fn http_only_render_is_unchanged() {
    let paths = Paths::new("/Applications/StackPort");
    let conf = render_nginx_conf(&paths, &NginxSettings::default(), false).unwrap();
    assert_eq!(
        conf, HTTP_ONLY_NGINX_CONF,
        "an HTTP-only nginx.conf must render byte-identical to the pre-HTTPS output"
    );
    assert!(!conf.contains("ssl"));

    let default = render_default_server(&paths, 8080, None).unwrap();
    assert!(!default.contains("ssl"));

    let site = layout(&["8.4"], true).phpmyadmin.unwrap();
    let pma = render_phpmyadmin_site(&paths, 8080, &site, None, &["test".to_string()]).unwrap();
    assert!(!pma.contains("ssl"));
}

#[test]
fn https_adds_ssl_listeners_http2_and_the_default_certificate() {
    let paths = Paths::new("/Applications/StackPort");
    let https = HttpsLayout {
        port: 443,
        cert: paths.ssl_site_cert(DEFAULT_CERT),
        key: paths.ssl_site_key(DEFAULT_CERT),
    };
    let cert_line = format!("ssl_certificate {};", https.cert.display());
    let key_line = format!("ssl_certificate_key {};", https.key.display());

    let default = render_default_server(&paths, 8080, Some(&https)).unwrap();
    assert!(default.contains("listen 443 ssl default_server;"));
    assert!(default.contains("listen [::]:443 ssl default_server;"));
    assert!(default.contains("http2 on;"));
    assert!(default.contains(&cert_line));
    assert!(default.contains(&key_line));

    let site = layout(&["8.4"], true).phpmyadmin.unwrap();
    let pma =
        render_phpmyadmin_site(&paths, 8080, &site, Some(&https), &["test".to_string()]).unwrap();
    assert!(pma.contains("listen 443 ssl;"));
    assert!(pma.contains("listen [::]:443 ssl;"));
    assert!(
        !pma.contains("default_server"),
        "only the default server may claim default_server: {pma}"
    );
    assert!(pma.contains("http2 on;"));
    assert!(pma.contains(&cert_line));
    assert!(pma.contains(&key_line));

    let conf = render_nginx_conf(&paths, &NginxSettings::default(), true).unwrap();
    assert!(conf.contains("ssl_protocols TLSv1.2 TLSv1.3;"));
    assert!(conf.contains("ssl_session_cache shared:StackPortSSL:10m;"));
    assert!(conf.contains("ssl_session_timeout 1h;"));
}

#[test]
fn phpmyadmin_server_names_follow_the_tlds() {
    let paths = Paths::new("/Applications/StackPort");
    let site = layout(&["8.4"], true).phpmyadmin.unwrap();
    let tlds: Vec<String> = ["test", "localdev", "localhost", "test"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let pma = render_phpmyadmin_site(&paths, 8080, &site, None, &tlds).unwrap();
    assert!(
        pma.contains("server_name phpmyadmin.localhost phpmyadmin.test phpmyadmin.localdev;"),
        "{pma}"
    );
}

#[test]
fn https_layout_needs_both_files() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    assert!(https_layout(&paths, 443).is_none());

    std::fs::create_dir_all(paths.ssl_site_dir(DEFAULT_CERT)).unwrap();
    std::fs::write(paths.ssl_site_cert(DEFAULT_CERT), "cert").unwrap();
    assert!(
        https_layout(&paths, 443).is_none(),
        "the key is still missing"
    );

    std::fs::write(paths.ssl_site_key(DEFAULT_CERT), "key").unwrap();
    let https = https_layout(&paths, 443).unwrap();
    assert_eq!(https.port, 443);
    assert_eq!(https.cert, paths.ssl_site_cert(DEFAULT_CERT));
    assert_eq!(https.key, paths.ssl_site_key(DEFAULT_CERT));
}

/// The phpMyAdmin vhost used to hard-code `64m`, which made a large SQL import fail with a
/// 413 however the nginx form was set: a server-level `client_max_body_size` overrides the
/// `http` block's. The value now comes from the site, never the template.
#[test]
fn phpmyadmin_body_size_comes_from_the_site() {
    let paths = Paths::new("/Applications/StackPort");
    let mut site = layout(&["8.4"], true).phpmyadmin.unwrap();
    site.max_body_size = "1g".into();
    let pma = render_phpmyadmin_site(&paths, 8080, &site, None, &["test".to_string()]).unwrap();
    assert!(pma.contains("client_max_body_size 1g;"), "{pma}");
    assert!(!pma.contains("64m"), "{pma}");
}
