//! Lag compensation (`docs/design/networking.md`, *Lag compensation*, step 8).
//!
//! A player aims at what its screen shows, which is the past: the others are shown
//! `interp_ticks` behind the newest state, which is itself half a round trip old, and its input
//! acts on the server a buffer later still. So that a hit on the screen is a hit, the server
//! keeps where every character stood for the last [`HISTORY_TICKS`] ([`PoseHistory`]), and when
//! a round is fired by an input that says which tick its client showed (`view_tick`), it traces
//! the round's first flight against the characters *as the shooter saw them* ([`trace`]): at
//! the tick shown, then the ticks after it, as the round flew. A round that meets a character
//! there is carried into that character's present frame (`projectile.place`), so the
//! simulation's own hit test decides where it hits and what it does; one that meets nobody flies
//! on as an ordinary round of the server's tick.
//!
//! The rewind is capped (`max_rewind_ticks`): beyond it the shot is not rewound, so a player who
//! reached cover can be hit only by one who saw it in the open a short while ago (Bernier's
//! price). The trace is a first, coarse test against an upright capsule per character
//! ([`CAPSULE_RADIUS_M`], [`CAPSULE_HEIGHT_M`]) without drag, over the short stretch a rewind
//! covers; the hit zones are the simulation's.

use std::collections::{BTreeMap, VecDeque};

use gamecraft_world::EntityId;

use crate::replica::{Kind, Replica, mm_to_m};

/// How many ticks of poses the server keeps: a second at sixty ticks.
pub const HISTORY_TICKS: usize = 60;

/// The radius of the capsule a character is traced as, metres.
pub const CAPSULE_RADIUS_M: f64 = 0.4;

/// The height of that capsule from the character's feet, metres.
pub const CAPSULE_HEIGHT_M: f64 = 1.8;

/// How far before the point it met a character a carried round is put, metres: its next
/// substep enters the character's hit zones there.
pub const PLACE_BACK_M: f64 = 0.5;

/// The default cap of a rewind, ticks: 400 ms. At 100 ms each way a client's view is about
/// a one-way latency, an interpolation delay and an input buffer behind the tick its input acts
/// in, 18 to 22 ticks (`docs/design/networking.md`, *As built: step 8*).
pub const DEFAULT_MAX_REWIND_TICKS: u64 = 24;

/// One tick, seconds.
const TICK_S: f64 = 1.0 / gamecraft_sim::TICK_HZ as f64;

/// Where every character stood, by tick, for the last [`HISTORY_TICKS`].
#[derive(Clone, Debug, Default)]
pub struct PoseHistory {
    ticks: VecDeque<(u64, BTreeMap<EntityId, [f64; 3]>)>,
}

impl PoseHistory {
    /// An empty history.
    pub fn new() -> PoseHistory {
        PoseHistory::default()
    }

    /// Keeps where the characters of `replicas` stood at `tick`; a tick not after the newest
    /// is ignored.
    pub fn record(&mut self, tick: u64, replicas: &BTreeMap<EntityId, Replica>) {
        if self.ticks.back().is_some_and(|(newest, _)| *newest >= tick) {
            return;
        }
        let poses = replicas
            .iter()
            .filter(|(_, r)| r.kind == Kind::Character)
            .map(|(id, r)| (*id, r.position_mm.map(mm_to_m)))
            .collect();
        self.ticks.push_back((tick, poses));
        while self.ticks.len() > HISTORY_TICKS {
            self.ticks.pop_front();
        }
    }

    /// The characters at `tick`, `None` when it is not kept.
    pub fn at(&self, tick: u64) -> Option<&BTreeMap<EntityId, [f64; 3]>> {
        self.ticks
            .iter()
            .find(|(kept, _)| *kept == tick)
            .map(|(_, poses)| poses)
    }

    /// The oldest tick kept.
    pub fn oldest(&self) -> Option<u64> {
        self.ticks.front().map(|(tick, _)| *tick)
    }
}

