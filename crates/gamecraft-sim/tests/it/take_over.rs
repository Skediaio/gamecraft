//! A take-over for the entities a change touched ([`Sim::replace_world`]) is the whole
//! take-over ([`Sim::replace_world_whole`]) to the bit: the same state, the same index and
//! the same lists, wherever the change can be listed, and it costs the entities it touched.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, walk};
use gamecraft_sim::{Face, Input, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Interactable,
    Launcher, Model, ModelBounds, ModelCollider, Prefab, PrefabChild, Shape, ShapeKind, Spawn,
    Water, World, Zone,
};
use std::collections::BTreeMap;

/// A world with everything the simulation keeps: two characters (one with health, one with a
/// launcher and a behaviour), a wall, a zone, a switch, an instance with a child and a pond.
fn world() -> World {
    let mut world = flat_world(0.0);
    world
        .put_prefab(Prefab {
            id: "crate".into(),
            name: "Crate".into(),
            components: Vec::new(),
            children: vec![PrefabChild {
                name: "lid".into(),
                offset: [0.0, 1.0, 0.0],
                rotation_y_deg: 0.0,
                prefab: None,
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [1.0, 0.1, 1.0],
                    color: [0.5; 3],
                    solid: true,
                    ..Shape::default()
                })],
            }],
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "a".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "b".into(),
            position: [5.0, 0.0, 5.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(Launcher::default()),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Patrol,
                    route: vec![[5.0, 5.0], [-5.0, 5.0]],
                    ..Behaviour::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 1.0],
        [0.0, 0.0, -6.0],
        0.0,
        true,
    );
    world
        .add_entity(EntityDraft {
            name: "zone".into(),
            position: [10.0, 0.0, 0.0],
            components: vec![Component::Zone(Zone {
                radius_m: 3.0,
                ..Zone::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "switch".into(),
            position: [0.0, 0.0, 0.5],
            components: vec![Component::Interactable(Interactable::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .spawn_prefab(
            "crate",
            Spawn {
                position: [20.0, 0.0, 20.0],
                ..Spawn::default()
            },
        )
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "pond".into(),
            position: [30.0, 0.0, 30.0],
            components: vec![Component::Water(Water {
                level_m: 0.3,
                outline: vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                flow: [0.0; 2],
                visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
                river: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    world
}

const A: EntityId = EntityId(1);
const B: EntityId = EntityId(2);
const WALL: EntityId = EntityId(3);
const ZONE: EntityId = EntityId(4);
const SWITCH: EntityId = EntityId(5);
const CRATE: EntityId = EntityId(6);
const LID: EntityId = EntityId(7);
const POND: EntityId = EntityId(8);

/// Two simulations of the same world with the same inputs, stepped the same.
fn pair(world: &World, ticks: u32) -> (Sim, Sim) {
    let mut listed = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world.clone()).unwrap();
    for sim in [&mut listed, &mut whole] {
        sim.set_input(A, walk(0.0)).unwrap();
        sim.step(ticks);
    }
    (listed, whole)
}

/// Everything two simulations must agree on after the same take-over.
fn agree(listed: &Sim, whole: &Sim, what: impl std::fmt::Display) {
    assert_eq!(listed.tick(), whole.tick(), "{what}: the tick");
    assert_eq!(
        listed.state_hash(),
        whole.state_hash(),
        "{what}: the state hash"
    );
    assert_eq!(listed.world(), whole.world(), "{what}: the world");
    assert_eq!(
        listed.index().holds(),
        whole.index().holds(),
        "{what}: the index"
    );
    // The characters are the simulation's bodies, in id order.
    let characters = |sim: &Sim| sim.bodies().map(|(id, _)| id).collect::<Vec<_>>();
    assert_eq!(
        characters(listed),
        characters(whole),
        "{what}: the characters"
    );
    // The things a looker sees besides the characters, in id order.
    let things = |sim: &Sim| sim.things().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(things(listed), things(whole), "{what}: the things");
    // And the cells they are found by.
    assert_eq!(
        listed.things_by_cell(),
        whole.things_by_cell(),
        "{what}: the things by cell"
    );
    for id in characters(listed) {
        assert_eq!(listed.body(id), whole.body(id), "{what}: the body of {id}");
        assert_eq!(
            listed.input(id),
            whole.input(id),
            "{what}: the input of {id}"
        );
        assert_eq!(
            listed.water_depth(id),
            whole.water_depth(id),
            "{what}: the water at {id}"
        );
    }
    assert_eq!(listed.has_water(), whole.has_water(), "{what}: the water");
    let magazines = |sim: &Sim| {
        let mut all: Vec<(EntityId, String)> = Vec::new();
        for id in sim.world().entities().map(|e| e.id) {
            if let Some(m) = sim.magazine(id) {
                all.push((id, format!("{m:?}")));
            }
        }
        all
    };
    assert_eq!(magazines(listed), magazines(whole), "{what}: the magazines");
    let brains = |sim: &Sim| {
        sim.brains()
            .map(|(id, b)| (id, format!("{b:?}")))
            .collect::<Vec<_>>()
    };
    assert_eq!(brains(listed), brains(whole), "{what}: the brains");
    assert_eq!(
        listed.inside().collect::<Vec<_>>(),
        whole.inside().collect::<Vec<_>>(),
        "{what}: the zone memberships"
    );
    assert_eq!(
        listed.projectiles(),
        whole.projectiles(),
        "{what}: the projectiles"
    );
}

/// Both take `next` over (the one as the change it is, the other whole), must agree, and
/// must still agree after the same ticks: the solids, the water and the lists are used then.
fn both(
    listed: &mut Sim,
    whole: &mut Sim,
    change: impl FnOnce(&mut gamecraft_world::World),
    what: &str,
) {
    let mut next = listed.world().clone();
    change(&mut next);
    listed
        .replace_world(next.clone())
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    whole
        .replace_world_whole(next)
        .unwrap_or_else(|e| panic!("{what}, whole: {e}"));
    agree(listed, whole, what);
    listed
        .world()
        .validate()
        .unwrap_or_else(|e| panic!("{what}: the running world is not valid: {e}"));
    listed.step(7);
    whole.step(7);
    agree(listed, whole, format!("{what}, after ticks"));
}

#[test]
fn the_take_over_of_a_change_is_the_whole_take_over() {
    let (mut listed, mut whole) = pair(&world(), 40);
    agree(&listed, &whole, "the start");

    // A wall moved, and one more: solids.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(WALL).unwrap().position = [1.0, 0.0, -4.0];
        },
        "a wall moved",
    );
    both(
        &mut listed,
        &mut whole,
        |w| {
            add_shape(
                w,
                ShapeKind::Cylinder,
                [2.0, 2.0, 2.0],
                [0.5, 0.0, -2.0],
                0.0,
                true,
            );
        },
        "a solid added",
    );
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(LID).unwrap().position[1] += 0.5;
        },
        "a child of the instance edited",
    );
    // A character more, with an input of its own; one gone with its launcher and behaviour.
    let mut c = EntityId(0);
    both(
        &mut listed,
        &mut whole,
        |w| {
            c = add_character(w, [-5.0, 0.0, 0.0]);
        },
        "a character added",
    );
    for sim in [&mut listed, &mut whole] {
        sim.set_input(
            c,
            Input {
                jump: true,
                ..walk(90.0)
            },
        )
        .unwrap();
    }
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.remove_entity(B).unwrap();
        },
        "a character removed",
    );
    // A zone over a, entered on the next tick, then gone with its membership; the switch
    // taken away.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(ZONE).unwrap().position = [0.0, 0.0, 0.0];
        },
        "a zone moved",
    );
    assert!(listed.inside().count() > 0);
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.remove_entity(ZONE).unwrap();
        },
        "a zone removed",
    );
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.remove_entity(SWITCH).unwrap();
        },
        "a switch removed",
    );
    // Health used: what the hash reads of it.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(A).unwrap().health_mut().unwrap().current = 50.0;
        },
        "health set",
    );
    // Water away, and the sea everywhere.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.remove_entity(POND).unwrap();
        },
        "the pond removed",
    );
    let mut sea = EntityId(0);
    both(
        &mut listed,
        &mut whole,
        |w| {
            sea = w
                .add_entity(EntityDraft {
                    name: "sea".into(),
                    components: vec![Component::Water(Water {
                        level_m: 0.2,
                        outline: Vec::new(),
                        flow: [0.0; 2],
                        visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
                        river: None,
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        },
        "the sea added",
    );
    // Another instance, the first gone with its child; an entity of its own under one.
    let mut other = EntityId(0);
    both(
        &mut listed,
        &mut whole,
        |w| {
            other = w
                .spawn_prefab(
                    "crate",
                    Spawn {
                        position: [-20.0, 0.0, -20.0],
                        ..Spawn::default()
                    },
                )
                .unwrap()
                .id;
        },
        "an instance spawned",
    );
    both(
        &mut listed,
        &mut whole,
        |w| {
            let own = add_shape(w, ShapeKind::Box, [1.0; 3], [-20.0, 2.0, -20.0], 0.0, false);
            w.entity_mut(own).unwrap().parent = Some(other);
        },
        "an entity under an instance",
    );
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.remove_entity(CRATE).unwrap();
        },
        "an instance removed",
    );
    // What is not an entity.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.name = "renamed".into();
            w.environment.time_of_day_h = 3.0;
        },
        "the world renamed",
    );

    // A character that carries water, under way: the ticks move it, and at the next take-over
    // the water is where the character is, as after a whole take-over (what the ticks changed
    // since the take-over before is brought along, command or not). The sea away first, or
    // the ferry wades that wherever it is.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.remove_entity(sea).unwrap();
        },
        "the sea removed",
    );
    let mut ferry = EntityId(0);
    both(
        &mut listed,
        &mut whole,
        |w| {
            ferry = w
                .add_entity(EntityDraft {
                    name: "ferry".into(),
                    position: [-40.0, 0.0, 0.0],
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Water(Water {
                            level_m: 0.2,
                            outline: vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
                            flow: [0.0; 2],
                            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
                            river: None,
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        },
        "a character carrying water",
    );
    for sim in [&mut listed, &mut whole] {
        sim.set_input(ferry, walk(90.0)).unwrap();
    }
    listed.step(300);
    whole.step(300);
    agree(&listed, &whole, "the ferry under way");
    // Water is where the last take-over put its entity: it follows a moving one at the next.
    assert!(
        listed.water_depth(ferry).is_none(),
        "still at the place of the take-over before"
    );
    assert!(whole.water_depth(ferry).is_none());
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(WALL).unwrap().position[0] += 1.0;
        },
        "a wall moved while the ferry under way",
    );
    assert!(
        listed.water_depth(ferry).is_some(),
        "the water followed the character: {:?}",
        listed.water_depth(ferry)
    );
}

#[test]
fn what_cannot_be_listed_is_taken_over_whole_the_same() {
    let (mut listed, mut whole) = pair(&world(), 20);
    // A model with bounds and parts: every footprint changes with them.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.add_entity(EntityDraft {
                name: "model".into(),
                position: [0.0, 0.0, 8.0],
                components: vec![Component::Model(Model {
                    asset: "models/crate.glb".into(),
                    collider: ModelCollider::Mesh,
                    draw_distance_m: Some(50.0),
                    ..Model::of("models/crate.glb")
                })],
                ..EntityDraft::default()
            })
            .unwrap();
            w.set_model_bounds(BTreeMap::from([(
                "models/crate.glb".to_string(),
                ModelBounds {
                    min: [-0.5, 0.0, -0.5],
                    max: [0.5, 1.0, 0.5],
                },
            )]));
        },
        "a model with bounds",
    );
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.set_model_parts(
                BTreeMap::from([(
                    "models/crate.glb".to_string(),
                    vec![gamecraft_world::ModelBox {
                        center: [0.0, 0.5, 0.0],
                        half: [0.5, 0.5, 0.5],
                        yaw_deg: 0.0,
                        pitch_deg: 0.0,
                        roll_deg: 0.0,
                    }],
                )]),
                BTreeMap::new(),
            );
        },
        "the parts of the model",
    );
    // The terrain: the ground of everything.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.terrain = Some(gamecraft_world::Terrain {
                source: gamecraft_world::TerrainSource::Flat { height_m: 1.0 },
                ..w.terrain.take().unwrap()
            });
        },
        "the terrain",
    );
    // A prefab changed: its instances follow.
    both(
        &mut listed,
        &mut whole,
        |w| {
            let mut prefab = w.prefab("crate").unwrap().clone();
            prefab.children[0].offset = [0.0, 2.0, 0.0];
            w.put_prefab(prefab).unwrap();
        },
        "a prefab changed",
    );
    // An entity under another one.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(LID).unwrap().parent = Some(WALL);
        },
        "an entity reparented",
    );
}

