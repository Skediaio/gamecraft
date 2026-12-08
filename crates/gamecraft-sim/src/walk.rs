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
//!
//! A corner may be the start of an **off-mesh link** ([`Stretch::kinds`],
//! `docs/design/navigation.md`, *Off-mesh links*): a jump down, a ladder or a vault, whose
//! landing is the corner after it. The behaviour writes the matching input there and the
//! simulation carries the character across ([`crate::climb`] for a ladder); the walk keeps
//! the link it is crossing ([`Crossing`]), and when the character is not past its landing
//! within [`LINK_TRY_TICKS`] the stretch is blocked with the reason ([`Walk::block_at`]), so
//! the engine plans again when the world changes.

use gamecraft_world::{BehaviourMode, EntityId, LinkKind};

/// A link start of `kind` landing at `landing`, declared by no entity: what a test hands
/// over for a jump down, a ladder or a vault.
pub fn link_start(kind: LinkKind, landing: [f64; 3]) -> LinkStart {
    LinkStart {
        kind,
        landing,
        entity: None,
    }
}

use crate::{Sim, SimError};

/// Most corners one walk holds, all its stretches together: a cap on what a host hands over.
pub const MAX_WALK_CORNERS: usize = 4096;
/// Most characters of the reason a blocked stretch carries.
pub const MAX_WALK_REASON_CHARS: usize = 500;
/// How close to the start of a link, metres, a character must be to cross it.
pub const LINK_REACH_M: f64 = 0.5;
/// How close to the height of a link's landing, metres, a character at its place on the
/// ground plane must be to have crossed it: on the ground there, not still above it.
pub const LINK_ARRIVE_M: f64 = 0.05;
/// How many ticks a character may take to get past the landing of a link it reached before the
/// stretch is blocked, for a jump down or a vault: three seconds.
pub const LINK_TRY_TICKS: u64 = 3 * crate::TICK_HZ as u64;
/// How many ticks more than the climb of a ladder takes (at
/// [`crate::climb::CLIMB_SPEED_MPS`], with its wait at the top) a character may take to get
/// past its landing before the stretch is blocked.
pub const CLIMB_TRY_EXTRA_TICKS: u64 = 2 * crate::TICK_HZ as u64;

/// How many ticks a character may take to get past the landing of a link of `kind` that is
/// `length_m` long before its stretch is blocked ([`crossing_failed`]).
pub fn try_ticks(kind: LinkKind, length_m: f64) -> u64 {
    try_ticks_waiting(kind, length_m, 0.0)
}

/// [`try_ticks`] with the seconds `wait_s` the link makes the character wait first: the
/// swing of the door it opens ([`Sim::link_wait_s`]).
pub fn try_ticks_waiting(kind: LinkKind, length_m: f64, wait_s: f64) -> u64 {
    let wait = if wait_s.is_finite() && wait_s > 0.0 {
        wait_s
    } else {
        0.0
    };
    let seconds = match kind {
        LinkKind::Ladder => {
            length_m / crate::climb::CLIMB_SPEED_MPS
                + f64::from(crate::climb::CLIMB_TOP_TICKS) / crate::TICK_HZ as f64
                + CLIMB_TRY_EXTRA_TICKS as f64 / crate::TICK_HZ as f64
        }
        LinkKind::Drop | LinkKind::Vault => LINK_TRY_TICKS as f64 / crate::TICK_HZ as f64,
        // Opening the door and waiting for its swing, then a second to step through.
        LinkKind::Door => 1.0 + wait,
    };
    if !seconds.is_finite() || seconds <= 0.0 {
        return LINK_TRY_TICKS;
    }
    ((seconds * crate::TICK_HZ as f64).ceil() as u64).clamp(LINK_TRY_TICKS, MAX_TRY_TICKS)
}

/// Most ticks a link may take, however long: the longest link at a ladder's speed.
pub const MAX_TRY_TICKS: u64 = 64 * 60 * crate::TICK_HZ as u64;

/// One stretch of a [`Walk`]: the corners to one point of the route.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    /// The index of the route point this stretch leads to.
    pub to: usize,
    /// The corners `[x, z]` to walk past in order, the last one at (or near) the route point.
    pub corners: Vec<[f64; 2]>,
    /// For each corner, the off-mesh link that starts there, or `None` for a corner that is
    /// walked on from; the corner after a link's start is where it lands. No longer than
    /// `corners` (a corner without an entry is walked on from); empty for no links.
    pub kinds: Vec<Option<LinkStart>>,
    /// Why there is no way, when the engine found none: the stretch has no corners then, and
    /// the character holds when it gets there.
    pub blocked: Option<String>,
}

/// Where a link on a route starts and where it lands: what the behaviour needs to cross it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkStart {
    /// What crosses it.
    pub kind: LinkKind,
    /// Where it lands, with the height of the ground there.
    pub landing: [f64; 3],
    /// The entity whose `nav_link` declares it, or whose `door` it is the way through;
    /// `None` for a jump down the mesh found. A door's link without its entity is walked
    /// like any corner: the door is not asked for.
    pub entity: Option<EntityId>,
}

impl Stretch {
    /// A stretch of `corners` that lead to route point `to`, walking all the way; a stretch
    /// of no corners with a `reason` is blocked ([`Sim::set_walk`] checks both).
    pub fn walking(to: usize, corners: Vec<[f64; 2]>) -> Stretch {
        Stretch {
            to,
            corners,
            kinds: Vec::new(),
            blocked: None,
        }
    }

