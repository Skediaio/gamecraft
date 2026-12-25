//! What a soldier does with his cover (`docs/design/ai.md`, *The cycle*): he goes back behind
//! it between his bursts, judged by sight and not by a distance, and fires from his peek;
//! where nothing hides him he fights from where he is. Measured over seeds in three scenes of
//! a street (the corner of a house, a low wall, a window), against a soldier with the same
//! numbers who stands in the open and fires back.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::ops::RangeInclusive;

use crate::common;

use common::add_shape;
use gamecraft_sim::{CoverPhase, EventKind, InCover, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    ShapeKind, Sound, Tags, Terrain, TerrainSource, World,
};

/// How far up the street the enemy stands, metres.
const ENEMY_M: f64 = 65.0;
/// The seeds the cycle's rules were written on.
const SEEDS: RangeInclusive<u64> = 1..=24;
/// Seeds nothing was tuned on, named before any of them was run (2026-12-25): what the rules
/// written on [`SEEDS`] are checked with. Whoever changes a rule after looking at them names
/// new ones.
const CHECK_SEEDS: RangeInclusive<u64> = 101..=124;

/// A scene of the street.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    /// The corner of a house beside him.
    Corner,
    /// A wall of a metre before him.
    LowWall,
    /// A wall with a window in it before him.
    Window,
}

const SCENES: [Scene; 3] = [Scene::Corner, Scene::LowWall, Scene::Window];

/// A flat field by day, without wind, with `scene` between its south and its north.
fn street(scene: Scene, seed: u64) -> World {
    let mut w = World::new("street", seed);
    w.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    let mut solid = |size: [f64; 3], at: [f64; 3]| {
        add_shape(&mut w, ShapeKind::Box, size, at, 0.0, true);
    };
    match scene {
        Scene::Corner => solid([10.0, 4.0, 8.0], [7.0, 0.0, -6.0]),
        Scene::LowWall => solid([8.0, 1.0, 0.4], [1.0, 0.0, -3.0]),
        Scene::Window => {
            // An opening 1.2 m wide, from 1 m to 2.1 m up, in a wall 8 m wide.
            solid([8.0, 1.0, 0.3], [0.0, 0.0, -3.0]);
            solid([8.0, 0.9, 0.3], [0.0, 2.1, -3.0]);
            solid([3.4, 1.1, 0.3], [-2.3, 1.0, -3.0]);
            solid([3.4, 1.1, 0.3], [2.3, 1.0, -3.0]);
        }
    }
    w
}

/// A rifle: a round each half second, 30 to a magazine.
fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 900.0,
        mass_kg: 0.004,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.5,
        rate_s: 0.5,
        magazine: 30,
        reload_s: 3.0,
        damage_per_joule: 0.02,
        muzzle_height_m: 1.5,
        max_flight_s: 5.0,
        sound_range_m: 400.0,
        ..Launcher::default()
    }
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

/// A character at `at` facing `yaw_deg` with `health` and `extra` components.
fn soldier(
    w: &mut World,
    name: &str,
    at: [f64; 3],
    yaw_deg: f64,
    health: f64,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(Health {
            max: health,
            current: health,
            ..Health::default()
        }),
    ];
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// `scene` with a red soldier who fights from cover and a blue one with the same numbers in
/// the open, who keeps his post when he loses sight of red, each with `health`.
fn duel(scene: Scene, seed: u64, health: f64) -> (World, EntityId, EntityId) {
    duel_with(scene, seed, health, 0.0)
}

/// [`duel`] with a blue soldier who, when he loses sight of red, goes to look for him where he
/// last saw him for `search_s`.
fn duel_with(scene: Scene, seed: u64, health: f64, search_s: f64) -> (World, EntityId, EntityId) {
    let mut w = street(scene, seed);
    let red = soldier(
        &mut w,
        "red",
        [0.0, 0.0, 0.0],
        0.0,
        health,
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(regular("red", 10.0)),
        ],
    );
    let blue = soldier(
        &mut w,
        "blue",
        [0.0, 0.0, -ENEMY_M],
        180.0,
        health,
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(Behaviour {
                search_s,
                ..regular("blue", 0.0)
            }),
        ],
    );
    (w, red, blue)
}

