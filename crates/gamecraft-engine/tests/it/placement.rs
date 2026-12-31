//! `query.placement`: a prefab is held against what is solid, part by part and turned, and
//! against the ground under all of it; the document, the running world and `prefab.spawn` with
//! `if_fits` give the one answer (`placement_cmds.rs`, `gamecraft_sim::placement`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::{example, playing, with_inventory};
use gamecraft_engine::Session;
use gamecraft_world::{
    ModelBounds, ModelBox, ModelMesh, ModelMeshes, Terrain, TerrainSource, TriMesh, World,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HOUSE: &str = "models/house.glb";

/// A flat terrain at height 0, 256 m square, and the prefabs the tests place: a `crate` of a
/// metre, a `fence` of 10 x 1 m, a `man`, a `lamp` without a collider and a `gate`, two posts
/// 4 m apart with nothing between them.
fn flat() -> Session {
    let mut world = World::new("Flat", 1);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(world);
    for (id, components, children) in [
        ("crate", json!([block([1.0, 1.0, 1.0])]), json!([])),
        ("fence", json!([block([10.0, 2.0, 1.0])]), json!([])),
        ("man", json!([{"type": "character"}]), json!([])),
        ("lamp", json!([{"type": "light"}]), json!([])),
        (
            "gate",
            json!([]),
            json!([
                {"offset": [-2.0, 0.0, 0.0], "components": [block([0.4, 3.0, 0.4])]},
                {"offset": [2.0, 0.0, 0.0], "components": [block([0.4, 3.0, 0.4])]}
            ]),
        ),
    ] {
        run(
            &mut s,
            "prefab.add",
            json!({"id": id, "components": components, "children": children}),
        );
    }
    s
}

/// A solid box of `size`.
fn block(size: [f64; 3]) -> Value {
    json!({"type": "shape", "kind": "box", "size": size, "solid": true})
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn put(s: &mut Session, name: &str, position: [f64; 3], component: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": position, "components": [component]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// The answer for `prefab` with its base on the ground at `at`, turned `yaw_deg`.
fn ask(s: &mut Session, prefab: &str, at: [f64; 2], yaw_deg: f64) -> Value {
    run(
        s,
        "query.placement",
        json!({"prefab": prefab, "at": at, "yaw_deg": yaw_deg, "debug": true}),
    )
}

/// `ok`, or the reason and what is named with it.
fn word(answer: &Value) -> String {
    match (answer["ok"].as_bool(), answer["name"].as_str()) {
        (Some(true), _) => "ok".into(),
        (_, Some(name)) => format!("{}: {name}", answer["reason"].as_str().unwrap()),
        _ => answer["reason"].as_str().unwrap().into(),
    }
}

/// Every case, on the document and then on the running world, which must say the same.
#[track_caller]
fn expect(s: &mut Session, cases: &[(&str, &str, [f64; 2], f64, &str)]) {
    for mode in ["document", "running"] {
        let got: Vec<(&str, String)> = cases
            .iter()
            .map(|(what, prefab, at, yaw, _)| (*what, word(&ask(s, prefab, *at, *yaw))))
            .collect();
        let want: Vec<(&str, String)> = cases
            .iter()
            .map(|(what, _, _, _, word)| (*what, word.to_string()))
            .collect();
        assert_eq!(got, want, "{mode}");
        if mode == "document" {
            run(s, "sim.start", json!({}));
        }
    }
    run(s, "sim.stop", json!({}));
}

#[test]
fn a_wire_overhead_and_what_lies_flat_leave_the_ground_free() {
    let mut s = flat();
    put(&mut s, "Wire", [10.0, 6.0, 10.0], block([40.0, 0.1, 0.1]));
    put(
        &mut s,
        "Stain",
        [-20.0, 0.0, -20.0],
        json!({"type": "shape", "kind": "box", "size": [8.0, 0.02, 8.0], "solid": false}),
    );
    put(
        &mut s,
        "Low wire",
        [10.0, 0.5, 30.0],
        block([40.0, 0.1, 0.1]),
    );
    expect(
        &mut s,
        &[
            ("under the wire", "crate", [10.0, 10.0], 0.0, "ok"),
            ("beside the wire", "crate", [10.0, 10.7], 30.0, "ok"),
            ("a man under the wire", "man", [12.0, 10.0], 0.0, "ok"),
            ("on the stain", "crate", [-20.0, -20.0], 0.0, "ok"),
            (
                "in the low wire",
                "crate",
                [10.0, 30.0],
                0.0,
                "occupied: Low wire",
            ),
            ("beside the low wire", "crate", [10.0, 30.7], 0.0, "ok"),
        ],
    );
}

#[test]
fn a_doorway_is_open_and_the_wall_beside_it_is_not() {
    let mut s = flat();
    let part = |center: [f64; 3], half: [f64; 3]| ModelBox {
        center,
        half,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    };
    s.set_model_bounds(BTreeMap::from([(
        HOUSE.to_string(),
        ModelBounds {
            min: [-4.0, 0.0, -0.15],
            max: [4.0, 4.0, 0.15],
        },
    )]));
    // Two walls with an opening of 2 m between them, and a lintel at 2.5 m over it.
    s.set_model_parts(
        BTreeMap::from([(
            HOUSE.to_string(),
            vec![
                part([-2.5, 2.0, 0.0], [1.5, 2.0, 0.15]),
                part([2.5, 2.0, 0.0], [1.5, 2.0, 0.15]),
                part([0.0, 3.25, 0.0], [1.0, 0.75, 0.15]),
            ],
        )]),
        BTreeMap::new(),
    );
    put(
        &mut s,
        "House",
        [0.0; 3],
        json!({"type": "model", "asset": HOUSE, "solid": true, "collider": "mesh"}),
    );
    expect(
        &mut s,
        &[
            ("a man in the doorway", "man", [0.0, 0.0], 0.0, "ok"),
            ("a crate in the doorway", "crate", [0.3, 0.0], 0.0, "ok"),
            (
                "a man in the wall",
                "man",
                [2.5, 0.0],
                0.0,
                "occupied: House",
            ),
            (
                "a crate in the jamb",
                "crate",
                [0.8, 0.0],
                0.0,
                "occupied: House",
            ),
            (
                "a post of a gate in the wall",
                "gate",
                [4.6, 0.0],
                0.0,
                "occupied: House",
            ),
            ("a gate over the wall", "gate", [2.5, 0.0], 90.0, "ok"),
        ],
    );
}

#[test]
fn a_mesh_is_met_where_its_triangles_are() {
    let mut s = flat();
    let quad = |a: [f64; 2], b: [f64; 2]| {
        [
            [a[0], 0.0, a[1]],
            [b[0], 0.0, b[1]],
            [b[0], 3.0, b[1]],
            [a[0], 3.0, a[1]],
        ]
    };
    // An L of two walls: its box is 6 x 6 m, and most of that is open.
    let corners = [quad([0.0, 0.0], [6.0, 0.0]), quad([0.0, 0.0], [0.0, 6.0])].concat();
    s.set_model_bounds(BTreeMap::from([(
        HOUSE.to_string(),
        ModelBounds {
            min: [0.0; 3],
            max: [6.0, 3.0, 6.0],
        },
    )]));
    s.set_model_meshes(BTreeMap::from([(
        HOUSE.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Ruin_collider".into(),
                material: None,
                mesh: TriMesh::new(corners, vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]),
            }],
            notes: Vec::new(),
        },
    )]));
    let ruin = json!({"type": "model", "asset": HOUSE, "solid": true, "collider": "trimesh"});
    put(&mut s, "Ruin", [0.0; 3], ruin.clone());
    run(
        &mut s,
        "prefab.add",
        json!({"id": "ruin", "components": [ruin]}),
    );
    expect(
        &mut s,
        &[
            ("in the open corner", "crate", [3.0, 3.0], 0.0, "ok"),
            ("in a wall", "crate", [3.0, 0.2], 0.0, "occupied: Ruin"),
            ("a man in a wall", "man", [0.1, 3.0], 0.0, "occupied: Ruin"),
            (
                "a ruin through the ruin",
                "ruin",
                [3.0, -3.0],
                0.0,
                "occupied: Ruin",
            ),
            ("a ruin in the open corner", "ruin", [1.0, 1.0], 0.0, "ok"),
        ],
    );
}

