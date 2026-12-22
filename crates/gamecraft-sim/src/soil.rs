//! The slump pass of the soil layer (`docs/design/soil.md`, *The slump pass*): loose soil
//! flows until every heap stands at its soil's angle of repose.
//!
//! The pass is a function of the layer, the firm ground and the soils, run by the commands
//! that move ground, never by the tick. Over the samples that hold loose soil and their eight
//! neighbours, again and again:
//!
//! 1. A sample with loose soil gives to a neighbour when their surfaces stand further apart
//!    than the distance between them times the tangent of the *giving* soil's angle of repose
//!    (a diagonal is `sqrt(2)` cells away). The surface is the firm ground plus the fill, so a
//!    heap flows into a cut beside it and down a slope.
//! 2. It gives half of what exceeds, and never more in all than half of what it holds: every
//!    move of a sample is scaled down by the same share when it would. So a column poured at
//!    a point stays the highest point while it spreads, and the heap grows as a cone; a
//!    cylinder set down over a disc keeps its flat top and gains sides at the angle.
//! 3. Every move of a pass is worked out from the ground as the pass began and applied
//!    together (a Jacobi pass), so a mirrored heap settles to its mirror image.
//! 4. A move is a volume: the metres a sample loses times the area it owns are the metres the
//!    receiver gains times its own. A sample at the terrain's edge owns half or a quarter of a
//!    cell, and the sum is kept.
//! 5. The soil a sample keeps after a pass is the soil the most of it is: what lay there or
//!    what came. Two soils that arrive in one pass are homogenised into the one that brought
//!    the most.
//!
//! The pass stops when no pair exceeds its threshold by more than a ten-thousandth of it, at
//! [`SOIL_SETTLE_PASSES_MAX`] passes or at [`SOIL_SETTLE_WORK_MAX`] pair visits (then
//! [`Settled::at_rest`] is false, and the next settle goes on from there). Only `+ - * /` and
//! one `tan` per soil: the same layer settles to the same bits natively and as wasm.
//!
//! [`SOIL_SETTLE_PASSES_MAX`]: gamecraft_world::limits::SOIL_SETTLE_PASSES_MAX
//! [`SOIL_SETTLE_WORK_MAX`]: gamecraft_world::limits::SOIL_SETTLE_WORK_MAX

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::limits::{SOIL_SAMPLES_MAX, SOIL_SETTLE_PASSES_MAX, SOIL_SETTLE_WORK_MAX};
use gamecraft_world::soil::{Soil, SoilLayer, SoilSample};
use gamecraft_world::{HeightField, WorldError};

/// What a settle did (AGENTS.md rule 18).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settled {
    /// Passes made over the layer, the most any cluster took.
    pub passes: u32,
    /// Moves made, over every pass.
    pub moves: u64,
    /// Pairs of neighbours looked at, over every pass.
    pub visits: u64,
    /// Whether the layer came to rest: false when the passes or the work ran out.
    pub at_rest: bool,
    /// The volume that moved from one sample to another over the settle, cubic metres (the
    /// same soil may be counted again as it moves on).
    pub moved_m3: f64,
}

/// A pair moves when the excess over its threshold is more than this share of the threshold.
const MOVE_EPSILON: f64 = 1e-4;

/// The eight neighbours: the step in column and row, and their distance in cells.
const NEIGHBOURS: [(i64, i64, f64); 8] = [
    (-1, 0, 1.0),
    (1, 0, 1.0),
    (0, -1, 1.0),
    (0, 1, 1.0),
    (-1, -1, SQRT_2),
    (1, -1, SQRT_2),
    (-1, 1, SQRT_2),
    (1, 1, SQRT_2),
];

const SQRT_2: f64 = std::f64::consts::SQRT_2;

/// No soil at a sample yet.
const NONE: u16 = u16::MAX;

/// A rectangle of samples to work on, in the grid's columns and rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    c0: usize,
    r0: usize,
    c1: usize,
    r1: usize,
}

impl Rect {
    fn width(&self) -> usize {
        self.c1 - self.c0 + 1
    }

    fn height(&self) -> usize {
        self.r1 - self.r0 + 1
    }
}

