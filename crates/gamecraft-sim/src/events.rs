//! Scenario events: characters entering and leaving zones, interacting with interactables,
//! a character held back on its way over the navigation mesh, a team or a behaviour on its
//! own coming into contact and losing it ([`crate::teams`]) and a member saying what it sees
//! ([`crate::reports`]),
//! simulated time reaching a `time` trigger's `at_s`, timers running down to zero, a
//! character starting a vault, a treatment started, done or dropped ([`crate::treat`]), and
//! the events the projectiles' flight produces (`hit`, `down`, `heard`, `penetrate`,
//! `ricochet`, `fragment`, `spall`, `fracture`, `wounded`, `bleeding`, `plate_failed`,
//! `splash` and `spent`; the
//! combat module writes those), and a plant cut, its trunk come to rest and an entity broken
//! ([`crate::felling`], [`crate::breaking`]; the simulation and the two commands raise those).
//! Pure
//! functions of the world after a tick, so every platform detects the same events in the
//! same order. What the detection needs of the world ([`Watch`]) is gathered when the
//! world is taken over, never per tick.

use std::collections::BTreeSet;

use gamecraft_math::{Portable, deg_to_rad, yaw_forward};
use gamecraft_world::{Entity, EntityId, Limb, ScriptWhen, When, World, ZoneShape};
use serde::Serialize;

use crate::ballistics::Medium;
use crate::burst::{Hurt, SetOffBy};
use crate::drag::ReleaseReason;
use crate::incapacity::DeathCause;
use crate::sound::{DistanceBand, SoundKind};
use crate::treat::{DropReason, InterruptReason, TreatKind};
use crate::{ClipEnd, Posture, VaultKind};

/// Writes the id of an event's cause: `null` for [`EntityId::NOBODY`], which no entity is.
fn or_null<S: serde::Serializer>(id: &EntityId, to: S) -> Result<S::Ok, S::Error> {
    id.somebody().serialize(to)
}

/// Cosine of the widest angle, 45 degrees, between a character's facing and the direction to
/// something it interacts with.
const FACING_COS: f64 = core::f64::consts::FRAC_1_SQRT_2;

/// Below this horizontal distance, metres, a target counts as faced whatever the facing.
const MIN_FACING_DISTANCE_M: f64 = 1e-9;

/// Serialization: a flag is written only when it is true.
fn is_false(value: &bool) -> bool {
    !*value
}

/// Serialization: a flag that is on by default is written only when it is off.
fn is_true(value: &bool) -> bool {
    *value
}

/// Serialization: a count is written only when there is one.
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Why a character went down otherwise than by a hit itself ([`EventKind::Down`]): that it
/// bled out ([`crate::bleed`]) or that it ran out of breath under water ([`crate::dive`]).
/// The clock of a zone (`down_after_s`) is said by `delayed` alone, as it was before there
/// was a cause; `Clock` is what a wound's countdown counts ([`crate::PendingDown`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The clock of a zone the hit started ([`crate::PendingDown`]); never written in a `down`.
    Clock,
    /// The character bled out: it lost `bleed_down_share` of its blood.
    Bleed,
    /// The character ran out of breath under water until its health was used up
    /// (`docs/design/water.md`, *Diving and breath*); the character is its own `who`.
    Drowning,
    /// The blood came back to a limb of the character that was long without it, when a
    /// tourniquet was taken off, and used up its health
    /// (`docs/design/ballistics.md`, *Reperfusion*); the character is its own `who`.
    Reperfusion,
}

/// Why a contact was reported again ([`crate::reports`], *Reported again*): what changed of
/// it since the team's last report. A first sighting says nothing of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Again {
    /// An enemy the team reported stands `report_moved_m` or farther from where it was
    /// reported last: the report says where it is now.
    Moved,
    /// A member sees a number of enemies that differs from the `count` it said last (the
    /// team's last report, for a member that said nothing yet): the report says how many it
    /// sees now, about the nearest of them.
    Count,
    /// An enemy the team reported went down: the report says where it lies. Nothing more is
    /// said of that enemy.
    Down,
}

/// Where an item is in a container: the container, the slot by its name and the item's index
/// in it (what `inventory.move` answers as `to`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ItemPlace {
    /// The container.
    pub container: EntityId,
    /// The slot's name.
    pub slot: String,
    /// The item's index in the slot.
    pub index: usize,
}

