//! The engine, asked through `gamecraft-cli`: an export validates a project as `project.open`
//! does, takes the credits of `asset.credits` and the world file of `project.export`, and
//! checks the bundle it wrote by opening it again the same way. One `serve` process by
//! conversation, over the JSON-lines protocol (`docs/control-protocol.md`), so every command
//! of a conversation sees the project the one before opened. xtask links nothing of the
//! engine (it keeps to `serde_json`); the command line is its one door.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// `gamecraft-cli` of a build of this workspace: found in a target directory and no older
/// than the newest file it is built from ([`Engine::find`]).
#[derive(Debug, Clone)]
pub struct Engine {
    cli: PathBuf,
}

/// Why a profile folder holds no `gamecraft-cli` of a build of the workspace: the sentence
/// says what to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// No binary there; the error says how it is built.
    NotBuilt(PathBuf),
    /// A binary older than the newest file it is built from: the binary and when it was
    /// built, that file and its time.
    Stale {
        cli: PathBuf,
        built: SystemTime,
        newest: PathBuf,
        at: SystemTime,
    },
    /// The binary is there and its time cannot be read; the error's text.
    Unreadable(PathBuf, String),
}

/// The file of a program of a build: with `.exe` on Windows, without it elsewhere.
pub fn program(name: &str, windows: bool) -> String {
    if windows {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Missing::NotBuilt(cli) => write!(
                f,
                "`{}` is not there. Build it first, with `cargo build --locked --release -p \
                 gamecraft-cli -p gamecraft` in this workspace.",
                cli.display()
            ),
            Missing::Stale {
                cli,
                built,
                newest,
                at,
            } => write!(
                f,
                "`{}` was built {} before the newest file it is built from, `{}` ({}): it is the \
                 `gamecraft-cli` of another tree, or of before an edit, as a build folder shared \
                 between checkouts gives. Build it again in this workspace (`cargo build --locked \
                 -p gamecraft-cli`, or `--release` as an export does).",
                cli.display(),
                ago(at.duration_since(*built).unwrap_or_default()),
                newest.display(),
                ago(SystemTime::now().duration_since(*at).unwrap_or_default()),
            ),
            Missing::Unreadable(cli, e) => write!(
                f,
                "`{}` is there but its time cannot be read: {e}.",
                cli.display()
            ),
        }
    }
}

impl From<Missing> for String {
    fn from(missing: Missing) -> String {
        missing.to_string()
    }
}

/// A duration as a person reads it: whole seconds, minutes, hours or days.
fn ago(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        format!("{} min", s / 60)
    } else if s < 36 * 3600 {
        format!("{} h", s / 3600)
    } else {
        format!("{} d", s / (24 * 3600))
    }
}

impl Engine {
    /// The `gamecraft-cli` of the target directory's `profile` folder (`release` is what
    /// `cargo xtask export` builds, `debug` what the tests find), named as the system names a
    /// program ([`program`]), when it is there and no older than the newest file of the
    /// workspace it is built from ([`sources`]): a build folder shared between checkouts (the
    /// warm slots of a build host) holds the CLI of whichever tree built there last, and that
    /// one opens this tree's games with another tree's engine. The error says how it is built.
    pub fn find(target: &Path, profile: &str, workspace: &Path) -> Result<Engine, Missing> {
        Self::find_named(target, profile, workspace, cfg!(windows))
    }

    /// [`Engine::find`] with the program named as on Windows (`windows`: `gamecraft-cli.exe`)
    /// or as elsewhere, whatever the system this runs on.
    pub fn find_named(
        target: &Path,
        profile: &str,
        workspace: &Path,
        windows: bool,
    ) -> Result<Engine, Missing> {
        let cli = target.join(profile).join(program("gamecraft-cli", windows));
        Self::check(cli, workspace)
    }

    /// The CLI this is: the `gamecraft-cli` of the build it was found in. For the tests of
    /// the export, which say which CLI opened the games.
    #[cfg(test)]
    pub(super) fn cli(&self) -> &Path {
        &self.cli
    }

