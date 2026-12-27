//! A body whose head hangs over the edge of the world comes to rest like any other.
//!
//! The terrain ends at its last cell; beyond it there is no ground ([`HeightField::height_at`]
//! gives `None`, and the fall's own world lays no tile there). Until 2026-12-27 nothing held
//! a box of a fall whose middle went beyond the last cell: it fell to [`gamecraft_sim::FALL_FLOOR_M`],
//! a kilometre down, and settled for 857 ticks before the floor ended it; and nothing ended
//! a settling that never came to rest. These tests measure every case by count (the ticks
//! until it rests, where it ends) and hold the settling to a cap.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::Sim;
use gamecraft_sim::collapse::FallStage;
use gamecraft_world::{Terrain, TerrainSource, World};

use crate::common;

/// The side of the terrain of these scenes: its edge lies 32 m from the origin.
const SIZE_M: f64 = 64.0;

/// The edge of the terrain, metres from the origin.
const EDGE_M: f64 = 0.5 * SIZE_M;

/// Most ticks a scene is stepped before it is called endless.
const MOST_TICKS: u64 = 6_000;

/// Most ticks a body may take to come to rest from the shot: the cap the settling will have.
const SETTLING_TICKS_MAX: u64 = 600;

/// A case: its name, the slope of its ground (0: flat), the way the body faces (towards the
/// edge), and how far inside the edge its feet stand when it is shot (negative: beyond it).
#[derive(Clone, Debug)]
struct Case {
    name: String,
    slope_deg: f64,
    facing: [f64; 2],
    back: f64,
}

/// The cases: at each of the four edges and the corner on flat ground, with the head beyond
/// the edge (the feet 1.2 m inside it: the box is 1.74 m long), with the middle beyond it
/// (the feet 0.5 m inside) and with the feet just beyond it; and the same three distances on
/// a slope of 10 degrees down to the east edge. The body faces the edge and is shot from
/// behind, so it falls towards it.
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
    /// The ticks it spent settling.
    settling: u64,
    /// Where its entity ended.
    at: [f64; 3],
    /// Its stage at the end.
    stage: FallStage,
    /// The state hash at the end.
    hash: u64,
}

/// The death of the body of `case`: shot from behind in the first tick, then stepped until
/// it rests (and says so) or for [`MOST_TICKS`] ticks.
fn watch(case: &Case) -> Seen {
    let mut world = ground(case.slope_deg);
    let (man, gun) =
        common::a_man_shot_from_behind(&mut world, at_the_edge(case), yaw_facing(case.facing));
    world.seed = 1;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.fire(gun, Some(yaw_facing(case.facing)), Some(0.0))
        .unwrap();
    let mut settling = 0u64;
    let mut rested = None;
    let mut ticks = 0u64;
    while ticks < MOST_TICKS {
        sim.step(1);
        ticks += 1;
        let stage = sim.fallen(man).map_or(FallStage::Resting, |f| f.stage);
        if stage == FallStage::Settling {
            settling += 1;
        }
        if rested.is_none() && stage == FallStage::Resting {
            rested = Some(ticks);
        }
        if ticks > 3_000
            || sim
                .fallen(man)
                .is_some_and(|f| f.stage == FallStage::Resting && f.rested)
        {
            break;
        }
    }
    Seen {
        rested,
        settling,
        at: sim
            .world()
            .entity(man)
            .map_or([f64::NAN; 3], |e| e.position),
        stage: sim.fallen(man).map_or(FallStage::Resting, |f| f.stage),
        hash: sim.state_hash(),
    }
}

/// Every case measured, printed: the ticks until it rests, how deep it ends, and its stage.
fn measure() -> Vec<(Case, Seen)> {
    let mut out = Vec::new();
    for case in cases() {
        let seen = watch(&case);
        println!(
            "{}: rested at tick {:?} after {} ticks settling, at {:.2} m deep ({:.1}, {:.1}), {}",
            case.name,
            seen.rested,
            seen.settling,
            seen.at[1],
            seen.at[0],
            seen.at[2],
            match seen.stage {
                FallStage::Resting => "resting",
                FallStage::Settling => "still settling",
                FallStage::Falling => "still falling",
                FallStage::Floating => "floating",
            }
        );
        out.push((case, seen));
    }
    out
}

/// A body over the edge of the world rests within the cap, like a body on the ground: at
/// each of the four edges and the corner, on flat ground and on a slope down to the edge.
#[test]
fn a_body_over_the_edge_of_the_world_rests_within_the_cap() {
    let all = measure();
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
