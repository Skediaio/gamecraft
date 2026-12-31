//! Treatment (`docs/design/ballistics.md`, *Treatment and healing*): a character applies a
//! treatment to a zone of a body, or to a whole body, as an input ([`crate::Sim::treat`]).
//!
//! - **An input.** `sim.input {entity, treat}`: whoever writes a character's input makes it
//!   treat, as it makes it walk, and `entity` may be the target itself (self-aid). The
//!   `treat` says what is applied in one of two ways. An **item the character carries**
//!   (`{target, zone?, item}`): an entity with a `treatment` component
//!   ([`gamecraft_world::Treatment`]) whose data says the kind, the zones it goes on
//!   (`limb`, `junctional`, `truncal`), how long the application takes and its effect; of the
//!   item one unit is used up when the application is done. Or a **tourniquet by its kind** in
//!   seconds the game gives (`{target, zone, kind: "tourniquet", duration_s}`), as built on
//!   2026-12-01: a tourniquet has no numbers but the time, so it needs no item. Every other
//!   kind has numbers that are a pack's, so it comes from an item.
//! - **A zone or an item left out** (2026-12-30, *Treatment by one key*). `sim.input` and
//!   `body.treat` take a treatment with no zone, no item or neither, and the simulation
//!   chooses by one rule ([`Sim::default_treat`]), for the input, the command and an AI
//!   alike. The **zone** is the worst wound the kind can treat, ranked by what the kind mends
//!   ([`gamecraft_world::treatment::TreatRank`]): a tourniquet and a dressing on the zone
//!   that bleeds most now, among the zones the treatment goes on where it has work (a
//!   tourniquet where none is on, a dressing where something is open to it); a splint on the
//!   limb whose function by its wounds is lowest, below the share it raises to, bleeding or
//!   not; the first of a tie in the order of the body's zones. A kind that takes no zone
//!   ignores it. The **item** comes from one search over the items the treater carries and
//!   the zones of the target ([`Sim::search`]): every (item, zone) where the item has work,
//!   the zones in the order of the body and on each the items in slot order, the zone named
//!   limiting the zones. With no item and no kind named, **the worst wound comes first**: the
//!   worst zone where a carried **tourniquet or dressing** has work, by what it bleeds now,
//!   is the zone treated, with a tourniquet when a carried one goes on it and it bleeds heavy
//!   ([`HEAVY_BLEED_DOWN_MIN`]: alone it would down the body within that many minutes), else
//!   with a dressing; where only a tourniquet has work and the zone bleeds light, a dressing
//!   goes on the worst zone where one has work. So a trunk that gushes gets the dressing
//!   before a heavy limb gets the tourniquet, and the next press goes to the limb; of the
//!   kind on its zone, the first item in slot order that has work there is the one taken (a
//!   dressing for limbs only is passed over for a torso). With `kind` named and no item, the
//!   first of the kind with work on the zone the kind ranks first. Where nothing bleeds that a
//!   carried tourniquet or dressing can treat, **a splint goes on** (2026-12-31): the carried
//!   splint on the limb that works worst below its share, a broken bone included (the break
//!   costs the limb all its function, so that limb is the one that works worst), the first of
//!   the kind in slot order with work there. So a press splints a leg a round broke without
//!   opening a wound that bleeds, as it dresses one that bleeds; the limb then carries weight
//!   at the leg-wound rule, and never runs or jumps while the bone is broken
//!   ([`crate::zones::Limbs::may_run`]). A sentence for what has no
//!   default: nothing to treat, nothing carried that has work, and a light bleeding with a
//!   tourniquet only, which says `kind` forces one. What starts is the treatment asked for
//!   by name, to the bit: the defaults are in the input or the command they came from, and
//!   in nothing else.
//! - **What they do when they are done**, at the start of the tick `start + ticks` (whole
//!   ticks, `ceil(seconds * TICK_HZ)`, rounded up; 0 to [`MAX_TREAT_S`]). A **tourniquet**
//!   takes its zone's bleeding away whole and marks the zone, so a later wound there opens
//!   none ([`crate::bleed`] docs); asked with `remove: true` it is **taken off** instead: the
//!   zone's wounds bleed again, less what a dressing on them stops. A **dressing** stops a
//!   share of what the zone's wounds bleed at that moment, a truncal or junctional zone
//!   included, where no tourniquet reaches; a wound opened later in the zone bleeds in full,
//!   and a dressing goes under a tourniquet, so one comes off again over a dressed wound. A
//!   **splint** raises its limb's function to a share, a broken bone included: the bone is
//!   not mended, and a splinted broken leg carries weight again at that share
//!   ([`crate::zones::Limbs::splint`]). A **heal** needs no zone: from the tick after it was
//!   asked for to its last it restores health and blood a tick at a time, up to its `up_to`
//!   share of the character's `max` health and never beyond its own blood, and it is done
//!   early when there is nothing left to restore. The down tick of a bleeding is computed
//!   again wherever a treatment changes what is lost or at what rate, as a wound computes
//!   it; a slot a zone's clock holds is not touched.
//! - **It takes time, and it can be interrupted.** The treater stands still with its hands
//!   free: an input that asks to move, jump, vault or fire while it applies one, a round that
//!   hits it, a fall that hurts it, or a target that gets out of its reach ends the
//!   application in that tick with a `treatment_interrupted` event and the reason, and
//!   nothing is applied: the progress is lost, and the next `treat` starts from the beginning.
//!   A treater that is moving, in the air or firing when it asks is refused, naming what it
//!   asks. Another character is treated within the treater's `reach_m` of its eye, as it
//!   reaches for things it takes; self-aid needs no reach.
//! - **An item is got out of its slot first** (2026-12-09). With an item, the application
//!   takes the `access_s` of the slot the item is in (the time to get it out of a pouch or a
//!   pack), then the item's `duration_s`: the phase ([`Treating::phase`]) is
//!   [`TreatPhase::Access`] until the tick the item is out ([`Treating::out_at_tick`]) and
//!   [`TreatPhase::Application`] from then. A slot without `access_s` takes no time, so such a
//!   world plays and hashes as it did. The item stays in its slot in the document until it is
//!   used up; until it is out it must still be where it was found, within what the treater
//!   carries, and an application whose item is gone before that is dropped
//!   ([`DropReason::Item`]) with nothing used. A heal with an item restores from the tick after
//!   the item is out.
//! - **Dropped** when the treater or the target goes down, or either leaves the running
//!   world (`treatment_dropped`, `down` / `removed`), and one application per treater at a
//!   time: a new `treat` of the same treater replaces it (`replaced`).
//! - **A character that is down and alive** ([`crate::incapacitation`]) takes every treatment
//!   a standing one takes, and a **revive** besides: the whole body, done by another
//!   character within reach, it stands the character up with a share of its `max` health (the
//!   item's `revive_health`, left out the one its own block names), with a `treated` and a
//!   `revived` event. A revive on a character that is not down, or on one that died (no block,
//!   its clock run out, a hit that finished it), is refused, naming the character; every other
//!   treatment on one that died is refused as it was on any character at health 0. What a
//!   treatment done on a character down and alive does to its clock is
//!   [`crate::incapacitation`] docs: a heal, a dressing and a tourniquet buy it time again,
//!   and nothing bleeding any more stabilises it. A heal on it gives blood back, never health.
//!   An application is dropped when the treater goes down or dies, or the treated character
//!   dies (`dead`), not when it merely goes down.
//! - **Nothing is hidden**: `sim.state` lists a character's wounds (what each zone bleeds,
//!   what it lost, whether a tourniquet or a dressing is on it), the splints on its limbs,
//!   and the application in progress on it and the one it applies itself, each with its
//!   progress ([`crate::Sim::treating`], [`crate::Sim::applying`], [`crate::Sim::wounds`]),
//!   and while it is down and alive, when it went down, how long it has and who revives it
//!   ([`crate::Sim::downed`]).

use gamecraft_world::limits::MAX_ZONES;
use gamecraft_world::treatment::{TREATMENT_MAX_S, TreatRank};
use gamecraft_world::{Entity, EntityId, Treatment as TreatmentData, World};
use serde::{Deserialize, Serialize};

use crate::bleed::{Bleeding, WoundState, ZoneBleed, rate_ul_per_min};
use crate::events::EventKind;
use crate::{Cause, DT, Input, PendingDown, Sim, SimError, TICK_HZ};

/// Most seconds an application may take (`duration_s`): ten minutes, the longest step.
pub const MAX_TREAT_S: f64 = TREATMENT_MAX_S;

/// Most minutes a wound may take to down the body alone and still be light, when an item is
/// left out (2026-12-30): on the worst zone where a carried tourniquet or a dressing has
/// work, a zone that alone would lose the down share of the blood within this many minutes
/// bleeds heavy, and gets the tourniquet where a carried one goes on it; any other zone gets
/// a dressing. Ten: the default body (5000 mL, down at 0.35) loses its 1750 mL
/// in ten minutes at 175 mL/min, so a gushing limb (the 200 mL/min of the tests) is heavy and
/// an ooze (100 mL/min) is not. A game's number, not a measured one; a pack cannot change it
/// yet. Judged as a wound counts its down tick ([`crate::bleed::Bleeding::is_heavy`]).
pub const HEAVY_BLEED_DOWN_MIN: f64 = 10.0;

/// The same in ticks, the unit a down tick is counted in ([`crate::bleed::Bleeding::is_heavy`]):
/// [`HEAVY_BLEED_DOWN_MIN`] minutes, a whole number of them.
pub const HEAVY_BLEED_DOWN_TICKS: u64 =
    (HEAVY_BLEED_DOWN_MIN as u64) * crate::bleed::TICKS_PER_MINUTE;

/// [`HEAVY_BLEED_DOWN_MIN`] is whole: the ticks are the minutes times the ticks of one.
const _: () = assert!(HEAVY_BLEED_DOWN_MIN as u64 as f64 == HEAVY_BLEED_DOWN_MIN);

pub use gamecraft_world::treatment::TreatSite;
/// What a character applies: the kinds there are, as `sim.input` takes them and the events
/// write them (`gamecraft_world::treatment::TreatmentKind`).
pub use gamecraft_world::treatment::TreatmentKind as TreatKind;

/// What a treatment asks for: the `treat` of an input ([`crate::Sim::treat`]). One of two
/// forms, each checked and named when it is wrong: `item`, an item the treater carries whose
/// `treatment` says everything; or `kind` with `duration_s`, a tourniquet in the game's
/// seconds. With `remove` a tourniquet is taken off, not put on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Treat {
    /// The character treated: another one, or the treater itself (self-aid).
    pub target: EntityId,
    /// The zone of its body, as the body names it (`leg_right`): where a tourniquet, a
    /// dressing or a splint goes. Left out for a heal, which is for the whole body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    /// An item the treater carries, by its prefab's id or its name: its `treatment` says the
    /// kind, the zones it goes on, the seconds and the effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// What is applied, when no item is named: a tourniquet only, the one treatment without
    /// numbers. Refused for any other kind, which comes from an item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TreatKind>,
    /// How long the application takes, seconds, 0 to [`MAX_TREAT_S`]: with `kind`, the
    /// game's number. Left out with an item, whose `duration_s` it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    /// Take the tourniquet off the zone instead of putting one on. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub remove: bool,
}

/// Whether a flag is off: only an on flag is written.
fn is_off(set: &bool) -> bool {
    !*set
}

impl Treat {
    /// A tourniquet by its kind in the game's `duration_s` seconds, on `zone` of `target`.
    pub fn tourniquet(target: EntityId, zone: &str, duration_s: f64) -> Treat {
        Treat {
            target,
            zone: Some(zone.to_owned()),
            item: None,
            kind: Some(TreatKind::Tourniquet),
            duration_s: Some(duration_s),
            remove: false,
        }
    }