#[test]
fn water_refuses_by_its_depth_and_only_where_it_is() {
    let mut s = flat();
    // A triangle 2 m deep: half of the box around it is dry.
    put(
        &mut s,
        "Lake",
        [40.0, 2.0, 40.0],
        json!({"type": "water", "outline": [[-20, -20], [20, -20], [-20, 20]]}),
    );
    put(
        &mut s,
        "Ford",
        [-40.0, 0.3, 40.0],
        json!({"type": "water", "outline": [[-10, -10], [10, -10], [10, 10], [-10, 10]]}),
    );
    expect(
        &mut s,
        &[
            ("in the lake", "crate", [30.0, 30.0], 0.0, "water"),
            ("in its box, on dry land", "crate", [52.0, 52.0], 0.0, "ok"),
            ("one end in the lake", "fence", [34.0, 44.0], 0.0, "water"),
            ("in the ford", "crate", [-40.0, 40.0], 0.0, "ok"),
        ],
    );
    let answer = ask(&mut s, "crate", [30.0, 30.0], 0.0);
    assert_eq!(answer["depth_m"], 2.0, "{answer}");
    assert_eq!(answer["max_depth_m"], 0.5, "{answer}");
}

#[test]
fn a_man_is_in_the_way_and_what_he_carries_is_not() {
    let mut s = flat();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Porter", "position": [0, 0, 0], "components": [
            {"type": "character"}, {"type": "container", "slots": [{"name": "back"}]}]}),
    );
    // The pack lies beside him as far as its own position says, and hangs on his back.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Pack", "position": [0, 0, 1.5], "components": [
            {"type": "item", "mass_kg": 9.0, "volume_l": 40.0}, block([0.5, 0.6, 0.5])]}),
    );
    // A board fixed to him, reaching far to the side.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Board", "position": [1.5, 0, 0], "parent": "Porter",
               "components": [{"type": "shape", "kind": "box", "size": [2.0, 1.0, 0.1],
                               "solid": false}]}),
    );
    run(
        &mut s,
        "inventory.move",
        json!({"item": "Pack", "to": {"container": "Porter", "slot": "back"}}),
    );
    expect(
        &mut s,
        &[
            ("where the pack was", "crate", [0.0, 1.5], 0.0, "ok"),
            ("where the board reaches", "crate", [1.6, 0.0], 0.0, "ok"),
            ("shoulder to shoulder", "man", [0.75, 0.0], 0.0, "ok"),
            ("on top of him", "man", [0.2, 0.1], 0.0, "occupied: Porter"),
        ],
    );
}

