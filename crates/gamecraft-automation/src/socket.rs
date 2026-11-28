//! The control channel of the window, native and Unix only: a socket in the file system that
//! takes the JSON-lines protocol of [`crate::rpc`], and the bridge's end of it.
//!
//! `gamecraft --control PATH` listens ([`ControlSocket`]) and answers each line between two of
//! its frames, as it does for `--stdin`; `gamecraft-cli mcp --bridge PATH` ([`Bridge`]) sends
//! the protocol's requests there and brings the replies back, so the MCP tools run on the
//! window's session. Windows gets a named pipe later (`docs/decisions.md`).
//!
//! One connection at a time: a window is one person's, and an agent that attaches talks to that
//! window alone; a second client waits in the socket's backlog until the first disconnects. The
//! reader thread never touches the session: it hands each line to the owner's thread
//! ([`ControlSocket::take_line`]) and waits for the answer there. A client that does not read its
//! answers loses its connection after a while ([`WRITE_TIMEOUT_S`]); the window never waits on
//! it.

use crate::lines::too_long_message;
use crate::{Line, MAX_REPLY_BYTES, MAX_REQUEST_BYTES, read_line};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

/// How long the reader thread may wait to write an answer to a connection, seconds: a client
/// that stopped reading loses its connection instead of holding the window's channel.
const WRITE_TIMEOUT_S: u64 = 30;
/// How long the reader thread waits between two tries to accept a connection, milliseconds: it
/// never blocks longer, so it sees at once when the owner is gone.
const ACCEPT_POLL_MS: u64 = 10;
/// How long the reader thread waits before it tries to accept again after the socket refused
/// a connection.
const RETRY_MS: u64 = 50;

/// The window's end of the control socket: a thread accepts one connection at a time and hands
/// each of its lines to [`ControlSocket::take_line`], which the owner calls between two of its
/// frames. The socket file goes with it.
#[derive(Debug)]
pub struct ControlSocket {
    path: PathBuf,
    requests: Receiver<SocketRequest>,
    /// Cleared when the owner lets the socket go: the reader thread ends at its next try to
    /// accept a connection.
    alive: Arc<AtomicBool>,
}

/// One line read from a connection of the control socket, and where its answer goes.
#[derive(Debug)]
pub struct SocketRequest {
    line: Result<String, String>,
    answer: Sender<Option<String>>,
}

impl SocketRequest {
    /// The line as read: `Err` for one too long or not UTF-8, with the sentence for the client.
    pub fn line(&self) -> Result<&str, &str> {
        self.line.as_deref().map_err(String::as_str)
    }

    /// Answers the client that sent the line: the reply line, as [`crate::rpc::handle_line`]
    /// gives it; `None` for a blank line, which gets none. The connection stays open for the
    /// next line.
    pub fn answer(self, reply: Option<String>) {
        let _ = self.answer.send(reply);
    }
}

impl ControlSocket {
    /// Listens on a Unix domain socket at `path`. A socket file a window that crashed left
    /// behind is taken over; a window that listens there already is not, and the error says
    /// so. `wake` is called whenever a line arrives, on the reader's thread, so an owner that
    /// sleeps wakes and calls [`ControlSocket::take_line`]. The error names the path and what is
    /// wrong.
    pub fn listen(path: &Path, wake: impl Fn() + Send + 'static) -> Result<ControlSocket, String> {
        let listener = bind(path)?;
        let (sender, requests) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        let readers_alive = alive.clone();
        let reader = std::thread::Builder::new()
            .name("control-socket".into())
            .spawn(move || accept_loop(listener, sender, wake, readers_alive));
        if let Err(e) = reader {
            let _ = std::fs::remove_file(path);
            return Err(format!(
                "the control socket `{}` cannot start its reader thread: {e}",
                path.display()
            ));
        }
        Ok(ControlSocket {
            path: path.to_path_buf(),
            requests,
            alive,
        })
    }

