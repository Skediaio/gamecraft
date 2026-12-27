//! Soil seen falling (`docs/design/effects.md`, *Falling soil*): what leaves a bucket, a body,
//! a wall or the ridge before a blade in a tick ([`gamecraft_sim::SoilFall`]) as two runs of
//! the ring, the clods on their way down and, once the first of them land, the dust there.
//!
//! What is counted is the simulation's, and is already where it goes: this shows it, changes
//! nothing and is in no state hash. How many clods, how big, how fast and how long they live
//! follow from the volume a second, the line it leaves over and the height it falls; their
//! colour is the ground's the soil is ([`World::soil_look`]). A soil's `falls` and `dust` say
//! otherwise ([`gamecraft_world::SoilEntry`]).

use std::collections::BTreeMap;

use gamecraft_math::glam::DMat3;
use gamecraft_math::{DQuat, DVec3, Portable};
use gamecraft_sim::{FallKind, Sim, SoilFall, TICK_HZ};
use gamecraft_world::limits::{
    EFFECT_BOX_MAX_M, EFFECT_LIFETIME_MAX_S, EFFECT_LIFETIME_MIN_S, EFFECT_RATE_MAX_PER_S,
};
use gamecraft_world::{
    EARTH_COLOR, Effect, Emission, Emitter, EmitterShape, EntityId, ParticleSprite, World,
};

use crate::effects::{Anchor, EffectRing, Origin, Run, Source, over_preset, push_origin, resolved};

/// The most clods one fall has in the air: past it a clod stands for more soil and is bigger.
pub const FALL_PARTICLES_MAX: f64 = 640.0;
/// The most puffs of dust one fall has over where it lands.
pub const FALL_DUST_MAX: f64 = 160.0;
/// The most particles all the falling soil of a world asks for: a quarter of the total.
pub const SOIL_PARTICLES_MAX: usize = crate::effects::PARTICLES_TOTAL / 4;
/// The most runs falling soil has of the ring's, a quarter: many machines at work never push
/// out a world's own fires.
pub const SOIL_RUNS_MAX: usize = crate::effects::RUNS_MAX / 4;
/// The size a clod is drawn at, metres, from the finest to the coarsest.
const CLOD_M: [f64; 2] = [0.06, 0.2];
/// The volume a clod is drawn at over the volume it stands for: most of what falls is too fine
/// to be seen as clods.
const CLOD_BULK: f64 = 0.5;
/// The fastest soil leaves a tool toward where it lands, metres per second.
const FALL_OUT_MAX_MPS: f64 = 4.0;
/// The speed it leaves with downwards, metres per second: it slides off, it is not thrown.
const FALL_DOWN_MPS: f64 = 0.4;
/// The least a fall is drawn over, metres.
const FALL_LEAST_M: f64 = 0.15;
/// How high soil turns over before a blade, metres: the crest of a ridge is hardly over the
/// ground it runs on to, and what rolls there is thrown up as it goes.
const PUSH_LEAST_M: f64 = 0.4;
/// How far over the place it lands the dust starts, metres: a puff fades where it touches the
/// ground, and one that starts on it is hardly seen.
const DUST_UP_M: f64 = 0.4;
/// How long a puff of dust lives, seconds.
const DUST_LIFE_S: [f64; 2] = [0.8, 2.0];
/// The colour of a clod over the ground's: it is lit as a ball, which takes more sun than
/// ground does, and in a stream each shades the next.
const CLOD_SHADE: f32 = 0.6;
/// Less than this a second is a trickle nobody sees, cubic metres.
const FALL_LEAST_M3S: f64 = 0.005;
/// How long after its last soil a fall goes on, in ticks: a tick now and then lets go none.
const FALL_STOP_TICKS: u64 = 4;
/// Over how many ticks a ridge before a blade lets its soil go: the ground gives it a cell at a
/// time, and it is seen to run on between two cells.
const PUSH_TICKS: u64 = 30;
/// The least ticks between two runs of one fall.
const FALL_RESTART_TICKS: u64 = 12;
/// A fall whose volume a second or whose height has changed by this factor is let out anew.
const FALL_CHANGED: f64 = 1.8;
/// Standard gravity, metres per second squared, as the particles have it.
const GRAVITY_MPS2: f64 = 9.81;

