//! Teams that act together (`docs/design/ai.md`, *Teams*): what the simulation makes of a
//! `team` component each tick, before the behaviours decide.
//!
//! A team is the entity that carries the component ([`TeamView`]). Its members that can act
//! ([`gamecraft_world::Team::live`]: there, characters with a behaviour, not down) are ranked
//! by id; who leads is derived ([`gamecraft_world::Team::leader_now`]): the leader named while
//! it acts, else the next member by id. A member an agent took over acts on its input and
//! still counts: a squad follows a player who leads it. Everything here is in id order, `f64`
//! and without a random number.
//!
//! - **Shared knowledge** ([`share`]): what a member with the skill numbers knows of an enemy
//!   it has known for `share_delay_s` is told to every other member that decides, at
//!   `knowledge * (1 - share_loss)`, with where the member last knew the enemy; the member
//!   told keeps the better of its own and the told knowledge, and remembers who told it
//!   ([`crate::ai::Knowledge::from`]). A member that is down or taken over tells nothing; an
//!   enemy that is down or gone is not told about. Told knowledge raises no state: it is a
//!   threat a cover is weighed against, it makes the member `aware`, and the team is in
//!   contact.
//! - **Contact and the bounding overwatch** ([`overwatch`]): a team is in contact while any
//!   member that decides reacts to an enemy (alert, engaging or searching for one it lost) or
//!   knows one well enough to react to it, seen or told.
//!   On contact the team first **takes cover** ([`Overwatch::TakeCover`]: every member with
//!   `cover_search_m` goes to a cover), until all are down behind one (a member still
//!   reacting has not) or [`TAKE_COVER_MAX_S`] passed; then it **bounds**
//!   ([`Overwatch::Bound`]): the members by id alternate between two halves, and each step of
//!   `bound_s` one half moves from cover to cover towards the threat, hiding and peeking at
//!   each, while the other holds its cover and fires from its peeks. The next cover of a
//!   bound is ranked by what bounding needs, and the cover query is asked for the covers
//!   that lie towards the threat ([`crate::cover::CoverAsk::towards`], 2026-12-07): by score
//!   alone the nearest covers took the budget, and a row of cover ahead was never checked,
//!   so a team could not bound through two rows. A cover to bound to is a place behind a
//!   solid or one the relief of the terrain hides
//!   ([`crate::cover::CoverPoint::hidden_by_the_relief`], 2026-12-11): where no solid is in
//!   reach the team bounds along the relief, from fold to fold (a bound along it closes on
//!   the threat by half the length of its way at least: by progress alone the team shuttled
//!   along the last fold), and a member without dead ground ahead holds behind the cover it
//!   has. Nobody fires while a team mate crosses its
//!   line of fire ([`HOLD_FIRE_ANGLE_DEG`]). The behaviours make the inputs (`behaviour.rs`,
//!   *Teams*).
//!
//! - **Contact as an event** ([`Contacts::report`], 2026-12-08): the tick a team, or a
//!   behaviour on its own, first reacts to an enemy ([`in_contact`]) is said once as a
//!   `contact` event, naming the member that first knew the enemy, the enemy and where it
//!   last knew it; once nobody knows any enemy at all for [`CONTACT_LOST_S`], that is said
//!   once as `contact_lost`. A contact that returns within the time is the same contact.
//!   What is kept to say it is a report of the state, never a decision: it is in no hash.
//! - **Reporting what was seen** ([`crate::reports`], 2026-12-11): the tick a member first
//!   sees, by its own eyes, an enemy it has noticed that nobody of its team reported in this
//!   contact, it says once what it sees as a `report` event: who, which enemy and where, how
//!   many, the bearing and the distance, and the named zone the enemy stands in. Each enemy
//!   is reported once a contact (kept beside the contact's own report, in no hash); a lost
//!   contact arms the reports again. And the contact is **reported again when it changed**:
//!   an enemy that moved, a count that differs, an enemy down, at most once every
//!   `report_every_s` of the team ([`crate::reports`], *Reported again*).
//! - **A leader that waits** ([`waiting`], 2026-12-08): out of contact, a follower further
//!   than [`WAIT_FOR_M`] behind its place, counted along the leader's facing, has the leader
//!   stand until it is within [`WAIT_UNTIL_M`] of it again, for at most [`WAIT_MAX_S`]: a
//!   member that cannot reach never freezes the team. `team.inspect` says `waiting_for`.
//! - **Formations** ([`place`], 2026-12-08): where a follower's place lies, by the team's
//!   `formation`: a file (each behind the one in front), a wedge or a line abreast.
//!
//! All of it is simulation state, in the hash under [`HASH_MARK_TEAMS`] only while a team has
//! a member that acts: a world without teams hashes as it did. What a leader waits for is in
//! that mark only while it waits.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::{StateHasher, yaw_forward};
use gamecraft_world::{BehaviourMode, Entity, EntityId, Formation, Team, World};
use serde::Serialize;

use crate::ai::{CoverPhase, Knowledge};
use crate::behaviour::{Brain, BrainState};
use crate::events::EventKind;
use crate::{DT, TICK_HZ};

