//! The task and worker commands (`docs/design/tasks.md`): tasks are added, changed, removed
//! and inspected on the document, with what they refuse naming the parameter; a worker walks
//! to its task, works and raises `task_started` and `task_done`, once for a task that does not
//! repeat and again for one that does; `slots` bounds who holds a task; a changed task is open
//! again; a trigger hears `task_done`; over the navigation mesh a worker goes through a gate
//! to its task, and straight on it stalls behind a wall.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::VarValue;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

const DIGGER: u64 = 1;
const HEAP: u64 = 2;
const SECOND: u64 = 3;

/// A flat field: the digger at the origin, a heap 4 m east with a task of 2 s, and a second
/// character 3 m north; both characters tagged `diggers`.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 5));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Digger", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["diggers"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Heap", "at": [4, 0], "components": [
            {"type": "task", "kind": "haul", "duration_s": 2}]}),
    );
    run(
        "entity.add",
        json!({"name": "Second", "at": [0, 3], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["diggers"]}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// The `kind` component of entity `id` of the current world, as the file keeps it.
fn component(s: &mut Session, id: u64, kind: &str) -> Value {
    let e = ok(s, "entity.get", json!({"id": id}));
    e["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == kind)
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} component: {e}"))
}

fn step(s: &mut Session, seconds: u32) -> Value {
    s.run("sim.step", &json!({"seconds": seconds})).unwrap()
}

/// What `task.inspect` says of one entity's task while playing.
fn inspected(s: &mut Session, id: u64) -> Value {
    let all = ok(s, "task.inspect", json!({"entity": id}));
    all["tasks"][0].clone()
}

/// Steps a second at a time until `check` holds of the session after a step; at most
/// `seconds`. Gives the events seen and whether it held.
fn until(
    s: &mut Session,
    seconds: u32,
    mut check: impl FnMut(&Session) -> bool,
) -> (Vec<Value>, bool) {
    let mut events = Vec::new();
    let mut held = false;
    for _ in 0..seconds {
        let r = step(s, 1);
        events.extend(r["events"].as_array().unwrap().iter().cloned());
        if check(s) {
            held = true;
            break;
        }
    }
    (events, held)
}

/// The task events of `kind` about `target` among `events`.
fn about<'a>(events: &'a [Value], kind: &str, target: u64) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|e| e["event"] == kind && e["target"] == target)
        .collect()
}

/// Steps until `count` works of the heap are done; gives the ticks they were done at and who
/// did them.
fn done_by(s: &mut Session, count: usize) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for _ in 0..40 * 2 {
        let r = step(s, 1);
        for e in r["events"].as_array().unwrap() {
            if e["event"] == "task_done" && e["target"] == HEAP {
                out.push((e["tick"].as_u64().unwrap(), e["who"].as_u64().unwrap()));
            }
        }
        if out.len() >= count {
            return out;
        }
    }
    out
}

/// Horizontal distance from a position to a ground point.
fn far(p: [f64; 3], x: f64, z: f64) -> f64 {
    ((p[0] - x) * (p[0] - x) + (p[2] - z) * (p[2] - z)).sqrt()
}