/// What one fall is doing: its runs, and what they were made for.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pour {
    clods: Option<u64>,
    dust: Option<u64>,
    made: Option<Made>,
    /// The last tick soil fell, how much fell then ([`flow`]), and from which tick a run may
    /// start again.
    fell: u64,
    m3s: f64,
    next_start: u64,
    /// The dust rises between these ticks, a fall later than the soil: its emitter while it
    /// waits for the first of it, and where it lands.
    dust_from: u64,
    dust_until: u64,
    waits: Option<Emitter>,
    lands: Option<Origin>,
}

/// What a run of clods was made for.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    m3s: f64,
    height_m: f64,
    soil: String,
}

/// The falls the ring shows, by the tool and how the soil leaves it.
pub(crate) type Pours = BTreeMap<(EntityId, FallKind), Pour>;

/// A fall of this tick, ready for the ring: where it is, and the emitters of the runs it
/// needs new.
pub(crate) struct Falling {
    key: (EntityId, FallKind),
    from: Origin,
    lands: Origin,
    made: Made,
    fall_ticks: u64,
    /// `None`: the run there is goes on.
    clods: Option<Option<Emitter>>,
    dust: Option<Option<Emitter>>,
}

/// The falls of the tick that just stepped, in the order the tools let them go.
pub(crate) fn falling(sim: &Sim, ring: &EffectRing, tick: u64) -> Vec<Falling> {
    let world = sim.world();
    sim.soil_falls()
        .iter()
        .filter_map(|fall| {
            let key = (fall.entity, fall.how);
            let pour = ring.pours.get(&key);
            let m3s = flow(fall, pour, tick);
            if !(m3s.is_finite() && m3s >= FALL_LEAST_M3S) {
                return None;
            }
            let way = Way::of(fall)?;
            let made = Made {
                m3s,
                height_m: way.height_m,
                soil: fall.soil.clone(),
            };
            let emitting = |id: Option<u64>| {
                id.and_then(|id| ring.get(id))
                    .is_some_and(|run| run.emitting_at(tick))
            };
            let goes_on = pour.is_some_and(|pour| {
                // Too soon for another run: the one there was is held to, or nothing.
                tick < pour.next_start
                    || emitting(pour.clods)
                        && pour.made.as_ref().is_some_and(|was| !changed(was, &made))
            });
            let dusty = pour.is_some_and(|pour| emitting(pour.dust));
            Some(Falling {
                key,
                from: Origin {
                    tick,
                    position: way.from.to_array(),
                    rotation: way.frame,
                },
                lands: Origin {
                    tick,
                    position: [fall.lands[0], fall.lands[1] + DUST_UP_M, fall.lands[2]],
                    rotation: DQuat::IDENTITY.to_array(),
                },
                fall_ticks: (way.seconds * f64::from(TICK_HZ)) as u64,
                clods: (!goes_on).then(|| clods(world, fall, &way, m3s)),
                dust: (!dusty).then(|| dust(world, fall, m3s)),
                made,
            })
        })
        .collect()
}

/// How much of `fall` is on its way, cubic metres a second: what left this tick, and for a
/// ridge what it let go of late too.
fn flow(fall: &SoilFall, pour: Option<&Pour>, tick: u64) -> f64 {
    let m3s = fall.volume_m3 * f64::from(TICK_HZ);
    if fall.how != FallKind::Push {
        return m3s;
    }
    let before = pour.map_or(0.0, |pour| {
        let left = PUSH_TICKS.saturating_sub(tick.saturating_sub(pour.fell));
        pour.m3s * left as f64 / PUSH_TICKS as f64
    });
    before + m3s / PUSH_TICKS as f64
}

