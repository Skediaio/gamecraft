//! Surfaces: what a tyre finds on what the world is made of
//! (`docs/design/vehicle-dynamics.md`, *Step 2: grip per surface*).
//!
//! A world's `surfaces` ([`World::surfaces`]) is a table by the name of a material, the names
//! the terrain, a road, an entity's `material` component and the collider nodes of a model
//! give ([`crate::material`]). An entry says how much of a tyre's grip the surface leaves
//! ([`Surface::friction`]) and its rolling resistance, in place of the vehicle's own, and
//! whether the ground is soft, so that a wheel sinks into it ([`Surface::soft`],
//! `docs/design/vehicle-dynamics.md`, *Step 4*).
//!
//! The engine knows the surfaces every world has, by name ([`Surface::named`]): a world that
//! says its terrain is `ice` needs no entry for a car to slide on it. An entry of the world's
//! replaces the engine's, so a pack tunes a surface in play. A material of neither says full
//! grip and no rolling resistance of its own, so a world without a table drives as it did.

use crate::error::Ctx;
use crate::limits::{
    MAX_MATERIAL_NAME_CHARS, SOFT_COHESION_MAX_PA, SOFT_FRICTION_ANGLE_MAX_DEG, SOFT_K_C_MIN_PA,
    SOFT_K_PHI_MIN_PA, SOFT_MODULUS_MAX_PA, SOFT_RECOVERY_MAX_MPS, SOFT_SINKAGE_EXPONENT_MAX,
    SOFT_SINKAGE_EXPONENT_MIN, SOFT_SLIP_SINKAGE_MAX_M, SOFT_SOFTENING_MAX, SURFACE_FRICTION_MAX,
    SURFACE_MANNING_MAX_N, SURFACE_MANNING_MIN_N, SURFACE_ROLLING_RESISTANCE_MAX,
    SURFACE_SOAK_MAX_MPS,
};
use crate::{World, WorldError, material::is_material_name};
use serde::{Deserialize, Serialize};

fn is_full(friction: &f64) -> bool {
    *friction == 1.0
}

/// What a tyre finds on a surface made of one material: how much of its grip the surface
/// leaves, and how hard it is to roll on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    /// The share of a tyre's peak friction the surface leaves it: above 0 and at most
    /// [`SURFACE_FRICTION_MAX`]. Asphalt and concrete, dry: 1; gravel 0.6; grass 0.45; ice
    /// 0.1. On soft ground the soil's shear strength is what caps the tyre's grip, a share of
    /// its load (`SoftGround`), and the friction names no less than that: mud 0.6, deep mud
    /// 0.8, sand 0.55, a ploughed field 0.75, a snow road 0.4. Default 1; written only when it is not 1.
    #[serde(default = "one", skip_serializing_if = "is_full")]
    pub friction: f64,
    /// The surface's rolling resistance, a share of the weight against the way a wheel rolls,
    /// 0 to [`SURFACE_ROLLING_RESISTANCE_MAX`], in place of the vehicle's own
    /// (`rolling_resistance`) for a wheel that stands on it. Asphalt 0.012, gravel 0.025,
    /// grass 0.065, ice 0.01; on soft ground (mud, deep mud, sand and a ploughed field 0.02,
    /// deep mud 0.03, snow 0.015) what a tyre in a rut pays of its own, beside the
    /// compaction of the rut, which is a resistance of its own. Left out: the vehicle's own. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_resistance: Option<f64>,
    /// What the ground is made of when a wheel sinks into it: `None` for firm ground, where
    /// a rut is a mark and not a groove. On soft ground the rolling resistance is what a
    /// wheel in a rut pays; the rut it compacts is a resistance of its own
    /// ([`crate::deformation`]). Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft: Option<SoftGround>,
    /// How fast the ground takes water once it is soaked, metres a second (`soak_mps`;
    /// `docs/design/run-water.md`, *Soak and dry*): what a puddle drains into the ground at
    /// its slowest. Asphalt, concrete and ice take nothing; gravel and sand 0.0001, the
    /// engine's default 0.000015, mud 0.000005. 0 to [`SURFACE_SOAK_MAX_MPS`]. Left out: the
    /// engine's row for the name, else [`SURFACE_SOAK_DEFAULT_MPS`]. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soak_mps: Option<f64>,
    /// Manning's roughness of a sheet of water over the ground (`manning_n`): how fast water
    /// runs off it, as `(1/n) h^(5/3) sqrt(slope)` has it. Asphalt 0.012, gravel 0.025, grass
    /// 0.15, a ploughed field 0.2. [`SURFACE_MANNING_MIN_N`] to [`SURFACE_MANNING_MAX_N`].
    /// Left out: the engine's row for the name, else [`SURFACE_MANNING_DEFAULT_N`]. Not written
    /// when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manning_n: Option<f64>,
}

/// How fast a surface takes water once soaked where neither it nor the engine's row for its
/// material says, metres a second: a loam, on the game's clock (a puddle 5 cm deep drains
/// into it in half an hour).
pub const SURFACE_SOAK_DEFAULT_MPS: f64 = 1.5e-5;
/// Manning's roughness of a sheet over a surface where neither it nor the engine's row for its
/// material says.
pub const SURFACE_MANNING_DEFAULT_N: f64 = 0.05;

