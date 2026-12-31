//! Real-binary verification of Plan 06's two irreversible surfaces: the Node.js package (its
//! archive symlinks, the shims that make `npm` work without a PATH, and its removal) and the
//! guided uninstall, which stops every daemon, undoes StackPort's marks and empties the root
//! while the user's own projects survive.
//!
//! Downloads the real Node tarball (52 MB) and the real PHP / nginx-source archives the first
//! time — cached across runs and shared with the other suites under
//! `~/Library/Caches/stackport-it-downloads` — and builds nginx from source (a couple of minutes
//! on an M1), so it only runs when `STACKPORT_IT=1` is set:
//!
//! ```text
//! STACKPORT_IT=1 cargo test --manifest-path src-tauri/Cargo.toml --test app_shell_it \
//!     -- --ignored --nocapture
//! ```
//!
//! Without `STACKPORT_IT=1` each test body returns immediately after printing a note; the
//! `#[ignore]` attribute also keeps a plain `cargo test` from running them at all (they are
//! reported as ignored).
//!
//! **Nothing here touches the real machine.** Each test works in its own `tempfile::tempdir()`
//! with its own ports — 18083/18446, against `runtime_it`'s 18080/18443, `config_editing_it`'s
//! 18081/18444, `sites_it`'s 18082/18445 and `mysql_it`'s 13307, so every suite can run in one
//! `cargo test` invocation — and the uninstall test passes a **temp HOME**, a temp resolver
//! directory and temp `Application Support` / `Logs` directories into `UninstallCtx`.
//! `/Applications/StackPort`, `/etc`, the login keychain, Firefox's defaults domain, the real
//! `~/.zshrc` and `~/Library/LaunchAgents` are never read or written: see the safety rule on
//! [`an_uninstall_stops_everything_and_keeps_the_projects`].
use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use stackport_lib::core::config::ConfigStore;
use stackport_lib::core::events::RecordingSink;
use stackport_lib::core::paths::{Paths, APP_IDENTIFIER};
use stackport_lib::core::state::{AppState, RuntimeCtx};
use stackport_lib::installer::manifest::Manifest;
use stackport_lib::installer::remove::uninstall_package;
use stackport_lib::process::ports::tcp_port_free;
use stackport_lib::services::node::{installed_node, NODE_ID};
use stackport_lib::services::registry::Registry;
use stackport_lib::services::runtime::ServiceState;
use stackport_lib::shell::path as shellpath;
use stackport_lib::uninstall::plan::{
    plan, StepId, UninstallFacts, UninstallOptions, CONFIRM_PHRASE,
};
use stackport_lib::uninstall::run::{run_all, StepResult, StepStatus, UninstallCtx};

mod common;
use common::{install, it_enabled, prepared_root, write};

const HTTP_PORT: u16 = 18083;
const HTTPS_PORT: u16 = 18446;
const NODE_VERSION: &str = "24.24.0";
/// What `render_node_shims` writes into `bin/`, and what the uninstall has to take away again.
const NODE_SHIMS: [&str; 4] = ["node", "npm", "npx", "corepack"];
/// The three `bin/` entries the Node archive ships as symlinks into `lib/node_modules/…`. Their
/// survival is what proves the tar extractor recreated links instead of copying or skipping.
const NODE_ARCHIVE_LINKS: [&str; 3] = ["npm", "npx", "corepack"];
/// The user's own `~/.zshrc`, byte for byte what has to come back after the uninstall.
const ZSHRC_BEFORE: &str = "# the user's own file\nexport EDITOR=nano\nalias ll='ls -la'\n";
const ARTISAN: &str = "#!/usr/bin/env php\n<?php // acmestore\n";
const INDEX_PHP: &str = "<?php echo \"ACMESTORE OK\";\n";

// --- shared setup helpers (the shape comes from `tests/runtime_it.rs`) ----------------------

/// A configured `AppState` on `paths`, with the suite's own ports written into
/// `config/stackport.json` (which is also what makes the root recognisable to the uninstall's
/// `looks_like_stackport` guard).
fn configured_state(paths: &Paths, dns_port: u16) -> Arc<AppState> {
    let config = Arc::new(ConfigStore::load_or_default(paths).unwrap());
    config
        .update(|c| {
            c.ports.http = HTTP_PORT;
            c.ports.https = HTTPS_PORT;
            c.ports.dns = dns_port;
        })
        .unwrap();
    let state = Arc::new(AppState::new(
        Arc::new(RecordingSink::default()),
        Arc::new(Manifest::bundled().unwrap()),
        Arc::new(Registry::default_registry()),
        stackport_lib::installer::download::http_client().unwrap(),
    ));
    state.set_runtime(RuntimeCtx {
        paths: paths.clone(),
        config,
    });
    state
}

