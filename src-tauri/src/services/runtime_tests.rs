use super::*;
use crate::core::paths::Paths;
use crate::services::traits::mark_installed;

fn fake(paths: &Paths, id: &str, version: &str, marker: &str) {
    let dir = paths.service_dir(id, version);
    std::fs::create_dir_all(dir.join(marker).parent().unwrap()).unwrap();
    std::fs::write(dir.join(marker), b"").unwrap();
    mark_installed(&dir).unwrap();
}

#[test]
fn instances_cover_each_php_series_once_and_nginx_last() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    fake(&paths, "php", "8.4.24", "sbin/php-fpm");
    fake(&paths, "php", "8.4.20", "sbin/php-fpm");
    fake(&paths, "php", "8.3.33", "sbin/php-fpm");
    fake(&paths, "nginx", "1.30.5", "bin/nginx");
    let ids: Vec<String> = runtime_instances(&paths).iter().map(|r| r.id()).collect();
    assert_eq!(ids, vec!["php-8.4", "php-8.3", "nginx"]);
    let nginx = runtime_instances(&paths)
        .into_iter()
        .find(|r| r.id() == "nginx")
        .unwrap();
    assert_eq!(
        nginx.dependencies(),
        vec!["php-8.4".to_string(), "php-8.3".to_string()]
    );
    let php84 = runtime_instances(&paths)
        .into_iter()
        .find(|r| r.id() == "php-8.4")
        .unwrap();
    assert_eq!(
        php84.version().as_deref(),
        Some("8.4.24"),
        "newest version of the series"
    );
}

#[test]
fn dependency_order_puts_dependencies_first() {
    let ids = vec![
        "nginx".to_string(),
        "php-8.4".to_string(),
        "php-8.3".to_string(),
    ];
    let ordered = order_by_dependencies(&ids, |id| {
        if id == "nginx" {
            vec!["php-8.4".into(), "php-8.3".into()]
        } else {
            vec![]
        }
    });
    assert_eq!(ordered.last().map(String::as_str), Some("nginx"));
    assert_eq!(ordered.len(), 3);
}

#[test]
fn running_runtime_mapping() {
    let php = crate::services::traits::InstalledVersion {
        id: "php".into(),
        version: "8.4.24".into(),
        series: Some("8.4".into()),
        path: "/x".into(),
    };
    assert_eq!(running_runtime_for("php", &php).as_deref(), Some("php-8.4"));
    let nginx = crate::services::traits::InstalledVersion {
        id: "nginx".into(),
        version: "1.30.5".into(),
        series: None,
        path: "/x".into(),
    };
    assert_eq!(
        running_runtime_for("nginx", &nginx).as_deref(),
        Some("nginx")
    );
    let tool = crate::services::traits::InstalledVersion {
        id: "cacert".into(),
        version: "1".into(),
        series: None,
        path: "/x".into(),
    };
    assert!(running_runtime_for("cacert", &tool).is_none());
}

#[test]
fn runtime_instances_include_the_newest_mysql_and_the_mapping_names_it() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    for v in ["8.4.10", "8.4.11"] {
        let dir = paths.service_dir("mysql", v);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("bin/mysqld"), b"").unwrap();
        crate::services::traits::mark_installed(&dir).unwrap();
    }
    let ids: Vec<String> = runtime_instances(&paths).iter().map(|r| r.id()).collect();
    assert_eq!(ids, vec!["mysql-8.4"]);
    let inst = runtime_instances(&paths);
    assert_eq!(
        inst[0].version().as_deref(),
        Some("8.4.11"),
        "newest version of the series"
    );
    let v = crate::services::traits::InstalledVersion {
        id: "mysql".into(),
        version: "8.4.11".into(),
        series: Some("8.4".into()),
        path: "/x".into(),
    };
    assert_eq!(
        running_runtime_for("mysql", &v).as_deref(),
        Some("mysql-8.4")
    );
}
