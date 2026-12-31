//! What a round does in a body that has hit zones (`gamecraft_world::body`,
//! `docs/design/ballistics.md`, *Bodies*): which zone it enters, what a plate over the zone does
//! to it, how far it goes through tissue and what each zone it passes costs the character. A
//! character without a `hit_zones` or a `plates` component never comes here: it is hit as one
//! volume, as every character was before.
//!
//! - **The body's frame.** The capsule a shot is tested against first
//!   ([`crate::Posture::capsule`]: feet to head however it stands, leans or lies) is the body.
//!   Along its axis, from the sole to the crown, the zones are the bands their `from` and `to`
//!   say, each a capsule `radius` wide (shares of the body's) beside the axis at `offset`; a
//!   band shorter than its width is a sphere at its middle. Where the body is too short or too
//!   thin for a zone (a deep crouch), its radius shrinks to what the capsule holds, so no zone
//!   leaves it.
//! - **Zones and tissue.** The round must meet a zone's own shape: the capsule's outline alone
//!   (over a shoulder, beside the head, between the legs) is not a hit and the round goes on. In
//!   the first zone it enters it goes straight on, losing energy in proportion to its path
//!   (`launcher.tissue_depth_m`: its own depth in tissue), and stops where the path adds up to
//!   that depth. A round without a depth stops in the first zone it enters. Within the
//!   stretch it has ahead in a zone it meets what lies there ([`within`]): a plate's shell it
//!   enters from outside (a side plate over the abdomen is met where the round crosses the
//!   abdomen's outline on its way out of the arm that hangs over it) or a zone it enters there
//!   and leaves before the one it is in (a small zone inside the thorax). The zone it was in
//!   is paid for up to that point and the surface is looked for from there, as from outside;
//!   where it leaves the inner zone, the zone it interrupted is entered again if its capsule
//!   still holds that point. One that leaves a zone meets the next along its way (through an
//!   arm into the thorax), is entered where it leaves it in a zone that already holds that
//!   point (the arms hang over the trunk's zones: a round from the side leaves an arm inside
//!   the abdomen), or leaves the body, and flies on: a `penetrate` event per stretch passed,
//!   and the body takes its damage all the same. It is in one zone at a time, always the one it
//!   leaves first of the zones that hold the point it is at ([`leaves_first`]), so every
//!   stretch of its way is paid for once.
//!   After tissue a round tumbles, as after a wall ([`crate::penetrate`]).
//! - **A round that breaks up** (`launcher.fragmentation`, 2026-12-01). A round that enters
//!   the body faster than `none_below_mps` breaks after `after_depth_m` of tissue in it, by
//!   a draw whose chance rises linearly with the speed it entered at, to 1 at
//!   `reliable_above_mps`; at most once in its flight. From where it breaks, its base
//!   becomes `fragments` fragments, each turned by a seeded cone that reaches `spread_m` wide
//!   at the end of `fragment_depth_m` and walked through the zones it meets for that far
//!   ([`walk_fragment`]), with `(1 - point_share) / fragments` of the energy each, by the
//!   round's rule: each zone takes the share of its path of the depth the fragment has left,
//!   all of it where its depth runs out. They stay in the body and meet no plate; what a
//!   fragment still has where its way ends outside a zone is carried out of the body's zones,
//!   and is said on the event (`exit_j`), so nothing of it is lost. The point goes on from
//!   there as the round, with `point_share` of the energy and the depth it had left. A
//!   `fragment` event says where.
//! - **Plates.** A plate is a shell of its material over a zone, on the sides it faces and
//!   over the band of the zone's own length it covers (`from`, `to`: a helmet whose front
//!   starts at the brow leaves the face open; plates may share a zone, a helmet and a visor).
//!   The round
//!   meets it first, at the surface it would meet the zone, and the material's rule says stop
//!   (a `hit` with `plate`, and the body takes [`BLUNT_SHARE`] of the damage), through (a
//!   `penetrate`, deflected, then the zone with what is left) or ricochet (the material's
//!   `ricochet_deg`, a `ricochet` event). A round without a `diameter_mm` stops at any plate.
//!   Where the plate does not cover, the round meets the zone as if it wore nothing. A plate
//!   takes its thickness off the zone under it, the thickest one over a zone sets by how much,
//!   so armour never makes the body larger than its capsule. A plate whose material declares
//!   `wear` keeps what its hits cost it, as state of the simulation ([`crate::wear`]): a
//!   round that lands within `radius_m` of an earlier hit meets the thickness the plate has
//!   left there (the chord through it is scaled by the share left, so the material's rule
//!   applies to less material), the `hit` says how worn the plate is (`plate_wear`), and a
//!   plate that absorbed the `fails_after_j` of its material fails (a `plate_failed` event)
//!   and is met no more: the round goes on to the zone under it, or to the plate behind it.
//!   A plate whose material declares `spall` ([`Spall`], 2026-12-09) throws fragments off its
//!   back face when a round stops in it or goes through it: each is turned by its own draw in
//!   a cone about the round's way and walked from the back of the plate through the zones for
//!   its depth, as a fragment of a round that broke up ([`spall`]), into the zone behind the
//!   plate and whatever lies beyond it. A `spall` event says it.
//! - **What a hit costs.** Each zone passed takes the energy it absorbed times the launcher's
//!   `damage_per_joule` times the zone's `damage`; the target's `armor` comes off once, at the
//!   end. A zone's `down_above_j` downs the character at once. A zone's `down_after_s` starts a
//!   clock when the round left `down_after_above_j` there: the character fights on until the
//!   tick it counts to and is then down, as a hit that used up its health leaves it, unless it
//!   went down earlier ([`crate::PendingDown`]). A zone with `bleed_ml_per_min` where the round
//!   first leaves `bleed_above_j` (0: any energy at all) opens a bleeding wound of that rate
//!   ([`Wound::bleeds`]; one per round and zone, fragments of the same round included): the
//!   character bleeds from there and goes down when it has lost enough blood
//!   ([`crate::bleed`]). A limb's zone lowers that limb's function by the share of the round's
//!   depth spent there ([`Limbs`]): the worse arm's loss widens the character's shots and takes
//!   its aim, the worse leg's slows it. The **bone** of
//!   a limb's zone (`bone_radius`: a capsule on the zone's axis) is broken by a round whose way
//!   passes within it and that reaches it with at least `fracture_above_j` left (`bone_met`):
//!   the limb's function is gone at once, a `fracture` event says it, and a broken leg puts the
//!   body on the ground ([`Limbs::rise_ceiling`]).
//!
//! Nothing here draws a random number except a plate's deflection, a ricochet, whether a
//! round breaks up and where its fragments go, and where the spall of a plate goes, with the
//! streams [`crate::penetrate`] uses; the walk is additions and comparisons, the same bits on
//! every platform. A round meets at most [`MAX_BODY_SURFACES`] zones and plates in one body,
//! and so does each of its fragments.

use gamecraft_math::{Portable, deg_to_rad, yaw_forward};
use gamecraft_world::{
    Character, Entity, EntityId, Fragmentation, HitZone, Limb, Material, PLATE_SIDE_EPSILON, Plate,
    PlateFacing, PlateSides, Spall,
};

use crate::combat::{Field, Projectile};
use crate::events::EventKind;
use crate::penetrate::{
    self, LABEL_DEFLECTION, LABEL_FRAGMENTATION, LABEL_RICOCHET, LABEL_SPALL, MAX_DEFLECTION_MRAD,
    RICOCHET_SCATTER_MRAD, SURFACE_SKIN_M, Struck, away_from, bounce, front_mm2, grazes, turn,
    upset,
};
use crate::ray::{self, Cut, RayHit};
use crate::seats::BodyPlace;
use crate::stance::{Posture, on_its_side, turned_on_its_side};
use crate::wear::WornPlates;

/// The share of its damage a round that a plate stops still does to the body behind it (the
/// blow of the blow): a stated number, the same for every plate and every zone's own share.
pub const BLUNT_SHARE: f64 = 0.1;
/// How much the loss of an arm widens a character's shots: the dispersion is multiplied by
/// `1 + this * (1 - the function of its worse arm)`. A rifle is held with both hands.
pub const ARM_WOUND_SPREAD: f64 = 2.0;
/// The worse arm needs this much function left for the character to aim down its sights.
pub const AIM_ARM_MIN_FUNCTION: f64 = 0.5;
/// How much the loss of a leg slows a character: its speed is multiplied by
/// `1 - this * (1 - the function of its worse leg)`. Walking needs both.
pub const LEG_WOUND_SLOW: f64 = 0.75;
/// Most zones and plates a round meets in one body before the next stops it.
pub(crate) const MAX_BODY_SURFACES: usize = 16;
/// Below this radius, metres, a zone shrunk by the body's capsule is nothing and is not hit.
const MIN_ZONE_RADIUS_M: f64 = 0.001;
/// Distances closer than this, metres, are the same point (ties go to the first zone).
const SAME_POINT_M: f64 = 1e-9;
/// Fork of a round's fragmentation stream ([`LABEL_FRAGMENTATION`], its id and turns) that
/// says whether it breaks.
const DRAW_BREAK: u64 = 1;
/// Base of the fork of a fragment's direction: this, plus the fragment's number.
const DRAW_FRAGMENT: u64 = 2;
/// Base of the fork of a spall fragment's direction ([`LABEL_SPALL`],
/// `Projectile::draws`): this, plus the fragment's number.
const DRAW_SPALL: u64 = 1;

/// Where a hit landed on a plate, in the body's own frame ([`crate::wear`]): so that the
/// same spot of the plate is the same place while the body moves, turns, crouches or lies
/// down between two hits. A hit's `lost_m` is the effective thickness it took off there.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Spot {
    /// Its height along the body's axis as a share of its length, sole to crown (0.78 for a
    /// round that lands 1.4 m up a 1.8 m body).
    pub along: f64,
    /// Its distance from the axis, metres, to the body's right.
    pub right: f64,
    /// Its distance from the axis, metres, to the way the body faces.
    pub front: f64,
    /// What the hit took off the plate there, metres of effective thickness.
    pub lost_m: f64,
}

impl Spot {
    /// The spot `point` (world metres) lies at on the body of `frame`.
    pub(crate) fn of(frame: &Frame, point: [f64; 3]) -> Spot {
        let (along, right, front) = frame.where_on(point);
        Spot {
            along: along.clamp(0.0, 1.0),
            right,
            front,
            lost_m: 0.0,
        }
    }

    /// The distance between two spots of one body, metres: along the body a share of
    /// `length_m` (how long the body is), across it what it is.
    pub(crate) fn distance_to(self, other: Spot, length_m: f64) -> f64 {
        let up = (self.along - other.along) * length_m;
        let across = sub(
            [self.right, self.front, 0.0],
            [other.right, other.front, 0.0],
        );
        (up * up + dot(across, across)).sqrt()
    }

    /// Whether `other` lies within `radius_m` of this spot.
    pub(crate) fn within(self, other: Spot, radius_m: f64, length_m: f64) -> bool {
        let d = self.distance_to(other, length_m);
        d.is_finite() && d <= radius_m
    }
}

/// The chance that a round with `f` breaks up in a body it enters at `entry_speed` metres per
/// second: none up to `none_below_mps`, certain from `reliable_above_mps`, a straight line
/// between the two (a speed that is not a number never breaks).
fn chance_of(f: &Fragmentation, entry_speed: f64) -> f64 {
    ((entry_speed - f.none_below_mps) / (f.reliable_above_mps - f.none_below_mps)).clamp(0.0, 1.0)
}

/// How well a character's four limbs still work: 1 sound, 0 disabled. State of the simulation,
/// not of the document; a round that goes through a limb's zone lowers it ([`Limbs::wound`])
/// and a round that breaks its bone disables it at once ([`Limbs::fracture`]). A splint
/// raises a limb's function to a set share ([`Limbs::splint`], `treat` docs), a broken bone
/// included: the bone stays broken, and a splinted leg carries weight again at that share,
/// at a walk: a leg with a broken bone never runs or jumps, splinted or not
/// ([`Limbs::may_run`]). Nothing mends a bone yet.
///
/// What a tourniquet left on costs a limb is kept apart from all that ([`crate::ischaemia`]):
/// the fields below are what the simulation uses, what the limb's wounds and splints leave it
/// ([`Limbs::wound_function`]) times the share its ischaemia leaves it
/// ([`Limbs::ischaemia_share`]); and a limb that was without blood for as long as its zone
/// says is lost for good ([`Limbs::is_lost`]), at 0 whatever is splinted on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limbs {
    /// The left arm.
    pub arm_left: f64,
    /// The right arm.
    pub arm_right: f64,
    /// The left leg.
    pub leg_left: f64,
    /// The right leg.
    pub leg_right: f64,
    /// What wounds and splints leave each limb ([`Limb::index`]): 1 sound.
    wound: [f64; 4],
    /// Which limbs have a broken bone ([`Limb::index`]): a leg that is broken keeps the body
    /// prone ([`Limbs::rise_ceiling`]) after its function is back, when something mends it.
    broken: [bool; 4],
    /// Which limbs a splint is on ([`Limb::index`]): it raised the limb's function to its
    /// share, and a broken leg with one carries weight again ([`Limbs::rise_ceiling`]). The
    /// bone is not mended: a later round costs the limb again, splint or not.
    splinted: [bool; 4],
    /// The whole ticks each limb was without blood under a tourniquet ([`Limb::index`]),
    /// counted on while one is on: kept when it comes off, so a tourniquet on the same limb
    /// again goes on where it was ([`crate::ischaemia`]).
    without_blood: [u64; 4],
    /// The share of what its wounds leave it that each limb keeps under its ischaemia: 1 while
    /// it is not starved, on its way down from the zone's `suffers_after_s`.
    ischaemia: [f64; 4],
    /// Which limbs are lost for good ([`Limb::index`]): they were without blood as long as
    /// their zone's `lost_after_s` says, under a tourniquet.
    lost: [bool; 4],
    /// The whole ticks each limb has been without blood since the blood last came back to it
    /// ([`Limb::index`]), counted while the block that starves it says what a release costs
    /// ([`crate::ischaemia`]): what a release makes the body pay for. It starts over at every
    /// release, where the limb's own count ([`Limbs::without_blood_ticks`]) is kept.
    load: [u64; 4],
}