    /// Where it listens.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The next line that arrived, if any: the owner calls this between two frames and answers
    /// what it gets ([`SocketRequest::answer`]).
    pub fn take_line(&mut self) -> Option<SocketRequest> {
        match self.requests.try_recv() {
            Ok(request) => Some(request),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }
}

impl Drop for ControlSocket {
    fn drop(&mut self) {
        // The reader thread ends at its next try to accept (at most `ACCEPT_POLL_MS` later).
        // The file is this socket's no longer; a window that starts here makes its own.
        self.alive.store(false, Ordering::Release);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Binds the socket at `path`, taking over the file a window that crashed left behind.
fn bind(path: &Path) -> Result<UnixListener, String> {
    let refused = match UnixListener::bind(path) {
        Ok(listener) => return Ok(listener),
        Err(e) => e,
    };
    let existing = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => {
            return Err(format!(
                "the control socket `{}` cannot listen: {refused}",
                path.display()
            ));
        }
    };
    if !existing.file_type().is_socket() {
        return Err(format!(
            "the control socket `{}` cannot listen: something that is not a socket is there \
             already; give --control the path of a socket to make",
            path.display()
        ));
    }
    // A socket that answers a connection is a window's; one that does not is left behind.
    match UnixStream::connect(path) {
        Ok(_) => Err(format!(
            "another window already listens on `{}`; give each window a path of its own \
             (--control PATH)",
            path.display()
        )),
        Err(_) => {
            std::fs::remove_file(path).map_err(|e| {
                format!(
                    "the control socket `{}` cannot take over the socket file a window left \
                     behind: {e}",
                    path.display()
                )
            })?;
            UnixListener::bind(path)
                .map_err(|e| format!("the control socket `{}` cannot listen: {e}", path.display()))
        }
    }
}

/// Accepts one connection at a time and reads it until it ends, polling so the owner's going
/// away is seen; `Err` from [`read_connection`] (the owner is gone) ends the thread too.
fn accept_loop(
    listener: UnixListener,
    sender: Sender<SocketRequest>,
    wake: impl Fn(),
    alive: Arc<AtomicBool>,
) {
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    while alive.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                // Blocking, whatever the listener is (some systems hand a connection the
                // listener's flags), and never waited on for longer than a write may take.
                if stream.set_nonblocking(false).is_err()
                    || stream
                        .set_write_timeout(Some(Duration::from_secs(WRITE_TIMEOUT_S)))
                        .is_err()
                {
                    continue;
                }
                if read_connection(&mut stream, &sender, &wake).is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(ACCEPT_POLL_MS));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(RETRY_MS)),
        }
    }
}

/// Hands the lines of one connection to the owner, one at a time, and writes each answer back
/// before the next is read. `Err` when the owner is gone; a connection that breaks ends
/// quietly.
fn read_connection(
    stream: &mut UnixStream,
    sender: &Sender<SocketRequest>,
    wake: &impl Fn(),
) -> Result<(), ()> {
    let mut reader = match stream.try_clone() {
        Ok(copy) => BufReader::new(copy),
        Err(_) => return Ok(()),
    };
    let mut writer = BufWriter::new(stream);
    loop {
        let line = match read_line(&mut reader, MAX_REQUEST_BYTES) {
            Ok(Line::End) | Err(_) => return Ok(()),
            Ok(Line::TooLong) => Err(too_long_message()),
            Ok(Line::Bytes(bytes)) => String::from_utf8(bytes)
                .map_err(|_| "the request line is not valid UTF-8".to_string()),
        };
        let (answer, answers) = channel();
        if sender.send(SocketRequest { line, answer }).is_err() {
            return Err(());
        }
        wake();
        match answers.recv() {
            Ok(Some(reply)) => {
                let written = writeln!(writer, "{reply}").and_then(|()| writer.flush());
                if written.is_err() {
                    return Ok(());
                }
            }
            Ok(None) => {}
            Err(_) => return Err(()),
        }
    }
}

/// The bridge's end of the control socket: sends each request of the JSON-lines protocol to
/// the window and brings its reply back. It connects at the first request, and again after a
/// connection failed; a window that is not there is an error of the request that needed it.
#[derive(Debug)]
pub struct Bridge {
    path: PathBuf,
    connection: Option<BufReader<UnixStream>>,
    next_id: u64,
}

