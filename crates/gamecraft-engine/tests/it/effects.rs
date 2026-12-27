//! Effects through a session (`docs/design/effects.md`): a standing `effect` component starts
//! with the simulation and follows its entity; commands emit and burst, and the caps cut or
//! refuse; a hit raises what its material says, a wheel rolling on soft ground dust; nothing
//! of it is in the state hash, and a journal replays the commands.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::{Session, effects::document_effects};
use gamecraft_math::Portable;
use gamecraft_world::{Component, Effect, Material, Terrain, TerrainSource, World};
use serde_json::{Value, json};

fn material(effect: Option<Effect>, hard: bool) -> Material {
    Material {
        effect,
        resistance_mpa: 270.0,
        hard,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 300.0,
        density_kg_m3: None,
        spall: None,
        wear: None,
    }
}

fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.materials.insert("drywall".into(), material(None, false));
    w.materials.insert("steel".into(), material(None, true));
    w.materials.insert(
        "tinder".into(),
        material(
            Some(Effect::new("sparks").with(&Effect {
                count: Some(60),
                ..Effect::default()
            })),
            false,
        ),
    );
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn refused(s: &mut Session, command: &str, params: Value, part: &str) -> String {
    let e = s
        .run(command, &params)
        .err()
        .unwrap_or_else(|| panic!("{command} {params} was accepted"))
        .to_string();
    assert!(e.starts_with(&format!("{command}: ")), "{e}");
    assert!(e.contains(part), "{command}: {e}");
    e
}

fn run_query(s: &mut Session, params: Value) -> Value {
    s.run("query.particles", &params)
        .unwrap_or_else(|e| panic!("query.particles {params}: {e}"))
}

fn fire(s: &mut Session) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "character"}, {"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "diameter_mm": 5.7, "penetrator": 0.6}]}),
    )["id"]
    .as_u64()
    .unwrap()
}

#[test]
fn a_standing_effect_starts_with_the_simulation_and_follows_its_entity() {
    let mut w = range();
    w.add_entity(gamecraft_world::EntityDraft {
        name: "Fire".into(),
        position: [1.0, 0.0, 2.0],
        components: vec![Component::Effect(Effect::new("smoke").with(&Effect {
            per_s: Some(6.0),
            ..Effect::default()
        }))],
        ..gamecraft_world::EntityDraft::default()
    })
    .unwrap();
    let mut s = Session::new(w.clone());
    // Not playing: the document has its emitter for a host, warm, under an id of its own.
    let runs = document_effects(&w, 100.0);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].start_s, 92.0);
    assert_eq!(runs[0].origins[0].at_s, 92.0);
    assert_eq!(runs[0].origins[0].position, [1.0, 0.0, 2.0]);
    assert_ne!(
        runs[0].id & (1 << 63),
        0,
        "a document run's id is above every run's"
    );
    assert!(s.effect_runs().is_empty(), "nothing plays");

    run(&mut s, "sim.start", json!({}));
    let runs = s.effect_runs();
    assert_eq!(runs.len(), 1, "the fire starts at tick 0");
    assert_eq!(runs[0].start_s, 0.0);
    assert_eq!(runs[0].origins.len(), 1);
    let q = runs_of(&mut s);
    assert_eq!(q[0]["source"], "standing");
    assert_eq!(q[0]["entity"], 1);
    assert_eq!(q[0]["emitting"], true);
    assert_eq!(
        q[0]["emitter"]["emission"],
        json!({"kind": "rate", "params": {"per_s": 6.0}})
    );

    // Standing still: one origin. The cart the fire stands on moves: the run follows it, and
    // keeps where it was.
    run(&mut s, "sim.step", json!({"ticks": 10}));
    assert_eq!(s.effect_runs()[0].origins.len(), 1);
    run(
        &mut s,
        "entity.set",
        json!({"id": "Fire", "position": [5.0, 0.0, 2.0]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 10}));
    let runs = s.effect_runs();
    assert_eq!(runs[0].origins.len(), 2, "{runs:?}");
    assert_eq!(
        runs[0].origins[0],
        gamecraft_engine::effects::EffectOrigin {
            at_s: 0.0,
            position: [1.0, 0.0, 2.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
    );
    assert_eq!(runs[0].origins[1].at_s, 11.0 / 60.0);
    assert_eq!(runs[0].origins[1].position, [5.0, 0.0, 2.0]);

    // A stop of the commands' runs leaves it; taking the component off stops it.
    let stopped = run(&mut s, "effect.stop", json!({}));
    assert_eq!(stopped["stopped"], 0);
    assert_eq!(runs_of(&mut s)[0]["emitting"], true);
    run(
        &mut s,
        "entity.remove_component",
        json!({"id": "Fire", "type": "effect"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let q = runs_of(&mut s);
    assert_eq!(q[0]["emitting"], false);
    assert_eq!(q[0]["stop_s"], json!(21.0 / 60.0));
    // Its smoke lives out its lifetime, then the run is gone.
    run(&mut s, "sim.step", json!({"seconds": 7}));
    assert!(runs_of(&mut s).is_empty());
    // Stopping the simulation forgets everything.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Fire2", "position": [0, 0, 0], "components": [
            {"type": "effect", "preset": "smoke"}]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(runs_of(&mut s).len(), 1);
    run(&mut s, "sim.stop", json!({}));
    assert!(s.effect_runs().is_empty());
}

fn runs_of(s: &mut Session) -> Vec<Value> {
    let v = run_query(s, json!({}));
    v["runs"].as_array().unwrap().clone()
}

/// Steps one tick at a time until an answer carries an event of this `kind` (at most `max`
/// ticks): a run a hit raised is over in under a second, so it is asked for right after.
#[test]
fn effect_clear_with_no_id_starts_the_standing_emitters_again_the_next_tick() {
    let mut s = Session::new(range());
    run(
        &mut s,
        "entity.add",
        json!({"name": "Fire", "position": [0, 0, 0], "components": [
            {"type": "effect", "preset": "smoke"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(runs_of(&mut s).len(), 1);
    run(&mut s, "effect.clear", json!({}));
    assert!(runs_of(&mut s).is_empty());
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let runs = runs_of(&mut s);
    assert!(
        runs.iter().any(|r| r["source"] == "standing"),
        "the standing smoke starts again: {runs:?}"
    );
    // One run of it, not one more per tick.
    run(&mut s, "sim.step", json!({"ticks": 5}));
    let standing = runs_of(&mut s)
        .into_iter()
        .filter(|r| r["source"] == "standing")
        .count();
    assert_eq!(standing, 1);
}

fn step_until(s: &mut Session, kind: &str, max: u32) -> Option<Value> {
    for _ in 0..max {
        let answer = run(s, "sim.step", json!({"ticks": 1}));
        if let Some(e) = answer["events"]
            .as_array()
            .and_then(|events| events.iter().find(|e| e["event"] == kind))
        {
            return Some(e.clone());
        }
    }
    None
}

#[test]
fn commands_emit_and_burst_and_the_caps_cut_or_refuse() {
    let mut s = Session::new(range());
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke"}, "at": [0, 0, 0]}),
        "no simulation is running",
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Lamp", "position": [2, 0, 0], "components": [{"type": "shape", "kind": "box", "size": [0.3, 1, 0.3]}]}),
    );
    run(&mut s, "sim.start", json!({}));
    let burst = run(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "sparks", "count": 24}, "at": [1, 1, 1]}),
    );
    assert_eq!(burst["id"], 1);
    assert_eq!(burst["emission"], json!({"count": 24}));
    assert_eq!(burst["particles"], 24);
    assert_eq!(burst["start_s"], 0.0);
    let emit = run(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 6, "offset_m": [0, 1, 0]},
               "entity": "Lamp", "duration_s": 2}),
    );
    assert_eq!(emit["id"], 2);
    assert_eq!(emit["emission"], json!({"per_s": 6.0}));
    assert_eq!(
        emit["particles"], 36,
        "6 a second for the longest life of 6 s"
    );
    let one = run_query(&mut s, json!({"id": 2}));
    assert_eq!(one["run"]["id"], 2);
    assert_eq!(one["run"]["emitting"], true);
    assert_eq!(one["run"]["stop_s"], json!(2.0), "known from its duration");
    assert_eq!(run_query(&mut s, json!({"id": 99}))["run"], Value::Null);
    // After the duration it stopped letting out; the burst is over.
    run(&mut s, "sim.step", json!({"seconds": 2.5}));
    let one = run_query(&mut s, json!({"id": 2}));
    assert_eq!(one["run"]["emitting"], false);
    assert_eq!(
        one["run"].get("stop_s"),
        Some(&json!(2.0)),
        "known from its duration"
    );
    assert_eq!(one["run"]["over"], false, "its smoke lives on until 8 s");
    assert_eq!(one["run"]["source"], "command");
    let all = run_query(&mut s, json!({}));
    assert_eq!(all["runs"].as_array().unwrap().len(), 1, "{all}");
    assert_eq!(
        all["capacity"],
        json!({"per_run": 4096, "total": 16384, "runs": 64})
    );
    assert_eq!(all["playing"], true);
    // Stopping a burst is nothing; stopping by id, and clearing.
    assert_eq!(
        run(&mut s, "effect.stop", json!({"id": 1}))["stopped"],
        json!([])
    );
    assert_eq!(
        run(&mut s, "effect.stop", json!({}))["stopped"],
        0,
        "run 2 already stopped"
    );
    assert_eq!(run(&mut s, "effect.clear", json!({"id": 2}))["cleared"], 1);
    assert_eq!(run_query(&mut s, json!({}))["particles"], 0);

    // The caps: 16384 particles over all, 4096 in a run.
    for i in 0..4 {
        let v = run(
            &mut s,
            "effect.burst",
            json!({"emitter": {"preset": "dust", "count": 4000}, "at": [i, 0, 0]}),
        );
        assert_eq!(v["particles"], 4000);
    }
    let cut = run(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "dust", "count": 1000}, "at": [9, 0, 0]}),
    );
    assert_eq!(cut["particles"], 384);
    assert!(
        cut["capped"]
            .as_str()
            .unwrap()
            .contains("`count` 1000 cut to 384"),
        "{cut}"
    );
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "dust", "count": 20}, "at": [9, 0, 0]}),
        "no room for another effect",
    );
    let rate = run(&mut s, "effect.clear", json!({}));
    assert_eq!(rate["cleared"], 5);
    let rate = run(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 1000}, "at": [0, 0, 0]}),
    );
    assert_eq!(rate["particles"], 4096, "cut to what a run may hold");
    assert!(
        rate["capped"]
            .as_str()
            .unwrap()
            .contains("`per_s` 1000 cut to 682.6"),
        "{rate}"
    );
    assert_eq!(
        run_query(&mut s, json!({}))["dropped"],
        1,
        "the burst that had no room was refused"
    );

    // Bad parameters name what is wrong.
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "fire"}, "at": [0, 0, 0]}),
        "`emitter.preset` is \"fire\"",
    );
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "none"}, "at": [0, 0, 0]}),
        "`emitter.preset` is \"none\"; an emitter is needed",
    );
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "dust"}, "at": [0, 0, 0]}),
        "give `per_s`",
    );
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 6}}),
        "missing `entity`",
    );
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "smoke", "count": 5, "per_s": 3}, "at": [0, 0, 0]}),
        "not both",
    );
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 6}, "at": [0, 0, 0], "entity": 1}),
        "not both",
    );
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 6}, "at": [0, 0, 0], "duration_s": 0}),
        "`duration_s` is 0",
    );
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "sparks", "count": 0}, "at": [0, 0, 0]}),
        "emitter.count",
    );
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 6}, "entity": "Nobody"}),
        "`entity`: no entity",
    );
    // A burst of a rate preset is a burst of the default count; a burst asked with a rate is
    // refused.
    let v = run(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "smoke"}, "at": [0, 0, 0]}),
    );
    assert_eq!(v["emission"], json!({"count": 64}));
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "smoke", "per_s": 6}, "at": [0, 0, 0]}),
        "a burst takes `count`",
    );
    // A preset as a picture draws it.
    let p = run_query(&mut s, json!({"preset": "dust"}));
    assert_eq!(p["preset"], "dust");
    assert_eq!(
        p["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 320}})
    );
}

