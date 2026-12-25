//! The tools and the actuators of a machine as a listener hears them
//! (`docs/design/sound.md`, *Tools and actuators*): the state of the session's mixer beside
//! the engines (`engine_sound`), and the arithmetic of it. A tool's `sound` block names a
//! loop for each soil its edge cuts, heard by the volume cut per second and pitched by the
//! soil's resistance to cutting, and one-shots as it dumps, as a heap spills over its walls
//! and as an empty tool comes to ground it does not cut, the first two by the volume that
//! leaves. An actuator's sound (the `actuator_sound` component beside its joint) is a flow
//! loop by how fast it moves over its rated speed, a strain layer rising from a share of its
//! limit toward the stall, and a clunk as it comes to a limit of its joint at speed. The
//! readings come from the simulation (`tool.inspect`, `actuator.inspect`), the place from
//! the entity's pose, and what reaches the ear follows the rule of every sound: the level by
//! the distance, the air and the solids in the way (the machine's own parts are not in it),
//! and the time the sound takes (343 m/s) before it is heard.
//!
//! None of it is the world's: in no state hash and in no journal, like music (decision of
//! 2026-12-04). The window asks every frame (`audio.tool.state`, `audio.actuator.state`) and
//! follows the answer with voices. The state is one listener's: a host with several follows
//! one at a time.

use crate::drivetrain_params::block;
use crate::engine_sound::{
    PITCH_MAX, PITCH_MIN, VehicleListener, level, listener_json, pan_to, share,
};
use crate::error::{CommandError, bad};
use crate::sound_ways::Ways;
use gamecraft_math::{Orientation, Portable, wrap_deg_signed};
use gamecraft_sim::sound::SOUND_SPEED_MPS;
use gamecraft_sim::tools::{TOOL_BODY_DUMP_TICKS, TOOL_DUMP_TICKS, TOOL_SPILL_TICKS};
use gamecraft_sim::{DT, Sim, ToolRead};
use gamecraft_world::{ActuatorSound, EntityId, Soil, ToolSound, World};
use serde_json::{Value, json};
use std::collections::VecDeque;

/// How many ticks of readings are kept per tool and per actuator for the arrival time: four
/// seconds, farther than any of them is heard to the threshold (a 110 dB clunk at 1 m is 34
/// dB at 1372 m). A listener farther than that hears a tool as it was four seconds ago.
const HISTORY_TICKS: usize = 240;
/// How long a one-shot stays listed after it sounded: its own length and the farthest
/// arrival.
const CUE_KEEP_S: f64 = 12.0;
/// The resistance to cutting a cut loop was recorded at, megapascals: its pitch is the
/// square root of the soil's over it (a soil twice as hard to cut sounds a fifth higher,
/// four times an octave).
pub(crate) const CUT_PITCH_AT_MPA: f64 = 1.0;
/// The volume a one-shot's level is given for, cubic metres, and what it gains per tenfold
/// volume, decibels.
pub(crate) const ONESHOT_VOLUME_REF_M3: f64 = 1.0;
pub(crate) const ONESHOT_DB_PER_DECADE: f64 = 10.0;
/// Under this share of its rated speed a drive does not flow: the last fraction of a degree
/// to its target, as a joint's motor creeps there, is not oil through it.
pub(crate) const FLOW_SILENT_SHARE: f64 = 0.05;
/// Over the last of its stroke a drive closes its valve: over the distance it covers in
/// this time at its rated speed its flow tapers to nothing, and at its target a drive does
/// not flow, however its load makes it hunt about it.
pub(crate) const FLOW_TAPER_S: f64 = 0.5;
/// Within this of its target a faded reading is there.
const FADE_SNAP: f64 = 0.005;
/// The least and the largest volume a one-shot counts: a thimble does not fall silent, a
/// hill does not deafen.
pub(crate) const ONESHOT_VOLUME_MIN_M3: f64 = 0.01;
pub(crate) const ONESHOT_VOLUME_MAX_M3: f64 = 10.0;
/// How fast an actuator must move, as a share of its rated speed, for its end stop to
/// clunk.
pub(crate) const END_STOP_MIN_FLOW: f64 = 0.1;
/// Within this many ticks' travel of a limit of its joint an actuator is at the limit.
const END_STOP_REACH_TICKS: f64 = 2.0;
/// A tool holds nothing when its load is under this, cubic metres.
const EMPTY_M3: f64 = 1.0e-9;

/// A tool's readings at one tick.
#[derive(Clone, Debug, PartialEq)]
struct ToolTick {
    tick: u64,
    /// What the edge cut that tick, cubic metres a second.
    cut_m3s: f64,
    /// The resistance to cutting of the soil under the edge's middle, megapascals.
    resistance_mpa: f64,
    /// Its name.
    soil: Option<String>,
    /// The cut loop heard on it, by its place among the tool's `cut` loops.
    index: Option<usize>,
}

/// An actuator's readings at one tick, as they fade.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ActuatorTick {
    tick: u64,
    /// How fast it moves over its rated speed, 0 to 1.
    flow: f64,
    /// What it carries of its limit, 0 to 1.
    strain: f64,
}

/// A one-shot that sounded.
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

/// What a tool keeps between asks: its readings for the arrival time, its one-shots and
/// where each one-shot's window stands.
#[derive(Clone, Debug, PartialEq)]
struct ToolMix {
    entity: EntityId,
    history: VecDeque<ToolTick>,
    cues: Vec<OneShot>,
    /// The tick a dump may sound again from: one dump sounds once, however many ticks it
    /// lets its load go over.
    dump_again: u64,
    spill_again: u64,
    /// Whether the tool touched ground it does not cut at the last tick.
    touching: bool,
}

impl ToolMix {
    fn new(entity: EntityId) -> ToolMix {
        ToolMix {
            entity,
            history: VecDeque::new(),
            cues: Vec::new(),
            dump_again: 0,
            spill_again: 0,
            touching: false,
        }
    }

    /// The readings as they were when what the listener hears now left the tool: from the
    /// kept ticks, the one `delay_s` ago (the oldest kept beyond four seconds); without a
    /// place, the last ones.
    fn heard(&self, place: Option<&Spot>, tick: u64) -> Option<ToolTick> {
        let wanted = place.map_or(tick, |place| {
            let delay_ticks = (place.delay_s / DT).round().max(0.0) as u64;
            tick.saturating_sub(delay_ticks.min(HISTORY_TICKS as u64))
        });
        self.history
            .iter()
            .rev()
            .find(|t| t.tick <= wanted)
            .or_else(|| self.history.front())
            .cloned()
    }
}

/// What an actuator keeps between asks: its readings as they fade for the arrival time, its
/// one-shots and where its joint was.
#[derive(Clone, Debug, PartialEq)]
struct ActuatorMix {
    entity: EntityId,
    history: VecDeque<ActuatorTick>,
    cues: Vec<OneShot>,
    /// Where its joint was at the last tick, as the actuator counts it; not a number until
    /// the first.
    last_position: f64,
    /// How fast it moved at the last tick, as the actuator counts it (signed).
    last_speed: f64,
    /// The flow and the strain as they fade towards what the drive does.
    flow: f64,
    strain: f64,
    /// Whether it was at a limit of its joint at the last tick.
    at_limit: bool,
}

impl ActuatorMix {
    fn new(entity: EntityId) -> ActuatorMix {
        ActuatorMix {
            entity,
            history: VecDeque::new(),
            cues: Vec::new(),
            last_position: f64::NAN,
            last_speed: 0.0,
            flow: 0.0,
            strain: 0.0,
            at_limit: false,
        }
    }

