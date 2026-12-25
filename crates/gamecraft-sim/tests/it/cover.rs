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
use gamecraft_sim::ai::{
    self, COVER_EVAL_TICKS, COVER_MOVE_MAX_S, HIDE_S, PEEK_FIRE_S, SUPPRESSED_AT,
};
use gamecraft_sim::cover::{
    self, CoverAsk, CoverPoint, CoverSource, DEFAULT_CONCEALMENT_WEIGHT, DEFAULT_COVER_SEARCH_M,
    MAX_COVER_CANDIDATES, MAX_COVER_THREATS, Threat,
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
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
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
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
    };
    let sim = Sim::new(w.clone()).unwrap();
    let running = sim.cover(&ask);
    let document = cover::evaluate_world(&w, None, &std::collections::BTreeMap::new(), &ask);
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
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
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
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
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

/// A soldier in cover fires from its **first** peek, by the engine's own numbers
/// (2026-12-06). A spot time of 2 s, a reaction of 0.6 s and a skill of 0.5 (every time half
/// again as long) against an exposed enemy 150 m away, in plain view at half the range: 3 s
/// of sight to spot it and 0.9 s to react. The fixed peek of 2.5 s it had before gave about
/// two seconds of sight once it had stepped out, so it ducked back before it could shoot and
/// came up against a peek that ended too early every time; now the peek is as long as the
/// step out, the spotting, the reaction and the fire (`ai::peek_s`), and the first shot
/// falls within the first peek, within 14 s of the first sight, at the same tick every run.
#[test]
fn a_soldier_in_cover_fires_from_its_first_peek_within_the_stated_time() {
    const RANGE_M: f64 = 150.0;
    const WITHIN_S: f64 = 14.0;
    let run = || {
        let (mut w, guard, blue, _) = fight(|b| Behaviour {
            spot_time_s: 2.0,
            reaction_s: 0.6,
            skill: 0.5,
            ..b
        });
        w.entity_mut(blue).unwrap().position = [0.0, 0.0, -RANGE_M];
        let mut sim = Sim::new(w).unwrap();
        let first_sight = sim.tick();
        let mut peeking_since = None;
        let mut ducked = false;
        let mut fired_at = None;
        let mut phases = Vec::new();
        for _ in 0..(60.0 * WITHIN_S) as u64 {
            sim.step(1);
            let phase = cover(&sim, guard).map(|c| c.phase);
            let name = match phase {
                Some(CoverPhase::Move { .. }) => "move",
                Some(CoverPhase::Hide { .. }) => "hide",
                Some(CoverPhase::Peek { .. }) => "peek",
                None => "none",
            };
            if phases.last() != Some(&name) {
                phases.push(name);
            }
            match phase {
                Some(CoverPhase::Peek { .. }) if peeking_since.is_none() => {
                    peeking_since = Some(sim.tick());
                }
                Some(CoverPhase::Hide { .. }) | None if peeking_since.is_some() => {
                    ducked = true;
                }
                _ => {}
            }
            if fired(&mut sim, guard) {
                fired_at = Some(sim.tick());
                break;
            }
        }
        (
            sim.state_hash(),
            first_sight,
            peeking_since,
            ducked,
            fired_at,
            phases,
        )
    };
    let (hash_a, _, peek_a, ducked_a, fired_a, phases) = run();
    let (hash_b, _, peek_b, _ducked_b, fired_b, _) = run();
    assert_eq!(hash_a, hash_b, "the same run gives the same hash");
    assert_eq!((peek_a, fired_a), (peek_b, fired_b), "at the same tick");
    assert!(phases.contains(&"peek"), "it peeks: {phases:?}");
    let peek_at = peek_a.expect("it peeks");
    let fired_at = fired_a.expect("it fires from a peek");
    assert!(
        !ducked_a,
        "it fires before it ducks back: peek at {peek_at}, fired at {fired_at}, {phases:?}"
    );
    assert!(fired_at >= peek_at);
    assert!(
        fired_at <= (WITHIN_S * 60.0) as u64,
        "within {WITHIN_S} s of the first sight: {fired_at}"
    );
    // What the numbers say: known a quarter of the way in 0.75 s, and the peek lasts the
    // step out, 3 s of sight, 0.9 s of reaction and 2 s of fire.
    let peek_s = ai::peek_s(
        &behaviour_of_skill(),
        0.0,
        300.0,
        RANGE_M,
        2.5,
        1.6,
        true,
        1.5,
    );
    assert!(peek_s > 2.5 + 3.0 + 0.9, "{peek_s}");
    assert!(
        (peek_s - (2.5 / 1.6 + 3.0 + 0.9 + PEEK_FIRE_S)).abs() < 1e-9,
        "{peek_s}"
    );
}

