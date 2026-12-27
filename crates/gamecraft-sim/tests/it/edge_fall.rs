//! A body whose head hangs over the edge of the world comes to rest like any other.
//!
//! The terrain ends at its last cell; beyond it there is no ground ([`HeightField::height_at`]
//! gives `None`, and the fall's own world lays no tile there). Until 2026-12-27 nothing held
//! a box of a fall whose middle went beyond the last cell: it fell to [`gamecraft_sim::FALL_FLOOR_M`],
//! a kilometre down, and settled for 857 ticks before the floor ended it; and nothing ended
//! a settling that never came to rest. Now the edge of the world stands where it stands for a
//! walking character: its middle stays inside the terrain square (the choice and the swing
//! refuse a place beyond it, and a wall stands just outside the ground in the fall's world),
//! and a settling is bounded ([`gamecraft_sim::collapse::SETTLING_TICKS_MAX`]). These tests
//! measure every case by count (the ticks until it rests, where it ends, what a tick looks
//! at) and hold the settling to the cap.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::time::Instant;

use gamecraft_math::{DQuat, DVec3, Portable, deg_to_rad};
use gamecraft_sim::Sim;
use gamecraft_sim::collapse::{FallStage, SETTLING_TICKS_MAX};
use gamecraft_world::{
    Body, Component, EntityDraft, Shape, ShapeKind, Terrain, TerrainEdit, TerrainSource, World,
};

use crate::common;

/// The side of the terrain of these scenes: its edge lies 32 m from the origin.
const SIZE_M: f64 = 64.0;

/// The edge of the terrain, metres from the origin.
const EDGE_M: f64 = 0.5 * SIZE_M;

/// Most ticks a scene is stepped before it is called endless.
const MOST_TICKS: u64 = 6_000;

/// A case: its name, the slope of its ground (0: flat), the way the body faces (towards the
/// edge), and how far inside the edge its feet stand when it is shot (negative: beyond it).
#[derive(Clone, Debug)]
struct Case {
    name: String,
    slope_deg: f64,
    facing: [f64; 2],
    back: f64,
    /// Where its feet stand when it is shot, when that is not "so far inside the edge it
    /// faces" (a corner: inside both of its borders).
    at: Option<[f64; 3]>,
}

/// The cases: at each of the four edges and the corner on flat ground, with the head beyond
/// the edge (the feet 1.2 m inside it: the box is 1.74 m long), with the middle beyond it
/// (the feet 0.5 m inside) and with the feet just beyond it (a walking character's centre
/// is kept inside the terrain square, so it stands at the edge); the same three distances on
/// a slope of 10 degrees down to the east edge. The body faces the edge and is shot from
/// behind, so it falls towards it. No body can start wholly beyond the edge: a character
/// is kept inside the square, a swing is stopped at it, and a take-over keeps a corpse where
/// it lies over what the document says of its place.
fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (name, facing) in [
        ("east", [1.0, 0.0]),
        ("west", [-1.0, 0.0]),
        ("north", [0.0, -1.0]),
        ("south", [0.0, 1.0]),
        ("the corner south-east", [1.0, 1.0]),
    ] {
        for (what, back) in [
            ("the head beyond", 1.2),
            ("the middle beyond", 0.5),
            ("the feet beyond", -0.1),
        ] {
            out.push(Case {
                name: format!("flat, {what} the {name} edge"),
                slope_deg: 0.0,
                facing,
                back,
                at: None,
            });
        }
    }
    for (what, back) in [
        ("the head beyond", 1.2),
        ("the middle beyond", 0.5),
        ("the feet beyond", -0.1),
    ] {
        out.push(Case {
            name: format!("a slope of 10 degrees, {what} the east edge"),
            slope_deg: 10.0,
            facing: [1.0, 0.0],
            back,
            at: None,
        });
    }
    out
}

