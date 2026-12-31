//! The DNS server task's lifecycle: the slot that holds the live server, who owns a transition,
//! the watcher that turns an end nobody asked for into a `Failed` card, the bounded shutdown,
//! and what the user is told when the port cannot be taken.
//!
//! Split out of [`super::service`] so that module stays about the status and the start/stop API.
//! These are `impl DnsService` blocks too — the two halves are one type, sharing the same
//! fields; nothing here is reachable from outside `dns`.
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{oneshot, watch};

use super::service::{now, DnsService, DNS_NAME};
use crate::core::errors::{AppError, ErrorKind};
use crate::core::text::msg;
use crate::process::ports::{port_owner, udp_port_owner};
use crate::services::runtime::{ServiceState, ServiceStatus};

/// A stop only has to let `serve` notice the watch flag and drop its sockets; anything longer
/// than this is a task that is not coming back, and the port matters more than the task does.
pub(super) const STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// How long an aborted task gets to actually end. `abort()` only *requests* cancellation, and
/// the sockets are released when the task is dropped — settling before that would let the next
/// start walk into its own still-bound port.
pub(super) const ABORT_WAIT: Duration = Duration::from_secs(1);
/// How long a start that lost its slot waits for the watcher's own `Failed` status. The watcher
/// writes it right after claiming the slot, so this is a handful of scheduler ticks in practice
/// — the bound only exists so a start can never wait forever on another task.
const WATCHER_SETTLE: Duration = Duration::from_millis(500);
const WATCHER_POLL: Duration = Duration::from_millis(10);

/// The live server. Dropping this stops it all by itself — `serve` leaves its loop as soon as
/// the watch sender is gone — so a `DnsService` that is dropped (a root switch, app teardown)
/// never leaks a bound port.
///
/// The task itself belongs to the watcher (see [`DnsService::spawn_watcher`]); what stays here
/// is everything needed to end it and to know when it has really ended.
pub(super) struct Running {
    /// Which start this belongs to. A watcher may only act on the slot it was spawned for.
    pub(super) generation: u64,
    pub(super) stop: watch::Sender<bool>,
    /// Resolves once the watcher has joined the task — the moment the sockets are gone.
    pub(super) finished: oneshot::Receiver<()>,
    /// Cancels a task that will not stop on its own.
    pub(super) abort: tokio::task::AbortHandle,
}

impl DnsService {
    /// Takes the running server out of its slot — with `generation`, only while it is still
    /// the one that start started. Whoever takes it owns the transition that follows, and that
    /// is what keeps `stop`, a failed health check and the watcher from stepping on each other:
    /// a requested stop is never reported as a crash, and a crash is never overwritten by a
    /// stop nobody asked for.
    pub(super) fn claim(&self, generation: Option<u64>) -> Option<Running> {
        let mut slot = self.running.lock().unwrap_or_else(|e| e.into_inner());
        match slot.as_ref() {
            Some(running) if generation.is_none_or(|g| g == running.generation) => slot.take(),
            _ => None,
        }
    }

