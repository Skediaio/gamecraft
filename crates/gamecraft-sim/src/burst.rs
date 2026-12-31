//! What goes off at a point (`docs/design/burst.md`): the pressure of a
//! [`gamecraft_world::Burst`] on the bodies in its sight, its push on what moves, and the
//! fragments it throws, each a [`Projectile`] like any other from there on.
//!
//! **What sets one off** is a fuze that ran out ([`Lit`]), a round that struck something beyond
//! its arming distance ([`Sim::fly`]) or a command ([`Sim::set_off_burst`]). All of them pass
//! [`Sim::go_off`], once a tick, after the rounds flew: first the fuzes whose tick it is, by
//! their tick and their item, then what waits in the queue, in the order it came.
//!
//! **Bounded.** A tick sets off at most [`MAX_BURSTS_PER_TICK`]; the rest wait, and a fuze
//! keeps its item until it goes off. At most [`MAX_WAITING_BURSTS`] wait in the queue: a
//! command beyond that is refused, a round's burst beyond it does not come, is counted
//! ([`Sim::bursts_dropped`]) and is said as a problem. At most [`MAX_LIVE_FRAGMENTS`] fragments
//! fly in the world: a burst throws what fits and its event says how many did not.
//!
//! **Deterministic.** Every draw is keyed by what caused the burst ([`Cause`]), and every body
//! is looked at in the order of its id.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use gamecraft_math::{DVec3, Portable, Rng, StateHasher};
use gamecraft_world::{Burst, Entity, EntityId, Penetration, SURFACE_BODY, World};
use serde::Serialize;

use crate::combat::{MAX_PROJECTILES, Projectile};
use crate::events::EventKind;
use crate::sound::SoundSource;
use crate::{Sim, SimError, SoundKind, colliders, incapacity, ray};

/// Most bursts that go off in one tick; the rest wait for the next.
pub const MAX_BURSTS_PER_TICK: usize = 16;
/// Most bursts of rounds and commands that wait.
pub const MAX_WAITING_BURSTS: usize = 256;
/// Most fragments in flight in the whole world: what bounds the work of a tick, whatever goes
/// off together.
pub const MAX_LIVE_FRAGMENTS: usize = 1024;
/// The most a burst changes the speed of a body it pushes, metres per second: a light thing
/// near a big charge flies, and does not leave the world.
pub const PUSH_MAX_MPS: f64 = 30.0;
/// How far off the surface a round struck its burst is, metres: out of the solid.
pub(crate) const OFF_SURFACE_M: f64 = 0.01;
/// The points of a body along its length that are looked at from a burst.
pub const EXPOSURE_POINTS: usize = 5;
/// The share of a body's radius the lowest and the highest of those points lie beyond the ends
/// of its axis: the soles and the crown, just inside the skin.
const EXPOSURE_ENDS: f64 = 0.9;

/// The mark of the running fuzes, the waiting bursts and the numbers of them in the state hash.
pub const HASH_MARK_BURSTS: u64 = 0xB025_7000_B025_7001;
/// The mark of the fragments and the rounds that burst in the state hash.
pub const HASH_MARK_BURST_ROUNDS: u64 = 0xB025_7000_B025_7002;
/// The label of the stream a burst's fragments are drawn from.
const LABEL_FRAGMENTS: u64 = 0xB025_7F4A_6D3E_7501;
/// The label of the stream an item's fuze is drawn from.
const LABEL_FUZE: u64 = 0xB025_7F4A_6D3E_7502;
/// The label of the stream a round's arming distance is drawn from.
const LABEL_ARM: u64 = 0xB025_7F4A_6D3E_7503;

/// How a burst was set off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SetOffBy {
    /// The fuze of an item ran out.
    Fuze,
    /// A round struck something.
    Round,
    /// A command.
    Command,
}

impl SetOffBy {
    /// Its name, as in JSON.
    pub const fn name(self) -> &'static str {
        match self {
            SetOffBy::Fuze => "fuze",
            SetOffBy::Round => "round",
            SetOffBy::Command => "command",
        }
    }
}

/// What a burst did to one body, in its event.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Hurt {
    /// The body.
    pub target: EntityId,
    /// How far its nearest point was, metres.
    pub distance_m: f64,
    /// The share of it the burst saw, 0 to 1.
    pub exposed: f64,
    /// The peak overpressure there, kilopascals.
    pub pressure_kpa: f64,
    /// The health it lost, its armor taken off.
    pub damage: f64,
}

