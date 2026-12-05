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

/// `gamecraft-cli` of a build of this workspace.
#[derive(Debug, Clone)]
pub struct Engine {
    cli: PathBuf,
}

impl Engine {
    /// The `gamecraft-cli` of the target directory's `profile` folder (`release` is what
    /// `cargo xtask export` builds, `debug` what the tests find); the error says how it is
    /// built.
    pub fn find(target: &Path, profile: &str) -> Result<Engine, String> {
        let cli = target.join(profile).join("gamecraft-cli");
        if cli.is_file() {
            Ok(Engine { cli })
        } else {
            Err(format!(
                "`{}` is not there. Build it first, with `cargo build --locked --release -p \
                 gamecraft-cli -p gamecraft` in this workspace.",
                cli.display()
            ))
        }
    }

    /// The `gamecraft-cli` of the target directory that was built last: the release one, the
    /// debug one, whichever is newer (the release one when they are the same age); the error
    /// of [`Self::find`] when there is none. A list of games is checked with it, so a warm
    /// target directory with a release CLI older than its sources does not refuse a field the
    /// debug CLI of the same tree knows.
    pub fn newest(target: &Path) -> Result<Engine, String> {
        let release = target.join("release").join("gamecraft-cli");
        let debug = target.join("debug").join("gamecraft-cli");
        let age = |path: &Path| {
            std::fs::metadata(path)
                .and_then(|m| m.modified())
                .map_err(|e| e.to_string())
        };
        match (age(&release), age(&debug)) {
            (Ok(release_at), Ok(debug_at)) if debug_at > release_at => Ok(Engine { cli: debug }),
            (Ok(_), _) => Ok(Engine { cli: release }),
            (Err(_), Ok(_)) => Ok(Engine { cli: debug }),
            (Err(release_missing), Err(debug_missing)) => Err(format!(
                "neither `{}` nor `{}` is there ({}; {})",
                release.display(),
                debug.display(),
                release_missing,
                debug_missing
            )),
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

    #[test]
    fn the_cli_built_last_is_the_one_a_list_asks() {
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("xtask-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let release = dir.join("release/gamecraft-cli");
        let debug = dir.join("debug/gamecraft-cli");
        std::fs::create_dir_all(release.parent().unwrap()).unwrap();
        std::fs::create_dir_all(debug.parent().unwrap()).unwrap();
        let write = |path: &Path, secs: u64| {
            let file = std::fs::File::create(path).unwrap();
            file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap();
        };
        // A warm target with a release CLI older than the debug one the tests built: the debug
        // one answers, so a field only the newer tree knows is not refused.
        write(&release, 1_000);
        write(&debug, 2_000);
        assert!(matches!(Engine::newest(&dir), Ok(Engine { ref cli }) if cli == &debug));
        write(&release, 3_000);
        assert!(matches!(Engine::newest(&dir), Ok(Engine { ref cli }) if cli == &release));
        std::fs::remove_file(&debug).unwrap();
        assert!(matches!(Engine::newest(&dir), Ok(Engine { ref cli }) if cli == &release));
        std::fs::remove_file(&release).unwrap();
        let err = Engine::newest(&dir).unwrap_err();
        assert!(err.contains("release") && err.contains("debug"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_binary_says_how_it_is_built() {
        let err = Engine::find(Path::new("/nowhere/at/all"), "release").unwrap_err();
        assert!(err.contains("gamecraft-cli"), "{err}");
        assert!(
            err.contains("cargo build --locked --release -p gamecraft-cli"),
            "{err}"
        );
        assert!(text_of(&json!({"world": "v"}), "project.open", "world").unwrap() == "v");
        assert!(
            text_of(&json!({}), "project.open", "world")
                .unwrap_err()
                .contains("`project.open` answered no `world`")
        );
    }
}
