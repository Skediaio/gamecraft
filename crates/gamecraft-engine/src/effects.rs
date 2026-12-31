//! Effects while playing (`docs/design/effects.md`): the runs of emitters the running world
//! shows, outside the world document and outside the state hash.
//!
//! A run is one emitter let out from one place from one tick on: a burst (a hit, a command's
//! `effect.burst`) or a rate that lasts until it is stopped (an entity's standing `effect`
//! component, a command's `effect.emit`, the dust of a wheel). The engine never steps a
//! particle: that is the host's, with VisionCraft's particles, when a picture is taken. What
//! the engine keeps is where each run is at every tick it moved (its origin, from the tick it
//! started), so that a picture of tick 400 shows the particles of a run started at tick 300
//! where its entity stood at each tick since: a camp fire on a cart follows the cart, and a
//! picture of an earlier tick shows it where it was.
//!
//! Every number here is a cap or a default with a name. The caps are VisionCraft's
//! (4096 particles in a run, 16384 over every run, 64 runs); a run that asks for more than
//! there is room for is cut to the room, and the cut is said in the run's `capped` note, so a
//! picture shows fewer particles but never none.

use std::collections::BTreeMap;

use gamecraft_math::{DQuat, DVec3, Portable};
use gamecraft_sim::{DT, Event, EventKind, Sim};
use gamecraft_world::{Effect, Emission, Emitter, EntityId, Impact, SURFACE_BODY, World};

use crate::session::Session;

/// The most particles alive in one run (VisionCraft's cap).
pub const PARTICLES_PER_RUN: usize = 4096;
/// The most particles alive over every run (VisionCraft's cap).
pub const PARTICLES_TOTAL: usize = 16_384;
/// The most runs at once (VisionCraft's cap).
pub const RUNS_MAX: usize = 64;
/// How long the origin of a run is kept after nothing it let out lives: a picture may be
/// taken of a tick up to this long ago.
pub const ORIGINS_KEEP_S: f64 = 2.0;

/// Particles in a burst asked of a preset that is a rate (smoke), or with neither `count`
/// nor `per_s`: a hand's worth.
pub const EFFECT_DEFAULT_BURST: u32 = 64;
/// Particles in the burst a hit raises where the material names none.
pub const IMPACT_DUST_COUNT: u32 = 36;
/// Particles in the burst a hit on a hard material raises where the material names none.
pub const IMPACT_SPARKS_COUNT: u32 = 24;
/// Particles in the burst a hit on a character's body raises where its material names none: a
/// small dark puff.
pub const IMPACT_BODY_COUNT: u32 = 12;
/// The colours of that puff over a particle's life: a dark red-brown that fades out.
const IMPACT_BODY_COLOR: [[f32; 4]; 2] = [[0.13, 0.045, 0.035, 0.6], [0.09, 0.05, 0.04, 0.0]];
/// Particles in the splash a round raises where it meets the surface of a water area whose
/// material names none (`splash`, a crown of droplets).
pub const IMPACT_SPLASH_COUNT: u32 = 48;
/// Particles in the splash a character's landing raises in a water area whose material names
/// none: a body makes more of a splash than a round.
pub const LANDING_SPLASH_COUNT: u32 = 160;
/// The share of a hit's burst that a ricochet raises (a glancing round throws less than one
/// that stops), and the least it raises whatever the hit's.
pub const RICOCHET_SHARE: f64 = 1.0 / 3.0;
pub const RICOCHET_COUNT_MIN: u32 = 8;
/// The share of a hit's lifetimes a ricochet's particles live: a short burst.
pub const RICOCHET_LIFETIME_SHARE: f64 = 0.6;
/// Particles a second a rolling wheel raises on soft ground, where the ground's material
/// names none.
pub const WHEEL_DUST_PER_S: f64 = 14.0;
/// A wheel raises dust once the vehicle drives this fast (metres a second).
pub const WHEEL_DUST_START_MPS: f64 = 1.5;
/// Below this speed a rolling wheel raises nothing new.
pub const WHEEL_DUST_STOP_MPS: f64 = 0.5;
/// How long a wheel that stopped rolling keeps its run before it is stopped, in ticks.
pub const WHEEL_DUST_STOP_TICKS: u64 = 6;
/// The least ticks between two runs of one wheel (a wheel that raises dust in bursts as the
/// vehicle sways does not make a run a tick).
pub const WHEEL_DUST_RESTART_TICKS: u64 = 15;

/// How an emitter is placed: where it stands and how it is turned, a unit quaternion
/// `[x, y, z, w]`. The emitter's own direction is in this frame (+Y is up unless the
/// emitter says otherwise).
#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    /// A place given once, in world metres: a hit, a command's `at`.
    Free {
        position: [f64; 3],
        rotation: [f64; 4],
    },
    /// A point of an entity, `offset_m` from its origin in its own frame: the emitter goes
    /// where the entity goes and turns as it turns.
    Entity {
        entity: EntityId,
        offset_m: [f64; 3],
    },
    /// The contact point of a wheel of a vehicle, each tick it touches the ground; its up is
    /// the ground's normal.
    Wheel { vehicle: EntityId, wheel: usize },
}

/// What started a run.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// `effect.emit` or `effect.burst`.
    Command,
    /// The standing `effect` component of an entity.
    Standing(EntityId),
    /// A projectile's hit.
    Impact,
    /// A projectile's hit on the body of this character.
    BodyImpact(EntityId),
    /// A round met the surface of a water area, or a character landed in one: the water
    /// area's entity.
    Splash(EntityId),
    /// A round glanced off a surface.
    Ricochet,
    /// Something went off: the effect its burst names (`docs/design/burst.md`).
    Burst,
    /// The wheel `wheel` of `vehicle` rolling on the ground.
    Wheels(EntityId, usize),
    /// Soil that falls from the tool of this entity.
    Soil(EntityId),
    /// The dust that soil raises where it lands.
    SoilDust(EntityId),
}

impl Source {
    /// Its name in an answer.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Standing(_) => "standing",
            Self::Impact | Self::BodyImpact(_) => "impact",
            Self::Splash(_) => "splash",
            Self::Ricochet => "ricochet",
            Self::Burst => "burst",
            Self::Wheels(..) => "wheels",
            Self::Soil(_) => "soil",
            Self::SoilDust(_) => "soil_dust",
        }
    }
}

/// Where a run was at a tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    pub tick: u64,
    pub position: [f64; 3],
    pub rotation: [f64; 4],
}

