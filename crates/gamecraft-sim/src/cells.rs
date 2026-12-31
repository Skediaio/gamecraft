//! The characters of a running world by cell, for the rays of one tick
//! (`docs/design/ballistics.md`, *Hits*).
//!
//! The spatial index ([`crate::index`]) holds what stands still. A character moves every
//! tick, so it is not in it, and every substep of every projectile used to walk the whole list
//! of characters to find whom it hit: with 200 rounds in flight and 8 substeps, 1600 walks
//! over every character per tick. This is the list for one tick.
//!
//! - **Made again once per tick** that flies a projectile, after the characters moved
//!   ([`CharacterCells::rebuild`]): every capsule a substep of that tick may test. The
//!   characters move before the projectiles fly and nothing moves them again until the next
//!   tick; what a round can still change is a body's posture, when a wound breaks a leg and
//!   the body drops where it stands ([`Posture::dropped`], `combat::wound_body`). So each
//!   character is in the list as it stands, and again as it lies where a broken leg puts it,
//!   when that is another capsule. Each is in each cell of a uniform grid over the ground
//!   plane (cells of [`CELL_M`]) that the ground footprint of the capsule touches, grown by
//!   [`MARGIN_M`]. A character that is down when the tick's rounds set out is in it as it lies
//!   on its side ([`Posture::body_capsule`]), but for one in a seat, which is in it where the
//!   seat has it ([`crate::seats::place_of`]); one that a round downs in the tick stands to
//!   the end of it ([`crate::combat::Field::down`]).
//! - **A segment visits only the cells its ground projection crosses**
//!   ([`CharacterCells::near`]): a grid walk, first to last. A point of a capsule lies within
//!   its footprint, so a hit lies in a cell the segment crosses. Each capsule also knows the
//!   box it fills, so a segment that passes over a body, under it or beside it tests none of
//!   it: a substep is under a metre long for most rounds, and a cell holds a squad.
//! - **The same hit as the walk gave.** The characters come out in id order, each once, and
//!   the substep tests each with the capsule of the posture its body has at that moment
//!   ([`crate::combat`]), through the same [`crate::ray::ray_capsule`] with the same choice:
//!   the nearest, and on a tie the first in id order. A capsule whose footprint is not finite
//!   or touches more than [`MAX_CHARACTER_CELLS`] cells is found in every cell, and a segment
//!   whose walk would cross more cells than there are characters to test takes every
//!   character: the walk again, as slow and as exact.
//!
//! Deterministic: the characters in id order, the cells in a fixed order, no hash map.

use std::collections::BTreeMap;

use gamecraft_world::{Character, Entity, EntityId, World};

use crate::seats::{BodyPlace, place_of};
use crate::{Body, Posture};

/// The side of a cell, metres. A substep of a projectile is at most 6.25 m long (the fastest
/// launcher, 3000 m/s, in 1/480 s), so a segment crosses one cell, two, or the corner of a
/// third: the characters it looks at are those of a few cells around its path. A crowd
/// stands in squads: a cell of this size holds one squad, not the next one's.
pub const CELL_M: f64 = 8.0;
/// A character's footprint is grown by this before its cells are found, metres. The ground
/// projection of the segment (computed in floating point, its walk stepping from grid line to
/// grid line) and the footprint of the capsule (whose hit point lies on its surface, to
/// within rounding) can disagree about a cell boundary by a rounding error, never by a
/// centimetre: a character the segment hits is never left out of a cell the walk visits.
pub const MARGIN_M: f64 = 0.01;
/// Most cells a capsule's footprint may touch before it is found in every cell: a body lies
/// within 64 cells (512 m at [`CELL_M`]); beyond that a capsule is larger than any crowd, and
/// every segment tests it, as every character was tested before.
pub const MAX_CHARACTER_CELLS: usize = 64;
/// A segment whose walk crosses more cells than this many per character (and more than 64)
/// tests every character instead: fewer tests than cell visits.
const CELLS_PER_CHARACTER: usize = 4;

/// A capsule a substep of a projectile may test this tick: a character's, as a posture puts
/// it ([`Posture::body_capsule`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Capsule {
    /// The character.
    pub(crate) id: EntityId,
    /// The centres of the capsule's end spheres ([`Posture::capsule`]).
    pub(crate) a: [f64; 3],
    /// See [`Capsule::a`].
    pub(crate) b: [f64; 3],
    /// Its radius, metres.
    pub(crate) radius: f64,
}

impl Capsule {
    /// The capsule of the character `entity` as `posture` puts it where it stands, or lies.
    fn of(
        id: EntityId,
        entity: &Entity,
        posture: Posture,
        character: &Character,
        place: BodyPlace,
    ) -> Capsule {
        let (a, b, radius) =
            posture.body_capsule(entity.position, entity.rotation_y_deg, character, place);
        Capsule { id, a, b, radius }
    }

    /// The least and the most the capsule reaches along each axis, metres, with [`MARGIN_M`].
    fn spans(&self) -> [(f64, f64); 3] {
        let ([ax, ay, az], [bx, by, bz]) = (self.a, self.b);
        [(ax, bx), (ay, by), (az, bz)].map(|(a, b)| {
            (
                a.min(b) - self.radius - MARGIN_M,
                a.max(b) + self.radius + MARGIN_M,
            )
        })
    }

    /// The cells of the grid the capsule's ground footprint touches, grown by [`MARGIN_M`]:
    /// from and to, inclusive. `None` when the footprint is not finite or touches more cells
    /// than [`MAX_CHARACTER_CELLS`]: the capsule is found in every cell.
    fn cells(&self) -> Option<([i64; 2], [i64; 2])> {
        cells_of(
            [
                self.a[0].min(self.b[0]) - self.radius - MARGIN_M,
                self.a[2].min(self.b[2]) - self.radius - MARGIN_M,
            ],
            [
                self.a[0].max(self.b[0]) + self.radius + MARGIN_M,
                self.a[2].max(self.b[2]) + self.radius + MARGIN_M,
            ],
        )
    }
}