/// What a burst came of, which its draws are keyed by: never a count of the whole world, so
/// what goes off elsewhere changes nothing of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cause {
    /// The fuze of this item.
    Item(EntityId),
    /// The shooter's shot of this number.
    Shot(EntityId, u64),
    /// The burst of this number a command set off.
    Command(u64),
}

impl Cause {
    fn words(self) -> [u64; 3] {
        match self {
            Cause::Item(id) => [1, id.0, 0],
            Cause::Shot(id, number) => [2, id.0, number],
            Cause::Command(number) => [3, number, 0],
        }
    }

    fn draws(self, seed: u64) -> Rng {
        let [kind, a, b] = self.words();
        Rng::new(seed)
            .fork(LABEL_FRAGMENTS)
            .fork(kind)
            .fork(a)
            .fork(b)
    }
}

/// A burst that is about to go off.
#[derive(Clone, Debug)]
pub(crate) struct Pending {
    pub(crate) cause: Cause,
    pub(crate) who: EntityId,
    pub(crate) point: [f64; 3],
    pub(crate) burst: Arc<Burst>,
    /// The projectile that struck, and its ammunition.
    pub(crate) projectile: Option<u64>,
    pub(crate) round: Option<String>,
    /// The item whose fuze ran out.
    pub(crate) item: Option<Gone>,
    /// What it struck, or the entity the command named.
    pub(crate) target: Option<EntityId>,
    /// The surface it went off on.
    pub(crate) surface: Option<String>,
    /// What it goes off in, which is no cover from it: the barrel itself, the crate the item
    /// lies in.
    pub(crate) within: Option<EntityId>,
}

/// An item that went off, as its event keeps it: it is gone from the world.
#[derive(Clone, Debug)]
pub(crate) struct Gone {
    id: EntityId,
    name: String,
    prefab: Option<String>,
}

/// What a round in flight carries that goes off at its first contact ([`Projectile::bursts`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub(crate) burst: Arc<Burst>,
    /// How far from the muzzle this round arms, metres.
    pub(crate) arm_m: f64,
}

impl Projectile {
    /// Whether the round goes off at `point`, the first thing it meets. Nearer to its muzzle
    /// than it arms it does not, and is an ordinary round from here on.
    pub(crate) fn bursts_at(&mut self, point: [f64; 3]) -> bool {
        let Some(contact) = &self.bursts else {
            return false;
        };
        if length(minus(point, self.muzzle)) < contact.arm_m {
            self.bursts = None;
            return false;
        }
        true
    }
}

/// A fuze that runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lit {
    /// Who let the item go.
    pub(crate) who: EntityId,
    /// The tick it ends in.
    pub(crate) at_tick: u64,
}

/// A running fuze as [`Sim::lit_fuzes`] answers and `sim.state` reports.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LitFuze {
    /// The item.
    pub item: EntityId,
    /// Who let it go.
    pub who: EntityId,
    /// Seconds left.
    pub left_s: f64,
}

/// What the simulation keeps of bursts: state, hashed while there is any.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bursts {
    pub(crate) lit: BTreeMap<EntityId, Lit>,
    waiting: VecDeque<Pending>,
    /// The number of the last burst that went off, counted from 1.
    last: u64,
    /// How many a command set off.
    commanded: u64,
    /// How many of rounds did not come, for the queue was full.
    dropped: u64,
    /// How many times items that went off were taken out of the world: work, no state.
    take_overs: u64,
}

/// What a command asks a burst with ([`Sim::set_off_burst`]).
#[derive(Clone, Debug)]
pub struct SetOff {
    /// Where, world metres.
    pub point: [f64; 3],
    /// What goes off.
    pub burst: Arc<Burst>,
    /// The ammunition whose burst it is, when it is one's.
    pub round: Option<String>,
    /// Whose doing it is; [`EntityId::NOBODY`] for nobody's.
    pub who: EntityId,
    /// The entity it goes off at, which is no cover from it.
    pub at: Option<EntityId>,
}

/// The arming distance of the shot `number` of `shooter`, metres, between `least` and `most`.
pub(crate) fn arming_m(seed: u64, shooter: EntityId, number: u64, span: [f64; 2]) -> f64 {
    let mut rng = Rng::new(seed).fork(LABEL_ARM).fork(shooter.0).fork(number);
    drawn(&mut rng, span)
}