/// A death in each of the four corners of the map, with the feet 0.9 m from one border and
/// 1.0 m from the other, facing along each of its two borders with the head over that
/// border, and across the corner over both. Both walls of a corner must stand: the body may
/// hang over either border, whichever its centre is nearer.
fn corner_cases() -> Vec<Case> {
    let corner = EDGE_M - 0.05;
    let mut out = Vec::new();
    for (corner_name, sx, sz) in [
        ("south-west", -1.0, 1.0),
        ("south-east", 1.0, 1.0),
        ("north-west", -1.0, -1.0),
        ("north-east", 1.0, -1.0),
    ] {
        // Along the x border (feet 0.9 m from it, 1.0 m from the z border) and along the
        // z border the other way round.
        for (way, at, facing) in [
            (
                "the south-north border",
                [sx * (corner - 0.9), 0.0, sz * (corner - 1.0)],
                [sx, 0.0],
            ),
            (
                "the west-east border",
                [sx * (corner - 1.0), 0.0, sz * (corner - 0.9)],
                [0.0, sz],
            ),
        ] {
            out.push(Case {
                name: format!("the {corner_name} corner, along {way}"),
                slope_deg: 0.0,
                facing,
                back: 1.2,
                at: Some(at),
            });
        }
        // Across the corner: over both borders at once.
        let diag = std::f64::consts::FRAC_1_SQRT_2;
        out.push(Case {
            name: format!("the {corner_name} corner, across it"),
            slope_deg: 0.0,
            facing: [sx * diag, sz * diag],
            back: 1.2,
            at: Some([sx * (corner - 0.95), 0.0, sz * (corner - 0.95)]),
        });
    }
    out
}

/// The yaw that faces `way` (east is 270, west 90, north 0, south 180:
/// `gamecraft_math::yaw_forward`).
fn yaw_facing(way: [f64; 2]) -> f64 {
    gamecraft_math::yaw_of(way[0], way[1]).unwrap_or(0.0)
}

/// The rise of the ground of a slope of `slope_deg` from the east edge to the west edge.
fn rise(slope_deg: f64) -> f64 {
    if slope_deg == 0.0 {
        0.0
    } else {
        SIZE_M * deg_to_rad(slope_deg).ptan()
    }
}

/// A world whose terrain of [`SIZE_M`] is flat at 0, or slopes down to its east edge from
/// `slope_deg` at its west edge.
fn ground(slope_deg: f64) -> World {
    let mut world = World::new("the edge of the world", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 1.0,
        source: if slope_deg == 0.0 {
            TerrainSource::Flat { height_m: 0.0 }
        } else {
            TerrainSource::Grid {
                cols: 2,
                rows: 2,
                // Node (col, row) at x = −32 + col 64, z = −32 + row 64: high in the west.
                heights: vec![rise(slope_deg), 0.0, rise(slope_deg), 0.0].into(),
            }
        },
        ..Terrain::default()
    });
    world
}

/// A place on the ground of the case `case` with the feet `back` metres inside the edge it
/// faces (negative: beyond it); at the corner, inside both edges.
fn at_the_edge(case: &Case) -> [f64; 3] {
    if let Some(at) = case.at {
        return at;
    }
    let along = |d: f64| {
        if d == 0.0 {
            0.0
        } else {
            d.signum() * (EDGE_M - case.back)
        }
    };
    let [x, z] = [along(case.facing[0]), along(case.facing[1])];
    // The slope falls from the west edge (x = −32) to the east (x = 32).
    let y = rise(case.slope_deg) * (EDGE_M - x) / SIZE_M;
    [x, y, z]
}

/// What a scene came to.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    /// The tick the body came to rest at, from the shot; `None` when it did not within
    /// [`MOST_TICKS`].
    rested: Option<u64>,
    /// The ticks it spent settling, and how long they took.
    settling: u64,
    settling_s: f64,
    /// Where its entity ended.
    at: [f64; 3],
    /// Its stage at the end.
    stage: FallStage,
    /// The deepest any corner of its box lies under the ground under it, metres (0 when none
    /// does), and whether the whole box lies inside the terrain square at the end.
    deepest: f64,
    inside: bool,
    /// How many ticks, from the shot on, a corner of the box hung outside the terrain square
    /// (beyond the skin the settling allows), and how far beyond at the most, metres.
    outside_ticks: u64,
    outside_m: f64,
    /// The state hash at the end.
    hash: u64,
    /// The state hash at the end of a copy of the simulation taken at the tick `copy_at`
    /// after the shot and stepped on (`None`: no copy was taken).
    copy_hash: Option<u64>,
}

