//! Sheets, sprites and tile maps: the frames of a grid, the frame of a flip-book, the file
//! format writes only what is set and reads it back, the checks name the field and the nearest
//! valid value, a cell of a map under a world point, and a world without them keeps its text.

use crate::limits::{SHEET_FRAMES_MAX, SHEET_GRID_MAX, TILEMAPS_MAX};
use crate::{
    Component, EMPTY_TILE, EntityDraft, Scale, Sheet, Sprite, SpriteAlpha, SpriteFacing,
    SpriteFilter, TileMap, TilePlane, World,
};
use serde_json::json;

/// A world with the sheet `town` (a 4 x 2 grid) and an entity `Billboard` showing frame 2 of
/// it, 2 by 1 metres, standing on its position.
fn world_with_sprite() -> World {
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
    world
        .add_entity(EntityDraft {
            name: "Billboard".into(),
            position: [3.0, 0.0, -2.0],
            components: vec![Component::Sprite(
                Sprite::new("town", 2, [2.0, 1.0]).standing(),
            )],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    world
}

/// A world with the sheet `town` (a 4 x 2 grid).
fn town() -> World {
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
    world
}

/// `world` after adding an entity `A` with `component`; `Ok` or the error.
fn with_component(world: &mut World, component: Component) -> Result<World, crate::WorldError> {
    world.add_entity(EntityDraft {
        name: "A".into(),
        components: vec![component],
        ..EntityDraft::default()
    })?;
    Ok(world.clone())
}

/// `add_entity` with `component` is refused by the component's own rules; the error names
/// `field` and says `part`.
fn refused(component: Component, field: &str, part: &str) {
    let mut world = town();
    let e = with_component(&mut world, component)
        .err()
        .unwrap_or_else(|| panic!("{field} was accepted"))
        .to_string();
    assert!(e.starts_with("entity 1: "), "names the entity: {e}");
    assert!(e.contains(&format!(": {field} is")), "{field}: {e}");
    assert!(e.contains(part), "{field}: {e}");
}

/// A world with the sheet `tiles` (8 frames in one row) and an entity `Ground` carrying a
/// 4 x 3 map of half-metre cells on the ground, every cell empty but two.
fn world_with_map(tiles: Vec<i32>) -> World {
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("tiles".into(), Sheet::new("tiles/ground.png", [8, 1]));
    world
        .add_entity(EntityDraft {
            name: "Ground".into(),
            components: vec![Component::TileMap(TileMap::new(
                "tiles",
                TilePlane::Ground,
                [4, 3],
                [0.5, 0.5],
                tiles,
            ))],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    world
}

/// The 12 tiles of the 4 x 3 map: all empty.
fn twelve_empty() -> Vec<i32> {
    vec![EMPTY_TILE; 12]
}

/// A 4 x 3 map of half-metre cells of the sheet `tiles`, with `tiles`.
fn map_of(tiles: Vec<i32>) -> TileMap {
    TileMap::new("tiles", TilePlane::Ground, [4, 3], [0.5, 0.5], tiles)
}

#[test]
fn a_sheet_counts_its_frames_and_cuts_its_image() {
    let sheet = Sheet::new("sprites/town.png", [4, 2]);
    assert_eq!(sheet.frames(), 8);
    assert_eq!(sheet.frame_rect(0), [0.0, 0.0, 0.25, 0.5]);
    assert_eq!(sheet.frame_rect(3), [0.75, 0.0, 1.0, 0.5]);
    assert_eq!(sheet.frame_rect(4), [0.0, 0.5, 0.25, 1.0]);
    assert_eq!(sheet.frame_rect(7), [0.75, 0.5, 1.0, 1.0]);
    // A frame past the last is the last.
    assert_eq!(sheet.frame_rect(99), sheet.frame_rect(7));
    // One frame by default.
    assert_eq!(
        Sheet::new("a.png", [1, 1]).frame_rect(0),
        [0.0, 0.0, 1.0, 1.0]
    );
}

#[test]
fn a_flip_book_steps_at_its_rate_and_loops() {
    let sheet = Sheet::new("sprites/walk.png", [4, 1]);
    // 4 frames, 8 frames a second: half a second is four steps, back at the start.
    assert_eq!(sheet.frame_at(1, 8.0, 0.0), 1);
    assert_eq!(sheet.frame_at(1, 8.0, 0.1), 1);
    assert_eq!(sheet.frame_at(1, 8.0, 0.125), 2);
    assert_eq!(sheet.frame_at(1, 8.0, 0.3), 3);
    assert_eq!(sheet.frame_at(1, 8.0, 0.5), 1);
    // A still picture shows its own frame, whatever the clock.
    assert_eq!(sheet.frame_at(2, 0.0, 100.0), 2);
    assert_eq!(sheet.frame_at(2, 0.0, f64::NAN), 2);
    // A clock before the start, or not a number, shows the first frame.
    assert_eq!(sheet.frame_at(2, 8.0, -1.0), 2);
    assert_eq!(sheet.frame_at(2, 8.0, f64::NAN), 2);
    assert_eq!(sheet.frame_at(2, 8.0, f64::INFINITY), 2);
    // A clock far away does not overflow.
    assert_eq!(sheet.frame_at(2, 8.0, 1.0e30), 2);
    // A sheet with one frame shows it.
    assert_eq!(Sheet::new("a.png", [1, 1]).frame_at(0, 60.0, 1.0), 0);
}

#[test]
fn the_file_writes_only_what_is_set_and_reads_it_back() {
    let sheet: Sheet = serde_json::from_value(json!({"image": "sprites/town.png"})).unwrap();
    assert_eq!(sheet, Sheet::new("sprites/town.png", [1, 1]));
    assert_eq!(
        serde_json::to_value(&sheet).unwrap(),
        json!({"image": "sprites/town.png"})
    );
    assert_eq!(
        serde_json::to_value(Sheet::new("sprites/town.png", [4, 2])).unwrap(),
        json!({"image": "sprites/town.png", "grid": [4, 2]})
    );

    let sprite: Sprite =
        serde_json::from_value(json!({"sheet": "town", "size_m": [2.0, 1.0]})).unwrap();
    assert_eq!(
        serde_json::to_value(&sprite).unwrap(),
        json!({"sheet": "town", "size_m": [2.0, 1.0]})
    );
    assert_eq!(sprite.frame, 0);
    assert_eq!(sprite.fps, 0.0);
    assert_eq!(sprite.pivot, [0.5, 0.5]);
    assert_eq!(sprite.facing, SpriteFacing::World);
    assert_eq!(sprite.tint, [1.0f32; 3]);
    assert_eq!(sprite.opacity, 1.0);
    assert_eq!(sprite.alpha, SpriteAlpha::Blend);
    assert_eq!(sprite.filter, SpriteFilter::Linear);

    let sprite = Sprite::new("town", 3, [2.0, 1.0])
        .flip_book(12.0)
        .at([0.5, 1.0])
        .facing(SpriteFacing::Cylindrical);
    let value = serde_json::to_value(&sprite).unwrap();
    assert_eq!(
        value,
        json!({
            "sheet": "town",
            "size_m": [2.0, 1.0],
            "frame": 3,
            "fps": 12.0,
            "pivot": [0.5, 1.0],
            "facing": "cylindrical",
        })
    );
    let back: Sprite = serde_json::from_value(value).unwrap();
    assert_eq!(back, sprite);

    let map = TileMap::new(
        "tiles",
        TilePlane::Ground,
        [2, 1],
        [1.0, 1.0],
        vec![0, EMPTY_TILE],
    );
    assert_eq!(
        serde_json::to_value(&map).unwrap(),
        json!({"sheet": "tiles", "cells": [2, 1], "cell_m": [1.0, 1.0], "tiles": [0, -1]})
    );
    let back: TileMap = serde_json::from_value(json!({
        "sheet": "tiles",
        "cells": [2, 1],
        "cell_m": [1.0, 1.0],
        "tiles": [0, -1]
    }))
    .unwrap();
    assert_eq!(back, map);
    assert_eq!(back.plane, TilePlane::Ground);
    assert_eq!(back.filter, SpriteFilter::Linear);
    assert_eq!(back.alpha, SpriteAlpha::Blend);

    // An unknown field is refused, never guessed at.
    assert!(
        serde_json::from_value::<Sprite>(
            json!({"sheet": "town", "size_m": [1.0, 1.0], "colour": [1.0, 0.0, 0.0]})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<TileMap>(json!({
            "sheet": "tiles", "cells": [2, 1], "cell_m": [1.0, 1.0], "tiles": [0, -1], "flip": true
        }))
        .is_err()
    );
}

#[test]
fn a_world_with_sprites_keeps_its_text_through_the_file() {
    let mut world = world_with_sprite();
    world
        .add_entity(EntityDraft {
            name: "Ground".into(),
            components: vec![Component::TileMap(TileMap::new(
                "town",
                TilePlane::Wall,
                [4, 2],
                [0.5, 0.5],
                vec![7, 6, 5, 4, 3, 2, 1, 0],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = world.to_json().unwrap();
    // Written the same every time, and in the order of the file.
    assert_eq!(text, world.to_json().unwrap());
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value["sheets"],
        json!({"town": {"image": "sprites/town.png", "grid": [4, 2]}})
    );
    assert!(
        text.contains("\"sheets\""),
        "the sheets table is written: {text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert_eq!(
        back.sheet("town"),
        Some(&Sheet::new("sprites/town.png", [4, 2]))
    );
    assert_eq!(back.sheet("nope"), None);
    let billboard = back.entities().find(|e| e.name == "Billboard").unwrap();
    assert_eq!(
        billboard.sprite(),
        Some(&Sprite::new("town", 2, [2.0, 1.0]).standing())
    );
    let ground = back.entities().find(|e| e.name == "Ground").unwrap();
    assert_eq!(ground.tile_map().map(|m| m.plane), Some(TilePlane::Wall));
    assert_eq!(back.sheet_users("town").len(), 2);
    assert!(back.sheet_users("nope").is_empty());
    // A world's text has the key only when it has a sheet.
    assert!(!World::new("w", 1).to_json().unwrap().contains("\"sheets\""));
}

#[test]
fn a_sheet_is_checked_and_names_its_field() {
    let refused = |sheet: Sheet, field: &str, part: &str| {
        let mut world = World::new("w", 1);
        world.sheets.insert("town".into(), sheet);
        let e = world
            .validate()
            .err()
            .unwrap_or_else(|| panic!("{field} was accepted"));
        assert!(e.to_string().contains(&format!("{field} is")), "{e}");
        assert!(e.to_string().contains(part), "{e}");
    };
    refused(
        Sheet::new("textures/stone.png", [4, 2]),
        "sheets.town.image",
        "texture store",
    );
    refused(
        Sheet::new("sprites/../town.png", [4, 2]),
        "sheets.town.image",
        "without `..`",
    );
    refused(Sheet::new("town", [4, 2]), "sheets.town.image", ".png");
    refused(
        Sheet::new("sprites/town.png", [0, 2]),
        "sheets.town.grid[0]",
        "from 1 to",
    );
    refused(
        Sheet::new("sprites/town.png", [4, SHEET_GRID_MAX + 1]),
        "sheets.town.grid[1]",
        &SHEET_GRID_MAX.to_string(),
    );
    refused(
        Sheet::new("sprites/town.png", [SHEET_GRID_MAX, SHEET_GRID_MAX]),
        "sheets.town.grid",
        &SHEET_FRAMES_MAX.to_string(),
    );
    // The name of a sheet is a plain name.
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("town square".into(), Sheet::new("sprites/town.png", [4, 2]));
    let e = world.validate().err().unwrap().to_string();
    assert!(e.contains("sheets is \"town square\""), "{e}");
    assert!(e.contains("ASCII letters"), "{e}");
}

#[test]
fn a_sprite_is_checked_and_names_its_field() {
    refused(
        Component::Sprite(Sprite::new("town square", 0, [2.0, 1.0])),
        "sprite.sheet",
        "ASCII letters",
    );
    refused(
        Component::Sprite(Sprite::new("town", 0, [0.0, 1.0])),
        "sprite.size_m[0]",
        "0.01",
    );
    refused(
        Component::Sprite(Sprite::new("town", 0, [2.0, f64::NAN])),
        "sprite.size_m[1]",
        "finite number",
    );
    refused(
        Component::Sprite(Sprite::new("town", 0, [2.0, 1.0]).at([0.5, 1.5])),
        "sprite.pivot[1]",
        "0 to 1",
    );
    refused(
        Component::Sprite(Sprite::new("town", 0, [2.0, 1.0]).flip_book(f64::NAN)),
        "sprite.fps",
        "finite number",
    );
    refused(
        Component::Sprite(Sprite::new("town", 0, [2.0, 1.0]).flip_book(121.0)),
        "sprite.fps",
        "120",
    );
    let mut sprite = Sprite::new("town", 0, [2.0, 1.0]);
    sprite.tint = [1.0, 2.0, 1.0];
    refused(Component::Sprite(sprite), "sprite.tint[1]", "0 to 1");
    let mut sprite = Sprite::new("town", 0, [2.0, 1.0]);
    sprite.opacity = -0.5;
    refused(Component::Sprite(sprite), "sprite.opacity", "0 to 1");
    // The ends are taken: a still picture's frame 0, a pivot at a corner, black, clear.
    let mut sprite = Sprite::new("town", 0, [0.01, 1000.0]).at([0.0, 1.0]);
    sprite.tint = [0.0; 3];
    sprite.opacity = 0.0;
    assert!(with_component(&mut town(), Component::Sprite(sprite)).is_ok());
}

#[test]
fn a_sprite_names_a_sheet_that_is_and_a_frame_it_has() {
    let mut world = town();
    world
        .sheets
        .insert("crown".into(), Sheet::new("sprites/crown.png", [1, 1]));
    // A sheet that is not: the nearest by its letters is named first.
    let mut w = world.clone();
    with_component(
        &mut w,
        Component::Sprite(Sprite::new("tiwn", 0, [1.0, 1.0])),
    )
    .unwrap();
    let e = w.validate().err().unwrap().to_string();
    assert!(
        e.contains("sprite.sheet is \"tiwn\"; no sheet has that name; did you mean \"town\"? The sheets are: crown, town"),
        "{e}"
    );
    // A frame past the last.
    let mut w = world.clone();
    with_component(
        &mut w,
        Component::Sprite(Sprite::new("town", 8, [1.0, 1.0])),
    )
    .unwrap();
    let e = w.validate().err().unwrap().to_string();
    assert!(
        e.contains("sprite.frame is 8; sheet \"town\" holds 8 frames (0 to 7): a 4 x 2 grid"),
        "{e}"
    );
    // The last frame is taken.
    let mut w = world.clone();
    with_component(
        &mut w,
        Component::Sprite(Sprite::new("town", 7, [1.0, 1.0])),
    )
    .unwrap();
    assert!(w.validate().is_ok());
    // With no sheet at all, the error says so.
    let mut w = World::new("w", 1);
    with_component(
        &mut w,
        Component::Sprite(Sprite::new("town", 0, [1.0, 1.0])),
    )
    .unwrap();
    let e = w.validate().err().unwrap().to_string();
    assert!(
        e.contains(
            "no sheet has that name; the world's `sheets` is empty (add one with sheet.add)"
        ),
        "{e}"
    );
    // The same through a change of the table: a sheet cut differently leaves a frame past
    // the last.
    let mut w = town();
    with_component(
        &mut w,
        Component::Sprite(Sprite::new("town", 5, [1.0, 1.0])),
    )
    .unwrap();
    assert!(w.validate().is_ok());
    let before = w.clone();
    w.sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 1]));
    let e = w.validate_change(&before).err().unwrap().to_string();
    assert!(
        e.contains("sprite.frame is 5; sheet \"town\" holds 4 frames"),
        "{e}"
    );
}

#[test]
fn a_tile_map_is_checked_and_names_its_field() {
    let mut map = map_of(twelve_empty());
    map.sheet = "tile set".into();
    refused(Component::TileMap(map), "tilemap.sheet", "ASCII letters");
    let mut map = map_of(vec![]);
    map.cells = [1025, 3];
    refused(Component::TileMap(map), "tilemap.cells[0]", "1024");
    let mut map = map_of(vec![]);
    map.cells = [1024, 300];
    refused(Component::TileMap(map), "tilemap.cells", "262144");
    // The grid's ends.
    let mut map = map_of(vec![]);
    map.cells = [0, 3];
    refused(Component::TileMap(map), "tilemap.cells[0]", "from 1 to");
    let mut map = map_of(twelve_empty());
    map.cell_m = [0.0, 0.5];
    refused(Component::TileMap(map), "tilemap.cell_m[0]", "0.01");
    let mut map = map_of(twelve_empty());
    map.cell_m = [0.5, 1001.0];
    refused(Component::TileMap(map), "tilemap.cell_m[1]", "1000");
    let mut map = map_of(twelve_empty());
    map.tint = [4.0, 1.0, 1.0];
    refused(Component::TileMap(map), "tilemap.tint[0]", "0 to 1");
    let mut map = map_of(twelve_empty());
    map.opacity = 2.0;
    refused(Component::TileMap(map), "tilemap.opacity", "0 to 1");
    // The ends are taken.
    let mut map = map_of(vec![0, EMPTY_TILE]);
    map.cells = [2, 1];
    map.cell_m = [0.01, 1000.0];
    map.tint = [0.0; 3];
    map.opacity = 0.0;
    assert!(with_component(&mut town(), Component::TileMap(map)).is_ok());
}

#[test]
fn a_tile_map_has_as_many_tiles_as_cells() {
    refused(
        Component::TileMap(map_of(vec![0; 11])),
        "tilemap.tiles",
        "11 tiles for a 4 x 3 map (expected 12)",
    );
    refused(
        Component::TileMap(map_of(vec![0; 13])),
        "tilemap.tiles",
        "13 tiles for a 4 x 3 map (expected 12)",
    );
    // A tile below -1.
    let mut tiles = twelve_empty();
    tiles[5] = -2;
    refused(
        Component::TileMap(map_of(tiles)),
        "tilemap.tiles[5]",
        "a tile is a frame of the sheet, or -1 for an empty cell",
    );
    // A tile past the last frame of its sheet: the world's check, which knows the sheet
    // (the sheet `tiles` has 8 frames).
    let mut tiles = twelve_empty();
    tiles[7] = 8;
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("tiles".into(), Sheet::new("tiles/ground.png", [8, 1]));
    with_component(&mut world, Component::TileMap(map_of(tiles))).unwrap();
    let e = world.validate().err().unwrap().to_string();
    assert!(
        e.contains("tilemap.tiles[7] is 8; sheet \"tiles\" holds 8 frames (0 to 7)"),
        "{e}"
    );
    // A tile below the frame count is taken, and an empty cell everywhere.
    let mut tiles = twelve_empty();
    tiles[7] = 7;
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("tiles".into(), Sheet::new("tiles/ground.png", [8, 1]));
    with_component(&mut world, Component::TileMap(map_of(tiles))).unwrap();
    assert!(world.validate().is_ok());
}

#[test]
fn a_world_holds_at_most_so_many_tile_maps() {
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("tiles".into(), Sheet::new("tiles/ground.png", [8, 1]));
    let mut before = world.clone();
    for i in 0..TILEMAPS_MAX {
        world
            .add_entity(EntityDraft {
                name: format!("Ground{i}"),
                components: vec![Component::TileMap(TileMap::empty(
                    "tiles",
                    TilePlane::Ground,
                    [1, 1],
                    [1.0, 1.0],
                ))],
                ..EntityDraft::default()
            })
            .unwrap_or_else(|e| panic!("tile map {i}: {e}"));
        assert!(world.validate_change(&before).is_ok());
        before = world.clone();
    }
    // One more is refused by the whole world's check, naming the entity that tipped it.
    let id = world
        .add_entity(EntityDraft {
            name: "One too many".into(),
            components: vec![Component::TileMap(TileMap::empty(
                "tiles",
                TilePlane::Ground,
                [1, 1],
                [1.0, 1.0],
            ))],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let e = world
        .validate_change(&before)
        .err()
        .unwrap_or_else(|| panic!("one tile map too many was accepted"))
        .to_string();
    assert!(
        e.contains(&format!(
            "tilemap is one more than the world may hold ({} with it); a world holds at most {} \
             tile maps",
            TILEMAPS_MAX + 1,
            TILEMAPS_MAX
        )),
        "{e}"
    );
    // Without it, as it was.
    world.remove_entity(id);
    assert!(world.validate_change(&before).is_ok());
}

#[test]
fn a_removed_sheet_names_what_still_shows_it() {
    let world = world_with_sprite();
    assert_eq!(world.sheet_users("town"), vec![crate::EntityId(1)]);
}

#[test]
fn a_cell_is_found_under_a_world_point() {
    let map = TileMap::new(
        "tiles",
        TilePlane::Ground,
        [4, 3],
        [0.5, 0.5],
        (0..12).collect(),
    );
    // In the entity's own frame, unscaled: 4 columns of 0.5 m to +x, 3 rows to +z.
    assert_eq!(map.cell_at([0.1, 0.0, 0.1], 0.1), Some([0, 0]));
    assert_eq!(map.cell_at([1.25, 0.0, 1.25], 0.1), Some([2, 2]));
    assert_eq!(map.cell_at([1.9, 0.0, 1.4], 0.1), Some([3, 2]));
    // Beside the grid, or off its plane.
    assert_eq!(map.cell_at([-0.01, 0.0, 0.5], 0.1), None);
    assert_eq!(map.cell_at([2.0, 0.0, 0.5], 0.1), None);
    assert_eq!(map.cell_at([0.5, 0.0, 1.5], 0.1), None);
    assert_eq!(map.cell_at([0.5, 0.5, 0.5], 0.1), None);
    assert_eq!(map.cell_at([0.5, 0.5, 0.5], 1.0), Some([1, 1]));
    // Not a number.
    assert_eq!(map.cell_at([f64::NAN, 0.0, 0.5], 0.1), None);
    assert_eq!(map.cell_at([0.5, f64::INFINITY, 0.5], 0.1), None);
    // The centre of a cell, and back.
    assert_eq!(map.cell_centre([2, 1]), Some([1.25, 0.0, 0.75]));
    assert_eq!(map.cell_centre([4, 0]), None);
    assert_eq!(map.tile_at([2, 1]), Some(6));
    assert_eq!(map.tile_at([4, 0]), None);
    assert_eq!(map.filled(), 12);

    // A wall: columns to +x, rows down (-y), facing +z.
    let wall = TileMap::new(
        "tiles",
        TilePlane::Wall,
        [4, 3],
        [0.5, 0.5],
        (0..12).collect(),
    );
    assert_eq!(wall.cell_at([0.1, -0.1, 0.0], 0.1), Some([0, 0]));
    assert_eq!(wall.cell_at([1.25, -1.25, 0.0], 0.1), Some([2, 2]));
    assert_eq!(wall.cell_at([1.25, 0.5, 0.0], 0.1), None);
    assert_eq!(wall.cell_centre([0, 0]), Some([0.25, -0.25, 0.0]));

    // On an entity at (10, 1, 20), turned 90 degrees and pitched 30, scaled 2 on every axis:
    // a point of its own frame, in unscaled metres, is where its pose puts it in the world,
    // and the cell under that world point is the one under its own point.
    let mut world = World::new("w", 1);
    world
        .sheets
        .insert("tiles".into(), Sheet::new("tiles/ground.png", [8, 1]));
    let id = world
        .add_entity(EntityDraft {
            name: "Ground".into(),
            position: [10.0, 1.0, 20.0],
            rotation_y_deg: 90.0,
            pitch_deg: 30.0,
            scale: Scale::uniform(2.0),
            components: vec![Component::TileMap(map.clone())],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let entity = world.entity(id).unwrap();
    let world_point = |own: [f64; 3]| -> [f64; 3] {
        let q = entity.orientation().quaternion();
        let v = q * gamecraft_math::DVec3::new(own[0] * 2.0, own[1] * 2.0, own[2] * 2.0);
        [10.0 + v.x, 1.0 + v.y, 20.0 + v.z]
    };
    assert_eq!(
        map.cell_at_world(entity, world_point([0.25, 0.0, 0.25]), 0.1),
        Some([0, 0])
    );
    assert_eq!(
        map.cell_at_world(entity, world_point([1.75, 0.0, 1.25]), 0.1),
        Some([3, 2])
    );
    assert_eq!(
        map.cell_at_world(entity, world_point([2.5, 0.0, 0.5]), 0.1),
        None
    );
    assert_eq!(map.cell_at_world(entity, [f64::NAN; 3], 0.1), None);
}

#[test]
fn a_stretched_entity_stretches_its_cells() {
    let mut other = world_with_map((0..12).collect());
    let id = other
        .add_entity(EntityDraft {
            name: "Wide".into(),
            scale: Scale::per_axis(2.0, 1.0, 1.0),
            components: vec![Component::TileMap(TileMap::new(
                "tiles",
                TilePlane::Ground,
                [4, 3],
                [0.5, 0.5],
                (0..12).collect(),
            ))],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{e}"));
    let wide = other.entity(id).unwrap();
    let map = wide.tile_map().unwrap();
    assert_eq!(map.cell_at_world(wide, [0.9, 0.0, 0.9], 0.1), Some([0, 1]));
    assert_eq!(map.cell_at_world(wide, [1.1, 0.0, 0.9], 0.1), Some([1, 1]));
    assert_eq!(map.cell_at_world(wide, [1.1, 0.0, 1.4], 0.1), Some([1, 2]));
    assert_eq!(map.cell_at_world(wide, [4.1, 0.0, 0.5], 0.1), None);
    assert_eq!(map.cell_at_world(wide, [1.1, 0.0, 1.6], 0.1), None);
}

#[test]
fn a_sprite_on_an_entity_is_one_component_with_the_others() {
    let world = world_with_sprite();
    let e = world.entities().find(|e| e.name == "Billboard").unwrap();
    assert_eq!(e.components.len(), 1);
    assert_eq!(e.components[0].kind(), "sprite");
    assert!(crate::Component::KINDS.contains(&"sprite"));
    assert!(crate::Component::KINDS.contains(&"tilemap"));
    let mut e = e.clone();
    e.sprite_mut().unwrap().frame = 5;
    assert_eq!(e.sprite().unwrap().frame, 5);
    assert!(e.tile_map().is_none());
    assert!(e.tile_map_mut().is_none());
}

#[test]
fn an_empty_map_is_empty_until_a_cell_is_set() {
    let map = TileMap::empty("tiles", TilePlane::Ground, [4, 3], [0.5, 0.5]);
    assert_eq!(map.tiles.len(), 12);
    assert_eq!(map.filled(), 0);
    assert!(map.tiles.iter().all(|&t| t == EMPTY_TILE));
}

#[test]
fn only_a_sheet_with_fewer_frames_makes_every_entity_be_checked() {
    // What a change makes the world check (AGENTS.md rule 18): a sheet that came, or was cut
    // into as many frames or more, checks no entity; one with fewer frames checks them all,
    // for a frame or a tile that fell past the last.
    let mut world = world_with_sprite();
    assert!(world.validate().is_ok());
    let entities = world.entities().count();
    let mut before = world.clone();
    world
        .sheets
        .insert("crown".into(), Sheet::new("sprites/crown.png", [1, 1]));
    assert_eq!(world.validate_change(&before).unwrap(), 0);
    before = world.clone();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [8, 2]));
    assert_eq!(world.validate_change(&before).unwrap(), 0);
    before = world.clone();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 4]));
    assert_eq!(world.validate_change(&before).unwrap(), 0);
    // An image that changed: still nothing to check again.
    before = world.clone();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/other.png", [4, 4]));
    assert_eq!(world.validate_change(&before).unwrap(), 0);
    // Cut into two frames: the sprite's frame 2 is past the last.
    before = world.clone();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [2, 1]));
    let e = world.validate_change(&before).err().unwrap().to_string();
    assert!(
        e.contains("sprite.frame is 2; sheet \"town\" holds 2 frames"),
        "{e}"
    );
    // Gone: the same.
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
    before = world.clone();
    world.sheets.remove("town");
    let e = world.validate_change(&before).err().unwrap().to_string();
    assert!(
        e.contains("sprite.sheet is \"town\"; no sheet has that name"),
        "{e}"
    );
    assert!(entities >= 1);
}

#[test]
fn the_component_types_are_sprite_and_tilemap_in_a_file_and_a_command() {
    // The type tag is what entity.add, entity.set_component and entity.remove_component name,
    // and what a file holds: `tilemap`, as the commands are, not the variant's snake case.
    let value =
        serde_json::to_value(Component::Sprite(Sprite::new("town", 0, [1.0, 1.0]))).unwrap();
    assert_eq!(value["type"], json!("sprite"));
    assert_eq!(
        value,
        json!({"type": "sprite", "sheet": "town", "size_m": [1.0, 1.0]})
    );
    let value = serde_json::to_value(Component::TileMap(map_of(vec![0, -1]))).unwrap();
    assert_eq!(value["type"], json!("tilemap"));
    assert_eq!(value["sheet"], json!("tiles"));
    // And read back by those names, never by the variant's snake case.
    let sprite: Component =
        serde_json::from_str(r#"{"type": "sprite", "sheet": "town", "size_m": [1.0, 1.0]}"#)
            .unwrap();
    assert_eq!(sprite.kind(), "sprite");
    let map: Component = serde_json::from_str(
        r#"{"type": "tilemap", "sheet": "tiles", "cells": [2, 1], "cell_m": [0.5, 0.5], "tiles": [3, -1]}"#,
    )
    .unwrap();
    assert_eq!(map.kind(), "tilemap");
    assert!(matches!(map, Component::TileMap(m) if m.tiles == vec![3, -1]));
    assert!(
        serde_json::from_str::<Component>(r#"{"type": "tile_map", "sheet": "tiles"}"#).is_err()
    );
    assert_eq!(Component::TileMap(map_of(twelve_empty())).kind(), "tilemap");
}

#[test]
fn a_hidden_sprite_or_map_says_so_and_a_shown_one_does_not() {
    for component in [
        Component::Sprite(Sprite::new("town", 2, [2.0, 1.0])),
        Component::TileMap(map_of(twelve_empty())),
    ] {
        let shown = serde_json::to_string(&component).unwrap();
        assert!(!shown.contains("visible"), "{shown}");
        // The default written out reads the same.
        let read: Component = serde_json::from_str(&shown).unwrap();
        assert_eq!(read, component);
    }
    let mut hidden = Sprite::new("town", 2, [2.0, 1.0]);
    hidden.visible = false;
    let json = serde_json::to_string(&Component::Sprite(hidden.clone())).unwrap();
    assert!(json.ends_with(r#","visible":false}"#), "{json}");
    assert_eq!(
        serde_json::from_str::<Component>(&json).unwrap(),
        Component::Sprite(hidden)
    );
    let mut map = map_of(twelve_empty());
    map.visible = false;
    let json = serde_json::to_string(&Component::TileMap(map.clone())).unwrap();
    assert!(json.ends_with(r#","visible":false}"#), "{json}");
    assert_eq!(
        serde_json::from_str::<Component>(&json).unwrap(),
        Component::TileMap(map)
    );
}
