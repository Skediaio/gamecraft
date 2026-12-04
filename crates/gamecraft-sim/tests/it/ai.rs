//! The skill numbers of a behaviour (`docs/design/ai.md`): an enemy in plain view is spotted
//! in about the spot time and not before, a lower skill takes longer, the reaction time
//! counts from noticing, a target behind a wall is never spotted, and a behaviour that sets
//! none of the numbers reacts at once, as it always did. Then what it keeps: the knowledge
//! rises by its closed form and never above one, fades with `calm_s` and is forgotten; the
//! alertness follows; a near miss stresses by its closeness and the stress decays; an
//! enemy's near miss makes the shooter known; nothing is kept once the numbers are unset;
//! and the knowledge is in the state hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, settle};
use gamecraft_sim::ai::{REACT_KNOWLEDGE, STRESS_RECOVERY_PER_S};
use gamecraft_sim::{BrainState, DT, Input, Sim};
use gamecraft_world::{
    Alertness, Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health,
    Launcher, ShapeKind, Tags, Terrain, TerrainSource, World,
};

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("ai", 11);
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

/// A rifle without spread that fires a round a second.
fn rifle() -> Launcher {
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
        sound_range_m: 400.0,
        ..Launcher::default()
    }
}

/// A character with a health of 100 at `at`, facing north, with `extra` components.
fn soldier(w: &mut World, name: &str, at: [f64; 3], extra: Vec<Component>) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(Health::default()),
    ];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn team(name: &str) -> Component {
    Component::Tags(Tags {
        tags: vec![format!("team:{name}")],
    })
}

/// A red guard at the origin facing north, with `behaviour` and a rifle, and a blue character
/// `range_m` to the north: still, unarmed, in plain view at half the guard's view range.
fn post(behaviour: Behaviour, range_m: f64) -> (World, EntityId, EntityId) {
    let mut w = range();
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                view_range_m: 2.0 * range_m,
                ..behaviour
            }),
        ],
    );
    let blue = soldier(&mut w, "blue", [0.0, 0.0, -range_m], vec![team("blue")]);
    (w, guard, blue)
}

/// The state of the guard's brain.
fn state(sim: &Sim, guard: EntityId) -> BrainState {
    sim.brain(guard).unwrap().state
}

/// Whether the guard fired since the events were last taken.
fn fired(sim: &mut Sim, guard: EntityId) -> bool {
    sim.take_fired()
        .iter()
        .any(|s| s.entity == guard && s.fired.fires())
}