/// The loose soil of one rectangle of the grid, as the pass works on it: dense, row-major
/// over the rectangle.
struct Bed {
    rect: Rect,
    /// The ground the loose soil lies on at the sample: the firm ground minus what was cut
    /// away there, metres.
    firm: Vec<f64>,
    /// The loose soil on it, metres: as it lies, a compacted part with it.
    fill: Vec<f64>,
    /// The part of the loose soil wheels compacted, metres: it stays where it lies.
    packed: Vec<f64>,
    /// The loose soil lying over the compacted part, metres: it is the sample's loose soil
    /// over something that holds, and it is all that flows off it.
    covered: Vec<f64>,
    /// The soil of the loose soil at the sample, an index into [`Soils::names`]; [`NONE`]
    /// where none lies there.
    soil: Vec<u16>,
    /// The area the sample owns, square metres.
    area: Vec<f64>,
    /// Per pass: the change of the loose soil at the sample, metres.
    delta: Vec<f64>,
    /// Per pass: what a sample gives in all, metres.
    out: Vec<f64>,
    /// Per pass: the soil that came to a sample, and how much of it, cubic metres.
    incoming_soil: Vec<u16>,
    incoming_m3: Vec<f64>,
    /// Whether the sample takes nothing: it lies under a body the soil is kept off
    /// ([`settle_keeping_off`]). It may still give.
    closed: Vec<bool>,
}

impl Bed {
    fn index(&self, c: usize, r: usize) -> usize {
        (r - self.rect.r0) * self.rect.width() + (c - self.rect.c0)
    }
}

/// An element of a dense array, 0 outside it (never reached: the arrays cover the rectangle).
fn at(v: &[f64], i: usize) -> f64 {
    v.get(i).copied().unwrap_or(0.0)
}

/// [`at`] of a soil index.
fn at_u16(v: &[u16], i: usize) -> u16 {
    v.get(i).copied().unwrap_or(NONE)
}

/// Adds to an element of a dense array.
fn add(v: &mut [f64], i: usize, x: f64) {
    if let Some(slot) = v.get_mut(i) {
        *slot += x;
    }
}

/// Writes an element of a dense array.
fn set(v: &mut [f64], i: usize, x: f64) {
    if let Some(slot) = v.get_mut(i) {
        *slot = x;
    }
}

/// Writes a soil index.
fn set_u16(v: &mut [u16], i: usize, x: u16) {
    if let Some(slot) = v.get_mut(i) {
        *slot = x;
    }
}

/// The area a sample of the grid owns: the cell's, times the cells that meet in it (a quarter
/// of each), so an edge sample owns half and a corner a quarter.
fn node_area(cols: usize, rows: usize, cell: f64, c: usize, r: usize) -> f64 {
    let sides = |i: usize, n: usize| usize::from(i > 0) + usize::from(i + 1 < n);
    (sides(c, cols) * sides(r, rows)) as f64 * cell * cell / 4.0
}

/// Settles the loose soil of `layer` over `firm`, the ground before the layer (its grid says
/// how far apart the samples are and how high the firm ground is at each): see the module.
/// Over the whole layer, or over the disc of `radius_m` round `at` (the loose soil inside the
/// disc moves; what is outside it stays). `soil_of` gives the numbers of a soil by name (a
/// name it does not know is `earth`). The layer is changed in place.
///
/// An error when `firm` has no samples, when the layer has a sample outside `firm`'s grid, or
/// when the loose soil would spread over more samples than [`SOIL_SAMPLES_MAX`] (nothing
/// changes then).
pub fn settle(
    layer: &mut SoilLayer,
    firm: &HeightField,
    soil_of: impl Fn(&str) -> Soil,
    region: Option<([f64; 2], f64)>,
) -> Result<Settled, WorldError> {
    settle_keeping_off(layer, firm, soil_of, region, &|_| false)
}

