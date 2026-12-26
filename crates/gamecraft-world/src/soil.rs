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
//!
//! Where a wheel packed the loose soil, a sample says how thick the compacted part is
//! ([`SoilSample::packed_m`]): it lies lower and denser, its mass the same
//! ([`compact_soil`]), keeping the share of its volume its soil keeps
//! ([`Soil::packed_volume_share`]; the engine's soils keep
//! [`SOIL_PACKED_VOLUME_SHARE`], and a world's soil says its own).

use crate::World;
use crate::effect::{Effect, Place};
use crate::error::{Ctx, Field, WorldError};
use crate::limits::{
    MAX_MATERIAL_NAME_CHARS, MAX_SOILS, SOIL_CUT_MAX_M, SOIL_CUT_RESISTANCE_MAX_MPA,
    SOIL_CUT_RESISTANCE_MIN_MPA, SOIL_DENSITY_MAX_KG_M3, SOIL_DENSITY_MIN_KG_M3, SOIL_FILL_MAX_M,
    SOIL_LOOSE_DEPTH_M, SOIL_LOOSE_FADE_M, SOIL_PACKED_SHARE_MAX, SOIL_PACKED_SHARE_MIN,
    SOIL_PACKED_VOLUME_SHARE, SOIL_RADIUS_MIN_M, SOIL_REPOSE_MAX_DEG, SOIL_REPOSE_MIN_DEG,
    SOIL_SAMPLES_MAX, SOIL_VOLUME_MAX_M3,
};
use crate::material::is_material_name;
use crate::sculpt::{Grid, Rect, TerrainLayer, brush_weight};
use crate::surface::{SoftGround, SoftGroundEntry};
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
    /// How soft the soil is where it lies loose, as a heap or as tipped spoil: the constants
    /// a wheel's sinkage reads on soft ground, the `soft` of a surface's own names and units
    /// ([`SoftGround`]). Where this soil lies deep enough under a wheel, this is what it finds
    /// (`LooseSoil`, `docs/design/soil.md`, *Loose soil under a wheel*).
    pub soft: SoftGround,
    /// The share of its volume this soil keeps where a wheel compacted it: the rest is the
    /// settlement, so a compacted sample lies lower and is denser in the same proportion
    /// (`compact_soil`, `docs/design/soil.md`, *Compaction by wheels*). Above
    /// [`SOIL_PACKED_SHARE_MIN`] and at most [`SOIL_PACKED_SHARE_MAX`]: 1, a soil that does
    /// not settle under a wheel.
    pub packed_volume_share: f64,
}