/// Marks what the teams know and do in the state hash (only while any has a member).
pub const HASH_MARK_TEAMS: u64 = 0x7EA4_5A47_5151_50A1;
/// Seconds a team takes cover before its bounds start, whoever is still on the way: the
/// cover cycle's own limit ([`crate::ai::COVER_MOVE_MAX_S`]).
pub const TAKE_COVER_MAX_S: f64 = crate::ai::COVER_MOVE_MAX_S;
/// The protection a cover must give to be the next cover of a bound: half the threats it
/// knows blocked.
pub const BOUND_MIN_PROTECTION: f64 = 0.5;
/// How far the next cover of a bound lies at least from where a team mate stands or is
/// going: a cover is for one (2026-12-07).
pub const BOUND_FRIEND_M: f64 = 2.0;
/// The step in which the progress of the next cover of a bound is counted, metres on towards
/// the threat: of the covers that gain as much (one step), the one with the shorter way is
/// taken, since the length of the way is the exposure of a bound. Without it a diagonal bound
/// of 15 m beat one straight ahead of 10 m by three decimetres of progress, and a team closed
/// in on the place an enemy was seen at (2026-12-07).
pub const BOUND_BAND_M: f64 = 2.0;
/// How far behind the centre of the solid that protects it the next cover of a bound lies at
/// least, as the threat sees it (2026-12-07): a point beside the end of a wall is sheltered
/// by it, but is no place of the row, and one on the enemy's side is sheltered only by the
/// row beyond.
pub const BOUND_BEHIND_M: f64 = 0.5;
/// Nobody of a team fires while a team mate is within this angle of its line to the target,
/// and nearer along that line than the target (2026-12-07): a holder whose friend bounds
/// across its line holds its fire until the friend is past.
pub const HOLD_FIRE_ANGLE_DEG: f64 = 5.0;
/// ... or within this distance of that line, however near the friend is (a body is wider
/// than the cone of [`HOLD_FIRE_ANGLE_DEG`] at a few metres; its eyes are judged too: a round
/// passes over the chest of a crouching friend and reaches its head).
pub const HOLD_FIRE_CLEARANCE_M: f64 = 0.5;
/// ... or whose chest is within this distance of the shooter's bore at all, beside or just
/// ahead of it: there its arms and what it holds reach the line of any shot (two soldiers
/// that share a point stand this close).
pub const HOLD_FIRE_BESIDE_M: f64 = 1.0;
/// Seconds after nobody of a team, or of a behaviour on its own, knows any enemy at all
/// before the simulation says the contact is lost ([`EventKind::ContactLost`]; 2026-12-08):
/// what is known of an enemy fades over `calm_s` before that, and a knowledge that comes back
/// within the time is one contact. Long enough that a peek at a cover, a bound and a search
/// for what was lost are one fight; the engine's constant, so no world's file or hash moves.
pub const CONTACT_LOST_S: f64 = 10.0;
/// How far behind its place in the formation a follower must be, metres, for its leader to
/// wait for it out of contact ([`waiting`]; 2026-12-08), counted along the leader's facing:
/// a follower beside its place is not behind. A leader walks a metre and a half a second and
/// a follower that keeps up runs five, so a follower more than this behind is one that a
/// wall, a door or a fight held up, not one that stops a moment to look.
pub const WAIT_FOR_M: f64 = 15.0;
/// The leader that waits goes on once the follower is within this distance of its place,
/// metres ([`WAIT_FOR_M`]). A follower this close keeps up from here on.
pub const WAIT_UNTIL_M: f64 = 5.0;
/// How long a leader waits for a follower at most, seconds ([`waiting`]): then it goes on,
/// and waits for that follower no more until it has been near its place once.
pub const WAIT_MAX_S: f64 = 30.0;
/// How far back each pair of a wedge lies behind the pair before it, as a share of the
/// team's `spacing_m` ([`offsets`]): a wedge of 45 degrees.
pub const WEDGE_BACK_SHARE: f64 = 1.0;
/// How far out to either side each pair of a wedge lies from the pair before it, as a share
/// of the `spacing_m` ([`offsets`]).
pub const WEDGE_SIDE_SHARE: f64 = 1.0;
/// How far out to either side each pair of a line abreast lies from the pair before it, as a
/// share of the `spacing_m` ([`offsets`]).
pub const LINE_SIDE_SHARE: f64 = 1.0;

/// A time in whole ticks, rounded: how long a rule of the teams counts.
fn ticks_of(seconds: f64) -> u64 {
    let ticks = (seconds * f64::from(TICK_HZ)).round();
    if ticks.is_finite() && ticks >= 1.0 {
        ticks as u64
    } else {
        0
    }
}

/// A team as the simulation sees it this tick: its data, the members that act (by id) and
/// who leads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TeamView {
    /// The entity that carries the component.
    pub id: EntityId,
    /// Who leads ([`Team::leader_now`]).
    pub leader: EntityId,
    /// The members that act, by id.
    pub members: Vec<EntityId>,
    pub spacing_m: f64,
    pub share_loss: f64,
    pub bound_s: f64,
    /// `share_delay_s` in ticks, rounded: a member tells what it has known this long.
    pub delay_ticks: u64,
    /// The shape the followers keep out of contact.
    pub formation: Formation,
}

impl TeamView {
    /// The place of `id` among the members that act, by id: the half is its parity.
    pub fn index_of(&self, id: EntityId) -> Option<usize> {
        self.members.iter().position(|&m| m == id)
    }

    /// The place of `id` in the file behind the leader: 0 for the leader, 1 for the first
    /// follower by id, and so on; `None` for one that is no member.
    pub fn rank_of(&self, id: EntityId) -> Option<usize> {
        if self.leader == id {
            return Some(0);
        }
        self.members
            .iter()
            .filter(|&&m| m != self.leader)
            .position(|&m| m == id)
            .map(|at| at + 1)
    }
}

