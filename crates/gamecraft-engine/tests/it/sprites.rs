//! Sheets, sprites and tile maps through the commands: the sheets are added, changed and
//! removed, a refused removal naming what shows it; a sprite is a component like any other
//! and the file keeps it; `component.list` describes both; every hostile field is refused,
//! naming it; a tile map is added, changed cell by cell, read and removed, on the document
//! and on a running world; `query.tile` says the cell a point is on; and none of it takes
//! part in the simulation (the state hash is the hash of the world's text, so a sprite moves
//! it as a decal does; the Scout walks, sees and meets the same).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::refuse;
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Sheet, Sprite, TilePlane, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// A flat session with the sheet `town`: `sprites/town.png` cut into 4 x 2 frames.
fn with_town() -> Session {
    let mut s = flat();
    s.run(
        "sheet.add",
        &json!({"name": "town", "image": "sprites/town.png", "grid": [4, 2]}),
    )
    .unwrap();
    s
}

/// A sign: frame 2 of `town`, 2 by 1 m, standing on its entity's position.
fn sign() -> Value {
    json!({"type": "sprite", "sheet": "town", "size_m": [2.0, 1.0], "frame": 2, "pivot": [0.5, 1.0]})
}

/// A tile map command's `add` of a 4 x 3 map of half-metre cells of `town` at the origin.
fn ground() -> Value {
    json!({"name": "Ground", "position": [0.0, 0.0, 0.0], "sheet": "town", "cells": [4, 3], "cell_m": [0.5, 0.5]})
}

/// The tiles of the `Ground` of `s`, as `tilemap.get` gives them.
fn tiles_of(s: &mut Session, id: u64) -> Value {
    s.run("tilemap.get", &json!({"entity": id})).unwrap()["tilemap"]["tiles"].clone()
}

fn components_of(text: &str, name: &str) -> Value {
    let doc: Value = serde_json::from_str(text).unwrap();
    let e = doc["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == json!(name))
        .unwrap_or_else(|| panic!("{name} in {text}"));
    e["components"].clone()
}

#[test]
fn sheets_are_added_read_changed_and_removed_through_the_commands() {
    let mut s = flat();
    assert_eq!(
        s.run("sheet.list", &json!({})).unwrap(),
        json!({"sheets": []})
    );
    let added = s
        .run(
            "sheet.add",
            &json!({"name": "town", "image": "sprites/town.png", "grid": [4, 2]}),
        )
        .unwrap();
    assert_eq!(
        added,
        json!({"name": "town", "image": "sprites/town.png", "grid": [4, 2], "frames": 8, "users": []})
    );
    // One frame by default.
    let one = s
        .run(
            "sheet.add",
            &json!({"name": "crown", "image": "sprites/crown.png"}),
        )
        .unwrap();
    assert_eq!(one["grid"], json!([1, 1]));
    assert_eq!(one["frames"], 1);
    // Read back, alone and in the list.
    assert_eq!(s.run("sheet.get", &json!({"name": "town"})).unwrap(), added);
    let list = s.run("sheet.list", &json!({})).unwrap();
    assert_eq!(list["sheets"].as_array().unwrap().len(), 2);
    assert_eq!(list["sheets"][0]["name"], json!("crown"));
    // Changed: only the field given.
    let set = s
        .run("sheet.set", &json!({"name": "town", "grid": [8, 1]}))
        .unwrap();
    assert_eq!(set["grid"], json!([8, 1]));
    assert_eq!(set["frames"], 8);
    assert_eq!(set["image"], json!("sprites/town.png"));
    // The file keeps the table, and the same world comes back from its text.
    let text = s.document().to_json().unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value["sheets"]["town"],
        json!({"image": "sprites/town.png", "grid": [8, 1]})
    );
    assert_eq!(&World::from_json(&text).unwrap(), s.document());
    assert_eq!(
        s.document().sheet("town"),
        Some(&Sheet::new("sprites/town.png", [8, 1]))
    );
    // One undo step, and a redo.
    s.undo().unwrap();
    assert_eq!(s.document().sheet("town").unwrap().grid, [4, 2]);
    // The two adds are still to undo.
    assert_eq!(common::undo_depth(&s), 2);
    s.redo().unwrap();
    assert_eq!(s.document().sheet("town").unwrap().grid, [8, 1]);
    // A name twice, a sheet that is not, a bad grid.
    refuse(
        &mut s,
        "sheet.add",
        json!({"name": "town", "image": "sprites/other.png"}),
        &["already in the world", "sheet.set"],
    );
    refuse(
        &mut s,
        "sheet.set",
        json!({"name": "tiwn"}),
        &["did you mean \"town\"?", "crown, town"],
    );
    refuse(
        &mut s,
        "sheet.get",
        json!({"name": "nope"}),
        &["no sheet has that name; the sheets are: crown, town"],
    );
    refuse(
        &mut s,
        "sheet.add",
        json!({"name": "bad", "image": "sprites/bad.png", "grid": [0, 2]}),
        &["`grid[0]` must be a whole number from 1 to 1024"],
    );
    refuse(
        &mut s,
        "sheet.add",
        json!({"name": "bad", "image": "textures/stone.png"}),
        &["sheets.bad.image", "texture store"],
    );
    refuse(
        &mut s,
        "sheet.add",
        json!({"name": "bad", "image": "sprites/bad.png", "grid": [1024, 1024]}),
        &["bad.grid is [1024, 1024]", "at most 65536 frames"],
    );
    // Removed, with undo.
    s.run("sheet.remove", &json!({"name": "crown"})).unwrap();
    assert!(s.document().sheet("crown").is_none());
    s.undo().unwrap();
    assert!(s.document().sheet("crown").is_some());
}