fn cover(sim: &Sim, id: EntityId) -> Option<InCover> {
    sim.ai(id).and_then(|a| a.cover)
}

/// What a fight came to.
#[derive(Clone, Copy, Debug, Default)]
struct Count {
    fired: u32,
    fired_hidden_phase: u32,
    given: u32,
    taken: u32,
    ticks: u32,
    seen: u32,
    rays: u64,
}

/// Steps the fight for `seconds`, counting from the tick red first reached his cover; stops
/// when one of the two is down.
fn count(sim: &mut Sim, red: EntityId, blue: EntityId, seconds: u32) -> Count {
    let mut c = Count::default();
    let mut there = false;
    for _ in 0..seconds * 60 {
        let phase = cover(sim, red).map(|c| c.phase);
        sim.step(1);
        there |= matches!(phase, Some(CoverPhase::Hide { .. }));
        for s in sim.take_fired() {
            if s.entity == red && s.fired.fires() {
                c.fired += 1;
                c.fired_hidden_phase += u32::from(matches!(phase, Some(CoverPhase::Hide { .. })));
            }
        }
        for e in sim.take_events() {
            if let EventKind::Hit {
                shooter,
                target: Some(target),
                ..
            } = &e.kind
            {
                c.given += u32::from(*shooter == red && *target == blue);
                c.taken += u32::from(*shooter == blue && *target == red);
            }
        }
        if there {
            c.ticks += 1;
            c.seen += u32::from(sim.sees(blue, red));
        }
        if [red, blue]
            .iter()
            .any(|&id| sim.world().entity(id).is_none_or(|e| e.is_down()))
        {
            break;
        }
    }
    c.rays = sim.cover_rays();
    c
}

/// The table: per scene, over the seeds, a fight of 40 s between two who do not go down, and
/// the same fight for life, against an enemy who keeps his post and one who comes to look.
#[test]
fn the_cycle_measured_over_seeds() {
    for (search_s, blue_does) in [(0.0, "stays"), (15.0, "comes")] {
        for scene in SCENES {
            measure(scene, SEEDS, search_s, blue_does);
        }
    }
}

/// The same table on [`CHECK_SEEDS`]: against an enemy who keeps his post he gives more than he
/// takes and is out of sight for a good part of the time, and against one who comes to look he
/// is hit hardly more often than he hits.
#[test]
fn the_cycle_holds_on_seeds_it_was_not_tuned_on() {
    for (search_s, blue_does, least) in [(0.0, "stays", 1.0), (15.0, "comes", 0.9)] {
        for scene in SCENES {
            let c = measure(scene, CHECK_SEEDS, search_s, blue_does);
            assert!(
                f64::from(c.given) >= least * f64::from(c.taken),
                "{scene:?}, blue {blue_does}: given {}, taken {}",
                c.given,
                c.taken
            );
            assert!(
                f64::from(c.seen) < 0.75 * f64::from(c.ticks),
                "{scene:?}, blue {blue_does}: in sight {} of {} ticks",
                c.seen,
                c.ticks
            );
        }
    }
}

/// One row of the table, and what the fights between two who do not go down came to.
fn measure(scene: Scene, seeds: RangeInclusive<u64>, search_s: f64, blue_does: &str) -> Count {
    let mut sum = Count::default();
    let (mut won, mut lost, mut both, mut neither) = (0, 0, 0, 0);
    for seed in seeds.clone() {
        let (w, red, blue) = duel_with(scene, seed, 1e6, search_s);
        let c = count(&mut Sim::new(w).unwrap(), red, blue, 40);
        sum.fired += c.fired;
        sum.fired_hidden_phase += c.fired_hidden_phase;
        sum.given += c.given;
        sum.taken += c.taken;
        sum.ticks += c.ticks;
        sum.seen += c.seen;
        sum.rays += c.rays;
        let (w, red, blue) = duel_with(scene, seed, 100.0, search_s);
        let mut sim = Sim::new(w).unwrap();
        count(&mut sim, red, blue, 120);
        let down = |id| sim.world().entity(id).is_none_or(|e| e.is_down());
        match (down(red), down(blue)) {
            (false, true) => won += 1,
            (true, false) => lost += 1,
            (true, true) => both += 1,
            _ => neither += 1,
        }
    }
    let share = f64::from(sum.seen) / f64::from(sum.ticks.max(1));
    println!(
        "TABLE {seeds:?} {scene:?}, blue {blue_does}: fired {} (while hiding {}), given {}, taken {}, \
         in sight {share:.2}, rays {}, won {won}, lost {lost}, \
         both down {both}, neither {neither}",
        sum.fired, sum.fired_hidden_phase, sum.given, sum.taken, sum.rays
    );
    sum
}

