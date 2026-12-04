//! Cover (`docs/design/ai.md`): the query finds the point behind a wall that the threat
//! cannot see, with a way there and a peek, on the document as in the running world, on a
//! budget and best first; and a behaviour with `cover_search_m` runs there, hides, peeks and
//! fires, stays down under suppression, and never takes cover without a threat or without
//! the number.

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
use gamecraft_sim::ai::{self, COVER_EVAL_TICKS, COVER_MOVE_MAX_S, HIDE_S, PEEK_S, SUPPRESSED_AT};
use gamecraft_sim::cover::{
    self, CoverAsk, CoverPoint, CoverSource, DEFAULT_COVER_SEARCH_M, MAX_COVER_CANDIDATES,
    MAX_COVER_THREATS, Threat,
};
use gamecraft_sim::{Ai, BrainState, CoverPhase, DT, InCover, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    ShapeKind, Tags, Terrain, TerrainSource, World,
};

/// A flat range of 1 km in daylight, without wind.
fn range() -> World {
    let mut w = World::new("cover", 13);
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

/// A rifle that fires `rate_s` rounds a second, without spread.
fn rifle(rate_s: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s,
        magazine: 250,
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
    let mut components = vec![Component::Character(Character::default())];
    if !extra.iter().any(|c| matches!(c, Component::Health(_))) {
        components.push(Component::Health(Health::default()));
    }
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

/// The wall of every test: 3 m wide (x), 2.2 m high and 1 m thick, 2.5 m east and 3 m north
/// of where the guard stands.
fn wall(w: &mut World) -> EntityId {
    add_shape(
        w,
        ShapeKind::Box,
        [3.0, 2.2, 1.0],
        [2.5, 0.0, -3.0],
        0.0,
        true,
    )
}

/// A red guard at the origin facing north, with `behaviour` and a rifle, the wall, and a
/// blue character 40 m to the north that sees the guard (the wall is beside the line). The
/// blue character takes a thousand hits before it goes down: a fight that lasts.
fn fight(tune: impl FnOnce(Behaviour) -> Behaviour) -> (World, EntityId, EntityId, EntityId) {
    let mut w = range();
    let base = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 1.0,
        cover_search_m: 10.0,
        ..Behaviour::default()
    };
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(rifle(1.0)),
            Component::Behaviour(tune(base)),
        ],
    );
    let wall = wall(&mut w);
    let blue = soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -40.0],
        vec![
            team("blue"),
            Component::Health(Health {
                max: 1e6,
                current: 1e6,
                ..Health::default()
            }),
        ],
    );
    (w, guard, blue, wall)
}

/// The cover the guard chose.
fn cover(sim: &Sim, guard: EntityId) -> Option<InCover> {
    sim.ai(guard).unwrap().cover
}

/// Steps `sim` to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    sim.step(u32::try_from(to - sim.tick()).unwrap_or(0));
}

