//! Materials: what the surfaces of a world are made of where a projectile meets them, and how
//! hard each is to go through (`docs/design/ballistics.md`).
//!
//! A world's `materials` ([`World::materials`]) is a table by name. The engine defines the
//! fields of a [`Material`]; a pack gives the names and the numbers, and a world without a table
//! writes none, so its file text is what it always was. What is made of what:
//!
//! - a `material` component on an entity ([`MadeOf`]): its shape, and its model's collider where
//!   a part of the asset names none of its own;
//! - `extras.gamecraft.material` on a `*_collider` node (or a mesh) of a model asset, which the
//!   host reads and hands to the world in the order of the asset's parts
//!   ([`World::set_model_parts`]);
//! - the `material` of the terrain.
//!
//! A surface that names no material stops every round there, as every surface did before
//! materials existed.
//!
//! The packs of a game give materials too (their `materials.json`,
//! [`World::set_material_catalog`]), so that a piece of a pack stops the same in every world it
//! is placed in: a name is the world's own entry, else the packs' ([`World::material`]). A
//! part of a model that names neither stops every round, and [`World::unknown_materials`] says
//! so.

use crate::EntityId;
use crate::WorldError;
use crate::effect::Effect;
use crate::entity::is_plain_name;
use crate::error::Ctx;
use crate::limits::{
    MATERIAL_DEFLECT_MAX_MRAD_PER_M, MATERIAL_DENSITY_MAX_KG_M3, MATERIAL_RESISTANCE_MAX_MPA,
    MAX_MATERIAL_NAME_CHARS, SPALL_CONE_MAX_DEG, SPALL_FRAGMENTS_MAX, SPALL_MASS_MAX_KG,
    SPALL_SPEED_MAX_MPS, TISSUE_DEPTH_MAX_M, WEAR_FAILS_MAX_J, WEAR_LOSS_MAX_M_PER_J,
    WEAR_RADIUS_MAX_M,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Whether `name` can name a material: 1 to [`MAX_MATERIAL_NAME_CHARS`] ASCII letters, digits,
/// `-` and `_` (the rule of a layer name), so the same name serves in a file, in the `extras`
/// of a glTF node and in a command.
pub fn is_material_name(name: &str) -> bool {
    is_plain_name(name, MAX_MATERIAL_NAME_CHARS)
}

/// How a plate of a material degrades as it absorbs hits (`docs/design/ballistics.md`, *Plates
/// wear*, 2026-12-03): where a hit damages it and how much, and when the whole plate fails.
///
/// A ceramic tile shatters under a strike into a cone of comminuted material that keeps only a
/// fraction of the intact strength (the failed-strength rule of Johnson and Holmquist's ceramic
/// model), and a plate is only required to stop a second hit 51 mm from the first (NIJ
/// Standard-0101.06, 7.6.2). So the damage is local: each hit takes effective thickness off the
/// plate within `radius_m` of where it landed, in proportion to the energy it absorbed there,
/// and a later hit inside that area meets what is left. A steel plate dents and loses little
/// around the dent: a pack gives it a small radius and a small loss. A material without `wear`
/// stops every round the same way however often it was hit, as every material did before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    /// The radius of the area around an impact that loses effective thickness, metres, above 0
    /// and at most [`WEAR_RADIUS_MAX_M`]. A hit whose centre lies within it of an earlier one
    /// meets less plate; one outside it meets the whole thickness. 0.025 for a rifle plate of
    /// ceramic tiles (half the 51 mm the standard spaces its shots by).
    pub radius_m: f64,
    /// How much effective thickness the plate loses in that area per joule the hit leaves in
    /// the plate, metres per joule, above 0 and at most [`WEAR_LOSS_MAX_M_PER_J`]. A stopped
    /// round leaves all it has, one that goes through what it spent there.
    pub loss_m_per_j: f64,
    /// The energy, joules, the plate must absorb in all before it fails and protects no more
    /// (a crack that runs through the tile, a backing that comes apart), above 0 and at most
    /// [`WEAR_FAILS_MAX_J`]. Left out: it never fails as a whole, however much it takes. Not
    /// written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fails_after_j: Option<f64>,
}

