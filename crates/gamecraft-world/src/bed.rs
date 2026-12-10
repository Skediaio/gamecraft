//! A river's bed (`river.bed`, [`RiverBed`]): what one river does to the height field, exactly
//! and tile by tile. [`crate::ground`] builds the ground of a world from the terrain, then
//! levels it under the roads that flatten it, and last lowers it under the rivers that cut
//! their beds (`docs/decisions.md`, *A river can cut its bed into the ground*). Every reader of
//! the ground is handed that one field, so the simulation, the queries, the navigation mesh
//! and the picture all show the bed.
//!
//! **The profile.** A sample lies `across` metres from the centre line at the nearest point
//! of the course (of two pieces as near, the one downstream counts, as it does for the
//! water). The ground there is lowered to the river's surface at that point of the course,
//! less the depth of the bed times [`RiverBed::share`]: the whole depth from the centre line
//! out over the flat of the bed, rising along the bank at its slope to the water's edge
//! exactly at the bank. Beyond the bank, over `blend_m`, the ground that stands above the
//! surface comes down to it with a smoothstep. A river that widens and narrows uses the width
//! at the station where the sample lies.
//!
//! **Never raised.** The cut takes away and never adds: where the ground already lies below
//! the profile it stays as it is (a river already running in a hollow of the terrain's own),
//! and over sloping ground the cut is in the upper bank only. The water is the deeper where
//! the ground was already low: `depth_m` is the least depth over the middle of the river.
//!
//! **Where rivers meet.** Of two rivers whose beds reach one sample, the deeper cut counts.
//!
//! **After the roads.** Every road that levels the ground is applied before any river cuts
//! its bed: the bed is cut out of the ground the roads made (`crate::flatten`, *Order*).
//!
//! **Exact by tile.** A sample's new height reads only its own height before the cut and the
//! course, so a tile computed alone gives the bits the whole grid gives, whatever else changed
//! ([`crate::World::rebuild_ground`]). Neighbouring tiles share a border sample, and cutting
//! one twice is not cutting it once: the pass gives each sample to one tile.
//!
//! Everything is `f64` with `+`, `-`, `*`, `/` and `sqrt`: the same ground on every platform.
//! Nothing here is stored in the document.

use crate::flatten::smoothstep;
use crate::limits::RIVER_BED_WORK_MAX;
use crate::river::{RiverBed, RiverCourse, beside};
use crate::sculpt::{Grid, Rect};
use crate::tiles::tiles_of;
use crate::{Entity, EntityId, FlattenStats, HeightField, WorldError};
use std::collections::BTreeSet;

/// A world `[x, z]` box: `(min, max)`.
type Box2 = ([f64; 2], [f64; 2]);

/// One piece of the course as the cut reads it: its ends `[x, y, z]` in world axes (the
/// surface at each) and half the width at each, the width in a straight line between them.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    a: [f64; 3],
    b: [f64; 3],
    /// Half the width at `a`, and at `b`.
    half: [f64; 2],
    /// The piece's box grown by the river's reach: where the samples lie that it can move.
    reach_box: Box2,
}

impl Piece {
    /// Half the width at the share `t` (0 to 1) along the piece: as the water reads it
    /// ([`RiverCourse::half_width_at`]), to the bit.
    fn half_at(&self, t: f64, varies: bool) -> f64 {
        if varies {
            (1.0 - t) * self.half[0] + t * self.half[1]
        } else {
            self.half[0]
        }
    }
}

/// A river that cuts its bed into the ground, in world coordinates: its course and its bed
/// ([`Entity::cutter`]; [`crate::World::cutters`]). Two cutters are equal when they cut the
/// same ground: the speed the water runs at is no part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutter {
    id: EntityId,
    pieces: Vec<Piece>,
    /// Whether the river has a width per point.
    varies: bool,
    bed: RiverBed,
    /// How far from its centre line the river moves the ground at most: half its width where
    /// it is widest, and its blend beyond the bank.
    reach: f64,
    /// The smallest box around the pieces' boxes.
    zone: Box2,
}