/// What happened during a tick.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EventKind {
    /// The character `who` came inside the zone of entity `zone`.
    Enter {
        /// The character.
        who: EntityId,
        /// The entity with the `zone` component.
        zone: EntityId,
    },
    /// The character `who` is no longer inside the zone of entity `zone`.
    Leave {
        /// The character.
        who: EntityId,
        /// The entity with the `zone` component.
        zone: EntityId,
    },
    /// The character `who` interacted with entity `target`.
    Interact {
        /// The character.
        who: EntityId,
        /// The entity with the `interactable` component.
        target: EntityId,
    },
    /// The door `target` finished opening: its panel stands open. `who` is the character
    /// whose `interact` or `door.open` set it swinging, when a character did
    /// (`crate::doors`).
    DoorOpened {
        /// The character, `None` when a command without a `who` opened it.
        who: Option<EntityId>,
        /// The entity with the `door` component.
        target: EntityId,
    },
    /// The door `target` finished closing.
    DoorClosed {
        /// The character, `None` when a command without a `who` closed it.
        who: Option<EntityId>,
        /// The entity with the `door` component.
        target: EntityId,
    },
    /// Somebody tried the locked door `target` without its key, by `interact`, by a
    /// behaviour at it or by `door.open`: it did not move. `who` is `None` when no character
    /// tried (a `door.open` by the game master without a `who`, which is refused with an
    /// error and raises no event) and `Some` for the character that did.
    DoorLockedRefused {
        /// The character that tried, when one did.
        who: Option<EntityId>,
        /// The entity with the `door` component.
        target: EntityId,
    },
    /// The locked door `target` was unlocked with its key by the character `who`, who opens
    /// it: a behaviour at the door, an `interact` or a `door.open` with `who` by a character
    /// that holds the key (`crate::doors`). The door is unlocked from then on.
    DoorUnlocked {
        /// The character that unlocked it.
        who: Option<EntityId>,
        /// The entity with the `door` component.
        target: EntityId,
    },
    /// Simulated time reached `at_s`, the moment of an enabled `time` trigger.
    Time {
        /// Seconds since the start.
        at_s: f64,
    },
    /// The timer `timer` (its id) ran down to zero ([`crate::Sim::start_timer`]).
    Timer {
        /// The timer's id.
        timer: String,
    },
    /// The clip `clip` the character `who` played with `anim.play` came to its end, was
    /// stopped, or made way for another clip ([`crate::clips`]).
    ClipEnded {
        /// The character (`$who`).
        who: EntityId,
        /// The clip, by the name it was played by.
        clip: String,
        /// Why it ended.
        reason: ClipEnd,
    },
    /// A projectile hit something: a character, a shape or (`target` null) the terrain.
    Hit {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The entity hit (`$target`); `None` for the terrain.
        target: Option<EntityId>,
        /// The attachment of the entity whose collider was hit, by its path (its socket
        /// names, from the entity's model down: `["rail_top", "top"]`); left out when the
        /// hit was not on an attachment's collider.
        #[serde(skip_serializing_if = "Option::is_none")]
        attachment: Option<Vec<String>>,
        /// Where, world metres.
        point: [f64; 3],
        /// The surface's outward normal there.
        normal: [f64; 3],
        /// The projectile's speed at the hit, metres per second.
        speed_mps: f64,
        /// Its kinetic energy at the hit, joules.
        energy_j: f64,
        /// The material the surface is made of, as it names it; left out when it names none.
        #[serde(skip_serializing_if = "Option::is_none")]
        material: Option<String>,
        /// How far the round went into the material before it stopped, metres; left out when
        /// the surface has no far side (the ground) or the round was not one that goes through
        /// materials.
        #[serde(skip_serializing_if = "Option::is_none")]
        depth_m: Option<f64>,
        /// The zone of a character's body it hit, as the body names it (`head`); left out when
        /// the target is not a character with hit zones (`crate::zones`).
        #[serde(skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// The plate it stopped in, by the material it is made of (`sheet_steel`); left out
        /// when no plate was met. What such a hit costs the body is a stated share of its
        /// damage ([`crate::zones::BLUNT_SHARE`]).
        #[serde(skip_serializing_if = "Option::is_none")]
        plate: Option<String>,
        /// How worn that plate is after this hit, 0 to 1 (the greatest share of its thickness
        /// lost anywhere on it, [`crate::wear`]); left out when no plate that wears was met.
        #[serde(skip_serializing_if = "Option::is_none")]
        plate_wear: Option<f64>,
        /// Whether that plate failed by this hit or an earlier one and protects no more; left
        /// out when no plate that wears was met.
        #[serde(skip_serializing_if = "Option::is_none")]
        plate_failed: Option<bool>,
        /// The medium the round was flying through where it hit: `water` under the surface of
        /// a water area (`docs/design/ballistics.md`, *In water*); left out in the air, so
        /// every hit that is not under water is the JSON it was.
        #[serde(skip_serializing_if = "Option::is_none")]
        medium: Option<Medium>,
        /// The ammunition of the round that hit, by its id in the catalog, while its launcher
        /// named any; left out otherwise.
        #[serde(skip_serializing_if = "Option::is_none")]
        round: Option<String>,
        /// The number of the burst that threw it, when what hit is a fragment
        /// ([`crate::burst`]); left out for a round.
        #[serde(skip_serializing_if = "Option::is_none")]
        burst: Option<u64>,
        /// Whether the round bursts here: its `burst` event follows. Left out when not.
        #[serde(skip_serializing_if = "is_false")]
        bursts: bool,
    },
    /// A collider of the rigid body `source`, whose `body` asks for events, began touching
    /// `target`, a body, a solid or (`None`) the terrain, in this tick: where they meet most,
    /// how far they overlap and the impulse of the contact. A `hit` like a projectile's,
    /// without a projectile: told apart by `impulse_ns`. Raised once a tick and a pair, on
    /// the tick the contact begins, and only when the impulse is at least what the body asks
    /// for ([`gamecraft_world::Body::events_above_impulse_ns`]): a body resting on the
    /// ground is silent. The capsules of characters are silent.
    #[serde(rename = "hit")]
    BodyHit {
        /// The body whose component asks for events.
        who: EntityId,
        /// What it began to touch (`$target`): a body, a solid, or the terrain (`null`).
        target: Option<EntityId>,
        /// Where they meet most, world metres.
        point: [f64; 3],
        /// The direction the body is pushed there, in the world: away from the target.
        normal: [f64; 3],
        /// How far the two overlap, metres.
        depth_m: f64,
        /// The normal impulse the solver applied between the two in that step, newton-seconds.
        impulse_ns: f64,
    },
    /// A plate of `target` that wears took the last of the energy its material lets it
    /// absorb (`fails_after_j`, [`crate::wear`]): the hit that made it so is the `hit` of the
    /// same round, or its `penetrate` when the round went on through the plate. From now on
    /// the round, and any later one, meets the zone under the plate as if it were not there
    /// (or the plate behind it). `who` fired the round; `plate` is the material, `zone` the
    /// zone it covers, `absorbed_j` all the plate took in its life and `fails_after_j` what
    /// its material named. A game master puts a fresh one in its place with `plate.replace`.
    PlateFailed {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The character whose plate failed (`$target`).
        target: EntityId,
        /// The zone of its body the plate covers.
        zone: String,
        /// The plate, by the material it is made of.
        plate: String,
        /// The energy the plate absorbed in all, joules, this hit's included.
        absorbed_j: f64,
        /// What its material said it could take before it failed, joules.
        fails_after_j: f64,
    },
    /// A projectile went through a solid layer and flies on: `who` fired it, `target` is the
    /// entity whose shape or collider it went through. Through a character's body it is one
    /// event per zone it passed (`zone`, no material: a body is not a material) and one for a
    /// plate it went through (`zone` under it, `material`).
    Penetrate {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The entity it went through (`$target`).
        target: EntityId,
        /// Where it went in, world metres.
        point: [f64; 3],
        /// Where it came out, world metres.
        exit: [f64; 3],
        /// The surface's outward normal at the entry.
        normal: [f64; 3],
        /// The material it went through, as the surface names it; left out for a zone of a
        /// character's body.
        #[serde(skip_serializing_if = "Option::is_none")]
        material: Option<String>,
        /// The zone of a character's body it went through (`arm_left`), or that a plate it went
        /// through covers; left out for everything else.
        #[serde(skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// The length of its path through the layer, metres.
        thickness_m: f64,
        /// Its speed and energy going in, metres per second and joules.
        entry_speed_mps: f64,
        entry_energy_j: f64,
        /// Its speed and energy coming out (before any later layer), metres per second and
        /// joules.
        speed_mps: f64,
        energy_j: f64,
    },
    /// A round broke up in the body of `target` at `point`, in `zone` (`crate::zones`): its
    /// base became `fragments` fragments, each along its own way through the zones in
    /// `zones[i]` (in order, the zone of the break first), and the point went on with the rest
    /// of its energy. `who` fired it. It went `entry_speed_mps` fast at the body and
    /// `speed_mps` when it broke. What the zones took of a fragment and `exit_j[i]` add up
    /// to the energy it started with.
    Fragment {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The character whose body it broke up in (`$target`).
        target: EntityId,
        /// Where it broke, world metres.
        point: [f64; 3],
        /// The zone of the body it broke in.
        zone: String,
        /// How many fragments its base became.
        fragments: u32,
        /// Its speed at the entry into the body, metres per second: what the chance of the
        /// break was drawn for.
        entry_speed_mps: f64,
        /// Its speed when it broke, metres per second.
        speed_mps: f64,
        /// For each fragment, the zones of the body it went through, in order.
        zones: Vec<Vec<String>>,
        /// For each fragment, in the order of `zones`: the energy, joules, it still had where
        /// its way ended outside a zone of the body (out of the body's capsule, where no zone
        /// lay further along its way, or at the bound of zones a fragment may meet), so not
        /// left in the body. 0 for a fragment whose depth ran out in a zone.
        exit_j: Vec<f64>,
    },
    /// A plate of `target` threw fragments off its back face into the body behind it
    /// (`crate::zones`; `docs/design/ballistics.md`, *Spall*, 2026-12-09): the round stopped in
    /// the plate (`stopped`) or went through it, and the plate's material says it spalls. `who`
    /// fired the round; `zone` is the zone the plate covers and `plate` the material it is
    /// made of; `point` is on the back of the plate where the round's way meets it, world
    /// metres. `fragments` is how many were thrown, `mass_kg` the mass of one and `speed_mps`
    /// its speed: `energy_j` the energy each left with (never more in all than the round left
    /// in the plate). `zones[i]` are the zones of the body fragment `i` went through, in order,
    /// and `exit_j[i]` the energy it still had where its way ended outside a zone, as on a
    /// `fragment` event. It comes before the `hit` of a round the plate stopped, after the
    /// `penetrate` of one it let through. A trigger waits for it with `{"event": "spall",
    /// "who"?, "target"?}`.
    Spall {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The character whose plate spalled (`$target`).
        target: EntityId,
        /// Where the round's way meets the back of the plate, world metres.
        point: [f64; 3],
        /// The zone of the body the plate covers.
        zone: String,
        /// The plate, by the material it is made of.
        plate: String,
        /// The round stopped in the plate; false: it went through.
        stopped: bool,
        /// How many fragments the plate threw.
        fragments: u32,
        /// The mass of one fragment, kilograms.
        mass_kg: f64,
        /// Its speed where it left the plate, metres per second.
        speed_mps: f64,
        /// The energy one fragment left with, joules.
        energy_j: f64,
        /// For each fragment, the zones of the body it went through, in order.
        zones: Vec<Vec<String>>,
        /// For each fragment, in the order of `zones`: the energy, joules, it still had where
        /// its way ended outside a zone of the body, so not left in one.
        exit_j: Vec<f64>,
    },
    /// A projectile bounced off a surface it met at a grazing angle and flies on: `who` fired
    /// it, `target` is the entity it bounced off (`None` for the ground), or the water area
    /// whose surface it skipped off (`docs/design/ballistics.md`, *In water*).
    Ricochet {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The entity it bounced off (`$target`); `None` for the terrain.
        target: Option<EntityId>,
        /// Where it met the surface, world metres.
        point: [f64; 3],
        /// The surface's outward normal there.
        normal: [f64; 3],
        /// The material the surface is made of, as it names it; left out for the surface of
        /// a water area, which is made of no material of the table.
        #[serde(skip_serializing_if = "Option::is_none")]
        material: Option<String>,
        /// Its speed and energy coming in, metres per second and joules.
        entry_speed_mps: f64,
        entry_energy_j: f64,
        /// Its speed and energy after the bounce, metres per second and joules.
        speed_mps: f64,
        energy_j: f64,
        /// The way it flies on after the bounce, a unit vector (turned by its scatter): the
        /// sparks of the bounce spray along it.
        direction: [f64; 3],
    },
    /// Something met the surface of a water area going down: a projectile on its way (it
    /// flies on through the water unchanged) or a character landing in it, at more than
    /// [`crate::water::SPLASH_MIN_MPS`] downwards. `who` is the shooter of the round or the
    /// character that landed, `target` the entity with the `water` component, `point` where it
    /// met the surface and `speed_mps` how fast it was going down there. `projectile` is the
    /// round's number, `None` for a landing. In a world with `sound` settings the splash is a
    /// sound too ([`crate::sound`]), and the event itself is an effect the engine raises
    /// (`docs/design/effects.md`), not simulation state.
    Splash {
        /// The projectile that met it; `None` for a character landing.
        projectile: Option<u64>,
        /// The shooter of the round, or the character that landed (`$who`).
        #[serde(serialize_with = "or_null")]
        who: EntityId,
        /// The entity with the `water` component (`$target`).
        target: EntityId,
        /// Where it met the surface, world metres (on the surface).
        point: [f64; 3],
        /// How fast it was going down there, metres per second.
        speed_mps: f64,
    },
    /// A round in water slowed below [`crate::ballistics::WATER_SPENT_MPS`] and was spent:
    /// its flight ended there, without a hit (`docs/design/ballistics.md`, *In water*). `who`
    /// fired it, `target` is the water area it lies under, `point` where it ended (world
    /// metres, under the surface) and `speed_mps` how fast it still went. Said after the
    /// `splash` of the same round. No trigger waits for it.
    Spent {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The entity with the `water` component it was spent under (`$target`).
        target: EntityId,
        /// Where its flight ended, world metres.
        point: [f64; 3],
        /// How fast it still went there, metres per second.
        speed_mps: f64,
        /// The medium it was spent in: `water` (a round is spent in water only).
        medium: Medium,
    },
    /// A hit used up the health of `target`, or downed it by the rule of the zone it hit
    /// (`down_above_j`), or by the clock a wound started in a zone with `down_after_s`
    /// ([`EventKind::Wounded`]), the character bled out ([`EventKind::Bleeding`]), it ran
    /// out of breath under water until its health was used up ([`crate::dive`]) or the blood
    /// coming back to a limb used up its health ([`crate::ischaemia`]); `who` fired the round
    /// that caused it, or is the character itself for a drowning or a reperfusion.
    Down {
        /// The shooter (`$who`).
        #[serde(serialize_with = "or_null")]
        who: EntityId,
        /// The entity that went down (`$target`).
        target: EntityId,
        /// The zone of its body the hit that downed it was in (`head`); left out when it has
        /// no hit zones. For a character that bled out, the zone of its body that bled most.
        #[serde(skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// True when a wound's clock ran out: the hit that started it came
        /// `down_after_s` seconds earlier, and until this tick the character fought on. True
        /// too when the character bled out or drowned. Left out when the hit itself downed
        /// it.
        #[serde(skip_serializing_if = "is_false")]
        delayed: bool,
        /// `bleed` when the character bled out, `drowning` when it ran out of breath under
        /// water and `reperfusion` when the blood coming back to a limb used up its health;
        /// left out for every other down, so their JSON is as it was.
        #[serde(skip_serializing_if = "Option::is_none")]
        cause: Option<Cause>,
    },
    /// A hit started the clock of a zone with `down_after_s`: `target` goes down when the
    /// simulation reaches `down_at_tick`, unless it goes down earlier. `who` fired the round,
    /// `zone` is the zone of this hit. The earliest clock of a character wins, so `down_at_tick`
    /// is when it will go down, also when an earlier hit started a longer one. Until then it
    /// fights on as the wound left it.
    Wounded {
        /// The shooter (`$who`).
        #[serde(serialize_with = "or_null")]
        who: EntityId,
        /// The character that will go down (`$target`).
        target: EntityId,
        /// The zone of its body the hit started the clock in (`thorax`).
        zone: String,
        /// The tick the character goes down in.
        down_at_tick: u64,
    },
    /// A hit opened a bleeding wound in `zone` of `target`'s body ([`crate::bleed`]): the
    /// wound bleeds at `ml_per_min`, the rates of the character's wounds add up, and the
    /// character goes down when the simulation reaches `down_at_tick`, unless it goes down
    /// earlier. `who` fired the round. The earliest of a character's clocks wins, a zone's
    /// `down_after_s` or its bleeding, so `down_at_tick` is when it will go down, whatever
    /// started it. One per wound the hit opened; a hit that downs the character itself opens
    /// none. How much it has lost is in `sim.state` while it bleeds.
    Bleeding {
        /// The shooter (`$who`).
        #[serde(serialize_with = "or_null")]
        who: EntityId,
        /// The character that bleeds (`$target`).
        target: EntityId,
        /// The zone of its body the wound is in (`leg_right`).
        zone: String,
        /// How fast this wound bleeds, millilitres per minute: the zone's `bleed_ml_per_min`.
        ml_per_min: f64,
        /// The tick the character goes down in, the earliest of its clocks.
        down_at_tick: u64,
    },
    /// The character `who` started to apply a treatment of `kind` to the zone `zone` of
    /// `target`'s body ([`crate::treat`]): it is done at the start of tick `done_at_tick`,
    /// with a `treated` event, unless it is dropped or interrupted before that
    /// ([`EventKind::TreatmentDropped`], [`EventKind::TreatmentInterrupted`]). The zone
    /// keeps bleeding meanwhile (a heal restores from the next tick on). One application per
    /// character at a time: a new `treat` of the same character replaces it. `remove` says a
    /// tourniquet is being taken off, not put on.
    Treating {
        /// The character that applies it (`$who`): the target itself for self-aid.
        who: EntityId,
        /// The character treated (`$target`).
        target: EntityId,
        /// The zone of its body (`leg_right`); empty for a heal.
        zone: String,
        /// What is applied (`tourniquet`, `dressing`, `splint`, `heal`).
        kind: TreatKind,
        /// The tick the application is done at the start of.
        done_at_tick: u64,
        /// A tourniquet is being taken off.
        #[serde(skip_serializing_if = "is_false")]
        remove: bool,
    },
    /// The treatment `who` was applying to `zone` of `target` is done ([`crate::treat`]): a
    /// tourniquet is on, from this tick no blood leaves that zone, and a later wound there
    /// opens no bleeding wound; taken off (`remove`), its wounds bleed again, less what a
    /// dressing stops; a dressing stops its share of the zone's bleeding; a splint raised the
    /// limb; a heal restored what it could. The blood already lost stays lost. `down_at_tick`
    /// is the tick the character will still go down at, the earliest of its clocks (a zone's
    /// or its remaining bleeding); `None` when nothing will down it later any more. A
    /// trigger waits for it with `{"event": "treated", "who"?, "target"?}`.
    Treated {
        /// The character that applied it (`$who`).
        who: EntityId,
        /// The character treated (`$target`).
        target: EntityId,
        /// The zone of its body; empty for a heal.
        zone: String,
        /// What was applied.
        kind: TreatKind,
        /// The tick the character will go down in, while a clock of a wound or its remaining
        /// bleeding counts to one; `None` otherwise.
        down_at_tick: Option<u64>,
        /// A tourniquet was taken off.
        #[serde(skip_serializing_if = "is_false")]
        remove: bool,
    },
    /// The treatment `who` was applying to `zone` of `target` was dropped, and nothing was
    /// applied ([`crate::treat`]): the treater or the target went down (`down`), one of them
    /// left the running world (`removed`), or the treater started another treatment
    /// (`replaced`).
    TreatmentDropped {
        /// The character that was applying it (`$who`).
        who: EntityId,
        /// The character that was being treated (`$target`).
        target: EntityId,
        /// The zone of its body; empty for a heal.
        zone: String,
        /// What was being applied.
        kind: TreatKind,
        /// A tourniquet was being taken off.
        #[serde(skip_serializing_if = "is_false")]
        remove: bool,
        /// Why it was dropped.
        reason: DropReason,
    },
    /// The treatment `who` was applying to `zone` of `target` was interrupted before it was
    /// done, and nothing was applied ([`crate::treat`] docs): the treater moved (`moved`),
    /// fired (`fired`), was hit or hurt by a fall (`hit`), or the treated character got out
    /// of its reach (`reach`). The progress is lost. A trigger waits for it with
    /// `{"event": "treatment_interrupted", "who"?, "target"?}`.
    TreatmentInterrupted {
        /// The character that was applying it (`$who`).
        who: EntityId,
        /// The character that was being treated (`$target`).
        target: EntityId,
        /// The zone of its body; empty for a heal.
        zone: String,
        /// What was being applied.
        kind: TreatKind,
        /// A tourniquet was being taken off.
        #[serde(skip_serializing_if = "is_false")]
        remove: bool,
        /// Why it was interrupted.
        reason: InterruptReason,
    },
    /// The character `who` landed after a fall that cost it `damage` health
    /// ([`crate::falls`]). A landing nobody feels gives no event. The event is about `who`
    /// alone: it has no `target`.
    Fall {
        /// The character that landed (`$who`).
        who: EntityId,
        /// What the landing is by, metres per second downwards: its vertical speed when its
        /// feet reached the ground, or the bed under shallow water; the speed it entered the
        /// water with when it lands in water deep enough to swim in.
        speed_mps: f64,
        /// The health the landing took.
        damage: f64,
    },
    /// The character `who` heard a sound of `target`: a shot of the shooter, or (in a world
    /// with `sound` settings) a step of the character that made it, the impact of the
    /// shooter's projectile, the crack of a round passing or its flyby, a splash, a signal or
    /// a voice ([`crate::sound`]). In a world without settings the event is given
    /// out with the shot, as it always was; in a world with them it is given out when the
    /// sound reaches the ear, and says when it arrived, from how far and from where. `who` is
    /// absent for the host's ear, a listener without a body ([`crate::Sim::listen`]): its
    /// events fire no trigger.
    Heard {
        /// The character that heard it (`$who`); for a step, the character that stepped.
        /// `None` for the host's ear, which is nobody's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityId>,
        /// The shooter (`$target`); for a step, the character that stepped; for a splash of a
        /// landing, the character that landed; for a signal, the thing that sounded; for a
        /// voice, the character that spoke. [`EntityId::NOBODY`] (written `null`) for a sound a
        /// command started at a point.
        #[serde(serialize_with = "or_null")]
        target: EntityId,
        /// Where the sound started: the muzzle, the step, the impact, the surface of the water
        /// a splash met; for a crack, the point of the round's path its shock wave came from.
        /// World metres.
        point: [f64; 3],
        /// What reached the ear (`shot` without settings; with them `blast`, `crack`,
        /// `footstep`, `impact`, `splash`, `signal`, `voice`, `echo`). Absent in a world without `sound` settings, where only a shot
        /// is heard, within the launcher's `sound_range_m`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<SoundKind>,
        /// The level at the listener's ear, decibels. Absent as `kind` is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level_db: Option<f64>,
        /// The tick the sound reached the ear ([`crate::sound::Arrival`]): that of the event.
        /// Absent as `kind` is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arrive_tick: Option<u64>,
        /// How many seconds into `arrive_tick` the sound reached the ear, 0 to a tick: the
        /// end of the tick when it is a whole tick.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arrive_offset_s: Option<f64>,
        /// How far the ear is from where the sound started (for a crack, from its point).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        distance_m: Option<f64>,
        /// Where the sound is from the ear: degrees counter-clockwise from north (0 faces -Z,
        /// 90 east), as a character's `rotation_y_deg`; absent at the point itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction_deg: Option<f64>,
        /// How far a blast had to come, as a band (`near`, `middle`, `far`): a blast only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        distance_band: Option<DistanceBand>,
        /// How far the round passed from the ear at its closest, metres: a crack only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        miss_m: Option<f64>,
        /// The ammunition the shot named (`$target`'s launcher), while it names any: a shot
        /// or a blast only (`design/ballistics.md`, *The round in the shot*).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        round: Option<String>,
        /// How fast the round went where it passed, metres per second: a flyby only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed_mps: Option<f64>,
        /// The material of the surface under the foot or of the water area a splash met, as
        /// the surface names it: a footstep and a splash only, while it names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<String>,
        /// The pack's sound event a command named for the sound (`sound.emit {event}`), as a
        /// launcher's `sound_event` names its shot's: what the window plays where the sound and
        /// its echoes are heard. A `signal`, a `voice` and an `echo` only, while one was named.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound_event: Option<String>,
    },
    /// The character `who` started a vault over or onto the solid `target`: the entity the
    /// obstacle it found is on. The move ends when the character lands.
    Vault {
        /// The character (`$who`).
        who: EntityId,
        /// The obstacle (`$target`).
        target: EntityId,
        /// Over it, or onto it.
        kind: VaultKind,
        /// How far the obstacle's top is above the feet where the move started, metres.
        height_m: f64,
    },
    /// The character `who`, walking (the navigation mesh, straight, or as the input of a
    /// player or an agent says), is held back by something the mesh does not know
    /// (`crate::held_back`): it made less than a quarter of the progress it set out to make
    /// for the seconds of its rule (its behaviour's `held` block, else the engine's).
    /// `target` is what holds it when the collision or the avoidance named it (a character, a
    /// solid, a body), `None` when nothing did; `at` is where it stood. Raised once per hold.
    #[serde(rename = "nav.held")]
    NavHeld {
        /// The character (`$who`).
        who: EntityId,
        /// What holds it (`$target`), when it is known.
        target: Option<EntityId>,
        /// Where it stood, world metres.
        at: [f64; 3],
    },
    /// A team, or a behaviour on its own, first knows an enemy ([`crate::teams`], *Contact
    /// as an event*; `docs/design/ai.md`, *Teams*): a member reacts to an enemy, or knows
    /// one well enough to react to it, seen or told. Said once per contact: the next `contact`
    /// comes after a `contact_lost`. `team` is the entity with the `team` component, left
    /// out for a behaviour in no team; `entity` (`$who`) is the member that first knew the
    /// enemy, the one that sees it where one does (equals: the lower id); `enemy` (`$target`)
    /// the enemy it reacts to, else the one it knows best; `position` where it last knew the
    /// enemy (its chest), world metres. A trigger waits for it with `{"event": "contact",
    /// "who"?, "target"?}`.
    Contact {
        /// The team, for a member of one; `None` for a behaviour on its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<EntityId>,
        /// The member that first knew the enemy (`$who`).
        entity: EntityId,
        /// The enemy (`$target`).
        enemy: EntityId,
        /// Where it last knew the enemy, world metres.
        position: [f64; 3],
    },
    /// Nobody of a team, or a behaviour on its own, knows any enemy any more, and none did
    /// for [`crate::teams::CONTACT_LOST_S`]: the contact that [`EventKind::Contact`] said is
    /// over. Said once, after the last `contact`: a contact that returns before the time is
    /// up says nothing. `entity` (`$who`) is the member that knew an enemy last, `enemy`
    /// (`$target`) the enemy, `position` where it last knew it. A trigger waits for it with
    /// `{"event": "contact_lost", "who"?, "target"?}`.
    ContactLost {
        /// The team, for a member of one; `None` for a behaviour on its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<EntityId>,
        /// The member that knew an enemy last (`$who`).
        entity: EntityId,
        /// The enemy it knew (`$target`).
        enemy: EntityId,
        /// Where it last knew the enemy, world metres.
        position: [f64; 3],
    },
    /// A member of a team, or a behaviour on its own, says what it sees ([`crate::reports`],
    /// `docs/design/ai.md`, *Teams*, *Reporting what was seen*): the tick it first sees, by
    /// its own eyes, an enemy it has noticed that nobody of its team reported in this
    /// contact. Said once per enemy per contact: the others it is the first to tell of in
    /// the same tick are this report's too. `team` is the entity with the `team` component,
    /// left out for a behaviour in no team; `entity` (`$who`) the member that reports;
    /// `enemy` (`$target`) the nearest of the enemies it is the first to tell of (the lowest
    /// id on a tie); `position` where it sees that enemy (its chest), world metres; `count`
    /// how many enemies it sees now; `bearing_deg` and `distance_m` from the reporter to that
    /// enemy: a compass bearing, clockwise from north (0 north, 90 east), and the horizontal
    /// distance; `place` the smallest named `zone` entity that holds the point, `None` in the
    /// open; `again` says why it was said again (`moved`, `count` or `down`), and is left
    /// out of a first sighting. Everything of it is what the simulation already knew, so it
    /// is in no hash. A trigger waits for it with `{"event": "report", "who"?, "target"?}`;
    /// the session adds the words, by key (`docs/design/locale.md`).
    Report {
        /// The team, for a member of one; `None` for a behaviour on its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<EntityId>,
        /// The member that reports (`$who`).
        entity: EntityId,
        /// The enemy it reports (`$target`).
        enemy: EntityId,
        /// Where it sees the enemy (its chest), world metres.
        position: [f64; 3],
        /// How many enemies it sees now.
        count: u32,
        /// From the reporter to the enemy: a compass bearing, clockwise from north, degrees.
        bearing_deg: f64,
        /// From the reporter to the enemy, horizontally, metres.
        distance_m: f64,
        /// The smallest named `zone` entity that holds the enemy's place; `None` in the open.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<EntityId>,
        /// Why a contact was reported **again** ([`crate::reports`], 2026-12-11): the enemy
        /// moved, the count of enemies seen changed, or it went down. `None` for the first
        /// sighting of an enemy in a contact, and then left out, so that JSON is as it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        again: Option<Again>,
    },
    /// The character `who` took the rigid body `target` in its hands
    /// (`crate::throw` docs): by a press of `interact` or by `body.pick_up`. The body meets
    /// nothing until it leaves them.
    PickedUp {
        /// The character (`$who`).
        who: EntityId,
        /// The body (`$target`).
        target: EntityId,
    },
    /// The body `target` left the hands of the character `who` without a throw: put down by
    /// a press of `interact` or `body.put_down`, or let go because the character went down,
    /// took a seat, swam, or the body was changed by a command.
    PutDown {
        /// The character (`$who`).
        who: EntityId,
        /// The body (`$target`).
        target: EntityId,
    },
    /// The character `who` threw the rigid body `target` along its look (`crate::throw`
    /// docs): the primary action let go, or `body.throw`. It left at `speed_mps`, the
    /// thrower's own motion included.
    Thrown {
        /// The character (`$who`).
        who: EntityId,
        /// The body (`$target`).
        target: EntityId,
        /// How fast it left the hands, metres per second.
        speed_mps: f64,
    },
    /// The character `who` took hold of the character `target`, which is down, to drag it
    /// (`crate::drag` docs): by a press of `grab` or by `body.take`. A body taken out of a
    /// seat left it first, said by its own `exited`.
    BodyTaken {
        /// The character (`$who`).
        who: EntityId,
        /// The body (`$target`).
        target: EntityId,
    },
    /// The character `who` let go of the character `target` it dragged (`crate::drag` docs):
    /// by a press of `grab` or `body.release`, or because the hold could not go on.
    BodyReleased {
        /// The character (`$who`).
        who: EntityId,
        /// The body (`$target`).
        target: EntityId,
        /// Why it ended.
        reason: ReleaseReason,
    },
    /// A projectile broke the bone of `target`'s `limb` in the zone `zone` of its body, where
    /// it met the bone (`point`): the limb's function is gone at once, and a broken leg puts
    /// the character on the ground ([`crate::zones`]). Listed before the round's final `hit`,
    /// with the other events of the body. A body without hit zones has no bones.
    Fracture {
        /// The character whose bone broke (`$target`).
        target: EntityId,
        /// The limb, as its zone names it (`leg_right`).
        limb: Limb,
        /// The zone of its body whose bone broke.
        zone: String,
        /// Where the round met the bone, world metres.
        point: [f64; 3],
    },
    /// The limb `limb` of the character `target` is lost for good: it had been
    /// `without_blood_s` seconds without blood under a tourniquet on the zone `zone` of its
    /// body, as long as that zone's `ischaemia.lost_after_s` says ([`crate::ischaemia`]). From
    /// this tick the limb works at 0, whatever is done to it; a lost leg puts the character
    /// on the ground. Said once per limb.
    LimbLost {
        /// The character (`$target`).
        target: EntityId,
        /// The limb, as its zone names it (`leg_right`).
        limb: Limb,
        /// The zone of its body the tourniquet that starved it is on.
        zone: String,
        /// How long it had been without blood, added up over the tourniquets on it.
        without_blood_s: f64,
    },
    /// A tourniquet was taken off the `limb` of the character `target`, off the zone `zone`,
    /// after the limb had been `without_blood_s` without blood since the blood last came
    /// back to it, and the blood coming back took `damage` of the target's health, in health
    /// points, at once ([`crate::ischaemia`], *Reperfusion*): the `reperfusion` block of the
    /// zone says what a release takes. `who` took the tourniquet off (the character itself
    /// for self-aid). Said only when it took something: a `down` event follows in the same
    /// tick where that used up the character's health, or a `died` where it finished one
    /// that was down and alive.
    Reperfused {
        /// The character that took the tourniquet off (`$who`).
        who: EntityId,
        /// The character whose limb it is (`$target`).
        target: EntityId,
        /// The limb, as its zone names it (`leg_right`).
        limb: Limb,
        /// The zone of its body the tourniquet that came off was on.
        zone: String,
        /// How long the limb had been without blood, since the blood last came back to it.
        without_blood_s: f64,
        /// What the release took off the target's health: what the zone's block makes of
        /// that time, whatever health there was.
        damage: f64,
    },
    /// The action `name` a pack declares turned on or off for the character `who`
    /// ([`crate::actions`]): `on` says which, `value` is what it is on with (1 for a button,
    /// a held axis's value, a relative axis's change) or what it last was when it went off.
    /// One per action that turned, in name order within a character.
    Action {
        /// The character (`$who`).
        who: EntityId,
        /// The action, as the pack declares it (`radio_talk`).
        name: String,
        /// On, or off.
        on: bool,
        /// Its value.
        value: f64,
    },
    /// The character `who` switched the `light` of `target` (itself, or the item it carries
    /// the light on) on or off with the `flashlight` action.
    Lamp {
        /// The character (`$who`).
        who: EntityId,
        /// The entity that carries the light (`$target`).
        target: EntityId,
        /// On, or off.
        on: bool,
    },
    /// The character `who` put the weapon of the slot `from` away and started drawing the
    /// one of the slot `to`, both by name (`weapons` docs): the tick the `weapon` input was
    /// taken, the first of the switch. The event is about `who` alone.
    Weapon {
        /// The character (`$who`).
        who: EntityId,
        /// The slot put away, by name (`rifle`).
        from: String,
        /// The slot drawn, by name (`pistol`).
        to: String,
    },
    /// The weapon of a character's weapon slot `to_slot` is in its hands: a switch by
    /// `weapon_slot`, `weapon_switch` or `weapon_previous` ended (`crate::kit`). The slots are
    /// named as the container names them.
    WeaponSwitched {
        /// The character (`$who`).
        who: EntityId,
        /// The slot that was held, `null` for empty hands.
        from_slot: Option<String>,
        /// The slot now held.
        to_slot: String,
        /// The weapon item in it.
        item: EntityId,
    },
    /// The character `who` put the magazine `magazine` into the well of `weapon`, from the
    /// slot `from`: a reload ended.
    Reloaded {
        /// The character (`$who`).
        who: EntityId,
        /// The weapon item.
        weapon: EntityId,
        /// The magazine item now in its well.
        magazine: EntityId,
        /// Where the magazine came from.
        from: Source,
    },
    /// The last round of `weapon`, held by `who`, was fired: the magazine and the chamber are
    /// empty.
    Emptied {
        /// The character (`$who`).
        who: EntityId,
        /// The weapon item.
        weapon: EntityId,
    },
    /// The character `who` moved `item` into a slot (`docs/design/inventory.md`): it landed.
    ItemMoved {
        /// The character (`$who`).
        who: EntityId,
        /// The item that moved: a new entity when a stack was split (`$target`).
        item: EntityId,
        /// Where it was, when it was in a slot.
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<ItemPlace>,
        /// Where it is now.
        to: ItemPlace,
    },
    /// The character `who` picked `item` up from the ground into a slot.
    ItemPicked {
        /// The character (`$who`).
        who: EntityId,
        /// The item (`$target`).
        item: EntityId,
        /// Where it is now.
        to: ItemPlace,
    },
    /// The character `who` let `item` go above the ground at `position` (where it was aimed
    /// to come down, world metres): it left its hand at `from` with `velocity`, world metres
    /// per second, and falls as a rigid body from there (`docs/design/inventory.md`, *A
    /// dropped item falls*).
    ItemDropped {
        /// The character (`$who`).
        who: EntityId,
        /// The item (`$target`).
        item: EntityId,
        /// Where it was aimed to come down on the ground, world metres.
        position: [f64; 3],
        /// Where it left the hand: the item's position then, world metres.
        from: [f64; 3],
        /// How it left the hand, world metres per second: the character's own motion included.
        velocity: [f64; 3],
    },
    /// The character `who` threw `item` out of its hand at `speed_mps`: it left at `from`
    /// with `velocity`, world metres per second, the character's own motion included
    /// (`inventory.throw`).
    ItemThrown {
        /// The character (`$who`).
        who: EntityId,
        /// The item (`$target`).
        item: EntityId,
        /// Where it left the hand: the item's position then, world metres.
        from: [f64; 3],
        /// How it left the hand, world metres per second.
        velocity: [f64; 3],
        /// How fast that is, metres per second.
        speed_mps: f64,
    },
    /// The item `item` a character `who` let go of came to rest at `position` (the item's
    /// position, world metres), having gone at its fastest `speed_mps` on the way down: an
    /// item lying in the world again. `who` is absent when that character is gone.
    ItemLanded {
        /// The character that let go of it (`$who`); absent when it is gone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityId>,
        /// The item (`$target`).
        item: EntityId,
        /// Where it lies, world metres.
        position: [f64; 3],
        /// How fast it went at its fastest while it moved, metres per second.
        speed_mps: f64,
    },
    /// A transfer the character `who` had under way did not land: `item` stays where it was.
    InventoryFailed {
        /// The character (`$who`).
        who: EntityId,
        /// The item (`$target`).
        item: EntityId,
        /// The reason, as the refusals name it (`out_of_reach`, `full_count`, ...).
        reason: String,
        /// The refusal as a sentence.
        message: String,
    },
    /// The worker `who` began the work of the task on the entity `target`, of the kind
    /// `kind` (`crate::tasks`): it stands within its reach and faces it.
    TaskStarted {
        /// The character that works.
        who: EntityId,
        /// The entity carrying the `task` component.
        target: EntityId,
        /// The kind of the task, as its component names it.
        kind: String,
    },
    /// The worker `who` finished one work of the task on the entity `target`, of the kind
    /// `kind` (`crate::tasks`). What that work does is the pack's: a trigger or a script
    /// that runs on this event.
    TaskDone {
        /// The character that worked.
        who: EntityId,
        /// The entity carrying the `task` component.
        target: EntityId,
        /// The kind of the task, as its component names it.
        kind: String,
    },
    /// A character that was down and alive died ([`crate::incapacitation`]): the clock of its
    /// `incapacitation` ran out (`cause: clock`), or a hit on it while down hurt more than its
    /// `die_above_damage` (`cause: damage`). `who` fired the round that finished it, or the
    /// one that downed it (the character itself for a fall), `target` the character that died,
    /// `zone` the zone of the hit that downed it (as its `down` said), left out when it had
    /// none. A trigger waits for it with `{"event": "died", "who"?, "target"?}`.
    Died {
        /// Who caused it (`$who`).
        #[serde(serialize_with = "or_null")]
        who: EntityId,
        /// The character that died (`$target`).
        target: EntityId,
        /// The zone of the body the hit that downed it was in; left out when it had none.
        #[serde(skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        /// What killed it.
        cause: DeathCause,
    },
    /// A character that was down and alive was brought back by a `revive` treatment
    /// ([`crate::incapacitation`]): from this tick it is up, with `health` (a share of its
    /// `max`), and takes input again. `who` is the character that revived it, `target` the
    /// character that is up again. It comes after the `treated` of the revive. A trigger
    /// waits for it with `{"event": "revived", "who"?, "target"?}`.
    Revived {
        /// The character that revived it (`$who`).
        who: EntityId,
        /// The character that is up again (`$target`).
        target: EntityId,
        /// The health it came back with.
        health: f64,
    },
    /// The character `who` went under the surface of the water area `target`: its eye is
    /// below the surface (`docs/design/water.md`, *Diving and breath*), and from this tick it
    /// spends its breath, whether it dived or waded into it (a character on its feet, with
    /// the `swim` block or without since 2026-12-09). Said once a going under, the tick the
    /// eye went under; the `surfaced` of the
    /// same water says when it is over. A trigger waits for it with `{"event": "dived",
    /// "who"?, "target"?}`.
    Dived {
        /// The character (`$who`).
        who: EntityId,
        /// The entity with the `water` component (`$target`).
        target: EntityId,
    },
    /// The character `who` came out of the water area `target`: its eye was under its surface
    /// and no longer is (it rose, walked ashore from under, stood up, or the water went), and
    /// from this tick its breath comes back (`docs/design/water.md`, *Diving and breath*).
    /// Said once a going under, the tick the eye came out. A trigger waits for it with
    /// `{"event": "surfaced",
    /// "who"?, "target"?}`.
    Surfaced {
        /// The character (`$who`).
        who: EntityId,
        /// The entity with the `water` component it was under (`$target`).
        target: EntityId,
    },
    /// The body of `who`, that went down and fell, lies still ([`crate::collapse`],
    /// `docs/design/death.md`): said once for a fall, in the tick it came to rest.
    CameToRest {
        /// The character (`$who`).
        who: EntityId,
        /// Where it lies: on the ground under its sole, world metres.
        position: [f64; 3],
    },
    /// The character `who` took the seat `seat` (its id) of the vehicle `target`
    /// ([`crate::seats`]): by `vehicle.enter`, or by a press of `interact` beside it. A
    /// trigger waits for it with `{"event": "entered", "who"?, "target"?}`.
    Entered {
        /// The character (`$who`).
        who: EntityId,
        /// The vehicle (`$target`).
        target: EntityId,
        /// The seat's id.
        seat: String,
    },
    /// The character `who` left the seat `seat` of the vehicle `target` and stands at `at`:
    /// by `vehicle.exit`, or by a press of `interact` while seated. A trigger waits for it
    /// with `{"event": "exited", "who"?, "target"?}`.
    Exited {
        /// The character (`$who`).
        who: EntityId,
        /// The vehicle (`$target`).
        target: EntityId,
        /// The seat's id.
        seat: String,
        /// Where it stands now, world metres.
        at: [f64; 3],
    },
    /// The round `projectile` of the launcher of `shooter` met the zone `zone` of the vehicle
    /// `target` ([`crate::vehicle_damage`]): at `point`, on the surface whose outward normal
    /// is `normal`, with `speed_mps` and `energy_j` going in. It went through the zone's
    /// armour (`penetrated`, with `outcome: through`) and took `damage` off the zone's health,
    /// or it did not: `ricochet` (it bounced off, and flies on) or `stopped` (its flight ended
    /// there). A trigger waits for it with `{"event": "vehicle_hit", "who"?, "target"?}`.
    VehicleHit {
        /// The projectile's number.
        projectile: u64,
        /// The entity whose launcher fired it (`$who`).
        #[serde(serialize_with = "or_null")]
        shooter: EntityId,
        /// The vehicle (`$target`).
        target: EntityId,
        /// The zone, by its name.
        zone: String,
        /// Where, world metres.
        point: [f64; 3],
        /// The surface's outward normal there.
        normal: [f64; 3],
        /// The round's speed going in, metres per second.
        speed_mps: f64,
        /// Its energy going in, joules.
        energy_j: f64,
        /// Whether it went through the zone's armour.
        penetrated: bool,
        /// The health it took off the zone (0 when it did not go through).
        damage: f64,
        /// What it did there.
        outcome: VehicleOutcome,
    },
    /// The zone `zone` of the vehicle `target` reached no health ([`crate::vehicle_damage`]):
    /// from now a wheel's tyre is flat, an engine gives no torque or a tank leaks, until
    /// `vehicle.repair` mends it. `who` is the shooter whose round did it. It comes after that
    /// round's `vehicle_hit`. A trigger waits for it with `{"event": "vehicle_disabled",
    /// "who"?, "target"?}`.
    VehicleDisabled {
        /// The shooter whose round disabled it (`$who`).
        #[serde(serialize_with = "or_null")]
        who: EntityId,
        /// The vehicle (`$target`).
        target: EntityId,
        /// The zone, by its name.
        zone: String,
    },
    /// The tyre of the zone `zone` of the vehicle `target`, the one of the wheel `wheel`, ran
    /// out of air ([`crate::vehicle_damage`], *Partial damage*): from this tick it is flat as
    /// a zone at no health is, until `vehicle.repair` inflates it. Said once, on the tick the
    /// last of its air went: not again while it stays flat, and again after a repair and a
    /// new puncture, or when a set gives it air it loses again. A tyre that starts a run with
    /// no air (a kept world) is not said: it ran out in another run, and one that went flat
    /// because its zone has no health is said by [`EventKind::VehicleDisabled`], with the air
    /// it keeps. Nobody does it: there is no `who`, as the round that opened the tyre may have
    /// landed long before, or in a run that was kept. A trigger waits for it with
    /// `{"event": "vehicle_tyre_flat", "target"?}`.
    VehicleTyreFlat {
        /// The vehicle (`$target`).
        target: EntityId,
        /// The zone, by its name.
        zone: String,
        /// The wheel whose tyre it is, by its place in the vehicle's wheels.
        wheel: usize,
    },
    /// The plant `target` was cut ([`crate::felling`]): its shape is a stump, and the trunk
    /// the felling made (`trunk`, a new entity with a body) falls from the next tick, towards
    /// `direction_deg`. Said once, on the tick of the cut: the tick of the `plant.fell` that
    /// cut it, or of the round that used up its health, after that round's `hit`; never for a
    /// tree a document brings felled (`sim.start` of a saved world). `who` cut it when a
    /// character did: the `who` of the `plant.fell`, or the shooter of the round; `None` for
    /// the game master's command without one, or when a change brought the plant to no
    /// health. A trigger waits for it with `{"event": "plant_felled", "who"?, "target"?}`.
    PlantFelled {
        /// The plant (`$target`): a stump from now on.
        target: EntityId,
        /// The trunk the felling made, which falls and lies where it fell.
        trunk: EntityId,
        /// The way it falls, degrees as an entity's yaw: 0 towards -z, 90 towards -x.
        direction_deg: f64,
        /// Who cut it (`$who`); absent when nobody did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityId>,
    },
    /// The trunk `trunk` of the felled plant `target` came to rest ([`crate::felling`], *It
    /// lies still*): the physics puts it to sleep, and from this tick it lies where it fell
    /// until something moves it. Said once, the tick after its release on which it first
    /// sleeps; not for a trunk that is gone before, and never for one a document brings lying
    /// (`sim.start` of a saved world), as `item_landed` is not said for an item that lies. It
    /// is the moment a machine may take the trunk up; the fall itself is `plant_felled`'s.
    /// Nobody does it: there is no `who`. A trigger waits for it with `{"event":
    /// "trunk_landed", "target"?}`.
    TrunkLanded {
        /// The plant (`$target`), a stump.
        target: EntityId,
        /// The trunk that lies still.
        trunk: EntityId,
    },
    /// Something went off at `point` ([`crate::burst`], `docs/design/burst.md`): once, in the
    /// tick it did. Who its pressure downed gets a `down` after it; its fragments fly from the
    /// next tick and hit with `hit` events that name `burst`. A trigger waits for it with
    /// `{"event": "burst", "who"?, "item"?, "target"?}`.
    Burst {
        /// Its number, counted from 1.
        burst: u64,
        /// What set it off.
        by: SetOffBy,
        /// Whose doing it is (`$who`): who let the item go, the shooter, the one the command
        /// names; `None` for nobody's, and for one who is gone.
        who: Option<EntityId>,
        /// Where, world metres.
        point: [f64; 3],
        /// The item whose fuze ran out; it is gone from the world.
        #[serde(skip_serializing_if = "Option::is_none")]
        item: Option<EntityId>,
        /// The name that item had.
        #[serde(skip_serializing_if = "Option::is_none")]
        item_name: Option<String>,
        /// The prefab it was made of.
        #[serde(skip_serializing_if = "Option::is_none")]
        item_prefab: Option<String>,
        /// The projectile that struck.
        #[serde(skip_serializing_if = "Option::is_none")]
        projectile: Option<u64>,
        /// The ammunition whose burst it is.
        #[serde(skip_serializing_if = "Option::is_none")]
        round: Option<String>,
        /// What the round struck or the command named (`$target`).
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<EntityId>,
        /// The surface it went off on, by its material; `body` for a character.
        #[serde(skip_serializing_if = "Option::is_none")]
        surface: Option<String>,
        /// How many fragments it threw.
        fragments: u32,
        /// How many it did not throw, for there is a cap on what flies
        /// ([`crate::burst::MAX_LIVE_FRAGMENTS`]); left out for none.
        #[serde(skip_serializing_if = "is_zero")]
        fragments_dropped: u32,
        /// The effect preset raised there.
        #[serde(skip_serializing_if = "Option::is_none")]
        effect: Option<String>,
        /// The level of its sound at 1 m, decibels; left out when it is silent.
        #[serde(skip_serializing_if = "Option::is_none")]
        level_db: Option<f64>,
        /// The pack's sound event.
        #[serde(skip_serializing_if = "Option::is_none")]
        sound_event: Option<String>,
        /// Whether the characters with a `behaviour` hear it; left out when they do.
        #[serde(skip_serializing_if = "is_true")]
        ai_hears: bool,
        /// What its pressure did, in id order: every body in its reach and its sight.
        hurt: Vec<Hurt>,
    },
    /// The entity `target` broke ([`crate::breaking`]): it is gone from the world, and
    /// `pieces` cubes with a body stand in its place, named `<name> piece N`. Said once, on
    /// the tick of the breaking: the tick of the `entity.break` that broke it, or of the round
    /// that used up its health, after that round's `hit`; never for what a document brings
    /// broken. `who` broke it when a character did: the `who` of the `entity.break`, or the
    /// shooter of the round; `None` for the game master's command without one, or when a
    /// change brought the entity to no health. The entity being gone, a trigger's `target`
    /// matches its id or the name the event keeps. A trigger waits for it with `{"event":
    /// "entity_broken", "who"?, "target"?}`.
    EntityBroken {
        /// What broke (`$target`); it is gone from the world.
        target: EntityId,
        /// Its name, kept for the pieces': what a trigger's `target` by name matches.
        name: String,
        /// How many pieces it broke into: the `count` of its `breakable`.
        pieces: usize,
        /// Who broke it (`$who`); absent when nobody did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<EntityId>,
    },
    /// The rigid body of `target`, a loose thing, a vehicle, a trunk or a piece, passed the
    /// floor of the world ([`crate::FALL_FLOOR_M`], or a bound under a terrain that lies
    /// lower still): there is no ground under it, so it stopped there, was taken out of the
    /// physics and lies at rest, where it stays until a command moves it (`entity.set` of its
    /// place, `body.teleport`). Said once, in the tick it stopped. Not for a character: one
    /// that falls without ground lands on that floor as on any other, and its landing is a
    /// `fall` event if it hurts. Nobody acts in it, so there is no `who`. A trigger waits for
    /// it with `{"event": "came_to_floor", "target"?}`.
    CameToFloor {
        /// What stopped there (`$target`).
        target: EntityId,
        /// Where it stopped: the entity's place, its middle, world metres (its underside on
        /// the floor).
        position: [f64; 3],
    },
    /// Something entered the running world: `target` was placed by a command of the game
    /// master, a trigger or a script (`entity.add`, `prefab.spawn`, `inventory.spawn`; the
    /// engine raises it, [`crate::Sim::raise`]). Once for a prefab instance, about its root,
    /// with the `children` that stand directly below it; never for what the world holds when
    /// the simulation starts. The event's tick is the one the thing was placed at; it is handed
    /// out with the events of the next tick, from the queue that a copy of the simulation
    /// keeps. A trigger waits for it with `{"event": "spawned", "tag"?, "prefab"?, "who"?}`.
    Spawned {
        /// What was placed (`$target`): an entity, or the root of a prefab instance.
        target: EntityId,
        /// The prefab it is an instance of; absent for a plain entity.
        #[serde(skip_serializing_if = "Option::is_none")]
        prefab: Option<String>,
        /// The entities directly below the root of the instance, in the prefab's order;
        /// absent without any.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        children: Vec<EntityId>,
        /// The character it was placed for (`$who`), as the command named it; absent for the
        /// game master.
        #[serde(skip_serializing_if = "Option::is_none")]
        who: Option<EntityId>,
        /// How many rules in a row led to it: 0 (and absent) for a command from outside, one
        /// more than the rule that placed it otherwise. What answers it runs that deep, so a
        /// rule that places things whenever things are placed ends at the depth every chain of
        /// rules ends at.
        #[serde(skip_serializing_if = "is_outermost")]
        depth: usize,
    },
}