/// One emitter let out, from `start_tick` on.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub id: u64,
    pub emitter: Emitter,
    pub anchor: Anchor,
    pub source: Source,
    pub start_tick: u64,
    /// The tick it stopped letting particles out (`None` while it lets them out, or for a
    /// burst, which stops the tick it starts).
    pub stop_tick: Option<u64>,
    /// Why the emitter is not the one asked for, when a cap cut it.
    pub capped: Option<String>,
    /// Where it stood, in tick order, at least from its start.
    pub origins: Vec<Origin>,
}

impl Run {
    /// The ticks a particle of this run lives at most.
    fn life_ticks(&self) -> u64 {
        (self.emitter.lifetime_max() * gamecraft_sim::TICK_HZ as f64).ceil() as u64
    }

    /// The tick from which it lets nothing more out: a burst's start, a rate's stop or the
    /// end of its duration.
    pub fn end_tick(&self) -> Option<u64> {
        match self.emitter.emission {
            Emission::Burst { .. } => Some(self.start_tick),
            Emission::Rate { .. } => self.stop_tick.or_else(|| {
                self.emitter
                    .duration_s
                    .map(|d| self.start_tick + (d * gamecraft_sim::TICK_HZ as f64).ceil() as u64)
            }),
        }
    }

    /// Whether it still lets particles out at `tick`.
    pub fn emitting_at(&self, tick: u64) -> bool {
        self.end_tick().is_none_or(|end| tick < end)
    }

    /// Whether nothing it let out lives at `tick`.
    pub fn over_at(&self, tick: u64) -> bool {
        self.end_tick()
            .is_some_and(|end| tick.saturating_sub(end) > self.life_ticks())
    }

    /// The most particles it has alive at once: what it asks of the total.
    pub fn demand(&self) -> usize {
        match self.emitter.emission {
            Emission::Burst { count } => count as usize,
            Emission::Rate { per_s } => (per_s * self.emitter.lifetime_max()).ceil() as usize,
        }
    }

    /// Cuts its emission to `room` particles, with the note that says so.
    pub(crate) fn cut_to(&mut self, room: usize) {
        let room = room.clamp(1, PARTICLES_PER_RUN);
        let note = match self.emitter.emission {
            Emission::Burst { count } => {
                let cut = count.min(room as u32);
                self.emitter.emission = Emission::Burst { count: cut };
                format!("`count` {count} cut to {cut}: at most {room} particles have room")
            }
            Emission::Rate { per_s } => {
                let cut = (room as f64 - 0.5) / self.emitter.lifetime_max();
                self.emitter.emission = Emission::Rate { per_s: cut };
                format!(
                    "`per_s` {per_s} cut to {cut:.1}: at most {room} particles of it have room at \
                     once"
                )
            }
        };
        self.capped = Some(note);
    }

    /// Where it is at `tick`: its last origin not after it.
    pub fn origin_at(&self, tick: u64) -> Option<&Origin> {
        self.origins
            .iter()
            .rev()
            .find(|o| o.tick <= tick)
            .or(self.origins.first())
    }
}

/// A wheel's dust: the run it has and until when it rolled.
#[derive(Clone, Debug, Default, PartialEq)]
struct WheelDust {
    run: Option<u64>,
    rolling_until: u64,
    next_start: u64,
}

/// The runs playing, and the caps.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectRing {
    runs: Vec<Run>,
    wheels: BTreeMap<(EntityId, usize), WheelDust>,
    pub(crate) pours: crate::soil_falls::Pours,
    next_id: u64,
    /// The runs a cap refused (nothing could be cut).
    dropped: u64,
}

impl Default for EffectRing {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            wheels: BTreeMap::new(),
            pours: Default::default(),
            // Ids start at 1, as entity ids do.
            next_id: 1,
            dropped: 0,
        }
    }
}

