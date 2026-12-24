//! What `gm.sight` costs while editing: one simulation of the document for the game master's
//! questions between two changes, not one per question (`docs/roadmap.md`, the cost of a
//! command on a running world), and no walk of the world per question: its characters are the
//! simulation's bodies and its things a list of the simulation, as while playing. The work is
//! counted with `Session::perception_builds` and `gamecraft_world::entity_walks`, never by
//! the clock. The answers are those a simulation built for each question gave (pinned here
//! before the session kept one), and follow every edit, undo, redo, a run and what the host
//! hands over.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_sim::Sim;
use gamecraft_sim::perception::{thing_kind, things_visited};
use gamecraft_world::{Entity, EntityId, Heightmap, World, entity_walks};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// A flat field by day: the player (blue) at [0, 20] facing north, a red guard at [0, -20]
/// facing south (no launcher: it aims but never fires), a red patrol at [30, -20] that sees
/// only 5 m, a low crate at [3, 0] and an objective; as `game_master.rs` has it.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, 20], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100},
            {"type": "launcher"}, {"type": "tags", "tags": ["player", "team:blue"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Guard", "at": [0, -20], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Patrol", "at": [30, -20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "team": "red", "view_range_m": 5,
             "route": [[30, -20], [30, -40]]},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "at": [3, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 0.5, 1], "solid": true}]}),
    );
    run(
        "objective.add",
        json!({"id": "hold", "title": "Hold the field"}),
    );
    s
}

/// The town of `tick_walks.rs` with a guard 10 m west of its first runner, facing it: what a
/// game master hovers over while editing a large map. The guard's id.
fn town_with_guard(boxes: usize, lots: usize, roads: usize) -> (Session, EntityId) {
    let (world, walkers) = crate::tick_walks::town(boxes, lots, roads);
    let runner = world.entity(walkers[0]).unwrap().position;
    let mut s = Session::new(world);
    let guard = ok(
        &mut s,
        "entity.add",
        json!({
            "name": "Guard",
            "at": [runner[0] - 10.0, runner[2]],
            "rotation_y_deg": 270,
            "components": [
                {"type": "character"},
                {"type": "health"},
                {"type": "behaviour", "mode": "guard", "team": "red"},
            ],
        }),
    );
    (s, EntityId(guard["id"].as_u64().unwrap()))
}

/// `id` and kind of everything a looker sees in `entities`, in their order.
fn kinded<'a>(entities: impl Iterator<Item = &'a Entity>) -> Vec<(EntityId, &'static str)> {
    entities
        .filter_map(|e| thing_kind(e).map(|kind| (e.id, kind)))
        .collect()
}

/// On the town, through the build the session makes of a document (`Sim::with_ground` of it
/// and its ground: the same simulation the session keeps while editing, as the engine's own
/// test of `gm_cmds.rs` says): the characters of the document are the simulation's bodies, the
/// same entities field for field, and the simulation's things are what a search of the
/// document gives, in id order and with the same kinds. So a question that reads the
/// simulation answers what a search of the document answered.
#[test]
fn the_town_s_characters_and_things_are_the_simulation_s() {
    let (s, _guard) = town_with_guard(3_000, 1_000, 50);
    let sim = Sim::with_ground(s.document().clone(), s.current_ground()).unwrap();
    let searched: Vec<&Entity> = s
        .document()
        .entities()
        .filter(|e| e.character().is_some())
        .collect();
    let bodies: Vec<EntityId> = sim.bodies().map(|(id, _)| id).collect();
    assert_eq!(bodies, searched.iter().map(|e| e.id).collect::<Vec<_>>());
    // The eight runners and the guard.
    assert_eq!(bodies.len(), 9);
    for id in &bodies {
        assert_eq!(
            sim.world().entity(*id),
            s.document().entity(*id),
            "entity {id}: the simulation's world and the document differ"
        );
    }
    let listed = kinded(sim.things());
    assert_eq!(listed, kinded(s.document().entities()));
    // The blocks, the five houses of every lot, two gates and a switch a runner, four yards.
    assert_eq!(listed.len(), 3_000 + 5 * 1_000 + 8 * 3 + 4);
}