fn one() -> f64 {
    1.0
}

/// Soft ground for a wheel that sinks into it (`docs/design/vehicle-dynamics.md`, *Step 4*):
/// the constants of Bekker's pressure-sinkage relation `p = (k_c / b + k_phi) z^n`, with `z`
/// the sinkage and `b` the tyre's width, and of the soil's shear strength by Mohr-Coulomb,
/// `c + p tan(phi)`, which caps the grip a tyre finds. The table of the literature they
/// start from is Wong's (`vehicle-dynamics-research.md`, *4.4*); the engine's surfaces say
/// which row they take.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftGround {
    /// The sinkage exponent `n`, [`SOFT_SINKAGE_EXPONENT_MIN`] to
    /// [`SOFT_SINKAGE_EXPONENT_MAX`]: near 1 for sand, which pushes back harder the deeper the
    /// wheel goes; 0.1 to 0.5 for wet clay, which lets a wheel sink to where the pressure
    /// hardly rises. Default 0.5.
    #[serde(default = "default_n", skip_serializing_if = "is_default_n")]
    pub n: f64,
    /// `k_c`, pascals per metre to the `n + 1`: the cohesive part of the modulus, which a
    /// narrow tyre feels more (`k_c / b`). [`SOFT_K_C_MIN_PA`] to [`SOFT_MODULUS_MAX_PA`].
    /// Default 13 190.
    #[serde(default = "default_k_c", skip_serializing_if = "is_default_k_c")]
    pub k_c_pa: f64,
    /// `k_phi`, pascals per metre to the `n + 2`: the frictional part of the modulus, which
    /// a tyre's width does not change. [`SOFT_K_PHI_MIN_PA`] to [`SOFT_MODULUS_MAX_PA`].
    /// Default 692 150.
    #[serde(default = "default_k_phi", skip_serializing_if = "is_default_k_phi")]
    pub k_phi_pa: f64,
    /// The soil's cohesion `c`, pascals, 0 to [`SOFT_COHESION_MAX_PA`]: what it holds before
    /// any pressure does. Default 4 140.
    #[serde(
        default = "default_cohesion",
        skip_serializing_if = "is_default_cohesion"
    )]
    pub cohesion_pa: f64,
    /// The soil's angle of internal shear resistance `phi`, degrees, 0 to
    /// [`SOFT_FRICTION_ANGLE_MAX_DEG`]: its friction, which the pressure does not wear away.
    /// Default 13.
    #[serde(
        default = "default_friction_angle",
        skip_serializing_if = "is_default_friction_angle"
    )]
    pub friction_angle_deg: f64,
    /// How much deeper a wheel digs per unit of slip, metres, 0 to [`SOFT_SLIP_SINKAGE_MAX_M`]:
    /// a wheel that spins or slides packs the ground further than its load alone would.
    /// Default 0.03.
    #[serde(
        default = "default_slip_sinkage",
        skip_serializing_if = "is_default_slip_sinkage"
    )]
    pub slip_sinkage_m: f64,
    /// How fast a rut springs back, metres per second, 0 to [`SOFT_RECOVERY_MAX_MPS`]: a
    /// cell of the deformation layer recovers by this much a second, exactly. Default 0.0005
    /// (1.8 millimetres an hour).
    #[serde(
        default = "default_recovery",
        skip_serializing_if = "is_default_recovery"
    )]
    pub recovery_mps: f64,
    /// How much of its strength the ground loses when a cell of the runoff layer soaks it
    /// (`docs/design/run-water.md`, *Grip and footing*): `k_c`, `k_phi` and the cohesion
    /// times `1 - softening * wetness`, so `softening` is the share lost soaked. 0 to
    /// [`SOFT_SOFTENING_MAX`]. Sand 0.1 (its strength is its friction, which water barely
    /// touches); a ploughed field 0.4; mud and deep mud 0.5; a snow road 0.6 (wet snow is on
    /// its way to slush). Default 0.5. Not written when left out.
    #[serde(
        default = "default_softening",
        skip_serializing_if = "is_default_softening"
    )]
    pub softening: f64,
}

const DEFAULT_N: f64 = 0.7;
const DEFAULT_K_C_PA: f64 = 5.27e3;
const DEFAULT_K_PHI_PA: f64 = 1515.04e3;
const DEFAULT_COHESION_PA: f64 = 1.72e3;
const DEFAULT_FRICTION_ANGLE_DEG: f64 = 29.0;
const DEFAULT_SLIP_SINKAGE_M: f64 = 0.03;
const DEFAULT_RECOVERY_MPS: f64 = 0.0005;

/// How much of its strength soft ground loses when soaked where neither it nor the engine's
/// row says ([`SoftGround::softening`]): the engine's damp loam's, half, as every ground lost
/// before the ground said so itself (2026-12-21).
pub const DEFAULT_SOFTENING: f64 = 0.5;