/// The behaviour of the soldier above: every time half again as long as at skill 1.
fn behaviour_of_skill() -> Behaviour {
    Behaviour {
        spot_time_s: 2.0,
        reaction_s: 0.6,
        skill: 0.5,
        ..Behaviour::default()
    }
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
        if t == 540 {
            // The rounds pass far from its peek point, so the stress builds once it is back
            // down: whatever it fired from the peek before is not under suppression (a peek
            // lasts the step out, the spotting, the reaction and the fire: under 4 s here).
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
    // The fire stops: the stress recovers, and within ten seconds it peeks again and fires at
    // the enemy it sees from there.
    let mut up = false;
    for _ in 0..60 * 10 {
        sim.step(1);
        let c = cover(&sim, guard).expect("still in cover");
        if fired(&mut sim, guard) {
            assert!(
                matches!(c.phase, CoverPhase::Peek { .. }),
                "it fires from its peek: {c:?}"
            );
            assert!(sim.sees(guard, blue));
            up = true;
        }
    }
    assert!(up, "it peeks once it has recovered, and fires");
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
    let _ = (COVER_EVAL_TICKS, HIDE_S, PEEK_FIRE_S, SUPPRESSED_AT);
}

#[test]
fn what_a_behaviour_knows_are_its_threats_best_known_first() {
    let (w, guard, blue, _) = fight(|b| b);
    let mut sim = Sim::new(w).unwrap();
    assert!(sim.ai(guard).unwrap().threats(|_| 0.0).is_empty());
    sim.step(4);
    let threats = sim.ai(guard).unwrap().threats(|_| 0.0);
    assert_eq!(threats.len(), 1);
    assert_eq!(threats[0].entity, Some(blue));
    assert!((threats[0].point[2] + 40.0).abs() < 1e-9, "{threats:?}");
    let _: Ai = sim.ai(guard).unwrap().clone();
    let _: CoverPoint = cover(&sim, guard).unwrap().at;
    let _: EntityId = guard;
}

/// A guard at the origin facing north with a rifle and a behaviour that looks for cover 10 m
/// around; a wall to the north-west, long enough to hide the west wall's west side from the
/// north; a wall to the west, far enough north to stay out of the line the shooter's round
/// takes to the guard; a wall to the east, beside the line to the north; a blue character 40 m
/// to the north (tough: a fight that lasts) and a blue shooter 35 m to the south-west, behind
/// the guard, with a rifle. The world, the guard, the one to the north, the shooter and the
/// west wall. `calm_s` is the behaviour's: how long what it knows of an enemy out of sight
/// takes to fade.
fn north_field(calm_s: f64) -> (World, EntityId, EntityId, EntityId, EntityId) {
    let mut w = range();
    let behaviour = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 1.0,
        cover_search_m: 10.0,
        calm_s,
        ..Behaviour::default()
    };
    let guard = soldier(
        &mut w,
        "guard",
        [0.0, 0.0, 0.0],
        vec![
            Component::Launcher(rifle(1.0)),
            Component::Behaviour(behaviour),
        ],
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [4.0, 2.2, 1.0],
        [-2.0, 0.0, -3.0],
        0.0,
        true,
    );
    let west = add_shape(
        &mut w,
        ShapeKind::Box,
        [1.0, 2.2, 3.0],
        [-2.5, 0.0, 4.5],
        0.0,
        true,
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [1.0, 2.2, 4.0],
        [3.0, 0.0, -0.5],
        0.0,
        true,
    );
    let tough = Component::Health(Health {
        max: 1e6,
        current: 1e6,
        ..Health::default()
    });
    let north = soldier(
        &mut w,
        "north",
        [3.0, 0.0, -40.0],
        vec![tough.clone(), team("blue")],
    );
    let shooter = soldier(
        &mut w,
        "shooter",
        [-30.0, 0.0, 18.0],
        vec![tough, team("blue"), Component::Launcher(rifle(1.0))],
    );
    (w, guard, north, shooter, west)
}

