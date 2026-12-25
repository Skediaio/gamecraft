//! The deformation layer of a running world: the ruts its wheels left in soft ground
//! (`docs/design/vehicle-dynamics.md`, *Step 4*).
//!
//! The ground a wheel sinks into is a grid of square cells, [`RUT_CELL_M`] to a side, counted
//! from the origin of the ground plane. A cell that a wheel pressed keeps how deep the ground
//! sank there, the pressure that sank it, the tick it was last pressed at and how fast it
//! springs back; a wheel that presses less than a cell has carried sinks no further, however
//! narrow or hard its tyre is, and pays no compaction for the depth that was already there.
//!
//! The layer is state of the running world (AGENTS.md rule 6): it is hashed with it, a save
//! replays it with the run, and the document holds it only where a session keeps the result.
//! Its cells are visited in the order of their index, never that of a hash table.
//!
//! **The cap.** A layer keeps at most [`DEFORMATION_CELLS_MAX`] cells. A rut past that
//! replaces the one pressed longest ago, and the layer counts how many it dropped: a world
//! that is driven over for hours keeps its last 4 km of two wheel tracks and never grows. The
//! limit is a number of cells because each is a fixed cost, and the oldest goes first because
//! a rut nobody drove over for the longest is the one the recovery would have taken soonest.
//!
//! **The recovery** is lazy and exact: a cell springs back `recovery_mps` metres a second
//! from the tick it was written, worked out when it is read, so no cell is rewritten until a
//! wheel presses it or it has sprung back whole and is dropped.

use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::limits::DEFORMATION_CELLS_MAX;
use gamecraft_world::{Deformation, RutCell};

use crate::DT;

/// How far the ground stays sank in a cell that was pressed, with what the layer needs to
/// know of it from tick to tick.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Live {
    /// How deep the ground sank, metres, as it was written.
    depth_m: f64,
    /// The ground pressure that sank it, pascals: a wheel that presses less sinks no further.
    pressure_pa: f64,
    /// The tick it was last stood in: the cell that was stood in longest ago is replaced
    /// first at the cap. Not hashed: a wheel that stands in a rut renews it every tick.
    written: u64,
    /// How fast it springs back, metres per second, of the ground that was pressed.
    recovery_mps: f64,
}

/// A cell of the layer as it stands, for a host that draws or reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RutRead {
    /// The cell, as `[ix, iz]`.
    pub cell: [i64; 2],
    /// How deep the ground is sank there now, metres.
    pub depth_m: f64,
    /// The pressure that sank it, pascals.
    pub pressure_pa: f64,
}

/// The deformation layer of a running world: the cells its wheels pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Ruts {
    /// The cells that have not sprung back, by their index: visited in that order.
    cells: BTreeMap<[i64; 2], Live>,
    /// How many cells the cap dropped.
    evicted: u64,
    /// How many times the layer changed: what a host compares to know whether to draw again.
    revision: u64,
    /// Which layer the revision counts for; no part of the state.
    origin: crate::LayerOrigin,
}

/// The mark of the layer in the state hash.
pub const HASH_MARK_RUTS: u64 = 0x_5275_7473_4DE4_0001;

impl Ruts {
    /// An empty layer.
    pub fn empty() -> Ruts {
        Ruts {
            cells: BTreeMap::new(),
            evicted: 0,
            revision: 0,
            origin: crate::LayerOrigin::default(),
        }
    }

    /// The layer a document keeps: its cells as it wrote them, sprung back from the start,
    /// each at the recovery it kept (since 2026-12-21; a cell without one, as every document
    /// wrote before, takes the engine's mud's). A document without a layer gives an empty
    /// one.
    pub fn from_document(deformation: Option<&Deformation>) -> Ruts {
        let Some(deformation) = deformation else {
            return Ruts::empty();
        };
        let mud = gamecraft_world::SoftGround::MUD.recovery_mps;
        let mut ruts = Ruts::empty();
        for kept in deformation.cells.iter().take(DEFORMATION_CELLS_MAX) {
            ruts.cells.insert(
                kept.cell,
                Live {
                    depth_m: kept.depth_m,
                    pressure_pa: kept.pressure_pa,
                    written: 0,
                    recovery_mps: kept.recovery_mps.unwrap_or(mud),
                },
            );
        }
        ruts.revision = 1;
        ruts
    }

