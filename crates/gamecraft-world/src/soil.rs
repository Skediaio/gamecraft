//! Soil: ground that can be moved (`docs/design/soil.md`).
//!
//! A **soil** ([`Soil`]) is a kind of ground: how heavy a cubic metre of it is, at what angle a
//! heap of it stands and how hard a blade has to push to cut it. The engine knows six and a
//! world's `soils` table replaces their fields ([`SoilEntry`]); a soil names the terrain layer
//! it wears, which is how the firm ground under a painted layer knows its soil
//! ([`World::soil_of_layer`]).
//!
//! The **soil layer** ([`SoilLayer`]) is the document's list of the terrain's samples a tool
//! moved: how deep the firm ground was cut and how high loose soil lies on it. The height of the
//! ground at a sample is the firm ground plus the fill minus the cut ([`crate::ground`]). The
//! volume of a change is linear in the layer (the cell area times the mean of the change at a
//! cell's corners), so what a take takes, what a load holds and what a put sets down are sums
//! of the same numbers: [`World::soil_take`] and [`World::soil_put`] keep the sum, and are
//! refused where the ground cannot give or hold what is asked, naming the parameter and the
//! most it allows.

use crate::World;
use crate::error::{Ctx, WorldError};
use crate::limits::{
    MAX_MATERIAL_NAME_CHARS, MAX_SOILS, SOIL_CUT_MAX_M, SOIL_CUT_RESISTANCE_MAX_MPA,
    SOIL_CUT_RESISTANCE_MIN_MPA, SOIL_DENSITY_MAX_KG_M3, SOIL_DENSITY_MIN_KG_M3, SOIL_FILL_MAX_M,
    SOIL_RADIUS_MIN_M, SOIL_REPOSE_MAX_DEG, SOIL_REPOSE_MIN_DEG, SOIL_SAMPLES_MAX,
    SOIL_VOLUME_MAX_M3,
};
use crate::material::is_material_name;
use crate::sculpt::{Grid, Rect, TerrainLayer, brush_weight};
use crate::terrain::{HeightField, Shared};
use crate::tiles::tiles_of;
use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A soil's numbers, resolved: the engine's, with the world's entry of the soil's name over
/// them ([`World::soil`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Soil {
    /// Bulk density, kilograms per cubic metre: what a load of this soil weighs.
    pub density_kg_m3: f64,
    /// Angle of repose, degrees: the steepest slope a heap of it keeps.
    pub repose_deg: f64,
    /// Resistance to cutting, megapascals: the pressure a blade or a cone meets. Data for the
    /// tools of a later step; nothing reads it yet.
    pub cut_resistance_mpa: f64,
}

impl Soil {
    /// The soil of ground no other soil names.
    pub const EARTH: Soil = Soil {
        density_kg_m3: 1500.0,
        repose_deg: 35.0,
        cut_resistance_mpa: 2.0,
    };
    /// Rich in organic matter: lighter, and it heaps a little steeper.
    pub const TOPSOIL: Soil = Soil {
        density_kg_m3: 1200.0,
        repose_deg: 40.0,
        cut_resistance_mpa: 1.0,
    };
    /// Dry sand (Wikipedia, *Angle of repose*: 34 degrees for dry sand).
    pub const SAND: Soil = Soil {
        density_kg_m3: 1600.0,
        repose_deg: 34.0,
        cut_resistance_mpa: 2.5,
    };
    /// Crushed stone (45 degrees).
    pub const GRAVEL: Soil = Soil {
        density_kg_m3: 1700.0,
        repose_deg: 45.0,
        cut_resistance_mpa: 5.0,
    };
    /// Dry clay: a low angle, hard to cut.
    pub const CLAY: Soil = Soil {
        density_kg_m3: 1500.0,
        repose_deg: 32.0,
        cut_resistance_mpa: 4.0,
    };
    /// Settled snow: light, and 38 degrees.
    pub const SNOW: Soil = Soil {
        density_kg_m3: 300.0,
        repose_deg: 38.0,
        cut_resistance_mpa: 0.3,
    };

    /// The soils the engine knows, by name, in the order a tie of two is broken.
    pub const NAMES: [&'static str; 6] = ["earth", "topsoil", "sand", "gravel", "clay", "snow"];

    /// The engine's soil of that name; `None` for any other name.
    pub fn named(name: &str) -> Option<Soil> {
        match name {
            "earth" => Some(Soil::EARTH),
            "topsoil" => Some(Soil::TOPSOIL),
            "sand" => Some(Soil::SAND),
            "gravel" => Some(Soil::GRAVEL),
            "clay" => Some(Soil::CLAY),
            "snow" => Some(Soil::SNOW),
            _ => None,
        }
    }

    /// The terrain layer the engine's soil of that name wears (`None` for `earth`, which is
    /// the soil of any layer no soil names).
    pub fn layer_of(name: &str) -> Option<&'static str> {
        match name {
            "topsoil" => Some("topsoil"),
            "sand" => Some("sand"),
            "gravel" => Some("gravel"),
            "clay" => Some("clay"),
            "snow" => Some("snow"),
            _ => None,
        }
    }

    /// The mass of `volume_m3` of this soil, kilograms.
    pub fn mass_kg(self, volume_m3: f64) -> f64 {
        volume_m3 * self.density_kg_m3
    }

    /// How far above a neighbour `distance_m` away a heap of this soil may stand: the
    /// distance times the tangent of the angle of repose. At 90 degrees that is beyond any
    /// heap, so it stands as dumped.
    pub fn stands_m(self, distance_m: f64) -> f64 {
        distance_m * deg_to_rad(self.repose_deg).ptan()
    }

    /// The three numbers in range; `at` is where the soil sits in a document
    /// (`soils.ballast`), so an error names `soils.ballast.repose_deg`.
    pub(crate) fn validate(self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        ctx.range(
            format!("{at}.density_kg_m3"),
            self.density_kg_m3,
            SOIL_DENSITY_MIN_KG_M3,
            SOIL_DENSITY_MAX_KG_M3,
            " (kilograms per cubic metre)",
        )?;
        ctx.range(
            format!("{at}.repose_deg"),
            self.repose_deg,
            SOIL_REPOSE_MIN_DEG,
            SOIL_REPOSE_MAX_DEG,
            " degrees",
        )?;
        ctx.range(
            format!("{at}.cut_resistance_mpa"),
            self.cut_resistance_mpa,
            SOIL_CUT_RESISTANCE_MIN_MPA,
            SOIL_CUT_RESISTANCE_MAX_MPA,
            " megapascals",
        )?;
        Ok(())
    }
}