impl Default for Limbs {
    /// Sound.
    fn default() -> Self {
        Limbs {
            arm_left: 1.0,
            arm_right: 1.0,
            leg_left: 1.0,
            leg_right: 1.0,
            wound: [1.0; 4],
            broken: [false; 4],
            splinted: [false; 4],
            without_blood: [0; 4],
            ischaemia: [1.0; 4],
            lost: [false; 4],
            load: [0; 4],
        }
    }
}

impl Limbs {
    /// The field of `limb`: what the simulation uses.
    fn field(&mut self, limb: Limb) -> &mut f64 {
        match limb {
            Limb::ArmLeft => &mut self.arm_left,
            Limb::ArmRight => &mut self.arm_right,
            Limb::LegLeft => &mut self.leg_left,
            Limb::LegRight => &mut self.leg_right,
        }
    }

    /// Writes the field of `limb` again from what is kept apart: 0 for a lost limb, else what
    /// its wounds leave it times what its ischaemia leaves of that. A share or a function
    /// that is not a number costs the limb the part (0), never the world a non-finite number.
    fn refresh(&mut self, limb: Limb) {
        let kept = self
            .wound
            .get(limb.index())
            .copied()
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        let share = self
            .ischaemia
            .get(limb.index())
            .copied()
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        *self.field(limb) = if self.is_lost(limb) {
            0.0
        } else {
            kept * share
        };
    }

    /// The function of `limb`.
    pub fn of(&self, limb: Limb) -> f64 {
        match limb {
            Limb::ArmLeft => self.arm_left,
            Limb::ArmRight => self.arm_right,
            Limb::LegLeft => self.leg_left,
            Limb::LegRight => self.leg_right,
        }
    }

    /// A round spent `lost` (0 to 1, at most all) of a body's depth in `limb`'s zone: the limb
    /// loses that much function, never below 0. A `lost` that is not a number costs the limb.
    /// The loss is the wound's ([`Limbs::wound_function`]): a tourniquet on the limb goes on
    /// taking its share of what is left.
    pub(crate) fn wound(&mut self, limb: Limb, lost: f64) {
        let lost = if lost.is_finite() {
            lost.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if let Some(kept) = self.wound.get_mut(limb.index()) {
            *kept = (*kept - lost).clamp(0.0, 1.0);
        }
        self.refresh(limb);
    }

    /// A round broke the bone of `limb`: the limb's function is gone at once, its wound share
    /// too (what a splint is judged on, [`Limbs::wound_function`]: so a splint has work on a
    /// broken limb), and the bone stays broken until something mends it (nothing does yet).
    pub(crate) fn fracture(&mut self, limb: Limb) {
        self.wound(limb, 1.0);
        if let Some(slot) = self.broken.get_mut(limb.index()) {
            *slot = true;
        }
    }

    /// A splint goes on `limb` ([`crate::treat`] docs): its function is raised to `share`
    /// (0 to 1) when it works below that, never above 1, and it is marked. The bone stays
    /// broken. A `share` that is not a number, or out of range, splints the limb as it is.
    pub(crate) fn splint(&mut self, limb: Limb, share: f64) {
        // A lost limb is gone: nothing holds it, and `treat` refuses to try.
        if self.is_lost(limb) {
            return;
        }
        let kept = self.wound_function(limb);
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            kept
        };
        if let Some(slot) = self.wound.get_mut(limb.index()) {
            *slot = kept.max(share);
        }
        if let Some(slot) = self.splinted.get_mut(limb.index()) {
            *slot = true;
        }
        // What a tourniquet on the limb takes of it is not the splint's to give back.
        self.refresh(limb);
    }

    /// Whether a splint is on `limb`.
    pub fn is_splinted(&self, limb: Limb) -> bool {
        self.splinted.get(limb.index()).copied().unwrap_or(false)
    }

    /// The limbs a splint is on, in [`Limb::ALL`] order.
    pub fn splinted(&self) -> Vec<Limb> {
        Limb::ALL
            .iter()
            .filter(|l| self.is_splinted(**l))
            .copied()
            .collect()
    }

    /// The limbs a splint is on, as the state hash writes them ([`Limb::index`] order).
    pub(crate) fn splint_flags(&self) -> [bool; 4] {
        self.splinted
    }

    /// Whether the bone of `limb` is broken.
    pub fn is_broken(&self, limb: Limb) -> bool {
        self.broken.get(limb.index()).copied().unwrap_or(false)
    }

    /// Whether any bone is broken.
    pub fn any_broken(&self) -> bool {
        self.broken.iter().any(|b| *b)
    }

    /// The limbs whose bone is broken, in [`Limb::ALL`] order.
    pub fn broken(&self) -> Vec<Limb> {
        Limb::ALL
            .into_iter()
            .filter(|l| self.is_broken(*l))
            .collect()
    }

    /// The broken bones, as the state hash writes them ([`Limb::index`] order).
    pub(crate) fn broken_flags(&self) -> [bool; 4] {
        self.broken
    }

    /// How far up the body these limbs let it rise: `None` while no leg is broken without a
    /// splint or lost; a broken leg carries no weight, so the body stays prone
    /// ([`crate::stance::broken_leg_upright`]) whatever its input asks for. A splinted one
    /// carries weight again at its function: it holds the limb, though the bone is whole
    /// only when something mends it. A leg lost to a tourniquet carries none again, splint
    /// or not ([`Limbs::is_lost`]).
    pub fn rise_ceiling(&self) -> Option<f64> {
        (self.holds_no_weight(Limb::LegLeft) || self.holds_no_weight(Limb::LegRight))
            .then_some(crate::stance::broken_leg_upright())
    }

    /// Whether `limb` is a broken leg without a splint, or a leg lost to ischaemia.
    fn holds_no_weight(&self, limb: Limb) -> bool {
        self.is_lost(limb) || (self.is_broken(limb) && !self.is_splinted(limb))
    }

    /// What the wounds and splints of `limb` leave it (1 sound), before what a tourniquet on
    /// it takes: a splint raises this, a round lowers it, and the ischaemia takes its share
    /// of it ([`Limbs::ischaemia_share`]).
    pub fn wound_function(&self, limb: Limb) -> f64 {
        self.wound.get(limb.index()).copied().unwrap_or(1.0)
    }

    /// Whether `limb` is lost for good: it was without blood as long as its zone's
    /// `lost_after_s` says, under a tourniquet. It works at 0 from then on, whatever comes
    /// off or goes on, and a lost leg carries no weight.
    pub fn is_lost(&self, limb: Limb) -> bool {
        self.lost.get(limb.index()).copied().unwrap_or(false)
    }

    /// The limbs that are lost, in [`Limb::ALL`] order.
    pub fn lost(&self) -> Vec<Limb> {
        Limb::ALL.into_iter().filter(|l| self.is_lost(*l)).collect()
    }

    /// Whether any limb is lost.
    pub fn any_lost(&self) -> bool {
        self.lost.iter().any(|l| *l)
    }

    /// The lost limbs, as the state hash writes them ([`Limb::index`] order).
    pub(crate) fn lost_flags(&self) -> [bool; 4] {
        self.lost
    }

    /// The whole ticks `limb` has been without blood under a tourniquet, added up over the
    /// tourniquets on it ([`crate::ischaemia`]): 0 while it never was.
    pub fn without_blood_ticks(&self, limb: Limb) -> u64 {
        self.without_blood.get(limb.index()).copied().unwrap_or(0)
    }

    /// The ticks each limb was without blood, as the state hash writes them ([`Limb::index`]
    /// order).
    pub(crate) fn without_blood_counts(&self) -> [u64; 4] {
        self.without_blood
    }

    /// The share of what its wounds leave it that `limb` keeps under its ischaemia: 1 while
    /// it is not starved, on its way down from its zone's `suffers_after_s` to 0 at its
    /// `lost_after_s`, 0 for a lost limb.
    pub fn ischaemia_share(&self, limb: Limb) -> f64 {
        if self.is_lost(limb) {
            0.0
        } else {
            self.ischaemia.get(limb.index()).copied().unwrap_or(1.0)
        }
    }

    /// Whether `limb` was ever without blood under a tourniquet, or is lost: it has a count.
    pub fn was_starved(&self, limb: Limb) -> bool {
        self.without_blood_ticks(limb) > 0 || self.is_lost(limb)
    }

    /// Whether any limb is starved now, short of lost: its count is below what loses it and
    /// the ischaemia takes a share of its function. These are the limbs the tick goes on
    /// counting, and the ones a tourniquet coming off gives back.
    pub(crate) fn starving(&self) -> bool {
        Limb::ALL
            .into_iter()
            .any(|l| !self.is_lost(l) && self.ischaemia_share(l) < 1.0)
    }

    /// Whether any limb was ever without blood under a tourniquet, or is lost: the state
    /// hash writes what it remembers.
    pub(crate) fn remembers_starvation(&self) -> bool {
        self.without_blood.iter().any(|t| *t > 0) || self.lost.iter().any(|l| *l)
    }

    /// The whole ticks `limb` has been without blood since the blood last came back to it,
    /// while the block that starves it said what a release costs ([`crate::ischaemia`]): 0
    /// until it carries a load, and from every release on.
    pub fn load_ticks(&self, limb: Limb) -> u64 {
        self.load.get(limb.index()).copied().unwrap_or(0)
    }

    /// Whether `limb` carries a load: a release of it now would be judged by its zone's
    /// `reperfusion` block (it may cost nothing yet).
    pub fn carries_a_load(&self, limb: Limb) -> bool {
        self.load_ticks(limb) > 0
    }

    /// Whether any limb carries a load: what [`crate::ischaemia`] goes on looking at, and the
    /// state hash writes.
    pub(crate) fn carrying_a_load(&self) -> bool {
        self.load.iter().any(|t| *t > 0)
    }

    /// The loads, as the state hash writes them ([`Limb::index`] order).
    pub(crate) fn load_counts(&self) -> [u64; 4] {
        self.load
    }

    /// One tick more without blood that the body will pay for ([`crate::ischaemia`]): the
    /// block that starves `limb` says what a release costs.
    pub(crate) fn carry(&mut self, limb: Limb) {
        if let Some(slot) = self.load.get_mut(limb.index()) {
            *slot = slot.saturating_add(1);
        }
    }

    /// The blood is back in `limb` and the body has paid, or had nothing to pay: its load
    /// starts over.
    pub(crate) fn unload(&mut self, limb: Limb) {
        if let Some(slot) = self.load.get_mut(limb.index()) {
            *slot = 0;
        }
    }

    /// One tick without blood ([`crate::ischaemia`]): the limb has now been `ticks` whole
    /// ticks without blood, and keeps `share` of what its wounds leave it. From the tick its
    /// count reaches `lost_after` the limb is lost for good. Whether it was lost in this
    /// tick.
    pub(crate) fn starve(&mut self, limb: Limb, ticks: u64, share: f64, lost_after: u64) -> bool {
        let just_lost = ticks >= lost_after && !self.is_lost(limb);
        if let Some(slot) = self.without_blood.get_mut(limb.index()) {
            *slot = ticks;
        }
        if let Some(slot) = self.ischaemia.get_mut(limb.index()) {
            *slot = if ticks >= lost_after {
                0.0
            } else if share.is_finite() {
                share.clamp(0.0, 1.0)
            } else {
                1.0
            };
        }
        if just_lost && let Some(slot) = self.lost.get_mut(limb.index()) {
            *slot = true;
        }
        self.refresh(limb);
        just_lost
    }

    /// Blood is back in `limb` (the tourniquet came off, or none with a block is on it): it
    /// has all of what its wounds leave it again, at once. The count is kept, and a lost limb
    /// stays lost.
    pub(crate) fn feed(&mut self, limb: Limb) {
        if let Some(slot) = self.ischaemia.get_mut(limb.index()) {
            *slot = 1.0;
        }
        self.refresh(limb);
    }

    /// Whether any limb is below 1.
    pub fn wounded(&self) -> bool {
        Limb::ALL.iter().any(|l| self.of(*l) < 1.0)
    }

    /// The function of its worse arm (1 without wounds): a weapon is held with both, so the
    /// one that works least says.
    pub fn arms(&self) -> f64 {
        self.arm_left.min(self.arm_right)
    }

