//! Whether a prefab may stand at a place, and if not, why ([`Sim::placement`],
//! [`Document::placement`]; the `query.placement` command). One answer for a game master's ghost, for a
//! command that places and for a character that decides, on a running world as on a document.
//!
//! **What is asked.** The prefab is placed in an empty world as `prefab.spawn` would place it,
//! children, turn, scale and overrides included, and every collider of it is held against the
//! world's. In this order, the first that fails is the answer:
//!
//! 1. *Outside*: there is no ground under a part of its footprint.
//! 2. *Water*: the ground under it lies deeper than [`MAX_WATER_M`] under water, that of a
//!    `water` component or that standing on the ground.
//! 3. *Off the ground*: its base hangs or lies more than [`MAX_GAP_M`] from the ground.
//! 4. *Steep*: the ground under its footprint slopes more than [`MAX_SLOPE_DEG`], from one
//!    sample to the next or from its base to a sample.
//! 5. *Occupied*: a collider of it goes further than [`TOUCH_M`] into one of the world's.
//!
//! **What is solid** is what a walking character meets ([`crate::collisions_pass_over`]):
//! colliders where they are, with their height, never the box of what is drawn. A decal, a sheet
//! of water, a zone, a shape that is not solid and a plant are in nobody's way; nor is what
//! somebody carries (an item in a slot, a body in a pair of hands, whatever hangs below a
//! character) or a loose item light enough to be stepped over. A character is, up or down.
//!
//! **What has no collider at all** (a zone, a light, a decal, a plant) stands on nothing and in
//! nothing's way: it may be placed anywhere ([`Placement::parts`] is 0).
//!
//! **The ground** is the terrain, and any fixed collider whose top lies over the terrain and no
//! more than [`KERB_M`] above the base: a floor, a deck of a bridge, a pavement. It is sampled
//! under every part that stands on it (those whose lowest point is within [`STANDS_WITHIN_M`]
//! of the lowest of all), in the part's own rectangle, every [`SAMPLE_M`] or closer, at most
//! [`MAX_SAMPLES`] in all: a larger footprint is sampled more coarsely.
//!
//! **The work** is that of the few things near it, which the spatial index names, and is counted
//! ([`Work`]): the ghost asks with every move of the cursor. Of every character its place is
//! compared, since no index of the engine holds them; its capsule is made only near by.

use crate::physics::CharacterCapsule;
use crate::physics::blocks::{Block, Tally};
use crate::stance::Posture;
use crate::{Sim, SimError, SpatialIndex, loose_item_passed_over};
use gamecraft_math::{Orientation, Portable, rad_to_deg};
use gamecraft_world::{Entity, EntityId, HeightField, Measure, Spawn, WaterArea, World, depth_at};

/// How far two colliders may go into each other and still only touch, metres on each side:
/// walls stand end to end, and a thing stands on its floor, though both were placed by hand and
/// rounded to a centimetre.
pub const TOUCH_M: f64 = 0.02;
/// The steepest ground a prefab stands on, degrees: about where loose ground slides, and what the
/// game master's ghost was held to before (a rise of 0.7 m per metre).
pub const MAX_SLOPE_DEG: f64 = 35.0;
/// The deepest water a prefab stands in, metres: as deep as a character wades without being
/// slowed ([`crate::WADE_FREE_DEPTH_M`]). It holds for every prefab: nothing of the engine
/// floats, so no component says of a boat how deep it lies.
pub const MAX_WATER_M: f64 = crate::WADE_FREE_DEPTH_M;
/// How far the base of a prefab may hang over the ground, or lie under it, metres: a step a
/// character takes, so what was measured on uneven ground still stands on it.
pub const MAX_GAP_M: f64 = 0.3;
/// How far over the base the top of a fixed collider may lie and still be the ground the prefab
/// stands on and not in its way, metres: a kerb is 12 to 15 cm high. The base comes on top of it.
pub const KERB_M: f64 = 0.15;
/// How far apart the ground is sampled under a part, metres, at the most while the samples
/// last ([`MAX_SAMPLES`]).
pub const SAMPLE_M: f64 = 1.0;
/// Most samples of the ground one question takes, over all parts.
pub const MAX_SAMPLES: usize = 1024;
/// How far the lowest point of a part may lie over the lowest of all for the part to stand on
/// the ground, metres; a part higher up hangs over it.
pub const STANDS_WITHIN_M: f64 = 0.5;
/// The least distance a rise is measured over, metres: a post is not refused for a pebble.
const MIN_RUN_M: f64 = 0.5;
/// Most steps from a part to the next sample of its ground, along each side of it.
const MAX_STEPS: usize = 16;
/// Most parents walked from an entity up.
const MAX_PARENTS: usize = 64;

