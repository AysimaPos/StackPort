use super::*;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn downloads_reports_progress_and_hashes() {
    let mut server = mockito::Server::new_async().await;
    let body = vec![7u8; 100_000];
    let _m = server
        .mock("GET", "/f.bin")
        .with_body(body.clone())
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("dl/f.bin");
    let mut seen = 0u64;
    let sha = download_file(
        &http_client().unwrap(),
        &format!("{}/f.bin", server.url()),
        &dest,
        &CancellationToken::new(),
        |p| {
            seen = p.downloaded;
            assert_eq!(p.total, Some(100_000));
        },
    )
    .await
    .unwrap();
    assert_eq!(seen, 100_000);
    assert_eq!(std::fs::read(&dest).unwrap(), body);
    assert_eq!(sha, super::super::verify::sha256_file(&dest).unwrap());
    assert!(!tmp.path().join("dl/f.bin.part").exists());
}

#[tokio::test]
async fn http_error_is_download_failed() {
    let mut server = mockito::Server::new_async().await;
    let _m = server
        .mock("GET", "/missing")
        .with_status(404)
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let err = download_file(
        &http_client().unwrap(),
        &format!("{}/missing", server.url()),
        &tmp.path().join("x"),
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::DownloadFailed);
    assert!(err.message.contains("404"));
}

#[tokio::test]
async fn cancelled_download_removes_partial_file() {
    let mut server = mockito::Server::new_async().await;
    let _m = server
        .mock("GET", "/big")
        .with_body(vec![1u8; 5_000_000])
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("big.bin");
    let cancel = CancellationToken::new();
    cancel.cancel();
    let err = download_file(
        &http_client().unwrap(),
        &format!("{}/big", server.url()),
        &dest,
        &cancel,
        |_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::Cancelled);
    assert!(!dest.exists());
    assert!(!tmp.path().join("big.bin.part").exists());
}

#[tokio::test]
async fn the_part_file_never_survives_a_failure() {
    let mut server = mockito::Server::new_async().await;
    let _m = server
        .mock("GET", "/missing")
        .with_status(404)
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("pkg.tar.gz");

    download_file(
        &http_client().unwrap(),
        &format!("{}/missing", server.url()),
        &dest,
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap_err();

    assert!(!dest.exists());
    assert!(!tmp.path().join("pkg.tar.gz.part").exists());
}

#[tokio::test]
async fn a_zero_byte_cached_file_is_discarded_before_the_download_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("pkg.tar.gz");

    // A failed download must not leave the empty stub behind as a "cache entry".
    let mut server = mockito::Server::new_async().await;
    let _m = server
        .mock("GET", "/missing")
        .with_status(404)
        .create_async()
        .await;
    std::fs::write(&dest, b"").unwrap();
    download_file(
        &http_client().unwrap(),
        &format!("{}/missing", server.url()),
        &dest,
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(
        !dest.exists(),
        "a 0-byte file is never a valid archive and must not survive"
    );

    // …and a fresh download over one still ends with the real body.
    let body = vec![3u8; 512];
    let _m2 = server
        .mock("GET", "/f.bin")
        .with_body(body.clone())
        .create_async()
        .await;
    std::fs::write(&dest, b"").unwrap();
    download_file(
        &http_client().unwrap(),
        &format!("{}/f.bin", server.url()),
        &dest,
        &CancellationToken::new(),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), body);
}
