//! Roads that level the ground under them (`road.flatten`): what one road does to the height
//! field, exactly and tile by tile. [`crate::ground`] builds the ground of a world with them.
//!
//! **The profile.** A flattening road's centre line is read every [`ROAD_FLATTEN_STEP_M`]
//! metres: the natural ground there (the terrain's own triangles, before any road levels
//! anything), smoothed along the road into a profile with a triangular mean over
//! [`ROAD_FLATTEN_SMOOTH_STATIONS`] stations each way. Beyond a road's ends the ground is
//! continued as its own mirror image, so the mean at an end is the ground there for a road
//! that climbs or descends, and two roads that meet end to end meet at one height. A ground
//! sample takes the profile's height at the foot of its perpendicular onto the centre line.
//!
//! **Across.** The distance of a sample from the road is how far it lies beyond the road's
//! footprint, measured across the road at that foot: inside the footprint it is 0, beyond a
//! round end or join it is the distance to the disc, beyond a flat end the distance to the end
//! edge. The ground is exactly the profile's height inside the footprint; over `shoulder_m`
//! beyond each edge it blends back to the natural ground with a smoothstep; `max_cut_m` caps
//! how far any sample moves from its natural height, so a road across a steep slope keeps a
//! slope where the cap is reached.
//!
//! **Order.** [`crate::World::flatteners`] lists the roads from the lower tier to the higher,
//! in id order on a tie, and each is applied over its zone in turn: where two flattened roads
//! meet the one that lies on top (the higher tier, the road that also draws on top) has the
//! last word, and its shoulder blends from what the roads below it made.
//!
//! **Exact by tile.** A sample's new height reads the terrain's own height at its own place
//! and the profile, and the profile reads the terrain's own field at the centre line's
//! stations. So a tile recomputed alone gives the bits the whole grid gives, whatever else
//! changed: a rebuild keeps that field beside the ground and makes dirty only the tiles a
//! change touches ([`crate::World::rebuild_ground`]). Neighbouring tiles share a border
//! sample, and levelling one twice is not levelling it once: the pass gives each sample to one
//! tile.
//!
//! Everything is `f64` with `+`, `-`, `*`, `/` and `sqrt`: the same ground on every platform.
//! Nothing here is stored in the document.

use crate::limits::{ROAD_FLATTEN_SMOOTH_STATIONS, ROAD_FLATTEN_STEP_M, ROAD_FLATTEN_WORK_MAX};
use crate::road::{RoadEnds, RoadFlatten, Segment};
use crate::sculpt::{Grid, Rect};
use crate::tiles::tiles_of;
use crate::{Entity, EntityId, HeightField, WorldError};
use std::collections::BTreeSet;

/// A world `[x, z]` box: `(min, max)`.
type Box2 = ([f64; 2], [f64; 2]);

/// A road that flattens the ground, in world coordinates: its centre line as spans, its tier
/// and its `flatten`. [`Entity::flattener`] makes one; [`crate::World::flatteners`] lists them
/// in the order they are applied.
#[derive(Clone, Debug, PartialEq)]
pub struct Flattener {
    id: EntityId,
    tier: u32,
    spans: Vec<Span>,
    /// Length of the centre line, metres.
    length: f64,
    flatten: RoadFlatten,
    /// The smallest box around the road's zone (its footprint and shoulder).
    zone: Box2,
}

/// One segment of the centre line in world coordinates, with what the pass needs per sample.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    /// The start.
    a: [f64; 2],
    /// The end.
    b: [f64; 2],
    /// Unit direction.
    u: [f64; 2],
    /// Length, metres.
    len: f64,
    /// Distance along the centre line of the start.
    s: f64,
    /// Half the width at the start, and how it changes per metre.
    half: f64,
    taper: f64,
    /// Half the width at the end.
    end_half: f64,
    /// The segment's box grown by the larger half width and the shoulder: where samples may
    /// lie within the shoulder of it.
    reach_box: Box2,
    /// The start is the road's first point and its end is flat.
    flat_start: bool,
    /// The end is the road's last point and its end is flat.
    flat_end: bool,
}

