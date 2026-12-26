//! The engines and the tyres of the vehicles as commands hear them (`docs/design/sound.md`,
//! *Engines*): `vehicle.add` and `vehicle.set` take the `sound` block and refuse what is
//! wrong in it, naming the field all the way down; `audio.vehicle.state` says which loops
//! sound for a listener, at what share and pitch: an engine idling between two loops sounds
//! both with equal power, each pitched by its speed over the one it was recorded at; off the
//! throttle the off-load loops take over within the fade time; from a seat inside the
//! vehicle they pass through the cabin's low-pass; a starter, a shutdown and a gear change
//! are one-shots; and none of it moves any state hash.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_math::Portable;
use gamecraft_world::World;
use serde_json::{Value, json};

/// The share of each of two loops crossfaded with equal power half way.
const HALF: f64 = std::f64::consts::FRAC_1_SQRT_2;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn ticks(s: &mut Session, count: u32) {
    run(s, "sim.step", json!({"ticks": count}));
}

fn wheels() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

fn seats() -> Value {
    json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]},
        {"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}
    ])
}

/// The engine loops of the test car: recorded at 600, 1000, 2000 and 4000 rpm, on load and
/// off load, around the idle of 800; a starter, a shutdown and a gear change; a cabin; and a
/// tyre loop for every surface.
fn sound(start: &str) -> Value {
    json!({
        "engine": {
            "loops": [
                {"rpm": 600, "on_load": "assets/s/veh/600_on.wav", "off_load": "assets/s/veh/600_off.wav"},
                {"rpm": 1000, "on_load": "assets/s/veh/1000_on.wav", "off_load": "assets/s/veh/1000_off.wav"},
                {"rpm": 2000, "on_load": "assets/s/veh/2000_on.wav", "off_load": "assets/s/veh/2000_off.wav"},
                {"rpm": 4000, "on_load": "assets/s/veh/4000_on.wav"}
            ],
            "starter": "assets/s/veh/starter.wav",
            "shutdown": "assets/s/veh/shutdown.wav",
            "shift": "assets/s/veh/shift.wav",
            "start": start
        },
        "cabin": {"lowpass_hz": 1200, "volume_db": -3},
        "tyres": [{"file": "assets/s/veh/tyres.wav"}]
    })
}

/// A flat world with a crate on the ground at (0, 0), with a shape and a body.
fn crate_world() -> Session {
    let mut s = Session::new(World::new("cars", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200}
        ]}),
    );
    s
}