impl EffectRing {
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }

    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Run> {
        self.runs.iter_mut().find(|r| r.id == id)
    }

    pub fn get(&self, id: u64) -> Option<&Run> {
        self.runs.iter().find(|r| r.id == id)
    }

    /// The run of an entity's standing `effect` component, while it lets particles out.
    pub fn standing_of(&self, entity: EntityId) -> Option<&Run> {
        self.runs.iter().find(|r| {
            matches!(r.source, Source::Standing(e) if e == entity) && r.emitting_at(u64::MAX)
        })
    }

    /// What the runs ask of the total, in particles.
    pub fn demand(&self) -> usize {
        self.runs.iter().map(Run::demand).sum()
    }

    /// The runs a cap refused since the simulation started.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Admits `run` at tick `now`, cut to the room there is; refused when nothing fits.
    /// Returns the notes of what was cut or dropped, for the answer.
    pub fn push(&mut self, mut run: Run, now: u64) -> Result<Vec<String>, String> {
        self.prune(now);
        // It starts now, wherever it stands.
        run.start_tick = now;
        for origin in run.origins.iter_mut() {
            origin.tick = now;
        }
        let mut notes = Vec::new();
        // The room there is: under the total, and never more than one run may hold.
        let room = PARTICLES_TOTAL
            .saturating_sub(self.demand())
            .min(PARTICLES_PER_RUN);
        if room == 0 {
            self.dropped = self.dropped.saturating_add(1);
            return Err(format!(
                "no room for another effect: the {} runs playing ask for all {PARTICLES_TOTAL} \\
                 particles; effect.stop ends one, effect.clear forgets them, or wait until they \\
                 are over",
                self.runs.len()
            ));
        }
        if run.demand() > room {
            run.cut_to(room);
            notes.extend(run.capped.clone());
        }
        if self.runs.len() >= RUNS_MAX {
            // The run that is over goes first, else the oldest.
            let gone = self.runs.iter().position(|r| r.over_at(now)).unwrap_or(0);
            if let Some(old) = self.runs.get(gone) {
                notes.push(format!(
                    "run {} was dropped: at most {RUNS_MAX} effects play at once",
                    old.id
                ));
            }
            self.runs.remove(gone);
        }
        run.id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.runs.push(run);
        Ok(notes)
    }

    /// Stops letting particles out the run with id `id`, or with no id every run a command
    /// started; those that already stopped are left as they are. Returns the ids stopped.
    pub fn stop(&mut self, id: Option<u64>, now: u64) -> Vec<u64> {
        let mut stopped = Vec::new();
        for run in self.runs.iter_mut().filter(|r| match id {
            // Without an id only what a command started: the world's own emitters (a fire
            // that is a component, the dust of wheels) are the world's to keep.
            None => matches!(r.source, Source::Command),
            Some(id) => r.id == id,
        }) {
            // One that lets nothing more out already (stopped, or its duration over) is left.
            if run.stop_tick.is_none()
                && matches!(run.emitter.emission, Emission::Rate { .. })
                && run.emitting_at(now)
            {
                run.stop_tick = Some(now);
                stopped.push(run.id);
            }
        }
        stopped
    }

    /// Forgets the runs with id `id`, or every one. Returns how many.
    pub fn clear(&mut self, id: Option<u64>) -> usize {
        let before = self.runs.len();
        self.runs.retain(|r| !id.is_none_or(|id| r.id == id));
        let kept: Vec<u64> = self.runs.iter().map(|r| r.id).collect();
        self.wheels
            .retain(|_, w| w.run.is_some_and(|id| kept.contains(&id)));
        if id.is_none() {
            self.pours.clear();
        }
        before - self.runs.len()
    }

    /// Forgets what is over at `now`, and the origins nothing alive can need.
    pub fn prune(&mut self, now: u64) {
        self.runs.retain(|r| !r.over_at(now));
        let kept: Vec<u64> = self.runs.iter().map(|r| r.id).collect();
        self.wheels
            .retain(|_, w| w.rolling_until >= now || w.run.is_some_and(|id| kept.contains(&id)));
        let keep = (ORIGINS_KEEP_S * gamecraft_sim::TICK_HZ as f64) as u64;
        for run in self.runs.iter_mut() {
            let until = now.saturating_sub(run.life_ticks() + keep);
            let gone = run.origins.iter().take_while(|o| o.tick < until).count();
            run.origins
                .drain(..gone.min(run.origins.len().saturating_sub(1)));
        }
    }

    /// The wheels that roll, for one tick ([`tick`]): each rolling wheel keeps or starts a
    /// run where it touches the ground; a wheel not in the list stops its run after a grace.
    fn update_wheels(&mut self, now: u64, rolling: &[Rolling], dust: Option<&Emitter>) {
        for r in rolling {
            let key = (r.vehicle, r.wheel);
            let mut entry = self.wheels.get(&key).cloned().unwrap_or_default();
            'wheel: {
                if r.speed >= WHEEL_DUST_START_MPS {
                    entry.rolling_until = now.saturating_add(WHEEL_DUST_STOP_TICKS);
                }
                if entry.rolling_until < now {
                    break 'wheel;
                }
                let Some(dust) = dust else {
                    break 'wheel;
                };
                // A run that still lets particles out: keep it where the wheel is.
                let live = entry
                    .run
                    .and_then(|id| self.runs.iter_mut().find(|run| run.id == id))
                    .filter(|run| run.emitting_at(now) && !run.over_at(now));
                if let Some(run) = live {
                    push_origin(run, now, r.point, frame_up(r.normal));
                    break 'wheel;
                }
                if now < entry.next_start {
                    break 'wheel;
                }
                let rotation = frame_up(r.normal);
                let run = Run {
                    id: 0,
                    emitter: dust.clone(),
                    anchor: Anchor::Wheel {
                        vehicle: r.vehicle,
                        wheel: r.wheel,
                    },
                    source: Source::Wheels(r.vehicle, r.wheel),
                    start_tick: now,
                    stop_tick: None,
                    capped: None,
                    origins: vec![Origin {
                        tick: now,
                        position: r.point,
                        rotation,
                    }],
                };
                entry.next_start = now.saturating_add(WHEEL_DUST_RESTART_TICKS);
                if self.push(run, now).is_ok() {
                    entry.run = self.runs.last().map(|run| run.id);
                }
            }
            self.wheels.insert(key, entry);
        }
        // Wheels that stopped rolling, lost their vehicle, or whose ground turned hard: their
        // run stops once the grace is over.
        let ended: Vec<(EntityId, usize)> = self
            .wheels
            .iter()
            .filter(|(_, w)| w.rolling_until < now)
            .map(|(key, _)| *key)
            .collect();
        for key in ended {
            let id = self.wheels.get_mut(&key).and_then(|entry| entry.run.take());
            if let Some(id) = id {
                self.stop(Some(id), now);
            }
        }
    }
}

/// A wheel that rolls on the ground this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rolling {
    vehicle: EntityId,
    wheel: usize,
    point: [f64; 3],
    normal: [f64; 3],
    speed: f64,
}

/// A point of the ground, turned so that +Y is its normal.
fn frame_up(normal: [f64; 3]) -> [f64; 4] {
    let n = DVec3::from_array(normal);
    let up = DVec3::Y;
    let rotation = if normal.iter().all(|c| c.is_finite()) && (n - up).length() < 1e-9 {
        DQuat::IDENTITY
    } else if normal.iter().all(|c| c.is_finite()) && n.length() > 1e-6 {
        DQuat::from_rotation_arc(up, n.normalize())
    } else {
        DQuat::IDENTITY
    };
    rotation.to_array()
}

/// A vector of length 1 when `v` is finite and has a direction.
fn unit(v: [f64; 3]) -> Option<DVec3> {
    let d = DVec3::from_array(v);
    (v.iter().all(|c| c.is_finite()) && d.length() > 1e-6).then(|| d.normalize())
}

/// The way the sparks of a glancing round go: the way it flies on (`direction`), turned
/// towards the surface's outward `normal` as far as it takes for the burst's cone to clear
/// the surface. Every particle's direction lies within `spread_deg` of the burst's
/// (`docs/design/effects.md`), so a round that skips off at a shallow angle would else send
/// the better part of its sparks into what it bounced off, where they are not seen. A spread
/// of 90 degrees or more cannot be kept off the surface: the burst then goes straight up. A
/// way or a normal without a direction gives up (the way, when the normal alone is lost).
fn spray(direction: [f64; 3], normal: [f64; 3], spread_deg: f64) -> [f64; 3] {
    let Some(d) = unit(direction) else {
        return DVec3::Y.to_array();
    };
    let Some(n) = unit(normal) else {
        return d.to_array();
    };
    if !spread_deg.is_finite() || spread_deg <= 0.0 {
        return d.to_array();
    }
    if spread_deg >= 90.0 {
        return n.to_array();
    }
    // The sine of the way's elevation above the surface, and the one it needs.
    let out = d.dot(n);
    let need = gamecraft_math::deg_to_rad(spread_deg).psin();
    if out >= need {
        return d.to_array();
    }
    // Of the ways `d + k n`, the one with the elevation needed has this `k`: turning towards
    // the normal keeps the side of the surface the round flies off to.
    let k = -out + need * ((1.0 - out * out).max(0.0) / (1.0 - need * need)).sqrt();
    (d + n * k).normalize().to_array()
}

