//! Tasks and workers: the `task` and `worker` components read and written, their defaults
//! left out of the file, and the checks that name the field and the entity
//! (`docs/design/tasks.md`).

use crate::limits::{
    TASK_DURATION_DEFAULT_S, TASK_SLOTS_MAX, WORKER_JOBS_MAX, WORKER_REACH_DEFAULT_M,
};
use crate::task::is_kind_name;
use crate::tests::EXAMPLE_COMPACT;
use crate::{Component, EntityDraft, EntityId, Task, Worker, World};
use serde_json::{Value, json};

/// The example document with two more entities: a `Seam` carrying a task and a `Digger`
/// (a character) carrying a worker.
fn document(task: &str, worker: &str) -> Value {
    let mut v: Value = serde_json::from_str(EXAMPLE_COMPACT).unwrap();
    v["next_entity_id"] = json!(5);
    let entities = v["entities"].as_array_mut().unwrap();
    entities.push(json!({
        "id": 3,
        "name": "Seam",
        "position": [0.0, 0.0, 0.0],
        "components": [serde_json::from_str::<Value>(task).unwrap()],
    }));
    entities.push(json!({
        "id": 4,
        "name": "Digger",
        "position": [2.0, 0.0, 0.0],
        "components": [
            {"type": "character"},
            serde_json::from_str::<Value>(worker).unwrap(),
        ],
    }));
    v
}

fn world_with(task: &str, worker: &str) -> World {
    World::from_value(document(task, worker)).unwrap()
}

/// A component of entity `id` as JSON.
fn component_of(w: &World, id: u64) -> Value {
    let entity = w.entity(EntityId(id)).unwrap();
    let component = entity
        .components
        .iter()
        .find(|c| matches!(c.kind(), "task" | "worker"))
        .unwrap();
    serde_json::to_value(component).unwrap()
}

#[test]
fn a_task_and_a_worker_are_read_from_a_file_and_written_back_with_their_defaults() {
    let w = world_with(
        r#"{"type": "task", "kind": "dig", "duration_s": 4, "repeat": true, "slots": 3}"#,
        r#"{"type": "worker", "jobs": ["dig", "haul"], "reach_m": 2.6}"#,
    );
    w.validate().unwrap();
    assert_eq!(
        component_of(&w, 3),
        json!({"type": "task", "kind": "dig", "duration_s": 4.0, "repeat": true, "slots": 3})
    );
    assert_eq!(
        component_of(&w, 4),
        json!({"type": "worker", "jobs": ["dig", "haul"], "reach_m": 2.6})
    );
    // The file reads back as the same world.
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // The defaults are left out: the duration, the repeat, the slots, the jobs and the reach.
    let w = world_with(
        r#"{"type": "task", "kind": "rest"}"#,
        r#"{"type": "worker"}"#,
    );
    w.validate().unwrap();
    assert_eq!(component_of(&w, 3), json!({"type": "task", "kind": "rest"}));
    assert_eq!(component_of(&w, 4), json!({"type": "worker"}));
    let task = w.entity(EntityId(3)).unwrap().task().unwrap();
    assert_eq!(task.duration_s, TASK_DURATION_DEFAULT_S);
    assert!(!task.repeat);
    assert_eq!(task.slots, 1);
    let worker = w.entity(EntityId(4)).unwrap().worker().unwrap();
    assert!(worker.jobs.is_empty());
    assert_eq!(worker.reach_m, WORKER_REACH_DEFAULT_M);
    // What a worker takes.
    assert!(task.wanted_by(&["rest".to_owned()]));
    assert!(!task.wanted_by(&["dig".to_owned()]));
    assert_eq!(Component::Task(task.clone()).kind(), "task");
    assert_eq!(Component::Worker(worker.clone()).kind(), "worker");
    assert!(Component::KINDS.contains(&"task"));
    assert!(Component::KINDS.contains(&"worker"));
}

#[test]
fn the_constructors_give_the_defaults() {
    let task = Task::of("harvest");
    assert_eq!(task.kind, "harvest");
    assert_eq!(task.duration_s, TASK_DURATION_DEFAULT_S);
    assert!(!task.repeat && task.slots == 1);
    let worker = Worker::of(&["harvest", "haul"]);
    assert_eq!(worker.jobs, ["harvest", "haul"]);
    assert_eq!(worker.reach_m, WORKER_REACH_DEFAULT_M);
    assert_eq!(Worker::default(), Worker::of(&[]));
}

#[test]
fn kind_names_are_short_words_of_small_letters_digits_and_underscores() {
    let longest = "x".repeat(32);
    let too_long = "x".repeat(33);
    for good in ["dig", "haul_2", "a", longest.as_str()] {
        assert!(is_kind_name(good), "{good}");
    }
    for bad in ["", "Dig", "digging out", "dig!", "é", too_long.as_str()] {
        assert!(!is_kind_name(bad), "{bad}");
    }
}

