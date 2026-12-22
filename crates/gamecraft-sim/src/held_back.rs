//! A character held back by something the navigation mesh does not know
//! (`docs/design/navigation.md`, *Held back by what the mesh does not know*).
//!
//! The mesh is built from the world's solids; a character, a vehicle, a shape a rigid body
//! carried somewhere, or a shape an edit added before the tile is rebuilt, are not where the
//! mesh thinks the way is free. A character that walks the mesh (its behaviour has `path:
//! "nav"`: a patrol following its corners, or one that steers towards what moves) and meets
//! one of those stands against it. Nothing said so; from here the simulation does, and the
//! engine gets it round it.
//!
//! **Detected here, every tick**, in the loop of `Sim::step`: a character that set out to
//! walk this tick made less than [`HELD_SHARE`] of the progress it set out to make, along the
//! course avoidance chose for it; or, for a character that does not walk the mesh
//! (`Walked::walks_the_mesh`: one that walks straight, or as its input says), along the
//! velocity its input asks for (`Stepped::wanted` of `crate::motion`). A tick without progress
//! is counted per character
//! ([`Sim::stalls`], runtime state, hashed); after `after_s` of its behaviour's `held` block
//! (whole ticks, rounded up), the character is **held** ([`HeldBack`]): `nav.held` is raised,
//! and `sim.state`, `entity.get` and `gm.overview` say since when, by what and where. The
//! hold is over once it made good progress again for as many ticks: it can be read while the
//! engine already got it moving.
//!
//! **By what.** The collision and the avoidance name it when they can:
//!
//! - A character that **waits** for another with the right of way (it stepped aside or
//!   stopped, [`crate::avoid`], step 2) makes no headway towards where it goes, whatever its
//!   course: a tick of waiting is one without progress, by that one. Whether the one it waits
//!   for is **on its way** (it makes progress, or waits itself for one that does) is said with
//!   the hold ([`HeldBack::blocker_on_its_way`]): a queue files through a doorway and the
//!   engine plans nothing against the one in front, while a character faced with one that
//!   stands (a guard at its post, a player's character) is got round.
//! - A character that does not wait is held by the character with the right of way whose disc
//!   touches its own (the nearest), else by the first solid its step was pushed out of
//!   (`Solids::push`, as `Surroundings::step` pushes it), else by nothing: `by` is `None` and
//!   the answers say `unknown`.
//!
//! **A character that does not walk the mesh** (2026-12-21) is found the same way: one that
//! walks straight (a behaviour with `path: "straight"`: a patrol's route, a `move` order
//! without the mesh, a guard going back to its post) and one driven by an input that is not
//! its behaviour's (a player's character, one an agent took over). It set out to move on its
//! feet and made less than [`HELD_SHARE`] of what its input asked for, along it: for a
//! straight walk that is the line to its goal, since its input points there
//! (`Mind::go` of `crate::behaviour`). Its rule is its behaviour's `held` block, else the engine's
//! numbers. It is **only said so** ([`HeldBack::walks_the_mesh`]): the engine plans nothing
//! for it and no order fails. A player decides for a player's character, and a straight order
//! promises no way (`docs/decisions.md`, 2026-12-21).
//!
//! **Got round by the engine.** For one that walks the mesh, the engine plans again between the ticks
//! (`gamecraft_engine`'s `held`): a sidestep over the mesh with the blocker's footprint kept
//! out, then a new way, as many times as the block's `tries` say, then the order fails and
//! says why. What was tried is kept with the plan in hand ([`Chain`]): a plan handed over for
//! another reason starts over, and the one the engine plans against the blocker carries it on.
//! While the blocker is a character still on its way (`HeldBack::blocker_on_its_way`) the
//! engine lets it go first.
//!
//! Holds and chains are in the state hash under marks of their own, and only while there are
//! any; the stalls are not (a count of ticks without progress, reset by every good tick): a
//! world where nobody is held back hashes as it did.
//!
//! **What it costs, counted** (AGENTS.md rule 18; 2026-12-22). A character that made no
//! progress is asked who touches it. The answer is looked for in the characters **by cell**
//! of the tick ([`Nearby`]): listed once a tick, the first time the question is asked, so a
//! tick where nobody stalls pays nothing and a tick where somebody does pays one look at
//! every character; each stalled character then looks only at the characters in the cells
//! around its reach. Before, every stalled character was answered by a walk over every
//! character of the world: a hundred players each pushing into a wall cost ten thousand looks
//! a tick. The walk is kept as the reference the list is checked against
//! ([`HeldLookup`], [`Sim::set_held_lookup`]): both give the same hold, by the same character,
//! so no state hash depends on which is used. The work is [`crate::TickWork::held_looks`] and
//! [`crate::TickWork::held_solid_tests`] of a tick, and the sums of the run are [`Sim::held_looks`]
//! and [`Sim::held_solid_tests`]. What a held character costs a tick is held to in
//! `tests/it/held_cost.rs`.

use crate::avoid::{AVOID_CLEARANCE_M, Crowd, Intent};
use crate::events::EventKind;
use crate::motion::wanted_velocity;
use crate::steer::Steer;
use crate::{DT, Sim, SimError, TICK_HZ};
use gamecraft_math::StateHasher;
use gamecraft_world::{EntityId, HeldRule};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

/// The mark of what is held back ([`HASH_MARK_HELD_BACK`]).
const HASH_MARK_HELD_BACK: u64 = 0x8E1D_BAC4_8E1D_BAC4;
/// The mark of a chain on a route or a way.
pub const HASH_MARK_CHAIN: u64 = 0xC4A1_0B10_C4A1_0B10;