    /// The function of its worse leg (1 without wounds): walking needs both.
    pub fn legs(&self) -> f64 {
        self.leg_left.min(self.leg_right)
    }

    /// The multiple of its launcher's dispersion the character shoots with because of its
    /// arms: exactly 1 while they are sound.
    pub fn spread_share(&self) -> f64 {
        1.0 + ARM_WOUND_SPREAD * (1.0 - self.arms())
    }

    /// Whether the character can aim down its sights.
    pub fn may_aim(&self) -> bool {
        self.arms() >= AIM_ARM_MIN_FUNCTION
    }

    /// The share of its speed the character's legs still give: exactly 1 while they are sound.
    pub fn speed_share(&self) -> f64 {
        1.0 - LEG_WOUND_SLOW * (1.0 - self.legs())
    }

    /// Whether the character may run and jump as its limbs go (2026-12-31): not while a
    /// leg's bone is broken, splinted or not. A splint lets a broken leg carry weight, at the
    /// leg-wound rule; it does not make the bone whole, and a run or a jump would. An
    /// unsplinted broken leg keeps the body prone, which runs and jumps not anyway; an arm
    /// breaks nothing of a run.
    pub fn may_run(&self) -> bool {
        !(self.is_broken(Limb::LegLeft) || self.is_broken(Limb::LegRight))
    }
}

/// What a round cost a body it went into: the damage to write into its health, the zone whose
/// rule downs it and what its limbs lost. Written after the substep, when the world can be
/// changed; the events that say where it went are pushed as it goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wound {
    /// The character.
    pub target: EntityId,
    /// The zone the round stopped in, or the last one it passed.
    pub zone: Option<String>,
    /// The energy each zone took, times its share: times the launcher's `damage_per_joule`
    /// and less the target's `armor` it is the damage.
    pub damage: f64,
    /// A zone whose `down_above_j` the round's energy there reached.
    pub down: Option<String>,
    /// The shortest clock the round started: a zone with `down_after_s` where it left at
    /// least `down_after_above_j` ([`Clock`]). Written when the character is not down.
    pub clock: Option<Clock>,
    /// The function each limb lost ([`Limb::index`]).
    pub lost: [f64; 4],
    /// The limbs whose bone the round broke ([`Limb::index`]): each loses all its function at
    /// once, and a leg puts the body on the ground.
    pub broken: [bool; 4],
    /// The bleeding wounds the round opened: a zone and its rate in microlitres per minute,
    /// one per zone where the round first left `bleed_above_j` in a zone with
    /// `bleed_ml_per_min`, in the order it opened them ([`crate::bleed`]).
    pub bleeds: Vec<(String, u64)>,
}

/// The clock a round started in a body: the zone whose `down_after_s` the energy the round
/// left there was enough for, and how many seconds that is. The simulation downs the character
/// when the tick it counts to comes ([`crate::PendingDown`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clock {
    /// The zone.
    pub zone: String,
    /// Its `down_after_s`.
    pub after_s: f64,
}

impl Wound {
    fn new(target: EntityId) -> Wound {
        Wound {
            target,
            zone: None,
            damage: 0.0,
            down: None,
            clock: None,
            lost: [0.0; 4],
            broken: [false; 4],
            bleeds: Vec::new(),
        }
    }

    /// The round spent `path_m` of tissue in `zone` and left `deposited_j` there; `depth_m` is
    /// the round's own depth in tissue (`None`: it stops there, and costs a limb all it has).
    fn hit(&mut self, zone: &HitZone, deposited_j: f64, path_m: f64, depth_m: Option<f64>) {
        self.zone = Some(zone.name.clone());
        if deposited_j.is_finite() {
            self.damage += deposited_j * zone.damage;
        }
        if zone.down_above_j.is_some_and(|j| deposited_j >= j) {
            self.down = Some(zone.name.clone());
        }
        // A zone with a clock: energy left there starts it, from `down_after_above_j` up (0:
        // any energy at all). Of the clocks the round started the shortest is the one kept.
        if let Some(after_s) = zone.down_after_s
            && deposited_j.is_finite()
            && deposited_j > 0.0
            && deposited_j >= zone.down_after_above_j.unwrap_or(0.0)
            && self.clock.as_ref().is_none_or(|c| after_s < c.after_s)
        {
            self.clock = Some(Clock {
                zone: zone.name.clone(),
                after_s,
            });
        }
        if let Some(limb) = zone.limb {
            let lost = match depth_m {
                Some(depth) if depth > 0.0 && path_m.is_finite() => (path_m / depth).min(1.0),
                _ => 1.0,
            };
            if let Some(slot) = self.lost.get_mut(limb.index()) {
                *slot += lost;
            }
        }
        // A zone that bleeds: the first time the round leaves `bleed_above_j` there (0: any
        // energy at all) it opens a wound of the zone's rate. One per round and zone, whatever
        // else the round leaves there (its fragments included).
        if let Some(ml_per_min) = zone.bleed_ml_per_min
            && deposited_j.is_finite()
            && deposited_j > 0.0
            && deposited_j >= zone.bleed_above_j.unwrap_or(0.0)
        {
            let rate = crate::bleed::rate_ul_per_min(ml_per_min);
            if rate > 0 && self.bleeds.iter().all(|(name, _)| name != &zone.name) {
                self.bleeds.push((zone.name.clone(), rate));
            }
        }
    }
}

