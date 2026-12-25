//! The menu files of the open packs read again while the game runs (`docs/design/ui.md`,
//! *See what you write*; 2026-12-23): `menus/<id>.json` with its styles and `lang/<tag>.json`
//! of every pack of the open project, or of the pack of the open world file. `menu.reload`
//! reads them at once, and a window asks [`Host::poll_menu_files`] twice a second, which reads
//! them when one of them changed on disk. A file that cannot be read leaves the last one that
//! could be in its place, and the open menu shows the sentence that says why until it can.

use crate::host::Host;
use crate::projects;
use gamecraft_project::PackSource;
use gamecraft_project::locale::Table;
use gamecraft_project::menu::{Catalog, Menu};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// What tells that a file changed: when it was written and how long it is.
type Stamps = BTreeMap<PathBuf, (Option<SystemTime>, u64)>;

/// A pack whose menu files are read again, with the last of each that could be read.
struct PackMenus {
    id: String,
    folder: PathBuf,
    menus: BTreeMap<String, Arc<Menu>>,
    texts: BTreeMap<String, Table>,
}

/// The packs that are open, in load order, and what their files were when last read.
pub(crate) struct MenuFiles {
    packs: Vec<PackMenus>,
    stamps: Stamps,
}

/// The menus and the languages of the packs as their files are now, and what is wrong.
struct Again {
    menus: Catalog,
    tables: Vec<BTreeMap<String, Table>>,
    unread: Vec<String>,
}

impl MenuFiles {
    /// The files of the packs in `folders` (an id and its folder each, in load order), as
    /// they are now: what a host has just opened.
    pub(crate) fn of(folders: Vec<(String, PathBuf)>, cap: u64) -> MenuFiles {
        let mut files = MenuFiles {
            packs: folders
                .into_iter()
                .map(|(id, folder)| PackMenus {
                    id,
                    folder,
                    menus: BTreeMap::new(),
                    texts: BTreeMap::new(),
                })
                .collect(),
            stamps: Stamps::new(),
        };
        files.stamps = files.stamps_now();
        // What an open read is what is kept while a later edit cannot be.
        files.read(cap);
        files
    }

    fn stamps_now(&self) -> Stamps {
        let mut out = Stamps::new();
        for pack in &self.packs {
            for folder in [
                gamecraft_project::menu::MENUS_DIR,
                gamecraft_project::LANG_DIR,
            ] {
                let folder = pack.folder.join(folder);
                for name in projects::json_files(&folder).unwrap_or_default() {
                    let path = folder.join(name);
                    if let Ok(meta) = std::fs::metadata(&path) {
                        out.insert(path, (meta.modified().ok(), meta.len()));
                    }
                }
            }
        }
        out
    }

    /// Reads every file again. One that cannot be read leaves the last one that could be.
    fn read(&mut self, cap: u64) -> Again {
        let mut unread = Vec::new();
        let mut kept = Vec::new();
        let mut given: Vec<(String, Vec<Arc<Menu>>)> = Vec::new();
        for pack in &mut self.packs {
            let mut menus = BTreeMap::new();
            match read_folder(&pack.folder, cap, projects::read_menus) {
                Ok(source) => {
                    for (menu, _) in gamecraft_project::menus_of(&source) {
                        let id = menu.id.clone();
                        let Some(why) = menu.broken.clone() else {
                            menus.insert(id, menu);
                            continue;
                        };
                        match pack.menus.get(&id) {
                            Some(last) => {
                                kept.push((
                                    id.clone(),
                                    format!("{why}; the last one that could be read is shown"),
                                ));
                                menus.insert(id, Arc::clone(last));
                            }
                            // Never read: the catalog says which menu is shown instead.
                            None => {
                                unread.push(why);
                                menus.insert(id, menu);
                            }
                        }
                    }
                }
                Err(why) => {
                    unread.push(format!("{why}; the menus stay as they were"));
                    menus.clone_from(&pack.menus);
                }
            }
            match read_folder(&pack.folder, cap, projects::read_languages).and_then(|source| {
                gamecraft_project::languages_of(&source).map_err(|e| e.to_string())
            }) {
                Ok(texts) => pack.texts = texts,
                Err(why) => unread.push(format!("{why}; the words stay as they were")),
            }
            given.push((pack.id.clone(), menus.values().cloned().collect()));
            pack.menus = menus
                .into_iter()
                .filter(|(_, menu)| menu.broken.is_none())
                .collect();
        }
        let layered: Vec<(&str, &[Arc<Menu>])> = given
            .iter()
            .map(|(id, menus)| (id.as_str(), menus.as_slice()))
            .collect();
        let mut menus = Catalog::of_packs(&layered).linked();
        for (id, why) in kept {
            menus.keep_last(&id, &why);
            unread.push(why);
        }
        menus.shown_problem = unread.first().cloned();
        Again {
            menus,
            tables: self.packs.iter().map(|p| p.texts.clone()).collect(),
            unread,
        }
    }
}

/// The files `read` reads of a pack's folder. A folder that is not there gives none.
fn read_folder(
    folder: &Path,
    cap: u64,
    read: fn(&Path, &mut PackSource, &mut u64, u64) -> Result<(), String>,
) -> Result<PackSource, String> {
    let mut source = PackSource {
        location: folder.display().to_string(),
        files: BTreeMap::new(),
        assets: BTreeMap::new(),
        binary: BTreeMap::new(),
    };
    let mut budget = projects::MAX_PROJECT_BYTES.max(cap);
    read(folder, &mut source, &mut budget, cap)?;
    Ok(source)
}

impl Host {
    /// The packs in `folders` are open: their menu files are the ones read again.
    pub(crate) fn watch_menu_files(&mut self, folders: Vec<(String, PathBuf)>) {
        let cap = self.access.max_world_bytes();
        self.menu_files = Some(MenuFiles::of(folders, cap));
    }

    /// Reads the menu files of the open packs again when one of them changed, came or went
    /// since they were read. Whether one did. Without an open pack, or on a page, never.
    pub fn poll_menu_files(&mut self) -> bool {
        let changed = self
            .menu_files
            .as_ref()
            .is_some_and(|files| files.stamps_now() != files.stamps);
        if changed {
            self.read_menu_files_again();
        }
        changed
    }

    /// Reads them again and hands them to the session; the sentences of the ones that could
    /// not be read. `None` without an open pack.
    fn read_menu_files_again(&mut self) -> Option<Vec<String>> {
        let cap = self.access.max_world_bytes();
        let files = self.menu_files.as_mut()?;
        files.stamps = files.stamps_now();
        let again = files.read(cap);
        self.session.set_locale_tables(&again.tables);
        let menus = self
            .with_commands_checked(again.menus)
            .with_assets(self.assets.keys().cloned().collect());
        self.session.set_menus(menus);
        Some(again.unread)
    }

    /// `menu.reload`.
    pub(crate) fn menu_reload(&mut self) -> Value {
        // Without an open pack there are no files: the engine's menus stay as they are.
        let unread = self.read_menu_files_again().unwrap_or_default();
        let menus = self.session.menus();
        json!({
            "menus": menus
                .menus
                .iter()
                .filter(|e| e.pack.is_some() && e.menu.defines.is_none())
                .map(|e| e.menu.id.as_str())
                .collect::<Vec<_>>(),
            "styles": menus.style_ids(),
            "unread": unread,
            "problems": menus.problems,
        })
    }
}
