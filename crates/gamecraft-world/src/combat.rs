//! The components of fighting: `launcher` (something that fires projectiles), `health` (what
//! a hit takes away) and `behaviour` (a small state machine that patrols, reacts and fires).
//! They name no weapon or soldier: a pack fills them in for a rifle, a bow or a mortar
//! (`docs/design/ballistics.md`).

use crate::attachments::Attachment;
use crate::error::Ctx;
use crate::limits::{
    AIM_ERROR_MAX_MRAD, BALLISTIC_COEFFICIENT_MAX, BEHAVIOUR_PACE_MIN, BEHAVIOUR_RANGE_MAX_M,
    BEHAVIOUR_TIME_MAX_S, BLEED_DOWN_SHARE_MAX, BLEED_DOWN_SHARE_MIN, BLOOD_VOLUME_MAX_ML,
    BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, COVER_SEARCH_MAX_M, COVER_TRIES_MAX, DAMAGE_PER_JOULE_MAX,
    DISPERSION_MAX_MRAD, EJECT_SPEED_MAX_MPS, EJECT_SPIN_MAX_RPS, EJECT_SPREAD_MAX_DEG,
    FRAGMENTS_MAX, HEALTH_MAX, INCAPACITATION_BLEED_OUT_MAX_S, INCAPACITATION_DAMAGE_MAX,
    LAUNCHER_TIME_MAX_S, LEVEL_MAX_DB, LOOSE_LIFE_MAX_S, LOOSE_PART_STATE_MAX_CHARS, MAGAZINE_MAX,
    MAX_COORDINATE_M, MAX_FLIGHT_MAX_S, MAX_NAME_CHARS, MAX_ROUTE_POINTS, MOUNT_FACTOR_MIN,
    MUZZLE_VELOCITY_MAX_MPS, PENETRATION_MAX_MM, PENETRATION_REF_MPS_MAX, PENETRATION_REF_MPS_MIN,
    PENETRATOR_MAX, PROJECTILE_DIAMETER_MAX_MM, PROJECTILE_MASS_MAX_KG, RECOIL_MAX_MRAD,
    REST_FACTOR_MAX, SELECT_RULES_MAX, SHAPE_SIZE_MAX_M, SIGHT_HEIGHT_MAX_M, SOUND_RANGE_MAX_M,
    TISSUE_DEPTH_MAX_M, ZERO_RANGE_MAX_M,
};
use crate::{Ammo, AmmoRun, WorldError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

fn is_false(v: &bool) -> bool {
    !*v
}

/// The default of [`Launcher::penetrator`] (a plain lead-core ball round) and of the shares of
/// a [`Rest`] (all of it).
fn one() -> f64 {
    1.0
}

/// Bit equality: only the exact default is left out.
fn is_one(v: &f64) -> bool {
    v.to_bits() == 1.0f64.to_bits()
}

/// Bit equality: only the exact 0 is left out.
fn is_zero(v: &f64) -> bool {
    v.to_bits() == 0.0f64.to_bits()
}

/// `value` must be finite, above 0 and at most `max`.
/// The penetration card of a round: how far it goes into rolled homogeneous armour, in
/// millimetres, at the speed `ref_mps`, metres per second ([`Launcher::penetration_mm`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Penetration {
    /// Millimetres of rolled homogeneous armour equivalent at `ref_mps`.
    pub mm: f64,
    /// The speed the card holds at, metres per second.
    pub ref_mps: f64,
}

impl Penetration {
    /// The card's penetration at `speed_mps`, millimetres: `mm x (speed / ref_mps)^2`. Never
    /// negative or non-finite: a speed that is not a number, or a card whose reference speed
    /// is not above 0, penetrates nothing.
    pub fn at(self, speed_mps: f64) -> f64 {
        if !(self.mm.is_finite() && self.ref_mps.is_finite() && self.ref_mps > 0.0) {
            return 0.0;
        }
        let share = speed_mps / self.ref_mps;
        if share.is_finite() {
            (self.mm * share * share).max(0.0)
        } else {
            0.0
        }
    }
}

/// Checks a round's penetration card: both of its fields together, each within its range,
/// or neither. A launcher's and an ammunition round's are checked the same way, with the
/// field names `mm_field` and `ref_field` name.
pub(crate) fn validate_penetration(
    ctx: Ctx,
    mm_field: &str,
    ref_field: &str,
    mm: Option<f64>,
    ref_mps: Option<f64>,
) -> Result<(), WorldError> {
    let Some(mm) = mm else {
        if let Some(ref_mps) = ref_mps {
            return Err(ctx.invalid(
                ref_field,
                ref_mps,
                format!(
                    "it needs `{mm_field}`: a round's penetration is given at a speed, both \
                     together; give `{mm_field}` too, or leave `{ref_field}` out"
                ),
            ));
        }
        return Ok(());
    };
    above_zero(
        ctx,
        mm_field,
        mm,
        PENETRATION_MAX_MM,
        " millimetres of rolled homogeneous armour equivalent",
    )?;
    let Some(ref_mps) = ref_mps else {
        return Err(ctx.invalid(
            mm_field,
            mm,
            format!(
                "it needs `{ref_field}`: a round's penetration is given at a speed, both \
                 together; give `{ref_field}` too, or leave `{mm_field}` out"
            ),
        ));
    };
    above_zero(
        ctx,
        ref_field,
        ref_mps,
        PENETRATION_REF_MPS_MAX,
        " metres per second",
    )?;
    if ref_mps < PENETRATION_REF_MPS_MIN {
        return Err(ctx.invalid(
            ref_field,
            ref_mps,
            format!(
                "it must be at least {PENETRATION_REF_MPS_MIN} metres per second: the speed the \
                 round's penetration is given at"
            ),
        ));
    }
    Ok(())
}

fn above_zero(ctx: Ctx, field: &str, value: f64, max: f64, unit: &str) -> Result<(), WorldError> {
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

/// Something that fires projectiles: a rifle, a bow, a thrown stone, a mortar. On a character
/// it fires while the input holds `fire`; on anything else with `sim.fire`.
///
/// The projectile is a point mass flown by the simulation with gravity and drag; its drag is the
/// G7 reference drag function scaled by `ballistic_coefficient`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Launcher {
    /// Speed of the launcher's own projectile leaving the muzzle, metres per second, above 0
    /// and at most 3000: as it is, or at `barrel_m` where its own card says at which
    /// `reference_barrel_m` the number holds and how it changes
    /// ([`Launcher::own_muzzle_velocity_mps`]). A launcher that names ammunition fires the
    /// round's card instead, at the launcher's barrel. Default 800.
    pub muzzle_velocity_mps: f64,
    /// Mass of one projectile, kilograms, above 0 and at most 1000. Default 0.01.
    pub mass_kg: f64,
    /// G7 ballistic coefficient in kilograms per square metre: the mass over (the form factor
    /// times the reference area, pi d^2 / 4). From the usual G7 figure in lb/in^2 multiply by
    /// 703.07 * 4 / pi = 895.2. Above 0 and at most 100000. Default 200.
    pub ballistic_coefficient: f64,
    /// Spread of the shots, milliradians (the radius of a uniform cone), 0 to 500. Default 0.5.
    pub dispersion_mrad: f64,
    /// Seconds between two shots while firing is held, above 0 and at most 3600. Default 0.1.
    pub rate_s: f64,
    /// Shots before a reload, 1 to 100000. Default 10.
    pub magazine: u32,
    /// Seconds a reload takes once the magazine is empty, 0 to 3600. Default 2.5.
    pub reload_s: f64,
    /// Damage per joule of the projectile's kinetic energy at the hit, 0 to 1e6. Default 0.05.
    pub damage_per_joule: f64,
    /// Height above the entity's position of the point its shots are aimed from, its sight
    /// line, metres, 0 to 10000. A character aims from its eyes (`eye_height_m`) instead. The
    /// bore, where the projectile leaves, is `sight_height_m` below it. Default 1.5.
    pub muzzle_height_m: f64,
    /// Longest flight of a projectile, seconds, above 0 and at most 600; it ends without a hit
    /// after that. Default 10.
    pub max_flight_s: f64,
    /// Distance from the muzzle within which characters hear a shot, metres, 0 to 100000.
    /// Default 500.
    pub sound_range_m: f64,
    /// Height of the sight line over the bore, metres, 0 to 1: the projectile leaves this far
    /// below the point the launcher aims from (a character's eyes), as the bore of a rifle
    /// lies below its sights (`docs/design/ballistics.md`, *The sight*). Left out: the bore is
    /// that point itself, as it always was. Each of this and `zero_m` acts on its own. Written
    /// only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sight_height_m: Option<f64>,
    /// The far zero, metres, above 0 and at most 2000: the range at which the shot crosses the
    /// sight line again in still standard air (15 C, sea level), reached by raising the bore
    /// over the aim by the elevation solved for this launcher's round, sight height and zero.
    /// Left out: the bore follows the aim (raised by nothing). A zero beyond what the round
    /// reaches raises nothing. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero_m: Option<f64>,
    /// Diameter of the projectile, millimetres, above 0 and at most 1000: the front it meets a
    /// material with (`docs/design/ballistics.md`). A round with it goes through what its
    /// energy lets it, and bounces off a surface it meets at a grazing angle; without it the
    /// round stops at the first thing it meets, as every round did before materials. Left out:
    /// not said. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    /// How well the round gets through hard materials (steel, concrete, masonry), where mass
    /// per front area says more than energy: a factor its energy counts with there, 0 to 100.
    /// 1 is a lead-core ball round; a light round with a steel tip 0.6, a steel-core round 1.9,
    /// an armour-piercing core 3. Soft materials take energy only. Default 1; written only when
    /// it is not 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub penetrator: f64,
    /// How far the round goes through a body's tissue before it stops, metres, above 0 and at
    /// most 5: its own depth, measured in gelatin (a 5.56 with a steel tip 0.25, a steel-core
    /// 7.62x39 0.60, a 7.62 NATO ball 0.65). A round with it goes through a limb, a body and
    /// on into what is behind, leaving its energy in proportion to its path; without it it
    /// stops in the first zone of a body it enters, as every round did before hit zones. Left
    /// out: not said. Not written when left out (`docs/design/ballistics.md`, *Bodies*).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tissue_depth_m: Option<f64>,
    /// The round's penetration of armour, millimetres of rolled homogeneous armour
    /// equivalent at the speed `penetration_ref_mps` names: its card. Against armour the
    /// round goes as far as `penetration_mm x (speed / penetration_ref_mps)^2`, the same
    /// rule as through a material, by its energy (`docs/design/physics.md`, *Vehicle
    /// damage*); above 0 and at most 1000. Needs `penetration_ref_mps`. Left out: the round
    /// goes through no armour. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penetration_mm: Option<f64>,
    /// The speed the round's penetration is given at, metres per second, above 0 and at most
    /// 3000. Needs `penetration_mm`. Left out with it. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub penetration_ref_mps: Option<f64>,
    /// The parts of the weapon that hold a pose the simulation chooses between clips: a port
    /// cover opened by the first shot, a bolt carrier held back on an empty magazine, a
    /// selector that follows the fire mode (`docs/design/clips.md`, *Held part states*). Their
    /// states are simulation state, in the state hash only while a launcher declares them.
    /// Left out, the weapon has none and every hash stays as it was. Written only when set.
    /// Default none. Boxed, as `ejects` and `drops` are: a launcher is a component, and the
    /// component enum stays small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Box<Parts>>,
    /// What the launcher throws out of a socket on every shot: a spent case out of the
    /// ejection port, a loose part of the simulation that falls and rests
    /// (`docs/design/clips.md`, *Loose parts*). Left out, nothing comes loose. Written only
    /// when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ejects: Option<Box<Ejects>>,
    /// What the launcher lets fall on an empty reload: its magazine at the well. Left out,
    /// nothing is dropped. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drops: Option<Box<Drops>>,
    /// Sound pressure level of a shot at 1 m from the muzzle, decibels, 0 to 200. Left out:
    /// [`Launcher::DEFAULT_SHOT_DB`], the 160 of a rifle of about 5.56 to 7.62 mm (other
    /// calibres: `docs/design/sound.md`); a suppressor is a mount's `silences_db`. Only a
    /// world with `sound` settings hears a shot by it: without them a shot is heard within
    /// `sound_range_m`, whatever this says. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_db: Option<f64>,
    /// How the round breaks up in a body (`docs/design/ballistics.md`, *Bodies*): a
    /// small-calibre round that, fast enough, yaws and breaks at its cannelure after some
    /// centimetres of tissue. Left out, the round holds together, as every round did before.
    /// Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragmentation: Option<Fragmentation>,
    /// The sound event of this launcher's shot, the name of one in a pack's `sounds.events`
    /// (`rifle.shot`): the layers the window mixes where it hears the shot
    /// (`docs/design/sound.md`, *Layers*). Left out: the one sample of the pack's
    /// `sounds.blast` for the weapon, as before. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_event: Option<String>,
    /// The fire modes the launcher has, in the order the `fire_mode` action steps through them
    /// (`safe`, `semi`, `burst`, `auto`), each at most once: 1 to 4. It starts on
    /// [`start_mode`](Self::start_mode), else on the first. Without a `fire_modes` a launcher
    /// fires while `fire` is held, as every launcher did before modes, and `fire_mode`
    /// changes nothing. A declared selector lever ([`Parts::selector`]) follows the mode.
    /// Left out: not said. Not written when left out (`docs/design/ballistics.md`, *Fire
    /// modes and zeroes*).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_modes: Option<Vec<FireMode>>,
    /// The fire mode the launcher starts on: one of `fire_modes`, so a list may keep its
    /// selector's own order (safe first) and the character still fires in the mode it is
    /// meant to. Left out: the first of `fire_modes`. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_mode: Option<FireMode>,
    /// Shots of one press in the `burst` mode, 1 to 1000. Default
    /// [`Launcher::DEFAULT_BURST_SHOTS`], 3. Written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_shots: Option<u32>,
    /// The settings of the sight's zero, metres, 1 to [`ZERO_SETTINGS_MAX`], each above 0 and
    /// at most 2000 and each further than the one before: the `zero_up` and `zero_down`
    /// actions step through them and the bore is raised over the aim by the elevation of the
    /// one chosen. A character starts on the setting that is its `zero_m` when the list has
    /// it, else on the first. Left out: `zero_m` alone, fixed. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zeros_m: Option<Vec<f64>>,
    /// Default ammunition id, when the projectile is defined by a catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ammo: Option<String>,
    /// Runs of ammunition in firing order, without repetition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loadout: Option<Vec<AmmoRun>>,
    /// Runs of ammunition in firing order, repeated through the magazine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<Vec<AmmoRun>>,
    /// Whether the weapon keeps one round in its chamber besides the magazine's (a 30-round
    /// magazine and one in the chamber make 31): fired first, fed from the magazine again
    /// after every shot. Only a fed launcher, one on an item with a magazine well, has a
    /// chamber (`docs/design/inventory.md`, *Weapons*); the simulation reports the round as
    /// `chambered`. Written only when set. Default false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub chamber: bool,
    /// Seconds a reload takes when the weapon is empty (no round in the magazine or the
    /// chamber), 0 to 3600; a reload of a weapon with rounds left takes `reload_s`. Left out:
    /// `reload_s` for both. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_empty_s: Option<f64>,
    /// The recoil of a shot: the kick it gives the aim, up and sideways, and how the kick
    /// comes back (`docs/design/ballistics.md`, *Recoil*). Left out: a shot leaves along the
    /// aim and kicks nothing, as every launcher did before recoil. Written only when set.
    /// Boxed, as `parts` and `ejects` are, to keep the component small. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recoil: Option<Box<Recoil>>,
    /// What a rest leaves of the kick and of the sway while whoever holds the weapon is still
    /// in one of its stances: a bipod or the ground under a machine gun fired prone
    /// (`docs/design/ballistics.md`, *A rested weapon*). Left out: the weapon handles in every
    /// stance as it does from the shoulder, as every launcher did before. Written only when
    /// set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<Box<Rest>>,
    /// Seconds the weapon takes to come up, from lowered (`sim.input`'s `raise_held`) or
    /// from the run's pose, above 0 and at most [`LAUNCHER_TIME_MAX_S`]; nothing fires until
    /// it is up, and a shot asked meanwhile fires once it is (`docs/design/held-weapon.md`,
    /// *Lowered on a toggle*). Left out: 0.25 s. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raise_s: Option<f64>,
    /// The length of its rifled barrel, metres, above 0 and at most 20: the barrel its shot's
    /// speed is taken at, where the round's card says at which barrel its number holds and how
    /// it changes (`docs/design/ballistics.md`, *The barrel*). A suppressor or a muzzle device
    /// adds no rifled length: only a longer barrel by the maker does. Left out: the card's
    /// reference barrel, so the shot leaves at the speed it always did, bit for bit. Written
    /// only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barrel_m: Option<f64>,
    /// The barrel the launcher's own `muzzle_velocity_mps` is given at, metres, above 0 and at
    /// most 20: as a catalog round's `reference_barrel_m` is for its card
    /// ([`Ammo::reference_barrel_m`]). It counts for the launcher's own round only (a launcher
    /// that names ammunition fires the round's card, its reference and its change). Left out,
    /// or set without `velocity_per_barrel_m`: the round's speed does not change with the
    /// barrel. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_barrel_m: Option<f64>,
    /// How much the speed of the launcher's own round changes per metre of barrel, metres per
    /// second per metre, signed, from `reference_barrel_m` (as a card's
    /// `velocity_per_barrel_m`). Needs `reference_barrel_m`. Left out: the speed does not
    /// change with the barrel. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity_per_barrel_m: Option<f64>,
}