    /// The engine at `cli`, when it is there and no older than the newest file of the
    /// workspace it is built from.
    fn check(cli: PathBuf, workspace: &Path) -> Result<Engine, Missing> {
        if !cli.is_file() {
            return Err(Missing::NotBuilt(cli));
        }
        let built = std::fs::metadata(&cli)
            .and_then(|m| m.modified())
            .map_err(|e| Missing::Unreadable(cli.clone(), e.to_string()))?;
        if let Some((newest, at)) = newest_source(workspace)
            && at > built
        {
            return Err(Missing::Stale {
                cli,
                built,
                newest,
                at,
            });
        }
        Ok(Engine { cli })
    }

    /// The CLI of a build of `workspace` in `target`: the release folder's, else the debug
    /// folder's. A binary older than the tree is refused in both ([`Engine::find`]), none at
    /// all in either is `Ok(None)`: then a list is checked without the engine.
    pub fn latest(target: &Path, workspace: &Path) -> Result<Option<Engine>, Missing> {
        match Self::find(target, "release", workspace) {
            Ok(engine) => Ok(Some(engine)),
            Err(stale @ Missing::Stale { .. }) => match Self::find(target, "debug", workspace) {
                Ok(engine) => Ok(Some(engine)),
                Err(_) => Err(stale),
            },
            Err(Missing::NotBuilt(_)) => match Self::find(target, "debug", workspace) {
                Ok(engine) => Ok(Some(engine)),
                Err(Missing::NotBuilt(_)) => Ok(None),
                Err(other) => Err(other),
            },
            Err(other) => Err(other),
        }
    }

    /// Runs `commands` on one host that may read `read_root` and write `write_root` (both
    /// folders that exist), in order, and gives every answer in order. The error names the
    /// command and carries the engine's sentence; a process that cannot start or answer is
    /// said too. Nothing of the project is written: the project's folder is not the write
    /// root, so the index and the caches stay in memory (`project.open`).
    pub fn ask(
        &self,
        read_root: &Path,
        write_root: &Path,
        commands: &[(&str, Value)],
    ) -> Result<Vec<Value>, String> {
        let mut child = Command::new(&self.cli)
            .args(["serve"])
            .arg("--automation-read-root")
            .arg(read_root)
            .arg("--automation-write-root")
            .arg(write_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not start `{}`: {e}.", self.cli.display()))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| format!("`{}` gave no stdin", self.cli.display()))?;
        // The requests are few and small: they go in one write, then the pipe is closed and
        // the answers are read in order.
        let requests: Vec<String> = commands
            .iter()
            .enumerate()
            .map(|(index, (id, params))| {
                json!({
                    "id": index + 1,
                    "method": "engine.execute",
                    "params": {"command": id, "params": params},
                })
                .to_string()
            })
            .collect();
        let shown = self.cli.display().to_string();
        std::thread::spawn(move || {
            let mut text = requests.join("\n");
            text.push('\n');
            if let Err(e) = stdin.write_all(text.as_bytes()) {
                eprintln!("export: could not ask `{shown}`: {e}");
            }
        });
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| format!("`{}` gave no stdout", self.cli.display()))?;
        let mut answers = Vec::new();
        for line in BufReader::new(stdout).lines() {
            let line = line.map_err(|e| format!("`{}` did not answer: {e}", self.cli.display()))?;
            if line.trim().is_empty() {
                continue;
            }
            let reply: Value = serde_json::from_str(&line).map_err(|e| {
                format!(
                    "`{}` answered something that is not JSON ({e}): {line}",
                    self.cli.display()
                )
            })?;
            let id = reply.get("id").and_then(Value::as_u64);
            if reply.get("ok").and_then(Value::as_bool) != Some(true) {
                let index = usize::try_from(id.unwrap_or(1))
                    .ok()
                    .and_then(|i| i.checked_sub(1))
                    .and_then(|i| commands.get(i))
                    .map_or("?".to_string(), |(id, _)| (*id).to_string());
                let error = reply
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("no error in the reply")
                    .to_string();
                return Err(format!("`{index}` failed: {error}"));
            }
            answers.push(reply.get("result").cloned().unwrap_or(Value::Null));
            if answers.len() == commands.len() {
                break;
            }
        }
        let status = child
            .wait()
            .map_err(|e| format!("`{}` could not be waited for: {e}", self.cli.display()))?;
        if answers.len() < commands.len() {
            return Err(format!(
                "`{}` answered {} of {} commands and ended ({status})",
                self.cli.display(),
                answers.len(),
                commands.len()
            ));
        }
        Ok(answers)
    }
}