#[test]
fn an_enemy_in_plain_view_is_spotted_in_the_spot_time_and_not_before() {
    let (w, guard, blue) = post(
        Behaviour {
            spot_time_s: 2.0,
            reaction_s: 0.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    sim.step(118);
    assert!(
        matches!(state(&sim, guard), BrainState::Alert { target, .. } if target == blue),
        "it tracks the enemy it has not spotted: {:?}",
        state(&sim, guard)
    );
    assert!(
        !fired(&mut sim, guard),
        "nothing fired before it is spotted"
    );
    sim.step(3);
    assert_eq!(
        state(&sim, guard),
        BrainState::Engage { target: blue },
        "spotted two seconds after it came in view, to a tick"
    );
    assert!(fired(&mut sim, guard), "it fires once it is spotted");
}

#[test]
fn a_lower_skill_takes_longer_to_spot() {
    let (w, guard, blue) = post(
        Behaviour {
            spot_time_s: 2.0,
            reaction_s: 0.0,
            skill: 0.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    sim.step(238);
    assert!(
        !fired(&mut sim, guard),
        "at skill 0 the spot time doubles: nothing before four seconds"
    );
    sim.step(4);
    assert_eq!(
        state(&sim, guard),
        BrainState::Engage { target: blue },
        "spotted four seconds after it came in view"
    );
    assert!(fired(&mut sim, guard));
}

#[test]
fn the_reaction_time_counts_from_noticing_and_firing_waits_for_spotted() {
    // Spotted in a second; its reaction time of three seconds decides when it fires. The
    // reaction counts from noticing the enemy, a quarter of the way to spotting it: a quarter
    // of a second in.
    let (w, guard, blue) = post(
        Behaviour {
            spot_time_s: 1.0,
            reaction_s: 3.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    sim.step(61);
    assert!(
        matches!(state(&sim, guard), BrainState::Alert { target, .. } if target == blue),
        "spotted, but still waiting out its reaction time"
    );
    assert!(!fired(&mut sim, guard));
    sim.step(132);
    assert!(
        !fired(&mut sim, guard),
        "not before three and a quarter seconds"
    );
    sim.step(4);
    assert!(
        fired(&mut sim, guard),
        "three and a quarter seconds after it came in view, to a tick"
    );
    assert_eq!(state(&sim, guard), BrainState::Engage { target: blue });

    // The other way round: a reaction time shorter than the spot time waits for the spot.
    let (w, guard, _) = post(
        Behaviour {
            spot_time_s: 2.0,
            reaction_s: 0.5,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    sim.step(118);
    assert!(
        !fired(&mut sim, guard),
        "the reaction time is over, the spot is not"
    );
    sim.step(3);
    assert!(fired(&mut sim, guard));
}

#[test]
fn a_target_behind_a_wall_is_never_spotted() {
    let (mut w, guard, _) = post(
        Behaviour {
            spot_time_s: 1.0,
            reaction_s: 0.0,
            ..Behaviour::default()
        },
        150.0,
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [40.0, 30.0, 1.0],
        [0.0, 0.0, -75.0],
        0.0,
        true,
    );
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..10 {
        sim.step(60);
        assert!(!fired(&mut sim, guard), "it never fires through a wall");
    }
    assert_eq!(
        state(&sim, guard),
        BrainState::Guard,
        "it never even noticed the enemy"
    );
}

#[test]
fn a_behaviour_that_sets_none_of_the_numbers_reacts_at_once_as_before() {
    let (w, guard, blue) = post(
        Behaviour {
            reaction_s: 0.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    sim.step(2);
    assert_eq!(
        state(&sim, guard),
        BrainState::Engage { target: blue },
        "known at first sight"
    );
    assert!(fired(&mut sim, guard));
}

#[test]
fn the_same_fight_gives_the_same_hash_every_tick() {
    // Two guards with skill numbers against two blues who also have them: a fight in which
    // knowledge, settling and stress all move.
    let mut w = range();
    soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                spot_time_s: 1.0,
                reaction_s: 0.3,
                aim_settle_s: 2.0,
                aim_error_floor_mrad: 1.0,
                courage: 0.2,
                ..Behaviour::default()
            }),
        ],
    );
    soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -150.0],
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "blue".into(),
                spot_time_s: 1.5,
                reaction_s: 0.3,
                skill: 0.7,
                precision: 0.8,
                calm_s: 10.0,
                ..Behaviour::default()
            }),
        ],
    );
    let mut a = Sim::new(w.clone()).unwrap();
    let mut b = Sim::new(w).unwrap();
    for _ in 0..20 {
        a.step(15);
        b.step(15);
        assert_eq!(a.state_hash(), b.state_hash(), "tick {}", a.tick());
    }
    let mut hashes = Vec::new();
    let mut c = Sim::new(a.world().clone()).unwrap();
    for _ in 0..20 {
        c.step(15);
        hashes.push(c.state_hash());
    }
    assert!(
        hashes
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 10,
        "the state moves: {hashes:?}"
    );
}

/// What the guard knows of the blue character.
fn knowledge(sim: &Sim, guard: EntityId, blue: EntityId) -> f64 {
    sim.ai(guard).unwrap().knows(blue)
}

/// Steps `sim` to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    sim.step(u32::try_from(to - sim.tick()).unwrap_or(0));
}

