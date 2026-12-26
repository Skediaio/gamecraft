//! What the search for cover costs when many men come under fire at once, in a town: the rays
//! cast, the places weighed and the solids looked at in every tick (numbers a machine can
//! check), and the time of the ticks (a number for the report, not asserted: a shared build
//! server's clock is not one).

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use std::time::Instant;

use common::add_shape;
use gamecraft_math::Rng;
use gamecraft_sim::ai::COVER_RAYS_PER_TICK;
use gamecraft_sim::cover::{CoverAsk, DEFAULT_CONCEALMENT_WEIGHT, Threat};
use gamecraft_sim::{CoverPhase, PlantSpecies, Sim, Stance};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher, Plant,
    ShapeKind, Terrain, TerrainSource, World,
};

/// The side of the town, metres.
const TOWN_M: f64 = 640.0;
/// Within this of the middle, in x and in z, is the fight; its solids are the same in a town
/// of any size.
const FIGHT_M: f64 = 100.0;
/// The houses stand on a grid of this step, metres, with streets of 8 m between them.
const BLOCK_M: f64 = 20.0;
/// The most lines one decision's searches cast on top of the tick's.
const ONE_DECISION_RAYS: u64 = 1500;
/// The seeds of the platoon's fight.
const FIGHTS: u64 = 192;
const FIRST_SEED: u64 = 1001;
/// Walls, crates and kerbs beside each house.
const PROPS: usize = 12;

/// A town of houses in rows, each with [`PROPS`] low walls and crates around it: about 13 000
/// solids over [`TOWN_M`]. Without `whole`, only those of the fight.
pub fn town(whole: bool) -> World {
    let mut w = World::new("town", 5);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    let half = (TOWN_M / BLOCK_M / 2.0) as i32;
    for i in -half..half {
        for j in -half..half {
            let middle = [
                (f64::from(i) + 0.5) * BLOCK_M,
                (f64::from(j) + 0.5) * BLOCK_M,
            ];
            if !whole && middle.iter().any(|v| v.abs() > FIGHT_M) {
                continue;
            }
            // Drawn for the house alone: the same house in either town.
            let mut rng = Rng::new((i64::from(i + 100) * 1000 + i64::from(j + 100)) as u64);
            let mut solid = |size: [f64; 3], at: [f64; 2]| {
                add_shape(&mut w, ShapeKind::Box, size, [at[0], 0.0, at[1]], 0.0, true);
            };
            solid([12.0, 6.0, 12.0], middle);
            for _ in 0..PROPS {
                // On the pavement around the house, 1 to 2 m off its walls.
                let along = rng.range(-7.5, 7.5);
                let off = if rng.range(0.0, 1.0) < 0.5 { -7.5 } else { 7.5 };
                let at = if rng.range(0.0, 1.0) < 0.5 {
                    [middle[0] + along, middle[1] + off]
                } else {
                    [middle[0] + off, middle[1] + along]
                };
                let tall = if rng.range(0.0, 1.0) < 0.5 { 1.0 } else { 1.9 };
                solid([rng.range(0.5, 2.0), tall, 0.4], at);
            }
        }
    }
    w
}

fn soldier(w: &mut World, name: String, at: [f64; 2], yaw_deg: f64, b: Behaviour) -> EntityId {
    w.add_entity(EntityDraft {
        name,
        position: [at[0], 0.0, at[1]],
        rotation_y_deg: yaw_deg,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health {
                max: 1e6,
                current: 1e6,
                ..Health::default()
            }),
            Component::Launcher(Launcher {
                muzzle_velocity_mps: 900.0,
                mass_kg: 0.004,
                ballistic_coefficient: 200.0,
                rate_s: 0.5,
                magazine: 30,
                reload_s: 3.0,
                damage_per_joule: 0.02,
                muzzle_height_m: 1.5,
                max_flight_s: 5.0,
                sound_range_m: 400.0,
                ..Launcher::default()
            }),
            Component::Behaviour(b),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A regular of `team` who guards his post, and looks for cover within `cover_search_m`.
fn regular(team: &str, cover_search_m: f64) -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Guard,
        team: team.into(),
        reaction_s: 0.6,
        spot_time_s: 1.0,
        skill: 0.5,
        precision: 0.5,
        aim_error_mrad: 6.0,
        aim_settle_s: 2.0,
        aim_error_floor_mrad: 2.0,
        courage: 0.5,
        view_range_m: 200.0,
        engage_range_m: 150.0,
        calm_s: 60.0,
        cover_search_m,
        ..Behaviour::default()
    }
}