/// The cells a box on the ground plane touches: from and to, inclusive. `None` for a box
/// that is not finite or touches more cells than [`MAX_CHARACTER_CELLS`].
fn cells_of(lo: [f64; 2], hi: [f64; 2]) -> Option<([i64; 2], [i64; 2])> {
    if ![lo[0], lo[1], hi[0], hi[1]].iter().all(|v| v.is_finite()) {
        return None;
    }
    let cell = |v: [f64; 2]| -> Option<[i64; 2]> {
        Some([
            i64::try_from((v[0] / CELL_M).floor() as i128).ok()?,
            i64::try_from((v[1] / CELL_M).floor() as i128).ok()?,
        ])
    };
    let (from, to) = (cell(lo)?, cell(hi)?);
    let side = |a: i64, b: i64| (b as i128 - a as i128).max(0) as u128;
    let count = side(from[0], to[0])
        .saturating_add(1)
        .saturating_mul(side(from[1], to[1]).saturating_add(1));
    (count <= MAX_CHARACTER_CELLS as u128).then_some((from, to))
}

/// One cell's capsules: a run of [`CharacterCells::entries`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// The cell.
    at: [i64; 2],
    /// Where the run starts in `entries` and how many it holds: pairs of a cell and a capsule
    /// (an index into [`CharacterCells::shapes`]), the characters ascending and each one's
    /// standing capsule before the one it is dropped to, so in id order.
    start: usize,
    len: usize,
    /// The heights the run's capsules reach, from the ground up (with [`MARGIN_M`]).
    y_lo: f64,
    /// See [`Run::y_lo`].
    y_hi: f64,
}

/// The characters of a running world by cell, for one tick.
#[derive(Clone, Debug, Default)]
pub(crate) struct CharacterCells {
    /// The characters of the tick, in id order: how many there are.
    characters: usize,
    /// The box of each of `shapes`, in their order ([`Capsule::spans`]).
    boxes: Vec<[(f64, f64); 3]>,
    /// Every capsule a substep of the tick may test: for each character, in id order, the one
    /// of its posture where it stands, then (when that is another capsule) the one of where a
    /// broken leg drops it.
    shapes: Vec<Capsule>,
    /// Each capsule once per cell its footprint touches: the cell and the capsule (an index
    /// into `shapes`), sorted by cell, then by capsule.
    entries: Vec<([i64; 2], u32)>,
    /// The cells that hold capsules, in the order of `entries`.
    runs: Vec<Run>,
    /// The capsules found in every cell: an index into `shapes` each, ascending.
    everywhere: Vec<u32>,
}

impl CharacterCells {
    /// The list of one tick: every character of `characters` (in id order) with the capsule
    /// its posture in `bodies` puts it at, where it stands in `world`, and the capsule of
    /// where a round that breaks its leg in this tick drops it. Nothing else of the tick
    /// changes either: the characters move before the projectiles fly, and while they fly a
    /// round changes no position, only that posture.
    pub(crate) fn rebuild(
        &mut self,
        world: &World,
        characters: &[EntityId],
        bodies: &BTreeMap<EntityId, Body>,
    ) {
        self.characters = 0;
        self.shapes.clear();
        self.boxes.clear();
        self.entries.clear();
        self.runs.clear();
        self.everywhere.clear();
        for &id in characters {
            let Some(entity) = world.entity(id) else {
                continue;
            };
            let Some(character) = entity.character() else {
                continue;
            };
            let posture = bodies.get(&id).map_or_else(Posture::default, |b| b.posture);
            let place = place_of(world, bodies, id);
            let standing = Capsule::of(id, entity, posture, character, place);
            let dropped = posture.dropped();
            let fallen =
                (dropped != posture).then(|| Capsule::of(id, entity, dropped, character, place));
            // Two capsules at most, and a world holds at most a million entities: both
            // indices fit; a list that cannot hold them ends there.
            let count = 1 + usize::from(fallen.is_some());
            let Ok(past) = u32::try_from(self.shapes.len().saturating_add(count)) else {
                break;
            };
            self.characters += 1;
            for (k, capsule) in std::iter::once(standing).chain(fallen).enumerate() {
                // `k` places after the first of this character: the last is one below `past`.
                let index = past - (count - k) as u32;
                match capsule.cells() {
                    Some((from, to)) => {
                        for cx in from[0]..=to[0] {
                            for cz in from[1]..=to[1] {
                                self.entries.push(([cx, cz], index));
                            }
                        }
                    }
                    None => self.everywhere.push(index),
                }
            }
            self.shapes.extend(std::iter::once(standing).chain(fallen));
            self.boxes
                .extend(std::iter::once(standing).chain(fallen).map(|c| c.spans()));
        }
        self.entries.sort_unstable();
        let mut runs = std::mem::take(&mut self.runs);
        runs.clear();
        let mut rest = self.entries.iter().copied().enumerate().peekable();
        while let Some((start, (at, index))) = rest.next() {
            let (mut len, mut heights) = (1usize, self.heights_of(index));
            while let Some(&(_, (next_at, next))) = rest.peek()
                && next_at == at
            {
                rest.next();
                len += 1;
                let next_heights = self.heights_of(next);
                heights = (heights.0.min(next_heights.0), heights.1.max(next_heights.1));
            }
            runs.push(Run {
                at,
                start,
                len,
                y_lo: heights.0,
                y_hi: heights.1,
            });
        }
        self.runs = runs;
    }