/// A flat world with a car on its wheels at (0, 20), facing north, with a driver's and a
/// passenger's seat, the default drivetrain, and the `sound` block of `sound(start)` (`None`
/// for no block), and two characters beside it. Not started.
fn car_world(sound: Option<Value>) -> Session {
    let mut s = Session::new(World::new("cars", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    let mut component = json!({
        "type": "vehicle", "wheels": wheels(), "seats": seats(), "drag": 40, "drivetrain": {}
    });
    if let Some(sound) = sound {
        component["sound"] = sound;
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            component
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Passenger", "at": [1.6, 17.5], "components": [{"type": "character"}]}),
    );
    s
}

/// The crate's `vehicle` component as `entity.get` shows it.
fn crate_vehicle(s: &mut Session) -> Value {
    run(s, "entity.get", json!({"id": "Crate"}))["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .unwrap()
        .clone()
}

/// `audio.vehicle.state` for a listener 5 m east of the car, at the height its engine sounds
/// from, looking north; more parameters as given.
fn state(s: &mut Session, more: Value) -> Value {
    let mut params = json!({"at": [5.0, 1.65, 20.0]});
    for (key, value) in more.as_object().unwrap() {
        params[key] = value.clone();
    }
    run(s, "audio.vehicle.state", params)
}

/// `audio.vehicle.state` with `params` as given.
fn ask(s: &mut Session, params: Value) -> Value {
    run(s, "audio.vehicle.state", params)
}

/// The one vehicle of the state, as the car's answer.
fn car(state: Value) -> Value {
    let vehicles = state["vehicles"].as_array().unwrap();
    assert_eq!(vehicles.len(), 1, "{state}");
    vehicles[0].clone()
}

/// The loops of `car` of the engine: their files.
fn files(car: &Value) -> Vec<&str> {
    car["loops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["file"].as_str().unwrap())
        .collect()
}

/// The files of the engine's loops of `car` (its tyres left out).
fn engine_files(car: &Value) -> Vec<&str> {
    car["loops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["kind"] == "engine")
        .map(|l| l["file"].as_str().unwrap())
        .collect()
}

/// The loop of `car` that plays `file`.
fn loop_<'a>(car: &'a Value, file: &str) -> &'a Value {
    car["loops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["file"] == file)
        .unwrap_or_else(|| panic!("no loop {file} in {}", car["loops"]))
}

fn gain(car: &Value, file: &str) -> f64 {
    loop_(car, file)["gain"].as_f64().unwrap()
}

fn pitch(car: &Value, file: &str) -> f64 {
    loop_(car, file)["pitch"].as_f64().unwrap()
}

/// The sum of the squares of the shares of the engine's loops: 1 for a crossfade with equal
/// power, however many loops sound.
fn squares(car: &Value) -> f64 {
    car["loops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["kind"] == "engine")
        .map(|l| l["gain"].as_f64().unwrap().ppowi(2))
        .sum()
}

/// A level at the ear `distance` metres from a sound of `level_db` at 1 m: 20 dB less per
/// tenfold distance, and the air's default 10 dB a kilometre.
fn in_air(level_db: f64, distance: f64) -> f64 {
    level_db - 20.0 * distance.plog10() - 10.0 * distance / 1000.0
}

/// The recorded speed of a loop, by its file's name.
fn recorded_rpm(file: &str) -> f64 {
    file.split('/')
        .next_back()
        .unwrap()
        .split('_')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// The cues of `car`, by kind.
fn cues<'a>(car: &'a Value, kind: &str) -> Vec<&'a Value> {
    car["cues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == kind)
        .collect()
}

#[test]
fn vehicle_add_and_set_take_the_sound_block_and_refuse_what_is_wrong_in_it_by_name() {
    let mut s = crate_world();
    let given = json!({"engine": {"loops": [
        {"rpm": 800.0, "on_load": "assets/s/veh/800_on.wav", "off_load": "assets/s/veh/800_off.wav"},
        {"rpm": 3000.0, "on_load": "assets/s/veh/3000_on.wav", "level_db": 95.0}
    ]}});
    let answer = run(
        &mut s,
        "vehicle.add",
        json!({"entity": "Crate", "wheels": wheels(), "sound": given}),
    );
    // Written as the document writes it: only what is not a default.
    assert_eq!(answer["vehicle"]["sound"], given);
    assert_eq!(crate_vehicle(&mut s)["sound"], given);
    // null takes the block away, one undo step.
    let answer = run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": null}),
    );
    assert!(answer["vehicle"]["sound"].is_null());
    assert!(crate_vehicle(&mut s).get("sound").is_none());
    s.undo().unwrap();
    assert_eq!(crate_vehicle(&mut s)["sound"], given);
    // A field that is not the block's: the nearest. A value of the wrong shape: its field,
    // all the way down. A block that is not an object.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"loops": [{"rpm": 800, "on_load": "assets/s/a.wav", "levl_db": 3}]}}}),
        &[
            "`sound.engine.loops[0].levl_db` is not a field of `sound.engine.loops[0]`",
            "the nearest is \"level_db\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"cabbin": {}}}),
        &[
            "`sound.cabbin` is not a field of `sound`",
            "the nearest is \"cabin\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"loops": [{"rpm": "fast", "on_load": "assets/s/a.wav"}]}}}),
        &["`sound.engine.loops[0].rpm` must be a number, got a string"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"loops": [{"rpm": 800}]}}}),
        &["vehicle.sound.engine.loops[0].file is nothing", "`on_load`"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"tyres": [{"file": "assets/s/t.wav", "surface": 3}]}}),
        &["`sound.tyres[0].surface` must be a string, got a number"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {
            "loops": [{"rpm": 800, "off_load": "assets/s/a.wav"}], "start": "whenever"}}}),
        &["`sound.engine.start` must be `driver` or `run`, got a string"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": [1]}),
        &["`sound` must be object, got an array"],
    );
    // A number out of its range, a file outside assets/, loops that do not rise and two tyre
    // loops on one surface: the document's check, which names the field the same way.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"loops": [{"rpm": 50, "on_load": "assets/s/a.wav"}]}}}),
        &[
            "vehicle.sound.engine.loops[0].rpm is 50",
            "100 to 20000 rpm",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"loops": [{"rpm": 800, "on_load": "sounds/a.wav"}]}}}),
        &[
            "vehicle.sound.engine.loops[0].on_load is sounds/a.wav",
            "a path under assets/",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"loops": [
            {"rpm": 2000, "on_load": "assets/s/a.wav"}, {"rpm": 800, "off_load": "assets/s/b.wav"}]}}}),
        &[
            "vehicle.sound.engine.loops[1].rpm is 800",
            "above the 2000 rpm",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"engine": {"fade_s": 61.0}}}),
        &["`sound.engine` is missing `loops`", "1 to 16 loops"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"cabin": {"lowpass_hz": 10.0}}}),
        &["vehicle.sound.cabin.lowpass_hz is 10", "20 to 20000"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "sound": {"tyres": [
            {"file": "assets/s/a.wav", "surface": "gravel"}, {"file": "assets/s/b.wav", "surface": "gravel"}]}}),
        &[
            "vehicle.sound.tyres[1].surface is gravel",
            "already heard on \"gravel\"",
        ],
    );
    // Nothing of the above was stored.
    assert_eq!(crate_vehicle(&mut s)["sound"], given);
}