/// What a plate of the material throws off its back face when a round stops in it or goes
/// through it (`docs/design/ballistics.md`, *Spall*, 2026-12-09): behind-armour debris, the
/// material of the plate set moving by the round's energy. A steel plate does it: one that
/// stops a rifle round bulges and petals at the back, and one that is gone through throws a
/// spray of its own around the hole. A ceramic tile in a composite with a fabric backing does
/// not: the backing catches what the strike loosens.
///
/// A material without the block throws nothing, as every material did before. The numbers are
/// a pack's tuning: a stated count, mass and speed for every round, whatever its energy, never
/// more energy in all than the round left in the plate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spall {
    /// How many fragments the plate throws, 1 to [`SPALL_FRAGMENTS_MAX`].
    pub fragments: u32,
    /// The mass of one fragment, kilograms, above 0 and at most [`SPALL_MASS_MAX_KG`].
    pub mass_kg: f64,
    /// The speed of a fragment where it leaves the back of the plate, metres per second, above
    /// 0 and at most [`SPALL_SPEED_MAX_MPS`].
    pub speed_mps: f64,
    /// The half-angle of the cone the fragments leave in, about the round's direction, degrees,
    /// above 0 and at most [`SPALL_CONE_MAX_DEG`] (90: a hemisphere forward of the plate).
    pub cone_deg: f64,
    /// How far a fragment goes through tissue, metres, above 0 and at most
    /// [`TISSUE_DEPTH_MAX_M`]: it leaves its energy along its path as a round does, by this
    /// depth.
    pub depth_m: f64,
}

impl Spall {
    /// Checks the fields' ranges; `at` is where the block sits in the document
    /// (`materials.steel.spall`), so an error names `materials.steel.spall.fragments`.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        if !(1..=SPALL_FRAGMENTS_MAX).contains(&self.fragments) {
            return Err(ctx.invalid(
                format!("{at}.fragments"),
                self.fragments,
                format!("it must be from 1 to {SPALL_FRAGMENTS_MAX}"),
            ));
        }
        above_zero(
            ctx,
            format!("{at}.mass_kg"),
            self.mass_kg,
            SPALL_MASS_MAX_KG,
            " kilograms",
        )?;
        above_zero(
            ctx,
            format!("{at}.speed_mps"),
            self.speed_mps,
            SPALL_SPEED_MAX_MPS,
            " metres per second",
        )?;
        if !(self.cone_deg.is_finite()
            && self.cone_deg > 0.0
            && self.cone_deg <= SPALL_CONE_MAX_DEG)
        {
            return Err(ctx.invalid(
                format!("{at}.cone_deg"),
                self.cone_deg,
                format!(
                    "it must be a finite number above 0 and at most {SPALL_CONE_MAX_DEG}: the \
                     half-angle, in degrees, of the cone the fragments leave in"
                ),
            ));
        }
        above_zero(
            ctx,
            format!("{at}.depth_m"),
            self.depth_m,
            TISSUE_DEPTH_MAX_M,
            " metres",
        )
    }
}

/// `value` must be finite, above 0 and at most `max`.
fn above_zero(ctx: Ctx, field: String, value: f64, max: f64, unit: &str) -> Result<(), WorldError> {
    if value.is_finite() && value > 0.0 && value <= max {
        Ok(())
    } else {
        Err(ctx.invalid(
            field,
            value,
            format!("it must be a finite number above 0 and at most {max}{unit}"),
        ))
    }
}