#[test]
fn a_task_or_a_worker_out_of_range_is_refused_naming_its_field() {
    for (task, needle) in [
        (r#"{"type": "task", "kind": ""}"#, "task.kind"),
        (r#"{"type": "task", "kind": "Dig"}"#, "task.kind"),
        (r#"{"type": "task", "kind": "dig out"}"#, "task.kind"),
        (
            r#"{"type": "task", "kind": "dig", "duration_s": -1}"#,
            "task.duration_s",
        ),
        (
            r#"{"type": "task", "kind": "dig", "duration_s": 3601}"#,
            "task.duration_s",
        ),
        (
            r#"{"type": "task", "kind": "dig", "slots": 0}"#,
            "task.slots",
        ),
        (
            r#"{"type": "task", "kind": "dig", "slots": 300}"#,
            "task.slots",
        ),
    ] {
        let e = World::from_value(document(task, r#"{"type": "worker"}"#))
            .err()
            .unwrap_or_else(|| panic!("{task} should be refused"))
            .to_string();
        assert!(e.contains(needle), "{task}: {e}");
        assert!(e.starts_with("entity 3: "), "{task}: {e}");
    }
    for (worker, needle) in [
        (r#"{"type": "worker", "jobs": [""]}"#, "worker.jobs[0]"),
        (
            r#"{"type": "worker", "jobs": ["dig", "dig"]}"#,
            "worker.jobs[1]",
        ),
        (
            r#"{"type": "worker", "jobs": ["dig"], "reach_m": 0.2}"#,
            "worker.reach_m",
        ),
        (
            r#"{"type": "worker", "jobs": ["dig"], "reach_m": 6}"#,
            "worker.reach_m",
        ),
    ] {
        let e = World::from_value(document(r#"{"type": "task", "kind": "dig"}"#, worker))
            .err()
            .unwrap_or_else(|| panic!("{worker} should be refused"))
            .to_string();
        assert!(e.contains(needle), "{worker}: {e}");
        assert!(e.starts_with("entity 4: "), "{worker}: {e}");
    }
    // The caps name the cap and are allowed.
    let slots: Vec<String> = (0..WORKER_JOBS_MAX + 1)
        .map(|i| format!("\"j{i}\""))
        .collect();
    let e = World::from_value(document(
        r#"{"type": "task", "kind": "dig"}"#,
        &format!(r#"{{"type": "worker", "jobs": [{}]}}"#, slots.join(", ")),
    ))
    .unwrap_err()
    .to_string();
    assert!(e.contains(&WORKER_JOBS_MAX.to_string()), "{e}");
    let w = world_with(
        &format!(
            r#"{{"type": "task", "kind": "dig", "duration_s": 0, "slots": {TASK_SLOTS_MAX}}}"#
        ),
        &format!(
            r#"{{"type": "worker", "jobs": [{}], "reach_m": 5}}"#,
            slots[..WORKER_JOBS_MAX].join(", ")
        ),
    );
    w.validate().unwrap();
    // Unknown fields and values of the wrong shape are refused by the reader.
    for (task, worker) in [
        (r#"{"type": "task"}"#, r#"{"type": "worker"}"#),
        (r#"{"type": "task", "kind": 3}"#, r#"{"type": "worker"}"#),
        (
            r#"{"type": "task", "kind": "dig", "time_s": 3}"#,
            r#"{"type": "worker"}"#,
        ),
        (
            r#"{"type": "task", "kind": "dig"}"#,
            r#"{"type": "worker", "jobs": "dig"}"#,
        ),
        (
            r#"{"type": "task", "kind": "dig"}"#,
            r#"{"type": "worker", "reach": 3}"#,
        ),
    ] {
        assert!(
            World::from_value(document(task, worker)).is_err(),
            "{task} {worker}"
        );
    }
}

#[test]
fn a_worker_belongs_to_a_character() {
    // The `Seam` is no character: a worker on it is refused.
    let mut v: Value = serde_json::from_str(EXAMPLE_COMPACT).unwrap();
    v["next_entity_id"] = json!(4);
    v["entities"].as_array_mut().unwrap().push(json!({
        "id": 3,
        "name": "Seam",
        "position": [0.0, 0.0, 0.0],
        "components": [{"type": "worker"}],
    }));
    let e = World::from_value(v).unwrap_err().to_string();
    assert!(e.contains("components.worker"), "{e}");
    assert!(e.contains("`character`"), "{e}");
    // A task on anything is fine: a block, a bed, a store.
    let mut world = World::new("tasks", 1);
    let id = world
        .add_entity(EntityDraft {
            name: "Block".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Task(Task::of("dig"))],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!(world.entity(id).unwrap().task(), Some(&Task::of("dig")));
    // Changed and taken off again.
    world.entity_mut(id).unwrap().task_mut().unwrap().kind = "haul".into();
    assert_eq!(world.entity(id).unwrap().task().unwrap().kind, "haul");
    assert!(world.entity_mut(id).unwrap().worker_mut().is_none());
}
