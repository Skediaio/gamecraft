//! The window's control socket without a window (`gamecraft --control PATH`): the path the
//! window runs between two frames (`gamecraft::control::Control::serve` on a `Game`, a
//! `ControlSocket` underneath), with an agent at the other end of the socket. A window cannot
//! open on a machine without a display, so this stands in for it; the GPU is not here, so the
//! frame `view.screenshot` answers, what it played for `graph.state` and what its frames cost
//! for `view.stats` are a stand-in's too.
//!
//! Native and Unix only.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::control::{Control, LatestFrame, Window};
use gamecraft::game::Game;
use gamecraft_automation::{ControlSocket, Rendered};
use gamecraft_engine::example_world;
use gamecraft_engine::journal::Journal;
use gamecraft_render::locomotion::{LocomotionLayer, LocomotionReport};
use gamecraft_sim::DT;
use gamecraft_world::EntityId;
use gamecraft_world::statemachine::Value as GraphValue;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A transparent PNG of 1 x 1 pixels: the stand-in's frame.
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// A folder of its own under the system's temporary folder.
fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let dir = std::env::temp_dir().join(format!("gamecraft-window-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An agent at the window's socket, on a thread: sends each line of `lines` once the window
/// lets it go (`go`: a token per line, the first at once, each next one after the frames that
/// follow the reply before it), and hands every reply line to the channel.
fn spawn_agent(
    path: &Path,
    lines: Vec<String>,
    go: Receiver<()>,
) -> (Receiver<String>, JoinHandle<()>) {
    let (replies, received) = channel();
    let path = path.to_path_buf();
    let thread = std::thread::spawn(move || {
        let mut stream = UnixStream::connect(&path).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        for line in lines {
            go.recv().unwrap();
            writeln!(stream, "{line}").unwrap();
            stream.flush().unwrap();
            let mut reply = String::new();
            reader.read_line(&mut reply).unwrap();
            assert!(!reply.is_empty(), "the window closed the connection");
            replies.send(reply).unwrap();
        }
    });
    (received, thread)
}

fn request(id: u64, command: &str, params: Value) -> String {
    json!({"id": id, "method": "engine.execute", "params": {"command": command, "params": params}})
        .to_string()
}

/// The window's loop while `agent` is at the socket: the control lines between every two
/// frames, `frames` of them each time round (0: no tick runs in between). The first line is
/// let go at once, the next one only after a round that answered one, and after that round's
/// frames: so a round answers one line at most, whatever the threads' timing (the window
/// answers every line that arrived, in one round), and `frames` frames run between any two
/// lines.
fn run_window(
    control: &mut Control,
    game: &mut Game,
    agent: &JoinHandle<()>,
    frames: u32,
    window: &mut dyn Window,
    out: &mut Vec<u8>,
    go: &Sender<()>,
) {
    let started = Instant::now();
    let _ = go.send(());
    while !agent.is_finished() {
        let answered = control.serve(game, window, out);
        for _ in 0..frames {
            game.frame(DT);
        }
        if answered > 0 {
            let _ = go.send(());
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the agent was not answered in time"
        );
    }
}

/// The stand-in's window: its frame counts in `asked` and is refused the first time (a window
/// that has not drawn yet), then a picture of 1 x 1 pixel; what it played is nothing until it
/// drew a frame, then the player standing in its idle.
struct StandIn {
    asked: Rc<Cell<usize>>,
    scout: Option<EntityId>,
    /// The `reset` of every `view.stats` the control asked for, in their order.
    stats_asked: Rc<RefCell<Vec<bool>>>,
}

impl Window for StandIn {
    fn picture(&mut self, _game: &mut Game) -> Result<Rendered, String> {
        let times = self.asked.get();
        self.asked.set(times + 1);
        if times == 0 {
            Err("the stand-in drew no frame yet".into())
        } else {
            Ok(Rendered {
                png: PNG_1X1.to_vec(),
                info: json!({"view": "third_person", "followed": 1, "time_s": 0.25}),
            })
        }
    }

    fn played(&self) -> BTreeMap<EntityId, LocomotionReport> {
        let mut played = BTreeMap::new();
        if self.asked.get() > 0
            && let Some(scout) = self.scout
        {
            played.insert(
                scout,
                LocomotionReport {
                    machine: "locomotion".to_string(),
                    layers: vec![LocomotionLayer {
                        id: "idle".to_string(),
                        name: "stand idle".to_string(),
                        clip: None,
                        share: 1.0,
                        time_s: 0.0,
                        since_s: 0.25,
                    }],
                    parameters: vec![("speed_mps".to_string(), GraphValue::Number(0.0))],
                    rate: 1.0,
                    fading: None,
                    problems: Vec::new(),
                },
            );
        }
        played
    }

    fn stats(&mut self, _game: &mut Game, reset: bool) -> Result<Value, String> {
        self.stats_asked.borrow_mut().push(reset);
        Ok(json!({"frames": self.asked.get(), "reset_asked": reset}))
    }
}

/// `view.stats` over the socket: the window is asked right before each line that runs it,
/// with the line's `reset`, and its answer is the command's; a wrong `reset` is refused
/// before the window is asked, and a window's game without a frame says so.
#[test]
fn view_stats_over_the_socket_is_the_window_s() {
    let dir = temp_dir();
    let path = dir.join("control.sock");
    let mut game = Game::new(example_world());
    let frame = LatestFrame::new();
    game.set_frame(Box::new(frame.clone()));
    let socket = ControlSocket::listen(&path, || {}).unwrap();
    let mut control = Control::new(frame.clone()).with_socket(socket);
    let mut out = Vec::new();
    let asked = Rc::new(Cell::new(0usize));
    let stats_asked = Rc::new(RefCell::new(Vec::new()));
    let mut window = StandIn {
        asked: asked.clone(),
        scout: None,
        stats_asked: stats_asked.clone(),
    };
    let (let_go, next_go) = channel();
    let (replies, agent) = spawn_agent(
        &path,
        vec![
            request(1, "view.stats", json!({})),
            request(2, "view.stats", json!({"reset": true})),
            request(3, "view.stats", json!({"reset": "later"})),
            request(4, "entity.get", json!({"id": "Scout"})),
        ],
        next_go,
    );
    run_window(
        &mut control,
        &mut game,
        &agent,
        0,
        &mut window,
        &mut out,
        &let_go,
    );
    agent.join().unwrap();
    let got: Vec<Value> = replies
        .iter()
        .map(|r| serde_json::from_str(r.as_str()).unwrap())
        .collect();
    assert_eq!(got.len(), 4, "{got:#?}");
    let by_id = |id: u64| got.iter().find(|r| r["id"] == id).unwrap();
    let first = by_id(1);
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["frames"], 0, "{first}");
    assert_eq!(first["result"]["reset_asked"], false, "{first}");
    let second = by_id(2);
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["result"]["reset_asked"], true, "{second}");
    // Asked once per line that runs it, with that line's `reset`: not for a line whose
    // parameters are refused, and not for any other command.
    assert_eq!(*stats_asked.borrow(), vec![false, true]);
    assert_eq!(asked.get(), 0, "no line asked for a frame");
    let third = by_id(3);
    assert_eq!(third["ok"], false, "{third}");
    assert!(
        third["error"].as_str().unwrap().contains("`reset`"),
        "{third}"
    );
    assert_eq!(by_id(4)["ok"], true, "{}", by_id(4));
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));

    // A window's game without a frame: no statistics, said so.
    let mut bare = Game::new(example_world());
    let reply: Value =
        serde_json::from_str(&bare.control(&request(5, "view.stats", json!({}))).unwrap()).unwrap();
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(
        reply["error"].as_str().unwrap().contains("no window"),
        "{reply}"
    );
}