/// A soil of the world's `soils` table, as the document keeps it: what it changes of the
/// engine's soil of that name, and whole for a name the engine does not know.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoilEntry {
    /// Bulk density, kilograms per cubic metre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    /// Angle of repose, degrees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repose_deg: Option<f64>,
    /// Resistance to cutting, megapascals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut_resistance_mpa: Option<f64>,
    /// The terrain layer this soil wears: where the ground is cut it shows, and a heap of
    /// this soil is painted with it. A soil without one changes no weights.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
}

impl SoilEntry {
    /// The entry that says every number of `soil`, and the layer the engine's soil wears.
    pub fn of(soil: Soil) -> SoilEntry {
        SoilEntry {
            density_kg_m3: Some(soil.density_kg_m3),
            repose_deg: Some(soil.repose_deg),
            cut_resistance_mpa: Some(soil.cut_resistance_mpa),
            layer: None,
        }
    }

    /// Whether the entry says nothing.
    pub fn is_empty(&self) -> bool {
        self == &SoilEntry::default()
    }

    /// The entry over `base`: every field the entry gives, else the base's.
    pub(crate) fn over(&self, base: Soil) -> Soil {
        Soil {
            density_kg_m3: self.density_kg_m3.unwrap_or(base.density_kg_m3),
            repose_deg: self.repose_deg.unwrap_or(base.repose_deg),
            cut_resistance_mpa: self.cut_resistance_mpa.unwrap_or(base.cut_resistance_mpa),
        }
    }

    /// Checks the entry: every number it gives in range, and whole where the engine knows no
    /// soil of the name. `at` is where it sits (`soils.ballast`).
    pub(crate) fn validate(
        &self,
        ctx: Ctx,
        at: &str,
        name: &str,
        terrain: Option<&crate::terrain::Terrain>,
    ) -> Result<(), WorldError> {
        let number = |field: &str, v: Option<f64>, min: f64, max: f64, unit: &str| match v {
            Some(v) => ctx.range(format!("{at}.{field}"), v, min, max, unit),
            None => Ok(()),
        };
        number(
            "density_kg_m3",
            self.density_kg_m3,
            SOIL_DENSITY_MIN_KG_M3,
            SOIL_DENSITY_MAX_KG_M3,
            " (kilograms per cubic metre)",
        )?;
        number(
            "repose_deg",
            self.repose_deg,
            SOIL_REPOSE_MIN_DEG,
            SOIL_REPOSE_MAX_DEG,
            " degrees",
        )?;
        number(
            "cut_resistance_mpa",
            self.cut_resistance_mpa,
            SOIL_CUT_RESISTANCE_MIN_MPA,
            SOIL_CUT_RESISTANCE_MAX_MPA,
            " megapascals",
        )?;
        if let Some(layer) = &self.layer {
            let known = terrain.is_some_and(|t| t.layer_index(layer).is_some());
            if !known {
                return Err(ctx.invalid(
                    format!("{at}.layer"),
                    layer,
                    "it must name a layer of the terrain (terrain.layers), such as \"grass\"; \
                     a soil whose layer the terrain does not have changes no weights, so \
                     leave it out",
                ));
            }
        }
        match Soil::named(name) {
            Some(base) => self.over(base).validate(ctx, at),
            None => {
                for (field, given) in [
                    ("density_kg_m3", self.density_kg_m3),
                    ("repose_deg", self.repose_deg),
                    ("cut_resistance_mpa", self.cut_resistance_mpa),
                ] {
                    if given.is_none() {
                        return Err(ctx.invalid(
                            format!("{at}.{field}"),
                            "left out",
                            format!(
                                "a soil the engine does not know says all three numbers: \
                                 {field}, repose_deg and cut_resistance_mpa (the engine's are: {})",
                                Soil::NAMES.join(", ")
                            ),
                        ));
                    }
                }
                self.over(Soil::EARTH).validate(ctx, at)
            }
        }
    }
}

/// One sample of the terrain that a tool moved ([`SoilLayer`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoilSample {
    /// The sample, `[col, row]` of the height field.
    pub at: [u32; 2],
    /// How deep the firm ground was cut away, metres (0 to 50).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cut_m: f64,
    /// How high loose soil lies on the ground, metres (0 to 100).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fill_m: f64,
    /// The soil of the loose soil; `None` where none lies there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soil: Option<String>,
}

impl SoilSample {
    /// A sample; `soil` is kept only where `fill_m` is above 0.
    pub fn new(at: [u32; 2], cut_m: f64, fill_m: f64, soil: Option<&str>) -> Self {
        SoilSample {
            at,
            cut_m,
            fill_m,
            soil: (fill_m > 0.0).then(|| soil.map(str::to_owned)).flatten(),
        }
    }

    /// The change of the ground at this sample: what is added to the firm ground.
    pub fn rise_m(&self) -> f64 {
        self.fill_m - self.cut_m
    }

    /// Whether neither cut nor fill is left.
    pub fn is_empty(&self) -> bool {
        self.cut_m <= 0.0 && self.fill_m <= 0.0
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// The soil layer of the document: the terrain's samples a tool moved, by column then row,
/// each once; a sample with neither cut nor fill is not in the list. Shared between copies of
/// a world ([`Shared`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoilLayer {
    /// The samples.
    #[serde(default)]
    pub samples: Shared<SoilSample>,
}

impl SoilLayer {
    /// An empty layer.
    pub fn new() -> SoilLayer {
        SoilLayer::default()
    }

    /// How many samples are moved.
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// Whether no sample is moved.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// The moved sample at `at`, `None` where the ground is as it was.
    pub fn get(&self, at: [u32; 2]) -> Option<&SoilSample> {
        self.samples
            .binary_search_by(|s| s.at.cmp(&at))
            .ok()
            .and_then(|i| self.samples.get(i))
    }

    /// How deep the firm ground is cut at (`col`, `row`), metres (0 where it is not).
    pub fn cut_at(&self, col: u32, row: u32) -> f64 {
        self.get([col, row]).map_or(0.0, |s| s.cut_m)
    }

    /// How high loose soil lies at (`col`, `row`), metres (0 where none does).
    pub fn fill_at(&self, col: u32, row: u32) -> f64 {
        self.get([col, row]).map_or(0.0, |s| s.fill_m)
    }

    /// Puts `sample` in the layer where its position orders it, in place of the one there; a
    /// sample with nothing left goes.
    pub fn put(&mut self, sample: SoilSample) {
        let samples = &mut *self.samples;
        match samples.binary_search_by(|s| s.at.cmp(&sample.at)) {
            Ok(i) => {
                if sample.is_empty() {
                    samples.remove(i);
                } else if let Some(slot) = samples.get_mut(i) {
                    *slot = sample;
                }
            }
            Err(i) => {
                if !sample.is_empty() {
                    samples.insert(i, sample);
                }
            }
        }
    }

    /// The samples, in their order.
    pub fn iter(&self) -> impl Iterator<Item = &SoilSample> {
        self.samples.iter()
    }

