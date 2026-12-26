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
            falls: None,
            dust: None,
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

/// The triangles of a loading dock whose ramp is `deg` steep, and how far the ramp runs
/// along z: the ramp, 2 m wide, rises from the ground at z = 0 to a deck [`DOCK_RISE_M`] up;
/// the deck is 6 m by 4 m, and a wall stands round it from the ground to its top, open only
/// where the ramp lands, so the ramp is the only way up (`design/navigation.md`, *What is an
/// obstacle*; the navigation crate's tests draw it the same way).
pub fn dock_triangles(deg: f64) -> (Vec<[[f64; 3]; 3]>, f64) {
    dock_triangles_rise(deg, DOCK_RISE_M)
}

/// How high the deck of [`dock_triangles`] is, metres.
pub const DOCK_RISE_M: f64 = 2.0;

/// [`dock_triangles`] with its deck `rise` metres up.
pub fn dock_triangles_rise(deg: f64, rise: f64) -> (Vec<[[f64; 3]; 3]>, f64) {
    use gamecraft_math::{Portable, deg_to_rad};
    let quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| vec![[a, b, c], [a, c, d]];
    let run = rise / deg_to_rad(deg).ptan();
    let (back, half, open) = (run + 4.0, 3.0, 1.0);
    let mut out = quad(
        [-open, 0.0, 0.0],
        [open, 0.0, 0.0],
        [open, rise, run],
        [-open, rise, run],
    );
    out.extend(quad(
        [-half, rise, run],
        [half, rise, run],
        [half, rise, back],
        [-half, rise, back],
    ));
    for wall in [
        // The south side, on both sides of the ramp's width.
        quad(
            [-half, 0.0, run],
            [-open, 0.0, run],
            [-open, rise, run],
            [-half, rise, run],
        ),
        quad(
            [open, 0.0, run],
            [half, 0.0, run],
            [half, rise, run],
            [open, rise, run],
        ),
        // The north, west and east sides.
        quad(
            [-half, 0.0, back],
            [half, 0.0, back],
            [half, rise, back],
            [-half, rise, back],
        ),
        quad(
            [-half, 0.0, run],
            [-half, 0.0, back],
            [-half, rise, back],
            [-half, rise, run],
        ),
        quad(
            [half, 0.0, run],
            [half, 0.0, back],
            [half, rise, back],
            [half, rise, run],
        ),
    ] {
        out.extend(wall);
    }
    (out, run)
}

/// Puts the dock of [`dock_triangles`] `deg` into `s` as a solid model with the `trimesh`
/// collider at `at`, its bounds and the triangles of its mesh handed over as a host does.
/// How far the ramp runs along z.
pub fn add_dock(s: &mut Session, deg: f64, at: [f64; 3]) -> f64 {
    add_dock_rise(s, deg, DOCK_RISE_M, at)
}

/// [`add_dock`] with its deck `rise` metres up: one a character fits under when `rise` is
/// more than its height (the ground below is walked on, so a point given as `x, z` over the
/// deck is the ground there), and one nobody fits under otherwise (the point is the deck).
pub fn add_dock_rise(s: &mut Session, deg: f64, rise: f64, at: [f64; 3]) -> f64 {
    use gamecraft_world::{ModelBounds, ModelMesh, ModelMeshes, TriMesh};
    use std::collections::BTreeMap;
    const ASSET: &str = "models/dock.glb";
    let (triangles, run) = dock_triangles_rise(deg, rise);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for c in triangles.iter().flatten() {
        for k in 0..3 {
            lo[k] = lo[k].min(c[k]);
            hi[k] = hi[k].max(c[k]);
        }
    }
    s.set_model_bounds(BTreeMap::from([(
        ASSET.to_string(),
        ModelBounds { min: lo, max: hi },
    )]));
    s.set_model_meshes(BTreeMap::from([(
        ASSET.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "dock_collider".into(),
                material: None,
                mesh: TriMesh::new(
                    triangles.iter().flatten().copied().collect(),
                    (0..triangles.len() * 3).map(|i| i as u32).collect(),
                ),
            }],
            notes: Vec::new(),
        },
    )]));
    s.run(
        "entity.add",
        &serde_json::json!({
            "name": "Dock",
            "position": at,
            "components": [{"type": "model", "asset": ASSET, "solid": true, "collider": "trimesh"}],
        }),
    )
    .unwrap();
    run
}

/// The entities the running simulation keeps as armed ([`gamecraft_sim::Sim::armed`]) are
/// those a walk over its world finds now, in the same order, and the nodes out of the models
/// asked of that list are the ones a walk gives ([`gamecraft_sim::Sim::out_nodes_by_a_walk`]).
/// `what` names what just happened to the world. How many are armed.
pub fn armed_as_a_walk(s: &Session, what: &str) -> usize {
    let sim = s.live().expect("a running simulation");
    let walked: Vec<gamecraft_world::EntityId> = sim
        .world()
        .entities()
        .filter(|e| {
            e.model().is_some()
                && (e.launcher().is_some() || e.weapons().is_some() || e.character().is_some())
        })
        .map(|e| e.id)
        .collect();
    assert_eq!(sim.armed(), walked.as_slice(), "the armed after {what}");
    assert_eq!(
        sim.out_nodes(),
        sim.out_nodes_by_a_walk(),
        "the nodes out after {what}"
    );
    walked.len()
}