/// Every team of `world` with a member that acts, by the id of its entity.
pub(crate) fn views(world: &World, team_entities: &[EntityId]) -> Vec<TeamView> {
    let mut views: Vec<TeamView> = team_entities
        .iter()
        .filter_map(|&id| world.entity(id).and_then(|e| e.team().map(|t| (id, t))))
        .filter_map(|(id, t)| {
            let members = t.live(world);
            let leader = t.leader_now(&members)?;
            let delay_ticks = (t.share_delay_s * f64::from(TICK_HZ)).round();
            Some(TeamView {
                id,
                leader,
                members,
                spacing_m: t.spacing_m,
                share_loss: t.share_loss,
                bound_s: t.bound_s,
                delay_ticks: if delay_ticks.is_finite() && delay_ticks >= 0.0 {
                    (delay_ticks as u64).min((u64::MAX as f64) as u64)
                } else {
                    0
                },
                formation: t.formation,
            })
        })
        .collect();
    views.sort_by_key(|v| v.id);
    views
}

/// The follower the leader waits for, and since which tick ([`waiting`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct WaitingFor {
    /// The follower, by id.
    pub who: EntityId,
    /// The tick the leader began to wait.
    pub since: u64,
}

/// How far back and how far out from the leader's line follower `rank` keeps its place (0
/// the leader), metres, by the team's formation: a file has each follower `rank` times the
/// spacing behind the leader; a wedge has the followers in pairs, pair `k` (`k` is
/// `(rank + 1) / 2`) `k` spacings back and as far out; a line abreast has the pairs on the
/// leader's line, as far out. Of a pair the follower with the lower id is on the leader's
/// right.
pub fn offsets(formation: Formation, rank: usize, spacing_m: f64) -> (f64, f64) {
    let spacing = spacing_m.max(0.0);
    match formation {
        Formation::File => (rank as f64 * spacing, 0.0),
        Formation::Wedge => {
            let out = rank.div_ceil(2) as f64 * spacing;
            (
                out * WEDGE_BACK_SHARE,
                side_of(rank) * out * WEDGE_SIDE_SHARE,
            )
        }
        Formation::Line => {
            let out = rank.div_ceil(2) as f64 * spacing;
            (0.0, side_of(rank) * out * LINE_SIDE_SHARE)
        }
    }
}

/// Which side of the leader's line the follower of `rank` keeps its place on: the lower id
/// of a pair (an odd rank) on the right (+1), the higher (an even rank) on the left (-1).
fn side_of(rank: usize) -> f64 {
    if rank % 2 == 1 { 1.0 } else { -1.0 }
}

/// Where follower `rank` of `view` keeps its place, by the team's formation ([`offsets`]):
/// behind the leader at `at` the way it faces (`yaw_deg`), out to a side, on its height.
pub(crate) fn place(view: &TeamView, rank: usize, at: [f64; 3], yaw_deg: f64) -> [f64; 3] {
    let f = yaw_forward(yaw_deg);
    let (back, side) = offsets(view.formation, rank, view.spacing_m);
    // Right of the facing: the forward turned a quarter clockwise seen from above.
    let (rx, rz) = (-f.z, f.x);
    [
        at[0] - f.x * back + rx * side,
        at[1],
        at[2] - f.z * back + rz * side,
    ]
}

/// How far `member` lies behind `place`, counted along the facing `yaw_deg` of the leader
/// (`yaw_forward`), metres: negative when it is ahead of its place. `None` for a place or a
/// member that is not where a number says (a NaN position is nobody's).
pub(crate) fn behind_m(yaw_deg: f64, place: [f64; 3], member: [f64; 3]) -> Option<f64> {
    let f = yaw_forward(yaw_deg);
    if ![f.x, f.z, place[0], place[2], member[0], member[2]]
        .iter()
        .all(|v| v.is_finite())
    {
        return None;
    }
    let along = f.x * (member[0] - place[0]) + f.z * (member[2] - place[2]);
    Some(-along)
}

/// The bounding overwatch a team is in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Overwatch {
    /// Not in contact: the followers keep their place behind the leader.
    None,
    /// In contact: every member goes to a cover, for `left_s` more seconds at most.
    TakeCover {
        /// Seconds left before the bounds start, whoever is still on the way.
        left_s: f64,
    },
    /// In contact: step `step` (from 0) has `left_s` more seconds; the members whose place
    /// among the acting members has the parity of `step` move, the others hold.
    Bound {
        /// The step, from 0 at the first bound.
        step: u32,
        /// Seconds left in the step.
        left_s: f64,
    },
}

impl Overwatch {
    /// Whether the team is in contact.
    pub fn in_contact(self) -> bool {
        self != Overwatch::None
    }

    /// The half that moves this tick: 0 or 1, and `None` out of contact (or while the whole
    /// team takes cover).
    pub fn moving_half(self) -> Option<u8> {
        match self {
            Overwatch::Bound { step, .. } => Some((step % 2) as u8),
            _ => None,
        }
    }

    /// The seconds left of the phase.
    pub fn left_s(self) -> f64 {
        match self {
            Overwatch::None => 0.0,
            Overwatch::TakeCover { left_s } | Overwatch::Bound { left_s, .. } => left_s,
        }
    }

