//! Where a save of the running game lies (`docs/design/save.md`, *The save root*): one folder
//! for every relative `path` of `sim.save`, `sim.load` and `sim.saves`, whichever host asks
//! (`decisions.md`, 2026-12-06). It is the open project's `saves/<world>/`; for what is not a
//! project a folder of the user's data for the open world (a world file's, a document's without
//! a source), and an exported game's under its id, which the host names itself because its
//! bundle may not be written ([`Host::set_save_root`]). An absolute path is where it was: inside
//! the read or write root of a host that has one ([`crate::files::resolve`]). Not in the
//! browser: the page keeps its saves in its local storage.

use crate::files::Direction;
use crate::host::Host;
use gamecraft_engine::CommandSpec;
use serde_json::{Value, json};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// The folder of a project's saves, under the project's own folder: one folder in it per world.
pub const PROJECT_SAVES: &str = "saves";

/// The saves of what is not a project, under the user's data folder: `<data>/gamecraft/saves/`.
pub const USER_SAVES: [&str; 2] = ["gamecraft", "saves"];

/// Under [`USER_SAVES`], the folder of the saves of a world file or of a document without a
/// source: one per world, by its key ([`key`]).
pub const WORLD_SAVES: &str = "worlds";

/// Under [`USER_SAVES`], the folder of an exported game's saves: one per game, by its id.
pub const GAME_SAVES: &str = "games";

/// The window's quick save in the save root (F5 writes it, F9 reads it).
pub const QUICK_SAVE: &str = "quick-save.json";

/// FNV-1a's offset basis and prime, 64 bits: what [`key`] mixes a world's identity with.
const KEY_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const KEY_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Written into a project's `saves/` when the engine makes it: saves of play are the player's,
/// never a pack's files (a world file's cooked cache does the same).
const IGNORE: &str = "# Saves of play (checkpoints of a running game): never commit.\n*\n";

/// How deep below the save root [`list`] looks, and how many files it names at most.
const LIST_DEPTH: usize = 16;
const LIST_FILES: usize = 4096;

/// The user's data folder: `XDG_DATA_HOME` when it names an absolute path, else
/// `$HOME/.local/share` (Windows: `%LOCALAPPDATA%`); `None` when neither is set.
#[cfg(all(not(target_arch = "wasm32"), not(windows)))]
pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
        let path = PathBuf::from(dir);
        if path.is_absolute() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".local").join("share"))
}

/// The user's data folder on Windows: `%LOCALAPPDATA%`; `None` when it is not set or relative.
#[cfg(all(not(target_arch = "wasm32"), windows))]
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The identity of a world in the user's data folder: 16 hex digits of FNV-1a over `parts`, a
/// separator after each, so that no two lists of parts give the same key. A folder's name,
/// never hashed state: it only has to come out the same on every run and every platform.
pub fn key(parts: &[&str]) -> String {
    fn mix(hash: &mut u64, b: u8) {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(KEY_PRIME);
    }
    let mut hash = KEY_OFFSET;
    for part in parts {
        for &b in part.as_bytes() {
            mix(&mut hash, b);
        }
        mix(&mut hash, 0x1f);
    }
    format!("{hash:016x}")
}

/// The save root of a world that is not a project's: `<data>/gamecraft/saves/worlds/<key>/`.
pub fn user_root(data: &Path, key: &str) -> PathBuf {
    USER_SAVES
        .iter()
        .fold(data.to_path_buf(), |path, part| path.join(part))
        .join(WORLD_SAVES)
        .join(key)
}

/// The save root of an exported game's world: `<data>/gamecraft/saves/games/<id>/<world>/`.
pub fn game_root(data: &Path, id: &str, world: &str) -> PathBuf {
    USER_SAVES
        .iter()
        .fold(data.to_path_buf(), |path, part| path.join(part))
        .join(GAME_SAVES)
        .join(id)
        .join(world)
}

impl Host {
    /// The identity of the open world in the user's data folder ([`key`]): the project's root
    /// pack and its world, the file's path, else the document's name and seed.
    pub fn save_key(&self) -> String {
        if let Some((project, _)) = self.project() {
            return key(&["project", project.root(), project.world()]);
        }
        if let Some(path) = self.path() {
            return key(&["file", &path.to_string_lossy()]);
        }
        let document = self.session.document();
        key(&["document", &document.name, &document.seed.to_string()])
    }