fn drawn(rng: &mut Rng, [least, most]: [f64; 2]) -> f64 {
    let value = least + (most - least) * rng.unit();
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// A direction drawn evenly over the sphere: a height even between -1 and 1, and a turn.
fn direction(rng: &mut Rng) -> [f64; 3] {
    let up = 2.0 * rng.unit() - 1.0;
    let turn = rng.unit() * core::f64::consts::TAU;
    let across = (1.0 - up * up).max(0.0).sqrt();
    let (sin, cos) = turn.psin_cos();
    [across * cos, up, across * sin]
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// How far `p` is from the segment `a` to `b`, metres.
fn from_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let (ab, ap) = (minus(b, a), minus(p, a));
    let along = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if along > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / along).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length([ap[0] - ab[0] * t, ap[1] - ab[1] * t, ap[2] - ab[2] * t])
}

/// The points of a body with the capsule `a`, `b`, `radius` that are looked at from a burst,
/// evenly from one end to the other.
fn exposure_points(a: [f64; 3], b: [f64; 3], radius: f64) -> [[f64; 3]; EXPOSURE_POINTS] {
    // A capsule of no length is a ball: looked at from its bottom to its top.
    let dir = ray::normalize(minus(b, a)).unwrap_or([0.0, 1.0, 0.0]);
    let beyond = radius * EXPOSURE_ENDS;
    let from = ray::along(a, dir, -beyond);
    let to = ray::along(b, dir, beyond);
    std::array::from_fn(|i| {
        let t = i as f64 / (EXPOSURE_POINTS - 1) as f64;
        std::array::from_fn(|k| {
            let (f, l) = (
                from.get(k).copied().unwrap_or(0.0),
                to.get(k).copied().unwrap_or(0.0),
            );
            f + (l - f) * t
        })
    })
}

impl Sim {
    /// The fuzes that run in the running world, in the order of their items.
    pub fn lit_fuzes(&self) -> Vec<LitFuze> {
        self.bursts
            .lit
            .iter()
            .map(|(item, lit)| LitFuze {
                item: *item,
                who: lit.who,
                left_s: lit.at_tick.saturating_sub(self.tick) as f64 * crate::DT,
            })
            .collect()
    }

    /// How many bursts wait for the next tick.
    pub fn bursts_waiting(&self) -> usize {
        self.bursts.waiting.len()
    }

    /// How many bursts of rounds never came, for [`MAX_WAITING_BURSTS`] waited already.
    pub fn bursts_dropped(&self) -> u64 {
        self.bursts.dropped
    }

    /// How many went off: the number of the last one.
    pub fn bursts_done(&self) -> u64 {
        self.bursts.last
    }

    /// How many times the items that went off were taken out of the world so far: once in a
    /// tick, however many went off in it (AGENTS.md rule 18).
    pub fn burst_take_overs(&self) -> u64 {
        self.bursts.take_overs
    }

    /// How many fragments fly.
    pub fn live_fragments(&self) -> usize {
        self.projectiles
            .iter()
            .filter(|p| p.burst.is_some())
            .count()
    }

    /// Whether anything of a burst runs, waits or ever went off.
    pub fn has_bursts(&self) -> bool {
        let b = &self.bursts;
        b.last != 0 || b.commanded != 0 || b.dropped != 0 || !b.lit.is_empty()
    }

    /// Sets off a burst a command asks for: it goes off in the next tick, or as soon as those
    /// before it have. The answer is its place in the queue, 1 for the first. Refused for a
    /// point that is not finite and while [`MAX_WAITING_BURSTS`] wait.
    pub fn set_off_burst(&mut self, set: SetOff) -> Result<usize, SimError> {
        let mut point = set.point;
        if !point.iter().all(|v| v.is_finite()) {
            return Err(SimError::BadInput(format!(
                "the burst is at {point:?}; it must be a point of three finite numbers"
            )));
        }
        if self.bursts.waiting.len() >= MAX_WAITING_BURSTS {
            return Err(SimError::NotReady(format!(
                "{MAX_WAITING_BURSTS} bursts wait to go off, the most there can be; step until \
                 some have"
            )));
        }
        // On the ground is just over it: a point in the surface sees nothing.
        if let Some(ground) = self
            .heights
            .as_deref()
            .and_then(|h| h.height_at(point[0], point[2]))
            && (point[1] - ground).abs() < OFF_SURFACE_M
        {
            point[1] = ground + OFF_SURFACE_M;
        }
        self.bursts.commanded = self.bursts.commanded.saturating_add(1);
        self.bursts.waiting.push_back(Pending {
            cause: Cause::Command(self.bursts.commanded),
            who: set.who,
            point,
            burst: set.burst,
            projectile: None,
            round: set.round,
            item: None,
            target: set.at,
            surface: None,
            // A body is no container: one that a command goes off at takes it as from outside.
            within: set.at.filter(|id| {
                self.world
                    .entity(*id)
                    .is_some_and(|e| e.character().is_none())
            }),
        });
        Ok(self.bursts.waiting.len())
    }