/// What a host hands over of a document's derived data, as a session's setter.
type HandOver = Box<dyn Fn(&mut Session)>;

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// The id of the entity called `name` in the document.
fn id_of(s: &Session, name: &str) -> u64 {
    s.document()
        .entities()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no entity called {name}"))
        .id
        .0
}

/// `gm.sight` from the character `id`.
fn sight(s: &mut Session, id: u64) -> Value {
    ok(s, "gm.sight", json!({"from": id}))
}

/// A wall between the guard and the player of [`field`], 8 m wide and 4 m high at [0, 0].
fn wall(s: &mut Session) -> Value {
    ok(
        s,
        "entity.add",
        json!({"name": "Wall", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [8, 4, 1], "solid": true}]}),
    )
}

fn ids(list: &Value) -> Vec<u64> {
    list.as_array()
        .unwrap_or_else(|| panic!("not a list of entities: {list}"))
        .iter()
        .map(|v| v["id"].as_u64().unwrap())
        .collect()
}

/// The work oracle (AGENTS.md rule 18): a game master hovering over characters while editing
/// asks `gm.sight` many times between two edits. Ten questions build one simulation of the
/// document, and the nine after the first walk the world never: their characters are the
/// simulation's bodies and their things a list of the simulation, as while playing
/// ([`crate::tick_walks::gm_sight_does_not_walk_the_world`]).
#[test]
fn ten_questions_while_editing_build_one_simulation() {
    let (mut s, guard) = town_with_guard(3_000, 1_000, 50);
    assert_eq!(s.perception_builds(), 0, "nothing asked, nothing built");
    let first = sight(&mut s, guard.0);
    let before = entity_walks();
    let answers: Vec<Value> = (0..9).map(|_| sight(&mut s, guard.0)).collect();
    let walked = entity_walks() - before;
    assert_eq!(
        s.perception_builds(),
        1,
        "ten questions while editing built {} simulations of the document; the nine after \
         the first walked the world {walked} times",
        s.perception_builds()
    );
    assert_eq!(
        walked, 0,
        "the nine questions after the first walked the world {walked} times: none, the \
         characters come from the bodies and the things from a list of the simulation"
    );
    // The guard sees the runner ten metres east of it, and the gate and the switch by it.
    assert_eq!(first["characters"].as_array().unwrap().len(), 1, "{first}");
    assert!(ids(&first["entities"]).len() >= 3, "{first}");
    for answer in &answers {
        assert_eq!(answer, &first);
    }
}

/// Most things a question may look at on the town: twice the share of the `things` that a
/// square of the sight range around the eye, grown by two cells of the simulation's grid on
/// every side, holds when they stand evenly over the town (they do: `tick_walks::town`), and
/// a few. A bound that follows from the range and the density, never from the number of
/// things alone.
fn most_visited(things: usize, range_m: f64) -> u64 {
    let side = 2.0 * range_m + 4.0 * gamecraft_sim::index::CELL_M;
    let share = (side * side) / (crate::tick_walks::SIZE_M * crate::tick_walks::SIZE_M);
    (2.0 * things as f64 * share).ceil() as u64 + 64
}

