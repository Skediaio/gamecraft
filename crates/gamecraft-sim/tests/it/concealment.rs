//! Vegetation hides, movement shows (`docs/design/ballistics.md`, *Perception*): a bush hides
//! a character from afar and hides little of what it sees outward; a moving target is seen
//! farther than a still one; a prone character in grass is seen less than one standing; a
//! shot reveals its shooter for a while; the visibility is the same in two sessions; and none
//! of it is in the state hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{settle, walk};
use gamecraft_math::Portable;
use gamecraft_sim::perception::{
    MOTION_RANGE_FACTOR, REVEAL_RANGE_M, REVEAL_S, REVEAL_TICKS, effective_range_m, visibility_m,
};
use gamecraft_sim::vegetation::{OWN_CROWN_FREE_M, visibility};
use gamecraft_sim::{DT, Input, PlantSpecies, Sim, Stance};
use gamecraft_world::{
    Behaviour, Character, Component, EntityDraft, EntityId, Launcher, Plant, Shape, ShapeKind,
    Terrain, TerrainSource, World,
};

/// The species of these tests: a bush 3 m wide and tall whose leaves are 4 per metre, a tuft
/// of grass 1 m wide and 0.8 m tall (2 per metre), and an oak whose crown starts at 3 m. The
/// bush and the oak drop their leaves in winter; the grass keeps its blades.
fn species() -> Arc<BTreeMap<String, PlantSpecies>> {
    let table = [
        ("bush", [3.0, 3.0], 0.0, 4.0, true),
        ("grass", [1.0, 0.8], 0.0, 2.0, false),
        ("oak", [10.0, 12.0], 3.0, 1.0, true),
    ];
    Arc::new(
        table
            .iter()
            .map(|(id, size_m, crown_base_m, density_per_m, deciduous)| {
                (
                    id.to_string(),
                    PlantSpecies {
                        size_m: *size_m,
                        crown_base_m: *crown_base_m,
                        trunk_radius_m: None,
                        density_per_m: *density_per_m,
                        deciduous: *deciduous,
                        hedge: false,
                    },
                )
            })
            .collect(),
    )
}