#[test]
fn a_fence_fits_along_a_street_and_not_across_it() {
    let mut s = flat();
    put(&mut s, "North", [0.0, 0.0, -2.0], block([30.0, 4.0, 1.0]));
    put(&mut s, "South", [0.0, 0.0, 2.0], block([30.0, 4.0, 1.0]));
    put(&mut s, "End", [40.0, 0.0, 0.0], block([10.0, 2.0, 1.0]));
    expect(
        &mut s,
        &[
            ("along", "fence", [0.0, 0.0], 0.0, "ok"),
            ("along, the other way", "fence", [0.0, 0.0], 180.0, "ok"),
            ("across", "fence", [0.0, 0.0], 90.0, "occupied: North"),
            ("askew", "fence", [0.0, 0.0], 25.0, "occupied: North"),
            // Walls stand end to end, and not 10 cm into each other.
            ("end to end", "fence", [50.0, 0.0], 0.0, "ok"),
            ("into the end", "fence", [49.9, 0.0], 0.0, "occupied: End"),
        ],
    );
}

#[test]
fn a_part_that_was_hit_is_named_with_what_it_belongs_to() {
    let mut s = flat();
    let gate = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "gate", "at": [0, 0], "name": "Gate"}),
    );
    // Between the posts there is nothing.
    assert_eq!(word(&ask(&mut s, "crate", [0.0, 0.0], 0.0)), "ok");
    let hit = ask(&mut s, "crate", [2.0, 0.0], 0.0);
    assert_eq!(word(&hit), "occupied: Gate");
    assert_eq!(hit["by"], gate["id"]);
    assert_eq!(hit["part"]["id"], gate["children"][1], "{hit}");
    assert!(hit["message"].as_str().unwrap().contains("`Gate`"), "{hit}");
}

