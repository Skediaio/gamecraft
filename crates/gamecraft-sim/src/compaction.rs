//! The compaction of loose soil under the wheels of a running world (`docs/design/soil.md`,
//! *Compaction by wheels*).
//!
//! A wheel that sinks into the loose soil of the document packs it: the rut it stands in
//! reached so deep below the ground, and the soil it went through below the bed that is
//! already there keeps the share of its volume its soil keeps from then on
//! (`gamecraft_world::soil::compact_soil`; [`ShareOf`] says it per soil by name, as the
//! running world knows them). What a wheel reached is noted per sample of the
//! layer as the tick ends, for the wheel that sank further or rolled on: a wheel that stands
//! still in its rut adds nothing. The notes are state of the running world (AGENTS.md rule
//! 6): hashed with it, and read by the next wheel as if they were written, so a rut finds the
//! loose soil that is left and not what the document said before the wheel went.
//!
//! A note is the deepest rut below the ground as the document has it, and the ground gives
//! way when the note is written. So the wheels that go over a sample before that reach the
//! same soil and count once, and a rut as deep as the first one after it packs only what it
//! goes below the bed the first left (a fifth of the first where the bed kept four fifths):
//! pass after pass the ruts pack less, and never below the firm ground. A wheel answers the
//! ground it came onto (`vehicle_dynamics::LooseStand::share`), so its own rut does not
//! hold it up while it sinks.
//!
//! **Fewer writes.** The notes are written into the document, through
//! [`Sim::replace_world`](crate::Sim::replace_world) as a `soil.take` is, at most once every
//! [`WRITE_EVERY_TICKS`], and only at a sample where they settle the ground by at least
//! [`SOIL_COMPACT_MIN_SETTLE_M`]: what settles less stays noted until more comes over it. So
//! a haul road is redrawn per chunk and its collider rebuilt half a second at a time, where
//! the trucks went, and not per wheel and per tick.
//!
//! **The cap.** At most [`UNWRITTEN_SAMPLES_MAX`] samples are noted. Past it the ones that
//! settle less than the threshold go first (they are the least of the layer), then the one
//! reached least; the written part of the layer is never touched for room.
//!
//! The notes are visited in the order of their samples, never that of a hash table, and every
//! number is plain arithmetic on `f64`: the same on every platform.

use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::HeightField;
use gamecraft_world::limits::SOIL_COMPACT_MIN_SETTLE_M;
use gamecraft_world::soil::{ShareOf, SoilLayer};

/// How often, in ticks, the ruts' compaction is written into the soil layer: half a second.
/// A write is a change of the document under a running world: the ground of its samples is
/// rebuilt, the terrain collider with it and the chunks over them redrawn, so it is made at
/// a pace a picture keeps up with and not per wheel.
pub const WRITE_EVERY_TICKS: u64 = 30;

/// Most samples the unwritten ruts cover. The ruts of a track are three samples wide and one
/// every cell: 65 536 is a track 200 km long at 4 m cells, written out from under the wheels
/// every half a second long before.
pub const UNWRITTEN_SAMPLES_MAX: usize = 65_536;

/// How far a wheel rolls in a tick, metres, for its rut to reach the samples it rolls over
/// when it sinks no further: a tenth of a millimetre (6 mm/s). A wheel that stands still in
/// its rut reaches nothing new, and its sample is not noted again and again.
pub const ROLLED_M: f64 = 1.0e-4;

/// Marks the compaction the wheels noted and did not write yet, in the state hash.
pub const HASH_MARK_COMPACTION: u64 = 0xC0AC_7A47_C0AC_7A47;

/// The ruts the wheels of a running world reached in the loose soil, per sample, not yet
/// written into the document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compaction {
    /// How deep below the ground the ruts reached at a sample since the layer was written
    /// there, metres: the deepest of the ruts that went over it while the ground stood where
    /// the document says.
    reached: BTreeMap<[u32; 2], f64>,
    /// How many times the notes were written into the document: the work (AGENTS.md rule 18).
    writes: u64,
    /// How many samples those writes changed.
    samples: u64,
    /// How much the ground settled over them, cubic metres of loose soil gone.
    settled_m3: f64,
}

/// What one write of the notes changed ([`Compaction::write`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Written {
    /// How many samples it changed.
    pub samples: usize,
    /// How much the ground settled over them, cubic metres.
    pub settled_m3: f64,
}

/// The work of the compaction so far ([`Compaction::work`]), as `sim.state` says it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompactionWork {
    /// How many samples have a rut noted and not written.
    pub pending: usize,
    /// How many writes were made into the document.
    pub writes: u64,
    /// How many samples they changed.
    pub samples: u64,
    /// How much the ground settled over them, cubic metres.
    pub settled_m3: f64,
}