fn default_n() -> f64 {
    DEFAULT_N
}
fn default_k_c() -> f64 {
    DEFAULT_K_C_PA
}
fn default_k_phi() -> f64 {
    DEFAULT_K_PHI_PA
}
fn default_cohesion() -> f64 {
    DEFAULT_COHESION_PA
}
fn default_friction_angle() -> f64 {
    DEFAULT_FRICTION_ANGLE_DEG
}
fn default_slip_sinkage() -> f64 {
    DEFAULT_SLIP_SINKAGE_M
}
fn default_recovery() -> f64 {
    DEFAULT_RECOVERY_MPS
}
fn default_softening() -> f64 {
    DEFAULT_SOFTENING
}
fn is_default_n(v: &f64) -> bool {
    *v == DEFAULT_N
}
fn is_default_k_c(v: &f64) -> bool {
    *v == DEFAULT_K_C_PA
}
fn is_default_k_phi(v: &f64) -> bool {
    *v == DEFAULT_K_PHI_PA
}
fn is_default_cohesion(v: &f64) -> bool {
    *v == DEFAULT_COHESION_PA
}
fn is_default_friction_angle(v: &f64) -> bool {
    *v == DEFAULT_FRICTION_ANGLE_DEG
}
fn is_default_slip_sinkage(v: &f64) -> bool {
    *v == DEFAULT_SLIP_SINKAGE_M
}
fn is_default_recovery(v: &f64) -> bool {
    *v == DEFAULT_RECOVERY_MPS
}
fn is_default_softening(v: &f64) -> bool {
    *v == DEFAULT_SOFTENING
}

impl SoftGround {
    /// The engine's `mud`, which every field left out takes: a damp loam (Wong's sandy loam
    /// at 15 % moisture), in which the default car's tyre sinks 3 cm and it drives on,
    /// slowly. A saturated clay of the same table (38 % moisture) has so little shear
    /// strength beside what its rut costs that the car could not move at all: that is
    /// `deep_mud`'s part.
    pub const MUD: SoftGround = SoftGround {
        n: DEFAULT_N,
        k_c_pa: DEFAULT_K_C_PA,
        k_phi_pa: DEFAULT_K_PHI_PA,
        cohesion_pa: DEFAULT_COHESION_PA,
        friction_angle_deg: DEFAULT_FRICTION_ANGLE_DEG,
        slip_sinkage_m: DEFAULT_SLIP_SINKAGE_M,
        recovery_mps: DEFAULT_RECOVERY_MPS,
        softening: DEFAULT_SOFTENING,
    };

    /// Dry sand (Wong's row): near 1 in `n`, a high angle of shear, little cohesion. It
    /// drains: soaked, it keeps nine tenths of its strength.
    pub const SAND: SoftGround = SoftGround {
        n: 1.1,
        k_c_pa: 0.99e3,
        k_phi_pa: 1528.43e3,
        cohesion_pa: 1.04e3,
        friction_angle_deg: 28.0,
        slip_sinkage_m: DEFAULT_SLIP_SINKAGE_M,
        recovery_mps: DEFAULT_RECOVERY_MPS,
        softening: 0.1,
    };

    /// A saturated loam a car sinks into to its axles (Wong's sandy loam at 22 % moisture).
    pub const DEEP_MUD: SoftGround = SoftGround {
        n: 0.2,
        k_c_pa: 2.56e3,
        k_phi_pa: 43.12e3,
        cohesion_pa: 1.38e3,
        friction_angle_deg: 38.0,
        slip_sinkage_m: DEFAULT_SLIP_SINKAGE_M,
        recovery_mps: DEFAULT_RECOVERY_MPS,
        softening: DEFAULT_SOFTENING,
    };

    /// A firm loam, tilled (Wong's sandy loam at 23 % moisture): a rut of 1.5 cm, and the
    /// ground on which a lower tyre pressure shows most. Soaked, it keeps three fifths.
    pub const PLOUGHED_FIELD: SoftGround = SoftGround {
        n: 0.4,
        k_c_pa: 11.42e3,
        k_phi_pa: 808.96e3,
        cohesion_pa: 9.65e3,
        friction_angle_deg: 35.0,
        slip_sinkage_m: DEFAULT_SLIP_SINKAGE_M,
        recovery_mps: DEFAULT_RECOVERY_MPS,
        softening: 0.4,
    };

    /// A snow road: snow packed by traffic, in which a car tyre sinks a couple of
    /// centimetres. No row of the literature's table fits: in natural snow cover this tyre
    /// sinks 40 cm. The exponent and the cohesion are the table's first snow row; the
    /// frictional modulus is an estimate for 2.3 cm at 220 kPa under the default car's wheel.
    /// Water standing on it means it is melting: soaked, it keeps two fifths.
    pub const SNOW: SoftGround = SoftGround {
        n: 1.6,
        k_c_pa: 4.37e3,
        k_phi_pa: 90.0e6,
        cohesion_pa: 1.03e3,
        friction_angle_deg: 19.7,
        slip_sinkage_m: DEFAULT_SLIP_SINKAGE_M,
        recovery_mps: 0.001,
        softening: 0.6,
    };