/// Notes where a run is at `now`, when it moved.
pub(crate) fn push_origin(run: &mut Run, now: u64, position: [f64; 3], rotation: [f64; 4]) {
    let moved = run
        .origins
        .last()
        .is_none_or(|o| o.position != position || o.rotation != rotation);
    if moved {
        run.origins.push(Origin {
            tick: now,
            position,
            rotation,
        });
    }
}

/// What a hit, and a wheel, raise on a material: what its `effect` says, else the defaults
/// of its hardness (`docs/design/effects.md`, *Defaults*).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raised {
    /// The burst of a hit (`None`: nothing).
    pub hit: Option<Emitter>,
    /// The rate of a rolling wheel on it (`None`: nothing, as for anything hard).
    pub wheels: Option<Emitter>,
}

impl Raised {
    /// Of the material named `material` in `world` (`None`: the ground, or no table).
    pub fn of(world: &World, material: Option<&str>) -> Raised {
        let entry = material.and_then(|m| world.material(m));
        let hard = entry.is_some_and(|m| m.hard);
        let Some(effect) = entry.and_then(|m| m.effect.as_ref()) else {
            return if hard {
                Raised {
                    hit: Some(impact_sparks(world)),
                    wheels: None,
                }
            } else {
                Raised {
                    hit: Some(impact_dust(world)),
                    wheels: Some(wheel_dust(world)),
                }
            };
        };
        let Some(emitter) = world.resolve_effect(effect).ok().flatten() else {
            return Raised::default();
        };
        let hit = Some(hit_of(emitter.clone(), IMPACT_DUST_COUNT));
        let wheels = if hard {
            None
        } else {
            Some(Emitter {
                emission: Emission::Rate {
                    per_s: match emitter.emission {
                        Emission::Rate { per_s } => per_s,
                        Emission::Burst { count } => count as f64,
                    },
                },
                ..emitter
            })
        };
        Raised { hit, wheels }
    }

    /// What a hit raises on the body of a character struck in something made of `material` (a
    /// plate it wears, else its own `material`): what a hit on that material raises when its
    /// `effect` says so (`none`: nothing) or it is hard, else the small dark puff of a body
    /// ([`impact_body`]).
    pub fn of_body(world: &World, material: Option<&str>) -> Option<Emitter> {
        match material.and_then(|m| world.material(m)) {
            Some(entry) if entry.hard || entry.effect.is_some() => Self::of(world, material).hit,
            _ => Some(impact_body(world)),
        }
    }

    /// What a surface of the water area `entity` raises when something meets its surface
    /// going down: the burst its material's `effect` says of a hit (as [`Self::of`] reads
    /// it, with `count` for a material whose emitter is a rate or names no count), else the
    /// `splash` preset with `count` particles. `None` when the material turns it off, or
    /// when the splash preset was overridden by an emitter that is no burst to make.
    pub fn splash(world: &World, entity: EntityId, count: u32) -> Option<Emitter> {
        let material = world
            .entity(entity)
            .and_then(|e| e.made_of())
            .map(|made_of| made_of.material.as_str());
        let own = material
            .and_then(|m| world.material(m))
            .and_then(|m| m.effect.as_ref());
        match own {
            Some(effect) => world
                .resolve_effect(effect)
                .ok()
                .flatten()
                .map(|emitter| hit_of(emitter, count)),
            None => Some(splash_of(world, count)),
        }
    }
}

/// The burst a hit makes of an emitter: its own count when it is a burst of some, else
/// `count` (a rate is no burst; a hit is one).
fn hit_of(emitter: Emitter, count: u32) -> Emitter {
    Emitter {
        emission: match emitter.emission {
            Emission::Burst { count: own } if own > 0 => Emission::Burst { count: own },
            _ => Emission::Burst { count },
        },
        duration_s: None,
        ..emitter
    }
}

/// The `splash` preset as the world has it (a pack's of the same id stands in for the
/// engine's) as a burst of `count` droplets: the engine's count where the preset is the
/// engine's own, the pack's where it named one; a rate is no splash, and is made a burst of
/// `count`.
fn splash_of(world: &World, count: u32) -> Emitter {
    let emitter = over_preset(
        world,
        "splash",
        &Effect {
            count: Some(count),
            ..Effect::default()
        },
    );
    match emitter.emission {
        // A rate (a pack's `splash` that is one) is no splash: a burst of the engine's count.
        Emission::Rate { .. } => hit_of(emitter, count),
        Emission::Burst { .. } => emitter,
    }
}

/// The emitter an effect names over the preset `id` as the world has it, and `fields`: the
/// engine's own default. Where the preset is the engine's, `fields` are laid over it whole, as
/// they always were. Where a pack replaced the preset ([`gamecraft_world::EFFECT_PRESET_ENGINE`]
/// is not its pack), the pack's numbers win, field by field: `fields` are laid over only where
/// the pack's emitter still has the engine's own preset's number (it never spoke of the field,
/// so the default of what is left is the engine's to choose). So a pack decides its own
/// effect, and the engine's default is a default.
pub(crate) fn over_preset(world: &World, id: &str, fields: &Effect) -> Emitter {
    let engine = match Effect::new(id).resolve() {
        Ok(Some(engine)) => engine,
        _ => return Emitter::default(),
    };
    let Some(found) = world.effect_preset(id) else {
        return engine;
    };
    // A cap against a count that is not in range: a pack's emitter was checked when the host
    // handed it over, and what is not in range now never got in (the engine's own stays).
    if !found.emitter.in_range() {
        return Effect::new(id)
            .with(fields)
            .resolve()
            .ok()
            .flatten()
            .filter(|emitter| emitter.in_range())
            .unwrap_or(engine);
    }
    if found.pack == gamecraft_world::EFFECT_PRESET_ENGINE {
        return Effect::new(id)
            .with(fields)
            .resolve()
            .ok()
            .flatten()
            .unwrap_or(engine);
    }
    // A pack's emitter is whole, and was checked in range when the host handed it over.
    kept(&found.emitter, &engine, fields)
}

/// `pack`, a preset a pack gave, with `fields` over it where the pack left the engine's own
/// preset's number standing (`engine`). A count or a rate in `fields` is laid over only where
/// the pack kept the engine's own emission; a rate asked of a pack's burst is that many
/// particles a second, and a burst asked of a pack's rate is a burst of that many.
fn kept(pack: &Emitter, engine: &Emitter, fields: &Effect) -> Emitter {
    let mut out = pack.clone();
    if pack.emission == engine.emission {
        if let Some(per_s) = fields.per_s {
            out.emission = Emission::Rate { per_s };
        } else if let Some(count) = fields.count {
            out.emission = Emission::Burst { count };
        }
        if let Some(duration) = fields.duration_s {
            out.duration_s = Some(duration);
        }
    }
    if let Some(lifetime) = fields.lifetime_s
        && pack.lifetime_s == engine.lifetime_s
    {
        out.lifetime_s = lifetime;
    }
    if let Some(speed) = fields.speed_mps
        && pack.speed_mps == engine.speed_mps
    {
        out.speed_mps = speed;
    }
    if let Some(size) = fields.size_m
        && pack.size_m == engine.size_m
    {
        out.size_m = size;
    }
    if let Some(radius) = fields.radius_m
        && pack.radius_m == engine.radius_m
    {
        out.radius_m = radius;
    }
    if let Some(color) = &fields.color
        && pack.color == engine.color
    {
        out.color = color.clone();
    }
    out
}