#[test]
fn an_idling_engine_sounds_its_two_nearest_loops_with_equal_power_each_at_its_pitch() {
    let mut s = car_world(Some(sound("driver")));
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 120);
    // Nobody sits in the car: its engine does not run, and nothing says why.
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["running"], false, "{read}");
    assert_eq!(read["why"], Value::Null, "{read}");
    assert_eq!(read["inside"], false);
    assert_eq!(read["cabin"], Value::Null);
    // The loops are listed, at nothing.
    let mut listed = files(&read);
    listed.sort_unstable();
    assert_eq!(
        listed,
        ["assets/s/veh/1000_off.wav", "assets/s/veh/600_off.wav"]
    );
    assert_eq!(squares(&read), 0.0, "{read}");
    // The driver gets in: the starter sounds and the engine runs; its loops rise under the
    // starter over a second.
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    ticks(&mut s, 2);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["running"], true, "{read}");
    assert_eq!(cues(&read, "starter").len(), 1, "{read}");
    let starter = cues(&read, "starter")[0];
    assert_eq!(starter["file"], "assets/s/veh/starter.wav");
    // Five metres away: a fourteenth of a second after it sounded, at 95 dB less the way.
    let at_s = starter["at_s"].as_f64().unwrap();
    let distance = read["distance_m"].as_f64().unwrap();
    assert!(
        (at_s - (121.0 / 60.0 + distance / 343.0)).abs() < 0.03,
        "{starter}"
    );
    assert!(
        (starter["level_db"].as_f64().unwrap() - in_air(95.0, distance)).abs() < 0.01,
        "{starter}"
    );
    let rising: f64 = files(&read)
        .iter()
        .map(|f| gain(&read, f))
        .sum::<f64>()
        .ppowi(2)
        .sqrt();
    assert!(rising > 0.01 && rising < 0.05, "two ticks in: {rising}");
    // At the idle of 800 rpm, exactly between the loops of 600 and of 1000: both at 0.7071,
    // their squares summing to one, pitched 1.3333 and 0.8; off load, the throttle closed.
    ticks(&mut s, 60);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["rpm"], 800.0, "{read}");
    assert_eq!(read["load"], 0.0);
    assert_eq!(read["gear"], 1);
    assert_eq!(
        engine_files(&read),
        ["assets/s/veh/600_off.wav", "assets/s/veh/1000_off.wav"]
    );
    assert!(
        (gain(&read, "assets/s/veh/600_off.wav") - HALF).abs() < 1.0e-3,
        "{read}"
    );
    assert!(
        (gain(&read, "assets/s/veh/1000_off.wav") - HALF).abs() < 1.0e-3,
        "{read}"
    );
    assert!((squares(&read) - 1.0).abs() < 1.0e-3, "{read}");
    assert!((pitch(&read, "assets/s/veh/600_off.wav") - 1.3333).abs() < 1.0e-4);
    assert!((pitch(&read, "assets/s/veh/1000_off.wav") - 0.8).abs() < 1.0e-12);
    // Five metres east of the car, at the height of its engine: the off-load level at 1 m less
    // 20 dB per tenfold distance and the air's 10 dB a kilometre, nothing in the way, from the
    // listener's left (-1).
    let low = loop_(&read, "assets/s/veh/600_off.wav");
    let distance = read["distance_m"].as_f64().unwrap();
    assert!((distance - 5.0).abs() < 0.05, "{read}");
    assert!((read["delay_s"].as_f64().unwrap() - distance / 343.0).abs() < 1.0e-4);
    assert_eq!(read["solids"], 0, "{read}");
    assert!(
        (low["level_db"].as_f64().unwrap() - in_air(85.0, distance)).abs() < 0.01,
        "{low}"
    );
    assert_eq!(low["pan"], -1.0, "{low}");
    assert_eq!(low["lowpass_hz"], Value::Null);
    assert_eq!(low["bus"], "effects");
    // The tyre loop sounds nothing at a standstill: it is not listed.
    assert!(
        read["loops"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["kind"] == "engine"),
        "{read}"
    );
    // Full throttle: the clutch engages and the engine gathers way, held at its launch speed
    // while the clutch slips under it (the vehicle sprint, 2026-12-08: 2.5 times the idle,
    // 2000 rpm); it works, and only its on-load loops sound, whatever its speed.
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    ticks(&mut s, 60);
    let read = car(state(&mut s, json!({})));
    let rpm = read["rpm"].as_f64().unwrap();
    let launch = gamecraft_sim::drivetrain::LAUNCH_SPEED_OVER_IDLE * 800.0;
    assert!((rpm - launch).abs() < 1.0, "{read}");
    assert_eq!(read["load"], 1.0, "{read}");
    assert_eq!(
        engine_files(&read),
        ["assets/s/veh/1000_on.wav", "assets/s/veh/2000_on.wav"]
    );
    assert!((squares(&read) - 1.0).abs() < 1.0e-3, "{read}");
    for file in engine_files(&read) {
        let wanted = rpm / recorded_rpm(file);
        assert!(
            (pitch(&read, file) - wanted).abs() < 2.0e-3,
            "{file}: {read}"
        );
    }
    // At the launch speed the loop recorded there sounds whole, and the one below it, still
    // listed as it fades out, at nothing.
    assert!(
        (gain(&read, "assets/s/veh/2000_on.wav") - 1.0).abs() < 1.0e-3,
        "{read}"
    );
    assert!(gain(&read, "assets/s/veh/1000_on.wav") < 1.0e-3, "{read}");
    // The tyres roll: whole at 15 m/s, by the speed's share of it.
    let tyres = loop_(&read, "assets/s/veh/tyres.wav");
    assert_eq!(tyres["kind"], "tyres");
    assert_eq!(tyres["pitch"], 1.0);
    assert!(
        (tyres["gain"].as_f64().unwrap() - read["speed_mps"].as_f64().unwrap() / 15.0).abs()
            < 2.0e-4,
        "{read}"
    );
    // Off the throttle: the off-load loops take over within the fade time (0.2 s), counted
    // from the tick the closed throttle first steps: half way after 0.1 s, whole after 0.2.
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 0}));
    ticks(&mut s, 7);
    let read = car(state(&mut s, json!({})));
    assert!(
        (read["load"].as_f64().unwrap() - 0.5).abs() < 1.0e-3,
        "{read}"
    );
    assert_eq!(engine_files(&read).len(), 4, "{read}");
    for file in engine_files(&read) {
        assert!(
            (gain(&read, file) - HALF * speed_share(&read, file)).abs() < 2.0e-3,
            "{read}"
        );
    }
    assert!((squares(&read) - 1.0).abs() < 1.0e-3, "{read}");
    ticks(&mut s, 6);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["load"], 0.0, "{read}");
    assert!(
        engine_files(&read).iter().all(|f| f.contains("_off")),
        "{read}"
    );
    assert!((squares(&read) - 1.0).abs() < 1.0e-3, "{read}");
    // The driver gets out: the shutdown sounds and the loops fade out over the fade time.
    run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    ticks(&mut s, 1);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["running"], false, "{read}");
    assert_eq!(cues(&read, "shutdown").len(), 1, "{read}");
    let before: f64 = engine_files(&read).iter().map(|f| gain(&read, f)).sum();
    ticks(&mut s, 6);
    let read = car(state(&mut s, json!({})));
    let half: f64 = engine_files(&read).iter().map(|f| gain(&read, f)).sum();
    assert!((half / before - 0.5).abs() < 0.02, "{before} {half}");
    ticks(&mut s, 6);
    let read = car(state(&mut s, json!({})));
    assert!(
        engine_files(&read).iter().all(|f| gain(&read, f) == 0.0),
        "{read}"
    );
}