/// Puts `tag` on the entity `id`, beside those it has.
fn tag(w: &mut World, id: EntityId, tag: &str) {
    let e = w.entity_mut(id).unwrap();
    let mut tags = e.tags().to_vec();
    tags.push(tag.into());
    e.set_component(Component::Tags(Tags { tags }));
}

/// Between his bursts he is out of the enemy's sight, whatever he sees himself, and he fires
/// from his peek only: at the end of every pause behind his cover nobody sees him.
#[test]
fn he_goes_back_behind_his_cover_between_his_bursts() {
    for scene in SCENES {
        let (w, red, blue) = duel(scene, 3, 1e6);
        let mut sim = Sim::new(w).unwrap();
        let (mut peeks, mut fired, mut there, mut seen) = (0, 0, 0u32, 0u32);
        let mut before = None;
        for _ in 0..60 * 40 {
            let in_sight = sim.sees(blue, red);
            sim.step(1);
            let now = cover(&sim, red).map(|c| c.phase);
            let shots = sim
                .take_fired()
                .iter()
                .filter(|s| s.entity == red && s.fired.fires())
                .count();
            fired += shots;
            if matches!(before, Some(CoverPhase::Hide { .. })) {
                assert_eq!(shots, 0, "{scene:?}: fired behind his cover");
                if matches!(now, Some(CoverPhase::Peek { .. })) {
                    peeks += 1;
                    assert!(
                        !in_sight,
                        "{scene:?}, tick {}: seen at the end of his pause",
                        sim.tick()
                    );
                }
            }
            if peeks > 0 {
                there += 1;
                seen += u32::from(sim.sees(blue, red));
            }
            before = now;
        }
        assert!(peeks >= 4, "{scene:?}: {peeks} peeks in 40 s");
        assert!(fired >= 8, "{scene:?}: {fired} rounds in 40 s");
        let share = f64::from(seen) / f64::from(there.max(1));
        assert!(share < 0.75, "{scene:?}: in sight {share:.2} of the time");
    }
}

/// From wherever he starts and wherever the shooter stands in the street, he does not rest in
/// the shooter's sight a hand short of the place that hides him.
#[test]
fn he_does_not_stop_short_of_his_cover_in_the_shooter_s_sight() {
    let mut short = Vec::new();
    for from in [
        [-6.0, 1.0],
        [-3.0, 0.0],
        [-1.0, 0.0],
        [0.5, 3.0],
        [1.0, 0.0],
        [3.0, 5.0],
    ] {
        for blue_x in [-20.0, -10.0, -4.0, 0.0] {
            let (mut w, red, blue) = duel(Scene::Corner, 5, 1e6);
            w.entity_mut(red).unwrap().position = [from[0], 0.0, from[1]];
            w.entity_mut(blue).unwrap().position = [blue_x, 0.0, -ENEMY_M];
            let mut sim = Sim::new(w).unwrap();
            let (mut hiding, mut at_worst) = (0, 0);
            for _ in 0..60 * 20 {
                sim.step(1);
                let hides =
                    cover(&sim, red).is_some_and(|c| matches!(c.phase, CoverPhase::Hide { .. }));
                hiding = if hides { hiding + 1 } else { 0 };
                // Half a second is enough for the last step.
                at_worst += u32::from(hiding >= 30 && sim.sees(blue, red));
            }
            if at_worst > 0 {
                short.push((from, blue_x, at_worst));
            }
        }
    }
    assert!(short.is_empty(), "ticks seen behind his cover: {short:?}");
}

