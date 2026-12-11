//! A bound along the relief where there is no cover (`docs/design/ai.md`, *Teams*, 2026-12-11):
//! where no solid is in reach, the next cover of a team's bound is a place the relief of the
//! terrain hides, dead ground behind a rise as the threat sees it, ranked by what bounding
//! needs as a solid's place is.
//!
//! The ground is built from a control grid whose profile is piecewise linear in `z` (crests
//! across the line of advance, a triangle wave) and level along `x`, so a line of sight over it
//! is closed form: over each straight stretch of the profile the height of a line above the
//! ground is linear, and it is lowest at a break of the profile ([`gap`]). The enemy stands on
//! a plateau beyond the rolling ground; a crest is seen from there and a valley floor is dead.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_sim::ai::COVER_ARRIVE_M;
use gamecraft_sim::cover::{
    self, ARRIVAL_SLACK_M, CoverAsk, CoverPoint, CoverSource, DEFAULT_CONCEALMENT_WEIGHT,
    MAX_PATH_CHECKS, Threat,
};
use gamecraft_sim::perception::CHEST_SHARE;
use gamecraft_sim::{CoverPhase, DT, EventKind, Overwatch, Sim};
use gamecraft_world::limits::TEAM_BOUND_DEFAULT_S;
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, GridHeights, Health,
    Launcher, Tags, Team, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;

/// The period of the rolling ground along `z`: a crest every so many metres, north is `-z`.
const PERIOD_M: f64 = 20.0;
/// How high a crest stands above the valleys between them.
const CREST_M: f64 = 6.0;
/// Where the first crest stands (`z`): the team starts on it, in the open.
const FIRST_CREST_Z: f64 = -6.0;
/// How many crests the rolling ground counts from the first one northwards.
const CRESTS: usize = 6;
/// The height of the plateau the enemy stands on, beyond the last crest's northern foot.
const PLATEAU_M: f64 = 5.5;
/// Where the enemy stands, `z`, on the plateau: one period and a half beyond the rolling ground.
const ENEMY_Z: f64 = -126.0;
/// The terrain, a square of this many metres with cells of [`CELL_M`]: every break of the
/// profile is a node, so the built field is the profile to the bit.
const SIZE_M: f64 = 320.0;
const CELL_M: f64 = 1.0;
/// The eyes and the chest of a standing character ([`Character::default`]'s).
const EYE_M: f64 = 1.65;
const CHEST_M: f64 = 1.8 * CHEST_SHARE;
/// A line of sight this clear of the ground, metres, is taken as clear, and one this far below
/// it as blocked: the closed form and the simulation's rays may differ by far less.
const MARGIN_M: f64 = 0.25;
/// The search for cover of the team's soldiers.
const SEARCH_M: f64 = 15.0;
/// Where the team starts: on the first crest, 4 m apart.
const START_XS: [f64; 4] = [0.0, 4.0, 8.0, 12.0];
/// The valley floors, `z`: between each pair of crests.
const VALLEYS_Z: [f64; 5] = [-16.0, -36.0, -56.0, -76.0, -96.0];
/// Well inside the last fold, the dead ground at the northern foot of the rolling ground,
/// below the plateau's edge: a standing character here and 3 m further on is in dead ground.
const LAST_FOLD_Z: f64 = -112.5;
/// `z` of the last crest.
const LAST_CREST_Z: f64 = FIRST_CREST_Z - PERIOD_M * (CRESTS - 1) as f64;
/// The seconds the team has to reach the last fold in: taking cover (15 s at most), then
/// nine bounds of 15 m or less and two seconds of hiding each, a half at a time.
const LAST_FOLD_WITHIN_S: f64 = 180.0;
/// How long the run lasts: the last fold within [`LAST_FOLD_WITHIN_S`], then a minute in
/// which the team settles: along the last fold, under the enemy.
const RUN_S: f64 = LAST_FOLD_WITHIN_S + 60.0;
/// The end of the run in which nobody may move more than a metre.
const REST_S: f64 = 5.0;

/// The ground at `z` of the rolling land: level 0 south of it, the plateau north of it, and in
/// between a crest of [`CREST_M`] every [`PERIOD_M`] (a triangle wave). Level along `x`.
fn ground(z: f64) -> f64 {
    let half = PERIOD_M / 2.0;
    let south = FIRST_CREST_Z + half;
    let north = FIRST_CREST_Z - PERIOD_M * CRESTS.saturating_sub(1) as f64 - half;
    if z > south {
        return 0.0;
    }
    if z < north {
        return PLATEAU_M;
    }
    let to_crest = ((z - FIRST_CREST_Z + half).rem_euclid(PERIOD_M) - half).abs();
    (CREST_M - CREST_M / half * to_crest).max(0.0)
}