/// A class of material, as a pack names and numbers it: how hard it is for a round to go
/// through, whether it bounces one off at a grazing angle, and how much a round that goes
/// through is turned.
///
/// One number does the work of penetration, the *penetration resistance* `resistance_mpa`: the
/// energy a round leaves behind per metre of its path through the material and per square
/// millimetre of its front (a megapascal is a joule per cubic millimetre, so megapascals are
/// joules per square millimetre per metre of path). A round goes through a layer when its
/// energy at the entry, times its `penetrator` for a hard material and over its front, exceeds
/// `resistance_mpa` times the length of its path through the layer; it leaves with what is
/// left, or stops where it runs out (`docs/design/ballistics.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// Penetration resistance `R`, megapascals, above 0 and at most [`MATERIAL_RESISTANCE_MAX_MPA`].
    /// Drywall 270, wood 60, sheet steel 5400, a hollow concrete block 450, packed sand 100:
    /// a pack's own numbers, tuned in play.
    pub resistance_mpa: f64,
    /// Whether a round's `penetrator` counts against it (steel, concrete, masonry: there mass
    /// per front area says more than energy). Soft materials take energy only. Default false;
    /// written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hard: bool,
    /// A round that meets the surface at an angle below this, between its path and the
    /// surface, bounces off instead of going in: a grazing angle in degrees, 0 to 90. Default 0
    /// (it never bounces a round); written only when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ricochet_deg: f64,
    /// How much a round that goes through is turned: the half-angle of the cone it leaves in,
    /// milliradians per metre of its path through the material (drywall 300, concrete block
    /// 250, sand 500), 0 to [`MATERIAL_DEFLECT_MAX_MRAD_PER_M`]. Default 0; written only when it
    /// is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub deflect_mrad_per_m: f64,
    /// Its density, kilograms per cubic metre, above 0 and at most
    /// [`MATERIAL_DENSITY_MAX_KG_M3`]: what a pack weighs things by (a sandbag, a plate). The
    /// simulation does not read it. Left out: not said. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    /// How a plate of it degrades as it is hit ([`Wear`]); `None` for a material that does not
    /// wear, which stops every round the same way however often it was hit. Left out: not said.
    /// Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear: Option<Wear>,
    /// What a plate of it throws off its back face when a round stops in it or goes through it
    /// ([`Spall`]); `None` for a material that throws nothing. Left out: not said. Not written
    /// when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spall: Option<Spall>,
    /// What a surface of it does when something meets it (`docs/design/effects.md`): the
    /// burst a projectile's hit raises, and what wheels rolling on it raise when it is not
    /// `hard`: a preset and its overrides, or `none` to raise nothing. Left out: the engine's
    /// default, sparks when it is `hard` and dust otherwise. The simulation does not read it.
    /// Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
}

impl Material {
    /// Checks the fields' ranges; `at` is where the material sits in the document
    /// (`materials.drywall`), so an error names `materials.drywall.resistance_mpa`.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        above_zero(
            ctx,
            format!("{at}.resistance_mpa"),
            self.resistance_mpa,
            MATERIAL_RESISTANCE_MAX_MPA,
            " megapascals",
        )?;
        ctx.range(
            format!("{at}.ricochet_deg"),
            self.ricochet_deg,
            0.0,
            90.0,
            " degrees",
        )?;
        ctx.range(
            format!("{at}.deflect_mrad_per_m"),
            self.deflect_mrad_per_m,
            0.0,
            MATERIAL_DEFLECT_MAX_MRAD_PER_M,
            " milliradians per metre",
        )?;
        if let Some(density) = self.density_kg_m3 {
            above_zero(
                ctx,
                format!("{at}.density_kg_m3"),
                density,
                MATERIAL_DENSITY_MAX_KG_M3,
                " kilograms per cubic metre",
            )?;
        }
        if let Some(wear) = &self.wear {
            above_zero(
                ctx,
                format!("{at}.wear.radius_m"),
                wear.radius_m,
                WEAR_RADIUS_MAX_M,
                " metres",
            )?;
            above_zero(
                ctx,
                format!("{at}.wear.loss_m_per_j"),
                wear.loss_m_per_j,
                WEAR_LOSS_MAX_M_PER_J,
                " metres per joule",
            )?;
            if let Some(fails) = wear.fails_after_j {
                above_zero(
                    ctx,
                    format!("{at}.wear.fails_after_j"),
                    fails,
                    WEAR_FAILS_MAX_J,
                    " joules",
                )?;
            }
        }
        if let Some(spall) = &self.spall {
            spall.validate(ctx, &format!("{at}.spall"))?;
        }
        if let Some(effect) = &self.effect {
            effect.validate_material(crate::error::Ctx::WORLD, at)?;
        }
        Ok(())
    }
}

/// Whether the materials a pack gives are valid beside the effect presets the packs give: at
/// most [`crate::limits::MAX_MATERIALS`], each name a material's name, every field in its
/// range and every effect one there is. The error names the field as
/// `materials.<name>.<field>`.
pub fn validate_material_catalog(
    materials: &BTreeMap<String, Material>,
    presets: &[crate::EffectPreset],
) -> Result<(), WorldError> {
    let mut probe = crate::World::new("", 0);
    probe.set_effect_presets(presets.to_vec());
    probe.materials.clone_from(materials);
    probe.check_materials()
}