/// How long after its last soil a fall goes on, in ticks.
fn goes_on_for(how: FallKind) -> u64 {
    match how {
        FallKind::Push => PUSH_TICKS,
        FallKind::Dump | FallKind::Beside | FallKind::Spill => FALL_STOP_TICKS,
    }
}

/// Whether a fall is another than the run was made for.
fn changed(was: &Made, now: &Made) -> bool {
    let apart = |a: f64, b: f64| a > b * FALL_CHANGED || b > a * FALL_CHANGED;
    was.soil != now.soil || apart(was.m3s, now.m3s) || apart(was.height_m, now.height_m)
}

/// The way soil falls: off the middle of a line, out toward where it lands and down.
struct Way {
    from: DVec3,
    /// How long the line is, metres.
    wide_m: f64,
    /// A frame whose +X runs along the line and whose -Z is the way out.
    frame: [f64; 4],
    height_m: f64,
    seconds: f64,
    out_mps: f64,
}

impl Way {
    /// `None` for a fall whose numbers say nothing.
    fn of(fall: &SoilFall) -> Option<Way> {
        let [a, b] = fall.line.map(DVec3::from_array);
        let lands = DVec3::from_array(fall.lands);
        if !(a.is_finite() && b.is_finite() && lands.is_finite() && fall.foot_m.is_finite()) {
            return None;
        }
        let mut from = (a + b) * 0.5;
        let least_m = match fall.how {
            FallKind::Push => PUSH_LEAST_M,
            FallKind::Dump | FallKind::Beside | FallKind::Spill => FALL_LEAST_M,
        };
        from.y = from.y.max(lands.y + least_m);
        let along = b - a;
        let wide_m = along.length();
        let x = along.try_normalize()?;
        let away = DVec3::new(lands.x - from.x, 0.0, lands.z - from.z);
        // Square to the line: a frame needs it, and soil leaves a lip that way.
        let square = away - x * away.dot(x);
        let out = square
            .try_normalize()
            .or_else(|| x.cross(DVec3::Y).try_normalize())?;
        // The line either way round: the frame's up is up.
        let x = if out.cross(DVec3::Y).dot(x) < 0.0 {
            -x
        } else {
            x
        };
        let frame = DQuat::from_mat3(&DMat3::from_cols(x, (-out).cross(x), -out)).normalize();
        let height_m = from.y - lands.y;
        let v = FALL_DOWN_MPS;
        let seconds = ((v * v + 2.0 * GRAVITY_MPS2 * height_m).sqrt() - v) / GRAVITY_MPS2;
        // Into the near half of the heap it makes.
        let gap = (square.length() - fall.foot_m * 0.5).max(0.0);
        Some(Way {
            from,
            wide_m,
            frame: frame.to_array(),
            height_m,
            seconds,
            out_mps: (gap / seconds).min(FALL_OUT_MAX_MPS),
        })
    }
}

/// The colour a soil is seen in, linear: its painted layer's, or bare earth's.
fn color_of(world: &World, soil: &str) -> [f32; 3] {
    world
        .soil_look(soil)
        .map_or(EARTH_COLOR, |layer| layer.color)
        .map(|c| c as f32)
}

