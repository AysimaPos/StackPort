use super::*;
use crate::core::events::RecordingSink;
use crate::core::jobs::{JobManager, JobStatus};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn a_retry_restarts_the_percent_instead_of_running_backwards() {
    let mut tracker = PercentTracker::default();
    let at = |downloaded, attempt| Progress {
        downloaded,
        total: Some(100),
        attempt,
    };
    assert_eq!(tracker.step(&at(50, 1), 100), Some((50, false)));
    assert_eq!(
        tracker.step(&at(1, 2), 100),
        Some((1, true)),
        "a new attempt reports from its own start and says it restarted"
    );
    assert_eq!(tracker.step(&at(1, 2), 100), None);
    assert_eq!(tracker.step(&at(60, 2), 100), Some((60, false)));
}

fn ctx(root: &std::path::Path) -> InstallCtx {
    let paths = crate::core::paths::Paths::new(root);
    paths.ensure_layout().unwrap();
    InstallCtx {
        config: Arc::new(crate::core::config::ConfigStore::load_or_default(&paths).unwrap()),
        manifest: Arc::new(crate::installer::manifest::Manifest::bundled().unwrap()),
        http: crate::installer::download::http_client().unwrap(),
        paths,
    }
}

#[tokio::test]
async fn runs_download_extract_and_dirs_steps() {
    let mut server = mockito::Server::new_async().await;
    let tmp = tempfile::tempdir().unwrap();
    let archive_src = tmp.path().join("src.tar.gz");
    {
        let file = std::fs::File::create(&archive_src).unwrap();
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut b = tar::Builder::new(enc);
        let mut h = tar::Header::new_gnu();
        h.set_size(3);
        h.set_mode(0o755);
        h.set_cksum();
        b.append_data(&mut h, "php", &b"bin"[..]).unwrap();
        b.into_inner().unwrap().finish().unwrap();
    }
    let bytes = std::fs::read(&archive_src).unwrap();
    let sha = crate::installer::verify::sha256_file(&archive_src).unwrap();
    let _m = server
        .mock("GET", "/php.tar.gz")
        .with_body(bytes)
        .create_async()
        .await;
    let ctx = ctx(&tmp.path().join("root"));
    let cache = ctx.paths.cache_downloads().join("php.tar.gz");
    let dest = ctx.paths.service_dir("php", "9.9.9").join("bin");
    let steps = vec![
        InstallStep::CreateDirs {
            dirs: vec![dest.clone()],
        },
        InstallStep::Download {
            label: "PHP".into(),
            url: format!("{}/php.tar.gz", server.url()),
            sha256: sha,
            dest: cache.clone(),
        },
        InstallStep::ExtractTarGz {
            archive: cache.clone(),
            dest: dest.clone(),
            strip_components: 0,
        },
        InstallStep::StripQuarantine { path: dest.clone() },
    ];
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let steps2 = steps.clone();
    let ctx2 = ctx.clone();
    let id = jobs.spawn("install", "t", move |job| async move {
        run_install_steps(&steps2, &ctx2, &job).await
    });
    let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);
    assert!(dest.join("php").is_file());
    assert!(info.log.iter().any(|l| l.contains("İndiriliyor")));
    // second run uses the cache
    let id2 = jobs.spawn("install", "t2", move |job| async move {
        run_install_steps(&steps, &ctx, &job).await
    });
    let info2 = jobs.wait(&id2, Duration::from_secs(10)).await.unwrap();
    assert!(info2.log.iter().any(|l| l.contains("Önbellek")));
}

