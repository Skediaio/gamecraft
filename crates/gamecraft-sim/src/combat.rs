//! Launchers, projectiles in flight, hits, damage and `down`, and the sound of shots.
//!
//! - **Firing.** A launcher fires when its character's input holds `fire` (every `rate_s`
//!   while held) or by [`crate::Sim::fire`]. A shot needs the launcher ready: `rate_s` after
//!   the last shot, and after the last shot of a magazine `reload_s` (or `rate_s` when longer)
//!   before a full magazine. The muzzle, the bore, is where the launcher aims from: a
//!   character's eyes (where its stance and lean put them: [`crate::Posture::eye`]), or
//!   `muzzle_height_m` above any other entity's position, lowered by `sight_height_m` when
//!   the launcher has a sight. The direction is the yaw and pitch asked for, the sight line,
//!   raised over it by the elevation of the launcher's zero when it has one
//!   ([`crate::aim::zero_elevation_deg`]: [`Shot::elevation_deg`]), turned by the
//!   dispersion: a uniform draw in a cone of `dispersion_mrad`, times how badly the shooter
//!   shoots ([`crate::Posture::spread`]: crouched and prone steadier, moving worse) and,
//!   while the character's input holds `aiming` (aiming down its sights), in
//!   [`crate::AIM_DISPERSION_SHARE`] of what is left (the same draw in a narrower cone), from
//!   the world's seeded stream forked by [`LABEL_DISPERSION`], the launcher's entity id and
//!   its shot number. The shooter's own motion is not added.
//! - **The round in the shot** (`docs/design/ballistics.md`, *The round in the shot*). A
//!   launcher that names ammunition (`ammo`, `loadout`, `pattern`) fires the round
//!   [`gamecraft_world::round_at`] gives for its magazine's next shot, a card of the catalog
//!   the host handed the world ([`gamecraft_world::World::set_ammo_catalog`]): the projectile
//!   flies with the round's numbers instead of the launcher's own. A round that fires `blank`
//!   gives the report of a shot without a projectile; one that fires `none` makes the pull a
//!   dry one and the action cycles it out. A launcher that names no ammunition, and a shot
//!   the launcher names no round for, fly and hash as they always did.
//! - **Hearing.** In a world without `sound` settings: every character but the shooter whose
//!   eyes are within `sound_range_m` of the muzzle, and that is not down, hears the shot: a
//!   `heard` event ([`heard_within`]). In a world with them the shot is a sound of a level
//!   at 1 m ([`crate::sound::shot_level_db`]) heard by that level at the ear
//!   ([`crate::sound`]).
//! - **Revealing.** The shot shows the shooter: for [`crate::perception::REVEAL_S`] it is seen
//!   within [`crate::perception::REVEAL_RANGE_M`] where the line is clear, whatever the light
//!   and the leaves.
//! - **Flight.** Per tick, projectiles in id order, each over [`crate::PROJECTILE_SUBSTEPS`]
//!   substeps of [`crate::ballistics::advance`]. The segment flown in a substep is tested
//!   against the terrain, every entity's shape (solid or not) and the capsules of the
//!   characters near it (feet to head by its posture, `radius_m`; lying along the ground when
//!   prone), found through the cells of the tick ([`crate::cells`]) or, by
//!   [`Cast::Walk`], over every character; the nearest hit ends the flight with a `hit`
//!   event, unless the surface is made of a material and the round goes through it or bounces
//!   off it ([`crate::penetrate`]: `penetrate` and `ricochet` events, then the same substep
//!   goes on). A substep whose way crosses the surface of a water area going down says a
//!   `splash` event where it does ([`crate::water`], *Splashes*) and the round flies on: water
//!   changes no round's way. The
//!   shooter's own capsule and shape are left out for its first [`SELF_HIT_GRACE_S`]. A flight
//!   also ends, without a hit, after the launcher's `max_flight_s`, below the terrain, farther
//!   outside the terrain than its size, below [`crate::FALL_FLOOR_M`] without terrain, or
//!   beyond the coordinate limit of the world document.
//! - **Damage.** A hit takes `energy_j * damage_per_joule - armor` (at least 0) from the
//!   `health` of the entity hit, `energy_j` being `mass * speed^2 / 2` at the hit; the hit that
//!   brings it to 0 produces a `down` event. A downed character takes no input and stops.
//! - **Bodies with hit zones** ([`crate::zones`]). A character with a `hit_zones` or a `plates`
//!   component is not one volume: the round meets the zones of its body where its posture puts
//!   them, a plate over a zone first, and what each zone it passes costs it (its share of the
//!   damage, its rule that downs at once, a limb's function) is written when the substep is
//!   flown. A round that leaves such a body flies on into what is behind it.
//! - **A wound's clock** ([`crate::PendingDown`]). A hit that leaves a zone's `down_after_above_j`
//!   in a zone with `down_after_s` starts a clock: a `wounded` event says the tick the
//!   character will go down in, the earliest clock of a character stands, and until that tick
//!   it fights on as the wound left it. From that tick it is down, with a `down` event that is
//!   `delayed`; a down by any other cause drops the clock.
//! - **Bleeding** ([`crate::bleed`]). A hit that leaves a zone's `bleed_above_j` in a zone with
//!   `bleed_ml_per_min` opens a wound there (a `bleeding` event): every tick costs the
//!   character blood at the rates of its wounds added up, and when it has lost
//!   `bleed_down_share` of its blood it is down from that tick on, through the same slot as a
//!   clock, `delayed` and `cause: bleed`, with the zone that bled most. A hit that downs the
//!   character itself opens none; a down by any other cause ends the bleeding.

use gamecraft_math::{Portable, Rng, deg_to_rad, yaw_forward};
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{
    AmmoCase, Entity, EntityId, Environment, Fires, Fragmentation, HeightField, Launcher,
    Penetration, Tracer, World, round_at,
};
use serde::Serialize;

use std::collections::BTreeMap;

use crate::ballistics::{Flight, SUBSTEP_S, advance, air_at};
use crate::bleed::Bleeding;
use crate::cells::{Capsule, CharacterCells};
use crate::incapacity::{self, Downed};
use crate::index::SpatialIndex;
use crate::penetrate;
use crate::ray::{self, Strike};
use crate::vehicle_damage::{ZoneHealth, ZoneHit};
use crate::water::Waters;
use crate::wear::WornPlates;
use crate::zones::Wound;
use crate::{Body, Cause, EventKind, FALL_FLOOR_M, PROJECTILE_SUBSTEPS, PendingDown, Posture};

/// The label of the dispersion's random stream (forked from the world seed).
pub const LABEL_DISPERSION: u64 = 0xD15B_E25E;
/// Seconds of flight during which a projectile cannot hit its own shooter.
pub const SELF_HIT_GRACE_S: f64 = 0.25;
/// A launcher counts as ready when less than this is left of its wait, seconds (sums of tick
/// lengths are not exact).
const READY_EPSILON_S: f64 = 1e-9;
/// A projectile this far below the terrain has gone through it, metres.
const BELOW_GROUND_M: f64 = 0.01;
/// Most projectiles in flight at once; a shot beyond it is refused.
pub const MAX_PROJECTILES: usize = 10_000;