/// The share of the speed it set out at below which a tick's progress along its course counts
/// as none: a quarter. A character that squeezes past something at half its walk is slow, not
/// held.
pub const HELD_SHARE: f64 = 0.25;
/// Below this speed, metres per second, a character does not set out to move: standing,
/// or turning on the spot, is not a tick without progress.
pub const HELD_MIN_SPEED_MPS: f64 = 0.05;
/// How much farther apart than the avoidance's clearance two discs may be and still count as
/// touching: a yielder stops a clearance ahead of the one it gives way to, and a push leaves
/// them a hair apart.
pub const HELD_TOUCH_M: f64 = 0.05;
/// How far from what holds a character the corner must lie where a sidestep rejoins its way,
/// metres (from the character itself when nothing is named): past a bus, not past a house.
pub const SIDESTEP_M: f64 = 8.0;
/// Most blockers a chain keeps out of a way.
pub const MAX_CHAIN_BLOCKERS: usize = 8;
/// Most links of waiting followed to say whether a character is on its way: a queue is
/// shorter than any world's list of characters, and the chain only ever goes down in id.
const MAX_WAY_DEPTH: usize = 256;

/// The side of a cell of the list of characters by cell ([`Nearby`]), metres. Two discs that
/// touch lie in squares of reach that share a cell, so a look takes the four cells around a
/// character at most: a squad's, not a town's.
pub const NEARBY_CELL_M: f64 = 2.0;
/// Most cells the square of reach of a character may touch before it is found in every cell,
/// and before a look at the cells of such a reach gives up and walks every character: with
/// cells of 2 m, a character whose radius is under 7 m. A larger one is a giant among the
/// characters, and few.
pub const NEARBY_MAX_CELLS: usize = 64;
/// How much the square of reach of a character grows beyond the share of the touching
/// distance that is its own, metres: the cells of a box are found in floating point, and a
/// touch that is exact to the last bit still lands both squares in a shared cell.
const NEARBY_MARGIN_M: f64 = 0.01;

/// How the held check finds the characters around a character that made no progress
/// ([`Sim::held_lookup`], [`Sim::set_held_lookup`]). The two give the same holds, by the same
/// characters, so no state hash depends on which is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeldLookup {
    /// Through the list by cell of the tick ([`Nearby`]): the characters in the cells around
    /// the one that stalled, and those found in every cell.
    #[default]
    Cells,
    /// By a walk over every character of the running world: what the check did before
    /// 2026-12-22, kept as the reference the list is checked against. It costs, for each
    /// character that made no progress, a look at every character.
    Walk,
}

/// The characters of the running world by cell, for the held check of one tick.
///
/// Every character is entered in each cell of a uniform grid ([`NEARBY_CELL_M`]) that the
/// square around its disc touches, the disc grown by its share of the distance at which two
/// discs count as touching ([`AVOID_CLEARANCE_M`] and [`HELD_TOUCH_M`], half each) and by
/// [`NEARBY_MARGIN_M`]. A character whose square is not finite or touches more than
/// [`NEARBY_MAX_CELLS`] cells is found in every cell. A look for a character takes the entries
/// of the cells its own square touches, and those found everywhere: every character whose
/// disc touches its own is among them, since two squares that overlap share a cell, and a
/// touch means the squares overlap (each coordinate of the difference is at most the
/// distance). The rest is the same choice the walk made, so the answer is the same to the bit.
///
/// The list is made once a tick, the first time the question is asked ([`Sim::note_held_back`]),
/// and lives only as long as that tick: the characters move every tick.
///
/// Deterministic: entries sorted by cell and by character, no hash map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nearby {
    /// Every character once for each cell its square touches: the cell and the character,
    /// sorted by cell, then by character.
    entries: Vec<([i64; 2], EntityId)>,
    /// The characters found in every cell, in id order.
    everywhere: Vec<EntityId>,
    /// How many characters were looked at to make the list: every one of the running world.
    looked: u64,
}

/// The cells that the square of reach around (`x`, `z`) of a character whose disc has
/// `radius` touches, from and to, inclusive: [`Nearby`]. `None` when it is not finite or
/// touches more than [`NEARBY_MAX_CELLS`] cells.
fn cells_of_reach(x: f64, z: f64, radius: f64) -> Option<([i64; 2], [i64; 2])> {
    let half = radius + (AVOID_CLEARANCE_M + HELD_TOUCH_M) / 2.0 + NEARBY_MARGIN_M;
    let (lo_x, lo_z, hi_x, hi_z) = (x - half, z - half, x + half, z + half);
    if ![half, lo_x, lo_z, hi_x, hi_z].iter().all(|v| v.is_finite()) {
        return None;
    }
    let cell = |v: f64| i64::try_from((v / NEARBY_CELL_M).floor() as i128).ok();
    let (from, to) = ([cell(lo_x)?, cell(lo_z)?], [cell(hi_x)?, cell(hi_z)?]);
    let side = |a: i64, b: i64| (b as i128 - a as i128).max(0) as u128;
    let count = side(from[0], to[0])
        .saturating_add(1)
        .saturating_mul(side(from[1], to[1]).saturating_add(1));
    (count <= NEARBY_MAX_CELLS as u128).then_some((from, to))
}

impl Nearby {
    /// The list of one tick: every character of the running world where it stands now.
    fn of(sim: &Sim) -> Nearby {
        let mut entries = Vec::new();
        let mut everywhere = Vec::new();
        let mut looked = 0u64;
        for &id in sim.characters.iter() {
            looked = looked.saturating_add(1);
            let Some(entity) = sim.world.entity(id) else {
                continue;
            };
            let Some(character) = entity.character() else {
                continue;
            };
            let [x, _, z] = entity.position;
            match cells_of_reach(x, z, character.radius_m) {
                Some((from, to)) => {
                    for cx in from[0]..=to[0] {
                        for cz in from[1]..=to[1] {
                            entries.push(([cx, cz], id));
                        }
                    }
                }
                None => everywhere.push(id),
            }
        }
        entries.sort_unstable();
        Nearby {
            entries,
            everywhere,
            looked,
        }
    }

