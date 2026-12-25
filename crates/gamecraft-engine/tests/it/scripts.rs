use gamecraft_engine::Session;
use gamecraft_engine::journal::Journal;
use gamecraft_world::{VarValue, World};
use serde_json::{Value, json};

#[allow(clippy::panic)] // This helper reports a failed command as a test failure.
fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(command, &params)
        .unwrap_or_else(|error| panic!("{command} {params}: {error}"))
}

fn flat_session(seed: u64) -> Session {
    let mut session = Session::new(World::new("scripts", seed));
    run(
        &mut session,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    session
}

#[test]
fn scripts_refuse_bad_source_with_its_id_and_line() {
    let mut session = Session::new(World::new("scripts", 1));
    let error = session
        .run(
            "script.add",
            &json!({
                "id": "bad-source",
                "when": {"event": "tick", "period_ticks": 1},
                "source": "let count = 0;\nlet next = ;"
            }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("bad-source") && error.contains("line 2"),
        "{error}"
    );
}

#[test]
fn scripts_stop_an_infinite_loop_without_emitting_its_buffered_commands() {
    let mut session = flat_session(2);
    run(
        &mut session,
        "script.add",
        json!({
            "id": "loop",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"emit("var.set", #{name: "escaped", value: true}); loop {}"#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    let step = run(&mut session, "sim.step", json!({"ticks": 1}));
    assert!(
        step["events"].as_array().unwrap().iter().any(|event| {
            event["event"] == "script_budget_exceeded" && event["script"] == "loop"
        }),
        "{step}"
    );
    assert!(!session.current_world().vars.contains_key("escaped"));
    let state = run(&mut session, "sim.state", json!({}));
    assert!(state["script_budget"]["used"].as_u64().unwrap() > 0);
}

#[test]
fn scripts_persist_in_the_journal_and_replay_at_the_same_tick() {
    let mut session = flat_session(3);
    run(
        &mut session,
        "var.set",
        json!({"name": "count", "value": 0}),
    );
    run(
        &mut session,
        "script.add",
        json!({
            "id": "counter",
            "when": {"event": "tick", "period_ticks": 2},
            "source": r#"emit("var.set", #{name: "count", value: variable("count") + 1.0});"#
        }),
    );
    assert_eq!(
        run(&mut session, "script.list", json!({}))["scripts"][0]["id"],
        "counter"
    );
    run(&mut session, "sim.start", json!({}));
    run(&mut session, "sim.step", json!({"ticks": 5}));
    assert_eq!(
        session.current_world().vars.get("count"),
        Some(&VarValue::Number(2.0))
    );
    run(&mut session, "script.remove", json!({"id": "counter"}));
    run(&mut session, "sim.step", json!({"ticks": 3}));
    assert_eq!(
        session.current_world().vars.get("count"),
        Some(&VarValue::Number(2.0))
    );
    let journal = session.journal().unwrap();
    assert_eq!(
        journal
            .entries
            .iter()
            .map(|entry| entry.command.as_str())
            .collect::<Vec<_>>(),
        ["sim.step", "script.remove", "sim.step"]
    );
    let journal = Journal::from_json(&journal.to_json().unwrap()).unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.session.current_world(), session.current_world());
}

#[test]
fn scripts_roll_back_all_commands_when_one_fails() {
    let mut session = flat_session(4);
    run(
        &mut session,
        "script.add",
        json!({
            "id": "transaction",
            "when": {"event": "start"},
            "source": r#"
                emit("var.set", #{name: "first", value: 1});
                emit("objective.set", #{id: "missing", status: "done"});
            "#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    assert!(!session.current_world().vars.contains_key("first"));
    let state = run(&mut session, "sim.state", json!({}));
    assert_eq!(state["trigger_errors"][0]["script"], "transaction");
}

#[test]
fn scripts_refuse_a_tick_period_of_zero() {
    let mut session = Session::new(World::new("scripts", 5));
    let error = session
        .run(
            "script.add",
            &json!({
                "id": "zero-period",
                "when": {"event": "tick", "period_ticks": 0},
                "source": "let pulse = 3;"
            }),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("period_ticks"), "{error}");
}

#[test]
fn scripts_share_budget_with_nested_events_and_get_a_fresh_budget_next_tick() {
    let mut session = flat_session(6);
    run(
        &mut session,
        "script.add",
        json!({
            "id": "a-cause",
            "when": {"event": "tick", "period_ticks": 2},
            "source": r#"emit("var.set", #{name: "loops", add: 1});"#
        }),
    );
    for i in 0..4 {
        run(
            &mut session,
            "script.add",
            json!({
                "id": format!("loop-{i}"),
                "when": {"event": "var", "name": "loops"},
                "source": "loop {}"
            }),
        );
    }
    run(
        &mut session,
        "script.add",
        json!({
            "id": "z-after",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"emit("var.set", #{name: "pulses", add: 1});"#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    let step = run(&mut session, "sim.step", json!({"ticks": 2}));
    assert!(step["events"].as_array().unwrap().iter().any(|event| {
        event["event"] == "script_budget_exceeded" && event["script"] == "z-after"
    }));
    let state = run(&mut session, "sim.state", json!({}));
    let budget = &state["script_budget"];
    assert_eq!(budget["remaining"], 0);
    assert_eq!(budget["used"], budget["limit"]);
    assert_eq!(
        session.current_world().vars.get("pulses"),
        Some(&VarValue::Number(1.0))
    );
    run(&mut session, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        session.current_world().vars.get("pulses"),
        Some(&VarValue::Number(2.0))
    );
}

#[test]
fn scripts_schedule_their_own_time_events() {
    let mut session = flat_session(7);
    run(
        &mut session,
        "script.add",
        json!({
            "id": "alarm",
            "when": {"event": "time", "at_s": 0.05},
            "source": r#"emit("var.set", #{name: "alarms", add: 1});"#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    run(&mut session, "sim.step", json!({"ticks": 2}));
    assert!(!session.current_world().vars.contains_key("alarms"));
    run(&mut session, "sim.step", json!({"ticks": 4}));
    assert_eq!(
        session.current_world().vars.get("alarms"),
        Some(&VarValue::Number(1.0))
    );
}

/// The language a rule needs to pack state into numbers and name variables by index: texts
/// join with `+` and `+=`, `text()` turns a number into a text, `whole()` a variable's
/// number into a whole one, and an array's slot is written through its index.
#[test]
fn scripts_join_texts_name_variables_by_index_and_write_an_array_slot() {
    let mut session = flat_session(11);
    run(&mut session, "var.set", json!({"name": "r3", "value": 123}));
    run(&mut session, "var.set", json!({"name": "r4", "value": 7}));
    run(
        &mut session,
        "script.add",
        json!({
            "id": "digits",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"
                let cells = [0, 0, 0];
                for y in 3..5 {
                    let name = "r" + text(y);
                    let row = whole(variable(name));
                    cells[y - 3] = row % 10;
                }
                cells[0] = cells[0] + 100;
                let said = "sum ";
                said += text(cells[0] + cells[1]);
                emit("var.set", #{name: "read", value: cells[0] + cells[1]});
                emit("var.set", #{name: "said", value: said});
            "#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    let step = run(&mut session, "sim.step", json!({"ticks": 1}));
    assert_eq!(step["tick"], json!(1), "{step}");
    let state = run(&mut session, "sim.state", json!({}));
    assert!(
        state["trigger_errors"].as_array().unwrap().is_empty(),
        "{state}"
    );
    let vars = &session.current_world().vars;
    assert_eq!(
        vars.get("read"),
        Some(&VarValue::Number(123.0 % 10.0 + 100.0 + 7.0))
    );
    assert_eq!(vars.get("said"), Some(&VarValue::Text("sum 110".into())));
}

#[test]
fn a_script_reads_the_world_s_wind_as_the_effects_take_it() {
    let mut session = flat_session(21);
    run(
        &mut session,
        "environment.set",
        json!({"wind_direction_deg": 270.0, "wind_speed_mps": 4.0}),
    );
    run(
        &mut session,
        "script.add",
        json!({
            "id": "wind",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"let w = wind();
emit("var.set", #{name: "wx", value: w[0]});
emit("var.set", #{name: "wy", value: w[1]});
emit("var.set", #{name: "wz", value: w[2]});"#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    run(&mut session, "sim.step", json!({"ticks": 2}));
    let air = |session: &Session| {
        let vars = &session.current_world().vars;
        let number = |name: &str| match vars.get(name) {
            Some(VarValue::Number(n)) => *n,
            other => panic!("{name} is {other:?}"),
        };
        (number("wx"), number("wy"), number("wz"))
    };
    // From the west (270 degrees): the air moves east, along +x.
    let w = session.current_world().environment.wind_vector();
    assert_eq!(air(&session).0.to_bits(), w[0].to_bits());
    assert!(air(&session).0 > 3.9, "{:?}", air(&session));
    assert_eq!(air(&session).1, 0.0);
    assert_eq!(air(&session).2.to_bits(), w[2].to_bits());
    // The wind turns while the world plays, and the script reads the new air.
    run(
        &mut session,
        "environment.set",
        json!({"wind_direction_deg": 90.0}),
    );
    run(&mut session, "sim.step", json!({"ticks": 2}));
    let w = session.current_world().environment.wind_vector();
    assert_eq!(air(&session).0.to_bits(), w[0].to_bits());
    assert!(air(&session).0 < -3.9, "{:?}", air(&session));
}

#[test]
fn a_script_that_names_its_entities_every_tick_walks_over_the_world_once() {
    // A script asks for an entity by its name; with 400 others in the world each ask was a
    // walk over all of them. The world keeps who bears which name and follows what changes,
    // so the asks of sixty ticks, in a world where a crate falls meanwhile, walk once at
    // most (AGENTS.md rule 18: the walks are counted, by the place that asked).
    let mut session = flat_session(11);
    for i in 0..400 {
        run(
            &mut session,
            "entity.add",
            json!({"name": format!("Box {i}"), "position": [(i % 20) * 3, 0, (i / 20) * 3],
                "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
        );
    }
    for (name, x) in [("Beacon", -10), ("Mast", -30)] {
        run(
            &mut session,
            "entity.add",
            json!({"name": name, "position": [x, 0, -10],
                "components": [{"type": "shape", "kind": "box", "size": [1, 4, 1]}]}),
        );
    }
    run(
        &mut session,
        "entity.add",
        json!({"name": "Falling", "position": [-20, 400, -40], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 50}]}),
    );
    run(
        &mut session,
        "script.add",
        json!({
            "id": "apart",
            "when": {"event": "tick", "period_ticks": 1},
            "source": r#"emit("var.set", #{name: "apart", value: distance("beacon", " MAST ")});"#
        }),
    );
    run(&mut session, "sim.start", json!({}));
    let places = gamecraft_world::entity_walk_places();
    run(&mut session, "sim.step", json!({"ticks": 60}));
    let by_scripts: u64 = gamecraft_world::entity_walk_places_since(&places)
        .iter()
        .filter(|(place, _)| place.contains("expr.rs"))
        .map(|(_, walks)| *walks)
        .sum();
    assert!(
        by_scripts <= 1,
        "120 asks by name walked over the world {by_scripts} times"
    );
    let world = session.current_world();
    assert_eq!(
        world.vars.get("apart"),
        Some(&VarValue::Number(20.0)),
        "the script found both and measured between them"
    );
    let falling = world.find("Falling").unwrap();
    assert!(
        world.entity(falling).unwrap().position[1] < 399.0,
        "the world changed meanwhile"
    );
}
