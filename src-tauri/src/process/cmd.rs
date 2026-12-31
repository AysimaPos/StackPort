//! Short, captured runs of macOS system tools (`security`, `defaults`, `plutil`, `osascript`,
//! `dscacheutil`): scrubbed environment, optional stdin, a hard timeout. The trait makes every
//! module that drives those tools unit-testable without touching the keychain, Firefox's
//! preferences or `/etc`.
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::text::msg;

/// What the children see as `PATH`; callers pass absolute program paths anyway.
pub const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmdOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

pub trait CommandRunner: Send + Sync {
    /// Runs `program` with `args`, feeds `stdin` when given and returns the captured output.
    /// A non-zero exit is NOT an error here — callers classify it. `Err` means the tool could
    /// not be run at all, or did not finish within `timeout` (it is killed then).
    fn run(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> AppResult<CmdOutput>;
}

pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(
        &self,
        program: &str,
        args: &[String],
        stdin: Option<&[u8]>,
        timeout: Duration,
    ) -> AppResult<CmdOutput> {
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .env("PATH", SYSTEM_PATH)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // `security` and `defaults` act on the current user's keychain and preferences.
        for key in ["HOME", "USER", "LOGNAME"] {
            if let Ok(value) = std::env::var(key) {
                command.env(key, value);
            }
        }
        let mut child = command.spawn().map_err(|e| {
            AppError::io(
                msg!("{program} çalıştırılamadı", "{program} could not be run"),
                e,
            )
        })?;
        // Readers first: a child that fills its stdout pipe before reading stdin would
        // otherwise deadlock against our write below.
        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();
        let out_thread = std::thread::spawn(move || read_all(stdout_pipe.as_mut()));
        let err_thread = std::thread::spawn(move || read_all(stderr_pipe.as_mut()));
        // Written on its own thread, not blocking here: a payload bigger than the pipe
        // buffer (macOS: ~16 KB) would otherwise stall the caller until the child drains
        // it, and a child that never reads stdin at all (like `/bin/sleep`) would then
        // block us until it exits on its own — well past `timeout`. This thread simply
        // runs until the child drains the payload, exits, or is killed by the deadline
        // loop below, whichever closes the pipe first.
        let stdin_thread = if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            let owned = bytes.to_vec();
            Some(std::thread::spawn(move || {
                // A tool that exits without reading its input closes the pipe; its status
                // and stderr say why, so a failed (broken-pipe) write is not an error of
                // its own.
                let _ = pipe.write_all(&owned);
            }))
        } else {
            None
        };
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    // The child is gone, so its stdin pipe's read end is now closed: the
                    // writer thread above (if any) is unblocked by its own broken-pipe
                    // error and finishes on its own — no need to wait for it here.
                    return Err(AppError::new(
                        ErrorKind::Timeout,
                        msg!(
                            "{program} zamanında yanıt vermedi",
                            "{program} did not answer in time"
                        ),
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => {
                    return Err(AppError::io(
                        msg!("{program} beklenemedi", "Could not wait for {program}"),
                        e,
                    ))
                }
            }
        };
        if let Some(t) = stdin_thread {
            let _ = t.join();
        }
        Ok(CmdOutput {
            code: status.code(),
            stdout: out_thread.join().unwrap_or_default(),
            stderr: err_thread.join().unwrap_or_default(),
        })
    }
}

fn read_all(pipe: Option<&mut impl Read>) -> String {
    let mut buf = Vec::new();
    if let Some(p) = pipe {
        let _ = p.read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// `pub`, not `pub(crate)`, and reachable from the `tests/` binaries when the `it-seam` feature
/// is on: an integration test drives the same `AppState` the app does, and without this it had
/// to let the uninstall's privileged resolver step reach the real `osascript`.
#[cfg(any(test, feature = "it-seam"))]
pub mod fake {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct FakeCall {
        pub program: String,
        pub args: Vec<String>,
        pub stdin: Option<Vec<u8>>,
    }

    /// Replays scripted outputs in order and records every call.
    #[derive(Default)]
    pub struct FakeRunner {
        calls: Mutex<Vec<FakeCall>>,
        outputs: Mutex<VecDeque<AppResult<CmdOutput>>>,
    }

    impl FakeRunner {
        pub fn new(outputs: Vec<AppResult<CmdOutput>>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                outputs: Mutex::new(outputs.into()),
            }
        }
        pub fn calls(&self) -> Vec<FakeCall> {
            self.calls.lock().unwrap().clone()
        }
    }

    pub fn ok(stdout: &str) -> AppResult<CmdOutput> {
        Ok(CmdOutput {
            code: Some(0),
            stdout: stdout.into(),
            stderr: String::new(),
        })
    }

    pub fn fail(code: i32, stderr: &str) -> AppResult<CmdOutput> {
        Ok(CmdOutput {
            code: Some(code),
            stdout: String::new(),
            stderr: stderr.into(),
        })
    }

    impl CommandRunner for FakeRunner {
        fn run(
            &self,
            program: &str,
            args: &[String],
            stdin: Option<&[u8]>,
            _timeout: Duration,
        ) -> AppResult<CmdOutput> {
            self.calls.lock().unwrap().push(FakeCall {
                program: program.into(),
                args: args.to_vec(),
                stdin: stdin.map(<[u8]>::to_vec),
            });
            self.outputs.lock().unwrap().pop_front().unwrap_or_else(|| {
                Err(AppError::internal(format!("unexpected command: {program}")))
            })
        }
    }
}

#[cfg(test)]
#[path = "cmd_tests.rs"]
mod tests;
