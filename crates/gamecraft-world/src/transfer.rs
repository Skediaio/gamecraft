//! Transfer by a character, looting and the carried load (`docs/design/inventory.md`).
//!
//! A character moves an item between containers, picks one up from the ground or drops one
//! onto it. That is the game's move, not the game master's: it is checked for reach and state
//! when it is received ([`World::plan_transfer`]), it takes the `access_s` of the slot the item
//! leaves and of the slot it goes into, and it is checked again when it lands
//! ([`World::apply_transfer`]). Until then it waits in the character's `transfers`, in the
//! world, so it is part of the state and of the hash where it exists. The carried mass and what a
//! `load` curve makes of it live here too ([`World::load_report`]).
//!
//! Out of a container with endless stock a take lands a copy and the item stays
//! (`stock.rs`): every landing goes through [`World::move_into`] or [`World::take_out`].
//!
//! Pure functions of the world: no session, no clock; the tick a transfer lands is a number it
//! carries.

use crate::error::{Ctx, WorldError};
use crate::inventory::{Lootable, NESTING_MAX, check_tags, is_tag};
use crate::stock::Taken;
use crate::stowage::{Inside, MassNotes, Reason, Refusal, StowError};
use crate::{Component, Entity, EntityId, World};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How far a character reaches by default, metres from its eye.
pub const REACH_DEFAULT_M: f64 = 2.0;
/// The least a character's `reach_m` may be, metres.
pub const REACH_MIN_M: f64 = 0.1;
/// The most a character's `reach_m` may be, metres.
pub const REACH_MAX_M: f64 = 10.0;
/// The most transfers a character has under way, the running one included.
pub const TRANSFERS_MAX: usize = 8;
/// The most points a load curve has.
pub const LOAD_CURVE_MAX: usize = 32;
/// The most a point of a load curve may stand at, kilograms.
pub const LOAD_KG_MAX: f64 = 100_000.0;
/// The most a sway or fatigue factor may be.
pub const LOAD_FACTOR_MAX: f64 = 10.0;
/// The levels a walk up a chain of containers goes, however deep a document claims to be.
const CHAIN_CAP: usize = NESTING_MAX + 4;

fn one() -> f64 {
    1.0
}

/// One point of a load curve: the factors at `kg` counted kilograms.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoadPoint {
    /// The counted load, kilograms, 0 to 100000; strictly rising along the curve.
    pub kg: f64,
    /// What the walking and running speeds are multiplied by, 0 to 1. Default 1.
    #[serde(default = "one")]
    pub speed: f64,
    /// What the sway of the aim is multiplied by, 0 to 10. Default 1.
    #[serde(default = "one")]
    pub sway: f64,
    /// What the rate at which the held breath wears is multiplied by, 0 to 10. Default 1.
    #[serde(default = "one")]
    pub fatigue: f64,
}

/// The factors a load makes of speed, sway and fatigue.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LoadFactors {
    /// Times the walking and running speeds.
    pub speed: f64,
    /// Times the sway of the aim.
    pub sway: f64,
    /// Times the rate at which the held breath wears.
    pub fatigue: f64,
}

impl LoadFactors {
    /// No effect at all: what a character without a `load` has.
    pub const NONE: LoadFactors = LoadFactors {
        speed: 1.0,
        sway: 1.0,
        fatigue: 1.0,
    };
}

/// What the mass a character carries does to it (`docs/design/inventory.md`, *Weight*): a
/// piecewise linear curve in the counted load, clamped at its ends.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Load {
    /// Items with a tag in this list do not count (their own mass; what they hold does).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude_tags: Vec<String>,
    /// The points, 1 to 32, by rising `kg`.
    pub curve: Vec<LoadPoint>,
}

impl Load {
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        check_tags(ctx, "character.load.exclude_tags", &self.exclude_tags)?;
        if self.curve.is_empty() || self.curve.len() > LOAD_CURVE_MAX {
            return Err(ctx.invalid(
                "character.load.curve",
                format!("{} points", self.curve.len()),
                format!("1 to {LOAD_CURVE_MAX} points such as {{\"kg\": 20, \"speed\": 0.9}}"),
            ));
        }
        let mut before = f64::NEG_INFINITY;
        for (i, p) in self.curve.iter().enumerate() {
            let at = format!("character.load.curve[{i}]");
            ctx.range(format!("{at}.kg"), p.kg, 0.0, LOAD_KG_MAX, " kilograms")?;
            if p.kg <= before {
                return Err(ctx.invalid(
                    format!("{at}.kg"),
                    p.kg,
                    format!("the points rise: more than the {before} kg before it"),
                ));
            }
            before = p.kg;
            ctx.range(format!("{at}.speed"), p.speed, 0.0, 1.0, "")?;
            ctx.range(format!("{at}.sway"), p.sway, 0.0, LOAD_FACTOR_MAX, "")?;
            ctx.range(format!("{at}.fatigue"), p.fatigue, 0.0, LOAD_FACTOR_MAX, "")?;
        }
        Ok(())
    }

    /// The factors at `counted_kg`: linear between the points either side of it, those of the
    /// nearest end beyond them. No effect for a curve without points or a load that is not a
    /// number.
    pub fn factors(&self, counted_kg: f64) -> LoadFactors {
        let (Some(first), Some(last)) = (self.curve.first(), self.curve.last()) else {
            return LoadFactors::NONE;
        };
        let at = |p: &LoadPoint| LoadFactors {
            speed: p.speed,
            sway: p.sway,
            fatigue: p.fatigue,
        };
        if !counted_kg.is_finite() || counted_kg <= first.kg {
            return at(first);
        }
        if counted_kg >= last.kg {
            return at(last);
        }
        for pair in self.curve.windows(2) {
            let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            if counted_kg >= a.kg && counted_kg <= b.kg && b.kg > a.kg {
                let t = (counted_kg - a.kg) / (b.kg - a.kg);
                let mix = |x: f64, y: f64| x + (y - x) * t;
                return LoadFactors {
                    speed: mix(a.speed, b.speed),
                    sway: mix(a.sway, b.sway),
                    fatigue: mix(a.fatigue, b.fatigue),
                };
            }
        }
        at(last)
    }
}