    /// The area a sample owns, square metres: the cell area times the cells that meet in it,
    /// a quarter of each.
    pub(crate) fn node_area(grid: &Grid, col: usize, row: usize) -> f64 {
        let sides = |i: usize, n: usize| usize::from(i > 0) + usize::from(i + 1 < n);
        (sides(col, grid.cols) * sides(row, grid.rows)) as f64 * grid.cell * grid.cell / 4.0
    }

    /// The cut out of the firm ground and the loose soil lying on it, cubic metres: the sum
    /// over the samples of the area a sample owns times its depth.
    pub(crate) fn volumes(&self, grid: &Grid) -> (f64, f64) {
        let (mut cut, mut fill) = (0.0, 0.0);
        for s in self.samples.iter() {
            let area = Self::node_area(grid, s.at[0] as usize, s.at[1] as usize);
            cut += area * s.cut_m;
            fill += area * s.fill_m;
        }
        (cut, fill)
    }

    /// The tiles `[x, z]` over the moved samples, and over the one ring of samples round each
    /// of them whose slope-painted weights read its height.
    pub(crate) fn tiles(&self, grid: &Grid) -> BTreeSet<[usize; 2]> {
        let mut out = BTreeSet::new();
        for s in self.samples.iter() {
            Self::tiles_around(s.at, grid, &mut out);
        }
        out
    }

    fn tiles_around(at: [u32; 2], grid: &Grid, out: &mut BTreeSet<[usize; 2]>) {
        let (c, r) = (at[0] as usize, at[1] as usize);
        for dc in [0usize, 1, usize::MAX] {
            for dr in [0usize, 1, usize::MAX] {
                let col = c.wrapping_add(dc).min(grid.cols.saturating_sub(1));
                let row = r.wrapping_add(dr).min(grid.rows.saturating_sub(1));
                tiles_of(
                    grid,
                    &Rect {
                        c0: col,
                        r0: row,
                        c1: col,
                        r1: row,
                    },
                    out,
                );
            }
        }
    }

    /// The tiles whose ground differs between this layer and `before`: those of the samples
    /// that came, went or changed, with the ring round each.
    pub(crate) fn changed_tiles(&self, before: &SoilLayer, grid: &Grid) -> BTreeSet<[usize; 2]> {
        let mut out = BTreeSet::new();
        for at in self.changed_samples(before) {
            Self::tiles_around(at, grid, &mut out);
        }
        out
    }

    /// The positions of the samples that differ between the two layers, each once, in order
    /// ([`Self::changed_tiles`], [`Self::changed_area`]): what a host that keeps derived data
    /// per chunk asks, as the renderer does.
    pub fn changed_samples<'a>(
        &'a self,
        before: &'a SoilLayer,
    ) -> impl Iterator<Item = [u32; 2]> + 'a {
        let mut i = 0;
        let mut j = 0;
        let a = &self.samples[..];
        let b = &before.samples[..];
        std::iter::from_fn(move || {
            loop {
                match (a.get(i), b.get(j)) {
                    (Some(x), Some(y)) => match x.at.cmp(&y.at) {
                        std::cmp::Ordering::Less => {
                            i += 1;
                            return Some(x.at);
                        }
                        std::cmp::Ordering::Greater => {
                            j += 1;
                            return Some(y.at);
                        }
                        std::cmp::Ordering::Equal => {
                            i += 1;
                            j += 1;
                            if x != y {
                                return Some(x.at);
                            }
                        }
                    },
                    (Some(x), None) => {
                        i += 1;
                        return Some(x.at);
                    }
                    (None, Some(y)) => {
                        j += 1;
                        return Some(y.at);
                    }
                    (None, None) => return None,
                }
            }
        })
    }

    /// The box `[x0, z0, x1, z1]` of the ground plane round the samples that differ between
    /// this layer and `before`, one cell larger on every side; `None` when they do not differ.
    pub(crate) fn changed_area(&self, before: &SoilLayer, grid: &Grid) -> Option<[f64; 4]> {
        let mut area: Option<[f64; 4]> = None;
        for at in self.changed_samples(before) {
            let (x, z) = (grid.x(at[0] as usize), grid.z(at[1] as usize));
            area = Some(match area {
                None => [x, z, x, z],
                Some([x0, z0, x1, z1]) => [x0.min(x), z0.min(z), x1.max(x), z1.max(z)],
            });
        }
        area.map(|[x0, z0, x1, z1]| {
            let c = grid.cell;
            [x0 - c, z0 - c, x1 + c, z1 + c]
        })
    }

    /// The layer in range: at most [`SOIL_SAMPLES_MAX`] samples, each once and in order, inside
    /// the terrain, cut and fill in range, and a soil that is known wherever soil lies.
    pub(crate) fn validate(
        &self,
        ctx: Ctx,
        at: &str,
        grid: &Grid,
        knows_soil: impl Fn(&str) -> bool,
    ) -> Result<(), WorldError> {
        if self.len() > SOIL_SAMPLES_MAX {
            return Err(ctx.invalid(
                at,
                format!("a list of {} samples", self.len()),
                format!("at most {SOIL_SAMPLES_MAX} samples may be moved"),
            ));
        }
        for (i, s) in self.samples.iter().enumerate() {
            let where_ = format!("{at}.samples[{i}]");
            if i > 0 && self.samples.get(i - 1).is_some_and(|p| p.at >= s.at) {
                return Err(ctx.invalid(
                    format!("{where_}.at"),
                    format!("{:?}", s.at),
                    "samples are listed once each, by column then row",
                ));
            }
            if s.at[0] as usize >= grid.cols || s.at[1] as usize >= grid.rows {
                return Err(ctx.invalid(
                    format!("{where_}.at"),
                    format!("{:?}", s.at),
                    format!(
                        "it must be a height sample of the terrain: [col, row] from [0, 0] to \
                         [{}, {}]",
                        grid.cols.saturating_sub(1),
                        grid.rows.saturating_sub(1)
                    ),
                ));
            }
            ctx.range(
                format!("{where_}.cut_m"),
                s.cut_m,
                0.0,
                SOIL_CUT_MAX_M,
                " metres",
            )?;
            ctx.range(
                format!("{where_}.fill_m"),
                s.fill_m,
                0.0,
                SOIL_FILL_MAX_M,
                " metres",
            )?;
            match &s.soil {
                Some(soil) if s.fill_m <= 0.0 => {
                    return Err(ctx.invalid(
                        format!("{where_}.soil"),
                        soil,
                        "it names the loose soil that lies there, but fill_m is 0; leave it out",
                    ));
                }
                Some(soil) if !knows_soil(soil) => {
                    return Err(ctx.invalid(
                        format!("{where_}.soil"),
                        soil,
                        format!(
                            "it must name a soil the world knows: one of {} or an entry of \
                             the world's soils",
                            Soil::NAMES.join(", ")
                        ),
                    ));
                }
                _ => {}
            }
            if s.is_empty() {
                return Err(ctx.invalid(
                    where_,
                    "neither cut nor fill",
                    "a sample of the soil layer says cut_m or fill_m (above 0); one with \
                     neither is not in the layer",
                ));
            }
        }
        Ok(())
    }
}

