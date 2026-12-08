//! A way over the navigation mesh towards what moves, handed to a behaviour that fights,
//! searches or returns (`docs/design/navigation.md`, *Steering towards what moves*).
//!
//! A patrol's route is planned once and walked. An enemy moves, a last known position is
//! another place every time, and the way home starts wherever the character happens to be. So
//! a behaviour that asks for the mesh (`path: "nav"`) and is **steering** (closing on an enemy
//! it sees, going to where it last saw one or heard a shot, walking back to its route or its
//! post) works with a [`Steer`]: the goal it heads for, and the corners of the way to it as
//! the engine planned them from where the character stood.
//!
//! Every tick the behaviour looks at its steer:
//!
//! - A steer for the goal it has now (within [`REPLAN_GOAL_M`] of it) and a way it is still
//!   on (within [`CORRIDOR_M`] of the corners still to walk) is walked, corner after corner
//!   as a patrol walks ([`crate::behaviour::CORNER_M`]); past the last corner the rest is
//!   walked straight.
//! - A steer for another place than the goal (the enemy moved), or a way the character was
//!   pushed off, still takes it as far as the way leads or holds it, and the character is
//!   among [`Sim::wanted`]: the engine plans again, for the goal it has now, from where it
//!   stands (`docs/design/navigation.md`, *Steering towards what moves*). It goes on asking
//!   until a steer for this goal comes.
//! - A steer with no way holds the character where it is and says why, as a patrol does.
//! - Without a steer (none handed yet) the character walks straight to the goal, as a
//!   behaviour without the mesh does: a simulation on its own never gets one.
//!
//! The steer is runtime state of the simulation, like a brain or a walk: in the state hash
//! under its own mark, never in the document. A character that walks a steer **steers** this
//! tick, and gives way to other characters ([`crate::avoid`]).
//!
//! A corner of the way may start an off-mesh link ([`crate::walk`]): the behaviour crosses it
//! as a patrol does, and the steer keeps the crossing ([`Steer::crossing`]) to time it.

use gamecraft_world::{EntityId, WalkStyle};

use crate::walk::{LinkStart, check_links};
use crate::{Sim, SimError, walk::Crossing};

/// The goal moved farther than this from the place its way was planned for, metres: the
/// character asks for a new way.
pub const REPLAN_GOAL_M: f64 = 3.0;
/// The character is farther than this from the corners of its way it still has to walk,
/// metres (pushed aside, or walked off them): it asks for a way from where it stands.
pub const CORRIDOR_M: f64 = 1.0;

/// One way towards a goal: the corners to walk past and why there are none.
#[derive(Clone, Debug, PartialEq)]
pub struct Steer {
    /// Where it leads to: what the way was planned for.
    pub goal: [f64; 3],
    /// The corners `[x, z]` to walk past in order, the first where the character stood when
    /// the way was planned, the last at (or near) the goal.
    pub corners: Vec<[f64; 2]>,
    /// Why there is no way, when the engine found none: the way has no corners then, and
    /// the character holds.
    pub blocked: Option<String>,
    /// The corner to walk to next, into `corners`.
    pub(crate) next: usize,
    /// For each corner, the off-mesh link that starts there, or `None` for a corner that is
    /// walked on from; the corner after a link's start is where it lands. No longer than
    /// `corners`; empty for no links ([`Steer::linked`]).
    pub kinds: Vec<Option<LinkStart>>,
    /// The link being crossed, while the character is between its start and its landing.
    pub(crate) crossing: Option<Crossing>,
    /// What was tried against what held the character back, for this way
    /// ([`crate::held_back`]): empty for a way planned for any other reason.
    pub(crate) chain: crate::held_back::Chain,
}

impl Steer {
    /// A way of `corners` to `goal`, from its first corner; with no corners and a `reason`,
    /// a way that holds the character and says why. [`Sim::set_steer`] checks both.
    pub fn new(goal: [f64; 3], corners: Vec<[f64; 2]>, blocked: Option<String>) -> Steer {
        Steer {
            goal,
            corners,
            blocked,
            next: 0,
            kinds: Vec::new(),
            crossing: None,
            chain: crate::held_back::Chain::default(),
        }
    }

    /// What was tried against what held the character back, for this way
    /// ([`crate::held_back`]): empty until the engine planned a way round a blocker.
    pub fn chain(&self) -> &crate::held_back::Chain {
        &self.chain
    }

    /// A way of `corners` to `goal` where corner `i` starts the link `kinds[i]` (`None` for
    /// a corner that is walked on from); `kinds` may be shorter than `corners`.
    /// [`Sim::set_steer`] checks that a link has a corner to land on.
    pub fn linked(goal: [f64; 3], corners: Vec<[f64; 2]>, kinds: Vec<Option<LinkStart>>) -> Steer {
        Steer {
            kinds,
            crossing: None,
            ..Steer::new(goal, corners, None)
        }
    }

    /// The link that starts at the corner to walk to next, if any.
    pub fn link(&self) -> Option<LinkStart> {
        (self.blocked.is_none())
            .then(|| self.kinds.get(self.next).copied().flatten())
            .flatten()
    }