    /// The characters the check looks at for `w`: every character entered in a cell the square
    /// of reach of `w` touches, each once and in id order, and every character found in every
    /// cell; in `out`, emptied first. `false` when that square is not finite or touches more
    /// than [`NEARBY_MAX_CELLS`] cells: the caller walks every character then, as slow and as
    /// exact.
    fn around(&self, w: &Walked, out: &mut Vec<EntityId>) -> bool {
        out.clear();
        let Some((from, to)) = cells_of_reach(w.from[0], w.from[1], w.radius) else {
            return false;
        };
        for cx in from[0]..=to[0] {
            for cz in from[1]..=to[1] {
                let cell = [cx, cz];
                // The entries are sorted by cell, then by character: the run of the cell
                // begins where the cells stop being smaller, and ends with the cell.
                let mut at = self.entries.partition_point(|&(at, _)| at < cell);
                while let Some(&(at_cell, id)) = self.entries.get(at)
                    && at_cell == cell
                {
                    out.push(id);
                    at = at.saturating_add(1);
                }
            }
        }
        out.extend(self.everywhere.iter().copied());
        out.sort_unstable();
        out.dedup();
        true
    }
}

/// A character held back: since when, by what and where ([`crate::held_back`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldBack {
    /// The tick it was first held of this hold: the first tick without progress after
    /// `after_s` of them.
    pub since: u64,
    /// What holds it: the entity the collision or the avoidance named, or `None` when nothing
    /// did (the answers say `unknown`).
    pub by: Option<EntityId>,
    /// Where it stood when it was held, world metres.
    pub at: [f64; 3],
    /// Whether the blocker is a character still on its way (it makes progress, or waits for
    /// one that does): the engine lets it go first and plans nothing against it meanwhile.
    pub blocker_on_its_way: bool,
    /// The ticks in a row it made good progress since it was held: a hold is over after as
    /// many as its rule names before one begins, so it can be read while the engine already
    /// got the character moving again.
    pub progress: u64,
    /// Whether it walked the mesh in the tick this was read, its course given by avoidance:
    /// the engine gets such a one round what holds it. One that walks straight, or as its
    /// input says (a player's character, an agent's), is only said to be held. Read again
    /// every tick, like `by`. Not in the state hash: it follows from the behaviour's `path`
    /// and from what the character set out to do this tick.
    pub walks_the_mesh: bool,
}

/// Ticks without progress so far, and what was blamed for the last of them ([`Sim::stalls`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stall {
    /// The ticks in a row without progress.
    pub ticks: u64,
    /// What held it back on the last of them.
    pub by: Option<EntityId>,
}

/// What was tried against what held a character back, for the plan in hand (a [`Walk`] or a
/// [`Steer`]): how many tries were spent, the blockers whose footprints the way keeps out, and
/// the hold (its `since` tick) the last try was made in. Empty for a plan that was handed over
/// for another reason.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    /// How many tries were made: 1 is the sidestep, 2 and up a new way.
    pub tries: u8,
    /// The entities held by, whose footprints the way keeps out: in the order they were met,
    /// each once.
    pub blockers: Vec<EntityId>,
    /// The hold the last try was made in ([`HeldBack::since`]), so each hold is tried once.
    pub episode: Option<u64>,
    /// The tick the last try was handed over: the engine waits the rule's seconds before it
    /// tries again in the same hold, so a try that changed nothing is not redone every tick.
    pub tried_at: Option<u64>,
}

impl Chain {
    /// Whether nothing was tried.
    pub fn is_empty(&self) -> bool {
        self.tries == 0
            && self.blockers.is_empty()
            && self.episode.is_none()
            && self.tried_at.is_none()
    }

    /// The chain as handed over at `tick`: the last try dates from then.
    pub fn handed_over_at(mut self, tick: u64) -> Chain {
        self.tried_at = Some(tick);
        self
    }

    /// The chain after a try against `blocker` in the hold `episode`: one more try, the
    /// blocker among the ones kept out.
    pub fn tried(&self, blocker: Option<EntityId>, episode: u64) -> Chain {
        let mut blockers = self.blockers.clone();
        if let Some(blocker) = blocker
            && !blockers.contains(&blocker)
            && blockers.len() < MAX_CHAIN_BLOCKERS
        {
            blockers.push(blocker);
        }
        Chain {
            tries: self.tries.saturating_add(1),
            blockers,
            episode: Some(episode),
            tried_at: self.tried_at,
        }
    }
}

/// One character that set out to walk this tick, as the detection reads it: gathered in the
/// loop of `Sim::step`, read after every character moved.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walked {
    /// The character.
    pub id: EntityId,
    /// Where it stood, x and z.
    pub from: [f64; 2],
    /// What it set out to do.
    pub intent: Intent,
    /// Whether it walks the mesh this tick, its course given by avoidance ([`Intent`] is
    /// avoidance's); else it walks straight or as its input says, and `intent` is the step
    /// its input asks for.
    pub walks_the_mesh: bool,
    /// Its feet.
    pub feet: f64,
    /// The top of its collider above its feet.
    pub height: f64,
    /// The radius of its disc.
    pub radius: f64,
}

/// Ticks a character makes no progress in before it is held: the seconds of its rule, rounded
/// up to whole ticks, so it is the same tick on every target; at least one.
pub fn after_ticks(rule: &HeldRule) -> u64 {
    let ticks = (rule.after_s * f64::from(TICK_HZ)).ceil();
    if ticks.is_finite() && ticks >= 1.0 {
        ticks as u64
    } else {
        1
    }
}

