//! What a behaviour knows and feels besides its state (`docs/design/ai.md`): its knowledge
//! of every enemy, which builds up while it sees them; its alertness; the stress of a near
//! miss; and how settled its aim is.
//!
//! Kept only for a behaviour that sets one of the skill numbers
//! ([`gamecraft_world::Behaviour::uses_ai_numbers`]). Every other behaviour decides exactly
//! as it always did and keeps none of this, and the state hash writes nothing of it: a world
//! that sets none of them keeps every hash. What is kept is simulation state, written to the
//! hash under [`HASH_MARK_AI`] only while any behaviour has it.
//!
//! - **Skill** scales the times: `time_factor = 1 + SKILL_TIME_GAIN * (1 - skill)`
//!   ([`time_factor`]) multiplies the reaction time and the spot time.
//! - **Knowledge** of an enemy, 0 to 1, rises while the behaviour sees it
//!   ([`crate::perception`]: within range and its field of view, on a clear line, or revealed
//!   by a shot) by `gain * DT / (spot_time_s * time_factor)` a tick, and falls by `DT / calm_s`
//!   a tick out of sight (at once when `calm_s` is 0). An entry at 0, or one of an entity that
//!   is gone or down, is dropped. The gain ([`spot_gain`]) is
//!
//!   ```text
//!   gain = clamp(range * visibility / 2 / distance, 0.25, 4) * moving * firing
//!   range      = the effective view range: the light, the mist and the rain (perception.rs)
//!   visibility = what the leaves leave of the line it is seen by
//!   moving     = MOVING_SPOT_GAIN while it moves faster than perception's MOVING_SPEED_MPS
//!   firing     = FIRING_SPOT_GAIN while its input holds fire
//!   ```
//!
//!   so an enemy in plain view at half the effective range, still and with its finger off
//!   the trigger, is known in `spot_time_s`; at a quarter of the range or closer four times
//!   as fast; at the edge of sight, where `distance = range * motion * visibility`, at
//!   `MOVING_SPOT_GAIN / (2 * motion)`. A spot time of 0 knows an enemy at first sight, as a
//!   behaviour without these numbers does. A behaviour **reacts** to an enemy it sees from
//!   [`REACT_KNOWLEDGE`] (it turns to it and waits its reaction time) and **engages** only
//!   once it is spotted ([`SPOTTED`]).
//! - **Alertness** is derived every tick ([`alertness_of`]): `combat` while it reacts to an
//!   enemy (alert or engaging) or a near miss has it stressed to [`STRESS_COMBAT_AT`]; `aware`
//!   while it searches, knows an enemy, is stressed or heard a shot; else `safe`; never
//!   below its behaviour's `alertness`.
//! - **Stress**, 0 to 1: a round of someone else that passed within [`NEAR_MISS_M`] of its
//!   chest ([`near_miss_distance`]: one near miss a round, wherever the ticks fall) adds
//!   `STRESS_PER_NEAR_MISS * (1 - courage) * (1 - distance / NEAR_MISS_M)`
//!   ([`stress_of_near_miss`]); it recovers at [`STRESS_RECOVERY_PER_S`] ([`recover`]). A
//!   near miss of an enemy also makes it know the shooter at least at [`REACT_KNOWLEDGE`],
//!   where it stands.
//! - **Aim settling** ([`aim_error_mrad`]): while it keeps reacting to the same enemy, its aim
//!   error falls linearly from `aim_error_mrad` to `aim_error_floor_mrad` over `aim_settle_s`;
//!   a lost enemy starts it over. Precision scales the error by
//!   `1 + PRECISION_ERROR_GAIN * (1 - precision)` and stress by `1 + STRESS_AIM_GAIN * stress`.
//! - **Cover**: in combat, with `cover_search_m` above 0 and a threat known, a behaviour
//!   fights from cover ([`crate::cover`], asked every [`COVER_EVAL_TICKS`] ticks at skill 1):
//!   it runs there (round the corners of the solid in the way), stays down [`HIDE_S`], steps
//!   to its peek point and fires there for as long as it takes to spot its enemy, to react and
//!   to fire ([`peek_s`]: at least [`PEEK_FIRE_S`]), and goes back down; from a stress of
//!   [`SUPPRESSED_AT`], with an empty launcher or a wound (below its
//!   `wounded_below`) it stays down.

use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::limits::AIM_ERROR_MAX_MRAD;
use gamecraft_world::{Alertness, Behaviour, Entity, EntityId, World};
use serde::Serialize;

use crate::behaviour::BrainState;
use crate::cover::CoverPoint;

/// Knowledge at and above which a behaviour reacts to an enemy it sees.
pub const REACT_KNOWLEDGE: f64 = 0.25;
/// Knowledge at which an enemy is spotted: the behaviour engages it.
pub const SPOTTED: f64 = 1.0;
/// How much longer every time is at skill 0 than at skill 1 (as a share).
pub const SKILL_TIME_GAIN: f64 = 1.0;
/// How much larger the aim error is at precision 0 than at precision 1 (as a share).
pub const PRECISION_ERROR_GAIN: f64 = 3.0;
/// How much larger the aim error is at stress 1 than at stress 0 (as a share).
pub const STRESS_AIM_GAIN: f64 = 2.0;
/// The bounds of the distance's share of the detection speed ([`spot_gain`]).
pub const DISTANCE_GAIN_RANGE: (f64, f64) = (0.25, 4.0);
/// How much faster a moving enemy is known.
pub const MOVING_SPOT_GAIN: f64 = 1.5;
/// How much faster an enemy holding `fire` is known.
pub const FIRING_SPOT_GAIN: f64 = 2.0;
/// A round passing within this distance of the chest is a near miss, metres.
pub const NEAR_MISS_M: f64 = 3.0;
/// The stress of a near miss through the chest, without courage.
pub const STRESS_PER_NEAR_MISS: f64 = 0.35;
/// The stress a behaviour loses per second.
pub const STRESS_RECOVERY_PER_S: f64 = 0.1;
/// From this stress a near miss counts as contact: the alertness is combat.
pub const STRESS_COMBAT_AT: f64 = 0.3;
/// Most enemies one behaviour knows about; the least known are forgotten first.
pub const MAX_KNOWN: usize = 32;
/// Ticks between two cover queries of one behaviour at skill 1 (more at a lower skill).
pub const COVER_EVAL_TICKS: u32 = 30;
/// The lines of sight and of the way the searches for cover of all behaviours together may
/// begin on in one tick ([`crate::cover::CoverWork::rays`]): a search begins while any of them
/// are left and is then done whole, so a tick casts at most this and one decision's more.
/// Counted, never timed: the same world gives the same state on every machine. Who finds none
/// left waits its turn ([`Ai::cover_waits_since`]). About seven searches: with half of it more
/// men fell in a fight against odds than without a budget (`docs/decisions.md`, 2026-12-24).
pub const COVER_RAYS_PER_TICK: u64 = 1200;
/// Seconds it stays down in cover before it peeks, at skill 1.
pub const HIDE_S: f64 = 2.0;
/// Seconds it fires from the peek once it has spotted its enemy, before it goes back down:
/// the aim and the burst of [`peek_s`] (2026-12-06).
pub const PEEK_FIRE_S: f64 = 2.0;
/// The pace a peek's step out is counted at for a character without a walking speed, metres
/// per second.
pub const PEEK_STEP_SPEED_MPS: f64 = 1.0;
/// The most a peek spends on sighting: the time to spot the enemy and the reaction time
/// together. Beyond it the enemy is one the light or the weather hides, and the soldier
/// ducks back as from one it cannot see (2026-12-06).
pub const PEEK_SIGHT_MAX_S: f64 = 6.0;
/// From this stress it stays down in cover and does not peek.
pub const SUPPRESSED_AT: f64 = 0.6;
/// Within this horizontal distance of a cover or peek point it is there, metres.
pub const COVER_ARRIVE_M: f64 = 0.35;
/// Within this horizontal distance of a corner on the way to cover it has passed it, metres.
pub const CORNER_ARRIVE_M: f64 = 0.5;
/// Seconds a behaviour behind its cover stays turned to an enemy it heard come round it
/// ([`Expected`]) after the last sound of him: a man who walks takes several steps in it.
pub const EXPECT_S: f64 = 4.0;
/// Within this horizontal distance of its cover it steps back to it sideways, facing the
/// threat (as it stepped out); farther it walks there, round the corners.
pub const COVER_SIDESTEP_M: f64 = 3.0;
/// Within this horizontal distance of its cover point it goes no further back, metres: the
/// step back ends on the point itself, and sight says whether that hides it.
pub const COVER_SETTLE_M: f64 = 0.05;
/// Seconds it may take to reach a cover before it gives the cover up.
pub const COVER_MOVE_MAX_S: f64 = 15.0;
/// How much better another cover must score before it changes cover.
pub const COVER_SWITCH_MARGIN: f64 = 0.5;