    /// Whether no cell is pressed.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// How many cells are pressed.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// How many cells the cap dropped since the world started.
    pub fn evicted(&self) -> u64 {
        self.evicted
    }

    /// The most cells the layer keeps ([`DEFORMATION_CELLS_MAX`]).
    pub const fn cap() -> usize {
        DEFORMATION_CELLS_MAX
    }

    /// How many times the layer changed since it was made.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Which layer [`Ruts::revision`] counts for: a host that drew the layer compares both
    /// before it reads the cells again.
    pub fn origin(&self) -> &crate::LayerOrigin {
        &self.origin
    }

    /// How deep the ground is sank in `cell` at `tick`, metres: 0 where no wheel went and
    /// where the rut has sprung back whole.
    pub fn depth_at(&self, cell: [i64; 2], tick: u64) -> f64 {
        self.cells
            .get(&cell)
            .map_or(0.0, |live| Self::recovered(live, tick))
    }

    /// A cell's depth at `tick`: what was written less what sprung back since it was, never
    /// below nothing. A tick before the one it was written at (a layer a document kept, read
    /// before the run's first tick) springs back nothing.
    fn recovered(live: &Live, tick: u64) -> f64 {
        let since = tick.saturating_sub(live.written);
        (live.depth_m - live.recovery_mps * DT * since as f64).max(0.0)
    }