/// Most weapons a character can carry.
pub const WEAPON_SLOTS_MAX: usize = 8;

/// The seconds a weapon takes to come up from lowered or from the run's pose when its
/// `raise_s` says nothing (0.25 s).
pub const RAISE_S: f64 = 0.25;
/// Most characters in a weapon slot's name.
pub const WEAPON_NAME_MAX_CHARS: usize = 32;

/// The default of [`WeaponSlot::switch_s`].
fn default_switch_s() -> f64 {
    WeaponSlot::DEFAULT_SWITCH_S
}

/// Whether a slot's `switch_s` is exactly the default: only then is it left out.
fn is_default_switch_s(v: &f64) -> bool {
    v.to_bits() == WeaponSlot::DEFAULT_SWITCH_S.to_bits()
}

/// One named carried weapon and its optional visual placement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeaponSlot {
    /// A unique name of 1 to 32 characters.
    pub name: String,
    /// The projectile launcher carried in this slot.
    pub launcher: Launcher,
    /// Optional model asset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Optional socket used while held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_socket: Option<String>,
    /// Optional socket used while stowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stowed_socket: Option<String>,
    /// What is mounted on the slot's model's own sockets, in the order given, exactly as a
    /// `model` component's `attachments` ([`crate::attachments`]): the slot's model is drawn as
    /// a model with its attachments, in the hands and stowed, and what its mounts declare of
    /// `recoil_scale`, `sway_scale` and `aim_zoom` changes the shots fired from this slot and
    /// the view that aims them, as a `model`'s do (`design/attachments.md`, *What an
    /// attachment changes about its weapon*). What they silence is not read from here yet
    /// (`design/attachments.md`, *Open*). Default none; written only when there is one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// How long switching to this slot takes, seconds, above 0 and at most
    /// [`WeaponSlot::SWITCH_S_MAX`]: from the tick the simulation takes a `weapon` input
    /// naming this slot to the tick the slot's launcher can fire, during which the character
    /// fires nothing (`gamecraft-sim` crate docs, *Carried weapons*). The slot drawn gives
    /// the number: a sidearm is drawn faster than a rifle. Written only when it is not the
    /// default.
    #[serde(
        default = "default_switch_s",
        skip_serializing_if = "is_default_switch_s"
    )]
    pub switch_s: f64,
}

impl WeaponSlot {
    /// How long a switch takes where a slot says nothing ([`WeaponSlot::switch_s`]): an
    /// **estimate**, to be matched by a play test.
    pub const DEFAULT_SWITCH_S: f64 = 0.8;
    /// The most seconds a switch to a slot may take.
    pub const SWITCH_S_MAX: f64 = 60.0;
}

/// Named weapons carried by a character, with the active slot's index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapons {
    /// One to eight uniquely named slots.
    pub slots: Vec<WeaponSlot>,
    /// The active slot, default 0.
    #[serde(default)]
    pub active: usize,
}

impl Weapons {
    /// The active launcher. Invalid, unvalidated data falls back to the first slot or a
    /// default launcher if the list is empty; world validation rejects both cases.
    pub fn active_launcher(&self) -> &Launcher {
        static DEFAULT: LazyLock<Launcher> = LazyLock::new(Launcher::default);
        self.slots
            .get(self.active)
            .or_else(|| self.slots.first())
            .map_or(&DEFAULT, |slot| &slot.launcher)
    }

    /// The next slot, wrapping around. An empty, unvalidated list yields 0.
    pub fn next_index(&self, from: usize) -> usize {
        let len = self.slots.len();
        if len == 0 {
            return 0;
        }
        let at = from % len;
        if at == len - 1 { 0 } else { at + 1 }
    }

    /// The previous slot, wrapping around. An empty, unvalidated list yields 0.
    pub fn previous_index(&self, from: usize) -> usize {
        let len = self.slots.len();
        if len == 0 {
            return 0;
        }
        let at = from % len;
        if at == 0 { len - 1 } else { at - 1 }
    }

    /// The index of the slot named `name`, `None` when no slot has the name.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.slots.iter().position(|slot| slot.name == name)
    }

    /// Checks the slots (1 to [`WEAPON_SLOTS_MAX`], each named once, each launcher valid, each
    /// `switch_s` in its range) and that `active` is one of them; the errors name the field.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !(1..=WEAPON_SLOTS_MAX).contains(&self.slots.len()) {
            return Err(ctx.invalid(
                "weapons.slots",
                self.slots.len(),
                format!("it must have 1 to {WEAPON_SLOTS_MAX} slots"),
            ));
        }
        if self.active >= self.slots.len() {
            return Err(ctx.invalid(
                "weapons.active",
                self.active,
                format!("it must be an index from 0 to {}", self.slots.len() - 1),
            ));
        }
        for (i, slot) in self.slots.iter().enumerate() {
            if !(1..=WEAPON_NAME_MAX_CHARS).contains(&slot.name.chars().count()) {
                return Err(ctx.invalid(
                    format!("weapons.slots[{i}].name"),
                    &slot.name,
                    format!("it must have 1 to {WEAPON_NAME_MAX_CHARS} characters"),
                ));
            }
            if self
                .slots
                .iter()
                .take(i)
                .any(|other| other.name == slot.name)
            {
                return Err(ctx.invalid(
                    format!("weapons.slots[{i}].name"),
                    &slot.name,
                    format!("the name `{}` is already used by another slot", slot.name),
                ));
            }
            slot.launcher.validate(ctx).map_err(|mut error| {
                if let WorldError::Invalid { field, .. } = &mut error {
                    *field = format!("weapons.slots[{i}].{field}");
                }
                error
            })?;
            let field = format!("weapons.slots[{i}].switch_s");
            above_zero(ctx, &field, slot.switch_s, WeaponSlot::SWITCH_S_MAX, " s")?;
            // What is mounted on the slot's model, as a model component validates its own.
            let mut count = 0usize;
            for (j, a) in slot.attachments.iter().enumerate() {
                a.validate(
                    ctx,
                    SLOT_ATTACHMENT_DEPTH,
                    &format!("weapons.slots[{i}].attachments[{j}]"),
                    &mut count,
                )?;
            }
            crate::model::check_siblings(
                ctx,
                &format!("weapons.slots[{i}].attachments"),
                &slot.attachments,
            )?;
        }
        Ok(())
    }
}

/// How deep what is mounted on a weapon slot's model may go, below that model: a base with
/// an optic on it (a suppressor and a sight on a rifle), no more.
pub const SLOT_ATTACHMENT_DEPTH: usize = 2;
/// Most fire modes a launcher declares.
pub const FIRE_MODES_MAX: usize = 4;
/// Most settings of a zero a launcher declares.
pub const ZERO_SETTINGS_MAX: usize = 32;
/// Most shots one burst counts.
pub const BURST_SHOTS_MAX: u32 = 1000;