/// The shape on the ground a soil command works on.
#[derive(Clone, Debug, PartialEq)]
pub enum Footprint {
    /// A disc of `radius_m` round `center` `[x, z]`.
    Disc {
        /// The centre, metres.
        center: [f64; 2],
        /// The radius, metres.
        radius_m: f64,
        /// How much of the radius eases the edge: 0 (the default) is the full weight up to
        /// the edge; 0.5 is flat to half the radius, then a smoothstep down to nothing.
        falloff: f64,
    },
    /// A box of `size_m` `[x, z]` round `center`, turned by `rotation_deg`.
    Box {
        /// The centre, metres.
        center: [f64; 2],
        /// The sides along the box's own x and z, metres.
        size_m: [f64; 2],
        /// The turn about the centre, degrees, counter-clockwise seen from above.
        rotation_deg: f64,
        /// How much of the half-sides eases the edge, as the disc's.
        falloff: f64,
    },
}

impl Footprint {
    /// The radius (half the longer side of a box).
    pub fn radius(&self) -> f64 {
        match self {
            Footprint::Disc { radius_m, .. } => *radius_m,
            Footprint::Box { size_m, .. } => size_m[0].max(size_m[1]) / 2.0,
        }
    }

    /// The centre `[x, z]`.
    pub fn center(&self) -> [f64; 2] {
        match self {
            Footprint::Disc { center, .. } | Footprint::Box { center, .. } => *center,
        }
    }

    /// The box `[x0, z0, x1, z1]` the shape lies in, on the ground plane.
    pub fn bounds(&self) -> [f64; 4] {
        let [cx, cz] = self.center();
        let reach = self.radius();
        [cx - reach, cz - reach, cx + reach, cz + reach]
    }

    /// The share of the depth a sample at world (`x`, `z`) gets: 1 inside, 0 outside, and
    /// eased over the falloff.
    pub fn weight(&self, x: f64, z: f64) -> f64 {
        match self {
            Footprint::Disc {
                center: [cx, cz],
                radius_m,
                falloff,
            } => {
                let (dx, dz) = (x - cx, z - cz);
                let d = (dx * dx + dz * dz).sqrt();
                // The edge itself is in the shape when nothing eases it (to a nanometre, so a
                // sample a turned box's edge passes exactly is in).
                if *falloff <= 0.0 && d <= *radius_m + EDGE_EPSILON_M {
                    1.0
                } else {
                    brush_weight(d, *radius_m, *falloff)
                }
            }
            Footprint::Box {
                center: [cx, cz],
                size_m,
                rotation_deg,
                falloff,
            } => {
                let (dx, dz) = (x - cx, z - cz);
                // The sample in the box's own axes.
                let rad = deg_to_rad(*rotation_deg);
                let (sin, cos) = rad.psin_cos();
                let (u, v) = (dx * cos - dz * sin, dx * sin + dz * cos);
                let axis = |a: f64, side: f64| -> f64 {
                    let half = side / 2.0;
                    let inner = half * (1.0 - falloff.clamp(0.0, 1.0));
                    let d = a.abs();
                    if d > half + EDGE_EPSILON_M {
                        0.0
                    } else if inner <= 0.0 || d <= inner + EDGE_EPSILON_M {
                        1.0
                    } else {
                        1.0 - smoothstep((d - inner) / (half - inner))
                    }
                };
                axis(u, size_m[0]).min(axis(v, size_m[1]))
            }
        }
    }

    /// The shape's numbers in range. `ctx` names the fields (`radius_m`, `at`, ...), as a
    /// command gives them.
    pub(crate) fn validate(&self, ctx: Ctx, at: impl Fn(&str) -> String) -> Result<(), WorldError> {
        let [cx, cz] = self.center();
        ctx.finite(at("at[0]"), cx)?;
        ctx.finite(at("at[1]"), cz)?;
        match self {
            Footprint::Disc {
                radius_m, falloff, ..
            } => {
                ctx.range(
                    at("radius_m"),
                    *radius_m,
                    SOIL_RADIUS_MIN_M,
                    1.0e6,
                    " metres",
                )?;
                ctx.range(at("falloff"), *falloff, 0.0, 1.0, "")?;
            }
            Footprint::Box {
                size_m,
                rotation_deg,
                falloff,
                ..
            } => {
                for (axis, side) in ["x", "z"].into_iter().zip(size_m) {
                    ctx.range(
                        at(&format!("box_m[{axis}]")),
                        *side,
                        2.0 * SOIL_RADIUS_MIN_M,
                        2.0e6,
                        " metres",
                    )?;
                }
                ctx.finite(at("rotation_deg"), *rotation_deg)?;
                ctx.range(at("falloff"), *falloff, 0.0, 1.0, "")?;
            }
        }
        Ok(())
    }
}

/// How far beyond an uneased edge a sample may lie and still be in the shape: a turned box's
/// edge passes a sample to within this.
const EDGE_EPSILON_M: f64 = 1e-9;

fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much a take takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Amount {
    /// The depth at the centre, metres, the same over the whole shape where `falloff` is 0.
    Depth(f64),
    /// The volume, cubic metres: the depth follows from it over the samples of the shape.
    Volume(f64),
}

impl Amount {
    /// The depth, where it is one; `None` for a volume.
    pub fn depth(self) -> Option<f64> {
        match self {
            Amount::Depth(d) => Some(d),
            Amount::Volume(_) => None,
        }
    }

    /// The volume, where it is one; `None` for a depth.
    pub fn volume(self) -> Option<f64> {
        match self {
            Amount::Depth(_) => None,
            Amount::Volume(v) => Some(v),
        }
    }
}

/// What a take took ([`World::soil_take`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    /// The volume taken, cubic metres: what the layer lost.
    pub volume_m3: f64,
    /// What it weighed, kilograms: each soil's volume times its density.
    pub mass_kg: f64,
    /// The soil the most was taken of, by volume (the first by name on a tie).
    pub soil: String,
    /// The volume taken of each soil, by name.
    pub by_soil: Vec<(String, f64)>,
    /// How many samples the take moved.
    pub samples: usize,
}

/// What a put set down ([`World::soil_put`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    /// The volume set down, cubic metres: what the layer gained.
    pub volume_m3: f64,
    /// What it weighs, kilograms.
    pub mass_kg: f64,
    /// The highest point of the heap above the ground it lies on, metres.
    pub apex_m: f64,
    /// How many samples the put moved.
    pub samples: usize,
}