/// What a character carries and what that does to it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LoadReport {
    /// Everything it carries, kilograms.
    pub mass_kg: f64,
    /// What counts towards the curve: the carried mass without the items the curve excludes.
    pub counted_kg: f64,
    /// Times the walking and running speeds.
    pub speed: f64,
    /// Times the sway of the aim.
    pub sway: f64,
    /// Times the rate at which the held breath wears.
    pub fatigue: f64,
}

/// What a transfer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferKind {
    /// An item from where it is to a slot.
    Move,
    /// An item from the ground to a slot.
    Pickup,
    /// An item from a slot onto the ground.
    Drop,
    /// An item from a slot, thrown out of the hand.
    Throw,
}

impl TransferKind {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            TransferKind::Move => "move",
            TransferKind::Pickup => "pickup",
            TransferKind::Drop => "drop",
            TransferKind::Throw => "throw",
        }
    }

    /// Whether the item leaves a slot for the world, where the physics takes it: a drop or
    /// a throw.
    pub fn releases(self) -> bool {
        matches!(self, TransferKind::Drop | TransferKind::Throw)
    }
}

/// How an item is thrown out of the hand (`inventory.throw`): how fast it leaves and the
/// point it goes by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemThrow {
    /// How fast it leaves the hand, metres per second.
    pub speed_mps: f64,
    /// A world point the throw goes by, from the hand; left out, the character's look.
    pub toward: Option<[f64; 3]>,
}

/// A slot of a container, by the container's id and the slot's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotRef {
    /// The container.
    pub container: EntityId,
    /// The slot's name.
    pub slot: String,
}

/// A transfer a character has under way: where it goes and the tick it lands in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    /// What it does.
    pub kind: TransferKind,
    /// The item.
    pub item: EntityId,
    /// Units of a stack that move; left out, the whole item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// The slot it goes into (a move or a pick up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<SlotRef>,
    /// Where it lands on the ground (a drop), world metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 3]>,
    /// How fast it leaves the hand (a throw), metres per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_mps: Option<f64>,
    /// A world point the throw goes by (a throw); left out, the character's look.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toward: Option<[f64; 3]>,
    /// The tick it lands in: it lands when the simulation reaches it.
    pub done_tick: u64,
}

pub(crate) fn validate_transfers(ctx: Ctx, transfers: &[Transfer]) -> Result<(), WorldError> {
    if transfers.len() > TRANSFERS_MAX {
        return Err(ctx.invalid(
            "character.transfers",
            format!("{} transfers", transfers.len()),
            format!("at most {TRANSFERS_MAX}"),
        ));
    }
    for (i, t) in transfers.iter().enumerate() {
        let at = format!("character.transfers[{i}]");
        if t.count == Some(0) {
            return Err(ctx.invalid(
                format!("{at}.count"),
                0,
                "a whole number from 1, or left out for the whole item",
            ));
        }
        match (t.kind, &t.to, &t.at) {
            (TransferKind::Drop, None, Some(p)) => {
                if p.iter().any(|v| !v.is_finite()) {
                    return Err(ctx.invalid(
                        format!("{at}.at"),
                        format!("{p:?}"),
                        "three finite numbers: x, y, z in metres",
                    ));
                }
            }
            (TransferKind::Throw, None, None) => {
                let Some(speed) = t.speed_mps else {
                    return Err(ctx.invalid(
                        format!("{at}.speed_mps"),
                        "left out",
                        "how fast the item leaves the hand, in metres per second",
                    ));
                };
                ctx.range(
                    format!("{at}.speed_mps"),
                    speed,
                    crate::limits::THROW_SPEED_MIN_MPS,
                    crate::limits::THROW_SPEED_MAX_MPS,
                    " metres per second",
                )?;
                if let Some(toward) = t.toward
                    && toward.iter().any(|v| !v.is_finite())
                {
                    return Err(ctx.invalid(
                        format!("{at}.toward"),
                        format!("{toward:?}"),
                        "three finite numbers: x, y, z in metres",
                    ));
                }
            }
            (TransferKind::Move | TransferKind::Pickup, Some(to), None) => {
                if !is_tag(&to.slot) {
                    return Err(ctx.invalid(
                        format!("{at}.to.slot"),
                        format!("{:?}", to.slot),
                        "a slot name of 1 to 64 of a-z, 0-9, `.`, `_` and `-`",
                    ));
                }
            }
            _ => {
                return Err(ctx.invalid(
                    at,
                    t.kind.name(),
                    "a drop has `at` and no `to`; a throw has `speed_mps` and `toward?`; a \
                     move or a pick up has `to` and no `at`",
                ));
            }
        }
    }
    Ok(())
}