/// The burst a hit raises where the material names none and is not hard: a low cloud of
/// dust, over the `dust` preset as the world has it.
pub fn impact_dust(world: &World) -> Emitter {
    over_preset(
        world,
        "dust",
        &Effect {
            count: Some(IMPACT_DUST_COUNT),
            lifetime_s: Some([0.5, 1.1]),
            speed_mps: Some([1.0, 3.0]),
            size_m: Some([0.08, 0.4]),
            ..Effect::default()
        },
    )
}

/// The burst a hit raises where the material names none and is hard: a shower of sparks,
/// over the `sparks` preset as the world has it.
pub fn impact_sparks(world: &World) -> Emitter {
    over_preset(
        world,
        "sparks",
        &Effect {
            count: Some(IMPACT_SPARKS_COUNT),
            speed_mps: Some([2.0, 6.0]),
            ..Effect::default()
        },
    )
}

/// The burst a hit on a character's body raises where its material names none: a small dark
/// puff that is gone in half a second, over the `dust` preset as the world has it.
pub fn impact_body(world: &World) -> Emitter {
    over_preset(
        world,
        "dust",
        &Effect {
            radius_m: Some(0.02),
            count: Some(IMPACT_BODY_COUNT),
            lifetime_s: Some([0.2, 0.5]),
            speed_mps: Some([0.4, 1.4]),
            size_m: Some([0.03, 0.16]),
            color: Some(IMPACT_BODY_COLOR.to_vec()),
            ..Effect::default()
        },
    )
}

/// The rate a rolling wheel raises on soft ground where the material names none, over the
/// `dust` preset as the world has it: a pack's burst is its particles a second, as a
/// material's is ([`Raised::of`]).
pub fn wheel_dust(world: &World) -> Emitter {
    let emitter = over_preset(
        world,
        "dust",
        &Effect {
            per_s: Some(WHEEL_DUST_PER_S),
            lifetime_s: Some([0.8, 1.8]),
            speed_mps: Some([0.5, 1.5]),
            size_m: Some([0.15, 0.8]),
            ..Effect::default()
        },
    );
    Emitter {
        emission: match emitter.emission {
            Emission::Rate { per_s } => Emission::Rate { per_s },
            Emission::Burst { count } => Emission::Rate {
                per_s: count as f64,
            },
        },
        duration_s: None,
        ..emitter
    }
}

/// The burst a ricochet raises: what a hit on the same material raises, made short (a third
/// of its count, at least [`RICOCHET_COUNT_MIN`], and [`RICOCHET_LIFETIME_SHARE`] of its
/// life). `None` when the material's effect turns it off.
pub fn ricochet(world: &World, material: Option<&str>) -> Option<Emitter> {
    let emitter = Raised::of(world, material).hit?;
    let count = match emitter.emission {
        Emission::Burst { count } => count,
        Emission::Rate { per_s } => per_s as u32,
    };
    let short = ((count as f64 * RICOCHET_SHARE).ceil() as u32).max(RICOCHET_COUNT_MIN);
    let life = RICOCHET_LIFETIME_SHARE;
    Some(Emitter {
        emission: Emission::Burst { count: short },
        lifetime_s: [
            (emitter.lifetime_s[0] * life).max(gamecraft_world::limits::EFFECT_LIFETIME_MIN_S),
            (emitter.lifetime_s[1] * life).max(gamecraft_world::limits::EFFECT_LIFETIME_MIN_S),
        ],
        ..emitter
    })
}

/// The emitter of an effect that is known to resolve (a preset with fields in range), over
/// the presets the world has.
pub(crate) fn resolved(world: &World, effect: Effect) -> Emitter {
    world
        .resolve_effect(&effect)
        .ok()
        .flatten()
        .filter(|emitter| emitter.in_range())
        .unwrap_or_else(|| {
            Effect::new("dust")
                .resolve()
                .ok()
                .flatten()
                .unwrap_or_default()
        })
}

fn world_terrain_material(world: &World) -> Option<&str> {
    world.terrain.as_ref().and_then(|t| t.material.as_deref())
}

/// One run for a host to step, on the simulation's clock in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectRun {
    pub id: u64,
    pub emitter: Emitter,
    /// The second it started letting particles out.
    pub start_s: f64,
    /// The second it lets out no more: of a burst its start, of a rate its stop or the end of
    /// its duration (known from the start when it has one); `None` while nothing ends it. A
    /// host steps it as long as it is listed.
    pub stop_s: Option<f64>,
    /// Where it stood, in time order; a host uses the last one not after the second it draws.
    pub origins: Vec<EffectOrigin>,
    /// Why it was cut, if a cap did.
    pub capped: Option<String>,
}

/// Where a run stood at a second.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectOrigin {
    pub at_s: f64,
    pub position: [f64; 3],
    pub rotation: [f64; 4],
}

fn seconds(tick: u64) -> f64 {
    tick as f64 * DT
}

impl EffectRing {
    /// The runs for a host to step ([`Session::effect_runs`]), without those of the hits on
    /// the body of `unseen`, the character the picture looks out of.
    pub fn view(&self, unseen: Option<EntityId>) -> Vec<EffectRun> {
        self.runs
            .iter()
            .filter(|r| !matches!(r.source, Source::BodyImpact(id) if Some(id) == unseen))
            .map(|r| EffectRun {
                id: r.id,
                emitter: r.emitter.clone(),
                start_s: seconds(r.start_tick),
                stop_s: r.end_tick().map(seconds),
                origins: r
                    .origins
                    .iter()
                    .map(|o| EffectOrigin {
                        at_s: seconds(o.tick),
                        position: o.position,
                        rotation: o.rotation,
                    })
                    .collect(),
                capped: r.capped.clone(),
            })
            .collect()
    }
}

