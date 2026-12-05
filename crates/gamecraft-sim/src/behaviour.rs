//! The `behaviour` state machine: what an enemy decides each tick, written as an [`Input`]
//! record, exactly the record a player's keyboard or an agent writes.
//!
//! Before the characters move, every character with a behaviour that is not down and not taken
//! over by an agent (`sim.input`, until `sim.release`) decides, in id order:
//!
//! - **Enemies.** The characters it [sees](crate::perception) whose team is set and differs
//!   from its own (set) team, and that are not down; the nearest counts (the lowest id on a
//!   tie). A character's team is its behaviour's `team`, or the name in a tag `team:<name>`.
//! - **Alert.** On first seeing an enemy it stands, turns to it and waits `reaction_s`; then it
//!   **engages**: within `engage_range_m` it stands, aims at the enemy's chest (allowing for
//!   the drop of its launcher's projectile over the distance, as in a vacuum, from its bore,
//!   less the elevation of the launcher's zero, which is that allowance already) with an aim error
//!   drawn per shot from a uniform cone of `aim_error_mrad` (the world's seeded stream forked
//!   by [`LABEL_AIM`], its id and its launcher's shot number) and holds `fire`; farther away it
//!   runs towards it.
//! - **Search.** When it loses sight of its enemy, or hears a shot while not fighting, it runs
//!   to the last place it saw the enemy (or the shot's muzzle), looks around there turning at
//!   [`SEARCH_TURN_DEG_PER_S`], and after `search_s` **returns**: it walks back to its post
//!   (`guard`, `idle`) or to its route (`patrol`).
//! - **Patrol** walks the route point after point (within [`ARRIVE_M`] counts as there) and
//!   starts again at the first; **guard** stands at its post facing the way it faced at the
//!   start; **idle** stands.
//!
//! How a patrol gets from one point of its route to the next is a straight line, unless the
//! engine handed it a route of corners over the navigation mesh ([`crate::walk`]): then it
//! walks the corners and holds at a stretch that has no way. Fighting, searching and returning
//! go in a straight line too, unless the behaviour asks for the mesh (`path: "nav"`, as a
//! patrol does) and the engine handed it a way towards its goal ([`crate::steer`]): then it
//! walks that, round walls and through gates, asks for a new one when the goal moved or it
//! was pushed off the way, holds when there is none, and gives way to other characters as it
//! walks ([`crate::avoid`]).
//!
//! A launcher with a sight and a zero (`aim` docs, *The elevation of a zero*) changes where
//! the allowance is taken from: the bore lies `sight_height_m` under the eye and is raised
//! over the look by the elevation of the zero, so the behaviour aims the bore as it always
//! did and gives that pitch less the elevation.
//!
//! A behaviour keeps standing unless it is told otherwise: a tag `stance:<name>` on the
//! character (`crouch`, `prone`; `gm.order` sets it) is the stance every input it writes asks
//! for, walking, standing and fighting alike. An agent that takes the character over decides
//! itself ([`crate::Sim::set_input`]).
//!
//! A behaviour that sets one of the skill numbers (`skill`, `precision`, `spot_time_s`, ...)
//! also **knows its enemies gradually** ([`crate::ai`]): its knowledge of a seen enemy builds
//! up over about its spot time; it reacts to the enemy from [`crate::ai::REACT_KNOWLEDGE`]
//! (it turns to it and waits its reaction time, both longer at a lower skill) and engages
//! only once the enemy is spotted. Its aim error falls towards `aim_error_floor_mrad` while
//! it keeps the same enemy in view, and is scaled by `precision` and by the stress of near
//! misses that `courage` does not shrug off. Its alertness (`safe`, `aware`, `combat`) is
//! derived every tick from what it knows, what it heard and its state. A behaviour that sets
//! none of these numbers decides exactly as without them and keeps none of that state.
//!
//! A behaviour with `cover_search_m` above 0 and a threat known fights from **cover**
//! ([`crate::cover`], `docs/design/ai.md`): it asks for the best cover every
//! [`ai::COVER_EVAL_TICKS`] ticks (more at a lower skill), runs there round the corners of
//! the solid in the way, stays down [`ai::HIDE_S`], steps to its peek point and fires for
//! [`ai::PEEK_S`], and goes back down; from a stress of [`ai::SUPPRESSED_AT`] it stays down.
//! It fights from where it stands whenever it sees its enemy from the cover or the peek
//! point, and gives a cover up that it cannot reach in [`ai::COVER_MOVE_MAX_S`]. Hidden in
//! vegetation (concealment, no cover) it does not step out to peek, holds its fire until the
//! enemy is within `concealed_fire_range_m` or engages it, and is not drawn out by a shot it
//! hears or by an enemy it still knows but cannot see; once what it knew of it has faded it
//! searches as anyone does.
//!
//! A member of a team, a `team` component that lists it ([`crate::teams`], `docs/design/ai.md`,
//! *Teams*), is one of a squad before it is on its own. Out of contact a follower keeps its
//! place in the file behind the leader: `rank * spacing_m` behind it, the way the leader
//! faces, walked straight or over the mesh as its behaviour asks, giving way as it walks; the
//! leader acts on its own behaviour. In contact (the team's overwatch, [`crate::teams::Overwatch`])
//! it does what its half does: while the team takes cover every member with the cover numbers
//! goes to a cover, the half that will hold to one it can fire from; then one half bounds from
//! cover to cover towards the threat, hiding [`ai::HIDE_S`] at each, while the other holds
//! where it is and fires at what it sees from there, and they swap every `bound_s`. A member
//! without the cover numbers holds where it is in contact.
//!
//! A **patrol** with the numbers has a mode from its alertness ([`crate::patrol`]): calm it
//! walks its route as before; wary it walks slowly, pauses at the corners of its route and
//! looks towards the last shot it heard or the enemy it last knew (a shot it hears makes it
//! wary, where a behaviour without the numbers searches towards it); alert it leaves its
//! route to search the last place it knew an enemy, or heard a shot, and returns. A behaviour
//! hidden in vegetation ([`InCover::concealed`]) holds its fire until the enemy is close
//! (`concealed_fire_range_m`) or engages it: a shot shows the shooter.

use gamecraft_math::{Portable, Rng, rad_to_deg, wrap_deg, yaw_of};
use gamecraft_world::limits::BEHAVIOUR_TIME_MAX_S;
use gamecraft_world::{
    Behaviour, BehaviourMode, Entity, EntityId, HeightField, LinkKind, WalkStyle, World,
};
use serde::Serialize;

use std::collections::BTreeMap;

use crate::ai::{self, Ai, CoverPhase, InCover, Knowledge};
use crate::combat::cone_offset;
use crate::cover::{self, CoverAsk, Threat};
use crate::index::SpatialIndex;
use crate::patrol;
use crate::perception::{self, effective_range_m, sees, sight_of};
use crate::solid::Solids;
use crate::steer::Steer;
use crate::teams::{self, Overwatch, TeamMind, TeamView};
use crate::vegetation::PlantSpecies;
use crate::walk::{Crossing, LinkStart, Walk, crossing_failed, try_ticks};
use crate::walk::{LINK_ARRIVE_M, LINK_REACH_M};
use crate::{Body, DT, GRAVITY_MPS2, Input, Posture, Stance};

/// The label of the aim error's random stream (forked from the world seed).
pub const LABEL_AIM: u64 = 0xA1_3E44;
/// Within this horizontal distance of a point of a route, metres, a character is there.
pub const ARRIVE_M: f64 = 1.0;
/// Within this horizontal distance of a corner of a route over the mesh, metres, a character
/// turns to the next one. Small: the corners lie where the mesh kept the character's disc
/// just clear of what is not walkable, so cutting one by more than this would push it into
/// a wall (`crate::walk`).
pub const CORNER_M: f64 = 0.25;
/// How fast a searching character turns to look around, degrees per second.
pub const SEARCH_TURN_DEG_PER_S: f64 = 60.0;
/// The tag prefix that gives a character without a behaviour its team.
pub const TEAM_TAG_PREFIX: &str = "team:";
/// The tag prefix that orders a character's behaviour into a stance: `stance:crouch`,
/// `stance:prone` (any other name, and no tag, is standing).
pub const STANCE_TAG_PREFIX: &str = "stance:";
/// A follower of a team runs to its place behind the leader from farther than this, metres,
/// and walks the rest.
pub const FOLLOW_RUN_M: f64 = 2.0;

/// The stance a character's `stance:<name>` tag orders (`gm.order`), `None` when it has none
/// or the name is not a stance: it keeps standing.
pub fn ordered_stance(e: &Entity) -> Option<Stance> {
    e.tags()
        .iter()
        .find_map(|t| t.strip_prefix(STANCE_TAG_PREFIX))
        .and_then(Stance::parse)
}