/// A projectile in flight.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Projectile {
    /// Its number, counted from 1 since the start; never reused.
    pub id: u64,
    /// The entity whose launcher fired it.
    pub shooter: EntityId,
    /// World position, metres.
    pub position: [f64; 3],
    /// Velocity, metres per second.
    pub velocity: [f64; 3],
    /// Seconds since it was fired.
    pub age_s: f64,
    /// Mass, kilograms (from the launcher).
    pub mass_kg: f64,
    /// Ballistic coefficient, kg/m2 (from the launcher).
    pub ballistic_coefficient: f64,
    /// Damage per joule (from the launcher).
    pub damage_per_joule: f64,
    /// Longest flight, seconds (from the launcher).
    pub max_flight_s: f64,
    /// The round's diameter, millimetres (from the launcher): the front it meets a material
    /// with. `None`: the round stops at the first thing it meets.
    pub diameter_mm: Option<f64>,
    /// How well it gets through hard materials (from the launcher).
    pub penetrator: f64,
    /// How far it goes through a body's tissue (from the launcher): `None`, it stops in the
    /// first zone it enters.
    pub tissue_depth_m: Option<f64>,
    /// How much of that depth it has left once it has been through tissue (a round that leaves
    /// a body goes into the next with what is left). Part of the state hash only once it is
    /// less than [`Self::tissue_depth_m`].
    pub tissue_left_m: Option<f64>,
    /// How it breaks up in a body (from the launcher); `None`, it holds together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fragmentation: Option<Fragmentation>,
    /// It broke up in a body: what flies on is its point, and it does not break again. Part
    /// of the state hash once it is set.
    #[serde(skip_serializing_if = "is_false")]
    pub fragmented: bool,
    /// How many surfaces have turned it so far (it went through them or bounced off them): the
    /// first took its stability, and each numbers its random draws. Part of the state hash
    /// once it is not 0.
    pub turns: u32,
    /// The ammunition its launcher named for this shot, when it names a round for it: part
    /// of the state hash then, and only then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<String>,
    /// Where it left the muzzle, world metres: the tracer is measured from here. Not part of
    /// the state hash (it follows from the shot, which a journal replays).
    pub muzzle: [f64; 3],
    /// The tracer it shows, from its round ([`Tracer::ignite_m`] to [`Tracer::burnout_m`] from
    /// the muzzle); `None` draws none of its own. Not part of the state hash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracer: Option<Tracer>,
    /// The round's penetration card, from the launcher or its round
    /// ([`crate::vehicle_damage`]): `None`, it goes through no armour. Not part of the state
    /// hash (it follows from the shot).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penetration: Option<Penetration>,
}

/// How much of its flight a tracer shows behind its head, seconds: at 800 m/s about 32 m.
pub const TRACER_STREAK_S: f64 = 0.04;

/// The streak a picture draws of a projectile in flight: a short line behind its head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Streak {
    /// The tail, world metres.
    pub from: [f64; 3],
    /// The head, world metres.
    pub to: [f64; 3],
    /// Seconds since the projectile was fired.
    pub age_s: f64,
    /// The colour of the round's tracer, linear RGB; `None` for the streak every projectile
    /// of a launcher that names no ammunition draws, in the picture's own colour.
    pub color: Option<[f64; 3]>,
}

impl Projectile {
    /// The streak a picture draws of it `ahead_s` seconds from its last tick (between two
    /// ticks, as the characters are drawn), `streak_s` of flight long at most: the round's
    /// tracer between its ignition and its burnout, measured in a straight line from the
    /// muzzle; the ordinary streak of a shot the launcher named no round for; `None` for a
    /// round without a tracer (nothing shows of it) and before its tracer ignites or after it
    /// burnt out.
    pub fn streak(&self, ahead_s: f64, streak_s: f64) -> Option<Streak> {
        let [px, py, pz] = self.position;
        let [vx, vy, vz] = self.velocity;
        let at = |t: f64| [px + vx * t, py + vy * t, pz + vz * t];
        let head = at(ahead_s);
        let age_s = self.age_s + ahead_s;
        let shown = streak_s.min(age_s).max(0.0);
        // A young round's streak reaches back to its birth: from the muzzle, exactly (the
        // round was faster then, so a line back along today's speed would stop short of it).
        let tail = if shown >= age_s {
            self.muzzle
        } else {
            at(ahead_s - shown)
        };
        let tracer = match (&self.round, &self.tracer) {
            // A launcher's own shot: the streak every projectile drew before ammunition.
            (None, _) => {
                return (tail != head).then_some(Streak {
                    from: tail,
                    to: head,
                    age_s,
                    color: None,
                });
            }
            (Some(_), None) => return None,
            (Some(_), Some(tracer)) => tracer,
        };
        // The burning stretch: from the muzzle, in a straight line (the path bends by a
        // centimetre over the longest burnout).
        let [mx, my, mz] = self.muzzle;
        let toward = |p: [f64; 3]| {
            let d = [p[0] - mx, p[1] - my, p[2] - mz];
            let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            (length.is_finite() && length > 0.0).then_some((d, length))
        };
        let (head_d, head_len) = toward(head)?;
        // The tail is at the muzzle for a round younger than a streak: no direction of its
        // own, so the head's line says where the ignition is.
        let (tail_d, tail_len) = toward(tail).unwrap_or(([0.0; 3], 0.0));
        let far = head_len.min(tracer.burnout_m);
        let near = tail_len.max(tracer.ignite_m);
        if !far.is_finite() || !near.is_finite() || far <= near {
            return None;
        }
        let along = |d: [f64; 3], length: f64, at: f64| {
            let share = at / length;
            [mx + d[0] * share, my + d[1] * share, mz + d[2] * share]
        };
        let to = if far < head_len {
            along(head_d, head_len, far)
        } else {
            head
        };
        let from = if tail_len == 0.0 {
            along(head_d, head_len, near)
        } else if near > tail_len {
            along(tail_d, tail_len, near)
        } else {
            tail
        };
        (from != to).then_some(Streak {
            from,
            to,
            age_s,
            color: Some(tracer.color),
        })
    }
}

/// Whether a flag is off: only an on flag is written.
fn is_false(set: &bool) -> bool {
    !*set
}

/// The state of one launcher that is not in the document.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Magazine {
    /// Shots left before a reload.
    pub left: u32,
    /// Shots fired since the start (numbers the dispersion's draws).
    pub shots: u64,
    /// Seconds until it can fire again.
    pub ready_in_s: f64,
    /// Whether the wait is a reload (the magazine is refilled when it ends).
    pub reloading: bool,
}

impl Magazine {
    /// A full magazine, ready.
    pub(crate) fn full(launcher: &Launcher) -> Magazine {
        Magazine {
            left: launcher.magazine,
            shots: 0,
            ready_in_s: 0.0,
            reloading: false,
        }
    }

    /// Whether it can fire now.
    pub fn ready(&self) -> bool {
        self.ready_in_s <= READY_EPSILON_S && self.left > 0
    }