/// Whether the guard fired since the events were last taken.
fn fired(sim: &mut Sim, guard: EntityId) -> bool {
    sim.take_fired()
        .iter()
        .any(|s| s.entity == guard && s.fired.fires())
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn a_wall_hides_the_point_behind_it_and_where_it_stands_is_seen() {
    // A wall on its own, with a character 40 m north of it as the threat.
    let mut world = range();
    wall(&mut world);
    let threat = Threat {
        point: [0.0, 1.17, -40.0],
        entity: None,
    };
    let ask = CoverAsk {
        me: None,
        feet: [0.0, 0.0, 0.0],
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 15.0,
        threats: &[threat],
        friends: &[],
    };
    let sim = Sim::new(world).unwrap();
    let found = sim.cover(&ask);
    assert!(!found.is_empty());
    let best = found.first().expect("a best");
    assert_eq!(best.source, CoverSource::Solid, "{best:?}");
    assert_eq!(best.protection, 1.0, "{best:?}");
    assert_eq!(best.reachable, Some(true));
    assert!(
        best.point[2] > -3.0,
        "on the near side of the wall: {best:?}"
    );
    assert!(best.point[0] > 1.0 && best.point[0] < 4.0, "{best:?}");
    assert!(best.peek.is_some(), "it can step out to fire: {best:?}");
    let here = found
        .iter()
        .find(|c| c.source == CoverSource::Here)
        .expect("where it stands is a candidate");
    assert_eq!(here.protection, 0.0, "{here:?}");
    assert!(here.score < best.score);
}

#[test]
fn the_query_on_the_document_and_in_the_running_world_agree() {
    let (w, _, _, _) = fight(|b| b);
    let threats = [
        Threat {
            point: [0.0, 1.17, -40.0],
            entity: None,
        },
        Threat {
            point: [20.0, 1.17, 20.0],
            entity: None,
        },
    ];
    let ask = CoverAsk {
        me: None,
        feet: [0.0, 0.0, 0.0],
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 15.0,
        threats: &threats,
        friends: &[[0.5, 0.5]],
    };
    let sim = Sim::new(w.clone()).unwrap();
    let running = sim.cover(&ask);
    let document = cover::evaluate_world(&w, None, &ask);
    assert_eq!(running.len(), document.len());
    assert_eq!(running, document);
}

#[test]
fn the_query_is_on_a_budget_and_the_best_come_first() {
    let (w, _, _, _) = fight(|b| b);
    let threats: Vec<Threat> = (0..6)
        .map(|i| Threat {
            point: [10.0 * f64::from(i) - 25.0, 1.2, -40.0],
            entity: None,
        })
        .collect();
    let ask = CoverAsk {
        me: None,
        feet: [0.0; 3],
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 15.0,
        threats: &threats,
        friends: &[],
    };
    let sim = Sim::new(w).unwrap();
    let found = sim.cover(&ask);
    assert!(!found.is_empty() && found.len() <= MAX_COVER_CANDIDATES);
    assert!(
        found.windows(2).all(|w| w[0].score >= w[1].score),
        "best first: {found:?}"
    );
    // Most four threats are weighed: a protection is in quarters.
    for c in &found {
        let quarters = c.protection * MAX_COVER_THREATS as f64;
        assert!((quarters - quarters.round()).abs() < 1e-9, "{c:?}");
    }
    assert!(found.iter().any(|c| c.protection > 0.0), "{found:?}");
}

#[test]
fn without_threats_or_with_numbers_that_are_not_there_nothing() {
    let (w, _, _, _) = fight(|b| b);
    let ask = CoverAsk {
        me: None,
        feet: [0.0; 3],
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 15.0,
        threats: &[],
        friends: &[],
    };
    let sim = Sim::new(w).unwrap();
    assert!(sim.cover(&ask).is_empty());
    assert!(
        sim.cover(&CoverAsk {
            search_m: 0.0,
            ..ask
        })
        .is_empty()
    );
    assert!(
        sim.cover(&CoverAsk {
            search_m: f64::NAN,
            ..ask
        })
        .is_empty()
    );
    let threat = Threat {
        point: [f64::NAN; 3],
        entity: None,
    };
    assert!(
        sim.cover(&CoverAsk {
            threats: &[threat],
            ..ask
        })
        .is_empty()
    );
    assert_eq!(DEFAULT_COVER_SEARCH_M, 15.0);
}

#[test]
fn a_behaviour_with_cover_search_runs_to_cover_hides_peeks_and_fires() {
    let (w, guard, blue, wall) = fight(|b| b);
    let mut sim = Sim::new(w).unwrap();
    let wall_at = sim.world().entity(wall).unwrap().position;
    // Known a quarter of the way in a few ticks: alert, and a cover chosen at once: behind
    // the wall, on its side (south of it: the enemy is north), protected from the enemy.
    step_to(&mut sim, 4);
    let c = cover(&sim, guard).expect("a cover");
    assert_eq!(c.at.protection, 1.0, "{c:?}");
    assert!(
        c.at.point[2] > wall_at[2] && (c.at.point[0] - wall_at[0]).abs() < 1.5,
        "behind the wall, on its side: {:?}",
        c.at.point
    );
    assert!(matches!(c.phase, CoverPhase::Move { .. }), "{c:?}");
    assert!(c.at.peek.is_some(), "{c:?}");
    // It runs there and does not fire on the way.
    step_to(&mut sim, 90);
    let at = sim.world().entity(guard).unwrap().position;
    assert!(
        horizontal(at, c.at.point) <= 2.0 * ai::COVER_ARRIVE_M,
        "at its cover: {at:?} against {:?}",
        c.at.point
    );
    let hiding = cover(&sim, guard).expect("still in cover");
    assert!(
        matches!(hiding.phase, CoverPhase::Hide { .. }),
        "{hiding:?}"
    );
    assert!(!fired(&mut sim, guard), "nothing fired before a peek");
    // Hidden: it does not see the enemy, and the enemy does not see it.
    assert!(!sim.sees(guard, blue));
    assert!(!sim.sees(blue, guard));
    // After the hide time it steps out and fires.
    step_to(&mut sim, 90 + 60 * 3);
    let peeking = cover(&sim, guard).expect("still in cover");
    assert!(
        matches!(peeking.phase, CoverPhase::Peek { .. }),
        "{peeking:?}"
    );
    let mut fired_at = None;
    for _ in 0..120 {
        sim.step(1);
        if fired(&mut sim, guard) {
            fired_at = Some(sim.tick());
            break;
        }
    }
    let fired_at = fired_at.expect("it fires from its peek");
    assert!(
        sim.sees(guard, blue),
        "seeing the enemy it fires at, at tick {fired_at}"
    );
    // And it goes back down, and out again: the cycle.
    let mut phases = Vec::new();
    for _ in 0..400 {
        sim.step(1);
        if let Some(c) = cover(&sim, guard) {
            let name = match c.phase {
                CoverPhase::Move { .. } => "move",
                CoverPhase::Hide { .. } => "hide",
                CoverPhase::Peek { .. } => "peek",
            };
            if phases.last() != Some(&name) {
                phases.push(name);
            }
        }
    }
    assert!(
        phases.contains(&"hide") && phases.contains(&"peek"),
        "{phases:?}"
    );
    // The enemy gone: nothing to hide from, it lets the cover go, searches where the enemy
    // was for its search time and walks back to its post.
    let mut moved = sim.world().clone();
    moved.remove_entity(blue);
    sim.replace_world(moved).unwrap();
    sim.step(1);
    assert!(cover(&sim, guard).is_none());
    let mut back = None;
    for _ in 0..60 * 60 {
        sim.step(1);
        if sim.brain(guard).unwrap().state == BrainState::Guard {
            back = Some(sim.tick());
            break;
        }
    }
    let back = back.expect("back at its post within a minute");
    assert!(back >= 60 * 15, "it searched first: {back}");
}

#[test]
fn the_same_fight_from_cover_gives_the_same_hash_and_the_same_cover() {
    let run = || {
        let (w, guard, _, _) = fight(|b| b);
        let mut sim = Sim::new(w).unwrap();
        sim.step(400);
        (
            sim.state_hash(),
            cover(&sim, guard),
            sim.ai(guard).unwrap().clone(),
        )
    };
    let (hash_a, cover_a, ai_a) = run();
    let (hash_b, cover_b, ai_b) = run();
    assert_eq!(hash_a, hash_b);
    assert_eq!(cover_a, cover_b);
    assert_eq!(ai_a, ai_b);
}

#[test]
fn under_suppression_it_stays_down_until_it_recovers() {
    let (mut w, guard, blue, _) = fight(|b| Behaviour { courage: 0.0, ..b });
    // A gun a metre east of the guard, 50 m south of it, firing north past it ten times a
    // second: every round a near miss.
    let gun = w
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [1.0, 0.0, 50.0],
            components: vec![Component::Launcher(rifle(0.1))],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    // The gun opens up once the guard is in cover, and keeps it up for seven seconds.
    let mut next_shot = 200;
    for t in 0..620 {
        if sim.tick() >= next_shot && t < 600 {
            sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
            next_shot = sim.tick() + 6;
        }
        sim.step(1);
        if t == 400 {
            // The rounds pass far from its peek point, so the stress builds once it is back
            // down: whatever it fired from the peek before is not under suppression.
            let _ = fired(&mut sim, guard);
            assert!(
                sim.ai(guard).unwrap().stress >= SUPPRESSED_AT,
                "suppressed by now"
            );
        }
    }
    assert!(sim.ai(guard).unwrap().stress >= SUPPRESSED_AT, "suppressed");
    let c = cover(&sim, guard).expect("in cover");
    assert!(
        matches!(c.phase, CoverPhase::Hide { .. }),
        "it stays down: {c:?}"
    );
    assert!(!fired(&mut sim, guard), "nothing fired while suppressed");
    // The fire stops: the stress recovers, and within a few seconds it peeks again.
    for _ in 0..60 * 10 {
        sim.step(1);
    }
    let c = cover(&sim, guard).expect("still in cover");
    assert!(
        matches!(c.phase, CoverPhase::Peek { .. }),
        "it peeks once it has recovered: {c:?}"
    );
    assert!(sim.sees(guard, blue));
    assert!(fired(&mut sim, guard), "and fires");
}

#[test]
fn without_cover_search_or_without_a_threat_it_takes_no_cover() {
    // The number at 0: it fights in the open, as before.
    let (w, guard, _, _) = fight(|b| Behaviour {
        cover_search_m: 0.0,
        ..b
    });
    let mut sim = Sim::new(w).unwrap();
    sim.step(120);
    assert!(matches!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { .. }
    ));
    assert!(cover(&sim, guard).is_none());
    assert!(fired(&mut sim, guard));
    // A threat it never notices (behind a wall from the start): nothing to hide from.
    let (mut w, guard, blue, wall) = fight(|b| b);
    let at = w.entity(wall).unwrap().position;
    w.entity_mut(wall).unwrap().position = [0.0, at[1], at[2]];
    let _ = blue;
    let mut sim = Sim::new(w).unwrap();
    sim.step(120);
    assert_eq!(sim.brain(guard).unwrap().state, BrainState::Guard);
    assert!(cover(&sim, guard).is_none());
    // A fight that ends: the cover goes with it.
    let (w, guard, blue, _) = fight(|b| b);
    let mut sim = Sim::new(w).unwrap();
    sim.step(90);
    assert!(cover(&sim, guard).is_some());
    let mut moved = sim.world().clone();
    moved.remove_entity(blue);
    sim.replace_world(moved).unwrap();
    sim.step(2);
    assert!(cover(&sim, guard).is_none(), "no threat, no cover");
    assert!(matches!(
        sim.brain(guard).unwrap().state,
        BrainState::Search { .. } | BrainState::Return | BrainState::Guard
    ));
}

