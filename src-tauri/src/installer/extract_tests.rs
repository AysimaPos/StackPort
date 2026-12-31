use super::*;
use std::io::Write;

fn make_tar_gz(dest: &std::path::Path, entries: &[(&str, &[u8], u32)]) {
    let file = std::fs::File::create(dest).unwrap();
    let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    let mut builder = tar::Builder::new(enc);
    for (name, data, mode) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        builder.append_data(&mut header, name, *data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
}

#[test]
fn extracts_with_strip_and_keeps_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("a.tar.gz");
    make_tar_gz(
        &archive,
        &[
            ("pkg-1.0/bin/tool", b"#!/bin/sh\n", 0o755),
            ("pkg-1.0/README", b"hi", 0o644),
        ],
    );
    let dest = tmp.path().join("out");
    extract_tar_gz(&archive, &dest, 1).unwrap();
    let tool = dest.join("bin/tool");
    assert!(tool.is_file());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&tool).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(std::fs::read_to_string(dest.join("README")).unwrap(), "hi");
}

#[test]
fn single_file_archive_without_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("php.tar.gz");
    make_tar_gz(&archive, &[("php-fpm", b"bin", 0o755)]);
    let dest = tmp.path().join("sbin");
    extract_tar_gz(&archive, &dest, 0).unwrap();
    assert!(dest.join("php-fpm").is_file());
}

#[test]
fn rejects_path_traversal() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(enc);
        // tar-rs validates `Header::set_path`/`append_data` and rejects `..` components,
        // so the traversal entry is built by writing the raw header name bytes directly.
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..7].copy_from_slice(b"../evil");
        header.set_size(1);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, &b"x"[..]).unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }
    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();
    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert!(!tmp.path().join("evil").exists());
}

#[test]
fn extracts_zip_with_strip() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("a.zip");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.add_directory("pma-5/", opts).unwrap();
        zip.start_file("pma-5/index.php", opts).unwrap();
        zip.write_all(b"<?php").unwrap();
        zip.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    extract_zip(&archive, &dest, 1).unwrap();
    assert_eq!(
        std::fs::read_to_string(dest.join("index.php")).unwrap(),
        "<?php"
    );
}

#[test]
fn safe_relative_rules() {
    assert!(ensure_safe_relative(std::path::Path::new("bin/php")).is_ok());
    assert!(ensure_safe_relative(std::path::Path::new("/abs")).is_err());
    assert!(ensure_safe_relative(std::path::Path::new("a/../../b")).is_err());
}

#[test]
fn a_tar_entry_named_dot_dot_alone_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(enc);
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..2].copy_from_slice(b"..");
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append(&header, &b""[..]).unwrap();
        builder.into_inner().unwrap().finish().unwrap();
    }

    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert!(err.message.contains("güvensiz yol"), "{}", err.message);
}

#[test]
fn a_zip_entry_with_dot_dot_in_its_path_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.zip");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("../escape.txt", opts).unwrap();
        zip.write_all(b"pwned").unwrap();
        zip.finish().unwrap();
    }

    let err = extract_zip(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert!(err.message.contains("güvensiz yol"), "{}", err.message);
    assert!(!tmp.path().join("escape.txt").exists());
}

#[test]
fn a_zip_extracts_a_nested_tree_and_keeps_the_executable_bit() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("a.zip");
    {
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let plain = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
        let exec = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.add_directory("root/", plain).unwrap();
        zip.start_file("root/lib/inner/note.txt", plain).unwrap();
        zip.write_all(b"note").unwrap();
        zip.start_file("root/bin/run.sh", exec).unwrap();
        zip.write_all(b"#!/bin/sh\n").unwrap();
        zip.finish().unwrap();
    }

    let dest = tmp.path().join("out");
    extract_zip(&archive, &dest, 1).unwrap();

    assert_eq!(
        std::fs::read_to_string(dest.join("lib/inner/note.txt")).unwrap(),
        "note"
    );
    assert_eq!(
        std::fs::metadata(dest.join("bin/run.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
}