// serde hands a field to `skip_serializing_if` by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_outermost(depth: &usize) -> bool {
    *depth == 0
}

/// What a round did at the armour of a zone of a vehicle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VehicleOutcome {
    /// It bounced off the surface and flies on.
    Ricochet,
    /// It stopped at the armour: its flight ended there.
    Stops,
    /// It went through.
    Through,
}

/// A slot of a container, as an event names where an item came from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Source {
    /// The container entity.
    pub container: EntityId,
    /// The slot, by name.
    pub slot: String,
}

/// An event and the tick it happened in.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    /// The tick (1 for the first step).
    pub tick: u64,
    /// What happened.
    #[serde(flatten)]
    pub kind: EventKind,
}

impl EventKind {
    /// The event's name, as a trigger's `when.event` names it.
    pub fn name(&self) -> &'static str {
        match self {
            EventKind::Enter { .. } => "enter",
            EventKind::Leave { .. } => "leave",
            EventKind::Interact { .. } => "interact",
            EventKind::DoorOpened { .. } => "door_opened",
            EventKind::DoorClosed { .. } => "door_closed",
            EventKind::DoorLockedRefused { .. } => "door_locked_refused",
            EventKind::DoorUnlocked { .. } => "door_unlocked",
            EventKind::TaskStarted { .. } => "task_started",
            EventKind::TaskDone { .. } => "task_done",
            EventKind::Time { .. } => "time",
            EventKind::Timer { .. } => "timer",
            EventKind::ClipEnded { .. } => "clip_ended",
            EventKind::Hit { .. } => "hit",
            EventKind::BodyHit { .. } => "hit",
            EventKind::Down { .. } => "down",
            EventKind::Wounded { .. } => "wounded",
            EventKind::Bleeding { .. } => "bleeding",
            EventKind::Treating { .. } => "treating",
            EventKind::Treated { .. } => "treated",
            EventKind::TreatmentDropped { .. } => "treatment_dropped",
            EventKind::TreatmentInterrupted { .. } => "treatment_interrupted",
            EventKind::Fall { .. } => "fall",
            EventKind::Heard { .. } => "heard",
            EventKind::Penetrate { .. } => "penetrate",
            EventKind::PlateFailed { .. } => "plate_failed",
            EventKind::Ricochet { .. } => "ricochet",
            EventKind::Splash { .. } => "splash",
            EventKind::Spent { .. } => "spent",
            EventKind::Fragment { .. } => "fragment",
            EventKind::Spall { .. } => "spall",
            EventKind::Vault { .. } => "vault",
            EventKind::PickedUp { .. } => "picked_up",
            EventKind::PutDown { .. } => "put_down",
            EventKind::Thrown { .. } => "thrown",
            EventKind::BodyTaken { .. } => "body_taken",
            EventKind::BodyReleased { .. } => "body_released",
            EventKind::Fracture { .. } => "fracture",
            EventKind::LimbLost { .. } => "limb_lost",
            EventKind::Reperfused { .. } => "reperfused",
            EventKind::Action { .. } => "action",
            EventKind::Lamp { .. } => "lamp",
            EventKind::Weapon { .. } => "weapon",
            EventKind::WeaponSwitched { .. } => "weapon_switched",
            EventKind::Reloaded { .. } => "reloaded",
            EventKind::Emptied { .. } => "emptied",
            EventKind::ItemMoved { .. } => "item_moved",
            EventKind::ItemPicked { .. } => "item_picked",
            EventKind::ItemDropped { .. } => "item_dropped",
            EventKind::ItemThrown { .. } => "item_thrown",
            EventKind::ItemLanded { .. } => "item_landed",
            EventKind::InventoryFailed { .. } => "inventory_failed",
            EventKind::Died { .. } => "died",
            EventKind::Revived { .. } => "revived",
            EventKind::Dived { .. } => "dived",
            EventKind::Surfaced { .. } => "surfaced",
            EventKind::CameToRest { .. } => "came_to_rest",
            EventKind::Entered { .. } => "entered",
            EventKind::Exited { .. } => "exited",
            EventKind::NavHeld { .. } => "nav.held",
            EventKind::Contact { .. } => "contact",
            EventKind::ContactLost { .. } => "contact_lost",
            EventKind::Report { .. } => "report",
            EventKind::VehicleHit { .. } => "vehicle_hit",
            EventKind::VehicleDisabled { .. } => "vehicle_disabled",
            EventKind::VehicleTyreFlat { .. } => "vehicle_tyre_flat",
            EventKind::PlantFelled { .. } => "plant_felled",
            EventKind::TrunkLanded { .. } => "trunk_landed",
            EventKind::EntityBroken { .. } => "entity_broken",
            EventKind::Burst { .. } => "burst",
            EventKind::CameToFloor { .. } => "came_to_floor",
            EventKind::Spawned { .. } => "spawned",
        }
    }

    /// The entity that caused the event (`$who`), `None` for time and timer events and for
    /// what nobody caused ([`EntityId::NOBODY`]).
    pub fn who(&self) -> Option<EntityId> {
        self.cause().and_then(EntityId::somebody)
    }

    fn cause(&self) -> Option<EntityId> {
        match self {
            EventKind::Enter { who, .. }
            | EventKind::Leave { who, .. }
            | EventKind::Interact { who, .. }
            | EventKind::Down { who, .. }
            | EventKind::Wounded { who, .. }
            | EventKind::Bleeding { who, .. }
            | EventKind::Treating { who, .. }
            | EventKind::Treated { who, .. }
            | EventKind::TreatmentDropped { who, .. }
            | EventKind::TreatmentInterrupted { who, .. }
            | EventKind::Fall { who, .. }
            | EventKind::Vault { who, .. }
            | EventKind::PickedUp { who, .. }
            | EventKind::PutDown { who, .. }
            | EventKind::Thrown { who, .. }
            | EventKind::BodyTaken { who, .. }
            | EventKind::BodyReleased { who, .. }
            | EventKind::Action { who, .. }
            | EventKind::Lamp { who, .. }
            | EventKind::WeaponSwitched { who, .. }
            | EventKind::Reloaded { who, .. }
            | EventKind::Emptied { who, .. }
            | EventKind::Weapon { who, .. }
            | EventKind::ItemMoved { who, .. }
            | EventKind::ItemPicked { who, .. }
            | EventKind::ItemDropped { who, .. }
            | EventKind::ItemThrown { who, .. }
            | EventKind::InventoryFailed { who, .. }
            | EventKind::Died { who, .. }
            | EventKind::Revived { who, .. }
            | EventKind::Reperfused { who, .. }
            | EventKind::Dived { who, .. }
            | EventKind::Surfaced { who, .. }
            | EventKind::CameToRest { who, .. }
            | EventKind::Entered { who, .. }
            | EventKind::Exited { who, .. }
            | EventKind::ClipEnded { who, .. }
            | EventKind::NavHeld { who, .. }
            | EventKind::Contact { entity: who, .. }
            | EventKind::ContactLost { entity: who, .. }
            | EventKind::Report { entity: who, .. }
            | EventKind::VehicleDisabled { who, .. } => Some(*who),
            EventKind::BodyHit { who, .. } => Some(*who),
            EventKind::Heard { who, .. }
            | EventKind::DoorOpened { who, .. }
            | EventKind::DoorClosed { who, .. }
            | EventKind::DoorLockedRefused { who, .. }
            | EventKind::ItemLanded { who, .. } => *who,
            EventKind::DoorUnlocked { who, .. } => *who,
            EventKind::TaskStarted { who, .. } | EventKind::TaskDone { who, .. } => Some(*who),
            EventKind::Hit { shooter, .. }
            | EventKind::Penetrate { shooter, .. }
            | EventKind::Ricochet { shooter, .. }
            | EventKind::Fragment { shooter, .. }
            | EventKind::Spall { shooter, .. }
            | EventKind::PlateFailed { shooter, .. }
            | EventKind::VehicleHit { shooter, .. }
            | EventKind::Spent { shooter, .. } => Some(*shooter),
            // A splash: the shooter of the round, or the character that landed.
            EventKind::Splash { who, .. } => Some(*who),
            EventKind::Time { .. } | EventKind::Timer { .. } => None,
            EventKind::Fracture { .. } | EventKind::LimbLost { .. } => None,
            // A tyre that ran out of air: nobody's doing.
            EventKind::VehicleTyreFlat { .. } => None,
            // A trunk that came to rest: nobody's doing.
            EventKind::TrunkLanded { .. } => None,
            // A plant cut or an entity broken: the character that did, when one did.
            EventKind::PlantFelled { who, .. }
            | EventKind::EntityBroken { who, .. }
            | EventKind::Burst { who, .. } => *who,
            // Something placed: the character it was placed for, when one was named.
            EventKind::Spawned { who, .. } => *who,
            // A body that passed the floor of the world: nobody's doing.
            EventKind::CameToFloor { .. } => None,
        }
    }

    /// The entity the event is about (`$target`): the zone, the interacted entity, the entity
    /// hit or downed, or the shooter heard; `None` for time, timer and fall events (a fall is
    /// about `who` alone).
    pub fn target(&self) -> Option<EntityId> {
        match self {
            EventKind::Enter { zone, .. } | EventKind::Leave { zone, .. } => Some(*zone),
            EventKind::Interact { target, .. }
            | EventKind::Down { target, .. }
            | EventKind::Wounded { target, .. }
            | EventKind::Bleeding { target, .. }
            | EventKind::Treating { target, .. }
            | EventKind::Treated { target, .. }
            | EventKind::TreatmentDropped { target, .. }
            | EventKind::TreatmentInterrupted { target, .. }
            | EventKind::Vault { target, .. }
            | EventKind::PickedUp { target, .. }
            | EventKind::PutDown { target, .. }
            | EventKind::Thrown { target, .. }
            | EventKind::BodyTaken { target, .. }
            | EventKind::BodyReleased { target, .. }
            | EventKind::Fragment { target, .. }
            | EventKind::Spall { target, .. }
            | EventKind::Fracture { target, .. }
            | EventKind::LimbLost { target, .. }
            | EventKind::Reperfused { target, .. } => Some(*target),
            EventKind::Penetrate { target, .. } | EventKind::PlateFailed { target, .. } => {
                Some(*target)
            }
            EventKind::Hit { target, .. }
            | EventKind::Ricochet { target, .. }
            | EventKind::Burst { target, .. } => *target,
            // A sound at a point is nobody's.
            EventKind::Heard { target, .. } => target.somebody(),
            EventKind::Splash { target, .. } | EventKind::Spent { target, .. } => Some(*target),
            EventKind::BodyHit { target, .. } => *target,
            EventKind::Lamp { target, .. } => Some(*target),
            EventKind::DoorOpened { target, .. }
            | EventKind::DoorClosed { target, .. }
            | EventKind::DoorLockedRefused { target, .. } => Some(*target),
            EventKind::DoorUnlocked { target, .. } => Some(*target),
            EventKind::TaskStarted { target, .. } | EventKind::TaskDone { target, .. } => {
                Some(*target)
            }
            EventKind::ItemMoved { item, .. }
            | EventKind::ItemPicked { item, .. }
            | EventKind::ItemDropped { item, .. }
            | EventKind::ItemThrown { item, .. }
            | EventKind::ItemLanded { item, .. }
            | EventKind::InventoryFailed { item, .. } => Some(*item),
            EventKind::Died { target, .. }
            | EventKind::Revived { target, .. }
            | EventKind::Dived { target, .. }
            | EventKind::Surfaced { target, .. }
            | EventKind::Entered { target, .. }
            | EventKind::Exited { target, .. }
            | EventKind::PlantFelled { target, .. }
            | EventKind::TrunkLanded { target, .. }
            | EventKind::EntityBroken { target, .. }
            | EventKind::CameToFloor { target, .. }
            | EventKind::Spawned { target, .. } => Some(*target),
            EventKind::VehicleHit { target, .. }
            | EventKind::VehicleDisabled { target, .. }
            | EventKind::VehicleTyreFlat { target, .. } => Some(*target),
            EventKind::NavHeld { target, .. } => *target,
            EventKind::Contact { enemy, .. }
            | EventKind::ContactLost { enemy, .. }
            | EventKind::Report { enemy, .. } => Some(*enemy),
            EventKind::Time { .. }
            | EventKind::Timer { .. }
            | EventKind::Fall { .. }
            | EventKind::CameToRest { .. } => None,
            EventKind::Action { .. }
            | EventKind::Weapon { .. }
            | EventKind::ClipEnded { .. }
            | EventKind::WeaponSwitched { .. }
            | EventKind::Reloaded { .. }
            | EventKind::Emptied { .. } => None,
        }
    }
}

