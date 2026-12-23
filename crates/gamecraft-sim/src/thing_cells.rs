//! The things a looker sees, by cell: what a question of who sees what looks at
//! (`perception`, *Things*).
//!
//! The simulation lists its things ([`crate::Sim::things`]): on a town of 300 000 entities
//! 260 000 of them, and a question that measured each against the eye looked at them all to
//! find the dozen within its sight. This is the same list by place: each thing in the cell of
//! a uniform grid over the ground plane (cells of [`crate::index::CELL_M`], the spatial
//! index's) that holds its middle ([`crate::aim::aim_point`], the point the question
//! measures to), so that a question visits the cells its sight range covers
//! ([`ThingCells::near`]).
//!
//! The spatial index ([`crate::index`]) cannot stand in: it holds what a ray or a character
//! can meet, by footprint, and a zone, an interactable or a light without a shape has none.
//!
//! - **Derived, never in the document or the hash.** Made from the world and the list of
//!   things when the world is taken over whole ([`ThingCells::build`]), and brought up to date
//!   by a listed take-over for the entities that differ ([`ThingCells::update`]).
//! - **Exact without knowing who moves.** The index keeps the world it was made for
//!   (`as_of`: a copy of the world shares its entities, so it costs a reference). A thing
//!   that is the very entity of that world stands where the index has it. What the ticks
//!   changed since (a rigid body that fell, a door that swung, a child a vehicle carried, a
//!   magazine that left and came back, whatever a later change of the simulation moves) is
//!   not the same entity any more, and the world lists those in proportion to their number
//!   ([`World::changes_since`]): a question takes the things among them as they are, wherever
//!   they stand now, next to the things of its cells. So no part of the simulation that moves
//!   an entity has to tell this index.
//! - **The same answer as the list gave.** [`ThingCells::near`] gives a superset of the
//!   things within the reach, in id order, each once; the question tests each as it tested
//!   every thing before, with the same code, and what it finds it sorts itself. A thing
//!   whose middle is not finite or lies beyond [`MAX_CELL_COORDINATE_M`] is found by every
//!   question, and a question whose eye or reach is not finite or beyond it, whose reach
//!   covers more cells than four times the things, or whose world cannot be compared with
//!   the index's, gets no answer here and reads the whole list: as slow as before and as
//!   exact.
//!
//! Deterministic: a `BTreeMap` of cells, each cell in id order, the candidates sorted; no
//! hash map.

use std::collections::BTreeMap;

use gamecraft_world::{Entity, EntityId, World};

use crate::aim::aim_point;
use crate::derived::{Derived, Elements};
use crate::index::CELL_M;

/// The square a question covers is grown by this on every side, metres. The question
/// measures in floating point (`sqrt(dx² + dy² + dz²) <= range`), and the square's edges and
/// a thing's cell are computed in floating point too: within [`MAX_CELL_COORDINATE_M`] they
/// disagree by rounding errors of well under a micrometre, never by a centimetre, so a thing
/// the question would count is never in a cell it does not visit.
pub const MARGIN_M: f64 = 0.01;
/// The farthest from the origin, along x or z, that a thing is entered in a cell and that an
/// eye asks the cells, metres. Up to here a `f64` resolves a quarter of a micrometre, which
/// [`MARGIN_M`] covers 40 000 times over; a thing beyond it is found by every question, and
/// an eye beyond it reads the whole list.
pub const MAX_CELL_COORDINATE_M: f64 = 1.0e9;

/// Where a thing is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// In this cell: `[floor(x / CELL_M), floor(z / CELL_M)]` of its middle.
    Cell([i64; 2]),
    /// By every question: its middle is not finite or beyond [`MAX_CELL_COORDINATE_M`].
    Everywhere,
}

/// The cell coordinate of `v` metres, for `|v| <= MAX_CELL_COORDINATE_M` (a few ten million cells
/// from the origin: far inside an `i64`).
fn cell(v: f64) -> i64 {
    (v / CELL_M).floor() as i64
}

/// Where the thing `entity` is found: by its middle, the point a question measures to.
fn place_of(entity: &Entity) -> Place {
    let [x, _, z] = aim_point(entity);
    // A NaN compares false: found everywhere.
    if x.abs() <= MAX_CELL_COORDINATE_M && z.abs() <= MAX_CELL_COORDINATE_M {
        Place::Cell([cell(x), cell(z)])
    } else {
        Place::Everywhere
    }
}

