//! Roads that level the ground under them (`road.flatten`): what one road does to the height
//! field, exactly and tile by tile. [`crate::ground`] builds the ground of a world with them.
//!
//! **The profile.** A flattening road's centre line is read every [`ROAD_FLATTEN_STEP_M`]
//! metres. A road that `follow`s (the default) takes the natural ground there (the terrain's
//! own triangles, before any road levels anything), smoothed along the road into a profile with
//! a triangular mean over [`ROAD_FLATTEN_SMOOTH_STATIONS`] stations each way. Beyond a road's
//! ends the ground is continued as its own mirror image, so the mean at an end is the ground
//! there for a road that climbs or descends, and two roads that meet end to end meet at one
//! height. A ground sample takes the profile's height at the foot of its perpendicular onto
//! the centre line.
//!
//! **A balanced profile** (`profile: "balanced"`). The road then has a profile of its own:
//! at every station the mean ground over `balance_window_m` centred there (the ground mirrored
//! beyond the ends), so that what is cut within the window balances what is filled; then
//! brought under `max_grade`: of the profiles that keep the grade, the one nearest to that
//! mean ([`crate::grade`]). A hill the road passes over is cut at the top and filled on its
//! flanks, the same on both sides; a road over ground that keeps the grade is the mean itself,
//! which is smoother than the ground. `max_grade` and `balance_window_m` are read only with
//! this profile.
//!
//! **Across.** The distance of a sample from the road is how far it lies beyond the road's
//! footprint, measured across the road at that foot: inside the footprint it is 0, beyond a
//! round end or join it is the distance to the disc, beyond a flat end the distance to the end
//! edge. The ground is exactly the profile's height inside the footprint; over `shoulder_m`
//! beyond each edge it blends back to the natural ground with a smoothstep; `max_cut_m` caps
//! how far any sample moves from its natural height, so a road across a steep slope keeps a
//! slope where the cap is reached.
//!
//! **Junction patches** (`crate::junction`). Where three or more flattening roads meet, each
//! road's zone grows over the junction's disc and blend, and after all the roads are applied
//! the patch is levelled to one height, the mean of its roads' profiles at its centre, then
//! blended from that level into the ground the roads made over the widest shoulder among them.
//! So every road runs into one level surface: no step where one road's levelling meets
//! another's.
//!
//! **Retaining walls** (`wall`). Where the ground beside a road with a `wall` would stand more
//! than `above_m` above or below its bed, the shoulder is not a slope: the ground keeps its
//! natural height right up to the road's edge, and the step is a wall ([`RetainingWall`]),
//! drawn and solid. The cap of `max_cut_m` is not needed for it: the step is the wall's.
//!
//! **The shoulder painted** (`shoulder_layer`). A road that names a terrain layer paints the
//! ground beside it with it: fully out to half the shoulder, fading to nothing at the
//! shoulder's end. Nothing is stored: the weight follows from the road and the layer.
//!
//! **Order.** [`crate::World::flatteners`] lists the roads from the lower tier to the higher,
//! in id order on a tie, and each is applied over its zone in turn: where two flattened roads
//! meet the one that lies on top (the higher tier, the road that also draws on top) has the
//! last word, and its shoulder blends from what the roads below it made. The junction patches
//! come last, in a fixed order.
//!
//! **Exact by tile.** A sample's new height reads the terrain's own height at its own place
//! and the profiles, and a profile reads the terrain's own field at the centre line's
//! stations. So a tile recomputed alone gives the bits the whole grid gives, whatever else
//! changed: a rebuild keeps that field beside the ground and makes dirty only the tiles a
//! change touches ([`crate::World::rebuild_ground`]). Neighbouring tiles share a border
//! sample, and levelling one twice is not levelling it once: the pass gives each sample to one
//! tile.
//!
//! Everything is `f64` with `+`, `-`, `*`, `/` and `sqrt`: the same ground on every platform.
//! Nothing here is stored in the document.

