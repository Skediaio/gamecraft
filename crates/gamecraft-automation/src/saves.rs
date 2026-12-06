//! A game's saves: where a host keeps them (`docs/design/save.md`). One folder, the **save
//! root**, holds every save of the running game, whichever door it comes through. `sim.save`
//! with a `slot` writes `<slot>.json` there and `sim.load` with one reads it, as a menu's Save
//! and Load buttons ask through their `command` (`docs/design/ui.md`); a relative `path` of
//! `sim.save` and `sim.load` lies in the same folder; `sim.saves` names the folder and lists
//! the slots, and a menu's `saves` item shows the list to pick from (`decisions.md`,
//! 2026-12-06).
//!
//! The save root is the open project's `saves/<world>/`; for what is not a project a folder
//! of the user's data for the open world (a world file's, a document's without a source), and
//! an exported game's under its id, which the host names itself because its bundle may not be
//! written ([`Host::set_save_root`]). An absolute path is where it was: inside the read or
//! write root of a host that has one ([`crate::files::resolve`]). Not in the browser: the page
//! keeps its saves in its local storage.
//!
//! A slot is a plain name (`1`, `quick`). The store is behind [`SaveSlots`]: a native host
//! keeps a folder of `<slot>.json` files in its save root ([`FolderSlots`]), the window's page
//! fills the same door with its local storage (`apps/gamecraft/src/game/quick_save.rs`), and a
//! host that keeps none refuses `slot` by name and takes `path` instead.

#[cfg(not(target_arch = "wasm32"))]
use crate::files::Direction;
use crate::host::Host;
use gamecraft_engine::CommandSpec;
use gamecraft_project::is_plain_name;
use gamecraft_project::menu::SaveRow;
use serde_json::{Value, json};
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Component, Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

/// Most saves a host lists (and so keeps track of) in a game's slots.
pub const MAX_SAVES: usize = 64;

/// Where a host keeps a game's saves by slot.
pub trait SaveSlots {
    /// The slots that hold a save a checkpoint reads as, newest first (at most [`MAX_SAVES`]).
    /// A file that is not a save is left out.
    fn list(&self) -> Result<Vec<SaveRow>, String>;
    /// The checkpoint of `slot`; `None` when the slot holds none.
    fn read(&self, slot: &str) -> Result<Option<Value>, String>;
    /// Writes the checkpoint of `slot`, replacing what it held.
    fn write(&self, slot: &str, save: &Value) -> Result<(), String>;
    /// The folder the slots are files of, where there is one (a native host's): what
    /// `sim.saves` says as the save root; `None` for a store that is no folder.
    fn folder(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// Whether `slot` is a slot's name; the error says what a name is.
pub fn check_slot(slot: &str) -> Result<(), String> {
    if is_plain_name(slot) {
        return Ok(());
    }
    let shown: String = slot.chars().take(40).collect();
    Err(format!(
        "`slot` is {shown:?}; it is a slot's name: 1 to 64 ASCII letters, digits, `-` and `_`, \
         like \"1\""
    ))
}

/// What a checkpoint says of itself for a list: its tick, its game time and its hash. `None`
/// for a value that is no checkpoint.
pub fn save_row(slot: &str, save: &Value, saved_at: Option<i64>) -> Option<SaveRow> {
    let object = save.as_object()?;
    // The version key says the version and comes first; a file without it is version 1
    // (`docs/design/formats.md`), and anything else there is no checkpoint.
    if object
        .get("gamecraft_save")
        .is_some_and(|version| !version.is_u64())
    {
        return None;
    }
    if !object.get("journal").is_some_and(Value::is_object) {
        return None;
    }
    let tick = save.get("tick").and_then(Value::as_u64)?;
    let hash = save
        .get("hash")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let time_s = save
        .get("time_s")
        .and_then(Value::as_f64)
        .filter(|t| t.is_finite())
        .unwrap_or(0.0);
    Some(SaveRow {
        slot: slot.to_string(),
        tick,
        time_s,
        hash,
        saved_at,
    })
}

/// The command `sim.saves`, in the shape of the engine's specs.
pub(crate) fn saves_spec() -> CommandSpec {
    crate::commands::host_spec(
        "sim.saves",
        "List Saves",
        "The save root of this host (the folder every save of the running game lies in: the \
         open project's `saves/<world>/`, else a folder of the user's data for the open world; \
         null in the browser, which keeps its saves in local storage) and the slots that hold \
         a save there, the latest written first (at most 64): what sim.save with a slot wrote, \
         as a menu's saves item lists them to pick from. A file of a slot that is no \
         checkpoint is left out. A host that keeps no saves (no store and no save root) \
         answers an empty list. The document does not change.",
        vec![],
        "{root, saves: [{slot, tick, time_s, hash, saved_at}]}",
        json!({}),
    )
}

impl Host {
    /// `sim.saves`: the save root, and the slots that hold a save in it, newest first.
    /// `sim.saves`: the save root, and the slots that hold a save in it, newest first. The
    /// root is the folder of the store the host was given where it has one, else the host's
    /// save root ([`Self::save_root`]); null when neither is known (a page's local storage).
    pub(crate) fn sim_saves(&self) -> Result<Value, String> {
        #[cfg(not(target_arch = "wasm32"))]
        let root = match self.saves.as_deref() {
            Some(slots) => slots.folder(),
            None => self.save_root(),
        };
        #[cfg(target_arch = "wasm32")]
        let root = self.saves.as_deref().and_then(|slots| slots.folder());
        let root = root.map_or(Value::Null, |root| json!(root));
        self.listed()
            .map(|saves| json!({"root": root, "saves": saves}))
    }
}

/// A save [`MemorySlots`] keeps: its checkpoint, the count of its writing (the list is newest
/// first by it) and when that was, where there is a clock.
type KeptSave = (String, Value, u64, Option<i64>);

/// What [`MemorySlots`] keeps.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    saves: Vec<KeptSave>,
    next: u64,
}

/// The slots of a host that keeps them in memory only: a window before it keeps the player's
/// files (a test's), a game made headless. Nothing outlives the host. When a save was written
/// is the clock's where there is one (a native host); `None` in the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemorySlots {
    kept: RefCell<Kept>,
}