/// `men` red soldiers in the streets of the fight, who look for cover within 12 m, and a blue
/// one to every four of them at the north end of the same streets, who fire first.
pub fn fight(w: &mut World, men: usize) -> Vec<EntityId> {
    // The streets that run north to south, x = -80, -60, .. 80, four men abreast.
    let street = |i: usize| -80.0 + 20.0 * (i % 9) as f64;
    let reds = (0..men)
        .map(|i| {
            let row = i / 9;
            let x = street(i) + if row.is_multiple_of(2) { -1.0 } else { 1.0 };
            soldier(
                w,
                format!("red {i}"),
                [x, 5.0 * row as f64],
                0.0,
                regular("red", 12.0),
            )
        })
        .collect();
    for i in 0..men / 4 {
        soldier(
            w,
            format!("blue {i}"),
            [street(i), -60.0 - 4.0 * (i / 9) as f64],
            180.0,
            regular("blue", 0.0),
        );
    }
    reds
}

/// The middle and the largest of `of`.
pub fn middle_and_worst(mut of: Vec<f64>) -> (f64, f64) {
    of.sort_by(f64::total_cmp);
    (
        of.get(of.len() / 2).copied().unwrap_or(0.0),
        of.last().copied().unwrap_or(0.0),
    )
}

/// The table: 20, 60 and 120 men who come under fire at once, over the first 10 s, in the
/// town and in the fight's part of it alone.
#[test]
#[ignore = "a measurement: minutes in a release build"]
fn many_men_come_under_fire_at_once() {
    for whole in [false, true] {
        for men in [20, 60, 120] {
            let mut w = town(whole);
            let solids = w.entities().count();
            let reds = fight(&mut w, men);
            let mut sim = Sim::new(w).unwrap();
            let mut ticks: Vec<[f64; 4]> = Vec::new();
            #[cfg(feature = "profile")]
            let stages = stages::start();
            for _ in 0..10 * 60 {
                let looked = sim.cover_solids();
                let from = Instant::now();
                sim.step(1);
                let ms = from.elapsed().as_secs_f64() * 1000.0;
                sim.take_events();
                sim.take_fired();
                let work = sim.tick_work();
                ticks.push([
                    work.cover_rays as f64,
                    work.cover_weighs as f64,
                    (sim.cover_solids() - looked) as f64,
                    ms,
                ]);
            }
            #[cfg(feature = "profile")]
            stages::say(&stages, ticks.len());
            let hidden = reds
                .iter()
                .filter(|&&id| {
                    sim.ai(id)
                        .and_then(|a| a.cover)
                        .is_some_and(|c| !matches!(c.phase, CoverPhase::Move { .. }))
                })
                .count();
            println!("LOAD {men} men, {solids} solids; at a cover after 10 s: {hidden}");
            for (k, what) in ["rays", "places", "solids", "ms"].iter().enumerate() {
                let all = middle_and_worst(ticks.iter().map(|t| t[k]).collect());
                let busy =
                    middle_and_worst(ticks.iter().filter(|t| t[1] > 0.0).map(|t| t[k]).collect());
                println!(
                    "LOAD   {what}: median {:.2}, median of the ticks that search {:.2}, worst {:.2}",
                    all.0, busy.0, all.1
                );
            }
            let quiet =
                middle_and_worst(ticks.iter().filter(|t| t[1] == 0.0).map(|t| t[3]).collect());
            println!(
                "LOAD   a tick without a search: median {:.2} ms, worst {:.2} ms",
                quiet.0, quiet.1
            );
        }
    }
}