#[test]
fn the_move_phase_counts_down_from_the_move_time() {
    let (w, guard, _, _) = fight(|b| b);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 4);
    let c = cover(&sim, guard).expect("a cover");
    let CoverPhase::Move { left_s } = c.phase else {
        panic!("{c:?}")
    };
    assert!((left_s - (COVER_MOVE_MAX_S - DT)).abs() < 1e-9, "{left_s}");
    step_to(&mut sim, 5);
    let CoverPhase::Move { left_s } = cover(&sim, guard).unwrap().phase else {
        panic!()
    };
    assert!(
        (left_s - (COVER_MOVE_MAX_S - 2.0 * DT)).abs() < 1e-9,
        "{left_s}"
    );
    let _ = (COVER_EVAL_TICKS, HIDE_S, PEEK_S, SUPPRESSED_AT);
}

#[test]
fn what_a_behaviour_knows_are_its_threats_best_known_first() {
    let (w, guard, blue, _) = fight(|b| b);
    let mut sim = Sim::new(w).unwrap();
    assert!(sim.ai(guard).unwrap().threats().is_empty());
    sim.step(4);
    let threats = sim.ai(guard).unwrap().threats();
    assert_eq!(threats.len(), 1);
    assert_eq!(threats[0].entity, Some(blue));
    assert!((threats[0].point[2] + 40.0).abs() < 1e-9, "{threats:?}");
    let _: Ai = sim.ai(guard).unwrap().clone();
    let _: CoverPoint = cover(&sim, guard).unwrap().at;
    let _: EntityId = guard;
}