/// Why a prefab may not stand at a place, with what it met there.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// There is no ground under a part of it.
    Outside {
        /// The point of the ground plane without ground, `[x, z]`.
        at: [f64; 2],
    },
    /// It would stand in water that is too deep.
    Water {
        /// How deep the water is at its deepest under the prefab, metres.
        depth_m: f64,
        /// Where that is, `[x, z]`.
        at: [f64; 2],
    },
    /// Its base is not on the ground.
    OffGround {
        /// How far the base hangs over the ground, metres; below 0 it lies under it.
        gap_m: f64,
        /// Where that was measured, `[x, z]`: where the prefab stands.
        at: [f64; 2],
    },
    /// The ground under it is too steep.
    Steep {
        /// The steepest slope found under it, degrees.
        slope_deg: f64,
        /// How far the ground rises or falls from its base within its footprint, metres.
        rise_m: f64,
        /// Where the steepest was found, `[x, z]`.
        at: [f64; 2],
    },
    /// Something stands there already.
    Occupied {
        /// The entity whose collider it met.
        part: EntityId,
        /// The entity at the top of that one's hierarchy: itself, or what it belongs to.
        by: EntityId,
    },
}

impl Refusal {
    /// The word for the reason: `outside`, `water`, `off_ground`, `steep` or `occupied`.
    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::Outside { .. } => "outside",
            Refusal::Water { .. } => "water",
            Refusal::OffGround { .. } => "off_ground",
            Refusal::Steep { .. } => "steep",
            Refusal::Occupied { .. } => "occupied",
        }
    }
}

/// The work one question took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Samples of the ground.
    pub samples: usize,
    /// Entries of the spatial index looked at, and the characters of the world, each by its
    /// place alone.
    pub looked: usize,
    /// Entities near enough that their colliders were made.
    pub entities: usize,
    /// Pairs of colliders tested.
    pub pairs: usize,
    /// Triangles of collision meshes looked at.
    pub triangles: usize,
}

/// The answer: whether a prefab may stand at a place.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Why it may not; `None` when it may.
    pub refusal: Option<Refusal>,
    /// Where its base comes, `[x, y, z]`: where it was asked for, or on the top of the kerb there
    /// that a part of it stands on ([`KERB_M`]).
    pub position: [f64; 3],
    /// How many of the entities it places have a collider; 0: nothing of it is solid.
    pub parts: usize,
    /// The steepest slope found under its footprint, degrees; 0 where nothing was measured.
    pub slope_deg: f64,
    /// The deepest water found under its footprint, metres; 0 on dry ground.
    pub water_depth_m: f64,
    /// What the question took.
    pub work: Work,
}

/// The world a prefab is held against.
struct Around<'a> {
    world: &'a World,
    index: &'a SpatialIndex,
    heights: Option<&'a HeightField>,
    waters: &'a [WaterArea],
    /// The characters: the index does not hold one without a shape of its own.
    characters: &'a [EntityId],
    /// How deep water stands on the ground at a point.
    pools: &'a dyn Fn(f64, f64) -> f64,
    /// The capsule of a character as it is now.
    capsule: &'a dyn Fn(&Entity) -> Option<CharacterCapsule>,
    /// Whether somebody holds this body in his hands.
    in_hands: &'a dyn Fn(EntityId) -> bool,
}

/// Something solid near the place.
struct Obstacle {
    id: EntityId,
    block: Block,
    /// It does not move: a thing may stand on it.
    fixed: bool,
}

/// The ground at a point.
#[derive(Clone, Copy)]
struct Ground {
    height: f64,
    /// It is the top of a collider and not the terrain.
    built: bool,
}