/// A cover is kept while the behaviour still knows its enemy, however little. The point it
/// picks is a few steps away: it is hidden within two seconds, with the enemy known a third
/// of the way, and with a calm of 8 s what it knows fades below the quarter a behaviour
/// reacts from before the first hide is over. It stays in cover all the same, the enemy still
/// a threat it hides from; then it peeks, sees the enemy again and fires.
/// peeks, sees the enemy again and fires.
#[test]
fn a_cover_is_kept_while_it_still_knows_the_enemy_however_little() {
    let (w, guard, blue, shooter, _) = north_field(8.0);
    let mut sim = Sim::new(w).unwrap();
    step_to(&mut sim, 5);
    let first = cover(&sim, guard).expect("a cover");
    assert_eq!(first.at.protection, 1.0, "{first:?}");
    assert!(horizontal(first.at.point, [0.0; 3]) <= 3.0, "{first:?}");
    let mut hidden_at = None;
    let mut low_at = None;
    for _ in 0..60 * 4 {
        sim.step(1);
        let c = cover(&sim, guard).expect("still in cover");
        let at = sim.world().entity(guard).unwrap().position;
        if hidden_at.is_none()
            && matches!(c.phase, CoverPhase::Hide { .. })
            && horizontal(at, c.at.point) <= 0.5
        {
            hidden_at = Some(sim.tick());
        }
        if sim.ai(guard).unwrap().best_known() < ai::REACT_KNOWLEDGE {
            low_at = Some((sim.tick(), c.phase));
            break;
        }
    }
    let hidden_at = hidden_at.expect("hidden at its point");
    let (low_at, phase) = low_at.expect("what it knew fell below the quarter while it hid");
    assert!(low_at >= hidden_at);
    assert!(matches!(phase, CoverPhase::Hide { .. }), "{phase:?}");
    // Still in cover, on the same point, with the enemy a threat it hides from.
    let c = cover(&sim, guard).expect("still in cover");
    assert!(
        horizontal(c.at.point, first.at.point) <= ai::COVER_ARRIVE_M,
        "{c:?}"
    );
    let threats = sim.ai(guard).unwrap().threats(|_| 0.0);
    assert!(
        threats.iter().any(|t| t.entity == Some(blue)),
        "{threats:?}"
    );
    assert!(
        threats.iter().all(|t| t.entity != Some(shooter)),
        "the shooter behind it is not known: {threats:?}"
    );
    // It peeks, sees the enemy and fires.
    let mut fired_at = None;
    for _ in 0..60 * 6 {
        sim.step(1);
        if fired(&mut sim, guard) {
            fired_at = Some(sim.tick());
            break;
        }
    }
    let fired_at = fired_at.expect("it fires from its peek");
    assert!(sim.sees(guard, blue), "seeing the enemy at tick {fired_at}");
}

