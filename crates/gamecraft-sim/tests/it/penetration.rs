//! Projectiles against materials: a round goes through what its energy lets it, stops in what
//! it does not, and bounces off a surface it meets at a grazing angle; the events say what
//! happened; the same burst gives the same hash; a round that is not described for materials
//! and a surface that names none behave as every round and surface did before.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_sim::{Event, EventKind, Sim};
use gamecraft_world::{
    Component, EntityDraft, EntityId, Launcher, MadeOf, Material, Model, ModelBox, ModelCollider,
    Shape, ShapeKind, World,
};
use std::collections::BTreeMap;

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, with a steel tip (a penetrator of 0.6), no
/// spread.
fn m855() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: None,
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        ..Launcher::default()
    }
}

fn material(
    resistance_mpa: f64,
    hard: bool,
    ricochet_deg: f64,
    deflect_mrad_per_m: f64,
) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard,
        ricochet_deg,
        deflect_mrad_per_m,
        density_kg_m3: None,
        wear: None,
    }
}

/// The table of `docs/design/ballistics.md`, without the densities.
fn with_materials(w: &mut World) {
    for (name, m) in [
        ("drywall", material(270.0, false, 0.0, 300.0)),
        ("wood", material(60.0, false, 5.0, 400.0)),
        ("mud_brick", material(200.0, true, 15.0, 300.0)),
        ("concrete_block", material(450.0, true, 20.0, 250.0)),
        ("sheet_steel", material(5400.0, true, 20.0, 100.0)),
        ("earth", material(100.0, false, 20.0, 500.0)),
    ] {
        w.materials.insert(name.into(), m);
    }
}

/// A big flat world (1024 m) without wind, with the materials.
fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    with_materials(&mut w);
    w
}

