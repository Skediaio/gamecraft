//! Projectiles find the characters they hit through the cells of a tick
//! (`gamecraft_sim::cells`), not by a walk over every character: that the hits are the walk's
//! hits, and what it saves.
//!
//! - [`rounds_hit_the_same_through_the_cells_and_by_the_walk`] is the oracle: over a seeded
//!   battle (characters standing, crouching, lying, leaning and walking; rounds fired at
//!   them) the hits, the `down` events and the state hash of every tick are the walk's, to
//!   the bit. It runs with every test.
//! - [`zoned_soldiers_are_hit_the_same_through_the_cells_and_by_the_walk`] is the same oracle
//!   over bodies with hit zones and rounds with a depth in tissue: the narrow phase after the
//!   capsule the cells offered, a round leaving a body into the next.
//! - [`rounds_over_a_crowd_test_a_fraction_of_a_character_per_substep`] is the work oracle
//!   (AGENTS.md rule 18): with [`ROUNDS`] rounds over a thousand characters a substep tests
//!   less than one character on average, where the walk tested a thousand.
//! - [`timings_of_a_tick_with_rounds_in_flight`] prints what a tick with the rounds in flight
//!   costs over 100 and over 1000 characters, both ways; it is ignored (a shared build
//!   server's clock is not asserted on), and its numbers mean something in a release build:
//!
//! ```sh
//! cargo test --release -p gamecraft-sim --test it projectile_cells -- --ignored --nocapture
//! ```

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{Portable, Rng, rad_to_deg};
use gamecraft_sim::aim;
use gamecraft_sim::{CharacterLookup, EventKind, Input, PROJECTILE_SUBSTEPS, Sim, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, HitZones, Launcher, Terrain,
    TerrainSource, World,
};
use std::time::{Duration, Instant};

/// The side of the world, metres.
const SIZE_M: f64 = 2048.0;
/// Rounds in flight.
const ROUNDS: usize = 200;
/// Half the side of the square the characters stand in, centred on the origin.
const CROWD_HALF_M: f64 = 300.0;
/// Where the gunners stand in a row: south of the crowd (north is -Z), so the rounds cross it.
const GUNS_Z_M: f64 = 400.0;
/// Degrees the rounds are fired upwards: a hair above the heads in the middle of the crowd
/// (the apex is 0.4 m over the muzzle, a third of the way), so they cross it all at the height
/// of a body and land beyond it after about fifty ticks.
const PITCH_DEG: f64 = 0.2;
/// Ticks a timing steps.
const TICKS: u32 = 30;

/// A gunner's launcher: one round, no spread, heard by nobody.
fn gun() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        dispersion_mrad: 0.0,
        magazine: 1,
        reload_s: 0.0,
        max_flight_s: 60.0,
        sound_range_m: 0.0,
        ..Launcher::default()
    }
}

