use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::{msg, Text};
use crate::process::cmd::{CommandRunner, SystemRunner};

/// Loopback probes never leave the machine, so this only has to outlast a local accept queue.
const LOOPBACK_PROBE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortOwner {
    pub pid: u32,
    pub name: String,
}

/// True when both the IPv4 and IPv6 wildcard sockets can be bound (that is what nginx binds).
pub fn tcp_port_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok() && TcpListener::bind(("::", port)).is_ok()
}

/// Where `lsof` lives on macOS; it is never on `PATH` for a bundled app.
const LSOF: &str = "/usr/sbin/lsof";

/// How long `lsof` gets. It answers in milliseconds on a healthy machine; the ceiling is here
/// so a wedged one cannot hang a doctor run.
const LSOF_TIMEOUT: Duration = Duration::from_secs(10);

/// `lsof -nP -iTCP:<port> -sTCP:LISTEN -Fpc` → first pid/command pair, against the real machine.
pub fn port_owner(port: u16) -> Option<PortOwner> {
    port_owner_with(&SystemRunner, port)
}

/// [`port_owner`] through a [`CommandRunner`], so the doctor — which is handed one precisely so
/// its facts describe the machine it was given — no longer reaches the real `/usr/sbin/lsof`
/// past it (item 24).
pub fn port_owner_with(runner: &dyn CommandRunner, port: u16) -> Option<PortOwner> {
    let args = [
        "-nP".to_string(),
        format!("-iTCP:{port}"),
        "-sTCP:LISTEN".to_string(),
        "-Fpc".to_string(),
    ];
    lsof_owner(runner, &args)
}

/// The owner of a socket **bound to** `port` — what holds the DNS port.
///
/// There is no `-sTCP:LISTEN` equivalent for UDP: a bound UDP socket has no connection state to
/// filter on, and `-iUDP:<port>` therefore matches a socket whose *foreign* port is `<port>` just
/// as happily — a client talking to a DNS server on that port. The first record used to win, so a
/// `dig` could be named as the process holding StackPort's own DNS port, and the doctor would then
/// report both "nothing is listening there" and "a foreign process has it". The `n` field (the
/// socket's own address) settles it; a record that does not carry one is not an answer.
pub fn udp_port_owner(port: u16) -> Option<PortOwner> {
    udp_port_owner_with(&SystemRunner, port)
}

/// [`udp_port_owner`] through a [`CommandRunner`] — see [`port_owner_with`].
pub fn udp_port_owner_with(runner: &dyn CommandRunner, port: u16) -> Option<PortOwner> {
    let args = [
        "-nP".to_string(),
        format!("-iUDP:{port}"),
        "-Fpcn".to_string(),
    ];
    let out = runner.run(LSOF, &args, None, LSOF_TIMEOUT).ok()?;
    parse_udp_owner(&out.stdout, port)
}

/// `lsof -F` records: `p<pid>` and `c<command>` for a process, then one `n<address>` per socket.
/// The first socket whose **own** end is `port` names the owner; anything else — a client row,
/// another port, no rows at all because `lsof` could not answer — is `None`, which reads as
/// "cannot tell" rather than as a name.
fn parse_udp_owner(text: &str, port: u16) -> Option<PortOwner> {
    let mut pid: Option<u32> = None;
    let mut name: Option<String> = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            // A new process record; its command follows on its own line.
            pid = p.parse().ok();
            name = None;
        } else if let Some(c) = line.strip_prefix('c') {
            name = Some(c.to_string());
        } else if let Some(address) = line.strip_prefix('n') {
            if local_port_of(address) != Some(port) {
                continue;
            }
            if let (Some(pid), Some(name)) = (pid, name.clone()) {
                return Some(PortOwner { pid, name });
            }
        }
    }
    None
}

/// The port on the socket's **own** end of an lsof address: `*:35353`, `127.0.0.1:35353` and
/// `[::1]:35353` are all 35353, and `10.0.0.2:51234->8.8.8.8:53` is 51234, not 53.
fn local_port_of(address: &str) -> Option<u16> {
    address.split("->").next()?.rsplit(':').next()?.parse().ok()
}

/// Runs `lsof` with `-Fpc` (machine-readable: `p<pid>` then `c<command>` per record) and
/// returns the first complete pair. A missing or failing `lsof` is simply "unknown owner".
fn lsof_owner(runner: &dyn CommandRunner, args: &[String]) -> Option<PortOwner> {
    let out = runner.run(LSOF, args, None, LSOF_TIMEOUT).ok()?;
    let mut pid: Option<u32> = None;
    for line in out.stdout.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.parse().ok();
        } else if let Some(c) = line.strip_prefix('c') {
            if let Some(pid) = pid {
                return Some(PortOwner {
                    pid,
                    name: c.to_string(),
                });
            }
        }
    }
    None
}

/// True when something already answers on `127.0.0.1:<port>`.
///
/// The bind probe alone is not enough: `TcpListener::bind` sets `SO_REUSEADDR`, and macOS
/// then allows the wildcard address to be bound next to a loopback-only listener — so a
/// second nginx holding `127.0.0.1:80` would look like a free port right up until the spawn
/// fails with `EADDRINUSE`. A successful connect settles it.
fn loopback_port_busy(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, LOOPBACK_PROBE).is_ok()
}