impl Flattener {
    /// The flattening recipe of the road with `segments` ([`crate::Road::segments`]) on its
    /// entity `id`, or `None` for a centre line without a segment or with a number that is not
    /// finite (nothing to level).
    pub(crate) fn of(
        id: EntityId,
        tier: u32,
        segments: &[Segment],
        ends: RoadEnds,
        flatten: RoadFlatten,
    ) -> Option<Flattener> {
        let last = segments.len().checked_sub(1)?;
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut spans = Vec::with_capacity(segments.len());
        for (k, seg) in segments.iter().enumerate() {
            let (a, b) = (seg.a.at, seg.b.at);
            let reach = seg.a.half.max(seg.b.half) + flatten.shoulder_m;
            let reach_box = (
                [a[0].min(b[0]) - reach, a[1].min(b[1]) - reach],
                [a[0].max(b[0]) + reach, a[1].max(b[1]) + reach],
            );
            let finite = [a[0], a[1], b[0], b[1], reach]
                .iter()
                .chain(&seg.u)
                .all(|v| v.is_finite());
            if !finite || seg.len <= 0.0 {
                return None;
            }
            // The zone is around the footprint and the shoulder (the span's reach box), not
            // the centre line alone: a wide road, or a wide shoulder, levels samples in a
            // terrain tile the centre line does not meet.
            let (box_lo, box_hi) = reach_box;
            for (((lo, hi), v_lo), v_hi) in lo.iter_mut().zip(hi.iter_mut()).zip(box_lo).zip(box_hi)
            {
                *lo = (*lo).min(v_lo);
                *hi = (*hi).max(v_hi);
            }
            spans.push(Span {
                a,
                b,
                u: seg.u,
                len: seg.len,
                s: seg.a.s,
                half: seg.a.half,
                taper: (seg.b.half - seg.a.half) / seg.len,
                end_half: seg.b.half,
                reach_box,
                flat_start: k == 0 && ends == RoadEnds::Flat,
                flat_end: k == last && ends == RoadEnds::Flat,
            });
        }
        let length = segments.last().map_or(0.0, |seg| seg.b.s);
        (length.is_finite() && length > 0.0).then_some(Flattener {
            id,
            tier,
            spans,
            length,
            flatten,
            zone: (lo, hi),
        })
    }

    /// The entity the road is on.
    pub fn id(&self) -> EntityId {
        self.id
    }

    /// The road's tier: of two roads that meet, the higher one is applied last.
    pub fn tier(&self) -> u32 {
        self.tier
    }

    /// The `flatten` of the road.
    pub fn flatten(&self) -> &RoadFlatten {
        &self.flatten
    }

    /// The road's zone: the smallest box around its footprint and shoulder, in world metres,
    /// `(min [x, z], max [x, z])`. Every sample the road can level lies inside it. What
    /// follows from the ground under the road and is kept up to date in place, as the
    /// navigation mesh is, is stale inside this box when the road's flattening changes
    /// ([`crate::World::rebuild_ground`], which computes the terrain tiles that meet it
    /// again).
    pub fn zone(&self) -> ([f64; 2], [f64; 2]) {
        self.zone
    }

    /// The samples of `grid` inside the road's zone and one more on every side; `None` when
    /// the zone misses the grid.
    pub(crate) fn zone_rect(&self, grid: &Grid) -> Option<Rect> {
        grid.rect_of([
            self.zone.0[0],
            self.zone.0[1],
            self.zone.1[0],
            self.zone.1[1],
        ])
    }

    /// The tiles whose samples lie in the road's zone; none when it misses the grid.
    pub(crate) fn zone_tiles(&self, grid: &Grid) -> Vec<[usize; 2]> {
        let mut tiles = BTreeSet::new();
        if let Some(rect) = self.zone_rect(grid) {
            tiles_of(grid, &rect, &mut tiles);
        }
        tiles.into_iter().collect()
    }

    /// The work of levelling under this road on `grid`: the samples under its spans' boxes and
    /// its profile's stations.
    pub(crate) fn work(&self, grid: &Grid) -> u64 {
        let stations = (self.length / ROAD_FLATTEN_STEP_M).floor().max(0.0) as u64;
        self.spans
            .iter()
            .fold(stations.saturating_add(2), |work, span| {
                work.saturating_add(grid.rect_of(box4(span.reach_box)).map_or(0, |r| r.area()))
            })
    }

    /// The error of a road whose work is over [`ROAD_FLATTEN_WORK_MAX`].
    pub(crate) fn too_big(&self, work: u64) -> WorldError {
        WorldError::Invalid {
            entity: Some(self.id),
            field: "road.flatten".into(),
            value: format!("{work} terrain samples or more"),
            expected: format!(
                "a road may level at most {ROAD_FLATTEN_WORK_MAX} terrain samples under its \
                 segments; split it into shorter roads, or give it a smaller shoulder"
            ),
        }
    }

