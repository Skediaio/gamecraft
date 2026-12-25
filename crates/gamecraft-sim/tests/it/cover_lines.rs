//! A hedge as a wall and a fallen trunk as cover (`docs/design/ai.md`, *Cover* and
//! *Concealment*, 2026-12-08): two plants of a hedge kind close together are one line of
//! leaves to a line of sight, and the cover query offers the places behind the row as one
//! cover; a solid cylinder lying on its side is a fallen trunk, cover for the stance that
//! fits under it, which the query names and a behaviour takes there.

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
use gamecraft_sim::ai::REACT_KNOWLEDGE;
use gamecraft_sim::cover::{
    self, CoverAsk, CoverPoint, CoverSource, DEFAULT_CONCEALMENT_WEIGHT, Threat,
};
use gamecraft_sim::vegetation::{self, HEDGE_GAP_M};
use gamecraft_sim::{BrainState, CoverPhase, EventKind, PlantSpecies, Sim, Stance};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher, Plant,
    Shape, ShapeKind, Tags, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The species of these tests, all 0.6 m wide and 1.8 m tall with 6 metres of extinction per
/// metre (the library's hedge segments): `hedge` is a hedge kind, `loose` the same plant that
/// is not (so that the two can be told apart), and `bush` a shrub of the tests of
/// `it/cover_plants.rs`. All drop their leaves in winter.
fn species(hedge: bool) -> Arc<BTreeMap<String, PlantSpecies>> {
    let species = PlantSpecies {
        size_m: [0.6, 1.8],
        crown_base_m: 0.0,
        trunk_radius_m: None,
        density_per_m: 6.0,
        deciduous: true,
        hedge,
    };
    Arc::new(BTreeMap::from([
        ("hedge".to_string(), species),
        (
            "loose".to_string(),
            PlantSpecies {
                hedge: false,
                ..species
            },
        ),
        (
            "bush".to_string(),
            PlantSpecies {
                size_m: [3.0, 3.0],
                crown_base_m: 0.0,
                trunk_radius_m: None,
                density_per_m: 4.0,
                deciduous: true,
                hedge: false,
            },
        ),
    ]))
}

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

fn add(world: &mut World, name: &str, position: [f64; 3], components: Vec<Component>) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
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
        vec![Component::Plant(Plant {
            species: species.into(),
            seed: 0,
            growth: 1.0,
            leaf_density_per_m: None,
            felled: None,
        })],
    )
}

/// A row of nine hedge plants along x, `step_m` apart from centre to centre and centred on
/// the origin, 3 m north of it. The threat of these tests is north too: the places behind the
/// row lie south of it.
fn hedge_row(w: &mut World, step_m: f64) {
    for i in 0..9 {
        plant(
            w,
            &format!("Hedge {i}"),
            [step_m * (f64::from(i) - 4.0), 0.0, -3.0],
            "hedge",
        );
    }
}

/// A fallen trunk: a solid cylinder `diameter` wide and `length` long lying east to west with
/// its axis at `[x, y, z]`, from `x` westward (`roll_deg` 90 tips its top to the west). Its
/// base is the east end.
fn lying_log(w: &mut World, at: [f64; 3], diameter: f64, length: f64) -> EntityId {
    w.add_entity(EntityDraft {
        name: "log".into(),
        position: at,
        roll_deg: 90.0,
        components: vec![Component::Shape(Shape {
            kind: ShapeKind::Cylinder,
            size: [diameter, length, diameter],
            solid: true,
            visible: true,
            ..Shape::default()
        })],
        ..EntityDraft::default()
    })
    .unwrap()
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

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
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
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A red guard at `at` facing north with the AI numbers, a 12 m search for cover and no
/// reaction time, its behaviour tuned by `tune`, with `extra` components and the tags
/// `ordered` beside the one that names its team (`stance:prone`: what `gm.order` leaves): a
/// character has one tags component.
fn hider(
    w: &mut World,
    at: [f64; 3],
    tune: impl FnOnce(Behaviour) -> Behaviour,
    ordered: &[&str],
    extra: Vec<Component>,
) -> EntityId {
    let mut tags = vec!["team:red".to_string()];
    for tag in ordered {
        tags.push((*tag).to_string());
    }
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
                cover_search_m: 12.0,
                engage_range_m: 200.0,
                view_range_m: 100.0,
                ..Behaviour::default()
            })),
            Component::Tags(Tags { tags }),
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

