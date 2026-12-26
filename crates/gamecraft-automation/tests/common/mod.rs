//! Helpers the tests share: hosts, a request in and the reply out, a temporary folder, and a
//! fake renderer that echoes what it was asked.

#![allow(dead_code)]

pub mod models;

/// The engine's example world with a mounted model, the same one the engine's own tests run
/// the attachment commands' examples on.
#[path = "../../../gamecraft-engine/tests/common/mounts.rs"]
pub mod mounts;

/// The world of a camera that follows a vehicle: a car with seats and a drivetrain, and three
/// characters, as the engine's own tests have it.
#[path = "../../../gamecraft-engine/tests/common/vehicle_hud.rs"]
pub mod vehicle_hud;

/// A worked site for the saves of a running world (`docs/design/save.md`), the engine's own:
/// the engine's tests and the `save-site` wasm scene prove the same site.
#[path = "../../../gamecraft-engine/tests/common/save_site.rs"]
pub mod save_site;

use gamecraft_automation::{
    Access, Frame, Host, Pictures, PoseAnswer, PoseRequest, RenderRequest, Rendered, mcp, rpc,
};
use gamecraft_project::streaming::{StreamCost, Streamer, StreamingReport, StreamingSettings};
use gamecraft_world::{EntityId, HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A host on the engine's example world, without file access or pictures.
pub fn host() -> Host {
    Host::new(gamecraft_engine::example_world(), Access::default())
}

/// A host on an empty world, without file access or pictures.
pub fn empty_host() -> Host {
    Host::new(World::new("Untitled", 0), Access::default())
}

/// The reply of the JSON-lines server to one request.
pub fn ask(host: &mut Host, request: Value) -> Value {
    let line = rpc::handle_line(host, &request.to_string()).expect("a reply");
    serde_json::from_str(&line).expect("the reply is JSON")
}

/// `engine.execute` of one command.
pub fn execute(host: &mut Host, command: &str, params: Value) -> Value {
    ask(
        host,
        json!({"id": 1, "method": "engine.execute", "params": {"command": command, "params": params}}),
    )
}

/// The result of a command that must succeed.
pub fn ok(host: &mut Host, command: &str, params: Value) -> Value {
    let reply = execute(host, command, params);
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["result"].clone()
}

/// The error of a command that must fail.
pub fn err(host: &mut Host, command: &str, params: Value) -> String {
    let reply = execute(host, command, params);
    assert_eq!(reply["ok"], false, "{command} should fail: {reply}");
    reply["error"].as_str().expect("an error text").to_string()
}

/// The replies of the JSON-lines server to a stream of lines.
pub fn serve_rpc(host: &mut Host, input: &str) -> Vec<String> {
    let mut output = Vec::new();
    rpc::serve(host, Cursor::new(input.as_bytes().to_vec()), &mut output).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

/// The replies of the MCP server to a list of messages.
pub fn converse(host: &mut Host, messages: &[Value]) -> Vec<Value> {
    let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
    let mut output = Vec::new();
    mcp::serve(host, Cursor::new(input.into_bytes()), &mut output).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// A folder of its own under the system's temporary folder, removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let path = std::env::temp_dir().join(format!(
            "gamecraft-automation-{tag}-{}-{n}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A host that may read and write in `dir`.
pub fn host_in(dir: &TempDir) -> Host {
    Host::new(
        gamecraft_engine::example_world(),
        Access {
            read_root: Some(dir.path().to_path_buf()),
            write_root: Some(dir.path().to_path_buf()),
            max_world_bytes: None,
            cache_beside_files: false,
        },
    )
}

/// A transparent PNG of 1 x 1 pixels.
pub const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// What the fake renderer was handed.
pub struct Seen {
    pub request: RenderRequest,
    pub world: World,
    pub has_heights: bool,
    pub view_revision: u64,
}

/// Returns [`PNG_1X1`] and remembers every request. It poses nothing: every socket asked
/// for is left out, so the host answers with the document's frames.
pub struct FakePictures {
    pub seen: Rc<RefCell<Vec<Seen>>>,
    /// The streamer `view.streaming` set, by the real rule: this fake draws nothing, so it
    /// keeps no entity and no chunk, and leaves none out.
    pub streamer: Option<Streamer>,
    /// What `view.streaming` says of the last change's cost, as a renderer that keeps a scene
    /// would count it: a test's to set.
    pub last_cost: Rc<RefCell<Option<StreamCost>>>,
}

impl Pictures for FakePictures {
    fn set_streaming(&mut self, settings: Option<StreamingSettings>) -> Result<(), String> {
        // As the renderer does: the new rule starts where the one before stood.
        let point = self.streamer.as_ref().and_then(Streamer::point);
        let mut streamer = settings
            .map(Streamer::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        if let (Some(streamer), Some(point)) = (streamer.as_mut(), point) {
            streamer.update(point, None);
        }
        self.streamer = streamer;
        Ok(())
    }

    fn set_view_point(&mut self, eye: [f64; 3]) {
        if let Some(streamer) = self.streamer.as_mut() {
            streamer.update(eye, None);
        }
    }

    /// The pictures drawn so far, in the shape of a renderer's answer with small numbers,
    /// and whether the command asked to forget them.
    fn stats(&mut self, reset: bool) -> Result<Value, String> {
        Ok(
            json!({"frames": self.seen.borrow().len(), "frames_are": "pictures",
                  "reset_asked": reset, "left_out": ["fps"]}),
        )
    }

    fn streaming(&mut self) -> Option<StreamingReport> {
        let streamer = self.streamer.as_ref()?;
        let mut report = streamer.report();
        report.last_change = *self.last_cost.borrow();
        Some(report)
    }

    fn render(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
    ) -> Result<Rendered, String> {
        self.seen.borrow_mut().push(Seen {
            request: request.clone(),
            world: world.clone(),
            has_heights: heights.is_some(),
            view_revision,
        });
        Ok(Rendered {
            png: PNG_1X1.to_vec(),
            info: json!({"renderer": "fake", "entities": world.entity_count()}),
        })
    }

    fn pose(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
        ask: &PoseRequest<'_>,
    ) -> Result<PoseAnswer, String> {
        self.render(world, heights, view_revision, request)?;
        let sockets = ask
            .sockets
            .into_iter()
            .flatten()
            .map(|name| (name.clone(), None))
            .collect();
        Ok(PoseAnswer {
            sockets,
            weapon: None,
            posed: false,
        })
    }

    /// The characters of the last picture stand in their idle, as the engine's own graph
    /// has it (the real report is the renderer's; `gamecraft-cli` and the render crate's
    /// tests have the true one).
    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        let seen = self.seen.borrow();
        let world = &seen.last()?.world;
        world.entity(entity)?.character()?;
        drop(seen);
        Some(json!({
            "entity": entity.0,
            "machine": "locomotion",
            "layers": [{"id": "idle", "name": "stand idle", "clip": null, "share": 1.0,
                        "time_s": 0.0, "since_s": 0.0}],
            "parameters": {"speed_mps": 0, "move_dir_deg": 0, "turn_rate_deg": 0,
                           "upright": 1, "grounded": true, "run": false},
            "rate": 1.0,
            "fading": null,
            "problems": [],
        }))
    }
}

/// A host with the fake renderer, and what it is handed.
pub fn host_with_pictures(host: Host) -> (Host, Rc<RefCell<Vec<Seen>>>) {
    let (host, seen, _) = host_with_pictures_cost(host);
    (host, seen)
}

pub type PicturesWithCost = (
    Host,
    Rc<RefCell<Vec<Seen>>>,
    Rc<RefCell<Option<StreamCost>>>,
);

/// [`host_with_pictures`], and what the fake pictures will say of the last change's cost
/// ([`FakePictures::last_cost`]).
pub fn host_with_pictures_cost(host: Host) -> PicturesWithCost {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let last_cost = Rc::new(RefCell::new(None));
    let host = host.with_pictures(Box::new(FakePictures {
        seen: seen.clone(),
        streamer: None,
        last_cost: last_cost.clone(),
    }));
    (host, seen, last_cost)
}

/// What the fake window says of its last frames for `view.stats` in tests: the shape of the
/// window's answer ([`Frame::stats`]) with small numbers.
pub const FAKE_STATS: &str = r#"{
  "frames": 2, "since_reset": 2, "fps": 60.0,
  "frame_ms": {"last": 16.5, "avg": 16.7, "max": 17.0},
  "stages_ms": {
    "tick": {"avg": 0.5, "max": 0.6}, "world": {"avg": 0.2, "max": 0.2},
    "sync": {"avg": 3.0, "max": 3.0}, "build": {"avg": 0.0, "max": 0.0},
    "frame": {"avg": 1.0, "max": 1.0}, "pose": {"avg": 2.0, "max": 2.0},
    "encode": {"avg": 4.0, "max": 4.0}, "wait": {"avg": 5.0, "max": 6.0},
    "present": {"avg": 1.0, "max": 1.0}
  },
  "work": {"ticks": 2.0, "rebuilds": 0.0, "ground_rebuilds": 0.0, "chunks": 0.0,
           "triangles_uploaded": 0.0, "instance_lists": 0.5, "instances": 900.0,
           "triangles": 50000.0, "shadow_draws": 300.0, "calls": 120.0,
           "map_quads_built": 0.0, "map_quads": 0.0, "sheet_bytes": 0.0},
  "work_max": {"ticks": 2, "rebuilds": 0, "ground_rebuilds": 0, "chunks": 0,
               "triangles_uploaded": 0, "instance_lists": 1, "instances": 900,
               "triangles": 50000, "shadow_draws": 300, "calls": 120,
               "map_quads_built": 0, "map_quads": 0, "sheet_bytes": 0},
  "size": [320, 180],
  "scene": {"rebuilds": 1, "ground_rebuilds": 0, "chunks_uploaded": 4,
            "triangles_uploaded": 9000, "instance_lists": 40},
  "passes": [{"pass": "shadow", "calls": 8, "draws": 300}, {"pass": "main", "calls": 100, "draws": 600}],
  "sheet_images": {"there": 0, "coming": 0},
  "gpu_ms": []
}"#;

/// A window's frame for `view.screenshot` in tests: [`PNG_1X1`] and what the fake window says
/// of it (`info`); for `view.stats` ([`FAKE_STATS`]) it keeps whether the command asked it
/// to forget its frames (`reset`: the last one's, `None` before any).
pub struct FakeFrame {
    pub info: Value,
    pub reset: Option<bool>,
}

impl Frame for FakeFrame {
    fn frame(&mut self) -> Result<Rendered, String> {
        Ok(Rendered {
            png: PNG_1X1.to_vec(),
            info: self.info.clone(),
        })
    }

    fn stats(&mut self, reset: bool) -> Result<Value, String> {
        self.reset = Some(reset);
        serde_json::from_str(FAKE_STATS).map_err(|e| format!("FAKE_STATS is no JSON: {e}"))
    }
}

/// A host with the fake window frame.
pub fn host_with_frame(host: Host, info: Value) -> Host {
    host.with_frame(Box::new(FakeFrame { info, reset: None }))
}

#[cfg(unix)]
pub mod window {
    //! A window without a window, on a control socket: the JSON-lines protocol answered from
    //! a host by a thread of its own, one connection at a time, as the real window answers
    //! between its frames.

    use super::{Host, TempDir, rpc};
    use std::io::{BufRead, BufReader, Write};
    use std::net::Shutdown;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    /// The connection the window is answering now, if any: a clone, so the test can end it.
    type Current = Arc<Mutex<Option<UnixStream>>>;

    /// The stub: its socket's path, and a handle that stops it.
    pub struct StubWindow {
        /// Where the window listens.
        pub path: PathBuf,
        _dir: TempDir,
        current: Current,
        stop: Option<Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    /// Answers the connections of `listener` from the host `make_host` makes, one at a time,
    /// until `stopped` asks to stop (seen once the current connection ends) or `rounds`
    /// connections were served (`None`: any number). With `close_unanswered` every connection
    /// is closed after one line, without an answer: a window that dies in the middle of a
    /// request.
    fn serve(
        listener: UnixListener,
        make_host: impl FnOnce() -> Host,
        stopped: &Receiver<()>,
        rounds: Option<usize>,
        close_unanswered: bool,
        current: Current,
    ) {
        // The host is made here: it holds trait objects that do not cross threads.
        let mut host = make_host();
        let mut served = 0usize;
        for stream in listener.incoming() {
            if stopped.try_recv().is_ok() || rounds.is_some_and(|n| served >= n) {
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
            served += 1;
            if close_unanswered {
                let mut line = String::new();
                let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
                continue;
            }
            let mut reader = match stream.try_clone() {
                Ok(reader) => BufReader::new(reader),
                Err(_) => return,
            };
            if let Ok(handle) = stream.try_clone() {
                *current.lock().unwrap() = Some(handle);
            }
            let _ = rpc::serve(&mut host, &mut reader, &mut stream);
            *current.lock().unwrap() = None;
        }
    }

    impl StubWindow {
        /// A window on the host `make_host` makes, listening on a socket of its own in a
        /// temporary folder, until [`StubWindow::close`]. The host is made on the window's
        /// thread: a host does not cross threads.
        pub fn start(make_host: impl FnOnce() -> Host + Send + 'static, tag: &str) -> StubWindow {
            StubWindow::start_with(make_host, tag, None, false)
        }

        /// As [`StubWindow::start`], serving at most `rounds` connections, and closing every
        /// connection after one line without answering when `close_unanswered`.
        pub fn start_with(
            make_host: impl FnOnce() -> Host + Send + 'static,
            tag: &str,
            rounds: Option<usize>,
            close_unanswered: bool,
        ) -> StubWindow {
            let dir = TempDir::new(tag);
            let path = dir.join("control.sock");
            let listener = UnixListener::bind(&path).unwrap();
            listener.set_nonblocking(true).unwrap();
            let (stop, stopped) = channel::<()>();
            let current: Current = Arc::new(Mutex::new(None));
            let in_thread = current.clone();
            let thread = std::thread::spawn(move || {
                serve(
                    listener,
                    make_host,
                    &stopped,
                    rounds,
                    close_unanswered,
                    in_thread.clone(),
                );
                // A window that goes away ends the connection it was answering.
                if let Some(handle) = in_thread.lock().unwrap().take() {
                    let _ = handle.shutdown(Shutdown::Both);
                }
            });
            StubWindow {
                path,
                _dir: dir,
                current,
                stop: Some(stop),
                thread: Some(thread),
            }
        }

        /// The window goes away: the connection it was answering ends, its thread ends, and
        /// its socket file with it.
        pub fn close(mut self) {
            self.stop_inner();
        }

        fn stop_inner(&mut self) {
            if let Some(stop) = self.stop.take() {
                let _ = stop.send(());
            }
            // The connection being answered ends now: the thread then sees the stop.
            if let Some(handle) = self.current.lock().unwrap().take() {
                let _ = handle.shutdown(Shutdown::Both);
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    impl Drop for StubWindow {
        fn drop(&mut self) {
            self.stop_inner();
        }
    }

    /// The path of a socket file no window listens on any more (one that crashed): the file
    /// is there, nothing accepts a connection. The folder is left behind on purpose, for the
    /// system's temporary folder to clean.
    pub fn stale_socket(tag: &str) -> PathBuf {
        let dir = TempDir::new(tag);
        let path = dir.join("control.sock");
        drop(UnixListener::bind(&path).unwrap());
        std::mem::forget(dir);
        path
    }

    /// Writes `line` to the window's connection and flushes it.
    pub fn send(stream: &mut UnixStream, line: &str) {
        writeln!(stream, "{line}").unwrap();
        stream.flush().unwrap();
    }

    /// The next reply line of the window.
    pub fn receive(reader: &mut impl BufRead) -> String {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(!line.is_empty(), "the window closed the connection");
        line
    }
}
