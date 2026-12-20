//! Concealment as cover (`docs/design/ai.md`, `docs/design/ballistics.md`, *Cover in
//! vegetation*): the cover query reports what the plants take away from the threats' sight,
//! and hard cover comes before concealment; a behaviour without hard cover in reach hides in a
//! bush, where a distant enemy never gets to know it while in the open it would; a weight of 0
//! never takes a plant; hidden in the leaves it holds its fire until the enemy is close or
//! engages it, and neither a shot it hears nor the enemy it cannot see draws it out.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, pos, settle};
use gamecraft_sim::ai::{REACT_KNOWLEDGE, SPOTTED};
use gamecraft_sim::cover::{self, CoverAsk, CoverPoint, CoverSource, DEFAULT_CONCEALMENT_WEIGHT};
use gamecraft_sim::{BrainState, CoverPhase, PlantSpecies, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher, Plant,
    ShapeKind, Tags, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The species of these tests: a bush 3 m wide and tall whose leaves are 4 per metre, and the
/// same bush with half the leaves (2 per metre): about 110 m of sight out of it, 15 m of
/// being seen into it.
fn species() -> Arc<BTreeMap<String, PlantSpecies>> {
    let table = [("bush", [3.0, 3.0], 4.0), ("thinbush", [3.0, 3.0], 2.0)];
    Arc::new(
        table
            .iter()
            .map(|(id, size_m, density_per_m)| {
                (
                    id.to_string(),
                    PlantSpecies {
                        size_m: *size_m,
                        crown_base_m: 0.0,
                        trunk_radius_m: None,
                        density_per_m: *density_per_m,
                        deciduous: false,
                        hedge: false,
                    },
                )
            })
            .collect(),
    )
}

/// A flat field of 300 m square at height 0, by day, without wind.
fn field() -> World {
    let mut world = World::new("field", 11);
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

fn team(name: &str) -> Component {
    Component::Tags(Tags {
        tags: vec![format!("team:{name}")],
    })
}

fn tough() -> Component {
    Component::Health(Health {
        max: 1e6,
        current: 1e6,
        ..Health::default()
    })
}

/// A rifle that fires a round a second, without spread, heard 400 m around.
fn rifle() -> Component {
    Component::Launcher(Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 1.0,
        magazine: 250,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        ..Launcher::default()
    })
}

/// A character that takes a thousand hits, facing `yaw_deg`, with `extra` components.
fn soldier(
    w: &mut World,
    name: &str,
    at: [f64; 3],
    yaw_deg: f64,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![Component::Character(Character::default()), tough()];
    components.extend(extra);
    add(w, name, at, yaw_deg, components)
}

/// A red guard at `at` facing north with the AI numbers, a 10 m search for cover and no
/// reaction time, its behaviour tuned by `tune`, with `extra` components.
fn hider(
    w: &mut World,
    at: [f64; 3],
    tune: impl FnOnce(Behaviour) -> Behaviour,
    extra: Vec<Component>,
) -> EntityId {
    soldier(
        w,
        "guard",
        at,
        0.0,
        vec![
            Component::Behaviour(tune(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                reaction_s: 0.0,
                spot_time_s: 0.5,
                cover_search_m: 10.0,
                ..Behaviour::default()
            })),
            team("red"),
        ]
        .into_iter()
        .chain(extra)
        .collect(),
    )
}

/// A blue guard at `at` facing south that sees well but reacts only after 100 s (so it never
/// engages in these tests) and forgets what it saw in 10 s.
fn watcher(w: &mut World, at: [f64; 3]) -> EntityId {
    soldier(
        w,
        "blue",
        at,
        180.0,
        vec![
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "blue".into(),
                spot_time_s: 30.0,
                reaction_s: 100.0,
                calm_s: 10.0,
                ..Behaviour::default()
            }),
            team("blue"),
        ],
    )
}

/// A blue soldier with a rifle and no behaviour of its own: it fires only when told.
fn armed(w: &mut World, name: &str, at: [f64; 3], yaw_deg: f64) -> EntityId {
    soldier(w, name, at, yaw_deg, vec![rifle(), team("blue")])
}