/// A fire mode of a launcher ([`Launcher::fire_modes`]): what a press and a hold of `fire` do.
/// Ordered as [`FireMode::ALL`] lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FireMode {
    /// Nothing fires, however `fire` is held.
    Safe,
    /// One shot for each press of `fire` (a hold gives one).
    Semi,
    /// [`Launcher::burst_shots`] shots for each press, at `rate_s`, then the press is spent.
    Burst,
    /// Shots every `rate_s` while `fire` is held.
    Auto,
}

impl FireMode {
    /// Every mode, in the order a file names them.
    pub const ALL: &'static [FireMode] = &[
        FireMode::Safe,
        FireMode::Semi,
        FireMode::Burst,
        FireMode::Auto,
    ];

    /// Its name, as in JSON.
    pub const fn name(self) -> &'static str {
        match self {
            FireMode::Safe => "safe",
            FireMode::Semi => "semi",
            FireMode::Burst => "burst",
            FireMode::Auto => "auto",
        }
    }
}

/// How a round of a [`Launcher`] breaks up in a body (`docs/design/ballistics.md`, *Bodies*):
/// the numbers of a 5.56 service round, generic for any game. A round that enters a body
/// faster than `none_below_mps` breaks with a probability that rises linearly to 1 at
/// `reliable_above_mps`, after `after_depth_m` of tissue: its base becomes `fragments`
/// fragments that spread `spread_m` wide and go `fragment_depth_m` deep, each with its share
/// of the energy, and the point goes on with `point_share` of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fragmentation {
    /// The speed of the round at its entry into the body, metres per second, above 0 and at
    /// most 3000, from where on it always breaks (823 for a 5.56 M193: 2,700 ft/s).
    pub reliable_above_mps: f64,
    /// The speed at its entry into the body, metres per second, from 0 up to
    /// `reliable_above_mps`, below which it never breaks (762 for an M193: 2,500 ft/s).
    /// Between the two the chance rises linearly: the usual figures are a rule of thumb for
    /// *reliable* fragmentation, not a switch.
    pub none_below_mps: f64,
    /// How much tissue the round goes through before it breaks, metres, above 0 and at most 5,
    /// counted over the zones of the one body (0.12 for an M193).
    pub after_depth_m: f64,
    /// How many fragments its base breaks into, 1 to 16.
    pub fragments: u32,
    /// The share of its energy the point keeps, above 0 and below 1 (0.6: the point keeps
    /// about 60 % of the mass); the fragments share the rest.
    pub point_share: f64,
    /// How far from the round's path the fragments end up, metres, above 0 and less than
    /// `fragment_depth_m`: the radius of the cone they are turned by, reached at the end of
    /// their depth (0.07).
    pub spread_m: f64,
    /// How far a fragment goes through tissue, metres, above 0 and at most 5 (0.08): it leaves
    /// its energy along its path as a round does, by this depth.
    pub fragment_depth_m: f64,
}

/// The recoil of a [`Launcher`] (`docs/design/ballistics.md`, *Recoil*): every shot kicks
/// the aim up and sideways, and the kick comes back towards where the shooter looks. The
/// numbers are the weapon's; nothing here names one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recoil {
    /// The smallest kick up of one shot, milliradians, 0 to [`RECOIL_MAX_MRAD`]: each shot
    /// draws its kick up uniformly from here to `up_max_mrad`, from the world's seeded stream.
    pub up_min_mrad: f64,
    /// The largest kick up of one shot, milliradians, at most [`RECOIL_MAX_MRAD`] and at
    /// least `up_min_mrad`.
    pub up_max_mrad: f64,
    /// How far sideways a shot kicks, milliradians, 0 to [`RECOIL_MAX_MRAD`]: the radius of
    /// a uniform draw to either side, left or right.
    pub side_mrad: f64,
    /// How long the kick takes to come back to nothing, seconds, above 0 and at most
    /// [`LAUNCHER_TIME_MAX_S`], counted from the latest shot: a shot before then adds to what
    /// is left, so automatic fire climbs.
    pub recovery_s: f64,
}

impl Recoil {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (field, value) in [
            ("launcher.recoil.up_min_mrad", self.up_min_mrad),
            ("launcher.recoil.up_max_mrad", self.up_max_mrad),
            ("launcher.recoil.side_mrad", self.side_mrad),
        ] {
            ctx.range(field, value, 0.0, RECOIL_MAX_MRAD, " milliradians")?;
        }
        if self.up_max_mrad < self.up_min_mrad {
            return Err(ctx.invalid(
                "launcher.recoil.up_max_mrad",
                self.up_max_mrad,
                format!(
                    "it must be at least launcher.recoil.up_min_mrad ({}): the kick up is drawn \
                     between the two",
                    self.up_min_mrad
                ),
            ));
        }
        above_zero(
            ctx,
            "launcher.recoil.recovery_s",
            self.recovery_s,
            LAUNCHER_TIME_MAX_S,
            " seconds",
        )
    }
}

/// A stance a weapon is rested in ([`Rest::stances`]), by the names `sim.input` gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestStance {
    /// Upright: the weapon on a wall or a sill at the shoulder's height.
    Stand,
    /// Knees bent.
    Crouch,
    /// On the ground, behind its bipod.
    Prone,
}

impl RestStance {
    /// The name, as a document and a command give it.
    pub fn name(self) -> &'static str {
        match self {
            RestStance::Stand => "stand",
            RestStance::Crouch => "crouch",
            RestStance::Prone => "prone",
        }
    }
}

/// The rest of a [`Launcher`] (`docs/design/ballistics.md`, *A rested weapon*): what is left of
/// the kick of its shots and of the sway of the sight line while the character that holds it is
/// in one of the stances and does not move. They multiply with what the weapon's mounts leave
/// ([`Rest::share`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rest {
    /// The stances the weapon is rested in, 1 to 3, each once.
    pub stances: Vec<RestStance>,
    /// The share of the launcher's `recoil` a shot gives at rest, [`MOUNT_FACTOR_MIN`] to
    /// [`REST_FACTOR_MAX`]. Default 1: all of it.
    #[serde(default = "one")]
    pub recoil_scale: f64,
    /// The share of the sway of the sight line that stays at rest, the same range. Default 1.
    #[serde(default = "one")]
    pub sway_scale: f64,
}

impl Rest {
    /// What is left of a kick or of the sway of which the mounts leave `mounts` and this rest
    /// `rest`: their product, no less than [`MOUNT_FACTOR_MIN`] (a tenth is what a weapon on a
    /// rest keeps) and never more than the mounts leave alone. `mounts` for a rest that is no
    /// number above 0 (a document is checked, a world built in code is not).
    pub fn share(mounts: f64, rest: f64) -> f64 {
        if !(rest.is_finite() && rest > 0.0) {
            return mounts;
        }
        (mounts * rest).max(MOUNT_FACTOR_MIN).min(mounts)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let listed = || {
            self.stances
                .iter()
                .map(|stance| stance.name())
                .collect::<Vec<_>>()
                .join(", ")
        };
        if self.stances.is_empty() {
            return Err(ctx.invalid(
                "launcher.rest.stances",
                "[]",
                "it must list 1 to 3 of stand, crouch and prone; leave `rest` out for a weapon \
                 that is never rested",
            ));
        }
        for (at, stance) in self.stances.iter().enumerate() {
            if self
                .stances
                .get(..at)
                .is_some_and(|before| before.contains(stance))
            {
                return Err(ctx.invalid(
                    "launcher.rest.stances",
                    listed(),
                    format!("`{}` is listed twice", stance.name()),
                ));
            }
        }
        for (field, value) in [
            ("launcher.rest.recoil_scale", self.recoil_scale),
            ("launcher.rest.sway_scale", self.sway_scale),
        ] {
            ctx.range(field, value, MOUNT_FACTOR_MIN, REST_FACTOR_MAX, "")?;
        }
        Ok(())
    }
}

impl Launcher {
    /// The sound pressure level at 1 m of a shot of a launcher that says none: a rifle of
    /// about 5.56 to 7.62 mm (`docs/design/sound.md`).
    pub const DEFAULT_SHOT_DB: f64 = 160.0;

    /// The sound pressure level of a shot at 1 m: `sound_db`, else [`Launcher::DEFAULT_SHOT_DB`].
    pub fn shot_db(&self) -> f64 {
        self.sound_db.unwrap_or(Self::DEFAULT_SHOT_DB)
    }
}

impl Default for Launcher {
    fn default() -> Self {
        Launcher {
            muzzle_velocity_mps: 800.0,
            mass_kg: 0.01,
            ballistic_coefficient: 200.0,
            dispersion_mrad: 0.5,
            rate_s: 0.1,
            magazine: 10,
            reload_s: 2.5,
            damage_per_joule: 0.05,
            muzzle_height_m: 1.5,
            max_flight_s: 10.0,
            sound_range_m: 500.0,
            sight_height_m: None,
            zero_m: None,
            diameter_mm: None,
            penetrator: 1.0,
            tissue_depth_m: None,
            penetration_mm: None,
            penetration_ref_mps: None,
            parts: None,
            ejects: None,
            drops: None,
            sound_db: None,
            fragmentation: None,
            sound_event: None,
            fire_modes: None,
            burst_shots: None,
            zeros_m: None,
            ammo: None,
            loadout: None,
            pattern: None,
            chamber: false,
            reload_empty_s: None,
            recoil: None,
            rest: None,
            start_mode: None,
            raise_s: None,
            barrel_m: None,
            reference_barrel_m: None,
            velocity_per_barrel_m: None,
        }
    }
}

impl Launcher {
    /// The seconds the weapon takes to come up from lowered or from the run's pose: its
    /// `raise_s`, else [`crate::combat::RAISE_S`] (0.25 s).
    pub fn raise_time_s(&self) -> f64 {
        self.raise_s.unwrap_or(RAISE_S)
    }

    /// The `magazine` of a launcher that says none: what a fed launcher must leave alone,
    /// its capacity being its magazine item's.
    pub const DEFAULT_MAGAZINE: u32 = 10;

    /// The shots of one burst when `burst_shots` is left out.
    pub const DEFAULT_BURST_SHOTS: u32 = 3;

    /// The shots of one press in the `burst` mode.
    pub fn burst(&self) -> u32 {
        self.burst_shots.unwrap_or(Self::DEFAULT_BURST_SHOTS)
    }

    /// The index in `fire_modes` of the mode the launcher starts on: that of
    /// [`start_mode`](Self::start_mode) when the list has it, else 0 (the first). 0 without
    /// a list.
    pub fn start_mode_index(&self) -> u8 {
        let Some(mode) = self.start_mode else {
            return 0;
        };
        self.fire_modes
            .as_ref()
            .and_then(|modes| modes.iter().position(|m| *m == mode))
            .map_or(0, |at| at.min(u8::MAX as usize) as u8)
    }

    /// The setting of the zero a character with this launcher starts on: the index of its
    /// `zero_m` in `zeros_m` when the list has it, else 0. `None` without a list.
    pub fn default_zero(&self) -> Option<u8> {
        let zeros = self.zeros_m.as_ref()?;
        Some(
            self.zero_m
                .and_then(|zero| zeros.iter().position(|z| *z == zero))
                .map_or(0, |at| at.min(u8::MAX as usize) as u8),
        )
    }

    /// The zero in use, metres: the setting `zero` names when there is a list (the nearest
    /// one when `zero` is past the end), else `zero_m`.
    pub fn zero_at(&self, zero: u8) -> Option<f64> {
        match self.zeros_m.as_ref() {
            Some(zeros) => zeros
                .get(usize::from(zero).min(zeros.len().saturating_sub(1)))
                .copied(),
            None => self.zero_m,
        }
    }

    /// The speed of the launcher's own round leaving its barrel, metres per second
    /// (`gamecraft_world::velocity_at_barrel`): `muzzle_velocity_mps` as it is, or at
    /// `barrel_m` where its own card says at which barrel the number holds and how it changes.
    /// What its zero's elevation and a behaviour's allowance are solved for.
    pub fn own_muzzle_velocity_mps(&self) -> f64 {
        crate::barrel::velocity_at_barrel(
            self.muzzle_velocity_mps,
            self.reference_barrel_m,
            self.velocity_per_barrel_m,
            self.barrel_m,
        )
    }