/// The 100 000-byte case from the review, byte by byte: even with a progress callback per
/// byte the job sees each whole percent exactly once — 101 updates, not 100 000.
#[test]
fn percent_step_reports_each_whole_percent_once() {
    let mut last = u8::MAX;
    let reported: Vec<u8> = (1..=100_000u64)
        .filter_map(|downloaded| percent_step(downloaded, 100_000, &mut last))
        .collect();
    assert_eq!(reported.len(), 101);
    assert!(reported.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(reported.last(), Some(&100));
}

/// Progress is reported per whole percent, not per network chunk: a download can only
/// produce 0..=100 progress updates however many chunks the socket delivers.
#[tokio::test]
async fn download_progress_is_emitted_once_per_percent() {
    let mut server = mockito::Server::new_async().await;
    let body = vec![9u8; 100_000];
    let sha = {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(&body))
    };
    let _m = server
        .mock("GET", "/big.bin")
        .with_body(body)
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx(tmp.path());
    let steps = vec![InstallStep::Download {
        label: "Paket".into(),
        url: format!("{}/big.bin", server.url()),
        sha256: sha,
        dest: ctx.paths.cache_downloads().join("big.bin"),
    }];
    let sink = Arc::new(RecordingSink::default());
    let jobs = JobManager::new(sink.clone());
    let id = jobs.spawn("install", "t", move |job| async move {
        run_install_steps(&steps, &ctx, &job).await
    });
    let info = jobs.wait(&id, Duration::from_secs(30)).await.unwrap();
    assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);

    let messages: Vec<String> = sink
        .events
        .lock()
        .unwrap()
        .iter()
        // log lines carry the last progress message along; only real progress
        // updates have no `line`
        .filter(|(name, payload)| {
            name == crate::core::events::JOB_UPDATE
                && !payload["progress"].is_null()
                && payload["line"].is_null()
        })
        .filter_map(|(_, payload)| payload["message"].as_str().map(str::to_string))
        .filter(|m| m.contains("indiriliyor"))
        .collect();
    assert!(!messages.is_empty(), "no download progress was reported");
    assert!(
        messages.len() <= 101,
        "{} progress events for one download",
        messages.len()
    );
    let mut unique = messages.clone();
    unique.dedup();
    assert_eq!(unique, messages, "the same percent was reported twice");
}

#[tokio::test]
async fn run_commands_step_streams_and_fails_on_error() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx(&tmp.path().join("root"));
    let ok = InstallStep::RunCommands {
        phases: vec![CommandPhase {
            label: "merhaba".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "echo hi".into()],
            cwd: tmp.path().to_path_buf(),
            env: vec![],
        }],
    };
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let (c1, s1) = (ctx.clone(), vec![ok]);
    let id = jobs.spawn("install", "t", move |job| async move {
        run_install_steps(&s1, &c1, &job).await
    });
    let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert_eq!(info.status, JobStatus::Succeeded, "{:?}", info.error);
    assert!(info.log.iter().any(|l| l.contains("hi")));

    let bad = InstallStep::RunCommands {
        phases: vec![CommandPhase {
            label: "patla".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "exit 2".into()],
            cwd: tmp.path().to_path_buf(),
            env: vec![],
        }],
    };
    let id = jobs.spawn("install", "t2", move |job| async move {
        run_install_steps(&[bad], &ctx, &job).await
    });
    let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert_eq!(info.status, JobStatus::Failed);
}

#[tokio::test]
async fn checksum_mismatch_fails_and_removes_file() {
    let mut server = mockito::Server::new_async().await;
    let _m = server
        .mock("GET", "/x")
        .with_body(b"data")
        .create_async()
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let ctx = ctx(tmp.path());
    let dest = ctx.paths.cache_downloads().join("x");
    let steps = vec![InstallStep::Download {
        label: "x".into(),
        url: format!("{}/x", server.url()),
        sha256: "0".repeat(64),
        dest: dest.clone(),
    }];
    let jobs = JobManager::new(Arc::new(RecordingSink::default()));
    let id = jobs.spawn("install", "t", move |job| async move {
        run_install_steps(&steps, &ctx, &job).await
    });
    let info = jobs.wait(&id, Duration::from_secs(10)).await.unwrap();
    assert_eq!(info.status, JobStatus::Failed);
    assert_eq!(
        info.error.unwrap().kind,
        crate::core::errors::ErrorKind::ChecksumMismatch
    );
    assert!(!dest.exists());
}
