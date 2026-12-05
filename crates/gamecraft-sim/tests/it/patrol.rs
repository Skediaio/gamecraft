//! A patrol and its alertness (`docs/design/ai.md`, *A patrol and its alertness*): a patrol
//! with the AI numbers that hears a shot turns wary, stands to look, walks on at half its
//! pace and pauses at the corner of its route; one that lost sight of an enemy leaves its
//! route to search where it last knew it, for `search_s`, and comes back; the thresholds and
//! the times are data; a behaviour without the numbers searches towards the shot, as it always
//! did; and the same patrol gives the same hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::pos;
use gamecraft_sim::{BrainState, PatrolMode, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Launcher, Tags, Terrain,
    TerrainSource, World,
};

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("patrol", 17);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A rifle whose shot nobody hears.
fn quiet_rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 1.0,
        magazine: 50,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 0.0,
        ..Launcher::default()
    }
}

fn add(
    w: &mut World,
    name: &str,
    at: [f64; 3],
    yaw_deg: f64,
    components: Vec<Component>,
) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A red patrol at the origin facing north, walking to and fro between [0, 0] and [0, -6]
/// (a corner every stretch), with `behaviour`.
fn patrol_world(behaviour: Behaviour) -> (World, EntityId) {
    let mut w = range();
    let patrol = add(
        &mut w,
        "patrol",
        [0.0, 0.0, 0.0],
        0.0,
        vec![
            Component::Character(Character::default()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Patrol,
                route: vec![[0.0, 0.0], [0.0, -6.0]],
                team: "red".into(),
                ..behaviour
            }),
        ],
    );
    (w, patrol)
}

/// A gun on a post 60 m east and 10 m south of the origin: not a character, so nobody fights
/// it; its shot is heard.
fn gun(w: &mut World) -> EntityId {
    add(
        w,
        "gun",
        [60.0, 0.0, 10.0],
        0.0,
        vec![Component::Launcher(Launcher {
            sound_range_m: 400.0,
            ..quiet_rifle()
        })],
    )
}

/// The gun's id in a running world.
fn gun_id(sim: &Sim) -> EntityId {
    sim.world()
        .entities()
        .find(|e| e.name == "gun")
        .map(|e| e.id)
        .unwrap()
}

/// The mode of the patrol.
fn mode(sim: &Sim, patrol: EntityId) -> PatrolMode {
    let ai = sim.ai(patrol).unwrap();
    ai.patrol
        .mode(ai, sim.world().entity(patrol).unwrap().behaviour().unwrap())
}

/// Steps `sim` to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    sim.step(u32::try_from(to.saturating_sub(sim.tick())).unwrap_or(0));
}

/// The first tick from now at which `f` holds, stepping up to `until`; `None` when it never
/// does.
fn first_tick(sim: &mut Sim, until: u64, mut f: impl FnMut(&Sim) -> bool) -> Option<u64> {
    while sim.tick() < until {
        if f(sim) {
            return Some(sim.tick());
        }
        sim.step(1);
    }
    f(sim).then_some(sim.tick())
}

/// The distance the patrol covered between two ticks, metres.
fn walked(sim: &mut Sim, patrol: EntityId, from: u64, to: u64) -> f64 {
    step_to(sim, from);
    let a = pos(sim, patrol);
    step_to(sim, to);
    let b = pos(sim, patrol);
    ((b[0] - a[0]) * (b[0] - a[0]) + (b[2] - a[2]) * (b[2] - a[2])).sqrt()
}