/// A sample of the shape a command works on, with what the ground gives there.
struct Node {
    at: [u32; 2],
    area: f64,
    weight: f64,
    cut: f64,
    fill: f64,
    soil: Option<String>,
}

/// The samples of `footprint` that are in the terrain, with the layer's state at them.
fn nodes(layer: &SoilLayer, grid: &Grid, footprint: &Footprint) -> Vec<Node> {
    let mut nodes = Vec::new();
    let Some(rect) = grid.rect_of(footprint.bounds()) else {
        return nodes;
    };
    for r in rect.r0..=rect.r1 {
        for c in rect.c0..=rect.c1 {
            let weight = footprint.weight(grid.x(c), grid.z(r));
            if !weight.is_finite() || weight <= 0.0 {
                continue;
            }
            let sample = layer.get([c as u32, r as u32]);
            nodes.push(Node {
                at: [c as u32, r as u32],
                area: SoilLayer::node_area(grid, c, r),
                weight,
                cut: sample.map_or(0.0, |s| s.cut_m),
                fill: sample.map_or(0.0, |s| s.fill_m),
                soil: sample.and_then(|s| s.soil.clone()),
            });
        }
    }
    nodes
}

/// The samples of the shape: an error naming `at` when no sample of the terrain lies in it,
/// and naming `shape_field` (`radius_m`, `box_m`) when they would pass the layer's cap.
fn nodes_in(
    layer: &SoilLayer,
    grid: &Grid,
    footprint: &Footprint,
    shape_field: &str,
    ctx: Ctx,
) -> Result<Vec<Node>, WorldError> {
    let nodes = nodes(layer, grid, footprint);
    if nodes.is_empty() {
        let [cx, cz] = footprint.center();
        let [x0, z0] = grid.min;
        let (x1, z1) = (
            x0 + grid.cell * grid.cols.saturating_sub(1) as f64,
            z0 + grid.cell * grid.rows.saturating_sub(1) as f64,
        );
        return Err(ctx.invalid(
            "at",
            format!("[{cx}, {cz}]"),
            format!(
                "no height sample of the terrain lies within the shape round it; the terrain \
                 spans x {x0} to {x1} and z {z0} to {z1}, with samples {cell} m apart",
                cell = grid.cell
            ),
        ));
    }
    let new = nodes.iter().filter(|n| layer.get(n.at).is_none()).count();
    if layer.len().saturating_add(new) > SOIL_SAMPLES_MAX {
        return Err(ctx.invalid(
            shape_field,
            format!("a shape of {} samples", nodes.len()),
            format!(
                "the soil layer keeps at most {SOIL_SAMPLES_MAX} samples and holds {}; this \
                 shape adds {new}: take a smaller shape, or a terrain with larger cells",
                layer.len()
            ),
        ));
    }
    Ok(nodes)
}

/// The names in `known` the world's table adds to the engine's, as a sentence.
pub(crate) fn known_list(known: &BTreeMap<String, SoilEntry>) -> String {
    let own: Vec<&str> = known
        .iter()
        .filter(|(name, _)| Soil::named(name).is_none())
        .map(|(name, _)| name.as_str())
        .collect();
    if own.is_empty() {
        String::new()
    } else {
        format!(" (this world adds {})", own.join(", "))
    }
}

/// The name with the greatest volume; the first by name on a tie.
fn dominant(by_soil: &BTreeMap<String, f64>) -> String {
    by_soil
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map_or_else(|| "earth".to_owned(), |(name, _)| name.clone())
}

impl World {
    /// The soil the world knows by `name`: its entry over the engine's; `None` for a name
    /// neither knows.
    pub fn soil(&self, name: &str) -> Option<Soil> {
        match (self.soils.get(name), Soil::named(name)) {
            (Some(e), Some(base)) => Some(e.over(base)),
            (Some(e), None) => Some(e.over(Soil::EARTH)),
            (None, Some(base)) => Some(base),
            (None, None) => None,
        }
    }

    /// Whether a soil of that name is known to the world.
    pub fn knows_soil(&self, name: &str) -> bool {
        self.soils.contains_key(name) || Soil::named(name).is_some()
    }

    /// The terrain layer a known soil wears; `None` for a soil that is not known or names
    /// none.
    pub fn soil_wearing(&self, name: &str) -> Option<&str> {
        match (self.soils.get(name), Soil::named(name)) {
            (Some(e), Some(_)) => e.layer.as_deref().or(Soil::layer_of(name)),
            (Some(e), None) => e.layer.as_deref(),
            (None, Some(_)) => Soil::layer_of(name),
            (None, None) => None,
        }
    }

    /// The soil of the ground where `layer` of the terrain is painted: the first by name
    /// among the world's own entries, then the engine's in their order; `None` where no soil
    /// names the layer (the ground is `earth` there).
    pub fn soil_of_layer(&self, layer: &str) -> Option<&str> {
        self.soils
            .iter()
            .find(|(_, e)| e.layer.as_deref() == Some(layer))
            .map(|(name, _)| name.as_str())
            .or_else(|| {
                Soil::NAMES
                    .into_iter()
                    .filter(|n| !self.soils.contains_key(*n))
                    .find(|n| Soil::layer_of(n) == Some(layer))
            })
    }

    /// The terrain's painted layers.
    fn terrain_layers(&self) -> &[TerrainLayer] {
        self.terrain.as_ref().map_or(&[], |t| &t.layers)
    }

    /// The soil of the firm ground at sample (`col`, `row`) of `firm`, the ground before the
    /// soil layer: that of the painted layer covering most there, `earth` where no soil
    /// names it or the field has no layers.
    pub fn ground_soil(&self, firm: &HeightField, col: usize, row: usize) -> &str {
        if firm.sample(col, row).is_none() {
            return "earth";
        }
        let [mx, mz] = firm.min();
        let x = mx + firm.cell_m() * col as f64;
        let z = mz + firm.cell_m() * row as f64;
        firm.top_layer_at(x, z)
            .and_then(|i| self.terrain_layers().get(i))
            .and_then(|l| self.soil_of_layer(&l.name))
            .unwrap_or("earth")
    }

