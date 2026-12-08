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
//!   so a team could not bound through two rows. Nobody fires while a team mate crosses its
//!   line of fire ([`HOLD_FIRE_ANGLE_DEG`]). The behaviours make the inputs (`behaviour.rs`,
//!   *Teams*).
//!
//! All of it is simulation state, in the hash under [`HASH_MARK_TEAMS`] only while a team has
//! a member that acts: a world without teams hashes as it did.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::StateHasher;
use gamecraft_world::{Entity, EntityId, World};
use serde::Serialize;

use crate::ai::{CoverPhase, Knowledge};
use crate::behaviour::{Brain, BrainState};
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
            })
        })
        .collect();
    views.sort_by_key(|v| v.id);
    views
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
    fn a_member_is_ranked_by_its_place_among_the_members_that_act() {
        let view = TeamView {
            id: EntityId(9),
            leader: EntityId(5),
            members: vec![EntityId(3), EntityId(5), EntityId(8)],
            spacing_m: 3.0,
            share_loss: 0.2,
            bound_s: 20.0,
            delay_ticks: 120,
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
