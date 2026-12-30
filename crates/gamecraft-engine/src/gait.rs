//! How each character moved, tick by tick, for the pictures of a host without a window
//! (`docs/design/animation.md`, *The gait follows the tick*). A character's gait has a clock:
//! where it is in its stride depends on every tick it walked. A window steps that clock each
//! frame; a host that only takes pictures has no frames, and a clock stepped by its pictures
//! would make the pose depend on which pictures were asked for. So the session notes what the
//! simulation had of each body after every tick, and a renderer runs the gait over those ticks
//! whenever a picture is taken: the same tick gives the same pose, whatever was drawn before.
//!
//! Plain numbers, as [`crate::PartsState`] and the shots are: never hashed, never written, and
//! nothing of the simulation reads them. A body that keeps moving as it did costs nothing more:
//! equal ticks are one [`GaitRun`]. The notes are bounded ([`GAIT_RUNS_MAX`] a character), and
//! taken only for a host that asked for them ([`crate::Session::keep_gaits`]).

use gamecraft_sim::{Reload, Sim};
use gamecraft_world::EntityId;
use std::collections::{BTreeMap, VecDeque};

/// Most runs of equal ticks kept for a character. Beyond it the oldest half goes at once, and
/// its gait starts at the first tick that is left: a matter of the tick alone, never of the
/// pictures. A body whose motion changes on every tick reaches it in half a minute.
pub const GAIT_RUNS_MAX: usize = 2048;

/// Most reloads kept for a character ([`GaitTrack::reloads`]).
pub const GAIT_RELOADS_MAX: usize = 4;

/// What the simulation had of a character's body at the end of a tick, of what its gait plays
/// by. In the renderer's precision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaitTick {
    /// Metres per second, world axes.
    pub velocity: [f32; 3],
    /// Where the body faces, degrees counter-clockwise from north.
    pub yaw_deg: f32,
    /// How upright it is: a share of the standing height.
    pub upright: f32,
    /// -1 (leaning left) to 1 (leaning right).
    pub lean: f32,
    /// On the ground or on a solid.
    pub grounded: bool,
    /// The input asks to run.
    pub run: bool,
    /// The input holds `aiming`.
    pub aiming: bool,
    /// It sits or stands in a seat: its feet do not move it.
    pub seated: bool,
    /// It floats in deep water: it moves without walking.
    pub swimming: bool,
    /// Its eye is under the surface.
    pub under_water: bool,
    /// It has a body in its hands.
    pub carrying: bool,
    /// It drags a body that is down by its shoulders ([`gamecraft_sim::drag`]).
    pub dragging: bool,
    /// It is down, alive or not.
    pub down: bool,
    /// It is down and dead: nothing of it plays on.
    pub dead: bool,
}

/// Ticks on end in which a body did the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaitRun {
    /// What it did.
    pub tick: GaitTick,
    /// For how many ticks, at least 1.
    pub ticks: u32,
}

/// A reload as the simulation had it last: what a picture blends out after it ended or was
/// broken off (`docs/design/held-weapon.md`, *A reload the body plays*).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaitReload {
    /// The last tick it was under way at the end of.
    pub tick: u64,
    /// How it was then.
    pub reload: Reload,
    /// The slot of the weapon, for a character with `weapons`.
    pub slot: Option<usize>,
}

/// How one character moved up to a tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GaitTrack {
    /// How many ticks went before the first run that is kept, since the notes began.
    pub dropped: u64,
    /// The runs, the oldest first; empty before the first tick.
    pub runs: VecDeque<GaitRun>,
    /// The body it carried last, where the simulation held it: what its hands let go of while
    /// a picture blends them out.
    pub carry: Option<gamecraft_sim::Carry>,
    /// The body that is down it dragged last, where the simulation kept its shoulders: what
    /// its hands let go of while a picture blends them out.
    pub drag: Option<gamecraft_sim::Dragging>,
    /// Its last reloads, the oldest first, at most [`GAIT_RELOADS_MAX`].
    pub reloads: VecDeque<GaitReload>,
}

impl GaitTrack {
    /// Adds a tick at the end.
    fn push(&mut self, tick: GaitTick) {
        if let Some(last) = self.runs.back_mut()
            && last.tick == tick
            && last.ticks < u32::MAX
        {
            last.ticks += 1;
            return;
        }
        if self.runs.len() >= GAIT_RUNS_MAX {
            for run in self.runs.drain(..GAIT_RUNS_MAX / 2) {
                self.dropped = self.dropped.saturating_add(u64::from(run.ticks));
            }
        }
        self.runs.push_back(GaitRun { tick, ticks: 1 });
    }

    /// Notes the reload under way at the end of a tick: the one of the tick before gone on, or
    /// a new one.
    fn note_reload(&mut self, now: GaitReload) {
        if let Some(last) = self.reloads.back_mut()
            && last.tick.checked_add(1) == Some(now.tick)
            && last.slot == now.slot
            && last.reload.done <= now.reload.done
        {
            *last = now;
            return;
        }
        if self.reloads.len() >= GAIT_RELOADS_MAX {
            self.reloads.pop_front();
        }
        self.reloads.push_back(now);
    }

    /// Takes the last `ticks` ticks off the end.
    fn take_back(&mut self, mut ticks: u64) {
        while ticks > 0
            && let Some(last) = self.runs.back_mut()
        {
            if u64::from(last.ticks) > ticks {
                last.ticks = last
                    .ticks
                    .saturating_sub(u32::try_from(ticks).unwrap_or(u32::MAX));
                return;
            }
            ticks -= u64::from(last.ticks);
            self.runs.pop_back();
        }
    }
}

