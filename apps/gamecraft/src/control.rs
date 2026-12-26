//! The control lines of the native window (`--stdin`, `--control`): where they come from, how
//! each is answered between two frames, the frame `view.screenshot` takes and what the latest
//! frame played for `graph.state`.
//!
//! Both channels are read on threads of their own that never touch the session: stdin by
//! [`Control::read_stdin`], the socket by `gamecraft_automation::ControlSocket`. Each line goes
//! through [`Game::control`] on the window's own thread, between two frames, so it runs at a
//! tick boundary and the journal records it. A reply goes where its line came from: stdout for
//! stdin (so stdout carries nothing else), the connection for the socket.
//!
//! `view.screenshot` is answered from the window's latest frame, `graph.state` from what that
//! frame played for a character's locomotion and `view.stats` from what the last frames cost:
//! [`Control::serve`] asks the window ([`Window`]) for them right before a line that runs the
//! command, which keeps them in [`LatestFrame`] for the host the command runs on. One frame
//! per line: every `view.screenshot` of a batch shows the world as it was when the batch
//! began.

use crate::game::Game;
use gamecraft_automation::{MAX_REQUEST_BYTES, Rendered, StreamingAsk};
use gamecraft_render::StreamingReport;
use gamecraft_render::locomotion::LocomotionReport;
use gamecraft_world::EntityId;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};

#[cfg(unix)]
use gamecraft_automation::ControlSocket;

/// What the control asks the window for right before a line runs ([`Control::serve`]): the
/// frame `view.screenshot` answers, and what the latest frame played for `graph.state`. The
/// app answers from its renderer; a test from a stand-in.
pub trait Window {
    /// The window's frame, drawn again as the window shows `game` now, or says why it cannot.
    fn picture(&mut self, game: &mut Game) -> Result<Rendered, String>;

    /// What the window's latest frame played for the locomotion of every character it posed
    /// by a graph ([`gamecraft_render::WorldRenderer::locomotion_of_all`]); nothing before the
    /// first frame.
    fn played(&self) -> BTreeMap<EntityId, LocomotionReport>;

    /// Applies what `view.streaming` asks to the window's renderer and says how it streams
    /// now ([`gamecraft_render::WorldRenderer::set_streaming`]), as the app does from its
    /// view; the default is a window without a renderer to stream with.
    fn streaming(
        &mut self,
        _game: &mut Game,
        _ask: StreamingAsk,
    ) -> Result<Option<StreamingReport>, String> {
        Err("the window has no renderer to stream cells with".to_string())
    }

    /// What the window's last frames cost and did, for `view.stats`
    /// ([`gamecraft_render::WorldRenderer`], kept by the view), forgetting them for `reset`
    /// after taking them; the default is a window that drew no frame.
    fn stats(&mut self, _game: &mut Game, _reset: bool) -> Result<Value, String> {
        Err("the window drew no frame, so there is nothing to measure".to_string())
    }

    /// What the window is loading, for `view.loading` ([`crate::loading`]), after leaving a
    /// failed loading for `back`; the default is a window without a renderer, which loads
    /// nothing.
    fn loading(&mut self, _game: &mut Game, _back: bool) -> Result<Value, String> {
        Err("the window has no renderer, so it loads nothing".to_string())
    }
}

/// What [`LatestFrame`] keeps for the host: the window's latest frame, what it played, how
/// it was last asked to stream and what its last frames cost.
#[derive(Default)]
struct Kept {
    frame: Option<Result<Rendered, String>>,
    played: Option<BTreeMap<EntityId, LocomotionReport>>,
    streaming: Option<Result<Option<StreamingReport>, String>>,
    stats: Option<Result<Value, String>>,
    loading: Option<Result<Value, String>>,
}

/// The window's latest frame for `view.screenshot`, what it played for `graph.state` and what
/// its last frames cost for `view.stats`: a handle shared by the control ([`Control::new`])
/// and by the game's host ([`Game::set_frame`]).
/// What [`Control::serve`] asked the window for right before a line that runs either command
/// is what the host's `Frame` answers.
#[derive(Clone, Default)]
pub struct LatestFrame(Rc<RefCell<Kept>>);