    /// `k_c / b + k_phi`, the modulus a tyre of width `b` sinks by, pascals per metre to the
    /// `n`, floored at [`SOFT_K_PHI_MIN_PA`]: a fit of the literature may come out small, and
    /// nothing sinks by nothing.
    pub fn modulus_pa(self, tyre_width_m: f64) -> f64 {
        let cohesive = if tyre_width_m.is_finite() && tyre_width_m > 0.0 {
            self.k_c_pa / tyre_width_m
        } else {
            0.0
        };
        (cohesive + self.k_phi_pa).max(SOFT_K_PHI_MIN_PA)
    }

    /// These constants, each the `share` of the way to `other`'s: 0 gives these, 1 the other's.
    /// What a wheel stands in where two grounds count together (`crate::soil::LooseSoil`).
    pub fn mix(self, other: SoftGround, share: f64) -> SoftGround {
        let between = |a: f64, b: f64| a + (b - a) * share;
        SoftGround {
            n: between(self.n, other.n),
            k_c_pa: between(self.k_c_pa, other.k_c_pa),
            k_phi_pa: between(self.k_phi_pa, other.k_phi_pa),
            cohesion_pa: between(self.cohesion_pa, other.cohesion_pa),
            friction_angle_deg: between(self.friction_angle_deg, other.friction_angle_deg),
            slip_sinkage_m: between(self.slip_sinkage_m, other.slip_sinkage_m),
            recovery_mps: between(self.recovery_mps, other.recovery_mps),
            softening: between(self.softening, other.softening),
        }
    }

    /// Checks the fields' ranges; `at` is where the ground sits in the document
    /// (`surfaces.mud`), so an error names `surfaces.mud.soft.n`.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        SoftGroundEntry::of(*self).validate(ctx, at)
    }

    /// The same ground wetted to `wetness` (0 to 1) by a cell of the runoff layer
    /// (`docs/design/run-water.md`, *Grip and footing*): its two moduli and its cohesion times
    /// `1 - softening * wetness`, as wet soil is, by the ground's own
    /// [`softening`](Self::softening): sand keeps nine tenths soaked, mud half, a snow road two
    /// fifths. The sinkage exponent, the angle of internal friction, the slip sinkage, the
    /// recovery and the softening are the same: a wet clay lets a wheel in deeper and holds
    /// it less. A wetness that is not finite or is negative weakens nothing; one past 1 soaks
    /// it. A softening that is not finite weakens nothing either.
    pub fn softened(self, wetness: f64) -> SoftGround {
        let wetness = if wetness.is_finite() {
            wetness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let softening = if self.softening.is_finite() {
            self.softening.clamp(0.0, SOFT_SOFTENING_MAX)
        } else {
            0.0
        };
        let share = 1.0 - softening * wetness;
        SoftGround {
            n: self.n,
            k_c_pa: self.k_c_pa * share,
            k_phi_pa: self.k_phi_pa * share,
            cohesion_pa: self.cohesion_pa * share,
            friction_angle_deg: self.friction_angle_deg,
            slip_sinkage_m: self.slip_sinkage_m,
            recovery_mps: self.recovery_mps,
            softening: self.softening,
        }
    }
}

impl Surface {
    /// Full grip, and the vehicle's own rolling resistance: what a material of neither table
    /// gives.
    pub const FULL: Surface = Surface {
        friction: 1.0,
        rolling_resistance: None,
        soft: None,
        soak_mps: None,
        manning_n: None,
    };

    /// A surface of a share `friction` and no rolling resistance of its own.
    pub const fn grip(friction: f64) -> Surface {
        Surface {
            friction,
            rolling_resistance: None,
            soft: None,
            soak_mps: None,
            manning_n: None,
        }
    }

    /// A soft surface: a share `friction`, the rolling resistance of a wheel in a rut, and
    /// the ground a wheel sinks into.
    pub const fn soft(friction: f64, rolling_resistance: f64, ground: SoftGround) -> Surface {
        Surface {
            friction,
            rolling_resistance: Some(rolling_resistance),
            soft: Some(ground),
            soak_mps: None,
            manning_n: None,
        }
    }

    /// A soft surface that says how it takes water: [`Surface::soft`] with `soak_mps` and
    /// `manning_n`.
    pub const fn soaking(
        friction: f64,
        rolling_resistance: f64,
        ground: SoftGround,
        soak_mps: f64,
        manning_n: f64,
    ) -> Surface {
        Surface {
            friction,
            rolling_resistance: Some(rolling_resistance),
            soft: Some(ground),
            soak_mps: Some(soak_mps),
            manning_n: Some(manning_n),
        }
    }