/// The reload the character `id` has under way, as [`GaitTrack::reloads`] keeps it.
fn reload_at(sim: &Sim, id: EntityId) -> Option<GaitReload> {
    let reload = sim.reload_of(id)?;
    let weapons = sim.world().entity(id).and_then(|e| e.weapons());
    Some(GaitReload {
        tick: sim.tick(),
        reload,
        slot: weapons.map(|w| w.active),
    })
}

/// How every character of the running world moved up to its last tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Gaits {
    /// The tick of the last note.
    tick: u64,
    tracks: BTreeMap<EntityId, GaitTrack>,
}

impl Gaits {
    /// Notes the tick that just ended. A tick that does not follow the last one noted (a
    /// running world put in place of another) begins the notes again.
    pub(crate) fn note(&mut self, sim: &Sim) {
        let tick = sim.tick();
        if self.tick.checked_add(1) != Some(tick) {
            self.tracks.clear();
        }
        self.tick = tick;
        let world = sim.world();
        self.tracks.retain(|id, _| sim.body(*id).is_some());
        for (id, body) in sim.bodies() {
            let Some(e) = world.entity(id) else {
                continue;
            };
            let input = sim.input(id);
            let down = e.is_down();
            let carry = sim.carry(id);
            let drag = sim.drag(id);
            let track = self.tracks.entry(id).or_default();
            track.carry = carry.or(track.carry);
            track.drag = drag.or(track.drag);
            if let Some(now) = reload_at(sim, id) {
                track.note_reload(now);
            }
            track.push(GaitTick {
                velocity: body.velocity.map(|v| v as f32),
                yaw_deg: e.rotation_y_deg as f32,
                upright: body.posture.upright as f32,
                lean: body.posture.lean as f32,
                grounded: body.grounded,
                run: input.is_some_and(|i| i.run),
                aiming: input.is_some_and(|i| i.aiming),
                seated: body.seated.is_some(),
                swimming: sim.swimming(id).unwrap_or_default(),
                under_water: sim.diving(id).is_some_and(|d| d.under),
                carrying: carry.is_some(),
                dragging: drag.is_some(),
                down,
                dead: down && sim.downed(id).is_none_or(|d| d.is_dead()),
            });
        }
    }

    /// The running world went back to the tick of `sim` (`sim.undo`): what came after it is
    /// forgotten, and a reload that is under way again is as it is now.
    pub(crate) fn back_to(&mut self, sim: &Sim) {
        let tick = sim.tick();
        let ticks = self.tick.saturating_sub(tick);
        for (id, track) in &mut self.tracks {
            track.take_back(ticks);
            track.reloads.retain(|r| r.tick < tick);
            if let Some(now) = reload_at(sim, *id) {
                track.note_reload(now);
            }
        }
        self.tick = self.tick.min(tick);
    }

    /// The track of every character of `sim`: one it has no notes of (before the first tick)
    /// has an empty one.
    pub(crate) fn of(&self, sim: &Sim) -> BTreeMap<EntityId, GaitTrack> {
        let now = self.tick == sim.tick();
        sim.bodies()
            .map(|(id, _)| {
                let track = now.then(|| self.tracks.get(&id).cloned()).flatten();
                (id, track.unwrap_or_default())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(speed: f32) -> GaitTick {
        GaitTick {
            velocity: [0.0, 0.0, -speed],
            yaw_deg: 0.0,
            upright: 1.0,
            lean: 0.0,
            grounded: true,
            run: false,
            aiming: false,
            seated: false,
            swimming: false,
            under_water: false,
            carrying: false,
            dragging: false,
            down: false,
            dead: false,
        }
    }

    fn ticks(track: &GaitTrack) -> u64 {
        track.dropped + track.runs.iter().map(|r| u64::from(r.ticks)).sum::<u64>()
    }

    #[test]
    fn equal_ticks_are_one_run_and_go_back_one_by_one() {
        let mut track = GaitTrack::default();
        for _ in 0..500 {
            track.push(tick(1.4));
        }
        track.push(tick(0.0));
        assert_eq!(track.runs.len(), 2);
        assert_eq!(ticks(&track), 501);
        track.take_back(3);
        assert_eq!(track.runs.len(), 1);
        assert_eq!(ticks(&track), 498);
        track.take_back(10_000);
        assert!(track.runs.is_empty());
    }

    #[test]
    fn a_reload_that_goes_on_is_one_note_and_only_the_last_few_are_kept() {
        let at = |tick, done| GaitReload {
            tick,
            reload: Reload {
                done,
                total_s: 2.0,
                left_s: 2.0 * (1.0 - done),
                empty: false,
            },
            slot: Some(0),
        };
        let mut track = GaitTrack::default();
        for i in 0..50 {
            track.note_reload(at(i, i as f64 / 50.0));
        }
        assert_eq!(track.reloads.len(), 1);
        assert_eq!(track.reloads.back().map(|r| r.tick), Some(49));
        // Another right behind it, and others later.
        for tick in [50, 80, 90, 100, 110] {
            track.note_reload(at(tick, 0.0));
        }
        let kept: Vec<u64> = track.reloads.iter().map(|r| r.tick).collect();
        assert_eq!(kept, [80, 90, 100, 110]);
    }

    #[test]
    fn a_track_is_bounded_and_counts_what_it_let_go() {
        let mut track = GaitTrack::default();
        for i in 0..10_000 {
            track.push(tick(i as f32));
            assert!(track.runs.len() <= GAIT_RUNS_MAX);
            assert_eq!(ticks(&track), i + 1);
        }
        assert!(track.dropped > 0);
    }
}
