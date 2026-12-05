//! Expressions in triggers (`docs/design/scenarios.md`, *Expressions*): the query
//! `expr.check`, an `if` of `{"expr": "..."}`, `{"expr": "..."}` where a command of a trigger
//! takes a number, a boolean or a string, and the errors, which name the trigger, the
//! expression and the place.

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
use gamecraft_world::limits::MAX_EXPR_CHARS;
use gamecraft_world::{Condition, Step, Trigger, VarValue, When, World};
use serde_json::{Value, json};

/// A flat range: a shooter (a rifle without spread) at the origin facing north and a target
/// (tag `enemy`, 150 health) 40 m north; two variables.
fn range() -> Session {
    let mut s = Session::new(World::new("Range", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run("environment.set", json!({"wind_speed_mps": 0}));
    run(
        "entity.add",
        json!({"name": "Shooter", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "launcher", "dispersion_mrad": 0, "rate_s": 0.5, "damage_per_joule": 0.002},
            {"type": "tags", "tags": ["team:blue"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Target", "at": [0, -40], "components": [
            {"type": "character"}, {"type": "health", "max": 150, "current": 15},
            {"type": "tags", "tags": ["enemy"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "at": [5, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
    );
    run("var.set", json!({"name": "limit", "value": 20}));
    run("var.set", json!({"name": "mode", "value": "night"}));
    s
}

fn check(s: &mut Session, source: &str) -> Value {
    s.run("expr.check", &json!({"source": source}))
        .unwrap_or_else(|e| panic!("expr.check {source:?}: {e}"))
}

fn fired_of(answer: &Value, trigger: &str) -> Vec<Value> {
    answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == trigger)
        .cloned()
        .collect()
}

fn errors(s: &mut Session) -> Vec<String> {
    s.run("sim.state", &json!({"hash": false})).unwrap()["trigger_errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["error"].as_str().unwrap().to_string())
        .collect()
}

fn var(s: &Session, name: &str) -> VarValue {
    s.current_world().vars[name].clone()
}

// ---------------------------------------------------------------------------------------------
// expr.check

#[test]
fn expr_check_parses_and_lists_the_functions_and_names_it_uses() {
    let mut s = range();
    let r = check(
        &mut s,
        "health($target) > 0 && max(0, 100 - health($target)) < variable(\"limit\") + \
         distance($who, $target)",
    );
    assert_eq!(
        r,
        json!({
            "ok": true,
            "functions": ["distance", "health", "max", "variable"],
            "names": ["$target", "$who", "limit"],
        })
    );
    // A string literal is not a name, comments are skipped, and a function counts once.
    let r = check(
        &mut s,
        "// the rule\nhealth(\"Target\") + health(\"Target\") /* twice */ == 2 * sin(1)",
    );
    assert_eq!(
        r,
        json!({"ok": true, "functions": ["health", "sin"], "names": []})
    );
    // `$who` in a text is text, and a party nobody uses is not listed.
    let r = check(&mut s, "variable(\"$who\") == \"$target\" && $who == $who");
    assert_eq!(
        r,
        json!({"ok": true, "functions": ["variable"], "names": ["$who"]})
    );
}

#[test]
fn expr_check_reports_a_parse_error_with_its_line_and_column() {
    let mut s = range();
    let r = check(&mut s, "health($target) >\n  && 1");
    assert_eq!(r["ok"], json!(false));
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains("syntax error") && error.contains("(line 2, column 3)"),
        "{error}"
    );
    let r = check(&mut s, "1 +");
    assert!(r["error"].as_str().unwrap().contains("line 1"), "{r}");
}

#[test]
fn expr_check_names_an_unknown_function_and_the_nearest_one() {
    let mut s = range();
    let r = check(&mut s, "helth($target) > 0");
    assert_eq!(r["ok"], json!(false));
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains("unknown function `helth`")
            && error.contains("did you mean `health`?")
            && error.ends_with("(line 1, column 1)"),
        "{error}"
    );
    let r = check(&mut s, "frobnicate(1)");
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains("unknown function `frobnicate`") && !error.contains("did you mean"),
        "{error}"
    );
}

#[test]
fn expr_check_refuses_what_expressions_do_not_have() {
    let mut s = range();
    let r = check(&mut s, "2 ** 3");
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains("`**` is not available") && error.contains("`pow(x, y)`"),
        "{error}"
    );
    let r = check(&mut s, "$nobody > 0");
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains("`$nobody` is not a name")
            && error.contains("`$who` and `$target`")
            && error.ends_with("(line 1, column 1)"),
        "{error}"
    );
    // A variable is read with `variable("name")`, never as a bare name.
    let r = check(&mut s, "limit > 1");
    assert_eq!(r["ok"], json!(false));
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains("unknown name `limit`")
            && error.contains("variable(\"limit\")")
            && error.ends_with("(line 1, column 1)"),
        "{error}"
    );
    // Statements are not expressions, and nothing prints or runs text.
    for source in [
        "let x = 1; x",
        "x = 1",
        "if true { 1 } else { 2 }",
        "eval(\"1 + 1\")",
        "print(1)",
    ] {
        let r = check(&mut s, source);
        assert_eq!(r["ok"], json!(false), "{source:?}: {r}");
    }
}

#[test]
fn expr_check_takes_a_text_of_at_most_the_limit() {
    let mut s = range();
    refuse(&mut s, "expr.check", json!({}), &["missing `source`"]);
    refuse(
        &mut s,
        "expr.check",
        json!({"source": 5}),
        &["`source` must be string"],
    );
    refuse(
        &mut s,
        "expr.check",
        json!({"source": "1", "zzz": 1}),
        &["unknown parameter"],
    );
    for blank in ["", " ", "\n\t"] {
        let r = check(&mut s, blank);
        assert_eq!(r["ok"], json!(false), "{blank:?}: {r}");
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("the expression is empty"),
            "{r}"
        );
    }
    let long = format!("1 + {}", "0 + ".repeat(MAX_EXPR_CHARS / 4));
    assert!(long.chars().count() > MAX_EXPR_CHARS);
    let r = check(&mut s, &long);
    let error = r["error"].as_str().unwrap();
    assert!(
        error.contains(&format!("at most {MAX_EXPR_CHARS} characters")),
        "{error}"
    );
    // Exactly at the limit is checked, not refused for its size.
    let at_limit = format!("{}1", " ".repeat(MAX_EXPR_CHARS - 1));
    let r = check(&mut s, &at_limit);
    assert_eq!(r["ok"], json!(true), "{r}");
}

// ---------------------------------------------------------------------------------------------
// The `if` of a trigger

#[test]
fn a_trigger_condition_takes_an_expression() {
    let mut s = range();
    let t = s
        .run(
            "trigger.add",
            &json!({"id": "yes", "when": {"event": "start"},
                    "if": {"expr": "1 + 1 == 2 && variable(\"mode\") == \"night\""},
                    "do": [{"command": "var.set", "params": {"name": "seen", "value": 1}}]}),
        )
        .unwrap();
    assert_eq!(
        t["if"],
        json!({"expr": "1 + 1 == 2 && variable(\"mode\") == \"night\""})
    );
    s.run(
        "trigger.add",
        &json!({"id": "no", "when": {"event": "start"},
                "if": {"expr": "1 + 1 == 3"},
                "do": [{"command": "var.set", "params": {"name": "seen", "value": 2}}]}),
    )
    .unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "mixed", "when": {"event": "start"},
                "if": {"all": [{"var": "limit", "op": ">", "value": 10},
                               {"any": [{"expr": "variable(\"limit\") == 20"}, {"expr": "false"}]}]},
                "do": [{"command": "var.set", "params": {"name": "seen", "value": 3}}]}),
    )
    .unwrap();
    let r = s.run("sim.start", &json!({})).unwrap();
    assert_eq!(fired_of(&r, "yes")[0]["ok"], json!(true));
    assert!(fired_of(&r, "no").is_empty(), "{r}");
    assert_eq!(fired_of(&r, "mixed")[0]["ok"], json!(true));
    assert_eq!(var(&s, "seen"), VarValue::Number(3.0));
    assert!(errors(&mut s).is_empty());
    let inspect = s.run("scenario.inspect", &json!({})).unwrap();
    assert_eq!(
        inspect["triggers"][0]["if"],
        json!({"expr": "1 + 1 == 2 && variable(\"mode\") == \"night\""})
    );
}