    /// Taking the tourniquet off `zone` of `target`, in the game's `duration_s` seconds.
    pub fn tourniquet_off(target: EntityId, zone: &str, duration_s: f64) -> Treat {
        Treat {
            remove: true,
            ..Treat::tourniquet(target, zone, duration_s)
        }
    }

    /// The item the treater carries, called `item` (its prefab's id or its name), on `zone`
    /// of `target` (`None` for a heal).
    pub fn with_item(target: EntityId, zone: Option<&str>, item: &str) -> Treat {
        Treat {
            target,
            zone: zone.map(str::to_owned),
            item: Some(item.to_owned()),
            kind: None,
            duration_s: None,
            remove: false,
        }
    }

    /// A treatment of `target` with its zone, its item and its kind left out: the simulation
    /// chooses them ([`Sim::default_treat`]).
    pub fn by_default(target: EntityId) -> Treat {
        Treat {
            target,
            zone: None,
            item: None,
            kind: None,
            duration_s: None,
            remove: false,
        }
    }

    /// How many ticks `seconds` of application take: `ceil(seconds * TICK_HZ)`; 0 for seconds
    /// that are not a number, which [`Sim::treat`] refuses anyway.
    pub fn ticks_of(seconds: f64) -> u64 {
        let ticks = (seconds * f64::from(TICK_HZ)).ceil();
        // A cast saturates and makes a NaN 0; the seconds are checked before this is used.
        if ticks.is_finite() && ticks >= 0.0 {
            ticks as u64
        } else {
            0
        }
    }

    /// How many ticks the application takes with `kind` ([`Self::ticks_of`] of its
    /// `duration_s`); 0 with an item, whose seconds it does not know here.
    pub fn ticks(&self) -> u64 {
        self.duration_s.map_or(0, Self::ticks_of)
    }
}

/// Why an application was dropped before it was done ([`EventKind::TreatmentDropped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropReason {
    /// The treater went down (the target did not: a character down and alive takes a
    /// treatment still).
    Down,
    /// The treater or the target left the running world.
    Removed,
    /// The treater started another treatment: one application per character at a time.
    Replaced,
    /// The treater or the treated character died ([`crate::incapacitation`]).
    Dead,
    /// The item was gone from the slot it was found in before the treater got it out: taken
    /// out, moved or removed meanwhile (the access part, [`TreatPhase::Access`]).
    Item,
}

/// Why an application was interrupted before it was done
/// ([`EventKind::TreatmentInterrupted`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptReason {
    /// The treater's input asked it to move, jump or vault, or it is in the air.
    Moved,
    /// The treater's input asked it to fire.
    Fired,
    /// A round hit the treater, or a fall hurt it.
    Hit,
    /// The treated character got out of the treater's reach.
    Reach,
}

impl InterruptReason {
    /// Every reason, in the order the docs name them.
    pub const ALL: [InterruptReason; 4] = [
        InterruptReason::Moved,
        InterruptReason::Fired,
        InterruptReason::Hit,
        InterruptReason::Reach,
    ];

    /// The reason's name, as the events write it.
    pub fn name(self) -> &'static str {
        match self {
            InterruptReason::Moved => "moved",
            InterruptReason::Fired => "fired",
            InterruptReason::Hit => "hit",
            InterruptReason::Reach => "reach",
        }
    }
}

/// The part of an application in progress ([`Treating::phase`]): getting the item out of
/// its slot, or applying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreatPhase {
    /// The treater gets the item out of the slot it was found in: the slot's `access_s`.
    Access,
    /// The item is out of its slot, or there was none to get out: the application's own time.
    Application,
}

impl TreatPhase {
    /// The phase's name, as `sim.state` and `entity.get` write it.
    pub fn name(self) -> &'static str {
        match self {
            TreatPhase::Access => "access",
            TreatPhase::Application => "application",
        }
    }
}

/// An application in progress, as [`Sim::treating`] and [`Sim::applying`] show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Treating {
    /// The character that applies it: the character itself for self-aid.
    pub treater: EntityId,
    /// The character treated.
    pub target: EntityId,
    /// What is applied.
    pub kind: TreatKind,
    /// The zone of the treated body; empty for a heal.
    pub zone: String,
    /// The tick the application was asked for in.
    pub started_tick: u64,
    /// The tick the item is out of its slot at the start of: `started_tick` plus the slot's
    /// `access_s` in whole ticks; `started_tick` itself when there is nothing to get out (a
    /// tourniquet by kind, an item in no slot or in one without `access_s`).
    pub out_at_tick: u64,
    /// The tick the application is done at the start of.
    pub done_at_tick: u64,
    /// A tourniquet is being taken off, not put on.
    pub remove: bool,
}

impl Treating {
    /// Which part of the application is on by the end of tick `tick`: the access part until
    /// the item is out, the application from the tick it is out.
    pub fn phase(&self, tick: u64) -> TreatPhase {
        if tick < self.out_at_tick {
            TreatPhase::Access
        } else {
            TreatPhase::Application
        }
    }

    /// Seconds until the application is done, by the end of tick `tick`: the whole ticks
    /// from the one after `tick` to [`Self::done_at_tick`], the access part included.
    pub fn left_s(&self, tick: u64) -> f64 {
        self.done_at_tick.saturating_sub(tick) as f64 * DT
    }

    /// How far the application is by the end of tick `tick`, the access part included: 0 when
    /// it was asked for, rising to 1 at its last tick; 1 at once for one that takes no time.
    pub fn progress(&self, tick: u64) -> f64 {
        let total = self.done_at_tick.saturating_sub(self.started_tick);
        if total == 0 {
            return 1.0;
        }
        let gone = tick.saturating_sub(self.started_tick).min(total);
        gone as f64 / total as f64
    }
}

/// An application in progress, by treater ([`Sim::treatments`]): state of the simulation,
/// not of the document.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Treatment {
    /// The character treated.
    pub(crate) target: EntityId,
    /// The zone of its body; empty for a heal.
    pub(crate) zone: String,
    /// What is applied and what it does: the item's `treatment`, or the tourniquet's.
    pub(crate) data: TreatmentData,
    /// The tick the treatment was asked for in: the simulation's tick then.
    pub(crate) started_tick: u64,
    /// The tick the item is out of its slot at the start of: `started_tick` plus the slot's
    /// `access_s` in ticks ([`Treat::ticks_of`]); `started_tick` itself with nothing to get
    /// out.
    pub(crate) out_at_tick: u64,
    /// The tick the application is done at the start of: `out_at_tick` plus its ticks.
    pub(crate) done_at_tick: u64,
    /// The item a unit of which is used up when it is done; `None` for a tourniquet by kind.
    pub(crate) item: Option<EntityId>,
    /// The container and the name of the slot the item was found in: where it must still be,
    /// within what the treater carries, until it is out ([`Sim::item_gone`]). `None` for a
    /// tourniquet by kind and for an item that sits in no slot.
    pub(crate) found_in: Option<(EntityId, String)>,
    /// A tourniquet is being taken off.
    pub(crate) remove: bool,
    /// A heal's point of departure: the health it restores from, and the last tick before the
    /// first it restored (the tick the item came out, or the tick before one where anything
    /// else had moved the health meanwhile). `None` for any other kind.
    pub(crate) heal_base: Option<(f64, u64)>,
    /// What the heal last left the health at: anything else moving it is seen by it.
    pub(crate) heal_written: Option<f64>,
}

impl Treatment {
    /// As the getters show it.
    fn view(&self, treater: EntityId) -> Treating {
        Treating {
            treater,
            target: self.target,
            kind: self.data.kind,
            zone: self.zone.clone(),
            started_tick: self.started_tick,
            out_at_tick: self.out_at_tick,
            done_at_tick: self.done_at_tick,
            remove: self.remove,
        }
    }
}

/// What a heal gives back, in the unit of a bleeding's rate (whole microlitres per minute);
/// 0 for one that gives nothing back.
fn heal_ul_per_min(data: &TreatmentData) -> u64 {
    data.blood_ml_per_s
        .map_or(0, |ml_per_s| rate_ul_per_min(ml_per_s * 60.0))
}

/// What keeps a character from treating: what its input asks, or the air.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Move,
    Jump,
    Vault,
    Air,
    Fire,
    /// It drags a body that is down: its hands are on it ([`crate::drag`]).
    Drag,
}

impl Busy {
    /// Whether the body is asked to go somewhere (it is not: firing stays put).
    fn goes(self) -> bool {
        !matches!(self, Busy::Fire | Busy::Drag)
    }

    /// What a refusal names.
    fn name(self) -> &'static str {
        match self {
            Busy::Move => "move",
            Busy::Jump => "jump",
            Busy::Vault => "vault",
            Busy::Air => "be in the air",
            Busy::Fire => "fire",
            Busy::Drag => "drag a body",
        }
    }
}

/// The site of a zone of a body, as a refusal names it.
fn site_of(zone: &gamecraft_world::HitZone) -> TreatSite {
    if zone.limb.is_some() {
        TreatSite::Limb
    } else if zone.junctional {
        TreatSite::Junctional
    } else {
        TreatSite::Truncal
    }
}

/// The distance from `eye` to the nearest point of the axis of the capsule `(a, b, _)`, metres;
/// not a number where the eye is none.
fn capsule_distance((a, b, _): ([f64; 3], [f64; 3], f64), eye: Option<[f64; 3]>) -> f64 {
    let Some(eye) = eye else {
        return f64::NAN;
    };
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e = [eye[0] - a[0], eye[1] - a[1], eye[2] - a[2]];
    let length2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let k = if length2 > 0.0 {
        ((e[0] * d[0] + e[1] * d[1] + e[2] * d[2]) / length2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((e[0] - d[0] * k) * (e[0] - d[0] * k)
        + (e[1] - d[1] * k) * (e[1] - d[1] * k)
        + (e[2] - d[2] * k) * (e[2] - d[2] * k))
        .sqrt()
}

/// A treatment the rule may choose when an item or a zone is left out: an item the treater
/// carries, with what it is called, or a tourniquet by its kind, which is no item.
#[derive(Clone)]
struct Candidate {
    name: Option<String>,
    data: TreatmentData,
}

/// A candidate on one zone of a target where it has work ([`Sim::search`]): the zone and
/// what its kind ranks by there ([`Sim::work_on`]).
#[derive(Clone)]
struct Found {
    candidate: Candidate,
    zone: String,
    rank: f64,
}

impl Found {
    /// The item of this entry and the zone it goes on; `None` for a treatment by its kind,
    /// which is no item.
    fn picked(&self) -> Option<Picked> {
        Some(Picked {
            item: self.candidate.name.clone()?,
            zone: Some(self.zone.clone()),
        })
    }
}

/// What the rule picks for an item left out: the item, and the zone it goes on for a kind
/// that takes one; `None` for a kind that takes none (a heal, a revive).
struct Picked {
    item: String,
    zone: Option<String>,
}

/// Whether a zone that measures `a` ranks before one that measures `b` by what a kind mends
/// ([`TreatRank`]): the one comparison of the rule, for each of its searches. The most
/// bleeding first, the lowest function first; a kind that takes no zone (`None`) ranks
/// nothing, so the first found stays.
fn ranks_first(rank_by: Option<TreatRank>, a: f64, b: f64) -> bool {
    match rank_by {
        Some(TreatRank::Bleeding) => a > b,
        Some(TreatRank::Function) => a < b,
        None => false,
    }
}

/// Of the entries with work, the one on the zone that ranks first ([`ranks_first`]): the
/// first of a tie in the order found, which is the body's zones, then the slots.
fn worst<'a>(
    found: impl IntoIterator<Item = &'a Found>,
    rank_by: Option<TreatRank>,
) -> Option<&'a Found> {
    found.into_iter().reduce(|best, f| {
        if ranks_first(rank_by, f.rank, best.rank) {
            f
        } else {
            best
        }
    })
}