#[test]
fn tasks_are_added_set_removed_and_inspected_on_the_document() {
    let mut s = field();
    let depth = undo_depth(&s);
    let answer = ok(
        &mut s,
        "task.add",
        json!({"entity": "Heap", "kind": "dig", "duration_s": 4, "slots": 2}),
    );
    assert_eq!(
        answer,
        json!({"tasks": [{"id": HEAP, "name": "Heap", "kind": "dig", "duration_s": 4.0,
                          "repeat": false, "slots": 2}]})
    );
    assert_eq!(undo_depth(&s), depth + 1, "one undo step");
    // The file keeps only what is not the default.
    assert_eq!(
        component(&mut s, HEAP, "task"),
        json!({"type": "task", "kind": "dig", "duration_s": 4.0, "slots": 2})
    );
    // By tag: every entity with it, in id order.
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Ore", "at": [1, 5], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1], "solid": true},
            {"type": "tags", "tags": ["ore"]}]}),
    );
    let by_tag = ok(
        &mut s,
        "task.add",
        json!({"entity": "tag:ore", "kind": "mine"}),
    );
    assert_eq!(by_tag["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(by_tag["tasks"][0]["name"], "Ore");
    assert_eq!(
        component(&mut s, 4, "task"),
        json!({"type": "task", "kind": "mine"})
    );
    // Set changes only what is given.
    let set = ok(
        &mut s,
        "task.set",
        json!({"entity": "Heap", "duration_s": 6, "repeat": true}),
    );
    assert_eq!(
        set["task"],
        json!({"id": HEAP, "name": "Heap", "kind": "dig", "duration_s": 6.0, "repeat": true,
               "slots": 2})
    );
    // A task that is all an entity has goes with the entity when it is removed.
    let marker = ok(
        &mut s,
        "entity.add",
        json!({"name": "Mark", "at": [2, 2], "components": [{"type": "task", "kind": "dig"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let removed = ok(&mut s, "task.remove", json!({"entity": "Mark"}));
    assert_eq!(
        removed["removed"],
        json!({"id": marker, "name": "Mark", "entity": true})
    );
    assert!(s.current_world().entity(EntityId(marker)).is_none());
    // Inspect: all, or one by tag; nothing is done or held while nobody plays.
    ok(
        &mut s,
        "task.add",
        json!({"entity": "Heap", "kind": "haul", "duration_s": 2}),
    );
    let all = ok(&mut s, "task.inspect", json!({}));
    assert_eq!(all["playing"], false);
    let tasks = all["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2, "{all}");
    assert_eq!(tasks[0]["id"], HEAP);
    assert_eq!(tasks[0]["kind"], "haul");
    assert_eq!(tasks[0]["position"], json!([4.0, 0.0, 0.0]));
    assert_eq!(tasks[0]["done"], false);
    assert_eq!(tasks[0]["stalled_until"], Value::Null);
    assert_eq!(tasks[0]["held_by"], json!([]));
    let one = ok(&mut s, "task.inspect", json!({"entity": "tag:ore"}));
    assert_eq!(one["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(one["tasks"][0]["kind"], "mine");
    // Workers: by tag, the whole list of jobs.
    let w = ok(
        &mut s,
        "worker.set",
        json!({"entity": "tag:diggers", "jobs": ["haul", "dig"], "reach_m": 3}),
    );
    assert_eq!(
        w,
        json!({"workers": [
            {"id": DIGGER, "name": "Digger", "jobs": ["haul", "dig"], "reach_m": 3.0},
            {"id": SECOND, "name": "Second", "jobs": ["haul", "dig"], "reach_m": 3.0}]})
    );
    assert_eq!(
        component(&mut s, DIGGER, "worker"),
        json!({"type": "worker", "jobs": ["haul", "dig"], "reach_m": 3.0})
    );
    // Only what is given changes here too.
    ok(
        &mut s,
        "worker.set",
        json!({"entity": "Second", "reach_m": 2}),
    );
    assert_eq!(
        component(&mut s, SECOND, "worker"),
        json!({"type": "worker", "jobs": ["haul", "dig"]})
    );
    // What is refused, naming the parameter and the nearest valid value.
    refuse(
        &mut s,
        "task.add",
        json!({"entity": "Heap", "kind": "Digging!"}),
        &["`kind` is \"Digging!\"", "(nearest: \"digging_\")"],
    );
    refuse(
        &mut s,
        "task.add",
        json!({"entity": "Heap", "kind": "dig", "slots": 0}),
        &["`slots` is 0", "from 1 to 32"],
    );
    refuse(
        &mut s,
        "task.add",
        json!({"entity": "Heap", "kind": "dig", "duration_s": -1}),
        &["`duration_s` is -1", "from 0 to 3600 seconds"],
    );
    refuse(
        &mut s,
        "task.add",
        json!({"entity": "tag:nobody", "kind": "dig"}),
        &["`entity`: no entity has the tag \"nobody\""],
    );
    refuse(
        &mut s,
        "task.add",
        json!({"entity": "Heap"}),
        &["missing `kind`"],
    );
    refuse(
        &mut s,
        "task.add",
        json!({"entity": "Nope", "kind": "dig"}),
        &["`entity`:", "\"Nope\""],
    );
    refuse(
        &mut s,
        "task.set",
        json!({"entity": "Digger", "duration_s": 3}),
        &["which has no `task` component", "`task.add`"],
    );
    refuse(
        &mut s,
        "task.remove",
        json!({"entity": "Digger"}),
        &["which has no `task` component"],
    );
    refuse(
        &mut s,
        "task.inspect",
        json!({"entity": "Digger"}),
        &["no entity with a `task` component is named"],
    );
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "Heap", "jobs": ["dig"]}),
        &["entity 2 (\"Heap\")", "which is not a character"],
    );
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "Digger", "jobs": ["dig", "Dig"]}),
        &["`jobs` holds \"Dig\"", "(nearest: \"dig\")"],
    );
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "Digger", "jobs": ["dig", "dig"]}),
        &["`jobs` names \"dig\" twice"],
    );
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "Digger", "jobs": "dig"}),
        &["`jobs` must be array"],
    );
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "Digger"}),
        &["give `jobs`, `reach_m` or both"],
    );
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "Digger", "reach_m": 9}),
        &["`reach_m` is 9", "from 0.5 to 5 metres"],
    );
    // A worker is refused on anything that is not a character, before anybody is changed.
    refuse(
        &mut s,
        "worker.set",
        json!({"entity": "tag:ore", "jobs": ["dig"]}),
        &["which is not a character"],
    );
    assert!(!has(&mut s, 4, "worker"));
    // Remove keeps an entity that has more than the task.
    let removed = ok(&mut s, "task.remove", json!({"entity": "Ore"}));
    assert_eq!(
        removed["removed"],
        json!({"id": 4, "name": "Ore", "entity": false})
    );
    assert!(s.current_world().entity(EntityId(4)).is_some());
    assert!(!has(&mut s, 4, "task"));
    // An entity that is only a task goes with it.
    let removed = ok(&mut s, "task.remove", json!({"entity": "Heap"}));
    assert_eq!(
        removed["removed"],
        json!({"id": HEAP, "name": "Heap", "entity": true})
    );
    assert!(s.current_world().entity(EntityId(HEAP)).is_none());
}