    fn write_hash(&self, hasher: &mut StateHasher) {
        match self {
            Overwatch::None => hasher.write_u64(0),
            Overwatch::TakeCover { left_s } => {
                hasher.write_u64(1);
                hasher.write_f64(*left_s);
            }
            Overwatch::Bound { step, left_s } => {
                hasher.write_u64(2);
                hasher.write_u64(u64::from(*step));
                hasher.write_f64(*left_s);
            }
        }
    }
}

/// What the simulation keeps of a team between ticks: its overwatch, and the members and
/// leader of the last tick. Kept only while the team has a member that acts.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TeamMind {
    /// The members that acted at the last tick, by id.
    pub members: Vec<EntityId>,
    /// Who led then.
    pub leader: EntityId,
    /// The bounding overwatch.
    pub overwatch: Overwatch,
    /// The follower the leader waits for, out of contact, and since which tick
    /// ([`waiting`]); hashed only while a leader waits.
    pub waiting: Option<WaitingFor>,
    /// The follower the leader stopped waiting for because the time ran out: it is not
    /// waited for again until it has been near its place once ([`waiting`]); hashed only
    /// while set.
    pub gave_up: Option<EntityId>,
}

impl TeamMind {
    pub(crate) fn write_hash(&self, hasher: &mut StateHasher, brains: &BTreeMap<EntityId, Brain>) {
        hasher.write_u64(self.leader.0);
        hasher.write_u64(self.members.len() as u64);
        for m in &self.members {
            hasher.write_u64(m.0);
        }
        self.overwatch.write_hash(hasher);
        // What each member was told, and when it first knew each enemy: not in the AI's own
        // mark, so a behaviour outside a team hashes as it did.
        for m in &self.members {
            let Some(ai) = brains.get(m).and_then(|b| b.ai.as_ref()) else {
                continue;
            };
            hasher.write_u64(m.0);
            hasher.write_u64(ai.knowledge.len() as u64);
            for (enemy, k) in &ai.knowledge {
                hasher.write_u64(enemy.0);
                hasher.write_u64(k.from.map_or(0, |f| f.0));
                hasher.write_u64(k.since);
            }
        }
        // What the leader waits for, only while it does (a world where no leader ever waits
        // hashes as it did).
        if let Some(waiting) = &self.waiting {
            hasher.write_u64(1);
            hasher.write_u64(waiting.who.0);
            hasher.write_u64(waiting.since);
        }
        if let Some(gave_up) = self.gave_up {
            hasher.write_u64(2);
            hasher.write_u64(gave_up.0);
        }
    }
}

/// Whether the member's behaviour is in contact: it reacts to an enemy (alert, engaging, or
/// searching for one it lost) or knows one well enough to react to it, seen or told.
fn in_contact(brain: &Brain) -> bool {
    matches!(
        brain.state,
        BrainState::Alert { .. } | BrainState::Engage { .. } | BrainState::Search { .. }
    ) || brain
        .ai
        .as_ref()
        .is_some_and(|a| a.best_known() >= crate::ai::REACT_KNOWLEDGE)
}

/// What a contact is said of: the enemy `brain` reacts to, else the one it knows best (the
/// lowest id on a tie), and where it last knew the enemy: its knowledge, else where it last
/// saw one, else where the enemy stands, else where the member itself stands. `None` when
/// it names no enemy (a behaviour without the numbers searching for a shot it heard).
fn contact_of(world: &World, member: EntityId, brain: &Brain) -> Option<(EntityId, [f64; 3])> {
    let ai = brain.ai.as_ref();
    let enemy = brain.state.target().or_else(|| {
        ai.and_then(|a| {
            a.knowledge
                .iter()
                .filter(|(_, k)| k.knowledge > 0.0)
                .min_by(|(ea, ka), (eb, kb)| kb.knowledge.total_cmp(&ka.knowledge).then(ea.cmp(eb)))
                .map(|(e, _)| *e)
        })
    })?;
    let finite = |p: [f64; 3]| p.iter().all(|c| c.is_finite());
    let position = ai
        .and_then(|a| a.knowledge.get(&enemy))
        .map(|k| k.last_known)
        .or(brain.last_seen)
        .or_else(|| world.entity(enemy).map(|e| e.position))
        .filter(|p| finite(*p))
        .or_else(|| {
            world
                .entity(member)
                .map(|e| e.position)
                .filter(|p| finite(*p))
        })?;
    Some((enemy, position))
}

/// What is kept to say `contact` and `contact_lost` once each (the module docs): a report
/// of the state, never a decision, so it is in no hash.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContactReport {
    /// The contact was said and not yet said to be lost.
    said: bool,
    /// The tick from which nobody knew any enemy, while that lasts.
    unknown_since: Option<u64>,
    /// The member the contact is said of, the enemy and where it last knew it: whom the
    /// `contact_lost` names.
    entity: EntityId,
    enemy: EntityId,
    position: [f64; 3],
    /// What was said of the contact ([`crate::reports::Said`]): each enemy is reported once
    /// a contact, and again when it moved, a member's count changed or it went down, as the
    /// team's numbers bound it. Kept beside the rest, in no hash.
    reports: crate::reports::Said,
}

impl Default for ContactReport {
    fn default() -> Self {
        ContactReport {
            said: false,
            unknown_since: None,
            entity: EntityId(0),
            enemy: EntityId(0),
            position: [0.0; 3],
            reports: crate::reports::Said::default(),
        }
    }
}