    /// The link that starts at corner `index`, if any.
    pub fn link_at(&self, index: usize) -> Option<LinkStart> {
        self.kinds.get(index).copied().flatten()
    }

    /// The link the character is crossing, if any.
    pub fn crossing(&self) -> Option<Crossing> {
        self.crossing
    }

    /// Notes that the character reached corner `corner`, the start of a link, in `tick`.
    pub(crate) fn crossing_from(&mut self, corner: usize, tick: u64) {
        self.crossing = Some(Crossing {
            corner,
            since: tick,
        });
    }

    /// The link is crossed: the character is past its landing.
    pub(crate) fn crossed(&mut self) {
        self.crossing = None;
    }

    /// Blocks the way with `reason` (a link that was not crossed in time).
    pub(crate) fn block_with(&mut self, reason: String) {
        self.crossing = None;
        self.blocked = Some(reason);
    }

    /// How many links the way crosses.
    pub fn link_count(&self) -> usize {
        self.kinds.iter().flatten().count()
    }

    /// Whether the steer was planned for `goal`: the goal is within [`REPLAN_GOAL_M`] of
    /// where its way leads.
    pub fn is_for(&self, goal: [f64; 3]) -> bool {
        let (dx, dz) = (goal[0] - self.goal[0], goal[2] - self.goal[2]);
        (dx * dx + dz * dz).sqrt() <= REPLAN_GOAL_M
    }

    /// The corner to walk to next; `None` when the character holds (the way is blocked) or
    /// the corners are walked past.
    pub fn target(&self) -> Option<[f64; 2]> {
        if self.blocked.is_some() {
            return None;
        }
        self.corners.get(self.next).copied()
    }

    /// The corner was reached: the next one is the one to walk to.
    pub fn advance(&mut self) {
        self.next = self.next.saturating_add(1);
    }

    /// The index of the corner to walk to next, into `corners` (past the last one when the
    /// way is walked).
    pub fn corner(&self) -> usize {
        self.next
    }

    /// The corners still to walk from where the character is; the first is the corner it
    /// walks to now.
    pub fn remaining(&self) -> &[[f64; 2]] {
        self.corners.get(self.next..).unwrap_or(&[])
    }

    /// Why the character holds, when the way is blocked.
    pub fn blocked(&self) -> Option<&str> {
        self.blocked.as_deref()
    }

    /// Whether the character at (`x`, `z`) left its way: it is farther than [`CORRIDOR_M`]
    /// from every piece of the line it still has to walk, from the corner it last reached (or
    /// where the way started) through the corners to come.
    pub fn off_the_way(&self, x: f64, z: f64) -> bool {
        let from = self.next.saturating_sub(1);
        let Some(rest) = self.corners.get(from..) else {
            return false;
        };
        let mut nearest = f64::INFINITY;
        for pair in rest.windows(2) {
            if let [a, b] = pair {
                nearest = nearest.min(distance_to_segment([x, z], *a, *b));
            }
        }
        if let Some(&only) = rest.first() {
            nearest = nearest.min(distance_to_segment([x, z], only, only));
        }
        nearest.is_finite() && nearest > CORRIDOR_M
    }
}

