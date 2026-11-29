//! The index answers SQL about a world and refuses to be written to.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_index::{INDEX_DIR, INDEX_FILE, Index, MAX_ROWS, Rebuilt, key};
use gamecraft_project::Project;
use gamecraft_world::{Component, EntityDraft, Health, Shape, Tags, World};
use serde_json::json;

fn town(n: usize) -> World {
    let mut w = World::new("Town", 1);
    for i in 0..n {
        let enemy = i % 10 == 0;
        let mut components = vec![Component::Shape(Shape::default())];
        if enemy {
            components.push(Component::Tags(Tags {
                tags: vec!["enemy".into(), "team:red".into()],
            }));
            components.push(Component::Health(Health::default()));
        }
        let (x, z) = ((i % 100) as f64 * 2.0, (i / 100) as f64 * 2.0);
        w.add_entity(EntityDraft {
            name: format!("{} {i}", if enemy { "Enemy" } else { "Crate" }),
            position: [x, 0.0, z],
            layer: Some(if enemy { "enemies" } else { "props" }.into()),
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// `world` saved as the project `town` (so its entities have string ids and a pack).
fn project_of(world: &World) -> Project {
    let (mut project, saving) = Project::create("town", "Town", "main", world).unwrap();
    project.finish_save(saving);
    project
}

/// A new, empty folder for an index; removed when the test is done.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!(
            "gamecraft-index-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn file(&self) -> std::path::PathBuf {
        self.0.join(INDEX_DIR).join(INDEX_FILE)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn count(index: &Index, table: &str) -> usize {
    let answer = index
        .query(&format!("SELECT count(*) AS n FROM {table}"), 10)
        .unwrap();
    answer.rows[0][0].as_u64().unwrap() as usize
}

#[test]
fn the_index_answers_queries_about_the_world() {
    let world = town(200);
    let mut index = Index::open(None).unwrap();
    let done = index.rebuild(&world, None).unwrap();
    assert_eq!((done.entities, done.prefabs), (200, 0));
    assert_eq!((done.written, done.removed), (200, 0));
    let count = index
        .query("SELECT count(*) AS n FROM entities", 10)
        .unwrap();
    assert_eq!(count.columns, vec!["n"]);
    assert_eq!(count.rows, vec![vec![json!(200)]]);
    let enemies = index
        .query(
            "SELECT e.name FROM entities e JOIN entity_tags t ON t.entity_id = e.id \
             WHERE t.tag = 'enemy' AND (e.x - 0) * (e.x - 0) + (e.z - 0) * (e.z - 0) <= 20 * 20 \
             ORDER BY e.id",
            100,
        )
        .unwrap();
    let names: Vec<&str> = enemies
        .rows
        .iter()
        .map(|r| r[0].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Enemy 0", "Enemy 10", "Enemy 100"]);
    let layers = index
        .query(
            "SELECT layer, count(*) FROM entities GROUP BY layer ORDER BY layer",
            10,
        )
        .unwrap();
    assert_eq!(
        layers.rows,
        vec![
            vec![json!("enemies"), json!(20)],
            vec![json!("props"), json!(180)]
        ]
    );
    let health = index
        .query(
            "SELECT count(*) FROM entity_components WHERE type = 'health'",
            10,
        )
        .unwrap();
    assert_eq!(health.rows, vec![vec![json!(20)]]);
    let capped = index.query("SELECT id FROM entities", 50).unwrap();
    assert_eq!(capped.rows.len(), 50);
    assert!(capped.truncated);
    // Rebuilt after a change: the rows follow the world.
    let mut changed = world.clone();
    changed.remove_entity(changed.find("Enemy 0").unwrap());
    index.rebuild(&changed, None).unwrap();
    let count = index.query("SELECT count(*) FROM entities", 10).unwrap();
    assert_eq!(count.rows, vec![vec![json!(199)]]);
}

#[test]
fn writes_and_other_statements_are_refused() {
    let world = town(20);
    let mut index = Index::open(None).unwrap();
    index.rebuild(&world, None).unwrap();
    for bad in [
        "DELETE FROM entities",
        "UPDATE entities SET name = 'x'",
        "INSERT INTO entities (id) VALUES (999)",
        "DROP TABLE entities",
        "SELECT 1; DELETE FROM entities",
        "PRAGMA query_only = 0",
        "SELECT load_extension('x')",
    ] {
        let e = index.query(bad, 10).unwrap_err();
        assert!(!e.is_empty(), "{bad}");
    }
    let e = index.query("SELECT nope FROM nowhere", 10).unwrap_err();
    assert!(e.contains("not valid SQL") || e.contains("failed"), "{e}");
    let count = index.query("SELECT count(*) FROM entities", 10).unwrap();
    assert_eq!(count.rows, vec![vec![json!(20)]], "nothing was written");
}

#[test]
fn the_index_lives_beside_the_project_and_carries_string_ids_and_packs() {
    let world = town(30);
    let project = project_of(&world);
    let dir = Folder::new("beside");
    let mut index = Index::open(Some(dir.path())).unwrap();
    assert_eq!(index.path(), Some(dir.file().as_path()));
    index.rebuild(&world, Some(&project)).unwrap();
    let rows = index
        .query(
            "SELECT key, pack, layer FROM entities WHERE name = 'Enemy 10'",
            10,
        )
        .unwrap();
    assert_eq!(
        rows.rows,
        vec![vec![json!("enemy-10"), json!("town"), json!("enemies")]]
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(INDEX_DIR).join(".gitignore")).unwrap(),
        "*\n"
    );
    drop(index);
    // Opening again keeps the rows, for no files (the key of a rebuild is empty): the next
    // open of a project brings them up to date, writing nothing.
    let mut index = Index::open(Some(dir.path())).unwrap();
    assert_eq!(index.take_warning(), None);
    assert!(!index.is_current(&key(1)).unwrap());
    assert_eq!(count(&index, "entities"), 30);
    let done = index.rebuild_for(&world, Some(&project), &key(1)).unwrap();
    assert_eq!((done.written, done.removed, done.anew), (0, 0, false));
}

#[test]
fn the_rows_are_current_for_their_key_and_reused_by_the_next_open() {
    let world = town(300);
    let project = project_of(&world);
    let dir = Folder::new("current");
    let first = key(7);
    {
        let mut index = Index::open(Some(dir.path())).unwrap();
        assert_eq!(index.take_warning(), None, "a new index is no problem");
        assert!(
            !index.is_current(&first).unwrap(),
            "nothing was made for it"
        );
        let done = index.rebuild_for(&world, Some(&project), &first).unwrap();
        assert_eq!(
            done,
            Rebuilt {
                entities: 300,
                prefabs: 0,
                written: 300,
                removed: 0,
                anew: true
            }
        );
        assert!(index.is_current(&first).unwrap());
        assert!(
            !index.is_current(&key(8)).unwrap(),
            "another content is another project"
        );
        assert_eq!(
            index.take_warning(),
            None,
            "made anew on purpose the first time is no warning"
        );
        // The same world again: nothing is written.
        let again = index.rebuild_for(&world, Some(&project), &first).unwrap();
        assert_eq!(
            (again.entities, again.written, again.removed, again.anew),
            (300, 0, 0, false)
        );
    }
    // The next open finds the rows, current for the same files.
    let mut index = Index::open(Some(dir.path())).unwrap();
    assert_eq!(index.take_warning(), None);
    assert!(index.is_current(&first).unwrap());
    assert_eq!(count(&index, "entities"), 300);
    assert_eq!(count(&index, "entity_tags"), 60);
    assert_eq!(count(&index, "entity_components"), 360);
}

#[test]
fn a_changed_world_writes_only_what_differs_and_reads_as_a_new_index() {
    let before = town(300);
    let project = project_of(&before);
    let dir = Folder::new("changed");
    let mut index = Index::open(Some(dir.path())).unwrap();
    index.rebuild_for(&before, Some(&project), &key(1)).unwrap();
    let mut after = before.clone();
    // Moved.
    let moved = after.find("Crate 5").unwrap();
    after.entity_mut(moved).unwrap().position = [40.0, 2.0, -7.5];
    // Renamed.
    let renamed = after.find("Enemy 10").unwrap();
    after.entity_mut(renamed).unwrap().name = "Enemy Ten".into();
    // Removed.
    let removed = after.find("Crate 7").unwrap();
    after.remove_entity(removed).unwrap();
    // Another component.
    let reshaped = after.find("Crate 9").unwrap();
    after.entity_mut(reshaped).unwrap().components = vec![Component::Shape(Shape {
        size: [3.0, 4.0, 5.0],
        ..Shape::default()
    })];
    // Another tag.
    let retagged = after.find("Enemy 20").unwrap();
    let entity = after.entity_mut(retagged).unwrap();
    entity.components = vec![
        Component::Shape(Shape::default()),
        Component::Tags(Tags {
            tags: vec!["enemy".into(), "team:blue".into()],
        }),
        Component::Health(Health::default()),
    ];
    // Added.
    after
        .add_entity(EntityDraft {
            name: "Tower".into(),
            position: [500.0, 0.0, 500.0],
            layer: Some("props".into()),
            components: vec![
                Component::Shape(Shape::default()),
                Component::Tags(Tags {
                    tags: vec!["tower".into()],
                }),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let done = index.rebuild_for(&after, Some(&project), &key(2)).unwrap();
    assert_eq!(
        done,
        Rebuilt {
            entities: 300,
            prefabs: 0,
            written: 5,
            removed: 1,
            anew: false
        }
    );
    assert!(index.is_current(&key(2)).unwrap());
    assert!(!index.is_current(&key(1)).unwrap());
    // The oracle: every table of the index kept up to date is the one of an index made anew.
    let mut fresh = Index::open(None).unwrap();
    let made = fresh.rebuild_for(&after, Some(&project), &key(2)).unwrap();
    assert!(made.anew && made.written == 300);
    for sql in [
        "SELECT * FROM entities ORDER BY id",
        "SELECT * FROM entity_tags ORDER BY entity_id, tag",
        "SELECT * FROM entity_components ORDER BY entity_id, type",
        "SELECT * FROM prefabs ORDER BY id",
        "SELECT * FROM meta ORDER BY key",
    ] {
        assert_eq!(
            index.query(sql, MAX_ROWS).unwrap(),
            fresh.query(sql, MAX_ROWS).unwrap(),
            "{sql}"
        );
    }
    // Back to the first world: what differed is written again, and the same way.
    let back = index.rebuild_for(&before, Some(&project), &key(1)).unwrap();
    assert_eq!(
        (back.written, back.removed, back.anew),
        (5, 1, false),
        "moved back, renamed back, reshaped back, retagged back and the removed one back; the added one gone"
    );
    let mut fresh = Index::open(None).unwrap();
    fresh.rebuild_for(&before, Some(&project), &key(1)).unwrap();
    for sql in [
        "SELECT * FROM entities ORDER BY id",
        "SELECT * FROM entity_tags ORDER BY entity_id, tag",
        "SELECT * FROM entity_components ORDER BY entity_id, type",
    ] {
        assert_eq!(
            index.query(sql, MAX_ROWS).unwrap(),
            fresh.query(sql, MAX_ROWS).unwrap(),
            "{sql}"
        );
    }
}

#[test]
fn an_index_that_cannot_be_read_is_removed_and_made_anew_with_a_warning() {
    let world = town(50);
    let project = project_of(&world);
    let dir = Folder::new("corrupt");
    std::fs::create_dir_all(dir.path().join(INDEX_DIR)).unwrap();
    std::fs::write(dir.file(), b"not a database at all\n").unwrap();
    let mut index = Index::open(Some(dir.path())).unwrap();
    let warning = index.take_warning().unwrap();
    assert!(
        warning.contains("could not be read") && warning.contains("made anew"),
        "{warning}"
    );
    assert_eq!(index.take_warning(), None, "said once");
    assert!(!index.is_current(&key(3)).unwrap());
    index.rebuild_for(&world, Some(&project), &key(3)).unwrap();
    assert_eq!(count(&index, "entities"), 50);
    assert!(index.is_current(&key(3)).unwrap());
    // An empty file is a database with nothing in it: no problem, and nothing to reuse.
    let dir = Folder::new("empty-file");
    std::fs::create_dir_all(dir.path().join(INDEX_DIR)).unwrap();
    std::fs::write(dir.file(), b"").unwrap();
    let mut index = Index::open(Some(dir.path())).unwrap();
    assert_eq!(index.take_warning(), None);
    assert!(!index.is_current(&key(3)).unwrap());
}

/// Runs a Turso future to completion, as the index does.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::yield_now();
    }
}

#[test]
fn an_index_of_the_layout_before_the_key_is_made_anew() {
    // The tables as they were before the key (no `meta`, no `print` column), with rows.
    let dir = Folder::new("old-layout");
    std::fs::create_dir_all(dir.path().join(INDEX_DIR)).unwrap();
    let db =
        block_on(turso::Builder::new_local(&dir.file().display().to_string()).build()).unwrap();
    let connection = db.connect().unwrap();
    for statement in [
        "CREATE TABLE entities (id INTEGER PRIMARY KEY, key TEXT, name TEXT NOT NULL, layer TEXT, \
         pack TEXT, prefab TEXT, parent INTEGER, x REAL NOT NULL, y REAL NOT NULL, z REAL NOT NULL, \
         rotation_y_deg REAL NOT NULL, pitch_deg REAL NOT NULL, roll_deg REAL NOT NULL, scale REAL NOT NULL, tags TEXT NOT NULL, components TEXT NOT NULL)",
        "CREATE TABLE entity_tags (entity_id INTEGER NOT NULL, tag TEXT NOT NULL)",
        "CREATE TABLE entity_components (entity_id INTEGER NOT NULL, type TEXT NOT NULL, data TEXT NOT NULL)",
        "CREATE TABLE prefabs (id TEXT PRIMARY KEY, name TEXT NOT NULL, pack TEXT, components TEXT NOT NULL, \
         instances INTEGER NOT NULL)",
        "INSERT INTO entities VALUES (1, NULL, 'Old row', NULL, NULL, NULL, NULL, 0, 0, 0, 0, 0, 0, 1, \
         '[]', '[]')",
    ] {
        block_on(connection.execute(statement, ())).unwrap();
    }
    drop(connection);
    drop(db);
    let world = town(50);
    let project = project_of(&world);
    let mut index = Index::open(Some(dir.path())).unwrap();
    assert_eq!(index.take_warning(), None, "the file is a database");
    assert!(
        !index.is_current(&key(5)).unwrap(),
        "it says nothing about its files"
    );
    let done = index.rebuild_for(&world, Some(&project), &key(5)).unwrap();
    assert_eq!((done.entities, done.written, done.anew), (50, 50, true));
    assert!(index.take_warning().is_none(), "made anew on purpose");
    assert_eq!(count(&index, "entities"), 50, "the old row is gone");
    assert!(index.is_current(&key(5)).unwrap());
    let names = index
        .query("SELECT name FROM entities WHERE name = 'Old row'", 10)
        .unwrap();
    assert!(names.rows.is_empty());
}

#[test]
fn a_truncated_index_is_made_anew_with_a_warning() {
    let world = town(2_000);
    let project = project_of(&world);
    let dir = Folder::new("truncated");
    {
        let mut index = Index::open(Some(dir.path())).unwrap();
        index.rebuild_for(&world, Some(&project), &key(9)).unwrap();
    }
    let file = dir.file();
    // Half of the first page is left, and the journal beside it is gone: no database.
    let full = std::fs::metadata(&file).unwrap().len();
    assert!(full >= 4096, "{full} bytes");
    truncate(&file, full / 2);
    let mut index = Index::open(Some(dir.path())).unwrap();
    let mut warning = index.take_warning();
    // Whether the open said so or the rebuild does, the rows are made anew and complete.
    let done = index.rebuild_for(&world, Some(&project), &key(9)).unwrap();
    if warning.is_none() {
        warning = index.take_warning();
    }
    assert!(
        warning.is_some(),
        "a cut file is made anew, and says so: {warning:?} {done:?}"
    );
    assert_eq!(
        (done.entities, done.written, done.anew),
        (2_000, 2_000, true)
    );
    assert_eq!(count(&index, "entities"), 2_000);
    assert_eq!(count(&index, "entity_components"), 2_400);
    assert!(index.is_current(&key(9)).unwrap());
    assert_eq!(index.take_warning(), None, "said once");
    drop(index);
    // The first page whole and every other page gone: no row is left to reuse, so nothing may
    // be taken for current, and the rows are complete again.
    {
        let mut index = Index::open(Some(dir.path())).unwrap();
        index.rebuild_for(&world, Some(&project), &key(10)).unwrap();
    }
    truncate(&file, 4096);
    let mut index = Index::open(Some(dir.path())).unwrap();
    let mut warning = index.take_warning();
    assert!(
        !index.is_current(&key(10)).unwrap_or(false),
        "a file without its rows is not current"
    );
    let done = index.rebuild_for(&world, Some(&project), &key(10)).unwrap();
    if warning.is_none() {
        warning = index.take_warning();
    }
    eprintln!("a file without its pages: {warning:?} {done:?}");
    assert_eq!((done.entities, done.anew), (2_000, true));
    assert_eq!(count(&index, "entities"), 2_000);
    assert_eq!(count(&index, "entity_components"), 2_400);
    assert!(index.is_current(&key(10)).unwrap());
}

/// Cuts `file` down to `len` bytes, and removes the journal beside it.
fn truncate(file: &std::path::Path, len: u64) {
    let kept = std::fs::OpenOptions::new()
        .write(true)
        .truncate(false)
        .open(file)
        .unwrap();
    kept.set_len(len).unwrap();
    drop(kept);
    for side in ["-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(std::path::PathBuf::from(format!(
            "{}{side}",
            file.display()
        )));
    }
}

#[test]
fn two_indexes_of_one_file_see_what_the_other_committed() {
    let world = town(40);
    let project = project_of(&world);
    let dir = Folder::new("two");
    let mut first = Index::open(Some(dir.path())).unwrap();
    first.rebuild_for(&world, Some(&project), &key(1)).unwrap();
    // Another process opens the same file while the first still holds it.
    let mut second = Index::open(Some(dir.path())).unwrap();
    assert!(second.is_current(&key(1)).unwrap());
    let mut other = world.clone();
    other.remove_entity(other.find("Crate 1").unwrap()).unwrap();
    let done = second.rebuild_for(&other, Some(&project), &key(2)).unwrap();
    assert_eq!((done.written, done.removed, done.anew), (0, 1, false));
    // The first sees the second's rows, not its own.
    assert!(!first.is_current(&key(1)).unwrap());
    assert_eq!(count(&first, "entities"), 39);
    let back = first.rebuild_for(&world, Some(&project), &key(1)).unwrap();
    assert_eq!((back.written, back.removed), (1, 0));
    assert_eq!(count(&second, "entities"), 40);
    assert!(!second.is_current(&key(2)).unwrap());
}

#[test]
fn a_rebuild_of_ten_thousand_entities_is_measured() {
    let world = town(10_000);
    let mut index = Index::open(None).unwrap();
    let start = std::time::Instant::now();
    let done = index.rebuild(&world, None).unwrap();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    eprintln!("rebuild of {} entities: {ms:.1} ms", done.entities);
    assert_eq!(done.entities, 10_000);
    // Brought up to date with the same world: no row is written.
    let start = std::time::Instant::now();
    let same = index.rebuild_for(&world, None, &key(1)).unwrap();
    eprintln!(
        "compared with the same world, {} rows written: {:.1} ms",
        same.written,
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(same.written, 0);
    // And with one entity moved.
    let mut moved = world.clone();
    let id = moved.find("Crate 1234").unwrap();
    moved.entity_mut(id).unwrap().position = [9.0, 1.0, 9.0];
    let start = std::time::Instant::now();
    let changed = index.rebuild_for(&moved, None, &key(2)).unwrap();
    eprintln!(
        "compared with one entity moved, {} rows written: {:.1} ms",
        changed.written,
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!((changed.written, changed.removed), (1, 0));
    let start = std::time::Instant::now();
    let answer = index
        .query(
            "SELECT e.id FROM entities e JOIN entity_tags t ON t.entity_id = e.id WHERE t.tag = 'enemy'",
            MAX_ROWS,
        )
        .unwrap();
    eprintln!(
        "tag query over 10 000 entities: {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(answer.rows.len(), 1000);
    assert!(!answer.truncated, "exactly 1000 enemies");
}

/// Every table of `index` against one made anew for the same world: the same.
fn reads_as_made_anew(index: &Index, world: &World, project: &Project, key: &str) {
    let mut fresh = Index::open(None).unwrap();
    fresh.rebuild_for(world, Some(project), key).unwrap();
    for sql in [
        "SELECT * FROM entities ORDER BY id",
        "SELECT * FROM entity_tags ORDER BY entity_id, tag",
        "SELECT * FROM entity_components ORDER BY entity_id, type",
        "SELECT * FROM prefabs ORDER BY id",
        "SELECT * FROM stale",
    ] {
        assert_eq!(
            index.query(sql, MAX_ROWS).unwrap(),
            fresh.query(sql, MAX_ROWS).unwrap(),
            "{sql}"
        );
    }
}

#[test]
fn past_a_share_of_the_world_the_tables_are_made_anew_instead() {
    let before = town(5_000);
    let project = project_of(&before);
    let dir = Folder::new("cap");
    let mut index = Index::open(Some(dir.path())).unwrap();
    index.rebuild_for(&before, Some(&project), &key(1)).unwrap();
    let ids: Vec<_> = before.entities().map(|e| e.id).collect();
    // 1 900 moved: under the cap (2 000; a sixteenth of 5 000 is less), so their rows are
    // written one by one where they lie, and the rest is kept.
    let mut some = before.clone();
    for id in ids.iter().take(1_900) {
        some.entity_mut(*id).unwrap().position[0] += 1.0;
    }
    let done = index.rebuild_for(&some, Some(&project), &key(2)).unwrap();
    assert_eq!(
        (done.entities, done.written, done.removed, done.anew),
        (5_000, 1_900, 0, false)
    );
    assert_eq!(index.take_warning(), None);
    assert_eq!(count(&index, "stale"), 0, "emptied again");
    reads_as_made_anew(&index, &some, &project, &key(2));
    // 2 200 others moved: past the cap. The tables are made anew, the same answers, and no
    // warning: that is a choice, not a repair.
    let mut many = before.clone();
    for id in ids.iter().skip(2_500).take(2_200) {
        many.entity_mut(*id).unwrap().position[0] += 1.0;
    }
    let done = index.rebuild_for(&many, Some(&project), &key(3)).unwrap();
    assert_eq!(
        (done.entities, done.written, done.removed, done.anew),
        (5_000, 5_000, 0, true)
    );
    assert_eq!(index.take_warning(), None, "made anew on purpose");
    reads_as_made_anew(&index, &many, &project, &key(3));
    // Back to the first world: those 2 200 differ, past the cap: made anew too. The same
    // world again: nothing is written.
    let back = index.rebuild_for(&before, Some(&project), &key(1)).unwrap();
    assert_eq!((back.written, back.anew), (5_000, true));
    let same = index.rebuild_for(&before, Some(&project), &key(1)).unwrap();
    assert_eq!((same.written, same.removed, same.anew), (0, 0, false));
}