#[test]
fn a_hit_raises_what_its_material_says_or_its_hardness_does() {
    let mut s = Session::new(range());
    let gun = fire(&mut s);
    for (name, x, mat) in [
        ("Dry", -3.0, "drywall"),
        ("Steel", 3.0, "steel"),
        ("Tinder", 9.0, "tinder"),
    ] {
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "position": [x, 0, -10.006], "components": [
                {"type": "shape", "kind": "box", "size": [4.0, 3.0, 0.012]},
                {"type": "material", "material": mat}]}),
        );
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Target", "position": [0, 0, -20], "components": [
            {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    assert!(runs_of(&mut s).is_empty());
    let count = |r: &Value| {
        r["emitter"]["emission"]["params"]["count"]
            .as_u64()
            .unwrap()
    };
    let impacts_of = |s: &mut Session| -> Vec<Value> {
        runs_of(s)
            .into_iter()
            .filter(|r| r["source"] == "impact")
            .collect()
    };
    // A round that goes through a wall raises a burst where it goes in and one where it comes
    // out, of what the wall's material says: dust where it is not hard, sparks where it is,
    // and what a material's `effect` says over that.
    for (x, expected) in [(-3.0, 36), (3.0, 24), (9.0, 60)] {
        run(
            &mut s,
            "entity.set",
            json!({"id": gun, "position": [x, 0, 0]}),
        );
        run(&mut s, "sim.step", json!({"ticks": 2}));
        // A degree up: more than the wall turns the round and gravity takes, so it leaves the
        // terrain without a burst on the ground behind the wall, whatever its draw.
        run(&mut s, "sim.fire", json!({"entity": gun, "pitch_deg": 1}));
        run(&mut s, "sim.step", json!({"ticks": 45}));
        let impacts = impacts_of(&mut s);
        let counts: Vec<u64> = impacts.iter().map(count).collect();
        assert_eq!(
            counts,
            vec![expected, expected],
            "in and out of the wall at {x}"
        );
        assert!(
            impacts.iter().all(|r| r.get("entity").is_none()),
            "a hit is at a place, not an entity"
        );
        let (entry, exit) = (&impacts[0], &impacts[1]);
        assert!(
            (entry["start_s"].as_f64().unwrap() - exit["start_s"].as_f64().unwrap()).abs() < 1e-9
        );
        assert!(entry["start_s"].as_f64().unwrap() > 0.0);
        let e = &entry["emitter"];
        if expected == 36 {
            // The dust of a hit is a low cloud, lit.
            assert_eq!(e["lit"], true);
            assert!(e["speed_mps"][1].as_f64().unwrap() < 3.5, "{e}");
        } else {
            // Sparks are shown as they are, and fly.
            assert_eq!(e["blend"], "additive");
            assert!(e["speed_mps"][1].as_f64().unwrap() >= 6.0, "{e}");
        }
    }
    // Where the rounds went in and came out: the frames' up is the surface's normal there
    // (the near side faces the gun, +Z; the far side -Z), through the view a host steps.
    let runs = s.effect_runs();
    let rotations: Vec<[f64; 4]> = runs.iter().map(|r| r.origins[0].rotation).collect();
    let up_of = |q: [f64; 4]| {
        use gamecraft_math::{DQuat, DVec3};
        (DQuat::from_array(q) * DVec3::Y).to_array()
    };
    let near = |a: [f64; 4], b: [f64; 3]| {
        let up = up_of(a);
        up.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    };
    assert!(near(rotations[0], [0.0, 0.0, 1.0]), "{:?}", rotations[0]);
    assert!(near(rotations[1], [0.0, 0.0, -1.0]), "{:?}", rotations[1]);

    // A hit on a character raises its own small burst (until 2026-12-25 the engine raised none
    // and the window drew a glowing ball of its own there).
    run(
        &mut s,
        "entity.set",
        json!({"id": gun, "position": [0, 0, 0]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(
        answer["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "hit" && e["zone"].is_string()),
        "the character was hit: {answer}"
    );
    // (The bursts of the walls lived out by now, and so did this short one.)
    assert!(impacts_of(&mut s).is_empty(), "it lives half a second");
    // A hit on the ground: dust of the default, with the ground facing up.
    run(
        &mut s,
        "entity.set",
        json!({"id": gun, "position": [0, 1, 0]}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": gun, "pitch_deg": -45}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let after = impacts_of(&mut s);
    assert_eq!(after.len(), 1, "one more burst: {after:?}");
    assert_eq!(count(&after[0]), 36);
    let runs = s.effect_runs();
    assert!(near(runs[0].origins[0].rotation, [0.0, 1.0, 0.0]));
}

/// What a round raises on a character: one small dark burst where it went in, of the `dust`
/// preset as the world has it; what the material the character is made of says over that,
/// `none` included; sparks on a hard plate it wears. On a zone of a vehicle it raises what
/// it raises on anything that is nobody's body.
#[test]
fn a_hit_on_a_body_raises_one_small_dark_burst_and_its_material_says_otherwise() {
    let struck = |more: Vec<Value>, dust: Option<Effect>| -> Vec<Value> {
        let mut w = range();
        w.materials
            .insert("quiet".into(), material(Some(Effect::new("none")), false));
        if let Some(over) = dust {
            w.set_effect_presets(vec![preset_of("dust", "my-pack", "dust", over)]);
        }
        let mut s = Session::new(w);
        let gun = fire(&mut s);
        let mut components = vec![
            json!({"type": "character"}),
            json!({"type": "health", "max": 1000000, "current": 1000000}),
        ];
        components.extend(more);
        run(
            &mut s,
            "entity.add",
            json!({"name": "Man", "position": [0, 0, -20], "components": components}),
        );
        run(&mut s, "sim.start", json!({}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        run(&mut s, "sim.step", json!({"ticks": 6}));
        runs_of(&mut s)
            .into_iter()
            .filter(|r| r["source"] == "impact")
            .collect()
    };
    let zones = json!({"type": "hit_zones"});
    for (more, what) in [(vec![], "no zones"), (vec![zones.clone()], "zones")] {
        let bursts = struck(more, None);
        assert_eq!(bursts.len(), 1, "{what}: one round, one burst: {bursts:?}");
        let e = &bursts[0]["emitter"];
        assert!(
            e["emission"]["params"]["count"].as_u64().unwrap() <= 16,
            "{e}"
        );
        assert!(e["size_m"][1].as_f64().unwrap() <= 0.25, "small: {e}");
        for key in e["color"].as_array().unwrap() {
            assert!((0..3).all(|k| key[k].as_f64().unwrap() < 0.2), "dark: {e}");
        }
        // At the skin of the body, on the side of the gun.
        assert!(
            (bursts[0]["at"][2].as_f64().unwrap() + 19.7).abs() < 0.2,
            "{bursts:?}"
        );
    }
    // The character's own material.
    let made_of = |m: &str| json!({"type": "material", "material": m});
    assert!(struck(vec![made_of("quiet")], None).is_empty());
    assert!(struck(vec![zones, made_of("quiet")], None).is_empty());
    let bursts = struck(vec![made_of("tinder")], None);
    assert_eq!(bursts[0]["emitter"]["emission"]["params"]["count"], 60);
    // A pack's `dust` is what it is made of.
    let bursts = struck(
        vec![],
        Some(Effect {
            gravity: Some(-0.25),
            ..Effect::default()
        }),
    );
    assert_eq!(bursts[0]["emitter"]["gravity"], -0.25);
}

#[test]
fn a_trigger_may_start_an_effect_and_the_journal_replays_the_commands() {
    let mut s = Session::new(range());
    run(
        &mut s,
        "trigger.add",
        json!({"id": "bang", "once": false, "when": {"event": "timer", "timer": "t"},
                "do": [{"command": "effect.burst", "params": {
                    "emitter": {"preset": "sparks", "count": 5}, "at": [0, 1, 0]}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "timer.add", json!({"id": "t", "duration_s": 0.5}));
    run(&mut s, "timer.start", json!({"id": "t"}));
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let runs = runs_of(&mut s);
    assert!(runs.iter().any(|r| r["source"] == "command"), "{runs:?}");
    let journal = run(&mut s, "journal.get", json!({}));
    let commands: Vec<&str> = journal["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["command"].as_str().unwrap())
        .collect();
    assert!(
        !commands.contains(&"effect.burst"),
        "a trigger's commands are not recorded"
    );
    run(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "smoke", "per_s": 3}, "at": [0, 0, 0]}),
    );
    run(&mut s, "effect.stop", json!({"id": 2}));
    run(&mut s, "effect.clear", json!({"id": 2}));
    let journal = run(&mut s, "journal.get", json!({}));
    let commands: Vec<&str> = journal["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["command"].as_str().unwrap())
        .collect();
    assert!(
        commands.contains(&"effect.emit")
            && commands.contains(&"effect.stop")
            && commands.contains(&"effect.clear"),
        "{commands:?}"
    );
}

#[test]
fn the_state_hash_is_the_same_with_and_without_effects() {
    let hash_of = |with: bool| {
        let mut w = range();
        w.add_entity(gamecraft_world::EntityDraft {
            name: "Fire".into(),
            position: [1.0, 0.0, 2.0],
            components: vec![Component::Effect(Effect::new("smoke").with(&Effect {
                per_s: Some(6.0),
                ..Effect::default()
            }))],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
        let mut s = Session::new(w);
        let gun = fire(&mut s);
        run(&mut s, "sim.start", json!({}));
        if with {
            run(
                &mut s,
                "effect.burst",
                json!({"emitter": {"preset": "sparks", "count": 24}, "at": [1, 1, 1]}),
            );
        }
        run(&mut s, "sim.fire", json!({"entity": gun}));
        let a = run(&mut s, "sim.step", json!({"seconds": 1}));
        if with {
            run_query(&mut s, json!({}));
            let _ = s.effect_runs();
            run(
                &mut s,
                "effect.emit",
                json!({"emitter": {"preset": "dust", "per_s": 9}, "entity": gun}),
            );
        }
        let b = run(&mut s, "sim.step", json!({"seconds": 1}));
        (a["hash"].clone(), b["hash"].clone())
    };
    assert_eq!(hash_of(false), hash_of(true));
}

#[test]
fn a_wheel_rolling_on_soft_ground_raises_dust_and_stops_when_it_stops() {
    let car = |w: &mut World, x: f64| {
        w.add_entity(gamecraft_world::EntityDraft {
            name: "Car".into(),
            position: [x, 0.6, 0.0],
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Box,
                    size: [1.8, 0.8, 3.0],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Body(gamecraft_world::Body::default()),
                Component::Vehicle(gamecraft_world::Vehicle::on(vec![
                    gamecraft_world::Wheel {
                        drive: true,
                        ..gamecraft_world::Wheel::at([-0.8, 0.0, 1.3])
                    },
                    gamecraft_world::Wheel {
                        steer: true,
                        ..gamecraft_world::Wheel::at([-0.8, 0.0, -1.3])
                    },
                    gamecraft_world::Wheel {
                        drive: true,
                        ..gamecraft_world::Wheel::at([0.8, 0.0, 1.3])
                    },
                    gamecraft_world::Wheel {
                        steer: true,
                        ..gamecraft_world::Wheel::at([0.8, 0.0, -1.3])
                    },
                ])),
            ],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap()
    };
    let mut w = range();
    car(&mut w, 0.0);
    let mut s = Session::new(w);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"seconds": 1}));
    assert!(runs_of(&mut s).is_empty(), "standing still: nothing");
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    run(&mut s, "sim.step", json!({"seconds": 2}));
    let runs = runs_of(&mut s);
    let wheels: Vec<&Value> = runs.iter().filter(|r| r["source"] == "wheels").collect();
    assert!(
        !wheels.is_empty(),
        "the rolling wheels raise dust: {runs:?}"
    );
    assert!(
        wheels.iter().all(|r| r["entity"] == 1) && wheels.iter().any(|r| r["emitting"] == true),
        "{wheels:?}"
    );
    assert_eq!(
        wheels[0]["emitter"]["emission"],
        json!({"kind": "rate", "params": {"per_s": 14.0}})
    );
    assert!(
        wheels.iter().all(|r| r["particles"] == 26),
        "14 a second for 1.8 s: {wheels:?}"
    );
    // Each wheel's run is where the wheel touches the ground, and moves with it.
    let positions: Vec<[f64; 3]> = s
        .effect_runs()
        .iter()
        .filter(|r| r.origins.len() > 1)
        .map(|r| r.origins[0].position)
        .collect();
    assert!(
        positions.len() >= 2,
        "the wheels' runs moved with the car: {positions:?}"
    );
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let after: Vec<[f64; 3]> = s
        .effect_runs()
        .iter()
        .filter(|r| r.origins.len() > 1)
        .map(|r| r.origins.last().unwrap().position)
        .collect();
    assert!(
        after
            .iter()
            .zip(&positions)
            .any(|(a, b)| (a[2] - b[2]).abs() > 0.5),
        "the dust follows the car: {positions:?} -> {after:?}"
    );
    assert!(
        s.effect_runs().len() <= 8,
        "a rolling wheel keeps one run, it does not start one a tick: {:?}",
        s.effect_runs().len()
    );
    // Brake: once stopped, the dust ends.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 0, "brake": 1}),
    );
    run(&mut s, "sim.step", json!({"seconds": 3}));
    let runs = runs_of(&mut s);
    assert!(
        runs.iter()
            .all(|r| r["source"] != "wheels" || r["emitting"] == false),
        "no wheel still raising dust: {runs:?}"
    );
    // A stop of the commands' runs leaves the wheels' alone.
    assert_eq!(run(&mut s, "effect.stop", json!({}))["stopped"], 0);

    // Hard ground: no wheel dust at all.
    let mut w = range();
    if let Some(t) = w.terrain.as_mut() {
        t.material = Some("steel".into());
    }
    car(&mut w, 0.0);
    let mut s = Session::new(w);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    run(&mut s, "sim.step", json!({"seconds": 2}));
    assert!(runs_of(&mut s).is_empty(), "hard ground raises nothing");
    // A material's effect says what the wheels raise instead. The material is one of the world's
    // own, not a surface the engine knows by name: on the engine's "mud" (soft ground since
    // step 4, its rut holding the car back) this car does not get up to the speed at which a
    // wheel raises anything in two seconds.
    let mut w = range();
    if let Some(t) = w.terrain.as_mut() {
        t.material = Some("clay".into());
    }
    w.materials.insert(
        "clay".into(),
        material(
            Some(Effect::new("splash").with(&Effect {
                per_s: Some(30.0),
                ..Effect::default()
            })),
            false,
        ),
    );
    car(&mut w, 0.0);
    let mut s = Session::new(w);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    run(&mut s, "sim.step", json!({"seconds": 2}));
    let runs = runs_of(&mut s);
    let wheels: Vec<&Value> = runs.iter().filter(|r| r["source"] == "wheels").collect();
    assert!(!wheels.is_empty(), "{runs:?}");
    assert_eq!(
        wheels[0]["emitter"]["emission"],
        json!({"kind": "rate", "params": {"per_s": 30.0}})
    );
}

fn preset_of(id: &str, pack: &str, base: &str, fields: Effect) -> gamecraft_world::EffectPreset {
    gamecraft_world::EffectPreset::new(
        id,
        pack,
        Effect::new(base).with(&fields).resolve().unwrap().unwrap(),
    )
}

#[test]
fn a_pack_s_preset_is_named_as_the_engine_s_by_a_component_a_material_and_the_commands() {
    let mut w = range();
    w.set_effect_presets(vec![
        preset_of(
            "campfire",
            "my-pack",
            "smoke",
            Effect {
                per_s: Some(30.0),
                size_m: Some([0.4, 1.6]),
                ..Effect::default()
            },
        ),
        preset_of(
            "embers",
            "my-pack",
            "sparks",
            Effect {
                count: Some(20),
                color: Some(vec![[1.0, 0.1, 0.0, 1.0]]),
                ..Effect::default()
            },
        ),
        // The pack's `sparks` stands in for the engine's.
        preset_of(
            "sparks",
            "my-mod",
            "sparks",
            Effect {
                color: Some(vec![[1.0, 0.0, 1.0, 1.0]]),
                ..Effect::default()
            },
        ),
    ]);
    w.add_entity(gamecraft_world::EntityDraft {
        name: "Fire".into(),
        position: [1.0, 0.0, 2.0],
        components: vec![Component::Effect(Effect::new("campfire").with(&Effect {
            per_s: Some(12.0),
            ..Effect::default()
        }))],
        ..gamecraft_world::EntityDraft::default()
    })
    .unwrap();
    w.materials.insert(
        "tinder".into(),
        material(Some(Effect::new("embers")), false),
    );
    w.materials.insert(
        "sheet".into(),
        Material {
            ricochet_deg: 20.0,
            ..material(None, true)
        },
    );
    let mut s = Session::new(w);

    // The listing: the engine's four in their order, the mod's `sparks` in its place, then
    // the pack's own by id, each with its origin and its emitter whole.
    let listed = run(&mut s, "effect.presets", json!({}));
    let rows: Vec<(&str, &str)> = listed["presets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["origin"].as_str().unwrap()))
        .collect();
    assert_eq!(
        rows,
        [
            ("smoke", "engine"),
            ("dust", "engine"),
            ("sparks", "my-mod"),
            ("splash", "engine"),
            ("campfire", "my-pack"),
            ("embers", "my-pack"),
        ]
    );
    let embers = &listed["presets"].as_array().unwrap()[5];
    assert_eq!(
        embers["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 20}})
    );
    let one = run_query(&mut s, json!({"preset": "embers"}));
    assert_eq!(one["origin"], "my-pack");
    let steel = run_query(&mut s, json!({"preset": "sparks", "emitter": {"count": 3}}));
    assert_eq!(steel["origin"], "my-mod");
    assert_eq!(steel["emitter"]["emission"]["params"]["count"], 3);

    // The commands name a pack's preset as they name the engine's.
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "fire"}, "at": [0, 0, 0]}),
        "no simulation is running",
    );
    run(&mut s, "sim.start", json!({}));
    let standing = s.effect_runs();
    assert_eq!(standing.len(), 1, "the fire plays: {standing:?}");
    assert_eq!(
        standing[0].emitter.emission,
        gamecraft_world::Emission::Rate { per_s: 12.0 }
    );
    assert_eq!(
        standing[0].emitter.size_m,
        [0.4, 1.6],
        "campfire's fields under it"
    );
    let v = run(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "campfire"}, "at": [6, 0, -4]}),
    );
    assert_eq!(v["emission"], json!({"per_s": 30.0}));
    let v = run(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "embers", "count": 7}, "at": [6, 0.5, -4]}),
    );
    assert_eq!(v["emission"], json!({"count": 7}));
    // A burst of the pack's burst preset, as it is.
    let v = run(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "embers"}, "at": [6, 0.5, -4]}),
    );
    assert_eq!(v["emission"], json!({"count": 20}));
    // Bad parameters name the parameter, and the presets there are.
    let e = refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "fire"}, "at": [0, 0, 0]}),
        "`emitter.preset` is \"fire\"",
    );
    assert!(e.contains("campfire") && e.contains("\"sparks\""), "{e}");
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "embers", "count": 0}, "at": [0, 0, 0]}),
        "`emitter.count` is 0",
    );
    refused(
        &mut s,
        "effect.burst",
        json!({"emitter": {"preset": "embers", "count": 5, "colour": 1}, "at": [0, 0, 0]}),
        "colour",
    );
    refused(
        &mut s,
        "effect.emit",
        json!({"emitter": {"preset": "embers"}, "at": [0, 0, 0]}),
        "give `per_s`",
    );
    let e = s
        .run(
            "query.particles",
            &json!({"preset": "fire", "emitter": {"size_m": [0.001, 0.2]}}),
        )
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("query.particles: ") && e.contains("`emitter.size_m[0]` is 0.001"),
        "{e}"
    );
    let e = s
        .run("query.particles", &json!({"preset": "fire"}))
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("`emitter.preset` is \"fire\"") && e.contains("embers"),
        "{e}"
    );

    // A component added while the world plays: a pack's burst preset needs a rate, as the
    // engine's does, naming the preset; with one, it plays.
    let e = s
        .run(
            "entity.add",
            &json!({"name": "Embers", "position": [2, 0, 2], "components": [
                {"type": "effect", "preset": "embers"}]}),
        )
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("effect.per_s") && e.contains("\"embers\" is a burst of 20 particles"),
        "{e}"
    );
    let e = s
        .run(
            "entity.add",
            &json!({"name": "Embers", "position": [2, 0, 2], "components": [
                {"type": "effect", "preset": "fire"}]}),
        )
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("effect.preset is \"fire\"") && e.contains("campfire"),
        "{e}"
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Embers", "position": [2, 0, 2], "components": [
            {"type": "effect", "preset": "embers", "per_s": 4}]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let rate = s
        .effect_runs()
        .into_iter()
        .find(|r| r.emitter.emission == gamecraft_world::Emission::Rate { per_s: 4.0 })
        .expect("the emitters of the new fire");
    assert_eq!(rate.emitter.color, vec![[1.0, 0.1, 0.0, 1.0]]);

    // A hit raises what the material says, a pack's preset: tinder's `embers`; and on steel,
    // where the material names none, the engine's default sparks over the mod's `sparks`:
    // the mod wrote only the colour, so its colour wins and the engine's count and speed fill
    // what it left (2026-12-27; before, the engine's were laid over whatever a pack wrote).
    for (name, x, mat) in [("Tinder", -9.0, "tinder"), ("Steel", 9.0, "steel")] {
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "position": [x, 0, -10.006], "components": [
                {"type": "shape", "kind": "box", "size": [4.0, 3.0, 0.012]},
                {"type": "material", "material": mat}]}),
        );
    }
    let gun = fire(&mut s);
    // Colours are f32 at the GPU's boundary: the row shows them as such.
    for (x, count, color) in [
        (-9.0, 20, json!([1.0_f32, 0.1_f32, 0.0, 1.0])),
        (9.0, 24, json!([1.0, 0.0, 1.0, 1.0])),
    ] {
        run(
            &mut s,
            "entity.set",
            json!({"id": gun, "position": [x, 0, 0]}),
        );
        run(&mut s, "sim.step", json!({"ticks": 2}));
        run(&mut s, "effect.clear", json!({}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        run(&mut s, "sim.step", json!({"ticks": 45}));
        let found = runs_of(&mut s);
        let impacts: Vec<&Value> = found.iter().filter(|r| r["source"] == "impact").collect();
        assert!(
            !impacts.is_empty(),
            "the hit raises something: {:?}",
            runs_of(&mut s)
        );
        for r in impacts {
            assert_eq!(
                r["emitter"]["emission"]["params"]["count"],
                json!(count),
                "{r}"
            );
            assert_eq!(r["emitter"]["color"][0], color, "{r}");
            // The row says where it is.
            let at = r["at"].as_array().unwrap();
            assert_eq!(at.len(), 3);
        }
    }

    // The journal keeps the presets, so a replay names what the entries name.
    let journal = s.journal().expect("a journal");
    let text = journal.to_json().unwrap();
    assert!(
        text.contains("\"presets\":"),
        "the presets are written: {text}"
    );
    assert!(text.contains("\"id\":\"campfire\"") || text.contains("\"id\": \"campfire\""));
    let read = gamecraft_engine::journal::Journal::from_json(&text).unwrap();
    assert_eq!(read.presets.len(), 3);
    let replay = read.replay(None).unwrap();
    assert!(replay.divergence.is_none(), "{:?}", replay.divergence);
    let runs = replay.session.effect_runs();
    assert!(
        runs.iter().any(|r| r.emitter.size_m == [0.4, 1.6]),
        "the fire over campfire plays again: {runs:?}"
    );
}

/// Where a material names no effect, what a hit, a body, a wheel or a splash raises is one of
/// the engine's defaults over the preset as the world has it (`dust`, `sparks`, `splash`).
/// Over the engine's own preset the engine's numbers stay (until 2026-12-27 they were laid over
/// a pack's too, and a pack that named a count never got it); a pack that replaced the preset
/// decides its own: the fields it wrote win, and the engine's fill those it left as the
/// engine's own preset has them. So a pack's `dust` of 5 gives 5 under the engine's low cloud,
/// a pack's `sparks` of another speed and colour keeps the engine's 24, a pack's `splash` of 7
/// gives 7; a preset out of range never gets in, and the engine's stays.
#[test]
fn a_pack_s_dust_sparks_and_splash_decide_what_a_hit_raises_where_the_material_names_none() {
    use gamecraft_engine::effects::{Raised, impact_body, impact_dust, impact_sparks, wheel_dust};
    use gamecraft_engine::{IMPACT_DUST_COUNT, IMPACT_SPARKS_COUNT, IMPACT_SPLASH_COUNT};
    use gamecraft_world::Emission;

    // The engine's own presets: its defaults, whole.
    let plain = range();
    assert_eq!(
        (impact_dust(&plain).emission, impact_dust(&plain).size_m),
        (
            Emission::Burst {
                count: IMPACT_DUST_COUNT
            },
            [0.08, 0.4]
        )
    );

    let mut w = range();
    w.set_effect_presets(vec![
        // Out of range: it never gets in.
        preset_of(
            "dust",
            "hostile",
            "dust",
            Effect {
                count: Some(5000),
                ..Effect::default()
            },
        ),
        preset_of(
            "dust",
            "my-pack",
            "dust",
            Effect {
                count: Some(5),
                size_m: Some([0.2, 0.9]),
                ..Effect::default()
            },
        ),
        preset_of(
            "sparks",
            "my-pack",
            "sparks",
            Effect {
                speed_mps: Some([4.0, 12.0]),
                color: Some(vec![[1.0, 1.0, 0.0, 1.0]]),
                ..Effect::default()
            },
        ),
        preset_of(
            "splash",
            "my-pack",
            "splash",
            Effect {
                count: Some(7),
                ..Effect::default()
            },
        ),
    ]);
    assert_eq!(
        w.effect_preset("dust").map(|p| p.pack),
        Some("my-pack".to_owned()),
        "the hostile one is left out, the pack's stands"
    );

    // The pack's count and size; the engine's low cloud under them.
    let dust = impact_dust(&w);
    assert_eq!(dust.emission, Emission::Burst { count: 5 });
    assert_eq!(dust.size_m, [0.2, 0.9]);
    assert_eq!(dust.lifetime_s, impact_dust(&plain).lifetime_s);
    assert_eq!(dust.speed_mps, impact_dust(&plain).speed_mps);
    assert_eq!(dust.color, impact_dust(&plain).color);
    // The pack's speed and colour; the engine's count and nothing else laid over.
    let sparks = impact_sparks(&w);
    assert_eq!(
        sparks.emission,
        Emission::Burst {
            count: IMPACT_SPARKS_COUNT
        }
    );
    assert_eq!(sparks.speed_mps, [4.0, 12.0]);
    assert_eq!(sparks.color, vec![[1.0, 1.0, 0.0, 1.0]]);
    // A body's puff and a wheel's dust are the pack's `dust` too: what it wrote, and the
    // engine's smallness under it. A wheel is a rate: the pack's count is its particles a
    // second, as a material's is.
    let body = impact_body(&w);
    assert_eq!(body.emission, Emission::Burst { count: 5 });
    assert_eq!(body.size_m, [0.2, 0.9]);
    assert_eq!(body.lifetime_s, impact_body(&plain).lifetime_s);
    let wheels = wheel_dust(&w);
    assert_eq!(wheels.emission, Emission::Rate { per_s: 5.0 });
    assert_eq!(wheels.size_m, [0.2, 0.9]);
    assert_eq!(wheels.lifetime_s, wheel_dust(&plain).lifetime_s);
    assert_eq!(
        wheel_dust(&plain).emission,
        Emission::Rate {
            per_s: gamecraft_engine::WHEEL_DUST_PER_S
        }
    );
    // The pack's splash.
    let pond = add_pond(&mut w, None);
    let splash = Raised::splash(&w, pond, IMPACT_SPLASH_COUNT).expect("a splash");
    assert_eq!(splash.emission, Emission::Burst { count: 7 });

    // Through a session: a hit on the ground, whose material names none, raises the pack's
    // five; a round into the pond raises its seven.
    let mut s = Session::new(w);
    let gun = fire(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "entity.set",
        json!({"id": gun, "position": [0, 1, 0]}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": gun, "pitch_deg": -45}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"seconds": 1}));
    let impacts: Vec<Value> = runs_of(&mut s)
        .into_iter()
        .filter(|r| r["source"] == "impact")
        .collect();
    assert_eq!(impacts.len(), 1, "one burst: {impacts:?}");
    assert_eq!(
        impacts[0]["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 5}})
    );
    assert_eq!(impacts[0]["emitter"]["size_m"], json!([0.2, 0.9]));
    run(
        &mut s,
        "entity.set",
        json!({"id": gun, "position": [0, 0, 0]}),
    );
    let (_, runs) = shoot_into(&mut s, gun);
    let splashes: Vec<&Value> = runs.iter().filter(|r| r["source"] == "splash").collect();
    assert_eq!(splashes.len(), 1, "one splash: {runs:?}");
    assert_eq!(
        splashes[0]["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 7}})
    );
}

/// A pond 1 m deep from x = 2 to 12, around the z axis, with the material `material` when it
/// names one.
fn add_pond(w: &mut World, material: Option<&str>) -> gamecraft_world::EntityId {
    let mut components = vec![Component::Water(gamecraft_world::Water::new(
        0.0,
        vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
    ))];
    if let Some(name) = material {
        components.push(Component::Material(gamecraft_world::MadeOf {
            material: name.into(),
        }));
    }
    w.add_entity(gamecraft_world::EntityDraft {
        name: "Pond".into(),
        position: [7.0, 1.0, 0.0],
        components,
        ..gamecraft_world::EntityDraft::default()
    })
    .unwrap()
}

/// Fires the gun east and 10 degrees down into the pond and steps until the round is gone:
/// the splash event, if any, and the runs of the answer.
fn shoot_into(s: &mut Session, gun: u64) -> (Option<Value>, Vec<Value>) {
    run(
        &mut *s,
        "sim.input",
        json!({"entity": gun, "yaw_deg": -90, "pitch_deg": -10}),
    );
    run(&mut *s, "sim.step", json!({"ticks": 2}));
    run(&mut *s, "effect.clear", json!({}));
    run(&mut *s, "sim.fire", json!({"entity": gun}));
    let splash = step_until(s, "splash", 120);
    (splash, runs_of(s))
}

#[test]
fn a_shot_into_water_raises_the_water_s_splash_where_it_meets_the_surface() {
    let mut w = range();
    let pond = add_pond(&mut w, None);
    let mut s = Session::new(w);
    let gun = fire(&mut s);
    run(&mut s, "sim.start", json!({}));
    let (splash, runs) = shoot_into(&mut s, gun);
    let splash = splash.expect("the round met the surface");
    assert_eq!(splash["who"], json!(gun));
    assert_eq!(splash["target"], json!(pond));
    assert!(splash["projectile"].is_number(), "{splash}");
    let point = splash["point"].as_array().unwrap();
    let (x, y) = (point[0].as_f64().unwrap(), point[1].as_f64().unwrap());
    assert!((y - 1.0).abs() < 1e-9 && x > 2.0 && x < 12.0, "{splash}");
    assert!(splash["speed_mps"].as_f64().unwrap() > 900.0);

    // One run, the pond's: the engine's `splash` as a burst of 48, where the round met the
    // surface, up, seen by `query.particles` with where it is.
    let splashes: Vec<&Value> = runs.iter().filter(|r| r["source"] == "splash").collect();
    assert_eq!(splashes.len(), 1, "{runs:?}");
    let row = splashes[0];
    assert_eq!(row["entity"], json!(pond));
    let at = row["at"].as_array().unwrap();
    assert!((at[1].as_f64().unwrap() - 1.0).abs() < 1e-9, "{row}");
    assert!((at[0].as_f64().unwrap() - x).abs() < 1e-9, "{row}");
    assert_eq!(
        row["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 48}})
    );
    assert_eq!(
        row["emitter"]["lifetime_s"],
        json!(gamecraft_world::preset("splash").unwrap().lifetime_s)
    );
    let full = s.effect_runs();
    let ours = full
        .iter()
        .find(|r| r.emitter.emission == gamecraft_world::Emission::Burst { count: 48 })
        .expect("the run");
    assert_eq!(ours.origins.len(), 1);
    let up = gamecraft_math::DQuat::from_array(ours.origins[0].rotation) * gamecraft_math::DVec3::Y;
    assert!(
        (up - gamecraft_math::DVec3::Y).length() < 1e-9,
        "up: {up:?}"
    );
    // The round went into the water, which spent it within a metre of the surface: nothing
    // reached the bed under the pond, so no impact burst is raised (design/ballistics.md,
    // In water); the splash alone is.
    assert!(
        !runs.iter().any(|r| r["source"] == "impact"),
        "the bed is not hit under water: {runs:?}"
    );

    // A material's `effect` on the water says what it raises instead.
    let with = |effect: Option<Effect>, pack: Option<Vec<gamecraft_world::EffectPreset>>| {
        let mut w = range();
        w.set_effect_presets(pack.unwrap_or_default());
        w.materials.insert("lake".into(), material(effect, false));
        let _pond = add_pond(&mut w, Some("lake"));
        let mut s = Session::new(w);
        let gun = fire(&mut s);
        run(&mut s, "sim.start", json!({}));
        let (splash, runs) = shoot_into(&mut s, gun);
        assert!(splash.is_some());
        runs
    };
    let runs = with(
        Some(Effect::new("sparks").with(&Effect {
            count: Some(12),
            color: Some(vec![[0.0, 0.0, 1.0, 1.0]]),
            ..Effect::default()
        })),
        None,
    );
    let splash: Vec<&Value> = runs.iter().filter(|r| r["source"] == "splash").collect();
    assert_eq!(splash.len(), 1, "{runs:?}");
    assert_eq!(splash[0]["emitter"]["emission"]["params"]["count"], 12);
    assert_eq!(
        splash[0]["emitter"]["color"][0],
        json!([0.0, 0.0, 1.0, 1.0])
    );
    // A pack's preset, named by the material: its burst.
    let runs = with(
        Some(Effect::new("embers")),
        Some(vec![preset_of(
            "embers",
            "my-pack",
            "sparks",
            Effect {
                count: Some(20),
                ..Effect::default()
            },
        )]),
    );
    let splash: Vec<&Value> = runs.iter().filter(|r| r["source"] == "splash").collect();
    assert_eq!(splash.len(), 1, "{runs:?}");
    assert_eq!(splash[0]["emitter"]["emission"]["params"]["count"], 20);
    // Off: `none` raises nothing, and no event is lost by it.
    let runs = with(Some(Effect::new("none")), None);
    assert!(runs.iter().all(|r| r["source"] != "splash"), "{runs:?}");

    // A landing in water splashes too: bigger, where the feet went in, of the one who landed.
    let mut w = range();
    let pond = add_pond(&mut w, None);
    let mut s = Session::new(w);
    let diver = run(
        &mut s,
        "entity.add",
        json!({"name": "Diver", "position": [7, 3, 0], "components": [
            {"type": "character"}, {"type": "health"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let _ = diver;
    run(&mut s, "sim.start", json!({}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let splash = answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "splash")
        .cloned()
        .expect("the landing met the surface");
    assert_eq!(splash["who"], json!(diver));
    assert_eq!(splash["target"], json!(pond));
    assert!(splash["projectile"].is_null(), "{splash}");
    assert!(splash["speed_mps"].as_f64().unwrap() > 7.0, "{splash}");
    let runs = runs_of(&mut s);
    let splashes: Vec<&Value> = runs.iter().filter(|r| r["source"] == "splash").collect();
    assert_eq!(splashes.len(), 1, "{runs:?}");
    assert_eq!(
        splashes[0]["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 160}})
    );
    let at = splashes[0]["at"].as_array().unwrap();
    assert!((at[0].as_f64().unwrap() - 7.0).abs() < 0.05, "{splash:?}");
    assert!((at[1].as_f64().unwrap() - 1.0).abs() < 1e-9);
    // Dry land: no splash.
    let mut s = Session::new(range());
    let gun = fire(&mut s);
    run(&mut s, "sim.start", json!({}));
    let (splash, runs) = shoot_into(&mut s, gun);
    assert!(splash.is_none() && runs.iter().all(|r| r["source"] != "splash"));
}

#[test]
fn a_glancing_round_raises_a_short_burst_at_the_glancing_point_along_its_new_way() {
    // A sheet of hard steel 20 m wide at z = -10 that bounces a round below 20 degrees, and
    // the gun 1 m in front of it, firing east and a little into it: 5 degrees.
    let shots = |own: Option<&str>| {
        let mut w = range();
        w.materials.insert(
            "sheet".into(),
            Material {
                ricochet_deg: 20.0,
                effect: own.map(|_| {
                    Effect::new("sparks").with(&Effect {
                        count: Some(60),
                        ..Effect::default()
                    })
                }),
                ..material(None, true)
            },
        );
        w.materials.insert(
            "flat".into(),
            Material {
                ricochet_deg: 20.0,
                ..material(None, true)
            },
        );
        w.add_entity(gamecraft_world::EntityDraft {
            name: "Sheet".into(),
            position: [0.0, 0.0, -10.006],
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Box,
                    size: [20.0, 3.0, 0.012],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Material(gamecraft_world::MadeOf {
                    material: "sheet".into(),
                }),
            ],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
        let mut s = Session::new(w);
        let gun = fire(&mut s);
        run(
            &mut s,
            "entity.set",
            json!({"id": gun, "position": [-9, 0, -9]}),
        );
        run(&mut s, "sim.start", json!({}));
        run(
            &mut s,
            "sim.input",
            json!({"entity": gun, "yaw_deg": -85, "pitch_deg": 0}),
        );
        run(&mut s, "sim.step", json!({"ticks": 2}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        let ricochet = step_until(&mut s, "ricochet", 120).expect("it glanced off");
        (s, ricochet)
    };
    let (mut s, event) = shots(None);
    let point = event["point"].clone();
    let direction = event["direction"].clone();
    assert!(direction.is_array(), "{event}");
    // Where the material names none, a hit on hard steel raises the engine's sparks (24):
    // the glancing round a third of them, 8, with 60 % of their life.
    let runs = runs_of(&mut s);
    let glancing: Vec<&Value> = runs.iter().filter(|r| r["source"] == "ricochet").collect();
    assert_eq!(glancing.len(), 1, "{runs:?}");
    let row = glancing[0];
    assert_eq!(
        row["emitter"]["emission"],
        json!({"kind": "burst", "params": {"count": 8}})
    );
    assert!(
        row["entity"].is_null(),
        "no entity: the ground's plate: {row}"
    );
    assert_eq!(row["at"], point, "{row}");
    let sparks = gamecraft_engine::effects::impact_sparks(s.current_world());
    let short = gamecraft_engine::effects::ricochet(s.current_world(), Some("sheet")).unwrap();
    assert_eq!(
        short.emission,
        gamecraft_world::Emission::Burst { count: 8 }
    );
    assert_eq!(
        short.lifetime_s[1],
        sparks.lifetime_s[1] * 0.6,
        "60 % of the sparks' life"
    );
    // Its up is the way the round flies on, turned off the surface until the burst's cone
    // (the sparks' spread, 40 degrees) clears it: a skip of 5 degrees would else send the
    // better part of its sparks into the sheet.
    let full = s.effect_runs();
    let ours = full
        .iter()
        .find(|r| {
            r.emitter.emission == gamecraft_world::Emission::Burst { count: 8 }
                && r.emitter.color
                    == gamecraft_engine::effects::impact_sparks(s.current_world()).color
        })
        .expect("the run");
    let up = gamecraft_math::DQuat::from_array(ours.origins[0].rotation) * gamecraft_math::DVec3::Y;
    let new_way = gamecraft_math::DVec3::new(
        direction[0].as_f64().unwrap(),
        direction[1].as_f64().unwrap(),
        direction[2].as_f64().unwrap(),
    );
    // The sheet faces south: the burst is at least the sine of 40 degrees off it, eastwards,
    // in the vertical plane of the round's new way.
    let sheet = event["normal"].as_array().unwrap();
    let normal = gamecraft_math::DVec3::new(
        sheet[0].as_f64().unwrap(),
        sheet[1].as_f64().unwrap(),
        sheet[2].as_f64().unwrap(),
    );
    assert!(
        up.dot(normal) >= gamecraft_math::deg_to_rad(40.0).psin() - 1e-9 && up.x > 0.0,
        "{up:?} off {normal:?}, the round's new way {new_way:?}"
    );
    let across = |v: gamecraft_math::DVec3| (v - normal * v.dot(normal)).normalize();
    assert!(
        (across(up) - across(new_way)).length() < 1e-9,
        "{up:?} is not over the round's new way {new_way:?}"
    );
    assert!(
        (ours.origins[0].position[2] + 10.0).abs() < 0.02,
        "at the glancing point"
    );

    // A material's effect with a count of its own keeps it, short as well.
    let (mut s, _) = shots(Some("sheet"));
    let runs = runs_of(&mut s);
    let glancing: Vec<&Value> = runs.iter().filter(|r| r["source"] == "ricochet").collect();
    assert_eq!(glancing.len(), 1, "{runs:?}");
    assert_eq!(
        glancing[0]["emitter"]["emission"]["params"]["count"], 20,
        "60 of the material's, a third"
    );
}

/// The standing emitters that let particles out are those of the entities that have an
/// `effect` now, whatever a command did to the running world: the session keeps their list
/// level from what changed, and the list is the one a walk over the world gives. Checked
/// after every command and a tick, by the runs and by the count of walks (none).
#[test]
fn the_standing_emitters_follow_every_change_of_the_running_world_without_a_walk() {
    let mut w = range();
    for i in 0..40 {
        w.add_entity(gamecraft_world::EntityDraft {
            name: format!("Post {i}"),
            position: [f64::from(i), 0.0, 9.0],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    }
    let mut s = Session::new(w);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 2}));
    // The entities whose standing run lets particles out, against the entities with an
    // effect in the running world, by a walk of the test's own.
    let check = |s: &mut Session, what: &str| {
        let mut emitting: Vec<u64> = runs_of(s)
            .iter()
            .filter(|r| r["source"] == "standing" && r["emitting"] == true)
            .map(|r| r["entity"].as_u64().unwrap())
            .collect();
        emitting.sort_unstable();
        let world = s.current_world();
        let walked: Vec<u64> = world
            .entities()
            .filter(|e| {
                e.effect()
                    .is_some_and(|effect| matches!(world.resolve_effect(effect), Ok(Some(_))))
            })
            .map(|e| e.id.0)
            .collect();
        assert_eq!(emitting, walked, "after {what}");
    };
    // By id: a name is looked up by a walk of its own, which is not what this counts.
    let post = s.current_world().find("Post 7").unwrap().0;
    // The walks of the session and the simulation: the world's own looks for what refers to
    // an entity that moves or goes are another matter (`tick_walks`).
    let mut walks = std::collections::BTreeMap::new();
    let mut step = |s: &mut Session, command: &str, params: Value| {
        let before = gamecraft_world::entity_walk_places();
        let answer = run(s, command, params.clone());
        run(s, "sim.step", json!({"ticks": 1}));
        walks.extend(
            gamecraft_world::entity_walk_places_since(&before)
                .into_iter()
                .filter(|(place, _)| !place.starts_with("crates/gamecraft-world/src/world.rs")),
        );
        check(s, &format!("{command} {params}"));
        answer
    };
    let smoke = json!([{"type": "effect", "preset": "smoke"}]);
    let fire = step(
        &mut s,
        "entity.add",
        json!({"name": "Fire", "position": [1, 0, 2], "components": smoke}),
    );
    let fire2 = step(
        &mut s,
        "entity.add",
        json!({"name": "Fire2", "position": [3, 0, 2], "components": smoke}),
    );
    // One that has none, one that gets one, one whose effect changes, one that moves.
    step(
        &mut s,
        "entity.add",
        json!({"name": "Stone", "position": [4, 0, 2]}),
    );
    step(
        &mut s,
        "entity.set_component",
        json!({"id": post, "component": {"type": "effect", "preset": "dust", "per_s": 4.0}}),
    );
    step(
        &mut s,
        "entity.set_component",
        json!({"id": fire2["id"], "component": {"type": "effect", "preset": "smoke", "per_s": 3.0}}),
    );
    step(
        &mut s,
        "entity.set",
        json!({"id": fire["id"], "position": [5.0, 0.0, 2.0]}),
    );
    step(&mut s, "var.set", json!({"name": "lit", "value": 2}));
    // One loses its effect, one goes, every run is forgotten.
    step(
        &mut s,
        "entity.remove_component",
        json!({"id": fire2["id"], "type": "effect"}),
    );
    step(&mut s, "entity.remove", json!({"id": fire["id"]}));
    step(&mut s, "effect.clear", json!({}));
    step(
        &mut s,
        "entity.add",
        json!({"name": "Fire3", "position": [6, 0, 2], "components": smoke}),
    );
    assert!(
        walks.is_empty(),
        "the commands and the ticks after them walked: {walks:#?}"
    );
    assert!(
        runs_of(&mut s)
            .iter()
            .any(|r| r["source"] == "standing" && r["emitting"] == true),
        "something still stands and smokes"
    );
}