/// The scenario parts of a world the detection needs, derived when the world changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Watch {
    /// Entities with a `zone`, in id order.
    pub(crate) zones: Vec<EntityId>,
    /// Entities with an `interactable`, in id order.
    pub(crate) interactables: Vec<EntityId>,
    /// The `at_s` of every enabled `time` trigger or script, ascending, each once.
    pub(crate) times: Vec<f64>,
}

impl Watch {
    /// How many elements there are: the zones, the interactables and the times, what a copy
    /// copies when it is not shared.
    pub(crate) fn count(&self) -> usize {
        self.zones.len() + self.interactables.len() + self.times.len()
    }
    /// The `at_s` of every enabled `time` trigger or script of `world`, ascending, each once
    /// ([`Watch::times`]). The zones and the interactables are gathered where the rest is
    /// derived from the entities, in one pass over them ([`Sim::replace_world`]).
    pub(crate) fn times_of_rules(world: &World) -> Vec<f64> {
        let mut times: Vec<f64> = world
            .triggers
            .iter()
            .filter(|t| t.enabled)
            .map(|trigger| &trigger.when)
            .chain(
                world
                    .scripts
                    .iter()
                    .filter_map(|script| match &script.when {
                        ScriptWhen::Scenario(when) => Some(when),
                        ScriptWhen::Tick { .. } => None,
                    }),
            )
            .filter_map(|when| match *when {
                When::Time { at_s } if at_s.is_finite() => Some(at_s),
                _ => None,
            })
            .collect();
        times.sort_by(f64::total_cmp);
        times.dedup();
        times
    }