/// The share of the speed crossfade of the loop `file` at the state's rpm (its load taken
/// out), from the recorded speeds of the engine's loops.
fn speed_share(car: &Value, file: &str) -> f64 {
    let rpms = [600.0, 1000.0, 2000.0, 4000.0];
    let rpm = car["rpm"].as_f64().unwrap();
    let recorded = recorded_rpm(file);
    let Some([low, high]) = rpms.windows(2).find(|w| rpm >= w[0] && rpm <= w[1]) else {
        return 1.0;
    };
    let (low, high) = (*low, *high);
    if recorded != low && recorded != high {
        return 0.0;
    }
    let angle = ((rpm - low) / (high - low)) * std::f64::consts::FRAC_PI_2;
    if recorded == low {
        angle.pcos()
    } else {
        angle.psin()
    }
}

#[test]
fn from_a_seat_inside_the_vehicle_the_engine_passes_through_the_cabin() {
    let mut s = car_world(Some(sound("driver")));
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 120);
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Passenger", "vehicle": "Car"}),
    );
    ticks(&mut s, 120);
    // The passenger, far from the engine as the ear is measured (the parameter says where it
    // sits): inside, the engine is the cabin's: its low-pass, its volume, no distance and
    // no side.
    let read = car(state(
        &mut s,
        json!({"seated_in": "Car", "at": [40.0, 3.0, 60.0]}),
    ));
    assert_eq!(read["inside"], true, "{read}");
    assert_eq!(
        read["cabin"],
        json!({"lowpass_hz": 1200.0, "volume_db": -3.0}),
        "{read}"
    );
    assert_eq!(read["solids"], 0, "{read}");
    let low = loop_(&read, "assets/s/veh/600_off.wav");
    assert_eq!(low["level_db"], 82.0, "{low}");
    assert_eq!(low["lowpass_hz"], 1200.0, "{low}");
    assert_eq!(low["pan"], 0.0, "{low}");
    // Wherever the point given is, a listener in the seat is inside.
    let read = car(state(&mut s, json!({"seated_in": "Car"})));
    assert_eq!(read["inside"], true, "{read}");
    assert_eq!(
        loop_(&read, "assets/s/veh/600_off.wav")["lowpass_hz"],
        1200.0
    );
    // On foot: as it is outside. The host's ear is nobody's seat.
    let read = car(state(&mut s, json!({"at": [40.0, 3.0, 60.0]})));
    assert_eq!(read["inside"], false, "{read}");
    assert_eq!(read["cabin"], Value::Null);
    assert!(
        loop_(&read, "assets/s/veh/600_off.wav")["level_db"]
            .as_f64()
            .unwrap()
            < 60.0
    );
}