    /// Ends the fuze of `item` in the next tick, running or not, with its own burst: what a
    /// command does to an item that has one. Refused for an entity without a fuze.
    pub fn end_fuze(&mut self, item: EntityId, who: EntityId) -> Result<(), SimError> {
        let fuzed = self
            .world
            .entity(item)
            .ok_or(SimError::NoEntity(item))?
            .item()
            .is_some_and(|i| i.fuze.is_some());
        if !fuzed {
            return Err(SimError::BadInput(format!("entity {item} has no fuze")));
        }
        let at_tick = self.tick.saturating_add(1);
        self.bursts.lit.insert(item, Lit { who, at_tick });
        Ok(())
    }

    /// The burst of a round that struck: waits for this tick's [`Sim::go_off`], or does not
    /// come when too many wait.
    pub(crate) fn round_bursts(&mut self, pending: Pending) {
        if self.bursts.waiting.len() >= MAX_WAITING_BURSTS {
            self.bursts.dropped = self.bursts.dropped.saturating_add(1);
            self.problem(format!(
                "a round struck and did not burst: {MAX_WAITING_BURSTS} bursts wait already, \
                 the most there can be (`sim.state`, `bursts.dropped`, counts them)"
            ));
            return;
        }
        self.bursts.waiting.push_back(pending);
    }

    /// Starts the fuze of `item`, let go by `who` in the tick `stepping`, when it has one that
    /// this release starts and that does not run yet.
    pub(crate) fn light_fuze(
        &mut self,
        who: EntityId,
        item: EntityId,
        thrown: bool,
        stepping: u64,
    ) {
        let Some(fuze) = self
            .world
            .entity(item)
            .and_then(Entity::item)
            .and_then(|i| i.fuze.as_deref())
        else {
            return;
        };
        if !(thrown || fuze.on_drop) || self.bursts.lit.contains_key(&item) {
            return;
        }
        let mut rng = Rng::new(self.world.seed).fork(LABEL_FUZE).fork(item.0);
        let ticks = (drawn(&mut rng, fuze.after_s) / crate::DT).round() as u64;
        let at_tick = stepping.saturating_add(ticks);
        self.bursts.lit.insert(item, Lit { who, at_tick });
    }

    /// The bursts of the tick being stepped ([module docs](self)) and what they brought about:
    /// a `burst` event each, followed by the `down` and `died` of who it downed.
    pub(crate) fn go_off(&mut self) -> Vec<EventKind> {
        let mut events = Vec::new();
        if self.bursts.lit.is_empty() && self.bursts.waiting.is_empty() {
            return events;
        }
        let stepping = self.tick.saturating_add(1);
        let world = &self.world;
        self.bursts.lit.retain(|id, _| {
            world
                .entity(*id)
                .and_then(Entity::item)
                .is_some_and(|i| i.fuze.is_some())
        });
        let mut due: Vec<(u64, EntityId)> = self
            .bursts
            .lit
            .iter()
            .filter(|(_, lit)| lit.at_tick <= stepping)
            .map(|(id, lit)| (lit.at_tick, *id))
            .collect();
        due.sort_unstable();
        due.truncate(MAX_BURSTS_PER_TICK);
        let left = MAX_BURSTS_PER_TICK - due.len();
        let ended: Vec<Pending> = due
            .into_iter()
            .filter_map(|(_, item)| self.fuze_ends(item))
            .collect();
        self.take_out(&ended);
        for pending in ended {
            self.one_goes_off(pending, &mut events);
        }
        for _ in 0..left {
            let Some(pending) = self.bursts.waiting.pop_front() else {
                break;
            };
            self.one_goes_off(pending, &mut events);
        }
        events
    }

    /// Takes the items whose fuzes ended in this tick out of the world, all in one take-over.
    fn take_out(&mut self, ended: &[Pending]) {
        if ended.is_empty() {
            return;
        }
        let mut next = self.world.clone();
        for item in ended.iter().filter_map(|p| p.item.as_ref()) {
            next.remove_entity(item.id);
        }
        self.bursts.take_overs = self.bursts.take_overs.saturating_add(1);
        if let Err(why) = self.replace_world(next) {
            self.problem(format!(
                "{} items went off and could not be taken out of the world: {why}",
                ended.len()
            ));
        }
    }