    /// The time events of tick `tick` (counted from 1): every `at_s` in
    /// `((tick - 1) * DT, tick * DT]`, and at or before 0 on the first tick.
    pub(crate) fn times_of(&self, tick: u64, dt: f64) -> impl Iterator<Item = f64> + '_ {
        let now = tick as f64 * dt;
        let before = tick.saturating_sub(1) as f64 * dt;
        let first = tick <= 1;
        self.times
            .iter()
            .copied()
            .filter(move |&t| t <= now && (first || t > before))
    }
}

/// Whether the character `who` (feet at its position, `height_m` tall) is inside the zone of
/// `zone`.
pub(crate) fn inside(who: &Entity, height_m: f64, zone: &Entity) -> bool {
    let Some(z) = zone.zone() else {
        return false;
    };
    // The zone takes the entity's scale along its own axes; a round one, which has one
    // radius, the middle of the three.
    let s = zone.scale;
    let [px, py, pz] = zone.position;
    let [x, y, cz] = who.position;
    let top = py + z.height_m * s.y;
    if !(y <= top && y + height_m >= py) {
        return false;
    }
    let (dx, dz) = (x - px, cz - pz);
    match z.shape {
        ZoneShape::Circle => {
            let r = z.radius_m * s.middle();
            dx * dx + dz * dz <= r * r
        }
        ZoneShape::Box => {
            // World to local: the inverse of the entity's turn, counter-clockwise from above.
            let (sin, cos) = deg_to_rad(zone.rotation_y_deg).psin_cos();
            let lx = dx * cos - dz * sin;
            let lz = dx * sin + dz * cos;
            let [sx, sz] = z.size;
            lx.abs() <= sx * s.x / 2.0 && lz.abs() <= sz * s.z / 2.0
        }
    }
}