/// [`settle`], with the samples `closed` names taking nothing: loose soil flows off them as
/// it would, and never onto them. A running world keeps what slumps from under its resting
/// bodies so (`docs/design/soil.md`, *Tools*): ground that rises under a chassis or a wheel
/// throws it.
pub fn settle_keeping_off(
    layer: &mut SoilLayer,
    firm: &HeightField,
    soil_of: impl Fn(&str) -> Soil,
    region: Option<([f64; 2], f64)>,
    closed: &dyn Fn([u32; 2]) -> bool,
) -> Result<Settled, WorldError> {
    let (cols, rows, cell) = (firm.cols(), firm.rows(), firm.cell_m());
    if cols == 0 || rows == 0 || cell <= 0.0 || !cell.is_finite() {
        return Err(WorldError::Invalid {
            entity: None,
            field: "soil".to_owned(),
            value: "a layer".to_owned(),
            expected: "a ground with samples, since the loose soil lies on its samples".to_owned(),
        });
    }
    let [mx, mz] = firm.min();
    let invalid_sample = |at: [u32; 2]| WorldError::Invalid {
        entity: None,
        field: "soil.samples".to_owned(),
        value: format!("{at:?}"),
        expected: format!(
            "a sample of the ground the soil lies on, [col, row] from [0, 0] to [{}, {}]",
            cols.saturating_sub(1),
            rows.saturating_sub(1)
        ),
    };
    // The soils the layer holds, by name, with the tangent of each one's angle.
    let mut names: Vec<String> = vec!["earth".to_owned()];
    for sample in layer.iter() {
        if let Some(soil) = sample.soil.as_deref()
            && !names.iter().any(|n| n == soil)
        {
            names.push(soil.to_owned());
        }
    }
    names.sort();
    names.dedup();
    let tangents: Vec<f64> = names
        .iter()
        .map(|name| deg_to_rad(soil_of(name).repose_deg).ptan())
        .collect();
    let soil_index = |name: &str| names.iter().position(|n| n == name).unwrap_or(0) as u16;
    // How far a heap could spread, in cells: the highest over the flattest angle, and two
    // cells more for the moves that only just exceed their threshold.
    let highest = layer.iter().map(|s| s.fill_m).fold(0.0f64, f64::max);
    let flattest = tangents
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t > 0.0)
        .fold(f64::INFINITY, f64::min);
    let reach = if flattest.is_finite() {
        (highest / flattest / cell).ceil() as usize + 2
    } else {
        2
    };
    let in_region = |at: [u32; 2]| match region {
        None => true,
        Some(([cx, cz], radius)) => {
            let (dx, dz) = (mx + cell * at[0] as f64 - cx, mz + cell * at[1] as f64 - cz);
            dx * dx + dz * dz <= (radius + cell) * (radius + cell)
        }
    };
    let givers: Vec<[u32; 2]> = layer
        .iter()
        .filter(|s| s.fill_m > 0.0 && in_region(s.at))
        .map(|s| s.at)
        .collect();
    let rects = clusters(&givers, cols, rows, reach);
    let mut total = Settled {
        passes: 0,
        moves: 0,
        visits: 0,
        at_rest: true,
        moved_m3: 0.0,
    };
    // Worked on a copy, written back whole, so an error changes nothing.
    let mut work = layer.clone();
    for rect in rects {
        let Some(mut bed) = Bed::of(&work, rect, firm, cols, rows, cell, &soil_index) else {
            return Err(invalid_sample([rect.c0 as u32, rect.r0 as u32]));
        };
        bed.closed = (rect.r0..=rect.r1)
            .flat_map(|r| (rect.c0..=rect.c1).map(move |c| closed([c as u32, r as u32])))
            .collect();
        let done = settle_bed(&mut bed, &tangents, cell, &mut total);
        if !total.at_rest {
            break;
        }
        total.passes = total.passes.max(done);
        write_back(&mut work, bed, &names);
    }
    if work.len() > SOIL_SAMPLES_MAX {
        return Err(WorldError::Invalid {
            entity: None,
            field: "soil.samples".to_owned(),
            value: format!("{} samples", work.len()),
            expected: format!(
                "at most {SOIL_SAMPLES_MAX}: the loose soil would spread over more samples \
                 than the layer keeps; settle it over a smaller disc (radius_m)"
            ),
        });
    }
    *layer = work;
    Ok(total)
}

/// The rectangles to work on: the samples that give, banded by a gap of more than `reach`
/// columns, each band split by a gap of more than `reach` rows, each rectangle the band's
/// bounds grown by `reach` and clipped to the grid. The list is in the layer's order (by
/// column, then row), so the rectangles never overlap.
fn clusters(givers: &[[u32; 2]], cols: usize, rows: usize, reach: usize) -> Vec<Rect> {
    let reach = reach.min(cols.max(rows)) as u32;
    let grow = |c0: u32, r0: u32, c1: u32, r1: u32| Rect {
        c0: c0.saturating_sub(reach) as usize,
        r0: r0.saturating_sub(reach) as usize,
        c1: (c1.saturating_add(reach)).min(cols.saturating_sub(1) as u32) as usize,
        r1: (r1.saturating_add(reach)).min(rows.saturating_sub(1) as u32) as usize,
    };
    let mut out = Vec::new();
    let mut band: Vec<[u32; 2]> = Vec::new();
    let mut band_c1 = 0u32;
    for &at in givers.iter().chain(std::iter::once(&[u32::MAX; 2])) {
        if !band.is_empty() && at[0] > band_c1.saturating_add(reach) {
            // Split the band by rows: its samples by row, then column.
            let mut by_row: Vec<[u32; 2]> = band.clone();
            by_row.sort_unstable_by_key(|a| [a[1], a[0]]);
            let mut strip: Vec<[u32; 2]> = Vec::new();
            let mut strip_r1 = 0u32;
            for &s in by_row.iter().chain(std::iter::once(&[u32::MAX; 2])) {
                if !strip.is_empty() && s[1] > strip_r1.saturating_add(reach) {
                    let (c0, r0) = (
                        strip.iter().map(|a| a[0]).min().unwrap_or(0),
                        strip.iter().map(|a| a[1]).min().unwrap_or(0),
                    );
                    let (c1, r1) = (
                        strip.iter().map(|a| a[0]).max().unwrap_or(0),
                        strip.iter().map(|a| a[1]).max().unwrap_or(0),
                    );
                    out.push(grow(c0, r0, c1, r1));
                    strip.clear();
                }
                if s[0] != u32::MAX {
                    strip.push(s);
                    strip_r1 = s[1];
                }
            }
            band.clear();
        }
        if at[0] != u32::MAX {
            band_c1 = if band.is_empty() {
                at[0]
            } else {
                band_c1.max(at[0])
            };
            band.push(at);
        }
    }
    out
}

