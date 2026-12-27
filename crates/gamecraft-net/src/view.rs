//! What a client shows: the others a little in the past, interpolated
//! (`docs/design/networking.md`, *Prediction and reconciliation*, step 3).
//!
//! A [`Timeline`] keeps, for every entity a client holds, the states it received with the
//! server's tick each is of. A client shows the world at the *render tick*, `interp_ticks`
//! behind the newest tick it heard of (6: two packets at the default rate, the 100 ms Source
//! defaults to), so that one lost packet is bridged: the render tick then still lies between
//! two states, and the pose is interpolated between them. Before the first state the first is
//! shown; past the newest the newest is held, never extrapolated: a proxy is never somewhere
//! the server did not put it.
//!
//! Interpolation is in the quantised units, in `f64`: the position along the straight line
//! between the two states' millimetres, each angle along the shorter way round. At a tick a
//! state is of, the pose is that state, exactly.

use std::collections::{BTreeMap, VecDeque};

use gamecraft_world::{EntityId, World};

use crate::client::Client;
use crate::replica::{Replica, cms_to_mps, mm_to_m};

/// How far behind the newest state a client shows the others by default, ticks.
pub const INTERP_TICKS: u64 = 6;

/// The most states kept per entity: a second and a half at the default rate.
pub const SAMPLES_KEPT: usize = 32;

/// 65536ths of a turn in a turn.
const TURN: f64 = 65_536.0;

/// Where an entity is shown, in the world's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its base, metres.
    pub position: [f64; 3],
    /// Yaw, pitch and roll, degrees: the yaw from 0 to under 360, the others from -180 to
    /// under 180.
    pub rotation_deg: [f64; 3],
    /// Its velocity, metres a second.
    pub velocity: [f64; 3],
}

/// An angle in 65536ths of a turn, `f64`, to degrees in [0, 360).
fn turns_to_deg(turns: f64) -> f64 {
    (turns / TURN * 360.0).rem_euclid(360.0)
}

/// Degrees in [0, 360) to [-180, 180).
fn signed(deg: f64) -> f64 {
    if deg >= 180.0 { deg - 360.0 } else { deg }
}

impl Pose {
    /// A state as it is.
    pub fn of(replica: &Replica) -> Pose {
        Pose::between(replica, replica, 0.0)
    }