/// Marks what the behaviours know and feel in the state hash (only while any of them does).
pub const HASH_MARK_AI: u64 = 0x5A11_A151_111E_D0A1;
/// Marks that a behaviour was seen at rest in its cover in the state hash, only while one is
/// fighting from there or has left such a cover.
pub const HASH_MARK_SEEN_IN_COVER: u64 = 0x5EE2_1C0F_E2AC_0B21;

/// Marks that a behaviour waits its turn to search for cover in the state hash, only while one
/// does ([`Ai::cover_waits_since`]).
pub const HASH_MARK_WAITS_FOR_COVER: u64 = 0x3A17_5F02_C0FE_2B57;
/// Marks the enemy a behaviour heard come round its cover in the state hash.
pub const HASH_MARK_EXPECTS: u64 = 0x51D3_7E88_0B6C_94AF;
/// Marks the voices of their side the behaviours remember in the state hash, only while any
/// does ([`Brain::voice`](crate::behaviour::Brain::voice), [`VoiceHeard`]).
pub const HASH_MARK_VOICE: u64 = 0x0401_CE40_1CE4_01CE;

/// A number of 0 to 1 that is not finite, as 1: the best a pack can have meant (the document
/// refuses such a number; a world built in code may hold one).
fn best(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// A number of 0 to 1 that is not finite, as 0.
fn none(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The share every time of a behaviour of `skill` takes: 1 at skill 1, `1 + SKILL_TIME_GAIN`
/// at skill 0.
pub fn time_factor(skill: f64) -> f64 {
    1.0 + SKILL_TIME_GAIN * (1.0 - best(skill))
}

/// How fast a seen enemy is known, as a multiple of `1 / spot_time_s` a second: by its
/// distance (the effective view range times the visibility of the line it is seen by, over
/// twice the distance: 1 at half that range-and-visibility, 4 at a quarter and closer, 0.25
/// at the edge of what a number can say), times [`MOVING_SPOT_GAIN`] while it moves and
/// [`FIRING_SPOT_GAIN`] while it fires. 1 where a number is not finite.
pub fn spot_gain(
    range_m: f64,
    visibility: f64,
    distance_m: f64,
    moving: bool,
    firing: bool,
) -> f64 {
    let (lo, hi) = DISTANCE_GAIN_RANGE;
    let by_distance = if !(range_m.is_finite() && visibility.is_finite() && distance_m.is_finite())
    {
        1.0
    } else if distance_m <= 0.0 {
        hi
    } else {
        (range_m * visibility / 2.0 / distance_m).clamp(lo, hi)
    };
    by_distance
        * if moving { MOVING_SPOT_GAIN } else { 1.0 }
        * if firing { FIRING_SPOT_GAIN } else { 1.0 }
}

/// How long a peek lasts, seconds ([`crate::behaviour`], `docs/design/ai.md`, *The cycle*):
/// long enough to spot the enemy it goes out for and to react, by the engine's own numbers,
/// and then to fire. The step out to the peek point (`step_m`) at its walking speed
/// (`walk_mps`, else [`PEEK_STEP_SPEED_MPS`]); the time to know the enemy fully from what is
/// known of it (`knowledge`, 0 to 1) at `distance_m` in plain view within `range_m` (the
/// effective range: as the light, the mist and the rain leave it), that is
/// `(1 - knowledge) * spot_time_s * time_factor / gain` with the gain of a still enemy that
/// does not fire ([`spot_gain`]; 0 with a spot time of 0); the reaction time
/// (`reaction_s * time_factor`; 0 for one that has already waited it, `reacting` false); and
/// [`PEEK_FIRE_S`] of fire. The spotting and the reaction together are at most
/// [`PEEK_SIGHT_MAX_S`]: an enemy it cannot spot in that time (at the edge of what the light
/// leaves) it ducks back from, as from one it cannot see at all. An enemy beyond `range_m`
/// from the peek point is one it cannot see: nothing to spot and nothing to fire at, so the
/// peek is the step out and its reaction. A number that is not finite counts as 0; the result
/// is at least [`PEEK_FIRE_S`].
#[allow(clippy::too_many_arguments)]
pub fn peek_s(
    b: &Behaviour,
    knowledge: f64,
    range_m: f64,
    distance_m: f64,
    step_m: f64,
    walk_mps: f64,
    reacting: bool,
    time_factor: f64,
) -> f64 {
    let step = if step_m.is_finite() {
        let pace = if walk_mps.is_finite() && walk_mps > 0.0 {
            walk_mps
        } else {
            PEEK_STEP_SPEED_MPS
        };
        step_m.max(0.0) / pace
    } else {
        0.0
    };
    let gain = spot_gain(range_m, 1.0, distance_m, false, false);
    let spot = if b.spot_time_s.is_finite()
        && b.spot_time_s > 0.0
        && gain > 0.0
        && time_factor.is_finite()
    {
        (SPOTTED - best(knowledge)).max(0.0) * b.spot_time_s * time_factor / gain
    } else {
        0.0
    };
    let reaction =
        if reacting && b.reaction_s.is_finite() && b.reaction_s > 0.0 && time_factor.is_finite() {
            b.reaction_s * time_factor
        } else {
            0.0
        };
    let sight = (spot + reaction).min(PEEK_SIGHT_MAX_S);
    let in_range = distance_m.is_finite() && range_m.is_finite() && distance_m <= range_m;
    let total = if in_range {
        step + sight + PEEK_FIRE_S
    } else {
        step + reaction
    };
    if total.is_finite() {
        total.max(PEEK_FIRE_S)
    } else {
        PEEK_FIRE_S
    }
}

/// The aim error, milliradians, of `b` that has kept `settled_s` seconds on its target under
/// `stress`: `aim_error_mrad` falling linearly to `aim_error_floor_mrad` (at most the start)
/// over `aim_settle_s`, times the precision and the stress (see the module docs); at most the
/// largest aim error a behaviour may have.
pub fn aim_error_mrad(b: &Behaviour, settled_s: f64, stress: f64) -> f64 {
    let start = b.aim_error_mrad;
    let floor = if b.aim_error_floor_mrad.is_finite() {
        b.aim_error_floor_mrad.min(start)
    } else {
        start
    };
    let settled = if b.aim_settle_s.is_finite() && b.aim_settle_s > 0.0 && settled_s.is_finite() {
        let share = (settled_s / b.aim_settle_s).clamp(0.0, 1.0);
        start - (start - floor) * share
    } else {
        start
    };
    let e = settled
        * (1.0 + PRECISION_ERROR_GAIN * (1.0 - best(b.precision)))
        * (1.0 + STRESS_AIM_GAIN * none(stress));
    if e.is_finite() {
        e.clamp(0.0, AIM_ERROR_MAX_MRAD)
    } else {
        start
    }
}

/// Whether a candidate protects from at least one threat.
fn protects(c: &CoverPoint) -> bool {
    c.protection > 0.0
}

/// Whether a candidate conceals enough to be taken without any cover
/// ([`crate::cover::MIN_CONCEALMENT`]), for a behaviour that gives the leaves `weight`: one
/// that gives them nothing never hides in vegetation.
fn conceals(c: &CoverPoint, weight: f64) -> bool {
    weight > 0.0 && c.concealment >= crate::cover::MIN_CONCEALMENT
}

/// The cover a behaviour takes on from a fresh query ([`crate::cover::evaluate`]): the best
/// reachable candidate with some protection, and only without one the best that conceals
/// ([`conceals`]: leaves where no wall is); `None` without either. With a cover already, it
/// keeps it: the best candidate may be the point it stands on (it scores best of all there),
/// and another one only has it move when it scores [`COVER_SWITCH_MARGIN`] more, or when the
/// one it has lost what it gave (protection, or concealment: a threat it came to know sees
/// it). Cover comes before concealment: a behaviour in a bush moves to a wall that protects
/// from any threat, and one behind a wall does not leave it for a bush. A cover that is no
/// longer among the candidates (the list is capped) keeps the protection, the concealment and
/// the score it was chosen with.
pub(crate) fn keep_or_switch(
    current: Option<InCover>,
    found: &[CoverPoint],
    concealment_weight: f64,
) -> Option<InCover> {
    let reachable = |c: &&CoverPoint| c.reachable == Some(true);
    let best = found
        .iter()
        .filter(reachable)
        .find(|c| protects(c))
        .or_else(|| {
            found
                .iter()
                .filter(reachable)
                .find(|c| conceals(c, concealment_weight))
        })
        .copied()?;
    let moving_to = InCover::on_the_way;
    let Some(current) = current else {
        return Some(moving_to(best));
    };
    let near = |a: [f64; 3], b: [f64; 3]| {
        let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
        (dx * dx + dz * dz).sqrt() <= COVER_ARRIVE_M
    };
    if near(best.point, current.at.point) {
        return Some(current);
    }
    let (protection, concealment, score) = found
        .iter()
        .find(|c| near(c.point, current.at.point))
        .map_or(
            (
                current.at.protection,
                current.at.concealment,
                current.at.score,
            ),
            |f| (f.protection, f.concealment, f.score),
        );
    let gives = protection > 0.0
        || (concealment_weight > 0.0 && concealment >= crate::cover::MIN_CONCEALMENT);
    let best_hard = best.protection > 0.0;
    let current_hard = protection > 0.0;
    if !gives || (best_hard && !current_hard) {
        Some(moving_to(best))
    } else if current_hard && !best_hard {
        Some(current)
    } else if best.score > score + COVER_SWITCH_MARGIN {
        Some(moving_to(best))
    } else {
        Some(current)
    }
}

/// The alertness of a behaviour (see the module docs): `combat` while its state is alert or
/// engage, or its `stress` is at [`STRESS_COMBAT_AT`]; else `aware` while it searches, knows
/// an enemy (`known` above 0), is stressed or `heard` a shot; else `safe`. Never below
/// `floor`.
pub fn alertness_of(
    known: f64,
    stress: f64,
    heard: bool,
    state: BrainState,
    floor: Alertness,
) -> Alertness {
    let stress = none(stress);
    let contact = matches!(state, BrainState::Alert { .. } | BrainState::Engage { .. })
        || stress >= STRESS_COMBAT_AT;
    let noticed =
        known > 0.0 || stress > 0.0 || heard || matches!(state, BrainState::Search { .. });
    let level = if contact {
        Alertness::Combat
    } else if noticed {
        Alertness::Aware
    } else {
        Alertness::Safe
    };
    raised(level, floor)
}

/// The larger of two alertnesses (safe, aware, combat).
pub fn raised(a: Alertness, b: Alertness) -> Alertness {
    if rank(b) > rank(a) { b } else { a }
}

/// The order of alertness: safe 0, aware 1, combat 2.
pub fn rank(a: Alertness) -> u8 {
    match a {
        Alertness::Safe => 0,
        Alertness::Aware => 1,
        Alertness::Combat => 2,
    }
}

/// Where `p` lies along the segment from `a` to `b`, 0 at `a` and 1 at `b`, and its distance
/// from the closest point of the segment, metres.
pub fn along_and_distance(a: [f64; 3], b: [f64; 3], p: [f64; 3]) -> (f64, f64) {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2.is_finite() && len2 > 0.0 {
        (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2
    } else {
        0.0
    };
    let t = if t.is_finite() { t } else { 0.0 };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
    let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    (
        t,
        if distance.is_finite() {
            distance
        } else {
            f64::INFINITY
        },
    )
}

/// The distance from `p` to the segment from `a` to `b`, metres (to the closest point of
/// it, an end included).
pub fn segment_distance(a: [f64; 3], b: [f64; 3], p: [f64; 3]) -> f64 {
    let (t, distance) = along_and_distance(a, b, p);
    if t <= 0.0 || t >= 1.0 {
        let to = |e: [f64; 3]| [p[0] - e[0], p[1] - e[1], p[2] - e[2]];
        let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        norm(to(a)).min(norm(to(b)))
    } else {
        distance
    }
}

/// How far the stretch of a round's flight from `a` to `b` (one tick) passed the chest `at`
/// when that is a near miss: the distance at the closest point of the stretch, metres, only
/// where the round passed that point inside the stretch, and when it is within
/// [`NEAR_MISS_M`]. A stretch the round only approaches in leaves it to the next, one it only
/// leaves has had it: so one round is one near miss, however the ticks fall. A round that
/// hits is not a near miss (damage is its own), nor is a shot fired beside someone.
pub fn near_miss_distance(a: [f64; 3], b: [f64; 3], at: [f64; 3]) -> Option<f64> {
    let (t, distance) = along_and_distance(a, b, at);
    (t > 0.0 && t < 1.0 && distance <= NEAR_MISS_M).then_some(distance)
}

/// The stress a near miss at `distance_m` adds to a behaviour of `courage` (see the module
/// docs).
pub fn stress_of_near_miss(distance_m: f64, courage: f64) -> f64 {
    let closeness = if distance_m.is_finite() {
        (1.0 - distance_m / NEAR_MISS_M).clamp(0.0, 1.0)
    } else {
        0.0
    };
    STRESS_PER_NEAR_MISS * (1.0 - best(courage)) * closeness
}

/// The stress after a tick that started at `stress` and had the near misses `added` (each
/// the stress one adds): what it recovered over the tick is gone first; 0 to 1.
pub fn recover(stress: f64, added: impl IntoIterator<Item = f64>) -> f64 {
    let start = if stress.is_finite() { stress } else { 0.0 };
    let mut next = start - STRESS_RECOVERY_PER_S * crate::DT;
    for add in added {
        if add.is_finite() {
            next += add;
        }
    }
    if next.is_finite() {
        next.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Keeps at most [`MAX_KNOWN`] entries, forgetting the least known (the highest id on a tie).
pub(crate) fn cap_known(known: &mut BTreeMap<EntityId, Knowledge>) {
    while known.len() > MAX_KNOWN {
        let weakest = known
            .iter()
            .min_by(|(ia, a), (ib, b)| a.knowledge.total_cmp(&b.knowledge).then(ib.cmp(ia)))
            .map(|(id, _)| *id);
        match weakest {
            Some(id) => {
                known.remove(&id);
            }
            None => break,
        }
    }
}

/// What a behaviour knows of one enemy.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Knowledge {
    /// How well it knows it, 0 to 1: reacted to from [`REACT_KNOWLEDGE`], spotted at
    /// [`SPOTTED`].
    pub knowledge: f64,
    /// Where it last knew it to be (its chest), world metres.
    pub last_known: [f64; 3],
    /// Whether it sees it now.
    pub seen: bool,
    /// The member of its team that told it, the last time a telling raised this ([`crate::teams`]):
    /// `None` while it knows it by itself. Hashed under the team's mark only.
    pub from: Option<EntityId>,
    /// The tick it first knew this enemy, kept for as long as the entry lasts: what a team's
    /// sharing delay counts from. Hashed under the team's mark only.
    pub since: u64,
}

impl Knowledge {
    /// What a behaviour that starts to know an enemy at `tick` keeps of it.
    pub(crate) fn first(knowledge: f64, last_known: [f64; 3], tick: u64) -> Knowledge {
        Knowledge {
            knowledge,
            last_known,
            seen: false,
            from: None,
            since: tick,
        }
    }

    /// What a member of a team first keeps of an enemy it is told of at `tick`, by `from`
    /// ([`crate::teams`]).
    pub(crate) fn told(
        knowledge: f64,
        last_known: [f64; 3],
        tick: u64,
        from: EntityId,
    ) -> Knowledge {
        let mut k = Self::first(knowledge, last_known, tick);
        k.from = Some(from);
        k
    }
}

/// What a behaviour does at the cover it chose.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum CoverPhase {
    /// Runs to the cover, giving it up after `left_s` more seconds.
    Move {
        /// Seconds left.
        left_s: f64,
    },
    /// Stays down at the cover for `left_s` more seconds.
    Hide {
        /// Seconds left.
        left_s: f64,
    },
    /// Stands at its peek point and fires for `left_s` more seconds: as long as [`peek_s`]
    /// made the peek when it began, and at least [`PEEK_FIRE_S`] from the tick it first
    /// engages its enemy there.
    Peek {
        /// Seconds left.
        left_s: f64,
    },
}

impl CoverPhase {
    /// The seconds left in the phase.
    pub fn left_s(&self) -> f64 {
        match self {
            CoverPhase::Move { left_s }
            | CoverPhase::Hide { left_s }
            | CoverPhase::Peek { left_s } => *left_s,
        }
    }

    /// The same phase with `left_s` seconds left.
    pub(crate) fn with_left(&self, left_s: f64) -> Self {
        match self {
            CoverPhase::Move { .. } => CoverPhase::Move { left_s },
            CoverPhase::Hide { .. } => CoverPhase::Hide { left_s },
            CoverPhase::Peek { .. } => CoverPhase::Peek { left_s },
        }
    }
}

/// How far above the chest of a standing character `e` its eyes are: what a behaviour adds
/// to where it last knew an enemy (its chest) to judge its cover from where the enemy sees
/// ([`Ai::threats`]). The enemy seen crouched, its eyes are lower than this; judged as
/// standing, since a behaviour does not remember a posture. 0 for anything but a character.
pub fn eye_rise(e: &Entity) -> f64 {
    let Some(c) = e.character() else {
        return 0.0;
    };
    let standing = crate::Posture::default();
    standing.eye_height(c) - standing.chest([0.0; 3], 0.0, c)[1]
}

/// [`eye_rise`] in a running world: of a character seated in a seat that says where its eyes
/// are (a `cushion` or an `eye`, [`crate::seats::eye_of`]; since 2026-12-09), how far above
/// that standing chest its seated eyes are over its seat's base (where it last knew the
/// character is a standing body's chest over that base: seated, its posture is a standing
/// body's), so the threat sees from its seated eyes; of everybody else as standing, as ever.
pub fn eye_rise_in(world: &World, bodies: &BTreeMap<EntityId, crate::Body>, id: EntityId) -> f64 {
    let Some(e) = world.entity(id) else {
        return 0.0;
    };
    let standing = eye_rise(e);
    if crate::seats::seat_eye_of(world, bodies, id).is_none() {
        return standing;
    }
    let chest = e.character().map_or(0.0, |c| {
        crate::Posture::default().chest([0.0; 3], 0.0, c)[1]
    });
    crate::seats::eye_of(world, bodies, id).map_or(standing, |eye| eye[1] - e.position[1] - chest)
}

/// The cover a behaviour chose ([`crate::cover`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct InCover {
    /// The chosen candidate, as scored when chosen.
    pub at: CoverPoint,
    /// How many corners of the way there it has passed.
    pub via_passed: u8,
    /// What it does there.
    #[serde(flatten)]
    pub phase: CoverPhase,
    /// A threat it knows saw it at rest there and no better cover was in reach: it fights from
    /// where it is while it sees an enemy. False again once nobody sees it there, and with the
    /// next pause after a peek.
    pub open: bool,
}

/// An enemy a behaviour behind its cover heard come round it: near, and outside what it sees
/// while it faces the threat it hides from. It turns there and waits for him.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Expected {
    /// Where it last heard him, world metres.
    pub point: [f64; 3],
    /// Seconds until it turns back, counted anew at each sound ([`EXPECT_S`]).
    pub left_s: f64,
}

/// A voice of its side a behaviour heard, as it keeps the last one until it hears another
/// (`docs/design/sound.md`, *A voice*): what `ai.inspect` says of it, and what a behaviour
/// that goes to help will act on. Kept whether or not the behaviour has the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct VoiceHeard {
    /// The character whose voice it was.
    pub who: EntityId,
    /// Where the voice started, world metres.
    pub point: [f64; 3],
    /// The tick it reached the ear.
    pub tick: u64,
}