    /// The round's penetration card ([`Penetration`]) when it is whole: `penetration_mm` at
    /// `penetration_ref_mps`. `None` without one or with half of one (which validation
    /// refuses).
    pub fn penetration(&self) -> Option<Penetration> {
        Some(Penetration {
            mm: self.penetration_mm?,
            ref_mps: self.penetration_ref_mps?,
        })
    }

    /// The speed the round `round` of the catalog leaves this launcher's barrel at, metres per
    /// second: the round's card, at the launcher's `barrel_m`.
    pub fn muzzle_velocity_of(&self, round: &Ammo) -> f64 {
        round.muzzle_velocity_at(self.barrel_m)
    }

    /// The speed of the launcher's next shot, metres per second: the round's where it names
    /// one (`round`), the launcher's own at its barrel otherwise.
    pub fn shot_velocity_mps(&self, round: Option<&Ammo>) -> f64 {
        match round {
            Some(round) => self.muzzle_velocity_of(round),
            None => self.own_muzzle_velocity_mps(),
        }
    }
}

impl Launcher {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        crate::ammo::validate_loadout(self, ctx)?;
        above_zero(
            ctx,
            "launcher.muzzle_velocity_mps",
            self.muzzle_velocity_mps,
            MUZZLE_VELOCITY_MAX_MPS,
            " metres per second",
        )?;
        above_zero(
            ctx,
            "launcher.mass_kg",
            self.mass_kg,
            PROJECTILE_MASS_MAX_KG,
            " kilograms",
        )?;
        above_zero(
            ctx,
            "launcher.ballistic_coefficient",
            self.ballistic_coefficient,
            BALLISTIC_COEFFICIENT_MAX,
            " kilograms per square metre",
        )?;
        ctx.range(
            "launcher.dispersion_mrad",
            self.dispersion_mrad,
            0.0,
            DISPERSION_MAX_MRAD,
            " milliradians",
        )?;
        above_zero(
            ctx,
            "launcher.rate_s",
            self.rate_s,
            LAUNCHER_TIME_MAX_S,
            " seconds",
        )?;
        if !(1..=MAGAZINE_MAX).contains(&self.magazine) {
            return Err(ctx.invalid(
                "launcher.magazine",
                self.magazine,
                format!("it must be from 1 to {MAGAZINE_MAX}"),
            ));
        }
        ctx.range(
            "launcher.reload_s",
            self.reload_s,
            0.0,
            LAUNCHER_TIME_MAX_S,
            " seconds",
        )?;
        if let Some(seconds) = self.reload_empty_s {
            ctx.range(
                "launcher.reload_empty_s",
                seconds,
                0.0,
                LAUNCHER_TIME_MAX_S,
                " seconds",
            )?;
        }
        if let Some(recoil) = &self.recoil {
            recoil.validate(ctx)?;
        }
        if let Some(rest) = &self.rest {
            rest.validate(ctx)?;
        }
        if let Some(seconds) = self.raise_s {
            ctx.positive("launcher.raise_s", seconds, " seconds")?;
            ctx.range(
                "launcher.raise_s",
                seconds,
                0.0,
                LAUNCHER_TIME_MAX_S,
                " seconds",
            )?;
        }
        crate::barrel::validate(
            ctx,
            |field| format!("launcher.{field}"),
            self.muzzle_velocity_mps,
            self.reference_barrel_m,
            self.velocity_per_barrel_m,
            self.barrel_m,
        )?;
        ctx.range(
            "launcher.damage_per_joule",
            self.damage_per_joule,
            0.0,
            DAMAGE_PER_JOULE_MAX,
            "",
        )?;
        ctx.range(
            "launcher.muzzle_height_m",
            self.muzzle_height_m,
            0.0,
            SHAPE_SIZE_MAX_M,
            " metres",
        )?;
        above_zero(
            ctx,
            "launcher.max_flight_s",
            self.max_flight_s,
            MAX_FLIGHT_MAX_S,
            " seconds",
        )?;
        ctx.range(
            "launcher.sound_range_m",
            self.sound_range_m,
            0.0,
            SOUND_RANGE_MAX_M,
            " metres",
        )?;
        if let Some(height) = self.sight_height_m {
            ctx.range(
                "launcher.sight_height_m",
                height,
                0.0,
                SIGHT_HEIGHT_MAX_M,
                " metres",
            )?;
        }
        if let Some(zero) = self.zero_m {
            above_zero(ctx, "launcher.zero_m", zero, ZERO_RANGE_MAX_M, " metres")?;
        }
        if let Some(modes) = &self.fire_modes {
            if modes.is_empty() || modes.len() > FIRE_MODES_MAX {
                return Err(ctx.invalid(
                    "launcher.fire_modes",
                    modes
                        .iter()
                        .map(|m| m.name())
                        .collect::<Vec<_>>()
                        .join(", "),
                    format!("it must list 1 to {FIRE_MODES_MAX} of safe, semi, burst and auto"),
                ));
            }
            for (at, mode) in modes.iter().enumerate() {
                if modes.get(..at).is_some_and(|before| before.contains(mode)) {
                    return Err(ctx.invalid(
                        "launcher.fire_modes",
                        mode.name(),
                        format!("`{}` is listed twice", mode.name()),
                    ));
                }
            }
            if let Some(start) = self.start_mode
                && !modes.contains(&start)
            {
                return Err(ctx.invalid(
                    "launcher.start_mode",
                    start.name(),
                    format!(
                        "it must be one of launcher.fire_modes ({}); add it to the list or \
                         start on one of these",
                        modes
                            .iter()
                            .map(|mode| mode.name())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
        } else if let Some(start) = self.start_mode {
            return Err(ctx.invalid(
                "launcher.start_mode",
                start.name(),
                "it names a fire mode but the launcher declares no `fire_modes`; give the list \
                 it starts in, or leave `start_mode` out",
            ));
        }
        if let Some(shots) = self.burst_shots
            && (shots == 0 || shots > BURST_SHOTS_MAX)
        {
            return Err(ctx.invalid(
                "launcher.burst_shots",
                shots,
                format!("it must be 1 to {BURST_SHOTS_MAX}"),
            ));
        }
        if let Some(zeros) = &self.zeros_m {
            if zeros.is_empty() || zeros.len() > ZERO_SETTINGS_MAX {
                return Err(ctx.invalid(
                    "launcher.zeros_m",
                    zeros
                        .iter()
                        .map(f64::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                    format!("it must list 1 to {ZERO_SETTINGS_MAX} ranges"),
                ));
            }
            for (at, zero) in zeros.iter().enumerate() {
                above_zero(ctx, "launcher.zeros_m", *zero, ZERO_RANGE_MAX_M, " metres")?;
                if at > 0 && zeros.get(at - 1).is_some_and(|before| before >= zero) {
                    return Err(ctx.invalid(
                        "launcher.zeros_m",
                        zeros
                            .iter()
                            .map(f64::to_string)
                            .collect::<Vec<_>>()
                            .join(", "),
                        "each setting must be further than the one before",
                    ));
                }
            }
        }
        if let Some(diameter) = self.diameter_mm {
            above_zero(
                ctx,
                "launcher.diameter_mm",
                diameter,
                PROJECTILE_DIAMETER_MAX_MM,
                " millimetres",
            )?;
        }
        ctx.range(
            "launcher.penetrator",
            self.penetrator,
            0.0,
            PENETRATOR_MAX,
            "",
        )?;
        if let Some(depth) = self.tissue_depth_m {
            above_zero(
                ctx,
                "launcher.tissue_depth_m",
                depth,
                TISSUE_DEPTH_MAX_M,
                " metres",
            )?;
        }
        validate_penetration(
            ctx,
            "launcher.penetration_mm",
            "launcher.penetration_ref_mps",
            self.penetration_mm,
            self.penetration_ref_mps,
        )?;
        if let Some(parts) = &self.parts {
            parts.validate(ctx)?;
        }
        if let Some(ejects) = &self.ejects {
            ejects.validate(ctx)?;
        }
        if let Some(drops) = &self.drops {
            drops.validate(ctx)?;
        }
        if let Some(level) = self.sound_db {
            ctx.range("launcher.sound_db", level, 0.0, LEVEL_MAX_DB, " decibels")?;
        }
        if let Some(block) = &self.fragmentation {
            block.validate(ctx)?;
        }
        if let Some(event) = &self.sound_event
            && !is_event_name(event)
        {
            return Err(ctx.invalid(
                "launcher.sound_event",
                event,
                "the name of a sound event of a pack's `sounds.events`: 1 to 64 ASCII \
                 letters, digits, `-`, `_` and `.`, like rifle.shot",
            ));
        }
        Ok(())
    }
}

impl Launcher {
    /// Every node a part of this launcher names, held, ejected or dropped, by base name, each
    /// once, and the sockets a loose part comes out of are not among them: the nodes the host
    /// measures ([`crate::World::set_model_nodes`]) and a picture poses, hides or draws loose.
    /// Empty for a launcher with none.
    pub fn part_nodes(&self) -> Vec<&str> {
        let held = self.parts.iter().flat_map(|p| p.nodes());
        let loose = self
            .ejects
            .iter()
            .map(|e| e.node.as_str())
            .chain(self.drops.iter().map(|d| d.node.as_str()));
        let mut out: Vec<&str> = held.chain(loose).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The held part of this launcher with the role `role` ([`PartRole`]): its node's base
    /// name and its states. `None` when it declares none.
    pub fn part(&self, role: PartRole) -> Option<(&str, &BTreeMap<String, Option<String>>)> {
        let parts = self.parts.as_ref()?;
        match role {
            PartRole::Cover => parts.cover.as_ref().map(|p| (p.node.as_str(), &p.states)),
            PartRole::Bolt => parts.bolt.as_ref().map(|p| (p.node.as_str(), &p.states)),
            PartRole::Selector => parts
                .selector
                .as_ref()
                .map(|s| (s.node.as_str(), &s.states)),
        }
    }

    /// The state each held part of this launcher starts in: the cover closed, the bolt home,
    /// the selector where it is declared to start. `None` for a launcher without held parts
    /// (it has no part state at all, and hashes as before).
    pub fn start_states(&self) -> Option<PartStates> {
        let parts = self.parts.as_ref()?;
        let mut out = PartStates::new();
        if parts.cover.is_some() {
            out.insert(PartRole::Cover, Part::CLOSED.to_string());
        }
        if parts.bolt.is_some() {
            out.insert(PartRole::Bolt, Part::HOME.to_string());
        }
        if let Some(selector) = &parts.selector {
            out.insert(PartRole::Selector, selector.at_start.clone());
        }
        Some(out)
    }
}

/// Which of a launcher's held parts a state is of ([`Parts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartRole {
    /// The cover over the ejection port.
    Cover,
    /// The bolt carrier.
    Bolt,
    /// The selector lever.
    Selector,
}

impl PartRole {
    /// Every role, in the order the state hash and a sentence list them.
    pub const ALL: [PartRole; 3] = [PartRole::Cover, PartRole::Bolt, PartRole::Selector];

    /// How the role is named in a command and a document.
    pub fn name(self) -> &'static str {
        match self {
            PartRole::Cover => "cover",
            PartRole::Bolt => "bolt",
            PartRole::Selector => "selector",
        }
    }

    /// The role of the name `name` ([`Self::name`]), `None` for any other.
    pub fn parse(name: &str) -> Option<PartRole> {
        Self::ALL.into_iter().find(|r| r.name() == name)
    }
}

/// The state of each held part of a launcher, by role: the name of the state it is in (a key
/// of its [`Part::states`], or [`Part::CLOSED`], [`Part::HOME`]). What the simulation keeps
/// of a launcher's parts between ticks ([`crate::Launcher::start_states`]), and what a
/// picture poses them by.
pub type PartStates = BTreeMap<PartRole, String>;

/// The parts of a [`Launcher`] that hold a pose the simulation chooses between clips
/// (`docs/design/clips.md`, *Held part states*): each is a node of the weapon's model by base
/// name, with the states it holds and the clip of the model whose last pose each is. A
/// launcher that declares none has no held part state and hashes as it always did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Parts {
    /// The cover over the ejection port: `closed` at the start, `open` from the first shot on,
    /// closed again only by `launcher.part`. A weapon without one declares none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Part>,
    /// The bolt carrier: `home`, and `back` from the shot that empties the magazine until the
    /// reload ends or `launcher.charge` sends it home. A weapon without a catch declares none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bolt: Option<Part>,
    /// The selector lever: at the fire mode's position. It starts at `at_start` and follows
    /// the fire mode where the lever has a state of that mode; `launcher.part` moves it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<SelectorPart>,
}

impl Parts {
    /// The nodes of the declared parts, each once.
    pub fn nodes(&self) -> impl Iterator<Item = &str> {
        self.cover
            .iter()
            .chain(&self.bolt)
            .map(|p| p.node.as_str())
            .chain(self.selector.iter().map(|s| s.node.as_str()))
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(cover) = &self.cover {
            cover.validate(ctx, "launcher.parts.cover")?;
        }
        if let Some(bolt) = &self.bolt {
            bolt.validate(ctx, "launcher.parts.bolt")?;
        }
        if let Some(selector) = &self.selector {
            selector.validate(ctx)?;
        }
        Ok(())
    }
}

/// A part of a weapon that holds a pose between clips: a node by base name, and the states it
/// can hold. The states the simulation moves it through are named ([`Part::CLOSED`],
/// [`Part::OPEN`], [`Part::HOME`], [`Part::BACK`]); a selector's are its fire modes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Part {
    /// The node's base name: `port_cover` names it and every `_LOD<n>` level of it. Never a
    /// level's own name.
    pub node: String,
    /// Each state the part holds, with the clip of the model whose last pose is it: the
    /// cover's `open` is where the clip `cover_open` ends. A state left out, or one with no
    /// clip, is the rest pose: the cover's `closed` and the bolt's `home` need no clip when
    /// the weapon is modelled closed and home. Empty for a part whose every state is the rest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, Option<String>>,
}

impl Part {
    /// The cover over the ejection port, shut: its state at the start.
    pub const CLOSED: &'static str = "closed";
    /// The cover over the ejection port, open: from the first shot on.
    pub const OPEN: &'static str = "open";
    /// The bolt carrier forward: its state at the start.
    pub const HOME: &'static str = "home";
    /// The bolt carrier held back by the catch, on an empty magazine.
    pub const BACK: &'static str = "back";

