use super::*;
use crate::core::errors::ErrorKind;
use crate::process::cmd::fake::{fail, ok, FakeRunner};
use crate::process::cmd::{CmdOutput, CommandRunner};
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

const SCRIPT: AdminScript<'static> = AdminScript {
    file_name: "probe.sh",
    body: "#!/bin/sh\necho hi\n",
};

fn root() -> (tempfile::TempDir, Paths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = Paths::new(tmp.path());
    paths.ensure_layout().unwrap();
    (tmp, paths)
}

/// Looks at the files osascript is pointed at *while the call is in flight*.
#[derive(Default)]
struct Inspecting {
    seen: Mutex<Vec<(String, u32, String)>>,
}
impl CommandRunner for Inspecting {
    fn run(
        &self,
        _p: &str,
        args: &[String],
        _s: Option<&[u8]>,
        _t: Duration,
    ) -> AppResult<CmdOutput> {
        for path in [&args[0], &args[2]] {
            let meta = std::fs::metadata(path).unwrap();
            self.seen.lock().unwrap().push((
                path.clone(),
                meta.permissions().mode() & 0o777,
                std::fs::read_to_string(path).unwrap(),
            ));
        }
        Ok(CmdOutput {
            code: Some(0),
            stdout: "done\n".into(),
            stderr: String::new(),
        })
    }
}

#[test]
fn osascript_gets_the_wrapper_the_prompt_the_script_and_the_arguments_as_argv() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![ok("wrote\n")]);
    let out = run_admin_script(
        &fake,
        &paths,
        &SCRIPT,
        &["add".into(), "35353".into(), "test".into()],
        "İzin metni",
    )
    .unwrap();
    assert_eq!(out, "wrote\n");
    let call = &fake.calls()[0];
    assert_eq!(call.program, "/usr/bin/osascript");
    assert!(
        call.args[0].ends_with("run-admin.applescript"),
        "{:?}",
        call.args
    );
    assert_eq!(call.args[1], "İzin metni");
    assert!(call.args[2].ends_with("probe.sh"), "{:?}", call.args);
    assert_eq!(&call.args[3..], ["add", "35353", "test"]);
}

#[test]
fn both_files_exist_read_only_during_the_call_and_the_scratch_dir_is_gone_afterwards() {
    let (_tmp, paths) = root();
    let runner = Inspecting::default();
    run_admin_script(&runner, &paths, &SCRIPT, &[], "p").unwrap();
    let seen = runner.seen.lock().unwrap();
    assert_eq!(seen[0].1, 0o400, "applescript mode");
    assert!(seen[0].2.contains("with administrator privileges"));
    assert_eq!(seen[1].1, 0o500, "shell script mode");
    assert_eq!(seen[1].2, SCRIPT.body);
    let leftovers: Vec<_> = std::fs::read_dir(paths.privileged_tmp_dir())
        .map(|d| d.flatten().collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn a_cancelled_admin_prompt_is_admin_cancelled() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![fail(
        1,
        "run-admin.applescript:301:388: execution error: User canceled. (-128)\n",
    )]);
    let err = run_admin_script(&fake, &paths, &SCRIPT, &[], "p").unwrap_err();
    assert_eq!(err.kind, ErrorKind::AdminCancelled);
    assert!(
        std::fs::read_dir(paths.privileged_tmp_dir())
            .map(|d| d.count())
            .unwrap_or(0)
            == 0
    );
}

#[test]
fn a_failing_script_is_process_failed_with_its_stderr_as_details() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![fail(
        1,
        "execution error: refusing invalid TLD: 'x y' (65)\n",
    )]);
    let err = run_admin_script(&fake, &paths, &SCRIPT, &[], "p").unwrap_err();
    assert_eq!(err.kind, ErrorKind::ProcessFailed);
    assert!(err.details.unwrap().contains("refusing invalid TLD"));
    assert!(
        err.hint.is_some(),
        "a ProcessFailed error should carry a hint"
    );
}

/// Review fix round 1 / minor (c), tightened by the final review (L6): a script name isn't
/// attacker-controlled today (every caller passes a literal), but the function must still
/// refuse anything that is not a plain file name — one that escapes the per-call scratch
/// directory, one that is a directory entry rather than a file, or one that would land on
/// top of the AppleScript wrapper and so be handed to `osascript` as the wrapper itself.
/// Nothing may be written before the refusal: the scratch directory stays uncreated.
#[test]
fn a_script_file_name_that_is_not_a_plain_name_is_refused_before_anything_is_written() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![]);
    for bad_name in [
        "../etc/evil.sh",
        "sub/evil.sh",
        "..",
        ".",
        "/etc/evil.sh",
        "",
        "evil script.sh",
        "evil;rm.sh",
        "évil.sh",
        "evil\n.sh",
        RUN_ADMIN_FILE,
    ] {
        let bad = AdminScript {
            file_name: bad_name,
            body: "#!/bin/sh\n",
        };
        let err = run_admin_script(&fake, &paths, &bad, &[], "p").unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal, "{bad_name:?}");
        assert!(fake.calls().is_empty(), "{bad_name:?}");
        assert_eq!(
            std::fs::read_dir(paths.privileged_tmp_dir())
                .map(|d| d.count())
                .unwrap_or(0),
            0,
            "no scratch directory may be created for {bad_name:?}"
        );
    }
    // …and the names the app really uses are still accepted.
    for good_name in ["resolver.sh", "probe.sh", "a-b_c.1"] {
        let good = AdminScript {
            file_name: good_name,
            body: "#!/bin/sh\n",
        };
        let fake = FakeRunner::new(vec![ok("")]);
        run_admin_script(&fake, &paths, &good, &[], "p").unwrap();
    }
}

/// Review fix round 1 / minor (c): a runner-level `Err` (couldn't spawn, timed out — not
/// just a non-zero exit) must still propagate and still clean up the scratch directory.
#[test]
fn a_runner_error_propagates_and_the_scratch_dir_is_still_cleaned_up() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![Err(AppError::new(ErrorKind::Timeout, "zaman aşımı"))]);
    let err = run_admin_script(&fake, &paths, &SCRIPT, &[], "p").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Timeout);
    assert_eq!(
        std::fs::read_dir(paths.privileged_tmp_dir())
            .map(|d| d.count())
            .unwrap_or(0),
        0
    );
}

/// Review fix round 1 / minor (c): AppleScript's `do shell script` turns LF into CR in the
/// text it hands back, so multi-line stdout must be normalised before it reaches the rest
/// of the app.
#[test]
fn carriage_returns_in_stdout_are_normalised_to_newlines() {
    let (_tmp, paths) = root();
    let fake = FakeRunner::new(vec![ok("line1\rline2\r")]);
    let out = run_admin_script(&fake, &paths, &SCRIPT, &[], "p").unwrap();
    assert_eq!(out, "line1\nline2\n");
}
