//! What `query.cover` costs while editing: the shapes and models of the document gathered
//! once between two changes for the questions of a game master or an agent, not once per
//! question (`docs/roadmap.md`, the cost of a command on a running world). The work is
//! counted with `Session::cover_builds` and `gamecraft_world::entity_walks`, never by the
//! clock. The answers are those of a gather for each question alone: every answer is compared
//! with the first answer of a session that sees the same document for the first time, and they
//! follow every edit, undo, redo, a run, what the host hands over, a failed transaction and a
//! run shown through the session.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{EntityId, Heightmap, ModelBounds, ModelBox, World, entity_walks};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// A shrub of the library 2.5 m wide and tall: 4 per metre (`it/concealment.rs`).
const BUSH: &str = "cornus-alba";

/// A flat field by day: the player (blue) at [0, 20] facing north, a red guard at [0, -8]
/// facing south (no launcher: it never fires), a wall 8 m wide and 4 m high between them at
/// [0, 0], a low crate east of the wall and a bush west of it.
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
        json!({"name": "Guard", "at": [0, -8], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Wall", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [8, 4, 1], "solid": true}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "position": [6, 0, -2], "components": [
            {"type": "shape", "kind": "box", "size": [1, 0.5, 1], "solid": true}]}),
    );
    run(
        "entity.add",
        json!({"name": "Bush", "position": [-6, 0, -3], "components": [
            {"type": "plant", "species": BUSH}]}),
    );
    run(
        "objective.add",
        json!({"id": "hold", "title": "Hold the field"}),
    );
    s
}

/// The field with a house of the `mesh` collider between the guard and the player, in place
/// of the wall, with its bounds and without its parts: as a host that has not measured the
/// asset yet leaves it (`it/colliders.rs`).
fn house() -> Session {
    let mut s = field();
    ok(&mut s, "entity.remove", json!({"id": "Wall"}));
    s.set_model_bounds(BTreeMap::from([(
        HOUSE.to_string(),
        ModelBounds {
            min: [-4.0, 0.0, -0.15],
            max: [4.0, 4.0, 0.15],
        },
    )]));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "House", "position": [0, 0, 0], "components": [
            {"type": "model", "asset": HOUSE, "solid": true, "collider": "mesh"}]}),
    );
    s
}

const HOUSE: &str = "models/house.glb";

/// The house's facade: two walls with a doorway between them and a lintel over it.
fn facade_parts() -> Vec<ModelBox> {
    [
        ([-2.5, 2.0, 0.0], [1.5, 2.0, 0.15]),
        ([2.5, 2.0, 0.0], [1.5, 2.0, 0.15]),
        ([0.0, 3.25, 0.0], [1.0, 0.75, 0.15]),
    ]
    .into_iter()
    .map(|(center, half)| ModelBox {
        center,
        half,
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    })
    .collect()
}

/// A hedge of nine segments and a fallen trunk, as `it/ai_cmds.rs` has them, with nothing
/// else: the plants' concealment and the trunk's places, asked for by position.
fn lines() -> Session {
    let mut s = Session::new(World::new("Lines", 9));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    );
    for i in 0..9 {
        ok(
            &mut s,
            "entity.add",
            json!({"name": format!("Hedge {i}"), "at": [i - 16, -3], "components": [
                {"type": "plant", "species": "carpinus-hedge"}]}),
        );
    }
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Log", "position": [15, 0.25, -3], "roll_deg": 90, "components": [
            {"type": "shape", "kind": "cylinder", "size": [0.5, 6, 0.5], "solid": true}]}),
    );
    s
}

/// The town of `tick_walks.rs` with a guard 10 m west of its first runner, facing it: what a
/// game master hovers over while editing a large map. The session, the guard's id and the
/// runner's.
fn town_with_guard(boxes: usize, lots: usize, roads: usize) -> (Session, EntityId, EntityId) {
    let (world, walkers) = crate::tick_walks::town(boxes, lots, roads);
    let runner = walkers[0];
    let at = world.entity(runner).unwrap().position;
    let mut s = Session::new(world);
    let guard = ok(
        &mut s,
        "entity.add",
        json!({
            "name": "Guard",
            "at": [at[0] - 10.0, at[2]],
            "rotation_y_deg": 270,
            "components": [
                {"type": "character"},
                {"type": "health"},
                {"type": "behaviour", "mode": "guard", "team": "red"},
            ],
        }),
    );
    (s, EntityId(guard["id"].as_u64().unwrap()), runner)
}