/// Of the entries of the `kind` with work, the one on the zone the kind ranks first: the
/// most bleeding for a tourniquet and a dressing, the lowest function for a splint.
fn worst_of_kind(found: &[Found], kind: TreatKind) -> Option<&Found> {
    worst(
        found.iter().filter(|f| f.candidate.data.kind == kind),
        kind.ranks_by(),
    )
}

impl Sim {
    /// Why `treater` cannot start `treat` now, if it cannot, changing nothing: every refusal
    /// [`Sim::treat`] gives, for a host that applies other changes of the same command only
    /// when the whole of it will run.
    pub fn check_treat(&self, treater: EntityId, treat: &Treat) -> Result<(), SimError> {
        let stored = self.inputs.get(&treater);
        self.resolve_treat(treater, treat, stored).map(|_| ())
    }

    /// Why `treater` cannot start `treat` with the input `input` about to be stored for it,
    /// if it cannot, changing nothing: as [`Sim::check_treat`], but the stillness is judged
    /// on that input, for a host that sets an input and a treatment in one command.
    pub fn check_treat_with(
        &self,
        treater: EntityId,
        treat: &Treat,
        input: &Input,
    ) -> Result<(), SimError> {
        self.resolve_treat(treater, treat, Some(input)).map(|_| ())
    }

    /// Makes the character `treater` start applying `treat` to `treat.target`: a `treating`
    /// event says when it will be done, at the start of tick `tick + ceil(seconds * TICK_HZ)`
    /// (the item's seconds, or the `duration_s` given), after the `access_s` of the slot the
    /// item is in when it has one ([`Treating::out_at_tick`]). Nothing changes meanwhile, but a
    /// heal, which restores from the tick after the item is out. One application per character
    /// at a time: the treater's earlier one, if any, is replaced (a `treatment_dropped` event,
    /// reason `replaced`) and this one takes its place. Refused, naming the field or the character:
    /// a `treat` that names an item and a kind both, a kind but a tourniquet without an item,
    /// an item the treater does not carry or that is no treatment, a treater or a target that
    /// is down or is no character, a target without health, a zone the target does not have
    /// or that the treatment does not go on, a zone with nothing to dress or to splint, a
    /// tourniquet to take off where none is on or to put on where one is on already, a zone
    /// being treated by another character, a target out of the treater's reach, a treater
    /// whose input asks it to move, jump, vault or fire, or that is in the air, a target that
    /// died for every treatment, and a revive for a target that is not down
    /// ([`crate::incapacitation`]).
    pub fn treat(&mut self, treater: EntityId, treat: Treat) -> Result<(), SimError> {
        let stored = self.inputs.get(&treater);
        let treatment = self.resolve_treat(treater, &treat, stored)?;
        let tick = self.tick;
        let event = EventKind::Treating {
            who: treater,
            target: treatment.target,
            zone: treatment.zone.clone(),
            kind: treatment.data.kind,
            done_at_tick: treatment.done_at_tick,
            remove: treatment.remove,
        };
        if let Some(old) = self.treatments.insert(treater, treatment.clone()) {
            // What a heal in progress gave back ends with it; the next tick bleeds in full.
            self.end_heal(&old, tick.saturating_add(1));
            self.push_event(
                tick,
                EventKind::TreatmentDropped {
                    who: treater,
                    target: old.target,
                    zone: old.zone,
                    kind: old.data.kind,
                    remove: old.remove,
                    reason: DropReason::Replaced,
                },
            );
        }
        self.begin_heal(&treatment, treatment.out_at_tick.saturating_add(1));
        self.push_event(tick, event);
        Ok(())
    }

    /// The application in progress on the character `id` that will be done first (the lowest
    /// treater on a tie): `None` while none is.
    pub fn treating(&self, id: EntityId) -> Option<Treating> {
        self.treatments
            .iter()
            .filter(|(_, t)| t.target == id)
            .min_by_key(|(_, t)| (t.done_at_tick, t.started_tick))
            .map(|(treater, t)| t.view(*treater))
    }

    /// The application the character `id` applies itself, to another or to itself: `None`
    /// while it applies none.
    pub fn applying(&self, id: EntityId) -> Option<Treating> {
        self.treatments.get(&id).map(|t| t.view(id))
    }

