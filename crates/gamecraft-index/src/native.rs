//! The Turso store behind the index (not in the browser).
//!
//! Turso's API is async, but a local database needs no runtime: a step that waits for its
//! file returns `Pending` after doing the I/O itself, and the next poll goes on; nothing in the
//! API promises a wake-up. [`block_on`] is the smallest executor that fits: it polls the future
//! again until it is ready, without relying on one.

use crate::{Answer, FORMAT, Rebuilt};
use gamecraft_project::Project;
use gamecraft_project::textures::content_hash;
use gamecraft_world::{Component, Entity, World};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::task::{Context, Poll, Waker};
use turso::{Builder, Connection, Database};

/// Most polls of one database call before it is given up (a local call needs a handful).
const MAX_POLLS: u64 = 100_000_000;
/// How long a write waits when Turso answers that the file is busy (another connection holds
/// it; another process cannot, since Turso locks the file while this one holds it, unless its
/// lock is disabled through Turso's own environment) before it answers that the index is busy.
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// The tables of the index, in the order they are emptied.
const TABLES: &[&str] = &[
    "entities",
    "entity_tags",
    "entity_components",
    "stale",
    "prefabs",
    "meta",
];
/// Entities a rebuild that keeps the rows writes one by one, at least this many.
const SCATTER_MIN: usize = 2_000;
/// ... and above it one in this many of what the index holds: a row written among others
/// costs far more than one written in order, so past [`scatter_cap`] the tables are made anew.
const SCATTER_EVERY: usize = 16;
/// The `entities` row of one entity, its print last.
const INSERT_ENTITY: &str = "INSERT INTO entities (id, key, name, layer, pack, prefab, parent, \
     x, y, z, rotation_y_deg, pitch_deg, roll_deg, scale, tags, components, print) VALUES \
     (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)";

/// Most entities a rebuild that keeps the rows writes: [`SCATTER_MIN`], or one in
/// [`SCATTER_EVERY`] of the `held` entities when that is more.
fn scatter_cap(held: usize) -> usize {
    SCATTER_MIN.max(held / SCATTER_EVERY)
}

/// Why a database call failed: the sentence, and whether another process holds the file (such
/// an index is left alone: it is not corrupt).
#[derive(Debug)]
struct Failed {
    sentence: String,
    busy: bool,
    /// The tables are better made anew than brought up to date: no warning, just the other way.
    make_anew: bool,
}

/// Whether Turso's error says another process holds the file: the busy answers of a write, or
/// the lock it takes when a file is opened for writing (a non-blocking `fcntl` lock in
/// `turso_core`'s unix I/O, refused with a locking error, not a busy one).
fn is_busy(e: &turso::Error) -> bool {
    matches!(e, turso::Error::Busy(_) | turso::Error::BusySnapshot(_))
        || e.to_string().contains("Locking error")
}

impl From<Failed> for String {
    fn from(f: Failed) -> String {
        f.sentence
    }
}

/// Runs `future` to completion on this thread.
fn block_on<F: Future>(future: F) -> Result<F::Output, Failed> {
    let mut future = std::pin::pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    for _ in 0..MAX_POLLS {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return Ok(out);
        }
        std::thread::yield_now();
    }
    Err(Failed {
        sentence: "the index database did not answer; delete the .gamecraft-index folder and \
                   open the project again"
            .into(),
        busy: false,
        make_anew: false,
    })
}

/// A failed database call as a sentence.
fn failed(what: &str, e: turso::Error) -> Failed {
    Failed {
        sentence: format!("the index cannot {what}: {e}"),
        busy: is_busy(&e),
        make_anew: false,
    }
}

/// A database call as a sentence error.
fn run<T>(what: &str, future: impl Future<Output = turso::Result<T>>) -> Result<T, Failed> {
    block_on(future)?.map_err(|e| failed(what, e))
}

/// The next row of `rows` (`None` at the end), as a sentence error.
fn next(rows: &mut turso::Rows, what: &str) -> Result<Option<turso::Row>, Failed> {
    block_on(rows.next())?.map_err(|e| failed(what, e))
}