/// The standing emitters of a document that is not played, as a host steps them from its own
/// clock: each has been going for longer than anything it lets out lives, so a picture of
/// the document at once shows a steady camp fire.
pub fn document_effects(world: &World, time_s: f64) -> Vec<EffectRun> {
    const WARM_S: f64 = 8.0;
    world
        .entities()
        .filter_map(|e| {
            let effect = e.effect()?;
            let emitter = world.resolve_effect(effect).ok().flatten()?;
            let rotation = e.orientation().quaternion();
            let at = DVec3::from_array(e.position) + rotation * DVec3::from_array(emitter.offset_m);
            Some(EffectRun {
                // An id above every run of a simulation, so a host never takes it for one.
                id: e.id.0 | (1_u64 << 63),
                emitter,
                start_s: time_s - WARM_S,
                stop_s: None,
                origins: vec![EffectOrigin {
                    at_s: time_s - WARM_S,
                    position: at.to_array(),
                    rotation: rotation.to_array(),
                }],
                capped: None,
            })
        })
        .collect()
}

/// A frame turned so that its +Y is `direction` (unit or not, anything finite and non-zero;
/// anything else is up), then yawed by `yaw_deg` about that axis.
pub fn frame(direction: [f64; 3], yaw_deg: f64) -> [f64; 4] {
    let d = DVec3::from_array(direction);
    let length = d.length();
    let up = if direction.iter().all(|c| c.is_finite()) && length > 1e-6 {
        d / length
    } else {
        DVec3::Y
    };
    let turn = if (up - DVec3::Y).length() < 1e-9 {
        DQuat::from_rotation_y(gamecraft_math::deg_to_rad(yaw_deg))
    } else {
        let q = DQuat::from_rotation_arc(DVec3::Y, up);
        q * DQuat::from_rotation_y(gamecraft_math::deg_to_rad(yaw_deg))
    };
    turn.to_array()
}

/// Where an anchor is at a tick: `None` for a place given once (it never moves).
fn pose(world: &World, sim: Option<&Sim>, anchor: &Anchor) -> Option<([f64; 3], [f64; 4])> {
    match anchor {
        Anchor::Free { .. } => None,
        Anchor::Entity { entity, offset_m } => {
            let e = world.entity(*entity)?;
            let rotation = e.orientation().quaternion();
            let position = DVec3::from_array(e.position) + rotation * DVec3::from_array(*offset_m);
            Some((position.to_array(), rotation.to_array()))
        }
        Anchor::Wheel { vehicle, wheel } => {
            let sim = sim?;
            let state = sim.vehicle(*vehicle).ok()?;
            let w = state.wheels.get(*wheel)?;
            Some((w.point, frame_up(w.normal)))
        }
    }
}

/// The entities of the running world that have an `effect` component, in id order: the same
/// entities in the same order as a walk over the world for the component gives, kept level
/// with the world from the entities that changed in it ([`World::changes_since`]) and read by
/// a walk only when they cannot be listed (the first time, other prefabs).
#[derive(Clone, Debug, Default)]
pub(crate) struct Standing {
    /// The world the list was read from; `None` before the first reading.
    as_of: Option<World>,
    /// The entities with an `effect`, in id order.
    ids: Vec<EntityId>,
}

impl Standing {
    /// The entities of `world` with an `effect`, in id order.
    fn of(&mut self, world: &World) -> &[EntityId] {
        let has = |id: &EntityId| world.entity(*id).is_some_and(|e| e.effect().is_some());
        let changes = self
            .as_of
            .as_ref()
            .and_then(|as_of| world.changes_since(as_of));
        match changes {
            Some(changes) => {
                let touched = changes.touched();
                self.ids.retain(|id| touched.binary_search(id).is_err());
                self.ids.extend(changes.changed.iter().copied().filter(has));
                self.ids.sort_unstable();
                self.ids.dedup();
            }
            None => {
                self.ids = world
                    .entities()
                    .filter(|e| e.effect().is_some())
                    .map(|e| e.id)
                    .collect();
            }
        }
        self.as_of = Some(world.clone());
        &self.ids
    }
}

/// Starts the runs of the entities' standing `effect` components the world gained, and stops
/// those of the components it lost or changed. Runs when the running world changed by a
/// command, never for nothing.
pub(crate) fn sync_standing(session: &mut Session, tick: u64) {
    if !std::mem::take(&mut session.play_mut().standing_dirty) {
        return;
    }
    // Asked of the entities that have an `effect`, a list kept level with the world from what
    // changed in it ([`Standing`]), not of a walk over the world for them.
    let mut standing = std::mem::take(&mut session.play_mut().standing);
    let world = session.current_world();
    let wanted: Vec<(EntityId, Emitter)> = standing
        .of(world)
        .iter()
        .filter_map(|id| {
            let e = world.entity(*id)?;
            let effect = e.effect()?;
            let emitter = world.resolve_effect(effect).ok().flatten()?;
            Some((e.id, emitter))
        })
        .collect();
    session.play_mut().standing = standing;
    let ring = &mut session.play_mut().effects;
    for run in ring.runs.iter_mut() {
        if let Source::Standing(entity) = run.source
            && run.stop_tick.is_none()
            && !wanted
                .iter()
                .any(|(id, emitter)| *id == entity && *emitter == run.emitter)
        {
            run.stop_tick = Some(tick);
        }
    }
    for (entity, emitter) in wanted {
        let going = ring.runs.iter().any(|r| {
            matches!(r.source, Source::Standing(e) if e == entity)
                && r.stop_tick.is_none()
                && r.emitter == emitter
        });
        if going {
            continue;
        }
        let _ = ring.push(
            Run {
                id: 0,
                emitter: emitter.clone(),
                anchor: Anchor::Entity {
                    entity,
                    offset_m: emitter.offset_m,
                },
                source: Source::Standing(entity),
                start_tick: tick,
                stop_tick: None,
                capped: None,
                origins: Vec::new(),
            },
            tick,
        );
    }
}

/// The projectiles of a tick whose hits do not raise what any round's does: the fragments of a
/// burst, the rounds that burst, and the rounds whose card says what they raise
/// ([`gamecraft_world::Ammo::impact`]). Empty in a tick without any.
#[derive(Clone, Debug, Default)]
pub(crate) struct Marked(BTreeMap<u64, Mark>);

/// What one of them is.
#[derive(Clone, Debug)]
pub(crate) enum Mark {
    /// A fragment, or a round that goes off where it hits.
    OfBurst,
    /// A round whose card has an `impact`.
    Says(Box<Impact>),
}

impl Mark {
    /// Whether what it did is the burst's to show.
    pub(crate) fn part_of_a_burst(&self) -> bool {
        matches!(self, Mark::OfBurst)
    }
}

