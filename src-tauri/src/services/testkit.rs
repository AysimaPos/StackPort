//! The crate's one fake [`Runtime`]: a daemon that is really `/bin/sh -c <script>`, with a knob
//! for each thing a real runtime does differently (its stop policy, whether it can be reloaded
//! at all, whether it keeps a diagnostics log, whether it insists on a port, whether it ever
//! becomes healthy).
//!
//! It lives under `services/` rather than next to the supervisor because both sides need it:
//! `process::supervisor`'s tests drive it through the supervisor, and `services::configure`'s
//! tests need a reloadable runtime to prove a reload reached one. It used to exist twice for
//! exactly that reason — `supervisor/testkit.rs` and a cut-down `FakeReloadable` in
//! `services/configure_apply_tests.rs`.
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::core::errors::{AppError, AppResult};
use crate::core::paths::Paths;
use crate::core::state::RuntimeCtx;
use crate::process::child::SpawnSpec;
use crate::process::health::HealthCheck;
use crate::process::signals::Signal;
use crate::services::runtime::{Runtime, StopPolicy};

/// A runtime whose daemon is `/bin/sh -c <script>`; health is "pid alive" after `ready_after`.
pub(crate) struct FakeRuntime {
    pub(crate) id: String,
    pub(crate) script: String,
    pub(crate) program: PathBuf,
    pub(crate) policy: StopPolicy,
    pub(crate) deps: Vec<String>,
    /// Counts `pre_reload` calls — the supervisor runs it on every reload, so it doubles as
    /// "how many times was this runtime asked to pick up a new configuration".
    pub(crate) reloads: Arc<AtomicUsize>,
    /// The signal this runtime reloads with, if any — `None` is a mysqld-shaped runtime that
    /// cannot be reloaded at all.
    pub(crate) reload: Option<Signal>,
    /// Keeps a diagnostics log of its own at [`diag_log`], the way mysqld keeps `log-error`;
    /// the script finds its path in `$DIAG_LOG`.
    pub(crate) diagnostics: bool,
    /// Health is a socket that will never exist, so every start runs into its timeout — the
    /// shape of a daemon that comes up but never becomes reachable.
    pub(crate) never_healthy: bool,
    pub(crate) health_timeout: Duration,
    /// `Runtime::kind`, which is how the reset sweep finds the MySQL runtime among the slots.
    pub(crate) kind: &'static str,
    /// What `pre_reload` answers, the way `nginx -t` answers before a reload signal is sent.
    pub(crate) pre_reload_error: Option<String>,
    /// A port `preflight` insists on having to itself, the way nginx and mysqld do.
    pub(crate) port: Option<u16>,
    /// What [`fake_versioned`] answers; `None` for every other fake.
    pub(crate) version: Arc<dyn Fn() -> Option<String> + Send + Sync>,
}

/// Where a `FakeRuntime` with `diagnostics` keeps its diagnostics log.
pub(crate) fn diag_log(paths: &Paths, id: &str) -> PathBuf {
    paths.logs().join(format!("{id}.diag.log"))
}

impl Runtime for FakeRuntime {
    fn id(&self) -> String {
        self.id.clone()
    }
    fn display_name(&self) -> String {
        format!("Fake {}", self.id)
    }
    fn kind(&self) -> &'static str {
        self.kind
    }
    fn version(&self) -> Option<String> {
        (self.version)()
    }
    fn endpoint(&self, _: &RuntimeCtx) -> Option<String> {
        None
    }
    fn dependencies(&self) -> Vec<String> {
        self.deps.clone()
    }
    fn preflight(&self, _: &RuntimeCtx) -> AppResult<()> {
        match self.port {
            Some(port) => crate::process::ports::ensure_port_free(port, &self.display_name()),
            None => Ok(()),
        }
    }
    fn spawn_spec(&self, ctx: &RuntimeCtx) -> AppResult<SpawnSpec> {
        let env = match self.diagnostics_log(ctx) {
            Some(path) => vec![("DIAG_LOG".to_string(), path.display().to_string())],
            None => vec![],
        };
        Ok(SpawnSpec {
            program: self.program.clone(),
            args: vec!["-c".into(), self.script.clone()],
            env,
            cwd: ctx.paths.root().to_path_buf(),
            log_path: ctx.paths.service_out_log(&self.id),
        })
    }
    fn diagnostics_log(&self, ctx: &RuntimeCtx) -> Option<PathBuf> {
        self.diagnostics.then(|| diag_log(&ctx.paths, &self.id))
    }
    fn health(&self, ctx: &RuntimeCtx) -> HealthCheck {
        match self.never_healthy {
            // A path under the temp root that nothing ever binds.
            true => HealthCheck::UnixSocket(ctx.paths.root().join("never.sock")),
            // The supervisor substitutes the real pid for `PidAlive(0)`.
            false => HealthCheck::PidAlive(0),
        }
    }
    fn health_timeout(&self) -> Duration {
        self.health_timeout
    }
    fn stop_policy(&self) -> StopPolicy {
        self.policy
    }
    fn reload_signal(&self) -> Option<Signal> {
        self.reload
    }
    fn pre_reload(&self, _: &RuntimeCtx) -> AppResult<()> {
        self.reloads.fetch_add(1, Ordering::SeqCst);
        match &self.pre_reload_error {
            Some(message) => Err(AppError::new(
                crate::core::errors::ErrorKind::ConfigInvalid,
                message.clone(),
            )),
            None => Ok(()),
        }
    }
    fn config_files(&self, _: &RuntimeCtx) -> Vec<PathBuf> {
        vec![]
    }
    fn log_files(&self, _: &RuntimeCtx) -> Vec<PathBuf> {
        vec![]
    }
}

