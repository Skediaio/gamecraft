//! A game's saves by slot (`docs/design/save.md`): where a host keeps them. `sim.save` with a
//! `slot` writes a checkpoint there and `sim.load` with one reads it, as a menu's Save and
//! Load buttons ask through their `command` (`docs/design/ui.md`); `sim.saves` lists them, and
//! a menu's `saves` item shows the list to pick from.
//!
//! A slot is a plain name (`1`, `quick`). The store is behind [`SaveSlots`]: a native host
//! keeps a folder of `<slot>.json` files ([`FolderSlots`]), the window keeps the user's saves
//! folder of the game and a page fills the same door with its local storage. A host that keeps
//! none refuses `slot` by name and takes `path` instead.

use gamecraft_project::is_plain_name;
use gamecraft_project::menu::SaveRow;
use serde_json::Value;
use std::cell::RefCell;
// The folder and the clock of a native host; the page keeps its saves through the window.
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

/// The name of the folder of a host's slots under its write root.
pub const SAVES_DIR: &str = "saves";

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

/// The slots of a folder, `<slot>.json` a file each (a native host): the write root's `saves/`
/// when nothing else is given, or the user's saves folder of a game (the window).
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

    fn path_of(&self, slot: &str) -> Result<PathBuf, String> {
        check_slot(slot)?;
        Ok(self.dir.join(format!("{slot}.json")))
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
            let path = self.dir.join(format!("{slot}.json"));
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
/// files (a test's). Nothing outlives the host. When a save was written is the clock's where
/// there is one (a native host); `None` in the page.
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use serde_json::json;

    fn save(tick: u64) -> Value {
        json!({
            "gamecraft_save": 1, "tick": tick, "time_s": tick as f64 / 60.0, "hash": "ab",
            "journal": {"gamecraft_journal": 1, "entries": []}
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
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