    /// The pose a share `f` (0 to 1) of the way from `a` to `b`.
    pub fn between(a: &Replica, b: &Replica, f: f64) -> Pose {
        let f = if f.is_finite() {
            f.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let lerp = |p: f64, q: f64| p + (q - p) * f;
        let mut position = [0.0; 3];
        let mut velocity = [0.0; 3];
        for axis in 0..3 {
            let (pa, pb) = (
                a.position_mm.get(axis).copied().unwrap_or(0),
                b.position_mm.get(axis).copied().unwrap_or(0),
            );
            let (va, vb) = (
                a.velocity_cms.get(axis).copied().unwrap_or(0),
                b.velocity_cms.get(axis).copied().unwrap_or(0),
            );
            if let (Some(p), Some(v)) = (position.get_mut(axis), velocity.get_mut(axis)) {
                *p = if f == 0.0 {
                    mm_to_m(pa)
                } else if f == 1.0 {
                    mm_to_m(pb)
                } else {
                    lerp(pa as f64, pb as f64) / 1000.0
                };
                *v = lerp(cms_to_mps(va), cms_to_mps(vb));
            }
        }
        let mut rotation_deg = [0.0; 3];
        for (axis, out) in rotation_deg.iter_mut().enumerate() {
            let ta = i32::from(a.rotation.get(axis).copied().unwrap_or(0));
            let tb = i32::from(b.rotation.get(axis).copied().unwrap_or(0));
            // The shorter way round: a difference of at most half a turn either way.
            let mut d = tb - ta;
            if d > 32_768 {
                d -= 65_536;
            } else if d < -32_768 {
                d += 65_536;
            }
            let deg = turns_to_deg(f64::from(ta) + f64::from(d) * f);
            *out = if axis == 0 { deg } else { signed(deg) };
        }
        Pose {
            position,
            rotation_deg,
            velocity,
        }
    }

    /// The pose a share `f` (0 to 1) of the way from `a` to `b`: the position on the straight
    /// line between them, each angle the shorter way round, the velocity on the line. A share
    /// that is not a number is the start. For poses a host built besides the states a client
    /// received, as the pose a body rests in, which a replica carries no flag for
    /// ([`crate::NetClient::fallen_at`]); between two states [`Pose::between`] is exact in
    /// their integers.
    pub fn lerp(a: &Pose, b: &Pose, f: f64) -> Pose {
        let f = if f.is_finite() {
            f.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut position = [0.0; 3];
        let mut velocity = [0.0; 3];
        for axis in 0..3 {
            if let (Some(p), Some(v), Some(pa), Some(pb), Some(va), Some(vb)) = (
                position.get_mut(axis),
                velocity.get_mut(axis),
                a.position.get(axis),
                b.position.get(axis),
                a.velocity.get(axis),
                b.velocity.get(axis),
            ) {
                *p = if f == 0.0 {
                    *pa
                } else if f == 1.0 {
                    *pb
                } else {
                    pa + (pb - pa) * f
                };
                *v = va + (vb - va) * f;
            }
        }
        let mut rotation_deg = [0.0; 3];
        for (axis, out) in rotation_deg.iter_mut().enumerate() {
            let Some((ta, tb)) = a.rotation_deg.get(axis).zip(b.rotation_deg.get(axis)) else {
                continue;
            };
            let (ta, tb) = (ta * TURN / 360.0, tb * TURN / 360.0);
            // The shorter way round: a difference of at most half a turn either way.
            let mut d = tb - ta;
            if d > TURN / 2.0 {
                d -= TURN;
            } else if d < -TURN / 2.0 {
                d += TURN;
            }
            let deg = turns_to_deg(ta + d * f);
            *out = if axis == 0 { deg } else { signed(deg) };
        }
        Pose {
            position,
            rotation_deg,
            velocity,
        }
    }

    /// The box this pose is, as the simulation writes a pose: a position in metres and the
    /// turn of its yaw, pitch and roll as a unit quaternion. For a fallen body, whose replica
    /// carries the frame of its box in the angles a rigid body's would be
    /// ([`crate::replica::FLAG_LYING`]).
    pub fn frame(&self) -> gamecraft_sim::physics::Pose {
        let [yaw, pitch, roll] = self.rotation_deg;
        gamecraft_sim::physics::Pose {
            position: self.position,
            rotation: gamecraft_math::Orientation {
                yaw_deg: yaw,
                pitch_deg: pitch,
                roll_deg: roll,
            }
            .quaternion()
            .to_array(),
        }
    }
}

/// The states a client received, by entity, each with the server's tick it is of.
#[derive(Clone, Debug, Default)]
pub struct Timeline {
    samples: BTreeMap<EntityId, VecDeque<(u64, Replica)>>,
    newest_tick: u64,
}

impl Timeline {
    /// A timeline with nothing in it.
    pub fn new() -> Timeline {
        Timeline::default()
    }

    /// Takes what the client holds after a packet: every newer state is kept, and an entity
    /// the client no longer holds is forgotten.
    pub fn record(&mut self, client: &Client) {
        self.samples.retain(|id, _| client.held(*id).is_some());
        for (id, held) in client.entities() {
            let track = self.samples.entry(id).or_default();
            if track.back().is_none_or(|(tick, _)| *tick < held.tick) {
                track.push_back((held.tick, held.replica));
                while track.len() > SAMPLES_KEPT {
                    track.pop_front();
                }
            }
            self.newest_tick = self.newest_tick.max(held.tick);
        }
    }

    /// The newest tick of a state received.
    pub fn newest_tick(&self) -> u64 {
        self.newest_tick
    }

    /// The tick shown: `interp_ticks` behind the newest state received.
    pub fn render_tick(&self, interp_ticks: u64) -> u64 {
        self.newest_tick.saturating_sub(interp_ticks)
    }

    /// The entities with states, in id order.
    pub fn entities(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.samples.keys().copied()
    }

    /// Whether a state of `id` of exactly `tick` was received (and is still kept).
    pub fn has_state(&self, id: EntityId, tick: u64) -> bool {
        self.samples
            .get(&id)
            .is_some_and(|track| track.iter().any(|(t, _)| *t == tick))
    }

    /// Where `id` is shown at `tick`: between the two states around it, or the nearest one
    /// at either end; `None` for an entity without states.
    pub fn pose(&self, id: EntityId, tick: u64) -> Option<Pose> {
        let track = self.samples.get(&id)?;
        let after = track.iter().position(|(t, _)| *t >= tick);
        match after {
            None => track.back().map(|(_, replica)| Pose::of(replica)),
            Some(0) => track.front().map(|(_, replica)| Pose::of(replica)),
            Some(index) => {
                let (t1, b) = track.get(index)?;
                let (t0, a) = track.get(index.saturating_sub(1))?;
                let span = t1.saturating_sub(*t0).max(1);
                let f = tick.saturating_sub(*t0) as f64 / span as f64;
                Some(Pose::between(a, b, f))
            }
        }
    }

    /// The states `tick` lies between, each with the server's tick it is of, of which
    /// [`Timeline::pose`] is made: for a host that reads more off them than a pose, as which
    /// flag they carry. `None` for an entity without states.
    pub fn around(&self, id: EntityId, tick: u64) -> Option<Around<'_>> {
        let track = self.samples.get(&id)?;
        let after = track.iter().position(|(t, _)| *t >= tick);
        match after {
            None => track
                .back()
                .map(|(tick, replica)| Around::Past(*tick, replica)),
            Some(0) => track
                .front()
                .map(|(tick, replica)| Around::Before(*tick, replica)),
            Some(index) => {
                let (t1, b) = track.get(index)?;
                let (t0, a) = track.get(index.saturating_sub(1))?;
                let span = t1.saturating_sub(*t0).max(1);
                let f = tick.saturating_sub(*t0) as f64 / span as f64;
                Some(Around::Between((*t0, a), (*t1, b), f))
            }
        }
    }

    /// `world` with every entity of the timeline that it has placed at its pose of `tick`:
    /// the client's world as it is shown. An entity the world does not hold is skipped.
    pub fn place(&self, world: &mut World, tick: u64) {
        for id in self.samples.keys() {
            let Some(pose) = self.pose(*id, tick) else {
                continue;
            };
            if let Some(entity) = world.entity_mut(*id) {
                entity.position = pose.position;
                entity.rotation_y_deg = pose.rotation_deg[0];
                entity.pitch_deg = pose.rotation_deg[1];
                entity.roll_deg = pose.rotation_deg[2];
            }
        }
    }
}

/// The states a tick lies between ([`Timeline::around`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Around<'a> {
    /// Before the first state received: that one.
    Before(u64, &'a Replica),
    /// Between two states, and where, 0 to 1.
    Between((u64, &'a Replica), (u64, &'a Replica), f64),
    /// Past the newest state received: that one.
    Past(u64, &'a Replica),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replica::Kind;

    fn at(x: f64, yaw: f64) -> Replica {
        Replica::from_parts(
            Kind::Character,
            [x, 1.0, -2.0],
            [yaw, 0.0, 0.0],
            [1.5, 0.0, 0.0],
            0,
        )
    }

    #[test]
    fn at_a_state_s_tick_the_pose_is_the_state() {
        let a = at(10.001, 90.0);
        let pose = Pose::of(&a);
        assert_eq!(pose.position, [10.001, 1.0, -2.0]);
        assert!((pose.rotation_deg[0] - 90.0).abs() < 0.006);
        assert_eq!(pose.velocity, [1.5, 0.0, 0.0]);
    }

    #[test]
    fn between_two_states_the_pose_is_on_the_line_and_turns_the_short_way() {
        let a = at(0.0, 350.0);
        let b = at(3.0, 10.0);
        let mid = Pose::between(&a, &b, 0.5);
        assert!((mid.position[0] - 1.5).abs() < 1e-9);
        // Across north, not the long way round through south.
        assert!(mid.rotation_deg[0] < 0.01 || mid.rotation_deg[0] > 359.99);
        let third = Pose::between(&a, &b, 1.0 / 3.0);
        assert!((third.position[0] - 1.0).abs() < 1e-9);
        assert!((signed(third.rotation_deg[0]) - (-3.333)).abs() < 0.01);
        assert_eq!(Pose::between(&a, &b, f64::NAN), Pose::of(&a));
    }
}