#[test]
fn a_sheet_stays_while_something_shows_it_and_a_smaller_grid_keeps_its_frames_valid() {
    let mut s = with_town();
    let sign = s
        .run(
            "entity.add",
            &json!({"name": "Sign", "position": [0.0, 0.0, 0.0], "components": [sign()]}),
        )
        .unwrap()["id"]
        .clone();
    let ground = s.run("tilemap.add", &ground()).unwrap()["id"].clone();
    // `users` names them.
    let got = s.run("sheet.get", &json!({"name": "town"})).unwrap();
    assert_eq!(
        got["users"],
        json!([{"id": sign, "name": "Sign"}, {"id": ground, "name": "Ground"}]),
        "{got}"
    );
    // The removal is refused, naming what shows it; nothing changes.
    refuse(
        &mut s,
        "sheet.remove",
        json!({"name": "town"}),
        &[
            "the sheet \"town\" is shown by 2 entities",
            &format!("{sign} \"Sign\""),
            &format!("{ground} \"Ground\""),
            "take their `sprite` or `tilemap` component off first",
        ],
    );
    // A grid with the same number of frames, or more, is taken.
    s.run("sheet.set", &json!({"name": "town", "grid": [8, 1]}))
        .unwrap();
    assert_eq!(s.document().sheet("town").unwrap().frames(), 8);
    // Fewer frames than a frame shown: refused, naming the entity and the field.
    refuse(
        &mut s,
        "sheet.set",
        json!({"name": "town", "grid": [2, 1]}),
        &[
            &format!("entity {sign}: sprite.frame is 2"),
            "sheet \"town\" holds 2 frames (0 to 1)",
        ],
    );
    // With the sign on frame 1, it is taken; then the map's tile 5 refuses it.
    s.run(
        "entity.set_component",
        &json!({"id": sign, "component": {"type": "sprite", "sheet": "town", "size_m": [1.0, 1.0], "frame": 1}}),
    )
    .unwrap();
    s.run(
        "tilemap.set_cells",
        &json!({"entity": ground, "cells": [[0, 0, 5]]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "sheet.set",
        json!({"name": "town", "grid": [4, 1]}),
        &[
            &format!("entity {ground}: tilemap.tiles[0] is 5"),
            "sheet \"town\" holds 4 frames (0 to 3)",
        ],
    );
    // With both off, the sheet goes.
    s.run(
        "entity.remove_component",
        &json!({"id": sign, "type": "sprite"}),
    )
    .unwrap();
    s.run("tilemap.remove", &json!({"entity": ground})).unwrap();
    assert!(
        s.run("sheet.get", &json!({"name": "town"})).unwrap()["users"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    s.run("sheet.remove", &json!({"name": "town"})).unwrap();
    assert!(s.document().sheet("town").is_none());
}

#[test]
fn a_sprite_is_added_read_back_changed_and_kept_by_the_file() {
    let mut s = with_town();
    let added = s
        .run(
            "entity.add",
            &json!({"name": "Sign", "position": [3.0, 0.0, -2.0], "rotation_y_deg": 90.0, "components": [sign()]}),
        )
        .unwrap();
    let id = added["id"].as_u64().unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0], sign(), "{e}");
    assert_eq!(e["rotation_y_deg"], json!(90.0));
    // The file keeps every field that is not a default.
    let text = s.document().to_json().unwrap();
    assert_eq!(components_of(&text, "Sign"), json!([sign()]));
    let reloaded = World::from_json(&text).unwrap();
    assert_eq!(&reloaded, s.document());
    assert_eq!(
        reloaded
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .sprite(),
        Some(&Sprite::new("town", 2, [2.0, 1.0]).standing())
    );
    // A flip-book, every field set.
    let every = json!({
        "type": "sprite", "sheet": "town", "frame": 2, "fps": 8.0, "size_m": [0.8, 1.7],
        "pivot": [0.5, 1.0], "facing": "cylindrical", "tint": [1.0, 0.75, 0.5], "opacity": 0.9,
        "alpha": "cutout", "filter": "nearest", "flip_x": true, "flip_y": true
    });
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": every}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0], every, "{e}");
    assert_eq!(e["components"].as_array().unwrap().len(), 1);
    assert_eq!(
        components_of(&s.document().to_json().unwrap(), "Sign"),
        json!([every])
    );
    // Found by its component type; removed by it, with undo.
    let found = s
        .run("entity.find", &json!({"component": "sprite"}))
        .unwrap();
    assert_eq!(found["total"], 1, "{found}");
    assert_eq!(found["entities"][0]["id"], id);
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "sprite"}),
    )
    .unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"],
        json!([])
    );
    s.undo().unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        every
    );
    // Taking it off again, when there is none, is refused naming the type.
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "sprite"}),
    )
    .unwrap();
    let e = s
        .run(
            "entity.remove_component",
            &json!({"id": id, "type": "sprite"}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("entity.remove_component: ") && e.contains("`sprite`"),
        "{e}"
    );
}