/// The clods of `fall`: `None` for a soil that says it shows none.
fn clods(world: &World, fall: &SoilFall, way: &Way, m3s: f64) -> Option<Emitter> {
    // A clod is as big as the soil it stands for, until there would be too many of them or
    // they would be too fine to see.
    let most_per_s = (FALL_PARTICLES_MAX / (way.seconds * 1.1)).min(EFFECT_RATE_MAX_PER_S);
    let per_s = (m3s * CLOD_BULK / cube(CLOD_M[0])).min(most_per_s);
    let size = (m3s * CLOD_BULK / per_s)
        .pcbrt()
        .clamp(CLOD_M[0], CLOD_M[1]);
    let speed = FALL_DOWN_MPS.phypot(way.out_mps);
    let motion = Effect {
        shape: Some(EmitterShape::Box),
        box_m: Some([way.wide_m.min(EFFECT_BOX_MAX_M), size, size]),
        direction: Some([0.0, -FALL_DOWN_MPS, -way.out_mps]),
        per_s: Some(per_s),
        lifetime_s: Some(
            [way.seconds * 0.9, way.seconds * 1.1]
                .map(|s| s.clamp(EFFECT_LIFETIME_MIN_S, EFFECT_LIFETIME_MAX_S)),
        ),
        speed_mps: Some([speed * 0.7, speed * 1.3]),
        spread_deg: Some(18.0),
        gravity: Some(1.0),
        drag: Some(0.0),
        wind: Some(0.0),
        size_m: Some([size, size * 1.15]),
        ..Effect::default()
    };
    let [r, g, b] = color_of(world, &fall.soil).map(|c| c * CLOD_SHADE);
    let look = Effect {
        color: Some(vec![
            [r, g, b, 1.0],
            [r * 0.85, g * 0.85, b * 0.85, 1.0],
            [r, g, b, 0.9],
        ]),
        spin_degps: Some(180.0),
        sprite: Some(ParticleSprite::Dot),
        ..Effect::default()
    };
    let own = world.soils.get(&fall.soil).and_then(|e| e.falls.as_ref());
    emitter(world, own, &motion, &look, FALL_PARTICLES_MAX)
}

/// The dust `fall` raises where it lands: `None` for a soil that says it raises none.
fn dust(world: &World, fall: &SoilFall, m3s: f64) -> Option<Emitter> {
    let motion = Effect {
        shape: Some(EmitterShape::Cone),
        radius_m: Some((fall.foot_m * 0.6).clamp(0.1, 2.0)),
        angle_deg: Some(65.0),
        per_s: Some((m3s * 40.0).clamp(10.0, FALL_DUST_MAX / DUST_LIFE_S[1])),
        lifetime_s: Some(DUST_LIFE_S),
        speed_mps: Some([0.6, 2.2]),
        gravity: Some(-0.01),
        drag: Some(1.5),
        wind: Some(0.6),
        size_m: Some([0.3, 0.8 + 0.5 * m3s.min(2.0)]),
        ..Effect::default()
    };
    // A shade lighter than the soil: what flies is its driest, finest part.
    let [r, g, b] = color_of(world, &fall.soil).map(|c| c * 0.75 + 0.2);
    let look = Effect {
        color: Some(vec![
            [r, g, b, 0.0],
            [r, g, b, 0.36],
            [r, g, b, 0.15],
            [r, g, b, 0.0],
        ]),
        ..Effect::default()
    };
    let own = world.soils.get(&fall.soil).and_then(|e| e.dust.as_ref());
    emitter(world, own, &motion, &look, FALL_DUST_MAX)
}

/// The rate emitter a soil's `own` effect makes of the engine's: its preset gives the look
/// and its fields go over all, and what it does not say of the motion follows the fall. With
/// no effect of its own the fall raises the `dust` preset as the world has it: where that is
/// the engine's, the fall's motion and the soil's colour go over it; where a pack replaced
/// it, the pack's numbers stand and the fall's motion fills only what the pack left as the
/// engine's own preset has it (`effects::over_preset`). The soil's colour is the fall's
/// own, not the preset's, and goes over either.
fn emitter(
    world: &World,
    own: Option<&Effect>,
    motion: &Effect,
    look: &Effect,
    most: f64,
) -> Option<Emitter> {
    let mut emitter = match own {
        Some(own) if own.is_none() => return None,
        Some(own) => resolved(world, Effect::new(&own.preset).with(motion).with(own)),
        None => {
            let mut emitter = over_preset(world, "dust", motion);
            if let Some(color) = &look.color {
                emitter.color = color.clone();
            }
            emitter
        }
    };
    let per_s = match emitter.emission {
        Emission::Rate { per_s } => per_s,
        Emission::Burst { count } => f64::from(count),
    };
    emitter.emission = Emission::Rate {
        per_s: per_s.min(most / emitter.lifetime_max()),
    };
    emitter.duration_s = None;
    Some(emitter)
}