use crate::grade::limit_grade;
use crate::junction::{RoadJunction, attach};
use crate::limits::{
    ROAD_BALANCE_WINDOW_DEFAULT_M, ROAD_BALANCE_WINDOW_MIN_M, ROAD_FLATTEN_SMOOTH_STATIONS,
    ROAD_FLATTEN_STEP_M, ROAD_FLATTEN_WORK_MAX, ROAD_GRADE_DEFAULT_PCT,
};
use crate::prism::PrismMesh;
use crate::road::{Road, RoadEnds, RoadFlatten, RoadProfile, Segment};
use crate::sculpt::{Grid, Rect};
use crate::tiles::tiles_of;
use crate::{Entity, EntityId, Ground, HeightField, World, WorldError};
use std::collections::{BTreeMap, BTreeSet};

/// A world `[x, z]` box: `(min, max)`.
type Box2 = ([f64; 2], [f64; 2]);

/// A road that flattens the ground, in world coordinates: its centre line as spans, its tier
/// and its `flatten`. [`Entity::flattener`] makes one without its junctions; [`crate::World::flatteners`]
/// lists them in the order they are applied, each with the junctions it meets.
#[derive(Clone, Debug, PartialEq)]
pub struct Flattener {
    pub(crate) id: EntityId,
    tier: u32,
    spans: Vec<Span>,
    /// Length of the centre line, metres.
    length: f64,
    flatten: RoadFlatten,
    /// The smallest box around the road's zone (its footprint, its shoulder and the junction
    /// patches it meets).
    pub(crate) zone: Box2,
    /// The junction patches the road meets ([`crate::junction`]), in their fixed order: none
    /// from [`Entity::flattener`], which is asked of one entity at a time.
    pub(crate) junctions: Vec<RoadJunction>,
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
            junctions: Vec::new(),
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

    /// The road's zone: the smallest box around its footprint, its shoulder and the junction
    /// patches it meets, in world metres, `(min [x, z], max [x, z])`. Every sample the road,
    /// or a junction it is part of, can level lies inside it. What follows from the ground
    /// under the road and is kept up to date in place, as the navigation mesh is, is stale
    /// inside this box when the road's flattening changes ([`crate::World::rebuild_ground`],
    /// which computes the terrain tiles that meet it again).
    pub fn zone(&self) -> ([f64; 2], [f64; 2]) {
        self.zone
    }

    /// The junction patches the road meets, in their fixed order ([`crate::World::road_junctions`]).
    pub fn junctions(&self) -> &[RoadJunction] {
        &self.junctions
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

    /// The road's ends: the start and the end of the centre line, each with half the width
    /// there.
    pub(crate) fn ends(&self) -> [([f64; 2], f64); 2] {
        let first = self.spans.first();
        let last = self.spans.last();
        let at = |p: Option<&Span>, end: bool| -> ([f64; 2], f64) {
            match p {
                Some(s) if end => (s.b, s.end_half),
                Some(s) => (s.a, s.half),
                None => ([f64::NAN; 2], f64::NAN),
            }
        };
        [at(first, false), at(last, true)]
    }

    /// Where the centre line crosses `other`'s: each point with half the width of the wider
    /// road there. Parallel segments never cross.
    pub(crate) fn crossings(&self, other: &Flattener) -> Vec<([f64; 2], f64)> {
        let mut out = Vec::new();
        for a in &self.spans {
            for b in &other.spans {
                if !boxes_meet(a.reach_box, b.reach_box) {
                    continue;
                }
                let Some(at) = a.crossing(b) else {
                    continue;
                };
                out.push((at, a.half_at(at).max(b.half_at(at))));
            }
        }
        out
    }

    /// How far (`x`, `z`) lies beyond the road's footprint and the station of the nearest
    /// point of the centre line, as [`Span::distance`] gives them for the nearest span: the
    /// first span wins a tie, as the levelling does.
    pub(crate) fn distance(&self, x: f64, z: f64) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.0);
        for span in &self.spans {
            let hit = span.distance(x, z);
            if hit.0 < best.0 {
                best = hit;
            }
        }
        best
    }

    /// Half the road's width at station `s` metres along the centre line.
    pub(crate) fn half_at(&self, s: f64) -> f64 {
        let mut last = None;
        for span in &self.spans {
            last = Some(span);
            if s <= span.s + span.len {
                return span.half_at_station(s);
            }
        }
        last.map_or(0.0, |span| span.end_half)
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
        let wall = self.flatten.wall.as_ref().map(|w| w.above_m);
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
            // A retaining wall: where the bed stands more than the wall's height difference
            // from the ground beside it, that ground keeps its natural height up to the edge.
            let walled = d > 0.0 && wall.is_some_and(|above| (goal - natural).abs() > above);
            let after = if walled {
                natural
            } else if w >= 1.0 {
                goal
            } else {
                natural + (goal - natural) * w
            };
            field.set_sample(c, r, after);
            stats.samples += 1;
            stats.changed += u64::from(field.sample(c, r) != Some(before));
            stats.walls += u64::from(walled && (goal - natural).abs() > 0.0);
        }
    }

    /// Whether the sample (`c`, `r`) of the levelled `field` is held back by the road's wall:
    /// it lies beyond the footprint, its natural height differs more than the wall's
    /// `above_m` from the bed there, and it still has its natural height. What [`Plan::walls`]
    /// reads at the corners of a terrain cell.
    fn walled(
        &self,
        profile: &Profile,
        natural: &HeightField,
        field: &HeightField,
        c: usize,
        r: usize,
        grid: &Grid,
    ) -> bool {
        let Some(above) = self.flatten.wall.as_ref().map(|w| w.above_m) else {
            return false;
        };
        let (Some(n), Some(l)) = (natural.sample(c, r), field.sample(c, r)) else {
            return false;
        };
        if n != l {
            return false;
        }
        let (d, s) = self.distance(grid.x(c), grid.z(r));
        if d <= 0.0 {
            return false;
        }
        let natural = f64::from(n);
        let goal = match self.flatten.max_cut_m {
            Some(cap) => natural + (profile.at(s) - natural).clamp(-cap, cap),
            None => profile.at(s),
        };
        (goal - natural).abs() > above
    }
}

