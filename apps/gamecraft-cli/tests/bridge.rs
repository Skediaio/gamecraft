//! `gamecraft-cli mcp --bridge PATH`: the MCP server with its tools on a window's session, here
//! a window without a window (a thread that answers the JSON-lines protocol from a host on a
//! Unix socket, as the real window does between its frames). Native and Unix only.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{Server, Temp, run};
use gamecraft_automation::{Access, Host, rpc};
use serde_json::{Value, json};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// A window without a window: the engine's example world answered over a control socket, one
/// connection at a time, until [`Window::close`].
struct Window {
    /// Where it listens.
    path: PathBuf,
    _dir: Temp,
    /// A clone of every connection it accepted, so the test can end one.
    connected: Receiver<UnixStream>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

/// Answers the connections of `listener` from the example world, one at a time, until
/// `stopped` asks to stop (seen between connections and whenever nothing connects); every
/// accepted connection is handed to `connected` as a clone.
fn serve(listener: UnixListener, stopped: &Receiver<()>, connected: &Sender<UnixStream>) {
    let mut host = Host::new(gamecraft_engine::example_world(), Access::default());
    for stream in listener.incoming() {
        if stopped.try_recv().is_ok() {
            return;
        }
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(_) => return,
        };
        let mut reader = match stream.try_clone() {
            Ok(reader) => std::io::BufReader::new(reader),
            Err(_) => return,
        };
        if let Ok(handle) = stream.try_clone() {
            let _ = connected.send(handle);
        }
        let _ = rpc::serve(&mut host, &mut reader, &mut stream);
    }
}

impl Window {
    fn start() -> Window {
        let dir = Temp::new("mcp-bridge-window");
        let path = dir.path("control.sock");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (stop, stopped) = channel::<()>();
        let (connected, handles) = channel::<UnixStream>();
        let socket = path.clone();
        let thread = std::thread::spawn(move || {
            serve(listener, &stopped, &connected);
            let _ = std::fs::remove_file(&socket);
        });
        Window {
            path,
            _dir: dir,
            connected: handles,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    /// The window is closed while the agent is connected: its connection ends, its socket
    /// file goes.
    fn close(mut self) {
        let agent = self
            .connected
            .recv_timeout(Duration::from_secs(30))
            .expect("the agent connected");
        self.stop_inner(Some(&agent));
        assert!(!self.path.exists(), "the socket file goes with the window");
    }

    /// Stops the window; a connection it is answering (`connection`, and any other it took)
    /// is ended first, so its thread gets past the read and sees the stop.
    fn stop_inner(&mut self, connection: Option<&UnixStream>) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(connection) = connection {
            let _ = connection.shutdown(Shutdown::Both);
        }
        while let Ok(other) = self.connected.try_recv() {
            let _ = other.shutdown(Shutdown::Both);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.stop_inner(None);
    }
}

fn line(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn tool(id: u64, name: &str, arguments: Value) -> String {
    line(
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
}

fn text(reply: &Value) -> String {
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn mcp_bridge_runs_its_tools_in_the_window_and_names_a_closed_one() {
    let window = Window::start();
    let path = window.path.display().to_string();
    let dir = Temp::new("mcp-bridge");
    let mut s = Server::start("mcp", &["--bridge", &path], &dir.0);
    let init = s.raw(&line(1, "initialize", json!({})));
    assert!(
        init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("window"),
        "{init}"
    );
    let tools = s.raw(&line(2, "tools/list", json!({})));
    assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 5);
    let added = s.raw(&tool(
        3,
        "command_run",
        json!({"id": "entity.add", "params": {"name": "AgentBox", "at": [3, 3], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}}),
    ));
    assert_eq!(added["result"]["isError"], false, "{added}");
    let got = s.raw(&tool(
        4,
        "command_run",
        json!({"id": "entity.get", "params": {"id": "AgentBox"}}),
    ));
    assert_eq!(got["result"]["isError"], false, "{got}");
    assert!(
        text(&got).contains("\"name\":\"AgentBox\""),
        "{}",
        text(&got)
    );
    let list = s.raw(&tool(5, "command_list", json!({"id": "view.screenshot"})));
    let entry: Value = serde_json::from_str(&text(&list)).unwrap();
    let entry = &entry["commands"][0];
    assert_eq!(entry["enabled"], false, "no frame without a GPU: {entry}");
    assert!(
        entry["disabledReason"]
            .as_str()
            .unwrap()
            .contains("no frame"),
        "{entry}"
    );

    // The window closes: the next call says so, and how to get a window back.
    window.close();
    let gone = s.raw(&tool(6, "command_run", json!({"id": "world.inspect"})));
    assert_eq!(gone["result"]["isError"], true, "{gone}");
    let message = text(&gone);
    assert!(
        message.contains("--control") && message.contains("control.sock"),
        "{message}"
    );
    let still = s.raw(&tool(7, "doc_render_preview", json!({})));
    assert_eq!(still["result"]["isError"], true, "{still}");
    assert!(text(&still).contains("--control"), "{}", text(&still));
    assert!(s.finish(), "the server carries on without a window");
}

#[test]
fn mcp_bridge_without_a_window_names_the_path() {
    let dir = Temp::new("mcp-none");
    let missing = dir.path("none.sock");
    let mut s = Server::start("mcp", &["--bridge", &missing.display().to_string()], &dir.0);
    assert!(s.raw(&line(1, "initialize", json!({})))["result"].is_object());
    assert!(s.raw(&line(2, "tools/list", json!({})))["result"]["tools"].is_array());
    let gone = s.raw(&tool(3, "command_run", json!({"id": "world.inspect"})));
    assert_eq!(gone["result"]["isError"], true, "{gone}");
    let message = text(&gone);
    assert!(
        message.contains("--control") && message.contains("none.sock"),
        "{message}"
    );
    assert!(s.finish());
}

#[test]
fn bridge_goes_with_mcp_and_takes_nothing_else() {
    let served = run(&["serve", "--bridge", "x.sock"]);
    assert_eq!(served.code, 2, "{}", served.err);
    assert!(served.err.contains("--bridge"), "{}", served.err);
    let both = run(&["mcp", "--bridge", "x.sock", "--file", "y.gamecraft"]);
    assert_eq!(both.code, 2, "{}", both.err);
    assert!(both.err.contains("--bridge"), "{}", both.err);
    let roots = run(&["mcp", "--bridge", "x.sock", "--automation-read-root", "."]);
    assert_eq!(roots.code, 2, "{}", roots.err);
    let missing = run(&["mcp", "--bridge"]);
    assert_eq!(missing.code, 2, "{}", missing.err);
    let help = run(&["mcp", "--help"]);
    assert_eq!(help.code, 0);
    assert!(help.out.contains("--bridge PATH"), "{}", help.out);
}