#[test]
fn an_engine_that_runs_from_the_first_tick_sounds_its_starter_and_each_gear_change() {
    let mut s = car_world(Some(sound("run")));
    run(&mut s, "sim.start", json!({}));
    // At the first tick: running, and the starter on its way.
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["running"], true, "{read}");
    assert_eq!(cues(&read, "starter").len(), 1, "{read}");
    assert!((cues(&read, "starter")[0]["at_s"].as_f64().unwrap() - 5.0 / 343.0).abs() < 1.0e-4);
    assert_eq!(cues(&read, "shift").len(), 0);
    ticks(&mut s, 60);
    // Nobody drives: the engine idles whole.
    let read = car(state(&mut s, json!({})));
    assert!(
        (gain(&read, "assets/s/veh/600_off.wav") - HALF).abs() < 1.0e-3,
        "{read}"
    );
    assert_eq!(cues(&read, "starter").len(), 1, "no second starter");
    // A gear change sounds once, as it begins: asked for on a manual gearbox, the way a
    // player's button does, once the engine gathers way.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "drivetrain": {"gearbox": {"mode": "manual"}}}),
    );
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    ticks(&mut s, 60);
    assert_eq!(cues(&car(state(&mut s, json!({}))), "shift").len(), 0);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 1, "clutch": 0, "gear_up": true}),
    );
    ticks(&mut s, 3);
    let read = car(state(&mut s, json!({})));
    let shifts = cues(&read, "shift");
    assert_eq!(shifts.len(), 1, "{read}");
    assert_eq!(shifts[0]["file"], "assets/s/veh/shift.wav");
    assert!(shifts[0]["level_db"].as_f64().unwrap() < 88.0, "{read}");
    ticks(&mut s, 30);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["gear"], 2, "{read}");
    assert_eq!(
        cues(&read, "shift").len(),
        1,
        "held, the button shifts no further"
    );
    // The pitch follows the speed through the gears: in second gear the engine turns slower
    // again, and the loops bracketing that speed sound on load, each at its pitch.
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    ticks(&mut s, 90);
    let read = car(state(&mut s, json!({})));
    let rpm = read["rpm"].as_f64().unwrap();
    assert!(rpm > 800.0, "{read}");
    // The loops recorded nearest below and above that speed, the last twice when it is past
    // it and once when the speed is its own (the launch speed): those still sounding, a loop
    // listed at nothing as it fades out left out.
    let recorded = [600.0, 1000.0, 2000.0, 4000.0];
    let file_of = |r: f64| format!("assets/s/veh/{}_on.wav", r as u32);
    let mut bracket = vec![
        file_of(recorded.iter().rev().copied().find(|r| *r <= rpm).unwrap()),
        file_of(recorded.iter().copied().find(|r| *r >= rpm).unwrap()),
    ];
    bracket.sort();
    bracket.dedup();
    let mut sounding: Vec<String> = engine_files(&read)
        .iter()
        .filter(|f| gain(&read, f) > 0.0)
        .map(|f| (*f).to_owned())
        .collect();
    sounding.sort();
    assert_eq!(sounding, bracket, "{read}");
    for file in engine_files(&read) {
        assert!(
            (pitch(&read, file) - rpm / recorded_rpm(file)).abs() < 3.0e-3,
            "{file}: {read}"
        );
    }
    // The simulation's stop ends it: nothing sounds and `why` says so.
    run(&mut s, "sim.stop", json!({}));
    let read = state(&mut s, json!({}));
    assert_eq!(read["vehicles"], json!([]), "{read}");
    assert!(
        read["why"]
            .as_str()
            .unwrap()
            .contains("no simulation is running"),
        "{read}"
    );
}

#[test]
fn the_state_names_what_is_wrong_and_what_cannot_sound() {
    let mut s = car_world(Some(sound("driver")));
    // While editing: nothing sounds, and the parameters are refused by name.
    let read = ask(&mut s, json!({"at": [0.0, 1.0, 0.0]}));
    assert!(read["vehicles"] == json!([]), "{read}");
    refuse(
        &mut s,
        "audio.vehicle.state",
        json!({"at": [0.0, 1.0, 0.0], "facing_deg": "north"}),
        &["`facing_deg` must be number, got the string"],
    );
    refuse(
        &mut s,
        "audio.vehicle.state",
        json!({"at": [0.0, 1.0, 0.0], "entity": 99}),
        &["no entity has the id or name \"99\""],
    );
    refuse(
        &mut s,
        "audio.vehicle.state",
        json!({"at": [0.0, 1.0, 0.0], "seated_in": "Nobody"}),
        &["`seated_in`", "Nobody"],
    );
    refuse(
        &mut s,
        "audio.vehicle.state",
        json!({"at": [1.0, 2.0]}),
        &["`at` must be [x, y, z]"],
    );
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    // A character is no vehicle with a sound block.
    let read = ask(&mut s, json!({"entity": "Driver", "at": [0.0, 1.0, 0.0]}));
    assert!(
        read["why"].as_str().unwrap().contains("no `sound` block"),
        "{read}"
    );
    // A vehicle without a drivetrain has no engine speed to sound by.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "drivetrain": null}),
    );
    ticks(&mut s, 2);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["running"], false, "{read}");
    assert!(
        read["why"]
            .as_str()
            .unwrap()
            .contains("no `drivetrain` block"),
        "{read}"
    );
    assert_eq!(read["rpm"], Value::Null);
    assert!(files(&read).is_empty(), "{read}");
    // A drivetrain again, but no seat with the role `driver`: the engine never starts.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "drivetrain": {}, "seats": []}),
    );
    ticks(&mut s, 2);
    let read = car(state(&mut s, json!({})));
    assert!(
        read["why"]
            .as_str()
            .unwrap()
            .contains("no seat of the vehicle has the role `driver`"),
        "{read}"
    );
    // Running from the first tick instead: after the starter's second it sounds whole.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "sound": {"engine": {
            "loops": [{"rpm": 800, "off_load": "assets/s/veh/800_off.wav"}], "start": "run"}}}),
    );
    ticks(&mut s, 90);
    let read = car(state(&mut s, json!({})));
    assert_eq!(read["why"], Value::Null, "{read}");
    assert_eq!(read["running"], true, "{read}");
    assert!(
        (gain(&read, "assets/s/veh/800_off.wav") - 1.0).abs() < 1.0e-3,
        "{read}"
    );
    // Without a point for the listener (the host set no ear): the share and the pitch, and
    // no level, side or filter.
    let read = car(ask(&mut s, json!({"entity": "Car"})));
    assert!(read["distance_m"].is_null(), "{read}");
    let low = loop_(&read, "assets/s/veh/800_off.wav");
    assert_eq!(low["gain"], 1.0, "{low}");
    assert_eq!(low["level_db"], Value::Null);
    assert_eq!(low["pan"], Value::Null);
    assert_eq!(low["lowpass_hz"], Value::Null);
    // Only the car, by name; a listener looking south has it, to the west, on its right (+1).
    let read = car(state(&mut s, json!({"entity": "Car", "facing_deg": 180})));
    assert_eq!(read["name"], "Car");
    assert_eq!(
        loop_(&read, "assets/s/veh/800_off.wav")["pan"],
        1.0,
        "{read}"
    );
}