/// The wall of `it/cover.rs`: 3 m wide (x), 2.2 m high and 1 m thick, 2.5 m east and 3 m
/// north of the origin: its south side is hidden from a threat to the north.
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

fn threat_at(point: [f64; 3]) -> gamecraft_sim::cover::Threat {
    gamecraft_sim::cover::Threat {
        point,
        entity: None,
    }
}

/// Asks for the cover of a character standing at the origin, searched 10 m around, against
/// `threats`.
fn ask(threats: &[gamecraft_sim::cover::Threat]) -> CoverAsk<'_> {
    CoverAsk {
        me: None,
        feet: [0.0, 0.0, 0.0],
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m: 10.0,
        threats,
        friends: &[],
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
    }
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (a[0] - b[0]).abs() < 1e-6 && (a[2] - b[2]).abs() < 1e-6
}

/// Steps `sim` to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    sim.step(u32::try_from(to.saturating_sub(sim.tick())).unwrap_or(0));
}

/// Steps to `to`, draining what was fired on the way; how many rounds left the muzzles.
fn shots_until(sim: &mut Sim, to: u64) -> usize {
    let mut n = 0;
    while sim.tick() < to {
        sim.step(1);
        n += sim.take_fired().len();
    }
    n
}

/// The first tick at which `f` holds, stepping up to `until`; `None` when it never does.
fn first_tick(sim: &mut Sim, until: u64, mut f: impl FnMut(&Sim) -> bool) -> Option<u64> {
    while sim.tick() < until {
        if f(sim) {
            return Some(sim.tick());
        }
        sim.step(1);
    }
    f(sim).then_some(sim.tick())
}

#[test]
fn the_query_reports_concealment_in_and_behind_a_bush() {
    // A bush 3 m east of where the character stands; a threat 40 m to the north.
    let mut w = field();
    plant(&mut w, "Bush", [3.0, 0.0, 0.0], "bush");
    let threats = [threat_at([0.0, 1.17, -40.0])];
    let mut sim = Sim::new(w.clone()).unwrap();
    settle(&mut sim);
    // Without a table of species no plant is a candidate, and nothing is concealed.
    let bare = sim.cover(&ask(&threats));
    assert!(!bare.is_empty());
    assert!(bare.iter().all(|c| c.source != CoverSource::Plant));
    assert!(bare.iter().all(|c| c.concealment == 0.0));
    // With the table: in the bush the threat's lines to the eyes and the chest run through
    // three metres of leaves: nearly all it could see is taken away, and none of it is cover.
    sim.set_plant_species(species());
    let found = sim.cover(&ask(&threats));
    let plants: Vec<&CoverPoint> = found
        .iter()
        .filter(|c| c.source == CoverSource::Plant)
        .collect();
    assert_eq!(plants.len(), 2, "{found:?}");
    let in_it = plants
        .iter()
        .find(|c| near(c.point, [3.0, 0.0, 0.0]))
        .unwrap();
    assert_eq!(in_it.protection, 0.0);
    assert!(in_it.concealment > 0.99, "{in_it:?}");
    assert_eq!(in_it.reachable, Some(true));
    // Behind the bush as the threat sees it: on the far side of the crown from the threat,
    // just clear of the leaves, where the line to the threat runs through the crown.
    let behind = plants
        .iter()
        .find(|c| !near(c.point, [3.0, 0.0, 0.0]))
        .unwrap();
    let (dx, dz) = (behind.point[0] - 3.0, behind.point[2]);
    assert!(dz > 1.5 && dx.abs() < 0.2, "{behind:?}");
    assert_eq!(behind.protection, 0.0);
    assert!(behind.concealment > 0.9, "{behind:?}");
    // Concealment ranks: both come before every point with nothing to hide behind, and the
    // nearer one, in the bush, first.
    let best = found.first().unwrap();
    assert!(near(best.point, [3.0, 0.0, 0.0]), "{best:?}");
    assert!(best.score > behind.score, "{best:?} {behind:?}");
    let last_concealing = found.iter().rposition(|c| c.concealment > 0.0).unwrap();
    assert!(
        found[last_concealing + 1..]
            .iter()
            .all(|c| c.concealment == 0.0 && c.protection == 0.0 && c.score < behind.score),
        "{found:?}"
    );
    // The document and the running world agree.
    let document = cover::evaluate_world(&w, None, &species(), &ask(&threats));
    assert_eq!(found, document);
}