/// The area a sample owns, square metres: the cell's, times the cells that meet in it.
fn area_of(field: &HeightField, at: [u32; 2]) -> f64 {
    let sides = |i: usize, n: usize| usize::from(i > 0) + usize::from(i + 1 < n);
    let cell = field.cell_m();
    (sides(at[0] as usize, field.cols()) * sides(at[1] as usize, field.rows())) as f64 * cell * cell
        / 4.0
}

impl Compaction {
    /// Nothing noted.
    pub fn new() -> Compaction {
        Compaction::default()
    }

    /// Whether no sample has a rut noted.
    pub fn is_empty(&self) -> bool {
        self.reached.is_empty()
    }

    /// Forgets the notes: the layer they were taken on is gone.
    pub fn clear(&mut self) {
        self.reached.clear();
    }

    /// How deep the ruts reached at `at` since the layer was written there, metres; 0 where
    /// none did.
    pub fn depth_at(&self, at: [u32; 2]) -> f64 {
        self.reached.get(&at).copied().unwrap_or(0.0)
    }

    /// The work so far.
    pub fn work(&self) -> CompactionWork {
        CompactionWork {
            pending: self.reached.len(),
            writes: self.writes,
            samples: self.samples,
            settled_m3: self.settled_m3,
        }
    }

    /// Notes that a wheel's rut reached `depth_m` below the ground at world `x`, `z` of
    /// `field`, over `layer`: the samples of the triangle under the point that share in it,
    /// as the ground's height is shared between them. The rut is counted from the ground as
    /// the document has it, and the note of a sample is the deepest rut that went over it
    /// since the layer was written there: a wheel that sinks as deep as the one before it,
    /// into ground that did not give way yet, reaches the same soil and adds nothing.
    /// Nothing for a point outside the terrain, a rut that is no positive number, or a
    /// sample without loose soil. `keeps` says of a soil, by name, the share of its volume
    /// it keeps where a wheel packed it: what a note would settle is read with it.
    pub fn reach(
        &mut self,
        field: &HeightField,
        x: f64,
        z: f64,
        depth_m: f64,
        layer: Option<&SoilLayer>,
        keeps: ShareOf<'_>,
    ) {
        if !(depth_m.is_finite() && depth_m > 0.0 && x.is_finite() && z.is_finite()) {
            return;
        }
        let Some(layer) = layer.filter(|l| !l.is_empty()) else {
            return;
        };
        let Some(triangle) = field.triangle_at(x, z) else {
            return;
        };
        for ([col, row], share) in triangle {
            if !(share.is_finite() && share > 0.0) {
                continue;
            }
            let (Ok(col), Ok(row)) = (u32::try_from(col), u32::try_from(row)) else {
                continue;
            };
            let at = [col, row];
            let Some(sample) = layer.get(at) else {
                continue;
            };
            if !(sample.fill_m.is_finite() && sample.fill_m > 0.0) {
                continue;
            }
            if depth_m.max(self.depth_at(at)) == self.depth_at(at) {
                continue;
            }
            if self.reached.len() >= UNWRITTEN_SAMPLES_MAX && !self.reached.contains_key(&at) {
                self.make_room(layer, keeps);
            }
            if let Some(slot) = self.reached.get_mut(&at) {
                *slot = depth_m;
            } else if self.reached.len() < UNWRITTEN_SAMPLES_MAX {
                self.reached.insert(at, depth_m);
            }
        }
    }

    /// Makes room at the cap: the notes that would settle their sample by less than
    /// [`SOIL_COMPACT_MIN_SETTLE_M`] go first, then the least deep one.
    fn make_room(&mut self, layer: &SoilLayer, keeps: ShareOf<'_>) {
        self.reached.retain(|at, reach| {
            layer.get(*at).is_none_or(|s| {
                s.settlement_of(*reach, keeps(s.soil.as_deref().unwrap_or("earth")))
                    >= SOIL_COMPACT_MIN_SETTLE_M
            })
        });
        if self.reached.len() < UNWRITTEN_SAMPLES_MAX {
            return;
        }
        let least = self
            .reached
            .iter()
            .min_by(|a, b| a.1.total_cmp(b.1).then_with(|| a.0.cmp(b.0)))
            .map(|(at, _)| *at);
        if let Some(at) = least {
            self.reached.remove(&at);
        }
    }