#[test]
fn steep_ground_under_one_end_only_is_steep() {
    let mut s = flat();
    run(
        &mut s,
        "terrain.sculpt",
        json!({"op": "raise", "center": [60, 0], "radius_m": 8, "strength_m": 10, "falloff": 1}),
    );
    expect(
        &mut s,
        &[
            ("its end up the hill", "fence", [51.0, 0.0], 0.0, "steep"),
            ("its other end", "fence", [51.0, 0.0], 180.0, "steep"),
            ("past the foot of it", "fence", [51.0, 0.0], 90.0, "ok"),
            ("on the flat", "fence", [40.0, 0.0], 0.0, "ok"),
        ],
    );
    let answer = ask(&mut s, "fence", [51.0, 0.0], 0.0);
    assert!(answer["slope_deg"].as_f64().unwrap() > 35.0, "{answer}");
    assert_eq!(answer["max_slope_deg"], 35.0);
}

#[test]
fn a_deck_is_ground_for_who_stands_on_it_and_not_for_who_is_under_it() {
    let mut s = flat();
    put(&mut s, "Deck", [0.0, 5.0, 0.0], block([12.0, 0.4, 6.0]));
    let mut at = |position: [f64; 3], prefab: &str| {
        word(&run(
            &mut s,
            "query.placement",
            json!({"prefab": prefab, "position": position}),
        ))
    };
    assert_eq!(at([0.0, 0.0, 0.0], "crate"), "ok", "under it");
    assert_eq!(at([0.0, 5.4, 0.0], "crate"), "ok", "on it");
    assert_eq!(at([0.0, 5.0, 0.0], "crate"), "off_ground", "in it");
    assert_eq!(at([0.0, 8.0, 0.0], "crate"), "off_ground", "over it");
    assert_eq!(at([0.0, 5.4, 0.0], "fence"), "ok", "a fence on it");
    assert_eq!(at([4.0, 5.4, 0.0], "fence"), "steep", "over its edge");
    assert_eq!(at([0.0, 2.0, 0.0], "crate"), "off_ground", "in the air");
}

#[test]
fn off_the_terrain_is_outside_and_a_lamp_stands_anywhere() {
    let mut s = flat();
    put(&mut s, "Rock", [0.0, 0.0, 0.0], block([4.0, 4.0, 4.0]));
    expect(
        &mut s,
        &[
            ("off the terrain", "crate", [500.0, 0.0], 0.0, "outside"),
            ("over its edge", "fence", [127.0, 0.0], 0.0, "outside"),
            ("a lamp in the rock", "lamp", [0.0, 0.0], 0.0, "ok"),
            (
                "a crate in the rock",
                "crate",
                [0.0, 0.0],
                0.0,
                "occupied: Rock",
            ),
        ],
    );
    assert_eq!(ask(&mut s, "lamp", [0.0, 0.0], 0.0)["parts"], 0);
}

#[test]
fn a_hollow_block_is_solid_and_open_in_its_hole() {
    let mut s = flat();
    put(
        &mut s,
        "Ring",
        [0.0; 3],
        json!({"type": "shape", "kind": "prism", "solid": true, "height_m": 3,
               "outline": [[-10, -10], [10, -10], [10, 10], [-10, 10]],
               "holes": [[[-4, -4], [4, -4], [4, 4], [-4, 4]]]}),
    );
    expect(
        &mut s,
        &[
            ("in the court", "crate", [0.0, 0.0], 0.0, "ok"),
            // Clear of every face: only the inside says so.
            (
                "within the block",
                "crate",
                [7.0, 7.0],
                0.0,
                "occupied: Ring",
            ),
            ("through a face", "crate", [4.2, 0.0], 0.0, "occupied: Ring"),
            ("outside it", "crate", [12.0, 0.0], 0.0, "ok"),
        ],
    );
}

