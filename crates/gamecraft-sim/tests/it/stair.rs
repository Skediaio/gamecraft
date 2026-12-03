//! A stair under the slab of the floor it arrives on (`gamecraft_sim`'s step-up).
//!
//! A character was lifted onto a step only once its centre was over it. A slab whose face
//! stands one radius beyond the second tread's face then held it exactly at that tread's face
//! (the slab is a wall from the first tread and a step from the second), and the rounding of a
//! placement decided whether it climbed. Now a solid that holds a grounded character back lets
//! it step up onto the step its circle meets, when its whole capsule fits there; and it is not
//! lowered off that step while its circle still rests on it and the slab is in the way below.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, walk};
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::{STEP_HEIGHT_M, Sim};
use gamecraft_world::{Character, ShapeKind, World};

const TOL: f64 = 1e-9;

/// The stair's riser and going. Three risers are more than a character steps up at once and
/// two are not: the slab is a wall from the first tread and a step from the second.
const RISER: f64 = 0.15;
const GOING: f64 = 0.27;
const WIDTH: f64 = 1.4;
/// How far the treads reach back from the foot, and how far the slab reaches back from its face.
const TREADS_M: f64 = 3.0;
const SLAB_M: f64 = 20.0;
const SLAB_T: f64 = 0.10;
/// How long the walker walks: from a metre before the foot over the slab's face and on.
const TICKS: u32 = 240;

fn radius() -> f64 {
    Character::default().radius_m
}