/// The work oracle for what is left of a question (AGENTS.md rule 18): it looks at the
/// things in the cells its sight range covers, not at every thing of the world. On the town
/// of 8 028 things the guard sees 300 m: a question while editing and one while playing each
/// look at the couple of hundred around it at most. A question that measured every thing against
/// the eye looked at 8 028.
#[test]
fn a_question_looks_at_the_things_around_the_eye() {
    let (mut s, guard) = town_with_guard(3_000, 1_000, 50);
    let things = 3_000 + 5 * 1_000 + 8 * 3 + 4;
    let first = sight(&mut s, guard.0);
    let range = first["range_m"].as_f64().unwrap();
    assert_eq!(range, 300.0, "{first}");
    let most = most_visited(things, range);
    assert!(most < 200, "the bound is a small share of the town: {most}");
    let before = things_visited();
    let again = sight(&mut s, guard.0);
    let visited = things_visited() - before;
    assert_eq!(again, first);
    println!("a question while editing looked at {visited} of the {things} things");
    assert!(
        visited <= most,
        "a question while editing looked at {visited} of the {things} things; the cells its \
         {range} m cover hold {most} at most"
    );
    // While playing, after the runners ran: the same bound, the things the ticks moved (none
    // here) and the same entities.
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 10}));
    let before = things_visited();
    let playing = sight(&mut s, guard.0);
    let visited = things_visited() - before;
    assert_eq!(playing["entities"], first["entities"], "{playing}");
    println!("a question while playing looked at {visited} of the {things} things");
    assert!(
        visited <= most,
        "a question while playing looked at {visited} of the {things} things; the cells its \
         {range} m cover hold {most} at most"
    );
}

/// What `gm.sight` answered while editing on 2026-12-21, when it built a simulation of the
/// document for every question: the three lookers of the field, and the guard once a wall
/// stands between it and the player.
fn pinned() -> [Value; 4] {
    [
        // The guard, facing the player 40 m north of it; the crate between them.
        json!({
            "characters": [
                {
                    "distance_m": 40.0,
                    "down": false,
                    "enemy": true,
                    "id": 1,
                    "name": "Player",
                    "team": "blue",
                    "under_water_m": 0.0,
                    "visibility": 1.0,
                },
            ],
            "entities": [
                {
                    "distance_m": 20.27,
                    "id": 4,
                    "kind": "shape",
                    "name": "Crate",
                },
            ],
            "eye": [
                0.0,
                1.65,
                -20.0,
            ],
            "facing_deg": 180.0,
            "fov_deg": 120.0,
            "from": 2,
            "light": 1.0,
            "looking_deg": 180.0,
            "name": "Guard",
            "range_m": 300.0,
            "revealed": false,
            "visibility_m": null,
        }),
        // The player, facing the guard and the patrol.
        json!({
            "characters": [
                {
                    "distance_m": 40.0,
                    "down": false,
                    "enemy": true,
                    "id": 2,
                    "name": "Guard",
                    "team": "red",
                    "under_water_m": 0.0,
                    "visibility": 1.0,
                },
                {
                    "distance_m": 50.0,
                    "down": false,
                    "enemy": true,
                    "id": 3,
                    "name": "Patrol",
                    "team": "red",
                    "under_water_m": 0.0,
                    "visibility": 1.0,
                },
            ],
            "entities": [
                {
                    "distance_m": 20.27,
                    "id": 4,
                    "kind": "shape",
                    "name": "Crate",
                },
            ],
            "eye": [
                0.0,
                1.65,
                20.0,
            ],
            "facing_deg": 0.0,
            "fov_deg": 120.0,
            "from": 1,
            "light": 1.0,
            "looking_deg": 0.0,
            "name": "Player",
            "range_m": 300.0,
            "revealed": false,
            "visibility_m": null,
        }),
        // The patrol, which sees 5 m: nothing.
        json!({
            "characters": [],
            "entities": [],
            "eye": [
                30.0,
                1.65,
                -20.0,
            ],
            "facing_deg": 0.0,
            "fov_deg": 120.0,
            "from": 3,
            "light": 1.0,
            "looking_deg": 0.0,
            "name": "Patrol",
            "range_m": 5.0,
            "revealed": false,
            "visibility_m": null,
        }),
        // The guard once a wall stands between it and the player: the wall, not the player.
        json!({
            "characters": [],
            "entities": [
                {
                    "distance_m": 20.0,
                    "id": 5,
                    "kind": "shape",
                    "name": "Wall",
                },
            ],
            "eye": [
                0.0,
                1.65,
                -20.0,
            ],
            "facing_deg": 180.0,
            "fov_deg": 120.0,
            "from": 2,
            "light": 1.0,
            "looking_deg": 180.0,
            "name": "Guard",
            "range_m": 300.0,
            "revealed": false,
            "visibility_m": null,
        }),
    ]
}