impl Bed {
    /// The bed of `rect` from `layer` and `firm`, or `None` when a sample of the layer lies
    /// outside the grid.
    fn of(
        layer: &SoilLayer,
        rect: Rect,
        firm: &HeightField,
        cols: usize,
        rows: usize,
        cell: f64,
        soil_index: &impl Fn(&str) -> u16,
    ) -> Option<Bed> {
        let n = rect.width().saturating_mul(rect.height());
        let mut bed = Bed {
            rect,
            firm: Vec::with_capacity(n),
            fill: Vec::with_capacity(n),
            packed: Vec::with_capacity(n),
            covered: Vec::with_capacity(n),
            soil: vec![NONE; n],
            area: Vec::with_capacity(n),
            delta: vec![0.0; n],
            out: vec![0.0; n],
            incoming_soil: vec![NONE; n],
            incoming_m3: vec![0.0; n],
            closed: vec![false; n],
        };
        for r in rect.r0..=rect.r1 {
            for c in rect.c0..=rect.c1 {
                let sample = layer.get([c as u32, r as u32]);
                bed.firm
                    .push(f64::from(firm.sample(c, r)?) - sample.map_or(0.0, |s| s.cut_m));
                bed.area.push(node_area(cols, rows, cell, c, r));
                let fill = sample.map_or(0.0, |s| s.fill_m);
                bed.fill.push(fill);
                bed.packed.push(sample.map_or(0.0, |s| {
                    if s.packed_m.is_finite() {
                        s.packed_m.clamp(0.0, fill.max(0.0))
                    } else {
                        0.0
                    }
                }));
                bed.covered.push(sample.map_or(0.0, |s| {
                    if s.covered_m.is_finite() {
                        s.covered_m.clamp(0.0, (fill - s.packed_m).max(0.0))
                    } else {
                        0.0
                    }
                }));
                if fill > 0.0 {
                    let i = bed.index(c, r);
                    let soil =
                        soil_index(sample.and_then(|s| s.soil.as_deref()).unwrap_or("earth"));
                    set_u16(&mut bed.soil, i, soil);
                }
            }
        }
        Some(bed)
    }
}