    /// The engine's numbers for a surface every world has, by the name of its material
    /// (`vehicle-dynamics-research.md`, *2.7*, after Gillespie 1992, chapter 4, and Wong 2008,
    /// chapter 3): `None` for any other name. Wet asphalt is dry asphalt on soaked ground, which
    /// the simulation reads from the environment ([`crate::Environment::ground_wetness`]).
    /// The rows say too how fast the ground takes water once soaked and how rough a sheet of
    /// water finds it (`docs/design/run-water.md`, *Grip and footing*): asphalt, concrete and
    /// ice take nothing, so any rain ponds on them; gravel and sand take a shower as it falls;
    /// the roughness is Manning's `n` as Engman lists it for overland flow (*Roughness
    /// coefficients for routing surface runoff*, 1986: concrete 0.011, bare sand 0.010, a
    /// gravelled surface 0.012, sparse vegetation 0.20).
    ///
    /// Mud, deep mud, sand, a ploughed field and snow are soft ([`Surface::soft`]): a wheel
    /// sinks into them and leaves a rut, and their rolling resistance is what a wheel in a
    /// rut pays. Before soft ground was modelled, mud and sand named 0.2: a stand-in for the
    /// sinkage, which is the rut's compaction now. The rows are chosen that the default car
    /// (1200 kg, rear wheels driven, tyres at 220 kPa) drives on mud, sand, a ploughed field
    /// and a snow road, and bogs down in deep mud.
    pub fn named(name: &str) -> Option<Surface> {
        let surface = match name {
            "asphalt" | "concrete" => Surface {
                friction: 1.0,
                rolling_resistance: Some(0.012),
                soft: None,
                soak_mps: Some(0.0),
                manning_n: Some(0.012),
            },
            "gravel" => Surface {
                friction: 0.6,
                rolling_resistance: Some(0.025),
                soft: None,
                soak_mps: Some(1.0e-4),
                manning_n: Some(0.025),
            },
            "grass" => Surface {
                friction: 0.45,
                rolling_resistance: Some(0.065),
                soft: None,
                soak_mps: Some(1.5e-5),
                manning_n: Some(0.15),
            },
            "mud" => Surface::soaking(0.6, 0.02, SoftGround::MUD, 5.0e-6, 0.10),
            "deep_mud" => Surface::soaking(0.8, 0.03, SoftGround::DEEP_MUD, 2.0e-6, 0.12),
            "sand" => Surface::soaking(0.55, 0.02, SoftGround::SAND, 1.0e-4, 0.020),
            "ploughed_field" => {
                Surface::soaking(0.75, 0.02, SoftGround::PLOUGHED_FIELD, 2.0e-5, 0.20)
            }
            "snow" => Surface::soaking(0.4, 0.015, SoftGround::SNOW, 1.0e-5, 0.030),
            "ice" => Surface {
                friction: 0.1,
                rolling_resistance: Some(0.01),
                soft: None,
                soak_mps: Some(0.0),
                manning_n: Some(0.010),
            },
            _ => return None,
        };
        Some(surface)
    }

    /// The same surface on ground of wetness `wetness`: its friction times
    /// `1 - wetness * [`RAIN_GRIP_LOSS`]`, its rolling resistance as it was. `wetness` is how
    /// wet the ground is, 0 to 1 ([`crate::Environment::ground_wetness`]): the environment's
    /// rain in a world of steady rain, less while a shower wets it, more while it dries.
    pub fn wet(self, wetness: f64) -> Surface {
        let wetness = if wetness.is_finite() {
            wetness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Surface {
            friction: self.friction * (1.0 - RAIN_GRIP_LOSS * wetness),
            rolling_resistance: self.rolling_resistance,
            soft: self.soft,
            soak_mps: self.soak_mps,
            manning_n: self.manning_n,
        }
    }

    /// Checks the fields' ranges; `at` is where the surface sits in the document
    /// (`surfaces.ice`), so an error names `surfaces.ice.friction`.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        if !(self.friction.is_finite()
            && self.friction > 0.0
            && self.friction <= SURFACE_FRICTION_MAX)
        {
            return Err(ctx.invalid(
                format!("{at}.friction"),
                self.friction,
                format!("it must be a finite number above 0 and at most {SURFACE_FRICTION_MAX}"),
            ));
        }
        if let Some(rolling) = self.rolling_resistance {
            ctx.range(
                format!("{at}.rolling_resistance"),
                rolling,
                0.0,
                SURFACE_ROLLING_RESISTANCE_MAX,
                "",
            )?;
        }
        if let Some(soft) = &self.soft {
            soft.validate(ctx, &format!("{at}.soft"))?;
        }
        if let Some(soak) = self.soak_mps {
            ctx.range(
                format!("{at}.soak_mps"),
                soak,
                0.0,
                SURFACE_SOAK_MAX_MPS,
                "",
            )?;
        }
        if let Some(n) = self.manning_n {
            ctx.range(
                format!("{at}.manning_n"),
                n,
                SURFACE_MANNING_MIN_N,
                SURFACE_MANNING_MAX_N,
                "",
            )?;
        }
        Ok(())
    }
}

/// How much of a surface's grip a soaked ground takes: wet asphalt keeps 0.7 of dry
/// (0.6 to 0.8 in the research's table).
pub const RAIN_GRIP_LOSS: f64 = 0.3;

