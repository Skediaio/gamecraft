//! Helpers shared by the integration tests.
#![allow(dead_code)]

use gamecraft_engine::{CommandError, Session, example_world};
use gamecraft_world::World;
use serde_json::Value;

pub mod mounts;
pub mod save_site;
pub mod vehicle_hud;

/// A fresh session of the example world.
pub fn example() -> Session {
    Session::new(example_world())
}

/// A fresh session of the example world, playing.
pub fn playing() -> Session {
    let mut s = example();
    s.run("sim.start", &Value::Null).unwrap();
    s
}

/// A fresh session of the example world with a mounted model (`mounts`).
pub fn example_with_mounts() -> Session {
    mounts::session()
}

/// A fresh session of the example world with a mounted model (`mounts`), playing.
pub fn playing_with_mounts() -> Session {
    mounts::playing()
}

/// A session of the example world with a container and an item in it, for the inventory
/// commands' examples (the example world itself has none, which would change its hash): the
/// prefab `mag_a_30` (an item, tags `magazine` and `mag.a`, 30 rounds of `ball`), an entity
/// named `Locker` with the slots `shelf` (anything) and `box` (two items tagged `mag.a` at
/// most), and an item named `Spare Magazine` from the prefab on the shelf. The ammunition
/// catalog is not handed over. Not yet playing unless `playing`.
pub fn with_inventory(playing: bool) -> Session {
    use gamecraft_world::{EntityDraft, Prefab, Spawn};
    let mut world = example_world();
    let prefab: Prefab = serde_json::from_value(serde_json::json!({
        "id": "mag_a_30", "name": "Magazine A, 30 rounds",
        "components": [
            {"type": "item", "mass_kg": 0.117, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball", "n": 30}]}
        ]
    }))
    .unwrap();
    world.put_prefab(prefab).unwrap();
    let locker = world
        .add_entity(EntityDraft {
            name: "Locker".into(),
            position: [4.0, 0.0, 4.0],
            components: vec![
                serde_json::from_value(serde_json::json!({
                    "type": "container",
                    "slots": [
                        {"name": "shelf"},
                        {"name": "box", "accepts": {"all": ["mag.a"]}, "max_count": 2}
                    ]
                }))
                .unwrap(),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let spare = world
        .spawn_prefab(
            "mag_a_30",
            Spawn {
                name: Some("Spare Magazine".into()),
                ..Spawn::default()
            },
        )
        .unwrap()
        .id;
    world.stow(spare, locker, "shelf").unwrap();
    // The example world's Scout carries a pouch with a magazine in it, and a loose magazine
    // lies on the ground within its reach (the transfer commands' examples).
    let scout = gamecraft_world::EntityId(3);
    let feet = world.entity(scout).unwrap().position[1];
    world.entity_mut(scout).unwrap().set_component(
        serde_json::from_value(serde_json::json!({
            "type": "container",
            "slots": [{"name": "pouch", "accepts": {"all": ["mag.a"]}, "max_count": 2,
                       "access_s": 0.25}]
        }))
        .unwrap(),
    );
    let carried = world
        .spawn_prefab(
            "mag_a_30",
            Spawn {
                name: Some("Carried Magazine".into()),
                ..Spawn::default()
            },
        )
        .unwrap()
        .id;
    world.refresh_placement_of(scout);
    world.stow(carried, scout, "pouch").unwrap();
    world
        .spawn_prefab(
            "mag_a_30",
            Spawn {
                name: Some("Loose Magazine".into()),
                position: [0.5, feet, 0.0],
                ..Spawn::default()
            },
        )
        .unwrap();
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &Value::Null).unwrap();
    }
    s
}

/// A session of the example world with the sheet `town` (4 x 2 frames of `sprites/town.png`)
/// and an entity `Ground` at the origin carrying a 16 x 16 map of 1 m cells of it, its first
/// row showing tile 3 and every other cell empty, for the sheet and tile map commands'
/// examples (the example world itself has neither, which would change its hash).
pub fn with_tilemap(playing: bool) -> Session {
    with_sheets(playing, true)
}

/// As `with_tilemap`, with or without the entity `Ground`: `sheet.remove`'s example takes
/// the sheet off, which is refused while a tile map shows it.
pub fn with_sheets(playing: bool, ground: bool) -> Session {
    use gamecraft_world::{Component, EntityDraft, Sheet, TileMap, TilePlane};
    let mut world = example_world();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
    if ground {
        let tiles: Vec<i32> = (0..256).map(|i| if i < 16 { 3 } else { -1 }).collect();
        world
            .add_entity(EntityDraft {
                name: "Ground".into(),
                position: [0.0, 0.0, 0.0],
                components: vec![Component::TileMap(TileMap::new(
                    "town",
                    TilePlane::Ground,
                    [16, 16],
                    [1.0, 1.0],
                    tiles,
                ))],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &Value::Null).unwrap();
    }
    s
}

/// The example world with a column of loose sand standing as poured (5 m on the sample round
/// (8, -10): no command leaves one, a take and a put settle) and a soil `ballast` of its own
/// (other numbers than `soil.define`'s example gives it), for the soil commands' examples
/// (`soil.settle`'s settles the column, `soil.forget`'s forgets the soil, `soil.define`'s
/// changes it). The example world itself has neither, which would change its hash.
pub fn with_soil(playing: bool) -> Session {
    use gamecraft_world::{SoilEntry, SoilLayer, SoilSample};
    let mut world = example_world();
    world.soils.insert(
        "ballast".into(),
        SoilEntry {
            density_kg_m3: Some(1750.0),
            repose_deg: Some(29.0),
            cut_resistance_mpa: Some(5.0),
            layer: None,
            soft: Default::default(),
            packed_volume_share: None,
        },
    );
    let ground = world.build_ground().unwrap().unwrap();
    let field = &ground.field;
    let [mx, mz] = field.min();
    let cell = field.cell_m();
    let col = ((8.0 - mx) / cell).round() as u32;
    let row = ((-10.0 - mz) / cell).round() as u32;
    let mut layer = SoilLayer::new();
    layer.put(SoilSample::new([col, row], 0.0, 5.0, Some("sand")));
    world.soil = Some(layer);
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &Value::Null).unwrap();
    }
    s
}

/// Everything a failed command must leave unchanged.
#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub document: World,
    pub current: World,
    pub revision: u64,
    pub view_revision: u64,
    pub can_undo: bool,
    pub can_redo: bool,
    pub undo_depth: usize,
    pub playing: bool,
    pub tick: Option<u64>,
}