/// Puts `id` into the id-ordered `list`, once.
fn put(list: &mut Vec<EntityId>, id: EntityId) {
    let at = list.partition_point(|&there| there < id);
    if list.get(at) != Some(&id) {
        list.insert(at, id);
    }
}

/// Takes `id` out of the id-ordered `list`.
fn take(list: &mut Vec<EntityId>, id: EntityId) {
    let at = list.partition_point(|&there| there < id);
    if list.get(at) == Some(&id) {
        list.remove(at);
    }
}

/// The things of a simulation by the cell their middle lies in (the module docs).
#[derive(Clone, Debug, Default)]
pub(crate) struct ThingCells {
    /// The world the cells are as: each member is found where its entity of this world has
    /// its middle. `None` before the first take-over: nothing is held, and a question reads
    /// the list.
    as_of: Option<World>,
    /// The members by place, shared by the copies of the simulation until a thing of one of
    /// them changes place: a take-over that moves none only brings `as_of` along.
    held: Derived<Held>,
}

/// The members of the cells.
#[derive(Clone, Debug, Default)]
struct Held {
    /// The members of each cell, in id order; no empty cell.
    cells: BTreeMap<[i64; 2], Vec<EntityId>>,
    /// The members found by every question ([`Place::Everywhere`]), in id order.
    everywhere: Vec<EntityId>,
}

impl Elements for Held {
    fn elements(&self) -> usize {
        self.cells.values().map(Vec::len).sum::<usize>() + self.everywhere.len()
    }
}

impl Held {
    /// Whether `id` is entered at `place`.
    fn has(&self, place: Place, id: EntityId) -> bool {
        let list = match place {
            Place::Cell(at) => self.cells.get(&at),
            Place::Everywhere => Some(&self.everywhere),
        };
        list.is_some_and(|list| list.binary_search(&id).is_ok())
    }

    /// Enters `id` at `place`.
    fn put_in(&mut self, place: Place, id: EntityId) {
        match place {
            Place::Cell(at) => put(self.cells.entry(at).or_default(), id),
            Place::Everywhere => put(&mut self.everywhere, id),
        }
    }

    /// Takes `id` out of `place`, where it was entered (nothing when it was not).
    fn take_out(&mut self, place: Place, id: EntityId) {
        match place {
            Place::Cell(at) => {
                if let Some(list) = self.cells.get_mut(&at) {
                    take(list, id);
                    if list.is_empty() {
                        self.cells.remove(&at);
                    }
                }
            }
            Place::Everywhere => take(&mut self.everywhere, id),
        }
    }
}

impl ThingCells {
    /// The cells of `things` (the simulation's list, in id order) as they stand in `world`.
    pub(crate) fn build(world: &World, things: &[EntityId]) -> ThingCells {
        let mut held = Held::default();
        for &id in things {
            if let Some(entity) = world.entity(id) {
                held.put_in(place_of(entity), id);
            }
        }
        ThingCells {
            as_of: Some(world.clone()),
            held: Derived::new(held),
        }
    }

    /// Brings the cells to `world` and its list of `things`: every entity that is not the
    /// very one of the world the cells were as (what a change touched and what the ticks
    /// moved since), and every one of `listed_again` (the entities whose place in the list of
    /// things was decided again, in case one of them is the very entity it was), is taken out
    /// of where it was and, when it is a thing of `world`, put where it is now. Built again
    /// when the two worlds cannot be compared entity by entity. The result is what
    /// [`ThingCells::build`] gives.
    pub(crate) fn update(&mut self, world: &World, things: &[EntityId], listed_again: &[EntityId]) {
        let Some(as_of) = self.as_of.as_ref() else {
            *self = ThingCells::build(world, things);
            return;
        };
        let Some(changes) = world.changes_since(as_of) else {
            *self = ThingCells::build(world, things);
            return;
        };
        // Where each was: read before anything is put back, off the world the cells are as.
        let mut moved: BTreeMap<EntityId, Option<Place>> = BTreeMap::new();
        for id in changes
            .touched()
            .into_iter()
            .chain(listed_again.iter().copied())
        {
            moved
                .entry(id)
                .or_insert_with(|| as_of.entity(id).map(place_of));
        }
        for (id, was) in moved {
            let was = was.filter(|&place| self.held.has(place, id));
            let is = things
                .binary_search(&id)
                .ok()
                .and_then(|_| world.entity(id))
                .map(place_of);
            if was == is {
                continue;
            }
            let held = self.held.own();
            if let Some(was) = was {
                held.take_out(was, id);
            }
            if let Some(is) = is {
                held.put_in(is, id);
            }
        }
        self.as_of = Some(world.clone());
    }

