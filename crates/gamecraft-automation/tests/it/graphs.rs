//! State machines as data through the host (`docs/design/state-machines.md`): a pack's graphs
//! are read with its files and listed with their pack, a broken one refuses the open naming
//! the file and the field, the pictures are handed each graph once by its path in the pack, and
//! `graph.state` says what the pictures play for a character.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, empty_host, err, host_in, ok};
use gamecraft_automation::{Host, Pictures, RenderRequest, Rendered};
use gamecraft_world::{EntityId, HeightField, World, statemachine::Machine};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// A pack's graph that adds a limp to the locomotion: entered when wounded and moving, left
/// when not, held for a moment once entered.
const LIMP: &str = r#"{
    "gamecraft_graph": 1, "id": "limp", "name": "Limp",
    "summary": "A character's locomotion with a limp when wounded.",
    "start": "idle",
    "parameters": [
        {"name": "speed_mps", "kind": "number", "default": 0},
        {"name": "wounded", "kind": "bool", "default": false}
    ],
    "states": [
        {"id": "idle", "clip": "idle"},
        {"id": "walk", "clip": "walk", "fallback": ["idle"], "last_resort": "none",
         "rate": "speed_over_declared", "band": "stand"},
        {"id": "limp", "clip": "limp", "fallback": ["walk", "idle"], "last_resort": "none",
         "rate": "speed_over_declared", "band": "stand", "min_time_s": 1.5}
    ],
    "transitions": [
        {"from": "*", "to": "limp", "when": [
            {"param": "speed_mps", "op": ">=", "value": 0.05},
            {"param": "wounded", "op": "==", "value": true}], "priority": 5},
        {"from": "*", "to": "walk", "when": [{"param": "speed_mps", "op": ">=", "value": 0.05}]},
        {"from": "*", "to": "idle"}
    ]
}"#;

/// A copy of the demo pack with `graphs/limp.json` beside its assets.
fn demo_with_limp(tag: &str, graph: &str) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    fs::create_dir_all(dir.join("demo/graphs")).unwrap();
    fs::write(dir.join("demo/graphs/limp.json"), graph).unwrap();
    let h = host_in(&dir);
    (dir, h)
}

/// A pack's graph is read with its files, listed after the engine's own with its pack, given
/// as its document and checked; a graph named after another id refuses the open.
#[test]
fn a_pack_s_graph_is_read_listed_and_given() {
    let (_dir, mut h) = demo_with_limp("graphs-read", LIMP);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let listed = ok(&mut h, "graph.list", json!({}));
    let graphs = listed["graphs"].as_array().unwrap();
    assert_eq!(
        graphs
            .iter()
            .map(|g| (g["id"].as_str().unwrap(), g["pack"].as_str()))
            .collect::<Vec<_>>(),
        [
            ("limp", Some("assets-demo")),
            ("locomotion", None),
            ("behaviour", None)
        ],
        "{listed}"
    );
    assert_eq!(graphs[0]["states"], 3);
    assert_eq!(graphs[0]["behaviour"], false, "a locomotion graph");
    assert_eq!(
        graphs[2]["behaviour"], true,
        "the engine's own behaviour graph"
    );
    let got = ok(&mut h, "graph.get", json!({"id": "limp"}));
    assert_eq!(got["pack"], "assets-demo");
    assert_eq!(got["machine"]["states"].as_array().unwrap().len(), 3);
    let checked = ok(&mut h, "graph.check", json!({"id": "limp"}));
    assert_eq!(
        checked,
        json!({"valid": true, "errors": [], "warnings": []})
    );
    err(&mut h, "graph.get", json!({"id": "limps"}));

    // A file named after another id than its machine's.
    let other = LIMP.replace("\"limp\"", "\"limping\"");
    let (_dir, mut h) = demo_with_limp("graphs-named", &other);
    let e = err(&mut h, "project.open", json!({"path": "demo"}));
    assert!(e.contains("graphs/limp.json"), "{e}");
    assert!(e.contains("limping"), "{e}");
}