impl Soil {
    /// The soil of ground no other soil names. Loose, it is the loam the engine's mud is
    /// (`SoftGround::MUD`, Wong's sandy loam at 15 % moisture): the softest state of a loam
    /// in which a loaded truck still crosses a heap of it, sinking visibly. The table has no
    /// looser state of the same soil; its drier rows (11 %) let a heap of it stop a loaded
    /// truck in this model, and its wetter ones are `deep_mud`'s and the clays' part
    /// (`docs/design/soil.md`, *Loose soil under a wheel*).
    pub const EARTH: Soil = Soil {
        density_kg_m3: 1500.0,
        repose_deg: 35.0,
        cut_resistance_mpa: 2.0,
        soft: SoftGround::MUD,
        packed_volume_share: SOIL_PACKED_VOLUME_SHARE,
    };
    /// Rich in organic matter: lighter, and it heaps a little steeper. Loose, it is the
    /// tilled loam of the engine's ploughed field: Wong's sandy loam at 23 % moisture.
    pub const TOPSOIL: Soil = Soil {
        density_kg_m3: 1200.0,
        repose_deg: 40.0,
        cut_resistance_mpa: 1.0,
        soft: SoftGround::PLOUGHED_FIELD,
        packed_volume_share: SOIL_PACKED_VOLUME_SHARE,
    };
    /// Dry sand (Wikipedia, *Angle of repose*: 34 degrees for dry sand). Loose, it is the
    /// table's dry sand, as the engine's sand surface is.
    pub const SAND: Soil = Soil {
        density_kg_m3: 1600.0,
        repose_deg: 34.0,
        cut_resistance_mpa: 2.5,
        soft: SoftGround::SAND,
        packed_volume_share: SOIL_PACKED_VOLUME_SHARE,
    };
    /// Crushed stone (45 degrees). Loose, it is an estimate: no row of the table is a gravel.
    /// None of it holds together (no cohesion) and its angle of shear is its angle of repose,
    /// 45 degrees; its exponent is dry sand's, a granular material's; its frictional modulus
    /// is chosen that the default car's tyre sinks a centimetre and a half into it, as on a
    /// ploughed field (a loaded truck's four).
    pub const GRAVEL: Soil = Soil {
        density_kg_m3: 1700.0,
        repose_deg: 45.0,
        cut_resistance_mpa: 5.0,
        soft: SoftGround {
            n: 1.1,
            k_c_pa: 0.0,
            k_phi_pa: 21.0e6,
            cohesion_pa: 0.0,
            friction_angle_deg: 45.0,
            ..SoftGround::MUD
        },
        packed_volume_share: SOIL_PACKED_VOLUME_SHARE,
    };
    /// Dry clay: a low angle, hard to cut. Loose, it is a stiff plastic clay as a pit brings
    /// it up, Wong's clayey soil at 38 % moisture: a wheel finds little grip in it, and it
    /// bogs a truck down.
    pub const CLAY: Soil = Soil {
        density_kg_m3: 1500.0,
        repose_deg: 32.0,
        cut_resistance_mpa: 4.0,
        soft: SoftGround {
            n: 0.5,
            k_c_pa: 13.19e3,
            k_phi_pa: 692.15e3,
            cohesion_pa: 4.14e3,
            friction_angle_deg: 13.0,
            ..SoftGround::MUD
        },
        packed_volume_share: SOIL_PACKED_VOLUME_SHARE,
    };
    /// Settled snow: light, and 38 degrees. A heap of it is fresh snow, unpacked by traffic:
    /// the table's first snow row, in which a car tyre sinks 40 cm (the engine's snow surface
    /// is a road of it, packed).
    pub const SNOW: Soil = Soil {
        density_kg_m3: 300.0,
        repose_deg: 38.0,
        cut_resistance_mpa: 0.3,
        soft: SoftGround {
            n: 1.6,
            k_c_pa: 4.37e3,
            k_phi_pa: 196.72e3,
            cohesion_pa: 1.03e3,
            friction_angle_deg: 19.7,
            recovery_mps: 0.001,
            ..SoftGround::MUD
        },
        packed_volume_share: SOIL_PACKED_VOLUME_SHARE,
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
        self.soft.validate(ctx, &format!("{at}.soft"))?;
        check_packed_share(
            ctx,
            format!("{at}.packed_volume_share"),
            self.packed_volume_share,
        )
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
    /// How soft the soil is where it lies loose: what it changes of [`SoftGround`]'s numbers
    /// ([`Soil::soft`]). Left out: the engine's soil's own, `earth`'s for a soil the engine
    /// does not know. A block that says nothing is not written.
    #[serde(skip_serializing_if = "SoftGroundEntry::is_empty")]
    pub soft: SoftGroundEntry,
    /// The share of its volume this soil keeps where a wheel compacted it
    /// ([`Soil::packed_volume_share`]), above [`SOIL_PACKED_SHARE_MIN`] and at most
    /// [`SOIL_PACKED_SHARE_MAX`]. Left out: the engine's soil's own, `earth`'s for a soil
    /// the engine does not know.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packed_volume_share: Option<f64>,
    /// How this soil looks as it falls from a tool, and the dust it raises where it lands
    /// (`docs/design/effects.md`, *Falling soil*): an effect as a material's, `"none"` for
    /// nothing. Left out: the engine's, in the colour of the ground the soil is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub falls: Option<Effect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dust: Option<Effect>,
}

/// The linear albedo of bare earth: what a soil looks like in a world whose ground is not
/// painted.
pub const EARTH_COLOR: [f64; 3] = [0.20, 0.15, 0.095];

impl SoilEntry {
    /// The entry that says every number of `soil`, and the layer the engine's soil wears.
    pub fn of(soil: Soil) -> SoilEntry {
        SoilEntry {
            density_kg_m3: Some(soil.density_kg_m3),
            repose_deg: Some(soil.repose_deg),
            cut_resistance_mpa: Some(soil.cut_resistance_mpa),
            layer: None,
            soft: SoftGroundEntry::of(soil.soft),
            packed_volume_share: Some(soil.packed_volume_share),
            falls: None,
            dust: None,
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
            soft: self.soft.over(base.soft),
            packed_volume_share: self.packed_volume_share.unwrap_or(base.packed_volume_share),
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
        self.soft.validate(ctx, &format!("{at}.soft"))?;
        if let Some(share) = self.packed_volume_share {
            check_packed_share(ctx, format!("{at}.packed_volume_share"), share)?;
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
    /// How high loose soil lies on the ground, metres (0 to 100): as it lies, a compacted
    /// part with it (`packed_m`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fill_m: f64,
    /// How thick the part of the loose soil is that wheels compacted, metres (0 to `fill_m`):
    /// the rut's depth made soil, less its settlement (`docs/design/soil.md`, *Compaction by
    /// wheels*). It lies between the loose soil tipped over it later (`covered_m`) and the
    /// loose soil below it that no rut reached. 0 where no wheel went.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub packed_m: f64,
    /// How deep loose soil lies over the compacted part, metres: what was tipped or washed
    /// over a wheel track after it was compacted, loose again for the next wheel to pack. 0
    /// where nothing compacted lies there.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub covered_m: f64,
    /// The soil of the loose soil; `None` where none lies there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soil: Option<String>,
}

impl SoilSample {
    /// A sample; `soil` is kept only where `fill_m` is above 0. Nothing of it is compacted.
    pub fn new(at: [u32; 2], cut_m: f64, fill_m: f64, soil: Option<&str>) -> Self {
        SoilSample {
            at,
            cut_m,
            fill_m,
            packed_m: 0.0,
            covered_m: 0.0,
            soil: (fill_m > 0.0).then(|| soil.map(str::to_owned)).flatten(),
        }
    }

    /// A sample as [`SoilSample::new`] makes it, with `packed_m` of its loose soil compacted
    /// and `covered_m` lying loose over that.
    pub fn compacted(
        at: [u32; 2],
        cut_m: f64,
        fill_m: f64,
        soil: Option<&str>,
        packed_m: f64,
        covered_m: f64,
    ) -> Self {
        Self::new(at, cut_m, fill_m, soil).with_compacted(packed_m, covered_m)
    }

    /// The same sample with `packed_m` of its loose soil compacted and `covered_m` lying
    /// loose over it. Neither outgrows the loose soil: the compacted part is at most
    /// `fill_m`, and what lies over it at most the rest. Sums of the same depths can round
    /// a last bit past that (a put of 0.0444… m over a compacted part of 0.0333… m), and the
    /// document would be refused from then on.
    pub fn with_compacted(mut self, packed_m: f64, covered_m: f64) -> Self {
        let fill = self.fill_m.max(0.0);
        self.packed_m = if packed_m > fill { fill } else { packed_m };
        let over = (fill - self.packed_m).max(0.0);
        self.covered_m = if covered_m > over { over } else { covered_m };
        self
    }

    /// The change of the ground at this sample: what is added to the firm ground.
    pub fn rise_m(&self) -> f64 {
        self.fill_m - self.cut_m
    }

    /// How deep the loose soil lies that no wheel compacted, metres: what lies over the
    /// compacted part with what lies under it, all a wheel can still pack
    /// (`docs/design/soil.md`, *Compaction by wheels*).
    pub fn loose_m(&self) -> f64 {
        (self.fill_m - self.packed_m).max(0.0)
    }

    /// How much lower the ground lies where the loose soil was compacted, metres: the
    /// settlement, the loose depth a rut went that is not there any more as volume, over
    /// `share`, the share of its volume the sample's soil keeps ([`Soil::packed_volume_share`]).
    pub fn settlement_m(&self, share: f64) -> f64 {
        (1.0 - share) * self.compacted_m(share)
    }

    /// How deep in loose soil the ruts went that compacted this sample, metres: the compacted
    /// part's thickness over `share`, the share of its volume the soil kept, so that a
    /// compacted depth of `d` leaves `share * d` of soil.
    pub fn compacted_m(&self, share: f64) -> f64 {
        positive(self.packed_m) / kept_share(share)
    }

    /// The sample as a rut leaves it that reached `reach_m` below the ground, compacted
    /// ([`compact_soil`]); `share` is the share of its volume the sample's soil keeps.
    pub fn after_rut(&self, reach_m: f64, share: f64) -> Compacted {
        compact_soil(reach_m, self.fill_m, self.packed_m, self.covered_m, share)
    }

    /// Compacts the loose soil of the sample as a rut that reached `reach_m` below the
    /// ground leaves it, in place, and returns how much lower the ground lies: 0 where the
    /// rut reaches no further than what was packed already. `share` is the share of its
    /// volume the sample's soil keeps.
    pub fn compact(&mut self, reach_m: f64, share: f64) -> f64 {
        let after = self.after_rut(reach_m, share);
        let settled = self.fill_m - after.fill_m;
        self.fill_m = after.fill_m;
        self.packed_m = after.packed_m;
        self.covered_m = after.covered_m;
        settled
    }

    /// How much lower a rut that reached `reach_m` below the ground would leave the ground at
    /// this sample, metres: the settlement it is still to make, over `share` (as
    /// [`Self::after_rut`]).
    pub fn settlement_of(&self, reach_m: f64, share: f64) -> f64 {
        self.fill_m - self.after_rut(reach_m, share).fill_m
    }

    /// How deep the loose soil no wheel compacted lies once a rut that reached `reach_m`
    /// below the ground is written, metres ([`Self::loose_m`] of the sample it leaves: what
    /// lies loose over the compacted part with it), over `share` (as [`Self::after_rut`]).
    pub fn loose_after(&self, reach_m: f64, share: f64) -> f64 {
        let after = self.after_rut(reach_m, share);
        (after.fill_m - after.packed_m).max(0.0)
    }

    /// Whether neither cut nor fill is left.
    pub fn is_empty(&self) -> bool {
        self.cut_m <= 0.0 && self.fill_m <= 0.0
    }
}

/// The number if it is a finite positive one, else 0.
fn positive(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// A sample of loose soil as a rut leaves it that went `reach_m` below the ground
/// ([`compact_soil`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compacted {
    /// How high the loose soil lies after it, metres: less by the settlement.
    pub fill_m: f64,
    /// How thick the compacted part is after it, metres.
    pub packed_m: f64,
    /// How deep loose soil lies over the compacted part after it, metres.
    pub covered_m: f64,
}

/// The share of its volume a packed soil keeps, as a rule reads it: `share` where it is in
/// range (above [`SOIL_PACKED_SHARE_MIN`], at most [`SOIL_PACKED_SHARE_MAX`]; every soil
/// the world knows is checked to be), else the engine's [`SOIL_PACKED_VOLUME_SHARE`]. So a
/// share that is not a number, or that a file should not have allowed, divides by nothing
/// and the sample still keeps a soil's share.
pub(crate) fn kept_share(share: f64) -> f64 {
    if share.is_finite() && share > SOIL_PACKED_SHARE_MIN && share <= SOIL_PACKED_SHARE_MAX {
        share
    } else {
        SOIL_PACKED_VOLUME_SHARE
    }
}

/// How a soil is asked, by name, for the share of its volume it keeps where a wheel
/// compacted it ([`World::packed_volume_share`]): what the simulation hands the layer's
/// compaction (`gamecraft_sim::Compaction`), as a running world's soils are the world's.
pub type ShareOf<'a> = &'a dyn Fn(&str) -> f64;

/// `share` in range for a soil's `packed_volume_share`: a finite number above
/// [`SOIL_PACKED_SHARE_MIN`] and at most [`SOIL_PACKED_SHARE_MAX`]. An error names the field
/// and says what to use instead: 1 for a soil that settles not at all, the engine's soils'
/// own below.
pub(crate) fn check_packed_share(
    ctx: Ctx,
    field: impl Field,
    share: f64,
) -> Result<(), WorldError> {
    let what = format!(
        "it must be a finite number above {SOIL_PACKED_SHARE_MIN} and at most \
         {SOIL_PACKED_SHARE_MAX}: the share of its volume a soil keeps where a wheel packed \
         it"
    );
    if !share.is_finite() {
        Err(ctx.invalid(field, share, what))
    } else if share > SOIL_PACKED_SHARE_MAX {
        Err(ctx.invalid(
            field,
            share,
            format!(
                "{what}; at most 1, a soil that does not settle under a wheel: use 1, or leave \
                 it out for the engine's soils' own {SOIL_PACKED_VOLUME_SHARE}"
            ),
        ))
    } else if share <= SOIL_PACKED_SHARE_MIN {
        Err(ctx.invalid(
            field,
            share,
            format!(
                "{what}; a soil that lost more than half of what a rut goes through would \
                 weigh more than twice what its thickness says: use {SOIL_PACKED_VOLUME_SHARE}, \
                 the engine's soils' own, or more"
            ),
        ))
    } else {
        Ok(())
    }
}

/// How a rut that reached `reach_m` below the ground leaves the loose soil of a sample that
/// lies `fill_m` deep, `packed_m` of it compacted from below and `covered_m` of it lying
/// loose over the compacted part, of a soil that keeps `share` of its volume where a wheel
/// packed it (`docs/design/soil.md`, *Compaction by wheels*): the rut packs the loose soil
/// it goes through, from the top down. What lies loose over the compacted part goes first,
/// then the loose soil under it, as deep as the rut's bottom is below the compacted part's
/// bottom; never more than the loose soil there. What is packed keeps the share of its
/// volume: the sample lies lower by the rest and its compacted part grows by the kept share,
/// so its mass stays what it was. A rut that reaches no further than what was packed already
/// changes nothing. Numbers that are not finite positive ones count for nothing, so the
/// sample comes back as it was; a share out of range is the engine's ([`kept_share`]).
///
/// A second rut as deep as the first packs only what lies under the compacted part: a fifth
/// of the first depth where the soil keeps 0.8, then a fifth of that, so passes converge on
/// a bed that the wheel no longer sinks through, and the ground comes to rest above the firm
/// ground it lies on. A soil that keeps less settles more under each pass and leaves a
/// thinner bed, so each pass after the first packs more of what is left.
pub fn compact_soil(
    reach_m: f64,
    fill_m: f64,
    packed_m: f64,
    covered_m: f64,
    share: f64,
) -> Compacted {
    let fill = positive(fill_m);
    let packed = positive(packed_m).min(fill);
    let covered = positive(covered_m).min(fill - packed);
    let reach = positive(reach_m).min(fill);
    let packed_now = covered.min(reach) + (reach - covered - packed).max(0.0);
    let packed_now = packed_now.min(fill - packed).max(0.0);
    let kept = kept_share(share) * packed_now;
    Compacted {
        fill_m: fill - (packed_now - kept),
        packed_m: packed + kept,
        covered_m: (covered - reach).max(0.0),
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// The loose soil lying at a point of the ground ([`World::loose_soil_at`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LooseSoil<'a> {
    /// The soil that lies there, by name (a soil the world knows, `earth` where a sample
    /// says none).
    pub soil: &'a str,
    /// How deep it lies in all, metres: what wheels compacted with it.
    pub depth_m: f64,
    /// How deep of it no wheel compacted, metres: what a wheel can still sink through and
    /// pack (`docs/design/soil.md`, *Compaction by wheels*); the same as `depth_m` where no
    /// wheel went. The loose share of the ground under a wheel is taken of this.
    pub loose_m: f64,
}

/// How much of the ground under a wheel is loose soil lying `depth_m` deep, 0 to 1: nothing
/// up to [`SOIL_LOOSE_FADE_M`], all from [`SOIL_LOOSE_DEPTH_M`], eased in between so that a
/// wheel crossing the edge of a heap is not jerked (`docs/design/soil.md`, *Loose soil under
/// a wheel*). A depth that is not a number counts for nothing.
pub fn loose_share(depth_m: f64) -> f64 {
    if !(depth_m.is_finite() && depth_m > SOIL_LOOSE_FADE_M) {
        return 0.0;
    }
    if depth_m >= SOIL_LOOSE_DEPTH_M {
        return 1.0;
    }
    smoothstep((depth_m - SOIL_LOOSE_FADE_M) / (SOIL_LOOSE_DEPTH_M - SOIL_LOOSE_FADE_M))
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
    /// over the samples of the area a sample owns times its depth (the fill as it lies: less
    /// where wheels compacted it).
    pub(crate) fn volumes(&self, grid: &Grid) -> (f64, f64) {
        let (mut cut, mut fill) = (0.0, 0.0);
        for s in self.samples.iter() {
            let area = Self::node_area(grid, s.at[0] as usize, s.at[1] as usize);
            cut += area * s.cut_m;
            fill += area * s.fill_m;
        }
        (cut, fill)
    }

    /// The compacted part of the loose soil, cubic metres as it lies: the sum over the
    /// samples of the area a sample owns times its compacted thickness. What it weighs is
    /// the same volume of loose soil, before it was packed, at the soil's density
    /// (`SoilSample::compacted_m`).
    pub(crate) fn packed_volume(&self, grid: &Grid) -> f64 {
        self.samples
            .iter()
            .map(|s| {
                Self::node_area(grid, s.at[0] as usize, s.at[1] as usize) * positive(s.packed_m)
            })
            .sum()
    }

    /// The loose soil at `at` as a rut leaves it that reached `reach_m` below the ground,
    /// compacted ([`compact_soil`]) over `share`, the share of its volume its soil keeps;
    /// `None` where no sample lies there.
    pub fn compacted_at(&self, at: [u32; 2], reach_m: f64, share: f64) -> Option<Compacted> {
        self.get(at)
            .map(|s| compact_soil(reach_m, s.fill_m, s.packed_m, s.covered_m, share))
    }

    /// Compacts the loose soil at `at` as a rut that reached `reach_m` below the ground
    /// leaves it ([`SoilSample::compact`]) over `share`, the share of its volume its soil
    /// keeps, and returns how much lower the ground lies there; `None` where no sample lies
    /// there.
    pub fn compact(&mut self, at: [u32; 2], reach_m: f64, share: f64) -> Option<f64> {
        let sample = self
            .samples
            .binary_search_by(|s| s.at.cmp(&at))
            .ok()
            .and_then(|i| self.samples.get_mut(i))?;
        Some(sample.compact(reach_m, share))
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
            for (field, value) in [("packed_m", s.packed_m), ("covered_m", s.covered_m)] {
                ctx.range(
                    format!("{where_}.{field}"),
                    value,
                    0.0,
                    SOIL_FILL_MAX_M,
                    " metres",
                )?;
            }
            if s.packed_m > 0.0 && s.fill_m <= 0.0 {
                return Err(ctx.invalid(
                    format!("{where_}.packed_m"),
                    s.packed_m,
                    "it says how thick the compacted part of the loose soil is, but fill_m is 0; \
                     leave it out",
                ));
            }
            if s.packed_m > s.fill_m {
                return Err(ctx.invalid(
                    format!("{where_}.packed_m"),
                    s.packed_m,
                    format!(
                        "the compacted part can be at most as thick as the loose soil: fill_m \
                         is {} here",
                        s.fill_m
                    ),
                ));
            }
            if s.covered_m > 0.0 && s.packed_m <= 0.0 {
                return Err(ctx.invalid(
                    format!("{where_}.covered_m"),
                    s.covered_m,
                    "it says how deep loose soil lies over a compacted part, but packed_m is 0; \
                     leave it out",
                ));
            }
            if s.covered_m > s.fill_m - s.packed_m {
                return Err(ctx.invalid(
                    format!("{where_}.covered_m"),
                    s.covered_m,
                    format!(
                        "with the compacted part (packed_m {}), it can be at most fill_m: {} \
                         here",
                        s.packed_m, s.fill_m
                    ),
                ));
            }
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
    packed: f64,
    covered: f64,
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
                packed: sample.map_or(0.0, |s| positive(s.packed_m)),
                covered: sample.map_or(0.0, |s| positive(s.covered_m)),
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

    /// The share of its volume the soil `name` keeps where a wheel compacted it
    /// ([`Soil::packed_volume_share`]): the world's entry over the engine's, `earth`'s for
    /// a name neither knows. What the simulation asks a running world for the compaction
    /// ([`ShareOf`]) and what the loose soil under a wheel is read with.
    pub fn packed_volume_share(&self, name: &str) -> f64 {
        self.soil(name).unwrap_or(Soil::EARTH).packed_volume_share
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

    /// The painted layer a heap of the soil `name` looks like: the one the soil wears
    /// ([`World::soil_wearing`]), the first for a soil that names none (`earth`: the ground
    /// wherever nothing else is painted); `None` where no layer is painted, and it is
    /// [`EARTH_COLOR`].
    pub fn soil_look(&self, name: &str) -> Option<&TerrainLayer> {
        let terrain = self.terrain.as_ref()?;
        let worn = self
            .soil_wearing(name)
            .and_then(|layer| terrain.layer_index(layer))
            .unwrap_or(0);
        terrain.layers.get(worn)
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

    /// The loose soil lying on the ground at world `x`, `z` of `field`, the ground with the
    /// soil layer applied; `None` where none lies there, outside the terrain, or for a point
    /// that is not a number. How deep it lies is shared between the three samples of the
    /// triangle under the point, as the ground's own height is (`HeightField::height_at`), so
    /// a heap's flank is one slope to a wheel and to the ground alike; the soil is that of
    /// the sample round the point holding the most of it, the first of equal ones in the
    /// triangle's order. What a wheel finds under it (`docs/design/soil.md`, *Loose soil under
    /// a wheel*): as the document has it, nothing unwritten ([`World::loose_soil_under`]),
    /// over the share of its volume the sample's soil keeps ([`Soil::packed_volume_share`]).
    pub fn loose_soil_at(&self, field: &HeightField, x: f64, z: f64) -> Option<LooseSoil<'_>> {
        self.loose_soil_under(field, x, z, &|_| 0.0)
    }

    /// [`World::loose_soil_at`] with the ruts a running world has not written yet: `unwritten`
    /// says how deep the ruts reached at a sample since the layer was written there, and the
    /// loose soil no wheel compacted ([`LooseSoil::loose_m`]) is what is left once those are
    /// counted as written (`SoilSample::loose_after`, over the share of its volume each
    /// sample's soil keeps). The depth in all is the document's.
    pub fn loose_soil_under(
        &self,
        field: &HeightField,
        x: f64,
        z: f64,
        unwritten: &dyn Fn([u32; 2]) -> f64,
    ) -> Option<LooseSoil<'_>> {
        let layer = self.soil.as_ref().filter(|s| !s.is_empty())?;
        let mut depth_m = 0.0;
        let mut loose_m = 0.0;
        let mut most: Option<(&str, f64)> = None;
        for ([col, row], part) in field.triangle_at(x, z)? {
            let at = [col as u32, row as u32];
            let Some(sample) = layer.get(at) else {
                continue;
            };
            if !(sample.fill_m.is_finite() && sample.fill_m > 0.0) {
                continue;
            }
            let keeps = self.packed_volume_share(sample.soil.as_deref().unwrap_or("earth"));
            depth_m += part * sample.fill_m;
            loose_m += part * sample.loose_after(positive(unwritten(at)), keeps);
            let held = part * sample.fill_m;
            if most.is_none_or(|(_, kept)| held > kept) {
                most = Some((sample.soil.as_deref().unwrap_or("earth"), held));
            }
        }
        let soil = most
            .map(|(soil, _)| soil)
            .filter(|_| depth_m.is_finite() && depth_m > 0.0)?;
        Some(LooseSoil {
            soil,
            depth_m,
            loose_m: if loose_m.is_finite() {
                loose_m.clamp(0.0, depth_m)
            } else {
                0.0
            },
        })
    }

    /// The cut out of the firm ground, the loose soil lying on it and the compacted part of
    /// that, cubic metres, over the whole layer; zeros without a terrain or a layer.
    pub fn soil_volumes(&self) -> Result<(f64, f64, f64), WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok((0.0, 0.0, 0.0));
        };
        let grid = terrain.grid()?;
        Ok(self.soil.as_ref().map_or((0.0, 0.0, 0.0), |s| {
            let (cut, fill) = s.volumes(&grid);
            (cut, fill, s.packed_volume(&grid))
        }))
    }

    /// The loose soil lying within `radius_m` of the point `[x, z]`, cubic metres: the sum,
    /// over the samples of the layer whose point lies in the disc (its edge included), of the
    /// area a sample owns times the loose soil on it as it lies (less where wheels compacted
    /// it), as [`World::soil_volumes`] sums the whole layer. 0 without a terrain or a layer.
    /// A point or a radius that is not a finite number, or a radius below 0, is refused.
    pub fn loose_soil_within(&self, x: f64, z: f64, radius_m: f64) -> Result<f64, WorldError> {
        if !(x.is_finite() && z.is_finite()) {
            return Err(Ctx::WORLD.invalid(
                "point",
                format!("[{x}, {z}]"),
                "the point is two finite numbers, metres, such as [0, 0]",
            ));
        }
        if !(radius_m.is_finite() && radius_m >= 0.0) {
            return Err(Ctx::WORLD.invalid(
                "radius_m",
                radius_m,
                "the radius is a finite number of metres, 0 or more, such as 10",
            ));
        }
        let (Some(terrain), Some(layer)) = (&self.terrain, &self.soil) else {
            return Ok(0.0);
        };
        let grid = terrain.grid()?;
        let reach = radius_m * radius_m;
        let mut volume = 0.0;
        for s in layer.iter() {
            let [col, row] = s.at;
            let dx = grid.min[0] + f64::from(col) * grid.cell - x;
            let dz = grid.min[1] + f64::from(row) * grid.cell - z;
            if dx * dx + dz * dz <= reach {
                volume +=
                    SoilLayer::node_area(&grid, col as usize, row as usize) * positive(s.fill_m);
            }
        }
        Ok(volume)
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

    /// Where the soil sample `at` (`[col, row]` of the terrain's height field) stands on the
    /// ground plane, `[x, z]`: the grid's own formula, so a host maps a sample to a cell of a
    /// project as a renderer maps it to a tile. `None` without a terrain, for a sample outside
    /// it, or for a terrain that is not valid.
    pub fn soil_sample_at(&self, at: [u32; 2]) -> Option<[f64; 2]> {
        let terrain = self.terrain.as_ref()?;
        // The grid's numbers as `Terrain::grid` makes them, without walking the edits: this
        // is asked for every sample of every edit.
        let samples = terrain.cells().ok()?.saturating_add(1);
        let (col, row) = (at[0] as usize, at[1] as usize);
        if col >= samples || row >= samples {
            return None;
        }
        let half = terrain.size_m / 2.0;
        Some([
            -half + col as f64 * terrain.cell_m,
            -half + row as f64 * terrain.cell_m,
        ])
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
            for (field, effect) in [("falls", &entry.falls), ("dust", &entry.dust)] {
                if let Some(effect) = effect {
                    let at = format!("soils.{name}.{field}");
                    self.check_effect_as(ctx, &at, Place::Material, effect)?;
                }
            }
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
    // The compacted part among what is taken, by soil: it weighs more than its volume says.
    let mut packed_by_soil: BTreeMap<String, f64> = BTreeMap::new();
    let mut volume = 0.0;
    let samples = nodes.len();
    for n in nodes {
        let want = depth * n.weight;
        let from_fill = want.min(n.fill);
        let from_cut = want - from_fill;
        // Off the top: the loose soil over a compacted part first, then the compacted part,
        // then the loose soil under it; what is left keeps its order.
        let over = n.covered.min(from_fill);
        let packed = (from_fill - over).clamp(0.0, n.packed);
        if from_fill > 0.0 {
            let soil = n.soil.as_deref().unwrap_or("earth");
            *by_soil.entry(soil.to_owned()).or_default() += n.area * from_fill;
            if packed > 0.0 {
                *packed_by_soil.entry(soil.to_owned()).or_default() += n.area * packed;
            }
        }
        if from_cut > 0.0 {
            let base = match firm {
                Some(f) => world.ground_soil(f, n.at[0] as usize, n.at[1] as usize),
                None => "earth",
            };
            *by_soil.entry(base.to_owned()).or_default() += n.area * from_cut;
        }
        layer.put(SoilSample::compacted(
            n.at,
            n.cut + from_cut,
            n.fill - from_fill,
            n.soil.as_deref(),
            (n.packed - packed).max(0.0),
            (n.covered - over).max(0.0),
        ));
        volume += n.area * want;
    }
    // What it weighs: each soil's volume at its density, and the compacted part as the loose
    // soil it was before a wheel packed it (its volume over the share of it that was kept).
    let mass_kg = by_soil
        .iter()
        .map(|(soil, v)| world.soil(soil).map_or(0.0, |s| s.mass_kg(*v)))
        .sum::<f64>()
        + packed_by_soil
            .iter()
            .map(|(soil, v)| {
                world.soil(soil).map_or(0.0, |s| {
                    s.mass_kg(*v * (1.0 / kept_share(s.packed_volume_share) - 1.0))
                })
            })
            .sum::<f64>();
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
        // What comes lies loose over a compacted part; the part and what is under it stay.
        let covered = if n.packed > 0.0 {
            n.covered + added
        } else {
            0.0
        };
        layer.put(SoilSample::compacted(
            n.at,
            n.cut,
            fill,
            kept.as_deref(),
            n.packed,
            covered,
        ));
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