    /// The cut out of the firm ground and the loose soil lying on it over the whole layer,
    /// cubic metres; (0, 0) without a terrain or a layer.
    pub fn soil_volumes(&self) -> Result<(f64, f64), WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok((0.0, 0.0));
        };
        let grid = terrain.grid()?;
        Ok(self.soil.as_ref().map_or((0.0, 0.0), |s| s.volumes(&grid)))
    }

    /// The tiles `[x, z]` over the moved samples, with the ring round them, in order; empty
    /// without a terrain or a layer.
    pub fn soil_tiles(&self) -> Result<Vec<[usize; 2]>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(Vec::new());
        };
        let grid = terrain.grid()?;
        Ok(self
            .soil
            .as_ref()
            .map_or_else(Vec::new, |s| s.tiles(&grid).into_iter().collect()))
    }

    /// The samples of the layer whose ground differs from `before`'s, as a box of the ground
    /// plane one cell larger on every side; `None` when nothing differs, and for a world
    /// without a terrain. What a navigation mesh marks dirty.
    pub fn soil_changed_area(&self, before: &World) -> Result<Option<[f64; 4]>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        let grid = terrain.grid()?;
        let empty = SoilLayer::default();
        let now = self.soil.as_ref().unwrap_or(&empty);
        let old = before.soil.as_ref().unwrap_or(&empty);
        Ok(now.changed_area(old, &grid))
    }

    /// Takes soil out of the ground under `footprint`: `amount` says how much, as a depth or
    /// as a volume. Each sample of the shape gives the loose soil lying there first, then is
    /// cut into the firm ground; the soil of the firm ground is that of the painted layer
    /// covering most at the sample in `firm`, the ground before the soil layer (`None`: the
    /// ground is `earth`). The layer is changed and what was taken is given back, soil by
    /// soil. An error names the parameter when the ground cannot give what is asked, when the
    /// shape holds no sample, or when the layer would pass [`SOIL_SAMPLES_MAX`].
    pub fn soil_take(
        &mut self,
        footprint: &Footprint,
        amount: Amount,
        firm: Option<&HeightField>,
    ) -> Result<Take, WorldError> {
        let ctx = Ctx::WORLD;
        footprint.validate(ctx, |f| f.to_owned())?;
        let shape_field = shape_field(footprint);
        match amount {
            Amount::Depth(d) if !(d.is_finite() && d > 0.0 && d <= SOIL_CUT_MAX_M) => {
                return Err(ctx.invalid(
                    "depth_m",
                    d,
                    format!(
                        "it must be a finite number above 0 and at most {SOIL_CUT_MAX_M} \
                         (a sample is cut no deeper)"
                    ),
                ));
            }
            Amount::Volume(v) if !(v.is_finite() && v > 0.0 && v <= SOIL_VOLUME_MAX_M3) => {
                return Err(ctx.invalid(
                    "volume_m3",
                    v,
                    format!("it must be a finite number above 0 and at most {SOIL_VOLUME_MAX_M3}"),
                ));
            }
            _ => {}
        }
        let Some(terrain) = &self.terrain else {
            return Err(no_terrain(ctx));
        };
        let grid = terrain.grid()?;
        let mut layer = self.soil.take().unwrap_or_default();
        let result = take(
            &mut layer,
            &grid,
            footprint,
            amount,
            firm,
            self,
            shape_field,
        );
        self.soil = (!layer.is_empty()).then_some(layer);
        result
    }

    /// Sets `volume_m3` of loose `soil` down on the ground under `footprint`, spread over
    /// the samples of the shape by area; `soil` must be a soil the world knows. An error
    /// names the parameter when the heap would stand higher than [`SOIL_FILL_MAX_M`] at a
    /// sample, when the shape holds no sample, or when the layer would pass
    /// [`SOIL_SAMPLES_MAX`].
    pub fn soil_put(
        &mut self,
        footprint: &Footprint,
        volume_m3: f64,
        soil: &str,
    ) -> Result<Put, WorldError> {
        let ctx = Ctx::WORLD;
        footprint.validate(ctx, |f| f.to_owned())?;
        if !self.knows_soil(soil) {
            return Err(ctx.invalid(
                "soil",
                soil,
                format!(
                    "it must name a soil the world knows: one of {} or an entry of the \
                     world's soils{}",
                    Soil::NAMES.join(", "),
                    known_list(&self.soils)
                ),
            ));
        }
        if !(volume_m3.is_finite() && volume_m3 > 0.0 && volume_m3 <= SOIL_VOLUME_MAX_M3) {
            return Err(ctx.invalid(
                "volume_m3",
                volume_m3,
                format!("it must be a finite number above 0 and at most {SOIL_VOLUME_MAX_M3}"),
            ));
        }
        let Some(terrain) = &self.terrain else {
            return Err(no_terrain(ctx));
        };
        let grid = terrain.grid()?;
        let mut layer = self.soil.take().unwrap_or_default();
        let density = self
            .soil(soil)
            .map_or(Soil::EARTH.density_kg_m3, |s| s.density_kg_m3);
        let result = put(
            &mut layer,
            &grid,
            footprint,
            volume_m3,
            soil,
            density,
            shape_field(footprint),
        );
        self.soil = (!layer.is_empty()).then_some(layer);
        result
    }

    /// Sets `volume_m3` of loose `soil` down as the cone of `radius_m` round `centre`
    /// `[x, z]`, on the ground's plane: deepest at the centre and nothing at the radius, its
    /// share of the depth by the share of the radius, over the samples the disc holds, by
    /// area. A load poured at a point lands so (`docs/design/soil.md`, *Bodies that carry*):
    /// each tick's share of a heap is laid as that share of the whole heap's cone, whose
    /// radius is the foot a cone of the whole at the soil's angle of repose has, so the heap
    /// grows as that cone and stands at its angle; the slump pass stays the one authority on
    /// slopes. `soil` must be a soil the world knows. An error names the parameter when the
    /// cone would stand higher than [`SOIL_FILL_MAX_M`] at a sample, when the disc holds no
    /// sample, or when the layer would pass [`SOIL_SAMPLES_MAX`].
    pub fn soil_pour_heap(
        &mut self,
        centre: [f64; 2],
        radius_m: f64,
        volume_m3: f64,
        soil: &str,
    ) -> Result<Put, WorldError> {
        let ctx = Ctx::WORLD;
        let footprint = Footprint::Disc {
            center: centre,
            radius_m,
            falloff: 0.0,
        };
        footprint.validate(ctx, |f| f.to_owned())?;
        if !self.knows_soil(soil) {
            return Err(ctx.invalid(
                "soil",
                soil,
                format!(
                    "it must name a soil the world knows: one of {} or an entry of the \
                     world's soils{}",
                    Soil::NAMES.join(", "),
                    known_list(&self.soils)
                ),
            ));
        }
        if !(volume_m3.is_finite() && volume_m3 > 0.0 && volume_m3 <= SOIL_VOLUME_MAX_M3) {
            return Err(ctx.invalid(
                "volume_m3",
                volume_m3,
                format!("it must be a finite number above 0 and at most {SOIL_VOLUME_MAX_M3}"),
            ));
        }
        let Some(terrain) = &self.terrain else {
            return Err(no_terrain(ctx));
        };
        let grid = terrain.grid()?;
        let mut layer = self.soil.take().unwrap_or_default();
        let density = self
            .soil(soil)
            .map_or(Soil::EARTH.density_kg_m3, |s| s.density_kg_m3);
        let result = pour_heap(&mut layer, &grid, &footprint, volume_m3, soil, density);
        self.soil = (!layer.is_empty()).then_some(layer);
        result
    }

    /// Lowers the ground of the samples `ways` names to the height each gives, a tool's way
    /// (`docs/design/soil.md`, *Tools*): the ground as it stands at a sample is `firm`, the
    /// ground before the soil layer, plus what the layer has it rise, and it is brought down
    /// to at most its way, taking the loose soil lying there first and then cutting into the
    /// firm ground, as [`Self::soil_take`] does, the soil of the firm ground being that of the
    /// painted layer covering most at the sample. A sample whose ground stands below its way
    /// already, or that is not in the terrain, is left alone: loose soil is never added. The
    /// layer is changed and what was taken is given back, soil by soil, by the layer's own
    /// measure. An error when there is no terrain, when `firm` is a field of another grid, or
    /// when the layer would pass [`SOIL_SAMPLES_MAX`].
    pub fn soil_lower(
        &mut self,
        firm: &HeightField,
        ways: &BTreeMap<[u32; 2], f64>,
    ) -> Result<Take, WorldError> {
        let ctx = Ctx::WORLD;
        let Some(terrain) = &self.terrain else {
            return Err(no_terrain(ctx));
        };
        let grid = terrain.grid()?;
        if firm.cols() != grid.cols || firm.rows() != grid.rows {
            return Err(ctx.invalid(
                "firm",
                format!("{} x {} samples", firm.cols(), firm.rows()),
                format!(
                    "the ground before the soil layer must be of the terrain's own grid, {} x {} \
                     samples",
                    grid.cols, grid.rows
                ),
            ));
        }
        let mut layer = self.soil.take().unwrap_or_default();
        let mut by_soil: BTreeMap<String, f64> = BTreeMap::new();
        let mut volume = 0.0;
        let mut samples = 0usize;
        let mut new = 0usize;
        for (&at, &way) in ways {
            let (col, row) = (at[0] as usize, at[1] as usize);
            if col >= grid.cols || row >= grid.rows {
                continue;
            }
            let Some(base) = firm.sample(col, row) else {
                continue;
            };
            let sample = layer.get(at);
            let cut = sample.map_or(0.0, |s| s.cut_m);
            let fill = sample.map_or(0.0, |s| s.fill_m);
            let soil = sample.and_then(|s| s.soil.clone());
            let stands = f64::from(base) + fill - cut;
            let depth = stands - way;
            if !depth.is_finite() || depth <= 0.0 {
                continue;
            }
            if sample.is_none() {
                new += 1;
                let held = layer.len();
                if held + new > SOIL_SAMPLES_MAX {
                    self.soil = (!layer.is_empty()).then_some(layer);
                    return Err(ctx.invalid(
                        "edge",
                        format!("a way over {} samples", ways.len()),
                        format!(
                            "the soil layer keeps at most {SOIL_SAMPLES_MAX} samples and holds {held}; \
                             this way adds {new}: a smaller edge, or a terrain with larger cells"
                        ),
                    ));
                }
            }
            let area = SoilLayer::node_area(&grid, col, row);
            let from_fill = depth.min(fill);
            let from_cut = (depth - from_fill).min(SOIL_CUT_MAX_M - cut);
            if from_fill > 0.0 {
                let soil = soil.as_deref().unwrap_or("earth");
                *by_soil.entry(soil.to_owned()).or_default() += area * from_fill;
            }
            if from_cut > 0.0 {
                let base = self.ground_soil(firm, col, row);
                *by_soil.entry(base.to_owned()).or_default() += area * from_cut;
            }
            layer.put(SoilSample::new(
                at,
                cut + from_cut,
                fill - from_fill,
                soil.as_deref(),
            ));
            volume += area * (from_fill + from_cut);
            samples += 1;
        }
        self.soil = (!layer.is_empty()).then_some(layer);
        let mass_kg = by_soil
            .iter()
            .map(|(soil, v)| self.soil(soil).map_or(0.0, |s| s.mass_kg(*v)))
            .sum();
        Ok(Take {
            volume_m3: volume,
            mass_kg,
            soil: dominant(&by_soil),
            by_soil: by_soil.into_iter().collect(),
            samples,
        })
    }

    /// The `soils` table: at most [`MAX_SOILS`], every name a plain name, every number in
    /// range, and whole for a name the engine does not know.
    pub(crate) fn check_soils(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.soils.len() > MAX_SOILS {
            return Err(ctx.invalid(
                "soils",
                format!("a table of {}", self.soils.len()),
                format!("a world defines at most {MAX_SOILS} soils"),
            ));
        }
        for (name, entry) in &self.soils {
            if !is_material_name(name) {
                return Err(ctx.invalid(
                    "soils",
                    name,
                    format!(
                        "a soil's name is 1 to {MAX_MATERIAL_NAME_CHARS} ASCII letters, digits, \
                         `-` and `_`, such as \"ballast\""
                    ),
                ));
            }
            entry.validate(ctx, &format!("soils.{name}"), name, self.terrain.as_ref())?;
        }
        Ok(())
    }

    /// The soil layer in range (see [`SoilLayer::validate`]); an error without a terrain.
    pub(crate) fn check_soil(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        let Some(soil) = &self.soil else {
            return Ok(());
        };
        let Some(terrain) = &self.terrain else {
            return Err(ctx.invalid(
                "soil",
                "a soil layer",
                "the world has no terrain to move: add one with terrain.set, or leave \
                 soil out",
            ));
        };
        let grid = terrain.grid()?;
        soil.validate(ctx, "soil", &grid, |name| self.knows_soil(name))
    }
}