impl LatestFrame {
    /// A new one: no frame yet. Clone it for the game and for the control.
    pub fn new() -> LatestFrame {
        LatestFrame::default()
    }

    /// Keeps `frame` as the window's latest frame: the answer of the `view.screenshot` that
    /// is about to run.
    pub fn keep(&self, frame: Result<Rendered, String>) {
        self.0.borrow_mut().frame = Some(frame);
    }

    /// Keeps what the window's latest frame played for each character's locomotion: the
    /// answer of the `graph.state` that is about to run.
    pub fn keep_played(&self, played: BTreeMap<EntityId, LocomotionReport>) {
        self.0.borrow_mut().played = Some(played);
    }

    /// Keeps how the window streams now that the `view.streaming` about to run was applied:
    /// the answer of that command.
    pub fn keep_streaming(&self, streaming: Result<Option<StreamingReport>, String>) {
        self.0.borrow_mut().streaming = Some(streaming);
    }

    /// Keeps what the window's last frames cost: the answer of the `view.stats` that is
    /// about to run.
    pub fn keep_stats(&self, stats: Result<Value, String>) {
        self.0.borrow_mut().stats = Some(stats);
    }

    /// Keeps what the window is loading: the answer of the `view.loading` that is about to
    /// run.
    pub fn keep_loading(&self, loading: Result<Value, String>) {
        self.0.borrow_mut().loading = Some(loading);
    }
}

impl gamecraft_automation::Frame for LatestFrame {
    fn frame(&mut self) -> Result<Rendered, String> {
        let kept = self.0.borrow();
        match kept.frame.as_ref() {
            Some(result) => result.clone(),
            None => Err(
                "the window took no frame for this request (a bug): report it with the line \
                 that asked for it"
                    .to_string(),
            ),
        }
    }

    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        let kept = self.0.borrow();
        kept.played
            .as_ref()?
            .get(&entity)
            .map(|report| report.to_json(entity))
    }

    fn streaming(&mut self, _ask: StreamingAsk) -> Result<Option<StreamingReport>, String> {
        let kept = self.0.borrow();
        match kept.streaming.as_ref() {
            Some(result) => result.clone(),
            None => Err(
                "the window was not asked for its streamer before this request (a bug): \
                 report it with the line that asked for it"
                    .to_string(),
            ),
        }
    }

    fn stats(&mut self, _reset: bool) -> Result<Value, String> {
        let kept = self.0.borrow();
        match kept.stats.as_ref() {
            Some(result) => result.clone(),
            None => Err(
                "the window was not asked for its frames before this request (a bug): report \
                 it with the line that asked for it"
                    .to_string(),
            ),
        }
    }

    fn loading(&mut self, _back: bool) -> Result<Value, String> {
        let kept = self.0.borrow();
        match kept.loading.as_ref() {
            Some(result) => result.clone(),
            None => Err(
                "the window was not asked what it loads before this request (a bug): report \
                 it with the line that asked for it"
                    .to_string(),
            ),
        }
    }
}

/// The window's control lines: from stdin (`--stdin`), from its control socket (`--control`)
/// or both, and the frame `view.screenshot` answers.
pub struct Control {
    stdin: Option<Receiver<Result<String, String>>>,
    #[cfg(unix)]
    socket: Option<ControlSocket>,
    frame: LatestFrame,
}

impl Control {
    /// A control over no channel yet, answering `view.screenshot` with the frame kept in
    /// `frame` (the host's `Frame`: give the game the same one).
    pub fn new(frame: LatestFrame) -> Control {
        Control {
            stdin: None,
            #[cfg(unix)]
            socket: None,
            frame,
        }
    }

    /// With the lines of stdin, as [`Control::read_stdin`] reads them.
    pub fn with_stdin(mut self, lines: Receiver<Result<String, String>>) -> Control {
        self.stdin = Some(lines);
        self
    }

    /// With the lines of the window's control socket.
    #[cfg(unix)]
    pub fn with_socket(mut self, socket: ControlSocket) -> Control {
        self.socket = Some(socket);
        self
    }

    /// The frame it answers `view.screenshot` with, for the game's host.
    pub fn frame(&self) -> &LatestFrame {
        &self.frame
    }