/// Every team with a member that acts (by the id of its entity) and every behaviour on its
/// own (by the character's id): what is kept to say `contact` and `contact_lost` once each.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Contacts {
    teams: BTreeMap<EntityId, ContactReport>,
    lone: BTreeMap<EntityId, ContactReport>,
}

impl Contacts {
    /// For the tests of the hash: makes every contact's last report this tick, so that no
    /// repeat is due, however the contact changes.
    #[cfg(test)]
    pub(crate) fn hush(&mut self, tick: u64) {
        for r in self.teams.values_mut().chain(self.lone.values_mut()) {
            if r.reports.last_tick.is_some() {
                r.reports.last_tick = Some(tick);
            }
        }
    }
}

/// Whether `id` is a behaviour on its own this tick: a character that stands, with a
/// behaviour that decides, in none of the teams.
fn on_its_own(
    id: EntityId,
    world: &World,
    brains: &BTreeMap<EntityId, Brain>,
    taken_over: &BTreeSet<EntityId>,
    in_a_team: &BTreeSet<EntityId>,
) -> bool {
    brains.contains_key(&id)
        && !taken_over.contains(&id)
        && !in_a_team.contains(&id)
        && world
            .entity(id)
            .is_some_and(|e| e.character().is_some() && !e.is_down())
}

impl Contacts {
    /// Says `contact` and `contact_lost` for every team and every behaviour on its own, from
    /// what they knew at the end of the tick before (the module docs, *Contact as an
    /// event*): the teams by the id of their entity, then the others by id. What is kept of
    /// a team without a member that acts, or of a character gone, down or taken over, is
    /// dropped.
    pub(crate) fn report(
        &mut self,
        views: &[TeamView],
        world: &World,
        brains: &BTreeMap<EntityId, Brain>,
        taken_over: &BTreeSet<EntityId>,
        tick: u64,
    ) -> Vec<EventKind> {
        let mut raised = Vec::new();
        let in_a_team: BTreeSet<EntityId> = views
            .iter()
            .flat_map(|v| v.members.iter().copied())
            .collect();
        self.teams.retain(|id, _| views.iter().any(|v| v.id == *id));
        self.lone
            .retain(|id, _| on_its_own(*id, world, brains, taken_over, &in_a_team));
        for view in views {
            let deciding: Vec<EntityId> = view
                .members
                .iter()
                .copied()
                .filter(|m| !taken_over.contains(m))
                .collect();
            let report = self.teams.entry(view.id).or_default();
            episode(
                Some(view.id),
                &deciding,
                world,
                brains,
                report,
                &mut raised,
                tick,
            );
        }
        let alone: Vec<EntityId> = brains
            .keys()
            .copied()
            .filter(|id| on_its_own(*id, world, brains, taken_over, &in_a_team))
            .collect();
        for id in alone {
            let report = self.lone.entry(id).or_default();
            episode(None, &[id], world, brains, report, &mut raised, tick);
        }
        raised
    }
}

/// One contact episode of a team (`team` the entity of its component, `deciding` the members
/// that decide) or of a behaviour on its own (`team` `None`, itself the only member), from
/// what they knew at the end of the tick before: a `contact` is raised the tick one of them
/// first reacts to an enemy and can name it, naming the member that sees the enemy it reacts
/// to (equals: the lower id), else the first that reacts, else the first that knows one;
/// then, while any reacts or knows any enemy at all, whom the episode is about follows the
/// best informed; once none does for [`CONTACT_LOST_S`], a `contact_lost` is raised, naming
/// the member, the enemy and the place it last knew. A contact that returns within the time
/// is the same contact. While the contact lasts, the members say what they see
/// ([`crate::reports::raise`]): the `contact` is said first, the reports after it, and
/// again when the contact changed, by the team's numbers ([`gamecraft_world::ReportRule`];
/// a behaviour on its own by the engine's defaults).
fn episode(
    team: Option<EntityId>,
    deciding: &[EntityId],
    world: &World,
    brains: &BTreeMap<EntityId, Brain>,
    report: &mut ContactReport,
    raised: &mut Vec<EventKind>,
    tick: u64,
) {
    let speaking = crate::reports::Speaking {
        team,
        tick,
        rule: team
            .and_then(|id| world.entity(id))
            .and_then(Entity::team)
            .map_or(gamecraft_world::ReportRule::DEFAULT, Team::report_rule),
    };
    // (member, enemy, where it last knew it, whether the member reacts to an enemy).
    let mut known: Vec<(EntityId, EntityId, [f64; 3], bool)> = Vec::new();
    for &m in deciding {
        let Some(brain) = brains.get(&m) else {
            continue;
        };
        let reacts = in_contact(brain);
        if let Some((enemy, position)) = contact_of(world, m, brain) {
            known.push((m, enemy, position, reacts));
        } else if reacts {
            known.push((m, EntityId(0), [0.0; 3], true));
        }
    }
    let knows = known.iter().any(|k| k.3) || known.iter().any(|k| k.1 != EntityId(0));
    let named = known.iter().find(|k| k.1 != EntityId(0));
    if !report.said {
        if !known.iter().any(|k| k.3) {
            return;
        }
        let sees = |k: &(EntityId, EntityId, [f64; 3], bool)| {
            brains
                .get(&k.0)
                .and_then(|b| b.ai.as_ref())
                .and_then(|a| a.knowledge.get(&k.1))
                .is_some_and(|k| k.seen)
        };
        let first = known
            .iter()
            .find(|k| k.3 && k.1 != EntityId(0) && sees(k))
            .or_else(|| known.iter().find(|k| k.3 && k.1 != EntityId(0)))
            .or(named);
        let Some(&(entity, enemy, position, _)) = first else {
            // One that reacts to an enemy it cannot name (a behaviour without the numbers,
            // searching for one it lost): said when one of them can.
            return;
        };
        raised.push(EventKind::Contact {
            team,
            entity,
            enemy,
            position,
        });
        report.said = true;
        report.unknown_since = None;
        report.entity = entity;
        report.enemy = enemy;
        report.position = position;
        crate::reports::raise(
            &speaking,
            deciding,
            world,
            brains,
            &mut report.reports,
            raised,
        );
        return;
    }
    if let Some(&(entity, enemy, position, _)) =
        known.iter().find(|k| k.3 && k.1 != EntityId(0)).or(named)
    {
        report.unknown_since = None;
        report.entity = entity;
        report.enemy = enemy;
        report.position = position;
    } else if knows {
        report.unknown_since = None;
    } else {
        let since = *report.unknown_since.get_or_insert(tick);
        if tick.saturating_sub(since) >= ticks_of(CONTACT_LOST_S) {
            raised.push(EventKind::ContactLost {
                team,
                entity: report.entity,
                enemy: report.enemy,
                position: report.position,
            });
            *report = ContactReport::default();
        }
        return;
    }
    crate::reports::raise(
        &speaking,
        deciding,
        world,
        brains,
        &mut report.reports,
        raised,
    );
}