#[test]
fn a_patrol_with_the_numbers_that_hears_a_shot_slows_and_pauses_and_looks() {
    const SHOT: u64 = 40;
    let (mut w, patrol) = patrol_world(Behaviour {
        spot_time_s: 1.0,
        ..Behaviour::default()
    });
    gun(&mut w);
    let mut sim = Sim::new(w).unwrap();
    // Calm: it walks its route at its walking speed (1.6 m/s: 0.8 m in half a second).
    step_to(&mut sim, 10);
    assert_eq!(mode(&sim, patrol), PatrolMode::Calm);
    let calm = walked(&mut sim, patrol, 10, 40);
    assert!((calm - 0.8).abs() < 0.05, "calm: {calm}");
    // A shot is heard 60 m to the east: wary. It stands still for its pause (2 s), looking
    // towards the shot.
    step_to(&mut sim, SHOT);
    let id = gun_id(&sim);
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, SHOT + 2);
    assert_eq!(
        mode(&sim, patrol),
        PatrolMode::Wary,
        "wary from the tick it hears it"
    );
    let ai = sim.ai(patrol).unwrap();
    let noise = ai.patrol.noise.expect("it remembers the shot");
    assert!((noise.point[0] - 60.0).abs() < 1e-9 && (noise.point[2] - 10.0).abs() < 1e-9);
    assert_eq!(ai.alertness.name(), "aware");
    assert!(sim.input(patrol).unwrap().forward == 0.0, "it stands");
    // The pause: two seconds without moving a metre (a walking body takes a few ticks to
    // stop), turned east towards the gun. It had walked 40 ticks: 1.07 m.
    let at_shot = pos(&sim, patrol);
    let during = walked(&mut sim, patrol, SHOT + 20, SHOT + 118);
    assert!(during < 1e-6, "it stands still while it looks: {during}");
    assert!(
        (at_shot[2] + 1.07).abs() < 0.2,
        "it had walked 1.07 m: {at_shot:?}"
    );
    // The gun is 60 m east and 10 m south: 10 degrees south of east (-100, as 260).
    let yaw = sim
        .world()
        .entity(patrol)
        .unwrap()
        .rotation_y_deg
        .rem_euclid(360.0);
    assert!(
        (256.0..264.0).contains(&yaw),
        "facing the gun, east-south-east: {yaw}"
    );
    assert!(sim.ai(patrol).unwrap().patrol.pause_s > 0.0);
    // Then it walks on at its wary pace: half its walking speed, 0.8 m/s (3.2 m in 4 s,
    // once a standing body has got up to speed).
    step_to(&mut sim, SHOT + 130);
    assert_eq!(sim.input(patrol).unwrap().pace, 0.5);
    let wary = walked(&mut sim, patrol, SHOT + 150, SHOT + 390);
    assert!((wary - 3.2).abs() < 0.1, "wary: {wary} in 4 s");
    assert_eq!(sim.input(patrol).unwrap().forward, 1.0);
    // At the corner of its route it paused once, for two seconds (the corner at 6 m is
    // reached within the metre, while it is still wary of the shot).
    let corner = first_tick(&mut sim, SHOT + 900, |s| pos(s, patrol)[2] <= -5.0)
        .expect("it reaches the corner while wary");
    sim.step(1);
    assert_eq!(
        sim.ai(patrol).unwrap().patrol.paused_at,
        Some(1),
        "the corner it paused at"
    );
    let still = walked(&mut sim, patrol, corner + 5, corner + 118);
    assert!(still < 1e-6, "it stands two seconds at the corner: {still}");
    let on = walked(&mut sim, patrol, corner + 125, corner + 185);
    assert!(on > 0.6, "then it walks on: {on}");
    // Still wary of the shot just short of 15 s on, calm once it is forgotten (15 s after
    // the tick it heard it).
    step_to(&mut sim, SHOT + 895);
    assert_eq!(mode(&sim, patrol), PatrolMode::Wary);
    step_to(&mut sim, SHOT + 905);
    assert_eq!(mode(&sim, patrol), PatrolMode::Calm);
    assert!(sim.ai(patrol).unwrap().patrol.noise.is_none());
}

#[test]
fn a_shot_heard_is_a_patrol_for_a_patrol_with_the_numbers_and_a_search_without_them() {
    // Without the numbers: the shot is a search towards the muzzle, as it always did.
    let (mut w, patrol) = patrol_world(Behaviour::default());
    gun(&mut w);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 30);
    let id = gun_id(&sim);
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 32);
    assert!(sim.ai(patrol).is_none());
    assert!(
        matches!(sim.brain(patrol).unwrap().state, BrainState::Search { point, left_s } if point == [60.0, 10.0] && left_s > 14.9),
        "a search towards the muzzle: {:?}",
        sim.brain(patrol).unwrap().state
    );
    // With the numbers, a guard searches too: only a patrol on its route grows wary.
    let (mut w, _) = patrol_world(Behaviour {
        spot_time_s: 1.0,
        ..Behaviour::default()
    });
    gun(&mut w);
    let guard = add(
        &mut w,
        "guard",
        [20.0, 0.0, 20.0],
        0.0,
        vec![
            Component::Character(Character::default()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                spot_time_s: 1.0,
                ..Behaviour::default()
            }),
        ],
    );
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 30);
    let id = gun_id(&sim);
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 32);
    assert!(matches!(
        sim.brain(guard).unwrap().state,
        BrainState::Search { .. }
    ));
    assert!(sim.ai(guard).unwrap().patrol.is_empty());
}

#[test]
fn the_thresholds_and_the_times_are_data() {
    // Wary only from combat: a shot heard leaves it calm, walking on.
    let (mut w, patrol) = patrol_world(Behaviour {
        spot_time_s: 1.0,
        wary_at: gamecraft_world::Alertness::Combat,
        ..Behaviour::default()
    });
    gun(&mut w);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 30);
    let id = gun_id(&sim);
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 40);
    assert_eq!(mode(&sim, patrol), PatrolMode::Calm);
    assert_eq!(sim.input(patrol).unwrap().forward, 1.0);
    assert_eq!(sim.input(patrol).unwrap().pace, 1.0);
    // Alert from aware: a shot heard sends it to search the muzzle, and back.
    let (mut w, patrol) = patrol_world(Behaviour {
        spot_time_s: 1.0,
        alert_at: gamecraft_world::Alertness::Aware,
        search_s: 3.0,
        ..Behaviour::default()
    });
    gun(&mut w);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 30);
    let id = gun_id(&sim);
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 32);
    assert_eq!(mode(&sim, patrol), PatrolMode::Alert);
    assert!(
        matches!(sim.brain(patrol).unwrap().state, BrainState::Search { point, left_s } if point == [60.0, 10.0] && left_s > 2.9),
        "it searches the muzzle: {:?}",
        sim.brain(patrol).unwrap().state
    );
    // A longer pause and a slower pace are data too.
    let (mut w, patrol) = patrol_world(Behaviour {
        spot_time_s: 1.0,
        wary_pause_s: 4.0,
        wary_pace: 0.25,
        ..Behaviour::default()
    });
    gun(&mut w);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 30);
    let id = gun_id(&sim);
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 31);
    assert!((sim.ai(patrol).unwrap().patrol.pause_s - 4.0 + gamecraft_sim::DT).abs() < 1e-9);
    step_to(&mut sim, 31 + 240 + 10);
    assert_eq!(sim.input(patrol).unwrap().pace, 0.25);
}