#[test]
fn component_list_describes_the_sprite_and_the_tilemap_and_their_examples_are_taken() {
    let mut s = with_town();
    s.run(
        "sheet.add",
        &json!({"name": "hero", "image": "sprites/hero.png", "grid": [4, 2]}),
    )
    .unwrap();
    let list = s.run("component.list", &json!({})).unwrap();
    let kind = |name: &str| {
        list["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == json!(name))
            .unwrap()
            .clone()
    };
    let sprite = kind("sprite");
    assert_eq!(
        serde_json::to_value(
            serde_json::from_value::<gamecraft_world::Component>(sprite["example"].clone())
                .unwrap()
        )
        .unwrap(),
        sprite["example"],
        "the example is as the engine writes it back"
    );
    let names: Vec<&str> = sprite["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "sheet", "size_m", "frame", "fps", "pivot", "facing", "tint", "opacity", "alpha",
            "filter", "flip_x", "flip_y", "visible"
        ]
    );
    // Required fields show no default; the others say it in their doc.
    for f in sprite["fields"].as_array().unwrap() {
        let name = f["name"].as_str().unwrap();
        let doc = f["doc"].as_str().unwrap();
        if name == "sheet" || name == "size_m" {
            assert!(doc.starts_with("Required."), "{name}: {doc}");
            assert_eq!(f["default"], Value::Null, "{name}");
        } else {
            assert!(doc.contains("Default "), "{name}: {doc}");
        }
    }
    let map = kind("tilemap");
    let names: Vec<&str> = map["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "sheet", "plane", "cells", "cell_m", "tiles", "tint", "opacity", "alpha", "filter",
            "visible"
        ]
    );
    assert!(
        map["summary"]
            .as_str()
            .unwrap()
            .contains("collides with nothing")
    );
    // The minimal component and the example are taken as they are, by entity.add.
    let id = s
        .run(
            "entity.add",
            &json!({"name": "One", "position": [0.0, 0.0, 0.0], "components": [sprite["example"].clone(), map["example"].clone()]}),
        )
        .unwrap()["id"]
        .clone();
    let r = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(r["components"][0], sprite["example"], "{r}");
    assert_eq!(r["components"][1], map["example"], "{r}");
    // A sprite has no further examples: its fields do not refuse one another, so the one
    // example shows them all.
    assert!(sprite.get("examples").is_none(), "{sprite}");
    // The least a file can hold of one, taken as it is.
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Three", "position": [0.0, 0.0, 0.0], "components": [{"type": "tilemap", "sheet": "town", "cells": [2, 1], "cell_m": [1.0, 1.0], "tiles": [-1, -1]}]}),
        )
        .unwrap()["id"]
        .clone();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        json!({"type": "tilemap", "sheet": "town", "cells": [2, 1], "cell_m": [1.0, 1.0], "tiles": [-1, -1]}),
        "the minimal one, as the engine writes it"
    );
}