/// The enemy's eyes, on the plateau: where the threat sees from.
fn enemy_eyes() -> [f64; 3] {
    [0.0, PLATEAU_M + EYE_M, ENEMY_Z]
}

/// The closed form of a line of sight over the profile: the lowest the threat's line, from the
/// enemy's eyes to a point `rise` above the ground at `z`, stands above the ground under it,
/// measured at every node of the terrain between the two. The built field is the profile from
/// node to node, a straight stretch each, and over a straight stretch the height of a line
/// above the ground is linear: so it is lowest at a node, and this is the least of closed-form
/// values, not a walk of the ray. Negative: the ground blocks the line.
fn gap(z: f64, rise: f64) -> f64 {
    let from = enemy_eyes();
    let to = [0.0, ground(z) + rise, z];
    let line = |at: f64| {
        let share = (at - from[2]) / (to[2] - from[2]);
        from[1] + (to[1] - from[1]) * share
    };
    let (low, high) = (from[2].min(to[2]), from[2].max(to[2]));
    let mut lowest = f64::MAX;
    let mut at = low.ceil();
    while at < high {
        lowest = lowest.min(line(at) - ground(at));
        at += CELL_M;
    }
    lowest
}

/// Dead ground: the relief blocks the lines to the eyes and to the chest, each by a margin.
fn dead(z: f64) -> bool {
    gap(z, EYE_M) <= -MARGIN_M && gap(z, CHEST_M) <= -MARGIN_M
}

/// Seen: the threat has a clear line to the eyes or to the chest, by a margin.
fn seen(z: f64) -> bool {
    gap(z, EYE_M) >= MARGIN_M || gap(z, CHEST_M) >= MARGIN_M
}

/// Both lines are below the ground: the relief hides a standing character at `z`.
fn both_blocked(z: f64) -> bool {
    gap(z, EYE_M) < 0.0 && gap(z, CHEST_M) < 0.0
}

/// Where a character that stops short of a place at `z` stands instead when that ground is
/// higher: the highest of the ground at the place and at the eight points [`ARRIVAL_SLACK_M`]
/// around it, taken in the order the query takes them (the first of equal ones; the ground
/// is level along `x`, so only the `z` of a point counts). `None` where none is higher.
fn short_of(z: f64) -> Option<f64> {
    let here = ground(z);
    let mut highest = here;
    let mut at = z;
    for step in 1..8 {
        let angle = f64::from(step) * (core::f64::consts::FRAC_PI_2 / 2.0);
        let sample = z + ARRIVAL_SLACK_M * angle.psin();
        let g = ground(sample);
        if g > highest {
            highest = g;
            at = sample;
        }
    }
    (highest > here).then_some(at)
}

/// The closed form as the query judges it, without a margin: a standing character at `z` is
/// hidden where both lines are below the ground, and, where the ground within the arrival
/// slack of the place is higher, where they are below it from there too (the query's rule for
/// the relief, 2026-12-11: the soldier stops short of the place, and on a slope that raises
/// it).
fn hidden_at(z: f64) -> bool {
    both_blocked(z) && short_of(z).is_none_or(both_blocked)
}

/// Every candidate agrees with the closed form: it protects where the character is hidden at
/// the place and stopping short of it, and where it protects the relief is what hides it (no
/// solid is anywhere), with nothing to peek from (the crest runs straight, and a sidestep
/// stays under it).
fn agrees_with_the_closed_form(found: &[CoverPoint]) {
    for c in found {
        let (eyes, chest) = (gap(c.point[2], EYE_M), gap(c.point[2], CHEST_M));
        assert_eq!(
            c.protection > 0.0,
            hidden_at(c.point[2]),
            "{}: the lines stand {} and {} above the ground",
            fmt_point(c),
            eyes,
            chest
        );
        if c.protection > 0.0 {
            assert_eq!((c.protected_by, c.peek), (None, None), "{}", fmt_point(c));
        }
    }
}