/// The work oracle (AGENTS.md rule 18): a change to one entity of a large world is taken
/// over for that entity and the characters the ticks moved, however many entities there are.
/// (A character the ticks moved is another copy when its entity is shared with a copy of the
/// world, as a session's is: it counts. Here nothing shares them, so only the box does.)
#[test]
fn a_change_costs_its_entities_not_the_world() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 100.0]);
    let b = add_character(&mut world, [0.0, 0.0, 120.0]);
    let mut last = EntityId(0);
    for i in 0..4_000u64 {
        let x = -100.0 + (i % 80) as f64 * 2.5;
        let z = -100.0 + (i / 80) as f64 * 2.5;
        last = add_shape(
            &mut world,
            ShapeKind::Box,
            [2.0, 2.0, 2.0],
            [x, 0.0, z],
            0.0,
            true,
        );
    }
    assert_eq!(world.entity_count(), 4_002);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.takeover_reads(), 4_002);
    assert_eq!(sim.takeover_pieces(), 4_002);
    sim.set_input(a, walk(0.0)).unwrap();
    sim.set_input(b, walk(0.0)).unwrap();
    sim.step(3);
    // One box moved: it, and the two characters the ticks moved before.
    let mut next = sim.world().clone();
    next.entity_mut(last).unwrap().position[1] = 1.0;
    sim.replace_world(next).unwrap();
    assert!(
        sim.takeover_reads() <= 3,
        "entities looked at: {}",
        sim.takeover_reads()
    );
    assert!(
        sim.takeover_pieces() <= 3,
        "pieces of the text written: {}",
        sim.takeover_pieces()
    );
    // An entity added: it and the characters.
    let mut next = sim.world().clone();
    add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [0.0, 0.0, 50.0],
        0.0,
        true,
    );
    sim.replace_world(next).unwrap();
    assert!(
        sim.takeover_reads() <= 3,
        "entities looked at: {}",
        sim.takeover_reads()
    );
    // A removal: what was removed, and nothing else refers to it.
    let mut next = sim.world().clone();
    next.remove_entity(last).unwrap();
    sim.replace_world(next).unwrap();
    assert!(
        sim.takeover_reads() <= 2,
        "entities looked at: {}",
        sim.takeover_reads()
    );
    // The world taken over whole reads everything.
    let next = sim.world().clone();
    sim.replace_world_whole(next).unwrap();
    assert_eq!(sim.takeover_reads(), 4_002);
    assert_eq!(sim.takeover_pieces(), 4_002);
}