    /// The clip whose last pose is state `state`, `None` for the rest pose: a state the part
    /// does not declare is the rest pose too.
    pub fn pose_of(&self, state: &str) -> Option<&str> {
        self.states.get(state).and_then(Option::as_deref)
    }

    pub(crate) fn validate(&self, ctx: Ctx, field: &'static str) -> Result<(), WorldError> {
        node_name(ctx, field, &self.node)?;
        validate_states(ctx, field, &self.states)
    }
}

/// The selector lever of a [`Parts`]: where the fire mode puts it. Where the launcher declares
/// [`Launcher::fire_modes`], the simulation moves the lever with each change of mode and it
/// starts on the first of them; `at_start` stands for a launcher without modes or without a
/// state for that mode, and `launcher.part` sets it by hand (`docs/design/clips.md`, *The
/// selector and the fire mode*).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectorPart {
    /// The node's base name, as [`Part::node`].
    pub node: String,
    /// The state it starts in where the fire mode does not say (no modes, or none for its
    /// first mode): a fire mode's name, one of `states`.
    pub at_start: String,
    /// Each fire mode with the clip whose last pose puts the lever there
    /// (`selector_semi`, `selector_auto`, ...), as [`Part::states`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, Option<String>>,
}

impl SelectorPart {
    /// The clip whose last pose is the lever at mode `mode`, `None` for the rest pose.
    pub fn pose_of(&self, mode: &str) -> Option<&str> {
        self.states.get(mode).and_then(Option::as_deref)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let field = "launcher.parts.selector";
        node_name(ctx, field, &self.node)?;
        validate_states(ctx, field, &self.states)?;
        if !self.states.contains_key(&self.at_start) {
            let mut known: Vec<&str> = self.states.keys().map(String::as_str).collect();
            known.sort_unstable();
            return Err(ctx.invalid(
                format!("{field}.at_start"),
                &self.at_start,
                format!(
                    "it must be one of the selector's states ({}); declare the state in \
                     launcher.parts.selector.states or start it at one of these",
                    known.join(", ")
                ),
            ));
        }
        Ok(())
    }
}

/// A node's name as a part declares it: at least one character other than a space, at most
/// [`MAX_NAME_CHARS`], and never a level of detail's own name (`port_cover`, not
/// `port_cover_LOD0`: the levels of a part are found by the base name).
fn node_name(ctx: Ctx, field: &str, name: &str) -> Result<(), WorldError> {
    ctx.text(format!("{field}.node"), name, MAX_NAME_CHARS)?;
    ctx.id(format!("{field}.node"), name)?;
    if is_level_name(name) {
        return Err(ctx.invalid(
            format!("{field}.node"),
            name,
            "it is a level of detail's own name; give the part's base name, which names every \
             `_LOD<n>` level of it (port_cover, not port_cover_LOD0)",
        ));
    }
    Ok(())
}

/// Whether `name` is a level of detail's own name: it ends in `_LOD` and a number.
fn is_level_name(name: &str) -> bool {
    match name.rfind("_LOD") {
        Some(at) => {
            let digits = name.get(at + 4..).unwrap_or("");
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

/// The states of a part: each a short name, each clip a name.
fn validate_states(
    ctx: Ctx,
    field: &str,
    states: &BTreeMap<String, Option<String>>,
) -> Result<(), WorldError> {
    for (state, clip) in states {
        let at = format!("{field}.states.{state}");
        if state.is_empty() || !state.trim().eq(state) || state.contains(',') {
            return Err(ctx.invalid(
                format!("{field}.states"),
                state,
                "a state is named by one word: give 1 to 64 ASCII letters, digits, `-` and `_`",
            ));
        }
        ctx.text(at.clone(), state, LOOSE_PART_STATE_MAX_CHARS)?;
        if let Some(clip) = clip {
            ctx.id(at.clone(), clip)?;
            ctx.text(at, clip, MAX_NAME_CHARS)?;
        }
    }
    Ok(())
}

/// What a [`Launcher`] throws out on every shot (`docs/design/clips.md`, *Loose parts*): the
/// node's mesh becomes a rigid body of the simulation at the socket's world frame, thrown
/// along the socket's +X.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ejects {
    /// The node thrown out, by base name (its mesh at every level of detail).
    pub node: String,
    /// The socket it comes out of: a named empty node of the model whose frame the part
    /// starts at (`eject_port`, whose +X is the ejection direction), as the host measured it
    /// ([`crate::World::model_nodes`]).
    pub socket: String,
    /// How fast it leaves, metres per second, 0 to [`crate::limits::EJECT_SPEED_MAX_MPS`],
    /// along the socket's +X.
    pub speed_mps: f64,
    /// The half-angle of the cone it is thrown within, degrees, 0 to
    /// [`crate::limits::EJECT_SPREAD_MAX_DEG`], drawn from the world's seeded stream. Default 0.
    pub spread_deg: f64,
    /// How fast it tumbles about the socket's +Z, turns per second, 0 to
    /// [`crate::limits::EJECT_SPIN_MAX_RPS`]. Default 0.
    pub spin_rps: f64,
    /// Its mass, kilograms.
    pub mass_kg: f64,
    /// How long it is part of the world, seconds, above 0 and at most
    /// [`crate::limits::LOOSE_LIFE_MAX_S`]; then it is taken out.
    pub life_s: f64,
}

impl Default for Ejects {
    fn default() -> Self {
        Ejects {
            node: String::new(),
            socket: String::new(),
            speed_mps: 0.0,
            spread_deg: 0.0,
            spin_rps: 0.0,
            mass_kg: 0.0,
            life_s: 0.0,
        }
    }
}

impl Ejects {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        node_name(ctx, "launcher.ejects", &self.node)?;
        node_name(ctx, "launcher.ejects.socket", &self.socket)?;
        ctx.range(
            "launcher.ejects.speed_mps",
            self.speed_mps,
            0.0,
            EJECT_SPEED_MAX_MPS,
            " metres per second",
        )?;
        ctx.range(
            "launcher.ejects.spread_deg",
            self.spread_deg,
            0.0,
            EJECT_SPREAD_MAX_DEG,
            " degrees",
        )?;
        ctx.range(
            "launcher.ejects.spin_rps",
            self.spin_rps,
            0.0,
            EJECT_SPIN_MAX_RPS,
            " turns per second",
        )?;
        loose_mass(ctx, "launcher.ejects.mass_kg", self.mass_kg)?;
        loose_life(ctx, "launcher.ejects.life_s", self.life_s)
    }
}

/// What a [`Launcher`] lets fall on an empty reload (`docs/design/clips.md`, *Loose parts*):
/// the magazine, from the moment the reload begins until the new one is in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Drops {
    /// The node let fall, by base name.
    pub node: String,
    /// The reload it is dropped on: `reload_empty`, the only reload the simulation reports
    /// on this base (the magazine ran empty).
    pub on: String,
    /// The socket it falls from, a named node of the model ([`Ejects::socket`]);
    /// `magazine_well` when left out.
    pub socket: String,
    /// Its mass, kilograms.
    pub mass_kg: f64,
    /// How long it is part of the world, seconds, as [`Ejects::life_s`].
    pub life_s: f64,
}

impl Default for Drops {
    fn default() -> Self {
        Drops {
            node: String::new(),
            on: DROPS_ON.to_string(),
            socket: DROPS_SOCKET.to_string(),
            mass_kg: 0.0,
            life_s: 0.0,
        }
    }
}

/// The socket a [`Drops`] falls from when it names none: the convention's name of the well.
pub const DROPS_SOCKET: &str = "magazine_well";

/// The node of a launcher's model that shows the top round of its magazine, and what the name
/// of a variant of it starts with: `round_top.<ammo id>`, one per round the magazine may
/// feed, of which the next round's is drawn while the others go out
/// (`docs/design/clips.md`, *The top round*). The launcher does not declare them: a host
/// measures them as every named node, and a picture reads the model with them as parts.
pub const TOP_ROUND_NODE: &str = "round_top";
pub const TOP_ROUND_VARIANT_PREFIX: &str = "round_top.";

impl Drops {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        node_name(ctx, "launcher.drops", &self.node)?;
        if self.on != DROPS_ON {
            return Err(ctx.invalid(
                "launcher.drops.on",
                &self.on,
                "it must be reload_empty, the reload that follows an empty magazine: the only \
                 reload the simulation reports on this base",
            ));
        }
        node_name(ctx, "launcher.drops.socket", &self.socket)?;
        loose_mass(ctx, "launcher.drops.mass_kg", self.mass_kg)?;
        loose_life(ctx, "launcher.drops.life_s", self.life_s)
    }
}

/// The reload a [`Drops`] is dropped on.
pub const DROPS_ON: &str = "reload_empty";

fn loose_mass(ctx: Ctx, field: &str, mass_kg: f64) -> Result<(), WorldError> {
    if !mass_kg.is_finite() || !(BODY_MASS_MIN_KG..=BODY_MASS_MAX_KG).contains(&mass_kg) {
        return Err(ctx.invalid(
            field,
            mass_kg,
            format!(
                "it must be a finite number from {BODY_MASS_MIN_KG} to {BODY_MASS_MAX_KG} kilograms"
            ),
        ));
    }
    Ok(())
}

fn loose_life(ctx: Ctx, field: &str, life_s: f64) -> Result<(), WorldError> {
    above_zero(ctx, field, life_s, LOOSE_LIFE_MAX_S, " seconds")
}

