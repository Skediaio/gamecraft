//! Whether a simulation started from a document answers the cover query as the document
//! itself does ([`gamecraft_sim::cover::evaluate_world`]): the proof asked before a question
//! while editing reads the simulation kept of the document instead of gathering the shapes
//! and models of the document for every question (`docs/decisions.md`, *query.cover while
//! editing*). Every scene of the cover tests is built here, with what a running world adds
//! to a document (doors, bodies, the relief, prisms on the terrain), and each is asked from
//! many places against one, two and four threats. A difference is printed with both answers.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::add_shape;
use gamecraft_sim::PlantSpecies;
use gamecraft_sim::cover::{self, CoverAsk, Threat};
use gamecraft_sim::{Sim, SpatialIndex};
use gamecraft_world::prism::Base;
use gamecraft_world::{
    Behaviour, BehaviourMode, Body, Character, Component, ConvexHull, Door, EntityDraft, EntityId,
    Health, Model, ModelBounds, ModelBox, ModelCollider, ModelHull, ModelHulls, Plant, Shape,
    ShapeKind, Tags, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The species of `it/cover_lines.rs`: a hedge kind, the same plant that is not one, and a
/// shrub.
fn species() -> Arc<BTreeMap<String, PlantSpecies>> {
    let species = PlantSpecies {
        size_m: [0.6, 1.8],
        crown_base_m: 0.0,
        trunk_radius_m: None,
        density_per_m: 6.0,
        deciduous: true,
        hedge: true,
    };
    Arc::new(BTreeMap::from([
        ("hedge".to_string(), species),
        (
            "loose".to_string(),
            PlantSpecies {
                hedge: false,
                ..species
            },
        ),
        (
            "bush".to_string(),
            PlantSpecies {
                size_m: [3.0, 3.0],
                crown_base_m: 0.0,
                trunk_radius_m: None,
                density_per_m: 4.0,
                deciduous: true,
                hedge: false,
            },
        ),
    ]))
}

/// A flat field of 300 m square at height 0, by day, without wind.
fn field() -> World {
    let mut world = World::new("field", 17);
    world.terrain = Some(Terrain {
        size_m: 300.0,
        cell_m: 300.0 / 64.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    world
}

/// A field of rolling ground: noise with 12 m of relief over 60 m features, cells of 2 m.
fn relief() -> World {
    let mut world = World::new("relief", 5);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Noise {
            seed: 5,
            relief_m: 12.0,
            feature_m: 60.0,
            octaves: 3,
            roughness: 0.5,
        },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    world
}

fn add(world: &mut World, draft: EntityDraft) -> EntityId {
    world.add_entity(draft).unwrap()
}

/// A box `size` at `at`, turned by `yaw_deg`, tipped by `pitch_deg` and `roll_deg`.
fn box_at(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    yaw_deg: f64,
    pitch_deg: f64,
    roll_deg: f64,
) -> EntityId {
    add(
        world,
        EntityDraft {
            name: name.into(),
            position: at,
            rotation_y_deg: yaw_deg,
            pitch_deg,
            roll_deg,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size,
                solid: true,
                visible: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        },
    )
}

fn plant(world: &mut World, name: &str, position: [f64; 3], species: &str) -> EntityId {
    add(
        world,
        EntityDraft {
            name: name.into(),
            position,
            components: vec![Component::Plant(Plant {
                species: species.into(),
                seed: 0,
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            })],
            ..EntityDraft::default()
        },
    )
}

fn soldier(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    yaw_deg: f64,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(Health::default()),
    ];
    components.extend(extra);
    add(
        world,
        EntityDraft {
            name: name.into(),
            position: at,
            rotation_y_deg: yaw_deg,
            components,
            ..EntityDraft::default()
        },
    )
}

/// A solid prism `outline` (in the entity's own frame) `height_m` high with its bottom
/// `base`, standing at `at`.
fn prism(
    world: &mut World,
    name: &str,
    outline: Vec<[f64; 2]>,
    height_m: f64,
    base: Base,
    at: [f64; 3],
) -> EntityId {
    add(
        world,
        EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Prism,
                outline,
                holes: Vec::new(),
                height_m: Some(height_m),
                base,
                solid: true,
                visible: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        },
    )
}

/// A solid cylinder lying east to west with its axis at `at`: a fallen trunk.
fn lying_log(world: &mut World, at: [f64; 3], diameter: f64, length: f64) -> EntityId {
    add(
        world,
        EntityDraft {
            name: "log".into(),
            position: at,
            roll_deg: 90.0,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Cylinder,
                size: [diameter, length, diameter],
                solid: true,
                visible: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        },
    )
}

/// The field of `it/cover_lines.rs` and `it/low_wall.rs` together, with a body and a tipped
/// box: a wall, a low wall, a crate, a tipped box, a post, a fallen trunk, a hedge, loose
/// shrubs, a guard with a friend and a blue character 40 m north, and a rigid crate.
fn walls(plants: bool) -> (World, Option<EntityId>) {
    let mut w = field();
    add_shape(
        &mut w,
        ShapeKind::Box,
        [3.0, 2.2, 1.0],
        [2.5, 0.0, -3.0],
        0.0,
        true,
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 1.0, 0.5],
        [-8.0, 0.0, -3.0],
        0.0,
        true,
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [1.0, 0.5, 1.0],
        [0.5, 0.25, 1.5],
        30.0,
        true,
    );
    box_at(
        &mut w,
        "Tipped",
        [2.0, 3.0, 1.0],
        [10.0, 1.5, -3.0],
        20.0,
        30.0,
        10.0,
    );
    add_shape(
        &mut w,
        ShapeKind::Cylinder,
        [0.4, 2.5, 0.4],
        [-14.0, 1.25, -3.0],
        0.0,
        true,
    );
    lying_log(&mut w, [16.0, 0.25, -3.0], 0.5, 6.0);
    if plants {
        for i in 0..9 {
            plant(
                &mut w,
                &format!("Hedge {i}"),
                [-24.0 + f64::from(i), 0.0, -3.0],
                "hedge",
            );
        }
        for (i, at) in [[-34.0, 0.0, 0.0], [-33.0, 0.0, 2.0], [30.0, 0.0, -4.0]]
            .iter()
            .enumerate()
        {
            plant(&mut w, &format!("Shrub {i}"), *at, "bush");
        }
        for (i, at) in [[34.0, 0.0, 0.0], [40.0, 0.0, 4.0]].iter().enumerate() {
            plant(&mut w, &format!("Loose {i}"), *at, "loose");
        }
    }
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        0.0,
        vec![
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                cover_search_m: 12.0,
                ..Behaviour::default()
            }),
            Component::Tags(Tags {
                tags: vec!["team:red".into()],
            }),
        ],
    );
    soldier(
        &mut w,
        "friend",
        [1.0, 0.0, 1.5],
        0.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:red".into()],
        })],
    );
    soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -40.0],
        180.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    add(
        &mut w,
        EntityDraft {
            name: "Rigid crate".into(),
            position: [6.0, 0.5, 6.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0, 1.0, 1.0],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        },
    );
    (w, Some(guard))
}