/// A request for a transfer, before it is checked.
#[derive(Clone, Copy, Debug)]
pub struct TransferRequest<'a> {
    /// The character that acts.
    pub who: EntityId,
    /// What it does.
    pub kind: TransferKind,
    /// The item.
    pub item: EntityId,
    /// The slot it goes into: a move needs it, unless `count` splits a stack in its own slot
    /// ([`World::split_in_place`]); a pick up may leave it to the character's
    /// `pickup_order`; a drop has none.
    pub to: Option<(EntityId, &'a str)>,
    /// Units of a stack to move (a move only); left out, the whole item.
    pub count: Option<u32>,
    /// Where a drop lands, world metres.
    pub at: Option<[f64; 3]>,
    /// How a throw leaves the hand: its speed and the point it goes by.
    pub throw: Option<ItemThrow>,
}

/// What a transfer did when it landed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Applied {
    /// The item that moved: a new entity when a stack was split.
    pub item: EntityId,
    /// Where it was, when it was in a slot.
    pub from: Option<Inside>,
    /// Where it is now, when it is in a slot.
    pub to: Option<Inside>,
    /// Where it lies now, when it was dropped.
    pub position: Option<[f64; 3]>,
    /// The item that was copied, when the item came out of a container with endless stock
    /// (`crate::stock`): the copy is `item`, and this one stays where it was; `None` when the
    /// item itself moved (also for `units` split off a stack).
    pub copy_of: Option<EntityId>,
}

/// What a character has within reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Items lying on the ground, in id order.
    pub ground: Vec<EntityId>,
    /// Containers it may take from or put into, in id order.
    pub containers: Vec<EntityId>,
}

fn character_mut(e: &mut Entity) -> Option<&mut crate::Character> {
    e.components.iter_mut().find_map(|c| match c {
        Component::Character(ch) => Some(ch),
        _ => None,
    })
}

fn who_label(e: &Entity) -> String {
    format!(
        "{} ({})",
        e.id,
        e.prefab.as_deref().unwrap_or(if e.name.is_empty() {
            "no name"
        } else {
            e.name.as_str()
        })
    )
}

pub(crate) fn refuse(reason: Reason, text: String) -> StowError {
    StowError::Refused(Refusal {
        reason,
        message: format!("{}: {text}", reason.name()),
    })
}

impl World {
    /// The entity that holds `id` at the top: `id` itself when it is in no slot, the container
    /// that is in no slot otherwise, however many containers in between.
    pub fn holder_of(&self, id: EntityId) -> EntityId {
        let mut at = id;
        for _ in 0..CHAIN_CAP {
            match self.container_of(at) {
                Some(above) => at = above,
                None => return at,
            }
        }
        at
    }

    /// How far `who` reaches, metres from its eye.
    pub fn reach_m_of(who: &Entity) -> f64 {
        who.character()
            .and_then(|c| c.reach_m)
            .unwrap_or(REACH_DEFAULT_M)
    }

    /// The distance from the eye of `who` to the nearest point of the upright extent of
    /// `target` (its position up to the top of its shape or of its body): the measure of an
    /// `interactable`'s reach. Infinite when it is not a number or `who` is no character.
    pub fn reach_distance_m(who: &Entity, target: &Entity) -> f64 {
        let Some(character) = who.character() else {
            return f64::INFINITY;
        };
        let eye = who.position[1] + character.eye_height_m;
        let height = match (target.shape(), target.character()) {
            (Some(shape), _) => shape.size[1] * target.scale.y,
            (None, Some(c)) => c.height_m,
            (None, None) => 0.0,
        };
        let [x, _, z] = who.position;
        let [tx, ty, tz] = target.position;
        let top = ty + height;
        let nearest = eye.clamp(ty.min(top), ty.max(top));
        let (dx, dy, dz) = (tx - x, nearest - eye, tz - z);
        let distance = (dx * dx + dz * dz + dy * dy).sqrt();
        if distance.is_finite() {
            distance
        } else {
            f64::INFINITY
        }
    }