    /// Levels the samples of `rect` that lie in the road's zone, reading the ground as it is
    /// (the natural heights, or what the roads below this one made), and counts what it did in
    /// `stats`. The caller gives every sample of the zone to one rectangle only: a sample set
    /// twice is not set once.
    pub(crate) fn apply(
        &self,
        profile: &Profile,
        field: &mut HeightField,
        rect: Rect,
        grid: &Grid,
        stats: &mut FlattenStats,
    ) {
        let shoulder = self.flatten.shoulder_m;
        let area = usize::try_from(rect.area()).unwrap_or(usize::MAX);
        // Per sample the least distance to the road found so far and where it is along the
        // centre line. The first span wins a tie, so the order of the spans decides.
        let mut nearest: Vec<Option<(f64, f64)>> = vec![None; area];
        for span in &self.spans {
            let Some(cells) = grid
                .rect_of(box4(span.reach_box))
                .and_then(|b| b.intersect(&rect))
            else {
                continue;
            };
            for (c, r) in cells.samples() {
                let (d, s) = span.distance(grid.x(c), grid.z(r));
                if !(d <= 0.0 || d < shoulder) {
                    continue;
                }
                let Some(slot) = nearest.get_mut(rect.index(c, r)) else {
                    continue;
                };
                if slot.is_none_or(|(best, _)| d < best) {
                    *slot = Some((d, s));
                }
            }
        }
        for ((c, r), hit) in rect.samples().zip(nearest) {
            let Some((d, s)) = hit else { continue };
            let w = if d <= 0.0 {
                1.0
            } else if d >= shoulder {
                0.0
            } else {
                1.0 - smoothstep(d / shoulder)
            };
            if w <= 0.0 {
                continue;
            }
            let Some(before) = field.sample(c, r) else {
                continue;
            };
            let natural = f64::from(before);
            let target = profile.at(s);
            let goal = match self.flatten.max_cut_m {
                Some(cap) => natural + (target - natural).clamp(-cap, cap),
                None => target,
            };
            let after = if w >= 1.0 {
                goal
            } else {
                natural + (goal - natural) * w
            };
            field.set_sample(c, r, after);
            stats.samples += 1;
            stats.changed += u64::from(field.sample(c, r) != Some(before));
        }
    }
}

impl Entity {
    /// The recipe that levels the ground under its road, when the road has `flatten`:
    /// its centre line in world coordinates, its tier and the option. `None` for any other
    /// entity, so comparing two tells whether a change moves the ground.
    pub fn flattener(&self) -> Option<Flattener> {
        let road = self.road()?;
        let flatten = road.flatten.clone()?;
        Flattener::of(self.id, road.tier, &road.segments(self), road.ends, flatten)
    }
}

impl Span {
    /// How far (`x`, `z`) lies beyond the road's footprint, measured across the road at the
    /// foot of its perpendicular onto this span, and where that foot is along the centre line.
    fn distance(&self, x: f64, z: f64) -> (f64, f64) {
        let (dx, dz) = (x - self.a[0], z - self.a[1]);
        let t = dx * self.u[0] + dz * self.u[1];
        let across = dz * self.u[0] - dx * self.u[1];
        if (0.0..=self.len).contains(&t) {
            let half = self.half + self.taper * t;
            return ((across.abs() - half).max(0.0), self.s + t);
        }
        let (beyond, half, s, flat) = if t < 0.0 {
            (-t, self.half, self.s, self.flat_start)
        } else {
            (
                t - self.len,
                self.end_half,
                self.s + self.len,
                self.flat_end,
            )
        };
        let side = (across.abs() - half).max(0.0);
        // Beyond a round end or a bend: the distance to the disc around the node. Beyond a
        // flat end: the distance to the end edge.
        let d = if flat {
            (beyond * beyond + side * side).sqrt()
        } else {
            (beyond * beyond + across * across).sqrt() - half
        };
        (d.max(0.0), s)
    }
}

/// The heights along a flattening road's centre line, smoothed: at every station its distance
/// along the centre line and the ground it levels to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Profile {
    s: Vec<f64>,
    h: Vec<f64>,
}