/// Why a behaviour in cover moves or stays, as `ai.inspect` says it ([`crate::Sim::cover_now`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverWhy {
    /// On its way to the cover it chose.
    ToCover,
    /// Going back to its cover point after a peek, or the last step of the way there.
    StepBack,
    /// Down behind its cover until its pause is over.
    Pause,
    /// Down: rounds keep passing close ([`SUPPRESSED_AT`]).
    Suppressed,
    /// Down: its launcher has no round to fire, a reload under way included.
    NoRounds,
    /// Down: it has little health left (below its `wounded_below`).
    Wounded,
    /// Down, turned to the enemy it heard come round its cover ([`Expected`]).
    Expects,
    /// Down: there is no place to step out to from this cover.
    NoPeek,
    /// Hidden in vegetation, where it waits.
    InLeaves,
    /// Seen at its cover with no better one in reach: it fights from where it is.
    NothingHidesIt,
    /// Stepping out to its peek point.
    StepOut,
    /// At its peek point, looking and firing.
    AtPeek,
}

impl CoverWhy {
    /// The name as `ai.inspect` writes it.
    pub fn name(self) -> &'static str {
        match self {
            CoverWhy::ToCover => "to_cover",
            CoverWhy::StepBack => "step_back",
            CoverWhy::Pause => "pause",
            CoverWhy::Suppressed => "suppressed",
            CoverWhy::Expects => "expects",
            CoverWhy::NoRounds => "no_rounds",
            CoverWhy::Wounded => "wounded",
            CoverWhy::NoPeek => "no_peek",
            CoverWhy::InLeaves => "in_leaves",
            CoverWhy::NothingHidesIt => "nothing_hides_it",
            CoverWhy::StepOut => "step_out",
            CoverWhy::AtPeek => "at_peek",
        }
    }
}