impl Entity {
    /// The recipe that levels the ground under its road, when the road has `flatten`:
    /// its centre line in world coordinates, its tier and the option. `None` for any other
    /// entity, so comparing two tells whether a change moves the ground. Without the
    /// junctions the road meets: those follow from every road of the world
    /// ([`crate::World::flatteners`]).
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

    /// Half the road's width at the point `p`, at the foot of its perpendicular onto the span.
    fn half_at(&self, p: [f64; 2]) -> f64 {
        let t = if self.len > 0.0 {
            ((p[0] - self.a[0]) * self.u[0] + (p[1] - self.a[1]) * self.u[1]) / self.len
        } else {
            0.0
        }
        .clamp(0.0, 1.0);
        self.half + self.taper * t
    }

    /// Half the road's width at station `s`, which lies on this span.
    fn half_at_station(&self, s: f64) -> f64 {
        let t = if self.len > 0.0 {
            ((s - self.s) / self.len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.half + self.taper * t
    }

    /// Where this segment and `other` cross, if they do (not where one merely lies along the
    /// other: parallel segments never cross here).
    fn crossing(&self, other: &Span) -> Option<[f64; 2]> {
        let r = [self.b[0] - self.a[0], self.b[1] - self.a[1]];
        let s = [other.b[0] - other.a[0], other.b[1] - other.a[1]];
        let denom = r[0] * s[1] - r[1] * s[0];
        if !denom.is_finite() || denom.abs() <= 1e-12 {
            return None;
        }
        let q = [other.a[0] - self.a[0], other.a[1] - self.a[1]];
        let t = (q[0] * s[1] - q[1] * s[0]) / denom;
        let u = (q[0] * r[1] - q[1] * r[0]) / denom;
        if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&u) {
            return None;
        }
        Some([self.a[0] + r[0] * t, self.a[1] + r[1] * t])
    }
}

/// The heights along a flattening road's centre line: at every station its distance along the
/// centre line and the ground it levels to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Profile {
    s: Vec<f64>,
    at: Vec<[f64; 2]>,
    h: Vec<f64>,
}