    /// The heights the capsule `index` reaches: those of the capsule, or every height without
    /// one (which cannot happen: every index is a capsule of the list).
    fn heights_of(&self, index: u32) -> (f64, f64) {
        self.boxes
            .get(index as usize)
            .map_or((f64::NEG_INFINITY, f64::INFINITY), |[_, y, _]| *y)
    }

    /// The characters the segment from `from` along the unit `dir`, `len` metres long, could
    /// hit: in id order, each once, in `out` (emptied first). Every character whose capsule of
    /// this tick the segment meets is among them; the others are those near its path.
    pub(crate) fn near(&self, from: [f64; 3], dir: [f64; 3], len: f64, out: &mut Vec<EntityId>) {
        out.clear();
        let segment = spans_of(from, dir, len);
        let mut take = |cell: [i64; 2]| self.take(cell, &segment, out);
        if !self.walk(from, dir, len, &mut take) {
            // More cells than characters to test: every character, as the walk over the list
            // looked at every one.
            out.clear();
            out.extend(self.shapes.iter().map(|capsule| capsule.id));
        }
        out.extend(
            self.everywhere
                .iter()
                .filter_map(|&index| self.shapes.get(index as usize))
                .map(|capsule| capsule.id),
        );
        out.sort_unstable();
        out.dedup();
    }

    /// Adds to `out` the characters of `cell` whose box has a point in common with the box
    /// `segment` of a segment ([`spans_of`]).
    fn take(&self, cell: [i64; 2], segment: &[(f64, f64); 3], out: &mut Vec<EntityId>) {
        let [_, (y_lo, y_hi), _] = *segment;
        // The runs are in the order of the entries: by cell.
        let at = self.runs.partition_point(|run| run.at < cell);
        let Some(run) = self.runs.get(at).filter(|run| run.at == cell) else {
            return;
        };
        // Not a number on either side: a height that cannot be compared is no reason to
        // leave a character out.
        if y_hi < run.y_lo || y_lo > run.y_hi {
            return;
        }
        let end = run.start.saturating_add(run.len);
        let Some(entries) = self.entries.get(run.start..end) else {
            return;
        };
        for &(_, index) in entries {
            let (Some(capsule), Some(spans)) = (
                self.shapes.get(index as usize),
                self.boxes.get(index as usize),
            ) else {
                continue;
            };
            // The cell's heights are the widest of its capsules; each capsule has its own
            // box: a round at the height of a standing body does not test the one that lies
            // there, and one that flies past a squad tests those it flies close by. (Not a
            // number leaves nobody out, as above.)
            if spans
                .iter()
                .zip(segment)
                .any(|((lo, hi), (from, to))| to < lo || from > hi)
            {
                continue;
            }
            out.push(capsule.id);
        }
    }

    /// Walks the cells the ground projection of the segment crosses, first to last, and hands
    /// each to `visit`: Amanatides and Woo's line algorithm, as [`crate::SpatialIndex`]
    /// walks its own grid. `false` when there are more of them than it is worth (more than
    /// [`CELLS_PER_CHARACTER`] per character, and more than 64), or when the segment is not
    /// where cells are (a coordinate beyond them): the caller tests every character then.
    fn walk(
        &self,
        from: [f64; 3],
        dir: [f64; 3],
        len: f64,
        visit: &mut impl FnMut([i64; 2]),
    ) -> bool {
        // In cells: the ends of the ground projection.
        let (u0, v0) = (from[0] / CELL_M, from[2] / CELL_M);
        let (u1, v1) = (
            (from[0] + dir[0] * len) / CELL_M,
            (from[2] + dir[2] * len) / CELL_M,
        );
        let (du, dv) = (u1 - u0, v1 - v0);
        let along = du.abs() + dv.abs();
        let most = (self.characters.saturating_mul(CELLS_PER_CHARACTER).max(64)) as f64;
        if !along.is_finite() || along > most {
            return false;
        }
        let floor = |u: f64| i64::try_from(u.floor() as i128);
        let (Ok(mut cx), Ok(mut cz)) = (floor(u0), floor(v0)) else {
            return false;
        };
        let step = |d: f64| {
            if d > 0.0 {
                1
            } else if d < 0.0 {
                -1
            } else {
                0
            }
        };
        let (step_x, step_z) = (step(du), step(dv));
        // Where (0 to 1 along the segment) the projection meets the next grid line of each
        // axis, and how far apart two of them are. Infinite when it never leaves its cell
        // along that axis.
        let mut t_max_x = match step_x {
            1 => (cx as f64 + 1.0 - u0) / du,
            -1 => (cx as f64 - u0) / du,
            _ => f64::INFINITY,
        };
        let mut t_max_z = match step_z {
            1 => (cz as f64 + 1.0 - v0) / dv,
            -1 => (cz as f64 - v0) / dv,
            _ => f64::INFINITY,
        };
        let (t_delta_x, t_delta_z) = (
            if step_x == 0 {
                f64::INFINITY
            } else {
                1.0 / du.abs()
            },
            if step_z == 0 {
                f64::INFINITY
            } else {
                1.0 / dv.abs()
            },
        );
        // A step crosses a grid line: at most as many as the segment is long in cells, and
        // two more when an end lies exactly on a line.
        let most_steps = along as usize + 2;
        let mut steps = 0usize;
        visit([cx, cz]);
        while t_max_x.min(t_max_z) <= 1.0 {
            if t_max_x < t_max_z {
                cx = cx.saturating_add(step_x);
                t_max_x += t_delta_x;
            } else {
                cz = cz.saturating_add(step_z);
                t_max_z += t_delta_z;
            }
            visit([cx, cz]);
            steps += 1;
            if steps > most_steps {
                // More lines than the segment can cross (rounding where an end lies on a
                // line): over to every character.
                return false;
            }
        }
        true
    }
}