    /// The bleeding wounds of the character `id`, in the order they were first opened, with
    /// what each zone bleeds now, what it lost and whether a tourniquet or a dressing is on
    /// it: empty while it keeps no record (no wound that bleeds and no tourniquet, or down).
    pub fn wounds(&self, id: EntityId) -> impl Iterator<Item = WoundState<'_>> {
        self.bleeds
            .get(&id)
            .map(Bleeding::wounds)
            .into_iter()
            .flatten()
    }

    /// The zones of the character `id` a dressing is on, in the order they went on; empty
    /// while it has none.
    pub fn dressings(&self, id: EntityId) -> impl Iterator<Item = &str> {
        self.bleeds
            .get(&id)
            .map(Bleeding::dressed_zones)
            .into_iter()
            .flatten()
    }

    /// The zones of the character `id` a tourniquet is on, in the order they went on; empty
    /// while it has none. A zone with one bleeds no more, and a wound there opens no bleeding
    /// wound, until it is taken off or the character goes down.
    pub fn tourniquets(&self, id: EntityId) -> impl Iterator<Item = &str> {
        self.bleeds
            .get(&id)
            .map(Bleeding::tourniquets)
            .into_iter()
            .flatten()
    }

    /// The worst bleeding wound of the character `id`: of the zones that bleed now, any site,
    /// the one that bleeds most, the first of a tie in the order of the body's zones;
    /// `None` while no zone of it bleeds. What the HUD and the expressions show as the worst
    /// zone ([`Self::wounds`] gives the same numbers); what an item left out judges is the
    /// worst zone where something carried has work ([`Self::item_left_out`]), so that the zone
    /// judged is the zone treated.
    pub fn worst_wound(&self, id: EntityId) -> Option<WoundState<'_>> {
        let (zone, _) = self.worst_by_bleeding(id)?;
        self.bleeds.get(&id)?.zone(&zone).map(ZoneBleed::state)
    }

    /// The zone that bleeds most now of the character `id`, with what it bleeds in whole
    /// microlitres a minute: the zones of the body in their order first, then any the record
    /// keeps that the body no longer names, in the record's order; the first of a tie wins.
    fn worst_by_bleeding(&self, id: EntityId) -> Option<(String, u64)> {
        let record = self.bleeds.get(&id)?;
        let mut best: Option<(String, u64)> = None;
        let mut seen: Vec<String> = Vec::new();
        for zone in self.world.entity(id).map(|e| e.zones()).unwrap_or_default() {
            if let Some(bleed) = record.zone(&zone.name)
                && best
                    .as_ref()
                    .is_none_or(|(_, rate)| bleed.rate_ul_per_min() > *rate)
            {
                best = Some((zone.name.clone(), bleed.rate_ul_per_min()));
            }
            seen.push(zone.name);
        }
        for bleed in record.wounds() {
            if !seen.iter().any(|name| name == bleed.zone) {
                let rate = record
                    .zone(bleed.zone)
                    .map_or(0, ZoneBleed::rate_ul_per_min);
                if rate > 0 && best.as_ref().is_none_or(|(_, r)| rate > *r) {
                    best = Some((bleed.zone.to_owned(), rate));
                }
            }
        }
        best.filter(|(_, rate)| *rate > 0)
    }

    /// What the treatment `data` has to do on the zone `name` of `target`, by its kind's
    /// ranking ([`gamecraft_world::treatment::TreatRank`]): what the zone bleeds now for a
    /// tourniquet (none on it) or a dressing (something open to it, none on it), the function
    /// of its limb by its wounds for a splint (below the share it raises to: a limb its wounds
    /// spent or a bone a round broke, which costs the limb all it has at once; never a limb
    /// lost to a tourniquet). `None` where the treatment goes on no site of the zone or has
    /// nothing to do there.
    fn work_on(
        &self,
        target: EntityId,
        data: &TreatmentData,
        name: &str,
        zone: &gamecraft_world::HitZone,
    ) -> Option<f64> {
        if !data.goes_on(zone) {
            return None;
        }
        match data.kind {
            TreatKind::Tourniquet => {
                let rate = self.zone_rate(target, name);
                (rate > 0).then_some(rate as f64)
            }
            TreatKind::Dressing => {
                let bleed = self.bleeds.get(&target).and_then(|b| b.zone(name))?;
                // Under a tourniquet nothing leaves the zone: a dressing there waits for the
                // tourniquet to come off, and is asked for by name.
                if bleed.tourniqueted || bleed.open_ul_per_min() == 0 {
                    return None;
                }
                Some(bleed.rate_ul_per_min() as f64)
            }
            TreatKind::Splint => {
                let limb = zone.limb?;
                let limbs = self.limbs_of(target);
                let share = data.function_share.unwrap_or(0.0);
                let now = limbs.wound_function(limb);
                (!limbs.is_lost(limb) && now < share).then_some(now)
            }
            // A heal and a revive take no zone.
            TreatKind::Heal | TreatKind::Revive => None,
        }
    }

    /// The zone a treatment `data` goes on when its zone is left out and it is no item the
    /// rule looks for (a tourniquet by its kind): among the zones of `target` where it has
    /// work ([`Self::search`], [`Self::work_on`]), the one its kind ranks first
    /// ([`gamecraft_world::treatment::TreatRank`]: the most bleeding, the lowest function),
    /// the first of a tie in the order of the body's zones. A sentence when there is none.
    fn zone_left_out(&self, target: EntityId, data: &TreatmentData) -> Result<String, SimError> {
        let candidates = [Candidate {
            name: None,
            data: data.clone(),
        }];
        let found = self.search(target, &candidates, None);
        worst(&found, data.kind.ranks_by())
            .map(|f| f.zone.clone())
            .ok_or_else(|| SimError::BadInput(self.nothing_to_treat(target, data)))
    }

    /// The sentence of a zone left out where the treatment has nothing to do: what the kind
    /// needed and what the target has.
    fn nothing_to_treat(&self, target: EntityId, data: &TreatmentData) -> String {
        let kind = data.kind;
        let sites = data
            .sites()
            .iter()
            .map(|s| s.name())
            .collect::<Vec<_>>()
            .join(", ");
        let need = match kind {
            TreatKind::Tourniquet => {
                format!("no zone a {kind} goes on ({sites}) bleeds without one on already")
            }
            TreatKind::Dressing => {
                format!("no zone a {kind} goes on ({sites}) bleeds something a dressing can stop")
            }
            TreatKind::Splint => format!(
                "no limb a {kind} goes on ({sites}) works below the {:.2} it raises one to",
                data.function_share.unwrap_or(0.0)
            ),
            TreatKind::Heal | TreatKind::Revive => format!("a {kind} takes no zone"),
        };
        let wounds: Vec<String> = self
            .wounds(target)
            .map(|w| {
                let on = if w.tourniquet {
                    ", under a tourniquet"
                } else if w.dressed {
                    ", dressed"
                } else {
                    ""
                };
                format!("{} at {} mL/min{on}", w.zone, w.ml_per_min)
            })
            .collect();
        let have = if wounds.is_empty() {
            "no wound of it is recorded".to_owned()
        } else {
            format!("its wounds are {}", wounds.join(", "))
        };
        format!(
            "`treat.zone` is left out: entity {target} has nothing a {kind} can treat: {need}; {have}"
        )
    }

    /// What the zone `zone` of the character `target` bleeds now, in whole microlitres a
    /// minute; 0 for a zone that is not recorded.
    fn zone_rate(&self, target: EntityId, zone: &str) -> u64 {
        self.bleeds
            .get(&target)
            .and_then(|b| b.zone(zone))
            .map_or(0, ZoneBleed::rate_ul_per_min)
    }

    /// From what rate, millilitres a minute, a wound of the character `target` alone downs it
    /// within [`HEAVY_BLEED_DOWN_MIN`] minutes: its down share of its blood over that time.
    fn heavy_threshold(&self, target: EntityId) -> f64 {
        self.world
            .entity(target)
            .and_then(Entity::health)
            .map_or(0.0, |h| {
                h.bleed_down_share() * h.blood_volume_ml() / HEAVY_BLEED_DOWN_MIN
            })
    }

    /// What the treater carries that is a treatment, in slot order ([`World::contents`]:
    /// each container's slots in order): its entity, its `treatment` and what it is called
    /// (its prefab's id or its name).
    fn treatment_items(&self, treater: EntityId) -> Vec<(EntityId, &TreatmentData, &str)> {
        self.world
            .contents(treater)
            .into_iter()
            .filter_map(|id| {
                let entity = self.world.entity(id)?;
                let data = entity.treatment()?;
                let called = entity.prefab.as_deref().unwrap_or(entity.name.as_str());
                Some((id, data, called))
            })
            .collect()
    }

    /// What the treater carries, by name in slot order: each name once, as a sentence lists
    /// it.
    fn carried_names(&self, treater: EntityId) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for (_, _, called) in self.treatment_items(treater) {
            if !names.iter().any(|n| n == called) {
                names.push(called.to_owned());
            }
        }
        names
    }

    /// The rule's candidates among what the treater carries, in slot order: the items of the
    /// `kinds`.
    fn rule_candidates(&self, treater: EntityId, kinds: &[TreatKind]) -> Vec<Candidate> {
        self.treatment_items(treater)
            .into_iter()
            .filter(|(_, data, _)| kinds.contains(&data.kind))
            .map(|(_, data, called)| Candidate {
                name: Some(called.to_owned()),
                data: data.clone(),
            })
            .collect()
    }

    /// The one search of the rule ([`Self::default_treat`]): every (zone, candidate) where
    /// the candidate has work ([`Self::work_on`]), the zones of `target` in the order of
    /// its body ([`Entity::zones`]) and on each the candidates in the order given, which for
    /// what a treater carries is the slot order; the zone `zone` names, when it names one,
    /// is the only zone. What each ranks by is its kind's ([`TreatRank`]), so [`worst`] over
    /// the result ranks the zones, and on a tie the first in the body's order wins.
    fn search(&self, target: EntityId, candidates: &[Candidate], zone: Option<&str>) -> Vec<Found> {
        let mut found = Vec::new();
        for hit_zone in self
            .world
            .entity(target)
            .map(|e| e.zones())
            .unwrap_or_default()
        {
            if zone.is_some_and(|name| name != hit_zone.name) {
                continue;
            }
            for candidate in candidates {
                if let Some(rank) = self.work_on(target, &candidate.data, &hit_zone.name, &hit_zone)
                {
                    found.push(Found {
                        candidate: candidate.clone(),
                        zone: hit_zone.name.clone(),
                        rank,
                    });
                }
            }
        }
        found
    }

    /// The zone the item called `item` goes on when its zone is left out: `None` for a kind
    /// that takes no zone (a heal, a revive); else, among the zones where it has work, the
    /// one its kind ranks first, as [`Self::zone_left_out`] says. Refused as
    /// [`Self::carried_treatment`] is when the treater carries no such item.
    fn zone_of_item(
        &self,
        treater: EntityId,
        target: EntityId,
        item: &str,
    ) -> Result<Option<String>, SimError> {
        let (data, _) = self.carried_treatment(treater, item)?;
        if data.kind.ranks_by().is_none() {
            return Ok(None);
        }
        let candidates = [Candidate {
            name: Some(item.to_owned()),
            data: data.clone(),
        }];
        let found = self.search(target, &candidates, None);
        worst(&found, data.kind.ranks_by())
            .map(|f| Some(f.zone.clone()))
            .ok_or_else(|| SimError::BadInput(self.nothing_to_treat(target, &data)))
    }

    /// The item a treatment takes when neither `treat.item` nor `treat.kind` is named, over
    /// the items the treater carries and the zones of the target ([`Self::search`]; the zone
    /// named limits the zones): **the worst wound comes first**. The worst zone where a
    /// carried **tourniquet or dressing** has work, by what it bleeds now, is the zone
    /// treated: with a tourniquet when a carried one goes on it and it bleeds heavy
    /// ([`Bleeding::is_heavy`]), else with a dressing; where only a tourniquet has work
    /// there and the zone bleeds light, a dressing goes on the worst zone where one has
    /// work. So a trunk that gushes gets the dressing before a heavy limb gets the
    /// tourniquet, and the next press goes to the limb. Of the kind on its zone, the first
    /// item in slot order. Where nothing bleeds that a carried tourniquet or dressing can
    /// treat, **a splint goes on** instead (2026-12-31, [`Self::splint_left_out`]): on the
    /// limb that works worst below its share, a broken bone included. Refused, with the
    /// sentence that says which was wanted and why, when nothing carried has work.
    fn item_left_out(&self, treater: EntityId, treat: &Treat) -> Result<Picked, SimError> {
        let target = treat.target;
        let carried = self.treatment_items(treater);
        let names = self.carried_names(treater);
        let candidates =
            self.rule_candidates(treater, &[TreatKind::Tourniquet, TreatKind::Dressing]);
        let found = self.search(target, &candidates, treat.zone.as_deref());
        // The sentence: a dressing is wanted, and `judged` says of which zone and why.
        let refused = |judged: Option<(String, u64)>| {
            SimError::BadInput(self.no_item_of_kind(
                treater,
                target,
                TreatKind::Dressing,
                &carried,
                &names,
                judged.as_ref(),
            ))
        };
        // The worst zone where something carried has work; with none, the sentence speaks of
        // the zone named, else of the worst that bleeds.
        let Some(worst_zone) = worst(&found, Some(TreatRank::Bleeding)) else {
            // Nothing bleeds that a carried tourniquet or dressing treats (or the zone named
            // is not one they go on with work): a splint goes on the limb that works worst,
            // a broken bone included, as a splint exists for fractures (2026-12-31).
            if let Some(splint) = self.splint_left_out(treater, target, treat.zone.as_deref()) {
                return Ok(splint);
            }
            let judged = treat
                .zone
                .as_deref()
                .map(|zone| (zone.to_owned(), self.zone_rate(target, zone)))
                .or_else(|| self.worst_by_bleeding(target));
            return Err(refused(judged));
        };
        let zone = worst_zone.zone.as_str();
        // Of a kind, the first item in slot order with work on that zone.
        let on_zone = |kind: TreatKind| {
            found
                .iter()
                .find(|f| f.candidate.data.kind == kind && f.zone == zone)
        };
        let heavy = self
            .bleeds
            .get(&target)
            .is_some_and(|b| b.is_heavy(self.zone_rate(target, zone)));
        let chosen = if heavy {
            on_zone(TreatKind::Tourniquet)
        } else {
            None
        }
        .or_else(|| on_zone(TreatKind::Dressing))
        .or_else(|| worst_of_kind(&found, TreatKind::Dressing));
        chosen
            .and_then(Found::picked)
            .ok_or_else(|| refused(Some((zone.to_owned(), self.zone_rate(target, zone)))))
    }

    /// The splint a press with nothing named puts on where nothing bleeds that a carried
    /// tourniquet or dressing can treat ([`Self::item_left_out`], 2026-12-31): among the
    /// zones of `target` (the zone `zone` named, if any, limiting them) where a carried splint
    /// has work ([`Self::search`], [`Self::work_on`]: its limb works below the share it raises
    /// to and is not lost, a broken bone included, since the break costs the limb all its
    /// function), the one the kind ranks first ([`TreatRank::Function`]: the lowest function,
    /// the first of a tie in the order of the body's zones), and of the splints the first in
    /// slot order with work there. `None` where no carried splint has work.
    fn splint_left_out(
        &self,
        treater: EntityId,
        target: EntityId,
        zone: Option<&str>,
    ) -> Option<Picked> {
        let candidates = self.rule_candidates(treater, &[TreatKind::Splint]);
        let found = self.search(target, &candidates, zone);
        worst_of_kind(&found, TreatKind::Splint).and_then(Found::picked)
    }

    /// The item when `treat.kind` is named and `treat.item` is not: of that kind, the first
    /// in slot order with work on the zone the kind ranks first by what it mends
    /// ([`TreatRank`]: the most bleeding, the lowest function; the one named, when the zones
    /// were limited to it); a kind that takes no zone (a heal, a revive) takes the first of
    /// the kind carried. Refused as [`Self::item_left_out`] is when none has work.
    fn item_of_kind(
        &self,
        treater: EntityId,
        treat: &Treat,
        kind: TreatKind,
    ) -> Result<Picked, SimError> {
        let target = treat.target;
        let carried = self.treatment_items(treater);
        let names = self.carried_names(treater);
        let refused = || {
            SimError::BadInput(self.no_item_of_kind(treater, target, kind, &carried, &names, None))
        };
        // A kind that takes no zone (a heal, a revive): the first of the kind in slot order.
        if !kind.is_zonal() {
            return carried
                .iter()
                .find(|(_, data, _)| data.kind == kind)
                .map(|(_, _, called)| Picked {
                    item: (*called).to_owned(),
                    zone: None,
                })
                .ok_or_else(refused);
        }
        let candidates = self.rule_candidates(treater, &[kind]);
        let found = self.search(target, &candidates, treat.zone.as_deref());
        worst_of_kind(&found, kind)
            .and_then(Found::picked)
            .ok_or_else(refused)
    }

    /// The sentence of no item of the `kind` wanted among what `treater` carries (`carried`,
    /// in slot order, and their `names`): what it carries, and, for a kind the rule chose
    /// (`judged`: the zone it judged and what that bleeds), why it wanted that kind. A light
    /// bleeding with a tourniquet carried says `kind` forces one.
    fn no_item_of_kind(
        &self,
        treater: EntityId,
        target: EntityId,
        kind: TreatKind,
        carried: &[(EntityId, &TreatmentData, &str)],
        names: &[String],
        judged: Option<&(String, u64)>,
    ) -> String {
        // Whether something carried is of the kind (it then goes on no zone with work, or
        // the zone is not one it goes on): the sentence says so, and names what is carried.
        let of_the_kind = carried.iter().any(|(_, data, _)| data.kind == kind);
        let what = if names.is_empty() {
            "carries no treatment item at all; put one in a slot of a container it carries"
                .to_owned()
        } else if of_the_kind {
            format!(
                "carries a {kind}, but none that goes on a zone with work; it carries {}",
                names.join(", ")
            )
        } else {
            format!("carries no {kind}; it carries {}", names.join(", "))
        };
        let Some((zone, rate)) = judged else {
            let by_kind = if kind == TreatKind::Tourniquet {
                ", or give `treat.duration_s` for one without an item"
            } else {
                ""
            };
            return format!(
                "`treat.kind` is {kind} without `treat.item`: entity {treater} {what}{by_kind}"
            );
        };
        let threshold = self.heavy_threshold(target);
        let why = if *rate == 0 {
            format!("hit zone {zone} bleeds nothing now")
        } else {
            let how = if self.bleeds.get(&target).is_some_and(|b| b.is_heavy(*rate)) {
                "heavy"
            } else {
                "light"
            };
            format!(
                "hit zone {zone} bleeds {} mL/min, {how} (heavy is from {threshold} mL/min: what \
                 alone would down the body within {HEAVY_BLEED_DOWN_MIN} minutes)",
                *rate as f64 / 1000.0
            )
        };
        let forces = if kind == TreatKind::Dressing
            && carried
                .iter()
                .any(|(_, data, _)| data.kind == TreatKind::Tourniquet)
        {
            "; give `treat.kind` \"tourniquet\" to force one"
        } else {
            ""
        };
        format!(
            "`treat.item` is left out: a {kind} is wanted, since {why}, and entity {treater} {what}{forces}"
        )
    }

    /// What a treatment with its zone or its item left out comes to: both filled in by the
    /// rule (the module docs, *A zone or an item left out*), from one search
    /// ([`Self::search`]): an item the rule picks comes with its zone, and an item named
    /// gets its zone from the same search. Nothing else is checked. A sentence for what has
    /// no default: nothing the kind can treat, nothing of the kind carried. A form that is
    /// complete or refused comes back as it is.
    fn with_defaults(&self, treater: EntityId, treat: &Treat) -> Result<Treat, SimError> {
        let mut filled = treat.clone();
        // Whether the zone is the rule's to choose: it is left out, the treatment is not a
        // tourniquet to take off (that names its zone), and the target is a body to treat.
        let zone_to_choose = treat.zone.is_none()
            && !treat.remove
            && self
                .world
                .entity(treat.target)
                .is_some_and(|e| e.character().is_some() && e.health().is_some());
        match (&treat.item, &treat.kind, treat.duration_s, treat.remove) {
            // Neither an item nor a kind: the item and the zone by the rule.
            (None, None, None, false) => {
                let picked = self.item_left_out(treater, treat)?;
                filled.item = Some(picked.item);
                if zone_to_choose {
                    filled.zone = picked.zone;
                }
            }
            // A kind without its seconds: the carried item of the kind, and from now on the
            // item is the treatment (an item and a kind both is refused below, as ever).
            (None, Some(kind), None, false) => {
                let picked = self.item_of_kind(treater, treat, *kind)?;
                filled.item = Some(picked.item);
                filled.kind = None;
                if zone_to_choose {
                    filled.zone = picked.zone;
                }
            }
            // An item named and its zone left out: the zone by its kind's ranking.
            (Some(item), _, _, _) if zone_to_choose => {
                filled.zone = self.zone_of_item(treater, treat.target, item)?;
            }
            // A tourniquet by its kind with its seconds, and its zone left out: the zone by
            // its ranking.
            (None, Some(kind), Some(seconds), _) if zone_to_choose => {
                let data = self.by_kind(*kind, seconds)?;
                if data.kind.ranks_by().is_some() {
                    filled.zone = Some(self.zone_left_out(treat.target, &data)?);
                }
            }
            // Any other form is refused or read as it was, in [`Self::resolve_treat`].
            _ => {}
        }
        Ok(filled)
    }

    /// What `treat` comes to with its zone or its item left out: both filled in by the rule
    /// of the module docs (*A zone or an item left out*), as [`Self::treat`] reads it; a
    /// sentence for what has no default. Changes nothing: for an AI, a host or an answer that
    /// says what a press will do. A form that is complete or refused comes back as it is, and
    /// [`Self::check_treat`] says whether it runs.
    pub fn default_treat(&self, treater: EntityId, treat: &Treat) -> Result<Treat, SimError> {
        self.with_defaults(treater, treat)
    }

    /// Everything `treat` needs to be, checked against the running world: the application
    /// as it will be kept, done at the start of its tick. Every refusal names the field, the
    /// character or the zone.
    fn resolve_treat(
        &self,
        treater: EntityId,
        treat: &Treat,
        input: Option<&Input>,
    ) -> Result<Treatment, SimError> {
        let bad = |why: String| SimError::BadInput(why);
        match self.world.entity(treater) {
            None => return Err(SimError::NoEntity(treater)),
            Some(e) if e.character().is_none() => return Err(SimError::NotACharacter(treater)),
            Some(e) if e.is_down() => {
                return Err(bad(format!(
                    "`entity` names {treater}, which is down (its health is 0) and does \
                     nothing; a character that is down applies no treatment"
                )));
            }
            _ => {}
        }
        // A zone or an item left out comes from the rule first; what follows reads the rest
        // as it did (`treat` names the fields of the filled form).
        let filled = self.with_defaults(treater, treat)?;
        let treat = &filled;
        let (data, item) = match (&treat.item, &treat.kind, &treat.duration_s, treat.remove) {
            (Some(_), _, _, true) => {
                return Err(bad(
                    "`treat.remove` takes a tourniquet off and needs no item: leave \
                     `treat.item` out"
                        .to_owned(),
                ));
            }
            (Some(_), Some(_), _, _) | (Some(_), _, Some(_), _) => {
                return Err(bad(
                    "`treat` names an item (`treat.item`) and a kind with its seconds \
                     (`treat.kind`, `treat.duration_s`): give one of them, the item or the kind"
                        .to_owned(),
                ));
            }
            (Some(item), None, None, _) => self.carried_treatment(treater, item)?,
            (None, Some(kind), Some(seconds), _remove) => (self.by_kind(*kind, *seconds)?, None),
            (None, Some(_), None, _) => {
                return Err(bad(
                    "`treat.kind` is given without `treat.duration_s`, how long the \
                     application takes"
                        .to_owned(),
                ));
            }
            (None, None, Some(_), _) => {
                return Err(bad(
                    "`treat.duration_s` is given without `treat.kind`: say what is applied"
                        .to_owned(),
                ));
            }
            (None, None, None, true) => {
                return Err(bad(
                    "`treat.remove` takes a tourniquet off: give `treat.kind` as tourniquet, with \
                     `treat.duration_s`"
                        .to_owned(),
                ));
            }
            (None, None, None, false) => {
                return Err(bad(
                    "`treat` says neither an item (`treat.item`) nor a kind with its seconds \
                     (`treat.kind`, `treat.duration_s`)"
                        .to_owned(),
                ));
            }
        };
        self.check_treatment(treater, treat, data, item, input)
    }

    /// The data of a tourniquet by its kind in the game's `seconds`: the only kind without
    /// numbers, so the only one that needs no item. Any other kind is refused, naming the
    /// item.
    fn by_kind(&self, kind: TreatKind, seconds: f64) -> Result<TreatmentData, SimError> {
        let bad = |why: String| SimError::BadInput(why);
        if kind != TreatKind::Tourniquet {
            return Err(bad(format!(
                "`treat.kind` is {}: its numbers (how much it stops or raises, how fast it \
                 heals) are its item's; name the item the character carries with `treat.item`",
                kind.name()
            )));
        }
        if !seconds.is_finite() || !(0.0..=MAX_TREAT_S).contains(&seconds) {
            return Err(bad(format!(
                "`treat.duration_s` is {seconds}; it must be from 0 to {MAX_TREAT_S} seconds, how \
                 long the application takes"
            )));
        }
        Ok(TreatmentData {
            kind: TreatKind::Tourniquet,
            applies_to: Some(vec![TreatSite::Limb]),
            duration_s: seconds,
            stop_share: None,
            function_share: None,
            health_per_s: None,
            blood_ml_per_s: None,
            up_to: None,
            revive_health: None,
        })
    }

    /// The item called `name` (its prefab's id or its name) among what `treater` carries:
    /// its `treatment`, and the entity, with the item's id. Refused, naming `treat.item`,
    /// when the character carries no treatment item of that name (what it does carry is
    /// listed) or the entity of that name is no treatment.
    fn carried_treatment(
        &self,
        treater: EntityId,
        name: &str,
    ) -> Result<(TreatmentData, Option<EntityId>), SimError> {
        let bad = |why: String| SimError::BadInput(why);
        if self.world.entity(treater).is_none() {
            return Err(SimError::NoEntity(treater));
        }
        let carried = self.world.contents(treater);
        let mut treatments: Vec<String> = Vec::new();
        let mut found: Option<(EntityId, &TreatmentData)> = None;
        let mut same_name: Option<EntityId> = None;
        for id in &carried {
            let Some(entity) = self.world.entity(*id) else {
                continue;
            };
            let called = entity.prefab.as_deref().unwrap_or(entity.name.as_str());
            let Some(data) = entity.treatment() else {
                if called == name && same_name.is_none() {
                    same_name = Some(*id);
                }
                continue;
            };
            if !treatments.iter().any(|t| t == called) {
                treatments.push(called.to_owned());
            }
            if called == name && found.is_none() {
                found = Some((*id, data));
            }
        }
        let label = |e: &Entity| {
            e.prefab
                .as_deref()
                .unwrap_or(if e.name.is_empty() {
                    "unnamed"
                } else {
                    e.name.as_str()
                })
                .to_owned()
        };
        match found {
            Some((id, data)) => Ok((data.clone(), Some(id))),
            None => match same_name.and_then(|id| self.world.entity(id)) {
                Some(entity) => Err(bad(format!(
                    "`treat.item` is {name:?}: entity {} ({}), which entity {treater} carries, \
                     is no treatment item: it has no `treatment` component",
                    entity.id,
                    label(entity)
                ))),
                None if treatments.is_empty() => Err(bad(format!(
                    "`treat.item` is {name:?}: entity {treater} carries no treatment item at \
                     all; put one in a slot of a container it carries"
                ))),
                None => Err(bad(format!(
                    "`treat.item` is {name:?}: entity {treater} carries no treatment item \
                     called that; it carries {}",
                    treatments.join(", ")
                ))),
            },
        }
    }

    /// Whether the treatment may go on the target as asked, and the record of it: the target
    /// is a character that is up and has health, the zone is one of its zones and one the
    /// treatment goes on, with something for it to do there and nobody else treating it; the
    /// target is within the treater's reach; and the treater stands still with its hands free.
    fn check_treatment(
        &self,
        treater: EntityId,
        treat: &Treat,
        data: TreatmentData,
        item: Option<EntityId>,
        input: Option<&Input>,
    ) -> Result<Treatment, SimError> {
        let bad = |why: String| SimError::BadInput(why);
        let kind = data.kind;
        let remove = treat.remove;
        let Some(target) = self.world.entity(treat.target) else {
            return Err(SimError::NoEntity(treat.target));
        };
        if target.character().is_none() {
            return Err(bad(format!(
                "`treat.target` names entity {}, which has no `character` component, so it is \
                 no body to treat",
                treat.target
            )));
        }
        if kind == TreatKind::Revive {
            if !target.is_down() {
                return Err(bad(format!(
                    "`treat.target` names entity {}, which is not down (its health is {}): a \
                     revive brings back a character that is down and alive; a heal restores the \
                     health of one that is up",
                    treat.target,
                    target.health().map_or(0.0, |h| h.current)
                )));
            }
            if self.is_dead(treat.target) {
                return Err(bad(format!(
                    "`treat.target` names entity {}, which is down (its health is 0) and dead{}: \
                     nothing brings it back",
                    treat.target,
                    self.death_note(treat.target, true)
                )));
            }
        } else if target.is_down() && self.is_dead(treat.target) {
            let note = self.death_note(treat.target, false);
            return Err(bad(format!(
                "`treat.target` names entity {}, which is down (its health is 0){}: nothing can \
                 be applied to it any more",
                treat.target,
                if note.is_empty() {
                    String::new()
                } else {
                    format!(" and dead{note}")
                }
            )));
        }
        if target.health().is_none() {
            return Err(bad(format!(
                "`treat.target` names entity {}, which has no `health` component, so there is \
                 nothing a treatment can do for it",
                treat.target
            )));
        }
        let zones = target.zones();
        let zone = match (&treat.zone, kind.is_zonal()) {
            (None, true) if remove => {
                // A tourniquet comes off a zone that is named: the ones with one on are
                // listed. One put on has its zone chosen by the rule (`with_defaults`).
                let on: Vec<&str> = self.tourniquets(treat.target).collect();
                return Err(bad(if on.is_empty() {
                    format!(
                        "`treat.zone` is left out: entity {} has no tourniquet on, so there is \
                         nothing to take off",
                        treat.target
                    )
                } else {
                    format!(
                        "`treat.zone` is left out: say which zone's tourniquet to take off; \
                         entity {} has one on: {}",
                        treat.target,
                        on.join(", ")
                    )
                }));
            }
            (None, true) => {
                let names: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
                return Err(bad(format!(
                    "`treat.zone` is left out: a {kind} goes on one zone of the body; the zones \
                     of entity {} are {}",
                    treat.target,
                    names.join(", ")
                )));
            }
            (Some(zone), false) => {
                return Err(bad(format!(
                    "`treat.zone` is {zone:?}: a {kind} is for the whole body and takes no zone; \
                     leave it out"
                )));
            }
            (None, false) => None,
            (Some(zone), true) => Some((zone.as_str(), zones.iter().find(|z| z.name == *zone))),
        };
        if let Some((name, Some(zone))) = zone {
            self.check_zone(treater, treat, &data, name, zone)?;
        } else if let Some((name, None)) = zone {
            let names: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
            return Err(bad(format!(
                "`treat.zone` is {name:?}: entity {} has no hit zone of that name; its zones are {}",
                treat.target,
                names.join(", ")
            )));
        } else if self
            .treatments
            .iter()
            .any(|(who, t)| *who != treater && t.target == treat.target && t.data.kind == kind)
        {
            let other = self
                .treatments
                .iter()
                .find(|(who, t)| {
                    **who != treater && t.target == treat.target && t.data.kind == kind
                })
                .map_or(treat.target, |(who, _)| *who);
            return Err(bad(format!(
                "`treat.target` names entity {}: entity {other} is applying a {kind} to it \
                 already; wait for its `treated` or `treatment_dropped` event",
                treat.target
            )));
        }
        // Within reach: as the treater reaches for what it takes, from its eye to the body.
        if treater != treat.target
            && let (Some(from), Some(to)) =
                (self.world.entity(treater), self.world.entity(treat.target))
            && let Some((distance, reach)) = self.out_of_reach(from, to)
        {
            return Err(bad(format!(
                "`treat.target` names entity {}, {distance:.2} m from the eye of entity {treater}, \
                 which reaches {reach} m: come within reach to treat it",
                treat.target
            )));
        }
        // Standing still, hands free: on the input it has, or the one about to be stored.
        if let Some(busy) = self.busy(treater, input) {
            if busy == Busy::Drag {
                return Err(bad(format!(
                    "`entity` names {treater}, which drags a body that is down with both \
                     hands; let go first (body.release, or a press of grab)"
                )));
            }
            return Err(bad(format!(
                "`entity` names {treater}, whose input asks it to {}: a character stands \
                 still, with its hands free, to treat; stop that first",
                busy.name()
            )));
        }
        // An item is got out of the slot it is in first: the slot's `access_s`, in whole
        // ticks. Until it is out it must still be where it was found.
        let (found_in, access) = match item.and_then(|item| self.slot_of(item)) {
            Some((container, name, access_s)) => {
                (Some((container, name)), Treat::ticks_of(access_s))
            }
            None => (None, 0),
        };
        let out_at_tick = self.tick.saturating_add(access);
        let done_at_tick = out_at_tick.saturating_add(Treat::ticks_of(data.duration_s));
        let health_now = self
            .world
            .entity(treat.target)
            .and_then(Entity::health)
            .map(|h| h.current);
        Ok(Treatment {
            target: treat.target,
            zone: treat.zone.clone().unwrap_or_default(),
            data,
            started_tick: self.tick,
            out_at_tick,
            done_at_tick,
            item,
            found_in,
            remove,
            // A heal restores from the tick after the item is out of its slot.
            heal_base: health_now.map(|current| (current, out_at_tick)),
            heal_written: health_now,
        })
    }

    /// Where the item `id` sits, with what its slot takes to take one item out of: its
    /// container, the slot's name and the slot's `access_s`. `None` for an entity in no slot.
    fn slot_of(&self, id: EntityId) -> Option<(EntityId, String, f64)> {
        let inside = self.world.inside(id)?;
        let slot = self
            .world
            .entity(inside.container)?
            .container()?
            .slots
            .get(inside.slot)?;
        Some((inside.container, slot.name.clone(), slot.access_s))
    }

    /// Whether the treatment `data` may go on the zone `name` of the target of `treat`, as
    /// its sites, its kind and what is there say: the zone is one the treatment goes on; a
    /// tourniquet is not on it already (or is, to take off); a dressing has bleeding left to
    /// stop; a splint a limb below its share; and nobody else is treating that zone.
    fn check_zone(
        &self,
        treater: EntityId,
        treat: &Treat,
        data: &TreatmentData,
        name: &str,
        zone: &gamecraft_world::HitZone,
    ) -> Result<(), SimError> {
        let bad = |why: String| SimError::BadInput(why);
        let target = treat.target;
        let kind = data.kind;
        let sites = data.sites();
        if !sites.iter().any(|s| zone.takes(*s)) {
            let site = site_of(zone);
            let all: Vec<String> = self
                .world
                .entity(target)
                .map(|t| t.zones())
                .unwrap_or_default()
                .iter()
                .filter(|z| sites.iter().any(|s| z.takes(*s)))
                .map(|z| z.name.clone())
                .collect();
            let which = if all.is_empty() {
                "none of its zones is one".to_owned()
            } else {
                format!("its zones it goes on are {}", all.join(", "))
            };
            let how = match site {
                TreatSite::Limb => {
                    format!(
                        "a limb's zone (`limb: {:?}`)",
                        zone.limb.map_or("", |l| l.name())
                    )
                }
                TreatSite::Junctional => "a junction's (it has no `limb`)".to_owned(),
                TreatSite::Truncal => "truncal (it has no `limb`)".to_owned(),
            };
            return Err(bad(format!(
                "`treat.zone` is {name:?}: the {name} is {how}, and a {kind} goes on {} zones \
                 only; {which}",
                sites
                    .iter()
                    .map(|s| s.name())
                    .collect::<Vec<_>>()
                    .join(", "),
            )));
        }
        let record = self.bleeds.get(&target);
        let remove = treat.remove;
        let on_it = record.is_some_and(|b| b.is_tourniqueted(name));
        match kind {
            TreatKind::Tourniquet if remove => {
                if !on_it {
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: hit zone {name} of entity {target} has no \
                         tourniquet on; there is nothing to take off"
                    )));
                }
            }
            TreatKind::Tourniquet => {
                if on_it {
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: hit zone {name} of entity {target} has a \
                         tourniquet on already"
                    )));
                }
                if !record.is_none_or(|b| b.has_room_for(name)) {
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: the record of what entity {target} bled keeps \
                         at most {} zones and has them all, so hit zone {name} cannot be marked",
                        MAX_ZONES
                    )));
                }
            }
            TreatKind::Dressing => {
                let open = record
                    .and_then(|b| b.zone(name))
                    .map_or(0, |z| z.open_ul_per_min());
                if open == 0 {
                    let why = if record.and_then(|b| b.zone(name)).is_none() {
                        "no wound of it bleeds"
                    } else {
                        "its wounds bleed nothing a dressing can stop: all they bleed is \
                         stopped already"
                    };
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: there is nothing to dress on hit zone {name} \
                         of entity {target}: {why}"
                    )));
                }
            }
            TreatKind::Splint => {
                let Some(limb) = zone.limb else {
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: the {name} has no `limb` to splint"
                    )));
                };
                let limbs = self.limbs_of(target);
                // A limb lost to ischaemia is gone for good: nothing splints it.
                if limbs.is_lost(limb) {
                    let lost_after_s = self
                        .world
                        .entity(target)
                        .and_then(Entity::hit_zones)
                        .and_then(|h| h.zones.iter().find(|z| z.name == name))
                        .and_then(|z| z.ischaemia.as_ref())
                        .map_or(0.0, |block| block.lost_after_s);
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: the {} of entity {target} is lost: it was \
                         without blood under a tourniquet for as long as hit zone {name} says a \
                         limb may be ({lost_after_s} s), and nothing splints it any more",
                        limb.name()
                    )));
                }
                // What its wounds leave it, before what a tourniquet on it takes: a splint
                // mends none of that.
                let now = limbs.wound_function(limb);
                let share = data.function_share.unwrap_or(0.0);
                if now >= share {
                    let taken = limbs.ischaemia_share(limb);
                    let note = if taken < 1.0 {
                        format!(
                            " (it works at {} with the tourniquet on it: take that off \
                             first)",
                            taken * now
                        )
                    } else {
                        String::new()
                    };
                    return Err(bad(format!(
                        "`treat.zone` is {name:?}: the {} of entity {target} works at {now:.2} \
                         by its wounds{note}, at or above the {share:.2} this splint raises it \
                         to; there is nothing to splint",
                        limb.name()
                    )));
                }
            }
            // Never reached: a heal and a revive are for the whole body.
            TreatKind::Heal | TreatKind::Revive => {}
        }
        if let Some((other, done_at_tick)) = self
            .treatments
            .iter()
            .filter(|(who, _)| **who != treater)
            .find(|(_, t)| t.target == target && t.zone == name)
            .map(|(who, t)| (*who, t.done_at_tick))
        {
            return Err(bad(format!(
                "`treat.zone` is {name:?}: entity {other} is applying a {} to hit zone {name} of \
                 entity {target} already, done at tick {done_at_tick}; wait for its `treated` or \
                 `treatment_interrupted` or `treatment_dropped` event",
                self.treatments
                    .get(&other)
                    .map_or(kind, |t| t.data.kind)
                    .name()
            )));
        }
        Ok(())
    }

    /// How far the eye of `from` is from the nearest point of `to`'s body, with how far `from`
    /// reaches: `Some` when that is out of reach (a distance that is not a number too).
    fn out_of_reach(&self, from: &Entity, to: &Entity) -> Option<(f64, f64)> {
        let distance = self.reach_distance(from, to);
        let reach = World::reach_m_of(from);
        (distance.is_nan() || distance > reach).then_some((distance, reach))
    }

    /// The distance from the eye of `from` to the nearest point of the body of `to`: of a body
    /// that stands, as [`World::reach_distance_m`] measures it; of one that lies (down on the
    /// ground, or prone by will) the nearest point of where it lies, along its whole length,
    /// and never farther than the body standing at its feet was (2026-12-28); of one in a
    /// seat, the nearest point of its seated capsule, where it slumps (2026-12-28: until then
    /// a body down in a seat was reached where it lay on its side, through the wall of the
    /// car). A treater that lies itself reaches from where its eye is
    /// ([`crate::Posture::body_eye`]).
    pub(crate) fn reach_distance(&self, from: &Entity, to: &Entity) -> f64 {
        let Some(character) = to.character() else {
            return World::reach_distance_m(from, to);
        };
        let posture = self.posture_or_default(to.id);
        let place = crate::seats::place_of(&self.world, &self.bodies, to.id);
        let down = place.is_down();
        // Of a body that fell (a `collapse` block that laid it in its box), the nearest point
        // of the box it lies in, as before, whatever says it is down.
        if posture.laid.is_some() {
            let standing_eye = from.character().map_or([f64::NAN; 3], |medic| {
                [
                    from.position[0],
                    from.position[1] + medic.eye_height_m,
                    from.position[2],
                ]
            });
            let eye = self.treater_eye(from).unwrap_or(standing_eye);
            return crate::collapse::reach_to(&posture, to.position, eye).unwrap_or(f64::NAN);
        }
        // A body that stands on foot: the upright extent at its feet, as before, to the bit.
        let seated = matches!(place, crate::seats::BodyPlace::Seated(_));
        if !down && !seated && posture.reach(character) <= 0.0 {
            return World::reach_distance_m(from, to);
        }
        let Some(eye) = self.treater_eye(from) else {
            return World::reach_distance_m(from, to);
        };
        // Down without a box, prone by will, or in a seat: the nearest point of its capsule as
        // it is met there, along its whole length.
        let far = capsule_distance(
            posture.body_capsule(to.position, to.rotation_y_deg, character, place),
            Some(eye),
        );
        // Never farther than the body standing at its feet was (`World::reach_distance_m`):
        // a body that lies is lower than one that stands, and the length it adds is what
        // counts, not a shorter reach.
        let standing = World::reach_distance_m(from, to);
        if !far.is_finite() {
            f64::NAN
        } else if standing.is_finite() {
            far.min(standing)
        } else {
            far
        }
    }

    /// The eye the treater `from` reaches from: over its feet as it stands, and where its head
    /// is when it lies ([`crate::Posture::body_eye`]); in a seat, the eye the seat gives it,
    /// lower while it slumps. `None` for what is no character.
    fn treater_eye(&self, from: &Entity) -> Option<[f64; 3]> {
        let medic = from.character()?;
        let posture = self.posture_or_default(from.id);
        let place = crate::seats::place_of(&self.world, &self.bodies, from.id);
        Some(if let crate::seats::BodyPlace::Seated(_) = place {
            posture.body_eye(from.position, from.rotation_y_deg, medic, place)
        } else if from.is_down() || posture.reach(medic) > 0.0 {
            posture.body_eye(from.position, from.rotation_y_deg, medic, place)
        } else {
            [
                from.position[0],
                from.position[1] + medic.eye_height_m,
                from.position[2],
            ]
        })
    }

    /// What the character `id`'s stored input asks that keeps it from treating, if it does:
    /// it moves, jumps or vaults, is in the air, or fires.
    fn busy_with(&self, id: EntityId) -> Option<Busy> {
        self.busy(id, self.inputs.get(&id))
    }

    /// As [`Sim::busy_with`], for the input `input` given (`None`: it has none, and stands
    /// still).
    fn busy(&self, id: EntityId, input: Option<&Input>) -> Option<Busy> {
        if self.dragging.contains_key(&id) {
            return Some(Busy::Drag);
        }
        let input: &Input = input?;
        if input.forward != 0.0 || input.right != 0.0 {
            Some(Busy::Move)
        } else if input.jump {
            Some(Busy::Jump)
        } else if input.vault {
            Some(Busy::Vault)
        } else if self.bodies.get(&id).is_some_and(|b| !b.grounded) {
            Some(Busy::Air)
        } else if input.fire {
            Some(Busy::Fire)
        } else {
            None
        }
    }

    /// A heal that gives blood back starts from the tick `first`: the down tick of what it
    /// bleeds counts at the rate that remains after it, and the slot follows. What it gives
    /// back ends with [`Sim::end_heal`].
    fn begin_heal(&mut self, treatment: &Treatment, first: u64) {
        let heal = heal_ul_per_min(&treatment.data);
        if heal == 0 {
            return;
        }
        if let Some(record) = self.bleeds.get_mut(&treatment.target) {
            record.set_heal(heal, first);
        }
        self.recheck_bleed_slot(treatment.target);
    }

    /// What the heal `treatment` gave back stops before the tick `first`: the down tick
    /// counts at the whole rate from what is lost by then, and the slot follows. Nothing for
    /// a treatment that is no heal or gives no blood back.
    fn end_heal(&mut self, treatment: &Treatment, first: u64) {
        if treatment.data.kind != TreatKind::Heal || heal_ul_per_min(&treatment.data) == 0 {
            return;
        }
        if let Some(record) = self.bleeds.get_mut(&treatment.target) {
            record.set_heal(0, first);
        }
        self.recheck_bleed_slot(treatment.target);
    }

    /// The applications that cannot be finished any more, dropped with a `treatment_dropped`
    /// event each, in id order of the treater: the treater went down (`down`), either of them
    /// left the running world (`removed`; a target that lost its health too), either died
    /// (`dead`; [`crate::incapacitation`]), or the item is gone from the slot it was found in
    /// while the treater was still getting it out (`item`; [`Sim::item_gone`]). A treated
    /// character that goes down and stays alive keeps what is being applied to it. Run at the
    /// end of a take-over and of every tick, and before a tick's applications are finished, so
    /// nothing is applied by or to a character that cannot. Nothing while nobody treats.
    pub(crate) fn drop_broken_treatments(&mut self, next_tick: u64) -> Vec<EventKind> {
        let mut events = Vec::new();
        if self.treatments.is_empty() {
            return events;
        }
        let ended: Vec<(EntityId, DropReason)> = self
            .treatments
            .iter()
            .filter_map(|(treater, t)| {
                self.ended(treater, false)
                    .or_else(|| self.ended(&t.target, true))
                    .or_else(|| {
                        self.item_gone(*treater, t, next_tick)
                            .then_some(DropReason::Item)
                    })
                    .map(|reason| (*treater, reason))
            })
            .collect();
        for (treater, reason) in ended {
            if let Some(t) = self.treatments.remove(&treater) {
                self.end_heal(&t, next_tick);
                events.push(EventKind::TreatmentDropped {
                    who: treater,
                    target: t.target,
                    zone: t.zone,
                    kind: t.data.kind,
                    remove: t.remove,
                    reason,
                });
            }
        }
        events
    }

    /// Whether the application of `treater` lost its item before the treater got it out of its
    /// slot: the tick whose start is `next_tick` is still the access part, and the item is no
    /// longer where it was found, within what the treater carries. From the tick the item is
    /// out nothing is lost any more: the application goes on, whatever the document does with
    /// the item.
    fn item_gone(&self, treater: EntityId, treatment: &Treatment, next_tick: u64) -> bool {
        if next_tick > treatment.out_at_tick {
            return false;
        }
        let Some(item) = treatment.item else {
            return false;
        };
        let Some((container, slot)) = &treatment.found_in else {
            return false;
        };
        let Some(inside) = self.world.inside(item) else {
            return true;
        };
        inside.container != *container
            || !self
                .world
                .entity(*container)
                .and_then(Entity::container)
                .and_then(|c| c.slots.get(inside.slot))
                .is_some_and(|s| s.name == *slot)
            || !self.world.contents(treater).contains(&item)
    }

    /// Why the character `id` can no longer give a treatment (or, with `as_target`, take
    /// one): it is no character of the running world any more, it is down (a treater; a
    /// target that is down and alive takes one still, [`crate::incapacitation`]), it died, or
    /// it is a target that has no health any more; `None` while it can.
    fn ended(&self, id: &EntityId, as_target: bool) -> Option<DropReason> {
        let Some(entity) = self
            .world
            .entity(*id)
            .filter(|_| self.bodies.contains_key(id))
        else {
            return Some(DropReason::Removed);
        };
        // One that was down and alive and died (its death is kept): it died while it was
        // down. A world without the block is as it always was: a character that is down is
        // dropped as `down`, treater or target.
        if self
            .downs
            .get(id)
            .is_some_and(crate::incapacity::Downed::is_dead)
        {
            return Some(DropReason::Dead);
        }
        if entity.is_down() && !(as_target && self.down_alive(*id)) {
            return Some(DropReason::Down);
        }
        if as_target && entity.health().is_none() {
            return Some(DropReason::Removed);
        }
        None
    }

    /// The applications done at the start of tick `tick`, applied in id order of the treater
    /// with a `treated` event each: their treater and target are up, as
    /// [`Sim::drop_broken_treatments`] ran first. A heal acts first, at the start of every
    /// tick from the one after its item is out to its last, and is done early when there is
    /// nothing left to restore, from the tick the item is out.
    pub(crate) fn finish_treatments(&mut self, tick: u64) -> Vec<EventKind> {
        let mut events = Vec::new();
        if self.treatments.is_empty() {
            return events;
        }
        let acting: Vec<EntityId> = self
            .treatments
            .iter()
            .filter(|(_, t)| t.data.kind == TreatKind::Heal && t.out_at_tick < tick)
            .map(|(treater, _)| *treater)
            .collect();
        for treater in acting {
            self.heal_a_tick(treater, tick);
        }
        let due: Vec<EntityId> = self
            .treatments
            .iter()
            .filter(|(_, t)| {
                t.done_at_tick <= tick || (t.out_at_tick <= tick && self.heal_is_spent(t))
            })
            .map(|(treater, _)| *treater)
            .collect();
        // The characters a release of a limb brought down, or finished, in this tick's
        // applications: what was still being applied to them is dropped below.
        let mut felled: Vec<EntityId> = Vec::new();
        for treater in due {
            let Some(treatment) = self.treatments.remove(&treater) else {
                continue;
            };
            let target = treatment.target;
            // One the release of a limb brought down earlier in this tick is treated no
            // further, as one that went down between two ticks is not
            // ([`Sim::drop_broken_treatments`]); one down and alive keeps what is applied to it.
            if felled.contains(&target)
                && let Some(reason) = self.ended(&target, true)
            {
                self.end_heal(&treatment, tick);
                events.push(EventKind::TreatmentDropped {
                    who: treater,
                    target,
                    zone: treatment.zone,
                    kind: treatment.data.kind,
                    remove: treatment.remove,
                    reason,
                });
                continue;
            }
            let kind = treatment.data.kind;
            let mut revived: Option<EventKind> = None;
            let mut reperfusion: Vec<EventKind> = Vec::new();
            let down_at_tick = match kind {
                TreatKind::Tourniquet if treatment.remove => {
                    let down_at_tick = self.untourniquet(target, &treatment.zone, tick);
                    // The blood is back: what that costs the body is taken in this tick
                    // ([`crate::ischaemia`], *Reperfusion*), after the `treated` is said.
                    reperfusion = self.reperfuse(treater, target, &treatment.zone, tick);
                    if reperfusion
                        .iter()
                        .any(|e| matches!(e, EventKind::Down { .. } | EventKind::Died { .. }))
                    {
                        felled.push(target);
                    }
                    down_at_tick
                }
                TreatKind::Tourniquet => self.tourniquet(target, &treatment.zone, tick),
                TreatKind::Dressing => {
                    self.dressing(target, &treatment.zone, &treatment.data, tick)
                }
                TreatKind::Splint => self.splint(target, &treatment.zone, &treatment.data),
                TreatKind::Heal => {
                    self.end_heal(&treatment, tick);
                    self.recheck_bleed_slot_from(target, tick.saturating_add(1))
                }
                TreatKind::Revive => {
                    // Up again from this tick; its bleeding counts again from what was lost,
                    // and can down it again from the next tick.
                    revived = self.revive(target, treater, &treatment.data, tick);
                    self.recheck_bleed_slot_from(target, tick.saturating_add(1))
                }
            };
            if kind != TreatKind::Revive {
                // What it does to the clock of a character down and alive.
                self.treated_downed(target, kind, treatment.remove, tick);
            }
            if let Some(item) = treatment.item {
                self.use_up(item);
            }
            events.push(EventKind::Treated {
                who: treater,
                target,
                zone: treatment.zone,
                kind,
                down_at_tick,
                remove: treatment.remove,
            });
            events.extend(reperfusion);
            events.extend(revived);
        }
        events
    }

    /// One tick of the heal `treater` applies, at the start of tick `tick`: a tick's worth of
    /// health by a closed form from where the heal started (so the cap is reached on the tick
    /// the numbers say, whatever they are), up to the share of its `max` the heal names and
    /// never beyond it, and never lowering what another change left; and a tick's worth of
    /// the blood it bled, never beyond what it lost. When anything else moved the health since
    /// the tick before (a round, a command), the heal restores from what there is now.
    fn heal_a_tick(&mut self, treater: EntityId, tick: u64) {
        let Some(treatment) = self.treatments.get(&treater) else {
            return;
        };
        if treatment.data.kind != TreatKind::Heal {
            return;
        }
        let target = treatment.target;
        let up_to = treatment.data.up_to();
        // A character that is down and alive is given blood, not health: it stays down until
        // it is revived ([`crate::incapacitation`]).
        if let Some(per_s) = treatment.data.health_per_s
            && per_s > 0.0
            && !self.down_alive(target)
            && let Some(entity) = self.world.entity_mut(target)
            && let Some(health) = entity.health_mut()
            && health.max.is_finite()
            && health.max > 0.0
        {
            let (base, base_tick) = treatment.heal_base.unwrap_or((health.current, tick));
            let moved = treatment.heal_written.is_some_and(|w| w != health.current);
            let (base, base_tick) = if moved {
                (health.current, tick.saturating_sub(1))
            } else {
                (base, base_tick)
            };
            let cap = (up_to * health.max).min(health.max);
            let gone = tick.saturating_sub(base_tick);
            let value = (base + per_s * gone as f64 / f64::from(TICK_HZ)).min(cap);
            let now = if value > health.current {
                health.current = value;
                value
            } else {
                health.current
            };
            let Some(treatment) = self.treatments.get_mut(&treater) else {
                return;
            };
            treatment.heal_base = Some((base, base_tick));
            treatment.heal_written = Some(now);
        }
        let Some(treatment) = self.treatments.get(&treater) else {
            return;
        };
        let restore = heal_ul_per_min(&treatment.data);
        if restore > 0
            && let Some(record) = self.bleeds.get_mut(&target)
        {
            record.restore(restore, tick);
        }
    }

    /// Whether a heal in progress has nothing left to restore: the health is at its cap (or
    /// the heal restores no health), and no blood is left to give back (or it gives none).
    fn heal_is_spent(&self, treatment: &Treatment) -> bool {
        if treatment.data.kind != TreatKind::Heal {
            return false;
        }
        let health_done = self.down_alive(treatment.target)
            || treatment.data.health_per_s.is_none_or(|per_s| per_s <= 0.0)
            || self
                .world
                .entity(treatment.target)
                .and_then(Entity::health)
                .is_none_or(|h| h.current >= treatment.data.up_to() * h.max);
        let blood_done = heal_ul_per_min(&treatment.data) == 0
            || self
                .bleeds
                .get(&treatment.target)
                .is_none_or(|b| b.credit() == 0);
        health_done && blood_done
    }

    /// A tourniquet goes on `zone` of `target` in the tick `tick` ([`bleed`],
    /// [`Bleeding::tourniquet`]): the zone's rate leaves the character's, its loss stays and
    /// it is marked. What the slot says after: the tick the character will go down in, `None`
    /// when no clock counts any more.
    fn tourniquet(&mut self, target: EntityId, zone: &str, tick: u64) -> Option<u64> {
        let Some(health) = self.world.entity(target).and_then(Entity::health).cloned() else {
            return self.pending_downs.get(&target).map(|p| p.at_tick);
        };
        let bleeding = self
            .bleeds
            .entry(target)
            .or_insert_with(|| Bleeding::of(&health));
        bleeding.tourniquet(zone, tick);
        self.recheck_bleed_slot_from(target, tick.saturating_add(1))
    }

    /// A tourniquet comes off `zone` of `target` in the tick `tick`
    /// ([`Bleeding::untourniquet`]): the zone's wounds bleed again, less what a dressing on
    /// them stops, and the mark goes. The slot follows.
    fn untourniquet(&mut self, target: EntityId, zone: &str, tick: u64) -> Option<u64> {
        if let Some(bleeding) = self.bleeds.get_mut(&target) {
            bleeding.untourniquet(zone, tick);
        }
        self.recheck_bleed_slot_from(target, tick.saturating_add(1))
    }

    /// A dressing goes on `zone` of `target` in the tick `tick` ([`Bleeding::dress`]): it
    /// stops its share of what the zone's wounds bleed. The slot follows.
    fn dressing(
        &mut self,
        target: EntityId,
        zone: &str,
        data: &TreatmentData,
        tick: u64,
    ) -> Option<u64> {
        if let Some(bleeding) = self.bleeds.get_mut(&target) {
            bleeding.dress(zone, data.stop_share.unwrap_or(0.0), tick);
        }
        self.recheck_bleed_slot_from(target, tick.saturating_add(1))
    }

    /// A splint goes on the limb of `zone` of `target` ([`crate::zones::Limbs::splint`]): its
    /// function is raised to the share.
    fn splint(&mut self, target: EntityId, zone: &str, data: &TreatmentData) -> Option<u64> {
        let limb = self
            .world
            .entity(target)
            .and_then(|e| e.zones().into_iter().find(|z| z.name == zone))
            .and_then(|z| z.limb);
        if let Some(limb) = limb
            && let Some(body) = self.bodies.get_mut(&target)
        {
            body.limbs.splint(limb, data.function_share.unwrap_or(0.0));
        }
        self.pending_downs.get(&target).map(|p| p.at_tick)
    }

    /// One unit of the item `item` is used up: its count goes down by one, and an item that
    /// was the last unit leaves the world (and the slot it was in).
    fn use_up(&mut self, item: EntityId) {
        let last = self
            .world
            .entity_mut(item)
            .and_then(Entity::item_mut)
            .is_some_and(|i| i.count <= 1);
        if last {
            self.world.remove_entity(item);
        } else if let Some(i) = self.world.entity_mut(item).and_then(Entity::item_mut) {
            i.count -= 1;
        }
    }

    /// The slot of a bleeding is computed again at the rate the loss grows at now, as a new
    /// wound computes it: the slot that counted the bleeding is replaced, or made when there
    /// was none (a tourniquet taken off or a heal that ended brings a bleeding back), and it
    /// goes when nothing grows any more; a slot a zone's clock holds is not touched. What the
    /// slot says after: the tick the character will go down in, `None` when no clock counts
    /// any more.
    pub(crate) fn recheck_bleed_slot(&mut self, target: EntityId) -> Option<u64> {
        let not_before = self.tick.saturating_add(1);
        self.recheck_bleed_slot_from(target, not_before)
    }

    /// As [`Sim::recheck_bleed_slot`], with the slot never before the tick `not_before`: the
    /// next a clock can fire in (a loss that is at the share already downs at the next tick,
    /// also when the line that reaches it ran in the past: a character revived after losing
    /// more than its share).
    fn recheck_bleed_slot_from(&mut self, target: EntityId, not_before: u64) -> Option<u64> {
        // A character that is down has no clock to down it: it is down (one down and alive
        // is revived, or dies, by its own clock; a revived one gets its slot back here).
        if self
            .world
            .entity(target)
            .and_then(Entity::health)
            .is_some_and(|h| h.is_down())
        {
            self.pending_downs.remove(&target);
            return None;
        }
        let before = self.pending_downs.get(&target).cloned();
        if let Some(slot) = &before
            && slot.cause != Cause::Bleed
        {
            return Some(slot.at_tick);
        }
        let Some(bleeding) = self.bleeds.get(&target) else {
            self.pending_downs.remove(&target);
            return None;
        };
        if bleeding.net_ul_per_min() == 0 {
            self.pending_downs.remove(&target);
        } else {
            // The zone that bled most names the `down`, and its shooter is the `who`; a zone
            // that never bled (a tourniquet on a sound limb) names nobody.
            let top = bleeding.top();
            let zone = bleeding.first_bleeding_zone().or(top);
            let shooter = top
                .and_then(|z| z.shooter)
                .or_else(|| zone.and_then(|z| z.shooter))
                .or_else(|| before.as_ref().map(|s| s.shooter))
                .unwrap_or(EntityId(0));
            self.pending_downs.insert(
                target,
                PendingDown {
                    at_tick: bleeding.down_tick().max(not_before),
                    zone: top.map_or_else(String::new, |z| z.name.clone()),
                    shooter,
                    cause: Cause::Bleed,
                },
            );
        }
        self.pending_downs.get(&target).map(|p| p.at_tick)
    }

    /// The applications interrupted in the tick `tick` by what the treater did or what was
    /// done to it: it asked to move, jump or vault, or is in the air (`moved`); it fired
    /// (`fired`); a round hit it or a fall hurt it, among `hurt` (`hit`); or the treated
    /// character got out of its reach (`reach`). Each ends with a `treatment_interrupted`
    /// event and nothing is applied; the progress is lost. Run at the end of the tick, after
    /// the drops. Nothing while nobody treats.
    pub(crate) fn interrupt_treatments(&mut self, tick: u64, hurt: &[EntityId]) -> Vec<EventKind> {
        let mut events = Vec::new();
        if self.treatments.is_empty() {
            return events;
        }
        let broken: Vec<(EntityId, InterruptReason)> = self
            .treatments
            .iter()
            .filter_map(|(treater, t)| {
                self.interrupt_reason(*treater, t, hurt)
                    .map(|reason| (*treater, reason))
            })
            .collect();
        for (treater, reason) in broken {
            if let Some(t) = self.treatments.remove(&treater) {
                self.end_heal(&t, tick);
                events.push(EventKind::TreatmentInterrupted {
                    who: treater,
                    target: t.target,
                    zone: t.zone,
                    kind: t.data.kind,
                    remove: t.remove,
                    reason,
                });
            }
        }
        events
    }

    /// The application `who` gives ends because it took a seat or left one, a move: the
    /// treatment is dropped with the reason `moved`, as an input that moves ends it. Its
    /// event, when there was one.
    pub(crate) fn interrupt_for_a_seat(&mut self, who: EntityId, tick: u64) -> Option<EventKind> {
        let t = self.treatments.remove(&who)?;
        self.end_heal(&t, tick);
        Some(EventKind::TreatmentInterrupted {
            who,
            target: t.target,
            zone: t.zone,
            kind: t.data.kind,
            remove: t.remove,
            reason: InterruptReason::Moved,
        })
    }

    /// Why the application of `treater` ends in this tick, if it does.
    fn interrupt_reason(
        &self,
        treater: EntityId,
        treatment: &Treatment,
        hurt: &[EntityId],
    ) -> Option<InterruptReason> {
        if hurt.contains(&treater) {
            return Some(InterruptReason::Hit);
        }
        if treater != treatment.target
            && let (Some(from), Some(to)) = (
                self.world.entity(treater),
                self.world.entity(treatment.target),
            )
            && self.out_of_reach(from, to).is_some()
        {
            return Some(InterruptReason::Reach);
        }
        match self.busy_with(treater) {
            Some(busy) if busy.goes() => Some(InterruptReason::Moved),
            Some(Busy::Fire) => Some(InterruptReason::Fired),
            _ => None,
        }
    }
}