/// Steps to `to`, counting the rounds that left the muzzles and the hits on `target`.
fn war_until(sim: &mut Sim, to: u64, target: EntityId) -> (usize, usize) {
    let (mut shots, mut hits) = (0, 0);
    while sim.tick() < to {
        sim.step(1);
        shots += sim.take_fired().iter().filter(|s| s.fired.fires()).count();
        hits += sim
            .take_events()
            .iter()
            .filter(|e| matches!(&e.kind, EventKind::Hit { target: Some(t), .. } if *t == target))
            .count();
    }
    (shots, hits)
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
fn two_hedge_plants_close_together_are_one_wall_of_leaves() {
    let mut w = field();
    let a = plant(&mut w, "Hedge A", [0.0, 0.0, -3.0], "hedge");
    let b = plant(&mut w, "Hedge B", [1.6, 0.0, -3.0], "hedge");
    assert_eq!(HEDGE_GAP_M, 2.0);
    assert_eq!(
        vegetation::hedge_neighbours(&w, None, w.entity(a).unwrap(), &species(true)),
        vec![b]
    );
    // A line from a threat 20 m north to the chest of a character behind the gap between the
    // two, through the middle of the gap: open where the plants are not a hedge kind (the
    // crowns are 0.3 m wide, the line passes 0.8 m from each), closed where they are: 0.6 m
    // of leaves at 6 per metre.
    let (from, to) = ([0.8, 1.6, -20.0], [0.8, 1.17, -0.9]);
    assert_eq!(
        vegetation::visibility(&w, None, &species(false), from, to),
        1.0
    );
    let seen = vegetation::visibility(&w, None, &species(true), from, to);
    assert!(seen < 0.03, "{seen}");
    // One leaf for the line, of the plant of the lower id: the denser of the two over the
    // stretch, and never both.
    let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let dir = gamecraft_sim::ray::normalize(delta).unwrap();
    let reach = dir[0] * delta[0] + dir[1] * delta[1] + dir[2] * delta[2];
    let leaves = vegetation::leaves_along(&w, None, &species(true), from, dir, reach);
    assert_eq!(leaves.len(), 1, "{leaves:?}");
    assert_eq!(leaves[0].entity, a);
    assert!((leaves[0].length_m - 0.6).abs() < 0.01, "{leaves:?}");
    assert_eq!(leaves[0].density_per_m, 6.0);
    // Near the top of the crown, where the ellipsoid is thin, the hedge is as thick as below:
    // a line along z at x = 0.2 misses a lone plant's crown there and crosses the slab.
    let (high_from, high_to) = ([0.2, 1.7, -20.0], [0.2, 1.7, 2.0]);
    assert_eq!(
        vegetation::visibility(&w, None, &species(false), high_from, high_to),
        1.0
    );
    assert!(vegetation::visibility(&w, None, &species(true), high_from, high_to) < 0.03);
    // Winter: the hedge keeps a tenth of its leaves, as a crown does.
    w.environment.leaf_fraction = Some(0.0);
    let bare = vegetation::visibility(&w, None, &species(true), from, to);
    assert!(bare > 0.65 && bare < 0.75, "{bare}");
    w.environment.leaf_fraction = None;
    // Three metres apart there is a way between the plants: not one hedge.
    let c = plant(&mut w, "Hedge C", [4.0, 0.0, -3.0], "hedge");
    assert_eq!(
        vegetation::hedge_neighbours(&w, None, w.entity(c).unwrap(), &species(true)),
        Vec::<EntityId>::new()
    );
    assert_eq!(
        vegetation::hedge_neighbours(&w, None, w.entity(b).unwrap(), &species(true)),
        vec![a]
    );
    let (open_from, open_to) = ([2.8, 1.6, -20.0], [2.8, 1.17, -0.9]);
    assert_eq!(
        vegetation::visibility(&w, None, &species(true), open_from, open_to),
        1.0
    );
    // A world whose table has no hedge kind, or none at all, sees what it always saw: the
    // hedge's own line is open.
    assert_eq!(
        vegetation::visibility(&w, None, &species(false), from, to),
        1.0
    );
    assert_eq!(
        vegetation::visibility(&w, None, &BTreeMap::new(), from, to),
        1.0
    );
    // A plant of a hedge kind that stands alone is a crown, as before.
    let mut alone = field();
    let one = plant(&mut alone, "Hedge", [0.0, 0.0, -3.0], "hedge");
    assert!(
        vegetation::hedge_neighbours(&alone, None, alone.entity(one).unwrap(), &species(true))
            .is_empty()
    );
    let through = ([0.0, 1.17, -20.0], [0.0, 1.17, 2.0]);
    assert_eq!(
        vegetation::visibility(&alone, None, &species(true), through.0, through.1),
        vegetation::visibility(&alone, None, &species(false), through.0, through.1)
    );
}

#[test]
fn the_query_offers_the_places_behind_a_hedge_as_one_wall() {
    fn hedge_places(found: &[CoverPoint]) -> Vec<&CoverPoint> {
        found
            .iter()
            .filter(|c| c.source == CoverSource::Hedge)
            .collect()
    }
    let mut w = field();
    // Planted a little loose: 1.6 m from centre to centre, a metre of open ground between
    // two crowns.
    hedge_row(&mut w, 1.6);
    let (joined, loose) = (species(true), species(false));
    let threats = [threat_at([0.8, 1.6, -20.0])];
    // Asked 3 m south of the row, in line with one of its gaps.
    let ask = ask([0.8, 0.0, 0.0], 10.0, &threats);
    let hedge = cover::evaluate_world(&w, None, &joined, &ask);
    let places = hedge_places(&hedge);
    // Behind every plant of the row and across every gap between two, each once: 9 + 8
    // places, all behind the row (the threat is north), every one concealed by the leaves
    // and protected by nothing.
    assert_eq!(places.len(), 17, "{places:?}");
    assert!(
        places.iter().all(|c| c.protection == 0.0
            && c.stance == Stance::Stand
            && c.concealment > 0.9
            && c.point[2] > -2.3
            && c.point[2] < -1.9),
        "{places:?}"
    );
    let near = |x: f64| {
        places
            .iter()
            .filter(|c| (c.point[0] - x).abs() < 0.4)
            .count()
    };
    for i in 0..9 {
        let x = 1.6 * (f64::from(i) - 4.0);
        assert_eq!(near(x), 1, "one place behind the plant at {x}: {places:?}");
    }
    for j in 0..8 {
        let x = 1.6 * (f64::from(j) - 3.5);
        assert_eq!(near(x), 1, "one place across the gap at {x}: {places:?}");
    }
    let here = |list: &[CoverPoint]| {
        list.iter()
            .find(|c| c.source == CoverSource::Here)
            .map(|c| c.concealment)
    };
    // The best of the whole query is where the character stands: it is behind the row
    // already, concealed as the places of the hedge are (a hedge hides wherever one stands
    // along it, `design/ai.md`, *Concealment*), and nearer than any of them.
    let best = hedge.first().unwrap();
    assert_eq!(best.source, CoverSource::Here, "{best:?}");
    assert!(best.protection == 0.0 && best.concealment > 0.9, "{best:?}");
    // The best of the hedge's places is the one straight behind the gap the character is
    // asked in line with, the nearest there is. Asked from in front of the row, in the open,
    // it is the best of the whole query (the hedge is taken from the open, as the guard of
    // the last test takes it), and where the character then stands conceals nothing.
    let gap = places[0];
    assert!(
        gap.protection == 0.0 && gap.reachable == Some(true),
        "{gap:?}"
    );
    assert!(gap.concealment > 0.9, "{gap:?}");
    assert!(
        (gap.point[0] - 0.8).abs() < 0.05 && (gap.point[2] + 2.1).abs() < 0.1,
        "{gap:?}"
    );
    let open = CoverAsk {
        feet: [0.8, 0.0, -5.0],
        ..ask
    };
    let from_the_open = cover::evaluate_world(&w, None, &joined, &open);
    let taken = from_the_open.first().unwrap();
    assert_eq!(taken.source, CoverSource::Hedge, "{from_the_open:?}");
    assert!(
        (taken.point[0] - 0.8).abs() < 0.05 && (taken.point[2] + 2.1).abs() < 0.1,
        "{taken:?}"
    );
    assert_eq!(
        here(&from_the_open),
        Some(0.0),
        "in the open, nothing conceals: {from_the_open:?}"
    );
    // A place behind the gap conceals as fully as one behind a plant; the same plants, not of
    // a hedge kind, leave that place in the open and offer no place of a hedge at all.
    let at_gap = CoverAsk {
        feet: gap.point,
        ..ask
    };
    let shrubs = cover::evaluate_world(&w, None, &loose, &ask);
    assert!(shrubs.iter().all(|c| c.source != CoverSource::Hedge));
    // Where the character stands, the two shrubs' crowns (0.3 m wide, 0.8 m from its line)
    // conceal nothing.
    assert_eq!(
        here(&shrubs),
        Some(0.0),
        "not where the character stands: {shrubs:?}"
    );
    assert_eq!(
        here(&cover::evaluate_world(&w, None, &loose, &at_gap)),
        Some(0.0)
    );
    assert!(here(&cover::evaluate_world(&w, None, &joined, &at_gap)).unwrap() > 0.9);
    // A weight of 0 leaves the hedge out, as it leaves every plant out: no place of the
    // hedge and none of a plant, and every other place, with its score, as in a world
    // without plants. (The leaves are still measured: `concealment` is what they take away
    // whoever asks; only the score passes them over, as `it/cover_plants.rs` proves.)
    let blind = CoverAsk {
        concealment_weight: 0.0,
        ..ask
    };
    let sighted = cover::evaluate_world(&w, None, &joined, &blind);
    assert!(
        sighted
            .iter()
            .all(|c| c.source != CoverSource::Hedge && c.source != CoverSource::Plant),
        "{sighted:?}"
    );
    let bare = cover::evaluate_world(&w, None, &BTreeMap::new(), &ask);
    assert_eq!(sighted.len(), bare.len(), "{sighted:?}");
    for (a, b) in sighted.iter().zip(bare.iter()) {
        assert!(
            a.point == b.point
                && a.source == b.source
                && a.reachable == b.reachable
                && a.peek == b.peek
                && a.score == b.score,
            "with the table and a weight of 0: {a:?}; without plants: {b:?}"
        );
    }
    // The running world agrees with the document, through the spatial index.
    let mut sim = Sim::new(w.clone()).unwrap();
    sim.set_plant_species(Arc::clone(&joined));
    settle(&mut sim);
    assert_eq!(sim.cover(&ask), hedge);
    // Planted tighter than a metre (0.8 m apart), the row has no gap over a metre: one place
    // behind every plant and none twice. A plant two along is a neighbour of the first too,
    // but the one between them makes that gap no gap: until 2026-12-09 its middle gave the
    // middle plant's place a second time, and nine plants offered sixteen places.
    let mut tight = field();
    hedge_row(&mut tight, 0.8);
    let found = cover::evaluate_world(&tight, None, &joined, &ask);
    let places = hedge_places(&found);
    assert_eq!(places.len(), 9, "{places:?}");
    assert!(
        places.iter().all(|c| c.protection == 0.0
            && c.stance == Stance::Stand
            && c.concealment > 0.9
            && c.point[2] > -2.3
            && c.point[2] < -1.9),
        "{places:?}"
    );
    for i in 0..9 {
        let x = 0.8 * (f64::from(i) - 4.0);
        assert_eq!(
            places
                .iter()
                .filter(|c| (c.point[0] - x).abs() < 0.3)
                .count(),
            1,
            "one place behind the plant at {x}: {places:?}"
        );
    }
}

#[test]
fn a_fallen_trunk_is_cover_for_the_stance_that_fits_behind_it() {
    let threats = [threat_at([12.0, 1.6, -20.0])];
    let ask = ask([12.0, 0.0, 0.0], 10.0, &threats);
    let none = BTreeMap::new();
    // A log 6 m long and 0.5 m thick, lying east to west 3 m north of where the character
    // stands: a standing character is seen over it, a crouched one too (its eyes at 0.91 m),
    // and a lying one is hidden. The place is offered with the stance it needs, and the
    // character's feet as far behind the wood as its head end is long.
    let mut w = field();
    let log = lying_log(&mut w, [15.0, 0.25, -3.0], 0.5, 6.0);
    let found = cover::evaluate_world(&w, None, &none, &ask);
    let trunks: Vec<&CoverPoint> = found
        .iter()
        .filter(|c| c.source == CoverSource::Trunk)
        .collect();
    assert_eq!(trunks.len(), 7, "one a metre along the log: {trunks:?}");
    assert!(
        trunks.iter().all(|c| c.protection == 1.0
            && c.stance == Stance::Prone
            && c.protected_by == Some(log)
            && c.around == Some(log)
            && c.point[2] > -1.0
            && c.point[2] < -0.9),
        "{trunks:?}"
    );
    let best = found.first().unwrap();
    assert_eq!(best.source, CoverSource::Trunk, "{best:?}");
    assert!(
        (best.point[0] - 12.0).abs() < 0.6,
        "straight ahead: {best:?}"
    );
    assert_eq!(best.reachable, Some(true));
    assert!(best.peek.is_some(), "it stands up there to fire: {best:?}");
    // Standing at that place, the character is seen: the trunk is no cover for a standing
    // body, and the leaves conceal nothing.
    let standing = CoverAsk {
        feet: best.point,
        ..ask
    };
    let here = cover::evaluate_world(&w, None, &none, &standing)
        .into_iter()
        .find(|c| c.source == CoverSource::Here)
        .unwrap();
    assert_eq!(here.protection, 0.0);
    assert_eq!(here.stance, Stance::Stand);
    assert_eq!(here.concealment, 0.0);
    // The running world agrees with the document.
    let sim = Sim::new(w.clone()).unwrap();
    assert_eq!(sim.cover(&ask), found);
    // A log 1.2 m thick: a crouched character fits under it, close behind the wood.
    w.remove_entity(log);
    let thick = lying_log(&mut w, [15.0, 0.6, -3.0], 1.2, 6.0);
    let found = cover::evaluate_world(&w, None, &none, &ask);
    let best = found.first().unwrap();
    assert_eq!(
        (best.source, best.stance, best.protected_by),
        (CoverSource::Trunk, Stance::Crouch, Some(thick)),
        "{best:?}"
    );
    assert_eq!(best.protection, 1.0);
    assert!((best.point[2] + 1.8).abs() < 0.05, "{best:?}");
    // Taller than a man: a wall, taken standing.
    w.remove_entity(thick);
    let tall = lying_log(&mut w, [15.0, 1.1, -3.0], 2.2, 6.0);
    let found = cover::evaluate_world(&w, None, &none, &ask);
    assert!(
        found.iter().any(|c| c.source == CoverSource::Trunk
            && c.stance == Stance::Stand
            && c.protection == 1.0
            && c.protected_by == Some(tall)),
        "{found:?}"
    );
    // An upright cylinder is a post: cover around it, and no trunk.
    w.remove_entity(tall);
    let post = add_shape(
        &mut w,
        ShapeKind::Cylinder,
        [0.5, 6.0, 0.5],
        [12.0, 0.0, -3.0],
        0.0,
        true,
    );
    let found = cover::evaluate_world(&w, None, &none, &ask);
    assert!(found.iter().all(|c| c.source != CoverSource::Trunk));
    assert!(
        found
            .iter()
            .any(|c| c.source == CoverSource::Solid && c.protection == 1.0),
        "{found:?}"
    );
    // A character that is crouched already, asked behind a log a metre thick: the query,
    // given its posture, finds the place for a crouched body.
    w.remove_entity(post);
    let metre = lying_log(&mut w, [15.0, 0.5, -3.0], 1.0, 6.0);
    let crouched = CoverAsk {
        height_m: 0.99,
        chest_m: 0.6435,
        eye_m: 0.9075,
        upright: 0.55,
        ..ask
    };
    let found = cover::evaluate_world(&w, None, &none, &crouched);
    let best = found.first().unwrap();
    assert_eq!(
        (best.source, best.stance, best.protected_by),
        (CoverSource::Trunk, Stance::Crouch, Some(metre)),
        "{best:?}"
    );
    assert_eq!(best.protection, 1.0);
}

#[test]
fn a_guard_lies_down_behind_a_fallen_trunk_and_fires_from_its_peek() {
    // A log 8 m long and 0.5 m thick 3 m north of the guard; a blue soldier 30 m north of it.
    let mut w = field();
    let log = lying_log(&mut w, [16.0, 0.25, -3.0], 0.5, 8.0);
    let guard = hider(
        &mut w,
        [12.0, 0.0, 0.0],
        |b| Behaviour { calm_s: 600.0, ..b },
        &[],
        vec![rifle()],
    );
    let blue = armed(&mut w, "blue", [12.0, 0.0, -30.0], 180.0);
    let fight = || {
        let mut sim = Sim::new(w.clone()).unwrap();
        settle(&mut sim);
        (sim, guard, blue, log)
    };
    let (mut sim, guard, blue, log) = fight();
    // It knows the enemy soon enough to react to it (knowledge 0.25, `design/ai.md`,
    // *Knowledge*) and takes the trunk from the alert: a behaviour in a fight, alert included,
    // fights from cover (*Cover*). The place is the one that hides a lying body.
    let chosen = first_tick(&mut sim, 120, |s| {
        s.ai(guard)
            .is_some_and(|a| a.cover.is_some_and(|c| c.at.source == CoverSource::Trunk))
    })
    .expect("it takes the trunk");
    assert!(chosen < 60, "at once: tick {chosen}");
    let c = sim.ai(guard).unwrap().cover.unwrap();
    assert_eq!(c.at.stance, Stance::Prone);
    assert_eq!(c.at.protected_by, Some(log));
    assert_eq!(c.at.protection, 1.0);
    step_to(&mut sim, chosen + 5);
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Alert {
            target: blue,
            wait_s: 0.0
        }
    );
    // It engages only once it has spotted its enemy, knowledge 1: at 30 m that is its spot
    // time over the distance's gain, 0.3 s after it first saw it. Its reaction time is 0, so
    // nothing is left to wait.
    let engaged = first_tick(&mut sim, chosen + 60, |s| {
        matches!(
            s.brain(guard).unwrap().state,
            BrainState::Engage { target } if target == blue
        )
    })
    .expect("it engages once it has spotted its enemy");
    assert!(engaged <= chosen + 30, "in its spot time: tick {engaged}");
    // It goes there and lies down behind the log: hidden from the blue soldier while it is
    // down, standing up at its peek to fire from where it is, and down again: every tick
    // counted.
    let mut down_since = None;
    let mut up_since = None;
    let mut first_shot = None;
    let mut hits = 0;
    let end = chosen + 60 * 20;
    while sim.tick() < end {
        sim.step(1);
        hits += sim
            .take_events()
            .iter()
            .filter(|e| matches!(&e.kind, EventKind::Hit { target: Some(t), .. } if *t == blue))
            .count();
        if first_shot.is_none()
            && sim
                .take_fired()
                .iter()
                .any(|s| s.entity == guard && s.fired.fires())
        {
            let phase = sim.ai(guard).unwrap().cover.map(|c| c.phase);
            first_shot = Some((sim.tick(), sim.sees(guard, blue), phase));
        }
        sim.take_fired();
        let ai = sim.ai(guard).unwrap();
        let cover = ai.cover.expect("it keeps its cover");
        assert_eq!(cover.at.source, CoverSource::Trunk);
        let p = sim.world().entity(guard).unwrap().position;
        let upright = sim.posture(guard).unwrap().upright;
        if horizontal(p, cover.at.point) > 0.35 {
            assert!(
                matches!(cover.phase, CoverPhase::Move { .. }),
                "{cover:?} at {p:?}"
            );
            assert!(p[2] > -1.4, "never in front of the log: {p:?}");
            down_since = None;
            up_since = None;
            continue;
        }
        match cover.phase {
            CoverPhase::Hide { .. } => {
                up_since = None;
                let since = *down_since.get_or_insert(sim.tick());
                // A second and a half after it began to hide (the time a body takes to lie
                // down), it is on the ground and out of sight.
                if sim.tick() >= since + 90 {
                    assert!(upright <= 0.21, "lying: {upright}");
                    assert!(!sim.sees(blue, guard), "hidden behind the log");
                }
            }
            CoverPhase::Peek { .. } => {
                down_since = None;
                let since = *up_since.get_or_insert(sim.tick());
                if sim.tick() >= since + 90 {
                    assert!(upright >= 0.9, "up to fire: {upright}");
                }
            }
            CoverPhase::Move { .. } => {}
        }
    }
    // Its first shot came from its peek, its eyes over the wood: it fires as it rises there,
    // from the moment it sees the enemy, and not while it goes down or lies hidden
    // (2026-12-23; before, the first one left as it went down).
    let (shot_at, sees, phase) = first_shot.expect("it fires from behind the log within 20 s");
    assert!(
        sees && matches!(phase, Some(CoverPhase::Peek { .. })),
        "it fired at what it saw from its peek: {phase:?} at tick {shot_at}"
    );
    assert!(hits >= 1, "a round of the guard reached the blue soldier");
    // The same fight, the same hash.
    let hash = sim.state_hash();
    drop(sim);
    let (mut again, _, _, _) = fight();
    settle(&mut again);
    war_until(&mut again, end, blue);
    assert_eq!(again.state_hash(), hash);
}