impl Marked {
    /// Adds the projectiles in flight in `sim` and those that hit in `events`: asked before the
    /// tick and after it, for a round may be gone by the end of the tick it was fired in.
    pub(crate) fn add(&mut self, sim: &Sim, events: &[Event]) {
        let world = sim.world();
        let says = |round: Option<&str>| {
            let impact = world.ammo(round?)?.impact.clone()?;
            Some(Mark::Says(impact))
        };
        for p in sim.projectiles() {
            let mark = match p.burst {
                Some(_) => Some(Mark::OfBurst),
                None => says(p.round.as_deref()),
            };
            if let Some(mark) = mark {
                self.0.insert(p.id, mark);
            }
        }
        for event in events {
            if let EventKind::Hit {
                projectile,
                round,
                burst,
                bursts,
                ..
            } = &event.kind
            {
                let mark = match burst.is_some() || *bursts {
                    true => Some(Mark::OfBurst),
                    false => says(round.as_deref()),
                };
                if let Some(mark) = mark {
                    self.0.insert(*projectile, mark);
                }
            }
        }
    }

    /// What the projectile `id` is, when it is one of them.
    pub(crate) fn of(&self, id: u64) -> Option<&Mark> {
        self.0.get(&id)
    }

    /// The emitter the round `id` raises on `surface` by its card; the outer `None` when its
    /// card says nothing of it, the inner when it says that nothing is raised.
    fn says(&self, world: &World, id: u64, surface: Option<&str>) -> Option<Option<Emitter>> {
        let Some(Mark::Says(impact)) = self.of(id) else {
            return None;
        };
        impact
            .effect_on(surface)
            .map(|name| once(world, name, IMPACT_DUST_COUNT))
    }
}

/// The emitter of the preset `name` for something that happens once: a rate that says how long
/// it lasts plays as it is, any other is made a burst ([`hit_of`]). `None` for `none` and for a
/// preset the world does not have.
fn once(world: &World, name: &str, count: u32) -> Option<Emitter> {
    let emitter = world.effect_preset(name)?.emitter;
    Some(match (&emitter.emission, emitter.duration_s) {
        (Emission::Rate { .. }, Some(_)) => emitter,
        _ => hit_of(emitter, count),
    })
}

/// What the hits of a tick raise ([`crate::effects::note`]): a burst where each projectile
/// struck something, of what the material says or its hardness does; one on a character's body
/// for each round, where it first met it ([`Raised::of_body`]); a round that went through a wall
/// raises one where it went in and one where it came out; a round that glanced off a surface
/// raises a short one along its new way; and what meets the surface of a water area, a round or
/// a landing, raises the water's splash there.
fn impacts(session: &mut Session, tick: u64, events: &[Event], marked: &Marked) {
    let Some(world) = session.live().map(Sim::world) else {
        return;
    };
    /// A burst to start: its emitter, where it stands and how it is turned, and what started
    /// it (the water area's entity for a splash).
    type Burst = (Emitter, [f64; 3], [f64; 4], Source);
    let mut bursts: Vec<Burst> = Vec::new();
    // What an entity is made of, for a hit on a part of it that names no material.
    let made_of = |id: EntityId| {
        let made_of = world.entity(id)?.made_of()?;
        Some(made_of.material.as_str())
    };
    let is_body = |id: &EntityId| world.entity(*id).is_some_and(|e| e.character().is_some());
    // The bodies struck this tick, by round: a round that goes through the zones of a body, or
    // through a plate into it, raises one burst, where it first met it.
    let mut bodies: Vec<(u64, EntityId)> = Vec::new();
    let mut raise_on_body = |bursts: &mut Vec<Burst>,
                             projectile: u64,
                             body: EntityId,
                             material: Option<&str>,
                             point: [f64; 3],
                             normal: [f64; 3]| {
        if bodies.contains(&(projectile, body)) {
            return;
        }
        bodies.push((projectile, body));
        let material = material.or_else(|| made_of(body));
        let emitter = marked
            .says(world, projectile, material.or(Some(SURFACE_BODY)))
            .unwrap_or_else(|| Raised::of_body(world, material));
        if let Some(emitter) = emitter {
            bursts.push((emitter, point, frame_up(normal), Source::BodyImpact(body)));
        }
    };
    // What a round raises on a surface: what its card says, else what the material does. The
    // burst it is part of shows it all.
    let raise = |bursts: &mut Vec<Burst>,
                 projectile: u64,
                 material: Option<&str>,
                 point: [f64; 3],
                 normal: [f64; 3]| {
        if marked.of(projectile).is_some_and(Mark::part_of_a_burst) {
            return;
        }
        let emitter = marked
            .says(world, projectile, material)
            .unwrap_or_else(|| Raised::of(world, material).hit);
        if let Some(emitter) = emitter {
            bursts.push((emitter, point, frame_up(normal), Source::Impact));
        }
    };
    for event in events {
        match &event.kind {
            // What went off: the effect it names, standing up.
            EventKind::Burst {
                point,
                effect: Some(name),
                ..
            } => {
                if let Some(emitter) = once(world, name, IMPACT_DUST_COUNT) {
                    bursts.push((emitter, *point, frame_up([0.0, 1.0, 0.0]), Source::Burst));
                }
            }
            // A round that goes off where it hit: its burst shows it.
            EventKind::Hit { bursts: true, .. } => {}
            // A round that stopped in something: where it struck.
            EventKind::Hit {
                projectile,
                target,
                point,
                normal,
                material,
                zone,
                plate,
                ..
            } => {
                let struck = plate.as_deref().or(material.as_deref());
                if let Some(body) = target.filter(is_body) {
                    raise_on_body(&mut bursts, *projectile, body, struck, *point, *normal);
                    continue;
                }
                // A zone of a vehicle names no material: the vehicle's own.
                let struck = struck.or_else(|| target.filter(|_| zone.is_some()).and_then(made_of));
                raise(&mut bursts, *projectile, struck, *point, *normal);
            }
            // A round that went through: where it went in, and where it came out with the
            // far side facing away.
            EventKind::Penetrate {
                projectile,
                target,
                point,
                exit,
                normal,
                material,
                zone,
                ..
            } => {
                let struck = material.as_deref();
                if is_body(target) {
                    raise_on_body(&mut bursts, *projectile, *target, struck, *point, *normal);
                    continue;
                }
                let struck = struck.or_else(|| zone.as_ref().and_then(|_| made_of(*target)));
                raise(&mut bursts, *projectile, struck, *point, *normal);
                raise(
                    &mut bursts,
                    *projectile,
                    struck,
                    *exit,
                    [-normal[0], -normal[1], -normal[2]],
                );
            }
            // A round that glanced off: a short burst at the glancing point, along the way it
            // flies on, turned off the surface until the burst clears it (a direction that
            // is not usable is up). The surface of water (no material) raises none of its
            // own: the `splash` beside the ricochet is what it throws up.
            EventKind::Ricochet {
                projectile,
                point,
                material: Some(material),
                direction,
                normal,
                ..
            } if !marked.of(*projectile).is_some_and(Mark::part_of_a_burst) => {
                if let Some(emitter) = ricochet(world, Some(material.as_str())) {
                    let way = spray(*direction, *normal, emitter.spread_deg);
                    bursts.push((emitter, *point, frame(way, 0.0), Source::Ricochet));
                }
            }
            // A round or a landing met the surface of a water area: its splash there, up.
            EventKind::Splash {
                target,
                point,
                projectile,
                ..
            } => {
                let count = if projectile.is_some() {
                    IMPACT_SPLASH_COUNT
                } else {
                    LANDING_SPLASH_COUNT
                };
                if let Some(emitter) = Raised::splash(world, *target, count) {
                    bursts.push((
                        emitter,
                        *point,
                        frame_up([0.0, 1.0, 0.0]),
                        Source::Splash(*target),
                    ));
                }
            }
            _ => continue,
        }
    }
    let ring = &mut session.play_mut().effects;
    for (emitter, position, rotation, source) in bursts {
        let _ = ring.push(
            Run {
                id: 0,
                emitter,
                anchor: Anchor::Free { position, rotation },
                source,
                start_tick: tick,
                stop_tick: None,
                origins: vec![Origin {
                    tick,
                    position,
                    rotation,
                }],
                capped: None,
            },
            tick,
        );
    }
}

