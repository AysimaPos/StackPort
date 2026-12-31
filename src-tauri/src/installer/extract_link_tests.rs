use super::*;

/// A tar whose entries are built one at a time, so a test can mix regular files with the link
/// entries `tar::Builder`'s convenience helpers do not produce.
struct TarBuilder {
    inner: tar::Builder<flate2::write::GzEncoder<std::fs::File>>,
}

impl TarBuilder {
    fn new(dest: &std::path::Path) -> Self {
        let file = std::fs::File::create(dest).unwrap();
        let enc = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        Self {
            inner: tar::Builder::new(enc),
        }
    }
    fn file(&mut self, name: &str, data: &[u8]) -> &mut Self {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        self.inner.append_data(&mut header, name, data).unwrap();
        self
    }
    /// A regular file whose name is written into the header verbatim. `tar::Builder` refuses to
    /// *write* a `..` component, so the only way to build the archive an attacker would hand-craft
    /// is to lay the bytes down directly.
    fn raw_file(&mut self, name: &str, data: &[u8]) -> &mut Self {
        let mut header = tar::Header::new_gnu();
        let bytes = name.as_bytes();
        header.as_old_mut().name[..bytes.len()].copy_from_slice(bytes);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        self.inner.append(&header, data).unwrap();
        self
    }
    /// A link entry whose `linkname` field is left zeroed — what an archive that names a link
    /// but not its target looks like on the wire.
    fn link_without_target(&mut self, kind: tar::EntryType, name: &str) -> &mut Self {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_cksum();
        self.inner.append_data(&mut header, name, &b""[..]).unwrap();
        self
    }
    fn link(&mut self, kind: tar::EntryType, name: &str, target: &str) -> &mut Self {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_link_name(target).unwrap();
        header.set_cksum();
        self.inner.append_data(&mut header, name, &b""[..]).unwrap();
        self
    }
    fn finish(self) {
        self.inner.into_inner().unwrap().finish().unwrap();
    }
}

#[test]
fn a_hard_link_pointing_outside_the_destination_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.file("a/real.txt", b"real");
    b.link(tar::EntryType::Link, "a/link", "../escape");
    b.finish();

    let dest = tmp.path().join("out");
    let err = extract_tar_gz(&archive, &dest, 0).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert!(
        err.message.to_lowercase().contains("sabit bağlantı"),
        "{}",
        err.message
    );
    assert!(!tmp.path().join("escape").exists());
}

#[test]
fn an_absolute_hard_link_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.link(tar::EntryType::Link, "grab", "/etc/passwd");
    b.finish();

    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert!(
        err.message.to_lowercase().contains("sabit bağlantı"),
        "{}",
        err.message
    );
    assert!(!tmp.path().join("out/grab").exists());
}

#[test]
fn a_hard_link_inside_the_destination_extracts() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("ok.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.file("a/real.txt", b"real");
    b.link(tar::EntryType::Link, "b/copy.txt", "a/real.txt");
    b.finish();

    let dest = tmp.path().join("out");
    extract_tar_gz(&archive, &dest, 0).unwrap();

    assert_eq!(
        std::fs::read_to_string(dest.join("b/copy.txt")).unwrap(),
        "real"
    );
}

#[test]
fn a_symlink_escaping_through_its_own_parent_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.link(tar::EntryType::Symlink, "deep/link", "../../etc/passwd");
    b.finish();

    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert!(err.message.contains("symlink"), "{}", err.message);
}

#[test]
fn an_absolute_symlink_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.link(tar::EntryType::Symlink, "link", "/etc/passwd");
    b.finish();

    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert!(err.message.contains("mutlak symlink"), "{}", err.message);
}

// ---------------------------------------------------------------------------------------
// Fix round 1 — durable containment (review I3) and the rules the review's table found untested.
// ---------------------------------------------------------------------------------------

#[test]
fn an_entry_reaching_through_a_symlink_created_earlier_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    // Accepted lexically, and legitimately so: `dest/d1/d2/../..` normalises to `dest` itself.
    b.link(tar::EntryType::Symlink, "d1/d2/up", "../..");
    // Also accepted lexically — the component depth never goes negative — but at write time the
    // kernel resolves `up` to `dest` and the remaining `..` lands above it.
    b.raw_file("d1/d2/up/../escape", b"pwned");
    b.finish();

    let dest = tmp.path().join("out");
    let err = extract_tar_gz(&archive, &dest, 0).unwrap_err();

    assert_eq!(err.kind, crate::core::errors::ErrorKind::ExtractFailed);
    assert!(
        !tmp.path().join("escape").exists(),
        "lexical containment is not enough: the archive wrote outside the destination"
    );
}

#[test]
fn a_hard_link_target_reaching_through_an_earlier_symlink_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("secret"), b"not yours").unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.link(tar::EntryType::Symlink, "d1/d2/up", "../..");
    // `normalize(dest/d1/d2/up/../secret)` is `dest/d1/d2/secret`, which passes the lexical test;
    // the kernel resolves it to the file next to the destination instead.
    b.link(tar::EntryType::Link, "grab", "d1/d2/up/../secret");
    b.finish();

    let dest = tmp.path().join("out");
    let err = extract_tar_gz(&archive, &dest, 0).unwrap_err();

    assert!(
        !dest.join("grab").exists(),
        "a hard link into a file outside the destination was created: {}",
        err.message
    );
}

#[test]
fn a_symlink_entry_with_no_target_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.link_without_target(tar::EntryType::Symlink, "dangling");
    b.finish();

    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert_eq!(err.message, "Symlink hedefi yok");
}

#[test]
fn a_hard_link_entry_with_no_target_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("evil.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.link_without_target(tar::EntryType::Link, "dangling");
    b.finish();

    let err = extract_tar_gz(&archive, &tmp.path().join("out"), 0).unwrap_err();

    assert_eq!(err.message, "Sabit bağlantı hedefi yok");
}

#[test]
fn a_hard_link_is_stripped_like_the_entry_it_sits_next_to() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("pkg.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.file("pkg-1.0/a/real.txt", b"real");
    b.link(
        tar::EntryType::Link,
        "pkg-1.0/b/copy.txt",
        "pkg-1.0/a/real.txt",
    );
    b.finish();

    let dest = tmp.path().join("out");
    extract_tar_gz(&archive, &dest, 1).unwrap();

    assert_eq!(
        std::fs::read_to_string(dest.join("b/copy.txt")).unwrap(),
        "real",
        "a hard-link target is an archive path, so strip_components applies to it too"
    );
}

#[test]
fn a_valid_relative_symlink_is_kept_as_a_symlink() {
    // Plan 06 depends on this: Node ships `bin/npm` as a symlink into `lib/node_modules`, and the
    // shim that calls it has to land on a link, not on a copy.
    let tmp = tempfile::tempdir().unwrap();
    let archive = tmp.path().join("node.tar.gz");
    let mut b = TarBuilder::new(&archive);
    b.file(
        "node-v24/lib/node_modules/npm/bin/npm-cli.js",
        b"#!/usr/bin/env node\n",
    );
    b.link(
        tar::EntryType::Symlink,
        "node-v24/bin/npm",
        "../lib/node_modules/npm/bin/npm-cli.js",
    );
    b.finish();

    let dest = tmp.path().join("out");
    extract_tar_gz(&archive, &dest, 1).unwrap();

    let link = dest.join("bin/npm");
    assert!(
        std::fs::symlink_metadata(&link).unwrap().is_symlink(),
        "the entry must stay a symlink, not become a copy"
    );
    assert!(link.exists(), "and it must resolve to the file it names");
}