/// The answers are those of a simulation built for the question alone, as JSON: the session
/// keeps one simulation of the document from question to question, and it is never stepped,
/// so the second answer of each is the first, and both are what a build per question gave.
#[test]
fn the_answers_are_those_of_a_simulation_built_for_each_question() {
    let mut s = field();
    let guard = id_of(&s, "Guard");
    let player = id_of(&s, "Player");
    let patrol = id_of(&s, "Patrol");
    let mut pairs: Vec<[Value; 2]> = Vec::new();
    for from in [guard, player, patrol] {
        pairs.push([sight(&mut s, from), sight(&mut s, from)]);
    }
    wall(&mut s);
    pairs.push([sight(&mut s, guard), sight(&mut s, guard)]);
    assert_eq!(pairs.len(), pinned().len());
    for ([answer, again], expected) in pairs.into_iter().zip(pinned()) {
        assert_eq!(again, answer, "the second answer is the first");
        assert_eq!(
            answer,
            expected,
            "{}",
            serde_json::to_string_pretty(&answer).unwrap()
        );
    }
    // One build for the field as it was, one after the wall: none for a question in between.
    assert_eq!(s.perception_builds(), 2);
}

/// After an edit the next question reflects it: a runner moved out of the guard's sight, and
/// a wall added hides it; each edit costs one build.
#[test]
fn the_next_question_sees_an_edit() {
    let (mut s, guard) = town_with_guard(50, 10, 2);
    let seen = sight(&mut s, guard.0);
    let runner = EntityId(seen["characters"][0]["id"].as_u64().unwrap());
    assert_eq!(s.perception_builds(), 1);
    // Moved 10 m behind the guard, which faces east: out of its sight.
    ok(
        &mut s,
        "entity.set",
        json!({"id": runner.0, "position": [-3020.0, 0.0, 123.4]}),
    );
    let after = sight(&mut s, guard.0);
    assert_eq!(after["characters"], json!([]), "{after}");
    assert_eq!(s.perception_builds(), 2);
    // Back where it stood: seen again, from a simulation built once more.
    ok(
        &mut s,
        "entity.set",
        json!({"id": runner.0, "position": [-3000.0, 0.0, 123.4]}),
    );
    let back = sight(&mut s, guard.0);
    assert_eq!(back["characters"], seen["characters"], "{back}");
    assert_eq!(s.perception_builds(), 3);
    // A wall between them hides the runner, and the wall itself is a thing the guard sees.
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "at": [-3005.0, 123.4], "components": [
            {"type": "shape", "kind": "box", "size": [1, 4, 8], "solid": true}]}),
    );
    let walled = sight(&mut s, guard.0);
    assert_eq!(walled["characters"], json!([]), "{walled}");
    assert_eq!(walled["entities"][0]["name"], "Wall", "{walled}");
    assert_eq!(s.perception_builds(), 4);
}