    /// Whether anyone can drive the window through it.
    pub fn is_driven(&self) -> bool {
        #[cfg(unix)]
        if self.socket.is_some() {
            return true;
        }
        self.stdin.is_some()
    }

    /// Reads stdin's lines on a thread until stdin ends (at most the protocol's request size
    /// each), calling `wake` for each one so the window answers it; too long a line, or one
    /// that is not UTF-8, comes through as its error.
    pub fn read_stdin(wake: impl Fn() + Send + 'static) -> Receiver<Result<String, String>> {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut input = stdin.lock();
            loop {
                let line = match gamecraft_automation::read_line(&mut input, MAX_REQUEST_BYTES) {
                    Ok(gamecraft_automation::Line::End) | Err(_) => break,
                    Ok(gamecraft_automation::Line::TooLong) => Err(format!(
                        "the request is longer than {MAX_REQUEST_BYTES} bytes; send a shorter line"
                    )),
                    Ok(gamecraft_automation::Line::Bytes(bytes)) => String::from_utf8(bytes)
                        .map_err(|_| "the request is not valid UTF-8".to_string()),
                };
                if sender.send(line).is_err() {
                    break;
                }
                wake();
            }
        });
        receiver
    }

    /// The next line of stdin, if one arrived.
    fn next_stdin(&self) -> Option<Result<String, String>> {
        match self.stdin.as_ref()?.try_recv() {
            Ok(line) => Some(line),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    /// Runs the control lines that arrived since the last call on `game`, each through the
    /// session between two frames, and answers each where it came from (`out` for stdin, the
    /// connection for the socket). A line that runs `view.screenshot` gets the window's frame
    /// first: `window`'s picture of it, or why it cannot; one that runs `graph.state` gets what
    /// the latest frame played, and one that runs `view.stats` what the last frames cost.
    /// Returns how many lines were answered (a blank line counts: it gets no reply).
    pub fn serve(
        &mut self,
        game: &mut Game,
        window: &mut dyn Window,
        out: &mut dyn Write,
    ) -> usize {
        let mut answered = 0;
        while let Some(line) = self.next_stdin() {
            let reply = self.run(game, line, window);
            if let Some(reply) = reply {
                let _ = writeln!(out, "{reply}");
                let _ = out.flush();
            }
            answered += 1;
        }
        #[cfg(unix)]
        while let Some(request) = self.next_socket() {
            let reply = self.run(
                game,
                request.line().map(str::to_string).map_err(str::to_string),
                window,
            );
            request.answer(reply);
            answered += 1;
        }
        // What the server answered a request this window sent while it is joined: told on
        // stdout, each naming its request.
        for line in game.take_net_lines() {
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        }
        answered
    }

    /// The next line of the control socket, if one arrived.
    #[cfg(unix)]
    fn next_socket(&mut self) -> Option<gamecraft_automation::SocketRequest> {
        self.socket.as_mut()?.take_line()
    }

    /// One line on the session: the frame first when the line runs `view.screenshot`, what
    /// the latest frame played when it runs `graph.state` (after the frame, so a batch that
    /// takes both tells of the picture it took), the streamer when it runs `view.streaming`
    /// (after both, so the picture is the one before the command), and what the last frames
    /// cost when it runs `view.stats` (after all: the command's `reset` reaches the window
    /// with the asking). A line is asked once: the steps of a batch all get the answer of its
    /// first `view.streaming` and its first `view.stats`.
    fn run(
        &self,
        game: &mut Game,
        line: Result<String, String>,
        window: &mut dyn Window,
    ) -> Option<String> {
        match line {
            Ok(line) => {
                if asks_for_frame(&line) {
                    self.frame.keep(window.picture(game));
                }
                if asks_for(&line, "graph.state") {
                    self.frame.keep_played(window.played());
                }
                if asks_for(&line, "view.streaming") {
                    let asked = streaming_ask(&line).and_then(|ask| window.streaming(game, ask));
                    self.frame.keep_streaming(asked);
                }
                if asks_for(&line, "view.stats") {
                    let asked = stats_reset(&line).and_then(|reset| window.stats(game, reset));
                    self.frame.keep_stats(asked);
                }
                if asks_for(&line, "view.loading") {
                    let asked = loading_back(&line).and_then(|back| window.loading(game, back));
                    self.frame.keep_loading(asked);
                }
                game.control(&line)
            }
            Err(why) => Some(control_request_error_line(&why)),
        }
    }
}

/// Whether a control line runs `view.screenshot`: as an `engine.execute`, or as a step of a
/// `batch`.
pub fn asks_for_frame(line: &str) -> bool {
    asks_for(line, "view.screenshot")
}

/// Whether a control line runs the command `command`: as an `engine.execute`, or as a step of
/// a `batch`. The text is searched first (cheap); a line that is no such request gets nothing
/// from the window, and the protocol answers it.
pub fn asks_for(line: &str, command: &str) -> bool {
    if !line.contains(command) {
        return false;
    }
    let Ok(Value::Object(request)) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    let runs_it = |step: &Value| step.get("command").and_then(Value::as_str) == Some(command);
    let params = request.get("params");
    match request.get("method").and_then(Value::as_str) {
        Some("engine.execute") => params.is_some_and(runs_it),
        Some("batch") => params
            .and_then(|p| p.get("steps"))
            .and_then(Value::as_array)
            .is_some_and(|steps| steps.iter().any(runs_it)),
        _ => false,
    }
}

/// The parameters of the first step of a control line that runs `command`: of the
/// `engine.execute` itself, or of the first step of a `batch` that does.
fn first_step<'a>(request: &'a Value, command: &str) -> Option<&'a Value> {
    let params = request.get("params")?;
    let runs = |step: &Value| step.get("command").and_then(Value::as_str) == Some(command);
    match request.get("method").and_then(Value::as_str) {
        Some("engine.execute") => runs(params).then(|| params.get("params")).flatten(),
        Some("batch") => params
            .get("steps")?
            .as_array()?
            .iter()
            .find(|step| runs(step))?
            .get("params"),
        _ => None,
    }
}