    /// One tick of waiting: how much the wait ran past nothing by, less than a tick, on the
    /// tick it reaches nothing (0 on every other tick). A shot in that tick carries the
    /// overshoot into its own wait ([`next_wait_s`]), so a rate that is not a whole number of
    /// ticks keeps its fraction; a tick in which nothing fires drops it, and the next shot
    /// starts a fresh cycle.
    pub(crate) fn wait(&mut self, dt: f64, launcher: &Launcher) -> f64 {
        let before = self.ready_in_s;
        let next = before - dt;
        self.ready_in_s = next.max(0.0);
        if self.reloading && self.ready_in_s <= READY_EPSILON_S {
            self.left = launcher.magazine;
            self.reloading = false;
            self.ready_in_s = 0.0;
        }
        if before > READY_EPSILON_S && next < 0.0 {
            -next
        } else {
            0.0
        }
    }

    /// Whether the shot that emptied the magazine started a reload.
    pub(crate) fn shoot(&mut self, launcher: &Launcher, overshoot_s: f64) -> Fired {
        self.count(launcher, Fired::FIRE, overshoot_s)
    }

    /// The same count for a round that is cycled out of the chamber without a shot (an
    /// inert round, [`Fires::None`]): a dry pull, and the reload when it was the last.
    pub(crate) fn cycle_out(&mut self, launcher: &Launcher, overshoot_s: f64) -> Fired {
        self.count(launcher, Fired::DRY, overshoot_s)
    }

    /// The index of the round this magazine fires next, from a full one: how many of its
    /// rounds went before.
    pub(crate) fn next_round(&self, launcher: &Launcher) -> u32 {
        launcher.magazine.saturating_sub(self.left)
    }

    /// Takes one round off the magazine for what the launcher did (`fired`), and says whether
    /// the magazine ran empty: the reload that refills it then begins.
    fn count(&mut self, launcher: &Launcher, fired: Fired, overshoot_s: f64) -> Fired {
        self.left = self.left.saturating_sub(1);
        self.shots = self.shots.saturating_add(1);
        if self.left == 0 {
            self.reloading = true;
            self.ready_in_s = empty_reload_s(launcher).max(launcher.rate_s);
            fired.with(Fired::RELOAD)
        } else {
            self.ready_in_s = next_wait_s(overshoot_s, launcher.rate_s);
            fired
        }
    }
}

/// The wait after a shot fired in the tick the wait before it ran `overshoot_s` past nothing
/// (less than a tick; [`Magazine::wait`]): the rate less what the last cycle ran over, so a
/// rate that is not a whole number of ticks keeps its fraction and the mean rate over a
/// second is the stated one.
pub(crate) fn next_wait_s(overshoot_s: f64, rate_s: f64) -> f64 {
    (rate_s - overshoot_s.clamp(0.0, rate_s)).max(0.0)
}

/// How long the reload after the last round takes: `reload_empty_s` where the launcher has
/// one, else `reload_s`.
pub(crate) fn empty_reload_s(launcher: &Launcher) -> f64 {
    launcher.reload_empty_s.unwrap_or(launcher.reload_s)
}

/// What a launcher did, as the picture takes it (a weapon's clip, a muzzle flash, a kick):
/// never part of the state hash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Fired(u8);

impl Fired {
    /// A projectile left the muzzle.
    pub const FIRE: Fired = Fired(1);
    /// The magazine ran empty: the reload that refills it began.
    pub const RELOAD: Fired = Fired(2);
    /// The trigger was pulled on an empty magazine.
    pub const DRY: Fired = Fired(4);
    /// The selector lever moved: the fire mode changed ([`crate::Sim::fire_mode`]). The mode
    /// itself is state; this only tells the picture, which plays the lever's clip.
    pub const SELECTOR: Fired = Fired(8);

    pub fn fires(self) -> bool {
        self.0 & Self::FIRE.0 != 0
    }

    pub fn reloads(self) -> bool {
        self.0 & Self::RELOAD.0 != 0
    }

    pub fn is_dry(self) -> bool {
        self.0 & Self::DRY.0 != 0
    }

    /// The selector lever moved to another fire mode.
    pub fn selects(self) -> bool {
        self.0 & Self::SELECTOR.0 != 0
    }

    pub(crate) fn with(self, other: Fired) -> Fired {
        Fired(self.0 | other.0)
    }
}

/// The unit direction of a yaw (counter-clockwise from north) and a pitch (up from level).
pub fn aim_direction(yaw_deg: f64, pitch_deg: f64) -> [f64; 3] {
    let f = yaw_forward(yaw_deg);
    let (sin_p, cos_p) = deg_to_rad(pitch_deg).psin_cos();
    [f.x * cos_p, sin_p, f.z * cos_p]
}

/// Where an entity's launcher fires from, its bore: the point it aims from, a character's
/// eyes where its posture puts them ([`Posture::eye`]) or `muzzle_height_m` above any other
/// entity's position, `sight_height_m` lower when the launcher has a sight. The look
/// ([`Shot::pitch_deg`]) is the direction of the sight line from that point.
pub fn muzzle(entity: &Entity, launcher: &Launcher, posture: &Posture) -> [f64; 3] {
    let [x, y, z] = entity.position;
    let sight = match entity.character() {
        Some(c) => posture.eye(entity.position, entity.rotation_y_deg, c),
        None => [x, y + launcher.muzzle_height_m, z],
    };
    lower_to_bore(sight, launcher)
}

/// The bore under the point `sight` a launcher aims from: `sight_height_m` lower when the
/// launcher has a sight above 0, `sight` itself otherwise, bit for bit.
pub(crate) fn lower_to_bore(sight: [f64; 3], launcher: &Launcher) -> [f64; 3] {
    match launcher.sight_height_m {
        Some(height) if height > 0.0 => [sight[0], sight[1] - height, sight[2]],
        _ => sight,
    }
}

/// A uniform offset (yaw, pitch) in radians within a cone of `radius_mrad`, drawn from `rng`.
pub(crate) fn cone_offset(rng: &mut Rng, radius_mrad: f64) -> (f64, f64) {
    if !(radius_mrad.is_finite() && radius_mrad > 0.0) {
        return (0.0, 0.0);
    }
    let r = radius_mrad * 1e-3 * rng.unit().sqrt();
    let angle = 2.0 * core::f64::consts::PI * rng.unit();
    let (sin, cos) = angle.psin_cos();
    (r * cos, r * sin)
}

/// One shot about to leave a muzzle.
pub(crate) struct Shot {
    /// The entity whose launcher fires.
    pub(crate) shooter: EntityId,
    /// The muzzle.
    pub(crate) from: [f64; 3],
    /// Where it is aimed, degrees, before dispersion.
    pub(crate) yaw_deg: f64,
    /// Up from level, degrees, before dispersion.
    pub(crate) pitch_deg: f64,
    /// The launcher's shot number (numbers the dispersion's draw).
    pub(crate) number: u64,
    /// The projectile's id.
    pub(crate) id: u64,
    /// How badly the shooter shoots: the multiple of the launcher's dispersion its posture
    /// and motion ask for (1 exactly for a character standing still).
    pub(crate) spread: f64,
    /// The shooter aims down its sights: the cone of dispersion is
    /// [`crate::AIM_DISPERSION_SHARE`] of what the spread left.
    pub(crate) aiming: bool,
    /// How far the bore is raised over the look, degrees: the elevation of the launcher's zero
    /// ([`crate::Sim::zero_elevation_deg`]), 0 without one.
    pub(crate) elevation_deg: f64,
    /// How far the shots before kicked the shooter's aim off the look, milliradians
    /// `[up, side]` ([`crate::weapon::Kick`]): the round leaves along the kicked aim.
    pub(crate) kick_mrad: [f64; 2],
    /// Where the sway of the shooter's sight line is at this tick, milliradians `[pitch, yaw]`
    /// ([`crate::sway`]): the round leaves along the swayed line.
    pub(crate) sway_mrad: [f64; 2],
    /// What the launcher moves at, world metres per second: a round leaving a ring mount
    /// carries the vehicle's velocity with it ([`crate::mounts`]); `[0, 0, 0]` for a shot of a
    /// character on foot, whose own motion is not added.
    pub(crate) inherit: [f64; 3],
}