impl MemorySlots {
    /// No save.
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn now() -> Option<i64> {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    }

    #[cfg(target_arch = "wasm32")]
    fn now() -> Option<i64> {
        None
    }
}

impl SaveSlots for MemorySlots {
    fn list(&self) -> Result<Vec<SaveRow>, String> {
        let mut saves = self.kept.borrow().saves.clone();
        // The latest written first.
        saves.sort_by_key(|(_, _, written, _)| std::cmp::Reverse(*written));
        saves.truncate(MAX_SAVES);
        Ok(saves
            .iter()
            .filter_map(|(slot, save, _, saved_at)| save_row(slot, save, *saved_at))
            .collect())
    }

    fn read(&self, slot: &str) -> Result<Option<Value>, String> {
        check_slot(slot)?;
        Ok(self
            .kept
            .borrow()
            .saves
            .iter()
            .find(|(name, _, _, _)| name == slot)
            .map(|(_, save, _, _)| save.clone()))
    }

    fn write(&self, slot: &str, save: &Value) -> Result<(), String> {
        check_slot(slot)?;
        let mut kept = self.kept.borrow_mut();
        let count = kept.next;
        kept.next = count.wrapping_add(1).max(1);
        match kept.saves.iter_mut().find(|(name, _, _, _)| name == slot) {
            Some((_, old, written, saved_at)) => {
                *old = save.clone();
                *written = count;
                *saved_at = Self::now();
            }
            None => {
                if kept.saves.len() >= MAX_SAVES {
                    return Err(format!(
                        "the slot `{slot}` cannot be written: this host keeps at most \
                         {MAX_SAVES} saves in memory"
                    ));
                }
                kept.saves
                    .push((slot.to_string(), save.clone(), count, Self::now()));
            }
        }
        Ok(())
    }
}

/// A store behind a reference is the store: a host hands out its own.
impl<T: SaveSlots + ?Sized> SaveSlots for &T {
    fn list(&self) -> Result<Vec<SaveRow>, String> {
        (**self).list()
    }
    fn read(&self, slot: &str) -> Result<Option<Value>, String> {
        (**self).read(slot)
    }
    fn write(&self, slot: &str, save: &Value) -> Result<(), String> {
        (**self).write(slot, save)
    }
}

// ------------------------------------------------------------------------ the save root
//
// A native host's folder: where a save lies, whichever door it comes through.

/// The folder of a project's saves, under the project's own folder: one folder in it per world.
#[cfg(not(target_arch = "wasm32"))]
pub const PROJECT_SAVES: &str = "saves";

/// The saves of what is not a project, under the user's data folder: `<data>/gamecraft/saves/`.
#[cfg(not(target_arch = "wasm32"))]
pub const USER_SAVES: [&str; 2] = ["gamecraft", "saves"];

/// Under [`USER_SAVES`], the folder of the saves of a world file or of a document without a
/// source: one per world, by its key ([`key`]).
#[cfg(not(target_arch = "wasm32"))]
pub const WORLD_SAVES: &str = "worlds";