/// Runs the passes over `bed` until it rests or a budget runs out; the passes it took. The
/// totals of `done` are added to, and `done.at_rest` is false when a budget ran out.
fn settle_bed(bed: &mut Bed, tangents: &[f64], cell: f64, done: &mut Settled) -> u32 {
    let (w, h) = (bed.rect.width(), bed.rect.height());
    let n = w * h;
    // One move: the giver, the receiver, the metres given, the soil.
    let mut gives: Vec<(usize, usize, f64, u16)> = Vec::new();
    let mut passes = 0;
    while passes < SOIL_SETTLE_PASSES_MAX {
        gives.clear();
        bed.delta.iter_mut().for_each(|d| *d = 0.0);
        bed.out.iter_mut().for_each(|o| *o = 0.0);
        bed.incoming_soil.iter_mut().for_each(|s| *s = NONE);
        bed.incoming_m3.iter_mut().for_each(|v| *v = 0.0);
        let mut moved = false;
        for r in 0..h {
            for c in 0..w {
                let i = r * w + c;
                let fill = at(&bed.fill, i);
                if fill <= 0.0 || !fill.is_finite() {
                    continue;
                }
                // What can flow off: all the loose soil where no wheel compacted any, and
                // only what lies loose over the compacted part where one did (the compacted
                // part, and the loose soil it holds down, stay as a block).
                let loose = if at(&bed.packed, i) > 0.0 {
                    at(&bed.covered, i)
                } else {
                    fill
                };
                if loose <= 0.0 {
                    continue;
                }
                let tangent = tangents
                    .get(usize::from(at_u16(&bed.soil, i)))
                    .copied()
                    .unwrap_or(0.0);
                let surface = at(&bed.firm, i) + fill;
                let _ = &surface;
                for (dc, dr, distance) in NEIGHBOURS {
                    let (cc, rr) = (c as i64 + dc, r as i64 + dr);
                    if cc < 0 || rr < 0 || cc >= w as i64 || rr >= h as i64 {
                        continue;
                    }
                    if done.visits >= SOIL_SETTLE_WORK_MAX {
                        done.at_rest = false;
                        return passes;
                    }
                    done.visits += 1;
                    let j = rr as usize * w + cc as usize;
                    if bed.closed.get(j).copied().unwrap_or(false) {
                        continue;
                    }
                    let threshold = distance * cell * tangent;
                    let excess = surface - (at(&bed.firm, j) + at(&bed.fill, j)) - threshold;
                    if excess > threshold * MOVE_EPSILON {
                        let give = (excess / 2.0).min(loose);
                        gives.push((i, j, give, at_u16(&bed.soil, i)));
                        add(&mut bed.out, i, give);
                        moved = true;
                    }
                }
            }
        }
        if !moved {
            return passes;
        }
        passes += 1;
        // Every move of a sample scaled by the same share when it would give more than half
        // of what it holds: so a column poured at a point stays the highest point while it
        // spreads, and the heap grows as a cone. A move is a volume.
        for &(i, j, give, soil) in &gives {
            let out = at(&bed.out, i);
            let loose = if at(&bed.packed, i) > 0.0 {
                at(&bed.covered, i)
            } else {
                at(&bed.fill, i)
            };
            let keep = loose / 2.0;
            let scale = if out > keep { keep / out } else { 1.0 };
            let given = give * scale;
            let volume = given * at(&bed.area, i);
            add(&mut bed.delta, i, -given);
            add(&mut bed.delta, j, volume / at(&bed.area, j));
            // The soil that came: the one that brought the most when two arrive.
            if at_u16(&bed.incoming_soil, j) == NONE || volume >= at(&bed.incoming_m3, j) {
                set_u16(&mut bed.incoming_soil, j, soil);
            }
            add(&mut bed.incoming_m3, j, volume);
            done.moved_m3 += volume;
        }
        done.moves += gives.len() as u64;
        for i in 0..n {
            let change = at(&bed.delta, i);
            let incoming = at_u16(&bed.incoming_soil, i);
            if change == 0.0 && incoming == NONE {
                continue;
            }
            let after = (at(&bed.fill, i) + change).max(0.0);
            set(&mut bed.fill, i, after);
            if incoming != NONE {
                // The soil the most of the sample is after the pass: what lay there, or what
                // came.
                let stayed = at(&bed.fill, i) * at(&bed.area, i) - at(&bed.incoming_m3, i);
                if at_u16(&bed.soil, i) == NONE || at(&bed.incoming_m3, i) > stayed {
                    set_u16(&mut bed.soil, i, incoming);
                }
            }
        }
    }
    done.at_rest = false;
    passes
}