/// What a shot flies with: the launcher's own numbers, or the card of the round it names.
/// Its `muzzle_velocity_mps` is the speed at the launcher's barrel: the card's own number,
/// changed by the barrel where the card says how (`docs/design/ballistics.md`, *The barrel*).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Card {
    /// The speed the shot leaves the launcher's barrel at, metres per second.
    pub muzzle_velocity_mps: f64,
    pub(crate) mass_kg: f64,
    pub(crate) ballistic_coefficient: f64,
    pub(crate) diameter_mm: Option<f64>,
    pub(crate) penetrator: f64,
    pub(crate) tissue_depth_m: Option<f64>,
    pub(crate) fragmentation: Option<Fragmentation>,
    /// The tracer the round shows, if any.
    pub(crate) tracer: Option<Tracer>,
    /// The round's penetration card: how far it goes into armour at which speed
    /// ([`crate::vehicle_damage`]); `None`, it goes through no armour.
    pub(crate) penetration: Option<Penetration>,
}

impl Card {
    /// The launcher's own card: what it fires when it names no ammunition, its round at the
    /// launcher's barrel.
    pub(crate) fn of(launcher: &Launcher) -> Card {
        Card {
            muzzle_velocity_mps: launcher.own_muzzle_velocity_mps(),
            mass_kg: launcher.mass_kg,
            ballistic_coefficient: launcher.ballistic_coefficient,
            diameter_mm: launcher.diameter_mm,
            penetrator: launcher.penetrator,
            tissue_depth_m: launcher.tissue_depth_m,
            fragmentation: launcher.fragmentation.clone(),
            tracer: None,
            penetration: launcher.penetration(),
        }
    }

    /// The launcher as the gun that flies this card: itself, with the card's speed and
    /// coefficient where its own were and nothing left of its barrel's arithmetic (so nothing
    /// is added twice). What a firing solution ([`crate::aim::solve`]) and a flight table
    /// take; its zero is still the launcher's.
    pub fn gun(&self, launcher: &Launcher) -> Launcher {
        let mut gun = launcher.clone();
        gun.muzzle_velocity_mps = self.muzzle_velocity_mps;
        gun.ballistic_coefficient = self.ballistic_coefficient;
        gun.barrel_m = None;
        gun.reference_barrel_m = None;
        gun.velocity_per_barrel_m = None;
        gun
    }
}

/// The round a ready launcher fires next, by its magazine's count.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Round {
    /// The launcher's own projectile: it names no ammunition, or no round for this shot.
    Own,
    /// A projectile of the catalog: what it flies with, and the case it leaves.
    Flies(Card, Option<AmmoCase>),
    /// A blank: the report of a shot, nothing that flies. Its case is left all the same.
    Blank(Option<AmmoCase>),
    /// An inert round: the pull is dry, and the action cycles it out whole.
    Inert(Option<AmmoCase>),
    /// The launcher names a round the host handed no card of: nothing happens.
    Unknown(String),
}

/// Which round `launcher` fires at `index` of a full magazine ([`Magazine::next_round`],
/// [`round_at`]): the catalog's card where the launcher names a round and the world has it.
pub(crate) fn round_of_at(world: &World, launcher: &Launcher, index: u32) -> Round {
    let Some(id) = round_at(launcher, index) else {
        return Round::Own;
    };
    let Some(ammo) = world.ammo(id) else {
        return Round::Unknown(id.to_string());
    };
    let case = ammo.case.clone();
    match ammo.fires {
        Fires::Projectile => {
            // The card of a round the host kept is whole (`World::set_ammo_catalog` drops
            // any other); a round without one is refused as unknown all the same.
            match (
                ammo.muzzle_velocity_mps,
                ammo.mass_kg,
                ammo.ballistic_coefficient,
            ) {
                (Some(_), Some(mass_kg), Some(ballistic_coefficient)) => {
                    Round::Flies(
                        Card {
                            // The round's number at this launcher's barrel.
                            muzzle_velocity_mps: launcher.muzzle_velocity_of(ammo),
                            mass_kg,
                            ballistic_coefficient,
                            diameter_mm: ammo.diameter_mm,
                            penetrator: ammo.penetrator,
                            tissue_depth_m: ammo.tissue_depth_m,
                            fragmentation: ammo.fragmentation.clone(),
                            tracer: ammo.tracer.clone(),
                            penetration: penetration_of(
                                ammo.penetration_mm,
                                ammo.penetration_ref_mps,
                            ),
                        },
                        case,
                    )
                }
                _ => Round::Unknown(id.to_string()),
            }
        }
        Fires::Blank => Round::Blank(case),
        Fires::None => Round::Inert(case),
    }
}

/// The card the shot `index` of a full magazine of `launcher` flies with
/// ([`round_of_at`]): its own round at its barrel, or the round its magazine names at it.
/// `None` when that round flies nothing: a blank, an inert round, or one the host handed no
/// card of.
pub fn card_at(world: &World, launcher: &Launcher, index: u32) -> Option<Card> {
    match round_of_at(world, launcher, index) {
        Round::Own => Some(Card::of(launcher)),
        Round::Flies(card, _) => Some(card),
        Round::Blank(_) | Round::Inert(_) | Round::Unknown(_) => None,
    }
}

/// The card of the launcher's shot `index` as [`card_at`] gives it; where that round flies
/// nothing (a blank, an inert round, one without a card) the launcher's own round, as a
/// firing solution is for the launcher whatever is in its chamber.
pub(crate) fn shot_card(world: &World, launcher: &Launcher, index: u32) -> Card {
    card_at(world, launcher, index).unwrap_or_else(|| Card::of(launcher))
}

/// Why a ready launcher did not fire on a pull ([`try_fire`]): a sentence the caller answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The launcher names a round the host handed no card of: its id.
    Unknown(String),
    /// The round would leave the launcher's barrel at nothing or less: the sentence says the
    /// round, the barrel and the card's numbers.
    Speed(String),
}

/// The sentence that refuses a round that would leave a launcher's barrel at nothing or less:
/// it names the round, the launcher's barrel and the card's numbers. What a pull answers
/// ([`Refusal::Speed`]) and `query.aim` says of the same shot.
pub fn slow_round(world: &World, launcher: &Launcher, id: &str, speed: f64) -> String {
    let Some(ammo) = world.ammo(id) else {
        return format!("the round \"{id}\" would leave at {speed} m/s; it must be above 0");
    };
    let barrel = launcher.barrel_m.map_or_else(
        || "its barrel".to_owned(),
        |barrel| format!("its {barrel} m barrel (barrel_m)"),
    );
    format!(
        "the round \"{id}\" would leave {barrel} of this launcher at {speed} m/s (its card: {} \
         m/s at {} m, {} m/s per metre of barrel); it must be above 0: give the launcher a \
         longer barrel_m, or name another round",
        ammo.muzzle_velocity_mps.unwrap_or(0.0),
        ammo.reference_barrel_m.unwrap_or(0.0),
        ammo.velocity_per_barrel_m.unwrap_or(0.0),
    )
}

