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
//! - [`a_body_a_round_drops_while_the_tick_flies_is_hit_as_the_walk_hits_it`] is the oracle
//!   for the one thing a round changes while the tick's rounds fly: a wound that breaks a leg
//!   puts the body on the ground at once, and the rounds behind it meet it where it lies, as
//!   the walk over every character does: the cells hold both capsules of such a body, and the
//!   narrow phase takes the posture of the moment.
//! - [`fifty_rounds_over_two_hundred_characters_test_every_character_by_the_walk_and_a_few_by_the_cells`]
//!   is the work counted in a scene of 200 characters with 50 rounds in flight, both ways.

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
use gamecraft_sim::{CharacterLookup, Event, EventKind, Input, PROJECTILE_SUBSTEPS, Sim, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, HitZone, HitZones, Launcher, Limb,
    Terrain, TerrainSource, World,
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
/// Bystanders in the scene the work is counted in.
const SCENE_CHARACTERS: usize = 200;
/// Rounds in flight in the scene the work is counted in.
const SCENE_ROUNDS: usize = 50;
/// Ticks of a shooter's grace that are stepped before the work is counted: 0.25 s, in which a
/// shooter's own capsule is left out of every ask of its round, and one more (the ages are
/// sums of tick lengths).
const GRACE_TICKS: u32 = 16;
/// Ticks the work is counted over, after the grace: the rounds are among the crowd by then
/// (the first bystanders are 100 m from the gunners) and none has landed (a round at this
/// speed and pitch is 0.9 s, 54 ticks, in the air).
const SCENE_TICKS: u32 = 20;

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

/// A gunner's launcher for the scene the work is counted in: [`gun`], with a round that goes
/// the deepest the document allows through tissue, so it leaves every body it meets and flies
/// on: no round ends at a character, and each flies all eight substeps of every tick until it
/// reaches the ground.
fn through() -> Launcher {
    Launcher {
        tissue_depth_m: Some(5.0),
        ..gun()
    }
}

/// `rounds` gunners in a row at `z = GUNS_Z_M`, spread over the crowd's width: characters with
/// a launcher, standing still, each made by `launcher`. Their ids.
fn add_guns(world: &mut World, rounds: usize, launcher: impl Fn() -> Launcher) -> Vec<EntityId> {
    (0..rounds)
        .map(|i| {
            let x = -CROWD_HALF_M + 2.0 * CROWD_HALF_M * (i as f64 + 0.5) / rounds as f64;
            world
                .add_entity(EntityDraft {
                    name: "gun".into(),
                    position: [x, 0.0, GUNS_Z_M],
                    components: vec![
                        Component::Character(crate::common::at_rest(Character::default())),
                        Component::Launcher(launcher()),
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
    assert_eq!(
        sim.projectiles().len(),
        guns.len(),
        "every round is in flight"
    );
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
    let guns = add_guns(&mut world, ROUNDS, gun);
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
    let guns = add_guns(&mut world, ROUNDS, || {
        if zoned { gun_through() } else { gun() }
    });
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

/// The oracle with what a character has besides its body: a third of the crowd wears a shape
/// (a box around it that its capsule does not fill), which moves with it and is found
/// everywhere, among walls that stand still. The rounds that ask a character only when its
/// box is on their way give the walk's events, to the bit, and its hash every tick; and they
/// ask few, where the walk asks every one.
#[test]
fn what_the_crowd_wears_is_hit_the_same_and_only_asked_when_it_is_near() {
    let run = |lookup: CharacterLookup| {
        let mut world = crowd(300, 11, true, false);
        let mut rng = Rng::new(12);
        let crowd: Vec<EntityId> = world.entities().map(|e| e.id).collect();
        let boxed = |size: [f64; 3]| {
            Component::Shape(gamecraft_world::Shape {
                size,
                ..gamecraft_world::Shape::default()
            })
        };
        for id in crowd.iter().step_by(3) {
            world
                .entity_mut(*id)
                .unwrap()
                .components
                .push(boxed([1.4, 2.0, 1.4]));
        }
        for _ in 0..100 {
            world
                .add_entity(EntityDraft {
                    name: "wall".into(),
                    position: [
                        rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                        0.0,
                        rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                    ],
                    rotation_y_deg: rng.range(0.0, 360.0),
                    components: vec![boxed([4.0, 2.5, 0.3])],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let guns = add_guns(&mut world, ROUNDS, gun);
        let mut sim = Sim::new(world).unwrap();
        sim.set_character_lookup(lookup);
        for id in crowd.iter().step_by(2) {
            let input = Input {
                forward: 1.0,
                yaw_deg: rng.range(0.0, 360.0),
                ..Input::default()
            };
            sim.set_input(*id, input).unwrap();
        }
        sim.step(12);
        sim.take_events();
        fire(&mut sim, &guns, 13, true);
        let before = sim.round_entity_tests();
        let mut substeps = 0;
        let mut told = (Vec::new(), Vec::new());
        for _ in 0..90 {
            substeps += sim.projectiles().len() as u64 * u64::from(PROJECTILE_SUBSTEPS);
            let (events, hashes) = play(&mut sim, 1);
            told.0.extend(events);
            told.1.extend(hashes);
        }
        (told, crowd, sim.round_entity_tests() - before, substeps)
    };
    let (cells, crowd, asked, substeps) = run(CharacterLookup::Cells);
    let (walk, _, all, _) = run(CharacterLookup::Walk);
    // A hit on what a character wears stops short of its body: the normal of a box's side.
    let hits = cells.0.iter().filter(|e| e.contains(" hit ")).count();
    let worn = crowd
        .iter()
        .step_by(3)
        .filter(|id| {
            let on = format!("Some({id:?})");
            cells.0.iter().any(|e| e.contains(&on))
        })
        .count();
    assert!(
        hits > 100 && worn > 10,
        "{hits} hits, {worn} on what is worn"
    );
    assert_eq!(cells, walk, "the same events and hashes");
    println!("{asked} entities asked in {substeps} substeps, {all} by the walk");
    // A round flies fewer substeps in its last tick than the eight counted for it.
    assert!(all > substeps * 50, "the walk asks everybody: {all}");
    assert!(asked < substeps, "{asked} asked in {substeps} substeps");
}

/// A character's round leaves from its eyes, inside its own capsule: for the first
/// `SELF_HIT_GRACE_S` the shooter is left out, either way (the walk skipped it; the cells
/// offer it, and the hit leaves it out). A bystander the round passes by a hand is looked at.
#[test]
fn a_shooter_does_not_hit_itself_while_the_grace_lasts() {
    for lookup in [CharacterLookup::Cells, CharacterLookup::Walk] {
        let mut world = crowd(0, 1, false, false);
        world
            .add_entity(EntityDraft {
                name: "bystander".into(),
                // The round leaves 1.65 m up, where the head, 0.3 m wide in all directions
                // from 1.5 m up, is 0.26 m to a side: it passes 2 cm beside it.
                position: [0.28, 0.0, -5.0],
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
    let guns = add_guns(&mut world, ROUNDS, gun);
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

/// A launcher on a post (not a character): an M855, no spread, going 20 cm through tissue,
/// firing from `muzzle_height_m` over the post's foot.
fn post(muzzle_height_m: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 1,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.2),
        ..Launcher::default()
    }
}

/// A post with a launcher at `position`, firing from `muzzle_height_m`.
fn add_post(world: &mut World, name: &str, position: [f64; 3], muzzle_height_m: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![Component::Launcher(post(muzzle_height_m))],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The eight zones of the body, with a bone in each thigh that a round breaks on 50 J left.
fn body_with_bones() -> HitZones {
    HitZones {
        zones: HitZone::defaults()
            .into_iter()
            .map(|zone| match zone.limb {
                Some(Limb::LegLeft | Limb::LegRight) => HitZone {
                    bone_radius: Some(0.25),
                    fracture_above_j: Some(50.0),
                    ..zone
                },
                _ => zone,
            })
            .collect(),
    }
}

/// A flat range of 1 km without wind.
fn range() -> World {
    let mut world = World::new("dropped while the tick flies", 2026);
    world.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

/// Fires one round from the post `gun` along `yaw_deg`, level: the round's id.
fn shoot(sim: &mut Sim, gun: EntityId, yaw_deg: f64) -> u64 {
    sim.fire(gun, Some(yaw_deg), Some(0.0))
        .unwrap()
        .expect("a round flies")
}

/// What [`dropped_at_once`] played.
struct Dropped {
    /// The soldier.
    target: EntityId,
    /// The rounds of the posts `Leg`, `Chest` and `Head`, in the order they fired.
    rounds: [u64; 3],
    /// Every event as text with every number's bits.
    texts: Vec<String>,
    /// The hash of every tick.
    hashes: Vec<u64>,
    /// Every event.
    events: Vec<Event>,
}

/// A soldier facing north 10 m ahead of the origin, with bones in its thighs, and three posts
/// that fire at once, in this order: `Leg` along the axis of its right thigh (at the origin),
/// `Chest` 3 m behind the origin at the height of a standing body's chest, and `Head` 14 m
/// ahead of the soldier at the height of a lying one, firing back at it. The first round
/// breaks the leg in the sixth substep of the tick, and from then on the body lies: the round
/// at the height of the chest passes over it (where it stood when the cells of the tick were
/// made), and the round from the north meets it ahead of its feet, where it did not reach
/// standing. Played `ticks` finding the characters through `lookup`.
fn dropped_at_once(lookup: CharacterLookup, ticks: u32) -> Dropped {
    let mut world = range();
    let target = world
        .add_entity(EntityDraft {
            name: "Target".into(),
            position: [0.0, 0.0, -10.0],
            rotation_y_deg: 0.0,
            components: vec![
                Component::Character(crate::common::at_rest(Character::default())),
                Component::Health(Health::default()),
                Component::HitZones(body_with_bones()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let leg = add_post(&mut world, "Leg", [0.105, 0.0, 0.0], 0.4);
    let chest = add_post(&mut world, "Chest", [0.0, 0.0, 3.0], 1.2);
    let head = add_post(&mut world, "Head", [0.0, 0.0, -24.0], 0.2);
    let mut sim = Sim::new(world).unwrap();
    sim.set_character_lookup(lookup);
    // The body finds the ground.
    for _ in 0..10 {
        sim.step(1);
    }
    sim.take_events();
    let rounds = [
        shoot(&mut sim, leg, 0.0),
        shoot(&mut sim, chest, 0.0),
        shoot(&mut sim, head, 180.0),
    ];
    let mut texts = Vec::new();
    let mut hashes = Vec::new();
    let mut events = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        hashes.push(sim.state_hash());
        for event in sim.take_events() {
            texts.push(format!("{} {:?}", event.tick, event.kind));
            events.push(event);
        }
    }
    Dropped {
        target,
        rounds,
        texts,
        hashes,
        events,
    }
}

/// A body that a round drops while the tick's rounds still fly is hit where it lies, as the
/// walk over every character hits it: the hits, every other event and the hash of every tick
/// are the walk's, to the bit.
#[test]
fn a_body_a_round_drops_while_the_tick_flies_is_hit_as_the_walk_hits_it() {
    let cells = dropped_at_once(CharacterLookup::Cells, 120);
    let walk = dropped_at_once(CharacterLookup::Walk, 120);
    let (leg, chest, head) = (cells.rounds[0], cells.rounds[1], cells.rounds[2]);
    // The tick as meant: the round along the thigh broke the leg.
    let broken = cells.events.iter().find_map(|e| match &e.kind {
        EventKind::Fracture { target, limb, .. }
            if *target == cells.target && *limb == Limb::LegRight =>
        {
            Some(e.tick)
        }
        _ => None,
    });
    let Some(broken) = broken else {
        panic!("the leg was not broken: {:?}", cells.texts)
    };
    let hit_of = |projectile: u64| -> Option<(u64, Option<EntityId>)> {
        cells.events.iter().find_map(|e| match &e.kind {
            EventKind::Hit {
                projectile: p,
                target,
                ..
            } if *p == projectile => Some((e.tick, *target)),
            _ => None,
        })
    };
    // The round along the thigh stopped in it that tick.
    assert_eq!(
        hit_of(leg),
        Some((broken, Some(cells.target))),
        "the round along the thigh"
    );
    // The round at the height of a standing body's chest passed over the body where it lay:
    // it never hits the soldier, and ends on the ground beyond.
    let chest_hit = hit_of(chest).expect("the round at chest height ends somewhere");
    assert!(
        chest_hit.1.is_none(),
        "it hit the soldier that lay there: {chest_hit:?}"
    );
    // The round from the north met the body where it lies, the same tick.
    assert_eq!(
        hit_of(head),
        Some((broken, Some(cells.target))),
        "the round from the north"
    );
    // The oracle.
    assert_eq!(cells.texts, walk.texts, "the same events, to the bit");
    assert_eq!(cells.hashes, walk.hashes, "the same hash every tick");
}

/// The work of the flight in the scene the work is counted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted {
    /// Characters in the world: the bystanders and the gunners.
    characters: u64,
    /// Substeps the rounds flew while the work was counted: eight per round per tick, as no
    /// round ended in those ticks.
    substeps: u64,
    /// Characters the substeps tested ([`Sim::character_tests`]).
    tests: u64,
    /// Rounds in flight when the counting ended.
    flying: usize,
}

/// The work of the flight over [`SCENE_TICKS`] ticks: [`SCENE_CHARACTERS`] bystanders with hit
/// zones, [`SCENE_ROUNDS`] gunners whose rounds go through them ([`through`]), fired into the
/// crowd; counted once the shooters' grace is over (in it a shooter's own capsule is left out
/// of every ask), while every round is among the crowd and none has landed.
fn counted(lookup: CharacterLookup) -> Counted {
    let mut world = crowd(SCENE_CHARACTERS, 31, true, true);
    let guns = add_guns(&mut world, SCENE_ROUNDS, through);
    let mut sim = Sim::new(world).unwrap();
    sim.set_character_lookup(lookup);
    sim.step(1);
    fire(&mut sim, &guns, 77, false);
    let characters = characters(&sim).len() as u64;
    for _ in 0..GRACE_TICKS {
        sim.step(1);
        sim.take_events();
    }
    let before = sim.character_tests();
    let mut substeps = 0u64;
    for _ in 0..SCENE_TICKS {
        substeps += sim.projectiles().len() as u64 * u64::from(PROJECTILE_SUBSTEPS);
        sim.step(1);
        sim.take_events();
    }
    let tests = sim.character_tests() - before;
    Counted {
        characters,
        substeps,
        tests,
        flying: sim.projectiles().len(),
    }
}

/// The work oracle (AGENTS.md rule 18) in a scene of 200 characters with 50 rounds in flight:
/// by the walk every ask along a segment tests every character, so the count is the characters
/// times the asks (the substeps, and one more per body a round went through); through the cells
/// a substep tests the characters of the cells its segment crosses, a hundredth of it or less.
#[test]
fn fifty_rounds_over_two_hundred_characters_test_every_character_by_the_walk_and_a_few_by_the_cells()
 {
    let walk = counted(CharacterLookup::Walk);
    let cells = counted(CharacterLookup::Cells);
    // The same scene both ways: as many characters, as many substeps flown, as many rounds left.
    assert_eq!(
        (walk.characters, walk.substeps, walk.flying),
        (cells.characters, cells.substeps, cells.flying)
    );
    assert_eq!(
        walk.flying, SCENE_ROUNDS,
        "no round ended while the work was counted"
    );
    let asks = walk.tests / walk.characters;
    assert_eq!(
        walk.tests,
        walk.characters * asks,
        "by the walk every ask tests every character: {walk:?}"
    );
    assert!(
        asks >= walk.substeps,
        "the asks are the substeps and the passings through: {walk:?}"
    );
    assert!(cells.tests > 0, "the cells test some characters: {cells:?}");
    assert!(
        cells.tests * 100 < walk.tests,
        "a hundredth of the walk or less: walk {walk:?}, cells {cells:?}"
    );
}