/// The same drive: in, a second, full throttle for a second and a half, off for half.
fn drive(s: &mut Session) {
    run(s, "sim.start", json!({}));
    ticks(s, 120);
    run(
        s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    ticks(s, 60);
    run(s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    ticks(s, 90);
    run(s, "sim.input", json!({"entity": "Car", "throttle": 0}));
    ticks(s, 30);
}

#[test]
fn nothing_of_the_engines_is_in_any_state_hash() {
    // The same drive with and without a `sound` block: the simulation is the same, whole.
    // (The state hash itself covers the text of the document for what is at rest, the static
    // hash of `sim/src/still.rs`, so two documents differ in it by any field, a `sound` block
    // like an `enter_prompt`: what must not differ is everything the simulation steps.)
    let mut quiet = car_world(None);
    drive(&mut quiet);
    let mut loud = car_world(Some(sound("driver")));
    drive(&mut loud);
    let plain = stepped(&mut quiet);
    let sounded = stepped(&mut loud);
    assert_eq!(sounded, plain, "a `sound` block moves no simulation state");
    // Two worlds with the same block play to the same hash, and asking, as a window does
    // every tick of the drive, moves no hash: the same commands and ticks, asks in one only.
    let mut asked = car_world(Some(sound("driver")));
    let mut same = car_world(Some(sound("driver")));
    for s in [&mut asked, &mut same] {
        run(s, "sim.start", json!({}));
    }
    let before = asked.live().unwrap().state_hash();
    assert_eq!(same.live().unwrap().state_hash(), before);
    for at in [[5.0, 1.65, 20.0], [0.0, 1.0, 20.0], [-30.0, 2.0, 44.0]] {
        ticks(&mut asked, 30);
        ticks(&mut same, 30);
        let read = state(&mut asked, json!({"at": at, "facing_deg": 45}));
        let car = car(read.clone());
        assert!(car["loops"].is_array(), "{read}");
        assert_eq!(
            asked.live().unwrap().state_hash(),
            same.live().unwrap().state_hash(),
            "a query moves no hash"
        );
    }
    for s in [&mut asked, &mut same] {
        run(
            s,
            "vehicle.enter",
            json!({"entity": "Driver", "vehicle": "Car"}),
        );
        ticks(s, 60);
        run(s, "sim.input", json!({"entity": "Car", "throttle": 1}));
        ticks(s, 30);
    }
    let read = car(state(&mut asked, json!({})));
    assert!(!engine_files(&read).is_empty(), "{read}");
    assert!((squares(&read) - 1.0).abs() < 1.0e-3, "{read}");
    assert_eq!(
        asked.live().unwrap().state_hash(),
        same.live().unwrap().state_hash()
    );
}

/// Everything `sim.state` tells, without the hash, the tick and the time it was asked.
fn stepped(s: &mut Session) -> Value {
    let mut read = run(s, "sim.state", json!({}));
    for key in ["hash", "tick", "time_s", "work"] {
        read.as_object_mut().unwrap().remove(key);
    }
    read
}

/// The loudest engine loop's level at the ear.
fn loudest(car: &Value) -> f64 {
    car["loops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["kind"] == "engine")
        .filter_map(|l| l["level_db"].as_f64())
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn a_world_in_which_nothing_changes_measures_no_way_of_an_engine_again() {
    // A window asks every frame, and every loop, the tyres and every one-shot of a vehicle
    // take the same line through the world to the ear: it is measured once, and not again
    // while the world and the ear are the same (AGENTS.md rule 18: the lines are counted).
    let mut s = car_world(Some(sound("run")));
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    let before = gamecraft_sim::sound::ways_measured();
    let first = state(&mut s, json!({}));
    let measured = gamecraft_sim::sound::ways_measured() - before;
    assert!(
        (1..=2).contains(&measured),
        "the first ask measures the engine's way and the wheels', each once: {measured}"
    );
    assert!(loudest(&car(first.clone())) > 40.0, "{first}");
    let before = gamecraft_sim::sound::ways_measured();
    for _ in 0..10 {
        assert_eq!(state(&mut s, json!({})), first);
    }
    assert_eq!(
        gamecraft_sim::sound::ways_measured() - before,
        0,
        "ten more asks of a world that did not change measure no way"
    );
    // Another ear is another way.
    state(&mut s, json!({"at": [-30.0, 2.0, 44.0]}));
    assert!(gamecraft_sim::sound::ways_measured() > before);
}

/// `audio.vehicle.state` as it is answered with what is kept, which must be what it is
/// answered with every way measured anew.
fn kept_and_anew(s: &mut Session, params: Value) -> Value {
    let kept = ask(s, params.clone());
    s.forget_sound_ways();
    let anew = ask(s, params.clone());
    assert_eq!(kept, anew, "what is kept is what is measured: {params}");
    kept
}

#[test]
fn the_ways_kept_answer_as_ways_measured_anew_after_every_kind_of_change() {
    let mut s = car_world(Some(sound("driver")));
    let ear = json!({"at": [5.0, 1.65, 20.0]});
    // Nothing plays: nothing sounds, kept or not.
    kept_and_anew(&mut s, ear.clone());
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    kept_and_anew(&mut s, ear.clone());
    // The machine starts: a driver takes the seat, the starter is on its way, the loops rise.
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    ticks(&mut s, 1);
    let started = car(kept_and_anew(&mut s, ear.clone()));
    assert_eq!(started["running"], true, "{started}");
    assert_eq!(cues(&started, "starter").len(), 1, "{started}");
    ticks(&mut s, 120);
    let open = loudest(&car(kept_and_anew(&mut s, ear.clone())));
    assert!(open > 40.0, "the engine is heard 5 m away: {open}");
    // A wall comes between the engine and the ear while the world plays: what was kept of
    // the way is not the way any more, and the engine is a solid quieter.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "position": [2.5, 0.0, 20.0], "components": [
            {"type": "shape", "kind": "box", "size": [0.3, 4.0, 8.0]}]}),
    );
    let walled = loudest(&car(kept_and_anew(&mut s, ear.clone())));
    assert!(
        (open - walled - 6.0).abs() < 0.2,
        "a wall in the way takes a solid's 6 dB: {open} to {walled}"
    );
    // The wall moves out of the way, in the same tick as nothing else.
    run(
        &mut s,
        "entity.set",
        json!({"id": "Wall", "position": [2.5, 0.0, 60.0]}),
    );
    let moved = loudest(&car(kept_and_anew(&mut s, ear.clone())));
    assert!((moved - open).abs() < 0.2, "{open} to {moved}");
    // Back in the way and a tick on, then gone.
    run(
        &mut s,
        "entity.set",
        json!({"id": "Wall", "position": [2.5, 0.0, 20.0]}),
    );
    ticks(&mut s, 1);
    let back = loudest(&car(kept_and_anew(&mut s, ear.clone())));
    assert!((open - back - 6.0).abs() < 0.2, "{open} to {back}");
    run(&mut s, "entity.remove", json!({"id": "Wall"}));
    let gone = loudest(&car(kept_and_anew(&mut s, ear.clone())));
    assert!((gone - open).abs() < 0.2, "{open} to {gone}");
    // The listener moves, and sits in the car.
    kept_and_anew(&mut s, json!({"at": [-30.0, 2.0, 44.0], "facing_deg": 45}));
    kept_and_anew(&mut s, json!({"at": [-0.4, 1.2, 19.5], "seated_in": "Car"}));
    kept_and_anew(&mut s, ear.clone());
    // The machine works and stops: the throttle, then the driver leaves.
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    for _ in 0..6 {
        ticks(&mut s, 10);
        kept_and_anew(&mut s, ear.clone());
    }
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 0}));
    run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    ticks(&mut s, 1);
    let stopped = car(kept_and_anew(&mut s, ear.clone()));
    assert_eq!(stopped["running"], false, "{stopped}");
    assert_eq!(cues(&stopped, "shutdown").len(), 1, "{stopped}");
    // A save, a wall in the way after it, and the load of the save: the world of the save.
    let save = run(&mut s, "sim.save", json!({}));
    let at_save = kept_and_anew(&mut s, ear.clone());
    run(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "position": [2.5, 0.0, 20.0], "components": [
            {"type": "shape", "kind": "box", "size": [0.3, 4.0, 8.0]}]}),
    );
    ticks(&mut s, 5);
    kept_and_anew(&mut s, ear.clone());
    run(&mut s, "sim.load", json!({"save": save}));
    let loaded = kept_and_anew(&mut s, ear.clone());
    assert_eq!(
        loudest(&car(loaded)),
        loudest(&car(at_save)),
        "the loaded world is as loud at the ear as it was when it was saved: no wall"
    );
    // The run ends and a new one starts.
    run(&mut s, "sim.stop", json!({}));
    let quiet = kept_and_anew(&mut s, ear.clone());
    assert!(quiet["why"].is_string(), "{quiet}");
    run(&mut s, "sim.start", json!({}));
    kept_and_anew(&mut s, ear.clone());
    ticks(&mut s, 30);
    kept_and_anew(&mut s, ear.clone());
    // The machine is removed while the world plays.
    run(&mut s, "entity.remove", json!({"id": "Car"}));
    let none = kept_and_anew(&mut s, ear.clone());
    assert_eq!(none["vehicles"], json!([]), "{none}");
    ticks(&mut s, 1);
    kept_and_anew(&mut s, ear);
}