    /// Writes the notes into a copy of `layer` where they settle the ground by at least
    /// `min_settle_m` (0 writes all of them); the notes written go, the others stay for the
    /// next write. `None` when nothing is written. The work is counted. `keeps` says of a
    /// soil, by name, the share of its volume it keeps where a wheel packed it, as
    /// [`Self::reach`] reads it.
    pub fn write(
        &mut self,
        layer: &SoilLayer,
        min_settle_m: f64,
        field: &HeightField,
        keeps: ShareOf<'_>,
    ) -> Option<(SoilLayer, Written)> {
        let mut after = layer.clone();
        let mut written = Vec::new();
        let mut settled_m3 = 0.0;
        for (&at, &reach) in &self.reached {
            let Some(sample) = layer.get(at) else {
                // The loose soil is gone from under the note: nothing to write.
                written.push(at);
                continue;
            };
            let share = keeps(sample.soil.as_deref().unwrap_or("earth"));
            let settled = sample.settlement_of(reach, share);
            if settled <= 0.0 || settled < min_settle_m {
                continue;
            }
            after.compact(at, reach, share);
            settled_m3 += settled * area_of(field, at);
            written.push(at);
        }
        if written.is_empty() {
            return None;
        }
        let samples = written.len();
        for at in &written {
            self.reached.remove(at);
        }
        self.writes = self.writes.saturating_add(1);
        self.samples = self.samples.saturating_add(samples as u64);
        self.settled_m3 += settled_m3;
        Some((
            after,
            Written {
                samples,
                settled_m3,
            },
        ))
    }