/// Whether an entity may be an interactable without the component: an item with a
/// `pickup_prompt`, or a container with a `loot_prompt`
/// (`docs/design/inventory.md`, *Reach and state*). What a world keeps a list of; whether it
/// is one now is [`implicit_interactable`].
pub(crate) fn may_interact_implicitly(e: &Entity) -> bool {
    e.door().is_some()
        || e.item()
            .and_then(|i| i.pickup_prompt.as_deref())
            .is_some_and(|p| !p.is_empty())
        || e.container()
            .and_then(|c| c.loot_prompt.as_deref())
            .is_some_and(|p| !p.is_empty())
        || e.vehicle().is_some_and(|v| !v.seats.is_empty())
}

/// An entity that is an interactable without the component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Implicit {
    /// A door: `interact` swings it open or closed, and the prompt says which, or that it
    /// is locked ([`crate::doors`]).
    Door,
    /// An item lying on the ground: its `pickup_prompt` is shown and `interact` picks it up.
    Pickup,
    /// A container others may take from now (a body that is down, a crate): its `loot_prompt`
    /// is shown and `interact` opens it.
    Search,
    /// A vehicle with seats: its `enter_prompt` is shown and `interact` enters the nearest
    /// free seat in reach.
    Vehicle,
}

/// The implicit interactable `target` is now, when it is one: a door, an item with a
/// `pickup_prompt` that lies on the ground (in no slot), or a container with a `loot_prompt` that others may
/// take from now (a down character's, with `lootable` allowing it; a crate that is always
/// lootable), or a vehicle with seats. `None` when it is none. The one rule behind
/// [`interaction_reach_m`], which says how far it is reached, and [`interaction_prompt`],
/// which says what it shows.
pub(crate) fn implicit_interactable(world: &World, target: &Entity) -> Option<Implicit> {
    if target.door().is_some() {
        return Some(Implicit::Door);
    }
    if !may_interact_implicitly(target) || world.is_stowed(target.id) {
        return None;
    }
    if target
        .item()
        .and_then(|i| i.pickup_prompt.as_deref())
        .is_some_and(|p| !p.is_empty())
    {
        return Some(Implicit::Pickup);
    }
    // A vehicle with seats: `interact` beside it is `vehicle.enter` ([`crate::seats`]).
    if target.vehicle().is_some_and(|v| !v.seats.is_empty()) {
        return Some(Implicit::Vehicle);
    }
    let search = target
        .container()
        .and_then(|c| c.loot_prompt.as_deref())
        .is_some_and(|p| !p.is_empty())
        && match World::lootable_of(target) {
            Some(gamecraft_world::Lootable::Always) => true,
            Some(gamecraft_world::Lootable::Down) => target.is_down(),
            _ => false,
        };
    search.then_some(Implicit::Search)
}