/// A graph with a problem refuses the open with a sentence that names the file, the machine,
/// the state and the field.
#[test]
fn a_broken_graph_refuses_the_open() {
    let broken = LIMP.replace(r#""to": "walk""#, r#""to": "runn""#);
    let (_dir, mut h) = demo_with_limp("graphs-broken", &broken);
    let e = err(&mut h, "project.open", json!({"path": "demo"}));
    assert!(
        e.contains("graphs/limp.json") && e.contains("transitions[1].to `runn`"),
        "{e}"
    );
}

/// Remembers which files it was handed, and says what it wants of a character's locomotion.
struct Keeper {
    given: Rc<RefCell<Vec<(String, usize)>>>,
    says: Option<Value>,
}

impl Pictures for Keeper {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Ok(Rendered {
            png: common::PNG_1X1.to_vec(),
            info: Value::Null,
        })
    }

    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        self.given
            .borrow_mut()
            .push((path.to_string(), bytes.len()));
    }

    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        self.says
            .as_ref()
            .map(|said| json!({"entity": entity.0, "said": said}))
    }
}

/// The pictures are handed every graph of the open project once, by its path in a pack, as a
/// document the renderer reads again.
#[test]
fn the_pictures_are_handed_each_graph_once() {
    let (_dir, h) = demo_with_limp("graphs-handed", LIMP);
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
        says: None,
    }));
    ok(&mut h, "project.open", json!({"path": "demo"}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    let graphs: Vec<&(String, usize)> = got
        .iter()
        .filter(|(p, _)| p.starts_with("graphs/"))
        .collect();
    assert_eq!(graphs.len(), 1, "{got:?}");
    assert_eq!(graphs[0].0, "graphs/limp.json");
    // The engine's own needs no file: the renderer has it.
    assert!(!got.iter().any(|(p, _)| p == "graphs/locomotion.json"));
}

/// A window's frame in tests, saying what it is told of a character's locomotion, or nothing.
struct WindowFrame(Rc<RefCell<Option<Value>>>);

impl gamecraft_automation::Frame for WindowFrame {
    fn frame(&mut self) -> Result<Rendered, String> {
        Err("the window has not drawn a frame yet".into())
    }

    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        self.0
            .borrow()
            .as_ref()
            .map(|said| json!({"entity": entity.0, "said": said}))
    }
}

/// `graph.state` says what the pictures play, or what a window's latest frame played; without
/// either, before a picture or a frame, or for what is not a character, it says why it cannot.
#[test]
fn graph_state_says_what_the_pictures_play() {
    let (_dir, h) = demo_with_limp("graphs-state", LIMP);
    let mut bare = h;
    ok(&mut bare, "project.open", json!({"path": "demo"}));
    let e = err(&mut bare, "graph.state", json!({"entity": "Walker"}));
    assert!(e.contains("no pictures"), "{e}");
    assert!(e.contains("--bridge"), "{e}");

    let mut h = bare.with_pictures(Box::new(Keeper {
        given: Rc::new(RefCell::new(Vec::new())),
        says: None,
    }));
    let e = err(&mut h, "graph.state", json!({"entity": "Walker"}));
    assert!(e.contains("have not posed"), "{e}");

    let mut h = h.with_pictures(Box::new(Keeper {
        given: Rc::new(RefCell::new(Vec::new())),
        says: Some(json!({"machine": "locomotion", "layers": [{"id": "walk", "share": 1.0}]})),
    }));
    let out = ok(&mut h, "graph.state", json!({"entity": "Walker"}));
    assert_eq!(out["said"]["machine"], "locomotion");
    assert!(out["entity"].as_u64().unwrap() > 0);

    // Hostile parameters.
    let e = err(&mut h, "graph.state", json!({}));
    assert!(e.contains("`entity`"), "{e}");
    let e = err(&mut h, "graph.state", json!({"entity": 999999}));
    assert!(e.contains("no entity has the id 999999"), "{e}");
    let e = err(&mut h, "graph.state", json!({"entity": "Crate 1"}));
    assert!(e.contains("must be a character"), "{e}");
    let e = err(
        &mut h,
        "graph.state",
        json!({"entity": "Walker", "id": "limp"}),
    );
    assert!(e.contains("`id`"), "{e}");
}