/// A material that the parts of a model, or the pieces something breaks into, are said to be
/// made of and that nothing gives ([`crate::World::unknown_materials`]): they stop every round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnknownMaterial {
    /// The name given.
    pub material: String,
    /// The model asset whose parts give it; `None` for the pieces of a `breakable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// The first entity it is about, by id.
    pub entity: EntityId,
    /// Its name.
    pub name: String,
    /// How many entities it is about.
    pub entities: usize,
    /// The nearest name there is; `None` when there are no materials at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nearest: Option<String>,
}

impl std::fmt::Display for UnknownMaterial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "entity {} \"{}\"", self.entity, self.name)?;
        if self.entities > 1 {
            write!(f, " and {} more", self.entities - 1)?;
        }
        match &self.asset {
            Some(asset) => write!(f, ": a part of {asset} is")?,
            None => write!(f, ": a piece it breaks into (`breakable`) is")?,
        }
        write!(
            f,
            " made of \"{}\", which neither the world's `materials` nor a pack's \
             `materials.json` has, so it stops every round",
            self.material
        )?;
        match &self.nearest {
            Some(nearest) => write!(f, "; the nearest is \"{nearest}\""),
            None => write!(f, "; there are no materials (material.set adds one)"),
        }
    }
}

/// What still names a material of the world's `materials` ([`World::material_users`]): the
/// surfaces a removal of the material leaves saying a name the world does not have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialUsers {
    /// The ground is made of it (`terrain.material`).
    pub ground: bool,
    /// The entities whose `material` component names it, in id order.
    pub made_of: Vec<EntityId>,
    /// The entities that wear a plate of it, in id order, each with the zones of those plates
    /// as its `plates` component lists them.
    pub plates: Vec<(EntityId, Vec<String>)>,
    /// The entities whose model collides with a part of its own made of it, in id
    /// order, each with the asset's path (the part's node names it in
    /// `extras.gamecraft.material`).
    pub model_parts: Vec<(EntityId, String)>,
    /// The terrain layers whose `made_of` names it, in the order the terrain lists them, each
    /// with its place and its name (since 2026-12-08, when the command that removes a material
    /// became one: a layer was a namer before and stays one).
    pub layers: Vec<(usize, String)>,
}

impl MaterialUsers {
    /// Whether nothing names the material.
    pub fn is_empty(&self) -> bool {
        !self.ground
            && self.made_of.is_empty()
            && self.plates.is_empty()
            && self.model_parts.is_empty()
            && self.layers.is_empty()
    }

    /// How many surfaces name it: the ground and each entity, once for each way it names the
    /// material.
    pub fn len(&self) -> usize {
        usize::from(self.ground)
            + self.made_of.len()
            + self.plates.len()
            + self.model_parts.len()
            + self.layers.len()
    }
}

/// The `material` component: what the surfaces of an entity are made of where a projectile
/// meets them. It names an entry of the world's `materials` ([`World::materials`]) or of a
/// pack's, which must exist. It covers the entity's shape and its model's collider: the bounding
/// box, and each part of the asset's own geometry that names none in
/// `extras.gamecraft.material`. On an entity without a shape or a model it does nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MadeOf {
    /// The name of a material the world knows ([`is_material_name`], [`World::material`]).
    pub material: String,
}

impl MadeOf {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if is_material_name(&self.material) {
            Ok(())
        } else {
            Err(ctx.invalid(
                "components.material",
                &self.material,
                format!(
                    "it must name a material: 1 to {MAX_MATERIAL_NAME_CHARS} ASCII letters, \
                     digits, `-` and `_`, such as \"concrete_block\"; the name is an entry of \
                     the world's `materials`"
                ),
            ))
        }
    }
}

/// The sentence of a surface that names a material the world does not know: it lists the first
/// ten names it does.
pub(crate) fn unknown_material<'a>(
    ctx: Ctx,
    field: &str,
    name: &str,
    known: impl IntoIterator<Item = &'a str>,
) -> WorldError {
    let names: Vec<&str> = known.into_iter().take(10).collect();
    let expected = if names.is_empty() {
        "no material has that name; the world's `materials` is empty".to_string()
    } else {
        format!(
            "no material has that name; the materials are: {}",
            names.join(", ")
        )
    };
    ctx.invalid(field, name, expected)
}