/// A `soft` block of a document's table as the document keeps it: what it changes of a
/// ground's softness, field by field, with [`SoftGround`]'s names, units and ranges. A soil's
/// entry carries one for its loose state ([`crate::soil::SoilEntry::soft`]): a field left out
/// is the soil's own. A block that says nothing is not written. (A surface's own `soft`
/// block is a [`SoftGround`] whose defaults are the engine's mud's: it replaces whole.)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoftGroundEntry {
    /// The sinkage exponent `n`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<f64>,
    /// `k_c`, pascals per metre to the `n + 1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub k_c_pa: Option<f64>,
    /// `k_phi`, pascals per metre to the `n + 2`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub k_phi_pa: Option<f64>,
    /// The soil's cohesion `c`, pascals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cohesion_pa: Option<f64>,
    /// The soil's angle of internal shear resistance `phi`, degrees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friction_angle_deg: Option<f64>,
    /// How much deeper a wheel digs per unit of slip, metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slip_sinkage_m: Option<f64>,
    /// How fast a rut springs back, metres per second.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_mps: Option<f64>,
    /// The share of its strength the ground loses soaked ([`SoftGround::softening`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub softening: Option<f64>,
}

impl SoftGroundEntry {
    /// The entry that says every number of `ground`.
    pub fn of(ground: SoftGround) -> SoftGroundEntry {
        SoftGroundEntry {
            n: Some(ground.n),
            k_c_pa: Some(ground.k_c_pa),
            k_phi_pa: Some(ground.k_phi_pa),
            cohesion_pa: Some(ground.cohesion_pa),
            friction_angle_deg: Some(ground.friction_angle_deg),
            slip_sinkage_m: Some(ground.slip_sinkage_m),
            recovery_mps: Some(ground.recovery_mps),
            softening: Some(ground.softening),
        }
    }

    /// Whether the entry says nothing.
    pub fn is_empty(&self) -> bool {
        *self == SoftGroundEntry::default()
    }

    /// The entry over `base`: every field the entry gives, else the base's.
    pub(crate) fn over(&self, base: SoftGround) -> SoftGround {
        SoftGround {
            n: self.n.unwrap_or(base.n),
            k_c_pa: self.k_c_pa.unwrap_or(base.k_c_pa),
            k_phi_pa: self.k_phi_pa.unwrap_or(base.k_phi_pa),
            cohesion_pa: self.cohesion_pa.unwrap_or(base.cohesion_pa),
            friction_angle_deg: self.friction_angle_deg.unwrap_or(base.friction_angle_deg),
            slip_sinkage_m: self.slip_sinkage_m.unwrap_or(base.slip_sinkage_m),
            recovery_mps: self.recovery_mps.unwrap_or(base.recovery_mps),
            softening: self.softening.unwrap_or(base.softening),
        }
    }

    /// Every number the entry gives in range ([`SoftGround`]'s); `at` is where the block sits
    /// in the document (`surfaces.mud.soft`, `soils.sand.soft`), so an error names
    /// `soils.sand.soft.n`.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        let number = |field: &str, v: Option<f64>, min: f64, max: f64| match v {
            Some(v) => ctx.range(format!("{at}.{field}"), v, min, max, ""),
            None => Ok(()),
        };
        number(
            "n",
            self.n,
            SOFT_SINKAGE_EXPONENT_MIN,
            SOFT_SINKAGE_EXPONENT_MAX,
        )?;
        number("k_c_pa", self.k_c_pa, SOFT_K_C_MIN_PA, SOFT_MODULUS_MAX_PA)?;
        number(
            "k_phi_pa",
            self.k_phi_pa,
            SOFT_K_PHI_MIN_PA,
            SOFT_MODULUS_MAX_PA,
        )?;
        number("cohesion_pa", self.cohesion_pa, 0.0, SOFT_COHESION_MAX_PA)?;
        number(
            "friction_angle_deg",
            self.friction_angle_deg,
            0.0,
            SOFT_FRICTION_ANGLE_MAX_DEG,
        )?;
        number(
            "slip_sinkage_m",
            self.slip_sinkage_m,
            0.0,
            SOFT_SLIP_SINKAGE_MAX_M,
        )?;
        number(
            "recovery_mps",
            self.recovery_mps,
            0.0,
            SOFT_RECOVERY_MAX_MPS,
        )?;
        number("softening", self.softening, 0.0, SOFT_SOFTENING_MAX)?;
        Ok(())
    }
}

impl World {
    /// The surface a tyre finds where the world is made of `material` (`None`: of nothing it
    /// names): the world's `surfaces` entry of that name, else the engine's
    /// ([`Surface::named`]), else [`Surface::FULL`].
    pub fn surface(&self, material: Option<&str>) -> Surface {
        material
            .and_then(|name| {
                self.surfaces
                    .get(name)
                    .copied()
                    .or_else(|| Surface::named(name))
            })
            .unwrap_or(Surface::FULL)
    }

    /// The soft ground a wheel sinks into where the world is made of `material`, `None` for
    /// firm ground and for anything that names no surface: the `soft` block of the surface
    /// a tyre finds there, rain or not.
    pub fn soft_ground(&self, material: Option<&str>) -> Option<SoftGround> {
        self.surface(material).soft
    }