#[test]
fn the_solids_of_a_vehicle_s_way_are_counted_wall_by_wall_and_cost_no_line_at_rest() {
    // `solids` is what stands between the vehicle and the ear, whether its sound is heard
    // there or not: none, one wall, two walls. What is heard is 6 dB less per wall, as it
    // was.
    let mut s = car_world(Some(sound("run")));
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    let open = car(state(&mut s, json!({})));
    assert_eq!(open["solids"], 0, "{open}");
    let wall = |s: &mut Session, name: &str, x: f64| {
        run(
            s,
            "entity.add",
            json!({"name": name, "position": [x, 0.0, 20.0], "components": [
                {"type": "shape", "kind": "box", "size": [0.3, 4.0, 8.0]}]}),
        );
    };
    wall(&mut s, "Wall", 2.5);
    let one = car(state(&mut s, json!({})));
    assert_eq!(one["solids"], 1, "{one}");
    assert!((loudest(&open) - loudest(&one) - 6.0).abs() < 0.2, "{one}");
    wall(&mut s, "Second wall", 3.5);
    let two = car(state(&mut s, json!({})));
    assert_eq!(two["solids"], 2, "{two}");
    assert!((loudest(&open) - loudest(&two) - 12.0).abs() < 0.2, "{two}");
    // Far enough for nothing to be heard, the walls are still counted.
    let far = car(state(&mut s, json!({"at": [900.0, 1.65, 20.0]})));
    assert_eq!(far["solids"], 2, "{far}");
    assert!(loudest(&far) <= 40.0, "{far}");
    // From a seat inside there is no way at all.
    let inside = car(state(
        &mut s,
        json!({"at": [-0.4, 1.2, 19.5], "seated_in": "Car"}),
    ));
    assert_eq!(inside["solids"], 0, "{inside}");
    // The count is one of the ways that are kept: asked again of a world at rest, no line.
    let asked = state(&mut s, json!({}));
    let before = gamecraft_sim::sound::ways_measured();
    for _ in 0..10 {
        assert_eq!(state(&mut s, json!({})), asked);
    }
    assert_eq!(gamecraft_sim::sound::ways_measured(), before);
}