/// Whether `target` is a vehicle with seats now: `interact` beside it is `vehicle.enter`
/// ([`crate::seats`]).
pub(crate) fn is_a_seat_holder(world: &World, target: &Entity) -> bool {
    implicit_interactable(world, target) == Some(Implicit::Vehicle)
}

/// How far from the eye `target` is interacted with, `None` when it is not an interactable now:
/// an `interactable`'s own `reach_m`; for an implicit one ([`implicit_interactable`]) the
/// default reach of an `interactable`.
pub(crate) fn interaction_reach_m(world: &World, target: &Entity) -> Option<f64> {
    if let Some(interactable) = target.interactable() {
        return Some(interactable.reach_m);
    }
    if matches!(
        implicit_interactable(world, target),
        Some(Implicit::Vehicle)
    ) {
        return Some(target.vehicle().map_or(0.0, |v| v.enter_reach_m));
    }
    implicit_interactable(world, target)?;
    Some(gamecraft_world::Interactable::default().reach_m)
}

/// The prompt of the interactable `target` is shown for, when it is one now
/// ([`interaction_reach_m`]): the `interactable`'s own (it wins over anything else the entity
/// carries), an implicit one's `pickup_prompt` or `loot_prompt`. `None` when it is no
/// interactable now; an empty prompt draws nothing.
pub fn interaction_prompt<'a>(world: &World, target: &'a Entity) -> Option<&'a str> {
    if let Some(interactable) = target.interactable() {
        return Some(interactable.prompt.as_str());
    }
    match implicit_interactable(world, target)? {
        Implicit::Door => Some(match target.door() {
            Some(door) if door.locked => "Locked",
            Some(door) if door.open => "Close door",
            _ => "Open door",
        }),
        Implicit::Pickup => target.item().and_then(|i| i.pickup_prompt.as_deref()),
        Implicit::Search => target.container().and_then(|c| c.loot_prompt.as_deref()),
        Implicit::Vehicle => target.vehicle().map(|v| v.enter_prompt.as_str()),
    }
}