/// What a host hands over of a document's derived data, as a session's setter.
type HandOver = Box<dyn Fn(&mut Session)>;

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// `query.cover` for the guard of the field, hiding from the player.
fn from_the_guard(s: &mut Session) -> Value {
    ok(
        s,
        "query.cover",
        json!({"entity": "Guard", "threat": "Player"}),
    )
}

/// The heightmap of the field: 33 samples a side over the 256 m field (8 m apart), flat but
/// for a ridge 30 m high from z = -8 m to z = 8 m.
fn ridge() -> Heightmap {
    let side = 33;
    Heightmap::from_samples(side, side, |_, row| {
        let z = -128.0 + f64::from(row) * 8.0;
        if z.abs() <= 8.0 { 30.0 } else { 0.0 }
    })
    .unwrap()
}

/// Makes the field's terrain a heightmap without samples: the ridge's, named by content.
fn heightmap_field(s: &mut Session) {
    ok(
        s,
        "terrain.set",
        json!({
            "kind": "heightmap",
            "cols": 33,
            "rows": 33,
            "content": Heightmap::content_text(ridge().content_hash()),
        }),
    );
}

/// What a gather for this question alone answers on the document `s` shows: the first answer
/// of a session that sees that document for the first time, with the samples the host handed
/// over when there are any (they are not in the document's text). The oracle of every test
/// here: what was kept between two questions answers as a build for the question alone.
fn fresh_build(s: &Session, samples: Option<&Heightmap>, ask: &Value) -> Value {
    let mut fresh = Session::new(s.document().clone());
    if let Some(samples) = samples {
        fresh.set_heightmap(samples.clone()).unwrap();
    }
    assert_eq!(fresh.cover_builds(), 0);
    let answer = ok(&mut fresh, "query.cover", ask.clone());
    assert_eq!(fresh.cover_builds(), 1, "a fresh session gathers once");
    answer
}

/// Asks `s` `ask` and holds its answer against a fresh build's.
fn assert_fresh(s: &mut Session, samples: Option<&Heightmap>, ask: &Value, what: &str) {
    let answer = ok(s, "query.cover", ask.clone());
    assert_eq!(
        answer,
        fresh_build(s, samples, ask),
        "{what}: {}",
        serde_json::to_string_pretty(&answer).unwrap()
    );
}

/// The work oracle (AGENTS.md rule 18): a game master or an agent hovering over characters
/// while editing asks `query.cover` many times between two edits. Ten questions gather the
/// shapes and models of the document once, and the nine after the first walk the world once
/// each (the character's friends), not three times as a gather and an index did.
#[test]
fn ten_questions_while_editing_gather_the_shapes_once() {
    let (mut s, guard, runner) = town_with_guard(3_000, 1_000, 50);
    assert_eq!(s.cover_builds(), 0, "nothing asked, nothing gathered");
    let ask = json!({"entity": guard.0, "threat": runner.0});
    let first = ok(&mut s, "query.cover", ask.clone());
    let before = entity_walks();
    let answers: Vec<Value> = (0..9)
        .map(|_| ok(&mut s, "query.cover", ask.clone()))
        .collect();
    let walked = entity_walks() - before;
    assert_eq!(
        s.cover_builds(),
        1,
        "ten questions while editing gathered the shapes and models of the document {} \
         times; the nine after the first walked the world {walked} times",
        s.cover_builds()
    );
    assert!(
        walked <= 9,
        "the nine questions after the first walked the world {walked} times: at most one \
         each, for its friends"
    );
    assert!(
        first["candidates"].as_array().unwrap().len() >= 3,
        "{first}"
    );
    for answer in &answers {
        assert_eq!(answer, &first);
    }
}

