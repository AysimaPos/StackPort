use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// A throwaway HTTP/1.1 server on a loopback port. The first `drop_first` connections are
/// accepted and closed without an answer — exactly what a dropped connection looks like to
/// reqwest, i.e. the retryable "İndirme başlatılamadı" arm — and every connection after that
/// is served `body`. Returns the base URL and the counter of accepted connections.
///
/// A raw listener rather than `mockito`: the point of these tests is what the *transport* does,
/// and a mock server that always answers cannot drop a connection deterministically.
async fn flaky_server(drop_first: usize, body: Vec<u8>) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let nth = counter.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            if nth < drop_first {
                continue;
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&body).await;
            let _ = socket.shutdown().await;
        }
    });
    (format!("http://{addr}"), hits)
}

#[tokio::test]
async fn a_connect_failure_is_retried_and_the_third_attempt_wins() {
    let body = vec![9u8; 4096];
    let (base, hits) = flaky_server(2, body.clone()).await;
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dl/f.bin");

    let sha = download_file(
        &http_client().unwrap(),
        &format!("{base}/f.bin"),
        &dest,
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(sha, super::super::verify::sha256_file(&dest).unwrap());
    assert_eq!(hits.load(Ordering::SeqCst), 3, "three attempts were made");
}

#[tokio::test]
async fn a_connect_failure_is_retried_three_times_and_then_fails_with_the_attempt_count() {
    let (base, hits) = flaky_server(usize::MAX, Vec::new()).await;
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("f.bin");

    let err = download_file(
        &http_client().unwrap(),
        &format!("{base}/f.bin"),
        &dest,
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::DownloadFailed);
    assert_eq!(hits.load(Ordering::SeqCst), DOWNLOAD_ATTEMPTS as usize);
    let details = err.details.unwrap_or_default();
    assert!(
        details.ends_with(" (3 attempts)"),
        "the attempt count belongs in details: {details}"
    );
    assert_eq!(
        err.hint.as_deref(),
        Some("Bağlantını kontrol edip tekrar dene.")
    );
}

#[tokio::test]
async fn a_non_success_status_is_not_retried() {
    let mut server = mockito::Server::new_async().await;
    let mock = server
        .mock("GET", "/missing")
        .with_status(404)
        .expect(1)
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();

    let err = download_file(
        &http_client().unwrap(),
        &format!("{}/missing", server.url()),
        &tmp.path().join("x.bin"),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap_err();

    assert!(err.message.contains("404"), "{}", err.message);
    assert_eq!(err.hint, None, "a 404 is not a connection problem");
    mock.assert_async().await;
}

#[tokio::test]
async fn a_cancel_during_the_backoff_pause_returns_cancelled_immediately() {
    let (base, _hits) = flaky_server(usize::MAX, Vec::new()).await;
    let tmp = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let canceller = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        canceller.cancel();
    });

    let started = std::time::Instant::now();
    let err = download_file(
        &http_client().unwrap(),
        &format!("{base}/f.bin"),
        &tmp.path().join("f.bin"),
        &cancel,
        |_| {},
    )
    .await
    .unwrap_err();
    let elapsed = started.elapsed();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::Cancelled);
    assert!(
        elapsed < std::time::Duration::from_millis(900),
        "the cancel must race the backoff sleep, took {elapsed:?}"
    );
}

#[test]
fn backoff_for_is_1s_then_3s() {
    assert_eq!(backoff_for(1), std::time::Duration::from_secs(1));
    assert_eq!(backoff_for(2), std::time::Duration::from_secs(3));
    assert_eq!(backoff_for(3), std::time::Duration::from_secs(3));
}

#[tokio::test]
async fn every_progress_report_names_the_attempt_it_belongs_to() {
    // Attempts 1 and 2 are dropped before a byte of body, so every report here comes from the
    // third — and says so, which is what lets the caller restart its percentage with it instead
    // of running the bar backwards.
    let (base, _hits) = flaky_server(2, vec![4u8; 4096]).await;
    let tmp = tempfile::tempdir().unwrap();
    let mut attempts = Vec::new();

    download_file(
        &http_client().unwrap(),
        &format!("{base}/f.bin"),
        &tmp.path().join("f.bin"),
        &CancellationToken::new(),
        |p| attempts.push(p.attempt),
    )
    .await
    .unwrap();

    assert!(!attempts.is_empty());
    assert!(
        attempts.iter().all(|a| *a == 3),
        "the third attempt is the one that streamed: {attempts:?}"
    );
}