/// The skirmish example: the player walks up to the village and shoots a patrol soldier down.
/// The soldier's health is in its piece of the static hash's text, and the ticks change it
/// between two take-overs: the text must be brought up to date from the world it is as, not
/// from the running world the ticks already changed (a piece is kept only because its entity
/// is the very same in that world).
#[test]
fn a_hit_between_two_take_overs_is_in_the_hash() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/skirmish/world.gamecraft"
    ))
    .unwrap();
    let world = World::from_json(&text).unwrap();
    let player = world
        .entities()
        .find(|e| e.name == "Player")
        .map(|e| e.id)
        .unwrap();
    let alpha = world
        .entities()
        .find(|e| e.name == "Patrol Alpha")
        .map(|e| e.id)
        .unwrap();
    let (mut listed, mut whole) = (Sim::new(world.clone()).unwrap(), Sim::new(world).unwrap());
    // The first moves of the example's directed journal, up to the first shot.
    play(
        &mut listed,
        &mut whole,
        player,
        Input {
            face: Some(Face::Point([0.0, 50.5])),
            forward: 1.0,
            run: true,
            ..Input::default()
        },
        708,
    );
    play(&mut listed, &mut whole, player, Input::default(), 132);
    play(
        &mut listed,
        &mut whole,
        player,
        Input {
            face: Some(Face::Point([18.0, 46.0])),
            forward: 1.0,
            ..Input::default()
        },
        240,
    );
    play(&mut listed, &mut whole, player, Input::default(), 12);
    play(
        &mut listed,
        &mut whole,
        player,
        Input {
            face: Some(Face::Point([14.0, 15.0])),
            forward: 1.0,
            ..Input::default()
        },
        48,
    );
    agree(&listed, &whole, "before the shot");
    play(
        &mut listed,
        &mut whole,
        player,
        Input {
            // As `sim.input` gives it: facing the soldier, the pitch aimed at it too.
            face: Some(Face::Entity {
                id: alpha,
                pitch: true,
            }),
            fire: true,
            ..Input::default()
        },
        600,
    );
    assert!(
        listed.world().entities().any(|e| e.is_down()),
        "somebody was shot down"
    );
    agree(&listed, &whole, "after the shots");
    // A World command of the game master that touches no entity, as the example's triggers
    // do when somebody is down: the text must say what the ticks did to the health.
    both(
        &mut listed,
        &mut whole,
        |w| {
            w.vars.insert(
                "enemies_left".into(),
                gamecraft_world::VarValue::Number(1.0),
            );
        },
        "a variable set after a hit",
    );
}