    /// The distance from the eye of `who` to a point on the ground.
    fn reach_to_point_m(who: &Entity, point: [f64; 3]) -> f64 {
        let Some(character) = who.character() else {
            return f64::INFINITY;
        };
        let eye = who.position[1] + character.eye_height_m;
        let (dx, dy, dz) = (
            point[0] - who.position[0],
            point[1] - eye,
            point[2] - who.position[2],
        );
        let distance = (dx * dx + dz * dz + dy * dy).sqrt();
        if distance.is_finite() {
            distance
        } else {
            f64::INFINITY
        }
    }

    /// Whether `who` has transfers under way.
    pub fn is_transferring(&self, who: EntityId) -> bool {
        self.entities.placement.pending.contains_key(&who)
    }

    /// The characters that have transfers under way, in id order.
    pub fn movers(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.entities.placement.pending.keys().copied()
    }

    /// Whether a transfer is under way for item `id`: it is in neither slot for queries.
    pub fn is_moving(&self, id: EntityId) -> bool {
        self.entities.placement.moving.contains_key(&id)
    }

    /// The character whose transfer of item `id` is under way.
    pub fn mover_of(&self, id: EntityId) -> Option<EntityId> {
        self.entities.placement.moving.get(&id).copied()
    }

    /// The transfers `who` has under way, the running one first.
    pub fn transfers_of(&self, who: EntityId) -> &[Transfer] {
        match self.entity(who).and_then(Entity::character) {
            Some(c) => c.transfers.as_slice(),
            None => &[],
        }
    }

    /// Who may take things out of the container of `holder`: its `lootable`, which for a
    /// character that says nothing is `down`; `None` for an entity without a container.
    pub fn lootable_of(holder: &Entity) -> Option<Lootable> {
        let container = holder.container()?;
        Some(
            container
                .lootable
                .unwrap_or(if holder.character().is_some() {
                    Lootable::Down
                } else {
                    Lootable::Never
                }),
        )
    }

    /// Whether `who` may use slot `slot` of `container` (taking from it or putting into it):
    /// its own containers always; another's within reach, as its `lootable` allows, and the
    /// worn slots of a body only with `lootable_slot`.
    fn check_access(
        &self,
        who: &Entity,
        container: EntityId,
        slot: usize,
    ) -> Result<(), StowError> {
        let root = self.holder_of(container);
        if root == who.id {
            return Ok(());
        }
        let Some(holder) = self.entity(root) else {
            return Err(StowError::Bad(format!("no entity has the id {root}")));
        };
        let reach = World::reach_m_of(who);
        let distance = World::reach_distance_m(who, holder);
        if distance.is_nan() || distance > reach {
            return Err(refuse(
                Reason::OutOfReach,
                format!(
                    "{} is {distance:.2} m from the eye of {}, which reaches {reach} m",
                    who_label(holder),
                    who_label(who)
                ),
            ));
        }
        match World::lootable_of(holder) {
            Some(Lootable::Always) => {}
            Some(Lootable::Down) if holder.is_down() => {}
            Some(Lootable::Down) => {
                return Err(refuse(
                    Reason::NotLootable,
                    format!(
                        "{} is lootable only while it is down, and it is not",
                        who_label(holder)
                    ),
                ));
            }
            Some(Lootable::Never) | None => {
                return Err(refuse(
                    Reason::NotLootable,
                    format!("{} is not lootable (lootable: never)", who_label(holder)),
                ));
            }
        }
        if container == root
            && let Some(s) = holder.container().and_then(|c| c.slots.get(slot))
            && s.worn
            && !s.lootable_slot
        {
            return Err(refuse(
                Reason::NotLootable,
                format!(
                    "slot {} of {} is worn and not a lootable_slot: one loots the pouches, not \
                     what is worn",
                    s.name,
                    who_label(holder)
                ),
            ));
        }
        Ok(())
    }