/// What a trigger pull on a ready launcher did ([`try_fire`]).
#[derive(Debug, PartialEq)]
pub(crate) enum Pulled {
    /// A projectile left the muzzle.
    Projectile(Box<Projectile>),
    /// A blank: the report of a shot without a projectile.
    Blank,
    /// An inert round: a dry pull that cycled it out of the chamber.
    Cycled,
}

/// A trigger pull on a ready launcher: what it did, what the magazine says of it, the round
/// it named (if any) and the case that round leaves (if any).
#[derive(Debug, PartialEq)]
pub(crate) struct PulledShot {
    pub(crate) pulled: Pulled,
    pub(crate) fired: Fired,
    /// The ammunition the launcher named for this shot; `None` when it names none.
    pub(crate) round: Option<String>,
    /// The case asset of that round, when it has one: what the ejected case is drawn with.
    pub(crate) case: Option<AmmoCase>,
}

/// The projectile of `shot` from `launcher`, flying with `card`.
pub(crate) fn launch(
    world: &World,
    launcher: &Launcher,
    shot: &Shot,
    card: &Card,
    round: Option<String>,
) -> Projectile {
    let mut rng = Rng::new(world.seed)
        .fork(LABEL_DISPERSION)
        .fork(shot.shooter.0)
        .fork(shot.number);
    // The same draw either way: aimed, the cone it is drawn in is narrower. The shares are
    // exactly 1 for a character standing still that does not aim, so its shot is the one it
    // always was (bit for bit).
    let aim_share = if shot.aiming {
        crate::AIM_DISPERSION_SHARE
    } else {
        1.0
    };
    let (dy, dp) = cone_offset(&mut rng, launcher.dispersion_mrad * shot.spread * aim_share);
    // The kick of the shots before and the sway of the sight line turn the look, in degrees;
    // both nothing, the yaw is the one it always was, bit for bit.
    let [kick_up, kick_side] = shot.kick_mrad;
    let [sway_pitch, sway_yaw] = shot.sway_mrad;
    let turn = |mrad: f64| (mrad * 1e-3).to_degrees();
    let yaw = shot.yaw_deg + dy.to_degrees() + turn(kick_side + sway_yaw);
    // The bore over the look; without a zero the pitch is the look's own bits.
    let look = if shot.elevation_deg == 0.0 {
        shot.pitch_deg
    } else {
        shot.pitch_deg + shot.elevation_deg
    };
    let pitch = look + dp.to_degrees() + turn(kick_up + sway_pitch);
    let [dx, up, dz] = aim_direction(yaw, pitch);
    let v = card.muzzle_velocity_mps;
    Projectile {
        id: shot.id,
        shooter: shot.shooter,
        position: shot.from,
        // Bit for bit the velocity it always was when nothing is inherited (a -0.0 would
        // turn into a 0.0 under an added zero).
        velocity: {
            let [hx, hy, hz] = shot.inherit;
            if hx == 0.0 && hy == 0.0 && hz == 0.0 {
                [dx * v, up * v, dz * v]
            } else {
                [dx * v + hx, up * v + hy, dz * v + hz]
            }
        },
        age_s: 0.0,
        mass_kg: card.mass_kg,
        ballistic_coefficient: card.ballistic_coefficient,
        damage_per_joule: launcher.damage_per_joule,
        max_flight_s: launcher.max_flight_s,
        diameter_mm: card.diameter_mm,
        penetrator: card.penetrator,
        tissue_depth_m: card.tissue_depth_m,
        tissue_left_m: card.tissue_depth_m,
        fragmentation: card.fragmentation.clone(),
        fragmented: false,
        turns: 0,
        round,
        muzzle: shot.from,
        tracer: card.tracer.clone(),
        penetration: card.penetration,
    }
}

/// The penetration card of two optional numbers, when both are there and above 0 (the
/// document refused anything else).
fn penetration_of(mm: Option<f64>, ref_mps: Option<f64>) -> Option<Penetration> {
    let (mm, ref_mps) = (mm?, ref_mps?);
    (mm.is_finite() && mm > 0.0 && ref_mps.is_finite() && ref_mps > 0.0)
        .then_some(Penetration { mm, ref_mps })
}

/// The running world as a shot meets it: its entities, who is a character (few, and they move
/// every tick), its ground and what a ray can meet.
pub(crate) struct Field<'a> {
    pub(crate) world: &'a World,
    pub(crate) heights: Option<&'a HeightField>,
    pub(crate) index: &'a SpatialIndex,
    /// The characters of the running world, in id order.
    pub(crate) characters: &'a [EntityId],
    /// The bodies of those characters: where each posture puts its eyes and its hit volume.
    pub(crate) bodies: &'a BTreeMap<EntityId, Body>,
    /// The vehicles with hit zones, in id order ([`crate::vehicle_damage`]): their chassis is
    /// left out of what a round meets, and it meets their zones instead.
    pub(crate) zoned: &'a [EntityId],
}

impl<'a> Field<'a> {
    /// The posture of the character `id`, the default for anything without a body.
    pub(crate) fn posture(&self, id: EntityId) -> Posture {
        self.bodies
            .get(&id)
            .map_or_else(Posture::default, |b| b.posture)
    }
}

/// Fires `launcher` of `shooter` if it is ready: what it did and what the magazine says of
/// it ([`PulledShot`]), or the id of the round it names that the host handed no card of
/// (`Err`), or `None` when it is not ready. The round is the launcher's own or one its
/// magazine names ([`round_of`]): a projectile flies, a blank is reported without one, an
/// inert round is cycled out whole. The sound of the shot is the simulation's to spread
/// ([`crate::sound`]). `shot` says
/// where it leaves (its bore), along what aim, with what spread, whether its shooter aims
/// down its sights and how far its zero raises the bore; its `number` is replaced by the
/// magazine's shot number, which numbers the dispersion's draw.
pub(crate) fn try_fire(
    field: &Field,
    shooter: &Entity,
    launcher: &Launcher,
    magazine: &mut Magazine,
    mut shot: Shot,
    overshoot_s: f64,
) -> Option<Result<PulledShot, Refusal>> {
    if !magazine.ready() {
        return None;
    }
    shot.number = magazine.shots;
    shot.shooter = shooter.id;
    let world = field.world;
    // The round the magazine names for this shot, by its count before the shot takes one.
    let index = magazine.next_round(launcher);
    let round = round_at(launcher, index).map(str::to_owned);
    // A round whose card at this barrel leaves at nothing or less flies nothing: said before
    // the magazine is touched.
    if let Some(card) = card_at(world, launcher, index)
        && !(card.muzzle_velocity_mps.is_finite() && card.muzzle_velocity_mps > 0.0)
    {
        let speed = card.muzzle_velocity_mps;
        return match round.as_deref() {
            Some(id) => Some(Err(Refusal::Speed(slow_round(world, launcher, id, speed)))),
            None => Some(Err(Refusal::Speed(format!(
                "the launcher's own round would leave at {speed} m/s; it must be above 0"
            )))),
        };
    }
    let (pulled, fired, case) = match round_of_at(world, launcher, index) {
        Round::Own => (
            Pulled::Projectile(Box::new(launch(
                world,
                launcher,
                &shot,
                &Card::of(launcher),
                None,
            ))),
            magazine.shoot(launcher, overshoot_s),
            None,
        ),
        Round::Flies(card, case) => (
            Pulled::Projectile(Box::new(launch(
                world,
                launcher,
                &shot,
                &card,
                round.clone(),
            ))),
            magazine.shoot(launcher, overshoot_s),
            case,
        ),
        Round::Blank(case) => (Pulled::Blank, magazine.shoot(launcher, overshoot_s), case),
        Round::Inert(case) => (
            Pulled::Cycled,
            magazine.cycle_out(launcher, overshoot_s),
            case,
        ),
        Round::Unknown(id) => return Some(Err(Refusal::Unknown(id))),
    };
    Some(Ok(PulledShot {
        pulled,
        fired,
        round,
        case,
    }))
}