fn fmt_point(c: &CoverPoint) -> String {
    format!(
        "a {:?} candidate at {:?} (protection {}, reachable {:?})",
        c.source, c.point, c.protection, c.reachable
    )
}

/// The rolling land, by day, without wind.
fn rolling() -> World {
    let mut world = World::new("relief", 17);
    let nodes = (SIZE_M / CELL_M) as usize + 1;
    let half = SIZE_M / 2.0;
    let mut heights = Vec::with_capacity(nodes * nodes);
    for row in 0..nodes {
        let h = ground(-half + row as f64 * CELL_M);
        for _col in 0..nodes {
            heights.push(h);
        }
    }
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: CELL_M,
        source: TerrainSource::Grid {
            cols: nodes as u32,
            rows: nodes as u32,
            heights: GridHeights::from(heights),
        },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    world
}

fn threat_at(point: [f64; 3]) -> Threat {
    Threat {
        point,
        entity: None,
    }
}

/// Asks for the cover of a standing character at `feet`, searched [`SEARCH_M`] around.
fn ask(feet: [f64; 3], threats: &[Threat]) -> CoverAsk<'_> {
    CoverAsk {
        me: None,
        feet,
        height_m: 1.8,
        chest_m: CHEST_M,
        eye_m: EYE_M,
        radius_m: 0.3,
        search_m: SEARCH_M,
        threats,
        friends: &[],
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
    }
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

/// A rifle that fires a round a second, without spread.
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