/// What holds of a behaviour in cover now ([`crate::Sim::cover_now`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CoverNow {
    /// The threats it knows that see its eyes or its chest where it is now, each from where it
    /// was last known to be, best known first.
    pub seen_by: Vec<EntityId>,
    /// Why it moves or stays.
    pub why: CoverWhy,
}

impl InCover {
    /// A cover just chosen: on the way to `at`, with [`COVER_MOVE_MAX_S`] to get there.
    pub(crate) fn on_the_way(at: CoverPoint) -> InCover {
        InCover {
            at,
            via_passed: 0,
            phase: CoverPhase::Move {
                left_s: COVER_MOVE_MAX_S,
            },
            open: false,
        }
    }

    /// Whether it hides in vegetation and has no cover: what it has is concealment
    /// ([`crate::cover::MIN_CONCEALMENT`] at least, protection from no threat), so a shot
    /// would show it.
    pub fn concealed(&self) -> bool {
        self.at.protection <= 0.0 && self.at.concealment >= crate::cover::MIN_CONCEALMENT
    }
}

/// What a behaviour knows and feels (the module docs). Kept only for a behaviour that sets
/// one of the skill numbers; never in the document.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Ai {
    /// How alert it is, derived every tick.
    pub alertness: Alertness,
    /// Stress from near misses, 0 to 1.
    pub stress: f64,
    /// The enemy its aim is settling on, while it keeps reacting to it.
    pub aim_target: Option<EntityId>,
    /// Seconds it has kept that enemy.
    pub aim_settled_s: f64,
    /// What it knows of every enemy it has noticed, by id.
    pub knowledge: BTreeMap<EntityId, Knowledge>,
    /// The cover it chose, while it fights from cover.
    pub cover: Option<InCover>,
    /// Ticks until it asks for cover again.
    pub cover_eval_in: u32,
    /// How many covers in a row it left because it was seen at rest there
    /// (at most its `cover_tries`).
    pub cover_tries: u8,
    /// The tick since which it waits for its turn to search for cover: the lines of
    /// [`COVER_RAYS_PER_TICK`] were spent when it asked. Those who wait go before those who ask
    /// anew, the longest waiting first and the lowest id among equals, so nobody waits for
    /// ever. `None` for whoever does not wait.
    pub cover_waits_since: Option<u64>,
    /// The enemy it heard come round the cover it is behind; `None` while it heard nobody.
    pub expects: Option<Expected>,
    /// What a patrol remembers ([`crate::patrol`]): the shot it heard, its pause and the
    /// corners it paused at. Hashed under its own mark, only while any patrol has some.
    pub patrol: crate::patrol::Patrol,
}

