//! The derived, throw-away SQL index of a project (layer L4, `docs/design/projects.md`, *The
//! index*): one row per entity and prefab of the open world with its id, string id, name,
//! tags, components, layer, pack and position, so an agent finds "every enemy within 100 m
//! of the village" in one query.
//!
//! The store is [Turso](https://github.com/tursodatabase/turso), the pure-Rust,
//! SQLite-compatible database, kept in `.gamecraft-index/index.db` beside the project (or in
//! memory). It is rebuilt from the world and thrown away at will: deleting it loses nothing
//! (rule 2). An index on disk is **kept while it is current**: the rows made for a project's
//! files get the project's [`key`], the next open of the same files reuses them
//! ([`Index::is_current`]), and a rebuild writes only the entities whose rows differ
//! ([`Rebuilt::written`]) unless the tables must be made anew (another layout, or so much
//! differs that writing rows among others would cost more). A file that cannot be read is
//! removed and made anew, and says so in a warning ([`Index::take_warning`]), never an error.
//! [`Index::query`] runs one read-only `SELECT` ([`check_select`]) on a connection set to
//! `query_only`.
//!
//! Native only: in the browser [`Index::open`] says the index is not available there.
//!
//! Tables:
//!
//! - `entities(id, key, name, layer, pack, prefab, parent, x, y, z, rotation_y_deg,
//!   pitch_deg, roll_deg, scale, tags, components, print)`: `id` the runtime id, `key` the string id in its pack (null until
//!   saved), `tags` and `components` JSON arrays of the tags and the component types,
//!   `scale` the largest of an entity's scales along its axes (one number when they are
//!   equal), and `print` a hash of it all, of no use to a query: it says whether the row
//!   changed.
//! - `entity_tags(entity_id, tag)`: one row per tag of an entity.
//! - `entity_components(entity_id, type, data)`: one row per component, `data` its JSON.
//! - `prefabs(id, name, pack, components, instances)`.
//! - `meta(key, value)`: the key the rows were made for and the layout they have, what says
//!   whether the rows are current.
//! - `stale(entity_id)`: empty between rebuilds; while one brings rows up to date it names
//!   the entities whose rows it replaces, which go together.

mod sql;

pub use sql::check_select;

use gamecraft_project::Project;
use gamecraft_world::World;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The folder of the index beside a project.
pub const INDEX_DIR: &str = ".gamecraft-index";
/// The database file inside [`INDEX_DIR`].
pub const INDEX_FILE: &str = "index.db";
/// Most rows one query returns.
pub const MAX_ROWS: usize = 1000;
/// The layout of an index: its tables and what each row holds. It is part of an index's
/// [`key`]: when a row's content changes or a table does, this number moves and every index
/// is made anew. 1: the tables with the `print` of each entity beside its row and the `meta`
/// table (an index of before, without them, is made anew).
pub const FORMAT: u32 = 1;

/// The key of the index of a project: what its rows were made from. `content` tells the
/// project (its files, its world and its cells: the host's hash of them); the layout and the
/// engine's version are added, so the rows of another layout or another engine are never
/// taken for current.
pub fn key(content: u64) -> String {
    format!(
        "gamecraft-index/{FORMAT}/{}/{content:016x}",
        env!("CARGO_PKG_VERSION")
    )
}

/// What a rebuild did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rebuilt {
    /// Entity rows the index holds after it.
    pub entities: usize,
    /// Prefab rows the index holds after it.
    pub prefabs: usize,
    /// Entity rows written: the entities the world has that the index did not hold like this
    /// (new, moved, renamed, another tag or component).
    pub written: usize,
    /// Entity rows removed: the entities the index held that the world no longer has.
    pub removed: usize,
    /// Whether the tables were made anew and every row written; `false` when the rows the
    /// index held were kept and only what differs was written.
    pub anew: bool,
}

/// The answer of a query.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The column names, in order.
    pub columns: Vec<String>,
    /// The rows, each a list of values in column order (numbers, strings, null; a blob as
    /// a hex string).
    pub rows: Vec<Vec<Value>>,
    /// Whether more rows matched than were returned.
    pub truncated: bool,
}