/// A flat field of `size_m` square at height 0, by day.
fn field(size_m: f64) -> World {
    let mut world = World::new("field", 7);
    world.terrain = Some(Terrain {
        size_m,
        cell_m: size_m / 64.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world
}

fn add(
    world: &mut World,
    name: &str,
    position: [f64; 3],
    yaw_deg: f64,
    components: Vec<Component>,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg: yaw_deg,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A default character facing `yaw_deg` (counter-clockwise from north; -90 is east).
fn character_at(world: &mut World, name: &str, position: [f64; 3], yaw_deg: f64) -> EntityId {
    add(
        world,
        name,
        position,
        yaw_deg,
        vec![Component::Character(Character::default())],
    )
}

fn plant(world: &mut World, name: &str, position: [f64; 3], species: &str) -> EntityId {
    add(
        world,
        name,
        position,
        0.0,
        vec![Component::Plant(Plant {
            species: species.into(),
            seed: 0,
            growth: 1.0,
            leaf_density_per_m: None,
            felled: None,
        })],
    )
}

fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.5,
        magazine: 30,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: None,
        penetrator: 1.0,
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

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A bush at the origin, a character half a metre inside its eastern edge facing east, and an
/// enemy `enemy_x` metres to the east facing west: a simulation that settled, with the species
/// handed over.
fn in_a_bush(enemy_x: f64) -> (Sim, EntityId, EntityId) {
    let mut world = field(300.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let hider = character_at(&mut world, "Hider", [1.0, 0.0, 0.0], -90.0);
    let enemy = character_at(&mut world, "Enemy", [enemy_x, 0.0, 0.0], 90.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    (sim, hider, enemy)
}

/// The visibility left on a line at height `y` from the east into the bush of these tests (an
/// ellipsoid 3 m wide and tall, its centre 1.5 m up, 4 per metre) to a character 0.5 m
/// inside its edge at x = 1: the closed form, for the eye line and the chest line.
fn left_at(y: f64) -> f64 {
    left_at_density(y, 4.0)
}

/// [`left_at`] for leaves of `density` per metre: the plant's own, or its species' thinned by
/// the season.
fn left_at_density(y: f64, density: f64) -> f64 {
    let across = ((y - 1.5) / 1.5) * ((y - 1.5) / 1.5);
    let edge = 1.5 * (1.0 - across).sqrt();
    (-(density * (edge - 1.0))).pexp()
}

/// A world with the bush of `in_a_bush` whose leaves are out (`leaf_fraction`), or in full
/// leaf when `None`.
fn bush_world(leaf_fraction: Option<f64>) -> World {
    let mut world = field(300.0);
    world.environment.leaf_fraction = leaf_fraction;
    plant(&mut world, "Bush", [0.0; 3], "bush");
    character_at(&mut world, "Hider", [1.0, 0.0, 0.0], -90.0);
    character_at(&mut world, "Enemy", [81.0, 0.0, 0.0], 90.0);
    world
}

#[test]
fn a_character_in_a_bush_sees_out_and_is_seen_only_near() {
    let (sim, hider, enemy) = in_a_bush(81.0);
    // Half a metre of leaves on the way in (a little less at eye and chest height): about
    // exp(-4 * 0.5) of the range is left, 40 m of 300.
    let left = left_at(1.65).max(left_at(1.17));
    assert!((left - (-2.0f64).pexp()).abs() < 0.03, "{left}");
    // The chest line slopes a little over 80 m: the closed form holds to a thousandth.
    let v = sim.visibility(enemy, hider).unwrap();
    assert!((v - left).abs() < 1e-3, "{v} vs {left}");
    assert_eq!(
        sim.visibility(hider, enemy),
        Some(1.0),
        "its own bush hides nothing of what it sees outward"
    );
    assert!(
        sim.sees(hider, enemy),
        "the character in the bush sees the enemy 80 m away"
    );
    assert!(
        !sim.sees(enemy, hider),
        "the enemy does not see it at 80 m: only within {:.1} m",
        300.0 * left
    );
    // Near: within the share of the range the bush leaves; beyond it: not.
    let (mut near_sim, hider, enemy) = in_a_bush(1.0 + 300.0 * left - 1.0);
    assert!(near_sim.sees(enemy, hider), "seen near");
    let (mut far_sim, hider, enemy) = in_a_bush(1.0 + 300.0 * left + 1.0);
    assert!(!far_sim.sees(enemy, hider), "not seen beyond");
    // The same character outside the bush is seen at 80 m.
    let mut world = field(300.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let hider = character_at(&mut world, "Hider", [3.0, 0.0, 0.0], -90.0);
    let enemy = character_at(&mut world, "Enemy", [83.0, 0.0, 0.0], 90.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    assert_eq!(sim.visibility(enemy, hider), Some(1.0));
    assert!(sim.sees(enemy, hider), "outside the bush it is seen");
    let _ = (&mut near_sim, &mut far_sim);
}

/// A plant with a density of its own and a crown out of leaf hide less
/// (`docs/design/ballistics.md`, *Cover in vegetation*): the visibility is the closed form with
/// the plant's density, and with the species' thinned to a tenth once the leaves are gone; the
/// character in the bush is then seen from where it was hidden.
#[test]
fn a_sparse_bush_and_a_bare_bush_hide_less() {
    // The bush says 1 per metre for itself: a character half a metre inside it is seen at 80 m.
    let mut world = field(300.0);
    add(
        &mut world,
        "Sparse",
        [0.0; 3],
        0.0,
        vec![Component::Plant(Plant {
            species: "bush".into(),
            seed: 0,
            growth: 1.0,
            leaf_density_per_m: Some(1.0),
            felled: None,
        })],
    );
    let hider = character_at(&mut world, "Hider", [1.0, 0.0, 0.0], -90.0);
    let enemy = character_at(&mut world, "Enemy", [81.0, 0.0, 0.0], 90.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    // Half a metre of leaves at its edge, a little less where the crown curves: 0.63.
    let left = left_at_density(1.65, 1.0).max(left_at_density(1.17, 1.0));
    assert!((0.62..0.64).contains(&left), "{left}");
    let v = sim.visibility(enemy, hider).unwrap();
    assert!((v - left).abs() < 1e-3, "{v} vs {left}");
    assert!(
        sim.sees(enemy, hider),
        "seen at 80 m through the sparse bush"
    );
    assert_eq!(
        sim.visibility(hider, enemy),
        Some(1.0),
        "its own sparse bush hides nothing of what it sees outward"
    );
    // The species' bush, in leaf: hidden at 80 m. Out of leaf: a tenth of 4 per metre, seen.
    let mut hidden = Sim::new(bush_world(None)).unwrap();
    hidden.set_plant_species(species());
    settle(&mut hidden);
    let hider = hidden
        .world()
        .entities()
        .find(|e| e.name == "Hider")
        .map(|e| e.id)
        .unwrap();
    let enemy = hidden
        .world()
        .entities()
        .find(|e| e.name == "Enemy")
        .map(|e| e.id)
        .unwrap();
    assert!(!hidden.sees(enemy, hider));
    for (leaves, density) in [(0.0, 0.4), (0.5, 2.2), (1.0, 4.0)] {
        let mut sim = Sim::new(bush_world(Some(leaves))).unwrap();
        sim.set_plant_species(species());
        settle(&mut sim);
        let left = left_at_density(1.65, density).max(left_at_density(1.17, density));
        let v = sim.visibility(enemy, hider).unwrap();
        assert!((v - left).abs() < 1e-3, "{leaves}: {v} vs {left}");
        assert_eq!(sim.sees(enemy, hider), leaves < 1.0, "{leaves}");
    }
    // The share is a field of the document: the same season plays to the same hash, and a
    // world in leaf is another document, with another static hash (as at another time of
    // day). What the share does to a line of sight is hashed by nothing of its own.
    let mut bare = Sim::new(bush_world(Some(0.0))).unwrap();
    let mut bare_again = Sim::new(bush_world(Some(0.0))).unwrap();
    let mut leafed = Sim::new(bush_world(None)).unwrap();
    for sim in [&mut bare, &mut bare_again, &mut leafed] {
        sim.set_plant_species(species());
        settle(sim);
        sim.step(30);
    }
    assert_eq!(bare.state_hash(), bare_again.state_hash());
    assert_ne!(bare.state_hash(), leafed.state_hash());
}

#[test]
fn a_moving_target_is_seen_farther_than_a_still_one() {
    // A seer with a range of 100 m, and a blue target 140 m to its north: seen when it walks
    // (1.5 times as far), not when it stands. At 190 m: seen running (twice as far), not
    // walking.
    let seen = |distance_m: f64, input: Input| {
        let mut world = field(500.0);
        let seer = add(
            &mut world,
            "Seer",
            [0.0, 0.0, 0.0],
            0.0,
            vec![
                Component::Character(Character::default()),
                Component::Behaviour(Behaviour {
                    mode: gamecraft_world::BehaviourMode::Idle,
                    team: "red".into(),
                    view_range_m: 100.0,
                    ..Behaviour::default()
                }),
            ],
        );
        let target = character_at(&mut world, "Target", [0.0, 0.0, -distance_m], 180.0);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        assert!(!sim.sees(seer, target), "still at {distance_m} m: not seen");
        sim.set_input(target, input).unwrap();
        sim.step(1);
        sim.sees(seer, target)
    };
    assert!((1.0 + MOTION_RANGE_FACTOR - 1.5).abs() < 1e-12);
    assert!(!seen(140.0, Input::default()), "standing still");
    assert!(seen(140.0, walk(180.0)), "walking: 1.5 times as far");
    assert!(!seen(190.0, walk(180.0)), "walking at 190 m: beyond 150 m");
    assert!(
        seen(
            190.0,
            Input {
                run: true,
                ..walk(180.0)
            }
        ),
        "running: twice as far"
    );
    assert!(
        !seen(
            210.0,
            Input {
                run: true,
                ..walk(180.0)
            }
        ),
        "never more than twice"
    );
}

#[test]
fn a_shot_reveals_the_shooter_for_two_seconds_within_the_range() {
    // A shooter with a rifle half a metre inside a bush, enemies 100 m east (out of the
    // bush's near range, 40.6 m), 200 m and 301 m.
    let mut world = field(1000.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let shooter = add(
        &mut world,
        "Shooter",
        [1.0, 0.0, 0.0],
        -90.0,
        vec![
            Component::Character(Character::default()),
            Component::Launcher(rifle()),
        ],
    );
    let near_enemy = character_at(&mut world, "Near", [101.0, 0.0, 5.0], 90.0);
    let far_enemy = character_at(&mut world, "Far", [201.0, 0.0, 5.0], 90.0);
    let out_of_range = character_at(&mut world, "Too far", [302.0, 0.0, 5.0], 90.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    assert!(!sim.sees(near_enemy, shooter), "hidden before the shot");
    assert!(!sim.sees(far_enemy, shooter));
    assert!(!sim.is_revealed(shooter));
    assert_eq!(REVEAL_RANGE_M, 300.0);
    assert_eq!(REVEAL_TICKS as f64, REVEAL_S / DT, "two seconds");
    sim.fire(shooter, Some(-90.0), None).unwrap();
    assert!(sim.is_revealed(shooter));
    assert!(
        sim.sees(near_enemy, shooter),
        "the flash shows the shooter at 100 m"
    );
    assert!(sim.sees(far_enemy, shooter), "and at 200 m");
    assert!(
        !sim.sees(out_of_range, shooter),
        "not beyond the stated range"
    );
    // For the stated time, then no more.
    sim.step(REVEAL_TICKS as u32 - 1);
    assert!(
        sim.is_revealed(shooter),
        "still revealed a tick before the end"
    );
    assert!(sim.sees(near_enemy, shooter));
    sim.step(2);
    assert!(!sim.is_revealed(shooter), "the reveal has ended");
    assert!(
        !sim.sees(near_enemy, shooter),
        "hidden again behind its leaves"
    );
    // A wall in between: the flash is not seen through it, revealed or not.
    let mut next = sim.world().clone();
    add(
        &mut next,
        "Wall",
        [50.0, 0.0, 0.0],
        0.0,
        vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.0, 4.0, 40.0],
            color: [0.5; 3],
            solid: true,
            ..Shape::default()
        })],
    );
    sim.replace_world(next).unwrap();
    sim.fire(shooter, Some(-90.0), None).unwrap();
    assert!(sim.is_revealed(shooter));
    assert!(!sim.sees(near_enemy, shooter), "the wall is in the way");
    // At night the range is 45 m, but a flash is seen as far as the air is clear: 100 m.
    let mut world = field(1000.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let shooter = add(
        &mut world,
        "Shooter",
        [1.0, 0.0, 0.0],
        -90.0,
        vec![
            Component::Character(Character::default()),
            Component::Launcher(rifle()),
        ],
    );
    let enemy = character_at(&mut world, "Enemy", [101.0, 0.0, 5.0], 90.0);
    world.environment.time_of_day_h = 0.0;
    let range = effective_range_m(&world.environment, 300.0);
    assert!(range < 50.0, "night: {range}");
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    assert!(!sim.sees(enemy, shooter));
    sim.fire(shooter, Some(-90.0), None).unwrap();
    assert!(sim.sees(enemy, shooter), "the flash at 100 m at night");
    // In a mist of 0.8 the air shows 187 m: a flash at 200 m is not seen, one at 100 m is.
    let mut next = sim.world().clone();
    next.entity_mut(enemy).unwrap().position = [201.0, 0.0, 5.0];
    sim.replace_world(next).unwrap();
    assert!(sim.is_revealed(shooter));
    assert!(
        sim.sees(enemy, shooter),
        "a flash at 200 m in clear air at night"
    );
    let mut next = sim.world().clone();
    next.environment.mist = 0.8;
    sim.replace_world(next).unwrap();
    let air = visibility_m(&sim.world().environment);
    assert!((air - 187.5).abs() < 1e-9, "{air}");
    assert!(sim.is_revealed(shooter), "still within the two seconds");
    assert!(
        !sim.sees(enemy, shooter),
        "in the mist: beyond what the air shows"
    );
}

#[test]
fn a_prone_character_in_grass_is_seen_less_than_one_standing() {
    // Tufts of grass 0.7 m apart over the ground round a character; an enemy 100 m north.
    let mut world = field(300.0);
    for x in [-1.05, -0.35, 0.35, 1.05] {
        for z in [-2.8, -2.1, -1.4, -0.7, 0.0, 0.7, 1.4] {
            plant(&mut world, "Grass", [x, 0.0, z], "grass");
        }
    }
    let target = character_at(&mut world, "Target", [0.0, 0.0, 0.0], 0.0);
    let enemy = character_at(&mut world, "Enemy", [0.0, 0.0, -100.0], 180.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    // Standing: the eyes and the chest are above the grass.
    assert_eq!(sim.visibility(enemy, target), Some(1.0));
    assert!(sim.sees(enemy, target), "standing in grass, seen at 100 m");
    // Prone: the body lies in the grass.
    sim.set_input(
        target,
        Input {
            stance: Stance::Prone,
            stance_height: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(150);
    assert_eq!(sim.posture(target).unwrap().stance(), Stance::Prone);
    let left = sim.visibility(enemy, target).unwrap();
    assert!(left < 0.1, "the grass hides the lying body: {left}");
    assert!(!sim.sees(enemy, target), "prone in grass, not at 100 m");
    // Seen near, within what the grass leaves.
    let mut next = sim.world().clone();
    next.entity_mut(enemy).unwrap().position = [0.0, 0.0, -5.0];
    sim.replace_world(next).unwrap();
    assert!(sim.sees(enemy, target), "prone in grass, seen at 5 m");
    // On bare ground the posture alone hides nothing.
    let mut bare = field(300.0);
    let target = character_at(&mut bare, "Target", [0.0, 0.0, 0.0], 0.0);
    let enemy = character_at(&mut bare, "Enemy", [0.0, 0.0, -100.0], 180.0);
    let mut sim = Sim::new(bare).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    sim.set_input(
        target,
        Input {
            stance: Stance::Prone,
            stance_height: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(150);
    assert_eq!(sim.visibility(enemy, target), Some(1.0));
    assert!(
        sim.sees(enemy, target),
        "prone on bare ground, seen at 100 m"
    );
}

#[test]
fn the_first_metre_inside_the_seer_s_own_crown_is_free_and_only_there() {
    let mut world = field(300.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let table = species();
    assert_eq!(OWN_CROWN_FREE_M, 1.0);
    // Inside, to a point past the far edge: the half metre beyond the first counts.
    let v = visibility(&world, None, &table, [0.0, 1.5, 0.0], [2.0, 1.5, 0.0]);
    assert!(near(v, (-2.0f64).pexp()), "{v}");
    // Just outside, through the whole bush: 3 m of leaves.
    let v = visibility(&world, None, &table, [2.5, 1.5, 0.0], [-2.5, 1.5, 0.0]);
    assert!(near(v, (-12.0f64).pexp()), "{v}");
    // The eye in a bush does not make the leaves of another bush free.
    let mut two = field(300.0);
    plant(&mut two, "Bush", [0.0; 3], "bush");
    plant(&mut two, "Bush 2", [5.0, 0.0, 0.0], "bush");
    let v = visibility(&two, None, &table, [0.0, 1.5, 0.0], [10.0, 1.5, 0.0]);
    // The first metre free of its own (the half metre from there to the edge counts), then
    // 3 m of the next.
    assert!(near(v, (-(2.0 + 12.0)).pexp()), "{v}");
}

#[test]
fn the_visibility_is_the_same_in_two_sessions_and_through_the_index() {
    let run = || {
        let mut world = field(300.0);
        plant(&mut world, "Bush", [0.0; 3], "bush");
        plant(&mut world, "Oak", [20.0, 0.0, -30.0], "oak");
        let a = character_at(&mut world, "A", [1.0, 0.0, 0.0], 0.0);
        let b = add(
            &mut world,
            "B",
            [-60.0, 0.0, 40.0],
            90.0,
            vec![
                Component::Character(Character::default()),
                Component::Launcher(rifle()),
            ],
        );
        let mut sim = Sim::new(world).unwrap();
        sim.set_plant_species(species());
        settle(&mut sim);
        sim.set_input(b, walk(90.0)).unwrap();
        sim.step(90);
        sim.fire(b, Some(-45.0), None).unwrap();
        sim.step(30);
        (sim, a, b)
    };
    let (first, a, b) = run();
    let (second, a2, b2) = run();
    assert_eq!(first.state_hash(), second.state_hash());
    assert_eq!(first.visibility(a, b), second.visibility(a2, b2));
    assert_eq!(first.visibility(b, a), second.visibility(b2, a2));
    assert_eq!(first.sees(a, b), second.sees(a2, b2));
    assert_eq!(first.is_revealed(b), second.is_revealed(b2));
    assert!(first.is_revealed(b));
    let v = first.visibility(a, b).unwrap();
    assert!(v > 0.0 && v < 1.0, "leaves on the way: {v}");
    // Through the index and over every entity: the same bits.
    let world = first.world();
    let table = species();
    let eye = first.eye(a).unwrap();
    let to = first.eye(b).unwrap();
    assert_eq!(
        visibility(world, Some(first.index()), &table, eye, to),
        visibility(world, None, &table, eye, to)
    );
}

#[test]
fn plants_are_in_no_hash_and_a_simulation_without_species_sees_through_them() {
    let mut world = field(300.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let hider = character_at(&mut world, "Hider", [1.0, 0.0, 0.0], -90.0);
    let enemy = character_at(&mut world, "Enemy", [81.0, 0.0, 0.0], 90.0);
    let mut blind = Sim::new(world.clone()).unwrap();
    let mut seeing = Sim::new(world).unwrap();
    seeing.set_plant_species(species());
    assert_eq!(blind.state_hash(), seeing.state_hash());
    settle(&mut blind);
    settle(&mut seeing);
    // Without the species handed over a simulation sees through every plant.
    assert!(blind.sees(enemy, hider));
    assert!(!seeing.sees(enemy, hider));
    // Handing them over moves no hash, and neither do the steps that follow.
    let hash = seeing.state_hash();
    seeing.set_plant_species(species());
    assert_eq!(seeing.state_hash(), hash);
    blind.set_input(hider, walk(-90.0)).unwrap();
    seeing.set_input(hider, walk(-90.0)).unwrap();
    for _ in 0..120 {
        blind.step(1);
        seeing.step(1);
    }
    assert_eq!(blind.state_hash(), seeing.state_hash());
}

#[test]
fn a_simulation_born_with_its_species_hides_from_the_start_and_keeps_its_plants() {
    let mut world = field(300.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let hider = character_at(&mut world, "Hider", [1.0, 0.0, 0.0], -90.0);
    let enemy = character_at(&mut world, "Enemy", [81.0, 0.0, 0.0], 90.0);
    let mut sim = Sim::with_plants(world, None, species()).unwrap();
    settle(&mut sim);
    assert!(
        !sim.sees(enemy, hider),
        "hidden from the first tick, without set_plant_species"
    );
    // The bush is a member (characters are met through the simulation's own list, not here).
    assert_eq!(sim.index().len(), 1, "the bush");
    // A whole take-over (here: the bounds of the assets changed) builds the index again, and
    // the plants stay members of it.
    let mut next = sim.world().clone();
    next.set_model_bounds(BTreeMap::from([(
        "crate".to_string(),
        gamecraft_world::ModelBounds {
            min: [0.0; 3],
            max: [1.0; 3],
        },
    )]));
    sim.replace_world(next).unwrap();
    assert_eq!(sim.index().len(), 1, "the bush is still a member");
    assert!(!sim.sees(enemy, hider), "hidden after the take-over");
}

#[test]
fn a_behaviour_acts_on_what_the_leaves_leave() {
    // A red guard 80 m west of a blue character half a metre inside a bush: it stands at its
    // post until the character steps out of the bush.
    let mut world = field(300.0);
    plant(&mut world, "Bush", [0.0; 3], "bush");
    let hider = add(
        &mut world,
        "Hider",
        [1.0, 0.0, 0.0],
        -90.0,
        vec![
            Component::Character(Character::default()),
            Component::Tags(gamecraft_world::Tags {
                tags: vec!["team:blue".into()],
            }),
        ],
    );
    let guard = add(
        &mut world,
        "Guard",
        [-79.0, 0.0, 0.0],
        -90.0,
        vec![
            Component::Character(Character::default()),
            Component::Behaviour(Behaviour {
                mode: gamecraft_world::BehaviourMode::Guard,
                team: "red".into(),
                reaction_s: 0.5,
                ..Behaviour::default()
            }),
        ],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.set_plant_species(species());
    sim.step(120);
    assert_eq!(
        sim.brain(guard).unwrap().state.name(),
        "guard",
        "the bush hides the character"
    );
    assert!(!sim.sees(guard, hider));
    // Out of the bush, 3 m from its centre: seen, and within the reaction time it engages.
    let mut next = sim.world().clone();
    next.entity_mut(hider).unwrap().position = [0.0, 0.0, 3.5];
    sim.replace_world(next).unwrap();
    assert!(sim.sees(guard, hider));
    sim.step(60);
    assert_eq!(sim.brain(guard).unwrap().state.name(), "engage");
}