    /// The fuze of `item` is out: its burst, where the item is. The item itself is still to be
    /// taken out ([`Sim::take_out`]).
    fn fuze_ends(&mut self, item: EntityId) -> Option<Pending> {
        let lit = self.bursts.lit.remove(&item)?;
        let entity = self.world.entity(item)?;
        let burst = Arc::new(entity.item()?.fuze.as_deref()?.burst.clone());
        let gone = Gone {
            id: item,
            name: entity.name.clone(),
            prefab: entity.prefab.clone(),
        };
        let holder = self.world.holder_of(item);
        let carried = self
            .world
            .entity(holder)
            .is_some_and(|h| h.character().is_some());
        let (point, within) = if holder == item {
            (self.middle_of(entity), None)
        } else if carried {
            let hand = self.hand_point_of(holder, crate::throw::LET_GO_AHEAD_M, 0.0);
            (hand.unwrap_or(entity.position), None)
        } else {
            let at = self.world.entity(holder).map(|h| self.middle_of(h));
            (at.unwrap_or(entity.position), Some(holder))
        };
        Some(Pending {
            cause: Cause::Item(item),
            who: lit.who,
            point,
            burst,
            projectile: None,
            round: None,
            item: Some(gone),
            target: None,
            surface: None,
            within,
        })
    }

    /// Says once that `whose` names an effect preset this world does not have, so nothing is
    /// shown where it should be. What a command is refused for a card or an item can only be
    /// told of when it happens: the presets come from the host, after the document.
    pub(crate) fn knows_effect(&mut self, name: &str, whose: &str) {
        if name != gamecraft_world::limits::EFFECT_NONE && self.world.effect_preset(name).is_none()
        {
            self.problem(format!(
                "{whose} names the effect preset `{name}`, which this world does not have: \
                 nothing is shown (effect.presets lists them; `none` raises nothing)"
            ));
        }
    }

    /// [`Sim::knows_effect`] for what the cards of the rounds that hit in `events` name for the
    /// surfaces they struck ([`gamecraft_world::Impact`]).
    pub(crate) fn know_impact_effects(&mut self, events: &[EventKind]) {
        let named: Vec<(String, String)> = events
            .iter()
            .filter_map(|e| match e {
                EventKind::Hit {
                    target,
                    material,
                    plate,
                    round: Some(round),
                    burst: None,
                    bursts: false,
                    ..
                } => {
                    let impact = self.world.ammo(round)?.impact.as_deref()?;
                    let (material, plate) = (material.as_deref(), plate.as_deref());
                    let on = surface_of_hit(&self.world, *target, material, plate);
                    Some((round.clone(), impact.effect_on(on)?.to_owned()))
                }
                _ => None,
            })
            .collect();
        for (round, name) in named {
            self.knows_effect(&name, &format!("the impact of the round `{round}`"));
        }
    }

    /// The middle of `entity`: of its collider for a body and for an item, else where a shot at
    /// it aims.
    pub fn middle_of(&self, entity: &Entity) -> [f64; 3] {
        let mut ghost = entity.clone();
        if ghost.item().is_some() && ghost.body().is_none() {
            ghost.set_component(gamecraft_world::Component::Body(
                gamecraft_world::Body::default(),
            ));
        }
        if ghost.body().is_some()
            && let Ok(spec) = colliders::dynamic(&self.world, &ghost)
        {
            let at = ghost.orientation().quaternion() * DVec3::from_array(spec.at);
            let p = ghost.position;
            return [p[0] + at.x, p[1] + at.y, p[2] + at.z];
        }
        self.aim_point(entity)
    }

    fn one_goes_off(&mut self, pending: Pending, events: &mut Vec<EventKind>) {
        self.bursts.last = self.bursts.last.saturating_add(1);
        let number = self.bursts.last;
        // Who let it go may be gone from the world by now.
        let who = self
            .world
            .entity(pending.who)
            .map_or(EntityId::NOBODY, |e| e.id);
        let mut downs = Vec::new();
        let hurt = self.pressure_of(&pending, who, &mut downs);
        self.push_of(&pending);
        let thrown = self.throw_fragments(&pending, who, number);
        let asked = pending.burst.fragments.as_ref().map_or(0, |f| f.count);
        let surface = pending.surface.as_deref();
        let effect = pending.burst.effect_on(surface).map(str::to_owned);
        if let Some(name) = &effect {
            self.knows_effect(name, "a burst");
        }
        let sound = pending.burst.sound.as_ref();
        events.push(EventKind::Burst {
            burst: number,
            by: match pending.cause {
                Cause::Item(_) => SetOffBy::Fuze,
                Cause::Shot(..) => SetOffBy::Round,
                Cause::Command(_) => SetOffBy::Command,
            },
            who: who.somebody(),
            point: pending.point,
            item: pending.item.as_ref().map(|item| item.id),
            item_name: pending.item.as_ref().map(|item| item.name.clone()),
            item_prefab: pending.item.as_ref().and_then(|item| item.prefab.clone()),
            projectile: pending.projectile,
            round: pending.round.clone(),
            target: pending.target,
            effect,
            level_db: sound.map(|s| s.level_db),
            sound_event: sound
                .and_then(|_| pending.burst.sound_event_on(surface))
                .map(str::to_owned),
            ai_hears: sound.is_none_or(|s| s.ai_hears),
            surface: pending.surface.clone(),
            fragments: thrown,
            fragments_dropped: asked.saturating_sub(thrown),
            hurt,
        });
        events.append(&mut downs);
    }