pub fn ensure_port_free(port: u16, what: &str) -> AppResult<()> {
    if tcp_port_free(port) && !loopback_port_busy(port) {
        return Ok(());
    }
    let owner = port_owner(port);
    let who = owner
        .as_ref()
        .map(|o| Text::from(format!("{} (pid {})", o.name, o.pid)))
        .unwrap_or_else(|| msg!("bilinmeyen bir süreç", "an unknown process"));
    Err(AppError::new(
        ErrorKind::PortInUse,
        msg!(
            "{what} için {port} portu kullanımda: {who}",
            "Port {port} for {what} is in use: {who}"
        ),
    )
    .hint(msg!(
        "Portu kullanan servisi durdur ya da Ayarlar'dan farklı bir port seç",
        "Stop the service that uses the port or pick another port in Settings"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_bound_port_and_names_its_owner() {
        let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(!tcp_port_free(port));
        let owner = port_owner(port).expect("lsof should find the listener");
        assert_eq!(owner.pid, std::process::id());
        let err = ensure_port_free(port, "nginx").unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::PortInUse);
        assert!(err.message.contains(&port.to_string()));
        drop(listener);
        // Intentionally not re-asserting `tcp_port_free(port)` after dropping the listener:
        // this port is ephemeral, and another test running concurrently in the same test binary
        // can rebind it the instant it is freed, making a "port is free again" check racy and
        // occasionally flaky. The port-in-use behaviour this test cares about (`!tcp_port_free`,
        // `port_owner`, `ensure_port_free`) is already fully asserted above while the listener
        // is still bound.
    }

    /// `-iUDP:<port>` lists a client socket *talking to* that port next to the one bound to it,
    /// and the first record used to win — so the doctor could name a `dig` as the process holding
    /// StackPort's DNS port, and then report both "nothing is listening there" and "a foreign
    /// process has it". Only a record whose own end is that port is an owner.
    #[test]
    fn udp_port_owner_ignores_a_client_socket_row_and_names_only_a_bound_one() {
        let text = "p600\ncdig\nf3\nn10.0.0.2:51234->127.0.0.1:35353\n\
                    p700\ncstackport\nf7\nn127.0.0.1:35353\n";

        let owner = parse_udp_owner(text, 35353).expect("the bound socket is named");

        assert_eq!(owner.pid, 700);
        assert_eq!(owner.name, "stackport");
        // The wildcard and IPv6 spellings of the same bound socket.
        assert_eq!(
            parse_udp_owner("p42\ncnamed\nn*:35353\n", 35353)
                .unwrap()
                .pid,
            42
        );
        assert_eq!(
            parse_udp_owner("p43\ncnamed\nn[::1]:35353\n", 35353)
                .unwrap()
                .pid,
            43
        );
    }

    /// Nothing to go on is not "nobody". `lsof` can be missing, refused or cut short, and naming a
    /// pid anyway is how the doctor ends up asserting two contradictory things about one port.
    #[test]
    fn an_lsof_that_cannot_answer_yields_none_not_a_false_owner() {
        assert!(parse_udp_owner("", 35353).is_none());
        assert!(parse_udp_owner("lsof: WARNING: can't stat()\n", 35353).is_none());
        assert!(
            parse_udp_owner("p600\ncdig\nn10.0.0.2:51234->127.0.0.1:35353\n", 35353).is_none(),
            "a client talking to the port is not its owner"
        );
        assert!(
            parse_udp_owner("p600\ncdig\nn127.0.0.1:5353\n", 35353).is_none(),
            "another port on the same host is not this one"
        );
        assert!(
            parse_udp_owner("p600\nn127.0.0.1:35353\n", 35353).is_none(),
            "a record with no command name is half an answer, not an owner"
        );
    }

    /// The DNS server's port is a UDP socket, which `lsof -iTCP` never sees: a busy DNS port
    /// has to be explained by the UDP lookup or it is reported as "bilinmeyen".
    #[test]
    fn names_the_owner_of_a_bound_udp_socket() {
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let owner = udp_port_owner(port).expect("lsof should find the udp socket");
        assert_eq!(owner.pid, std::process::id());
        assert!(!owner.name.is_empty());
        drop(socket);
    }

    /// The case that actually bites: another nginx already listening on `127.0.0.1:80`.
    /// `TcpListener::bind` sets `SO_REUSEADDR`, and macOS then happily lets the wildcard
    /// address be bound alongside a loopback-only listener — so a bind probe alone calls the
    /// port free and nginx is started into an `EADDRINUSE` it only discovers at spawn time.
    #[test]
    fn a_loopback_only_listener_makes_the_port_busy() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let err = ensure_port_free(port, "Nginx").unwrap_err();
        assert_eq!(err.kind, crate::core::errors::ErrorKind::PortInUse);
        assert!(err.message.contains(&port.to_string()), "{}", err.message);
        drop(listener);
    }
}