impl Fragmentation {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        above_zero(
            ctx,
            "launcher.fragmentation.reliable_above_mps",
            self.reliable_above_mps,
            MUZZLE_VELOCITY_MAX_MPS,
            " metres per second",
        )?;
        if !(self.none_below_mps.is_finite()
            && self.none_below_mps >= 0.0
            && self.none_below_mps <= self.reliable_above_mps)
        {
            return Err(ctx.invalid(
                "launcher.fragmentation.none_below_mps",
                self.none_below_mps,
                format!(
                    "it must be a finite number from 0 to launcher.fragmentation.reliable_above_mps \
                     ({} metres per second), the speed above which the round always breaks: between \
                     the two the chance rises linearly",
                    self.reliable_above_mps
                ),
            ));
        }
        above_zero(
            ctx,
            "launcher.fragmentation.after_depth_m",
            self.after_depth_m,
            TISSUE_DEPTH_MAX_M,
            " metres",
        )?;
        if !(1..=FRAGMENTS_MAX).contains(&self.fragments) {
            return Err(ctx.invalid(
                "launcher.fragmentation.fragments",
                self.fragments,
                format!("it must be from 1 to {FRAGMENTS_MAX}"),
            ));
        }
        if !(self.point_share.is_finite() && self.point_share > 0.0 && self.point_share < 1.0) {
            return Err(ctx.invalid(
                "launcher.fragmentation.point_share",
                self.point_share,
                "it must be a finite number above 0 and below 1: the share of its energy the \
                 point keeps, the fragments the rest",
            ));
        }
        above_zero(
            ctx,
            "launcher.fragmentation.fragment_depth_m",
            self.fragment_depth_m,
            TISSUE_DEPTH_MAX_M,
            " metres",
        )?;
        if !(self.spread_m.is_finite()
            && self.spread_m > 0.0
            && self.spread_m < self.fragment_depth_m)
        {
            return Err(ctx.invalid(
                "launcher.fragmentation.spread_m",
                self.spread_m,
                format!(
                    "it must be a finite number above 0 and less than \
                     launcher.fragmentation.fragment_depth_m ({} metres), the depth at which the \
                     fragments end up this far from the round's path",
                    self.fragment_depth_m
                ),
            ));
        }
        Ok(())
    }
}

/// Whether `name` can name a sound event (`rifle.shot`, `crack.5.56`): 1 to 64 ASCII letters,
/// digits, `-`, `_` and `.`, not starting with a dot and never climbing.
pub fn is_event_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// What hits take away. A hit takes `energy_j * damage_per_joule - armor` (at least 0) from
/// `current`; at 0 a character is down: it takes no input and stops, and dies at once unless
/// its health says it is [`incapacitated`](Self::incapacitation) instead (`docs/design/
/// ballistics.md`, *Down, revive and die*). A character with hit zones also bleeds
/// ([`blood_volume_ml`](Self::blood_volume_ml)): a hit in a zone with `bleed_ml_per_min` opens
/// a wound, and when the character has lost [`bleed_down_share`](Self::bleed_down_share) of its
/// blood it goes down as a hit that used up its health leaves it (`docs/design/ballistics.md`,
/// *Bleeding*).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Health {
    /// Full health, above 0 and at most 1e9. Default 100.
    pub max: f64,
    /// Health now, 0 to `max`. Default 100.
    pub current: f64,
    /// Damage every hit loses before it counts, 0 to 1e9. Default 0.
    pub armor: f64,
    /// How much blood the character has, millilitres, above 0 and at most
    /// [`BLOOD_VOLUME_MAX_ML`]: what its bleeding wounds empty ([`crate::HitZone`]). Left out:
    /// [`DEFAULT_BLOOD_VOLUME_ML`]. Written only when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blood_volume_ml: Option<f64>,
    /// The share of its blood the character loses before it goes down by bleeding,
    /// [`BLEED_DOWN_SHARE_MIN`] to [`BLEED_DOWN_SHARE_MAX`]. Left out:
    /// [`DEFAULT_BLEED_DOWN_SHARE`]. Written only when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bleed_down_share: Option<f64>,
    /// What becomes of the character at 0 ([`Incapacitation`]): down and alive on a clock, to
    /// be revived, or dead at once as it always was. Left out: dead at once. Written only when
    /// set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incapacitation: Option<Incapacitation>,
}

/// What becomes of a character whose health reaches 0: the `incapacitation` block of `health`
/// (`docs/design/ballistics.md`, *Down, revive and die*). Off (and left out, as in every world
/// before it) a character at 0 is dead at once, as it always was. On, it is **down and alive**:
/// it lies, takes no input, dies when [`bleed_out_s`](Self::bleed_out_s) has passed untreated
/// or a hit on it hurts more than [`die_above_damage`](Self::die_above_damage), and another
/// character brings it back with a `revive` treatment. A pack decides which its characters do;
/// the engine has both.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Incapacitation {
    /// Whether a character at 0 is down and alive. Default false: dead at once, as before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    /// How long a character that is down lives untreated, seconds, above 0 and at most
    /// [`INCAPACITATION_BLEED_OUT_MAX_S`]: whole ticks, rounded up, from the tick it went down
    /// in (and from the tick a treatment on it is done in).
    pub bleed_out_s: f64,
    /// The share of its `max` health a character comes back with when it is revived, above 0
    /// and at most 1. A `revive` treatment of its own `revive_health` says another share.
    pub revive_health: f64,
    /// A hit on it while it is down whose damage, in health points, is above this finishes it
    /// at once; 0 to [`INCAPACITATION_DAMAGE_MAX`]. Left out: 0, so any hit that hurts does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die_above_damage: Option<f64>,
}

/// The blood of a character whose `health` gives no `blood_volume_ml`: an adult's, millilitres.
pub const DEFAULT_BLOOD_VOLUME_ML: f64 = 5000.0;
/// The share of its blood a character loses before it goes down when its `health` gives no
/// `bleed_down_share`: of 5000 mL, 1750.
pub const DEFAULT_BLEED_DOWN_SHARE: f64 = 0.35;

impl Default for Health {
    fn default() -> Self {
        Health {
            max: 100.0,
            current: 100.0,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        }
    }
}

impl Health {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        above_zero(ctx, "health.max", self.max, HEALTH_MAX, "")?;
        if !(self.current.is_finite() && self.current >= 0.0 && self.current <= self.max) {
            return Err(ctx.invalid(
                "health.current",
                self.current,
                format!(
                    "it must be a finite number from 0 to health.max {}",
                    self.max
                ),
            ));
        }
        ctx.range("health.armor", self.armor, 0.0, HEALTH_MAX, "")?;
        if let Some(ml) = self.blood_volume_ml {
            above_zero(
                ctx,
                "health.blood_volume_ml",
                ml,
                BLOOD_VOLUME_MAX_ML,
                " millilitres",
            )?;
        }
        if let Some(share) = self.bleed_down_share {
            ctx.range(
                "health.bleed_down_share",
                share,
                BLEED_DOWN_SHARE_MIN,
                BLEED_DOWN_SHARE_MAX,
                "",
            )?;
        }
        if let Some(block) = &self.incapacitation {
            block.validate(ctx)?;
        }
        Ok(())
    }

    /// The rule that applies when the health reaches 0, when a character at 0 is down and
    /// alive: the `incapacitation` block while it is `enabled`. `None` when a character at 0
    /// is dead at once (no block, or one that is switched off).
    pub fn incapacitation(&self) -> Option<&Incapacitation> {
        self.incapacitation.as_ref().filter(|block| block.enabled)
    }

    /// How much blood the character has, millilitres: the one given, or
    /// [`DEFAULT_BLOOD_VOLUME_ML`].
    pub fn blood_volume_ml(&self) -> f64 {
        self.blood_volume_ml.unwrap_or(DEFAULT_BLOOD_VOLUME_ML)
    }

    /// The share of its blood the character loses before it goes down by bleeding: the one
    /// given, or [`DEFAULT_BLEED_DOWN_SHARE`].
    pub fn bleed_down_share(&self) -> f64 {
        self.bleed_down_share.unwrap_or(DEFAULT_BLEED_DOWN_SHARE)
    }

    /// Whether this health is used up (a character with it is down).
    pub fn is_down(&self) -> bool {
        self.current <= 0.0
    }
}

impl Incapacitation {
    /// The damage a hit on a downed character must be above to finish it, health points: the
    /// one given, or 0 (any hit that hurts).
    pub fn die_above_damage(&self) -> f64 {
        self.die_above_damage.unwrap_or(0.0)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        above_zero(
            ctx,
            "health.incapacitation.bleed_out_s",
            self.bleed_out_s,
            INCAPACITATION_BLEED_OUT_MAX_S,
            " seconds",
        )?;
        let revive = self.revive_health;
        if revive.is_finite() && revive > 0.0 && revive <= 1.0 {
        } else {
            return Err(ctx.invalid(
                "health.incapacitation.revive_health",
                revive,
                "it must be above 0 and at most 1 (the share of its `max` health a revived \
                 character comes back with)",
            ));
        }
        ctx.range(
            "health.incapacitation.die_above_damage",
            self.die_above_damage.unwrap_or(0.0),
            0.0,
            INCAPACITATION_DAMAGE_MAX,
            "",
        )?;
        Ok(())
    }
}

/// What a [`Behaviour`] does when nothing has caught its attention.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BehaviourMode {
    /// Stands where it is.
    #[default]
    Idle,
    /// Walks its route, point after point, and starts again at the first.
    Patrol,
    /// Stands at its post (where it was when the simulation started) and returns to it.
    Guard,
}

impl BehaviourMode {
    /// Every mode name, as in JSON.
    pub const NAMES: [&'static str; 3] = ["idle", "patrol", "guard"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            BehaviourMode::Idle => "idle",
            BehaviourMode::Patrol => "patrol",
            BehaviourMode::Guard => "guard",
        }
    }
}

/// How a behaviour walks to the points of its route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WalkStyle {
    /// In a straight line, pushed out of solids by the simulation.
    #[default]
    Straight,
    /// Over the navigation mesh: the engine plans the corners of the way from where the
    /// character stands to the point it heads for, and from each point of the route to the
    /// next; the character holds when there is no way, and `gm.overview` says why
    /// (`docs/design/navigation.md`).
    Nav,
}

impl WalkStyle {
    /// The names as in JSON.
    pub const NAMES: [&'static str; 2] = ["straight", "nav"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            WalkStyle::Straight => "straight",
            WalkStyle::Nav => "nav",
        }
    }

    fn is_straight(&self) -> bool {
        *self == WalkStyle::Straight
    }
}