#[test]
fn a_condition_expression_reads_the_running_world() {
    let mut s = range();
    s.run(
        "trigger.add",
        &json!({"id": "reads", "when": {"event": "start"},
                "if": {"expr": "health(\"Target\") == 15 \
                    && abs(position(\"Target\")[0]) < 0.001 \
                    && abs(position(\"Target\")[2] - (-40)) < 0.001 \
                    && position(\"Target\")[1] == ground(0, -40) \
                    && abs(distance(\"Shooter\", \"Target\") - 40) < 0.001 \
                    && abs(distance([0, 0, 0], [3, 4, 0]) - 5) < 0.000001 \
                    && count(\"enemy\") == 1 \
                    && variable(\"limit\") == 20 \
                    && variable(\"mode\") == \"night\" \
                    && sin(1.1) * cos(2.2) + pow(1.01, 0.37) + atan2(3.0, 7.0) + hypot(3.0, 4.0) > 5"},
                "do": [{"command": "var.set", "params": {"name": "seen", "value": 1}}]}),
    )
    .unwrap();
    let r = s.run("sim.start", &json!({})).unwrap();
    assert_eq!(fired_of(&r, "reads")[0]["ok"], json!(true), "{r}");
    assert!(errors(&mut s).is_empty(), "{:?}", errors(&mut s));
}