impl Profile {
    /// The profile of a road with `spans` and a centre line of `length` metres over `field`,
    /// as its `flatten` says: the natural ground read every [`ROAD_FLATTEN_STEP_M`] metres and
    /// at the end, then followed (smoothed with a triangular mean that weighs every station
    /// the same, the ground mirrored beyond the ends) or balanced (the window mean, brought
    /// under the grade).
    fn of(field: &HeightField, spans: &[Span], length: f64, flatten: &RoadFlatten) -> Profile {
        let (s, at, ground) = stations(field, spans, length);
        let last = ground.len().saturating_sub(1);
        let mirror = |k: isize| -> f64 {
            let inside = |k: isize| k.clamp(0, last as isize) as usize;
            let value = |k: usize| ground.get(k).copied().unwrap_or(0.0);
            // Beyond the ends the ground is continued as its own mirror image in value (twice
            // the end's height less what lies as far inside), so a road that climbs or
            // descends keeps its slope to its last station: two roads that meet end to end
            // meet at the same height.
            if k < 0 {
                2.0 * value(0) - value(inside(-k))
            } else if k > last as isize {
                2.0 * value(last) - value(inside(2 * last as isize - k))
            } else {
                value(k as usize)
            }
        };
        let h = match flatten.profile {
            RoadProfile::Follow => {
                let half = ROAD_FLATTEN_SMOOTH_STATIONS;
                let reach = (half + 1) as f64;
                (0..ground.len())
                    .map(|i| {
                        let mut sum = 0.0;
                        for d in -(half as isize)..=(half as isize) {
                            sum += mirror(i as isize + d) * (1.0 - (d as f64).abs() / reach);
                        }
                        sum / reach
                    })
                    .collect()
            }
            RoadProfile::Balanced => {
                // The window in stations: an odd count round the station, at least three.
                let window = flatten
                    .balance_window_m
                    .unwrap_or(ROAD_BALANCE_WINDOW_DEFAULT_M)
                    .max(ROAD_BALANCE_WINDOW_MIN_M);
                let half = (window / (2.0 * ROAD_FLATTEN_STEP_M)).round().max(1.0) as usize;
                let mean: Vec<f64> = (0..ground.len())
                    .map(|i| {
                        let mut sum = 0.0;
                        for d in -(half as isize)..=(half as isize) {
                            sum += mirror(i as isize + d);
                        }
                        sum / (2 * half + 1) as f64
                    })
                    .collect();
                let grade = flatten
                    .max_grade
                    .unwrap_or(ROAD_GRADE_DEFAULT_PCT)
                    .max(f64::MIN_POSITIVE)
                    / 100.0;
                limit_grade(&mean, &s, grade)
            }
        };
        Profile { s, at, h }
    }

    /// The profile's height at `s` metres along the centre line.
    pub(crate) fn at(&self, s: f64) -> f64 {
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

    /// The stations: metres along the centre line, where on the ground plane, and the height
    /// the road levels to there.
    pub(crate) fn stations(&self) -> impl Iterator<Item = ProfileStation> + '_ {
        self.s
            .iter()
            .zip(self.at.iter())
            .zip(self.h.iter())
            .map(|((&s, &at), &h)| ProfileStation {
                s_m: s,
                at,
                height_m: h,
            })
    }
}

/// A station of a road's profile ([`RoadProfileRead`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileStation {
    /// Metres along the centre line from its start.
    pub s_m: f64,
    /// Where the station is on the ground plane, world `[x, z]`.
    pub at: [f64; 2],
    /// The height the road levels the ground to there, metres.
    pub height_m: f64,
}

/// A road's profile as a query shows it ([`World::road_profile`]): how it is chosen and its
/// stations. Derived, never stored.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadProfileRead {
    /// How the profile is chosen.
    pub kind: RoadProfile,
    /// The stations, from the start of the road.
    pub stations: Vec<ProfileStation>,
}

/// The stations of a centre line of `length` metres with the natural ground at each: every
/// [`ROAD_FLATTEN_STEP_M`] metres and at the end. Beyond the terrain the nearest edge sample
/// stands in.
fn stations(
    field: &HeightField,
    spans: &[Span],
    length: f64,
) -> (Vec<f64>, Vec<[f64; 2]>, Vec<f64>) {
    let step = ROAD_FLATTEN_STEP_M;
    let regular = (length / step).floor();
    // A station count beyond the work cap is refused before this (and a validated world
    // never gets here); nothing is allocated for it.
    if !(regular.is_finite() && (0.0..=ROAD_FLATTEN_WORK_MAX as f64).contains(&regular)) {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let regular = regular as usize;
    let last_regular = regular as f64 * step;
    let count = regular
        .saturating_add(1)
        .saturating_add(usize::from(length > last_regular));
    let mut s = Vec::with_capacity(count);
    let mut at = Vec::with_capacity(count);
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
        let where_ = if t >= 1.0 {
            span.b
        } else {
            [
                span.a[0] + (span.b[0] - span.a[0]) * t,
                span.a[1] + (span.b[1] - span.a[1]) * t,
            ]
        };
        s.push(at_s);
        at.push(where_);
        ground.push(field.clamped_height(where_[0], where_[1]).unwrap_or(0.0));
    }
    (s, at, ground)
}