/// A small state machine the simulation runs for a character: it patrols, guards or idles;
/// on seeing a character of another team it turns, waits its reaction time and fires at it
/// with its aim error; on hearing a shot it searches towards it; and it returns when it has
/// seen nothing for `search_s`. It decides through the same input records a player uses, so
/// `sim.input` takes it over (until `sim.release`). The machine that decides which state it
/// is in is a graph of the state-machine format (`docs/design/state-machines.md`): the
/// engine's own, or the one `graph` names among a project's `graphs/<id>.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Behaviour {
    /// `idle`, `patrol` or `guard`. Default `idle`.
    pub mode: BehaviourMode,
    /// The patrol's points `[x, z]`, at most 256; a patrol needs at least one. Default none.
    pub route: Vec<[f64; 2]>,
    /// How it walks to them: `straight` (default, left out of the file) or `nav`, over the
    /// navigation mesh.
    #[serde(skip_serializing_if = "WalkStyle::is_straight")]
    pub path: WalkStyle,
    /// Whether it closes a door it opened on its way behind it, once it is through and clear
    /// of the panel's sweep (`docs/design/navigation.md`, *Doors*). Default false; written only
    /// when true.
    #[serde(skip_serializing_if = "is_off")]
    pub close_behind: bool,
    /// Its side. Characters of another, non-empty team are enemies; at most 200 characters.
    /// A character without a behaviour takes its team from a tag `team:<name>`. Default empty
    /// (no side: it fights nobody and nobody fights it).
    pub team: String,
    /// How far it sees in daylight and clear air, metres, above 0 and at most 10000. Default
    /// 300.
    pub view_range_m: f64,
    /// Its field of view, degrees, above 0 and at most 360. Default 120.
    pub fov_deg: f64,
    /// How far away it fires at an enemy it sees, metres, above 0 and at most 10000; farther
    /// it walks towards it. Default 200.
    pub engage_range_m: f64,
    /// Its aim error, milliradians (the radius of a uniform cone), 0 to 1000. Default 3.
    pub aim_error_mrad: f64,
    /// Seconds between first seeing an enemy and firing, 0 to 3600. Default 0.6.
    pub reaction_s: f64,
    /// Seconds it searches after losing sight of an enemy or hearing a shot, 0 to 3600.
    /// Default 15.
    pub search_s: f64,
    /// General skill, 0 to 1: scales its reaction time and its spot time (at 1 the numbers as
    /// given; at 0 twice as long). Default 1.
    #[serde(skip_serializing_if = "is_one")]
    pub skill: f64,
    /// Precision, 0 to 1: scales its aim error only (at 1 the errors as given; at 0 four
    /// times as large). Default 1.
    #[serde(skip_serializing_if = "is_one")]
    pub precision: f64,
    /// Seconds an enemy in plain view at half its effective view range takes to be fully
    /// known (spotted), 0 to 3600; closer, moving or firing it is known sooner, in darkness,
    /// mist or leaves later. 0: known at first sight. Default 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub spot_time_s: f64,
    /// Seconds of keeping a target in view over which its aim error falls from
    /// `aim_error_mrad` to `aim_error_floor_mrad`, 0 to 3600. 0: the aim does not settle.
    /// Default 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub aim_settle_s: f64,
    /// The aim error a settled aim reaches, milliradians, 0 to 1000 (at most
    /// `aim_error_mrad` counts). Default 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub aim_error_floor_mrad: f64,
    /// Courage, 0 to 1: how much of the stress of a near miss it shrugs off (1: all of it).
    /// Default 1.
    #[serde(skip_serializing_if = "is_one")]
    pub courage: f64,
    /// How far around itself it looks for cover in combat, metres, 0 to 100. 0: it does not
    /// take cover. Default 0.
    #[serde(skip_serializing_if = "is_zero")]
    pub cover_search_m: f64,
    /// Seconds out of sight in which what it knew of an enemy fades away, 0 to 3600. Default
    /// [`DEFAULT_CALM_S`].
    #[serde(skip_serializing_if = "is_default_calm")]
    pub calm_s: f64,
    /// The alertness it starts in and never drops below: `safe`, `aware` or `combat`. Default
    /// `safe`.
    #[serde(skip_serializing_if = "Alertness::is_safe")]
    pub alertness: Alertness,
    /// The id of the state machine it decides with: a graph of the project's `graphs/<id>.json`
    /// whose every state names a doing the engine has (`idle`, `patrol`, `guard`, `alert`,
    /// `engage`, `search`, `return`), or `behaviour` for the engine's own. Default empty: the
    /// engine's own. Written only when set (`docs/design/state-machines.md`, *A behaviour's
    /// graph*).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub graph: String,
    /// How much the leaves of the plants count against a wall in its choice of a cover, 0 to
    /// 1: a candidate scores `protection + concealment_weight * concealment`, where
    /// `concealment` is what the plants along the threats' lines of sight take away (0 to 1;
    /// `query.cover`). 0.5: a bush that hides it all is worth half a wall; 0: it never hides
    /// in vegetation. Default 0.5.
    #[serde(skip_serializing_if = "is_half")]
    pub concealment_weight: f64,
    /// From how close to an enemy a behaviour hidden in vegetation (concealment, no cover)
    /// fires anyway, metres, 0 to 10000: a shot shows the shooter for a while, so farther off
    /// it holds its fire until the enemy fires or a round misses it close. Default 20.
    #[serde(skip_serializing_if = "is_default_concealed_fire_range")]
    pub concealed_fire_range_m: f64,
    /// The share of its health below which it stays down behind the cover it reached instead
    /// of stepping out to fire, 0 (never) to 1 (from the first wound). With `cover_search_m`.
    /// Default 0.3.
    #[serde(skip_serializing_if = "is_default_wounded_below")]
    pub wounded_below: f64,
    /// How close an enemy it sees from behind its cover is for it to stay and fight there
    /// instead of leaving for a better cover, and how near one it hears outside its view for it
    /// to turn to him, metres, 0 to 10000. With `cover_search_m`.
    /// Default 20.
    #[serde(skip_serializing_if = "is_default_close_fight")]
    pub close_fight_m: f64,
    /// How many times in a row it leaves a cover where an enemy sees it for a better one before
    /// it fights from where it is, 0 to 10; counted anew once a cover hid it. With
    /// `cover_search_m`. Default 2.
    #[serde(skip_serializing_if = "is_default_cover_tries")]
    pub cover_tries: u8,
    /// The alertness from which a patrol is **wary**: it walks at `wary_pace` and stands
    /// `wary_pause_s` at each corner of its route, looking towards the last shot it heard or
    /// the enemy it last knew. `safe`, `aware` or `combat` (never, below the level). Default
    /// `aware`.
    #[serde(skip_serializing_if = "Alertness::is_aware")]
    pub wary_at: Alertness,
    /// The alertness from which a patrol **leaves its route** to search where it last knew an
    /// enemy or heard a shot, and returns when it has looked there for `search_s`. Default
    /// `combat`.
    #[serde(skip_serializing_if = "Alertness::is_combat")]
    pub alert_at: Alertness,
    /// The pace of a wary patrol: a share of its walking speed, 0.25 (the slowest pace) to 1.
    /// Default 0.5.
    #[serde(skip_serializing_if = "is_half")]
    pub wary_pace: f64,
    /// How long a wary patrol stands at each corner of its route, looking, seconds, 0 to
    /// 3600. Default 2.
    #[serde(skip_serializing_if = "is_two")]
    pub wary_pause_s: f64,
    /// How long a patrol remembers a shot it heard, and is wary of it, seconds, 0 to 3600. A
    /// behaviour without the AI numbers searches towards the shot, as it always did. Default
    /// 15.
    #[serde(skip_serializing_if = "is_fifteen")]
    pub wary_s: f64,
    /// Whether a patrol, or a guard (2026-12-11), crouches while it is wary or alert
    /// (`docs/design/ai.md`, *A stance from alertness*): from the alertness `wary_at` every
    /// input it writes asks for the crouch, walking and standing alike, until it is calm
    /// again; a stance ordered with a `stance:<name>` tag (`gm.order`) wins, and so does a
    /// cover that names a stance (a fallen trunk's, a low wall's). One of the AI numbers: a
    /// behaviour that sets only this one knows its enemies gradually and has a mode (a
    /// patrol's as it remembers, a guard's as its alertness is). Default false; written only
    /// when true.
    #[serde(skip_serializing_if = "is_off")]
    pub crouch_when_wary: bool,
    /// How it chooses the fire mode of its launcher by the range to what it fires at
    /// (`docs/design/ai.md`, *The fire mode by range*): the first rule whose `within_m`
    /// covers the range names the mode, and a rule without `within_m` (the last) any range.
    /// It presses `fire_mode` until its launcher is on that mode, and fires as the mode asks:
    /// in `semi` one aimed shot a press at `shot_interval_s`, in `burst` a burst then a
    /// pause, in `auto` while it has the target. Empty: it never touches the selector and
    /// holds `fire`, as every behaviour did before. Default none; written only when there is
    /// one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub select: Vec<Select>,
    /// Seconds between the presses of `fire` of a behaviour that selects its fire mode, 0
    /// (as fast as the launcher cycles) to 3600. Left out: the launcher's own cycle in
    /// `semi`, a burst's time and a shot's in `burst`. Written only when set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shot_interval_s: Option<f64>,
    /// What it does when something the navigation mesh does not know holds its character
    /// back (`docs/design/navigation.md`, *Held back by what the mesh does not know*): how
    /// long before it says so and how many times it tries to get round it
    /// (`gamecraft_world::HeldRule`). The seconds count for every way of walking; the tries
    /// for a behaviour with `path: "nav"` only: one that walks straight is only said to be
    /// held. Default none: the engine's numbers; written only when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<crate::held_rule::HeldRule>,
    /// The orders that wait behind the one it follows (`mode` and `route`), first to come
    /// first, at most [`MAX_QUEUED_ORDERS`]: `gm.order {queue: true}` adds one, and the engine
    /// takes the first when the order before it is done (a walk to one point that arrived;
    /// an order without an end is done at once). The simulation does not read it. Default
    /// none; written only when there is one (`docs/guide/game-master.md`, *A queue of orders*).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<QueuedOrder>,
}

/// Most orders that wait in a [`Behaviour::queue`].
pub const MAX_QUEUED_ORDERS: usize = 32;

/// One order waiting in a [`Behaviour::queue`]: the mode and the route the behaviour gets when
/// its turn comes. A walk to a point is a patrol of one point, as `gm.order` writes a move.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QueuedOrder {
    /// `idle` (hold), `patrol` (a walk to one point, or a loop over several) or `guard`.
    pub mode: BehaviourMode,
    /// The points `[x, z]` of a patrol, at most 256; a patrol needs at least one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub route: Vec<[f64; 2]>,
}

impl QueuedOrder {
    /// Whether it ends: a walk to one point does, when the character is there. A hold, a
    /// guard and a patrol over several points go on until another order replaces them.
    pub fn ends(&self) -> bool {
        self.mode == BehaviourMode::Patrol && self.route.len() == 1
    }
}

/// One rule of a [`Behaviour::select`]: the fire mode to use within a range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Select {
    /// The mode the launcher is put on.
    pub mode: FireMode,
    /// Up to which range to the target, metres, above 0 and at most [`BEHAVIOUR_RANGE_MAX_M"].
    /// Left out on the last rule only: any range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within_m: Option<f64>,
}

/// The default of [`Behaviour::calm_s`], seconds.
pub const DEFAULT_CALM_S: f64 = 30.0;
/// The default of [`Behaviour::concealed_fire_range_m`], metres.
pub const DEFAULT_CONCEALED_FIRE_RANGE_M: f64 = 20.0;
/// The default of [`Behaviour::wounded_below`], a share of its health.
pub const DEFAULT_WOUNDED_BELOW: f64 = 0.3;
/// The default of [`Behaviour::close_fight_m`], metres.
pub const DEFAULT_CLOSE_FIGHT_M: f64 = 20.0;
/// The default of [`Behaviour::cover_tries`].
pub const DEFAULT_COVER_TRIES: u8 = 2;
/// The default of [`Behaviour::wary_s`], seconds.
pub const DEFAULT_WARY_S: f64 = 15.0;

/// The id of the engine's own behaviour graph, which [`Behaviour::graph`] may name: the one a
/// behaviour that names none runs (`docs/design/state-machines.md`).
pub const OWN_BEHAVIOUR_GRAPH: &str = "behaviour";
/// Most characters in the id of a behaviour's graph ([`Behaviour::graph`]), as a graph's file
/// is named.
pub const MAX_GRAPH_ID_CHARS: usize = 64;

/// Whether a flag is off (`Behaviour::close_behind`): only an on flag is written.
fn is_off(set: &bool) -> bool {
    !*set
}

/// Bit equality: only the exact default is left out.
fn is_default_calm(v: &f64) -> bool {
    v.to_bits() == DEFAULT_CALM_S.to_bits()
}

/// Bit equality: only the exact default is left out.
fn is_half(v: &f64) -> bool {
    v.to_bits() == 0.5f64.to_bits()
}

/// Bit equality: only the exact default is left out.
fn is_two(v: &f64) -> bool {
    v.to_bits() == 2.0f64.to_bits()
}

/// Bit equality: only the exact default is left out.
fn is_fifteen(v: &f64) -> bool {
    v.to_bits() == 15.0f64.to_bits()
}

/// Bit equality: only the exact default is left out.
fn is_default_concealed_fire_range(v: &f64) -> bool {
    v.to_bits() == DEFAULT_CONCEALED_FIRE_RANGE_M.to_bits()
}

/// Bit equality: only the exact default is left out.
fn is_default_wounded_below(v: &f64) -> bool {
    v.to_bits() == DEFAULT_WOUNDED_BELOW.to_bits()
}

/// Bit equality: only the exact default is left out.
fn is_default_close_fight(v: &f64) -> bool {
    v.to_bits() == DEFAULT_CLOSE_FIGHT_M.to_bits()
}

fn is_default_cover_tries(v: &u8) -> bool {
    *v == DEFAULT_COVER_TRIES
}