/// Gives both simulations the same input and steps them the same.
fn play(listed: &mut Sim, whole: &mut Sim, player: EntityId, input: Input, ticks: u32) {
    for sim in [listed, whole] {
        sim.set_input(player, input.clone()).unwrap();
        sim.step(ticks);
    }
}

/// A trigger that sets a variable when the run starts.
fn trigger(id: &str) -> gamecraft_world::Trigger {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "when": {"event": "start"},
        "do": [{"command": "var.set", "params": {"name": "n", "value": 1}}],
    }))
    .unwrap()
}

/// The triangles of a wall of `n` triangles, `lift` metres up.
fn wall_of(n: u32, lift: f64) -> BTreeMap<String, gamecraft_world::ModelMeshes> {
    let positions = (0..n + 2)
        .map(|i| [f64::from(i / 2) * 0.5, f64::from(i % 2) * 2.0 + lift, 0.0])
        .collect();
    let indices = (0..n).flat_map(|i| [i, i + 1, i + 2]).collect();
    BTreeMap::from([(
        "models/ruin.glb".to_string(),
        gamecraft_world::ModelMeshes {
            meshes: vec![gamecraft_world::ModelMesh {
                name: "Wall".into(),
                material: None,
                mesh: gamecraft_world::TriMesh::new(positions, indices),
            }],
            notes: Vec::new(),
        },
    )])
}