#[test]
fn a_condition_expression_must_end_in_true_or_false() {
    let mut s = range();
    s.run(
        "trigger.add",
        &json!({"id": "number", "when": {"event": "start"}, "if": {"expr": "1 + 1"},
                "do": [{"command": "var.set", "params": {"name": "seen", "value": 1}}]}),
    )
    .unwrap();
    let r = s.run("sim.start", &json!({})).unwrap();
    let fired = fired_of(&r, "number");
    assert_eq!(fired[0]["ok"], json!(false));
    let error = fired[0]["error"].as_str().unwrap();
    assert_eq!(
        error,
        "trigger `number`, expression `1 + 1`: the result is 2, not `true` or `false`"
    );
    assert!(!s.current_world().vars.contains_key("seen"));
    assert_eq!(errors(&mut s), vec![error.to_string()]);
}

/// Two triggers as a file could hold them: `trigger.add` refuses both.
fn world_with(triggers: Vec<Trigger>) -> Session {
    let mut world = range().document().clone();
    world.triggers.extend(triggers);
    world.validate().unwrap();
    Session::new(world)
}

fn start_trigger(id: &str, condition: &str) -> Trigger {
    Trigger {
        id: id.into(),
        when: When::Start,
        condition: Some(Condition::Expr(condition.into())),
        actions: vec![Step {
            command: "var.set".into(),
            params: json!({"name": "seen", "value": 1}),
        }],
        once: true,
        enabled: true,
    }
}