/// Under [`USER_SAVES`], the folder of an exported game's saves: one per game, by its id.
#[cfg(not(target_arch = "wasm32"))]
pub const GAME_SAVES: &str = "games";

/// FNV-1a's offset basis and prime, 64 bits: what [`key`] mixes a world's identity with.
#[cfg(not(target_arch = "wasm32"))]
const KEY_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
#[cfg(not(target_arch = "wasm32"))]
const KEY_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Written into a project's `saves/` when the engine makes it: saves of play are the player's,
/// never a pack's files (a world file's cooked cache does the same).
#[cfg(not(target_arch = "wasm32"))]
const IGNORE: &str = "# Saves of play (checkpoints of a running game): never commit.\n*\n";

/// The user's data folder: `XDG_DATA_HOME` when it names an absolute path, else
/// `$HOME/.local/share` (Windows: `%LOCALAPPDATA%`); `None` when neither is set. Saves are
/// data, not settings: they lie here, not in the configuration folder (`decisions.md`,
/// 2026-12-06).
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
#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(not(target_arch = "wasm32"))]
pub fn user_root(data: &Path, key: &str) -> PathBuf {
    USER_SAVES
        .iter()
        .fold(data.to_path_buf(), |path, part| path.join(part))
        .join(WORLD_SAVES)
        .join(key)
}

/// The save root of an exported game's world: `<data>/gamecraft/saves/games/<id>/<world>/`.
#[cfg(not(target_arch = "wasm32"))]
pub fn game_root(data: &Path, id: &str, world: &str) -> PathBuf {
    USER_SAVES
        .iter()
        .fold(data.to_path_buf(), |path, part| path.join(part))
        .join(GAME_SAVES)
        .join(id)
        .join(world)
}

#[cfg(not(target_arch = "wasm32"))]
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

    /// The folder every save of the running game lies in: the one the host named
    /// ([`Self::set_save_root`]), else the open project's `saves/<world>/`, else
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

    /// Makes the save root for a write: its folders, and in a project's a `.gitignore` that
    /// keeps saves of play out of the pack's repository. For the store the host keeps by
    /// itself; a store it was given makes its own.
    pub(crate) fn make_save_root(&self) -> Result<(), String> {
        match self.save_folder() {
            Some((root, project)) => make_root(&root, project),
            None => Ok(()),
        }
    }
}

/// Makes the save root `root` for a write: its folders, and in a project's a `.gitignore` that
/// keeps saves of play out of the pack's repository (best effort: a folder that cannot take the
/// file still takes saves).
#[cfg(not(target_arch = "wasm32"))]
fn make_root(root: &Path, project: bool) -> Result<(), String> {
    std::fs::create_dir_all(root)
        .map_err(|e| format!("the save root `{}` cannot be made: {e}", root.display()))?;
    if project
        && let Some(ignore) = root.parent().map(|saves| saves.join(".gitignore"))
        && !ignore.exists()
    {
        let _ = std::fs::write(&ignore, IGNORE);
    }
    Ok(())
}

/// Where the file `target` of the folder `root` really is: the file itself, or what it leads to
/// when a link sits in its place, which must stay inside `root`. A file not written yet is
/// itself; the error says what is wrong with the link.
#[cfg(not(target_arch = "wasm32"))]
fn followed(root: &Path, target: &Path) -> Result<PathBuf, String> {
    let Ok(meta) = std::fs::symlink_metadata(target) else {
        return Ok(target.to_path_buf());
    };
    if !meta.file_type().is_symlink() {
        return Ok(target.to_path_buf());
    }
    let real = std::fs::canonicalize(target).map_err(|_| {
        format!(
            "a link in the save root `{}` cannot be followed",
            root.display()
        )
    })?;
    if !std::fs::canonicalize(root).is_ok_and(|real_root| real.starts_with(&real_root)) {
        return Err(format!(
            "a link leads out of the save root `{}`",
            root.display()
        ));
    }
    Ok(real)
}