/// The rectangle a part takes on the ground, in a frame turned as the part is.
struct Rectangle {
    yaw: Orientation,
    lo: [f64; 2],
    hi: [f64; 2],
}

impl Rectangle {
    /// How many steps the ground is sampled in along one side of it, at most `most`.
    fn steps(from: f64, to: f64, most: usize) -> usize {
        let wanted = ((to - from) / SAMPLE_M).ceil();
        if wanted.is_finite() && wanted >= 1.0 {
            (wanted as usize).min(most)
        } else {
            1
        }
    }

    /// The point `across` and `along` of the way (0 to 1) over the rectangle, in the world.
    fn point(&self, across: f64, along: f64) -> [f64; 2] {
        let [x, _, z] = self.yaw.turn([
            self.lo[0] + (self.hi[0] - self.lo[0]) * across,
            0.0,
            self.lo[1] + (self.hi[1] - self.lo[1]) * along,
        ]);
        [x, z]
    }
}

/// What the ground under a prefab was found to be.
#[derive(Default)]
struct Survey {
    outside: Option<[f64; 2]>,
    /// The deepest water: how deep, and where.
    water: Option<(f64, [f64; 2])>,
    /// The steepest ground: metres of rise per metre, and where.
    steep: Option<(f64, [f64; 2])>,
    rise_m: f64,
    /// How far the highest floor under it lies over its base.
    lift_m: f64,
    samples: usize,
}

impl Survey {
    fn slope(&mut self, slope: f64, at: [f64; 2]) {
        if slope.is_finite() && self.steep.is_none_or(|(most, _)| slope > most) {
            self.steep = Some((slope, at));
        }
    }
}

/// Whether `entity` is carried: in a slot, or below a character.
fn is_carried(world: &World, entity: &Entity) -> bool {
    if world.is_stowed(entity.id) {
        return true;
    }
    let mut parent = entity.parent;
    for _ in 0..MAX_PARENTS {
        let Some(above) = parent.and_then(|id| world.entity(id)) else {
            return false;
        };
        if above.character().is_some() || world.is_stowed(above.id) {
            return true;
        }
        parent = above.parent;
    }
    false
}

/// The entity at the top of the hierarchy of `id`.
fn top_of(world: &World, id: EntityId) -> EntityId {
    let mut top = id;
    for _ in 0..MAX_PARENTS {
        match world.entity(top).and_then(|e| e.parent) {
            Some(parent) if parent != top => top = parent,
            _ => break,
        }
    }
    top
}

/// The colliders of `entity`, each taken in by `margin`: `None` for what has none, and for what
/// somebody carries.
fn solid_of(
    world: &World,
    entity: &Entity,
    heights: Option<&HeightField>,
    capsule: &dyn Fn(&Entity) -> Option<CharacterCapsule>,
    margin: f64,
) -> Option<Block> {
    if is_carried(world, entity) {
        return None;
    }
    if entity.character().is_some() {
        return Block::capsule(&capsule(entity)?, margin);
    }
    Block::of(world, entity, heights, margin)
}

/// The capsule of a character no simulation moved yet: standing, or lying where it is down.
fn capsule_of_document(entity: &Entity) -> Option<CharacterCapsule> {
    CharacterCapsule::of(entity, entity.character()?, &Posture::default())
}

/// The boxes `a` and `b` share a point.
fn meet((a_lo, a_hi): ([f64; 3], [f64; 3]), (b_lo, b_hi): ([f64; 3], [f64; 3])) -> bool {
    a_lo.iter().zip(&b_hi).all(|(lo, hi)| lo <= hi)
        && b_lo.iter().zip(&a_hi).all(|(lo, hi)| lo <= hi)
}

/// The entities `prefab` would place, in a world of their own that knows what the models of
/// `world` are.
fn placed(world: &World, prefab: &str, spawn: Spawn) -> Result<World, SimError> {
    let mut alone = World::new("", 0);
    // Both are shared, not copied. The layer it would go to says nothing of whether it fits.
    let spawn = Spawn {
        layer: None,
        ..spawn
    };
    alone.prefabs = world.prefabs.clone();
    for what in Measure::COLLIDERS.into_iter().chain([Measure::Sockets]) {
        alone.share_measured(what, world.measured());
    }
    alone
        .spawn_prefab(prefab, spawn)
        .map_err(|e| SimError::BadInput(e.to_string()))?;
    Ok(alone)
}