/// The rule a character goes by when held back: its behaviour's `held` block, else the
/// engine's numbers (a character without a behaviour, one a player or an agent drives).
pub(crate) fn rule_of(entity: &gamecraft_world::Entity) -> HeldRule {
    HeldRule::or_default(entity.behaviour().and_then(|b| b.held.as_ref()))
}

/// A reason cut to the most characters a blocked stretch or way may carry
/// ([`crate::MAX_WALK_REASON_CHARS`]), on a character boundary.
pub(crate) fn cut_reason(reason: &str) -> String {
    let mut cut = reason;
    while cut.len() > crate::MAX_WALK_REASON_CHARS {
        let mut end = crate::MAX_WALK_REASON_CHARS;
        while !cut.is_char_boundary(end) {
            end -= 1;
        }
        cut = &cut[..end];
    }
    cut.to_owned()
}

/// A chain as the simulation takes it over: at most [`MAX_CHAIN_BLOCKERS`] blockers, each
/// once, and no more tries than a block may name. `Err` names `what`, as the caller says it.
pub(crate) fn check_chain(chain: &Chain, what: &str) -> Result<(), SimError> {
    if chain.tries > gamecraft_world::limits::HELD_TRIES_MAX {
        return Err(SimError::BadWalk(format!(
            "{what} was tried {times} times to get round what held its character; at most {max}",
            what = what,
            times = chain.tries,
            max = gamecraft_world::limits::HELD_TRIES_MAX
        )));
    }
    if chain.blockers.len() > MAX_CHAIN_BLOCKERS {
        return Err(SimError::BadWalk(format!(
            "{what} keeps out {} blockers; at most {MAX_CHAIN_BLOCKERS}",
            chain.blockers.len()
        )));
    }
    Ok(())
}

/// Writes a chain after the rest of its route or way, under its own mark and only when
/// something was tried: every other world hashes as it did.
pub(crate) fn write_chain(hasher: &mut StateHasher, chain: &Chain) {
    if chain.is_empty() {
        return;
    }
    hasher.write_u64(HASH_MARK_CHAIN);
    hasher.write_u64(u64::from(chain.tries));
    hasher.write_u64(chain.blockers.len() as u64);
    for blocker in &chain.blockers {
        hasher.write_u64(blocker.0);
    }
    match chain.episode {
        Some(since) => hasher.write_u64(since),
        None => hasher.write_u64(u64::MAX),
    }
    match chain.tried_at {
        Some(tick) => hasher.write_u64(tick),
        None => hasher.write_u64(u64::MAX),
    }
}

impl Sim {
    /// How the character `id` is held back, `None` while it is not ([`crate::held_back`]).
    pub fn held_back(&self, id: EntityId) -> Option<&HeldBack> {
        self.held_back.get(&id)
    }

    /// Every character held back, in id order.
    pub fn held_backs(&self) -> impl Iterator<Item = (EntityId, &HeldBack)> {
        self.held_back.iter().map(|(id, held)| (*id, held))
    }

    /// The ticks without progress of every character that is stalled and not held yet, in
    /// id order.
    pub fn stalls(&self) -> impl Iterator<Item = (EntityId, &Stall)> {
        self.stalls.iter().map(|(id, stall)| (*id, stall))
    }

    /// [`Sim::set_walk`] with the `chain` of tries against what held the character
    /// ([`Chain`]): what the engine hands over when it plans a way round a blocker. On an
    /// error nothing changes.
    pub fn set_walk_chained(
        &mut self,
        id: EntityId,
        stretches: Vec<crate::Stretch>,
        chain: Chain,
    ) -> Result<(), SimError> {
        check_chain(&chain, "the route")?;
        self.set_walk_inner(id, stretches, chain)
    }

    /// [`Sim::set_steer`] with the `chain` of tries against what held the character
    /// ([`Chain`]). On an error nothing changes.
    pub fn set_steer_chained(
        &mut self,
        id: EntityId,
        steer: Steer,
        chain: Chain,
    ) -> Result<(), SimError> {
        check_chain(&chain, "the way")?;
        self.set_steer_inner(id, steer, chain)
    }

    /// The route of the character `id` with the `chain` of tries against what held it
    /// ([`Chain`]); nothing happens when it has no route.
    pub fn chain_walk(&mut self, id: EntityId, chain: Chain) -> Result<(), SimError> {
        check_chain(&chain, "the route")?;
        if let Some(walk) = self.walks.get_mut(&id) {
            walk.chain = chain;
        }
        Ok(())
    }

    /// The way of the character `id` with the `chain` of tries against what held it
    /// ([`Chain`]); nothing happens when it has no way.
    pub fn chain_steer(&mut self, id: EntityId, chain: Chain) -> Result<(), SimError> {
        check_chain(&chain, "the way")?;
        if let Some(steer) = self.steers.get_mut(&id) {
            steer.chain = chain;
        }
        Ok(())
    }

    /// Gives up on the route of the character `id`: the stretch it walks is blocked with the
    /// `reason` (cut to the length a reason may have), so the character holds and says why,
    /// as when the engine found no way. `Err` when it has no route.
    pub fn block_walk(&mut self, id: EntityId, reason: &str) -> Result<(), SimError> {
        let Some(walk) = self.walks.get_mut(&id) else {
            return Err(SimError::NotPatrolling(id));
        };
        walk.block_with(cut_reason(reason));
        Ok(())
    }

    /// Gives up on the way of the character `id`: it is blocked with the `reason`, so the
    /// character holds and says why. `Err` when it has no way.
    pub fn block_steer(&mut self, id: EntityId, reason: &str) -> Result<(), SimError> {
        let Some(steer) = self.steers.get_mut(&id) else {
            return Err(SimError::NotSteering(id));
        };
        steer.block_with(cut_reason(reason));
        Ok(())
    }

