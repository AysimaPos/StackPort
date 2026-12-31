use super::*;
use crate::core::config::ConfigStore;
use crate::core::events::RecordingSink;
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::doctor::{CheckId, FixId};
use crate::installer::manifest::Manifest;
use crate::process::cmd::fake::FakeRunner;
use crate::services::registry::Registry;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A temp root, a temp HOME, a temp `/etc/resolver` and a temp `/` — no doctor test may look at
/// the real ones (Global Constraints). The runner is scripted, so nothing external runs either.
pub(super) struct Fixture {
    pub(super) _tmp: tempfile::TempDir,
    pub(super) state: AppState,
    pub(super) paths: Paths,
    pub(super) home: PathBuf,
    pub(super) resolver_dir: PathBuf,
    pub(super) system_root: PathBuf,
    /// Kept so a test can assert what the doctor did **not** ask an external program.
    pub(super) runner: Arc<FakeRunner>,
}

impl Fixture {
    pub(super) fn new(runner: Arc<FakeRunner>) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("root"));
        paths.ensure_layout().unwrap();
        for dir in ["home", "resolver", "system"] {
            std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
        }
        let mut state = AppState::new(
            Arc::new(RecordingSink::default()),
            Arc::new(Manifest::bundled().unwrap()),
            Arc::new(Registry::default_registry()),
            crate::installer::download::http_client().unwrap(),
        );
        state.runner = runner.clone();
        let config = Arc::new(ConfigStore::load_or_default(&paths).unwrap());
        // Free high ports, never 80/443/3306 (review I5): `port_facts` shells out to the real
        // `lsof`, so a fixture that kept the defaults inspected whatever is listening on this
        // Mac right now — and a doctor test must describe its own temp machine, nothing else.
        config
            .update(|c| {
                c.ports.http = crate::dns::testkit::free_port();
                c.ports.https = crate::dns::testkit::free_port();
                c.ports.mysql = crate::dns::testkit::free_port();
                c.ports.dns = crate::dns::testkit::free_port();
            })
            .unwrap();
        state.set_runtime(RuntimeCtx {
            paths: paths.clone(),
            config,
        });
        Self {
            paths,
            home: tmp.path().join("home"),
            resolver_dir: tmp.path().join("resolver"),
            system_root: tmp.path().join("system"),
            state,
            runner,
            _tmp: tmp,
        }
    }

    pub(super) async fn report(&self) -> SystemDoctorReport {
        // `home` before `resolver_dir` in both entry points (review M3): two `&Path`s in the
        // wrong order would compile silently and write `.zshrc` into `/etc/resolver`.
        report_checked(
            &self.state,
            &self.home,
            &self.resolver_dir,
            &self.system_root,
        )
        .await
        .expect("the doctor always has something to say")
    }

    pub(super) async fn fix(
        &self,
        fix: FixId,
        key: Option<String>,
    ) -> AppResult<SystemDoctorReport> {
        fix_checked(
            &self.state,
            fix,
            key,
            &self.home,
            &self.resolver_dir,
            &self.system_root,
        )
        .await
    }
}

pub(super) fn ids(report: &SystemDoctorReport) -> Vec<CheckId> {
    report.findings.iter().map(|f| f.id).collect()
}

/// A runner that answers nothing: every scripted output list is empty, so `FakeRunner` returns
/// an error for each call — which is what "no Homebrew, no lsof, no security" looks like.
pub(super) fn silent_runner() -> Arc<FakeRunner> {
    Arc::new(FakeRunner::new(vec![]))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bare_root_reports_what_is_missing_and_counts_it() {
    let f = Fixture::new(silent_runner());

    let report = f.report().await;

    let ids = ids(&report);
    assert!(ids.contains(&CheckId::CaMissing), "{ids:?}");
    assert!(ids.contains(&CheckId::DnsNotRunning), "{ids:?}");
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.id == CheckId::ResolverMissing && f.key.as_deref() == Some("test")),
        "{ids:?}"
    );
    assert!(!ids.contains(&CheckId::AllGood), "{ids:?}");
    assert!(report.counts.warn >= 3, "{:?}", report.counts);
    chrono::DateTime::parse_from_rfc3339(&report.checked_at)
        .expect("checked_at is RFC 3339 local time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_survives_a_machine_without_homebrew_or_lsof() {
    let f = Fixture::new(silent_runner());

    // Every external command fails; the doctor must still answer rather than fail the page.
    let report = f.report().await;

    assert!(!report.findings.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_sites_json_becomes_an_error_finding() {
    let f = Fixture::new(silent_runner());
    std::fs::write(f.paths.sites_file(), "{ not json").unwrap();

    let report = f.report().await;

    let broken: Vec<&crate::doctor::Finding> = report
        .findings
        .iter()
        .filter(|f| f.id == CheckId::SitesUnreadable)
        .collect();
    assert_eq!(broken.len(), 1, "{:?}", ids(&report));
    assert_eq!(broken[0].link.as_deref(), Some("/sites"));
    assert!(broken[0].fix.is_none(), "there is nothing safe to click");
    assert!(
        ids(&report).contains(&CheckId::CaMissing),
        "and the rest of the report is still there"
    );
}

/// The certificate list the doctor checks is `_default` plus the domains of sites that really
/// came out of `sites::store::load` — never an unvalidated name (addendum A8).
#[tokio::test(flavor = "multi_thread")]
async fn the_certificate_list_is_the_default_plus_the_saved_site_domains() {
    let f = Fixture::new(silent_runner());
    crate::sites::store::save(
        &f.paths,
        &[crate::sites::model::Site {
            id: "shop".into(),
            name: "Shop".into(),
            domain: "shop.test".into(),
            aliases: Vec::new(),
            path: PathBuf::from("/projects/shop"),
            public_path: "public".into(),
            kind: crate::sites::model::SiteKind::Laravel,
            php: Some("8.4".into()),
            ssl: true,
            force_https: true,
            max_body_size: "256m".into(),
            created_at: "2026-09-17T10:00:00+03:00".into(),
        }],
    )
    .unwrap();

    let seed = DoctorSeed::of(
        &f.state,
        f.resolver_dir.clone(),
        f.home.clone(),
        f.system_root.clone(),
    )
    .unwrap();
    let inputs = seed.gather();

    assert_eq!(
        inputs.ctx().cert_names,
        [
            crate::ssl::leaf::DEFAULT_CERT.to_string(),
            "shop.test".into()
        ]
    );
    assert!(inputs.ctx().sites_error.is_none());
    assert_eq!(inputs.ctx().home, Path::new(&f.home));
}