    /// Watches the server task. An end nobody asked for — `serve` returning on its own, or the
    /// task panicking — becomes a `Failed` card, the way the supervisor's monitor classifies a
    /// daemon that dies by itself. A `Weak` handle, so the watcher never keeps a service the
    /// app has dropped alive.
    pub(super) fn spawn_watcher(
        self: &Arc<Self>,
        generation: u64,
        task: tauri::async_runtime::JoinHandle<()>,
        finished: oneshot::Sender<()>,
    ) {
        let service = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            let outcome = task.await;
            if let Some(service) = service.upgrade() {
                service.server_exited(generation, outcome);
            }
            // After the status, so a stop that is waiting here never observes a stale card.
            let _ = finished.send(());
        });
    }

    /// The server task has really ended. Claiming the slot decides whether anybody asked for
    /// that: if the claim fails, `stop` (or a newer start) already owns the transition.
    fn server_exited(&self, generation: u64, outcome: Result<(), tauri::Error>) {
        if self.claim(Some(generation)).is_none() {
            return;
        }
        log::error!("dns: the server task ended on its own: {outcome:?}");
        self.fail(Self::ended_on_its_own().details(format!("{outcome:?}")));
    }

    /// The one wording for "the server task is gone and nobody asked for it": the watcher
    /// records it, and a start that lost its slot to the watcher hands the same thing back.
    pub(super) fn ended_on_its_own() -> AppError {
        AppError::new(
            ErrorKind::ProcessFailed,
            msg!(
                "{DNS_NAME} beklenmedik şekilde durdu",
                "The built-in DNS server stopped unexpectedly"
            ),
        )
        .hint(msg!(
            "Yerleşik DNS'i yeniden başlat",
            "Restart the built-in DNS server"
        ))
    }

    /// The final `Running` write of a start, allowed only while `generation` still holds the
    /// running slot. `None` means the watcher claimed it first — see `start_locked`.
    ///
    /// The slot lock is held across the status write **and** the `Running` event: a watcher
    /// racing this blocks in `claim` until both have happened, so the card and the event stream
    /// can both go Running → Failed but never the other way round. (The services store upserts
    /// `service:status` events blindly, so an event emitted after the lock was released could
    /// arrive behind the watcher's `Failed` and leave the card claiming a server that is gone.)
    /// `announce` is a synchronous sink call that never touches the running slot, so holding it
    /// across the emit cannot deadlock.
    pub(super) fn set_running_if_current(&self, generation: u64) -> Option<ServiceStatus> {
        let slot = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(slot.as_ref(), Some(running) if running.generation == generation) {
            return None;
        }
        let status = {
            let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
            guard.state = ServiceState::Running;
            guard.started_at = Some(now());
            guard.message = None;
            guard.error = None;
            guard.clone()
        };
        self.announce(&status);
        drop(slot);
        Some(status)
    }

    /// The failure a start hands back when the watcher took its slot. The watcher claims the
    /// slot first and writes the status a moment later, so this gives it a bounded chance to
    /// land before falling back to the same wording it would have used.
    pub(super) async fn watcher_failure(&self) -> AppError {
        let until = tokio::time::Instant::now() + WATCHER_SETTLE;
        loop {
            let status = self.status();
            if status.state == ServiceState::Failed {
                if let Some(err) = status.error {
                    return err;
                }
            }
            if tokio::time::Instant::now() >= until {
                log::error!("dns: the server task ended before the start could settle");
                return Self::ended_on_its_own();
            }
            tokio::time::sleep(WATCHER_POLL).await;
        }
    }

    /// Tells the server to let its sockets go and waits for the task to end. Bounded: neither
    /// the UI nor the quit path may hang on a task that refuses to finish — and if one does,
    /// aborting it is what actually frees the port for the next start.
    pub(super) async fn shutdown(&self, running: Running) {
        let Running {
            stop,
            mut finished,
            abort,
            ..
        } = running;
        let _ = stop.send(true);
        match tokio::time::timeout(STOP_TIMEOUT, &mut finished).await {
            Ok(Ok(())) => return,
            Ok(Err(_)) => {
                log::warn!("dns: the watcher vanished before reporting the server task's end");
                return;
            }
            Err(_) => {
                log::warn!("dns: the server task did not finish within {STOP_TIMEOUT:?}; aborting")
            }
        }
        abort.abort();
        // `abort()` only requests cancellation. The sockets are released when the task is
        // dropped, so settle only once that has really happened.
        if tokio::time::timeout(ABORT_WAIT, &mut finished)
            .await
            .is_err()
        {
            log::error!("dns: the server task outlived its abort; the DNS port may stay bound");
        }
    }
}

/// What the user is told when the server cannot take the port.
pub(super) fn bind_error(port: u16, err: std::io::Error) -> AppError {
    if err.kind() != std::io::ErrorKind::AddrInUse {
        return AppError::io(
            msg!(
                "{DNS_NAME} {port} portunu dinleyemedi",
                "The built-in DNS server could not listen on port {port}"
            ),
            err,
        );
    }
    // The DNS port is bound for UDP and TCP; the UDP lookup is the one that finds a rival
    // resolver (dnsmasq, another StackPort), the TCP one covers whatever holds only that half.
    let hint = match udp_port_owner(port).or_else(|| port_owner(port)) {
        Some(owner) => msg!(
            "{} (pid {}) bu portu kullanıyor; onu durdur ya da Ayarlar'dan farklı bir DNS portu \
             seç",
            "{} (pid {}) is using this port; stop it or pick another DNS port in Settings",
            owner.name,
            owner.pid
        ),
        None => msg!(
            "Portu kullanan süreci durdur ya da Ayarlar'dan farklı bir DNS portu seç",
            "Stop the process that uses the port or pick another DNS port in Settings"
        ),
    };
    AppError::new(
        ErrorKind::PortInUse,
        msg!(
            "DNS için {port} portu kullanımda",
            "Port {port} for DNS is in use"
        ),
    )
    .hint(hint)
    .details(err.to_string())
}
