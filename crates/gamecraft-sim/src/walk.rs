//! A route of corners over the navigation mesh, handed to a behaviour to walk
//! (`docs/design/navigation.md`).
//!
//! The mesh is built and searched in the engine, which keeps its tiles; the simulation walks
//! what it is handed and never sees the mesh. A behaviour whose `path` is `nav` gets a
//! [`Walk`] for its route when the simulation starts, when it is ordered, and again when an
//! edit touches a tile its way crosses: **stretches** of corners `[x, z]`, the first from where
//! the character stood to the point of the route it heads for, then from each point of the
//! route to the next, round the lap. The patrol state walks them corner after corner
//! ([`crate::behaviour`]): within [`crate::behaviour::CORNER_M`] of a corner counts as reached
//! and within [`crate::behaviour::ARRIVE_M`] of a point of the route; the point a move ends at
//! is walked up to like a corner. After the lap, the stretches of the lap are walked again and
//! the first one is not.
//!
//! A stretch the engine found no way for has no corners and a reason: the character holds
//! when it gets there, and `gm.overview` says why. A walk belongs to the route it was planned
//! for: when the route changes, the walk is dropped ([`Sim::replace_world`]) until the engine
//! plans again. While the character fights, searches or returns, the walk waits where it was
//! and resumes when it patrols again: those states walk their own ways ([`crate::steer`]).

use gamecraft_world::{BehaviourMode, EntityId};

use crate::{Sim, SimError};

/// Most corners one walk holds, all its stretches together: a cap on what a host hands over.
pub const MAX_WALK_CORNERS: usize = 4096;
/// Most characters of the reason a blocked stretch carries.
pub const MAX_WALK_REASON_CHARS: usize = 500;

/// One stretch of a [`Walk`]: the corners to one point of the route.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    /// The index of the route point this stretch leads to.
    pub to: usize,
    /// The corners `[x, z]` to walk past in order, the last one at (or near) the route point.
    pub corners: Vec<[f64; 2]>,
    /// Why there is no way, when the engine found none: the stretch has no corners then, and
    /// the character holds when it gets there.
    pub blocked: Option<String>,
}

/// A route of corners a character was handed to walk (the crate docs).
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    /// The route of the behaviour it was planned for.
    pub(crate) route: Vec<[f64; 2]>,
    /// The stretches, in the order they are walked.
    pub(crate) stretches: Vec<Stretch>,
    /// The stretch being walked, into `stretches`.
    pub(crate) next: usize,
    /// The corner of it to walk to next, into its corners.
    pub(crate) corner: usize,
}

impl Walk {
    /// A walk of `stretches` for `route`, at its first corner. The caller checks both
    /// ([`Sim::set_walk`]).
    pub(crate) fn new(route: Vec<[f64; 2]>, stretches: Vec<Stretch>) -> Walk {
        Walk {
            route,
            stretches,
            next: 0,
            corner: 0,
        }
    }

    /// Whether the walk was planned for this route.
    pub fn is_for(&self, route: &[[f64; 2]]) -> bool {
        self.route == route
    }

    /// The route it was planned for.
    pub fn route(&self) -> &[[f64; 2]] {
        &self.route
    }

    /// The stretches, in the order they are walked.
    pub fn stretches(&self) -> &[Stretch] {
        &self.stretches
    }

    /// The stretch being walked.
    pub fn current(&self) -> &Stretch {
        self.stretches.get(self.next).unwrap_or(&EMPTY)
    }

    /// The index of the route point the character heads for (that of the current stretch).
    pub fn point(&self) -> usize {
        self.current().to
    }

    /// The corner to walk to next; `None` when the character holds (the stretch is blocked)
    /// or the walk is over (a move that arrived at its point).
    pub fn target(&self) -> Option<[f64; 2]> {
        let stretch = self.current();
        if stretch.blocked.is_some() {
            return None;
        }
        stretch.corners.get(self.corner).copied()
    }

    /// The corner was reached: the next one, or the first of the next stretch. After the last
    /// stretch of the lap the lap starts again at its first stretch; a walk of one stretch (a
    /// move) is over, and [`Walk::target`] says so from here on.
    pub fn advance(&mut self) {
        let Some(stretch) = self.stretches.get(self.next) else {
            return;
        };
        self.corner = self.corner.saturating_add(1);
        if self.corner < stretch.corners.len() {
            return;
        }
        let n = self.stretches.len();
        self.next = if self.next + 1 < n {
            self.next + 1
        } else if n > 1 {
            1
        } else {
            0
        };
        // Past the only stretch's last corner, also when it had none.
        self.corner = if n > 1 {
            0
        } else {
            stretch.corners.len().max(1)
        };
    }

    /// The index of the corner to walk to next, into the current stretch's corners.
    pub fn corner(&self) -> usize {
        self.corner
    }

    /// Whether the corner to walk to next is the last of its stretch: the point of the route.
    pub fn at_last_corner(&self) -> bool {
        let stretch = self.current();
        stretch.corners.len() == self.corner.saturating_add(1)
    }

    /// Whether the walk is one stretch (a move): its last corner is where the character ends,
    /// so it is walked up to, not merely come near.
    pub fn is_single(&self) -> bool {
        self.stretches.len() == 1
    }

    /// The last corner of the current stretch (the point of the route), `None` when it has no
    /// corners.
    pub fn end(&self) -> Option<[f64; 2]> {
        self.current().corners.last().copied()
    }

    /// Leaves the rest of the current stretch for what it is: the next corner is its last one.
    /// For a character that is back at the point of the route another way (it returned to it in
    /// a straight line) and would else walk the stretch backwards to where it left it.
    pub fn skip_rest(&mut self) {
        let len = self.current().corners.len();
        if len > 1 {
            self.corner = len - 1;
        }
    }