/// Runs a shim with **nothing** inherited from this process except a minimal `PATH`: the whole
/// point of the generated shims is that they resolve StackPort's own Node by absolute path.
fn run_shim(paths: &Paths, name: &str, arg: &str) -> (bool, String) {
    let shim = paths.bin().join(name);
    let out = Command::new(&shim)
        .arg(arg)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap_or_else(|e| panic!("{} {arg}: {e}", shim.display()));
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text.trim().to_string())
}

/// The two tests run in parallel in one process, so the cursor makes sure a second call never
/// hands back the number the first one is about to bind.
static DNS_CURSOR: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
/// 18500–18599: the suite's own range, above the well-known ports, below macOS's ephemeral
/// range (49152+), never StackPort's real DNS port (35353) and never another suite's.
const DNS_FIRST: u16 = 18_500;
const DNS_COUNT: u16 = 100;

/// A loopback port that is free for **UDP and TCP** right now — what `dns::server::bind` takes.
/// `dns::testkit::free_port` is `#[cfg(test)]` inside the lib and therefore unreachable from
/// `tests/`, so the same walk lives here.
fn free_dns_port() -> u16 {
    for _ in 0..DNS_COUNT {
        let port =
            DNS_FIRST + DNS_CURSOR.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % DNS_COUNT;
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, port));
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, port));
        if udp.is_ok() && tcp.is_ok() {
            return port; // both probes drop here, before the server binds for real
        }
    }
    panic!("no free DNS port in {DNS_FIRST}..{}", DNS_FIRST + DNS_COUNT);
}

fn dns_port_free(port: u16) -> bool {
    UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

/// The names directly inside `dir`, sorted — used to say "only `www` is left" without caring
/// about the order the filesystem hands entries back in.
fn entry_names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

fn step_ids(steps: &[stackport_lib::uninstall::plan::UninstallStep]) -> Vec<StepId> {
    steps.iter().map(|s| s.id).collect()
}

/// StackPort's own two directories outside the root, under a **temp** home. The shapes are what
/// `uninstall::run`'s `remove_app_dir` insists on before it recurses into anything:
/// `<home>/Library/<Application Support|Logs>/<bundle identifier>`.
fn app_support_in(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join(APP_IDENTIFIER)
}

fn app_logs_in(home: &Path) -> PathBuf {
    home.join("Library").join("Logs").join(APP_IDENTIFIER)
}

/// A temp HOME carrying the two directories the uninstall removes, each with a file in it so a
/// deletion is provable, and a `.zshrc` with the user's own lines in it.
fn prepared_home(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    write(&home.join(".zshrc"), ZSHRC_BEFORE);
    write(&app_support_in(&home).join("app.json"), "{}\n");
    write(&app_logs_in(&home).join("stackport.log"), "started\n");
    home
}

// --- Test 1 ---------------------------------------------------------------------------------

/// The Node package end to end: a real 52 MB tarball, the archive's own symlinks, the four
/// generated shims running with an empty environment, and a removal that takes all of it.
#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn node_installs_and_its_shims_really_run() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = prepared_root(tmp.path());
    let state = configured_state(&paths, free_dns_port());

    install(&state, NODE_ID, NODE_VERSION).await;

    // --- 1. The package reports itself installed at the version that was asked for.
    let installed = installed_node(&paths).expect("installed_node after a successful install");
    assert_eq!(installed.version, NODE_VERSION);
    assert_eq!(installed.path, paths.node_dir(NODE_VERSION));

    // --- 2. The real binary is there, and it is the real thing (the archive's `bin/node` is
    // ~110 MB; anything under 50 MB would be a stub or a truncated extraction).
    let node_bin = paths.node_dir(NODE_VERSION).join("bin/node");
    let size = std::fs::metadata(&node_bin)
        .unwrap_or_else(|e| panic!("{}: {e}", node_bin.display()))
        .len();
    assert!(size > 50_000_000, "bin/node is only {size} bytes");

    // --- 3. The archive's own `bin/` entries for npm/npx/corepack are symlinks, and the tar
    // extractor recreated them as such rather than dereferencing or dropping them.
    for tool in NODE_ARCHIVE_LINKS {
        let link = paths.node_dir(NODE_VERSION).join("bin").join(tool);
        let meta =
            std::fs::symlink_metadata(&link).unwrap_or_else(|e| panic!("{}: {e}", link.display()));
        assert!(
            meta.file_type().is_symlink(),
            "{} is not a symlink",
            link.display()
        );
    }

    // --- 4. `bin/node --version` runs with an empty environment: the shim resolves StackPort's
    // own Node by absolute path and depends on nothing outside the root.
    let (ok, text) = run_shim(&paths, "node", "--version");
    assert!(ok, "bin/node --version failed: {text}");
    assert_eq!(text, format!("v{NODE_VERSION}"));

    // --- 5. `bin/npm --version` is the assertion the whole "call the CLI script directly"
    // decision exists for: the archive's own `bin/npm` symlink would fail here, because its
    // `#!/usr/bin/env node` shebang cannot find a `node` that is not on PATH.
    let (ok, text) = run_shim(&paths, "npm", "--version");
    assert!(ok, "bin/npm --version failed: {text}");
    assert!(
        text.chars().next().is_some_and(|c| c.is_ascii_digit()),
        "npm printed {text:?} instead of a version"
    );

    // --- 6. Removing the package takes the version directory and all four shims with it.
    uninstall_package(&state, NODE_ID, NODE_VERSION, false)
        .await
        .expect("node uninstall");
    assert!(!paths.node_dir(NODE_VERSION).exists());
    assert!(installed_node(&paths).is_none());
    for shim in NODE_SHIMS {
        let shim = paths.bin().join(shim);
        assert!(!shim.exists(), "{} survived the uninstall", shim.display());
    }
}

