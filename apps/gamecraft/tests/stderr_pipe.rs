//! The window's program with a standard error, or a standard output, nobody reads: what it says
//! there is let go or told, and the program ends with the code of its own answer. `eprintln!`
//! and `println!` panic when the write fails (Rust ignores SIGPIPE, so a pipe whose reader is
//! gone fails with `BrokenPipe`), and until 2026-12-18 the window died on its first line with
//! exit 101: on an unknown option, on a world it could not open, on `--version` or `--help`.
//! Its lines go through `say!` (`src/diag.rs`) now. These entries end before a window opens,
//! so the tests need no adapter.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(clippy::expect_used, clippy::panic)]

use std::io::pipe;
use std::process::{Command, Output, Stdio};

/// A pipe whose reading end is gone before the program starts: every write to it fails.
fn unread() -> Stdio {
    let (reader, writer) = pipe().expect("a pipe");
    drop(reader);
    Stdio::from(writer)
}

/// The window started with `args`, with the given standard streams, waited for to the end.
fn run(args: &[&str], stdout: Stdio, stderr: Stdio) -> Output {
    Command::new(env!("CARGO_BIN_EXE_gamecraft"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .output()
        .expect("the window starts")
}

/// The code the window ended with.
fn ended(output: &Output) -> i32 {
    output
        .status
        .code()
        .unwrap_or_else(|| panic!("the window ended on a signal: {:?}", output.status))
}

#[test]
fn a_diagnostic_nobody_reads_does_not_stop_the_window() {
    for args in [
        vec!["--no-such-option"],
        vec!["no-such-dir/no-such-world.gamecraft"],
    ] {
        let output = run(&args, Stdio::null(), unread());
        assert_eq!(
            ended(&output),
            2,
            "`gamecraft {}` with a standard error nobody reads",
            args.join(" ")
        );
    }
}

#[test]
fn a_usage_nobody_reads_is_an_error_that_is_told_not_a_panic() {
    for arg in ["--help", "--version"] {
        let output = run(&[arg], unread(), Stdio::piped());
        let told = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            ended(&output),
            1,
            "`gamecraft {arg}` with a standard output nobody reads said: {told}"
        );
        assert!(
            told.contains("cannot write to standard output"),
            "`gamecraft {arg}` said: {told}"
        );
    }
}

#[test]
fn the_version_is_said_to_a_standard_output_that_is_read() {
    let output = run(&["--version"], Stdio::piped(), Stdio::piped());
    let said = String::from_utf8_lossy(&output.stdout);
    assert_eq!(ended(&output), 0, "the window said: {said}");
    assert!(said.starts_with("gamecraft "), "the window said: {said}");
}