/// The answer for `prefab`, placed as `spawn` says, in the world `around`.
fn answer(around: &Around<'_>, prefab: &str, spawn: Spawn) -> Result<Placement, SimError> {
    let base = spawn.position;
    let alone = placed(around.world, prefab, spawn)?;
    // What it is made of, each part a little smaller than it is: touching is not standing in.
    let mut parts: Vec<(Block, Orientation)> = alone
        .entities()
        .filter_map(|e| {
            let block = solid_of(&alone, e, around.heights, &capsule_of_document, TOUCH_M)?;
            Some((block, Orientation::yaw(e.rotation_y_deg)))
        })
        .collect();
    let mut out = Placement {
        refusal: None,
        position: base,
        parts: parts.len(),
        slope_deg: 0.0,
        water_depth_m: 0.0,
        work: Work::default(),
    };
    // The box around all of it, and the ground that it may stand on under it.
    let Some((mut lo, hi)) =
        parts
            .iter()
            .map(|(block, _)| block.bounds())
            .reduce(|(lo, hi), (l, h)| {
                (
                    [lo[0].min(l[0]), lo[1].min(l[1]), lo[2].min(l[2])],
                    [hi[0].max(h[0]), hi[1].max(h[1]), hi[2].max(h[2])],
                )
            })
    else {
        return Ok(out);
    };
    let lowest = lo[1];
    let reach = (hi[0] - lo[0]).max(hi[2] - lo[2]);
    // No floor lower than this holds it: steeper than what is allowed, wherever it is.
    let down_to = base[1] - (reach + 1.0) * MAX_SLOPE_DEG.to_radians().ptan() - MAX_GAP_M;
    lo[1] = lo[1].min(down_to);
    let hi = [
        hi[0].max(base[0]),
        hi[1].max(base[1]) + KERB_M,
        hi[2].max(base[2]),
    ];
    let lo = [lo[0].min(base[0]), lo[1], lo[2].min(base[2])];

    let mut tally = Tally::default();
    let (mut near, looked) = around.index.within(lo, hi);
    out.work.looked = looked.saturating_add(around.characters.len());
    near.extend(around.characters);
    near.sort_unstable();
    near.dedup();
    let mut obstacles = Vec::new();
    for id in near {
        let Some(entity) = around.world.entity(id) else {
            continue;
        };
        // A character is found wherever it is: most are far off.
        if entity.character().is_some() && !may_reach(entity, lo, hi) {
            continue;
        }
        if (around.in_hands)(id) || loose_item_passed_over(around.world, entity) {
            continue;
        }
        let Some(mut block) = solid_of(around.world, entity, around.heights, around.capsule, 0.0)
        else {
            continue;
        };
        out.work.entities += 1;
        if meet(block.bounds(), (lo, hi)) {
            block.clip(lo, hi, &mut tally);
            obstacles.push(Obstacle {
                id,
                block,
                fixed: entity.character().is_none() && entity.body().is_none(),
            });
        }
    }

    let standing: Vec<Rectangle> = parts
        .iter()
        .filter(|(block, _)| block.bounds().0[1] <= lowest + STANDS_WITHIN_M)
        .map(|(block, yaw)| {
            let (lo, hi) = block.rectangle(*yaw);
            Rectangle { yaw: *yaw, lo, hi }
        })
        .collect();
    let ground = |at: [f64; 2], tally: &mut Tally| -> Option<Ground> {
        let terrain = around
            .heights
            .and_then(|h| h.height_at(at[0], at[1]))
            .filter(|h| h.is_finite());
        let floor = obstacles
            .iter()
            .filter(|o| o.fixed)
            .filter_map(|o| o.block.top_under(at, base[1] + KERB_M, down_to, tally))
            .max_by(f64::total_cmp);
        match (terrain, floor) {
            (Some(terrain), Some(floor)) if floor > terrain => Some(Ground {
                height: floor,
                built: true,
            }),
            (Some(height), _) => Some(Ground {
                height,
                built: false,
            }),
            (None, Some(height)) => Some(Ground {
                height,
                built: true,
            }),
            (None, None) => None,
        }
    };
    let origin = [base[0], base[2]];
    let under = ground(origin, &mut tally);
    let mut survey = survey(around, &standing, base, &mut |at| ground(at, &mut tally));
    survey.samples += 1;
    if under.is_none() && survey.outside.is_none() {
        survey.outside = Some(origin);
    }
    out.work.samples = survey.samples;
    out.water_depth_m = survey.water.map_or(0.0, |(depth, _)| depth);
    let steep = survey.steep.unwrap_or((0.0, origin));
    out.slope_deg = rad_to_deg(steep.0.patan2(1.0));

    let gap_m = under.map_or(0.0, |ground| base[1] - ground.height);
    out.refusal = if let Some(at) = survey.outside {
        Some(Refusal::Outside { at })
    } else if let Some((depth_m, at)) = survey.water.filter(|(depth, _)| *depth > MAX_WATER_M) {
        Some(Refusal::Water { depth_m, at })
    } else if gap_m.abs() > MAX_GAP_M {
        Some(Refusal::OffGround { gap_m, at: origin })
    } else if out.slope_deg > MAX_SLOPE_DEG {
        Some(Refusal::Steep {
            slope_deg: out.slope_deg,
            rise_m: survey.rise_m,
            at: steep.1,
        })
    } else {
        // It stands on the highest of the floors under it, one too narrow for the samples to
        // have met included.
        let lift_m = obstacles
            .iter()
            .filter(|o| o.fixed)
            .filter_map(|o| {
                let rise = o.block.bounds().1[1] - base[1];
                (rise > survey.lift_m
                    && rise <= KERB_M
                    && parts.iter().any(|(b, _)| b.overlaps(&o.block, &mut tally)))
                .then_some(rise)
            })
            .fold(survey.lift_m, f64::max);
        for (block, _) in &mut parts {
            block.raise(lift_m);
        }
        out.position[1] += lift_m;
        obstacles
            .iter()
            .find(|obstacle| {
                parts
                    .iter()
                    .any(|(block, _)| block.overlaps(&obstacle.block, &mut tally))
            })
            .map(|obstacle| Refusal::Occupied {
                part: obstacle.id,
                by: top_of(around.world, obstacle.id),
            })
    };
    out.work.pairs = tally.pairs;
    out.work.triangles = tally.triangles;
    Ok(out)
}