/// The flattening roads of a world with their profiles and the levels of their junctions,
/// ready to apply.
pub(crate) struct Plan {
    flatteners: Vec<(Flattener, Profile)>,
    /// Every junction of the roads once, with the level of its patch: the mean of its roads'
    /// profiles at the centre.
    junctions: Vec<(RoadJunction, f64)>,
}

impl Plan {
    /// The plan for `flatteners` (in the order they apply, with their junctions as
    /// [`crate::World::flatteners`] gives them) over `field`, whose heights must be the natural
    /// ground wherever a centre line's station reads it. An error when a road's work is over
    /// [`ROAD_FLATTEN_WORK_MAX`], before anything changes.
    pub(crate) fn of(
        flatteners: &[Flattener],
        field: &HeightField,
        grid: &Grid,
    ) -> Result<Plan, WorldError> {
        let mut out = Vec::with_capacity(flatteners.len());
        let mut by_id: BTreeMap<EntityId, usize> = BTreeMap::new();
        for (k, f) in flatteners.iter().enumerate() {
            let work = f.work(grid);
            if work > ROAD_FLATTEN_WORK_MAX {
                return Err(f.too_big(work));
            }
            let profile = Profile::of(field, &f.spans, f.length, &f.flatten);
            by_id.insert(f.id, k);
            out.push((f.clone(), profile));
        }
        let mut junctions: Vec<(RoadJunction, f64)> = Vec::new();
        for (f, _) in &out {
            for junction in &f.junctions {
                if junctions.iter().any(|(j, _)| j == junction) {
                    continue;
                }
                let mut sum = 0.0;
                let mut count = 0.0;
                for meeting in &junction.meetings {
                    if let Some(&k) = by_id.get(&meeting.road)
                        && let Some((_, profile)) = out.get(k)
                    {
                        sum += profile.at(meeting.s);
                        count += 1.0;
                    }
                }
                let level = if count > 0.0 { sum / count } else { 0.0 };
                junctions.push((junction.clone(), level));
            }
        }
        Ok(Plan {
            flatteners: out,
            junctions,
        })
    }

    /// The roads of the plan, with their profiles.
    pub(crate) fn flatteners(&self) -> impl Iterator<Item = &(Flattener, Profile)> {
        self.flatteners.iter()
    }

    /// The roads of the plan by entity.
    pub(crate) fn road(&self, id: EntityId) -> Option<&(Flattener, Profile)> {
        self.flatteners.iter().find(|(f, _)| f.id == id)
    }

    /// Every junction patch with the level of its ground.
    pub(crate) fn junctions(&self) -> &[(RoadJunction, f64)] {
        &self.junctions
    }