impl Cutter {
    /// The river with `course` and `bed` in world axes; `None` for a course of fewer than two
    /// points, or where a number of the bed is not finite (nothing is cut).
    pub(crate) fn of(id: EntityId, course: RiverCourse, bed: RiverBed) -> Option<Cutter> {
        let reach = course.max_half_width() + bed.blend_m;
        if course.points.len() < 2
            || !(reach.is_finite() && reach > 0.0)
            || ![bed.depth_m, bed.bank_slope, bed.blend_m]
                .iter()
                .all(|v| v.is_finite())
        {
            return None;
        }
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let varies = course.varies();
        let mut pieces = Vec::with_capacity(course.points.len().saturating_sub(1));
        for (piece, (a, b)) in course.pieces().enumerate() {
            if ![a[0], a[1], a[2], b[0], b[1], b[2]]
                .iter()
                .all(|v| v.is_finite())
            {
                return None;
            }
            let half = [
                course.half_width_at_point(piece),
                course.half_width_at_point(piece + 1),
            ];
            if half.iter().any(|h| !h.is_finite()) {
                return None;
            }
            let reach_box = (
                [a[0].min(b[0]) - reach, a[2].min(b[2]) - reach],
                [a[0].max(b[0]) + reach, a[2].max(b[2]) + reach],
            );
            for ((low, high), (rlo, rhi)) in lo
                .iter_mut()
                .zip(hi.iter_mut())
                .zip(reach_box.0.iter().zip(&reach_box.1))
            {
                *low = low.min(*rlo);
                *high = high.max(*rhi);
            }
            pieces.push(Piece {
                a,
                b,
                half,
                reach_box,
            });
        }
        Some(Cutter {
            id,
            pieces,
            varies,
            bed,
            reach,
            zone: (lo, hi),
        })
    }

    /// The entity the river is on.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// The bed as it cuts, the entity's scale applied.
    pub fn bed(&self) -> &RiverBed {
        &self.bed
    }

    /// The river's zone: the smallest box around its course grown by its reach, in world
    /// metres, `(min [x, z], max [x, z])`. Every sample the river can move lies inside it.
    /// What follows from the ground under the river and is kept up to date in place, as the
    /// navigation mesh is, is stale inside this box when the river's bed changes
    /// ([`crate::World::flattening_zones_changed`]).
    pub fn zone(&self) -> ([f64; 2], [f64; 2]) {
        self.zone
    }

    /// The samples of `grid` inside the river's zone and one more on every side; `None` when
    /// the zone misses the grid.
    pub(crate) fn zone_rect(&self, grid: &Grid) -> Option<Rect> {
        grid.rect_of([
            self.zone.0[0],
            self.zone.0[1],
            self.zone.1[0],
            self.zone.1[1],
        ])
    }

    /// The tiles whose samples lie in the river's zone; none when it misses the grid.
    pub(crate) fn zone_tiles(&self, grid: &Grid) -> Vec<[usize; 2]> {
        let mut tiles = BTreeSet::new();
        if let Some(rect) = self.zone_rect(grid) {
            tiles_of(grid, &rect, &mut tiles);
        }
        tiles.into_iter().collect()
    }

    /// The work of cutting this bed on `grid`: the samples under its pieces' boxes, each grown
    /// by the reach.
    pub(crate) fn work(&self, grid: &Grid) -> u64 {
        self.pieces.iter().fold(0, |work, piece| {
            let b = piece.reach_box;
            work.saturating_add(
                grid.rect_of([b.0[0], b.0[1], b.1[0], b.1[1]])
                    .map_or(0, |r| r.area()),
            )
        })
    }

    /// The error of a river whose work is over [`RIVER_BED_WORK_MAX`].
    pub(crate) fn too_big(&self, work: u64) -> WorldError {
        WorldError::Invalid {
            entity: Some(self.id),
            field: "water.river.bed".into(),
            value: format!("{work} terrain samples or more"),
            expected: format!(
                "a river may cut at most {RIVER_BED_WORK_MAX} terrain samples under its \
                 course; split it into two rivers end to end, or give it a smaller width or \
                 bed.blend_m"
            ),
        }
    }