impl Profile {
    /// The profile of a road with `spans` and a centre line of `length` metres over `field`:
    /// the natural ground read every [`ROAD_FLATTEN_STEP_M`] metres and at the end, smoothed
    /// with a triangular mean that weighs every station the same (the ground mirrored beyond
    /// the ends).
    fn of(field: &HeightField, spans: &[Span], length: f64) -> Profile {
        let step = ROAD_FLATTEN_STEP_M;
        let regular = (length / step).floor();
        // A station count beyond the work cap is refused before this (and a validated world
        // never gets here); nothing is allocated for it.
        if !(regular.is_finite() && (0.0..=ROAD_FLATTEN_WORK_MAX as f64).contains(&regular)) {
            return Profile {
                s: Vec::new(),
                h: Vec::new(),
            };
        }
        let regular = regular as usize;
        let last_regular = regular as f64 * step;
        let count = regular
            .saturating_add(1)
            .saturating_add(usize::from(length > last_regular));
        let mut s = Vec::with_capacity(count);
        let mut ground = Vec::with_capacity(count);
        let mut k = 0usize;
        for i in 0..count {
            let at_s = if i < regular { i as f64 * step } else { length };
            // The span that holds the station; the last one keeps the end, rounding aside.
            while k + 1 < spans.len()
                && let Some(next) = spans.get(k + 1)
                && at_s > next.s
            {
                k += 1;
            }
            let Some(span) = spans.get(k) else { break };
            let t = ((at_s - span.s) / span.len).clamp(0.0, 1.0);
            let at = if t >= 1.0 {
                span.b
            } else {
                [
                    span.a[0] + (span.b[0] - span.a[0]) * t,
                    span.a[1] + (span.b[1] - span.a[1]) * t,
                ]
            };
            s.push(at_s);
            // Beyond the terrain the nearest edge sample stands in.
            ground.push(field.clamped_height(at[0], at[1]).unwrap_or(0.0));
        }
        let half = ROAD_FLATTEN_SMOOTH_STATIONS;
        let reach = (half + 1) as f64;
        let last = ground.len().saturating_sub(1);
        let at = |k: usize| ground.get(k).copied().unwrap_or(0.0);
        // Beyond the ends the ground is continued as its own mirror image in value (twice the
        // end's height less what lies as far inside), so a road that climbs or descends keeps
        // its slope to its last station: two roads that meet end to end meet at the same height.
        let mirrored = |k: isize| -> f64 {
            let inside = |k: isize| k.clamp(0, last as isize) as usize;
            if k < 0 {
                2.0 * at(0) - at(inside(-k))
            } else if k > last as isize {
                2.0 * at(last) - at(inside(2 * last as isize - k))
            } else {
                at(k as usize)
            }
        };
        let h = (0..ground.len())
            .map(|i| {
                let mut sum = 0.0;
                for d in -(half as isize)..=(half as isize) {
                    sum += mirrored(i as isize + d) * (1.0 - (d as f64).abs() / reach);
                }
                sum / reach
            })
            .collect();
        Profile { s, h }
    }

    /// The profile's height at `s` metres along the centre line.
    fn at(&self, s: f64) -> f64 {
        let n = self.s.len();
        let Some(last) = n.checked_sub(2) else {
            return self.h.first().copied().unwrap_or(0.0);
        };
        let i = ((s / ROAD_FLATTEN_STEP_M).floor().max(0.0) as usize).min(last);
        let (Some(&s0), Some(&s1), Some(&h0), Some(&h1)) = (
            self.s.get(i),
            self.s.get(i + 1),
            self.h.get(i),
            self.h.get(i + 1),
        ) else {
            return 0.0;
        };
        if s1 <= s0 {
            return h0;
        }
        let u = ((s - s0) / (s1 - s0)).clamp(0.0, 1.0);
        h0 + (h1 - h0) * u
    }
}

/// The flattening roads of a world with their profiles, ready to apply.
pub(crate) struct Plan {
    flatteners: Vec<(Flattener, Profile)>,
}

impl Plan {
    /// The plan for `flatteners` (in the order they apply) over `field`, whose heights must be
    /// the natural ground wherever a centre line's station reads it. An error when a road's
    /// work is over [`ROAD_FLATTEN_WORK_MAX`], before anything changes.
    pub(crate) fn of(
        flatteners: &[Flattener],
        field: &HeightField,
        grid: &Grid,
    ) -> Result<Plan, WorldError> {
        let mut out = Vec::with_capacity(flatteners.len());
        for f in flatteners {
            let work = f.work(grid);
            if work > ROAD_FLATTEN_WORK_MAX {
                return Err(f.too_big(work));
            }
            let profile = Profile::of(field, &f.spans, f.length);
            out.push((f.clone(), profile));
        }
        Ok(Plan { flatteners: out })
    }

    /// The roads of the plan, with their profiles.
    pub(crate) fn flatteners(&self) -> impl Iterator<Item = &(Flattener, Profile)> {
        self.flatteners.iter()
    }
}

/// What levelling the ground took and did (AGENTS.md rule 18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlattenStats {
    /// Flattening roads applied over at least one tile.
    pub roads: usize,
    /// Samples inside a road's footprint or shoulder that were set.
    pub samples: u64,
    /// Of them, the samples whose height changed.
    pub changed: u64,
}

/// `t` eased: 0 at 0, 1 at 1, flat at both ends.
fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A box as `[x0, z0, x1, z1]`.
fn box4(b: Box2) -> [f64; 4] {
    [b.0[0], b.0[1], b.1[0], b.1[1]]
}