/// Has every leader that waits for a follower do so or go on ([`waiting`], the module docs),
/// out of contact only: a follower that decides and falls in behind the leader (not one
/// taken over, not a guard on its post) further than [`WAIT_FOR_M`] behind its place has the
/// leader stand, until it is within [`WAIT_UNTIL_M`] of it, or it is no follower any more,
/// or [`WAIT_MAX_S`] passed; then the leader goes on and waits for that follower no more
/// until it has been near its place once. A leader without a behaviour that decides (a
/// player's, one taken over) waits for nobody.
pub(crate) fn waiting(
    views: &[TeamView],
    world: &World,
    brains: &BTreeMap<EntityId, Brain>,
    taken_over: &BTreeSet<EntityId>,
    minds: &mut BTreeMap<EntityId, TeamMind>,
    tick: u64,
) {
    let max = ticks_of(WAIT_MAX_S);
    for view in views {
        let Some(mind) = minds.get_mut(&view.id) else {
            continue;
        };
        if mind.overwatch.in_contact() {
            mind.waiting = None;
            continue;
        }
        let leader_decides =
            !taken_over.contains(&view.leader) && brains.contains_key(&view.leader);
        let Some(leader) = world.entity(view.leader) else {
            mind.waiting = None;
            continue;
        };
        if !leader_decides {
            mind.waiting = None;
            continue;
        }
        // How far behind its place each follower that falls in lies, the farthest first.
        let mut behind: Vec<(EntityId, f64)> = Vec::new();
        for &m in &view.members {
            if m == view.leader
                || taken_over.contains(&m)
                || !brains.contains_key(&m)
                || !falls_in(world, m)
            {
                continue;
            }
            let (Some(member), Some(rank)) = (world.entity(m), view.rank_of(m)) else {
                continue;
            };
            if let Some(far) = behind_m(
                leader.rotation_y_deg,
                place(view, rank, leader.position, leader.rotation_y_deg),
                member.position,
            ) {
                behind.push((m, far));
            }
        }
        behind.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        // Near its place, or no follower that falls in any more.
        let caught_up = |id: EntityId| {
            behind
                .iter()
                .find(|(m, _)| *m == id)
                .is_none_or(|(_, far)| *far <= WAIT_UNTIL_M)
        };
        if mind.gave_up.is_some_and(caught_up) {
            mind.gave_up = None;
        }
        if let Some(waiting) = mind.waiting {
            if caught_up(waiting.who) {
                mind.waiting = None;
            } else if tick.saturating_sub(waiting.since) >= max {
                mind.gave_up = Some(waiting.who);
                mind.waiting = None;
            }
        }
        if mind.waiting.is_none()
            && let Some(&(who, far)) = behind.first()
            && far > WAIT_FOR_M
            && mind.gave_up != Some(who)
        {
            mind.waiting = Some(WaitingFor { who, since: tick });
        }
    }
}

/// Whether `id` is a follower that falls in behind its leader when the team forms up: it has
/// a behaviour whose mode is not `guard` (a guard keeps its post, 2026-12-06).
fn falls_in(world: &World, id: EntityId) -> bool {
    world
        .entity(id)
        .and_then(Entity::behaviour)
        .is_some_and(|b| b.mode != BehaviourMode::Guard)
}