#[test]
fn hard_cover_comes_before_concealment() {
    // A bush 3 m west, and the wall of `it/cover.rs` 2.5 m east and 3 m north: its south
    // side is hidden from a threat to the north, and the bush stands clear of its shadow.
    let mut w = field();
    plant(&mut w, "Bush", [-3.0, 0.0, 0.0], "bush");
    wall(&mut w);
    let threats = [threat_at([0.0, 1.17, -40.0])];
    let mut sim = Sim::new(w.clone()).unwrap();
    sim.set_plant_species(species());
    settle(&mut sim);
    let found = sim.cover(&ask(&threats));
    // Every protecting point ranks before every point that only conceals.
    let best = found.first().unwrap();
    assert_eq!(best.source, CoverSource::Solid, "{best:?}");
    assert_eq!(best.protection, 1.0);
    assert!(best.point[2] > -3.0, "south of the wall: {best:?}");
    let last_protecting = found.iter().rposition(|c| c.protection > 0.0).unwrap();
    let first_concealing = found
        .iter()
        .position(|c| c.protection == 0.0 && c.concealment > 0.0)
        .unwrap();
    assert!(last_protecting < first_concealing, "{found:?}");
    // A weight of 0 scores the leaves at nothing: the same choice as without a table, and
    // every other point scored exactly as without one.
    let mut blind = ask(&threats);
    blind.concealment_weight = 0.0;
    let sighted = sim.cover(&blind);
    let bare = cover::evaluate_world(&w, None, &BTreeMap::new(), &ask(&threats));
    assert_eq!(
        sighted.first().map(|c| c.point),
        bare.first().map(|c| c.point)
    );
    // Where a point is, whether it is a plant's, whether it was reached, whether it has a
    // peek, and its score.
    type Row = ([f64; 2], bool, Option<bool>, bool, f64);
    let compact = |list: &[CoverPoint]| -> Vec<Row> {
        list.iter()
            .map(|c| {
                (
                    [c.point[0], c.point[2]],
                    c.source == CoverSource::Plant,
                    c.reachable,
                    c.peek.is_some(),
                    (c.score * 1000.0).round() / 1000.0,
                )
            })
            .collect()
    };
    // The same points in the same order, reached and peeked the same, scored the same; only
    // the concealment they report is more, where a line to the threat crosses the bush.
    assert_eq!(compact(&sighted), compact(&bare));
    assert!(sighted.iter().any(|c| c.concealment > 0.9));
    assert!(bare.iter().all(|c| c.concealment == 0.0));
}