/// Whether entity `id` carries a component of type `kind`.
fn has(s: &mut Session, id: u64, kind: &str) -> bool {
    let e = ok(s, "entity.get", json!({"id": id}));
    e["components"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["type"] == kind)
}

#[test]
fn a_worker_walks_to_its_task_works_and_raises_task_done_once() {
    fn run(record: &mut Vec<(Value, Value)>) -> (Session, Vec<Value>, Vec<Value>) {
        let mut s = field();
        ok(
            &mut s,
            "worker.set",
            json!({"entity": "tag:diggers", "jobs": ["haul"]}),
        );
        s.run("sim.start", &json!({})).unwrap();
        let mut started = Vec::new();
        let mut done = Vec::new();
        for _ in 0..40 {
            let r = step(&mut s, 1);
            record.push((r["hash"].clone(), r["events"].clone()));
            for e in r["events"].as_array().unwrap() {
                if e["target"] == HEAP {
                    if e["event"] == "task_started" {
                        started.push(e.clone());
                    } else if e["event"] == "task_done" {
                        done.push(e.clone());
                    }
                }
            }
        }
        (s, started, done)
    }
    let mut first = Vec::new();
    let (mut s, started, done) = run(&mut first);
    assert_eq!(started.len(), 1, "{started:?}");
    assert_eq!(
        done.len(),
        1,
        "a task that does not repeat is done once: {done:?}"
    );
    assert_eq!(
        started[0],
        json!({"tick": started[0]["tick"].as_u64().unwrap(), "event": "task_started",
               "who": DIGGER, "target": HEAP, "kind": "haul"})
    );
    // One work of 2 s, in whole ticks, from the tick it began.
    assert_eq!(
        done[0]["tick"].as_u64().unwrap(),
        started[0]["tick"].as_u64().unwrap() + 120
    );
    assert_eq!(done[0]["who"], DIGGER);
    // It stands within its reach of the heap, facing it, and the task is used up.
    let digger = s.current_world().entity(EntityId(DIGGER)).unwrap();
    assert!(
        far(digger.position, 4.0, 0.0) <= 2.0,
        "{:?}",
        digger.position
    );
    let heap = inspected(&mut s, HEAP);
    assert_eq!(heap["done"], true, "{heap}");
    assert_eq!(heap["held_by"], json!([]));
    // The second worker has the job too, and never took the used-up task: it never moved.
    let second = s.current_world().entity(EntityId(SECOND)).unwrap().position;
    assert!(
        (second[2] - 3.0).abs() < 1e-9 && second[0].abs() < 1e-9,
        "{second:?}"
    );
    // The same run gives the same hash and events every half second.
    let mut second_run = Vec::new();
    run(&mut second_run);
    assert_eq!(first, second_run);
}