/// What the `view.streaming` of a control line asks ([`StreamingAsk::read`]): an error for a
/// line that is not JSON, that runs no such command, or whose parameters are wrong.
fn streaming_ask(line: &str) -> Result<StreamingAsk, String> {
    let request: Value =
        serde_json::from_str(line).map_err(|e| format!("the line is not JSON: {e}"))?;
    let params = first_step(&request, "view.streaming")
        .ok_or_else(|| "no step of the line runs view.streaming".to_string())?;
    // The command's name is put in front once, by the host that answers the line.
    StreamingAsk::read(Some(params)).map_err(|why| {
        why.strip_prefix("view.streaming: ")
            .unwrap_or(&why)
            .to_string()
    })
}

/// Whether the `view.stats` of a control line asks the window to forget its frames: an error
/// for a line that is not JSON, that runs no such command, or whose `reset` is wrong.
fn stats_reset(line: &str) -> Result<bool, String> {
    let request: Value =
        serde_json::from_str(line).map_err(|e| format!("the line is not JSON: {e}"))?;
    let params = first_step(&request, "view.stats")
        .ok_or_else(|| "no step of the line runs view.stats".to_string())?;
    match params.get("reset") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(reset)) => Ok(*reset),
        Some(other) => Err(format!(
            "view.stats: `reset` must be true or false, got {}",
            match other {
                Value::Number(_) => "a number",
                Value::String(_) => "a string",
                Value::Array(_) => "an array",
                _ => "an object",
            }
        )),
    }
}

/// Whether the `view.loading` of a control line asks the window to leave a failed loading:
/// an error for a line that is not JSON, that runs no such command, or whose `back` is wrong.
fn loading_back(line: &str) -> Result<bool, String> {
    let request: Value =
        serde_json::from_str(line).map_err(|e| format!("the line is not JSON: {e}"))?;
    // A step without parameters leaves nothing.
    let params = first_step(&request, "view.loading").unwrap_or(&Value::Null);
    match params.get("back") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(back)) => Ok(*back),
        Some(other) => Err(format!(
            "view.loading: `back` must be true or false, got {other}"
        )),
    }
}

/// The reply to a line that could not be read.
fn control_request_error_line(why: &str) -> String {
    serde_json::json!({"id": null, "ok": false, "error": why}).to_string()
}