/// Tells every team what its members know ([`share`], the module docs). A member an agent
/// took over (`taken_over`) tells nothing and is told nothing: its behaviour does not decide.
pub(crate) fn share(
    views: &[TeamView],
    world: &World,
    brains: &mut BTreeMap<EntityId, Brain>,
    taken_over: &BTreeSet<EntityId>,
    tick: u64,
) {
    for view in views {
        // The best telling per enemy: (told, who tells, where it last knew it).
        let mut best: BTreeMap<EntityId, (f64, EntityId, [f64; 3])> = BTreeMap::new();
        for &a in &view.members {
            if taken_over.contains(&a) {
                continue;
            }
            let Some(ai) = brains.get(&a).and_then(|b| b.ai.as_ref()) else {
                continue;
            };
            for (enemy, k) in &ai.knowledge {
                if k.knowledge <= 0.0 || view.members.contains(enemy) {
                    continue;
                }
                if tick.saturating_sub(k.since) < view.delay_ticks {
                    continue;
                }
                if !world
                    .entity(*enemy)
                    .is_some_and(|e| e.character().is_some() && !e.is_down())
                {
                    continue;
                }
                let told = k.knowledge * (1.0 - view.share_loss);
                if !(told.is_finite() && told > 0.0) {
                    continue;
                }
                let better = best
                    .get(enemy)
                    .is_none_or(|(v, from, _)| told > *v || (told == *v && a < *from));
                if better {
                    best.insert(*enemy, (told, a, k.last_known));
                }
            }
        }
        if best.is_empty() {
            continue;
        }
        let tells: Vec<(EntityId, f64, EntityId, [f64; 3])> = best
            .into_iter()
            .map(|(enemy, (told, from, at))| (enemy, told, from, at))
            .collect();
        for &b in &view.members {
            if taken_over.contains(&b) {
                continue;
            }
            let Some(ai) = brains.get_mut(&b).and_then(|br| br.ai.as_mut()) else {
                continue;
            };
            for &(enemy, told, from, at) in &tells {
                if from == b {
                    continue;
                }
                match ai.knowledge.get_mut(&enemy) {
                    Some(k) if k.knowledge >= told => {}
                    Some(k) => {
                        k.knowledge = told;
                        k.last_known = at;
                        k.from = Some(from);
                    }
                    None => {
                        ai.knowledge
                            .insert(enemy, Knowledge::told(told, at, tick, from));
                    }
                }
            }
            crate::ai::cap_known(&mut ai.knowledge);
        }
    }
}

/// Moves every team's overwatch on by a tick (the module docs): a team in contact takes
/// cover, then bounds; out of contact it has no overwatch. What is kept of a team that has no
/// member that acts any more is dropped.
pub(crate) fn overwatch(
    views: &[TeamView],
    world: &World,
    brains: &BTreeMap<EntityId, Brain>,
    taken_over: &BTreeSet<EntityId>,
    minds: &mut BTreeMap<EntityId, TeamMind>,
) {
    minds.retain(|id, _| views.iter().any(|v| v.id == *id));
    for view in views {
        let deciding: Vec<EntityId> = view
            .members
            .iter()
            .copied()
            .filter(|m| !taken_over.contains(m))
            .collect();
        let contact = deciding
            .iter()
            .any(|m| brains.get(m).is_some_and(in_contact));
        let mind = minds.entry(view.id).or_insert(TeamMind {
            members: view.members.clone(),
            leader: view.leader,
            overwatch: Overwatch::None,
            waiting: None,
            gave_up: None,
        });
        mind.members.clone_from(&view.members);
        mind.leader = view.leader;
        mind.overwatch = match mind.overwatch {
            Overwatch::None if contact => Overwatch::TakeCover {
                left_s: TAKE_COVER_MAX_S,
            },
            Overwatch::None => Overwatch::None,
            Overwatch::TakeCover { .. } if !contact => Overwatch::None,
            Overwatch::TakeCover { left_s } => {
                let left = left_s - DT;
                if deciding.iter().all(|m| settled_member(world, brains, m)) || left <= 0.0 {
                    Overwatch::Bound {
                        step: 0,
                        left_s: view.bound_s,
                    }
                } else {
                    Overwatch::TakeCover { left_s: left }
                }
            }
            Overwatch::Bound { .. } if !contact => Overwatch::None,
            Overwatch::Bound { step, left_s } => {
                let left = left_s - DT;
                if left <= 0.0 {
                    Overwatch::Bound {
                        step: step.saturating_add(1),
                        left_s: view.bound_s,
                    }
                } else {
                    Overwatch::Bound { step, left_s: left }
                }
            }
        };
    }
}