    /// Whether the straight line from the burst to `to` is free of solids: neither `target`
    /// itself nor what the burst goes off in is one, nor any character (a body is no wall).
    fn burst_sees(&mut self, pending: &Pending, to: [f64; 3], target: EntityId) -> bool {
        let world = &self.world;
        let (sight, tested) = ray::line_of_sight_counted_solids(
            world,
            self.heights.as_deref(),
            Some(&self.index),
            &self.solids,
            pending.point,
            to,
            |id| {
                id == target
                    || Some(id) == pending.within
                    || world.entity(id).is_some_and(|e| e.character().is_some())
            },
        );
        self.solid_tests = self
            .solid_tests
            .saturating_add(u64::try_from(tested).unwrap_or(u64::MAX));
        sight.is_some_and(|s| s.blocked_by.is_none())
    }

    /// What the pressure costs every character and every solid with `health` in its reach, in
    /// id order; who it downs goes to `downs`.
    fn pressure_of(
        &mut self,
        pending: &Pending,
        who: EntityId,
        downs: &mut Vec<EventKind>,
    ) -> Vec<Hurt> {
        let burst = Arc::clone(&pending.burst);
        let Some(pressure) = &burst.pressure else {
            return Vec::new();
        };
        let at = pending.point;
        let tick = self.tick.saturating_add(1);
        let mut hurt = Vec::new();
        // The index knows what stands in the way of something, a character without a model does
        // not: those are the bodies.
        let mut near = self.index.near([at[0], at[2]], pressure.end_m);
        near.extend(self.bodies.keys());
        near.sort_unstable();
        near.dedup();
        for id in near {
            let Some(entity) = self.world.entity(id).filter(|e| e.health().is_some()) else {
                continue;
            };
            // Where it is looked at, and how near its nearest point is.
            let (points, distance_m) = match (entity.character(), self.body_place(id)) {
                (Some(character), Some(place)) => {
                    let (a, b, radius) = self.posture_or_default(id).body_capsule(
                        entity.position,
                        entity.rotation_y_deg,
                        character,
                        place,
                    );
                    let near = (from_segment(at, a, b) - radius).max(0.0);
                    (exposure_points(a, b, radius).to_vec(), near)
                }
                _ => {
                    let middle = self.middle_of(entity);
                    (vec![middle], length(minus(middle, at)))
                }
            };
            let whole = pressure.damage_at(distance_m);
            if whole.is_nan() || whole <= 0.0 {
                continue;
            }
            let seen = points
                .iter()
                .filter(|p| self.burst_sees(pending, **p, id))
                .count();
            let exposed = seen as f64 / points.len() as f64;
            if seen == 0 {
                continue;
            }
            let towards = points
                .get(points.len() / 2)
                .map_or([0.0; 3], |middle| minus(*middle, at));
            let Some(health) = self.world.entity_mut(id).and_then(Entity::health_mut) else {
                continue;
            };
            let damage = (whole * exposed - health.armor).max(0.0);
            hurt.push(Hurt {
                target: id,
                distance_m,
                exposed,
                pressure_kpa: pressure.peak_kpa(distance_m),
                damage,
            });
            if damage <= 0.0 {
                continue;
            }
            if health.is_down() {
                downs.extend(incapacity::hit_downed(
                    &self.world,
                    &mut self.downs,
                    &mut self.bleeds,
                    &mut self.pending_downs,
                    id,
                    damage,
                    who,
                    None,
                    tick,
                    incapacity::DeathCause::Damage,
                ));
                continue;
            }
            health.current = (health.current - damage).max(0.0);
            let down = health.is_down();
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let front = entity.character().map(|c| 2.0 * c.radius_m * c.height_m);
            if front.is_none() {
                // A breakable or a standing plant that is used up: the tick brings it about.
                self.at_stake.push(id);
                if who != EntityId::NOBODY {
                    self.at_stake_by.insert(id, who);
                }
                self.note_felling_direction(id, towards);
            }
            if !down {
                continue;
            }
            if let Some(front) = front {
                // What pushes the body as it falls: the pressure on its front.
                let ns = pressure.impulse_pa_s(distance_m) * front * exposed;
                let dir = ray::normalize(towards).unwrap_or([0.0; 3]);
                self.note_struck(id, dir.map(|d| d * ns));
            }
            self.goes_down(id, who, None, tick);
            downs.push(EventKind::Down {
                who,
                target: id,
                zone: None,
                delayed: false,
                cause: None,
            });
        }
        hurt
    }