    /// The retaining walls of the plan's roads with a `wall`, over the levelled `field` (the
    /// natural ground being `natural`): one per triangle of a terrain cell that has one foot
    /// on the road's ground and one on ground the wall held back. In a fixed order: by road,
    /// then by cell and triangle.
    pub(crate) fn walls(
        &self,
        grid: &Grid,
        natural: &HeightField,
        field: &HeightField,
    ) -> Vec<RetainingWall> {
        let mut out = Vec::new();
        for (f, profile) in &self.flatteners {
            if f.flatten.wall.is_none() {
                continue;
            }
            let Some(rect) = f.zone_rect(grid) else {
                continue;
            };
            let (c1, r1) = (
                rect.c1.min(grid.cols.saturating_sub(2)),
                rect.r1.min(grid.rows.saturating_sub(2)),
            );
            for r in rect.r0..=r1 {
                for c in rect.c0..=c1 {
                    // The four samples of the cell (col, row), each with whether it is on
                    // the road's ground or held back by its wall, and its levelled height.
                    let corners: Vec<(usize, usize, bool, bool, f64)> =
                        [[c, r], [c + 1, r], [c + 1, r + 1], [c, r + 1]]
                            .iter()
                            .map(|&[cc, rr]| {
                                // On the road's footprint the ground is the road's
                                // bed, whether or not the road moved it there.
                                let (d, _) = f.distance(grid.x(cc), grid.z(rr));
                                let held = f.walled(profile, natural, field, cc, rr, grid);
                                let h = f64::from(field.sample(cc, rr).unwrap_or(0.0));
                                (cc, rr, d <= 0.0, held, h)
                            })
                            .collect();
                    // A corner that is not there (it always is) reads as this cell's first
                    // sample, on no ground.
                    let corner =
                        |k: usize| corners.get(k).copied().unwrap_or((c, r, false, false, 0.0));
                    // The two triangles of the cell, as the height field splits it.
                    for tri in [[0, 1, 2], [0, 3, 2]] {
                        let road = tri.iter().filter(|&&k| corner(k).2).count();
                        let wall = tri.iter().filter(|&&k| corner(k).3).count();
                        if road == 0 || wall == 0 {
                            continue;
                        }
                        let plan = tri.map(|k| [grid.x(corner(k).0), grid.z(corner(k).1)]);
                        let mut low = f64::INFINITY;
                        let mut high = f64::NEG_INFINITY;
                        let mut road_high = 0.0f64;
                        let mut road_n = 0.0f64;
                        for k in tri {
                            let (_, _, on_road, _, h) = corner(k);
                            low = low.min(h);
                            high = high.max(h);
                            if on_road {
                                road_high += h;
                                road_n += 1.0;
                            }
                        }
                        let rise = high - low;
                        if !(rise.is_finite() && rise > 0.0) {
                            continue;
                        }
                        let heights = tri.map(|k| corner(k).4);
                        // Counter-clockwise as the algebra counts it: the second triangle of a
                        // cell is clockwise, and the wall's faces follow the plan's order.
                        let (plan, heights) = if crate::prism::twice_signed_area(&plan) < 0.0 {
                            (
                                [plan[0], plan[2], plan[1]],
                                [heights[0], heights[2], heights[1]],
                            )
                        } else {
                            (plan, heights)
                        };
                        out.push(RetainingWall {
                            road: f.id,
                            plan,
                            heights,
                            road_high: road_n > 0.0 && road_high / road_n > (low + high) / 2.0,
                        });
                    }
                }
            }
        }
        out
    }
}

/// A retaining wall of a road that flattens the ground ([`RoadFlatten::wall`]): one triangle
/// of a terrain cell where the road's ground meets ground the wall held back, between the two
/// heights. Nothing is stored: [`crate::World::retaining_walls`] finds them from the ground.
#[derive(Clone, Debug, PartialEq)]
pub struct RetainingWall {
    /// The road.
    pub road: EntityId,
    /// The triangle's corners on the ground plane, world `[x, z]`, counter-clockwise as the
    /// algebra counts it.
    pub plan: [[f64; 2]; 3],
    /// The levelled height at each corner, in the plan's order.
    heights: [f64; 3],
    /// Whether the road's ground is the higher one: the wall is a fill's, with its top at the
    /// road's level; else a cut's, with its floor there.
    road_high: bool,
}

impl RetainingWall {
    /// The wall's foot, metres: the lower of the two grounds.
    pub fn bottom(&self) -> f64 {
        self.heights.iter().copied().fold(f64::INFINITY, f64::min)
    }

