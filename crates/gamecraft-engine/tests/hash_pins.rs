//! A world without `item`, `magazine` or `container` components hashes as it did before
//! inventories existed (`docs/design/inventory.md`, *Hashes*): the state hashes of three
//! scenarios, pinned from the commit before the inventory was built, and the text of the
//! example document.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::{Session, example_world};
use serde_json::{Value, json};

fn hash_of(r: &Value) -> String {
    r["hash"].as_str().unwrap().to_owned()
}

/// The example world, Scout walking and shooting for a few seconds.
fn walking_and_shooting() -> String {
    walking_and_shooting_in(example_world())
}

fn walking_and_shooting_in(world: gamecraft_world::World) -> String {
    let mut s = Session::new(world);
    s.run("sim.start", &Value::Null).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Scout", "forward": 1, "fire": true}),
    )
    .unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 180})).unwrap())
}

/// A world built by commands: a wall, a second character, a prefab instance, steps in between.
fn built_by_commands() -> String {
    let mut s = Session::new(example_world());
    for (c, p) in [
        (
            "entity.add",
            json!({"name": "Wall", "at": [10, 10], "components": [
                {"type": "shape", "kind": "box", "size": [6, 3, 1]}]}),
        ),
        ("prefab.spawn", json!({"prefab": "marker", "at": [3, 3]})),
        (
            "entity.add",
            json!({"name": "Guard", "at": [12, 14], "components": [
                {"type": "character"}, {"type": "health", "max": 100, "current": 100},
                {"type": "launcher", "magazine": 5}]}),
        ),
    ] {
        s.run(c, &p).unwrap();
    }
    s.run("sim.start", &Value::Null).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Guard", "forward": 1, "yaw_deg": 90}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Late", "at": [1, 1], "components": [
        {"type": "shape", "kind": "box"}]}),
    )
    .unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 60})).unwrap())
}

/// The example world started and not stepped.
fn at_rest() -> String {
    at_rest_in(example_world())
}

fn at_rest_in(world: gamecraft_world::World) -> String {
    let mut s = Session::new(world);
    s.run("sim.start", &Value::Null).unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 1})).unwrap())
}

/// The example world with Scout shooting through several magazines, a reload each, for 15 s.
fn reloading_shooter() -> String {
    let mut s = Session::new(example_world());
    s.run("sim.start", &Value::Null).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Scout", "forward": 1, "fire": true}),
    )
    .unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 900})).unwrap())
}

/// A range with a character that carries a rifle and a sidearm in `weapons` slots and a post
/// with a plain launcher: fires, switches, fires and reloads.
fn carried_weapons() -> String {
    let mut s = Session::new(gamecraft_world::World::new("Range", 5));
    for (c, p) in [
        (
            "terrain.set",
            json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
        ),
        (
            "entity.add",
            json!({"name": "Scout", "at": [0, 0], "components": [
                {"type": "character"},
                {"type": "weapons", "active": 0, "slots": [
                    {"name": "rifle", "launcher": {"muzzle_velocity_mps": 800, "magazine": 12,
                     "ballistic_coefficient": 199.6, "dispersion_mrad": 0.4, "reload_s": 1.5,
                     "fire_modes": ["semi", "auto"], "zeros_m": [100, 200]}},
                    {"name": "sidearm", "switch_s": 0.5,
                     "launcher": {"muzzle_velocity_mps": 360, "magazine": 4, "dispersion_mrad": 0.8}}]}]}),
        ),
        (
            "entity.add",
            json!({"name": "Post", "at": [5, 0], "components": [
                {"type": "launcher", "muzzle_velocity_mps": 120, "dispersion_mrad": 0.3,
                 "magazine": 3}]}),
        ),
    ] {
        s.run(c, &p).unwrap();
    }
    s.run("sim.start", &Value::Null).unwrap();
    for input in [
        json!({"entity": "Scout", "fire_mode": true}),
        json!({"entity": "Scout", "fire": true}),
    ] {
        s.run("sim.input", &input).unwrap();
        s.run("sim.step", &json!({"ticks": 40})).unwrap();
    }
    s.run(
        "sim.input",
        &json!({"entity": "Scout", "weapon": "next", "fire": true}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 90})).unwrap();
    s.run("sim.fire", &json!({"entity": "Post"})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Scout", "weapon": "rifle", "zero_adjust": 1}),
    )
    .unwrap();
    hash_of(&s.run("sim.step", &json!({"ticks": 240})).unwrap())
}

#[test]
fn worlds_with_launchers_and_weapons_hash_as_before_slice_2() {
    // Pinned again on 2026-12-06: in the second world Scout's rounds are still in the air at
    // the end, and since the sway of the sight line they leave along a line that wanders
    // (`docs/design/ballistics.md`, *The sway of the sight line*). The first, read once its
    // rounds are down, hashes as it did: the wander is kept nowhere.
    // Pinned again on 2026-12-26: the example world's Scout has a `collapse` block
    // (`design/death.md`), and the document is in the state hash from the first tick. The
    // second world, built of a bare character, did not move.
    let got = [reloading_shooter(), carried_weapons()];
    assert_eq!(
        got,
        ["abf593eedace6171".to_owned(), "9e9e64a0243acdc7".to_owned()]
    );
}

#[test]
fn worlds_without_inventory_hash_as_before() {
    // Pinned again on 2026-12-26 for the example world's `collapse` block, as above; the
    // pins of 2026-12-06 are what the same plays give without it (the test below).
    let got = [walking_and_shooting(), built_by_commands(), at_rest()];
    assert_eq!(
        got,
        [
            "247b933185c68abe".to_owned(),
            "04639b856f065ecc".to_owned(),
            "cb4e50a25b3625b3".to_owned(),
        ]
    );
}

/// The example world's character has a `collapse` block since 2026-12-25 (`design/death.md`):
/// the block alone is what moved the pins of the example. With the block taken off its
/// character the plays hash as they did on 2026-12-06, and nobody goes down in them.
#[test]
fn the_example_world_hashes_as_before_its_character_could_fall() {
    let bare = || {
        let mut world = example_world();
        let men: Vec<_> = world
            .entities()
            .filter(|e| e.character().is_some())
            .map(|e| e.id)
            .collect();
        for id in men {
            world
                .entity_mut(id)
                .and_then(|e| e.character_mut())
                .unwrap()
                .collapse = None;
        }
        world
    };
    let with = [walking_and_shooting(), at_rest()];
    let without = [walking_and_shooting_in(bare()), at_rest_in(bare())];
    assert_eq!(
        without,
        ["360482d87fceb275".to_owned(), "2b359972d71e274e".to_owned()]
    );
    assert_eq!(
        with,
        ["247b933185c68abe".to_owned(), "cb4e50a25b3625b3".to_owned()]
    );
}