#[test]
fn an_order_to_keep_a_stance_wins_over_the_one_the_trunk_needs() {
    // A log 1.2 m thick hides a crouched body; the guard was ordered prone, lower still.
    let mut w = field();
    let log = lying_log(&mut w, [16.0, 0.6, -3.0], 1.2, 8.0);
    let guard = hider(
        &mut w,
        [12.0, 0.0, 0.0],
        |b| Behaviour { calm_s: 600.0, ..b },
        &["stance:prone"],
        vec![],
    );
    let _blue = armed(&mut w, "blue", [12.0, 0.0, -30.0], 180.0);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let chosen = first_tick(&mut sim, 120, |s| {
        s.ai(guard)
            .is_some_and(|a| a.cover.is_some_and(|c| c.at.source == CoverSource::Trunk))
    })
    .expect("it takes the trunk");
    let c = sim.ai(guard).unwrap().cover.unwrap();
    assert_eq!(
        (c.at.stance, c.at.protected_by),
        (Stance::Crouch, Some(log))
    );
    let (_, hits) = war_until(&mut sim, chosen + 60 * 12, guard);
    assert_eq!(hits, 0, "nobody fires at it");
    assert!(
        sim.posture(guard).unwrap().upright <= 0.21,
        "it stays prone"
    );
    assert!(sim.world().entity(guard).unwrap().position[2] < -1.0);
    // Nor does it rise at its peek, where a body without the order stands up to fire: twelve
    // seconds more, every tick counted.
    let mut peak: f64 = 0.0;
    let end = sim.tick() + 60 * 12;
    while sim.tick() < end {
        sim.step(1);
        peak = peak.max(sim.posture(guard).unwrap().upright);
    }
    assert!(peak <= 0.21, "it never rises: {peak}");
}