/// A flat world with `count` characters at random places and facings in the square of
/// [`CROWD_HALF_M`], without wind; with health when `health`, with hit zones (the defaults)
/// when `zoned`.
fn crowd(count: usize, seed: u64, health: bool, zoned: bool) -> World {
    let mut world = World::new("rounds over a crowd", 2026);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let mut rng = Rng::new(seed);
    for _ in 0..count {
        world
            .add_entity(EntityDraft {
                name: "bystander".into(),
                position: [
                    rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                    0.0,
                    rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                ],
                rotation_y_deg: rng.range(0.0, 360.0),
                components: match (health, zoned) {
                    (true, true) => vec![
                        Component::Character(crate::common::at_rest(Character::default())),
                        Component::Health(Health::default()),
                        Component::HitZones(HitZones::default()),
                    ],
                    (true, false) => vec![
                        Component::Character(crate::common::at_rest(Character::default())),
                        Component::Health(Health::default()),
                    ],
                    (false, _) => vec![Component::Character(crate::common::at_rest(
                        Character::default(),
                    ))],
                },
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

/// A gunner's launcher for a battle over bodies with hit zones: [`gun`], with a round that
/// goes 25 cm through tissue, so it may leave a body and go on into what is behind.
fn gun_through() -> Launcher {
    Launcher {
        tissue_depth_m: Some(0.25),
        ..gun()
    }
}

/// [`ROUNDS`] gunners in a row at `z = GUNS_Z_M`, spread over the crowd's width: characters
/// with a launcher, standing still ([`gun_through`] when `zoned`). Their ids.
fn add_guns(world: &mut World, zoned: bool) -> Vec<EntityId> {
    (0..ROUNDS)
        .map(|i| {
            let x = -CROWD_HALF_M + 2.0 * CROWD_HALF_M * (i as f64 + 0.5) / ROUNDS as f64;
            world
                .add_entity(EntityDraft {
                    name: "gun".into(),
                    position: [x, 0.0, GUNS_Z_M],
                    components: vec![
                        Component::Character(crate::common::at_rest(Character::default())),
                        Component::Launcher(if zoned { gun_through() } else { gun() }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect()
}

/// The characters of `sim`'s world, in id order.
fn characters(sim: &Sim) -> Vec<EntityId> {
    sim.world()
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id)
        .collect()
}

/// Fires every gunner's launcher once: at a random place in the crowd, or (with `aimed`) at
/// the chest of a random character of the crowd that stands still (as its posture puts it
/// now), solved as `query.aim` solves it, with an error of at most a sixth of a milliradian
/// either way.
fn fire(sim: &mut Sim, guns: &[EntityId], seed: u64, aimed: bool) {
    let mut rng = Rng::new(seed);
    let targets: Vec<EntityId> = characters(sim)
        .into_iter()
        .filter(|id| !guns.contains(id) && sim.input(*id).is_none_or(|i| i.forward == 0.0))
        .collect();
    let launcher = gun();
    for &gun in guns {
        let (error_yaw, error_pitch) = (
            rad_to_deg(rng.range(-0.00015, 0.00015)),
            rad_to_deg(rng.range(-0.00015, 0.00015)),
        );
        let (yaw_deg, pitch_deg) =
            match targets.get(rng.below(targets.len().max(1) as u64) as usize) {
                Some(&target) if aimed => {
                    let world = sim.world();
                    let muzzle = sim.eye(gun).expect("a character's eyes");
                    let posture = sim.posture(target).copied().unwrap_or_default();
                    let at = aim::aim_point_at(world.entity(target).unwrap(), &posture);
                    let solved = aim::solve(world, sim.heights(), muzzle, &launcher, at);
                    assert!(solved.reachable, "{solved:?}");
                    (solved.yaw_deg + error_yaw, solved.pitch_deg + error_pitch)
                }
                _ => {
                    let [gx, _, gz] = sim.world().entity(gun).unwrap().position;
                    let to = [
                        rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                        rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                    ];
                    (rad_to_deg(-(to[0] - gx).patan2(-(to[1] - gz))), PITCH_DEG)
                }
            };
        sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    }
    assert_eq!(sim.projectiles().len(), ROUNDS, "every round is in flight");
}

/// The `hit` and `down` events handed out since now, as text with every number's bits.
fn combat_events(sim: &mut Sim) -> Vec<String> {
    sim.take_events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Hit {
                projectile,
                shooter,
                target,
                point,
                normal,
                speed_mps,
                energy_j,
                material,
                depth_m,
                zone,
                plate,
                plate_wear,
                plate_failed,
                ..
            } => Some(format!(
                "{} hit {projectile} {shooter:?} {target:?} {:?} {:?} {:x} {:x} {material:?} \
                 {:?} {zone:?} {plate:?} {plate_wear:?} {plate_failed:?}",
                e.tick,
                point.map(f64::to_bits),
                normal.map(f64::to_bits),
                speed_mps.to_bits(),
                energy_j.to_bits(),
                depth_m.map(f64::to_bits),
            )),
            EventKind::Down {
                who,
                target,
                zone,
                delayed,
                cause,
            } => Some(format!(
                "{} down {who:?} {target:?} {zone:?} {delayed} {cause:?}",
                e.tick
            )),
            EventKind::Penetrate {
                target,
                point,
                exit,
                material,
                zone,
                ..
            } => Some(format!(
                "{} penetrate {target:?} {:?} {:?} {material:?} {zone:?}",
                e.tick,
                point.map(f64::to_bits),
                exit.map(f64::to_bits),
            )),
            EventKind::Ricochet { target, point, .. } => Some(format!(
                "{} ricochet {target:?} {:?}",
                e.tick,
                point.map(f64::to_bits),
            )),
            _ => None,
        })
        .collect()
}

/// Milliseconds per call.
fn per_tick(ticks: u32, elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0 / f64::from(ticks)
}

/// What a tick with the rounds in flight over `characters` characters costs, finding them
/// through `lookup`: the time of a tick without any, the time of a tick with them, how many
/// stay in flight, and how many characters their substeps test.
fn timed(characters: usize, seed: u64, lookup: CharacterLookup) {
    let mut world = crowd(characters, seed, false, false);
    let guns = add_guns(&mut world, false);
    let mut sim = Sim::new(world).unwrap();
    sim.set_character_lookup(lookup);
    // One tick for the bodies to find the ground, then the tick without rounds.
    sim.step(1);
    let start = Instant::now();
    sim.step(TICKS);
    let quiet = per_tick(TICKS, start.elapsed());

    fire(&mut sim, &guns, seed ^ 0xF00D, false);
    let tests_before = sim.character_tests();
    let (mut substeps, mut hits) = (0u64, 0usize);
    let mut first = 0usize;
    let mut last = 0usize;
    let start = Instant::now();
    for tick in 0..TICKS {
        let flying = sim.projectiles().len();
        if tick == 0 {
            first = flying;
        }
        last = flying;
        substeps += flying as u64 * u64::from(PROJECTILE_SUBSTEPS);
        sim.step(1);
        hits += combat_events(&mut sim)
            .iter()
            .filter(|e| e.contains(" hit "))
            .count();
    }
    let busy = per_tick(TICKS, start.elapsed());
    let tests = sim.character_tests() - tests_before;
    println!(
        "{characters} characters, {lookup:?}, a tick with {ROUNDS} rounds in flight: {busy:.3} \
         ms (without rounds {quiet:.3} ms); {first} to {last} rounds in flight over {TICKS} \
         ticks, {hits} hits, {substeps} substeps; {:.2} characters tested per substep \
         ({tests} tests)",
        tests as f64 / substeps as f64
    );
    assert!(substeps > 0, "the rounds flew");
}

/// Steps `ticks` and hands back what the rounds did, with the hash of every tick.
fn play(sim: &mut Sim, ticks: u32) -> (Vec<String>, Vec<u64>) {
    let mut events = Vec::new();
    let mut hashes = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        hashes.push(sim.state_hash());
        events.extend(combat_events(sim));
    }
    (events, hashes)
}

/// A battle of `count` characters that stand, crouch, lean and walk, each with health (and
/// hit zones when `zoned`), and [`ROUNDS`] rounds fired at them from their gunners; what the
/// rounds did over `ticks`, with the hash of every tick, finding the characters through
/// `lookup`.
fn battle(
    count: usize,
    seed: u64,
    ticks: u32,
    lookup: CharacterLookup,
    zoned: bool,
) -> (Vec<String>, Vec<u64>) {
    let mut world = crowd(count, seed, true, zoned);
    let guns = add_guns(&mut world, zoned);
    let mut sim = Sim::new(world).unwrap();
    sim.set_character_lookup(lookup);
    // A third stands, a third crouches, a third lies down; all lean some way; every other
    // one walks where it faces, and turns as it goes. The gunners stand and shoot.
    let mut rng = Rng::new(seed ^ 0xB0);
    for (i, &id) in characters(&sim)
        .iter()
        .filter(|&&id| !guns.contains(&id))
        .enumerate()
    {
        let stance = Stance::ALL[i % 3];
        sim.set_input(
            id,
            Input {
                stance,
                stance_height: stance.default_height(),
                lean: rng.range(-1.0, 1.0),
                forward: if i % 2 == 0 { 1.0 } else { 0.0 },
                yaw_deg: rng.range(0.0, 360.0),
                ..Input::default()
            },
        )
        .unwrap();
    }
    // The bodies settle into their stances and start walking.
    sim.step(12);
    sim.take_events();
    fire(&mut sim, &guns, seed ^ 0xF11E, true);
    play(&mut sim, ticks)
}

/// The oracle: over a seeded battle, the cells give the hits the walk over every character
/// gives, to the bit, and the same state hash every tick.
#[test]
fn rounds_hit_the_same_through_the_cells_and_by_the_walk() {
    let (cells, cells_hashes) = battle(300, 5, 90, CharacterLookup::Cells, false);
    let (walk, walk_hashes) = battle(300, 5, 90, CharacterLookup::Walk, false);
    let hits = cells.iter().filter(|e| e.contains(" hit ")).count();
    let downs = cells.iter().filter(|e| e.contains(" down ")).count();
    assert!(
        hits > 100 && downs > 20,
        "the battle happened: {hits} hits, {downs} down"
    );
    assert_eq!(cells, walk, "the same hits, to the bit");
    assert_eq!(cells_hashes, walk_hashes, "the same hash every tick");
}

/// The oracle over bodies with hit zones: the narrow phase reads the posture of the body whose
/// capsule the cells or the walk offered, and a round with a depth in tissue may leave a body
/// and go on into the next; both ways give the same events, to the bit, and the same hash every
/// tick.
#[test]
fn zoned_soldiers_are_hit_the_same_through_the_cells_and_by_the_walk() {
    let (cells, cells_hashes) = battle(300, 7, 90, CharacterLookup::Cells, true);
    let (walk, walk_hashes) = battle(300, 7, 90, CharacterLookup::Walk, true);
    let hits = cells.iter().filter(|e| e.contains(" hit ")).count();
    let downs = cells.iter().filter(|e| e.contains(" down ")).count();
    let zoned = cells
        .iter()
        .filter(|e| e.contains(" hit ") && e.contains("Some(\""))
        .count();
    assert!(
        hits > 50 && downs > 10 && zoned > 20,
        "the battle happened: {hits} hits ({zoned} in a zone), {downs} down"
    );
    assert_eq!(cells, walk, "the same hits, to the bit");
    assert_eq!(cells_hashes, walk_hashes, "the same hash every tick");
}

/// A character's round leaves from its eyes, inside its own capsule: for the first
/// `SELF_HIT_GRACE_S` the shooter is left out, either way (the walk skipped it; the cells
/// offer it, and the hit leaves it out). A bystander beside the line of fire is looked at.
#[test]
fn a_shooter_does_not_hit_itself_while_the_grace_lasts() {
    for lookup in [CharacterLookup::Cells, CharacterLookup::Walk] {
        let mut world = crowd(0, 1, false, false);
        world
            .add_entity(EntityDraft {
                name: "bystander".into(),
                position: [3.0, 0.0, -5.0],
                components: vec![Component::Character(crate::common::at_rest(
                    Character::default(),
                ))],
                ..EntityDraft::default()
            })
            .unwrap();
        let shooter = world
            .add_entity(EntityDraft {
                name: "shooter".into(),
                components: vec![
                    Component::Character(crate::common::at_rest(Character::default())),
                    Component::Health(Health::default()),
                    Component::Launcher(gun()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.set_character_lookup(lookup);
        sim.step(1);
        sim.fire(shooter, Some(0.0), Some(0.0)).unwrap();
        sim.step(1);
        assert!(
            combat_events(&mut sim).is_empty(),
            "{lookup:?}: the shooter's own round hit something in its first tick"
        );
        assert_eq!(sim.projectiles().len(), 1, "{lookup:?}: still flying");
        assert!(
            sim.character_tests() > 0,
            "{lookup:?}: it looked for characters"
        );
    }
}

/// The work oracle (AGENTS.md rule 18): with [`ROUNDS`] rounds over a thousand characters, a
/// substep tests less than one character on average (the walk tested a thousand), and it
/// tests some.
#[test]
fn rounds_over_a_crowd_test_a_fraction_of_a_character_per_substep() {
    let mut world = crowd(1000, 31, false, false);
    let guns = add_guns(&mut world, false);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    fire(&mut sim, &guns, 77, true);
    let tests_before = sim.character_tests();
    let mut substeps = 0u64;
    for _ in 0..TICKS {
        substeps += sim.projectiles().len() as u64 * u64::from(PROJECTILE_SUBSTEPS);
        sim.step(1);
        sim.take_events();
    }
    let tests = sim.character_tests() - tests_before;
    assert!(substeps > 0, "the rounds flew");
    assert!(tests > 0, "the counter counts");
    assert!(
        tests < substeps,
        "{tests} character tests for {substeps} substeps: {:.2} per substep",
        tests as f64 / substeps as f64
    );
}

/// What the flight of a tick costs over 100 and over 1000 characters, through the cells and
/// by the walk, for the report.
#[test]
#[ignore = "a release bench: prints what a tick with 200 rounds in flight costs"]
fn timings_of_a_tick_with_rounds_in_flight() {
    for characters in [100, 1000] {
        for lookup in [CharacterLookup::Cells, CharacterLookup::Walk] {
            timed(characters, 7, lookup);
        }
    }
}
