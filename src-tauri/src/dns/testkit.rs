//! Test-only helpers shared by the DNS tests.
//!
//! Handing out an ephemeral port (bind `:0`, read the number, drop the socket) is not good
//! enough here: nothing reserves the port between the drop and the rebind, the kernel hands
//! the same ephemeral range to every other process on the machine, and a `TcpListener` probe
//! says nothing about the UDP half that [`crate::dns::server::bind`] takes first. Under a
//! parallel `cargo test` that lost the race often enough to fail the suite (a macOS daemon
//! holding the UDP side of a "free" port). This walks a fixed, non-ephemeral range instead,
//! never repeats a port inside one process, and only returns one that is free for **both**
//! protocols.
//!
//! Nor may the probe bind the port it asks about. macOS cannot create a socket that is
//! close-on-exec from the start, so a child process another test starts at that moment gets a
//! copy and keeps the port busy until it exits. Hence [`free_port`] only talks to a port, and a
//! test that binds one a second time calls [`released`] first.
use std::io::ErrorKind;
use std::net::{Ipv4Addr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// 34000–38999: above the well-known ports, below macOS's ephemeral range (49152+), so the
/// kernel never hands one of these to somebody else on its own.
const FIRST: u16 = 34_000;
const COUNT: u16 = 5_000;
/// StackPort's real DNS port. A test must never bind it — the app may be running.
const PRODUCTION: u16 = 35_353;

/// Seeded from the pid so the lib tests and the integration binaries, which run as separate
/// processes at the same time, start at different offsets instead of colliding on 34000.
static CURSOR: LazyLock<AtomicU16> =
    LazyLock::new(|| AtomicU16::new((std::process::id() % 400) as u16 * 10));

/// A port that is free for UDP **and** TCP on loopback right now. Each call moves the cursor
/// on, so two tests running in parallel in this process never get the same number.
pub(crate) fn free_port() -> u16 {
    for _ in 0..COUNT {
        // `fetch_add` wraps at u16::MAX, which the modulo turns back into the range.
        let port = FIRST + CURSOR.fetch_add(1, Ordering::SeqCst) % COUNT;
        if port == PRODUCTION {
            continue;
        }
        if is_free(port) {
            return port;
        }
    }
    panic!("no free port in {FIRST}..{}", FIRST + COUNT);
}

/// Call before binding `port` again. Panics at once if this process did not let go of it, which
/// is what the tests are about; waits only for a child that inherited the socket (see above).
pub(crate) async fn released(port: u16) {
    assert!(!we_hold(port), "this process still holds port {port}");
    // Longer than any child the tests start, and used up only if one of them is never stopped.
    let deadline = Instant::now() + Duration::from_secs(40);
    while !is_free(port) {
        assert!(
            Instant::now() < deadline,
            "another process keeps port {port}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Whether the system refuses both protocols on `port`, which it does when nobody has it open.
fn is_free(port: u16) -> bool {
    let refused = |e: std::io::Error| e.kind() == ErrorKind::ConnectionRefused;
    let ask_udp = || {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.connect((Ipv4Addr::LOCALHOST, port))?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        socket.send(&[])?;
        socket.recv(&mut [0u8; 1])
    };
    ask_udp().is_err_and(refused)
        && TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err_and(refused)
}

/// Whether a socket of this very process, a listener or an accepted connection, is on `port`.
fn we_hold(port: u16) -> bool {
    std::fs::read_dir("/dev/fd")
        .expect("/dev/fd lists the open files of this process")
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .any(|fd| local_port(fd) == Some(port))
}

/// The local port of an IPv4 socket; `None` for every other kind of file.
fn local_port(fd: std::os::fd::RawFd) -> Option<u16> {
    // SAFETY: all zeroes is a valid sockaddr_in, and getsockname writes no more than `len` bytes
    // into it. On a descriptor that is closed or no socket it fails without touching anything.
    let (status, address) = unsafe {
        let mut address: libc::sockaddr_in = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
        let status = libc::getsockname(fd, (&raw mut address).cast(), &mut len);
        (status, address)
    };
    (status == 0 && i32::from(address.sin_family) == libc::AF_INET)
        .then(|| u16::from_be(address.sin_port))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn hands_out_distinct_bindable_ports_and_never_the_production_one() {
        let ports: Vec<u16> = (0..20).map(|_| free_port()).collect();
        for (i, port) in ports.iter().enumerate() {
            assert_ne!(*port, PRODUCTION);
            assert!((FIRST..FIRST + COUNT).contains(port), "{port} out of range");
            assert!(
                !ports[..i].contains(port),
                "a port must not be handed out twice: {port}"
            );
            // Both protocols really are free — the whole point of the helper.
            assert!(UdpSocket::bind((Ipv4Addr::LOCALHOST, *port)).is_ok());
            assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok());
        }
    }

    fn both(port: u16) -> std::io::Result<(UdpSocket, TcpListener)> {
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, port))?;
        Ok((udp, TcpListener::bind((Ipv4Addr::LOCALHOST, port))?))
    }

    #[test]
    fn a_port_held_for_either_protocol_is_not_free() {
        let port = free_port();
        assert!(is_free(port));
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
        assert!(!is_free(port), "udp alone");
        assert!(we_hold(port), "udp alone");
        let other = free_port();
        let _tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, other)).unwrap();
        assert!(!is_free(other), "tcp alone");
        assert!(we_hold(other), "tcp alone");
        drop(udp);
        assert!(!we_hold(port));
    }

    /// What a parallel run does by accident: a child started at the wrong moment gets a copy of
    /// the sockets and keeps the port busy after this process closed its own.
    #[tokio::test]
    async fn a_child_that_inherited_the_sockets_is_waited_for() {
        let port = free_port();
        let (udp, tcp) = both(port).unwrap();
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("0.3")
            .stdin(std::os::fd::OwnedFd::from(tcp))
            .stdout(std::os::fd::OwnedFd::from(udp))
            .spawn()
            .unwrap();
        assert!(!we_hold(port));
        assert!(both(port).is_err(), "the child holds it");

        released(port).await;

        assert!(both(port).is_ok());
        child.wait().unwrap();
    }

    /// The promise the DNS tests check: waiting for a child must never excuse our own leak.
    #[tokio::test]
    #[should_panic(expected = "still holds port")]
    async fn a_port_this_process_kept_is_reported_at_once() {
        let port = free_port();
        let _kept = both(port).unwrap();
        released(port).await;
    }
}
