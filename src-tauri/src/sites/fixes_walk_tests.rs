use super::tests::laravel;
use super::*;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;

#[test]
fn not_writable_totals_stay_honest_past_the_display_cap() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let dir = tmp.path().join("storage/app/many");
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..15 {
        let f = dir.join(format!("f{i}.txt"));
        std::fs::write(&f, b"x").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o444)).unwrap();
    }
    let report = writability(tmp.path());
    assert_eq!(report.not_writable.len(), MAX_REPORTED);
    assert_eq!(report.not_writable_total, 15);
    assert!(!report.is_ok());
}

#[test]
fn a_walk_that_exhausts_its_budget_is_reported_as_truncated_and_never_ok() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let many = tmp.path().join("storage/framework/views/many");
    std::fs::create_dir_all(&many).unwrap();
    for i in 0..80 {
        std::fs::write(many.join(format!("v{i}.php")), b"").unwrap();
    }
    // bootstrap/cache keeps its own budget share and its own (unrelated) problem, which must
    // still be found even though storage/ alone blew through its small injected budget.
    let stuck = tmp.path().join("bootstrap/cache/config.php");
    std::fs::write(&stuck, b"x").unwrap();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o444)).unwrap();

    let report = writability_with_budget(tmp.path(), 50);
    assert!(report.truncated, "{report:?}");
    assert!(!report.is_ok(), "a truncated walk is never Ok: {report:?}");
    assert!(
        report.not_writable.contains(&stuck),
        "bootstrap/cache must keep its own budget: {report:?}"
    );
}

#[test]
fn a_tree_examined_completely_at_exactly_its_budget_is_not_truncated() {
    let tmp = tempfile::tempdir().unwrap();
    let site_path = tmp.path().join("site");
    std::fs::create_dir_all(site_path.join("bootstrap/cache")).unwrap();
    let storage = site_path.join("storage");
    std::fs::create_dir_all(&storage).unwrap();
    // `storage` itself (1 entry) + 9 files inside it = exactly 10 entries for that root's own
    // walk — the old `budget == 0` check misread finishing on the very last unit as truncation.
    for i in 0..9 {
        std::fs::write(storage.join(format!("f{i}.txt")), b"x").unwrap();
    }

    let report = writability_with_budget(&site_path, 10);

    assert!(
        !report.truncated,
        "a tree examined completely must not be truncated even if the budget hit zero doing it: {report:?}"
    );
}

#[test]
fn not_writable_total_is_not_inflated_by_chmod_failures_the_rescan_already_counted() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let dir = tmp.path().join("storage/app/stuck");
    std::fs::create_dir_all(&dir).unwrap();
    let files: Vec<_> = (0..15).map(|i| dir.join(format!("f{i}.txt"))).collect();
    let mut c_paths = Vec::new();
    for f in &files {
        std::fs::write(f, b"x").unwrap();
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o444)).unwrap();
        c_paths.push(std::ffi::CString::new(f.as_os_str().as_bytes()).unwrap());
    }
    let all_flagged = c_paths
        .iter()
        .all(|c| unsafe { libc::chflags(c.as_ptr(), libc::UF_IMMUTABLE) } == 0);

    let report = fix_permissions(tmp.path()).unwrap();

    for c in &c_paths {
        unsafe {
            libc::chflags(c.as_ptr(), 0);
        }
    }
    let all_still_locked = files
        .iter()
        .all(|f| std::fs::metadata(f).unwrap().permissions().mode() & 0o777 == 0o444);
    if !all_flagged || !all_still_locked {
        // This sandbox does not honour UF_IMMUTABLE (e.g. root, or an unsupported filesystem) —
        // cannot force the failure scenario, nothing more to prove here.
        return;
    }
    assert_eq!(
        report.not_writable_total, 15,
        "each failed chmod is already counted by the re-scan; must not be added twice: {report:?}"
    );
}

#[test]
fn the_walks_pending_stack_never_grows_past_the_remaining_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let wide = tmp.path().join("wide");
    std::fs::create_dir_all(&wide).unwrap();
    for i in 0..500 {
        std::fs::write(wide.join(format!("f{i}.txt")), b"x").unwrap();
    }
    let budget = 20usize;
    let mut remaining = budget;
    let mut visited = 0usize;
    let outcome = walk(&wide, &mut remaining, &mut |_, _| visited += 1);

    assert!(
        outcome.truncated,
        "500 entries cannot fit in a budget of 20"
    );
    assert!(visited <= budget, "{visited}");
    assert!(
        outcome.max_stack_len <= budget.max(1),
        "stack grew to {} for a budget of {budget}: memory must be bounded by the budget, not the tree",
        outcome.max_stack_len
    );
}

#[test]
fn the_walks_pending_stack_stays_bounded_across_pending_siblings() {
    let tmp = tempfile::tempdir().unwrap();
    // `TOP/A/{B1..B10}`, ten files in each `B` — the nested shape re-review 2 hand-traced. A cap
    // that only bounds one directory's own fan-out lets `A`'s seven leftover siblings sit on the
    // stack while `B8` pushes seven children of its own, peaking at 14 for a budget of 10.
    let top = tmp.path().join("TOP");
    for i in 1..=10 {
        let b = top.join("A").join(format!("B{i}"));
        std::fs::create_dir_all(&b).unwrap();
        for j in 0..10 {
            std::fs::write(b.join(format!("f{j}.txt")), b"x").unwrap();
        }
    }
    let budget = 10usize;
    let mut remaining = budget;
    let outcome = walk(&top, &mut remaining, &mut |_, _| {});

    assert!(
        outcome.truncated,
        "112 entries cannot fit in a budget of 10"
    );
    assert!(
        outcome.max_stack_len <= budget.max(1),
        "stack grew to {} for a budget of {budget}: the bound has to hold over the whole pending \
         set, not one directory at a time",
        outcome.max_stack_len
    );
}

