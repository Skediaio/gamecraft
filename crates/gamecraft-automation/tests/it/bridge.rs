//! The control channel of the window (native, Unix): its socket speaks the JSON-lines protocol
//! one connection at a time, and the bridge (`gamecraft-cli mcp --bridge`) runs the MCP tools
//! on the window's session through it. `view.screenshot` is the window's frame, which only a
//! window has.
//!
//! The window here is a host answered by a thread (`common::window`): the real window runs the
//! same `rpc::handle_line` between two of its frames (`apps/gamecraft/src/control.rs`).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::window::{StubWindow, stale_socket};
use common::*;
use gamecraft_automation::socket::ControlSocket;
use gamecraft_automation::{Bridge, Host, MAX_REQUEST_BYTES, Rendered, base64, mcp, rpc};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Cursor, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The window's loop, as the real window runs it between two frames: answers every line that
/// arrived from `host`, until `done`.
fn window(socket: &mut ControlSocket, host: &mut Host, done: &impl Fn() -> bool) {
    while !done() {
        let mut answered = false;
        while let Some(request) = socket.take_line() {
            let reply = match request.line() {
                Ok(line) => rpc::handle_line(host, line),
                Err(why) => Some(json!({"id": null, "ok": false, "error": why}).to_string()),
            };
            request.answer(reply);
            answered = true;
        }
        if !answered {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// An agent at the end of a connection to the window.
struct Agent {
    stream: UnixStream,
    reader: BufReader<UnixStream>,
    next_id: u64,
}

impl Agent {
    fn connect(path: &Path) -> Agent {
        let stream = UnixStream::connect(path).unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        Agent {
            stream,
            reader,
            next_id: 1,
        }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.stream, "{line}").unwrap();
        self.stream.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        assert!(!line.is_empty(), "the window closed the connection");
        serde_json::from_str(&line).unwrap()
    }

    /// One request with the next id, and its reply.
    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"id": id, "method": method, "params": params}).to_string());
        self.receive()
    }
}

/// Runs `agent` at a connection of the window while the window answers it.
fn with_window(
    socket: &mut ControlSocket,
    host: &mut Host,
    agent: impl FnOnce(&mut Agent) + Send + 'static,
) {
    let path = socket.path().to_path_buf();
    let agent = std::thread::spawn(move || {
        let mut at_the_window = Agent::connect(&path);
        agent(&mut at_the_window);
    });
    window(socket, host, &|| agent.is_finished());
    agent.join().unwrap();
}

#[test]
fn the_socket_takes_the_protocol_one_connection_at_a_time() {
    let dir = TempDir::new("control-socket");
    let path = dir.join("window.sock");
    let mut socket = ControlSocket::listen(&path, || {}).unwrap();
    assert_eq!(socket.path(), path);
    let mut host = host();
    with_window(&mut socket, &mut host, |agent| {
        agent.send(
            r#"{"id": 1, "method": "engine.execute", "params": {"command": "entity.add", "params": {"name": "AgentBox", "at": [3, 3], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}}}"#,
        );
        // A blank line gets no reply: the next reply is to the request after it.
        agent.send("   ");
        let added = agent.receive();
        assert_eq!(added["id"], 1, "{added}");
        assert_eq!(added["ok"], true, "{added}");
        agent.send(
            r#"{"id": 2, "method": "engine.execute", "params": {"command": "entity.get", "params": {"id": "AgentBox"}}}"#,
        );
        let got = agent.receive();
        assert_eq!(got["id"], 2, "a blank line got no reply: {got}");
        assert_eq!(got["ok"], true, "{got}");
        assert_eq!(got["result"]["name"], "AgentBox", "{got}");
        assert_eq!(got["result"]["id"], added["result"]["id"], "{got}");
        let long = json!({
            "id": 3,
            "method": "engine.execute",
            "params": {"command": "world.set", "params": {"name": "x".repeat(MAX_REQUEST_BYTES)}}
        })
        .to_string();
        agent.send(&long);
        let too_long = agent.receive();
        assert_eq!(too_long["ok"], false, "{too_long}");
        assert!(
            too_long["error"].as_str().unwrap().contains("longer than"),
            "{too_long}"
        );
        assert_eq!(
            agent.call(
                "engine.execute",
                json!({"command": "world.inspect", "params": {"entities": false}})
            )["ok"],
            true,
            "the line after a refused one is still read"
        );
    });
    // The next connection is served once the one before it closed.
    with_window(&mut socket, &mut host, |agent| {
        let got = agent.call(
            "engine.execute",
            json!({"command": "entity.get", "params": {"id": "AgentBox"}}),
        );
        assert_eq!(
            got["result"]["name"], "AgentBox",
            "the window kept its session: {got}"
        );
    });
}