impl Bridge {
    /// A bridge to the window that listens on `path`.
    pub fn new(path: &Path) -> Bridge {
        Bridge {
            path: path.to_path_buf(),
            connection: None,
            next_id: 1,
        }
    }

    /// The window's socket.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// One request, `method` with `params`, and the window's `result`. `Err` is the window's
    /// own `error` sentence, or why the window could not be asked or did not answer.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = json!(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let line = json!({"id": id.clone(), "method": method, "params": params}).to_string();
        if line.len() > MAX_REQUEST_BYTES {
            return Err(format!(
                "{method}: the request is {} bytes, over the limit of {MAX_REQUEST_BYTES} bytes; \
                 send less at a time",
                line.len()
            ));
        }
        self.round_trip(&line)
            .and_then(|reply| Self::result(&id, method, &reply))
    }

    /// Sends `line` and reads the window's reply: connects first when needed, and drops a
    /// connection that failed, so the next request connects again.
    fn round_trip(&mut self, line: &str) -> Result<String, String> {
        if self.connection.is_none() {
            self.connection = Some(self.connect()?);
        }
        let outcome = self.connection.as_mut().map_or(
            Err("the request could not be sent".to_string()),
            |reader| {
                reader
                    .get_mut()
                    .write_all(line.as_bytes())
                    .and_then(|()| reader.get_mut().write_all(b"\n"))
                    .and_then(|()| reader.get_mut().flush())
                    .map_err(|e| format!("the request could not be sent: {e}"))?;
                read_reply(reader)
            },
        );
        if outcome.is_err() {
            self.connection = None;
        }
        outcome.map_err(|why| self.gone(why))
    }

    /// Connects to the window; the error says how to get a window.
    fn connect(&self) -> Result<BufReader<UnixStream>, String> {
        UnixStream::connect(&self.path)
            .map(BufReader::new)
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound | ErrorKind::ConnectionRefused => self.gone(format!(
                    "no window listens there ({})",
                    match e.kind() {
                        ErrorKind::NotFound => "there is no socket file",
                        _ => "nothing accepts a connection on the socket file",
                    }
                )),
                _ => format!(
                    "the window's control socket `{}` cannot be reached: {e}",
                    self.path.display()
                ),
            })
    }

    /// The sentence that says the window at this bridge's path is not answering, and how to
    /// start it.
    fn gone(&self, why: String) -> String {
        format!(
            "the window at `{}` does not answer: {why}; start it with `gamecraft --control {}`",
            self.path.display(),
            self.path.display()
        )
    }

    /// The `result` of the window's reply line, or its `error`.
    fn result(id: &Value, method: &str, reply: &str) -> Result<Value, String> {
        let reply: Value = serde_json::from_str(reply)
            .map_err(|e| format!("{method}: the window's reply is not JSON (a bug): {e}"))?;
        if reply.get("id") != Some(id) {
            let got = reply.get("id").map(ToString::to_string).unwrap_or_default();
            return Err(format!(
                "{method}: the window answered with id {got}, not {id} as asked (a bug in the \
                 window or in this bridge)"
            ));
        }
        if reply.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(reply.get("result").cloned().unwrap_or(Value::Null));
        }
        Err(reply.get("error").and_then(Value::as_str).map_or_else(
            || format!("{method}: the window refused the request without saying why"),
            |error| error.to_string(),
        ))
    }
}

/// Reads the window's reply line.
fn read_reply(reader: &mut impl BufRead) -> Result<String, String> {
    match read_line(reader, MAX_REPLY_BYTES) {
        Ok(Line::End) => Err("it closed its connection before answering".to_string()),
        Ok(Line::TooLong) => Err(format!(
            "its reply is longer than the limit of {MAX_REPLY_BYTES} bytes"
        )),
        Ok(Line::Bytes(bytes)) => {
            String::from_utf8(bytes).map_err(|_| "its reply is not valid UTF-8".to_string())
        }
        Err(e) if e.kind() == ErrorKind::ConnectionReset || e.kind() == ErrorKind::BrokenPipe => {
            Err("it closed its connection before answering".to_string())
        }
        Err(e) => Err(format!("the connection to it failed: {e}")),
    }
}