/// Two guards side by side, an enemy 42 m to the west and a wall 8 m to the east. They want
/// the same point behind the wall first. The second then keeps 3 m from the first: a friend's
/// cover, and where it stands, scores less for it; and on one point the higher id is the one
/// that moves, so the two do not swap places in step for ever.
#[test]
fn friends_do_not_take_the_same_cover() {
    let mut w = range();
    let behaviour = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 1.0,
        cover_search_m: 15.0,
        ..Behaviour::default()
    };
    let facing_west = |w: &mut World, name: &str, at: [f64; 3], components: Vec<Component>| {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: at,
            rotation_y_deg: 90.0,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let kit = |b: &Behaviour| {
        vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::Launcher(rifle(1.0)),
            Component::Behaviour(b.clone()),
        ]
    };
    let first = facing_west(&mut w, "first", [2.0, 0.0, 0.0], kit(&behaviour));
    let second = facing_west(&mut w, "second", [2.0, 0.0, 0.6], kit(&behaviour));
    add_shape(
        &mut w,
        ShapeKind::Box,
        [1.0, 2.2, 3.0],
        [10.0, 0.0, 0.0],
        0.0,
        true,
    );
    let blue = facing_west(
        &mut w,
        "blue",
        [-40.0, 0.0, 0.3],
        vec![
            Component::Character(Character::default()),
            Component::Health(Health {
                max: 1e6,
                current: 1e6,
                ..Health::default()
            }),
            team("blue"),
        ],
    );
    let mut sim = Sim::new(w).unwrap();
    // 42 m away: known a quarter of the way in five ticks.
    assert!(
        sim.sees(first, blue) && sim.sees(second, blue),
        "both see it"
    );
    step_to(&mut sim, 5);
    let a = cover(&sim, first).expect("the first takes cover");
    let b = cover(&sim, second).expect("the second takes cover");
    assert!(
        horizontal(a.at.point, b.at.point) <= ai::COVER_ARRIVE_M,
        "as alike as this, they want the same point: {a:?} {b:?}"
    );
    // The next look: the second gives up the point to the first.
    step_to(&mut sim, u64::from(COVER_EVAL_TICKS) + 5 + 2);
    let a = cover(&sim, first).expect("still in cover");
    let b = cover(&sim, second).expect("still in cover");
    assert_eq!(a.at.protection, 1.0, "{a:?}");
    assert_eq!(b.at.protection, 1.0, "{b:?}");
    assert!(
        b.at.crowding > 0.0 || horizontal(a.at.point, b.at.point) > ai::COVER_ARRIVE_M,
        "{b:?}"
    );
    assert!(
        horizontal(a.at.point, b.at.point) > 0.3,
        "two points, not one: {a:?} {b:?}"
    );
    // And it stays that way, on the ground too, through the hides and the peeks: each at
    // its own point or on its own peek.
    step_to(&mut sim, 60 * 20);
    let a = cover(&sim, first).expect("still in cover");
    let b = cover(&sim, second).expect("still in cover");
    assert!(
        horizontal(a.at.point, b.at.point) > 0.3,
        "still two points: {a:?} {b:?}"
    );
    for (id, c) in [(first, a), (second, b)] {
        let at = sim.world().entity(id).unwrap().position;
        let near = |p: [f64; 3]| horizontal(at, p) <= 2.0 * ai::COVER_ARRIVE_M;
        assert!(
            near(c.at.point) || c.at.peek.is_some_and(near),
            "at its own, or on its own peek: {at:?} {c:?}"
        );
    }
    assert!(sim.world().entity(blue).is_some());
}

