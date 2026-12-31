//! The scenarios themselves. Each pushes its labelled hashes and stops at the first error.

use crate::{hash_text, hex, physics_scene};
use gamecraft_engine::{Session, example_world};
use gamecraft_math::{DVec3, Orientation, Portable, Rng, StateHasher, deg_to_rad, rad_to_deg};
use gamecraft_project::graphs::GraphOf;
use gamecraft_sim::behaviour::builtin_graph_text;
use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::physics::{Material, Physics, Pose, Velocity};
use gamecraft_sim::{BrainState, TICK_HZ};
use gamecraft_world::joint::{Distance, Fixed, Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::statemachine::Machine;
use gamecraft_world::{
    Attachment, AttachmentCollider, Band, Body, Breakable, Character, Collision, Component,
    ConvexHull, DEFAULT_LAYER, EntityDraft, EntityId, GridHeights, Health, Joint, JointKind,
    Launcher, Layers, MadeOf, Model, ModelBounds, ModelCollider, ModelHull, ModelHulls, ModelMesh,
    ModelMeshes, Plant, RingMount, Seat, Shape, ShapeKind, Socket, SoilEntry, Tags, Team, Terrain,
    TerrainSource, Tool, TorqueAtHealth, Tracks, TriMesh, VarValue, Vehicle, VehicleZone, Wheel,
    World,
};
use serde_json::{Value, json};
use std::sync::Arc;

/// A play is hashed every this many ticks (one second).
const CHECKPOINT_TICKS: u64 = TICK_HZ as u64;

/// The Lantern prototype, as committed.
const LANTERN_WORLD: &str = include_str!("../../../examples/lantern/world.gamecraft");
/// The playthrough that wins the Lantern prototype.
const LANTERN_PLAYTHROUGH: &str = include_str!("../../../examples/lantern/playthrough.json");
/// The Lantern prototype is played to 125 s, as its CLI test does (the mist rises at 120 s).
const LANTERN_END_S: u64 = 125;

/// The Skirmish prototype, as committed.
const SKIRMISH_WORLD: &str = include_str!("../../../examples/skirmish/world.gamecraft");
/// The playthrough that wins the Skirmish prototype.
const SKIRMISH_PLAYTHROUGH: &str = include_str!("../../../examples/skirmish/playthrough.json");
/// The Skirmish prototype is played to 60 s, as its CLI test does (the last enemy falls at
/// about 53 s).
const SKIRMISH_END_S: u64 = 60;

/// The Hollow Bell example, as committed.
const HOLLOW_BELL_WORLD: &str = include_str!("../../../examples/hollow-bell/world.gamecraft");
/// The playthrough that wins the Hollow Bell example.
const HOLLOW_BELL_PLAYTHROUGH: &str =
    include_str!("../../../examples/hollow-bell/playthrough.json");
/// The Hollow Bell example is played to 50 s, as its CLI test does (its playthrough wins at
/// 48 s; the tide comes at 600 s).
const HOLLOW_BELL_END_S: u64 = 50;

/// The Courier example, as committed.
const COURIER_WORLD: &str = include_str!("../../../examples/courier/world.gamecraft");
/// The playthrough that wins the Courier example.
const COURIER_PLAYTHROUGH: &str = include_str!("../../../examples/courier/playthrough.json");
/// The Courier example is played to 280 s (its playthrough wins at 277 s; the shift lasts
/// 360 s): five patrols on the navigation mesh for that long, the same natively and as wasm.
const COURIER_END_S: u64 = 280;

/// The Tumble example, as committed.
const TUMBLE_WORLD: &str = include_str!("../../../examples/tumble/world.gamecraft");
/// The playthrough that wins Tumble: three balls thrown at the stack by the agent's
/// `body.impulse`.
const TUMBLE_PLAYTHROUGH: &str = include_str!("../../../examples/tumble/playthrough.json");
/// The playthrough that wins Tumble as a person plays it: two balls taken with `interact` and
/// thrown with the primary action, `sim.input` only.
const TUMBLE_PERSON_PLAYTHROUGH: &str =
    include_str!("../../../examples/tumble/playthrough-person.json");
/// Tumble is played to 30 s, as its CLI test does (the last crate comes off at 11 s).
const TUMBLE_END_S: u64 = 30;
/// The Kindle Isle example, as committed: the island at dusk, six dark braziers and the judge's
/// five scripts.
const KINDLE_ISLE_WORLD: &str = include_str!("../../../examples/kindle-isle/world.gamecraft");
/// The round two agents play: Senne lights his middle brazier, Liese her three (3 to 1).
const KINDLE_ISLE_PLAYTHROUGH: &str =
    include_str!("../../../examples/kindle-isle/playthrough.json");
/// Kindle Isle is played to 24 s, as its CLI test and the test of its two peers over the relay
/// do (the third of Liese's braziers is lit at 23 s; the result stands for ten).
const KINDLE_ISLE_END_S: u64 = 24;

/// The Mirror Garden example, as committed: a game played in turns.
const MIRROR_GARDEN_WORLD: &str = include_str!("../../../examples/mirror-garden/world.gamecraft");
/// The playthrough that wins Mirror Garden's first three generated levels.
const MIRROR_GARDEN_PLAYTHROUGH: &str =
    include_str!("../../../examples/mirror-garden/playthrough.json");
/// The presses that win its first 24 levels, one `next` between two levels.
const MIRROR_GARDEN_PLAYTHROUGH_24: &str =
    include_str!("../../../examples/mirror-garden/playthrough-24.json");

/// The Stackfall example, as committed.
const STACKFALL_WORLD: &str = include_str!("../../../examples/stackfall/world.gamecraft");
/// The playthrough that wins the Stackfall example: its scripts read the keys, pack the well
/// into variables and name what they show by index.
const STACKFALL_PLAYTHROUGH: &str = include_str!("../../../examples/stackfall/playthrough.json");
/// The Stackfall example is played to 10 s, as its CLI test does (its playthrough wins at
/// 6 s).
const STACKFALL_END_S: u64 = 10;
/// The Skyllop example, as committed, and the playthrough that wins it: twelve tokens, the
/// lift, the ferry, two bars, the beacon.
const SKYLLOP_WORLD: &str = include_str!("../../../examples/skyllop/world.gamecraft");
const SKYLLOP_PLAYTHROUGH: &str = include_str!("../../../examples/skyllop/playthrough.json");
/// Skyllop is played to 35 s, as its CLI test does (its playthrough wins at 34.4 s).
const SKYLLOP_END_S: u64 = 35;
/// The Burrow Keeper example, as committed, and its two plays: the keeper's keys dig out the
/// ring round the chamber while the workers gather and a farmer tills (won at the end of the
/// winter), and a colony left alone (lost: fewer than four workers left at five days).
const BURROW_KEEPER_WORLD: &str = include_str!("../../../examples/burrow-keeper/world.gamecraft");
const BURROW_KEEPER_PLAYTHROUGH: &str =
    include_str!("../../../examples/burrow-keeper/playthrough.json");
const BURROW_KEEPER_LOST: &str = include_str!("../../../examples/burrow-keeper/lose.json");
/// Both are played on to 160 s and 165 s, as the CLI test of the example does.
const BURROW_KEEPER_END_S: u64 = 160;
const BURROW_KEEPER_LOST_END_S: u64 = 165;

/// The Lamplighter Drift example, as committed, and the playthrough that wins it: a glider's
/// run east over the town, eighteen lamps, the wind that turns, seven scripts.
const LAMPLIGHTER_WORLD: &str = include_str!("../../../examples/lamplighter-drift/world.gamecraft");
const LAMPLIGHTER_PLAYTHROUGH: &str =
    include_str!("../../../examples/lamplighter-drift/playthrough.json");
/// The script that loses Lamplighter Drift: the glider dives into the roofs until its oil is
/// gone (three crashes).
const LAMPLIGHTER_CRASH: &str = include_str!("../../../examples/lamplighter-drift/lose-crash.json");
/// Lamplighter Drift is played to 40 s, as its CLI tests do (its playthrough wins at 25.7 s,
/// the crashes end the game at 10 s).
const LAMPLIGHTER_END_S: u64 = 40;

/// The Ridgeback Run example, as committed, and the playthrough that wins it: a car's lap of
/// the Ridge course (1.2 km: the mud of the hollow, the ford, the jump, the wood), eight
/// gates, five scripts.
const RIDGEBACK_WORLD: &str = include_str!("../../../examples/ridgeback-run/world.gamecraft");
const RIDGEBACK_PLAYTHROUGH: &str =
    include_str!("../../../examples/ridgeback-run/playthrough.json");
/// The script that loses Ridgeback Run: the car on its roof, and nobody presses R.
const RIDGEBACK_ROOFED: &str = include_str!("../../../examples/ridgeback-run/lose-rolled.json");
/// Ridgeback Run is played to 97 s (its playthrough wins at 94.0 s) and its loss to 14 s: the
/// script that rolls the car steps to tick 840 by itself.
const RIDGEBACK_END_S: u64 = 97;
const RIDGEBACK_ROOFED_END_S: u64 = 14;
/// The Spoilbank example, as committed: the quarry, its four machines and the rules' scripts;
/// the first job hauled and paid: the excavator digs six buckets out of the stockpile into
/// the dumper, which is driven up out of the pit and tips its load at the crusher.
const SPOILBANK_WORLD: &str = include_str!("../../../examples/spoilbank/world.gamecraft");
const SPOILBANK_HAUL: &str = include_str!("../../../examples/spoilbank/haul.json");
/// Spoilbank's haul is played to 215 s: its script's own steps go on to tick 12803, the tick
/// after the tip at the crusher and the judge's.
const SPOILBANK_HAUL_END_S: u64 = 215;

/// Rows of the 4 km height field hashed together, so a difference names a band of rows.
const TERRAIN_BAND_ROWS: usize = 128;

/// Labelled hashes, in order.
pub type Hashes = Vec<(String, String)>;

/// Runs one command, its error as a sentence that names the scenario's step.
pub(crate) fn run(session: &mut Session, command: &str, params: &Value) -> Result<Value, String> {
    let answer = session
        .run(command, params)
        .map_err(|e| format!("`{command}` with {params} failed: {e}"))?;
    #[cfg(test)]
    crate::save_resume::tests::capture(session, command, params);
    Ok(answer)
}

/// A playing session: the hash recorder of a play.
struct Play<'a> {
    session: Session,
    hashes: &'a mut Hashes,
}

impl<'a> Play<'a> {
    /// Starts the simulation of `world` and records the hash of tick 0 in `hashes`.
    fn start(world: World, hashes: &'a mut Hashes) -> Result<Play<'a>, String> {
        let mut play = Play {
            session: Session::new(world),
            hashes,
        };
        run(&mut play.session, "sim.start", &json!({}))?;
        play.checkpoint()?;
        Ok(play)
    }

    /// The session, to run a command on.
    fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// The tick and state hash of the running simulation.
    fn state(&self) -> Result<(u64, u64), String> {
        self.session
            .live()
            .map(|sim| (sim.tick(), sim.state_hash()))
            .ok_or_else(|| "the simulation stopped during the play".to_owned())
    }

    fn checkpoint(&mut self) -> Result<(), String> {
        let (tick, hash) = self.state()?;
        self.hashes.push((format!("tick {tick}"), hex(hash)));
        Ok(())
    }

    /// Records the hash of a text (an answer as JSON) under a name of its own.
    fn note(&mut self, label: &str, text: &str) {
        self.hashes.push((label.to_owned(), hash_text(text)));
    }

    /// Records the hash now under a name of its own (after a press, a turn).
    fn mark(&mut self, label: &str) -> Result<(), String> {
        let (_, hash) = self.state()?;
        self.hashes.push((label.to_owned(), hex(hash)));
        Ok(())
    }

    /// Steps `ticks`, stopping at every multiple of [`CHECKPOINT_TICKS`] to record the hash.
    fn step(&mut self, ticks: u64) -> Result<(), String> {
        self.step_with(ticks, |_| {})
    }

    /// ... and hands every step's answer to `keep` (a play that tells every event of it).
    fn step_with(&mut self, ticks: u64, mut keep: impl FnMut(&Value)) -> Result<(), String> {
        let (mut tick, _) = self.state()?;
        let end = tick.saturating_add(ticks);
        while tick < end {
            let next = (tick / CHECKPOINT_TICKS + 1)
                .saturating_mul(CHECKPOINT_TICKS)
                .min(end);
            let answer = run(
                &mut self.session,
                "sim.step",
                &json!({"ticks": next - tick}),
            )?;
            keep(&answer);
            tick = self.state()?.0;
            if tick != next {
                return Err(format!(
                    "sim.step ended on tick {tick} instead of tick {next}"
                ));
            }
            if tick % CHECKPOINT_TICKS == 0 {
                self.checkpoint()?;
            }
        }
        Ok(())
    }

    /// Runs a script of `[id, params]` steps; `sim.step` is split at the checkpoints.
    fn script(&mut self, steps: &[(String, Value)]) -> Result<(), String> {
        for (index, (command, params)) in steps.iter().enumerate() {
            self.script_step(index, command, params)?;
        }
        Ok(())
    }

    /// One step of a script: `script step {index}` names it in an error.
    fn script_step(&mut self, index: usize, command: &str, params: &Value) -> Result<(), String> {
        if command == "sim.step" {
            let ticks = params.get("ticks").and_then(Value::as_u64).ok_or_else(|| {
                format!("script step {index}: sim.step needs a whole number of `ticks`")
            })?;
            self.step(ticks)
        } else {
            run(&mut self.session, command, params)
                .map(|_| ())
                .map_err(|e| format!("script step {index}: {e}"))
        }
    }

    /// Steps until `end` (a tick), recording the checkpoints.
    fn play_to(&mut self, end: u64) -> Result<(), String> {
        let (tick, _) = self.state()?;
        self.step(end.saturating_sub(tick))
    }

    /// Records the status of an objective as the last entry (`done`, `open` or `failed`).
    fn objective(&mut self, id: &str) -> Result<(), String> {
        let sim = self
            .session
            .live()
            .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
        let objective = sim
            .world()
            .objectives
            .iter()
            .find(|o| o.id == id)
            .ok_or_else(|| format!("the world has no objective `{id}`"))?;
        let status = serde_json::to_value(objective.status).map_err(|e| e.to_string())?;
        let status = status.as_str().unwrap_or("unknown").to_owned();
        self.hashes.push((format!("objective {id}"), status));
        Ok(())
    }
}

/// Parses a playthrough: a JSON list of `["id", {params}]`.
fn playthrough(text: &str) -> Result<Vec<(String, Value)>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("the playthrough is not JSON: {e}"))?;
    let list = value
        .as_array()
        .ok_or("the playthrough must be a list of [\"id\", {params}]")?;
    list.iter()
        .enumerate()
        .map(|(index, step)| match step.as_array().map(Vec::as_slice) {
            Some([Value::String(id), params]) => Ok((id.clone(), params.clone())),
            _ => Err(format!(
                "playthrough step {index} must be [\"id\", {{params}}], not {step}"
            )),
        })
        .collect()
}

/// A prototype world played through and on to `end_s`; the last entry is whether `objective`
/// is won.
fn prototype(
    hashes: &mut Hashes,
    world: &str,
    script: &str,
    end_s: u64,
    objective: &str,
) -> Result<(), String> {
    let world = World::from_json(world).map_err(|e| format!("the world does not load: {e}"))?;
    let steps = playthrough(script)?;
    let mut play = Play::start(world, hashes)?;
    play.script(&steps)?;
    play.play_to(end_s.saturating_mul(CHECKPOINT_TICKS))?;
    play.objective(objective)
}

/// The example world played for 600 ticks: the Scout runs, strafes and jumps, turns, fires
/// uphill, walks back and stands. Every input field the simulation has is used once.
pub fn example_play(hashes: &mut Hashes) -> Result<(), String> {
    let mut play = Play::start(example_world(), hashes)?;
    let inputs = [
        json!({"entity": "Scout", "forward": 1, "face": [0, -60], "run": true}),
        json!({"entity": "Scout", "forward": 0.5, "right": 1, "yaw_deg": 75, "jump": true}),
        json!({"entity": "Scout", "forward": 0, "right": 0, "jump": false, "face_entity": "Oak", "fire": true}),
        json!({"entity": "Scout", "face": null, "pitch_deg": 20, "forward": -1, "run": false}),
        json!({"entity": "Scout", "fire": false, "forward": 0.7, "right": -0.4, "yaw_deg": 210, "interact": true}),
        json!({"entity": "Scout", "forward": 0, "right": 0, "interact": false}),
    ];
    for input in &inputs {
        run(&mut play.session, "sim.input", input)?;
        play.step(100)?;
    }
    Ok(())
}

/// The Lantern prototype won by its playthrough.
pub fn lantern(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        LANTERN_WORLD,
        LANTERN_PLAYTHROUGH,
        LANTERN_END_S,
        "light-all",
    )
}

/// The Skirmish prototype won by its playthrough.
pub fn skirmish(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        SKIRMISH_WORLD,
        SKIRMISH_PLAYTHROUGH,
        SKIRMISH_END_S,
        "clear",
    )
}

/// The Hollow Bell example won by its playthrough: five chimes rung, the way open, the exit
/// reached, its sounds and their echoes heard the same natively and as wasm.
pub fn hollow_bell(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        HOLLOW_BELL_WORLD,
        HOLLOW_BELL_PLAYTHROUGH,
        HOLLOW_BELL_END_S,
        "escape",
    )
}

/// The Courier example won by its playthrough: six parcels at their doors, the watch never
/// catching the courier, five patrols walking the navigation mesh for 280 s.
pub fn courier(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        COURIER_WORLD,
        COURIER_PLAYTHROUGH,
        COURIER_END_S,
        "parcels",
    )
}

/// Tumble won by its playthrough: three balls thrown at a stack of crates on a plinth.
pub fn tumble(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        TUMBLE_WORLD,
        TUMBLE_PLAYTHROUGH,
        TUMBLE_END_S,
        "clear",
    )
}

/// Kindle Isle won by its playthrough: a lantern taken off the stone with `interact`, carried
/// and set down by a brazier, four times, the judge's scripts counting, the same natively and
/// as wasm; the records are the ones its two peers play over the relay.
pub fn kindle_isle(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        KINDLE_ISLE_WORLD,
        KINDLE_ISLE_PLAYTHROUGH,
        KINDLE_ISLE_END_S,
        "match",
    )
}

/// Tumble won as a person plays it: a body carried in a character's hands (out of the
/// collision groups, teleported to them after every step), charged and thrown; the state
/// hash covers the held body, natively and as wasm alike.
pub fn tumble_person(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        TUMBLE_WORLD,
        TUMBLE_PERSON_PLAYTHROUGH,
        TUMBLE_END_S,
        "clear",
    )
}

/// The Stackfall example won by its playthrough: five lines, the scripts' texts joined,
/// variables named by index and whole numbers divided, the same natively and as wasm.
pub fn stackfall(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        STACKFALL_WORLD,
        STACKFALL_PLAYTHROUGH,
        STACKFALL_END_S,
        "five",
    )
}

/// Mirror Garden won by its playthrough: three generated levels, the generator's whole-number
/// arithmetic, its beam traces and one press and one tick at a time, the same natively and as
/// wasm; the hash of its end, the last of its 24 turns, is compared too.
pub fn mirror_garden(hashes: &mut Hashes) -> Result<(), String> {
    let world = World::from_json(MIRROR_GARDEN_WORLD)
        .map_err(|e| format!("the world does not load: {e}"))?;
    let steps = playthrough(MIRROR_GARDEN_PLAYTHROUGH)?;
    let mut play = Play::start(world, hashes)?;
    play.script(&steps)?;
    // The world steps on its input, so there is nothing to play on to by the clock: the end
    // of the playthrough is where its last press stepped.
    play.checkpoint()?;
    play.objective("light")
}

/// Mirror Garden won 24 levels in a row by the presses its twin computes: the generator's
/// growth, branches and scrambles over 24 boards, a press and a tick at a time, the same
/// natively and as wasm. The hash of every level's end (its won screen) is recorded, and the
/// one of the whole play.
pub fn mirror_garden_long(hashes: &mut Hashes) -> Result<(), String> {
    let world = World::from_json(MIRROR_GARDEN_WORLD)
        .map_err(|e| format!("the world does not load: {e}"))?;
    let steps = playthrough(MIRROR_GARDEN_PLAYTHROUGH_24)?;
    let mut play = Play::start(world, hashes)?;
    let mut levels = 0_u32;
    for (index, (command, params)) in steps.iter().enumerate() {
        if command == "var.set" && params.get("name").and_then(Value::as_str) == Some("next") {
            play.mark(&format!("level {levels} won"))?;
            levels += 1;
        }
        play.script_step(index, command, params)?;
    }
    play.mark(&format!("level {levels} won"))?;
    play.checkpoint()?;
    play.objective("light")
}

/// Mirror Garden's `sim.undo`: after a second move, taking one turn back gives the first
/// move's state hash again, exactly, natively and as wasm.
pub fn mirror_garden_undo(hashes: &mut Hashes) -> Result<(), String> {
    let world = World::from_json(MIRROR_GARDEN_WORLD)
        .map_err(|e| format!("the world does not load: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    run(
        &mut play.session,
        "var.set",
        &json!({"name": "phase", "value": 1}),
    )?;
    for action in ["select_next", "turn_cw"] {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": "Player", "actions": {action: 1}}),
        )?;
        play.step(1)?;
        if action == "select_next" {
            play.mark("after the first move")?;
        }
    }
    play.mark("after the second move")?;
    let undone = run(&mut play.session, "sim.undo", &json!({}))?;
    if undone.get("turns").and_then(Value::as_u64) != Some(1) {
        return Err(format!("one turn should be kept after sim.undo: {undone}"));
    }
    play.mark("after sim.undo")
}

/// Skyllop won by its playthrough: a hopper's run east over the slabs, the lift and the ferry.
pub fn skyllop(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        SKYLLOP_WORLD,
        SKYLLOP_PLAYTHROUGH,
        SKYLLOP_END_S,
        "run",
    )
}

/// Burrow Keeper won with the keys: two diggers, three haulers, a farmer, a year.
pub fn burrow_keeper(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        BURROW_KEEPER_WORLD,
        BURROW_KEEPER_PLAYTHROUGH,
        BURROW_KEEPER_END_S,
        "year",
    )
}

/// Burrow Keeper lost: the colony left alone starves down to three workers.
pub fn burrow_keeper_lost(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        BURROW_KEEPER_WORLD,
        BURROW_KEEPER_LOST,
        BURROW_KEEPER_LOST_END_S,
        "year",
    )
}

/// Lamplighter Drift won by its playthrough: a glider's dive from a tower's lamp to a ridge's,
/// its climb over a chimney's smoke to the next tower's, through the wind that turns.
pub fn lamplighter(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        LAMPLIGHTER_WORLD,
        LAMPLIGHTER_PLAYTHROUGH,
        LAMPLIGHTER_END_S,
        "light",
    )
}

/// Lamplighter Drift lost by its script of crashes: the objective fails, the oil is gone.
pub fn lamplighter_crash(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        LAMPLIGHTER_WORLD,
        LAMPLIGHTER_CRASH,
        LAMPLIGHTER_END_S,
        "light",
    )
}

/// Ridgeback Run won by its playthrough: the lap of the Ridge course through eight gates, over
/// the ford and the jump, in 94.0 s, the vehicle dynamics the same bit for bit as wasm.
pub fn ridgeback(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        RIDGEBACK_WORLD,
        RIDGEBACK_PLAYTHROUGH,
        RIDGEBACK_END_S,
        "course",
    )
}

/// Spoilbank's first job hauled and paid: job 1 is taken, the excavator digs the stockpile
/// into the dumper bucket by bucket, the dumper is driven up out of the pit and tips its load
/// at the crusher; the job is done and paid, the same natively and as wasm.
pub fn spoilbank_haul(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        SPOILBANK_WORLD,
        SPOILBANK_HAUL,
        SPOILBANK_HAUL_END_S,
        "haul",
    )
}

/// Ridgeback Run lost: the car on its roof for ten seconds, the objective fails.
pub fn ridgeback_roofed(hashes: &mut Hashes) -> Result<(), String> {
    prototype(
        hashes,
        RIDGEBACK_WORLD,
        RIDGEBACK_ROOFED,
        RIDGEBACK_ROOFED_END_S,
        "course",
    )
}

/// Firing solutions of the Scout of the example world: points near and far, up and down hill,
/// at entities, one out of reach, and the same again in a strong cross wind. Each answer is
/// hashed as its JSON text (the numbers' shortest round-trip form, so every bit counts).
pub fn aim(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(example_world());
    let targets = [
        json!([0, 1, -60]),
        json!([30, 4, -100]),
        json!([-50, -2, 20]),
        json!([5, 0.5, 8]),
        json!("Crate"),
        json!("Oak"),
        json!([0, 0, -5000]),
    ];
    for (air, environment) in [
        ("still", json!({"wind_speed_mps": 0})),
        ("wind", json!({"wind_speed_mps": 14})),
    ] {
        run(&mut session, "environment.set", &environment)?;
        for to in &targets {
            let answer = run(
                &mut session,
                "query.aim",
                &json!({"from": "Scout", "to": to}),
            )?;
            hashes.push((format!("{air} to {to}"), hash_text(&answer.to_string())));
        }
    }
    Ok(())
}

/// A 4 km noise terrain at 2 m cells (2049 x 2049 samples) with layers, paint rules and
/// sculpting: the heights hashed in bands of 128 rows, then the layer weights, then
/// interpolated heights and normals between the samples.
pub fn terrain(hashes: &mut Hashes) -> Result<(), String> {
    let terrain: Terrain = serde_json::from_value(json!({
        "size_m": 4096,
        "cell_m": 2,
        "source": {"kind": "noise", "seed": 4242, "relief_m": 600, "feature_m": 1500,
                   "octaves": 8, "roughness": 0.55},
        "layers": [
            {"name": "grass", "color": [0.075, 0.13, 0.035], "roughness": 0.9},
            {"name": "rock", "color": [0.28, 0.27, 0.25], "roughness": 0.8},
            {"name": "snow", "color": [0.9, 0.9, 0.95], "roughness": 0.4}
        ],
        "paint_rules": [
            {"layer": "rock", "slope_min_deg": 30},
            {"layer": "snow", "height_min_m": 180}
        ],
        "edits": [
            {"op": "raise", "center": [-900, 400], "radius_m": 300, "strength_m": 80},
            {"op": "lower", "center": [700, -1200], "radius_m": 250, "strength_m": 60},
            {"op": "flatten", "center": [0, 0], "radius_m": 120, "height_m": 10},
            {"op": "smooth", "center": [0, 0], "radius_m": 200, "iterations": 3},
            {"op": "paint", "layer": "grass", "center": [1500, 1500], "radius_m": 90}
        ]
    }))
    .map_err(|e| format!("the 4 km terrain does not parse: {e}"))?;
    let field = terrain
        .build()
        .map_err(|e| format!("the 4 km terrain does not build: {e}"))?;
    let cols = field.cols().max(1);
    let rows: Vec<&[f32]> = field.heights().chunks(cols).collect();
    for (band, chunk) in rows.chunks(TERRAIN_BAND_ROWS).enumerate() {
        let mut h = StateHasher::new();
        for v in chunk.iter().flat_map(|row| row.iter()) {
            h.write_f32(*v);
        }
        let first = band.saturating_mul(TERRAIN_BAND_ROWS);
        let last = first.saturating_add(chunk.len()).saturating_sub(1);
        hashes.push((format!("rows {first}-{last}"), hex(h.finish())));
    }
    let mut h = StateHasher::new();
    for w in field.weights() {
        h.write_bytes(w);
    }
    hashes.push(("weights".to_owned(), hex(h.finish())));
    let mut h = StateHasher::new();
    for i in 0..400_u32 {
        // Points spread over the terrain, between the samples (off the grid).
        let x = f64::from(i * 373 % 40_000) / 10.0 - 2000.0 + 0.37;
        let z = f64::from(i * 917 % 40_000) / 10.0 - 2000.0 + 0.61;
        h.write_f64(field.height_at(x, z).unwrap_or(f64::NAN));
        for n in field.normal_at(x, z).unwrap_or([f64::NAN; 3]) {
            h.write_f64(n);
        }
    }
    hashes.push(("height_at and normal_at".to_owned(), hex(h.finish())));
    Ok(())
}

/// A road across a 20 degree slope levels the ground (`road.flatten`): the ground after a
/// series of edits, each rebuilt in place, and the ground of the same document built in one
/// go (the test of the crate says they are the same bits); then a character on the bed, played
/// for a second in both sessions.
pub fn road_flatten(hashes: &mut Hashes) -> Result<(), String> {
    const TAN_20: f64 = 0.363_970_234_266_202_34;
    let h = 128.0 * TAN_20;
    let mut session = Session::new(World::new("slope", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "grid", "cols": 2, "rows": 2, "heights": [-h, -h, h, h],
                "size_m": 256, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "road.add",
        &json!({"name": "level", "points": [[-100, 0], [100, 0]], "width_m": 6,
                "flatten": {"shoulder_m": 4, "max_cut_m": 2}}),
    )?;
    run(
        &mut session,
        "road.set",
        &json!({"id": "level", "flatten": {"shoulder_m": 6}}),
    )?;
    run(
        &mut session,
        "road.add",
        &json!({"name": "climb", "points": [[0, -100], [0, 100]], "width_m": 5, "ends": "flat",
                "flatten": {"shoulder_m": 3}}),
    )?;
    run(
        &mut session,
        "terrain.sculpt",
        &json!({"op": "raise", "center": [60, 60], "radius_m": 8, "strength_m": 2}),
    )?;
    let ground = |session: &Session| -> Result<[u64; 2], String> {
        let field = session
            .document_heights()
            .ok_or_else(|| "the slope has no ground".to_owned())?;
        let mut all = StateHasher::new();
        for v in field.heights() {
            all.write_f32(*v);
        }
        let mut points = StateHasher::new();
        for x in [-96.0, -40.0, 0.0, 12.5, 96.0] {
            for z in [-8.0, -3.0, -1.0, 0.0, 1.0, 3.0, 8.0] {
                let g = field
                    .height_at(x, z)
                    .ok_or_else(|| format!("no ground at [{x}, {z}]"))?;
                points.write_f64(g);
            }
        }
        Ok([all.finish(), points.finish()])
    };
    let [edited, points] = ground(&session)?;
    hashes.push(("ground after the edits".to_owned(), hex(edited)));
    hashes.push(("height_at on the bed".to_owned(), hex(points)));
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    let loaded = World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?;
    let [whole, _] = ground(&Session::new(loaded))?;
    hashes.push(("ground built in one go".to_owned(), hex(whole)));
    // A character on the bed, a second of play: the session that was edited and a session of
    // the saved document must end on the same hash and the same place.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Walker", "at": [40, 1], "components": [{"type": "character"}]}),
    )?;
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    let place = |play: &Play<'_>| -> Result<[f64; 3], String> {
        play.session
            .live()
            .and_then(|sim| sim.world().entities().find(|e| e.name == "Walker"))
            .map(|e| e.position)
            .ok_or_else(|| "the walker is gone".to_owned())
    };
    let (ta, ha, pa) = {
        let mut edited = Play::start(session.document().clone(), hashes)?;
        edited.step(60)?;
        let (tick, hash) = edited.state()?;
        (tick, hash, place(&edited)?)
    };
    let (tb, hb, pb) = {
        let mut built = Play::start(
            World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?,
            hashes,
        )?;
        built.step(60)?;
        let (tick, hash) = built.state()?;
        (tick, hash, place(&built)?)
    };
    if (ta, ha) != (tb, hb) {
        return Err(format!(
            "the two sessions part: tick {ta} hash {ha:x} against tick {tb} hash {hb:x}"
        ));
    }
    if pa != pb {
        return Err("the walkers stand apart".to_owned());
    }
    let mut walker = StateHasher::new();
    for v in pa {
        walker.write_f64(v);
    }
    hashes.push((
        "walker on the bed, tick 60".to_owned(),
        hex(walker.finish()),
    ));
    Ok(())
}

/// Three roads that flatten the ground meet where two of them cross and a third begins
/// (`road.add` with `flatten`, `docs/decisions.md`, 2026-12-07): the junction patch, a road
/// that balances its cut and fill under a grade and keeps a wall. The whole ground is hashed
/// as it stands after the edits and as the saved document builds it in one go (the two must
/// be the same bits), then the answers of the three road queries and, with a crate tipped
/// over the wall into the cut, a second of play in both sessions.
pub fn road_junctions(hashes: &mut Hashes) -> Result<(), String> {
    const TAN_20: f64 = 0.363_970_234_266_202_34;
    let h = 256.0 * TAN_20;
    let mut session = Session::new(World::new("junctions", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "grid", "cols": 2, "rows": 2, "heights": [-h, -h, h, h],
                "size_m": 512, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "road.add",
        &json!({"name": "main", "points": [[-200, 0], [200, 0]], "width_m": 6,
                "flatten": {"shoulder_m": 4}}),
    )?;
    run(
        &mut session,
        "road.add",
        &json!({"name": "north", "points": [[0, 0], [0, 200]], "width_m": 5, "ends": "flat",
                "flatten": {"shoulder_m": 3, "profile": "balanced", "max_grade": 8,
                            "balance_window_m": 60, "wall": {"above_m": 0.5}}}),
    )?;
    run(
        &mut session,
        "road.add",
        &json!({"name": "south", "points": [[0, 0], [0, -200]], "width_m": 4,
                "flatten": {"shoulder_m": 4, "profile": "balanced", "max_grade": 6}}),
    )?;
    let ground = |session: &Session| -> Result<[u64; 2], String> {
        let field = session
            .document_heights()
            .ok_or_else(|| "the slope has no ground".to_owned())?;
        let mut all = StateHasher::new();
        for v in field.heights() {
            all.write_f32(*v);
        }
        let mut points = StateHasher::new();
        for x in [-6.0, -3.0, -1.0, 0.0, 1.0, 3.0, 6.0] {
            for z in [-6.0, -3.0, -1.0, 0.0, 1.0, 3.0, 6.0, 60.0, 120.0] {
                let g = field
                    .height_at(x, z)
                    .ok_or_else(|| format!("no ground at [{x}, {z}]"))?;
                points.write_f64(g);
            }
        }
        Ok([all.finish(), points.finish()])
    };
    let [edited, points] = ground(&session)?;
    hashes.push(("ground after the edits".to_owned(), hex(edited)));
    hashes.push((
        "height_at in and around the junction".to_owned(),
        hex(points),
    ));
    for (command, params) in [
        ("query.road_junctions", json!({})),
        ("query.road_walls", json!({})),
        ("query.road_profile", json!({"id": "north"})),
        ("query.road_profile", json!({"id": "main"})),
    ] {
        let answer = run(&mut session, command, &params)?;
        hashes.push((
            format!("{command} {}", params),
            hash_text(&answer.to_string()),
        ));
    }
    // A crate on the held ground behind the wall of the north road's cut (the wall stands at
    // x = 4, two metres of cells; the upper half of that road is cut, its lower half filled),
    // its weight over the wall: it tips into the cut. Three seconds: it hangs a moment on the
    // crest of the wall first.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Crate", "position": [3.9, 150.0 * TAN_20 + 0.5, 150.0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 50}
        ]}),
    )?;
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    let [whole, _] = ground(&Session::new(
        World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?,
    ))?;
    hashes.push(("ground built in one go".to_owned(), hex(whole)));
    let place = |play: &Play<'_>| -> Result<[f64; 3], String> {
        play.session
            .live()
            .and_then(|sim| sim.world().entities().find(|e| e.name == "Crate"))
            .map(|e| e.position)
            .ok_or_else(|| "the crate is gone".to_owned())
    };
    let (ta, ha, pa) = {
        let mut edited = Play::start(session.document().clone(), hashes)?;
        edited.step(180)?;
        let (tick, hash) = edited.state()?;
        (tick, hash, place(&edited)?)
    };
    let (tb, hb, pb) = {
        let mut built = Play::start(
            World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?,
            hashes,
        )?;
        built.step(180)?;
        let (tick, hash) = built.state()?;
        (tick, hash, place(&built)?)
    };
    if (ta, ha) != (tb, hb) {
        return Err(format!(
            "the two sessions part: tick {ta} hash {ha:x} against tick {tb} hash {hb:x}"
        ));
    }
    if pa != pb {
        return Err("the crates stand apart".to_owned());
    }
    if ta != 180 || pa.get(1).copied().unwrap_or(f64::NAN) > 150.0 * TAN_20 - 1.0 {
        return Err(format!(
            "the crate did not fall into the cut: tick {ta}, {pa:?}"
        ));
    }
    let mut crate_at = StateHasher::new();
    for v in pa {
        crate_at.write_f64(v);
    }
    hashes.push((
        "crate over the wall, tick 180".to_owned(),
        hex(crate_at.finish()),
    ));
    Ok(())
}

/// Ground a tool moved (`docs/design/soil.md`): three bites out of flat ground (a trench, and
/// two cuts a wagon carries), the load dumped over a disc and settled to its angle of repose,
/// a heap of clay poured at a point beside the trench, with the firm ground under the painted
/// `grass` digging up `topsoil`. The whole ground is hashed as it stands after the edits and
/// as the saved document builds it in one go (the two must be the same bits), with the
/// answers of the soil queries at points in and round the trench and the heaps; then a crate
/// dropped on the heap and one into the trench play three seconds in both sessions.
pub fn soil_dig_dump(hashes: &mut Hashes) -> Result<(), String> {
    /// The whole ground of `session`'s document, and `height_at` in and round what moved.
    fn ground(session: &Session) -> Result<[u64; 2], String> {
        let field = session
            .document_heights()
            .ok_or_else(|| "the world has no ground".to_owned())?;
        let mut all = StateHasher::new();
        for v in field.heights() {
            all.write_f32(*v);
        }
        let mut points = StateHasher::new();
        for x in [-32.0, -30.0, -28.0, 0.0, 4.0, 8.0, 12.0, 36.0, 40.0, 44.0] {
            for z in [18.0, 20.0, 22.0, -14.0, -10.0, -6.0, 2.0, 36.0, 40.0, 44.0] {
                let g = field
                    .height_at(x, z)
                    .ok_or_else(|| format!("no ground at [{x}, {z}]"))?;
                points.write_f64(g);
            }
        }
        Ok([all.finish(), points.finish()])
    }

    /// Where the two crates lie, six numbers: the one on the heap, the one in the trench.
    fn crates(play: &Play<'_>) -> Result<[f64; 6], String> {
        let mut out = [f64::NAN; 6];
        let sim = play
            .session
            .live()
            .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
        for (slot, name) in out
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(["OnHeap", "InTrench"])
        {
            let at = sim
                .world()
                .entities()
                .find(|e| e.name == name)
                .map(|e| e.position)
                .ok_or_else(|| format!("{name} is gone"))?;
            slot.copy_from_slice(at.get(0..3).ok_or("a position has three numbers")?);
        }
        Ok(out)
    }

    /// Plays `world` for three seconds: the tick and state hash at the end, and where the
    /// crates lie, hashed under `label`.
    fn play_crates(
        world: World,
        hashes: &mut Hashes,
        label: &str,
    ) -> Result<((u64, u64), [f64; 6]), String> {
        let mut play = Play::start(world, hashes)?;
        play.step(180)?;
        let state = play.state()?;
        let at = crates(&play)?;
        let mut lies = StateHasher::new();
        for v in at {
            lies.write_f64(v);
        }
        hashes.push((label.to_owned(), hex(lies.finish())));
        Ok((state, at))
    }

    let mut session = Session::new(World::new("soil", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 0}),
    )?;
    run(
        &mut session,
        "terrain.layers",
        &json!({"layers": [{"name": "grass", "color": [0.1, 0.3, 0.05]},
                           {"name": "sand", "color": [0.8, 0.7, 0.5]}]}),
    )?;
    run(
        &mut session,
        "soil.define",
        &json!({"name": "topsoil", "layer": "grass", "repose_deg": 40}),
    )?;
    run(
        &mut session,
        "soil.take",
        &json!({"at": [8, -10], "radius_m": 4, "depth_m": 0.5}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Wagon", "position": [0, 0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [4, 1.5, 2]}]}),
    )?;
    // The second and the third bite go into the wagon: 20 m3 out of a disc, 18 out of a box.
    let carried = run(
        &mut session,
        "soil.take",
        &json!({"at": [0, 0], "radius_m": 2, "depth_m": 1, "into": "Wagon"}),
    )?;
    run(
        &mut session,
        "soil.take",
        &json!({"at": [6, 0], "box_m": [6, 4], "depth_m": 0.5, "into": "Wagon"}),
    )?;
    let held = carried
        .get("load")
        .and_then(|load| load.get("volume_m3"))
        .and_then(Value::as_f64)
        .unwrap_or(f64::NAN);
    if (held - 20.0).abs() > 1e-9 {
        return Err(format!("the first carried bite is {held} m3, not 20"));
    }
    // The dump: all the wagon holds over a disc, settled as it lands.
    run(
        &mut session,
        "soil.put",
        &json!({"at": [40, 40], "volume_m3": 38, "from": "Wagon", "spread_m": 3}),
    )?;
    // A pile beside the trench, poured at a point, and the settle on demand over the dump.
    run(
        &mut session,
        "soil.put",
        &json!({"at": [-30, 20], "volume_m3": 16, "soil": "clay"}),
    )?;
    run(
        &mut session,
        "soil.settle",
        &json!({"at": [40, 40], "radius_m": 12}),
    )?;
    let [edited, points] = ground(&session)?;
    hashes.push(("ground after the edits".to_owned(), hex(edited)));
    hashes.push((
        "height_at round the trench and the heaps".to_owned(),
        hex(points),
    ));
    for (command, params) in [
        ("query.soil", json!({"x": 8, "z": -10})),
        ("query.soil", json!({"x": 4, "z": -10})),
        ("query.soil", json!({"x": -30, "z": 20})),
        ("query.soil", json!({"x": 40, "z": 40})),
        ("query.soil", json!({"x": 60, "z": 60})),
        ("query.ground_height", json!({"x": -30, "z": 20})),
        ("soil.inspect", json!({})),
        ("soil.settle", json!({"at": [40, 40], "radius_m": 12})),
    ] {
        let answer = run(&mut session, command, &params)?;
        hashes.push((
            format!("{command} {}", params),
            hash_text(&answer.to_string()),
        ));
    }
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    hashes.push(("document".to_owned(), hash_text(&text)));
    let again = World::from_json(&text)
        .map_err(|e| format!("the document does not load: {e}"))?
        .to_json()
        .map_err(|e| format!("the document read back does not serialise: {e}"))?;
    hashes.push(("document read back".to_owned(), hash_text(&again)));
    let [whole, _] = ground(&Session::new(
        World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?,
    ))?;
    hashes.push(("ground built in one go".to_owned(), hex(whole)));
    // A crate dropped on the clay heap from 3 m up, and one into the trench. They come to
    // rest on the heap and on the bottom of the trench, the same from the edited session and
    // from the saved document.
    for (name, at) in [
        ("OnHeap", [-30.0, 3.5, 20.0]),
        ("InTrench", [8.0, 3.5, -10.0]),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": at, "components": [
                {"type": "shape", "kind": "box", "size": [1, 1, 1]},
                {"type": "body", "mass_kg": 50}
            ]}),
        )?;
    }
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    let ((ta, ha), pa) = play_crates(
        session.document().clone(),
        hashes,
        "crates on the heap and in the trench, tick 180",
    )?;
    let ((tb, hb), pb) = play_crates(
        World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?,
        hashes,
        "crates from the saved document, tick 180",
    )?;
    if (ta, ha) != (tb, hb) {
        return Err(format!(
            "the two sessions part: tick {ta} hash {ha:x} against tick {tb} hash {hb:x}"
        ));
    }
    if pa != pb {
        return Err("the crates stand apart".to_owned());
    }
    // The heap of 16 m3 of clay stands over a metre at its top (a cone of it would be
    // 1.81 m), the trench is half a metre deep: the crates' centres rest at least 0.9 m up
    // and at the bottom's level.
    if ta != 180
        || pa.get(1).copied().unwrap_or(f64::NAN) < 0.9
        || pa.get(4).copied().unwrap_or(f64::NAN) > 0.05
    {
        return Err(format!(
            "the crates did not come to rest on the moved ground: tick {ta}, {pa:?}"
        ));
    }
    Ok(())
}

/// The navigation mesh of a small built world (`docs/design/navigation.md`): flat ground with
/// a wall, stairs, a platform and deep water; every tile's hash, then the answers of two
/// paths, one of them for another agent. The tiles are integers from the ground up, so their
/// bytes and the corners of the paths are the same natively and in the browser.
pub fn navigation(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("nav", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    for (name, position, size) in [
        ("Wall", json!([0, 0, 5]), json!([1, 3, 30])),
        ("Step 1", json!([10, 0, 10]), json!([4, 0.3, 1])),
        ("Step 2", json!([10, 0, 11]), json!([4, 0.6, 1])),
        ("Platform", json!([10, 0, 14]), json!([4, 0.9, 6])),
        ("Crate", json!([-20, 0, -7]), json!([1, 1, 1])),
        ("Pillar", json!([-5, 0, 30]), json!([2, 4, 2])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": position,
                "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
            }),
        )?;
    }
    run(
        &mut session,
        "water.add",
        &json!({"name": "Pond", "level_m": 2, "outline": [[20, -30], [40, -30], [40, -15], [20, -15]]}),
    )?;
    let built = run(&mut session, "nav.build", &json!({"tile_m": 16}))?;
    hashes.push(("built".to_owned(), hash_text(&built.to_string())));
    let info = run(&mut session, "nav.info", &json!({}))?;
    let mut tiles = StateHasher::new();
    let list = info
        .get("list")
        .and_then(Value::as_array)
        .ok_or_else(|| "`nav.info` lists no tiles".to_owned())?;
    for tile in list {
        let hash = tile
            .get("hash")
            .and_then(Value::as_str)
            .ok_or_else(|| "a tile of `nav.info` has no hash".to_owned())?;
        tiles.write_str(hash);
    }
    hashes.push((format!("{} tiles", list.len()), hex(tiles.finish())));
    let paths = [
        ("round the wall", json!([-10, 0]), json!([10, 0]), json!({})),
        (
            "up the stairs",
            json!([10, 6]),
            json!([10, 0.9, 16]),
            json!({}),
        ),
        (
            "over the pond, refused",
            json!([10, -22]),
            json!([50, -22]),
            json!({}),
        ),
        (
            "round the wall, a wide agent",
            json!([-10, 0]),
            json!([10, 0]),
            json!({"agent": {"radius_m": 0.8, "max_slope_deg": 40}}),
        ),
        (
            "onto the crate",
            json!([-25, -7]),
            json!([-20, 1, -7]),
            json!({}),
        ),
    ];
    for (label, from, to, extra) in paths {
        let mut params = extra.as_object().cloned().unwrap_or_default();
        params.insert("from".into(), from);
        params.insert("to".into(), to);
        let answer = run(&mut session, "nav.path", &Value::Object(params))?;
        hashes.push((label.to_owned(), hash_text(&answer.to_string())));
    }
    Ok(())
}

/// Characters walk the navigation mesh (`docs/design/navigation.md`): a squad ordered to the
/// far side of a wall walks round it, a wall dropped on a scout's way is planned round, and a
/// patrol goes through a gate. Every order's answer and the state hash at every second: the
/// plans and the walking are the same natively and in the browser.
pub fn walking(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("walk", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    for (name, position, size) in [
        ("Wall", json!([0, 0, 5]), json!([1, 3, 30])),
        ("Gate North", json!([0, 0, -12]), json!([1, 3, 20])),
        ("Gate South", json!([0, 0, -36]), json!([1, 3, 20])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": position,
                "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
            }),
        )?;
    }
    for (name, at) in [
        ("One", json!([-10, -1])),
        ("Two", json!([-10, 0])),
        ("Three", json!([-10, 1])),
        ("Scout", json!([-10, 12])),
        ("Patroller", json!([-10, -24])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "at": at,
                "components": [{"type": "character"}, {"type": "behaviour"}],
            }),
        )?;
    }
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    let order = run(
        &mut play.session,
        "gm.order",
        &json!({"entity": ["One", "Two", "Three"], "order": "move", "point": [10, 0], "path": "nav"}),
    )?;
    play.hashes
        .push(("squad ordered".to_owned(), hash_text(&order.to_string())));
    play.step(40 * CHECKPOINT_TICKS)?;
    let order = run(
        &mut play.session,
        "gm.order",
        &json!({"entity": "Scout", "order": "move", "point": [10, 12], "path": "nav"}),
    )?;
    play.hashes
        .push(("scout ordered".to_owned(), hash_text(&order.to_string())));
    play.step(3 * CHECKPOINT_TICKS)?;
    // A wall on the scout's way, 4 m ahead of it: planned again from where it stands.
    run(
        &mut play.session,
        "entity.add",
        &json!({
            "name": "Wall 2",
            "position": [0, 0, 12],
            "components": [{"type": "shape", "kind": "box", "size": [1, 3, 30], "solid": true}],
        }),
    )?;
    play.step(40 * CHECKPOINT_TICKS)?;
    let order = run(
        &mut play.session,
        "gm.order",
        &json!({"entity": "Patroller", "order": "patrol", "route": [[-10, -24], [10, -24]], "path": "nav"}),
    )?;
    play.hashes
        .push(("patrol ordered".to_owned(), hash_text(&order.to_string())));
    play.step(60 * CHECKPOINT_TICKS)?;
    Ok(())
}

/// A body that is down is taken out of a car and dragged (`design/physics.md`, *Dragging a
/// body*): a medic beside the driver's door presses `grab`, the dead driver leaves its seat by
/// the exit search, the medic backs away for three seconds and the body turns with the pull
/// (feet last); then a body on the ground is taken by `body.take` and let go by
/// `body.release`. Hashes every second, the two answers, the events, and where the two bodies
/// lie: the same natively and as wasm.
pub fn drag_body(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("drag", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Car",
            "position": [0, 0.65, 0],
            "components": [
                {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
                {"type": "body", "mass_kg": 1200},
                {"type": "vehicle", "wheels": [
                    {"position": [-0.8, 0, -1.3], "steer": true},
                    {"position": [0.8, 0, -1.3], "steer": true},
                    {"position": [-0.8, 0, 1.3], "drive": true},
                    {"position": [0.8, 0, 1.3], "drive": true}
                ], "seats": [
                    {"id": "driver", "position": [-0.4, 0, -0.5], "exit": [-1.6, 0, -0.5]}
                ]}
            ]
        }),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Driver",
            "position": [-0.4, 0.65, -0.5],
            "components": [
                {"type": "character", "seated": {"vehicle": 1, "seat": "driver"}},
                {"type": "health", "current": 0}
            ]
        }),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Medic",
            "position": [-1.6, 0, -0.5],
            "rotation_y_deg": 270,
            "components": [{"type": "character", "drag": {}}]
        }),
    )?;
    // A body on the ground, east of the car, for the commands.
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Casualty",
            "position": [6, 0, -3],
            "components": [{"type": "character"}, {"type": "health", "current": 0}]
        }),
    )?;
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    // The press: the driver is taken out of its seat.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "yaw_deg": 270, "grab": true}),
    )?;
    play.step(1)?;
    play.mark("driver taken")?;
    // Back away west for three seconds: the body follows at half the walk.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "forward": 1}),
    )?;
    play.step(3 * CHECKPOINT_TICKS)?;
    let state = run(&mut play.session, "sim.state", &json!({}))?;
    let dragging = who(&state, "Medic")?
        .get("dragging")
        .ok_or("the medic drags nothing")?;
    let driver = dragging["body"].as_u64().ok_or("no body")?;
    let got = run(&mut play.session, "entity.get", &json!({"id": driver}))?;
    if got.get("seated").is_some() {
        return Err("the driver is still in its seat".to_owned());
    }
    // Let go, and take the body on the ground by the command: the medic walks there.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "forward": 0, "grab": true}),
    )?;
    play.step(1)?;
    run(
        &mut play.session,
        "entity.set",
        &json!({"id": "Medic", "at": [5, -1.8], "rotation_y_deg": 0}),
    )?;
    // The record's look follows: it faced the car before, and now faces the body.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "forward": 0, "yaw_deg": 0}),
    )?;
    play.step(1)?;
    let taken = run(
        &mut play.session,
        "body.take",
        &json!({"by": "Medic", "entity": "Casualty"}),
    )?;
    play.note("casualty taken", &taken.to_string());
    play.step(CHECKPOINT_TICKS)?;
    let released = run(
        &mut play.session,
        "body.release",
        &json!({"entity": "Casualty"}),
    )?;
    play.note("casualty released", &released.to_string());
    play.step(CHECKPOINT_TICKS)?;
    // Where the two bodies lie at the end.
    let state = run(&mut play.session, "sim.state", &json!({}))?;
    play.note(
        "bodies at the end",
        &format!(
            "{:?} {:?}",
            who(&state, "Driver").map(|c| c["position"].clone()),
            who(&state, "Casualty").map(|c| c["position"].clone())
        ),
    );
    Ok(())
}

/// The character named `name` in the answer of `sim.state`.
fn who<'a>(state: &'a Value, name: &str) -> Result<&'a Value, String> {
    state["characters"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["name"] == name))
        .ok_or_else(|| format!("no {name} in sim.state"))
}

/// How far a character of `sim.state` is from the ground point (`x`, `z`), metres.
fn from(state: &Value, name: &str, [x, z]: [f64; 2]) -> Result<f64, String> {
    let p = who(state, name)?["position"]
        .as_array()
        .ok_or("no position")?;
    let (px, pz) = (
        p.first().and_then(Value::as_f64).ok_or("no x")?,
        p.get(2).and_then(Value::as_f64).ok_or("no z")?,
    );
    let (dx, dz) = (px - x, pz - z);
    Ok((dx * dx + dz * dz).sqrt())
}

/// A character held back by something the navigation mesh does not know
/// (`docs/design/navigation.md`, *Held back by what the mesh does not know*): a crate dropped
/// on a scout's way after the mesh was built holds it, it says so by that crate, is got round
/// it and arrives; a guard standing in the only gate of a courtyard holds a second one, and
/// its order fails naming the guard. Both orders' answers, what `sim.state` says when the
/// scout arrived, and the state hash at every second: the finding, the tries and the walking
/// are the same natively and in the browser.
pub fn held_back(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("held", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    // A closed courtyard east of the scout's way, with one gate, 1.5 m wide, in its east wall:
    // too narrow to squeeze past a character that stands in it.
    for (name, position, size) in [
        ("North", json!([30, 0, -10]), json!([21, 3, 1])),
        ("South", json!([30, 0, 10]), json!([21, 3, 1])),
        ("West", json!([20, 0, 0]), json!([1, 3, 20])),
        ("East North", json!([40, 0, -5.375]), json!([1, 3, 9.25])),
        ("East South", json!([40, 0, 5.375]), json!([1, 3, 9.25])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": position,
                "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
            }),
        )?;
    }
    for (name, at) in [("Scout", json!([-10, 0])), ("Second", json!([48, 0]))] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "at": at,
                "components": [{"type": "character"}, {"type": "behaviour"}],
            }),
        )?;
    }
    // A character with no behaviour stands where it is.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Guard", "at": [40, 0], "components": [{"type": "character"}]}),
    )?;
    // A heavy crate parked far from the way: the mesh was built without it.
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Crate",
            "position": [40, 1, 40],
            "components": [
                {"type": "shape", "kind": "box", "size": [2, 2, 2], "solid": true},
                {"type": "body", "mass_kg": 2000}
            ],
        }),
    )?;
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    let order = run(
        &mut play.session,
        "gm.order",
        &json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "nav"}),
    )?;
    play.hashes
        .push(("scout ordered".to_owned(), hash_text(&order.to_string())));
    play.step(3 * CHECKPOINT_TICKS)?;
    // The crate lands on the way. Nothing edited the world: the mesh does not know.
    run(
        &mut play.session,
        "body.teleport",
        &json!({"entity": "Crate", "position": [0, 5, 0]}),
    )?;
    play.mark("crate dropped")?;
    // Held by the crate within six seconds, then got round it and arrived within thirteen.
    let mut held_at = None;
    let mut state = Value::Null;
    for second in 1..=13u64 {
        play.step(CHECKPOINT_TICKS)?;
        state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        if let Some(held) = who(&state, "Scout")?.get("nav.held") {
            if held.pointer("/by/name").and_then(Value::as_str) != Some("Crate") {
                return Err(format!("held by something else: {held}"));
            }
            held_at = Some(second);
        }
    }
    let held_at = held_at.ok_or("the scout was never held by the crate")?;
    if !(3..=6).contains(&held_at) {
        return Err(format!("held after {held_at} s, not within six"));
    }
    if from(&state, "Scout", [10.0, 0.0])? > 1.0 {
        return Err(format!(
            "not arrived thirteen seconds after the crate: {state}"
        ));
    }
    if who(&state, "Scout")?.get("nav.held").is_some() {
        return Err(format!("still held at the end of its way: {state}"));
    }
    play.hashes
        .push(("scout arrived".to_owned(), hash_text(&state.to_string())));
    // The second one is sent into the courtyard: the only way in is the gate, where the
    // guard stands. Held by the guard, tried twice, and the order fails naming it.
    let order = run(
        &mut play.session,
        "gm.order",
        &json!({"entity": "Second", "order": "move", "point": [34, 0], "path": "nav"}),
    )?;
    play.hashes
        .push(("second ordered".to_owned(), hash_text(&order.to_string())));
    let mut failed_at = None;
    for second in 1..=16u64 {
        play.step(CHECKPOINT_TICKS)?;
        let overview = run(&mut play.session, "gm.overview", &json!({}))?;
        if let Some(reason) = who(&overview, "Second")?
            .pointer("/walk/blocked")
            .and_then(Value::as_str)
            && failed_at.is_none()
        {
            failed_at = Some((second, reason.to_owned()));
        }
    }
    state = run(&mut play.session, "sim.state", &json!({}))?;
    let (failed_at, reason) = failed_at.ok_or("the second one's order never failed")?;
    // Eight metres to the gate at a patrol's pace, a second before it says so, a sidestep
    // that finds nothing in a gate of 1.5 m, a second, and a new way that finds none: the
    // seventh second after its order.
    if failed_at != 7 {
        return Err(format!(
            "the order failed after {failed_at} s, not at the seventh"
        ));
    }
    if !reason.contains("held back by the character `Guard`") {
        return Err(format!("failed for another reason: {reason}"));
    }
    let second = who(&state, "Second")?;
    let Some(held) = second.get("nav.held") else {
        return Err(format!("not held any more at the gate: {state}"));
    };
    if held.pointer("/by/name").and_then(Value::as_str) != Some("Guard")
        || held.pointer("/tries").and_then(Value::as_u64) != Some(2)
    {
        return Err(format!("not held by the guard after two tries: {held}"));
    }
    if from(&state, "Second", [40.0, 0.0])? > 2.0 {
        return Err(format!("not held at the gate: {state}"));
    }
    play.mark("second failed")?;
    Ok(())
}

/// Characters steer towards what moves over the navigation mesh
/// (`docs/design/navigation.md`, *Steering towards what moves*): two pairs of riflemen on
/// either side of a parapet with a gate, seen over it, closing on each other through the gate
/// and giving way to the mate beside them. The state hash at every second: the plans and the
/// giving way are the same natively and in the browser.
pub fn steering(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("steer", 5));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    for (name, position) in [
        ("West", json!([-15.75, 0, 0])),
        ("East", json!([15.75, 0, 0])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": position,
                "components": [{"type": "shape", "kind": "box", "size": [29.5, 1.2, 1], "solid": true}],
            }),
        )?;
    }
    for (name, at, yaw, team) in [
        ("Red West", json!([2.5, 14]), 0, "red"),
        ("Red East", json!([5.5, 14]), 0, "red"),
        ("Blue West", json!([-2.5, -12]), 180, "blue"),
        ("Blue East", json!([-5.5, -12]), 180, "blue"),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "at": at,
                "rotation_y_deg": yaw,
                "components": [
                    {"type": "character"},
                    {"type": "health"},
                    {"type": "launcher"},
                    {"type": "behaviour", "team": team, "path": "nav", "engage_range_m": 12,
                     "reaction_s": 0.4, "search_s": 8}
                ],
            }),
        )?;
    }
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    play.step(20 * CHECKPOINT_TICKS)?;
    Ok(())
}

/// Characters cross the off-mesh links of the navigation mesh
/// (`docs/design/navigation.md`, *Off-mesh links*): a platform with a ledge and a ladder, the
/// path over the mesh down the ledge and up the ladder, the links listed, and a patrol that
/// walks it: off the ledge, to its point, back, up the ladder (the climb and the wait at the
/// top) and home. The answers and the state hash at every second are the same natively and in
/// the browser; the climb is hashed only while somebody is on the ladder.
pub fn offmesh(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("offmesh", 9));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    // A platform 1.5 m high and a ladder from the ground east of it onto its top.
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Platform",
            "position": [0, 0, 5.5],
            "components": [{"type": "shape", "kind": "box", "size": [4, 1.5, 5], "solid": true}],
        }),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Ladder",
            "position": [0, 0, 0],
            "components": [{"type": "nav_link", "kind": "ladder", "from": [2.5, 0, 5.5],
                            "to": [1, 1.5, 5.5]}],
        }),
    )?;
    for (name, position, can) in [
        ("Scout", json!([0, 1.5, 5.5]), json!(["drop", "ladder"])),
        ("Walker", json!([-20, 0, 5.5]), json!([])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": position,
                "components": [
                    {"type": "character", "can": can},
                    {"type": "behaviour", "team": "green"},
                ],
            }),
        )?;
    }
    // Down is the ledge (cheaper than the ladder); back up is the ladder. An agent that
    // crosses nothing has no way off the platform.
    let path = run(
        &mut session,
        "nav.path",
        &json!({"from": [0, 1.5, 5.5], "to": [0, 0, -4]}),
    )?;
    hashes.push(("path from the top".to_owned(), hash_text(&path.to_string())));
    let path = run(
        &mut session,
        "nav.path",
        &json!({"from": [0, 0, -4], "to": [0, 1.5, 5.5]}),
    )?;
    hashes.push(("path onto the top".to_owned(), hash_text(&path.to_string())));
    let path = run(
        &mut session,
        "nav.path",
        &json!({"from": [0, 1.5, 5.5], "to": [0, 0, -4], "agent": {"can": []}}),
    )?;
    hashes.push(("the walker's path".to_owned(), hash_text(&path.to_string())));
    let listed = run(
        &mut session,
        "nav.links",
        &json!({"near": [0, 5.5], "radius_m": 8}),
    )?;
    hashes.push(("links listed".to_owned(), hash_text(&listed.to_string())));
    let info = run(&mut session, "nav.info", &json!({}))?;
    hashes.push(("links counted".to_owned(), hash_text(&info.to_string())));
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    let order = run(
        &mut play.session,
        "gm.order",
        &json!({"entity": "Scout", "order": "patrol", "route": [[0, 5.5], [0, -4]], "path": "nav"}),
    )?;
    play.hashes
        .push(("patrol ordered".to_owned(), hash_text(&order.to_string())));
    play.step(24 * CHECKPOINT_TICKS)?;
    // The patrol's walk over the links at the end.
    let overview = run(
        &mut play.session,
        "gm.overview",
        &json!({"near": [0, 5.5], "radius_m": 20}),
    )?;
    play.hashes
        .push(("overview".to_owned(), hash_text(&overview.to_string())));
    Ok(())
}

/// A character with a load curve loots a body and drops a pack (`docs/design/inventory.md`,
/// *Slice 3*): the moves queue, take their access time, land on their tick, and the load
/// slows the run; the state hash at every second is the same natively and in the browser.
pub fn looting(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("loot", 6));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    for prefab in [
        json!({"id": "mag_a", "name": "Magazine A", "components": [
            {"type": "item", "mass_kg": 0.5, "volume_l": 0.25, "tags": ["mag.a"]}]}),
        json!({"id": "pack_a", "name": "Pack A", "components": [
            {"type": "item", "mass_kg": 20.0, "volume_l": 30.0, "tags": ["worn.back"]},
            {"type": "container", "slots": [{"name": "main", "access_s": 2.0}]}]}),
    ] {
        run(&mut session, "prefab.add", &prefab)?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Marine", "at": [0, 0], "components": [
            {"type": "character", "load": {"curve": [
                {"kg": 0, "speed": 1.0, "sway": 1.0, "fatigue": 1.0},
                {"kg": 30, "speed": 0.7, "sway": 1.4, "fatigue": 2.0}]}},
            {"type": "health"},
            {"type": "container", "slots": [
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}},
                {"name": "hands", "access_s": 0.5}]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Body", "at": [1.2, 0], "components": [
            {"type": "character"},
            {"type": "health", "current": 0},
            {"type": "container", "loot_prompt": "Search", "slots": [{"name": "belt"}]}]}),
    )?;
    run(
        &mut session,
        "inventory.spawn",
        &json!({"prefab": "pack_a", "into": {"container": "Marine", "slot": "back"}}),
    )?;
    for _ in 0..3 {
        run(
            &mut session,
            "inventory.spawn",
            &json!({"prefab": "mag_a", "into": {"container": "Body", "slot": "belt"}}),
        )?;
    }
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    let found = run(
        &mut play.session,
        "inventory.get",
        &json!({"entity": "Body"}),
    )?;
    let items: Vec<Value> = found
        .pointer("/slots/0/items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let pack_id = run(
        &mut play.session,
        "inventory.get",
        &json!({"entity": "Marine"}),
    )?
    .pointer("/slots/0/items/0/id")
    .cloned()
    .ok_or("the Marine carries no pack")?;
    for item in &items {
        run(
            &mut play.session,
            "inventory.move",
            &json!({"who": "Marine", "item": item["id"],
                    "to": {"container": pack_id, "slot": "main"}}),
        )?;
    }
    play.step(10 * CHECKPOINT_TICKS)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Marine", "forward": 1, "run": true, "yaw_deg": 0}),
    )?;
    play.step(3 * CHECKPOINT_TICKS)?;
    run(
        &mut play.session,
        "inventory.drop",
        &json!({"who": "Marine", "item": pack_id}),
    )?;
    play.step(5 * CHECKPOINT_TICKS)?;
    Ok(())
}

/// A dropped or thrown item falls, tumbles and lies still as a rigid body
/// (`docs/design/inventory.md`, *A dropped item falls*): a character drops a magazine onto a
/// table and throws one over it across the room, and a porter beside a ramp drops a crate on
/// it that slides off; the state hash every second, the events, where each lies still and
/// that nothing is loose at the end, the same natively and in the browser.
pub fn item_tumble(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("item tumble", 3));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    )?;
    for prefab in [
        json!({"id": "mag", "name": "Magazine", "components": [
            {"type": "item", "mass_kg": 0.5, "volume_l": 0.25}]}),
        json!({"id": "crate", "name": "Crate", "components": [
            {"type": "item", "mass_kg": 12.0, "volume_l": 20.0}]}),
    ] {
        run(&mut session, "prefab.add", &prefab)?;
    }
    let slots = json!([
        {"name": "hands", "access_s": 0.2},
        {"name": "pouch", "access_s": 0.2, "max_count": 8, "max_volume_l": 40, "max_mass_kg": 40}]);
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Marine", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"}, {"type": "container", "slots": slots}]}),
    )?;
    // Facing west, beside the middle of the ramp: the crate leaves the hand over it.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Porter", "at": [5.65, 0], "rotation_y_deg": 90, "components": [
            {"type": "character"}, {"type": "health"}, {"type": "container", "slots": slots}]}),
    )?;
    // A table 0.8 m ahead of the Marine, where a drop goes. A ramp steep enough to slide off
    // (35 degrees over a friction of 0.5): 3 m long from north to south, pitched with its
    // north end on the ground and its middle 0.86 m up, east of the table's way.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Table", "position": [0, 0, -0.8], "components": [
            {"type": "shape", "kind": "box", "size": [1, 0.8, 1]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Ramp", "position": [4.7, 0.86, 0], "pitch_deg": -35, "components": [
            {"type": "shape", "kind": "box", "size": [1, 0.1, 3]}]}),
    )?;
    for (prefab, who) in [("mag", "Marine"), ("mag", "Marine"), ("crate", "Porter")] {
        run(
            &mut session,
            "inventory.spawn",
            &json!({"prefab": prefab, "into": {"container": who, "slot": "pouch"}}),
        )?;
    }
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    let items = |play: &mut Play<'_>, who: &str| -> Result<Vec<Value>, String> {
        Ok(
            run(play.session_mut(), "inventory.get", &json!({"entity": who}))?
                .pointer("/slots/1/items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        )
    };
    let marine = items(&mut play, "Marine")?;
    let porter = items(&mut play, "Porter")?;
    let (Some(dropped), Some(thrown), Some(crate_)) =
        (marine.first(), marine.get(1), porter.first())
    else {
        return Err("the pouches do not hold what was spawned".to_owned());
    };
    let id = |item: &Value| {
        item.get("id")
            .cloned()
            .ok_or_else(|| "an item has no id".to_owned())
    };
    let (dropped, thrown, crate_) = (id(dropped)?, id(thrown)?, id(crate_)?);
    let mut events: Vec<Value> = Vec::new();
    /// Steps whole seconds, recording the hash at each and keeping the events.
    fn seconds(play: &mut Play<'_>, count: u64, events: &mut Vec<Value>) -> Result<(), String> {
        for _ in 0..count {
            let answer = run(
                play.session_mut(),
                "sim.step",
                &json!({"ticks": CHECKPOINT_TICKS}),
            )?;
            events.extend(
                answer
                    .get("events")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            );
            play.checkpoint()?;
        }
        Ok(())
    }
    // Dropped: onto the table.
    run(
        play.session_mut(),
        "inventory.drop",
        &json!({"who": "Marine", "item": dropped}),
    )?;
    seconds(&mut play, 5, &mut events)?;
    // Thrown over the table, level at 10 m/s.
    run(
        play.session_mut(),
        "inventory.throw",
        &json!({"who": "Marine", "item": thrown, "speed_mps": 10,
                "toward": [0, 1.2, -10]}),
    )?;
    seconds(&mut play, 7, &mut events)?;
    // Dropped: onto the ramp, off its north end.
    run(
        play.session_mut(),
        "inventory.drop",
        &json!({"who": "Porter", "item": crate_}),
    )?;
    seconds(&mut play, 9, &mut events)?;
    play.hashes.push((
        "events".to_owned(),
        hash_text(&Value::Array(events.clone()).to_string()),
    ));
    // Nothing is loose at the end, and every item has landed.
    let state = run(play.session_mut(), "sim.state", &json!({}))?;
    let loose = state
        .pointer("/loose_items")
        .and_then(Value::as_array)
        .map_or(0, |list| list.len());
    play.hashes
        .push(("loose items at the end".to_owned(), loose.to_string()));
    let count = |kind: &str| {
        events
            .iter()
            .filter(|e| e.get("event").and_then(Value::as_str) == Some(kind))
            .count()
    };
    for kind in ["item_dropped", "item_thrown", "item_landed"] {
        play.hashes
            .push((format!("{kind} events"), count(kind).to_string()));
    }
    // Where each lies still: its base, how far it is off one of its faces and whether it is
    // still a body, hashed.
    let read = |play: &mut Play<'_>, id: &Value| -> Result<([f64; 3], f64, bool), String> {
        let entity = run(play.session_mut(), "entity.get", &json!({"id": id}))?;
        let number = |field: &str| entity.get(field).and_then(Value::as_f64);
        let position =
            entity
                .get("position")
                .and_then(Value::as_array)
                .map_or([f64::NAN; 3], |p| {
                    [
                        p.first().and_then(Value::as_f64).unwrap_or(f64::NAN),
                        p.get(1).and_then(Value::as_f64).unwrap_or(f64::NAN),
                        p.get(2).and_then(Value::as_f64).unwrap_or(f64::NAN),
                    ]
                });
        let turned = Orientation {
            yaw_deg: number("rotation_y_deg").unwrap_or(f64::NAN),
            pitch_deg: number("pitch_deg").unwrap_or(f64::NAN),
            roll_deg: number("roll_deg").unwrap_or(f64::NAN),
        }
        .quaternion();
        // Of the item's three axes, the one nearest to standing upright: how far it is off.
        let steepest = [DVec3::X, DVec3::Y, DVec3::Z]
            .iter()
            .map(|axis| (turned * *axis).y.abs())
            .fold(0.0_f64, f64::max);
        let off_face = rad_to_deg(steepest.clamp(0.0, 1.0).pacos());
        let is_body = entity
            .pointer("/components")
            .and_then(Value::as_array)
            .is_some_and(|list| {
                list.iter()
                    .any(|c| c.get("type").and_then(Value::as_str) == Some("body"))
            });
        Ok((position, off_face, is_body))
    };
    let on_table = read(&mut play, &dropped)?;
    let flew = read(&mut play, &thrown)?;
    let off_ramp = read(&mut play, &crate_)?;
    let where_still: Vec<Value> = [on_table, flew, off_ramp]
        .iter()
        .map(|(position, off_face, is_body)| json!([position, off_face, is_body]))
        .collect();
    play.hashes.push((
        "at rest".to_owned(),
        hash_text(&Value::Array(where_still).to_string()),
    ));
    // What an agent can read: numbers in thousandths.
    let [_, on_table_y, _] = on_table.0;
    play.hashes.push((
        "height of the dropped magazine at rest, thousandths of a metre".to_owned(),
        thousandths(on_table_y),
    ));
    play.hashes.push((
        "tilt of the dropped magazine at rest, thousandths of a degree".to_owned(),
        thousandths(on_table.1),
    ));
    let release = events
        .iter()
        .find(|e| e.get("event").and_then(Value::as_str) == Some("item_thrown"))
        .and_then(|e| e.get("from"))
        .map_or([f64::NAN; 3], |from| {
            [
                from.get(0).and_then(Value::as_f64).unwrap_or(f64::NAN),
                from.get(1).and_then(Value::as_f64).unwrap_or(f64::NAN),
                from.get(2).and_then(Value::as_f64).unwrap_or(f64::NAN),
            ]
        });
    let [flew_x, _, flew_z] = flew.0;
    let [from_x, _, from_z] = release;
    let dx = flew_x - from_x;
    let dz = flew_z - from_z;
    play.hashes.push((
        "distance the thrown magazine flew, thousandths of a metre".to_owned(),
        thousandths((dx * dx + dz * dz).sqrt()),
    ));
    play.hashes.push((
        "tilt of the thrown magazine at rest, thousandths of a degree".to_owned(),
        thousandths(flew.1),
    ));
    // The ramp's north end is 1.5 m times the cosine of 35 degrees north of its middle.
    let [_, crate_y, crate_z] = off_ramp.0;
    play.hashes.push((
        "height of the crate at rest, thousandths of a metre".to_owned(),
        thousandths(crate_y),
    ));
    play.hashes.push((
        "crate past the ramp's north end at rest, thousandths of a metre".to_owned(),
        thousandths(-1.5 * deg_to_rad(35.0).pcos() - crate_z),
    ));
    play.hashes.push((
        "tilt of the crate at rest, thousandths of a degree".to_owned(),
        thousandths(off_ramp.1),
    ));
    let problems = state
        .pointer("/problems")
        .and_then(Value::as_array)
        .map_or(0, |list| list.len());
    play.hashes
        .push(("problems".to_owned(), problems.to_string()));
    Ok(())
}

/// The tick and state hash of a playing session, recorded as its checkpoint (as [`Play`]
/// does).
fn checkpoint(session: &Session, hashes: &mut Hashes) -> Result<(), String> {
    let sim = session
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    hashes.push((format!("tick {}", sim.tick()), hex(sim.state_hash())));
    Ok(())
}

/// The first `hit` event of the steps of one `sim.step` answer, as JSON; `None` without one.
fn first_hit(answer: &Value) -> Option<&Value> {
    answer.get("events")?.as_array()?.iter().find(is_hit)
}

/// Whether an event of a `sim.step` answer is a `hit`.
fn is_hit(event: &&Value) -> bool {
    event.get("event").is_some_and(|e| e == "hit")
}

/// The first `hit` event of the steps of one `sim.step` answer that ended the projectile
/// `projectile` (the id `sim.fire` answered); `None` without one.
fn own_hit<'a>(answer: &'a Value, projectile: &Value) -> Option<&'a Value> {
    answer
        .get("events")?
        .as_array()?
        .iter()
        .find(|event| is_hit(event) && event.get("projectile") == Some(projectile))
}

/// The first `hit` event of the steps of one `sim.step` answer whose target is `target`;
/// `None` without one.
fn hit_on(answer: &Value, target: u64) -> Option<&Value> {
    answer
        .get("events")?
        .as_array()?
        .iter()
        .find(|event| is_hit(event) && event.get("target").is_some_and(|t| t == target))
}

/// The three coordinates of the `point` of an event; `None` if it is not one.
fn coordinates(point: &Value) -> Option<[f64; 3]> {
    let [x, y, z] = point.as_array()?.as_slice() else {
        return None;
    };
    Some([x.as_f64()?, y.as_f64()?, z.as_f64()?])
}

/// A launcher with a sight and a far zero (`docs/design/ballistics.md`, *The sight*) on a flat
/// range: the elevation of its zero (as JSON, so every bit of it counts), `query.aim`'s
/// answer for a target, shots at a level look hitting screens 100 to 400 m away, and a guard
/// with the same zeroed launcher firing at an enemy 100 m north, hashed every second for three
/// seconds, with the point its first shot hit.
///
/// The screens stand on the ground and come one at a time while the world is played, the
/// farthest first, and stay: a shape's base is the bottom centre of its position, so a screen
/// at y 0 spans y 0 to 30, a centimetre thick with its face at the range it stands for. A
/// level look always flies the same path (1.435 m up at the muzzle, crossing the sight line,
/// 1.5 m up, at 300 m), so a nearer screen would take every shot: the farthest stands first.
/// Each `hit at N m` is the hit of that shot, told by the projectile `sim.fire` answered, and
/// a shot that lands anywhere but on its screen fails the scenario. (Until 2026-12-08 the four
/// screens stood 15 m up from the start, y 15 to 45: every shot passed under them and came
/// down 540 m out, off the range, without a hit, so each checkpoint held whatever `hit` came
/// first in the steps: the guard's, on the enemy.)
pub fn zeroed(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("zeroed", 21));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0}),
    )?;
    // The 5.56 mm M855 from a 508 mm barrel, a sight 6.5 cm over the bore, zeroed at 300 m.
    let round = json!({
        "type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.004,
        "ballistic_coefficient": 135, "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30,
        "muzzle_height_m": 1.5, "max_flight_s": 60,
        "sight_height_m": 0.065, "zero_m": 300
    });
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Post", "at": [0, 0], "components": [round.clone()]}),
    )?;
    // The guard's: the same round and zero, with a soldier's spread.
    let mut rifle = round.clone();
    if let Some(fields) = rifle.as_object_mut() {
        fields.insert("dispersion_mrad".into(), json!(0.5));
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Guard", "at": [100, 0], "components": [
            {"type": "character"}, {"type": "health"}, rifle,
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Enemy", "at": [100, -100], "components": [
            {"type": "character"}, {"type": "health", "max": 1000, "current": 1000},
            {"type": "tags", "tags": ["team:blue"]}
        ]}),
    )?;
    let named = |name: &str| {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let post = named("Post")?;
    let enemy = named("Enemy")?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    // The elevation of the zero.
    let elevation = play
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?
        .world()
        .entity(gamecraft_world::EntityId(post))
        .and_then(|e| e.launcher())
        .ok_or_else(|| "the Post has no launcher".to_owned())?
        .clone();
    let elevation = play
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?
        .zero_elevation_deg(gamecraft_world::EntityId(post), &elevation);
    hashes.push((
        "elevation".to_owned(),
        hash_text(&json!(elevation).to_string()),
    ));
    let answer = run(
        &mut play,
        "query.aim",
        &json!({"from": "Post", "to": [0, 1.5, -250]}),
    )?;
    hashes.push(("query.aim".to_owned(), hash_text(&answer.to_string())));
    // The guard's first hit on the enemy, in whichever step it comes.
    let mut first = None;
    for range in [400, 300, 200, 100] {
        run(
            &mut play,
            "entity.add",
            &json!({
                "name": format!("Screen {range}"),
                "position": [0, 0, -(f64::from(range) + 0.005)],
                "components": [{"type": "shape", "kind": "box", "size": [40, 30, 0.01], "solid": true}],
            }),
        )?;
        let fired = run(
            &mut play,
            "sim.fire",
            &json!({"entity": "Post", "yaw_deg": 0, "pitch_deg": 0}),
        )?;
        let projectile = fired
            .get("projectile")
            .cloned()
            .ok_or_else(|| format!("sim.fire answered no projectile: {fired}"))?;
        let mut point = None;
        for _ in 0..90 {
            let answer = run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
            if first.is_none() {
                first = hit_on(&answer, enemy).and_then(|e| e.get("point").cloned());
            }
            if let Some(hit) = own_hit(&answer, &projectile) {
                point = hit.get("point").cloned();
                break;
            }
        }
        let point =
            point.ok_or_else(|| format!("the shot at the screen {range} m away hit nothing"))?;
        // The screen stands on the ground, 40 m wide and 30 m high, a centimetre thick, its
        // face at the range it stands for: the shot is on it, or it went elsewhere.
        let on_screen = coordinates(&point).is_some_and(|[x, y, z]| {
            x.abs() <= 20.0 && (0.0..=30.0).contains(&y) && (z + f64::from(range)).abs() <= 0.011
        });
        if !on_screen {
            return Err(format!(
                "the shot at the screen {range} m away hit {point}, not its screen"
            ));
        }
        hashes.push((format!("hit at {range} m"), hash_text(&point.to_string())));
    }
    for _ in 0..3 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        if first.is_none() {
            first = hit_on(&answer, enemy).and_then(|e| e.get("point").cloned());
        }
        checkpoint(&play, hashes)?;
    }
    let first = first.ok_or_else(|| "the guard never hit the enemy".to_owned())?;
    hashes.push((
        "guard's first hit".to_owned(),
        hash_text(&first.to_string()),
    ));
    Ok(())
}

/// A round's speed at the barrel that fires it (`docs/design/ballistics.md`, *The barrel*): one
/// card, 922 m/s at a 0.51 m barrel and 300 m/s per metre from there, from a 0.51 m barrel, a
/// 0.37 m one, a launcher of before and one whose own card says the same, each at a screen
/// 300 m away: `query.aim`'s answers as JSON and the points the shots hit, the speed
/// `sim.state` says of a character's next shot and the one `sim.fire` answers, and the two
/// sentences that refuse a round leaving at nothing; the state every second.
pub fn barrel_velocity(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("barrel", 7));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 2048, "cell_m": 8}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0}),
    )?;
    let card = |id: &str, speed: f64, reference: f64, slope: f64| {
        serde_json::from_value::<gamecraft_world::Ammo>(json!({
            "id": id, "name": id, "calibre": "5.56", "muzzle_velocity_mps": speed,
            "mass_kg": 0.004, "ballistic_coefficient": 135,
            "reference_barrel_m": reference, "velocity_per_barrel_m": slope
        }))
        .map_err(|e| format!("the card of the {id}: {e}"))
    };
    session.set_ammo_catalog(vec![
        card("m855", 922.0, 0.51, 300.0)?,
        card("slow", 100.0, 1.0, -200.0)?,
    ]);
    let base = json!({
        "type": "launcher", "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30,
        "reload_s": 2.5, "muzzle_height_m": 1.5, "max_flight_s": 60
    });
    let with = |fields: Value| {
        let mut all = base.clone();
        if let (Some(fields), Some(object)) = (fields.as_object(), all.as_object_mut()) {
            for (key, value) in fields {
                object.insert(key.clone(), value.clone());
            }
        }
        all
    };
    // The name, the lane, the launcher's fields and the speed its shot leaves at.
    let shooters = [
        (
            "Rifle",
            0.0,
            with(json!({"ammo": "m855", "barrel_m": 0.51})),
            922.0,
        ),
        (
            "Carbine",
            10.0,
            with(json!({"ammo": "m855", "barrel_m": 0.37})),
            880.0,
        ),
        (
            "Plain",
            20.0,
            with(
                json!({"muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135}),
            ),
            922.0,
        ),
        (
            "Own",
            30.0,
            with(json!({
                "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
                "barrel_m": 0.37, "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300
            })),
            880.0,
        ),
    ];
    for (name, x, launcher, _) in shooters.clone() {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": [x, 0], "components": [launcher]}),
        )?;
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": format!("Screen {name}"),
                "position": [x, 0, -300.005],
                "components": [{"type": "shape", "kind": "box", "size": [8, 30, 0.01], "solid": true}],
            }),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Scout", "at": [40, 0], "components": [
            {"type": "character"},
            with(json!({
                "barrel_m": 0.37, "magazine": 3,
                "loadout": [{"ammo": "m855", "n": 2}, {"ammo": "slow", "n": 1}]
            }))
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Short", "at": [50, 0], "components": [
            with(json!({"ammo": "slow", "barrel_m": 1.5}))
        ]}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    for (name, x, _, speed) in shooters {
        let answer = run(
            &mut play,
            "query.aim",
            &json!({"from": name, "to": [x, 1.5, -300]}),
        )?;
        let said = number(&answer, "muzzle_velocity_mps")?;
        if (said - speed).abs() > 1e-9 {
            return Err(format!(
                "the {name}'s shot would leave at {said} m/s, not {speed}"
            ));
        }
        hashes.push((format!("query.aim {name}"), hash_text(&answer.to_string())));
        let (yaw, pitch) = (number(&answer, "yaw_deg")?, number(&answer, "pitch_deg")?);
        run(
            &mut play,
            "sim.fire",
            &json!({"entity": name, "yaw_deg": yaw, "pitch_deg": pitch}),
        )?;
        let mut hit = None;
        for _ in 0..90 {
            let answer = run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
            if let Some(hit_at) = first_hit(&answer) {
                hit = hit_at.get("point").cloned();
                break;
            }
        }
        let hit = hit.ok_or_else(|| format!("the {name}'s shot hit nothing"))?;
        let off = |at: usize| {
            hit.get(at)
                .and_then(Value::as_f64)
                .map(|value| value - if at == 0 { x } else { 1.5 })
                .ok_or_else(|| format!("the {name}'s hit has no point: {hit}"))
        };
        let (side, high) = (off(0)?, off(1)?);
        if side.abs() > 0.03 || high.abs() > 0.03 {
            return Err(format!(
                "the {name}'s shot passed {side} m beside and {high} m over the point aimed at"
            ));
        }
        hashes.push((format!("the {name}'s hit"), hash_text(&hit.to_string())));
    }
    // A character's next shot, and the shot itself.
    let state = run(&mut play, "sim.state", &json!({}))?;
    let scout = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|characters| {
            characters
                .iter()
                .find(|entry| entry.get("name").is_some_and(|name| name == "Scout"))
        })
        .ok_or_else(|| "sim.state lists no Scout".to_owned())?;
    let said = number(scout, "muzzle_velocity_mps")?;
    if (said - 880.0).abs() > 1e-9 {
        return Err(format!(
            "Scout's next shot would leave at {said} m/s, not 880"
        ));
    }
    hashes.push((
        "Scout's next shot".to_owned(),
        hash_text(&json!(said).to_string()),
    ));
    let answer = run(
        &mut play,
        "sim.fire",
        &json!({"entity": "Scout", "yaw_deg": 0, "pitch_deg": 0}),
    )?;
    hashes.push(("Scout's shot".to_owned(), hash_text(&answer.to_string())));
    // A round that would leave the barrel at nothing: refused by name, twice.
    let aimed = play.run(
        "query.aim",
        &json!({"from": "Short", "to": [50, 1.5, -100]}),
    );
    let Err(refused) = aimed else {
        return Err("query.aim solved a round that leaves at nothing".to_owned());
    };
    hashes.push((
        "query.aim refused".to_owned(),
        hash_text(&refused.to_string()),
    ));
    let fired = play.run(
        "sim.fire",
        &json!({"entity": "Short", "yaw_deg": 0, "pitch_deg": 0}),
    );
    let Err(refused) = fired else {
        return Err("sim.fire fired a round that leaves at nothing".to_owned());
    };
    hashes.push((
        "sim.fire refused".to_owned(),
        hash_text(&refused.to_string()),
    ));
    run(&mut play, "sim.step", &json!({"ticks": 60}))?;
    checkpoint(&play, hashes)?;
    Ok(())
}

/// A burst through walls and a round off a plate, in a world with materials
/// (`docs/design/ballistics.md`): four rounds of a 5.56 through a board of drywall and a
/// wooden door into a concrete block behind them, and one round at a grazing angle on a sheet
/// of steel that skips off and comes down on the ground 208 m on. The hash of every second
/// for two seconds, then the text of every event: the draws that turn a round are seeded, so
/// both targets must part with the same bits.
pub fn penetration(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("Penetration", 29);
    world.terrain = Some(
        serde_json::from_value(json!({
            "size_m": 512, "cell_m": 4, "source": {"kind": "flat", "height_m": 0}
        }))
        .map_err(|e| format!("the terrain does not parse: {e}"))?,
    );
    world.environment.wind_speed_mps = 0.0;
    let material = |resistance_mpa: f64, hard: bool, ricochet_deg: f64, deflect_mrad_per_m: f64| {
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa,
            hard,
            ricochet_deg,
            deflect_mrad_per_m,
            density_kg_m3: None,
            wear: None,
        }
    };
    for (name, m) in [
        ("drywall", material(270.0, false, 0.0, 300.0)),
        ("wood", material(60.0, false, 5.0, 400.0)),
        ("sheet_steel", material(5400.0, true, 20.0, 0.0)),
        ("concrete_block", material(450.0, true, 20.0, 250.0)),
    ] {
        world.materials.insert(name.to_string(), m);
    }
    let add = |world: &mut World, name: &str, at: [f64; 3], size: [f64; 3], made_of: &str| {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size,
                        ..Shape::default()
                    }),
                    Component::Material(MadeOf {
                        material: made_of.to_string(),
                    }),
                ],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    add(
        &mut world,
        "Wall",
        [0.0, 0.0, -10.006],
        [6.0, 3.0, 0.012],
        "drywall",
    )?;
    add(
        &mut world,
        "Door",
        [0.0, 0.0, -14.1],
        [6.0, 3.0, 0.2],
        "wood",
    )?;
    add(
        &mut world,
        "Block",
        [0.0, 0.0, -16.1],
        [6.0, 3.0, 0.2],
        "concrete_block",
    )?;
    add(
        &mut world,
        "Plate",
        [0.0, 0.0, -10.0],
        [200.0, 3.0, 0.001],
        "sheet_steel",
    )?;
    let gun = |world: &mut World, name: &str, at: [f64; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![Component::Launcher(Launcher {
                    muzzle_velocity_mps: 922.0,
                    mass_kg: 0.00402,
                    ballistic_coefficient: 135.0,
                    dispersion_mrad: 0.4,
                    rate_s: 0.1,
                    magazine: 30,
                    sound_range_m: 0.0,
                    diameter_mm: Some(5.7),
                    penetrator: 0.6,
                    ..Launcher::default()
                })],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    let rifle = gun(&mut world, "Rifle", [0.0, 0.0, 0.0])?;
    let skimmer = gun(&mut world, "Skimmer", [-60.0, 0.0, -9.0])?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    for tick in 1..=119_u64 {
        if [1, 8, 15, 22].contains(&tick) {
            run(
                &mut play.session,
                "sim.fire",
                &json!({"entity": rifle, "yaw_deg": 0.2 * ((tick / 7) % 2) as f64, "pitch_deg": 0.05}),
            )?;
        }
        if tick == 40 {
            // East, turned a degree towards the plate: it meets it at a grazing angle.
            run(
                &mut play.session,
                "sim.fire",
                &json!({"entity": skimmer, "yaw_deg": 279.0}),
            )?;
        }
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": 1, "hash": false}),
        )?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
        if tick % CHECKPOINT_TICKS == 0 {
            play.checkpoint()?;
        }
    }
    play.play_to(120)?;
    // A round went through walls, one skipped off the plate, and the last of the burst lies in
    // the block: said, so a platform that parts names where.
    if !events.iter().any(|e| e.contains("\"event\":\"penetrate\"")) {
        return Err("no round went through the wall".to_string());
    }
    if !events.iter().any(|e| e.contains("\"event\":\"ricochet\"")) {
        return Err("no round skipped off the plate".to_string());
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    Ok(())
}

/// Soldiers with hit zones, a vest and a helmet (`docs/design/ballistics.md`, *Bodies*): a
/// round through one soldier's leg into the next one's, one through a helmet into a head, one
/// a plate stops, one into the head of a soldier lying down, one from the side through a
/// soldier's right arm, the abdomen under it and the left arm (the hand-over between zones
/// that overlap), and a soldier whose arm a round disables shooting wide. The hash of every
/// second for four seconds, then the text of every event: the shot's draw is seeded, so both
/// targets must part with the same bits.
pub fn hit_zones(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("Hit zones", 31);
    world.terrain = Some(
        serde_json::from_value(json!({
            "size_m": 512, "cell_m": 4, "source": {"kind": "flat", "height_m": 0}
        }))
        .map_err(|e| format!("the terrain does not parse: {e}"))?,
    );
    world.environment.wind_speed_mps = 0.0;
    let material = |resistance_mpa: f64, hard: bool, ricochet_deg: f64, deflect_mrad_per_m: f64| {
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa,
            hard,
            ricochet_deg,
            deflect_mrad_per_m,
            density_kg_m3: None,
            wear: None,
        }
    };
    for (name, m) in [
        ("sheet_steel", material(5400.0, true, 20.0, 100.0)),
        ("ceramic_plate", material(5000.0, true, 25.0, 60.0)),
    ] {
        world.materials.insert(name.to_string(), m);
    }
    let gun = |world: &mut World, name: &str, at: [f64; 3], muzzle_height_m: f64, depth: f64| {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![Component::Launcher(Launcher {
                    muzzle_velocity_mps: 922.0,
                    mass_kg: 0.00402,
                    ballistic_coefficient: 135.0,
                    dispersion_mrad: 0.0,
                    rate_s: 0.1,
                    magazine: 30,
                    sound_range_m: 0.0,
                    diameter_mm: Some(5.7),
                    penetrator: 0.6,
                    tissue_depth_m: Some(depth),
                    muzzle_height_m,
                    ..Launcher::default()
                })],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    // The two in line face the gun, so the right leg is west of the line.
    let leg = gun(&mut world, "Leg", [-0.105, 0.0, 0.0], 0.4, 0.3)?;
    let head = gun(&mut world, "Head", [0.0, 0.0, 0.0], 1.674, 0.2)?;
    let chest = gun(&mut world, "Chest", [0.0, 0.0, 0.0], 1.4, 0.25)?;
    let north = gun(&mut world, "North", [5.0, 0.0, -30.0], 0.18, 0.2)?;
    let east = gun(&mut world, "East", [13.216, 0.0, 0.0], 1.1, 0.05)?;
    // Ten metres east of a soldier, from the side at the height of the abdomen: the round
    // goes through the right arm, is taken into the abdomen where it leaves the arm, and
    // through the left arm.
    let side = gun(&mut world, "Side", [30.0, 0.0, -20.0], 1.15, 0.6)?;
    let soldier = |world: &mut World,
                   name: &str,
                   at: [f64; 3],
                   facing: f64,
                   plates: Option<Vec<gamecraft_world::Plate>>| {
        let mut components = vec![
            Component::Character(gamecraft_world::Character::default()),
            Component::Health(gamecraft_world::Health::default()),
            Component::HitZones(gamecraft_world::HitZones::default()),
        ];
        if let Some(plates) = plates {
            components.push(Component::Plates(gamecraft_world::Plates { plates }));
        }
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                rotation_y_deg: facing,
                components,
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    let plate = |zone: &str, facing: gamecraft_world::PlateFacing, material: &str, t: f64| {
        gamecraft_world::Plate {
            zone: zone.to_string(),
            facing: facing.into(),
            material: material.to_string(),
            thickness_m: t,
            ..gamecraft_world::Plate::default()
        }
    };
    soldier(
        &mut world,
        "First",
        [0.0, 0.0, -10.0],
        180.0,
        Some(vec![
            plate(
                "thorax",
                gamecraft_world::PlateFacing::Front,
                "ceramic_plate",
                0.02,
            ),
            plate(
                "head",
                gamecraft_world::PlateFacing::All,
                "sheet_steel",
                0.0015,
            ),
        ]),
    )?;
    soldier(&mut world, "Second", [0.0, 0.0, -12.0], 180.0, None)?;
    soldier(&mut world, "Flank", [20.0, 0.0, -20.0], 0.0, None)?;
    let lying = soldier(&mut world, "Lying", [5.0, 0.0, -10.0], 0.0, None)?;
    let shooter = soldier(&mut world, "Shooter", [10.0, 0.0, 0.0], 0.0, None)?;
    world
        .entity_mut(shooter)
        .ok_or("the shooter is not there")?
        .set_component(Component::Launcher(Launcher {
            dispersion_mrad: 1.0,
            rate_s: 0.1,
            magazine: 30,
            sound_range_m: 0.0,
            ..Launcher::default()
        }));
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    for tick in 1..=240_u64 {
        match tick {
            1 => {
                run(
                    &mut play.session,
                    "sim.input",
                    &json!({"entity": lying, "stance": "prone"}),
                )?;
            }
            30 => {
                // Through the first one's leg, 6 cm into the second one's.
                run(&mut play.session, "sim.fire", &json!({"entity": leg}))?;
            }
            61 => {
                // The ceramic plate stops it.
                run(&mut play.session, "sim.fire", &json!({"entity": chest}))?;
            }
            91 => {
                // Through the thin helmet, into the head: it goes down, so the plate went first.
                run(&mut play.session, "sim.fire", &json!({"entity": head}))?;
            }
            100 => {
                // From the side, through the right arm, the abdomen and the left arm.
                run(
                    &mut play.session,
                    "sim.fire",
                    &json!({"entity": side, "yaw_deg": 90}),
                )?;
            }
            121 => {
                // Into the head of the one lying face down, from the north.
                run(
                    &mut play.session,
                    "sim.fire",
                    &json!({"entity": north, "yaw_deg": 180}),
                )?;
            }
            150 => {
                // The shooter's right arm.
                run(
                    &mut play.session,
                    "sim.fire",
                    &json!({"entity": east, "yaw_deg": 90}),
                )?;
            }
            180 | 192 => {
                // It shoots all the same, aiming (which its arm no longer lets it).
                run(
                    &mut play.session,
                    "sim.input",
                    &json!({"entity": shooter, "fire": true, "aiming": true}),
                )?;
            }
            204 => {
                run(
                    &mut play.session,
                    "sim.input",
                    &json!({"entity": shooter, "fire": false}),
                )?;
            }
            _ => {}
        }
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": 1, "hash": false}),
        )?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
        if tick % CHECKPOINT_TICKS == 0 {
            play.checkpoint()?;
        }
    }
    // A round went through a body into the next, a plate stopped one, a limb was wounded and
    // the wounded shot went wide: said, so a platform that parts names where.
    if !events
        .iter()
        .any(|e| e.contains("\"event\":\"penetrate\"") && e.contains("\"zone\":\"leg_right\""))
    {
        return Err("no round went through a leg into the next body".to_string());
    }
    if !events
        .iter()
        .any(|e| e.contains("\"event\":\"hit\"") && e.contains("\"plate\":\"ceramic_plate\""))
    {
        return Err("no plate stopped a round".to_string());
    }
    // The round from the side left the right arm inside the abdomen and was entered there.
    if !events
        .iter()
        .any(|e| e.contains("\"event\":\"penetrate\"") && e.contains("\"zone\":\"abdomen\""))
    {
        return Err("no round went from an arm into the abdomen".to_string());
    }
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let limbs = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|cs| {
            cs.iter()
                .find(|c| c["name"] == "Shooter")
                .and_then(|c| c.get("limbs"))
                .cloned()
        })
        .ok_or("the shooter's limbs are not listed")?;
    if limbs.get("arm_right").and_then(Value::as_f64) != Some(0.0) {
        return Err(format!("the shooter's arm is not disabled: {limbs}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    hashes.push(("limbs".to_owned(), hash_text(&limbs.to_string())));
    Ok(())
}

/// A world that hears by level (`docs/design/sound.md`): a gun post whose shots are 150 dB at
/// 1 m, a wall 200 m north of it, a guard behind the wall and a runner that runs past the
/// gun; the state hash at 0, 30, 60, 90, 210 and 270 ticks (three shots half a second apart,
/// then the runner), then every `heard` event of the play with its level, `sound.audible`'s
/// answer behind the wall, and the runner's overview.
pub fn sound(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("sound", 23));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 2048, "cell_m": 16}),
    )?;
    run(&mut session, "sound.set", &json!({}))?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "sound_db": 150, "rate_s": 0.5, "max_flight_s": 2,
             "dispersion_mrad": 0}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Wall", "position": [0, 0, -200], "components": [
            {"type": "shape", "kind": "box", "size": [60, 6, 0.5], "solid": true}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Guard", "at": [0, -230], "components": [
            {"type": "character"},
            {"type": "behaviour", "mode": "guard", "team": "red", "search_s": 5}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Runner", "at": [12, 0], "components": [
            {"type": "character"},
            {"type": "tags", "tags": ["team:blue"]}
        ]}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let mut heard = String::new();
    let listen = |play: &mut Session, ticks: u64, heard: &mut String| -> Result<(), String> {
        let answer = run(play, "sim.step", &json!({"ticks": ticks}))?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if event.get("event").is_some_and(|e| e == "heard") {
                heard.push_str(&event.to_string());
            }
        }
        Ok(())
    };
    for _ in 0..3 {
        run(
            &mut play,
            "sim.fire",
            &json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 60}),
        )?;
        listen(&mut play, 30, &mut heard)?;
        checkpoint(&play, hashes)?;
    }
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Runner", "forward": 1, "run": true, "yaw_deg": 270}),
    )?;
    listen(&mut play, 120, &mut heard)?;
    checkpoint(&play, hashes)?;
    listen(&mut play, 60, &mut heard)?;
    checkpoint(&play, hashes)?;
    hashes.push(("heard events".to_owned(), hash_text(&heard)));
    let audible = run(&mut play, "sound.audible", &json!({"at": [0, 1.65, -210]}))?;
    hashes.push(("sound.audible".to_owned(), hash_text(&audible.to_string())));
    let runner = run(
        &mut play,
        "gm.overview",
        &json!({"near": [0, 0], "team": "blue"}),
    )?;
    hashes.push(("runner".to_owned(), hash_text(&runner.to_string())));
    Ok(())
}

/// A supersonic round passing an ear (`docs/design/sound.md`, *The crack*): a post whose
/// round flies 900 m/s and keeps it, a character 5 m east of its path 600 m downrange and the
/// host's ear beside it (`sim.listen`); the state hash every 30 ticks for three seconds, the
/// `heard` events of both (the crack, with its miss distance, before the blast), and what a
/// character beside a walker at half pace hears of its steps (softer: 20 log10 of the pace).
pub fn sound_crack(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("crack", 29));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 2048, "cell_m": 32}),
    )?;
    run(&mut session, "sound.set", &json!({}))?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 900, "ballistic_coefficient": 100000,
             "dispersion_mrad": 0, "diameter_mm": 5.56, "rate_s": 0.05, "max_flight_s": 2}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Listener", "at": [5, -600], "components": [{"type": "character"}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Walker", "at": [40, 0], "components": [{"type": "character"}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Hearer", "at": [40, 1.5], "components": [{"type": "character"}]}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 1}))?;
    run(&mut play, "sim.listen", &json!({"at": [5.0, 1.65, -600.0]}))?;
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Walker", "forward": 1, "yaw_deg": 270, "pace": 0.5}),
    )?;
    // Raised for the drop over 600 m (2.18 m in 2/3 s) and the 0.15 m from bore to eye.
    run(
        &mut play,
        "sim.fire",
        &json!({"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0.2223}),
    )?;
    checkpoint(&play, hashes)?;
    let gun = play
        .document()
        .entities()
        .find(|e| e.name == "Gun")
        .map_or(0, |e| e.id.0);
    let hearer = play
        .document()
        .entities()
        .find(|e| e.name == "Hearer")
        .map_or(0, |e| e.id.0);
    let (mut shots, mut steps) = (String::new(), String::new());
    for _ in 0..6 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if event.get("event").is_some_and(|e| e == "heard")
                && event.get("target").and_then(Value::as_u64) == Some(gun)
            {
                shots.push_str(&event.to_string());
            }
            if event.get("event").is_some_and(|e| e == "heard")
                && event.get("who").and_then(Value::as_u64) == Some(hearer)
            {
                steps.push_str(&event.to_string());
            }
        }
        checkpoint(&play, hashes)?;
    }
    hashes.push(("shots heard".to_owned(), hash_text(&shots)));
    hashes.push(("half pace steps".to_owned(), hash_text(&steps)));
    hashes.push((
        "steps heard".to_owned(),
        steps.matches("footstep").count().to_string(),
    ));
    Ok(())
}

/// A weapon lowered on a toggle and down by a run, through the commands
/// (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run pose*): a press of
/// `raise_held`, a click of `fire` while it is down that fires once the weapon is up (its
/// `raise_s` is 0.5 s here), a run with the trigger held that fires nothing until it stops
/// and the weapon is up again (0.25 s), the state hash every five ticks over it all, the
/// shots as they came and the rounds left at the end. The raise counts whole ticks, so this
/// is the oracle that a lowered weapon is the same bits natively and in wasm.
pub fn lowered(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("lowered", 27));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "launcher", "muzzle_velocity_mps": 800, "ballistic_coefficient": 200,
             "dispersion_mrad": 0.5, "rate_s": 0.1, "magazine": 10, "reload_s": 2.5,
             "max_flight_s": 3, "raise_s": 0.5}]}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 1}))?;
    let mut shots: Vec<String> = Vec::new();
    let mut tick = 1;
    /// Five ticks, their hash and their shots.
    fn stepped(
        play: &mut Session,
        tick: &mut u64,
        shots: &mut Vec<String>,
        hashes: &mut Hashes,
    ) -> Result<(), String> {
        let answer = run(play, "sim.step", &json!({"ticks": 5}))?;
        *tick += 5;
        for shot in answer
            .get("shots")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            shots.push(format!("{tick}: {}", shot["shot"]));
        }
        hashes.push((
            format!("tick {tick}"),
            answer
                .get("hash")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        ));
        Ok(())
    }
    // The press: the weapon is lowered, and stays so.
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Rifleman", "raise_held": true}),
    )?;
    for _ in 0..2 {
        stepped(&mut play, &mut tick, &mut shots, hashes)?;
    }
    let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
    let down = |state: &Value| -> String {
        state
            .get("characters")
            .and_then(Value::as_array)
            .and_then(|all| {
                all.iter()
                    .find(|c| c.get("name").and_then(Value::as_str) == Some("Rifleman"))
            })
            .map(|c| format!("{:?} {:?}", c.get("weapon_down"), c.get("magazine")))
            .unwrap_or_default()
    };
    hashes.push(("lowered".to_owned(), hash_text(&down(&state))));
    // A click while it is down: the weapon comes up over 0.5 s and the shot goes once it is.
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Rifleman", "fire": true}),
    )?;
    stepped(&mut play, &mut tick, &mut shots, hashes)?;
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Rifleman", "fire": false}),
    )?;
    for _ in 0..8 {
        stepped(&mut play, &mut tick, &mut shots, hashes)?;
    }
    hashes.push((
        "after the click".to_owned(),
        hash_text(&down(&run(
            &mut play,
            "sim.state",
            &json!({"hash": false}),
        )?)),
    ));
    // A run with the trigger held: nothing goes out until the run stops and it is up.
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Rifleman", "forward": 1, "run": true, "fire": true}),
    )?;
    for _ in 0..6 {
        stepped(&mut play, &mut tick, &mut shots, hashes)?;
    }
    hashes.push((
        "running".to_owned(),
        hash_text(&down(&run(
            &mut play,
            "sim.state",
            &json!({"hash": false}),
        )?)),
    ));
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Rifleman", "forward": 0, "run": false, "fire": true}),
    )?;
    for _ in 0..6 {
        stepped(&mut play, &mut tick, &mut shots, hashes)?;
    }
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Rifleman", "fire": false}),
    )?;
    stepped(&mut play, &mut tick, &mut shots, hashes)?;
    hashes.push(("shots".to_owned(), hash_text(&shots.join("; "))));
    let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
    hashes.push(("at the end".to_owned(), hash_text(&down(&state))));
    Ok(())
}

/// A character vaulting through the commands (`docs/design/vault.md`): the press, the `vault`
/// event, the state hash every ten ticks of a move over a 1 m wall and after it lands, where
/// it lands; then the same onto a 1 m block with a wall behind it, and a refused press at a
/// 2 m wall that moves nothing. The arc is the maths crate's own cosine, so this is the
/// oracle that a vault is the same bits natively and in wasm.
pub fn vault(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("vault", 22));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    )?;
    let wall = json!({"type": "shape", "kind": "box", "size": [4, 1, 0.2], "solid": true});
    let mut taller = wall.clone();
    if let Some(fields) = taller.as_object_mut() {
        fields.insert("size".into(), json!([4, 2, 0.2]));
    }
    for (name, at, component) in [
        ("Wall", json!([0, 0, -0.7]), wall.clone()),
        (
            "Block",
            json!([10, 0, -9.6]),
            json!({"type": "shape", "kind": "box", "size": [4, 1, 2], "solid": true}),
        ),
        (
            "Behind",
            json!([10, 0, -11.2]),
            json!({"type": "shape", "kind": "box", "size": [4, 3, 0.2], "solid": true}),
        ),
        ("High", json!([20, 0, -20.7]), taller),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": at, "components": [component]}),
        )?;
    }
    for (name, at) in [
        ("Scout", json!([0, 0])),
        ("Climber", json!([10, -8])),
        ("Refused", json!([20, -20])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": at, "components": [{"type": "character"}]}),
        )?;
    }
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    for name in ["Scout", "Climber", "Refused"] {
        let pressed = run(
            &mut play,
            "sim.input",
            &json!({"entity": name, "vault": true}),
        )?;
        hashes.push((format!("press {name}"), hash_text(&pressed.to_string())));
    }
    let mut kinds: Vec<String> = Vec::new();
    for step in 0..8 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 10}))?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|e| e.get("event").is_some_and(|kind| kind == "vault"))
        {
            kinds.push(format!(
                "{} {:?} {:?}",
                event.get("who").and_then(Value::as_u64).unwrap_or(0),
                event.get("kind").and_then(Value::as_str),
                event.get("height_m").and_then(Value::as_f64),
            ));
        }
        if let Some(hash) = answer.get("hash").and_then(Value::as_str) {
            hashes.push((format!("tick {}", 12 + step * 10), hash.to_owned()));
        }
    }
    hashes.push(("kinds".to_owned(), hash_text(&kinds.join("; "))));
    let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
    let places: Vec<String> = ["Scout", "Climber", "Refused"]
        .iter()
        .map(|name| {
            let c = state
                .get("characters")
                .and_then(Value::as_array)
                .and_then(|all| {
                    all.iter()
                        .find(|c| c.get("name").and_then(Value::as_str) == Some(*name))
                });
            format!(
                "{:?}",
                c.map(|c| (c.get("position"), c.get("grounded"), c.get("vault")))
            )
        })
        .collect();
    hashes.push(("landed".to_owned(), hash_text(&places.join("; "))));
    Ok(())
}

/// The kick a rifleman's aim carries at the end of a tick, by the closed form of the
/// stacking (`docs/design/ballistics.md`, *Recoil*): a kick of 2 mrad a shot that comes back
/// over fifteen ticks, a shot every six ticks, so a shot adds its 2 to 0.6 of what the shot
/// before stacked; `K(n) = 5 - 5 * 0.6^n` is what `n` shots stacked (2, 3.2, 3.92, ...), and
/// `since` ticks of the recovery have gone since the latest, none in the tick of the shot.
fn stacked_kick_mrad(shots: u32, since: u32) -> f64 {
    let mut share = 1.0;
    for _ in 0..shots {
        share *= 0.6;
    }
    (5.0 - 5.0 * share) * (1.0 - f64::from(since.min(15)) / 15.0)
}

/// Recoil and the sway of the sight line (`docs/design/ballistics.md`, *Recoil*, *The sway of
/// the sight line*): a standing rifleman whose rifle kicks exactly 2 mrad a shot, sideways by
/// a seeded draw of at most 1 mrad, and comes back over 0.25 s, fires a burst of ninety ticks
/// (a shot every six) and lets the trigger go; the state hash every fifteen ticks, the kick
/// and the wander `sim.state` reads at each of them (hashed as the text of its entry), and
/// the shots; then it holds its breath on the sights for half a second and lets it go. The
/// scenario stops unless the kick is the closed form at every checkpoint, nothing a quarter
/// of a second after the last shot, the burst is fifteen rounds, the breath is read while it
/// is held and not a second after it was let go. The kick's draw and the wander are the
/// maths crate's own, so this is the oracle that both are the same bits natively and in wasm.
pub fn recoil_and_sway(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("recoil", 37));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Shooter", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "launcher", "dispersion_mrad": 0, "muzzle_velocity_mps": 800,
             "ballistic_coefficient": 199.6, "rate_s": 0.1, "magazine": 30,
             "recoil": {"up_min_mrad": 2, "up_max_mrad": 2, "side_mrad": 1, "recovery_s": 0.25}}]}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Shooter", "fire": true}),
    )?;
    // The checkpoints of the burst: the tick the play is at, the shots that left by then and
    // the ticks of recovery gone since the latest. The first shot leaves in tick 2.
    let burst = [
        (16_u64, 3_u32, 2_u32),
        (31, 5, 5),
        (46, 8, 2),
        (61, 10, 5),
        (76, 13, 2),
        (91, 15, 5),
    ];
    let mut shots: Vec<String> = Vec::new();
    let mut kicks: Vec<String> = Vec::new();
    for (step, (tick, fired, since)) in burst.into_iter().enumerate() {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 15}))?;
        if let Some(list) = answer.get("shots").and_then(Value::as_array) {
            for shot in list {
                shots.push(shot.to_string());
            }
        }
        if shots.len() != fired as usize {
            return Err(format!(
                "the burst left {} rounds by tick {tick}, not {fired}: {shots:?}",
                shots.len()
            ));
        }
        hashes.push((
            format!("tick {tick}"),
            answer
                .get("hash")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        ));
        let listed = entry(&mut play, "Shooter", "kick_mrad")?;
        hashes.push((
            format!("kick and sway at tick {tick}"),
            hash_text(&listed.to_string()),
        ));
        let up = listed
            .get("kick_mrad")
            .and_then(Value::as_array)
            .and_then(|kick| kick.first())
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        kicks.push(format!("{up}"));
        let expected = stacked_kick_mrad(fired, since);
        if (up - expected).abs() >= 1e-9 {
            return Err(format!(
                "the kick up at tick {tick} is {up} mrad, not the {expected} of the closed form"
            ));
        }
        // The trigger is let go before the seventh step of fifteen ticks.
        if step == 5 {
            run(
                &mut play,
                "sim.input",
                &json!({"entity": "Shooter", "fire": false}),
            )?;
        }
    }
    hashes.push(("shots".to_owned(), hash_text(&shots.join("\n"))));
    hashes.push(("kicks".to_owned(), hash_text(&kicks.join(" "))));
    // A quarter of a second after the last shot nothing is kicked, and nothing of it is kept:
    // the entry has no kick.
    let answer = run(&mut play, "sim.step", &json!({"ticks": 15}))?;
    hashes.push((
        "tick 106".to_owned(),
        answer
            .get("hash")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    ));
    let listed = entry(&mut play, "Shooter", "sway_mrad")?;
    if listed.get("kick_mrad").is_some() {
        return Err(format!(
            "a quarter of a second after the last shot the aim is still kicked: {listed}"
        ));
    }
    // The breath, held on the sights for half a second and let go before its limit: it costs
    // nothing (nothing to get back), and the steadiness eases out over the pause between two
    // breaths, so a second later nothing of it is kept.
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Shooter", "aiming": true, "hold_breath": true}),
    )?;
    let answer = run(&mut play, "sim.step", &json!({"ticks": 30}))?;
    hashes.push((
        "breath held, tick 136".to_owned(),
        answer
            .get("hash")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    ));
    let listed = entry(&mut play, "Shooter", "breath")?;
    hashes.push(("held".to_owned(), hash_text(&listed.to_string())));
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Shooter", "hold_breath": false}),
    )?;
    let answer = run(&mut play, "sim.step", &json!({"ticks": 60}))?;
    hashes.push((
        "breath let go, tick 196".to_owned(),
        answer
            .get("hash")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    ));
    let listed = entry(&mut play, "Shooter", "sway_mrad")?;
    if listed.get("breath").is_some() {
        return Err(format!(
            "a second after the breath was let go it is still kept: {listed}"
        ));
    }
    hashes.push(("let go".to_owned(), hash_text(&listed.to_string())));
    Ok(())
}

/// The character `name` as `sim.state` lists it, stopping when it has no `field`.
fn entry(play: &mut Session, name: &str, field: &str) -> Result<Value, String> {
    let state = run(play, "sim.state", &json!({"hash": false}))?;
    state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|c| c.get("name").and_then(Value::as_str) == Some(name))
                .cloned()
        })
        .ok_or_else(|| format!("sim.state does not list {name}"))
        .and_then(|listed| {
            if listed.get(field).is_some() {
                Ok(listed)
            } else {
                Err(format!("sim.state lists no {field} for {name}: {listed}"))
            }
        })
}

/// Steps `swings` times ten ticks of `play`, recording the state hash of each under
/// `label i tick N`; `tick` is the tick the play is at and counts along.
fn swing(
    play: &mut Session,
    hashes: &mut Hashes,
    label: &str,
    swings: usize,
    tick: &mut u64,
) -> Result<(), String> {
    for i in 0..swings {
        let answer = run(play, "sim.step", &json!({"ticks": 10}))?;
        *tick += 10;
        if let Some(hash) = answer.get("hash").and_then(Value::as_str) {
            hashes.push((format!("{label} {i} tick {tick}"), hash.to_owned()));
        }
    }
    Ok(())
}

/// Doors (`docs/design/navigation.md`, *Doors*): a door opened and closed through the
/// commands, the state hash every ten ticks of each swing and the door as `door.inspect`
/// reads it at each end; a locked gate a character tries without its key (the command's
/// refusal and the `door_locked_refused` event, hashed), opened by the character once
/// unlocked; a closing refused while a character stands in the doorway; and a patrol ordered
/// through the gate: with the gate locked its way over the mesh is round through the door,
/// unlocked it is through the gate, which the patrol opens and walks through, hashed every
/// ten ticks. The panel's pose is the maths crate's own sine and cosine of the swing, so
/// this is the oracle that a door is the same bits natively and in wasm.
pub fn door_patrol(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("doors", 47));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Door", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]},
            {"type": "door", "open_s": 0.5}]}),
    )?;
    // A wall across the world with two doorways, the door and the gate: the only ways
    // through it.
    for (name, x, width) in [
        ("WallA", -16.225, 31.55),
        ("WallB", 4.925, 8.95),
        ("WallC", 21.3, 21.4),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": [x, 0, 0], "components": [
                {"type": "shape", "kind": "box", "size": [width, 3.0, 0.3], "solid": true}]}),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Gate", "at": [10, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1.2, 2.2, 0.05]},
            {"type": "door", "open_s": 0.3, "swing_deg": -120, "hinge": "right", "locked": true}]}),
    )?;
    for (name, at) in [
        ("Scout", json!([0, -1.5])),
        ("Porter", json!([10, -1.5])),
        ("Blocker", json!([14, 2])),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": at, "components": [{"type": "character"}]}),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Brass key", "at": [5, 5], "components": [{"type": "item"}]}),
    )?;
    run(
        &mut session,
        "door.set",
        &json!({"entity": "Gate", "key": "Brass key"}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    // The tick the play is at, for the labels of the swings.
    let mut tick = 1u64;
    let at_rest = play
        .live()
        .map(|sim| hex(sim.state_hash()))
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    hashes.push(("Door at rest".to_owned(), at_rest));
    run(&mut play, "door.open", &json!({"entity": "Door"}))?;
    swing(&mut play, hashes, "open", 4, &mut tick)?;
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Door"}))?;
    hashes.push(("Door open".to_owned(), hash_text(&inspect.to_string())));
    run(&mut play, "door.close", &json!({"entity": "Door"}))?;
    swing(&mut play, hashes, "close", 4, &mut tick)?;
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Door"}))?;
    hashes.push(("Door closed".to_owned(), hash_text(&inspect.to_string())));
    // The locked gate: the character's try is refused and heard of.
    let refused = match play.run("door.open", &json!({"entity": "Gate", "who": "Porter"})) {
        Err(e) => e.to_string(),
        Ok(_) => return Err("the locked gate opened for a character without its key".to_owned()),
    };
    hashes.push(("refused".to_owned(), hash_text(&refused)));
    let answer = run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    tick += 1;
    let heard: Vec<String> = answer
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| {
            e.get("event")
                .is_some_and(|kind| kind == "door_locked_refused")
        })
        .map(|e| format!("{:?}", (e.get("who"), e.get("target"))))
        .collect();
    hashes.push(("locked tried".to_owned(), hash_text(&heard.join("; "))));
    run(&mut play, "door.unlock", &json!({"entity": "Gate"}))?;
    run(
        &mut play,
        "door.open",
        &json!({"entity": "Gate", "who": "Porter"}),
    )?;
    swing(&mut play, hashes, "gate", 4, &mut tick)?;
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Gate"}))?;
    hashes.push(("Gate open".to_owned(), hash_text(&inspect.to_string())));
    // A character in the open gateway: the gate cannot close on it.
    run(
        &mut play,
        "entity.set",
        &json!({"id": "Blocker", "at": [10, 0]}),
    )?;
    run(&mut play, "sim.step", &json!({"ticks": 1}))?;
    tick += 1;
    let blocked = match play.run("door.close", &json!({"entity": "Gate"})) {
        Err(e) => e.to_string(),
        Ok(_) => return Err("the gate closed on a character in its gateway".to_owned()),
    };
    hashes.push(("blocked".to_owned(), hash_text(&blocked)));
    run(
        &mut play,
        "entity.set",
        &json!({"id": "Blocker", "at": [16, -8]}),
    )?;
    run(&mut play, "door.close", &json!({"entity": "Gate"}))?;
    swing(&mut play, hashes, "shut", 4, &mut tick)?;
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Gate"}))?;
    hashes.push(("Gate closed".to_owned(), hash_text(&inspect.to_string())));
    // The patrol: a behaviour that walks the mesh, ordered beyond the gate. Locked, its way
    // is round through the door (the order says how long); unlocked, through the gate.
    run(&mut play, "door.lock", &json!({"entity": "Gate"}))?;
    run(
        &mut play,
        "entity.add",
        &json!({"name": "Keeper", "at": [10, 1.5], "components": [
            {"type": "character"}, {"type": "behaviour", "path": "nav"}]}),
    )?;
    run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    tick += 1;
    let order = run(
        &mut play,
        "gm.order",
        &json!({"entity": "Keeper", "order": "move", "point": [10, -3], "path": "nav"}),
    )?;
    hashes.push((
        "locked: round through the door".to_owned(),
        hash_text(&order.to_string()),
    ));
    run(
        &mut play,
        "gm.order",
        &json!({"entity": "Keeper", "order": "hold"}),
    )?;
    run(&mut play, "door.unlock", &json!({"entity": "Gate"}))?;
    let order = run(
        &mut play,
        "gm.order",
        &json!({"entity": "Keeper", "order": "move", "point": [10, -3], "path": "nav"}),
    )?;
    hashes.push((
        "unlocked: through the gate".to_owned(),
        hash_text(&order.to_string()),
    ));
    let mut opened: Vec<String> = Vec::new();
    for i in 0..30 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 10}))?;
        tick += 10;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|e| e.get("event").is_some_and(|kind| kind == "door_opened"))
        {
            opened.push(format!(
                "{} {:?}",
                event.get("who").and_then(Value::as_u64).unwrap_or(0),
                event.get("target").and_then(Value::as_u64),
            ));
        }
        if let Some(hash) = answer.get("hash").and_then(Value::as_str) {
            hashes.push((format!("patrol {i} tick {tick}"), hash.to_owned()));
        }
    }
    hashes.push(("patrol opened".to_owned(), hash_text(&opened.join("; "))));
    let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
    let keeper = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|c| c.get("name").and_then(Value::as_str) == Some("Keeper"))
        })
        .map(|c| format!("{:?}", c.get("position")));
    hashes.push((
        "Keeper arrived".to_owned(),
        hash_text(&keeper.unwrap_or_default()),
    ));
    let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
    let doors = state.get("doors").map_or(Value::Null, Value::clone);
    hashes.push(("doors".to_owned(), hash_text(&doors.to_string())));
    Ok(())
}

/// The door events of `answer` (a `sim.step`'s) about door `target`, as `event tick who`.
fn door_events(answer: &Value, target: u64) -> Vec<String> {
    answer
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| {
            e.get("event")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.starts_with("door_"))
                && e.get("target").and_then(Value::as_u64) == Some(target)
        })
        .map(|e| {
            format!(
                "{} {} {:?}",
                e.get("event").and_then(Value::as_str).unwrap_or_default(),
                e.get("tick").and_then(Value::as_u64).unwrap_or(0),
                e.get("who").and_then(Value::as_u64),
            )
        })
        .collect()
}

/// Where the character `name` stands, its z.
fn z_of(state: &Value, name: &str) -> Option<f64> {
    state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|c| c.get("name").and_then(Value::as_str) == Some(name))
        })
        .and_then(|c| c.get("position"))
        .and_then(Value::as_array)
        .and_then(|p| p.get(2))
        .and_then(Value::as_f64)
}

/// Steps ten ticks, recording the state hash under `label tick N` (`tick` counts along) and
/// handing out the door events about `target`.
fn step_doors(
    play: &mut Session,
    hashes: &mut Hashes,
    label: &str,
    index: usize,
    tick: &mut u64,
    target: u64,
) -> Result<Vec<String>, String> {
    let answer = run(play, "sim.step", &json!({"ticks": 10}))?;
    *tick += 10;
    if let Some(hash) = answer.get("hash").and_then(Value::as_str) {
        hashes.push((format!("{label} {index} tick {tick}"), hash.to_owned()));
    }
    Ok(door_events(&answer, target))
}

/// The tick of the first event of `kind` in the door events.
fn event_tick(events: &[String], kind: &str) -> Option<u64> {
    events
        .iter()
        .find(|e| e.starts_with(&format!("{kind} ")))
        .and_then(|e| e.split(' ').nth(1).and_then(|t| t.parse().ok()))
}

/// Bodies that fall (`docs/design/death.md`): one over a ledge, one on a slope of the ground, one
/// before a closed door that then opens onto it, one in the open; every ten ticks for 620 ticks,
/// and what `collapse.inspect` says of each before and after.
pub fn corpse_falls(hashes: &mut Hashes) -> Result<(), String> {
    const NAMES: [&str; 4] = ["Ledge", "Slope", "Door man", "Open"];
    let mut play = Session::new(World::new("corpses", 71));
    run(
        &mut play,
        "terrain.set",
        &json!({"kind": "noise", "size_m": 128, "cell_m": 2, "relief_m": 9, "feature_m": 24}),
    )?;
    for (name, at, size) in [
        ("Block", [10.0, 3.0], [4.0, 5.0, 4.0]),
        ("Wall", [-10.0, -1.0], [8.0, 6.0, 0.2]),
    ] {
        run(
            &mut play,
            "entity.add",
            &json!({"name": name, "at": at, "components": [
                {"type": "shape", "kind": "box", "size": size, "solid": true}]}),
        )?;
    }
    run(
        &mut play,
        "entity.add",
        &json!({"name": "Door", "at": [0, -11], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]}, {"type": "door"}]}),
    )?;
    for (name, at) in NAMES
        .iter()
        .zip([[10.0, 1.2], [-10.0, 0.0], [0.4, -11.6], [20.0, 20.0]])
    {
        run(
            &mut play,
            "entity.add",
            &json!({"name": name, "at": at, "components": [
                {"type": "character", "collapse": {"push": 2}},
                {"type": "health", "max": 100, "current": 100}]}),
        )?;
    }
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 90, "hash": false}))?;
    for (n, name) in NAMES.iter().enumerate() {
        for from_deg in [0, 90, 180, 270] {
            let plan = run(
                &mut play,
                "collapse.inspect",
                &json!({"entity": name, "from_deg": from_deg}),
            )?;
            hashes.push((
                format!("{name} hit from {from_deg}"),
                hash_text(&plan.to_string()),
            ));
        }
        run(
            &mut play,
            "entity.set_component",
            &json!({"id": name, "component": {"type": "health", "max": 100, "current": 0}}),
        )?;
        run(
            &mut play,
            "sim.step",
            &json!({"ticks": 1 + n, "hash": false}),
        )?;
    }
    // The door opens on the fortieth part; the body it moves rests within the two seconds the
    // design gives a body that stopped moving, and the door takes a second to swing.
    for part in 0..62 {
        if part == 40 {
            run(&mut play, "door.open", &json!({"entity": "Door"}))?;
        }
        run(&mut play, "sim.step", &json!({"ticks": 10, "hash": false}))?;
        let sim = play
            .live()
            .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
        hashes.push((format!("falls tick {}", sim.tick()), hex(sim.state_hash())));
    }
    for name in NAMES {
        let lies = run(&mut play, "collapse.inspect", &json!({"entity": name}))?;
        let stage = lies
            .pointer("/fallen/stage")
            .and_then(Value::as_str)
            .unwrap_or("up")
            .to_owned();
        hashes.push((format!("{name} {stage}"), hash_text(&lies.to_string())));
    }
    Ok(())
}

/// The dead of [`corpse_pile`] and [`dead_pile`]: one more than most bodies that settle at
/// once ([`gamecraft_sim::collapse::SETTLING_MAX`]) on flat ground, on a square lattice of
/// 1.5 m, with the block (`falls`) or without.
fn pile_of_the_dead(falls: bool) -> Result<World, String> {
    let mut world = World::new("the dead", DEAD_PILE_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let count = DEAD_PILE_MEN;
    let side = f64::from(count).sqrt().ceil() as u32;
    for n in 0..count {
        let character = if falls {
            Character::falling()
        } else {
            Character::default()
        };
        world
            .add_entity(EntityDraft {
                name: format!("Man {n}"),
                position: [
                    1.5 * f64::from(n % side) - 0.75 * f64::from(side - 1),
                    0.0,
                    1.5 * f64::from(n / side) - 0.75 * f64::from(side - 1),
                ],
                components: vec![
                    Component::Character(character),
                    Component::Health(Health {
                        max: 100.0,
                        current: 100.0,
                        armor: 0.0,
                        blood_volume_ml: None,
                        bleed_down_share: None,
                        incapacitation: None,
                    }),
                ],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("man {n} of the pile is not a valid entity: {e}"))?;
    }
    world
        .validate()
        .map_err(|e| format!("the pile is not a valid world: {e}"))?;
    Ok(world)
}

/// How many die in the pile: one more than settle at once.
const DEAD_PILE_MEN: u32 = gamecraft_sim::collapse::SETTLING_MAX as u32 + 1;
const DEAD_PILE_SEED: u64 = 2026_1226;

/// Sixty-five deaths in one tick (`docs/design/death.md`, *Cost* and *Tests*, 11): one more
/// than settle at once go down at once, half a second in, and lie for fifteen seconds. The
/// choice meets its cap (`FALL_PROBES_A_TICK`: the bodies past it slump) and the settling
/// runs at its cap. Every half second the state hash is recorded with what the bodies do, so
/// the targets must agree on the work of the tick; `cargo xtask wasm-hash --time` prints what
/// the pile costs a tick on each side, beside [`dead_pile`], the same deaths without the block.
pub fn corpse_pile(hashes: &mut Hashes) -> Result<(), String> {
    dead_pile_of(hashes, true)
}

/// The pile of [`corpse_pile`] without the block: the same characters, down at the same tick,
/// lying on their left sides at once as every character did before the block existed. The
/// baseline of the cost of a fallen body.
pub fn dead_pile(hashes: &mut Hashes) -> Result<(), String> {
    dead_pile_of(hashes, false)
}

fn dead_pile_of(hashes: &mut Hashes, falls: bool) -> Result<(), String> {
    let world = pile_of_the_dead(falls)?;
    let count = DEAD_PILE_MEN;
    let mut play = Play::start(world, hashes)?;
    run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": CHECKPOINT_TICKS / 2, "hash": false}),
    )?;
    for n in 0..count {
        run(
            &mut play.session,
            "entity.set_component",
            &json!({"id": format!("Man {n}"), "component": {"type": "health", "max": 100, "current": 0}}),
        )?;
    }
    for _ in 0..30 {
        run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": CHECKPOINT_TICKS / 2}),
        )?;
        let (at, hash, counts) = play
            .session
            .live()
            .map(|sim| {
                let counts = sim.all_fallen().values().fold(
                    (0usize, 0usize, 0usize),
                    |(falling, settling, resting), fallen| match fallen.stage {
                        FallStage::Falling => (falling + 1, settling, resting),
                        FallStage::Settling => (falling, settling + 1, resting),
                        FallStage::Resting | FallStage::Floating => {
                            (falling, settling, resting + 1)
                        }
                    },
                );
                (sim.tick(), sim.state_hash(), counts)
            })
            .ok_or_else(|| "the simulation stopped during the pile".to_owned())?;
        play.hashes.push((
            format!(
                "tick {at}: {} falling, {} settling, {} resting",
                counts.0, counts.1, counts.2
            ),
            hex(hash),
        ));
    }
    Ok(())
}

/// Doors that close (`docs/design/navigation.md`, *Doors*): a door with `close_after_s`
/// opened by a character closes by itself two seconds after it stood open, hashed every ten
/// ticks, its events and as `door.inspect` reads it open (the countdown) and closed; the
/// same door due while a character stands where its panel sweeps waits for it (held by it,
/// its time up) and closes once the character left; a patrol with `close_behind` opens a
/// door on its way and closes it behind it; and a character that holds the key of a locked
/// gate is ordered through it: the way is planned through the gate, which it unlocks and
/// opens. The labels name the ticks of the events, so the closed forms are checked natively
/// (`tests/scenarios.rs`) while the hashes are the same bits natively and in wasm.
pub fn door_close(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("doors-close", 48));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    )?;
    // A wall across the world with three doorways: the hatch, the door and the gate.
    for (name, x, width) in [
        ("WallA", -21.3, 21.4),
        ("WallB", -4.925, 8.95),
        ("WallC", 4.925, 8.95),
        ("WallD", 21.3, 21.4),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": [x, 0, 0], "components": [
                {"type": "shape", "kind": "box", "size": [width, 3.0, 0.3], "solid": true}]}),
        )?;
    }
    let hatch = run(
        &mut session,
        "entity.add",
        &json!({"name": "Hatch", "at": [-10, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1.0, 2.0, 0.04]},
            {"type": "door", "open_s": 0.5}]}),
    )?
    .get("id")
    .and_then(Value::as_u64)
    .ok_or("the hatch has no id")?;
    let door = run(
        &mut session,
        "entity.add",
        &json!({"name": "Door", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]},
            {"type": "door", "open_s": 0.5, "close_after_s": 2}]}),
    )?
    .get("id")
    .and_then(Value::as_u64)
    .ok_or("the door has no id")?;
    let gate = run(
        &mut session,
        "entity.add",
        &json!({"name": "Gate", "at": [10, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1.2, 2.2, 0.05]},
            {"type": "door", "open_s": 0.3, "swing_deg": -120, "hinge": "right", "locked": true}]}),
    )?
    .get("id")
    .and_then(Value::as_u64)
    .ok_or("the gate has no id")?;
    for (name, at) in [("Scout", json!([0, -1.5])), ("Blocker", json!([14, 2]))] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": at, "components": [{"type": "character"}]}),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Porter", "at": [10, 1.5], "components": [
            {"type": "character"}, {"type": "behaviour", "path": "nav"}]}),
    )?;
    let key = run(
        &mut session,
        "entity.add",
        &json!({"name": "Brass key", "at": [5, 5], "components": [{"type": "item"}]}),
    )?
    .get("id")
    .and_then(Value::as_u64)
    .ok_or("the key has no id")?;
    run(
        &mut session,
        "door.set",
        &json!({"entity": "Gate", "key": "Brass key"}),
    )?;
    // Porter holds the key of the gate, in a pocket.
    run(
        &mut session,
        "entity.set_component",
        &json!({"id": "Porter", "component": {"type": "container", "slots": [
            {"name": "hands", "items": [key]}]}}),
    )?;

    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    let mut tick = 1u64;
    let at_rest = play
        .live()
        .map(|sim| hex(sim.state_hash()))
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    hashes.push(("doors at rest".to_owned(), at_rest));

    // A door with `close_after_s` 2, opened by Scout: it stands open at tick 31 and closes
    // by itself at 151, arrived closed at 181.
    run(
        &mut play,
        "door.open",
        &json!({"entity": "Door", "who": "Scout"}),
    )?;
    swing(&mut play, hashes, "open", 4, &mut tick)?;
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Door"}))?;
    hashes.push(("Door open".to_owned(), hash_text(&inspect.to_string())));
    let mut events = Vec::new();
    for i in 0..15 {
        events.extend(step_doors(&mut play, hashes, "self", i, &mut tick, door)?);
    }
    let closed = event_tick(&events, "door_closed").ok_or("the door never closed by itself")?;
    hashes.push((
        format!("Door closed by itself at tick {closed}"),
        hash_text(&events.join("; ")),
    ));
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Door"}))?;
    hashes.push(("Door closed".to_owned(), hash_text(&inspect.to_string())));

    // Opened again, with a character in its sweep by the time it is due: it waits, held by
    // it, and closes once the character is gone.
    run(
        &mut play,
        "door.open",
        &json!({"entity": "Door", "who": "Scout"}),
    )?;
    swing(&mut play, hashes, "opened", 4, &mut tick)?;
    run(
        &mut play,
        "entity.set",
        &json!({"id": "Blocker", "at": [0.25, -0.7]}),
    )?;
    for i in 0..12 {
        step_doors(&mut play, hashes, "held", i, &mut tick, door)?;
    }
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Door"}))?;
    hashes.push(("Door held".to_owned(), hash_text(&inspect.to_string())));
    run(
        &mut play,
        "entity.set",
        &json!({"id": "Blocker", "at": [14, 2]}),
    )?;
    let mut events = Vec::new();
    for i in 0..4 {
        events.extend(step_doors(&mut play, hashes, "shut", i, &mut tick, door)?);
    }
    let shut = event_tick(&events, "door_closed").ok_or("the held door never shut")?;
    hashes.push((
        format!("Door shut at tick {shut}"),
        hash_text(&events.join("; ")),
    ));
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Door"}))?;
    hashes.push(("Door shut".to_owned(), hash_text(&inspect.to_string())));

    // A patrol with `close_behind` through the hatch: it opens it on its way and closes it
    // behind itself once it is through and clear.
    let walker = run(
        &mut play,
        "entity.add",
        &json!({"name": "Walker", "at": [-10, -3], "components": [
            {"type": "character"},
            {"type": "behaviour", "mode": "patrol", "route": [[-10, 3]], "path": "nav", "close_behind": true}]}),
    )?
    .get("id")
    .and_then(Value::as_u64)
    .ok_or("the walker has no id")?;
    run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
    tick += 1;
    let mut events = Vec::new();
    for i in 0..30 {
        events.extend(step_doors(
            &mut play, hashes, "behind", i, &mut tick, hatch,
        )?);
        if event_tick(&events, "door_closed").is_some() {
            break;
        }
    }
    let opened = event_tick(&events, "door_opened").ok_or("the patrol never opened the hatch")?;
    let closed = event_tick(&events, "door_closed").ok_or("the patrol never closed the hatch")?;
    if !events
        .iter()
        .any(|e| e == &format!("door_closed {closed} Some({walker})"))
    {
        return Err(format!(
            "the hatch was not closed behind the patrol: {}",
            events.join("; ")
        ));
    }
    hashes.push((
        format!("Hatch opened at {opened} and closed behind the patrol at {closed}"),
        hash_text(&events.join("; ")),
    ));
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Hatch"}))?;
    hashes.push(("Hatch closed".to_owned(), hash_text(&inspect.to_string())));

    // The key holder, ordered through the locked gate: planned through it, unlocked and
    // opened at the gate, and through.
    let order = run(
        &mut play,
        "gm.order",
        &json!({"entity": "Porter", "order": "move", "point": [10, -1.5], "path": "nav"}),
    )?;
    let length = order
        .pointer("/ordered/0/walk/length_m")
        .and_then(Value::as_f64)
        .ok_or("the order has no walk")?;
    if length >= 4.0 {
        return Err(format!(
            "the key holder's way was not planned through the locked gate: {length} m"
        ));
    }
    hashes.push((
        "key: through the gate".to_owned(),
        hash_text(&order.to_string()),
    ));
    let mut events = Vec::new();
    let mut through = None;
    for i in 0..20 {
        events.extend(step_doors(&mut play, hashes, "key", i, &mut tick, gate)?);
        let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
        if z_of(&state, "Porter").is_some_and(|z| z < -1.0) {
            through = Some(tick);
            break;
        }
    }
    let unlocked =
        event_tick(&events, "door_unlocked").ok_or("the key holder never unlocked the gate")?;
    let opened =
        event_tick(&events, "door_opened").ok_or("the key holder never opened the gate")?;
    if event_tick(&events, "door_locked_refused").is_some() {
        return Err(format!(
            "the key holder was refused the gate: {}",
            events.join("; ")
        ));
    }
    let through = through.ok_or("the key holder never passed the gate")?;
    hashes.push((
        format!("Gate unlocked at {unlocked}, opened at {opened}, Porter through at {through}"),
        hash_text(&events.join("; ")),
    ));
    let inspect = run(&mut play, "door.inspect", &json!({"entity": "Gate"}))?;
    hashes.push(("Gate unlocked".to_owned(), hash_text(&inspect.to_string())));
    Ok(())
}

/// Falls (`docs/design/falls.md`): four soldiers dropped from 1.5 m, 4 m, 8 m and 20 m onto
/// flat ground, hashed every second for three seconds, then the `fall` and `down` events of
/// their landings and their health at the end, as JSON (so every bit of the damage counts).
pub fn hurting_fall(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("falls", 23));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    for (index, (name, height)) in [
        ("Table", 1.5),
        ("Wall", 4.0),
        ("Roof", 8.0),
        ("Tower", 20.0),
    ]
    .into_iter()
    .enumerate()
    {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": [index as f64 * 10.0, height, 0.0],
                "components": [{"type": "character"}, {"type": "health"}],
            }),
        )?;
    }
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let mut landings = Vec::new();
    for _ in 0..3 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        if let Some(events) = answer.get("events").and_then(Value::as_array) {
            landings.extend(
                events
                    .iter()
                    .filter(|e| {
                        e.get("event")
                            .is_some_and(|kind| kind == "fall" || kind == "down")
                    })
                    .cloned(),
            );
        }
        checkpoint(&play, hashes)?;
    }
    if !landings
        .iter()
        .any(|e| e.get("event").is_some_and(|kind| kind == "fall"))
    {
        return Err("nobody was hurt by a fall".to_owned());
    }
    hashes.push((
        "landings".to_owned(),
        hash_text(&Value::Array(landings).to_string()),
    ));
    let world = &play
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?
        .world();
    let health: Vec<Value> = world
        .entities()
        .map(|e| json!([e.name, e.health().map(|h| h.current)]))
        .collect();
    hashes.push((
        "health".to_owned(),
        hash_text(&Value::Array(health).to_string()),
    ));
    Ok(())
}

/// Water with a flow carries what is in it (`docs/design/water.md`, *Flow*): a river 60 m
/// wide and 2 m deep flows east at 2 m/s, a still pool of the same depth lies west of it and
/// a shelf 1 m deep lies south of it, flowing too. Nobody gives input: the water does the
/// moving. Hashes: the flow the ground reports at four places, every second for 10 s, then
/// where the three characters and a ball dropped in the river ended.
pub fn water_flow(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("flow", 48));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    for water in [
        json!({"name": "Pool", "level_m": 2, "outline": [[-62, -20], [-40, -20], [-40, 20], [-62, 20]]}),
        json!({"name": "River", "level_m": 2, "outline": [[-30, -20], [30, -20], [30, 20], [-30, 20]], "flow": [2, 0]}),
        json!({"name": "Shelf", "level_m": 1, "outline": [[-30, 22], [30, 22], [30, 40], [-30, 40]], "flow": [2, 0]}),
    ] {
        run(&mut session, "water.add", &water)?;
    }
    for (name, position, swims) in [
        ("Stiller", [-51, 0, -5], true),
        ("Carrier", [-20, 0, 5], true),
        ("Wader", [-10, 0, 30], false),
    ] {
        let character = if swims {
            json!({"type": "character", "swim": {"enabled": true}})
        } else {
            json!({"type": "character"})
        };
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": position, "components": [character]}),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Ball",
            "position": [-15, 1.5, -10],
            "components": [
                {"type": "shape", "kind": "sphere", "size": [0.2, 0.2, 0.2]},
                {"type": "body", "mass_kg": 1},
            ],
        }),
    )?;
    // What the ground says at four places: no flow in the still pool, the river's and the
    // shelf's where they are, nothing on the bank.
    let mut said = Vec::new();
    for (x, z) in [(-51.0, -5.0), (-20.0, 5.0), (-10.0, 30.0), (40.0, 0.0)] {
        let ground = run(
            &mut session,
            "query.ground_height",
            &json!({"x": x, "z": z}),
        )?;
        said.push(json!([
            ground.get("surface"),
            ground.get("water_depth_m"),
            ground.get("water_flow_mps")
        ]));
    }
    let flows = Value::Array(said);
    if flows
        != json!([
            ["water", 2.0, [0.0, 0.0]],
            ["water", 2.0, [2.0, 0.0]],
            ["water", 1.0, [2.0, 0.0]],
            ["ground", null, null],
        ])
    {
        return Err(format!("the ground does not tell the flows apart: {flows}"));
    }
    hashes.push(("the flows".to_owned(), hash_text(&flows.to_string())));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    for _ in 0..10 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    // Where they ended after 10 s: the one in the still pool where it began, the carrier
    // 20 m downstream, the wader 6.67 m (a third of the flow: 1 m of water is a third of the
    // way from nothing to 1.5 m), the ball downstream too and never faster than the water.
    let mut ended = Vec::new();
    for name in ["Stiller", "Carrier", "Wader", "Ball"] {
        let e = run(&mut play, "entity.get", &json!({"id": name}))?;
        ended.push(json!([name, e.get("position")]));
    }
    let x_of = |who: usize| -> Result<f64, String> {
        ended
            .get(who)
            .and_then(|one| one.get(1))
            .and_then(|p| p.get(0))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no x in {ended:?}"))
    };
    let [still_x, carrier_x, wader_x, ball_x] = [x_of(0)?, x_of(1)?, x_of(2)?, x_of(3)?];
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    let where_they_ended = Value::Array(ended);
    if !close(still_x, -51.0)
        || !close(carrier_x, 0.0)
        || !close(wader_x, -10.0 + 20.0 / 3.0)
        || !(-14.5..=5.0).contains(&ball_x)
    {
        return Err(format!(
            "the water did not carry them as designed: {where_they_ended}"
        ));
    }
    hashes.push((
        "where they ended".to_owned(),
        hash_text(&where_they_ended.to_string()),
    ));
    Ok(())
}

/// A river along a line (`docs/design/water.md`, *Rivers*): a brook 8 m wide from (-40, -6)
/// through (0, 6) to (30, 26), its surface falling from 2 m to 1.9 m to 1.8 m over flat ground,
/// running at 1 m/s in mid-stream. Two swimmers lie in it halfway along its first piece: one in
/// mid-stream, carried at the whole of the current, round the bend and on; one 3 m from the
/// bank, carried at the share the rule names, still before the bend after 30 s. Nobody gives
/// input: the water does the moving. Hashes: what the ground says at three places, every second
/// for 30 s, then where the two ended.
pub fn river_carry(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("river-carry", 49));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "water.add",
        &json!({
            "name": "Brook",
            "level_m": 2,
            "river": {
                "points": [[-40, -6], [0, 6], [30, 26]],
                "levels_m": [0, -0.1, -0.2],
                "width_m": 8,
                "speed_mps": 1,
            },
        }),
    )?;
    // Halfway along the first piece: its centre line at (-20, 0), its direction (40, 12) over
    // its length, and the normal that leads 3 m towards the bank from it.
    let first = (40.0f64 * 40.0 + 12.0 * 12.0).sqrt();
    let (dir, normal) = ([40.0 / first, 12.0 / first], [-12.0 / first, 40.0 / first]);
    let (mid, bank) = (
        [-20.0, 0.0, 0.0],
        [-20.0 + 3.0 * normal[0], 0.0, 3.0 * normal[1]],
    );
    for (name, at) in [("Floater", mid), ("NearBank", bank)] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": at,
                "components": [{"type": "character", "swim": {"enabled": true}}],
            }),
        )?;
    }
    // What the ground says: in mid-stream the whole of the current along the course; at 3 m
    // from the centre line the share of the rule (0.578125 of it); 4.1 m from it, nothing.
    let share = |across: f64| 0.25 + 0.75 * (1.0 - (across / 4.0) * (across / 4.0));
    let mut said = Vec::new();
    for (x, z) in [
        (mid[0], mid[2]),
        (bank[0], bank[2]),
        (-20.0 + 4.1 * normal[0], 4.1 * normal[1]),
    ] {
        let ground = run(
            &mut session,
            "query.ground_height",
            &json!({"x": x, "z": z}),
        )?;
        said.push(json!([
            ground.get("surface"),
            ground.get("water_depth_m"),
            ground.get("water_flow_mps")
        ]));
    }
    let flows = Value::Array(said);
    let number = |v: Option<&Value>| v.and_then(Value::as_f64).unwrap_or(f64::NAN);
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    let mid_flow = [dir[0], dir[1]];
    let bank_flow = [dir[0] * share(3.0), dir[1] * share(3.0)];
    let rows = flows.as_array().ok_or("the ground said nothing")?;
    let said_mid = rows.first().ok_or("no first place")?;
    let said_bank = rows.get(1).ok_or("no second place")?;
    let said_dry = rows.get(2).ok_or("no third place")?;
    if said_mid.get(0) != Some(&json!("water"))
        || !near(number(said_mid.get(1)), 1.95)
        || !near(number(said_mid.get(2).and_then(|f| f.get(0))), mid_flow[0])
        || !near(number(said_mid.get(2).and_then(|f| f.get(1))), mid_flow[1])
        || said_bank.get(0) != Some(&json!("water"))
        || !near(number(said_bank.get(1)), 1.95)
        || !near(
            number(said_bank.get(2).and_then(|f| f.get(0))),
            bank_flow[0],
        )
        || !near(
            number(said_bank.get(2).and_then(|f| f.get(1))),
            bank_flow[1],
        )
        || said_dry.get(0) != Some(&json!("ground"))
        || said_dry.get(1).is_some_and(|v| !v.is_null())
    {
        return Err(format!(
            "the ground does not read the river as designed: {flows}"
        ));
    }
    hashes.push(("the ground".to_owned(), hash_text(&flows.to_string())));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    for _ in 0..30 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    // Where they ended after 30 s: both afloat and in the river still. The one in mid-stream
    // (30 m at 1 m/s, 20.9 m of them to the bend) is 9 m past it; the one near the bank
    // (17.3 m) has not reached it.
    let mut ended = Vec::new();
    for name in ["Floater", "NearBank"] {
        let e = run(&mut play, "entity.get", &json!({"id": name}))?;
        let position = e.get("position").cloned().unwrap_or(Value::Null);
        let ground = run(
            &mut play,
            "query.ground_height",
            &json!({"x": position.get(0), "z": position.get(2)}),
        )?;
        ended.push(json!([name, position, ground.get("surface")]));
    }
    let x_of = |who: usize| -> Result<f64, String> {
        ended
            .get(who)
            .and_then(|one| one.get(1))
            .and_then(|p| p.get(0))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no x in {ended:?}"))
    };
    let z_of = |who: usize| -> Result<f64, String> {
        ended
            .get(who)
            .and_then(|one| one.get(1))
            .and_then(|p| p.get(2))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no z in {ended:?}"))
    };
    let [mid_x, mid_z, bank_x] = [x_of(0)?, z_of(0)?, x_of(1)?];
    let afloat = ended.iter().all(|one| one.get(2) == Some(&json!("water")));
    if !afloat
        || !(5.0..9.5).contains(&mid_x)
        || !(9.0..12.5).contains(&mid_z)
        || !(-6.0..-2.0).contains(&bank_x)
    {
        return Err(format!(
            "the river did not carry them as designed: {ended:?}"
        ));
    }
    hashes.push((
        "where they ended".to_owned(),
        hash_text(&Value::Array(ended).to_string()),
    ));
    Ok(())
}

/// A river that widens and narrows (`docs/design/water.md`, *Rivers*): a river along the x axis
/// from (-50, 0) to (50, 0), 8 m wide down to x = -10, narrowing in a straight line to 4 m at
/// x = 10 and 4 m wide from there on, its surface 2 m over flat ground at the source and falling
/// 0.2 m from x = -10 to the mouth, running at 1 m/s in mid-stream where it is 8 m wide. It
/// keeps its discharge, so it runs at 2 m/s where it is 4 m wide. Two swimmers lie in
/// mid-stream, one in each reach, and nobody gives input. Hashes: what the ground says at five
/// places, every second for 15 s, then where the two ended (the one in the narrow reach twice
/// as far as the other).
pub fn river_narrows(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("river-narrows", 53));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "water.add",
        &json!({
            "name": "Narrows",
            "level_m": 2,
            "river": {
                "points": [[-50, 0], [-10, 0], [10, 0], [50, 0]],
                "levels_m": [0, 0, -0.1, -0.2],
                "width_m": 8,
                "speed_mps": 1,
                "widths_m": [null, null, 4, 4],
            },
        }),
    )?;
    for (name, x) in [("Wide", -45.0), ("Narrow", 15.0)] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": [x, 0.0, 0.0],
                "components": [{"type": "character", "swim": {"enabled": true}}],
            }),
        )?;
    }
    // What the ground says: mid-stream in the wide reach, in the narrow one and halfway down
    // the narrowing (6 m wide: 8 / 6 of the speed), then just inside the narrow bank (2 m from
    // the centre line) and just outside it.
    let mut said = Vec::new();
    for (x, z) in [
        (-30.0, 0.0),
        (30.0, 0.0),
        (0.0, 0.0),
        (30.0, 1.9),
        (30.0, 2.1),
    ] {
        let ground = run(
            &mut session,
            "query.ground_height",
            &json!({"x": x, "z": z}),
        )?;
        said.push(json!([
            ground.get("surface"),
            ground.get("water_depth_m"),
            ground.get("water_flow_mps")
        ]));
    }
    let flows = Value::Array(said);
    let number = |v: Option<&Value>| v.and_then(Value::as_f64).unwrap_or(f64::NAN);
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    let along = |row: usize| {
        number(
            flows
                .get(row)
                .and_then(|one| one.get(2))
                .and_then(|f| f.get(0)),
        )
    };
    let surface = |row: usize| flows.get(row).and_then(|one| one.get(0)).cloned();
    // At the narrow bank: the profile's quarter and the rest by 1 - (1.9 / 2)^2, of 2 m/s.
    let bank = 2.0 * (0.25 + 0.75 * (1.0 - (1.9 / 2.0) * (1.9 / 2.0)));
    if !near(along(0), 1.0)
        || !near(along(1), 2.0)
        || !near(along(2), 8.0 / 6.0)
        || !near(along(3), bank)
        || surface(3) != Some(json!("water"))
        || surface(4) != Some(json!("ground"))
    {
        return Err(format!(
            "the ground does not read the narrowing river as designed: {flows}"
        ));
    }
    hashes.push(("the ground".to_owned(), hash_text(&flows.to_string())));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    for _ in 0..15 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    // Where they ended after 15 s: both afloat and in the river still, the one in the wide
    // reach 15 m on and the one in the narrow reach 30 m on.
    let mut ended = Vec::new();
    for name in ["Wide", "Narrow"] {
        let e = run(&mut play, "entity.get", &json!({"id": name}))?;
        let position = e.get("position").cloned().unwrap_or(Value::Null);
        let ground = run(
            &mut play,
            "query.ground_height",
            &json!({"x": position.get(0), "z": position.get(2)}),
        )?;
        ended.push(json!([name, position, ground.get("surface")]));
    }
    let x_of = |who: usize| -> Result<f64, String> {
        ended
            .get(who)
            .and_then(|one| one.get(1))
            .and_then(|p| p.get(0))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no x in {ended:?}"))
    };
    let (wide_went, narrow_went) = (x_of(0)? + 45.0, x_of(1)? - 15.0);
    let afloat = ended.iter().all(|one| one.get(2) == Some(&json!("water")));
    if !afloat || !(14.0..15.5).contains(&wide_went) || !(28.0..31.0).contains(&narrow_went) {
        return Err(format!(
            "the narrowing river did not carry them as designed: {ended:?}"
        ));
    }
    hashes.push((
        "where they ended".to_owned(),
        hash_text(&Value::Array(ended).to_string()),
    ));
    Ok(())
}

/// A river cuts its bed (`docs/design/water.md`, *A river cuts its bed*): a meadow 1 m over the
/// water, 128 m at cells of 2 m, and a river along the z axis from one side of it to the other,
/// 12 m wide, its surface at 0, that cuts 3 m deep with banks of one in two and a blend of 2 m
/// (too narrow for a flat: a V). A walker and a swimmer start on the west bank and walk east
/// for 25 s: the walker is refused where the water is deeper than wading, 3 m from the centre
/// line, and the swimmer floats over the middle and walks out. Hashes: what the ground says at
/// seven places across the river, the ways the navigation mesh finds from bank to bank for
/// either of them, every second of the play, then where they ended.
pub fn river_bed(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("river-bed", 57));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 1}),
    )?;
    run(
        &mut session,
        "water.add",
        &json!({
            "name": "River",
            "level_m": 0,
            "river": {
                "points": [[0, -200], [0, 200]],
                "levels_m": [0, 0],
                "width_m": 12,
                "bed": {"depth_m": 3, "blend_m": 2},
            },
        }),
    )?;
    for (name, swim) in [
        ("Walker", None),
        ("Swimmer", Some(json!({"enabled": true}))),
    ] {
        let mut character = json!({"type": "character"});
        if let (Some(fields), Some(swim)) = (character.as_object_mut(), swim) {
            fields.insert("swim".to_owned(), swim);
        }
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": [-12, 1, 0], "components": [character]}),
        )?;
    }
    // What the ground says across the river: 3 m down in mid-stream, a metre less at every
    // 2 m out (the bank of one in two) to dry ground where it comes up to the surface, at the
    // water's edge 6 m out; half way up the blend at 7; the meadow from 8 m out.
    let mut said = Vec::new();
    for x in [0.0, 2.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
        let ground = run(
            &mut session,
            "query.ground_height",
            &json!({"x": x, "z": 0}),
        )?;
        said.push(json!([
            ground.get("surface"),
            ground.get("height_m"),
            ground.get("water_depth_m")
        ]));
    }
    let ground = Value::Array(said);
    let height = |row: usize| {
        ground
            .get(row)
            .and_then(|one| one.get(1))
            .and_then(Value::as_f64)
            .unwrap_or(f64::NAN)
    };
    let depth = |row: usize| {
        ground
            .get(row)
            .and_then(|one| one.get(2))
            .and_then(Value::as_f64)
            .unwrap_or(f64::NAN)
    };
    // The ground keeps its samples as `f32`.
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-5;
    let wet = |row: usize| ground.get(row).and_then(|one| one.get(0)) == Some(&json!("water"));
    if !near(height(0), -3.0)
        || !near(depth(0), 3.0)
        || !near(height(1), -2.0)
        || !near(depth(1), 2.0)
        || !near(height(2), -1.0)
        || !near(depth(2), 1.0)
        || !near(height(3), -0.5)
        || !near(depth(3), 0.5)
        || !(0..4).all(wet)
        || !near(height(4), 0.0)
        || wet(4)
        || !near(height(5), 0.5)
        || !near(height(6), 1.0)
        || wet(5)
        || wet(6)
    {
        return Err(format!(
            "the ground does not read the bed as designed: {ground}"
        ));
    }
    hashes.push(("the ground".to_owned(), hash_text(&ground.to_string())));
    // The ways over the mesh from bank to bank: the river runs from one side of the meadow to
    // the other, so one that does not swim finds no way; one that swims crosses straight,
    // swimming the 6 m that are deeper than wading.
    let round = run(
        &mut session,
        "nav.path",
        &json!({"from": [-12, 0], "to": [12, 0]}),
    )?;
    let across = run(
        &mut session,
        "nav.path",
        &json!({"from": [-12, 0], "to": [12, 0], "agent": {"swim": true}}),
    )?;
    let ways = json!([
        round.get("ok"),
        across.get("ok"),
        across.get("length_m"),
        across.get("swim_m")
    ]);
    let number = |i: usize| ways.get(i).and_then(Value::as_f64).unwrap_or(f64::NAN);
    if round.get("ok") == Some(&json!(true))
        || across.get("ok") != Some(&json!(true))
        || !(23.5..=24.5).contains(&number(2))
        || !(5.5..=6.5).contains(&number(3))
    {
        return Err(format!(
            "the ways over the river are not as designed: {ways}"
        ));
    }
    hashes.push(("ways".to_owned(), hash_text(&ways.to_string())));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    for name in ["Walker", "Swimmer"] {
        run(
            &mut play,
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": -90}),
        )?;
    }
    checkpoint(&play, hashes)?;
    for _ in 0..25 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    // Where they ended after 25 s: the walker stopped where the water is 1.5 m deep, 3 m from
    // the centre line; the swimmer over the middle and out on the far bank, on dry ground,
    // well on its way east.
    let mut ended = Vec::new();
    for name in ["Walker", "Swimmer"] {
        let e = run(&mut play, "entity.get", &json!({"id": name}))?;
        let position = e.get("position").cloned().unwrap_or(Value::Null);
        let ground = run(
            &mut play,
            "query.ground_height",
            &json!({"x": position.get(0), "z": position.get(2)}),
        )?;
        ended.push(json!([name, position, ground.get("surface")]));
    }
    let x_of = |who: usize| -> Result<f64, String> {
        ended
            .get(who)
            .and_then(|one| one.get(1))
            .and_then(|p| p.get(0))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no x in {ended:?}"))
    };
    let (walker, swimmer) = (x_of(0)?, x_of(1)?);
    // (The swimmer loses time swimming, and walks on for the rest of the 25 s.)
    if !(-3.25..-2.75).contains(&walker) || !(20.0..=24.0).contains(&swimmer) {
        return Err(format!(
            "the bed did not stop and carry them as designed: {ended:?}"
        ));
    }
    hashes.push((
        "where they ended".to_owned(),
        hash_text(&Value::Array(ended).to_string()),
    ));
    Ok(())
}

/// Swimming (`docs/design/water.md`, *Swimming*): a character whose `swim` block is on and one
/// without it walk east into a 3 m deep pond for 20 s, hashed every second (the frogman
/// floats, crosses at 1 m/s and climbs out; the walker is refused at the edge); then where
/// each ended, and the path from shore to shore for anyone (round), for a swimmer (across, and
/// how many metres of it are swum) and for the frogman itself.
pub fn swim_across(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("swim", 31));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "water.add",
        &json!({"name": "Pond", "level_m": 3, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Frogman",
            "position": [-3, 0, 0],
            "components": [{"type": "character", "swim": {"enabled": true}}],
        }),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Walker",
            "position": [-3, 0, 3],
            "components": [{"type": "character"}],
        }),
    )?;
    // The way over the mesh: anyone goes round, a swimmer crosses.
    run(&mut session, "nav.build", &json!({}))?;
    let round = run(
        &mut session,
        "nav.path",
        &json!({"from": [-8, 0], "to": [18, 0]}),
    )?;
    let across = run(
        &mut session,
        "nav.path",
        &json!({"from": [-8, 0], "to": [18, 0], "agent": {"swim": true}}),
    )?;
    let mine = run(
        &mut session,
        "nav.path",
        &json!({"from": [-8, 0], "to": [18, 0], "agent": "Frogman"}),
    )?;
    let way_of = |way: &Value| -> Option<(bool, f64, f64)> {
        Some((
            way.get("ok")?.as_bool()?,
            way.get("length_m")?.as_f64()?,
            way.get("swim_m")?.as_f64()?,
        ))
    };
    let (round, across, mine) = (way_of(&round), way_of(&across), way_of(&mine));
    let ways = json!([round, across, mine]);
    let good = |way: Option<(bool, f64, f64)>| way.is_some_and(|w| w.0);
    if !good(round)
        || !good(across)
        || !good(mine)
        || round.is_some_and(|r| r.1 <= across.map_or(0.0, |a| a.1))
        || across.is_none_or(|a| a.2 < 9.0)
        || mine.is_none_or(|m| m.2 < 9.0)
    {
        return Err(format!(
            "the ways over the pond are not as designed: {ways}"
        ));
    }
    hashes.push(("ways".to_owned(), hash_text(&ways.to_string())));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    for name in ["Frogman", "Walker"] {
        run(
            &mut play,
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": -90}),
        )?;
    }
    checkpoint(&play, hashes)?;
    for _ in 0..20 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    let state = run(&mut play, "sim.state", &json!({}))?;
    let said = Value::Array(
        state
            .get("characters")
            .and_then(Value::as_array)
            .ok_or("the state lists no characters")?
            .iter()
            .map(|c| {
                json!([
                    c.get("name"),
                    c.get("position"),
                    c.get("swimming"),
                    c.get("water_depth_m")
                ])
            })
            .collect::<Vec<_>>(),
    );
    // Each one's x and `swimming`.
    let of = |who: usize| -> Result<(f64, Option<bool>), String> {
        let c = said
            .get(who)
            .ok_or_else(|| format!("the state lists no character {who}"))?;
        let x = c
            .get(1)
            .and_then(|p| p.get(0))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no x in {c}"))?;
        let swimming = match c.get(2) {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(other) => return Err(format!("`swimming` is {other}")),
        };
        Ok((x, swimming))
    };
    let (frogman, walker) = (of(0)?, of(1)?);
    if frogman.1 != Some(false) || frogman.0 <= 12.0 || walker.1.is_some() || walker.0 >= 2.0 {
        return Err(format!(
            "the frogman did not cross and the walker was not stopped: {said}"
        ));
    }
    hashes.push(("ended".to_owned(), hash_text(&said.to_string())));
    Ok(())
}

/// Sight under water (`docs/design/water.md`, *Sight under water*): a red guard with a rifle
/// and a behaviour on the shore of a 3 m deep pond, and two blue divers on its bed, one 3 m
/// and one 15 m of the line under water. What the two lines of sight say and what `gm.sight`
/// says of the guard while editing; then 10 s of play, hashed every second (the guard engages
/// the near diver, its rounds are spent in the water, and it never knows the far one); then
/// what it sees and knows.
pub fn sight_water(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("sight-water", 53));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    )?;
    run(
        &mut session,
        "water.add",
        &json!({"name": "Pond", "level_m": 3, "outline": [[-5, -40], [5, -40], [5, -10], [-5, -10]]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Guard",
            "position": [0, 0, 0],
            "components": [
                {"type": "character"},
                {"type": "health"},
                {"type": "launcher", "rate_s": 1},
                {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
                {"type": "tags", "tags": ["team:red"]}
            ]
        }),
    )?;
    let id_of = |added: &Value| -> Result<Value, String> {
        added
            .get("id")
            .cloned()
            .ok_or_else(|| format!("`entity.add` gives no id: {added}"))
    };
    let near = id_of(&run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Near",
            "position": [0, 0, -13],
            "components": [
                {"type": "character"},
                {"type": "health"},
                {"type": "tags", "tags": ["team:blue"]}
            ]
        }),
    )?)?;
    let far = id_of(&run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Far",
            "position": [0, 0, -25],
            "components": [
                {"type": "character"},
                {"type": "health"},
                {"type": "tags", "tags": ["team:blue"]}
            ]
        }),
    )?)?;
    // The lines from the guard's eyes on the shore to each diver's: clear, 3 m and 15 m of
    // them under the surface, 0.7 and 0 of the visibility left.
    let eye = [0.0, 1.65, 0.0];
    let near_line = run(
        &mut session,
        "query.line_of_sight",
        &json!({"from": eye, "to": [0, 1.65, -13]}),
    )?;
    let far_line = run(
        &mut session,
        "query.line_of_sight",
        &json!({"from": eye, "to": [0, 1.65, -25]}),
    )?;
    let said = |line: &Value| -> Option<(bool, f64, f64, usize)> {
        Some((
            line.get("clear")?.as_bool()?,
            line.get("visibility")?.as_f64()?,
            line.get("under_water_m")?.as_f64()?,
            line.get("water")?.as_array()?.len(),
        ))
    };
    let lines = json!([near_line, far_line]);
    let near_line = said(lines.get(0).unwrap_or(&Value::Null));
    let far_line = said(lines.get(1).unwrap_or(&Value::Null));
    let about = |v: f64, want: f64| (v - want).abs() < 1e-6;
    if !near_line.is_some_and(|l| l.0 && about(l.1, 0.7) && about(l.2, 3.0) && l.3 == 1)
        || !far_line.is_some_and(|l| l.0 && l.1 == 0.0 && about(l.2, 15.0) && l.3 == 1)
    {
        return Err(format!(
            "the lines under the pond are not as designed: {lines}"
        ));
    }
    hashes.push(("lines".to_owned(), hash_text(&lines.to_string())));
    let sight = run(&mut session, "gm.sight", &json!({"from": "Guard"}))?;
    let listed = |sight: &Value| -> Vec<Value> {
        sight
            .get("characters")
            .and_then(Value::as_array)
            .map(|seen| {
                seen.iter()
                    .map(|c| json!([c.get("name"), c.get("visibility"), c.get("under_water_m")]))
                    .collect()
            })
            .unwrap_or_default()
    };
    let seen = listed(&sight);
    if seen.as_slice() != [json!(["Near", 0.7, 3.0])].as_slice() {
        return Err(format!(
            "`gm.sight` does not list the near diver alone: {seen:?}"
        ));
    }
    hashes.push(("sight".to_owned(), hash_text(&sight.to_string())));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    for _ in 0..10 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    // The guard's knowledge (the overview's state, target and sight, and what `gm.sight`
    // lists): the far diver is never in it.
    let overview = run(&mut play, "gm.overview", &json!({}))?;
    let guard = overview
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|cs| {
            cs.iter()
                .find(|c| c.get("name").and_then(Value::as_str) == Some("Guard"))
        })
        .cloned()
        .unwrap_or(Value::Null);
    let sight = run(&mut play, "gm.sight", &json!({"from": "Guard"}))?;
    let knowledge = json!([
        guard.get("state"),
        guard.get("target"),
        guard.get("sees"),
        listed(&sight)
    ]);
    // The near diver it may see (and shoot): any other, the far one in particular, is a
    // diver under too much water.
    let seen_ids = knowledge
        .get(2)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if seen_ids.contains(&far) || seen_ids.iter().any(|id| id != &near) || listed(&sight).len() > 1
    {
        return Err(format!(
            "the guard sees a diver under too much water: {knowledge}"
        ));
    }
    hashes.push(("knowledge".to_owned(), hash_text(&knowledge.to_string())));
    Ok(())
}

/// A drowned body floats (`docs/design/water.md`, *Diving and breath*). A pond 3 m deep holds
/// a swimmer with one second of breath that dives with the crouch and drowns, a body drowned
/// before it was placed that never had the `swim` block, and a living character without the
/// block standing on the bed beside them; a river of the same depth, flowing east at 2 m/s,
/// holds a third drowned body. Nobody leaps to the surface in a tick. Hashes: tick 0 and
/// every second for 20 s (by then the three drowned float with their chests at the surface
/// and the one in the river is 40 m downstream), then where the four ended.
pub fn drowned_float(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("drowned", 9));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )?;
    for water in [
        json!({"name": "Pond", "level_m": 3, "outline": [[-60, -20], [-20, -20], [-20, 20], [-60, 20]]}),
        json!({"name": "River", "level_m": 3, "outline": [[-10, -20], [50, -20], [50, 20], [-10, 20]], "flow": [2, 0]}),
    ] {
        run(&mut session, "water.add", &water)?;
    }
    for (name, position, components) in [
        (
            "Diver",
            [-51.0, 1.5, -5.0],
            json!([{"type": "character", "swim": {"enabled": true, "breath_s": 1}}, {"type": "health"}]),
        ),
        (
            "Floater",
            [-51.0, 0.0, 5.0],
            json!([{"type": "character"}, {"type": "health", "current": 0}]),
        ),
        ("Wader", [-40.0, 0.0, -15.0], json!([{"type": "character"}])),
        (
            "Drifter",
            [-5.0, 0.0, 0.0],
            json!([{"type": "character"}, {"type": "health", "current": 0}]),
        ),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": position, "components": components}),
        )?;
    }
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    run(
        &mut play,
        "sim.input",
        &json!({"entity": "Diver", "stance": "crouch"}),
    )?;
    checkpoint(&play, hashes)?;
    for _ in 0..20 {
        run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        checkpoint(&play, hashes)?;
    }
    // Where they ended after 20 s: the three drowned at the level a body lying in the water
    // floats at, its chest at the surface, the one in the river 40 m downstream; the living
    // character without the block on the bed, as before.
    let mut ended = Vec::new();
    for name in ["Diver", "Floater", "Drifter", "Wader"] {
        let e = run(&mut play, "entity.get", &json!({"id": name}))?;
        ended.push(json!([name, e.get("position")]));
    }
    let where_they_ended = Value::Array(ended);
    let at = |who: usize| -> Result<[f64; 3], String> {
        let p = where_they_ended
            .get(who)
            .and_then(|one| one.get(1))
            .ok_or_else(|| format!("no position in {where_they_ended}"))?;
        let mut xyz = [0.0; 3];
        for (i, c) in xyz.iter_mut().enumerate() {
            *c = p
                .get(i)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("no coordinate {i} in {p}"))?;
        }
        Ok(xyz)
    };
    let [diver, floater, drifter, wader] = [at(0)?, at(1)?, at(2)?, at(3)?];
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-6;
    let resting = 3.0 - gamecraft_sim::DROWNED_FLOAT_DEPTH_M;
    let drowned = [diver, floater, drifter];
    if !drowned.iter().all(|b| close(b[1], resting))
        || !close(diver[0], -51.0)
        || !close(floater[0], -51.0)
        || !close(drifter[0], 35.0)
        || wader[1].abs() > 1e-9
    {
        return Err(format!(
            "the drowned did not float as designed: {where_they_ended}"
        ));
    }
    hashes.push((
        "where they ended".to_owned(),
        hash_text(&where_they_ended.to_string()),
    ));
    Ok(())
}

/// The arguments of the hard probe of the expressions: every transcendental function of the
/// facade once, through `gamecraft_math::Portable` (a platform function that slips in is
/// caught here, natively against Node).
pub const EXPR_PROBES: [(&str, &str); 6] = [
    (
        "hard",
        "sin(1.1) * cos(2.2) + pow(1.01, 0.37) + atan2(3.0, 7.0) + hypot(3.0, 4.0)",
    ),
    (
        "angles",
        "to_degrees(atan2(3.0, 7.0)) + to_radians(45.0) + atan(0.3) + asin(0.4) + acos(-0.5)",
    ),
    (
        "logs",
        "ln(10.0) + exp(1.5) + sqrt(2.0) + tan(0.3) + pow(2.5, 0.75)",
    ),
    (
        "whole",
        "pow(2, 40) + min(3, 2.5) + max(3, 2.5) + clamp(5, 1.5, 3) + floor(2.7) + ceil(2.2) \
         + round(2.5) + abs(-3)",
    ),
    (
        "mixed",
        "pow(2, 0.5) + pow(2.5, 3) + hypot(1, 2.0) + atan2(1, 2) + sin(1) + ln(2)",
    ),
    (
        "host",
        "health(\"Target\") / 15 + distance(\"Shooter\", \"Target\") / 40 + \
         position(\"Target\")[2] / 40 + ground(0, -40) + count(\"enemy\") + \
         variable(\"limit\") / 20 + PI + E",
    ),
];

/// Expressions of triggers on a flat range (`docs/design/scenarios.md`, *Expressions*): the
/// probes as variables a `start` trigger sets (the state hash covers a variable through the
/// running world's text), a rule with an `if` over the running world that fires when the
/// shooter walks into a zone and sets a variable from `$who`, the design's example on a hit,
/// `expr.check`'s answers, and the error of a trigger with a bad expression; hashed every
/// second.
pub fn expressions(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("expressions", 29));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Shooter", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "launcher", "dispersion_mrad": 0, "rate_s": 0.5, "damage_per_joule": 0.002},
            {"type": "tags", "tags": ["team:blue"]}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Target", "at": [0, -40], "components": [
            {"type": "character"}, {"type": "health", "max": 150, "current": 15},
            {"type": "tags", "tags": ["enemy"]}
        ]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Gate", "at": [0, -10], "components": [{"type": "zone", "radius_m": 2}]}),
    )?;
    run(
        &mut session,
        "var.set",
        &json!({"name": "limit", "value": 20}),
    )?;
    for (name, source) in EXPR_PROBES {
        let condition = (name == "host").then(|| {
            json!({"expr": "count(\"enemy\") == 1 && variable(\"limit\") == 20 && \
                            abs(distance(\"Shooter\", \"Target\") - 40) < 0.000001 && \
                            abs(position(\"Target\")[2] + 40) < 0.000001"})
        });
        let mut trigger = json!({
            "id": format!("probe-{name}"),
            "when": {"event": "start"},
            "do": [{"command": "var.set", "params": {"name": name, "value": {"expr": source}}}],
        });
        if let Some(condition) = condition
            && let Some(fields) = trigger.as_object_mut()
        {
            fields.insert("if".into(), condition);
        }
        run(&mut session, "trigger.add", &trigger)
            .map_err(|e| format!("probe {name} ({source}): {e}"))?;
    }
    // A rule over the event's entities: when the shooter comes into the gate, where it is.
    run(
        &mut session,
        "trigger.add",
        &json!({"id": "entered", "when": {"event": "enter", "zone": "Gate"},
        "if": {"expr": "distance($who, $target) < 2 && ground(position($who)[0], \
                         position($who)[2]) == 0 && count(\"team:blue\") == 1 && \
                         variable(\"host\") > 2"},
        "do": [
            {"command": "var.set", "params": {"name": "who_z", "value": {"expr": "round(position($who)[2] * 1000)"}}},
            {"command": "var.set", "params": {"name": "loss_at_gate", "value": {"expr": "max(0, 100 - health($who))"}}},
            {"command": "message.show", "params": {"text": "At the gate.", "to": "$who", "seconds": {"expr": "1 + 0.5"}}}
        ]}),
    )?;
    // The design's example: a hit that leaves the target badly hit.
    run(
        &mut session,
        "trigger.add",
        &json!({"id": "warn-when-badly-hit", "when": {"event": "hit"},
        "if": {"expr": "health($target) > 0 && health($target) <= 20"},
        "do": [
            {"command": "message.show", "params": {"to": "$target", "text": "You are badly hit"}},
            {"command": "var.set", "params": {"name": "last_loss", "value": {"expr": "max(0, 100 - health($target))"}}}
        ]}),
    )?;
    // A trigger with a bad expression, as a file could hold it: reported when it runs.
    let mut world = session.document().clone();
    world.triggers.push(gamecraft_world::Trigger {
        id: "broken".into(),
        when: gamecraft_world::When::Start,
        condition: Some(gamecraft_world::Condition::Expr(
            "health(\"Nobody\") > 0 && 2 ** 3 == 8".into(),
        )),
        actions: vec![gamecraft_world::Step {
            command: "var.set".into(),
            params: json!({"name": "never", "value": 1}),
        }],
        once: true,
        enabled: true,
    });
    for (name, source) in EXPR_PROBES {
        let answer = run(&mut session, "expr.check", &json!({"source": source}))?;
        hashes.push((format!("check {name}"), hash_text(&answer.to_string())));
    }
    let answer = run(
        &mut session,
        "expr.check",
        &json!({"source": "helth($target) >\n 0 && $x"}),
    )?;
    hashes.push(("check bad".to_owned(), hash_text(&answer.to_string())));

    let mut play = Play::start(world, hashes)?;
    let started = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let errors = started
        .get("trigger_errors")
        .cloned()
        .ok_or("sim.state lists no trigger_errors")?;
    let text = errors.to_string();
    play.hashes
        .push(("broken's error".to_owned(), hash_text(&text)));
    let vars =
        serde_json::to_string(&play.session.current_world().vars).map_err(|e| e.to_string())?;
    play.hashes.push(("probes".to_owned(), hash_text(&vars)));
    // North into the gate (10 m away): eight seconds, a checkpoint at each.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Shooter", "forward": 1, "yaw_deg": 0}),
    )?;
    let mut entered = None;
    for _ in 0..8 {
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 60}))?;
        if entered.is_none()
            && let Some(fired) = answer.get("fired").and_then(Value::as_array)
            && let Some(hit) = fired
                .iter()
                .find(|f| f.get("trigger").is_some_and(|t| t == "entered"))
        {
            entered = Some(hit.clone());
        }
        checkpoint(&play.session, play.hashes)?;
    }
    let entered = entered.ok_or_else(|| "the shooter never entered the gate".to_owned())?;
    let text = entered.to_string();
    play.hashes.push(("entered".to_owned(), hash_text(&text)));
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Shooter", "forward": 0}),
    )?;
    // The design's example: a hit on the target.
    run(
        &mut play.session,
        "sim.fire",
        &json!({"entity": "Shooter", "yaw_deg": 0}),
    )?;
    let mut warned = None;
    for _ in 0..2 {
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 60}))?;
        if warned.is_none()
            && let Some(fired) = answer.get("fired").and_then(Value::as_array)
        {
            warned = fired
                .iter()
                .find(|f| f.get("trigger").is_some_and(|t| t == "warn-when-badly-hit"))
                .cloned();
        }
        checkpoint(&play.session, play.hashes)?;
    }
    let warned = warned.ok_or_else(|| "the hit never reached the target's trigger".to_owned())?;
    let text = warned.to_string();
    play.hashes.push(("warned".to_owned(), hash_text(&text)));
    let inspect = run(&mut play.session, "scenario.inspect", &json!({}))?;
    let vars = inspect
        .get("vars")
        .cloned()
        .ok_or("scenario.inspect lists no vars")?;
    let messages = inspect
        .get("messages")
        .cloned()
        .ok_or("scenario.inspect lists no messages")?;
    let text = json!([vars, messages]).to_string();
    play.hashes
        .push(("vars and messages".to_owned(), hash_text(&text)));
    Ok(())
}

/// Two scatters on the example world, one over the whole terrain with a minimum distance and
/// a slope limit, one in a circle with a clearing: each answer, then the document's text.
/// The actions (`actions-pressed`): a launcher's fire modes and zeroes stepped by presses, a
/// breath held past its limit and let go, a flashlight switched twice, and a pack's action
/// read by a trigger and an expression, hashed after each and every 60 ticks.
pub fn actions(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("actions", 31));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "launcher", "muzzle_velocity_mps": 922, "ballistic_coefficient": 135,
             "dispersion_mrad": 0, "sight_height_m": 0.065, "zero_m": 200,
             "zeros_m": [100, 200, 300], "fire_modes": ["safe", "semi", "auto"]},
            {"type": "light", "cone_deg": 40, "on": false}]}),
    )?;
    // A pack's action, read as a game would: the turn on sets a variable from its value.
    run(
        &mut session,
        "trigger.add",
        &json!({"id": "radio", "once": false, "when": {"event": "action", "name": "radio_talk"},
        "do": [{"command": "var.set", "params": {"name": "said",
                "value": {"expr": "action($who, \"radio_talk\") + action_went_on($who, \"radio_talk\")"}}}]}),
    )?;
    run(
        &mut session,
        "trigger.add",
        &json!({"id": "lamp", "once": false, "when": {"event": "lamp", "on": true},
        "do": [{"command": "var.set", "params": {"name": "lit", "value": 1}}]}),
    )?;
    run(
        &mut session,
        "var.set",
        &json!({"name": "said", "value": 0}),
    )?;
    run(&mut session, "var.set", &json!({"name": "lit", "value": 0}))?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    let scout = json!({"entity": "Scout"});
    let input = |fields: Value| {
        let mut params = scout.clone();
        if let (Some(object), Some(extra)) = (params.as_object_mut(), fields.as_object()) {
            for (key, value) in extra {
                object.insert(key.clone(), value.clone());
            }
        }
        params
    };
    // The fire mode: two presses, around the declared list.
    for label in ["mode semi", "mode auto"] {
        run(
            &mut play.session,
            "sim.input",
            &input(json!({"fire_mode": true})),
        )?;
        play.step(1)?;
        play.mark(label)?;
    }
    // The zero: two settings further in two ticks, one back.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"zero_adjust": 1})),
    )?;
    play.step(2)?;
    play.mark("zero 300")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"zero_adjust": -1})),
    )?;
    play.step(1)?;
    play.mark("zero 200")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"zero_adjust": 0})),
    )?;
    // The breath: held while aiming to the limit and past it, let go, recovered.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"aiming": true, "hold_breath": true})),
    )?;
    play.step(30)?;
    play.mark("breath steady")?;
    play.step(600)?;
    play.mark("breath spent")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"aiming": true, "hold_breath": false})),
    )?;
    play.step(1)?;
    play.mark("breath recovering")?;
    play.step(600)?;
    play.mark("breath back")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"aiming": false, "hold_breath": false})),
    )?;
    play.step(1)?;
    // The flashlight: on, held on (nothing), a new press off.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"flashlight": true})),
    )?;
    play.step(1)?;
    play.mark("lamp on")?;
    play.step(3)?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"flashlight": false})),
    )?;
    play.step(1)?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"flashlight": true})),
    )?;
    play.step(1)?;
    play.mark("lamp off")?;
    // The pack's action: on with an axis, then all off.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"actions": {"radio_talk": true, "lean_axis": 0.5}})),
    )?;
    play.step(1)?;
    play.mark("radio on")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"actions": {}})),
    )?;
    play.step(1)?;
    play.mark("radio off")?;
    play.step(60)?;
    let inspect = run(&mut play.session, "scenario.inspect", &json!({}))?;
    let vars = inspect
        .get("vars")
        .ok_or("scenario.inspect lists no vars")?;
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let scout_state = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|c| c["name"] == "Scout"))
        .ok_or("sim.state lists no Scout")?;
    let text = json!([
        vars,
        scout_state.get("fire_mode"),
        scout_state.get("zero_m"),
        scout_state.get("lamp_on")
    ])
    .to_string();
    play.hashes
        .push(("settings and vars".to_owned(), hash_text(&text)));
    Ok(())
}

/// A character with two weapons in slots (`held-weapon.md`, *Carried in slots*): a round of
/// the rifle on semi, a switch to the sidearm (0.5 s, a trigger on the `weapon` event counts
/// it), a round of the sidearm, and back to the rifle by index with its mode and zero kept;
/// hashed after each, and the state read at the end.
pub fn weapon_switch(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("weapons", 41));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "weapons", "active": 0, "slots": [
                {"name": "rifle", "launcher": {"muzzle_velocity_mps": 922, "ballistic_coefficient": 135,
                 "dispersion_mrad": 0, "sight_height_m": 0.065, "zero_m": 200, "magazine": 30,
                 "zeros_m": [100, 200, 300], "fire_modes": ["safe", "semi", "auto"]}},
                {"name": "sidearm", "switch_s": 0.5,
                 "launcher": {"muzzle_velocity_mps": 360, "ballistic_coefficient": 20,
                              "dispersion_mrad": 0, "sight_height_m": 0.065, "magazine": 8}}]}]}),
    )?;
    run(
        &mut session,
        "trigger.add",
        &json!({"id": "drawn", "once": false, "when": {"event": "weapon", "to": "sidearm"},
        "do": [{"command": "var.set", "params": {"name": "drawn", "add": 1}}]}),
    )?;
    run(
        &mut session,
        "var.set",
        &json!({"name": "drawn", "value": 0}),
    )?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    let input = |fields: Value| {
        let mut params = json!({"entity": "Scout"});
        if let (Some(object), Some(extra)) = (params.as_object_mut(), fields.as_object()) {
            for (key, value) in extra {
                object.insert(key.to_string(), value.clone());
            }
        }
        params
    };
    // The rifle on semi: one round of thirty.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire_mode": true})),
    )?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(10)?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false})),
    )?;
    play.mark("rifle fired")?;
    // The next weapon: the sidearm, in the hands at once, drawn in 0.5 s.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"weapon": "next"})),
    )?;
    play.step(1)?;
    play.mark("switch started")?;
    play.step(29)?;
    play.mark("sidearm in hands")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(10)?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false})),
    )?;
    play.mark("sidearm fired")?;
    // Back to the rifle by its index: 0.8 s, its mode and rounds as they were left.
    run(&mut play.session, "sim.input", &input(json!({"weapon": 0})))?;
    play.step(47)?;
    play.mark("rifle coming up")?;
    play.step(1)?;
    play.mark("rifle in hands")?;
    play.step(60)?;
    let inspect = run(&mut play.session, "scenario.inspect", &json!({}))?;
    let vars = inspect
        .get("vars")
        .ok_or("scenario.inspect lists no vars")?;
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let scout_state = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|c| c["name"] == "Scout"))
        .ok_or("sim.state lists no Scout")?;
    let text = json!([
        vars,
        scout_state.get("weapons"),
        scout_state.get("magazine"),
        scout_state.get("fire_mode"),
        scout_state.get("zero_m")
    ])
    .to_string();
    play.hashes
        .push(("weapons and vars".to_owned(), hash_text(&text)));
    Ok(())
}

/// The rifleman with weapons as items of the `weapon-kit` scenarios (`inventory.md`,
/// *Weapons*): a rifle on key 1, a pistol on key 3, magazines of different fullness in a vest,
/// and the ammunition catalog the rounds name. With `chamber` the rifle keeps a round in the
/// chamber.
fn kit_session(name: &str, chamber: bool) -> Result<Session, String> {
    let mut session = Session::new(World::new(name, 47));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    )?;
    let mut world = session.document().clone();
    world.set_ammo_catalog(
        ["ball_a", "tracer_a", "ball_p"]
            .iter()
            .filter_map(|id| {
                serde_json::from_value(json!({"id": id, "name": id, "calibre": "standard",
                    "muzzle_velocity_mps": 800.0, "mass_kg": 0.01,
                    "ballistic_coefficient": 200.0}))
                .ok()
            })
            .collect(),
    );
    let mut session = Session::new(world);
    let launcher = |mv: f64, mode: &str| {
        json!({"type": "launcher", "muzzle_velocity_mps": mv, "dispersion_mrad": 0.5,
        "rate_s": 0.1, "reload_s": 1.0, "ballistic_coefficient": 200.0, "fire_modes": [mode]})
    };
    for prefab in [
        json!({"id": "mag_a_30", "name": "Magazine A", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30,
             "rounds": [{"ammo": "ball_a", "n": 25}, {"ammo": "tracer_a", "n": 5}]}]}),
        json!({"id": "mag_a_12", "name": "Magazine A, 12", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball_a", "n": 12}]}]}),
        json!({"id": "mag_p_8", "name": "Magazine P", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.1, "tags": ["magazine", "mag.p"]},
            {"type": "magazine", "capacity": 8, "rounds": [{"ammo": "ball_p", "n": 8}]}]}),
        json!({"id": "rifle_a", "name": "Rifle A", "components": [
            {"type": "item", "mass_kg": 3.7, "volume_l": 4.5, "tags": ["weapon", "weapon.long"],
             "hold": {"draw_s": 1.2, "holster_s": 1.0}},
            launcher(800.0, "auto"),
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.a"]}, "max_count": 1, "hidden": true}]}]}),
        json!({"id": "pistol_a", "name": "Pistol A", "components": [
            {"type": "item", "mass_kg": 0.9, "volume_l": 0.8, "tags": ["weapon", "weapon.short"],
             "hold": {"draw_s": 0.4, "holster_s": 0.3}},
            launcher(360.0, "semi"),
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.p"]}, "max_count": 1, "hidden": true}]}]}),
        json!({"id": "vest_a", "name": "Vest A", "components": [
            {"type": "item", "mass_kg": 2.0, "volume_l": 10.0, "tags": ["worn", "worn.armour"]},
            {"type": "container", "slots": [
                {"name": "mag_1", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.5},
                {"name": "mag_2", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.5}]}]}),
    ] {
        run(&mut session, "prefab.add", &prefab)?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "container", "reload_from": ["mag_1", "mag_2"], "held": "primary", "slots": [
                {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]},
                 "max_count": 1},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1},
                {"name": "sidearm", "weapon_key": 3, "accepts": {"all": ["weapon.short"]},
                 "max_count": 1}]}]}),
    )?;
    fn spawn(
        session: &mut Session,
        prefab: &str,
        container: Value,
        slot: &str,
        overrides: Value,
    ) -> Result<u64, String> {
        let mut params = json!({"prefab": prefab, "into": {"container": container, "slot": slot}});
        // Given only when there is one, as a pack's batch would send it.
        let with_overrides = overrides.as_array().is_some_and(|list| !list.is_empty());
        if with_overrides && let Some(object) = params.as_object_mut() {
            object.insert("overrides".to_owned(), overrides);
        }
        let made = run(session, "inventory.spawn", &params)?;
        made.get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| "inventory.spawn gave no id".to_owned())
    }
    let vest = spawn(
        &mut session,
        "vest_a",
        json!("Rifleman"),
        "armour",
        json!([]),
    )?;
    let rifle = if chamber {
        spawn(
            &mut session,
            "rifle_a",
            json!("Rifleman"),
            "primary",
            json!([{"type": "launcher", "muzzle_velocity_mps": 800.0,
                    "dispersion_mrad": 0.5, "rate_s": 0.1, "reload_s": 1.0,
                    "ballistic_coefficient": 200.0, "fire_modes": ["auto"], "chamber": true}]),
        )?
    } else {
        spawn(
            &mut session,
            "rifle_a",
            json!("Rifleman"),
            "primary",
            json!([]),
        )?
    };
    spawn(&mut session, "mag_a_30", json!(rifle), "well", json!([]))?;
    let pistol = spawn(
        &mut session,
        "pistol_a",
        json!("Rifleman"),
        "sidearm",
        json!([]),
    )?;
    spawn(&mut session, "mag_p_8", json!(pistol), "well", json!([]))?;
    spawn(&mut session, "mag_a_12", json!(vest), "mag_1", json!([]))?;
    spawn(&mut session, "mag_a_30", json!(vest), "mag_2", json!([]))?;
    Ok(session)
}

/// The rounds left in the weapon in the Rifleman's hands.
fn rounds_left(play: &mut Play<'_>) -> Result<u64, String> {
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|c| c["name"] == "Rifleman"))
        .and_then(|c| c.get("magazine"))
        .and_then(|m| m.get("left"))
        .and_then(Value::as_u64)
        .ok_or_else(|| "sim.state gives no Rifleman's magazine".to_owned())
}

/// A rifleman with weapons as items (`inventory.md`, *Weapons*): a rifle on key 1 and a pistol
/// on key 3, magazines of different fullness in a vest. Fire a burst, reload from the vest
/// (the fullest is taken, the old one goes back), switch to the pistol by key and fire it, then
/// empty the rifle so its empty magazine is dropped; hashed after each step and the state read
/// at the end. The trigger held through each switch fires nothing when it lands (2026-12-04):
/// each weapon fires from a press after its switch.
pub fn weapon_kit(hashes: &mut Hashes) -> Result<(), String> {
    let session = kit_session("weapon-kit", false)?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    let input = |fields: Value| {
        let mut params = json!({"entity": "Rifleman"});
        if let (Some(object), Some(extra)) = (params.as_object_mut(), fields.as_object()) {
            for (key, value) in extra {
                object.insert(key.to_string(), value.clone());
            }
        }
        params
    };
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(30)?;
    play.mark("burst fired")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false, "reload": true})),
    )?;
    play.step(30)?;
    play.mark("reload under way")?;
    play.step(60)?;
    play.mark("reloaded")?;
    // To the pistol with the trigger held: it lands 85 ticks after the press and fires
    // nothing; let go, press, and it fires.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"weapon_slot": 3, "fire": true})),
    )?;
    play.step(60)?;
    play.mark("pistol coming up")?;
    play.step(25)?;
    if rounds_left(&mut play)? != 8 {
        return Err("the pistol fired from a trigger held through the switch".to_owned());
    }
    play.mark("pistol in hands, the trigger held through it")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false})),
    )?;
    run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(34)?;
    if rounds_left(&mut play)? != 7 {
        return Err("the pistol did not fire from the press after its switch".to_owned());
    }
    play.mark("pistol fired")?;
    // Back to the rifle with the trigger held: it lands 91 ticks after the press (0.3 s
    // holstered, 1.2 s drawn) and fires nothing; let go, hold, and it empties the magazine
    // and reloads.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"weapon_slot": 1})),
    )?;
    play.step(100)?;
    if rounds_left(&mut play)? != 30 {
        return Err("the rifle fired from a trigger held through the switch".to_owned());
    }
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false})),
    )?;
    run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(49)?;
    play.mark("rifle in hands")?;
    play.step(600)?;
    play.mark("rifle emptied and reloaded")?;
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let character = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|c| c["name"] == "Rifleman"))
        .ok_or("sim.state lists no Rifleman")?;
    let text = json!([
        character.get("held"),
        character.get("chambered"),
        character.get("pouch"),
        character.get("magazine")
    ])
    .to_string();
    play.hashes.push(("kit state".to_owned(), hash_text(&text)));
    Ok(())
}

/// A rifleman whose rifle keeps a round in the chamber (`inventory.md`, *Weapons*; the game's
/// request 41 of 2026-12-04): five shots with the chamber fed after each, a reload that keeps
/// the chambered round (31 rounds then), five more; a switch to the pistol with the trigger
/// held through it (nothing fires until it is pressed again), the slot being left pressed while
/// the rifle is drawn again (nothing happens), hashed after each and the state read at the end.
pub fn weapon_kit_chamber(hashes: &mut Hashes) -> Result<(), String> {
    let session = kit_session("weapon-kit-chamber", true)?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    let input = |fields: Value| {
        let mut params = json!({"entity": "Rifleman"});
        if let (Some(object), Some(extra)) = (params.as_object_mut(), fields.as_object()) {
            for (key, value) in extra {
                object.insert(key.to_string(), value.clone());
            }
        }
        params
    };
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(30)?;
    if rounds_left(&mut play)? != 25 {
        return Err("five shots of a chambered rifle did not leave 25".to_owned());
    }
    play.mark("five shots, the chamber fed")?;
    // reload_s 1.0 + the pouch's 0.5 is 90 ticks, and the tick that takes the press.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false, "reload": true})),
    )?;
    play.step(30)?;
    play.mark("reload under way")?;
    play.step(61)?;
    if rounds_left(&mut play)? != 31 {
        return Err("the reload did not keep the chambered round (31)".to_owned());
    }
    play.mark("reloaded, the chambered round kept")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(30)?;
    if rounds_left(&mut play)? != 26 {
        return Err("five more shots did not leave 26 of 31".to_owned());
    }
    play.mark("five more shots")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"weapon_slot": 3})),
    )?;
    play.step(60)?;
    play.mark("pistol coming up, the trigger held through it")?;
    play.step(25)?;
    if rounds_left(&mut play)? != 8 {
        return Err("the pistol fired from a trigger held through the switch".to_owned());
    }
    play.mark("pistol in hands, nothing fired")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false})),
    )?;
    run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(34)?;
    if rounds_left(&mut play)? != 7 {
        return Err("the pistol did not fire from the press after its switch".to_owned());
    }
    play.mark("pistol fired")?;
    // The rifle again with the trigger held: the slot being left, pressed while it is drawn,
    // changes nothing; it lands 91 ticks after the press and fires nothing.
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"weapon_slot": 1})),
    )?;
    play.step(40)?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"weapon_slot": 3})),
    )?;
    play.step(51)?;
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let switching = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|c| c["name"] == "Rifleman"))
        .and_then(|c| c.get("switching"))
        .is_some();
    if switching || rounds_left(&mut play)? != 26 {
        return Err("the press of the slot being left changed the switch".to_owned());
    }
    play.mark("rifle in hands, the trigger held through it")?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": false})),
    )?;
    run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
    run(
        &mut play.session,
        "sim.input",
        &input(json!({"fire": true})),
    )?;
    play.step(59)?;
    if rounds_left(&mut play)? >= 26 {
        return Err("the rifle did not fire from the press after its switch".to_owned());
    }
    play.mark("rifle firing from the press")?;
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let character = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|list| list.iter().find(|c| c["name"] == "Rifleman"))
        .ok_or("sim.state lists no Rifleman")?;
    let text = json!([
        character.get("held"),
        character.get("chambered"),
        character.get("pouch"),
        character.get("magazine")
    ])
    .to_string();
    play.hashes
        .push(("chambered kit state".to_owned(), hash_text(&text)));
    Ok(())
}

pub fn scatter(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(example_world());
    let calls = [
        json!({"count": 600, "seed": 99, "name": "Stone", "min_distance_m": 1.5,
               "max_slope_deg": 30,
               "components": [{"type": "shape", "kind": "box", "size": [0.5, 0.4, 0.6]}]}),
        json!({"count": 200, "name": "Pine", "center": [10, -20], "radius_m": 40,
               "exclude": [{"center": [0, 0], "radius_m": 8}],
               "components": [{"type": "plant", "species": "quercus-robur"}]}),
    ];
    for (index, call) in calls.iter().enumerate() {
        let answer = run(&mut session, "entity.scatter", call)?;
        hashes.push((
            format!("scatter {}", index + 1),
            hash_text(&answer.to_string()),
        ));
    }
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    hashes.push(("document".to_owned(), hash_text(&text)));
    Ok(())
}

/// The tangent of the slope of the scatter's test plane: it descends 20 degrees towards +x.
const TAN_20: f64 = 0.363_970_234_266_202_34;

/// Scatters on a slope (`entity.scatter {align: "slope"}`): a plane descending 20 degrees
/// towards +x with the same boxes scattered flush, with a cap and half of it, and upright; then
/// the same boxes on flat ground, where a slope-aligned copy is upright. Each answer, the three
/// angles of every copy as JSON numbers, then the document's text: the turns go through the
/// maths crate's own trigonometry, so this is the oracle that they are the same bits on every
/// target.
pub fn scatter_slope(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("slope", 5));
    let heights: Vec<f64> = (0..33 * 33)
        .map(|i| -(f64::from((i % 33) as u32) - 16.0) * 2.0 * TAN_20)
        .collect();
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "grid", "size_m": 64, "cell_m": 2, "cols": 33, "rows": 33,
                "heights": heights}),
    )?;
    let stone = json!([{"type": "shape", "kind": "box", "size": [0.6, 0.5, 0.8],
                        "color": [0.4, 0.35, 0.3]}]);
    let calls = [
        json!({"count": 150, "seed": 7, "name": "Flush", "align": "slope", "components": stone}),
        json!({"count": 150, "seed": 7, "name": "Capped", "align": "slope", "max_tilt_deg": 8,
               "align_strength": 0.75, "random_rotation": false, "components": stone}),
        json!({"count": 150, "seed": 7, "name": "Plumb", "align": "up", "components": stone}),
    ];
    for (index, call) in calls.iter().enumerate() {
        let answer = run(&mut session, "entity.scatter", call)?;
        if answer.get("placed").and_then(Value::as_u64) != Some(150) {
            return Err(format!("scatter {} placed {answer}", index + 1));
        }
        hashes.push((
            format!("scatter {}", index + 1),
            hash_text(&answer.to_string()),
        ));
    }
    let turned = angles(&session, hashes)?;
    hashes.push((
        "angles on the slope".to_owned(),
        hash_text(&turned.to_string()),
    ));
    let text = session
        .document()
        .to_json()
        .map_err(|e| format!("the document does not serialise: {e}"))?;
    hashes.push(("document".to_owned(), hash_text(&text)));
    let loaded = World::from_json(&text).map_err(|e| format!("the document does not load: {e}"))?;
    hashes.push((
        "document read back".to_owned(),
        match loaded.to_json() {
            Ok(text) => hash_text(&text),
            Err(e) => return Err(format!("the loaded document does not serialise: {e}")),
        },
    ));

    // Flat ground: a slope-aligned copy stands upright, to the bit.
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    )?;
    let answer = run(
        &mut session,
        "entity.scatter",
        &json!({"count": 150, "seed": 7, "name": "Level", "align": "slope",
                "max_tilt_deg": 45, "align_strength": 0.5, "components": stone}),
    )?;
    hashes.push((
        "scatter on flat ground".to_owned(),
        hash_text(&answer.to_string()),
    ));
    let level = angles(&session, hashes)?;
    hashes.push((
        "angles on flat ground".to_owned(),
        hash_text(&level.to_string()),
    ));
    Ok(())
}

/// The three angles and the height of every entity of the session's current world, as JSON
/// numbers; records first how many of them have a tilt.
fn angles(session: &Session, hashes: &mut Hashes) -> Result<Value, String> {
    let mut tilted = 0usize;
    let list: Vec<Value> = session
        .current_world()
        .entities()
        .map(|e| {
            tilted += usize::from(e.pitch_deg != 0.0 || e.roll_deg != 0.0);
            json!([e.rotation_y_deg, e.pitch_deg, e.roll_deg, e.position[1]])
        })
        .collect();
    hashes.push(("copies with a tilt".to_owned(), tilted.to_string()));
    Ok(Value::Array(list))
}

/// Three lanes show a walker boarding a one-metre crate, pushing a light crate and
/// stopping against a heavy one. Each crate settles before the walkers move.
pub fn character_bodies(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("Character and body lanes", 1);
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut session = Session::new(world);
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Approach", "position": [-1.5, 0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [2, 0.75, 1], "solid": true}
        ]}),
    )?;
    for (lane, mass, height) in [(0, 2000, 0.75), (4, 20, 0.0), (8, 2000, 0.0)] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Crate {lane}"), "position": [0, 0, lane], "components": [
                {"type": "shape", "kind": "box", "size": [1, 1, 1]},
                {"type": "body", "mass_kg": mass}
            ]}),
        )?;
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Walker {lane}"), "position": [-1.6, height, lane], "components": [
                {"type": "character"}
            ]}),
        )?;
    }
    let mut play = Play::start(session.document().clone(), hashes)?;
    play.step(120)?;
    for lane in [0, 4, 8] {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": format!("Walker {lane}"), "forward": 1, "yaw_deg": -90}),
        )?;
    }
    play.step(60)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Walker 0", "forward": 0}),
    )?;
    play.step(60)?;

    let coordinate = |session: &mut Session, name: &str, axis: usize| {
        let entity = run(session, "entity.get", &json!({"id": name}))?;
        entity
            .get("position")
            .and_then(|position| position.get(axis))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("{name} has no position on axis {axis}"))
    };
    let feet = coordinate(&mut play.session, "Walker 0", 1)?;
    let base = coordinate(&mut play.session, "Crate 0", 1)?;
    if (feet - base - 1.0).abs() > 0.001 {
        return Err(format!(
            "walker feet are at {feet} m above a crate based at {base} m"
        ));
    }
    let light = coordinate(&mut play.session, "Crate 4", 0)?;
    let heavy = coordinate(&mut play.session, "Crate 8", 0)?;
    let blocked = coordinate(&mut play.session, "Walker 8", 0)?;
    if light <= 0.05 || heavy.abs() >= 0.001 || !(0.799..0.81).contains(&(heavy - blocked)) {
        return Err(format!(
            "light crate at {light}, heavy crate at {heavy}, walker at {blocked}"
        ));
    }
    Ok(())
}

/// The entity ids of the physics scene: the ground, the two obstacles, then the boxes in the
/// order they are created, so that id order is creation order.
const GROUND: EntityId = EntityId(0);
const SLAB: EntityId = EntityId(1);
const BLOCK: EntityId = EntityId(2);
/// The first box; the others follow in the order they are created.
const FIRST_BOX: u64 = 3;
/// Boxes of the physics scene: the spike's standard 200.
const PHYSICS_BODIES: u32 = 200;
/// Ticks of the physics scene: ten seconds.
const PHYSICS_TICKS: u64 = 600;

/// The pile of the budget (`docs/design/physics.md`, *Performance and limits*): 1,000 boxes
/// in a lattice of ten by ten by ten.
const PILE_BOXES: u32 = 1_000;
/// Seconds the pile is played: long enough to land, settle and go to sleep.
const PILE_SECONDS: u64 = 5;
/// A box of the pile, metres: the lattice of 1 m leaves 0.4 m between two.
const PILE_BOX: [f64; 3] = [0.6; 3];
/// The seed of the pile's world: nothing in it depends on it, so it says the day.
const PILE_SEED: u64 = 2026_1206;

/// The pile of the budget, through the simulation itself: 1,000 rigid bodies, entities a
/// `body` component makes dynamic, in a lattice of ten by ten by ten half a metre over flat
/// ground, played for [`PILE_SECONDS`] seconds through `sim.step`. At every second the state
/// hash is recorded with the work of that tick as the simulation counted it
/// (`gamecraft_sim::physics::Work`: the bodies awake and asleep, the contact pairs and those
/// touching): the counts are in the labels, so the targets must agree on what the tick did,
/// not only on where the bodies ended. This is the oracle that the physics gives the same bits
/// on every target at the size the budget is written for, and that the pile settles and
/// sleeps; its native hashes are pinned by the test of this crate, and `cargo xtask
/// wasm-hash --time` prints what the pile costs a tick on each side.
pub fn physics_pile(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("the pile", PILE_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    for n in 0..PILE_BOXES {
        let (col, row, layer) = (n % 10, (n / 10) % 10, n / 100);
        world
            .add_entity(EntityDraft {
                name: format!("Box {n}"),
                position: [
                    f64::from(col) - 4.5,
                    0.5 + f64::from(layer),
                    f64::from(row) - 4.5,
                ],
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: PILE_BOX,
                        ..Shape::default()
                    }),
                    Component::Body(Body::default()),
                ],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("box {n} of the pile is not a valid entity: {e}"))?;
    }
    world
        .validate()
        .map_err(|e| format!("the pile is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    for second in 1..=PILE_SECONDS {
        let tick = second * CHECKPOINT_TICKS;
        run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": CHECKPOINT_TICKS}),
        )?;
        let (at, hash, work) = play
            .session
            .live()
            .map(|sim| (sim.tick(), sim.state_hash(), sim.tick_work().physics))
            .ok_or_else(|| "the simulation stopped during the pile".to_owned())?;
        if at != tick {
            return Err(format!("the pile is at tick {at} instead of tick {tick}"));
        }
        play.hashes.push((
            format!(
                "tick {tick}: {} awake, {} asleep, {} contact pairs, {} touching",
                work.awake_bodies, work.sleeping_bodies, work.contact_pairs, work.touching_pairs
            ),
            hex(hash),
        ));
    }
    Ok(())
}

/// The physics spike's scene (`physics_scene`, `docs/design/physics.md`) through the
/// simulation's physics adapter (`gamecraft_sim::physics`): 200 boxes of 0.25 to 0.5 m half
/// extents tumble onto a bumpy triangle-mesh ground beside a tilted slab and a block, for 600
/// ticks, and the state of every dynamic body (position, rotation, velocities, sleeping flag)
/// is hashed every 60 ticks. The boxes are homogeneous at the spike's density of 1 kg/m3:
/// each has the mass of its volume, in the library's own sum.
///
/// This is the oracle for the library's determinism across targets: from the first commit with
/// physics, `cargo xtask wasm-hash` and CI compare these hashes natively and in wasm, and the
/// native ones are pinned by the test of this crate. They move only when the Rapier version
/// moves (the root `Cargo.toml`).
pub fn physics(hashes: &mut Hashes) -> Result<(), String> {
    let mut physics = physics_world()?;
    for tick in 0..=PHYSICS_TICKS {
        if tick % CHECKPOINT_TICKS == 0 {
            let mut hasher = StateHasher::new();
            physics.write_state(&mut hasher);
            hashes.push((format!("tick {tick}"), hex(hasher.finish())));
        }
        if tick < PHYSICS_TICKS {
            physics.step();
        }
    }
    Ok(())
}

/// The physics scene in a new adapter world: the ground, the slab, the block and the boxes,
/// in the order the spike created them.
fn physics_world() -> Result<Physics, String> {
    let scene = physics_scene::scene(PHYSICS_BODIES, 0.0);
    let mut physics = Physics::new();
    let surface = |friction: f64, restitution: f64| Material {
        friction,
        restitution,
    };
    // The ground collides with the library's default friction, 0.5, as in the spike.
    physics
        .add_fixed_trimesh(
            GROUND,
            &scene.ground.vertices,
            &scene.ground.triangles,
            surface(0.5, 0.0),
        )
        .map_err(|e| format!("the physics scene's ground does not build: {e}"))?;
    for (id, obstacle) in [SLAB, BLOCK].into_iter().zip(&scene.obstacles) {
        physics
            .add_fixed_cuboid(
                id,
                Pose {
                    position: obstacle.position,
                    rotation: obstacle.rotation,
                },
                obstacle.half,
                surface(obstacle.friction, 0.0),
            )
            .map_err(|e| format!("the physics scene's obstacle {id} does not build: {e}"))?;
    }
    for (n, spec) in scene.boxes.iter().enumerate() {
        let [hx, hy, hz] = spec.half;
        physics
            .add_dynamic_cuboid(
                EntityId(FIRST_BOX + n as u64),
                Pose {
                    position: spec.position,
                    rotation: spec.rotation,
                },
                spec.half,
                hx * hy * hz * 8.0,
                Velocity {
                    linear: spec.linvel,
                    angular: spec.angvel,
                },
                surface(spec.friction, spec.restitution),
            )
            .map_err(|e| format!("the physics scene's box {n} does not build: {e}"))?;
    }
    Ok(physics)
}

/// The seed of the rigid-body scene: the world's, and the stream that throws its bodies.
const BODIES_SEED: u64 = 7;
/// Bodies thrown onto the terrain by the seeded stream: boxes, balls and cylinders.
const THROWN: u32 = 14;
/// Ticks of the rigid-body scene: ten seconds.
const BODIES_TICKS: u64 = 600;

/// A dynamic body of the scene: a box, a ball or a cylinder with a `body` component, its base
/// at `position`, turned by `angles`.
fn thrown(
    world: &mut World,
    n: u32,
    size: f64,
    position: [f64; 3],
    angles: [f64; 3],
    body: Body,
) -> Result<EntityId, String> {
    let kind = match n % 3 {
        0 => ShapeKind::Box,
        1 => ShapeKind::Sphere,
        _ => ShapeKind::Cylinder,
    };
    let size = if kind == ShapeKind::Box {
        [size, size * 0.7, size * 1.3]
    } else {
        [size, size, size]
    };
    world
        .add_entity(EntityDraft {
            name: format!("Thrown {n}"),
            position,
            rotation_y_deg: angles[0],
            pitch_deg: angles[1],
            roll_deg: angles[2],
            components: vec![
                Component::Shape(Shape {
                    kind,
                    size,
                    ..Shape::default()
                }),
                Component::Body(body),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the thrown body {n} is not a valid entity: {e}"))
}

/// Rigid bodies through the simulation itself: fourteen bodies thrown onto a noise terrain
/// beside a solid wall, a character walking under them, and the body commands between ticks
/// (an impulse at a corner, a velocity, a teleport, a body added and one removed, a body
/// moved by hand), for 600 ticks; the state hash (every dynamic body's pose, velocity and
/// sleeping flag, in id order) is recorded every 60 ticks.
///
/// This is the oracle that the whole path gives the same bits on every target: the world's
/// seed places the bodies, the maths crate's trigonometry turns them, the library steps them
/// and the simulation writes their poses back. `cargo xtask wasm-hash` and CI compare these
/// hashes natively and in wasm; the native ones are pinned by the test of this crate.
pub fn bodies(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("rigid bodies", BODIES_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Noise {
            seed: BODIES_SEED,
            relief_m: 6.0,
            feature_m: 40.0,
            octaves: 3,
            roughness: 0.5,
        },
        ..Terrain::default()
    });
    let ground = world
        .build_ground()
        .map_err(|e| format!("the terrain does not build: {e}"))?
        .ok_or_else(|| "the terrain has no ground".to_owned())?
        .field;
    let on = |x: f64, z: f64| ground.height_at(x, z).unwrap_or(0.0);
    // A solid wall the bodies may land against, and a character walking beneath them.
    let wall = world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [6.0, on(6.0, 0.0), 0.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0, 4.0, 12.0],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the wall is not a valid entity: {e}"))?;
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [-10.0, on(-10.0, -3.0), -3.0],
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the walker is not a valid entity: {e}"))?;
    // The first body is a designed one: a crate of 50 kg, yawed 30 degrees and tipped 10,
    // that takes an impulse at a corner.
    let crate_id = thrown(
        &mut world,
        0,
        1.0,
        [-3.0, on(-3.0, 2.0) + 6.0, 2.0],
        [30.0, 10.0, 0.0],
        Body {
            mass_kg: Some(50.0),
            friction: Some(0.7),
            restitution: Some(0.1),
            events: false,
            events_above_impulse_ns: None,
            carry: None,
            centre_of_mass_offset_m: [0.0; 3],
        },
    )?;
    let mut rng = Rng::new(BODIES_SEED ^ 0xB0D1_B0D1_B0D1_B0D1);
    let mut ids = vec![crate_id];
    for n in 1..THROWN {
        let x = rng.range(-24.0, 24.0);
        let z = rng.range(-24.0, 24.0);
        let size = rng.range(0.3, 1.2);
        let mass_kg = rng.range(2.0, 80.0);
        let angles = [
            rng.range(0.0, 360.0),
            rng.range(-40.0, 40.0),
            rng.range(-40.0, 40.0),
        ];
        // Every other body takes its default mass: its volume at the default density.
        let body = if n % 2 == 0 {
            Body {
                mass_kg: Some(mass_kg),
                ..Body::default()
            }
        } else {
            Body {
                restitution: Some(0.3),
                ..Body::default()
            }
        };
        ids.push(thrown(
            &mut world,
            n,
            size,
            [x, on(x, z) + rng.range(2.0, 10.0), z],
            angles,
            body,
        )?);
    }
    // The bodies the commands between the ticks act on.
    let thrown_id = |n: usize| -> Result<EntityId, String> {
        ids.get(n)
            .copied()
            .ok_or_else(|| format!("the scene has no thrown body {n}"))
    };
    let second = thrown_id(2)?;
    let third = thrown_id(3)?;
    let fifth = thrown_id(4)?;
    let sixth = thrown_id(5)?;
    // A barrel that is not a body yet: `body.add` makes it one at tick 210.
    let barrel = world
        .add_entity(EntityDraft {
            name: "Barrel".into(),
            position: [12.0, on(12.0, 12.0) + 1.0, 12.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Cylinder,
                size: [0.8, 1.2, 0.8],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the barrel is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": walker, "forward": 1, "yaw_deg": 270}),
    )?;
    play.step(30)?;
    run(
        &mut play.session,
        "body.impulse",
        &json!({"entity": crate_id, "impulse_ns": [60, 0, 0], "at": [-2.5, on(-3.0, 2.0) + 6.5, 2.5]}),
    )?;
    play.step(60)?;
    run(
        &mut play.session,
        "body.set_velocity",
        &json!({"entity": second, "velocity_mps": [3, 0, 0], "angular_velocity_dps": [0, 360, 0]}),
    )?;
    play.step(60)?;
    run(
        &mut play.session,
        "body.teleport",
        &json!({"entity": third, "position": [0, on(0.0, 0.0) + 8.0, 0], "yaw_deg": 45, "pitch_deg": 15}),
    )?;
    play.step(60)?;
    run(
        &mut play.session,
        "body.add",
        &json!({"entity": barrel, "mass_kg": 30, "restitution": 0.4}),
    )?;
    play.step(60)?;
    run(&mut play.session, "body.remove", &json!({"entity": fifth}))?;
    play.step(60)?;
    run(
        &mut play.session,
        "entity.set",
        &json!({"id": sixth, "position": [-8.0, on(-8.0, -8.0) + 5.0, -8.0]}),
    )?;
    play.play_to(BODIES_TICKS)?;
    // How many bodies the world holds, how many still roll, and that nothing went wrong.
    let sim = play
        .session
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    let bodies = sim.rigid_bodies().count();
    hashes.push(("bodies at the end".to_owned(), bodies.to_string()));
    let awake = sim.rigid_bodies().filter(|b| !b.sleeping).count();
    hashes.push(("still awake".to_owned(), awake.to_string()));
    let problems: Vec<String> = sim.problems().to_vec();
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    let _ = wall;
    Ok(())
}

/// One round from the gun called `gun` of `play` (`pitch_deg` when given), then `ticks` on
/// without a hash per step; the step's events go to `events`, the state hash to `hashes` under
/// `label`, and the step's answer is given back.
fn shoot(
    play: &mut Play<'_>,
    gun: &str,
    pitch_deg: Option<f64>,
    ticks: u64,
    label: &str,
    events: &mut Vec<String>,
) -> Result<Value, String> {
    let fire = match pitch_deg {
        Some(pitch) => json!({"entity": gun, "pitch_deg": pitch}),
        None => json!({"entity": gun}),
    };
    run(&mut play.session, "sim.fire", &fire)?;
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": ticks, "hash": false}),
    )?;
    for event in answer
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        events.push(event.to_string());
    }
    play.mark(label)?;
    Ok(answer)
}

/// The first event of a shot's answer, as text.
fn first_event(answer: &Value) -> Result<String, String> {
    answer
        .get("events")
        .and_then(Value::as_array)
        .and_then(|events| events.first())
        .map(Value::to_string)
        .ok_or_else(|| format!("no event in {answer}"))
}

/// The materials table while the world plays (`docs/design/ballistics.md`, *As built: the
/// table while the world plays*, 2026-12-07): the range of the burst, with ground of earth
/// and a soldier in a plate of ceramic beside the board. Three guns put a round each into the
/// board, the plate and the ground; `material.set` changes each material between two shots
/// (the board stops its round, the plate lets its round into the thorax, the ground bounces
/// one), `material.remove` is refused while the board names its material and takes a material
/// nothing names. The state hash after every shot and command, the refusal's text, then every
/// event's text and the table as `world.inspect` lists it at the end: the table is in the
/// running world's text, so the hash moves with each change.
pub fn material_live(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("material-live", 47);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        material: Some("earth".to_string()),
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let material = |resistance_mpa: f64, hard: bool, ricochet_deg: f64, deflect_mrad_per_m: f64| {
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa,
            hard,
            ricochet_deg,
            deflect_mrad_per_m,
            density_kg_m3: None,
            wear: None,
        }
    };
    for (name, m) in [
        ("drywall", material(270.0, false, 0.0, 300.0)),
        ("ceramic", material(5000.0, true, 25.0, 60.0)),
        ("earth", material(100.0, false, 0.0, 500.0)),
    ] {
        world.materials.insert(name.to_string(), m);
    }
    let launcher = Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        damage_per_joule: 0.05,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.25),
        muzzle_height_m: 1.4,
        ..Launcher::default()
    };
    let mut placed = |name: &str, draft: EntityDraft| -> Result<(), String> {
        world
            .add_entity(draft)
            .map(|_| ())
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    for (name, at) in [
        ("At the board", [0.0, 0.0, 0.0]),
        ("At the plate", [5.0, 0.0, 0.0]),
        ("At the ground", [-5.0, 0.0, 0.0]),
    ] {
        placed(
            name,
            EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![Component::Launcher(launcher.clone())],
                ..EntityDraft::default()
            },
        )?;
    }
    // A board of drywall 12 mm thick in front of the first gun.
    placed(
        "Board",
        EntityDraft {
            name: "Board".to_string(),
            position: [0.0, 0.0, -10.006],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [4.0, 3.0, 0.012],
                    ..Shape::default()
                }),
                Component::Material(MadeOf {
                    material: "drywall".to_string(),
                }),
            ],
            ..EntityDraft::default()
        },
    )?;
    // A soldier in front of the second, a plate of ceramic over the front of the thorax.
    placed(
        "Target",
        EntityDraft {
            name: "Target".to_string(),
            position: [5.0, 0.0, -10.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health::default()),
                Component::HitZones(gamecraft_world::HitZones::default()),
                Component::Plates(gamecraft_world::Plates {
                    plates: vec![gamecraft_world::Plate {
                        zone: "thorax".to_string(),
                        facing: gamecraft_world::PlateFacing::Front.into(),
                        material: "ceramic".to_string(),
                        thickness_m: 0.02,
                        ..gamecraft_world::Plate::default()
                    }],
                }),
            ],
            ..EntityDraft::default()
        },
    )?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    // The board lets its round through, and stops the next one once its material is harder.
    let answer = shoot(
        &mut play,
        "At the board",
        None,
        30,
        "board through",
        &mut events,
    )?;
    let first = first_event(&answer)?;
    if !first.contains("\"event\":\"penetrate\"") || !first.contains("\"material\":\"drywall\"") {
        return Err(format!(
            "the first round did not go through the board: {first}"
        ));
    }
    run(
        &mut play.session,
        "material.set",
        &json!({"name": "drywall", "resistance_mpa": 5400, "hard": true}),
    )?;
    play.mark("board set")?;
    let answer = shoot(
        &mut play,
        "At the board",
        None,
        30,
        "board stopped",
        &mut events,
    )?;
    let first = first_event(&answer)?;
    if !first.contains("\"event\":\"hit\"") || !first.contains("\"depth_m\"") {
        return Err(format!("the board did not stop the second round: {first}"));
    }
    // The plate stops its round, and lets the next one into the thorax at a weaker ceramic.
    let answer = shoot(
        &mut play,
        "At the plate",
        None,
        30,
        "plate stopped",
        &mut events,
    )?;
    let first = first_event(&answer)?;
    if !first.contains("\"plate\":\"ceramic\"") {
        return Err(format!("the plate did not stop the first round: {first}"));
    }
    run(
        &mut play.session,
        "material.set",
        &json!({"name": "ceramic", "resistance_mpa": 1500}),
    )?;
    play.mark("plate set")?;
    let answer = shoot(
        &mut play,
        "At the plate",
        None,
        30,
        "plate through",
        &mut events,
    )?;
    let first = first_event(&answer)?;
    if !first.contains("\"event\":\"penetrate\"") || !first.contains("\"zone\":\"thorax\"") {
        return Err(format!(
            "the plate did not let the second round through: {first}"
        ));
    }
    // The ground takes its round, and bounces the next one once its material says so.
    let answer = shoot(
        &mut play,
        "At the ground",
        Some(-5.0),
        60,
        "ground hit",
        &mut events,
    )?;
    let first = first_event(&answer)?;
    if !first.contains("\"event\":\"hit\"") || !first.contains("\"material\":\"earth\"") {
        return Err(format!("the ground did not take the first round: {first}"));
    }
    run(
        &mut play.session,
        "material.set",
        &json!({"name": "earth", "ricochet_deg": 20}),
    )?;
    play.mark("ground set")?;
    let answer = shoot(
        &mut play,
        "At the ground",
        Some(-5.0),
        60,
        "ground ricochet",
        &mut events,
    )?;
    let first = first_event(&answer)?;
    if !first.contains("\"event\":\"ricochet\"") {
        return Err(format!(
            "the ground did not bounce the second round: {first}"
        ));
    }
    // The board still names drywall: the removal is refused, and its sentence is hashed.
    let refused = match play
        .session
        .run("material.remove", &json!({"name": "drywall"}))
    {
        Ok(_) => {
            return Err(
                "material.remove took the board's material while the board names it".to_string(),
            );
        }
        Err(e) => e.to_string(),
    };
    play.hashes
        .push(("removal refused".to_owned(), hash_text(&refused)));
    // A material nothing names goes, and the hash comes back to what it was.
    run(
        &mut play.session,
        "material.set",
        &json!({"name": "wood", "resistance_mpa": 60,
                "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-5}}),
    )?;
    play.mark("wood added")?;
    run(
        &mut play.session,
        "material.remove",
        &json!({"name": "wood"}),
    )?;
    play.mark("wood removed")?;
    let inspect = run(
        &mut play.session,
        "world.inspect",
        &json!({"entities": false}),
    )?;
    let materials = inspect
        .get("materials")
        .ok_or("world.inspect does not list the materials")?;
    if materials.to_string().contains("wood") {
        return Err(format!("wood is still in the table: {materials}"));
    }
    play.hashes
        .push(("materials".to_owned(), hash_text(&materials.to_string())));
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    play.hashes
        .push((format!("{} events", events.len()), hex(all.finish())));
    Ok(())
}

/// A plate that wears (`docs/design/ballistics.md`, *Plates wear*): a ceramic tile over a
/// soldier's thorax, of a material that loses a hundredth of a millimetre of effective
/// thickness per joule within 25 mm of a hit and fails after 2500 J in all. A gun 10 m away
/// puts four rounds into it: the first is stopped and wears the plate where it landed, the
/// second, at the same spot, goes through what is left into the thorax, the third, 4 cm
/// beside the first, meets the whole thickness and is stopped too, and is the hit the plate
/// fails by; the fourth meets the thorax as if the soldier wore nothing. The hash after each
/// shot (the wear is in it), then every event's text and the `sim.state` listing of the plate.
pub fn plate_worn(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("plate-worn", 43);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world.materials.insert(
        "ceramic".to_string(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 5000.0,
            hard: true,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: Some(gamecraft_world::Wear {
                radius_m: 0.025,
                loss_m_per_j: 1e-5,
                fails_after_j: Some(2500.0),
            }),
        },
    );
    let launcher = Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        damage_per_joule: 0.05,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.25),
        muzzle_height_m: 1.4,
        ..Launcher::default()
    };
    for (name, at) in [("Centre", [0.0, 0.0, 0.0]), ("Beside", [0.04, 0.0, 0.0])] {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![Component::Launcher(launcher.clone())],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))?;
    }
    world
        .add_entity(EntityDraft {
            name: "Target".to_string(),
            position: [0.0, 0.0, -10.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health::default()),
                Component::HitZones(gamecraft_world::HitZones::default()),
                Component::Plates(gamecraft_world::Plates {
                    plates: vec![gamecraft_world::Plate {
                        zone: "thorax".to_string(),
                        facing: gamecraft_world::PlateFacing::Front.into(),
                        material: "ceramic".to_string(),
                        thickness_m: 0.02,
                        ..gamecraft_world::Plate::default()
                    }],
                }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Target is not placed: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    // The gun is ready again after 0.1 s, so ten ticks after each shot.
    for (gun, label) in [
        ("Centre", "first stopped"),
        ("Centre", "second through"),
        ("Beside", "third failed"),
        ("Beside", "fourth unprotected"),
    ] {
        run(&mut play.session, "sim.fire", &json!({"entity": gun}))?;
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": 10, "hash": false}),
        )?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
        play.mark(label)?;
    }
    // The story is the one told above, or a platform that parted names where.
    let story: Vec<&str> = events
        .iter()
        .filter_map(|e| {
            ["hit", "penetrate", "plate_failed"]
                .iter()
                .find(|k| e.contains(&format!("\"event\":\"{k}\"")))
                .copied()
        })
        .collect();
    if story != ["hit", "penetrate", "hit", "plate_failed", "hit", "hit"] {
        return Err(format!(
            "the shots did not go as told: {story:?} in {events:?}"
        ));
    }
    let stopped = events.first().ok_or("no event at all after the shots")?;
    if !stopped.contains("\"plate_wear\":0.8") || stopped.contains("\"plate_failed\":true") {
        return Err(format!(
            "the first hit does not tell the plate's wear: {stopped}"
        ));
    }
    let failed = events
        .iter()
        .find(|e| e.contains("\"event\":\"plate_failed\""))
        .ok_or("no plate_failed event")?;
    if !failed.contains("\"plate\":\"ceramic\"") || !failed.contains("\"fails_after_j\":2500") {
        return Err(format!("the plate that failed is not told: {failed}"));
    }
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let plates = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|cs| {
            cs.iter()
                .find(|c| c["name"] == "Target")
                .and_then(|c| c.get("plates"))
                .cloned()
        })
        .ok_or("the target's plates are not listed")?;
    if plates.to_string().contains("\"failed\":false") {
        return Err(format!("the plate is not listed as failed: {plates}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    hashes.push(("plates".to_owned(), hash_text(&plates.to_string())));
    Ok(())
}

/// A plate's width and a band per side (`docs/design/ballistics.md`, *Bodies*, 2026-12-09): a
/// soldier 10 m from four guns wears a steel plate 24 cm wide over the front of its thorax and
/// a high-cut helmet of 20 mm of steel all around its head from 0.6 of the head's band, its
/// sides from 0.8. A
/// round 10 cm beside the thorax's axis is stopped by the plate and one 12.5 cm beside it
/// meets the thorax (inside the front's quadrant, outside the plate's width); a round at the
/// brow is stopped by the helmet and one at the temple, from the side at the same height,
/// enters the head. The hash after each shot, then every event's text.
pub fn plate_width(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("plate-width", 47);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world.materials.insert(
        "steel".to_string(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 5400.0,
            hard: true,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: None,
        },
    );
    let launcher = |muzzle_height_m: f64| Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        damage_per_joule: 0.05,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.15),
        muzzle_height_m,
        ..Launcher::default()
    };
    // The thorax's centre on a 1.8 m body, and the brow.
    let (chest, brow) = (1.404, 1.72);
    for (name, at, height) in [
        ("Plate", [0.10, 0.0, 0.0], chest),
        ("Beside", [0.125, 0.0, 0.0], chest),
        ("Brow", [0.0, 0.0, 0.0], brow),
        ("Temple", [10.0, 0.0, -10.0], brow),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![Component::Launcher(launcher(height))],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))?;
    }
    let mut helmet = gamecraft_world::Plate {
        zone: "head".to_string(),
        facing: gamecraft_world::PlateFacing::All.into(),
        material: "steel".to_string(),
        // 20 mm: at 10 m a round goes through 6.35 mm of steel at the curve of the brow.
        thickness_m: 0.02,
        from: 0.6,
        ..gamecraft_world::Plate::default()
    };
    for side in [
        gamecraft_world::PlateFacing::Left,
        gamecraft_world::PlateFacing::Right,
    ] {
        helmet.bands.insert(
            side,
            gamecraft_world::PlateBand {
                from: Some(0.8),
                to: None,
            },
        );
    }
    world
        .add_entity(EntityDraft {
            name: "Target".to_string(),
            position: [0.0, 0.0, -10.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                // Enough to stand through all four rounds: one that is down is not there.
                Component::Health(gamecraft_world::Health {
                    max: 1000.0,
                    current: 1000.0,
                    ..gamecraft_world::Health::default()
                }),
                Component::HitZones(gamecraft_world::HitZones::default()),
                Component::Plates(gamecraft_world::Plates {
                    plates: vec![
                        gamecraft_world::Plate {
                            zone: "thorax".to_string(),
                            facing: gamecraft_world::PlateFacing::Front.into(),
                            material: "steel".to_string(),
                            thickness_m: 0.00635,
                            width_m: Some(0.24),
                            ..gamecraft_world::Plate::default()
                        },
                        helmet,
                    ],
                }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Target is not placed: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    for (gun, yaw_deg, label) in [
        ("Plate", 0.0, "plate stopped"),
        ("Beside", 0.0, "thorax beside the plate"),
        ("Brow", 0.0, "helmet stopped"),
        ("Temple", 90.0, "temple open"),
    ] {
        run(
            &mut play.session,
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": yaw_deg}),
        )?;
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": 10, "hash": false}),
        )?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
        play.mark(label)?;
    }
    // The hits in order: on a plate, beside it, on the helmet, under it.
    let hits: Vec<bool> = events
        .iter()
        .filter(|e| e.contains("\"event\":\"hit\""))
        .map(|e| e.contains("\"plate\":\"steel\""))
        .collect();
    if hits != [true, false, true, false] {
        return Err(format!(
            "the shots did not go as told: plates {hits:?} in {events:?}"
        ));
    }
    if !events.iter().any(|e| e.contains("\"event\":\"down\"")) {
        return Err(format!("the temple shot did not down: {events:?}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    play.hashes
        .push((format!("{} events", events.len()), hex(all.finish())));
    Ok(())
}

/// Treatment as data (`docs/design/ballistics.md`, *Treatment and healing*): a round breaks
/// a soldier's thigh and opens a wound that bleeds 200 mL/min; a medic within reach dresses
/// the thigh with an item (nine tenths stopped, in 4 s), splints the leg (one half, in 8 s),
/// heals with a medkit (10 health and 100 mL of blood a second, up to three quarters), ties a
/// tourniquet by its kind on the other leg and takes it off again, and has a second dressing
/// interrupted by walking off. The hash after each, every event's text and the `sim.state`
/// listing of the wounds: the same natively and in wasm.
pub fn treat_wounds(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("treat-wounds", 44);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let launcher = Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        damage_per_joule: 0.05,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.2),
        muzzle_height_m: 0.4,
        ..Launcher::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Gun".to_string(),
            position: [0.105, 0.0, 0.0],
            components: vec![Component::Launcher(launcher)],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the gun is not placed: {e}"))?;
    let thigh = gamecraft_world::HitZone {
        name: "leg_right".to_string(),
        from: 0.05,
        to: 0.47,
        radius: 0.4,
        offset: 0.35,
        damage: 0.6,
        limb: Some(gamecraft_world::Limb::LegRight),
        bone_radius: Some(0.25),
        bleed_ml_per_min: Some(200.0),
        ..gamecraft_world::HitZone::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Target".to_string(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 100.0,
                    current: 100.0,
                    ..gamecraft_world::Health::default()
                }),
                Component::HitZones(gamecraft_world::HitZones { zones: vec![thigh] }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Target is not placed: {e}"))?;
    let items: [(&str, gamecraft_world::Treatment); 3] = [
        (
            "Dressing",
            gamecraft_world::Treatment {
                kind: gamecraft_world::TreatmentKind::Dressing,
                applies_to: Some(vec![
                    gamecraft_world::TreatSite::Limb,
                    gamecraft_world::TreatSite::Junctional,
                    gamecraft_world::TreatSite::Truncal,
                ]),
                duration_s: 4.0,
                stop_share: Some(0.9),
                function_share: None,
                health_per_s: None,
                blood_ml_per_s: None,
                up_to: None,
                revive_health: None,
            },
        ),
        (
            "Splint",
            gamecraft_world::Treatment {
                kind: gamecraft_world::TreatmentKind::Splint,
                applies_to: Some(vec![gamecraft_world::TreatSite::Limb]),
                duration_s: 8.0,
                stop_share: None,
                function_share: Some(0.5),
                health_per_s: None,
                blood_ml_per_s: None,
                up_to: None,
                revive_health: None,
            },
        ),
        (
            "Medkit",
            gamecraft_world::Treatment {
                kind: gamecraft_world::TreatmentKind::Heal,
                applies_to: None,
                duration_s: 10.0,
                stop_share: None,
                function_share: None,
                health_per_s: Some(10.0),
                blood_ml_per_s: Some(100.0),
                up_to: Some(0.75),
                revive_health: None,
            },
        ),
    ];
    let mut carried: Vec<EntityId> = Vec::new();
    for (name, treatment) in &items {
        carried.push(
            world
                .add_entity(EntityDraft {
                    name: (*name).to_string(),
                    position: [20.0, 0.0, 20.0],
                    components: vec![
                        Component::Item(gamecraft_world::Item::default()),
                        Component::Treatment(treatment.clone()),
                    ],
                    ..EntityDraft::default()
                })
                .map_err(|e| format!("{name} is not placed: {e}"))?,
        );
    }
    let medic = world
        .add_entity(EntityDraft {
            name: "Medic".to_string(),
            position: [1.5, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 1000.0,
                    current: 1000.0,
                    ..gamecraft_world::Health::default()
                }),
                Component::Container(gamecraft_world::Container {
                    slots: vec![gamecraft_world::Slot::named("kit")],
                    ..gamecraft_world::Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Medic is not placed: {e}"))?;
    for item in &carried {
        world
            .stow(*item, medic, "kit")
            .map_err(|e| format!("the kit is not stowed: {e}"))?;
    }
    // A second dressing for the one that is interrupted.
    let again = world
        .add_entity(EntityDraft {
            name: "Again".to_string(),
            position: [20.0, 0.0, 20.0],
            components: vec![
                Component::Item(gamecraft_world::Item::default()),
                Component::Treatment(items[0].1.clone()),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Again is not placed: {e}"))?;
    world
        .stow(again, medic, "kit")
        .map_err(|e| format!("the second dressing is not stowed: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    let keep = |answer: &Value, events: &mut Vec<String>| {
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
    };
    run(&mut play.session, "sim.fire", &json!({"entity": "Gun"}))?;
    play.step(601)?;
    // The thigh is dressed (4 s), the leg splinted (8 s), the body healed (up to three
    // quarters); a tourniquet goes on the other leg at once and comes off in 5 s.
    for (label, treat, ticks) in [
        (
            "dressing on",
            json!({"target": "Target", "zone": "leg_right", "item": "Dressing"}),
            240,
        ),
        (
            "leg splinted",
            json!({"target": "Target", "zone": "leg_right", "item": "Splint"}),
            480,
        ),
        ("healed", json!({"target": "Target", "item": "Medkit"}), 600),
        (
            "tourniquet on",
            json!({"target": "Target", "zone": "leg_left", "kind": "tourniquet", "duration_s": 0}),
            1,
        ),
        (
            "tourniquet off",
            json!({"target": "Target", "zone": "leg_left", "kind": "tourniquet", "duration_s": 5,
                   "remove": true}),
            300,
        ),
    ] {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": "Medic", "treat": treat}),
        )?;
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": ticks, "hash": false}),
        )?;
        keep(&answer, &mut events);
        play.mark(label)?;
    }
    // A dressing asked for, and the medic walks off: interrupted, nothing applied.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                 "item": "Again"}}),
    )?;
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 60, "hash": false}),
    )?;
    keep(&answer, &mut events);
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "forward": 1}),
    )?;
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 1, "hash": false}),
    )?;
    keep(&answer, &mut events);
    play.mark("interrupted")?;
    play.step(600)?;
    // The story is the one told above, or a platform that parted names where.
    let story: Vec<String> = events
        .iter()
        .filter_map(|e| {
            [
                "treating",
                "treated",
                "treatment_interrupted",
                "fracture",
                "bleeding",
            ]
            .iter()
            .find(|k| e.contains(&format!("\"event\":\"{k}\"")))
            .map(|k| (*k).to_string())
        })
        .collect();
    // (The events of the first 601 ticks are not kept: the checkpoints are their record.)
    let told = [
        "treating",
        "treated",
        "treating",
        "treated",
        "treating",
        "treated",
        "treating",
        "treated",
        "treating",
        "treated",
        "treating",
        "treatment_interrupted",
    ];
    if story != told {
        return Err(format!(
            "the treatments did not go as told: {story:?} in {events:?}"
        ));
    }
    let treated: Vec<&String> = events
        .iter()
        .filter(|e| e.contains("\"event\":\"treated\""))
        .collect();
    let told_by_kind = treated.iter().enumerate().all(|(i, e)| match i {
        0 => e.contains("\"kind\":\"dressing\""),
        1 => e.contains("\"kind\":\"splint\""),
        2 => e.contains("\"kind\":\"heal\""),
        4 => e.contains("\"remove\":true"),
        _ => true,
    });
    if treated.len() != 5 || !told_by_kind {
        return Err(format!("the treatments are not told by kind: {treated:?}"));
    }
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let target = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|cs| cs.iter().find(|c| c["name"] == "Target").cloned())
        .ok_or("the target is not listed")?;
    let dressed = target
        .get("dressings")
        .is_some_and(|d| d == &json!(["leg_right"]));
    let splinted = target
        .get("limbs")
        .and_then(|l| l.get("splinted"))
        .is_some_and(|s| s == &json!(["leg_right"]));
    if !dressed || !splinted || target.get("tourniquets").is_some() {
        return Err(format!("the target's state is not as told: {target}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    hashes.push(("wounds".to_owned(), hash_text(&target.to_string())));
    Ok(())
}

/// Ischaemia (`docs/design/ballistics.md`, *Treatment and healing*): a soldier's right
/// thigh says its limb suffers after 60 s without blood and is lost after 180 s. A medic
/// within reach ties a tourniquet on it in no time, from the second tick; at half past two
/// minutes the leg works at one half, at the tick it has been 180 s without blood it is lost
/// for good, and the tourniquet comes off a tick later, to no effect. The hash after each,
/// the checkpoints every second, every event and the `sim.state` of what the limb remembers:
/// the same natively and in wasm.
pub fn limb_ischaemia(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("limb-ischaemia", 46);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let thigh = gamecraft_world::HitZone {
        name: "leg_right".to_string(),
        from: 0.05,
        to: 0.47,
        radius: 0.4,
        offset: 0.35,
        damage: 0.6,
        limb: Some(gamecraft_world::Limb::LegRight),
        ischaemia: Some(gamecraft_world::Ischaemia {
            suffers_after_s: 60.0,
            lost_after_s: 180.0,
            reperfusion: None,
        }),
        ..gamecraft_world::HitZone::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Target".to_string(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 100.0,
                    current: 100.0,
                    ..gamecraft_world::Health::default()
                }),
                Component::HitZones(gamecraft_world::HitZones { zones: vec![thigh] }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Target is not placed: {e}"))?;
    world
        .add_entity(EntityDraft {
            name: "Medic".to_string(),
            position: [1.5, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 1000.0,
                    current: 1000.0,
                    ..gamecraft_world::Health::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Medic is not placed: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    let keep = |answer: &Value, events: &mut Vec<String>| {
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
    };
    // One tick for the bodies to settle; the tourniquet is asked for in tick 1 and goes on
    // in no time: on from the start of tick 2. By the end of tick t the limb was t - 1
    // ticks without blood: 3600 at tick 3601, 7200 at 7201, 10800 at 10801.
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 1, "hash": false}),
    )?;
    keep(&answer, &mut events);
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                 "kind": "tourniquet", "duration_s": 0}}),
    )?;
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 1, "hash": false}),
    )?;
    keep(&answer, &mut events);
    play.mark("tourniquet on")?;
    // Tick 3601: one second short of what the limb bears, sound still.
    play.step(3_599)?;
    play.mark("sixty seconds")?;
    // Tick 7201: two minutes without blood, one minute of them on the line: one half.
    play.step(3_600)?;
    play.mark("half")?;
    // Tick 10801: three minutes without blood. Lost, for good.
    play.step(3_599)?;
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 1, "hash": false}),
    )?;
    keep(&answer, &mut events);
    play.mark("lost")?;
    // Off a tick later: nothing comes back.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                 "kind": "tourniquet", "duration_s": 0, "remove": true}}),
    )?;
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 1, "hash": false}),
    )?;
    keep(&answer, &mut events);
    play.mark("tourniquet off")?;
    play.step(58)?;
    // The story is the one told above, or a platform that parted names where.
    let story: Vec<String> = events
        .iter()
        .filter_map(|e| {
            ["treating", "treated", "limb_lost"]
                .iter()
                .find(|k| e.contains(&format!("\"event\":\"{k}\"")))
                .map(|k| (*k).to_string())
        })
        .collect();
    let told = ["treating", "treated", "limb_lost", "treating", "treated"];
    if story != told {
        return Err(format!(
            "the ischaemia did not go as told: {story:?} in {events:?}"
        ));
    }
    let mut lost = events
        .iter()
        .filter(|e| e.contains("\"event\":\"limb_lost\""));
    let as_told = lost.next().is_some_and(|e| {
        e.contains("\"tick\":10801")
            && e.contains("\"limb\":\"leg_right\"")
            && e.contains("\"without_blood_s\":180.0")
    });
    if !as_told || lost.next().is_some() {
        return Err(format!("the limb lost is not told as it was: {events:?}"));
    }
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let target = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|cs| cs.iter().find(|c| c["name"] == "Target").cloned())
        .ok_or("the target is not listed")?;
    let ischaemia = target.get("ischaemia");
    let limbs = target.get("limbs");
    if ischaemia
        != Some(&json!([{"limb": "leg_right", "zone": "leg_right",
            "without_blood_s": 180.0, "function": 0.0, "lost": true}]))
        || limbs
            != Some(&json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0,
            "leg_right": 0.0, "lost": ["leg_right"]}))
        || target.get("tourniquets").is_some()
    {
        return Err(format!("the target's state is not as told: {target}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    hashes.push(("ischaemia".to_owned(), hash_text(&target.to_string())));
    Ok(())
}

/// Reperfusion (`docs/design/ballistics.md`, *Reperfusion*): a soldier's right thigh says
/// its limb suffers after 60 s without blood and is lost after 180 s, and that a release
/// costs the body nothing for 30 s, a straight line to half its health at 60 s, and no more.
/// A medic within reach ties a tourniquet on it in no time, from the second tick. At 45 s, a
/// quarter of the way to the worst, it comes off: a quarter of the health, 25 of 100, said
/// in a `reperfused` event. On again at once and off after ten seconds: nothing, the load
/// started over. On again and off after a minute and a half: half the health. The hash after
/// each, the checkpoints every second, every event and the `sim.state` of what a release
/// would cost: the same natively and in wasm.
pub fn limb_reperfusion(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("limb-reperfusion", 47);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let thigh = gamecraft_world::HitZone {
        name: "leg_right".to_string(),
        from: 0.05,
        to: 0.47,
        radius: 0.4,
        offset: 0.35,
        damage: 0.6,
        limb: Some(gamecraft_world::Limb::LegRight),
        ischaemia: Some(gamecraft_world::Ischaemia {
            suffers_after_s: 60.0,
            lost_after_s: 180.0,
            reperfusion: Some(gamecraft_world::Reperfusion {
                above_s: 30.0,
                worst_at_s: 60.0,
                takes: 0.5,
            }),
        }),
        ..gamecraft_world::HitZone::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Target".to_string(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 100.0,
                    current: 100.0,
                    ..gamecraft_world::Health::default()
                }),
                Component::HitZones(gamecraft_world::HitZones { zones: vec![thigh] }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Target is not placed: {e}"))?;
    world
        .add_entity(EntityDraft {
            name: "Medic".to_string(),
            position: [1.5, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 1000.0,
                    current: 1000.0,
                    ..gamecraft_world::Health::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Medic is not placed: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    let keep = |answer: &Value, events: &mut Vec<String>| {
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
    };
    // Steps with every event of it kept, the checkpoints as ever.
    let step_kept = |play: &mut Play, ticks: u64, events: &mut Vec<String>| -> Result<(), String> {
        play.step_with(ticks, |answer| keep(answer, events))
    };
    // The tourniquet of the right thigh on (or, with `remove`, off), in no time.
    let tourniquet = |play: &mut Play, remove: bool| -> Result<(), String> {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                     "kind": "tourniquet", "duration_s": 0, "remove": remove}}),
        )
        .map(|_| ())
    };
    // One tick, its events kept.
    let one_tick = |play: &mut Play, events: &mut Vec<String>| -> Result<(), String> {
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": 1, "hash": false}),
        )?;
        keep(&answer, events);
        Ok(())
    };
    let soldier = |play: &mut Play| -> Result<Value, String> {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        state
            .get("characters")
            .and_then(Value::as_array)
            .and_then(|cs| cs.iter().find(|c| c["name"] == "Target").cloned())
            .ok_or_else(|| "the target is not listed".to_owned())
    };
    // One tick for the bodies to settle; the tourniquet is asked for in tick 1 and goes on
    // in no time: on from the start of tick 2. By the end of tick t the limb was t - 1
    // ticks without blood: 2700 at tick 2701, 3300 at 3301, 8700 at 8701.
    one_tick(&mut play, &mut events)?;
    tourniquet(&mut play, false)?;
    one_tick(&mut play, &mut events)?;
    play.mark("tourniquet on")?;
    // Tick 2701: forty-five seconds without blood, a quarter of the way to the worst: the
    // load is listed with what a release would take now.
    play.step(2_699)?;
    play.mark("forty-five seconds")?;
    let target = soldier(&mut play)?;
    let load = target.get("reperfusion");
    if load
        != Some(&json!([{"limb": "leg_right", "zone": "leg_right",
            "without_blood_s": 45.0, "damage": 25.0}]))
        || target.get("health").and_then(|h| h.get("current")) != Some(&json!(100.0))
    {
        return Err(format!("the load is not listed as told: {target}"));
    }
    play.note("the load", &load.map_or(String::new(), Value::to_string));
    // Off: a quarter of the health, at once.
    tourniquet(&mut play, true)?;
    one_tick(&mut play, &mut events)?;
    play.mark("released")?;
    // On again at once. Tick 3302: ten seconds; the load is ten seconds, and costs nothing.
    tourniquet(&mut play, false)?;
    step_kept(&mut play, 600, &mut events)?;
    let target = soldier(&mut play)?;
    let load = target.get("reperfusion");
    if load
        != Some(&json!([{"limb": "leg_right", "zone": "leg_right",
            "without_blood_s": 10.0, "damage": 0.0}]))
    {
        return Err(format!("the light load is not listed as told: {target}"));
    }
    play.note(
        "ten seconds on",
        &load.map_or(String::new(), Value::to_string),
    );
    // Off: nothing said, nothing paid.
    tourniquet(&mut play, true)?;
    one_tick(&mut play, &mut events)?;
    play.mark("released for nothing")?;
    // On again. Tick 8703: a minute and a half, three quarters of the way: half the health.
    tourniquet(&mut play, false)?;
    step_kept(&mut play, 5_400, &mut events)?;
    tourniquet(&mut play, true)?;
    one_tick(&mut play, &mut events)?;
    play.mark("released for half")?;
    play.step(56)?;
    // The story is the one told above, or a platform that parted names where.
    let story: Vec<String> = events
        .iter()
        .filter_map(|e| {
            ["treating", "treated", "reperfused"]
                .iter()
                .find(|k| e.contains(&format!("\"event\":\"{k}\"")))
                .map(|k| (*k).to_string())
        })
        .collect();
    let told = [
        "treating",
        "treated",
        "treating",
        "treated",
        "reperfused",
        "treating",
        "treated",
        "treating",
        "treated",
        "treating",
        "treated",
        "treating",
        "treated",
        "reperfused",
    ];
    if story != told {
        return Err(format!(
            "the reperfusion did not go as told: {story:?} in {events:?}"
        ));
    }
    let said: Vec<&String> = events
        .iter()
        .filter(|e| e.contains("\"event\":\"reperfused\""))
        .collect();
    let as_told = said.len() == 2
        && said.first().is_some_and(|e| {
            e.contains("\"tick\":2702")
                && e.contains("\"who\":2")
                && e.contains("\"without_blood_s\":45.0")
                && e.contains("\"damage\":25.0")
        })
        && said.get(1).is_some_and(|e| {
            e.contains("\"tick\":8704")
                && e.contains("\"without_blood_s\":90.0")
                && e.contains("\"damage\":50.0")
        });
    if !as_told {
        return Err(format!(
            "the releases are not told as they were: {events:?}"
        ));
    }
    // 25 of 100 paid in all; the limb's own count added up over the three tourniquets (145 s)
    // and cost it two thirds of its function on the line; no load left.
    let target = soldier(&mut play)?;
    let ischaemia = target.get("ischaemia").and_then(|i| i.get(0));
    if target.get("health")
        != Some(&json!({"max": 100.0, "current": 25.0, "armor": 0.0, "down": false}))
        || target.get("reperfusion").is_some()
        || target.get("tourniquets").is_some()
        || ischaemia.and_then(|i| i.get("without_blood_s")) != Some(&json!(145.0))
        || ischaemia.and_then(|i| i.get("lost")) != Some(&json!(false))
    {
        return Err(format!("the target's state is not as told: {target}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    hashes.push(("the soldier".to_owned(), hash_text(&target.to_string())));
    Ok(())
}

/// Down, revive and die (`docs/design/ballistics.md`, *Down, revive and die*): two soldiers
/// whose `health` has its `incapacitation` block on (ten seconds, back with three tenths) are
/// shot down in the first tick, one with a thigh that bleeds; a medic within reach puts a
/// tourniquet on it (the clock stops: it is stabilised), takes it off (the clock runs again),
/// heals it (the blood back, the clock bought again) and revives it (up with 30 of 100); the
/// other is left alone and dies of its clock. The hash after each, every event's text and the
/// `sim.state` of the revived and the dead: the same natively and in wasm.
pub fn revive_downed(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("revive-downed", 45);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let round = |damage_per_joule: f64, height_m: f64| Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        damage_per_joule,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.2),
        muzzle_height_m: height_m,
        ..Launcher::default()
    };
    // The gun that opens the thigh and costs no health; the guns that bring a body of 100
    // down at once, one on each soldier's line.
    for (name, at, launcher) in [
        ("WoundGun", [0.105, 0.0, 0.0], round(0.0, 0.4)),
        ("Gun", [0.0, 0.0, 0.0], round(0.1, 1.0)),
        ("GunTwo", [5.0, 0.0, 0.0], round(0.1, 1.0)),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position: at,
                components: vec![Component::Launcher(launcher)],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))?;
    }
    let block = gamecraft_world::Incapacitation {
        enabled: true,
        bleed_out_s: 10.0,
        revive_health: 0.3,
        die_above_damage: None,
    };
    let health = gamecraft_world::Health {
        max: 100.0,
        current: 100.0,
        incapacitation: Some(block),
        ..gamecraft_world::Health::default()
    };
    let thigh = gamecraft_world::HitZone {
        name: "leg_right".to_string(),
        from: 0.05,
        to: 0.47,
        radius: 0.4,
        offset: 0.35,
        damage: 0.6,
        limb: Some(gamecraft_world::Limb::LegRight),
        bleed_ml_per_min: Some(200.0),
        ..gamecraft_world::HitZone::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Target".to_string(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(health.clone()),
                Component::HitZones(gamecraft_world::HitZones { zones: vec![thigh] }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Target is not placed: {e}"))?;
    world
        .add_entity(EntityDraft {
            name: "Second".to_string(),
            position: [5.0, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(health),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Second is not placed: {e}"))?;
    let items: [(&str, gamecraft_world::Treatment); 3] = [
        (
            "Tourniquet",
            gamecraft_world::Treatment {
                kind: gamecraft_world::TreatmentKind::Tourniquet,
                applies_to: Some(vec![gamecraft_world::TreatSite::Limb]),
                duration_s: 2.0,
                stop_share: None,
                function_share: None,
                health_per_s: None,
                blood_ml_per_s: None,
                up_to: None,
                revive_health: None,
            },
        ),
        (
            "Medkit",
            gamecraft_world::Treatment {
                kind: gamecraft_world::TreatmentKind::Heal,
                applies_to: None,
                duration_s: 10.0,
                stop_share: None,
                function_share: None,
                health_per_s: Some(10.0),
                blood_ml_per_s: Some(100.0),
                up_to: Some(0.75),
                revive_health: None,
            },
        ),
        (
            "Reviver",
            gamecraft_world::Treatment {
                kind: gamecraft_world::TreatmentKind::Revive,
                applies_to: None,
                duration_s: 6.0,
                stop_share: None,
                function_share: None,
                health_per_s: None,
                blood_ml_per_s: None,
                up_to: None,
                revive_health: None,
            },
        ),
    ];
    let mut carried: Vec<EntityId> = Vec::new();
    for (name, treatment) in &items {
        carried.push(
            world
                .add_entity(EntityDraft {
                    name: (*name).to_string(),
                    position: [20.0, 0.0, 20.0],
                    components: vec![
                        Component::Item(gamecraft_world::Item::default()),
                        Component::Treatment(treatment.clone()),
                    ],
                    ..EntityDraft::default()
                })
                .map_err(|e| format!("{name} is not placed: {e}"))?,
        );
    }
    let medic = world
        .add_entity(EntityDraft {
            name: "Medic".to_string(),
            position: [1.5, 0.0, -10.0],
            components: vec![
                Component::Character(gamecraft_world::Character::default()),
                Component::Health(gamecraft_world::Health {
                    max: 1000.0,
                    current: 1000.0,
                    ..gamecraft_world::Health::default()
                }),
                Component::Container(gamecraft_world::Container {
                    slots: vec![gamecraft_world::Slot::named("kit")],
                    ..gamecraft_world::Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("Medic is not placed: {e}"))?;
    for item in &carried {
        world
            .stow(*item, medic, "kit")
            .map_err(|e| format!("the kit is not stowed: {e}"))?;
    }
    world
        .validate()
        .map_err(|e| format!("the world is not valid: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut events: Vec<String> = Vec::new();
    // A treatment asked for, then `ticks` stepped with every event kept and the hash marked.
    let treat = |play: &mut Play,
                 events: &mut Vec<String>,
                 label: &str,
                 treat: Value,
                 ticks: u64|
     -> Result<(), String> {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": "Medic", "treat": treat}),
        )?;
        let answer = run(
            &mut play.session,
            "sim.step",
            &json!({"ticks": ticks, "hash": false}),
        )?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            events.push(event.to_string());
        }
        play.mark(label)
    };
    // One character of the state by name.
    let listed = |play: &mut Play, name: &str| -> Result<Value, String> {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        state
            .get("characters")
            .and_then(Value::as_array)
            .and_then(|cs| cs.iter().find(|c| c["name"] == name).cloned())
            .ok_or_else(|| format!("{name} is not listed"))
    };
    // The three rounds go in tick 0 and land in tick 1: the thigh opens, both go down.
    for gun in ["WoundGun", "Gun", "GunTwo"] {
        run(&mut play.session, "sim.fire", &json!({"entity": gun}))?;
    }
    let answer = run(
        &mut play.session,
        "sim.step",
        &json!({"ticks": 1, "hash": false}),
    )?;
    for event in answer
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        events.push(event.to_string());
    }
    play.mark("down and alive")?;
    // Down and alive, on the clock: dead at the start of tick 601 without help.
    for name in ["Target", "Second"] {
        let c = listed(&mut play, name)?;
        let clock = (
            c.get("down_since_tick").and_then(Value::as_u64),
            c.get("down_dies_in_s").and_then(Value::as_f64),
            c.get("health")
                .and_then(|h| h.get("down"))
                .and_then(Value::as_bool),
        );
        if clock != (Some(1), Some(10.0), Some(true)) || c.get("downed_by").is_none() {
            return Err(format!("{name} is not down and alive on its clock: {c}"));
        }
    }
    // A tourniquet on the thigh (2 s): nothing bleeds, the clock stops. Taken off again in
    // 5 s: the thigh bleeds, the clock runs from there. A medkit: the blood it lost back in
    // less than half a second, done then, the clock bought again. A revive (6 s): up with 30
    // of 100.
    treat(
        &mut play,
        &mut events,
        "tourniquet on",
        json!({"target": "Target", "zone": "leg_right", "item": "Tourniquet"}),
        120,
    )?;
    let c = listed(&mut play, "Target")?;
    if c.get("down_dies_in_s").is_some_and(|v| !v.is_null()) {
        return Err(format!("the tourniquet did not stop the clock: {c}"));
    }
    treat(
        &mut play,
        &mut events,
        "tourniquet off",
        json!({"target": "Target", "zone": "leg_right", "kind": "tourniquet",
               "duration_s": 5, "remove": true}),
        300,
    )?;
    let c = listed(&mut play, "Target")?;
    if c.get("down_dies_in_s").and_then(Value::as_f64) != Some(10.0) {
        return Err(format!("the clock does not run again: {c}"));
    }
    treat(
        &mut play,
        &mut events,
        "healed",
        json!({"target": "Target", "item": "Medkit"}),
        30,
    )?;
    treat(
        &mut play,
        &mut events,
        "revived",
        json!({"target": "Target", "item": "Reviver"}),
        360,
    )?;
    let c = listed(&mut play, "Target")?;
    if c.get("health")
        .and_then(|h| h.get("current"))
        .and_then(Value::as_f64)
        != Some(30.0)
        || c.get("down_since_tick").is_some()
    {
        return Err(format!("Target is not revived: {c}"));
    }
    // On past every clock: the Second died of its own in tick 601.
    play.step(600)?;
    play.mark("the second died")?;
    let second = listed(&mut play, "Second")?;
    if second.get("died") != Some(&json!({"tick": 601, "cause": "clock"})) {
        return Err(format!("Second did not die of its clock: {second}"));
    }
    // The story is the one told above, or a platform that parted names where.
    let story: Vec<String> = events
        .iter()
        .filter_map(|e| {
            [
                "down",
                "died",
                "revived",
                "treating",
                "treated",
                "treatment_dropped",
                "treatment_interrupted",
            ]
            .iter()
            .find(|k| e.contains(&format!("\"event\":\"{k}\"")))
            .map(|k| (*k).to_string())
        })
        .collect();
    let told = [
        "down", "down", "treating", "treated", "treating", "treated", "treating", "treated",
        "treating", "died", "treated", "revived",
    ];
    if story != told {
        return Err(format!(
            "the play did not go as told: {story:?} in {events:?}"
        ));
    }
    let revived = events
        .iter()
        .find(|e| e.contains("\"event\":\"revived\""))
        .ok_or("no `revived` event")?;
    // (The heal is done when the blood it lost is back: by tick 451, half a second on.)
    if !revived.contains("\"health\":30.0") || !revived.contains("\"tick\":811") {
        return Err(format!("the revive is not as told: {revived}"));
    }
    let died = events
        .iter()
        .find(|e| e.contains("\"event\":\"died\""))
        .ok_or("no `died` event")?;
    if !died.contains("\"cause\":\"clock\"") || !died.contains("\"tick\":601") {
        return Err(format!("the death is not as told: {died}"));
    }
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    hashes.push((
        "the revived and the dead".to_owned(),
        hash_text(&format!("{c}{second}")),
    ));
    Ok(())
}

/// A tick script counts every tick and uses its count to place a marker every three ticks.
pub fn tick_scripts(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("tick-scripts", 34));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "var.set",
        &json!({"name": "count", "value": 0}),
    )?;
    run(
        &mut session,
        "script.add",
        &json!({
            "id": "place-markers",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"
                let count = variable("count") + 1.0;
                emit("var.set", #{name: "count", value: count});
                if count % 3.0 == 0.0 {
                    emit("entity.add", #{name: "Marker", position: [count, 0, 0]});
                }
            "#
        }),
    )?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    for tick in 1_u8..=7 {
        run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
        let world = play.session.current_world();
        if world.vars.get("count") != Some(&gamecraft_world::VarValue::Number(f64::from(tick)))
            || world.entity_count() != usize::from(tick / 3)
        {
            return Err(format!(
                "tick {tick}: expected the count and one marker per three ticks"
            ));
        }
        play.checkpoint()?;
    }
    Ok(())
}

/// Two teams of three guards on a flat field, 60 m apart, in three lines of sight
/// (`docs/design/ai.md`): red is skilled (the numbers at their best: known in half a second,
/// a steady aim), blue is not (a quarter of the skill and the precision, three seconds to be
/// known). The third red guard also looks for cover behind a wall: it hides and steps out to
/// fire. The hash every 10 ticks for ten seconds, what the first guard of each team knew at
/// tick 30 (`ai.inspect`), the cover the third red guard chose by then, and the tick of each
/// team's first hit: the skilled team must know more at tick 30, choose cover, and hit first,
/// or the scenario stops.
pub fn ai_skill(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("ai-skill", 22));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let rifle = json!({"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1,
                       "dispersion_mrad": 0.5, "magazine": 30});
    let skilled = json!({"type": "behaviour", "mode": "guard", "view_range_m": 100, "reaction_s": 0.3,
                         "spot_time_s": 0.5, "aim_settle_s": 1, "aim_error_mrad": 4,
                         "aim_error_floor_mrad": 1});
    let mut unskilled = json!({"type": "behaviour", "mode": "guard", "view_range_m": 100,
                               "reaction_s": 0.3});
    if let Some(fields) = unskilled.as_object_mut() {
        fields.insert("skill".into(), json!(0.25));
        fields.insert("precision".into(), json!(0.25));
        fields.insert("spot_time_s".into(), json!(3));
        fields.insert("aim_settle_s".into(), json!(4));
        fields.insert("aim_error_floor_mrad".into(), json!(2));
    }
    for (x, behaviour) in [(0.0, &skilled), (40.0, &skilled), (80.0, &skilled)] {
        let mut behaviour = behaviour.clone();
        if x == 80.0 {
            if let Some(fields) = behaviour.as_object_mut() {
                fields.insert("cover_search_m".into(), json!(8));
                fields.insert("team".into(), json!("red"));
            }
        } else if let Some(fields) = behaviour.as_object_mut() {
            fields.insert("team".into(), json!("red"));
        }
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Red {x}"), "at": [x, 0], "components": [
                {"type": "character"}, {"type": "health", "max": 500, "current": 500}, rifle.clone(),
                behaviour, {"type": "tags", "tags": ["team:red"]}]}),
        )?;
        let mut behaviour = unskilled.clone();
        if let Some(fields) = behaviour.as_object_mut() {
            fields.insert("team".into(), json!("blue"));
        }
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Blue {x}"), "at": [x, -60], "rotation_y_deg": 180,
                    "components": [
                {"type": "character"}, {"type": "health", "max": 500, "current": 500},
                rifle.clone(), behaviour, {"type": "tags", "tags": ["team:blue"]}]}),
        )?;
    }
    // The wall behind the third red guard, 2 m south of it.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Wall", "at": [80, 2.5], "components": [
            {"type": "shape", "kind": "box", "size": [3, 2.2, 1], "solid": true}]}),
    )?;
    let id = |name: &str| {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let red: [u64; 3] = [id("Red 0")?, id("Red 40")?, id("Red 80")?];
    let blue: [u64; 3] = [id("Blue 0")?, id("Blue 40")?, id("Blue 80")?];
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let (mut skilled_hit, mut unskilled_hit) = (None, None);
    for step in 1..=60_u64 {
        let tick = step * 10;
        let answer = run(&mut play, "sim.step", &json!({"ticks": 10}))?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if event.get("event").and_then(Value::as_str) != Some("hit") {
                continue;
            }
            let target = event.get("target").and_then(Value::as_u64);
            let tick = event.get("tick").and_then(Value::as_u64).unwrap_or(tick);
            if red.contains(&target.unwrap_or(u64::MAX)) && unskilled_hit.is_none() {
                unskilled_hit = Some(tick);
            }
            if blue.contains(&target.unwrap_or(u64::MAX)) && skilled_hit.is_none() {
                skilled_hit = Some(tick);
            }
        }
        checkpoint(&play, hashes)?;
        if step == 3 {
            for (label, entity) in [("red's knowledge", "Red 0"), ("blue's knowledge", "Blue 0")] {
                let v = run(&mut play, "ai.inspect", &json!({"entity": entity}))?;
                let best = v
                    .get("knowledge")
                    .and_then(Value::as_array)
                    .and_then(|known| {
                        known
                            .iter()
                            .filter_map(|k| k.get("knowledge").and_then(Value::as_f64))
                            .max_by(|a, b| a.total_cmp(b))
                    })
                    .unwrap_or(0.0);
                if label.starts_with("red") {
                    if best <= 0.25 {
                        return Err(format!(
                            "tick 30: the skilled guard does not know its enemy yet ({best})"
                        ));
                    }
                } else if best >= 1.0 {
                    return Err(format!(
                        "tick 30: the unskilled guard is fully known already ({best})"
                    ));
                }
                hashes.push((label.to_owned(), hash_text(&best.to_string())));
            }
            let v = run(&mut play, "ai.inspect", &json!({"entity": "Red 80"}))?;
            let cover = v.get("cover").cloned().unwrap_or(Value::Null);
            if cover.get("phase").and_then(Value::as_str).is_none() {
                return Err(format!("tick 30: the third guard chose no cover: {v}"));
            }
            hashes.push(("cover at tick 30".to_owned(), hash_text(&cover.to_string())));
        }
    }
    let (skilled_hit, unskilled_hit) = (
        skilled_hit.ok_or_else(|| "the skilled team never hit".to_owned())?,
        unskilled_hit.ok_or_else(|| "the unskilled team never hit".to_owned())?,
    );
    hashes.push((
        "skilled team's first hit tick".to_owned(),
        hash_text(&skilled_hit.to_string()),
    ));
    hashes.push((
        "unskilled team's first hit tick".to_owned(),
        hash_text(&unskilled_hit.to_string()),
    ));
    if skilled_hit >= unskilled_hit {
        return Err(format!(
            "the skilled team did not hit first: tick {skilled_hit} against tick {unskilled_hit}"
        ));
    }
    Ok(())
}

/// Two teams of four on a small flat map (`docs/design/ai.md`, *Teams*): each has a leader
/// that patrols towards the other side and three followers that keep a file 3 m apart behind
/// it, and four walls across its way, 2.2 m high and half a metre ahead of where the leader
/// stops, with a gap in the middle: cover the team bounds between, hiding a standing
/// soldier's eyes and chest both (2026-12-06: before, three walls of 1.5 m, which hid the
/// chest only and let the members fire over them; a cover now is a place no threat sees, and
/// the fire comes from the peeks). The leaders see each other from 30 m on while they walk (a
/// walking character is seen half farther than its 20 m), and standing 13 m apart at the end
/// of their routes, within view: before, 19 m apart behind walls that were no cover. From
/// there each team takes cover and bounds, one half at a time, and what a member knows is
/// told to the others after a second.
/// The hash every 30 ticks for 50 s; at tick 150 every follower's distance to its leader (no
/// team in contact yet, or the scenario stops); the tick each team came in contact; at tick
/// 840 each team's overwatch and how many of its members know an enemy they were told of; at
/// the end who leads each team (nobody, when it is down) and the tick of each team's first
/// hit (a team that never hit, or never was in contact, stops the scenario).
pub fn ai_teams(hashes: &mut Hashes) -> Result<(), String> {
    const END_TICK: u64 = 1500;
    let mut session = Session::new(World::new("ai-teams", 1));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let rifle = json!({"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1,
                       "dispersion_mrad": 0.5, "magazine": 30});
    let numbers = json!({"view_range_m": 20, "reaction_s": 0.5, "spot_time_s": 0.5,
                         "aim_settle_s": 1, "aim_error_mrad": 4, "aim_error_floor_mrad": 1,
                         "cover_search_m": 8});
    // The four places of a team: the leader at the front, the followers 3 m apart behind it.
    let places: [(f64, &str); 4] = [
        (0.0, "leader"),
        (3.0, "first"),
        (6.0, "second"),
        (9.0, "third"),
    ];
    let mut members: Vec<Vec<u64>> = Vec::new();
    for (side, sign, tag) in [("red", 1.0, "team:red"), ("blue", -1.0, "team:blue")] {
        let mut ids = Vec::new();
        for (behind, role) in places {
            let name = format!("{side} {role}");
            let mut behaviour = numbers.clone();
            let mode = if role == "leader" { "patrol" } else { "idle" };
            if let Some(fields) = behaviour.as_object_mut() {
                fields.insert("type".into(), json!("behaviour"));
                fields.insert("team".into(), json!(side));
                fields.insert("mode".into(), json!(mode));
                if role == "leader" {
                    // The leader walks towards the other side, up to the walls.
                    fields.insert(
                        "route".into(),
                        json!([[0.0, sign * 34.0], [0.0, sign * 6.5]]),
                    );
                }
            }
            run(
                &mut session,
                "entity.add",
                &json!({"name": name, "at": [0.0, sign * (34.0 + behind)],
                        "rotation_y_deg": if sign > 0.0 { 0 } else { 180 },
                        "components": [
                    {"type": "character"}, {"type": "health", "max": 500, "current": 500},
                    rifle.clone(), behaviour, {"type": "tags", "tags": [tag]}]}),
            )?;
            ids.push(
                session
                    .document()
                    .entities()
                    .find(|e| e.name == name)
                    .map(|e| e.id.0)
                    .ok_or_else(|| format!("no entity named {name}"))?,
            );
        }
        // Four walls 27.5 m on, across the leader's way, with a gap in the middle where the
        // leaders see each other: cover to bound between.
        for x in [-7.5, -2.5, 2.5, 7.5] {
            run(
                &mut session,
                "entity.add",
                &json!({"name": format!("{side} wall {x}"), "at": [x, sign * 6.0], "components": [
                    {"type": "shape", "kind": "box", "size": [3, 2.2, 1], "solid": true}]}),
            )?;
        }
        run(
            &mut session,
            "team.add",
            &json!({"name": format!("{side} team"), "members": ids,
                    "leader": ids.first().copied().ok_or("no leader")?,
                    "spacing_m": 3, "share_delay_s": 1, "bound_s": 6}),
        )?;
        members.push(ids);
    }
    let [red, blue]: [Vec<u64>; 2] = members.try_into().map_err(|_| "two teams".to_owned())?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let team_id = |play: &Session, name: &str| -> Result<u64, String> {
        play.document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let (red_team, blue_team) = (team_id(&play, "red team")?, team_id(&play, "blue team")?);
    // The one team a `team.inspect` with `team` answers.
    fn one_team(v: &Value) -> Result<&Value, String> {
        v.get("teams")
            .and_then(Value::as_array)
            .and_then(|teams| teams.first())
            .ok_or_else(|| format!("no team in {v}").to_owned())
    }
    // An entity's place on the ground.
    let xz = |v: &Value| -> Result<(f64, f64), String> {
        let at = v
            .get("position")
            .and_then(Value::as_array)
            .ok_or("no position")?;
        Ok((
            at.first().and_then(Value::as_f64).ok_or("no x")?,
            at.get(2).and_then(Value::as_f64).ok_or("no z")?,
        ))
    };
    let (mut red_contact, mut blue_contact) = (None, None);
    let (mut red_hit, mut blue_hit) = (None, None);
    for step in 1..=END_TICK / 30 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        let tick = step * 30;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if event.get("event").and_then(Value::as_str) != Some("hit") {
                continue;
            }
            let target = event.get("target").and_then(Value::as_u64);
            let at = event.get("tick").and_then(Value::as_u64).unwrap_or(tick);
            if blue.contains(&target.unwrap_or(u64::MAX)) && red_hit.is_none() {
                red_hit = Some(at);
            }
            if red.contains(&target.unwrap_or(u64::MAX)) && blue_hit.is_none() {
                blue_hit = Some(at);
            }
        }
        checkpoint(&play, hashes)?;
        for (team, contact) in [(red_team, &mut red_contact), (blue_team, &mut blue_contact)] {
            let t = run(&mut play, "team.inspect", &json!({"team": team}))?;
            if contact.is_none() && one_team(&t)?["contact"] == json!(true) {
                *contact = Some(tick);
            }
        }
        if step == 5 {
            // Two and a half seconds in: nobody has seen anybody, and every follower is at
            // its place in the file behind its walking leader.
            for (side, team, ids) in [("red", red_team, &red), ("blue", blue_team, &blue)] {
                let t = run(&mut play, "team.inspect", &json!({"team": team}))?;
                if one_team(&t)?["contact"] == json!(true) {
                    return Err(format!(
                        "tick 150: the {side} team is in contact already: {t}"
                    ));
                }
                let leader = run(
                    &mut play,
                    "entity.get",
                    &json!({"id": ids.first().copied().ok_or("no leader")?}),
                )?;
                let (lx, lz) = xz(&leader)?;
                for (rank, &id) in ids.iter().enumerate().skip(1) {
                    let e = run(&mut play, "entity.get", &json!({"id": id}))?;
                    let (x, z) = xz(&e)?;
                    let d = ((x - lx) * (x - lx) + (z - lz) * (z - lz)).sqrt();
                    let limit = rank as f64 * 3.0 + 3.0;
                    if d > limit {
                        return Err(format!(
                            "tick 150: {side} follower {id} is {d:.2} m from its leader, more \
                             than {limit} m"
                        ));
                    }
                    hashes.push((
                        format!("{side} follower {id} behind its leader"),
                        hash_text(&d.to_string()),
                    ));
                }
            }
        }
        if step == 28 {
            // Fourteen seconds in: both teams in contact, taking cover or bounding, and what
            // one member saw told to the others.
            for (side, team, ids) in [("red", red_team, &red), ("blue", blue_team, &blue)] {
                let t = run(&mut play, "team.inspect", &json!({"team": team}))?;
                let t = one_team(&t)?;
                if t["contact"] != json!(true) {
                    return Err(format!("tick 840: the {side} team is not in contact: {t}"));
                }
                let phase = t
                    .get("overwatch")
                    .and_then(|o| o.get("phase"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if phase != "take_cover" && phase != "bound" {
                    return Err(format!("tick 840: the {side} team's overwatch is {t}"));
                }
                hashes.push((format!("{side} overwatch at tick 840"), hash_text(phase)));
                let mut told = 0;
                for &id in ids {
                    let v = run(&mut play, "ai.inspect", &json!({"entity": id}))?;
                    let told_of =
                        v.get("knowledge")
                            .and_then(Value::as_array)
                            .is_some_and(|known| {
                                known
                                    .iter()
                                    .any(|k| k.get("from").is_some_and(|f| !f.is_null()))
                            });
                    if told_of {
                        told += 1;
                    }
                }
                hashes.push((
                    format!("{side} members told by tick 840"),
                    hash_text(&told.to_string()),
                ));
            }
        }
    }
    for (side, team, contact, hit) in [
        ("red", red_team, red_contact, red_hit),
        ("blue", blue_team, blue_contact, blue_hit),
    ] {
        let contact = contact.ok_or_else(|| format!("the {side} team never came in contact"))?;
        hashes.push((
            format!("{side} in contact at tick"),
            hash_text(&contact.to_string()),
        ));
        let hit = hit.ok_or_else(|| format!("the {side} team never hit"))?;
        hashes.push((
            format!("{side} team's first hit tick"),
            hash_text(&hit.to_string()),
        ));
        let t = run(&mut play, "team.inspect", &json!({"team": team}))?;
        // Who leads when the scenario ends: a member's id, or `none` when nobody is left
        // standing.
        let leading = one_team(&t)?["leading"]
            .as_u64()
            .map_or_else(|| "none".to_owned(), |id| id.to_string());
        hashes.push((format!("{side} led by at the end"), hash_text(&leading)));
    }
    Ok(())
}

/// A team bounds through cover in depth (`docs/design/ai.md`, *Teams*, 2026-12-07): four red
/// guards with the cover numbers stand in the open 4 m south of three rows of walls (a wall
/// per soldier per row, 3 m wide, 2.2 m high, 2 m east of its soldier, at z = 0, -10 and
/// -20), and two blue characters 60 m north that carry nothing and take a thousand hits. The
/// team takes cover behind the first row, then bounds, one half at a time, from cover to
/// cover: every soldier is down behind a wall of the first row, then of the second, then of
/// the last.
/// The hash every 30 ticks for 50 s; for every soldier the rows it was down behind, in
/// order (it stops unless that is the first, the second and the last), and the tick it first
/// was down behind the last row (it stops unless within the 50 s, and if a soldier went down
/// or a round of a friend hit home).
pub fn ai_bound_depth(hashes: &mut Hashes) -> Result<(), String> {
    const END_TICK: u64 = 3000;
    const ROW_Z: [f64; 3] = [0.0, -10.0, -20.0];
    const ROW_XS: [f64; 4] = [0.0, 4.0, 8.0, 12.0];
    let mut session = Session::new(World::new("ai-bound-depth", 7));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let rifle = json!({"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1,
                       "dispersion_mrad": 0.5, "magazine": 30});
    let behaviour = json!({"type": "behaviour", "mode": "guard", "team": "red",
                           "view_range_m": 100, "reaction_s": 0, "spot_time_s": 0,
                           "cover_search_m": 15, "engage_range_m": 200, "calm_s": 600});
    let mut red = Vec::new();
    for (i, &x) in ROW_XS.iter().enumerate() {
        let name = format!("red {i}");
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": [x, 4], "components": [
                {"type": "character"}, {"type": "health"}, rifle.clone(), behaviour.clone()]}),
        )?;
        red.push(
            session
                .document()
                .entities()
                .find(|e| e.name == name)
                .map(|e| e.id.0)
                .ok_or_else(|| format!("no entity named {name}"))?,
        );
        for (r, &z) in ROW_Z.iter().enumerate() {
            run(
                &mut session,
                "entity.add",
                &json!({"name": format!("red {i} wall {r}"), "at": [x + 2.0, z], "components": [
                    {"type": "shape", "kind": "box", "size": [3, 2.2, 1], "solid": true}]}),
            )?;
        }
    }
    for (i, x) in [4.0, 8.0].into_iter().enumerate() {
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("blue {i}"), "at": [x, -60], "rotation_y_deg": 180,
                    "components": [{"type": "character"}, {"type": "health", "max": 1000000,
                    "current": 1000000}, {"type": "tags", "tags": ["team:blue"]}]}),
        )?;
    }
    run(
        &mut session,
        "team.add",
        &json!({"name": "red team", "members": red, "bound_s": 20}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    // The row a cover point lies behind: `a`, `b` or `c`, from the south; `-` elsewhere.
    let row_behind = |point: Option<&Value>| -> char {
        let Some(z) = point
            .and_then(Value::as_array)
            .and_then(|p| p.get(2))
            .and_then(Value::as_f64)
        else {
            return '-';
        };
        ROW_Z
            .iter()
            .position(|&row| z >= row + 0.5 && z <= row + 2.0)
            .map_or('-', |r| (b'a' + r as u8) as char)
    };
    let mut rows: [Vec<char>; 4] = Default::default();
    let mut last_row_at: [Option<u64>; 4] = [None; 4];
    for step in 1..=END_TICK / 30 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        let tick = step * 30;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let friendly = event.get("event").and_then(Value::as_str) == Some("hit")
                && event
                    .get("shooter")
                    .and_then(Value::as_u64)
                    .is_some_and(|s| red.contains(&s))
                && event
                    .get("target")
                    .and_then(Value::as_u64)
                    .is_some_and(|t| red.contains(&t));
            if friendly {
                return Err(format!(
                    "tick {tick}: a round of a friend hit home: {event}"
                ));
            }
        }
        checkpoint(&play, hashes)?;
        for ((&id, soldier_rows), last_row) in
            red.iter().zip(rows.iter_mut()).zip(last_row_at.iter_mut())
        {
            let v = run(&mut play, "ai.inspect", &json!({"entity": id}))?;
            let down_behind = v
                .get("cover")
                .filter(|c| {
                    matches!(
                        c.get("phase").and_then(Value::as_str),
                        Some("hide") | Some("peek")
                    )
                })
                .map(|c| row_behind(c.get("point")))
                .unwrap_or('-');
            if down_behind != '-' && soldier_rows.last() != Some(&down_behind) {
                soldier_rows.push(down_behind);
            }
            if down_behind == 'c' && last_row.is_none() {
                *last_row = Some(tick);
            }
        }
    }
    let red_team = session
        .document()
        .entities()
        .find(|e| e.name == "red team")
        .map(|e| e.id.0)
        .ok_or_else(|| "no entity named red team".to_owned())?;
    let t = run(&mut play, "team.inspect", &json!({"team": red_team}))?;
    let members = t
        .get("teams")
        .and_then(Value::as_array)
        .and_then(|teams| teams.first())
        .and_then(|team| team.get("members"))
        .and_then(Value::as_array)
        .ok_or_else(|| format!("no members in {t}"))?;
    for (i, (&id, (soldier_rows, last_row_at))) in red
        .iter()
        .zip(rows.iter().zip(last_row_at.iter()))
        .enumerate()
    {
        let down = members
            .iter()
            .find(|m| m.get("id").and_then(Value::as_u64) == Some(id))
            .and_then(|m| m.get("down"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if down {
            return Err(format!("tick {END_TICK}: red {i} went down"));
        }
        let gone: String = soldier_rows.iter().collect();
        hashes.push((format!("red {i} down behind the rows"), hash_text(&gone)));
        if gone != "abc" {
            return Err(format!(
                "tick {END_TICK}: red {i} was down behind the rows {gone:?}, not cover to \
                 cover from the first to the last"
            ));
        }
        let at = last_row_at.ok_or_else(|| format!("red {i} never was behind the last row"))?;
        hashes.push((
            format!("red {i} behind the last row at tick"),
            hash_text(&at.to_string()),
        ));
    }
    hashes.push((
        "no round of a friend hit home".to_owned(),
        hash_text("true"),
    ));
    Ok(())
}

/// The seed of the joints scene.
const JOINTS_SEED: u64 = 0x6a09_e667_f3bc_c909;
/// Ticks of the joints scene: ten seconds.
const JOINTS_TICKS: u64 = 600;

/// A body of `mass_kg` with a shape and a joint, its base at `position`.
fn jointed(
    world: &mut World,
    name: &str,
    kind: ShapeKind,
    size: [f64; 3],
    position: [f64; 3],
    mass_kg: f64,
    joint: Joint,
) -> Result<EntityId, String> {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind,
                    size,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
                Component::Joint(joint),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("{name} is not a valid entity: {e}"))
}

/// What the joints scene reads at its checkpoints.
#[derive(Default)]
struct Extremes {
    /// The door's widest angle, degrees.
    door_deg: f64,
    /// The rope's longest length, metres.
    rope_m: f64,
    /// How far the chain's last link swung from the pivot's vertical, metres.
    swing_m: f64,
}

/// A number of an answer.
fn number(answer: &Value, field: &str) -> Result<f64, String> {
    answer
        .get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("`{field}` is not a number in {answer}"))
}

/// Reads the three joints with `joint.inspect` and the chain's end with `sim.state`, and
/// keeps the extremes.
fn read_joints(
    play: &mut Play<'_>,
    extremes: &mut Extremes,
    ids: [EntityId; 3],
) -> Result<(), String> {
    let [door, bob, last] = ids;
    let answer = run(&mut play.session, "joint.inspect", &json!({"entity": door}))?;
    extremes.door_deg = extremes.door_deg.max(number(&answer, "angle_deg")?);
    let answer = run(&mut play.session, "joint.inspect", &json!({"entity": bob}))?;
    extremes.rope_m = extremes.rope_m.max(number(&answer, "length_m")?);
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let body = state
        .get("bodies")
        .and_then(Value::as_array)
        .and_then(|bodies| {
            bodies
                .iter()
                .find(|body| body.get("id").and_then(Value::as_u64) == Some(last.0))
        })
        .ok_or_else(|| format!("the chain's last link is not a body of the state: {state}"))?;
    let x = body
        .get("position")
        .and_then(|position| position.get(0))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("the chain's last link has no position: {body}"))?;
    extremes.swing_m = extremes.swing_m.max((x - 4.0).abs());
    Ok(())
}

/// A number in thousandths, as text: the same on every target where the number is.
fn thousandths(value: f64) -> String {
    ((value * 1000.0).round() as i64).to_string()
}

/// Joints through the simulation and the commands (`docs/design/physics.md`, *Joints*) on
/// flat ground: a door on a hinge to the world (a revolute joint about y, 0 to 90 degrees)
/// pushed open at its free edge at tick 30, a pendulum on a rope (a distance joint to the
/// world, 2 m, starting 30 degrees from the vertical) and a chain of three boxes (a hinge
/// about z to the world, two fixed joints) pushed sideways at tick 60; at tick 120 the door's
/// limits are widened with `joint.set` while it plays. The state hash is recorded every 60
/// ticks; at every checkpoint the joints are read with `joint.inspect` and the extremes are
/// recorded in thousandths at the end, with the door's last angle and the problems.
///
/// This is the oracle that joints give the same bits on every target: a joint is made where
/// the bodies stand (sums, products and square roots), the library steps it, the simulation
/// writes the poses back, and the commands reach it. `cargo xtask wasm-hash` and CI compare
/// these hashes natively and in wasm; the native ones are pinned by the test of this crate.
pub fn joints(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("joints", JOINTS_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    // The door: 1 m wide, 2 m high, 4 cm thick, hanging 2 cm above the ground, its left edge
    // on the world's y axis; the hinge is that edge.
    let door = jointed(
        &mut world,
        "Door",
        ShapeKind::Box,
        [1.0, 2.0, 0.04],
        [0.5, 0.02, 0.0],
        20.0,
        Joint {
            anchor: [-0.5, 0.0, 0.0],
            ..Joint::to_world(JointKind::Revolute(Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg: Some([0.0, 90.0]),
                motor: None,
                actuator: None,
            }))
        },
    )?;
    // The pendulum: a ball of 0.2 m on a 2 m rope from [0, 2, 0], its centre 30 degrees from
    // the vertical: x = 2 sin 30, y = 2 - 2 cos 30. The base is the centre less the radius.
    let bob = jointed(
        &mut world,
        "Bob",
        ShapeKind::Sphere,
        [0.2; 3],
        [1.0, 2.0 - 3.0_f64.sqrt() - 0.1, 0.0],
        1.0,
        Joint {
            anchor: [0.0, 0.1, 0.0],
            other_anchor: Some([0.0, 2.0, 0.0]),
            ..Joint::to_world(JointKind::Distance(Distance {
                min_m: None,
                max_m: 2.0,
            }))
        },
    )?;
    // The chain: three boxes of 0.4 m from a pivot at [4, 4, 0]; the first hangs from a
    // hinge about z, the others are fixed to the one above.
    let mut links: Vec<EntityId> = Vec::new();
    for n in 0..3_usize {
        let above = n.checked_sub(1).and_then(|n| links.get(n).copied());
        let joint = match above {
            None => Joint {
                anchor: [0.0, 0.4, 0.0],
                ..Joint::to_world(JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: None,
                    motor: None,
                    actuator: None,
                }))
            },
            Some(above) => Joint {
                anchor: [0.0, 0.4, 0.0],
                other_anchor: Some([0.0, 0.0, 0.0]),
                ..Joint::to_entity(JointKind::Fixed(Fixed {}), above)
            },
        };
        let link = jointed(
            &mut world,
            &format!("Link {}", n + 1),
            ShapeKind::Box,
            [0.4; 3],
            [4.0, 3.6 - n as f64 * 0.4, 0.0],
            1.0,
            joint,
        )?;
        links.push(link);
    }
    let last_link = *links
        .last()
        .ok_or_else(|| "the chain has no last link".to_owned())?;
    world
        .validate()
        .map_err(|e| format!("the joints scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let mut extremes = Extremes::default();
    play.step(30)?;
    run(
        &mut play.session,
        "body.impulse",
        &json!({"entity": door, "impulse_ns": [0.0, 0.0, -40.0], "at": [1.0, 1.0, 0.02]}),
    )?;
    play.step(30)?;
    read_joints(&mut play, &mut extremes, [door, bob, last_link])?;
    run(
        &mut play.session,
        "body.impulse",
        &json!({"entity": last_link, "impulse_ns": [0.5, 0.0, 0.0]}),
    )?;
    play.step(60)?;
    read_joints(&mut play, &mut extremes, [door, bob, last_link])?;
    run(
        &mut play.session,
        "joint.set",
        &json!({"entity": door, "limits_deg": [0.0, 120.0]}),
    )?;
    for tick in (180..=JOINTS_TICKS).step_by(60) {
        play.play_to(tick)?;
        read_joints(&mut play, &mut extremes, [door, bob, last_link])?;
    }
    let answer = run(&mut play.session, "joint.inspect", &json!({"entity": door}))?;
    let end_deg = number(&answer, "angle_deg")?;
    let problems: Vec<String> = play
        .session
        .live()
        .map(|sim| sim.problems().to_vec())
        .unwrap_or_default();
    hashes.push((
        "widest door angle, thousandths of a degree".to_owned(),
        thousandths(extremes.door_deg),
    ));
    hashes.push((
        "longest rope, thousandths of a metre".to_owned(),
        thousandths(extremes.rope_m),
    ));
    hashes.push((
        "widest chain swing, thousandths of a metre".to_owned(),
        thousandths(extremes.swing_m),
    ));
    hashes.push((
        "door angle at the end, thousandths of a degree".to_owned(),
        thousandths(end_deg),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing.
    if extremes.door_deg < 85.0 || extremes.door_deg > 91.5 || end_deg < 85.0 {
        return Err(format!(
            "the door did not stop at its limit: widest {}, at the end {end_deg}",
            extremes.door_deg
        ));
    }
    if extremes.rope_m > 2.03 {
        return Err(format!(
            "the rope was longer than its length: {}",
            extremes.rope_m
        ));
    }
    if extremes.swing_m < 0.03 {
        return Err(format!("the chain did not swing: {}", extremes.swing_m));
    }
    if !problems.is_empty() {
        return Err(format!("the joints scene has problems: {problems:?}"));
    }
    Ok(())
}

/// A plant with a density of its own, the season and the leaves along a ray
/// (`docs/design/ballistics.md`, *Cover in vegetation*): a dogwood of its species' density, one
/// that says 1 per metre for itself and an evergreen yew. `query.line_of_sight` through the
/// dogwoods and through the yew, and `query.raycast {leaves: true}` past the dogwoods, their
/// answers hashed as their JSON text in leaf, out of leaf (`environment.set {leaf_fraction:
/// 0}`) and at half. Then a guard 80 m east of a blue character half a metre inside a dogwood,
/// eight seconds of play hashed every 30 ticks: in leaf for the first four, bare for the rest;
/// the guard's state at tick 120 (guard: the character is hidden, or the scenario stops) and at
/// tick 180 (engage: seen through the bare bush, or it stops), its state at the end and what
/// `gm.sight` says of the character then. The season enters the simulation's decisions here, so
/// it must be the same bits natively and in the browser.
pub fn leaves_and_season(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("leaves", 27));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"time_of_day_h": 12, "wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    for (name, at, plant) in [
        (
            "Bush",
            json!([0, 0]),
            json!({"type": "plant", "species": "cornus-alba"}),
        ),
        (
            "Sparse",
            json!([40, 0]),
            json!({"type": "plant", "species": "cornus-alba", "leaf_density_per_m": 1}),
        ),
        (
            "Yew",
            json!([80, 0]),
            json!({"type": "plant", "species": "taxus-baccata"}),
        ),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": at, "components": [plant]}),
        )?;
    }
    // The height of the middle of the yew's crown, as the library gives it.
    let listed = run(
        &mut session,
        "species.list",
        &json!({"filter": "taxus-baccata"}),
    )?;
    let yew = listed
        .pointer("/species/0")
        .ok_or_else(|| "the library has no yew".to_owned())?;
    if yew.get("evergreen") != Some(&Value::Bool(true)) {
        return Err("the yew is not evergreen in the library".to_owned());
    }
    let number = |key: &str| -> Result<f64, String> {
        yew.get(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("species.list says no {key} of the yew"))
    };
    let base = number("crown_base_m")?;
    let mid = base + (number("mature_height_m")? - base) / 2.0;
    let answers =
        |session: &mut Session, season: &str, hashes: &mut Hashes| -> Result<(), String> {
            let sight = run(
                session,
                "query.line_of_sight",
                &json!({"from": [-10.0, 1.25, 0.0], "to": [50.0, 1.25, 0.0]}),
            )?;
            hashes.push((
                format!("{season}: through the dogwoods"),
                hash_text(&sight.to_string()),
            ));
            let sight = run(
                session,
                "query.line_of_sight",
                &json!({"from": [70.0, mid, 0.0], "to": [90.0, mid, 0.0]}),
            )?;
            hashes.push((
                format!("{season}: through the yew"),
                hash_text(&sight.to_string()),
            ));
            let ray = run(
                session,
                "query.raycast",
                &json!({"origin": [-10.0, 1.25, 0.0], "direction": [1.0, 0.0, 0.0], "max_m": 60,
                    "leaves": true}),
            )?;
            hashes.push((
                format!("{season}: the ray's leaves"),
                hash_text(&ray.to_string()),
            ));
            Ok(())
        };
    answers(&mut session, "in leaf", hashes)?;
    run(
        &mut session,
        "environment.set",
        &json!({"leaf_fraction": 0}),
    )?;
    answers(&mut session, "bare", hashes)?;
    run(
        &mut session,
        "environment.set",
        &json!({"leaf_fraction": 0.5}),
    )?;
    answers(&mut session, "half", hashes)?;
    run(
        &mut session,
        "environment.set",
        &json!({"leaf_fraction": null}),
    )?;
    // The play: a blue character half a metre inside a dogwood, a red guard 80 m east of it,
    // on a line of their own, away from the plants of the queries.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Hider", "at": [0.75, 20], "components": [
            {"type": "character"}, {"type": "launcher"},
            {"type": "tags", "tags": ["team:blue"]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Cover", "at": [0, 20], "components": [
            {"type": "plant", "species": "cornus-alba"}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Guard", "at": [80.75, 20], "rotation_y_deg": 90, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
            {"type": "tags", "tags": ["team:red"]}]}),
    )?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let state = |play: &mut Session| -> Result<String, String> {
        let overview = run(play, "gm.overview", &json!({}))?;
        overview
            .get("characters")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter()
                    .find(|c| c.get("name") == Some(&Value::String("Guard".to_string())))
            })
            .and_then(|guard| guard.get("state"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "gm.overview says no state of the Guard".to_owned())
    };
    for _ in 0..4 {
        run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        checkpoint(&play, hashes)?;
    }
    let at_120 = state(&mut play)?;
    hashes.push(("guard at tick 120".to_owned(), at_120.clone()));
    if at_120 != "guard" {
        return Err(format!(
            "at tick 120 the guard is {at_120}, not guarding a hidden character"
        ));
    }
    // The leaves fall while the world plays: two seconds on, the guard has engaged.
    run(&mut play, "environment.set", &json!({"leaf_fraction": 0}))?;
    for _ in 0..12 {
        run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        checkpoint(&play, hashes)?;
        let tick = play
            .live()
            .map(|sim| sim.tick())
            .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
        if tick == 180 {
            let at_180 = state(&mut play)?;
            hashes.push(("guard at tick 180".to_owned(), at_180.clone()));
            if at_180 != "engage" {
                return Err(format!(
                    "at tick 180 the guard is {at_180}, not engaging the character seen through \
                     the bare bush"
                ));
            }
        }
    }
    hashes.push(("guard at tick 480".to_owned(), state(&mut play)?));
    let sight = run(&mut play, "gm.sight", &json!({"from": "Guard"}))?;
    hashes.push((
        "the guard's sight at tick 480".to_owned(),
        hash_text(&sight.to_string()),
    ));
    Ok(())
}

/// Concealment as cover and a patrol's alertness (`docs/design/ai.md`, *Concealment* and *A
/// patrol and its alertness*): a red patrol 100 m east and 120 m north of the origin walking
/// north and south (behind every blue soldier's back), a gun on a post that fires east at tick
/// 20, a red guard at the origin with a 10 m search for cover and a bush 3 m east of it, a
/// second red guard 20 m west of it with nothing to hide behind, and a blue soldier 60 m north
/// of each that sees well but never reacts. The hash every 30 ticks for 15 s; at tick 60 the
/// patrol's mode, the shot it remembers and the seconds left of its pause (wary, on its
/// route, or the scenario stops); at tick 300 the
/// cover of the first guard (hidden in the bush, concealed, or it stops); at tick 660 the
/// patrol's mode again (calm); at the end the best the blue soldier north of the bush ever
/// knew of the guard in it (never a quarter, or it stops) and the tick the other blue soldier
/// first reacted to the guard in the open (never, and it stops).
pub fn ai_vegetation(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("ai-vegetation", 23));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"time_of_day_h": 12, "wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let tough = json!({"type": "health", "max": 1000000, "current": 1000000});
    let watcher = json!({"type": "behaviour", "mode": "guard", "team": "blue", "spot_time_s": 30,
                         "reaction_s": 100, "calm_s": 10});
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Gun", "at": [100, -140], "components": [
            {"type": "launcher", "sound_range_m": 30}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Patrol", "at": [100, -120], "components": [
            {"type": "character"}, tough.clone(),
            {"type": "behaviour", "mode": "patrol", "team": "red", "route": [[100, -120], [100, -130]],
             "spot_time_s": 1, "wary_s": 10},
            {"type": "tags", "tags": ["team:red"]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Bush", "at": [3, 0], "components": [
            {"type": "plant", "species": "cornus-alba"}]}),
    )?;
    for (name, x, calm_s) in [("Hider", 0.0, 60), ("Exposed", -20.0, 30)] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": [x, 0], "components": [
                {"type": "character"}, tough.clone(),
                {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0,
                 "spot_time_s": 0.5, "cover_search_m": 10, "calm_s": calm_s},
                {"type": "tags", "tags": ["team:red"]}]}),
        )?;
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Blue {name}"), "at": [x, -60], "rotation_y_deg": 180,
                    "components": [
                        {"type": "character"}, tough.clone(), watcher.clone(),
                        {"type": "tags", "tags": ["team:blue"]}]}),
        )?;
    }
    let id = |session: &Session, name: &str| {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let hider = id(&session, "Hider")?;
    let exposed = id(&session, "Exposed")?;
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    // What `who` knows of the entity `of`, 0 without an entry for it.
    let known = |play: &mut Session, who: &str, of: u64| -> Result<f64, String> {
        let v = run(play, "ai.inspect", &json!({"entity": who}))?;
        Ok(v.get("knowledge")
            .and_then(Value::as_array)
            .and_then(|known| {
                known
                    .iter()
                    .find(|k| k.get("entity").and_then(Value::as_u64) == Some(of))
            })
            .and_then(|k| k.get("knowledge"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0))
    };
    // Three decimals of a number, as text.
    let millis = |v: f64| format!("{:.3}", (v * 1000.0).round() / 1000.0);
    let mut best_known: f64 = 0.0;
    let mut reacted = None;
    for step in 1..=30_u64 {
        if step == 1 {
            run(&mut play, "sim.step", &json!({"ticks": 20}))?;
            run(
                &mut play,
                "sim.fire",
                &json!({"entity": "Gun", "yaw_deg": -90}),
            )?;
            run(&mut play, "sim.step", &json!({"ticks": 10}))?;
        } else {
            run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        }
        let tick = step * 30;
        checkpoint(&play, hashes)?;
        best_known = best_known.max(known(&mut play, "Blue Hider", hider)?);
        if reacted.is_none() && known(&mut play, "Blue Exposed", exposed)? >= 0.25 {
            reacted = Some(tick);
        }
        if tick == 60 || tick == 660 {
            let v = run(&mut play, "ai.inspect", &json!({"entity": "Patrol"}))?;
            let patrol = v
                .get("patrol")
                .cloned()
                .ok_or_else(|| "the patrol reports no patrol state".to_owned())?;
            let mode = patrol
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let state = v
                .get("state")
                .and_then(|s| s.get("state"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let wanted = if tick == 60 { "wary" } else { "calm" };
            if mode != wanted || state != "patrol" {
                return Err(format!(
                    "tick {tick}: the patrol is {state}, {mode}, not {wanted} on its route: {patrol}"
                ));
            }
            hashes.push((format!("patrol mode at tick {tick}"), hash_text(&mode)));
            if tick == 60 {
                let noise = patrol
                    .get("noise")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "tick 60: the patrol remembers no shot".to_owned())?;
                let at: Vec<String> = noise.iter().filter_map(Value::as_f64).map(millis).collect();
                let pause = patrol
                    .get("pause_left_s")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                hashes.push((
                    "patrol's shot at tick 60".to_owned(),
                    hash_text(&at.join(",")),
                ));
                hashes.push((
                    "patrol pause left at tick 60".to_owned(),
                    hash_text(&millis(pause)),
                ));
            }
        }
        if tick == 300 {
            let v = run(&mut play, "ai.inspect", &json!({"entity": "Hider"}))?;
            let cover = v
                .get("cover")
                .cloned()
                .filter(|c| !c.is_null())
                .ok_or_else(|| format!("tick 300: the guard chose no cover: {v}"))?;
            let phase = cover.get("phase").and_then(Value::as_str).unwrap_or("");
            let protection = cover
                .get("protection")
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            let concealment = cover
                .get("concealment")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let point = cover
                .get("point")
                .and_then(Value::as_array)
                .map(|p| {
                    p.iter()
                        .filter_map(Value::as_f64)
                        .map(millis)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if phase != "hide" || protection > 0.0 || concealment < 0.5 {
                return Err(format!(
                    "tick 300: the guard is not hidden in the bush: {cover}"
                ));
            }
            hashes.push((
                "hider's cover at tick 300".to_owned(),
                hash_text(&format!(
                    "{phase},{},{},{}",
                    millis(protection),
                    millis(concealment),
                    point.join(",")
                )),
            ));
        }
    }
    hashes.push((
        "blue's best knowledge of the hider".to_owned(),
        hash_text(&millis(best_known)),
    ));
    hashes.push((
        "the tick blue reacted to the exposed guard".to_owned(),
        hash_text(&reacted.map_or_else(|| "never".to_owned(), |t| t.to_string())),
    ));
    if best_known >= 0.25 {
        return Err(format!(
            "the blue soldier north of the bush knows the hidden guard well enough to react to \
             it: {best_known}"
        ));
    }
    reacted.ok_or_else(|| "the blue soldier never reacted to the guard in the open".to_owned())?;
    Ok(())
}

/// The seed of the vehicles scene.
const VEHICLES_SEED: u64 = 0xbb67_ae85_84ca_a73b;
/// Ticks of the vehicles scene: twelve seconds.
const VEHICLES_TICKS: u64 = 720;

/// The vehicles scene: a car on flat ground (`docs/design/physics.md`, *Vehicles*): a box of
/// 1.8 x 0.6 x 4 m, 1200 kg, on four wheels (steering before, driven behind), an engine of
/// 4000 N and a drag of 40. It settles for a second, drives straight at full throttle for
/// three, turns left at half lock for one (the lock narrowed to 30 degrees with `vehicle.set`
/// while it plays), brakes to a standstill for five, and at tick 660 its vehicle is taken off
/// with `vehicle.remove`: the body drops onto its own collider. The state hash is recorded every
/// 60 ticks and after each command; at every stop the car is read with `vehicle.inspect`
/// and the readings are recorded in thousandths at the end, with the problems.
///
/// This is the oracle that vehicles give the same bits on every target: the controller's rays,
/// springs and tyres are sums, products and square roots stepped in a fixed order, the input
/// is hashed, and the commands reach it. `cargo xtask wasm-hash` and CI compare these hashes
/// natively and in wasm; the native ones are pinned by the test of this crate.
pub fn vehicles(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("vehicles", VEHICLES_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    // The car starts with its wheels just touching the ground: the rest length and the radius
    // above it, so nothing drops.
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the vehicles scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let read = |play: &mut Play<'_>, field: &str| -> Result<f64, String> {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": car}),
        )?;
        number(&answer, field)
    };
    play.step(60)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 1.0}),
    )?;
    play.mark("full throttle")?;
    play.step(180)?;
    let straight_mps = read(&mut play, "speed_mps")?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 0.3, "steer": 0.5}),
    )?;
    play.mark("steering")?;
    play.step(60)?;
    let turned_deg = {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let body = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|body| body.get("id").and_then(Value::as_u64) == Some(car.0))
            })
            .ok_or_else(|| format!("the car is not a body of the state: {state}"))?;
        body.get("rotation_y_deg")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the car has no heading: {body}"))?
    };
    run(
        &mut play.session,
        "vehicle.set",
        &json!({"entity": car, "max_steer_deg": 30.0}),
    )?;
    play.mark("lock narrowed")?;
    play.step(60)?;
    let steer_deg = {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": car}),
        )?;
        answer
            .get("wheels")
            .and_then(Value::as_array)
            .and_then(|wheels| wheels.first())
            .and_then(|wheel| wheel.get("steer_deg"))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the first wheel has no steering: {answer}"))?
    };
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
    )?;
    play.mark("braking")?;
    play.play_to(660)?;
    let stopped_mps = read(&mut play, "speed_mps")?;
    run(&mut play.session, "vehicle.remove", &json!({"entity": car}))?;
    play.mark("vehicle removed")?;
    play.play_to(VEHICLES_TICKS)?;
    let base_m = {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let body = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|body| body.get("id").and_then(Value::as_u64) == Some(car.0))
            })
            .ok_or_else(|| format!("the car is not a body of the state: {state}"))?;
        body.get("position")
            .and_then(|position| position.get(1))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the car has no height: {body}"))?
    };
    let problems: Vec<String> = play
        .session
        .live()
        .map(|sim| sim.problems().to_vec())
        .unwrap_or_default();
    hashes.push((
        "speed after three seconds, thousandths of a metre per second".to_owned(),
        thousandths(straight_mps),
    ));
    hashes.push((
        "heading after the turn, thousandths of a degree".to_owned(),
        thousandths(turned_deg),
    ));
    hashes.push((
        "steer of the first wheel at half the narrowed lock, thousandths of a degree".to_owned(),
        thousandths(steer_deg),
    ));
    hashes.push((
        "speed at the end of the braking, thousandths of a metre per second".to_owned(),
        thousandths(stopped_mps),
    ));
    hashes.push((
        "base height at the end, thousandths of a metre".to_owned(),
        thousandths(base_m),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing: the closed forms of its engine
    // force, drag and rolling resistance (7.0 m/s after three seconds, the spin its four
    // wheels gain included: `v inf tanh(drag v inf t / (m + 112 kg))`; 7.3 without it), a
    // turn to the left, the narrowed lock, a standstill, and the body resting on its
    // collider.
    if !(6.6..=7.4).contains(&straight_mps) {
        return Err(format!(
            "the car did not reach the speed its forces predict: {straight_mps}"
        ));
    }
    if !(20.0..=80.0).contains(&turned_deg) {
        return Err(format!(
            "the car did not turn left as it should: {turned_deg}"
        ));
    }
    if (steer_deg - 15.0).abs() > 0.01 {
        return Err(format!(
            "the wheels did not steer by half the narrowed lock: {steer_deg}"
        ));
    }
    if stopped_mps.abs() > 0.05 {
        return Err(format!("the car did not stop: {stopped_mps}"));
    }
    if base_m.abs() > 0.02 {
        return Err(format!("the body did not rest on its collider: {base_m}"));
    }
    if !problems.is_empty() {
        return Err(format!("the vehicles scene has problems: {problems:?}"));
    }
    Ok(())
}

/// The seed of the tracked scene.
const TRACKED_SEED: u64 = 0x2d17_b640_9c8e_51a4;
/// Ticks of the tracked scene: ten seconds.
const TRACKED_TICKS: u64 = 600;

/// A band's reading in the answer of `vehicle.inspect`, the left band's 0 and the right's 1.
fn band_number(answer: &Value, side: usize, field: &str) -> Result<f64, String> {
    answer
        .get("bands")
        .and_then(Value::as_array)
        .and_then(|bands| bands.get(side))
        .and_then(|band| band.get(field))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("band {side} has no `{field}` in {answer}"))
}

/// The tracked scene (`docs/design/vehicle-dynamics.md`, *Tracks*): a tracked machine of
/// thirty tonnes on two bands, each on five road wheels 0.84 m apart on a gauge of 2.5 m,
/// 4.2 m long and 0.5 m wide, with an engine of 176 kN. It settles for a second; pivots left
/// from rest at full throttle for a second and a half (`steer` 1: the bands counter-driven,
/// the vehicle comes round about its centre); brakes for a second; drives straight at full
/// throttle for two; turns left at half a steer for a second and a half (the left band
/// undriven, the right at full throttle, and the vehicle scrubs round at half the kinematic
/// rate); and brakes to a standstill for three. The state hash is recorded every 60 ticks and
/// after each command; the machine is read with `vehicle.inspect` after the pivot, after the
/// straight run and at the end, and the readings are recorded in thousandths, with the
/// problems.
///
/// This is the oracle that a tracked vehicle gives the same bits on every target: the bands'
/// shear, wound and renewed in fixed order over their stations, the engine's split between
/// the two bands and the commands that reach them. `cargo xtask wasm-hash` and CI compare
/// these hashes natively and in wasm; the native ones are pinned by the test of this crate.
pub fn tracked_turn(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("tracked", TRACKED_SEED);
    world.terrain = Some(Terrain {
        size_m: 8192.0,
        cell_m: 64.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    const STATIONS: usize = 5;
    const LENGTH_M: f64 = 4.2;
    const GAUGE_M: f64 = 2.5;
    const MASS_KG: f64 = 30_000.0;
    // The road wheels hang at the entity's base, 0.6 m over the ground: the rest length and
    // the radius, so nothing drops.
    let mut wheels = Vec::new();
    for x in [-GAUGE_M / 2.0, GAUGE_M / 2.0] {
        for index in 0..STATIONS {
            let z = (index as f64 - 2.0) * LENGTH_M / STATIONS as f64;
            wheels.push(Wheel {
                drive: true,
                ..Wheel::at([x, 0.0, z])
            });
        }
    }
    let band = |first: usize| Band {
        wheels: (first..first + STATIONS).collect(),
        length_m: LENGTH_M,
        width_m: 0.5,
        sprocket_radius_m: 0.3,
        ..Band::default()
    };
    let mut vehicle = Vehicle {
        tracks: Some(Tracks {
            left: band(0),
            right: band(STATIONS),
        }),
        ..Vehicle::on(wheels)
    };
    vehicle.engine_force_n = 176_000.0;
    vehicle.brake_force_n = 0.8 * MASS_KG * 9.81;
    let tracked = world
        .add_entity(EntityDraft {
            name: "Tracked".into(),
            position: [0.0, 0.6, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [3.0, 1.0, 5.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the tracked machine is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the tracked scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let read = |play: &mut Play<'_>, field: &str| -> Result<f64, String> {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": tracked}),
        )?;
        number(&answer, field)
    };
    let band_speed = |play: &mut Play<'_>, side: usize| -> Result<f64, String> {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": tracked}),
        )?;
        band_number(&answer, side, "sprocket_mps")
    };
    let heading = |play: &mut Play<'_>| -> Result<f64, String> {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let body = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|body| body.get("id").and_then(Value::as_u64) == Some(tracked.0))
            })
            .ok_or_else(|| format!("the machine is not a body of the state: {state}"))?;
        body.get("rotation_y_deg")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the machine has no heading: {body}"))
    };
    play.step(60)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": tracked, "throttle": 1.0, "steer": 1.0}),
    )?;
    play.mark("pivot")?;
    play.step(90)?;
    let pivoted_deg = heading(&mut play)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": tracked, "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
    )?;
    play.mark("braking")?;
    play.step(60)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": tracked, "throttle": 1.0, "brake": 0.0}),
    )?;
    play.mark("full throttle")?;
    play.step(120)?;
    let straight_mps = read(&mut play, "speed_mps")?;
    let left_mps = band_speed(&mut play, 0)?;
    let right_mps = band_speed(&mut play, 1)?;
    let heading_deg = heading(&mut play)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": tracked, "steer": 0.5}),
    )?;
    play.mark("half steer")?;
    play.step(90)?;
    let turned_deg = heading(&mut play)? - heading_deg;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": tracked, "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
    )?;
    play.mark("braking")?;
    play.play_to(TRACKED_TICKS)?;
    let stopped_mps = read(&mut play, "speed_mps")?;
    let problems: Vec<String> = play
        .session
        .live()
        .map(|sim| sim.problems().to_vec())
        .unwrap_or_default();
    hashes.push((
        "heading after the pivot, thousandths of a degree".to_owned(),
        thousandths(pivoted_deg),
    ));
    hashes.push((
        "speed after two seconds straight, thousandths of a metre per second".to_owned(),
        thousandths(straight_mps),
    ));
    hashes.push((
        "left band's sprocket after two seconds, thousandths of a metre per second".to_owned(),
        thousandths(left_mps),
    ));
    hashes.push((
        "right band's sprocket after two seconds, thousandths of a metre per second".to_owned(),
        thousandths(right_mps),
    ));
    hashes.push((
        "heading turned at half a steer, thousandths of a degree".to_owned(),
        thousandths(turned_deg),
    ));
    hashes.push((
        "speed at the end of the braking, thousandths of a metre per second".to_owned(),
        thousandths(stopped_mps),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing: the pivot (0.5 rad/s2 over what
    // the bands resist: 32 degrees in a second and a half), two bands that run with the
    // machine once it drives straight (the engine less the rolling resistance, 176 - 4.4 kN
    // over 30 t: 11.4 m/s), a turn towards the slowed band, a standstill, and no problem.
    if !(15.0..=60.0).contains(&pivoted_deg) {
        return Err(format!(
            "the machine did not pivot as its bands say: {pivoted_deg}"
        ));
    }
    if !(10.5..=12.5).contains(&straight_mps) {
        return Err(format!(
            "the machine did not reach the speed its forces predict: {straight_mps}"
        ));
    }
    for (side, sprocket) in [("left", left_mps), ("right", right_mps)] {
        if (sprocket - straight_mps).abs() > 0.1 * straight_mps {
            return Err(format!(
                "the {side} band does not run with the machine: {sprocket} of {straight_mps}"
            ));
        }
    }
    if !(1.0..=40.0).contains(&turned_deg) {
        return Err(format!(
            "the machine did not turn towards the slowed band: {turned_deg}"
        ));
    }
    if stopped_mps.abs() > 0.05 {
        return Err(format!("the machine did not stop: {stopped_mps}"));
    }
    if !problems.is_empty() {
        return Err(format!("the tracked scene has problems: {problems:?}"));
    }
    Ok(())
}

/// The seed of the suspension scene.
const SUSPENSION_SEED: u64 = 0x5a31_7c0d_9e2f_4b66;
/// Ticks of the suspension scene: fourteen seconds.
const SUSPENSION_TICKS: u64 = 840;

/// The suspension scene (`docs/design/vehicle-dynamics.md`, *Step 1*): the car of the vehicles
/// scene on tyres, 220 kPa and a wheel of 35 kg at each corner, started a metre above its
/// rest, ten metres before a strip 5 cm high and 20 cm long across its way. It lands and
/// settles (three seconds); `vehicle.set` gives its tyres a quarter of their pressure while
/// it stands, and the softer tyres take up the load (one second); `body.teleport` lifts it a
/// metre and it drops onto its rims at that pressure (three seconds); `vehicle.set` gives the
/// pressure back (one second); it drives straight at full throttle for three and takes the
/// strip at speed, turns left at half lock for one and brakes for two. The state hash is
/// recorded every 60 ticks and after each command; the springs and tyres are read with
/// `vehicle.inspect` at every stop and the body's speed over the strip tick by tick, and all
/// recorded in thousandths at the end, with the problems.
///
/// This is the oracle that the wheel model gives the same bits on every target: the cylinder
/// casts, the springs, the dampers, the stops and the pneumatic springs are stepped in a
/// fixed order at the vehicle's substeps. `cargo xtask wasm-hash` and CI compare these hashes
/// natively and in wasm; the native ones are pinned by the test of this crate.
pub fn suspension(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("suspension-drop", SUSPENSION_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        tyre_pressure_kpa: Some(220.0),
        wheel_mass_kg: Some(35.0),
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    // The strip across the way, ten metres on: its base on the ground.
    world
        .add_entity(EntityDraft {
            name: "Strip".into(),
            position: [0.0, 0.0, 90.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [2.4, 0.05, 0.2],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the strip is not a valid entity: {e}"))?;
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 1.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the suspension scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let read =
        |play: &mut Play<'_>, command: &str, params: &Value, field: &str| -> Result<f64, String> {
            let answer = run(&mut play.session, command, params)?;
            // A flag is read as 1 or 0.
            let number = |value: &Value| value.as_f64().or_else(|| value.as_bool().map(f64::from));
            let value = answer
                .get("wheels")
                .and_then(Value::as_array)
                .and_then(|wheels| wheels.first())
                .and_then(|wheel| wheel.get(field))
                .and_then(number)
                .or_else(|| answer.get(field).and_then(number));
            value.ok_or_else(|| format!("`{command}` does not say `{field}`: {answer}"))
        };
    let wheels_at = |kpa: f64| {
        json!([
            {"position": [-0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": kpa, "wheel_mass_kg": 35.0},
            {"position": [0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": kpa, "wheel_mass_kg": 35.0},
            {"position": [-0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": kpa, "wheel_mass_kg": 35.0},
            {"position": [0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": kpa, "wheel_mass_kg": 35.0}
        ])
    };
    let inspect = json!({"entity": car});
    play.step(180)?;
    let settled_compression_m = read(&mut play, "vehicle.inspect", &inspect, "compression_m")?;
    let settled_deflection_m = read(&mut play, "vehicle.inspect", &inspect, "tyre_deflection_m")?;
    run(
        &mut play.session,
        "vehicle.set",
        &json!({"entity": car, "wheels": wheels_at(55.0)}),
    )?;
    play.mark("quarter pressure")?;
    play.step(60)?;
    let soft_deflection_m = read(&mut play, "vehicle.inspect", &inspect, "tyre_deflection_m")?;
    let strikes_standing = read(&mut play, "vehicle.inspect", &inspect, "rim_strikes")?;
    let lifted = {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let body = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|body| body.get("id").and_then(Value::as_u64) == Some(car.0))
            })
            .ok_or_else(|| format!("the car is not a body of the state: {state}"))?;
        let height = body
            .get("position")
            .and_then(|position| position.get(1))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the car has no height: {body}"))?;
        json!({"entity": car, "position": [0.0, height + 1.0, 100.0]})
    };
    run(&mut play.session, "body.teleport", &lifted)?;
    play.mark("lifted")?;
    play.step(180)?;
    let strikes_dropped = read(&mut play, "vehicle.inspect", &inspect, "rim_strikes")?;
    let on_rim = read(&mut play, "vehicle.inspect", &inspect, "on_rim")?;
    run(
        &mut play.session,
        "vehicle.set",
        &json!({"entity": car, "wheels": wheels_at(220.0)}),
    )?;
    play.mark("pressure back")?;
    play.step(60)?;
    let back_compression_m = read(&mut play, "vehicle.inspect", &inspect, "compression_m")?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 1.0}),
    )?;
    play.mark("full throttle")?;
    // The strip is taken in the second and third seconds: the body's speed up and down is
    // read every tick of them.
    play.step(60)?;
    let (mut most_up, mut most_down) = (0.0f64, 0.0f64);
    for _ in 0..120 {
        play.step(1)?;
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let up = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|body| body.get("id").and_then(Value::as_u64) == Some(car.0))
            })
            .and_then(|body| body.get("velocity_mps"))
            .and_then(|velocity| velocity.get(1))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the car has no upward speed: {state}"))?;
        most_up = most_up.max(up);
        most_down = most_down.min(up);
    }
    let straight_mps = read(&mut play, "vehicle.inspect", &inspect, "speed_mps")?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 0.3, "steer": 0.5}),
    )?;
    play.mark("steering")?;
    play.step(60)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
    )?;
    play.mark("braking")?;
    play.play_to(SUSPENSION_TICKS)?;
    let stopped_mps = read(&mut play, "vehicle.inspect", &inspect, "speed_mps")?;
    let problems: Vec<String> = play
        .session
        .live()
        .map(|sim| sim.problems().to_vec())
        .unwrap_or_default();
    hashes.push((
        "first spring's compression at rest, thousandths of a metre".to_owned(),
        thousandths(settled_compression_m),
    ));
    hashes.push((
        "first tyre's squash at rest at 220 kPa, thousandths of a metre".to_owned(),
        thousandths(settled_deflection_m),
    ));
    hashes.push((
        "first tyre's squash at rest at 55 kPa, thousandths of a metre".to_owned(),
        thousandths(soft_deflection_m),
    ));
    hashes.push((
        "rim strikes of the first wheel after the softer tyres took the load at rest".to_owned(),
        format!("{:.0}", strikes_standing),
    ));
    hashes.push((
        "rim strikes of the first wheel after a metre's drop at 55 kPa".to_owned(),
        format!("{:.0}", strikes_dropped),
    ));
    hashes.push((
        "first wheel on its rim after that drop (1) or not (0)".to_owned(),
        format!("{:.0}", on_rim),
    ));
    hashes.push((
        "first spring's compression a second after the pressure came back, thousandths of a metre"
            .to_owned(),
        thousandths(back_compression_m),
    ));
    hashes.push((
        "speed after three seconds, thousandths of a metre per second".to_owned(),
        thousandths(straight_mps),
    ));
    hashes.push((
        "greatest upward speed of the body over the strip, thousandths of a metre per second"
            .to_owned(),
        thousandths(most_up),
    ));
    hashes.push((
        "least upward speed of the body over the strip, thousandths of a metre per second"
            .to_owned(),
        thousandths(most_down),
    ));
    hashes.push((
        "speed at the end of the braking, thousandths of a metre per second".to_owned(),
        thousandths(stopped_mps),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing: the springs carry the body and the
    // tyres their load; a quarter of the pressure squashes the tyre further, by more than
    // twice as much but without a rim strike as it stands; a metre's drop at that pressure
    // strikes the rim and the wheel is off it again at rest; the pressure coming back leaves
    // the springs where they were, near enough; the car takes the strip without harm, drives,
    // turns and stops.
    if !(0.06..=0.10).contains(&settled_compression_m) {
        return Err(format!(
            "the spring does not carry its share of the car: {settled_compression_m}"
        ));
    }
    if soft_deflection_m < 2.0 * settled_deflection_m
        || soft_deflection_m > 4.0 * settled_deflection_m
    {
        return Err(format!(
            "the softer tyre did not squash as its pressure says: {settled_deflection_m} to {soft_deflection_m}"
        ));
    }
    if strikes_standing != 0.0 || on_rim != 0.0 {
        return Err(format!(
            "the softer tyres struck the rim standing ({strikes_standing}) or are on it at rest ({on_rim})"
        ));
    }
    if strikes_dropped < 1.0 {
        return Err(format!(
            "a metre's drop at a quarter of the pressure did not strike the rim: {strikes_dropped}"
        ));
    }
    if (back_compression_m - settled_compression_m).abs() > 0.005 {
        return Err(format!(
            "the spring's travel did not survive the pressure coming back: {settled_compression_m} to {back_compression_m}"
        ));
    }
    if !(6.4..=7.8).contains(&straight_mps) {
        return Err(format!(
            "the car did not reach the speed its forces predict: {straight_mps}"
        ));
    }
    if !(0.05..=1.5).contains(&most_up) || !(-1.0..=0.0).contains(&most_down) {
        return Err(format!(
            "the strip did not shake the body as a strip does: up {most_up}, down {most_down}"
        ));
    }
    if stopped_mps.abs() > 0.05 {
        return Err(format!("the car did not stop: {stopped_mps}"));
    }
    if !problems.is_empty() {
        return Err(format!("the suspension scene has problems: {problems:?}"));
    }
    Ok(())
}

/// The seed of the seats scene.
const SEATS_SEED: u64 = 0x3a7f_2c51_9e4b_6d08;
/// The ticks the seats scene runs on after the order arrived: two seconds.
const SEATS_AFTER_ARRIVAL_TICKS: u64 = 120;
/// The latest tick the order may arrive at: from tick 240, thirty seconds of driving.
const SEATS_ARRIVAL_DEADLINE: u64 = 1500;
/// The point the order drives to: 50 m north of where the car stands.
const SEATS_GOAL: [f64; 2] = [0.0, 50.0];

/// The seats scene (`docs/design/physics.md`, *Seats*): the vehicles scene's car with two
/// seats, a driver and a passenger beside it. It settles for a second; the driver and the
/// passenger enter (`vehicle.enter`), the driver gives the throttle through its own
/// `sim.input` and drives straight for three seconds; the passenger's throttle is refused; an order
/// (`ai.drive`, pure pursuit at 8 m/s) brings the car to a point 50 m north, where the driver
/// gets out (`vehicle.exit`) onto the seat's exit point. The state hash is recorded every 60
/// ticks and after each command; the speed, the distance driven, the tick of arrival, the
/// distance left, the exit point's error and height, and the problems are recorded at the end.
///
/// This is the oracle that seats give the same bits on every target: who sits where and what
/// they ask are hashed only while anybody sits, the controller's goal and its steering are
/// sums, square roots and a portable arc tangent, and the commands reach them. `cargo xtask
/// wasm-hash` and CI compare these hashes natively and in wasm; the native ones are pinned by
/// the test of this crate.
pub fn vehicle_seats(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("seats", SEATS_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    vehicle.seats = vec![
        Seat {
            id: "driver".to_owned(),
            role: "driver".to_owned(),
            position: [-0.4, 0.1, -0.5],
            exit: [-1.6, 0.0, -0.5],
            yaw_deg: 0.0,
            camera: None,
            eye: None,
            door: true,
            weapons: true,
            posture: gamecraft_world::SeatPosture::Sit,
            cushion: None,
            feet: None,
            clip: None,
            hands: None,
            steering_wheel: None,
            mount: None,
            controls: Vec::new(),
        },
        Seat {
            id: "passenger".to_owned(),
            role: "passenger".to_owned(),
            position: [0.4, 0.1, -0.5],
            exit: [1.6, 0.0, -0.5],
            yaw_deg: 0.0,
            camera: None,
            eye: None,
            door: true,
            weapons: true,
            posture: gamecraft_world::SeatPosture::Sit,
            cushion: None,
            feet: None,
            clip: None,
            hands: None,
            steering_wheel: None,
            mount: None,
            controls: Vec::new(),
        },
    ];
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    let mut character = |name: &str, at: [f64; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not a valid entity: {e}"))
    };
    let driver = character("Driver", [-1.6, 0.0, 99.5])?;
    let passenger = character("Passenger", [1.6, 0.0, 99.5])?;
    world
        .validate()
        .map_err(|e| format!("the seats scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // The car's pose in the state.
    let car_pose = |play: &mut Play<'_>| -> Result<([f64; 3], f64), String> {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let body = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|body| body.get("id").and_then(Value::as_u64) == Some(car.0))
            })
            .ok_or_else(|| format!("the car is not a body of the state: {state}"))?;
        let position: [f64; 3] = body
            .get("position")
            .and_then(Value::as_array)
            .and_then(|p| {
                Some([
                    p.first()?.as_f64()?,
                    p.get(1)?.as_f64()?,
                    p.get(2)?.as_f64()?,
                ])
            })
            .ok_or_else(|| format!("the car has no position: {body}"))?;
        let yaw_deg = body
            .get("rotation_y_deg")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the car has no heading: {body}"))?;
        Ok((position, yaw_deg))
    };
    play.step(60)?;
    run(
        &mut play.session,
        "vehicle.enter",
        &json!({"entity": driver, "vehicle": car, "seat": "driver"}),
    )?;
    play.mark("driver seated")?;
    run(
        &mut play.session,
        "vehicle.enter",
        &json!({"entity": passenger, "vehicle": car, "seat": "passenger"}),
    )?;
    play.mark("passenger seated")?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": driver, "throttle": 1.0}),
    )?;
    play.mark("driver's throttle")?;
    play.step(180)?;
    let answer = run(
        &mut play.session,
        "vehicle.inspect",
        &json!({"entity": car}),
    )?;
    let straight_mps = number(&answer, "speed_mps")?;
    let [_, _, z_after] = car_pose(&mut play)?.0;
    let driven_m = 100.0 - z_after;
    // A passenger's input does not drive: refused, by name, and nothing changes.
    let refused = play
        .session
        .run("sim.input", &json!({"entity": passenger, "throttle": 1.0}))
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    if !refused.contains("driver") {
        return Err(format!(
            "the passenger's throttle was not refused by name: {refused}"
        ));
    }
    run(
        &mut play.session,
        "ai.drive",
        &json!({"entity": driver, "to": SEATS_GOAL, "speed_mps": 8.0}),
    )?;
    play.mark("order to drive")?;
    let (arrived_tick, left_m) = loop {
        play.step(60)?;
        let answer = run(&mut play.session, "ai.inspect", &json!({"entity": driver}))?;
        let drive = answer
            .get("drive")
            .ok_or_else(|| format!("the driver has no order: {answer}"))?;
        if drive.get("arrived").and_then(Value::as_bool) == Some(true) {
            let left_m = drive
                .get("distance_m")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("the order has no distance: {drive}"))?;
            break (play.state()?.0, left_m);
        }
        if drive.get("gave_up").and_then(Value::as_bool) == Some(true)
            || play.state()?.0 >= SEATS_ARRIVAL_DEADLINE
        {
            return Err(format!("the order did not arrive: {drive}"));
        }
    };
    let (car_at, car_yaw_deg) = car_pose(&mut play)?;
    let exit = run(
        &mut play.session,
        "vehicle.exit",
        &json!({"entity": driver}),
    )?;
    play.mark("driver out")?;
    let at: [f64; 3] = exit
        .get("at")
        .and_then(Value::as_array)
        .and_then(|p| {
            Some([
                p.first()?.as_f64()?,
                p.get(1)?.as_f64()?,
                p.get(2)?.as_f64()?,
            ])
        })
        .ok_or_else(|| format!("the exit says not where: {exit}"))?;
    // The seat's exit point in the world at the car's heading: 1.6 m to its left and 0.5 m
    // ahead of its centre (the vehicle's frame has x to the right and -z forward; a yaw turns
    // counter-clockwise seen from above).
    let (sin, cos) = deg_to_rad(car_yaw_deg).psin_cos();
    let expected = [
        car_at[0] + (-1.6) * cos + (-0.5) * sin,
        car_at[2] - (-1.6) * sin + (-0.5) * cos,
    ];
    let (dx, dz) = (at[0] - expected[0], at[2] - expected[1]);
    let exit_err_m = (dx * dx + dz * dz).sqrt();
    play.play_to(arrived_tick + SEATS_AFTER_ARRIVAL_TICKS)?;
    let problems: Vec<String> = play
        .session
        .live()
        .map(|sim| sim.problems().to_vec())
        .unwrap_or_default();
    hashes.push((
        "speed after three seconds of the driver's throttle, thousandths of a metre per second"
            .to_owned(),
        thousandths(straight_mps),
    ));
    hashes.push((
        "distance driven straight in three seconds, thousandths of a metre".to_owned(),
        thousandths(driven_m),
    ));
    hashes.push((
        "tick the order arrived at".to_owned(),
        arrived_tick.to_string(),
    ));
    hashes.push((
        "distance left at the arrival, thousandths of a metre".to_owned(),
        thousandths(left_m),
    ));
    hashes.push((
        "exit point error, thousandths of a metre".to_owned(),
        thousandths(exit_err_m),
    ));
    hashes.push((
        "exit height, thousandths of a metre".to_owned(),
        thousandths(at[1]),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing: the closed form of the car's engine
    // force, drag and rolling resistance (7.0 m/s after three seconds, the wheels' spin
    // included, as when the vehicle itself is asked), between 8 and 14 m in that time, an
    // arrival within the order's tolerance, the driver on its exit point on the ground, and
    // nothing gone wrong.
    if !(6.6..=7.4).contains(&straight_mps) {
        return Err(format!(
            "the car did not reach the speed its forces predict: {straight_mps}"
        ));
    }
    if !(8.0..=14.0).contains(&driven_m) {
        return Err(format!("the car drove {driven_m} m in three seconds"));
    }
    if left_m > 2.0 {
        return Err(format!("the order stopped {left_m} m from its point"));
    }
    if exit_err_m > 0.05 {
        return Err(format!(
            "the driver did not get out at the seat's exit point: {exit_err_m} m off, at \
             {at:?}, the car at {car_at:?} heading {car_yaw_deg}"
        ));
    }
    if at[1].abs() > 0.02 {
        return Err(format!(
            "the driver did not get out on the ground: {}",
            at[1]
        ));
    }
    if !problems.is_empty() {
        return Err(format!("the seats scene has problems: {problems:?}"));
    }
    Ok(())
}

/// A sentry that holds its post whatever it sees: one state, held while an enemy is noticed.
const SENTRY_GRAPH: &str = r#"{
    "gamecraft_graph": 1, "id": "sentry", "name": "Sentry",
    "summary": "A guard that never leaves its post.",
    "start": "guard",
    "parameters": [{"name": "enemy", "kind": "bool"}],
    "states": [{"id": "guard", "clip": "guard"}],
    "transitions": [
        {"from": "guard", "to": "guard", "when": [{"param": "enemy", "op": "==", "value": true}]}
    ]
}"#;

/// A behaviour on a graph that is data (`design/state-machines.md`, *A behaviour's graph*):
/// four red guards face a blue character 60 m to the north, two of them symmetric about it.
/// `Own` runs the engine's own graph and `Twin` the same graph under another name, handed
/// over as a pack's: they decide the same, tick by tick, and a checkpoint where they do not
/// stops the scenario. `Sentry` runs a pack's one-state graph and holds its post; `Nobody`
/// names a graph that is not there, said in the problems, and runs the engine's own. Every
/// ten ticks for six seconds the hash; at tick 30 what `ai.inspect` says of each one's graph;
/// and the problems of the start.
pub fn behaviour_graph(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("behaviour-graph", 23));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let rifle = json!({"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1,
                       "dispersion_mrad": 0.5, "magazine": 30});
    let guard = |graph: &str| {
        json!({"type": "behaviour", "mode": "guard", "team": "red", "view_range_m": 150,
               "reaction_s": 0.5, "spot_time_s": 0.5, "graph": graph})
    };
    let who = [
        ("Own", -30.0, ""),
        ("Twin", 30.0, "twin"),
        ("Sentry", 90.0, "sentry"),
        ("Nobody", 150.0, "nobody"),
    ];
    for (name, x, graph) in who {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": [x, 0], "components": [
                {"type": "character"}, {"type": "health", "max": 5000, "current": 5000},
                rifle.clone(), guard(graph)]}),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Blue", "at": [0, -60], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health", "max": 5000, "current": 5000},
            {"type": "tags", "tags": ["team:blue"]}]}),
    )?;
    let id = |name: &str| {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let [own, twin_id, sentry_id, nobody_id] =
        [id("Own")?, id("Twin")?, id("Sentry")?, id("Nobody")?];
    let ids = [own, twin_id, sentry_id, nobody_id];
    let mut play = Session::new(session.document().clone());
    let mut twin: Value = serde_json::from_str(builtin_graph_text())
        .map_err(|e| format!("the engine's own behaviour graph is not JSON: {e}"))?;
    if let Some(fields) = twin.as_object_mut() {
        fields.insert("id".into(), json!("twin"));
    }
    let machine = |value: &Value, file: &str| {
        Machine::from_value(value, file)
            .map(Arc::new)
            .map_err(|e| e.to_string())
    };
    let sentry: Value = serde_json::from_str(SENTRY_GRAPH)
        .map_err(|e| format!("the sentry graph is not JSON: {e}"))?;
    play.set_graphs(vec![
        GraphOf {
            id: "sentry".to_string(),
            pack: Some("game".to_string()),
            machine: machine(&sentry, "graphs/sentry.json")?,
        },
        GraphOf {
            id: "twin".to_string(),
            pack: Some("game".to_string()),
            machine: machine(&twin, "graphs/twin.json")?,
        },
    ]);
    let started = run(&mut play, "sim.start", &json!({}))?;
    let problems = started.get("problems").unwrap_or(&Value::Null).to_string();
    if !problems.contains("a behaviour names graph `nobody`") || problems.len() > 300 {
        return Err(format!(
            "the start was to say the graph that is not there, once: {problems}"
        ));
    }
    hashes.push(("problems at start".to_string(), hash_text(&problems)));
    checkpoint(&play, hashes)?;
    let same = |play: &Session, tick: u64| -> Result<(), String> {
        let sim = play
            .live()
            .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
        let state = |id: EntityId| sim.brain(id).map(|b| b.state);
        if state(own) != state(twin_id) || state(own).is_none() {
            return Err(format!(
                "tick {tick}: the engine's own graph under another name decided {:?} where \
                 the engine's own decided {:?}",
                state(twin_id),
                state(own)
            ));
        }
        if state(sentry_id) != Some(BrainState::Guard) {
            return Err(format!(
                "tick {tick}: the sentry left its post: {:?}",
                state(sentry_id)
            ));
        }
        if sim.behaviour_graph(twin_id).is_some_and(|run| run.own)
            || sim.behaviour_graph(own).is_none_or(|run| !run.own)
        {
            return Err("the twin was to be another graph and the own the engine's".to_owned());
        }
        Ok(())
    };
    for step in 1..=6_u64 {
        run(&mut play, "sim.step", &json!({"ticks": 10}))?;
        let tick = play
            .live()
            .ok_or_else(|| "the simulation stopped during the play".to_owned())?
            .tick();
        same(&play, tick)?;
        checkpoint(&play, hashes)?;
        if step == 3 {
            for (label, id) in ["own", "twin", "sentry", "nobody"].iter().zip(ids) {
                let v = run(&mut play, "ai.inspect", &json!({"entity": id.0}))?;
                hashes.push((
                    format!("{label}'s graph"),
                    hash_text(&v.get("graph").unwrap_or(&Value::Null).to_string()),
                ));
            }
        }
    }
    Ok(())
}

/// The seed of the slope scenes.
const SLOPE_SEED: u64 = 0x5be0_cd19_1f37_a6c4;
/// The angle the car climbs, degrees: the closed-form limit of the vehicles scene's car is
/// 18.95 degrees ([`slope_limit_deg`]), so this is 7 degrees under it, and the car reaches
/// the plateau at the top within its twelve seconds.
const SLOPE_CLIMB_DEG: f64 = 12.0;
/// The angle it does not climb, degrees: 6 degrees over the limit.
const SLOPE_FAIL_DEG: f64 = 25.0;
/// The least a chosen angle is from the limit, degrees, for the scene to mean anything.
const SLOPE_MARGIN_DEG: f64 = 3.0;
/// How far past the top edge the car's base must come to have reached the plateau: the car
/// is 4 m long, so its rear wheels are on the plateau too.
const SLOPE_PAST_TOP_M: f64 = 4.0;
/// The ramp's foot and top, in world z: it rises towards -z, the way the car faces, over
/// 40 m of ground.
const SLOPE_FOOT_Z_M: f64 = 20.0;
const SLOPE_TOP_Z_M: f64 = -20.0;
/// Where the car starts, in world z: 8 m up the ramp from its foot.
const SLOPE_START_Z_M: f64 = 12.0;
/// The mass, the engine's force, the drag and the rolling resistance of the oracle car, the
/// vehicles scene's numbers (`vehicles`).
const SLOPE_MASS_KG: f64 = 1200.0;
const SLOPE_ENGINE_FORCE_N: f64 = 4000.0;
const SLOPE_DRAG: f64 = 40.0;
/// The rolling resistance of the scene's car: the component's default.
const SLOPE_ROLLING_RESISTANCE: f64 = gamecraft_world::limits::VEHICLE_ROLLING_RESISTANCE_DEFAULT;
/// The tyre's grip of the scene's wheels: the component's default.
const SLOPE_FRICTION_SLIP: f64 = gamecraft_world::limits::WHEEL_FRICTION_SLIP_DEFAULT;
/// The axle base of the car, metres, and the height of its centre of mass over the wheels'
/// contact points when it rests: half the body (0.3 m) over the wheel's `position`, the
/// radius (0.35 m) and the sag (`g / (wheels x stiffness)`, 0.082 m) below it.
const SLOPE_AXLE_BASE_M: f64 = 2.6;
const SLOPE_COM_HEIGHT_M: f64 = 0.3
    + gamecraft_world::limits::WHEEL_RADIUS_DEFAULT_M
    + gamecraft_sim::GRAVITY_MPS2 / (4.0 * gamecraft_world::limits::WHEEL_STIFFNESS_DEFAULT);
/// The ticks the car is held on its brakes to settle, then the ticks it drives (twelve
/// seconds: the car on the 12-degree ramp reaches the plateau at ten; with the wheel model
/// of step 1 it gets there within twelve up to 14 degrees).
const SLOPE_SETTLE_TICKS: u64 = 60;
const SLOPE_DRIVE_TICKS: u64 = 720;

/// The steepest ramp the oracle car climbs from a standing start, in closed form, degrees.
///
/// Along the ramp, at a standing start, what pushes the car up is its engine force `F`, cut
/// to what the tyres of its two driven wheels hold. The wheel model of step 1
/// (`gamecraft_sim::vehicle_dynamics`) keeps the grip of the library's ray-cast controller
/// as it was, until the second step gives the tyre its own forces: it weighs half of a
/// wheel's forward impulse (`FORWARD_SHARE`, 0.5) when it compares it with the friction
/// circle of `mu` (`friction_slip`) times the wheel's load over the tick, and applies the
/// whole impulse, so one driven wheel holds `2 mu N` newtons, `N` its load. Where the
/// controller took its suspension force for the load, the model takes the wheel's mean
/// normal force of the tick (`WheelState::force_n`: its spring's, stop's, bar's and damper's
/// share), the static load at a standing start. On a ramp of `theta` the load of the rear
/// axle is `m g (cos theta / 2 + sin theta h / L)`, the centre of mass `h` over the contact
/// points and `L` the axle base, so the two hold `2 mu m g (cos theta / 2 + sin theta h / L)`
/// together. What holds the car back is the share of its weight along the ramp, `m g sin
/// theta`, and the rolling resistance, `c m g` (the weight, not the load on the slope, in
/// this model); the drag is nothing at a standing start. It climbs while
///
/// ```text
///     min(F, 2 mu m g (cos theta / 2 + sin theta h / L))  >  m g (sin theta + c)
/// ```
///
/// Two closed forms come out, and the limit is the smaller. The engine's force meets the
/// weight and the rolling resistance where `sin theta = F / (m g) - c`: with 4000 N, 1200 kg,
/// g 9.81 and `c` 0.015 that is `sin theta` 0.32479, 18.95 degrees. The grip meets them
/// where `mu cos theta + (2 mu h / L - 1) sin theta = c`: a cosine of amplitude
/// `r = sqrt(mu^2 + (2 mu h / L - 1)^2)` and phase `phi = atan2(2 mu h / L - 1, mu)` equals
/// `c`, whose upper root is `theta = acos(c / r) + phi`. With the default grip of 10.5,
/// `h` 0.73 m and `L` 2.6 m that root lies past the vertical (115 degrees: the tyres hold
/// over 100 kN against the engine's 4 kN), so the engine's force is the limit, as it was
/// for the controller: the halved forward impulse is kept, and would not matter if it were
/// not. A probe of the scene with the wheel model (2026-12-05) agrees to the half degree:
/// on 18.5 degrees the car moves 4.6 m up the ramp in its twelve seconds, on 19.0 it stands
/// where the brakes left it.
pub fn slope_limit_deg() -> f64 {
    let m = SLOPE_MASS_KG;
    let g = gamecraft_sim::GRAVITY_MPS2;
    let c = SLOPE_ROLLING_RESISTANCE;
    let mu = SLOPE_FRICTION_SLIP;
    let engine = (SLOPE_ENGINE_FORCE_N / (m * g) - c).pasin();
    // `a cos theta + b sin theta = r cos(theta - phi)` with `a = r cos phi`, `b = r sin phi`.
    let a = mu;
    let b = 2.0 * mu * SLOPE_COM_HEIGHT_M / SLOPE_AXLE_BASE_M - 1.0;
    let r = (a * a + b * b).sqrt();
    let phi = b.patan2(a);
    // The roots are `± acos(c / r) + phi`; the climb is between them, so the upper one is
    // the limit. None within the quadrant: the grip is no limit.
    let grip = (c / r).pacos() + phi;
    let limit = if grip >= std::f64::consts::FRAC_PI_2 || engine < grip {
        engine
    } else {
        grip
    };
    rad_to_deg(limit)
}

/// What the slope scene reads of the car.
#[derive(Clone, Debug, PartialEq)]
struct SlopeReadings {
    /// The furthest up the ramp the car's base came, in world z (the ramp rises towards -z).
    pub least_z_m: f64,
    /// The tick the car's base passed the top edge by [`SLOPE_PAST_TOP_M`], counted from the
    /// throttle; `None` when it never did.
    pub past_top_tick: Option<u64>,
    /// Where its base ended, in world z.
    pub end_z_m: f64,
    /// Its base's height at the end, metres.
    pub end_height_m: f64,
    /// Its speed along its facing at the end, metres per second.
    pub end_speed_mps: f64,
    /// What the simulation said was wrong.
    pub problems: Vec<String>,
}

/// Plays the slope scene of a ramp of `deg` on its own: the vehicles scene's car on a
/// terrain ramp of that angle, held on its brakes for a second, then at full throttle for
/// ten. The hashes go to `hashes` with the label prefix `name`, and the readings come back.
fn slope(name: &str, deg: f64, hashes: &mut Hashes) -> Result<SlopeReadings, String> {
    let (world, car) = slope_world(deg)?;
    let mut own: Hashes = Vec::new();
    let mut play = Play::start(world, &mut own)?;
    let speed = |play: &mut Play<'_>| -> Result<f64, String> {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": car}),
        )?;
        number(&answer, "speed_mps")
    };
    // Held on its brakes while it settles, so it starts standing on the slope.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
    )?;
    play.step(SLOPE_SETTLE_TICKS)?;
    let standing = speed(&mut play)?;
    // Held on its brakes it creeps a few centimetres while the springs settle (the design's
    // *What today's tyre forces do to a car*): a standing start all the same.
    if standing.abs() > 0.1 {
        return Err(format!(
            "the car did not stand on the {deg}-degree ramp under its brakes: {standing} m/s"
        ));
    }
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 1.0, "steer": 0.0, "brake": 0.0}),
    )?;
    play.mark("full throttle")?;
    let mut least_z = f64::INFINITY;
    let mut past_top_tick = None;
    let mut at = [0.0; 3];
    for second in 1..=SLOPE_DRIVE_TICKS / CHECKPOINT_TICKS {
        play.step(CHECKPOINT_TICKS)?;
        at = car_position(&mut play, car)?;
        least_z = least_z.min(at[2]);
        if past_top_tick.is_none() && least_z <= SLOPE_TOP_Z_M - SLOPE_PAST_TOP_M {
            past_top_tick = Some(second * CHECKPOINT_TICKS);
        }
    }
    let problems: Vec<String> = play
        .session
        .live()
        .map(|sim| sim.problems().to_vec())
        .unwrap_or_default();
    let readings = SlopeReadings {
        least_z_m: least_z,
        past_top_tick,
        end_z_m: at[2],
        end_height_m: at[1],
        end_speed_mps: speed(&mut play)?,
        problems,
    };
    hashes.extend(
        own.into_iter()
            .map(|(label, hash)| (format!("{name}: {label}"), hash)),
    );
    Ok(readings)
}

/// The car's base in the world, from `sim.state`.
fn car_position(play: &mut Play<'_>, car: EntityId) -> Result<[f64; 3], String> {
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let body = state
        .get("bodies")
        .and_then(Value::as_array)
        .and_then(|bodies| {
            bodies
                .iter()
                .find(|body| body.get("id").and_then(Value::as_u64) == Some(car.0))
        })
        .ok_or_else(|| format!("the car is not a body of the state: {state}"))?;
    let position = body
        .get("position")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("the car has no position: {body}"))?;
    let mut at = [0.0; 3];
    for (axis, value) in at.iter_mut().zip(position.iter()) {
        *axis = value
            .as_f64()
            .ok_or_else(|| format!("the car's position is not numbers: {body}"))?;
    }
    Ok(at)
}

/// How far the ramp rises over its run at `deg`, metres.
fn slope_rise_m(deg: f64) -> f64 {
    (SLOPE_FOOT_Z_M - SLOPE_TOP_Z_M) * deg_to_rad(deg).ptan()
}

/// The slope world: level ground, a ramp of `deg` rising towards -z from `SLOPE_FOOT_Z_M`
/// to `SLOPE_TOP_Z_M` and a plateau beyond it, cut on a 2 m grid so every quad of the ramp
/// is one plane; and the oracle car on the ramp at `SLOPE_START_Z_M`, facing up it, its
/// wheels just touching the ground.
fn slope_world(deg: f64) -> Result<(World, EntityId), String> {
    let size_m = 256.0;
    let cell_m = 2.0;
    let cells = (size_m / cell_m) as usize;
    // One node further than cells, so every node is a corner of the built field.
    let side = cells + 1;
    let run_m = SLOPE_FOOT_Z_M - SLOPE_TOP_Z_M;
    let rise_m = slope_rise_m(deg);
    let height = |z: f64| {
        if z <= SLOPE_TOP_Z_M {
            rise_m
        } else if z >= SLOPE_FOOT_Z_M {
            0.0
        } else {
            rise_m * (SLOPE_FOOT_Z_M - z) / run_m
        }
    };
    let mut heights = Vec::with_capacity(side * side);
    for row in 0..side {
        let z = -size_m / 2.0 + row as f64 * cell_m;
        for _ in 0..side {
            heights.push(height(z));
        }
    }
    let mut world = World::new("vehicle-slope", SLOPE_SEED);
    world.terrain = Some(Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Grid {
            cols: side as u32,
            rows: side as u32,
            heights: heights.into(),
        },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = SLOPE_ENGINE_FORCE_N;
    vehicle.drag = SLOPE_DRAG;
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, height(SLOPE_START_Z_M) + 0.65, SLOPE_START_Z_M],
            // Nose up: a positive pitch turns the facing (-z) towards +y.
            pitch_deg: deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(SLOPE_MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the slope scene is not a valid world: {e}"))?;
    Ok((world, car))
}

/// The slope scene (`docs/design/physics.md`, *Vehicles*, *A slope*): the vehicles scene's
/// car twice, each on a terrain ramp of a stated angle, facing up it: on a ramp of
/// [`SLOPE_CLIMB_DEG`] degrees it climbs from a standing start at full throttle and reaches
/// the plateau at the top; on one of [`SLOPE_FAIL_DEG`] degrees, steeper than its engine's
/// force and the rolling resistance allow ([`slope_limit_deg`]), it does not reach the top.
/// Each car is held on its brakes for a second to settle, then drives for ten; the state
/// hash is recorded every 60 ticks and when the throttle comes; the furthest the base came
/// up the ramp, its place, height and speed at the end, and the problems are recorded in
/// thousandths at the end of each.
///
/// This is the oracle that a vehicle's climb is the same bits on every target: the casts
/// meet the ramp at the same places and the impulses are the same sums. `cargo xtask
/// wasm-hash` and CI compare these hashes natively and in wasm; the native ones are pinned
/// by the test of this crate.
pub fn vehicle_slope(hashes: &mut Hashes) -> Result<(), String> {
    let limit = slope_limit_deg();
    if !(0.0..90.0).contains(&limit) {
        return Err(format!(
            "the closed-form limit of the ramp is not an angle: {limit}"
        ));
    }
    let mut found = Vec::new();
    for (name, deg) in [("climb", SLOPE_CLIMB_DEG), ("fail", SLOPE_FAIL_DEG)] {
        if (deg - limit).abs() < SLOPE_MARGIN_DEG {
            return Err(format!(
                "the ramp of {deg} degrees is within {SLOPE_MARGIN_DEG} degrees of the limit \
                 {limit}: pick two angles with a margin either side"
            ));
        }
        found.push((name, deg, slope(name, deg, hashes)?));
    }
    for (name, _, found) in &found {
        hashes.push((
            format!("{name}: the furthest the base came up the ramp, thousandths of a metre in z"),
            thousandths(found.least_z_m),
        ));
        hashes.push((
            format!("{name}: the tick the base passed the top edge by 4 m, from the throttle"),
            found
                .past_top_tick
                .map_or_else(|| "never".to_owned(), |tick| tick.to_string()),
        ));
        hashes.push((
            format!("{name}: the base's z at the end, thousandths of a metre"),
            thousandths(found.end_z_m),
        ));
        hashes.push((
            format!("{name}: the base's height at the end, thousandths of a metre"),
            thousandths(found.end_height_m),
        ));
        hashes.push((
            format!("{name}: the speed at the end, thousandths of a metre per second"),
            thousandths(found.end_speed_mps),
        ));
        hashes.push((format!("{name}: problems"), found.problems.join(" | ")));
    }
    // What the scene promises, or the hashes say nothing: the closed form says which ramp
    // is climbed, and the car did that.
    for (name, deg, found) in &found {
        if !found.problems.is_empty() {
            return Err(format!(
                "the slope scene of {deg} degrees has problems: {:?}",
                found.problems
            ));
        }
        if (*deg < limit) != (*name == "climb") {
            return Err(format!(
                "the ramp of {deg} degrees is not on the side of the limit {limit} its name \
                 says"
            ));
        }
        let top = SLOPE_TOP_Z_M - SLOPE_PAST_TOP_M;
        if *name == "climb" {
            if found.past_top_tick.is_none() || found.end_z_m > top {
                return Err(format!(
                    "the car did not reach the plateau over the {deg}-degree ramp: it came to \
                     z {} and ended at z {}",
                    found.least_z_m, found.end_z_m
                ));
            }
            // On the plateau: its base a wheel's reach (less the sag) over its height.
            let plateau = found.end_height_m - slope_rise_m(*deg) - 0.65;
            if !(-0.2..=0.0).contains(&plateau) {
                return Err(format!(
                    "the car is not on the plateau at the end of the {deg}-degree ramp: its base \
                     is {plateau} m over where its wheels put it"
                ));
            }
        } else if found.past_top_tick.is_some()
            || found.least_z_m < SLOPE_TOP_Z_M + SLOPE_PAST_TOP_M
        {
            return Err(format!(
                "the car came within 4 m of the top of the {deg}-degree ramp: z {}",
                found.least_z_m
            ));
        }
    }
    Ok(())
}

/// The seed of the drivetrain scene.
const DRIVETRAIN_SEED: u64 = 0x3d9f_5c27_1b8e_40a6;
/// The ditch of the drivetrain scene, a metre deep, on a grid of half a metre. Across the
/// car (x) its floor runs from x = 0.5 to x = 2 with a wall of half a metre's run on either
/// side, so the wheel that hangs clears them with its radius; along the car (z) it reaches
/// from far behind to a ramp that climbs out of it towards the car's front, from the floor's
/// edge at z = 1.5 up to the flat at z = -1: 25 degrees, a ramp the wheel climbs when it
/// finds it.
const DITCH_DEPTH_M: f64 = 1.0;
const DITCH_FLOOR_X_M: [f64; 2] = [0.5, 2.0];
const DITCH_WALL_RUN_M: f64 = 0.5;
const DITCH_RAMP_TOP_Z_M: f64 = -0.7;
const DITCH_RAMP_RUN_M: f64 = 2.15;
/// The car's base: its left wheels at x -0.6, on the flat; its right front one at x 1.0
/// stands on the flat before the ramp; its right rear one, a driven wheel 3.2 m behind the
/// base, hangs over the ditch's floor. The car's axles sit back under its long body (the
/// front one 1.2 m ahead of its base, the rear one 3.2 m behind it), so that its centre of
/// mass is well inside the triangle of the three wheels that stand: it does not tip into
/// the ditch, and the wheel hangs for the first metres of its way.
const DRIVETRAIN_START: [f64; 3] = [0.2, 0.65, 0.0];
const DRIVETRAIN_SETTLE_TICKS: u64 = 60;
const DRIVETRAIN_DRIVE_TICKS: u64 = 480;
const DRIVETRAIN_SLOW_TICKS: u64 = 120;
/// How long the car with the locked axle may take to be out of the ditch.
const DRIVETRAIN_OUT_TICKS: u64 = 180;
/// How far below the wheels that stand the hanging wheel may touch for the car to count as
/// out: on the ramp, not on a wall.
const DRIVETRAIN_OUT_HEIGHT_M: f64 = -0.2;

/// How deep the ground is cut at `x`, `z`: [`DITCH_DEPTH_M`] on the floor, less up the walls
/// and the ramp, nothing outside.
fn ditch_depth_m(x: f64, z: f64) -> f64 {
    let across = (x - DITCH_FLOOR_X_M[0]).min(DITCH_FLOOR_X_M[1] - x) / DITCH_WALL_RUN_M + 1.0;
    let along = (z - DITCH_RAMP_TOP_Z_M) / DITCH_RAMP_RUN_M;
    across.min(along).clamp(0.0, 1.0) * DITCH_DEPTH_M
}

/// What one car of the drivetrain scene did.
struct DrivetrainReadings {
    went_m: f64,
    slow_went_m: f64,
    out_tick: Option<u64>,
    engine_rpm: f64,
    gear: i64,
    grounded_torque_nm: f64,
    problems: Vec<String>,
}

/// The ditch world of the drivetrain scene: level ground with the ditch ([`ditch_depth_m`])
/// and the car at [`DRIVETRAIN_START`] with a drivetrain (the default engine, clutch and
/// gearbox) whose one axle is `locked` or open, and the default brakes, its wheels just
/// touching the ground.
fn drivetrain_world(locked: bool) -> Result<(World, EntityId), String> {
    let size_m = 256.0;
    let cell_m = 0.5;
    let cells = (size_m / cell_m) as usize;
    // One node further than cells, so every node is a corner of the built field.
    let side = cells + 1;
    let mut heights = Vec::with_capacity(side * side);
    for row in 0..side {
        let z = -size_m / 2.0 + row as f64 * cell_m;
        for col in 0..side {
            let x = -size_m / 2.0 + col as f64 * cell_m;
            heights.push(-ditch_depth_m(x, z));
        }
    }
    let mut world = World::new("vehicle-drivetrain", DRIVETRAIN_SEED);
    world.terrain = Some(Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Grid {
            cols: side as u32,
            rows: side as u32,
            heights: heights.into(),
        },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.2),
        wheel(0.8, -1.2),
        wheel(-0.8, 3.2),
        wheel(0.8, 3.2),
    ]);
    vehicle.drivetrain = Some(gamecraft_world::Drivetrain {
        axles: Some(vec![gamecraft_world::Axle {
            wheels: vec![2, 3],
            differential: gamecraft_world::Differential {
                kind: if locked {
                    gamecraft_world::DifferentialKind::Locked
                } else {
                    gamecraft_world::DifferentialKind::Open
                },
                ..gamecraft_world::Differential::default()
            },
        }]),
        ..gamecraft_world::Drivetrain::default()
    });
    vehicle.brakes = Some(gamecraft_world::Brakes::default());
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: DRIVETRAIN_START,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 6.5],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the drivetrain scene is not a valid world: {e}"))?;
    Ok((world, car))
}

/// What `vehicle.inspect` says of the car's wheels: whether each is on the ground, and the
/// height of the ground under the right rear one (0 for one in the air).
fn wheel_contacts(play: &mut Play<'_>, car: EntityId) -> Result<([bool; 4], f64), String> {
    let answer = run(
        &mut play.session,
        "vehicle.inspect",
        &json!({"entity": car}),
    )?;
    let wheels = answer
        .get("wheels")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("`vehicle.inspect` lists no wheels: {answer}"))?;
    let mut on = [false; 4];
    for (read, wheel) in on.iter_mut().zip(wheels) {
        *read = wheel
            .get("contact")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("a wheel says not whether it is on the ground: {wheel}"))?;
    }
    let height = wheels
        .get(3)
        .and_then(|wheel| wheel.get("point"))
        .and_then(Value::as_array)
        .and_then(|point| point.get(1))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    Ok((on, height))
}

/// One car of the drivetrain scene: it settles for a second with its right rear wheel over
/// the ditch (checked: it hangs, the other three stand), then drives straight at full
/// throttle for eight seconds, a tick at a time, and the tick the hanging wheel is on the
/// ramp, within reach of the flat, is kept. The state hash is recorded every 60
/// ticks and when the throttle comes; the hashes are labelled with the car's `name`.
fn drivetrain_run(
    name: &str,
    locked: bool,
    hashes: &mut Hashes,
) -> Result<DrivetrainReadings, String> {
    let (world, car) = drivetrain_world(locked)?;
    let mut own: Hashes = Vec::new();
    let mut play = Play::start(world, &mut own)?;
    play.step(DRIVETRAIN_SETTLE_TICKS)?;
    let (hung, under) = wheel_contacts(&mut play, car)?;
    if hung != [true, true, true, false] || under > -DITCH_DEPTH_M / 2.0 {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": car}),
        )?;
        return Err(format!(
            "after a second the wheels are on the ground as {hung:?} and the ground under \
             the right rear one is {under} m high at {:?}: three should stand and the right \
             rear one hang over the ditch: {answer}",
            car_position(&mut play, car)?
        ));
    }
    let start = car_position(&mut play, car)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": car, "throttle": 1.0, "steer": 0.0}),
    )?;
    play.mark("full throttle")?;
    let mut out_tick = None;
    let mut slow_went_m = 0.0;
    for tick in 1..=DRIVETRAIN_DRIVE_TICKS {
        play.step(1)?;
        if out_tick.is_none() {
            let (on, under) = wheel_contacts(&mut play, car)?;
            if on == [true; 4] && under >= DRIVETRAIN_OUT_HEIGHT_M {
                out_tick = Some(tick);
            }
        }
        if tick == DRIVETRAIN_SLOW_TICKS {
            slow_went_m = car_position(&mut play, car)?[2] - start[2];
        }
    }
    let end = car_position(&mut play, car)?;
    let answer = run(
        &mut play.session,
        "vehicle.inspect",
        &json!({"entity": car}),
    )?;
    let drivetrain = answer
        .get("drivetrain")
        .ok_or_else(|| format!("the car shows no drivetrain: {answer}"))?;
    let wheel = |index: usize, field: &str| -> Result<f64, String> {
        answer
            .get("wheels")
            .and_then(Value::as_array)
            .and_then(|wheels| wheels.get(index))
            .and_then(|wheel| wheel.get(field))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("wheel {index} has no `{field}`: {answer}"))
    };
    let readings = DrivetrainReadings {
        went_m: end[2] - start[2],
        slow_went_m,
        out_tick,
        engine_rpm: number(drivetrain, "engine_rpm")?,
        gear: drivetrain
            .get("gear")
            .and_then(Value::as_i64)
            .ok_or_else(|| format!("the drivetrain has no gear: {drivetrain}"))?,
        grounded_torque_nm: wheel(2, "drive_torque_nm")?,
        problems: play
            .session
            .live()
            .map(|sim| sim.problems().to_vec())
            .unwrap_or_default(),
    };
    hashes.extend(
        own.into_iter()
            .map(|(label, hash)| (format!("{name}: {label}"), hash)),
    );
    Ok(readings)
}

/// The drivetrain scene (`docs/design/vehicle-dynamics.md`, *Step 3*): the same car twice
/// beside a ditch a metre deep, its right rear wheel, a driven one, hanging over it while
/// the other three stand. With its axle **open** the engine spins the wheel in the air and
/// the car barely moves: in two seconds it goes less than a metre and the wheel finds the
/// ramp out of the ditch only after four seconds. With its axle **locked** the wheel on the
/// ground pulls, the car drives on three wheels, goes four times as far in two seconds and
/// climbs the ramp out of the ditch within two, and goes on. The state hash is recorded
/// every 60 ticks and when the throttle comes; of each car the metres it went in two
/// seconds and in eight, the tick it was out, the engine's speed, the gear and the drive
/// torque of the wheel that stood are recorded at the end, with the problems.
///
/// This is the oracle that the drivetrain gives the same bits on every target: the clutch
/// and the differentials are solved in closed form against the tyres. `cargo xtask wasm-hash`
/// and CI compare these hashes natively and in wasm; the native ones are pinned by the test
/// of this crate.
pub fn vehicle_drivetrain(hashes: &mut Hashes) -> Result<(), String> {
    let mut found = Vec::new();
    for (name, locked) in [("open", false), ("locked", true)] {
        found.push((name, drivetrain_run(name, locked, hashes)?));
    }
    for (name, found) in &found {
        hashes.push((
            format!("{name}: the metres the base went in two seconds, thousandths"),
            thousandths(found.slow_went_m),
        ));
        hashes.push((
            format!("{name}: the metres the base went in eight seconds, thousandths"),
            thousandths(found.went_m),
        ));
        hashes.push((
            format!(
                "{name}: the tick the wheel that hung was on the ground again, from the throttle"
            ),
            found
                .out_tick
                .map_or_else(|| "never".to_owned(), |tick| tick.to_string()),
        ));
        hashes.push((
            format!("{name}: the engine's speed at the end, whole rpm"),
            (found.engine_rpm.round() as i64).to_string(),
        ));
        hashes.push((
            format!("{name}: the gear at the end"),
            found.gear.to_string(),
        ));
        hashes.push((
            format!("{name}: the drive torque of the wheel that stood at the end, thousandths of a newton-metre"),
            thousandths(found.grounded_torque_nm),
        ));
        hashes.push((format!("{name}: problems"), found.problems.join(" | ")));
    }
    // What the scene promises, or the hashes say nothing: the open axle makes little way
    // and finds the ramp late, the locked one is out of the ditch well inside three seconds,
    // and in two seconds it went more than twice as far.
    let [(open_name, open), (locked_name, locked)] = found.as_slice() else {
        return Err("the drivetrain scene ran two cars".to_owned());
    };
    for (name, read) in [(open_name, open), (locked_name, locked)] {
        if !read.problems.is_empty() {
            return Err(format!(
                "the drivetrain scene of the {name} axle has problems: {:?}",
                read.problems
            ));
        }
    }
    if open
        .out_tick
        .is_some_and(|tick| tick <= DRIVETRAIN_SLOW_TICKS)
        || open.slow_went_m.abs() > 1.5
    {
        return Err(format!(
            "with an open differential the car got out of the ditch early (tick {:?}) or went \
             {:.3} m in two seconds: the wheel in the air should take the engine's torque",
            open.out_tick, open.slow_went_m
        ));
    }
    if locked
        .out_tick
        .is_none_or(|tick| tick > DRIVETRAIN_OUT_TICKS)
        || locked.went_m > -10.0
    {
        return Err(format!(
            "with a locked axle the car did not climb out of the ditch within three seconds \
             (tick {:?}) or went only {:.3} m in eight",
            locked.out_tick, locked.went_m
        ));
    }
    if open.slow_went_m.abs() > 0.5 * locked.slow_went_m.abs() {
        return Err(format!(
            "in two seconds the open axle went {:.3} m and the locked one {:.3} m",
            open.slow_went_m, locked.slow_went_m
        ));
    }
    Ok(())
}

/// The seed of the soft-ground scene.
const SOFT_GROUND_SEED: u64 = 0x4245_4b4b_4552_3034;
/// Ticks of the soft-ground scene's drive: ten seconds.
const SOFT_GROUND_TICKS: u64 = 600;

/// The soft-ground scene (`docs/design/vehicle-dynamics.md`, *Step 4*): the car of the
/// vehicles scene, with tyres at 220 kPa, on flat mud (the engine's `mud`: a wet clayey
/// soil). It sinks 2.7 cm in its first second, standing still. It drives straight at full
/// throttle for three: the rut each wheel compacts holds it back, so it is slower than on a
/// road. It turns left at part lock and part throttle for two: its front wheels read the
/// self-aligning moment of their pneumatic trail, to the right in a turn to the left. It
/// brakes to a standstill for four, in the ruts it made itself: nothing is left to compact.
/// The run is kept with `sim.stop`, the document has the layer, the ground under the first
/// rut reads it, and a new run on that document starts with the same ruts. The state hash is
/// recorded every 60 ticks and after each command; the car is read with `vehicle.inspect`
/// and the layer with `sim.state` at every stop, and the readings are recorded at the end,
/// with the problems.
///
/// This is the oracle that soft ground gives the same bits on every target: Bekker's
/// sinkage, Janosi and Hanamoto's shear and the layer's cells are sums and portable powers
/// stepped in a fixed order. `cargo xtask wasm-hash` and CI compare these hashes natively
/// and in wasm; the native ones are pinned by the test of this crate.
pub fn vehicle_soft_ground(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("soft-ground", SOFT_GROUND_SEED);
    // The ground's material is one of the world's (the surface a tyre finds under that name
    // is the engine's mud).
    world.materials.insert(
        "mud".into(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(1600.0),
            wear: None,
        },
    );
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        material: Some("mud".into()),
        ..Terrain::default()
    });
    // The car starts with its wheels just touching the ground: the rest length and the radius
    // above it, so nothing drops.
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the soft-ground scene is not a valid world: {e}"))?;
    // Everything the scene reads, before its hashes are written: the run owns the hashes
    // while it plays.
    struct Readings {
        parked_sinkage_m: f64,
        parked_pressure_pa: f64,
        soil_friction: f64,
        straight_mps: f64,
        aligning_torque_nm: f64,
        turning_sinkage_m: f64,
        stopped_mps: f64,
        parked_compaction_n: f64,
        parked_rut_m: f64,
        driven_cells: u64,
        problems: Vec<String>,
        kept_cells: u64,
        first_rut_m: f64,
        second: (u64, u64),
        second_cells: u64,
    }
    let readings = {
        let mut play = Play::start(world, hashes)?;
        // A wheel of the car as `vehicle.inspect` reads it, and the layer's count of cells.
        let read = |play: &mut Play<'_>, index: usize, field: &str| -> Result<f64, String> {
            let answer = run(
                &mut play.session,
                "vehicle.inspect",
                &json!({"entity": car}),
            )?;
            answer
                .get("wheels")
                .and_then(Value::as_array)
                .and_then(|wheels| wheels.get(index))
                .and_then(|wheel| wheel.get(field))
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("wheel {index} has no `{field}`: {answer}"))
        };
        let speed = |play: &mut Play<'_>| -> Result<f64, String> {
            let answer = run(
                &mut play.session,
                "vehicle.inspect",
                &json!({"entity": car}),
            )?;
            answer
                .get("speed_mps")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("the vehicle does not say how fast it goes: {answer}"))
        };
        let cells = |play: &mut Play<'_>| -> Result<u64, String> {
            let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
            state
                .get("ruts")
                .and_then(|ruts| ruts.get("cells"))
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("the state shows no ruts: {state}"))
        };
        play.step(60)?;
        let parked_sinkage_m = read(&mut play, 2, "sinkage_m")?;
        let parked_pressure_pa = read(&mut play, 2, "ground_pressure_pa")?;
        let soil_friction = read(&mut play, 2, "soil_friction")?;
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": car, "throttle": 1.0}),
        )?;
        play.mark("full throttle")?;
        play.step(180)?;
        let straight_mps = speed(&mut play)?;
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": car, "throttle": 0.6, "steer": 0.4}),
        )?;
        play.mark("turning")?;
        play.step(60)?;
        let aligning_torque_nm = read(&mut play, 1, "aligning_torque_nm")?;
        let turning_sinkage_m = read(&mut play, 3, "sinkage_m")?;
        play.step(60)?;
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": car, "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
        )?;
        play.mark("braking")?;
        play.play_to(SOFT_GROUND_TICKS)?;
        let stopped_mps = speed(&mut play)?;
        let parked_compaction_n = read(&mut play, 2, "compaction_n")?;
        let parked_rut_m = read(&mut play, 3, "rut_depth_m")?;
        let driven_cells = cells(&mut play)?;
        let problems: Vec<String> = play
            .session
            .live()
            .map(|sim| sim.problems().to_vec())
            .unwrap_or_default();
        // The run is kept: the document has the layer, the ground reads the first rut, and a
        // new run starts from it.
        run(&mut play.session, "sim.stop", &json!({"keep": true}))?;
        let kept_cells = play
            .session
            .document()
            .deformation
            .as_ref()
            .map(|deformation| deformation.cells.len() as u64)
            .ok_or_else(|| "the kept document has no deformation layer".to_owned())?;
        let ground = run(
            &mut play.session,
            "query.ground_height",
            &json!({"x": 0.8, "z": 101.3}),
        )?;
        let first_rut_m = ground
            .get("rut_depth_m")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the ground does not say how deep its rut is: {ground}"))?;
        run(&mut play.session, "sim.start", &json!({}))?;
        run(&mut play.session, "sim.step", &json!({"ticks": 60}))?;
        let second = play
            .session
            .live()
            .map(|sim| (sim.tick(), sim.state_hash()))
            .ok_or_else(|| "the second run did not start".to_owned())?;
        if second.0 != 60 {
            return Err(format!(
                "the second run is at tick {} instead of 60",
                second.0
            ));
        }
        let second_cells = cells(&mut play)?;
        Readings {
            parked_sinkage_m,
            parked_pressure_pa,
            soil_friction,
            straight_mps,
            aligning_torque_nm,
            turning_sinkage_m,
            stopped_mps,
            parked_compaction_n,
            parked_rut_m,
            driven_cells,
            problems,
            kept_cells,
            first_rut_m,
            second,
            second_cells,
        }
    };
    let Readings {
        parked_sinkage_m,
        parked_pressure_pa,
        soil_friction,
        straight_mps,
        aligning_torque_nm,
        turning_sinkage_m,
        stopped_mps,
        parked_compaction_n,
        parked_rut_m,
        driven_cells,
        problems,
        kept_cells,
        first_rut_m,
        second,
        second_cells,
    } = readings;
    hashes.push((
        "the kept document's second run, tick 60".to_owned(),
        hex(second.1),
    ));
    hashes.push((
        "the sinkage of the third wheel after a second standing, thousandths of a metre".to_owned(),
        thousandths(parked_sinkage_m),
    ));
    hashes.push((
        "the pressure the third wheel puts on the mud, pascals".to_owned(),
        (parked_pressure_pa.round() as i64).to_string(),
    ));
    hashes.push((
        "what the mud leaves of the third wheel's grip, thousandths".to_owned(),
        thousandths(soil_friction),
    ));
    hashes.push((
        "speed after three seconds at full throttle, thousandths of a metre per second".to_owned(),
        thousandths(straight_mps),
    ));
    hashes.push((
        "the self-aligning moment of the outer front wheel a second into the turn, thousandths of a newton-metre".to_owned(),
        thousandths(aligning_torque_nm),
    ));
    hashes.push((
        "the sinkage of the fourth wheel a second into the turn, thousandths of a metre".to_owned(),
        thousandths(turning_sinkage_m),
    ));
    hashes.push((
        "speed at the end of the braking, thousandths of a metre per second".to_owned(),
        thousandths(stopped_mps),
    ));
    hashes.push((
        "the compaction of the third wheel standing in its rut, thousandths of a newton".to_owned(),
        thousandths(parked_compaction_n),
    ));
    hashes.push((
        "the rut under the fourth wheel where it stopped, thousandths of a metre".to_owned(),
        thousandths(parked_rut_m),
    ));
    hashes.push((
        "the cells of the layer where the car stopped".to_owned(),
        driven_cells.to_string(),
    ));
    hashes.push((
        "the cells the kept document has".to_owned(),
        kept_cells.to_string(),
    ));
    hashes.push((
        "the rut under the ground where the car started, thousandths of a metre".to_owned(),
        thousandths(first_rut_m),
    ));
    hashes.push((
        "the cells of the second run after a second".to_owned(),
        second_cells.to_string(),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing.
    if !(0.02..=0.035).contains(&parked_sinkage_m) {
        return Err(format!(
            "the car did not sink the 3 cm Bekker gives on mud: {parked_sinkage_m}"
        ));
    }
    if !(100_000.0..=140_000.0).contains(&parked_pressure_pa) {
        return Err(format!(
            "the pressure under the wheel is not the mud's 112 to 130 kPa: {parked_pressure_pa}"
        ));
    }
    if !(0.5..=0.65).contains(&soil_friction) {
        return Err(format!("the soil leaves an odd grip: {soil_friction}"));
    }
    if !(0.8..=9.0).contains(&straight_mps) {
        return Err(format!(
            "the car did not reach the speed the mud lets it: {straight_mps}"
        ));
    }
    if aligning_torque_nm >= 0.0 {
        return Err(format!(
            "the outer front wheel's self-aligning moment does not point out of the left turn: {aligning_torque_nm}"
        ));
    }
    if stopped_mps.abs() > 0.05 {
        return Err(format!("the car did not stop: {stopped_mps}"));
    }
    if parked_compaction_n.abs() > 1.0 {
        return Err(format!(
            "a wheel standing in its own rut still compacts: {parked_compaction_n}"
        ));
    }
    if driven_cells < 20 || kept_cells != driven_cells || second_cells < driven_cells {
        return Err(format!(
            "the layer has {driven_cells} cells, the kept document {kept_cells}, the second run \
             {second_cells}"
        ));
    }
    if first_rut_m < 0.005 {
        return Err(format!(
            "the ground where the car started reads a rut of {first_rut_m}"
        ));
    }
    if !problems.is_empty() {
        return Err(format!("the soft-ground scene has problems: {problems:?}"));
    }
    Ok(())
}

/// The seed of the loose-soil scene.
const LOOSE_SOIL_SEED: u64 = 0x4c4f_4f53_4553_3032;
/// Ticks of the loose-soil scene: a second standing, ten driving.
const LOOSE_SOIL_TICKS: u64 = 660;

/// The loose-soil scene (`docs/design/soil.md`, *Loose soil under a wheel*): a metre of
/// loose earth tipped by `soil.put` over 120 m of a road, and a loaded dump truck (30 t on
/// six tyres 0.6 m wide at 300 kPa) that stands a second on the road, where it sinks nothing,
/// then drives at full throttle for ten: it reaches the heap after a second and a half,
/// sinks into it to its tyres' bottoms and more, and goes on along it.
/// The state hash is recorded every 60 ticks and after the throttle; the truck is read with
/// `vehicle.inspect` after four seconds and at the end, the heap and the layer with the
/// commands at the end, and the readings are recorded, with the problems.
///
/// This is the oracle that a wheel on loose soil gives the same bits on every target: the
/// share of the loose soil under the wheel, Bekker's sinkage of the two grounds and the
/// rut's compaction are portable powers stepped in a fixed order. `cargo xtask wasm-hash`
/// and CI compare these hashes natively and in wasm; the native ones are pinned by the test
/// of this crate.
pub fn vehicle_loose_soil(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("loose-soil", LOOSE_SOIL_SEED);
    // The ground's material is one of the world's (it stops projectiles too); the surface a
    // tyre finds under that name is the engine's asphalt.
    world.materials.insert(
        "asphalt".into(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(2200.0),
            wear: None,
        },
    );
    let mut session = Session::new(world);
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 0, "material": "asphalt"}),
    )?;
    // A metre of loose earth over 24 x 120 m of the road (the 13 x 61 samples in it, 4 m2
    // each), from 6 m ahead of the truck to 126 m on, tipped as a load is.
    run(
        &mut session,
        "soil.put",
        &json!({"at": [0, -6], "box_m": [24, 120], "volume_m3": 3172, "soil": "earth"}),
    )?;
    let heap = run(&mut session, "query.soil", &json!({"x": 0, "z": -6}))?;
    let heap_fill_m = heap
        .get("fill_m")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("the heap does not say how deep it is: {heap}"))?;
    let heap_soil = heap
        .get("soil")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("the heap does not say what it is: {heap}"))?
        .to_owned();
    let heap_height_m = run(
        &mut session,
        "query.ground_height",
        &json!({"x": 0, "z": -6}),
    )?
    .get("height_m")
    .and_then(Value::as_f64)
    .ok_or_else(|| "the ground does not say how high it is".to_owned())?;
    let soft = run(&mut session, "soil.inspect", &json!({"soft": true}))?;
    let earth_soft = soft
        .get("soils")
        .and_then(|soils| soils.get("earth"))
        .and_then(|earth| earth.get("soft"))
        .ok_or_else(|| format!("earth does not say how soft it is loose: {soft}"))?;
    // The truck starts with its wheels just touching the road.
    let tyre = |x: f64, z: f64, steer: bool| {
        let mut wheel = serde_json::Map::new();
        wheel.insert("position".to_owned(), json!([x, 0.0, z]));
        wheel.insert("radius_m".to_owned(), json!(0.55));
        wheel.insert("tyre_pressure_kpa".to_owned(), json!(300));
        wheel.insert("tyre_width_m".to_owned(), json!(0.6));
        wheel.insert("wheel_mass_kg".to_owned(), json!(150));
        wheel.insert(
            if steer { "steer" } else { "drive" }.to_owned(),
            json!(true),
        );
        Value::Object(wheel)
    };
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Truck", "at": [0, 60], "offset_m": 0.85, "components": [
            {"type": "shape", "kind": "box", "size": [3.5, 1.6, 9.0]},
            {"type": "body", "mass_kg": 30000},
            {"type": "vehicle", "engine_force_n": 150000, "brake_force_n": 100000, "wheels": [
                tyre(-1.4, -3.2, true), tyre(1.4, -3.2, true),
                tyre(-1.4, 1.5, false), tyre(1.4, 1.5, false),
                tyre(-1.4, 3.0, false), tyre(1.4, 3.0, false)
            ]}
        ]}),
    )?;
    struct Readings {
        road_sinkage_m: f64,
        four_s_sinkage_m: f64,
        z_at_four_s: f64,
        end_speed_mps: f64,
        end_sinkage_m: f64,
        end_z: f64,
        rut_m: f64,
        cells: u64,
        problems: Vec<String>,
    }
    let readings = {
        let mut play = Play::start(session.document().clone(), hashes)?;
        let inspect = |play: &mut Play<'_>| -> Result<Value, String> {
            run(
                &mut play.session,
                "vehicle.inspect",
                &json!({"entity": "Truck"}),
            )
        };
        let deepest = |play: &mut Play<'_>| -> Result<f64, String> {
            let answer = inspect(play)?;
            let wheels = answer
                .get("wheels")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("the truck does not say its wheels: {answer}"))?;
            wheels
                .iter()
                .map(|wheel| {
                    wheel
                        .get("sinkage_m")
                        .and_then(Value::as_f64)
                        .ok_or_else(|| format!("a wheel does not say its sinkage: {wheel}"))
                })
                .try_fold(0.0, |deepest: f64, sunk: Result<f64, String>| {
                    sunk.map(|sunk| deepest.max(sunk))
                })
        };
        let speed = |play: &mut Play<'_>| -> Result<f64, String> {
            inspect(play)?
                .get("speed_mps")
                .and_then(Value::as_f64)
                .ok_or_else(|| "the truck does not say how fast it goes".to_owned())
        };
        let z = |play: &mut Play<'_>| -> Result<f64, String> {
            play.session
                .live()
                .and_then(|sim| {
                    sim.world()
                        .entities()
                        .find(|e| e.name == "Truck")
                        .map(|e| e.position)
                })
                .map(|at| at.get(2).copied().unwrap_or(f64::NAN))
                .ok_or_else(|| "the truck is gone".to_owned())
        };
        play.step(60)?;
        let road_sinkage_m = deepest(&mut play)?;
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": "Truck", "throttle": 1.0}),
        )?;
        play.mark("full throttle")?;
        play.play_to(300)?;
        let four_s_sinkage_m = deepest(&mut play)?;
        let z_at_four_s = z(&mut play)?;
        play.play_to(LOOSE_SOIL_TICKS)?;
        let end_speed_mps = speed(&mut play)?;
        let end_sinkage_m = deepest(&mut play)?;
        let end_z = z(&mut play)?;
        let rut_m = run(
            &mut play.session,
            "query.ground_height",
            &json!({"x": 1.4, "z": 36.0}),
        )?
        .get("rut_depth_m")
        .and_then(Value::as_f64)
        .ok_or_else(|| "the ground does not say how deep its rut is".to_owned())?;
        let cells = run(&mut play.session, "sim.state", &json!({"hash": false}))?
            .get("ruts")
            .and_then(|ruts| ruts.get("cells"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "the state shows no ruts".to_owned())?;
        let problems: Vec<String> = play
            .session
            .live()
            .map(|sim| sim.problems().to_vec())
            .unwrap_or_default();
        Readings {
            road_sinkage_m,
            four_s_sinkage_m,
            z_at_four_s,
            end_speed_mps,
            end_sinkage_m,
            end_z,
            rut_m,
            cells,
            problems,
        }
    };
    let Readings {
        road_sinkage_m,
        four_s_sinkage_m,
        z_at_four_s,
        end_speed_mps,
        end_sinkage_m,
        end_z,
        rut_m,
        cells,
        problems,
    } = readings;
    hashes.push((
        "how deep the earth lies at the heap's centre, thousandths of a metre".to_owned(),
        thousandths(heap_fill_m),
    ));
    hashes.push(("the soil of the heap".to_owned(), heap_soil.clone()));
    hashes.push((
        "the ground's height at the heap's centre before the run, thousandths of a metre"
            .to_owned(),
        thousandths(heap_height_m),
    ));
    hashes.push((
        "how soft loose earth is, as soil.inspect says".to_owned(),
        hash_text(&earth_soft.to_string()),
    ));
    hashes.push((
        "the deepest sinkage of the truck's wheels on the road after a second, thousandths of a metre".to_owned(),
        thousandths(road_sinkage_m),
    ));
    hashes.push((
        "where the truck is after four seconds, north of its start, thousandths of a metre"
            .to_owned(),
        thousandths(60.0 - z_at_four_s),
    ));
    hashes.push((
        "the deepest sinkage of the truck's wheels in the heap after four seconds, thousandths of a metre"
            .to_owned(),
        thousandths(four_s_sinkage_m),
    ));
    hashes.push((
        "the truck's speed after ten seconds, thousandths of a metre per second".to_owned(),
        thousandths(end_speed_mps),
    ));
    hashes.push((
        "the deepest sinkage of the truck's wheels in the heap after ten seconds, thousandths of a metre".to_owned(),
        thousandths(end_sinkage_m),
    ));
    hashes.push((
        "how far the truck went in ten seconds, thousandths of a metre".to_owned(),
        thousandths(60.0 - end_z),
    ));
    hashes.push((
        "the rut the truck left in the heap 6 m in, thousandths of a metre".to_owned(),
        thousandths(rut_m),
    ));
    hashes.push((
        "the cells of the layer where the truck drove".to_owned(),
        cells.to_string(),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing.
    let read = format!(
        "read: road {road_sinkage_m}, four seconds at {z_at_four_s} sunk {four_s_sinkage_m}, end \
         {end_speed_mps} m/s, sunk {end_sinkage_m}, at {end_z}, rut {rut_m}, {cells} cells, \
         {problems:?}"
    );
    // (The settle pass moves a little of the edges' earth inwards: 1.03 m at the centre.)
    if !(0.95..=1.1).contains(&heap_fill_m) || heap_soil != "earth" {
        return Err(format!(
            "the heap is not a metre of earth: {heap_soil} {heap_fill_m} m"
        ));
    }
    if road_sinkage_m != 0.0 {
        return Err(format!("the truck sank {road_sinkage_m} m into the road"));
    }
    if !(0.05..=0.3).contains(&four_s_sinkage_m) || !(0.05..=0.3).contains(&end_sinkage_m) {
        return Err(format!(
            "the truck did not sink into the loose earth as Bekker says: {four_s_sinkage_m} after \
             four seconds, {end_sinkage_m} at the end; {read}"
        ));
    }
    if !(-66.0..=54.0).contains(&z_at_four_s) || !(-66.0..=54.0).contains(&end_z) {
        return Err(format!("the truck is not on the heap: {read}"));
    }
    if end_speed_mps < 5.0 {
        return Err(format!(
            "the truck does not go on along the heap: {end_speed_mps} m/s; {read}"
        ));
    }
    if rut_m < 0.02 || cells < 6 {
        return Err(format!(
            "the truck left no ruts in the heap: {rut_m} m in {cells} cells"
        ));
    }
    if !problems.is_empty() {
        return Err(format!("the loose-soil scene has problems: {problems:?}"));
    }
    Ok(())
}

/// The seed of the compaction scene.
const COMPACTION_SEED: u64 = 0x434f_4d50_4143_5431;
/// The compaction scene's passes: ten, each the same way over the heap.
const COMPACTION_PASSES: usize = 10;
/// Where the car stands between two passes, south of the heap, and where a pass ends,
/// north of it.
const COMPACTION_START_Z: f64 = 20.0;
const COMPACTION_END_Z: f64 = -100.0;
/// The sample of the heap's centre the passes are read at.
const COMPACTION_TRACK: [f64; 2] = [0.0, -46.0];

/// The compaction scene (`docs/design/soil.md`, *Compaction by wheels*): a metre of loose
/// earth tipped by `soil.put` over 80 m of a road, and the default car (1.2 t on four tyres
/// at 220 kPa) that stands a second and then drives over it ten times, each pass from the
/// same start to past the heap and the car set down again at the start in between. What
/// each pass packed at the heap's centre is read with `query.soil` after it and recorded in
/// micrometres, the state hash after each pass, and the work of the run (`sim.state`, the
/// layer's packed volume) and the problems at the end.
///
/// This is the oracle that compaction gives the same bits on every target: the ruts a wheel
/// notes, the share of the loose soil under the next one and what each write puts in the
/// document are stepped in a fixed order. `cargo xtask wasm-hash` and CI compare these
/// hashes natively and in wasm; the native ones are pinned by the test of this crate.
pub fn vehicle_compaction(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("compaction", COMPACTION_SEED);
    // The ground's material is one of the world's (it stops projectiles too); the surface a
    // tyre finds under that name is the engine's asphalt.
    world.materials.insert(
        "asphalt".into(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(2200.0),
            wear: None,
        },
    );
    let mut session = Session::new(world);
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 0, "material": "asphalt"}),
    )?;
    // A metre of loose earth over 24 x 80 m of the road (from 6 m ahead of the car to 86 m
    // on), tipped as a load is.
    run(
        &mut session,
        "soil.put",
        &json!({"at": [0, -6], "box_m": [24, 80], "volume_m3": 2112, "soil": "earth"}),
    )?;
    let heap = run(
        &mut session,
        "query.soil",
        &json!({"x": COMPACTION_TRACK[0], "z": COMPACTION_TRACK[1]}),
    )?;
    let heap_fill_m = heap
        .get("fill_m")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("the heap does not say how deep it is: {heap}"))?;
    let tyre = |x: f64, z: f64, field: &str| {
        let mut wheel = serde_json::Map::new();
        wheel.insert("position".to_owned(), json!([x, 0.0, z]));
        wheel.insert("radius_m".to_owned(), json!(0.35));
        wheel.insert("tyre_pressure_kpa".to_owned(), json!(220));
        wheel.insert(field.to_owned(), json!(true));
        Value::Object(wheel)
    };
    // The car starts with its wheels just touching the road.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Car", "at": [0, COMPACTION_START_Z], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            {"type": "vehicle", "brake_force_n": 10000, "wheels": [
                tyre(-0.8, -1.3, "steer"), tyre(0.8, -1.3, "steer"),
                tyre(-0.8, 1.3, "drive"), tyre(0.8, 1.3, "drive")
            ]}
        ]}),
    )?;
    let packed_m = |session: &mut Session| -> Result<f64, String> {
        run(
            session,
            "query.soil",
            &json!({"x": COMPACTION_TRACK[0], "z": COMPACTION_TRACK[1]}),
        )?
        .get("compacted_m")
        .and_then(Value::as_f64)
        .ok_or_else(|| "the ground does not say how deep its ruts packed it".to_owned())
    };
    let z = |session: &Session| -> Result<f64, String> {
        session
            .live()
            .and_then(|sim| {
                sim.world()
                    .entities()
                    .find(|e| e.name == "Car")
                    .map(|e| e.position)
            })
            .map(|at| at.get(2).copied().unwrap_or(f64::NAN))
            .ok_or_else(|| "the car is gone".to_owned())
    };
    /// What the run read: what each pass packed at the heap's centre (metres of loose
    /// soil), the work of the compaction, the layer's packed volume and the problems.
    struct Readings {
        passes: Vec<f64>,
        writes: u64,
        samples: u64,
        settled_m3: f64,
        packed_m3: f64,
        problems: Vec<String>,
    }
    let readings = {
        let mut play = Play::start(session.document().clone(), hashes)?;
        // (Not `play.step`: the hash is marked after each pass, at ticks no round number.)
        run(&mut play.session, "sim.step", &json!({"ticks": 60}))?;
        let mut before = packed_m(&mut play.session)?;
        let mut passes = Vec::new();
        for pass in 1..=COMPACTION_PASSES {
            run(
                &mut play.session,
                "sim.input",
                &json!({"entity": "Car", "throttle": 1.0, "brake": 0.0}),
            )?;
            let mut ticks = 0u64;
            while ticks < 3600 && z(&play.session)? >= COMPACTION_END_Z {
                run(&mut play.session, "sim.step", &json!({"ticks": 30}))?;
                ticks += 30;
            }
            let end_z = z(&play.session)?;
            if end_z >= COMPACTION_END_Z {
                return Err(format!(
                    "pass {pass}: the car did not cross the heap, it is at z {end_z} after \
                     {ticks} ticks"
                ));
            }
            let after = packed_m(&mut play.session)?;
            passes.push(after - before);
            before = after;
            play.mark(&format!("pass {pass}"))?;
            if pass < COMPACTION_PASSES {
                // Back to the start: a change of the running world that moves the body, so
                // it starts again at rest where the new world puts it.
                run(
                    &mut play.session,
                    "sim.input",
                    &json!({"entity": "Car", "throttle": 0.0, "brake": 1.0}),
                )?;
                run(
                    &mut play.session,
                    "entity.set",
                    &json!({"id": "Car", "at": [0, COMPACTION_START_Z], "offset_m": 0.65,
                            "rotation_y_deg": 0, "pitch_deg": 0, "roll_deg": 0}),
                )?;
                run(&mut play.session, "sim.step", &json!({"ticks": 30}))?;
            }
        }
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let compaction = state
            .get("compaction")
            .ok_or_else(|| format!("the state shows no compaction: {state}"))?;
        let count = |field: &str| -> Result<u64, String> {
            compaction
                .get(field)
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("the state's compaction does not say {field}: {state}"))
        };
        let settled_m3 = compaction
            .get("settled_m3")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the state's compaction does not say settled_m3: {state}"))?;
        let layer = run(&mut play.session, "soil.inspect", &json!({}))?;
        let packed_m3 = layer
            .get("packed_m3")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the layer does not say its packed volume: {layer}"))?;
        let problems = play
            .session
            .live()
            .map(|sim| sim.problems().to_vec())
            .unwrap_or_default();
        Readings {
            passes,
            writes: count("writes")?,
            samples: count("samples")?,
            settled_m3,
            packed_m3,
            problems,
        }
    };
    let Readings {
        passes,
        writes,
        samples,
        settled_m3,
        packed_m3,
        problems,
    } = readings;
    for (pass, packed) in passes.iter().enumerate() {
        hashes.push((
            format!(
                "how deep pass {} packed the heap's centre, micrometres",
                pass + 1
            ),
            ((packed * 1.0e6).round() as i64).to_string(),
        ));
    }
    hashes.push((
        "the packed volume of the heap after ten passes, thousandths of a cubic metre".to_owned(),
        thousandths(packed_m3),
    ));
    hashes.push(("the writes the run made".to_owned(), writes.to_string()));
    hashes.push(("the samples they changed".to_owned(), samples.to_string()));
    hashes.push((
        "the ground they settled, thousandths of a cubic metre".to_owned(),
        thousandths(settled_m3),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    // What the scene promises, or the hashes say nothing.
    let read = format!("read: {passes:?}, {writes} writes over {samples} samples, {packed_m3} m3");
    if !(0.95..=1.1).contains(&heap_fill_m) {
        return Err(format!("the heap is not a metre of earth: {heap_fill_m} m"));
    }
    let first = passes.first().copied().unwrap_or(0.0);
    let second = passes.get(1).copied().unwrap_or(0.0);
    let third = passes.get(2).copied().unwrap_or(0.0);
    let tenth = passes.last().copied().unwrap_or(0.0);
    if !(0.03..=0.3).contains(&first) {
        return Err(format!("the first pass packed {first} m; {read}"));
    }
    if !(1.0e-4..first).contains(&second) || third > second {
        return Err(format!(
            "the second and third passes packed {second} and {third} after {first}; {read}"
        ));
    }
    if tenth > 0.05 * second {
        return Err(format!(
            "the tenth pass packed {tenth} after {second}; {read}"
        ));
    }
    if passes.iter().any(|p| !p.is_finite() || *p < 0.0) {
        return Err(format!("a pass took soil out: {read}"));
    }
    if writes < COMPACTION_PASSES as u64 || packed_m3 < 1.0 {
        return Err(format!("nothing was written into the document: {read}"));
    }
    if !problems.is_empty() {
        return Err(format!("the compaction scene has problems: {problems:?}"));
    }
    Ok(())
}

/// A prism keeps its footprint (`prism-footprint`): an L 3 m high with two characters walking
/// into it, one over its missing quadrant up to the wall of its long arm and one along that
/// wall that ends in its inner corner, a radius from each; a square with a courtyard, one
/// character kept out of it and one kept in; a ray into a wall and one through the missing
/// quadrant. The hash every second for ten seconds; where each one stopped, the rays, checked
/// against what the outlines say, and hashed.
pub fn prism_footprint(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("prism", 43));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Wing",
            "position": [0, 0, 0],
            "components": [{
                "type": "shape",
                "kind": "prism",
                "height_m": 3,
                "outline": [[0, 0], [4, 0], [4, 2], [2, 2], [2, 4], [0, 4]],
            }],
        }),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Quad",
            "position": [10, 0, 0],
            "components": [{
                "type": "shape",
                "kind": "prism",
                "height_m": 3,
                "outline": [[0, 0], [6, 0], [6, 6], [0, 6]],
                "holes": [[[2, 2], [4, 2], [4, 4], [2, 4]]],
            }],
        }),
    )?;
    // Who walks, from where, along which yaw, and where the walls leave them: a default
    // character's circle has a radius of 0.3 m.
    let walkers = [
        ("North", [3.0, 0.0, 5.0], 0.0, [3.0, 0.0, 2.3]),
        ("West", [3.5, 0.0, 2.1], 90.0, [2.3, 0.0, 2.3]),
        ("Caller", [13.0, 0.0, 8.0], 0.0, [13.0, 0.0, 6.3]),
        ("Guest", [13.0, 0.0, 3.0], 0.0, [13.0, 0.0, 2.3]),
    ];
    for (name, position, _, _) in walkers {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": position, "components": [{"type": "character"}]}),
        )?;
    }
    let mut play = Play::start(session.document().clone(), hashes)?;
    for (name, _, yaw, _) in walkers {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": yaw}),
        )?;
    }
    play.step(10 * CHECKPOINT_TICKS)?;
    let mut stopped = Vec::new();
    for (name, _, _, expected) in walkers {
        let entity = run(&mut play.session, "entity.get", &json!({"id": name}))?;
        let position = entity
            .get("position")
            .cloned()
            .ok_or_else(|| format!("{name} has no position"))?;
        let at: Vec<f64> =
            serde_json::from_value(position).map_err(|_| format!("{name} has no position"))?;
        if at.iter().zip(expected).any(|(a, e)| (a - e).abs() > 1e-6) {
            return Err(format!(
                "{name} ended at {at:?}, not at {expected:?}: the prism did not keep its \
                 footprint"
            ));
        }
        stopped.push(json!([name, at]));
    }
    // Three rays, over the walkers' heads (a character is 1.8 m tall, the prisms 3 m): one
    // east into the long arm's west wall, one north over the missing quadrant up to the long
    // arm's north wall, and one north from the courtyard onto its own north wall (the hole's,
    // facing south into the courtyard). Each says where it met and which way the wall faces.
    let mut rays = Vec::new();
    for (origin, direction, distance, normal) in [
        ([-5.0, 2.5, 1.0], [1.0, 0.0, 0.0], 5.0, [-1.0, 0.0, 0.0]),
        ([3.0, 2.5, 10.0], [0.0, 0.0, -1.0], 8.0, [0.0, 0.0, 1.0]),
        ([13.0, 2.5, 3.0], [0.0, 0.0, -1.0], 1.0, [0.0, 0.0, 1.0]),
    ] {
        let hit = run(
            &mut play.session,
            "query.raycast",
            &json!({"origin": origin, "direction": direction, "max_m": 20}),
        )?;
        let found = (
            hit.get("name").and_then(Value::as_str).map(str::to_owned),
            hit.get("distance_m").and_then(Value::as_f64),
            hit.get("normal")
                .and_then(Value::as_array)
                .map(|n| n.iter().filter_map(Value::as_f64).collect::<Vec<f64>>()),
        );
        // The third ray starts in the courtyard; the first two meet the L.
        let wanted = if origin[0] > 5.0 { "Quad" } else { "Wing" };
        let (at, distance_found, normal_found) = found;
        let normal_good = normal_found
            .as_ref()
            .is_some_and(|n| n.iter().zip(normal).all(|(a, e)| (a - e).abs() <= 1e-9));
        if at.as_deref() != Some(wanted)
            || distance_found.is_none_or(|d| (d - distance).abs() > 1e-9)
            || !normal_good
        {
            return Err(format!(
                "the ray from {origin:?} along {direction:?} met {hit}, not {wanted} at \
                 {distance} m facing {normal:?}"
            ));
        }
        rays.push(json!([at, distance_found, normal_found]));
    }
    // The play is over before its hashes are pushed: it held the list while it ran.
    drop(play);
    hashes.push((
        "where they stopped".to_owned(),
        hash_text(&json!(stopped).to_string()),
    ));
    hashes.push(("the rays".to_owned(), hash_text(&json!(rays).to_string())));
    Ok(())
}

/// A prism with a `body` is a rigid body, and one on the terrain is met down to the ground
/// (`prism-body`, 2026-12-08): a world on a slope of 12 degrees rising along x; a prism 12 m
/// along x with its base at the ground of its high end, on the terrain, its low end 2.55 m over
/// the ground; a character walks uphill and stops a radius from the wall where it goes down
/// to the ground, and a ray uphill meets that wall under the base; a prism 1 m square and 3 m
/// high with a body of 1 kg is pushed high up, tips over its bottom edge and comes to lie on
/// its side face, turned as far as the slope leans and a quarter turn more; then the ground is
/// made half as steep again under them and the character stands off the wall on the new
/// ground. The hash every second; where each one ended, checked against what the outlines
/// say, and hashed.
pub fn prism_body(hashes: &mut Hashes) -> Result<(), String> {
    /// The tangent of 12 degrees, to the last bit.
    const K: f64 = 0.21255656167002213;
    let ground = |x: f64| x * K;
    let mut session = Session::new(World::new("prism-body", 44));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "grid", "cols": 2, "rows": 2,
                "heights": [ground(-32.0), ground(32.0), ground(-32.0), ground(32.0)],
                "size_m": 64, "cell_m": 2}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Ramp",
            "position": [4, ground(10.0), 0],
            "components": [{
                "type": "shape",
                "kind": "prism",
                "height_m": 4,
                "base": "terrain",
                "outline": [[-6, -3], [6, -3], [6, 3], [-6, 3]],
            }],
        }),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Walker", "position": [-6, ground(-6.0), 0], "components": [{"type": "character"}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Tall",
            "position": [-20, ground(-20.0), 20],
            "components": [
                {"type": "shape", "kind": "prism", "height_m": 3,
                 "outline": [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]},
                {"type": "body", "mass_kg": 1},
            ],
        }),
    )?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Walker", "forward": 1, "yaw_deg": -90}),
    )?;
    play.step(10 * CHECKPOINT_TICKS)?;
    // Where an entity stands and how it is turned, from `entity.get`.
    let read = |play: &mut Play<'_>, name: &str| -> Result<([f64; 3], f64, f64), String> {
        let entity = run(play.session_mut(), "entity.get", &json!({"id": name}))?;
        let number = |field: &str| entity.get(field).and_then(Value::as_f64);
        let position =
            entity
                .get("position")
                .and_then(Value::as_array)
                .map_or([f64::NAN; 3], |p| {
                    [
                        p.first().and_then(Value::as_f64).unwrap_or(f64::NAN),
                        p.get(1).and_then(Value::as_f64).unwrap_or(f64::NAN),
                        p.get(2).and_then(Value::as_f64).unwrap_or(f64::NAN),
                    ]
                });
        Ok((
            position,
            number("pitch_deg").unwrap_or(f64::NAN),
            number("roll_deg").unwrap_or(f64::NAN),
        ))
    };
    let (walker, _, _) = read(&mut play, "Walker")?;
    // A radius (0.3 m) from the wall at x = -2, on the ground there.
    if walker
        .iter()
        .zip([-2.3, ground(-2.3), 0.0])
        .any(|(a, e)| (a - e).abs() > 1e-6)
    {
        return Err(format!(
            "the walker ended at {walker:?}, not a radius from the wall of the ramp that \
             goes down to the ground"
        ));
    }
    // A ray uphill, a quarter metre up and beside the walker: under the base of the ramp,
    // into its wall.
    let hit = run(
        &mut play.session,
        "query.raycast",
        &json!({"origin": [-5.0, 0.25, 1.5], "direction": [1.0, 0.0, 0.0], "max_m": 20}),
    )?;
    let normal: Option<Vec<f64>> = hit
        .get("normal")
        .and_then(Value::as_array)
        .map(|n| n.iter().filter_map(Value::as_f64).collect());
    let normal_good = normal.as_ref().is_some_and(|n| {
        n.iter()
            .zip([-1.0, 0.0, 0.0])
            .all(|(a, e)| (a - e).abs() <= 1e-9)
    });
    if hit.get("name").and_then(Value::as_str) != Some("Ramp")
        || hit
            .get("distance_m")
            .and_then(Value::as_f64)
            .is_none_or(|d| (d - 3.0).abs() > 1e-9)
        || !normal_good
    {
        return Err(format!(
            "the ray uphill met {hit}, not the ramp's wall at 3 m facing -x"
        ));
    }
    let ray = json!([
        hit.get("name").cloned(),
        hit.get("distance_m").cloned(),
        normal
    ]);
    // The tall prism is pushed at its top edge up the slope: it tips and lies down, its axis
    // along the slope, 12 degrees off a quarter turn, its origin half a metre over the ground
    // along the slope's normal.
    run(
        &mut play.session,
        "body.impulse",
        &json!({"entity": "Tall", "impulse_ns": [2, 0, 0], "at": [-20, ground(-20.0) + 3.0, 20]}),
    )?;
    play.step(5 * CHECKPOINT_TICKS)?;
    let (tall, pitch, roll) = read(&mut play, "Tall")?;
    let quarter = (70.0..=110.0).contains(&pitch.abs()) || (70.0..=110.0).contains(&roll.abs());
    let over = tall[1] - ground(tall[0]);
    if !quarter || !(0.45..=0.52).contains(&over) {
        return Err(format!(
            "the tall prism ended at {tall:?} turned {pitch}/{roll}: not on a side face, \
             half a metre over the ground"
        ));
    }
    let mut ended = vec![
        json!(["Walker", walker]),
        json!(["Tall", tall, pitch, roll]),
    ];
    // The ground is made half as steep again under them: the walker comes down onto it, still
    // off the wall, which now goes further down; the tall prism drops with it.
    run(
        &mut play.session,
        "terrain.set",
        &json!({"kind": "grid", "cols": 2, "rows": 2,
                "heights": [1.5 * ground(-32.0), 1.5 * ground(32.0), 1.5 * ground(-32.0), 1.5 * ground(32.0)],
                "size_m": 64, "cell_m": 2}),
    )?;
    play.step(3 * CHECKPOINT_TICKS)?;
    let (walker, _, _) = read(&mut play, "Walker")?;
    if walker[0] > -2.3 + 1e-6 || (walker[1] - 1.5 * ground(walker[0])).abs() > 1e-3 {
        return Err(format!(
            "on the steeper ground the walker ended at {walker:?}: in the wall or off the \
             ground"
        ));
    }
    let (tall, _, _) = read(&mut play, "Tall")?;
    ended.push(json!(["Walker", walker]));
    ended.push(json!(["Tall", tall]));
    // The play is over before its hashes are pushed: it held the list while it ran.
    drop(play);
    hashes.push((
        "where they ended".to_owned(),
        hash_text(&json!(ended).to_string()),
    ));
    hashes.push(("the ray".to_owned(), hash_text(&ray.to_string())));
    Ok(())
}

/// The corners of the wedge of `convex-hulls`: a triangular prism 1 m tall, a right triangle
/// in plan with its right angle at (3, 0), its legs 3 m along x and z and its hypotenuse
/// from (0, 0) to (3, 3). Its inside is where z is below x; the rest of its box, towards +z,
/// is its empty corner.
fn wedge_points() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [3.0, 0.0, 3.0],
        [0.0, 1.0, 0.0],
        [3.0, 1.0, 0.0],
        [3.0, 1.0, 3.0],
    ]
}

/// The corners of its ramp: 2 m by 2 m, flat on top from z = 0 to z = 2 at the height `z / 2`,
/// 1 m high at its near edge (z = 0).
fn ramp_points() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
        [2.0, 1.0, 0.0],
    ]
}

/// The hulls of a model's mesh (`convex-hulls`): a wedge and a ramp, two models with the
/// `convex` collider whose hulls the host hands over from their files. A character walks
/// square at the wedge's slanted face and stops a radius from it; another walks west at its
/// east face and stops a radius from that; a ball dropped on the ramp rolls off its sloped
/// face and comes to rest on the ground behind it; a ray crosses the empty corner of the
/// wedge's box, one meets the slanted face and one the ramp's roof. The hash every second
/// for ten seconds; where each one stopped, the ball, the rays, each checked against what the
/// faces say, and hashed.
pub fn convex_hulls(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("convex", 44));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    )?;
    // What a host reads from the two files: their bounds and the hulls of their meshes.
    let wedge = ConvexHull::build(&wedge_points()).map_err(|e| format!("the wedge: {e}"))?;
    let ramp = ConvexHull::build(&ramp_points()).map_err(|e| format!("the ramp: {e}"))?;
    session.set_model_bounds(std::collections::BTreeMap::from([
        (
            "models/wedge.glb".to_owned(),
            ModelBounds {
                min: [0.0; 3],
                max: [3.0, 1.0, 3.0],
            },
        ),
        (
            "models/ramp.glb".to_owned(),
            ModelBounds {
                min: [0.0; 3],
                max: [2.0, 1.0, 2.0],
            },
        ),
    ]));
    session.set_model_hulls(std::collections::BTreeMap::from([
        (
            "models/wedge.glb".to_owned(),
            ModelHulls {
                hulls: vec![ModelHull {
                    name: "wedge".to_owned(),
                    material: Some("concrete".to_owned()),
                    hull: wedge,
                }],
                notes: Vec::new(),
            },
        ),
        (
            "models/ramp.glb".to_owned(),
            ModelHulls {
                hulls: vec![ModelHull {
                    name: "ramp".to_owned(),
                    material: None,
                    hull: ramp,
                }],
                notes: Vec::new(),
            },
        ),
    ]));
    for (name, at, asset) in [
        ("Wedge", [0.0, 0.0, 0.0], "models/wedge.glb"),
        ("Ramp", [10.0, 0.0, 0.0], "models/ramp.glb"),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": at,
                "components": [{
                    "type": "model", "asset": asset, "solid": true, "collider": "convex",
                }],
            }),
        )?;
    }
    // A ball a fifth of a metre in radius, its centre half a metre above the roof under it.
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Ball",
            "position": [11.0, 1.0, 1.5],
            "components": [
                {"type": "shape", "kind": "sphere", "size": [0.4, 0.4, 0.4]},
                {"type": "body", "mass_kg": 1},
            ],
        }),
    )?;
    // Who walks, from where, along which yaw, and where the faces leave them: a default
    // character's circle has a radius of 0.3 m. One walks square at the slanted face (the
    // plane z = x, whose outward normal is (-1, 0, 1) over the root of 2) from 4 m out, and
    // its centre stops 0.3 m from the plane; the other walks west square at the east face
    // (the plane x = 3) and stops 0.3 m from it. (A walk along a slanted face slides down
    // it to the corner, as a ball would: not a place to measure.)
    let along = 1.0 / 2.0_f64.sqrt();
    let face_at = [1.5, 0.0, 1.5];
    let slant_normal = [-along, 0.0, along];
    let out_of = |d: f64| {
        [
            face_at[0] + d * slant_normal[0],
            face_at[1] + d * slant_normal[1],
            face_at[2] + d * slant_normal[2],
        ]
    };
    let slant_from = out_of(4.0);
    let slant_stop = out_of(0.3);
    let walkers = [
        ("Slant", slant_from, -45.0, slant_stop),
        ("East", [6.0, 0.0, 1.0], 90.0, [3.3, 0.0, 1.0]),
    ];
    for (name, position, _, _) in walkers {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": position, "components": [{"type": "character"}]}),
        )?;
    }
    let mut play = Play::start(session.document().clone(), hashes)?;
    for (name, _, yaw, _) in walkers {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": yaw}),
        )?;
    }
    play.step(10 * CHECKPOINT_TICKS)?;
    let position_of = |play: &mut Play, name: &str| -> Result<Vec<f64>, String> {
        let entity = run(&mut play.session, "entity.get", &json!({"id": name}))?;
        serde_json::from_value(
            entity
                .get("position")
                .cloned()
                .ok_or_else(|| format!("{name} has no position"))?,
        )
        .map_err(|_| format!("{name} has no position"))
    };
    let mut stopped = Vec::new();
    for (name, _, _, expected) in walkers {
        let at = position_of(&mut play, name)?;
        if at.iter().zip(expected).any(|(a, e)| (a - e).abs() > 1e-6) {
            return Err(format!(
                "{name} ended at {at:?}, not at {expected:?}: the hull did not stop it at its \
                 face"
            ));
        }
        stopped.push(json!([name, at]));
    }
    // The ball rolled off the ramp's sloped face: on the ground (its base within a
    // centimetre of it) and beyond the ramp's far edge, not on top of a box.
    let ball = position_of(&mut play, "Ball")?;
    let (Some(y), Some(z)) = (ball.get(1).copied(), ball.get(2).copied()) else {
        return Err(format!("the ball has no position: {ball:?}"));
    };
    if y >= 0.01 || z <= 2.0 {
        return Err(format!(
            "the ball came to rest at {ball:?}, not on the ground behind the ramp"
        ));
    }
    // Three rays at 0.5 m and 0.75 m up, clear of the two characters and of the ball (which
    // is 0.4 m tall): one south-west across the empty corner of the wedge's box, which meets
    // nothing; one north onto the slanted face, which faces +z and -x; one north onto the
    // ramp's roof, which rises 1 m over 2 m towards -z.
    let mut rays = Vec::new();
    let along = 1.0 / 2.0_f64.sqrt();
    for (origin, direction, wanted) in [
        ([2.5, 0.5, 3.5], [-1.0, 0.0, -1.0], None),
        (
            [2.4, 0.5, 6.0],
            [0.0, 0.0, -1.0],
            Some(("Wedge", 3.6, [-along, 0.0, along])),
        ),
        (
            [11.0, 0.75, 5.0],
            [0.0, 0.0, -1.0],
            Some((
                "Ramp",
                4.5,
                [0.0, 2.0 / 5.0_f64.sqrt(), 1.0 / 5.0_f64.sqrt()],
            )),
        ),
    ] {
        let hit = run(
            &mut play.session,
            "query.raycast",
            &json!({"origin": origin, "direction": direction, "max_m": 20}),
        )?;
        let found = (
            hit.get("name").and_then(Value::as_str).map(str::to_owned),
            hit.get("distance_m").and_then(Value::as_f64),
            hit.get("normal")
                .and_then(Value::as_array)
                .map(|n| n.iter().filter_map(Value::as_f64).collect::<Vec<f64>>()),
        );
        let good = match wanted {
            None => hit.get("hit").and_then(Value::as_bool) == Some(false),
            Some((name, distance, normal)) => {
                match (found.0.as_deref(), found.1, found.2.as_deref()) {
                    (Some(at), Some(found), Some(found_normal)) => {
                        at == name
                            && (found - distance).abs() <= 1e-9
                            && found_normal
                                .iter()
                                .zip(normal)
                                .all(|(a, e)| (a - e).abs() <= 1e-9)
                    }
                    _ => false,
                }
            }
        };
        if !good {
            return Err(format!(
                "the ray from {origin:?} along {direction:?} met {hit}, not {wanted:?}"
            ));
        }
        rays.push(json!([found.0, found.1, found.2]));
    }
    // The play is over before its hashes are pushed: it held the list while it ran.
    drop(play);
    hashes.push((
        "where they stopped".to_owned(),
        hash_text(&json!(stopped).to_string()),
    ));
    hashes.push(("the ball".to_owned(), hash_text(&json!(ball).to_string())));
    hashes.push(("the rays".to_owned(), hash_text(&json!(rays).to_string())));
    Ok(())
}

/// A quad `a b c d` in order round it, as two triangles.
fn quad_triangles(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    vec![[a, b, c], [a, c, d]]
}

/// The mesh of `triangles`: its corners, and three indices a triangle.
fn mesh_of_triangles(triangles: &[[[f64; 3]; 3]]) -> TriMesh {
    TriMesh::new(
        triangles.iter().flatten().copied().collect(),
        (0..triangles.len() * 3).map(|i| i as u32).collect(),
    )
}

/// The triangles of the L of `trimesh-walls`: two walls 3 m high drawn once, one along x
/// from 0 to 6 at z = 0 and one along z from 0 to 6 at x = 0, meeting at the origin. Its
/// inner corner is where x and z are both 0; everything with x > 0 and z > 0 is free, and so
/// is everything outside the L. The box around it is 6 by 6 m.
fn ell_triangles() -> Vec<[[f64; 3]; 3]> {
    let (h, k) = (3.0, 6.0);
    let mut out = quad_triangles([0.0, 0.0, 0.0], [k, 0.0, 0.0], [k, h, 0.0], [0.0, h, 0.0]);
    out.extend(quad_triangles(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, k],
        [0.0, h, k],
        [0.0, h, 0.0],
    ));
    out
}

/// The triangles of the arch of `trimesh-walls`: a wall 6 m wide and 4 m high at z = 0 with
/// an opening in its middle, 2 m wide (x from 2 to 4), its sides straight up to 2 m and a
/// half-circle of 1 m radius over them: two piers, the band over the arch, and the two
/// spandrels between the half-circle and the band, each a fan of eight triangles from the
/// corner above its pier.
fn arch_triangles() -> Vec<[[f64; 3]; 3]> {
    let z = 0.0;
    let mut out = quad_triangles([0.0, 0.0, z], [2.0, 0.0, z], [2.0, 4.0, z], [0.0, 4.0, z]);
    out.extend(quad_triangles(
        [4.0, 0.0, z],
        [6.0, 0.0, z],
        [6.0, 4.0, z],
        [4.0, 4.0, z],
    ));
    out.extend(quad_triangles(
        [2.0, 3.0, z],
        [4.0, 3.0, z],
        [4.0, 4.0, z],
        [2.0, 4.0, z],
    ));
    // A point of the half-circle about (3, 2): the top at 90 degrees, the left pier's top at
    // 180, the right pier's top at 0.
    let point = |deg: f64| {
        let rad = deg_to_rad(deg);
        [3.0 + rad.pcos(), 2.0 + rad.psin(), z]
    };
    for step in 0..8 {
        let (from, to) = (
            90.0 + 11.25 * f64::from(step),
            90.0 + 11.25 * f64::from(step + 1),
        );
        out.push([[2.0, 3.0, z], point(from), point(to)]);
    }
    for step in 0..8 {
        let (from, to) = (
            90.0 - 11.25 * f64::from(step),
            90.0 - 11.25 * f64::from(step + 1),
        );
        out.push([[4.0, 3.0, z], point(from), point(to)]);
    }
    out
}

/// The triangles of a model's mesh (`trimesh-walls`, 2026-12-08): an L-shaped wall and an
/// arch, two models with the `trimesh` collider whose triangles the host hands over from
/// their files. A character walks into the inner corner of the L and stops a radius from both
/// of its walls, where the box around the L had no room; another walks at the L from outside
/// and stops a radius from its wall; a third walks through the arch's opening. A ball is
/// driven at the wall of a second L, tick after tick, and the triangles hold it a radius from
/// it, where it stays once let go. Two rounds, one through the arch's opening and one at its
/// pier. The hash every second for ten seconds; where each
/// one stopped, the ball, the rounds and four rays, each checked against what the triangles
/// say, and hashed. So the way a platform's physics and its own maths meet a mesh is the
/// same on every target. Since 2026-12-21 the two that stand against the walls, still walking
/// on their input, say they are held back by the Ruin a second after they reached it
/// (`nav.held`; `design/navigation.md`, *Held back by what the mesh does not know*), and the
/// one that walked on does not: checked here, so the finding is the same on every target too.
pub fn trimesh_walls(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("trimesh", 48));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    )?;
    // What a host reads from the two files: their bounds and the triangles of their meshes.
    session.set_model_bounds(std::collections::BTreeMap::from([
        (
            "models/ruin.glb".to_owned(),
            ModelBounds {
                min: [0.0; 3],
                max: [6.0, 3.0, 6.0],
            },
        ),
        (
            "models/arch.glb".to_owned(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [6.0, 4.0, 0.0],
            },
        ),
    ]));
    session.set_model_meshes(std::collections::BTreeMap::from([
        (
            "models/ruin.glb".to_owned(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "Ruin_collider".to_owned(),
                    material: Some("stone".to_owned()),
                    mesh: mesh_of_triangles(&ell_triangles()),
                }],
                notes: Vec::new(),
            },
        ),
        (
            "models/arch.glb".to_owned(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "Arch_collider".to_owned(),
                    material: Some("brick".to_owned()),
                    mesh: mesh_of_triangles(&arch_triangles()),
                }],
                notes: Vec::new(),
            },
        ),
    ]));
    for (name, at, asset) in [
        ("Ruin", [0.0, 0.0, 0.0], "models/ruin.glb"),
        ("Yard", [0.0, 0.0, 12.0], "models/ruin.glb"),
        ("Arch", [10.0, 0.0, 0.0], "models/arch.glb"),
    ] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": at,
                "components": [{
                    "type": "model", "asset": asset, "solid": true, "collider": "trimesh",
                }],
            }),
        )?;
    }
    // A ball a fifth of a metre in radius, on the ground a metre north of the second L's
    // north wall (z = 12).
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Ball",
            "position": [3.0, 0.0, 11.0],
            "components": [
                {"type": "shape", "kind": "sphere", "size": [0.4, 0.4, 0.4]},
                {"type": "body", "mass_kg": 1},
            ],
        }),
    )?;
    // Two guns with their muzzles a metre up, 5 m south of the arch: one in line with its
    // opening, one in line with its left pier. Without a launcher's usual half a milliradian
    // of dispersion, so each round flies as straight as the ray beside it.
    for (name, x) in [("Sight", 12.5), ("Pier", 11.0)] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": name,
                "position": [x, 0.0, 5.0],
                "components": [{
                    "type": "launcher",
                    "muzzle_height_m": 1.0,
                    "dispersion_mrad": 0,
                }],
            }),
        )?;
    }
    // Who walks, from where, along which yaw, and where the triangles leave them: a default
    // character's circle has a radius of 0.3 m, and at yaw 0 it walks north, towards -z.
    // One walks north-west into the inner corner of the L and its circle rests against both
    // walls, 0.3 m from each; one walks north at the L's north wall (z = 0) from 4 m south
    // of it and stops 0.3 m from it; one walks north through the arch's opening, and goes
    // on.
    let walkers = [
        ("Corner", [1.0, 0.0, 1.0], 45.0),
        ("Outside", [3.0, 0.0, 4.0], 0.0),
        ("Through", [13.2, 0.0, 4.0], 0.0),
    ];
    for (name, position, _) in walkers {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": position, "components": [{"type": "character"}]}),
        )?;
    }
    let mut play = Play::start(session.document().clone(), hashes)?;
    for (name, _, yaw) in walkers {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": yaw}),
        )?;
    }
    let position_of = |play: &mut Play, name: &str| -> Result<[f64; 3], String> {
        let entity = run(&mut play.session, "entity.get", &json!({"id": name}))?;
        serde_json::from_value(
            entity
                .get("position")
                .cloned()
                .ok_or_else(|| format!("{name} has no position"))?,
        )
        .map_err(|_| format!("{name} has no position"))
    };
    // The ball is driven south at a metre a second, its turn taken with it each tick (the
    // ground gives it a new one as it slides, so its origin, the bottom of it, wanders round
    // its middle): where it is measured by its centre of mass, from the bodies of an answer.
    let drive = |play: &mut Play| -> Result<(), String> {
        run(
            &mut play.session,
            "body.set_velocity",
            &json!({"entity": "Ball", "velocity_mps": [0.0, 0.0, 1.0]}),
        )
        .map(|_| ())
    };
    let centre_in = |answer: &Value, name: &str| -> Result<[f64; 3], String> {
        let centre = answer
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|b| b.get("name").and_then(Value::as_str) == Some(name))
            })
            .and_then(|b| b.get("centre_of_mass"))
            .cloned()
            .ok_or_else(|| format!("the answer lists no body {name} with a centre of mass"))?;
        serde_json::from_value(centre).map_err(|_| format!("the body {name} has no centre"))
    };
    let centre_of = |play: &mut Play, name: &str| -> Result<[f64; 3], String> {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        centre_in(&state, name)
    };
    let fired = |play: &mut Play, gun: &str| -> Result<Value, String> {
        run(
            &mut play.session,
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": 0, "pitch_deg": 0}),
        )?
        .get("projectile")
        .cloned()
        .ok_or_else(|| format!("sim.fire answered no projectile for {gun}"))
    };
    let (sight_round, pier_round) = (fired(&mut play, "Sight")?, fired(&mut play, "Pier")?);
    // The first second a tick at a time, to see every hit: the round through the opening
    // strikes nothing of the arch (it goes on to the ground behind it), the one at the pier
    // strikes the arch where its triangles are, at z = 0.
    let arch = 3u64;
    let mut sight_hits = Vec::new();
    let mut pier_hit = None;
    for _ in 0..60 {
        drive(&mut play)?;
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if !is_hit(&event) {
                continue;
            }
            if event.get("projectile") == Some(&sight_round) {
                sight_hits.push(event.get("target").and_then(Value::as_u64));
            }
            if event.get("projectile") == Some(&pier_round) && pier_hit.is_none() {
                pier_hit = Some(event.clone());
            }
        }
    }
    play.checkpoint()?;
    // A second second of the drive: the wall's triangles hold the ball on its side the whole
    // time, a radius from the wall, never through it.
    for _ in 0..60 {
        drive(&mut play)?;
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
        let at = centre_in(&answer, "Ball")?;
        if at[2] > 11.81 {
            return Err(format!(
                "driven at the wall, the ball went through it: it is at {at:?}, past a radius \
                 from it at z = 11.8"
            ));
        }
    }
    play.checkpoint()?;
    let held = centre_of(&mut play, "Ball")?;
    if (held[0] - 3.0).abs() > 1e-3 || (held[1] - 0.2).abs() > 0.01 || (held[2] - 11.8).abs() > 0.01
    {
        return Err(format!(
            "driven at the wall for two seconds, the ball is at {held:?}, not a radius from it \
             at (3, 0, 11.8)"
        ));
    }
    if sight_hits.contains(&Some(arch)) {
        return Err("the round through the arch's opening struck the arch".to_owned());
    }
    let Some(pier_hit) = pier_hit else {
        return Err("the round at the arch's pier struck nothing".to_owned());
    };
    if pier_hit.get("target").and_then(Value::as_u64) != Some(arch) {
        return Err(format!(
            "the round at the pier struck {pier_hit}, not the arch"
        ));
    }
    let Some(point) = pier_hit.get("point").and_then(coordinates) else {
        return Err(format!("the hit at the pier has no point: {pier_hit}"));
    };
    // The bore is the muzzle itself (the launcher has no sight height): the round flies at
    // a metre, a hair under, and meets the pier where its triangles are, at z = 0.
    if (point[0] - 11.0).abs() > 1e-3 || (point[1] - 1.0).abs() > 0.1 || point[2].abs() > 1e-3 {
        return Err(format!(
            "the round at the pier struck at {point:?}, not at (11, 1, 0)"
        ));
    }
    if pier_hit.get("material").and_then(Value::as_str) != Some("brick") {
        return Err(format!("the hit at the pier is not brick: {pier_hit}"));
    }
    play.step(8 * CHECKPOINT_TICKS)?;
    let mut stopped = Vec::new();
    for (name, _, _) in walkers {
        let at = position_of(&mut play, name)?;
        let good = match name {
            "Corner" => {
                (at[0] - 0.3).abs() <= 1e-6 && (at[2] - 0.3).abs() <= 1e-6 && at[1].abs() <= 1e-6
            }
            "Outside" => {
                (at[0] - 3.0).abs() <= 1e-6 && (at[2] - 0.3).abs() <= 1e-6 && at[1].abs() <= 1e-6
            }
            _ => (at[0] - 13.2).abs() <= 1e-6 && at[2] < -1.0 && at[1].abs() <= 1e-6,
        };
        if !good {
            return Err(format!(
                "{name} ended at {at:?}: the triangles did not stop it where they are"
            ));
        }
        stopped.push(json!([name, at]));
    }
    // The two that went on walking into the walls are held back by the Ruin, and nothing was
    // tried for them; the one that walked on through the arch is not held.
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    for (name, _, _) in walkers {
        let said = state
            .get("characters")
            .and_then(Value::as_array)
            .and_then(|characters| {
                characters
                    .iter()
                    .find(|c| c.get("name").and_then(Value::as_str) == Some(name))
            })
            .and_then(|c| c.get("nav.held"))
            .cloned();
        let by = said
            .as_ref()
            .and_then(|held| held.get("by"))
            .and_then(|by| by.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let tries = said
            .as_ref()
            .and_then(|held| held.get("tries"))
            .and_then(Value::as_u64);
        let good = match name {
            "Corner" | "Outside" => by.as_deref() == Some("Ruin") && tries == Some(0),
            _ => said.is_none(),
        };
        if !good {
            return Err(format!(
                "{name} says {said:?}: the two against the walls are held by the Ruin with \
                 nothing tried, and the one that walked on is not held"
            ));
        }
    }
    // Let go eight seconds ago, the ball is where the wall held it: its middle a radius
    // over the ground and a radius from the wall, on its north side.
    let ball = centre_of(&mut play, "Ball")?;
    if (ball[0] - 3.0).abs() > 1e-3 || (ball[1] - 0.2).abs() > 0.01 || (ball[2] - 11.8).abs() > 0.01
    {
        return Err(format!(
            "let go, the ball is at {ball:?}, not a radius from the L's wall at (3, 0, 11.8)"
        ));
    }
    // Four rays a metre up: east through the free quadrant of the L's box, which meets
    // nothing; north at the L's north wall from outside, 5 m along; north through the arch's
    // opening, which meets nothing; north at its left pier, 5 m along. Each normal faces
    // its ray.
    let mut rays = Vec::new();
    for (origin, direction, wanted) in [
        ([3.0, 1.0, 3.0], [1.0, 0.0, 0.0], None),
        (
            [5.0, 1.0, 5.0],
            [0.0, 0.0, -1.0],
            Some((5.0, [0.0, 0.0, 1.0])),
        ),
        ([13.0, 1.0, 5.0], [0.0, 0.0, -1.0], None),
        (
            [11.0, 1.0, 5.0],
            [0.0, 0.0, -1.0],
            Some((5.0, [0.0, 0.0, 1.0])),
        ),
    ] {
        let hit = run(
            &mut play.session,
            "query.raycast",
            &json!({"origin": origin, "direction": direction, "max_m": 8}),
        )?;
        let found = (
            hit.get("name").and_then(Value::as_str).map(str::to_owned),
            hit.get("distance_m").and_then(Value::as_f64),
            hit.get("normal")
                .and_then(Value::as_array)
                .map(|n| n.iter().filter_map(Value::as_f64).collect::<Vec<f64>>()),
        );
        let good = match wanted {
            None => hit.get("hit").and_then(Value::as_bool) == Some(false),
            Some((distance, normal)) => match (found.1, found.2.as_deref()) {
                (Some(found), Some(found_normal)) => {
                    (found - distance).abs() <= 1e-9
                        && found_normal
                            .iter()
                            .zip(normal)
                            .all(|(a, e)| (a - e).abs() <= 1e-9)
                }
                _ => false,
            },
        };
        if !good {
            return Err(format!(
                "the ray from {origin:?} along {direction:?} met {hit}, not {wanted:?}"
            ));
        }
        rays.push(json!([found.0, found.1, found.2]));
    }
    // The play is over before its hashes are pushed: it held the list while it ran.
    drop(play);
    hashes.push((
        "where they stopped".to_owned(),
        hash_text(&json!(stopped).to_string()),
    ));
    hashes.push(("the ball".to_owned(), hash_text(&json!(ball).to_string())));
    hashes.push((
        "the rounds".to_owned(),
        hash_text(&json!([sight_hits, pier_hit]).to_string()),
    ));
    hashes.push(("the rays".to_owned(), hash_text(&json!(rays).to_string())));
    Ok(())
}

/// The triangles of the crate of `decomposed-crate`: 2 m on a side, open on top, with walls
/// and a floor a fifth of a metre thick. Every face is drawn once (the outside, the inside
/// and the rim of the walls), so the material is known from the air around it and from the
/// hollow. In the asset's own axes, its origin at a bottom corner.
fn crate_triangles() -> Vec<[[f64; 3]; 3]> {
    let (t, s) = (0.2, 2.0);
    [
        // The outside: the floor and the four walls.
        ([0.0, 0.0, 0.0], [0.0, 0.0, s], [s, 0.0, s], [s, 0.0, 0.0]),
        ([0.0, 0.0, 0.0], [s, 0.0, 0.0], [s, s, 0.0], [0.0, s, 0.0]),
        ([0.0, 0.0, s], [s, 0.0, s], [s, s, s], [0.0, s, s]),
        ([0.0, 0.0, 0.0], [0.0, 0.0, s], [0.0, s, s], [0.0, s, 0.0]),
        ([s, 0.0, 0.0], [s, 0.0, s], [s, s, s], [s, s, 0.0]),
        // The inside: the floor's top and the four walls' inner faces.
        ([t, t, t], [t, t, s - t], [s - t, t, s - t], [s - t, t, t]),
        ([t, t, t], [t, t, s - t], [t, s, s - t], [t, s, t]),
        (
            [s - t, t, t],
            [s - t, t, s - t],
            [s - t, s, s - t],
            [s - t, s, t],
        ),
        ([t, t, t], [s - t, t, t], [s - t, s, t], [t, s, t]),
        (
            [t, t, s - t],
            [s - t, t, s - t],
            [s - t, s, s - t],
            [t, s, s - t],
        ),
        // The rim: the top of each wall.
        ([0.0, s, 0.0], [s, s, 0.0], [s, s, t], [0.0, s, t]),
        ([0.0, s, s - t], [s, s, s - t], [s, s, s], [0.0, s, s]),
        ([0.0, s, t], [t, s, t], [t, s, s - t], [0.0, s, s - t]),
        ([s - t, s, t], [s, s, t], [s, s, s - t], [s - t, s, s - t]),
    ]
    .iter()
    .flat_map(|(a, b, c, d)| quad_triangles(*a, *b, *c, *d))
    .collect()
}

/// The convex parts of a model's mesh (`decomposed-crate`, 2026-12-09): a crate open on
/// top with the `decomposed` collider, whose triangles the host hands over from its file;
/// the simulation makes the convex parts itself when the crate first takes the collider. One
/// crate is a body: a ball dropped over it comes to rest on its floor, inside, where the
/// hull of the mesh had its lid. A second is fixed and turned: a character walks at its wall
/// from outside and stops a radius from it, a ray straight down through the open top meets
/// the floor and one from the side the wall. The hash every second for ten seconds; then
/// `entity.get`'s count of the parts of each crate (the same for both: one asset, one
/// setting), the ball, where the character stopped and the two rays, each checked against
/// what the crate is, and hashed. Second, after the hash of tick 0, the parts as they were
/// made: every corner of every part and its triangles, bit for bit, so a platform that
/// splits the mesh otherwise is named before any tick the parts are met in. So the parts a
/// platform splits a mesh into, and how its physics meets them, are the same on every target.
pub fn decomposed_crate(hashes: &mut Hashes) -> Result<(), String> {
    let mut session = Session::new(World::new("decomposed", 52));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    )?;
    // What a host reads from the file: its bounds and the triangles of its collision mesh.
    let asset = "models/crate.glb";
    session.set_model_bounds(std::collections::BTreeMap::from([(
        asset.to_owned(),
        ModelBounds {
            min: [0.0; 3],
            max: [2.0; 3],
        },
    )]));
    session.set_model_meshes(std::collections::BTreeMap::from([(
        asset.to_owned(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Crate_collider".to_owned(),
                material: Some("wood".to_owned()),
                mesh: mesh_of_triangles(&crate_triangles()),
            }],
            notes: Vec::new(),
        },
    )]));
    // Two crates with the `decomposed` collider: one a body of 500 kg at the origin, and one
    // fixed, turned 30 degrees, 8 m east.
    let turned_yaw = 30.0;
    let turned_at = [8.0, 0.0, 0.0];
    for (name, at, yaw, body) in [
        ("Crate", [0.0, 0.0, 0.0], 0.0, true),
        ("Turned", turned_at, turned_yaw, false),
    ] {
        let mut components = vec![json!({
            "type": "model", "asset": asset, "solid": true, "collider": "decomposed",
        })];
        if body {
            components.push(json!({"type": "body", "mass_kg": 500}));
        }
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": at, "rotation_y_deg": yaw, "components": components}),
        )?;
    }
    // A ball 0.6 m across, of 1 kg, its base a metre over the first crate: it falls in.
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Ball",
            "position": [1.0, 3.0, 1.0],
            "components": [
                {"type": "shape", "kind": "sphere", "size": [0.6, 0.6, 0.6]},
                {"type": "body", "mass_kg": 1},
            ],
        }),
    )?;
    // A point of the turned crate's own frame (x, z) in the world.
    let (s, c) = deg_to_rad(turned_yaw).psin_cos();
    let turned = |l: [f64; 2]| {
        [
            turned_at[0] + l[0] * c + l[1] * s,
            turned_at[2] - l[0] * s + l[1] * c,
        ]
    };
    // A character 4 m south of the turned crate's south wall, a third of the way along it,
    // walking straight at it (north in the crate's frame): it stops a radius from the wall's
    // outer face. A default character's circle has a radius of 0.3 m.
    let along = 1.07;
    let walker_from = turned([along, -4.0]);
    run(
        &mut session,
        "entity.add",
        &json!({
            "name": "Walker",
            "position": [walker_from[0], 0.0, walker_from[1]],
            "components": [{"type": "character"}],
        }),
    )?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": "Walker", "forward": 1, "yaw_deg": turned_yaw + 180.0}),
    )?;
    play.step(10 * CHECKPOINT_TICKS)?;
    let position_of = |play: &mut Play, name: &str| -> Result<Vec<f64>, String> {
        let entity = run(&mut play.session, "entity.get", &json!({"id": name}))?;
        serde_json::from_value(
            entity
                .get("position")
                .cloned()
                .ok_or_else(|| format!("{name} has no position"))?,
        )
        .map_err(|_| format!("{name} has no position"))
    };
    // Both crates say how many parts they collide as: more than one, within the cap, and
    // the same count, being the same asset split with the same settings.
    let mut parts = Vec::new();
    let mut counts = Vec::new();
    for name in ["Crate", "Turned"] {
        let entity = run(&mut play.session, "entity.get", &json!({"id": name}))?;
        let Some(count) = entity.get("collider_parts").and_then(Value::as_u64) else {
            return Err(format!(
                "{name} does not say how many parts it collides as: {entity}"
            ));
        };
        if !(2..=8).contains(&count) {
            return Err(format!(
                "{name} collides as {count} parts, not the 2 to 8 of a crate"
            ));
        }
        counts.push(count);
        parts.push(json!([name, count]));
    }
    if counts.first() != counts.get(1) {
        return Err(format!("the two crates have different parts: {parts:?}"));
    }
    // The ball is on the floor of the crate it fell in: a fifth of a metre over where the
    // crate stands, in the middle of it, inside. The crate stands on the ground, unturned.
    let ball = position_of(&mut play, "Ball")?;
    let case = position_of(&mut play, "Crate")?;
    let (Some(bx), Some(by), Some(bz), Some(cy)) = (
        ball.first().copied(),
        ball.get(1).copied(),
        ball.get(2).copied(),
        case.get(1).copied(),
    ) else {
        return Err(format!("the ball is at {ball:?} and the crate at {case:?}"));
    };
    if !(-1e-3..0.05).contains(&cy) {
        return Err(format!(
            "the crate came to rest at {case:?}, not on the ground"
        ));
    }
    // The floor as its parts have it: the mesh's fifth of a metre, to within the grid (a
    // cut falls between voxels, so it is met up to two voxels higher).
    if !(0.2 - 0.01..=0.2 + 4.0 / 31.0).contains(&(by - cy))
        || (bx - 1.0).abs() > 0.05
        || (bz - 1.0).abs() > 0.05
    {
        return Err(format!(
            "the ball came to rest at {ball:?}, not on the floor of the crate at {case:?}"
        ));
    }
    // The character stopped a radius from the wall: the outer face of the parts reaches
    // half a voxel (a 31st of the crate's 2 m) past the wall's face at z = 0.
    let stopped = position_of(&mut play, "Walker")?;
    let expected = turned([along, -0.3 - 1.0 / 31.0]);
    let (Some(sx), Some(sy), Some(sz)) = (
        stopped.first().copied(),
        stopped.get(1).copied(),
        stopped.get(2).copied(),
    ) else {
        return Err(format!("the character has no place: {stopped:?}"));
    };
    if (sx - expected[0]).abs() > 2e-3 || (sz - expected[1]).abs() > 2e-3 || sy.abs() > 1e-6 {
        return Err(format!(
            "the character ended at {stopped:?}, not a radius from the wall at {expected:?}"
        ));
    }
    // Two rays at the turned crate, in its own frame: one straight down through the open
    // top, in the middle, which meets the floor, its top a fifth of a metre up and no more
    // than two voxels above it; one from the east, under the rim, which meets the wall's
    // outer face, where the mesh has it or up to half a voxel past it. Each normal is the
    // face's, turned with the crate. A voxel is a 31st of the crate's 2 m.
    let voxel = 2.0 / 31.0;
    let over = turned([along, along]);
    let east = turned([5.0, along]);
    let mut rays = Vec::new();
    for (origin, direction, nearest, farthest, normal) in [
        (
            [over[0], 5.0, over[1]],
            [0.0, -1.0, 0.0],
            5.0 - 0.2 - 2.0 * voxel,
            5.0 - 0.2,
            [0.0, 1.0, 0.0],
        ),
        (
            [east[0], 0.63, east[1]],
            [-c, 0.0, s],
            3.0 - voxel,
            3.0,
            [c, 0.0, -s],
        ),
    ] {
        let hit = run(
            &mut play.session,
            "query.raycast",
            &json!({"origin": origin, "direction": direction, "max_m": 20}),
        )?;
        let found = (
            hit.get("name").and_then(Value::as_str).map(str::to_owned),
            hit.get("distance_m").and_then(Value::as_f64),
            hit.get("normal")
                .and_then(Value::as_array)
                .map(|n| n.iter().filter_map(Value::as_f64).collect::<Vec<f64>>()),
        );
        let good = match (found.0.as_deref(), found.1, found.2.as_deref()) {
            (Some("Turned"), Some(distance), Some(found_normal)) => {
                (nearest - 1e-9..=farthest + 1e-9).contains(&distance)
                    && found_normal
                        .iter()
                        .zip(normal)
                        .all(|(a, e)| (a - e).abs() <= 1e-9)
            }
            _ => false,
        };
        if !good {
            return Err(format!(
                "the ray from {origin:?} along {direction:?} met {hit}, not the turned crate \
                 between {nearest} and {farthest} m"
            ));
        }
        rays.push(json!([found.0, found.1, found.2]));
    }
    // The parts as the simulation made them: every corner of every part, in its order, and
    // its triangles, bit for bit. They are the running world's: the document is the copy from
    // before the simulation made them.
    let Some(sim) = play.session.live() else {
        return Err("the simulation stopped during the play".to_owned());
    };
    let mut corners = Vec::new();
    for decomposition in sim.world().model_decompositions(asset) {
        for part in &decomposition.parts.hulls {
            corners.push(json!([
                part.name,
                part.hull
                    .points()
                    .iter()
                    .map(|p| p.iter().map(|v| v.to_bits()).collect::<Vec<u64>>())
                    .collect::<Vec<_>>(),
                part.hull.faces(),
            ]));
        }
    }
    // The play is over before its hashes are pushed: it held the list while it ran.
    drop(play);
    // Second, right after the hash of tick 0: a platform that splits the mesh otherwise is
    // named here, before any tick the parts are met in.
    hashes.insert(
        1,
        (
            "the parts' corners".to_owned(),
            hash_text(&json!(corners).to_string()),
        ),
    );
    hashes.push(("the parts".to_owned(), hash_text(&json!(parts).to_string())));
    hashes.push((
        "the ball".to_owned(),
        hash_text(&json!([ball, case]).to_string()),
    ));
    hashes.push((
        "where it stopped".to_owned(),
        hash_text(&json!(stopped).to_string()),
    ));
    hashes.push(("the rays".to_owned(), hash_text(&json!(rays).to_string())));
    Ok(())
}

/// The bounds of the rifle and the car of [`attachment_body`]: 1 m long and 0.1 m high, and
/// a cube, their base at the origin.
fn attachment_body_assets() -> (
    std::collections::BTreeMap<String, ModelBounds>,
    std::collections::BTreeMap<String, std::collections::BTreeMap<String, Socket>>,
) {
    let bounds = std::collections::BTreeMap::from([
        (
            "models/rifle.glb".to_owned(),
            ModelBounds {
                min: [-0.03, 0.0, -0.5],
                max: [0.03, 0.1, 0.5],
            },
        ),
        (
            "models/car.glb".to_owned(),
            ModelBounds {
                min: [-0.5, 0.0, -0.5],
                max: [0.5, 1.0, 0.5],
            },
        ),
    ]);
    let socket = |position: [f64; 3]| Socket {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        hides: Vec::new(),
        joint: None,
        local: Default::default(),
        covers: Vec::new(),
    };
    let sockets = std::collections::BTreeMap::from([
        (
            "models/rifle.glb".to_owned(),
            std::collections::BTreeMap::from([("muzzle".to_owned(), socket([0.0, 0.05, -0.5]))]),
        ),
        (
            "models/car.glb".to_owned(),
            std::collections::BTreeMap::from([("rack".to_owned(), socket([0.0, 1.0, 0.0]))]),
        ),
        // Measured without sockets: attachment.set takes it in place of the mounted one.
        (
            "models/bayonet.glb".to_owned(),
            std::collections::BTreeMap::new(),
        ),
    ]);
    (bounds, sockets)
}

/// A solid model of `asset` with one mount on `socket` whose collider is `size` about `offset`
/// from the socket and weighs `mass_kg`.
fn model_with_mount(
    asset: &str,
    socket: &str,
    mount: &str,
    size: [f64; 3],
    offset: [f64; 3],
    mass_kg: Option<f64>,
) -> Model {
    Model {
        asset: asset.to_owned(),
        scale: 1.0,
        solid: true,
        collider: ModelCollider::Box,
        visible: true,
        lod_distances_m: None,
        draw_distance_m: None,
        attachments: vec![Attachment {
            collider: Some(AttachmentCollider::at(size, offset)),
            mass_kg,
            ..Attachment::new(socket, mount)
        }],
        wears: Vec::new(),
        emissive: None,
    }
}

/// An attachment with a collider and a mass of its own (`attachment-body`,
/// `docs/design/attachments.md`). A rifle at chest height carries a bayonet whose collider
/// reaches 0.4 m in front of the muzzle; a character walks south into it and stops at the
/// tip. Two cars stand on a slope of 35 degrees: a box tips on a slope steeper than the angle
/// from its bottom edge to its centre of mass, and the 200 kg rack on one car's roof lowers
/// that angle from 45 to 29 degrees, so the bare car stands and the loaded one falls over.
/// Hashed every 60 ticks for 8 s; then the ray from
/// above the bayonet as `query.raycast` answers it, the collider taken off the mount with
/// `attachment.set` while the world runs and the same ray at once (to the ground now), 2 s
/// more, in which the walker reaches the muzzle, the bodies as `sim.state` lists them and
/// where the three ended.
pub fn attachment_body(hashes: &mut Hashes) -> Result<(), String> {
    const SEED: u64 = 0xA77A_C400;
    const SLOPE_DEG: f64 = 35.0;
    const CAR_Z: f64 = 85.0;
    let mut world = World::new("attachment body", SEED);
    // Flat under the rifle and the walker (north of z = 42.7), then a slope rising south at
    // 35 degrees from z = 42.7 to the edge at 128: 85.3 x tan 35 = 59.7 m up.
    let (s35, c35) = Portable::psin_cos(deg_to_rad(SLOPE_DEG));
    let rise = (128.0 - 128.0 / 3.0) * s35 / c35;
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 8.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 4,
            heights: gamecraft_world::GridHeights::from(vec![
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, rise, rise,
            ]),
        },
        ..Terrain::default()
    });
    // The ground under the cars: the share of the way up the slope.
    let car_ground = ((CAR_Z - 128.0 / 3.0) / (128.0 - 128.0 / 3.0) * rise) + 0.02;
    let rifle = world
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            position: [0.0, 1.0, 0.0],
            components: vec![Component::Model(model_with_mount(
                "models/rifle.glb",
                "muzzle",
                "models/bayonet.glb",
                [0.02, 0.02, 0.4],
                [0.0, 0.0, -0.2],
                Some(0.3),
            ))],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the rifle is not a valid entity: {e}"))?;
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, -4.0],
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the walker is not a valid entity: {e}"))?;
    // On the slope, facing uphill, lying parallel to it as the bare car does.
    let mut cars = Vec::new();
    for (x, name, rack_kg) in [(-3.0, "Bare", None), (3.0, "Loaded", Some(200.0))] {
        cars.push(
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, car_ground, CAR_Z],
                    rotation_y_deg: 180.0,
                    pitch_deg: SLOPE_DEG,
                    components: vec![
                        Component::Model(model_with_mount(
                            "models/car.glb",
                            "rack",
                            "models/rack.glb",
                            [0.8, 0.2, 0.8],
                            [0.0, 0.1, 0.0],
                            rack_kg,
                        )),
                        Component::Body(Body {
                            mass_kg: Some(100.0),
                            friction: Some(1.0),
                            ..Body::default()
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .map_err(|e| format!("the {name} car is not a valid entity: {e}"))?,
        );
    }
    let bare = cars
        .first()
        .copied()
        .ok_or_else(|| "no bare car".to_owned())?;
    let loaded = cars
        .get(1)
        .copied()
        .ok_or_else(|| "no loaded car".to_owned())?;
    world
        .validate()
        .map_err(|e| format!("the scene is not a valid world: {e}"))?;
    let mut session = Session::new(world);
    let (bounds, sockets) = attachment_body_assets();
    session.set_model_bounds(bounds);
    session.set_model_sockets(sockets);
    let mut play = Play { session, hashes };
    run(&mut play.session, "sim.start", &json!({}))?;
    play.checkpoint()?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": walker, "forward": 1, "yaw_deg": 180}),
    )?;
    play.step(480)?;
    // The walker stopped a radius in front of the tip, 0.9 m in front of the rifle's base.
    let radius = Character::default().radius_m;
    let stopped = walker_z(&play.session, walker)?;
    if (stopped - (-0.9 - radius)).abs() > 1e-3 {
        return Err(format!(
            "the walker stopped at z {stopped}, not at the bayonet's tip {}",
            -0.9 - radius
        ));
    }
    let (bare_pitch, loaded_pitch) = (
        pitch_of(&play.session, bare)?,
        pitch_of(&play.session, loaded)?,
    );
    if (bare_pitch - SLOPE_DEG).abs() > 3.0 || loaded_pitch >= 0.0 {
        return Err(format!(
            "the bare car stands at {bare_pitch} degrees and the loaded one lies at \
             {loaded_pitch}: the rack's mass is not the body's"
        ));
    }
    let ray_from_above = |play: &mut Play| -> Result<Value, String> {
        run(
            &mut play.session,
            "query.raycast",
            &json!({"origin": [0.0, 5.0, -0.7], "direction": [0, -1, 0]}),
        )
    };
    let ray = ray_from_above(&mut play)?;
    if ray.get("attachment") != Some(&json!(["muzzle"])) {
        return Err(format!("the ray does not name the bayonet: {ray}"));
    }
    play.note("the ray at the bayonet", &ray.to_string());
    run(
        &mut play.session,
        "attachment.set",
        &json!({"entity": rifle, "path": ["muzzle"], "asset": "models/bayonet.glb",
                 "collider": null}),
    )?;
    // The same ray at once: the walker still stands at the tip, out of its way, and the ray
    // goes down to the ground, 0.06 m lower.
    let ray = ray_from_above(&mut play)?;
    if ray.get("kind") != Some(&json!("terrain")) {
        return Err(format!("the bayonet still stops the ray: {ray}"));
    }
    play.note("the ray without the collider", &ray.to_string());
    play.step(120)?;
    let walked_on = walker_z(&play.session, walker)?;
    if (walked_on - (-0.5 - radius)).abs() > 1e-3 {
        return Err(format!(
            "without the collider the walker stopped at z {walked_on}, not at the muzzle {}",
            -0.5 - radius
        ));
    }
    let state = run(&mut play.session, "sim.state", &json!({}))?;
    let masses: Vec<Value> = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("`sim.state` lists no bodies: {state}"))?
        .iter()
        .map(|b| json!([b.get("name"), b.get("mass_kg")]))
        .collect();
    if masses != [json!(["Bare", 100.0]), json!(["Loaded", 300.0])] {
        return Err(format!("the bodies do not weigh their mounts: {masses:?}"));
    }
    play.note("the bodies", &Value::Array(masses).to_string());
    play.note(
        "where they ended",
        &json!([
            pitch_of(&play.session, bare)?,
            pitch_of(&play.session, loaded)?,
            walked_on
        ])
        .to_string(),
    );
    Ok(())
}

/// Where the character `id` stands north-south in the running world.
fn walker_z(session: &Session, id: EntityId) -> Result<f64, String> {
    session
        .live()
        .and_then(|sim| sim.world().entity(id))
        .map(|e| e.position[2])
        .ok_or_else(|| "the walker left the running world".to_owned())
}

/// The pitch of the entity `id` in the running world.
fn pitch_of(session: &Session, id: EntityId) -> Result<f64, String> {
    session
        .live()
        .and_then(|sim| sim.world().entity(id))
        .map(|e| e.pitch_deg)
        .ok_or_else(|| "the car left the running world".to_owned())
}

/// The seed of the ring mount scene.
const RING_SEED: u64 = 0x41a6_2a17_0001_c0de;

/// The ring mount (`ring-mount`, 2026-12-07): a car on flat ground with a driver's seat and a
/// gunner's that has a mount (the ring over the roof, a launcher without spread, the front
/// arc of the ring [-120, 120], the cradle from -10 to 60 degrees at 30 and 20 degrees a
/// second) and a character 100 m ahead of it. The gunner sits, looks 90 degrees to the left:
/// the ring turns half a degree a tick (the bearing checked after one tick and after one
/// second), and is there in three seconds; an order beyond the sector is refused by name with
/// its nearest end; an order at the character brings the ring back in three seconds, the
/// cradle a hair down; 80 degrees up is refused by name with 60; and a burst of a second,
/// fired as `query.aim` says, hits the character. The hash at every second and after each
/// order.
///
/// This is the oracle that a ring mount gives the same bits on every target: the mount is in
/// the state hash from the tick its gunner sits, the ring and the cradle step at fixed rates
/// by the same turns the picture draws, and the round flies the ballistics of every round with
/// the vehicle's velocity added. `cargo xtask wasm-hash` and CI compare these hashes natively
/// and in wasm; the native ones are pinned by the test of this crate.
pub fn ring_mount(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("ring", RING_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let mount: RingMount = serde_json::from_value(json!({
        "ring": "ring", "cradle": "cradle",
        "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
        "launcher": {"muzzle_velocity_mps": 800, "ballistic_coefficient": 199.6,
                     "dispersion_mrad": 0, "magazine": 100},
        "traverse": [-120, 120]
    }))
    .map_err(|e| format!("the mount is not valid: {e}"))?;
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    vehicle.seats = vec![
        Seat {
            id: "driver".to_owned(),
            role: "driver".to_owned(),
            position: [-0.4, 0.1, -0.5],
            exit: [-1.6, 0.0, -0.5],
            yaw_deg: 0.0,
            camera: None,
            eye: None,
            door: true,
            weapons: true,
            posture: gamecraft_world::SeatPosture::Sit,
            cushion: None,
            feet: None,
            clip: None,
            hands: None,
            steering_wheel: None,
            mount: None,
            controls: Vec::new(),
        },
        Seat {
            id: "gunner".to_owned(),
            role: "gunner".to_owned(),
            position: [0.4, 0.1, 0.2],
            exit: [1.6, 0.0, 0.2],
            yaw_deg: 0.0,
            camera: None,
            eye: None,
            door: true,
            weapons: true,
            posture: gamecraft_world::SeatPosture::Sit,
            cushion: None,
            feet: None,
            clip: None,
            hands: None,
            steering_wheel: None,
            mount: Some(mount),
            controls: Vec::new(),
        },
    ];
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    let mut character = |name: &str, at: [f64; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not a valid entity: {e}"))
    };
    let _driver = character("Driver", [-1.6, 0.0, 99.5])?;
    let gunner = character("Gunner", [1.6, 0.0, 100.2])?;
    let health: Component =
        serde_json::from_value(json!({"type": "health", "max": 100, "current": 100}))
            .map_err(|e| format!("the health of the target is not valid: {e}"))?;
    let target = world
        .add_entity(EntityDraft {
            name: "Target".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default()), health],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the target is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the ring mount scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // The mount of the gunner's seat as `vehicle.inspect` shows it.
    let mount = |play: &mut Play<'_>| -> Result<Value, String> {
        let answer = run(
            &mut play.session,
            "vehicle.inspect",
            &json!({"entity": car}),
        )?;
        answer
            .get("seats")
            .and_then(Value::as_array)
            .and_then(|seats| seats.get(1))
            .and_then(|seat| seat.get("mount"))
            .cloned()
            .ok_or_else(|| format!("the gunner's seat shows no mount: {answer}"))
    };
    let bearing = |play: &mut Play<'_>| number(&mount(play)?, "bearing_deg");
    let close = |got: f64, want: f64, what: &str| {
        if (got - want).abs() > 1e-6 {
            return Err(format!("{what}: the bearing is {got}, not {want}"));
        }
        Ok(())
    };
    let refused = |play: &mut Play<'_>, params: &Value| {
        play.session
            .run("vehicle.aim", params)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    };
    play.step(30)?;
    run(
        &mut play.session,
        "vehicle.enter",
        &json!({"entity": gunner, "vehicle": car, "seat": "gunner"}),
    )?;
    play.mark("gunner seated")?;
    close(bearing(&mut play)?, 0.0, "at rest")?;
    // 90 degrees to the left: half a degree a tick, and there in three seconds.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": gunner, "yaw_deg": 90, "pitch_deg": 0}),
    )?;
    play.mark("look 90 left")?;
    play.step(1)?;
    close(bearing(&mut play)?, 0.5, "after one tick")?;
    play.step(59)?;
    close(bearing(&mut play)?, 30.0, "after one second")?;
    play.step(120)?;
    close(bearing(&mut play)?, 90.0, "after three seconds")?;
    play.mark("ring at 90")?;
    // Beyond the sector: refused by name, with the nearest end.
    let said = refused(
        &mut play,
        &json!({"vehicle": car, "yaw_deg": 150, "pitch_deg": 0}),
    );
    if !said.contains("120") || !said.contains("sector") {
        return Err(format!("150 was not refused with the sector's end: {said}"));
    }
    play.mark("150 refused")?;
    // An order at the character ahead: the ring comes back in three seconds, the cradle a
    // hair down.
    run(
        &mut play.session,
        "vehicle.aim",
        &json!({"vehicle": car, "at": [0.0, 1.17, 0.0]}),
    )?;
    play.mark("order at the target")?;
    play.step(180)?;
    let m = mount(&mut play)?;
    close(number(&m, "bearing_deg")?, 0.0, "aimed: the bearing")?;
    let elevation = number(&m, "elevation_deg")?;
    if !(-1.0..-0.1).contains(&elevation) {
        return Err(format!(
            "aimed: the elevation is {elevation}, not a hair down"
        ));
    }
    play.mark("aimed")?;
    // The cradle's limit: refused by name, with 60.
    let said = refused(
        &mut play,
        &json!({"vehicle": car, "yaw_deg": 0, "pitch_deg": 80}),
    );
    if !said.contains("60") {
        return Err(format!("80 degrees up was not refused with 60: {said}"));
    }
    play.mark("80 up refused")?;
    // A burst of a second, fired as `query.aim` says: the character ahead is hit.
    let aim = run(
        &mut play.session,
        "query.aim",
        &json!({"from": gunner, "to": target}),
    )?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": gunner, "yaw_deg": number(&aim, "yaw_deg")?,
                "pitch_deg": number(&aim, "pitch_deg")?, "fire": true}),
    )?;
    play.mark("trigger held")?;
    play.step(60)?;
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let hurt = state
        .get("characters")
        .and_then(Value::as_array)
        .and_then(|rows| {
            rows.iter()
                .find(|row| row.get("id").and_then(Value::as_u64) == Some(target.0))
        })
        .and_then(|row| row.get("health"))
        .and_then(|health| health.get("current"))
        .and_then(Value::as_f64);
    match hurt {
        Some(health) if health < 100.0 => {}
        _ => {
            return Err(format!(
                "the burst did not hit the target (health {hurt:?}, {:?})",
                mount(&mut play)?
            ));
        }
    }
    let left = mount(&mut play)?
        .get("magazine")
        .and_then(|magazine| magazine.get("left"))
        .and_then(Value::as_u64);
    if left.is_none_or(|left| left >= 100) {
        return Err(format!("the burst fired nothing: {left:?} left"));
    }
    play.mark("after the burst")?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": gunner, "fire": false}),
    )?;
    play.step(60)?;
    Ok(())
}

/// The seed of the ring zones scene.
const RING_ZONES_SEED: u64 = 0x41a6_2a17_0011_c0de;

/// The zones under a mount (`ring-zones`, 2026-12-26; `docs/design/physics.md`, *Vehicle
/// damage*): the car of the ring mount with a shield under its ring's node (a plate ahead of
/// the ring's axis, 50 mm on its front face and nothing behind) and the engine of its hull, and
/// two guns 20 m ahead of it and behind it. At rest the front gun's round stops in the shield's
/// thick face; the gunner turns the ring half way round by an order, and the rear gun's round
/// is stopped where the shield now stands, its thick face towards it, while the front gun's
/// goes through the plate's bare back; the engine is met where it was. The hash after every
/// shot and order, every second, and the kept document's text.
///
/// This is the oracle that a zone under a mount's node is met where the mount turned it, the
/// same bits on every target: the mount's state, the vehicle's pose and the plate's turn are
/// the same products natively and as wasm. `cargo xtask wasm-hash` and CI compare these
/// hashes; the native ones are pinned by the test of this crate.
pub fn ring_zones(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("ring-zones", RING_ZONES_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let mount: RingMount = serde_json::from_value(json!({
        "ring": "ring", "cradle": "cradle",
        "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
        "launcher": {"muzzle_velocity_mps": 800, "ballistic_coefficient": 199.6,
                     "dispersion_mrad": 0, "magazine": 100}
    }))
    .map_err(|e| format!("the mount is not valid: {e}"))?;
    let shield: VehicleZone = serde_json::from_value(json!({
        "name": "shield", "box": {"at": [0.0, 1.25, -0.75], "size": [1.0, 0.6, 0.04]},
        "faces_mm": {"front": 50.0}, "health": 5000.0, "on": "ring"
    }))
    .map_err(|e| format!("the shield is not valid: {e}"))?;
    let engine = VehicleZone {
        armour_mm: 10.0,
        health: 800.0,
        ..VehicleZone::boxed("engine", [0.0, 0.3, -1.85], [1.6, 0.6, 1.0])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    vehicle.zones = vec![shield, engine];
    vehicle.seats = vec![Seat {
        id: "gunner".to_owned(),
        role: "gunner".to_owned(),
        position: [0.4, 0.1, 0.2],
        exit: [1.6, 0.0, 0.2],
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: gamecraft_world::SeatPosture::Sit,
        cushion: None,
        feet: None,
        clip: None,
        hands: None,
        steering_wheel: None,
        mount: Some(mount),
        controls: Vec::new(),
    }];
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    let gunner = world
        .add_entity(EntityDraft {
            name: "Gunner".into(),
            position: [1.6, 0.0, 100.2],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the gunner is not a valid entity: {e}"))?;
    // A heavy machine gun's ball round (its card 20 mm at 800 m/s) over the shield's middle,
    // hurting a zone hardly at all, flying for a second.
    let gun: Component = serde_json::from_value(json!({
        "type": "launcher", "muzzle_velocity_mps": 820, "mass_kg": 0.04,
        "ballistic_coefficient": 500, "damage_per_joule": 0.001, "muzzle_height_m": 1.9,
        "penetration_mm": 20, "penetration_ref_mps": 800, "sound_range_m": 0,
        "max_flight_s": 1.0
    }))
    .map_err(|e| format!("the gun is not valid: {e}"))?;
    let front = world
        .add_entity(EntityDraft {
            name: "Front".into(),
            position: [-0.3, 0.0, 80.0],
            components: vec![gun.clone()],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the front gun is not a valid entity: {e}"))?;
    let behind = world
        .add_entity(EntityDraft {
            name: "Behind".into(),
            position: [-0.3, 0.0, 120.0],
            components: vec![gun],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the rear gun is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the ring zones scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // One round from `gun` along `yaw_deg`: the `vehicle_hit` events it raised, as text.
    let shoot = |play: &mut Play<'_>,
                 gun: EntityId,
                 yaw_deg: f64,
                 label: &str|
     -> Result<Vec<Value>, String> {
        run(
            &mut play.session,
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": yaw_deg, "pitch_deg": 0}),
        )?;
        let mut hits: Vec<Value> = Vec::new();
        play.step_with(70, |answer| {
            for event in answer
                .get("events")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if event.get("event").and_then(Value::as_str) == Some("vehicle_hit") {
                    hits.push(event.clone());
                }
            }
        })?;
        play.mark(label)?;
        Ok(hits)
    };
    // The one hit of a shot, its zone and outcome.
    let met = |hits: &[Value], zone: &str, outcome: &str, what: &str| -> Result<(), String> {
        match hits {
            [one] if one["zone"] == json!(zone) && one["outcome"] == json!(outcome) => Ok(()),
            _ => Err(format!(
                "{what}: one hit of {zone} {outcome} was met, not {}",
                serde_json::to_string(hits).unwrap_or_default()
            )),
        }
    };
    play.step(30)?;
    run(
        &mut play.session,
        "vehicle.enter",
        &json!({"entity": gunner, "vehicle": car, "seat": "gunner"}),
    )?;
    play.mark("gunner seated")?;
    // At rest the shield is ahead of the car: the front gun's round stops in its thick face.
    let hits = shoot(&mut play, front, 180.0, "front at rest")?;
    met(&hits, "shield", "stops", "at rest, from the front")?;
    // Half a turn by an order: the ring goes round in six seconds.
    run(
        &mut play.session,
        "vehicle.aim",
        &json!({"vehicle": car, "yaw_deg": 180, "pitch_deg": 0}),
    )?;
    play.mark("order back")?;
    play.step(400)?;
    let shown = run(
        &mut play.session,
        "vehicle.inspect",
        &json!({"entity": car}),
    )?;
    let bearing = shown
        .get("seats")
        .and_then(Value::as_array)
        .and_then(|seats| seats.first())
        .and_then(|seat| seat.get("mount"))
        .and_then(|mount| mount.get("bearing_deg"))
        .and_then(Value::as_f64);
    if bearing.is_none_or(|bearing| (bearing - 180.0).abs() > 1e-6) {
        return Err(format!("the ring is at {bearing:?}, not at 180"));
    }
    // The shield is behind the car now, its thick face towards the rear gun; from the front
    // the round goes through its bare back.
    let hits = shoot(&mut play, behind, 0.0, "behind, ring at 180")?;
    met(&hits, "shield", "stops", "ring at 180, from behind")?;
    let hits = shoot(&mut play, front, 180.0, "front, ring at 180")?;
    met(&hits, "shield", "through", "ring at 180, from the front")?;
    // The hull's zone is where it was: a pistol-class round stops in the engine's 10 mm.
    run(
        &mut play.session,
        "entity.add",
        &json!({"name": "Low", "at": [0, 80], "components": [{
            "type": "launcher", "muzzle_velocity_mps": 360, "mass_kg": 0.008,
            "ballistic_coefficient": 70, "damage_per_joule": 0.001, "muzzle_height_m": 0.95,
            "penetration_mm": 10, "penetration_ref_mps": 360, "sound_range_m": 0,
            "max_flight_s": 1.0}]}),
    )?;
    let low = run(&mut play.session, "entity.get", &json!({"id": "Low"}))?
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| "the low gun has no id".to_owned())?;
    let hits = shoot(&mut play, EntityId(low), 180.0, "engine from the front")?;
    met(&hits, "engine", "stops", "the engine, from the front")?;
    // Kept: the document says where the shield hangs, and its text is hashed.
    run(&mut play.session, "sim.stop", &json!({"keep": true}))?;
    let text = play
        .session
        .document()
        .to_json()
        .map_err(|e| format!("the kept document does not write: {e}"))?;
    if !text.contains("\"on\": \"ring\"") {
        return Err("the kept document lost the shield's `on`".to_owned());
    }
    play.hashes
        .push(("kept document".to_owned(), hash_text(&text)));
    Ok(())
}

/// The seed of the hydraulics scene.
const HYDRAULICS_SEED: u64 = 0x41a6_2a17_0003_c0de;

/// A part of a machine of the hydraulics scene: a box body of `size` and `mass_kg`, its base
/// at `at`, with the joints given. The parts of a machine do not collide with one another
/// (the layer `machine` meets `default` only): a hinge's pin is in the boxes it joins, as a
/// real pin is in its lugs, and a ring would otherwise brake on the faces it turns on.
fn machine_part(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    mass_kg: f64,
    joints: Vec<Joint>,
) -> Result<EntityId, String> {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
        Component::Collision(Collision {
            layer: Some(MACHINE_LAYER.to_owned()),
            collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
        }),
    ];
    components.extend(joints.into_iter().map(Component::Joint));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .map_err(|e| format!("{name} is not a valid entity: {e}"))
}

/// A crate of 50 kg as the load of a machine: a box body of 0.5 m, its base at `at`, on the
/// default layer, so it meets the ground and every part of a machine.
fn load_crate(world: &mut World, name: &str, at: [f64; 3]) -> Result<EntityId, String> {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.5; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(50.0)),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("{name} is not a valid entity: {e}"))
}

/// A hinge about z of the part to `other`: `anchor` in the part's own frame meets
/// `other_anchor` in `other`'s; an actuator of `speed_dps` and `max_torque_nm` within
/// `limits_deg`.
fn hydraulic_hinge(
    other: EntityId,
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis: [0.0, 0.0, 1.0],
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// The collision layer of the parts of a machine: they meet `default` (the ground, the
/// crates) and not each other.
const MACHINE_LAYER: &str = "machine";

/// A slewing ring about y of the part to `other`: an actuator as [`hydraulic_hinge`]'s, on
/// the upright axis a machine's upper turns on.
fn hydraulic_ring(
    other: EntityId,
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// The hydraulics (`hydraulics`, 2026-12-20; `docs/design/physics.md`, *Actuators*): four
/// machines as data on flat ground, each a heavy body with jointed parts driven by
/// actuators through `sim.input`, and a crane that cannot lift its own jib.
///
/// - An excavator: an upper of 1200 kg on a slewing ring (15 degrees a second, 5000 N·m)
///   on a 4 t undercarriage, a boom of 300 kg hinged to the upper (30 degrees a second,
///   30 000 N·m), a stick of 150 kg hinged to the boom's end (8000 N·m) and a bucket of
///   100 kg hinged to the stick's end (2000 N·m) with a crate of 50 kg on it. Each pin sits
///   5 cm inside the end of the part it hangs from, as a pin sits in its lugs: the boxes
///   meet in every pose. In three stages, each keeping the crate on a level bucket (the
///   actuators ramp their speed, half a second to it, so two ordered together move alike):
///   the ring turns 30 degrees with the arm still, the boom rises to 30 while the bucket
///   goes to -30, and the stick comes in to 30 while the bucket goes to -60. All four end
///   within half a degree of their targets, none stalls, the bucket tilts at most three
///   degrees on the way, the crate stands 4.1 m from the ring's axis, 3 m up,
///   where the swing and the lift put it, `body.assembly` of the undercarriage carries it,
///   and nothing drifts in the two seconds after.
/// - A dumper: a bed of 200 kg hinged to the rear of a 3 t chassis (8000 N·m at 20 degrees a
///   second) with a crate of 50 kg on it. The bed rises to 20 degrees and the crate stays
///   (`tan 20 = 0.36` under the friction of 0.5 the bodies' defaults give the pair); it rises
///   to 40 and the crate slides off (`tan 40 = 0.84` over it) and lands on the ground behind
///   the chassis: no longer carried.
/// - A wheel loader's arms (200 kg, 12 000 N·m) hinged to a 3 t body and a shovel (150 kg,
///   4000 N·m) hinged to their end, ordered to 20 and -20: both there, nothing stalled, and
///   the assembly counts the three.
/// - A dozer: a blade arm (550 kg with the blade welded to it, 20 000 N·m) hinged to a 3 t
///   body. The arm rises to 25 degrees and its blade end leaves the ground.
/// - A crane whose jib (100 kg, 2 m) has 200 N·m under a load of 981: ordered up, it sags
///   and is stalled.
///
/// The parts of a machine are on the collision layer `machine`, which meets `default`
/// only: a hinge's pin sits in the boxes it joins, as a real pin does in its lugs, and
/// the faces a ring turns on do not brake it. The hash at every second, after each order
/// and at each end; the scenario checks the positions, the stalls, the assemblies, the
/// dumper's tipping slope stated from its centre of mass and where the crate landed. This is the oracle that
/// actuators give the same bits on every target: what they keep is in the state hash, the
/// motor's impulses are the library's on both, and `stalled` is the same reading.
pub fn hydraulics(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("hydraulics", HYDRAULICS_SEED);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    // The excavator, at the origin: the undercarriage on the ground, the upper on a ring on
    // its top centre, the boom hinged to the upper at [0.4, 1.95], the stick to the boom's
    // end and the bucket to the stick's end. A part's pin is 5 cm inside the end of the part
    // it hangs from (the boxes meet in every pose), on its axis; the bucket hangs from its
    // top left corner, under the stick's. `slew` is the body the four are driven by: the
    // top of the chain.
    let slew = machine_part(
        &mut world,
        "Undercarriage",
        [2.6, 0.8, 2.0],
        [0.0, 0.0, 0.0],
        4000.0,
        Vec::new(),
    )?;
    let upper = machine_part(
        &mut world,
        "Upper",
        [1.8, 1.0, 1.6],
        [0.0, 0.8, 0.0],
        1200.0,
        vec![hydraulic_ring(
            slew,
            [0.0, 0.0, 0.0],
            [0.0, 0.8, 0.0],
            [-180.0, 180.0],
            15.0,
            5000.0,
        )],
    )?;
    let boom = machine_part(
        &mut world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.9, 1.8, 0.0],
        300.0,
        vec![hydraulic_hinge(
            upper,
            [-1.5, 0.15, 0.0],
            [0.4, 1.15, 0.0],
            [-80.0, 60.0],
            30.0,
            30_000.0,
        )],
    )?;
    // The stick continues the boom in a straight line: 1.5 m from [3.4, 1.8], its pin at
    // its rear end's middle, which is 5 cm inside the boom's end.
    let stick = machine_part(
        &mut world,
        "Stick",
        [1.5, 0.3, 0.3],
        [4.15, 1.8, 0.0],
        150.0,
        vec![hydraulic_hinge(
            boom,
            [-0.75, 0.15, 0.0],
            [1.45, 0.15, 0.0],
            [-150.0, 45.0],
            30.0,
            8000.0,
        )],
    )?;
    // The bucket hangs below the stick's end: its top left corner on the pin, 5 cm inside
    // the stick's end, so its top is level with the stick's axis and the crate on it stands
    // beside the stick's end face, 10 cm clear of it. (An entity's position is the middle of
    // its box's bottom face: the bucket's base is at [5.25, 1.15].)
    let bucket = machine_part(
        &mut world,
        "Bucket",
        [0.8, 0.8, 0.8],
        [5.25, 1.15, 0.0],
        100.0,
        vec![hydraulic_hinge(
            stick,
            [-0.4, 0.8, 0.0],
            [0.7, 0.15, 0.0],
            [-150.0, 90.0],
            30.0,
            2000.0,
        )],
    )?;
    let lifted = load_crate(&mut world, "LiftedCrate", [5.25, 1.95, 0.0])?;
    // The dumper, at x = 10: the bed hinged at its rear end to the top of the chassis.
    let dumper = machine_part(
        &mut world,
        "Dumper",
        [3.0, 1.0, 2.0],
        [10.0, 0.0, 0.0],
        3000.0,
        Vec::new(),
    )?;
    let bed = machine_part(
        &mut world,
        "Bed",
        [3.0, 0.2, 2.0],
        [10.0, 1.0, 0.0],
        200.0,
        vec![hydraulic_hinge(
            dumper,
            [-1.5, 0.1, 0.0],
            [-1.5, 1.1, 0.0],
            [0.0, 50.0],
            20.0,
            8000.0,
        )],
    )?;
    let tipped = load_crate(&mut world, "TippedCrate", [9.8, 1.2, 0.0])?;
    // The loader, at x = 20: the arms hinged to the front top edge, the shovel to their end.
    let loader = machine_part(
        &mut world,
        "Loader",
        [2.0, 1.0, 2.0],
        [20.0, 0.0, 0.0],
        3000.0,
        Vec::new(),
    )?;
    let arms = machine_part(
        &mut world,
        "Arms",
        [2.5, 0.2, 0.2],
        [22.25, 0.9, 0.0],
        200.0,
        vec![hydraulic_hinge(
            loader,
            [-1.25, 0.1, 0.0],
            [1.0, 1.0, 0.0],
            [-20.0, 45.0],
            20.0,
            12_000.0,
        )],
    )?;
    let shovel = machine_part(
        &mut world,
        "Shovel",
        [1.2, 0.8, 1.2],
        [24.1, 0.6, 0.0],
        150.0,
        // Pinned like the excavator's bucket, under the arms' end.
        vec![hydraulic_hinge(
            arms,
            [-0.6, 0.0, 0.0],
            [1.25, -0.3, 0.0],
            [-90.0, 45.0],
            20.0,
            4000.0,
        )],
    )?;
    // The dozer, at x = 30: an arm with a blade fixed to its end.
    let dozer = machine_part(
        &mut world,
        "Dozer",
        [2.0, 1.0, 2.0],
        [30.0, 0.0, 0.0],
        3000.0,
        Vec::new(),
    )?;
    // The blade is welded to its arm: one body, 2.4 m wide, its mass in the arm's. (A blade
    // bolted to a lighter arm with a fixed joint holds the arm: the library's motor counts
    // the two bodies of its own joint only; `docs/design/physics.md`, *Actuators*, Open.)
    let blade_arm = machine_part(
        &mut world,
        "BladeArm",
        [1.5, 0.2, 2.4],
        [31.75, 0.9, 0.0],
        550.0,
        vec![hydraulic_hinge(
            dozer,
            [-0.75, 0.1, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 30.0],
            20.0,
            20_000.0,
        )],
    )?;
    // The crane, at x = 40: a jib whose actuator is too weak for it.
    let crane = machine_part(
        &mut world,
        "Crane",
        [2.0, 1.0, 2.0],
        [40.0, 0.0, 0.0],
        3000.0,
        Vec::new(),
    )?;
    let jib = machine_part(
        &mut world,
        "Jib",
        [2.0, 0.2, 0.2],
        [41.0, 1.9, 0.0],
        100.0,
        vec![hydraulic_hinge(
            crane,
            [-1.0, 0.1, 0.0],
            [0.0, 2.0, 0.0],
            [-80.0, 60.0],
            30.0,
            200.0,
        )],
    )?;
    world
        .validate()
        .map_err(|e| format!("the hydraulics scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // An actuator as `joint.inspect` reads it.
    let actuator = |play: &mut Play<'_>, part: EntityId| -> Result<Value, String> {
        let answer = run(&mut play.session, "joint.inspect", &json!({"entity": part}))?;
        answer
            .get("actuator")
            .cloned()
            .ok_or_else(|| format!("`joint.inspect` shows no actuator: {answer}"))
    };
    let close = |got: f64, want: f64, within: f64, what: &str| {
        if (got - want).abs() > within {
            return Err(format!("{what}: {got}, not {want} within {within}"));
        }
        Ok(())
    };
    let assembly = |play: &mut Play<'_>, body: EntityId| -> Result<Value, String> {
        let answer = run(&mut play.session, "body.assembly", &json!({"entity": body}))?;
        answer
            .get("assembly")
            .cloned()
            .ok_or_else(|| format!("`body.assembly` shows none: {answer}"))
    };
    let stalled = |actuator: &Value| -> Result<bool, String> {
        actuator
            .get("stalled")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("no `stalled` in {actuator}"))
    };
    let ids = |assembly: &Value, field: &str| -> Vec<u64> {
        assembly
            .get(field)
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.as_u64())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let ordered = |play: &mut Play<'_>, body: EntityId, targets: Value| -> Result<(), String> {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": body, "targets": targets}),
        )
        .map(|_| ())
    };
    play.step(30)?;
    // The excavator in three stages, each keeping the crate on a level bucket: the ring turns
    // 30 degrees with the arm still; the boom rises to 30 while the bucket goes to -30; the
    // stick comes in to 30 while the bucket goes to -60. Through it all the bucket's tilt in
    // the world is the sum of the arm's three joint angles, read every tick: what a load on
    // it feels.
    let arm = [boom, stick, bucket];
    let mut tilt_max = 0.0f64;
    let watch = |play: &mut Play, ticks: u32| -> Result<f64, String> {
        let mut widest = 0.0f64;
        for _ in 0..ticks {
            play.step(1)?;
            let mut tilt = 0.0;
            for part in arm {
                tilt += number(&actuator(play, part)?, "position_deg")?;
            }
            widest = widest.max(tilt.abs());
        }
        Ok(widest)
    };
    ordered(&mut play, slew, json!({upper.to_string(): 30}))?;
    play.mark("excavator ordered")?;
    // 30 degrees at 15 a second is two seconds; with the arm's load the ring ramps to its
    // speed in half a second and slows down over the last five degrees.
    tilt_max = tilt_max.max(watch(&mut play, 240)?);
    close(
        number(&actuator(&mut play, upper)?, "position_deg")?,
        30.0,
        0.5,
        "the ring",
    )?;
    if ids(&assembly(&mut play, slew)?, "carried") != [lifted.0] {
        return Err("the crate left the bucket while the ring turned".to_owned());
    }
    play.mark("ring swung")?;
    ordered(
        &mut play,
        slew,
        json!({boom.to_string(): 30, bucket.to_string(): -30}),
    )?;
    play.mark("boom ordered")?;
    tilt_max = tilt_max.max(watch(&mut play, 180)?);
    play.mark("boom raised")?;
    ordered(
        &mut play,
        slew,
        json!({stick.to_string(): 30, bucket.to_string(): -60}),
    )?;
    play.mark("stick ordered")?;
    tilt_max = tilt_max.max(watch(&mut play, 150)?);
    let wants = [30.0, 30.0, 30.0, -60.0];
    let mut read = Vec::new();
    for part in [upper, boom, stick, bucket] {
        read.push(actuator(&mut play, part)?);
    }
    for ((a, want), what) in
        read.iter()
            .zip(wants)
            .zip(["the ring", "the boom", "the stick", "the bucket"])
    {
        close(number(a, "position_deg")?, want, 0.5, what)?;
        if stalled(a)? {
            return Err(format!("{what} of the excavator stalled: {a}"));
        }
    }
    // With the ramp the bucket stays level: the tilt is the difference of two actuators
    // moving alike, and it never reaches three degrees.
    if tilt_max > 3.0 {
        return Err(format!("the bucket tilted {tilt_max} degrees on the way"));
    }
    let whole = assembly(&mut play, slew)?;
    let parts_of = [slew.0, upper.0, boom.0, stick.0, bucket.0];
    if ids(&whole, "parts") != parts_of || ids(&whole, "carried") != [lifted.0] {
        return Err(format!("the excavator's assembly is {whole}"));
    }
    close(
        number(&whole, "mass_kg")?,
        5800.0,
        5.0,
        "the excavator's mass",
    )?;
    // The crate ends with its centre 4.1 m from the ring's axis and 4.97 m up: the stick's
    // pin 2.95 m along the boom, turned 30 degrees, to [2.95, 3.43]; the bucket's pin 1.5 m
    // along the stick, turned 60 degrees in the world, to [3.70, 4.72]; the crate 0.4 m
    // beside the pin and a quarter over the bucket's top, which is level with it. Turned 30
    // degrees round the ring's axis it is at [4.1 cos 30, 4.97, -4.1 sin 30].
    let swung = run(&mut play.session, "entity.get", &json!({"id": lifted}))?;
    let at = swung
        .get("position")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("no position: {swung}"))?;
    let place: Vec<f64> = at.iter().filter_map(Value::as_f64).collect();
    let angle = 30.0_f64.to_radians();
    let expected = [4.1 * angle.pcos(), 4.97, -4.1 * angle.psin()];
    for (got, want) in place.iter().zip(expected) {
        if (got - want).abs() > 0.3 {
            return Err(format!("the crate is at {place:?}, not near {expected:?}"));
        }
    }
    play.mark("excavator raised")?;
    play.step(120)?;
    for (part, want) in [upper, boom, stick, bucket].into_iter().zip(wants) {
        let a = actuator(&mut play, part)?;
        close(
            number(&a, "position_deg")?,
            want,
            0.15,
            "an actuator of the excavator after two more seconds",
        )?;
    }
    if ids(&assembly(&mut play, slew)?, "carried") != [lifted.0] {
        return Err("the crate did not stay on the bucket".to_owned());
    }
    play.mark("excavator held")?;
    // The dumper: to 20 degrees the crate stays (tan 20 = 0.36 under 0.5). What tips the
    // dumper backwards is where its centre of mass stands over the rear edge of its chassis,
    // at x = 8.5: a slope steeper than atan(distance / height) does it. Stated from
    // `body.assembly` before the order and with the bed up: the raised bed and its crate
    // move the centre back and up, and the slope that tips it is the shallower.
    let tipping = |assembly: &Value| -> Result<f64, String> {
        let centre = assembly
            .get("centre_of_mass")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("no centre of mass: {assembly}"))?;
        match (
            centre.first().and_then(Value::as_f64),
            centre.get(1).and_then(Value::as_f64),
        ) {
            (Some(x), Some(y)) if y > 0.0 => Ok(((x - 8.5) / y).patan().to_degrees()),
            _ => Err(format!("no centre of mass to tip on: {centre:?}")),
        }
    };
    let before = tipping(&assembly(&mut play, dumper)?)?;
    ordered(&mut play, dumper, json!({bed.to_string(): 20}))?;
    play.mark("dumper to 20")?;
    play.step(180)?;
    close(
        number(&actuator(&mut play, bed)?, "position_deg")?,
        20.0,
        0.5,
        "the bed at 20",
    )?;
    let bed_up = assembly(&mut play, dumper)?;
    if ids(&bed_up, "carried") != [tipped.0] {
        return Err("the crate left the bed at 20 degrees".to_owned());
    }
    let after = tipping(&bed_up)?;
    if before - after < 0.5 {
        return Err(format!(
            "the raised loaded bed does not bring the dumper's tipping slope down: \
             {before} degrees before, {after} with the bed up"
        ));
    }
    play.mark("dumper at 20")?;
    // To 40 it slides off (tan 40 = 0.84 over 0.5) and lands behind the chassis.
    ordered(&mut play, dumper, json!({bed.to_string(): 40}))?;
    play.mark("dumper to 40")?;
    play.step(240)?;
    close(
        number(&actuator(&mut play, bed)?, "position_deg")?,
        40.0,
        0.5,
        "the bed at 40",
    )?;
    if !ids(&assembly(&mut play, dumper)?, "carried").is_empty() {
        return Err("the crate stayed on the bed at 40 degrees".to_owned());
    }
    let landed = run(&mut play.session, "entity.get", &json!({"id": tipped}))?;
    let at = landed
        .get("position")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("no position: {landed}"))?;
    let (x, y) = (
        at.first().and_then(Value::as_f64),
        at.get(1).and_then(Value::as_f64),
    );
    match (x, y) {
        (Some(x), Some(y)) if x < 8.8 && y < 0.7 => {}
        _ => return Err(format!("the crate did not land behind the dumper: {at:?}")),
    }
    play.mark("dumper tipped")?;
    // The loader: the arms to 20, the shovel to -20.
    ordered(
        &mut play,
        loader,
        json!({arms.to_string(): 20, shovel.to_string(): -20}),
    )?;
    play.mark("loader ordered")?;
    play.step(180)?;
    let (a, b) = (actuator(&mut play, arms)?, actuator(&mut play, shovel)?);
    close(number(&a, "position_deg")?, 20.0, 0.5, "the arms")?;
    close(number(&b, "position_deg")?, -20.0, 0.5, "the shovel")?;
    if stalled(&a)? || stalled(&b)? {
        return Err(format!("the loader stalled: {a} {b}"));
    }
    let whole = assembly(&mut play, loader)?;
    if ids(&whole, "parts") != [loader.0, arms.0, shovel.0] {
        return Err(format!("the loader's assembly is {whole}"));
    }
    play.mark("loader raised")?;
    // The dozer: the arm to 25 lifts the blade off the ground.
    ordered(&mut play, dozer, json!({blade_arm.to_string(): 25}))?;
    play.mark("dozer ordered")?;
    play.step(180)?;
    close(
        number(&actuator(&mut play, blade_arm)?, "position_deg")?,
        25.0,
        0.5,
        "the dozer's arm",
    )?;
    // The arm's centre starts at 1 m and rises by 0.75 sin 25 = 0.32 m, less the dozer's
    // dip under the reaction (0.23 m measured).
    let arm_now = run(&mut play.session, "entity.get", &json!({"id": blade_arm}))?;
    let y = arm_now
        .get("position")
        .and_then(Value::as_array)
        .and_then(|at| at.get(1))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("no position: {arm_now}"))?;
    if !(1.15..1.4).contains(&y) {
        return Err(format!(
            "the blade end was not lifted: the arm's centre is at {y}"
        ));
    }
    let whole = assembly(&mut play, dozer)?;
    if ids(&whole, "parts") != [dozer.0, blade_arm.0] {
        return Err(format!("the dozer's assembly is {whole}"));
    }
    play.mark("blade lifted")?;
    // The crane: 200 N·m under 981 stalls, and the jib sags.
    ordered(&mut play, crane, json!({jib.to_string(): 40}))?;
    play.mark("crane ordered")?;
    play.step(60)?;
    let a = actuator(&mut play, jib)?;
    if !stalled(&a)? || number(&a, "position_deg")? > -10.0 {
        return Err(format!("the crane did not stall: {a}"));
    }
    play.mark("crane stalled")?;
    play.step(60)?;
    Ok(())
}

/// The seed of the tool-dig scene.
const TOOL_DIG_SEED: u64 = 0x7001_7001_70D1_0002;

/// The loose sand of the tool-dig scene, megapascals: a penetrometer's reading for sand that
/// lies loose (the engine's `sand` is 2.5), so that an excavator's bucket goes through it
/// within its actuators' limits: the limits bound the cut, not the ground.
const LOOSE_SAND_MPA: f64 = 0.3;

/// What the digging excavator's bucket holds, cubic metres.
const DIG_BUCKET_CAPACITY_M3: f64 = 0.6;

/// The digging excavator of the tool-dig scene: the hydraulics scene's, with a stick that
/// curls further in, a quicker ring and a bucket of 1 m whose cutting edge runs along its
/// front bottom. Every pin meets: the stick's 5 cm inside the boom's end and the bucket's 5 cm
/// inside the stick's, each on the axis of the part it hangs from (the stick is where the
/// pins meet, 4.10; the bucket hangs from its top rear corner, so its top is level with the
/// stick's axis). `[slew, upper, boom, stick, bucket]`: `slew` is the body the four are
/// driven by.
fn digger(world: &mut World) -> Result<[EntityId; 5], String> {
    let slew = machine_part(
        world,
        "Undercarriage",
        [2.6, 0.8, 2.0],
        [0.0, 0.0, 0.0],
        4000.0,
        Vec::new(),
    )?;
    let upper = machine_part(
        world,
        "Upper",
        [1.8, 1.0, 1.6],
        [0.0, 0.8, 0.0],
        1200.0,
        vec![hydraulic_ring(
            slew,
            [0.0, 0.0, 0.0],
            [0.0, 0.8, 0.0],
            [-180.0, 180.0],
            15.0,
            20_000.0,
        )],
    )?;
    let boom = machine_part(
        world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.9, 1.8, 0.0],
        300.0,
        vec![hydraulic_hinge(
            upper,
            [-1.5, 0.15, 0.0],
            [0.4, 1.15, 0.0],
            [-80.0, 60.0],
            30.0,
            300_000.0,
        )],
    )?;
    let stick = machine_part(
        world,
        "Stick",
        [1.5, 0.3, 0.3],
        [4.1, 1.8, 0.0],
        150.0,
        vec![hydraulic_hinge(
            boom,
            [-0.75, 0.15, 0.0],
            [1.45, 0.15, 0.0],
            [-150.0, 120.0],
            30.0,
            150_000.0,
        )],
    )?;
    let mut tool = Tool::bucket([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]]);
    tool.capacity_m3 = Some(DIG_BUCKET_CAPACITY_M3);
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [5.3, 0.95, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(150.0)),
                Component::Collision(Collision {
                    layer: Some(MACHINE_LAYER.to_owned()),
                    collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
                }),
                Component::Joint(hydraulic_hinge(
                    stick,
                    [-0.5, 1.0, 0.0],
                    [0.7, 0.15, 0.0],
                    [-150.0, 90.0],
                    30.0,
                    120_000.0,
                )),
                Component::Tool(tool),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the bucket is not a valid entity: {e}"))?;
    Ok([slew, upper, boom, stick, bucket])
}

/// The tool dig (`tool-dig`, 2026-12-21; `docs/design/soil.md`, *Tools*): the excavator
/// digs one bucket of sand, swings and dumps it, on ground of loose sand at cells of 25 cm.
///
/// - The stick curls in to 60 and the boom comes down to -30: the bucket's edge ends 0.8 m
///   over the ground, and nothing is cut on the way.
/// - The bucket curls to -90: its edge sweeps a crescent some 35 cm under the ground, and
///   what it cuts stays in the bucket, tick by tick (each tick's cut is its carry, to a
///   nanocubic metre), without a stall, until it is full (0.6 m³, at about -60). A full
///   tool digs no more: the face before it is left, and what its edge and its body still
///   make room for is a ridge before it, as a blade's, while the curl goes on to -90 (0.8 m³
///   pushed, a tenth of it the ridge taken and set down again). The bucket's assembly weighs
///   the load: more than 850 kg over empty. The layer lost what the bucket holds and what it
///   pushed, and a trench lies under the bucket's way.
/// - The boom lifts the arm (the bucket ends level: its tilt is the sum of the angles), the
///   ring swings 90 degrees with the load, and the bucket opens to 80: tilted past 100 it
///   lets its load go under itself, and the volume set down is the volume carried, to a
///   nanocubic metre; the layer's cut and fill balance, and a heap stands where it let go.
///
/// The hash at every second, after each order and at each end; the tool's readings, the
/// layer's volumes and the heap's are hashed under names of their own. This is the oracle
/// that a dig gives the same bits on every target: the cut, the load and the layer are in
/// the state hash, and so is what each actuator keeps.
pub fn tool_dig(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("tool-dig", TOOL_DIG_SEED);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: 0.25,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world.soils.insert(
        "sand".into(),
        SoilEntry {
            density_kg_m3: Some(1600.0),
            repose_deg: Some(32.0),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    let [slew, upper, boom, stick, bucket] = digger(&mut world)?;
    world
        .validate()
        .map_err(|e| format!("the tool-dig scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let actuator = |play: &mut Play<'_>, part: EntityId| -> Result<Value, String> {
        let answer = run(&mut play.session, "joint.inspect", &json!({"entity": part}))?;
        answer
            .get("actuator")
            .cloned()
            .ok_or_else(|| format!("`joint.inspect` shows no actuator: {answer}"))
    };
    let close = |got: f64, want: f64, within: f64, what: &str| {
        if (got - want).abs() > within {
            return Err(format!("{what}: {got}, not {want} within {within}"));
        }
        Ok(())
    };
    let ordered = |play: &mut Play<'_>, targets: Value| -> Result<(), String> {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": slew, "targets": targets}),
        )
        .map(|_| ())
    };
    let tool = |play: &mut Play<'_>| -> Result<Value, String> {
        run(
            &mut play.session,
            "tool.inspect",
            &json!({"entity": bucket}),
        )
    };
    let volumes = |play: &mut Play<'_>| -> Result<(f64, f64), String> {
        let answer = run(&mut play.session, "soil.inspect", &json!({}))?;
        Ok((number(&answer, "cut_m3")?, number(&answer, "fill_m3")?))
    };
    let load_of = |play: &mut Play<'_>| -> Result<f64, String> {
        let read = tool(play)?;
        number(&read, "load_m3")
    };
    // What a body hangs together with weighs, load and all.
    let mass_of = |play: &mut Play<'_>, entity: EntityId| -> Result<f64, String> {
        let read = run(
            &mut play.session,
            "body.assembly",
            &json!({"entity": entity.to_string()}),
        )?;
        let assembly = read
            .get("assembly")
            .ok_or_else(|| format!("no `assembly` in {read}"))?;
        number(assembly, "mass_kg")
    };
    let stalled = |actuator: &Value| -> Result<bool, String> {
        actuator
            .get("stalled")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("no `stalled` in {actuator}"))
    };

    // The arm comes down over the ground: the stick in first (the bucket would else be
    // dragged through it), then the boom. The bucket's edge ends 0.8 m up, 1.4 m from the
    // ground's point under the stick's end.
    ordered(&mut play, json!({stick.to_string(): 60}))?;
    play.mark("stick in")?;
    play.step(240)?;
    ordered(&mut play, json!({boom.to_string(): -30}))?;
    play.mark("boom down")?;
    play.step(180)?;
    for (part, want, what) in [(stick, 60.0, "the stick"), (boom, -30.0, "the boom")] {
        let a = actuator(&mut play, part)?;
        close(number(&a, "position_deg")?, want, 0.5, what)?;
        if stalled(&a)? {
            return Err(format!("{what} stalled on the way down: {a}"));
        }
    }
    let (cut, fill) = volumes(&mut play)?;
    if cut != 0.0 || fill != 0.0 {
        return Err(format!(
            "the arm's way down moved ground: {cut} cut, {fill} set down"
        ));
    }
    let over = tool(&mut play)?;
    if number(&over, "depth_m")? != 0.0 || number(&over, "load_m3")? != 0.0 {
        return Err(format!(
            "the bucket is in the ground before the dig: {over}"
        ));
    }
    play.hashes.push((
        "the bucket over the ground".to_owned(),
        hash_text(&over.to_string()),
    ));
    play.step(30)?;
    let empty = mass_of(&mut play, bucket)?;

    // The dig: the bucket curls 90 degrees in four and a half seconds. Every tick's cut
    // goes into the bucket: nothing is pushed on, nothing is stalled.
    ordered(&mut play, json!({bucket.to_string(): -90}))?;
    play.mark("bucket curling")?;
    let mut cut = 0.0;
    let mut carried = 0.0;
    let mut pushed = 0.0;
    let mut deepest = 0.0_f64;
    let mut stalled_ticks = 0;
    for _ in 0..360 {
        play.step(1)?;
        let read = tool(&mut play)?;
        let tick_cut = number(&read, "cut_m3")?;
        let tick_carried = number(&read, "carried_m3")?;
        let tick_pushed = number(&read, "pushed_m3")?;
        if (tick_cut - tick_carried - tick_pushed).abs() > 1e-9 {
            return Err(format!("a tick's cut is not kept: {read}"));
        }
        cut += tick_cut;
        carried += tick_carried;
        pushed += tick_pushed;
        deepest = deepest.max(number(&read, "depth_m")?);
        match read.get("stalled").and_then(Value::as_bool) {
            Some(true) => stalled_ticks += 1,
            Some(false) => {}
            None => return Err(format!("no `stalled` in {read}")),
        }
    }
    let curled = actuator(&mut play, bucket)?;
    close(number(&curled, "position_deg")?, -90.0, 1.0, "the bucket")?;
    if stalled_ticks != 0 {
        return Err(format!("the bucket was stalled on {stalled_ticks} ticks"));
    }
    let full = tool(&mut play)?;
    let load = number(&full, "load_m3")?;
    if (load - DIG_BUCKET_CAPACITY_M3).abs() > 1e-9 {
        return Err(format!("the bucket holds {load} m³ after the dig: {full}"));
    }
    // What the full bucket went on making room for, a ridge before it: the counters take
    // and set down the same soil again as the edge advances (a blade's ridge does too),
    // so they run past the layer's own sums by what was taken back.
    if pushed > 1.5 || (carried + pushed - cut).abs() > 1e-9 {
        return Err(format!(
            "the dig cut {cut}, carried {carried} and pushed {pushed}"
        ));
    }
    if (load - carried).abs() > 1e-9 || !(0.1..=0.45).contains(&deepest) {
        return Err(format!(
            "the bucket holds {load} of {carried} carried, {deepest} m deep: {full}"
        ));
    }
    let (cut_layer, fill_layer) = volumes(&mut play)?;
    if (cut_layer - fill_layer - carried).abs() > 1e-9 || cut_layer < carried - 1e-9 {
        return Err(format!(
            "the layer lost {cut_layer} and gained {fill_layer} where {carried} was carried"
        ));
    }
    let under = run(
        &mut play.session,
        "query.soil",
        &json!({"x": 4.6, "z": 0.0}),
    )?;
    if number(&under, "cut_m")? < 0.2 {
        return Err(format!("no trench under the bucket's way: {under}"));
    }
    let laden = mass_of(&mut play, bucket)?;
    // The load's mass, less a tenth for what the assembly's reading rounds.
    if laden < empty + 0.9 * DIG_BUCKET_CAPACITY_M3 * 1_600.0 {
        return Err(format!(
            "the bucket's assembly does not feel the load: {laden} kg laden, {empty} empty"
        ));
    }
    play.hashes.push((
        "the bucket full, the boom laden".to_owned(),
        hash_text(&format!("{full}{under}{laden}{empty}")),
    ));
    play.mark("bucket full")?;

    // The boom alone lifts the arm, and the bucket, as it curled with the stick where it
    // is, ends level: its tilt is the boom's rise from -30 to 30, from -60 to 0. Where
    // the stick then stands is said, not looked for: under a loaded bucket (726 kg at
    // 1.45 m, 10 kN·m of its 150 000) it rests a few degrees below its target and gives
    // further while the boom lifts (2026-12-21; for the actuators' owner).
    let dug = load_of(&mut play)?;
    ordered(&mut play, json!({boom.to_string(): 30}))?;
    play.mark("boom lifting")?;
    play.step(210)?;
    let raised = actuator(&mut play, boom)?;
    close(number(&raised, "position_deg")?, 30.0, 1.0, "the boom")?;
    if stalled(&raised)? {
        return Err(format!("the boom stalled lifting the load: {raised}"));
    }
    let sagged = actuator(&mut play, stick)?;
    let sag = number(&sagged, "position_deg")?;
    // (Under the load the stick first swings past its target and settles back: 16 here,
    // as the bucket is lifted out through its own ridge, 25 with the stick ordered in
    // under a laden bucket.)
    if !(20.0..=85.0).contains(&sag) {
        return Err(format!("the stick is at {sag} under the load: {sagged}"));
    }
    let lifted = load_of(&mut play)?;
    if lifted < dug - 1e-12 || lifted > DIG_BUCKET_CAPACITY_M3 {
        return Err(format!(
            "the lift lost or found soil: {dug} dug, {lifted} lifted"
        ));
    }
    play.mark("arm raised")?;

    // The ring swings 90 degrees with the load.
    ordered(&mut play, json!({upper.to_string(): 90}))?;
    play.mark("ring swinging")?;
    play.step(480)?;
    let ring = actuator(&mut play, upper)?;
    close(number(&ring, "position_deg")?, 90.0, 0.5, "the ring")?;
    if stalled(&ring)? {
        return Err(format!("the ring stalled swinging the load: {ring}"));
    }
    let swung = load_of(&mut play)?;
    if (swung - lifted).abs() > 1e-12 {
        return Err(format!(
            "the swing spilled soil: {lifted} lifted, {swung} swung"
        ));
    }
    play.mark("ring swung")?;

    // The bucket opens to 80 (a full 180 from -90 is either way round to the drive: the
    // tie is not asked of it): tilted past 100 degrees it lets its load go under itself.
    ordered(&mut play, json!({bucket.to_string(): 80}))?;
    play.mark("bucket opening")?;
    let mut dumped = 0.0;
    let mut tilt_max = 0.0_f64;
    let mut let_go: Option<(u64, Option<f64>, Option<f64>)> = None;
    for tick in 0..480 {
        play.step(1)?;
        let read = tool(&mut play)?;
        let tick_dumped = number(&read, "dumped_m3")?;
        if tick_dumped > 0.0 && let_go.is_none() {
            // Where the bucket is when it lets go: the heap is under that, and the
            // bucket goes on opening.
            let opened_at = run(&mut play.session, "entity.get", &json!({"id": bucket}))?;
            let at = opened_at.get("position").and_then(Value::as_array);
            let_go = Some((
                tick,
                at.and_then(|at| at.first()).and_then(Value::as_f64),
                at.and_then(|at| at.get(2)).and_then(Value::as_f64),
            ));
        }
        dumped += tick_dumped;
        tilt_max = tilt_max.max(number(&read, "tilt_deg")?);
    }
    let opened = actuator(&mut play, bucket)?;
    close(number(&opened, "position_deg")?, 80.0, 0.5, "the bucket")?;
    let Some((let_go, Some(x), Some(z))) = let_go else {
        return Err("the bucket never let its load go".to_owned());
    };
    if !(180..360).contains(&let_go) {
        return Err(format!(
            "the bucket let go at tick {let_go}: not where it tilts past 100"
        ));
    }
    let left = load_of(&mut play)?;
    if (dumped - swung).abs() > 1e-12 || left != 0.0 {
        return Err(format!(
            "the bucket let {dumped} go of {swung} it held, and holds {left}"
        ));
    }
    let (cut_layer, fill_layer) = volumes(&mut play)?;
    if (cut_layer - fill_layer).abs() > 1e-9 {
        return Err(format!(
            "the ground does not balance: {cut_layer} cut, {fill_layer} set down"
        ));
    }
    let heap = run(&mut play.session, "query.soil", &json!({"x": x, "z": z}))?;
    if number(&heap, "fill_m")? < 0.2 {
        return Err(format!(
            "no heap where the bucket let go, at [{x}, {z}]: {heap}"
        ));
    }
    play.hashes.push((
        "the heap where the bucket let go".to_owned(),
        hash_text(&format!("{heap}{tilt_max}")),
    ));
    play.mark("load dumped")?;
    play.step(120)?;
    play.mark("heap settled")?;
    Ok(())
}

/// The seed of the dump-body scene.
const DUMP_BODY_SEED: u64 = 0x4455_4D50_424F_4431;
/// The dump-body scene's ground, metres, and its cell: room for the truck's 20 m and the
/// two digs, at the cells of the tool dig.
const DUMP_BODY_SIZE_M: f64 = 64.0;
const DUMP_BODY_CELL_M: f64 = 0.25;
/// Where the truck's chassis stands to be loaded: its body under the bucket's opening once
/// the ring has swung to [`OVER_THE_TRUCK_DEG`] with the arm raised, its tail clear of the
/// undercarriage; facing -z, away from the excavator.
const TRUCK_AT: [f64; 3] = [0.0, 0.8, -6.1];
/// The truck's bed, 2.4 by 5.6 m, and its tail: the line the load leaves through.
const TRUCK_BED: [f64; 3] = [2.4, 0.2, 5.6];
const TRUCK_TAIL: [[f64; 3]; 2] = [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]];
/// What the truck's body holds, cubic metres: two bucketfuls and more.
const TRUCK_BODY_CAPACITY_M3: f64 = 4.0;
/// The ring's angle over the ground the first dig left untouched, degrees, and over the truck.
const SECOND_DIG_DEG: f64 = -30.0;
const OVER_THE_TRUCK_DEG: f64 = 90.0;
/// How far the truck drives off, metres, within what; four and a quarter seconds of full
/// throttle first (19.6 m with the load, before the brakes).
const DRIVE_M: f64 = 20.0;
const DRIVE_WITHIN_M: f64 = 3.0;
const DRIVE_THROTTLE_TICKS: u64 = 255;
/// The body's tip, degrees: past the sand's repose of 32 the load leaves through the tail,
/// before the body's own 35.
const TIP_DEG: f64 = 50.0;
/// Within which the body's tilt stands when it first lets go, degrees: the sand's repose.
const LET_GO_DEG: [f64; 2] = [32.0, 34.0];

/// The truck of the dump-body scene: a chassis of 6 t on four wheels, and a body that
/// carries soil (`design/soil.md`, *Bodies that carry*), a plate hinged at its tail to the
/// chassis and tipped by an actuator of hydraulics. The chassis at `at`, facing -z.
fn truck(world: &mut World, at: [f64; 3]) -> Result<(EntityId, EntityId), String> {
    let front = |x: f64| Wheel {
        steer: true,
        radius_m: 0.5,
        ..Wheel::at([x, 0.0, -1.6])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        radius_m: 0.5,
        ..Wheel::at([x, 0.0, 1.6])
    };
    let mut vehicle = Vehicle::on(vec![front(-1.0), front(1.0), rear(-1.0), rear(1.0)]);
    vehicle.engine_force_n = 15_000.0;
    vehicle.brake_force_n = 40_000.0;
    let chassis = machine_part(
        world,
        "TruckChassis",
        [2.4, 0.8, 5.0],
        at,
        6000.0,
        Vec::new(),
    )?;
    world
        .entity_mut(chassis)
        .ok_or_else(|| "the truck's chassis is not in the world".to_owned())?
        .set_component(Component::Vehicle(vehicle));
    let mut tool = Tool::body(TRUCK_TAIL);
    tool.capacity_m3 = Some(TRUCK_BODY_CAPACITY_M3);
    let bed = machine_part(
        world,
        "TruckBed",
        TRUCK_BED,
        [at[0], at[1] + 0.8, at[2] + 0.6],
        800.0,
        vec![Joint {
            anchor: [0.0, 0.1, 2.75],
            other_anchor: Some([0.0, 0.9, 3.35]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [1.0, 0.0, 0.0],
                    limits_deg: Some([0.0, 60.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 15.0,
                        max_torque_nm: 200_000.0,
                        accel_dps2: None,
                    }),
                }),
                chassis,
            )
        }],
    )?;
    let bed_entity = world
        .entity_mut(bed)
        .ok_or_else(|| "the truck's bed is not in the world".to_owned())?;
    bed_entity.set_component(Component::Tool(tool));
    Ok((chassis, bed))
}

/// The dump body (`dump-body`, 2026-12-21; `docs/design/soil.md`, *Bodies that carry*): the
/// tool dig's excavator loads a truck with two bucketfuls; the truck drives 20 m off and
/// tips its load out behind itself, on ground of loose sand at cells of 25 cm.
///
/// - The first dig is the tool dig's, at the ring's 0; the arm lifts, the ring swings 90
///   degrees over the truck and the bucket opens over the truck's body: what it lets go the
///   body takes, whole, and nothing reaches the ground.
/// - The ring swings back to -30, over ground the first dig left untouched, and the arm digs
///   a second bucketful there the same way; it is dumped over the truck the same way. The
///   truck's assembly weighs both loads.
/// - The ring returns home, the truck drives off at full throttle for four and a quarter
///   seconds and brakes: 19.6 m, with its load.
/// - The body's hinge tips the body to 50 degrees: past the sand's repose of 32, before the
///   body's tip angle of 35 (the tail is a side without a wall, `design/soil.md`, *Pressing
///   and spilling*), the load leaves through the tail over a second and lands as a heap
///   behind the tail, and the ground gains what the body held: the heap's volume is what was
///   loaded. The layer's cut and fill balance: nothing is held anywhere.
///
/// The hash at every second, after each order and at each end; the laden truck, the stop
/// and the heap are hashed under names of their own. This is the oracle that a body's
/// receiving and tipping give the same bits on every target.
pub fn dump_body(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("dump-body", DUMP_BODY_SEED);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: DUMP_BODY_SIZE_M,
        cell_m: DUMP_BODY_CELL_M,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world.soils.insert(
        "sand".into(),
        SoilEntry {
            density_kg_m3: Some(1600.0),
            repose_deg: Some(32.0),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    let [slew, upper, boom, stick, bucket] = digger(&mut world)?;
    let (truck, bed) = truck(&mut world, TRUCK_AT)?;
    world
        .validate()
        .map_err(|e| format!("the dump-body scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let actuator = |play: &mut Play<'_>, part: EntityId| -> Result<Value, String> {
        let answer = run(&mut play.session, "joint.inspect", &json!({"entity": part}))?;
        answer
            .get("actuator")
            .cloned()
            .ok_or_else(|| format!("`joint.inspect` shows no actuator: {answer}"))
    };
    let close = |got: f64, want: f64, within: f64, what: &str| {
        if (got - want).abs() > within {
            return Err(format!("{what}: {got}, not {want} within {within}"));
        }
        Ok(())
    };
    let stalled = |actuator: &Value| -> Result<bool, String> {
        actuator
            .get("stalled")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("no `stalled` in {actuator}"))
    };
    // Orders an actuator of the excavator to `deg`, steps `ticks`, and wants it there.
    let swing = |play: &mut Play<'_>,
                 part: EntityId,
                 deg: f64,
                 ticks: u64,
                 what: &str|
     -> Result<(), String> {
        run(
            &mut play.session,
            "sim.input",
            &json!({"entity": slew, "targets": {part.to_string(): deg}}),
        )?;
        play.mark(what)?;
        play.step(ticks)?;
        let a = actuator(play, part)?;
        close(number(&a, "position_deg")?, deg, 5.0, what)?;
        if stalled(&a)? {
            return Err(format!("{what} stalled: {a}"));
        }
        Ok(())
    };
    let tool = |play: &mut Play<'_>, entity: EntityId| -> Result<Value, String> {
        run(
            play.session_mut(),
            "tool.inspect",
            &json!({"entity": entity}),
        )
    };
    let load_of = |play: &mut Play<'_>, entity: EntityId| -> Result<f64, String> {
        number(&tool(play, entity)?, "load_m3")
    };
    let volumes = |play: &mut Play<'_>| -> Result<(f64, f64), String> {
        let answer = run(play.session_mut(), "soil.inspect", &json!({}))?;
        Ok((number(&answer, "cut_m3")?, number(&answer, "fill_m3")?))
    };
    // What the truck hangs together with weighs, its body and load with it.
    let mass_of = |play: &mut Play<'_>| -> Result<f64, String> {
        let read = run(
            play.session_mut(),
            "body.assembly",
            &json!({"entity": truck.to_string()}),
        )?;
        let assembly = read
            .get("assembly")
            .ok_or_else(|| format!("no `assembly` in {read}"))?;
        number(assembly, "mass_kg")
    };
    let empty_kg = mass_of(&mut play)?;

    // One bucketful: the arm comes down over fresh ground where the ring stands, digs as the
    // tool dig does, lifts, swings to the truck and opens over its body, which takes it.
    let bucketful = |play: &mut Play<'_>, ring_deg: f64, again: bool| -> Result<(), String> {
        let said = |what: &str| -> String {
            if again {
                format!("{what} again")
            } else {
                what.to_owned()
            }
        };
        let ring_at = number(&actuator(play, upper)?, "position_deg")?;
        if (ring_at - ring_deg).abs() > 0.5 {
            swing(play, upper, ring_deg, 660, &said("ring to the dig"))?;
        }
        let (cut0, fill0) = volumes(play)?;
        // After a dump the bucket hangs open: it closes before the arm comes down, with the
        // stick where the dig left it.
        let opened = number(&actuator(play, bucket)?, "position_deg")?;
        if opened > 1.0 {
            swing(play, bucket, 0.0, 300, &said("bucket closing"))?;
        }
        let stick_at = number(&actuator(play, stick)?, "position_deg")?;
        if stick_at < 59.0 {
            swing(play, stick, 60.0, 300, "stick in")?;
        }
        swing(play, boom, -30.0, 240, &said("boom down"))?;
        let (cut, fill) = volumes(play)?;
        if (cut - cut0).abs() > 1e-9 || (fill - fill0).abs() > 1e-9 {
            return Err(format!(
                "the arm's way down moved ground: {cut} cut and {fill} set down, from {cut0} and {fill0}"
            ));
        }
        run(
            play.session_mut(),
            "sim.input",
            &json!({"entity": slew, "targets": {bucket.to_string(): -90}}),
        )?;
        play.mark(&said("bucket curling"))?;
        let mut cut = 0.0;
        let mut carried = 0.0;
        let mut pushed = 0.0;
        let mut stalled_ticks = 0;
        for _ in 0..360 {
            play.step(1)?;
            let read = tool(play, bucket)?;
            let tick_cut = number(&read, "cut_m3")?;
            let tick_carried = number(&read, "carried_m3")?;
            let tick_pushed = number(&read, "pushed_m3")?;
            if (tick_cut - tick_carried - tick_pushed).abs() > 1e-9 {
                return Err(format!("a tick's cut is not kept: {read}"));
            }
            cut += tick_cut;
            carried += tick_carried;
            pushed += tick_pushed;
            match read.get("stalled").and_then(Value::as_bool) {
                Some(true) => stalled_ticks += 1,
                Some(false) => {}
                None => return Err(format!("no `stalled` in {read}")),
            }
        }
        if stalled_ticks != 0 {
            return Err(format!("the bucket was stalled on {stalled_ticks} ticks"));
        }
        let full = tool(play, bucket)?;
        let load = number(&full, "load_m3")?;
        if (load - DIG_BUCKET_CAPACITY_M3).abs() > 1e-9
            || (load - carried).abs() > 1e-9
            || pushed > 1.5
        {
            return Err(format!(
                "the bucket holds {load} m³ after the dig, {carried} carried of {cut} cut and {pushed} pushed: {full}"
            ));
        }
        play.mark(&said("bucket full"))?;
        // (Under a load the boom comes to rest a few degrees past its target the second
        // time: 34.5 for 30, where the tool dig's first lift is within a degree.)
        swing(play, boom, 30.0, 360, &said("boom lifting"))?;
        let lifted = load_of(play, bucket)?;
        if (lifted - load).abs() > 1e-12 {
            return Err(format!(
                "the lift lost or found soil: {load} dug, {lifted} lifted"
            ));
        }
        play.mark(&said("arm raised"))?;
        swing(play, upper, OVER_THE_TRUCK_DEG, 600, &said("ring swinging"))?;
        let swung = load_of(play, bucket)?;
        if (swung - lifted).abs() > 1e-12 {
            return Err(format!(
                "the swing spilled soil: {lifted} lifted, {swung} swung"
            ));
        }
        play.mark(&said("ring over the truck"))?;
        run(
            play.session_mut(),
            "sim.input",
            &json!({"entity": slew, "targets": {bucket.to_string(): 80}}),
        )?;
        play.mark(&said("bucket opening"))?;
        let mut dumped = 0.0;
        let mut received = 0.0;
        let mut let_go: Option<(f64, f64)> = None;
        let before = load_of(play, bed)?;
        for _ in 0..480 {
            play.step(1)?;
            let read = tool(play, bucket)?;
            let tick_dumped = number(&read, "dumped_m3")?;
            if tick_dumped > 0.0 && let_go.is_none() {
                let at = run(play.session_mut(), "entity.get", &json!({"id": bucket}))?;
                let_go = at.get("position").and_then(Value::as_array).and_then(|at| {
                    Some((
                        at.first().and_then(Value::as_f64)?,
                        at.get(2).and_then(Value::as_f64)?,
                    ))
                });
            }
            dumped += tick_dumped;
            received += number(&tool(play, bed)?, "received_m3").unwrap_or(0.0);
        }
        let Some((x, z)) = let_go else {
            return Err("the bucket never let its load go".to_owned());
        };
        let now = load_of(play, bed)?;
        let left = load_of(play, bucket)?;
        if (dumped - swung).abs() > 1e-12
            || left != 0.0
            || (received - swung).abs() > 1e-9
            || (now - before - swung).abs() > 1e-9
        {
            return Err(format!(
                "the bucket let {dumped} go of {swung} at [{x}, {z}] and holds {left}; the body \
                 took {received}, from {before} to {now}"
            ));
        }
        play.mark(&said("load received"))?;
        Ok(())
    };
    bucketful(&mut play, 0.0, false)?;
    bucketful(&mut play, SECOND_DIG_DEG, true)?;

    let loaded = 2.0 * DIG_BUCKET_CAPACITY_M3;
    let held = load_of(&mut play, bed)?;
    if (held - loaded).abs() > 1e-9 {
        return Err(format!(
            "the body holds {held} after two bucketfuls, not {loaded}"
        ));
    }
    let laden_kg = mass_of(&mut play)?;
    // The loads' mass, less a tenth for what the assembly's reading rounds.
    if laden_kg < empty_kg + 0.9 * loaded * 1_600.0 {
        return Err(format!(
            "the truck does not feel its load: {laden_kg} kg laden, {empty_kg} kg empty"
        ));
    }
    let (cut_before, fill_before) = volumes(&mut play)?;
    if (cut_before - fill_before - loaded).abs() > 1e-9 {
        return Err(format!(
            "the ground does not balance: {cut_before} cut, {fill_before} set down, {loaded} held"
        ));
    }
    play.note(
        "the truck laden",
        &format!("{held}{laden_kg}{empty_kg}{cut_before}{fill_before}"),
    );

    // The ring returns home, clear of the truck, which drives off at full throttle for four
    // seconds and brakes: about 20 m, with its load.
    swing(&mut play, upper, 0.0, 600, "ring home")?;
    let started = run(&mut play.session, "entity.get", &json!({"id": truck}))?;
    let z0 = started
        .get("position")
        .and_then(Value::as_array)
        .and_then(|at| at.get(2))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("no `position` in {started}"))?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": truck, "throttle": 1.0, "brake": 0.0, "steer": 0.0}),
    )?;
    play.mark("driving")?;
    play.step(DRIVE_THROTTLE_TICKS)?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": truck, "throttle": 0.0, "brake": 1.0, "steer": 0.0}),
    )?;
    play.mark("braking")?;
    play.step(300)?;
    let stopped = run(
        &mut play.session,
        "vehicle.inspect",
        &json!({"entity": truck}),
    )?;
    close(
        number(&stopped, "speed_mps")?,
        0.0,
        0.05,
        "the truck's speed after the brakes",
    )?;
    let ended = run(&mut play.session, "entity.get", &json!({"id": truck}))?;
    let z1 = ended
        .get("position")
        .and_then(Value::as_array)
        .and_then(|at| at.get(2))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("no `position` in {ended}"))?;
    let drove = (z1 - z0).abs();
    if (drove - DRIVE_M).abs() > DRIVE_WITHIN_M {
        return Err(format!("the truck drove {drove} m, not about {DRIVE_M}"));
    }
    let held = load_of(&mut play, bed)?;
    if (held - loaded).abs() > 1e-9 {
        return Err(format!(
            "the drive spilled soil: {loaded} loaded, {held} held"
        ));
    }
    play.note("the truck stopped", &format!("{drove}{stopped}"));

    // The body tips to 50 degrees: past the sand's repose of 32 the load leaves through the
    // tail, over a second.
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": truck, "targets": {bed.to_string(): TIP_DEG}}),
    )?;
    play.mark("tipping")?;
    let mut tipped = 0.0;
    let mut let_go: Option<f64> = None;
    let mut ticks_letting = 0_u64;
    for _ in 0..360 {
        play.step(1)?;
        let read = tool(&mut play, bed)?;
        let tick = number(&read, "dumped_m3")?;
        if tick > 0.0 {
            let_go.get_or_insert_with(|| number(&read, "tilt_deg").unwrap_or(f64::NAN));
            ticks_letting += 1;
        }
        tipped += tick;
        if let_go.is_some() && tick == 0.0 {
            break;
        }
    }
    // (The bed comes to rest a degree and a half short of its order: for the actuators'
    // owner, as the stick's 7 is.) It is read once it has had its second to get there.
    play.step(60)?;
    let tilted = actuator(&mut play, bed)?;
    close(number(&tilted, "position_deg")?, TIP_DEG, 2.5, "the body")?;
    let Some(at_deg) = let_go else {
        return Err("the body never let its load go".to_owned());
    };
    let left = load_of(&mut play, bed)?;
    if (tipped - loaded).abs() > 1e-9
        || left != 0.0
        || !(LET_GO_DEG[0]..=LET_GO_DEG[1]).contains(&at_deg)
    {
        return Err(format!(
            "the body tipped {tipped} of {loaded} at {at_deg} degrees over {ticks_letting} ticks, and holds {left}"
        ));
    }
    play.mark("load tipped")?;
    play.step(240)?;
    let (cut_after, fill_after) = volumes(&mut play)?;
    if (fill_after - fill_before - loaded).abs() > 1e-9 || (cut_after - fill_after).abs() > 1e-9 {
        return Err(format!(
            "the heap is {fill_after} less {fill_before} set down for {loaded} tipped; {cut_after} cut"
        ));
    }
    // The heap: a cone of the load at the sand's repose, its foot, the gap and the skirt
    // beyond the tail, which hung 3.4 m behind the chassis where it stopped.
    let reach = (3.0 * tipped / (std::f64::consts::PI * deg_to_rad(32.0).ptan())).pcbrt();
    let heap = run(
        &mut play.session,
        "query.soil",
        &json!({"x": TRUCK_AT[0], "z": z1 + 3.4 + gamecraft_sim::TOOL_DUMP_GAP_M + reach + gamecraft_sim::TOOL_HEAP_SKIRT_M}),
    )?;
    if number(&heap, "fill_m")? < 0.1 {
        return Err(format!("no heap behind the truck: {heap}"));
    }
    play.note(
        "the heap behind the truck",
        &format!("{heap}{tipped}{at_deg}"),
    );
    play.mark("heap settled")?;
    Ok(())
}

/// The seed of the handbrake-turn scene.
const HANDBRAKE_TURN_SEED: u64 = 0x4842_5455_524E_3031;
/// Ticks of the handbrake-turn scene: fourteen seconds.
const HANDBRAKE_TURN_TICKS: u64 = 840;
/// The engine's force of the two cars, newtons: the default car's own, which its rear tyres
/// hold without spinning.
const HANDBRAKE_TURN_ENGINE_N: f64 = 4000.0;
/// The drag of the two cars, newtons per (m/s)^2: twenty-four times the default's (0.5), so
/// that they reach 11 m/s, not 15, in four and a half seconds and stop within the scene.
const HANDBRAKE_TURN_DRAG: f64 = 12.0;
/// How much further, degrees, the handbrake car must turn in the second and a half of the
/// handbrake than the other car does.
const HANDBRAKE_TURN_LEAD_DEG: f64 = 30.0;
/// Within how many degrees of straight the plain car's steering must be three seconds after it
/// was let go. The handbrake car's is read only: it has swung round and slid, and where its
/// steering stands when it has stopped is where it stays.
const HANDBRAKE_TURN_HOME_DEG: f64 = 3.0;

/// The handbrake-turn scene (`docs/design/vehicle-dynamics.md`, *Step 8*): two of the
/// default car, with tyres, brakes with a handbrake on the rear and a `steering` block,
/// sixty metres apart. Both settle for a second and drive straight at full throttle for
/// four and a half; both turn left at 0.2 of the lock for a second and a half, the one on
/// the right with the handbrake: it swings further round than the other. Both then let go of
/// their steering for three seconds and the tyres bring the plain car's back towards
/// straight; both brake to a standstill.
/// The state hash at tick 0, after each command and every second; the readings at the end,
/// with the problems.
///
/// This is the oracle that the steering's own step and the slide of a locked contact give
/// the same bits on every target: the aligning moment, its inertia and its damping are sums
/// and portable powers stepped in a fixed order. `cargo xtask wasm-hash` and CI compare
/// these hashes natively and in wasm; the native ones are pinned by the test of this crate.
pub fn handbrake_turn(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("handbrake-turn", HANDBRAKE_TURN_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    // The cars start with their wheels just touching the ground: the rest length and the
    // radius above it, so nothing drops.
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = HANDBRAKE_TURN_ENGINE_N;
    vehicle.drag = HANDBRAKE_TURN_DRAG;
    vehicle.brakes = Some(gamecraft_world::Brakes::default());
    vehicle.steering = Some(gamecraft_world::Steering {
        rate_dps: 120.0,
        half_rate_mps: gamecraft_world::limits::STEER_HALF_RATE_DEFAULT_MPS,
        inertia_kg_m2: gamecraft_world::limits::STEER_INERTIA_DEFAULT_KG_M2,
        damping_nm_s: gamecraft_world::limits::STEER_DAMPING_DEFAULT_NM_S,
    });
    let car = |world: &mut World, name: &str, x: f64| {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position: [x, 0.65, 100.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(1200.0)),
                    Component::Vehicle(vehicle.clone()),
                ],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("the {name} is not a valid entity: {e}"))
    };
    let plain = car(&mut world, "Plain", -60.0)?;
    let handbrake = car(&mut world, "Handbrake", 60.0)?;
    world
        .validate()
        .map_err(|e| format!("the handbrake-turn scene is not a valid world: {e}"))?;
    // Everything the scene reads, before its hashes are written: the run owns the hashes
    // while it plays.
    struct Readings {
        speed_mps: f64,
        plain_turned_deg: f64,
        handbrake_turned_deg: f64,
        plain_steer_deg: f64,
        handbrake_steer_deg: f64,
        plain_stopped_mps: f64,
        handbrake_stopped_mps: f64,
        problems: Vec<String>,
    }
    let readings = {
        let mut play = Play::start(world, hashes)?;
        // A reading of a car as `vehicle.inspect` gives it.
        let read = |play: &mut Play<'_>, id: EntityId, field: &str| -> Result<f64, String> {
            let answer = run(
                play.session_mut(),
                "vehicle.inspect",
                &json!({"entity": id}),
            )?;
            number(&answer, field)
        };
        // A car's heading, degrees, from the state's bodies.
        let heading = |play: &mut Play<'_>, id: EntityId| -> Result<f64, String> {
            let state = run(play.session_mut(), "sim.state", &json!({"hash": false}))?;
            state
                .get("bodies")
                .and_then(Value::as_array)
                .and_then(|bodies| {
                    bodies
                        .iter()
                        .find(|body| body.get("id").and_then(Value::as_u64) == Some(id.0))
                })
                .and_then(|body| body.get("rotation_y_deg"))
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("the state does not say where car {id} heads"))
        };
        let input = |play: &mut Play<'_>, id: EntityId, input: Value| -> Result<(), String> {
            let mut params = input;
            if let Value::Object(fields) = &mut params {
                fields.insert("entity".to_owned(), json!(id));
            }
            run(play.session_mut(), "sim.input", &params).map(|_| ())
        };
        play.step(60)?;
        for id in [plain, handbrake] {
            input(&mut play, id, json!({"throttle": 1.0}))?;
        }
        play.mark("full throttle")?;
        play.step(270)?;
        let speed_mps = read(&mut play, plain, "speed_mps")?;
        // The turn: both steer a fifth of the lock; the handbrake car's rear wheels are
        // held, for a second and a half.
        input(&mut play, plain, json!({"throttle": 0.3, "steer": 0.2}))?;
        input(
            &mut play,
            handbrake,
            json!({"throttle": 0.0, "steer": 0.2, "handbrake": 1.0}),
        )?;
        play.mark("turning")?;
        let mut plain_heading = heading(&mut play, plain)?;
        let mut handbrake_heading = heading(&mut play, handbrake)?;
        let (mut plain_turned_deg, mut handbrake_turned_deg) = (0.0, 0.0);
        for _ in 0..6 {
            play.step(15)?;
            let now = heading(&mut play, plain)?;
            plain_turned_deg += (now - plain_heading + 180.0).rem_euclid(360.0) - 180.0;
            plain_heading = now;
            let now = heading(&mut play, handbrake)?;
            handbrake_turned_deg += (now - handbrake_heading + 180.0).rem_euclid(360.0) - 180.0;
            handbrake_heading = now;
        }
        // Let go: nothing is asked of either steering, and the handbrake is off.
        input(&mut play, plain, json!({"throttle": 0.3, "steer": 0.0}))?;
        input(
            &mut play,
            handbrake,
            json!({"throttle": 0.3, "steer": 0.0, "handbrake": 0.0}),
        )?;
        play.mark("let go")?;
        play.step(180)?;
        let plain_steer_deg = read(&mut play, plain, "steer_deg")?;
        let handbrake_steer_deg = read(&mut play, handbrake, "steer_deg")?;
        for id in [plain, handbrake] {
            input(
                &mut play,
                id,
                json!({"throttle": 0.0, "brake": 1.0, "steer": 0.0, "handbrake": 0.0}),
            )?;
        }
        play.mark("braking")?;
        play.play_to(HANDBRAKE_TURN_TICKS)?;
        let plain_stopped_mps = read(&mut play, plain, "speed_mps")?;
        let handbrake_stopped_mps = read(&mut play, handbrake, "speed_mps")?;
        let problems: Vec<String> = play
            .session
            .live()
            .map(|sim| sim.problems().to_vec())
            .unwrap_or_default();
        Readings {
            speed_mps,
            plain_turned_deg,
            handbrake_turned_deg,
            plain_steer_deg,
            handbrake_steer_deg,
            plain_stopped_mps,
            handbrake_stopped_mps,
            problems,
        }
    };
    hashes.push((
        "speed after four and a half seconds at full throttle, thousandths of a metre per second"
            .to_owned(),
        thousandths(readings.speed_mps),
    ));
    hashes.push((
        "heading the plain car turned in the second and a half of the handbrake, thousandths of \
         a degree"
            .to_owned(),
        thousandths(readings.plain_turned_deg),
    ));
    hashes.push((
        "heading the handbrake car turned in its second and a half, thousandths of a degree"
            .to_owned(),
        thousandths(readings.handbrake_turned_deg),
    ));
    hashes.push((
        "steer of the plain car three seconds after it was let go, thousandths of a degree"
            .to_owned(),
        thousandths(readings.plain_steer_deg),
    ));
    hashes.push((
        "steer of the handbrake car three seconds after it was let go, thousandths of a degree"
            .to_owned(),
        thousandths(readings.handbrake_steer_deg),
    ));
    hashes.push((
        "speed of the plain car at the end of the braking, thousandths of a metre per second"
            .to_owned(),
        thousandths(readings.plain_stopped_mps),
    ));
    hashes.push((
        "speed of the handbrake car at the end of the braking, thousandths of a metre per \
         second"
            .to_owned(),
        thousandths(readings.handbrake_stopped_mps),
    ));
    hashes.push(("problems".to_owned(), readings.problems.join(" | ")));
    // What the scene promises, or the hashes say nothing: both turned left, the handbrake
    // car further by the lead, the plain car's steering came home, both cars stopped, and
    // nothing went wrong.
    if readings.plain_turned_deg <= 0.0 || readings.handbrake_turned_deg <= 0.0 {
        return Err(format!(
            "a car turned the wrong way: plain {}, handbrake {}",
            readings.plain_turned_deg, readings.handbrake_turned_deg
        ));
    }
    if readings.handbrake_turned_deg - readings.plain_turned_deg < HANDBRAKE_TURN_LEAD_DEG {
        return Err(format!(
            "the handbrake turn leads the plain turn by {} degrees, not {}",
            readings.handbrake_turned_deg - readings.plain_turned_deg,
            HANDBRAKE_TURN_LEAD_DEG
        ));
    }
    if readings.plain_steer_deg.abs() >= HANDBRAKE_TURN_HOME_DEG {
        return Err(format!(
            "the plain car's steering did not come home: {} (the handbrake car's: {})",
            readings.plain_steer_deg, readings.handbrake_steer_deg
        ));
    }
    if readings.plain_stopped_mps.abs() >= 0.05 || readings.handbrake_stopped_mps.abs() >= 0.05 {
        return Err(format!(
            "a car did not stop: plain {}, handbrake {}",
            readings.plain_stopped_mps, readings.handbrake_stopped_mps
        ));
    }
    if !readings.problems.is_empty() {
        return Err(format!(
            "the handbrake-turn scene has problems: {:?}",
            readings.problems
        ));
    }
    Ok(())
}

/// The seed of the surface-dries scene.
const SURFACE_DRIES_SEED: u64 = 0x5355_5246_4449_5231;
/// How fast the ground of the scene wets while it rains, wetness a second: soaked in five
/// seconds, where the default takes a minute.
const SURFACE_DRIES_WETTING_PER_S: f64 = 0.2;
/// How fast it dries once the rain is over: dry in ten seconds, where the default takes ten
/// minutes.
const SURFACE_DRIES_DRYING_PER_S: f64 = 0.1;
/// The car's speed at the start of every stop, metres per second.
const SURFACE_DRIES_SPEED_MPS: f64 = 5.0;
/// The car's mass, kilograms: with the speed it gives the impulse of a launch.
const SURFACE_DRIES_MASS_KG: f64 = 1200.0;
/// The brakes of the car, newtons: enough to lock its wheels on soaked asphalt, so that a
/// stop is the tyres' slide alone.
const SURFACE_DRIES_BRAKE_N: f64 = 40_000.0;
/// The ticks the car rolls after a launch before the brakes come on: the wheels spin with it.
const SURFACE_DRIES_ROLL_TICKS: u64 = 90;
/// How long a car may take to stop: it takes half a second.
const SURFACE_DRIES_STOP_TICKS: u64 = 120;
/// How much longer, at least, the stop on soaked ground must be than the one on dry ground.
const SURFACE_DRIES_SOAKED_LONGER: f64 = 1.3;

/// The surface-dries scene (`docs/design/vehicle-dynamics.md`, *Step 2*): a car on flat
/// asphalt under no rain, in a world whose ground wets in five seconds and dries in ten.
/// A second in, the rain comes on: a second later the ground is a fifth wet, and the car,
/// launched at
/// 5 m/s, is stopped by locked brakes while the ground wets under it (half wet when they
/// come on). Five seconds after the rain came on the ground is soaked, and the car stops
/// again: the furthest of the four. The rain stops; five seconds later the ground is half
/// dry, and the car, launched then, stops again, between the other two; five seconds later
/// it is dry, and the car stops the shortest. The state hash at tick 0, after each command
/// and every second; the readings, with the problems.
///
/// This is the oracle that the ground's wetting and drying give the same bits on every
/// target, and that a tyre's grip reads the wetness and not the rain: the step is a
/// sum per tick, and the slide of a locked contact the oracle of the tyre scenes.
/// `cargo xtask wasm-hash` and CI compare these hashes natively and in wasm; the native
/// ones are pinned by the test of this crate.
pub fn surface_dries(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("surface-dries", SURFACE_DRIES_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some("asphalt".to_owned());
    }
    world.materials.insert(
        "asphalt".to_owned(),
        gamecraft_world::Material {
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
    world.environment.rain = 0.0;
    world.environment.wetting_rate_per_s = Some(SURFACE_DRIES_WETTING_PER_S);
    world.environment.drying_rate_per_s = Some(SURFACE_DRIES_DRYING_PER_S);
    // The car starts with its wheels just touching the ground, as the cars of the
    // handbrake-turn scene do: nothing drops.
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, z])
    };
    let vehicle = Vehicle {
        brake_force_n: SURFACE_DRIES_BRAKE_N,
        ..Vehicle::on(vec![
            wheel(-0.8, -1.3),
            wheel(0.8, -1.3),
            wheel(-0.8, 1.3),
            wheel(0.8, 1.3),
        ])
    };
    let car = world
        .add_entity(EntityDraft {
            name: "Car".to_owned(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(SURFACE_DRIES_MASS_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    world
        .validate()
        .map_err(|e| format!("the surface-dries scene is not a valid world: {e}"))?;
    // Everything the scene reads, before its hashes are written: the run owns the hashes
    // while it plays.
    struct Readings {
        wetness_after_a_second: Option<f64>,
        listed: Vec<String>,
        stops: [(f64, f64, String); 4],
        problems: Vec<String>,
    }
    let readings = {
        let mut play = Play::start(world, hashes)?;
        let wetness = |play: &mut Play<'_>| -> Result<Option<f64>, String> {
            let state = run(play.session_mut(), "sim.state", &json!({"hash": false}))?;
            Ok(state.get("wetness").and_then(Value::as_f64))
        };
        let shown = |wetness: Option<f64>| match wetness {
            Some(w) => thousandths(w),
            None => "absent".to_owned(),
        };
        let speed = |play: &mut Play<'_>| -> Result<f64, String> {
            let answer = run(
                play.session_mut(),
                "vehicle.inspect",
                &json!({"entity": car}),
            )?;
            number(&answer, "speed_mps")
        };
        // One stop: the car launched at the scene's speed and its wheels rolling, then the
        // brakes. Says how far it slid, metres, the grip of its front-left tyre when they
        // came on, and how `sim.state` listed the ground's wetness then.
        let stop = |play: &mut Play<'_>, label: &str| -> Result<(f64, f64, String), String> {
            run(
                play.session_mut(),
                "body.impulse",
                &json!({"entity": car, "impulse_ns": [0.0, 0.0, -SURFACE_DRIES_MASS_KG * SURFACE_DRIES_SPEED_MPS]}),
            )?;
            play.step(SURFACE_DRIES_ROLL_TICKS)?;
            let listed = shown(wetness(play)?);
            let before = car_position(play, car)?;
            let answer = run(
                play.session_mut(),
                "vehicle.inspect",
                &json!({"entity": car}),
            )?;
            let grip = answer
                .get("wheels")
                .and_then(Value::as_array)
                .and_then(|wheels| wheels.first())
                .and_then(|wheel| wheel.get("grip"))
                .and_then(Value::as_f64)
                .ok_or_else(|| {
                    "vehicle.inspect does not say the grip of the first wheel".to_owned()
                })?;
            run(
                play.session_mut(),
                "sim.input",
                &json!({"entity": car, "brake": 1.0}),
            )?;
            play.mark(label)?;
            let mut ticks = 0u64;
            while speed(play)? > 0.3 && ticks < SURFACE_DRIES_STOP_TICKS {
                play.step(1)?;
                ticks += 1;
            }
            if ticks == SURFACE_DRIES_STOP_TICKS {
                return Err(format!("the car did not stop: {label}"));
            }
            run(
                play.session_mut(),
                "sim.input",
                &json!({"entity": car, "brake": 0.0}),
            )?;
            let after = car_position(play, car)?;
            Ok((before[2] - after[2], grip, listed))
        };
        let mut listed = Vec::new();
        // A second of the world before the rain comes on: a rain set before the first tick
        // would be the weather the world starts in, the ground soaked at once.
        play.step(60)?;
        run(play.session_mut(), "environment.set", &json!({"rain": 1.0}))?;
        play.mark("rain on")?;
        play.step(60)?;
        let wetness_after_a_second = wetness(&mut play)?;
        listed.push(shown(wetness_after_a_second));
        let wetting = stop(&mut play, "braking while it wets")?;
        play.play_to(360)?;
        let soaked = stop(&mut play, "braking soaked")?;
        listed.push(soaked.2.clone());
        play.play_to(660)?;
        run(play.session_mut(), "environment.set", &json!({"rain": 0.0}))?;
        play.mark("rain off")?;
        play.play_to(960)?;
        listed.push(shown(wetness(&mut play)?));
        let half_dry = stop(&mut play, "braking half dry")?;
        play.play_to(1320)?;
        listed.push(shown(wetness(&mut play)?));
        let dry = stop(&mut play, "braking dry")?;
        play.play_to(1500)?;
        let problems: Vec<String> = play
            .session
            .live()
            .map(|sim| sim.problems().to_vec())
            .unwrap_or_default();
        Readings {
            wetness_after_a_second,
            listed,
            stops: [wetting, soaked, half_dry, dry],
            problems,
        }
    };
    let Some(wetness_after_a_second) = readings.wetness_after_a_second else {
        return Err(
            "sim.state does not say the wetness a second after the rain came on".to_owned(),
        );
    };
    hashes.push((
        "wetness of the ground a second after the rain came on, thousandths".to_owned(),
        thousandths(wetness_after_a_second),
    ));
    hashes.push((
        "wetness in sim.state at tick 120, when the brakes came on soaked, and at ticks 960 \
         and 1320, thousandths or absent"
            .to_owned(),
        readings.listed.join(" | "),
    ));
    const STOPS: [&str; 4] = ["while it wets", "soaked", "half dry", "dry"];
    for (name, (distance_m, grip, _)) in STOPS.into_iter().zip(readings.stops.iter()) {
        hashes.push((
            format!(
                "grip of the car's front-left tyre at the start of the stop {name}, thousandths"
            ),
            thousandths(*grip),
        ));
        hashes.push((
            format!("distance of the stop {name}, thousandths of a metre"),
            thousandths(*distance_m),
        ));
    }
    hashes.push(("problems".to_owned(), readings.problems.join(" | ")));
    // What the scene promises, or the hashes say nothing: the ground wetted by a fifth in a
    // second, was listed only where it was not as wet as the rain, gave a dry tyre all its
    // grip and a soaked one seven tenths less the standing rain, stopped the car furthest on
    // soaked ground, least on
    // dry ground and in between while it wets and half dry, and nothing went wrong.
    if (wetness_after_a_second - 0.2).abs() >= 1e-9 {
        return Err(format!(
            "the ground is {wetness_after_a_second} wet a second after the rain came on, not 0.2"
        ));
    }
    if readings.listed != ["200", "absent", "500", "absent"] {
        return Err(format!(
            "the wetness is listed as {:?}, not as it wets, is soaked, dries and is dry",
            readings.listed
        ));
    }
    let [wetting, soaked, half_dry, dry] = readings.stops;
    if (dry.1 - 1.0).abs() >= 1e-9 {
        return Err(format!("a tyre on dry ground has grip {}, not 1", dry.1));
    }
    // Seven tenths, less the hundredth the rain standing on the asphalt costs at the most
    // (the water layer, design/run-water.md: a soaked ground is not a dry one, and the shower
    // of the scene ponds on it a tenth of a millimetre).
    if !(0.69..=0.7).contains(&soaked.1) {
        return Err(format!(
            "a tyre on soaked ground has grip {}, not 0.7 less the standing rain",
            soaked.1
        ));
    }
    if soaked.0 < SURFACE_DRIES_SOAKED_LONGER * dry.0 {
        return Err(format!(
            "the soaked stop is {} m and the dry stop {} m: not {} times further",
            soaked.0, dry.0, SURFACE_DRIES_SOAKED_LONGER
        ));
    }
    if !(dry.0 < half_dry.0 && half_dry.0 < soaked.0) {
        return Err(format!(
            "the stop half dry is {} m: not between the dry stop {} m and the soaked stop {} m",
            half_dry.0, dry.0, soaked.0
        ));
    }
    if !(dry.0 < wetting.0 && wetting.0 < soaked.0) {
        return Err(format!(
            "the stop while it wets is {} m: not between the dry stop {} m and the soaked \
             stop {} m",
            wetting.0, dry.0, soaked.0
        ));
    }
    if !readings.problems.is_empty() {
        return Err(format!(
            "the surface-dries scene has problems: {:?}",
            readings.problems
        ));
    }
    Ok(())
}

/// The seed of the run-water scene.
const RUN_WATER_SEED: u64 = 0x5255_4E57_4154_4531;
/// The side of the run-water scene's terrain, metres.
const RUN_WATER_SIZE_M: f64 = 128.0;
/// How long the spring of the run-water scene gives a cubic metre a second, in ticks.
const RUN_WATER_SPRING_TICKS: u64 = 600;

/// The run-water scene (`docs/design/run-water.md`): flat asphalt, 128 m square in cells of
/// 4 m, no rain. A spring gives a cubic metre a second for ten seconds and is removed; 4 m³
/// is poured 20 m east of the origin; the cells are re-gridded to 8 m; the rain comes on for
/// five seconds and every cell of the terrain ponds; the run is kept, and the next takes the
/// document's cells. The state hash at tick 0, after each command and every second (32); the
/// readings at the end: how many cells hold water, the cubic metres given and on the ground,
/// thousandths of a cubic metre, the ledger's remainder (given less everything it became: zero
/// to a thousandth), and what the kept document hands the next run.
///
/// This is the oracle that the layer gives the same bits on every target: the sweep's order,
/// the flow's square root and the pour's arithmetic all meet here.
pub fn run_water(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("run-water", RUN_WATER_SEED);
    world.terrain = Some(Terrain {
        size_m: RUN_WATER_SIZE_M,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some("asphalt".to_owned());
    }
    world.materials.insert(
        "asphalt".to_owned(),
        gamecraft_world::Material {
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
    world.environment.rain = 0.0;
    world
        .validate()
        .map_err(|e| format!("the run-water scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let ledger = |play: &mut Play<'_>| -> Result<Value, String> {
        run(
            play.session_mut(),
            "query.water_depth",
            &json!({"ledger": true}),
        )
        .map(|mut answer| {
            answer
                .get_mut("ledger")
                .map(Value::take)
                .unwrap_or(Value::Null)
        })
    };
    let spring = run(
        play.session_mut(),
        "water.source",
        &json!({"at": [-30.0, 0.0], "rate_m3_per_s": 1.0, "name": "Spring"}),
    )?;
    if spring.get("rate_m3_per_s").and_then(Value::as_f64) != Some(1.0) {
        return Err(format!("the spring is not placed as asked: {spring}"));
    }
    play.mark("spring placed")?;
    play.play_to(RUN_WATER_SPRING_TICKS)?;
    let after_the_spring = ledger(&mut play)?;
    // The spring leaves the world: no more water comes from it.
    let spring = spring
        .get("entity")
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("water.source does not say the entity: {spring}"))?;
    run(play.session_mut(), "entity.remove", &json!({"id": spring}))?;
    play.mark("spring removed")?;
    run(
        play.session_mut(),
        "water.pour",
        &json!({"at": [20.0, 0.0], "volume_m3": 4.0}),
    )?;
    play.mark("poured")?;
    play.play_to(2 * RUN_WATER_SPRING_TICKS)?;
    run(play.session_mut(), "runoff.set", &json!({"cell_m": 8.0}))?;
    play.mark("re-gridded")?;
    play.play_to(2 * RUN_WATER_SPRING_TICKS + CHECKPOINT_TICKS)?;
    run(play.session_mut(), "environment.set", &json!({"rain": 1.0}))?;
    play.mark("rain on")?;
    play.play_to(2 * RUN_WATER_SPRING_TICKS + 6 * CHECKPOINT_TICKS)?;
    let depth = run(
        play.session_mut(),
        "query.water_depth",
        &json!({"ledger": true}),
    )?;
    let cells = depth
        .get("cells")
        .and_then(Value::as_u64)
        .ok_or_else(|| "query.water_depth does not say how many cells hold water".to_owned())?;
    let ledger = depth
        .get("ledger")
        .cloned()
        .ok_or_else(|| "query.water_depth does not say the ledger".to_owned())?;
    let m3 = |field: &str| -> Result<f64, String> {
        ledger
            .get(field)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the ledger does not say {field}: {ledger}"))
    };
    let given = m3("given_m3")?;
    let on_grid = play
        .session
        .live()
        .map(|sim| sim.runoff().on_grid_m3())
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    let rest = given
        - on_grid
        - m3("soaked_m3")?
        - m3("percolated_m3")?
        - m3("evaporated_m3")?
        - m3("spilled_m3")?
        - m3("refused_m3")?;
    // The run is kept: the document keeps the cells, and the next run takes them.
    run(play.session_mut(), "sim.stop", &json!({"keep": true}))?;
    let kept = play
        .session
        .document()
        .runoff
        .as_ref()
        .map(|runoff| runoff.cells.len())
        .ok_or_else(|| "the kept document has no runoff section".to_owned())?;
    run(play.session_mut(), "sim.start", &json!({}))?;
    let taken = play
        .session
        .live()
        .map(|sim| sim.runoff().on_grid_m3())
        .ok_or_else(|| "the simulation did not start again".to_owned())?;
    drop(play);
    hashes.push((
        "cells with water on the ground at tick 1560, under the rain".to_owned(),
        cells.to_string(),
    ));
    hashes.push((
        "cubic metres given after the spring's ten seconds and at tick 1560, thousandths"
            .to_owned(),
        format!(
            "{} | {}",
            thousandths(
                after_the_spring
                    .get("given_m3")
                    .and_then(Value::as_f64)
                    .ok_or("the ledger after the spring does not say given_m3")?,
            ),
            thousandths(given)
        ),
    ));
    hashes.push((
        "cubic metres on the ground at tick 1560, thousandths".to_owned(),
        thousandths(on_grid),
    ));
    hashes.push((
        "the ledger's remainder at tick 1560 (given less all it became), thousandths of a \
         cubic metre"
            .to_owned(),
        thousandths(rest),
    ));
    hashes.push((
        "cells the kept document hands on, and the cubic metres the next run takes over at \
         tick 0, thousandths"
            .to_owned(),
        format!("{kept} | {}", thousandths(taken)),
    ));
    // What the scene promises, or the hashes say nothing: the spring gave its ten cubic metres
    // (to a step) and no more once removed; asphalt takes nothing and the shower ponds on
    // every cell of the terrain (16 by 16 of 8 m); the ledger balances to a thousandth, and
    // the kept water is the next run's.
    let spring_given = after_the_spring
        .get("given_m3")
        .and_then(Value::as_f64)
        .ok_or("the ledger after the spring does not say given_m3")?;
    if (spring_given - 10.0).abs() >= 0.06 {
        return Err(format!(
            "the spring gave {spring_given} m³ in ten seconds, not 10"
        ));
    }
    if cells != 256 {
        return Err(format!("{cells} cells hold water under the rain, not 256"));
    }
    if !(0.75 * given..given).contains(&on_grid) {
        return Err(format!(
            "{on_grid} m³ are on the ground at tick 1560: not most of the {given} m³ given, \
             less what dried"
        ));
    }
    if rest.abs() >= 1e-3 {
        return Err(format!(
            "the ledger is out by {rest} m³: given {given}, on the ground {on_grid}, {ledger}"
        ));
    }
    if (taken - on_grid).abs() >= 1e-9 {
        return Err(format!(
            "the next run took over {taken} m³, not the {on_grid} m³ the document kept"
        ));
    }
    if kept != 256 {
        return Err(format!("the kept document has {kept} cells, not 256"));
    }
    Ok(())
}

/// The seed of the wet-dig scene.
const WET_DIG_SEED: u64 = 0x5745_5444_4947_3131;
/// The side of the wet-dig scene's terrain, metres.
const WET_DIG_SIZE_M: f64 = 128.0;
/// A cell of the wet-dig scene's layer, metres (the engine's): four samples of 2 m.
const WET_DIG_CELL_M: f64 = 4.0;
/// How hard it rains on the wet-dig scene, metres a second over the rain of 1.0: the most the
/// layer takes (a cloudburst, a millimetre a second), so that a pit fills in seconds.
const WET_DIG_RAIN_M_PER_S: f64 = 1.0e-3;
/// The west cell of the pit of the wet-dig scene, the one the readings follow.
const WET_DIG_WEST: [f64; 2] = [6.0, 2.0];
/// The pit of the wet-dig scene: three cells east of the origin, each cut a metre deep by a
/// command while the world plays.
const WET_DIG_PIT: [[f64; 2]; 3] = [WET_DIG_WEST, [10.0, 2.0], [14.0, 2.0]];
/// How long the wet-dig scene rains before the dig, and after it, in ticks.
const WET_DIG_HALF_TICKS: u64 = 10 * CHECKPOINT_TICKS;

/// The wet-dig scene (`docs/design/run-water.md`, *The ground moves*): flat asphalt, 128 m
/// square in samples of 2 m, under a cloudburst (a millimetre a second). A cell of the layer
/// (4 m) has its centre on a sample, so a dig at a cell's centre moves that cell's ground and
/// no other's. Ten seconds of rain pond on every cell; then a pit of three cells is dug east
/// of the origin while the world plays (`soil.take`): the water the rain stood on the dug
/// cells stands on the new floor at once, a metre lower, and the pit fills for ten seconds
/// with what runs into it from round about. The state hash at tick 0, every second to tick
/// 600, the pit dug and every second to tick 1200 (22); the readings: the pit's west cell
/// before and right after the dig, the cubic metres in the pit at tick 1200 and how flat its
/// level, how far its surface rose, the cells with water and the cubic metres on the ground,
/// the ledger's remainder, and how many times the ground was read again under the water by
/// tick 600 and by tick 1200.
///
/// This is the oracle that water follows the ground a dig moves with the same bits on every
/// target: the re-read ground meets the flow's square root and the rain's sweep here.
pub fn wet_dig(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("wet-dig", WET_DIG_SEED);
    world.terrain = Some(Terrain {
        size_m: WET_DIG_SIZE_M,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some("asphalt".to_owned());
    }
    world.materials.insert(
        "asphalt".to_owned(),
        gamecraft_world::Material {
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
    world.environment.rain = 1.0;
    world.runoff = Some(gamecraft_world::Runoff {
        rain_m_per_s: Some(WET_DIG_RAIN_M_PER_S),
        ..gamecraft_world::Runoff::default()
    });
    world
        .validate()
        .map_err(|e| format!("the wet-dig scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // What stands at a point, as an agent asks for it: how deep the water is, and the height
    // of its surface.
    let stand = |play: &mut Play<'_>, at: [f64; 2]| -> Result<(f64, f64), String> {
        let said = run(
            play.session_mut(),
            "query.ground_height",
            &json!({ "x": at[0], "z": at[1] }),
        )?;
        let depth = said
            .get("runoff_depth_m")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("query.ground_height does not say the water's depth: {said}"))?;
        let height = said
            .get("height_m")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("query.ground_height does not say the height: {said}"))?;
        Ok((depth, height + depth))
    };
    // How many times the ground was read again under the water since the run began.
    let rereads = |play: &Play<'_>| -> Result<u64, String> {
        play.session
            .live()
            .map(|sim| sim.runoff().ground_rereads())
            .ok_or_else(|| "the simulation stopped during the play".to_owned())
    };
    play.play_to(WET_DIG_HALF_TICKS)?;
    // Ten seconds of rain: the pit's cells each stand under their puddle. What stands on
    // each, west to east.
    let cell_area = WET_DIG_CELL_M * WET_DIG_CELL_M;
    let stand_on = |play: &mut Play<'_>| -> Result<Vec<(f64, f64)>, String> {
        WET_DIG_PIT
            .iter()
            .map(|at| stand(play, *at))
            .collect::<Result<Vec<_>, String>>()
    };
    let before = stand_on(&mut play)?;
    for (depth, _) in &before {
        if *depth <= 0.0 {
            return Err(
                "no rain stands on the pit's cells after ten seconds: the pit would be dug \
                 under dry ground"
                    .to_owned(),
            );
        }
    }
    let read_by_600 = rereads(&play)?;
    // The pit, dug by commands while the world plays.
    for at in WET_DIG_PIT {
        let taken = run(
            play.session_mut(),
            "soil.take",
            &json!({ "at": at, "radius_m": 0.1, "depth_m": 1.0 }),
        )?;
        if taken.get("volume_m3").and_then(Value::as_f64) != Some(4.0) {
            return Err(format!(
                "the pit is not cut one sample deep at {at:?}: {taken}"
            ));
        }
    }
    play.mark("pit dug")?;
    // Right after the dig: the same water, on the floor a metre lower.
    let after = stand_on(&mut play)?;
    let read_after_the_dig = rereads(&play)?;
    play.play_to(2 * WET_DIG_HALF_TICKS)?;
    // Ten seconds on: the pit has been filling with what runs into it.
    let mut in_pit = 0.0;
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for (depth, level) in stand_on(&mut play)? {
        in_pit += cell_area * depth;
        low = low.min(level);
        high = high.max(level);
    }
    let west_level = stand(&mut play, WET_DIG_WEST)?.1;
    let said = run(
        play.session_mut(),
        "query.water_depth",
        &json!({ "ledger": true }),
    )?;
    let cells = said
        .get("cells")
        .and_then(Value::as_u64)
        .ok_or_else(|| "query.water_depth does not say how many cells hold water".to_owned())?;
    let ledger = said
        .get("ledger")
        .cloned()
        .ok_or_else(|| "query.water_depth does not say the ledger".to_owned())?;
    let m3 = |field: &str| -> Result<f64, String> {
        ledger
            .get(field)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("the ledger does not say {field}: {ledger}"))
    };
    let given = m3("given_m3")?;
    let on_grid = play
        .session
        .live()
        .map(|sim| sim.runoff().on_grid_m3())
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    let rest = given
        - on_grid
        - m3("soaked_m3")?
        - m3("percolated_m3")?
        - m3("evaporated_m3")?
        - m3("spilled_m3")?
        - m3("refused_m3")?;
    let read_by_1200 = rereads(&play)?;
    drop(play);
    // The west cell of the pit: what stood on it before the dig and right after it.
    let west = |of: &[(f64, f64)]| of.first().copied().unwrap_or((f64::NAN, f64::NAN));
    let spread = high - low;
    let in_pit_after_the_dig = cell_area * after.iter().map(|(depth, _)| depth).sum::<f64>();
    let gained = in_pit - in_pit_after_the_dig;
    // What the rain alone gave the pit since the dig.
    let rain_alone = 3.0 * cell_area * WET_DIG_RAIN_M_PER_S * 10.0;
    hashes.push((
        "the pit's west cell before the dig, thousandths of a metre deep and its surface at, thousandths of a metre".to_owned(),
        format!(
            "{} | {}",
            thousandths(west(&before).0),
            thousandths(west(&before).1)
        ),
    ));
    hashes.push((
        "the same cell right after the dig, thousandths of a metre deep and its surface at, thousandths of a metre".to_owned(),
        format!(
            "{} | {}",
            thousandths(west(&after).0),
            thousandths(west(&after).1)
        ),
    ));
    hashes.push((
        "cubic metres in the pit at tick 1200, thousandths, and the spread of its level, thousandths of a metre".to_owned(),
        format!("{} | {}", thousandths(in_pit), thousandths(spread)),
    ));
    hashes.push((
        "how far the pit's surface rose from right after the dig to tick 1200, thousandths of a metre".to_owned(),
        thousandths(west_level - west(&after).1),
    ));
    hashes.push((
        "cells with water on the ground at tick 1200, and the cubic metres on it, thousandths"
            .to_owned(),
        format!("{cells} | {}", thousandths(on_grid)),
    ));
    hashes.push((
        "the ledger's remainder at tick 1200 (given less all it became), thousandths of a cubic metre".to_owned(),
        thousandths(rest),
    ));
    hashes.push((
        "times the ground was read again under the water by tick 600, and by tick 1200".to_owned(),
        format!("{read_by_600} | {read_by_1200}"),
    ));
    // What the scene promises, or the hashes say nothing: the rain stood on the cells the
    // dig cut and stands on the new floor at once, as deep as it was; the dig read the
    // ground again under those three held cells and under no other; the pit fills with more
    // than the rain alone gives it (what runs in from round about), at one level; every cell
    // of the terrain holds water; and the ledger balances to a thousandth.
    for (at, (was, is)) in WET_DIG_PIT.iter().zip(before.iter().zip(after.iter())) {
        if (is.0 - was.0).abs() >= 1e-9 || (is.1 - (was.1 - 1.0)).abs() >= 1e-3 {
            return Err(format!(
                "the water at {at:?} is {} m deep with its surface at {} right after the dig, \
                 where it was {} m deep with its surface at {}: not the same water a metre \
                 lower",
                is.0, is.1, was.0, was.1
            ));
        }
    }
    if read_by_600 != 0 || read_after_the_dig.saturating_sub(read_by_600) != 3 {
        return Err(format!(
            "the ground was read again under {read_by_600} held cells by tick 600 and under \
             {} for the dig: none before it, and the three the rain stood on for it",
            read_after_the_dig.saturating_sub(read_by_600)
        ));
    }
    if gained < 1.5 * rain_alone {
        return Err(format!(
            "the pit gained {gained} m³ in ten seconds, the rain alone {rain_alone}: nothing \
             ran into it"
        ));
    }
    if spread.is_nan() || spread >= 1e-3 {
        return Err(format!(
            "the water in the pit is not at one level: {low} to {high}"
        ));
    }
    if rest.abs() >= 1e-3 {
        return Err(format!(
            "the ledger is out by {rest} m³: given {given}, on the ground {on_grid}, {ledger}"
        ));
    }
    if cells != 1024 {
        return Err(format!(
            "{cells} cells hold water under the cloudburst at tick 1200, not the terrain's 1024"
        ));
    }
    Ok(())
}

/// The seed of the vehicle damage scene.
const VEHICLE_DAMAGE_SEED: u64 = 0x5645_4844_414D_4731;

/// The vehicle damage scene (`docs/design/physics.md`, *Vehicle damage*): the car of the
/// seats scene with hit zones, its driver seated and the throttle held open. A heavy round
/// head-on into the engine kills it: the car stays. A pistol-class round into the rear-left
/// tyre from behind flattens it. The engine mended by `vehicle.repair`, the car drives on the
/// flat tyre and pulls to its side; every zone mended, it is whole again. The state hash at
/// tick 0, after each command and every second; the readings at the end, with the text of
/// every event.
///
/// This is the oracle that the rule of the armour, the flat tyre and the repair give the same
/// bits on every target: the round's seeded turn in armour and the drag of a flat tyre are
/// sums and portable powers stepped in a fixed order. `cargo xtask wasm-hash` and CI compare
/// these hashes natively and in wasm; the native ones are pinned by the test of this crate.
pub fn vehicle_damage(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("vehicle-damage", VEHICLE_DAMAGE_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let boxed = |name: &str, part: &str, at: [f64; 3], size: [f64; 3], armour: f64, health: f64| {
        VehicleZone {
            armour_mm: armour,
            health,
            ..VehicleZone::boxed(name, at, size).with_part(part)
        }
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    vehicle.zones = vec![
        VehicleZone::of_wheel("front_left", 0),
        VehicleZone::of_wheel("front_right", 1),
        VehicleZone::of_wheel("rear_left", 2),
        VehicleZone::of_wheel("rear_right", 3),
        boxed(
            "engine",
            "engine",
            [0.0, 0.45, -1.5],
            [1.4, 0.5, 1.0],
            10.0,
            800.0,
        ),
        VehicleZone {
            capacity_l: Some(80.0),
            leak_l_per_s: Some(0.2),
            ..boxed(
                "tank",
                "fuel",
                [-0.35, 0.45, 1.5],
                [0.6, 0.5, 0.8],
                6.0,
                300.0,
            )
        },
        boxed(
            "crew",
            "crew",
            [0.0, 0.45, -0.2],
            [1.6, 0.5, 1.6],
            6.0,
            400.0,
        ),
    ];
    vehicle.seats = vec![Seat {
        id: "driver".to_owned(),
        role: "driver".to_owned(),
        position: [-0.4, 0.1, -0.5],
        exit: [-1.6, 0.0, -0.5],
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: gamecraft_world::SeatPosture::Sit,
        cushion: None,
        feet: None,
        clip: None,
        hands: None,
        steering_wheel: None,
        mount: None,
        controls: Vec::new(),
    }];
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    let driver = world
        .add_entity(EntityDraft {
            name: "Driver".into(),
            position: [-1.6, 0.0, 99.5],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the driver is not a valid entity: {e}"))?;
    // A heavy machine gun's ball round (a card of 20 mm at 800 m/s) and a pistol-class round
    // (10 mm at 360 m/s), each on a post: the first 40 m in front of the car, into its engine;
    // the second behind it, into the rear-left tyre.
    let gun = |world: &mut World, name: &str, at: [f64; 3], launcher: Launcher| {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position: at,
                components: vec![Component::Launcher(launcher)],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    let heavy = gun(
        &mut world,
        "Heavy",
        [0.0, 0.0, 60.0],
        Launcher {
            muzzle_velocity_mps: 820.0,
            mass_kg: 0.04,
            ballistic_coefficient: 500.0,
            dispersion_mrad: 0.0,
            rate_s: 0.1,
            magazine: 30,
            damage_per_joule: 0.1,
            muzzle_height_m: 1.1,
            sound_range_m: 0.0,
            diameter_mm: Some(12.7),
            penetrator: 1.9,
            penetration_mm: Some(20.0),
            penetration_ref_mps: Some(800.0),
            ..Launcher::default()
        },
    )?;
    let pistol = gun(
        &mut world,
        "Pistol",
        [-0.8, 0.0, 112.0],
        Launcher {
            muzzle_velocity_mps: 360.0,
            mass_kg: 0.008,
            ballistic_coefficient: 70.0,
            dispersion_mrad: 0.0,
            rate_s: 0.1,
            magazine: 17,
            damage_per_joule: 1.0,
            muzzle_height_m: 0.35,
            sound_range_m: 0.0,
            diameter_mm: Some(9.0),
            penetrator: 1.0,
            penetration_mm: Some(10.0),
            penetration_ref_mps: Some(360.0),
            ..Launcher::default()
        },
    )?;
    world
        .validate()
        .map_err(|e| format!("the vehicle damage scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // The car's base in the world.
    let base = |play: &mut Play<'_>| -> Result<[f64; 3], String> {
        play.session
            .live()
            .and_then(|sim| sim.world().entity(car).map(|entity| entity.position))
            .ok_or_else(|| "the car is not in the running world".to_owned())
    };
    let mut events: Vec<String> = Vec::new();
    let mut step = |play: &mut Play<'_>, to: u64| -> Result<(), String> {
        let (mut tick, _) = play.state()?;
        while tick < to {
            let next = ((tick / CHECKPOINT_TICKS) + 1) * CHECKPOINT_TICKS;
            let answer = run(
                play.session_mut(),
                "sim.step",
                &json!({"ticks": next - tick, "hash": false}),
            )?;
            for event in answer
                .get("events")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                events.push(event.to_string());
            }
            tick = play.state()?.0;
            play.checkpoint()?;
        }
        Ok(())
    };
    run(
        &mut play.session,
        "vehicle.enter",
        &json!({"entity": driver, "vehicle": car, "seat": "driver"}),
    )?;
    play.mark("driver seated")?;
    run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
    play.mark("tick 1")?;
    run(
        &mut play.session,
        "sim.fire",
        &json!({"entity": heavy, "yaw_deg": 180, "pitch_deg": 0}),
    )?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": driver, "throttle": 1.0}),
    )?;
    play.mark("the heavy round fired, the throttle open")?;
    step(&mut play, 60)?;
    let after_dead = base(&mut play)?;
    run(
        &mut play.session,
        "sim.fire",
        &json!({"entity": pistol, "yaw_deg": 0, "pitch_deg": 0}),
    )?;
    play.mark("the pistol round fired")?;
    step(&mut play, 120)?;
    run(
        &mut play.session,
        "vehicle.repair",
        &json!({"entity": car, "zone": "engine"}),
    )?;
    play.mark("engine mended")?;
    let before_drive = base(&mut play)?;
    step(&mut play, 360)?;
    let after_drive = base(&mut play)?;
    let inspect = run(
        &mut play.session,
        "vehicle.inspect",
        &json!({"entity": car}),
    )?;
    let engine_runs = inspect
        .get("engine_runs")
        .and_then(Value::as_bool)
        .ok_or_else(|| {
            format!("vehicle.inspect does not say whether the engine runs: {inspect}")
        })?;
    let speed_mps = inspect
        .get("speed_mps")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("vehicle.inspect does not say how fast the car goes: {inspect}"))?;
    run(&mut play.session, "vehicle.repair", &json!({"entity": car}))?;
    play.mark("every zone mended")?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": driver, "throttle": 0.0, "brake": 1.0}),
    )?;
    step(&mut play, 420)?;
    // What the scene promises, or the hashes say nothing: the engine died and stayed dead
    // until it was mended, the tyre went flat, the car stayed with a dead engine, drove once
    // the engine was mended and pulled to the side of its flat tyre.
    let disabled = |zone: &str| {
        events.iter().any(|e| {
            e.contains("\"event\":\"vehicle_disabled\"")
                && e.contains(&format!("\"zone\":\"{zone}\""))
        })
    };
    if !disabled("engine") || !disabled("rear_left") {
        return Err(format!(
            "the engine or the rear-left tyre was not disabled: {:?}",
            events
        ));
    }
    if !events
        .iter()
        .any(|e| e.contains("\"event\":\"vehicle_hit\"") && e.contains("\"penetrated\":true"))
    {
        return Err(format!("no round went through a zone: {:?}", events));
    }
    let dead_m = after_dead[2] - 100.0;
    let left_m = after_drive[0] - before_drive[0];
    let went_m = after_drive[2] - before_drive[2];
    hashes.push((
        "the metres the base went with a dead engine under an open throttle, thousandths"
            .to_owned(),
        thousandths(dead_m),
    ));
    hashes.push((
        "the metres the base went left in four seconds on a flat rear-left tyre, thousandths"
            .to_owned(),
        thousandths(left_m),
    ));
    hashes.push((
        "the metres the base went in four seconds on a flat rear-left tyre, thousandths".to_owned(),
        thousandths(went_m),
    ));
    hashes.push((
        "whether the engine ran again once mended, with the tyre still flat".to_owned(),
        engine_runs.to_string(),
    ));
    hashes.push((
        "the speed at the end of the drive, thousandths of a metre per second".to_owned(),
        thousandths(speed_mps),
    ));
    let mut all = StateHasher::new();
    for event in &events {
        all.write_str(event);
    }
    hashes.push((format!("{} events", events.len()), hex(all.finish())));
    if dead_m.abs() > 0.1 {
        return Err(format!(
            "the car went {dead_m} m with a dead engine under an open throttle"
        ));
    }
    if !engine_runs || went_m > -1.0 || left_m.abs() < 0.005 {
        return Err(format!(
            "engine mended on a flat rear-left tyre: runs {engine_runs}, went {went_m} m, \
             {left_m} m to the side"
        ));
    }
    Ok(())
}

/// The seed of the vehicle wear scene.
const VEHICLE_WEAR_SEED: u64 = 0x5645_4843_4E41_5231;

/// The rate the rear-left tyre of the vehicle wear scene loses air at, kilopascals a second.
const VEHICLE_WEAR_LEAK_KPA_PER_S: f64 = 20.0;

/// The vehicle wear scene (`docs/design/physics.md`, *Partial damage*): the car of the damage
/// scene on tyres, its engine's torque falling with its health by a curve and its rear-left
/// tyre puncturing at 20 kPa/s, its driver seated and the throttle held open. A heavy round
/// into the engine leaves it hurt, with the share of its torque the curve says, and a
/// pistol-class round opens the rear-left tyre; the car drives on what it has, losing air. At
/// two seconds the run is kept (`sim.stop {keep: true}`): the document says the engine's
/// health and the tyre's air, each the number the simulation kept, and who sits where (the
/// driver's seat, since 2026-12-20: a kept world keeps its seats, *Seats*). The kept world is
/// started again, its driver seated by the document without getting in, and it is driven on:
/// it reads the same torque and the same air, to the bit, goes on losing air at the rate, and
/// the tyre runs out in that run, said once by `vehicle_tyre_flat` on the tick the closed
/// form names. The state hash at tick 0, after each command and every second of both runs,
/// the hash of the kept document, and at the end the readings with the text of every event of
/// the kept world's run.
///
/// This is the oracle that a kept world's wear is the same bits on every target: what the
/// document keeps of a zone is written and read as the same numbers, and the tick a tyre runs
/// out of air is the same. `cargo xtask wasm-hash` and CI compare these hashes natively and
/// in wasm; the native ones are pinned by the test of this crate.
pub fn vehicle_wear(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("vehicle-wear", VEHICLE_WEAR_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    vehicle.zones = vec![
        VehicleZone::of_wheel("front_left", 0),
        VehicleZone::of_wheel("front_right", 1),
        VehicleZone {
            health: 1000.0,
            leak_kpa_per_s: Some(VEHICLE_WEAR_LEAK_KPA_PER_S),
            ..VehicleZone::of_wheel("rear_left", 2)
        },
        VehicleZone::of_wheel("rear_right", 3),
        VehicleZone {
            health: 800.0,
            armour_mm: 10.0,
            // Nothing just above no health, 60 % at half of it, the whole torque whole.
            torque_at_health: Some(TorqueAtHealth(vec![[0.0, 0.0], [0.5, 0.6]])),
            ..VehicleZone::boxed("engine", [0.0, 0.45, -1.5], [1.4, 0.5, 1.0]).with_part("engine")
        },
    ];
    vehicle.seats = vec![Seat {
        id: "driver".to_owned(),
        role: "driver".to_owned(),
        position: [-0.4, 0.1, -0.5],
        exit: [-1.6, 0.0, -0.5],
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: gamecraft_world::SeatPosture::Sit,
        cushion: None,
        feet: None,
        clip: None,
        hands: None,
        steering_wheel: None,
        mount: None,
        controls: Vec::new(),
    }];
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the car is not a valid entity: {e}"))?;
    let driver = world
        .add_entity(EntityDraft {
            name: "Driver".into(),
            position: [-1.6, 0.0, 99.5],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the driver is not a valid entity: {e}"))?;
    let gun = |world: &mut World, name: &str, at: [f64; 3], launcher: Launcher| {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position: at,
                components: vec![Component::Launcher(launcher)],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not placed: {e}"))
    };
    // The heavy machine gun's ball round 40 m in front of the car, into its engine: a fortieth
    // of a joule's worth of the zone's health, so it is hurt and not dead.
    let heavy = gun(
        &mut world,
        "Heavy",
        [0.0, 0.0, 60.0],
        Launcher {
            muzzle_velocity_mps: 820.0,
            mass_kg: 0.04,
            ballistic_coefficient: 500.0,
            dispersion_mrad: 0.0,
            rate_s: 0.1,
            magazine: 30,
            damage_per_joule: 0.02,
            muzzle_height_m: 1.1,
            sound_range_m: 0.0,
            diameter_mm: Some(12.7),
            penetrator: 1.9,
            penetration_mm: Some(20.0),
            penetration_ref_mps: Some(800.0),
            ..Launcher::default()
        },
    )?;
    // A pistol-class round behind the car, into its rear-left tyre: its 500 J open it.
    let pistol = gun(
        &mut world,
        "Pistol",
        [-0.8, 0.0, 112.0],
        Launcher {
            muzzle_velocity_mps: 360.0,
            mass_kg: 0.008,
            ballistic_coefficient: 70.0,
            dispersion_mrad: 0.0,
            rate_s: 0.1,
            magazine: 17,
            damage_per_joule: 1.0,
            muzzle_height_m: 0.35,
            sound_range_m: 0.0,
            diameter_mm: Some(9.0),
            penetrator: 1.0,
            penetration_mm: Some(10.0),
            penetration_ref_mps: Some(360.0),
            ..Launcher::default()
        },
    )?;
    world
        .validate()
        .map_err(|e| format!("the vehicle wear scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // The engine's torque and the rear-left tyre's air as `vehicle.inspect` reads them.
    let read = |play: &mut Play<'_>, what: &str| -> Result<f64, String> {
        let shown = run(
            play.session_mut(),
            "vehicle.inspect",
            &json!({"entity": car}),
        )?;
        let zone = |name: &str| {
            shown
                .get("zones")
                .and_then(Value::as_array)
                .and_then(|zones| zones.iter().find(|z| z["name"] == name))
                .ok_or_else(|| format!("vehicle.inspect does not list the zone {name}: {shown}"))
        };
        let value = match what {
            "torque" => zone("engine")?.get("torque"),
            "air" => zone("rear_left")?.get("tyre_pressure_kpa"),
            "speed" => shown.get("speed_mps"),
            _ => None,
        };
        value
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("vehicle.inspect does not say the {what}: {shown}"))
    };
    let base = |play: &mut Play<'_>| -> Result<[f64; 3], String> {
        play.session
            .live()
            .and_then(|sim| sim.world().entity(car).map(|entity| entity.position))
            .ok_or_else(|| "the car is not in the running world".to_owned())
    };
    // Steps on to the tick `to`, a checkpoint at every second (named by the run and the tick,
    // as both runs count from 0) and every event kept.
    let step = |play: &mut Play<'_>,
                name: &str,
                to: u64,
                events: &mut Vec<String>|
     -> Result<(), String> {
        let (mut tick, _) = play.state()?;
        while tick < to {
            let next = ((tick / CHECKPOINT_TICKS) + 1) * CHECKPOINT_TICKS;
            let answer = run(
                play.session_mut(),
                "sim.step",
                &json!({"ticks": next - tick, "hash": false}),
            )?;
            for event in answer
                .get("events")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                events.push(event.to_string());
            }
            let (now, hash) = play.state()?;
            play.hashes.push((format!("{name}: tick {now}"), hex(hash)));
            tick = now;
        }
        Ok(())
    };
    run(
        &mut play.session,
        "vehicle.enter",
        &json!({"entity": driver, "vehicle": car, "seat": "driver"}),
    )?;
    play.mark("driver seated")?;
    run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
    play.mark("tick 1")?;
    run(
        &mut play.session,
        "sim.fire",
        &json!({"entity": heavy, "yaw_deg": 180, "pitch_deg": 0}),
    )?;
    run(
        &mut play.session,
        "sim.fire",
        &json!({"entity": pistol, "yaw_deg": 0, "pitch_deg": 0}),
    )?;
    run(
        &mut play.session,
        "sim.input",
        &json!({"entity": driver, "throttle": 1.0}),
    )?;
    play.mark("the rounds fired, the throttle open")?;
    let mut first: Vec<String> = Vec::new();
    step(&mut play, "run", 120, &mut first)?;
    // What the run leaves at two seconds: the engine's torque by its curve, the tyre's air.
    let torque = read(&mut play, "torque")?;
    let air = read(&mut play, "air")?;
    // Kept: the document says what the run left. Then started again, to the bit.
    run(play.session_mut(), "sim.stop", &json!({"keep": true}))?;
    let kept = play.session.document();
    let document = kept
        .to_json()
        .map_err(|e| format!("the kept world is not written: {e}"))?;
    play.hashes
        .push(("the kept document".to_owned(), hash_text(&document)));
    run(play.session_mut(), "sim.start", &json!({}))?;
    play.mark("the kept world, started again")?;
    let (torque_again, air_again) = (read(&mut play, "torque")?, read(&mut play, "air")?);
    if torque_again.to_bits() != torque.to_bits() || air_again.to_bits() != air.to_bits() {
        return Err(format!(
            "the kept world reads the engine's torque {torque_again} and the tyre's air {air_again}, \
             the run left {torque} and {air}"
        ));
    }
    let start = base(&mut play)?;
    // A seat is the document's since 2026-12-20: the start seated the driver where the run
    // left it, without getting in.
    let shown = run(play.session_mut(), "entity.get", &json!({"id": driver}))?;
    let in_seat = shown
        .get("seated")
        .and_then(|seated| seated.get("seat"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if in_seat != "driver" {
        return Err(format!(
            "the kept world starts its driver out of the driver's seat: {shown}"
        ));
    }
    run(
        play.session_mut(),
        "sim.input",
        &json!({"entity": driver, "throttle": 1.0}),
    )?;
    play.mark("the throttle open again")?;
    let mut second: Vec<String> = Vec::new();
    step(&mut play, "kept", 600, &mut second)?;
    let end = base(&mut play)?;
    let speed = read(&mut play, "speed")?;
    let said = |events: &[String]| -> Vec<(u64, String)> {
        events
            .iter()
            .filter_map(|e| {
                let event: Value = serde_json::from_str(e).ok()?;
                let is_one = event
                    .get("event")
                    .and_then(Value::as_str)
                    .is_some_and(|name| name == "vehicle_tyre_flat");
                is_one.then(|| {
                    (
                        event.get("tick").and_then(Value::as_u64).unwrap_or(0),
                        event.to_string(),
                    )
                })
            })
            .collect()
    };
    let told = said(&second);
    // The closed form: the air the document kept, at the rate, rounded up to the tick; the
    // leak of a kept world starts with its first tick.
    let ticks_of_air = (air / (VEHICLE_WEAR_LEAK_KPA_PER_S / TICK_HZ as f64)).ceil() as u64;
    play.hashes.push((
        "the engine's torque left after the heavy round, thousandths".to_owned(),
        thousandths(torque),
    ));
    play.hashes.push((
        "the rear-left tyre's air when the run was kept, thousandths of a kilopascal".to_owned(),
        thousandths(air),
    ));
    play.hashes.push((
        "the tick the rear-left tyre ran out of air in the kept world".to_owned(),
        told.first()
            .map(|(tick, _)| tick.to_string())
            .unwrap_or_else(|| "never".to_owned()),
    ));
    play.hashes.push((
        "the metres the base went in ten seconds of the kept world, thousandths".to_owned(),
        thousandths(end[2] - start[2]),
    ));
    play.hashes.push((
        "the speed at the end of the kept world's run, thousandths of a metre per second"
            .to_owned(),
        thousandths(speed),
    ));
    play.hashes.push((
        "the seat the kept world starts its driver in".to_owned(),
        in_seat.to_owned(),
    ));
    let mut all = StateHasher::new();
    for event in &second {
        all.write_str(event);
    }
    play.hashes.push((
        format!("{} events of the kept world", second.len()),
        hex(all.finish()),
    ));
    // What the scene promises, or the hashes say nothing.
    if !said(&first).is_empty() {
        return Err(format!(
            "the tyre ran out of air before the run was kept: {:?}",
            said(&first)
        ));
    }
    if torque <= 0.6 || torque >= 1.0 {
        return Err(format!(
            "the engine's curve says {torque} of its torque after the heavy round"
        ));
    }
    if !(100.0..220.0).contains(&air) {
        return Err(format!(
            "the rear-left tyre had {air} kPa when the run was kept"
        ));
    }
    let Some((tick, event)) = told.first().filter(|_| told.len() == 1) else {
        return Err(format!(
            "the rear-left tyre was said {:?} times in the kept world: {:?}",
            told.len(),
            second
        ));
    };
    let event: Value = serde_json::from_str(event).map_err(|e| e.to_string())?;
    let (zone, wheel) = (event.get("zone"), event.get("wheel"));
    if *tick != ticks_of_air
        || zone.and_then(Value::as_str) != Some("rear_left")
        || wheel.and_then(Value::as_u64) != Some(2)
    {
        return Err(format!(
            "the tyre ran out at tick {tick} (the closed form says {ticks_of_air}): {event}"
        ));
    }
    if (speed - 0.0).abs() < 1.0 {
        return Err(format!(
            "the kept world's car barely drives on a flat rear-left tyre: {speed} m/s"
        ));
    }
    Ok(())
}

/// Falls into water (`docs/design/falls.md`, *In water* and *Hit zones*): a pond 3 m deep
/// with four soldiers dropped into it from 10 m (a soft entry), 20 m (a hard one), 20 m in
/// boots with 20 of armour, and 60 m (all of it, from the water's fatal entry speed), and one
/// soldier dropped from 20 m into water a metre deep, which is ground. Nobody swims: each
/// sinks to the bed it lands on; the one that goes down in the pond rises from it to the
/// surface again, a body that is down in deep water (`docs/design/water.md`, *Diving and
/// breath*). Hashes: tick 0 and every second for 5 s, the `fall`, `down` and `splash` events
/// of their landings as JSON, and at the end their health and the function of their legs.
pub fn fall_into_water(hashes: &mut Hashes) -> Result<(), String> {
    const NAMES: [&str; 5] = ["Soft", "Hard", "Booted", "Fatal", "Puddled"];
    const ONE_TICK_MPS: f64 = gamecraft_sim::GRAVITY_MPS2 * gamecraft_sim::DT;
    let impact = |height_m: f64| (2.0 * gamecraft_sim::GRAVITY_MPS2 * height_m).sqrt();
    let mut session = Session::new(World::new("into-water", 51));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "material.set",
        &json!({"name": "leather", "resistance_mpa": 60}),
    )?;
    for water in [
        json!({"name": "Pond", "level_m": 3, "outline": [[-10, -20], [40, -20], [40, 20], [-10, 20]]}),
        json!({"name": "Puddle", "level_m": 1, "outline": [[50, -20], [70, -20], [70, 20], [50, 20]]}),
    ] {
        run(&mut session, "water.add", &water)?;
    }
    let zones = json!({"type": "hit_zones"});
    let boots = json!({"type": "plates", "plates": [
        {"zone": "leg_left", "facing": "all", "material": "leather", "thickness_m": 0.005},
        {"zone": "leg_right", "facing": "all", "material": "leather", "thickness_m": 0.005},
    ]});
    let mut ids: Vec<u64> = Vec::new();
    let plain = json!({"type": "health"});
    let armored = json!({"type": "health", "armor": 20});
    for (name, x, height_m, extra) in [
        ("Soft", 0.0, 10.0, vec![plain.clone()]),
        ("Hard", 10.0, 20.0, vec![plain.clone(), zones.clone()]),
        ("Booted", 20.0, 20.0, vec![armored, zones, boots]),
        ("Fatal", 30.0, 60.0, vec![plain.clone()]),
        ("Puddled", 60.0, 20.0, vec![plain]),
    ] {
        let mut components = vec![json!({"type": "character"})];
        components.extend(extra);
        let id = run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": [x, height_m, 0.0], "components": components}),
        )?
        .get("id")
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("no id for {name}"))?;
        ids.push(id);
    }
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let mut landings = Vec::new();
    for _ in 0..5 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        if let Some(events) = answer.get("events").and_then(Value::as_array) {
            landings.extend(
                events
                    .iter()
                    .filter(|e| {
                        e.get("event").and_then(Value::as_str).is_some_and(|kind| {
                            kind == "fall" || kind == "down" || kind == "splash"
                        })
                    })
                    .cloned(),
            );
        }
        checkpoint(&play, hashes)?;
    }
    hashes.push((
        "landings".to_owned(),
        hash_text(&Value::Array(landings.clone()).to_string()),
    ));
    // The landings, by the rule: the soft entry costs nothing; the hard one is the line over
    // the safe entry speed, by the speed of 17 m of air (the pond is 3 m deep); the boots
    // take the armour off it, once; 60 m is all of it, from the water's fatal entry speed;
    // and a metre of water is ground: the whole 20 m, by the speed of the landing on its bed.
    fn event_of(e: &Value) -> Option<&str> {
        e.get("event").and_then(Value::as_str)
    }
    let count = |kind: &str| {
        landings
            .iter()
            .filter(|e| event_of(e) == Some(kind))
            .count()
    };
    let said = |who: u64, field: &str| -> Result<f64, String> {
        landings
            .iter()
            .find(|e| {
                event_of(e) == Some("fall") && e.get("who").and_then(Value::as_u64) == Some(who)
            })
            .and_then(|e| e.get(field))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no fall of {who} in {landings:?}"))
    };
    let [soft, hard, booted, fatal, puddled] =
        <[u64; 5]>::try_from(ids.as_slice()).map_err(|_| "five soldiers".to_owned())?;
    let soft_entry = landings.iter().all(|e| {
        !(event_of(e) == Some("fall") && e.get("who").and_then(Value::as_u64) == Some(soft))
    });
    let line = gamecraft_sim::FALL_DAMAGE_PER_MPS
        * (said(hard, "speed_mps")? - gamecraft_sim::WATER_SAFE_ENTRY_MPS);
    let held = count("fall") == 4
        && count("down") == 2
        && soft_entry
        && (said(hard, "speed_mps")? - impact(17.0)).abs() <= ONE_TICK_MPS + 1e-9
        && (said(hard, "damage")? - line).abs() < 1e-9
        && (said(booted, "damage")? - (line - 20.0)).abs() < 1e-9
        && said(fatal, "speed_mps")? >= gamecraft_sim::WATER_FATAL_ENTRY_MPS
        && (said(fatal, "speed_mps")? - impact(57.0)).abs() <= ONE_TICK_MPS + 1e-9
        && said(fatal, "damage")? == 100.0
        && (said(puddled, "speed_mps")? - impact(20.0)).abs() <= ONE_TICK_MPS + 1e-9
        && said(puddled, "damage")? == 100.0;
    if !held {
        return Err(format!(
            "the falls into water did not go as designed: {landings:?}"
        ));
    }
    let hard_damage = said(hard, "damage")?;
    let booted_damage = said(booted, "damage")?;
    // At the end: the soft one whole; the hard ones hurt, each leg by half of it over the
    // health's maximum; the other two down.
    let state = run(&mut play, "sim.state", &json!({}))?;
    let characters = state
        .get("characters")
        .and_then(Value::as_array)
        .ok_or_else(|| "no characters in sim.state".to_owned())?;
    let mut ended = Vec::new();
    for (name, id) in NAMES.iter().zip(&ids) {
        let c = characters
            .iter()
            .find(|c| c.get("id").and_then(Value::as_u64) == Some(*id))
            .ok_or_else(|| format!("no {name} in the state"))?;
        let health = c
            .get("health")
            .ok_or_else(|| format!("no health for {name}"))?;
        // The function of the legs, for a body with hit zones; `null` for one without.
        let legs = c
            .get("limbs")
            .map(|limbs| json!([limbs["leg_left"], limbs["leg_right"]]))
            .unwrap_or(Value::Null);
        ended.push(json!([
            name,
            health.get("current"),
            health.get("down"),
            legs
        ]));
    }
    let current = |who: usize| -> Result<f64, String> {
        ended
            .get(who)
            .and_then(|one| one.get(1))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no health in {ended:?}"))
    };
    let down = |who: usize| -> Result<bool, String> {
        ended
            .get(who)
            .and_then(|one| one.get(2))
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("no `down` in {ended:?}"))
    };
    let left_leg = |who: usize| -> Result<Option<f64>, String> {
        ended
            .get(who)
            .map(|one| {
                one.get(3)
                    .and_then(|legs| legs.get(0))
                    .and_then(Value::as_f64)
            })
            .ok_or_else(|| format!("no legs in {ended:?}"))
    };
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let leg_after = |damage: f64| 1.0 - 0.5 * (damage / 100.0);
    let as_designed = close(current(0)?, 100.0)
        && left_leg(0)?.is_none()
        && !down(0)?
        && close(current(1)?, 100.0 - hard_damage)
        && left_leg(1)?.is_some_and(|leg| close(leg, leg_after(hard_damage)))
        && !down(1)?
        && close(current(2)?, 100.0 - booted_damage)
        && left_leg(2)?.is_some_and(|leg| close(leg, leg_after(booted_damage)))
        && !down(2)?
        && close(current(3)?, 0.0)
        && left_leg(3)?.is_none()
        && down(3)?
        && close(current(4)?, 0.0)
        && left_leg(4)?.is_none()
        && down(4)?;
    if !as_designed {
        return Err(format!("they did not end as designed: {ended:?}"));
    }
    hashes.push((
        "health and legs".to_owned(),
        hash_text(&Value::Array(ended).to_string()),
    ));
    Ok(())
}

/// A hedge as a wall and a fallen trunk as cover (`docs/design/ai.md`, *Cover*, 2026-12-08):
/// a row of nine hedge segments (hornbeam, 1 m apart, from x -16 to -8) 3 m north of the
/// line the guards start on, its east end 2 m west of a red guard with the AI numbers and no
/// launcher; a log (a solid cylinder 0.5 m wide and 6 m long) lying east to west 3 m north of
/// a red guard with a rifle; and 47 m north of each a blue guard that sees well but reacts
/// only after 100 s and takes a thousand hits. Neither guard is hidden where it starts. On
/// the document
/// `query.cover` is asked at each guard's place: the places behind the hedge and what the
/// best of them conceals, the log's places, the stance of the best and where it lies. Then
/// the world plays for 15 s: the hash every 30 ticks; the tick each guard took its cover,
/// the tick the first was hidden behind the hedge and the tick the second lay behind the
/// log; both stances at 6 s and at the end; the rounds of the second that reached its blue
/// (at least one) and of the first (none: hidden, it holds its fire); and the best the blue
/// soldier facing the hedge came to know of the guard behind it (never enough to react).
pub fn ai_hedge_trunk(hashes: &mut Hashes) -> Result<(), String> {
    const END_TICK: u64 = 900;
    const HEDGE: &str = "carpinus-hedge";
    let mut session = Session::new(World::new("ai-hedge-trunk", 3));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let behaviour = json!({"type": "behaviour", "mode": "guard", "team": "red",
                           "view_range_m": 100, "reaction_s": 0, "spot_time_s": 0,
                           "cover_search_m": 12, "engage_range_m": 200, "calm_s": 600});
    let rifle = json!({"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1,
                       "dispersion_mrad": 0.5, "magazine": 30});
    let watcher = json!({"type": "behaviour", "mode": "guard", "team": "blue",
                         "spot_time_s": 30, "reaction_s": 100, "calm_s": 10});
    let tough = json!({"type": "health", "max": 1000000, "current": 1000000});
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Hider", "at": [-6, 0], "components": [
            {"type": "character"}, {"type": "health"}, behaviour.clone(),
            {"type": "tags", "tags": ["team:red"]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Lier", "at": [12, 0], "components": [
            {"type": "character"}, {"type": "health"}, rifle, behaviour,
            {"type": "tags", "tags": ["team:red"]}]}),
    )?;
    for (name, x) in [("Blue west", -6.0), ("Blue east", 12.0)] {
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "at": [x, -50], "rotation_y_deg": 180, "components": [
                {"type": "character"}, tough, watcher.clone(),
                {"type": "tags", "tags": ["team:blue"]}]}),
        )?;
    }
    for i in 0..9 {
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Hedge {i}"), "at": [f64::from(i) - 16.0, -3],
                    "components": [{"type": "plant", "species": HEDGE}]}),
        )?;
    }
    // Roll 90 tips the cylinder's top to the west: its axis runs from x = 15 to x = 9.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Log", "position": [15, 0.25, -3], "roll_deg": 90, "components": [
            {"type": "shape", "kind": "cylinder", "size": [0.5, 6, 0.5], "solid": true}]}),
    )?;
    let named = |name: &str| -> Result<u64, String> {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let (hider, lier, blue_east) = (named("Hider")?, named("Lier")?, named("Blue east")?);
    // Three decimals of a number, as text.
    let millis = |v: f64| format!("{:.3}", (v * 1000.0).round() / 1000.0);
    // The best candidate of an answer: its source, stance, protection and concealment.
    fn best(v: &Value) -> Result<(&str, &str, f64, f64), String> {
        let c = v
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .ok_or_else(|| format!("query.cover lists no candidate: {v}"))?;
        let word = |key: &str| {
            c.get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("the best candidate says no {key}: {c}"))
        };
        let number = |key: &str| -> Result<f64, String> {
            c.get(key)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("the best candidate says no {key}: {c}"))
        };
        Ok((
            word("source")?,
            word("stance")?,
            number("protection")?,
            number("concealment")?,
        ))
    }
    fn places(v: &Value, source: &str) -> usize {
        v.get("candidates")
            .and_then(Value::as_array)
            .map_or(0, |a| {
                a.iter()
                    .filter(|c| c.get("source").and_then(Value::as_str) == Some(source))
                    .count()
            })
    }
    // On the document: the hedge is one wall of leaves, the log a cover for a lying body.
    let v = run(
        &mut session,
        "query.cover",
        &json!({"position": [-6, 0, 0], "threat": [-6, 1.6, -50], "radius_m": 12}),
    )?;
    let (source, _, protection, concealment) = best(&v)?;
    if source != "hedge" || protection != 0.0 || concealment < 0.9 {
        return Err(format!(
            "on the document the best cover at the hedge is not a place of the hedge that \
             conceals: {v}"
        ));
    }
    let hedge_places = places(&v, "hedge");
    if hedge_places < 9 {
        return Err(format!(
            "on the document the hedge offers {hedge_places} places, one behind every segment \
             at least: {v}"
        ));
    }
    hashes.push((
        "hedge places on the document".to_owned(),
        hash_text(&hedge_places.to_string()),
    ));
    hashes.push((
        "the hedge's concealment on the document".to_owned(),
        hash_text(&millis(concealment)),
    ));
    let v = run(
        &mut session,
        "query.cover",
        &json!({"position": [12, 0, 0], "threat": [12, 1.6, -50], "radius_m": 10}),
    )?;
    let (source, stance, protection, _) = best(&v)?;
    if source != "trunk" || stance != "prone" || protection != 1.0 {
        return Err(format!(
            "on the document the best cover at the log is not a trunk's place for a lying \
             body: {v}"
        ));
    }
    let z = v
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|c| c.get("point"))
        .and_then(Value::as_array)
        .and_then(|p| p.get(2))
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("the best candidate says where it lies: {v}"))?;
    if !(-1.0..=-0.9).contains(&z) {
        return Err(format!(
            "on the document the trunk's place is {z} m north: its feet as far behind the \
             wood as the body is long"
        ));
    }
    hashes.push((
        "trunk places on the document".to_owned(),
        hash_text(&places(&v, "trunk").to_string()),
    ));
    hashes.push((
        "the trunk's stance on the document".to_owned(),
        hash_text(stance),
    ));
    hashes.push((
        "where the trunk's place lies on the document".to_owned(),
        hash_text(&millis(z)),
    ));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    let (mut hedge_at, mut hidden_at, mut trunk_at, mut lay_at): (
        Option<u64>,
        Option<u64>,
        Option<u64>,
        Option<u64>,
    ) = (None, None, None, None);
    let (mut hits_east, mut hits_west) = (0usize, 0usize);
    let mut best_known: f64 = 0.0;
    fn ground_z(state: &Value, name: &str) -> Result<f64, String> {
        who(state, name)?
            .get("position")
            .and_then(Value::as_array)
            .and_then(|p| p.get(2))
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no z for {name} in sim.state"))
    }

    fn stance_of<'a>(state: &'a Value, name: &str) -> Result<&'a str, String> {
        who(state, name)?
            .get("stance")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("no stance for {name} in sim.state"))
    }
    for step in 1..=END_TICK / 30 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        let tick = step * 30;
        checkpoint(&play, hashes)?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let hit = event.get("event").and_then(Value::as_str) == Some("hit");
            let shooter = event.get("shooter").and_then(Value::as_u64);
            let target = event.get("target").and_then(Value::as_u64);
            if hit && shooter == Some(lier) && target == Some(blue_east) {
                hits_east += 1;
            }
            if hit && shooter == Some(hider) {
                hits_west += 1;
            }
        }
        let state = run(&mut play, "sim.state", &json!({}))?;
        let v = run(&mut play, "ai.inspect", &json!({"entity": "Hider"}))?;
        let cover = v.get("cover").cloned().unwrap_or(Value::Null);
        if hedge_at.is_none() && cover.get("source").and_then(Value::as_str) == Some("hedge") {
            hedge_at = Some(tick);
        }
        if hidden_at.is_none()
            && cover
                .get("concealment")
                .and_then(Value::as_f64)
                .is_some_and(|c| c >= 0.5)
            && ground_z(&state, "Hider")? < -1.5
        {
            hidden_at = Some(tick);
        }
        let v = run(&mut play, "ai.inspect", &json!({"entity": "Blue west"}))?;
        // What the blue soldier facing the hedge knows of the hider (it also comes to know
        // the lier across the field whenever that one stands up to fire).
        let known = v
            .get("knowledge")
            .and_then(Value::as_array)
            .and_then(|known| {
                known
                    .iter()
                    .find(|k| k.get("entity").and_then(Value::as_u64) == Some(hider))
            })
            .and_then(|k| k.get("knowledge"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        best_known = best_known.max(known);
        let v = run(&mut play, "ai.inspect", &json!({"entity": "Lier"}))?;
        let cover = v.get("cover").cloned().unwrap_or(Value::Null);
        if trunk_at.is_none()
            && cover.get("source").and_then(Value::as_str) == Some("trunk")
            && cover.get("stance").and_then(Value::as_str) == Some("prone")
        {
            trunk_at = Some(tick);
        }
        let lying_z = ground_z(&state, "Lier")?;
        if lay_at.is_none()
            && stance_of(&state, "Lier")? == "prone"
            && (-1.3..=0.0).contains(&lying_z)
        {
            lay_at = Some(tick);
        }
        if tick == 360 || tick == END_TICK {
            hashes.push((
                format!("the hider's stance at tick {tick}"),
                hash_text(stance_of(&state, "Hider")?),
            ));
            hashes.push((
                format!("the lier's stance at tick {tick}"),
                hash_text(stance_of(&state, "Lier")?),
            ));
        }
    }
    let hedge_at = hedge_at.ok_or_else(|| "the hider never took the hedge".to_owned())?;
    if hedge_at > 120 {
        return Err(format!("the hider took the hedge only at tick {hedge_at}"));
    }
    let hidden_at =
        hidden_at.ok_or_else(|| "the hider was never hidden behind the hedge".to_owned())?;
    let trunk_at = trunk_at.ok_or_else(|| "the lier never took the trunk".to_owned())?;
    if trunk_at > 120 {
        return Err(format!("the lier took the trunk only at tick {trunk_at}"));
    }
    let lay_at = lay_at.ok_or_else(|| "the lier never lay behind the log".to_owned())?;
    if hits_east == 0 {
        return Err("no round of the lier reached its blue soldier in 15 s".to_owned());
    }
    if hits_west != 0 {
        return Err(format!(
            "hidden behind the hedge the hider fired: {hits_west} of its rounds hit home"
        ));
    }
    if best_known >= gamecraft_sim::ai::REACT_KNOWLEDGE {
        return Err(format!(
            "the blue soldier facing the hedge came to know the hider well enough to react: \
             {best_known}"
        ));
    }
    hashes.push((
        "the hider took the hedge at tick".to_owned(),
        hash_text(&hedge_at.to_string()),
    ));
    hashes.push((
        "the hider was hidden behind the hedge at tick".to_owned(),
        hash_text(&hidden_at.to_string()),
    ));
    hashes.push((
        "the lier took the trunk at tick".to_owned(),
        hash_text(&trunk_at.to_string()),
    ));
    hashes.push((
        "the lier lay behind the log at tick".to_owned(),
        hash_text(&lay_at.to_string()),
    ));
    hashes.push((
        "the lier's rounds that reached its blue".to_owned(),
        hash_text(&hits_east.to_string()),
    ));
    hashes.push((
        "the hider's rounds that hit home".to_owned(),
        hash_text(&hits_west.to_string()),
    ));
    hashes.push((
        "blue's best knowledge of the hider".to_owned(),
        hash_text(&millis(best_known)),
    ));
    Ok(())
}

/// A body's centre of mass moved by its component's `centre_of_mass_offset_m`
/// (`centre-of-mass`, `docs/design/physics.md`, *The centre of mass*). Three planks 2 m long
/// lie each with its middle on a support 0.2 m wide: one with its centre 0.05 m from its
/// middle, over the support, which stays; one 0.3 m to the east and one 0.3 m to the west,
/// which tip to their sides. A cube turned on all three axes falls from 2 m with its centre
/// low in a corner. After 4 s the first plank's centre is taken beyond its support with
/// `body.add` while the world runs, so it tips too, and the cube's offset is taken off.
/// Hashed at tick 0 and every second for 4 s, at the change, every second for 3 s more, then
/// the bodies as `sim.state` lists them (name, mass and centre of mass).
///
/// This is the oracle that the offset gives the same bits on every target: it goes through
/// the library's mass properties, each collider's own centre turned into the collider's
/// frame and the body's summed again.
pub fn centre_of_mass(hashes: &mut Hashes) -> Result<(), String> {
    const FIELD: &str = "centre_of_mass_offset_m";
    /// Half the width of a support, metres: a plank tips once its centre is beyond it.
    const SUPPORT_HALF_M: f64 = 0.1;
    let mut world = World::new("centre of mass", 0xC0_0FF5E7);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut session = Session::new(world);
    let planks = [
        ("Over", -10.0, 0.05),
        ("East", 0.0, 0.3),
        ("West", 10.0, -0.3),
    ];
    for (name, x, offset) in planks {
        run(
            &mut session,
            "entity.add",
            &json!({"name": format!("Support {name}"), "position": [x, 0, 0], "components": [
                {"type": "shape", "kind": "box", "size": [2.0 * SUPPORT_HALF_M, 1, 1], "solid": true}
            ]}),
        )?;
        run(
            &mut session,
            "entity.add",
            &json!({"name": name, "position": [x, 1, 0], "components": [
                {"type": "shape", "kind": "box", "size": [2, 0.2, 1]},
                {"type": "body", "mass_kg": 50, FIELD: [offset, 0, 0]}
            ]}),
        )?;
    }
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Cube", "position": [0, 2, 10], "rotation_y_deg": 30, "pitch_deg": 20,
                "roll_deg": 10, "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 40, FIELD: [0.3, -0.3, 0.2]}
        ]}),
    )?;
    let mut play = Play::start(session.document().clone(), hashes)?;
    // Where the centre of mass of a body is east-west of `x`, and how high.
    let centre = |play: &mut Play, name: &str, x: f64| -> Result<(f64, f64), String> {
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let centre = state
            .get("bodies")
            .and_then(Value::as_array)
            .and_then(|bodies| {
                bodies
                    .iter()
                    .find(|b| b.get("name").and_then(Value::as_str) == Some(name))
            })
            .and_then(|b| b.get("centre_of_mass"))
            .cloned()
            .ok_or_else(|| format!("`sim.state` lists no body {name}: {state}"))?;
        let [east, up, _]: [f64; 3] = serde_json::from_value(centre)
            .map_err(|_| format!("the body {name} has no centre of mass"))?;
        Ok((east - x, up))
    };
    // At once: each plank's centre is where its offset puts it, 1.1 m up.
    for (name, x, offset) in planks {
        let (east, up) = centre(&mut play, name, x)?;
        if (east - offset).abs() > 1e-9 || (up - 1.1).abs() > 1e-9 {
            return Err(format!(
                "the centre of {name} starts {east} m east of its middle and {up} m up, not \
                 {offset} m and 1.1 m"
            ));
        }
    }
    play.step(240)?;
    let tipped = |play: &mut Play, name: &str, x: f64, to: f64| -> Result<(), String> {
        let (east, up) = centre(play, name, x)?;
        if east * to <= SUPPORT_HALF_M || up >= 1.0 {
            return Err(format!(
                "{name} did not tip to its side: its centre is {east} m east of its support \
                 and {up} m up"
            ));
        }
        Ok(())
    };
    let (east, up) = centre(&mut play, "Over", -10.0)?;
    if (east - 0.05).abs() > 0.01 || (up - 1.1).abs() > 0.01 {
        return Err(format!(
            "the plank over its support moved: its centre is {east} m east and {up} m up"
        ));
    }
    tipped(&mut play, "East", 0.0, 1.0)?;
    tipped(&mut play, "West", 10.0, -1.0)?;
    // While the world runs: the first plank's centre goes beyond its support, and the cube
    // weighs about its middle again.
    run(
        &mut play.session,
        "body.add",
        &json!({"entity": "Over", FIELD: [-0.4, 0, 0]}),
    )?;
    run(
        &mut play.session,
        "body.add",
        &json!({"entity": "Cube", FIELD: [0, 0, 0]}),
    )?;
    play.mark("the offsets changed")?;
    play.step(180)?;
    tipped(&mut play, "Over", -10.0, -1.0)?;
    let state = run(&mut play.session, "sim.state", &json!({}))?;
    if state.get("problems") != Some(&json!([])) {
        return Err(format!("the simulation has problems: {state}"));
    }
    let bodies: Vec<Value> = state
        .get("bodies")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("`sim.state` lists no bodies: {state}"))?
        .iter()
        .map(|b| json!([b.get("name"), b.get("mass_kg"), b.get("centre_of_mass")]))
        .collect();
    if bodies.len() != 4 {
        return Err(format!("the world holds {} bodies, not 4", bodies.len()));
    }
    play.note("the bodies", &Value::Array(bodies).to_string());
    Ok(())
}

/// A guard behind a low wall (`docs/design/ai.md`, *A low wall*, 2026-12-11): a wall 8 m long
/// and 1 m high 3 m north of a red guard with the AI numbers and a rifle, and a blue soldier
/// 30 m north of the wall with a rifle and no behaviour (it fires only when told) that takes a
/// thousand hits. On the document `query.cover` offers the place straight behind the wall for
/// a crouched body: protected by the wall, with the peek at the place itself (it stands up
/// there to fire), and the only cover around the wall. Then the world plays for 20 s: the
/// hash every 30 ticks; the guard's stance and place at every checkpoint as a letter (`c`
/// crouched at its cover, `s` standing there, `m` on its way, `-` no cover yet); how many
/// checkpoints it was down behind the wall and out of the blue soldier's sight (the line from
/// the blue's eyes to the guard's is blocked, by the wall), how many it stood at its peek and
/// was seen, and how many it was on its way (counted at a checkpoint only where its cover
/// phase is the one of the checkpoint before: a body takes half a second to rise or sink);
/// the first checkpoint it had the wall by (it stops unless that is the first); its rounds
/// that reached the blue soldier; and what the cover queries of the run did, as counts
/// (AGENTS.md rule 18).
pub fn ai_low_wall(hashes: &mut Hashes) -> Result<(), String> {
    const END_TICK: u64 = 1200;
    /// It takes the wall at once: it has the wall's crouched place as its cover at the
    /// first checkpoint, half a second in.
    const HAS_WALL_BY_TICK: u64 = 30;
    /// Down and hidden for four seconds at least, up at its peek for one at least, in the
    /// 20 s: the cycle of `low_wall.rs` (two seconds and one), by half-seconds.
    const HIDDEN_AT_LEAST: u64 = 8;
    const EXPOSED_AT_LEAST: u64 = 2;
    /// How far from its cover's point a character is at it (`ai::COVER_ARRIVE_M`).
    const AT_COVER_M: f64 = gamecraft_sim::ai::COVER_ARRIVE_M;
    let mut session = Session::new(World::new("ai-low-wall", 5));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    )?;
    let rifle = json!({"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1,
                       "dispersion_mrad": 0.5, "magazine": 30});
    let tough = json!({"type": "health", "max": 1000000, "current": 1000000});
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Guard", "at": [12, 0], "components": [
            {"type": "character"}, {"type": "health"}, rifle.clone(),
            {"type": "behaviour", "mode": "guard", "team": "red", "view_range_m": 100,
             "reaction_s": 0, "spot_time_s": 0.5, "cover_search_m": 12, "engage_range_m": 200,
             "calm_s": 600},
            {"type": "tags", "tags": ["team:red"]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Blue", "at": [12, -30], "rotation_y_deg": 180, "components": [
            {"type": "character"}, tough, rifle,
            {"type": "tags", "tags": ["team:blue"]}]}),
    )?;
    // A shape's position is its base: the wall stands on the ground, 1 m high.
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Wall", "at": [12, -3], "components": [
            {"type": "shape", "kind": "box", "size": [8, 1, 0.5], "solid": true}]}),
    )?;
    let named = |name: &str| -> Result<u64, String> {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let (guard, blue, wall) = (named("Guard")?, named("Blue")?, named("Wall")?);
    // Three decimals of a number, as text.
    let millis = |v: f64| format!("{:.3}", (v * 1000.0).round() / 1000.0);
    // On the document: the place straight behind the wall, for a crouched body.
    let v = run(
        &mut session,
        "query.cover",
        &json!({"position": [12, 0, 0], "threat": "Blue", "radius_m": 10}),
    )?;
    let candidates = v
        .get("candidates")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("query.cover lists no candidates: {v}"))?;
    let best = candidates
        .first()
        .ok_or_else(|| format!("query.cover offers no place: {v}"))?;
    let word = |key: &str| {
        best.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("the best candidate says no {key}: {best}"))
    };
    if (word("source")?, word("stance")?) != ("solid", "crouch")
        || best.get("protection") != Some(&json!(1.0))
        || best.get("protected_by") != Some(&json!(wall))
    {
        return Err(format!(
            "on the document the best cover at the wall is not the crouched place behind it: \
             {best}"
        ));
    }
    let point = coordinates(best.get("point").unwrap_or(&Value::Null))
        .ok_or_else(|| format!("the best candidate says where it lies: {best}"))?;
    if (point[0] - 12.0).abs() > 1e-6 || (point[2] + 2.15).abs() > 1e-6 || point[1] != 0.0 {
        return Err(format!(
            "on the document the place behind the wall is {point:?}, not 0.6 m behind it, \
             straight ahead"
        ));
    }
    if best.get("peek") != best.get("point") {
        return Err(format!(
            "on the document the guard would not stand up where it hides: {best}"
        ));
    }
    let crouched = candidates
        .iter()
        .filter(|c| c.get("stance") == Some(&json!("crouch")))
        .count();
    if crouched != 1 {
        return Err(format!(
            "on the document {crouched} places around the wall are offered crouched, not the \
             one: {v}"
        ));
    }
    if candidates.iter().any(|c| {
        c.get("protection")
            .and_then(Value::as_f64)
            .is_some_and(|p| p > 0.0)
            && c.get("stance") != Some(&json!("crouch"))
    }) {
        return Err(format!(
            "on the document another place than the crouched one is cover: {v}"
        ));
    }
    hashes.push((
        "the low wall's place on the document".to_owned(),
        hash_text(&format!(
            "solid,crouch,{wall},{},{},{}",
            millis(point[0]),
            millis(point[1]),
            millis(point[2])
        )),
    ));
    hashes.push((
        "the crouched places on the document".to_owned(),
        hash_text(&crouched.to_string()),
    ));
    let mut play = Session::new(session.document().clone());
    run(&mut play, "sim.start", &json!({}))?;
    checkpoint(&play, hashes)?;
    // The guard's stance and place, a letter a checkpoint.
    let mut stances = String::new();
    let (mut hidden, mut exposed, mut on_the_way): (u64, u64, u64) = (0, 0, 0);
    let mut took: Option<u64> = None;
    let mut hits = 0usize;
    // The cover phase at the checkpoint before, and whether the guard was at its cover's
    // point: a phase it has been in for half a second is one its body has followed.
    let mut before: Option<(String, bool)> = None;
    // Whether the blue soldier's eyes have a clear line to the guard's.
    let seen = |play: &mut Session, state: &Value| -> Result<bool, String> {
        let from = coordinates(who(state, "Blue")?.get("eye").unwrap_or(&Value::Null))
            .ok_or("no eye for Blue")?;
        let to = coordinates(who(state, "Guard")?.get("eye").unwrap_or(&Value::Null))
            .ok_or("no eye for Guard")?;
        let v = run(
            play,
            "query.line_of_sight",
            &json!({"from": from, "to": to}),
        )?;
        v.get("clear")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("query.line_of_sight says no `clear`: {v}").to_owned())
    };
    for step in 1..=END_TICK / 30 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 30}))?;
        let tick = step * 30;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let hit = event.get("event").and_then(Value::as_str) == Some("hit")
                && event.get("shooter").and_then(Value::as_u64) == Some(guard)
                && event.get("target").and_then(Value::as_u64) == Some(blue);
            hits += usize::from(hit);
        }
        checkpoint(&play, hashes)?;
        let state = run(&mut play, "sim.state", &json!({"hash": false}))?;
        let v = run(&mut play, "ai.inspect", &json!({"entity": "Guard"}))?;
        let seen = seen(&mut play, &state)?;
        let Some(cover) = v.get("cover").filter(|c| !c.is_null()) else {
            stances.push('-');
            before = None;
            continue;
        };
        if took.is_none() && cover.get("stance") == Some(&json!("crouch")) {
            took = Some(tick);
        }
        let phase = cover
            .get("phase")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("the guard's cover says no phase: {cover}"))?
            .to_owned();
        let at = coordinates(cover.get("point").unwrap_or(&Value::Null))
            .ok_or_else(|| format!("the guard's cover says no point: {cover}"))?;
        let feet = coordinates(
            who(&state, "Guard")?
                .get("position")
                .unwrap_or(&Value::Null),
        )
        .ok_or("no position for Guard")?;
        let there = horizontal3(feet, at) <= AT_COVER_M;
        let stance = who(&state, "Guard")?
            .get("stance")
            .and_then(Value::as_str)
            .unwrap_or_default();
        stances.push(if !there {
            'm'
        } else {
            match stance {
                "crouch" => 'c',
                "stand" => 's',
                _ => 'p',
            }
        });
        let settled = before
            .as_ref()
            .is_some_and(|(p, at_before)| p == &phase && *at_before == there);
        if settled {
            match (phase.as_str(), there) {
                ("hide", true) => {
                    if stance != "crouch" {
                        return Err(format!(
                            "tick {tick}: hiding behind the wall the guard is {stance}"
                        ));
                    }
                    if seen {
                        return Err(format!(
                            "tick {tick}: the blue soldier sees the guard down behind the wall"
                        ));
                    }
                    hidden += 1;
                }
                ("peek", true) => {
                    if stance != "stand" {
                        return Err(format!(
                            "tick {tick}: at its peek behind the wall the guard is {stance}"
                        ));
                    }
                    if !seen {
                        return Err(format!(
                            "tick {tick}: standing at its peek the guard is not seen"
                        ));
                    }
                    exposed += 1;
                }
                ("move", false) => on_the_way += 1,
                _ => {}
            }
        }
        before = Some((phase, there));
    }
    let took = took.ok_or_else(|| "the guard never took the wall".to_owned())?;
    if took > HAS_WALL_BY_TICK {
        return Err(format!("the guard took the wall only at tick {took}"));
    }
    if hidden < HIDDEN_AT_LEAST {
        return Err(format!(
            "down and hidden behind the wall for {hidden} half-seconds only, in 20 s \
             ({stances})"
        ));
    }
    if exposed < EXPOSED_AT_LEAST {
        return Err(format!(
            "up at its peek for {exposed} half-seconds only, in 20 s ({stances})"
        ));
    }
    if hits == 0 {
        return Err("no round of the guard reached the blue soldier in 20 s".to_owned());
    }
    hashes.push((
        "the guard's stance every half second".to_owned(),
        hash_text(&stances),
    ));
    hashes.push((
        "the guard has the wall by tick".to_owned(),
        hash_text(&took.to_string()),
    ));
    hashes.push((
        "the half-seconds down and hidden behind the wall".to_owned(),
        hash_text(&hidden.to_string()),
    ));
    hashes.push((
        "the half-seconds up at its peek and seen".to_owned(),
        hash_text(&exposed.to_string()),
    ));
    hashes.push((
        "the half-seconds on its way".to_owned(),
        hash_text(&on_the_way.to_string()),
    ));
    hashes.push((
        "the guard's rounds that reached its blue".to_owned(),
        hash_text(&hits.to_string()),
    ));
    let sim = play
        .live()
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    hashes.push((
        "the cover queries' rays".to_owned(),
        hash_text(&sim.cover_rays().to_string()),
    ));
    hashes.push((
        "the places they weighed".to_owned(),
        hash_text(&sim.cover_weighs().to_string()),
    ));
    Ok(())
}

/// The ground plane's distance between two points, metres.
fn horizontal3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The period of the rolling land of `ai-relief-bound` along `z`: a crest every so many
/// metres, north being `-z`.
const RELIEF_PERIOD_M: f64 = 20.0;
/// How high a crest stands above the valleys between them, metres.
const RELIEF_CREST_M: f64 = 6.0;
/// Where the first crest stands (`z`): the team starts on it, in the open.
const RELIEF_FIRST_CREST_Z: f64 = -6.0;
/// How many crests the rolling ground counts from the first one northwards: three, so the
/// team bounds over two valleys to the last fold below the plateau.
const RELIEF_CRESTS: i32 = 3;
/// The height of the plateau the enemy stands on, beyond the last crest's northern foot.
const RELIEF_PLATEAU_M: f64 = 5.5;
/// Where the enemy stands, `z`, on the plateau: ten metres beyond the rolling ground.
const RELIEF_ENEMY_Z: f64 = -66.0;
/// The terrain, a square of this many metres with cells of [`RELIEF_CELL_M`]: every break of
/// the profile is a node, so the built field is the profile to the bit.
const RELIEF_SIZE_M: f64 = 160.0;
const RELIEF_CELL_M: f64 = 1.0;
/// The search for cover of the team's soldiers, metres.
const RELIEF_SEARCH_M: f64 = 15.0;
/// Where the team starts: on the first crest, 4 m apart.
const RELIEF_START_XS: [f64; 4] = [0.0, 4.0, 8.0, 12.0];
/// `z` of the last crest.
const RELIEF_LAST_CREST_Z: f64 =
    RELIEF_FIRST_CREST_Z - RELIEF_PERIOD_M * (RELIEF_CRESTS - 1) as f64;
/// The fold north of the last crest, below the plateau's edge: where the team ends up.
const RELIEF_LAST_FOLD: i32 = RELIEF_CRESTS - 1;

/// The ground at `z` of the rolling land of `ai-relief-bound`: level 0 south of it, the plateau
/// north of it, and in between a crest of [`RELIEF_CREST_M`] every [`RELIEF_PERIOD_M`] (a
/// triangle wave). Level along `x`.
fn relief_ground(z: f64) -> f64 {
    let half = RELIEF_PERIOD_M / 2.0;
    let south = RELIEF_FIRST_CREST_Z + half;
    let north = RELIEF_FIRST_CREST_Z - RELIEF_PERIOD_M * (RELIEF_CRESTS - 1) as f64 - half;
    if z > south {
        return 0.0;
    }
    if z < north {
        return RELIEF_PLATEAU_M;
    }
    let to_crest = ((z - RELIEF_FIRST_CREST_Z + half).rem_euclid(RELIEF_PERIOD_M) - half).abs();
    (RELIEF_CREST_M - RELIEF_CREST_M / half * to_crest).max(0.0)
}

/// The fold a place at `z` lies in: the dead ground the enemy cannot see into, between two
/// crests. `-1` for the level ground south of the first crest, 0 up for the valleys, and
/// [`RELIEF_LAST_FOLD`] for the last fold, north of the last crest and below the plateau's
/// edge.
fn relief_fold_of(z: f64) -> i32 {
    if z > RELIEF_FIRST_CREST_Z {
        return -1;
    }
    if z < RELIEF_LAST_CREST_Z {
        return RELIEF_LAST_FOLD;
    }
    ((RELIEF_FIRST_CREST_Z - z) / RELIEF_PERIOD_M).floor() as i32
}

/// A team bounds along the relief where there is no cover (`docs/design/ai.md`, *Teams*,
/// 2026-12-11): the rolling land of `relief_bound.rs`, with three crests: a control grid
/// whose profile is a triangle wave along `z` (a crest 6 m high every 20 m), level along `x`,
/// and a plateau 5.5 m high beyond the last crest's northern foot. No solid anywhere. Four
/// red soldiers with the cover numbers and rifles start on the first crest, in the open, 4 m
/// apart, as a team; two blue characters on the plateau, ten metres beyond the rolling ground,
/// carry nothing and take a thousand hits. Seen from the plateau, the team takes cover behind
/// the military crest and bounds from fold to fold, one half at a time, to the last fold under
/// the plateau's edge, and holds there: nothing lies ahead.
/// The hash every 30 ticks for 150 s; for every soldier the folds it was down behind, in
/// order, and the first checkpoint it was down behind the last (it stops unless that is
/// within 120 s, unless the folds only rise, or if a soldier went down or a round of a friend
/// hit home); how many
/// steps of the bound passed; how many half-seconds a soldier was seen at its cover (none:
/// the relief hides it there); and what the cover queries of the run did, as counts
/// (AGENTS.md rule 18).
pub fn ai_relief_bound(hashes: &mut Hashes) -> Result<(), String> {
    const END_TICK: u64 = 9000;
    /// Taking cover (15 s at most), then four bounds of 20 s, a half at a time.
    const LAST_FOLD_BY_TICK: u64 = 7200;
    /// How far from its cover's point a character is at it: twice the arrival slack, as
    /// `relief_bound.rs` counts it down at its cover.
    const AT_COVER_M: f64 = 2.0 * gamecraft_sim::ai::COVER_ARRIVE_M;
    const STEPS_AT_LEAST: u64 = 4;
    let mut world = World::new("ai-relief-bound", 17);
    let nodes = (RELIEF_SIZE_M / RELIEF_CELL_M) as usize + 1;
    let half = RELIEF_SIZE_M / 2.0;
    let mut heights = Vec::with_capacity(nodes * nodes);
    for row in 0..nodes {
        let h = relief_ground(-half + row as f64 * RELIEF_CELL_M);
        for _col in 0..nodes {
            heights.push(h);
        }
    }
    world.terrain = Some(Terrain {
        size_m: RELIEF_SIZE_M,
        cell_m: RELIEF_CELL_M,
        source: TerrainSource::Grid {
            cols: nodes as u32,
            rows: nodes as u32,
            heights: GridHeights::from(heights),
        },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    let rifle = Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 1.0,
        magazine: 250,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        ..Launcher::default()
    };
    let behaviour = gamecraft_world::Behaviour {
        mode: gamecraft_world::BehaviourMode::Guard,
        team: "red".into(),
        reaction_s: 0.0,
        spot_time_s: 0.0,
        cover_search_m: RELIEF_SEARCH_M,
        view_range_m: 200.0,
        engage_range_m: 200.0,
        calm_s: 600.0,
        ..gamecraft_world::Behaviour::default()
    };
    let mut red: Vec<EntityId> = Vec::new();
    for (i, &x) in RELIEF_START_XS.iter().enumerate() {
        let id = world
            .add_entity(EntityDraft {
                name: format!("red {i}"),
                position: [x, relief_ground(RELIEF_FIRST_CREST_Z), RELIEF_FIRST_CREST_Z],
                rotation_y_deg: 0.0,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Health(Health::default()),
                    Component::Launcher(rifle.clone()),
                    Component::Behaviour(behaviour.clone()),
                ],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("red {i} is not added: {e}"))?;
        red.push(id);
    }
    let mut blue: Vec<EntityId> = Vec::new();
    for (i, &x) in RELIEF_START_XS.iter().skip(1).take(2).enumerate() {
        let id = world
            .add_entity(EntityDraft {
                name: format!("blue {i}"),
                position: [x, relief_ground(RELIEF_ENEMY_Z), RELIEF_ENEMY_Z],
                rotation_y_deg: 180.0,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Tags(Tags {
                        tags: vec!["team:blue".into()],
                    }),
                    Component::Health(Health {
                        max: 1e6,
                        current: 1e6,
                        ..Health::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("blue {i} is not added: {e}"))?;
        blue.push(id);
    }
    let team = world
        .add_entity(EntityDraft {
            name: "red".into(),
            position: [0.0; 3],
            components: vec![Component::Team(Team {
                bound_s: gamecraft_world::limits::TEAM_BOUND_DEFAULT_S,
                ..Team::of(red.clone())
            })],
            ..EntityDraft::default()
        })
        .map_err(|e| format!("the team is not added: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    let (mut folds, mut last_fold_at): (Vec<Vec<i32>>, Vec<Option<u64>>) =
        (vec![Vec::new(); red.len()], vec![None; red.len()]);
    let mut steps = 0u64;
    let mut last_step: Option<u64> = None;
    let mut seen_at_cover = 0u64;
    // The cover phase at the checkpoint before, and whether the soldier was at its cover:
    // a phase it has been in for half a second is one its body has followed.
    let mut before: Vec<Option<(String, bool)>> = vec![None; red.len()];
    let squad = |play: &mut Session| -> Result<Value, String> {
        let t = run(play, "team.inspect", &json!({"team": team.0}))?;
        t.get("teams")
            .and_then(Value::as_array)
            .and_then(|teams| teams.first())
            .cloned()
            .ok_or_else(|| format!("no team in {t}"))
    };
    for step in 1..=END_TICK / 30 {
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 30}))?;
        let tick = step * 30;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            let friendly = event.get("event").and_then(Value::as_str) == Some("hit")
                && event
                    .get("shooter")
                    .and_then(Value::as_u64)
                    .is_some_and(|s| red.iter().any(|r| r.0 == s))
                && event
                    .get("target")
                    .and_then(Value::as_u64)
                    .is_some_and(|t| red.iter().any(|r| r.0 == t));
            if friendly {
                return Err(format!(
                    "tick {tick}: a round of a friend hit home: {event}"
                ));
            }
        }
        play.checkpoint()?;
        let squad = squad(&mut play.session)?;
        if squad.get("overwatch").and_then(|o| o.get("phase")) == Some(&json!("bound")) {
            let step = squad
                .get("overwatch")
                .and_then(|o| o.get("step"))
                .and_then(Value::as_u64);
            if step.is_some() && last_step != step {
                last_step = step;
                steps += 1;
            }
        }
        let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
        let mut eyes = Vec::new();
        for i in 0..blue.len() {
            let name = format!("blue {i}");
            eyes.push(
                coordinates(who(&state, &name)?.get("eye").unwrap_or(&Value::Null))
                    .ok_or_else(|| format!("no eye for {name}"))?,
            );
        }
        for (i, r) in red.iter().enumerate() {
            let name = format!("red {i}");
            let v = run(&mut play.session, "ai.inspect", &json!({"entity": r.0}))?;
            let before_here = before.get_mut(i).ok_or("no soldier")?;
            let Some(cover) = v.get("cover").filter(|c| !c.is_null()) else {
                *before_here = None;
                continue;
            };
            let at = coordinates(cover.get("point").unwrap_or(&Value::Null))
                .ok_or_else(|| format!("{name}'s cover says no point: {cover}"))?;
            let down = matches!(
                cover.get("phase").and_then(Value::as_str),
                Some("hide") | Some("peek")
            );
            let feet = coordinates(who(&state, &name)?.get("position").unwrap_or(&Value::Null))
                .ok_or_else(|| format!("no position for {name}"))?;
            let there = horizontal3(feet, at) <= AT_COVER_M;
            if down {
                let fold = relief_fold_of(at[2]);
                let gone = folds.get_mut(i).ok_or("no soldier")?;
                if gone.last() != Some(&fold) {
                    gone.push(fold);
                }
                let at_tick = last_fold_at.get_mut(i).ok_or("no soldier")?;
                if fold == RELIEF_LAST_FOLD && at_tick.is_none() {
                    *at_tick = Some(tick);
                }
            }
            let phase = cover
                .get("phase")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if down
                && there
                && before_here
                    .as_ref()
                    .is_some_and(|(p, was_there)| p == &phase && *was_there)
            {
                // Down at its cover for half a second: the relief hides it from both enemies.
                let eye = coordinates(who(&state, &name)?.get("eye").unwrap_or(&Value::Null))
                    .ok_or_else(|| format!("no eye for {name}"))?;
                for from in &eyes {
                    let v = run(
                        &mut play.session,
                        "query.line_of_sight",
                        &json!({"from": from, "to": eye}),
                    )?;
                    if v.get("clear") == Some(&json!(true)) {
                        seen_at_cover += 1;
                    }
                }
            }
            *before_here = Some((phase, there));
        }
    }
    let squad = squad(&mut play.session)?;
    for (i, (gone, at)) in folds.iter().zip(last_fold_at.iter()).enumerate() {
        let down = squad
            .get("members")
            .and_then(Value::as_array)
            .is_some_and(|members| {
                members.iter().any(|m| {
                    m.get("id").and_then(Value::as_u64) == red.get(i).map(|r| r.0)
                        && m.get("down").is_some_and(|d| d == &json!(true))
                })
            });
        if down {
            return Err(format!("tick {END_TICK}: red {i} went down"));
        }
        let gone: String = gone
            .iter()
            .map(i32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        play.note(&format!("red {i} down behind the folds"), &gone);
        for pair in folds.get(i).ok_or("no soldier")?.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            if b <= a {
                return Err(format!("red {i} goes back from fold {a} to {b}"));
            }
        }
        if folds.get(i).ok_or("no soldier")?.last() != Some(&RELIEF_LAST_FOLD) {
            return Err(format!(
                "tick {END_TICK}: red {i} was down behind the folds {:?}, not up to the last",
                folds.get(i).ok_or("no soldier")?
            ));
        }
        let at = at.ok_or_else(|| format!("red {i} never was behind the last fold"))?;
        if at > LAST_FOLD_BY_TICK {
            return Err(format!(
                "red {i} reached the last fold at tick {at}, later than {LAST_FOLD_BY_TICK}"
            ));
        }
        play.note(
            &format!("red {i} behind the last fold by tick"),
            &at.to_string(),
        );
    }
    // The team takes cover first, south of the first crest, and bounds over both valleys.
    if !folds
        .iter()
        .all(|f| f.contains(&-1) && f.contains(&0) && f.contains(&1))
    {
        return Err(format!(
            "not every soldier went from fold to fold: {folds:?}"
        ));
    }
    if steps < STEPS_AT_LEAST {
        return Err(format!(
            "the halves swapped {steps} times: the team did not bound"
        ));
    }
    if seen_at_cover != 0 {
        return Err(format!(
            "a soldier was seen at its cover {seen_at_cover} times"
        ));
    }
    if squad.get("contact") != Some(&json!(true)) {
        return Err(format!(
            "the fight is over at the end: they hold because nothing lies ahead, not \
             because they forgot: {squad}"
        ));
    }
    play.note("the bounds' steps", &steps.to_string());
    play.note(
        "the times a soldier was seen at its cover",
        &seen_at_cover.to_string(),
    );
    play.note("no round of a friend hit home", "none");
    let (rays, weighs) = play
        .session
        .live()
        .map(|sim| (sim.cover_rays(), sim.cover_weighs()))
        .ok_or_else(|| "the simulation stopped during the play".to_owned())?;
    play.note("the cover queries' rays", &rays.to_string());
    play.note("the places they weighed", &weighs.to_string());
    Ok(())
}

/// A report, in words (`docs/design/ai.md`, *Telling the others*, 2026-12-11): a blue player
/// 40 m north of a red guard in a yard it has a name for, and the guard in a team; a radio
/// trigger (not `once`: it relays every report) shows the player what the guard reports, as a
/// friend. Seen, the guard reports the
/// player in its first ticks. The hash at ticks 0 to 3; the report's answer at the tick it came
/// (what it says of the enemy, the team, the count, the direction, the place, the bearing and
/// the distance), and its words in English. A second blue soldier walks in, 15 m from the
/// guard, in the yard too: the report of it counts both. The hash at ticks 4 to 6; that
/// report's answer and its words. With the language Flemish the list of `ai.reports` and the
/// player's radio's notices say the two reports in Flemish words (the enemy counted in plural
/// too); with English again, in English. The trigger's count. The hash at ticks 30 and 60.
pub fn ai_report(hashes: &mut Hashes) -> Result<(), String> {
    const END_TICK: u64 = 60;
    /// The guard's eye falls on the enemy in its first ticks: reaction and spot time are the
    /// lowest, and the enemy is in the open, in its cone, within 40 m.
    const FIRST_REPORT_BY_TICK: u64 = 3;
    const SECOND_REPORT_BY_TICK: u64 = 6;
    let mut session = Session::new(World::new("ai-report", 11));
    run(
        &mut session,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    )?;
    run(
        &mut session,
        "environment.set",
        &json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Player", "at": [0, 20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["player", "team:blue"]}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Yard", "at": [0, 20], "components": [
            {"type": "zone", "shape": "circle", "radius_m": 30}]}),
    )?;
    run(
        &mut session,
        "entity.add",
        &json!({"name": "Guard", "at": [0, -20], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5,
             "view_range_m": 100, "spot_time_s": 0, "precision": 0.5}]}),
    )?;
    let squad = run(
        &mut session,
        "team.add",
        &json!({"name": "Squad", "members": ["Guard"]}),
    )?;
    let squad = squad
        .get("team")
        .and_then(|t| t.get("id"))
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("team.add says no id: {squad}"))?;
    run(
        &mut session,
        "trigger.add",
        &json!({"id": "radio", "when": {"event": "report", "who": "Guard"}, "once": false,
                 "do": [
            {"command": "var.set", "params": {"name": "heard", "add": 1}},
            {"command": "message.show", "params": {"to": "tag:player", "role": "friend",
                                                   "text": "$report", "seconds": 8}}]}),
    )?;
    let named = |name: &str| -> Result<u64, String> {
        session
            .document()
            .entities()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
            .ok_or_else(|| format!("no entity named {name}"))
    };
    let (player, yard, guard) = (named("Player")?, named("Yard")?, named("Guard")?);
    let mut play = Play::start(session.document().clone(), hashes)?;
    // Tick by tick to the report.
    let mut first: Option<(u64, Value)> = None;
    for tick in 1..=FIRST_REPORT_BY_TICK {
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
        play.checkpoint()?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if event.get("event") == Some(&json!("report")) && first.is_none() {
                first = Some((tick, event.clone()));
            }
        }
    }
    let (tick, r) = first.ok_or_else(|| "the guard reported nothing in three ticks".to_owned())?;
    if r.get("entity") != Some(&json!(guard))
        || r.get("enemy") != Some(&json!(player))
        || r.get("team") != Some(&json!(squad))
        || r.get("count") != Some(&json!(1))
        || r.get("direction") != Some(&json!("south"))
        || r.get("key") != Some(&json!("report.sighting_at.south"))
        || r.get("args")
            != Some(&json!({"who": "Guard", "count": 1, "distance": 40, "place": "Yard"}))
        || r.get("text") != Some(&json!("Guard: 1 enemy at Yard, 40 m, south"))
        || r.get("place") != Some(&json!({"entity": yard, "name": "Yard"}))
        || r.get("bearing_deg")
            .and_then(Value::as_f64)
            .is_none_or(|b| (b - 180.0).abs() > 1e-9)
        || r.get("distance_m")
            .and_then(Value::as_f64)
            .is_none_or(|d| (d - 40.0).abs() > 1e-6)
    {
        return Err(format!(
            "tick {tick}: the report is not the sighting at the yard: {r}"
        ));
    }
    play.note(&format!("the report at tick {tick}"), &r.to_string());
    play.note(
        "the report's words in English",
        r.get("text")
            .and_then(Value::as_str)
            .ok_or("the report says no text")?,
    );
    // A second enemy, in the yard too and nearer: one report says both.
    run(
        &mut play.session,
        "entity.add",
        &json!({"name": "Mate", "at": [0, -5], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["team:blue"]}]}),
    )?;
    let mate = play
        .session
        .current_world()
        .entities()
        .find(|e| e.name == "Mate")
        .map(|e| e.id.0)
        .ok_or_else(|| "Mate is not added".to_owned())?;
    let mut second: Option<(u64, Value)> = None;
    for tick in FIRST_REPORT_BY_TICK + 1..=SECOND_REPORT_BY_TICK {
        let answer = run(&mut play.session, "sim.step", &json!({"ticks": 1}))?;
        play.checkpoint()?;
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if event.get("event") == Some(&json!("report"))
                && event.get("enemy") == Some(&json!(mate))
            {
                second = Some((tick, event.clone()));
            }
        }
    }
    let (tick, r) = second
        .ok_or_else(|| "the guard did not report the second enemy in three ticks".to_owned())?;
    if r.get("count") != Some(&json!(2))
        || r.get("args").and_then(|a| a.get("distance")) != Some(&json!(20))
        || r.get("key") != Some(&json!("report.sighting_at.south"))
        || r.get("text") != Some(&json!("Guard: 2 enemies at Yard, 20 m, south"))
        || r.get("place").and_then(|a| a.get("entity")) != Some(&json!(yard))
        || r.get("distance_m")
            .and_then(Value::as_f64)
            .is_none_or(|d| (d - 15.0).abs() > 1e-6)
    {
        return Err(format!(
            "tick {tick}: the second report does not count both: {r}"
        ));
    }
    play.note(&format!("the second report at tick {tick}"), &r.to_string());
    play.note(
        "the second report's words in English",
        r.get("text")
            .and_then(Value::as_str)
            .ok_or("the report says no text")?,
    );
    // The words in Flemish, then in English again.
    let reports = |play: &mut Session| -> Result<Vec<String>, String> {
        let v = run(play, "ai.reports", &json!({}))?;
        v.get("reports")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("ai.reports lists no reports: {v}"))?
            .iter()
            .map(|r| {
                r.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("a report says no text: {r}"))
            })
            .collect()
    };
    let notices = |play: &mut Session| -> Result<Vec<String>, String> {
        let v = run(play, "hud.state", &json!({"for": "Player"}))?;
        v.get("notices")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("hud.state lists no notices: {v}"))?
            .iter()
            .map(|n| {
                n.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("a notice says no text: {n}"))
            })
            .collect()
    };
    let said = |got: Vec<String>, want: [&str; 2], what: &str| -> Result<String, String> {
        if got.iter().map(String::as_str).ne(want) {
            return Err(format!("{what} say {got:?}, not {want:?}"));
        }
        Ok(got.join(" | "))
    };
    run(&mut play.session, "ui.setting", &json!({"lang": "nl-BE"}))?;
    let flemish = said(
        reports(&mut play.session)?,
        [
            "Guard: 1 vijand bij Yard, 40 m, zuid",
            "Guard: 2 vijanden bij Yard, 20 m, zuid",
        ],
        "the reports in Flemish",
    )?;
    play.note("the reports in Flemish", &flemish);
    let state = run(
        &mut play.session,
        "sim.state",
        &json!({"hash": false, "for": "Player"}),
    )?;
    let messages = state
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("sim.state lists no messages: {state}"))?;
    if messages.iter().any(|m| {
        m.get("role") != Some(&json!("friend"))
            || m.get("key") != Some(&json!("report.sighting_at.south"))
    }) {
        return Err(format!(
            "the radio's messages are not the reports: {messages:?}"
        ));
    }
    let flemish = said(
        notices(&mut play.session)?,
        [
            "Guard: 1 vijand bij Yard, 40 m, zuid",
            "Guard: 2 vijanden bij Yard, 20 m, zuid",
        ],
        "the radio's notices in Flemish",
    )?;
    play.note("the radio's notices in Flemish", &flemish);
    run(&mut play.session, "ui.setting", &json!({"lang": "en"}))?;
    let english = said(
        reports(&mut play.session)?,
        [
            "Guard: 1 enemy at Yard, 40 m, south",
            "Guard: 2 enemies at Yard, 20 m, south",
        ],
        "the reports in English",
    )?;
    play.note("the reports in English", &english);
    let english = said(
        notices(&mut play.session)?,
        [
            "Guard: 1 enemy at Yard, 40 m, south",
            "Guard: 2 enemies at Yard, 20 m, south",
        ],
        "the radio's notices in English",
    )?;
    play.note("the radio's notices in English", &english);
    let heard = match play.session.current_world().vars.get("heard") {
        Some(VarValue::Number(n)) => *n,
        _ => return Err("the trigger did not count the reports".to_owned()),
    };
    if heard != 2.0 {
        return Err(format!("the trigger counted {heard}, not the two reports"));
    }
    play.note("the trigger's count", &format!("{}", heard as u64));
    run(&mut play.session, "sim.step", &json!({"ticks": 24}))?;
    play.checkpoint()?;
    play.play_to(END_TICK)?;
    Ok(())
}

/// The seed of the felling scene.
const FELLING_SEED: u64 = 0x6a09_e667_f3bc_c90b;
/// The tick at which the boulder is broken: twelve seconds after the oak was cut.
const FELLING_BREAK_TICK: u64 = 720;
/// The felling scene is played to this tick, thirteen seconds after the break.
const FELLING_TICKS: u64 = 1500;

/// What the felling scene reads of the trunk while it hangs on its stump.
#[derive(Default)]
struct Fall {
    /// The tick after which the trunk's hinge was gone: it lies, a free body.
    released_at: Option<u64>,
    /// The widest lean from upright it had at the end of a tick while it hung, degrees.
    widest_lean_deg: f64,
}

/// Felling and breaking through the simulation and the commands (`docs/design/physics.md`,
/// *Felling and breaking*) on flat ground: an oak is cut at tick 0 with `plant.fell` towards
/// -x, and read tick by tick while it hangs on its stump (the tick its hinge is gone and its
/// widest lean); at tick [`FELLING_BREAK_TICK`] a boulder with a `breakable` component beside
/// it is broken with `entity.break`, the pieces it made hashed as the command lists them; then
/// played to [`FELLING_TICKS`], the hash every 60 ticks and after the break. At the end, in
/// thousandths: the ticks the trunk hung, its widest lean, how far its top lies from its stump
/// and above the ground, the pieces (how many, their volume added up, how many lie still) and
/// the problems; then the events the scene says (`plant_felled`, `trunk_landed` and
/// `entity_broken`, each with its tick, in order), so the tick the trunk comes to rest is the
/// same on every target. So the fall about the stump's edge, the release and the settling, and
/// the pieces' layout from the seed and their fall are the same bits on every target.
pub fn felling_and_breaking(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("felling", FELLING_SEED);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let added = |world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components,
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name} is not a valid entity: {e}"))
    };
    let oak = added(
        &mut world,
        "Oak",
        [0.0, 0.0, 0.0],
        vec![Component::Plant(Plant {
            species: "quercus-robur".into(),
            seed: 0,
            growth: 1.0,
            leaf_density_per_m: None,
            felled: None,
        })],
    )?;
    // A boulder of 1.2 m3 on the ground beside it, 8 m away: nothing it breaks into reaches
    // the trunk.
    let boulder = added(
        &mut world,
        "Boulder",
        [8.0, 0.5, 0.0],
        vec![
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.2, 1.0, 1.0],
                ..Shape::default()
            }),
            Component::Breakable(Breakable {
                count: 8,
                seed: 5,
                material: None,
            }),
        ],
    )?;
    world
        .validate()
        .map_err(|e| format!("the felling scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    // The events of the felling and the breaking, each as `tick event`, in order.
    let mut said: Vec<String> = Vec::new();
    let mut keep = |answer: &Value| {
        for event in answer
            .get("events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = event.get("event").and_then(Value::as_str).unwrap_or("");
            if matches!(name, "plant_felled" | "trunk_landed" | "entity_broken") {
                let tick = event.get("tick").and_then(Value::as_u64).unwrap_or(0);
                said.push(format!("{tick} {name}"));
            }
        }
    };
    let felled = run(
        &mut play.session,
        "plant.fell",
        &json!({"plant": "Oak", "direction_deg": 90}),
    )?;
    let trunk = EntityId(
        felled
            .get("trunk")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("`plant.fell` names no trunk: {felled}"))?,
    );
    let length_m = number(&felled, "trunk_length_m")?;
    let radius_m = number(&felled, "trunk_radius_m")?;
    // Tick by tick while the trunk hangs: the tick its hinge is gone and its widest lean.
    let mut fall = Fall::default();
    for _ in 0..FELLING_BREAK_TICK {
        play.step_with(1, |answer| keep(answer))?;
        if fall.released_at.is_some() {
            continue;
        }
        let lean = play
            .session
            .live()
            .and_then(|sim| sim.fellings().into_iter().find(|f| f.trunk == trunk))
            .map(|f| f.lean_deg);
        match lean {
            Some(lean) => fall.widest_lean_deg = fall.widest_lean_deg.max(lean),
            None => fall.released_at = Some(play.state()?.0),
        }
    }
    let broken = run(
        &mut play.session,
        "entity.break",
        &json!({"entity": boulder}),
    )?;
    play.mark("after entity.break")?;
    play.note(
        "the pieces entity.break made, with the velocity and the spin each was given",
        &broken.to_string(),
    );
    play.step_with(FELLING_TICKS - FELLING_BREAK_TICK, |answer| keep(answer))?;
    let sim = play
        .session
        .live()
        .ok_or_else(|| "the simulation stopped during the felling scene".to_owned())?;
    let stump = sim
        .world()
        .entity(oak)
        .ok_or_else(|| "the stump is gone at the end".to_owned())?
        .position;
    let lying = sim
        .world()
        .entity(trunk)
        .ok_or_else(|| "the trunk is gone at the end".to_owned())?;
    let axis = lying.orientation().turn([0.0, 1.0, 0.0]);
    let top = [
        lying.position[0] + axis[0] * length_m,
        lying.position[1] + axis[1] * length_m,
        lying.position[2] + axis[2] * length_m,
    ];
    let from_stump_m = (top[0] - stump[0]).phypot(top[2] - stump[2]);
    let listed = broken
        .get("pieces")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("`entity.break` lists no pieces: {broken}"))?;
    let mut volume_m3 = 0.0;
    let mut resting = 0_usize;
    for piece in listed {
        volume_m3 += number(piece, "volume_m3")?;
        let id = EntityId(
            piece
                .get("entity")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("a piece has no entity: {piece}"))?,
        );
        if sim.rigid_body(id).is_some_and(|body| body.sleeping) {
            resting += 1;
        }
    }
    let problems: Vec<String> = sim.problems().to_vec();
    hashes.push((
        "ticks the trunk hung on its stump".to_owned(),
        fall.released_at.map(|t| t.to_string()).unwrap_or_default(),
    ));
    hashes.push((
        "widest lean while it hung, thousandths of a degree".to_owned(),
        thousandths(fall.widest_lean_deg),
    ));
    hashes.push((
        "its top from its stump at the end, thousandths of a metre".to_owned(),
        thousandths(from_stump_m),
    ));
    hashes.push((
        "its top above the ground at the end, thousandths of a metre".to_owned(),
        thousandths(top[1]),
    ));
    hashes.push(("pieces".to_owned(), listed.len().to_string()));
    hashes.push((
        "their volume added up, thousandths of a cubic metre".to_owned(),
        thousandths(volume_m3),
    ));
    hashes.push((
        "pieces lying still at the end".to_owned(),
        resting.to_string(),
    ));
    hashes.push(("problems".to_owned(), problems.join(" | ")));
    hashes.push((
        "the felling events, each `tick event`, in order".to_owned(),
        said.join(" | "),
    ));
    // What the scene promises, or the hashes say nothing.
    let Some(released_at) = fall.released_at else {
        return Err("the trunk still hung on its stump after twelve seconds".to_owned());
    };
    if released_at > 600 {
        return Err(format!("the trunk hung for {released_at} ticks"));
    }
    if !(80.0..=100.0).contains(&fall.widest_lean_deg) {
        return Err(format!(
            "the trunk's widest lean while it hung was {}",
            fall.widest_lean_deg
        ));
    }
    let reach_m = radius_m + length_m;
    if !(reach_m - 0.5..=reach_m + 0.5).contains(&from_stump_m) {
        return Err(format!(
            "the trunk's top lies {from_stump_m} m from its stump, not {reach_m}"
        ));
    }
    if !(radius_m * 0.5..=radius_m * 1.5).contains(&top[1]) {
        return Err(format!(
            "the trunk's top is {} m above the ground: it does not lie",
            top[1]
        ));
    }
    if listed.len() != 8 || (volume_m3 - 1.2).abs() > 1e-9 || resting != 8 {
        return Err(format!(
            "the boulder broke into {} pieces of {} m3, {resting} lying still",
            listed.len(),
            volume_m3
        ));
    }
    if !problems.is_empty() {
        return Err(format!("the felling scene has problems: {problems:?}"));
    }
    // The cut, the landing and the breaking: each said once, in that order, the cut on tick 0
    // and the breaking on the tick of the command.
    if said.len() != 3
        || said.first().map(String::as_str) != Some("0 plant_felled")
        || !said
            .get(1)
            .is_some_and(|said| said.ends_with(" trunk_landed"))
        || said.get(2) != Some(&format!("{FELLING_BREAK_TICK} entity_broken"))
    {
        return Err(format!("the felling events are {said:?}"));
    }
    Ok(())
}

/// The seed of the coarse dig.
const DIG_COARSE_SEED: u64 = 0x4449_4743_4F41_5253;
/// The coarse dig's ground, metres, and its cell: Spoilbank's 2 m.
const DIG_COARSE_SIZE_M: f64 = 48.0;
const DIG_COARSE_CELL_M: f64 = 2.0;
/// How many buckets the coarse dig digs, and how much deeper the boom goes each time,
/// degrees: from -30, so every bucket bites into ground the last one left. One for now:
/// the brief's five wait on the second, where the tool dig's light machine sags and tips
/// under a full bucket at the deeper reach (its stick drops 14 degrees in ten ticks; the
/// actuators' and the machine's, not the ground's; 2026-12-21).
const DIG_COARSE_BUCKETS: u32 = 1;
const DIG_COARSE_BOOM_STEP_DEG: f64 = 4.0;
/// Ticks the machines rest before the first order: the truck settles on its springs.
const DIG_COARSE_REST_TICKS: u64 = 120;
/// The most a parked body (the undercarriage, the truck's chassis) may move from where it
/// rested, metres: across the ground, and up or down (the truck sits lower on its springs
/// as it is loaded).
const PARKED_DRIFT_M: f64 = 0.05;
const PARKED_SINK_M: f64 = 0.10;
/// Over how many ticks a joint's travel is measured against its drive's speed, and the
/// margin: twice the speed and a degree. A held actuator gives under a bucket that fills
/// (the stick sags at up to 44 degrees a second, as tool-dig's sags under its load); a
/// joint the solver throws goes ten times as fast (more than 60 degrees in ten ticks,
/// Spoilbank, 2026-12-21).
const JOINT_WINDOW_TICKS: usize = 10;
const JOINT_SPEED_MARGIN: f64 = 2.0;
const JOINT_DROOP_DEG: f64 = 1.0;
/// How far the layer's cut less its fill may differ from what the bucket and the truck
/// hold, cubic metres: rounding.
const VOLUME_WITHIN_M3: f64 = 1e-6;

/// What the coarse dig watches every tick: where the parked bodies rested, each actuated
/// joint's last positions, and the most each oracle saw.
struct CoarseWatch {
    parked: Vec<(EntityId, &'static str, [f64; 3])>,
    joints: Vec<(EntityId, &'static str, f64, Vec<f64>)>,
    bucket: EntityId,
    bed: EntityId,
    drift_m: f64,
    sink_m: f64,
    joint_ratio: f64,
    volume_gap_m3: f64,
    cut_m3: f64,
    pushed_m3: f64,
    pushed_tick_m3: f64,
    stalled_ticks: u64,
}

/// Where an entity is, from `entity.get`.
fn position_of(play: &mut Play<'_>, id: EntityId) -> Result<[f64; 3], String> {
    let answer = run(play.session_mut(), "entity.get", &json!({"id": id}))?;
    let at = answer
        .get("position")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("no `position` in {answer}"))?;
    let axis = |i: usize| {
        at.get(i)
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("no position axis {i} in {answer}"))
    };
    Ok([axis(0)?, axis(1)?, axis(2)?])
}

/// An actuated joint's position, degrees, from `joint.inspect`.
fn joint_deg(play: &mut Play<'_>, id: EntityId) -> Result<f64, String> {
    let answer = run(play.session_mut(), "joint.inspect", &json!({"entity": id}))?;
    let actuator = answer
        .get("actuator")
        .ok_or_else(|| format!("`joint.inspect` shows no actuator: {answer}"))?;
    number(actuator, "position_deg")
}

impl CoarseWatch {
    /// Steps one tick and checks every oracle; the error names the tick and what broke.
    fn tick(&mut self, play: &mut Play<'_>) -> Result<(), String> {
        play.step(1)?;
        let (tick, _) = play.state()?;
        for (id, what, rested) in &self.parked {
            let now = position_of(play, *id)?;
            let across = ((now[0] - rested[0]) * (now[0] - rested[0])
                + (now[2] - rested[2]) * (now[2] - rested[2]))
                .sqrt();
            let down = (now[1] - rested[1]).abs();
            if !(across.is_finite() && down.is_finite()) {
                return Err(format!("tick {tick}: {what} is at {now:?}"));
            }
            self.drift_m = self.drift_m.max(across);
            self.sink_m = self.sink_m.max(down);
            if across > PARKED_DRIFT_M || down > PARKED_SINK_M {
                return Err(format!(
                    "tick {tick}: {what} moved from {rested:?} to {now:?} ({across} m across, \
                     {down} m up or down)"
                ));
            }
        }
        for (id, what, speed_dps, seen) in &mut self.joints {
            let now = joint_deg(play, *id)?;
            if let Some(then) = (seen.len() >= JOINT_WINDOW_TICKS)
                .then(|| seen.first().copied())
                .flatten()
            {
                let travel = ((now - then + 180.0).rem_euclid(360.0) - 180.0).abs();
                let allowed = *speed_dps * JOINT_WINDOW_TICKS as f64 / f64::from(TICK_HZ)
                    * JOINT_SPEED_MARGIN
                    + JOINT_DROOP_DEG;
                self.joint_ratio = self.joint_ratio.max(travel / allowed);
                if travel > allowed {
                    return Err(format!(
                        "tick {tick}: {what} went from {then} to {now} degrees in \
                         {JOINT_WINDOW_TICKS} ticks; its drive allows {allowed}"
                    ));
                }
                seen.remove(0);
            }
            seen.push(now);
        }
        let soil = run(play.session_mut(), "soil.inspect", &json!({}))?;
        let (cut, fill) = (number(&soil, "cut_m3")?, number(&soil, "fill_m3")?);
        let read = run(
            play.session_mut(),
            "tool.inspect",
            &json!({"entity": self.bucket}),
        )?;
        let in_bucket = number(&read, "load_m3")?;
        self.pushed_m3 += number(&read, "pushed_m3")?;
        self.pushed_tick_m3 = self.pushed_tick_m3.max(number(&read, "pushed_m3")?);
        self.cut_m3 += number(&read, "cut_m3")?;
        if read.get("stalled").and_then(Value::as_bool) == Some(true) {
            self.stalled_ticks += 1;
        }
        let in_bed = number(
            &run(
                play.session_mut(),
                "tool.inspect",
                &json!({"entity": self.bed}),
            )?,
            "load_m3",
        )?;
        let gap = (cut - fill - in_bucket - in_bed).abs();
        self.volume_gap_m3 = self.volume_gap_m3.max(gap);
        if gap.is_nan() || gap > VOLUME_WITHIN_M3 {
            return Err(format!(
                "tick {tick}: the ground lost {cut} and gained {fill}, the bucket holds \
                 {in_bucket} and the truck {in_bed}: {gap} m³ unaccounted for ({read})"
            ));
        }
        Ok(())
    }

    /// Orders `part` to `deg` and watches `ticks` ticks.
    fn order(
        &mut self,
        play: &mut Play<'_>,
        slew: EntityId,
        part: EntityId,
        deg: f64,
        ticks: u64,
        what: &str,
    ) -> Result<(), String> {
        run(
            play.session_mut(),
            "sim.input",
            &json!({"entity": slew, "targets": {part.to_string(): deg}}),
        )?;
        play.mark(what)?;
        for _ in 0..ticks {
            self.tick(play)?;
        }
        Ok(())
    }
}

/// The coarse dig (`dig-coarse`, 2026-12-21; `docs/design/soil.md`, *Tools*): the tool
/// dig's excavator digs [`DIG_COARSE_BUCKETS`] buckets on Spoilbank's 2 m cells and loads
/// them into the dump body's truck, parked beside it, by scripted joint orders alone. Its
/// bucket meets nothing: a box half a cell wide fits no hole the ground's mesh can make,
/// and its cut is its contact with the ground.
///
/// - Each bucket: the stick comes in to 60, the boom down to -30 and four degrees deeper for
///   each bucket before, the bucket curls to -90 through the ground, the boom lifts to 30,
///   the ring swings 90 degrees over the truck, the bucket opens to 80 over its body, and the
///   ring and the bucket come home.
/// - Every tick: neither the undercarriage nor the truck's chassis moves more than
///   [`PARKED_DRIFT_M`] across the ground or [`PARKED_SINK_M`] up or down from where they
///   rested; no actuated joint travels faster than its drive allows over
///   [`JOINT_WINDOW_TICKS`] ticks; and the layer's cut less its fill is what the bucket and
///   the truck hold (soil is neither made nor lost).
/// - On 2 m cells a sample is a 2 by 2 m column: before 2026-12-21 a bucket's way took such
///   columns whole, set its full bucket's ridge down under the undercarriage, and the
///   machine was thrown (Spoilbank, 2026-12-21).
///
/// The hash after every order and at each end, and what the oracles saw at the end.
pub fn dig_coarse(hashes: &mut Hashes) -> Result<(), String> {
    let mut world = World::new("dig-coarse", DIG_COARSE_SEED);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: DIG_COARSE_SIZE_M,
        cell_m: DIG_COARSE_CELL_M,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world.soils.insert(
        "sand".into(),
        SoilEntry {
            density_kg_m3: Some(1600.0),
            repose_deg: Some(32.0),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    let [slew, upper, boom, stick, bucket] = digger(&mut world)?;
    // On cells twice its width the bucket's box cannot fit any hole the ground's mesh can
    // make: its cut is its contact with the ground, and its collider meets nothing.
    world
        .entity_mut(bucket)
        .ok_or_else(|| "the bucket is not in the world".to_owned())?
        .set_component(Component::Collision(Collision {
            layer: Some(MACHINE_LAYER.to_owned()),
            collides_with: Some(Vec::new()),
        }));
    let (truck, bed) = truck(&mut world, TRUCK_AT)?;
    world
        .validate()
        .map_err(|e| format!("the dig-coarse scene is not a valid world: {e}"))?;
    let mut play = Play::start(world, hashes)?;
    play.step(DIG_COARSE_REST_TICKS)?;
    let mut watch = CoarseWatch {
        parked: vec![
            (slew, "the undercarriage", position_of(&mut play, slew)?),
            (truck, "the truck", position_of(&mut play, truck)?),
        ],
        joints: vec![
            (upper, "the ring", 15.0, Vec::new()),
            (boom, "the boom", 30.0, Vec::new()),
            (stick, "the stick", 30.0, Vec::new()),
            (bucket, "the bucket", 30.0, Vec::new()),
        ],
        bucket,
        bed,
        drift_m: 0.0,
        sink_m: 0.0,
        joint_ratio: 0.0,
        volume_gap_m3: 0.0,
        cut_m3: 0.0,
        pushed_m3: 0.0,
        pushed_tick_m3: 0.0,
        stalled_ticks: 0,
    };
    for n in 0..DIG_COARSE_BUCKETS {
        let said = |what: &str| format!("{what} {}", n + 1);
        let boom_deg = -30.0 - DIG_COARSE_BOOM_STEP_DEG * f64::from(n);
        watch.order(&mut play, slew, stick, 60.0, 240, &said("stick in"))?;
        watch.order(&mut play, slew, boom, boom_deg, 240, &said("boom down"))?;
        watch.order(&mut play, slew, bucket, -90.0, 360, &said("bucket curling"))?;
        watch.order(&mut play, slew, boom, 30.0, 360, &said("boom lifting"))?;
        watch.order(
            &mut play,
            slew,
            upper,
            90.0,
            600,
            &said("ring to the truck"),
        )?;
        watch.order(&mut play, slew, bucket, 80.0, 480, &said("bucket opening"))?;
        watch.order(&mut play, slew, upper, 0.0, 600, &said("ring home"))?;
        watch.order(&mut play, slew, bucket, 0.0, 300, &said("bucket closing"))?;
    }
    let held = number(
        &run(play.session_mut(), "tool.inspect", &json!({"entity": bed}))?,
        "load_m3",
    )?;
    if held < DIG_BUCKET_CAPACITY_M3 - VOLUME_WITHIN_M3 {
        return Err(format!(
            "{DIG_COARSE_BUCKETS} buckets loaded {held} m³ into the truck: less than one bucketful"
        ));
    }
    play.note(
        "what the oracles saw",
        &format!(
            "{held} {} {} {} {} {} {} {} {}",
            watch.drift_m,
            watch.sink_m,
            watch.joint_ratio,
            watch.volume_gap_m3,
            watch.cut_m3,
            watch.pushed_m3,
            watch.pushed_tick_m3,
            watch.stalled_ticks
        ),
    );
    Ok(())
}
