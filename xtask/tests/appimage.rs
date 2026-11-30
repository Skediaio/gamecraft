//! `cargo xtask appimage` through the binary: its command line, checked before a file is read
//! or anything is downloaded.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::PathBuf;
use std::process::Command;

/// `cargo xtask appimage <args>` in an empty folder of its own: whether it succeeded, what it
/// printed, and the folder (which a refused command must not have filled).
fn appimage(name: &str, args: &[&str]) -> (bool, String, String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("xtask-appimage-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("appimage")
        .args(args)
        .current_dir(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.success(), stdout, stderr, dir)
}

#[test]
fn the_tag_and_the_out_folder_are_needed() {
    let (ok, _, stderr, _) = appimage("no-arguments", &[]);
    assert!(!ok);
    assert!(
        stderr.contains("usage: cargo xtask appimage --tag <tag> --out <dir>"),
        "{stderr}"
    );
    assert!(stderr.contains("the tag is missing"), "{stderr}");

    let (ok, _, stderr, _) = appimage("no-out", &["--tag", "v0.1.0"]);
    assert!(!ok);
    assert!(stderr.contains("the output folder is missing"), "{stderr}");

    let (ok, _, stderr, _) = appimage("unknown", &["--tag", "v0.1.0", "--out", "dist", "--sign"]);
    assert!(!ok);
    assert!(stderr.contains("unknown option `--sign`"), "{stderr}");
}

#[test]
fn a_strange_tag_is_refused_and_nothing_is_made() {
    let (ok, stdout, stderr, dir) =
        appimage("strange-tag", &["--tag", "v0.1.0/..", "--out", "dist"]);
    assert!(!ok);
    assert!(
        !stdout.contains("downloading"),
        "something was downloaded: {stdout}"
    );
    assert!(stderr.contains("not a name for the AppImage"), "{stderr}");
    assert!(
        !dir.join("dist").exists(),
        "the out folder was made for a refused tag"
    );
}