    /// Who is held back, under one mark and only while anybody is ([`crate::held_back`]).
    /// The stalls are not hashed: a count of ticks without progress is bookkeeping that every
    /// good tick resets; the hold it may grow into is state, and is hashed.
    pub(crate) fn write_held_back(&self, hasher: &mut StateHasher) {
        if self.held_back.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_HELD_BACK);
        hasher.write_u64(self.held_back.len() as u64);
        for (id, held) in &self.held_back {
            hasher.write_u64(id.0);
            hasher.write_u64(held.since);
            match held.by {
                Some(by) => hasher.write_u64(by.0),
                None => hasher.write_u64(u64::MAX),
            }
            for v in held.at {
                hasher.write_f64(v);
            }
            hasher.write_bool(held.blocker_on_its_way);
            hasher.write_u64(held.progress);
        }
    }

    /// Who is held back after every character moved this tick ([`crate::held_back`]): the
    /// characters that set out to walk, on the mesh or not (`walked`), the progress each
    /// character made
    /// along what it set out to do (`progresses`; 0 for one that set out to do nothing), the
    /// crowd of the tick, and the tick. The holds that began are returned as events, for the
    /// caller to raise with the tick's.
    pub(crate) fn note_held_back(
        &mut self,
        walked: &[Walked],
        progresses: &BTreeMap<EntityId, f64>,
        crowd: Option<&Crowd>,
        tick: u64,
    ) -> Vec<EventKind> {
        let mut raised = Vec::new();
        // A character that did not set out to walk this tick is not held, whatever went
        // before: it stands, fights, crosses a link, or was pushed off its feet. Unless
        // its plan is blocked: one that holds because nothing got it round what held it keeps
        // saying so until it moves again or gets another plan.
        let walking: BTreeSet<EntityId> = walked.iter().map(|w| w.id).collect();
        self.stalls.retain(|id, _| walking.contains(id));
        let stalled_plans: BTreeSet<EntityId> = self
            .held_back
            .keys()
            .copied()
            .filter(|id| {
                self.walk(*id).is_some_and(|walk| walk.blocked().is_some())
                    || self.steer(*id).is_some_and(|steer| steer.blocked.is_some())
            })
            .collect();
        self.held_back
            .retain(|id, _| walking.contains(id) || stalled_plans.contains(id));
        if walked.is_empty() {
            return raised;
        }
        // The work of the check, counted as it goes (AGENTS.md rule 18;
        // [`crate::TickWork::held_looks`], [`crate::TickWork::held_solid_tests`]): the characters it looked
        // at, and the members of the index and the solids it tried.
        let looks = Cell::new(0u64);
        let solid_tests = Cell::new(0u64);
        // The characters by cell, listed the first time this tick the question of who touches
        // a stalled character is asked ([`Nearby`]); and room for the list's answers.
        let mut nearby: Option<Nearby> = None;
        let mut around: Vec<EntityId> = Vec::new();
        let mut way = OnTheWay {
            progresses,
            crowd,
            speeds: BTreeMap::new(),
            known: BTreeMap::new(),
            looks: &looks,
        };
        for w in walked {
            let Some(entity) = self.world.entity(w.id) else {
                continue;
            };
            let rule = rule_of(entity);
            let pos = entity.position;
            let (dx, dz) = (pos[0] - w.from[0], pos[2] - w.from[1]);
            let progress = dx * w.intent.dir.0 + dz * w.intent.dir.1;
            let stalled = progress < HELD_SHARE * w.intent.speed * DT;
            // One that waits for another with the right of way, stepping aside or standing,
            // makes no headway towards where it goes, whatever its course: a tick of it
            // counts as one without progress, by that one.
            let (held_tick, by) = match (w.intent.waiting, w.intent.waits_for) {
                (true, Some(other)) => (true, Some(other)),
                _ if !stalled => (false, None),
                _ => {
                    if self.held_lookup == HeldLookup::Cells && nearby.is_none() {
                        let made = Nearby::of(self);
                        looks.set(looks.get().saturating_add(made.looked));
                        nearby = Some(made);
                    }
                    (
                        true,
                        self.touching(w, nearby.as_ref(), &mut around, &looks)
                            .or_else(|| self.solid_against(w, &solid_tests)),
                    )
                }
            };
            if !held_tick {
                self.stalls.remove(&w.id);
                // A hold is over once the character made good progress for as long as its
                // rule waited before it began; a tick of it is not enough.
                if let Some(held) = self.held_back.get_mut(&w.id) {
                    held.progress = held.progress.saturating_add(1);
                    if held.progress >= after_ticks(&rule) {
                        self.held_back.remove(&w.id);
                    }
                }
                continue;
            }
            let since = match self.stalls.get(&w.id) {
                Some(stall) => stall.ticks.saturating_add(1),
                None => 1,
            };
            self.stalls.insert(w.id, Stall { ticks: since, by });
            let was_held = self.held_back.contains_key(&w.id);
            if !was_held && since < after_ticks(&rule) {
                continue;
            }
            if !was_held {
                self.held_back.insert(
                    w.id,
                    HeldBack {
                        since: tick,
                        by,
                        at: pos,
                        blocker_on_its_way: false,
                        progress: 0,
                        walks_the_mesh: w.walks_the_mesh,
                    },
                );
                raised.push(EventKind::NavHeld {
                    who: w.id,
                    target: by,
                    at: pos,
                });
            }
            // Whether the blocker is on its way is read again every tick: one that walked
            // and stopped holding a character back is got round from then on.
            let blocker_on_its_way = by.is_some_and(|b| way.on_its_way(self, b));
            if let Some(held) = self.held_back.get_mut(&w.id) {
                held.by = by;
                held.blocker_on_its_way = blocker_on_its_way;
                held.walks_the_mesh = w.walks_the_mesh;
                held.progress = 0;
            }
        }
        self.held_looks = self.held_looks.saturating_add(looks.get());
        self.held_solid_tests = self.held_solid_tests.saturating_add(solid_tests.get());
        raised
    }

    /// The character with the right of way over `w` whose disc touches the disc of `w` (within
    /// the avoidance's clearance and [`HELD_TOUCH_M`]), on its layer: the nearest, the lowest
    /// id of two as near. `None` when none does. Every character it looks at is counted
    /// ([`crate::TickWork::held_looks`]).
    ///
    /// The characters are taken from the list by cell of the tick (`nearby`, [`Nearby`] when
    /// the lookup is [`HeldLookup::Cells`]) when its square of reach is one the list answers
    /// for; else every character of the running world is looked at.
    fn touching(
        &self,
        w: &Walked,
        nearby: Option<&Nearby>,
        around: &mut Vec<EntityId>,
        looks: &Cell<u64>,
    ) -> Option<EntityId> {
        match nearby.filter(|nearby| nearby.around(w, around)) {
            Some(_) => self.touching_among(w, around.iter().copied(), looks),
            None => self.touching_among(w, self.characters.iter().copied(), looks),
        }
    }

    /// [`Sim::touching`] over `candidates`: the same choice for the same candidates, however
    /// they were gathered. In a tie on the distance the lowest id wins, as the walk in id
    /// order kept the first.
    fn touching_among(
        &self,
        w: &Walked,
        candidates: impl Iterator<Item = EntityId>,
        looks: &Cell<u64>,
    ) -> Option<EntityId> {
        let (mine, top) = (w.radius, w.feet + w.height);
        let mut best: Option<(f64, EntityId)> = None;
        for other in candidates {
            looks.set(looks.get().saturating_add(1));
            if other == w.id {
                continue;
            }
            // Right of way: one that does not walk the mesh, or one of those with the lower id.
            if self.steering.contains_key(&other) && other > w.id {
                continue;
            }
            let Some(entity) = self.world.entity(other) else {
                continue;
            };
            let Some(character) = entity.character() else {
                continue;
            };
            let (ox, oy, oz) = (entity.position[0], entity.position[1], entity.position[2]);
            if oy >= top || w.feet >= oy + character.height_m {
                continue;
            }
            let (dx, dz) = (ox - w.from[0], oz - w.from[1]);
            let d = (dx * dx + dz * dz).sqrt();
            if d.is_finite()
                && d <= mine + character.radius_m + AVOID_CLEARANCE_M + HELD_TOUCH_M
                && best.is_none_or(|(d0, id0)| d < d0 || (d == d0 && other < id0))
            {
                best = Some((d, other));
            }
        }
        best.map(|(_, id)| id)
    }

    /// How the held check finds the characters around a character that made no progress
    /// ([`HeldLookup`]): through the list by cell unless [`Sim::set_held_lookup`] said
    /// otherwise.
    pub fn held_lookup(&self) -> HeldLookup {
        self.held_lookup
    }

    /// How the held check finds the characters around a character that made no progress from
    /// the next tick on ([`HeldLookup`]). The holds are the same either way, by the same
    /// characters, so no state hash changes: it is for the tests that compare the two.
    pub fn set_held_lookup(&mut self, lookup: HeldLookup) {
        self.held_lookup = lookup;
    }

    /// The first solid the step `w` set out to take was pushed out of, in id order of their
    /// entities: what the collision says holds it. `None` when none does. The members of the
    /// index it looked at, the solids it gathered and each it tried are counted
    /// ([`crate::TickWork::held_solid_tests`]).
    fn solid_against(&self, w: &Walked, tests: &Cell<u64>) -> Option<EntityId> {
        let (vx, vz) = (
            w.intent.dir.0 * w.intent.speed,
            w.intent.dir.1 * w.intent.speed,
        );
        let wanted = [w.from[0] + vx * DT, w.from[1] + vz * DT];
        if !wanted.iter().all(|v| v.is_finite()) {
            return None;
        }
        let counted = |n: usize| {
            tests.set(
                tests
                    .get()
                    .saturating_add(u64::try_from(n).unwrap_or(u64::MAX)),
            )
        };
        let (ids, looked) = self.index.near_counted(wanted, w.radius);
        counted(looked);
        let solids = self.solids.owned_by(&ids);
        counted(solids.len());
        for (id, solid) in solids {
            counted(1);
            let out = solid.push(wanted, w.radius, w.feet, w.height);
            if out.is_some_and(|out| (wanted[0] - out[0]) * vx + (wanted[1] - out[1]) * vz > 0.0) {
                return Some(id);
            }
        }
        None
    }
}