    /// A stretch of `corners` that lead to route point `to`, each corner `i` with the link
    /// `kinds[i]` starting there (`None` for a corner that is walked on from); `kinds` may be
    /// shorter than `corners`. [`Sim::set_walk`] checks that a link has a corner to land on.
    pub fn linked(to: usize, corners: Vec<[f64; 2]>, kinds: Vec<Option<LinkStart>>) -> Stretch {
        Stretch {
            to,
            corners,
            kinds,
            blocked: None,
        }
    }

    /// The link that starts at corner `index`, if any.
    pub fn kind(&self, index: usize) -> Option<LinkStart> {
        self.kinds.get(index).copied().flatten()
    }

    /// How many links the stretch crosses.
    pub fn link_count(&self) -> usize {
        self.kinds.iter().flatten().count()
    }

    /// The kinds of the links the stretch crosses, in the order of their corners.
    pub fn link_kinds(&self) -> Vec<LinkKind> {
        self.kinds.iter().flatten().map(|l| l.kind).collect()
    }

    /// A stretch without a way: no corners and the reason.
    pub fn blocked_stretch(to: usize, reason: &str) -> Stretch {
        Stretch {
            to,
            corners: Vec::new(),
            kinds: Vec::new(),
            blocked: Some(reason.to_owned()),
        }
    }
}

/// The link a character is crossing: the corner it starts from, and the tick the character
/// reached that corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    /// The corner the link starts from, into the stretch's corners.
    pub corner: usize,
    /// The tick the character reached it.
    pub since: u64,
}

/// Why a link could not be crossed: the reason a stretch (or a steer) is blocked with after
/// [`try_ticks`]. Numbers are rounded to centimetres and whole seconds: the reason is short.
pub fn crossing_failed(kind: LinkKind, at: [f64; 2], ticks: u64) -> String {
    format!(
        "the {} at [{:.2}, {:.2}] was not crossed in {} s: the character does not reach its \
         landing (the way is held, the obstacle is not where the link says, or the simulation \
         refuses); order `path: \"straight\"` to walk it anyway",
        kind.name(),
        at[0],
        at[1],
        ticks / u64::from(crate::TICK_HZ),
    )
}

/// A route's `kinds` against its `corners` ([`Stretch::linked`]): no more kinds than corners,
/// and a link has a corner after it to land on. `Err` names `what` (the route, as the caller
/// says it).
pub(crate) fn check_links(
    kinds: &[Option<LinkStart>],
    corners: &[[f64; 2]],
    what: &str,
) -> Result<(), SimError> {
    if kinds.len() > corners.len() {
        return Err(SimError::BadWalk(format!(
            "{what} has {} link kinds for {} corners",
            kinds.len(),
            corners.len()
        )));
    }
    for (j, link) in kinds.iter().enumerate() {
        let Some(link) = link else {
            continue;
        };
        if j + 1 >= corners.len() {
            return Err(SimError::BadWalk(format!(
                "{what}.corners[{j}] starts a link and has no corner after it to land on"
            )));
        }
        if link.landing.iter().any(|v| !v.is_finite()) {
            return Err(SimError::BadWalk(format!(
                "{what}.corners[{j}] starts a link whose landing is not a finite place"
            )));
        }
    }
    Ok(())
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
    /// The link being crossed, while the character is between its start and its landing.
    pub(crate) crossing: Option<Crossing>,
    /// What was tried against what held the character back, for this route
    /// ([`crate::held_back`]): empty for a route planned for any other reason.
    pub(crate) chain: crate::held_back::Chain,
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
            crossing: None,
            chain: crate::held_back::Chain::default(),
        }
    }

    /// What was tried against what held the character back, for this route
    /// ([`crate::held_back`]): empty until the engine planned a way round a blocker.
    pub fn chain(&self) -> &crate::held_back::Chain {
        &self.chain
    }

    /// The link that starts at the corner to walk to next, if any.
    pub fn link(&self) -> Option<LinkStart> {
        let stretch = self.current();
        (stretch.blocked.is_none())
            .then(|| stretch.kind(self.corner))
            .flatten()
    }

    /// The link that starts at corner `index` of the stretch being walked, if any.
    pub fn link_at(&self, index: usize) -> Option<LinkStart> {
        self.current().kind(index)
    }

    /// The link the character is crossing, if any.
    pub fn crossing(&self) -> Option<Crossing> {
        self.crossing
    }

    /// Notes that the character reached the corner `corner`, the start of a link, in `tick`:
    /// from here the crossing is timed.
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

    /// Blocks the current stretch with `reason` (a link that was not crossed in time): the
    /// character holds and says why, as for a stretch the engine found no way for.
    pub(crate) fn block_with(&mut self, reason: String) {
        self.crossing = None;
        if let Some(stretch) = self.stretches.get_mut(self.next) {
            stretch.blocked = Some(reason);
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

    /// How many off-mesh links the route crosses, over all its stretches.
    pub fn link_count(&self) -> usize {
        self.stretches.iter().map(|s| s.link_count()).sum()
    }
}

/// What [`Walk::current`] gives for a walk without stretches (never made by [`Sim::set_walk`]).
static EMPTY: Stretch = Stretch {
    to: 0,
    corners: Vec::new(),
    kinds: Vec::new(),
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
        self.set_walk_inner(id, stretches, crate::held_back::Chain::default())
    }

    /// [`Sim::set_walk`] with the chain of tries against what held the character
    /// ([`Sim::set_walk_chained`]).
    pub(crate) fn set_walk_inner(
        &mut self,
        id: EntityId,
        stretches: Vec<Stretch>,
        chain: crate::held_back::Chain,
    ) -> Result<(), SimError> {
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
            check_links(&stretch.kinds, &stretch.corners, &format!("stretches[{i}]"))?;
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
        self.walks.insert(
            id,
            Walk {
                chain,
                ..Walk::new(route.clone(), stretches)
            },
        );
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