/// The answer is the one of a gather for the question alone, on the document as it stands:
/// by entity and by position, with a wall, a low crate and a bush, and with a hedge and a
/// fallen trunk. The second answer is the first.
#[test]
fn the_answers_are_those_of_a_gather_for_each_question() {
    let mut s = field();
    let asks = [
        json!({"entity": "Guard", "threat": "Player"}),
        json!({"entity": "Guard", "threat": [0, 1.17, 20]}),
        json!({"position": [0, 0, -8], "threat": [0, 1.17, 20], "radius_m": 10}),
        json!({"position": [6, 0, -6], "threat": [0, 1.17, 20], "radius_m": 6}),
    ];
    for ask in &asks {
        let first = ok(&mut s, "query.cover", ask.clone());
        assert_eq!(ok(&mut s, "query.cover", ask.clone()), first, "{ask}");
        assert_fresh(&mut s, None, ask, "the field");
        // The wall hides the guard from the player: the places behind it are cover.
        assert!(
            first["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["protection"] == 1.0 && c["protected_by"].is_u64()),
            "{}",
            serde_json::to_string_pretty(&first).unwrap()
        );
    }
    assert_eq!(s.cover_builds(), 1, "gathered once for the four questions");
    // The hedge and the trunk.
    let mut s = lines();
    let asks = [
        json!({"position": [-6, 0, 0], "threat": [-6, 1.6, -50], "radius_m": 12}),
        json!({"position": [12, 0, 0], "threat": [12, 1.6, -50], "radius_m": 10}),
    ];
    for ask in &asks {
        let first = ok(&mut s, "query.cover", ask.clone());
        assert_fresh(&mut s, None, ask, "the hedge and the trunk");
        assert_eq!(ok(&mut s, "query.cover", ask.clone()), first, "{ask}");
    }
    let hedge = ok(&mut s, "query.cover", asks[0].clone());
    assert!(
        hedge["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["source"] == "hedge" && c["concealment"].as_f64().unwrap() > 0.9),
        "{hedge}"
    );
    let log = ok(&mut s, "query.cover", asks[1].clone());
    assert!(
        log["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["source"] == "trunk" && c["protection"] == 1.0),
        "{log}"
    );
    assert_eq!(s.cover_builds(), 1);
}

/// After an edit the next question reflects it: a wall moved makes other places cover, and
/// each edit costs one gather, whose answer is a fresh build's.
#[test]
fn the_next_question_sees_an_edit() {
    let mut s = field();
    let wall = id_of(&s, "Wall");
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let before = from_the_guard(&mut s);
    assert_fresh(&mut s, None, &ask, "before the edit");
    assert_eq!(s.cover_builds(), 1);
    // The wall 6 m further from the guard.
    ok(
        &mut s,
        "entity.set",
        json!({"id": wall, "position": [0.0, 0.0, 6.0]}),
    );
    let after = from_the_guard(&mut s);
    assert_ne!(after["candidates"], before["candidates"], "{after}");
    assert_fresh(&mut s, None, &ask, "after the edit");
    assert_eq!(s.cover_builds(), 2);
    // Back where it stood: the first answer again.
    ok(
        &mut s,
        "entity.set",
        json!({"id": wall, "position": [0.0, 0.0, 0.0]}),
    );
    assert_eq!(from_the_guard(&mut s), before);
    assert_eq!(s.cover_builds(), 3);
    // A shape removed goes out of the places around it; one added comes in.
    let crate_id = id_of(&s, "Crate");
    ok(&mut s, "entity.remove", json!({"id": crate_id}));
    let without = from_the_guard(&mut s);
    // Its places ranked below the ones listed, so the list is the same: the count is not.
    assert_ne!(without["count"], before["count"], "{without}");
    assert_fresh(&mut s, None, &ask, "without the crate");
    // A bunker between the guard and the wall, 3.5 m ahead of it: its eight places come
    // in (the wall, nearer the player, stays the solid they are protected by).
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Bunker", "position": [0, 0, -5.5], "components": [
            {"type": "shape", "kind": "box", "size": [4, 2.2, 1], "solid": true}]}),
    );
    let bunker = from_the_guard(&mut s);
    assert!(
        bunker["count"].as_u64().unwrap() >= without["count"].as_u64().unwrap() + 8,
        "the bunker's places: {bunker}"
    );
    assert_fresh(&mut s, None, &ask, "with the bunker");
    assert_eq!(s.cover_builds(), 5);
}

/// After `edit.undo`, `edit.redo`, the editor's own undo and its redo, the answer is the one
/// of the document the editor shows, and each is a fresh build's.
#[test]
fn undo_and_redo_are_followed() {
    let mut s = field();
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let open = from_the_guard(&mut s);
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Bunker", "position": [-3, 0, -4], "components": [
            {"type": "shape", "kind": "box", "size": [2, 2, 2], "solid": true}]}),
    );
    let with = from_the_guard(&mut s);
    assert_ne!(with["candidates"], open["candidates"]);
    // The command, then the editor's own method.
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(from_the_guard(&mut s), open);
    assert_fresh(&mut s, None, &ask, "undone");
    ok(&mut s, "edit.redo", json!({}));
    assert_eq!(from_the_guard(&mut s), with);
    assert_fresh(&mut s, None, &ask, "done again");
    s.undo().unwrap();
    assert_eq!(from_the_guard(&mut s), open);
    s.redo().unwrap();
    assert_eq!(from_the_guard(&mut s), with);
    // Undo, then another edit: the redo is gone, the answer follows the edit.
    s.undo().unwrap();
    let bush = id_of(&s, "Bush");
    ok(
        &mut s,
        "entity.set",
        json!({"id": bush, "position": [-2.0, 0.0, -4.0]}),
    );
    let moved = from_the_guard(&mut s);
    assert_fresh(&mut s, None, &ask, "the bush moved");
    assert_ne!(moved["candidates"], open["candidates"]);
    assert!(s.redo().is_err(), "the redo went with the edit");
    // One gather per question over a document that changed (seven), none kept over a change.
    assert_eq!(s.cover_builds(), 7);
}

