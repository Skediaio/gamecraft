//! Whether a simulation started from a document answers the cover query as the document
//! itself does ([`gamecraft_sim::cover::evaluate_world`]): the proof asked before a question
//! while editing reads the simulation kept of the document instead of gathering the shapes
//! and models of the document for every question (`docs/decisions.md`, *query.cover while
//! editing*). Every scene of the cover tests is built here, with what a running world adds
//! to a document (doors standing open every way a door can, bodies, the relief, prisms on
//! the terrain), and each is asked from many places against one, two and four threats. A
//! difference is printed with both answers.
//!
//! A door that stands open is where its panel stands open for the document's queries too,
//! by the same function a simulation gives it at its take-over (2026-12-22,
//! `docs/decisions.md`, *The queries of a document meet a door where `open` says it stands*).
//! Until then the document posed the panel at its closed pose, always, and 35 of the 112
//! answers of the doorway scene differed.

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
use gamecraft_math::{Portable, deg_to_rad, wrap_deg};
use gamecraft_sim::PlantSpecies;
use gamecraft_sim::cover::{self, CoverAsk, Threat};
use gamecraft_sim::{Sim, SpatialIndex};
use gamecraft_world::prism::Base;
use gamecraft_world::{
    Behaviour, BehaviourMode, Body, Character, Component, ConvexHull, Door, EntityDraft, EntityId,
    Health, Hinge, Model, ModelBounds, ModelBox, ModelCollider, ModelHull, ModelHulls, Plant,
    Scale, Shape, ShapeKind, Tags, Terrain, TerrainSource, World,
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

/// The doorway of the door tests: a wall in two pieces with a gap 0.9 m wide between them
/// and, in the gap, the panel of the door `door` (0.9 m wide, 2 m high, 4 cm thick) at its
/// closed pose `[x, y, z, yaw_deg]`, as a document always puts it, whatever `open` says;
/// the wall runs along the panel's own x axis, turned as it is; a guard 3 m behind the
/// panel (its back, +z) and a blue character 30 m before it. The guard looks for cover
/// towards the blue character, through the doorway.
fn doorway(door: Door, closed: [f64; 4], scale: Scale) -> (World, Option<EntityId>) {
    let mut w = field();
    let [x, y, z, yaw] = closed;
    let (sin, cos) = deg_to_rad(yaw).psin_cos();
    // The place `right` metres along the panel's own x and `back` metres along its own z.
    let of = |right: f64, back: f64| {
        let (dx, dz) = (right * cos + back * sin, -right * sin + back * cos);
        [x + dx, y, z + dz]
    };
    add(
        &mut w,
        EntityDraft {
            name: "Door".into(),
            position: [x, y, z],
            rotation_y_deg: yaw,
            scale,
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
    for right in [-3.45, 3.45] {
        let at = of(right, 0.0);
        add(
            &mut w,
            EntityDraft {
                name: "Wall".into(),
                position: [at[0], y + 1.0, at[2]],
                rotation_y_deg: yaw,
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
        of(0.0, 3.0),
        yaw,
        vec![Component::Tags(Tags {
            tags: vec!["team:red".into()],
        })],
    );
    soldier(
        &mut w,
        "blue",
        of(0.0, -30.0),
        wrap_deg(yaw + 180.0),
        vec![Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        })],
    );
    (w, Some(guard))
}

/// The closed pose of the doorway of the door tests: across x at z = -3.
const ACROSS_X: [f64; 4] = [0.0, 0.0, -3.0, 0.0];

/// The scene of the finding (2026-12-22), as that proof built it: the doorway across x at
/// z = -3 (its walls at x = -3.45 and 3.45, a guard at the origin and a blue character 30 m
/// north), and the document's door entity posed where its panel stands open ([-0.45, 0,
/// -3.45], turned 90 degrees), `open` set. A simulation takes that pose for the closed one
/// and swings the panel once more from there: 35 of the 112 answers differed. A document as
/// the format defines it puts the entity at the closed pose ([`doorway`]): 73 differed
/// there. Both answer as the simulation does now: the pose comes from one function.
fn the_finding() -> (World, Option<EntityId>) {
    let mut w = field();
    add(
        &mut w,
        EntityDraft {
            name: "Door".into(),
            position: [-0.45, 0.0, -3.45],
            rotation_y_deg: 90.0,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.9, 2.0, 0.04],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Door(Door {
                    open: true,
                    ..Door::default()
                }),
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

/// Every scene of the cover tests and what a running world adds to a document, a door
/// standing open among them (every way a door can stand open).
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
    let open = |swing_deg: f64, hinge: Hinge, at: [f64; 4], scale: Scale| {
        doorway(
            Door {
                open: true,
                swing_deg,
                hinge,
                ..Door::default()
            },
            at,
            scale,
        )
    };
    vec![
        scene("walls without plants", walls(false), Arc::clone(&bare)),
        scene("walls with plants", walls(true), Arc::clone(&plants)),
        scene(
            "a closed door",
            doorway(Door::default(), ACROSS_X, Scale::ONE),
            Arc::clone(&bare),
        ),
        scene(
            "a closed door turned 37 degrees, hinged right, swinging 120 degrees",
            doorway(
                Door {
                    swing_deg: -120.0,
                    hinge: Hinge::Right,
                    ..Door::default()
                },
                [4.0, 0.0, -8.0, 37.0],
                Scale::ONE,
            ),
            Arc::clone(&bare),
        ),
        scene("rolling ground with prisms", slopes(), Arc::clone(&bare)),
        scene(
            "models: parts, a hull and a box",
            models(),
            Arc::clone(&bare),
        ),
        // A door standing open: swung 90 degrees about its left edge into its front.
        scene(
            "a door standing open",
            open(90.0, Hinge::Left, ACROSS_X, Scale::ONE),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open in the document of the finding",
            the_finding(),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open, hinged on its right edge",
            open(90.0, Hinge::Right, ACROSS_X, Scale::ONE),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open into its back",
            open(-90.0, Hinge::Left, ACROSS_X, Scale::ONE),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open half way, at 45 degrees",
            open(45.0, Hinge::Left, ACROSS_X, Scale::ONE),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open wide, at 135 degrees",
            open(135.0, Hinge::Left, ACROSS_X, Scale::ONE),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open, turned 37 degrees and scaled",
            open(
                90.0,
                Hinge::Right,
                [4.0, 0.0, -8.0, 37.0],
                Scale {
                    x: 1.2,
                    y: 1.0,
                    z: 2.5,
                },
            ),
            Arc::clone(&bare),
        ),
        scene(
            "a door standing open that closes by itself",
            doorway(
                Door {
                    open: true,
                    close_after_s: Some(5.0),
                    ..Door::default()
                },
                ACROSS_X,
                Scale::ONE,
            ),
            Arc::clone(&bare),
        ),
    ]
}

/// A simulation started from a document answers the cover query as the document does: the
/// walls of the cover tests with and without plants, closed doors, rolling ground with
/// prisms on it, models with their parts, a hull and a box, and doors standing open every
/// way a door can: hinged on either edge, into its front or its back, half way or wide,
/// turned and scaled, and one that closes by itself. The document poses the panel of a door
/// at its closed pose and says with `open` where it stands; its queries meet it there, by the
/// function a simulation gives it at its take-over.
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

/// The scene where they differed until 2026-12-22: a door that stands open. The document
/// poses the panel of a door at its closed pose, always, and its component's `open` says
/// that it stands open. A simulation started from the document swings the panel to where it
/// stands open and writes its entity's pose there; the document's queries meet it there too
/// now, so `query.cover` while editing (the document's answer) and while playing (the
/// simulation's) say the same of a world with a door standing open.
#[test]
fn a_door_standing_open_is_answered_as_the_document_does() {
    // Standing open: swung 90 degrees about its left edge into its front.
    let (w, guard) = doorway(
        Door {
            open: true,
            ..Door::default()
        },
        ACROSS_X,
        Scale::ONE,
    );
    let bare: Arc<BTreeMap<String, PlantSpecies>> = Arc::new(BTreeMap::new());
    let differing = compare("a door standing open", &w, &bare, guard);
    assert_eq!(
        differing, 0,
        "{differing} answers of a simulation started from the document differ from the \
         document's where a door stands open"
    );

    // The document's entity is where the document puts it: the closed pose, `open` saying
    // where the panel stands. Nothing of the document changed for the answer.
    let door = w.find("Door").expect("the doorway has its door");
    let entity = w.entity(door).expect("the door is in the document");
    assert_eq!(entity.position, [0.0, 0.0, -3.0]);
    assert_eq!(entity.rotation_y_deg, 0.0);
    assert!(entity.door().is_some_and(|d| d.open));

    // Standing at the world's origin, the first place every scene asks from, seen by four
    // threats: the document and the simulation give the same places, and `open` makes a
    // difference to them (the same doorway with its door closed answers otherwise), so the
    // agreement is not a door that nothing meets.
    let (heights, sim) = started(&w, &bare).expect("the simulation takes the doorway");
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
    assert_eq!(
        document, running,
        "the document and the simulation do not answer the same where a door stands open"
    );
    let (closed, _) = doorway(Door::default(), ACROSS_X, Scale::ONE);
    let shut = cover::evaluate_world(&closed, heights.as_deref(), &bare, &ask);
    assert_ne!(
        document, shut,
        "a door standing open and the same door closed answer the same"
    );
    let best = document.first().expect("the document lists a place");
    let when_shut = shut
        .iter()
        .find(|c| c.point == best.point)
        .expect("the closed door's document lists the same place");
    println!(
        "the best place, the door standing open: {best:?}; the same place with it closed: {when_shut:?}"
    );
    // The best place stands beside the doorway, north of its west wall's end. Where the
    // panel stands open it hides the place from the threat in the north-west, and the
    // doorway lets the threats north and south of the world see it; closed, the panel across
    // the doorway hides it from the threat in the south, and the north-west threat sees it.
    // Both times the place is half hidden, by different threats.
    assert_eq!(best.protected_by, Some(door), "{best:?}");
    assert!(best.protection > 0.0 && best.protection < 1.0, "{best:?}");
    assert!(
        (best.point[0] - 0.15).abs() < 1e-9 && (best.point[2] + 3.75).abs() < 1e-9,
        "{best:?}"
    );
    assert!(
        when_shut.protection > 0.0 && when_shut.protection < 1.0,
        "{when_shut:?}"
    );
}