/// Where `given` is on disk for a save ([`Direction`]): a relative path in the save root
/// ([`Host::save_root`]; its folders are made for a write, for a read they must be there), an
/// absolute path where it always was, inside the read or write root of a host that has one
/// ([`crate::files::resolve`]). Refused, each with a sentence that names `path`: an empty path,
/// `..` (it would leave the root), another extension than `.json`, a folder or a save that is
/// not there to read from, a link that leads out of the root.
#[cfg(not(target_arch = "wasm32"))]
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
        std::fs::create_dir_all(&folder).map_err(|e| {
            format!(
                "`path` is `{given}`: the folder `{}` cannot be made: {e}",
                folder.display()
            )
        })?;
    }
    let real_root = std::fs::canonicalize(&root).map_err(|_| {
        format!(
            "`path` is `{given}`: nothing was saved in `{}` yet, there is no such folder",
            root.display()
        )
    })?;
    let real_parent = std::fs::canonicalize(&folder).map_err(|_| {
        format!(
            "`path` is `{given}`: the save root `{}` has no folder `{}`",
            root.display(),
            parent.display()
        )
    })?;
    if !real_parent.starts_with(&real_root) {
        return Err(format!(
            "`path` is `{given}`: a link leads out of the save root `{}`",
            root.display()
        ));
    }
    // A link at the file itself is followed, and must stay inside the root.
    let placed = followed(&root, &real_parent.join(name))
        .map_err(|why| format!("`path` is `{given}`: {why}"))?;
    if direction == Direction::Read && std::fs::metadata(&placed).is_err() {
        return Err(format!(
            "`path` is `{given}`: there is no such save in `{}`",
            root.display()
        ));
    }
    Ok(placed)
}

