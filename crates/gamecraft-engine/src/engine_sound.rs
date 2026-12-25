//! The engines and the tyres of the vehicles as a listener hears them (`docs/design/sound.md`,
//! *Engines*): the state of the session's mixer beside the music and the ambience, and the
//! arithmetic of it. A vehicle's `sound` block names engine loops recorded at engine speeds;
//! the two nearest the engine's speed sound together, crossfaded with equal power and each
//! pitched by the speed over the one it was recorded at; its load (the throttle while the
//! engine gives a torque) crossfades between the on-load and the off-load loops; its tyres
//! sound by the ground under the wheels and the speed; a starter, a shutdown and a gear
//! change are one-shots. The engine speed and the load come from the simulation
//! (`vehicle.inspect`'s `drivetrain`), the place from the entity's pose, and what reaches the
//! ear follows the rule of every sound: the level by the distance, the air and the solids in
//! the way, and the time the sound takes (343 m/s) before it is heard. From a seat inside the
//! vehicle the engine and the tyres pass through the cabin's low-pass.
//!
//! None of it is the world's: in no state hash and in no journal, like music (decision of
//! 2026-12-04). The window asks every frame (`audio.vehicle.state`) and follows the answer
//! with voices. The state is one listener's: a host with several follows one at a time.

use crate::drivetrain_params::block;
use crate::error::{CommandError, bad};
use crate::sound_ways::Ways;
use gamecraft_math::{Orientation, Portable, wrap_deg_signed, yaw_of};
use gamecraft_sim::sound::SOUND_SPEED_MPS;
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{EngineSound, EngineStart, EntityId, TyreLoop, VehicleSound, World};
use serde_json::{Value, json};
use std::collections::VecDeque;

/// The least and the largest rate a loop plays at: an engine asked beyond the speed of its
/// last loop by more than twice, or under its first by more than half, is held there.
pub(crate) const PITCH_MIN: f64 = 0.5;
pub(crate) const PITCH_MAX: f64 = 2.0;
/// How many ticks of engine speed and load are kept per vehicle for the arrival time: four
/// seconds, farther than any engine is heard to the threshold (a 110 dB engine at 1 m is 34 dB
/// at 1372 m). A listener farther than that hears the engine as it was four seconds ago.
const HISTORY_TICKS: usize = 240;
/// How long a one-shot (a starter, a shutdown, a gear change) stays listed after it sounded:
/// its own length and the farthest arrival.
const CUE_KEEP_S: f64 = 12.0;
/// The gains and pitches of the answers, to a ten-thousandth.
const SHARE_DECIMALS: f64 = 1.0e4;
/// The levels of the answers, to a hundredth.
const LEVEL_DECIMALS: f64 = 100.0;

/// The engine speed and the load of a vehicle at one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EngineTick {
    tick: u64,
    rpm: f64,
    load: f64,
}

/// One loop of an engine that sounds: which, on load or off, at what share and what rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoopVoice {
    /// The loop's place among the engine's `loops`.
    pub index: usize,
    /// Its on-load file (`true`) or its off-load one.
    pub on_load: bool,
    /// Its share, 0 to 1: the crossfade of the speed and of the load multiplied.
    pub gain: f64,
    /// The rate it plays at: the engine's speed over the one it was recorded at.
    pub pitch: f64,
}

/// A one-shot of a vehicle that sounded: a starter, a shutdown or a gear change.
#[derive(Clone, Debug, PartialEq)]
struct OneShot {
    id: String,
    kind: &'static str,
    file: String,
    level_db: f64,
    /// When it sounded, on the simulation's clock.
    at_s: f64,
    bus: String,
}

/// What a vehicle's engine keeps between asks: the ignition as it last was, the load as it
/// fades, the last ticks of its speed and its one-shots.
#[derive(Clone, Debug, PartialEq)]
struct VehicleMix {
    entity: EntityId,
    /// The ignition at the last tick: `None` until the engine was first asked of.
    running: Option<bool>,
    /// When the ignition last changed, on the mixer's clock.
    changed_s: f64,
    /// Whether a shift was under way at the last tick.
    shifting: bool,
    history: VecDeque<EngineTick>,
    cues: Vec<OneShot>,
    /// The load as it fades towards `load_target`, from `load_from` since `load_started_s`.
    load: f64,
    load_target: f64,
    load_from: f64,
    load_started: f64,
    /// When the load the engine gives last changed, on the mixer's clock: the fade of the
    /// first ask after it starts there, not at the ask.
    load_changed_s: Option<f64>,
}

impl VehicleMix {
    fn new(entity: EntityId) -> VehicleMix {
        VehicleMix {
            entity,
            running: None,
            changed_s: 0.0,
            shifting: false,
            history: VecDeque::new(),
            cues: Vec::new(),
            load: 0.0,
            load_target: 0.0,
            load_from: 0.0,
            load_started: f64::NAN,
            load_changed_s: None,
        }
    }
}

/// The engines of the running world as the session keeps them: one per vehicle whose `sound`
/// block has an engine.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Engines {
    vehicles: Vec<VehicleMix>,
}

/// Where the listener is, where it looks and what it sits in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleListener {
    /// The ear; `None` when no point is known.
    pub at: Option<[f64; 3]>,
    /// Where it looks, degrees counter-clockwise from north.
    pub facing_deg: f64,
    /// The vehicle the listener sits in.
    pub seated_in: Option<EntityId>,
}