#[test]
fn a_guard_without_hard_cover_hides_in_a_bush_and_is_not_spotted_from_afar() {
    const RUN: u64 = 900;
    let hides = |weight: f64| {
        let mut w = field();
        plant(&mut w, "Bush", [3.0, 0.0, 0.0], "bush");
        let guard = hider(
            &mut w,
            [0.0, 0.0, 0.0],
            |b| Behaviour {
                concealment_weight: weight,
                calm_s: 120.0,
                ..b
            },
            vec![],
        );
        let blue = watcher(&mut w, [0.0, 0.0, -60.0]);
        let mut sim = Sim::new(w).unwrap();
        sim.set_plant_species(species());
        (sim, guard, blue)
    };
    let (mut sim, guard, blue) = hides(DEFAULT_CONCEALMENT_WEIGHT);
    // It knows the enemy at 60 m at once, and goes for the only cover in reach: the bush.
    let left = first_tick(&mut sim, 120, |s| {
        s.ai(guard).is_some_and(|a| {
            a.cover
                .is_some_and(|c| c.concealed() && near(c.at.point, [3.0, 0.0, 0.0]))
        })
    })
    .expect("it chooses the bush");
    assert!(left < 60, "at once: tick {left}");
    step_to(&mut sim, left + 5);
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue }
    );
    // In the bush it stays, hidden, for 15 s; the enemy gets to know it only while it
    // crossed the open, never as far as reacting to it (counted: every tick).
    let mut most_known: f64 = 0.0;
    let mut hidden_since = None;
    let mut tick = sim.tick();
    while tick < RUN {
        sim.step(1);
        tick = sim.tick();
        let ai = sim.ai(guard).unwrap();
        let cover = ai.cover.expect("it keeps its cover");
        let p = pos(&sim, guard);
        // Within the cover's arrival (0.35 m) of the bush's centre: arrived, and hidden.
        if (p[0] - 3.0) * (p[0] - 3.0) + p[2] * p[2] <= 0.35 * 0.35 {
            // The tick after it arrived (the phase changes at the next decision).
            if let Some(t0) = hidden_since {
                assert!(
                    tick <= t0 + 1 || matches!(cover.phase, CoverPhase::Hide { .. }),
                    "in the leaves it stays hidden and never peeks: {cover:?}"
                );
            }
            hidden_since.get_or_insert(tick);
        }
        most_known = most_known.max(sim.ai(blue).unwrap().knows(guard));
    }
    let since = hidden_since.expect("it reaches the bush");
    assert!(since < 120, "in the bush by tick {since}");
    assert!(most_known < REACT_KNOWLEDGE, "known at most {most_known}");
    assert!(matches!(sim.brain(blue).unwrap().state, BrainState::Guard));
    // It lost sight of the enemy from the leaves (40 m of sight out of a bush at 4 per
    // metre), and was not drawn out to look for it.
    assert!(
        !sim.sees(guard, blue),
        "it cannot see the enemy from the bush"
    );
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue }
    );
    // A weight of 0: no plant is a cover, it stays in the open, and the enemy gets to react
    // to it well within 15 s.
    let (mut sim, guard, blue) = hides(0.0);
    assert!(shots_until(&mut sim, 60) == 0);
    assert!(
        sim.ai(guard).unwrap().cover.is_none(),
        "nothing to hide behind"
    );
    let spotted = first_tick(&mut sim, RUN, |s| {
        s.ai(blue).unwrap().knows(guard) >= REACT_KNOWLEDGE
    })
    .expect("in the open it is known well enough to react to");
    assert!(
        matches!(sim.brain(blue).unwrap().state, BrainState::Alert { .. }),
        "{:?}",
        sim.brain(blue).unwrap().state
    );
    assert_eq!(
        pos(&sim, guard),
        [0.0, 0.0, 0.0],
        "it never left the origin"
    );
    assert!(spotted < RUN, "{spotted}");
}

#[test]
fn hidden_in_a_bush_it_holds_its_fire_until_the_enemy_is_close_or_engages_it() {
    const SHOT: u64 = 360;
    let mut w = field();
    plant(&mut w, "Bush", [3.0, 0.0, 0.0], "thinbush");
    // The guard stands in the bush: 110 m of sight out of it, 15 m of being seen into it.
    let guard = hider(&mut w, [3.0, 0.0, 0.0], |b| b, vec![rifle()]);
    let blue = armed(&mut w, "blue", [0.0, 0.0, -30.0], 180.0);
    let mut sim = Sim::new(w).unwrap();
    sim.set_plant_species(species());
    // It sees the enemy 30 m off and knows it fully, but holds its fire: beyond 20 m a shot
    // would only show it.
    let spotted = first_tick(&mut sim, 240, |s| {
        s.ai(guard).unwrap().knows(blue) >= SPOTTED
    })
    .expect("it knows the enemy fully");
    assert!(spotted < 120, "by tick {spotted}");
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue }
    );
    assert!(sim.ai(guard).unwrap().cover.is_some_and(|c| c.concealed()));
    assert!(shots_until(&mut sim, SHOT) == 0, "it holds its fire");
    // The enemy fires, wide of it: engaged (a shot shows its shooter for two seconds, and is
    // heard), the guard answers from the leaves without moving, then holds its fire again
    // once the two seconds are over.
    sim.fire(blue, Some(166.0), Some(0.0)).unwrap();
    assert!(shots_until(&mut sim, SHOT + 120) >= 1, "it answers");
    assert_eq!(pos(&sim, guard), [3.0, 0.0, 0.0], "it stayed in the bush");
    assert!(sim.ai(guard).unwrap().cover.is_some_and(|c| c.concealed()));
    let again = shots_until(&mut sim, SHOT + 120 + 240);
    assert!(again == 0, "it holds its fire again: {again}");
    // The enemy comes within 20 m: it fires.
    let mut close = sim.world().clone();
    close.entity_mut(blue).unwrap().position = [3.0, 0.0, -15.0];
    sim.replace_world(close).unwrap();
    assert!(
        shots_until(&mut sim, SHOT + 120 + 240 + 180) >= 1,
        "close enough to fire"
    );
}