/// The query, on the document and on a running world, and the command that places agree at
/// every point of a grid over the example world, and the query changes nothing.
#[test]
fn the_query_and_the_command_agree_over_the_example_world() {
    let (mut document, mut running) = (example(), playing());
    let mut words = BTreeMap::<String, usize>::new();
    for s in [&mut document, &mut running] {
        run(
            s,
            "prefab.add",
            json!({"id": "shed", "components": [block([3.0, 2.0, 1.0])]}),
        );
    }
    let hash = running.live().unwrap().state_hash();
    for i in 0..15 {
        for k in 0..15 {
            let at = [f64::from(i) * 4.0 - 28.0, f64::from(k) * 4.0 - 28.0];
            let yaw = f64::from((i * 7 + k * 31) % 12) * 30.0;
            let answer = ask(&mut document, "shed", at, yaw);
            assert_eq!(answer, ask(&mut running, "shed", at, yaw), "{at:?}");
            *words.entry(word(&answer)).or_default() += 1;
            let before = document.document().entity_count();
            let placed = document.run(
                "prefab.spawn",
                &json!({"prefab": "shed", "at": at, "rotation_y_deg": yaw, "if_fits": true}),
            );
            assert_eq!(placed.is_ok(), answer["ok"] == true, "{at:?}: {placed:?}");
            match placed {
                Ok(_) => {
                    // What was placed is in its own way now, the same on both.
                    assert_eq!(word(&ask(&mut document, "shed", at, yaw)), "occupied: ");
                    run(&mut document, "edit.undo", json!({}));
                }
                Err(e) => {
                    let said = answer["message"].as_str().unwrap();
                    assert!(e.to_string().contains(said), "{e} / {said}");
                }
            }
            assert_eq!(document.document().entity_count(), before);
        }
    }
    assert_eq!(
        running.live().unwrap().state_hash(),
        hash,
        "the query left a trace"
    );
    assert!(words["ok"] > 50, "{words:?}");
    assert!(words.keys().any(|w| w.starts_with("occupied")), "{words:?}");
}

/// The work is that of what is near: a thousand crates more, far off, cost nothing.
#[test]
fn the_work_does_not_grow_with_the_world() {
    let mut s = flat();
    put(&mut s, "Near", [3.0, 0.0, 0.0], block([1.0, 1.0, 1.0]));
    let few = ask(&mut s, "fence", [0.0, 10.0], 20.0)["work"].clone();
    for i in 0..1000 {
        let at = [
            f64::from(i % 40) * 3.0 - 120.0,
            0.0,
            f64::from(i / 40) * 2.0 - 120.0,
        ];
        put(&mut s, "", at, block([1.0, 1.0, 1.0]));
    }
    let many = ask(&mut s, "fence", [0.0, 10.0], 20.0)["work"].clone();
    println!("work with 1 and with 1001 crates: {few} {many}");
    assert_eq!(few, many);
    assert!(many["samples"].as_u64().unwrap() <= 1025, "{many}");
    // Among them: the cells round it are looked at, and only what is near is tested.
    let among = ask(&mut s, "fence", [-60.0, -100.0], 20.0)["work"].clone();
    println!("work among them: {among}");
    assert!(among["looked"].as_u64().unwrap() < 1001, "{among}");
    assert!(among["entities"].as_u64().unwrap() < 40, "{among}");
}