/// How the substep of a projectile finds the characters its segment may hit.
#[derive(Clone, Copy)]
pub(crate) enum Cast<'a> {
    /// Through the cells of the tick: the characters near the segment, in id order.
    Cells(&'a CharacterCells),
    /// Every character of the running world ([`Field::characters`], its posture in
    /// [`Field::bodies`]), in id order: the reference the cells are checked against, at a
    /// cost that grows with their number.
    Walk,
}

/// The `heard` events of a shot from `point` by `shooter` in a world without `sound`
/// settings: every character but the shooter, not down, whose eyes (by its posture) are
/// within `range_m`, in id order.
pub(crate) fn heard_within(
    field: &Field,
    shooter: EntityId,
    point: [f64; 3],
    range_m: f64,
    round: Option<String>,
) -> Vec<EventKind> {
    let mut out = Vec::new();
    let world = field.world;
    for &id in field.characters {
        let Some(e) = world.entity(id) else {
            continue;
        };
        let Some(c) = e.character() else {
            continue;
        };
        if e.id == shooter || e.is_down() {
            continue;
        }
        let [_, eye_y, _] = field.posture(id).eye(e.position, e.rotation_y_deg, c);
        let [x, _, z] = e.position;
        let (dx, dy, dz) = (x - point[0], eye_y - point[1], z - point[2]);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d.is_finite() && d <= range_m {
            out.push(EventKind::Heard {
                who: Some(e.id),
                target: shooter,
                point,
                kind: None,
                level_db: None,
                arrive_tick: None,
                arrive_offset_s: None,
                distance_m: None,
                direction_deg: None,
                distance_band: None,
                miss_m: None,
                round: round.clone(),
                speed_mps: None,
                surface: None,
                sound_event: None,
            });
        }
    }
    out
}

/// The nearest hit along the segment from `from` with unit `dir` and length `len`: terrain,
/// shapes, collider boxes and character capsules, leaving out `skip` and the chassis of the
/// vehicles with hit zones ([`Field::zoned`]: a round meets their zones instead,
/// [`crate::vehicle_damage`]); with what a round needs of it ([`Strike`]: the exit of the
/// solid, the material the surface names). The characters are found through `cast`, with
/// `near` as scratch. Counts the characters whose capsule was tested in `tests`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn impact<'f, 'c>(
    field: &Field<'f>,
    cast: &Cast<'c>,
    from: [f64; 3],
    dir: [f64; 3],
    len: f64,
    skip: Option<EntityId>,
    near: &mut Vec<&'c Capsule>,
    tests: &mut u64,
) -> Option<Strike<'f>> {
    let world = field.world;
    let left_out = |id: EntityId| Some(id) == skip || field.zoned.contains(&id);
    let mut best = ray::strike_in(
        world,
        field.heights,
        Some(field.index),
        from,
        dir,
        len,
        left_out,
    );
    // The characters' capsules, in id order. The walk over every character of before, and
    // the same walk over the ones near the segment: the same test, and the same choice, so
    // the same hit. A capsule never displaces what stands at the same distance (a walk in id
    // order kept the first it met: the terrain or a shape above, then the lowest id).
    let mut test = |id: EntityId, capsule: ([f64; 3], [f64; 3], f64)| {
        if left_out(id) {
            return;
        }
        *tests = tests.saturating_add(1);
        let Some(hit) = ray::ray_capsule(from, dir, capsule.0, capsule.1, capsule.2) else {
            return;
        };
        if hit.distance_m <= len
            && best
                .as_ref()
                .is_none_or(|b| hit.distance_m < b.found.hit.distance_m)
        {
            best = Some(Strike {
                found: ray::Found {
                    hit,
                    entity: Some(id),
                },
                exit: None,
                material: None,
            });
        }
    };
    match cast {
        Cast::Cells(cells) => {
            cells.near(from, dir, len, near);
            for capsule in near.iter() {
                test(capsule.id, (capsule.a, capsule.b, capsule.radius));
            }
        }
        Cast::Walk => {
            // The characters: few, and they move every tick.
            for &id in field.characters {
                let Some(e) = world.entity(id) else {
                    continue;
                };
                let Some(c) = e.character() else {
                    continue;
                };
                test(
                    e.id,
                    field.posture(id).capsule(e.position, e.rotation_y_deg, c),
                );
            }
        }
    }
    best
}

/// Where an event a round's way caused happened, when it says: where a round went through,
/// bounced off or broke a plate.
fn point_of(kind: &EventKind) -> Option<[f64; 3]> {
    match kind {
        EventKind::Penetrate { point, .. } | EventKind::Ricochet { point, .. } => Some(*point),
        _ => None,
    }
}

/// Whether `a` lies nearer to `from` than `b` does: on a substep's way, it came first.
fn nearer(a: [f64; 3], b: [f64; 3], from: [f64; 3]) -> bool {
    let d = |p: [f64; 3]| {
        p.iter()
            .zip(from)
            .map(|(x, y)| (x - y) * (x - y))
            .sum::<f64>()
    };
    d(a) <= d(b)
}

/// Whether a projectile at `p` has left the world: below the terrain, farther outside it than
/// its size, below the fall floor without terrain, or beyond the coordinate limit.
fn gone(heights: Option<&HeightField>, p: [f64; 3]) -> bool {
    let [x, y, z] = p;
    if !p
        .iter()
        .all(|c| c.is_finite() && c.abs() <= MAX_COORDINATE_M)
    {
        return true;
    }
    match heights {
        Some(h) => {
            if let Some(g) = h.height_at(x, z) {
                return y < g - BELOW_GROUND_M;
            }
            let [x0, z0] = h.min();
            let [x1, z1] = h.max();
            let size = (x1 - x0).max(z1 - z0);
            x < x0 - size || x > x1 + size || z < z0 - size || z > z1 + size || y < FALL_FLOOR_M
        }
        None => y < FALL_FLOOR_M,
    }
}

/// One substep of flight through the air of `env` at the flight's position (with the terrain
/// height under it from `heights`): the flight model of every projectile and of
/// [`crate::aim::solve`].
pub fn substep(
    env: &Environment,
    heights: Option<&HeightField>,
    flight: Flight,
    ballistic_coefficient: f64,
) -> Flight {
    let [x, _, z] = flight.position;
    let ground = heights.and_then(|h| h.height_at(x, z));
    let air = air_at(env, ground, flight.position);
    advance(flight, ballistic_coefficient, &air)
}