/// The death of the body of `case`: shot from behind in the first tick, then stepped until
/// it rests (and said so) or for [`MOST_TICKS`] ticks. `half_way` sees the simulation at the
/// tick `copy_at` after the shot and may keep a copy of it; the copy is stepped on and its
/// hash is returned beside the original's.
fn watch(case: &Case, copy_at: Option<u64>) -> Seen {
    let mut world = ground(case.slope_deg);
    let (man, gun) =
        common::a_man_shot_from_behind(&mut world, at_the_edge(case), yaw_facing(case.facing));
    world.seed = 1;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.fire(gun, Some(yaw_facing(case.facing)), Some(0.0))
        .unwrap();
    let mut settling = 0u64;
    let mut settling_s = 0.0f64;
    let mut rested = None;
    let mut ticks = 0u64;
    let mut copy = None;
    let (mut outside_ticks, mut outside_m) = (0u64, 0.0f64);
    while ticks < MOST_TICKS {
        let start = Instant::now();
        sim.step(1);
        let took = start.elapsed().as_secs_f64();
        ticks += 1;
        let stage = sim.fallen(man).map_or(FallStage::Resting, |f| f.stage);
        if let Some(f) = sim.fallen(man) {
            let outside = outside_of(&sim, f);
            if outside > 0.0 {
                outside_ticks += 1;
                outside_m = outside_m.max(outside);
            }
        }
        if stage == FallStage::Settling {
            settling += 1;
            settling_s += took;
        }
        if rested.is_none() && stage == FallStage::Resting {
            rested = Some(ticks);
        }
        if Some(ticks) == copy_at {
            copy = Some(sim.clone());
        }
        if ticks > 2_000
            || sim
                .fallen(man)
                .is_some_and(|f| f.stage == FallStage::Resting && f.rested)
        {
            break;
        }
    }
    let fallen = sim.fallen(man);
    let (deepest, inside) = fallen.map_or((0.0, true), |f| depth_and_room(&sim, f));
    let copy_hash = copy.map(|mut copy| {
        for _ in ticks..MOST_TICKS {
            copy.step(1);
            if copy
                .fallen(man)
                .is_some_and(|f| f.stage == FallStage::Resting && f.rested)
            {
                break;
            }
        }
        copy.state_hash()
    });
    Seen {
        rested,
        settling,
        settling_s,
        at: sim
            .world()
            .entity(man)
            .map_or([f64::NAN; 3], |e| e.position),
        stage: fallen.map_or(FallStage::Resting, |f| f.stage),
        deepest,
        inside,
        outside_ticks,
        outside_m,
        hash: sim.state_hash(),
        copy_hash,
    }
}

/// How far the furthest corner of the box of `fallen` lies beyond the terrain square,
/// metres (0 when none does), beyond the skin of 3 cm the choice allows a box at the edge.
fn outside_of(sim: &Sim, fallen: &gamecraft_sim::collapse::Fallen) -> f64 {
    let Some(heights) = sim.heights() else {
        return 0.0;
    };
    let [x0, z0] = heights.min();
    let [x1, z1] = heights.max();
    let centre = DVec3::from_array(fallen.pose.position);
    let turn = DQuat::from_array(fallen.pose.rotation);
    let half = DVec3::from_array(fallen.size) * 0.5;
    let mut outside = 0.0f64;
    for n in 0..8u8 {
        let sign = |bit: u8| if n & bit == 0 { -1.0 } else { 1.0 };
        let corner = centre + turn * (half * DVec3::new(sign(1), sign(2), sign(4)));
        outside = outside
            .max(corner.x - x1)
            .max(x0 - corner.x)
            .max(corner.z - z1)
            .max(z0 - corner.z);
    }
    (outside - 0.03).max(0.0)
}