#[test]
fn a_socket_path_belongs_to_one_window() {
    let dir = TempDir::new("one-window");
    let path = dir.join("window.sock");
    let first = ControlSocket::listen(&path, || {}).unwrap();
    let error = ControlSocket::listen(&path, || {}).unwrap_err();
    assert!(
        error.contains("another window") && error.contains("window.sock"),
        "{error}"
    );
    drop(first);
    assert!(!path.exists(), "the socket file goes with its window");
    let _again = ControlSocket::listen(&path, || {}).unwrap();
    drop(_again);
    // A socket file a crashed window left behind is taken over.
    let stale = stale_socket("stale-socket");
    assert!(stale.exists());
    let taken = ControlSocket::listen(&stale, || {}).unwrap();
    drop(taken);
    assert!(!stale.exists());
}

#[test]
fn the_bridge_names_a_missing_window_a_closed_one_and_a_bad_command() {
    let dir = TempDir::new("bridge");
    let missing = dir.join("none.sock");
    let mut bridge = Bridge::new(&missing);
    assert_eq!(bridge.path(), missing);
    let error = bridge
        .call("engine.execute", json!({"command": "world.inspect"}))
        .unwrap_err();
    assert!(
        error.contains("--control") && error.contains("none.sock"),
        "{error}"
    );
    let stale = stale_socket("bridge-stale");
    let mut bridge = Bridge::new(&stale);
    let error = bridge
        .call("engine.execute", json!({"command": "world.inspect"}))
        .unwrap_err();
    assert!(error.contains("--control"), "{error}");

    // A window: its session answers, and a bad command gets the window's own sentence.
    let window = StubWindow::start(host, "bridge-window");
    let mut bridge = Bridge::new(&window.path);
    let scout = bridge
        .call(
            "engine.execute",
            json!({"command": "entity.get", "params": {"id": "Scout"}}),
        )
        .unwrap();
    assert_eq!(scout["name"], "Scout", "{scout}");
    let error = bridge
        .call(
            "engine.execute",
            json!({"command": "entity.gett", "params": {"id": "Scout"}}),
        )
        .unwrap_err();
    assert!(
        error.contains("entity.gett") && error.contains("did you mean"),
        "{error}"
    );
    let list = bridge
        .call("engine.commands", json!({"brief": true, "filter": "sim."}))
        .unwrap();
    assert!(list["commands"].as_array().unwrap().len() >= 3, "{list}");

    // A window that closes in the middle of a request.
    let dying = StubWindow::start_with(host, "bridge-dying", Some(1), true);
    let mut bridge = Bridge::new(&dying.path);
    let error = bridge
        .call("engine.execute", json!({"command": "world.inspect"}))
        .unwrap_err();
    assert!(
        error.contains("closed") && error.contains("--control"),
        "{error}"
    );
    dying.close();
}

fn call(id: u64, name: &str, arguments: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
}

fn text(reply: &Value) -> String {
    let content = reply["result"]["content"].as_array().unwrap();
    content
        .iter()
        .find(|b| b["type"] == "text")
        .map(|b| b["text"].as_str().unwrap().to_string())
        .expect("a text block")
}