#[test]
fn a_guard_hides_behind_a_hedge_and_is_not_spotted_from_afar() {
    const RUN: u64 = 900;
    let hides = |hedge: bool| {
        let mut w = field();
        hedge_row(&mut w, 1.6);
        // In the open, 3 m in front of the row on the enemy's side and in line with one of
        // its gaps; the enemy 54 m north of it.
        let guard = hider(
            &mut w,
            [0.8, 0.0, -6.0],
            |b| Behaviour { calm_s: 120.0, ..b },
            &[],
            vec![],
        );
        let blue = watcher(&mut w, [0.8, 0.0, -60.0]);
        let mut sim = Sim::new(w).unwrap();
        sim.set_plant_species(species(hedge));
        (sim, guard, blue)
    };
    let (mut sim, guard, blue) = hides(true);
    // It knows the enemy at 54 m soon enough to react to it (knowledge 0.25: a sixth of a
    // second, `design/ai.md`, *Knowledge*) and goes for the cover in reach: the hedge, behind
    // the gap it stands in line with, the nearest of its places.
    let left = first_tick(&mut sim, 120, |s| {
        s.ai(guard).is_some_and(|a| {
            a.cover
                .is_some_and(|c| c.concealed() && c.at.source == CoverSource::Hedge)
        })
    })
    .expect("it chooses the hedge");
    assert!(left < 60, "at once: tick {left}");
    let c = sim.ai(guard).unwrap().cover.unwrap();
    assert_eq!(c.at.protection, 0.0);
    assert!(
        (c.at.point[0] - 0.8).abs() < 0.1 && (c.at.point[2] + 2.1).abs() < 0.1,
        "behind the gap, a metre behind the row: {:?}",
        c.at.point
    );
    // It was on the alert for the enemy when it took the hedge, and engages it without having
    // spotted it (knowledge 1 takes its whole spot time of 0.5 s at 54 m): turned round to go,
    // it no longer sees the enemy, and a behaviour hidden in the leaves with its reaction time
    // over engages what it knows (`design/ai.md`, *Concealment*).
    let engaged = first_tick(&mut sim, left + 60, |s| {
        matches!(
            s.brain(guard).unwrap().state,
            BrainState::Engage { target } if target == blue
        )
    })
    .expect("it engages its enemy");
    let known_then = sim.ai(guard).unwrap().knows(blue);
    assert!(
        known_then < 1.0,
        "before it ever spotted it: {known_then} at tick {engaged}"
    );
    // Behind the hedge it stays, hidden, for 15 s; the enemy gets to know it only while it
    // crossed the open, never as far as reacting to it (counted: every tick).
    let mut most_known: f64 = 0.0;
    let mut hidden_since = None;
    let mut tick = sim.tick();
    while tick < RUN {
        sim.step(1);
        tick = sim.tick();
        let ai = sim.ai(guard).unwrap();
        let cover = ai.cover.expect("it keeps its cover");
        assert_eq!(cover.at.source, CoverSource::Hedge);
        let p = sim.world().entity(guard).unwrap().position;
        if horizontal(p, cover.at.point) <= 0.35 {
            if let Some(t0) = hidden_since {
                assert!(
                    tick <= t0 + 1 || matches!(cover.phase, CoverPhase::Hide { .. }),
                    "in the hedge it stays hidden and never peeks: {cover:?}"
                );
            }
            hidden_since.get_or_insert(tick);
            assert!(p[2] < -1.5, "behind the row: {p:?}");
        } else {
            // On its way: straight back through the gap, in the open until the row hides it.
            assert!(
                matches!(cover.phase, CoverPhase::Move { .. }),
                "{cover:?} at {p:?}"
            );
            assert!(
                (p[0] - 0.8).abs() < 0.4,
                "straight back through the gap: {p:?}"
            );
        }
        most_known = most_known.max(sim.ai(blue).unwrap().knows(guard));
    }
    let since = hidden_since.expect("it reaches the hedge");
    assert!(since < 120, "behind the hedge by tick {since}");
    assert!(most_known < REACT_KNOWLEDGE, "known at most {most_known}");
    assert!(matches!(sim.brain(blue).unwrap().state, BrainState::Guard));
    assert!(
        !sim.sees(guard, blue),
        "it cannot see the enemy through the hedge"
    );
    assert_eq!(
        sim.brain(guard).unwrap().state,
        BrainState::Engage { target: blue }
    );
    // The same plants, not of a hedge kind: the gap in front of the guard is no cover, and
    // what it finds is a shrub's place behind one of the two plants beside it.
    let (mut sim, guard, blue) = hides(false);
    let left = first_tick(&mut sim, 120, |s| {
        s.ai(guard)
            .is_some_and(|a| a.cover.is_some_and(|c| c.concealed()))
    })
    .expect("it chooses a plant");
    // The place it takes is behind one plant or the other, not in the gap between them.
    assert!(left < 60, "at once: tick {left}");
    let c = sim.ai(guard).unwrap().cover.unwrap();
    assert_eq!(c.at.source, CoverSource::Plant);
    let x = c.at.point[0];
    assert!(
        x.abs() < 0.1 || (x - 1.6).abs() < 0.1,
        "behind the plant at 0 or the one at 1.6: {:?}",
        c.at.point
    );
    let _ = blue;
}

/// Steps `sim` to the tick `to`.
fn step_to(sim: &mut Sim, to: u64) {
    sim.step(u32::try_from(to.saturating_sub(sim.tick())).unwrap_or(0));
}