    /// The things of `things` (the simulation's list) that may have their middle within
    /// `reach` metres of the point `centre` (x, z) of the ground plane, as they stand in
    /// `world`, the running world: a superset of those that have, in id order, each once.
    /// The members of the cells the square around `centre` touches, those found everywhere,
    /// and the things among the entities of `world` that are not the very ones of the world
    /// the cells are as (they may stand anywhere now).
    ///
    /// `None` when the whole list is to be read instead: `centre` or `reach` is not finite,
    /// negative or beyond [`MAX_CELL_COORDINATE_M`], the square touches more cells than four
    /// times the things (64 at least), or `world` cannot be compared with the cells' entity
    /// by entity.
    pub(crate) fn near(
        &self,
        world: &World,
        things: &[EntityId],
        centre: [f64; 2],
        reach: f64,
    ) -> Option<Vec<EntityId>> {
        let as_of = self.as_of.as_ref()?;
        let [x, z] = centre;
        let within = |v: f64| v.abs() <= MAX_CELL_COORDINATE_M;
        if !(within(x) && within(z) && (0.0..=MAX_CELL_COORDINATE_M).contains(&reach)) {
            return None;
        }
        let reach = reach + MARGIN_M;
        let (from, to) = (
            [cell(x - reach), cell(z - reach)],
            [cell(x + reach), cell(z + reach)],
        );
        // How many cells from `a` to `b`, both counted.
        let span = |a: i64, b: i64| u128::try_from(i128::from(b) - i128::from(a) + 1).ok();
        let touched = span(from[0], to[0])?.saturating_mul(span(from[1], to[1])?);
        let most = things.len().saturating_mul(4).max(64);
        if touched > most as u128 {
            return None;
        }
        let changes = world.changes_since(as_of)?;
        let mut out = Vec::new();
        for cx in from[0]..=to[0] {
            for cz in from[1]..=to[1] {
                if let Some(list) = self.held.cells.get(&[cx, cz]) {
                    out.extend_from_slice(list);
                }
            }
        }
        out.extend_from_slice(&self.held.everywhere);
        out.extend(
            changes
                .changed
                .into_iter()
                .filter(|id| things.binary_search(id).is_ok()),
        );
        out.sort_unstable();
        out.dedup();
        Some(out)
    }