fn cube(x: f64) -> f64 {
    x * x * x
}

impl EffectRing {
    /// The soil that falls this tick: each fall keeps its runs where it is or starts them, and
    /// a fall that is over stops its own.
    pub(crate) fn update_soil(&mut self, now: u64, falling: Vec<Falling>) {
        let mut pours = std::mem::take(&mut self.pours);
        for fall in falling {
            let pour = pours.entry(fall.key).or_default();
            pour.fell = now;
            pour.m3s = fall.made.m3s;
            if let Some(new) = fall.clods {
                self.stop_soil(pour.clods.take(), now);
                pour.next_start = now.saturating_add(FALL_RESTART_TICKS);
                pour.made = Some(fall.made);
                pour.clods = new.and_then(|new| {
                    self.start_soil(new, Source::Soil(fall.key.0), &fall.from, now)
                });
            }
            if pour.dust_until < now {
                pour.dust_from = now.saturating_add(fall.fall_ticks);
            }
            pour.dust_until = now
                .saturating_add(fall.fall_ticks)
                .saturating_add(goes_on_for(fall.key.1));
            if let Some(new) = fall.dust {
                pour.waits = new;
            }
            for (id, at) in [(pour.clods, &fall.from), (pour.dust, &fall.lands)] {
                if let Some(run) = id.and_then(|id| self.get_mut(id)) {
                    push_origin(run, now, at.position, at.rotation);
                }
            }
            pour.lands = Some(fall.lands);
        }
        for ((entity, _), pour) in &mut pours {
            if now >= pour.dust_from
                && let Some(new) = pour.waits.take()
                && let Some(at) = &pour.lands
            {
                pour.dust = self.start_soil(new, Source::SoilDust(*entity), at, now);
            }
        }
        pours.retain(|(_, how), pour| {
            if pour.fell.saturating_add(goes_on_for(*how)) < now {
                self.stop_soil(pour.clods.take(), now);
                if pour.dust_until < now {
                    self.stop_soil(pour.dust.take(), now);
                }
            }
            pour.clods.is_some()
                || pour.dust.is_some()
                || pour.waits.is_some()
                || pour.next_start > now
        });
        self.pours = pours;
    }

    /// Stops the run `id`, if there is one ([`EffectRing::stop`] without an id stops them all).
    fn stop_soil(&mut self, id: Option<u64>, now: u64) {
        if id.is_some() {
            self.stop(id, now);
        }
    }

    /// Starts a run of falling soil where there is room for one within soil's own share.
    fn start_soil(
        &mut self,
        emitter: Emitter,
        source: Source,
        at: &Origin,
        now: u64,
    ) -> Option<u64> {
        let (runs, particles) = self
            .runs()
            .iter()
            .filter(|run| matches!(run.source, Source::Soil(_) | Source::SoilDust(_)))
            .filter(|run| !run.over_at(now))
            .fold((0, 0), |(n, sum), run| (n + 1, sum + run.demand()));
        let mut run = Run {
            id: 0,
            emitter,
            anchor: Anchor::Free {
                position: at.position,
                rotation: at.rotation,
            },
            source,
            start_tick: now,
            stop_tick: None,
            capped: None,
            origins: vec![at.clone()],
        };
        let room = SOIL_PARTICLES_MAX.saturating_sub(particles);
        if runs >= SOIL_RUNS_MAX || room == 0 {
            return None;
        }
        if run.demand() > room {
            run.cut_to(room);
        }
        self.push(run, now).ok()?;
        self.runs().last().map(|run| run.id)
    }
}