/// A character with a health of 100 standing on the ground at (`x`, `z`), facing `yaw_deg`,
/// with `extra` components.
fn soldier(
    w: &mut World,
    name: &str,
    x: f64,
    z: f64,
    yaw_deg: f64,
    extra: Vec<Component>,
) -> EntityId {
    let mut components = vec![Component::Character(Character::default())];
    if !extra.iter().any(|c| matches!(c, Component::Health(_))) {
        components.push(Component::Health(Health::default()));
    }
    components.extend(extra);
    w.add_entity(EntityDraft {
        name: name.into(),
        position: [x, ground(z), z],
        rotation_y_deg: yaw_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A team of four red soldiers with the cover numbers on the first crest, in the open, and two
/// blue characters on the plateau that carry nothing and take a thousand hits, bound in steps
/// of `bound_s`.
fn relief_bound(bound_s: f64) -> (World, EntityId, [EntityId; 4], [EntityId; 2]) {
    let mut w = rolling();
    let behaviour = Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 0.0,
        cover_search_m: SEARCH_M,
        view_range_m: 200.0,
        engage_range_m: 200.0,
        calm_s: 600.0,
        ..Behaviour::default()
    };
    let mut red = [EntityId(0); 4];
    for (i, &x) in START_XS.iter().enumerate() {
        red[i] = soldier(
            &mut w,
            &format!("red {i}"),
            x,
            FIRST_CREST_Z,
            0.0,
            vec![rifle(), Component::Behaviour(behaviour.clone())],
        );
    }
    let mut blue = [EntityId(0); 2];
    for (i, &x) in START_XS[1..3].iter().enumerate() {
        blue[i] = soldier(
            &mut w,
            &format!("blue {i}"),
            x,
            ENEMY_Z,
            180.0,
            vec![
                Component::Tags(Tags {
                    tags: vec!["team:blue".into()],
                }),
                Component::Health(Health {
                    max: 1e6,
                    current: 1e6,
                    ..Health::default()
                }),
            ],
        );
    }
    let team = w
        .add_entity(EntityDraft {
            name: "red".into(),
            position: [0.0; 3],
            components: vec![Component::Team(Team {
                bound_s,
                ..Team::of(red.to_vec())
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, team, red, blue)
}

/// Whether `events` hold a round of a red soldier that hit a red soldier.
fn friendly_hit(events: &[gamecraft_sim::Event], red: &[EntityId]) -> bool {
    events.iter().any(|e| {
        matches!(
            &e.kind,
            EventKind::Hit {
                shooter,
                target: Some(target),
                ..
            } if red.contains(shooter) && red.contains(target)
        )
    })
}

#[test]
fn dead_ground_behind_a_rise_is_cover_by_the_relief_as_the_threat_sees_it() {
    // The closed form, first: on the first crest a standing character is seen, on every
    // valley floor it is in dead ground, and the northern foot of the rolling ground, under
    // the plateau's edge, is dead ground too.
    assert!(
        seen(FIRST_CREST_Z),
        "the crest: {}",
        gap(FIRST_CREST_Z, EYE_M)
    );
    for &z in &VALLEYS_Z {
        assert!(
            dead(z),
            "the valley at {z}: {} {}",
            gap(z, EYE_M),
            gap(z, CHEST_M)
        );
    }
    assert!(dead(LAST_FOLD_Z) && dead(LAST_FOLD_Z - 3.0));
    assert!(
        seen(-110.0) && seen(-107.0),
        "the last crest and its northern slope"
    );
    let w = rolling();
    let heights = w.terrain.as_ref().unwrap().build().unwrap();
    let none = BTreeMap::new();
    let threats = [threat_at(enemy_eyes())];
    // On the crest: seen, no cover where it stands.
    let on_crest = ask([0.0, ground(FIRST_CREST_Z), FIRST_CREST_Z], &threats);
    let found = cover::evaluate_world(&w, Some(&heights), &none, &on_crest);
    let here = found
        .iter()
        .find(|c| c.source == CoverSource::Here)
        .unwrap();
    assert_eq!(
        (here.protection, here.protected_by),
        (0.0, None),
        "{here:?}"
    );
    // In the valley: dead ground. Where it stands is cover, hidden by the relief, with
    // nothing to peek from; every candidate agrees with the closed form.
    let valley = VALLEYS_Z[1];
    let in_valley = ask([0.0, ground(valley), valley], &threats);
    let found = cover::evaluate_world(&w, Some(&heights), &none, &in_valley);
    let here = found
        .iter()
        .find(|c| c.source == CoverSource::Here)
        .unwrap();
    assert_eq!(
        (here.protection, here.protected_by, here.peek),
        (1.0, None, None),
        "{here:?}"
    );
    assert!(found.iter().any(|c| c.protection == 0.0));
    agrees_with_the_closed_form(&found);
    // The running world agrees with the document.
    let sim = Sim::new(w).unwrap();
    assert_eq!(sim.cover(&in_valley), found);
    // Asked for a bound towards the threat, the dead ground straight ahead at the whole
    // search radius is a cover to bound to: its way was looked for, so it is reachable,
    // although it is not among the eight best by score (the nearer ring, at half the
    // radius, scores higher). Before 2026-12-11 only a solid's places had their way looked
    // for, and the ground ahead was never reached.
    let ahead = CoverAsk {
        towards: Some(threats[0].point),
        ..in_valley
    };
    let found = sim.cover(&ahead);
    agrees_with_the_closed_form(&found);
    let target = [0.0, ground(valley - SEARCH_M), valley - SEARCH_M];
    let straight_ahead = found
        .iter()
        .find(|c| c.source == CoverSource::Ring && horizontal(c.point, target) < 1e-6)
        .expect("the ring point straight ahead");
    assert!(dead(straight_ahead.point[2]));
    assert_eq!(
        (
            straight_ahead.protection,
            straight_ahead.protected_by,
            straight_ahead.stance
        ),
        (1.0, None, gamecraft_sim::Stance::Stand),
        "{straight_ahead:?}"
    );
    assert_eq!(
        straight_ahead.reachable,
        Some(true),
        "the way to the dead ground ahead was looked for: {straight_ahead:?}"
    );
    let better = found
        .iter()
        .filter(|c| c.score > straight_ahead.score)
        .count();
    assert!(
        better >= MAX_PATH_CHECKS,
        "{better} candidates score better than the ground ahead: it is not among the \
         {MAX_PATH_CHECKS} best"
    );
    // Without a place to make progress towards (a character on its own), the same point is
    // left unchecked: it is a bound that looks for the ground ahead.
    let found = sim.cover(&in_valley);
    let straight_ahead = found
        .iter()
        .find(|c| c.source == CoverSource::Ring && horizontal(c.point, target) < 1e-6)
        .unwrap();
    assert_eq!(straight_ahead.reachable, None, "{straight_ahead:?}");
}

/// The fold a place at `z` lies in: the dead ground the enemy cannot see into, between two
/// crests. The crests themselves and the ground around them are seen, and no cover; so every
/// cover lies strictly between two consecutive crests, or south of the first, or north of the
/// last: `-1` for the level ground south of the first crest, 0 to 4 for the five valleys, 5
/// for the last fold, north of the last crest and below the plateau's edge.
fn fold_of(z: f64) -> i32 {
    if z > FIRST_CREST_Z {
        return -1;
    }
    if z < LAST_CREST_Z {
        return 5;
    }
    ((FIRST_CREST_Z - z) / PERIOD_M).floor() as i32
}

#[test]
fn a_team_bounds_along_the_relief_from_fold_to_fold_and_holds_behind_the_last() {
    // The folds, by the closed form: between every two consecutive crests lies dead ground,
    // and so does the level ground south of the first crest and the last fold.
    for (k, &valley) in VALLEYS_Z.iter().enumerate() {
        let south = FIRST_CREST_Z - PERIOD_M * k as f64;
        assert_eq!(fold_of(valley), k as i32, "the valley {valley}");
        assert!(
            hidden_at(valley + 1.0) && hidden_at(valley - 1.0),
            "the ground around the valley {valley} is dead"
        );
        assert!(
            !hidden_at(south - 1.0) && !hidden_at(south + 1.0),
            "the ground around the crest {south} is seen"
        );
    }
    assert_eq!(fold_of(FIRST_CREST_Z + 1.0), -1);
    assert_eq!(fold_of(LAST_CREST_Z - 1.0), 5);

    let (w, team, red, blue) = relief_bound(TEAM_BOUND_DEFAULT_S);
    let sim = Sim::new(w.clone()).unwrap();
    for &r in &red {
        assert!(sim.sees(r, blue[0]), "it sees the enemy from the crest");
        assert!(sim.sees(blue[0], r), "and is seen");
    }
    drop(sim);
    let run = || {
        let mut sim = Sim::new(w.clone()).unwrap();
        let mut watched = Folds {
            rest_is_last_fold: true,
            ..Folds::default()
        };
        for tick in 1..=(RUN_S / DT) as u64 {
            sim.step(1);
            watch(&mut sim, team, &red, &blue, tick, &mut watched);
        }
        (sim, watched)
    };
    let (sim, watched) = run();
    for (i, folds) in watched.folds.iter().enumerate() {
        assert!(!folds.is_empty(), "red {i} was never down behind a cover");
        for pair in folds.windows(2) {
            assert!(
                pair[1] > pair[0],
                "red {i} goes back from fold {} to {}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(
            folds.last().copied(),
            Some(5),
            "red {i} was down behind these folds, in order: {folds:?}"
        );
        let at = watched.last_fold_at[i]
            .unwrap_or_else(|| panic!("red {i} never was behind the last fold: {folds:?}"));
        assert!(
            at <= (LAST_FOLD_WITHIN_S / DT) as u64,
            "red {i} reached the last fold at tick {at}"
        );
    }
    // The team takes cover first, south of the first crest, and bounds from valley to valley.
    assert!(
        watched
            .folds
            .iter()
            .all(|folds| folds.contains(&-1) && folds.contains(&0)),
        "{:?}",
        watched.folds
    );
    assert_eq!(watched.members, red, "nobody goes down");
    assert!(!watched.friendly_hit, "a round of a friend hit home");
    assert!(
        watched.steps >= 4,
        "the halves swap at least four times: {} steps",
        watched.steps
    );
    assert!(
        watched.hidden_ticks.iter().all(|&t| t > 300),
        "down and hidden at its covers for five seconds at least each: {:?}",
        watched.hidden_ticks
    );
    // Once all four are behind the last fold, nobody leaves it (every cover after that lies
    // in it: the sequence of folds only rises, above), and in the last five seconds nobody
    // moves more than a metre: they hold, because nothing lies ahead.
    let all_at = watched
        .last_fold_at
        .iter()
        .flatten()
        .max()
        .copied()
        .unwrap_or(0);
    assert!(all_at > 0);
    assert!(
        watched.rest_is_last_fold,
        "a cover behind the last fold was left for {:?}",
        watched.rest_is_last_fold
    );
    assert!(
        watched.max_rest_move <= 1.0,
        "in the last five seconds somebody moved {} m",
        watched.max_rest_move
    );
    for &r in &red {
        let at = sim.world().entity(r).unwrap().position;
        assert!(
            fold_of(at[2]) == 5,
            "red {r} is behind the last fold: {at:?}"
        );
        assert!(hidden_at(at[2]), "in dead ground: {at:?}");
        for &b in &blue {
            assert!(!sim.sees(b, r), "hidden at the end: {at:?}");
        }
    }
    assert!(
        sim.overwatch(team).unwrap_or(Overwatch::None).in_contact(),
        "the fight is not over: they hold because nothing lies ahead, not because they forgot"
    );
    // The same run gives the same hash.
    let hash = sim.state_hash();
    drop(sim);
    let (again, watched_again) = run();
    assert_eq!(again.state_hash(), hash, "the same run gives the same hash");
    assert_eq!(watched_again.last_fold_at, watched.last_fold_at);
    assert_eq!(watched_again.folds, watched.folds);
}

/// What the test watches: for every soldier the folds it was down behind (in order, a fold
/// once), the tick it first was down behind the last fold, how many ticks it was down at a
/// cover within reach of the enemies' sight, whether a round of a friend hit home, how many
/// steps of the bound passed, who is a member at the end, whether every cover after all four
/// were behind the last fold lies in it, and how far anybody moved in the last five seconds.
#[derive(Default)]
struct Folds {
    folds: [Vec<i32>; 4],
    last_fold_at: [Option<u64>; 4],
    hidden_ticks: [usize; 4],
    friendly_hit: bool,
    members: Vec<EntityId>,
    steps: usize,
    last_step: Option<u32>,
    /// Whether every cover anybody had after all four were behind the last fold lies in the
    /// last fold.
    rest_is_last_fold: bool,
    rest: Option<[[f64; 3]; 4]>,
    max_rest_move: f64,
}

fn watch(
    sim: &mut Sim,
    team: EntityId,
    red: &[EntityId; 4],
    blue: &[EntityId; 2],
    tick: u64,
    seen: &mut Folds,
) {
    seen.friendly_hit |= friendly_hit(&sim.take_events(), red);
    seen.members = sim.team_members(team).map_or_else(Vec::new, |(m, _)| m);
    if let Overwatch::Bound { step, .. } = sim.overwatch(team).unwrap_or(Overwatch::None)
        && seen.last_step != Some(step)
    {
        seen.last_step = Some(step);
        seen.steps += 1;
    }
    let all_behind = seen.last_fold_at.iter().all(Option::is_some);
    for (i, &r) in red.iter().enumerate() {
        let p = sim.world().entity(r).unwrap().position;
        let Some(c) = sim
            .brain(r)
            .and_then(|b| b.ai.as_ref())
            .and_then(|a| a.cover.as_ref())
        else {
            continue;
        };
        let at = c.at.point;
        // Every cover it ever has, on its way to it too, is dead ground by the closed form,
        // hidden by the relief alone, and no place around a solid.
        assert!(
            hidden_at(at[2]),
            "tick {tick}: red {i}'s cover {at:?} is dead ground: {} {}",
            gap(at[2], EYE_M),
            gap(at[2], CHEST_M)
        );
        assert_eq!(
            (c.at.protection, c.at.protected_by),
            (1.0, None),
            "tick {tick}: red {i}: {:?}",
            c.at
        );
        assert!(
            matches!(c.at.source, CoverSource::Ring | CoverSource::Here),
            "tick {tick}: red {i}: {:?}",
            c.at
        );
        if all_behind && fold_of(at[2]) != 5 {
            seen.rest_is_last_fold = false;
        }
        if matches!(c.phase, CoverPhase::Move { .. }) {
            continue;
        }
        // Down at it: the fold it lies in, once.
        let fold = fold_of(at[2]);
        if seen.folds[i].last() != Some(&fold) {
            seen.folds[i].push(fold);
        }
        if fold == 5 && seen.last_fold_at[i].is_none() {
            seen.last_fold_at[i] = Some(tick);
        }
        // At its cover: hidden from both enemies, every tick.
        if horizontal(p, at) <= 2.0 * COVER_ARRIVE_M {
            seen.hidden_ticks[i] += 1;
            for &b in blue {
                assert!(
                    !sim.sees(b, r),
                    "tick {tick}: red {i} is seen at {p:?} down behind {at:?}"
                );
            }
        }
    }
    // In the last five seconds of the run, nobody moves more than a metre.
    let rest_from = ((RUN_S - REST_S) / DT) as u64;
    if tick == rest_from {
        seen.rest = Some(std::array::from_fn(|k| {
            sim.world().entity(red[k]).unwrap().position
        }));
    }
    if let Some(rest) = &seen.rest {
        for (k, &r) in red.iter().enumerate() {
            let now = sim.world().entity(r).unwrap().position;
            seen.max_rest_move = seen.max_rest_move.max(horizontal(rest[k], now));
        }
    }
}