/// A wood: the open field with a bush every so often over the fight, one to about 85 m².
fn wood() -> World {
    let mut w = crate::sight_load::open_field();
    let mut rng = Rng::new(77);
    for i in 0..260 {
        let at = [rng.range(-110.0, 110.0), 0.0, rng.range(-80.0, 60.0)];
        w.add_entity(EntityDraft {
            name: format!("bush {i}"),
            position: at,
            components: vec![Component::Plant(Plant {
                species: "bush".into(),
                seed: u64::try_from(i).unwrap(),
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// The species of the wood: a bush 3 m wide and tall whose leaves are 4 per metre.
fn wood_species() -> std::sync::Arc<std::collections::BTreeMap<String, PlantSpecies>> {
    std::sync::Arc::new(std::collections::BTreeMap::from([(
        "bush".to_string(),
        PlantSpecies {
            size_m: [3.0, 3.0],
            crown_base_m: 0.0,
            trunk_radius_m: None,
            density_per_m: 4.0,
            deciduous: false,
            hedge: false,
        },
    )]))
}

/// Hills: the open field as rolling land, 12 m of relief over features of 60 m.
fn hills() -> World {
    let mut w = crate::sight_load::open_field();
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Noise {
            seed: 5,
            relief_m: 12.0,
            feature_m: 60.0,
            octaves: 3,
            roughness: 0.5,
        },
        ..Default::default()
    });
    w
}

/// The columns of the table of the lines ([`the_lines_of_the_search_by_question`]).
const LINES: [&str; 19] = [
    "searches a tick",
    "lines a tick",
    "lines a search",
    "sight %",
    "relief %",
    "leaf %",
    "way %",
    "peek %",
    "seen %",
    "looked a line",
    "met a line",
    "boxes a line",
    "again %",
    "shared %",
    "clash %",
    "thrown %",
    "places a search",
    "solids a search",
    "ms",
];

/// What one tick that searched for cover did, a column of [`LINES`] each.
fn lines_of(w: gamecraft_sim::cover::CoverWork, ms: f64) -> [f64; 19] {
    let rays = w.rays as f64;
    let share = |n: u64| 100.0 * n as f64 / rays;
    let searches = w.searches as f64;
    [
        searches,
        rays,
        rays / searches,
        share(w.sight),
        share(w.relief),
        share(w.leaf),
        share(w.way),
        share(w.peek),
        share(w.seen),
        w.looked as f64 / rays,
        w.met as f64 / rays,
        w.boxed as f64 / rays,
        share(w.again),
        share(w.shared),
        share(w.clash),
        share(w.thrown),
        w.weighs as f64 / searches,
        w.solids as f64 / searches,
        ms,
    ]
}

/// The table of the lines of the search for cover: by the question they ask, what a line
/// looks at, how many were asked before in the tick, and how many were spent on places that
/// could not win any more; the middle and the worst of the ticks that searched, over the
/// first 10 s, in a town, in the open, in a town of men with a shape, on hills and in a wood,
/// at 24, 60 and 120 men. A line is counted, never timed; the ms are for the report.
#[test]
#[ignore = "a measurement: minutes in a release build"]
fn the_lines_of_the_search_by_question() {
    for scene in ["town", "field", "town, men with a shape", "hills", "wood"] {
        for men in [24, 60, 120] {
            let mut w = match scene {
                "field" => crate::sight_load::open_field(),
                "hills" => hills(),
                "wood" => wood(),
                _ => town(false),
            };
            fight(&mut w, men);
            if scene.ends_with("shape") {
                crate::sight_load::embodied(&mut w);
            }
            let mut sim = Sim::new(w).unwrap();
            if scene == "wood" {
                sim.set_plant_species(wood_species());
            }
            let mut ticks: Vec<[f64; 19]> = Vec::new();
            for _ in 0..10 * 60 {
                let from = Instant::now();
                sim.step(1);
                let ms = from.elapsed().as_secs_f64() * 1000.0;
                sim.take_events();
                sim.take_fired();
                let work = sim.tick_cover_work();
                if work.searches > 0 {
                    ticks.push(lines_of(work, ms));
                }
            }
            print!(
                "LINES {scene}, {men} men: {} ticks searched of 600; ",
                ticks.len()
            );
            for (k, what) in LINES.iter().enumerate() {
                let (middle, worst) = middle_and_worst(ticks.iter().map(|t| t[k]).collect());
                if k > 0 {
                    print!("; ");
                }
                print!("{what} {middle:.2} (worst {worst:.2})");
            }
            let all = sim.cover_work();
            println!(
                "; in all: sight {} %, leaf {} %, again {} %, shared {} %, clash {} %, thrown {} %; a line \
                 looked at {:.2}, asked {:.2} boxes",
                100.0 * all.sight as f64 / all.rays as f64,
                100.0 * all.leaf as f64 / all.rays as f64,
                100.0 * all.again as f64 / all.rays as f64,
                100.0 * all.shared as f64 / all.rays as f64,
                100.0 * all.clash as f64 / all.rays as f64,
                100.0 * all.thrown as f64 / all.rays as f64,
                all.looked as f64 / all.rays as f64,
                all.boxed as f64 / all.rays as f64
            );
        }
    }
}

/// One question at one place, asked in the whole town and in the fight's part of it: the
/// rays, the places and the solids looked at are the same: what a question costs is what lies
/// around it, not the size of the world.
#[test]
fn one_question_in_a_large_town_and_in_a_small_one() {
    let mut asked = Vec::new();
    for whole in [false, true] {
        let mut w = town(whole);
        let solids = w.entities().count();
        fight(&mut w, 20);
        let sim = Sim::new(w).unwrap();
        let threats = [Threat {
            point: [0.0, 1.6, -60.0],
            entity: None,
        }];
        let ask = CoverAsk {
            me: None,
            feet: [1.0, 0.0, 5.0],
            height_m: 1.8,
            chest_m: 1.17,
            eye_m: 1.6,
            radius_m: 0.3,
            search_m: 12.0,
            threats: &threats,
            friends: &[],
            concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
            towards: None,
            upright: 1.0,
            seated: None,
        };
        let from = Instant::now();
        let mut work = None;
        for _ in 0..50 {
            work = Some(sim.cover_counted(&ask).1);
        }
        let work = work.unwrap();
        asked.push((work.rays, work.weighs, work.solids));
        println!(
            "LOAD one question, {solids} solids: {:.3} ms, {:?}",
            from.elapsed().as_secs_f64() * 1000.0 / 50.0,
            work
        );
    }
    // Ten times the solids, and not one more looked at.
    assert_eq!(asked.first(), asked.last());
}

/// A platoon that comes under fire in the open: 24 men who look for cover, between low walls
/// and houses, and `shooters` in the open 70 m up the field who fire first. Counted over
/// 60 s: how many of either side go down, and when the last man had his first cover.
pub fn platoon(seed: u64, shooters: u32) -> (World, Vec<EntityId>, Vec<EntityId>) {
    let mut w = World::new("field", seed);
    w.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    for i in 0..9 {
        let x = -48.0 + 12.0 * f64::from(i);
        let (size, z) = match i % 3 {
            0 => ([6.0, 1.0, 0.4], -4.0),
            1 => ([5.0, 4.0, 5.0], -7.0),
            _ => ([3.0, 1.9, 0.5], 6.0),
        };
        add_shape(&mut w, ShapeKind::Box, size, [x, 0.0, z], 0.0, true);
    }
    let reds = (0..24)
        .map(|i| {
            let at = [-46.0 + 4.0 * f64::from(i), 4.0 * f64::from(i % 3)];
            let id = soldier(&mut w, format!("red {i}"), at, 0.0, regular("red", 12.0));
            mortal(&mut w, id);
            id
        })
        .collect();
    let blues = (0..shooters)
        .map(|i| {
            let at = [-45.0 + 90.0 / f64::from(shooters) * f64::from(i), -70.0];
            let id = soldier(&mut w, format!("blue {i}"), at, 180.0, regular("blue", 0.0));
            mortal(&mut w, id);
            id
        })
        .collect();
    (w, reds, blues)
}

/// Gives `id` a health of 100.
fn mortal(w: &mut World, id: EntityId) {
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Health(Health {
            max: 100.0,
            current: 100.0,
            ..Health::default()
        }));
}

/// What the wait for a turn costs in a fight of many, over [`FIGHTS`] seeds: the means with
/// their standard errors, which are the noise; against a few shooters and against more than
/// it can beat.
#[test]
#[ignore = "a measurement: minutes in a release build"]
fn a_platoon_fights_from_cover_over_seeds() {
    for shooters in [9, 16] {
        a_platoon_against(shooters);
    }
}

fn a_platoon_against(shooters: u32) {
    let fights: Vec<_> = (0..FIGHTS / 16)
        .flat_map(|round| {
            let running: Vec<_> = (0..16)
                .map(|k| {
                    let seed = FIRST_SEED + round * 16 + k;
                    std::thread::spawn(move || one_platoon(seed, shooters))
                })
                .collect();
            running.into_iter().map(|t| t.join().unwrap())
        })
        .collect();
    let mean = |of: fn(&[f64; 4]) -> f64| {
        let n = fights.len() as f64;
        let mean = fights.iter().map(of).sum::<f64>() / n;
        let spread = fights
            .iter()
            .map(|f| (of(f) - mean) * (of(f) - mean))
            .sum::<f64>()
            / (n - 1.0);
        (mean, (spread / n).sqrt())
    };
    let (men, fell, till) = (mean(|f| f[0]), mean(|f| f[1]), mean(|f| f[2]));
    println!(
        "FIGHT of 24 men {:.2} +- {:.2} fall, of {shooters} shooters {:.2} +- {:.2}; all shooters down in \
         {} of {FIGHTS}, all men in {}; {:.1} ticks from the first cover to the last man's; \
         most rays in a tick {}",
        men.0,
        men.1,
        fell.0,
        fell.1,
        fights
            .iter()
            .filter(|f| f[1] == f64::from(shooters))
            .count(),
        fights.iter().filter(|f| f[0] == 24.0).count(),
        till.0,
        fights.iter().map(|f| f[3]).fold(0.0, f64::max),
    );
}

/// One fight: men down, shooters down, the ticks from the first cover to the last man's, the
/// most rays in a tick.
pub fn one_platoon(seed: u64, shooters: u32) -> [f64; 4] {
    let (w, reds, blues) = platoon(seed, shooters);
    let mut sim = Sim::new(w).unwrap();
    let mut covered = std::collections::BTreeSet::new();
    let (mut first, mut last, mut worst) = (None, 0u64, 0u64);
    for _ in 0..60 * 60 {
        sim.step(1);
        sim.take_events();
        sim.take_fired();
        worst = worst.max(sim.tick_work().cover_rays);
        for &id in &reds {
            if sim.ai(id).is_some_and(|a| a.cover.is_some()) && covered.insert(id) {
                first.get_or_insert(sim.tick());
                last = sim.tick();
            }
        }
    }
    let down = |ids: &[EntityId]| {
        ids.iter()
            .filter(|&&id| sim.world().entity(id).is_none_or(|e| e.is_down()))
            .count() as f64
    };
    [
        down(&reds),
        down(&blues),
        (last - first.unwrap_or(last)) as f64,
        worst as f64,
    ]
}

/// Asked at once by everybody, the search is spread: no tick casts more than its lines and one
/// decision's more, everybody has searched within two seconds, the longest waiting first, and
/// the same world gives the same state.
#[test]
fn a_tick_searches_within_its_lines_and_nobody_waits_for_ever() {
    let (w, reds, _) = platoon(1, 9);
    let run = || {
        let mut sim = Sim::new(w.clone()).unwrap();
        let mut longest = 0;
        let mut waited = 0;
        for _ in 0..60 * 20 {
            sim.step(1);
            let work = sim.tick_work();
            assert!(
                work.cover_rays <= COVER_RAYS_PER_TICK + ONE_DECISION_RAYS,
                "tick {}: {} lines",
                sim.tick(),
                work.cover_rays
            );
            for &id in &reds {
                if let Some(since) = sim.ai(id).and_then(|a| a.cover_waits_since) {
                    waited += 1;
                    longest = longest.max(sim.tick() - since);
                }
            }
        }
        (sim.state_hash(), longest, waited)
    };
    let (hash, longest, waited) = run();
    println!("SPREAD the longest wait {longest} ticks, {waited} ticks waited in all");
    assert!(waited > 0, "24 men at once are more than a tick's lines");
    assert!(longest <= 120, "one waited {longest} ticks");
    assert_eq!(run(), (hash, longest, waited));
}

/// The turns are state of the simulation: a copy made while men wait goes on to the same hash,
/// tick by tick.
#[test]
fn a_copy_made_while_men_wait_goes_on_as_the_original() {
    let (w, reds, _) = platoon(1, 9);
    let mut sim = Sim::new(w).unwrap();
    let waiting = |sim: &Sim| {
        reds.iter()
            .filter(|&&id| sim.ai(id).is_some_and(|a| a.cover_waits_since.is_some()))
            .count()
    };
    for _ in 0..60 * 20 {
        sim.step(1);
        if waiting(&sim) > 1 {
            break;
        }
    }
    assert!(waiting(&sim) > 1, "nobody waits");
    let mut copy = sim.clone();
    for _ in 0..120 {
        assert_eq!(copy.state_hash(), sim.state_hash(), "tick {}", sim.tick());
        sim.step(1);
        copy.step(1);
    }
    assert_eq!(copy.state_hash(), sim.state_hash());
}

/// Whoever asked first is served first: while one waits, nobody who asked later searches
/// before him.
#[test]
fn the_longest_waiting_searches_first() {
    let (w, reds, _) = platoon(1, 9);
    let mut sim = Sim::new(w).unwrap();
    let mut served = 0;
    for _ in 0..60 * 20 {
        let waits = |sim: &Sim| -> Vec<(u64, EntityId)> {
            let mut all: Vec<_> = reds
                .iter()
                .filter_map(|&id| Some((sim.ai(id)?.cover_waits_since?, id)))
                .collect();
            all.sort_unstable();
            all
        };
        let before = waits(&sim);
        sim.step(1);
        let after = waits(&sim);
        // Those still waiting with their old turn are the last of the line, never one from
        // its middle while a later one was served.
        let kept: Vec<_> = before
            .iter()
            .filter(|t| after.contains(t))
            .copied()
            .collect();
        assert_eq!(
            kept,
            before[before.len() - kept.len()..],
            "tick {}: {before:?}",
            sim.tick()
        );
        served += before.len() - kept.len();
    }
    assert!(served > 0, "somebody waited and had his turn");
}

/// While he waits his turn he does not stand in the open: he fires back or he is on his way
/// down.
#[test]
fn he_does_not_stand_in_the_open_while_he_waits() {
    let (w, reds, _) = platoon(1, 9);
    let mut sim = Sim::new(w).unwrap();
    let mut looked = 0;
    for _ in 0..60 * 20 {
        sim.step(1);
        for &id in &reds {
            let waits = sim
                .ai(id)
                .is_some_and(|a| a.cover.is_none() && a.cover_waits_since.is_some());
            if !waits || sim.world().entity(id).is_none_or(|e| e.is_down()) {
                continue;
            }
            looked += 1;
            let input = sim.input(id).unwrap();
            assert!(
                input.fire || input.stance != Stance::Stand,
                "tick {}: {id} stands and waits: {input:?}",
                sim.tick()
            );
            assert_eq!((input.forward, input.right), (0.0, 0.0), "{input:?}");
        }
    }
    assert!(looked > 0, "somebody waits");
}

/// Where the time goes, stage by stage (`cargo test --features profile`).
#[cfg(feature = "profile")]
pub mod stages {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    pub type Sums = Rc<RefCell<BTreeMap<&'static str, Duration>>>;

    /// Adds up the time of the stages of this thread's ticks from here on.
    pub fn start() -> Sums {
        let sums: Sums = Rc::default();
        let (into, mut last) = (sums.clone(), Instant::now());
        gamecraft_sim::profile::set_hook(Some(Box::new(move |stage| {
            let now = Instant::now();
            *into.borrow_mut().entry(stage).or_default() += now - last;
            last = Instant::now();
        })));
        sums
    }

    /// The sums so far as milliseconds, which start again from nothing.
    pub fn take(sums: &Sums) -> BTreeMap<&'static str, f64> {
        std::mem::take(&mut *sums.borrow_mut())
            .into_iter()
            .map(|(stage, t)| (stage, t.as_secs_f64() * 1000.0))
            .collect()
    }

    /// Prints the sums as milliseconds a tick, the largest first, and stops adding.
    pub fn say(sums: &Sums, ticks: usize) {
        gamecraft_sim::profile::set_hook(None);
        let mut of: Vec<(&str, f64)> = sums
            .borrow()
            .iter()
            .map(|(stage, t)| (*stage, t.as_secs_f64() * 1000.0 / ticks as f64))
            .collect();
        of.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (stage, ms) in of.iter().take(8) {
            println!("LOAD   stage {stage}: {ms:.3} ms a tick");
        }
    }
}