/// An enemy who loses sight of him and comes round his cover is fought there, not run from:
/// over eight seeds he hits him about as often as he is hit.
#[test]
fn he_fights_an_enemy_who_comes_round_his_cover() {
    for scene in SCENES {
        let mut sum = Count::default();
        for seed in 1..=8 {
            let (w, red, blue) = duel_with(scene, seed, 1e6, 15.0);
            let c = count(&mut Sim::new(w).unwrap(), red, blue, 40);
            sum.given += c.given;
            sum.taken += c.taken;
        }
        assert!(
            f64::from(sum.given) >= 0.9 * f64::from(sum.taken),
            "{scene:?}: given {}, taken {}",
            sum.given,
            sum.taken
        );
    }
}

/// Between two enemies on either side of a low wall no place hides him from both: he fights
/// from where he is and does not walk to and fro.
#[test]
fn where_nothing_hides_him_he_fights_from_where_he_is() {
    let (mut w, red, _) = duel(Scene::LowWall, 7, 1e6);
    let behind = soldier(
        &mut w,
        "behind",
        [0.0, 0.0, ENEMY_M],
        0.0,
        1e6,
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(regular("blue", 0.0)),
        ],
    );
    // He knows of both: he sees all round him.
    let e = w.entity_mut(red).unwrap();
    let mut b = e.behaviour().unwrap().clone();
    b.fov_deg = 360.0;
    e.set_component(Component::Behaviour(b));
    let mut sim = Sim::new(w).unwrap();
    let mut last = sim.world().entity(red).unwrap().position;
    let (mut walked, mut fired, mut chosen, mut point) = (0.0, 0, 0, None);
    for _ in 0..60 * 60 {
        sim.step(1);
        fired += sim
            .take_fired()
            .iter()
            .filter(|s| s.entity == red && s.fired.fires())
            .count();
        let at = sim.world().entity(red).unwrap().position;
        let (dx, dz) = (at[0] - last[0], at[2] - last[2]);
        walked += (dx * dx + dz * dz).sqrt();
        last = at;
        let now = cover(&sim, red).map(|c| c.at.point);
        if now.is_some() && now != point {
            chosen += 1;
            point = now;
        }
    }
    assert!(sim.ai(red).unwrap().knows(behind) > 0.5, "he knows of both");
    assert!(fired >= 30, "he fights: {fired} rounds in a minute");
    assert!(chosen <= 4, "{chosen} places chosen in a minute");
    assert!(walked < 40.0, "he walked {walked:.1} m in a minute");
}

/// A man with little health left stays down behind his cover.
#[test]
fn a_wounded_man_stays_behind_his_cover() {
    let (mut w, red, _) = duel(Scene::Corner, 9, 1e6);
    let e = w.entity_mut(red).unwrap();
    e.set_component(Component::Health(Health {
        max: 1e6,
        current: 2e5,
        ..Health::default()
    }));
    // He saw the enemy for a moment only, and does not forget him within the test.
    let mut b = e.behaviour().unwrap().clone();
    b.calm_s = 600.0;
    e.set_component(Component::Behaviour(b));
    let mut sim = Sim::new(w).unwrap();
    let mut there = false;
    // Longer than he searches for an enemy he lost: he does not walk back to his post either.
    for _ in 0..60 * 50 {
        sim.step(1);
        let phase = cover(&sim, red).map(|c| c.phase);
        assert!(
            !there || phase.is_some(),
            "he left it at tick {}",
            sim.tick()
        );
        there |= matches!(phase, Some(CoverPhase::Hide { .. }));
        assert!(
            !matches!(phase, Some(CoverPhase::Peek { .. })),
            "he peeks at tick {}",
            sim.tick()
        );
    }
    assert!(there, "he reached his cover");
}

/// While his rifle is empty he is behind his cover: he goes back when the last round is out
/// and does not step out before it is loaded.
#[test]
fn a_man_with_an_empty_rifle_reloads_behind_his_cover() {
    let (mut w, red, blue) = duel(Scene::Corner, 11, 1e6);
    w.entity_mut(red)
        .unwrap()
        .set_component(Component::Launcher(Launcher {
            magazine: 3,
            reload_s: 6.0,
            ..rifle()
        }));
    let mut sim = Sim::new(w).unwrap();
    let (mut empty, mut reloads) = (0, 0);
    for _ in 0..60 * 60 {
        sim.step(1);
        let out = sim.magazine(red).is_some_and(|m| m.left == 0);
        let phase = cover(&sim, red).map(|c| c.phase);
        if out && !matches!(phase, Some(CoverPhase::Move { .. }) | None) {
            empty += 1;
            reloads += u32::from(empty == 90);
            assert!(
                empty < 90 || !sim.sees(blue, red),
                "in sight with an empty rifle at tick {}",
                sim.tick()
            );
        } else {
            empty = 0;
        }
    }
    assert!(reloads >= 2, "{reloads} reloads behind his cover");
}