/// The files `gamecraft-cli` is built from in `workspace`, and the newest of them with its
/// time: the workspace's `Cargo.toml`, `Cargo.lock`, cargo's and the toolchain's files, every
/// crate's manifest and `src/`, the CLI's own, and the two guides its MCP server embeds
/// (`docs/agent.md`, `docs/guide/game-master.md`). Tests, examples and other documents are
/// not: cargo builds the CLI again without them, so a binary older than one of those is
/// still the tree's. `None` for a workspace without any of them.
fn newest_source(workspace: &Path) -> Option<(PathBuf, SystemTime)> {
    let mut files = Vec::new();
    for rel in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain",
        "rust-toolchain.toml",
        "docs/agent.md",
        "docs/guide/game-master.md",
    ] {
        files.push(workspace.join(rel));
    }
    tree(&workspace.join(".cargo"), &mut files);
    // The CLI's manifest, its build script and its `src/`: not its `tests/`, which cargo
    // builds the binary without.
    let cli = workspace.join("apps/gamecraft-cli");
    for rel in ["Cargo.toml", "build.rs"] {
        files.push(cli.join(rel));
    }
    tree(&cli.join("src"), &mut files);
    if let Ok(crates) = std::fs::read_dir(workspace.join("crates")) {
        for crate_ in crates.flatten() {
            let dir = crate_.path();
            files.push(dir.join("Cargo.toml"));
            tree(&dir.join("src"), &mut files);
        }
    }
    files
        .into_iter()
        .filter(|path| path.is_file())
        .filter_map(|path| {
            let at = std::fs::metadata(&path).ok()?.modified().ok()?;
            Some((path, at))
        })
        .max_by_key(|(_, at)| *at)
}