/// Who is on their way this tick: a character makes progress along what it set out to do, or
/// waits for one that does. Resolved a chain of waiting at a time, each character once.
struct OnTheWay<'a> {
    /// The progress each character made along what it set out to do this tick.
    progresses: &'a BTreeMap<EntityId, f64>,
    /// The crowd of the tick: what each character that walks the mesh set out to do.
    crowd: Option<&'a Crowd>,
    /// The speed each character set out at, by character, as they were asked for.
    speeds: BTreeMap<EntityId, f64>,
    /// What was settled, by character.
    known: BTreeMap<EntityId, bool>,
    /// The characters looked at so far: the work, counted ([`crate::TickWork::held_looks`]).
    looks: &'a Cell<u64>,
}

impl OnTheWay<'_> {
    /// The speed the character `id` set out at this tick: what the crowd knows of one that
    /// walks the mesh, else the step its input asks for; 0 without an input (standing, down).
    fn speed_of(&mut self, sim: &Sim, id: EntityId) -> f64 {
        if let Some(speed) = self.speeds.get(&id) {
            return *speed;
        }
        let speed = self
            .crowd
            .and_then(|c| c.intent(id))
            .map(|i| i.speed)
            .unwrap_or_else(|| {
                let Some(body) = sim.bodies.get(&id) else {
                    return 0.0;
                };
                let Some(entity) = sim.world.entity(id) else {
                    return 0.0;
                };
                let (Some(input), Some(character)) = (sim.inputs.get(&id), entity.character())
                else {
                    return 0.0;
                };
                let (vx, vz) = wanted_velocity(
                    input,
                    character,
                    &body.posture,
                    body.limbs.speed_share(),
                    None,
                );
                (vx * vx + vz * vz).sqrt()
            });
        self.speeds.insert(id, speed);
        speed
    }

    /// Whether the character `id` is on its way: it makes progress along what it set out to
    /// do, or it waits for a character that is. Anything that is not a character is not.
    fn on_its_way(&mut self, sim: &Sim, id: EntityId) -> bool {
        if let Some(known) = self.known.get(&id) {
            return *known;
        }
        if sim.world.entity(id).is_none_or(|e| e.character().is_none()) {
            self.known.insert(id, false);
            return false;
        }
        let mut chain: Vec<EntityId> = Vec::new();
        let mut at = id;
        let verdict;
        loop {
            self.looks.set(self.looks.get().saturating_add(1));
            if let Some(known) = self.known.get(&at) {
                verdict = *known;
                break;
            }
            let speed = self.speed_of(sim, at);
            let progress = self.progresses.get(&at).copied().unwrap_or(0.0);
            if speed >= HELD_MIN_SPEED_MPS && progress >= HELD_SHARE * speed * DT {
                verdict = true;
                break;
            }
            let waits_for = self
                .crowd
                .and_then(|c| c.intent(at))
                .filter(|i| i.waiting)
                .and_then(|i| i.waits_for);
            match waits_for {
                Some(next)
                    if !chain.contains(&next)
                        && next != at
                        && chain.len() < MAX_WAY_DEPTH
                        && !self.known.contains_key(&next) =>
                {
                    chain.push(at);
                    at = next;
                }
                _ => {
                    verdict = false;
                    break;
                }
            }
        }
        self.known.insert(at, verdict);
        for earlier in chain.into_iter().rev() {
            self.known.insert(earlier, verdict);
        }
        verdict
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Chain, HELD_TOUCH_M as TOUCH, Intent, MAX_CHAIN_BLOCKERS, Nearby, Walked, after_ticks,
        cells_of_reach, check_chain, write_chain,
    };
    use crate::avoid::AVOID_CLEARANCE_M;
    use gamecraft_math::{Portable, Rng, StateHasher, deg_to_rad};
    use gamecraft_world::{EntityId, HELD_TRIES_DEFAULT, HeldRule};

    #[test]
    fn a_chain_counts_its_tries_and_keeps_each_blocker_once() {
        let chain = Chain::default();
        assert!(chain.is_empty());
        let one = chain.tried(Some(EntityId(7)), 100);
        assert_eq!(one.tries, 1);
        assert_eq!(one.blockers, vec![EntityId(7)]);
        assert_eq!(one.episode, Some(100));
        let two = one.tried(Some(EntityId(7)), 200);
        assert_eq!(two.tries, 2);
        assert_eq!(two.blockers, vec![EntityId(7)], "the same blocker once");
        let three = two.tried(Some(EntityId(3)), 300);
        assert_eq!(three.blockers, vec![EntityId(7), EntityId(3)]);
        let unknown = three.tried(None, 400);
        assert_eq!(unknown.blockers, three.blockers, "nothing to keep out");
        assert_eq!(unknown.tries, 4);
        let mut many = Chain::default();
        // Two blockers more than it keeps, in as many tries as a block may name.
        for i in 0..gamecraft_world::limits::HELD_TRIES_MAX {
            many = many.tried(Some(EntityId(u64::from(i) + 1)), 1);
        }
        assert_eq!(many.blockers.len(), MAX_CHAIN_BLOCKERS, "capped");
        assert_eq!(check_chain(&many, "the route"), Ok(()));
        let too_many = Chain {
            tries: gamecraft_world::limits::HELD_TRIES_MAX + 1,
            ..Chain::default()
        };
        assert!(check_chain(&too_many, "the route").is_err());
    }

    #[test]
    fn the_seconds_of_a_rule_are_whole_ticks_and_a_chain_hashes_only_when_tried() {
        assert_eq!(after_ticks(&HeldRule::default()), 60);
        assert_eq!(
            after_ticks(&HeldRule {
                after_s: 0.1,
                ..HeldRule::default()
            }),
            6
        );
        assert_eq!(
            after_ticks(&HeldRule {
                after_s: 0.011,
                ..HeldRule::default()
            }),
            1
        );
        assert_eq!(HeldRule::default().tries, HELD_TRIES_DEFAULT);
        let mut bare = StateHasher::new();
        bare.write_u64(1);
        let mut with = StateHasher::new();
        with.write_u64(1);
        write_chain(&mut with, &Chain::default());
        assert_eq!(
            bare.finish(),
            with.finish(),
            "nothing tried: nothing written"
        );
        write_chain(&mut with, &Chain::default().tried(Some(EntityId(2)), 9));
        assert_ne!(bare.finish(), with.finish());
    }
    /// A character of the list as the test places it: where it stands and the radius of its
    /// disc.
    fn reach(x: f64, z: f64, radius: f64) -> Option<([i64; 2], [i64; 2])> {
        cells_of_reach(x, z, radius)
    }

    /// Whether the two ranges of cells overlap, axis by axis.
    fn share_a_cell(a: ([i64; 2], [i64; 2]), b: ([i64; 2], [i64; 2])) -> bool {
        a.0[0] <= b.1[0] && b.0[0] <= a.1[0] && a.0[1] <= b.1[1] && b.0[1] <= a.1[1]
    }

    #[test]
    fn two_discs_that_count_as_touching_share_a_cell_of_the_list() {
        // The distance at which the two discs count as touching.
        let touching = |r1: f64, r2: f64| r1 + r2 + AVOID_CLEARANCE_M + TOUCH;
        let mut cases = 0;
        // Exact touches, on the axes and on the diagonals, over the lines between cells and
        // beside them, for discs of many sizes (a child's, a man's, a giant's).
        for r1 in [0.15, 0.3, 1.0, 3.0, 6.5] {
            for r2 in [0.15, 0.3, 0.7, 2.0] {
                let d = touching(r1, r2);
                let diagonal = d / 2.0f64.sqrt();
                for (dx, dz) in [
                    (d, 0.0),
                    (-d, 0.0),
                    (0.0, d),
                    (0.0, -d),
                    (diagonal, diagonal),
                    (-diagonal, diagonal),
                    (d * 0.5, d * 0.25),
                ] {
                    for (x, z) in [
                        (0.0, 0.0),
                        (2.0, 0.0),
                        (-2.0, 2.0),
                        (0.13, -1.87),
                        (3.999_999_999_999_999, 2.0),
                        (-1e-9, 1e-9),
                        (1234.5678, -8765.4321),
                    ] {
                        let (Some(a), Some(b)) = (reach(x, z, r1), reach(x + dx, z + dz, r2))
                        else {
                            continue;
                        };
                        assert!(
                            share_a_cell(a, b),
                            "({x}, {z}) of {r1} m and ({}, {}) of {r2} m touch at a                              distance {d}: {:?} and {:?}",
                            x + dx,
                            z + dz,
                            a,
                            b
                        );
                        cases += 1;
                    }
                }
            }
        }
        // And anywhere: twenty thousand pairs, the second within the touching distance of the
        // first, where a seeded random puts them.
        let mut rng = Rng::new(2026);
        for _ in 0..20_000 {
            let (r1, r2) = (rng.range(0.05, 6.5), rng.range(0.05, 6.5));
            let (x, z) = (rng.range(-500.0, 500.0), rng.range(-500.0, 500.0));
            let (d, yaw) = (
                rng.range(0.0, 1.0) * touching(r1, r2),
                rng.range(0.0, 360.0),
            );
            let (sin, cos) = deg_to_rad(yaw).psin_cos();
            let (Some(a), Some(b)) = (reach(x, z, r1), reach(x + d * cos, z + d * sin, r2)) else {
                continue;
            };
            assert!(
                share_a_cell(a, b),
                "({x}, {z}) of {r1} m and a disc of {r2} m {d} m away share no cell: {a:?} {b:?}"
            );
            cases += 1;
        }
        assert!(cases > 20_000, "{cases} pairs looked at");
    }

    #[test]
    fn a_reach_too_wide_or_nowhere_is_found_in_every_cell() {
        // A man: the four cells around where it stands.
        assert_eq!(cells_of_reach(0.0, 0.0, 0.3), Some(([-1, -1], [0, 0])));
        assert_eq!(cells_of_reach(3.0, 0.0, 0.3), Some(([1, -1], [1, 0])));
        // The most a reach may be and still be listed: 8 cells of 2 m a side, 64, from the
        // origin (a disc of 6.5 m, and one of 6.8 m with the margin still inside them).
        for radius in [6.5, 6.8] {
            assert_eq!(
                cells_of_reach(0.0, 0.0, radius),
                Some(([-4, -4], [3, 3])),
                "{radius} m"
            );
        }
        // A giant, and a character that stands nowhere: found in every cell, and a look at
        // their reach walks every character.
        assert_eq!(cells_of_reach(0.0, 0.0, 10.0), None);
        assert_eq!(cells_of_reach(f64::NAN, 0.0, 0.3), None);
        assert_eq!(cells_of_reach(0.0, f64::INFINITY, 0.3), None);
        assert_eq!(cells_of_reach(0.0, 0.0, f64::NAN), None);
    }

    #[test]
    fn a_look_takes_the_characters_of_its_cells_once_and_those_found_everywhere() {
        let walked = |x: f64, z: f64, radius: f64| Walked {
            id: EntityId(7),
            from: [x, z],
            intent: Intent {
                speed: 1.0,
                dir: (0.0, 1.0),
                waiting: false,
                waits_for: None,
            },
            walks_the_mesh: false,
            feet: 0.0,
            height: 1.8,
            radius,
        };
        let list = Nearby {
            // Sorted by cell, then by character, as the list is made.
            entries: vec![
                ([0, 0], EntityId(5)),
                ([0, 0], EntityId(3)),
                ([0, 0], EntityId(9)),
                ([0, 1], EntityId(2)),
                ([1, 0], EntityId(4)),
            ],
            everywhere: vec![EntityId(1)],
            looked: 6,
        };
        let mut out = vec![EntityId(100)];
        assert!(list.around(&walked(0.5, 0.5, 0.3), &mut out));
        assert_eq!(
            out,
            vec![EntityId(1), EntityId(3), EntityId(5), EntityId(9)]
        );
        // Over the line between two cells: both, each character once.
        assert!(list.around(&walked(1.9, 0.5, 0.3), &mut out));
        assert_eq!(
            out,
            vec![
                EntityId(1),
                EntityId(3),
                EntityId(4),
                EntityId(5),
                EntityId(9)
            ]
        );
        // A giant's reach, and nowhere: the list does not answer; the caller walks.
        assert!(!list.around(&walked(0.5, 0.5, 10.0), &mut out));
        assert!(out.is_empty());
        assert!(!list.around(&walked(f64::NAN, 0.5, 0.3), &mut out));
        assert_eq!(list.looked, 6);
    }
}