/// A doorway in a wall along x at z = -3, its panel `door` posed at `pose` (its closed
/// pose, or where it stands open: `[x, y, z, yaw]`); a guard 3 m south of it and a blue
/// character 30 m north.
fn doorway(door: Door, pose: Option<[f64; 4]>) -> (World, Option<EntityId>) {
    let mut w = field();
    let pose = pose.unwrap_or([0.0, 0.0, -3.0, 0.0]);
    add(
        &mut w,
        EntityDraft {
            name: "Door".into(),
            position: [pose[0], pose[1], pose[2]],
            rotation_y_deg: pose[3],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.9, 2.0, 0.04],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Door(door),
            ],
            ..EntityDraft::default()
        },
    );
    for x in [-3.45, 3.45] {
        add(
            &mut w,
            EntityDraft {
                name: "Wall".into(),
                position: [x, 1.0, -3.0],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [6.0, 2.0, 0.3],
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            },
        );
    }
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:red".into()],
        })],
    );
    soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -33.0],
        180.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    (w, Some(guard))
}

/// Rolling ground with a wall and prisms on it: one with a flat bottom standing on the
/// ground at its centre, one whose bottom follows the ground under its corners, and one
/// wall overhanging a slope.
fn slopes() -> (World, Option<EntityId>) {
    let mut w = relief();
    let heights = w.terrain.as_ref().unwrap().build().unwrap();
    let y = |x: f64, z: f64| heights.height_at(x, z).unwrap_or(0.0);
    let outline = vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]];
    prism(
        &mut w,
        "Flat bottom",
        outline.clone(),
        2.2,
        Base::Flat,
        [0.0, y(0.0, -3.0), -3.0],
    );
    prism(
        &mut w,
        "On the ground",
        outline.clone(),
        2.2,
        Base::Terrain,
        [-12.0, y(-12.0, -3.0), -3.0],
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [3.0, 2.2, 1.0],
        [12.0, y(12.0, -3.0), -3.0],
        20.0,
        true,
    );
    lying_log(&mut w, [24.0, y(24.0, -3.0) + 0.25, -3.0], 0.5, 6.0);
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, y(0.0, 0.0), 0.0],
        0.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:red".into()],
        })],
    );
    soldier(
        &mut w,
        "blue",
        [0.0, y(0.0, -40.0), -40.0],
        180.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    (w, Some(guard))
}