/// What a behaviour is doing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BrainState {
    /// Stands.
    Idle,
    /// Walks its route.
    Patrol,
    /// Stands at its post.
    Guard,
    /// Has seen `target` and waits `wait_s` more before engaging.
    Alert {
        /// The enemy.
        target: EntityId,
        /// Seconds left of its reaction time.
        wait_s: f64,
    },
    /// Fires at `target`, or runs towards it when it is out of range.
    Engage {
        /// The enemy.
        target: EntityId,
    },
    /// Searches around `point` ([x, z]) for `left_s` more seconds.
    Search {
        /// Where it searches.
        point: [f64; 2],
        /// Seconds left.
        left_s: f64,
    },
    /// Walks back to its post or route.
    Return,
}

impl BrainState {
    /// The state's name, as in JSON.
    pub fn name(&self) -> &'static str {
        match self {
            BrainState::Idle => "idle",
            BrainState::Patrol => "patrol",
            BrainState::Guard => "guard",
            BrainState::Alert { .. } => "alert",
            BrainState::Engage { .. } => "engage",
            BrainState::Search { .. } => "search",
            BrainState::Return => "return",
        }
    }

    fn base(mode: BehaviourMode) -> BrainState {
        match mode {
            BehaviourMode::Idle => BrainState::Idle,
            BehaviourMode::Patrol => BrainState::Patrol,
            BehaviourMode::Guard => BrainState::Guard,
        }
    }
}

/// The running state of one behaviour (not in the document).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Brain {
    /// What it is doing.
    pub state: BrainState,
    /// The route point it walks to next.
    pub waypoint: usize,
    /// Where it stood when its behaviour started: its post.
    pub post: [f64; 3],
    /// Which way it faced then, degrees.
    pub post_yaw_deg: f64,
    /// Where it last saw an enemy's chest.
    pub last_seen: Option<[f64; 3]>,
    /// What it knows and feels ([`crate::ai`]): kept only while its behaviour sets one of the
    /// skill numbers, so a world that sets none keeps every hash.
    pub ai: Option<Ai>,
}

impl Brain {
    /// A behaviour starting at the entity's place, in its mode's base state.
    pub(crate) fn new(entity: &Entity, behaviour: &Behaviour) -> Brain {
        Brain {
            state: BrainState::base(behaviour.mode),
            waypoint: 0,
            post: entity.position,
            post_yaw_deg: entity.rotation_y_deg,
            last_seen: None,
            ai: behaviour.uses_ai_numbers().then(Ai::default),
        }
    }

    /// Keeps the brain valid for a changed behaviour: a waypoint beyond the route starts over,
    /// a base state follows the mode, and a behaviour that starts setting a skill number keeps
    /// knowledge from now on while one that stops drops what it kept.
    pub(crate) fn adapt(&mut self, behaviour: &Behaviour) {
        self.ai = match (self.ai.take(), behaviour.uses_ai_numbers()) {
            (Some(ai), true) => Some(ai),
            (None, true) => Some(Ai::default()),
            _ => None,
        };
        if self.waypoint >= behaviour.route.len() {
            self.waypoint = 0;
        }
        if matches!(
            self.state,
            BrainState::Idle | BrainState::Patrol | BrainState::Guard
        ) {
            self.state = BrainState::base(behaviour.mode);
        }
    }
}

/// A character's team: its behaviour's team, else the name of its first `team:` tag; `None`
/// when empty or absent.
pub fn team_of(e: &Entity) -> Option<&str> {
    let from_behaviour = e
        .behaviour()
        .map(|b| b.team.as_str())
        .filter(|t| !t.is_empty());
    from_behaviour.or_else(|| {
        e.tags()
            .iter()
            .find_map(|t| t.strip_prefix(TEAM_TAG_PREFIX))
            .filter(|t| !t.is_empty())
    })
}

/// The yaw (degrees, counter-clockwise from north) that faces from `from` to `to`; `None`
/// when they coincide horizontally.
pub(crate) fn yaw_towards(from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let d = (dx * dx + dz * dz).sqrt();
    if !(d.is_finite() && d > 1e-9) {
        return None;
    }
    yaw_of(dx, dz)
}

/// The pitch (degrees) that sends a projectile at `speed_mps` from `from` to `to`, allowing for
/// its drop in a vacuum over the flight time `distance / speed`.
pub fn aim_pitch_deg(from: [f64; 3], to: [f64; 3], speed_mps: f64) -> f64 {
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let d = (dx * dx + dz * dz).sqrt();
    let t = if speed_mps > 0.0 { d / speed_mps } else { 0.0 };
    let drop = 0.5 * GRAVITY_MPS2 * t * t;
    let pitch = rad_to_deg((dy + drop).patan2(d));
    if pitch.is_finite() {
        pitch.clamp(-crate::MAX_PITCH_DEG, crate::MAX_PITCH_DEG)
    } else {
        0.0
    }
}

/// Everything a decision reads besides the brain.
pub(crate) struct Mind<'a> {
    pub(crate) world: &'a World,
    pub(crate) heights: Option<&'a HeightField>,
    /// What a ray can meet, and where from: the index of the running world.
    pub(crate) index: &'a SpatialIndex,
    /// The characters of the running world, in id order.
    pub(crate) characters: &'a [EntityId],
    /// The deciding character.
    pub(crate) me: &'a Entity,
    pub(crate) behaviour: &'a Behaviour,
    /// The muzzle velocity of its launcher, `None` without one.
    pub(crate) muzzle_velocity_mps: Option<f64>,
    /// The height of its launcher's sight line over its bore, metres (0 without a sight): its
    /// bore is that far under its eye.
    pub(crate) sight_height_m: f64,
    /// How far the zero of its launcher raises its bore over the aim, degrees (0 without
    /// one): what its aim for the bore takes back off before it is given as a look.
    pub(crate) elevation_deg: f64,
    /// Its launcher's shot number.
    pub(crate) shots: u64,
    /// The muzzle of the last shot it heard since its last decision.
    pub(crate) heard: Option<[f64; 3]>,
    /// The bodies of the characters: the posture of each, for eyes, chests and what is seen.
    pub(crate) bodies: &'a BTreeMap<EntityId, Body>,
    /// The plant species the engine handed over: the crowns that hide an enemy.
    pub(crate) plants: &'a BTreeMap<String, PlantSpecies>,
    /// The shooters a shot has revealed, each until the tick it is no longer.
    pub(crate) revealed: &'a BTreeMap<EntityId, u64>,
    /// Every character's input: what it decided last tick, or this tick when its id is lower
    /// (it decided first). A seen enemy that holds its trigger is known faster.
    pub(crate) inputs: &'a BTreeMap<EntityId, Input>,
    /// The shapes and models of the running world: what a cover query looks around.
    pub(crate) solids: &'a Solids,
    /// Where every character that fights from cover chose to stand, `[x, z]`: what a cover
    /// query keeps its friends apart from.
    pub(crate) covers: &'a [(EntityId, [f64; 2])],
    /// The tick being decided.
    pub(crate) tick: u64,
    /// The teams of the running world with a member that acts, and what the simulation keeps
    /// of them ([`crate::teams`]).
    pub(crate) teams: &'a [TeamView],
    pub(crate) minds: &'a BTreeMap<EntityId, TeamMind>,
}

/// The team `me` is a member of this tick: the team as the simulation sees it, its overwatch,
/// `me`'s place among the members that act (its half is the parity) and in the file behind
/// the leader (0 for the leader).
struct TeamRole<'a> {
    view: &'a TeamView,
    mind: &'a TeamMind,
    index: usize,
    rank: usize,
}