impl Ai {
    /// How well it knows `id`, 0 to 1.
    pub fn knows(&self, id: EntityId) -> f64 {
        self.knowledge.get(&id).map_or(0.0, |k| k.knowledge)
    }

    /// The enemy it keeps reacting to without seeing it (the lowest id on a tie): one it knows
    /// at least as one to react to, out of sight this tick.
    pub fn unseen_react(&self) -> Option<EntityId> {
        self.knowledge
            .iter()
            .filter(|(_, k)| !k.seen && k.knowledge >= REACT_KNOWLEDGE)
            .map(|(id, _)| *id)
            .min()
    }

    /// Whether it still knows an enemy it does not see (however little: what it knows fades
    /// over `calm_s`).
    pub fn knows_unseen(&self) -> bool {
        self.knowledge
            .values()
            .any(|k| !k.seen && k.knowledge > 0.0)
    }

    /// The best it knows any enemy, 0 to 1.
    pub fn best_known(&self) -> f64 {
        self.knowledge
            .values()
            .map(|k| k.knowledge)
            .fold(0.0, f64::max)
    }

    /// The enemies it knows at all (however little: a cover is kept while it remembers an
    /// enemy, and what it knows fades over `calm_s`), best known first (the lowest id on a
    /// tie), at most [`crate::cover::MAX_COVER_THREATS`], as the threats a cover is weighed
    /// against ([`crate::cover::Threat`]): where it last knew each to be (its chest),
    /// `rise` higher: how far above that place the enemy's eyes are, where it sees from
    /// ([`eye_rise`]).
    pub fn threats(&self, rise: impl Fn(EntityId) -> f64) -> Vec<crate::cover::Threat> {
        let mut known: Vec<(EntityId, f64, [f64; 3])> = self
            .knowledge
            .iter()
            .filter(|(_, k)| k.knowledge > 0.0)
            .map(|(id, k)| (*id, k.knowledge, k.last_known))
            .collect();
        known.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        known
            .into_iter()
            .take(crate::cover::MAX_COVER_THREATS)
            .map(|(id, _, [x, y, z])| crate::cover::Threat {
                point: [x, y + rise(id), z],
                entity: Some(id),
            })
            .collect()
    }