    /// The wall's top, metres: the higher of the two grounds.
    pub fn top(&self) -> f64 {
        self.heights
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max)
    }

    /// Whether the road's ground is the higher one (a fill the wall holds back).
    pub fn road_is_high(&self) -> bool {
        self.road_high
    }

    /// The wall's faces as one mesh of triangles in world coordinates: one face between every
    /// two corners of different grounds, and the ground at the road's side (the top of a fill,
    /// the floor of a cut). Normals are unit length and point out of the solid; triangles are
    /// counter-clockwise seen from outside. An error when a corner is not finite.
    pub fn surface(&self) -> Result<PrismMesh, WorldError> {
        self.surface_with_uvs([1.0; 2]).map(|(mesh, _)| mesh)
    }

    /// [`Self::surface`] with a texture coordinate per vertex, in tiles of `tile` metres
    /// (`[along, up]` on the wall's faces, `[x, z]` from the first corner on the ground at
    /// the road's side): an image of the wall's material covers the faces.
    pub fn surface_with_uvs(
        &self,
        tile: [f64; 2],
    ) -> Result<(PrismMesh, Vec<[f64; 2]>), WorldError> {
        let tile = if tile.iter().all(|t| t.is_finite() && *t > 0.0) {
            tile
        } else {
            [1.0; 2]
        };
        let mut mesh = PrismMesh::default();
        let mut uvs: Vec<[f64; 2]> = Vec::new();
        let fault = |what: &str| WorldError::Invalid {
            entity: Some(self.road),
            field: "road.flatten.wall".into(),
            value: what.to_string(),
            expected: "a retaining wall whose corners are finite".into(),
        };
        let vertex = |mesh: &mut PrismMesh,
                      uvs: &mut Vec<[f64; 2]>,
                      at: [f64; 2],
                      y: f64,
                      normal: [f64; 3],
                      uv: [f64; 2]|
         -> Result<u32, WorldError> {
            let position = [at[0], y, at[1]];
            if !position.iter().all(|v| v.is_finite()) || !normal.iter().all(|v| v.is_finite()) {
                return Err(fault("a corner that is not finite"));
            }
            let index =
                u32::try_from(mesh.positions.len()).map_err(|_| fault("too many vertices"))?;
            mesh.positions.push(position);
            mesh.normals.push(normal);
            uvs.push(uv);
            Ok(index)
        };
        let corners = [
            (self.plan[0], self.heights[0]),
            (self.plan[1], self.heights[1]),
            (self.plan[2], self.heights[2]),
        ];
        for ((p, hp), (q, hq), (o, _)) in [
            (corners[0], corners[1], corners[2]),
            (corners[1], corners[2], corners[0]),
            (corners[2], corners[0], corners[1]),
        ] {
            if hp == hq {
                continue;
            }
            let (dx, dz) = (q[0] - p[0], q[1] - p[1]);
            let length = (dx * dx + dz * dz).sqrt();
            if !(length.is_finite() && length > 0.0) {
                continue;
            }
            // The right-hand normal of the way p to q, turned round when it points into the
            // triangle (at the third corner): the face looks out of the wall.
            let mut normal = [dz / length, 0.0, -dx / length];
            let into = normal[0] * (o[0] - p[0]) + normal[2] * (o[1] - p[1]);
            let flipped = into > 0.0;
            if flipped {
                normal = [-normal[0], 0.0, -normal[2]];
            }
            let (low, high) = (hp.min(hq), hp.max(hq));
            let along = length / tile[0];
            let up = (high - low) / tile[1];
            let p0 = vertex(&mut mesh, &mut uvs, p, low, normal, [0.0, 0.0])?;
            let q0 = vertex(&mut mesh, &mut uvs, q, low, normal, [along, 0.0])?;
            let p1 = vertex(&mut mesh, &mut uvs, p, high, normal, [0.0, up])?;
            let q1 = vertex(&mut mesh, &mut uvs, q, high, normal, [along, up])?;
            // Counter-clockwise seen from where the normal points, as `crate::prism` winds a
            // wall: (a0, b1, b0) and (a0, a1, b1) for its normal.
            if flipped {
                mesh.indices.extend([p0, q0, q1, p0, q1, p1]);
            } else {
                mesh.indices.extend([p0, q1, q0, p0, p1, q1]);
            }
        }
        // The ground at the road's side: the top of a fill, the floor of a cut. Counter-
        // clockwise in (x, z) as the algebra counts it faces down (y is up); the top takes the
        // triangle reversed.
        let y = if self.road_high {
            self.top()
        } else {
            self.bottom()
        };
        let normal = if self.road_high {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, -1.0, 0.0]
        };
        let (first, second, third) = if self.road_high {
            (self.plan[0], self.plan[2], self.plan[1])
        } else {
            (self.plan[0], self.plan[1], self.plan[2])
        };
        let at = |p: [f64; 2]| {
            [
                (p[0] - self.plan[0][0]) / tile[0],
                (p[1] - self.plan[0][1]) / tile[1],
            ]
        };
        let v0 = vertex(&mut mesh, &mut uvs, first, y, normal, at(first))?;
        let v1 = vertex(&mut mesh, &mut uvs, second, y, normal, at(second))?;
        let v2 = vertex(&mut mesh, &mut uvs, third, y, normal, at(third))?;
        mesh.indices.extend([v0, v1, v2]);
        Ok((mesh, uvs))
    }
}

