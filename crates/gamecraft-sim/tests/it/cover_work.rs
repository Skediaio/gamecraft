//! The work of the cover query is counted (AGENTS.md rule 18): a query says how many places
//! it weighed and how many rays it cast (`Sim::cover_counted`), what the behaviours' queries
//! did in a tick is the tick's work (`Sim::tick_work`), and the sums of the run are
//! `Sim::cover_rays` and `Sim::cover_weighs`. A read changes nothing.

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
use gamecraft_sim::cover::{
    CoverAsk, CoverPoint, DEFAULT_CONCEALMENT_WEIGHT, MAX_PATH_CHECKS, Threat,
};
use gamecraft_sim::{Sim, Stance, TickWork};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    ShapeKind, Tags, Terrain, TerrainSource, World,
};

/// A flat field of 300 m square at height 0, by day, without wind.
fn field() -> World {
    let mut world = World::new("field", 17);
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

fn threat_at(point: [f64; 3]) -> Threat {
    Threat {
        point,
        entity: None,
    }
}

/// Asks for the cover of a standing character at `feet`, searched `search_m` around.
fn ask(feet: [f64; 3], search_m: f64, threats: &[Threat]) -> CoverAsk<'_> {
    CoverAsk {
        me: None,
        feet,
        height_m: 1.8,
        chest_m: 1.17,
        eye_m: 1.6,
        radius_m: 0.3,
        search_m,
        threats,
        friends: &[],
        concealment_weight: DEFAULT_CONCEALMENT_WEIGHT,
        towards: None,
        upright: 1.0,
        seated: None,
    }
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
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn tough() -> Component {
    Component::Health(Health {
        max: 1e6,
        current: 1e6,
        ..Health::default()
    })
}

/// The low wall of `low_wall.rs`: a wall 8 m long and 1 m high 3 m north of a red guard with
/// the AI numbers and a rifle, and a blue soldier with a rifle and no behaviour 30 m north of
/// the wall.
fn low_wall() -> (World, EntityId, EntityId) {
    let mut w = field();
    let wall = add_shape(
        &mut w,
        ShapeKind::Box,
        [8.0, 1.0, 0.5],
        [12.0, 0.0, -3.0],
        0.0,
        true,
    );
    soldier(
        &mut w,
        "guard",
        [12.0, 0.0, 0.0],
        0.0,
        vec![
            rifle(),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                reaction_s: 0.0,
                spot_time_s: 0.5,
                cover_search_m: 12.0,
                engage_range_m: 200.0,
                view_range_m: 100.0,
                calm_s: 600.0,
                ..Behaviour::default()
            }),
            Component::Tags(Tags {
                tags: vec!["team:red".into()],
            }),
        ],
    );
    soldier(
        &mut w,
        "blue",
        [12.0, 0.0, -30.0],
        180.0,
        vec![
            rifle(),
            Component::Tags(Tags {
                tags: vec!["team:blue".into()],
            }),
        ],
    );
    let guard = w
        .entities()
        .find(|e| e.name == "guard")
        .map(|e| e.id)
        .unwrap();
    (w, wall, guard)
}