    /// Why the character holds, when the current stretch is blocked.
    pub fn blocked(&self) -> Option<&str> {
        self.current().blocked.as_deref()
    }

    /// Whether the current stretch or one of the lap's after it has no way (the first stretch
    /// is walked once, so only counts while it is the current one).
    pub fn blocked_ahead(&self) -> bool {
        self.current().blocked.is_some()
            || self
                .stretches
                .get(1..)
                .unwrap_or(&[])
                .iter()
                .any(|s| s.blocked.is_some())
    }

    /// The corners still to walk from where the character is: the rest of the current
    /// stretch, then the stretches after it, round the lap up to the one before the current.
    /// The first stretch is never walked again, so it is not among them unless it is the
    /// current one.
    pub fn remaining(&self) -> Vec<[f64; 2]> {
        let n = self.stretches.len();
        let mut out = Vec::new();
        out.extend(self.current().corners.iter().skip(self.corner).copied());
        // The lap is the stretches from 1 on; its positions run round from the current one.
        let lap = n.saturating_sub(1);
        if lap > 0 {
            for j in 1..n {
                let index = 1 + (self.next + j - 1) % lap;
                if let Some(stretch) = self.stretches.get(index) {
                    out.extend(stretch.corners.iter().copied());
                }
            }
        }
        out
    }

    /// The length of the way, metres: every stretch's corners, one after the other.
    pub fn length_m(&self) -> f64 {
        let mut total = 0.0;
        for stretch in &self.stretches {
            let mut previous: Option<[f64; 2]> = None;
            for &[x, z] in &stretch.corners {
                if let Some([px, pz]) = previous {
                    let (dx, dz) = (x - px, z - pz);
                    total += (dx * dx + dz * dz).sqrt();
                }
                previous = Some([x, z]);
            }
        }
        total
    }

    /// How many corners the walk has, all its stretches together.
    pub fn corner_count(&self) -> usize {
        self.stretches.iter().map(|s| s.corners.len()).sum()
    }
}

/// What [`Walk::current`] gives for a walk without stretches (never made by [`Sim::set_walk`]).
static EMPTY: Stretch = Stretch {
    to: 0,
    corners: Vec::new(),
    blocked: None,
};

impl Sim {
    /// Hands character `id` a route of corners to walk for the route of its behaviour (the
    /// crate docs): `stretches[0]` leads to the point of the route the character heads for,
    /// from where it stands. The character must be one with a behaviour that patrols a route.
    /// A walk handed over before is replaced. The corners are checked: a stretch leads to a
    /// point of the route, a blocked stretch has no corner, every corner is finite, and there
    /// are at most [`MAX_WALK_CORNERS`]. On an error nothing changes.
    pub fn set_walk(&mut self, id: EntityId, stretches: Vec<Stretch>) -> Result<(), SimError> {
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        if entity.character().is_none() {
            return Err(SimError::NotACharacter(id));
        }
        let behaviour = entity.behaviour().ok_or(SimError::NoBehaviour(id))?;
        if behaviour.mode != BehaviourMode::Patrol || behaviour.route.is_empty() {
            return Err(SimError::NotPatrolling(id));
        }
        let route = &behaviour.route;
        let mut total = 0usize;
        if stretches.is_empty() {
            return Err(SimError::BadWalk(
                "a walk has at least one stretch".to_owned(),
            ));
        }
        for (i, stretch) in stretches.iter().enumerate() {
            if stretch.to >= route.len() {
                return Err(SimError::BadWalk(format!(
                    "stretches[{i}] leads to point {} of a route of {} points",
                    stretch.to + 1,
                    route.len()
                )));
            }
            if stretch.blocked.is_some() && !stretch.corners.is_empty() {
                return Err(SimError::BadWalk(format!(
                    "stretches[{i}] is blocked and still has {} corners",
                    stretch.corners.len()
                )));
            }
            if stretch
                .blocked
                .as_ref()
                .is_some_and(|r| r.len() > MAX_WALK_REASON_CHARS)
            {
                return Err(SimError::BadWalk(format!(
                    "stretches[{i}]: the reason has more than {MAX_WALK_REASON_CHARS} \
                     characters"
                )));
            }
            for (j, corner) in stretch.corners.iter().enumerate() {
                for (axis, v) in corner.iter().enumerate() {
                    if !v.is_finite() {
                        return Err(SimError::BadWalk(format!(
                            "stretches[{i}].corners[{j}][{axis}] is {v}; a corner is a \
                             point [x, z] of finite metres"
                        )));
                    }
                }
            }
            total = total.saturating_add(stretch.corners.len());
            if total > MAX_WALK_CORNERS {
                return Err(SimError::BadWalk(format!(
                    "the walk has more than {MAX_WALK_CORNERS} corners; bring the route \
                     points closer together"
                )));
            }
        }
        self.walks.insert(id, Walk::new(route.clone(), stretches));
        Ok(())
    }

    /// Forgets the walk of character `id`; it walks in a straight line from here on, as a
    /// behaviour without a walk does. Nothing happens when it has none.
    pub fn clear_walk(&mut self, id: EntityId) {
        self.walks.remove(&id);
    }

    /// The walk of character `id`, `None` when it was handed none (or it was dropped).
    pub fn walk(&self, id: EntityId) -> Option<&Walk> {
        self.walks.get(&id)
    }

    /// Every walk, in id order.
    pub fn walks(&self) -> impl Iterator<Item = (EntityId, &Walk)> {
        self.walks.iter().map(|(id, w)| (*id, w))
    }
}