#[test]
fn a_condition_expression_names_what_it_cannot_find_and_where() {
    // A `$target` that events of this kind have, but this one does not: a hit on the
    // terrain has none.
    let mut s = world_with(vec![Trigger {
        id: "no-target".into(),
        when: When::Hit {
            who: None,
            target: None,
        },
        condition: Some(Condition::Expr(
            "variable(\"limit\") > 0 &&\n   health($target) > 0".into(),
        )),
        actions: vec![Step {
            command: "var.set".into(),
            params: json!({"name": "seen", "value": 1}),
        }],
        once: true,
        enabled: true,
    }]);
    let r = s.run("sim.start", &json!({})).unwrap();
    assert!(fired_of(&r, "no-target").is_empty(), "{r}");
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s.run(
        "sim.fire",
        &json!({"entity": "Shooter", "yaw_deg": 0, "pitch_deg": -20}),
    )
    .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 60})).unwrap();
    assert!(
        r["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "hit"),
        "the shot did not hit the ground: {r}"
    );
    let error = fired_of(&r, "no-target")[0]["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        error.starts_with(
            "trigger `no-target`, expression `variable(\"limit\") > 0 &&    health($target) > 0`: "
        ) && error.contains("`$target` has no value for this event"),
        "{error}"
    );
    assert!(!s.current_world().vars.contains_key("seen"));

    // An entity that is not there.
    let mut s = world_with(vec![start_trigger("nobody", "health(\"Nobody\") > 0")]);
    let r = s.run("sim.start", &json!({})).unwrap();
    let error = fired_of(&r, "nobody")[0]["error"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        error.starts_with(
            "trigger `nobody`, expression `health(\"Nobody\") > 0`: no entity has the id or \
             name \"Nobody\" in the running world; candidates: 1 \"Shooter\", 2 \"Target\", 3 \
             \"Crate\""
        ) && error.ends_with("(line 1, column 1)"),
        "{error}"
    );
    assert!(!s.current_world().vars.contains_key("seen"));
}

#[test]
fn a_trigger_with_a_bad_expression_from_a_file_reports_it_when_it_runs() {
    let mut world = range().document().clone();
    world.triggers.push(Trigger {
        id: "broken".into(),
        when: When::Start,
        condition: Some(Condition::Expr("1 +".into())),
        actions: vec![Step {
            command: "var.set".into(),
            params: json!({"name": "seen", "value": {"expr": "2 ** 3"}}),
        }],
        once: true,
        enabled: true,
    });
    world.validate().unwrap();
    let mut s = Session::new(world);
    let r = s.run("sim.start", &json!({})).unwrap();
    let fired = fired_of(&r, "broken");
    assert_eq!(fired.len(), 1, "{r}");
    let error = fired[0]["error"].as_str().unwrap();
    assert!(
        error.starts_with("trigger `broken`, expression `1 +`: syntax error")
            && error.contains("(line 1, column 4)"),
        "{error}"
    );
    // With a condition that holds, the expression of a step is checked in its turn.
    let mut world = range().document().clone();
    world.triggers.push(Trigger {
        id: "broken".into(),
        when: When::Start,
        condition: Some(Condition::Expr("true".into())),
        actions: vec![
            Step {
                command: "var.set".into(),
                params: json!({"name": "seen", "value": 1}),
            },
            Step {
                command: "var.set".into(),
                params: json!({"name": "seen", "value": {"expr": "2 ** 3"}}),
            },
        ],
        once: true,
        enabled: true,
    });
    world.validate().unwrap();
    let mut s = Session::new(world);
    let r = s.run("sim.start", &json!({})).unwrap();
    let fired = fired_of(&r, "broken");
    let error = fired[0]["error"].as_str().unwrap();
    assert_eq!(
        error,
        "trigger `broken`, step 2 (`var.set`), `value`: expression `2 ** 3`: `**` is not \
         available here; write `pow(x, y)` (line 1, column 3)"
    );
    // The whole trigger is one transaction: the first step's change is gone too.
    assert!(!s.current_world().vars.contains_key("seen"));
}

// ---------------------------------------------------------------------------------------------
// Parameters