    fn heard(&self, place: Option<&Spot>, tick: u64) -> Option<ActuatorTick> {
        let wanted = place.map_or(tick, |place| {
            let delay_ticks = (place.delay_s / DT).round().max(0.0) as u64;
            tick.saturating_sub(delay_ticks.min(HISTORY_TICKS as u64))
        });
        self.history
            .iter()
            .rev()
            .find(|t| t.tick <= wanted)
            .or_else(|| self.history.front())
            .copied()
    }
}

/// The tools and the actuators of the running world as the session keeps them: one per tool
/// with a `sound` block, one per entity with an `actuator_sound` component.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ToolSounds {
    tools: Vec<ToolMix>,
    actuators: Vec<ActuatorMix>,
}

/// Where a listener at `ear` looking `facing_deg` hears a tool or an actuator from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    point: [f64; 3],
    distance_m: f64,
    delay_s: f64,
    pan: f64,
}

impl Spot {
    /// The spot `point` in the world; `None` when no point of the listener is known.
    fn of(point: [f64; 3], listener: VehicleListener) -> Option<Spot> {
        let ear = listener.at?;
        if !point.iter().all(|c| c.is_finite()) || !ear.iter().all(|c| c.is_finite()) {
            return None;
        }
        let [px, py, pz] = point;
        let [ex, ey, ez] = ear;
        let d = [ex - px, ey - py, ez - pz];
        let distance_m = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        Some(Spot {
            point,
            distance_m,
            delay_s: distance_m / SOUND_SPEED_MPS,
            pan: pan_to(point, ear, listener.facing_deg),
        })
    }

    /// How many solids the way from this spot to the ear crosses: `skip` names the bodies
    /// that are not in the way (the machine's own).
    fn solids(
        &self,
        sim: &Sim,
        ways: &mut Ways,
        listener: VehicleListener,
        aside: &[EntityId],
    ) -> Option<usize> {
        let ear = listener.at?;
        ways.told_solids(sim, self.point, ear, aside)
    }

    /// The level at the ear of a sound of `level_db` at 1 m from this spot, and the solids
    /// in the way; minus infinity without a listener.
    fn level_at(
        &self,
        sim: &Sim,
        ways: &mut Ways,
        listener: VehicleListener,
        level_db: f64,
        aside: &[EntityId],
    ) -> Option<(f64, usize)> {
        let ear = listener.at?;
        Some(ways.level_at(sim, self.point, ear, level_db, aside))
    }

    /// The spot's own fields of an answer: where it is, how far, how long the sound takes,
    /// and the solids in the way.
    fn json(&self, solids: Option<usize>) -> PlaceJson {
        PlaceJson {
            point: json!(self.point),
            distance_m: share(self.distance_m),
            delay_s: share(self.delay_s),
            solids: solids.map_or(Value::Null, |n| json!(n)),
        }
    }
}

/// The fields of an answer that say where a sound comes from.
struct PlaceJson {
    point: Value,
    distance_m: f64,
    delay_s: f64,
    solids: Value,
}

/// The body the chain of joints holding `id` ends at, and every body of that chain: what a
/// tool's or an actuator's sound does not pass through, with the tool or the actuator
/// itself. `None`'s are no bodies.
fn machine_of(world: &World, sim: &Sim, id: EntityId) -> Vec<EntityId> {
    let mut parts = vec![id];
    if let Some(head) = world.joint_head(id)
        && let Some(assembly) = sim.assembly(head)
    {
        parts.extend(assembly.parts);
    }
    parts
}

/// The cut loop heard on `soil`: the one that names it, else the one that names none.
fn cut_loop_for(sound: &ToolSound, soil: &str) -> Option<usize> {
    sound
        .cut
        .iter()
        .position(|l| l.soil.as_deref() == Some(soil))
        .or_else(|| sound.cut.iter().position(|l| l.soil.is_none()))
}

/// The soil under `point` and its resistance to cutting, megapascals: the loose soil lying
/// there, else the firm ground's; no name and the earth's resistance without ground.
fn soil_at(sim: &Sim, point: [f64; 3]) -> (Option<String>, f64) {
    let world = sim.world();
    let Some(ground) = sim.ground() else {
        return (None, Soil::EARTH.cut_resistance_mpa);
    };
    let field: &gamecraft_world::HeightField = &ground.field;
    let firm = ground.firm.as_deref().unwrap_or(field);
    let [mx, mz] = field.min();
    let cell = field.cell_m();
    if !(cell.is_finite() && cell > 0.0 && point[0].is_finite() && point[2].is_finite()) {
        return (None, Soil::EARTH.cut_resistance_mpa);
    }
    let col = ((point[0] - mx) / cell).round();
    let row = ((point[2] - mz) / cell).round();
    if col < 0.0
        || row < 0.0
        || col >= field.cols() as f64
        || row >= field.rows() as f64
        || !col.is_finite()
        || !row.is_finite()
    {
        return (None, Soil::EARTH.cut_resistance_mpa);
    }
    let at = [col as u32, row as u32];
    let loose = world
        .soil
        .as_ref()
        .and_then(|layer| layer.get(at))
        .filter(|sample| sample.fill_m > 0.0)
        .and_then(|sample| sample.soil.clone());
    let name = loose.unwrap_or_else(|| {
        world
            .ground_soil(firm, at[0] as usize, at[1] as usize)
            .to_owned()
    });
    let resistance_mpa = world.soil(&name).unwrap_or(Soil::EARTH).cut_resistance_mpa;
    (Some(name), resistance_mpa)
}

/// The middle of the cutting edge `edge` in the world.
fn middle_of(edge: [[f64; 3]; 2]) -> [f64; 3] {
    let [a, b] = edge;
    [
        (a[0] + b[0]) / 2.0,
        (a[1] + b[1]) / 2.0,
        (a[2] + b[2]) / 2.0,
    ]
}