// --- Test 2 ---------------------------------------------------------------------------------

/// The facts the confirm dialog is built from, assembled **by hand** so the three privileged
/// steps can never be planned. See the safety rule on the test below.
/// Item 24: the property Plan 06's audit demanded and could not test — nothing this suite plans
/// may make macOS put up a password dialog. Asserted on the flag itself rather than inferred
/// from the step list: a future step that sets `needs_admin` without changing the ids would slip
/// straight past a `step_ids` comparison.
fn assert_no_privileged_step(steps: &[stackport_lib::uninstall::plan::UninstallStep]) {
    let privileged: Vec<_> = steps
        .iter()
        .filter(|s| s.needs_admin)
        .map(|s| s.id)
        .collect();
    assert!(
        privileged.is_empty(),
        "an integration test must never reach the admin prompt: {privileged:?}"
    );
}

fn facts_for(
    paths: &Paths,
    home: &Path,
    running: Vec<String>,
    login_item_enabled: bool,
    path_files: Vec<String>,
) -> UninstallFacts {
    UninstallFacts {
        root: paths.root().to_path_buf(),
        running_services: running,
        // Empty on purpose: `RemoveResolvers` must never be planned here.
        resolver_tlds: Vec::new(),
        // False on purpose: `UntrustCa` must never be planned here.
        ca_present: false,
        // False on purpose: `RemoveFirefoxPolicy` must never be planned here.
        firefox_policy: false,
        login_item_enabled,
        path_files,
        app_support: app_support_in(home),
        app_logs: app_logs_in(home),
        www_entries: std::fs::read_dir(paths.www())
            .map(|entries| entries.flatten().count())
            .unwrap_or(0),
    }
}