/// The load of an engine from what the driver asks and what the engine gives: the throttle
/// (0 to 1) while the engine's torque is positive or nothing (a clutch held open: the
/// throttle's), and nothing while the engine brakes (a closed throttle, the limiter's cut,
/// the cut of a shift).
pub(crate) fn load_of(throttle: f64, torque_nm: f64) -> f64 {
    if torque_nm.is_finite() && torque_nm < 0.0 {
        return 0.0;
    }
    if throttle.is_finite() {
        throttle.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The loops of an engine recorded at `rpms` (rising) that sound at `rpm` under `load` (0 to
/// 1): the two nearest the speed, crossfaded with equal power (their shares' squares sum to
/// 1), each pitched by the speed over its own and held within [`PITCH_MIN`] and
/// [`PITCH_MAX`]; each of them on load and off load, crossfaded the same way by the load, a
/// loop recorded for one only carrying the whole share. Nothing for an engine without loops
/// or a speed that is not a number. The gain of a voice is the two shares multiplied.
pub(crate) fn engine_loops(rpms: &[f64], rpm: f64, load: f64) -> Vec<LoopVoice> {
    let Some(&first) = rpms.first() else {
        return Vec::new();
    };
    let Some(&last) = rpms.last() else {
        return Vec::new();
    };
    let rpm = if rpm.is_finite() { rpm } else { first };
    let load = if load.is_finite() {
        load.clamp(0.0, 1.0)
    } else {
        0.0
    };
    // The pair the speed lies between, and how far towards the upper one.
    let (lower, upper, towards) = if rpm <= first {
        (0usize, None, 0.0)
    } else if rpm >= last {
        let top = rpms.len() - 1;
        (top.saturating_sub(1), (rpms.len() > 1).then_some(top), 1.0)
    } else {
        let mut lower = 0;
        for (index, pair) in rpms.windows(2).enumerate() {
            let [a, b] = *pair else {
                continue;
            };
            if rpm >= a && rpm <= b {
                lower = index;
                break;
            }
        }
        let a = rpms.get(lower).copied().unwrap_or(first);
        let b = rpms.get(lower + 1).copied().unwrap_or(a);
        let towards = if b > a {
            ((rpm - a) / (b - a)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (lower, Some(lower + 1), towards)
    };
    let (on, off) = if load <= 0.0 {
        (0.0, 1.0)
    } else if load >= 1.0 {
        (1.0, 0.0)
    } else {
        let angle = load * std::f64::consts::FRAC_PI_2;
        (angle.psin(), angle.pcos())
    };
    let mut voices = Vec::with_capacity(4);
    let mut push = |index: usize, share: f64| {
        let Some(recorded) = rpms.get(index).copied() else {
            return;
        };
        let pitch = if recorded > 0.0 {
            (rpm / recorded).clamp(PITCH_MIN, PITCH_MAX)
        } else {
            1.0
        };
        for on_load in [true, false] {
            let gain = share * if on_load { on } else { off };
            if gain > 0.0 {
                voices.push(LoopVoice {
                    index,
                    on_load,
                    gain,
                    pitch,
                });
            }
        }
    };
    match upper {
        Some(upper) => {
            let (low, high) = if towards <= 0.0 {
                (1.0, 0.0)
            } else if towards >= 1.0 {
                (0.0, 1.0)
            } else {
                let angle = towards * std::f64::consts::FRAC_PI_2;
                (angle.pcos(), angle.psin())
            };
            push(lower, low);
            push(upper, high);
        }
        None => push(lower, 1.0),
    }
    voices
}

/// The share of the tyre loop `loop_` (one of `all`, the vehicle's): the wheels on the ground
/// on the surface it names over all the wheels on the ground, times the speed's share of the
/// speed it is whole at. A loop without a surface is heard on every surface no other loop
/// names. `wheels` gives each wheel's surface and whether it is on the ground.
pub(crate) fn tyre_share(
    wheels: &[(Option<&str>, bool)],
    speed_mps: f64,
    loop_: &TyreLoop,
    all: &[TyreLoop],
) -> f64 {
    let on_ground = wheels.iter().filter(|(_, contact)| *contact).count();
    if on_ground == 0 {
        return 0.0;
    }
    let matches = |surface: Option<&str>| match (&loop_.surface, surface) {
        (Some(wanted), Some(surface)) => wanted == surface,
        (None, surface) => surface.is_none_or(|surface| {
            !all.iter()
                .any(|other| other.surface.as_deref() == Some(surface))
        }),
        (Some(_), None) => false,
    };
    let standing = wheels
        .iter()
        .filter(|(surface, contact)| *contact && matches(*surface))
        .count();
    if standing == 0 {
        return 0.0;
    }
    let full = loop_.full_mps_or_default();
    let speed = if speed_mps.is_finite() && full > 0.0 {
        (speed_mps.abs() / full).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (standing as f64 / on_ground as f64) * speed
}

/// Where a listener at `ear` looking `facing_deg` hears a sound from `point`: its pan, -1 at
/// the left ear and 1 at the right (equal power is the window's), as the window pans a cue.
pub(crate) fn pan_to(point: [f64; 3], ear: [f64; 3], facing_deg: f64) -> f64 {
    let Some(direction) = yaw_of(point[0] - ear[0], point[2] - ear[2]) else {
        return 0.0;
    };
    let relative = wrap_deg_signed(direction - facing_deg);
    -relative.to_radians().psin()
}

/// The `sound` parameter of the vehicle commands.
pub(crate) const SOUND_PARAM_DOC: &str = "How the vehicle sounds (design/sound.md, Engines): \
    {engine?, cabin?, tyres?}. `engine`: {loops: [{rpm, on_load?, off_load?, level_db?, \
    off_load_level_db?}], level_db?, off_load_level_db?, fade_s?, starter?, \
    starter_level_db?, start_s?, shutdown?, shift?, shift_level_db?, position?, start?, \
    bus?}: 1 to 16 loops the engine was recorded at, by rising `rpm` (100 to 20000), each \
    with its on-load file (`on_load`) and its off-load one (`off_load`), at least one, a \
    path under assets/ to a .wav or an .ogg; the two nearest the engine's speed sound, \
    crossfaded with equal power and each pitched by the speed over its own, the on-load and \
    the off-load ones by the load (the throttle while the engine gives a torque) over \
    `fade_s` (0.2; 0 to 60); `level_db` at 1 m on load (100; 0 to 12) and \
    `off_load_level_db` (85), a loop's own standing in for it; `starter` and `shutdown` \
    sound once as the engine starts and stops, the loops rising under the starter over \
    `start_s` (1; 0 to 10), `starter_level_db` 95; `shift` sounds as a gear change begins \
    (`shift_level_db` 88); `position` is where the engine sounds from, metres in the vehicle \
    ([0, 1, 0]); `start` is `driver` (the engine runs while a driver sits in it) or `run` \
    (from the first tick of a run); `bus` is effects. `cabin`: {lowpass_hz?, volume_db?}: \
    what a listener in a seat of the vehicle hears its engine and tyres through, a low-pass \
    of 1500 hertz (20 to 20000) and a volume in decibels (-80 to 12; 0). `tyres`: up to 16 \
    of {file, surface?, full_mps?, level_db?, bus?}, looped by the speed and whole at \
    `full_mps` (15; to 100), heard on the ground the wheels stand on when `surface` names \
    it, else on every surface no other loop names. null takes the block away. A field that \
    is not the block's is refused with the nearest; a number out of its range by the \
    document's check, by name.";

/// The `sound` block the parameter's value gives, checked as a document checks it.
pub(crate) fn sound_of(value: &Value) -> Result<VehicleSound, CommandError> {
    let sound: VehicleSound = block(
        value,
        "sound",
        "{engine?: {loops: [{rpm, on_load?, off_load?}]}, cabin?: {lowpass_hz?}, tyres?:          [{file, surface?}]}",
    )?;
    sound.check().map_err(|e| bad(format!("`sound`: {e}")))?;
    Ok(sound)
}

/// A number to a ten-thousandth; one that is not a number is 0.
pub(crate) fn share(v: f64) -> f64 {
    if v.is_finite() {
        (v * SHARE_DECIMALS).round() / SHARE_DECIMALS
    } else {
        0.0
    }
}

/// A level to a hundredth, or null for silence (minus infinity).
pub(crate) fn level(v: f64) -> Value {
    if v.is_finite() {
        json!((v * LEVEL_DECIMALS).round() / LEVEL_DECIMALS)
    } else {
        Value::Null
    }
}

/// How far a fade is, 0 to 1.
fn progress(started_s: f64, duration_s: f64, now: f64) -> f64 {
    if !(duration_s > 0.0 && duration_s.is_finite()) {
        return 1.0;
    }
    ((now - started_s) / duration_s).clamp(0.0, 1.0)
}

/// What the simulation says of a vehicle's drivetrain: its speed, its torque and whether a
/// shift is under way; zeros without one.
fn drivetrain_of(sim: &Sim, id: EntityId) -> (f64, f64, bool) {
    sim.vehicle(id)
        .ok()
        .and_then(|s| {
            s.drivetrain
                .map(|d| (d.engine_rpm, d.engine_torque_nm, d.shifting.is_some()))
        })
        .unwrap_or((0.0, 0.0, false))
}

fn engine_of(world: &World, id: EntityId) -> Option<&EngineSound> {
    world
        .entity(id)
        .and_then(|e| e.vehicle())
        .and_then(|v| v.sound.as_ref())
        .and_then(|s| s.engine.as_ref())
}

/// Whether a driver sits in the vehicle: a seat whose role is `driver` has an occupant.
fn driver_seated(world: &World, vehicle: EntityId, sim: &Sim) -> bool {
    let Some(component) = world.entity(vehicle).and_then(|e| e.vehicle()) else {
        return false;
    };
    sim.seat_occupants(vehicle)
        .into_iter()
        .zip(component.seats.iter())
        .any(|(occupant, seat)| occupant.is_some() && seat.is_driver())
}

pub(crate) fn listener_json(listener: VehicleListener) -> Value {
    json!({
        "at": listener.at.map_or(Value::Null, |p| json!(p)),
        "facing_deg": listener.facing_deg,
        "seated_in": listener.seated_in.map_or(Value::Null, |id| json!(id.0)),
    })
}

/// How the listener stands to one vehicle: where the vehicle sounds from, how far the ear is,
/// how long the sound takes to reach it, from which side it comes, and the cabin's filter
/// from a seat inside it (`None` outside).
struct Place {
    point: [f64; 3],
    distance_m: f64,
    delay_s: f64,
    pan: f64,
    /// The cabin as it is applied: its low-pass and its volume.
    cabin: Option<(f64, f64)>,
}

impl Place {
    /// For the vehicle at `pose` (its base and its orientation) sounding from `local`, as
    /// `listener` hears it; `None` when no point of the listener is known.
    fn of(
        pose: ([f64; 3], Orientation),
        local: [f64; 3],
        listener: VehicleListener,
        vehicle: EntityId,
        sound: &VehicleSound,
    ) -> Option<Place> {
        let ear = listener.at?;
        let turned = pose.1.turn(local);
        let point = [
            pose.0[0] + turned[0],
            pose.0[1] + turned[1],
            pose.0[2] + turned[2],
        ];
        let [ex, ey, ez] = ear;
        let [px, py, pz] = point;
        let d = [ex - px, ey - py, ez - pz];
        let distance_m = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let inside = listener.seated_in == Some(vehicle);
        Some(Place {
            point,
            distance_m,
            delay_s: if distance_m.is_finite() {
                distance_m / SOUND_SPEED_MPS
            } else {
                0.0
            },
            pan: if inside {
                0.0
            } else {
                pan_to(point, ear, listener.facing_deg)
            },
            cabin: sound
                .cabin
                .as_ref()
                .filter(|_| inside)
                .map(|c| (c.lowpass_hz_or_default(), c.volume_db_or_default())),
        })
    }

    /// How many solids the way from this place's point to the ear crosses (0 from a seat
    /// inside, where there is no way at all).
    fn solids(
        &self,
        sim: &Sim,
        ways: &mut Ways,
        listener: VehicleListener,
        vehicle: EntityId,
    ) -> Option<usize> {
        if self.cabin.is_some() {
            return Some(0);
        }
        let ear = listener.at?;
        let (_, solids) = ways.level_at(sim, self.point, ear, 0.0, &aside(listener, vehicle));
        Some(solids)
    }

    /// The level at the ear of a sound of `level_db` at 1 m from this place, and the solids
    /// in the way: the cabin's volume from inside, the rule of every sound outside.
    fn level_at(
        &self,
        sim: &Sim,
        ways: &mut Ways,
        listener: VehicleListener,
        vehicle: EntityId,
        level_db: f64,
    ) -> (f64, usize) {
        let Some(ear) = listener.at else {
            return (f64::NEG_INFINITY, 0);
        };
        if let Some((_, volume_db)) = self.cabin {
            return (level_db + volume_db, 0);
        }
        ways.level_at(sim, self.point, ear, level_db, &aside(listener, vehicle))
    }
}

/// The level a sound is heard above in `world`: its settings', or their default.
fn threshold_of(world: &World) -> f64 {
    world
        .sound
        .as_ref()
        .map_or(gamecraft_world::sound::THRESHOLD_DEFAULT_DB, |s| {
            s.threshold_db
        })
}

/// The bodies that are not in the way of a vehicle's sound: its own and the one the listener
/// sits in.
fn aside(listener: VehicleListener, vehicle: EntityId) -> Vec<EntityId> {
    std::iter::once(vehicle).chain(listener.seated_in).collect()
}

impl Engines {
    /// Nothing kept: a run ended or the document was replaced.
    pub(crate) fn clear(&mut self) {
        self.vehicles.clear();
    }

    fn slot(&mut self, entity: EntityId) -> usize {
        if let Some(found) = self.vehicles.iter().position(|v| v.entity == entity) {
            return found;
        }
        self.vehicles.push(VehicleMix::new(entity));
        self.vehicles.len() - 1
    }

    /// A tick ran (or the run began at tick 0): every vehicle whose `sound` block has an
    /// engine keeps its speed and load for the arrival time, and what began or ended is a
    /// one-shot: the starter as the engine starts (a driver takes its seat, or the run
    /// begins, by its `start`), the shutdown as it stops, the gear change as a shift begins.
    /// `now` is the mixer's clock, for the fades. A vehicle gone from the world is forgotten.
    pub(crate) fn tick(&mut self, sim: &Sim, now: f64) {
        let world = sim.world();
        let tick = sim.tick();
        let at_s = tick as f64 * DT;
        let mut kept: Vec<EntityId> = Vec::with_capacity(self.vehicles.len());
        for id in sim.vehicles() {
            let Some(engine) = engine_of(world, id) else {
                continue;
            };
            kept.push(id);
            let (rpm, torque, shifting) = drivetrain_of(sim, id);
            let throttle = sim.vehicle_input(id).map_or(0.0, |i| i.throttle);
            let load = load_of(throttle, torque);
            let running = match engine.start {
                EngineStart::Driver => driver_seated(world, id, sim),
                EngineStart::Run => true,
            };
            let slot = self.slot(id);
            let Some(mix) = self.vehicles.get_mut(slot) else {
                continue;
            };
            if mix.running != Some(running) {
                let was = mix.running;
                mix.running = Some(running);
                mix.changed_s = now;
                // The starter sounds as an engine starts: at the first tick of a run, or
                // after it stopped (a driver leaves the seat and comes back); never for a
                // vehicle the run meets already running (added while playing, a run
                // resumed). The shutdown as one that ran stops: not for an engine that never
                // did (a car nobody got into).
                let starts = was == Some(false) || (was.is_none() && tick == 0);
                let cue = match (running, was) {
                    (true, _) if starts => engine
                        .starter
                        .as_deref()
                        .map(|file| ("starter", file, engine.starter_level_or_default())),
                    (false, Some(true)) => engine
                        .shutdown
                        .as_deref()
                        .map(|file| ("shutdown", file, engine.starter_level_or_default())),
                    _ => None,
                };
                if let Some((kind, file, level_db)) = cue {
                    mix.cues.push(OneShot {
                        id: format!("{}:{kind}:{tick}", id.0),
                        kind,
                        file: file.to_owned(),
                        level_db,
                        at_s,
                        bus: engine.bus_or_default().to_owned(),
                    });
                }
            }
            if shifting
                && !mix.shifting
                && let Some(file) = engine.shift.as_deref()
            {
                mix.cues.push(OneShot {
                    id: format!("{}:shift:{tick}", id.0),
                    kind: "shift",
                    file: file.to_owned(),
                    level_db: engine.shift_level_or_default(),
                    at_s,
                    bus: engine.bus_or_default().to_owned(),
                });
            }
            mix.shifting = shifting;
            if mix.history.back().is_some_and(|last| last.load != load) {
                mix.load_changed_s = Some(now);
            }
            mix.history.push_back(EngineTick { tick, rpm, load });
            while mix.history.len() > HISTORY_TICKS {
                mix.history.pop_front();
            }
            mix.cues
                .retain(|cue| at_s - cue.at_s <= CUE_KEEP_S && cue.at_s <= at_s + DT);
        }
        self.vehicles.retain(|v| kept.contains(&v.entity));
    }

    /// `audio.vehicle.state` for `listener`: every vehicle of the running world whose
    /// component has a `sound` block (`only`: that one alone), each with the loops that sound
    /// for the listener and the one-shots on their way. Without a simulation nothing sounds
    /// and `why` says so. The load fades from where it was over the engine's `fade_s`; a new
    /// target starts the fade here. `now` is the mixer's clock.
    pub(crate) fn state(
        &mut self,
        sim: Option<&Sim>,
        ways: &mut Ways,
        listener: VehicleListener,
        only: Option<EntityId>,
        now: f64,
    ) -> Value {
        let Some(sim) = sim else {
            return json!({
                "time_s": share(now),
                "listener": listener_json(listener),
                "vehicles": [],
                "why": "no simulation is running; start one with sim.start",
            });
        };
        ways.follow(sim);
        let mut vehicles = Vec::new();
        for id in sim.vehicles() {
            if only.is_some_and(|only| only != id) {
                continue;
            }
            let Some(sound) = sim
                .world()
                .entity(id)
                .and_then(|e| e.vehicle())
                .and_then(|v| v.sound.clone())
            else {
                continue;
            };
            vehicles.push(self.vehicle_json(sim, ways, id, &sound, listener, now));
        }
        let mut out = json!({
            "time_s": share(now),
            "listener": listener_json(listener),
            "vehicles": vehicles,
        });
        let found = out
            .get("vehicles")
            .and_then(|v| v.as_array())
            .is_none_or(|vehicles| !vehicles.is_empty());
        if let Some(only) = only.filter(|_| !found)
            && let Value::Object(map) = &mut out
        {
            map.insert(
                "why".into(),
                json!(format!(
                    "the entity {} has no `sound` block on its `vehicle` component, or is no \
                     vehicle of the running world; give one with vehicle.set (design/sound.md, \
                     Engines)",
                    only.0
                )),
            );
        }
        out
    }

    /// One vehicle as the listener hears it.
    fn vehicle_json(
        &mut self,
        sim: &Sim,
        ways: &mut Ways,
        id: EntityId,
        sound: &VehicleSound,
        listener: VehicleListener,
        now: f64,
    ) -> Value {
        let threshold_db = threshold_of(sim.world());
        let entity = sim.world().entity(id);
        let pose = entity.map_or(([0.0; 3], Orientation::default()), |e| {
            (e.position, e.orientation())
        });
        let engine = sound.engine.as_ref();
        let engine_place = engine
            .and_then(|engine| Place::of(pose, engine.position_or_default(), listener, id, sound));
        let wheels_place = Place::of(pose, [0.0; 3], listener, id, sound);
        let state = sim.vehicle(id).ok();
        let speed_mps = state.as_ref().map_or(0.0, |s| s.speed_mps);
        let has_drivetrain = state.as_ref().is_some_and(|s| s.drivetrain.is_some());
        let has_driver_seat = entity
            .and_then(|e| e.vehicle())
            .is_some_and(|v| v.seats.iter().any(|seat| seat.is_driver()));
        let slot = self.slot(id);
        let mut mix = self
            .vehicles
            .get(slot)
            .cloned()
            .unwrap_or(VehicleMix::new(id));
        let mut why = None;
        let mut loops: Vec<Value> = Vec::new();
        let mut rpm = Value::Null;
        let mut load = Value::Null;
        let mut gear = Value::Null;
        let mut shifting = Value::Null;

        // The engine: its speed and load as they reach the ear, its loops by them.
        if let Some(engine) = engine {
            if !has_drivetrain {
                why = Some(
                    "the vehicle has no `drivetrain` block, so its engine has no speed to sound \
                     by; give one (design/vehicle-dynamics.md, Step 3)"
                        .to_owned(),
                );
            } else if engine.start == EngineStart::Driver && !has_driver_seat {
                why = Some(
                    "no seat of the vehicle has the role `driver`, so its engine never starts; \
                     give the engine `start: \"run\"` to sound it from the first tick of a run"
                        .to_owned(),
                );
            } else {
                let (heard_rpm, target_load, heard_gear, heard_shifting) =
                    mix.heard_drivetrain(sim, id, engine_place.as_ref());
                mix.fade_load(
                    target_load,
                    engine.fade_or_default(),
                    now,
                    mix.load_changed_s,
                );
                let run = mix.run_share(engine, now);
                rpm = json!(share(heard_rpm));
                load = json!(share(mix.load));
                gear = heard_gear.map_or(Value::Null, |g| json!(g));
                shifting = heard_shifting.map_or(
                    Value::Null,
                    |(to, left)| json!({"to": to, "ticks_left": left}),
                );
                let place = engine_place.as_ref();
                for voice in engine_loops(&engine.rpms(), heard_rpm, mix.load) {
                    let Some(file) = engine
                        .loops
                        .get(voice.index)
                        .and_then(|l| l.file(voice.on_load))
                    else {
                        continue;
                    };
                    let level_db = engine
                        .loops
                        .get(voice.index)
                        .map_or(0.0, |l| engine.level_db(l, voice.on_load));
                    let heard = place.map(|p| p.level_at(sim, ways, listener, id, level_db));
                    let audible = heard.is_none_or(|(at_ear, _)| at_ear > threshold_db);
                    loops.push(json!({
                        "kind": "engine",
                        "file": file,
                        "gain": share(if audible { voice.gain * run } else { 0.0 }),
                        "pitch": share(voice.pitch),
                        "level_db": heard.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
                        "lowpass_hz": place.and_then(|p| p.cabin).map_or(Value::Null, |(hz, _)| json!(share(hz))),
                        "pan": place.map_or(Value::Null, |p| json!(share(p.pan))),
                        "bus": engine.bus_or_default(),
                    }));
                }
            }
        }
        // The tyres: by the ground under the wheels and the speed.
        if !sound.tyres.is_empty() {
            let wheels: Vec<(Option<&str>, bool)> = state
                .iter()
                .flat_map(|s| s.wheels.iter())
                .map(|w| (w.surface.as_deref(), w.contact))
                .collect();
            for tyre in &sound.tyres {
                let gain = tyre_share(&wheels, speed_mps, tyre, &sound.tyres);
                let heard = wheels_place
                    .as_ref()
                    .map(|p| p.level_at(sim, ways, listener, id, tyre.level_db_or_default()));
                let audible = heard.is_none_or(|(at_ear, _)| at_ear > threshold_db);
                if gain <= 0.0 {
                    continue;
                }
                loops.push(json!({
                    "kind": "tyres",
                    "file": tyre.file,
                    "gain": share(if audible { gain } else { 0.0 }),
                    "pitch": 1.0,
                    "level_db": heard.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
                    "lowpass_hz": wheels_place.as_ref().and_then(|p| p.cabin).map_or(Value::Null, |(hz, _)| json!(share(hz))),
                    "pan": wheels_place.as_ref().map_or(Value::Null, |p| json!(share(p.pan))),
                    "bus": tyre.bus_or_default(),
                }));
            }
        }
        // The one-shots on their way: when each reaches the ear, and how loud it is there.
        let mut cues: Vec<Value> = Vec::new();
        for cue in &mix.cues {
            let heard = engine_place
                .as_ref()
                .map(|p| p.level_at(sim, ways, listener, id, cue.level_db));
            if heard.is_some_and(|(at_ear, _)| at_ear <= threshold_db) {
                continue;
            }
            cues.push(json!({
                "id": cue.id,
                "kind": cue.kind,
                "file": cue.file,
                "at_s": engine_place.as_ref().map_or(Value::Null, |p| json!(share(cue.at_s + p.delay_s))),
                "level_db": heard.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
                "lowpass_hz": engine_place.as_ref().and_then(|p| p.cabin).map_or(Value::Null, |(hz, _)| json!(share(hz))),
                "pan": engine_place.as_ref().map_or(Value::Null, |p| json!(share(p.pan))),
                "bus": cue.bus,
            }));
        }
        let running = mix.running.unwrap_or(false);
        if let Some(kept) = self.vehicles.get_mut(slot) {
            *kept = mix;
        }
        let place = engine_place.as_ref().or(wheels_place.as_ref());
        json!({
            "entity": id.0,
            "name": entity.map_or(Value::Null, |e| json!(e.name)),
            "point": place.map_or(Value::Null, |p| json!(p.point)),
            "distance_m": place.map_or(Value::Null, |p| json!(share(p.distance_m))),
            "delay_s": place.map_or(Value::Null, |p| json!(share(p.delay_s))),
            "inside": listener.seated_in == Some(id),
            "solids": place
                .and_then(|p| p.solids(sim, ways, listener, id))
                .map_or(Value::Null, |n| json!(n)),
            "cabin": place.and_then(|p| p.cabin).map_or(Value::Null, |(hz, db)| json!({"lowpass_hz": share(hz), "volume_db": db})),
            "running": running,
            "rpm": rpm,
            "load": load,
            "gear": gear,
            "shifting": shifting,
            "speed_mps": share(speed_mps),
            "loops": loops,
            "cues": cues,
            "why": why,
        })
    }
}

impl VehicleMix {
    /// The engine's speed and load as they were when what the listener hears now left the
    /// engine: from the kept ticks, the one `delay_s` ago (the oldest kept beyond four
    /// seconds); without a place, as they are now. With them the gear and the shift under way
    /// now.
    fn heard_drivetrain(
        &self,
        sim: &Sim,
        id: EntityId,
        place: Option<&Place>,
    ) -> (f64, f64, Option<i8>, Option<(i8, u32)>) {
        let (rpm, torque, _) = drivetrain_of(sim, id);
        let throttle = sim.vehicle_input(id).map_or(0.0, |i| i.throttle);
        let current = EngineTick {
            tick: sim.tick(),
            rpm,
            load: load_of(throttle, torque),
        };
        let heard = place.and_then(|place| {
            let delay_ticks = (place.delay_s / DT).round().max(0.0) as u64;
            let wanted = current
                .tick
                .saturating_sub(delay_ticks.min(HISTORY_TICKS as u64));
            self.history
                .iter()
                .rev()
                .find(|t| t.tick <= wanted)
                .or_else(|| self.history.front())
                .copied()
        });
        let heard = heard.unwrap_or(current);
        let now = sim.vehicle(id).ok().and_then(|s| s.drivetrain);
        (
            heard.rpm,
            heard.load,
            now.as_ref().map(|d| d.gear),
            now.and_then(|d| d.shifting),
        )
    }

    /// The load moves to `target` over `fade_s` from where it was: a new target starts the
    /// fade when the engine's load changed (`changed_s`: the tick it did, on the mixer's
    /// clock), so an ask that comes late finds the fade under way or over; without one (the
    /// first ask) the load is the target at once. The first fade of all starts from where
    /// the load was at that moment.
    fn fade_load(&mut self, target: f64, fade_s: f64, now: f64, changed_s: Option<f64>) {
        if target != self.load_target || !self.load_started.is_finite() {
            let at = changed_s.unwrap_or(now);
            // Where the load was when the engine's moved, by the fade it was in.
            let u = progress(self.load_started, fade_s, at);
            let before = self.load_from + (self.load_target - self.load_from) * u;
            self.load_from = if self.load_started.is_finite() {
                before
            } else {
                target
            };
            self.load_started = at;
            self.load_target = target;
        }
        let u = progress(self.load_started, fade_s, now);
        self.load = self.load_from + (self.load_target - self.load_from) * u;
    }

    /// The share the ignition gives the engine's loops: whole while the engine runs, once
    /// the starter has turned it (`start_s`); rising from nothing as it starts; falling to
    /// nothing over `fade_s` as it stops; nothing before it ever started.
    fn run_share(&self, engine: &EngineSound, now: f64) -> f64 {
        match self.running {
            Some(true) => progress(self.changed_s, engine.start_or_default(), now),
            Some(false) => 1.0 - progress(self.changed_s, engine.fade_or_default(), now),
            None => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::limits::{ENGINE_LEVEL_DEFAULT_DB, ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB};

    fn rpms() -> Vec<f64> {
        vec![700.0, 1500.0, 2500.0, 3500.0]
    }

    /// The voice of the loop recorded at `rpm`, `on_load` or not.
    fn voice<'a>(voices: &'a [LoopVoice], rpms: &[f64], rpm: f64, on_load: bool) -> &'a LoopVoice {
        let index = rpms.iter().position(|r| *r == rpm).unwrap();
        voices
            .iter()
            .find(|v| v.index == index && v.on_load == on_load)
            .unwrap_or_else(|| panic!("no voice for {rpm} rpm on_load {on_load}: {voices:?}"))
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn between_two_loops_the_two_nearest_sound_with_shares_whose_squares_sum_to_one() {
        let rpms = rpms();
        // The oracle: at 2000 rpm the 1500 and 2500 loops, pitched 1.33 and 0.8.
        let voices = engine_loops(&rpms, 2000.0, 0.0);
        assert_eq!(voices.len(), 2, "{voices:?}");
        let low = voice(&voices, &rpms, 1500.0, false);
        let high = voice(&voices, &rpms, 2500.0, false);
        assert!(
            (low.gain - std::f64::consts::FRAC_1_SQRT_2).abs() < 1.0e-12,
            "{low:?}"
        );
        // As the window reads it, to a ten-thousandth.
        assert_eq!(share(low.gain), 0.7071);
        assert!((low.gain - high.gain).abs() < 1.0e-12);
        assert!((low.pitch - 4.0 / 3.0).abs() < 1.0e-12, "{low:?}");
        assert!((high.pitch - 0.8).abs() < 1.0e-12, "{high:?}");
        let squares: f64 = voices.iter().map(|v| v.gain * v.gain).sum();
        assert!((squares - 1.0).abs() < 1.0e-12, "{squares}");
        // A third of the way from 1500 to 2500: 1833 rpm, the lower loop louder.
        let voices = engine_loops(&rpms, 1500.0 + 1000.0 / 3.0, 0.0);
        let low = voice(&voices, &rpms, 1500.0, false);
        let high = voice(&voices, &rpms, 2500.0, false);
        let (wanted_low, wanted_high) = (
            (1.0 / 3.0) * std::f64::consts::FRAC_PI_2,
            (1.0 / 3.0) * std::f64::consts::FRAC_PI_2,
        );
        assert!((low.gain - wanted_low.pcos()).abs() < 1.0e-12);
        assert!((high.gain - wanted_high.psin()).abs() < 1.0e-12);
        assert!((high.pitch - (1833.3333333333333 / 2500.0)).abs() < 1.0e-9);
        assert!((low.pitch - (1833.3333333333333 / 1500.0)).abs() < 1.0e-9);
    }

    #[test]
    fn under_the_first_loop_and_over_the_last_one_loop_carries_the_whole_share_at_its_pitch() {
        let rpms = rpms();
        let voices = engine_loops(&rpms, 700.0, 0.0);
        assert_eq!(voices.len(), 1);
        assert_eq!(voice(&voices, &rpms, 700.0, false).pitch, 1.0);
        let voices = engine_loops(&rpms, 500.0, 0.0);
        assert_eq!(voices.len(), 1);
        assert!((voice(&voices, &rpms, 700.0, false).pitch - 0.7143).abs() < 1.0e-4);
        // Below half the recorded speed the pitch is held.
        let voices = engine_loops(&rpms, 200.0, 0.0);
        assert_eq!(voice(&voices, &rpms, 700.0, false).pitch, PITCH_MIN);
        let voices = engine_loops(&rpms, 3500.0, 0.0);
        assert_eq!(voices.len(), 1);
        assert_eq!(voice(&voices, &rpms, 3500.0, false).pitch, 1.0);
        let voices = engine_loops(&rpms, 4200.0, 0.0);
        assert_eq!(voices.len(), 1);
        assert!((voice(&voices, &rpms, 3500.0, false).pitch - 1.2).abs() < 1.0e-12);
        let voices = engine_loops(&rpms, 9000.0, 0.0);
        assert_eq!(voice(&voices, &rpms, 3500.0, false).pitch, PITCH_MAX);
        // One loop only sounds whatever the speed: off load its off-load one alone, on load
        // its on-load one; none gives nothing.
        let voices = engine_loops(&[800.0], 1200.0, 0.0);
        assert_eq!(voices.len(), 1);
        assert!((voices[0].pitch - 1200.0 / 800.0).abs() < 1.0e-12);
        assert!(!voices[0].on_load);
        let voices = engine_loops(&[800.0], 1200.0, 1.0);
        assert_eq!(voices.len(), 1);
        assert!(voices[0].on_load);
        assert!(engine_loops(&[], 3000.0, 1.0).is_empty());
        assert!(
            engine_loops(&rpms, f64::NAN, 1.0)
                .iter()
                .all(|v| v.index == 0)
        );
    }

    #[test]
    fn the_load_crossfades_on_load_and_off_load_with_shares_whose_squares_sum_to_one() {
        let rpms = rpms();
        // Off load: the off-load loops only.
        let voices = engine_loops(&rpms, 2000.0, 0.0);
        assert!(voices.iter().all(|v| !v.on_load));
        // On load: the on-load loops only.
        let voices = engine_loops(&rpms, 2000.0, 1.0);
        assert!(voices.iter().all(|v| v.on_load));
        assert_eq!(voices.len(), 2);
        // Half: all four at half the share each way, the squares summing to one over them all.
        let voices = engine_loops(&rpms, 2000.0, 0.5);
        assert_eq!(voices.len(), 4);
        for v in &voices {
            assert!((v.gain - 0.5).abs() < 1.0e-12, "{v:?}");
        }
        let squares: f64 = voices.iter().map(|v| v.gain * v.gain).sum();
        assert!((squares - 1.0).abs() < 1.0e-12);
        // The pitch does not follow the load.
        assert!(
            voices
                .iter()
                .filter(|v| v.index == 1)
                .all(|v| (v.pitch - 4.0 / 3.0).abs() < 1.0e-12)
        );
        // The load is held within 0 to 1.
        assert!(engine_loops(&rpms, 2000.0, 7.0).iter().all(|v| v.on_load));
        assert!(engine_loops(&rpms, 2000.0, -1.0).iter().all(|v| !v.on_load));
    }

    #[test]
    fn the_load_is_the_throttle_while_the_engine_gives_and_nothing_while_it_brakes() {
        assert_eq!(load_of(1.0, 130.0), 1.0);
        assert_eq!(load_of(0.4, 12.0), 0.4);
        assert_eq!(load_of(1.0, -20.0), 0.0, "a closed throttle brakes");
        assert_eq!(load_of(1.0, 0.0), 1.0, "nothing given: the throttle's");
        assert_eq!(
            load_of(-1.0, 50.0),
            0.0,
            "reverse asks nothing of the engine"
        );
        assert_eq!(load_of(f64::NAN, 50.0), 0.0);
        assert_eq!(load_of(0.5, f64::NAN), 0.5);
    }

    #[test]
    fn the_tyres_sound_by_the_wheels_on_their_surface_and_the_speed() {
        let gravel = TyreLoop {
            file: "assets/s/g.wav".to_owned(),
            surface: Some("gravel".to_owned()),
            full_mps: Some(10.0),
            level_db: None,
            bus: None,
        };
        let asphalt = TyreLoop {
            file: "assets/s/a.wav".to_owned(),
            surface: Some("asphalt".to_owned()),
            full_mps: None,
            level_db: None,
            bus: None,
        };
        let any = TyreLoop {
            file: "assets/s/x.wav".to_owned(),
            surface: None,
            full_mps: None,
            level_db: None,
            bus: None,
        };
        let all = [gravel.clone(), asphalt.clone(), any.clone()];
        fn wheels<'a>(list: &[(Option<&'a str>, bool)]) -> Vec<(Option<&'a str>, bool)> {
            list.to_vec()
        }
        // Four wheels, two on gravel and two on asphalt, at 5 m/s: half the wheels each way.
        let mixed = wheels(&[
            (Some("gravel"), true),
            (Some("gravel"), true),
            (Some("asphalt"), true),
            (Some("asphalt"), true),
        ]);
        assert!((tyre_share(&mixed, 5.0, &gravel, &all) - 0.25).abs() < 1.0e-12);
        assert!((tyre_share(&mixed, 5.0, &asphalt, &all) - 5.0 / 30.0).abs() < 1.0e-12);
        assert_eq!(tyre_share(&mixed, 5.0, &any, &all), 0.0);
        // Whole at the full speed; nothing at a standstill; a wheel in the air counts for none.
        assert!((tyre_share(&mixed, 10.0, &gravel, &all) - 0.5).abs() < 1.0e-12);
        assert_eq!(tyre_share(&mixed, 0.0, &gravel, &all), 0.0);
        let flying = wheels(&[(Some("gravel"), false), (Some("gravel"), false)]);
        assert_eq!(tyre_share(&flying, 10.0, &gravel, &all), 0.0);
        // A loop without a surface is heard on a surface no other loop names, only.
        let grass = wheels(&[(Some("grass"), true), (Some("grass"), true)]);
        assert!((tyre_share(&grass, 15.0, &any, &all) - 1.0).abs() < 1.0e-12);
        assert_eq!(tyre_share(&mixed, 15.0, &any, &all), 0.0);
        // Reverse sounds too: the speed's size.
        assert!((tyre_share(&mixed, -10.0, &gravel, &all) - 0.5).abs() < 1.0e-12);
        assert_eq!(tyre_share(&mixed, f64::NAN, &gravel, &all), 0.0);
    }

    #[test]
    fn a_sound_comes_from_the_side_it_is_on() {
        // A listener at the origin facing north (-z) has +x on its right: a sound there is
        // at the right ear (1), one at -x at the left ear (-1), as the window pans a cue.
        assert!((pan_to([10.0, 0.0, 0.0], [0.0; 3], 0.0) - 1.0).abs() < 1.0e-12);
        assert!((pan_to([-10.0, 0.0, 0.0], [0.0; 3], 0.0) - -1.0).abs() < 1.0e-12);
        assert_eq!(pan_to([0.0, 0.0, -10.0], [0.0; 3], 0.0), 0.0);
        // Facing west (90), a sound to the north is at the right ear.
        assert!((pan_to([0.0, 0.0, -10.0], [0.0; 3], 90.0) - 1.0).abs() < 1.0e-12);
        // Behind: centred too.
        assert!((pan_to([0.0, 0.0, 10.0], [0.0; 3], 0.0)).abs() < 1.0e-12);
        // The same point: centred.
        assert_eq!(pan_to([1.0, 1.0, 1.0], [1.0, 1.0, 1.0], 0.0), 0.0);
        let _ = (ENGINE_LEVEL_DEFAULT_DB, ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB);
    }

    #[test]
    fn the_load_fades_from_where_it_was_over_the_fade_time() {
        let mut mix = VehicleMix::new(EntityId(1));
        assert_eq!(mix.load, 0.0);
        // The first ask: the load is the target at once, from wherever the engine is.
        mix.fade_load(0.0, 0.2, 10.0, None);
        assert_eq!(mix.load, 0.0);
        // On the throttle at 10.0: the target is 1, and the load gets there over 0.2 s,
        // counted from the tick it changed, not from the ask.
        mix.fade_load(1.0, 0.2, 10.0, Some(10.0));
        assert_eq!(mix.load, 0.0, "the fade starts here");
        mix.fade_load(1.0, 0.2, 10.1, Some(10.0));
        assert!((mix.load - 0.5).abs() < 1.0e-9, "{}", mix.load);
        mix.fade_load(1.0, 0.2, 10.2, Some(10.0));
        assert!((mix.load - 1.0).abs() < 1.0e-9, "{}", mix.load);
        // A window that asks a second late finds the fade over.
        mix.fade_load(0.0, 0.2, 11.0, Some(10.3));
        assert_eq!(mix.load, 0.0, "{}", mix.load);
        // On again at 11.0, and off at 11.1: half way back, it was at 0.5 when it turned,
        // and goes to 0 from there: 0.25 at 11.2, nothing at 11.3.
        mix.fade_load(1.0, 0.2, 11.0, Some(11.0));
        assert_eq!(mix.load, 0.0);
        mix.fade_load(0.0, 0.2, 11.2, Some(11.1));
        assert!((mix.load - 0.25).abs() < 1.0e-9, "{}", mix.load);
        mix.fade_load(0.0, 0.2, 11.3, Some(11.1));
        assert_eq!(mix.load, 0.0);
        // No fade time: at once.
        mix.fade_load(1.0, 0.0, 11.3, Some(11.3));
        assert_eq!(mix.load, 1.0);
    }

    #[test]
    fn the_loops_rise_under_the_starter_and_fall_at_a_stop() {
        let mut mix = VehicleMix::new(EntityId(1));
        let engine = EngineSound {
            loops: Vec::new(),
            level_db: None,
            off_load_level_db: None,
            fade_s: Some(0.5),
            starter: None,
            starter_level_db: None,
            start_s: Some(1.0),
            shutdown: None,
            shift: None,
            shift_level_db: None,
            position: None,
            start: EngineStart::Driver,
            bus: None,
        };
        assert_eq!(mix.run_share(&engine, 100.0), 0.0, "never started");
        mix.running = Some(true);
        mix.changed_s = 100.0;
        assert_eq!(mix.run_share(&engine, 100.0), 0.0);
        assert_eq!(mix.run_share(&engine, 100.5), 0.5);
        assert_eq!(mix.run_share(&engine, 101.0), 1.0);
        assert_eq!(mix.run_share(&engine, 200.0), 1.0);
        mix.running = Some(false);
        mix.changed_s = 200.0;
        assert_eq!(mix.run_share(&engine, 200.0), 1.0);
        assert_eq!(mix.run_share(&engine, 200.25), 0.5);
        assert_eq!(mix.run_share(&engine, 200.5), 0.0);
    }
}