/// After `edit.undo`, `edit.redo`, the editor's own undo and its redo, the answer is the one
/// of the document the editor shows: with the wall, without it, with it again, and so on.
#[test]
fn undo_and_redo_are_followed() {
    let mut s = field();
    let player = id_of(&s, "Player");
    let guard = id_of(&s, "Guard");
    let open = sight(&mut s, guard);
    assert_eq!(ids(&open["characters"]), vec![player], "{open}");
    let with_wall = {
        wall(&mut s);
        sight(&mut s, guard)
    };
    assert_eq!(with_wall["characters"], json!([]), "{with_wall}");
    let wall = id_of(&s, "Wall");
    assert!(ids(&with_wall["entities"]).contains(&wall), "{with_wall}");
    // The command, then the editor's own method.
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(sight(&mut s, guard), open);
    ok(&mut s, "edit.redo", json!({}));
    assert_eq!(sight(&mut s, guard), with_wall);
    s.undo().unwrap();
    assert_eq!(sight(&mut s, guard), open);
    s.redo().unwrap();
    assert_eq!(sight(&mut s, guard), with_wall);
    // Undo, then another edit than the wall: the redo is gone, the answer follows.
    s.undo().unwrap();
    assert_eq!(sight(&mut s, guard), open);
    ok(
        &mut s,
        "entity.set",
        json!({"id": player, "position": [0.0, 0.0, -10.0]}),
    );
    let near = sight(&mut s, guard);
    assert_eq!(ids(&near["characters"]), vec![player], "{near}");
    assert_ne!(
        near["characters"][0]["distance_m"],
        open["characters"][0]["distance_m"]
    );
    assert!(s.redo().is_err(), "the redo went with the edit");
    // One build per question since the start (eight), none kept over a change of the document.
    assert_eq!(s.perception_builds(), 8);
}

/// A run lets the kept simulation go: it is built again for the first question after it, and
/// is the same, as a run without `keep` leaves the document as it was.
#[test]
fn a_run_lets_the_kept_simulation_go() {
    let mut s = field();
    let player = id_of(&s, "Player");
    let guard = id_of(&s, "Guard");
    let open = sight(&mut s, guard);
    assert_eq!(s.perception_builds(), 1);
    ok(&mut s, "sim.start", json!({}));
    // While playing the question reads the running world.
    assert_eq!(ids(&sight(&mut s, guard)["characters"]), vec![player]);
    ok(&mut s, "sim.stop", json!({}));
    assert_eq!(sight(&mut s, guard), open);
    assert_eq!(s.perception_builds(), 2, "built again after the run");
}

/// What a run kept (`sim.stop` with `keep`) is the document, as one undo step: the next
/// question follows it, and `edit.undo` brings back the answer of the document before.
#[test]
fn a_kept_run_is_followed_and_undone() {
    let mut s = field();
    let player = id_of(&s, "Player");
    let guard = id_of(&s, "Guard");
    let open = sight(&mut s, guard);
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "entity.set",
        json!({"id": player, "position": [0.0, 0.0, -10.0]}),
    );
    ok(&mut s, "sim.stop", json!({"keep": true}));
    let kept = sight(&mut s, guard);
    assert_eq!(kept["characters"][0]["distance_m"], 10.0, "{kept}");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(sight(&mut s, guard), open);
    ok(&mut s, "edit.redo", json!({}));
    assert_eq!(sight(&mut s, guard), kept);
}

/// The ground the question sees over comes from the samples the host hands over, which do
/// not change the document's text or its revision: before them there is no ground and the
/// guard sees the player; with a ridge in them the kept simulation is let go and the ridge
/// hides the player.
#[test]
fn the_question_sees_over_the_samples_the_host_hands_over() {
    let mut s = field();
    let player = id_of(&s, "Player");
    let guard = id_of(&s, "Guard");
    // 33 samples a side over the 256 m field (8 m apart), flat but for a ridge 30 m high
    // from z = -8 m to z = 8 m: the guard (z = -20) and the player (z = 20) stand on flat
    // ground on either side of it.
    let side = 33;
    let ridge = Heightmap::from_samples(side, side, |_, row| {
        let z = -128.0 + f64::from(row) * 8.0;
        if z.abs() <= 8.0 { 30.0 } else { 0.0 }
    })
    .unwrap();
    ok(
        &mut s,
        "terrain.set",
        json!({
            "kind": "heightmap",
            "cols": side,
            "rows": side,
            "content": Heightmap::content_text(ridge.content_hash()),
        }),
    );
    let without = sight(&mut s, guard);
    assert_eq!(ids(&without["characters"]), vec![player], "{without}");
    assert_eq!(s.perception_builds(), 1, "built without a ground");
    let (revision, text) = (s.revision(), s.document().to_json().unwrap());
    s.set_heightmap(ridge).unwrap();
    assert_eq!(
        (s.revision(), s.document().to_json().unwrap()),
        (revision, text)
    );
    let hidden = sight(&mut s, guard);
    assert_eq!(
        s.perception_builds(),
        2,
        "built again from the samples, the document the same"
    );
    assert_eq!(
        hidden["characters"],
        json!([]),
        "the ridge is between them: {hidden}"
    );
    assert_eq!(sight(&mut s, guard), hidden);
    assert_eq!(s.perception_builds(), 2, "kept from question to question");
}