#[test]
fn a_patrol_that_lost_sight_of_an_enemy_leaves_its_route_to_search_and_comes_back() {
    // A blue soldier 20 m north, on the patrol's way: seen; then moved out of sight.
    let (mut w, patrol) = patrol_world(Behaviour {
        spot_time_s: 1.0,
        search_s: 4.0,
        view_range_m: 100.0,
        ..Behaviour::default()
    });
    let blue = add(
        &mut w,
        "blue",
        [0.5, 0.0, -20.0],
        180.0,
        vec![
            Component::Character(Character::default()),
            Component::Launcher(quiet_rifle()),
            Component::Tags(Tags {
                tags: vec!["team:blue".into()],
            }),
        ],
    );
    let mut sim = Sim::new(w).unwrap();
    let seen = first_tick(&mut sim, 120, |s| {
        s.ai(patrol)
            .is_some_and(|a| a.knows(blue) >= gamecraft_sim::ai::SPOTTED)
    })
    .expect("it spots the enemy on its way");
    assert_eq!(
        mode(&sim, patrol),
        PatrolMode::Alert,
        "a seen enemy is combat"
    );
    let mut far = sim.world().clone();
    far.entity_mut(blue).unwrap().position = [0.0, 0.0, 300.0];
    sim.replace_world(far).unwrap();
    // Out of sight: alert, and off its route to search where it last knew the enemy.
    let left = first_tick(&mut sim, seen + 10, |s| {
        matches!(s.brain(patrol).unwrap().state, BrainState::Search { point, .. } if point == [0.5, -20.0])
    })
    .expect("it leaves its route");
    assert_eq!(mode(&sim, patrol), PatrolMode::Alert);
    assert!(
        matches!(sim.ai(patrol).unwrap().patrol.searched, Some(at) if at[0] == 0.5 && at[2] == -20.0),
        "it remembers where it searched"
    );
    // It runs to the place (20 m) and looks there until its search time of 4 s is over (from
    // when it left), then returns to the route at its next corner, [0, -6], and walks on.
    let arrived = first_tick(&mut sim, left + 600, |s| {
        let p = pos(s, patrol);
        (p[0] - 0.5) * (p[0] - 0.5) + (p[2] + 20.0) * (p[2] + 20.0) <= 1.0
    })
    .expect("it reaches the place");
    let returning = first_tick(&mut sim, arrived + 400, |s| {
        matches!(s.brain(patrol).unwrap().state, BrainState::Return)
    })
    .expect("it returns");
    assert!(
        (left + 240..=left + 243).contains(&returning),
        "searching for 4 s from when it left ({left}): returning at {returning}"
    );
    let back = first_tick(&mut sim, returning + 1500, |s| {
        matches!(s.brain(patrol).unwrap().state, BrainState::Patrol)
    })
    .expect("back on its route");
    let p = pos(&sim, patrol);
    assert!(
        p[0] * p[0] + (p[2] + 6.0) * (p[2] + 6.0) <= 1.0,
        "at its corner: {p:?} at tick {back}"
    );
    // It remembers where it searched; and walks on.
    assert!(
        matches!(sim.ai(patrol).unwrap().patrol.searched, Some(at) if at[0] == 0.5 && at[2] == -20.0),
        "it remembers where it searched"
    );
    step_to(&mut sim, back + 5);
    assert!(matches!(
        sim.brain(patrol).unwrap().state,
        BrainState::Patrol
    ));
}

#[test]
fn the_same_wary_patrol_gives_the_same_hash_every_tick() {
    let run = || {
        let (mut w, patrol) = patrol_world(Behaviour {
            spot_time_s: 1.0,
            ..Behaviour::default()
        });
        gun(&mut w);
        let mut sim = Sim::new(w).unwrap();
        step_to(&mut sim, 30);
        let id = gun_id(&sim);
        sim.fire(id, Some(0.0), Some(0.0)).unwrap();
        let mut hashes = Vec::new();
        for _ in 0..40 {
            sim.step(15);
            hashes.push(sim.state_hash());
        }
        (hashes, pos(&sim, patrol))
    };
    let (a, pa) = run();
    let (b, pb) = run();
    assert_eq!(a, b);
    assert_eq!(pa, pb);
    assert!(
        a.iter().collect::<std::collections::BTreeSet<_>>().len() > 20,
        "the state moves"
    );
}
