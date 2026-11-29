//! The scenarios themselves. Each pushes its labelled hashes and stops at the first error.

use crate::{hash_text, hex, physics_scene};
use gamecraft_engine::{Session, example_world};
use gamecraft_math::StateHasher;
use gamecraft_sim::TICK_HZ;
use gamecraft_sim::physics::{Material, Physics, Pose, Velocity};
use gamecraft_world::{EntityId, Terrain, World};
use serde_json::{Value, json};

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

/// Rows of the 4 km height field hashed together, so a difference names a band of rows.
const TERRAIN_BAND_ROWS: usize = 128;

/// Labelled hashes, in order.
pub type Hashes = Vec<(String, String)>;

/// Runs one command, its error as a sentence that names the scenario's step.
fn run(session: &mut Session, command: &str, params: &Value) -> Result<Value, String> {
    session
        .run(command, params)
        .map_err(|e| format!("`{command}` with {params} failed: {e}"))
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

    /// Steps `ticks`, stopping at every multiple of [`CHECKPOINT_TICKS`] to record the hash.
    fn step(&mut self, ticks: u64) -> Result<(), String> {
        let (mut tick, _) = self.state()?;
        let end = tick.saturating_add(ticks);
        while tick < end {
            let next = (tick / CHECKPOINT_TICKS + 1)
                .saturating_mul(CHECKPOINT_TICKS)
                .min(end);
            run(
                &mut self.session,
                "sim.step",
                &json!({"ticks": next - tick}),
            )?;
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
            if command == "sim.step" {
                let ticks = params.get("ticks").and_then(Value::as_u64).ok_or_else(|| {
                    format!("script step {index}: sim.step needs a whole number of `ticks`")
                })?;
                self.step(ticks)?;
            } else {
                run(&mut self.session, command, params)
                    .map_err(|e| format!("script step {index}: {e}"))?;
            }
        }
        Ok(())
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

/// A launcher with a sight and a far zero (`docs/design/ballistics.md`, *The sight*) on a flat
/// range: the elevation of its zero (as JSON, so every bit of it counts), `query.aim`'s
/// answer for a target, shots at a level look hitting screens 100 to 400 m away, and a guard
/// with the same zeroed launcher firing at an enemy 100 m north, hashed every second for three
/// seconds, with the point its first shot hit.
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
    for range in [100, 200, 300, 400] {
        run(
            &mut session,
            "entity.add",
            &json!({
                "name": format!("Screen {range}"),
                "position": [0, 15, -(f64::from(range) + 0.005)],
                "components": [{"type": "shape", "kind": "box", "size": [40, 30, 0.01], "solid": true}],
            }),
        )?;
    }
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
        .zero_elevation_deg(&elevation);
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
    for range in [100, 200, 300, 400] {
        run(
            &mut play,
            "sim.fire",
            &json!({"entity": "Post", "yaw_deg": 0, "pitch_deg": 0}),
        )?;
        let mut point = None;
        for _ in 0..90 {
            let answer = run(&mut play, "sim.step", &json!({"ticks": 1, "hash": false}))?;
            if let Some(hit) = first_hit(&answer) {
                point = hit.get("point").cloned();
                break;
            }
        }
        let point =
            point.ok_or_else(|| format!("the shot at the screen {range} m away hit nothing"))?;
        hashes.push((format!("hit at {range} m"), hash_text(&point.to_string())));
    }
    let mut first = None;
    for _ in 0..3 {
        let answer = run(&mut play, "sim.step", &json!({"ticks": 60}))?;
        if first.is_none() {
            first = answer
                .get("events")
                .and_then(Value::as_array)
                .and_then(|events| {
                    events.iter().find(|e| {
                        e.get("event").is_some_and(|kind| kind == "hit")
                            && e.get("target").is_some_and(|target| target == enemy)
                    })
                })
                .and_then(|e| e.get("point").cloned());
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
    let state = run(&mut play.session, "sim.state", &json!({"hash": false}))?;
    let vars_messages = state
        .get("vars")
        .cloned()
        .ok_or("sim.state lists no vars")?;
    let messages = state
        .get("messages")
        .cloned()
        .ok_or("sim.state lists no messages")?;
    let text = json!([vars_messages, messages]).to_string();
    play.hashes
        .push(("vars and messages".to_owned(), hash_text(&text)));
    Ok(())
}

/// Two scatters on the example world, one over the whole terrain with a minimum distance and
/// a slope limit, one in a circle with a clearing: each answer, then the document's text.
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