/// The horizontal distance from `p` to the segment from `a` to `b`.
fn distance_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let length2 = dx * dx + dz * dz;
    let (px, pz) = (p[0] - a[0], p[1] - a[1]);
    let along = if length2 > 0.0 {
        ((px * dx + pz * dz) / length2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (ex, ez) = (px - dx * along, pz - dz * along);
    (ex * ex + ez * ez).sqrt()
}

impl Sim {
    /// Hands character `id` a way towards a goal over the navigation mesh (the crate docs):
    /// the corners to walk past, the first where it stands and the last at (or near) the
    /// goal; or no corners and the reason there is no way, which holds the character. The
    /// character must be one with a behaviour that asks for the mesh (`path: "nav"`). A steer
    /// handed over before is replaced. The corners are checked: every corner and the goal are
    /// finite, a blocked way has no corner, the reason has at most
    /// [`crate::MAX_WALK_REASON_CHARS`] characters, and there are at most
    /// [`crate::MAX_WALK_CORNERS`] corners. On an error nothing changes.
    pub fn set_steer(&mut self, id: EntityId, steer: Steer) -> Result<(), SimError> {
        self.set_steer_inner(id, steer, crate::held_back::Chain::default())
    }

    /// [`Sim::set_steer`] with the chain of tries against what held the character
    /// ([`Sim::set_steer_chained`]).
    pub(crate) fn set_steer_inner(
        &mut self,
        id: EntityId,
        steer: Steer,
        chain: crate::held_back::Chain,
    ) -> Result<(), SimError> {
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        if entity.character().is_none() {
            return Err(SimError::NotACharacter(id));
        }
        match entity.behaviour() {
            Some(b) if b.path == WalkStyle::Nav => {}
            Some(_) => return Err(SimError::NotSteering(id)),
            None => return Err(SimError::NoBehaviour(id)),
        }
        let bad = |why: String| SimError::BadSteer(why);
        for (axis, v) in steer.goal.iter().enumerate() {
            if !v.is_finite() {
                return Err(bad(format!(
                    "goal[{axis}] is {v}; a goal is a point [x, y, z] of finite metres"
                )));
            }
        }
        if steer.blocked.is_some() && !steer.corners.is_empty() {
            return Err(bad(format!(
                "the way is blocked and still has {} corners",
                steer.corners.len()
            )));
        }
        if steer
            .blocked
            .as_ref()
            .is_some_and(|r| r.len() > crate::MAX_WALK_REASON_CHARS)
        {
            return Err(bad(format!(
                "the reason has more than {} characters",
                crate::MAX_WALK_REASON_CHARS
            )));
        }
        if steer.corners.len() > crate::MAX_WALK_CORNERS {
            return Err(bad(format!(
                "the way has more than {} corners; bring the goal closer",
                crate::MAX_WALK_CORNERS
            )));
        }
        check_links(&steer.kinds, &steer.corners, "the way").map_err(|e| match e {
            SimError::BadWalk(why) => bad(why),
            other => other,
        })?;
        for (i, corner) in steer.corners.iter().enumerate() {
            for (axis, v) in corner.iter().enumerate() {
                if !v.is_finite() {
                    return Err(bad(format!(
                        "corners[{i}][{axis}] is {v}; a corner is a point [x, z] of finite \
                         metres"
                    )));
                }
            }
        }
        let mut steer = steer;
        steer.next = 0;
        steer.chain = chain;
        self.steers.insert(id, steer);
        Ok(())
    }

    /// Forgets the way of character `id`; it walks straight to where it heads from here on,
    /// as a behaviour without a steer does, and asks for a way again. Nothing happens when it
    /// has none.
    pub fn clear_steer(&mut self, id: EntityId) {
        self.steers.remove(&id);
    }

    /// The way of character `id`, `None` when it was handed none (or it was dropped).
    pub fn steer(&self, id: EntityId) -> Option<&Steer> {
        self.steers.get(&id)
    }

    /// Every way handed over, in id order.
    pub fn steers(&self) -> impl Iterator<Item = (EntityId, &Steer)> {
        self.steers.iter().map(|(id, s)| (*id, s))
    }

    /// The ways the behaviours asked for in the last tick, in id order: each character that
    /// steers over the mesh, with the goal it heads for now. A host plans them over the
    /// navigation mesh and hands them over with [`Sim::set_steer`]; a character that gets
    /// none walks straight. Asked again every tick until one comes; empty when nobody steers.
    pub fn wanted(&self) -> impl Iterator<Item = (EntityId, [f64; 3])> + '_ {
        self.wanted.iter().map(|(id, goal)| (*id, *goal))
    }
}

#[cfg(test)]
mod tests {
    use super::{CORRIDOR_M, Steer, distance_to_segment};

    #[test]
    fn the_distance_to_a_segment_is_zero_on_it_and_beside_its_ends() {
        assert_eq!(distance_to_segment([1.0, 1.0], [0.0, 0.0], [4.0, 0.0]), 1.0);
        assert_eq!(
            distance_to_segment([-1.0, 0.0], [0.0, 0.0], [4.0, 0.0]),
            1.0
        );
        assert_eq!(
            distance_to_segment([6.0, -2.0], [0.0, 0.0], [4.0, 0.0]),
            2.0 * 2f64.sqrt()
        );
        assert_eq!(distance_to_segment([3.0, 4.0], [3.0, 4.0], [3.0, 4.0]), 0.0);
    }

    #[test]
    fn a_steer_is_for_a_goal_near_where_it_leads_and_off_its_way_when_pushed_aside() {
        let steer = Steer::new(
            [10.0, 0.0, 0.0],
            vec![[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]],
            None,
        );
        assert!(steer.is_for([12.9, 0.0, 0.0]));
        assert!(!steer.is_for([13.1, 0.0, 0.0]));
        assert!(!steer.off_the_way(2.0, 0.5));
        assert!(steer.off_the_way(2.0, CORRIDOR_M + 0.01));
        // Past the first corner, the line starts there: behind it counts as off the way only
        // sideways.
        let mut walked = steer.clone();
        walked.advance();
        assert_eq!(walked.target(), Some([5.0, 0.0]));
        assert_eq!(walked.remaining(), &[[5.0, 0.0], [10.0, 0.0]][..]);
        assert!(!walked.off_the_way(-0.5, 0.0));
        assert!(walked.off_the_way(7.0, -2.0));
        // Blocked: no corner to walk to.
        let blocked = Steer::new([0.0, 0.0, 0.0], Vec::new(), Some("no way".to_owned()));
        assert_eq!(blocked.target(), None);
        assert_eq!(blocked.blocked(), Some("no way"));
        assert!(!blocked.off_the_way(50.0, 50.0));
        // Every corner walked: past the last one.
        let mut done = steer;
        done.advance();
        done.advance();
        assert_eq!(done.target(), Some([10.0, 0.0]));
        done.advance();
        assert_eq!(done.target(), None);
        assert_eq!(done.corner(), 3);
    }
}