const HOUSE: &str = "models/house.glb";
const WEDGE: &str = "models/wedge.glb";
const CRATE: &str = "models/crate.glb";

/// A house of the `mesh` collider with its bounds and its facade measured (two walls, a
/// doorway and a lintel over it), a wedge of the `convex` collider with its hull, and a crate
/// of the `box` collider with its bounds: as `it/colliders.rs` and `it/convex.rs` hand them
/// over.
fn models() -> (World, Option<EntityId>) {
    let mut w = field();
    w.set_model_bounds(BTreeMap::from([
        (
            HOUSE.to_string(),
            ModelBounds {
                min: [-4.0, 0.0, -0.15],
                max: [4.0, 4.0, 0.15],
            },
        ),
        (
            WEDGE.to_string(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [3.0, 1.0, 3.0],
            },
        ),
        (
            CRATE.to_string(),
            ModelBounds {
                min: [-0.5, 0.0, -0.5],
                max: [0.5, 1.2, 0.5],
            },
        ),
    ]));
    let box_of = |center, half| ModelBox {
        center,
        half,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    };
    w.set_model_parts(
        BTreeMap::from([(
            HOUSE.to_string(),
            vec![
                box_of([-2.5, 2.0, 0.0], [1.5, 2.0, 0.15]),
                box_of([2.5, 2.0, 0.0], [1.5, 2.0, 0.15]),
                box_of([0.0, 3.25, 0.0], [1.0, 0.75, 0.15]),
            ],
        )]),
        BTreeMap::new(),
    );
    w.set_model_hulls(BTreeMap::from([(
        WEDGE.to_string(),
        ModelHulls {
            hulls: vec![ModelHull {
                name: "wedge".into(),
                material: None,
                hull: ConvexHull::build(&[
                    [0.0, 0.0, 0.0],
                    [3.0, 0.0, 0.0],
                    [3.0, 0.0, 3.0],
                    [0.0, 2.0, 0.0],
                    [3.0, 2.0, 0.0],
                    [3.0, 2.0, 3.0],
                ])
                .unwrap(),
            }],
            notes: Vec::new(),
        },
    )]));
    let model = |asset: &str, collider| {
        Component::Model(Model {
            solid: true,
            collider,
            ..Model::of(asset)
        })
    };
    for (name, at, component) in [
        ("House", [0.0, 0.0, -3.0], model(HOUSE, ModelCollider::Mesh)),
        (
            "Wedge",
            [10.0, 0.0, -6.0],
            model(WEDGE, ModelCollider::Convex { from: None }),
        ),
        (
            "Crate",
            [-10.0, 0.0, -3.0],
            model(CRATE, ModelCollider::Box),
        ),
    ] {
        add(
            &mut w,
            EntityDraft {
                name: name.into(),
                position: at,
                components: vec![component],
                ..EntityDraft::default()
            },
        );
    }
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        0.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:red".into()],
        })],
    );
    soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -40.0],
        180.0,
        vec![Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    (w, Some(guard))
}