/// Every file under `dir`, whatever its depth.
fn tree(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            tree(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// A text field of a JSON answer; the error names the command and the field.
pub fn text_of(answer: &Value, command: &str, field: &str) -> Result<String, String> {
    answer
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("`{command}` answered no `{field}`: {answer}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder of its own under the temporary folder, removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("xtask-export-engine-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Writes a text file, with the folders it needs.
    fn put(root: &Path, relative: &str, text: &str) -> PathBuf {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// Sets a file's modification time.
    fn at(path: &Path, when: SystemTime) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    /// Whether `missing` is a binary older than the tree.
    fn stale(missing: &Missing) -> bool {
        matches!(missing, Missing::Stale { .. })
    }

    #[test]
    fn a_missing_binary_says_how_it_is_built() {
        let err = Engine::find(
            Path::new("/nowhere/at/all"),
            "release",
            Path::new("/nowhere"),
        )
        .unwrap_err();
        assert_eq!(
            err,
            Missing::NotBuilt(
                PathBuf::from("/nowhere/at/all/release")
                    .join(program("gamecraft-cli", cfg!(windows)))
            )
        );
        assert!(err.to_string().contains("gamecraft-cli"), "{err}");
        assert!(
            err.to_string()
                .contains("cargo build --locked --release -p gamecraft-cli"),
            "{err}"
        );
        assert!(text_of(&json!({"world": "v"}), "project.open", "world").unwrap() == "v");
        assert!(
            text_of(&json!({}), "project.open", "world")
                .unwrap_err()
                .contains("`project.open` answered no `world`")
        );
        assert_eq!(ago(Duration::from_secs(45)), "45 s");
        assert_eq!(ago(Duration::from_secs(3600)), "1 h");
        assert_eq!(ago(Duration::from_secs(3 * 86400)), "3 d");
    }

    #[test]
    fn a_cli_older_than_the_tree_is_refused_naming_the_binary_the_file_and_the_build() {
        let temp = Temp::new("stale");
        let workspace = temp.path().join("ws");
        let target = temp.path().join("target");
        let source = put(&workspace, "crates/c/src/lib.rs", "pub fn f() {}");
        put(
            &workspace,
            "crates/c/tests/it.rs",
            "// a test: not built into the CLI",
        );
        put(&workspace, "examples/g/world.gamecraft", "{}");
        // The binary an hour old, the source of now: another tree's, or before an edit.
        let cli = put(&target, "debug/gamecraft-cli", "#!/bin/sh\nexit 1\n");
        let now = SystemTime::now();
        at(&cli, now - Duration::from_secs(3600));
        at(&source, now);
        at(&workspace.join("crates/c/tests/it.rs"), now);
        at(&workspace.join("examples/g/world.gamecraft"), now);
        let err = Engine::find(&target, "debug", &workspace).unwrap_err();
        assert!(stale(&err), "{err}");
        let text = err.to_string();
        assert!(text.contains("target/debug/gamecraft-cli"), "{text}");
        assert!(text.contains("crates/c/src/lib.rs"), "{text}");
        assert!(text.contains("1 h before"), "{text}");
        assert!(
            text.contains("cargo build --locked -p gamecraft-cli"),
            "{text}"
        );
        // The release folder's is older still: it is refused, and the debug one with it.
        let release = put(&target, "release/gamecraft-cli", "#!/bin/sh\nexit 1\n");
        at(&release, now - Duration::from_secs(7200));
        let both = Engine::latest(&target, &workspace).unwrap_err();
        assert!(both.to_string().contains("release/gamecraft-cli"), "{both}");
        // The debug one built again (now, after the source): it is taken, release or not.
        at(&cli, now + Duration::from_secs(1));
        let engine = Engine::latest(&target, &workspace).unwrap().unwrap();
        assert!(engine.cli.ends_with("debug/gamecraft-cli"));
        // Release built too: the release one is the one an export takes.
        at(&release, now + Duration::from_secs(2));
        let engine = Engine::latest(&target, &workspace).unwrap().unwrap();
        assert!(engine.cli.ends_with("release/gamecraft-cli"));
        // A test file or an example newer than the binary does not make it stale: cargo
        // builds the CLI again without them (the CLI's own tests too: found when an export
        // was refused after a test of `apps/gamecraft-cli/tests` was edited).
        for rel in [
            "crates/c/tests/it.rs",
            "examples/g/world.gamecraft",
            "apps/gamecraft-cli/tests/it.rs",
        ] {
            let file = put(&workspace, rel, "// a test: not built into the CLI");
            at(&file, now + Duration::from_secs(3600));
            assert!(
                Engine::find(&target, "release", &workspace).is_ok(),
                "{rel} made the binary stale"
            );
        }
        // A source does.
        at(&source, now + Duration::from_secs(7200));
        assert!(stale(
            &Engine::find(&target, "release", &workspace).unwrap_err()
        ));
        // The manifest, the lock file and the guides the MCP server embeds count too.
        for rel in [
            "Cargo.toml",
            "Cargo.lock",
            "docs/agent.md",
            "docs/guide/game-master.md",
            "apps/gamecraft-cli/src/main.rs",
        ] {
            let file = put(&workspace, rel, "x");
            at(&file, now + Duration::from_secs(10800));
            assert!(
                stale(&Engine::find(&target, "release", &workspace).unwrap_err()),
                "{rel}"
            );
            at(&file, now);
        }
        // Neither built: nothing, and no error.
        let empty = temp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(Engine::latest(&empty, &workspace).unwrap().is_none());
        // No debug one and a stale release one: refused, saying so.
        std::fs::remove_file(&cli).unwrap();
        at(&release, now - Duration::from_secs(10));
        assert!(stale(&Engine::latest(&target, &workspace).unwrap_err()));
    }

    /// On Windows a program of a build is `gamecraft-cli.exe`; the export runs there on a
    /// runner of the release (docs/releasing.md, *The games of a release*).
    #[test]
    fn on_windows_the_cli_is_the_program_with_exe() {
        assert_eq!(program("gamecraft-cli", false), "gamecraft-cli");
        assert_eq!(program("gamecraft-cli", true), "gamecraft-cli.exe");
        let temp = Temp::new("exe");
        let target = temp.path().join("target");
        let workspace = temp.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        put(&target, "release/gamecraft-cli.exe", "#!/bin/sh\nexit 1\n");
        assert!(matches!(
            Engine::find_named(&target, "release", &workspace, false),
            Err(Missing::NotBuilt(_))
        ));
        assert!(Engine::find_named(&target, "release", &workspace, true).is_ok());
        assert!(
            Engine::find(&target, "release", &workspace).is_ok() == cfg!(windows),
            "find names the program as this system does"
        );
    }
}
