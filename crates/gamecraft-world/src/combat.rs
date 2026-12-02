//! The components of fighting: `launcher` (something that fires projectiles), `health` (what
//! a hit takes away) and `behaviour` (a small state machine that patrols, reacts and fires).
//! They name no weapon or soldier: a pack fills them in for a rifle, a bow or a mortar
//! (`docs/design/ballistics.md`).

use crate::WorldError;
use crate::error::Ctx;
use crate::limits::{
    AIM_ERROR_MAX_MRAD, BALLISTIC_COEFFICIENT_MAX, BEHAVIOUR_RANGE_MAX_M, BEHAVIOUR_TIME_MAX_S,
    BLEED_DOWN_SHARE_MAX, BLEED_DOWN_SHARE_MIN, BLOOD_VOLUME_MAX_ML, DAMAGE_PER_JOULE_MAX,
    DISPERSION_MAX_MRAD, FRAGMENTS_MAX, HEALTH_MAX, LAUNCHER_TIME_MAX_S, LEVEL_MAX_DB,
    MAGAZINE_MAX, MAX_COORDINATE_M, MAX_FLIGHT_MAX_S, MAX_NAME_CHARS, MAX_ROUTE_POINTS,
    MUZZLE_VELOCITY_MAX_MPS, PENETRATOR_MAX, PROJECTILE_DIAMETER_MAX_MM, PROJECTILE_MASS_MAX_KG,
    SHAPE_SIZE_MAX_M, SIGHT_HEIGHT_MAX_M, SOUND_RANGE_MAX_M, TISSUE_DEPTH_MAX_M, ZERO_RANGE_MAX_M,
};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// The default of [`Launcher::penetrator`]: a plain lead-core ball round.
fn one() -> f64 {
    1.0
}

/// Bit equality: only the exact default is left out.
fn is_one(v: &f64) -> bool {
    v.to_bits() == 1.0f64.to_bits()
}

/// `value` must be finite, above 0 and at most `max`.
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
    /// Speed of the projectile leaving the muzzle, metres per second, above 0 and at most
    /// 3000. Default 800.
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
    /// (`m4.shot`): the layers the window mixes where it hears the shot
    /// (`docs/design/sound.md`, *Layers*). Left out: the one sample of the pack's
    /// `sounds.blast` for the weapon, as before. Written only when set. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_event: Option<String>,
    /// The fire modes the launcher has, in the order the `fire_mode` action steps through them
    /// (`safe`, `semi`, `burst`, `auto`), each at most once: 1 to 4. It starts on the first.
    /// Without a `fire_modes` a launcher fires while `fire` is held, as every launcher did
    /// before modes, and `fire_mode` changes nothing. Left out: not said. Not written when
    /// left out (`docs/design/ballistics.md`, *Fire modes and zeroes*).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_modes: Option<Vec<FireMode>>,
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
}

/// Most weapons a character can carry.
pub const WEAPON_SLOTS_MAX: usize = 8;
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
        }
        Ok(())
    }
}

/// Most fire modes a launcher declares.
pub const FIRE_MODES_MAX: usize = 4;
/// Most settings of a zero a launcher declares.
pub const ZERO_SETTINGS_MAX: usize = 32;
/// Most shots one burst counts.
pub const BURST_SHOTS_MAX: u32 = 1000;

/// A fire mode of a launcher ([`Launcher::fire_modes`]): what a press and a hold of `fire` do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
            sound_db: None,
            fragmentation: None,
            sound_event: None,
            fire_modes: None,
            burst_shots: None,
            zeros_m: None,
        }
    }
}

impl Launcher {
    /// The shots of one burst when `burst_shots` is left out.
    pub const DEFAULT_BURST_SHOTS: u32 = 3;

    /// The shots of one press in the `burst` mode.
    pub fn burst(&self) -> u32 {
        self.burst_shots.unwrap_or(Self::DEFAULT_BURST_SHOTS)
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
}

impl Launcher {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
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
                 letters, digits, `-`, `_` and `.`, like m4.shot",
            ));
        }
        Ok(())
    }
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

/// Whether `name` can name a sound event (`m4.shot`, `crack.5.56`): 1 to 64 ASCII letters,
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
/// `current`; at 0 a character is down: it takes no input and stops. A character with hit zones
/// also bleeds ([`blood_volume_ml`](Self::blood_volume_ml)): a hit in a zone with
/// `bleed_ml_per_min` opens a wound, and when the character has lost
/// [`bleed_down_share`](Self::bleed_down_share) of its blood it goes down as a hit that used
/// up its health leaves it (`docs/design/ballistics.md`, *Bleeding*).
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
        Ok(())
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
/// `sim.input` takes it over (until `sim.release`).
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
}

impl Default for Behaviour {
    fn default() -> Self {
        Behaviour {
            mode: BehaviourMode::Idle,
            route: Vec::new(),
            path: WalkStyle::Straight,
            team: String::new(),
            view_range_m: 300.0,
            fov_deg: 120.0,
            engage_range_m: 200.0,
            aim_error_mrad: 3.0,
            reaction_s: 0.6,
            search_s: 15.0,
        }
    }
}

impl Behaviour {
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
        )
    }
}