/// What the round did in the body.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Met {
    /// Its flight ends here.
    Stops(Struck),
    /// It goes on: it flew `used` metres of the substep's segment, and leaves `point` in `dir`
    /// at `speed` (metres per second), having cost the body `wound`.
    GoesOn {
        used: f64,
        point: [f64; 3],
        dir: [f64; 3],
        speed: f64,
        wound: Wound,
    },
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The distance from `p` to the segment `a`-`b`.
fn to_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = sub(b, a);
    let len = dot(ab, ab);
    let t = if len > 0.0 {
        (dot(sub(p, a), ab) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = sub(p, ray::along(a, ab, t));
    dot(d, d).sqrt()
}

/// The point of the segment `a`-`b` nearest to `p`.
fn nearest_on(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let ab = sub(b, a);
    let len = dot(ab, ab);
    let t = if len > 0.0 {
        (dot(sub(p, a), ab) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ray::along(a, ab, t)
}

/// Where a point lies on a character's body, in the frame of the capsule the simulation says
/// the body is ([`Frame`]): how a mark a round leaves on a body is kept, so that it is the
/// same place on the body while the body moves, turns, crouches or lies down
/// (`docs/design/ballistics.md`, *As built: marks on characters and rigid bodies*). The
/// frame's numbers, nothing of the world: never hashed.
///
/// A point on the surface of the capsule is the same point again for any posture, exactly: the
/// capsule's axis may be shorter, tilted or thinner, and the spot is as far between its ends,
/// as far out in radii, and out the same way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodySpot {
    /// How far the point is from the lower end of the capsule's axis towards its upper end, as
    /// a share: 0 at the lower end (by the hips when the body stands, by the feet when it
    /// lies), 1 at the upper one.
    pub between: f64,
    /// Which way the point lies off the axis, a unit vector in the frame's axes: along the
    /// body (sole to crown), to its right, and to its front.
    pub out: [f64; 3],
    /// How far off the axis, in radii of the capsule: 1 the surface of the body, less a point
    /// inside it (the far side of a zone). Never negative: the way it lies off the axis is
    /// `out`.
    pub radii: f64,
}

/// Most a spot lies from its body: `between` may run this far beyond either end of the axis (a
/// share) and `radii` this far off it. A point of the capsule's surface, or of a zone's inside
/// it, lies well within; a number beyond is no place on the body and is held at its edge.
pub(crate) const SPOT_RANGE: (f64, f64) = (-1.0, 4.0);

/// The body of a character in its own frame: the capsule a shot meets, and where along it the
/// zones go. Public for where a round leaves a mark on a body ([`BodySpot`]); made by
/// [`Frame::of`] and never changed.
pub struct Frame {
    /// The centres of the capsule's end spheres.
    a: [f64; 3],
    b: [f64; 3],
    /// Its radius.
    r: f64,
    /// The sole: `a` back by the radius along the axis.
    foot: [f64; 3],
    /// Along the body, sole to crown.
    u: [f64; 3],
    /// To the body's right, across the axis.
    right: [f64; 3],
    /// The way the body faces (its chest), across both: down when it lies face down.
    front: [f64; 3],
    /// Sole to crown, metres.
    pub(crate) length: f64,
}

impl Frame {
    /// The frame of the capsule `posture` gives the character standing at `position`, turned
    /// `yaw_deg`; `None` when it cannot be measured (then the round is treated as it always
    /// was).
    pub fn of(
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
        posture: &Posture,
    ) -> Option<Frame> {
        let (a, b, r) = posture.capsule(position, yaw_deg, character);
        Frame::between(a, b, r, yaw_deg)
    }

    /// The frame of the capsule whose end spheres are at `a` and `b`, `r` wide, of a body that
    /// faces `yaw_deg`: along the axis from `a` to `b`, its chest to the facing made square to
    /// the axis. `None` when it cannot be measured.
    fn between(a: [f64; 3], b: [f64; 3], r: f64, yaw_deg: f64) -> Option<Frame> {
        let axis = sub(b, a);
        let u = ray::normalize(axis)?;
        let f = yaw_forward(yaw_deg);
        // The facing turned 90 degrees clockwise seen from above, made square to a tilted axis.
        let k = dot([-f.z, 0.0, f.x], u);
        let right = ray::normalize([-f.z - k * u[0], -k * u[1], f.x - k * u[2]])?;
        let front = cross(u, right);
        let length = dot(axis, axis).sqrt() + 2.0 * r;
        if !(r.is_finite() && r > 0.0 && length.is_finite() && length > 0.0) {
            return None;
        }
        Some(Frame {
            a,
            b,
            r,
            foot: [a[0] - r * u[0], a[1] - r * u[1], a[2] - r * u[2]],
            u,
            right,
            front,
            length,
        })
    }

    /// The frame of the body as it is in the world: [`Frame::of`], and of a character that is
    /// `down` that frame where the body lies on its side ([`Posture::body_capsule`]), its axes
    /// turned with it, so a zone, a plate and a mark stay the same place on the body; of one in
    /// a seat, the frame of the seated capsule ([`BodyPlace::Seated`]), turned with the seat's
    /// up.
    pub fn of_body(
        position: [f64; 3],
        yaw_deg: f64,
        character: &Character,
        posture: &Posture,
        place: BodyPlace,
    ) -> Option<Frame> {
        let down = place.is_down();
        if let BodyPlace::Seated(seat) = place {
            let (a, b, r) = seat.capsule(character);
            return Frame::between(a, b, r, yaw_deg);
        }
        if let Some(laid) = posture.laid.as_ref().filter(|_| down) {
            let (a, b, r) = laid.capsule(position, character.radius_m);
            let (u, front) = (laid.up, laid.front);
            let length = laid.size[1];
            let sound = r.is_finite() && r > 0.0 && length.is_finite() && length > 0.0;
            return sound.then_some(Frame {
                a,
                b,
                r,
                foot: laid.at(position, 0.0),
                u,
                right: cross(front, u),
                front,
                length,
            });
        }
        let mut frame = Frame::of(position, yaw_deg, character, posture)?;
        if down {
            for point in [&mut frame.a, &mut frame.b, &mut frame.foot] {
                *point = on_its_side(position, yaw_deg, character.radius_m, *point);
            }
            for way in [&mut frame.u, &mut frame.right, &mut frame.front] {
                *way = turned_on_its_side(yaw_deg, *way);
            }
        }
        Some(frame)
    }

    /// The body's length, sole to crown, metres, as its posture puts it now.
    pub fn length(&self) -> f64 {
        self.length
    }

    /// The capsule's radius, metres.
    pub fn radius(&self) -> f64 {
        self.r
    }

    /// Where a world `point` lies in this frame: its height along the axis from the sole as a
    /// share of the length, and its metres from the axis to the right and to the front. The
    /// sole, the axis and the two ways across it are a basis, so the point is the sole, plus
    /// the first along the axis, plus the other two along their ways, exactly.
    fn where_on(&self, point: [f64; 3]) -> (f64, f64, f64) {
        let v = sub(point, self.foot);
        let q = nearest_on(point, self.a, self.b);
        let side = sub(point, q);
        (
            dot(v, self.u) / self.length,
            dot(side, self.right),
            dot(side, self.front),
        )
    }

    /// Whether a world `point` lies on the surface of this capsule, within `tolerance_m`: on
    /// its side or on one of its caps. False for a number that is not finite, or a negative
    /// tolerance.
    pub fn holds(&self, point: [f64; 3], tolerance_m: f64) -> bool {
        if !(point.iter().all(|c| c.is_finite()) && tolerance_m.is_finite() && tolerance_m >= 0.0) {
            return false;
        }
        let distance = to_segment(point, self.a, self.b);
        distance.is_finite() && (distance - self.r).abs() <= tolerance_m
    }

    /// Where a world `point` near this body lies, in this frame ([`BodySpot`]): on the
    /// surface of the capsule, inside it, or past it. The way out of the body at that place
    /// follows from the spot and the body ([`Frame::place`]). `None` for a number that is not
    /// finite, or a point with no direction off the axis.
    pub fn spot(&self, point: [f64; 3]) -> Option<BodySpot> {
        if !point.iter().all(|c| c.is_finite()) {
            return None;
        }
        // The point of the axis nearest to it, as a share of the way from one end to the other.
        let q = nearest_on(point, self.a, self.b);
        let from_a = sub(q, self.a);
        let axis = sub(self.b, self.a);
        let between = dot(from_a, axis) / dot(axis, axis).max(1e-24);
        let off = sub(point, q);
        let far = dot(off, off).sqrt();
        let out = self.to_axes(off)?;
        Some(BodySpot {
            between: if between.is_finite() { between } else { 0.0 },
            out,
            radii: far / self.r,
        })
    }

    /// A direction in the world as the frame's axes see it (along the body, to its right, to
    /// its front), a unit vector: what a way along a body (a scuff's) is kept as. `None` when
    /// `v` is not finite or has no direction.
    pub fn to_axes(&self, v: [f64; 3]) -> Option<[f64; 3]> {
        if !v.iter().all(|c| c.is_finite()) {
            return None;
        }
        let world = ray::normalize(v)?;
        Some([
            dot(world, self.u),
            dot(world, self.right),
            dot(world, self.front),
        ])
    }

    /// The world point of a [`BodySpot`] on this body, and the way out of the body there: the
    /// spot as far between the ends of the axis, as far off it in radii and out the same way as
    /// this frame measures them now, which is the point it was taken from when the frame is the
    /// same, and the same place on the body when the body has moved, turned or changed stance
    /// since. The way out runs from the nearest point of the axis through the spot: square to
    /// the body's side, from its centre over its ends. `None` for a number that is not finite,
    /// a way with no direction, or a spot on the axis itself (nowhere to come out of); a spot
    /// beyond [`SPOT_RANGE`] is held at the edge of the body.
    pub fn place(&self, spot: &BodySpot) -> Option<([f64; 3], [f64; 3])> {
        let BodySpot {
            between,
            out,
            radii,
        } = *spot;
        if !(between.is_finite() && radii.is_finite()) {
            return None;
        }
        let q = self.on_axis(between);
        let far = radii.clamp(0.0, SPOT_RANGE.1) * self.r;
        let off = self.to_world(out)?;
        let point = [
            q[0] + off[0] * far,
            q[1] + off[1] * far,
            q[2] + off[2] * far,
        ];
        if !point.iter().all(|c| c.is_finite()) {
            return None;
        }
        let out_of = ray::normalize(sub(point, nearest_on(point, self.a, self.b)))?;
        Some((point, out_of))
    }

    /// A direction given in the frame's axes (along the body, to its right, to its front), in
    /// world axes; `None` when it is not finite or has no direction.
    pub fn to_world(&self, v: [f64; 3]) -> Option<[f64; 3]> {
        if !v.iter().all(|c| c.is_finite()) {
            return None;
        }
        let world = [
            self.u[0] * v[0] + self.right[0] * v[1] + self.front[0] * v[2],
            self.u[1] * v[0] + self.right[1] * v[1] + self.front[1] * v[2],
            self.u[2] * v[0] + self.right[2] * v[1] + self.front[2] * v[2],
        ];
        ray::normalize(world)
    }

    /// The point of the axis a share `between` from its lower end to its upper one, held
    /// within [`SPOT_RANGE`].
    fn on_axis(&self, between: f64) -> [f64; 3] {
        ray::along(
            self.a,
            sub(self.b, self.a),
            between.clamp(SPOT_RANGE.0, SPOT_RANGE.1),
        )
    }

    /// The point `along` metres from the sole up the body's axis and `beside` metres to its
    /// right.
    fn at(&self, along: f64, beside: f64) -> [f64; 3] {
        let [fx, fy, fz] = self.foot;
        [
            fx + self.u[0] * along + self.right[0] * beside,
            fy + self.u[1] * along + self.right[1] * beside,
            fz + self.u[2] * along + self.right[2] * beside,
        ]
    }

    /// The capsule of `zone`: the ends of its axis and its radius. It spans the zone's band,
    /// shorter than the band by its width at both ends (a band shorter than its width is a
    /// sphere at its middle), and it is shrunk to what the body's capsule holds. `None` when
    /// nothing of it fits.
    fn zone_capsule(&self, zone: &HitZone) -> Option<([f64; 3], [f64; 3], f64)> {
        let width = zone.radius * self.r;
        let beside = zone.offset * self.r;
        let (s0, s1) = (zone.from * self.length, zone.to * self.length);
        let (q0, q1) = if s1 - s0 >= 2.0 * width {
            (s0 + width, s1 - width)
        } else {
            (0.5 * (s0 + s1), 0.5 * (s0 + s1))
        };
        let (p0, p1) = (self.at(q0, beside), self.at(q1, beside));
        let hold = self.r - to_segment(p0, self.a, self.b).max(to_segment(p1, self.a, self.b));
        let radius = width.min(hold);
        (radius.is_finite() && radius >= MIN_ZONE_RADIUS_M).then_some((p0, p1, radius))
    }
}

/// A zone put where the body is.
struct ZoneShape<'z> {
    zone: &'z HitZone,
    /// Its axis.
    a: [f64; 3],
    b: [f64; 3],
    /// Its radius, shrunk by the plates over it and to what the body's capsule holds.
    radius: f64,
    /// Its own width, before anything shrinks it: the zone's `radius` of the body's. The bone
    /// is a share of it.
    width: f64,
}

/// A round's way through one zone, from its entry to where it stops or leaves the zone, and
/// what it carries.
#[derive(Clone, Copy)]
struct Way {
    /// Where it entered the zone, metres along its ray.
    from: f64,
    /// Where it stops in the zone or leaves it: the entry plus the metres it goes through it.
    to: f64,
    /// Its energy at the entry, joules.
    entry_j: f64,
    /// The depth of tissue it spends that energy over, metres (`None`: it keeps all it has
    /// until it stops).
    depth: Option<f64>,
}

/// Where a round on its way `way` through the zone `shape`, along `pos` + `dir`, meets that
/// zone's **bone**: a capsule on the zone's axis, `bone_radius` of the zone's own width, and
/// never wider than the zone as the body holds it. `None` when the zone has no bone, when the
/// way misses the bone or stops before it, or when the round would reach it with less than the
/// zone's `fracture_above_j` left (left out: any round that reaches it breaks it): the energy
/// it has there is what it carried in less what it spent on the way, evenly over its depth.
fn bone_met(shape: &ZoneShape<'_>, pos: [f64; 3], dir: [f64; 3], way: Way) -> Option<[f64; 3]> {
    let zone = shape.zone;
    let radius = (zone.bone_radius? * shape.width).min(shape.radius);
    if !(radius.is_finite() && radius >= MIN_ZONE_RADIUS_M) {
        return None;
    }
    let t_bone = ray::cut_capsule(pos, dir, shape.a, shape.b, radius)?
        .hit
        .distance_m;
    if t_bone < way.from - SAME_POINT_M || t_bone > way.to + SAME_POINT_M {
        return None;
    }
    let into = (t_bone - way.from).max(0.0);
    let left_j = match way.depth {
        Some(depth) if depth > 0.0 => (way.entry_j * (1.0 - into / depth)).max(0.0),
        _ => way.entry_j,
    };
    if left_j < zone.fracture_above_j.unwrap_or(0.0) {
        return None;
    }
    Some(ray::along(pos, dir, t_bone))
}

/// The round on its way `way` through the zone `shape` breaks that zone's bone where
/// [`bone_met`] says it meets it: the limb is among the wound's broken, and a `fracture` event
/// says it before any `hit` of the round ([`combat::wound_body`] disables the limb).
fn break_bone(
    shape: &ZoneShape<'_>,
    pos: [f64; 3],
    dir: [f64; 3],
    way: Way,
    wound: &mut Wound,
    events: &mut Vec<EventKind>,
) {
    let zone = shape.zone;
    let Some(limb) = zone.limb else {
        return;
    };
    let Some(point) = bone_met(shape, pos, dir, way) else {
        return;
    };
    if let Some(slot) = wound.broken.get_mut(limb.index()) {
        *slot = true;
    }
    events.push(EventKind::Fracture {
        target: wound.target,
        limb,
        zone: zone.name.clone(),
        point,
    });
}

/// A plate put over its zone: its shell is the zone's capsule grown by `thickness`.
struct PlateShape<'p> {
    plate: &'p Plate,
    /// The sides of the zone it lies on.
    sides: &'p PlateSides,
    /// The zone's own band along the body's axis, metres from the sole: where it starts and
    /// how long it is. The plate's `from` and `to` are shares of it.
    band: (f64, f64),
    /// Its material, `None` for a name the world does not have (then it stops every round).
    material: Option<&'p Material>,
    /// The zone's axis and radius.
    a: [f64; 3],
    b: [f64; 3],
    radius: f64,
    /// How thick the shell is, shrunk to what the body's capsule holds (0: a bare layer).
    thickness: f64,
    zone: usize,
    /// The plate's place in the character's `plates` component: where its wear is kept.
    place: usize,
}

impl PlateShape<'_> {
    /// Whether the shell is met at `point`: on a side the plate covers, and within the band of
    /// the zone it covers on that side. A plate without a `width_m` and without `bands` reads
    /// the quadrant of its sides and its own band, as it always did, by the same arithmetic.
    fn covers(&self, frame: &Frame, point: [f64; 3]) -> bool {
        let v = sub(point, nearest_on(point, self.a, self.b));
        // The surface's outward way, of length 1 (its parts are what a side is read from).
        let way = ray::normalize(v).unwrap_or(v);
        let (front, right) = (dot(way, frame.front), dot(way, frame.right));
        let plate = self.plate;
        if plate.width_m.is_none() && plate.bands.is_empty() {
            return self.sides.covers(front, right)
                && self.banded(frame, point, plate.from, plate.to);
        }
        let all = self.sides.sides() == [PlateFacing::All];
        let sides: &[PlateFacing] = if all { &QUADRANTS } else { self.sides.sides() };
        // How far the point lies from the zone's axis along the body's front and its right,
        // metres: what a width is measured on.
        let (ahead, beside) = (dot(v, frame.front), dot(v, frame.right));
        let mut on_a_side = false;
        for &side in sides {
            let on = match plate.width_m {
                Some(width) => {
                    faces(side, front, right) && across(side, ahead, beside) <= 0.5 * width
                }
                None => side.covers(front, right),
            };
            if !on {
                continue;
            }
            on_a_side = true;
            let (from, to) = plate.band(side);
            if self.banded(frame, point, from, to) {
                return true;
            }
        }
        // A plate all around covers the crown and the sole too, which face no side: there it
        // covers its own band.
        all && !on_a_side && self.banded(frame, point, plate.from, plate.to)
    }

    /// Whether `point` on the zone's surface lies in the band `from` to `to`: its height along
    /// the body's axis as a share of the zone's own band, a point beyond the band's ends taken
    /// at that end. A band over the whole zone covers everything, as it always did.
    fn banded(&self, frame: &Frame, point: [f64; 3], from: f64, to: f64) -> bool {
        if from <= 0.0 && to >= 1.0 {
            return true;
        }
        let (start, span) = self.band;
        if span <= 0.0 {
            return false;
        }
        let along = dot(sub(point, frame.foot), frame.u);
        let share = ((along - start) / span).clamp(0.0, 1.0);
        share >= from && share <= to
    }
}

/// The four sides of a zone, for a plate `all` around it that gives a band per side.
const QUADRANTS: [PlateFacing; 4] = [
    PlateFacing::Front,
    PlateFacing::Back,
    PlateFacing::Left,
    PlateFacing::Right,
];

/// Whether a point of the zone's surface whose outward way points `front` along the body's
/// front and `right` along its right lies on `side`'s half of the zone: a plate with a width
/// is centred on that side and reaches as far round as its width, not only its quadrant.
fn faces(side: PlateFacing, front: f64, right: f64) -> bool {
    let mine = match side {
        PlateFacing::Front => front,
        PlateFacing::Back => -front,
        PlateFacing::Left => -right,
        PlateFacing::Right => right,
        PlateFacing::All => return true,
    };
    mine > PLATE_SIDE_EPSILON
}

/// How far a point `ahead` metres before the zone's axis and `beside` metres to its right lies
/// from the plane through the axis and `side`'s axis: what a plate's width is measured on.
fn across(side: PlateFacing, ahead: f64, beside: f64) -> f64 {
    match side {
        PlateFacing::Front | PlateFacing::Back => beside.abs(),
        PlateFacing::Left | PlateFacing::Right => ahead.abs(),
        PlateFacing::All => 0.0,
    }
}

/// What the round met first in the body.
enum Found {
    Zone(usize, Cut),
    Plate(usize, Cut),
}

/// The entry of a round that is inside a zone already, `s` metres along the ray from `pos`: as
/// [`ray::cut_capsule`] reports a ray that starts inside a shape, at that point and facing back
/// along the ray.
fn from_inside(s: f64, dir: [f64; 3]) -> Option<RayHit> {
    let [dx, dy, dz] = ray::normalize(dir)?;
    Some(RayHit {
        distance_m: s,
        normal: [-dx, -dy, -dz],
    })
}

