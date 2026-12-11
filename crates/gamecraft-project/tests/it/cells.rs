//! Layers split into spatial cells: one file per cell, entities placed by their root, the same
//! world back, partial loads and the area query.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{apply, canonical, load_one, pack_of};
use gamecraft_project::{
    Cell, DEFAULT_CELL_SIZE_M, DEFAULT_RADIUS_M, PackSource, Project, Streamer, StreamingSettings,
    cells_in_area, cells_round, check_layer_file,
};
use gamecraft_world::{Component, EntityDraft, Prefab, PrefabChild, Shape, Spawn, World};
use std::collections::BTreeSet;

/// Lots in a row along x, each with a wall 30 m to its east, and rocks on their own.
fn town() -> World {
    let mut w = World::new("Town", 4);
    w.put_prefab(Prefab {
        id: "lot".into(),
        name: "Lot".into(),
        components: vec![Component::Shape(Shape::default())],
        children: vec![PrefabChild {
            name: "Far wall".into(),
            offset: [30.0, 0.0, 0.0],
            rotation_y_deg: 0.0,
            prefab: None,
            components: vec![Component::Shape(Shape::default())],
        }],
    })
    .unwrap();
    for i in 0..6 {
        w.spawn_prefab(
            "lot",
            Spawn {
                name: Some(format!("Lot {i}")),
                position: [f64::from(i) * 50.0 - 100.0, 0.0, f64::from(i % 3) * 40.0],
                rotation_y_deg: 90.0,
                layer: Some("town".into()),
                ..Spawn::default()
            },
        )
        .unwrap();
    }
    for i in 0..4 {
        w.add_entity(EntityDraft {
            name: format!("Rock {i}"),
            position: [f64::from(i) * 70.0, 0.0, -90.0],
            layer: Some("rocks".into()),
            components: vec![Component::Shape(Shape::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

fn celled(size: f64) -> (PackSource, Project, World) {
    let world = town();
    let (mut project, saving) =
        Project::create_cells("town", "Town", "main", &world, Some(size)).unwrap();
    let source = pack_of("town", &saving.plan);
    project.finish_save(saving);
    (source, project, world)
}

fn cell_files(source: &PackSource) -> Vec<&str> {
    source
        .files
        .keys()
        .filter(|p| p.contains("/layers/"))
        .map(String::as_str)
        .collect()
}

#[test]
fn cells_name_themselves_and_cover_areas() {
    let c = Cell { x: 3, z: -2 };
    assert_eq!(c.to_string(), "3_-2");
    assert_eq!(Cell::parse("3_-2"), Some(c));
    for bad in ["+3_-2", "03_1", "3", "3_x", "3_1_2", "_1", ""] {
        assert_eq!(Cell::parse(bad), None, "{bad}");
    }
    assert_eq!(Cell::of(-0.5, 511.9, 512.0), Cell { x: -1, z: 0 });
    assert_eq!(Cell::of(f64::NAN, 1e300, 16.0), Cell { x: 0, z: i32::MAX });
    let around = cells_in_area([-600.0, -10.0], [600.0, 10.0], DEFAULT_CELL_SIZE_M).unwrap();
    assert_eq!(around.len(), 4 * 2);
    assert_eq!(around[0], Cell { x: -2, z: -1 });
    // Corners in any order.
    assert_eq!(
        cells_in_area([600.0, 10.0], [-600.0, -10.0], 512.0).unwrap(),
        around
    );
    assert!(
        cells_in_area([0.0; 2], [1e6, 1e6], 16.0).is_err(),
        "too many"
    );
    assert!(cells_in_area([0.0; 2], [f64::NAN, 0.0], 512.0).is_err());
    assert!(
        cells_in_area([0.0; 2], [1.0, 1.0], 1.0).is_err(),
        "a cell too small"
    );
}

#[test]
fn a_world_in_cells_has_one_file_per_cell_and_children_go_with_their_root() {
    let (source, _, world) = celled(64.0);
    let files = cell_files(&source);
    assert!(files.iter().all(|f| f.split('/').count() == 5), "{files:?}");
    assert!(
        files.contains(&"worlds/main/layers/town/-2_0.json"),
        "{files:?}"
    );
    let world_json = &source.files["worlds/main/world.json"];
    assert!(world_json.contains("\"cell_size_m\": 64.0"), "{world_json}");
    // Each lot's far wall (30 m east, often in the next cell) is in its lot's file.
    for text in source.files.values().filter(|t| t.contains("lot-")) {
        let lots = text.matches("\"prefab\":\"lot\"").count();
        let walls = text.matches("\"parent\":\"lot-").count();
        assert_eq!(lots, walls, "{text}");
    }
    let (project, loaded) = load_one("town", &source);
    assert_eq!(canonical(&loaded), canonical(&world));
    assert_eq!(project.cell_size(), Some(64.0));
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    // Deterministic: the same world gives the same files, byte for byte.
    let (again, _, _) = celled(64.0);
    assert_eq!(again.files, source.files);
    // And a second load is the very same world (ids included).
    let (_, reloaded) = load_one("town", &source);
    assert_eq!(reloaded, loaded);
    assert_eq!(reloaded.to_json().unwrap(), loaded.to_json().unwrap());
}

#[test]
fn moving_an_entity_rewrites_only_the_cells_it_left_and_entered() {
    let (mut source, _, _) = celled(64.0);
    // The project as opened: its ids are the ones a load gives.
    let (project, mut world) = load_one("town", &source);
    let rock = world.entities().find(|e| e.name == "Rock 0").unwrap().id;
    world.place_entity(rock, [300.0, 0.0, 300.0], 0.0).unwrap();
    let saving = project.plan_save(&world).unwrap();
    let written: Vec<&str> = saving.plan.writes.keys().map(String::as_str).collect();
    assert_eq!(
        written,
        vec!["worlds/main/layers/rocks/4_4.json"],
        "{written:?}"
    );
    assert_eq!(
        saving.plan.removes,
        vec!["worlds/main/layers/rocks/0_-2.json"]
    );
    apply(&mut source, &saving.plan);
    let (_, back) = load_one("town", &source);
    assert_eq!(canonical(&back), canonical(&world));
}

#[test]
fn switching_between_cells_and_one_file_per_layer_moves_the_files() {
    let world = town();
    let (mut project, saving) = Project::create("town", "Town", "main", &world).unwrap();
    let mut source = pack_of("town", &saving.plan);
    project.finish_save(saving);
    let (mut project, loaded) = load_one("town", &source);
    project.set_cell_size(Some(128.0)).unwrap();
    let saving = project.plan_save(&loaded).unwrap();
    assert!(
        saving
            .plan
            .removes
            .contains(&"worlds/main/layers/town.json".to_string())
    );
    assert!(
        saving
            .plan
            .writes
            .keys()
            .any(|p| p.starts_with("worlds/main/layers/town/"))
    );
    assert!(saving.plan.writes.contains_key("worlds/main/world.json"));
    apply(&mut source, &saving.plan);
    let (mut project, back) = load_one("town", &source);
    assert_eq!(project.cell_size(), Some(128.0));
    assert_eq!(back, loaded, "the same world, the same ids");
    project.set_cell_size(None).unwrap();
    let saving = project.plan_save(&back).unwrap();
    assert!(
        saving
            .plan
            .writes
            .contains_key("worlds/main/layers/town.json")
    );
    assert!(
        saving
            .plan
            .removes
            .iter()
            .all(|p| p.contains("/layers/town/") || p.contains("/layers/rocks/"))
    );
    apply(&mut source, &saving.plan);
    assert!(!source.files.keys().any(|p| p.matches('/').count() == 4));
    let (mut project, again) = load_one("town", &source);
    assert_eq!(project.cell_size(), None);
    assert_eq!(again, loaded);
    assert!(project.set_cell_size(Some(1.0)).is_err());
}

#[test]
fn a_world_loads_in_part_by_cells_and_then_refuses_to_save() {
    let (source, _, world) = celled(64.0);
    let only: BTreeSet<Cell> = [Cell { x: -2, z: 0 }].into();
    let all = gamecraft_project::Project::load_cells(
        "town",
        &common::packs(vec![("town", source.clone())]),
        None,
        Some(&only),
    );
    let (project, part) = all.unwrap();
    let names: Vec<&str> = part.entities().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["Lot 0", "Far wall"], "{names:?}");
    assert!(part.entity_count() < world.entity_count());
    let err = project.plan_save(&part).unwrap_err().to_string();
    assert!(err.contains("open it whole"), "{err}");
    assert!(err.contains("`near`"), "{err}");
    let info = project.info(&part).unwrap();
    assert_eq!(info["cells"], serde_json::json!([[-2, 0]]));
    assert_eq!(info["changes"]["files"], serde_json::json!([]));
}

/// The cells round a view come nearest first, as near as each other by x then z: the order a
/// picture brings them in ([`Streamer`], one cell an update), and so the order their files
/// are read. A radius or a view that is not within the rule is refused, naming it.
#[test]
fn the_cells_round_a_view_are_the_streamer_s_nearest_first() {
    for (point, radius_m, size) in [
        ([10.0, 2.0, 10.0], 100.0, 64.0),
        ([-100.0, 0.0, 0.0], 100.0, 64.0),
        ([600.5, 30.0, -3.25], DEFAULT_RADIUS_M, DEFAULT_CELL_SIZE_M),
        ([0.0; 3], 16.0, 512.0),
    ] {
        let round = cells_round(point, radius_m, size).unwrap();
        let mut streamer = Streamer::new(StreamingSettings {
            radius_m,
            band_m: 0.0,
            cell_m: size,
            ..StreamingSettings::default()
        })
        .unwrap();
        let mut admitted = Vec::new();
        let mut before = BTreeSet::new();
        while streamer.update(point, Some(1)) {
            let now = streamer.resident().clone();
            let new: Vec<Cell> = now.difference(&before).copied().collect();
            assert_eq!(new.len(), 1, "one cell an update");
            admitted.push(new[0]);
            before = now;
        }
        assert_eq!(round, admitted, "the view at {point:?}");
        // Every cell of the round is within the radius.
        for cell in &round {
            let (lo_x, hi_x) = (f64::from(cell.x) * size, f64::from(cell.x + 1) * size);
            let (lo_z, hi_z) = (f64::from(cell.z) * size, f64::from(cell.z + 1) * size);
            let dx = (lo_x - point[0]).max(point[0] - hi_x).max(0.0);
            let dz = (lo_z - point[2]).max(point[2] - hi_z).max(0.0);
            assert!((dx * dx + dz * dz).sqrt() <= radius_m, "{cell:?}");
        }
        assert!(!round.is_empty());
    }
    assert_eq!(
        cells_round([32.0, 0.0, 32.0], 30.0, 64.0).unwrap(),
        vec![Cell { x: 0, z: 0 }],
        "a radius under half a cell, from the cell's centre: that cell only"
    );
    assert_eq!(
        cells_round([10.0, 0.0, 10.0], 40.0, 64.0).unwrap(),
        vec![
            Cell { x: 0, z: 0 },
            Cell { x: -1, z: 0 },
            Cell { x: 0, z: -1 },
            Cell { x: -1, z: -1 }
        ],
        "the same radius near a cell's corner: its neighbours by x, then z"
    );
    let err = cells_round([0.0; 3], 0.0, 64.0).unwrap_err().to_string();
    assert!(err.contains("`radius_m` 0"), "{err}");
    let err = cells_round([0.0; 3], 20_000.0, 16.0)
        .unwrap_err()
        .to_string();
    assert!(err.contains("`radius_m` 20000"), "{err}");
    let err = cells_round([f64::NAN, 0.0, 0.0], 100.0, 64.0)
        .unwrap_err()
        .to_string();
    assert!(err.contains("`near`"), "{err}");
}

/// Which world opens and the side of its cells are known from the `pack.json` and
/// `world.json` files alone: a host knows the grid before it reads any cell. The cell size is
/// the one the load gives (inherited from a dependency, dropped by a `null`, refused when bad).
#[test]
fn the_opening_knows_the_world_and_the_side_of_its_cells_before_any_cell_is_read() {
    let (source, project, _) = celled(64.0);
    let packs = common::packs(vec![("town", source.clone())]);
    let opening = Project::opening("town", &packs, None).unwrap();
    assert_eq!(opening.world, "main");
    assert_eq!(opening.cell_size_m, Some(64.0));
    assert_eq!(opening.packs, vec!["town".to_string()]);
    assert_eq!(opening.world, project.world());
    assert_eq!(opening.cell_size_m, project.cell_size());
    assert_eq!(
        Project::opening("town", &packs, Some("main")).unwrap(),
        opening
    );

    // One file per layer: no cells.
    let world = town();
    let (project, saving) = Project::create("town", "Town", "main", &world).unwrap();
    let plain = common::packs(vec![("town", common::pack_of("town", &saving.plan))]);
    let opening = Project::opening("town", &plain, None).unwrap();
    assert_eq!(opening.cell_size_m, None);
    assert_eq!(opening.cell_size_m, project.cell_size());

    // A dependency's cell size, the root's over it, and a `null` that drops it.
    let dependency = |fields: &str| {
        common::pack(
            "packs/d",
            &[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "d", "name": "D", "worlds": ["w"]}"#,
                ),
                (
                    "worlds/w/world.json",
                    &format!(r#"{{"gamecraft_world": 1, "name": "W", "seed": 5{fields}}}"#),
                ),
                (
                    "worlds/w/layers/main.json",
                    r#"{"gamecraft_layer": 1, "entities": []}"#,
                ),
            ],
        )
    };
    let root = |fields: &str| {
        common::pack(
            "packs/p",
            &[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"], "depends": [{"id": "d"}]}"#,
                ),
                (
                    "worlds/w/world.json",
                    &format!(r#"{{"gamecraft_world": 1{fields}}}"#),
                ),
            ],
        )
    };
    let both = |d: &str, p: &str| common::packs(vec![("d", dependency(d)), ("p", root(p))]);
    let inherited = both(r#", "cell_size_m": 128.0"#, "");
    let opening = Project::opening("p", &inherited, None).unwrap();
    assert_eq!(opening.world, "w");
    assert_eq!(opening.cell_size_m, Some(128.0));
    assert_eq!(opening.packs, vec!["d".to_string(), "p".to_string()]);
    assert_eq!(
        Project::load("p", &inherited, None).unwrap().0.cell_size(),
        Some(128.0)
    );
    assert_eq!(
        Project::opening(
            "p",
            &both(r#", "cell_size_m": 128.0"#, r#", "cell_size_m": 256.0"#),
            None
        )
        .unwrap()
        .cell_size_m,
        Some(256.0)
    );
    assert_eq!(
        Project::opening(
            "p",
            &both(r#", "cell_size_m": 128.0"#, r#", "cell_size_m": null"#),
            None
        )
        .unwrap()
        .cell_size_m,
        None
    );
    let err = Project::opening("p", &both(r#", "cell_size_m": 0.5"#, ""), None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("cell_size_m"), "{err}");
    assert!(err.contains("d/worlds/w/world.json"), "{err}");
    // A world no pack has is refused, as a load refuses it.
    let err = Project::opening("p", &inherited, Some("nope"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("`nope`"), "{err}");
}

#[test]
fn a_cell_file_is_checked_as_a_layer_file_by_its_text_alone() {
    // A host that reads cells in steps checks each as it reads it: what a load would take
    // passes, and a file that is no layer file fails naming it.
    let (source, _, _) = celled(64.0);
    let (path, text) = source
        .files
        .iter()
        .find(|(path, _)| path.contains("layers/town/"))
        .unwrap();
    check_layer_file(text, &format!("packs/town/{path}")).unwrap();
    let e = check_layer_file("{\"gamecraft_layer\": 1\n", "packs/town/2_2.json")
        .unwrap_err()
        .to_string();
    assert!(e.contains("packs/town/2_2.json"), "{e}");
    let e = check_layer_file(
        "{\"gamecraft_layer\": 1, \"entities\": 5}",
        "packs/town/2_2.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("packs/town/2_2.json"), "{e}");
}

#[test]
fn bad_cell_files_are_refused_with_a_sentence() {
    let (source, _, _) = celled(64.0);
    let with = |path: &str, text: &str| {
        let mut s = source.clone();
        s.files.insert(path.into(), text.into());
        Project::load("town", &common::packs(vec![("town", s)]), None)
            .unwrap_err()
            .to_string()
    };
    let layer = "{\"gamecraft_layer\": 1, \"entities\": []}";
    let err = with("worlds/main/layers/town/1_01.json", layer);
    assert!(err.contains("<cx>_<cz>.json"), "{err}");
    let err = with("worlds/main/layers/town.json", layer);
    assert!(err.contains("both one file"), "{err}");
    let err = with(
        "worlds/main/layers/town/9_9.json",
        "{\"gamecraft_layer\": 1, \"entities\": [",
    );
    assert!(err.contains("9_9.json"), "{err}");
    let mut s = source.clone();
    let wj =
        s.files["worlds/main/world.json"].replace("\"cell_size_m\": 64.0", "\"cell_size_m\": 0.5");
    s.files.insert("worlds/main/world.json".into(), wj);
    let err = Project::load("town", &common::packs(vec![("town", s)]), None)
        .unwrap_err()
        .to_string();
    assert!(err.contains("cell_size_m"), "{err}");
}

/// Regression: naming a new entity tried every number from 2 up for each one, so a project of
/// tens of thousands of entities with one name (the walls of a city) took hours to make.
#[test]
fn many_entities_of_one_name_get_their_keys_in_one_try_each() {
    let mut w = World::new("Walls", 1);
    for i in 0..20_000 {
        w.add_entity(EntityDraft {
            name: "wall-gate".into(),
            position: [f64::from(i % 200) * 5.0, 0.0, f64::from(i / 200) * 5.0],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    let (_, saving) = Project::create_cells("walls", "Walls", "main", &w, Some(512.0)).unwrap();
    let text: String = saving
        .plan
        .writes
        .iter()
        .filter(|(p, _)| p.contains("/layers/"))
        .map(|(_, t)| t.as_str())
        .collect();
    assert!(text.contains("\"id\":\"wall-gate\""));
    assert!(text.contains("\"id\":\"wall-gate-20000\""));
    assert!(!text.contains("\"id\":\"wall-gate-20001\""));
}

/// A project opened round a view, then whole, saves what one opened whole saves: the same
/// files, byte for byte, and an unchanged save writes nothing. Its world is the whole's, ids
/// included, so what plays from it hashes the same wherever it was opened.
#[test]
fn a_project_opened_round_a_view_and_then_whole_saves_as_one_opened_whole() {
    let (source, _, whole_world) = celled(64.0);
    let packs = common::packs(vec![("town", source.clone())]);
    let opening = Project::opening("town", &packs, None).unwrap();
    let size = opening.cell_size_m.unwrap();
    let near = [-100.0, 0.0, 0.0];
    let round = cells_round(near, 100.0, size).unwrap();
    let only: BTreeSet<Cell> = round.iter().copied().collect();
    // The grid is infinite: some cells of the round have no file, others do.
    let file_of = |c: &Cell| {
        ["town", "rocks"].iter().any(|layer| {
            source
                .files
                .contains_key(&format!("worlds/main/layers/{layer}/{c}.json"))
        })
    };
    assert!(round.iter().any(file_of), "{round:?}");
    assert!(round.iter().any(|c| !file_of(c)), "{round:?}");

    // Step 1: the cells round the view.
    let (part, part_world) =
        Project::load_cells("town", &packs, Some(&opening.world), Some(&only)).unwrap();
    assert_eq!(part.partial(), Some(&only));
    assert!(part_world.entity_count() < whole_world.entity_count());
    for e in part_world.entities() {
        assert!(
            only.contains(&Cell::of(e.position[0], e.position[2], size)),
            "{} stands outside the round",
            e.name
        );
    }
    let err = part.plan_save(&part_world).unwrap_err().to_string();
    assert!(err.contains("`near`"), "{err}");

    // Step 2: the whole, as `Project::load` gives it.
    let (completed, loaded) = Project::load("town", &packs, Some(&opening.world)).unwrap();
    assert!(completed.partial().is_none());
    let (direct, as_whole) = load_one("town", &source);
    assert_eq!(loaded, as_whole, "the same world, the same ids");
    assert!(completed.plan_save(&loaded).unwrap().plan.is_empty());

    // The same edit on both saves the same files, byte for byte.
    let edit = |w: &mut World| {
        let rock = w.entities().find(|e| e.name == "Rock 0").unwrap().id;
        w.place_entity(rock, [300.0, 0.0, 300.0], 0.0).unwrap();
        let lot = w.entities().find(|e| e.name == "Lot 5").unwrap().id;
        w.remove_entity(lot);
        w.add_entity(EntityDraft {
            name: "New".into(),
            position: [-90.0, 0.0, 5.0],
            components: vec![Component::Shape(Shape::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    };
    let (mut a, mut w) = (direct, as_whole);
    edit(&mut w);
    let plan_a = a.plan_save(&w).unwrap();
    let (mut b, mut w) = (completed, loaded);
    edit(&mut w);
    let plan_b = b.plan_save(&w).unwrap();
    assert_eq!(plan_b.plan.writes, plan_a.plan.writes);
    assert_eq!(plan_b.plan.removes, plan_a.plan.removes);
    assert!(!plan_b.plan.is_empty());
    let (mut files_a, mut files_b) = (source.clone(), source.clone());
    common::apply(&mut files_a, &plan_a.plan);
    common::apply(&mut files_b, &plan_b.plan);
    assert_eq!(files_b.files, files_a.files);
    a.finish_save(plan_a);
    b.finish_save(plan_b);
    assert!(a.plan_save(&w).unwrap().plan.is_empty());
    assert!(b.plan_save(&w).unwrap().plan.is_empty());
    let (_, back_a) = load_one("town", &files_a);
    let (_, back_b) = load_one("town", &files_b);
    assert_eq!(back_a, back_b);
    assert_eq!(canonical(&back_a), canonical(&w));
}
