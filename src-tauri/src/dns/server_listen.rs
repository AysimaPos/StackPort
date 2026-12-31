//! The UDP and TCP listeners: binding them, serving until the shutdown watch changes, and the
//! bounded TCP half.
//!
//! Split out of [`super::server`] so both files stay under the size limit (CLAUDE.md §4.1) and
//! re-exported by it — `dns::server::{bind, serve, Listeners}` stay the paths `dns::service`
//! and the tests use. The cut is the pure protocol (`answer` and its helpers) versus the
//! sockets that carry it.
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{watch, Semaphore};
use tokio_util::task::TaskTracker;

use super::{answer, answer_tcp};

const TCP_TIMEOUT: Duration = Duration::from_secs(5);
/// Concurrent TCP queries served at once; further connections wait, and everything is dropped
/// on shutdown. macOS resolvers open one connection per truncated answer, so 16 is generous.
pub const MAX_TCP_TASKS: usize = 16;
/// How long the in-flight TCP connections get to end once the server has been told to stop.
/// They are told the same thing and return at once, so this is a bound, not a wait.
///
/// Strictly **under** `dns::service_lifecycle::STOP_TIMEOUT` (2 s), which is what the stop path
/// gives this whole function before it aborts the task: at the same value the abort and the
/// drain's own `log::warn!` would race, and the line saying which connections overstayed — the
/// only trace there is — would be the one that lost.
const TCP_DRAIN: Duration = Duration::from_secs(1);

pub struct Listeners {
    pub udp: UdpSocket,
    pub tcp: TcpListener,
}

/// Loopback only — the server must never be reachable from the network.
pub async fn bind(port: u16) -> std::io::Result<Listeners> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let udp = UdpSocket::bind(addr).await?;
    let tcp = TcpListener::bind(addr).await?;
    Ok(Listeners { udp, tcp })
}

/// Serves until `shutdown` changes (or its sender is gone). `tlds` is called per query, so a
/// TLD added in the UI is answered without restarting the server.
///
/// **TCP is bounded and drains.** One permit per connection means a flood can never spawn more
/// than [`MAX_TCP_TASKS`] tasks — the ones over the cap wait in the kernel's backlog, which is
/// what a resolver expects — and every task is told about the shutdown too, so Cmd-Q leaves no
/// connection alive holding the port.
pub async fn serve<F>(listeners: Listeners, tlds: F, mut shutdown: watch::Receiver<bool>)
where
    F: Fn() -> Vec<String> + Send + Sync + 'static,
{
    let tlds = Arc::new(tlds);
    let mut buf = [0u8; 4096];
    let slots = Arc::new(Semaphore::new(MAX_TCP_TASKS));
    let connections = TaskTracker::new();
    #[cfg(test)]
    let probe_port = listeners.tcp.local_addr().map(|a| a.port()).unwrap_or(0);
    loop {
        // The permit is taken *before* the accept, so a full server stops taking connections
        // off the backlog instead of piling up tasks that all wait on the same semaphore.
        let accept = async {
            let permit = slots.clone().acquire_owned().await;
            (permit, listeners.tcp.accept().await)
        };
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            received = listeners.udp.recv_from(&mut buf) => match received {
                Ok((len, peer)) => {
                    if let Some(reply) = answer(&buf[..len], &tlds()) {
                        if let Err(e) = listeners.udp.send_to(&reply, peer).await {
                            log::debug!("dns: udp reply to {peer} failed: {e}");
                        }
                    }
                }
                Err(e) => {
                    log::debug!("dns: udp receive failed: {e}");
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            },
            (permit, accepted) = accept => {
                // The semaphore is never closed, so this only ever documents the impossible.
                let Ok(permit) = permit else { break };
                match accepted {
                    Ok((stream, peer)) => {
                        let tlds = tlds.clone();
                        let mut stop = shutdown.clone();
                        connections.spawn(async move {
                            // Held for the whole connection: dropping it frees the slot.
                            let _permit = permit;
                            #[cfg(test)]
                            tcp_probe::enter(probe_port);
                            let outcome = tokio::select! {
                                biased;
                                _ = stop.changed() => None,
                                served = tokio::time::timeout(
                                    TCP_TIMEOUT,
                                    serve_tcp(stream, tlds.as_ref()),
                                ) => Some(served),
                            };
                            #[cfg(test)]
                            tcp_probe::leave(probe_port);
                            match outcome {
                                None => log::debug!("dns: tcp connection from {peer} dropped on shutdown"),
                                Some(served) if !matches!(served, Ok(Ok(()))) => {
                                    log::debug!("dns: tcp connection from {peer} closed early")
                                }
                                Some(_) => {}
                            }
                        });
                    }
                    Err(e) => {
                        log::debug!("dns: tcp accept failed: {e}");
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
            },
        }
    }
    // The sockets go first: the port has to be free for the next start even if a connection
    // task overstays, and a client reconnecting during the drain must not find the old
    // listener still there.
    drop(listeners);
    connections.close();
    if tokio::time::timeout(TCP_DRAIN, connections.wait())
        .await
        .is_err()
    {
        log::warn!(
            "dns: {} tcp connection(s) did not end within {TCP_DRAIN:?}",
            connections.len()
        );
    }
}

/// One TCP connection: length-prefixed messages until the client hangs up.
async fn serve_tcp<F>(mut stream: TcpStream, tlds: &F) -> std::io::Result<()>
where
    F: Fn() -> Vec<String>,
{
    loop {
        let mut len_buf = [0u8; 2];
        match stream.read_exact(&mut len_buf).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        }
        let mut message = vec![0u8; u16::from_be_bytes(len_buf) as usize];
        stream.read_exact(&mut message).await?;
        let reply = answer_tcp(&message, &tlds()).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "malformed dns message")
        })?;
        let reply_len = u16::try_from(reply.len()).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "dns reply too large")
        })?;
        stream.write_all(&reply_len.to_be_bytes()).await?;
        stream.write_all(&reply).await?;
        stream.flush().await?;
    }
}

/// Test-only instrumentation for the TCP cap: how many connections a listener was serving at
/// once, and the highest that number ever reached. Keyed by port, because every test binds one
/// of its own ([`crate::dns::testkit::free_port`]) and they run in parallel in one process.
#[cfg(test)]
pub(crate) mod tcp_probe {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};

    /// port → (live, peak)
    static COUNTS: LazyLock<Mutex<HashMap<u16, (usize, usize)>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    pub(crate) fn enter(port: u16) {
        if let Ok(mut counts) = COUNTS.lock() {
            let slot = counts.entry(port).or_insert((0, 0));
            slot.0 += 1;
            slot.1 = slot.1.max(slot.0);
        }
    }

    pub(crate) fn leave(port: u16) {
        if let Ok(mut counts) = COUNTS.lock() {
            if let Some(slot) = counts.get_mut(&port) {
                slot.0 = slot.0.saturating_sub(1);
            }
        }
    }

    pub(crate) fn peak(port: u16) -> usize {
        COUNTS
            .lock()
            .ok()
            .and_then(|counts| counts.get(&port).map(|slot| slot.1))
            .unwrap_or(0)
    }
}