#[test]
fn a_shot_heard_draws_a_character_out_of_cover_but_not_out_of_concealment() {
    // Hidden in the thin bush, with the enemy it knows 30 m off: a shot from the side, 60 m
    // away, is heard and it stays.
    let mut w = field();
    plant(&mut w, "Bush", [3.0, 0.0, 0.0], "thinbush");
    let guard = hider(&mut w, [3.0, 0.0, 0.0], |b| b, vec![rifle()]);
    let blue = watcher(&mut w, [0.0, 0.0, -30.0]);
    let gun = add(&mut w, "gun", [60.0, 0.0, 20.0], 0.0, vec![rifle()]);
    let mut sim = Sim::new(w).unwrap();
    sim.set_plant_species(species());
    step_to(&mut sim, 120);
    assert!(sim.ai(guard).unwrap().cover.is_some_and(|c| c.concealed()));
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 500);
    assert_eq!(pos(&sim, guard), [3.0, 0.0, 0.0], "it stayed in the leaves");
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue }
    );
    // The same guard with no bush to hide in searches the muzzle, as it always did (the blue
    // guard stands behind its back, 140 m south: neither sees the other).
    let mut w = field();
    let guard = hider(&mut w, [3.0, 0.0, 0.0], |b| b, vec![rifle()]);
    let _blue = watcher(&mut w, [0.0, 0.0, 140.0]);
    let gun = add(&mut w, "gun", [60.0, 0.0, 20.0], 0.0, vec![rifle()]);
    let mut sim = Sim::new(w).unwrap();
    sim.set_plant_species(species());
    step_to(&mut sim, 30);
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    step_to(&mut sim, 34);
    assert!(
        matches!(sim.brain(guard).unwrap().state, BrainState::Search { point, .. } if point == [60.0, 20.0]),
        "{:?}",
        sim.brain(guard).unwrap().state
    );
    // An enemy it cannot see any more does not draw it out either while it still knows it;
    // once what it knew of it faded, it goes to look where it last saw it.
    let mut w = field();
    plant(&mut w, "Bush", [3.0, 0.0, 0.0], "thinbush");
    let guard = hider(
        &mut w,
        [3.0, 0.0, 0.0],
        |b| Behaviour { calm_s: 4.0, ..b },
        vec![rifle()],
    );
    let blue = watcher(&mut w, [0.0, 0.0, -30.0]);
    let mut sim = Sim::new(w).unwrap();
    sim.set_plant_species(species());
    step_to(&mut sim, 60);
    assert!(sim.sees(guard, blue));
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue }
    );
    // The enemy drops out of sight (moved behind the guard's back, 140 m south): what it
    // knew fades over 4 s: hidden for those 4 s, then it goes to look.
    let mut far = sim.world().clone();
    far.entity_mut(blue).unwrap().position = [3.0, 0.0, 140.0];
    sim.replace_world(far).unwrap();
    assert!(!sim.sees(guard, blue));
    assert!(
        shots_until(&mut sim, 60 + 150) == 0,
        "it holds its fire, hidden"
    );
    assert_eq!(
        pos(&sim, guard),
        [3.0, 0.0, 0.0],
        "still in the leaves at tick {}",
        sim.tick()
    );
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue },
        "not drawn out while it still knows the enemy"
    );
    let now = sim.tick();
    let left = first_tick(&mut sim, now + 600, |s| {
        matches!(s.brain(guard).unwrap().state, BrainState::Search { point, .. } if point == [0.0, -30.0])
    })
    .expect("it goes to look once what it knew faded");
    assert!(
        left > 60 + 150 && left < 60 + 330,
        "once what it knew faded over calm_s: tick {left}"
    );
}