    /// Presses `cell` to `depth_m` under `pressure_pa`, written at `tick`. A press deeper
    /// than the cell stands (as it is at `tick`) writes the new depth and starts its
    /// recovery from `tick`; a press that sinks no further holds the rut as it is, and its
    /// recovery waits from `tick` (a wheel that stands in a rut keeps it from springing
    /// back, and the rut of a parked car holds still, so the state does). A number that is
    /// not a positive finite one presses nothing. A new cell past the cap replaces the one
    /// stood in longest ago.
    pub fn press(
        &mut self,
        cell: [i64; 2],
        depth_m: f64,
        pressure_pa: f64,
        recovery_mps: f64,
        tick: u64,
    ) {
        if !(depth_m.is_finite() && depth_m > 0.0 && pressure_pa.is_finite() && pressure_pa > 0.0) {
            return;
        }
        let recovery_mps = if recovery_mps.is_finite() && recovery_mps >= 0.0 {
            recovery_mps
        } else {
            0.0
        };
        match self.cells.get_mut(&cell) {
            Some(live) => {
                if depth_m > Self::recovered(live, tick) {
                    // More of the ground than there is now. A rut that springs back and is
                    // stood in again before it is gone is not a new rut: its depth is what
                    // this press left, and the layer only counts a change when something
                    // it keeps moved.
                    if depth_m != live.depth_m
                        || pressure_pa > live.pressure_pa
                        || recovery_mps != live.recovery_mps
                    {
                        self.revision = self.revision.wrapping_add(1);
                    }
                    live.depth_m = depth_m;
                    live.pressure_pa = pressure_pa.max(live.pressure_pa);
                    live.recovery_mps = recovery_mps;
                }
                // Deeper or not, the rut was stood in at this tick.
                live.written = tick;
            }
            None => {
                self.cells.insert(
                    cell,
                    Live {
                        depth_m,
                        pressure_pa,
                        written: tick,
                        recovery_mps,
                    },
                );
                // The cap: the cell stood in longest ago makes room.
                while self.cells.len() > DEFORMATION_CELLS_MAX {
                    let oldest = self
                        .cells
                        .iter()
                        .min_by_key(|(cell, live)| (live.written, *cell))
                        .map(|(cell, _)| *cell);
                    match oldest {
                        Some(oldest) => {
                            self.cells.remove(&oldest);
                            self.evicted = self.evicted.wrapping_add(1);
                        }
                        None => break,
                    }
                }
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }

    /// Drops the cells that have sprung back whole by `tick`: called once a tick.
    pub fn recover(&mut self, tick: u64) {
        let before = self.cells.len();
        self.cells
            .retain(|_, live| Self::recovered(live, tick) > 0.0);
        if self.cells.len() != before {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The cells as they stand at `tick`, in the order of their index.
    pub fn read<'a>(&'a self, tick: u64) -> impl Iterator<Item = RutRead> + 'a {
        self.cells.iter().map(move |(cell, live)| RutRead {
            cell: *cell,
            depth_m: Self::recovered(live, tick),
            pressure_pa: live.pressure_pa,
        })
    }

    /// The layer as a document keeps it: its cells as they stand at `tick`, each with how
    /// fast it springs back where that is not the engine's mud's (so the next run springs
    /// back as this one would have), `None` where none is pressed.
    pub fn document(&self, tick: u64) -> Option<Deformation> {
        if self.cells.is_empty() {
            return None;
        }
        let mud = gamecraft_world::SoftGround::MUD.recovery_mps;
        Some(Deformation {
            cells: self
                .cells
                .iter()
                .map(|(cell, live)| RutCell {
                    cell: *cell,
                    depth_m: Self::recovered(live, tick),
                    pressure_pa: live.pressure_pa,
                    recovery_mps: (live.recovery_mps != mud).then_some(live.recovery_mps),
                })
                .collect(),
        })
    }

    /// Feeds the layer to `hasher`: every cell in the order of its index with its depth,
    /// pressure and recovery. The tick a rut was last stood in is left out: a wheel that
    /// stands in a rut renews it every tick, and a parked car's state holds still, as on
    /// firm ground.
    pub fn write_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u64(self.cells.len() as u64);
        for (cell, live) in &self.cells {
            hasher.write_i64(cell[0]);
            hasher.write_i64(cell[1]);
            hasher.write_f64(live.depth_m);
            hasher.write_f64(live.pressure_pa);
            hasher.write_f64(live.recovery_mps);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(cells: &[[i64; 2]]) -> Ruts {
        let mut ruts = Ruts::empty();
        for cell in cells {
            ruts.press(*cell, 0.05, 100_000.0, 0.001, 0);
        }
        ruts
    }

    #[test]
    fn a_pressed_cell_keeps_its_depth_its_pressure_and_the_tick_it_was_written_at() {
        let mut ruts = Ruts::empty();
        assert!(ruts.is_empty());
        assert_eq!(ruts.depth_at([0, 0], 100), 0.0);
        ruts.press([0, 0], 0.05, 120_000.0, 0.001, 10);
        assert_eq!(ruts.len(), 1);
        assert_eq!(ruts.depth_at([0, 0], 10), 0.05);
        // A second press that sinks no further keeps the depth and the pressure, and holds
        // the rut: its recovery waits from the tick the wheel last stood in it.
        ruts.press([0, 0], 0.03, 90_000.0, 0.001, 20);
        assert_eq!(ruts.read(20).next().unwrap().pressure_pa, 120_000.0);
        assert_eq!(ruts.depth_at([0, 0], 20), 0.05);
        let deep = ruts.depth_at([0, 0], 20 + 30);
        // Half a second at a millimetre a second: half a millimetre sprung back.
        assert!((deep - 0.0495).abs() < 1e-9, "{deep}");
        // The held rut did not change the layer: a hash of it is the hash of the one press.
        let mut held = StateHasher::new();
        ruts.write_hash(&mut held);
        let mut once = Ruts::empty();
        once.press([0, 0], 0.05, 120_000.0, 0.001, 10);
        let mut first = StateHasher::new();
        once.write_hash(&mut first);
        assert_eq!(held.finish(), first.finish());
        // A deeper press restarts the recovery from its tick and raises the pressure.
        ruts.press([0, 0], 0.08, 150_000.0, 0.001, 40);
        assert_eq!(ruts.depth_at([0, 0], 40), 0.08);
        assert_eq!(ruts.depth_at([0, 0], 70), 0.0795);
        // A tick before the one it was written at springs nothing back.
        assert_eq!(ruts.depth_at([0, 0], 0), 0.08);
        // Nothing that is not a positive number presses anything.
        ruts.press([1, 0], 0.0, 1.0, 0.001, 0);
        ruts.press([1, 0], 0.1, f64::NAN, 0.001, 0);
        ruts.press([2, 0], f64::INFINITY, 1.0, 0.001, 0);
        assert_eq!(ruts.len(), 1);
    }

    #[test]
    fn a_cell_springs_back_exactly_and_is_dropped_once_it_has_whole() {
        let mut ruts = Ruts::empty();
        ruts.press([0, 0], 0.05, 100_000.0, 0.001, 0);
        ruts.press([1, 0], 0.02, 90_000.0, 0.002, 0);
        // 0.05 m at 1 mm/s: gone in 50 s; 0.02 m at 2 mm/s in 10 s.
        assert!((ruts.depth_at([0, 0], 300) - 0.045).abs() < 1e-9);
        assert!((ruts.depth_at([1, 0], 300) - 0.01).abs() < 1e-9);
        let gone = (0.05 / 0.001 / DT) as u64;
        assert!(ruts.depth_at([0, 0], gone - 2) > 0.0);
        assert_eq!(ruts.depth_at([0, 0], gone + 2), 0.0);
        assert_eq!(ruts.depth_at([1, 0], gone), 0.0);
        let revision = ruts.revision();
        ruts.recover(gone / 2);
        assert_eq!(ruts.len(), 1);
        assert!(ruts.revision() > revision);
        let revision = ruts.revision();
        ruts.recover(gone / 2 + 1);
        assert_eq!(ruts.revision(), revision, "nothing left to drop");
        ruts.recover(gone + 2);
        assert!(ruts.is_empty());
    }

    #[test]
    fn a_layer_is_read_in_the_order_of_its_cells_and_written_as_it_stands() {
        let ruts = layer(&[[3, 0], [-1, 2], [0, 0], [0, 1]]);
        let cells: Vec<[i64; 2]> = ruts.read(0).map(|read| read.cell).collect();
        assert_eq!(cells, [[-1, 2], [0, 0], [0, 1], [3, 0]]);
        let document = ruts.document(0).unwrap();
        let cells: Vec<[i64; 2]> = document.cells.iter().map(|kept| kept.cell).collect();
        assert_eq!(cells, [[-1, 2], [0, 0], [0, 1], [3, 0]]);
        assert_eq!(Ruts::empty().document(0), None);
        // Round trip: the document's cells are the layer's, sprung back from the start, each
        // at the recovery it was pressed with (0.001 here, the engine's snow; since
        // 2026-12-21, before every cell took the mud's).
        let back = Ruts::from_document(Some(&document));
        assert_eq!(back.len(), 4);
        assert_eq!(back.depth_at([3, 0], 0), 0.05);
        assert_eq!(back.depth_at([3, 0], 600), 0.05 - 0.001 * DT * 600.0);
        assert_eq!(back.read(0).next().unwrap().pressure_pa, 100_000.0);
        assert!(Ruts::from_document(None).is_empty());
    }

    #[test]
    fn past_the_cap_the_oldest_rut_is_dropped_and_counted() {
        let mut ruts = Ruts::empty();
        for i in 0..(DEFORMATION_CELLS_MAX as i64 + 10) {
            ruts.press([i, 0], 0.01, 100_000.0, 0.0, 0);
        }
        assert_eq!(ruts.len(), DEFORMATION_CELLS_MAX);
        assert_eq!(ruts.evicted(), 10);
        assert_eq!(
            ruts.depth_at([10, 0], 0),
            0.01,
            "the eleventh cell is the oldest kept"
        );
        assert_eq!(ruts.depth_at([9, 0], 0), 0.0, "the tenth made room");
        // A cell pressed deeper is the most recent: the next press drops the eleventh.
        ruts.press([10, 0], 0.02, 100_000.0, 0.0, 1);
        ruts.press([-1, 0], 0.01, 100_000.0, 0.0, 1);
        assert_eq!(ruts.evicted(), 11);
        assert_eq!(ruts.depth_at([10, 0], 1), 0.02);
        assert_eq!(ruts.depth_at([11, 0], 1), 0.0);
        assert_eq!(ruts.len(), DEFORMATION_CELLS_MAX);
    }

    #[test]
    fn the_hash_covers_every_cell() {
        use gamecraft_math::StateHasher;
        let hash = |ruts: &Ruts| {
            let mut hasher = StateHasher::new();
            ruts.write_hash(&mut hasher);
            hasher
        };
        let a = hash(&layer(&[[0, 0], [1, 0]]));
        let again = hash(&layer(&[[0, 0], [1, 0]]));
        assert_eq!(a.finish(), again.finish());
        // The same cells pressed in another order: the same state. Which was pressed first
        // only decides which the cap drops, and a run that presses in another order is
        // another run.
        let b = hash(&layer(&[[1, 0], [0, 0]]));
        assert_eq!(a.finish(), b.finish());
        let c = hash(&layer(&[[0, 0], [1, 1]]));
        assert_ne!(a.finish(), c.finish());
        let empty = hash(&Ruts::empty());
        assert_ne!(empty.finish(), a.finish());
        let mut deeper = layer(&[[0, 0], [1, 0]]);
        deeper.press([1, 0], 0.09, 100_000.0, 0.001, 5);
        assert_ne!(hash(&deeper).finish(), a.finish());
    }

    #[test]
    fn a_kept_layer_keeps_how_fast_its_cells_spring_back() {
        // Snow springs back twice as fast as mud. A cell pressed on snow, kept in a document
        // and read back, goes on springing back as it would have in the run it came from;
        // the layer writes how fast only where it is not the engine's mud's, so a document
        // of before reads as it did, and its cells take the mud's.
        use gamecraft_world::SoftGround;
        let snow = SoftGround::SNOW.recovery_mps;
        let mud = SoftGround::MUD.recovery_mps;
        let mut ruts = Ruts::empty();
        ruts.press([0, 0], 0.05, 120_000.0, snow, 10);
        ruts.press([1, 0], 0.05, 120_000.0, mud, 10);
        let document = ruts.document(10).expect("two cells are pressed");
        let cells = &document.cells;
        assert_eq!(cells.first().unwrap().recovery_mps, Some(snow));
        assert_eq!(
            cells.get(1).unwrap().recovery_mps,
            None,
            "the mud's is left out"
        );
        let back = Ruts::from_document(Some(&document));
        let on = 600;
        for (cell, recovery) in [([0, 0], snow), ([1, 0], mud)] {
            let kept = document
                .cells
                .iter()
                .find(|kept| kept.cell == cell)
                .map_or(0.0, |kept| kept.depth_m);
            let sprung = kept - recovery * DT * on as f64;
            let mine = ruts.depth_at(cell, 10 + on);
            let its = back.depth_at(cell, on);
            assert!((mine - sprung).abs() < 1e-12, "{cell:?}: {mine} in the run");
            assert!(
                (its - sprung).abs() < 1e-12,
                "{cell:?}: {its} in the new run, {sprung} in the run it came from"
            );
        }
        // A document of before: the cell takes the mud's.
        let old = Deformation {
            cells: vec![RutCell {
                cell: [0, 0],
                depth_m: 0.05,
                pressure_pa: 120_000.0,
                recovery_mps: None,
            }],
        };
        let ruts = Ruts::from_document(Some(&old));
        assert!((ruts.depth_at([0, 0], 600) - (0.05 - mud * DT * 600.0)).abs() < 1e-12);
    }
}