/// A window's own frames answer `graph.state` through the host's frame hook, with the JSON the
/// pictures give and words of its own; a frame that knows nothing says so.
#[test]
fn graph_state_is_answered_by_a_window_s_latest_frame() {
    let (_dir, h) = demo_with_limp("graphs-state-window", LIMP);
    let mut window = h.with_frame(Box::new(WindowFrame(Rc::new(RefCell::new(None)))));
    ok(&mut window, "project.open", json!({"path": "demo"}));
    let e = err(&mut window, "graph.state", json!({"entity": "Walker"}));
    assert!(
        e.contains("the window's latest frame has not posed `Walker`"),
        "{e}"
    );
    let said: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
    let mut window = window.with_frame(Box::new(WindowFrame(said.clone())));
    *said.borrow_mut() =
        Some(json!({"machine": "locomotion", "layers": [{"id": "walk", "share": 1.0}]}));
    let out = ok(&mut window, "graph.state", json!({"entity": "Walker"}));
    assert_eq!(out["said"]["machine"], "locomotion");
    assert!(out["entity"].as_u64().unwrap() > 0);
    let e = err(&mut window, "graph.state", json!({"entity": "Crate 1"}));
    assert!(e.contains("must be a character"), "{e}");
    let e = err(&mut window, "graph.state", json!({}));
    assert!(e.contains("`entity`"), "{e}");
}

/// A host in a window answers `graph.state` from its frame, even where it has pictures too:
/// the frame is what the person saw, and a picture's renderer poses apart. Without a window the
/// pictures answer as before; a frame that knows nothing is not answered over by the pictures,
/// so the answer is always of one frame or of none.
#[test]
fn graph_state_prefers_a_window_s_frame_over_the_pictures() {
    let (_dir, mut h) = demo_with_limp("graphs-state-both", LIMP);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let keeper = |said: &str| Keeper {
        given: Rc::new(RefCell::new(Vec::new())),
        says: Some(json!(said)),
    };
    // Pictures alone: they answer, as before.
    let mut h = h.with_pictures(Box::new(keeper("pictures")));
    let out = ok(&mut h, "graph.state", json!({"entity": "Walker"}));
    assert_eq!(out["said"], "pictures");
    // A window from now on: its frame says, though the pictures could too.
    let said: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(Some(json!("frame"))));
    let mut h = h.with_frame(Box::new(WindowFrame(said.clone())));
    let out = ok(&mut h, "graph.state", json!({"entity": "Walker"}));
    assert_eq!(out["said"], "frame", "the window's frame is asked first");
    assert!(out["entity"].as_u64().unwrap() > 0);
    // The frame knows nothing: it says so, and the pictures do not stand in for it.
    *said.borrow_mut() = None;
    let e = err(&mut h, "graph.state", json!({"entity": "Walker"}));
    assert!(
        e.contains("the window's latest frame has not posed `Walker`"),
        "{e}"
    );
}