#[test]
fn a_bad_question_names_what_is_wrong() {
    let mut s = with_inventory(false);
    for (params, says) in [
        (json!({"at": [0, 0]}), "prefab"),
        (json!({"prefab": "marke", "at": [0, 0]}), "\"marker\""),
        (json!({"prefab": "marker"}), "`position`"),
        (
            json!({"prefab": "marker", "at": [0, 0], "position": [0, 0, 0]}),
            "not both",
        ),
        (
            json!({"prefab": "marker", "position": [1e12, 0, 0]}),
            "1000000",
        ),
    ] {
        let e = s.run("query.placement", &params).unwrap_err().to_string();
        assert!(e.contains(says), "{params}: {e}");
    }
    let e = s
        .run(
            "prefab.spawn",
            &json!({"prefab": "marker", "span": {"from": [0, 0], "to": [4, 0]}, "if_fits": true}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("if_fits"), "{e}");
}

/// Dry ground under the box of a wide sheet of water: the water of a pond in one corner of it,
/// and the drawn sheet, which holds nothing.
#[test]
fn a_man_on_dry_ground_within_the_bounds_of_a_sheet_of_water_stands() {
    let mut s = flat();
    // The pond lies in a hollow: elsewhere the ground is above its level.
    run(
        &mut s,
        "terrain.sculpt",
        json!({"op": "lower", "center": [-30, -30], "radius_m": 20, "strength_m": 3}),
    );
    put(
        &mut s,
        "Pond",
        [0.0, -0.4, 0.0],
        json!({"type": "water", "outline": [[-60, -60], [60, -60], [60, 60], [-60, 60]]}),
    );
    put(
        &mut s,
        "Sheet",
        [0.0, 0.0, 0.0],
        json!({"type": "shape", "kind": "box", "size": [120.0, 0.02, 120.0], "solid": false}),
    );
    expect(
        &mut s,
        &[
            ("on dry ground", "man", [20.0, 20.0], 0.0, "ok"),
            ("in the pond", "man", [-30.0, -30.0], 0.0, "water"),
        ],
    );
    let answer = ask(&mut s, "man", [-30.0, -30.0], 0.0);
    let depth = answer["depth_m"].as_f64().unwrap();
    assert!((depth - 2.6).abs() < 0.05, "{answer}");
    let said = answer["message"].as_str().unwrap();
    assert!(said.contains("water") && said.contains(" m deep"), "{said}");
}

/// What a street is full of: a crater that is only drawn, wires overhead, a lamp post and a kerb.
/// A real pit refuses for its slope and never for the thing drawn over it.
#[test]
fn a_road_block_stands_in_a_street_among_craters_wires_lamps_and_kerbs() {
    let mut s = flat();
    let drawn = json!({"type": "shape", "kind": "cylinder", "size": [6.0, 0.6, 6.0],
                       "solid": false});
    put(&mut s, "Crater", [0.0, -0.3, 0.0], drawn.clone());
    put(&mut s, "Pit", [40.0, -0.3, 0.0], drawn);
    run(
        &mut s,
        "terrain.sculpt",
        json!({"op": "lower", "center": [40, 0], "radius_m": 6, "strength_m": 5, "falloff": 1}),
    );
    put(&mut s, "Wire", [0.0, 5.5, 20.0], block([60.0, 0.05, 0.05]));
    put(
        &mut s,
        "Lamp post",
        [0.0, 0.0, -20.0],
        block([0.2, 6.0, 0.2]),
    );
    // A pavement 12 cm high along half of the way, and one that is a wall to whoever meets it.
    put(&mut s, "Kerb", [0.0, 0.0, -43.0], block([40.0, 0.12, 6.0]));
    put(
        &mut s,
        "Bench wall",
        [0.0, 0.0, -63.0],
        block([40.0, 0.4, 6.0]),
    );
    expect(
        &mut s,
        &[
            ("over a drawn crater", "fence", [0.0, 0.0], 0.0, "ok"),
            ("over a real pit", "fence", [37.0, 0.0], 0.0, "steep"),
            ("under the wire", "fence", [0.0, 20.0], 90.0, "ok"),
            (
                "on the lamp post",
                "fence",
                [0.0, -20.0],
                0.0,
                "occupied: Lamp post",
            ),
            ("beside the lamp post", "fence", [0.0, -20.7], 0.0, "ok"),
            ("half on the kerb", "fence", [0.0, -40.0], 90.0, "ok"),
            ("on the pavement", "fence", [0.0, -43.0], 0.0, "ok"),
            (
                "half in the low wall",
                "fence",
                [0.0, -60.0],
                90.0,
                "occupied: Bench wall",
            ),
        ],
    );
}

/// On a kerb the base comes on top of it: what the answer says, and where `prefab.spawn` with
/// `if_fits` puts it. Without `if_fits` it is where it was told to be.
#[test]
fn the_base_comes_on_top_of_a_kerb() {
    let mut s = flat();
    put(&mut s, "Pavement", [0.0; 3], block([12.0, 0.12, 6.0]));
    // Narrower than the ground is sampled, 30 cm beside a sample.
    put(
        &mut s,
        "Kerbstone",
        [40.3, 0.0, 0.0],
        block([0.15, 0.1, 6.0]),
    );
    for (at, y) in [
        ([0.0, 0.0], 0.12),
        ([6.3, 0.0], 0.12),
        ([40.0, 0.0], 0.1),
        ([20.0, 0.0], 0.0),
    ] {
        let answer = ask(&mut s, "crate", at, 0.0);
        assert_eq!(word(&answer), "ok", "{at:?}: {answer}");
        assert!(
            (answer["position"][1].as_f64().unwrap() - y).abs() < 1e-9,
            "{answer}"
        );
        let mut spawn = json!({"prefab": "crate", "at": at, "if_fits": true});
        let placed = run(&mut s, "prefab.spawn", spawn.clone());
        assert_eq!(placed["position"], answer["position"]);
        let entity = run(&mut s, "entity.get", json!({"id": placed["id"]}));
        assert_eq!(entity["position"], answer["position"]);
        run(&mut s, "edit.undo", json!({}));
        spawn["if_fits"] = json!(false);
        let placed = run(&mut s, "prefab.spawn", spawn);
        assert_eq!(placed["position"], json!([at[0], 0.0, at[1]]));
        run(&mut s, "edit.undo", json!({}));
    }
}

/// A closed mesh is solid through and through, however far its skin is; one with an opening is a
/// room.
#[test]
fn nothing_stands_within_a_rock_and_a_room_with_a_doorway_is_open() {
    let mut s = flat();
    let (w, h) = (6.0, 8.0);
    let corners: Vec<[f64; 3]> = [-1.0, h]
        .into_iter()
        .flat_map(|y| [[-w, y, -w], [w, y, -w], [w, y, w], [-w, y, w]])
        .collect();
    // Floor, roof and the four walls, seen from outside counter-clockwise.
    let rock: Vec<u32> = vec![
        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 5, 0, 5, 1, 1, 5, 6, 1, 6, 2, 2, 6, 7, 2, 7, 3,
        3, 7, 4, 3, 4, 0,
    ];
    // The same without half of one wall.
    let room = rock[..rock.len() - 3].to_vec();
    let mesh = |indices: Vec<u32>| ModelMeshes {
        meshes: vec![ModelMesh {
            name: "collider".into(),
            material: None,
            mesh: TriMesh::new(corners.clone(), indices),
        }],
        notes: Vec::new(),
    };
    let names = ["models/rock.glb", "models/room.glb"];
    s.set_model_bounds(
        names
            .iter()
            .map(|name| {
                let bounds = ModelBounds {
                    min: [-w, -1.0, -w],
                    max: [w, h, w],
                };
                (name.to_string(), bounds)
            })
            .collect(),
    );
    s.set_model_meshes(BTreeMap::from([
        (names[0].to_string(), mesh(rock)),
        (names[1].to_string(), mesh(room)),
    ]));
    let model = |asset: &str| json!({"type": "model", "asset": asset, "solid": true, "collider": "trimesh"});
    put(&mut s, "Rock", [0.0; 3], model(names[0]));
    put(&mut s, "Room", [40.0, 0.0, 0.0], model(names[1]));
    put(
        &mut s,
        "Alone",
        [80.0, 0.0, 0.0],
        json!({"type": "character"}),
    );
    run(
        &mut s,
        "prefab.add",
        json!({"id": "rock", "components": [model(names[0])]}),
    );
    expect(
        &mut s,
        &[
            (
                "in the middle of the rock",
                "man",
                [0.0, 0.0],
                0.0,
                "occupied: Rock",
            ),
            (
                "a crate deep in it",
                "crate",
                [2.0, -3.0],
                30.0,
                "occupied: Rock",
            ),
            ("beside the rock", "crate", [8.0, 0.0], 0.0, "ok"),
            ("in the room", "man", [40.0, 0.0], 0.0, "ok"),
            (
                "in the room's wall",
                "man",
                [46.0, 0.0],
                0.0,
                "occupied: Room",
            ),
            (
                "a rock over a man",
                "rock",
                [80.0, 0.0],
                0.0,
                "occupied: Alone",
            ),
        ],
    );
}

/// What a question costs in a world of 200 characters: each is looked at by its place, and a
/// capsule is made only of those near by.
#[test]
fn two_hundred_characters_cost_a_look_each() {
    let mut s = flat();
    for i in 0..200 {
        let at = [
            f64::from(i % 20) * 5.0 - 50.0,
            0.0,
            f64::from(i / 20) * 5.0 - 25.0,
        ];
        put(&mut s, "", at, json!({"type": "character"}));
    }
    run(&mut s, "sim.start", json!({}));
    let work = ask(&mut s, "fence", [2.5, 2.5], 0.0)["work"].clone();
    println!("work among 200 characters: {work}");
    assert_eq!(work["looked"], 200, "{work}");
    assert!(work["entities"].as_u64().unwrap() <= 24, "{work}");
}