/// The index of one project.
pub struct Index {
    #[cfg(not(target_arch = "wasm32"))]
    store: native::Store,
    path: Option<PathBuf>,
    /// What was wrong with the index and repaired ([`Index::open`], [`Index::rebuild_for`]).
    warning: Option<String>,
}

impl Index {
    /// Opens (creating it if needed) the index beside the project folder `project_dir`, in
    /// `.gamecraft-index/index.db`, or in memory when `project_dir` is `None`. An index that
    /// is already there is kept: [`Index::is_current`] says whether its rows are the ones the
    /// project loads as now, and [`Index::rebuild_for`] brings them up to date, writing only
    /// what differs. One that cannot be read is removed and made anew, and says so in
    /// [`Index::take_warning`].
    pub fn open(project_dir: Option<&Path>) -> Result<Index, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = match project_dir {
                Some(dir) => {
                    let folder = dir.join(INDEX_DIR);
                    std::fs::create_dir_all(&folder).map_err(|e| {
                        format!("cannot create the index folder `{}`: {e}", folder.display())
                    })?;
                    // The index is derived: git never needs it.
                    let ignore = folder.join(".gitignore");
                    if !ignore.exists() {
                        std::fs::write(&ignore, "*\n")
                            .map_err(|e| format!("cannot write `{}`: {e}", ignore.display()))?;
                    }
                    Some(folder.join(INDEX_FILE))
                }
                None => None,
            };
            let (store, warning) = native::Store::open(path.as_deref())?;
            Ok(Index {
                store,
                path,
                warning,
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = project_dir;
            Err(UNAVAILABLE.to_string())
        }
    }

    /// Where the database file is; `None` in memory.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// What was wrong with the index and repaired: a file that could not be read and was
    /// removed, rows that could not be brought up to date and were made anew. `None` when all
    /// went well; answered once.
    pub fn take_warning(&mut self) -> Option<String> {
        self.warning.take()
    }

    /// Whether the rows are the ones an earlier [`Index::rebuild_for`] made for `key`: `false`
    /// for an index nothing was made for, for another key (other files, another world, other
    /// cells, another layout or engine) and after [`Index::rebuild`].
    pub fn is_current(&self, key: &str) -> Result<bool, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.store.is_current(key)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = key;
            Err(UNAVAILABLE.to_string())
        }
    }

    /// Brings the rows up to date with the entities and prefabs of `world`, with their string
    /// ids, layers and packs from `project` (null without one), in one transaction. The rows
    /// are then for no project files ([`Index::rebuild_for`] with an empty key): the next
    /// open of a project makes them current again.
    pub fn rebuild(&mut self, world: &World, project: Option<&Project>) -> Result<Rebuilt, String> {
        self.rebuild_for(world, project, "")
    }

    /// Brings the rows up to date with the entities and prefabs of `world`, as
    /// [`Index::rebuild`] does, and the rows are then the ones the project loads as whose
    /// [`key`] it is: [`Index::is_current`] answers `true` for that key until its files
    /// change. What the index held is kept where it is the same; [`Rebuilt::written`] says
    /// how many entities were written.
    pub fn rebuild_for(
        &mut self,
        world: &World,
        project: Option<&Project>,
        key: &str,
    ) -> Result<Rebuilt, String> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (done, warning) = self.store.rebuild(world, project, key)?;
            if warning.is_some() {
                self.warning = warning;
            }
            Ok(done)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (world, project, key);
            Err(UNAVAILABLE.to_string())
        }
    }

    /// Runs one `SELECT` ([`check_select`]) and returns at most `max_rows` rows (at most
    /// [`MAX_ROWS`]).
    pub fn query(&self, sql: &str, max_rows: usize) -> Result<Answer, String> {
        let sql = check_select(sql)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.store.query(sql, max_rows.min(MAX_ROWS))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (sql, max_rows);
            Err(UNAVAILABLE.to_string())
        }
    }
}

/// The error in the browser.
#[cfg(target_arch = "wasm32")]
const UNAVAILABLE: &str = "the project index is native only: the browser has no files and no \
                           database; run gamecraft-cli for project.query";

#[cfg(not(target_arch = "wasm32"))]
mod native;