/// The seconds until red is first behind his cover from 8 m off, how low his body was on the
/// way and how low it is a second and a half later, with `tags` on him.
fn dash(tags: &[&str]) -> (f64, f64, f64) {
    let (mut w, red, _) = duel(Scene::Corner, 13, 1e6);
    w.entity_mut(red).unwrap().position = [-6.0, 0.0, 1.0];
    for t in tags {
        tag(&mut w, red, t);
    }
    let mut sim = Sim::new(w).unwrap();
    let mut highest: f64 = 0.0;
    for _ in 0..60 * 20 {
        sim.step(1);
        match cover(&sim, red).map(|c| c.phase) {
            Some(CoverPhase::Move { .. }) => {
                highest = highest.max(sim.posture(red).unwrap().upright);
            }
            Some(CoverPhase::Hide { .. }) => {
                let there = sim.tick() as f64 / 60.0;
                sim.step(90);
                return (there, highest, sim.posture(red).unwrap().upright);
            }
            _ => {}
        }
    }
    panic!("never at his cover with {tags:?}");
}

/// An ordered crouch is the stance at rest and in cover: on the way to cover in contact he
/// runs as he would without the order, and is down again when he is there. An order to stay
/// low on the way too (`stay_low`) is kept.
#[test]
fn an_ordered_stance_does_not_slow_the_run_to_cover() {
    let (free_s, free, _) = dash(&[]);
    let (ordered_s, high, rest) = dash(&["stance:crouch"]);
    assert!(free > 0.95);
    assert!(high > 0.95, "he stands up to run: {high}");
    assert!(
        ordered_s <= free_s + 1.0,
        "{ordered_s} s with the order, {free_s} s without"
    );
    assert!(rest < 0.75, "crouched again at his cover: {rest}");
    let (low_s, low, rest) = dash(&["stance:crouch", "stay_low"]);
    assert!(low < 0.95, "ordered to stay low he never stands up: {low}");
    assert!(low_s > free_s + 1.0, "{low_s} s low, {free_s} s free");
    assert!(rest < 0.75);
}

/// How the second enemy of [`flanked`] fares against red.
#[derive(Clone, Copy, Debug, Default)]
struct Flank {
    /// Fights in which he fired at all.
    came: u32,
    /// Those in which red had not seen him when he fired his first round.
    unseen: u32,
    /// Rounds of red's that hit him, and of his that hit red.
    given: u32,
    taken: u32,
}

/// [`duel`] with a third man, of blue's side, who comes round red's cover from behind on foot
/// and fires from 12 m. `sound`: whether the world has sound settings, so steps are heard.
fn flanked(scene: Scene, seed: u64, sound: bool) -> (World, EntityId, EntityId) {
    let (mut w, red, _) = duel(scene, seed, 1e6);
    if sound {
        w.sound = Some(Sound::default());
    }
    let comer = soldier(
        &mut w,
        "comer",
        [24.0, 0.0, 26.0],
        0.0,
        1e6,
        vec![
            Component::Launcher(rifle()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Patrol,
                route: vec![[3.0, 8.0]],
                engage_range_m: 12.0,
                view_range_m: 40.0,
                ..regular("blue", 0.0)
            }),
        ],
    );
    (w, red, comer)
}