/// A model of the ruin that collides as its triangles.
fn ruin(at: [f64; 3]) -> EntityDraft {
    EntityDraft {
        name: "ruin".into(),
        position: at,
        components: vec![Component::Model(Model {
            collider: ModelCollider::Trimesh,
            ..Model::of("models/ruin.glb")
        })],
        ..EntityDraft::default()
    }
}

/// The heart of a take-over that costs what changed: a run of commands of every kind a game
/// master sends (a variable, a trigger, an entity added, moved, set and removed, a model
/// that collides as its triangles, the triangles handed over again, a prefab changed, the
/// terrain edited, an earlier world taken over again as an undo does), each taken over as
/// the change it is by the one simulation and whole by the other: the same state and the
/// same hash after each, and after the ticks that follow it. Then the same run with the hash
/// asked for only at its end: several take-overs between two hashes give the hash of the
/// last.
#[test]
fn a_run_of_commands_of_every_kind_is_taken_over_as_the_whole_one() {
    type Change = Box<dyn Fn(&mut World)>;
    let earlier = std::rc::Rc::new(std::cell::RefCell::new(None::<World>));
    let kept = std::rc::Rc::clone(&earlier);
    let again = std::rc::Rc::clone(&earlier);
    let run: Vec<(&str, Change)> = vec![
        (
            "a variable set",
            Box::new(|w| {
                w.vars
                    .insert("score".into(), gamecraft_world::VarValue::Number(3.0));
            }),
        ),
        (
            "a trigger added",
            Box::new(|w| w.triggers.push(trigger("first"))),
        ),
        (
            "a trigger switched off",
            Box::new(|w| w.triggers[0].enabled = false),
        ),
        (
            "a model of triangles added with what the host measured of it",
            Box::new(|w| {
                w.add_entity(ruin([-8.0, 0.0, 8.0])).unwrap();
                w.set_model_bounds(BTreeMap::from([(
                    "models/ruin.glb".to_string(),
                    ModelBounds {
                        min: [0.0, 0.0, -0.1],
                        max: [2.0, 2.0, 0.1],
                    },
                )]));
                w.set_model_meshes(wall_of(8, 0.0));
            }),
        ),
        (
            "a second model of the same triangles",
            Box::new(|w| {
                w.add_entity(ruin([-8.0, 0.0, 12.0])).unwrap();
            }),
        ),
        (
            "the world kept for later, and a variable set again",
            Box::new(move |w| {
                *kept.borrow_mut() = Some(w.clone());
                w.vars
                    .insert("score".into(), gamecraft_world::VarValue::Number(4.0));
            }),
        ),
        (
            "the model moved",
            Box::new(|w| {
                let id = w.entities().find(|e| e.name == "ruin").unwrap().id;
                w.entity_mut(id).unwrap().position = [-9.0, 0.0, 9.0];
            }),
        ),
        (
            "the triangles handed over again, others",
            Box::new(|w| w.set_model_meshes(wall_of(6, 0.25))),
        ),
        (
            "health set",
            Box::new(|w| {
                w.entity_mut(A)
                    .unwrap()
                    .set_component(Component::Health(Health {
                        current: 40.0,
                        ..Health::default()
                    }));
            }),
        ),
        (
            "a prefab changed",
            Box::new(|w| {
                let mut prefab = w.prefab("crate").unwrap().clone();
                prefab.children[0].offset = [0.0, 1.5, 0.0];
                w.put_prefab(prefab).unwrap();
            }),
        ),
        (
            "the terrain edited",
            Box::new(|w| {
                w.terrain
                    .as_mut()
                    .unwrap()
                    .edits
                    .push(gamecraft_world::TerrainEdit::Lower {
                        center: [40.0, 40.0],
                        radius_m: 6.0,
                        strength_m: 1.0,
                        falloff: 0.5,
                    });
            }),
        ),
        (
            "the first model removed",
            Box::new(|w| {
                let id = w.entities().find(|e| e.name == "ruin").unwrap().id;
                w.remove_entity(id).unwrap();
            }),
        ),
        (
            "the trigger removed",
            Box::new(|w| {
                w.triggers.clear();
            }),
        ),
        (
            "the world kept before, taken over again",
            Box::new(move |w| *w = again.borrow().clone().unwrap()),
        ),
        (
            "a variable set after the undo",
            Box::new(|w| {
                w.vars
                    .insert("score".into(), gamecraft_world::VarValue::Number(5.0));
            }),
        ),
    ];

    // The hash asked for after every command, and after the ticks that follow it.
    let (mut listed, mut whole) = pair(&world(), 40);
    for (what, change) in &run {
        both(&mut listed, &mut whole, change, what);
    }
    let asked = listed.state_hash();

    // The same run, the hash asked for at its end only.
    *earlier.borrow_mut() = None;
    let (mut quiet, _) = pair(&world(), 40);
    for (what, change) in &run {
        let mut next = quiet.world().clone();
        change(&mut next);
        quiet
            .replace_world(next)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        quiet.step(7);
    }
    assert_eq!(quiet.tick(), listed.tick());
    assert_eq!(
        quiet.state_hash(),
        asked,
        "the hash after a run in which nobody asked for it"
    );
    agree(&quiet, &whole, "the run nobody asked the hash in");
}