    /// Writes everything of this into the state hash.
    pub(crate) fn write_hash(&self, hasher: &mut StateHasher) {
        hasher.write_str(self.alertness.name());
        hasher.write_f64(self.stress);
        hasher.write_u64(self.aim_target.map_or(0, |t| t.0));
        hasher.write_f64(self.aim_settled_s);
        hasher.write_u64(self.knowledge.len() as u64);
        for (id, k) in &self.knowledge {
            hasher.write_u64(id.0);
            hasher.write_f64(k.knowledge);
            for v in k.last_known {
                hasher.write_f64(v);
            }
            hasher.write_bool(k.seen);
        }
        match &self.cover {
            Some(c) => {
                hasher.write_bool(true);
                for v in c.at.point {
                    hasher.write_f64(v);
                }
                hasher.write_f64(c.at.protection);
                hasher.write_u64(u64::from(c.via_passed));
                let (phase, left) = match c.phase {
                    CoverPhase::Move { left_s } => (0, left_s),
                    CoverPhase::Hide { left_s } => (1, left_s),
                    CoverPhase::Peek { left_s } => (2, left_s),
                };
                hasher.write_u64(phase);
                hasher.write_f64(left);
            }
            None => hasher.write_bool(false),
        }
        hasher.write_u64(u64::from(self.cover_eval_in));
        // Only when a cover did not hide it: every other fight hashes without them.
        let open = self.cover.is_some_and(|c| c.open);
        if open || self.cover_tries > 0 {
            hasher.write_u64(HASH_MARK_SEEN_IN_COVER);
            hasher.write_bool(open);
            hasher.write_u64(u64::from(self.cover_tries));
        }
        // Only while it waits its turn: a fight of a few hashes without it.
        if let Some(since) = self.cover_waits_since {
            hasher.write_u64(HASH_MARK_WAITS_FOR_COVER);
            hasher.write_u64(since);
        }
        // Only while it expects somebody: whoever heard nobody come round hashes without it.
        if let Some(expected) = self.expects {
            hasher.write_u64(HASH_MARK_EXPECTS);
            for v in expected.point {
                hasher.write_f64(v);
            }
            hasher.write_f64(expected.left_s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover::DEFAULT_CONCEALMENT_WEIGHT;

    #[test]
    fn skill_scales_the_times_between_one_and_two() {
        assert_eq!(time_factor(1.0), 1.0);
        assert_eq!(time_factor(0.0), 2.0);
        assert!((time_factor(0.5) - 1.5).abs() < 1e-12);
        assert_eq!(time_factor(f64::NAN), 1.0);
        assert_eq!(time_factor(7.0), 1.0);
    }

    #[test]
    fn an_enemy_at_half_the_range_is_known_at_the_spot_time() {
        // 300 m of effective range: half is 150 m.
        assert!((spot_gain(300.0, 1.0, 150.0, false, false) - 1.0).abs() < 1e-12);
        assert!((spot_gain(300.0, 1.0, 75.0, false, false) - 2.0).abs() < 1e-12);
        assert!((spot_gain(300.0, 1.0, 37.5, false, false) - 4.0).abs() < 1e-12);
        assert_eq!(spot_gain(300.0, 1.0, 0.0, false, false), 4.0);
        assert_eq!(
            spot_gain(300.0, 1.0, 1.0, false, false),
            4.0,
            "clamped at 4"
        );
        assert_eq!(
            spot_gain(300.0, 1.0, 1200.0, false, false),
            0.25,
            "clamped at 0.25"
        );
        assert!((spot_gain(300.0, 1.0, 600.0, false, false) - 0.25).abs() < 1e-12);
        // Half the visibility is half the gain.
        assert!((spot_gain(300.0, 0.5, 150.0, false, false) - 0.5).abs() < 1e-12);
        // Moving, and inside the bounds: three quarters as far as half the range.
        assert!(
            (spot_gain(300.0, 0.5, 100.0, true, false) - 0.75 * MOVING_SPOT_GAIN).abs() < 1e-12
        );
        // A range and a visibility that leave only a tenth: clamped at a quarter all the same.
        assert!(
            (spot_gain(120.0, 0.25, 150.0, true, false) - 0.25 * MOVING_SPOT_GAIN).abs() < 1e-12
        );
        assert!(
            (spot_gain(300.0, 1.0, 150.0, true, true) - MOVING_SPOT_GAIN * FIRING_SPOT_GAIN).abs()
                < 1e-12
        );
        // At the edge of sight of a walking target (motion 1.5): the gain is MOVING_SPOT_GAIN / 3.
        let edge = 300.0 * 1.5 * 0.8;
        assert!((spot_gain(300.0, 0.8, edge, true, false) - MOVING_SPOT_GAIN / 3.0).abs() < 1e-12);
        assert_eq!(spot_gain(f64::NAN, 1.0, 10.0, false, false), 1.0);
        assert_eq!(spot_gain(300.0, f64::NAN, 10.0, false, false), 1.0);
        assert_eq!(spot_gain(300.0, 1.0, f64::NAN, false, false), 1.0);
        assert!(spot_gain(300.0, 1.0, 10.0, false, false).is_finite());
    }

    #[test]
    fn a_peek_is_the_step_the_spotting_the_reaction_and_the_fire() {
        let b = Behaviour {
            reaction_s: 0.6,
            spot_time_s: 2.0,
            ..Behaviour::default()
        };
        // In plain view at half the range (gain 1), from knowing nothing: 2 s to spot, 0.6 s
        // to react, 2 s of fire, and a step of 2.5 m at 1.6 m/s.
        let step = 2.5 / 1.6;
        let expected = step + 2.0 + 0.6 + PEEK_FIRE_S;
        let got = peek_s(&b, 0.0, 300.0, 150.0, 2.5, 1.6, true, 1.0);
        assert!((got - expected).abs() < 1e-9, "{got} against {expected}");
        assert!(got > 2.5, "longer than the fixed peek it replaces");
        // At the edge of sight the gain is a half: twice as long to spot.
        let far = peek_s(&b, 0.0, 300.0, 300.0, 2.5, 1.6, true, 1.0);
        assert!(
            (far - (step + 4.0 + 0.6 + PEEK_FIRE_S)).abs() < 1e-9,
            "{far}"
        );
        // Known half way: half the spotting time.
        let half = peek_s(&b, 0.5, 300.0, 150.0, 2.5, 1.6, true, 1.0);
        assert!(
            (half - (step + 1.0 + 0.6 + PEEK_FIRE_S)).abs() < 1e-9,
            "{half}"
        );
        // Already engaged: no reaction time to wait. No step: no step time.
        let engaged = peek_s(&b, 1.0, 300.0, 150.0, 0.0, 1.6, false, 1.0);
        assert!((engaged - PEEK_FIRE_S).abs() < 1e-9, "{engaged}");
        // A lower skill scales the spotting and the reaction, not the fire.
        let slow = peek_s(&b, 0.0, 300.0, 150.0, 0.0, 1.6, true, 1.5);
        assert!((slow - (3.0 + 0.9 + PEEK_FIRE_S)).abs() < 1e-9, "{slow}");
        // A spot time of 0 knows at first sight: reaction and fire.
        let plain = peek_s(
            &Behaviour::default(),
            0.0,
            300.0,
            300.0,
            0.0,
            1.6,
            true,
            1.0,
        );
        assert!((plain - (0.6 + PEEK_FIRE_S)).abs() < 1e-9, "{plain}");
        // Beyond the range there is nothing to spot and nothing to fire at: the step and
        // the reaction.
        let beyond = peek_s(&b, 0.0, 300.0, 300.5, 2.5, 1.6, true, 1.0);
        assert!((beyond - (step + 0.6)).abs() < 1e-9, "{beyond}");
        let beyond = peek_s(&b, 0.0, 300.0, 300.5, 0.0, 1.6, false, 1.0);
        assert!((beyond - PEEK_FIRE_S).abs() < 1e-9, "{beyond}");
        // Without a walking speed the step counts at the named pace; a number that is not
        // one counts as nothing; never less than the fire time.
        let slow_step = peek_s(&b, 0.0, 300.0, 150.0, 2.5, 0.0, true, 1.0);
        assert!((slow_step - (2.5 / PEEK_STEP_SPEED_MPS + 2.6 + PEEK_FIRE_S)).abs() < 1e-9);
        assert!(
            (peek_s(
                &b,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                true,
                f64::NAN
            ) - PEEK_FIRE_S)
                .abs()
                < 1e-9
        );
        assert_eq!(
            peek_s(&b, 7.0, 300.0, 150.0, -3.0, 1.6, true, 1.0),
            0.6 + PEEK_FIRE_S,
            "known fully: the reaction and the fire only; a negative step is no step"
        );
        // An enemy at the edge of sight that takes 12 s to spot (a gain of a half, 6 s of
        // spot time) is not peered at all that time: the sight is capped, and the peek is the
        // cap and the fire.
        let slow_eyes = Behaviour {
            spot_time_s: 6.0,
            reaction_s: 0.6,
            ..Behaviour::default()
        };
        let edge = peek_s(&slow_eyes, 0.0, 300.0, 300.0, 0.0, 1.6, true, 1.0);
        assert!(
            (edge - (PEEK_SIGHT_MAX_S + PEEK_FIRE_S)).abs() < 1e-9,
            "{edge}"
        );
        assert!((peek_s(&slow_eyes, 0.0, 300.0, 300.0, 0.0, 1.6, true, 1.0) - edge).abs() < 1e-9);
    }

    #[test]
    fn the_aim_settles_to_its_floor_and_stress_and_precision_widen_it() {
        let b = Behaviour {
            aim_error_mrad: 4.0,
            aim_error_floor_mrad: 1.0,
            aim_settle_s: 2.0,
            ..Behaviour::default()
        };
        assert_eq!(aim_error_mrad(&b, 0.0, 0.0), 4.0);
        assert!((aim_error_mrad(&b, 1.0, 0.0) - 2.5).abs() < 1e-12);
        assert_eq!(aim_error_mrad(&b, 2.0, 0.0), 1.0);
        assert_eq!(aim_error_mrad(&b, 90.0, 0.0), 1.0, "never below the floor");
        // Stress doubles the error at 1.
        assert_eq!(aim_error_mrad(&b, 2.0, 1.0), 3.0);
        assert!((aim_error_mrad(&b, 0.0, 0.5) - 8.0).abs() < 1e-12);
        // A floor above the start counts as the start: the error never grows by settling.
        let odd = Behaviour {
            aim_error_floor_mrad: 9.0,
            aim_settle_s: 1.0,
            ..Behaviour::default()
        };
        assert_eq!(aim_error_mrad(&odd, 5.0, 0.0), odd.aim_error_mrad);
        // No settling time: the error is the start.
        let plain = Behaviour {
            aim_error_floor_mrad: 1.0,
            ..Behaviour::default()
        };
        assert_eq!(aim_error_mrad(&plain, 5.0, 0.0), plain.aim_error_mrad);
        // Precision: four times at 0.
        let rough = Behaviour {
            precision: 0.0,
            ..Behaviour::default()
        };
        assert!((aim_error_mrad(&rough, 0.0, 0.0) - 4.0 * rough.aim_error_mrad).abs() < 1e-12);
        // A settled time or a stress that is not a number settles nothing and stresses nothing.
        assert_eq!(
            aim_error_mrad(&rough, f64::NAN, f64::NAN),
            4.0 * rough.aim_error_mrad
        );
    }

    #[test]
    fn alertness_follows_contact_knowledge_shots_and_stress() {
        use gamecraft_world::EntityId;
        let idle = BrainState::Idle;
        let search = BrainState::Search {
            point: [0.0, 0.0],
            left_s: 1.0,
        };
        let engage = BrainState::Engage {
            target: EntityId(4),
        };
        assert_eq!(
            alertness_of(0.0, 0.0, false, idle, Alertness::Safe),
            Alertness::Safe
        );
        assert_eq!(
            alertness_of(0.5, 0.0, false, idle, Alertness::Safe),
            Alertness::Aware
        );
        assert_eq!(
            alertness_of(0.0, 0.1, false, idle, Alertness::Safe),
            Alertness::Aware
        );
        assert_eq!(
            alertness_of(0.0, 0.0, true, idle, Alertness::Safe),
            Alertness::Aware
        );
        assert_eq!(
            alertness_of(0.0, 0.0, false, search, Alertness::Safe),
            Alertness::Aware
        );
        assert_eq!(
            alertness_of(0.0, 0.0, false, engage, Alertness::Safe),
            Alertness::Combat
        );
        assert_eq!(
            alertness_of(0.0, STRESS_COMBAT_AT, false, idle, Alertness::Safe),
            Alertness::Combat
        );
        assert_eq!(
            alertness_of(0.0, 0.0, false, idle, Alertness::Aware),
            Alertness::Aware
        );
        assert_eq!(
            alertness_of(0.0, 0.0, false, idle, Alertness::Combat),
            Alertness::Combat
        );
        assert_eq!(
            alertness_of(f64::NAN, f64::NAN, false, idle, Alertness::Safe),
            Alertness::Safe
        );
    }

    #[test]
    fn a_near_miss_stresses_by_its_closeness_and_courage_and_recovers() {
        assert_eq!(
            segment_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 1.0, 0.0]),
            1.0
        );
        assert_eq!(
            segment_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [-5.0, 0.0, 0.0]),
            5.0
        );
        assert_eq!(segment_distance([0.0; 3], [0.0; 3], [3.0, 4.0, 0.0]), 5.0);
        assert_eq!(
            segment_distance([0.0; 3], [10.0, 0.0, 0.0], [15.0, 1.0, 0.0]) - 26.0f64.sqrt(),
            0.0
        );
        assert!(segment_distance([0.0; 3], [10.0, 0.0, 0.0], [f64::NAN; 3]).is_nan());
        // A round that passes its closest point inside the stretch, within 3 m: once.
        assert_eq!(
            near_miss_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 2.9, 0.0]),
            Some(2.9)
        );
        assert_eq!(
            near_miss_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 3.1, 0.0]),
            None
        );
        // Only approached in this stretch: the next one counts it. Only left behind: counted
        // already. A shot beside someone is no near miss.
        assert_eq!(
            near_miss_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [15.0, 1.0, 0.0]),
            None
        );
        assert_eq!(
            near_miss_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [-5.0, 1.0, 0.0]),
            None
        );
        assert_eq!(
            near_miss_distance([0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]),
            None
        );
        assert_eq!(
            near_miss_distance([f64::NAN; 3], [10.0, 0.0, 0.0], [5.0, 0.0, 0.0]),
            None
        );
        assert_eq!(
            near_miss_distance([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, f64::NAN, 0.0]),
            None
        );
        assert!((stress_of_near_miss(0.0, 0.0) - STRESS_PER_NEAR_MISS).abs() < 1e-12);
        assert!(
            (stress_of_near_miss(NEAR_MISS_M / 2.0, 0.0) - STRESS_PER_NEAR_MISS / 2.0).abs()
                < 1e-12
        );
        assert_eq!(stress_of_near_miss(0.0, 1.0), 0.0);
        assert!((stress_of_near_miss(0.0, 0.5) - STRESS_PER_NEAR_MISS / 2.0).abs() < 1e-12);
        assert_eq!(stress_of_near_miss(f64::NAN, 0.0), 0.0);
        let two = recover(0.0, [STRESS_PER_NEAR_MISS, STRESS_PER_NEAR_MISS]);
        assert!(
            (two - (2.0 * STRESS_PER_NEAR_MISS - STRESS_RECOVERY_PER_S * crate::DT)).abs() < 1e-12
        );
        assert_eq!(
            recover(0.001, []),
            0.0,
            "a stress smaller than a tick's recovery is gone"
        );
        assert_eq!(recover(1.0, [5.0]), 1.0);
        assert_eq!(recover(f64::NAN, []), 0.0);
        assert_eq!(
            recover(0.5, [f64::NAN]),
            0.5 - STRESS_RECOVERY_PER_S * crate::DT
        );
    }

    #[test]
    fn the_least_known_are_forgotten_above_the_cap() {
        let mut known = BTreeMap::new();
        for i in 0..(MAX_KNOWN as u64 + 2) {
            known.insert(
                EntityId(i),
                Knowledge::first((i as f64) / 100.0, [0.0; 3], 0),
            );
        }
        cap_known(&mut known);
        assert_eq!(known.len(), MAX_KNOWN);
        assert!(!known.contains_key(&EntityId(0)) && !known.contains_key(&EntityId(1)));
        assert!(known.contains_key(&EntityId(MAX_KNOWN as u64 + 1)));
    }
    /// A candidate as the query scores it: on the x axis, `extra` on top of its score.
    fn candidate(x: f64, protection: f64, reachable: Option<bool>, extra: f64) -> CoverPoint {
        CoverPoint {
            point: [x, 0.0, 0.0],
            source: crate::cover::CoverSource::Solid,
            stance: crate::stance::Stance::Stand,
            protection,
            concealment: 0.0,
            distance_m: x.abs(),
            via: [None; 2],
            reachable,
            peek: Some([x, 0.0, 1.0]),
            crowding: 0.0,
            score: 2.0 * protection - 0.05 * x.abs() + extra,
            protected_by: None,
            around: None,
        }
    }

    #[test]
    fn a_behaviour_takes_the_best_reachable_cover_that_protects() {
        let found = [
            candidate(1.0, 0.0, Some(true), 1.0),
            candidate(2.0, 1.0, Some(false), 1.0),
            candidate(3.0, 1.0, Some(true), 1.0),
            candidate(4.0, 1.0, None, 1.0),
        ];
        let taken = keep_or_switch(None, &found, DEFAULT_CONCEALMENT_WEIGHT).expect("a cover");
        assert_eq!(taken.at.point[0], 3.0, "{taken:?}");
        assert_eq!(taken.via_passed, 0);
        assert!(matches!(
            taken.phase,
            CoverPhase::Move {
                left_s
            } if left_s == COVER_MOVE_MAX_S
        ));
        assert!(
            keep_or_switch(
                None,
                &[candidate(1.0, 0.0, Some(true), 1.0)],
                DEFAULT_CONCEALMENT_WEIGHT
            )
            .is_none(),
            "nothing protects"
        );
        assert!(keep_or_switch(Some(taken), &[], DEFAULT_CONCEALMENT_WEIGHT).is_none());
    }

    #[test]
    fn a_cover_is_kept_unless_another_scores_the_margin_more_or_it_lost_its_protection() {
        let at = candidate(2.0, 1.0, Some(true), 0.0);
        let current = InCover {
            at,
            via_passed: 1,
            phase: CoverPhase::Hide { left_s: 1.0 },
            open: false,
        };
        // The point it stands on scores best of all once it is there: it stays.
        let here = CoverPoint {
            source: crate::cover::CoverSource::Here,
            distance_m: 0.0,
            ..at
        };
        let found = [candidate(5.0, 1.0, Some(true), 0.0), here];
        assert_eq!(
            keep_or_switch(Some(current), &found, DEFAULT_CONCEALMENT_WEIGHT),
            Some(current)
        );
        // Fresh, its own point scores 1.9: another at 2.25 is not the margin better.
        let found = [candidate(1.0, 1.0, Some(true), 0.3), at];
        assert_eq!(
            keep_or_switch(Some(current), &found, DEFAULT_CONCEALMENT_WEIGHT),
            Some(current)
        );
        // At 2.55 it is: a move to that one, with the corners to pass counted from the start.
        let found = [candidate(1.0, 1.0, Some(true), 0.6), at];
        let moved =
            keep_or_switch(Some(current), &found, DEFAULT_CONCEALMENT_WEIGHT).expect("a cover");
        assert_eq!(moved.at.point[0], 1.0, "{moved:?}");
        assert_eq!(moved.via_passed, 0);
        assert!(matches!(moved.phase, CoverPhase::Move { .. }), "{moved:?}");
        // Its point seen into by a threat it came to know: a move, to one that scores less.
        let seen = candidate(2.0, 0.0, Some(true), 0.0);
        let found = [seen, candidate(0.5, 1.0, Some(true), -0.2)];
        let moved =
            keep_or_switch(Some(current), &found, DEFAULT_CONCEALMENT_WEIGHT).expect("a cover");
        assert_eq!(moved.at.point[0], 0.5, "{moved:?}");
        // Its point no longer among the candidates: judged by what it was chosen with (1.9).
        let found = [candidate(0.5, 1.0, Some(true), 0.2)];
        assert_eq!(
            keep_or_switch(Some(current), &found, DEFAULT_CONCEALMENT_WEIGHT),
            Some(current)
        );
        let found = [candidate(0.5, 1.0, Some(true), 0.7)];
        assert!(matches!(
            keep_or_switch(Some(current), &found, DEFAULT_CONCEALMENT_WEIGHT),
            Some(InCover {
                phase: CoverPhase::Move { .. },
                ..
            })
        ));
    }

    /// A candidate as the query scores it with concealment `leaves` and no protection: on
    /// the x axis, `2 * 0.5 * leaves - 0.05 * x`.
    fn bush(x: f64, leaves: f64, reachable: Option<bool>) -> CoverPoint {
        let mut c = candidate(x, 0.0, reachable, 0.0);
        c.concealment = leaves;
        c.source = crate::cover::CoverSource::Plant;
        c.score = leaves - 0.05 * x.abs();
        c
    }

    #[test]
    fn cover_comes_before_concealment_and_concealment_before_the_open() {
        use crate::cover::MIN_CONCEALMENT;
        // Nothing protects: a bush that hides enough is taken, one that hides too little not.
        let found = [bush(1.0, 0.3, Some(true)), bush(3.0, 0.9, Some(true))];
        let taken = keep_or_switch(None, &found, DEFAULT_CONCEALMENT_WEIGHT).expect("the bush");
        assert_eq!(taken.at.point[0], 3.0, "{taken:?}");
        assert!(taken.concealed());
        assert!(
            keep_or_switch(
                None,
                &[bush(1.0, MIN_CONCEALMENT - 0.01, Some(true))],
                DEFAULT_CONCEALMENT_WEIGHT
            )
            .is_none(),
            "too little concealment is the open"
        );
        assert!(
            keep_or_switch(
                None,
                &[bush(1.0, 0.9, Some(false))],
                DEFAULT_CONCEALMENT_WEIGHT
            )
            .is_none(),
            "a bush it cannot reach is no cover"
        );
        // A wall that protects from any threat comes first, however well the bush hides and
        // however near (the list as the query sorts it, best first).
        let wall = candidate(5.0, 1.0, Some(true), 0.0);
        let quarter = candidate(9.0, 0.25, Some(true), 0.0);
        let found = [wall, bush(1.0, 1.0, Some(true)), quarter];
        let taken = keep_or_switch(None, &found, DEFAULT_CONCEALMENT_WEIGHT).expect("a cover");
        assert_eq!(taken.at.point[0], 5.0, "{taken:?}");
        assert!(!taken.concealed());
        // Only a quarter of a wall within reach is still cover, before the bush.
        let taken = keep_or_switch(
            None,
            &[bush(1.0, 1.0, Some(true)), quarter],
            DEFAULT_CONCEALMENT_WEIGHT,
        )
        .expect("a cover");
        assert_eq!(taken.at.point[0], 9.0, "{taken:?}");
        let in_bush = InCover {
            at: bush(1.0, 0.95, Some(true)),
            via_passed: 0,
            phase: CoverPhase::Hide { left_s: 1.0 },
            open: false,
        };
        // In the bush with only bushes about: kept unless another scores the margin more.
        assert_eq!(
            keep_or_switch(
                Some(in_bush),
                &[bush(1.0, 0.95, Some(true)), bush(2.0, 0.96, Some(true))],
                DEFAULT_CONCEALMENT_WEIGHT
            ),
            Some(in_bush)
        );
        let far_bush = InCover {
            at: bush(6.0, 0.6, Some(true)),
            via_passed: 0,
            phase: CoverPhase::Hide { left_s: 1.0 },
            open: false,
        };
        let moved = keep_or_switch(
            Some(far_bush),
            &[bush(0.0, 1.0, Some(true)), bush(6.0, 0.6, Some(true))],
            DEFAULT_CONCEALMENT_WEIGHT,
        )
        .expect("a cover");
        assert_eq!(moved.at.point[0], 0.0, "{moved:?}");
        // Behind a wall, a bush that scores more is no reason to leave it; nor is the wall
        // gone from the list.
        let behind = InCover {
            at: wall,
            via_passed: 0,
            phase: CoverPhase::Hide { left_s: 1.0 },
            open: false,
        };
        assert_eq!(
            keep_or_switch(
                Some(behind),
                &[wall, bush(0.0, 1.0, Some(true))],
                DEFAULT_CONCEALMENT_WEIGHT
            ),
            Some(behind)
        );
        assert_eq!(
            keep_or_switch(
                Some(behind),
                &[bush(0.0, 1.0, Some(true))],
                DEFAULT_CONCEALMENT_WEIGHT
            ),
            Some(behind)
        );
        // A bush the threats now see through (a threat came nearer): left for any cover.
        let seen_through = InCover {
            at: bush(2.0, 0.95, Some(true)),
            via_passed: 0,
            phase: CoverPhase::Hide { left_s: 1.0 },
            open: false,
        };
        let found = [
            bush(2.0, 0.1, Some(true)),
            candidate(6.0, 0.25, Some(true), -1.0),
        ];
        let moved = keep_or_switch(Some(seen_through), &found, DEFAULT_CONCEALMENT_WEIGHT)
            .expect("a cover");
        assert_eq!(moved.at.point[0], 6.0, "{moved:?}");
        // In the bush, a wall appears that protects from a quarter, however it scores: cover
        // before concealment.
        let moved = keep_or_switch(
            Some(in_bush),
            &[candidate(0.5, 0.25, Some(true), -1.0)],
            DEFAULT_CONCEALMENT_WEIGHT,
        )
        .expect("a cover");
        assert_eq!(moved.at.point[0], 0.5, "{moved:?}");
        // Its bush no longer among the candidates and no wall either: kept as it was chosen.
        assert_eq!(
            keep_or_switch(
                Some(in_bush),
                &[bush(0.0, 0.6, Some(true))],
                DEFAULT_CONCEALMENT_WEIGHT
            ),
            Some(in_bush)
        );
    }
}
