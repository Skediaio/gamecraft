//! The scenarios themselves. Each pushes its labelled hashes and stops at the first error.

use crate::{hash_text, hex};
use gamecraft_engine::{Session, example_world};
use gamecraft_math::StateHasher;
use gamecraft_sim::TICK_HZ;
use gamecraft_world::{Component, EntityDraft, Launcher, MadeOf, Shape, ShapeKind, Terrain, World};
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

/// A burst through walls and a round off a plate, in a world with materials
/// (`docs/design/ballistics.md`): four rounds of a 5.56 through a board of drywall and a
/// wooden door into a concrete block behind them, and one round at a grazing angle on a sheet
/// of steel that skips off and is still flying when the scenario ends. The hash of every second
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
            resistance_mpa,
            hard,
            ricochet_deg,
            deflect_mrad_per_m,
            density_kg_m3: None,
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
/// a plate stops, one into the head of a soldier lying down, and a soldier whose arm a round
/// disables shooting wide. The hash of every second for four seconds, then the text of every
/// event: the shot's draw is seeded, so both targets must part with the same bits.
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
            resistance_mpa,
            hard,
            ricochet_deg,
            deflect_mrad_per_m,
            density_kg_m3: None,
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
            facing,
            material: material.to_string(),
            thickness_m: t,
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
                // Through the thin helmet, into the head.
                run(&mut play.session, "sim.fire", &json!({"entity": head}))?;
            }
            91 => {
                // The ceramic plate stops it.
                run(&mut play.session, "sim.fire", &json!({"entity": chest}))?;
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