#[test]
fn a_parameter_takes_an_expression_where_a_number_is_expected() {
    let mut s = range();
    s.run(
        "trigger.add",
        &json!({"id": "computed", "when": {"event": "start"}, "do": [
            {"command": "var.set", "params": {"name": "last_loss", "value": {"expr": "max(0, 100 - health(\"Target\"))"}}},
            {"command": "var.set", "params": {"name": "ratio", "value": {"expr": "health(\"Target\") / 150"}}},
            {"command": "var.set", "params": {"name": "whole", "value": {"expr": "floor(2.7) + ceil(1.2) + round(1.5)"}}},
            {"command": "var.set", "params": {"name": "many", "add": {"expr": "2 * 3"}}},
            {"command": "var.set", "params": {"name": "flag", "value": {"expr": "variable(\"mode\") == \"night\" && !false"}}},
            {"command": "var.set", "params": {"name": "text", "value": {"expr": "\"lo\" + \"ss\""}}},
            {"command": "message.show", "params": {"text": "One and a half seconds.", "seconds": {"expr": "1 + 0.5"}}},
            {"command": "entity.set", "params": {"id": "Crate", "visible": {"expr": "count(\"enemy\") >= 1"}}},
            {"command": "entity.scatter", "params": {"count": {"expr": "2 + 3"}, "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}}
        ]}),
    )
    .unwrap();
    let r = s.run("sim.start", &json!({})).unwrap();
    assert_eq!(fired_of(&r, "computed")[0]["ok"], json!(true), "{r}");
    assert_eq!(var(&s, "last_loss"), VarValue::Number(85.0));
    assert_eq!(var(&s, "ratio"), VarValue::Number(0.1));
    assert_eq!(var(&s, "whole"), VarValue::Number(6.0));
    assert_eq!(var(&s, "many"), VarValue::Number(6.0));
    assert_eq!(var(&s, "flag"), VarValue::Bool(true));
    assert_eq!(var(&s, "text"), VarValue::Text("loss".into()));
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    let message = &state["messages"][0];
    assert_eq!(
        message["until_s"].as_f64().unwrap() - message["shown_at_s"].as_f64().unwrap(),
        1.5
    );
    // The five scattered boxes (the crate is the third entity).
    assert_eq!(
        s.document().entity_count() + 5,
        s.current_world().entity_count()
    );
}

#[test]
fn an_expression_sees_the_world_as_its_step_finds_it() {
    let mut s = range();
    s.run(
        "trigger.add",
        &json!({"id": "chain", "when": {"event": "start"}, "do": [
            {"command": "var.set", "params": {"name": "a", "value": 2}},
            {"command": "var.set", "params": {"name": "b", "value": {"expr": "variable(\"a\") * 3"}}}
        ]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    assert_eq!(var(&s, "b"), VarValue::Number(6.0));
}

#[test]
fn a_non_finite_result_is_refused_and_the_trigger_rolls_back() {
    let mut s = range();
    for (id, source) in [
        ("inf", "1.0 / 0.0"),
        ("nan", "0.0 / 0.0"),
        ("root", "sqrt(0.0 - 1.0)"),
        ("sine", "asin(2.0)"),
        ("log", "ln(0.0)"),
    ] {
        s.run(
            "trigger.add",
            &json!({"id": id, "when": {"event": "start"}, "do": [
                {"command": "var.set", "params": {"name": "seen", "value": 1}},
                {"command": "var.set", "params": {"name": "bad", "value": {"expr": source}}}
            ]}),
        )
        .unwrap();
    }
    let r = s.run("sim.start", &json!({})).unwrap();
    for (id, what) in [
        ("inf", "inf"),
        ("nan", "NaN"),
        ("root", "NaN"),
        ("sine", "NaN"),
        ("log", "-inf"),
    ] {
        let fired = fired_of(&r, id);
        assert_eq!(fired.len(), 1, "{id}: {r}");
        assert_eq!(fired[0]["ok"], json!(false));
        assert!(
            fired[0]["error"]
                .as_str()
                .unwrap()
                .contains(&format!("is not a finite number ({what})")),
            "{fired:?}"
        );
    }
    assert!(!s.current_world().vars.contains_key("seen"));
    assert!(!s.current_world().vars.contains_key("bad"));
}

#[test]
fn an_expression_result_must_fit_the_parameter() {
    let mut s = range();
    for (id, step) in [
        (
            "fraction",
            json!({"command": "entity.scatter", "params": {"count": {"expr": "2.5"}, "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}}),
        ),
        (
            "boolean",
            json!({"command": "var.set", "params": {"name": "x", "add": {"expr": "true"}}}),
        ),
        (
            "text",
            json!({"command": "message.show", "params": {"text": "x", "seconds": {"expr": "\"two\""}}}),
        ),
        (
            "unit",
            json!({"command": "entity.set", "params": {"id": "Crate", "visible": {"expr": "[1, 2]"}}}),
        ),
    ] {
        s.run(
            "trigger.add",
            &json!({"id": id, "when": {"event": "start"}, "do": [step]}),
        )
        .unwrap();
    }
    let r = s.run("sim.start", &json!({})).unwrap();
    let error = |id: &str| fired_of(&r, id)[0]["error"].as_str().unwrap().to_string();
    assert!(
        error("fraction").ends_with(
            "step 1 (`entity.scatter`), `count`: expression `2.5`: the result is 2.5, not a \
             whole number"
        ),
        "{}",
        error("fraction")
    );
    assert!(
        error("boolean").ends_with(
            "step 1 (`var.set`), `add`: expression `true`: the result is `true`, not a number"
        ),
        "{}",
        error("boolean")
    );
    assert!(
        error("text").ends_with(
            "step 1 (`message.show`), `seconds`: expression `\"two\"`: the result is \"two\", \
             not a number"
        ),
        "{}",
        error("text")
    );
    assert!(
        error("unit").ends_with(
            "step 1 (`entity.set`), `visible`: expression `[1, 2]`: the result is an array, \
             not `true` or `false`"
        ),
        "{}",
        error("unit")
    );
    assert_eq!(
        s.document().entity_count(),
        s.current_world().entity_count()
    );
    assert!(
        s.run("sim.state", &json!({"hash": false})).unwrap()["messages"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------------------------------------
// trigger.add checks the expressions

#[test]
fn trigger_add_checks_every_expression_of_the_trigger() {
    let mut s = range();
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "if": {"expr": "1 +"}, "do": []}),
        &["`if.expr`", "syntax error", "(line 1, column 4)"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "if": {"expr": 5}, "do": []}),
        &["`if`", "expr", "a string"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"},
                "if": {"all": [{"expr": "ok"}]}, "do": []}),
        &["`if.all[0].expr`", "unknown name `ok`"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "do": [
            {"command": "var.set", "params": {"name": "x", "value": {"expr": "frobnicate(1)"}}}
        ]}),
        &[
            "step 1 (`var.set`)",
            "`value`",
            "unknown function `frobnicate`",
        ],
    );
    // An expression where the parameter takes none (`var.set`'s `name` is a plain string).
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "do": [
            {"command": "var.set", "params": {"name": {"expr": "\"x\""}, "value": 1}}
        ]}),
        &["step 1 (`var.set`)", "`name` takes string"],
    );
    // A message's text takes any value: a text by key, or an expression of a text.
    s.run(
        "trigger.add",
        &json!({"id": "spoken", "when": {"event": "start"}, "do": [
            {"command": "message.show", "params": {"text": {"expr": "\"a\""}}}
        ]}),
    )
    .unwrap();
    s.run("trigger.remove", &json!({"id": "spoken"})).unwrap();
    // The event decides whether `$who` and `$target` have a value.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "if": {"expr": "health($target) > 0"}, "do": []}),
        &["`$target` has no value", "`start` event"],
    );
    // An expression is for parameters that take a number, a boolean or any value; the rest
    // of the parameters are still checked as before.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "start"}, "do": [
            {"command": "message.show", "params": {"text": "x", "seconds": {"expr": "1"}, "to": "$target"}}
        ]}),
        &["`$target` has no value"],
    );
    // A good one is added, and `trigger.set` checks too.
    s.run(
        "trigger.add",
        &json!({"id": "t", "when": {"event": "start"},
                "if": {"expr": "health(\"Target\") > 0"}, "do": []}),
    )
    .unwrap();
    refuse(
        &mut s,
        "trigger.set",
        json!({"id": "t", "if": {"expr": "health("}}),
        &["`if.expr`", "syntax error"],
    );
    s.run("trigger.set", &json!({"id": "t", "if": {"expr": "true"}}))
        .unwrap();
}

