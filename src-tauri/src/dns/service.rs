//! `DnsService`: lifecycle, status events and the Services page integration (Plan 04, Task 3).
//!
//! The DNS server is an in-process tokio task, not a child process, so the pid-based
//! `Supervisor` cannot own it. This module gives it the same surface instead: start/stop/
//! restart, a health check, a `ServiceStatus` with id `dns` and the very same `service:status`
//! events — the Services page lists it like any other service without the supervisor ever
//! learning about tasks.
//!
//! The task's own lifecycle — the running slot, the watcher, the bounded shutdown — lives next
//! door in [`super::service_lifecycle`].
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{oneshot, watch};

use crate::core::config::AppConfig;
use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::events::{EventSink, SERVICE_STATUS};
use crate::core::state::RuntimeCtx;
use crate::core::text::msg;
use crate::dns::server;
use crate::dns::service_lifecycle::{bind_error, Running};
use crate::services::runtime::{ServiceState, ServiceStatus};

pub const DNS_ID: &str = "dns";
pub const DNS_KIND: &str = "dns";
pub const DNS_NAME: &str = "Yerleşik DNS";

/// The name the health check asks the freshly bound server for. It lives under a configured
/// TLD, so only a server that is really answering for StackPort's domains passes.
const HEALTH_LABEL: &str = "stackport-health";
const FALLBACK_TLD: &str = "test";

/// `services.dns.autostart`, defaulting to **on** when the key is absent: resolving `.test`
/// names is what the whole local setup rests on, and an idle DNS server costs nothing.
pub fn autostart_enabled(config: &AppConfig) -> bool {
    config
        .services
        .get(DNS_ID)
        .map(|s| s.autostart)
        .unwrap_or(true)
}