    /// The `surfaces` table: at most [`crate::limits::MAX_SURFACES`], every name a plain
    /// name, every surface's fields in range. A name need not be in `materials`: a surface
    /// is named where a projectile never meets it.
    pub(crate) fn check_surfaces(&self) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.surfaces.len() > crate::limits::MAX_SURFACES {
            return Err(ctx.invalid(
                "surfaces",
                format!("a table of {}", self.surfaces.len()),
                format!(
                    "a world defines at most {} surfaces",
                    crate::limits::MAX_SURFACES
                ),
            ));
        }
        for (name, surface) in &self.surfaces {
            if !is_material_name(name) {
                return Err(ctx.invalid(
                    "surfaces",
                    name,
                    format!(
                        "a surface's name is 1 to {MAX_MATERIAL_NAME_CHARS} ASCII letters, \
                         digits, `-` and `_`, such as \"concrete_block\""
                    ),
                ));
            }
            surface.validate(ctx, &format!("surfaces.{name}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_surfaces_are_the_research_table_and_any_other_name_is_no_surface() {
        for (name, friction, rolling) in [
            ("asphalt", 1.0, 0.012),
            ("concrete", 1.0, 0.012),
            ("gravel", 0.6, 0.025),
            ("grass", 0.45, 0.065),
            ("mud", 0.6, 0.02),
            ("deep_mud", 0.8, 0.03),
            ("sand", 0.55, 0.02),
            ("ploughed_field", 0.75, 0.02),
            ("snow", 0.4, 0.015),
            ("ice", 0.1, 0.01),
        ] {
            let surface = Surface::named(name).unwrap();
            assert_eq!(
                (surface.friction, surface.rolling_resistance),
                (friction, Some(rolling)),
                "{name}"
            );
        }
        assert_eq!(Surface::named("Asphalt"), None);
        assert_eq!(Surface::named("steel"), None);
        assert_eq!(Surface::named(""), None);
    }

    fn world(json: &str) -> Result<World, WorldError> {
        let json = if json.is_empty() {
            String::new()
        } else {
            format!(", {json}")
        };
        World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1{json}}}"#
        ))
    }

    #[test]
    fn a_world_s_surfaces_are_read_by_name_override_the_engine_s_and_write_only_when_given() {
        let plain = world("").unwrap();
        assert_eq!(plain.surfaces.len(), 0);
        assert!(
            !plain.to_json().unwrap().contains("surfaces"),
            "a world without surfaces writes none"
        );
        assert_eq!(plain.surface(Some("ice")), Surface::named("ice").unwrap());
        assert_eq!(plain.surface(Some("steel")), Surface::FULL);
        assert_eq!(plain.surface(None), Surface::FULL);

        let own = world(
            r#""surfaces": {"ice": {"friction": 0.2}, "steel": {"rolling_resistance": 0.03}}"#,
        )
        .unwrap();
        let ice = own.surface(Some("ice"));
        // The world's entry replaces the engine's whole: its ice rolls as the vehicle says.
        assert_eq!((ice.friction, ice.rolling_resistance), (0.2, None));
        let steel = own.surface(Some("steel"));
        assert_eq!(
            (steel.friction, steel.rolling_resistance),
            (1.0, Some(0.03))
        );
        assert_eq!(
            own.surface(Some("gravel")),
            Surface::named("gravel").unwrap()
        );
        let text = own.to_json().unwrap();
        let written: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            written["surfaces"],
            serde_json::json!({"ice": {"friction": 0.2}, "steel": {"rolling_resistance": 0.03}}),
            "{text}"
        );
        assert_eq!(World::from_json(&text).unwrap().surfaces, own.surfaces);
    }

    #[test]
    fn a_surface_out_of_range_or_misnamed_is_refused_by_name() {
        let error = world(r#""surfaces": {"ice": {"friction": 0.0}}"#).unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains("surfaces.ice.friction") && text.contains("0"),
            "{text}"
        );
        let error = world(r#""surfaces": {"mud": {"friction": 6.0}}"#).unwrap_err();
        assert!(
            error.to_string().contains("surfaces.mud.friction"),
            "{error}"
        );
        let error = world(r#""surfaces": {"mud": {"rolling_resistance": 1.5}}"#).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("surfaces.mud.rolling_resistance"),
            "{error}"
        );
        let error = world(r#""surfaces": {"wet mud": {"friction": 0.2}}"#).unwrap_err();
        assert!(error.to_string().contains("surfaces"), "{error}");
        let error = world(r#""surfaces": {"ice": {"grip": 0.2}}"#).unwrap_err();
        assert!(error.to_string().contains("grip"), "{error}");
    }

    #[test]
    fn rain_takes_a_share_of_the_grip_and_leaves_the_rolling_resistance() {
        let ice = Surface::named("ice").unwrap();
        let wet = ice.wet(1.0);
        assert!((wet.friction - 0.07).abs() < 1e-12, "{}", wet.friction);
        assert_eq!(wet.rolling_resistance, Some(0.01));
        assert_eq!(ice.wet(0.0), ice);
        assert_eq!(ice.wet(f64::NAN), ice);
        assert_eq!(ice.wet(5.0), wet);
    }

    #[test]
    fn the_soft_surfaces_are_wong_s_rows_and_the_rest_are_firm() {
        for name in ["asphalt", "concrete", "gravel", "grass", "ice"] {
            assert_eq!(Surface::named(name).unwrap().soft, None, "{name}");
        }
        let mud = Surface::named("mud").unwrap();
        assert_eq!(mud.soft, Some(SoftGround::MUD));
        assert_eq!(
            mud.soft.unwrap().modulus_pa(0.205),
            5.27e3 / 0.205 + 1515.04e3
        );
        assert_eq!(
            Surface::named("deep_mud").unwrap().soft,
            Some(SoftGround::DEEP_MUD)
        );
        assert_eq!(Surface::named("sand").unwrap().soft, Some(SoftGround::SAND));
        assert_eq!(
            Surface::named("ploughed_field").unwrap().soft,
            Some(SoftGround::PLOUGHED_FIELD)
        );
        let snow = Surface::named("snow").unwrap();
        assert_eq!(snow.soft, Some(SoftGround::SNOW));
        // The same under rain, the rut left as it was.
        assert_eq!(mud.wet(0.5).soft, mud.soft);
    }

    #[test]
    fn a_soft_block_is_read_with_its_defaults_and_writes_only_what_is_given() {
        let own = world(
            r#""surfaces": {"clay": {"friction": 0.4, "soft": {"n": 0.7, "k_phi_pa": 300000}}}"#,
        )
        .unwrap();
        let clay = own.surface(Some("clay"));
        let soft = clay.soft.unwrap();
        assert_eq!((soft.n, soft.k_phi_pa), (0.7, 300000.0));
        // Left out: the engine's mud's values.
        assert_eq!(
            (
                soft.k_c_pa,
                soft.cohesion_pa,
                soft.friction_angle_deg,
                soft.slip_sinkage_m,
                soft.recovery_mps
            ),
            (5.27e3, 1.72e3, 29.0, 0.03, 0.0005)
        );
        // A world's entry replaces the engine's whole: its mud with no block is firm ground.
        let firm = world(r#""surfaces": {"mud": {"friction": 0.35}}"#).unwrap();
        assert_eq!(firm.soft_ground(Some("mud")), None);
        assert_eq!(own.soft_ground(Some("mud")), Some(SoftGround::MUD));
        assert_eq!(own.soft_ground(Some("steel")), None);
        assert_eq!(own.soft_ground(None), None);
        let text = own.to_json().unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        // Only what was given is written: the rest is the block's defaults.
        assert_eq!(
            json["surfaces"]["clay"]["soft"],
            serde_json::json!({"k_phi_pa": 300000.0})
        );
        assert_eq!(World::from_json(&text).unwrap().surfaces, own.surfaces);
        // Everything left out is `{}`: the engine's mud writes its block so.
        let mud = world(r#""surfaces": {"mud": {"soft": {}}}"#).unwrap();
        assert_eq!(mud.surface(Some("mud")).soft, Some(SoftGround::MUD));
        let json: serde_json::Value = serde_json::from_str(&mud.to_json().unwrap()).unwrap();
        assert_eq!(json["surfaces"]["mud"]["soft"], serde_json::json!({}));
    }

    #[test]
    fn a_soft_block_out_of_range_is_refused_by_field() {
        for (block, field) in [
            (r#"{"n": 0.0}"#, "surfaces.clay.soft.n"),
            (r#"{"n": 4.0}"#, "surfaces.clay.soft.n"),
            (r#"{"k_c_pa": -5.0}"#, "surfaces.clay.soft.k_c_pa"),
            (r#"{"k_phi_pa": 0.0}"#, "surfaces.clay.soft.k_phi_pa"),
            (r#"{"cohesion_pa": -1.0}"#, "surfaces.clay.soft.cohesion_pa"),
            (
                r#"{"friction_angle_deg": 95.0}"#,
                "surfaces.clay.soft.friction_angle_deg",
            ),
            (
                r#"{"slip_sinkage_m": 2.0}"#,
                "surfaces.clay.soft.slip_sinkage_m",
            ),
            (
                r#"{"recovery_mps": 1.0}"#,
                "surfaces.clay.soft.recovery_mps",
            ),
        ] {
            let json = format!(r#""surfaces": {{"clay": {{"soft": {block}}}}}"#);
            let error = world(&json).unwrap_err();
            assert!(error.to_string().contains(field), "{field}: {error}");
        }
        // An unknown member is refused, as everywhere.
        let error = world(r#""surfaces": {"clay": {"soft": {"k": 1.0}}}"#).unwrap_err();
        assert!(error.to_string().contains("k"), "{error}");
        // A fit of the literature may come out small: the modulus a tyre sinks by is
        // floored, never nothing.
        let soil = SoftGround {
            k_c_pa: 0.0,
            k_phi_pa: 1.0,
            ..SoftGround::MUD
        };
        assert_eq!(soil.modulus_pa(0.2), 1.0);
        assert_eq!(soil.modulus_pa(0.0), 1.0);
    }
}