/// A run lets what was gathered go: it is gathered again for the first question after it,
/// and the answer is the same, as a run without `keep` leaves the document as it was.
#[test]
fn a_run_lets_what_was_gathered_go() {
    let mut s = field();
    let open = from_the_guard(&mut s);
    assert_eq!(s.cover_builds(), 1);
    ok(&mut s, "sim.start", json!({}));
    // While playing the question reads the running world.
    let running = from_the_guard(&mut s);
    assert_eq!(s.cover_builds(), 1, "nothing gathered while playing");
    assert_eq!(running["candidates"], open["candidates"]);
    ok(&mut s, "sim.stop", json!({}));
    assert_eq!(from_the_guard(&mut s), open);
    assert_eq!(s.cover_builds(), 2, "gathered again after the run");
}

/// What a run kept (`sim.stop` with `keep`) is the document, as one undo step: the next
/// question follows it, and `edit.undo` brings back the answer of the document before.
#[test]
fn a_kept_run_is_followed_and_undone() {
    let mut s = field();
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let open = from_the_guard(&mut s);
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Sandbags", "position": [0, 0, -3], "components": [
            {"type": "shape", "kind": "box", "size": [4, 1, 0.6], "solid": true}]}),
    );
    ok(&mut s, "sim.stop", json!({"keep": true}));
    let kept = from_the_guard(&mut s);
    assert_ne!(kept["candidates"], open["candidates"]);
    assert_fresh(&mut s, None, &ask, "the kept run");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(from_the_guard(&mut s), open);
    ok(&mut s, "edit.redo", json!({}));
    assert_eq!(from_the_guard(&mut s), kept);
}