/// `graph.state {graph: "behaviour"}` says, without pictures, what the simulation runs a
/// character's behaviour on: the engine's own graph while nothing else is handed over, the
/// state it is in, what it was fed; while not playing there is no state; for what is not a
/// character with a behaviour, or another graph, it says why it cannot.
#[test]
fn graph_state_says_what_the_simulation_runs_a_behaviour_on() {
    let mut h = empty_host();
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Guard", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "launcher", "rate_s": 1},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0}]}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Crate", "at": [5, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
    );
    let guard = ok(&mut h, "entity.get", json!({"id": "Guard"}))["id"]
        .as_u64()
        .unwrap();
    // Not playing: the machine it will run, and no state.
    let out = ok(
        &mut h,
        "graph.state",
        json!({"entity": "Guard", "graph": "behaviour"}),
    );
    assert_eq!(out["entity"], guard);
    assert_eq!(out["graph"], "behaviour");
    assert_eq!(out["machine"], "behaviour");
    assert_eq!(out["own"], true);
    assert_eq!(out["layers"], json!([]));
    assert_eq!(out["parameters"], Value::Null);

    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 2}));
    let out = ok(
        &mut h,
        "graph.state",
        json!({"entity": "Guard", "graph": "behaviour"}),
    );
    assert_eq!(out["machine"], "behaviour");
    let layers = out["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 1, "a behaviour is in one state");
    assert_eq!(layers[0]["id"], "guard");
    assert_eq!(layers[0]["clip"], "guard", "what it does");
    assert_eq!(layers[0]["share"], 1.0);
    assert!(layers[0]["since_s"].as_f64().unwrap() > 0.0);
    assert_eq!(out["parameters"]["mode"], 2.0);
    assert_eq!(out["parameters"]["enemy"], false);
    assert_eq!(out["rate"], 1.0);
    assert_eq!(out["fading"], Value::Null);
    assert_eq!(out["problems"], json!([]));
    assert_eq!(out["refused"], Value::Null);
    // The document did not change, and no pictures were needed.
    assert!(out.get("said").is_none());

    // Not a character with a behaviour, or another graph.
    let e = err(
        &mut h,
        "graph.state",
        json!({"entity": "Crate", "graph": "behaviour"}),
    );
    assert!(e.contains("must be a character"), "{e}");
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Walker", "at": [9, 0], "components": [{"type": "character"}]}),
    );
    let e = err(
        &mut h,
        "graph.state",
        json!({"entity": "Walker", "graph": "behaviour"}),
    );
    assert!(e.contains("has none"), "{e}");
    let e = err(
        &mut h,
        "graph.state",
        json!({"entity": "Guard", "graph": "limp"}),
    );
    assert!(e.contains("`graph` must be one of \"behaviour\""), "{e}");
    let e = err(
        &mut h,
        "graph.state",
        json!({"entity": "Guard", "graph": 5}),
    );
    assert!(e.contains("`graph`"), "{e}");
}

/// The machine the host hands over is the file's, read again: the same document.
#[test]
fn the_handed_graph_is_the_file_s() {
    let (_dir, h) = demo_with_limp("graphs-document", LIMP);
    // The pictures keep the bytes this time.
    type Kept = Rc<RefCell<Vec<(String, Vec<u8>)>>>;
    let given: Kept = Rc::new(RefCell::new(Vec::new()));
    struct Bytes(Kept);
    impl Pictures for Bytes {
        fn render(
            &mut self,
            _world: &World,
            _heights: Option<&HeightField>,
            _view_revision: u64,
            _request: &RenderRequest,
        ) -> Result<Rendered, String> {
            Ok(Rendered {
                png: common::PNG_1X1.to_vec(),
                info: Value::Null,
            })
        }
        fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
            self.0.borrow_mut().push((path.to_string(), bytes));
        }
    }
    let mut h = h.with_pictures(Box::new(Bytes(given.clone())));
    ok(&mut h, "project.open", json!({"path": "demo"}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let (_, bytes) = given
        .borrow()
        .iter()
        .find(|(p, _)| p == "graphs/limp.json")
        .cloned()
        .unwrap();
    let machine = Machine::parse(std::str::from_utf8(&bytes).unwrap(), "handed").unwrap();
    assert_eq!(machine.id, "limp");
    assert_eq!(machine.transitions.len(), 3);
    assert_eq!(
        machine.to_json(),
        ok(&mut h, "graph.get", json!({"id": "limp"}))["machine"]
    );
}

/// A pack's graph of one state, with nothing to leave it by.
const POST: &str = r#"{
    "gamecraft_graph": 1, "id": "post", "name": "Post", "start": "guard",
    "states": [{"id": "guard", "clip": "guard"}]
}"#;

/// The graph as the pack has it after an update: it stands idle, which is another state hash.
const POST_CHANGED: &str = r#"{
    "gamecraft_graph": 1, "id": "post", "name": "Post", "start": "watch",
    "states": [{"id": "watch", "clip": "idle"}]
}"#;