/// A position as a world file has it: to the centimetre.
fn cm(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// A size as a world file has it: to the millimetre.
fn mm(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// A stair of three treads under the slab it arrives on, placed as a world file places a
/// house: every position rounded to the centimetre, every size to the millimetre. The walker
/// comes from the foot (the frame's origin, on the ground) and climbs along the frame's -z.
struct Stair {
    /// Where the foot is: world x and z.
    at: [f64; 2],
    /// The yaw of the frame, degrees.
    yaw: f64,
    /// How far the slab's face stands beyond the second tread's face, metres, up the stair:
    /// less than a radius, and the slab covers the end of the second tread.
    beyond: f64,
    /// A ceiling over the second and third treads, its underside this far above the second
    /// tread: `None` for the open stair.
    ceiling: Option<f64>,
}

impl Stair {
    /// The world x and z of the frame's point (`lx`, `lz`), as the file rounds them.
    fn point(&self, lx: f64, lz: f64) -> [f64; 2] {
        let (s, c) = deg_to_rad(self.yaw).psin_cos();
        [
            cm(self.at[0] + lx * c + lz * s),
            cm(self.at[1] - lx * s + lz * c),
        ]
    }

    /// Where a world position is along the stair: metres along the walker's way from the
    /// foot, so the treads' faces are at 0, 0.27 and 0.54, and the foot is at 0.
    fn along(&self, x: f64, z: f64) -> f64 {
        let (s, c) = deg_to_rad(self.yaw).psin_cos();
        let (dx, dz) = (x - self.at[0], z - self.at[1]);
        -(dx * s + dz * c)
    }

    /// The face of tread `k` (1, 2 or 3) along the way.
    fn face(k: u32) -> f64 {
        f64::from(k - 1) * GOING
    }

    /// The slab's face along the way.
    fn slab_face(&self) -> f64 {
        Self::face(2) + self.beyond
    }

    /// A solid box of the frame: `size` along the frame's x, y and z, standing on `base`
    /// with its centre at the frame's (`lx`, `lz`).
    fn box_(&self, world: &mut World, lx: f64, base: f64, lz: f64, size: [f64; 3]) {
        let [x, z] = self.point(lx, lz);
        add_shape(
            world,
            ShapeKind::Box,
            [mm(size[0]), mm(size[1]), mm(size[2])],
            [x, cm(base), z],
            self.yaw,
            true,
        );
    }

    /// The world of the stair on flat ground.
    fn world(&self) -> World {
        let mut world = flat_world(0.0);
        for k in [1, 2, 3] {
            // From its face back to the far end, solid under its top.
            let face = Self::face(k);
            let base = RISER * f64::from(k - 1);
            self.box_(
                &mut world,
                0.0,
                base,
                -(TREADS_M + face) / 2.0,
                [WIDTH, RISER, TREADS_M - face],
            );
        }
        let slab_face = self.slab_face();
        self.box_(
            &mut world,
            0.0,
            4.0 * RISER - SLAB_T,
            -slab_face - SLAB_M / 2.0,
            [WIDTH, SLAB_T, SLAB_M],
        );
        if let Some(above) = self.ceiling {
            // Over the second and third treads and a little past the second one's face.
            let to = Self::face(2) - 0.02;
            let base = 2.0 * RISER + above;
            self.box_(
                &mut world,
                0.0,
                base,
                -(TREADS_M + to) / 2.0,
                [WIDTH, 0.3, TREADS_M - to],
            );
        }
        world
    }
}

/// Walks a default character from a metre before the foot along the stair for [`TICKS`]:
/// after every tick, where it stands (metres along the way from the foot) and how high.
fn climb(stair: &Stair) -> Vec<[f64; 2]> {
    let mut world = stair.world();
    let [x, z] = stair.point(0.0, 1.0);
    let id = add_character(&mut world, [x, 0.0, z]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(stair.yaw)).unwrap();
    let mut trace = Vec::new();
    for _ in 0..TICKS {
        sim.step(1);
        let [x, y, z] = pos(&sim, id);
        trace.push([stair.along(x, z), y]);
    }
    trace
}

/// Where a walk ended, for a failure message: how far along and up, for how many ticks it
/// stood there, and where the stair's faces are.
fn ended(stair: &Stair, trace: &[[f64; 2]]) -> String {
    let last = trace[trace.len() - 1];
    let still = trace.iter().rev().take_while(|&&p| p == last).count();
    format!(
        "ended {:.3} m along, {:.3} m up, there for {still} ticks; the treads' faces are at 0, \
         {} and {} m, the slab's at {:.3} m",
        last[0],
        last[1],
        Stair::face(2),
        Stair::face(3),
        stair.slab_face()
    )
}

/// What holds for every walk up the stair: the walker never sinks below the ground, never
/// rises above the slab, and never steps back.
fn on_the_stair(trace: &[[f64; 2]], what: &str) -> Result<(), String> {
    let mut furthest = f64::NEG_INFINITY;
    for (tick, &[along, y]) in trace.iter().enumerate() {
        if y < -TOL || y > 4.0 * RISER + TOL {
            return Err(format!("{what}: tick {tick}: {y} m up"));
        }
        if along < furthest - 1e-7 {
            return Err(format!(
                "{what}: tick {tick}: {along} m along, after {furthest}"
            ));
        }
        furthest = furthest.max(along);
    }
    Ok(())
}

/// Whether the walker reached the slab: on it, well past its face, after a walk that kept to
/// the stair; `Err` says where it ended otherwise.
fn reached_the_slab(stair: &Stair, trace: &[[f64; 2]], what: &str) -> Result<(), String> {
    on_the_stair(trace, what)?;
    let [along, y] = trace[trace.len() - 1];
    if (y - 4.0 * RISER).abs() < TOL && along > stair.slab_face() + 0.5 {
        Ok(())
    } else {
        Err(format!("{what}: {}", ended(stair, trace)))
    }
}

#[test]
fn a_slab_one_radius_beyond_the_second_tread_is_climbed_at_every_placement() {
    // The same stair at twenty places a millimetre apart, along a street's bearing and along
    // the grid: the rounding of each placement moves the slab's face against the second
    // tread's by millimetres, and none of them may stop the walker.
    let mut stuck = Vec::new();
    for yaw in [0.0, 23.0] {
        for i in 0..10 {
            let d = f64::from(i) * 0.001;
            let stair = Stair {
                at: [37.0 + d, -52.0 + 2.0 * d],
                yaw,
                beyond: radius(),
                ceiling: None,
            };
            let what = format!("yaw {yaw}, {d} m along the street");
            if let Err(why) = reached_the_slab(&stair, &climb(&stair), &what) {
                stuck.push(why);
            }
        }
    }
    assert!(
        stuck.is_empty(),
        "the walker did not reach the slab at {} of 20 placements:\n  {}",
        stuck.len(),
        stuck.join("\n  ")
    );
}

#[test]
fn a_slab_nearer_than_a_radius_beyond_the_second_tread_is_climbed_too() {
    // The slab covers the end of the second tread: the walker is held short of that tread's
    // face, steps up onto it all the same, and is not lowered from it while its circle rests
    // on it and the slab is in the way below.
    for beyond in [radius() - 0.05, radius() - 0.12, radius() - 0.20] {
        let stair = Stair {
            at: [37.0, -52.0],
            yaw: 0.0,
            beyond,
            ceiling: None,
        };
        let what = format!("{beyond} m beyond the second tread");
        let trace = climb(&stair);
        if let Err(why) = reached_the_slab(&stair, &trace, &what) {
            panic!("{why}");
        }
        // It stood above the first tread while its centre was still short of the second one's
        // face: on the step it was lifted onto, at its edge.
        assert!(
            trace
                .iter()
                .any(|&[along, y]| along < Stair::face(2) - 0.01 && y > 1.5 * RISER),
            "{what}: never on the second tread before its face: {}",
            ended(&stair, &trace)
        );
    }
}

#[test]
fn a_step_up_needs_room_for_the_whole_capsule() {
    // A ceiling 1.7 m over the second tread: the capsule fits on the first tread, 1.8 m tall
    // under a ceiling 1.85 m up, and does not fit on the second. So the walker is not lifted
    // onto it: it stays on the first tread, held at the second one's face by the slab.
    let stair = Stair {
        at: [37.0, -52.0],
        yaw: 0.0,
        beyond: radius(),
        ceiling: Some(1.7),
    };
    let trace = climb(&stair);
    if let Err(why) = on_the_stair(&trace, "under the ceiling") {
        panic!("{why}");
    }
    let [along, y] = trace[trace.len() - 1];
    assert!(
        (y - RISER).abs() < TOL,
        "not on the first tread: {}",
        ended(&stair, &trace)
    );
    assert!(
        (along - Stair::face(2)).abs() < 0.02,
        "not held at the second tread's face: {}",
        ended(&stair, &trace)
    );
}

#[test]
fn a_wall_is_not_a_step() {
    // A wall too high to step onto, with a step before it: the walker stands on the step and
    // is held by the wall there, as before the step-up.
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 1.0],
        [0.0, 0.0, -3.0],
        0.0,
        true,
    );
    add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 0.3, 1.0],
        [0.0, 0.0, -2.0],
        0.0,
        true,
    );
    let id = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(240);
    let [_, y, z] = pos(&sim, id);
    assert!((y - 0.3).abs() < TOL, "{y}");
    assert!((z - (-2.5 + radius())).abs() < TOL, "{z}");
    assert!(sim.body(id).unwrap().grounded);
    const {
        assert!(STEP_HEIGHT_M < 3.0, "the wall is higher than a step");
    }
}