    /// What this river alone does to the samples of `rect`: for each it reaches, the height it
    /// leaves, kept in `lowest` when that is lower than what another river leaves there
    /// (`None` where no river reaches). Reads every sample as it is, so rivers are asked one
    /// after another before any of them writes ([`cut`]).
    fn lower(&self, field: &HeightField, rect: Rect, grid: &Grid, lowest: &mut [Option<f64>]) {
        let area = usize::try_from(rect.area()).unwrap_or(usize::MAX);
        // Per sample the nearest piece of the course whose water holds it, and the nearest of
        // all; the later piece wins a tie, as it does for the water.
        let mut wet: Vec<Option<Hit>> = vec![None; area];
        let mut any: Vec<Option<Hit>> = vec![None; area];
        for piece in &self.pieces {
            let (a, b) = (piece.a, piece.b);
            let reach_box = piece.reach_box;
            let Some(cells) = grid
                .rect_of([
                    reach_box.0[0],
                    reach_box.0[1],
                    reach_box.1[0],
                    reach_box.1[1],
                ])
                .and_then(|r| r.intersect(&rect))
            else {
                continue;
            };
            for (c, r) in cells.samples() {
                let Some(spot) = beside(a, b, grid.x(c), grid.z(r)) else {
                    continue;
                };
                if spot.across_m > self.reach {
                    continue;
                }
                let index = rect.index(c, r);
                let (Some(wet_slot), Some(any_slot)) = (wet.get_mut(index), any.get_mut(index))
                else {
                    continue;
                };
                let hit = |half_width_m| Hit {
                    d2: spot.d2,
                    across_m: spot.across_m,
                    half_width_m,
                    level: (1.0 - spot.t) * a[1] + spot.t * b[1],
                };
                let half = piece.half_at(spot.t, self.varies);
                // Written so that a width that is not a number holds no point.
                if half.is_finite()
                    && spot.across_m <= half
                    && wet_slot.is_none_or(|h| spot.d2 <= h.d2)
                {
                    *wet_slot = Some(hit(half));
                }
                if any_slot.is_none_or(|h| spot.d2 <= h.d2) {
                    *any_slot = Some(hit(half));
                }
            }
        }
        let (depth, slope, blend) = (self.bed.depth_m, self.bed.bank_slope, self.bed.blend_m);
        for ((c, r), (under, beside)) in rect.samples().zip(wet.iter().zip(any.iter())) {
            // Under the water the bed's profile; beyond the bank of the nearest piece the
            // ground comes down to the surface over the blend.
            let Some(hit) = under.or(*beside) else {
                continue;
            };
            if !hit.half_width_m.is_finite() {
                continue;
            }
            let Some(before) = field.sample(c, r) else {
                continue;
            };
            let ground = f64::from(before);
            // Under the water: the surface less the depth of the bed, by its share across.
            let target = match under {
                Some(_) => {
                    hit.level
                        - depth * RiverBed::share(hit.across_m, hit.half_width_m, depth, slope)
                }
                None => hit.level,
            };
            let over = ground - target;
            // Never raised: ground already below the profile stays (and a sample that is
            // not a number moves nothing).
            if over.is_nan() || over <= 0.0 {
                continue;
            }
            let after = match under {
                Some(_) => target,
                // Beyond the bank: down to the water's edge over the blend, and no further.
                None if blend > 0.0 && hit.across_m - hit.half_width_m < blend => {
                    ground - over * (1.0 - smoothstep((hit.across_m - hit.half_width_m) / blend))
                }
                None => continue,
            };
            let Some(slot) = lowest.get_mut(rect.index(c, r)) else {
                continue;
            };
            *slot = Some(match *slot {
                Some(low) => low.min(after),
                None => after,
            });
        }
    }
}

/// Where a sample lies beside the piece that counts for it: how near, how far across, the
/// half width there, and the surface at the foot.
#[derive(Clone, Copy)]
struct Hit {
    d2: f64,
    across_m: f64,
    half_width_m: f64,
    level: f64,
}

/// Cuts the beds of `cutters` into the samples of `rect` of `field`, reading each sample as it
/// is (the ground the roads made): of rivers that reach one sample the deeper cut counts, and
/// where the ground lies below every bed nothing moves. Counts what it did in `stats`.
pub(crate) fn cut(
    cutters: &[&Cutter],
    field: &mut HeightField,
    rect: Rect,
    grid: &Grid,
    stats: &mut FlattenStats,
) {
    let area = usize::try_from(rect.area()).unwrap_or(usize::MAX);
    let mut lowest: Vec<Option<f64>> = vec![None; area];
    for cutter in cutters {
        cutter.lower(field, rect, grid, &mut lowest);
    }
    for ((c, r), after) in rect.samples().zip(lowest) {
        let Some(after) = after else {
            continue;
        };
        let Some(before) = field.sample(c, r) else {
            continue;
        };
        field.set_sample(c, r, after);
        stats.samples += 1;
        stats.changed += u64::from(field.sample(c, r) != Some(before));
    }
}

impl Entity {
    /// Whether this is a river that says it cuts a bed into the ground (`river.bed`), read or
    /// not: a cheap test before the course is made.
    pub(crate) fn cuts_a_bed(&self) -> bool {
        self.water()
            .and_then(|w| w.river.as_ref())
            .is_some_and(|r| r.bed.is_some())
    }

    /// The bed this water cuts into the ground, when it is a river with a `bed`: `None` for
    /// every other entity, and for a river whose course or bed cannot be read.
    pub(crate) fn cutter(&self) -> Option<Cutter> {
        let river = self.water()?.river.as_ref()?;
        Cutter::of(
            self.id,
            river.course_in_world(self)?,
            river.bed_in_world(self)?,
        )
    }
}

impl crate::World {
    /// Every river of the world that cuts its bed into the ground ([`crate::bed`]), in id
    /// order. Nothing is stored: the list follows from the water components.
    pub fn cutters(&self) -> Vec<Cutter> {
        self.entities().filter_map(Entity::cutter).collect()
    }
}