fn endpoint_for(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

pub(super) fn now() -> String {
    chrono::Local::now().to_rfc3339()
}

pub struct DnsService {
    ctx: Arc<RuntimeCtx>,
    sink: Arc<dyn EventSink>,
    /// Serializes start/stop/restart, exactly like `Supervisor::ops`.
    ops: tokio::sync::Mutex<()>,
    /// Never held across an `.await`; every mutation is a few field writes. `pub(super)`
    /// because [`super::service_lifecycle`] is the other half of this same type and writes the
    /// status while holding the running slot.
    pub(super) status: Mutex<ServiceStatus>,
    pub(super) running: Mutex<Option<Running>>,
    /// Bumped by every start, so a watcher whose server is long gone cannot touch the slot of
    /// the one running now — the same trick the supervisor plays with its slot generations.
    generation: AtomicU64,
}

impl DnsService {
    pub fn new(ctx: Arc<RuntimeCtx>, sink: Arc<dyn EventSink>) -> Arc<Self> {
        let config = ctx.config.get();
        Arc::new(Self {
            status: Mutex::new(ServiceStatus {
                id: DNS_ID.to_string(),
                name: DNS_NAME.to_string(),
                kind: DNS_KIND.to_string(),
                version: None,
                pending_version: None,
                state: ServiceState::Stopped,
                pid: None,
                started_at: None,
                message: None,
                error: None,
                autostart: autostart_enabled(&config),
                endpoint: Some(endpoint_for(config.ports.dns)),
                restarts: 0,
                supports_reload: false,
            }),
            ctx,
            sink,
            ops: tokio::sync::Mutex::new(()),
            running: Mutex::new(None),
            generation: AtomicU64::new(0),
        })
    }

    /// The status as it stands; see [`Self::set`] on why a poisoned lock is recovered.
    pub fn status(&self) -> ServiceStatus {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn is_running(&self) -> bool {
        matches!(
            self.status().state,
            ServiceState::Starting | ServiceState::Running | ServiceState::Stopping
        )
    }

    /// Re-reads what the configuration decides — autostart and the port in the endpoint —
    /// without touching the running server. The counterpart of `Supervisor::refresh`, which
    /// announces nothing either: the caller returns the fresh status to whoever asked.
    pub fn refresh(&self) -> ServiceStatus {
        let config = self.ctx.config.get();
        self.set(false, |status| {
            status.autostart = autostart_enabled(&config);
            status.endpoint = Some(endpoint_for(config.ports.dns));
        })
    }

    /// Applies `f` to the status and returns the new copy. With `announce`, the full DTO goes
    /// out as `service:status` — byte for byte the payload the supervisor emits, so the
    /// frontend store upserts the DNS card without knowing it is special.
    ///
    /// A poisoned lock still holds a perfectly good `ServiceStatus` (the closures here only
    /// write fields), so it is recovered rather than turned into a lost service card.
    fn set(&self, announce: bool, f: impl FnOnce(&mut ServiceStatus)) -> ServiceStatus {
        let status = {
            let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard);
            guard.clone()
        };
        if announce {
            self.announce(&status);
        }
        status
    }

    pub(super) fn announce(&self, status: &ServiceStatus) {
        self.sink.emit(
            SERVICE_STATUS,
            serde_json::to_value(status).unwrap_or_default(),
        );
    }

    /// Records `err` as the reason the server is not running, announces it and hands the error
    /// back to the caller.
    pub(super) fn fail(&self, err: AppError) -> AppError {
        self.set(true, |status| {
            status.state = ServiceState::Failed;
            status.started_at = None;
            status.message = Some(err.message.clone());
            status.error = Some(err.clone());
        });
        err
    }

    pub async fn start(self: &Arc<Self>) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        self.start_locked().await
    }

    async fn start_locked(self: &Arc<Self>) -> AppResult<ServiceStatus> {
        if self.is_running() {
            return Err(AppError::new(
                ErrorKind::AlreadyRunning,
                msg!(
                    "{DNS_NAME} zaten çalışıyor",
                    "The built-in DNS server is already running"
                ),
            ));
        }
        let config = self.ctx.config.get();
        let port = config.ports.dns;
        self.set(true, |status| {
            status.state = ServiceState::Starting;
            status.message = None;
            status.error = None;
            status.autostart = autostart_enabled(&config);
            status.endpoint = Some(endpoint_for(port));
        });

        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let (stop, shutdown) = watch::channel(false);
        let (bind_tx, bind_rx) = oneshot::channel();
        let store = self.ctx.config.clone();
        // The sockets are bound *inside* the task: they must belong to the runtime that polls
        // them, and that is the runtime this task runs on — not whichever one called `start`.
        let task = tauri::async_runtime::spawn(async move {
            let listeners = match server::bind(port).await {
                Ok(listeners) => listeners,
                Err(e) => {
                    let _ = bind_tx.send(Err(e));
                    return;
                }
            };
            if bind_tx.send(Ok(())).is_err() {
                return; // nobody is waiting any more: drop the sockets instead of serving
            }
            // Read per query, so a TLD added in the UI is answered without a restart.
            server::serve(listeners, move || store.get().tlds, shutdown).await;
        });

        match bind_rx.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                // `bind_error` shells out to lsof; keep that off the async runtime.
                let err = match tokio::task::spawn_blocking(move || bind_error(port, e)).await {
                    Ok(err) => err,
                    Err(e) => AppError::internal(msg!(
                        "{DNS_NAME} başlatılamadı",
                        "The built-in DNS server could not start"
                    ))
                    .details(e.to_string()),
                };
                return Err(self.fail(err));
            }
            Err(_) => {
                return Err(self.fail(
                    AppError::internal(msg!(
                        "{DNS_NAME} başlatılamadı",
                        "The built-in DNS server could not start"
                    ))
                    .details("the dns task ended before reporting its bind result"),
                ))
            }
        }

        // In the slot before the health check, so from here on exactly one place ends this
        // task: whoever claims the slot. The watcher turns an end nobody asked for into a
        // Failed card.
        let (finished_tx, finished_rx) = oneshot::channel();
        let abort = task.inner().abort_handle();
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(Running {
            generation,
            stop,
            finished: finished_rx,
            abort,
        });
        self.spawn_watcher(generation, task, finished_tx);

        // Health: the server has to answer its own query. `probe` blocks for up to a second.
        let host = format!(
            "{HEALTH_LABEL}.{}",
            config
                .tlds
                .first()
                .map(String::as_str)
                .unwrap_or(FALLBACK_TLD)
        );
        let answered = tokio::task::spawn_blocking(move || server::probe(port, &host)).await;
        if !matches!(answered, Ok(Some(_))) {
            if let Some(running) = self.claim(Some(generation)) {
                self.shutdown(running).await;
            }
            return Err(self.fail(AppError::new(
                ErrorKind::Timeout,
                msg!(
                    "{DNS_NAME} kendi sorgusuna yanıt vermedi",
                    "The built-in DNS server did not answer its own query"
                ),
            )));
        }
        log::info!("dns: serving {port} (udp+tcp)");
        match self.set_running_if_current(generation) {
            Some(status) => Ok(status),
            // The task ended between the healthy probe and this write, so the watcher owns the
            // slot and the failure. Announcing Running here would leave a card claiming a
            // server that is already gone.
            None => Err(self.watcher_failure().await),
        }
    }

    pub async fn stop(self: &Arc<Self>) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        self.stop_locked().await
    }

    async fn stop_locked(&self) -> AppResult<ServiceStatus> {
        let Some(running) = self.claim(None) else {
            return Err(AppError::new(
                ErrorKind::NotRunning,
                msg!(
                    "{DNS_NAME} çalışmıyor",
                    "The built-in DNS server is not running"
                ),
            ));
        };
        self.set(true, |status| {
            status.state = ServiceState::Stopping;
            status.message = None;
            status.error = None;
        });
        self.shutdown(running).await;
        log::info!("dns: stopped");
        Ok(self.set(true, |status| {
            status.state = ServiceState::Stopped;
            status.started_at = None;
            status.message = None;
            status.error = None;
        }))
    }

    pub async fn restart(self: &Arc<Self>) -> AppResult<ServiceStatus> {
        let _guard = self.ops.lock().await;
        match self.stop_locked().await {
            Ok(_) => {}
            // Restarting something that is not running is just a start.
            Err(e) if e.kind == ErrorKind::NotRunning => {}
            Err(e) => return Err(e),
        }
        self.start_locked().await
    }
}

#[cfg(test)]
#[path = "service_query_tests.rs"]
mod query_tests;
#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
