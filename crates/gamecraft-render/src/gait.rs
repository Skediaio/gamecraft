//! The gait of a host that takes pictures without frames between them
//! (`docs/design/animation.md`, *The gait follows the tick*).
//!
//! What eases from frame to frame of a body (its locomotion's clocks and crossfades, the raise
//! of its weapon, its hands on what it carries, its turn in the water) has a history, and a
//! window's history is its frames. A picture taken by a command has none: until 2026-12-23 it
//! took the pictures before it for that, so the pose at a tick depended on which pictures had
//! been asked for. Such a host hands over what the simulation had of each body at every tick
//! ([`gamecraft_engine::GaitTrack`]) and the renderer runs those ticks whenever it poses the
//! body: the pose follows from the ticks alone.
//!
//! A run of equal ticks costs next to nothing: its steps grow with how long it has lasted, so
//! an hour of standing is a few hundred of them ([`chunk`]).

use crate::keyframes::Clip;
use crate::locomotion::{LocomotionClips, LocomotionState};
use crate::pose::Motion;
use crate::swim::{WaterPose, WaterState};
use gamecraft_engine::{GaitTick, GaitTrack};
use gamecraft_math::wrap_deg_signed;
use gamecraft_sim::{Carry, DT};
use std::collections::VecDeque;

/// Over how many ticks a turn rate is taken: the simulation turns a character in one tick, so
/// a rate over a single one is a spike. As the window's own poses take it.
pub const TURN_TICKS: usize = 5;
/// A run of equal ticks is stepped tick by tick at first, and then in steps of this share of
/// how long it has lasted (one in 64): a crossfade and a turn are exact, and a clip that has
/// looped for an hour is where its clock says.
const CHUNK_SHARE: u32 = 64;

/// What a body's ticks left of everything that eases, at the end of the last one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Eased {
    /// Its locomotion; a new one for a model without locomotion clips.
    pub locomotion: LocomotionState,
    /// How far a weapon in its hands is raised, 0 to 1; `None` before the first tick, when a
    /// picture shows it as its input has it.
    pub raised: Option<f32>,
    /// The body it carries or carried last, and how far its hands are on it.
    pub carrying: Option<(Carry, f32)>,
    /// The body that is down it drags or dragged last, and how far the drag pose is in
    /// ([`crate::drag`]).
    pub dragging: Option<(gamecraft_sim::Dragging, f32)>,
    /// How it lies in the water; `None` before the first tick.
    pub water: Option<WaterState>,
    /// How fast its facing turns, degrees per second, positive counter-clockwise.
    pub turn_rate_deg: f32,
    /// It was down at the last tick.
    pub down: bool,
}

/// How many ticks the next step of a run takes that has lasted `done` ticks and has `left`.
fn chunk(done: u32, left: u32) -> u32 {
    (done / CHUNK_SHARE).max(1).min(left)
}

/// The motion of a tick, of what a locomotion graph is fed ([`crate::locomotion`]).
fn motion_at(tick: &GaitTick, turn_rate_deg: f32) -> Motion {
    let (speed_mps, move_dir_deg) = Motion::direction_of(tick.velocity, tick.yaw_deg);
    Motion {
        upright: tick.upright,
        lean: tick.lean,
        speed_mps,
        move_dir_deg,
        turn_rate_deg,
        grounded: tick.grounded,
        run: tick.run,
        aiming: tick.aiming,
        ..Motion::default()
    }
}

