//! A project split in cells opens from the cells round a view first and the rest after
//! (`docs/design/streaming.md`, *Opening from the cells' files*): the near cells are read and
//! loaded, a picture is drawn from them at once, and before any other command the rest is
//! read and the project is whole, with the world a whole open gives.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host_in, host_with_pictures, ok};
use gamecraft_automation::Host;
use gamecraft_project::Project;
use gamecraft_world::{Component, EntityDraft, Shape, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// A block at the centre of each cell of a 5 x 5 grid of 64 m cells, "Block cx cz".
fn blocks() -> World {
    let mut world = World::new("Blocks", 7);
    for cx in -2..=2 {
        for cz in -2..=2 {
            world
                .add_entity(EntityDraft {
                    name: format!("Block {cx} {cz}"),
                    position: [
                        f64::from(cx) * 64.0 + 32.0,
                        0.0,
                        f64::from(cz) * 64.0 + 32.0,
                    ],
                    components: vec![Component::Shape(Shape::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
    }
    world
}

/// The blocks on disk as the project `game`, in cells of 64 m (`Some`) or in one file per
/// layer (`None`).
fn on_disk(dir: &TempDir, cell_size_m: Option<f64>) {
    let (_, saving) =
        Project::create_cells("game", "Game", "main", &blocks(), cell_size_m).unwrap();
    for (path, text) in &saving.plan.writes {
        let file = dir.join("game").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
}

/// Every file under `dir` with its text, by relative path.
fn files(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                out.insert(rel, std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// `[[cx, cz], ...]` of a list.
fn cells_of(value: &Value) -> Vec<(i32, i32)> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let pair = c.as_array().unwrap();
            (
                pair[0].as_i64().unwrap() as i32,
                pair[1].as_i64().unwrap() as i32,
            )
        })
        .collect()
}

/// The cells within 80 m of the centre of cell (0, 0), nearest first, as near as each other
/// by x then z: the 3 x 3 square round it.
const ROUND: [(i32, i32); 9] = [
    (0, 0),
    (-1, 0),
    (0, -1),
    (0, 1),
    (1, 0),
    (-1, -1),
    (-1, 1),
    (1, -1),
    (1, 1),
];

/// Opens the blocks round the centre of cell (0, 0).
fn open_near(h: &mut Host) -> Value {
    ok(
        h,
        "project.open",
        json!({"path": "game", "near": [32, 32], "radius_m": 80}),
    )
}

/// An edit of the blocks: one added in a cell of the round, one moved in a cell beyond it,
/// one removed beyond it too.
fn edit(h: &mut Host) {
    ok(
        h,
        "entity.add",
        json!({"name": "New", "position": [10, 0, 10], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
    );
    ok(
        h,
        "entity.set",
        json!({"id": "Block 2 2", "position": [-100, 0, -100]}),
    );
    ok(h, "entity.remove", json!({"id": "Block -2 -2"}));
}

#[test]
fn a_project_opens_from_the_cells_round_a_view_and_the_rest_before_any_other_command() {
    let dir = TempDir::new("open-cells");
    on_disk(&dir, Some(64.0));
    let mut h = host_in(&dir);
    let opened = open_near(&mut h);
    assert_eq!(opened["entities"], 9);
    assert_eq!(opened["near"]["at"], json!([32.0, 32.0]));
    assert_eq!(opened["near"]["radius_m"], 80.0);
    assert_eq!(cells_of(&opened["near"]["read_first"]), ROUND.to_vec());
    assert_eq!(opened["near"]["unread"], 16);
    assert_eq!(opened["warnings"], json!([]));
    assert_eq!(opened["cell_size_m"], 64.0);

    // A picture is drawn from the cells read so far, and says so; the rest stays unread.
    let (mut h, seen) = host_with_pictures(h);
    let picture = ok(&mut h, "view.render", json!({}));
    assert_eq!(seen.borrow().len(), 1);
    assert_eq!(seen.borrow()[0].world.entity_count(), 9);
    assert_eq!(
        picture["near"],
        json!({"read_first": ROUND.iter().map(|(x, z)| [*x, *z]).collect::<Vec<_>>(), "entities": 9, "unread": 16})
    );
    ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "eye": [32, 0, 32], "radius_m": 80}),
    );
    assert_eq!(
        h.project()
            .unwrap()
            .0
            .partial()
            .map_or(0, |cells| cells.len()),
        9,
        "the rest is still unread"
    );

    // Any other command reads the rest first: the project is whole from then on, and saves.
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["entities"], 25);
    assert_eq!(info["cells"], Value::Null);
    assert_eq!(cells_of(&info["opened_in_parts"]["near"]), ROUND.to_vec());
    assert_eq!(info["opened_in_parts"]["radius_m"], 80.0);
    assert!(info["opened_in_parts"]["rest_ms"].is_number());
    assert_eq!(info["changes"]["entities_added"], 0);
    edit(&mut h);
    let saved = ok(&mut h, "project.save", json!({}));
    assert_eq!(
        saved["written"],
        json!([
            "worlds/main/layers/main/-2_-2.json",
            "worlds/main/layers/main/0_0.json"
        ]),
        "{saved}"
    );
    assert_eq!(
        saved["removed"],
        json!(["worlds/main/layers/main/2_2.json"])
    );
}

#[test]
fn the_whole_is_the_world_a_whole_open_gives() {
    let dir = TempDir::new("open-cells-whole");
    on_disk(&dir, Some(64.0));
    let mut h = host_in(&dir);
    open_near(&mut h);
    // By name, since the ids of the part are not the whole's.
    ok(&mut h, "sim.start", json!({}));
    let hash = ok(&mut h, "sim.state", json!({}))["hash"].clone();
    let mut whole = host_in(&dir);
    ok(&mut whole, "project.open", json!({"path": "game"}));
    ok(&mut whole, "sim.start", json!({}));
    assert_eq!(ok(&mut whole, "sim.state", json!({}))["hash"], hash);
}

#[test]
fn a_picture_from_the_cells_read_so_far_names_no_entity_by_id() {
    let dir = TempDir::new("open-cells-ids");
    on_disk(&dir, Some(64.0));
    let mut h = host_in(&dir);
    open_near(&mut h);
    let (mut h, seen) = host_with_pictures(h);
    for (what, params) in [
        ("follow", json!({"follow": {"entity": 3}})),
        ("camera", json!({"camera": {"entity": 3}})),
        ("for", json!({"ui": "inventory", "for": 3})),
    ] {
        let e = err(&mut h, "view.render", params);
        assert!(e.contains(&format!("`{what}`")), "{e}");
        assert!(e.contains("not the whole's"), "{e}");
        assert!(e.contains("by name"), "{e}");
    }
    // A refusal reads nothing: the rest is still unread.
    let by_name = ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": "Block 0 0"}}),
    );
    assert_eq!(by_name["near"]["unread"], 16);
    assert_eq!(seen.borrow().len(), 1);
}

#[test]
fn the_round_is_checked_and_a_project_without_cells_opens_whole_with_a_word() {
    let dir = TempDir::new("open-cells-checked");
    on_disk(&dir, Some(64.0));
    let mut h = host_in(&dir);
    for (params, word) in [
        (
            json!({"path": "game", "near": [32, 32], "cells": [[0, 0]]}),
            "not both",
        ),
        (json!({"path": "game", "near": [32]}), "`near`"),
        (json!({"path": "game", "near": "origin"}), "`near`"),
        (
            json!({"path": "game", "near": [32, 32], "radius_m": 0}),
            "`radius_m`",
        ),
        (
            json!({"path": "game", "near": [32, 32], "radius_m": 20000}),
            "`radius_m`",
        ),
    ] {
        let e = err(&mut h, "project.open", params.clone());
        assert!(e.contains(word), "{e}");
        assert!(
            err(&mut h, "project.info", json!({})).contains("no project is open"),
            "a refused open leaves nothing open: {params}"
        );
    }
    // The default radius takes every cell of this small project: nothing is left to read,
    // and the project is whole at once.
    let all = ok(
        &mut h,
        "project.open",
        json!({"path": "game", "near": [32, 32]}),
    );
    assert_eq!(all["near"]["radius_m"], 2000.0);
    assert_eq!(all["near"]["read_first"].as_array().unwrap().len(), 25);
    assert_eq!(all["near"]["unread"], 0);
    assert_eq!(all["entities"], 25);
    assert_eq!(ok(&mut h, "project.save", json!({}))["unchanged"], true);

    // One file per layer: there are no cells to read first. It opens whole and says so.
    let plain = TempDir::new("open-cells-plain");
    on_disk(&plain, None);
    let mut h = host_in(&plain);
    let opened = ok(
        &mut h,
        "project.open",
        json!({"path": "game", "near": [32, 32]}),
    );
    assert_eq!(opened["entities"], 25);
    assert_eq!(opened["near"], Value::Null);
    assert_eq!(
        opened["warnings"],
        json!([
            "the world `main` is not saved in cells, so there were no cells to read round \
                the view first: the project was opened whole (nothing is lost by it)"
        ])
    );
    assert_eq!(ok(&mut h, "project.save", json!({}))["unchanged"], true);
}

#[test]
fn a_project_opened_in_parts_saves_what_one_opened_whole_saves() {
    let a = TempDir::new("open-cells-a");
    on_disk(&a, Some(64.0));
    let mut whole = host_in(&a);
    ok(&mut whole, "project.open", json!({"path": "game"}));
    edit(&mut whole);
    ok(&mut whole, "project.save", json!({}));

    let b = TempDir::new("open-cells-b");
    on_disk(&b, Some(64.0));
    let h = host_in(&b);
    let (mut h, seen) = host_with_pictures(h);
    open_near(&mut h);
    ok(&mut h, "view.render", json!({}));
    assert_eq!(seen.borrow()[0].world.entity_count(), 9);
    // The first of these reads the rest; an entity beyond the round is found as it is whole.
    edit(&mut h);
    ok(&mut h, "project.save", json!({}));
    assert_eq!(files(&b.join("game")), files(&a.join("game")));
    let again = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(again["entities"], 25);
}

#[test]
fn a_failed_open_leaves_the_part_as_it_was_with_its_rest_waiting() {
    let dir = TempDir::new("open-cells-failed-open");
    on_disk(&dir, Some(64.0));
    let mut h = host_in(&dir);
    open_near(&mut h);

    // An open that fails replaces nothing: the part stays open and its rest is still read
    // before the next command, which finds the whole world.
    let e = err(&mut h, "project.open", json!({"path": "nowhere"}));
    assert!(e.contains("nowhere"), "{e}");
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["entities"], 25);
    assert_eq!(cells_of(&info["opened_in_parts"]["near"]), ROUND.to_vec());
}

#[test]
fn a_rest_that_does_not_read_keeps_the_part_until_its_file_is_fixed() {
    let dir = TempDir::new("open-cells-broken");
    on_disk(&dir, Some(64.0));
    // The farthest cell of the world, read last of the rest, is no longer JSON.
    let far = dir.join("game").join("worlds/main/layers/main/2_2.json");
    let good = std::fs::read_to_string(&far).unwrap();
    std::fs::write(&far, "{\"gamecraft_layer\": 1\n").unwrap();
    let mut h = host_in(&dir);
    open_near(&mut h);
    let (mut h, seen) = host_with_pictures(h);
    assert_eq!(ok(&mut h, "view.render", json!({}))["near"]["unread"], 16);
    assert_eq!(seen.borrow()[0].world.entity_count(), 9);

    // The first command that is not a picture reads the rest up to the broken file and
    // fails naming it; what it read stays read.
    let e = err(&mut h, "project.info", json!({}));
    assert!(e.contains("2_2.json"), "{e}");
    assert_eq!(ok(&mut h, "view.render", json!({}))["near"]["unread"], 1);

    // The part stays a part: every other command reads the rest first and says the same
    // error, so nothing else runs on it, the save included.
    for (command, params) in [
        ("project.info", json!({})),
        ("project.save", json!({})),
        ("entity.add", json!({"name": "Nope"})),
    ] {
        let e = err(&mut h, command, params);
        assert!(e.contains("2_2.json"), "{command}: {e}");
    }

    // The file mended, the next command goes on from there and the whole is open.
    std::fs::write(&far, good).unwrap();
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["entities"], 25);
    assert!(info["opened_in_parts"]["rest_ms"].is_number());
    ok(&mut h, "project.save", json!({}));
}

/// The blocks with a player's character at the centre of cell (1, 1), on disk in cells of
/// 64 m as the project `game`: its save records where the start view stands.
fn on_disk_with_a_player(dir: &TempDir) {
    let mut world = blocks();
    world
        .add_entity(EntityDraft {
            name: "Player".into(),
            position: [96.0, 0.0, 96.0],
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let (_, saving) = Project::create_cells("game", "Game", "main", &world, Some(64.0)).unwrap();
    for (path, text) in &saving.plan.writes {
        let file = dir.join("game").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
}

/// The 3 x 3 square of cells round cell (1, 1), nearest first.
fn round_the_player() -> Vec<(i32, i32)> {
    ROUND.iter().map(|(x, z)| (x + 1, z + 1)).collect()
}

/// What a window does: the project opens from the cells round the start view its world
/// records, found without reading a cell; a picture is drawn from them; the rest is read
/// before anything else, and the view walking out then brings the next cells in.
#[test]
fn a_project_opens_at_the_start_its_world_records_and_streams_outwards() {
    let dir = TempDir::new("open-cells-start");
    on_disk_with_a_player(&dir);
    let world_json: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("game/worlds/main/world.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(world_json["start"], json!([96.0, 96.0]), "{world_json}");

    let mut h = host_in(&dir);
    let opened = ok(
        &mut h,
        "project.open",
        json!({"path": "game", "at_start": true, "radius_m": 80}),
    );
    assert_eq!(opened["near"]["at"], json!([96.0, 96.0]));
    assert_eq!(opened["near"]["from"], "start");
    assert_eq!(cells_of(&opened["near"]["read_first"]), round_the_player());
    // 9 of the 25 cell files were read, 16 wait: the records held are those 9 cells'.
    assert_eq!(opened["near"]["unread"], 16);
    assert_eq!(opened["entities"], 10, "nine blocks and the player");
    assert_eq!(opened["warnings"], json!([]));

    // A picture from the start view, of the part.
    let (mut h, seen) = host_with_pictures(h);
    let picture = ok(
        &mut h,
        "view.render",
        json!({"follow": {"entity": "Player"}}),
    );
    assert_eq!(seen.borrow()[0].world.entity_count(), 10);
    assert_eq!(picture["near"]["unread"], 16);
    let out = ok(
        &mut h,
        "view.streaming",
        json!({"on": true, "eye": [96, 0, 96], "radius_m": 80, "band_m": 0, "cell_m": 64}),
    );
    // The cells that are resident are the cells that were read (the report lists them by
    // x then z).
    let mut read_first = round_the_player();
    read_first.sort_unstable();
    assert_eq!(cells_of(&out["resident"]), read_first);
    assert_eq!(
        h.project()
            .unwrap()
            .0
            .partial()
            .map_or(0, |cells| cells.len()),
        9,
        "the rest is still unread"
    );

    // The game starts: the rest is read, and the world is the whole one.
    ok(&mut h, "sim.start", json!({}));
    assert_eq!(ok(&mut h, "project.info", json!({}))["entities"], 26);
    // The view walks out to the far corner: the cells round it come in, none of which was
    // read first.
    let out = ok(&mut h, "view.streaming", json!({"eye": [-96, 0, -96]}));
    let resident = cells_of(&out["resident"]);
    assert!(resident.contains(&(-2, -2)), "{resident:?}");
    assert!(
        resident
            .iter()
            .all(|cell| !round_the_player().contains(cell)),
        "{resident:?}"
    );
}

#[test]
fn the_start_is_recorded_by_a_save_and_a_world_without_one_opens_whole() {
    // No character and no camera with a place: nothing is recorded, and the open is whole.
    let dir = TempDir::new("open-cells-no-start");
    on_disk(&dir, Some(64.0));
    let text = std::fs::read_to_string(dir.join("game/worlds/main/world.json")).unwrap();
    assert!(!text.contains("\"start\""), "{text}");
    let mut h = host_in(&dir);
    let opened = ok(
        &mut h,
        "project.open",
        json!({"path": "game", "at_start": true}),
    );
    assert_eq!(opened["near"], Value::Null);
    assert_eq!(opened["entities"], 25);
    let warning = opened["warnings"][0].as_str().unwrap();
    assert!(warning.contains("records no start"), "{warning}");
    assert!(warning.contains("opened whole"), "{warning}");

    // `at_start` stands alone.
    for with in [json!({"near": [0, 0]}), json!({"cells": [[0, 0]]})] {
        let mut params = json!({"path": "game", "at_start": true});
        params
            .as_object_mut()
            .unwrap()
            .extend(with.as_object().unwrap().clone());
        let e = err(&mut h, "project.open", params);
        assert!(e.contains("`at_start`"), "{e}");
    }
    let e = err(
        &mut h,
        "project.open",
        json!({"path": "game", "at_start": "yes"}),
    );
    assert!(e.contains("at_start"), "{e}");

    // A player that moves: the next save records the new start, and one more writes nothing.
    let dir = TempDir::new("open-cells-start-moves");
    on_disk_with_a_player(&dir);
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(
        ok(&mut h, "project.save", json!({}))["written"],
        json!([]),
        "a save of what was opened writes nothing"
    );
    ok(
        &mut h,
        "entity.set",
        json!({"id": "Player", "position": [-100, 0, -100]}),
    );
    let saved = ok(&mut h, "project.save", json!({}));
    let written = saved["written"].as_array().unwrap();
    assert!(
        written.contains(&json!("worlds/main/world.json")),
        "{saved}"
    );
    let world_json: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("game/worlds/main/world.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(world_json["start"], json!([-100.0, -100.0]));
    assert_eq!(ok(&mut h, "project.save", json!({}))["written"], json!([]));

    // A `start` that is no place is refused, naming the field.
    let path = dir.join("game/worlds/main/world.json");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("-100.0,", "\"west\",")).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(e.contains("`start`"), "{e}");
}