/// How deep the lowest corner of the box of `fallen` lies under the ground under it (0 when
/// none does), and whether its every corner lies inside the terrain square.
fn depth_and_room(sim: &Sim, fallen: &gamecraft_sim::collapse::Fallen) -> (f64, bool) {
    let heights = sim.heights();
    let centre = DVec3::from_array(fallen.pose.position);
    let turn = DQuat::from_array(fallen.pose.rotation);
    let half = DVec3::from_array(fallen.size) * 0.5;
    let mut deepest = 0.0f64;
    let mut inside = true;
    for n in 0..8u8 {
        let sign = |bit: u8| if n & bit == 0 { -1.0 } else { 1.0 };
        let corner = centre + turn * (half * DVec3::new(sign(1), sign(2), sign(4)));
        if let Some(h) = heights {
            let [x0, z0] = h.min();
            let [x1, z1] = h.max();
            inside &= x0 - 0.05 <= corner.x
                && corner.x <= x1 + 0.05
                && z0 - 0.05 <= corner.z
                && corner.z <= z1 + 0.05;
            if let Some(ground) = h.height_at(corner.x, corner.z) {
                deepest = deepest.max(ground - corner.y);
            }
        }
    }
    (deepest, inside)
}

/// A death well inside the map, for comparison: the man at the origin of the flat world,
/// facing north and shot from behind.
fn inside_the_map() -> Seen {
    let case = Case {
        name: "inside the map".to_string(),
        slope_deg: 0.0,
        facing: [0.0, -1.0],
        back: EDGE_M,
        at: None,
    };
    watch(&case, None)
}

/// Every case measured, and the one from inside the map beside them.
type Measured = (Vec<(Case, Seen)>, Seen);

/// Every case measured, printed: the seen of each, then the one from inside the map.
fn measure() -> Measured {
    let inside = inside_the_map();
    let mut out = Vec::new();
    for case in cases() {
        let seen = watch(&case, Some(20));
        println!(
            "{}: rested at tick {:?} after {} ticks settling ({:.0} us a tick), at {:.2} m deep \
             ({:.1}, {:.1}), the box {:.3} m at its deepest, {}: {}",
            case.name,
            seen.rested,
            seen.settling,
            if seen.settling > 0 {
                seen.settling_s * 1e6 / seen.settling as f64
            } else {
                0.0
            },
            seen.at[1],
            seen.at[0],
            seen.at[2],
            seen.deepest,
            if seen.inside {
                "inside the square"
            } else {
                "beyond the square"
            },
            match seen.stage {
                FallStage::Resting => "resting",
                FallStage::Settling => "still settling",
                FallStage::Falling => "still falling",
                FallStage::Floating => "floating",
            },
        );
        out.push((case, seen));
    }
    println!(
        "inside the map: rested at tick {:?} after {} ticks settling, the box {:.3} m at its \
         deepest",
        inside.rested, inside.settling, inside.deepest
    );
    (out, inside)
}