fn threat_at(point: [f64; 3], entity: Option<EntityId>) -> Threat {
    Threat { point, entity }
}

/// Asks of one scene, each with what it was asked.
fn asks(
    heights: Option<&gamecraft_world::HeightField>,
    me: Option<EntityId>,
    plants: bool,
    mut ask: impl FnMut(CoverAsk<'_>),
) -> usize {
    let eye = |at: [f64; 3]| {
        [
            at[0],
            heights
                .and_then(|h| h.height_at(at[0], at[2]))
                .unwrap_or(at[1])
                + 1.6,
            at[2],
        ]
    };
    let feet = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, -1.0],
        [3.0, 0.0, -6.0],
        [-2.5, 0.0, -0.5],
        [-8.0, 0.0, 0.5],
        [-9.5, 0.0, -5.0],
        [10.0, 0.0, -7.0],
        [11.0, 0.0, 0.5],
        [-14.0, 0.0, 0.0],
        [16.0, 0.0, -7.0],
        [-21.0, 0.0, 0.0],
        [-34.0, 0.0, -5.0],
        [6.0, 0.0, 3.0],
        [20.0, 0.0, 2.0],
    ];
    let mut n = 0usize;
    for at in feet {
        let at = [
            at[0],
            heights
                .and_then(|h| h.height_at(at[0], at[2]))
                .unwrap_or(at[1]),
            at[2],
        ];
        for (radius, threats) in [
            (15.0, vec![threat_at(eye([0.0, 0.0, -40.0]), None)]),
            (
                15.0,
                vec![
                    threat_at(eye([0.0, 0.0, -40.0]), None),
                    threat_at(eye([25.0, 0.0, 10.0]), None),
                ],
            ),
            (
                12.0,
                vec![
                    threat_at(eye([0.0, 0.0, -40.0]), None),
                    threat_at(eye([25.0, 0.0, 10.0]), None),
                    threat_at(eye([-30.0, 0.0, -10.0]), None),
                    threat_at(eye([10.0, 0.0, 30.0]), None),
                ],
            ),
            (6.0, vec![threat_at(eye([0.0, 0.0, -40.0]), None)]),
        ] {
            for upright in [1.0, 0.8] {
                let friends: Vec<[f64; 2]> = vec![[1.0, 1.5], [-7.0, 1.0]];
                ask(CoverAsk {
                    me,
                    feet: at,
                    height_m: 1.8 * upright,
                    chest_m: 1.17 * upright,
                    eye_m: 1.6 * upright,
                    radius_m: 0.3,
                    search_m: radius,
                    threats: &threats,
                    friends: &friends,
                    concealment_weight: 0.5,
                    towards: None,
                    upright,
                    seated: None,
                });
                n += 1;
            }
        }
        if plants {
            // A bound towards the threat's place, as a behaviour asks.
            let threats = [threat_at(eye([0.0, 0.0, -40.0]), None)];
            ask(CoverAsk {
                me,
                feet: at,
                height_m: 1.8,
                chest_m: 1.17,
                eye_m: 1.6,
                radius_m: 0.3,
                search_m: 15.0,
                threats: &threats,
                friends: &[],
                concealment_weight: 0.5,
                towards: Some([0.0, 0.0, -40.0]),
                upright: 1.0,
                seated: None,
            });
            n += 1;
        }
    }
    n
}