/// Whether the character `entity` may reach the box from `lo` to `hi`, however it stands or
/// lies: a rough look before its capsule is made.
fn may_reach(entity: &Entity, lo: [f64; 3], hi: [f64; 3]) -> bool {
    let reach = entity
        .character()
        .map_or(0.0, |c| (c.height_m + c.radius_m) * 2.0);
    entity
        .position
        .iter()
        .zip(lo.iter().zip(&hi))
        .all(|(p, (lo, hi))| *p >= lo - reach && *p <= hi + reach)
}

/// Samples the `ground` under every rectangle of `standing`, for a prefab whose base is at
/// `base`.
fn survey(
    around: &Around<'_>,
    standing: &[Rectangle],
    base: [f64; 3],
    ground: &mut dyn FnMut([f64; 2]) -> Option<Ground>,
) -> Survey {
    let mut out = Survey::default();
    // The samples are shared out over the parts, four corners for each at least.
    let each = MAX_SAMPLES / standing.len().max(1);
    let most = (2..=MAX_STEPS)
        .rev()
        .find(|n| (n + 1) * (n + 1) <= each)
        .unwrap_or(1);
    for part in standing {
        // More parts than there are samples for: the first ones are measured.
        if out.samples + 4 > MAX_SAMPLES {
            break;
        }
        let (nx, nz) = (
            Rectangle::steps(part.lo[0], part.hi[0], most),
            Rectangle::steps(part.lo[1], part.hi[1], most),
        );
        let run = |axis: [f64; 2], n: usize| ((axis[1] - axis[0]) / n as f64).max(MIN_RUN_M);
        let (dx, dz) = (
            run([part.lo[0], part.hi[0]], nx),
            run([part.lo[1], part.hi[1]], nz),
        );
        // Row by row, with the row before it.
        let mut before: Vec<f64> = Vec::new();
        for iz in 0..=nz {
            let mut row: Vec<f64> = Vec::with_capacity(nx + 1);
            for ix in 0..=nx {
                let at = part.point(ix as f64 / nx as f64, iz as f64 / nz as f64);
                out.samples += 1;
                let Some(found) = ground(at) else {
                    out.outside.get_or_insert(at);
                    return out;
                };
                row.push(found.height);
                let water = depth_at(around.waters, at[0], at[1], found.height)
                    .unwrap_or(0.0)
                    .max(if found.built {
                        0.0
                    } else {
                        (around.pools)(at[0], at[1])
                    });
                if water > 0.0 && out.water.is_none_or(|(deepest, _)| water > deepest) {
                    out.water = Some((water, at));
                }
                let rise = found.height - base[1];
                out.rise_m = out.rise_m.max(rise.abs());
                if found.built {
                    out.lift_m = out.lift_m.max(rise.min(KERB_M));
                }
                let (x, z) = (at[0] - base[0], at[1] - base[2]);
                out.slope(rise.abs() / (x * x + z * z).sqrt().max(MIN_RUN_M), at);
            }
            let steepest = |row: &[f64], i: usize| {
                row.get(i..=i + 1).map_or(0.0, |pair| match pair {
                    [a, b] => (b - a).abs(),
                    _ => 0.0,
                })
            };
            if !before.is_empty() {
                for ix in 0..nx {
                    let between = |i: usize| match (before.get(i), row.get(i)) {
                        (Some(a), Some(b)) => (b - a).abs(),
                        _ => 0.0,
                    };
                    let across = steepest(&before, ix).max(steepest(&row, ix)) / dx;
                    let along = between(ix).max(between(ix + 1)) / dz;
                    let at =
                        part.point((ix as f64 + 0.5) / nx as f64, (iz as f64 - 0.5) / nz as f64);
                    out.slope((across * across + along * along).sqrt(), at);
                }
            }
            before = row;
        }
    }
    out
}