/// The share of a cut loop at `cut_m3s` cubic metres a second, whole at `full_m3s`: the
/// rate over it, 0 to 1; nothing for a rate that is not a number.
pub(crate) fn cut_share(cut_m3s: f64, full_m3s: f64) -> f64 {
    if cut_m3s.is_finite() && full_m3s.is_finite() && full_m3s > 0.0 {
        (cut_m3s / full_m3s).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The rate a cut loop plays at in soil of `resistance_mpa` megapascals: the square root of
/// the resistance over the one it was recorded at ([`CUT_PITCH_AT_MPA`]), within
/// [`PITCH_MIN`] and [`PITCH_MAX`]; the recorded one's for a resistance that is not a number.
pub(crate) fn cut_pitch(resistance_mpa: f64) -> f64 {
    if !(resistance_mpa.is_finite() && resistance_mpa > 0.0) {
        return 1.0;
    }
    ((resistance_mpa / CUT_PITCH_AT_MPA).sqrt()).clamp(PITCH_MIN, PITCH_MAX)
}

/// The level at 1 m of a one-shot given for [`ONESHOT_VOLUME_REF_M3`] cubic metres when
/// `volume_m3` leaves: [`ONESHOT_DB_PER_DECADE`] more per tenfold volume, counted from
/// [`ONESHOT_VOLUME_MIN_M3`] to [`ONESHOT_VOLUME_MAX_M3`].
pub(crate) fn oneshot_level(level_db: f64, volume_m3: f64) -> f64 {
    let volume = if volume_m3.is_finite() {
        volume_m3.clamp(ONESHOT_VOLUME_MIN_M3, ONESHOT_VOLUME_MAX_M3)
    } else {
        ONESHOT_VOLUME_MIN_M3
    };
    if !level_db.is_finite() {
        return level_db;
    }
    level_db + ONESHOT_DB_PER_DECADE * (volume / ONESHOT_VOLUME_REF_M3).plog10()
}

/// The share of the strain layer at `strain` (0 to 1 of the drive's limit), heard from
/// `from` (0 to 1): nothing under `from`, then rising straight to whole at the stall.
pub(crate) fn strain_share(strain: f64, from: f64) -> f64 {
    if !(strain.is_finite() && from.is_finite()) {
        return 0.0;
    }
    let strain = strain.clamp(0.0, 1.0);
    let from = from.clamp(0.0, 1.0);
    if from >= 1.0 {
        return if strain >= 1.0 { 1.0 } else { 0.0 };
    }
    ((strain - from) / (1.0 - from)).clamp(0.0, 1.0)
}

/// How far a reading moves towards its target in one tick over a fade of `fade_s`: 0 to 1.
fn fade_step(fade_s: f64) -> f64 {
    if fade_s.is_finite() && fade_s > 0.0 {
        (DT / fade_s).min(1.0)
    } else {
        1.0
    }
}

/// One step of a fade: `now` towards `target`; within [`FADE_SNAP`] of it, there.
fn fade(now: f64, target: f64, step: f64) -> f64 {
    if !(now.is_finite() && target.is_finite()) {
        return 0.0;
    }
    if (target - now).abs() <= FADE_SNAP {
        return target;
    }
    now + (target - now) * step
}

/// The flow of a drive that moved at `speed` (as its actuator counts it, any sign) with a
/// rated speed of `rated` and `way` to go to its target (as the actuator counts it too): the
/// one over the other, 0 to 1, tapered over the last of the stroke ([`FLOW_TAPER_S`]);
/// nothing under [`FLOW_SILENT_SHARE`] of it, and nothing for a speed that is not a number.
/// A `way` that is not a number is no target known: no taper.
pub(crate) fn flow_share(speed: f64, rated: f64, way: f64) -> f64 {
    if !(speed.is_finite() && rated.is_finite() && rated > 0.0) {
        return 0.0;
    }
    let share = speed.abs() / rated;
    if share < FLOW_SILENT_SHARE {
        return 0.0;
    }
    let taper = if way.is_finite() {
        (way.abs() / (rated * FLOW_TAPER_S)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let flow = share.min(1.0) * taper;
    if flow < FLOW_SILENT_SHARE { 0.0 } else { flow }
}

/// Over how many ticks one dump of a tool lets its load go: a body's over a second, a
/// bucket's over half one.
fn dump_ticks(kind: &str) -> u64 {
    if kind == "body" {
        TOOL_BODY_DUMP_TICKS as u64
    } else {
        TOOL_DUMP_TICKS as u64
    }
}

/// The `sound` block of the tool commands' parameter, checked as a document checks it.
pub(crate) fn tool_sound_of(value: &Value) -> Result<ToolSound, CommandError> {
    let sound: ToolSound = block(
        value,
        "sound",
        "{cut?: [{file, soil?, full_m3s?, level_db?, bus?}], dump?: {file, level_db?, bus?}, \
         spill?: {file, level_db?, bus?}, scrape?: {file, level_db?, bus?}}",
    )?;
    sound.check().map_err(|e| bad(format!("`sound`: {e}")))?;
    Ok(sound)
}

/// The `sound` block of the joint commands' parameter, checked as a document checks it.
pub(crate) fn actuator_sound_of(value: &Value) -> Result<ActuatorSound, CommandError> {
    let sound: ActuatorSound = block(
        value,
        "sound",
        "{loop?: {file, level_db?, bus?}, strain?: {file, level_db?, from?, bus?}, end_stop?: \
         {file, level_db?, bus?}, fade_s?}",
    )?;
    sound.check().map_err(|e| bad(format!("`sound`: {e}")))?;
    Ok(sound)
}

/// The `sound` parameter of the tool commands.
pub(crate) const TOOL_SOUND_PARAM_DOC: &str = "How the tool sounds while the world plays \
    (design/sound.md, Tools and actuators): {cut?, dump?, spill?, scrape?}. `cut`: 1 to 16 of \
    {file, soil?, full_m3s?, level_db?, bus?}, loops of the cutting edge by the soil it \
    meets (`soil`: the name of a soil, once each; one loop may name none and is heard on \
    every soil no other loop names), heard by the volume cut per second and whole at \
    `full_m3s` (0.5; to 100 cubic metres a second), pitched by the soil's resistance to \
    cutting (`level_db` 85 at 1 m). `dump` sounds once as a load leaves the tool, `spill` \
    once as a heap spills over its walls, each {file, level_db?, bus?} and by the volume \
    that leaves (`level_db` 95 and 90 for one cubic metre, 10 more per tenfold volume); \
    `scrape` ({file, level_db?, bus?}, `level_db` 80) sounds once as an empty tool comes to \
    ground it does not cut. Every `file` a path under assets/ to a .wav or an .ogg; every \
    `bus` effects. null takes the block away. A field that is not the block's is refused \
    with the nearest; a number out of its range by the document's check, by name.";

fn pose_of(world: &World, id: EntityId) -> ([f64; 3], Orientation) {
    world
        .entity(id)
        .map_or(([0.0; 3], Orientation::default()), |e| {
            (e.position, e.orientation())
        })
}

/// Where the sound of the entity `id` comes from: `local` in its own frame at its pose.
fn sounding_from(world: &World, id: EntityId, local: [f64; 3]) -> [f64; 3] {
    let (position, orientation) = pose_of(world, id);
    let turned = orientation.turn(local);
    [
        position[0] + turned[0],
        position[1] + turned[1],
        position[2] + turned[2],
    ]
}

impl ToolSounds {
    /// Nothing kept: a run ended or the document was replaced.
    pub(crate) fn clear(&mut self) {
        self.tools.clear();
        self.actuators.clear();
    }

    fn tool_slot(&mut self, entity: EntityId) -> usize {
        if let Some(found) = self.tools.iter().position(|t| t.entity == entity) {
            return found;
        }
        self.tools.push(ToolMix::new(entity));
        self.tools.len() - 1
    }

    fn actuator_slot(&mut self, entity: EntityId) -> usize {
        if let Some(found) = self.actuators.iter().position(|a| a.entity == entity) {
            return found;
        }
        self.actuators.push(ActuatorMix::new(entity));
        self.actuators.len() - 1
    }

    /// A tick ran (or the run began at tick 0): every tool with a `sound` block keeps its
    /// readings for the arrival time, and a dump, a spill or a scrape that begins is a
    /// one-shot; every entity with an `actuator_sound` keeps its flow and its strain as they
    /// fade, and a drive that comes to a limit at speed is a one-shot. A tool or an actuator
    /// gone from the world is forgotten.
    pub(crate) fn tick(&mut self, sim: &Sim) {
        let world = sim.world();
        let tick = sim.tick();
        let at_s = tick as f64 * DT;
        let mut kept: Vec<EntityId> = Vec::with_capacity(self.tools.len());
        for read in sim.tools() {
            let Some(entity) = world.entity(read.entity) else {
                continue;
            };
            let Some(sound) = entity.tool().and_then(|t| t.sound.as_ref()) else {
                continue;
            };
            kept.push(read.entity);
            let (cut_m3s, resistance_mpa, soil, index) =
                if read.cut_m3.is_finite() && read.cut_m3 > 0.0 {
                    let (soil, resistance_mpa) = soil_at(sim, middle_of(read.edge));
                    let index = soil.as_deref().and_then(|soil| cut_loop_for(sound, soil));
                    (read.cut_m3 / DT, resistance_mpa, soil, index)
                } else {
                    (0.0, 0.0, None, None)
                };
            let slot = self.tool_slot(read.entity);
            let Some(mix) = self.tools.get_mut(slot) else {
                continue;
            };
            // The dump: once a dump, by the volume it held before it let go.
            if read.dumped_m3.is_finite()
                && read.dumped_m3 > 0.0
                && tick >= mix.dump_again
                && let Some(sample) = sound.dump.as_ref()
            {
                let volume = volume_before(read.load_m3, read.dumped_m3);
                mix.cues.push(OneShot {
                    id: format!("{}:dump:{tick}", read.entity.0),
                    kind: "dump",
                    file: sample.file.clone(),
                    level_db: oneshot_level(sound.dump_level_db(), volume),
                    at_s,
                    bus: sample.bus_or_default().to_owned(),
                });
                mix.dump_again = tick.saturating_add(dump_ticks(read.kind));
            }
            // The spill: once a spill, by the heap over the walls.
            if read.spilled_m3.is_finite()
                && read.spilled_m3 > 0.0
                && tick >= mix.spill_again
                && let Some(sample) = sound.spill.as_ref()
            {
                let volume = spill_volume(read.load_m3, read.spilled_m3, read.struck_m3);
                mix.cues.push(OneShot {
                    id: format!("{}:spill:{tick}", read.entity.0),
                    kind: "spill",
                    file: sample.file.clone(),
                    level_db: oneshot_level(sound.spill_level_db(), volume),
                    at_s,
                    bus: sample.bus_or_default().to_owned(),
                });
                mix.spill_again = tick.saturating_add(TOOL_SPILL_TICKS as u64);
            }
            // The scrape: as an empty tool that cuts nothing comes to ground that holds it.
            let touching = scraping(
                read.kind,
                read.load_m3,
                cut_m3s,
                read.depth_m,
                read.resistance_n,
            );
            if touching
                && !mix.touching
                && let Some(sample) = sound.scrape.as_ref()
            {
                mix.cues.push(OneShot {
                    id: format!("{}:scrape:{tick}", read.entity.0),
                    kind: "scrape",
                    file: sample.file.clone(),
                    level_db: sound.scrape_level_db(),
                    at_s,
                    bus: sample.bus_or_default().to_owned(),
                });
            }
            mix.touching = touching;
            mix.history.push_back(ToolTick {
                tick,
                cut_m3s,
                resistance_mpa,
                soil,
                index,
            });
            while mix.history.len() > HISTORY_TICKS {
                mix.history.pop_front();
            }
            mix.cues
                .retain(|cue| at_s - cue.at_s <= CUE_KEEP_S && cue.at_s <= at_s + DT);
        }
        self.tools.retain(|t| kept.contains(&t.entity));

        let mut kept: Vec<EntityId> = Vec::with_capacity(self.actuators.len());
        for read in sim.actuators() {
            let Some(sound) = world
                .entity(read.entity)
                .and_then(|e| e.actuator_sound())
                .cloned()
            else {
                continue;
            };
            kept.push(read.entity);
            let slot = self.actuator_slot(read.entity);
            let Some(mix) = self.actuators.get_mut(slot) else {
                continue;
            };
            // How fast it moved, from where its joint was: a hinge's angle wraps.
            let moved = if mix.last_position.is_finite() && read.position.is_finite() {
                let delta = if read.rotary {
                    wrap_deg_signed(read.position - mix.last_position)
                } else {
                    read.position - mix.last_position
                };
                if delta.is_finite() { delta / DT } else { 0.0 }
            } else {
                0.0
            };
            mix.last_position = read.position;
            // How far it has to go to its target: a hinge's angle wraps.
            let way = if read.target.is_finite() && read.position.is_finite() {
                let way = if read.rotary {
                    wrap_deg_signed(read.target - read.position)
                } else {
                    read.target - read.position
                };
                if way.is_finite() { way } else { f64::NAN }
            } else {
                f64::NAN
            };
            // The strain by what it carries of its limit.
            let strain = if read.limit.is_finite() && read.limit > 0.0 && read.load.is_finite() {
                (read.load.abs() / read.limit).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let step = fade_step(sound.fade_or_default());
            mix.strain = fade(mix.strain, strain, step);
            // At a limit of its joint, come upon at speed: a clunk, once an arrival
            // ([`arrival_kept`]).
            let limits = world
                .entity(read.entity)
                .and_then(|e| e.joint())
                .and_then(|joint| joint.limits());
            let come_upon = at_a_limit(
                limits,
                read.rotary,
                read.position,
                [mix.last_speed, moved],
                read.speed,
            );
            if come_upon
                && !mix.at_limit
                && let Some(sample) = sound.end_stop.as_ref()
            {
                mix.cues.push(OneShot {
                    id: format!("{}:end_stop:{tick}", read.entity.0),
                    kind: "end_stop",
                    file: sample.file.clone(),
                    level_db: sound.end_stop_level_db(),
                    at_s,
                    bus: sample.bus_or_default().to_owned(),
                });
            }
            if !arrival_kept(limits, read.rotary, read.position, read.target, read.speed) {
                mix.at_limit = false;
            } else if come_upon {
                mix.at_limit = true;
            }
            // The flow by the speed over the rated one. A stalled drive's oil still flows, so
            // its flow is whole; a drive that came upon its stop, the order into it standing,
            // has made its stroke: nothing.
            let flow = if read.stalled {
                1.0
            } else if mix.at_limit {
                0.0
            } else {
                flow_share(moved, read.speed, way)
            };
            mix.flow = fade(mix.flow, flow, step);
            mix.last_speed = moved;
            mix.history.push_back(ActuatorTick {
                tick,
                flow: mix.flow,
                strain: mix.strain,
            });
            while mix.history.len() > HISTORY_TICKS {
                mix.history.pop_front();
            }
            mix.cues
                .retain(|cue| at_s - cue.at_s <= CUE_KEEP_S && cue.at_s <= at_s + DT);
        }
        self.actuators.retain(|a| kept.contains(&a.entity));
    }

    /// `audio.tool.state` for `listener`: every tool of the running world whose component
    /// has a `sound` block (`only`: that one alone), each with the loop that sounds for the
    /// listener and the one-shots on their way. Without a simulation nothing sounds and
    /// `why` says so.
    pub(crate) fn tool_state(
        &mut self,
        sim: Option<&Sim>,
        ways: &mut Ways,
        listener: VehicleListener,
        only: Option<EntityId>,
        now: f64,
        tells_solids: bool,
    ) -> Value {
        let Some(sim) = sim else {
            return json!({
                "time_s": share(now),
                "listener": listener_json(listener),
                "tools": [],
                "why": "no simulation is running; start one with sim.start",
            });
        };
        ways.follow(sim, tells_solids);
        let settings = sim.world().sound.clone().unwrap_or_default();
        let mut tools = Vec::new();
        for read in sim.tools() {
            if only.is_some_and(|only| only != read.entity) {
                continue;
            }
            let Some(sound) = sim
                .world()
                .entity(read.entity)
                .and_then(|e| e.tool())
                .and_then(|t| t.sound.clone())
            else {
                continue;
            };
            tools.push(self.tool_json(sim, ways, read, &sound, listener, &settings));
        }
        let mut out = json!({
            "time_s": share(now),
            "listener": listener_json(listener),
            "tools": tools,
        });
        let found = out
            .get("tools")
            .and_then(|t| t.as_array())
            .is_none_or(|tools| !tools.is_empty());
        if let Some(only) = only.filter(|_| !found)
            && let Value::Object(map) = &mut out
        {
            map.insert(
                "why".into(),
                json!(format!(
                    "the entity {} has no `sound` block on its `tool` component, or is no tool \
                     of the running world; give one with tool.set (design/sound.md, Tools and \
                     actuators)",
                    only.0
                )),
            );
        }
        out
    }

    /// `audio.actuator.state` for `listener`: every actuator of the running world whose
    /// entity has an `actuator_sound` component (`only`: that one alone), each with the
    /// loops that sound for the listener and the one-shots on their way.
    pub(crate) fn actuator_state(
        &mut self,
        sim: Option<&Sim>,
        ways: &mut Ways,
        listener: VehicleListener,
        only: Option<EntityId>,
        now: f64,
        tells_solids: bool,
    ) -> Value {
        let Some(sim) = sim else {
            return json!({
                "time_s": share(now),
                "listener": listener_json(listener),
                "actuators": [],
                "why": "no simulation is running; start one with sim.start",
            });
        };
        ways.follow(sim, tells_solids);
        let settings = sim.world().sound.clone().unwrap_or_default();
        let mut actuators = Vec::new();
        for read in sim.actuators() {
            if only.is_some_and(|only| only != read.entity) {
                continue;
            }
            if sim
                .world()
                .entity(read.entity)
                .and_then(|e| e.actuator_sound())
                .is_none()
            {
                continue;
            }
            actuators.extend(self.actuator_json(sim, ways, read.entity, listener, &settings));
        }
        let mut out = json!({
            "time_s": share(now),
            "listener": listener_json(listener),
            "actuators": actuators,
        });
        let found = out
            .get("actuators")
            .and_then(|a| a.as_array())
            .is_none_or(|actuators| !actuators.is_empty());
        if let Some(only) = only.filter(|_| !found)
            && let Value::Object(map) = &mut out
        {
            map.insert(
                "why".into(),
                json!(format!(
                    "the entity {} has no `actuator_sound` component beside a joint with an \
                     `actuator`, or is no actuator of the running world; give one with \
                     joint.set (design/sound.md, Tools and actuators)",
                    only.0
                )),
            );
        }
        out
    }

    /// One tool, as its last reading `read` left it, as the listener hears it.
    fn tool_json(
        &mut self,
        sim: &Sim,
        ways: &mut Ways,
        read: ToolRead,
        sound: &ToolSound,
        listener: VehicleListener,
        settings: &gamecraft_world::Sound,
    ) -> Value {
        let id = read.entity;
        let entity = sim.world().entity(id);
        // The edge's middle in the world.
        let point = middle_of(read.edge);
        let spot = Spot::of(point, listener);
        let mut aside = machine_of(sim.world(), sim, id);
        aside.extend(listener.seated_in);
        let slot = self.tool_slot(id);
        let mix = self
            .tools
            .get(slot)
            .cloned()
            .unwrap_or_else(|| ToolMix::new(id));
        let heard = mix.heard(spot.as_ref(), sim.tick());
        let mut loops: Vec<Value> = Vec::new();
        if let Some(heard) = heard.as_ref()
            && let Some(index) = heard.index
            && let Some(cut) = sound.cut.get(index)
        {
            let gain = cut_share(heard.cut_m3s, cut.full_m3s_or_default());
            let at_ear = spot.as_ref().and_then(|spot| {
                spot.level_at(sim, ways, listener, cut.level_db_or_default(), &aside)
            });
            let audible = at_ear.is_none_or(|(at_ear, _)| at_ear > settings.threshold_db);
            if gain > 0.0 {
                loops.push(json!({
                    "kind": "cut",
                    "file": cut.file,
                    "gain": share(if audible { gain } else { 0.0 }),
                    "pitch": share(cut_pitch(heard.resistance_mpa)),
                    "level_db": at_ear.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
                    "pan": spot.as_ref().map_or(Value::Null, |spot| json!(share(spot.pan))),
                    "bus": cut.bus_or_default(),
                }));
            }
        }
        let cues = cues_json(
            &mix.cues,
            spot.as_ref(),
            sim,
            ways,
            listener,
            &aside,
            settings,
        );
        let solids = spot
            .as_ref()
            .and_then(|spot| spot.solids(sim, ways, listener, &aside));
        let place = spot.as_ref().map(|spot| spot.json(solids));
        let why = (sound.cut.is_empty()
            && sound.dump.is_none()
            && sound.spill.is_none()
            && sound.scrape.is_none())
        .then(|| {
            "the tool's `sound` block names no sound: give `cut`, `dump`, `spill` or `scrape`"
                .to_owned()
        });
        json!({
            "entity": id.0,
            "name": entity.map_or(Value::Null, |e| json!(e.name)),
            "kind": read.kind,
            "point": place.as_ref().map_or(Value::Null, |p| p.point.clone()),
            "distance_m": place.as_ref().map_or(Value::Null, |p| json!(p.distance_m)),
            "delay_s": place.as_ref().map_or(Value::Null, |p| json!(p.delay_s)),
            "solids": place.as_ref().map_or(Value::Null, |p| p.solids.clone()),
            "cut_m3s": heard.as_ref().map_or(Value::Null, |h| json!(share(h.cut_m3s))),
            "resistance_mpa": heard.as_ref().map_or(Value::Null, |h| json!(share(h.resistance_mpa))),
            "soil": heard.as_ref().and_then(|h| h.soil.clone()).map_or(Value::Null, |s| json!(s)),
            "load_m3": json!(share(read.load_m3)),
            "loops": loops,
            "cues": cues,
            "why": why,
        })
    }

    /// One actuator as the listener hears it; `None` when its sound left the world since.
    fn actuator_json(
        &mut self,
        sim: &Sim,
        ways: &mut Ways,
        id: EntityId,
        listener: VehicleListener,
        settings: &gamecraft_world::Sound,
    ) -> Option<Value> {
        let entity = sim.world().entity(id);
        let sound = entity.and_then(|e| e.actuator_sound())?.clone();
        let read = sim.actuator(id);
        // Where the joint is: its anchor at the entity's pose.
        let point = sounding_from(
            sim.world(),
            id,
            entity
                .and_then(|e| e.joint())
                .map_or([0.0; 3], |joint| joint.anchor),
        );
        let spot = Spot::of(point, listener);
        let mut aside = machine_of(sim.world(), sim, id);
        aside.extend(listener.seated_in);
        let slot = self.actuator_slot(id);
        let mix = self
            .actuators
            .get(slot)
            .cloned()
            .unwrap_or_else(|| ActuatorMix::new(id));
        let heard = mix.heard(spot.as_ref(), sim.tick());
        let mut loops: Vec<Value> = Vec::new();
        if let Some(heard) = heard.as_ref() {
            // The flow loop: by how fast the drive moves over its rated speed.
            if let Some(flow) = sound.flow.as_ref()
                && heard.flow > 0.0
            {
                let at_ear = spot.as_ref().and_then(|spot| {
                    spot.level_at(sim, ways, listener, sound.flow_level_db(), &aside)
                });
                let audible = at_ear.is_none_or(|(at_ear, _)| at_ear > settings.threshold_db);
                loops.push(json!({
                    "kind": "loop",
                    "file": flow.file,
                    "gain": share(if audible { heard.flow } else { 0.0 }),
                    "pitch": share(heard.flow.clamp(PITCH_MIN, PITCH_MAX)),
                    "level_db": at_ear.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
                    "pan": spot.as_ref().map_or(Value::Null, |spot| json!(share(spot.pan))),
                    "bus": flow.bus_or_default(),
                }));
            }
            // The strain layer: from `from` of the limit to the stall.
            if let Some(strain) = sound.strain.as_ref() {
                let gain = strain_share(heard.strain, strain.from_or_default());
                if gain > 0.0 {
                    let at_ear = spot.as_ref().and_then(|spot| {
                        spot.level_at(sim, ways, listener, strain.level_db_or_default(), &aside)
                    });
                    let audible = at_ear.is_none_or(|(at_ear, _)| at_ear > settings.threshold_db);
                    loops.push(json!({
                        "kind": "strain",
                        "file": strain.file,
                        "gain": share(if audible { gain } else { 0.0 }),
                        "pitch": 1.0,
                        "level_db": at_ear.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
                        "pan": spot.as_ref().map_or(Value::Null, |spot| json!(share(spot.pan))),
                        "bus": strain.bus_or_default(),
                    }));
                }
            }
        }
        let cues = cues_json(
            &mix.cues,
            spot.as_ref(),
            sim,
            ways,
            listener,
            &aside,
            settings,
        );
        let solids = spot
            .as_ref()
            .and_then(|spot| spot.solids(sim, ways, listener, &aside));
        let place = spot.as_ref().map(|spot| spot.json(solids));
        Some(json!({
            "entity": id.0,
            "name": entity.map_or(Value::Null, |e| json!(e.name)),
            "point": place.as_ref().map_or(Value::Null, |p| p.point.clone()),
            "distance_m": place.as_ref().map_or(Value::Null, |p| json!(p.distance_m)),
            "delay_s": place.as_ref().map_or(Value::Null, |p| json!(p.delay_s)),
            "solids": place.as_ref().map_or(Value::Null, |p| p.solids.clone()),
            "flow": heard.as_ref().map_or(Value::Null, |h| json!(share(h.flow))),
            "strain": heard.as_ref().map_or(Value::Null, |h| json!(share(h.strain))),
            "stalled": read.map_or(Value::Null, |r| json!(r.stalled)),
            "position": read.map_or(Value::Null, |r| json!(share(r.position))),
            "target": read.map_or(Value::Null, |r| json!(share(r.target))),
            "loops": loops,
            "cues": cues,
        }))
    }
}

/// Whether a tool comes to ground it does not cut: a bucket or a blade (not a body) that
/// holds nothing, lies in the ground and meets resistance, and cut nothing this tick.
pub(crate) fn scraping(
    kind: &str,
    load_m3: f64,
    cut_m3s: f64,
    depth_m: f64,
    resistance_n: f64,
) -> bool {
    kind != "body"
        && load_m3.is_finite()
        && load_m3 <= EMPTY_M3
        && cut_m3s <= 0.0
        && depth_m.is_finite()
        && depth_m > 0.0
        && resistance_n.is_finite()
        && resistance_n > 0.0
}

/// How far a drive is from a limit of its joint, as the actuator counts it: on the circle for
/// a hinge, whose angle is read -180 to 180 and wraps (a ring limited at 180 stands there
/// at -180 too), straight on for a slider. Not a number when either is not one.
fn distance_to_limit(limit: f64, position: f64, rotary: bool) -> f64 {
    if !(limit.is_finite() && position.is_finite()) {
        return f64::NAN;
    }
    let distance = position - limit;
    if rotary {
        wrap_deg_signed(distance).abs()
    } else {
        distance.abs()
    }
}

/// How far from a limit of its joint a drive still counts as at it: a few ticks' travel at
/// its rated speed, which is positive ([`near_a_limit`] sees to it).
fn reach_of(rated_speed: f64) -> f64 {
    rated_speed * DT * END_STOP_REACH_TICKS
}

/// Whether a drive is at a limit of its joint, either one: within [`reach_of`] of the lower
/// or the upper (a ring limited at -180 and 180 is at both at once, it is one stop); not
/// without limits, and not without a rated speed (no reach).
pub(crate) fn near_a_limit(
    limits: Option<[f64; 2]>,
    rotary: bool,
    position: f64,
    rated_speed: f64,
) -> bool {
    let Some([min, max]) = limits else {
        return false;
    };
    if !(rated_speed.is_finite() && rated_speed > 0.0) {
        return false;
    }
    let reach = reach_of(rated_speed);
    distance_to_limit(max, position, rotary) <= reach
        || distance_to_limit(min, position, rotary) <= reach
}

/// Whether the arrival of a drive at a limit of its joint is still kept: the drive has not
/// left the limit, by its `position` or by its `target`. A drive ordered into its stop (its
/// target at the limit or beyond it) keeps its arrival for as long as the order stands, as
/// far as the stop throws it back and it returns: a stop's chatter is no second arrival.
/// Ordered off the stop, and off it, it arrives again.
pub(crate) fn arrival_kept(
    limits: Option<[f64; 2]>,
    rotary: bool,
    position: f64,
    target: f64,
    rated_speed: f64,
) -> bool {
    near_a_limit(limits, rotary, position, rated_speed)
        || near_a_limit(limits, rotary, target, rated_speed)
}

/// Whether a drive came upon a limit of its joint at speed: within [`reach_of`] of a limit
/// ([`near_a_limit`]), moving towards that limit this tick or the one before at
/// [`END_STOP_MIN_FLOW`] of its rated speed or more. `speeds` are the speed of the tick
/// before and this tick's. A ring read at -179.9 is at its upper limit of 180.
pub(crate) fn at_a_limit(
    limits: Option<[f64; 2]>,
    rotary: bool,
    position: f64,
    speeds: [f64; 2],
    rated_speed: f64,
) -> bool {
    let Some([min, max]) = limits else {
        return false;
    };
    if !(position.is_finite() && rated_speed.is_finite() && rated_speed > 0.0) {
        return false;
    }
    let reach = reach_of(rated_speed);
    let fast = |speed: f64| speed.is_finite() && speed.abs() >= END_STOP_MIN_FLOW * rated_speed;
    let [before, now] = speeds;
    let came_to_min = |speed: f64| fast(speed) && speed < 0.0;
    let came_to_max = |speed: f64| fast(speed) && speed > 0.0;
    (distance_to_limit(min, position, rotary) <= reach && (came_to_min(before) || came_to_min(now)))
        || (distance_to_limit(max, position, rotary) <= reach
            && (came_to_max(before) || came_to_max(now)))
}

/// The volume of the heap that spills, cubic metres: what the tool held over what its walls
/// hold level, at least what a spill window lets go.
pub(crate) fn spill_volume(load_m3: f64, spilled_m3: f64, struck_m3: f64) -> f64 {
    let heap = load_m3 + spilled_m3 - struck_m3;
    if heap.is_finite() && heap > 0.0 {
        heap
    } else {
        spilled_m3 * TOOL_SPILL_TICKS
    }
}

/// What a tool held before it let `left` go that tick, cubic metres: its load now and what
/// left, at least what left.
fn volume_before(load_m3: f64, left: f64) -> f64 {
    let held = load_m3 + left;
    if held.is_finite() && held > 0.0 {
        held
    } else {
        left
    }
}

/// The one-shots on their way: when each reaches the ear, and how loud it is there; those
/// under the threshold are left out.
fn cues_json(
    cues: &[OneShot],
    spot: Option<&Spot>,
    sim: &Sim,
    ways: &mut Ways,
    listener: VehicleListener,
    aside: &[EntityId],
    settings: &gamecraft_world::Sound,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for cue in cues {
        let at_ear = spot.and_then(|spot| spot.level_at(sim, ways, listener, cue.level_db, aside));
        if at_ear.is_some_and(|(at_ear, _)| at_ear <= settings.threshold_db) {
            continue;
        }
        out.push(json!({
            "id": cue.id,
            "kind": cue.kind,
            "file": cue.file,
            "at_s": spot.map_or(Value::Null, |spot| json!(share(cue.at_s + spot.delay_s))),
            "level_db": at_ear.map_or(Value::Null, |(at_ear, _)| level(at_ear)),
            "pan": spot.map_or(Value::Null, |spot| json!(share(spot.pan))),
            "bus": cue.bus,
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::CutLoop;

    fn close(got: f64, want: f64, within: f64, what: &str) {
        assert!(
            (got - want).abs() <= within,
            "{what}: {got}, not {want} within {within}"
        );
    }

    #[test]
    fn a_cut_loop_is_whole_at_its_rate_and_nothing_at_a_sliver() {
        assert_eq!(cut_share(0.0, 0.5), 0.0);
        close(cut_share(0.25, 0.5), 0.5, 1e-12, "half the whole rate");
        assert_eq!(cut_share(0.5, 0.5), 1.0);
        assert_eq!(cut_share(5.0, 0.5), 1.0, "past its whole rate: whole");
        assert_eq!(cut_share(-1.0, 0.5), 0.0);
        assert_eq!(cut_share(f64::NAN, 0.5), 0.0);
        assert_eq!(
            cut_share(0.1, 0.0),
            0.0,
            "a loop whole at nothing is never heard"
        );
    }

    #[test]
    fn a_cut_loop_is_pitched_by_the_square_root_of_the_resistance() {
        close(
            cut_pitch(CUT_PITCH_AT_MPA),
            1.0,
            1e-12,
            "the recorded resistance",
        );
        close(
            cut_pitch(4.0),
            2.0,
            1e-12,
            "four times the resistance: an octave",
        );
        close(cut_pitch(0.3), 0.3f64.sqrt(), 1e-12, "loose sand");
        assert_eq!(cut_pitch(1.0e6), PITCH_MAX, "held at the largest rate");
        assert_eq!(cut_pitch(0.01), PITCH_MIN, "held at the least rate");
        assert_eq!(cut_pitch(0.0), 1.0);
        assert_eq!(cut_pitch(f64::NAN), 1.0);
    }

    #[test]
    fn a_one_shot_gains_ten_decibels_per_tenfold_volume() {
        close(oneshot_level(95.0, 1.0), 95.0, 1e-12, "a cubic metre");
        close(oneshot_level(95.0, 0.1), 85.0, 1e-9, "a tenth");
        close(oneshot_level(95.0, 10.0), 105.0, 1e-9, "ten cubic metres");
        close(
            oneshot_level(95.0, 0.6),
            95.0 + 10.0 * 0.6f64.plog10(),
            1e-9,
            "0.6",
        );
        // A thimble and a hill are held where they can be heard and not deafen.
        close(
            oneshot_level(95.0, 1.0e-6),
            75.0,
            1e-9,
            "a thimble counts as a hundredth",
        );
        close(
            oneshot_level(95.0, 1.0e6),
            105.0,
            1e-9,
            "a hill counts as ten",
        );
        close(
            oneshot_level(95.0, f64::NAN),
            75.0,
            1e-9,
            "no volume: the least",
        );
    }

    #[test]
    fn the_strain_layer_rises_from_its_share_of_the_limit_to_the_stall() {
        assert_eq!(strain_share(0.4, 0.5), 0.0, "under `from`: nothing");
        assert_eq!(strain_share(0.5, 0.5), 0.0);
        close(strain_share(0.75, 0.5), 0.5, 1e-12, "half way");
        assert_eq!(strain_share(1.0, 0.5), 1.0, "the stall");
        assert_eq!(strain_share(1.0, 0.0), 1.0);
        close(
            strain_share(0.25, 0.0),
            0.25,
            1e-12,
            "from nothing: the strain itself",
        );
        assert_eq!(
            strain_share(0.999, 1.0),
            0.0,
            "from the stall: only the stall"
        );
        assert_eq!(strain_share(1.0, 1.0), 1.0);
        assert_eq!(strain_share(f64::NAN, 0.5), 0.0);
        assert_eq!(strain_share(0.9, f64::NAN), 0.0);
    }

    #[test]
    fn a_fade_reaches_its_target_over_its_time() {
        let step = fade_step(0.2);
        close(step, DT / 0.2, 1e-12, "a tick over the fade");
        assert_eq!(fade_step(0.0), 1.0, "no fade: at once");
        assert_eq!(fade_step(f64::NAN), 1.0);
        assert_eq!(fade_step(-1.0), 1.0);
        let mut now = 0.0;
        for _ in 0..12 {
            now = fade(now, 1.0, step);
        }
        // Twelve ticks, 0.2 s, in: each tick closes a twelfth of what is left, so 65 % of the
        // way, where a fade of 0.2 s would be whole.
        close(
            now,
            1.0 - (1.0 - DT / 0.2).ppowi(12),
            1e-12,
            "each tick a step",
        );
        assert!((now - 0.648).abs() < 0.001, "{now}");
        // Within a half a percent of its target a reading is there: no voice lingers at a
        // share of a ten-thousandth.
        assert_eq!(fade(0.997, 1.0, step), 1.0, "snaps to its target");
        assert_eq!(fade(0.004, 0.0, step), 0.0);
        assert!(
            (fade(0.99, 1.0, step) - 0.9908).abs() < 1e-3,
            "moves a step outside the snap"
        );
        assert_eq!(fade(f64::NAN, 1.0, step), 0.0, "from nothing: nothing");
        assert_eq!(fade(0.5, f64::NAN, step), 0.0);
    }

    #[test]
    fn a_drive_flows_by_its_speed_over_its_rated_one_and_not_as_it_creeps_or_hunts() {
        let far = 180.0;
        assert_eq!(flow_share(0.0, 30.0, far), 0.0);
        assert_eq!(flow_share(15.0, 30.0, far), 0.5);
        assert_eq!(flow_share(30.0, 30.0, far), 1.0);
        assert_eq!(flow_share(-30.0, 30.0, far), 1.0, "either way");
        assert_eq!(flow_share(90.0, 30.0, far), 1.0, "never more than whole");
        // The last fraction of a degree to a target is not oil through the drive.
        assert_eq!(flow_share(1.0, 30.0, far), 0.0);
        assert_eq!(
            flow_share(FLOW_SILENT_SHARE * 30.0, 30.0, far),
            FLOW_SILENT_SHARE,
            "from the share itself"
        );
        assert_eq!(flow_share(f64::NAN, 30.0, far), 0.0);
        assert_eq!(flow_share(30.0, 0.0, far), 0.0);
        // Over the last half second of its stroke at its rated speed the valve closes: at
        // 30 degrees a second that is the last 15 degrees, half way through them half the
        // flow, at the target nothing.
        assert_eq!(flow_share(30.0, 30.0, 15.0), 1.0);
        assert_eq!(flow_share(30.0, 30.0, 7.5), 0.5);
        assert_eq!(flow_share(30.0, 30.0, -7.5), 0.5, "past it, coming back");
        assert_eq!(flow_share(30.0, 30.0, 0.0), 0.0);
        // A laden ring hunting about its target, 0.6 of a degree off at a fifth of its rated
        // speed of 15: nothing left of it.
        assert_eq!(flow_share(3.15, 15.0, 0.6), 0.0);
        // No target known: the speed alone.
        assert_eq!(flow_share(30.0, 30.0, f64::NAN), 1.0);
        assert_eq!(flow_share(30.0, f64::NAN, far), 0.0);
    }

    #[test]
    fn an_empty_tool_on_ground_it_does_not_cut_scrapes_once_it_comes_there() {
        // An empty bucket in resistant ground, cutting nothing: a scrape.
        assert!(scraping("bucket", 0.0, 0.0, 0.05, 400.0));
        assert!(scraping("blade", 0.0, 0.0, 0.05, 400.0));
        // One that cuts, one that holds a load, one above the ground, one on nothing.
        assert!(!scraping("bucket", 0.0, 0.01, 0.05, 400.0));
        assert!(!scraping("bucket", 0.2, 0.0, 0.05, 400.0));
        assert!(!scraping("bucket", 0.0, 0.0, 0.0, 400.0));
        assert!(!scraping("bucket", 0.0, 0.0, 0.05, 0.0));
        // A body never scrapes: its edge is its tail.
        assert!(!scraping("body", 0.0, 0.0, 0.05, 400.0));
        // Readings that are not numbers never do.
        assert!(!scraping("bucket", f64::NAN, 0.0, 0.05, 400.0));
        assert!(!scraping("bucket", 0.0, 0.0, f64::NAN, 400.0));
        assert!(!scraping("bucket", 0.0, 0.0, 0.05, f64::NAN));
    }

    #[test]
    fn a_drive_clunks_as_it_comes_upon_a_limit_at_speed_and_not_as_it_leans_on_it() {
        let limits = Some([0.0, 90.0]);
        let at =
            |position: f64, speeds: [f64; 2]| at_a_limit(limits, false, position, speeds, 30.0);
        // Coming up to the upper limit at its speed, this tick or the one before.
        assert!(at(89.9, [30.0, 30.0]));
        assert!(at(89.9, [30.0, 0.0]), "stopped on it this tick");
        assert!(at(89.9, [0.0, 30.0]));
        // Leaning on it, still: no clunk.
        assert!(!at(90.0, [0.0, 0.0]));
        // Creeping up to it.
        assert!(!at(89.9, [2.0, 2.0]));
        // Moving away from it.
        assert!(!at(89.9, [-30.0, -30.0]));
        // The lower limit, coming down.
        assert!(at(0.1, [-30.0, -30.0]));
        assert!(!at(0.1, [30.0, 30.0]));
        // In the middle of the range, or without limits.
        assert!(!at(45.0, [30.0, 30.0]));
        assert!(!at_a_limit(None, false, 90.0, [30.0, 30.0], 30.0));
        assert!(!at(f64::NAN, [30.0, 30.0]));
        assert!(!at_a_limit(limits, false, 89.9, [30.0, 30.0], 0.0));
        // At a limit: within reach of one or the other, by the position.
        assert!(near_a_limit(limits, false, 89.9, 30.0));
        assert!(near_a_limit(limits, false, 0.2, 30.0));
        assert!(!near_a_limit(limits, false, 45.0, 30.0));
        assert!(!near_a_limit(None, false, 45.0, 30.0));
        assert!(
            !near_a_limit(limits, false, 90.0, 0.0),
            "no speed, no reach"
        );
        // A ring limited at 180 and -180: one stop, which its angle wraps around; a slider's
        // position does not.
        let ring = Some([-180.0, 180.0]);
        assert!(near_a_limit(ring, true, -179.95, 15.0));
        assert!(near_a_limit(ring, true, 179.95, 15.0));
        assert!((distance_to_limit(-180.0, 179.95, true) - 0.05).abs() < 1e-9);
        assert!(distance_to_limit(-180.0, 179.95, false) > 350.0);
        // Coming up to 180, read as -179.9 just after the wrap: an arrival.
        assert!(at_a_limit(ring, true, -179.9, [15.0, 15.0], 15.0));
        // Coming down to -180, read as 179.9 just before the wrap: an arrival too.
        assert!(at_a_limit(ring, true, 179.9, [-15.0, -15.0], 15.0));
        // On the stop, still: nothing.
        assert!(!at_a_limit(ring, true, -179.9, [0.0, 0.0], 15.0));
        assert!(distance_to_limit(180.0, -179.9, true) < 0.11);
        assert!(distance_to_limit(180.0, f64::NAN, true).is_nan());
        // The arrival is kept while the drive is at the limit or ordered into it: thrown back
        // by the stop and returning is no second arrival. Ordered off it, and off it: a new
        // one.
        let kept = |position: f64, target: f64| arrival_kept(limits, false, position, target, 30.0);
        assert!(kept(90.0, 90.0), "on it, ordered into it");
        assert!(kept(88.0, 90.0), "thrown back, still ordered into it");
        assert!(kept(89.9, 45.0), "on it, though ordered off it");
        assert!(!kept(45.0, 45.0), "off it, ordered off it");
        assert!(
            kept(f64::NAN, 90.0),
            "ordered into it: kept, wherever it reads"
        );
        assert!(!arrival_kept(None, false, 90.0, 90.0, 30.0));
        assert!(
            arrival_kept(ring, true, -179.0, 180.0, 15.0),
            "a ring's wrap"
        );
    }

    #[test]
    fn a_dump_sounds_once_however_long_it_lets_go_and_a_spill_by_its_heap() {
        assert_eq!(dump_ticks("bucket"), TOOL_DUMP_TICKS as u64);
        assert_eq!(dump_ticks("body"), TOOL_BODY_DUMP_TICKS as u64);
        assert_eq!(dump_ticks("blade"), TOOL_DUMP_TICKS as u64);
        close(
            volume_before(0.1, 0.03),
            0.13,
            1e-12,
            "what it holds and what left",
        );
        close(
            volume_before(0.0, 0.03),
            0.03,
            1e-12,
            "the last of a load: what left",
        );
        close(
            volume_before(f64::NAN, 0.03),
            0.03,
            1e-12,
            "no reading: what left",
        );
        close(
            spill_volume(0.5, 0.02, 0.4),
            0.12,
            1e-12,
            "the heap over the walls",
        );
        close(
            spill_volume(0.1, 0.02, 0.4),
            0.02 * TOOL_SPILL_TICKS,
            1e-12,
            "no heap read",
        );
        assert_eq!(cut_loop_for_sound(), ());
    }

    fn cut_loop_for_sound() {
        let sand = CutLoop {
            file: "assets/s/sand.wav".into(),
            soil: Some("sand".into()),
            full_m3s: None,
            level_db: None,
            bus: None,
        };
        let bare = CutLoop {
            file: "assets/s/any.wav".into(),
            soil: None,
            full_m3s: None,
            level_db: None,
            bus: None,
        };
        let sound = ToolSound {
            cut: vec![sand, bare],
            ..ToolSound::default()
        };
        assert_eq!(cut_loop_for(&sound, "sand"), Some(0));
        assert_eq!(
            cut_loop_for(&sound, "clay"),
            Some(1),
            "a soil no loop names"
        );
        assert_eq!(cut_loop_for(&ToolSound::default(), "sand"), None);
    }
}