/// The fights of [`flanked`] over `seeds`, 40 s each.
fn measure_flank(scene: Scene, seeds: RangeInclusive<u64>, sound: bool) -> Flank {
    let mut sum = Flank::default();
    for seed in seeds.clone() {
        let (w, red, comer) = flanked(scene, seed, sound);
        let mut sim = Sim::new(w).unwrap();
        let (mut fired, mut seen) = (false, false);
        for _ in 0..60 * 40 {
            sim.step(1);
            seen |= sim.sees(red, comer);
            let shot = sim
                .take_fired()
                .iter()
                .any(|s| s.entity == comer && s.fired.fires());
            if !fired && shot {
                fired = true;
                sum.came += 1;
                sum.unseen += u32::from(!seen);
            }
            for e in sim.take_events() {
                if let EventKind::Hit {
                    shooter,
                    target: Some(target),
                    ..
                } = &e.kind
                {
                    sum.given += u32::from(*shooter == red && *target == comer);
                    sum.taken += u32::from(*shooter == comer && *target == red);
                }
            }
        }
    }
    println!("FLANK {seeds:?} {scene:?}, sound {sound}: {sum:?}");
    sum
}

/// An enemy who comes round his cover from behind is heard: by his steps in a world with sound
/// settings, before he fires, and by his shot in one without. He turns to him and fights.
#[test]
fn he_turns_to_an_enemy_he_hears_come_round_his_cover() {
    for scene in SCENES {
        for sound in [true, false] {
            let f = measure_flank(scene, 1..=8, sound);
            assert!(f.came >= 6, "{scene:?}, sound {sound}: {f:?}");
            assert!(
                !sound || f.unseen <= 2,
                "{scene:?}: shot at by a man he had not seen: {f:?}"
            );
            assert!(
                f64::from(f.given) >= 0.8 * f64::from(f.taken),
                "{scene:?}, sound {sound}: {f:?}"
            );
        }
    }
}

/// The same over the seeds of the table and over fresh ones: numbers to compare two versions by.
#[test]
fn the_flank_measured_over_seeds() {
    for seeds in [SEEDS, CHECK_SEEDS] {
        for sound in [true, false] {
            for scene in SCENES {
                measure_flank(scene, seeds.clone(), sound);
            }
        }
    }
}

/// How many covers red chose and how often he stepped out in 40 s of [`duel_with`], over eight
/// seeds, with what `tune` makes of his numbers and `health` of 1e6 left.
fn moves(health: f64, tune: impl Fn(&mut Behaviour)) -> (u32, u32) {
    let (mut chosen, mut peeks) = (0, 0);
    for seed in 1..=8 {
        let (mut w, red, _) = duel_with(Scene::Corner, seed, 1e6, 15.0);
        let e = w.entity_mut(red).unwrap();
        let mut b = e.behaviour().unwrap().clone();
        tune(&mut b);
        e.set_component(Component::Behaviour(b));
        e.set_component(Component::Health(Health {
            max: 1e6,
            current: health,
            ..Health::default()
        }));
        let mut sim = Sim::new(w).unwrap();
        let (mut point, mut peeking) = (None, false);
        for _ in 0..60 * 40 {
            sim.step(1);
            let Some(c) = cover(&sim, red) else {
                continue;
            };
            chosen += u32::from(point != Some(c.at.point));
            point = Some(c.at.point);
            let now = matches!(c.phase, CoverPhase::Peek { .. });
            peeks += u32::from(now && !peeking);
            peeking = now;
        }
    }
    (chosen, peeks)
}

/// The numbers of the cycle are his behaviour's: `wounded_below`, `close_fight_m` and
/// `cover_tries` change what he does behind his cover.
#[test]
fn the_numbers_of_the_cycle_are_his_behaviours() {
    let wounded = moves(2e5, |_| {});
    let bold = moves(2e5, |b| b.wounded_below = 0.1);
    let shy = moves(9e5, |b| b.wounded_below = 1.0);
    println!("MOVES wounded {wounded:?}, bold {bold:?}, shy {shy:?}");
    assert_eq!((wounded.1, shy.1), (0, 0), "down below their share");
    assert!(bold.1 >= 8, "above his share he steps out: {bold:?}");
    let stays = moves(1e6, |_| {});
    let leaves = moves(1e6, |b| b.close_fight_m = 0.0);
    let never = moves(1e6, |b| {
        b.close_fight_m = 0.0;
        b.cover_tries = 0;
    });
    println!("MOVES stays {stays:?}, leaves {leaves:?}, never {never:?}");
    assert!(leaves.0 > stays.0, "with an enemy near he leaves his cover");
    assert!(never.0 < leaves.0, "without tries he does not");
}