    /// The folder a relative `path` of `sim.save`, `sim.load` and `sim.saves` lies in: the one
    /// the host named ([`Self::set_save_root`]), else the open project's `saves/<world>/`, else
    /// `gamecraft/saves/worlds/<key>/` under the user's data folder ([`Self::save_key`],
    /// [`data_dir`]). `None` without a user's data folder and without a project.
    pub fn save_root(&self) -> Option<PathBuf> {
        self.save_folder().map(|(root, _)| root)
    }

    /// [`Self::save_root`] and whether it is the open project's own.
    pub(crate) fn save_folder(&self) -> Option<(PathBuf, bool)> {
        if let Some(root) = &self.save_root {
            return Some((root.clone(), false));
        }
        if let Some((project, dir)) = self.project() {
            return Some((dir.join(PROJECT_SAVES).join(project.world()), true));
        }
        let data = self.data_dir.clone().or_else(data_dir)?;
        Some((user_root(&data, &self.save_key()), false))
    }

    /// Names the save root from now on ([`Self::save_root`]): an exported game's window puts it
    /// under the user's data folder by the game's id ([`game_root`]), because the bundle the
    /// window was started from may not be written (an AppImage is mounted read-only, a zip may
    /// sit where the player may not write). `None` goes back to the rule of what is open.
    pub fn set_save_root(&mut self, root: Option<PathBuf>) {
        self.save_root = root;
    }

    /// The user's data folder from now on ([`Self::save_root`]): the platform's own unless a
    /// host names one (a test, a portable install).
    pub fn set_data_dir(&mut self, dir: PathBuf) {
        self.data_dir = Some(dir);
    }
}

/// The command `sim.saves`, in the shape of the engine's specs.
pub(crate) fn saves_spec() -> CommandSpec {
    crate::commands::host_spec(
        "sim.saves",
        "List Saves",
        "Lists the saves in the save root: the folder every relative `path` of sim.save and \
         sim.load lies in (the open project's `saves/<world>/`, else a folder of the user's data \
         for the open world; an exported game's under its pack's id), each by its path in it, \
         its size and when it was last written. The files are not read: what a save holds says \
         sim.load. Nothing changes. Native only: the browser keeps its saves in local storage.",
        vec![],
        "{root, saves: [{path, bytes, modified_s}]}",
        json!({}),
    )
}

impl Host {
    /// `sim.saves`: the save root and the `.json` files below it.
    pub(crate) fn sim_saves(&self) -> Value {
        let Some(root) = self.save_root() else {
            return json!({"root": null, "saves": []});
        };
        json!({"root": root, "saves": list(&root)})
    }
}

