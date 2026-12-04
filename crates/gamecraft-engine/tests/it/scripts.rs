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