    /// The notes in the state hash: how many, then each sample's position and its depth, in
    /// the order of the samples.
    pub fn write_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u64(self.reached.len() as u64);
        for (at, reach) in &self.reached {
            hasher.write_u64(u64::from(at[0]));
            hasher.write_u64(u64::from(at[1]));
            hasher.write_f64(*reach);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE;
    use gamecraft_world::soil::SoilSample;
    use gamecraft_world::{Terrain, TerrainSource, World};

    /// The engine's share, for every soil: what a world that says nothing of it keeps.
    fn keeps() -> impl Fn(&str) -> f64 {
        |_: &str| SOIL_PACKED_VOLUME_SHARE
    }

    fn heaped() -> (World, HeightField) {
        let mut world = World::new("heap", 1);
        world.terrain = Some(Terrain::new(
            64.0,
            4.0,
            TerrainSource::Flat { height_m: 0.0 },
        ));
        let mut layer = SoilLayer::new();
        for col in 7..=9 {
            for row in 7..=9 {
                layer.put(SoilSample::new([col, row], 0.0, 1.0, Some("earth")));
            }
        }
        world.soil = Some(layer);
        let ground = world.build_ground().unwrap().unwrap();
        let field = (*ground.field).clone();
        (world, field)
    }

    #[test]
    fn a_rut_is_noted_over_the_samples_under_the_wheel_and_written_where_it_settles_enough() {
        let keeps = keeps();
        let (world, field) = heaped();
        let layer = world.soil.as_ref().unwrap();
        let mut compaction = Compaction::new();
        // The origin is the sample (8, 8): a rut 13 cm deep there reaches it.
        compaction.reach(&field, 0.0, 0.0, 0.13, Some(layer), &keeps);
        assert!((compaction.depth_at([8, 8]) - 0.13).abs() < 1e-12);
        assert_eq!(compaction.work().pending, 1);
        // As deep again before it is written, the rut stands on ground that did not give
        // way yet: it reaches the same soil and the note stays. A centimetre deeper goes a
        // centimetre deeper.
        compaction.reach(&field, 0.0, 0.0, 0.13, Some(layer), &keeps);
        assert!((compaction.depth_at([8, 8]) - 0.13).abs() < 1e-12);
        compaction.reach(&field, 0.0, 0.0, 0.14, Some(layer), &keeps);
        assert!((compaction.depth_at([8, 8]) - 0.14).abs() < 1e-12);
        // Hostile: nothing noted.
        compaction.reach(&field, f64::NAN, 0.0, 0.2, Some(layer), &keeps);
        compaction.reach(&field, 0.0, 0.0, -1.0, Some(layer), &keeps);
        compaction.reach(&field, 1000.0, 1000.0, 0.2, Some(layer), &keeps);
        compaction.reach(&field, 0.0, 0.0, 0.2, None, &keeps);
        assert_eq!(compaction.work().pending, 1);
        // A rut that settles the ground by more than its note would is not written at that
        // threshold (14 cm of earth settles 2.8 cm), and is at a millimetre.
        assert!(compaction.write(layer, 0.05, &field, &keeps).is_none());
        let (after, written) = compaction.write(layer, 0.001, &field, &keeps).unwrap();
        assert_eq!(written.samples, 1);
        let sample = after.get([8, 8]).unwrap();
        assert!((sample.packed_m - 0.8 * 0.14).abs() < 1e-12, "{sample:?}");
        assert!((written.settled_m3 - 0.2 * 0.14 * 16.0).abs() < 1e-9);
        assert!(compaction.is_empty());
        assert_eq!(
            compaction.work(),
            CompactionWork {
                pending: 0,
                writes: 1,
                samples: 1,
                settled_m3: written.settled_m3
            }
        );
    }

    #[test]
    fn a_second_rut_is_counted_from_the_ground_the_first_would_leave() {
        let keeps = keeps();
        let (world, field) = heaped();
        let layer = world.soil.as_ref().unwrap();
        let mut compaction = Compaction::new();
        // Two metres east of the sample (8, 8), on the diagonal: the triangle of (8, 8), (9, 8)
        // and (9, 9), of which the two ends share in the point.
        compaction.reach(&field, 2.0, 2.0, 0.13, Some(layer), &keeps);
        for at in [[8, 8], [9, 9]] {
            assert!((compaction.depth_at(at) - 0.13).abs() < 1e-12, "{at:?}");
        }
        assert_eq!(compaction.depth_at([9, 8]), 0.0);
        assert_eq!(compaction.work().pending, 2);
        // As deep again, before it is written: the ground did not give way yet, the rut
        // reaches the same soil.
        compaction.reach(&field, 2.0, 2.0, 0.13, Some(layer), &keeps);
        for at in [[8, 8], [9, 9]] {
            assert!((compaction.depth_at(at) - 0.13).abs() < 1e-12, "{at:?}");
        }
        let (after, written) = compaction.write(layer, 0.0, &field, &keeps).unwrap();
        assert_eq!(written.samples, 2);
        let written_on = after;
        for at in [[8, 8], [9, 9]] {
            let sample = written_on.get(at).unwrap();
            assert!((sample.packed_m - 0.8 * 0.13).abs() < 1e-12, "{sample:?}");
            assert!((sample.fill_m - 0.974).abs() < 1e-12, "{sample:?}");
        }
        // Written, the ground lies 2.6 cm lower with a bed 10.4 cm thick. A rut as deep as
        // the first, below that ground: 2.6 cm of soil below the bed, a fifth of the first.
        let layer = &written_on;
        compaction.reach(&field, 2.0, 2.0, 0.13, Some(layer), &keeps);
        let (after, written) = compaction.write(layer, 0.0, &field, &keeps).unwrap();
        assert_eq!(written.samples, 2);
        for at in [[8, 8], [9, 9]] {
            let sample = after.get(at).unwrap();
            assert!((sample.packed_m - 0.8 * 0.156).abs() < 1e-12, "{sample:?}");
            assert!((sample.fill_m - 0.9688).abs() < 1e-12, "{sample:?}");
        }
        let layer = &after;
        // The hash says what is noted, and nothing when nothing is.
        let mut a = StateHasher::new();
        compaction.write_hash(&mut a);
        let empty = a.finish();
        compaction.reach(&field, 2.0, 2.0, 0.14, Some(layer), &keeps);
        let mut b = StateHasher::new();
        compaction.write_hash(&mut b);
        assert_ne!(empty, b.finish());
        // A note under a sample whose loose soil is gone goes at the next write.
        let gone = SoilLayer::new();
        let (after, written) = compaction.write(&gone, 0.0, &field, &keeps).unwrap();
        assert_eq!((written.samples, after.len()), (2, 0));
        assert!(compaction.is_empty());
    }

    #[test]
    fn at_the_cap_the_notes_that_settle_least_go_first() {
        let keeps = keeps();
        let (world, field) = heaped();
        let layer = world.soil.as_ref().unwrap();
        let mut full = Compaction::new();
        for i in 0..UNWRITTEN_SAMPLES_MAX {
            full.reached.insert([u32::try_from(i).unwrap(), 0], 1.0);
        }
        assert_eq!(full.work().pending, UNWRITTEN_SAMPLES_MAX);
        full.reach(&field, 0.0, 0.0, 0.13, Some(layer), &keeps);
        // Room was made for the one sample; the cap holds, and the least deep note went (the
        // first of equal ones).
        assert_eq!(full.work().pending, UNWRITTEN_SAMPLES_MAX);
        assert!((full.depth_at([8, 8]) - 0.13).abs() < 1e-12);
        assert_eq!(full.depth_at([0, 0]), 0.0);
        assert_eq!(full.depth_at([1, 0]), 1.0);
    }
}