fn converse_over(bridge: &mut Bridge, messages: &[Value]) -> Vec<Value> {
    let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
    let mut output = Vec::new();
    mcp::serve_bridge(bridge, Cursor::new(input.into_bytes()), &mut output).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn mcp_over_the_bridge_runs_the_window_s_commands() {
    let frame = json!({"view": "third_person", "followed": 3, "time_s": 0.5});
    let window = StubWindow::start(move || host_with_frame(host(), frame), "mcp-bridge");
    let mut bridge = Bridge::new(&window.path);
    let replies = converse_over(
        &mut bridge,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            call(3, "command_list", json!({"brief": true, "filter": "sim."})),
            call(
                4,
                "command_run",
                json!({"id": "entity.add", "params": {"name": "AgentBox", "at": [3, 3], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}}),
            ),
            call(
                5,
                "command_run",
                json!({"id": "entity.get", "params": {"id": "AgentBox"}}),
            ),
            call(
                6,
                "command_run",
                json!({"id": "entity.gett", "params": {"id": "AgentBox"}}),
            ),
            call(
                7,
                "command_batch",
                json!({"steps": [
                    {"id": "entity.set", "params": {"id": "AgentBox", "name": "Big agent box"}},
                    {"id": "entity.gett", "params": {"id": "Big agent box"}}
                ]}),
            ),
            call(8, "doc_inspect", json!({"entities": false})),
            call(9, "doc_render_preview", json!({})),
            call(
                10,
                "doc_render_preview",
                json!({"camera": {"position": [0, 50, 50], "target": [0, 0, 0]}}),
            ),
            json!({"jsonrpc": "2.0", "id": 11, "method": "resources/read", "params": {"uri": "gamecraft://world"}}),
        ],
    );
    assert_eq!(replies.len(), 11, "{replies:#?}");
    let by_id = |id: u64| replies.iter().find(|r| r["id"] == id).unwrap().clone();

    let init = by_id(1);
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("window"),
        "{init}"
    );
    let tools = by_id(2)["result"]["tools"].as_array().unwrap().clone();
    let preview = tools
        .iter()
        .find(|t| t["name"] == "doc_render_preview")
        .unwrap();
    assert!(
        preview["description"].as_str().unwrap().contains("window"),
        "{preview}"
    );

    let list: Value = serde_json::from_str(&text(&by_id(3))).unwrap();
    assert!(list["commands"].as_array().unwrap().len() >= 3, "{list}");

    let added: Value = serde_json::from_str(&text(&by_id(4))).unwrap();
    assert_eq!(by_id(4)["result"]["isError"], false, "{added}");
    let id = added["id"].clone();
    assert!(id.is_u64(), "{added}");
    let got: Value = serde_json::from_str(&text(&by_id(5))).unwrap();
    assert_eq!(got["name"], "AgentBox", "{got}");

    let bad = by_id(6);
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    assert!(text(&bad).contains("did you mean"), "{bad}");

    let batch = by_id(7);
    assert_eq!(batch["result"]["isError"], true, "{batch}");
    let report: Value = serde_json::from_str(&text(&batch)).unwrap();
    assert_eq!(report["completed"], 1, "{report}");
    assert_eq!(report["failed"], 1, "{report}");

    let world: Value = serde_json::from_str(&text(&by_id(8))).unwrap();
    assert!(world["entity_count"].is_u64(), "{world}");

    // The preview is the window's own frame: an image block and what the window says of it.
    let preview = by_id(9);
    let content = preview["result"]["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "image", "{preview}");
    assert_eq!(content[0]["mimeType"], "image/png", "{preview}");
    assert_eq!(content[0]["data"], base64(PNG_1X1), "{preview}");
    let info: Value = serde_json::from_str(content[1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(info["width"], 1, "{info}");
    assert_eq!(info["height"], 1, "{info}");
    assert_eq!(info["view"], "third_person", "{info}");

    // A camera cannot be chosen: the bridge shows the window's frame as it is.
    let refused = by_id(10);
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    assert!(text(&refused).contains("frame"), "{refused}");

    let resource = by_id(11);
    let world: Value =
        serde_json::from_str(resource["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert!(world["entity_count"].is_u64(), "{world}");
    window.close();
}

#[test]
fn mcp_over_a_bridge_to_no_window_says_how_to_start_one() {
    let dir = TempDir::new("mcp-none");
    let path: PathBuf = dir.join("none.sock");
    let mut bridge = Bridge::new(&path);
    let replies = converse_over(
        &mut bridge,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            call(3, "command_run", json!({"id": "world.inspect"})),
            call(4, "doc_render_preview", json!({})),
            call(5, "command_list", json!({"brief": true})),
            json!({"jsonrpc": "2.0", "id": 6, "method": "resources/read", "params": {"uri": "gamecraft://world"}}),
        ],
    );
    assert_eq!(replies.len(), 6, "{replies:#?}");
    let by_id = |id: u64| replies.iter().find(|r| r["id"] == id).unwrap().clone();
    assert!(by_id(1)["result"]["instructions"].is_string());
    assert!(by_id(2)["result"]["tools"].is_array());
    for id in [3, 4, 5] {
        let reply = by_id(id);
        assert_eq!(reply["result"]["isError"], true, "{reply}");
        let message = text(&reply);
        assert!(
            message.contains("--control") && message.contains("none.sock"),
            "{message}"
        );
    }
    let error = by_id(6)["error"]["message"].as_str().unwrap().to_string();
    assert!(
        error.contains("--control") && error.contains("none.sock"),
        "{error}"
    );
}

struct NoFrame;

impl gamecraft_automation::Frame for NoFrame {
    fn frame(&mut self) -> Result<Rendered, String> {
        Err("the window has not drawn a frame yet".into())
    }
}

struct BrokenPng;

impl gamecraft_automation::Frame for BrokenPng {
    fn frame(&mut self) -> Result<Rendered, String> {
        Ok(Rendered {
            png: vec![1, 2, 3],
            info: Value::Null,
        })
    }
}

/// A window's frame that counts the `view.stats` asked of it, with their `reset`.
struct StatsFrame {
    asked: Vec<bool>,
}

impl gamecraft_automation::Frame for StatsFrame {
    fn frame(&mut self) -> Result<Rendered, String> {
        Err("the window has not drawn a frame yet".into())
    }

    fn stats(&mut self, reset: bool) -> Result<Value, String> {
        self.asked.push(reset);
        Ok(json!({"asked": self.asked.len()}))
    }
}

/// A host without a window that draws pictures answers `view.stats` from them
/// ([`Pictures::stats`]): the command is enabled there, takes its `reset`, refuses a bad
/// parameter by its name, and a window's frames go before the pictures when a host has both.
#[test]
fn view_stats_without_a_window_tells_of_the_pictures_the_host_drew() {
    let (mut h, _seen) = host_with_pictures(host());
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"id": "view.stats"}}),
    );
    let entry = &reply["result"]["commands"][0];
    assert_eq!(entry["enabled"], true, "{entry}");
    ok(&mut h, "view.render", json!({"width": 64, "height": 36}));
    let r = ok(&mut h, "view.stats", json!({}));
    assert_eq!(r["frames_are"], "pictures", "{r}");
    assert_eq!(r["frames"], 1, "{r}");
    assert_eq!(r["reset_asked"], false, "{r}");
    let r = ok(&mut h, "view.stats", json!({"reset": true}));
    assert_eq!(r["reset_asked"], true, "{r}");
    let error = err(&mut h, "view.stats", json!({"reset": 3}));
    assert!(
        error.contains("view.stats") && error.contains("`reset`"),
        "{error}"
    );
    let error = err(&mut h, "view.stats", json!({"pictures": 2}));
    assert!(error.contains("unknown parameter `pictures`"), "{error}");
    // With a window too, the frames are the window's.
    let (h, _seen) = host_with_pictures(host());
    let mut h = h.with_frame(Box::new(StatsFrame { asked: Vec::new() }));
    let r = ok(&mut h, "view.stats", json!({}));
    assert_eq!(r["asked"], 1, "{r}");
    assert_eq!(r.get("frames_are"), None, "{r}");
}

