//! Tests for [`super::server`]: the pure `answer` and the live UDP/TCP listeners.
use super::*;
use crate::dns::testkit::{free_port, released};
use simple_dns::{Packet, TYPE};
// The listeners live in `server_listen.rs` now (they are re-exported by `super`), so the
// socket types they use are imported here rather than inherited through the glob.
use super::tests::{query, tlds};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn udp_and_tcp_answer_on_the_same_port_and_shutdown_frees_it() {
    let port = free_port();
    let listeners = bind(port).await.unwrap();
    let (stop, stopped) = watch::channel(false);
    let server = tokio::spawn(serve(listeners, tlds, stopped));

    // UDP through the blocking probe (the same code the health check uses).
    let addresses = tokio::task::spawn_blocking(move || probe(port, "shop.test"))
        .await
        .unwrap();
    assert_eq!(addresses, Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]));
    let refused = tokio::task::spawn_blocking(move || probe(port, "example.com"))
        .await
        .unwrap();
    assert_eq!(
        refused,
        Some(Vec::new()),
        "a REFUSED reply is still a reply"
    );

    // TCP: 2-byte big-endian length prefix, two messages on one connection.
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    for id in [10u16, 11] {
        let message = query(id, "shop.test", TYPE::A, true);
        stream
            .write_all(&(message.len() as u16).to_be_bytes())
            .await
            .unwrap();
        stream.write_all(&message).await.unwrap();
        let mut len_buf = [0u8; 2];
        stream.read_exact(&mut len_buf).await.unwrap();
        let mut reply = vec![0u8; u16::from_be_bytes(len_buf) as usize];
        stream.read_exact(&mut reply).await.unwrap();
        let parsed = Packet::parse(&reply).unwrap();
        assert_eq!((parsed.id(), parsed.answers.len()), (id, 1));
    }
    drop(stream);

    stop.send(true).unwrap();
    server.await.unwrap();
    released(port).await;
    let rebound = bind(port).await;
    assert!(
        rebound.is_ok(),
        "the port is free right after shutdown: {:?}",
        rebound.err()
    );
}

#[tokio::test]
async fn a_busy_port_is_addr_in_use() {
    let port = free_port();
    let _held = bind(port).await.unwrap();
    let err = bind(port).await.err().unwrap();
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_listening_means_no_probe_answer() {
    let port = free_port();
    let outcome = tokio::task::spawn_blocking(move || probe(port, "shop.test"))
        .await
        .unwrap();
    assert_eq!(outcome, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tld_list_is_read_per_query() {
    let port = free_port();
    let listeners = bind(port).await.unwrap();
    let (stop, stopped) = watch::channel(false);
    let live = Arc::new(std::sync::Mutex::new(vec!["test".to_string()]));
    let source = live.clone();
    let server = tokio::spawn(serve(
        listeners,
        move || source.lock().unwrap().clone(),
        stopped,
    ));
    live.lock().unwrap().push("localdev".to_string());
    let addresses = tokio::task::spawn_blocking(move || probe(port, "shop.localdev"))
        .await
        .unwrap();
    assert_eq!(addresses, Some(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]));
    stop.send(true).unwrap();
    server.await.unwrap();
}

/// The accept loop holds a permit per connection, so a burst can never spawn more tasks than
/// [`MAX_TCP_TASKS`] — the ones over the cap wait in the kernel's backlog and are served as
/// permits come back. Every connection is still answered; only the concurrency is bounded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tcp_listener_serves_at_most_max_tcp_tasks_at_once() {
    let port = free_port();
    let listeners = bind(port).await.unwrap();
    let (stop, stopped) = watch::channel(false);
    let server = tokio::spawn(serve(listeners, tlds, stopped));

    // Each connection sends its length prefix, waits, and only then the message: every one of
    // them is really in flight at the same moment, which is what makes the cap observable.
    let mut clients = Vec::new();
    for id in 0..(MAX_TCP_TASKS + 4) {
        clients.push(tokio::spawn(async move {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .expect("connect");
            let message = query(id as u16, "shop.test", TYPE::A, true);
            stream
                .write_all(&(message.len() as u16).to_be_bytes())
                .await
                .expect("prefix");
            tokio::time::sleep(Duration::from_millis(150)).await;
            stream.write_all(&message).await.expect("body");
            let mut len_buf = [0u8; 2];
            stream.read_exact(&mut len_buf).await.expect("reply length");
            let mut reply = vec![0u8; u16::from_be_bytes(len_buf) as usize];
            stream.read_exact(&mut reply).await.expect("reply");
            Packet::parse(&reply).unwrap().answers.len()
        }));
    }
    for client in clients {
        assert_eq!(client.await.unwrap(), 1, "every connection is answered");
    }

    let peak = tcp_probe::peak(port);
    assert!(
        peak <= MAX_TCP_TASKS,
        "at most {MAX_TCP_TASKS} at once, saw {peak}"
    );
    assert!(peak > 1, "the connections really did overlap, saw {peak}");
    stop.send(true).unwrap();
    server.await.unwrap();
}

/// Cmd-Q: an accepted connection that is saying nothing would otherwise sit in `serve_tcp`'s
/// read for the whole `TCP_TIMEOUT` after the server was told to stop. The peer must see the
/// socket close, and `serve` must not return before it has.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_the_server_closes_accepted_connections_within_two_seconds() {
    let port = free_port();
    let listeners = bind(port).await.unwrap();
    let (stop, stopped) = watch::channel(false);
    let server = tokio::spawn(serve(listeners, tlds, stopped));

    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let message = query(42, "shop.test", TYPE::A, true);
    stream
        .write_all(&(message.len() as u16).to_be_bytes())
        .await
        .unwrap();
    stream.write_all(&message).await.unwrap();
    let mut len_buf = [0u8; 2];
    stream.read_exact(&mut len_buf).await.unwrap();
    let mut reply = vec![0u8; u16::from_be_bytes(len_buf) as usize];
    stream.read_exact(&mut reply).await.unwrap();

    stop.send(true).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .is_ok(),
        "serve has to return within the drain window"
    );
    let mut byte = [0u8; 1];
    let read = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut byte)).await;
    assert!(
        matches!(read, Ok(Ok(0))),
        "the connection must be closed, not left hanging: {read:?}"
    );
}
