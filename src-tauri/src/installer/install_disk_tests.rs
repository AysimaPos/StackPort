use super::testkit::fixture;
use super::*;
use crate::installer::disk::{largest_asset_size, preflight_disk, required_free_bytes};
use crate::installer::manifest::VersionManifest;

// ---------------------------------------------------------------------------------------
// Plan 07 Task 2 — the disk guard, the marker-less leftover, the per-package claim and the
// uninstall guard's site read.
// ---------------------------------------------------------------------------------------

#[test]
fn required_free_bytes_is_three_times_the_asset_size() {
    assert_eq!(required_free_bytes(0), 0);
    assert_eq!(required_free_bytes(1_000), 3_000);
    assert_eq!(required_free_bytes(167_977_240), 503_931_720);
}

#[test]
fn an_install_refuses_to_start_when_the_volume_is_short() {
    let (_tmp, paths, _source) = fixture();

    let err =
        preflight_disk(paths.root(), required_free_bytes(500_000_000), 12_000_000).unwrap_err();

    assert_eq!(err.kind, ErrorKind::DiskFull);
    assert!(
        err.message.starts_with("Disk alanı yetersiz"),
        "{}",
        err.message
    );
    assert!(err.message.contains("1.5 GB"), "{}", err.message);
    assert!(err.message.contains("12.0 MB"), "{}", err.message);
    assert_eq!(
        err.hint.as_deref(),
        Some("Kurulum arşivi açılırken paket boyutunun üç katı kadar yer gerekir.")
    );
}

#[test]
fn a_volume_with_room_to_spare_passes_the_preflight() {
    let (_tmp, paths, _source) = fixture();
    assert!(preflight_disk(paths.root(), 3_000, 4_000).is_ok());
    assert!(preflight_disk(paths.root(), 3_000, 3_000).is_ok());
}

#[test]
fn a_manifest_with_no_asset_size_skips_the_disk_check() {
    let vm: VersionManifest = serde_json::from_str(
        r#"{"version":"1.0","assets":{
            "cli":{"url":"https://x/cli.tar.gz","sha256":"aa"},
            "fpm":{"url":"https://x/fpm.tar.gz","sha256":"bb"}}}"#,
    )
    .unwrap();

    assert_eq!(largest_asset_size(&vm), None);
}

#[test]
fn the_disk_check_sizes_the_largest_asset_not_their_sum() {
    let vm: VersionManifest = serde_json::from_str(
        r#"{"version":"1.0","assets":{
            "cli":{"url":"https://x/cli.tar.gz","sha256":"aa","size":30},
            "fpm":{"url":"https://x/fpm.tar.gz","sha256":"bb","size":70},
            "pem":{"url":"https://x/c.pem","sha256":"cc"}}}"#,
    )
    .unwrap();

    assert_eq!(largest_asset_size(&vm), Some(70));
}

#[test]
fn an_unknown_free_space_skips_the_disk_check_instead_of_refusing() {
    let (_tmp, paths, _source) = fixture();
    // `disk_free_bytes` answers 0 when it could not read `df` at all. Unknown room is not zero
    // room, and refusing every MySQL install on a `df` hiccup is worse than letting one fail.
    assert!(preflight_disk(paths.root(), required_free_bytes(500_000_000), 0).is_ok());
}