impl World {
    /// Every road of the world that flattens the ground, in the order they are applied: from
    /// the lower tier to the higher, in id order on a tie, each with the junction patches it
    /// meets ([`Self::road_junctions`]). Entities are in id order, so the list of a world that
    /// did not change is the same each time.
    pub fn flatteners(&self) -> Vec<Flattener> {
        let mut out: Vec<Flattener> = self.entities().filter_map(Entity::flattener).collect();
        out.sort_by_key(Flattener::tier);
        let roads: BTreeMap<EntityId, &Road> = self
            .entities()
            .filter_map(|e| e.road().map(|r| (e.id, r)))
            .collect();
        attach(&mut out, &roads);
        out
    }

    /// The profile of the road `id` as a query shows it ([`RoadProfileRead`]), computed from
    /// `ground` as the ground of this world: how it is chosen and its stations. `Ok(None)` for
    /// a road that does not flatten the ground or no road at all. Nothing is stored.
    pub fn road_profile(
        &self,
        id: EntityId,
        ground: &Ground,
    ) -> Result<Option<RoadProfileRead>, WorldError> {
        let Some(f) = self.flatteners().into_iter().find(|f| f.id() == id) else {
            return Ok(None);
        };
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        let grid = terrain.grid()?;
        let natural = ground.natural.as_deref().unwrap_or(&ground.field);
        let plan = Plan::of(std::slice::from_ref(&f), natural, &grid)?;
        let Some((_, profile)) = plan.road(id) else {
            return Ok(None);
        };
        Ok(Some(RoadProfileRead {
            kind: f.flatten().profile,
            stations: profile.stations().collect(),
        }))
    }

    /// The retaining walls of the roads that flatten the ground with a `wall`
    /// ([`RoadFlatten::wall`]), from `ground`: one per triangle of a terrain cell where the
    /// road's ground meets ground the wall held back. `ground` must be the ground of this
    /// world ([`Self::build_ground`]). Nothing is stored: the walls follow from the roads and
    /// the ground. An error when a wall cannot be built.
    pub fn retaining_walls(
        &self,
        ground: &crate::Ground,
    ) -> Result<Vec<RetainingWall>, WorldError> {
        self.retaining_walls_over(
            ground.natural.as_deref().unwrap_or(&ground.field),
            &ground.field,
        )
    }

    /// [`Self::retaining_walls`] of a ground given as its two fields: `natural`, the
    /// terrain's own, and `field`, the levelled ground.
    pub fn retaining_walls_over(
        &self,
        natural: &HeightField,
        field: &HeightField,
    ) -> Result<Vec<RetainingWall>, WorldError> {
        if !self.entities().any(|e| {
            e.road()
                .is_some_and(|r| r.flatten.as_ref().is_some_and(|f| f.wall.is_some()))
        }) {
            return Ok(Vec::new());
        }
        let Some(terrain) = &self.terrain else {
            return Ok(Vec::new());
        };
        let grid = terrain.grid()?;
        let plan = Plan::of(&self.flatteners(), natural, &grid)?;
        Ok(plan.walls(&grid, natural, field))
    }
}

/// What levelling the ground took and did (AGENTS.md rule 18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlattenStats {
    /// Flattening roads applied over at least one tile.
    pub roads: usize,
    /// Junction patches levelled.
    pub junctions: usize,
    /// Samples inside a road's footprint or shoulder that were set.
    pub samples: u64,
    /// Of them, the samples whose height changed.
    pub changed: u64,
    /// Samples a retaining wall held at their natural height.
    pub walls: u64,
}

/// `t` eased: 0 at 0, 1 at 1, flat at both ends.
pub(crate) fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A box as `[x0, z0, x1, z1]`.
fn box4(b: Box2) -> [f64; 4] {
    [b.0[0], b.0[1], b.1[0], b.1[1]]
}

pub(crate) fn boxes_meet(a: Box2, b: Box2) -> bool {
    a.0[0] <= b.1[0] && b.0[0] <= a.1[0] && a.0[1] <= b.1[1] && b.0[1] <= a.1[1]
}