/// A launcher on a post (not a character).
fn add_gun(w: &mut World, at: [f64; 3], launcher: Launcher) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A box of `size` centred horizontally on `position` (its base at the position's y), made of
/// `material` when it names one.
fn add_box(
    w: &mut World,
    name: &str,
    position: [f64; 3],
    size: [f64; 3],
    rotation_y_deg: f64,
    material: Option<&str>,
) -> EntityId {
    let mut components = vec![Component::Shape(Shape {
        kind: ShapeKind::Box,
        size,
        solid: true,
        ..Shape::default()
    })];
    if let Some(name) = material {
        components.push(Component::Material(MadeOf {
            material: name.into(),
        }));
    }
    w.add_entity(EntityDraft {
        name: name.into(),
        position,
        rotation_y_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone standing at `position`.
fn add_target(w: &mut World, position: [f64; 3]) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components: vec![
            Component::Character(gamecraft_world::Character::default()),
            Component::Health(gamecraft_world::Health::default()),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A wall `size` (thin in z) across the line of fire, its near face `range_m` north of the
/// origin.
fn add_wall(w: &mut World, range_m: f64, thickness_m: f64, material: Option<&str>) -> EntityId {
    let (height, width) = (3.0, 60.0);
    add_box(
        w,
        "Wall",
        [0.0, 0.0, -range_m - thickness_m / 2.0],
        [width, height, thickness_m],
        0.0,
        material,
    )
}

/// Fires one round north (yaw 0) from `gun` and steps until its flight ends: every event, in
/// order.
fn shoot(w: World, gun: EntityId, yaw_deg: f64, pitch_deg: f64) -> (Sim, Vec<Event>) {
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    let mut all = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    (sim, all)
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn one(events: &[Event], name: &str) -> EventKind {
    let found = of_kind(events, name);
    assert_eq!(found.len(), 1, "{name}: {:?}", names(events));
    found[0].kind.clone()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

#[test]
fn a_556_round_goes_through_drywall_keeps_most_of_its_speed_and_hits_what_is_behind() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    let wall = add_wall(&mut w, 10.0, 0.012, Some("drywall"));
    let target = add_target(&mut w, [0.0, 0.0, -20.0]);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    // It went in at the near face (10 m less half the board) and came out 12 mm later.
    let EventKind::Penetrate {
        target: through,
        point,
        exit,
        normal,
        material,
        thickness_m,
        entry_speed_mps,
        entry_energy_j,
        speed_mps,
        energy_j,
        ..
    } = one(&events, "penetrate")
    else {
        panic!()
    };
    assert_eq!(through, wall);
    // In at the near face (10 m) and out at the far one (12 mm further).
    assert!((point[2] + 10.0).abs() < 1e-4, "{point:?}");
    assert!((exit[2] + 10.012).abs() < 1e-4, "{exit:?}");
    assert_eq!(normal, [0.0, 0.0, 1.0]);
    assert_eq!(material.as_deref(), Some("drywall"));
    assert!((thickness_m - 0.012).abs() < 1e-4, "{thickness_m}");
    // At 10 m the round carries about 1660 J. The board costs 3.24 J/mm2 of its 65 per mm2 of
    // front: 95 % of the energy and 97.5 % of the speed are left.
    assert!(
        entry_energy_j > 1640.0 && entry_energy_j < 1690.0,
        "{entry_energy_j}"
    );
    let kept = energy_j / entry_energy_j;
    assert!(kept > 0.94 && kept < 0.96, "kept {kept}");
    assert!(
        speed_mps / entry_speed_mps > 0.97,
        "{} {entry_speed_mps}",
        speed_mps
    );
    assert!(speed_mps < entry_speed_mps);
    // And it hits the one behind the wall.
    let EventKind::Hit {
        target: hit,
        energy_j: at_target,
        material: hit_material,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert!(
        at_target > 0.9 * entry_energy_j,
        "{at_target} {entry_energy_j}"
    );
    assert_eq!(hit_material, None);
    assert_eq!(depth_m, None);
    assert_eq!(names(&events), ["penetrate", "hit"]);
    assert_eq!(sim.layers_crossed(), 1);
}

#[test]
fn a_round_goes_through_a_wall_tipped_towards_it_by_the_chord_it_cuts() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    // A board of drywall leaning back 20 degrees, its centre where the bore's line crosses it
    // 10 m north: the round cuts a chord of 12 mm over the cosine of 20 degrees.
    let tilt = gamecraft_math::Orientation {
        yaw_deg: 0.0,
        pitch_deg: 20.0,
        roll_deg: 0.0,
    };
    let centre = [0.0, 1.5, -10.0];
    let up_the_board = tilt.turn([0.0, 1.5, 0.0]);
    let position = [
        centre[0] - up_the_board[0],
        centre[1] - up_the_board[1],
        centre[2] - up_the_board[2],
    ];
    let wall = w
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position,
            pitch_deg: 20.0,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [60.0, 3.0, 0.012],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Material(MadeOf {
                    material: "drywall".into(),
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let target = add_target(&mut w, [0.0, 0.0, -20.0]);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Penetrate {
        target: through,
        point,
        exit,
        normal,
        thickness_m,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, wall);
    let chord = 0.012 / gamecraft_math::deg_to_rad(20.0).pcos();
    assert!(
        (thickness_m - chord).abs() < 2e-4,
        "{thickness_m} against {chord}"
    );
    // The face it met is the board's: its normal is the board's own, turned as the board is.
    let board_normal = tilt.turn([0.0, 0.0, 1.0]);
    let facing = if normal[2] * board_normal[2] >= 0.0 {
        1.0
    } else {
        -1.0
    };
    for a in 0..3 {
        assert!(
            (normal[a] - facing * board_normal[a]).abs() < 1e-9,
            "{normal:?} against {board_normal:?}"
        );
    }
    // In near the board's centre, out the chord further along the flight.
    assert!((point[2] + 10.0).abs() < 1e-2, "{point:?}");
    let along = [exit[0] - point[0], exit[1] - point[1], exit[2] - point[2]];
    let flown = (along[0] * along[0] + along[1] * along[1] + along[2] * along[2]).sqrt();
    assert!((flown - chord).abs() < 2e-4, "{flown} against {chord}");
    assert!(along[2] < 0.0, "{along:?}");
    // And it hits the one behind, as through an upright board.
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(names(&events), ["penetrate", "hit"]);
    assert_eq!(sim.layers_crossed(), 1);
}

#[test]
fn the_same_round_stops_in_a_concrete_block() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    let wall = add_wall(&mut w, 10.0, 0.2, Some("concrete_block"));
    let target = add_target(&mut w, [0.0, 0.0, -20.0]);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert!(
        of_kind(&events, "penetrate").is_empty(),
        "{:?}",
        names(&events)
    );
    let EventKind::Hit {
        target: hit,
        material,
        depth_m,
        point,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(wall));
    assert_eq!(material.as_deref(), Some("concrete_block"));
    // 39 J/mm2 against 450 MPa: it stops 8.7 cm into the 20 cm block, said from its near face.
    assert!(
        depth_m.is_some_and(|d| (d - 0.087).abs() < 0.004),
        "{depth_m:?}"
    );
    assert!((point[2] + 10.0).abs() < 1e-4, "{point:?}");
    assert!(
        sim.world()
            .entity(target)
            .unwrap()
            .health()
            .unwrap()
            .current
            == 100.0
    );
    assert_eq!(sim.layers_crossed(), 0);
}

#[test]
fn a_shallow_angle_on_sheet_steel_bounces_and_a_steep_one_goes_in() {
    // A long thin plate (1 mm) along x at z = -10, facing +Z; guns west of it shooting east.
    let setup = |to_the_plate_deg: f64| {
        let mut w = range();
        let plate = add_box(
            &mut w,
            "Plate",
            [0.0, 0.0, -10.0],
            [200.0, 3.0, 0.001],
            0.0,
            Some("sheet_steel"),
        );
        let (z, x) = (-10.0 + 1.0, -60.0);
        let gun = add_gun(&mut w, [x, 0.0, z], m855());
        // East is yaw 270; turning towards north (the plate) by the angle to it.
        let yaw = 270.0 + to_the_plate_deg;
        let (sim, events) = shoot(w, gun, yaw, 0.0);
        (sim, events, plate)
    };
    let (sim, events, plate) = setup(10.0);
    let EventKind::Ricochet {
        target,
        normal,
        material,
        entry_energy_j,
        energy_j,
        ..
    } = one(&events, "ricochet")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(target, Some(plate));
    assert_eq!(normal, [0.0, 0.0, 1.0]);
    assert_eq!(material.as_deref(), Some("sheet_steel"));
    // Along the plate whole, a fifth of the rest: 97 % of the energy.
    assert!(energy_j / entry_energy_j > 0.95 && energy_j / entry_energy_j < 0.99);
    assert!(
        of_kind(&events, "penetrate").is_empty(),
        "{:?}",
        names(&events)
    );
    assert_eq!(names(&events), ["ricochet", "hit"]);
    assert_eq!(sim.layers_crossed(), 0);
    // Steep: it goes in and comes out, 1.15 mm of path through 1 mm of steel.
    let (sim, events, _) = setup(60.0);
    let EventKind::Penetrate {
        thickness_m,
        material,
        entry_energy_j,
        energy_j,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(material.as_deref(), Some("sheet_steel"));
    assert!((thickness_m - 0.001155).abs() < 2e-5, "{thickness_m}");
    // 6.2 J/mm2 of 40: it keeps 84 %.
    assert!(energy_j / entry_energy_j > 0.82 && energy_j / entry_energy_j < 0.88);
    assert!(
        of_kind(&events, "ricochet").is_empty(),
        "{:?}",
        names(&events)
    );
    assert_eq!(sim.layers_crossed(), 1);
}

#[test]
fn the_events_carry_entry_exit_and_remaining_speed() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    add_wall(&mut w, 10.0, 0.012, Some("drywall"));
    add_target(&mut w, [0.0, 0.0, -20.0]);
    let (_, events) = shoot(w, gun, 0.0, 0.0);
    let json: Vec<serde_json::Value> = events
        .iter()
        .map(|e| serde_json::to_value(e).unwrap())
        .collect();
    assert_eq!(json[0]["event"], "penetrate");
    for key in [
        "tick",
        "projectile",
        "shooter",
        "target",
        "point",
        "exit",
        "normal",
        "material",
        "thickness_m",
        "entry_speed_mps",
        "entry_energy_j",
        "speed_mps",
        "energy_j",
    ] {
        assert!(json[0].get(key).is_some(), "{key}: {}", json[0]);
    }
    assert_ne!(json[0]["point"], json[0]["exit"]);
    // A hit on a character reads as it always did: no material, no depth.
    let hit = &json[1];
    assert_eq!(hit["event"], "hit");
    let mut keys: Vec<&str> = hit
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "energy_j",
            "event",
            "normal",
            "point",
            "projectile",
            "shooter",
            "speed_mps",
            "target",
            "tick"
        ]
    );
}

#[test]
fn a_round_without_a_diameter_stops_at_any_wall_and_one_without_a_material_too() {
    let mut w = range();
    let plain = Launcher {
        diameter_mm: None,
        ..m855()
    };
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], plain);
    let wall = add_wall(&mut w, 10.0, 0.012, Some("drywall"));
    add_target(&mut w, [0.0, 0.0, -20.0]);
    let (_, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        target, material, ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(target, Some(wall));
    assert_eq!(material.as_deref(), Some("drywall"));

    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    let wall = add_wall(&mut w, 10.0, 0.012, None);
    add_target(&mut w, [0.0, 0.0, -20.0]);
    let (_, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        target, material, ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(target, Some(wall));
    assert_eq!(material, None);
    assert_eq!(names(&events), ["hit"]);

    // A name the world does not have stops the round as well, and the event says the name.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    let wall = add_box(
        &mut w,
        "House",
        [0.0, 0.0, -10.0],
        [4.0, 3.0, 0.2],
        0.0,
        None,
    );
    w.entity_mut(wall).unwrap().components = vec![Component::Model(Model {
        collider: ModelCollider::Mesh,
        ..Model::of("models/house.glb")
    })];
    w.set_model_parts(
        BTreeMap::from([(
            "models/house.glb".to_string(),
            vec![ModelBox {
                center: [0.0, 1.5, 0.0],
                half: [2.0, 1.5, 0.1],
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            }],
        )]),
        BTreeMap::from([(
            "models/house.glb".to_string(),
            vec![Some("mud_brik".into())],
        )]),
    );
    w.validate().unwrap();
    let (_, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit { material, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(material.as_deref(), Some("mud_brik"));
}

#[test]
fn the_parts_of_a_model_are_made_of_what_their_nodes_say_else_of_the_entity() {
    let mut w = range();
    let gun = add_gun(&mut w, [-1.0, 0.0, 0.0], m855());
    // A house of concrete block whose doorway is closed by a wooden door: one entity, two parts.
    let house = w
        .add_entity(EntityDraft {
            name: "House".into(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Model(Model {
                    collider: ModelCollider::Mesh,
                    ..Model::of("models/house.glb")
                }),
                Component::Material(MadeOf {
                    material: "concrete_block".into(),
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    w.set_model_parts(
        BTreeMap::from([(
            "models/house.glb".to_string(),
            vec![
                ModelBox {
                    center: [-1.0, 1.5, 0.0],
                    half: [1.0, 1.5, 0.1],
                    yaw_deg: 0.0,
                    pitch_deg: 0.0,
                    roll_deg: 0.0,
                },
                ModelBox {
                    center: [1.0, 1.5, 0.0],
                    half: [1.0, 1.5, 0.1],
                    yaw_deg: 0.0,
                    pitch_deg: 0.0,
                    roll_deg: 0.0,
                },
            ],
        )]),
        BTreeMap::from([(
            "models/house.glb".to_string(),
            vec![None, Some("wood".into())],
        )]),
    );
    w.validate().unwrap();
    // Through the wall of concrete block (20 cm, hard): the round stops.
    let (_, events) = shoot(w.clone(), gun, 0.0, 0.0);
    let EventKind::Hit {
        target, material, ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(target, Some(house));
    assert_eq!(material.as_deref(), Some("concrete_block"));
    // Through the door (wood, 20 cm: 12 J/mm2 of 65): it goes through.
    let gun2 = add_gun(&mut w, [1.0, 0.0, 0.0], m855());
    let (_, events) = shoot(w, gun2, 0.0, 0.0);
    let EventKind::Penetrate { material, .. } = one(&events, "penetrate") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(material.as_deref(), Some("wood"));
}

#[test]
fn nineteen_panels_of_drywall_do_not_stop_it() {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    // Nine interior walls, two boards each, 89 mm apart: the test a magazine ran.
    for i in 0..19 {
        add_wall(&mut w, 10.0 + 0.089 * f64::from(i), 0.012, Some("drywall"));
    }
    let target = add_target(&mut w, [0.0, 0.0, -20.0]);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(
        of_kind(&events, "penetrate").len(),
        19,
        "{:?}",
        names(&events)
    );
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(sim.layers_crossed(), 19);
    // Each board takes the same 83 J whatever the round's speed: after nineteen about 100 J is
    // left, and the round is still going, as in the test a magazine ran.
    let penetrations = of_kind(&events, "penetrate");
    let last = penetrations.last().unwrap();
    let EventKind::Penetrate {
        energy_j,
        exit,
        entry_energy_j,
        ..
    } = &last.kind
    else {
        panic!()
    };
    let (energy_j, entry_energy_j) = (*energy_j, *entry_energy_j);
    assert!(energy_j > 60.0 && energy_j < 150.0, "{energy_j}");
    // Every board cost the round the same energy.
    let first = penetrations[0];
    let EventKind::Penetrate {
        energy_j: first_out,
        entry_energy_j: first_in,
        ..
    } = &first.kind
    else {
        panic!()
    };
    let (first_out, first_in) = (*first_out, *first_in);
    assert!(
        (first_in - first_out - 82.7).abs() < 0.6,
        "{} {first_out}",
        first_in
    );
    assert!(entry_energy_j - energy_j > 80.0 && entry_energy_j - energy_j < 86.0);
    assert!((exit[2] + 11.614).abs() < 0.02, "{exit:?}");
}

#[test]
fn the_ground_stops_a_round_names_its_material_and_bounces_one_off_at_a_grazing_angle() {
    let steep = {
        let mut w = range();
        w.terrain.as_mut().unwrap().material = Some("earth".into());
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
        shoot(w, gun, 0.0, -30.0).1
    };
    let EventKind::Hit {
        target,
        material,
        depth_m,
        ..
    } = one(&steep, "hit")
    else {
        panic!("{:?}", names(&steep))
    };
    assert_eq!(target, None);
    assert_eq!(material.as_deref(), Some("earth"));
    assert_eq!(depth_m, None);
    assert!(of_kind(&steep, "ricochet").is_empty());

    // Five degrees down into ground that bounces a round below 20 degrees: it skips off and,
    // its scatter never turning it back into the ground, flies on over the terrain's edge:
    // its flight ends without a hit, and no round is left.
    let (sim, grazing) = {
        let mut w = range();
        w.terrain.as_mut().unwrap().material = Some("earth".into());
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
        shoot(w, gun, 0.0, -5.0)
    };
    let EventKind::Ricochet {
        target,
        material,
        normal,
        direction,
        ..
    } = grazing[0].kind.clone()
    else {
        panic!("{:?}", names(&grazing))
    };
    assert_eq!(target, None);
    assert_eq!(material.as_deref(), Some("earth"));
    assert_eq!(normal, [0.0, 1.0, 0.0]);
    // The way it flies on: a unit vector, on over the ground (north, as it came) and off the
    // surface, turned by no more than its scatter from the mirror of its way in.
    let length = direction.iter().map(|c| c * c).sum::<f64>().sqrt();
    assert!((length - 1.0).abs() < 1e-9, "{direction:?}");
    assert!(direction[2] < -0.99 && direction[1] > 0.0, "{direction:?}");
    let (across, up) = (direction[0], direction[1] - 0.0174);
    let scatter = across.phypot(up).patan2(direction[2].abs());
    assert!(scatter < 0.05, "{direction:?}: {scatter}");
    assert!(
        grazing.iter().all(|e| e.kind.name() == "ricochet"),
        "{:?}",
        names(&grazing)
    );
    assert!(
        sim.projectiles().is_empty(),
        "{:?} {:?} {:?}",
        names(&grazing),
        grazing
            .iter()
            .map(|e| serde_json::to_value(&e.kind).unwrap())
            .collect::<Vec<_>>(),
        sim.projectiles()
    );

    // Ground that names no material stops every round, at any angle.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    let (sim, events) = shoot(w, gun, 0.0, -5.0);
    assert_eq!(names(&events), ["hit"]);
    assert!(sim.projectiles().is_empty());
}

#[test]
fn a_burst_through_a_wall_gives_the_same_hash_twice_and_counts_its_layers() {
    let play = || {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
        add_wall(&mut w, 10.0, 0.012, Some("drywall"));
        add_wall(&mut w, 14.0, 0.2, Some("wood"));
        add_target(&mut w, [0.0, 0.0, -20.0]);
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        for i in 0..30 {
            if sim
                .fire(gun, Some(0.3 * f64::from(i % 3) - 0.3), Some(0.1))
                .is_ok()
            {
                // Every shot goes when the launcher is ready: one every 6 ticks.
            }
            sim.step(1);
            hashes.push(sim.state_hash());
            sim.take_events();
        }
        (hashes, sim.layers_crossed())
    };
    let (first, layers) = play();
    let (second, layers_again) = play();
    assert_eq!(first, second);
    assert_eq!(layers, layers_again);
    assert!(layers > 5, "{layers}");
}

#[test]
fn nothing_loops_inside_a_stack_of_layers() {
    // Boards 1 mm thick and 5 mm apart, so thin that a substep's flight crosses more than a
    // round may meet: the 129th stops it, and its flight ends there.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    for i in 0..400 {
        add_wall(&mut w, 10.0 + 0.005 * f64::from(i), 0.001, Some("drywall"));
    }
    let start = std::time::Instant::now();
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        material,
        point,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{}", events.len())
    };
    assert_eq!(material.as_deref(), Some("drywall"));
    assert!((point[2] + 10.64).abs() < 0.02, "{point:?}");
    // Each board costs 6.9 J: 128 of them use up 882 J, so the bound comes first, not the
    // energy.
    assert_eq!(depth_m, None);
    assert_eq!(sim.layers_crossed(), 128);
    assert!(sim.projectiles().is_empty());
    assert!(start.elapsed().as_secs() < 60);

    // Boards thick enough to use up its energy first: it stops inside one, and is said how deep.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    for i in 0..400 {
        add_wall(&mut w, 10.0 + 0.005 * f64::from(i), 0.002, Some("drywall"));
    }
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        material,
        point,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{}", events.len())
    };
    assert_eq!(material.as_deref(), Some("drywall"));
    assert!(point[2] < -9.9 && point[2] > -12.2, "{point:?}");
    assert!(depth_m.is_some_and(|d| d <= 0.002), "{depth_m:?}");
    assert!(sim.layers_crossed() < 128);
}

#[test]
fn a_round_fired_from_inside_a_wall_goes_out_through_the_rest_of_it() {
    // The muzzle is inside the board: the round starts inside the solid, so it does not bounce
    // off anything, and pays only for the 6 mm still ahead of it.
    let mut w = range();
    add_wall(&mut w, 10.0, 0.012, Some("drywall"));
    let wall_center = w.entities().next().unwrap().position;
    let gun = add_gun(&mut w, [0.0, 0.0, wall_center[2]], m855());
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Penetrate {
        thickness_m,
        point,
        normal,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert!((thickness_m - 0.006).abs() < 1e-6, "{thickness_m}");
    assert!(
        (point[2] - wall_center[2]).abs() < 1e-9 && point[1] == 1.5,
        "{point:?}"
    );
    // The normal of a hit where the round starts points back along its path.
    assert!(normal[2] > 0.999999 && normal[1].abs() < 1e-4, "{normal:?}");
    assert_eq!(sim.layers_crossed(), 1);
    // It flies on and ends in the ground far away, after its longest flight or at the terrain's
    // edge: no second surface here.
    assert!(of_kind(&events, "ricochet").is_empty());
}

#[test]
fn a_character_stops_a_round_whatever_it_is_made_of() {
    // Bodies are not materials (step 3): the round ends there, as it always did.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    let first = add_target(&mut w, [0.0, 0.0, -5.0]);
    w.entity_mut(first)
        .unwrap()
        .set_component(Component::Material(MadeOf {
            material: "drywall".into(),
        }));
    let second = add_target(&mut w, [0.0, 0.0, -6.0]);
    let (_, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit { target, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(target, Some(first));
    assert_ne!(target, Some(second));
}

#[test]
fn a_round_meets_at_most_256_surfaces_in_its_flight() {
    // Boards of paper, 1 mm thick and 17 mm apart: 112 a substep, under the bound per substep,
    // and 0.03 J each, so neither the substep nor the energy ends it first.
    let mut w = range();
    w.materials
        .insert("paper".into(), material(1.0, false, 0.0, 0.0));
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855());
    for i in 0..300 {
        add_wall(&mut w, 10.0 + 0.017 * f64::from(i), 0.001, Some("paper"));
    }
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(of_kind(&events, "penetrate").len(), 256, "{}", events.len());
    let EventKind::Hit { point, depth_m, .. } = one(&events, "hit") else {
        panic!("{}", events.len())
    };
    // The 257th board, in the third substep of its flight.
    assert!((point[2] + 10.0 + 0.017 * 256.0).abs() < 0.02, "{point:?}");
    assert_eq!(depth_m, None);
    assert_eq!(sim.layers_crossed(), 256);
}