pub(crate) fn fast_policy() -> StopPolicy {
    StopPolicy {
        graceful: Signal::SIGQUIT,
        graceful_timeout: Duration::from_millis(300),
        term_timeout: Duration::from_millis(300),
    }
}

/// A `/bin/sh -c <script>` fake with the fast stop policy and nothing else set; the helpers
/// below adjust one field each.
pub(crate) fn fake_runtime(id: &str, script: &str) -> FakeRuntime {
    FakeRuntime {
        id: id.into(),
        script: script.into(),
        program: "/bin/sh".into(),
        policy: fast_policy(),
        deps: Vec::new(),
        reloads: Arc::new(AtomicUsize::new(0)),
        reload: Some(Signal::SIGHUP),
        diagnostics: false,
        kind: "fake",
        never_healthy: false,
        health_timeout: Duration::from_secs(3),
        pre_reload_error: None,
        port: None,
        version: Arc::new(|| None),
    }
}

/// A fake whose version is asked for again every time, the way a real runtime's is once another
/// version has been installed next to it.
pub(crate) fn fake_versioned(
    id: &str,
    script: &str,
    version: impl Fn() -> Option<String> + Send + Sync + 'static,
) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        version: Arc::new(version),
        ..fake_runtime(id, script)
    })
}

/// A fake whose reload pre-check fails, the way `nginx -t` does over a broken vhost.
pub(crate) fn fake_failing_reload(id: &str, script: &str, message: &str) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        pre_reload_error: Some(message.to_string()),
        ..fake_runtime(id, script)
    })
}

/// A fake whose daemon binary is `program` — what orphan adoption compares a live pid against.
pub(crate) fn fake_program(id: &str, program: PathBuf) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        program,
        ..fake_runtime(id, "")
    })
}

/// A fake that answers `kind() == "mysql"`, so the reset sweep finds it among the slots, with
/// `program` as its daemon binary.
pub(crate) fn fake_mysqld(id: &str, program: PathBuf) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        program,
        kind: "mysql",
        ..fake_runtime(id, "")
    })
}

/// A fake that insists on `port` before it will start, the way nginx and mysqld do.
pub(crate) fn fake_on_port(id: &str, script: &str, port: u16) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        port: Some(port),
        ..fake_runtime(id, script)
    })
}

pub(crate) fn fake(id: &str, script: &str) -> Arc<dyn Runtime> {
    Arc::new(fake_runtime(id, script))
}

/// A fake with a stop policy of its own and a health check that never passes, so a start always
/// ends in the health-timeout path.
pub(crate) fn fake_never_healthy(
    id: &str,
    script: &str,
    policy: StopPolicy,
    health_timeout: Duration,
) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        policy,
        never_healthy: true,
        health_timeout,
        ..fake_runtime(id, script)
    })
}

pub(crate) fn fake_counting(id: &str, script: &str, reloads: Arc<AtomicUsize>) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        reloads,
        ..fake_runtime(id, script)
    })
}

pub(crate) fn fake_dep(id: &str, script: &str, deps: &[&str]) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        deps: deps.iter().map(|s| s.to_string()).collect(),
        ..fake_runtime(id, script)
    })
}

/// A fake that keeps its own diagnostics log (see [`diag_log`]).
pub(crate) fn fake_diagnosing(id: &str, script: &str) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        diagnostics: true,
        ..fake_runtime(id, script)
    })
}

/// A fake that cannot be reloaded, the way mysqld cannot.
pub(crate) fn fake_without_reload(id: &str, script: &str) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        reload: None,
        ..fake_runtime(id, script)
    })
}

/// A fake whose graceful stop is SIGTERM given `graceful_timeout` — the shape of mysqld's policy.
pub(crate) fn fake_term(id: &str, script: &str, graceful_timeout: Duration) -> Arc<dyn Runtime> {
    Arc::new(FakeRuntime {
        policy: StopPolicy {
            graceful: Signal::SIGTERM,
            graceful_timeout,
            term_timeout: Duration::from_millis(300),
        },
        ..fake_runtime(id, script)
    })
}

// --- Plan 07, Task 3: what Tasks 2, 4 and 5 call into -----------------------------------------

/// Plants an installed `mysql` version (the marker plus the binary `MysqlPackage` looks for).
pub(crate) fn mysqld(paths: &Paths, version: &str) {
    let dir = paths.service_dir("mysql", version);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/mysqld"), b"").unwrap();
    crate::services::traits::mark_installed(&dir).unwrap();
}