#[test]
fn a_window_s_mix_casts_no_line_to_a_car_out_of_earshot_in_a_world_that_moves() {
    // The window asks what to mix every frame, and in a world that moves every frame is a
    // change: the count of the solids, which only a command tells, would cast a line to
    // every machine however far. The mix does not ask it.
    let mut s = car_world(Some(sound("run")));
    for (name, x) in [("Wall", 2.5), ("Second wall", 3.5)] {
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "position": [x, 0.0, 20.0], "components": [
                {"type": "shape", "kind": "box", "size": [0.3, 4.0, 8.0]}]}),
        );
    }
    // Something that moves: a crate that falls from high up.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Falling", "position": [40.0, 300.0, 40.0], "components": [
            {"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0]},
            {"type": "body", "mass_kg": 50}]}),
    );
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    let far = gamecraft_engine::VehicleListener {
        at: Some([900.0, 1.65, 20.0]),
        facing_deg: 0.0,
        seated_in: None,
    };
    let before = gamecraft_sim::sound::ways_measured();
    let mut height = f64::INFINITY;
    for _ in 0..10 {
        ticks(&mut s, 1);
        let [vehicles, _, _] = s.sounds_to_mix(far);
        let read = car(vehicles);
        assert_eq!(read["solids"], Value::Null, "{read}");
        assert!(loudest(&read) <= 40.0, "out of earshot: {read}");
        let now = run(&mut s, "entity.get", json!({"id": "Falling"}))["position"][1]
            .as_f64()
            .unwrap();
        assert!(now < height, "the crate falls: the world moves");
        height = now;
    }
    assert_eq!(
        gamecraft_sim::sound::ways_measured() - before,
        0,
        "ten frames of the window's question cast no line to what is not heard"
    );
    // The command still tells what stands in the way, and the mix of a near ear is the
    // command's answer but for that count.
    let told = car(state(&mut s, json!({"at": [900.0, 1.65, 20.0]})));
    assert_eq!(told["solids"], 2, "{told}");
    let near = gamecraft_engine::VehicleListener {
        at: Some([5.0, 1.65, 20.0]),
        facing_deg: 0.0,
        seated_in: None,
    };
    let mut command = car(state(&mut s, json!({})));
    assert_eq!(command["solids"], 2, "{command}");
    command["solids"] = Value::Null;
    let [vehicles, _, _] = s.sounds_to_mix(near);
    assert_eq!(car(vehicles), command);
}