/// The guided uninstall against real daemons: it stops nginx, php-fpm and the in-process DNS
/// server, removes the PATH block from a temp `.zshrc`, deletes StackPort's own two directories
/// under a temp HOME and empties the root — while `www/` and everything in it survives byte for
/// byte. The tail then proves the other half: with the typed confirmation, `www/` goes too.
///
/// **Safety rule (binding).** The planned step list must not contain `RemoveResolvers`,
/// `UntrustCa` or `RemoveFirefoxPolicy`, and the test asserts that before anything runs. An
/// integration test drives the real `AppState`, whose `runner` is the real `SystemRunner`
/// (this suite deliberately runs without the `it-seam` feature that would expose
/// `process::cmd::fake`, so the runner is real):
/// `dns::resolver::uninstall_in` would run `osascript … with administrator privileges` — a
/// password dialog, and a script that edits the **real** `/etc/resolver` whatever `dir` says —
/// and `UntrustCa` would drive `security` against the real login keychain. The facts above are
/// built by hand precisely so those three steps are never planned; the privileged removal is
/// covered instead by Task 7's lib-level `a_default_uninstall_clears_everything_but_the_projects`,
/// which drives the same `run_all` through a `FakeRunner` and asserts the exact recorded argv.
/// Because they are not planned, `/etc/resolver`, the keychain and Firefox's defaults domain are
/// never read or written by this test.
#[ignore]
#[tokio::test(flavor = "multi_thread")]
async fn an_uninstall_stops_everything_and_keeps_the_projects() {
    if !it_enabled() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = prepared_root(tmp.path());
    let home = prepared_home(tmp.path());
    let dns_port = free_dns_port();
    let state = configured_state(&paths, dns_port);
    // Grabbed now (both exist as soon as `set_runtime` has run, and nothing calls it again) so
    // the cleanup below can stop whatever the scenario managed to start even if it panics
    // partway through — the same arrangement as `runtime_it` and `sites_it`.
    let sup = state.supervisor().unwrap();
    let dns = state.dns().unwrap();

    let manifest = Manifest::bundled().unwrap();
    let cacert = manifest.default_version("cacert").unwrap().version.clone();
    let php = manifest.default_version("php").unwrap().version.clone();
    let nginx = manifest.default_version("nginx").unwrap().version.clone();

    // Every `on_result` callback the executor makes, in order, so the test can check that the
    // caller is told about each step and not just handed a list at the end.
    let recorded: Arc<Mutex<Vec<StepResult>>> = Arc::new(Mutex::new(Vec::new()));

    // The scenario runs on a spawned task so a panicking assertion is delivered as an
    // `Err(JoinError)` instead of unwinding straight through this function: that lets the
    // `stop_all` / port-free cleanup below run unconditionally, on both the happy path and a
    // failure, exactly like `runtime_it.rs`.
    let scenario = {
        let state = state.clone();
        let paths = paths.clone();
        let sup = sup.clone();
        let dns = dns.clone();
        let home = home.clone();
        let recorded = recorded.clone();
        tokio::spawn(async move {
            install(&state, "cacert", &cacert).await;
            install(&state, "php", &php).await;
            install(&state, "nginx", &nginx).await;

            // The user's own project, inside the root's `www/` — the one thing the uninstall
            // must not touch.
            let project = paths.www().join("acmestore");
            write(&project.join("artisan"), ARTISAN);
            write(&project.join("public/index.php"), INDEX_PHP);

            // The PATH block goes into the **temp** HOME, never the real one.
            let files = shellpath::enable(&home, paths.root(), &paths.shell_backups()).unwrap();
            let zshrc = home.join(".zshrc");
            assert_eq!(
                files.len(),
                1,
                "only ~/.zshrc exists in the temp home: {files:?}"
            );
            let before = std::fs::read_to_string(&zshrc).unwrap();
            assert!(
                before.contains(shellpath::BEGIN) && before.contains("/bin:$PATH"),
                "the block should be in the temp .zshrc: {before}"
            );

            // Real daemons on the suite's own ports, plus the in-process DNS server — so the
            // stop sweep has something of every kind to stop.
            for (id, r) in sup.start_all(false).await {
                r.unwrap_or_else(|e| panic!("{id}: {e:?}"));
            }
            dns.start().await.expect("dns server");
            let running: Vec<String> = sup
                .list()
                .iter()
                .chain(std::iter::once(&dns.status()))
                .filter(|s| {
                    matches!(
                        s.state,
                        ServiceState::Starting | ServiceState::Running | ServiceState::Stopping
                    )
                })
                .map(|s| s.id.clone())
                .collect();
            assert!(
                running.iter().any(|id| id == "nginx")
                    && running.iter().any(|id| id.starts_with("php-"))
                    && running.iter().any(|id| id == "dns"),
                "nginx, php-fpm and dns should all be up: {running:?}"
            );
            assert!(!tcp_port_free(HTTP_PORT), "nginx should hold {HTTP_PORT}");
            assert!(!dns_port_free(dns_port), "dns should hold {dns_port}");

            let facts = facts_for(
                &paths,
                &home,
                running,
                false,
                vec![zshrc.display().to_string()],
            );
            let options = UninstallOptions::default();
            assert!(options.keep_www, "the default is to keep the projects");
            let steps = plan(&facts, &options);

            // --- 1. THE SAFETY ASSERTION, before anything runs: exactly these five steps, and
            // not one of the three privileged ones. Nothing below can reach `/etc/resolver`,
            // the login keychain or Firefox, because no step that would is in the list.
            assert_eq!(
                step_ids(&steps),
                vec![
                    StepId::StopServices,
                    StepId::RemovePathBlock,
                    StepId::RemoveRoot,
                    StepId::RemoveAppSupport,
                    StepId::RemoveAppLogs,
                ],
                "the planned steps must not contain RemoveResolvers/UntrustCa/RemoveFirefoxPolicy"
            );

            // The shared download cache is reached through `cache/downloads`, a symlink into the
            // real home. `remove_dir_all` unlinks a symlink instead of descending, so the cache
            // is safe either way — but the destructive step is not the place to rely on that, so
            // the link is swapped for an ordinary empty directory first.
            std::fs::remove_file(paths.cache_downloads()).unwrap();
            std::fs::create_dir_all(paths.cache_downloads()).unwrap();

            let disable_login_item = || Ok(());
            let sink = recorded.clone();
            let on_result = move |r: &StepResult| {
                sink.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(r.clone());
            };
            let ctx = UninstallCtx {
                state: &state,
                facts: &facts,
                home: home.clone(),
                // A scratch directory, never `/etc/resolver`. Unused here: no resolver step is
                // planned, and nothing else in the executor reads it.
                resolver_dir: paths.tmp().join("resolver"),
                app_support: facts.app_support.clone(),
                app_logs: facts.app_logs.clone(),
                disable_login_item: &disable_login_item,
                log: &|_| {},
            };
            let results = run_all(&ctx, &steps, &options, &on_result).await;

            // --- 2. Every step reported, once, in the planned order, and every one of them done.
            assert!(!results.is_empty());
            assert_eq!(
                results.iter().map(|r| r.id).collect::<Vec<_>>(),
                step_ids(&steps)
            );
            for r in &results {
                assert_eq!(r.status, StepStatus::Done, "{:?}: {}", r.id, r.message);
            }
            assert_eq!(
                recorded
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .map(|r| r.id)
                    .collect::<Vec<_>>(),
                step_ids(&steps),
                "the caller is told about each step as it finishes"
            );

            // --- 3. The daemons really stopped before their files went: nothing is left running
            // and both ports are free again.
            assert!(
                sup.list().iter().all(|s| !matches!(
                    s.state,
                    ServiceState::Starting | ServiceState::Running | ServiceState::Stopping
                )),
                "{:?}",
                sup.list()
            );
            assert_eq!(dns.status().state, ServiceState::Stopped);
            assert!(tcp_port_free(HTTP_PORT), "{HTTP_PORT} is still held");
            assert!(tcp_port_free(HTTPS_PORT), "{HTTPS_PORT} is still held");
            assert!(dns_port_free(dns_port), "{dns_port} is still held");

            // --- 4. The user's project survived, byte for byte.
            assert_eq!(
                std::fs::read_to_string(project.join("artisan")).unwrap(),
                ARTISAN
            );
            assert_eq!(
                std::fs::read_to_string(project.join("public/index.php")).unwrap(),
                INDEX_PHP
            );

            // --- 5. …and nothing else under the root did: `www` is the only entry left.
            assert_eq!(entry_names(paths.root()), vec!["www".to_string()]);
            for gone in [
                paths.services(),
                paths.config(),
                paths.logs(),
                paths.run(),
                paths.bin(),
            ] {
                assert!(!gone.exists(), "{} survived", gone.display());
            }

            // --- 6. The temp `.zshrc` is back to the user's own bytes, and the temp HOME holds
            // nothing but it and the now-empty `Library` the two deleted directories sat in.
            assert_eq!(std::fs::read_to_string(&zshrc).unwrap(), ZSHRC_BEFORE);
            assert_eq!(
                entry_names(&home),
                vec![".zshrc".to_string(), "Library".to_string()]
            );

            // --- 7. StackPort's own two directories outside the root are gone; their macOS
            // parents, which are not ours, are untouched.
            assert!(!app_support_in(&home).exists());
            assert!(!app_logs_in(&home).exists());
            assert!(home.join("Library").join("Application Support").is_dir());
            assert!(home.join("Library").join("Logs").is_dir());

            // --- 8. The shared download cache — reached through a symlink that lived inside the
            // root — is still there. The uninstall unlinks, it never follows.
            assert!(stackport_lib::core::paths::home()
                .join("Library/Caches/stackport-it-downloads")
                .is_dir());

            // --- 9. The other half, on a root of its own: the typed confirmation takes `www`
            // too, and the login-item step goes through the executor's seam.
            an_uninstall_with_the_phrase_takes_the_projects_too().await;
        })
    };
    let outcome = scenario.await;

    // --- 10. Unconditional cleanup + its own verification, whether or not the scenario above
    // passed, so a failed assertion never leaves nginx, php-fpm or the DNS server behind.
    sup.stop_all().await;
    let _ = dns.stop().await;
    assert!(sup.list().iter().all(|s| s.state == ServiceState::Stopped));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(tcp_port_free(HTTP_PORT));
    assert!(tcp_port_free(HTTPS_PORT));
    assert!(dns_port_free(dns_port));

    // Re-raise the scenario's panic (job log and all) now that cleanup has run.
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

/// The tail of the test above, on a fresh root with no packages and nothing running: `keepWww:
/// false` with the typed phrase deletes the projects and the root folder itself, an empty
/// confirmation is refused before a single file is touched, and `DisableLoginItem` — planned
/// here, unlike above — goes through the `UninstallCtx` seam rather than near
/// `~/Library/LaunchAgents`.
async fn an_uninstall_with_the_phrase_takes_the_projects_too() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path().join("root"));
    paths.ensure_layout().unwrap();
    let home = prepared_home(tmp.path());
    let state = configured_state(&paths, free_dns_port());

    let project = paths.www().join("acmestore");
    write(&project.join("artisan"), ARTISAN);

    let facts = facts_for(&paths, &home, Vec::new(), true, Vec::new());
    assert_eq!(facts.www_entries, 1);

    // The seam: a closure the test owns, so nothing goes anywhere near the real LaunchAgents.
    let calls = Arc::new(Mutex::new(0usize));
    let counter = calls.clone();
    let disable_login_item = move || {
        *counter.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Ok(())
    };
    let noop = |_: &StepResult| {};
    let ctx = UninstallCtx {
        state: &state,
        facts: &facts,
        home: home.clone(),
        resolver_dir: paths.tmp().join("resolver"),
        app_support: facts.app_support.clone(),
        app_logs: facts.app_logs.clone(),
        disable_login_item: &disable_login_item,
        log: &|_| {},
    };

    // --- a. Without the phrase the root is refused, and nothing in it is deleted. `run_all`
    // always prepends its own stop sweep, so two results come back for one handed-over step.
    let refused_options = UninstallOptions {
        keep_www: false,
        confirmation: String::new(),
    };
    let refused_plan = plan(&facts, &refused_options);
    assert_no_privileged_step(&refused_plan);
    let root_only: Vec<_> = refused_plan
        .into_iter()
        .filter(|s| s.id == StepId::RemoveRoot)
        .collect();
    let refused = run_all(&ctx, &root_only, &refused_options, &noop).await;
    assert_eq!(
        refused.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![StepId::StopServices, StepId::RemoveRoot]
    );
    assert_eq!(refused[1].status, StepStatus::Failed, "{:?}", refused[1]);
    assert!(
        refused[1].message.contains(CONFIRM_PHRASE),
        "the refusal should say what to type: {}",
        refused[1].message
    );
    assert!(
        project.join("artisan").is_file(),
        "nothing may be deleted yet"
    );

    // --- b. With it, everything goes — projects, root folder and all.
    let options = UninstallOptions {
        keep_www: false,
        confirmation: CONFIRM_PHRASE.to_string(),
    };
    let steps = plan(&facts, &options);
    assert_no_privileged_step(&steps);
    assert_eq!(
        step_ids(&steps),
        vec![
            StepId::StopServices,
            StepId::DisableLoginItem,
            StepId::RemoveRoot,
            StepId::RemoveAppSupport,
            StepId::RemoveAppLogs,
        ],
        "still no privileged step, and the login item is planned this time"
    );
    let results = run_all(&ctx, &steps, &options, &noop).await;
    for r in &results {
        assert_eq!(r.status, StepStatus::Done, "{:?}: {}", r.id, r.message);
    }
    assert!(!paths.root().exists(), "the root folder itself has to go");
    assert_eq!(*calls.lock().unwrap_or_else(|e| e.into_inner()), 1);
    assert!(!app_support_in(&home).exists());
    assert!(!app_logs_in(&home).exists());
    // The temp HOME's own files are untouched: the login item never reached a real LaunchAgent.
    assert_eq!(
        std::fs::read_to_string(home.join(".zshrc")).unwrap(),
        ZSHRC_BEFORE
    );
}