/// The first difference of two answers, as a sentence.
fn difference(
    document: &[gamecraft_sim::cover::CoverPoint],
    running: &[gamecraft_sim::cover::CoverPoint],
) -> String {
    if document.len() != running.len() {
        return format!(
            "the document lists {} places, the simulation {}",
            document.len(),
            running.len()
        );
    }
    for (i, (a, b)) in document.iter().zip(running).enumerate() {
        if a != b {
            return format!("place {i}: the document {:?}; the simulation {:?}", a, b);
        }
    }
    String::from("the same")
}

/// The ground of a world (its height field, when it has relief) and a simulation started
/// from it as an engine session starts one (`Sim::with_plants`).
fn started(
    w: &World,
    plants: &Arc<BTreeMap<String, PlantSpecies>>,
) -> Option<(Option<Arc<gamecraft_world::HeightField>>, Sim)> {
    let ground = w.build_ground().unwrap();
    let heights = ground.as_ref().map(|g| Arc::clone(&g.field));
    match Sim::with_plants(w.clone(), ground, Arc::clone(plants)) {
        Ok(sim) => Some((heights, sim)),
        Err(why) => {
            eprintln!("the simulation refuses the document: {why}");
            None
        }
    }
}

/// Asks the scene of every place: `evaluate_world` on the document against the simulation
/// started from it, and prints every difference. How many answers differed.
fn compare(
    scene: &str,
    w: &World,
    plants: &Arc<BTreeMap<String, PlantSpecies>>,
    me: Option<EntityId>,
) -> usize {
    let Some((heights, sim)) = started(w, plants) else {
        return 1;
    };
    // The two indexes say the same of every entity.
    let fresh = SpatialIndex::build_with_plants(w, Arc::clone(plants));
    if fresh.holds() != sim.index().holds() {
        eprintln!("{scene}: the simulation's index differs from one built for the document");
    }
    let mut differing = 0usize;
    let asked = asks(heights.as_deref(), me, !plants.is_empty(), |ask| {
        let document = cover::evaluate_world(w, heights.as_deref(), plants, &ask);
        let running = sim.cover(&ask);
        if document != running {
            differing += 1;
            if differing <= 3 {
                eprintln!(
                    "{scene}: from {:?}, {} threats, upright {}: {}",
                    ask.feet,
                    ask.threats.len(),
                    ask.upright,
                    difference(&document, &running)
                );
            }
        }
    });
    println!("{scene}: {asked} answers, {differing} differ from the document's");
    differing
}

/// A scene with the guard it asks for and its table of species.
struct Scene {
    name: &'static str,
    world: World,
    guard: Option<EntityId>,
    plants: Arc<BTreeMap<String, PlantSpecies>>,
}

/// Every scene of the cover tests and what a running world adds to a document, but a door
/// standing open (its own test below).
fn scenes() -> Vec<Scene> {
    let bare: Arc<BTreeMap<String, PlantSpecies>> = Arc::new(BTreeMap::new());
    let plants = species();
    let scene = |name: &'static str,
                 world: (World, Option<EntityId>),
                 table: Arc<BTreeMap<String, PlantSpecies>>| Scene {
        name,
        guard: world.1,
        world: world.0,
        plants: table,
    };
    vec![
        scene("walls without plants", walls(false), Arc::clone(&bare)),
        scene("walls with plants", walls(true), Arc::clone(&plants)),
        scene(
            "a closed door",
            doorway(Door::default(), None),
            Arc::clone(&bare),
        ),
        scene("rolling ground with prisms", slopes(), Arc::clone(&bare)),
        scene(
            "models: parts, a hull and a box",
            models(),
            Arc::clone(&bare),
        ),
    ]
}