impl Mind<'_> {
    /// The running world as its sight tests take it ([`perception::Sight`]).
    fn sight(&self) -> perception::Sight<'_> {
        perception::Sight {
            world: self.world,
            heights: self.heights,
            index: self.index,
            bodies: self.bodies,
            plants: self.plants,
            revealed: self.revealed,
            tick: self.tick,
        }
    }

    /// The posture of a character of the running world (the default without a body).
    fn posture(&self, id: EntityId) -> Posture {
        self.bodies
            .get(&id)
            .map_or_else(Posture::default, |b| b.posture)
    }

    /// The stance it has been ordered to keep ([`ordered_stance`]).
    fn stance(&self) -> Stance {
        ordered_stance(self.me).unwrap_or_default()
    }

    /// An input in the ordered stance, facing as it does now; everything else as it is.
    fn base(&self) -> Input {
        let stance = self.stance();
        Input {
            stance,
            stance_height: stance.default_height(),
            yaw_deg: self.me.rotation_y_deg,
            ..Input::default()
        }
    }

    /// The team `me` is a member of this tick ([`TeamRole`]), the first by the id of its
    /// entity.
    fn team(&self) -> Option<TeamRole<'_>> {
        let view = self
            .teams
            .iter()
            .find(|v| v.members.contains(&self.me.id))?;
        let mind = self.minds.get(&view.id)?;
        Some(TeamRole {
            view,
            mind,
            index: view.index_of(self.me.id)?,
            rank: view.rank_of(self.me.id)?,
        })
    }

    /// Where follower `rank` of `view` keeps its place: `rank * spacing_m` behind `leader`,
    /// the way the leader faces, on the leader's height.
    fn formation_point(&self, view: &TeamView, rank: usize, leader: &Entity) -> [f64; 3] {
        let f = gamecraft_math::yaw_forward(leader.rotation_y_deg);
        let back = rank as f64 * view.spacing_m;
        [
            leader.position[0] - f.x * back,
            leader.position[1],
            leader.position[2] - f.z * back,
        ]
    }
}