/// How alert a [`Behaviour`] is: `safe` (nothing noticed), `aware` (it searches, knows an
/// enemy or heard a shot) or `combat` (it reacts to an enemy, or a near miss has it
/// suppressed). The simulation derives it every tick from what the behaviour knows; the
/// behaviour's `alertness` is the floor it never drops below (`docs/design/ai.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Alertness {
    /// Nothing noticed.
    #[default]
    Safe,
    /// Something noticed.
    Aware,
    /// In contact.
    Combat,
}

impl Alertness {
    /// Every alertness, as in JSON.
    pub const NAMES: [&'static str; 3] = ["safe", "aware", "combat"];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Alertness::Safe => "safe",
            Alertness::Aware => "aware",
            Alertness::Combat => "combat",
        }
    }

    /// The alertness of a name as in JSON.
    pub fn from_name(name: &str) -> Option<Alertness> {
        match name {
            "safe" => Some(Alertness::Safe),
            "aware" => Some(Alertness::Aware),
            "combat" => Some(Alertness::Combat),
            _ => None,
        }
    }

    /// Whether it is the default, `safe` (serde's `skip_serializing_if` passes the value).
    fn is_safe(&self) -> bool {
        *self == Alertness::Safe
    }

    /// The order of the levels: safe 0, aware 1, combat 2.
    pub fn rank(self) -> u8 {
        match self {
            Alertness::Safe => 0,
            Alertness::Aware => 1,
            Alertness::Combat => 2,
        }
    }

    /// Whether it is `aware` (serde's `skip_serializing_if` passes the value): the default of
    /// a behaviour's `wary_at`.
    fn is_aware(&self) -> bool {
        *self == Alertness::Aware
    }

    /// Whether it is `combat` (serde's `skip_serializing_if` passes the value): the default of
    /// a behaviour's `alert_at`.
    fn is_combat(&self) -> bool {
        *self == Alertness::Combat
    }
}

impl Default for Behaviour {
    fn default() -> Self {
        Behaviour {
            mode: BehaviourMode::Idle,
            route: Vec::new(),
            path: WalkStyle::Straight,
            close_behind: false,
            team: String::new(),
            view_range_m: 300.0,
            fov_deg: 120.0,
            engage_range_m: 200.0,
            aim_error_mrad: 3.0,
            reaction_s: 0.6,
            search_s: 15.0,
            skill: 1.0,
            precision: 1.0,
            spot_time_s: 0.0,
            aim_settle_s: 0.0,
            aim_error_floor_mrad: 0.0,
            courage: 1.0,
            cover_search_m: 0.0,
            calm_s: DEFAULT_CALM_S,
            alertness: Alertness::Safe,
            graph: String::new(),
            concealment_weight: 0.5,
            concealed_fire_range_m: DEFAULT_CONCEALED_FIRE_RANGE_M,
            wounded_below: DEFAULT_WOUNDED_BELOW,
            close_fight_m: DEFAULT_CLOSE_FIGHT_M,
            cover_tries: DEFAULT_COVER_TRIES,
            wary_at: Alertness::Aware,
            alert_at: Alertness::Combat,
            wary_pace: 0.5,
            wary_pause_s: 2.0,
            wary_s: DEFAULT_WARY_S,
            crouch_when_wary: false,
            select: Vec::new(),
            shot_interval_s: None,
            held: None,
            queue: Vec::new(),
        }
    }
}

impl Behaviour {
    /// Whether it chooses its launcher's fire mode by range ([`Behaviour::select`]): then
    /// the simulation keeps its trigger rhythm.
    pub fn selects_mode(&self) -> bool {
        !self.select.is_empty()
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if self.route.len() > MAX_ROUTE_POINTS {
            return Err(ctx.invalid(
                "behaviour.route",
                format!("{} points", self.route.len()),
                format!("a route has at most {MAX_ROUTE_POINTS} points"),
            ));
        }
        if self.mode == BehaviourMode::Patrol && self.route.is_empty() {
            return Err(ctx.invalid(
                "behaviour.route",
                "empty",
                "a patrol needs at least one point [x, z]; give a route or use mode \"guard\"",
            ));
        }
        for (i, point) in self.route.iter().enumerate() {
            for (axis, &v) in point.iter().enumerate() {
                ctx.range(
                    || format!("behaviour.route[{i}][{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        if self.queue.len() > MAX_QUEUED_ORDERS {
            return Err(ctx.invalid(
                "behaviour.queue",
                format!("{} orders", self.queue.len()),
                format!("a queue holds at most {MAX_QUEUED_ORDERS} orders"),
            ));
        }
        for (n, queued) in self.queue.iter().enumerate() {
            if queued.route.len() > MAX_ROUTE_POINTS {
                return Err(ctx.invalid(
                    format!("behaviour.queue[{n}].route"),
                    format!("{} points", queued.route.len()),
                    format!("a route has at most {MAX_ROUTE_POINTS} points"),
                ));
            }
            if queued.mode == BehaviourMode::Patrol && queued.route.is_empty() {
                return Err(ctx.invalid(
                    format!("behaviour.queue[{n}].route"),
                    "empty",
                    "a queued patrol needs at least one point [x, z]",
                ));
            }
            for (i, point) in queued.route.iter().enumerate() {
                for (axis, &v) in point.iter().enumerate() {
                    ctx.range(
                        || format!("behaviour.queue[{n}].route[{i}][{axis}]"),
                        v,
                        -MAX_COORDINATE_M,
                        MAX_COORDINATE_M,
                        " metres",
                    )?;
                }
            }
        }
        ctx.text("behaviour.team", &self.team, MAX_NAME_CHARS)?;
        above_zero(
            ctx,
            "behaviour.view_range_m",
            self.view_range_m,
            BEHAVIOUR_RANGE_MAX_M,
            " metres",
        )?;
        above_zero(ctx, "behaviour.fov_deg", self.fov_deg, 360.0, " degrees")?;
        above_zero(
            ctx,
            "behaviour.engage_range_m",
            self.engage_range_m,
            BEHAVIOUR_RANGE_MAX_M,
            " metres",
        )?;
        ctx.range(
            "behaviour.aim_error_mrad",
            self.aim_error_mrad,
            0.0,
            AIM_ERROR_MAX_MRAD,
            " milliradians",
        )?;
        ctx.range(
            "behaviour.reaction_s",
            self.reaction_s,
            0.0,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?;
        ctx.range(
            "behaviour.search_s",
            self.search_s,
            0.0,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?;
        for (field, value) in [
            ("behaviour.skill", self.skill),
            ("behaviour.precision", self.precision),
            ("behaviour.courage", self.courage),
        ] {
            ctx.range(field, value, 0.0, 1.0, "")?;
        }
        for (field, value) in [
            ("behaviour.spot_time_s", self.spot_time_s),
            ("behaviour.aim_settle_s", self.aim_settle_s),
            ("behaviour.calm_s", self.calm_s),
        ] {
            ctx.range(field, value, 0.0, BEHAVIOUR_TIME_MAX_S, " seconds")?;
        }
        ctx.range(
            "behaviour.aim_error_floor_mrad",
            self.aim_error_floor_mrad,
            0.0,
            AIM_ERROR_MAX_MRAD,
            " milliradians",
        )?;
        ctx.range(
            "behaviour.cover_search_m",
            self.cover_search_m,
            0.0,
            COVER_SEARCH_MAX_M,
            " metres",
        )?;
        ctx.range(
            "behaviour.concealment_weight",
            self.concealment_weight,
            0.0,
            1.0,
            "",
        )?;
        ctx.range(
            "behaviour.concealed_fire_range_m",
            self.concealed_fire_range_m,
            0.0,
            BEHAVIOUR_RANGE_MAX_M,
            " metres",
        )?;
        ctx.range("behaviour.wounded_below", self.wounded_below, 0.0, 1.0, "")?;
        ctx.range(
            "behaviour.close_fight_m",
            self.close_fight_m,
            0.0,
            BEHAVIOUR_RANGE_MAX_M,
            " metres",
        )?;
        ctx.range(
            "behaviour.cover_tries",
            f64::from(self.cover_tries),
            0.0,
            f64::from(COVER_TRIES_MAX),
            "",
        )?;
        ctx.range(
            "behaviour.wary_pace",
            self.wary_pace,
            BEHAVIOUR_PACE_MIN,
            1.0,
            "",
        )?;
        for (field, value) in [
            ("behaviour.wary_pause_s", self.wary_pause_s),
            ("behaviour.wary_s", self.wary_s),
        ] {
            ctx.range(field, value, 0.0, BEHAVIOUR_TIME_MAX_S, " seconds")?;
        }
        if let Some(seconds) = self.shot_interval_s {
            ctx.range(
                "behaviour.shot_interval_s",
                seconds,
                0.0,
                BEHAVIOUR_TIME_MAX_S,
                " seconds",
            )?;
        }
        if self.select.len() > SELECT_RULES_MAX {
            return Err(ctx.invalid(
                "behaviour.select",
                format!("{} rules", self.select.len()),
                format!("it lists at most {SELECT_RULES_MAX} rules, one per fire mode"),
            ));
        }
        for (at, rule) in self.select.iter().enumerate() {
            if self
                .select
                .get(..at)
                .is_some_and(|before| before.iter().any(|r| r.mode == rule.mode))
            {
                return Err(ctx.invalid(
                    format!("behaviour.select[{at}].mode"),
                    rule.mode.name(),
                    format!("`{}` is listed twice", rule.mode.name()),
                ));
            }
            if let Some(within_m) = rule.within_m {
                let field = format!("behaviour.select[{at}].within_m");
                ctx.positive(field.clone(), within_m, " metres")?;
                ctx.range(field, within_m, 0.0, BEHAVIOUR_RANGE_MAX_M, " metres")?;
            } else if at != self.select.len() - 1 {
                return Err(ctx.invalid(
                    format!("behaviour.select[{at}].within_m"),
                    "left out",
                    "only the last rule may leave `within_m` out (any range): give the range \
                     this rule covers, or move it to the end",
                ));
            }
        }
        if let Some(held) = &self.held {
            held.validate(ctx)?;
        }
        if self.wary_at.rank() > self.alert_at.rank() {
            return Err(ctx.invalid(
                "behaviour.alert_at",
                self.alert_at.name(),
                format!(
                    "at least `wary_at` ({}) or higher: a patrol cannot be alert before it is wary",
                    self.wary_at.name()
                ),
            ));
        }
        // An id, as a graph's file is named; empty for the engine's own.
        let plain = self
            .graph
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if self.graph.len() > MAX_GRAPH_ID_CHARS || (!self.graph.is_empty() && !plain) {
            return Err(ctx.invalid(
                "behaviour.graph",
                self.graph.clone(),
                format!(
                    "it must be the id of a graph of the project (1 to {MAX_GRAPH_ID_CHARS} ASCII \
                     letters, digits, `-` and `_`), or left out for the engine's own"
                ),
            ));
        }
        Ok(())
    }

    /// Whether [`Behaviour::graph`] names the engine's own machine (empty, or its id).
    pub fn runs_own_graph(&self) -> bool {
        self.graph.is_empty() || self.graph == OWN_BEHAVIOUR_GRAPH
    }

    /// Whether any of skill, precision, detection, settling, courage, cover, concealment,
    /// the pause behind a cover, calm, alertness, the patrol's numbers and the stance from alertness is not at its
    /// default. A behaviour of a world that sets none of them decides as it always did, and
    /// the simulation keeps no knowledge, stress or alertness for it.
    pub fn uses_ai_numbers(&self) -> bool {
        let d = Behaviour::default();
        self.skill != d.skill
            || self.precision != d.precision
            || self.spot_time_s != d.spot_time_s
            || self.aim_settle_s != d.aim_settle_s
            || self.aim_error_floor_mrad != d.aim_error_floor_mrad
            || self.courage != d.courage
            || self.cover_search_m != d.cover_search_m
            || self.calm_s != d.calm_s
            || self.alertness != d.alertness
            || self.concealment_weight != d.concealment_weight
            || self.concealed_fire_range_m != d.concealed_fire_range_m
            || self.wounded_below != d.wounded_below
            || self.close_fight_m != d.close_fight_m
            || self.cover_tries != d.cover_tries
            || self.wary_at != d.wary_at
            || self.alert_at != d.alert_at
            || self.wary_pace != d.wary_pace
            || self.wary_pause_s != d.wary_pause_s
            || self.wary_s != d.wary_s
            || self.crouch_when_wary
    }
}