/// Writes the bed back into the layer: a sample with nothing left goes, one that came is
/// added, a cut stays as it was.
fn write_back(layer: &mut SoilLayer, bed: Bed, names: &[String]) {
    let (w, h) = (bed.rect.width(), bed.rect.height());
    for r in 0..h {
        for c in 0..w {
            let i = r * w + c;
            let sample_at = [(bed.rect.c0 + c) as u32, (bed.rect.r0 + r) as u32];
            let old = layer.get(sample_at);
            let after = at(&bed.fill, i);
            let fill = if after > 1e-12 { after } else { 0.0 };
            let cut = old.map_or(0.0, |s| s.cut_m);
            if old.is_none() && fill == 0.0 {
                continue;
            }
            let soil = (fill > 0.0).then(|| {
                names
                    .get(usize::from(at_u16(&bed.soil, i)))
                    .map_or("earth", String::as_str)
            });
            // The compacted part stays as it was. The loose soil over it grew by what came
            // to the sample and shrank by what left it: the block under it does not flow.
            let packed = at(&bed.packed, i);
            let covered = if packed > 0.0 {
                let before = old.map_or(0.0, |s| s.covered_m);
                (before + after - old.map_or(0.0, |s| s.fill_m))
                    .clamp(0.0, (fill - packed).max(0.0))
            } else {
                0.0
            };
            layer.put(SoilSample::compacted(
                sample_at,
                cut,
                fill,
                soil,
                if fill > 0.0 { packed } else { 0.0 },
                covered,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;
    use gamecraft_world::soil::{Footprint, SoilEntry};
    use gamecraft_world::{Terrain, TerrainSource, World};

    /// A flat world of `size_m` at 2 m cells, and its ground.
    fn flat(size_m: f64) -> World {
        let mut world = World::new("flat", 1);
        world.terrain = Some(Terrain::new(
            size_m,
            2.0,
            TerrainSource::Flat { height_m: 0.0 },
        ));
        world
    }

    fn ground(world: &World) -> HeightField {
        let ground = world.build_ground().unwrap().unwrap();
        (*ground.field).clone()
    }

    type Soils = std::collections::BTreeMap<String, Soil>;

    /// The engine's soils with the world's entries over them.
    fn lookup(world: &World) -> Soils {
        let mut soils: Soils = Soil::NAMES
            .into_iter()
            .map(|name| (name.to_owned(), Soil::named(name).unwrap_or(Soil::EARTH)))
            .collect();
        for name in world.soils.keys() {
            if let Some(soil) = world.soil(name) {
                soils.insert(name.clone(), soil);
            }
        }
        soils
    }

    fn of(soils: &Soils) -> impl Fn(&str) -> Soil + '_ {
        move |name| soils.get(name).copied().unwrap_or(Soil::EARTH)
    }

    fn disc(x: f64, z: f64, radius_m: f64) -> Footprint {
        Footprint::Disc {
            center: [x, z],
            radius_m,
            falloff: 0.0,
        }
    }

    /// The volume of loose soil, from the layer itself.
    fn fill_volume(layer: &SoilLayer, cell: f64) -> f64 {
        layer.iter().map(|s| s.fill_m * cell * cell).sum::<f64>()
    }

    /// Every sample with loose soil stands within `tol` of its soil's angle over every
    /// neighbour: the first that does not, as `(at, excess)`.
    fn steepest(layer: &SoilLayer, firm: &HeightField, soil_of: &impl Fn(&str) -> Soil) -> f64 {
        let cell = firm.cell_m();
        let [mx, mz] = firm.min();
        let mut worst = 0.0f64;
        for s in layer.iter().filter(|s| s.fill_m > 0.0) {
            let (c, r) = (s.at[0] as usize, s.at[1] as usize);
            let tan = deg_to_rad(soil_of(s.soil.as_deref().unwrap_or("earth")).repose_deg).ptan();
            let surface = |cc: usize, rr: usize| {
                f64::from(firm.sample(cc, rr).unwrap()) + layer.fill_at(cc as u32, rr as u32)
                    - layer.cut_at(cc as u32, rr as u32)
            };
            for (dc, dr, d) in NEIGHBOURS {
                let (cc, rr) = (c as i64 + dc, r as i64 + dr);
                if cc < 0 || rr < 0 || cc >= firm.cols() as i64 || rr >= firm.rows() as i64 {
                    continue;
                }
                let (cc, rr) = (cc as usize, rr as usize);
                let _ = (mx, mz);
                let excess = surface(c, r) - surface(cc, rr) - d * cell * tan;
                worst = worst.max(excess);
            }
        }
        worst
    }

    fn apex(layer: &SoilLayer) -> f64 {
        layer.iter().map(|s| s.fill_m).fold(0.0, f64::max)
    }

    #[test]
    fn a_heap_poured_on_flat_ground_settles_to_a_cone_at_its_angle_of_repose_and_keeps_its_volume()
    {
        let mut world = flat(64.0);
        let firm = ground(&world);
        // Poured at a point: 100 m3 on one sample, 25 m high.
        let put = world.soil_put(&disc(0.0, 0.0, 1.0), 100.0, "sand").unwrap();
        let (c, r) = (16u32, 16u32);
        let before = world.soil.clone().unwrap();
        let poured = apex(&before);
        assert_eq!(put.samples, 1);
        assert!((poured - 25.0).abs() < 1e-9, "{poured}");
        let soils = lookup(&world);
        let soil_of = of(&soils);
        let settled = settle(world.soil.as_mut().unwrap(), &firm, soil_of, None).unwrap();
        assert!(settled.at_rest, "{settled:?}");
        let after = world.soil.as_ref().unwrap();
        assert!(settled.passes > 3 && settled.moves > 10, "{settled:?}");
        let kept = fill_volume(after, 2.0);
        assert!((kept - 100.0).abs() < 1e-9, "{kept}");
        // At rest: no pair of neighbours exceeds its threshold, to half a percent.
        let worst = steepest(after, &firm, &of(&soils));
        let threshold = 2.0 * deg_to_rad(34.0).ptan();
        assert!(worst <= threshold * 0.005, "excess {worst}");
        // A heap at rest with an apex of H holds at least the cone of H at its angle: a cone
        // of 100 m3 at 34 degrees is 3.51 m high, so the heap is no higher; its apex lies
        // within 2.5 cells of where it was poured, by symmetry.
        let tan = deg_to_rad(34.0).ptan();
        let cone = (3.0 * 100.0 * tan * tan / std::f64::consts::PI).pcbrt();
        assert!((cone - 3.51).abs() < 0.01, "{cone}");
        let top = apex(after);
        assert!(top <= cone * 1.01, "apex {top} over the cone {cone}");
        assert!(top >= cone * 0.75, "apex {top} is a heap, not a sheet");
        assert!(top < poured, "it settled from {poured} to {top}");
        let (_, apex_at) = after
            .iter()
            .max_by(|a, b| a.fill_m.total_cmp(&b.fill_m))
            .map(|s| (s, s.at))
            .unwrap();
        assert!(
            (apex_at[0] as i64 - c as i64).abs() <= 2 && (apex_at[1] as i64 - r as i64).abs() <= 2,
            "{apex_at:?}"
        );
        assert!(after.len() > before.len());
        for s in after.iter() {
            assert_eq!(s.soil.as_deref(), Some("sand"));
            assert_eq!(s.cut_m, 0.0);
            assert!(s.fill_m > 0.0 && s.fill_m <= top);
        }
    }

    #[test]
    fn a_heap_set_down_over_a_disc_settles_to_a_mesa_whose_sides_stand_at_the_angle() {
        // 100 m3 over the 13 samples within 4 m: a cylinder 1.92 m high. Loose soil flows
        // only where a neighbour stands too low, so what rests is a flat-topped mesa whose
        // sides are at the angle, never higher than it was poured and never higher than the
        // cone of its volume.
        let mut world = flat(64.0);
        let firm = ground(&world);
        world.soil_put(&disc(0.0, 0.0, 4.0), 100.0, "sand").unwrap();
        let before = world.soil.clone().unwrap();
        let poured = apex(&before);
        let soils = lookup(&world);
        let soil_of = of(&soils);
        let settled = settle(world.soil.as_mut().unwrap(), &firm, soil_of, None).unwrap();
        assert!(settled.at_rest, "{settled:?}");
        assert!(settled.moves > 0, "{settled:?}");
        let after = world.soil.as_ref().unwrap();
        assert!((fill_volume(after, 2.0) - 100.0).abs() < 1e-9);
        let top = apex(after);
        assert!(top <= poured && top >= poured * 0.5, "{top} from {poured}");
        let worst = steepest(after, &firm, &of(&soils));
        let threshold = 2.0 * deg_to_rad(34.0).ptan();
        assert!(worst <= threshold * 0.005, "excess {worst}");
    }

    #[test]
    fn two_runs_settle_the_same_layer_to_the_same_bits() {
        let mut a = flat(64.0);
        let mut b = flat(64.0);
        for w in [&mut a, &mut b] {
            w.soil_put(&disc(6.0, -4.0, 6.0), 80.0, "gravel").unwrap();
            w.soil_put(&disc(-14.0, 10.0, 2.0), 16.0, "earth").unwrap();
        }
        let fa = ground(&a);
        let fb = ground(&b);
        let soils_a = lookup(&a);
        let soil_of = of(&soils_a);
        let sa = settle(a.soil.as_mut().unwrap(), &fa, soil_of, None).unwrap();
        let soils_b = lookup(&b);
        let soil_of = of(&soils_b);
        let sb = settle(b.soil.as_mut().unwrap(), &fb, soil_of, None).unwrap();
        assert_eq!(sa, sb);
        assert_eq!(a.soil, b.soil);
        // And a mirrored pair of heaps settles to (within summation order) its mirror image.
        let mut m = flat(64.0);
        m.soil_put(&disc(10.0, 4.0, 3.0), 40.0, "sand").unwrap();
        m.soil_put(&disc(-10.0, 4.0, 3.0), 40.0, "sand").unwrap();
        let fm = ground(&m);
        let soils_m = lookup(&m);
        let soil_of = of(&soils_m);
        settle(m.soil.as_mut().unwrap(), &fm, soil_of, None).unwrap();
        let last = 32u32;
        for s in m.soil.as_ref().unwrap().iter() {
            let mirror = m.soil.as_ref().unwrap().fill_at(last - s.at[0], s.at[1]);
            assert!((mirror - s.fill_m).abs() < 1e-9, "{:?}", s.at);
        }
    }

    #[test]
    fn the_pass_moves_volume_not_height_and_keeps_the_sum_at_the_terrain_s_edge() {
        let mut world = flat(64.0);
        let firm = ground(&world);
        // A heap against the west edge, where a sample owns half or a quarter of a cell.
        world
            .soil_put(&disc(-30.0, 0.0, 2.0), 16.0, "clay")
            .unwrap();
        let before = world.soil_volumes().unwrap().1;
        assert!((before - 16.0).abs() < 1e-9, "{before}");
        let soils = lookup(&world);
        let soil_of = of(&soils);
        let settled = settle(world.soil.as_mut().unwrap(), &firm, soil_of, None).unwrap();
        assert!(settled.at_rest, "{settled:?}");
        let after = world.soil_volumes().unwrap().1;
        assert!((after - before).abs() < 1e-9, "{before} -> {after}");
        for s in world.soil.as_ref().unwrap().iter() {
            assert!(s.at[0] < 33 && s.at[1] < 33, "{:?}", s.at);
            assert!(s.fill_m > 0.0, "{s:?}");
        }
    }

    #[test]
    fn loose_soil_flows_into_a_cut_beside_it_and_down_a_slope() {
        let mut world = flat(64.0);
        let firm = ground(&world);
        // A trench at (6, 0), 2 m deep, 4 m wide; a heap poured beside it at (0, 0).
        world
            .soil_take(
                &disc(6.0, 0.0, 2.0),
                gamecraft_world::soil::Amount::Depth(2.0),
                Some(&firm),
            )
            .unwrap();
        world.soil_put(&disc(0.0, 0.0, 2.0), 24.0, "earth").unwrap();
        let soils = lookup(&world);
        let soil_of = of(&soils);
        let settled = settle(world.soil.as_mut().unwrap(), &firm, soil_of, None).unwrap();
        assert!(settled.at_rest, "{settled:?}");
        let layer = world.soil.as_ref().unwrap();
        // The heap is 1.2 m high: it fills the trench's near wall up to its own slope, and
        // the trench's centre, two cells away, stays as it was dug.
        let near = layer.get([18, 16]).expect("the trench's near sample");
        assert!(near.cut_m > 1.99 && near.fill_m > 0.5, "{near:?}");
        let centre = layer.get([19, 16]).expect("the trench's centre sample");
        assert!(centre.cut_m > 1.99 && centre.fill_m == 0.0, "{centre:?}");
        let (cut, fill, _) = world.soil_volumes().unwrap();
        assert!((fill - 24.0).abs() < 1e-9, "{fill}");
        assert!((cut - 40.0).abs() < 1e-9, "{cut}");
        let worst = steepest(layer, &firm, &of(&soils));
        let threshold = 2.0 * deg_to_rad(35.0).ptan();
        assert!(worst <= threshold * 0.005, "excess {worst}");
    }

    #[test]
    fn a_settle_over_a_disc_moves_what_is_inside_and_leaves_the_rest() {
        let mut world = flat(64.0);
        let firm = ground(&world);
        world
            .soil_put(&disc(-20.0, -20.0, 1.0), 16.0, "sand")
            .unwrap();
        world
            .soil_put(&disc(20.0, 20.0, 1.0), 16.0, "sand")
            .unwrap();
        let untouched = world.soil.clone().unwrap();
        let soils = lookup(&world);
        let soil_of = of(&soils);
        let settled = settle(
            world.soil.as_mut().unwrap(),
            &firm,
            soil_of,
            Some(([20.0, 20.0], 4.0)),
        )
        .unwrap();
        assert!(settled.at_rest && settled.moves > 0, "{settled:?}");
        let layer = world.soil.as_ref().unwrap();
        for s in untouched.iter().filter(|s| s.at[0] < 16) {
            assert_eq!(layer.get(s.at), Some(s), "the heap at (-20, -20) stays");
        }
        assert!(
            layer.fill_at(26, 26) < untouched.fill_at(26, 26),
            "the other settled"
        );
        assert!(layer.fill_at(27, 26) > 0.0, "it spread onto its neighbour");
    }

    #[test]
    fn a_soil_that_stands_at_ninety_degrees_does_not_flow_and_the_soil_of_a_sample_is_its_majority()
    {
        let mut world = flat(64.0);
        world.soils.insert(
            "lump".to_owned(),
            SoilEntry {
                density_kg_m3: Some(1800.0),
                repose_deg: Some(90.0),
                cut_resistance_mpa: Some(1.0),
                ..SoilEntry::default()
            },
        );
        let firm = ground(&world);
        world.soil_put(&disc(0.0, 0.0, 2.0), 16.0, "lump").unwrap();
        let poured = world.soil.clone().unwrap();
        let soils = lookup(&world);
        let soil_of = of(&soils);
        let settled = settle(world.soil.as_mut().unwrap(), &firm, soil_of, None).unwrap();
        assert_eq!(settled.moves, 0);
        assert!(settled.at_rest);
        assert_eq!(world.soil, Some(poured));
        // A heap of sand beside one of clay: each sample reads as the soil the most of it is.
        let mut world = flat(64.0);
        let firm = ground(&world);
        world.soil_put(&disc(-2.0, 0.0, 2.0), 12.0, "sand").unwrap();
        world.soil_put(&disc(2.0, 0.0, 2.0), 12.0, "clay").unwrap();
        let soils = lookup(&world);
        let soil_of = of(&soils);
        settle(world.soil.as_mut().unwrap(), &firm, soil_of, None).unwrap();
        let layer = world.soil.as_ref().unwrap();
        let west: Vec<bool> = layer
            .iter()
            .filter(|s| s.at[0] < 16)
            .map(|s| s.soil.as_deref() == Some("sand"))
            .collect();
        assert!(west.iter().all(|s| *s) && !west.is_empty(), "{west:?}");
        let east: Vec<bool> = layer
            .iter()
            .filter(|s| s.at[0] > 16)
            .map(|s| s.soil.as_deref() == Some("clay"))
            .collect();
        assert!(east.iter().all(|s| *s) && !east.is_empty(), "{east:?}");
        assert!((world.soil_volumes().unwrap().1 - 24.0).abs() < 1e-9);
    }
}