/// Runs the ticks of `track` on a body whose model holds `clips`, with its locomotion on
/// `set` when it has one. The same track, set and clips give the same bits.
pub fn run(track: &GaitTrack, set: Option<&LocomotionClips>, clips: &[Clip]) -> Eased {
    let mut eased = Eased::default();
    let mut water = WaterState::default();
    let mut hands: Option<f32> = None;
    let mut pulled: Option<f32> = None;
    let mut facings: VecDeque<f32> = VecDeque::with_capacity(TURN_TICKS);
    for run in &track.runs {
        let tick = &run.tick;
        // Up from lying: the gait starts over in the stance it is in, as a frame of the
        // window's has it (`LocomotionState::restart`).
        if eased.down && !tick.down {
            eased.locomotion.restart();
        }
        eased.down = tick.down;
        let pose = WaterPose::of(tick.swimming, tick.under_water, tick.velocity[1], tick.down);
        // The hands are free for a body only on its feet and out of the water.
        let holds = tick.carrying && !(tick.seated || tick.down || pose != WaterPose::None);
        // The hands are on a body that is down only on its feet and out of the water.
        let pulls = tick.dragging && !(tick.seated || tick.down || pose != WaterPose::None);
        let mut done = 0;
        while done < run.ticks {
            let n = chunk(done, run.ticks - done);
            done += n;
            let dt = f64::from(n) * DT;
            for _ in 0..n.min(TURN_TICKS as u32) {
                if facings.len() >= TURN_TICKS {
                    facings.pop_front();
                }
                facings.push_back(tick.yaw_deg);
            }
            eased.turn_rate_deg = turn_rate(&facings);
            eased.raised = Some(eased.raised.map_or(f32::from(tick.aiming), |before| {
                crate::hold::raise(before, tick.aiming, dt)
            }));
            hands = Some(hands.map_or(f32::from(holds), |before| {
                crate::carry::fade(before, holds, dt)
            }));
            pulled = Some(pulled.map_or(f32::from(pulls), |before| {
                crate::carry::fade(before, pulls, dt)
            }));
            let played = water.step(pose, clips, dt);
            if tick.seated {
                continue;
            }
            let Some(set) = set else { continue };
            let motion = motion_at(tick, eased.turn_rate_deg);
            let motion = if tick.swimming && tick.down {
                crate::swim::carried(motion)
            } else {
                let with_clip = played.clip.is_some() || played.before.is_some();
                crate::swim::motion_in_water(motion, pose, with_clip)
            };
            // The dead do not play on.
            let dt = if tick.dead { 0.0 } else { dt };
            eased.locomotion.run(set, &motion, dt);
        }
    }
    if !track.runs.is_empty() {
        eased.water = Some(water);
    }
    eased.carrying = track.carry.zip(hands).filter(|(_, share)| *share > 0.0);
    eased.dragging = track.drag.zip(pulled).filter(|(_, share)| *share > 0.0);
    eased
}

/// The net turn over the facings kept, over the time between the first and the last.
fn turn_rate(facings: &VecDeque<f32>) -> f32 {
    let (Some(&first), Some(&last)) = (facings.front(), facings.back()) else {
        return 0.0;
    };
    if facings.len() < 2 || !(first.is_finite() && last.is_finite()) {
        return 0.0;
    }
    let over_s = DT * (facings.len() - 1) as f64;
    (wrap_deg_signed(f64::from(last) - f64::from(first)) / over_s) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_run_is_a_few_hundred_steps_and_a_short_one_goes_tick_by_tick() {
        let steps = |ticks: u32| {
            let (mut done, mut steps) = (0, 0);
            while done < ticks {
                done += chunk(done, ticks - done);
                steps += 1;
            }
            assert_eq!(done, ticks);
            steps
        };
        assert_eq!(steps(100), 100);
        // An hour.
        assert!(steps(216_000) < 700, "{}", steps(216_000));
        assert!(steps(u32::MAX) < 1500, "{}", steps(u32::MAX));
    }

    #[test]
    fn a_turn_rate_is_the_net_turn_the_short_way_round() {
        let rate = |f: &[f32]| turn_rate(&f.iter().copied().collect());
        assert_eq!(rate(&[]), 0.0);
        assert_eq!(rate(&[10.0]), 0.0);
        assert_eq!(rate(&[10.0, f32::NAN]), 0.0);
        // Two degrees a tick over the seam.
        let across = rate(&[176.0, 178.0, -180.0, -178.0, -176.0]);
        assert!((across - 120.0).abs() < 1e-3, "{across}");
    }
}