/// The saves under `root`: every `.json` file below it, by its path relative to the root with
/// `/`, its size in bytes and when it was last written (seconds since the epoch), sorted by
/// path. Nothing is read. A folder that cannot be looked into is empty; the walk stops at
/// [`LIST_DEPTH`] folders deep and names [`LIST_FILES`] files.
pub(crate) fn list(root: &Path) -> Vec<Value> {
    fn walk(root: &Path, folder: &Path, depth: usize, out: &mut Vec<(String, Value)>) {
        if depth > LIST_DEPTH || out.len() >= LIST_FILES {
            return;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            if out.len() >= LIST_FILES {
                return;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                walk(root, &path, depth + 1, out);
            } else if kind.is_file()
                && path.extension().and_then(|e| e.to_str()) == Some("json")
                && let Some(relative) = path.strip_prefix(root).ok()
            {
                let shown = relative
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                let meta = entry.metadata().ok();
                out.push((
                    shown.clone(),
                    json!({
                        "path": shown,
                        "bytes": meta.as_ref().map(|m| m.len()),
                        "modified_s": meta.as_ref().and_then(|m| m.modified().ok()).and_then(
                            |t| t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs_f64()),
                        ),
                    }),
                ));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, 0, &mut found);
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.into_iter().map(|(_, save)| save).collect()
}

/// Makes the save root `root` for a write: its folders, and in a project's a `.gitignore` that
/// keeps saves of play out of the pack's repository (best effort: a folder that cannot take the
/// file still takes saves).
fn make_root(root: &Path, project: bool) -> Result<(), String> {
    fs::create_dir_all(root)
        .map_err(|e| format!("the save root `{}` cannot be made: {e}", root.display()))?;
    if project
        && let Some(ignore) = root.parent().map(|saves| saves.join(".gitignore"))
        && !ignore.exists()
    {
        let _ = fs::write(&ignore, IGNORE);
    }
    Ok(())
}

/// Where `given` is on disk for a save ([`Direction`]): a relative path in the save root
/// ([`Host::save_root`]; its folders are made for a write, for a read they must be there), an
/// absolute path where it always was, inside the read or write root of a host that has one
/// ([`crate::files::resolve`]). Refused, each with a sentence that names `path`: an empty path,
/// `..` (it would leave the root), another extension than `.json`, a folder or a save that is
/// not there to read from, a link that leads out of the root.
pub(crate) fn resolve(host: &Host, given: &str, direction: Direction) -> Result<PathBuf, String> {
    let path = Path::new(given);
    if given.trim().is_empty() {
        return Err("`path` is empty; give the name of a .json file in the save root".to_owned());
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "`path` is `{given}`: `..` is not allowed in a save's path{}",
            host.save_root().map_or_else(String::new, |root| format!(
                "; it would leave the save root `{}`",
                root.display()
            ))
        ));
    }
    if path.extension().and_then(|e| e.to_str()) != Some("json") {
        return Err(format!("`path` is `{given}`: a save is a .json file"));
    }
    if path.is_absolute() {
        return crate::files::resolve(&host.access, given, direction, "json")
            .map_err(|why| format!("`path`: {why}"));
    }
    let Some((root, project)) = host.save_folder() else {
        return Err(format!(
            "`path` is `{given}`, a relative path, and this host has no save root (no user data \
             folder is known); give an absolute path"
        ));
    };
    let (Some(name), Some(parent)) = (path.file_name(), path.parent()) else {
        return Err(format!("`path` is `{given}`: it names no file"));
    };
    let folder = root.join(parent);
    if direction == Direction::Write {
        make_root(&root, project)?;
        fs::create_dir_all(&folder).map_err(|e| {
            format!(
                "`path` is `{given}`: the folder `{}` cannot be made: {e}",
                folder.display()
            )
        })?;
    }
    let real_root = fs::canonicalize(&root).map_err(|_| {
        format!(
            "`path` is `{given}`: nothing was saved in `{}` yet, there is no such folder",
            root.display()
        )
    })?;
    let real_parent = fs::canonicalize(&folder).map_err(|_| {
        format!(
            "`path` is `{given}`: the save root `{}` has no folder `{}`",
            root.display(),
            parent.display()
        )
    })?;
    let outside = || {
        format!(
            "`path` is `{given}`: a link leads out of the save root `{}`",
            root.display()
        )
    };
    if !real_parent.starts_with(&real_root) {
        return Err(outside());
    }
    let target = real_parent.join(name);
    // A link at the file itself is followed, and must stay inside the root.
    let placed = match fs::symlink_metadata(&target) {
        Ok(meta) if meta.file_type().is_symlink() => {
            let real = fs::canonicalize(&target).map_err(|_| {
                format!(
                    "`path` is `{given}`: a link in the save root `{}` that cannot be followed",
                    root.display()
                )
            })?;
            if !real.starts_with(&real_root) {
                return Err(outside());
            }
            real
        }
        _ => target,
    };
    if direction == Direction::Read && fs::metadata(&placed).is_err() {
        return Err(format!(
            "`path` is `{given}`: there is no such save in `{}`",
            root.display()
        ));
    }
    Ok(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key is 16 hex digits, the same for the same parts on every run, and another for parts
    /// split another way.
    #[test]
    fn a_key_is_stable_and_tells_lists_apart() {
        assert_eq!(key(&["file", "/w/a.gamecraft"]).len(), 16);
        assert_eq!(
            key(&["file", "/w/a.gamecraft"]),
            key(&["file", "/w/a.gamecraft"])
        );
        assert_ne!(key(&["ab", "c"]), key(&["a", "bc"]));
        assert_eq!(key(&[]), "cbf29ce484222325");
        assert_eq!(
            user_root(Path::new("/d"), "k"),
            Path::new("/d/gamecraft/saves/worlds/k")
        );
        assert_eq!(
            game_root(Path::new("/d"), "g", "v"),
            Path::new("/d/gamecraft/saves/games/g/v")
        );
    }
}