#[test]
fn an_agent_changes_the_window_s_world_over_the_socket_and_the_journal_replays() {
    let dir = temp_dir();
    let path = dir.join("control.sock");
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    let frame = LatestFrame::new();
    game.set_frame(Box::new(frame.clone()));
    let socket = ControlSocket::listen(&path, || {}).unwrap();
    let mut control = Control::new(frame.clone()).with_socket(socket);
    let mut out = Vec::new();
    let asked = Rc::new(Cell::new(0usize));
    let mut window = StandIn {
        asked: asked.clone(),
        scout: Some(scout),
        stats_asked: Rc::new(RefCell::new(Vec::new())),
    };

    let (let_go, next_go) = channel();
    let (replies, agent) = spawn_agent(
        &path,
        vec![
            request(
                1,
                "entity.add",
                json!({"name": "AgentBox", "at": [3, 3], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
            ),
            request(2, "entity.get", json!({"id": "AgentBox"})),
            request(3, "sim.input", json!({"entity": "Scout", "forward": 1})),
            "not json at all".to_string(),
            // Before any frame: what the window played is nothing, and the command says so.
            request(7, "graph.state", json!({"entity": "Scout"})),
            request(5, "view.screenshot", json!({})),
            request(6, "view.screenshot", json!({})),
            request(8, "graph.state", json!({"entity": "Scout"})),
            request(9, "graph.state", json!({"entity": "AgentBox"})),
        ],
        next_go,
    );
    // Three frames (three ticks) between any two lines the agent sends.
    run_window(
        &mut control,
        &mut game,
        &agent,
        3,
        &mut window,
        &mut out,
        &let_go,
    );
    agent.join().unwrap();
    let got: Vec<Value> = replies
        .iter()
        .map(|r| serde_json::from_str(r.as_str()).unwrap())
        .collect();
    assert_eq!(got.len(), 9, "{got:#?}");
    let by_id = |id: u64| got.iter().find(|r| r["id"] == id).unwrap();
    let refused = got.iter().find(|r| r["id"].is_null()).unwrap();
    assert_eq!(by_id(1)["ok"], true, "{}", by_id(1));
    let id = by_id(1)["result"]["id"].as_u64().unwrap();
    assert_eq!(by_id(2)["result"]["name"], "AgentBox", "{}", by_id(2));
    assert_eq!(by_id(3)["ok"], true, "{}", by_id(3));
    assert_eq!(refused["ok"], false, "{refused}");
    // The frame is taken for the line that asks for it, before the command runs; the first
    // time there is none (an error, not a crash), then there is.
    assert_eq!(asked.get(), 2, "once per line that asks for the frame");
    let first = by_id(5);
    assert_eq!(first["ok"], false, "{first}");
    assert!(
        first["error"]
            .as_str()
            .unwrap()
            .contains("drew no frame yet"),
        "{first}"
    );
    let second = by_id(6);
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["result"]["width"], 1, "{second}");
    assert_eq!(second["result"]["view"], "third_person", "{second}");
    // `graph.state` over the socket: nothing played before a frame, then what the frame
    // played; a box is not a character.
    let none = by_id(7);
    assert_eq!(none["ok"], false, "{none}");
    assert!(
        none["error"]
            .as_str()
            .unwrap()
            .contains("the window's latest frame has not posed `Scout`"),
        "{none}"
    );
    let state = by_id(8);
    assert_eq!(state["ok"], true, "{state}");
    assert_eq!(state["result"]["entity"], scout.0, "{state}");
    assert_eq!(state["result"]["machine"], "locomotion", "{state}");
    assert_eq!(state["result"]["layers"][0]["id"], "idle", "{state}");
    let box_ = by_id(9);
    assert_eq!(box_["ok"], false, "{box_}");
    assert!(
        box_["error"]
            .as_str()
            .unwrap()
            .contains("must be a character"),
        "{box_}"
    );
    // Nothing of the socket goes to the window's stdout.
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    // The window shows the agent's entity in the world the person walks in.
    assert!(game.session().is_playing());
    assert_eq!(
        game.session()
            .current_world()
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .name,
        "AgentBox"
    );

    // The state hash over the socket, with no tick in between: the window runs no frames
    // while this request is answered.
    let (let_go, next_go) = channel();
    let (replies, agent) = spawn_agent(&path, vec![request(7, "sim.state", json!({}))], next_go);
    run_window(
        &mut control,
        &mut game,
        &agent,
        0,
        &mut window,
        &mut out,
        &let_go,
    );
    agent.join().unwrap();
    let state: Value = serde_json::from_str(&replies.iter().next().unwrap()).unwrap();
    assert_eq!(state["ok"], true, "{state}");
    let hash = state["result"]["hash"].as_str().unwrap().to_string();
    let tick = state["result"]["tick"].as_u64().unwrap();
    // Three ticks between each two of the nine lines, one round each: twenty-seven at least
    // in all. (Before, the agent sent its next line as soon as it read a reply, and a loaded
    // runner could hand the window two lines in one round: the test asked for twenty-four and
    // failed at twenty-one.)
    assert!(
        tick >= 27,
        "the window stepped while the agent worked: {tick}"
    );

    // The journal of the bridged session: the window's ticks, the agent's commands and the
    // player's input, replayed to the same hash as the window's state.
    let session = game.session();
    let journal = session.journal().unwrap();
    let end = session.journal_end().unwrap();
    let text = journal.to_json_with_end(Some(&end)).unwrap();
    assert_eq!(end.hash, hash, "the journal ends where the window is");
    let file = Journal::from_json(&text).unwrap();
    let replay = file.replay(None).unwrap();
    assert!(
        replay.divergence.is_none(),
        "{:?}",
        replay.divergence.as_ref().map(|d| &d.message)
    );
    assert_eq!(replay.tick, tick);
    assert_eq!(
        replay.hash, hash,
        "the journal replays to the window's hash"
    );
    assert!(
        file.entries
            .iter()
            .any(|e| e.command == "entity.add" && e.tick > 0),
        "the agent's command is in the journal at its tick"
    );
    assert!(file.entries.iter().any(|e| e.command == "sim.step"));
    drop(control);
    assert!(!path.exists(), "the socket file goes with the window");
    let _ = std::fs::remove_dir_all(&dir);
}