/// 33 samples a side with a ridge: the field's ground comes from the samples the host hands
/// over, which do not change the document's text or its revision. Without them there is no
/// ground; with the ridge in them the places on its near slope are cover the relief gives,
/// gathered again from the samples, and a fresh build's.
#[test]
fn the_question_sees_over_the_samples_the_host_hands_over() {
    let mut s = field();
    // The guard 12 m south of the ridge's foot and the player north of it.
    let (guard, wall) = (id_of(&s, "Guard"), id_of(&s, "Wall"));
    ok(
        &mut s,
        "entity.set",
        json!({"id": guard, "position": [0.0, 0.0, -20.0]}),
    );
    ok(&mut s, "entity.remove", json!({"id": wall}));
    heightmap_field(&mut s);
    let ask = json!({"entity": "Guard", "threat": "Player", "radius_m": 15});
    let without = from_the_guard(&mut s);
    assert_eq!(s.cover_builds(), 1, "gathered without a ground");
    assert!(
        without["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["protection"] == 0.0),
        "flat ground hides nobody: {without}"
    );
    let (revision, text) = (s.revision(), s.document().to_json().unwrap());
    let ridge = ridge();
    s.set_heightmap(ridge.clone()).unwrap();
    assert_eq!(
        (s.revision(), s.document().to_json().unwrap()),
        (revision, text)
    );
    let hidden = from_the_guard(&mut s);
    assert_eq!(
        s.cover_builds(),
        2,
        "gathered again from the samples, the document the same"
    );
    assert!(
        hidden["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["protection"] == 1.0 && c["protected_by"].is_null()),
        "the ridge hides the slope: {hidden}"
    );
    assert_eq!(
        hidden,
        fresh_build(&s, Some(&ridge), &ask),
        "a fresh build's from the same samples"
    );
    assert_eq!(from_the_guard(&mut s), hidden);
    assert_eq!(s.cover_builds(), 2, "kept from question to question");
}

/// The colliders a question hides behind come from what the host hands over too: the box
/// around a house protects until its parts arrive; once they do, its facade protects and the
/// doorway lets the threat see through. Gathered again from the parts, and a fresh build's.
#[test]
fn the_question_sees_the_parts_the_host_hands_over() {
    let mut s = house();
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let house = id_of(&s, "House");
    let bare = from_the_guard(&mut s);
    assert_eq!(s.cover_builds(), 1);
    let protected = |v: &Value| {
        v["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["protected_by"] == house && c["protection"] == 1.0)
    };
    assert!(
        protected(&bare),
        "the box around the house protects: {}",
        serde_json::to_string_pretty(&bare).unwrap()
    );
    let (revision, text) = (s.revision(), s.document().to_json().unwrap());
    s.set_model_parts(
        BTreeMap::from([(HOUSE.to_string(), facade_parts())]),
        BTreeMap::new(),
    );
    let with = from_the_guard(&mut s);
    assert_eq!(
        s.cover_builds(),
        2,
        "gathered again from the parts, the document the same"
    );
    assert!(protected(&with), "behind the facade: {with}");
    assert_ne!(
        with["candidates"], bare["candidates"],
        "the doorway lets the threat see through where the box hid"
    );
    assert_eq!(
        with,
        fresh_build(&s, None, &ask),
        "a fresh build's from the same parts"
    );
    assert_eq!(
        (s.revision(), s.document().to_json().unwrap()),
        (revision, text)
    );
    assert_eq!(from_the_guard(&mut s), with);
    assert_eq!(s.cover_builds(), 2, "kept from question to question");
}

/// What the host hands over of the document's derived data lets what was gathered go, while
/// the document's text and revision stay as they were: every hand-over does, and the answer
/// is gathered again from the document as it is then (the same here: the field has no
/// model, launcher ammunition, marking or effect the hand-overs could change).
#[test]
fn every_hand_over_lets_what_was_gathered_go() {
    let mut s = field();
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let open = from_the_guard(&mut s);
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
        assert_eq!(s.cover_builds(), built as u64 + 1, "{what} gathers nothing");
        assert_eq!(from_the_guard(&mut s), open, "{what}");
        assert_eq!(
            s.cover_builds(),
            built as u64 + 2,
            "gathered again after {what} was handed over"
        );
        assert_fresh(&mut s, None, &ask, what);
    }
    assert_eq!(
        (s.revision(), s.document().to_json().unwrap()),
        (revision, text)
    );
}

/// A transaction that fails leaves the session with the document it showed before, and with
/// the answer of that document: what was gathered inside it is let go.
#[test]
fn a_failed_transaction_lets_go_of_what_was_gathered_inside_it() {
    let mut s = field();
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let open = from_the_guard(&mut s);
    let revision = s.revision();
    let failed = s.transaction(|s| {
        ok(
            s,
            "entity.add",
            json!({"name": "Bunker", "position": [0, 0, -3], "components": [
                {"type": "shape", "kind": "box", "size": [4, 2, 2], "solid": true}]}),
        );
        let inside = from_the_guard(s);
        assert_ne!(inside["candidates"], open["candidates"]);
        assert_eq!(s.cover_builds(), 2);
        Err::<(), _>(gamecraft_engine::CommandError::Failed("no".into()))
    });
    assert!(failed.is_err());
    assert_eq!(
        (s.revision(), s.document().entity_count()),
        (revision, 5),
        "the document is the one before"
    );
    let again = from_the_guard(&mut s);
    assert_eq!(again, open);
    assert_fresh(&mut s, None, &ask, "after the failed transaction");
    assert_eq!(s.cover_builds(), 3, "gathered inside it and after it");
}

/// A host that shows another session's run through its own without ever calling `sim.start`
/// (a client's window, `gamecraft-net`'s `Predictor`) exchanges the run every tick with
/// `swap_running` or `take_running_from`: the session that shows a run from then on lets
/// what it gathered go, and gathers again for its first question as an editor.
#[test]
fn a_shown_run_lets_what_was_gathered_go() {
    let mut shown = field();
    let mut stepped = field();
    ok(&mut stepped, "sim.start", json!({}));
    ok(&mut stepped, "sim.step", json!({"ticks": 2}));
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let open = ok(&mut shown, "query.cover", ask.clone());
    assert_eq!(shown.cover_builds(), 1);
    // Shown the run: the question reads it, and nothing is kept of the document.
    shown.swap_running(&mut stepped);
    assert!(shown.is_playing());
    assert_eq!(
        ok(&mut shown, "query.cover", ask.clone())["candidates"],
        open["candidates"]
    );
    assert_eq!(shown.cover_builds(), 1, "nothing gathered while playing");
    // Back to its own document (the host exchanges the run each tick).
    shown.swap_running(&mut stepped);
    assert!(!shown.is_playing());
    assert_eq!(ok(&mut shown, "query.cover", ask.clone()), open);
    assert_eq!(
        shown.cover_builds(),
        2,
        "gathered again: what was kept went with the run it showed"
    );
    // The same through `take_running_from`, the other leaving the run.
    let mut other = field();
    ok(&mut other, "sim.start", json!({}));
    shown.take_running_from(&mut other);
    assert!(shown.is_playing() && !other.is_playing());
    ok(&mut shown, "sim.stop", json!({}));
    assert_eq!(ok(&mut shown, "query.cover", ask.clone()), open);
    assert_eq!(shown.cover_builds(), 3);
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

/// A copy of the session shares what was gathered: a client's copy (made every tick) answers
/// from it and gathers nothing.
#[test]
fn a_copy_of_the_session_shares_what_was_gathered() {
    let mut s = field();
    let ask = json!({"entity": "Guard", "threat": "Player"});
    let open = from_the_guard(&mut s);
    let mut copy = s.clone();
    assert_eq!(copy.cover_builds(), 1);
    assert_eq!(ok(&mut copy, "query.cover", ask.clone()), open);
    assert_eq!(copy.cover_builds(), 1, "the copy gathered nothing");
    // The copy's own edit is its own: it gathers again, and the first session keeps its
    // answer.
    let wall = id_of(&copy, "Wall");
    ok(
        &mut copy,
        "entity.set",
        json!({"id": wall, "position": [0.0, 0.0, 4.0]}),
    );
    assert_ne!(ok(&mut copy, "query.cover", ask.clone()), open);
    assert_eq!(copy.cover_builds(), 2);
    assert_eq!(from_the_guard(&mut s), open);
    assert_eq!(s.cover_builds(), 1);
}

/// What ten questions while editing count on the big town, for the report: builds, walks
/// and milliseconds.
#[test]
#[ignore = "a bench on the big town: prints the work of ten questions"]
fn counts_on_three_hundred_thousand_entities() {
    let (mut s, guard, runner) = town_with_guard(60_000, 40_000, 300);
    let entities = s.document().entity_count();
    let ask = json!({"entity": guard.0, "threat": runner.0});
    let t = Instant::now();
    let before = entity_walks();
    let first = ok(&mut s, "query.cover", ask.clone());
    let first_walked = entity_walks() - before;
    let first_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let before = entity_walks();
    let answers: Vec<Value> = (0..9)
        .map(|_| ok(&mut s, "query.cover", ask.clone()))
        .collect();
    let next_walked = entity_walks() - before;
    let next_ms = t.elapsed().as_secs_f64() * 1000.0 / 9.0;
    for answer in &answers {
        assert_eq!(answer, &first);
    }
    let ten = s.cover_builds();
    let t = Instant::now();
    ok(
        &mut s,
        "entity.set",
        json!({"id": runner.0, "position": [-2995.0, 0.0, 123.4]}),
    );
    let edit_ms = t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let before = entity_walks();
    let after_edit = ok(&mut s, "query.cover", ask.clone());
    let again_walked = entity_walks() - before;
    let again_ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_ne!(after_edit, first, "the runner moved: another threat point");
    println!(
        "world: {entities} entities; ten query.cover while editing gathered the shapes and \
         models of the document {ten} times"
    );
    println!(
        "  the first question: {first_ms:.0} ms, the world walked {first_walked} times; the \
         next nine: {next_ms:.1} ms each, the world walked {next_walked} times in all"
    );
    println!(
        "  an edit of the runner ({edit_ms:.0} ms), then the first question after it: \
         {again_ms:.0} ms, the world walked {again_walked} times ({} gathers in all)",
        s.cover_builds()
    );
    println!(
        "  the answer: {} candidates, the best {:?}",
        first["count"], first["candidates"][0]
    );

    // For comparison, what a simulation of the document costs to build (what reading the
    // kept simulation would need after every change): the first `gm.sight` on this town.
    let t = Instant::now();
    let before = entity_walks();
    ok(&mut s, "gm.sight", json!({"from": guard.0}));
    println!(
        "  for comparison, the first gm.sight, which builds a simulation of the document: \
         {:.0} ms, the world walked {} times ({} built)",
        t.elapsed().as_secs_f64() * 1000.0,
        entity_walks() - before,
        s.perception_builds()
    );
}