    /// Pushes every rigid body in reach and in sight of the burst, in id order.
    fn push_of(&mut self, pending: &Pending) {
        let burst = Arc::clone(&pending.burst);
        let Some(pressure) = &burst.pressure else {
            return;
        };
        let at = pending.point;
        let reach = pressure.end_m;
        let bodies: Vec<EntityId> = self
            .rigids
            .iter()
            .copied()
            .filter(|id| self.physics.is_dynamic(*id) == Some(true))
            .filter(|id| {
                self.physics
                    .centre_of_mass(*id)
                    .is_ok_and(|c| length(minus(c, at)) <= reach)
            })
            .collect();
        for id in bodies {
            let (Ok((mass_kg, centre)), Some(radius)) = (
                self.physics.mass_properties(id),
                self.world
                    .entity(id)
                    .and_then(|e| colliders::dynamic(&self.world, e).ok())
                    .map(|spec| colliders::bounding_radius(&spec.shape)),
            ) else {
                continue;
            };
            let away = minus(centre, at);
            let Some(dir) = ray::normalize(away) else {
                continue;
            };
            if !self.burst_sees(pending, centre, id) {
                continue;
            }
            let near = (length(away) - radius).max(0.0);
            let front = core::f64::consts::PI * radius * radius;
            let ns = (pressure.impulse_pa_s(near) * front).min(mass_kg * PUSH_MAX_MPS);
            if !(ns.is_finite() && ns > 0.0) {
                continue;
            }
            // (A body somebody holds is moved by the hands, and refuses.)
            let _ = self.impulse_body(id, dir.map(|d| d * ns), [0.0; 3], None);
        }
    }