/// The work oracle of a World command on a large running world (AGENTS.md rule 18): a
/// variable set, a trigger switched and one entity moved are taken over without a walk over
/// the entities, without a byte of the static hash's text read for the hash, and with the
/// text of what changed written, however many entities there are. The hash is taken when
/// somebody asks for it: once, of the whole text, and it is the hash of a simulation that
/// took the same world over whole.
#[test]
fn a_command_on_a_large_world_walks_no_entity_and_hashes_no_text() {
    use gamecraft_sim::static_bytes_hashed;
    use gamecraft_world::{entity_walks, text_bytes_written};

    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 100.0]);
    let mut last = EntityId(0);
    for i in 0..4_000u64 {
        let x = -100.0 + (i % 80) as f64 * 2.5;
        let z = -100.0 + (i / 80) as f64 * 2.5;
        last = add_shape(
            &mut world,
            ShapeKind::Box,
            [2.0, 2.0, 2.0],
            [x, 0.0, z],
            0.0,
            true,
        );
    }
    world.triggers.push(trigger("first"));
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(a, walk(0.0)).unwrap();
    sim.step(3);
    let text = sim.world().to_json_unchecked().unwrap().len() as u64;
    assert!(text > 400_000, "the text of the world is {text} bytes");

    type Change = fn(&mut World, EntityId);
    let kinds: [(&str, Change, u64); 3] = [
        (
            "a variable set",
            |w, _| {
                w.vars
                    .insert("score".into(), gamecraft_world::VarValue::Number(3.0));
            },
            // What is not an entity: a few hundred bytes of this world.
            4_096,
        ),
        (
            "a trigger switched",
            |w, _| w.triggers[0].enabled = false,
            4_096,
        ),
        (
            "an entity moved",
            |w, last| w.entity_mut(last).unwrap().position[1] = 1.0,
            // Its piece, and that of the character the ticks moved.
            4_096,
        ),
    ];
    for (what, change, text_written) in kinds {
        let mut next = sim.world().clone();
        change(&mut next, last);
        let (walks, hashed, written) =
            (entity_walks(), static_bytes_hashed(), text_bytes_written());
        sim.replace_world(next).unwrap();
        let (walks, hashed, written) = (
            entity_walks() - walks,
            static_bytes_hashed() - hashed,
            text_bytes_written() - written,
        );
        assert_eq!(
            (walks, hashed),
            (0, 0),
            "{what}: walks over the 4 001 entities, bytes of text read for the hash \
             ({written} bytes of text written)"
        );
        assert!(
            written <= text_written,
            "{what}: {written} bytes of text written, of a text of {text}"
        );
        assert!(
            sim.takeover_reads() <= 2,
            "{what}: {}",
            sim.takeover_reads()
        );
        // Asked for, the hash is taken once, of the whole text.
        let before = static_bytes_hashed();
        let hash = sim.state_hash();
        let once = static_bytes_hashed() - before;
        assert!(once >= text / 2 && once <= text * 2, "{what}: {once} bytes");
        assert_eq!(sim.state_hash(), hash);
        assert_eq!(static_bytes_hashed() - before, once, "{what}: asked again");
        let mut whole = sim.clone();
        whole.replace_world_whole(sim.world().clone()).unwrap();
        assert_eq!(whole.state_hash(), hash, "{what}: the whole take-over");
        sim.step(2);
    }
}