#[test]
fn every_hostile_sprite_and_tile_map_is_refused_by_its_field_and_changes_nothing() {
    let mut s = with_town();
    let add = |components: Value| json!({"name": "Bad", "position": [0.0, 0.0, 0.0], "components": components});
    let sprite = |extra: Value| {
        let mut c = json!({"type": "sprite", "sheet": "town", "size_m": [1.0, 1.0]});
        for (k, v) in extra.as_object().unwrap() {
            c[k] = v.clone();
        }
        c
    };
    let map = |extra: Value| {
        let mut c = json!({"type": "tilemap", "sheet": "town", "cells": [2, 2], "cell_m": [0.5, 0.5], "tiles": [0, 1, 2, 3]});
        for (k, v) in extra.as_object().unwrap() {
            c[k] = v.clone();
        }
        c
    };
    for (component, needles) in [
        (
            sprite(json!({"sheet": "tiwn"})),
            &["sprite.sheet is \"tiwn\"", "did you mean \"town\"?"][..],
        ),
        (
            sprite(json!({"sheet": "crown"})),
            &["sprite.sheet is \"crown\"", "The sheets are: town"][..],
        ),
        (
            sprite(json!({"sheet": "town square"})),
            &["sprite.sheet", "ASCII letters"][..],
        ),
        (
            sprite(json!({"size_m": [0.0, 1.0]})),
            &["sprite.size_m[0]", "from 0.01 to 1000"][..],
        ),
        (
            sprite(json!({"size_m": [1.0, 1001.0]})),
            &["sprite.size_m[1]", "to 1000"][..],
        ),
        (
            sprite(json!({"frame": 8})),
            &[
                "sprite.frame is 8",
                "sheet \"town\" holds 8 frames (0 to 7)",
            ][..],
        ),
        (
            sprite(json!({"pivot": [0.5, -0.1]})),
            &["sprite.pivot[1]"][..],
        ),
        (sprite(json!({"fps": 121.0})), &["sprite.fps", "to 120"][..]),
        (
            sprite(json!({"tint": [0.0, 2.0, 0.0]})),
            &["sprite.tint[1]"][..],
        ),
        (sprite(json!({"opacity": 1.5})), &["sprite.opacity"][..]),
        (
            sprite(json!({"facing": "billboard"})),
            &["`components[0]` (sprite): field `facing`: unknown variant `billboard`"][..],
        ),
        (
            sprite(json!({"alpha": "solid"})),
            &["`components[0]` (sprite): field `alpha`: unknown variant `solid`"][..],
        ),
        (
            sprite(json!({"flip_x": "yes"})),
            &["`components[0]` (sprite): field `flip_x`: invalid type: string"][..],
        ),
        (
            sprite(json!({"colour": [1.0, 0.0, 0.0]})),
            &["`components[0]` (sprite): unknown field `colour`"][..],
        ),
        (
            json!({"type": "sprite", "size_m": [1.0, 1.0]}),
            &["`components[0]` (sprite): missing field `sheet`"][..],
        ),
        (
            map(json!({"sheet": "crown"})),
            &["tilemap.sheet is \"crown\"", "The sheets are: town"][..],
        ),
        (
            map(json!({"cells": [0, 2]})),
            &["tilemap.cells[0] is 0"][..],
        ),
        (
            map(json!({"cells": [1025, 2]})),
            &["tilemap.cells[0]", "from 1 to 1024"][..],
        ),
        (
            map(json!({"cells": [1024, 300]})),
            &["tilemap.cells is 1024 x 300", "at most 262144"][..],
        ),
        (
            map(json!({"cell_m": [0.0, 0.5]})),
            &["tilemap.cell_m[0]", "from 0.01 to 1000"][..],
        ),
        (
            map(json!({"tiles": [0, 1, 2]})),
            &[
                "tilemap.tiles is a list of 3",
                "3 tiles for a 2 x 2 map (expected 4)",
            ][..],
        ),
        (
            map(json!({"tiles": [0, 1, -2, 3]})),
            &["tilemap.tiles[2] is -2", "-1 for an empty cell"][..],
        ),
        (
            map(json!({"tiles": [0, 1, 8, 3]})),
            &[
                "tilemap.tiles[2] is 8",
                "sheet \"town\" holds 8 frames (0 to 7)",
            ][..],
        ),
        (
            map(json!({"plane": "floor"})),
            &["`components[0]` (tilemap): field `plane`: unknown variant `floor`"][..],
        ),
        (
            map(json!({"filter": "crisp"})),
            &["`components[0]` (tilemap): field `filter`: unknown variant `crisp`"][..],
        ),
        (
            map(json!({"tint": [0.0, 0.0, 9.0]})),
            &["tilemap.tint[2]"][..],
        ),
        (map(json!({"opacity": -1.0})), &["tilemap.opacity"][..]),
    ] {
        refuse(&mut s, "entity.add", add(json!([component])), needles);
    }
    // The same on a component set later, and nothing changes.
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Crate", "position": [0.0, 0.0, 0.0]}),
        )
        .unwrap()["id"]
        .clone();
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": id, "component": map(json!({"tiles": [0, 1, 2, 9]}))}),
        &[
            "entity.set_component: ",
            "tilemap.tiles[3] is 9",
            "holds 8 frames (0 to 7)",
        ],
    );
    // An unknown component type near each is refused with the nearest type.
    for (given, meant) in [("sprits", "sprite"), ("tilemaps", "tilemap")] {
        let e = s
            .run(
                "entity.set_component",
                &json!({"id": id, "component": {"type": given}}),
            )
            .unwrap_err()
            .to_string();
        assert!(e.contains(&format!("did you mean `{meant}`?")), "{e}");
    }
}