/// What the host hands over of the document's derived data lets the kept simulation go,
/// while the document's text and revision stay as they were: every hand-over does, and the
/// answer is built again from the document as it is then (the same here: the field has no
/// model, launcher ammunition, marking or effect the hand-overs could change).
#[test]
fn every_hand_over_lets_the_kept_simulation_go() {
    let mut s = field();
    let guard = id_of(&s, "Guard");
    let open = sight(&mut s, guard);
    let (revision, text) = (s.revision(), s.document().to_json().unwrap());
    let hand_overs: [(&str, HandOver); 12] = [
        (
            "the models' bounds",
            Box::new(|s| s.set_model_bounds(BTreeMap::new())),
        ),
        (
            "the models' collision parts",
            Box::new(|s| s.set_model_parts(BTreeMap::new(), BTreeMap::new())),
        ),
        (
            "the models' hulls",
            Box::new(|s| s.set_model_hulls(BTreeMap::new())),
        ),
        (
            "the models' meshes",
            Box::new(|s| s.set_model_meshes(BTreeMap::new())),
        ),
        (
            "the models' decompositions",
            Box::new(|s| s.set_model_decompositions(BTreeMap::new())),
        ),
        (
            "the models' default colliders",
            Box::new(|s| s.set_model_defaults(BTreeMap::new())),
        ),
        (
            "the models' sockets",
            Box::new(|s| s.set_model_sockets(BTreeMap::new())),
        ),
        (
            "the clips",
            Box::new(|s| s.set_model_clips(gamecraft_world::ModelClips::default())),
        ),
        (
            "the models' nodes",
            Box::new(|s| s.set_model_nodes(gamecraft_world::Nodes::default())),
        ),
        (
            "the ammunition",
            Box::new(|s| s.set_ammo_catalog(Vec::new())),
        ),
        (
            "the markings",
            Box::new(|s| s.set_marking_catalog(Vec::new())),
        ),
        (
            "the effects",
            Box::new(|s| s.set_effect_presets(Vec::new())),
        ),
    ];
    for (built, (what, hand_over)) in hand_overs.into_iter().enumerate() {
        hand_over(&mut s);
        assert_eq!(
            s.perception_builds(),
            built as u64 + 1,
            "{what} builds nothing"
        );
        assert_eq!(sight(&mut s, guard), open, "{what}");
        assert_eq!(
            s.perception_builds(),
            built as u64 + 2,
            "built again after {what} was handed over"
        );
    }
    assert_eq!(
        (s.revision(), s.document().to_json().unwrap()),
        (revision, text)
    );
}