/// One tick of play: the wheels that roll, where every run stands, and what is over.
pub(crate) fn tick(session: &mut Session, tick: u64) {
    sync_standing(session, tick);
    let Some(sim) = session.live() else {
        return;
    };
    let world = sim.world();
    let dust = Raised::of(world, world_terrain_material(world)).wheels;
    let mut rolling = Vec::new();
    for vehicle in sim.vehicles() {
        let Ok(state) = sim.vehicle(vehicle) else {
            continue;
        };
        let speed = state.speed_mps.abs();
        for (index, wheel) in state.wheels.iter().enumerate() {
            if !wheel.contact || wheel.on.is_some() || speed < WHEEL_DUST_STOP_MPS {
                continue;
            }
            rolling.push(Rolling {
                vehicle,
                wheel: index,
                point: wheel.point,
                normal: wheel.normal,
                speed,
            });
        }
    }
    // Where the runs that follow something stand now (read before the ring is changed).
    let anchors: Vec<(u64, Anchor)> = session
        .play()
        .effects
        .runs
        .iter()
        .map(|r| (r.id, r.anchor.clone()))
        .collect();
    let mut poses = Vec::new();
    for (id, anchor) in anchors {
        if let Some(found) = pose(world, Some(sim), &anchor) {
            poses.push((id, found));
        }
    }
    let falling = crate::soil_falls::falling(sim, &session.play().effects, tick);
    let ring = &mut session.play_mut().effects;
    ring.update_wheels(tick, &rolling, dust.as_ref());
    ring.update_soil(tick, falling);
    for (id, (position, rotation)) in poses {
        if let Some(run) = ring.runs.iter_mut().find(|r| r.id == id) {
            push_origin(run, tick, position, rotation);
        }
    }
    ring.prune(tick);
}

/// The hits and the bursts of the tick that just stepped, `marked` the projectiles that raise
/// something else than any round.
pub(crate) fn note(session: &mut Session, events: &[Event], marked: &Marked) {
    let Some(tick) = events.first().map(|e| e.tick) else {
        return;
    };
    impacts(session, tick, events, marked);
}

#[cfg(test)]
mod spray_tests {
    use super::spray;
    use gamecraft_math::{DVec3, Portable, deg_to_rad};

    fn way(elevation_deg: f64) -> [f64; 3] {
        // East and `elevation_deg` above a surface that faces south.
        let (sin, cos) = deg_to_rad(elevation_deg).psin_cos();
        [cos, 0.0, sin]
    }

    /// The same vector to within a rounding of the sine and the cosine.
    fn same(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
    }

    #[test]
    fn a_shallow_skip_is_turned_off_the_surface_as_far_as_its_spread() {
        let up = DVec3::from_array(spray(way(5.0), [0.0, 0.0, 1.0], 40.0));
        let n = DVec3::Z;
        assert!((up.length() - 1.0).abs() < 1e-12, "{up:?}");
        let sine = deg_to_rad(40.0).psin();
        assert!((up.dot(n) - sine).abs() < 1e-12, "{up:?}");
        // Over the same side of the surface as the round flies off to.
        let d = DVec3::from_array(way(5.0));
        let (across, across_d) = (up - n * up.dot(n), d - n * d.dot(n));
        assert!(
            across.x > 0.0 && across.z.abs() < 1e-12 && across_d.x > 0.0,
            "{up:?}"
        );
        assert!(
            (across.normalize() - across_d.normalize()).length() < 1e-12,
            "{up:?}"
        );
    }

    #[test]
    fn a_way_that_clears_the_surface_already_is_left_alone() {
        // On the line itself: a way of exactly the spread is not turned (to a rounding).
        let up = spray(way(40.0), [0.0, 0.0, 1.0], 40.0);
        assert!(same(up, way(40.0)), "{up:?}");
        let up = spray(way(70.0), [0.0, 0.0, 1.0], 40.0);
        assert!(same(up, way(70.0)), "{up:?}");
    }

    #[test]
    fn what_cannot_be_kept_off_the_surface_goes_up_and_what_is_lost_falls_back() {
        assert_eq!(spray(way(5.0), [0.0, 0.0, 1.0], 90.0), [0.0, 0.0, 1.0]);
        assert_eq!(spray(way(5.0), [0.0, 0.0, 1.0], 180.0), [0.0, 0.0, 1.0]);
        let up = spray(way(5.0), [0.0, 0.0, 1.0], f64::NAN);
        assert!(same(up, way(5.0)), "{up:?}");
        // No normal: the way it flies on; no way: up.
        let up = spray(way(5.0), [0.0; 3], 40.0);
        assert!(same(up, way(5.0)), "{up:?}");
        assert_eq!(spray([0.0; 3], [0.0, 0.0, 1.0], 40.0), [0.0, 1.0, 0.0]);
        assert_eq!(
            spray([f64::NAN, 0.0, 1.0], [0.0, 0.0, 1.0], 40.0),
            [0.0, 1.0, 0.0]
        );
    }
}