/// What a rewound trace found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RewoundHit {
    /// The character the round met.
    pub target: EntityId,
    /// The tick whose pose it met.
    pub tick: u64,
    /// The point it met, world metres, in that past.
    pub past_point: [f64; 3],
    /// The same point of the character now.
    pub present_point: [f64; 3],
    /// The round's velocity there, metres per second.
    pub velocity: [f64; 3],
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The closest points of the segments `p1 q1` and `p2 q2` (Ericson, *Real-Time Collision
/// Detection*, 5.1.9): the parameters along each, from 0 to 1.
fn closest(p1: [f64; 3], q1: [f64; 3], p2: [f64; 3], q2: [f64; 3]) -> (f64, f64) {
    let d1 = sub(q1, p1);
    let d2 = sub(q2, p2);
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    const EPS: f64 = 1e-12;
    if a <= EPS && e <= EPS {
        return (0.0, 0.0);
    }
    if a <= EPS {
        return (0.0, (f / e).clamp(0.0, 1.0));
    }
    let c = dot(d1, r);
    if e <= EPS {
        return ((-c / a).clamp(0.0, 1.0), 0.0);
    }
    let b = dot(d1, d2);
    let denom = a * e - b * b;
    let mut s = if denom > EPS {
        ((b * f - c * e) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = (b * s + f) / e;
    if t < 0.0 {
        t = 0.0;
        s = (-c / a).clamp(0.0, 1.0);
    } else if t > 1.0 {
        t = 1.0;
        s = ((b - c) / a).clamp(0.0, 1.0);
    }
    (s, t)
}

/// Traces a round that is at `position` with `velocity` (metres, metres per second) against
/// the characters as they stood from `from_tick` on, one tick of flight per tick of history,
/// for `ticks` ticks, leaving out `shooter`; `present` is where they stand now. The first
/// character met, by time of flight and then by id, or `None`. Non-finite numbers meet nobody.
pub fn trace(
    history: &PoseHistory,
    present: &BTreeMap<EntityId, [f64; 3]>,
    shooter: EntityId,
    from_tick: u64,
    ticks: u64,
    position: [f64; 3],
    velocity: [f64; 3],
) -> Option<RewoundHit> {
    if !position
        .iter()
        .chain(velocity.iter())
        .all(|v| v.is_finite())
    {
        return None;
    }
    let gravity = [0.0, -gamecraft_sim::GRAVITY_MPS2, 0.0];
    let at = |t: f64| {
        add(
            add(position, scale(velocity, t)),
            scale(gravity, 0.5 * t * t),
        )
    };
    for j in 0..ticks.min(HISTORY_TICKS as u64) {
        let tick = from_tick.saturating_add(j);
        let Some(poses) = history.at(tick).or_else(|| (j == 0).then_some(present)) else {
            continue;
        };
        let (t0, t1) = (j as f64 * TICK_S, (j + 1) as f64 * TICK_S);
        let (a, b) = (at(t0), at(t1));
        let mut best: Option<(f64, EntityId, [f64; 3], [f64; 3])> = None;
        for (id, foot) in poses {
            if *id == shooter {
                continue;
            }
            let top = add(*foot, [0.0, CAPSULE_HEIGHT_M, 0.0]);
            let (s, u) = closest(a, b, *foot, top);
            let on_round = add(a, scale(sub(b, a), s));
            let on_axis = add(*foot, scale(sub(top, *foot), u));
            let gap = sub(on_round, on_axis);
            if dot(gap, gap) <= CAPSULE_RADIUS_M * CAPSULE_RADIUS_M
                && best.is_none_or(|(best_s, ..)| s < best_s)
            {
                best = Some((s, *id, on_round, *foot));
            }
        }
        if let Some((s, target, point, foot)) = best {
            let now = present.get(&target)?;
            let t = t0 + s * TICK_S;
            return Some(RewoundHit {
                target,
                tick,
                past_point: point,
                present_point: add(*now, sub(point, foot)),
                velocity: add(velocity, scale(gravity, t)),
            });
        }
    }
    None
}

/// Where a round that met a character in the past is put now, and with what velocity: a little
/// before the same point of the character in its present frame, flying as it flew there.
pub fn placement(hit: &RewoundHit) -> ([f64; 3], [f64; 3]) {
    let speed = dot(hit.velocity, hit.velocity).sqrt();
    let back = if speed > 1e-9 && speed.is_finite() {
        scale(hit.velocity, -PLACE_BACK_M / speed)
    } else {
        [0.0; 3]
    };
    (add(hit.present_point, back), hit.velocity)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::replica::{Replica, quantise_mm};

    fn character(x: f64, z: f64) -> Replica {
        let mut r = Replica::zero(Kind::Character);
        r.position_mm = [quantise_mm(x), 0, quantise_mm(z)];
        r
    }

    #[test]
    fn a_round_meets_the_character_where_it_stood_not_where_it_stands() {
        let (shooter, target) = (EntityId(1), EntityId(2));
        let mut history = PoseHistory::new();
        // The target walks along x at 3 m/s, 20 m north of the shooter.
        for tick in 0..30u64 {
            let x = tick as f64 * 0.05;
            history.record(
                tick,
                &BTreeMap::from([(shooter, character(0.0, 0.0)), (target, character(x, 20.0))]),
            );
        }
        let present = BTreeMap::from([(shooter, [0.0; 3]), (target, [1.45, 0.0, 20.0])]);
        // Aimed at where it stood at tick 5 (x = 0.25), chest high.
        let velocity = [0.25 * 40.0, 0.0, 20.0 * 40.0];
        let hit = trace(
            &history,
            &present,
            shooter,
            5,
            10,
            [0.0, 1.3, 0.0],
            velocity,
        )
        .unwrap();
        assert_eq!(hit.target, target);
        assert_eq!(hit.tick, 6);
        assert!((hit.present_point[0] - hit.past_point[0] - 1.45 + 0.30).abs() < 1e-9);
        let (at, v) = placement(&hit);
        assert!(at[2] < hit.present_point[2] && v[2] > 0.0);
        // Against the present only it misses: the target is a metre further on.
        assert!(
            trace(
                &PoseHistory::new(),
                &present,
                shooter,
                29,
                10,
                [0.0, 1.3, 0.0],
                velocity
            )
            .is_none()
        );
        // Nothing finite, nothing met.
        assert!(trace(&history, &present, shooter, 5, 10, [f64::NAN; 3], velocity).is_none());
    }
}
