//! `cargo xtask export --list` and the refusals of `--zip`, through the binary: the list of a
//! release's games, checked and printed, what the command line refuses before it reads a
//! file or asks cargo anything, and a `gamecraft-cli` older than the tree, refused.

// Only under unix: the stand-in for cargo is a shell script, a program by its permission bits.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The workspace root: the folder of xtask's manifest.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The target directory of this build: `CARGO_TARGET_DIR`, else the workspace's `target/`. The
/// test does not ask cargo (`cargo test` holds cargo's locks while it runs); the stand-in
/// below answers the one question xtask asks.
fn target() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace().join("target"))
}

/// A folder of its own under the temporary folder, removed when dropped. The tests run at
/// the same time, so every folder has a number of its own.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mine = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "xtask-exports-{}-{name}-{mine}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    /// A stand-in for cargo in this folder that answers `cargo metadata` with the target
    /// directory of this build; its path.
    fn cargo(&self) -> PathBuf {
        let path = self.0.join("cargo");
        std::fs::write(
            &path,
            "#!/bin/sh\n# A stand-in for cargo: the one question `cargo xtask export --list` asks.\n\
             printf '{\"target_directory\": \"%s\"}\\n' \"$XTASK_TEST_TARGET\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes a text file, with the folders it needs.
fn put(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `cargo xtask export <args>` in `dir`, with the stand-in for cargo: it answers the target
/// directory `target` (the one of this build, or a folder that holds no CLI).
fn export_in(dir: &Path, target: &Path, args: &[&str]) -> Output {
    let temp = Temp::new("cargo");
    let cargo = temp.cargo();
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("export")
        .args(args)
        .current_dir(dir)
        .env("CARGO", cargo)
        .env("XTASK_TEST_TARGET", target)
        .output()
        .unwrap()
}

/// `cargo xtask export <args>` in `dir`, with the target directory of this build.
fn export(dir: &Path, args: &[&str]) -> Output {
    export_in(dir, &target(), args)
}

/// `cargo xtask export --list` in the workspace, with the target directory of this build. When
/// that holds a `gamecraft-cli` older than this tree (a build folder shared between checkouts
/// holds the CLI of whichever tree built there last) the command refuses it, as a release
/// must; the test then prints the reason and asks once more with a folder that holds no CLI:
/// the games are checked without the engine, as with none built. With
/// `GAMECRAFT_REQUIRE_CLI=1` (the gate sets it, as it does `GAMECRAFT_REQUIRE_GPU`) neither is
/// taken: a CLI missing or older than the tree fails the test, saying what to build first.
fn the_list() -> Output {
    let out = export(workspace().as_path(), &["--list"]);
    let stderr = said(&out);
    let none = stderr.contains("no `gamecraft-cli` is built in");
    let stale = stderr.contains("before the newest file it is built from");
    if std::env::var("GAMECRAFT_REQUIRE_CLI").as_deref() == Ok("1") && (none || stale) {
        panic!(
            "GAMECRAFT_REQUIRE_CLI=1 but the games were not opened with the engine of `{}`; build \
             the command line first (`cargo build -p gamecraft-cli`):\n{stderr}",
            target().display()
        );
    }
    if out.status.success() || !stale {
        return out;
    }
    eprintln!(
        "the command refused the CLI of `{}` as older than this tree; the games are checked \
         without the engine, as with none built:\n{stderr}",
        target().display()
    );
    let temp = Temp::new("no-cli");
    export_in(workspace().as_path(), temp.path(), &["--list"])
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn the_list_is_given_alone_and_the_zip_is_for_the_web_target() {
    for extra in [
        vec!["--project", "p"],
        vec!["--project", "p", "--target", "web", "--out", "o"],
        vec!["--zip"],
        vec!["--no-build"],
    ] {
        let mut args = vec!["--list"];
        args.extend(extra);
        let out = export(workspace().as_path(), &args);
        assert!(!out.status.success(), "{args:?} was taken");
        let stderr = said(&out);
        assert!(
            stderr.contains("usage: cargo xtask export")
                && stderr.contains("cargo xtask export --list"),
            "{args:?}: {stderr}"
        );
        assert!(
            stderr.contains("`--list` is given alone: it exports nothing"),
            "{args:?}: {stderr}"
        );
        assert!(
            out.stdout.is_empty(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    for target in ["linux", "windows"] {
        let out = export(
            workspace().as_path(),
            &[
                "--project",
                "p",
                "--target",
                target,
                "--out",
                "o.zip",
                "--zip",
            ],
        );
        assert!(!out.status.success());
        let stderr = said(&out);
        assert!(
            stderr.contains("`--zip` is for the web target, whose export is a folder"),
            "{target}: {stderr}"
        );
        assert!(
            !stderr.contains("is not a folder"),
            "refused before a file is read: {stderr}"
        );
    }
    let out = export(
        workspace().as_path(),
        &[
            "--project",
            "p",
            "--target",
            "web",
            "--out",
            "o.zip",
            "--sign",
        ],
    );
    assert!(!out.status.success());
    assert!(
        said(&out).contains("unknown option `--sign`"),
        "{:?}",
        said(&out)
    );
}

#[test]
fn the_list_prints_the_games_of_the_repository_one_line_each() {
    let out = the_list();
    let stderr = said(&out);
    // Both streams: a failure in a full run of the workspace's tests was read from its
    // stderr alone, and what was printed before it told which game it was.
    assert!(
        out.status.success(),
        "stderr: {stderr}\nstdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(!lines.is_empty(), "{stdout}");
    for line in &lines {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 4, "{line:?}");
        assert!(fields[1].starts_with("examples/"), "{line:?}");
        assert!(fields[3].starts_with("web,linux"), "{line:?}");
        assert!(
            stderr.contains(&format!("`{}` opens, the world `{}`", fields[0], fields[2])),
            "{stderr}"
        );
    }
    assert!(
        lines[0].starts_with("skirmish\texamples/skirmish/project\tvillage\tweb,linux"),
        "{lines:?}"
    );
    let ids: Vec<&str> = lines
        .iter()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    // The list's order (the file's), and an id once.
    assert_eq!(
        ids,
        [
            "skirmish",
            "skirmish-night-mod",
            "hollow-bell",
            "courier",
            "stackfall",
            "assets-demo",
            "hud-demo",
            "inventory-demo",
            "tumble",
            "kindle-isle",
            "skyllop",
            "burrow-keeper",
            "mirror-garden",
            "lamplighter-drift",
            "ridgeback-run",
            "hearthward",
            "spoilbank"
        ]
    );
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "an id once");
}

#[test]
fn a_cli_older_than_the_tree_is_refused_saying_so() {
    // A build folder shared between checkouts (the warm slots of a build host) holds the CLI
    // of whichever tree built there last. A stand-in from the epoch, where the list looks for
    // the debug CLI: older than this tree's newest source file whatever the clock, so the list
    // refuses it before it asks it anything, and says which binary, which file and what to
    // build.
    let temp = Temp::new("stale");
    let target = temp.path();
    put(target, "debug/gamecraft-cli", "#!/bin/sh\nexit 1\n");
    std::fs::OpenOptions::new()
        .write(true)
        .open(target.join("debug/gamecraft-cli"))
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    let out = export_in(workspace().as_path(), target, &["--list"]);
    let stderr = said(&out);
    assert!(
        !out.status.success(),
        "a CLI of another tree was taken: {stderr}"
    );
    assert!(
        out.stdout.is_empty(),
        "nothing is printed for a list that is refused: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        stderr.contains(&target.join("debug/gamecraft-cli").display().to_string())
            && stderr.contains("was built")
            && stderr.contains("before the newest file it is built from"),
        "{stderr}"
    );
    assert!(
        stderr.contains("cargo build --locked -p gamecraft-cli"),
        "the way out: {stderr}"
    );
    assert!(
        !stderr.contains("opens, the world"),
        "no game was opened with it: {stderr}"
    );
}

#[test]
fn a_broken_list_fails_the_command_naming_the_game() {
    // A list of its own, around a project of its own. The target directory the stand-in
    // names is the folder itself: no CLI is built there, so the games are checked without
    // the engine.
    let temp = Temp::new("broken");
    let root = temp.path();
    put(
        root,
        "examples/real/pack.json",
        r#"{"gamecraft_pack": 1, "id": "real", "name": "Real", "version": "0.1.0", "worlds": ["w"]}"#,
    );
    put(root, "examples/real/worlds/w/world.json", "{}");
    put(
        root,
        "examples/exports.json",
        r#"{"gamecraft_exports": 1, "exports": [
            {"id": "real", "project": "examples/real", "world": "w", "targets": ["web", "linux"]},
            {"id": "nowhere", "project": "examples/nowhere", "world": "yard", "targets": ["web", "linux"]}
        ]}"#,
    );
    let out = export_in(root, root, &["--list"]);
    let stderr = said(&out);
    assert!(!out.status.success(), "a made-up game was taken");
    assert!(
        out.stdout.is_empty(),
        "nothing is printed for a list that fails"
    );
    assert!(
        stderr.contains("1 of the 2 games of `examples/exports.json` do not open"),
        "{stderr}"
    );
    assert!(
        stderr.contains("- `nowhere` (`examples/nowhere`): `examples/nowhere` is not a folder"),
        "{stderr}"
    );
    assert!(!stderr.contains("- `real`"), "{stderr}");
    // Without the game that is not there, the lines are the list, its targets in order.
    put(
        root,
        "examples/exports.json",
        r#"{"gamecraft_exports": 1, "exports": [
            {"id": "real", "project": "examples/real", "world": "w", "targets": ["linux", "web"]}
        ]}"#,
    );
    let out = export_in(root, root, &["--list"]);
    let stderr = said(&out);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "real\texamples/real\tw\tweb,linux\n"
    );
    assert!(
        stderr.contains("no `gamecraft-cli` is built in"),
        "{stderr}"
    );
    // The list itself broken: the place in the file.
    put(
        root,
        "examples/exports.json",
        r#"{"gamecraft_exports": 1, "exports": [{"id": "a", "project": "a", "world": "w", "targets": ["web"]}]}"#,
    );
    let out = export_in(root, root, &["--list"]);
    assert!(!out.status.success());
    let stderr = said(&out);
    assert!(
        stderr.contains(
            "`examples/exports.json`, exports[0]: `project` is \"a\"; it is a folder under examples/"
        ),
        "the first error in the file stops it, naming the place: {stderr}"
    );
}