// ---------------------------------------------------------------------------------------------
// The example of the design, with a hit

#[test]
fn the_two_examples_of_the_design_run() {
    let mut s = range();
    s.run(
        "trigger.add",
        &json!({"id": "warn-when-badly-hit", "when": {"event": "hit"},
                "if": {"expr": "health($target) > 0 && health($target) <= 20"},
                "do": [{"command": "message.show", "params": {"to": "$target", "text": "You are badly hit"}},
                       {"command": "var.set", "params": {"name": "last_loss", "value": {"expr": "max(0, 100 - health($target))"}}}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert!(fired_of(&r, "warn-when-badly-hit").is_empty(), "{r}");
    s.run("sim.fire", &json!({"entity": "Shooter", "yaw_deg": 0}))
        .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let fired = fired_of(&r, "warn-when-badly-hit");
    assert_eq!(fired.len(), 1, "{r}");
    assert_eq!(fired[0]["ok"], json!(true), "{r}");
    let health = s.run("entity.get", &json!({"id": "Target"})).unwrap()["health"]["current"]
        .as_f64()
        .unwrap();
    assert!(health > 0.0 && health <= 20.0, "{health}");
    assert_eq!(
        var(&s, "last_loss"),
        VarValue::Number((100.0 - health).max(0.0))
    );
    let state = s
        .run("sim.state", &json!({"for": "Target", "hash": false}))
        .unwrap();
    assert_eq!(state["messages"][0]["text"], json!("You are badly hit"));
    assert!(errors(&mut s).is_empty());
}

#[test]
fn a_long_expression_over_the_operation_limit_is_an_error_not_a_hang() {
    // The depth limit refuses a chain this long before it runs; a balanced one of the same
    // size runs. Both answers come back at once.
    let mut s = range();
    fn tree(from: usize, to: usize) -> String {
        if from == to {
            return from.to_string();
        }
        let mid = (from + to) / 2;
        format!("({} + {})", tree(from, mid), tree(mid + 1, to))
    }
    let balanced = tree(1, 200);
    assert!(balanced.chars().count() <= MAX_EXPR_CHARS);
    let r = check(&mut s, &balanced);
    assert_eq!(r["ok"], json!(true), "{r}");
    let chain: String = (1..=300).map(|i| format!(" + {i}")).collect();
    let chain = format!("1{chain}");
    assert!(chain.chars().count() <= MAX_EXPR_CHARS);
    let r = check(&mut s, &chain);
    assert_eq!(r["ok"], json!(false), "{r}");
    assert!(r["error"].as_str().unwrap().contains("complexity"), "{r}");
}

#[test]
fn the_parties_of_every_event_reach_the_expression() {
    let mut s = range();
    s.run(
        "entity.add",
        &json!({"name": "zone", "at": [0, -10], "components": [{"type": "zone", "radius_m": 2}]}),
    )
    .unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "entered", "when": {"event": "enter", "zone": "zone"},
                "if": {"expr": "count(\"team:blue\") == 1 && distance($who, $target) < 2 && ground(position($who)[0], position($who)[2]) == 0"},
                "do": [{"command": "var.set", "params": {"name": "who", "value": {"expr": "position($who)[2] * 1000"}}}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Shooter", "forward": 1, "yaw_deg": 0}),
    )
    .unwrap();
    let mut fired = Vec::new();
    for _ in 0..20 {
        let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
        fired.extend(fired_of(&r, "entered"));
        if !fired.is_empty() {
            break;
        }
    }
    assert_eq!(fired.len(), 1, "the shooter never entered the zone");
    assert_eq!(fired[0]["ok"], json!(true), "{fired:?}");
    let z = var(&s, "who").to_string().parse::<f64>().unwrap() / 1000.0;
    assert!((z - -10.0).abs() < 2.5, "{z}");
    assert!(errors(&mut s).is_empty(), "{:?}", errors(&mut s));
}