/// The slots of a folder, `<slot>.json` a file each (a native host): the host's save root
/// ([`Host::save_root`]), which the window keeps too, or a folder an embedder hands over.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSlots {
    dir: PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl FolderSlots {
    /// The slots of the folder `dir`, made when a save is first written.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        FolderSlots { dir: dir.into() }
    }

    /// The folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of `slot`: a plain name, so never a path; a link in its place is followed and
    /// must stay inside the folder. The error names `slot`.
    fn path_of(&self, slot: &str) -> Result<PathBuf, String> {
        check_slot(slot)?;
        followed(&self.dir, &self.dir.join(format!("{slot}.json")))
            .map_err(|why| format!("`slot` is \"{slot}\": {why}"))
    }

    /// When the file was written: the file's time itself (the list is newest first by it, to
    /// the nanosecond), and in seconds since the epoch for a row of a menu.
    fn written_at(path: &Path) -> Option<(std::time::SystemTime, i64)> {
        let modified = std::fs::metadata(path).ok()?.modified().ok()?;
        // Before the epoch the duration counts backwards.
        let since = match modified.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            Err(before) => i64::try_from(before.duration().as_secs())
                .map(|secs| -secs)
                .unwrap_or(i64::MIN),
        };
        Some((modified, since))
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SaveSlots for FolderSlots {
    fn folder(&self) -> Option<PathBuf> {
        Some(self.dir.clone())
    }

    fn list(&self) -> Result<Vec<SaveRow>, String> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            // A folder nothing was saved to yet holds no save.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(format!(
                    "the saves folder `{}` cannot be read: {e}",
                    self.dir.display()
                ));
            }
        };
        let mut files: Vec<(std::time::SystemTime, String)> = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("the saves folder cannot be read: {e}"))?;
            let path = entry.path();
            // A link is no slot of its own: it is not listed.
            let is_file = entry.file_type().is_ok_and(|t| t.is_file());
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_file
                || path.extension().and_then(|e| e.to_str()) != Some("json")
                || !is_plain_name(stem)
            {
                continue;
            }
            files.push((
                Self::written_at(&path).map_or(std::time::UNIX_EPOCH, |(modified, _)| modified),
                stem.to_string(),
            ));
        }
        // The newest first, the same time by name.
        files.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut out = Vec::new();
        for (_modified, slot) in files.into_iter().take(MAX_SAVES) {
            let Ok(path) = self.path_of(&slot) else {
                continue;
            };
            let Ok(save) =
                crate::files::read_save_json(&path, crate::host::DEFAULT_MAX_WORLD_BYTES)
            else {
                continue;
            };
            if let Some(row) = save_row(&slot, &save, Self::written_at(&path).map(|(_, secs)| secs))
            {
                out.push(row);
            }
        }
        Ok(out)
    }

    fn read(&self, slot: &str) -> Result<Option<Value>, String> {
        let path = self.path_of(slot)?;
        match std::fs::metadata(&path) {
            Ok(_) => crate::files::read_save_json(&path, crate::host::DEFAULT_MAX_WORLD_BYTES)
                .map(Some)
                .map_err(|why| format!("{why}; the save in slot `{slot}` is broken")),
            // Nothing was saved in the slot.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!(
                "the save in slot `{slot}` cannot be read (`{}`): {e}",
                path.display()
            )),
        }
    }

    fn write(&self, slot: &str, save: &Value) -> Result<(), String> {
        let path = self.path_of(slot)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create the saves folder `{}`: {e}", dir.display()))?;
        }
        crate::files::write_save_json(&path, save, true)
            .map_err(|why| format!("the save in slot `{slot}` cannot be written; {why}"))?;
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    fn save(tick: u64) -> Value {
        json!({
            "gamecraft_save": 1, "tick": tick, "time_s": tick as f64 / 60.0, "hash": "ab",
            "journal": {"gamecraft_journal": 1, "entries": []}
        })
    }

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

    #[test]
    fn a_folder_of_slots_writes_reads_and_lists_newest_first() {
        let dir = std::env::temp_dir().join(format!(
            "gamecraft-saves-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let slots = FolderSlots::new(&dir);
        assert_eq!(slots.list().unwrap(), Vec::<SaveRow>::new(), "nothing yet");
        assert_eq!(slots.read("1").unwrap(), None, "an empty slot");
        slots.write("1", &save(60)).unwrap();
        slots.write("2", &save(120)).unwrap();
        // Written again later, a slot is the newest: the file's time orders, to the
        // nanosecond.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        slots.write("1", &save(180)).unwrap();
        let listed = slots.list().unwrap();
        let names: Vec<&str> = listed.iter().map(|s| s.slot.as_str()).collect();
        assert_eq!(names, ["1", "2"], "{listed:?}");
        assert_eq!(listed[0].tick, 180);
        assert_eq!(listed[0].hash, "ab");
        assert!((listed[0].time_s - 3.0).abs() < 1e-9);
        let written = listed[0].saved_at.unwrap();
        assert!(written > 1_700_000_000, "{written}");
        assert!(listed[1].saved_at.unwrap() <= written);
        assert_eq!(slots.read("1").unwrap().unwrap()["tick"], json!(180));
        assert_eq!(slots.read("9").unwrap(), None);
        // A file that is no checkpoint is left out of the list; the store hands over what a
        // slot holds whole, and the host judges it (`Host`'s `sim.load` by slot).
        std::fs::write(dir.join("broken.json"), "{\"gamecraft_save\": 1}").unwrap();
        std::fs::write(dir.join("notes.txt"), "no slot").unwrap();
        assert_eq!(slots.list().unwrap().len(), 2);
        assert_eq!(
            slots.read("broken").unwrap(),
            Some(json!({"gamecraft_save": 1}))
        );
        // A slot is a plain name: never a path.
        let e = slots.write("../x", &save(1)).unwrap_err();
        assert!(e.contains("`slot`") && e.contains("../x"), "{e}");
        let e = slots.read("a/b").unwrap_err();
        assert!(e.contains("`slot`"), "{e}");
        assert!(!dir.parent().unwrap().join("x.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A link in a slot's place that leads out of the folder is neither read nor written
    /// through, naming `slot`; one that leads inside is followed.
    #[cfg(unix)]
    #[test]
    fn a_slot_that_is_a_link_out_of_the_folder_is_refused() {
        let dir = std::env::temp_dir().join(format!(
            "gamecraft-saves-link-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let inside = dir.join("saves");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("far.json"), "{}").unwrap();
        std::os::unix::fs::symlink(outside.join("far.json"), inside.join("1.json")).unwrap();
        let slots = FolderSlots::new(&inside);
        let e = slots.write("1", &save(1)).unwrap_err();
        assert!(
            e.contains("`slot`") && e.contains("link") && e.contains("out of"),
            "{e}"
        );
        let e = slots.read("1").unwrap_err();
        assert!(e.contains("`slot`") && e.contains("link"), "{e}");
        assert!(slots.list().unwrap().is_empty(), "a link is no slot");
        assert_eq!(
            std::fs::read_to_string(outside.join("far.json")).unwrap(),
            "{}",
            "the file outside is untouched"
        );
        // A link that leads inside the folder is the file it leads to.
        std::fs::write(inside.join("2.json"), "{}").unwrap();
        std::os::unix::fs::symlink(inside.join("2.json"), inside.join("3.json")).unwrap();
        assert_eq!(slots.read("3").unwrap(), Some(json!({})));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn memory_slots_keep_what_was_written_newest_first() {
        let slots = MemorySlots::new();
        assert_eq!(slots.list().unwrap(), Vec::<SaveRow>::new());
        slots.write("quick", &save(10)).unwrap();
        slots.write("1", &save(20)).unwrap();
        let listed = slots.list().unwrap();
        let names: Vec<&str> = listed.iter().map(|s| s.slot.as_str()).collect();
        assert_eq!(names, ["1", "quick"], "{listed:?}");
        assert_eq!(slots.read("quick").unwrap().unwrap()["tick"], json!(10));
        assert_eq!(slots.read("2").unwrap(), None);
        assert!(slots.write("bad name", &save(1)).is_err());
    }
}
