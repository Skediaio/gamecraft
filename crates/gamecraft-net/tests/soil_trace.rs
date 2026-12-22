//! Traces of the dig on one session, for whoever tunes the script: printed, never asserted.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod digger;

use std::collections::BTreeMap;

use gamecraft_engine::Session;
use gamecraft_net::session::record;
use serde_json::{Value, json};

fn number(value: &Value, field: &str) -> f64 {
    value.get(field).and_then(Value::as_f64).unwrap_or(0.0)
}

/// The joints, the bucket and the layer every fifteen frames of the dig.
#[test]
#[ignore = "a trace, printed for whoever tunes the script"]
fn trace() {
    let world = digger::world().unwrap();
    let machine = digger::machine(&Session::new(world.clone())).unwrap();
    let mut session = digger::playing(&world).unwrap();
    let driver = digger::find(&session, "Driver").unwrap();
    for frame in 1..=digger::START + 1600 {
        if let Some(mut input) = digger::record_at(frame.saturating_sub(digger::START + 1)) {
            input["entity"] = json!(driver.0);
            session.run("sim.input", &input).unwrap();
        }
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
        if frame % 15 != 0 || frame < digger::START + 330 {
            continue;
        }
        let mut parts = Vec::new();
        for part in [machine.stick, machine.boom, machine.bucket] {
            let read = session
                .run("joint.inspect", &json!({"entity": part}))
                .unwrap();
            parts.push(format!(
                "{:.1}/{:.1}",
                number(&read["actuator"], "position_deg"),
                number(&read["actuator"], "target_deg")
            ));
        }
        let read = digger::tool(&mut session, machine.bucket).unwrap();
        let inspect = session.run("soil.inspect", &json!({})).unwrap();
        let under = digger::soil_at(&mut session, 4.6, 0.0).unwrap();
        eprintln!(
            "frame {:4}: stick {} boom {} bucket {} | load {:.3} depth {:.3} held {} stalled \
             {} cut {:.2} | at (4.6,0) cut {:.2} fill {:.2} | layer cut {:.2} fill {:.2}",
            frame - digger::START,
            parts[0],
            parts[1],
            parts[2],
            number(&read, "load_m3"),
            number(&read, "depth_m"),
            read["held"],
            read["stalled"],
            number(&read, "cut_m3"),
            number(&under, "cut_m"),
            number(&under, "fill_m"),
            number(&inspect, "cut_m3"),
            number(&inspect, "fill_m3"),
        );
    }
    for sample in session
        .current_world()
        .soil
        .iter()
        .flat_map(|layer| layer.iter())
    {
        if sample.fill_m > 0.02 {
            let [x, z] = session
                .current_world()
                .soil_sample_at(sample.at)
                .unwrap_or([0.0, 0.0]);
            eprintln!(
                "  soil at [{x:.2}, {z:.2}]: cut {:.2} fill {:.2}",
                sample.cut_m, sample.fill_m
            );
        }
    }
}

/// What changes in the records of the entities while the dig runs, at the server's cadence:
/// what the server sends again.
#[test]
#[ignore = "a trace, printed for whoever tunes the script"]
fn trace_records() {
    let world = digger::world().unwrap();
    let mut session = digger::playing(&world).unwrap();
    let driver = digger::find(&session, "Driver").unwrap();
    let record_of = |session: &Session| -> BTreeMap<String, String> {
        session
            .current_world()
            .entities()
            .map(|entity| {
                let record = record(entity);
                (
                    entity.name.clone(),
                    serde_json::to_string(&record).unwrap_or_default(),
                )
            })
            .collect()
    };
    let mut last = record_of(&session);
    let mut changes: BTreeMap<String, u64> = BTreeMap::new();
    let mut first_diffs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for frame in 1..=digger::START + 1600 {
        if let Some(mut input) = digger::record_at(frame.saturating_sub(digger::START + 1)) {
            input["entity"] = json!(driver.0);
            session.run("sim.input", &input).unwrap();
        }
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
        if !frame.is_multiple_of(3) {
            continue;
        }
        let now = record_of(&session);
        for (name, record) in &now {
            if let Some(was) = last.get(name)
                && was != record
            {
                *changes.entry(name.clone()).or_default() += 1;
                let diffs = first_diffs.entry(name.clone()).or_default();
                if diffs.len() < 2 {
                    diffs.push(format!("{was}\n   now {record}"));
                }
            }
        }
        last = now;
    }
    for (name, count) in &changes {
        eprintln!("record of {name} changed {count} times");
        for diff in &first_diffs[name] {
            eprintln!("   was {diff}");
        }
    }
}