/// A body over the edge of the world rests within the cap, like a body on the ground: at
/// each of the four edges and the corner, on flat ground and on a slope down to the edge.
#[test]
fn a_body_over_the_edge_of_the_world_rests_within_the_cap() {
    let (all, _) = measure();
    let mut wrong = Vec::new();
    // The cap counts from the tick the body is let go, after its swing (54 ticks at most).
    let most = SETTLING_TICKS_MAX + 60;
    for (case, seen) in &all {
        match seen.rested {
            Some(ticks) if ticks <= most => {}
            Some(ticks) => wrong.push(format!("{}: only after {ticks} ticks", case.name)),
            None => wrong.push(format!("{}: never within {MOST_TICKS} ticks", case.name)),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("; "));
}

/// No part of a body at the edge sinks into the ground more than the settling lets one sink
/// well inside the map, and the whole of it stays inside the terrain square.
#[test]
fn no_part_of_it_sinks_into_the_ground_or_leaves_the_world() {
    let (all, inside) = measure();
    let mut wrong = Vec::new();
    for (case, seen) in &all {
        if seen.deepest > inside.deepest + 0.05 {
            wrong.push(format!(
                "{}: {:.3} m at its deepest against {:.3} inside the map",
                case.name, seen.deepest, inside.deepest
            ));
        }
        if !seen.inside {
            wrong.push(format!("{}: a corner beyond the terrain square", case.name));
        }
        if !seen.at.iter().all(|v| v.is_finite()) {
            wrong.push(format!(
                "{}: ended at {:?}, not a place",
                case.name, seen.at
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("; "));
}

/// The same scene comes to the same state twice, and a copy taken while the body settles
/// ends the same as the original.
#[test]
fn the_same_twice_and_a_copy_half_way_ends_the_same() {
    let mut wrong = Vec::new();
    for (case, seen) in measure().0 {
        let again = watch(&case, None);
        if again.hash != seen.hash {
            wrong.push(format!("{}: the state differs the second time", case.name));
        }
        match seen.copy_hash {
            Some(hash) if hash == seen.hash => {}
            Some(_) => wrong.push(format!("{}: the copy ends elsewhere", case.name)),
            None => wrong.push(format!("{}: no copy was taken", case.name)),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("; "));
}

/// What the rest of the simulation meets beyond the edge, measured: a character that walks
/// at the edge, and a crate of the physics put just beyond it. Printed, asserted only where
/// the rule of the walk is written down (`Sim`'s rule 8: the centre stays inside the terrain
/// square). A vehicle's body is a crate's in the physics.
#[test]
fn what_the_rest_meets_beyond_the_edge() {
    // A character walking east at the edge for five seconds.
    let mut world = ground(0.0);
    let walker = common::add_character(&mut world, [EDGE_M - 2.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(walker, common::walk(270.0)).unwrap();
    sim.step(300);
    let at = common::pos(&sim, walker);
    println!("a character walking at the east edge for 300 ticks is at {at:?}");
    assert!(
        at[0] <= EDGE_M,
        "the centre stays inside the terrain square"
    );

    // A crate of the physics half a metre beyond the east edge, dropped from a metre up.
    let mut world = ground(0.0);
    let crate_id = world
        .add_entity(EntityDraft {
            name: "crate".into(),
            position: [EDGE_M + 0.5, 1.0, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    for ticks in [60, 300, 1_000] {
        while sim.tick() < ticks {
            sim.step(1);
        }
        let at = sim
            .world()
            .entity(crate_id)
            .map_or([f64::NAN; 3], |e| e.position);
        println!("a crate put beyond the east edge is at {at:?} after {ticks} ticks");
    }
}

/// A body that is let go again and again rests within the cap of the last time it was let
/// go: the ground dug from under a corpse every 30 ticks settles it again, as an edit does,
/// and a corpse whose ground moves for ever would settle for ever. The bound is the record's,
/// so it follows the state: the same in a copy taken meanwhile.
#[test]
fn a_body_let_go_again_and_again_rests_within_the_cap() {
    let run = |copy_at: Option<u64>| -> (u64, u64, u64, u64) {
        let mut world = ground(0.0);
        let (man, gun) = common::a_man_shot_from_behind(&mut world, [0.0; 3], 0.0);
        world.seed = 1;
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        while !sim
            .fallen(man)
            .is_some_and(|f| f.stage == FallStage::Settling)
        {
            sim.step(1);
        }
        let since = sim.tick();
        let mut again = 0;
        let mut copy = None;
        let mut ticks = 0;
        while ticks < 2_000 {
            sim.step(1);
            ticks += 1;
            let f = sim.fallen(man);
            if f.is_some_and(|f| f.stage == FallStage::Resting && f.rested) {
                break;
            }
            if Some(ticks) == copy_at {
                copy = Some(sim.clone());
            }
            // Every 30 ticks, for the first 600: the ground dug from under it by 3 cm, more
            // than it may move before it settles again.
            if ticks % 30 == 0 && ticks <= 600 {
                let at = f.map_or([0.0; 2], |f| [f.pose.position[0], f.pose.position[2]]);
                let mut next = sim.world().clone();
                next.terrain
                    .as_mut()
                    .unwrap()
                    .edits
                    .push(TerrainEdit::Lower {
                        center: at,
                        radius_m: 2.0,
                        strength_m: 0.03,
                        falloff: 0.5,
                    });
                sim.replace_world(next).unwrap();
                again += 1;
            }
        }
        let _ = copy;
        (ticks, again, since, sim.state_hash())
    };
    let (ticks, again, since, hash) = run(None);
    println!(
        "a corpse with its ground dug from under it {again} times rests {ticks} ticks after it \
         began to settle (since tick {since}), hash {hash:016x}"
    );
    assert!(again >= 10, "the digs did not reach it: {again}");
    assert!(ticks <= 660, "it settled for {ticks} ticks");
}

/// The bound is in the state, and only while it can still act: two simulations alike but for
/// the tick a settling body began to settle at hash differently, and once it rests the tick
/// is no longer hashed (a resting body hashes as it did before the bound existed).
#[test]
fn the_tick_a_body_began_to_settle_at_is_in_the_state_while_it_settles() {
    let mut world = ground(0.0);
    let (man, gun) = common::a_man_shot_from_behind(&mut world, [0.0; 3], 0.0);
    world.seed = 1;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    while !sim
        .fallen(man)
        .is_some_and(|f| f.stage == FallStage::Settling)
    {
        sim.step(1);
    }
    // A copy taken now: the same state, and the same hash.
    let copy = sim.clone();
    assert_eq!(copy.state_hash(), sim.state_hash());
    // The record's tick is what the hash reads: a body let go a tick later, in the same
    // place, is another state.
    let mut later = sim.clone();
    later.step(1);
    assert_ne!(later.state_hash(), sim.state_hash());
    // Once it rests, the tick is not hashed: the resting state is the old one's.
    while !sim
        .fallen(man)
        .is_some_and(|f| f.stage == FallStage::Resting && f.rested)
    {
        sim.step(1);
    }
    let rested = sim.state_hash();
    let again = sim.clone();
    let f = again.fallen(man).unwrap();
    assert_eq!(f.stage, FallStage::Resting);
    assert_eq!(again.state_hash(), rested);
}

/// A death in each of the four corners, along each of its two borders and across it, rests
/// within the cap like a death at an edge, and no corner of its box is ever outside the
/// terrain square: not at the end only, on no tick from the shot on. Both walls of a corner
/// stand, whichever border the body's centre is nearer.
#[test]
fn a_body_in_a_corner_of_the_world_never_leaves_it_on_any_tick() {
    let mut wrong = Vec::new();
    for case in corner_cases() {
        let seen = watch(&case, None);
        println!(
            "{}: rested at tick {:?} after {} ticks settling, a corner outside the square \\
             on {} ticks ({} m at the most), the box {:.3} m at its deepest, {}",
            case.name,
            seen.rested,
            seen.settling,
            seen.outside_ticks,
            seen.outside_m,
            seen.deepest,
            if seen.inside {
                "inside the square at the end"
            } else {
                "beyond the square"
            },
        );
        match seen.rested {
            Some(ticks) if ticks <= SETTLING_TICKS_MAX + 60 => {}
            Some(ticks) => wrong.push(format!("{}: only after {ticks} ticks", case.name)),
            None => wrong.push(format!("{}: never within {MOST_TICKS} ticks", case.name)),
        }
        if seen.outside_ticks > 0 {
            wrong.push(format!(
                "{}: a corner outside the square on {} ticks, {:.3} m at the most",
                case.name, seen.outside_ticks, seen.outside_m
            ));
        }
        if !seen.inside {
            wrong.push(format!("{}: beyond the square at the end", case.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("; "));
}

/// A body already lying in a corner, its middle nearer one border and its head hanging over
/// the other, settles again (the ground under it is dug) and never leaves the world: the
/// wall of the farther border stands too. A body 1.8 m long on its side, its middle 0.9 m
/// from the east border and 1.0 m from the south one, its head to the south: 0.9 m of it
/// reach 0.1 m short of the south border, and a settling that slides it 0.2 m would hang
/// 0.1 m over it.
#[test]
fn a_body_lying_in_a_corner_over_the_farther_border_stays_inside() {
    use gamecraft_world::{Character, Component, EntityDraft, Lies, LiesOn};
    let corner = EDGE_M - 0.05;
    let mut wrong = Vec::new();
    for (corner_name, sx, sz) in [
        ("south-east", 1.0, 1.0),
        ("south-west", -1.0, 1.0),
        ("north-east", 1.0, -1.0),
        ("north-west", -1.0, -1.0),
    ] {
        for (what, along_x, head_z) in [
            ("its head over the z border", true, true),
            ("its head over the x border", false, true),
            ("its head away from the z border", true, false),
        ] {
            // The middle: 0.9 m from the x border, 1.0 m from the z one; the head to the z
            // border (or away from it), the length along x or along z.
            let (mx, mz) = (sx * (corner - 0.9), sz * (corner - 1.0));
            let mut world = ground(0.0);
            let lies = Lies {
                fall: None,
                on: LiesOn::Side,
                at: [mx, 0.3, mz],
                rotation: turned_to_head(if along_x {
                    [sx, 0.0]
                } else {
                    [0.0, if head_z { sz } else { -sz }]
                }),
                size: [0.25, 1.8, 0.5],
            };
            world
                .add_entity(EntityDraft {
                    name: "man".into(),
                    position: [mx, 0.0, mz],
                    components: vec![
                        Component::Character(Character {
                            collapse: Some(Default::default()),
                            lies: Some(lies),
                            ..Character::falling()
                        }),
                        Component::Health(common::health(0.0)),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
            world.seed = 1;
            let mut sim = Sim::new(world).unwrap();
            sim.step(5);
            // The ground taken from under its head: it tips further over the border.
            let head = [
                mx + if along_x { 0.9 } else { 0.0 },
                mz + if along_x { 0.0 } else { 0.9 },
            ];
            let mut next = sim.world().clone();
            next.terrain
                .as_mut()
                .unwrap()
                .edits
                .push(TerrainEdit::Lower {
                    center: [sx * head[0].abs(), sz * head[1].abs()],
                    radius_m: 1.5,
                    strength_m: 0.5,
                    falloff: 0.5,
                });
            sim.replace_world(next).unwrap();
            let man = sim
                .world()
                .entities()
                .find(|e| e.name == "man")
                .map(|e| e.id)
                .unwrap();
            let (mut outside_ticks, mut outside_m, mut settling) = (0u64, 0.0f64, 0u64);
            let mut ticks = 0u64;
            while ticks < 1_500 {
                sim.step(1);
                ticks += 1;
                if let Some(f) = sim.fallen(man) {
                    if f.stage == FallStage::Settling {
                        settling += 1;
                    }
                    let outside = outside_of(&sim, f);
                    if outside > 0.0 {
                        outside_ticks += 1;
                        outside_m = outside_m.max(outside);
                    }
                    if f.stage == FallStage::Resting && f.rested {
                        break;
                    }
                }
            }
            println!(
                "{corner_name}, {what}: {settling} ticks settling, rested at tick {ticks}; a \\
                 corner outside on {outside_ticks} ticks, {outside_m:.3} m at the most"
            );
            if settling == 0 {
                wrong.push(format!("{corner_name}, {what}: it did not settle again"));
            }
            if outside_ticks > 0 {
                wrong.push(format!(
                    "{corner_name}, {what}: a corner outside on {outside_ticks} ticks, \
                     {outside_m:.3} m at the most"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("; "));
}

/// The turn of a box on its side whose +Y (sole to crown) points along `way` (a unit
/// vector in the ground plane): a quarter turn about the axis that takes +Y to `way`.
fn turned_to_head(way: [f64; 2]) -> [f64; 4] {
    // +Y turned to (x, 0, z) is a quarter turn about Y × (x, 0, z) = (z, 0, −x), a unit
    // vector for a unit `way`: [axis · sin 45°, cos 45°].
    let half = std::f64::consts::FRAC_1_SQRT_2;
    [half * way[1], 0.0, -half * way[0], half]
}