/// Whether a member that decides has the cover it will hold, or needs none: no
/// `cover_search_m`, or at a cover and down behind it or at its peek, or it asked and
/// nothing protects. One that knows no enemy yet is not settled: it is told in a moment.
fn settled_member(world: &World, brains: &BTreeMap<EntityId, Brain>, m: &EntityId) -> bool {
    let Some(brain) = brains.get(m) else {
        return true;
    };
    let Some(ai) = brain.ai.as_ref() else {
        return true;
    };
    let cover_search_m = world
        .entity(*m)
        .and_then(Entity::behaviour)
        .map_or(0.0, |b| b.cover_search_m);
    if cover_search_m <= 0.0 {
        return true;
    }
    // It knows no enemy yet: the team is in contact, so it is told in a moment and takes
    // cover then (2026-12-07; before it counted as settled in the open, and the bounds began
    // with it standing there).
    if ai.threats(|_| 0.0).is_empty() {
        return false;
    }
    // Still reacting to what it saw: it takes cover once it engages.
    if matches!(brain.state, BrainState::Alert { .. }) {
        return false;
    }
    match ai.cover {
        Some(c) => matches!(c.phase, CoverPhase::Hide { .. } | CoverPhase::Peek { .. }),
        None => ai.cover_eval_in > 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overwatch_takes_cover_then_bounds_in_steps() {
        let o = Overwatch::None;
        assert!(!o.in_contact());
        assert_eq!(o.moving_half(), None);
        assert_eq!(o.left_s(), 0.0);
        let o = Overwatch::Bound {
            step: 3,
            left_s: 4.5,
        };
        assert!(o.in_contact());
        assert_eq!(o.moving_half(), Some(1));
        assert_eq!(o.left_s(), 4.5);
        assert_eq!(
            Overwatch::Bound {
                step: 0,
                left_s: 1.0
            }
            .moving_half(),
            Some(0)
        );
        assert_eq!(
            Overwatch::TakeCover { left_s: 2.0 }.moving_half(),
            None,
            "the whole team takes cover"
        );
        assert!(Overwatch::TakeCover { left_s: 2.0 }.in_contact());
    }

    #[test]
    fn the_formations_put_each_follower_at_its_place() {
        // A file: each follower a spacing behind the one in front, on the leader's line.
        assert_eq!(offsets(Formation::File, 0, 3.0), (0.0, 0.0));
        assert_eq!(offsets(Formation::File, 1, 3.0), (3.0, 0.0));
        assert_eq!(offsets(Formation::File, 3, 3.0), (9.0, 0.0));
        // A wedge: pairs, each a spacing farther back and out; the lower id on the right.
        assert_eq!(offsets(Formation::Wedge, 0, 3.0), (0.0, 0.0));
        assert_eq!(offsets(Formation::Wedge, 1, 3.0), (3.0, 3.0));
        assert_eq!(offsets(Formation::Wedge, 2, 3.0), (3.0, -3.0));
        assert_eq!(offsets(Formation::Wedge, 3, 3.0), (6.0, 6.0));
        assert_eq!(offsets(Formation::Wedge, 4, 3.0), (6.0, -6.0));
        // A line abreast: the pairs on the leader's line, farther out each.
        assert_eq!(offsets(Formation::Line, 1, 3.0), (0.0, 3.0));
        assert_eq!(offsets(Formation::Line, 2, 3.0), (0.0, -3.0));
        assert_eq!(offsets(Formation::Line, 5, 3.0), (0.0, 9.0));
        // The leader at the origin facing north: a wedge's first pair 3 m south of it, the
        // lower id 3 m to the east (its right), the higher 3 m to the west; the leader's own
        // place is where it stands.
        let wedge = TeamView {
            formation: Formation::Wedge,
            id: EntityId(9),
            leader: EntityId(5),
            members: vec![EntityId(5)],
            spacing_m: 3.0,
            share_loss: 0.2,
            bound_s: 20.0,
            delay_ticks: 120,
        };
        let at = |rank| place(&wedge, rank, [0.0, 1.0, 0.0], 0.0);
        assert_eq!(at(1), [3.0, 1.0, 3.0]);
        assert_eq!(at(2), [-3.0, 1.0, 3.0]);
        assert_eq!(at(0), [0.0, 1.0, 0.0]);
        // Facing west (yaw 90): behind is east, its right is north.
        let west = |rank| place(&wedge, rank, [10.0, 1.0, 10.0], 90.0);
        assert_eq!(west(1), [13.0, 1.0, 7.0]);
        assert_eq!(west(2), [13.0, 1.0, 13.0]);
        // Behind its place, counted along the leader's facing: south is behind a leader
        // that faces north, north is ahead; beside it is neither; a NaN is nobody's.
        assert_eq!(
            behind_m(0.0, [0.0, 0.0, -3.0], [0.0, 0.0, 12.0]),
            Some(15.0)
        );
        assert_eq!(behind_m(0.0, [0.0, 0.0, -3.0], [8.0, 0.0, -3.0]), Some(0.0));
        assert_eq!(
            behind_m(0.0, [0.0, 0.0, -3.0], [0.0, 0.0, -5.0]),
            Some(-2.0)
        );
        // Facing west (yaw 90): east is behind.
        assert_eq!(behind_m(90.0, [0.0; 3], [4.0, 0.0, 0.0]), Some(4.0));
        assert_eq!(behind_m(90.0, [0.0; 3], [-4.0, 0.0, 0.0]), Some(-4.0));
        assert_eq!(behind_m(0.0, [f64::NAN, 0.0, 0.0], [0.0, 0.0, 0.0]), None);
        assert_eq!(behind_m(f64::NAN, [0.0; 3], [0.0; 3]), None);
        assert_eq!(ticks_of(CONTACT_LOST_S), 600);
        assert_eq!(ticks_of(WAIT_MAX_S), 1800);
    }

    #[test]
    fn a_member_is_ranked_by_its_place_among_the_members_that_act() {
        let view = TeamView {
            id: EntityId(9),
            leader: EntityId(5),
            members: vec![EntityId(3), EntityId(5), EntityId(8)],
            spacing_m: 3.0,
            share_loss: 0.2,
            bound_s: 20.0,
            delay_ticks: 120,
            formation: Formation::File,
        };
        assert_eq!(view.index_of(EntityId(3)), Some(0));
        assert_eq!(view.index_of(EntityId(8)), Some(2));
        assert_eq!(view.index_of(EntityId(4)), None);
        assert_eq!(view.rank_of(EntityId(5)), Some(0), "the leader");
        assert_eq!(
            view.rank_of(EntityId(3)),
            Some(1),
            "the first follower by id"
        );
        assert_eq!(view.rank_of(EntityId(8)), Some(2));
        assert_eq!(view.rank_of(EntityId(4)), None);
    }
}