/// A document while nothing plays, and what a question reads of it.
pub struct Document<'a> {
    /// The document as its queries read it.
    pub world: &'a World,
    /// The spatial index of `world`.
    pub index: &'a SpatialIndex,
    /// Its ground.
    pub heights: Option<&'a HeightField>,
    /// Its characters.
    pub characters: &'a [EntityId],
    /// Its water areas.
    pub waters: &'a [WaterArea],
    /// How deep water stands on the ground at a point.
    pub pools: &'a dyn Fn(f64, f64) -> f64,
}

impl Document<'_> {
    /// Whether `prefab`, placed as `spawn` says, may stand in the document, and if not, why. A
    /// character stands, or lies where it is down. An error for a prefab the world does not
    /// have, or a place no entity can have.
    pub fn placement(&self, prefab: &str, spawn: Spawn) -> Result<Placement, SimError> {
        answer(
            &Around {
                world: self.world,
                index: self.index,
                heights: self.heights,
                waters: self.waters,
                characters: self.characters,
                pools: self.pools,
                capsule: &capsule_of_document,
                in_hands: &|_| false,
            },
            prefab,
            spawn,
        )
    }
}

impl Sim {
    /// Whether `prefab`, placed as `spawn` says, may stand in the running world as it is at
    /// this tick, and if not, why: [`Document::placement`]'s answer, with the characters in the
    /// posture they are in and without what they hold in their hands. A read: nothing of it
    /// reaches the state.
    pub fn placement(&self, prefab: &str, spawn: Spawn) -> Result<Placement, SimError> {
        answer(
            &Around {
                world: &self.world,
                index: &self.index,
                heights: self.heights.as_deref(),
                waters: self.water.areas(),
                characters: &self.characters(),
                pools: &|x, z| self.runoff.depth_at(x, z),
                capsule: &|entity| crate::queries::capsule_of(self, entity.id),
                in_hands: &|id| self.holder_of(id).is_some(),
            },
            prefab,
            spawn,
        )
    }
}