/// A simulation started from a document answers the cover query as the document does: the
/// walls of the cover tests with and without plants, a closed door, rolling ground with
/// prisms on it, and models with their parts, a hull and a box.
#[test]
fn a_simulation_started_from_the_document_answers_as_the_document_does() {
    let mut differing = 0usize;
    for Scene {
        name,
        world,
        guard,
        plants,
    } in &scenes()
    {
        differing += compare(name, world, plants, *guard);
    }
    assert_eq!(
        differing, 0,
        "{differing} answers of a simulation started from the document differ from the \
         document's"
    );
}

/// The one scene where they differ: a door that stands open. The document poses the panel
/// of a door at its closed pose, always, and its component's `open` says that it stands
/// open; a simulation started from the document swings the panel to where it stands open
/// and writes its entity's pose there. So the document's rays meet the panel closed, the
/// simulation's where it stands open, and the answers are not the same: `query.cover`
/// while editing (the document's answer) and while playing (the simulation's) do not say
/// the same of a world with a door standing open. Kept as it was found, 2026-12-22: the
/// record of why the answers while editing are not read from a simulation
/// (`decisions.md`), and a bell for whoever makes the document's queries follow `open`.
#[test]
fn a_door_standing_open_is_answered_differently_by_a_simulation_of_the_document() {
    // Standing open: swung 90 degrees about its left edge into its front.
    let (w, guard) = doorway(
        Door {
            open: true,
            ..Door::default()
        },
        Some([-0.45, 0.0, -3.45, 90.0]),
    );
    let bare: Arc<BTreeMap<String, PlantSpecies>> = Arc::new(BTreeMap::new());
    let differing = compare("a door standing open", &w, &bare, guard);
    assert!(
        differing > 0,
        "the simulation answers as the document does where a door stands open: the document's \
         queries follow `open` now, and this test and the decision of 2026-12-22 with it"
    );

    // Standing at the world's origin, the first place every scene asks from, seen by four
    // threats: the best place of the document is one the panel hides, there where the
    // document poses it; the simulation's is one the wall west of the doorway hides.
    let (heights, sim) = started(&w, &bare).expect("the simulation takes the doorway");
    let door = w.find("Door").expect("the doorway has its door");
    let wall = w
        .entities()
        .find(|e| e.name == "Wall" && e.position[0] < 0.0)
        .expect("the wall west of the doorway")
        .id;
    let eye = |at: [f64; 3]| [at[0], at[1] + 1.6, at[2]];
    let threats = [
        threat_at(eye([0.0, 0.0, -40.0]), None),
        threat_at(eye([25.0, 0.0, 10.0]), None),
        threat_at(eye([-30.0, 0.0, -10.0]), None),
        threat_at(eye([10.0, 0.0, 30.0]), None),
    ];
    let friends = [[1.0, 1.5], [-7.0, 1.0]];
    let ask = CoverAsk {
        me: guard,
        feet: [0.0, 0.0, 0.0],
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 12.0,
        threats: &threats,
        friends: &friends,
        concealment_weight: 0.5,
        towards: None,
        upright: 1.0,
        seated: None,
    };
    let document = cover::evaluate_world(&w, heights.as_deref(), &bare, &ask);
    let running = sim.cover(&ask);
    println!(
        "the document's best place: {:?}\nthe simulation's best place: {:?}",
        document.first(),
        running.first()
    );
    let best = document.first().expect("the document lists a place");
    assert_eq!(
        best.protected_by,
        Some(door),
        "the document's best place is not one the panel hides where the document poses it"
    );
    let best = running.first().expect("the simulation lists a place");
    assert_ne!(
        best.protected_by,
        Some(door),
        "the simulation's best place is hidden by the panel where the document poses it"
    );
    assert!(
        best.protected_by == Some(wall),
        "the simulation's best place {:?} is not hidden by the wall",
        best
    );
}