fn no_terrain(ctx: Ctx) -> WorldError {
    ctx.invalid(
        "at",
        "the ground",
        "the world has no terrain to move: add one with terrain.set first",
    )
}

/// The parameter that sizes the shape, for an error.
fn shape_field(footprint: &Footprint) -> &'static str {
    match footprint {
        Footprint::Disc { .. } => "radius_m",
        Footprint::Box { .. } => "box_m",
    }
}

/// [`World::soil_take`] over `layer`; `world` knows the soils and the terrain's layers.
fn take(
    layer: &mut SoilLayer,
    grid: &Grid,
    footprint: &Footprint,
    amount: Amount,
    firm: Option<&HeightField>,
    world: &World,
    shape_field: &str,
) -> Result<Take, WorldError> {
    let ctx = Ctx::WORLD;
    let nodes = nodes_in(layer, grid, footprint, shape_field, ctx)?;
    let area: f64 = nodes.iter().map(|n| n.area * n.weight).sum();
    // The depth over the shape, and the most every sample gives.
    let depth = match amount {
        Amount::Depth(d) => d,
        Amount::Volume(v) => v / area,
    };
    let depth_max = nodes
        .iter()
        .map(|n| (n.fill + (SOIL_CUT_MAX_M - n.cut)) / n.weight)
        .fold(f64::INFINITY, f64::min);
    if depth > depth_max {
        let gives = depth_max * area;
        return Err(match amount {
            Amount::Depth(d) => ctx.invalid(
                "depth_m",
                d,
                format!(
                    "the ground under the shape gives at most {depth_max} m at every sample \
                     (the loose soil on it and {SOIL_CUT_MAX_M} m of firm ground below); use \
                     depth_m {depth_max} or less, or a smaller shape"
                ),
            ),
            Amount::Volume(v) => ctx.invalid(
                "volume_m3",
                v,
                format!(
                    "the ground under the shape holds {gives} m3 at most (the loose soil on it \
                     and {SOIL_CUT_MAX_M} m of firm ground below); use volume_m3 {gives} or \
                     less, or a smaller shape"
                ),
            ),
        });
    }
    let mut by_soil: BTreeMap<String, f64> = BTreeMap::new();
    let mut volume = 0.0;
    let samples = nodes.len();
    for n in nodes {
        let want = depth * n.weight;
        let from_fill = want.min(n.fill);
        let from_cut = want - from_fill;
        if from_fill > 0.0 {
            let soil = n.soil.as_deref().unwrap_or("earth");
            *by_soil.entry(soil.to_owned()).or_default() += n.area * from_fill;
        }
        if from_cut > 0.0 {
            let base = match firm {
                Some(f) => world.ground_soil(f, n.at[0] as usize, n.at[1] as usize),
                None => "earth",
            };
            *by_soil.entry(base.to_owned()).or_default() += n.area * from_cut;
        }
        layer.put(SoilSample::new(
            n.at,
            n.cut + from_cut,
            n.fill - from_fill,
            n.soil.as_deref(),
        ));
        volume += n.area * want;
    }
    let mass_kg = by_soil
        .iter()
        .map(|(soil, v)| world.soil(soil).map_or(0.0, |s| s.mass_kg(*v)))
        .sum();
    Ok(Take {
        volume_m3: volume,
        mass_kg,
        soil: dominant(&by_soil),
        by_soil: by_soil.into_iter().collect(),
        samples,
    })
}