#[test]
fn a_repeating_task_is_taken_again_and_slots_bound_who_holds_it() {
    // Two slots: both work on it at once, and it is never used up.
    let mut s = field();
    ok(
        &mut s,
        "task.set",
        json!({"entity": "Heap", "repeat": true, "slots": 2, "duration_s": 1}),
    );
    ok(
        &mut s,
        "worker.set",
        json!({"entity": "tag:diggers", "jobs": ["haul"]}),
    );
    s.run("sim.start", &json!({})).unwrap();
    let (_, both) = until(&mut s, 12, |s| {
        let mut c = s.clone();
        inspected(&mut c, HEAP)["held_by"]
            .as_array()
            .is_some_and(|h| h.len() == 2)
    });
    assert!(both, "both work on it at the same time");
    let done = done_by(&mut s, 4);
    assert_eq!(done.len(), 4, "{done:?}");
    assert_eq!(done[0].1, DIGGER);
    assert!(done.iter().any(|(_, who)| *who == SECOND), "{done:?}");
    assert_eq!(inspected(&mut s, HEAP)["done"], false, "never used up");
    // One slot: never two at once, however long it runs.
    let mut s = field();
    ok(
        &mut s,
        "task.set",
        json!({"entity": "Heap", "repeat": true, "duration_s": 1}),
    );
    ok(
        &mut s,
        "worker.set",
        json!({"entity": "tag:diggers", "jobs": ["haul"]}),
    );
    s.run("sim.start", &json!({})).unwrap();
    let mut most = 0;
    let mut done = 0;
    for _ in 0..20 {
        let r = step(&mut s, 1);
        done += about(r["events"].as_array().unwrap(), "task_done", HEAP).len();
        let held = inspected(&mut s, HEAP)["held_by"].as_array().unwrap().len();
        most = most.max(held);
    }
    assert_eq!(most, 1, "one slot");
    assert!(done >= 10, "taken again as long as there is work: {done}");
}

/// How many works of the heap were done during `seconds`.
fn done_in(s: &mut Session, seconds: u32) -> usize {
    let r = step(s, seconds);
    about(r["events"].as_array().unwrap(), "task_done", HEAP).len()
}

#[test]
fn a_changed_task_is_open_again_and_a_trigger_hears_task_done() {
    let mut s = field();
    ok(
        &mut s,
        "worker.set",
        json!({"entity": "Digger", "jobs": ["haul"]}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "hauled", "once": false,
               "when": {"event": "task_done", "target": "Heap"},
               "do": [{"command": "var.set", "params": {"name": "hauled", "add": 1}}]}),
    );
    s.run("sim.start", &json!({})).unwrap();
    assert_eq!(done_by(&mut s, 1).len(), 1);
    assert_eq!(s.current_world().vars["hauled"], VarValue::Number(1.0));
    // Nothing more comes of it: the task is used up.
    assert_eq!(done_in(&mut s, 10), 0);
    assert_eq!(s.current_world().vars["hauled"], VarValue::Number(1.0));
    // Changed: open again, and done a second time.
    ok(
        &mut s,
        "task.set",
        json!({"entity": "Heap", "duration_s": 1}),
    );
    assert_eq!(inspected(&mut s, HEAP)["done"], false);
    // Only the second work is still to come.
    assert_eq!(done_by(&mut s, 1).len(), 1);
    assert_eq!(s.current_world().vars["hauled"], VarValue::Number(2.0));
    // A worker that loses the job lets the task go.
    ok(
        &mut s,
        "worker.set",
        json!({"entity": "Digger", "jobs": []}),
    );
    ok(
        &mut s,
        "task.set",
        json!({"entity": "Heap", "duration_s": 1}),
    );
    assert_eq!(done_in(&mut s, 10), 0, "nobody takes it any more");
    assert_eq!(inspected(&mut s, HEAP)["held_by"], json!([]));
}

// The parapet of `tests/it/steer.rs`: along z = 0, 1.2 m high, with a gate 2 m wide at the
// origin; (x, z, size).
const PARAPET: [(f64, f64, [f64; 3]); 2] = [
    (-32.0, 0.0, [62.0, 1.2, 1.0]),
    (32.0, 0.0, [62.0, 1.2, 1.0]),
];