    /// Throws the fragments of the burst `number` that fit: how many did.
    fn throw_fragments(&mut self, pending: &Pending, who: EntityId, number: u64) -> u32 {
        let burst = Arc::clone(&pending.burst);
        let Some(f) = &burst.fragments else {
            return 0;
        };
        let room = MAX_LIVE_FRAGMENTS
            .saturating_sub(self.live_fragments())
            .min(MAX_PROJECTILES.saturating_sub(self.projectiles.len()));
        let count = (f.count as usize).min(room);
        let mut rng = pending.cause.draws(self.world.seed);
        for _ in 0..count {
            let dir = direction(&mut rng);
            // What numbers its own draws at the surfaces it meets, unlike any shot's.
            let draw = rng.next_u64();
            let id = self.next_projectile;
            self.next_projectile = self.next_projectile.saturating_add(1);
            self.projectiles.push(Projectile {
                id,
                shooter: who,
                number: draw,
                position: pending.point,
                velocity: dir.map(|d| d * f.speed_mps),
                age_s: 0.0,
                mass_kg: f.mass_kg,
                ballistic_coefficient: f.ballistic_coefficient,
                damage_per_joule: f.damage_per_joule,
                max_flight_s: f.max_flight_s,
                diameter_mm: f.diameter_mm,
                penetrator: f.penetrator,
                tissue_depth_m: f.tissue_depth_m,
                tissue_left_m: f.tissue_depth_m,
                fragmentation: None,
                fragmented: false,
                turns: 0,
                // Nothing shows of one: a round without a tracer.
                round: pending.round.clone(),
                muzzle: pending.point,
                tracer: None,
                penetration: f
                    .penetration_mm
                    .zip(f.penetration_ref_mps)
                    .map(|(mm, ref_mps)| Penetration { mm, ref_mps }),
                burst: Some(number),
                within: pending.within,
                bursts: None,
            });
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The sound of the `burst` event `kind`, of the tick that just ended.
    pub(crate) fn burst_source(&self, kind: &EventKind) -> Option<SoundSource> {
        self.world.sound.as_ref()?;
        let EventKind::Burst {
            who,
            point,
            level_db: Some(level_db),
            sound_event,
            ai_hears,
            ..
        } = kind
        else {
            return None;
        };
        Some(SoundSource {
            kind: SoundKind::Burst,
            source: who.unwrap_or(EntityId::NOBODY),
            point: *point,
            level_db: *level_db,
            tick: self.tick,
            start_tick: self.tick.saturating_sub(1),
            until_tick: 0,
            round: None,
            surface: None,
            event: sound_event.clone(),
            own_hears: true,
            ai_hears: *ai_hears,
        })
    }

    /// Writes the fuzes, the waiting bursts and their numbers, and what is a burst's of the
    /// projectiles, in the state hash: nothing for a world without any.
    pub(crate) fn hash_bursts(&self, hasher: &mut StateHasher) {
        if self.has_bursts() || !self.bursts.waiting.is_empty() {
            hasher.write_u64(HASH_MARK_BURSTS);
            for n in [self.bursts.last, self.bursts.commanded, self.bursts.dropped] {
                hasher.write_u64(n);
            }
            hasher.write_u64(self.bursts.lit.len() as u64);
            for (id, lit) in &self.bursts.lit {
                for n in [id.0, lit.who.0, lit.at_tick] {
                    hasher.write_u64(n);
                }
            }
            hasher.write_u64(self.bursts.waiting.len() as u64);
            for p in &self.bursts.waiting {
                for n in p.cause.words() {
                    hasher.write_u64(n);
                }
                for n in [
                    p.who.0,
                    p.within.map_or(0, |id| id.0),
                    p.target.map_or(0, |id| id.0),
                ] {
                    hasher.write_u64(n);
                }
                for v in p.point {
                    hasher.write_f64(v);
                }
                // What goes off, whole: a command brings its own, which no document has. Its
                // fields in their order, each number to the last bit.
                hasher.write_str(&format!("{:?}", p.burst));
            }
        }
        let marked = || {
            self.projectiles
                .iter()
                .filter(|p| p.burst.is_some() || p.bursts.is_some())
        };
        if marked().next().is_some() {
            hasher.write_u64(HASH_MARK_BURST_ROUNDS);
            for p in marked() {
                hasher.write_u64(p.id);
                hasher.write_u64(p.burst.unwrap_or(0));
                hasher.write_u64(p.within.map_or(0, |id| id.0));
                hasher.write_bool(p.bursts.is_some());
                hasher.write_f64(p.bursts.as_ref().map_or(0.0, |b| b.arm_m));
            }
        }
    }
}

/// The name of the surface a hit on `target` is on, for what it raises there
/// ([`gamecraft_world::BySurface`]): the plate or the material it struck, else what the entity
/// is made of, else [`SURFACE_BODY`] for a character's own body.
pub fn surface_of_hit<'a>(
    world: &'a World,
    target: Option<EntityId>,
    material: Option<&'a str>,
    plate: Option<&'a str>,
) -> Option<&'a str> {
    let entity = target.and_then(|id| world.entity(id));
    plate
        .or(material)
        .or_else(|| Some(entity?.made_of()?.material.as_str()))
        .or_else(|| entity?.character().map(|_| SURFACE_BODY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_directions_are_even_over_the_sphere() {
        let mut rng = Cause::Command(1).draws(7);
        let n = 20_000;
        let (mut sum, mut up, mut near_pole) = ([0.0; 3], 0, 0);
        for _ in 0..n {
            let d = direction(&mut rng);
            assert!((length(d) - 1.0).abs() < 1e-12);
            for (s, c) in sum.iter_mut().zip(d) {
                *s += c;
            }
            up += usize::from(d[1] > 0.0);
            // The cap within 60 degrees of the pole is a quarter of the sphere.
            near_pole += usize::from(d[1] > 0.5);
        }
        assert!(length(sum) / f64::from(n) < 0.02, "{sum:?}");
        let share = |k: usize| k as f64 / f64::from(n);
        assert!((share(up) - 0.5).abs() < 0.015, "{up}");
        assert!((share(near_pole) - 0.25).abs() < 0.015, "{near_pole}");
    }

    #[test]
    fn a_body_is_looked_at_from_its_soles_to_its_crown() {
        let points = exposure_points([0.0, 0.3, 0.0], [0.0, 1.5, 0.0], 0.3);
        let heights = points.map(|p| p[1]);
        for (got, want) in heights.iter().zip([0.03, 0.465, 0.9, 1.335, 1.77]) {
            assert!((got - want).abs() < 1e-12, "{heights:?}");
        }
        assert!((from_segment([2.0, 9.5, 0.0], [0.0; 3], [2.0, 0.0, 0.0]) - 9.5).abs() < 1e-12);
        assert!((from_segment([5.0, 4.0, 0.0], [0.0; 3], [2.0, 0.0, 0.0]) - 5.0).abs() < 1e-12);
    }
}