#[test]
fn view_stats_is_the_window_s_and_only_a_window_has_it() {
    let mut h = host();
    let error = err(&mut h, "view.stats", json!({}));
    assert!(
        error.contains("view.stats") && error.contains("no window"),
        "{error}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"id": "view.stats"}}),
    );
    let entry = &reply["result"]["commands"][0];
    assert_eq!(entry["enabled"], false, "{entry}");
    assert!(
        entry["disabledReason"]
            .as_str()
            .unwrap()
            .contains("no window"),
        "{entry}"
    );
    // The command is listed with its one parameter, and told apart from its neighbours.
    let list = ask(
        &mut h,
        json!({"id": 2, "method": "engine.commands", "params": {"id": "view.stats"}}),
    );
    let entry = &list["result"]["commands"][0];
    assert_eq!(entry["parameters"][0]["name"], "reset", "{entry}");
    assert_eq!(entry["parameters"][0]["default"], "false", "{entry}");
    assert_eq!(entry["example"], json!({}), "{entry}");

    // The window is asked for each `view.stats` with the line's `reset`; its answer is the
    // command's.
    let mut h = host().with_frame(Box::new(StatsFrame { asked: Vec::new() }));
    let r = ok(&mut h, "view.stats", json!({}));
    assert_eq!(r["asked"], 1, "{r}");
    let r = ok(&mut h, "view.stats", json!({"reset": true}));
    assert_eq!(r["asked"], 2, "{r}");
    let r = ok(&mut h, "view.stats", json!({"reset": false}));
    assert_eq!(r["asked"], 3, "{r}");
    // A bad parameter names the parameter; an unknown one is refused before the window is
    // asked.
    let error = err(&mut h, "view.stats", json!({"reset": "later"}));
    assert!(
        error.contains("view.stats") && error.contains("`reset`"),
        "{error}"
    );
    let error = err(&mut h, "view.stats", json!({"frames": 240}));
    assert!(error.contains("unknown parameter `frames`"), "{error}");
    let r = ok(&mut h, "view.stats", json!({}));
    assert_eq!(r["asked"], 4, "{r}");

    // The fake window's answer has every part of the command's.
    let mut h = host_with_frame(host(), Value::Null);
    let r = ok(&mut h, "view.stats", json!({}));
    for key in [
        "frames",
        "since_reset",
        "fps",
        "frame_ms",
        "stages_ms",
        "work",
        "work_max",
        "size",
        "scene",
        "passes",
        "gpu_ms",
    ] {
        assert!(r.get(key).is_some(), "{key}: {r}");
    }
    for stage in [
        "tick", "world", "sync", "build", "frame", "pose", "encode", "wait", "present",
    ] {
        assert!(r["stages_ms"][stage]["avg"].is_number(), "{stage}: {r}");
    }

    // A window whose frame keeps no statistics says so: an error, not a crash.
    let mut h = host().with_frame(Box::new(NoFrame));
    let error = err(&mut h, "view.stats", json!({}));
    assert!(error.contains("keeps no frame statistics"), "{error}");
}