/// [`World::soil_pour_heap`] over `layer`: as [`put`], with the weight of a sample its share
/// of the radius left: 1 at the centre, 0 at the edge, so the depth is the cone's.
fn pour_heap(
    layer: &mut SoilLayer,
    grid: &Grid,
    footprint: &Footprint,
    volume_m3: f64,
    soil: &str,
    density_kg_m3: f64,
) -> Result<Put, WorldError> {
    let ctx = Ctx::WORLD;
    let [cx, cz] = footprint.center();
    let radius = footprint.radius();
    let mut nodes = nodes_in(layer, grid, footprint, "radius_m", ctx)?;
    for n in &mut nodes {
        let (dx, dz) = (grid.x(n.at[0] as usize) - cx, grid.z(n.at[1] as usize) - cz);
        n.weight *= (1.0 - (dx * dx + dz * dz).sqrt() / radius).max(0.0);
    }
    nodes.retain(|n| n.weight > 0.0);
    let area: f64 = nodes.iter().map(|n| n.area * n.weight).sum();
    if !(area > 0.0 && area.is_finite()) {
        return Err(ctx.invalid(
            "at",
            format!("[{cx}, {cz}]"),
            "the centre of the heap over a sample of the terrain",
        ));
    }
    let depth = volume_m3 / area;
    let depth_max = nodes
        .iter()
        .map(|n| (SOIL_FILL_MAX_M - n.fill) / n.weight)
        .fold(f64::INFINITY, f64::min);
    if depth > depth_max {
        let holds = depth_max * area;
        return Err(ctx.invalid(
            "volume_m3",
            volume_m3,
            format!(
                "a heap of that volume would stand {depth} m deep at a sample, and at most \
                 {SOIL_FILL_MAX_M} m of loose soil lies on one; the ground under the shape \
                 holds {holds} m3 more: spread it wider (spread_m or box_m), or set down less"
            ),
        ));
    }
    let mut volume = 0.0;
    let mut apex = 0.0f64;
    let samples = nodes.len();
    for n in nodes {
        let added = depth * n.weight;
        let fill = n.fill + added;
        // The soil the sample keeps: what lay there while it is the most, else what came.
        let kept = match &n.soil {
            Some(s) if n.fill >= added => Some(s.clone()),
            _ => Some(soil.to_owned()),
        };
        layer.put(SoilSample::new(n.at, n.cut, fill, kept.as_deref()));
        volume += n.area * added;
        apex = apex.max(fill);
    }
    Ok(Put {
        volume_m3: volume,
        mass_kg: volume * density_kg_m3,
        apex_m: apex,
        samples,
    })
}

/// [`World::soil_put`] over `layer`.
fn put(
    layer: &mut SoilLayer,
    grid: &Grid,
    footprint: &Footprint,
    volume_m3: f64,
    soil: &str,
    density_kg_m3: f64,
    shape_field: &str,
) -> Result<Put, WorldError> {
    let ctx = Ctx::WORLD;
    let nodes = nodes_in(layer, grid, footprint, shape_field, ctx)?;
    let area: f64 = nodes.iter().map(|n| n.area * n.weight).sum();
    let depth = volume_m3 / area;
    let depth_max = nodes
        .iter()
        .map(|n| (SOIL_FILL_MAX_M - n.fill) / n.weight)
        .fold(f64::INFINITY, f64::min);
    if depth > depth_max {
        let holds = depth_max * area;
        return Err(ctx.invalid(
            "volume_m3",
            volume_m3,
            format!(
                "a heap of that volume would stand {depth} m deep at a sample, and at most \
                 {SOIL_FILL_MAX_M} m of loose soil lies on one; the ground under the shape \
                 holds {holds} m3 more: spread it wider (spread_m or box_m), or set down less"
            ),
        ));
    }
    let mut volume = 0.0;
    let mut apex = 0.0f64;
    let samples = nodes.len();
    for n in nodes {
        let added = depth * n.weight;
        let fill = n.fill + added;
        // The soil the sample keeps: what lay there while it is the most, else what came.
        let kept = match &n.soil {
            Some(s) if n.fill >= added => Some(s.clone()),
            _ => Some(soil.to_owned()),
        };
        layer.put(SoilSample::new(n.at, n.cut, fill, kept.as_deref()));
        volume += n.area * added;
        apex = apex.max(fill);
    }
    Ok(Put {
        volume_m3: volume,
        mass_kg: volume * density_kg_m3,
        apex_m: apex,
        samples,
    })
}