/// A project `game` in `dir` whose pack has the graph `post`, open and edited: a man without a
/// behaviour.
fn game_with_post(dir: &TempDir) -> Host {
    let mut h = host_in(dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    let man = json!({"name": "Man", "at": [0, 0], "components": [{"type": "character"}]});
    ok(&mut h, "terrain.set", json!({"kind": "flat"}));
    ok(&mut h, "entity.add", man);
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    fs::create_dir_all(dir.join("game/graphs")).unwrap();
    fs::write(dir.join("game/graphs/post.json"), POST).unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    h
}

/// Gives the man a behaviour that decides with `graph`.
fn guard(h: &mut Host, graph: &str) {
    let behaviour = json!({"type": "behaviour", "mode": "guard", "graph": graph});
    ok(
        h,
        "entity.set_component",
        json!({"id": "Man", "component": behaviour}),
    );
}

/// Twenty ticks, the man on the pack's graph as a script puts him there, and ten more.
fn play_to_the_post(h: &mut Host) {
    ok(h, "sim.start", json!({}));
    ok(h, "sim.step", json!({"ticks": 20}));
    guard(h, "post");
    ok(h, "sim.step", json!({"ticks": 10}));
    let state = ok(
        h,
        "graph.state",
        json!({"entity": "Man", "graph": "behaviour"}),
    );
    assert_eq!(state["machine"], "post", "{state}");
}

fn hash_now(h: &mut Host) -> Value {
    ok(h, "sim.state", json!({}))["hash"].clone()
}

/// A run in which a character was put on a pack's graph is saved and loaded, plays on as it
/// would have, is saved and loaded again, and its journal replays from the file alone.
#[test]
fn a_save_of_a_man_on_a_pack_s_graph_loads_and_plays_on_the_same() {
    let dir = TempDir::new("graphs-save");
    let mut h = game_with_post(&dir);
    play_to_the_post(&mut h);
    let saved = ok(&mut h, "sim.save", json!({"path": "one.json"}));
    // On, with a change of the running world: it puts every behaviour on its graph again.
    let on = |h: &mut Host| {
        ok(h, "environment.set", json!({"mist": 0.5}));
        ok(h, "sim.step", json!({"ticks": 10}));
        hash_now(h)
    };
    let straight = on(&mut h);
    let loaded = ok(&mut h, "sim.load", json!({"path": "one.json"}));
    assert_eq!(loaded["hash"], saved["hash"]);
    assert_eq!(on(&mut h), straight);
    ok(&mut h, "sim.save", json!({"path": "two.json"}));
    ok(&mut h, "sim.load", json!({"path": "two.json"}));
    assert_eq!(hash_now(&mut h), straight);

    ok(&mut h, "journal.save", json!({"path": "run.json"}));
    let text = fs::read_to_string(dir.join("run.json")).unwrap();
    let journal = gamecraft_engine::journal::Journal::from_json(&text).unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(json!(replay.hash), straight);
}

/// The pack changed its graph after the save: the run is played on the graph it had, also
/// where the running world changes after the load, and also when it is saved again.
#[test]
fn a_save_keeps_its_graph_when_the_pack_has_another_now() {
    let dir = TempDir::new("graphs-save-changed");
    let mut h = game_with_post(&dir);
    play_to_the_post(&mut h);
    ok(&mut h, "sim.save", json!({"path": "one.json"}));
    ok(&mut h, "environment.set", json!({"mist": 0.5}));
    ok(&mut h, "sim.step", json!({"ticks": 10}));
    let straight = hash_now(&mut h);

    for changed in [Some(POST_CHANGED), None] {
        let file = dir.join("game/graphs/post.json");
        match changed {
            Some(text) => fs::write(&file, text).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        let mut h = host_in(&dir);
        ok(&mut h, "project.open", json!({"path": "game"}));
        ok(&mut h, "sim.start", json!({}));
        ok(&mut h, "sim.load", json!({"path": "one.json"}));
        ok(&mut h, "environment.set", json!({"mist": 0.5}));
        ok(&mut h, "sim.step", json!({"ticks": 10}));
        assert_eq!(hash_now(&mut h), straight);
        ok(
            &mut h,
            "sim.save",
            json!({"path": "two.json", "overwrite": true}),
        );
        ok(&mut h, "sim.load", json!({"path": "two.json"}));
        assert_eq!(hash_now(&mut h), straight);
        // A new run is on what the pack says now.
        ok(&mut h, "sim.stop", json!({}));
        ok(&mut h, "sim.start", json!({}));
        guard(&mut h, "post");
        ok(&mut h, "sim.step", json!({"ticks": 1}));
        let state = ok(
            &mut h,
            "graph.state",
            json!({"entity": "Man", "graph": "behaviour"}),
        );
        let now = if changed.is_some() { "watch" } else { "guard" };
        assert_eq!(state["layers"][0]["id"], now, "{state}");
        assert_eq!(state["machine"] == "post", changed.is_some(), "{state}");
    }
}

/// A save written before saves held the packs' graphs loads as it did, and one of a run on a
/// pack's graph, which no engine could load, loads while the pack still has that graph; when it
/// has another, the refusal says what is the matter.
#[test]
fn a_save_without_graphs_still_loads() {
    let dir = TempDir::new("graphs-save-old");
    let mut h = game_with_post(&dir);
    let file = dir.join("game/saves/village/old.json");
    let make_old = || {
        let mut save: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        save["journal"].as_object_mut().unwrap().remove("graphs");
        fs::write(&file, save.to_string()).unwrap();
    };
    // A run on the engine's own graph, of a game whose pack replaces that one since.
    ok(&mut h, "sim.start", json!({}));
    guard(&mut h, "");
    ok(&mut h, "sim.step", json!({"ticks": 5}));
    ok(&mut h, "sim.save", json!({"path": "old.json"}));
    make_old();
    let own = POST.replace("\"post\"", "\"behaviour\"");
    fs::write(dir.join("game/graphs/behaviour.json"), own).unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "game"}));
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.load", json!({"path": "old.json"}));
    fs::remove_file(dir.join("game/graphs/behaviour.json")).unwrap();

    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "game"}));
    play_to_the_post(&mut h);
    let saved = ok(
        &mut h,
        "sim.save",
        json!({"path": "old.json", "overwrite": true}),
    );
    make_old();
    let loaded = ok(&mut h, "sim.load", json!({"path": "old.json"}));
    assert_eq!(loaded["hash"], saved["hash"]);
    ok(&mut h, "sim.save", json!({"path": "new.json"}));
    ok(&mut h, "sim.load", json!({"path": "new.json"}));

    fs::write(dir.join("game/graphs/post.json"), POST_CHANGED).unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "game"}));
    ok(&mut h, "sim.start", json!({}));
    let e = err(&mut h, "sim.load", json!({"path": "old.json"}));
    assert!(
        e.contains("does not hold the packs' graphs") && e.contains("changed since"),
        "{e}"
    );
    assert_eq!(ok(&mut h, "sim.state", json!({}))["tick"], 0, "as it was");
}