#[test]
fn view_screenshot_is_the_window_s_frame() {
    let mut h = host();
    let error = err(&mut h, "view.screenshot", json!({}));
    assert!(
        error.contains("view.screenshot") && error.contains("no window"),
        "{error}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"id": "view.screenshot"}}),
    );
    let entry = &reply["result"]["commands"][0];
    assert_eq!(entry["enabled"], false, "{entry}");
    assert!(
        entry["disabledReason"]
            .as_str()
            .unwrap()
            .contains("no window"),
        "{entry}"
    );

    let mut h = host_with_frame(
        host(),
        json!({"view": "first_person", "followed": 3, "time_s": 1.5}),
    );
    let r = ok(&mut h, "view.screenshot", json!({}));
    assert_eq!(r["mime"], "image/png", "{r}");
    assert_eq!(r["base64"], base64(PNG_1X1), "{r}");
    assert_eq!(r["width"], 1, "{r}");
    assert_eq!(r["height"], 1, "{r}");
    assert_eq!(r["view"], "first_person", "{r}");
    assert_eq!(r["followed"], 3, "{r}");
    let error = err(&mut h, "view.screenshot", json!({"path": "shot.png"}));
    assert!(error.contains("path"), "{error}");

    // The frame's own error is the command's; a frame that is no PNG is an error, not a crash.
    let mut h = host().with_frame(Box::new(NoFrame));
    let error = err(&mut h, "view.screenshot", json!({}));
    assert!(error.contains("not drawn a frame"), "{error}");
    let mut h = host().with_frame(Box::new(BrokenPng));
    let error = err(&mut h, "view.screenshot", json!({}));
    assert!(error.contains("PNG"), "{error}");
}