/// How many steps `undo` can take back, counted on a clone.
pub fn undo_depth(s: &Session) -> usize {
    let mut c = s.clone();
    let mut n = 0;
    while c.undo().is_ok() {
        n += 1;
    }
    n
}

pub fn snapshot(s: &Session) -> Snapshot {
    Snapshot {
        document: s.document().clone(),
        current: s.current_world().clone(),
        revision: s.revision(),
        view_revision: s.view_revision(),
        can_undo: s.can_undo(),
        can_redo: s.can_redo(),
        undo_depth: undo_depth(s),
        playing: s.is_playing(),
        tick: s.live().map(|l| l.tick()),
    }
}

/// Runs a command that must fail; checks the message starts with the command id and contains
/// every one of `needles`, and that the session is exactly as before.
pub fn refuse(s: &mut Session, command: &str, params: Value, needles: &[&str]) -> CommandError {
    let before = snapshot(s);
    let e = s
        .run(command, &params)
        .expect_err(&format!("{command} {params} should fail"));
    let msg = e.to_string();
    assert!(
        msg.starts_with(&format!("{command}: ")),
        "`{msg}` does not start with `{command}: `"
    );
    for n in needles {
        assert!(msg.contains(n), "`{msg}` does not contain `{n}`");
    }
    assert_eq!(
        snapshot(s),
        before,
        "{command} {params} changed the session"
    );
    e
}