/// The zone the round enters next: its place in `shapes` and where it enters and leaves it.
///
/// - **Ahead:** of the zones the ray from `pos` along `dir` enters between `from` and `to` metres
///   along it, the one entered nearest (ties within [`SAME_POINT_M`] go to the first zone).
/// - **Inside already** (`inside`: how far along the ray the point is where the round was put
///   among the zones that hold it: where it left the zone before, or 0 where it starts inside
///   the body, after a plate turned it or where it broke up, as a fragment starts where the
///   round broke). A zone whose capsule holds that point was entered behind it while the round
///   was elsewhere, and the round is in it now: it is entered at that point ([`from_inside`])
///   and goes on to the zone's own exit. Of the zones that hold the point the one the round
///   leaves first comes first (ties by place in `shapes`: [`leaves_first`]), and before
///   anything ahead of it. The zone just left does not hold the point: its exit is the point.
///   A zone left before that holds it (the thorax around a small zone it was taken into) and is
///   entered again. Where the round starts inside the body the zones it starts in are the ones
///   that hold the point (a ray that starts inside a shape reports its entry at 0).
fn nearest_zone(
    shapes: &[ZoneShape<'_>],
    pos: [f64; 3],
    dir: [f64; 3],
    from: f64,
    to: f64,
    inside: Option<f64>,
) -> Option<(usize, Cut)> {
    let mut ahead: Option<(f64, usize, Cut)> = None;
    let mut held: Option<(f64, usize, Cut)> = None;
    for (i, z) in shapes.iter().enumerate() {
        let Some(cut) = ray::cut_capsule(pos, dir, z.a, z.b, z.radius) else {
            continue;
        };
        let t = cut.hit.distance_m;
        if t >= from - SAME_POINT_M
            && t <= to + SAME_POINT_M
            && ahead.as_ref().is_none_or(|(bt, _, _)| t < *bt)
        {
            ahead = Some((t, i, cut));
        }
        if let Some(s) = inside
            && (t < s - SAME_POINT_M || (s <= SAME_POINT_M && t <= SAME_POINT_M))
            && cut.exit.distance_m > s + SAME_POINT_M
            && held
                .as_ref()
                .is_none_or(|(bx, bi, _)| leaves_first(cut.exit.distance_m, i, *bx, *bi))
        {
            held = Some((cut.exit.distance_m, i, cut));
        }
    }
    if let (Some((_, i, cut)), Some(s)) = (held, inside) {
        return Some((
            i,
            Cut {
                hit: from_inside(s, dir)?,
                exit: cut.exit,
            },
        ));
    }
    ahead.map(|(_, i, cut)| (i, cut))
}

/// The nearest zone or plate the ray from `pos` along `dir` meets between `from` and `to`
/// metres along it, not counting the plates of `passed` (the round is behind them), and first a
/// zone that holds `inside`, the point where it left the zone before ([`nearest_zone`]). A
/// plate wins a tie: it lies over its zone. A plate is met from inside its shell only: a round
/// that is deeper in, in the tissue under the plates (the point of a round that broke up, or a
/// round a plate turned inside a vest of plates on several sides), has that plate behind it,
/// not ahead, and goes on to the zone.
#[allow(clippy::too_many_arguments)]
fn nearest(
    shapes: &[ZoneShape<'_>],
    plates: &[PlateShape<'_>],
    passed: &[usize],
    frame: &Frame,
    pos: [f64; 3],
    dir: [f64; 3],
    from: f64,
    to: f64,
    inside: Option<f64>,
) -> Option<Found> {
    let mut best: Option<(f64, Found)> = nearest_zone(shapes, pos, dir, from, to, inside)
        .map(|(i, cut)| (cut.hit.distance_m, Found::Zone(i, cut)));
    for (i, pl) in plates.iter().enumerate() {
        if passed.contains(&i) {
            continue;
        }
        if let Some(cut) = ray::cut_capsule(pos, dir, pl.a, pl.b, pl.radius + pl.thickness) {
            let t = cut.hit.distance_m;
            let point = ray::along(pos, dir, t);
            let in_shell =
                t > SAME_POINT_M || to_segment(point, pl.a, pl.b) >= pl.radius - SAME_POINT_M;
            if in_shell
                && t >= from - SAME_POINT_M
                && t <= to + SAME_POINT_M
                && best.as_ref().is_none_or(|(bt, _)| t <= *bt)
                && pl.covers(frame, point)
            {
                best = Some((t, Found::Plate(i, cut)));
            }
        }
    }
    best.map(|(_, found)| found)
}

/// Whether a round leaves the zone at place `a` before the zone at place `b` (their exits
/// `x` and `y` metres along its way): by the exit, and of exits that are one point ([
/// `SAME_POINT_M`]), by place in `shapes`. The rule wherever the round is in one of several
/// zones: it is in the one it leaves first ([`nearest_zone`], [`within`]).
fn leaves_first(x: f64, a: usize, y: f64, b: usize) -> bool {
    x < y - SAME_POINT_M || (x <= y + SAME_POINT_M && a < b)
}

/// The first surface that lies strictly within the stretch a round has ahead from `t` (where
/// it entered the zone at place `here`, which it leaves at `exit`) to `t + end` (the zone's
/// exit, or where its depth runs out): a zone it enters there and is in from there, or a
/// plate's shell entered from outside (the side plate over the abdomen, under the arm), on a
/// side and in a band the plate covers. Its distance along the ray; of a zone and a shell at
/// one point the shell, as a plate lies over its zone. [`nearest`] looks for what is next from
/// where the round was last searched, past the exit of the zone it is in, so a surface the
/// round came upon inside that zone's own chord was crossed without being met.
///
/// A zone entered within the stretch is one the round is in from its entry: of the zones that
/// hold that point (the one it is in and the zones entered there) the one it leaves first. Not
/// the zone the round is in, whose entry is `t`, nor one of its own shape (the same entry); one
/// the round leaves after the zone it is in (the abdomen, whose outline a side shot crosses
/// 9 mm before the arm that hangs over it ends) does not end the stretch: it is entered where
/// the round leaves that zone, as it was. So a zone wholly inside another along the way is
/// entered at its entry, and a zone it only passes into is not.
#[allow(clippy::too_many_arguments)]
fn within(
    shapes: &[ZoneShape<'_>],
    plates: &[PlateShape<'_>],
    behind: &[usize],
    frame: &Frame,
    pos: [f64; 3],
    dir: [f64; 3],
    t: f64,
    end: f64,
    here: usize,
    exit: f64,
) -> Option<f64> {
    let to = t + end;
    // The nearest entry of another zone within the stretch, and whether the round is in that
    // zone from there: of the zones entered at that point and the one it is in, the first it
    // leaves. (A zone entered and left before holds nothing there; one entered before that
    // still holds it was passed at its entry because the round leaves the zone it is in
    // first, and so loses to it here too.)
    let mut entered: Option<f64> = None;
    for z in shapes.iter() {
        let Some(cut) = ray::cut_capsule(pos, dir, z.a, z.b, z.radius) else {
            continue;
        };
        let s = cut.hit.distance_m;
        if s > t + SAME_POINT_M && s <= to - SAME_POINT_M && entered.is_none_or(|b| s < b) {
            entered = Some(s);
        }
    }
    let mut zone = None;
    if let Some(s) = entered {
        let mut first = (exit, here);
        for (j, z) in shapes.iter().enumerate() {
            let Some(cut) = ray::cut_capsule(pos, dir, z.a, z.b, z.radius) else {
                continue;
            };
            if (cut.hit.distance_m - s).abs() <= SAME_POINT_M
                && leaves_first(cut.exit.distance_m, j, first.0, first.1)
            {
                first = (cut.exit.distance_m, j);
            }
        }
        if first.1 != here {
            zone = Some(s);
        }
    }
    let mut shell: Option<f64> = None;
    for (i, pl) in plates.iter().enumerate() {
        if behind.contains(&i) {
            continue;
        }
        let Some(cut) = ray::cut_capsule(pos, dir, pl.a, pl.b, pl.radius + pl.thickness) else {
            continue;
        };
        let s = cut.hit.distance_m;
        let point = ray::along(pos, dir, s);
        let in_shell =
            s > SAME_POINT_M || to_segment(point, pl.a, pl.b) >= pl.radius - SAME_POINT_M;
        if in_shell
            && s > t + SAME_POINT_M
            && s <= to - SAME_POINT_M
            && shell.is_none_or(|b| s <= b)
            && pl.covers(frame, point)
        {
            shell = Some(s);
        }
    }
    match (zone, shell) {
        (Some(z), Some(p)) => Some(z.min(p)),
        (one, none) => one.or(none),
    }
}

/// The round `p` met the capsule of the character `entity` at `pos` + `dir * t_c`, where the
/// body's capsule starts (`t_c` is where [`super::combat::impact`] found it) and it was going
/// `speed` metres per second. Walks it through the zones and plates of the body:
/// [`Met::Stops`] when its flight ends there (the struck surface, with the wound to write), or
/// [`Met::GoesOn`] when it leaves the body and flies on (the events of what it passed are in
/// `events`). `None` when the body cannot be measured: the round stops in the capsule as it
/// always did. The plates that wear are read from `wear`, and what this round made them take
/// is written into it as the walk goes ([`crate::wear`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn meet(
    field: &Field,
    p: &mut Projectile,
    entity: &Entity,
    posture: &Posture,
    pos: [f64; 3],
    dir: [f64; 3],
    speed: f64,
    events: &mut Vec<EventKind>,
    wear: &mut std::collections::BTreeMap<EntityId, WornPlates>,
) -> Option<Met> {
    let character = entity.character()?;
    let frame = Frame::of_body(
        entity.position,
        entity.rotation_y_deg,
        character,
        posture,
        field.place(entity.id),
    )?;
    let zones = entity.zones();
    let mut shapes: Vec<ZoneShape<'_>> = zones
        .iter()
        .filter_map(|zone| {
            let (a, b, radius) = frame.zone_capsule(zone)?;
            Some(ZoneShape {
                zone,
                a,
                b,
                radius,
                width: zone.radius * frame.r,
            })
        })
        .collect();
    // A plate takes its thickness off the zone it covers (at most half its radius): the zone
    // shrinks by the thickest plate over it, and each plate is a shell from its own inner
    // surface up to the zone's own capsule. So armour never makes the body larger than the
    // capsule the round was tested against.
    let worn: Vec<(usize, f64, &Plate, usize)> = entity
        .plates()
        .into_iter()
        .flat_map(|w| w.plates.iter().enumerate())
        .filter_map(|(place, plate)| {
            // A plate that failed is not there for a round: the zone under it is met as if
            // the character wore nothing there, at its own size.
            if wear
                .get(&entity.id)
                .and_then(|w| w.get(place))
                .is_some_and(|worn| worn.failed)
            {
                return None;
            }
            let zone = shapes.iter().position(|s| s.zone.name == plate.zone)?;
            let radius = shapes.get(zone)?.radius;
            Some((zone, plate.thickness_m.min(0.5 * radius), plate, place))
        })
        .collect();
    let lost = |zone: usize| {
        worn.iter()
            .filter(|(z, _, _, _)| *z == zone)
            .map(|(_, t, _, _)| *t)
            .fold(0.0f64, f64::max)
    };
    for (i, shape) in shapes.iter_mut().enumerate() {
        shape.radius -= lost(i);
    }
    let plates: Vec<PlateShape<'_>> = worn
        .iter()
        .filter_map(|(zone, thickness, plate, place)| {
            let s = shapes.get(*zone)?;
            Some(PlateShape {
                plate,
                sides: &plate.facing,
                material: field.world.material(&plate.material),
                a: s.a,
                b: s.b,
                radius: s.radius + lost(*zone) - thickness,
                thickness: *thickness,
                zone: *zone,
                place: *place,
                band: (
                    s.zone.from * frame.length,
                    (s.zone.to - s.zone.from) * frame.length,
                ),
            })
        })
        .collect();
    if shapes.is_empty() {
        return None;
    }
    let id = entity.id;
    let mut wound = Wound::new(id);
    let mut pos = pos;
    let mut dir = dir;
    // The speed it entered the body with: what the chance of breaking up is drawn for.
    let entry_speed = speed;
    let mut speed = speed;
    let mut energy = 0.5 * p.mass_kg * speed * speed;
    // The tissue it has gone through in this body: where a round that breaks up is on its
    // way to the break.
    let mut tissue = 0.0f64;
    // How much of its depth in tissue the round has left, from what it spent in bodies before
    // (`None`: it stops in the first zone).
    let mut left = p.tissue_left_m;
    let mut used = 0.0;
    let mut surfaces = 0usize;
    let mut passed = 0usize;
    // The plates the round is behind already: from inside their shell it would meet them again.
    let mut behind: Vec<usize> = Vec::new();
    'body: while let Some(body) = ray::cut_capsule(pos, dir, frame.a, frame.b, frame.r) {
        let (t_in, t_out) = (body.hit.distance_m, body.exit.distance_m);
        // The point where the round was put among the zones that hold it (`None` until it
        // leaves one): a zone holding it is entered there, and the next is looked for from
        // just beyond it. The first search starts at the capsule's surface; one inside the
        // body, after a plate turned it or where it broke up, starts at 0 among the zones
        // that hold that point (the one it leaves first); one that follows a surface met
        // within a zone's stretch starts at that surface.
        let mut inside: Option<f64> = (surfaces > 0).then_some(0.0);
        let start = if surfaces == 0 { t_in } else { 0.0 };
        let mut from = start;
        while let Some(found) = nearest(
            &shapes, &plates, &behind, &frame, pos, dir, from, t_out, inside,
        ) {
            surfaces += 1;
            let exhausted = surfaces > MAX_BODY_SURFACES;
            match found {
                Found::Plate(i, cut) => {
                    let pl = plates.get(i)?;
                    let plate = pl.plate;
                    let zone = shapes.get(pl.zone)?.zone;
                    let t = cut.hit.distance_m;
                    let point = ray::along(pos, dir, t);
                    let normal = cut.hit.normal;
                    // A stopped round: the blow of the blow, a stated share; no zone rule,
                    // no limb.
                    fn blunt(
                        id: EntityId,
                        zone: &HitZone,
                        plate: &str,
                        at: ([f64; 3], [f64; 3], f64, f64),
                        depth_m: Option<f64>,
                        plate_wear: Option<(f64, bool)>,
                        wound: &mut Wound,
                    ) -> Met {
                        let (point, normal, speed, energy) = at;
                        wound.zone = Some(zone.name.clone());
                        if energy.is_finite() {
                            wound.damage += energy * BLUNT_SHARE * zone.damage;
                        }
                        Met::Stops(Struck {
                            target: Some(id),
                            attachment: None,
                            point,
                            normal,
                            speed_mps: speed,
                            energy_j: energy,
                            material: Some(plate.to_owned()),
                            depth_m,
                            zone: Some(zone.name.clone()),
                            plate: Some(plate.to_owned()),
                            plate_wear: plate_wear.map(|(wear, _)| wear),
                            plate_failed: plate_wear.map(|(_, failed)| failed),
                            wound: Some(std::mem::replace(wound, Wound::new(id))),
                        })
                    }
                    // (A round that starts inside a plate, at distance 0, has already gone in.)
                    if let Some(material) = pl.material
                        && !exhausted
                        && t > 0.0
                        && grazes(dir, normal, material.ricochet_deg)
                    {
                        let (bounced, share) = bounce(dir, normal);
                        if share > 0.0 {
                            let speed_out = speed * share;
                            let mut rng = p.draws(field.world.seed, LABEL_RICOCHET);
                            let turned =
                                away_from(turn(&mut rng, RICOCHET_SCATTER_MRAD, bounced), normal);
                            events.push(EventKind::Ricochet {
                                projectile: p.id,
                                shooter: p.shooter,
                                target: Some(id),
                                point,
                                normal,
                                material: Some(plate.material.clone()),
                                entry_speed_mps: speed,
                                entry_energy_j: energy,
                                speed_mps: speed_out,
                                energy_j: 0.5 * p.mass_kg * speed_out * speed_out,
                                direction: turned,
                            });
                            upset(p);
                            return Some(Met::GoesOn {
                                used: used + t,
                                point: ray::along(point, normal, SURFACE_SKIN_M),
                                dir: turned,
                                speed: speed_out,
                                wound,
                            });
                        }
                    }
                    // The path through the plate: up to the zone where the ray enters it, else
                    // through the shell.
                    let core = ray::cut_capsule(pos, dir, pl.a, pl.b, pl.radius)
                        .map(|c| c.hit.distance_m)
                        .filter(|t_core| *t_core >= t)
                        .unwrap_or(cut.exit.distance_m)
                        .min(cut.exit.distance_m);
                    let chord = (core - t).max(0.0);
                    // What the plate has left where this round lands: a plate that wears
                    // ([`crate::wear`]) lost effective thickness around its earlier hits, and
                    // the round goes through the share of the chord that is left; any other
                    // plate is whole.
                    // (Nothing of this is computed for a plate whose material does not wear.)
                    let rule = pl.material.and_then(|m| m.wear.as_ref());
                    let damaged = rule.map(|rule| {
                        let spot = Spot::of(&frame, point);
                        let left = match wear.get(&id).and_then(|w| w.get(pl.place)) {
                            Some(record) => record.left_at(spot, plate, rule, frame.length),
                            None => 1.0,
                        };
                        (rule, spot, left)
                    });
                    let left = damaged.map_or(1.0, |(_, _, left)| left);
                    // A round out of surfaces, or one not described for materials, stops here.
                    let described = if exhausted {
                        None
                    } else {
                        p.diameter_mm.map(front_mm2).zip(pl.material)
                    };
                    match described {
                        Some((front, material)) => {
                            let passage = penetrate::passage(
                                material,
                                p.penetrator,
                                front,
                                energy,
                                chord * left,
                            );
                            // What the plate took of the round goes into its record: it may
                            // be the hit that made it fail. (Its wear after the hit, whether
                            // it failed, and `Some` only for a plate that wears.)
                            let after = damaged.map(|(rule, spot, _)| {
                                let absorbed_j = match passage {
                                    penetrate::Passage::Stops { .. } => energy,
                                    penetrate::Passage::Exits { energy_out_j } => {
                                        (energy - energy_out_j).max(0.0)
                                    }
                                };
                                let record = wear.entry(id).or_default().entry(pl.place, plate);
                                let failed_now =
                                    record.take_hit(rule, absorbed_j, spot, frame.length);
                                (
                                    record.wear(plate, rule, Some(frame.length)),
                                    record.failed,
                                    failed_now,
                                    record.absorbed_j,
                                )
                            });
                            let failed_now = |events: &mut Vec<EventKind>| {
                                if let Some((_, _, true, absorbed_j)) = after {
                                    events.push(EventKind::PlateFailed {
                                        projectile: p.id,
                                        shooter: p.shooter,
                                        target: id,
                                        zone: zone.name.clone(),
                                        plate: plate.material.clone(),
                                        absorbed_j,
                                        fails_after_j: rule
                                            .and_then(|r| r.fails_after_j)
                                            .unwrap_or(0.0),
                                    });
                                }
                            };
                            // The back of the plate, where the round's way meets it: where
                            // its spall leaves from.
                            let back = ray::along(pos, dir, core);
                            match passage {
                                penetrate::Passage::Stops { depth_m } => {
                                    let at = (point, normal, speed, energy);
                                    failed_now(events);
                                    // The spall of the plate comes before the round's own
                                    // `hit`, as what happens in the body comes first.
                                    if let Some(rule) = material.spall.as_ref() {
                                        spall(
                                            field, p, id, plate, zone, rule, back, dir, energy,
                                            true, &shapes, &frame, &mut wound, events,
                                        );
                                    }
                                    return Some(blunt(
                                        id,
                                        zone,
                                        &plate.material,
                                        at,
                                        Some(depth_m),
                                        after.map(|(wear, failed, _, _)| (wear, failed)),
                                        &mut wound,
                                    ));
                                }
                                penetrate::Passage::Exits { energy_out_j } => {
                                    let speed_out = (2.0 * energy_out_j / p.mass_kg).sqrt();
                                    let mut rng = p.draws(field.world.seed, LABEL_DEFLECTION);
                                    let cone = (material.deflect_mrad_per_m * chord)
                                        .min(MAX_DEFLECTION_MRAD);
                                    let turned = turn(&mut rng, cone, dir);
                                    let exit = ray::along(pos, dir, core);
                                    events.push(EventKind::Penetrate {
                                        projectile: p.id,
                                        shooter: p.shooter,
                                        target: id,
                                        point,
                                        exit,
                                        normal,
                                        material: Some(plate.material.clone()),
                                        zone: Some(zone.name.clone()),
                                        thickness_m: chord * left,
                                        entry_speed_mps: speed,
                                        entry_energy_j: energy,
                                        speed_mps: speed_out,
                                        energy_j: energy_out_j,
                                    });
                                    failed_now(events);
                                    if let Some(rule) = material.spall.as_ref() {
                                        spall(
                                            field,
                                            p,
                                            id,
                                            plate,
                                            zone,
                                            rule,
                                            back,
                                            dir,
                                            (energy - energy_out_j).max(0.0),
                                            false,
                                            &shapes,
                                            &frame,
                                            &mut wound,
                                            events,
                                        );
                                    }
                                    upset(p);
                                    behind.push(i);
                                    // It goes on from the plate's far side into the body.
                                    used += core;
                                    pos = ray::along(exit, turned, SURFACE_SKIN_M);
                                    dir = turned;
                                    speed = speed_out;
                                    energy = energy_out_j;
                                    continue 'body;
                                }
                            }
                        }
                        None => {
                            let at = (point, normal, speed, energy);
                            return Some(blunt(
                                id,
                                zone,
                                &plate.material,
                                at,
                                None,
                                None,
                                &mut wound,
                            ));
                        }
                    }
                }
                Found::Zone(i, cut) => {
                    let zone = shapes.get(i)?.zone;
                    let t = cut.hit.distance_m;
                    let chord = (cut.exit.distance_m - t).max(0.0);
                    // **A surface within the stretch.** Before the round's way in this zone
                    // ends (the zone's exit, or where its depth runs out) it may come upon a
                    // surface that lies there: a plate's shell entered from outside (the
                    // shell of a side plate over the abdomen lies in the 9 mm where the arm
                    // hangs over the abdomen) or a zone entered there (a small zone inside
                    // the thorax, if the round is in it from its entry: it leaves that zone
                    // before this one). The stretch ends there ([`within`]), the zone is paid
                    // for that piece, and what lies there is looked for from that point, as if
                    // the round had come upon it from outside; where it leaves a zone it was
                    // taken into there, the zone it interrupted holds that point and is
                    // entered again. A round without a depth stops in the first zone as it did.
                    let end = left.map_or(chord, |depth| depth.min(chord));
                    let surface = if exhausted || left.is_none() {
                        None
                    } else {
                        within(
                            &shapes,
                            &plates,
                            &behind,
                            &frame,
                            pos,
                            dir,
                            t,
                            end,
                            i,
                            cut.exit.distance_m,
                        )
                    };
                    let stop_at = surface.map_or(end, |s| (s - t).max(0.0));
                    // The round stops `depth` into this zone with all it has left.
                    fn stop(
                        p: &Projectile,
                        id: EntityId,
                        zone: &HitZone,
                        at: ([f64; 3], [f64; 3], f64, f64),
                        depth: f64,
                        wound: &mut Wound,
                    ) -> Met {
                        let (point, normal, speed, energy) = at;
                        wound.hit(zone, energy, depth, p.tissue_depth_m);
                        Met::Stops(Struck {
                            target: Some(id),
                            attachment: None,
                            point,
                            normal,
                            speed_mps: speed,
                            energy_j: energy,
                            material: None,
                            depth_m: Some(depth),
                            zone: Some(zone.name.clone()),
                            plate: None,
                            plate_wear: None,
                            plate_failed: None,
                            wound: Some(std::mem::replace(wound, Wound::new(id))),
                        })
                    }
                    // **The break.** A round that breaks up does so `after_depth_m` of tissue
                    // into this body, inside a zone it still has tissue to go (`stop_at`),
                    // by a draw for the speed it entered the body with. It leaves what it
                    // leaves up to there, its base spreads through the zones round about,
                    // and the point goes on from there as the round it was, with `point_share`
                    // of the energy and the depth it had left.
                    if !exhausted
                        && !p.fragmented
                        && let Some(f) = p.fragmentation.clone()
                    {
                        let into = (f.after_depth_m - tissue).max(0.0);
                        if into < stop_at {
                            let drawn = p.draws(field.world.seed, LABEL_FRAGMENTATION);
                            if drawn.fork(DRAW_BREAK).unit() < chance_of(&f, entry_speed) {
                                let before = energy * into / left.unwrap_or(chord);
                                wound.hit(zone, before, into, left);
                                energy = (energy - before).max(0.0);
                                // It spent `into` of its depth to get here: the point has the
                                // rest, as a round that passed a zone has.
                                if let Some(depth) = left {
                                    left = Some((depth - into).max(0.0));
                                    p.tissue_left_m = left;
                                }
                                let speed_at_break = (2.0 * energy / p.mass_kg).sqrt();
                                let at_break = ray::along(pos, dir, t + into);
                                p.fragmented = true;
                                let count = f.fragments;
                                let each = (1.0 - f.point_share) * energy / f64::from(count);
                                // A cone as wide as `spread_m` at `fragment_depth_m` along a
                                // fragment's way: its sine is the ratio, the turn a tangent.
                                let cone_mrad =
                                    (f.spread_m / f.fragment_depth_m).pasin().ptan() * 1000.0;
                                let mut gone: Vec<Vec<String>> = Vec::new();
                                let mut exit_j: Vec<f64> = Vec::new();
                                for i in 0..count {
                                    let mut rng = drawn.fork(DRAW_FRAGMENT).fork(u64::from(i));
                                    let turned = turn(&mut rng, cone_mrad, dir);
                                    let (through, carried) = walk_fragment(
                                        &shapes,
                                        &frame,
                                        at_break,
                                        turned,
                                        each,
                                        f.fragment_depth_m,
                                        &mut wound,
                                    );
                                    gone.push(through);
                                    exit_j.push(carried);
                                }
                                energy *= f.point_share;
                                speed = (2.0 * energy / p.mass_kg).sqrt();
                                events.push(EventKind::Fragment {
                                    projectile: p.id,
                                    shooter: p.shooter,
                                    target: id,
                                    point: at_break,
                                    zone: zone.name.clone(),
                                    fragments: count,
                                    entry_speed_mps: entry_speed,
                                    speed_mps: speed_at_break,
                                    zones: gone,
                                    exit_j,
                                });
                                used += t + into;
                                pos = ray::along(at_break, dir, SURFACE_SKIN_M);
                                continue 'body;
                            }
                        }
                    }
                    match left {
                        // It has depth to spare: it leaves the stretch with what is left.
                        Some(depth) if stop_at < depth && !exhausted => {
                            if let Some(shape) = shapes.get(i) {
                                break_bone(
                                    shape,
                                    pos,
                                    dir,
                                    Way {
                                        from: t,
                                        to: t + stop_at,
                                        entry_j: energy,
                                        depth: left,
                                    },
                                    &mut wound,
                                    events,
                                );
                            }
                            let deposited = energy * stop_at / depth;
                            wound.hit(zone, deposited, stop_at, left);
                            tissue += stop_at;
                            let energy_out = (energy - deposited).max(0.0);
                            let speed_out = (2.0 * energy_out / p.mass_kg).sqrt();
                            events.push(EventKind::Penetrate {
                                projectile: p.id,
                                shooter: p.shooter,
                                target: id,
                                point: ray::along(pos, dir, t),
                                exit: ray::along(pos, dir, t + stop_at),
                                normal: cut.hit.normal,
                                material: None,
                                zone: Some(zone.name.clone()),
                                thickness_m: stop_at,
                                entry_speed_mps: speed,
                                entry_energy_j: energy,
                                speed_mps: speed_out,
                                energy_j: energy_out,
                            });
                            passed += 1;
                            energy = energy_out;
                            speed = speed_out;
                            left = Some(depth - stop_at);
                            // What it has left it brings into the next body.
                            p.tissue_left_m = left;
                            // Its way in this zone ended at a surface: the next is looked
                            // for from there. Else it is in whatever zones hold the point it
                            // leaves by: the next is entered there.
                            match surface {
                                Some(s) => {
                                    inside = None;
                                    from = s;
                                }
                                None => {
                                    inside = Some(cut.exit.distance_m);
                                    from = cut.exit.distance_m + SURFACE_SKIN_M;
                                }
                            }
                        }
                        // Out of tissue (or of surfaces): it stops where the depth runs out.
                        _ => {
                            let depth = if exhausted {
                                0.0
                            } else {
                                left.unwrap_or(chord)
                            };
                            let depth = depth.min(chord);
                            if let Some(shape) = shapes.get(i) {
                                break_bone(
                                    shape,
                                    pos,
                                    dir,
                                    Way {
                                        from: t,
                                        to: t + depth,
                                        entry_j: energy,
                                        depth: left,
                                    },
                                    &mut wound,
                                    events,
                                );
                            }
                            let at = (ray::along(pos, dir, t), cut.hit.normal, speed, energy);
                            return Some(stop(p, id, zone, at, depth, &mut wound));
                        }
                    }
                }
            }
        }
        // Nothing more in the body along its way: it leaves the capsule and flies on.
        if passed > 0 {
            // A round that went through tissue tumbles, as through a wall.
            upset(p);
        }
        return Some(Met::GoesOn {
            used: used + t_out,
            point: ray::along(pos, dir, t_out + SURFACE_SKIN_M),
            dir,
            speed,
            wound,
        });
    }
    // Inside after a plate turned it the capsule could no longer be measured: it leaves from
    // where it is.
    Some(Met::GoesOn {
        used,
        point: pos,
        dir,
        speed,
        wound,
    })
}

/// The spall of a plate of a material that says it spalls ([`Spall`]; `docs/design/ballistics.md`,
/// *Spall*): the round stopped in the plate (`stopped`) or went through it and left
/// `absorbed_j` joules in it. `fragments` pieces leave the back of the plate at `back`, where
/// the round's way meets it, each with the mass and the speed of the block, so the energy
/// `1/2 m v^2`; never more in all than the round left in the plate, so a round that barely
/// slowed takes less material with it. Each is turned by its own draw (the world's seed,
/// [`LABEL_SPALL`], `Projectile::draws`, the fragment's number) in a cone of
/// `cone_deg` about the round's `dir`, and is walked from the back of the plate through the
/// zones of the body for `depth_m` of tissue, as a fragment of a round that broke up is
/// ([`walk_fragment`]): the zone behind the plate, and whatever lies further along its way,
/// takes its share by every rule of a zone, and it meets no plate. What each went through and
/// what it carried out are said on a `spall` event. Nothing is kept: a world without the
/// block hashes as it did, and the spall moves the hash only through what it costs the body.
#[allow(clippy::too_many_arguments)]
fn spall(
    field: &Field,
    p: &Projectile,
    id: EntityId,
    plate: &Plate,
    zone: &HitZone,
    rule: &Spall,
    back: [f64; 3],
    dir: [f64; 3],
    absorbed_j: f64,
    stopped: bool,
    shapes: &[ZoneShape<'_>],
    frame: &Frame,
    wound: &mut Wound,
    events: &mut Vec<EventKind>,
) {
    let count = rule.fragments;
    if count == 0 || !(absorbed_j.is_finite() && absorbed_j > 0.0) {
        return;
    }
    let stated = 0.5 * rule.mass_kg * rule.speed_mps * rule.speed_mps;
    let cap = absorbed_j / f64::from(count);
    let each = if stated.is_finite() {
        stated.min(cap)
    } else {
        cap
    };
    if !(each.is_finite() && each > 0.0) {
        return;
    }
    // The speed of what each fragment is: the block's own where the cap did not bind, else
    // what its energy and mass say.
    let speed_mps = if each < stated || !stated.is_finite() {
        let of_its_energy = (2.0 * each / rule.mass_kg).sqrt();
        if of_its_energy.is_finite() && of_its_energy > 0.0 {
            of_its_energy
        } else {
            rule.speed_mps
        }
    } else {
        rule.speed_mps
    };
    let cone_mrad = deg_to_rad(rule.cone_deg) * 1000.0;
    let drawn = p.draws(field.world.seed, LABEL_SPALL);
    let mut gone: Vec<Vec<String>> = Vec::with_capacity(count as usize);
    let mut exit_j: Vec<f64> = Vec::with_capacity(count as usize);
    for i in 0..count {
        let mut rng = drawn.fork(DRAW_SPALL).fork(u64::from(i));
        let turned = turn(&mut rng, cone_mrad, dir);
        let from = ray::along(back, turned, SURFACE_SKIN_M);
        let (through, carried) =
            walk_fragment(shapes, frame, from, turned, each, rule.depth_m, wound);
        gone.push(through);
        exit_j.push(carried);
    }
    events.push(EventKind::Spall {
        projectile: p.id,
        shooter: p.shooter,
        target: id,
        point: back,
        zone: zone.name.clone(),
        plate: plate.material.clone(),
        stopped,
        fragments: count,
        mass_kg: rule.mass_kg,
        speed_mps,
        energy_j: each,
        zones: gone,
        exit_j,
    });
}

/// Walks one fragment of a round that broke at `from` along `dir`, with `energy` joules and
/// `depth` metres of tissue to go, through the zones of the body (`shapes`, within its
/// capsule): each zone it meets takes the share of its path of the depth the fragment has
/// left, as a round's zone takes of a round, and all it has where its depth runs out, and
/// costs the body what that zone costs. It stops where its depth runs out, where no zone lies
/// further along its way, or at the body's capsule: it never leaves the body as a projectile
/// and meets no plate ([`nearest_zone`]). Its zones are the round's rule: where it starts, and
/// where it leaves a zone, it is in the one it leaves first of the zones that hold that point
/// ([`nearest_zone`] with the point it is at). The zones it went through, in order, and what it
/// still had, joules, where its way ended outside a zone: carried out of the body's zones,
/// not left in them.
fn walk_fragment(
    shapes: &[ZoneShape<'_>],
    frame: &Frame,
    from: [f64; 3],
    dir: [f64; 3],
    mut energy: f64,
    depth: f64,
    wound: &mut Wound,
) -> (Vec<String>, f64) {
    let mut zones = Vec::new();
    let mut pos = from;
    // Of its depth spent, and of the zones it may still meet (the bound of a round).
    let mut gone = 0.0;
    let mut budget = MAX_BODY_SURFACES;
    while gone < depth && energy > 0.0 && budget > 0 {
        let Some(body) = ray::cut_capsule(pos, dir, frame.a, frame.b, frame.r) else {
            break;
        };
        let reach = depth - gone;
        let to = body.exit.distance_m.min(reach);
        let Some((i, cut)) = nearest_zone(shapes, pos, dir, 0.0, to, Some(0.0)) else {
            break;
        };
        budget -= 1;
        let Some(zone) = shapes.get(i).map(|s| s.zone) else {
            break;
        };
        let t = cut.hit.distance_m;
        let ahead = reach - t;
        if ahead.is_nan() || ahead <= 0.0 {
            break;
        }
        let chord = (cut.exit.distance_m - t).max(0.0);
        let spent = chord.min(ahead);
        // The share of its path of the depth it has left here (`ahead`), as a round's zone
        // takes of a round: where its depth runs out (`spent` is all of `ahead`) it leaves
        // all it has, exactly. By the depth it started with, a fragment that crossed two
        // zones kept the rest to itself.
        let deposited = if spent >= ahead {
            energy
        } else {
            energy * spent / ahead
        };
        wound.hit(zone, deposited, spent, Some(depth));
        energy = (energy - deposited).max(0.0);
        zones.push(zone.name.clone());
        gone += t + spent;
        pos = ray::along(pos, dir, t + spent + SURFACE_SKIN_M);
    }
    (zones, energy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sim;
    use gamecraft_world::{
        Character, Component, EntityDraft, Health, Terrain, TerrainSource, World,
    };

    /// A flat world with one soldier standing on the ground, in a running simulation.
    fn soldier() -> (Sim, EntityId) {
        let mut world = World::new("bones", 7);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let id = world
            .add_entity(EntityDraft {
                name: "Soldier".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Health(Health::default()),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let mut sim = Sim::new(world).expect("a valid world");
        sim.step(2);
        (sim, id)
    }

    #[test]
    fn a_broken_bone_is_hashed_apart_from_a_limb_with_no_function_left() {
        // A leg spent by flesh wounds and a leg broken are both at no function; only the bone
        // is its own fact in the hash.
        let (mut spent, id) = soldier();
        let sound = spent.state_hash();
        spent
            .bodies
            .get_mut(&id)
            .expect("a body")
            .limbs
            .wound(Limb::LegRight, 1.0);
        let hash_spent = spent.state_hash();
        assert_ne!(hash_spent, sound, "the limb's function is hashed");
        let (mut broken, id) = soldier();
        let limbs = &mut broken.bodies.get_mut(&id).expect("a body").limbs;
        limbs.fracture(Limb::LegRight);
        assert_eq!(limbs.of(Limb::LegRight), 0.0);
        assert!(limbs.any_broken());
        assert_ne!(broken.state_hash(), hash_spent, "the bone is hashed too");
        // The same bone mended (nothing does it yet): the spent leg again, bit for bit.
        broken.bodies.get_mut(&id).expect("a body").limbs.broken[3] = false;
        assert_eq!(broken.state_hash(), hash_spent);
        // The flags and the ceiling follow the limbs they name.
        let limbs = Limbs::default();
        assert!(!limbs.any_broken() && limbs.broken().is_empty() && limbs.rise_ceiling().is_none());
        assert!(limbs.may_run(), "sound legs run");
        let mut limbs = Limbs::default();
        limbs.fracture(Limb::ArmLeft);
        assert_eq!(limbs.broken(), vec![Limb::ArmLeft]);
        assert_eq!(
            (limbs.arm_left, limbs.arms(), limbs.rise_ceiling()),
            (0.0, 0.0, None),
            "an arm does not keep the body down"
        );
        assert!(limbs.may_run(), "an arm does not stop a run");
        limbs.fracture(Limb::LegLeft);
        assert_eq!(
            limbs.rise_ceiling(),
            Some(crate::stance::broken_leg_upright())
        );
        assert!(!limbs.may_run(), "a broken leg does not run");
        // A broken limb stays broken whatever a later round costs it.
        limbs.wound(Limb::LegLeft, 0.5);
        assert!(limbs.is_broken(Limb::LegLeft));
        assert_eq!(limbs.leg_left, 0.0);
        assert_eq!(limbs.broken(), vec![Limb::ArmLeft, Limb::LegLeft]);
        // A splint raises a limb to its share and marks it; the bone stays broken, and a
        // splinted broken leg lets the body rise again (at that function). A limb that
        // works better keeps what it has; a later round costs it again, splint or not.
        let mut limbs = Limbs::default();
        limbs.fracture(Limb::LegRight);
        limbs.wound(Limb::ArmLeft, 0.2);
        assert_eq!(
            limbs.rise_ceiling(),
            Some(crate::stance::broken_leg_upright())
        );
        limbs.splint(Limb::LegRight, 0.5);
        assert_eq!(
            (limbs.leg_right, limbs.is_broken(Limb::LegRight)),
            (0.5, true)
        );
        assert!(limbs.is_splinted(Limb::LegRight));
        assert_eq!(limbs.splinted(), vec![Limb::LegRight]);
        assert_eq!(limbs.splint_flags(), [false, false, false, true]);
        assert_eq!(limbs.rise_ceiling(), None, "a splinted leg carries weight");
        assert!(
            !limbs.may_run(),
            "a splint holds the limb, it does not make the bone whole: no run"
        );
        // The same bone mended (nothing does it yet): the leg may run again.
        limbs.broken[3] = false;
        assert!(limbs.is_splinted(Limb::LegRight) && limbs.may_run());
        limbs.broken[3] = true;
        limbs.splint(Limb::ArmLeft, 0.5);
        assert_eq!(limbs.arm_left, 0.8, "above the share already");
        assert_eq!(limbs.splinted(), vec![Limb::ArmLeft, Limb::LegRight]);
        limbs.splint(Limb::LegRight, f64::NAN);
        assert_eq!(
            limbs.leg_right, 0.5,
            "a share that is not a number splints as it is"
        );
        limbs.splint(Limb::LegRight, 7.0);
        assert_eq!(limbs.leg_right, 1.0);
        limbs.wound(Limb::LegRight, 0.3);
        assert_eq!(limbs.leg_right, 0.7);
        assert!(limbs.is_broken(Limb::LegRight) && limbs.is_splinted(Limb::LegRight));
        limbs.fracture(Limb::LegLeft);
        assert_eq!(
            limbs.rise_ceiling(),
            Some(crate::stance::broken_leg_upright())
        );
    }

    /// The ends of a frame's axis in world vectors, to measure a placed point against.
    struct Ends {
        lower: [f64; 3],
        upper: [f64; 3],
    }

    /// Where a frame places the two ends of its axis (its own numbers, read back through
    /// `place`, so the test measures against the capsule and not against a second copy of the
    /// frame's maths).
    fn ends(frame: &Frame) -> Ends {
        let at = |between| frame.on_axis(between);
        Ends {
            lower: at(0.0),
            upper: at(1.0),
        }
    }

    #[test]
    fn a_spot_of_the_body_is_the_same_point_again_whatever_the_posture() {
        let c = Character::default();
        let standing = Frame::of([0.0; 3], 0.0, &c, &Posture::default())
            .expect("a standing body can be measured");
        // The capsule every world had: 1.8 m tall, 0.3 m wide, standing on the entity's
        // position: its axis runs from 0.3 m to 1.5 m.
        assert!((standing.length() - 1.8).abs() < 1e-12);
        assert!((standing.radius() - 0.3).abs() < 1e-12);
        let stand_ends = ends(&standing);
        assert_eq!(stand_ends.lower, [0.0, 0.3, 0.0]);
        assert_eq!(stand_ends.upper, [0.0, 1.5, 0.0]);
        // A round meets the front of the chest: 1.4 m up the body, the capsule's radius ahead
        // of the axis, on the side the body faces (north, -Z).
        let point = [0.0, 1.4, -0.3];
        let normal = [0.0, 0.0, -1.0];
        assert!(standing.holds(point, 0.005), "on the capsule");
        assert!(!standing.holds([0.0, 1.4, -0.25], 0.005), "inside it");
        assert!(!standing.holds([0.0, 1.4, -0.36], 0.005), "ahead of it");
        assert!(
            standing.holds([0.0, 1.4, -0.296], 0.005),
            "within the tolerance"
        );
        assert!(
            !standing.holds([0.0, 1.4, -0.29], 0.005),
            "not within half of it"
        );
        // The crown, a cap of the capsule: 0.12 m beside the axis, where the sphere is.
        let crown_y = 1.5 + (0.09_f64 - 0.0144).sqrt();
        assert!(standing.holds([0.0, 1.8, 0.0], 1e-9));
        assert!(standing.holds([0.12, crown_y, 0.0], 1e-9));
        assert!(
            !standing.holds([0.0, 1.799, 0.0], 1e-9),
            "just under the crown"
        );
        assert!(!standing.holds([f64::NAN, 0.0, 0.0], 1.0));
        assert!(!standing.holds([f64::INFINITY, 1.0, 0.0], 1.0));
        let spot = standing.spot(point).expect("a point of the capsule");
        // 1.1 m along an axis of 1.2 m: eleven twelfths of the way from the lower end to the
        // upper one; one radius out, to the front; and out of the chest.
        assert!(
            (spot.between - 11.0 / 12.0).abs() < 1e-12,
            "{}",
            spot.between
        );
        assert_eq!(spot.out, [0.0, 0.0, 1.0]);
        assert!((spot.radii - 1.0).abs() < 1e-12);
        // The same point in the world again, and the same way out: square to the body's side
        // where the round met it.
        let (back, out) = standing.place(&spot).expect("it can be placed");
        for k in 0..3 {
            assert!(
                (back[k] - point[k]).abs() < 1e-12,
                "{back:?} against {point:?}"
            );
            assert!((out[k] - normal[k]).abs() < 1e-12, "{out:?}");
        }
        // A point on the side, met from the side.
        let side = standing.spot([0.3, 1.0, 0.0]).expect("a side");
        assert!((side.between - 7.0 / 12.0).abs() < 1e-12);
        assert_eq!(side.out, [0.0, 1.0, 0.0]);
        let (side_at, side_out) = standing.place(&side).expect("placed");
        assert!((side_at[0] - 0.3).abs() < 1e-12 && (side_at[1] - 1.0).abs() < 1e-12);
        assert_eq!(side_out, [1.0, 0.0, 0.0]);
        // One on the crown, met from above: the upper end of the axis, one radius along the
        // body, and the way out along the body too.
        let crown = standing.spot([0.0, 1.8, 0.0]).expect("the crown");
        assert!((crown.between - 1.0).abs() < 1e-12);
        assert_eq!(crown.out, [1.0, 0.0, 0.0]);
        assert!((crown.radii - 1.0).abs() < 1e-12);
        let (crown_at, crown_out) = standing.place(&crown).expect("the crown placed");
        assert_eq!(crown_at, [0.0, 1.8, 0.0]);
        assert_eq!(crown_out, [0.0, 1.0, 0.0], "from the upper end of the axis");
        // One inside the body, the far side of a zone: less than a radius out, off the axis
        // the way the point is.
        let inside = standing.spot([0.1, 1.0, -0.05]).expect("inside");
        assert!((inside.radii - (0.0125_f64).sqrt() / 0.3).abs() < 1e-12);
        assert!(
            (inside.out[1] - 2.0 / (5.0_f64).sqrt()).abs() < 1e-12
                && (inside.out[2] - 1.0 / (5.0_f64).sqrt()).abs() < 1e-12,
            "{:?}",
            inside.out
        );
        // Placed as it is, it is the same point again, with the way out from the axis through
        // it. Brought out to the skin over it (a whole radius, the way it lies off the axis):
        // on the capsule, and the way out is the same direction still.
        let (inside_at, inside_out) = standing.place(&inside).expect("placed inside");
        assert!((inside_at[0] - 0.1).abs() < 1e-12 && (inside_at[2] + 0.05).abs() < 1e-12);
        assert!(
            (inside_out[0] - 2.0 / (5.0_f64).sqrt()).abs() < 1e-12
                && inside_out[1].abs() < 1e-12
                && (inside_out[2] + 1.0 / (5.0_f64).sqrt()).abs() < 1e-12,
            "{inside_out:?}"
        );
        let mut skin = inside;
        skin.radii = 1.0;
        let (skin_at, skin_out) = standing.place(&skin).expect("placed on the skin");
        assert!(standing.holds(skin_at, 1e-9), "{skin_at:?} on the capsule");
        assert!(
            (skin_at[0] - 0.3 * 2.0 / (5.0_f64).sqrt()).abs() < 1e-12
                && (skin_at[1] - 1.0).abs() < 1e-12
                && (skin_at[2] + 0.3 / (5.0_f64).sqrt()).abs() < 1e-12,
            "{skin_at:?}"
        );
        assert!((skin_out[0] - inside_out[0]).abs() < 1e-12);
        // Beyond the body: held at its edge.
        let far = BodySpot {
            between: 9.0,
            out: [1.0, 0.0, 0.0],
            radii: 30.0,
        };
        let (far_at, _) = standing.place(&far).expect("held");
        // Four shares past the upper end, four radii out: 0.3 + 4 x 1.2 + 4 x 0.3 m up.
        assert!((far_at[1] - 6.3).abs() < 1e-9, "{far_at:?}");
        assert!(far_at[0].abs() < 1e-12 && far_at[2].abs() < 1e-12);
        for bad_point in [[f64::NAN, 1.0, 0.0], [0.0, f64::INFINITY, 0.0]] {
            assert!(standing.spot(bad_point).is_none(), "{bad_point:?}");
        }
        // A point on the axis itself has no way off it, and a spot with no way off the axis
        // is nowhere.
        assert!(standing.spot([0.0, 1.0, 0.0]).is_none());
        assert!(
            standing
                .place(&BodySpot {
                    between: 0.5,
                    out: [1.0, 0.0, 0.0],
                    radii: 0.0,
                })
                .is_none()
        );

        // Lower stances and prone: the capsule shortens, then lies, thin and long. The spots
        // of the chest, the side and the crown are still exactly on the surface of that
        // capsule, as far between the ends of its axis, and their ways out point away from
        // the axis: in radii, so the chest is one thin radius out and not the standing 30 cm.
        for upright in [0.9, 0.7, 0.6, 0.45, 0.3, 0.1] {
            let posture = Posture {
                upright,
                lean: 0.0,
                ..Posture::default()
            };
            let frame = Frame::of([0.0; 3], 0.0, &c, &posture).expect("the body can be measured");
            let ends = ends(&frame);
            let axis = [
                ends.upper[0] - ends.lower[0],
                ends.upper[1] - ends.lower[1],
                ends.upper[2] - ends.lower[2],
            ];
            let axis_long = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
            for (taken, share) in [(&spot, spot.between), (&side, side.between), (&crown, 1.0)] {
                let (p, n) = frame.place(taken).expect("it can be placed");
                assert!(
                    frame.holds(p, 1e-9),
                    "on the capsule at upright {upright}: {p:?}"
                );
                // The point of the axis nearest to it: as far along as the spot says.
                let q = nearest_on(p, frame.a, frame.b);
                let v = sub(q, ends.lower);
                let along =
                    (v[0] * axis[0] + v[1] * axis[1] + v[2] * axis[2]) / (axis_long * axis_long);
                assert!(
                    (along - share).abs() < 1e-9,
                    "as far along the axis at upright {upright}: {along}"
                );
                let n_len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!((n_len - 1.0).abs() < 1e-9, "a unit normal: {n:?}");
                // Out of the surface: away from where the axis is nearest.
                let aside = sub(p, q);
                assert!(
                    n[0] * aside[0] + n[1] * aside[1] + n[2] * aside[2] > 0.0,
                    "the way out of the body at upright {upright}: {n:?} {aside:?}"
                );
            }
            // The inside point stays inside: less than a radius off, in a thinner capsule too.
            let (p, _) = frame.place(&inside).expect("placed");
            let q = nearest_on(p, frame.a, frame.b);
            let off = sub(p, q);
            assert!(
                dot(off, off).sqrt() < frame.r,
                "inside at upright {upright}"
            );
        }
        // Prone, the chest's spot is one prone radius in front of the body, and the front of a
        // body lying face down points at the ground.
        let prone = Frame::of(
            [0.0; 3],
            0.0,
            &c,
            &Posture {
                upright: 0.1,
                ..Posture::default()
            },
        )
        .expect("measured");
        let (p, n) = prone.place(&spot).expect("placed");
        assert!((n[1] + 1.0).abs() < 1e-9, "the chest faces down: {n:?}");
        // The axis lies a radius above the ground, and the front of the body one radius
        // below it: on the ground.
        assert!(p[1].abs() < 1e-9, "{p:?}");
        assert!(
            (prone.radius() - 0.09).abs() < 1e-9,
            "thin: {}",
            prone.radius()
        );
        // Turned: the same spot on a body turned 90 degrees, at (10, 0, 5), faces -X: the
        // mark is 30 cm that way from where it stands, and points out that way.
        let turned = Frame::of([10.0, 0.0, 5.0], 90.0, &c, &Posture::default()).expect("measured");
        let (p, n) = turned.place(&spot).expect("placed");
        assert!(
            (p[0] - 9.7).abs() < 1e-9 && (p[1] - 1.4).abs() < 1e-9,
            "{p:?}"
        );
        assert!(
            (p[2] - 5.0).abs() < 1e-9 && (n[0] + 1.0).abs() < 1e-9,
            "{p:?} {n:?}"
        );
        // A spot that is not a number, or whose ways have no direction, is placed nowhere.
        for broken in [
            BodySpot {
                between: f64::NAN,
                ..spot
            },
            BodySpot {
                radii: f64::INFINITY,
                ..spot
            },
            BodySpot {
                out: [0.0; 3],
                ..spot
            },
            BodySpot {
                out: [f64::NAN, 0.0, 1.0],
                ..spot
            },
            BodySpot {
                between: f64::NEG_INFINITY,
                ..spot
            },
        ] {
            assert!(standing.place(&broken).is_none(), "{broken:?}");
        }
    }
}