impl Mind<'_> {
    /// The nearest enemy it sees.
    fn enemy(&self) -> Option<&Entity> {
        let mine = team_of(self.me)?;
        let mut best: Option<(f64, &Entity)> = None;
        // The characters, few and known: not every entity of the world.
        for &other in self.characters {
            let Some(other) = self.world.entity(other) else {
                continue;
            };
            if other.id == self.me.id || other.is_down() {
                continue;
            }
            if team_of(other).is_none_or(|t| t == mine) {
                continue;
            }
            if !sees(&self.sight(), self.me, other) {
                continue;
            }
            let d = horizontal(self.me.position, other.position);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, other));
            }
        }
        best.map(|(_, e)| e)
    }

    /// The enemies it sees, in id order, each with the visibility of the line it is seen by
    /// ([`perception::sight_of`]): what its knowledge rises from.
    fn perceived(&self) -> Vec<(&Entity, f64)> {
        let Some(mine) = team_of(self.me) else {
            return Vec::new();
        };
        // The characters, few and known: not every entity of the world.
        self.characters
            .iter()
            .filter_map(|&other| {
                let other = self.world.entity(other)?;
                if other.id == self.me.id || other.is_down() {
                    return None;
                }
                if team_of(other).is_none_or(|t| t == mine) {
                    return None;
                }
                sight_of(&self.sight(), self.me, other).map(|visibility| (other, visibility))
            })
            .collect()
    }

    /// The nearest enemy it sees that it knows well enough to react to
    /// ([`ai::REACT_KNOWLEDGE`]); the lowest id on a tie.
    fn noticed<'a>(&self, ai: &Ai, seen: &[(&'a Entity, f64)]) -> Option<&'a Entity> {
        let mut best: Option<(f64, &Entity)> = None;
        for &(other, _) in seen {
            if ai.knows(other.id) < ai::REACT_KNOWLEDGE {
                continue;
            }
            let d = horizontal(self.me.position, other.position);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, other));
            }
        }
        best.map(|(_, e)| e)
    }

    /// Knowledge rises for the enemies it sees and fades for the others ([`ai`] docs): by the
    /// gain of each over its spot time (scaled by `time_factor`; known at once with a spot
    /// time of 0), and by a tick's share of `calm_s` out of sight.
    fn learn(&self, ai: &mut Ai, seen: &[(&Entity, f64)], time_factor: f64) {
        let b = self.behaviour;
        let range = effective_range_m(&self.world.environment, b.view_range_m);
        let spot_s = b.spot_time_s * time_factor;
        for k in ai.knowledge.values_mut() {
            k.seen = false;
        }
        for &(t, visibility) in seen {
            let chest = chest(t, self.posture(t.id));
            let gain = self.spot_gain(t, range, visibility);
            let k = ai
                .knowledge
                .entry(t.id)
                .or_insert_with(|| Knowledge::first(0.0, chest, self.tick));
            k.seen = true;
            // It knows this one by itself now, whoever told it of it before.
            k.from = None;
            k.last_known = chest;
            let next = if spot_s > 0.0 {
                k.knowledge + gain * DT / spot_s
            } else {
                1.0
            };
            k.knowledge = if next.is_finite() {
                next.clamp(0.0, 1.0)
            } else {
                1.0
            };
        }
        let fade = if b.calm_s.is_finite() && b.calm_s > 0.0 {
            DT / b.calm_s
        } else {
            1.0
        };
        let world = self.world;
        ai.knowledge.retain(|id, k| {
            if !k.seen {
                k.knowledge -= fade;
            }
            k.knowledge > 0.0 && world.entity(*id).is_some_and(|e| !e.is_down())
        });
        ai::cap_known(&mut ai.knowledge);
    }

    /// How much faster than in plain view at half the range, still and silent, `t` is known
    /// ([`ai::spot_gain`]): by its distance within the effective range and the visibility of
    /// the line, while it moves faster than perception's still threshold, and while it holds
    /// its trigger.
    fn spot_gain(&self, t: &Entity, range_m: f64, visibility: f64) -> f64 {
        let d = horizontal(self.me.position, t.position);
        let moving = self.bodies.get(&t.id).is_some_and(|body| {
            (body.velocity[0] * body.velocity[0] + body.velocity[2] * body.velocity[2]).sqrt()
                > perception::MOVING_SPEED_MPS
        });
        let firing = self.inputs.get(&t.id).is_some_and(|i| i.fire);
        ai::spot_gain(range_m, visibility, d, moving, firing)
    }

    /// Where its friends stand, and the covers they chose. A friend's cover that is the
    /// point `mine` (the cover this behaviour has) is left out when the friend's id is the
    /// higher one: two on one point, the higher id is the one that moves. Counted for both,
    /// they would both give the point up at the same look and take the next one together,
    /// for ever.
    fn friends(&self, mine: Option<InCover>) -> Vec<[f64; 2]> {
        let Some(mine) = team_of(self.me).map(|team| (team, mine)) else {
            return Vec::new();
        };
        let (team_of_me, mine) = mine;
        let mut out = Vec::new();
        // The characters, few and known: not every entity of the world.
        for &other in self.characters {
            let Some(e) = self.world.entity(other) else {
                continue;
            };
            if e.id == self.me.id || e.character().is_none() || e.is_down() {
                continue;
            }
            if team_of(e) != Some(team_of_me) {
                continue;
            }
            out.push([e.position[0], e.position[2]]);
            if let Some(&(_, at)) = self.covers.iter().find(|(id, _)| *id == e.id) {
                let same = mine.is_some_and(|c| {
                    horizontal(c.at.point, [at[0], c.at.point[1], at[1]]) <= ai::COVER_ARRIVE_M
                });
                if !(same && e.id > self.me.id) {
                    out.push(at);
                }
            }
        }
        out
    }

    /// Whether the enemy `t` engages the character: it fired within the time a shot shows
    /// its shooter ([`perception::REVEAL_S`]), holds its trigger now, or a round just missed
    /// the character close (`stress`, whoever fired it). What makes a behaviour hidden in
    /// vegetation fire back.
    fn engaged_by(&self, t: &Entity, stress: f64) -> bool {
        self.revealed
            .get(&t.id)
            .is_some_and(|until| *until > self.tick)
            || self.inputs.get(&t.id).is_some_and(|i| i.fire)
            || stress > 0.0
    }

    /// Whether a behaviour hidden in vegetation (`concealed`) fires at `t` it sees in range:
    /// only when the enemy is within the behaviour's `concealed_fire_range_m` or engages it
    /// ([`Mind::engaged_by`]); from cover it fires as it always did.
    fn fires_from(&self, t: &Entity, concealed: bool, stress: f64) -> bool {
        !concealed
            || horizontal(self.me.position, t.position) <= self.behaviour.concealed_fire_range_m
            || self.engaged_by(t, stress)
    }

    /// Fights from cover ([`crate::cover`]): chooses, keeps or drops a cover and gives the
    /// input of its phase and whether it steers on the mesh; `None` when it has no threat to
    /// hide from, and then it has no cover. Its enemy, when it sees one, is fought from where
    /// it stands at the cover or at the peek point; hidden in vegetation, it holds its fire
    /// until the enemy is close or engages it.
    fn take_cover(
        &self,
        brain: &mut Brain,
        enemy: Option<&Entity>,
        error_mrad: f64,
        time_factor: f64,
        steer: Option<&mut Steer>,
        wanted: &mut Option<[f64; 3]>,
    ) -> Option<(Input, bool)> {
        let b = self.behaviour;
        let ai = brain.ai.as_mut()?;
        let threats = ai.threats();
        let Some(first) = threats.first().copied() else {
            ai.cover = None;
            ai.cover_eval_in = 0;
            return None;
        };
        let peeking = ai
            .cover
            .is_some_and(|c| matches!(c.phase, CoverPhase::Peek { .. }));
        if ai.cover_eval_in == 0 && !peeking {
            let ticks = f64::from(ai::COVER_EVAL_TICKS) * time_factor;
            ai.cover_eval_in = if ticks.is_finite() && ticks >= 1.0 {
                (ticks.round().min(f64::from(u32::MAX)) as u32).max(1)
            } else {
                ai::COVER_EVAL_TICKS
            };
            self.choose_cover(ai, &threats);
        } else {
            ai.cover_eval_in = ai.cover_eval_in.saturating_sub(1);
        }
        let stress = ai.stress;
        let concealed = ai.cover.is_some_and(|c| c.concealed());
        let mut c = ai.cover?;
        let face = yaw_towards(self.me.position, first.point).unwrap_or(self.me.rotation_y_deg);
        let at = |p: [f64; 3], within: f64| horizontal(self.me.position, p) <= within;
        let engaging = matches!(brain.state, BrainState::Engage { .. });
        let fight = |t: &Entity| {
            let fire = engaging
                && horizontal(self.me.position, t.position) <= b.engage_range_m
                && self.fires_from(t, concealed, stress);
            self.aim(t, fire, error_mrad)
        };
        let hide_s = ai::HIDE_S * time_factor;
        let mesh = b.path == WalkStyle::Nav;
        // Stepping out of cover and back: sideways, facing the threat.
        let stepping = |to: [f64; 3]| (self.sidestep(to, face, true), mesh);
        // The way to the cover: round its corners as the behaviour asks for the mesh, like any
        // other way it walks.
        let walking = |to: [f64; 3], steer: Option<&mut Steer>, wanted: &mut Option<[f64; 3]>| {
            let (input, link) = self.head_for(to, true, steer, wanted);
            let steering = b.path == WalkStyle::Nav
                && (input.forward != 0.0 || input.right != 0.0)
                && link.is_none();
            (input, steering)
        };
        let (input, steering, phase) = match c.phase {
            CoverPhase::Move { left_s } => {
                let left = left_s - DT;
                if left <= 0.0 {
                    ai.cover = None;
                    ai.cover_eval_in = 0;
                    return None;
                }
                let corners: Vec<[f64; 3]> = c.at.via.into_iter().flatten().collect();
                while let Some(&corner) = corners.get(usize::from(c.via_passed)) {
                    if !at(corner, ai::CORNER_ARRIVE_M) {
                        break;
                    }
                    c.via_passed = c.via_passed.saturating_add(1);
                }
                match corners.get(usize::from(c.via_passed)) {
                    Some(&corner) => {
                        let (input, steering) = walking(corner, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                    None if at(c.at.point, ai::COVER_ARRIVE_M) => {
                        (self.stand(face), false, CoverPhase::Hide { left_s: hide_s })
                    }
                    None => {
                        let (input, steering) = walking(c.at.point, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                }
            }
            CoverPhase::Hide { left_s } => {
                let (input, steering) = if !at(c.at.point, 2.0 * ai::COVER_ARRIVE_M)
                    && horizontal(self.me.position, c.at.point) <= ai::COVER_SIDESTEP_M
                {
                    stepping(c.at.point)
                } else if !at(c.at.point, 2.0 * ai::COVER_ARRIVE_M) {
                    walking(c.at.point, steer, wanted)
                } else {
                    // Seen from the cover after all: it fights from where it is.
                    (enemy.map_or_else(|| self.stand(face), fight), false)
                };
                let left = left_s - DT;
                let phase = if left > 0.0 {
                    CoverPhase::Hide { left_s: left }
                } else if stress < ai::SUPPRESSED_AT && c.at.peek.is_some() && !concealed {
                    // Concealed, it does not step out of the leaves to peek: it waits.
                    CoverPhase::Peek { left_s: ai::PEEK_S }
                } else {
                    CoverPhase::Hide { left_s: hide_s }
                };
                (input, steering, phase)
            }
            CoverPhase::Peek { left_s } => {
                let peek = c.at.peek.unwrap_or(c.at.point);
                // On its way to the peek, or stopped short of seeing from it: on to the point.
                let (input, steering) = match enemy {
                    Some(t) if at(peek, ai::COVER_ARRIVE_M) => (fight(t), false),
                    _ => stepping(peek),
                };
                let left = left_s - DT;
                let phase = if left > 0.0 && stress < ai::SUPPRESSED_AT {
                    CoverPhase::Peek { left_s: left }
                } else {
                    CoverPhase::Hide { left_s: hide_s }
                };
                (input, steering, phase)
            }
        };
        c.phase = phase;
        ai.cover = Some(c);
        Some((input, steering))
    }

    /// Asks for cover against `threats` ([`crate::cover`]) and keeps, changes or drops the
    /// behaviour's cover ([`ai::keep_or_switch`]).
    fn choose_cover(&self, ai: &mut Ai, threats: &[Threat]) {
        let found = self.cover_candidates(threats, ai.cover);
        ai.cover = ai::keep_or_switch(ai.cover, &found, self.behaviour.concealment_weight);
    }

    /// The cover query ([`crate::cover::evaluate`]) for this character against `threats`,
    /// with its friends where they stand and the covers they chose (`mine`: its own), best
    /// first; nothing for a character without a `character` component.
    fn cover_candidates(
        &self,
        threats: &[Threat],
        mine: Option<InCover>,
    ) -> Vec<cover::CoverPoint> {
        let Some(character) = self.me.character() else {
            return Vec::new();
        };
        let posture = self.posture(self.me.id);
        let friends = self.friends(mine);
        let ask = CoverAsk {
            me: Some(self.me.id),
            feet: self.me.position,
            height_m: posture.collider_height(character),
            chest_m: posture.chest([0.0; 3], 0.0, character)[1],
            eye_m: posture.eye_height(character),
            radius_m: character.radius_m,
            search_m: self.behaviour.cover_search_m,
            threats,
            friends: &friends,
            concealment_weight: self.behaviour.concealment_weight,
        };
        cover::evaluate(
            self.world,
            self.heights,
            Some(self.index),
            self.solids,
            self.plants,
            &ask,
        )
    }

    /// Asks for cover for a member of a team in contact and keeps, changes or drops its
    /// cover as its part needs ([`crate::teams`]). Not `towards`: a **firing position**, the
    /// best reachable cover it can fire from without stepping out (its peek is the point
    /// itself), else the cover the cycle would choose. `towards`: the next cover of a
    /// **bound**, the reachable cover with the most progress towards the first threat among
    /// those that protect from at least half of them, a metre from where it stands at the
    /// least; without one, the best reachable cover that protects and is not where it stands;
    /// without one, what it has.
    fn choose_team_cover(&self, ai: &mut Ai, threats: &[Threat], towards: bool) {
        let found = self.cover_candidates(threats, ai.cover);
        let moving_to = |at: cover::CoverPoint| InCover {
            at,
            via_passed: 0,
            phase: CoverPhase::Move {
                left_s: ai::COVER_MOVE_MAX_S,
            },
        };
        let reachable = |c: &&cover::CoverPoint| c.reachable == Some(true) && c.protection > 0.0;
        if !towards {
            if let Some(c) = found.iter().find(|c| {
                reachable(c)
                    && c.peek
                        .is_some_and(|p| horizontal(p, c.point) <= ai::COVER_ARRIVE_M)
            }) {
                ai.cover = Some(moving_to(*c));
            } else {
                ai.cover = ai::keep_or_switch(ai.cover, &found, self.behaviour.concealment_weight);
            }
            return;
        }
        let here = self.me.position;
        let threat = threats.first().map_or(here, |t| t.point);
        let to_threat = |p: [f64; 3]| horizontal(p, threat);
        let d_here = to_threat(here);
        let mut best: Option<(f64, f64, cover::CoverPoint)> = None;
        for c in found
            .iter()
            .filter(|c| c.reachable == Some(true) && c.protection >= teams::BOUND_MIN_PROTECTION)
        {
            let progress = d_here - to_threat(c.point);
            if progress < ARRIVE_M {
                continue;
            }
            if best.is_none_or(|(p, score, _)| progress > p || (progress == p && c.score > score)) {
                best = Some((progress, c.score, *c));
            }
        }
        ai.cover = match best {
            Some((_, _, c)) => Some(moving_to(c)),
            None => match found
                .iter()
                .find(|c| reachable(c) && horizontal(here, c.point) > ai::COVER_ARRIVE_M)
            {
                Some(c) => Some(moving_to(*c)),
                None => ai::keep_or_switch(ai.cover, &found, self.behaviour.concealment_weight),
            },
        };
        // A cover kept from before the bound is walked to again from the start.
        if let Some(c) = ai.cover.as_mut() {
            c.phase = CoverPhase::Move {
                left_s: ai::COVER_MOVE_MAX_S,
            };
            c.via_passed = 0;
        }
    }

    /// In contact, a member of a team with the cover numbers does what its half does
    /// (`docs/design/ai.md`, *Teams*): a moving one (its half this step, or either while the
    /// whole team takes cover) bounds from cover to cover towards the first threat it knows,
    /// hiding [`ai::HIDE_S`] at each and firing from there when it sees its enemy; a holding
    /// one goes to a firing position only while the team takes cover, then holds where it is,
    /// firing at an enemy it sees in range and keeping its cover for when it moves again.
    /// Without the cover numbers, or without a threat known, it holds where it is. The second
    /// of the pair is whether it steers on the mesh.
    fn overwatch(
        &self,
        brain: &mut Brain,
        enemy: Option<&Entity>,
        error_mrad: f64,
        time_factor: f64,
        steer: Option<&mut Steer>,
        wanted: &mut Option<[f64; 3]>,
    ) -> (Input, bool) {
        let b = self.behaviour;
        let (moving, taking) = self.team().map_or((false, false), |t| {
            let taking = matches!(t.mind.overwatch, Overwatch::TakeCover { .. });
            let moving = taking
                || t.mind.overwatch.moving_half() == Some(u8::try_from(t.index % 2).unwrap_or(0));
            (moving, taking)
        });
        let engaging = matches!(brain.state, BrainState::Engage { .. });
        let stress = brain.ai.as_ref().map_or(0.0, |a| a.stress);
        let concealed = brain
            .ai
            .as_ref()
            .is_some_and(|a| a.cover.is_some_and(|c| c.concealed()));
        let fight = |t: &Entity| {
            let fire = engaging
                && horizontal(self.me.position, t.position) <= b.engage_range_m
                && self.fires_from(t, concealed, stress);
            self.aim(t, fire, error_mrad)
        };
        let face = |threat: Option<[f64; 3]>| {
            threat.map_or(self.me.rotation_y_deg, |p| {
                yaw_towards(self.me.position, p).unwrap_or(self.me.rotation_y_deg)
            })
        };
        let threats = brain.ai.as_ref().map(|ai| ai.threats()).unwrap_or_default();
        let first = threats.first().map(|t| t.point);
        let hold =
            |enemy: Option<&Entity>| (enemy.map_or_else(|| self.stand(face(first)), fight), false);
        let Some(ai) = brain.ai.as_mut() else {
            return hold(enemy);
        };
        if b.cover_search_m <= 0.0 || first.is_none() {
            ai.cover = None;
            ai.cover_eval_in = 0;
            return hold(enemy);
        }
        let at = |p: [f64; 3], within: f64| horizontal(self.me.position, p) <= within;
        let hide_s = ai::HIDE_S * time_factor;
        let mesh = b.path == WalkStyle::Nav;
        let walking = |to: [f64; 3], steer: Option<&mut Steer>, wanted: &mut Option<[f64; 3]>| {
            let (input, link) = self.head_for(to, true, steer, wanted);
            let steering = mesh && (input.forward != 0.0 || input.right != 0.0) && link.is_none();
            (input, steering)
        };
        let holding = !moving && !taking;
        // As the cycle does, it asks for cover in turn; a holding member keeps what it has.
        if ai.cover_eval_in == 0 && !holding {
            let ticks = f64::from(ai::COVER_EVAL_TICKS) * time_factor;
            ai.cover_eval_in = if ticks.is_finite() && ticks >= 1.0 {
                (ticks.round().min(f64::from(u32::MAX)) as u32).max(1)
            } else {
                ai::COVER_EVAL_TICKS
            };
            self.choose_team_cover(ai, &threats, moving || taking);
        } else {
            ai.cover_eval_in = ai.cover_eval_in.saturating_sub(1);
        }
        let Some(mut c) = ai.cover else {
            return hold(enemy);
        };
        let (input, steering, phase) = match c.phase {
            // A holder does not walk on to a cover now: the way is kept for when it moves.
            CoverPhase::Move { .. } if holding => return hold(enemy),
            CoverPhase::Move { left_s } => {
                let left = left_s - DT;
                if left <= 0.0 {
                    ai.cover = None;
                    ai.cover_eval_in = 0;
                    return hold(enemy);
                }
                let corners: Vec<[f64; 3]> = c.at.via.into_iter().flatten().collect();
                while let Some(&corner) = corners.get(usize::from(c.via_passed)) {
                    if !at(corner, ai::CORNER_ARRIVE_M) {
                        break;
                    }
                    c.via_passed = c.via_passed.saturating_add(1);
                }
                match corners.get(usize::from(c.via_passed)) {
                    Some(&corner) => {
                        let (input, steering) = walking(corner, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                    None if at(c.at.point, ai::COVER_ARRIVE_M) => {
                        (hold(enemy).0, false, CoverPhase::Hide { left_s: hide_s })
                    }
                    None => {
                        let (input, steering) = walking(c.at.point, steer, wanted);
                        (input, steering, CoverPhase::Move { left_s: left })
                    }
                }
            }
            phase => {
                let left_s = phase.left_s();
                if holding {
                    (hold(enemy).0, false, CoverPhase::Hide { left_s: hide_s })
                } else {
                    // Down behind its cover, firing from there when it sees its enemy; drifted
                    // off it, back to it.
                    let (input, steering) = if at(c.at.point, 2.0 * ai::COVER_ARRIVE_M) {
                        hold(enemy)
                    } else {
                        walking(c.at.point, steer, wanted)
                    };
                    let left = left_s - DT;
                    if left > 0.0 {
                        (input, steering, CoverPhase::Hide { left_s: left })
                    } else {
                        // The pause is over: on to the next cover towards the threat.
                        self.choose_team_cover(ai, &threats, true);
                        return hold(enemy);
                    }
                }
            }
        };
        c.phase = phase;
        ai.cover = Some(c);
        (input, steering)
    }

    /// Whether a patrol on its route stands this tick to look, and which way (`Some(None)`
    /// keeps its facing): a wary one (`wary`) pausing at a corner or on hearing a shot
    /// ([`crate::patrol::Patrol::pause`]); `None` without the numbers or when it walks on.
    fn patrol_pause(&self, brain: &mut Brain, wary: bool) -> Option<Option<f64>> {
        let home = self.home(brain);
        let ai = brain.ai.as_mut()?;
        let look_at = ai.patrol.looks_at(ai);
        ai.patrol.pause(
            self.behaviour,
            wary,
            self.me.position,
            home,
            brain.waypoint,
            look_at,
        )
    }

    fn eye(&self) -> [f64; 3] {
        self.me.character().map_or(self.me.position, |c| {
            self.posture(self.me.id)
                .eye(self.me.position, self.me.rotation_y_deg, c)
        })
    }

    /// Where its launcher fires from: its eye, `sight_height_m` lower with a sight.
    fn bore(&self) -> [f64; 3] {
        let eye = self.eye();
        if self.sight_height_m > 0.0 {
            [eye[0], eye[1] - self.sight_height_m, eye[2]]
        } else {
            eye
        }
    }

    /// Where it goes back to: its route's next point, or its post.
    fn home(&self, brain: &Brain) -> [f64; 3] {
        match (
            self.behaviour.mode,
            self.behaviour.route.get(brain.waypoint),
        ) {
            (BehaviourMode::Patrol, Some(&[x, z])) => [x, self.me.position[1], z],
            _ => brain.post,
        }
    }

    /// An input that walks (or runs) towards `to`.
    fn go(&self, to: [f64; 3], run: bool) -> Input {
        match yaw_towards(self.me.position, to) {
            Some(yaw_deg) => Input {
                forward: 1.0,
                // Running is for a standing body: the simulation sees to the rest.
                run: run && self.stance() == Stance::Stand,
                yaw_deg,
                ..self.base()
            },
            None => self.stand(self.me.rotation_y_deg),
        }
    }

    fn stand(&self, yaw_deg: f64) -> Input {
        Input {
            yaw_deg,
            ..self.base()
        }
    }

    /// An input that walks (or runs) sideways towards `to` while facing `face`: how it steps
    /// out of cover and back with its eyes on the threat. Facing `to` where that is straight
    /// ahead or behind (nothing to step towards), standing where it is already there.
    fn sidestep(&self, to: [f64; 3], face: f64, run: bool) -> Input {
        let (dx, dz) = (to[0] - self.me.position[0], to[2] - self.me.position[2]);
        let f = gamecraft_math::yaw_forward(face);
        let across = -f.z * dx + f.x * dz;
        let along = f.x * dx + f.z * dz;
        if !across.is_finite() || across.abs() <= 1e-9 {
            return if along.abs() <= 1e-9 {
                self.stand(face)
            } else {
                let mut input = self.base();
                input.yaw_deg = face;
                input.forward = along.signum();
                input.run = run && self.stance() == Stance::Stand;
                input
            };
        }
        let mut input = self.base();
        input.yaw_deg = face;
        input.right = across.signum();
        input.run = run && self.stance() == Stance::Stand;
        input
    }

    /// Faces and aims at `target`; with `fire`, also holds the trigger with an aim error of
    /// `error_mrad` (the behaviour's, settled and stressed: [`ai::aim_error_mrad`]). The pitch
    /// is a look: what the bore needs to reach the chest, less the elevation its launcher's
    /// zero already raises it by.
    fn aim(&self, target: &Entity, fire: bool, error_mrad: f64) -> Input {
        let bore = self.bore();
        let chest = chest(target, self.posture(target.id));
        let yaw = yaw_towards(bore, chest).unwrap_or(self.me.rotation_y_deg);
        let pitch = aim_pitch_deg(bore, chest, self.muzzle_velocity_mps.unwrap_or(0.0))
            - self.elevation_deg;
        let (yaw, pitch) = if fire {
            let mut rng = Rng::new(self.world.seed)
                .fork(LABEL_AIM)
                .fork(self.me.id.0)
                .fork(self.shots);
            let (dy, dp) = cone_offset(&mut rng, error_mrad);
            (yaw + rad_to_deg(dy), pitch + rad_to_deg(dp))
        } else {
            (yaw, pitch)
        };
        Input {
            yaw_deg: wrap_deg(yaw),
            pitch_deg: pitch.clamp(-crate::MAX_PITCH_DEG, crate::MAX_PITCH_DEG),
            fire: fire && self.muzzle_velocity_mps.is_some(),
            ..self.base()
        }
    }

    /// Follows a route of corners: towards the next corner, or standing when the walk holds
    /// or is over. The brain's waypoint is the route point the walk leads to. A corner within
    /// [`CORNER_M`] counts as reached, the last one of a stretch (the point of the route)
    /// within [`ARRIVE_M`]: the walk goes on to the next corner or stretch at once. The point
    /// a move ends at is walked up to like a corner, as a straight walk ends on its point,
    /// unless another character stands on it ([`Mind::taken`]): then it counts from
    /// [`ARRIVE_M`], as far as avoidance lets it come. A corner that starts an off-mesh link
    /// is crossed from there ([`Mind::cross`]).
    fn follow(&self, brain: &mut Brain, walk: &mut Walk) -> Decision {
        brain.waypoint = walk.point();
        // Over a link: from its start to its landing, first, whatever else is near.
        if let Some(decision) = self.crossing(walk) {
            return decision;
        }
        if walk.blocked().is_some() {
            return self.still();
        }
        // Back at the point of the route another way (it returned to it in a straight line):
        // the rest of the stretch is not walked backwards.
        if !walk.at_last_corner()
            && walk.end().is_some_and(|[x, z]| {
                horizontal(self.me.position, [x, self.me.position[1], z]) <= ARRIVE_M
            })
        {
            walk.skip_rest();
        }
        let Some([x, z]) = walk.target() else {
            return self.still();
        };
        let target = [x, self.me.position[1], z];
        // A link starts at this corner: up to it, then over it.
        if let Some(link) = walk.link() {
            if horizontal(self.me.position, target) > LINK_REACH_M {
                return self.walking(self.go(target, false));
            }
            walk.crossing_from(walk.corner(), self.tick);
            return self.cross(link);
        }
        let taken = self.behaviour.path == WalkStyle::Nav && self.taken(target);
        let there = if walk.at_last_corner() && (!walk.is_single() || taken) {
            ARRIVE_M
        } else {
            CORNER_M
        };
        if horizontal(self.me.position, target) > there {
            return self.walking(self.go(target, false));
        }
        walk.advance();
        match walk.target() {
            Some([x, z]) => self.walking(self.go([x, self.me.position[1], z], false)),
            None => self.still(),
        }
    }

    /// Whether another character stands on the point `to`: its disc meets the disc this
    /// character would have there. A character that walks the mesh cannot come closer
    /// ([`crate::avoid`] keeps the two apart), so a point that is taken counts as reached
    /// from [`ARRIVE_M`].
    fn taken(&self, to: [f64; 3]) -> bool {
        let Some(mine) = self.me.character().map(|c| c.radius_m) else {
            return false;
        };
        self.characters.iter().any(|&id| {
            if id == self.me.id {
                return false;
            }
            let Some(other) = self.world.entity(id) else {
                return false;
            };
            let Some(theirs) = other.character().map(|c| c.radius_m) else {
                return false;
            };
            horizontal(other.position, to) <= CORNER_M + mine + theirs
        })
    }

    /// An input that goes to `to` as the behaviour asks for the mesh ([`crate::steer`]): along
    /// its steer when that is for the goal and still its way; held when the steer has no way;
    /// else in a straight line. A steer for another place than `to`, or a way the character
    /// was pushed off, still takes it as far as it leads (or holds it) and the goal is put in
    /// `wanted`: the engine plans again from where the character stands. The second of the
    /// pair is the link the input crosses, when it does.
    fn head_for(
        &self,
        to: [f64; 3],
        run: bool,
        steer: Option<&mut Steer>,
        wanted: &mut Option<[f64; 3]>,
    ) -> (Input, Option<LinkStart>) {
        let Some(steer) = steer else {
            *wanted = Some(to);
            return (self.go(to, run), None);
        };
        if !steer.is_for(to) || steer.off_the_way(self.me.position[0], self.me.position[2]) {
            *wanted = Some(to);
        }
        if let Some(decision) = self.crossing(steer) {
            return (decision.input, decision.link);
        }
        if steer.blocked().is_some() {
            return (self.stand(self.me.rotation_y_deg), None);
        }
        let here = self.me.position;
        while let Some([x, z]) = steer.target() {
            let corner = [x, here[1], z];
            if let Some(link) = steer.link() {
                if horizontal(here, corner) > LINK_REACH_M {
                    return (self.go(corner, run), None);
                }
                steer.crossing_from(steer.corner(), self.tick);
                let decision = self.cross(link);
                return (decision.input, decision.link);
            }
            if horizontal(here, corner) > CORNER_M {
                return (self.go(corner, run), None);
            }
            steer.advance();
        }
        // Past the last corner: the rest of the way, never far, in a straight line.
        (self.go(to, run), None)
    }

    /// The link `route` is crossing, while it is ([`Linker`]): the decision that goes on with
    /// it; `None` when none is being crossed, or when it just ended (the character is past
    /// its landing: the corner after it is the one to walk to) or failed (not past it in
    /// [`try_ticks`]: the route is blocked with the reason and the character holds).
    fn crossing<R: Linker>(&self, route: &mut R) -> Option<Decision> {
        let crossing = route.crossing()?;
        let Some(link) = route.link_at(crossing.corner) else {
            route.crossed();
            return None;
        };
        let here = self.me.position;
        let landing = [link.landing[0], here[1], link.landing[2]];
        // Past the landing: at its place on the ground plane and at its height (a body still
        // climbing or falling towards it is not there yet).
        let climbing = self
            .bodies
            .get(&self.me.id)
            .is_some_and(|b| b.climbing.is_some());
        let arrived = !climbing
            && horizontal(here, landing) <= CORNER_M
            && (here[1] - link.landing[1]).abs() <= LINK_ARRIVE_M;
        if arrived {
            // It counts as reached too (the character stands on it), so the corner after it
            // is the one to walk to, unless it was the last.
            let last = crossing.corner + 2 >= route.corners_len();
            route.crossed();
            route.advance();
            if !last {
                route.advance();
            }
            return None;
        }
        let length = distance3(here, link.landing);
        let ticks = self.tick.saturating_sub(crossing.since);
        if ticks > try_ticks(link.kind, length) {
            let at = route
                .corner_at(crossing.corner)
                .unwrap_or([here[0], here[2]]);
            route.block_with(crossing_failed(link.kind, at, ticks));
            return None;
        }
        Some(self.cross(link))
    }

    /// The decision that crosses `link` from where the character stands: a ladder is climbed
    /// by the simulation ([`crate::climb`]), so the input stands facing the landing and the
    /// link is asked for; a jump down is walked off, towards the landing; a vault is walked
    /// at with `vault` held (a press a tick until the simulation takes it). Nobody gives way
    /// while crossing: the character is committed to the link.
    fn cross(&self, link: LinkStart) -> Decision {
        let here = self.me.position;
        let landing = [link.landing[0], here[1], link.landing[2]];
        let input = match link.kind {
            LinkKind::Ladder => {
                self.stand(yaw_towards(here, landing).unwrap_or(self.me.rotation_y_deg))
            }
            LinkKind::Drop => self.go(landing, false),
            LinkKind::Vault => {
                let mut input = self.go(landing, false);
                input.vault = true;
                input
            }
        };
        Decision {
            input,
            wanted: None,
            gives_way: false,
            closes_on: None,
            link: Some(link),
        }
    }

    /// A decision that stands still.
    fn still(&self) -> Decision {
        Decision {
            input: self.stand(self.me.rotation_y_deg),
            wanted: None,
            gives_way: false,
            closes_on: None,
            link: None,
        }
    }

    /// A decision that walks `input` over the mesh when the behaviour asks for the mesh and
    /// the input moves: then it gives way to other characters ([`crate::avoid`]).
    fn walking(&self, input: Input) -> Decision {
        let gives_way =
            self.behaviour.path == WalkStyle::Nav && (input.forward != 0.0 || input.right != 0.0);
        Decision {
            input,
            wanted: None,
            gives_way,
            closes_on: None,
            link: None,
        }
    }

    /// One decision: updates `brain` and gives the input it writes, with the way it asks the
    /// engine for. A patrol follows `walk` when it has one for its route (`Sim::set_walk`);
    /// one that fights, searches or returns follows `steer` when it has one for its goal
    /// (`Sim::set_steer`).
    pub(crate) fn decide(
        &self,
        brain: &mut Brain,
        walk: Option<&mut Walk>,
        mut steer: Option<&mut Steer>,
    ) -> Decision {
        let mut wanted = None;
        let on_the_mesh = self.behaviour.path == WalkStyle::Nav;
        let walking = |pair: (Input, Option<LinkStart>), closes_on: Option<EntityId>| {
            let (input, link) = pair;
            let gives_way =
                on_the_mesh && (input.forward != 0.0 || input.right != 0.0) && link.is_none();
            (input, gives_way, closes_on, link)
        };
        let b = self.behaviour;
        let time_factor = ai::time_factor(b.skill);
        // What the state machine is given: the enemy it reacts to, whether that one is spotted
        // (it fires only then), its reaction time and the error of its aim. A behaviour that
        // sets none of the skill numbers learns and feels nothing: it reacts at once to the
        // nearest enemy it sees, exactly as it always did.
        let (enemy, spotted, reaction_s, error_mrad) = match brain.ai.as_mut() {
            None => (self.enemy(), true, b.reaction_s, b.aim_error_mrad),
            Some(ai) => {
                let seen = self.perceived();
                self.learn(ai, &seen, time_factor);
                let enemy = self.noticed(ai, &seen);
                let spotted = enemy.is_some_and(|t| ai.knows(t.id) >= ai::SPOTTED);
                let error_mrad = ai::aim_error_mrad(b, ai.aim_settled_s, ai.stress);
                (enemy, spotted, b.reaction_s * time_factor, error_mrad)
            }
        };
        // Transitions.
        if let Some(t) = enemy {
            brain.last_seen = Some(chest(t, self.posture(t.id)));
            brain.state = match brain.state {
                BrainState::Alert { target, wait_s } if target == t.id => {
                    let left = wait_s - DT;
                    if left > 0.0 {
                        BrainState::Alert {
                            target: t.id,
                            wait_s: left,
                        }
                    } else if spotted {
                        BrainState::Engage { target: t.id }
                    } else {
                        BrainState::Alert {
                            target: t.id,
                            wait_s: 0.0,
                        }
                    }
                }
                BrainState::Engage { .. } if spotted => BrainState::Engage { target: t.id },
                BrainState::Engage { .. } => BrainState::Alert {
                    target: t.id,
                    wait_s: 0.0,
                },
                _ if reaction_s <= 0.0 && spotted => BrainState::Engage { target: t.id },
                _ => BrainState::Alert {
                    target: t.id,
                    wait_s: reaction_s,
                },
            };
        } else {
            let lost = matches!(
                brain.state,
                BrainState::Alert { .. } | BrainState::Engage { .. }
            );
            let point = if lost {
                Some(brain.last_seen.unwrap_or(self.me.position))
            } else {
                self.heard
            };
            if let Some(at @ [x, _, z]) = point {
                // Hidden in vegetation, it stays hidden: a shot it hears, or an enemy it still
                // knows without seeing it, does not draw it out of the leaves. What it knew
                // fades over `calm_s`; once it knows no enemy out of sight, it searches as
                // anyone does.
                let hidden = brain.ai.as_ref().is_some_and(|ai| {
                    ai.cover.is_some_and(|c| c.concealed()) && (!lost || ai.knows_unseen())
                });
                if hidden {
                    // Its reaction time over, it has reacted: from here on it is engaging
                    // what it knows, from the leaves.
                    if let BrainState::Alert { target, wait_s } = brain.state
                        && wait_s <= 0.0
                        && brain.ai.as_ref().is_some_and(|ai| ai.knows(target) > 0.0)
                    {
                        brain.state = BrainState::Engage { target };
                    }
                } else if patrol::on_the_route(brain.ai.is_some(), b.mode, brain.state) {
                    // A patrol with the numbers hears a shot as a wary patrol, not as a
                    // search: it remembers where, and stands to look ([`crate::patrol`]).
                    if let Some(ai) = brain.ai.as_mut() {
                        ai.patrol.hears(b, at);
                    }
                } else if lost && patrol::of_a_route(brain.ai.is_some(), b.mode) {
                    // A patrol with the numbers that lost an enemy it saw: alert, it leaves
                    // its route to search where it last knew it, once per place; wary or
                    // back from there already, it returns to its route, looking.
                    if let Some(ai) = brain.ai.as_mut() {
                        let alert = ai.patrol.mode(ai, b) == patrol::PatrolMode::Alert;
                        if alert && let Some([x, _, z]) = ai.patrol.leaves(ai) {
                            brain.state = BrainState::Search {
                                point: [x, z],
                                left_s: b.search_s,
                            };
                            ai.patrol.searched = Some([x, 0.0, z]);
                            ai.patrol.pause_s = 0.0;
                        } else {
                            brain.state = BrainState::Return;
                        }
                    }
                } else {
                    brain.state = BrainState::Search {
                        point: [x, z],
                        left_s: b.search_s,
                    };
                }
            } else if let BrainState::Search { point, left_s } = brain.state {
                let left = left_s - DT;
                brain.state = if left <= 0.0 {
                    BrainState::Return
                } else {
                    BrainState::Search {
                        point,
                        left_s: left,
                    }
                };
            }
        }
        // What it knows and feels follows from this tick: its aim settles on the enemy it keeps
        // reacting to (a lost one starts it over) and its alertness from its knowledge, its
        // stress, a shot heard and its state. Before the input, which may end a return.
        let mut patrol_wary = false;
        if let Some(ai) = brain.ai.as_mut() {
            match enemy {
                Some(t) if ai.aim_target == Some(t.id) => {
                    ai.aim_settled_s = (ai.aim_settled_s + DT).min(BEHAVIOUR_TIME_MAX_S);
                }
                other => {
                    ai.aim_target = other.map(|t| t.id);
                    ai.aim_settled_s = 0.0;
                }
            }
            ai.alertness = ai::alertness_of(
                ai.best_known(),
                ai.stress,
                self.heard.is_some() || ai.patrol.noise.is_some(),
                brain.state,
                b.alertness,
            );
            // A patrol on its route with the numbers: its mode from its alertness
            // ([`patrol`]). Alert, it leaves the route for the last place it knew an enemy or
            // heard a shot, once per place; wary, it walks slowly and pauses at the corners.
            if patrol::on_the_route(true, b.mode, brain.state) {
                let mode = ai.patrol.mode(ai, b);
                patrol_wary = mode == patrol::PatrolMode::Wary;
                if mode == patrol::PatrolMode::Alert {
                    match ai.patrol.leaves(ai) {
                        Some([x, _, z]) => {
                            brain.state = BrainState::Search {
                                point: [x, z],
                                left_s: b.search_s,
                            };
                            ai.patrol.searched = Some([x, 0.0, z]);
                            ai.patrol.pause_s = 0.0;
                        }
                        None => patrol_wary = true,
                    }
                }
                ai.patrol.tick(mode == patrol::PatrolMode::Calm);
            }
        }
        // A member of a team ([`crate::teams`]): out of contact a follower keeps its place in
        // the file behind the leader; in contact the team's overwatch says whether its half
        // moves (and whether the whole team is still taking cover).
        let team = self.team();
        let contact = team.as_ref().is_some_and(|t| t.mind.overwatch.in_contact());
        let follow = match &team {
            Some(t)
                if !contact
                    && t.rank > 0
                    && enemy.is_none()
                    && !matches!(
                        brain.state,
                        BrainState::Alert { .. } | BrainState::Engage { .. }
                    ) =>
            {
                self.world
                    .entity(t.view.leader)
                    .map(|leader| self.formation_point(t.view, t.rank, leader))
            }
            _ => None,
        };
        let overwatch = contact && team.is_some();
        // Fighting from cover on its own: in a fight, with a threat known, for a behaviour
        // that sets `cover_search_m`, while its team is not in contact (then it does what its
        // half does). Otherwise the input of the state.
        let from_cover =
            if brain.ai.is_some() && b.cover_search_m > 0.0 && fighting(brain.state) && !contact {
                self.take_cover(
                    brain,
                    enemy,
                    error_mrad,
                    time_factor,
                    steer.as_deref_mut(),
                    &mut wanted,
                )
            } else {
                if let Some(ai) = brain.ai.as_mut()
                    && !contact
                {
                    ai.cover = None;
                    ai.cover_eval_in = 0;
                }
                None
            };
        let (input, gives_way, closes_on, link) = if let Some(to) = follow {
            let far = horizontal(self.me.position, to);
            if far.is_finite() && far > ARRIVE_M {
                walking(
                    self.head_for(to, far > FOLLOW_RUN_M, steer, &mut wanted),
                    None,
                )
            } else {
                (self.stand(self.me.rotation_y_deg), false, None, None)
            }
        } else if overwatch {
            let (input, steering) =
                self.overwatch(brain, enemy, error_mrad, time_factor, steer, &mut wanted);
            (input, steering, None, None)
        } else {
            match from_cover {
                Some(covered) => (covered.0, covered.1, None, None),
                None => match brain.state {
                    BrainState::Alert { .. } => match enemy {
                        Some(t) => (self.aim(t, false, error_mrad), false, None, None),
                        None => (self.stand(self.me.rotation_y_deg), false, None, None),
                    },
                    BrainState::Engage { .. } => match enemy {
                        // In range, unless it is on a link: a character on a ladder or a vault
                        // goes on with it to the landing.
                        Some(t)
                            if horizontal(self.me.position, t.position) <= b.engage_range_m
                                && !steer.as_ref().is_some_and(|s| s.crossing().is_some()) =>
                        {
                            (self.aim(t, true, error_mrad), false, None, None)
                        }
                        Some(t) => walking(
                            self.head_for(t.position, true, steer, &mut wanted),
                            Some(t.id),
                        ),
                        None => (self.stand(self.me.rotation_y_deg), false, None, None),
                    },
                    BrainState::Search { point: [x, z], .. } => {
                        let to = [x, self.me.position[1], z];
                        if horizontal(self.me.position, to) > ARRIVE_M {
                            walking(self.head_for(to, true, steer, &mut wanted), None)
                        } else {
                            (
                                self.stand(wrap_deg(
                                    self.me.rotation_y_deg + SEARCH_TURN_DEG_PER_S * DT,
                                )),
                                false,
                                None,
                                None,
                            )
                        }
                    }
                    BrainState::Return => {
                        let home = self.home(brain);
                        if horizontal(self.me.position, home) > ARRIVE_M {
                            walking(self.head_for(home, false, steer, &mut wanted), None)
                        } else {
                            brain.state = BrainState::base(b.mode);
                            (self.stand(self.me.rotation_y_deg), false, None, None)
                        }
                    }
                    BrainState::Patrol => {
                        // Wary, it stands at a corner (or on hearing a shot) and looks
                        // towards what it noticed; it walks on slowly when it does not.
                        if let Some(look) = self.patrol_pause(brain, patrol_wary) {
                            let yaw = look.unwrap_or(self.me.rotation_y_deg);
                            (self.stand(yaw), false, None, None)
                        } else {
                            // A patrol that walks its route over the mesh gives way too
                            // ([`avoid`]).
                            if let Some(walk) = walk.filter(|w| w.is_for(&b.route)) {
                                let mut decision = self.follow(brain, walk);
                                if patrol_wary && decision.link.is_none() {
                                    patrol::slow(&mut decision.input, b);
                                }
                                return decision;
                            }
                            let mut target = self.home(brain);
                            if horizontal(self.me.position, target) <= ARRIVE_M
                                && !b.route.is_empty()
                            {
                                brain.waypoint = (brain.waypoint + 1) % b.route.len();
                                target = self.home(brain);
                            }
                            let mut input = self.go(target, false);
                            if patrol_wary {
                                patrol::slow(&mut input, b);
                            }
                            (input, false, None, None)
                        }
                    }
                    BrainState::Guard => {
                        if horizontal(self.me.position, brain.post) > ARRIVE_M {
                            (self.go(brain.post, false), false, None, None)
                        } else {
                            (self.stand(brain.post_yaw_deg), false, None, None)
                        }
                    }
                    BrainState::Idle => (self.stand(self.me.rotation_y_deg), false, None, None),
                },
            }
        };
        Decision {
            input,
            wanted,
            gives_way,
            closes_on,
            link,
        }
    }
}

/// Whether a state is part of a fight, as far as cover goes: alert on an enemy, engaging it,
/// or searching for one it lost from view (which is what it does while hidden).
fn fighting(state: BrainState) -> bool {
    matches!(
        state,
        BrainState::Alert { .. } | BrainState::Engage { .. } | BrainState::Search { .. }
    )
}

/// What one decision came to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Decision {
    /// The input it writes.
    pub input: Input,
    /// The goal the engine is asked for a way to over the mesh ([`crate::steer`]): the
    /// behaviour asks for the mesh, is on its way to it, and has no way for it.
    pub wanted: Option<[f64; 3]>,
    /// Whether the character gives way to other characters this tick ([`crate::avoid`]): it
    /// walks over the mesh towards something, a patrol's next corner or what moves, and is
    /// not crossing a link.
    pub gives_way: bool,
    /// The enemy it closes on this tick, when it is: one it does not give way to.
    pub closes_on: Option<EntityId>,
    /// The link the input crosses this tick, when it does ([`Mind::cross`]).
    pub link: Option<LinkStart>,
}

/// A route or a way with links on it, for the crossing they share ([`Mind::crossing`]).
trait Linker {
    /// The link being crossed, while the character is between its start and its landing.
    fn crossing(&self) -> Option<Crossing>;
    /// The link that starts at corner `index`, if any.
    fn link_at(&self, index: usize) -> Option<LinkStart>;
    /// The corner `index` of the route or way.
    fn corner_at(&self, index: usize) -> Option<[f64; 2]>;
    /// How many corners the stretch being walked (the way) has.
    fn corners_len(&self) -> usize;
    /// The link is crossed: the character is past its landing.
    fn crossed(&mut self);
    /// The corner was reached: the next one is the one to walk to.
    fn advance(&mut self);
    /// Blocks the route or way with `reason` (a link that was not crossed in time).
    fn block_with(&mut self, reason: String);
}

impl Linker for Walk {
    fn crossing(&self) -> Option<Crossing> {
        self.crossing()
    }
    fn link_at(&self, index: usize) -> Option<LinkStart> {
        self.link_at(index)
    }
    fn corner_at(&self, index: usize) -> Option<[f64; 2]> {
        self.current().corners.get(index).copied()
    }
    fn corners_len(&self) -> usize {
        self.current().corners.len()
    }
    fn crossed(&mut self) {
        self.crossed();
    }
    fn advance(&mut self) {
        Walk::advance(self);
    }
    fn block_with(&mut self, reason: String) {
        self.block_with(reason);
    }
}

impl Linker for Steer {
    fn crossing(&self) -> Option<Crossing> {
        self.crossing()
    }
    fn link_at(&self, index: usize) -> Option<LinkStart> {
        self.link_at(index)
    }
    fn corner_at(&self, index: usize) -> Option<[f64; 2]> {
        self.corners.get(index).copied()
    }
    fn corners_len(&self) -> usize {
        self.corners.len()
    }
    fn crossed(&mut self) {
        self.crossed();
    }
    fn advance(&mut self) {
        Steer::advance(self);
    }
    fn block_with(&mut self, reason: String) {
        self.block_with(reason);
    }
}

/// The distance between two places, heights included.
fn distance3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// A character's chest where its posture puts it (its position without a character
/// component).
pub(crate) fn chest(e: &Entity, posture: Posture) -> [f64; 3] {
    match e.character() {
        Some(c) => posture.chest(e.position, e.rotation_y_deg, c),
        None => e.position,
    }
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}