/// The least and the most the segment from `from` along the unit `dir`, `len` metres long,
/// reaches along each axis.
fn spans_of(from: [f64; 3], dir: [f64; 3], len: f64) -> [(f64, f64); 3] {
    let ([x, y, z], [dx, dy, dz]) = (from, dir);
    [(x, dx), (y, dy), (z, dz)].map(|(a, d)| {
        let b = a + d * len;
        if b.is_nan() {
            // No end to compare with (`min` and `max` would leave it out): anywhere.
            (f64::NEG_INFINITY, f64::INFINITY)
        } else {
            (a.min(b), a.max(b))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::{Portable, Rng, deg_to_rad};
    use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource};

    /// A flat world with a character at each of `places`, of the size `character` gives it
    /// (by its place), facing random ways. The world and their ids, in id order.
    fn world_of(
        places: &[[f64; 3]],
        character: impl Fn(usize) -> Character,
    ) -> (World, Vec<EntityId>) {
        let mut world = World::new("cells", 5);
        world.terrain = Some(Terrain {
            size_m: 16_384.0,
            cell_m: 8.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        let mut rng = Rng::new(11);
        let ids = places
            .iter()
            .enumerate()
            .map(|(i, &position)| {
                world
                    .add_entity(EntityDraft {
                        name: "body".into(),
                        position,
                        rotation_y_deg: rng.range(0.0, 360.0),
                        components: vec![Component::Character(character(i))],
                        ..EntityDraft::default()
                    })
                    .unwrap()
            })
            .collect();
        (world, ids)
    }

    fn standing(_: EntityId) -> Body {
        Body::default()
    }

    /// The cells built for `world`, every character with the body `body` gives it.
    fn cells_of(world: &World, body: impl Fn(EntityId) -> Body) -> CharacterCells {
        let characters: Vec<EntityId> = world
            .entities()
            .filter(|e| e.character().is_some())
            .map(|e| e.id)
            .collect();
        let bodies: BTreeMap<EntityId, Body> =
            characters.iter().map(|&id| (id, body(id))).collect();
        let mut cells = CharacterCells::default();
        cells.rebuild(world, &characters, &bodies);
        cells
    }

    /// The ids of `characters`, for the assertions and their messages.
    fn ids(characters: &[EntityId]) -> Vec<u64> {
        characters.iter().map(|id| id.0).collect()
    }

    /// Every capsule a substep of the tick may test in `world` with these `bodies`: each
    /// character's as its posture puts it, and as it lies where a broken leg puts it when
    /// that is another capsule (so marked); in id order, as [`CharacterCells::rebuild`] lists
    /// them.
    fn shapes_of(world: &World, bodies: &BTreeMap<EntityId, Body>) -> Vec<(Capsule, bool)> {
        world
            .entities()
            .filter_map(|entity| {
                let character = entity.character()?;
                let posture = bodies
                    .get(&entity.id)
                    .map_or_else(Posture::default, |body| body.posture);
                let place = place_of(world, bodies, entity.id);
                let standing = Capsule::of(entity.id, entity, posture, character, place);
                let dropped = posture.dropped();
                let lying = (dropped != posture).then(|| {
                    (
                        Capsule::of(entity.id, entity, dropped, character, place),
                        true,
                    )
                });
                Some(std::iter::once((standing, false)).chain(lying))
            })
            .flatten()
            .collect()
    }

    /// The unit direction of a yaw (counter-clockwise from north) and a pitch (up).
    fn direction(yaw_deg: f64, pitch_deg: f64) -> [f64; 3] {
        let (s, c) = deg_to_rad(yaw_deg).psin_cos();
        let (sp, cp) = deg_to_rad(pitch_deg).psin_cos();
        [-s * cp, sp, -c * cp]
    }

    /// The cell of a point on the ground plane.
    fn cell_of(p: [f64; 3]) -> [i64; 2] {
        [
            i64::try_from((p[0] / CELL_M).floor() as i128).unwrap_or(i64::MAX),
            i64::try_from((p[2] / CELL_M).floor() as i128).unwrap_or(i64::MAX),
        ]
    }

    #[test]
    fn a_segment_is_offered_every_character_it_hits() {
        // A crowd of two hundred in a 120 m square, half of it lying, crouched or leaning
        // where it stands; one on a cell line, one at the origin, one far away.
        let mut rng = Rng::new(3);
        let mut places = Vec::new();
        for _ in 0..200 {
            places.push([rng.range(-60.0, 60.0), 0.0, rng.range(-60.0, 60.0)]);
        }
        places.extend([[8.0, 0.0, 8.0], [0.0, 0.0, 0.0], [5000.0, 0.0, -5000.0]]);
        let (world, characters) = world_of(&places, |_| Character::default());
        let bodies: BTreeMap<EntityId, Body> = characters
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let posture = if i % 2 == 0 {
                    Posture::default()
                } else {
                    Posture {
                        upright: rng.range(0.1, 1.0),
                        lean: rng.range(-1.0, 1.0),
                        ..Posture::default()
                    }
                };
                (
                    id,
                    Body {
                        posture,
                        ..Body::default()
                    },
                )
            })
            .collect();
        let mut cells = CharacterCells::default();
        cells.rebuild(&world, &characters, &bodies);
        assert_eq!(cells.characters, 203);
        // What the tick may test: each body's capsule as it stands, and as it lies where a
        // round that breaks its leg drops it. The walk over every capsule is the reference.
        let shapes = shapes_of(&world, &bodies);
        let fallen = bodies
            .values()
            .filter(|body| body.posture.dropped() != body.posture)
            .count();
        assert_eq!(
            shapes.len(),
            203 + fallen,
            "one lying capsule per body that can drop"
        );
        assert!(fallen > 50, "{fallen}");
        let mut offered = Vec::new();
        let (mut hits, mut fallen_hits) = (0usize, 0usize);
        for i in 0..6000 {
            // Two segments in three start anywhere nearby; the third starts a few metres
            // from a character and goes at it, half of those at the height of a standing
            // body and half at the height of a lying one.
            let (from, dir, len) = if i % 3 == 0 {
                let target = places[rng.below(200) as usize];
                let from = [
                    target[0] + rng.range(-8.0, 8.0),
                    rng.range(0.0, 2.0),
                    target[2] + rng.range(-8.0, 8.0),
                ];
                let height = if i % 6 == 0 {
                    rng.range(0.0, 0.35)
                } else {
                    rng.range(0.2, 1.6)
                };
                let to = [target[0], height, target[2]];
                let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                let dir = crate::ray::normalize(delta).unwrap_or([1.0, 0.0, 0.0]);
                (from, dir, rng.range(0.0, 12.0))
            } else {
                (
                    [
                        rng.range(-70.0, 70.0),
                        rng.range(0.0, 2.0),
                        rng.range(-70.0, 70.0),
                    ],
                    direction(rng.range(0.0, 360.0), rng.range(-5.0, 5.0)),
                    rng.range(0.0, 7.0),
                )
            };
            cells.near(from, dir, len, &mut offered);
            // In id order, each once.
            let offered_ids = ids(&offered);
            let mut sorted = offered_ids.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(offered_ids, sorted, "{from:?} {dir:?} {len}");
            // Every capsule the segment meets has its character offered.
            for (capsule, lying) in &shapes {
                let hit = crate::ray::ray_capsule(from, dir, capsule.a, capsule.b, capsule.radius)
                    .is_some_and(|hit| hit.distance_m <= len);
                if hit {
                    hits += 1;
                    fallen_hits += usize::from(*lying);
                    assert!(
                        offered_ids.contains(&capsule.id.0),
                        "character {} hit from {from:?} along {dir:?} for {len} m was not \
                         offered {:?}",
                        capsule.id.0,
                        offered_ids
                    );
                }
            }
        }
        assert!(hits > 500, "the segments met capsules: {hits}");
        assert!(fallen_hits > 100, "of bodies lying: {fallen_hits}");
    }

    /// The boxes leave out nobody a segment hits: over segments that graze a capsule by a
    /// hair on either side, end at its surface, lie on cell lines, have no length, or hold
    /// numbers that are none, every hit of the walk over every capsule is on a character that
    /// is offered, and the nearest of the offered is the nearest of all.
    #[test]
    fn the_boxes_never_cost_a_hit() {
        let mut rng = Rng::new(29);
        let mut places: Vec<[f64; 3]> = (0..60)
            .map(|_| [rng.range(-12.0, 12.0), 0.0, rng.range(-12.0, 12.0)])
            .collect();
        places.extend([[8.0, 0.0, 8.0], [0.0, 0.0, 0.0], [-8.0, 0.0, 4.0]]);
        let (world, characters) = world_of(&places, |_| Character::default());
        let bodies: BTreeMap<EntityId, Body> = characters
            .iter()
            .map(|&id| {
                let posture = Posture {
                    upright: rng.range(0.1, 1.0),
                    lean: rng.range(-1.0, 1.0),
                    ..Posture::default()
                };
                (
                    id,
                    Body {
                        posture,
                        ..Body::default()
                    },
                )
            })
            .collect();
        let mut cells = CharacterCells::default();
        cells.rebuild(&world, &characters, &bodies);
        let shapes = shapes_of(&world, &bodies);
        let odd = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN_POSITIVE,
            0.0,
            -0.0,
            8.0,
            -8.0,
        ];
        let mut offered = Vec::new();
        let (mut hits, mut grazes, mut left_out) = (0usize, 0usize, 0usize);
        for i in 0..60_000 {
            let (capsule, _) = &shapes[rng.below(shapes.len() as u64) as usize];
            let t = rng.range(0.0, 1.0);
            let axis = |k: usize| capsule.a[k] + (capsule.b[k] - capsule.a[k]) * t;
            let dir = direction(rng.range(0.0, 360.0), rng.range(-90.0, 90.0));
            let mut len = rng.range(0.0, 3.0);
            // Beside the axis by the radius, a hair more or less, along the segment's normal.
            let beside = crate::ray::normalize([dir[2], 0.0, -dir[0]]).unwrap_or([1.0, 0.0, 0.0]);
            let off = capsule.radius + [0.0, 1e-12, -1e-12, 1e-6, -1e-6, -0.05][i % 6];
            let back = rng.range(0.0, 3.0);
            let mut from: [f64; 3] =
                std::array::from_fn(|k| axis(k) + beside[k] * off - dir[k] * back);
            let mut dir = dir;
            match i % 8 {
                // Straight at the axis, ending at the surface or a hair from it.
                0 | 1 => {
                    from = std::array::from_fn(|k| axis(k) - dir[k] * 2.0);
                    let hit =
                        crate::ray::ray_capsule(from, dir, capsule.a, capsule.b, capsule.radius);
                    len = hit.map_or(2.0, |hit| hit.distance_m) + [0.0, 1e-9][i % 2];
                }
                2 => len = 0.0,
                // Numbers that are none, in one place.
                3 => {
                    let bad = odd[rng.below(odd.len() as u64) as usize];
                    let k = rng.below(3) as usize;
                    match rng.below(3) {
                        0 => from[k] = bad,
                        1 => dir[k] = odd[rng.below(3) as usize],
                        _ => len = bad,
                    }
                }
                _ => {}
            }
            cells.near(from, dir, len, &mut offered);
            // As the substep asks: the nearest, and on a tie the lowest id.
            let mut all: Option<(f64, EntityId)> = None;
            let mut some: Option<(f64, EntityId)> = None;
            for (capsule, _) in &shapes {
                let Some(hit) =
                    crate::ray::ray_capsule(from, dir, capsule.a, capsule.b, capsule.radius)
                        .filter(|hit| hit.distance_m <= len)
                else {
                    continue;
                };
                hits += 1;
                grazes += usize::from(i % 8 > 3);
                let is_offered = offered.contains(&capsule.id);
                assert!(
                    is_offered,
                    "character {} hit from {from:?} along {dir:?} for {len} m was not offered",
                    capsule.id.0
                );
                let nearer =
                    |best: &Option<(f64, EntityId)>| best.is_none_or(|(at, _)| hit.distance_m < at);
                if nearer(&all) {
                    all = Some((hit.distance_m, capsule.id));
                }
                if is_offered && nearer(&some) {
                    some = Some((hit.distance_m, capsule.id));
                }
            }
            assert_eq!(all, some, "{from:?} {dir:?} {len}");
            left_out += characters.len() - offered.len();
        }
        assert!(
            hits > 10_000 && grazes > 1_000,
            "{hits} hits, {grazes} grazing"
        );
        assert!(left_out > 1_000_000, "the boxes left out {left_out}");
    }

    #[test]
    fn a_body_a_round_drops_is_found_where_it_lies() {
        // Facing south (+Z), a metre short of the line z = 8: standing, it is in the cell
        // row below the line only; dropped where it stands, it reaches 1.2 m ahead of its
        // feet, over the line.
        let (mut world, characters) = world_of(&[[4.0, 0.0, 7.0]], |_| Character::default());
        for &id in &characters {
            world.entity_mut(id).unwrap().rotation_y_deg = 180.0;
        }
        let cells = cells_of(&world, standing);
        let mut offered = Vec::new();
        // Standing, at the height of its chest, from behind: the row below the line.
        cells.near([4.0, 1.0, 5.0], [0.0, 0.0, 1.0], 2.0, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
        // Over the line, at the height of a lying body: found there, where it does not reach
        // standing.
        cells.near([4.0, 0.15, 8.2], [0.0, 0.0, 1.0], 0.2, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
        // The same place at the height of a standing body's chest: nobody. The cell's lying
        // capsule does not reach that high, and its standing one is not in that cell.
        cells.near([4.0, 1.0, 8.2], [0.0, 0.0, 1.0], 0.2, &mut offered);
        assert!(offered.is_empty(), "{offered:?}");
        // The list made again with the body on the ground: one capsule, still over the line.
        let bodies: BTreeMap<EntityId, Body> = characters
            .iter()
            .map(|&id| {
                (
                    id,
                    Body {
                        posture: Posture::default().dropped(),
                        ..Body::default()
                    },
                )
            })
            .collect();
        let cells = cells_of(&world, |id| bodies[&id]);
        assert_eq!(cells.shapes.len(), 1, "it lies already");
        let mut offered = Vec::new();
        cells.near([4.0, 0.15, 8.2], [0.0, 0.0, 1.0], 0.2, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
    }

    #[test]
    fn a_character_where_no_cell_is_found_everywhere() {
        let places = [[1.0, 0.0, 1.0], [5.0, 0.0, 5.0], [9.0, 0.0, 9.0]];
        let (mut world, characters) = world_of(&places, |_| Character::default());
        // A place that is not a number, and one beyond any cell.
        world.entity_mut(characters[0]).unwrap().position = [f64::NAN, 0.0, 1.0];
        world.entity_mut(characters[1]).unwrap().position = [1.0e300, 0.0, 5.0];
        let cells = cells_of(&world, standing);
        assert_eq!(cells.everywhere, vec![0, 1, 2, 3], "both capsules of each");
        let mut offered = Vec::new();
        // Every segment is offered them, wherever it is; the third only where it stands.
        cells.near([9.0, 1.0, 9.0], [1.0, 0.0, 0.0], 1.0, &mut offered);
        assert_eq!(ids(&offered), vec![1, 2, 3], "{offered:?}");
        cells.near([-1000.0, 1.0, -1000.0], [1.0, 0.0, 0.0], 1.0, &mut offered);
        assert_eq!(ids(&offered), vec![1, 2], "{offered:?}");
        // The capsule test on a place that is not a number meets nothing and does not panic.
        assert!(
            crate::ray::ray_capsule(
                [9.0, 1.0, 9.0],
                [1.0, 0.0, 0.0],
                [f64::NAN; 3],
                [f64::NAN; 3],
                0.3
            )
            .is_none()
        );
    }

    #[test]
    fn the_walk_crosses_the_cells_of_the_segment_and_no_others() {
        let cells = CharacterCells::default();
        let mut rng = Rng::new(17);
        for _ in 0..4000 {
            let from = [rng.range(-100.0, 100.0), 1.0, rng.range(-100.0, 100.0)];
            let dir = direction(rng.range(0.0, 360.0), 0.0);
            let len = rng.range(0.0, 100.0);
            let end = [from[0] + dir[0] * len, 1.0, from[2] + dir[2] * len];
            let mut visited = Vec::new();
            assert!(cells.walk(from, dir, len, &mut |cell| visited.push(cell)));
            // It starts in the cell of the start.
            assert_eq!(visited.first(), Some(&cell_of(from)), "{visited:?}");
            // No cell twice.
            let mut sorted = visited.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), visited.len(), "a cell twice: {visited:?}");
            // The walk is never more than rounding away from the segment: every point of it
            // lies in a visited cell, or within a hair of one (a point on a grid line
            // belongs to both of its cells, and a corner the segment clips may be skipped).
            for i in 0..=200 {
                let t = i as f64 / 200.0;
                let p = [from[0] + dir[0] * len * t, 1.0, from[2] + dir[2] * len * t];
                let near = visited.iter().any(|cell| {
                    let (x0, x1) = (cell[0] as f64 * CELL_M, (cell[0] as f64 + 1.0) * CELL_M);
                    let (z0, z1) = (cell[1] as f64 * CELL_M, (cell[1] as f64 + 1.0) * CELL_M);
                    let dx = (x0 - p[0]).max(p[0] - x1).max(0.0);
                    let dz = (z0 - p[2]).max(p[2] - z1).max(0.0);
                    dx <= 1e-6 && dz <= 1e-6
                });
                assert!(
                    near,
                    "the walk of {from:?} {dir:?} {len} is away from the segment at {p:?}: {visited:?}"
                );
            }
            // And no cell out of the bounding box of its ends: a substep's segment, at most
            // four.
            let lo = cell_of([from[0].min(end[0]), 1.0, from[2].min(end[2])]);
            let hi = cell_of([from[0].max(end[0]), 1.0, from[2].max(end[2])]);
            for cell in &visited {
                assert!(
                    cell[0] >= lo[0] && cell[0] <= hi[0] && cell[1] >= lo[1] && cell[1] <= hi[1],
                    "{cell:?} out of {lo:?} to {hi:?}"
                );
            }
            if len <= 6.25 {
                assert!(visited.len() <= 4, "{visited:?}");
            }
        }
    }

    #[test]
    fn the_walk_starts_and_ends_on_a_grid_line() {
        let cells = CharacterCells::default();
        let mut visited = Vec::new();
        // From a grid line towards -x: the cell it is on the edge of, and the one before.
        cells.walk([8.0, 1.0, 4.0], [-1.0, 0.0, 0.0], 2.0, &mut |c| {
            visited.push(c)
        });
        assert_eq!(visited, vec![[1, 0], [0, 0]], "{visited:?}");
        // Towards +x: the line behind it is a whole cell away, further than the segment.
        visited.clear();
        cells.walk([8.0, 1.0, 4.0], [1.0, 0.0, 0.0], 2.0, &mut |c| {
            visited.push(c)
        });
        assert_eq!(visited, vec![[1, 0]], "{visited:?}");
        // Ending exactly on the next line: the cell beyond is visited too.
        visited.clear();
        cells.walk([6.0, 1.0, 4.0], [1.0, 0.0, 0.0], 2.0, &mut |c| {
            visited.push(c)
        });
        assert_eq!(visited, vec![[0, 0], [1, 0]], "{visited:?}");
        // Straight down on a character: one cell, however long.
        visited.clear();
        cells.walk([1.0, 50.0, 1.0], [0.0, -1.0, 0.0], 60.0, &mut |c| {
            visited.push(c)
        });
        assert_eq!(visited, vec![[0, 0]], "{visited:?}");
    }

    #[test]
    fn a_shot_over_the_heads_tests_nobody() {
        let places = [[1.0, 0.0, 1.0], [9.0, 0.0, 2.0], [20.0, 0.0, 30.0]];
        let (mut world, characters) = world_of(&places, |_| Character::default());
        // All facing east (+X): where a round drops them they lie away from the segment
        // below, which climbs at x = 1, in the first one's cell only.
        for &id in &characters {
            world.entity_mut(id).unwrap().rotation_y_deg = 270.0;
        }
        let cells = cells_of(&world, standing);
        let mut offered = Vec::new();
        // Along the line through the first two, at `y`.
        let along = crate::ray::normalize([8.0, 0.0, 1.0]).unwrap();
        let from = |y: f64| [-7.0, y, 0.0];
        // Over the heads: nobody, though the segment crosses the cells of the first two.
        cells.near(from(5.0), along, 40.0, &mut offered);
        assert!(offered.is_empty(), "{:?}", ids(&offered));
        // Under the ground, where no capsule reaches: nobody.
        cells.near(from(-5.0), along, 40.0, &mut offered);
        assert!(offered.is_empty(), "{:?}", ids(&offered));
        // Through them at chest height: the two in its cells (the third is three cells
        // away sideways).
        cells.near(from(1.0), along, 40.0, &mut offered);
        assert_eq!(ids(&offered), vec![1, 2], "{offered:?}");
        // Climbing from under the ground to over the heads of the first: it reaches them.
        cells.near([1.0, -1.0, 1.0], [0.0, 1.0, 0.0], 4.0, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
    }

    /// A round that flies through a squad tests those it flies close by and not every body of
    /// the cell.
    #[test]
    fn a_short_segment_in_a_squad_is_offered_those_beside_it() {
        let places: Vec<[f64; 3]> = (0..9)
            .map(|i| {
                let (column, row) = (f64::from(i % 3), f64::from(i / 3));
                [column * 2.0 + 1.5, 0.0, row * 2.0 + 1.5]
            })
            .collect();
        let (world, _) = world_of(&places, |_| Character::default());
        let cells = cells_of(&world, standing);
        let mut offered = Vec::new();
        // At chest height (a body dropped where it stands lies lower), 0.6 m between four
        // bodies: nobody.
        cells.near([2.2, 1.2, 2.5], [1.0, 0.0, 0.0], 0.6, &mut offered);
        assert!(offered.is_empty(), "{:?}", ids(&offered));
        // Past the middle one: that one alone.
        cells.near([3.2, 1.2, 3.4], [1.0, 0.0, 0.0], 0.6, &mut offered);
        assert_eq!(ids(&offered), vec![5]);
    }

    #[test]
    fn a_character_too_large_for_the_grid_is_found_everywhere() {
        // A giant 400 m tall, a normal character beside it, and one far away.
        let places = [
            [4000.0, 0.0, 4000.0],
            [4300.0, 0.0, 4300.0],
            [0.0, 0.0, 0.0],
        ];
        let (world, _) = world_of(&places, |i| {
            if i == 0 {
                Character {
                    height_m: 400.0,
                    radius_m: 200.0,
                    ..Character::default()
                }
            } else {
                Character::default()
            }
        });
        let cells = cells_of(&world, standing);
        assert_eq!(
            cells.everywhere,
            vec![0, 1],
            "the giant, standing and lying"
        );
        let mut offered = Vec::new();
        // A segment at the far character, 5.6 km from the giant: the giant is offered too.
        cells.near([-1.0, 1.0, 0.0], [1.0, 0.0, 0.0], 2.0, &mut offered);
        assert_eq!(ids(&offered), vec![1, 3], "{offered:?}");
        // Into the giant's side, from 300 m out: it is offered, and hit as the walk over
        // the list hits it, 100 m along.
        cells.near([3700.0, 200.0, 4000.0], [1.0, 0.0, 0.0], 50.0, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
        let giant = cells.shapes.first().unwrap();
        let hit = crate::ray::ray_capsule(
            [3700.0, 200.0, 4000.0],
            [1.0, 0.0, 0.0],
            giant.a,
            giant.b,
            giant.radius,
        );
        assert!(
            hit.is_some_and(|h| (h.distance_m - 100.0).abs() < 0.01),
            "{hit:?}"
        );
    }

    #[test]
    fn hostile_segments_test_every_character() {
        let places = [[1.0, 0.0, 1.0], [9.0, 0.0, 9.0]];
        let (world, _) = world_of(&places, |_| Character::default());
        let cells = cells_of(&world, standing);
        let mut offered = Vec::new();
        let all = vec![1, 2];
        // Not a number, beyond any cell, a segment that is not finite: every character, as
        // the walk looked at every one (the capsule test sorts out the rest).
        cells.near([f64::NAN, 1.0, 0.0], [1.0, 0.0, 0.0], 2.0, &mut offered);
        assert_eq!(ids(&offered), all);
        cells.near([f64::MAX, 1.0, 0.0], [1.0, 0.0, 0.0], 2.0, &mut offered);
        assert_eq!(ids(&offered), all);
        cells.near(
            [0.0, 1.0, 0.0],
            [f64::INFINITY, 0.0, 0.0],
            2.0,
            &mut offered,
        );
        assert_eq!(ids(&offered), all);
        cells.near(
            [f64::NEG_INFINITY, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            2.0,
            &mut offered,
        );
        assert_eq!(ids(&offered), all);
        // A walk of more cells than four per character (and more than 64): every character.
        cells.near([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], 10_000.0, &mut offered);
        assert_eq!(ids(&offered), all);
        // A segment of no length, or a direction of nothing, in a cell: that cell's.
        cells.near([1.0, 1.0, 1.0], [1.0, 0.0, 0.0], 0.0, &mut offered);
        assert_eq!(ids(&offered), vec![1]);
        cells.near([9.2, 1.0, 9.2], [0.0; 3], 2.0, &mut offered);
        assert_eq!(ids(&offered), vec![2]);
    }

    #[test]
    fn a_character_on_a_cell_line_is_in_both_cells() {
        // Standing exactly on the line x = 8: its capsule reaches into both cells.
        let places = [[8.0, 0.0, 4.0]];
        let (world, _) = world_of(&places, |_| Character::default());
        let cells = cells_of(&world, standing);
        let mut offered = Vec::new();
        // A segment in the cell to the left, into the capsule's west side at x = 7.7.
        cells.near([7.5, 1.0, 4.0], [1.0, 0.0, 0.0], 0.25, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
        // And one to the right, in the next cell.
        cells.near([8.4, 1.0, 4.0], [-1.0, 0.0, 0.0], 0.15, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
        // Ending exactly on the line, coming from the left.
        cells.near([7.75, 1.0, 4.0], [1.0, 0.0, 0.0], 0.25, &mut offered);
        assert_eq!(ids(&offered), vec![1], "{offered:?}");
    }

    #[test]
    fn a_list_made_again_holds_the_new_tick_only() {
        let (mut world, characters) = world_of(&[[4.0, 0.0, 4.0], [12.0, 0.0, 12.0]], |_| {
            Character::default()
        });
        // Facing north (-Z), so that lying down takes them to the cell's far side and not
        // over a line.
        for &id in &characters {
            world.entity_mut(id).unwrap().rotation_y_deg = 0.0;
        }
        let mut cells = cells_of(&world, standing);
        assert_eq!(cells.runs.len(), 2, "a cell each");
        // Both lying down where they stand, prone: still a cell each, with the heights of
        // a body on the ground.
        let bodies: BTreeMap<EntityId, Body> = characters
            .iter()
            .map(|&id| {
                (
                    id,
                    Body {
                        posture: Posture {
                            upright: 0.1,
                            lean: 0.0,
                            ..Posture::default()
                        },
                        ..Body::default()
                    },
                )
            })
            .collect();
        cells.rebuild(&world, &characters, &bodies);
        assert_eq!(cells.runs.len(), 2, "still a cell each");
        assert_eq!(cells.entries.len(), 2, "each within one cell");
        let run = cells.runs.first().unwrap();
        assert!(
            run.y_lo < 0.0 && run.y_hi > 0.0 && run.y_hi < 0.2,
            "the heights of a body on the ground: {:?}",
            cells.runs
        );
        let mut offered = Vec::new();
        // Over the head of a prone body (a tenth of its height): nobody.
        cells.near([-10.0, 1.0, 4.0], [1.0, 0.0, 0.0], 40.0, &mut offered);
        assert!(offered.is_empty(), "{:?}", ids(&offered));
        drop(offered);
        // A list with nothing in it offers nothing.
        cells.rebuild(&world, &[], &BTreeMap::new());
        assert!(cells.shapes.is_empty() && cells.runs.is_empty());
        let mut offered = Vec::new();
        cells.near([1.0, 1.0, 1.0], [1.0, 0.0, 0.0], 1.0, &mut offered);
        assert!(offered.is_empty());
    }
}