#[test]
fn knowledge_rises_by_its_closed_form_and_never_above_one() {
    let (w, guard, blue) = post(
        Behaviour {
            spot_time_s: 2.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(
        knowledge(&sim, guard, blue),
        0.0,
        "nothing before the first tick"
    );
    assert_eq!(sim.ai(guard).unwrap().alertness, Alertness::Safe);
    // In plain view at half the range: a 120th of what it takes to spot it, a tick.
    for n in [1u64, 30, 60, 119] {
        step_to(&mut sim, n);
        let k = knowledge(&sim, guard, blue);
        assert!((k - n as f64 / 120.0).abs() < 1e-9, "tick {n}: {k}");
    }
    step_to(&mut sim, 122);
    assert_eq!(
        knowledge(&sim, guard, blue),
        1.0,
        "spotted: never above one"
    );
    let ai = sim.ai(guard).unwrap();
    assert_eq!(ai.alertness, Alertness::Combat, "it reacts to an enemy");
    assert!(ai.knowledge.get(&blue).unwrap().seen);
    assert_eq!(ai.aim_target, Some(blue));
    // Its aim has settled since it noticed the enemy, a quarter of the way in (tick 31).
    let ticks = ai.aim_settled_s / DT;
    assert!((90.9..=91.1).contains(&ticks), "{ticks}");
}

#[test]
fn knowledge_fades_with_calm_s_and_the_enemy_is_forgotten() {
    let (w, guard, blue) = post(
        Behaviour {
            spot_time_s: 1.0,
            calm_s: 4.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 61);
    assert_eq!(knowledge(&sim, guard, blue), 1.0);
    assert_eq!(sim.ai(guard).unwrap().alertness, Alertness::Combat);
    // The enemy is gone from its view: far out of range, wherever it looks from now on.
    let mut moved = sim.world().clone();
    moved.entity_mut(blue).unwrap().position = [400.0, 0.0, 400.0];
    sim.replace_world(moved).unwrap();
    // Out of sight from the next tick on: it searches where it last saw the enemy.
    step_to(&mut sim, 62);
    assert!(
        matches!(state(&sim, guard), BrainState::Search { .. }),
        "it lost sight: {:?}",
        state(&sim, guard)
    );
    for n in [60u64, 120, 239] {
        step_to(&mut sim, 62 + n);
        let k = knowledge(&sim, guard, blue);
        assert!(
            (k - (1.0 - (n + 1) as f64 * DT / 4.0)).abs() < 1e-9,
            "{n} ticks after it lost sight: {k}"
        );
        assert_eq!(
            sim.ai(guard).unwrap().alertness,
            Alertness::Aware,
            "it searches"
        );
    }
    step_to(&mut sim, 62 + 242);
    assert!(
        !sim.ai(guard).unwrap().knowledge.contains_key(&blue),
        "forgotten once it faded to nothing: {:?}",
        sim.ai(guard).unwrap().knowledge
    );
    // The search over and nothing known, heard or felt: safe again.
    step_to(&mut sim, 62 + 242 + 950);
    assert_eq!(sim.ai(guard).unwrap().alertness, Alertness::Safe);
    assert!(
        matches!(state(&sim, guard), BrainState::Return | BrainState::Guard),
        "{:?}",
        state(&sim, guard)
    );
}

/// A guard at the origin facing north with `behaviour`, and a metre beside the line 50 m to
/// its south, behind its back, a shooter that fires north past it: a gun on a post when
/// `on_a_post`, else a blue character through its input. The round passes the guard in the
/// fifth tick after the shot (it slows on the way). The guard is an agent's (taken over by an
/// input that keeps it facing north): its behaviour decides nothing, so it never turns to the
/// shot and never sees the shooter, but it still feels the round.
fn near_miss(on_a_post: bool, behaviour: Behaviour) -> (Sim, EntityId, EntityId) {
    let mut w = range();
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![Component::Behaviour(behaviour)],
    );
    let shooter = if on_a_post {
        w.add_entity(EntityDraft {
            name: "gun".into(),
            position: [1.0, 0.0, 50.0],
            components: vec![Component::Launcher(rifle())],
            ..EntityDraft::default()
        })
        .unwrap()
    } else {
        soldier(
            &mut w,
            "blue",
            [1.0, 0.0, 50.0],
            vec![team("blue"), Component::Launcher(rifle())],
        )
    };
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    assert_eq!(sim.ai(guard).unwrap().stress, 0.0);
    sim.set_input(guard, Input::default()).unwrap();
    if on_a_post {
        sim.fire(shooter, Some(0.0), Some(0.0)).unwrap();
    } else {
        sim.set_input(
            shooter,
            Input {
                fire: true,
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                ..Input::default()
            },
        )
        .unwrap();
    }
    sim.step(5);
    if !on_a_post {
        sim.set_input(shooter, Input::default()).unwrap();
    }
    (sim, guard, shooter)
}

#[test]
fn a_near_miss_stresses_a_character_without_courage_and_the_stress_decays() {
    let (mut sim, guard, _) = near_miss(
        true,
        Behaviour {
            courage: 0.0,
            ..Behaviour::default()
        },
    );
    let after = sim.ai(guard).unwrap().stress;
    assert!(
        (0.22..=0.23).contains(&after),
        "a round a metre beside the chest: {after}"
    );
    // Under the stress of a near miss, a character an agent drives is aware without deciding.
    assert!(sim.ai(guard).unwrap().stress > 0.1);
    assert_eq!(sim.ai(guard).unwrap().alertness, Alertness::Aware);
    sim.step(60);
    let later = sim.ai(guard).unwrap().stress;
    assert!(
        (after - later - 60.0 * STRESS_RECOVERY_PER_S * DT).abs() < 1e-9,
        "{after} -> {later}"
    );
    sim.step(300);
    assert_eq!(sim.ai(guard).unwrap().stress, 0.0, "it recovers to nothing");
}

#[test]
fn courage_shrugs_the_near_miss_off() {
    let (sim, guard, _) = near_miss(
        true,
        Behaviour {
            courage: 1.0,
            spot_time_s: 1.0,
            ..Behaviour::default()
        },
    );
    assert_eq!(sim.ai(guard).unwrap().stress, 0.0);
}

#[test]
fn an_enemy_near_miss_makes_the_shooter_known_and_it_aware() {
    let (sim, guard, blue) = near_miss(
        false,
        Behaviour {
            team: "red".into(),
            spot_time_s: 1.0,
            calm_s: 10.0,
            ..Behaviour::default()
        },
    );
    assert!(!sim.sees(guard, blue), "the shooter is behind its back");
    let ai = sim.ai(guard).unwrap();
    let known = ai.knowledge.get(&blue).expect("it knows its shooter");
    assert!(known.knowledge >= REACT_KNOWLEDGE, "{known:?}");
    assert!(!known.seen, "known from the round, not from sight");
    assert!(
        (known.last_known[0] - 1.0).abs() < 1e-9 && (known.last_known[2] - 50.0).abs() < 1e-9,
        "where the shooter stands: {:?}",
        known.last_known
    );
    assert_eq!(ai.alertness, Alertness::Aware, "a near miss, no contact");
}

#[test]
fn a_behaviour_that_stops_setting_the_numbers_drops_what_it_knew() {
    let (w, guard, blue) = post(
        Behaviour {
            spot_time_s: 1.0,
            ..Behaviour::default()
        },
        150.0,
    );
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 61);
    assert_eq!(knowledge(&sim, guard, blue), 1.0);
    let mut plain = sim.world().clone();
    let had = plain.entity(guard).unwrap().behaviour().unwrap().clone();
    plain
        .entity_mut(guard)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            spot_time_s: 0.0,
            ..had
        }));
    sim.replace_world(plain).unwrap();
    assert!(
        sim.ai(guard).is_none(),
        "nothing is kept once no number is set"
    );
    assert_eq!(state(&sim, guard), BrainState::Engage { target: blue });
    sim.step(2);
    assert!(fired(&mut sim, guard), "and it fights on as it always did");

    // The other way round: a behaviour that starts setting a number keeps knowledge from now on.
    let (w, guard, _) = post(Behaviour::default(), 150.0);
    let mut sim = Sim::new(w).unwrap();
    sim.step(2);
    assert!(sim.ai(guard).is_none());
    let mut skilled = sim.world().clone();
    let had = skilled.entity(guard).unwrap().behaviour().unwrap().clone();
    skilled
        .entity_mut(guard)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            spot_time_s: 1.0,
            ..had
        }));
    sim.replace_world(skilled).unwrap();
    let ai = sim.ai(guard).unwrap();
    assert!(ai.knowledge.is_empty());
    assert_eq!(ai.alertness, Alertness::Safe);
}

#[test]
fn the_knowledge_is_in_the_state_hash() {
    // Two fights the same but for the skill: at tick 30 both are alert on an enemy not yet
    // spotted, with the reaction time over (0) and the same input (aiming, not firing); what
    // they know differs (half against a third of the way), so the hashes differ only because
    // the knowledge is hashed.
    let fight = |skill| {
        Sim::new(
            post(
                Behaviour {
                    spot_time_s: 1.0,
                    reaction_s: 0.0,
                    skill,
                    ..Behaviour::default()
                },
                150.0,
            )
            .0,
        )
        .unwrap()
    };
    let mut a = fight(1.0);
    let mut b = fight(0.5);
    a.step(30);
    b.step(30);
    assert_eq!(
        state(&a, a.brains().next().unwrap().0),
        state(&b, b.brains().next().unwrap().0),
        "the same state and the same input"
    );
    assert_ne!(a.state_hash(), b.state_hash());
}