/// A journal's graphs are checked as a pack's file is: a broken one refuses the save.
#[test]
fn a_broken_graph_in_a_save_is_refused() {
    let dir = TempDir::new("graphs-save-broken");
    let mut h = game_with_post(&dir);
    play_to_the_post(&mut h);
    let mut save = ok(&mut h, "sim.save", json!({}));
    save["journal"]["graphs"][0]["machine"]["start"] = json!("gone");
    let e = err(&mut h, "sim.load", json!({"save": save}));
    assert!(e.contains("graphs[0]") && e.contains("gone"), "{e}");
}

/// The kinds of road marking a pack gives: a run that names one is saved and loaded, and the
/// world that plays on still knows the kind; its journal replays from the file alone.
#[test]
fn a_save_of_a_road_with_a_pack_s_marking_loads_and_keeps_the_kind() {
    let dir = TempDir::new("markings-save");
    let mut h = game_with_post(&dir);
    fs::write(
        dir.join("game/markings.json"),
        r#"{"markings": [{"id": "tram", "width_m": 0.3}]}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 2}));
    ok(
        &mut h,
        "road.add",
        json!({"points": [[-20, 0], [20, 0]], "width_m": 6, "markings": [{"kind": "tram"}]}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 2}));
    let saved = ok(&mut h, "sim.save", json!({"path": "road.json"}));
    let loaded = ok(&mut h, "sim.load", json!({"path": "road.json"}));
    assert_eq!(loaded["hash"], saved["hash"]);
    assert!(
        h.session().current_world().marking_kind("tram").is_some(),
        "the running world lost the pack's marking"
    );
    ok(&mut h, "journal.save", json!({"path": "run.json"}));
    let text = fs::read_to_string(dir.join("run.json")).unwrap();
    let journal = gamecraft_engine::journal::Journal::from_json(&text).unwrap();
    assert_eq!(journal.replay(None).unwrap().divergence, None);
}