/// The interactable `who` (a character in the posture `posture`, which puts its eye and
/// where it looks) reaches and faces, the nearest by distance from the eye (the lowest id on a
/// tie); `None` when there is none.
///
/// The distance is from the eye to the nearest point of the target's upright extent: its
/// position up to the top of its shape (`size[1] * scale`), or its position alone without a
/// shape (a body that is an interactable only by its container: up to its height). The target
/// is faced when the horizontal direction to it is within 45 degrees of the character's facing,
/// or when the character stands right over it.
///
/// A vehicle entered by its seats is as far as the seat `interact` takes, which `seat_to_enter`
/// gives for a vehicle and the place the character stands at (`Sim::seat_to_enter`): along the
/// ground, as `vehicle.enter` measures it, and no further up or down than it reaches. It is
/// faced when that seat or its middle is. With no seat to take it is no interactable.
pub(crate) fn reached(
    world: &World,
    who: &Entity,
    posture: &Posture,
    candidates: &[EntityId],
    seat_to_enter: impl Fn(&Entity, [f64; 3]) -> Option<[f64; 3]>,
) -> Option<EntityId> {
    let character = who.character()?;
    let [x, _, z] = who.position;
    let eye = posture.eye(who.position, who.rotation_y_deg, character)[1];
    let forward = yaw_forward(crate::stance::look_yaw_deg(who.rotation_y_deg, posture));
    let faces = |[tx, _, tz]: [f64; 3]| {
        let (dx, dz) = (tx - x, tz - z);
        let horizontal = (dx * dx + dz * dz).sqrt();
        horizontal <= MIN_FACING_DISTANCE_M
            || (forward.x * dx + forward.z * dz) / horizontal >= FACING_COS
    };
    let mut best: Option<(f64, EntityId)> = None;
    for &id in candidates {
        if id == who.id {
            continue;
        }
        let Some(target) = world.entity(id) else {
            continue;
        };
        let Some(reach_m) = interaction_reach_m(world, target) else {
            continue;
        };
        // Where it is reached: a vehicle by the seat that would be taken, all else by its middle.
        let by_seat = target.interactable().is_none() && is_a_seat_holder(world, target);
        let place = if by_seat {
            let Some(seat) = seat_to_enter(target, who.position) else {
                continue;
            };
            seat
        } else {
            target.position
        };
        // A character that is an interactable only by its container (a body to search) stands
        // as tall as it is; anything else reaches up to the top of its shape, if it has one.
        let height = match (target.shape(), target.interactable(), target.character()) {
            (Some(s), _, _) => s.size[1] * target.scale.y,
            (None, None, Some(c)) => c.height_m,
            _ => 0.0,
        };
        let ty = target.position[1];
        let top = ty + height;
        let nearest_y = eye.clamp(ty.min(top), ty.max(top));
        let (dx, dy, dz) = (place[0] - x, nearest_y - eye, place[2] - z);
        let horizontal = (dx * dx + dz * dz).sqrt();
        let distance = (horizontal * horizontal + dy * dy).sqrt();
        let in_reach = if by_seat {
            horizontal <= reach_m && dy.abs() <= reach_m
        } else {
            distance <= reach_m
        };
        if !(distance.is_finite() && in_reach) {
            continue;
        }
        if !(faces(place) || by_seat && faces(target.position)) {
            continue;
        }
        if best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, id));
        }
    }
    best.map(|(_, id)| id)
}

/// Every (character, zone) pair whose character is inside the zone, in id order.
pub(crate) fn memberships(
    world: &World,
    characters: &[EntityId],
    zones: &[EntityId],
) -> BTreeSet<(EntityId, EntityId)> {
    let mut out = BTreeSet::new();
    for &c in characters {
        let Some(who) = world.entity(c) else {
            continue;
        };
        let Some(character) = who.character() else {
            continue;
        };
        for &z in zones {
            if z == c {
                continue;
            }
            if let Some(zone) = world.entity(z)
                && inside(who, character.height_m, zone)
            {
                out.insert((c, z));
            }
        }
    }
    out
}
