use super::*;
use crate::core::paths::Paths;

/// The built-in DNS server is an in-process tokio task, so `ServiceStatus.pid` is always `None`
/// and the app's own pid never reaches `known`. The UDP socket on the DNS port is nevertheless
/// held by StackPort itself — without this rule every healthy machine reports a `portConflict`
/// Error against StackPort.
#[test]
fn the_apps_own_pid_on_the_dns_port_is_ours() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let app_pid = 4242;

    let us = PortOwner {
        pid: app_pid,
        name: "StackPort".into(),
    };
    assert!(
        owner_is_ours(&paths, Some(&us), &[], app_pid),
        "the in-process DNS server's socket is held by the app itself"
    );

    // A supervised child is still recognised through `known`, …
    let child = PortOwner {
        pid: 99,
        name: "nginx".into(),
    };
    assert!(owner_is_ours(&paths, Some(&child), &[99], app_pid));
    // … a genuinely foreign listener is still foreign, …
    let launchd = PortOwner {
        pid: 1,
        name: "launchd".into(),
    };
    assert!(!owner_is_ours(&paths, Some(&launchd), &[], app_pid));
    // … and "nobody is listening" is never ours.
    assert!(!owner_is_ours(&paths, None, &[], app_pid));
}

/// Item 24: `port_facts` shelled out to the real `/usr/sbin/lsof`, so the doctor's port rows
/// described the developer's machine and no test could say anything about them. `DoctorCtx`
/// already carries a `runner` for exactly this reason — the lsof calls go through it now.
#[test]
fn port_facts_asks_the_injected_runner_rather_than_the_real_lsof() {
    use crate::core::config::AppConfig;
    use crate::process::cmd::fake::{ok, FakeRunner};

    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    let mut config = AppConfig::default();
    // High, certainly-unused ports: a real `lsof` would find nothing on any of them, so an
    // owner in the result can only have come from the fake.
    (config.ports.http, config.ports.https) = (41080, 41443);
    (config.ports.mysql, config.ports.dns) = (43306, 45353);
    // HTTP, HTTPS, MySQL (`-iTCP`), then DNS (`-iUDP`, which needs the `n` address row).
    let runner = FakeRunner::new(vec![
        ok("p777\ncnginx\n"),
        ok(""),
        ok(""),
        ok(&format!("p888\ncdnsmasq\nn*:{}\n", 45353)),
    ]);
    let ctx = DoctorCtx {
        paths: &paths,
        config: &config,
        runner: &runner,
        statuses: &[],
        resolver_dir: tmp.path(),
        home: tmp.path(),
        system_root: tmp.path(),
        brew: &[],
        firefox_app: &tmp.path().join("no-firefox"),
        cert_names: Vec::new(),
        sites_error: None,
        site_paths: Vec::new(),
        disk_free_bytes: 0,
        https_rendered: false,
    };

    let facts = port_facts(&ctx, &[], 4242);

    let http = facts.iter().find(|f| f.role == PortRole::Http).unwrap();
    assert_eq!(http.owner.as_ref().map(|o| o.name.as_str()), Some("nginx"));
    let dns = facts.iter().find(|f| f.role == PortRole::Dns).unwrap();
    assert_eq!(dns.owner.as_ref().map(|o| o.name.as_str()), Some("dnsmasq"));
    let mysql = facts.iter().find(|f| f.role == PortRole::Mysql).unwrap();
    assert_eq!(mysql.owner, None, "an empty lsof answer names nobody");
    for call in runner.calls() {
        assert_eq!(call.program, "/usr/sbin/lsof", "{call:?}");
    }
}