#[test]
fn not_writable_total_is_not_inflated_by_unlistable_directories_whose_chmod_failed() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let parent = tmp.path().join("storage/app/stuck-dirs");
    std::fs::create_dir_all(&parent).unwrap();
    // Write-only directories: `read_dir` fails (no read bit) while the write bit the narrow old
    // check looked at is still set, and `UF_IMMUTABLE` makes the repair's own chmod fail. More
    // than `MAX_REPORTED` of them, so the `not_writable` sample can no longer vouch for them.
    let dirs: Vec<_> = (0..15).map(|i| parent.join(format!("d{i}"))).collect();
    let mut c_paths = Vec::new();
    for d in &dirs {
        std::fs::create_dir_all(d).unwrap();
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o200)).unwrap();
        c_paths.push(std::ffi::CString::new(d.as_os_str().as_bytes()).unwrap());
    }
    let all_flagged = c_paths
        .iter()
        .all(|c| unsafe { libc::chflags(c.as_ptr(), libc::UF_IMMUTABLE) } == 0);

    let report = fix_permissions(tmp.path()).unwrap();

    for c in &c_paths {
        unsafe {
            libc::chflags(c.as_ptr(), 0);
        }
    }
    let all_still_locked = dirs
        .iter()
        .all(|d| std::fs::metadata(d).unwrap().permissions().mode() & 0o777 == 0o200);
    for d in &dirs {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    if !all_flagged || !all_still_locked {
        // This sandbox does not honour UF_IMMUTABLE (e.g. root, or an unsupported filesystem) —
        // the failure scenario cannot be forced, so there is nothing to prove here.
        return;
    }
    assert_eq!(
        report.not_writable_total, 15,
        "an EACCES directory that kept its write bit is already counted by the re-scan; the \
         merge must use the same criterion and not add it a second time: {report:?}"
    );
}

#[test]
fn an_unreadable_directory_is_reported_and_then_fixed_in_one_pass() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let views = tmp.path().join("storage/framework/views");
    let stuck_file = views.join("compiled.php");
    std::fs::write(&stuck_file, b"x").unwrap();
    std::fs::set_permissions(&stuck_file, std::fs::Permissions::from_mode(0o444)).unwrap();
    // Written after the file above (creating it needs the directory's write bit). `read_dir`
    // needs the directory's *read* bit (execute alone gates traversing into names you already
    // know, not enumerating them) — write-only removes exactly that, while still carrying the
    // write bit the old check alone looked for, so it is a genuine case that check missed.
    std::fs::set_permissions(&views, std::fs::Permissions::from_mode(0o200)).unwrap();

    let before = writability(tmp.path());
    assert!(!before.is_ok(), "{before:?}");
    assert!(
        before.not_writable.contains(&views),
        "an unlistable directory must leave a trace: {before:?}"
    );

    let after = fix_permissions(tmp.path()).unwrap();
    assert!(after.is_ok(), "{after:?}");
    assert_eq!(
        std::fs::metadata(&views).unwrap().permissions().mode() & 0o700,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&stuck_file).unwrap().permissions().mode() & 0o600,
        0o600,
        "the fix must descend into the now-listable directory in the same run"
    );
}

#[test]
fn a_chmod_failure_on_one_entry_is_recorded_and_the_pass_continues() {
    let tmp = tempfile::tempdir().unwrap();
    laravel(tmp.path());
    let stuck = tmp.path().join("storage/logs/laravel.log");
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o444)).unwrap();
    let also_broken = tmp.path().join("storage/app/data.txt");
    std::fs::write(&also_broken, b"x").unwrap();
    std::fs::set_permissions(&also_broken, std::fs::Permissions::from_mode(0o444)).unwrap();

    let c_path = std::ffi::CString::new(stuck.as_os_str().as_bytes()).unwrap();
    let flagged = unsafe { libc::chflags(c_path.as_ptr(), libc::UF_IMMUTABLE) } == 0;

    let report = fix_permissions(tmp.path()).unwrap();

    unsafe {
        libc::chflags(c_path.as_ptr(), 0);
    }
    let stuck_mode = std::fs::metadata(&stuck).unwrap().permissions().mode() & 0o777;
    if !flagged || stuck_mode == 0o600 {
        // This sandbox does not honour (or bypasses, e.g. as root) UF_IMMUTABLE — nothing more
        // this test can prove here.
        return;
    }
    assert_eq!(
        stuck_mode, 0o444,
        "the immutable file must be left exactly as it was"
    );
    assert!(
        report.not_writable.contains(&stuck),
        "the failed chmod must still be recorded: {report:?}"
    );
    assert_eq!(
        std::fs::metadata(&also_broken)
            .unwrap()
            .permissions()
            .mode()
            & 0o600,
        0o600,
        "the pass must continue past the failure and still fix the other file"
    );
}