/// The parapet with its gate, a worker south of it, 20 m east, and a heap north of it 4 m
/// west of the gate's far side: straight on, the wall is in the way.
fn beyond_the_parapet(path: &str) -> Session {
    let mut s = Session::new(World::new("gate", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    );
    for (i, (x, z, size)) in PARAPET.into_iter().enumerate() {
        let name = if i == 0 { "West" } else { "East" };
        run(
            "entity.add",
            json!({"name": name, "position": [x, 0, z],
                   "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}]}),
        );
    }
    run(
        "entity.add",
        json!({"name": "Porter", "at": [20, 16], "components": [
            {"type": "character"},
            {"type": "behaviour", "path": path},
            {"type": "worker", "jobs": ["carry"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Depot", "at": [16, -4], "components": [
            {"type": "task", "kind": "carry", "duration_s": 1}]}),
    );
    s
}

/// How far a point is from the box of `size` centred on (`x`, `z`).
fn clearance(p: [f64; 3], x: f64, z: f64, size: [f64; 3]) -> f64 {
    let dx = ((p[0] - x).abs() - size[0] / 2.0).max(0.0);
    let dz = ((p[2] - z).abs() - size[2] / 2.0).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn a_worker_that_walks_the_mesh_goes_through_the_gate_to_its_task() {
    let mut s = beyond_the_parapet("nav");
    s.run("sim.start", &json!({})).unwrap();
    let depot = s.current_world().find("Depot").unwrap();
    let porter = s.current_world().find("Porter").unwrap();
    let mut through_the_gate = false;
    let mut done = 0;
    for _ in 0..90 * 2 {
        let r = step(&mut s, 1);
        let events = r["events"].as_array().unwrap();
        done += about(events, "task_done", depot.0).len();
        let p = s.current_world().entity(porter).unwrap().position;
        for (x, z, size) in PARAPET {
            assert!(clearance(p, x, z, size) >= 0.1, "in the wall: {p:?}");
        }
        through_the_gate |= p[2].abs() <= 0.6 && p[0].abs() <= 1.0;
        if done > 0 {
            break;
        }
    }
    assert!(through_the_gate, "it never went through the gate");
    assert_eq!(done, 1, "it never finished the work");
    let p = s.current_world().entity(porter).unwrap().position;
    assert!(far(p, 16.0, -4.0) <= 2.0, "{p:?}");
}

#[test]
fn a_task_behind_a_wall_is_stalled_for_a_worker_that_walks_straight() {
    let mut s = beyond_the_parapet("straight");
    s.run("sim.start", &json!({})).unwrap();
    let depot = s.current_world().find("Depot").unwrap().0;
    let porter = s.current_world().find("Porter").unwrap();
    let (events, stalled) = until(&mut s, 60, |s| {
        let mut c = s.clone();
        inspected(&mut c, depot)["stalled_until"].is_u64()
    });
    assert!(stalled, "never stalled");
    assert!(about(&events, "task_done", depot).is_empty());
    let heap = inspected(&mut s, depot);
    assert_eq!(heap["held_by"], json!([]));
    // It ended against the parapet, south of it: in the wall's reach, but never in it.
    let p = s.current_world().entity(porter).unwrap().position;
    assert!(p[2] > 0.5 && p[0] > 10.0, "{p:?}");
}

#[test]
fn a_dug_out_block_opens_the_way_for_a_worker_that_was_stalled() {
    let mut s = Session::new(World::new("seam", 11));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    );
    // A wall without a gate, in three parts: the one in the middle can be dug out.
    for (name, x, size) in [
        ("West", -32.5, 63.0),
        ("Plug", 0.0, 2.0),
        ("East", 32.5, 63.0),
    ] {
        run(
            "entity.add",
            json!({"name": name, "position": [x, 0, 0],
                   "components": [{"type": "shape", "kind": "box", "size": [size, 3, 1], "solid": true}]}),
        );
    }
    run(
        "entity.add",
        json!({"name": "Miner", "at": [0, 8], "components": [
            {"type": "character"},
            {"type": "behaviour", "path": "nav"},
            {"type": "worker", "jobs": ["dig"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Seam", "at": [0, -4], "components": [
            {"type": "task", "kind": "dig", "duration_s": 1}]}),
    );
    s.run("sim.start", &json!({})).unwrap();
    let seam = s.current_world().find("Seam").unwrap().0;
    let miner = s.current_world().find("Miner").unwrap();
    // No way through: the task is stalled.
    let (events, stalled) = until(&mut s, 60, |s| {
        let mut c = s.clone();
        inspected(&mut c, seam)["stalled_until"].is_u64()
    });
    assert!(stalled, "never stalled behind the wall");
    assert!(about(&events, "task_done", seam).is_empty());
    // The block in the middle is dug out: once the stall is over, the worker takes the task
    // again, the way is planned through the gap, and the work is done.
    s.run("entity.remove", &json!({"id": "Plug"})).unwrap();
    let mut through = false;
    let mut done = 0;
    for _ in 0..60 * 2 {
        let r = step(&mut s, 1);
        done += about(r["events"].as_array().unwrap(), "task_done", seam).len();
        let p = s.current_world().entity(miner).unwrap().position;
        through |= p[2].abs() <= 1.0 && p[0].abs() <= 0.7;
        if done > 0 {
            break;
        }
    }
    assert!(through, "it never went through the gap");
    assert_eq!(done, 1, "it never finished the work");
    // Two ways were asked for: one refused, one through the gap.
    let info = s.run("nav.info", &json!({})).unwrap();
    assert!(info["ways"].as_u64().unwrap() >= 2, "{info}");
}