#[test]
fn a_tile_map_is_added_filled_changed_read_and_removed_through_the_commands() {
    let mut s = with_town();
    let added = s.run("tilemap.add", &ground()).unwrap();
    let id = added["id"].as_u64().unwrap();
    assert_eq!(
        added,
        json!({"id": id, "cells": [4, 3], "cell_m": [0.5, 0.5], "filled": 0}),
        "{added}"
    );
    // Empty until a cell is set.
    let got = s.run("tilemap.get", &json!({"entity": id})).unwrap();
    assert_eq!(
        got,
        json!({
            "id": id, "name": "Ground", "position": [0.0, 0.0, 0.0], "rotation_y_deg": 0.0,
            "pitch_deg": 0.0, "roll_deg": 0.0, "scale": 1.0,
            "tilemap": {"sheet": "town", "cells": [4, 3], "cell_m": [0.5, 0.5], "tiles": vec![-1; 12]},
            "filled": 0
        }),
        "{got}"
    );
    // Cells set, many at once: the answer counts the cells that changed.
    let cells = json!({"entity": "Ground", "cells": [[0, 0, 3], [1, 0, 3], [3, 2, 7], [2, 1, -1]]});
    let r = s.run("tilemap.set_cells", &cells).unwrap();
    assert_eq!(r, json!({"id": id, "changed": 3}), "{r}");
    let r = s.run("tilemap.set_cells", &cells).unwrap();
    assert_eq!(r["changed"], 0, "{r}");
    assert_eq!(
        tiles_of(&mut s, id),
        json!([3, 3, -1, -1, -1, -1, -1, -1, -1, -1, -1, 7])
    );
    // Emptied again.
    s.run(
        "tilemap.set_cells",
        &json!({"entity": id, "cells": [[0, 0, -1]]}),
    )
    .unwrap();
    assert_eq!(tiles_of(&mut s, id)[0], json!(-1));
    // Changed: only the fields given; the tiles stay.
    s.run(
        "tilemap.update",
        &json!({"entity": "Ground", "tint": [0.5, 0.5, 0.5], "opacity": 0.8, "plane": "wall", "alpha": "cutout", "filter": "nearest"}),
    )
    .unwrap();
    let got = s.run("tilemap.get", &json!({"entity": id})).unwrap();
    assert_eq!(
        got["tilemap"],
        json!({
            "sheet": "town", "plane": "wall", "cells": [4, 3], "cell_m": [0.5, 0.5],
            "tiles": [-1, 3, -1, -1, -1, -1, -1, -1, -1, -1, -1, 7],
            "tint": [0.5, 0.5, 0.5], "opacity": 0.8, "alpha": "cutout", "filter": "nearest"
        }),
        "{got}"
    );
    assert_eq!(got["filled"], 2);
    // A smaller grid keeps the tiles that fit, row-major; a bigger one empties the rest.
    s.run("tilemap.update", &json!({"entity": id, "cells": [2, 2]}))
        .unwrap();
    assert_eq!(tiles_of(&mut s, id), json!([-1, 3, -1, -1]));
    s.run(
        "tilemap.update",
        &json!({"entity": id, "cells": [2, 3], "cell_m": [1.0, 2.0]}),
    )
    .unwrap();
    assert_eq!(tiles_of(&mut s, id), json!([-1, 3, -1, -1, -1, -1]));
    // Tiles given with a grid: as many as the cells.
    s.run(
        "tilemap.update",
        &json!({"entity": id, "cells": [3, 1], "tiles": [0, -1, 2]}),
    )
    .unwrap();
    assert_eq!(tiles_of(&mut s, id), json!([0, -1, 2]));
    // Undo, step by step, and redo.
    s.undo().unwrap();
    assert_eq!(tiles_of(&mut s, id), json!([-1, 3, -1, -1, -1, -1]));
    s.undo().unwrap();
    assert_eq!(tiles_of(&mut s, id), json!([-1, 3, -1, -1]));
    s.redo().unwrap();
    assert_eq!(tiles_of(&mut s, id), json!([-1, 3, -1, -1, -1, -1]));
    // The file keeps it, and the same world comes back.
    let text = s.document().to_json().unwrap();
    assert_eq!(&World::from_json(&text).unwrap(), s.document());
    assert_eq!(
        s.document()
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .tile_map()
            .unwrap()
            .plane,
        TilePlane::Wall
    );
    // Hostile cells: outside the grid, a tile past the last, below -1, not a triple, none.
    refuse(
        &mut s,
        "tilemap.set_cells",
        json!({"entity": id, "cells": [[0, 0, 1], [3, 0, 1]]}),
        &[
            "`cells[1]` is [3, 0, 1]: the map has 2 columns and 3 rows, so the column must be 0 to 1 and the row 0 to 2",
        ],
    );
    refuse(
        &mut s,
        "tilemap.set_cells",
        json!({"entity": id, "cells": [[0, 2, 8]]}),
        &[
            "`cells[0]` is [0, 2, 8]: past the last frame of sheet \"town\" (it holds 8 frames, 0 to 7)",
        ],
    );
    refuse(
        &mut s,
        "tilemap.set_cells",
        json!({"entity": id, "cells": [[0, 0, -2]]}),
        &["`cells[0]` is [0, 0, -2]: a tile is a frame of the sheet, or -1 for an empty cell"],
    );
    refuse(
        &mut s,
        "tilemap.set_cells",
        json!({"entity": id, "cells": [[0, 0]]}),
        &["`cells[0]` must be [column, row, tile]"],
    );
    refuse(
        &mut s,
        "tilemap.set_cells",
        json!({"entity": id, "cells": []}),
        &["`cells` holds 0 cells; give 1 to 262144"],
    );
    refuse(
        &mut s,
        "tilemap.update",
        json!({"entity": id, "cells": [4, 4], "tiles": [0, 1, 2]}),
        &["`tiles` holds 3 tiles for a 4 x 4 map (expected 16)"],
    );
    refuse(
        &mut s,
        "tilemap.update",
        json!({"entity": id, "sheet": "tiwn"}),
        &["tilemap.sheet is \"tiwn\"", "did you mean \"town\"?"],
    );
    // On an entity that exists: the entity's pose is the map's.
    let wall = s
        .run(
            "entity.add",
            &json!({"name": "Wall", "position": [10.0, 0.0, 0.0], "rotation_y_deg": 90.0, "components": [{"type": "shape", "kind": "box", "size": [4.0, 3.0, 0.2], "color": [0.5, 0.5, 0.5]}]}),
        )
        .unwrap()["id"]
        .clone();
    let on = s
        .run(
            "tilemap.add",
            &json!({"entity": "Wall", "sheet": "town", "plane": "wall", "cells": [1, 1], "cell_m": [1.0, 1.0], "tiles": [4]}),
        )
        .unwrap();
    assert_eq!(
        on,
        json!({"id": wall, "cells": [1, 1], "cell_m": [1.0, 1.0], "filled": 1}),
        "{on}"
    );
    let got = s.run("tilemap.get", &json!({"entity": wall})).unwrap();
    assert_eq!(got["position"], json!([10.0, 0.0, 0.0]));
    assert_eq!(got["rotation_y_deg"], json!(90.0));
    assert_eq!(got["tilemap"]["plane"], json!("wall"));
    assert_eq!(got["tilemap"]["tiles"], json!([4]));
    assert_eq!(
        s.run("entity.get", &json!({"id": wall})).unwrap()["components"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Not twice on one entity, and not with a placement.
    refuse(
        &mut s,
        "tilemap.add",
        json!({"entity": "Wall", "sheet": "town", "cells": [1, 1], "cell_m": [1.0, 1.0]}),
        &["already has a `tilemap` component; tilemap.update changes it"],
    );
    refuse(
        &mut s,
        "tilemap.add",
        json!({"entity": "Ground", "position": [0.0, 0.0, 0.0], "sheet": "town", "cells": [1, 1], "cell_m": [1.0, 1.0]}),
        &["`position` places a new entity; with `entity` the map stands on that entity as it is"],
    );
    // Removed: the entity stays, with its other components; and undo.
    s.run("tilemap.remove", &json!({"entity": wall})).unwrap();
    let e = s.run("entity.get", &json!({"id": wall})).unwrap();
    assert_eq!(e["components"].as_array().unwrap().len(), 1);
    assert_eq!(e["components"][0]["type"], json!("shape"));
    s.undo().unwrap();
    assert_eq!(
        s.run("tilemap.get", &json!({"entity": wall})).unwrap()["tilemap"]["tiles"],
        json!([4])
    );
    // An entity without one: refused, naming what it has.
    let empty = s
        .run(
            "entity.add",
            &json!({"name": "Nothing", "position": [0.0, 0.0, 0.0]}),
        )
        .unwrap()["id"]
        .clone();
    for command in [
        "tilemap.get",
        "tilemap.update",
        "tilemap.set_cells",
        "tilemap.remove",
    ] {
        let params = match command {
            "tilemap.update" => {
                json!({"entity": empty, "sheet": "town", "cells": [1, 1], "cell_m": [1.0, 1.0]})
            }
            "tilemap.set_cells" => json!({"entity": empty, "cells": [[0, 0, 0]]}),
            _ => json!({"entity": empty}),
        };
        let e = s.run(command, &params).unwrap_err().to_string();
        assert!(
            e.contains(&format!(
                "{command}: entity {empty} has no `tilemap` component"
            )),
            "{e}"
        );
    }
}

#[test]
fn a_tile_map_changes_on_a_running_world_and_the_document_stays() {
    let mut s = with_town();
    let id = s.run("tilemap.add", &ground()).unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("sim.start", &Value::Null).unwrap();
    let undoable = common::undo_depth(&s);
    // The game master paves a road while the world plays: the running world shows it, the
    // document does not.
    s.run(
        "tilemap.set_cells",
        &json!({"entity": id, "cells": [[0, 0, 1], [1, 0, 1], [2, 0, 1]]}),
    )
    .unwrap();
    assert_eq!(tiles_of(&mut s, id)[0], json!(1));
    assert_eq!(
        s.document()
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .tile_map()
            .unwrap()
            .tiles[0],
        -1
    );
    // Nothing of it is an undo step: the document did not change.
    assert_eq!(common::undo_depth(&s), undoable);
    // A sheet and a map added while playing are on the running world too.
    s.run(
        "sheet.add",
        &json!({"name": "road", "image": "sprites/road.png"}),
    )
    .unwrap();
    assert!(s.current_world().sheet("road").is_some());
    assert!(s.document().sheet("road").is_none());
    let added = s
        .run(
            "tilemap.add",
            &json!({"name": "Road", "position": [0.0, 0.0, 0.0], "sheet": "road", "cells": [1, 1], "cell_m": [2.0, 2.0], "tiles": [0]}),
        )
        .unwrap();
    assert_eq!(added["filled"], 1);
    s.run("tilemap.remove", &json!({"entity": added["id"].clone()}))
        .unwrap();
    // Keeping the running world makes it the document.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert_eq!(
        s.document()
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .tile_map()
            .unwrap()
            .tiles[0],
        1
    );
}

#[test]
fn query_tile_says_the_cell_a_point_is_on() {
    let mut s = with_town();
    let id = s
        .run(
            "tilemap.add",
            &json!({"name": "Ground", "position": [0.0, 0.0, 0.0], "sheet": "town", "cells": [4, 3], "cell_m": [0.5, 0.5], "tiles": [0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3]}),
        )
        .unwrap()["id"]
        .clone();
    fn ask(s: &mut Session, entity: &Value, point: Value, within: Option<Value>) -> Value {
        let mut p = json!({"entity": entity, "point": point});
        if let Some(w) = within {
            p["within_m"] = w;
        }
        s.run("query.tile", &p).unwrap()
    }
    let tile = |s: &mut Session, point: Value, within: Option<Value>| ask(s, &id, point, within);
    // The centre of cell (1, 2): 0.75 m along the columns, 1.25 m along the rows.
    assert_eq!(
        tile(&mut s, json!([0.75, 0.1, 1.25]), None),
        json!({"entity": id, "sheet": "town", "plane": "ground", "cells": [4, 3], "cell": [1, 2], "tile": 1, "centre_m": [0.75, 0.0, 1.25]})
    );
    // The corner of cell (0, 0) is the entity's position.
    assert_eq!(
        tile(&mut s, json!([0.0, 0.0, 0.0]), None)["cell"],
        json!([0, 0])
    );
    // Beside the grid: the far edges belong to no cell.
    assert_eq!(
        tile(&mut s, json!([2.0, 0.0, 0.5]), None)["cell"],
        Value::Null
    );
    assert_eq!(
        tile(&mut s, json!([0.5, 0.0, 1.5]), None)["cell"],
        Value::Null
    );
    assert_eq!(
        tile(&mut s, json!([-0.1, 0.0, 0.5]), None)["cell"],
        Value::Null
    );
    // Off the plane by more than the default half metre, on it with a wider one.
    assert_eq!(
        tile(&mut s, json!([0.75, 0.8, 1.25]), None)["cell"],
        Value::Null
    );
    assert_eq!(
        tile(&mut s, json!([0.75, 0.8, 1.25]), Some(json!(1.0)))["cell"],
        json!([1, 2])
    );
    refuse(
        &mut s,
        "query.tile",
        json!({"entity": id, "point": [0.75, 0.0, 1.25], "within_m": 101.0}),
        &["`within_m` must be from 0 to 100 metres"],
    );
    // Turned 180 degrees and scaled 2 on every axis: the grid runs from the position to
    // -x and -z, a cell a metre wide.
    let turned = s
        .run(
            "entity.set",
            &json!({"id": id, "rotation_y_deg": 180.0, "scale": 2.0}),
        )
        .unwrap();
    assert_eq!(turned["id"], id);
    assert_eq!(
        tile(&mut s, json!([-0.75, 0.0, -0.25]), None)["cell"],
        json!([0, 0])
    );
    assert_eq!(
        tile(&mut s, json!([-1.25, 0.0, -2.25]), None)["cell"],
        json!([1, 2])
    );
    assert_eq!(
        tile(&mut s, json!([-4.25, 0.0, -0.25]), None)["cell"],
        Value::Null
    );
    // A wall: columns to +x, rows down (-y), facing +z.
    let wall = s
        .run(
            "tilemap.add",
            &json!({"name": "Facade", "position": [10.0, 3.0, 0.0], "sheet": "town", "plane": "wall", "cells": [4, 2], "cell_m": [0.5, 0.5], "tiles": [0, 1, 2, 3, 4, 5, 6, 7]}),
        )
        .unwrap()["id"]
        .clone();
    let on_wall = |s: &mut Session, point: Value| ask(s, &wall, point, None);
    assert_eq!(
        on_wall(&mut s, json!([10.25, 2.75, 0.0]))["cell"],
        json!([0, 0])
    );
    assert_eq!(
        on_wall(&mut s, json!([11.75, 2.25, 0.1]))["cell"],
        json!([3, 1])
    );
    assert_eq!(
        on_wall(&mut s, json!([10.25, 3.25, 0.0]))["cell"],
        Value::Null
    );
    assert_eq!(
        on_wall(&mut s, json!([11.75, 2.25, 0.1]))["plane"],
        json!("wall")
    );
    // An entity without a tile map, or one that is not.
    let empty = s
        .run(
            "entity.add",
            &json!({"name": "Nothing", "position": [0.0, 0.0, 0.0]}),
        )
        .unwrap()["id"]
        .clone();
    let e = s
        .run(
            "query.tile",
            &json!({"entity": empty, "point": [0.0, 0.0, 0.0]}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains(&format!(
            "query.tile: entity {empty} has no `tilemap` component"
        )),
        "{e}"
    );
    // While the world plays: the same answer, on the running world.
    s.run("sim.start", &Value::Null).unwrap();
    assert_eq!(
        tile(&mut s, json!([-0.75, 0.0, -0.25]), None)["cell"],
        json!([0, 0])
    );
}

#[test]
fn sprites_and_tile_maps_take_no_part_in_the_simulation() {
    // The example world with a sheet, a sprite on the ground the Scout walks over, one on the
    // Scout itself and a tile map under both, against the example world as it is.
    let mut plain = Session::new(example_world());
    let mut drawn = Session::new(example_world());
    drawn
        .run(
            "sheet.add",
            &json!({"name": "town", "image": "sprites/town.png", "grid": [4, 2]}),
        )
        .unwrap();
    let scout = drawn.run("entity.get", &json!({"id": "Scout"})).unwrap()["id"].clone();
    drawn
        .run(
            "entity.add",
            &json!({"name": "Lamp", "position": [8.0, 0.0, 8.0], "components": [{"type": "sprite", "sheet": "town", "size_m": [3.0, 3.0], "facing": "cylindrical"}]}),
        )
        .unwrap();
    drawn
        .run(
            "entity.set_component",
            &json!({"id": scout, "component": {"type": "sprite", "sheet": "town", "size_m": [0.2, 0.2], "fps": 12.0, "pivot": [0.5, 0.0]}}),
        )
        .unwrap();
    drawn
        .run(
            "tilemap.add",
            &json!({"name": "Ground", "position": [0.0, -0.01, 0.0], "sheet": "town", "cells": [64, 64], "cell_m": [1.0, 1.0], "tiles": vec![3; 4096]}),
        )
        .unwrap();
    // A ray and a line of sight pass through them as if they were not there.
    let ray = json!({"origin": [8.0, 1.0, 0.0], "direction": [0.0, 0.0, 1.0]});
    assert_eq!(
        plain.run("query.raycast", &ray).unwrap(),
        drawn.run("query.raycast", &ray).unwrap(),
        "a sprite changes no ray"
    );
    // The Scout walks the same, sees the same and meets the same events; the state hash is
    // the hash of the world's text too, so it differs by the decoration, as it does by a
    // decal.
    let (a, b) = (&mut plain, &mut drawn);
    a.run("sim.start", &Value::Null).unwrap();
    b.run("sim.start", &Value::Null).unwrap();
    let input = json!({"entity": "Scout", "forward": 1, "yaw_deg": 90});
    a.run("sim.input", &input).unwrap();
    b.run("sim.input", &input).unwrap();
    for _ in 0..4 {
        let sa = a.run("sim.step", &json!({"seconds": 1})).unwrap();
        let sb = b.run("sim.step", &json!({"seconds": 1})).unwrap();
        assert_ne!(sa["hash"], sb["hash"], "the sprite is in the world's text");
        for (ca, cb) in sa["characters"]
            .as_array()
            .unwrap()
            .iter()
            .zip(sb["characters"].as_array().unwrap())
        {
            for what in ["id", "position", "velocity", "grounded", "health", "sees"] {
                assert_eq!(ca[what], cb[what], "{what}: {ca} against {cb}");
            }
        }
        assert_eq!(sa["events"], sb["events"]);
    }
}

#[test]
fn entity_set_shows_and_hides_a_sprite_a_tile_map_and_a_glow() {
    let map = json!({"type": "tilemap", "sheet": "town", "cells": [2, 1], "cell_m": [1.0, 1.0], "tiles": [1, 2]});
    let pane = json!({"type": "glow", "strength": 2.0});
    let mut s = with_town();
    for (name, components) in [
        ("Sign", json!([sign()])),
        ("Ground", json!([map.clone()])),
        ("Lamp", json!([sign(), pane.clone()])),
    ] {
        s.run(
            "entity.add",
            &json!({"name": name, "position": [0.0, 0.0, 0.0], "components": components}),
        )
        .unwrap();
    }
    let named = |s: &Session, name: &str| {
        s.document()
            .entity(s.document().find(name).unwrap())
            .unwrap()
            .clone()
    };
    // Hidden: the file says so, once per picture.
    for name in ["Sign", "Ground", "Lamp"] {
        let out = s
            .run("entity.set", &json!({"id": name, "visible": false}))
            .unwrap();
        assert_eq!(out["id"], s.document().find(name).unwrap().0);
    }
    let text = s.document().to_json().unwrap();
    assert_eq!(text.matches("\"visible\": false").count(), 4, "{text}");
    assert!(!named(&s, "Sign").sprite().unwrap().visible);
    assert!(!named(&s, "Ground").tile_map().unwrap().visible);
    let lamp = named(&s, "Lamp");
    assert!(!lamp.sprite().unwrap().visible);
    assert!(!lamp.glow().unwrap().visible);
    // Shown again: the flag is gone from the file.
    for name in ["Sign", "Ground", "Lamp"] {
        s.run("entity.set", &json!({"id": name, "visible": true}))
            .unwrap();
    }
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("visible"), "{text}");
    // An entity with no picture to show or hide is refused, and says so.
    s.run(
        "entity.remove_component",
        &json!({"id": "Sign", "type": "sprite"}),
    )
    .unwrap();
    let e = s
        .run("entity.set", &json!({"id": "Sign", "visible": false}))
        .unwrap_err();
    assert!(e.to_string().starts_with("entity.set: "), "{e}");
    assert!(e.to_string().contains("no shape or model"), "{e}");
}

#[test]
fn a_picture_hidden_on_a_running_world_is_hidden_in_the_document_once_kept() {
    let mut s = common::with_sheets(true, true);
    let ground = s.document().find("Ground").unwrap();
    s.run("entity.set", &json!({"id": ground, "visible": false}))
        .unwrap();
    // The running world hides the map; the document is untouched until the result is kept.
    assert!(
        !s.current_world()
            .entity(ground)
            .unwrap()
            .tile_map()
            .unwrap()
            .visible
    );
    assert!(
        s.document()
            .entity(ground)
            .unwrap()
            .tile_map()
            .unwrap()
            .visible
    );
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert!(
        !s.document()
            .entity(ground)
            .unwrap()
            .tile_map()
            .unwrap()
            .visible
    );
}