const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS entities (id INTEGER PRIMARY KEY, key TEXT, name TEXT NOT NULL, layer TEXT, \
     pack TEXT, prefab TEXT, parent INTEGER, x REAL NOT NULL, y REAL NOT NULL, z REAL NOT NULL, \
     rotation_y_deg REAL NOT NULL, pitch_deg REAL NOT NULL, roll_deg REAL NOT NULL, scale REAL NOT NULL, tags TEXT NOT NULL, components TEXT NOT NULL, print INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS entity_tags (entity_id INTEGER NOT NULL, tag TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS entity_components (entity_id INTEGER NOT NULL, type TEXT NOT NULL, data TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS prefabs (id TEXT PRIMARY KEY, name TEXT NOT NULL, pack TEXT, components TEXT NOT NULL, \
     instances INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS stale (entity_id INTEGER PRIMARY KEY)",
    "CREATE INDEX IF NOT EXISTS entity_tags_tag ON entity_tags (tag)",
    "CREATE INDEX IF NOT EXISTS entity_components_type ON entity_components (type)",
];

/// The database, a connection that writes and one that may only read.
pub(crate) struct Store {
    _db: Database,
    writer: Connection,
    reader: Connection,
    /// The file when the index is on disk: one whose tables cannot even be dropped is removed
    /// and opened again.
    path: Option<PathBuf>,
}

impl Store {
    /// Opens the database at `path` (in memory when `None`) and makes the tables that are
    /// missing. One on disk that cannot be read is removed and made anew: the second answer
    /// is then the warning that says so.
    pub(crate) fn open(path: Option<&Path>) -> Result<(Store, Option<String>), String> {
        let first = match Store::try_open(path) {
            Ok(store) => return Ok((store, None)),
            Err(e) => e,
        };
        let Some(file) = path.filter(|_| !first.busy) else {
            return Err(first.sentence);
        };
        std::fs::remove_file(file).map_err(|e| {
            format!(
                "{}; the file `{}` cannot be removed: {e}",
                first.sentence,
                file.display()
            )
        })?;
        // What a journal or a write-ahead log left beside the file.
        for side in ["-wal", "-shm", "-journal"] {
            let beside = format!("{}{side}", file.display());
            let _ = std::fs::remove_file(Path::new(&beside));
        }
        match Store::try_open(path) {
            Ok(store) => Ok((
                store,
                Some(format!(
                    "the index could not be read ({}); it was removed and made anew",
                    first.sentence
                )),
            )),
            Err(second) => Err(format!(
                "{}; removed and made anew, it fails again: {}",
                first.sentence, second.sentence
            )),
        }
    }

    fn try_open(path: Option<&Path>) -> Result<Store, Failed> {
        let location = match path {
            Some(p) => p
                .to_str()
                .ok_or_else(|| Failed {
                    sentence: format!("the index path `{}` is not UTF-8", p.display()),
                    busy: false,
                    make_anew: false,
                })?
                .to_string(),
            None => ":memory:".to_string(),
        };
        let db = run("open", Builder::new_local(&location).build())?;
        let writer = db.connect().map_err(|e| failed("connect", e))?;
        writer
            .busy_timeout(BUSY_WAIT)
            .map_err(|e| failed("wait for a busy index", e))?;
        for statement in SCHEMA {
            run("make its tables", writer.execute(*statement, ()))?;
        }
        let reader = db.connect().map_err(|e| failed("connect", e))?;
        run(
            "make a read-only connection",
            reader.execute("PRAGMA query_only = 1", ()),
        )?;
        Ok(Store {
            _db: db,
            writer,
            reader,
            path: path.map(Path::to_path_buf),
        })
    }

    /// A value of the `meta` table; `None` when the index has none.
    fn meta(&self, name: &str) -> Result<Option<String>, String> {
        let what = "read what its rows were made for";
        let mut statement = block_on(self.reader.prepare("SELECT value FROM meta WHERE key = ?1"))?
            .map_err(|e| failed(what, e))?;
        let mut rows = block_on(statement.query([name]))?.map_err(|e| failed(what, e))?;
        let Some(row) = next(&mut rows, what)? else {
            return Ok(None);
        };
        match row.get_value(0) {
            Ok(turso::Value::Text(text)) => Ok(Some(text)),
            Ok(turso::Value::Null) => Ok(None),
            Ok(other) => Err(format!(
                "the index's `{name}` holds {other:?}, not a text; delete the .gamecraft-index \
                 folder and open the project again"
            )),
            Err(e) => Err(format!("the index cannot {what}: {e}")),
        }
    }

    /// Whether the rows are the ones made for `key` and the tables have this layout.
    pub(crate) fn is_current(&self, key: &str) -> Result<bool, String> {
        let stored = self.meta("key")?;
        let layout = self.meta("format")?;
        Ok(matches!((stored, layout), (Some(s), Some(f)) if s == key && f == FORMAT.to_string()))
    }

    /// Brings the rows up to date with `world`, which the project loads as for `key`: only
    /// what differs from the rows is written when the tables have this layout and say so;
    /// a new index, or one of the layout before the key said anything, is made anew without a
    /// word. Rows that could not be changed are made anew too, and the second answer is the
    /// warning that says so.
    pub(crate) fn rebuild(
        &mut self,
        world: &World,
        project: Option<&Project>,
        key: &str,
    ) -> Result<(Rebuilt, Option<String>), String> {
        // Nothing says the layout (a new index, or one of before the key), or another layout
        // does: made anew without a word. What cannot be read is made anew too, and says so.
        let unreadable = match self.meta("format") {
            Ok(Some(f)) if f == FORMAT.to_string() => {
                return match self.replace(world, project, key, true) {
                    Ok(done) => Ok((done, None)),
                    Err(e) if e.busy => Err(e.sentence),
                    Err(e) if e.make_anew => self.make_anew(world, project, key, None),
                    Err(e) => self.make_anew(world, project, key, Some(e.sentence)),
                };
            }
            Ok(_) => None,
            Err(e) => Some(e),
        };
        self.make_anew(world, project, key, unreadable)
    }

    /// Drops every table, makes the tables of this layout and writes the world into them,
    /// with the warning that says why (`why`: what could not be brought up to date). A file
    /// whose tables cannot be dropped is removed and opened again.
    fn make_anew(
        &mut self,
        world: &World,
        project: Option<&Project>,
        key: &str,
        why: Option<String>,
    ) -> Result<(Rebuilt, Option<String>), String> {
        let why = match self.drop_tables() {
            Ok(()) => why,
            Err(e) if e.busy => return Err(e.sentence),
            Err(e) => {
                self.open_again()?;
                Some(format!(
                    "{}; the file was removed and opened again",
                    e.sentence
                ))
            }
        };
        let made = self.replace(world, project, key, false)?;
        Ok((
            made,
            why.map(|why| {
                format!("the index could not be brought up to date ({why}); it was made anew")
            }),
        ))
    }

    /// Drops every table and makes the tables of this layout, empty.
    fn drop_tables(&mut self) -> Result<(), Failed> {
        for table in TABLES {
            run(
                "drop a table of another layout",
                self.writer
                    .execute(format!("DROP TABLE IF EXISTS {table}"), ()),
            )?;
        }
        for statement in SCHEMA {
            run("make its tables", self.writer.execute(*statement, ()))?;
        }
        Ok(())
    }

    /// Removes the file (and what its journal left beside it) and opens it again, empty. The
    /// connections to the old file go first.
    fn open_again(&mut self) -> Result<(), String> {
        let Some(file) = self.path.clone() else {
            return Err(
                "the index in memory cannot be made anew; delete the .gamecraft-index folder \
                 and open the project again"
                    .into(),
            );
        };
        let _ = std::mem::replace(self, Store::try_open(None)?);
        std::fs::remove_file(&file)
            .map_err(|e| format!("the file `{}` cannot be removed: {e}", file.display()))?;
        for side in ["-wal", "-shm", "-journal"] {
            let beside = format!("{}{side}", file.display());
            let _ = std::fs::remove_file(Path::new(&beside));
        }
        let fresh = Store::try_open(Some(&file)).map_err(String::from)?;
        let _ = std::mem::replace(self, fresh);
        Ok(())
    }

    /// The rows of the world in one transaction. With `compare`, what the index holds is read
    /// first and only the entities whose rows differ are written. The write lock is taken at
    /// the start (`BEGIN IMMEDIATE`), so nothing changes the file between that read and the
    /// commit.
    fn replace(
        &mut self,
        world: &World,
        project: Option<&Project>,
        key: &str,
        compare: bool,
    ) -> Result<Rebuilt, Failed> {
        run(
            "begin a rebuild",
            self.writer.execute("BEGIN IMMEDIATE", ()),
        )?;
        let done = self.write_rows(world, project, key, compare);
        let committed = done.and_then(|done| {
            run("commit a rebuild", self.writer.execute("COMMIT", ()))?;
            Ok(done)
        });
        if committed.is_err() {
            let _ = run("roll back a rebuild", self.writer.execute("ROLLBACK", ()));
        }
        committed
    }

    /// The prints the index keeps per entity (the `print` of each `entities` row), by entity
    /// id.
    fn read_prints(&self) -> Result<HashMap<u64, u64>, Failed> {
        let what = "read what its rows hold";
        let mut statement = block_on(self.writer.prepare("SELECT id, print FROM entities"))?
            .map_err(|e| failed(what, e))?;
        let mut rows = block_on(statement.query(()))?.map_err(|e| failed(what, e))?;
        let mut out = HashMap::new();
        while let Some(row) = next(&mut rows, what)? {
            let (Ok(turso::Value::Integer(id)), Ok(turso::Value::Integer(print))) =
                (row.get_value(0), row.get_value(1))
            else {
                return Err(Failed {
                    sentence: "the index's entities table holds a row whose id or print is \
                               not a whole number; delete the .gamecraft-index folder and open \
                               the project again"
                        .into(),
                    busy: false,
                    make_anew: false,
                });
            };
            out.insert(id as u64, print as u64);
        }
        Ok(out)
    }

    fn write_rows(
        &mut self,
        world: &World,
        project: Option<&Project>,
        key: &str,
        compare: bool,
    ) -> Result<Rebuilt, Failed> {
        let w = &self.writer;
        // What the index holds; `None` when its rows are dropped and made anew.
        let mut previous = if compare {
            Some(self.read_prints()?)
        } else {
            for table in TABLES {
                run(
                    "empty a table",
                    w.execute(format!("DELETE FROM {table}"), ()),
                )?;
            }
            None
        };
        let cap = scatter_cap(previous.as_ref().map_or(0, HashMap::len));
        let mut entity = run("prepare an insert", w.prepare(INSERT_ENTITY))?;
        let mut tag = run(
            "prepare an insert",
            w.prepare("INSERT INTO entity_tags (entity_id, tag) VALUES (?1, ?2)"),
        )?;
        let mut component = run(
            "prepare an insert",
            w.prepare("INSERT INTO entity_components (entity_id, type, data) VALUES (?1, ?2, ?3)"),
        )?;
        let mut mark = run(
            "prepare an insert",
            w.prepare("INSERT OR REPLACE INTO stale (entity_id) VALUES (?1)"),
        )?;
        let mut forget = run(
            "prepare a removal",
            w.prepare("DELETE FROM entities WHERE id = ?1"),
        )?;
        let mut entities = 0;
        let mut written = 0;
        // What differs from the rows, written once the rows it replaces are removed together.
        let mut pending = Vec::new();
        let mut bytes = Vec::new();
        for e in world.entities() {
            let id = e.id.0;
            let mut rows = Rows::of(e, project)?;
            let print_of = rows.print(&mut bytes);
            entities += 1;
            // What is left in `previous` after the loop was removed from the world.
            match previous.as_mut() {
                Some(held) if held.get(&id) == Some(&print_of) => {
                    held.remove(&id);
                    continue;
                }
                Some(held) => {
                    held.remove(&id);
                }
                None => {}
            }
            // The print is the row's own: a column beside the values it was taken of.
            rows.values.push(turso::Value::Integer(print_of as i64));
            if !compare {
                write_entity(&mut entity, &mut tag, &mut component, id, rows)?;
                written += 1;
                continue;
            }
            pending.push((id, rows));
            if pending.len() > cap {
                return Err(Failed {
                    sentence: format!("more than {cap} entities differ from the rows"),
                    busy: false,
                    make_anew: true,
                });
            }
        }
        let removed = previous.as_ref().map_or(0, HashMap::len);
        if !pending.is_empty() || removed > 0 {
            // The rows of the entities that differ. Their `entities` rows go by id (the
            // table's key); their tags and components go in one statement each over a table
            // of the ids, `stale`: one by one, each would search a whole table for want of an
            // index on `entity_id`, and `IN (SELECT ...)` is planned as that search too (2 000
            // of 300 000 rows: 35 s; the correlated `EXISTS` below: 0.16 s).
            run("empty a table", w.execute("DELETE FROM stale", ()))?;
            let differing = pending
                .iter()
                .map(|(id, _)| *id)
                .chain(previous.iter().flat_map(|held| held.keys().copied()));
            for id in differing {
                run("forget an entity", forget.execute(vec![integer(id)]))?;
                run("mark an entity", mark.execute(vec![integer(id)]))?;
            }
            for table in ["entity_tags", "entity_components"] {
                run(
                    "remove the rows that differ",
                    w.execute(
                        format!(
                            "DELETE FROM {table} WHERE EXISTS (SELECT 1 FROM stale WHERE \
                             stale.entity_id = {table}.entity_id)"
                        ),
                        (),
                    ),
                )?;
            }
            run("empty a table", w.execute("DELETE FROM stale", ()))?;
        }
        for (id, rows) in pending {
            write_entity(&mut entity, &mut tag, &mut component, id, rows)?;
            written += 1;
        }
        run("empty a table", w.execute("DELETE FROM prefabs", ()))?;
        let mut prefab = run(
            "prepare an insert",
            w.prepare(
                "INSERT INTO prefabs (id, name, pack, components, instances) VALUES (?1, ?2, \
                 ?3, ?4, ?5)",
            ),
        )?;
        for p in &world.prefabs {
            let kinds: Vec<&str> = p.components.iter().map(Component::kind).collect();
            let pack = project.and_then(|pr| pr.provenance().prefabs.get(&p.id));
            run(
                "write a prefab",
                prefab.execute(vec![
                    text(&p.id),
                    text(&p.name),
                    pack.map_or(turso::Value::Null, |p| text(p)),
                    text(&json!(kinds).to_string()),
                    integer(world.prefab_instances(&p.id).len() as u64),
                ]),
            )?;
        }
        run(
            "say what the rows were made for",
            w.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('key', ?1), ('format', ?2)",
                (key, FORMAT.to_string()),
            ),
        )?;
        Ok(Rebuilt {
            entities,
            prefabs: world.prefabs.len(),
            written,
            removed,
            anew: previous.is_none(),
        })
    }

    pub(crate) fn query(&self, sql: &str, max_rows: usize) -> Result<Answer, String> {
        let mut statement = block_on(self.reader.prepare(sql))?
            .map_err(|e| format!("the query is not valid SQL for the index: {e}"))?;
        let columns = statement.column_names();
        let mut rows_out = Vec::new();
        let mut rows =
            block_on(statement.query(()))?.map_err(|e| format!("the query failed: {e}"))?;
        let mut truncated = false;
        while let Some(row) = next(&mut rows, "answer a query")? {
            if rows_out.len() >= max_rows {
                truncated = true;
                break;
            }
            let mut values = Vec::with_capacity(row.column_count());
            for i in 0..row.column_count() {
                let v = row
                    .get_value(i)
                    .map_err(|e| format!("the query failed: {e}"))?;
                values.push(to_json(v));
            }
            rows_out.push(values);
        }
        Ok(Answer {
            columns,
            rows: rows_out,
            truncated,
        })
    }
}

/// Writes the rows of one entity: its `entities` row (the print is its last value), its tags
/// and its components.
fn write_entity(
    entity: &mut turso::Statement,
    tag: &mut turso::Statement,
    component: &mut turso::Statement,
    id: u64,
    mut rows: Rows<'_>,
) -> Result<(), Failed> {
    run(
        "write an entity",
        entity.execute(std::mem::take(&mut rows.values)),
    )?;
    for t in &rows.tags {
        run("write a tag", tag.execute(vec![integer(id), text(t)]))?;
    }
    for (kind, data) in &rows.components {
        run(
            "write a component",
            component.execute(vec![integer(id), text(kind), text(data)]),
        )?;
    }
    Ok(())
}

/// A database value: a text, null when `None`.
fn text(s: &str) -> turso::Value {
    turso::Value::Text(s.to_string())
}

/// A database value: an entity's id.
fn integer(n: u64) -> turso::Value {
    turso::Value::Integer(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Feeds one text to the bytes a print is taken of: its kind, its byte length, its bytes.
fn feed_text(bytes: &mut Vec<u8>, s: &str) {
    bytes.push(3);
    bytes.extend_from_slice(&(s.len() as u64).to_le_bytes());
    bytes.extend_from_slice(s.as_bytes());
}

/// The rows one entity is written as: its `entities` row, its tags and its components.
struct Rows<'a> {
    values: Vec<turso::Value>,
    tags: Vec<&'a str>,
    components: Vec<(&'a str, String)>,
}

impl<'a> Rows<'a> {
    fn of(e: &'a Entity, project: Option<&'a Project>) -> Result<Rows<'a>, Failed> {
        let source = project.and_then(|p| p.provenance().entities.get(&e.id));
        let layer = match project {
            Some(p) => Some(p.layer_of(e)),
            None => e.layer.as_deref(),
        };
        let kinds: Vec<&str> = e.components.iter().map(Component::kind).collect();
        let [x, y, z] = e.position;
        let mut components = Vec::with_capacity(e.components.len());
        for c in &e.components {
            let data = serde_json::to_string(c).map_err(|err| Failed {
                sentence: format!("write a component of `{}` as JSON: {err}", e.name),
                busy: false,
                make_anew: false,
            })?;
            components.push((c.kind(), data));
        }
        let opt = |s: Option<&str>| s.map_or(turso::Value::Null, text);
        Ok(Rows {
            values: vec![
                integer(e.id.0),
                opt(source.map(|s| s.key.as_str())),
                text(&e.name),
                opt(layer),
                opt(source.map(|s| s.pack.as_str())),
                opt(e.prefab.as_deref()),
                e.parent.map_or(turso::Value::Null, |p| integer(p.0)),
                turso::Value::Real(x),
                turso::Value::Real(y),
                turso::Value::Real(z),
                turso::Value::Real(e.rotation_y_deg),
                turso::Value::Real(e.pitch_deg),
                turso::Value::Real(e.roll_deg),
                turso::Value::Real(e.scale.largest()),
                text(&json!(e.tags()).to_string()),
                text(&json!(kinds).to_string()),
            ],
            tags: e.tags().iter().map(String::as_str).collect(),
            components,
        })
    }

    /// The print of the entity: FNV-1a (`gamecraft_math::StateHasher`) of everything its rows
    /// hold, each value marked by its kind, so that a text, a number and null never read
    /// alike. Two entities with the same print have the same rows. It is written beside them,
    /// in the `entities` row, so that it costs no row of its own.
    fn print(&self, bytes: &mut Vec<u8>) -> u64 {
        bytes.clear();
        for column in &self.values {
            match column {
                turso::Value::Null => bytes.push(0),
                turso::Value::Integer(n) => {
                    bytes.push(1);
                    bytes.extend_from_slice(&n.to_le_bytes());
                }
                turso::Value::Real(f) => {
                    bytes.push(2);
                    bytes.extend_from_slice(&f.to_bits().to_le_bytes());
                }
                turso::Value::Text(s) => feed_text(bytes, s),
                turso::Value::Blob(b) => {
                    bytes.push(4);
                    bytes.extend_from_slice(&(b.len() as u64).to_le_bytes());
                    bytes.extend_from_slice(b);
                }
            }
        }
        for tag in &self.tags {
            feed_text(bytes, tag);
        }
        for (kind, data) in &self.components {
            feed_text(bytes, kind);
            feed_text(bytes, data);
        }
        content_hash(bytes)
    }
}

/// A database value as JSON.
fn to_json(v: turso::Value) -> Value {
    match v {
        turso::Value::Null => Value::Null,
        turso::Value::Integer(n) => json!(n),
        turso::Value::Real(f) => serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number),
        turso::Value::Text(s) => Value::String(s),
        turso::Value::Blob(b) => {
            Value::String(b.iter().map(|byte| format!("{byte:02x}")).collect())
        }
    }
}