/// A cover a new threat can see into is given up for one neither threat can see. The guard
/// takes cover from an enemy to the north. A second enemy, south-west of it and out of its
/// field of view, fires a round that misses it by a metre: from then on the guard knows that
/// shooter where it stands, and at its next look its point protects from one enemy in two,
/// while a point behind the west wall protects from both: it moves. Until then it keeps the
/// cover it has, as good as any other: the point where it stands scores best of all once it
/// is there, and it does not move for that.
#[test]
fn a_cover_a_new_threat_sees_into_is_changed_for_one_neither_sees() {
    let (w, guard, north, shooter, _) = north_field(30.0);
    let mut sim = Sim::new(w).unwrap();
    // A hair over 40 m away: known a quarter of the way in five ticks.
    step_to(&mut sim, 5);
    let first = cover(&sim, guard).expect("a cover");
    assert_eq!(first.at.protection, 1.0, "{first:?}");
    assert!(
        first.at.point[2] > -2.5,
        "south of the north wall: {first:?}"
    );
    assert!(
        !sim.ai(guard).unwrap().knowledge.contains_key(&shooter),
        "the shooter is behind it, out of view"
    );
    step_to(&mut sim, 60 * 4);
    let kept = cover(&sim, guard).expect("still in cover");
    assert!(
        horizontal(kept.at.point, first.at.point) <= ai::COVER_ARRIVE_M,
        "it keeps the cover it has: {first:?} then {kept:?}"
    );
    assert_eq!(kept.at.protection, 1.0);
    // Hidden at its point (within two steps of it: where it stands counts as the cover), the
    // shooter fires a round a metre and a bit south of the guard: the wall to the west stays
    // out of that line.
    let mut hidden_at = None;
    for _ in 0..60 * 6 {
        sim.step(1);
        let c = cover(&sim, guard).expect("still in cover");
        let at = sim.world().entity(guard).unwrap().position;
        let at_cover = horizontal(at, c.at.point) <= 2.0 * ai::COVER_ARRIVE_M;
        if matches!(c.phase, CoverPhase::Hide { .. }) && at_cover {
            hidden_at = Some(at);
            break;
        }
    }
    let at = hidden_at.expect("hidden at its point within six seconds");
    let miss_by = [at[0], at[1], at[2] + 1.2];
    let from = sim.world().entity(shooter).unwrap().position;
    let yaw = gamecraft_math::yaw_of(miss_by[0] - from[0], miss_by[2] - from[2]).unwrap();
    let fired_at_tick = sim.tick();
    sim.fire(shooter, Some(yaw), Some(0.0)).unwrap();
    step_to(&mut sim, fired_at_tick + 3);
    let ai = sim.ai(guard).unwrap();
    let known = ai.knowledge.get(&shooter).expect("the shooter is known");
    assert!(
        known.knowledge >= ai::REACT_KNOWLEDGE && !known.seen,
        "{known:?}"
    );
    // Its courage is whole: the near miss does not stress it, it only knows the shooter.
    assert_eq!(ai.stress, 0.0, "{ai:?}");
    let mut changed = None;
    for _ in 0..60 * 8 {
        sim.step(1);
        let far = |c: &InCover| horizontal(c.at.point, first.at.point) > 2.0 * ai::COVER_ARRIVE_M;
        if let Some(c) = cover(&sim, guard).filter(far) {
            changed = Some((sim.tick(), c));
            break;
        }
    }
    let (tick, c) = changed.expect("it changes cover within eight seconds");
    // The peek it may be in when the shooter fires: the step out at a walking pace, the
    // spotting at 40 m in plain view, the reaction and the fire.
    let peek_s = ai::peek_s(
        &sim.world()
            .entity(guard)
            .unwrap()
            .behaviour()
            .unwrap()
            .clone(),
        0.0,
        300.0,
        40.0,
        2.5,
        1.6,
        true,
        1.0,
    );
    assert!(
        tick <= fired_at_tick + 3 + u64::from(COVER_EVAL_TICKS) + (peek_s * 60.0) as u64 + 60,
        "at its next look: {tick}"
    );
    assert_eq!(c.at.protection, 1.0, "{c:?}");
    assert!(
        matches!(c.phase, CoverPhase::Move { .. } | CoverPhase::Hide { .. }),
        "{c:?}"
    );
    // Against both threats, weighed as the behaviour weighs them, the new point protects
    // from both and the one it left from one in two.
    let threats = sim.ai(guard).unwrap().threats(|_| 0.0);
    assert_eq!(threats.len(), 2, "{threats:?}");
    let ask = CoverAsk {
        me: None,
        feet: c.at.point,
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 10.0,
        threats: &threats,
        friends: &[],
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
    };
    let found = sim.cover(&ask);
    let near = |p: [f64; 3]| {
        found
            .iter()
            .find(|f| horizontal(f.point, p) <= ai::COVER_ARRIVE_M)
            .map_or(0.0, |f| f.protection)
    };
    assert_eq!(near(c.at.point), 1.0, "{found:?}");
    assert!(
        (near(first.at.point) - 0.5).abs() < 1e-9,
        "seen into by the shooter, hidden from the north: {found:?}"
    );
    // It goes there.
    step_to(&mut sim, tick + 60 * 6);
    let now = sim.world().entity(guard).unwrap().position;
    assert!(
        horizontal(now, c.at.point) <= 2.0 * ai::COVER_ARRIVE_M,
        "at the new cover: {now:?} against {:?}",
        c.at.point
    );
    assert!(sim.world().entity(north).is_some());
}