/// A transaction that fails leaves the session with the document it showed before, and with
/// the answer of that document: what was kept inside it is let go.
#[test]
fn a_failed_transaction_lets_go_of_what_was_kept_inside_it() {
    let mut s = field();
    let player = id_of(&s, "Player");
    let guard = id_of(&s, "Guard");
    let open = sight(&mut s, guard);
    let revision = s.revision();
    let failed = s.transaction(|s| {
        wall(s);
        assert_eq!(sight(s, guard)["characters"], json!([]));
        Err::<(), _>(gamecraft_engine::CommandError::Failed("no".into()))
    });
    assert!(failed.is_err());
    assert_eq!(
        (s.revision(), s.document().entity_count()),
        (revision, 4),
        "the document is the one before"
    );
    let again = sight(&mut s, guard);
    assert_eq!(ids(&again["characters"]), vec![player], "{again}");
    assert_eq!(again, open);
    assert_eq!(
        s.perception_builds(),
        3,
        "built inside the transaction and after it"
    );
}

/// What ten questions while editing count on the big town, for the report: builds and walks.
#[test]
#[ignore = "a bench on the big town: prints the work of ten questions"]
fn counts_on_three_hundred_thousand_entities() {
    let (mut s, guard) = town_with_guard(60_000, 40_000, 300);
    let entities = s.document().entity_count();
    let t = Instant::now();
    let before = entity_walks();
    let first = sight(&mut s, guard.0);
    let first_walked = entity_walks() - before;
    let first_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let before = entity_walks();
    let answers: Vec<Value> = (0..9).map(|_| sight(&mut s, guard.0)).collect();
    let next_walked = entity_walks() - before;
    let next_ms = t.elapsed().as_secs_f64() * 1000.0 / 9.0;
    let before = things_visited();
    let one_more = sight(&mut s, guard.0);
    let visited = things_visited() - before;
    assert_eq!(one_more, first);
    let things = 60_000 + 5 * 40_000 + 8 * 3 + 4;
    let most = most_visited(things, first["range_m"].as_f64().unwrap());
    for answer in &answers {
        assert_eq!(answer, &first);
    }
    println!(
        "world: {entities} entities; ten gm.sight while editing built {} simulations of the \
         document",
        s.perception_builds()
    );
    println!(
        "  the first question: {first_ms:.0} ms, the world walked {first_walked} times; the \
         next nine: {next_ms:.1} ms each, the world walked {next_walked} times in all"
    );
    println!(
        "  a question looked at {visited} of the {things} things (the cells its range covers \
         hold {most} at most)"
    );
    // The part of a question that changed, in one sitting, on the simulation the session
    // builds of the document: every thing measured against the eye, as a question did, and
    // the things the cells give for its range, measured the same way.
    let sim = Sim::with_ground(s.document().clone(), s.current_ground()).unwrap();
    let eye = [
        first["eye"][0].as_f64().unwrap(),
        first["eye"][1].as_f64().unwrap(),
        first["eye"][2].as_f64().unwrap(),
    ];
    let range = first["range_m"].as_f64().unwrap();
    let within = |e: &Entity| {
        let to = gamecraft_sim::aim::aim_point(e);
        let (dx, dy, dz) = (to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]);
        (dx * dx + dy * dy + dz * dz).sqrt() <= range
    };
    const ROUNDS: usize = 20;
    let t = Instant::now();
    let mut every = 0;
    for _ in 0..ROUNDS {
        every = sim.things().filter(|e| within(e)).count();
    }
    let every_ms = t.elapsed().as_secs_f64() * 1000.0 / ROUNDS as f64;
    let t = Instant::now();
    let mut near = 0;
    for _ in 0..ROUNDS {
        near = sim.things_near(eye, range).filter(|e| within(e)).count();
    }
    let near_ms = t.elapsed().as_secs_f64() * 1000.0 / ROUNDS as f64;
    assert_eq!(near, every);
    println!(
        "  finding the {every} things within {range} m: {every_ms:.3} ms over every thing, \
         {near_ms:.3} ms over the things of the cells"
    );
    println!("{}", serde_json::to_string_pretty(&first).unwrap());
    assert!(
        visited <= most,
        "a question looked at {visited} of the {things} things; the cells its range covers \
         hold {most} at most"
    );
}
