//! The control lines of the native window (`--stdin`, `--control`): where they come from, how
//! each is answered between two frames, and the frame `view.screenshot` takes.
//!
//! Both channels are read on threads of their own that never touch the session: stdin by
//! [`Control::read_stdin`], the socket by `gamecraft_automation::ControlSocket`. Each line goes
//! through [`Game::control`] on the window's own thread, between two frames, so it runs at a
//! tick boundary and the journal records it. A reply goes where its line came from: stdout for
//! stdin (so stdout carries nothing else), the connection for the socket.
//!
//! `view.screenshot` is answered from the window's latest frame: [`Control::serve`] sees that a
//! line runs the command and asks the window for the frame first (`picture`), which keeps it in
//! [`LatestFrame`] for the host the command runs on. One frame per line: every
//! `view.screenshot` of a batch shows the world as it was when the batch began.

use crate::game::Game;
use gamecraft_automation::{MAX_REQUEST_BYTES, Rendered};
use serde_json::Value;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};

#[cfg(unix)]
use gamecraft_automation::ControlSocket;

/// The window's latest frame for `view.screenshot`: a handle shared by the control
/// ([`Control::new`]) and by the game's host ([`Game::set_frame`]). What [`Control::serve`]
/// asked the window for right before a line that runs the command is what the host's `Frame`
/// answers.
#[derive(Clone, Default)]
pub struct LatestFrame(Rc<RefCell<Option<Result<Rendered, String>>>>);

impl LatestFrame {
    /// A new one: no frame yet. Clone it for the game and for the control.
    pub fn new() -> LatestFrame {
        LatestFrame::default()
    }

    /// Keeps `frame` as the window's latest frame: the answer of the `view.screenshot` that
    /// is about to run.
    pub fn keep(&self, frame: Result<Rendered, String>) {
        *self.0.borrow_mut() = Some(frame);
    }
}

impl gamecraft_automation::Frame for LatestFrame {
    fn frame(&mut self) -> Result<Rendered, String> {
        let kept = self.0.borrow();
        match kept.as_ref() {
            Some(result) => result.clone(),
            None => Err(
                "the window took no frame for this request (a bug): report it with the line \
                 that asked for it"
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
    /// first: `picture` draws it as the window shows `game` now, or says why it cannot. Returns
    /// how many lines were answered (a blank line counts: it gets no reply).
    pub fn serve(
        &mut self,
        game: &mut Game,
        picture: &mut dyn FnMut(&mut Game) -> Result<Rendered, String>,
        out: &mut dyn Write,
    ) -> usize {
        let mut answered = 0;
        while let Some(line) = self.next_stdin() {
            let reply = self.run(game, line, picture);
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
                picture,
            );
            request.answer(reply);
            answered += 1;
        }
        answered
    }

    /// The next line of the control socket, if one arrived.
    #[cfg(unix)]
    fn next_socket(&mut self) -> Option<gamecraft_automation::SocketRequest> {
        self.socket.as_mut()?.take_line()
    }

    /// One line on the session: the frame first when the line runs `view.screenshot`.
    fn run(
        &self,
        game: &mut Game,
        line: Result<String, String>,
        picture: &mut dyn FnMut(&mut Game) -> Result<Rendered, String>,
    ) -> Option<String> {
        match line {
            Ok(line) => {
                if asks_for_frame(&line) {
                    self.frame.keep(picture(game));
                }
                game.control(&line)
            }
            Err(why) => Some(control_request_error_line(&why)),
        }
    }
}

/// Whether a control line runs `view.screenshot`: as an `engine.execute`, or as a step of a
/// `batch`. The text is searched first (cheap); a line that is no such request gets no frame,
/// and the protocol answers it.
pub fn asks_for_frame(line: &str) -> bool {
    const ID: &str = "view.screenshot";
    if !line.contains(ID) {
        return false;
    }
    let Ok(Value::Object(request)) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    let runs_it = |step: &Value| step.get("command").and_then(Value::as_str) == Some(ID);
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

/// The reply to a line that could not be read.
fn control_request_error_line(why: &str) -> String {
    serde_json::json!({"id": null, "ok": false, "error": why}).to_string()
}