/// Flies one projectile one tick (the tick `tick`, counted from 1, is the one being stepped).
/// The events of its flight, and whether it still flies: the
/// `penetrate` and `ricochet` events of the surfaces it passed, and, when its flight ended,
/// the `hit` (with the material it stopped in and how deep, when it did), maybe a `wounded`
/// (the hit started a wound's clock), maybe a `bleeding` (it opened a wound that bleeds) and
/// maybe a `down`.
/// Damage is written into `world`, what a body with hit zones lost into its `bodies` (a
/// limb's function), the clock a hit started into `pending` ([`crate::PendingDown`]) and what
/// bleeds into `bleeds` ([`crate::bleed`]); a character this flight downs loses the clock and,
/// dead at once, the bleeding it had, or keeps it down and alive in `downs`
/// ([`crate::incapacitation`]); a hit on one that is down and alive finishes it when it hurts
/// more than its block says. `bodies` are the characters' (their postures), `wear` the damage of
/// the plates that wear ([`crate::wear`]). The vehicles with hit zones are `zoned`, in id
/// order: a round meets their zones and not their chassis, and what it took off a zone goes
/// into `zones` ([`crate::vehicle_damage`]). The characters are
/// found through `cast`; the ones whose capsule the substeps
/// tested are counted in `tests`. The water areas (`waters`) say where a substep's way meets
/// a surface ([`Waters::crossing`]): a `splash` event, said before what the round met after
/// it on that substep, and not at all when the round stopped before it came that far.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fly(
    world: &mut World,
    heights: Option<&HeightField>,
    index: &SpatialIndex,
    characters: &[EntityId],
    bodies: &mut BTreeMap<EntityId, Body>,
    pending: &mut BTreeMap<EntityId, PendingDown>,
    bleeds: &mut BTreeMap<EntityId, Bleeding>,
    wear: &mut BTreeMap<EntityId, WornPlates>,
    zones: &mut impl ZoneHealth,
    zoned: &[EntityId],
    downs: &mut BTreeMap<EntityId, Downed>,
    waters: &Waters,
    cast: &Cast<'_>,
    tests: &mut u64,
    tick: u64,
    p: &mut Projectile,
) -> (Vec<EventKind>, bool) {
    let mut events = Vec::new();
    let mut near = Vec::new();
    let mut wounds = Vec::new();
    let mut zone_hits: Vec<ZoneHit> = Vec::new();
    for _ in 0..PROJECTILE_SUBSTEPS {
        let next = substep(
            &world.environment,
            heights,
            Flight {
                position: p.position,
                velocity: p.velocity,
            },
            p.ballistic_coefficient,
        );
        if !(next.position.iter().all(|c| c.is_finite())
            && next.velocity.iter().all(|c| c.is_finite()))
        {
            return (events, false);
        }
        // Where the way meets the surface of the water, if it does: said before what the
        // round met further on that substep, and not at all when it stopped before it came
        // that far.
        let splash = waters.crossing(p.position, next.position, heights);
        let before = events.len();
        let (origin, speed_mps) = (
            p.position,
            next.velocity.iter().map(|c| c * c).sum::<f64>().sqrt(),
        );
        let (round, shooter) = (p.id, p.shooter);
        // Says the splash, when the way met a surface, before the first event of this substep
        // that lies beyond where it did (a round that went on through something under water).
        let say_splash = |events: &mut Vec<EventKind>| {
            if let Some((area, point)) = splash {
                let said = events.get(before..).unwrap_or(&[]);
                let at = said
                    .iter()
                    .position(|e| point_of(e).is_some_and(|q| !nearer(point, q, origin)))
                    .unwrap_or(said.len())
                    + before;
                events.insert(
                    at,
                    EventKind::Splash {
                        projectile: Some(round),
                        who: shooter,
                        target: area,
                        point,
                        speed_mps,
                    },
                );
            }
        };
        let Some(mut struck) = penetrate::segment(
            &Field {
                world,
                heights,
                index,
                characters,
                bodies: &*bodies,
                zoned,
            },
            cast,
            p,
            next.position,
            next.velocity,
            &mut near,
            tests,
            &mut events,
            &mut wounds,
            &mut zone_hits,
            wear,
        ) else {
            // A body or a zone it went through in this substep lost what it lost all the same.
            hurt_zones(zones, p, &mut zone_hits, &mut events);
            for wound in wounds.drain(..) {
                wound_body(
                    world,
                    bodies,
                    pending,
                    bleeds,
                    downs,
                    p,
                    tick,
                    wound,
                    &mut events,
                );
            }
            // It flies on: the surface it met is said, and it goes on through the water.
            say_splash(&mut events);
            p.age_s += SUBSTEP_S;
            if p.age_s >= p.max_flight_s || gone(heights, p.position) {
                return (events, false);
            }
            continue;
        };
        // It stopped in this substep: the surface is said only when the round came to it
        // first, and then before all that happened further on.
        if splash.is_some_and(|(_, point)| nearer(point, struck.point, origin)) {
            say_splash(&mut events);
        }
        // What the bodies and the zones it went through lost comes first: it happened before
        // this hit.
        hurt_zones(zones, p, &mut zone_hits, &mut events);
        for wound in wounds.drain(..) {
            wound_body(
                world,
                bodies,
                pending,
                bleeds,
                downs,
                p,
                tick,
                wound,
                &mut events,
            );
        }
        events.push(EventKind::Hit {
            projectile: p.id,
            shooter: p.shooter,
            target: struck.target,
            point: struck.point,
            normal: struck.normal,
            speed_mps: struck.speed_mps,
            energy_j: struck.energy_j,
            material: struck.material.clone(),
            depth_m: struck.depth_m,
            zone: struck.zone.clone(),
            plate: struck.plate.clone(),
            plate_wear: struck.plate_wear,
            plate_failed: struck.plate_failed,
        });
        if let Some(wound) = struck.wound.take() {
            // A body with hit zones: what its zones took.
            wound_body(
                world,
                bodies,
                pending,
                bleeds,
                downs,
                p,
                tick,
                wound,
                &mut events,
            );
        } else if let Some(target) = struck.target
            && let Some(health) = world.entity_mut(target).and_then(Entity::health_mut)
        {
            let damage = (struck.energy_j * p.damage_per_joule - health.armor).max(0.0);
            if health.is_down() {
                // Down already: alive on its clock, a hit that hurts more than its block
                // says finishes it; dead at once, nothing.
                if let Some(kind) = incapacity::hit_downed(
                    world, downs, bleeds, pending, target, damage, p.shooter, None, tick,
                ) {
                    events.push(kind);
                }
            } else {
                if damage.is_finite() {
                    health.current = (health.current - damage).max(0.0);
                }
                if health.is_down() {
                    // Down now: a clock a wound started for it (it had zones once) is dropped,
                    // and so is what it bled, or it is down and alive with the block on.
                    incapacity::goes_down(
                        world, downs, bleeds, pending, target, p.shooter, None, tick,
                    );
                    events.push(EventKind::Down {
                        who: p.shooter,
                        target,
                        zone: None,
                        delayed: false,
                        cause: None,
                    });
                }
            }
        }
        return (events, false);
    }
    (events, true)
}