    /// The index of slot `name` in `container`.
    fn slot_index(&self, container: EntityId, name: &str) -> Result<usize, StowError> {
        let Some(holder) = self.entity(container) else {
            return Err(StowError::Bad(format!("no entity has the id {container}")));
        };
        let Some(component) = holder.container() else {
            return Err(StowError::Bad(format!(
                "entity {container} ({}) has no `container` component, so it has no slots",
                who_label(holder)
            )));
        };
        component
            .slots
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| {
                let names: Vec<&str> = component.slots.iter().map(|s| s.name.as_str()).collect();
                StowError::Bad(format!(
                    "entity {container} ({}) has no slot named {name:?}; its slots are {}",
                    who_label(holder),
                    if names.is_empty() {
                        "none".to_owned()
                    } else {
                        names.join(", ")
                    }
                ))
            })
    }

    /// What `who` is checked for before it acts at all: a character, and not down.
    fn check_actor(&self, who: EntityId) -> Result<&Entity, StowError> {
        let Some(actor) = self.entity(who) else {
            return Err(StowError::Bad(format!("no entity has the id {who}")));
        };
        if actor.character().is_none() {
            return Err(StowError::Bad(format!(
                "entity {} has no `character` component, so it cannot act on items; leave `who` \
                 out to move as the game master",
                who_label(actor)
            )));
        }
        if actor.is_down() {
            return Err(refuse(
                Reason::Down,
                format!("{} is down and acts on nothing", who_label(actor)),
            ));
        }
        Ok(actor)
    }

    /// Whether `who` may move `item` from where it is, and to `to` (a slot) or onto `at` (the
    /// ground): reach and rights at both ends. Nothing about capacity.
    fn check_rights(
        &self,
        actor: &Entity,
        item: EntityId,
        to: Option<(EntityId, usize)>,
        at: Option<[f64; 3]>,
    ) -> Result<(), StowError> {
        let Some(item_entity) = self.entity(item) else {
            return Err(refuse(Reason::Missing, format!("item {item} is gone")));
        };
        match self.inside(item) {
            Some(inside) => self.check_access(actor, inside.container, inside.slot)?,
            None => {
                let reach = World::reach_m_of(actor);
                let distance = World::reach_distance_m(actor, item_entity);
                if distance.is_nan() || distance > reach {
                    return Err(refuse(
                        Reason::OutOfReach,
                        format!(
                            "item {} is {distance:.2} m from the eye of {}, which reaches \
                             {reach} m",
                            who_label(item_entity),
                            who_label(actor)
                        ),
                    ));
                }
            }
        }
        if let Some((container, slot)) = to {
            self.check_access(actor, container, slot)?;
        }
        if let Some(point) = at {
            let reach = World::reach_m_of(actor);
            let distance = World::reach_to_point_m(actor, point);
            if distance.is_nan() || distance > reach {
                return Err(refuse(
                    Reason::OutOfReach,
                    format!(
                        "the place to drop item {item} at is {distance:.2} m from the eye of \
                         {}, which reaches {reach} m",
                        who_label(actor)
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Where a slot name of the container tree rooted at `root` is, in search order: the
    /// slot of `root` itself first, then those of the containers in its slots (a pack worn on
    /// the back, a vest), each in slot order and by the item's place in the slot, and so on
    /// down the worn tree to [`NESTING_MAX`] levels; the first match wins. As (container, slot
    /// index). How a name of a `reload_from` list and of a `pickup_order` is looked up
    /// (`docs/design/inventory.md`); a name the tree does not have gives nothing.
    pub fn slots_named_in_tree(&self, root: EntityId, name: &str) -> Vec<(EntityId, usize)> {
        let mut found = Vec::new();
        let mut seen: BTreeSet<EntityId> = BTreeSet::from([root]);
        let mut level: Vec<EntityId> = vec![root];
        for _ in 0..NESTING_MAX {
            let mut next = Vec::new();
            for id in &level {
                let Some(container) = self.entity(*id).and_then(Entity::container) else {
                    continue;
                };
                if let Some(at) = container.slots.iter().position(|s| s.name == name) {
                    found.push((*id, at));
                }
                for item in container.items() {
                    if self.entity(item).is_some_and(|e| e.container().is_some())
                        && seen.insert(item)
                    {
                        next.push(item);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            level = next;
        }
        found
    }

    /// The first of `candidates` (a container and a slot of it, in the order to try) that
    /// takes `units` units of `item` now ([`World::check_stow`]); when none does, the refusal
    /// of the first, so the sentence says why.
    pub fn first_stowable(
        &self,
        item: EntityId,
        units: u32,
        candidates: &[(EntityId, String)],
    ) -> Result<(EntityId, String), StowError> {
        let mut first: Option<StowError> = None;
        for (container, slot) in candidates {
            match self.check_stow(item, *container, slot, units) {
                Ok(()) => return Ok((*container, slot.clone())),
                Err(e) => {
                    first.get_or_insert(e);
                }
            }
        }
        Err(first
            .unwrap_or_else(|| StowError::Bad("no slot to put the item in was given".to_owned())))
    }

    /// The slots a pick up without a target slot tries for `who`, in order: each name of its
    /// container's `pickup_order` where the container tree has it
    /// ([`World::slots_named_in_tree`]: its own slots first, then those of what it wears; a
    /// name whose slot is not worn now, as a pack taken off, is left out); without a
    /// `pickup_order`, its own slots in the order it lists them.
    pub fn pickup_candidates(&self, who: EntityId) -> Vec<(EntityId, String)> {
        let Some(container) = self.entity(who).and_then(Entity::container) else {
            return Vec::new();
        };
        if container.pickup_order.is_empty() {
            return container
                .slots
                .iter()
                .map(|s| (who, s.name.clone()))
                .collect();
        }
        let slot_name = |(container, at): (EntityId, usize)| {
            let slot = self
                .entity(container)
                .and_then(Entity::container)
                .and_then(|c| c.slots.get(at))
                .map_or(String::new(), |s| s.name.clone());
            (container, slot)
        };
        container
            .pickup_order
            .iter()
            .flat_map(|name| self.slots_named_in_tree(who, name))
            .map(slot_name)
            .filter(|(_, slot)| !slot.is_empty())
            .collect()
    }

    /// The first slot of `who`'s own container, in its `pickup_order` (else in slot order),
    /// that takes `item` now; the refusal of the first slot when none does.
    fn pickup_slot(&self, who: &Entity, item: EntityId, units: u32) -> Result<SlotRef, StowError> {
        if who.container().is_none() {
            return Err(StowError::Bad(format!(
                "entity {} has no `container` component, so a pick up has nowhere to put the \
                 item by itself: give `to`",
                who_label(who)
            )));
        }
        let candidates = self.pickup_candidates(who.id);
        if candidates.is_empty() {
            return Err(StowError::Bad(format!(
                "entity {} has no slot to pick things up into: its `pickup_order` names {}, \
                 and neither its own slots nor those of what it wears have them; give `to`",
                who_label(who),
                who.container()
                    .map_or(String::new(), |c| c.pickup_order.join(", "))
            )));
        }
        self.first_stowable(item, units, &candidates)
            .map(|(container, slot)| SlotRef { container, slot })
    }

    /// Checks a transfer `who` asks for as the game's move, and says what it comes to: the
    /// [`Transfer`] to queue, landing when the access times of the slot the item leaves and the
    /// slot it goes into have passed, in whole ticks of `dt` seconds from `now` (after the
    /// transfers `who` has under way). Nothing changes. A refusal names its reason first
    /// (`down`, `busy`, `moving`, `out_of_reach`, `not_lootable`, then the rules of the slot,
    /// then `too_large` for a copy out of endless stock over its cap: `stock.rs`).
    pub fn plan_transfer(
        &self,
        request: &TransferRequest<'_>,
        now_tick: u64,
        dt: f64,
    ) -> Result<Transfer, StowError> {
        let actor = self.check_actor(request.who)?;
        if self.transfers_of(request.who).len() >= TRANSFERS_MAX {
            return Err(refuse(
                Reason::Busy,
                format!(
                    "{} has {TRANSFERS_MAX} transfers under way, the most it queues",
                    who_label(actor)
                ),
            ));
        }
        let Some(item_entity) = self.entity(request.item) else {
            return Err(StowError::Bad(format!(
                "no entity has the id {}",
                request.item
            )));
        };
        let Some(item) = item_entity.item() else {
            return Err(StowError::Bad(format!(
                "entity {} has no `item` component, so it cannot be moved",
                who_label(item_entity)
            )));
        };
        if self.is_moving(request.item) {
            return Err(refuse(
                Reason::Moving,
                format!(
                    "item {} has a transfer under way already",
                    who_label(item_entity)
                ),
            ));
        }
        let from = self.inside(request.item);
        match (request.kind, from) {
            (TransferKind::Pickup, Some(_)) => {
                return Err(StowError::Bad(format!(
                    "item {} is in a slot; a pick up takes from the ground, inventory.move \
                     takes from a slot",
                    who_label(item_entity)
                )));
            }
            (TransferKind::Drop | TransferKind::Throw, None) => {
                return Err(StowError::Bad(format!(
                    "item {} is on the ground already; a drop or a throw takes from a slot",
                    who_label(item_entity)
                )));
            }
            _ => {}
        }
        if item_entity.joint().is_some() || !self.jointed_to(&[request.item]).is_empty() {
            return Err(refuse(
                Reason::Attached,
                format!(
                    "item {} is held by a joint, so it stays where the joint holds it; remove \
                     the joint first",
                    who_label(item_entity)
                ),
            ));
        }
        let throw = match (request.kind, request.throw) {
            (TransferKind::Throw, Some(throw)) => Some(throw),
            (TransferKind::Throw, None) => {
                return Err(StowError::Bad(
                    "a throw needs how fast the item leaves: `speed_mps`".to_owned(),
                ));
            }
            (_, _) => None,
        };
        let units = match request.count {
            None => item.count,
            Some(n) if (1..=item.count).contains(&n) => n,
            Some(n) => {
                return Err(StowError::Bad(format!(
                    "`count` is {n}; item {} is a stack of {}: it must be from 1 to {}",
                    who_label(item_entity),
                    item.count,
                    item.count
                )));
            }
        };
        // The slot it goes into: the one given, for a pick up the first that takes it, and
        // for a move without `to` the stack's own slot (a split, 2026-12-08).
        let mut split_in_place = false;
        let target: Option<(EntityId, String)> = match (request.kind, request.to) {
            (TransferKind::Drop | TransferKind::Throw, _) => None,
            (_, Some((container, slot))) => Some((container, slot.to_owned())),
            (TransferKind::Pickup, None) => {
                let to = self.pickup_slot(actor, request.item, units)?;
                Some((to.container, to.slot))
            }
            (TransferKind::Move, None) => {
                let (container, slot) = self.split_in_place(request.item, units)?;
                split_in_place = true;
                Some((container, slot))
            }
        };
        let target_slot = match &target {
            Some((container, name)) => Some((*container, self.slot_index(*container, name)?)),
            None => None,
        };
        let at = match (request.kind, request.at) {
            (TransferKind::Drop, Some(at)) => Some(at),
            (TransferKind::Drop, None) => {
                return Err(StowError::Bad("a drop needs a place `at`".to_owned()));
            }
            _ => None,
        };
        self.check_rights(actor, request.item, target_slot, at)?;
        if let Some((container, name)) = &target
            && !split_in_place
        {
            // A split in the stack's own slot was checked as the whole stack, which stays.
            self.check_stow(request.item, *container, name, units)?;
        }
        // Out of a container with endless stock a copy lands: it must be one that may be made.
        self.check_stock_copy(request.item)?;
        // The time: the slot it leaves and the slot it goes into.
        let leaves = from
            .and_then(|i| self.entity(i.container)?.container()?.slots.get(i.slot))
            .map_or(0.0, |s| s.access_s);
        let enters = target_slot
            .and_then(|(c, i)| self.entity(c)?.container()?.slots.get(i))
            .map_or(0.0, |s| s.access_s);
        let seconds = leaves + enters;
        let ticks = if dt > 0.0 && dt.is_finite() && seconds.is_finite() {
            // A fraction of a tick counts as a whole one; at least one tick passes.
            ((seconds / dt) - 1e-9).ceil().clamp(1.0, 1e9) as u64
        } else {
            1
        };
        let after = self
            .transfers_of(request.who)
            .last()
            .map_or(now_tick, |t| t.done_tick.max(now_tick));
        let whole = units >= item.count;
        Ok(Transfer {
            kind: request.kind,
            item: request.item,
            count: (!whole).then_some(units),
            to: target.map(|(container, slot)| SlotRef { container, slot }),
            at,
            speed_mps: throw.map(|t| t.speed_mps),
            toward: throw.and_then(|t| t.toward),
            done_tick: after.saturating_add(ticks),
        })
    }

    /// Puts `transfer` at the end of the queue of `who`.
    pub fn push_transfer(&mut self, who: EntityId, transfer: Transfer) -> Result<(), StowError> {
        let Some(character) = self.entity_mut(who).and_then(character_mut) else {
            return Err(StowError::Bad(format!(
                "entity {who} has no `character` component"
            )));
        };
        if character.transfers.len() >= TRANSFERS_MAX {
            return Err(refuse(
                Reason::Busy,
                format!("entity {who} has {TRANSFERS_MAX} transfers under way, the most it queues"),
            ));
        }
        character.transfers.push(transfer);
        self.entities.refresh_placement(who);
        Ok(())
    }

    /// Takes the transfer `who` has under way first off its queue.
    pub fn pop_transfer(&mut self, who: EntityId) -> Option<Transfer> {
        let character = self.entity_mut(who).and_then(character_mut)?;
        if character.transfers.is_empty() {
            return None;
        }
        let first = character.transfers.remove(0);
        self.entities.refresh_placement(who);
        Some(first)
    }

    /// Lands `transfer` of `who`: checked again (the character may be down or have stepped
    /// back, the slot may have filled up) and, when it holds, made. A refusal changes nothing
    /// and leaves the item where it was; the transfer stays in the queue (the caller takes it
    /// off, [`World::pop_transfer`]).
    pub fn apply_transfer(
        &mut self,
        who: EntityId,
        transfer: &Transfer,
    ) -> Result<Applied, StowError> {
        let actor = self.check_actor(who)?;
        let item = transfer.item;
        let Some(item_entity) = self.entity(item) else {
            return Err(refuse(Reason::Missing, format!("item {item} is gone")));
        };
        let Some(units) = item_entity.item().map(|i| i.count) else {
            return Err(refuse(
                Reason::Missing,
                format!("entity {item} is no longer an item"),
            ));
        };
        let from = self.inside(item);
        match (transfer.kind, from) {
            (TransferKind::Pickup, Some(_)) => {
                return Err(refuse(
                    Reason::Missing,
                    format!("item {item} is no longer on the ground"),
                ));
            }
            (TransferKind::Drop | TransferKind::Throw, None) => {
                return Err(refuse(
                    Reason::Missing,
                    format!("item {item} is no longer in a slot"),
                ));
            }
            _ => {}
        }
        if item_entity.joint().is_some() || !self.jointed_to(&[item]).is_empty() {
            return Err(refuse(
                Reason::Attached,
                format!(
                    "item {} is held by a joint, so it stays where the joint holds it; remove \
                     the joint first",
                    who_label(item_entity)
                ),
            ));
        }
        let target_slot = match &transfer.to {
            Some(to) => Some((to.container, self.slot_index(to.container, &to.slot)?)),
            None => None,
        };
        self.check_rights(actor, item, target_slot, transfer.at)?;
        let n = transfer.count.unwrap_or(units).min(units);
        let feet = actor.position;
        let copied = |taken: Taken| taken.is_copy().then_some(item);
        match (&transfer.to, transfer.at) {
            // Into a slot: the item, `n` units of it as a new entity, or a copy out of a
            // container with endless stock, which leaves the item where it is.
            (Some(to), _) => {
                let landed = self.move_into(item, n, to.container, &to.slot)?;
                Ok(Applied {
                    item: landed.item,
                    from,
                    to: Some(landed.inside),
                    position: None,
                    copy_of: landed.copy_of,
                })
            }
            (None, Some(at)) => {
                let taken = self.take_out(item, units)?;
                self.release_at(taken.id(), at);
                Ok(Applied {
                    item: taken.id(),
                    from,
                    to: None,
                    position: Some(at),
                    copy_of: copied(taken),
                })
            }
            // A throw: out of the slot, at the character's feet for now; the simulation puts
            // it in the hand and gives it its speed before anything reads it.
            (None, None) if transfer.kind == TransferKind::Throw => {
                let taken = self.take_out(item, units)?;
                self.release_at(taken.id(), feet);
                Ok(Applied {
                    item: taken.id(),
                    from,
                    to: None,
                    position: Some(feet),
                    copy_of: copied(taken),
                })
            }
            (None, None) => Err(StowError::Bad(
                "a transfer without `to` or `at` goes nowhere".to_owned(),
            )),
        }
    }

    /// Puts `item` on the ground at `at`, out of the slot it was in, upright: what a drop and
    /// a throw land (the simulation gives a thrown one its body and its speed).
    fn release_at(&mut self, item: EntityId, at: [f64; 3]) {
        self.unstow(item);
        if let Some(e) = self.entity_mut(item) {
            e.position = at;
            e.pitch_deg = 0.0;
            e.roll_deg = 0.0;
        }
    }

    /// Whether `who` may use the container `container` now: it is not down, and the container
    /// is its own or within its reach and lootable (what `inventory.get` calls `reachable`).
    /// The refusal names its reason first.
    pub fn access_check(&self, who: EntityId, container: EntityId) -> Result<(), StowError> {
        let actor = self.check_actor(who)?;
        // No slot of its own: the worn-slot rule is about a slot taken from or put into.
        self.check_access(actor, container, usize::MAX)
    }

    /// Every item a transfer is under way for, with the character doing it, in id order of the
    /// items.
    pub fn moving_items(&self) -> impl Iterator<Item = (EntityId, EntityId)> + '_ {
        self.entities
            .placement
            .moving
            .iter()
            .map(|(item, who)| (*item, *who))
    }

    /// Makes the index of the inventory learn what changed of entity `id` by a change made
    /// in place ([`World::entity_mut`]).
    pub fn refresh_placement_of(&mut self, id: EntityId) {
        self.entities.refresh_placement(id);
    }

    /// What `who` has within its reach: the items lying on the ground and the containers it
    /// may take from or put into, within `radius_m` of its eye (at most its reach).
    pub fn find_in_reach(&self, who: EntityId, radius_m: f64) -> Result<Found, StowError> {
        let actor = self.check_actor(who)?;
        let mut found = Found::default();
        for id in self.inventory_ids() {
            if id == who || self.is_stowed(id) {
                continue;
            }
            let Some(e) = self.entity(id) else { continue };
            if World::reach_distance_m(actor, e).is_nan()
                || World::reach_distance_m(actor, e) > radius_m
            {
                continue;
            }
            if e.item().is_some() {
                found.ground.push(id);
            }
            let open = match World::lootable_of(e) {
                Some(Lootable::Always) => true,
                Some(Lootable::Down) => e.is_down(),
                _ => false,
            };
            if open {
                found.containers.push(id);
            }
        }
        Ok(found)
    }

    /// What `who` carries and what its `load` makes of it; `None` for an entity that is no
    /// character. A character without a `load` has no effect: factors of 1.
    pub fn load_report(&self, who: EntityId) -> Option<LoadReport> {
        let e = self.entity(who)?;
        let character = e.character()?;
        let mut notes = MassNotes::default();
        let mass_kg = self.carried_mass_kg(who, &mut notes);
        let Some(load) = &character.load else {
            return Some(LoadReport {
                mass_kg,
                counted_kg: mass_kg,
                speed: 1.0,
                sway: 1.0,
                fatigue: 1.0,
            });
        };
        let mut counted_kg = mass_kg;
        if !load.exclude_tags.is_empty() {
            for id in self.contents(who) {
                let Some(item) = self.entity(id).and_then(Entity::item) else {
                    continue;
                };
                if load.exclude_tags.iter().any(|t| item.has_tag(t)) {
                    counted_kg -= item.mass_kg * f64::from(item.count);
                }
            }
            counted_kg = counted_kg.max(0.0);
        }
        let f = load.factors(counted_kg);
        Some(LoadReport {
            mass_kg,
            counted_kg,
            speed: f.speed,
            sway: f.sway,
            fatigue: f.fatigue,
        })
    }
}