    /// What the cells hold: each cell with its members in id order, the cells in order, and
    /// last, under `None`, the members found by every question when there are any. The same
    /// however the cells were made or brought up to date, so two of them are compared on it.
    pub(crate) fn holds(&self) -> Vec<(Option<[i64; 2]>, Vec<EntityId>)> {
        let mut out: Vec<(Option<[i64; 2]>, Vec<EntityId>)> = self
            .held
            .cells
            .iter()
            .map(|(at, list)| (Some(*at), list.clone()))
            .collect();
        if !self.held.everywhere.is_empty() {
            out.push((None, self.held.everywhere.clone()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Zone};

    fn zone_at(world: &mut World, at: [f64; 3]) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: "zone".into(),
                position: at,
                components: vec![Component::Zone(Zone::default())],
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// A thing is in the cell of its middle, the cells' edges are the spatial index's, and a
    /// thing far beyond any world, or nowhere, is found by every question.
    #[test]
    fn a_thing_is_in_the_cell_of_its_middle() {
        let mut world = World::new("cells", 1);
        let a = zone_at(&mut world, [1.0, 0.0, 1.0]);
        let b = zone_at(&mut world, [-0.5, 0.0, 31.9]);
        let c = zone_at(&mut world, [32.0, 5.0, -64.0]);
        // A world refuses a place that far; a running one is only promised finite numbers.
        let far = zone_at(&mut world, [0.0, 0.0, 0.0]);
        world.entity_mut(far).unwrap().position = [2.0e9, 0.0, 0.0];
        let nowhere = zone_at(&mut world, [0.0, 0.0, 0.0]);
        world.entity_mut(nowhere).unwrap().position = [0.0, 0.0, f64::NAN];
        let things = [a, b, c, far, nowhere];
        let cells = ThingCells::build(&world, &things);
        assert_eq!(
            cells.holds(),
            vec![
                (Some([-1, 0]), vec![b]),
                (Some([0, 0]), vec![a]),
                (Some([1, -2]), vec![c]),
                (None, vec![far, nowhere]),
            ]
        );
        // Around the origin: the two by it and the far one, not the one a cell away.
        assert_eq!(
            cells.near(&world, &things, [0.0, 0.0], 2.0),
            Some(vec![a, b, far, nowhere])
        );
        // The margin: a reach that ends a millimetre short of a cell's edge visits the next
        // cell too.
        assert_eq!(
            cells.near(&world, &things, [31.0, -33.0], 0.999),
            Some(vec![c, far, nowhere])
        );
        assert_eq!(
            cells.near(&world, &things, [31.0, -33.0], 0.9),
            Some(vec![far, nowhere])
        );
        assert_eq!(
            cells.near(&world, &things, [16.0, 16.0], 1.0),
            Some(vec![a, far, nowhere])
        );
    }

    /// Hostile eyes and reaches read the whole list (`None`), and never panic.
    #[test]
    fn hostile_questions_read_the_whole_list() {
        let mut world = World::new("cells", 1);
        let a = zone_at(&mut world, [1.0, 0.0, 1.0]);
        let things = [a];
        let cells = ThingCells::build(&world, &things);
        for (centre, reach) in [
            ([f64::NAN, 0.0], 1.0),
            ([0.0, f64::INFINITY], 1.0),
            ([0.0, 0.0], f64::NAN),
            ([0.0, 0.0], f64::INFINITY),
            ([0.0, 0.0], -1.0),
            ([1.0e300, 0.0], 1.0),
            ([0.0, -2.0e9], 1.0),
            ([0.0, 0.0], 2.0e9),
            // More cells than four times the things, and than 64.
            ([0.0, 0.0], 1.0e6),
        ] {
            assert_eq!(
                cells.near(&world, &things, centre, reach),
                None,
                "{centre:?} {reach}"
            );
        }
        // At the edge of what the cells answer.
        assert_eq!(
            cells.near(&world, &things, [1.0e9, -1.0e9], 0.0),
            Some(Vec::new())
        );
        // Before the first take-over nothing is held.
        assert_eq!(
            ThingCells::default().near(&world, &things, [0.0, 0.0], 1.0),
            None
        );
    }

    /// An entity that is not the one the cells were made for is a candidate wherever it
    /// stands, and an update puts it where it is: the same cells as a build gives.
    #[test]
    fn what_changed_is_found_and_an_update_is_a_build() {
        let mut world = World::new("cells", 1);
        let a = zone_at(&mut world, [1.0, 0.0, 1.0]);
        let b = zone_at(&mut world, [500.0, 0.0, 500.0]);
        let c = zone_at(&mut world, [900.0, 0.0, 900.0]);
        let mut things = vec![a, b, c];
        let mut cells = ThingCells::build(&world, &things);
        let mut later = world.clone();
        // `b` moved next to `a`, `c` left the world.
        later.entity_mut(b).unwrap().position = [2.0, 0.0, 2.0];
        later.remove_entity(c).unwrap();
        // Asked where `b` was and where it is: found both times; `c` is listed (the caller
        // looks it up in the world and finds nothing).
        assert_eq!(
            cells.near(&later, &things, [0.0, 0.0], 5.0),
            Some(vec![a, b])
        );
        assert_eq!(
            cells.near(&later, &things, [500.0, 500.0], 5.0),
            Some(vec![b])
        );
        // The take-over: `c` left the list, `d` is new.
        let d = zone_at(&mut later, [-40.0, 0.0, 0.0]);
        things = vec![a, b, d];
        cells.update(&later, &things, &[]);
        assert_eq!(cells.holds(), ThingCells::build(&later, &things).holds());
        assert_eq!(
            cells.holds(),
            vec![(Some([-2, 0]), vec![d]), (Some([0, 0]), vec![a, b])]
        );
        assert_eq!(
            cells.near(&later, &things, [500.0, 500.0], 5.0),
            Some(Vec::new())
        );
        // An entity that left the list while it is the very one it was (`listed_again`).
        things = vec![b, d];
        cells.update(&later, &things, &[a]);
        assert_eq!(cells.holds(), ThingCells::build(&later, &things).holds());
        assert_eq!(cells.near(&later, &things, [0.0, 0.0], 5.0), Some(vec![b]));
    }
}