/// What the zones of vehicles a round went through in a substep lost
/// ([`crate::vehicle_damage`]): the health off each, and a `vehicle_disabled` event for a zone
/// that reached no health, after the `vehicle_hit` that said the round went in.
fn hurt_zones(
    zones: &mut impl ZoneHealth,
    p: &Projectile,
    zone_hits: &mut Vec<ZoneHit>,
    events: &mut Vec<EventKind>,
) {
    for hit in zone_hits.drain(..) {
        if let Some((before, after)) = zones.hurt_zone(hit.vehicle, hit.zone, hit.damage)
            && before > 0.0
            && after <= 0.0
        {
            events.push(EventKind::VehicleDisabled {
                who: p.shooter,
                target: hit.vehicle,
                zone: hit.name,
            });
        }
    }
}

/// Writes what a round cost a character with hit zones (`wound`, from [`crate::zones`]), in
/// the tick `tick`: its
/// health loses the energy each zone took times `damage_per_joule` and its share, less its
/// `armor` (once); a zone whose rule it reached downs it whatever its health; a limb loses
/// function, and a limb whose bone the round broke loses all of it at once, whereupon a broken
/// leg puts the body prone ([`crate::stance::Posture::dropped`]). A character that is down
/// already loses no health, but its limbs and posture follow the round all the same. Going
/// down here drops the clock and the bleeding a character had. One that stays up takes the
/// wounds of the round that bleed ([`bleed_wounds`], a `bleeding` event each), and keeps the
/// earliest of the clock its hit started and the one it had (a `wounded` event for this hit,
/// naming when it will go down). The `down` event says the zone.
#[allow(clippy::too_many_arguments)]
fn wound_body(
    world: &mut World,
    bodies: &mut BTreeMap<EntityId, Body>,
    pending: &mut BTreeMap<EntityId, PendingDown>,
    bleeds: &mut BTreeMap<EntityId, Bleeding>,
    downs: &mut BTreeMap<EntityId, Downed>,
    p: &Projectile,
    tick: u64,
    wound: Wound,
    events: &mut Vec<EventKind>,
) {
    let target = wound.target;
    if let Some(body) = bodies.get_mut(&target) {
        for limb in gamecraft_world::Limb::ALL {
            let i = limb.index();
            if wound.broken.get(i).copied().unwrap_or(false) {
                // The bone: all the function the limb had left, at once.
                body.limbs.fracture(limb);
            } else if let Some(lost) = wound.lost.get(i).copied()
                && lost > 0.0
            {
                body.limbs.wound(limb, lost);
            }
        }
        // A broken leg carries no weight: from this tick on the body is on the ground.
        if body.limbs.rise_ceiling().is_some() {
            body.posture = body.posture.dropped();
        }
    }
    let Some(health) = world.entity_mut(target).and_then(Entity::health_mut) else {
        return;
    };
    let damage = (wound.damage * p.damage_per_joule - health.armor).max(0.0);
    if health.is_down() {
        // Down already: alive on its clock, a hit that hurts more than its block says
        // finishes it; dead at once, nothing.
        if let Some(kind) = incapacity::hit_downed(
            world,
            downs,
            bleeds,
            pending,
            target,
            damage,
            p.shooter,
            wound.zone.clone(),
            tick,
        ) {
            events.push(kind);
        }
        return;
    }
    if damage.is_finite() {
        health.current = (health.current - damage).max(0.0);
    }
    if wound.down.is_some() && !health.is_down() {
        // The zone's rule: down at once, whatever is left.
        health.current = 0.0;
    }
    if health.is_down() {
        // Down: alive on its clock with the block on (its bleeding is kept), else as before:
        // its clock and its bleeding go.
        let zone = wound.down.clone().or_else(|| wound.zone.clone());
        incapacity::goes_down(
            world,
            downs,
            bleeds,
            pending,
            target,
            p.shooter,
            zone.clone(),
            tick,
        );
        events.push(EventKind::Down {
            who: p.shooter,
            target,
            // The zone whose rule downed it, else the last one the round was in.
            zone,
            delayed: false,
            cause: None,
        });
        return;
    }
    // The wounds that bleed: their rates add to what the character loses, and the tick the
    // loss downs it stands with the clocks. A hit that opens none makes no record (a world
    // where nobody bleeds hashes as it did).
    if !wound.bleeds.is_empty() {
        let bleeding = bleeds.entry(target).or_insert_with(|| Bleeding::of(health));
        bleed_wounds(bleeding, pending, p, tick, target, &wound.bleeds, events);
    }
    // The clock the hit started, if any: the earliest of the character's clocks stands.
    let Some(clock) = wound.clock else {
        return;
    };
    let Some(started) = PendingDown::started(p.shooter, &clock, tick) else {
        return;
    };
    let kept = match pending.get(&target) {
        Some(earlier) if earlier.at_tick <= started.at_tick => earlier.clone(),
        _ => {
            pending.insert(target, started.clone());
            started
        }
    };
    events.push(EventKind::Wounded {
        who: p.shooter,
        target,
        zone: clock.zone,
        down_at_tick: kept.at_tick,
    });
}

/// Opens the wounds that bleed on a character that stays up, on its record ([`crate::bleed`],
/// made by the caller from the character's `health`): each adds its zone's rate to the
/// character's (`wounds`: a zone and its rate in microlitres per minute, one per zone the
/// round opened a wound in), and says so with a `bleeding` event. The tick the loss will down
/// the character is computed where the rate changes; it goes into the pending slot with the
/// cause `bleed`, where the earliest clock of the character stands: a slot that already
/// counts this character's bleeding is replaced (it only comes earlier), a zone's clock stays
/// while it is the earlier. The event names the tick the character will go down, whatever
/// clock it is. A wound in a zone that has a tourniquet on it opens nothing and gives no
/// event: the tourniquet sits above it ([`crate::treat`]).
fn bleed_wounds(
    bleeding: &mut Bleeding,
    pending: &mut BTreeMap<EntityId, PendingDown>,
    p: &Projectile,
    tick: u64,
    target: EntityId,
    wounds: &[(String, u64)],
    events: &mut Vec<EventKind>,
) {
    for (zone, rate_ul_per_min) in wounds {
        if !bleeding.wound(zone, *rate_ul_per_min, p.shooter, tick) {
            continue;
        }
        let top = bleeding.top();
        let started = PendingDown {
            at_tick: bleeding.down_tick(),
            zone: top.map_or_else(String::new, |z| z.name.clone()),
            shooter: top.and_then(|z| z.shooter).unwrap_or(p.shooter),
            cause: Cause::Bleed,
        };
        let kept = match pending.get(&target) {
            Some(earlier) if earlier.cause == Cause::Bleed => {
                pending.insert(target, started.clone());
                started
            }
            Some(earlier) if earlier.at_tick <= started.at_tick => earlier.clone(),
            _ => {
                pending.insert(target, started.clone());
                started
            }
        };
        events.push(EventKind::Bleeding {
            who: p.shooter,
            target,
            zone: zone.clone(),
            ml_per_min: *rate_ul_per_min as f64 / 1000.0,
            down_at_tick: kept.at_tick,
        });
    }
}
