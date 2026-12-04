use crate::common::{example, playing};
use serde_json::{Value, json};

fn line() -> Value {
    json!({"kind":"line","from":[0,1,0],"to":[2,1,0],"group":"guide"})
}

#[test]
fn debug_draw_commands_validate_and_update_atomically() {
    let mut s = example();
    let first = s.run("debug.draw", &json!({"shape":line()})).unwrap();
    let ids = first["ids"].clone();
    assert_eq!(
        s.run("debug.list", &json!({})).unwrap()["shapes"][0]["id"],
        ids[0]
    );
    for (field, value) in [
        ("kind", json!("triangle")),
        ("from", json!(["NaN", 1, 0])),
        ("color", json!([1.1, 0, 0, 1])),
    ] {
        let mut invalid = line();
        invalid[field] = value;
        let error = s
            .run("debug.draw", &json!({"shapes":[line(),invalid]}))
            .unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
    assert_eq!(
        s.run("debug.list", &json!({})).unwrap()["shapes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        s.run("debug.clear", &json!({"ids":ids})).unwrap()["removed"],
        1
    );
    s.run("debug.draw", &json!({"shapes":[line(),line()]}))
        .unwrap();
    assert_eq!(
        s.run("debug.clear", &json!({"group":"guide"})).unwrap()["removed"],
        2
    );
    assert_eq!(
        s.run("debug.list", &json!({})).unwrap()["shapes"],
        json!([])
    );
}

#[test]
fn debug_draw_cap_and_simulation_clock() {
    let mut s = playing();
    let mut control = playing();
    let mut timed = line();
    timed["duration_s"] = json!(0.02);
    s.run("debug.draw", &json!({"shape":timed})).unwrap();
    s.advance_debug_wall_time(100.0);
    assert_eq!(s.debug_shapes().len(), 1);
    let persistent = s.run("debug.draw", &json!({"shape":line()})).unwrap();
    let expected = control.run("sim.step", &json!({"ticks":4})).unwrap();
    let actual = s.run("sim.step", &json!({"ticks":4})).unwrap();
    assert_eq!(actual["hash"], expected["hash"]);
    let list = s.run("debug.list", &json!({})).unwrap();
    assert_eq!(list["shapes"].as_array().unwrap().len(), 1);
    assert_eq!(list["shapes"][0]["id"], persistent["ids"][0]);
    assert_eq!(s.run("debug.clear", &json!({})).unwrap()["removed"], 1);
    let full = vec![line(); 10_000];
    s.run("debug.draw", &json!({"shapes":full})).unwrap();
    assert!(
        s.run("debug.draw", &json!({"shape":line()}))
            .unwrap_err()
            .to_string()
            .contains("10000")
    );
    assert_eq!(s.run("debug.clear", &json!({})).unwrap()["removed"], 10_000);
}

#[test]
fn debug_draw_wall_clock_and_query_groups() {
    let mut s = gamecraft_engine::Session::new(gamecraft_world::World::new("Debug", 1));
    s.run(
        "terrain.set",
        &json!({"kind":"flat","size_m":64,"cell_m":2}),
    )
    .unwrap();
    let before = s.document().to_json().unwrap();
    let mut timed = line();
    timed["duration_s"] = json!(1);
    s.run("debug.draw", &json!({"shape":timed})).unwrap();
    s.advance_debug_wall_time(0.99);
    assert_eq!(s.debug_shapes().len(), 1);
    s.advance_debug_wall_time(0.01);
    assert!(s.debug_shapes().is_empty());
    assert_eq!(
        s.run(
            "query.raycast",
            &json!({"origin":[0,3,0],"direction":[0,-1,0],"debug":true})
        )
        .unwrap()["hit"],
        true
    );
    assert_eq!(
        s.run("nav.path", &json!({"from":[-3,3],"to":[3,3],"debug":true}))
            .unwrap()["ok"],
        true
    );
    let list = s.run("debug.list", &json!({})).unwrap();
    let shapes = list["shapes"].as_array().unwrap();
    assert_eq!(shapes.len(), 3);
    assert_eq!(shapes[0]["group"], "query.raycast");
    assert_eq!(shapes[1]["kind"], "sphere");
    assert_eq!(shapes[2]["group"], "nav.path");
    assert_eq!(shapes[2]["kind"], "polyline");
    assert_eq!(s.document().to_json().unwrap(), before);
}

#[test]
fn debug_draw_rolls_back_with_a_failed_batch() {
    let mut s = playing();
    let mut timed = line();
    timed["duration_s"] = json!(0.02);
    s.run("debug.draw", &json!({"shape":timed})).unwrap();
    let before = s.debug_shapes();
    let failed = s.transaction(|inside| {
        inside.run("sim.step", &json!({"ticks":4}))?;
        inside.run("debug.draw", &json!({"shape":line()}))?;
        inside.run("debug.draw", &json!({"shape":{"kind":"unknown"}}))
    });
    assert!(failed.is_err());
    assert_eq!(s.debug_shapes(), before);
    s.run("sim.step", &json!({"ticks":1})).unwrap();
    assert_eq!(s.debug_shapes(), before);
}