#[test]
fn a_query_says_how_many_places_it_weighed_and_how_many_rays_it_cast() {
    // No threat: nothing is weighed.
    let sim = Sim::new(field()).unwrap();
    let (found, work) = sim.cover_counted(&ask([0.0, 0.0, 0.0], 10.0, &[]));
    assert!(found.is_empty());
    assert_eq!((work.rays, work.weighs), (0, 0));

    // A low wall 3 m north of the character and a threat 30 m north of it, as `low_wall.rs`:
    // every place is weighed as the character is, and the eight places around the wall, where
    // a standing body is seen, once more crouched (a low wall). On flat ground without plants
    // every weigh casts a ray from the one threat to the eyes, and where they are hidden one to
    // the chest (since 2026-12-24; before, one to the chest of a body whose eyes were seen too).
    let mut w = field();
    let wall = add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 1.0, 0.5],
        [0.0, 0.0, -3.0],
        0.0,
        true,
    );
    let sim = Sim::new(w).unwrap();
    let threats = [threat_at([0.0, 1.6, -30.0])];
    let (found, work) = sim.cover_counted(&ask([0.0, 0.0, 0.0], 10.0, &threats));
    // The query is the one `sim.cover` answers.
    assert_eq!(found, sim.cover(&ask([0.0, 0.0, 0.0], 10.0, &threats)));
    let crouched = found.iter().filter(|c| c.stance == Stance::Crouch).count();
    assert_eq!(crouched, 1, "{found:?}");
    let solid = found.iter().filter(|c| c.around == Some(wall)).count();
    assert_eq!(solid, 8, "{found:?}");
    let seen_standing = found
        .iter()
        .filter(|c| c.around == Some(wall) && c.protection == 0.0)
        .count();
    assert_eq!(seen_standing, 7, "the wall's places but the crouched one");
    assert_eq!(
        found.len(),
        33,
        "where it stands, the wall's eight places and two rings of twelve"
    );
    // A weigh a candidate, and one more for each of the wall's places a standing body is seen
    // at: eight (the one behind the wall too, weighed crouched and kept).
    assert_eq!(work.weighs, 33 + 8, "{work:?}");
    // The best eight by their first score had their way looked for (at most
    // [`MAX_PATH_CHECKS`]), and each can be reached: straight, or round a corner of the wall.
    let checked: Vec<&CoverPoint> = found.iter().filter(|c| c.reachable.is_some()).collect();
    assert_eq!(checked.len(), MAX_PATH_CHECKS, "{checked:?}");
    assert!(
        checked.iter().all(|c| c.reachable == Some(true)),
        "{checked:?}"
    );
    // The rays: one a weigh, and a second where the eyes are hidden; then the way to each of the eight, one ray a clear straight way
    // and at most one and four and four and twelve round the wall's corners; then one a peek,
    // and at most twelve more for one that steps sideways.
    let seen = found.iter().filter(|c| c.protection == 0.0).count() as u64;
    assert!(seen > 20, "in the open the eyes are seen");
    assert!(
        work.rays >= work.weighs + MAX_PATH_CHECKS as u64,
        "{work:?}: one a weigh, and a way a checked place"
    );
    assert!(
        work.rays <= 2 * work.weighs - seen + 34 * MAX_PATH_CHECKS as u64,
        "{work:?}: the most a way and a peek cast"
    );
}

#[test]
fn a_tick_s_work_counts_the_cover_queries_of_its_behaviours() {
    let (w, wall, guard) = low_wall();
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.tick_work(), TickWork::ZERO);
    assert_eq!((sim.cover_rays(), sim.cover_weighs()), (0, 0));
    let (mut rays, mut weighs, mut weighed_ticks) = (0u64, 0u64, 0usize);
    for _ in 0..120 {
        sim.step(1);
        sim.take_events();
        let work = sim.tick_work();
        // A ray a weigh at least: to the eyes.
        assert!(work.cover_rays >= work.cover_weighs, "{work:?}");
        weighed_ticks += usize::from(work.cover_weighs > 0);
        // The sums of the run are the ticks added up.
        rays = rays.saturating_add(work.cover_rays);
        weighs = weighs.saturating_add(work.cover_weighs);
        assert_eq!((sim.cover_rays(), sim.cover_weighs()), (rays, weighs));
    }
    assert!(
        weighed_ticks > 0,
        "the guard looks for cover once it knows its enemy"
    );
    assert!(rays > 0 && weighs > 0);
    // The guard is behind its wall by now, as `low_wall.rs` says.
    let cover = sim.ai(guard).unwrap().cover.expect("it took the wall");
    assert_eq!(
        (cover.at.stance, cover.at.protected_by),
        (Stance::Crouch, Some(wall))
    );
    // A query of our own is a read: the sums of the run stay those of the ticks, and the
    // hash does not move.
    let hash = sim.state_hash();
    let threats = [threat_at([12.0, 1.6, -30.0])];
    let (found, work) = sim.cover_counted(&ask([12.0, 0.0, 0.0], 10.0, &threats));
    assert!(!found.is_empty() && work.weighs > 0 && work.rays > 0);
    assert_eq!((sim.cover_rays(), sim.cover_weighs()), (rays, weighs));
    assert_eq!(sim.state_hash(), hash);
}

#[test]
fn a_world_without_a_cover_search_counts_none() {
    // Two characters without a behaviour: nobody looks for cover.
    let mut w = field();
    soldier(&mut w, "a", [0.0, 0.0, 0.0], 0.0, Vec::new());
    soldier(&mut w, "b", [0.0, 0.0, -20.0], 180.0, Vec::new());
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..60 {
        sim.step(1);
        assert_eq!(
            (sim.tick_work().cover_rays, sim.tick_work().cover_weighs),
            (0, 0)
        );
    }
    assert_eq!((sim.cover_rays(), sim.cover_weighs()), (0, 0));
}
