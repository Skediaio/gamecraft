//! The network over sockets (`docs/design/networking.md`, *Transport*, step 5): a headless
//! server (`gamecraft-cli serve --file WORLD --net ADDR`) and a headless client
//! (`gamecraft-cli join ws://ADDR/ --file WORLD`), WebSocket over TCP.
//!
//! The protocol and its state machines are `gamecraft-net`'s, pure; what is here is what a
//! host owns: the clock (sixty ticks a second), the threads (one accepts, one reads each
//! connection, one reads standard input) and the sockets. The game loop owns the engine's
//! session and the network session; the other threads only hand it bytes through a channel.
//! The server's standard input still takes the JSON-lines protocol, between two ticks, so an
//! agent steers a world that is being played (AGENTS.md rule 6); a command that changed the
//! world goes out to the clients in journal order.
//!
//! The bind address is `127.0.0.1` unless another is given: a server is opened to a network
//! on purpose. `wss://` (TLS) is not spoken here: put the server behind a proxy that ends TLS.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gamecraft_automation::{Host, NetBackend, rpc};
use gamecraft_net::ws::{self, FrameReader, Incoming};
use gamecraft_net::{
    ClientId, ClientState, Hello, NetClient, NetServer, Plan, Role, ServerConfig, SessionConfig,
    capture,
};
use gamecraft_world::World;
use serde_json::{Map, Value, json};

use crate::args::Args;
use crate::{CliError, Res, commands, help};

/// Ticks a second.
const RATE: u64 = 60;

/// How often a server with an epoch folder writes an epoch away, ticks: ten minutes.
const EPOCH_TICKS: u64 = 36_000;

/// The most connections a server takes; one more is refused at the handshake.
const MAX_CONNECTIONS: u32 = 256;

/// How long a handshake may take.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a write to a client may block before the client is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_millis(500);

/// The engine's name in a hello: the build that must match.
pub fn engine() -> String {
    format!("gamecraft {}", env!("CARGO_PKG_VERSION"))
}

/// The fingerprint of the project both sides opened: FNV-1a over the document's JSON.
pub fn fingerprint(world: &World) -> u64 {
    let text = world.to_json_unchecked().unwrap_or_default().into_bytes();
    text.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What the threads hand the game loop.
enum Note {
    /// A connection opened, with the stream the loop writes to.
    Opened(ClientId, TcpStream),
    /// A packet from a connection.
    Packet(ClientId, Vec<u8>),
    /// A connection closed or failed.
    Closed(ClientId),
    /// A line of the JSON-lines protocol on standard input.
    Line(String),
}

/// The server's network session as the host's commands see it (`net.state`, `net.role`,
/// `net.kick`): shared with the game loop, which runs on the same thread and borrows it only
/// between two of the host's commands.
struct Shared {
    net: Rc<RefCell<NetServer>>,
    now: Rc<Cell<u64>>,
    epochs: Rc<Epochs>,
}

/// Where the server's epochs go and how many were dropped for want of a folder: in
/// `net.state`, so an agent sees that a run's history is being lost (AGENTS.md rule 4).
struct Epochs {
    dir: Option<String>,
    dropped: Cell<u64>,
}

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut NetServer) -> T) -> Result<T, String> {
        let mut net = self
            .net
            .try_borrow_mut()
            .map_err(|_| "the network session is busy; try again".to_string())?;
        Ok(f(&mut net))
    }
}

impl NetBackend for Shared {
    fn set_role(&mut self, seat: u32, role: &str) -> Result<Value, String> {
        let Some(parsed) = Role::parse(role) else {
            return Err(format!(
                "net.role: `role` is `{role}`; give player, spectator or game_master"
            ));
        };
        self.with(|net| {
            net.set_role(seat, parsed)?;
            let entities: Vec<u64> = net
                .seats()
                .into_iter()
                .find(|(id, ..)| *id == seat)
                .map(|(_, _, _, owned)| owned.iter().map(|id| id.0).collect())
                .unwrap_or_default();
            Ok::<Value, gamecraft_net::NetError>(
                json!({"seat": seat, "role": parsed.name(), "entities": entities}),
            )
        })?
        .map_err(|e| format!("net.role: {e}"))
    }

    fn kick(&mut self, seat: u32, reason: &str) -> Result<Value, String> {
        self.with(|net| net.kick(seat, reason))?
            .map_err(|e| format!("net.kick: {e}"))?;
        Ok(json!({"seat": seat, "kicked": true}))
    }

    fn state(&mut self) -> Result<Value, String> {
        let now = self.now.get();
        let mut state = self.with(|net| net.state_json(now))?;
        if let Some(object) = state.as_object_mut() {
            object.insert(
                "epochs".to_string(),
                json!({"dir": self.epochs.dir, "dropped": self.epochs.dropped.get()}),
            );
        }
        Ok(state)
    }
}

/// Reads a client's opening handshake off `stream` and answers it.
fn handshake(stream: &mut TcpStream) -> Result<(), String> {
    stream
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the connection closed during the handshake".into());
        }
        buffer.extend_from_slice(chunk.get(..n).unwrap_or_default());
        if let Some(end) = ws::header_end(&buffer).map_err(|e| e.to_string())? {
            break end;
        }
    };
    let request = buffer.get(..end).unwrap_or_default();
    match ws::read_upgrade(request) {
        Ok(upgrade) => stream
            .write_all(&ws::accept_response(&upgrade.key))
            .map_err(|e| e.to_string()),
        Err(error) => {
            let _ = stream.write_all(&ws::refuse_response(&error.to_string()));
            Err(error.to_string())
        }
    }
}

/// Reads frames off a connection until it closes, handing the packets to the loop.
fn read_connection(id: ClientId, mut stream: TcpStream, notes: Sender<Note>) {
    let _ = stream.set_read_timeout(None);
    let mut frames = FrameReader::new(true);
    let mut chunk = vec![0u8; 16 * 1024];
    'reading: loop {
        let n = match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        frames.push(chunk.get(..n).unwrap_or_default());
        loop {
            match frames.next_frame() {
                Ok(None) => break,
                Ok(Some(Incoming::Message(packet))) => {
                    if notes.send(Note::Packet(id, packet)).is_err() {
                        break 'reading;
                    }
                }
                Ok(Some(Incoming::Ping(payload))) => {
                    let _ = stream.write_all(&ws::pong(&payload, None));
                }
                Ok(Some(Incoming::Pong)) => {}
                Ok(Some(Incoming::Close)) | Err(_) => break 'reading,
            }
        }
    }
    let _ = notes.send(Note::Closed(id));
}

/// Accepts connections on `listener` for as long as the loop listens.
fn accept(listener: TcpListener, notes: Sender<Note>) {
    let mut next = 1_u32;
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        if next > MAX_CONNECTIONS {
            let _ = stream.write_all(&ws::refuse_response("the server is full"));
            continue;
        }
        let id = ClientId(next);
        next += 1;
        let notes = notes.clone();
        std::thread::spawn(move || {
            if handshake(&mut stream).is_err() {
                return;
            }
            let _ = stream.set_nodelay(true);
            let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
            let Ok(writer) = stream.try_clone() else {
                return;
            };
            if notes.send(Note::Opened(id, writer)).is_ok() {
                read_connection(id, stream, notes);
            }
        });
    }
}

/// Reads standard input's lines for the loop.
fn read_stdin(notes: Sender<Note>) {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else {
            break;
        };
        if notes.send(Note::Line(line)).is_err() {
            break;
        }
    }
}

/// The length of the host session's journal: where the document stream stands.
fn journal_len(host: &Host) -> u64 {
    gamecraft_net::total_journal(host.session())
}

/// Ends the journal's epoch when it is due: every [`EPOCH_TICKS`] with an epoch folder, and
/// always before the journal fills (three quarters of its cap), so a run of hours never stops
/// recording. With a folder the epoch is written there (`net.save`); without, it is dropped,
/// said on standard error each time and counted in `net.state`'s `epochs.dropped`.
fn epoch_due(host: &mut Host, epochs: &Epochs, since: &mut u64, now: u64) {
    let epoch_dir = epochs.dir.as_deref();
    let entries = host.session().journal().map_or(0, |j| j.entries.len());
    let full = entries >= host.session().journal_cap() / 4 * 3;
    let timed = epoch_dir.is_some() && now.saturating_sub(*since) >= EPOCH_TICKS;
    if !full && !timed {
        return;
    }
    *since = now;
    match epoch_dir {
        Some(dir) => match host.execute("net.save", &json!({"dir": dir})) {
            Ok(saved) => eprintln!(
                "gamecraft-cli: saved {}",
                saved.get("path").unwrap_or(&Value::Null)
            ),
            Err(e) => eprintln!("gamecraft-cli: the epoch was not saved: {e}"),
        },
        None => {
            if host.session_mut().begin_epoch().is_ok() {
                epochs.dropped.set(epochs.dropped.get().saturating_add(1));
                eprintln!(
                    "gamecraft-cli: warning: the journal was full; a new epoch starts and the \
                     old one is dropped ({} dropped so far), so this run can no longer be \
                     replayed or recovered: give --epoch-dir to keep its epochs",
                    epochs.dropped.get()
                );
            }
        }
    }
}

/// `gamecraft-cli serve --file WORLD --net ADDR [--ticks N]`: the world played and served.
pub fn serve(mut host: Host, addr: &str, ticks: Option<u64>, epoch_dir: Option<&str>) -> Res {
    let listener = TcpListener::bind(addr)
        .map_err(|e| CliError::Failed(format!("cannot listen on {addr}: {e}")))?;
    let bound = listener
        .local_addr()
        .map_err(|e| CliError::Failed(format!("cannot read the address listened on: {e}")))?;
    eprintln!("gamecraft-cli: serving the world on ws://{bound}/");
    let document = host.session().document().clone();
    if host.session().live().is_none() {
        host.session_mut()
            .run("sim.start", &json!({}))
            .map_err(|e| CliError::Failed(format!("the world does not play: {e}")))?;
    }
    let config = SessionConfig {
        fingerprint: fingerprint(&document),
        engine: engine(),
        ..SessionConfig::default()
    };
    let net = NetServer::new(config, ServerConfig::default(), &document)
        .map_err(|e| CliError::Failed(e.to_string()))?;
    let net = Rc::new(RefCell::new(net));
    let clock = Rc::new(Cell::new(0));
    let epochs = Rc::new(Epochs {
        dir: epoch_dir.map(str::to_string),
        dropped: Cell::new(0),
    });
    if epoch_dir.is_none() {
        eprintln!(
            "gamecraft-cli: no --epoch-dir: the journal's epochs are not kept, and a run long \
             enough to fill the journal drops its oldest epoch (net.state counts them)"
        );
    }
    host.set_net(Some(Box::new(Shared {
        net: net.clone(),
        now: clock.clone(),
        epochs: epochs.clone(),
    })));

    let (notes, inbox) = channel();
    let accepting = notes.clone();
    std::thread::spawn(move || accept(listener, accepting));
    std::thread::spawn(move || read_stdin(notes));
    let mut writers: BTreeMap<ClientId, TcpStream> = BTreeMap::new();
    let mut out = std::io::stdout();
    let started = Instant::now();
    let mut now = host.session().live().map_or(0, |sim| sim.tick());
    let first = now;
    let mut epoch_since = now;
    loop {
        now += 1;
        if ticks.is_some_and(|ticks| now - first > ticks) {
            break;
        }
        // Sixty ticks a second of wall time, from the start: a slow tick is caught up.
        let due = started + Duration::from_micros((now - first) * 1_000_000 / RATE);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        clock.set(now);
        take_notes(&inbox, &mut host, &net, &mut writers, &mut out, now);
        let Ok(mut served) = net.try_borrow_mut() else {
            continue;
        };
        // The seats' commands, in seat order, each checked against its right.
        served.run_requests(now, host.session_mut());
        for (_, entity, input) in served.take_inputs(now) {
            let mut params = input;
            params.insert("entity".to_string(), json!(entity.0));
            // An input the engine refuses is the client's mistake: it is dropped.
            let _ = host.session_mut().run("sim.input", &Value::Object(params));
        }
        let _ = host.session_mut().run("sim.step", &json!({"ticks": 1}));
        // `net.save` asks the network session whether it serves: it is let go meanwhile.
        drop(served);
        epoch_due(&mut host, &epochs, &mut epoch_since, now);
        let Ok(mut net) = net.try_borrow_mut() else {
            continue;
        };
        let Some(sim) = host.session().live() else {
            return Err(CliError::Failed(
                "the simulation stopped (sim.stop); the network server stops with it".into(),
            ));
        };
        let replicas = capture(sim);
        net.note_owners(now, sim);
        // What the step showed the players (a trigger's or a script's message, or the host's
        // own from standard input this tick), to the seats it is for.
        net.note_messages(now, host.session());
        let world = host.session().current_world();
        for (conn, packet) in net.send(now, world, &replicas) {
            let Some(writer) = writers.get_mut(&conn) else {
                continue;
            };
            if writer.write_all(&ws::frame(&packet, None)).is_err() {
                writers.remove(&conn);
                let _ = net.disconnect(conn);
            }
        }
    }
    Ok(())
}

/// Hands the loop what the threads brought since the last tick.
fn take_notes(
    inbox: &Receiver<Note>,
    host: &mut Host,
    net_cell: &RefCell<NetServer>,
    writers: &mut BTreeMap<ClientId, TcpStream>,
    out: &mut impl Write,
    now: u64,
) {
    while let Ok(note) = inbox.try_recv() {
        // Nothing else holds the session between two of the host's commands.
        let Ok(mut net) = net_cell.try_borrow_mut() else {
            return;
        };
        match note {
            Note::Opened(id, writer) => {
                if net.connect(id).is_ok() {
                    writers.insert(id, writer);
                }
            }
            Note::Packet(id, packet) => {
                // A bad packet is counted by the session and dropped.
                let _ = net.receive(now, id, &packet, host.session().current_world());
            }
            Note::Closed(id) => {
                writers.remove(&id);
                let _ = net.disconnect(id);
            }
            Note::Line(line) => {
                // The host's commands may ask the network session (`net.state`, `net.role`).
                drop(net);
                let before = journal_len(host);
                if let Some(reply) = rpc::handle_line(host, &line) {
                    let _ = writeln!(out, "{reply}");
                    let _ = out.flush();
                }
                let after = journal_len(host);
                if after != before
                    && let Ok(mut net) = net_cell.try_borrow_mut()
                {
                    let world = host.session().current_world();
                    let _ = net.sync_document(now, world, None, after);
                }
            }
        }
    }
}

/// `ws://HOST:PORT/PATH` as the address to connect to, the host header and the path.
pub fn parse_url(url: &str) -> Result<(String, String), CliError> {
    if url.starts_with("wss://") {
        return Err(CliError::Usage(format!(
            "`{url}`: wss:// (TLS) is not spoken by gamecraft-cli; join the server's ws:// \
             address, or end TLS in a proxy in front of it"
        )));
    }
    let Some(rest) = url.strip_prefix("ws://") else {
        return Err(CliError::Usage(format!(
            "`{url}`: a server's address is ws://HOST:PORT/, as `serve --net` prints it"
        )));
    };
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() || !authority.contains(':') {
        return Err(CliError::Usage(format!(
            "`{url}`: give the port, as in ws://127.0.0.1:7000/"
        )));
    }
    Ok((authority.to_string(), path))
}

/// A connection to a server, opened and upgraded.
fn connect(url: &str) -> Result<(TcpStream, FrameReader), CliError> {
    let (authority, path) = parse_url(url)?;
    let mut stream = TcpStream::connect(&authority)
        .map_err(|e| CliError::Failed(format!("cannot connect to {authority}: {e}")))?;
    let failed = |e: std::io::Error| CliError::Failed(format!("the handshake failed: {e}"));
    stream
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(failed)?;
    let key = gamecraft_math::Rng::new(u64::from(std::process::id())).next_u64();
    let mut bytes = [0u8; 16];
    bytes
        .iter_mut()
        .zip(key.to_le_bytes().iter().cycle())
        .enumerate()
        .for_each(|(i, (slot, b))| *slot = b ^ (i as u8));
    let (request, key) = ws::upgrade_request(&authority, &path, bytes);
    stream.write_all(&request).map_err(failed)?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        let n = stream.read(&mut chunk).map_err(failed)?;
        if n == 0 {
            return Err(CliError::Failed(
                "the server closed during the handshake".into(),
            ));
        }
        buffer.extend_from_slice(chunk.get(..n).unwrap_or_default());
        if let Some(end) = ws::header_end(&buffer).map_err(|e| CliError::Failed(e.to_string()))? {
            break end;
        }
    };
    ws::check_response(buffer.get(..end).unwrap_or_default(), &key)
        .map_err(|e| CliError::Failed(e.to_string()))?;
    let mut frames = FrameReader::new(false);
    frames.push(buffer.get(end..).unwrap_or_default());
    stream.set_nodelay(true).map_err(failed)?;
    Ok((stream, frames))
}

/// `gamecraft-cli join ws://ADDR/ --file WORLD [--name N] [--role R] [--ticks N]
/// [--walk YAW | --plan FILE]`: a headless client. It plays for `--ticks` (600) ticks, walking
/// towards `--walk` degrees, or following the seat's plan of `--plan` (`gamecraft_net::plan`:
/// walk to, take, put down, wait until near, send a command), and prints what it knows as
/// JSON: `net.state` of the client, the plan's state, the scenario's variables and objectives
/// and every entity of the world it shows. With a plan it stops early once the plan is done
/// or failed; a failed plan is exit code 1.
pub fn join(raw: &[String]) -> Res {
    let a = Args::parse(
        raw,
        &[
            "--file", "--pack", "--name", "--role", "--ticks", "--walk", "--plan",
        ],
        &[],
    )?;
    if a.help() {
        return commands::print(help::JOIN);
    }
    let Some(url) = a.positional(1)? else {
        return Err(CliError::Usage(
            "give the server's address: gamecraft-cli join ws://HOST:PORT/ --file WORLD".into(),
        ));
    };
    let file = a.value("--file")?.ok_or_else(|| {
        CliError::Usage("give the world the server plays with --file WORLD: both open it".into())
    })?;
    let host = commands::opened(file, None, a.value("--pack")?)?;
    let document = host.session().document().clone();
    let number = |flag: &str, default: f64| -> Result<f64, CliError> {
        match a.value(flag)? {
            None => Ok(default),
            Some(text) => text
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| CliError::Usage(format!("`{flag} {text}`: not a number"))),
        }
    };
    let ticks = number("--ticks", 600.0)?.clamp(1.0, 1_000_000.0) as u64;
    let walk = match a.value("--walk")? {
        Some(_) => Some(number("--walk", 0.0)?),
        None => None,
    };
    let mut plan = match a.value("--plan")? {
        None => None,
        Some(_) if walk.is_some() => {
            return Err(CliError::Usage(
                "give --walk or --plan, not both: a plan says where to walk".into(),
            ));
        }
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| CliError::Failed(format!("cannot read the plan {path}: {e}")))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| CliError::Usage(format!("the plan {path} is not JSON: {e}")))?;
            Some(
                Plan::from_json(&value)
                    .map_err(|e| CliError::Usage(format!("the plan {path}: {e}")))?,
            )
        }
    };
    let role = match a.value("--role")?.unwrap_or("player") {
        "player" => Role::Player,
        "spectator" => Role::Spectator,
        "game_master" => Role::GameMaster,
        other => {
            return Err(CliError::Usage(format!(
                "`--role {other}`: player, spectator or game_master"
            )));
        }
    };
    let hello = Hello {
        fingerprint: fingerprint(&document),
        engine: engine(),
        target: "native".to_string(),
        name: a.value("--name")?.unwrap_or("player").to_string(),
        role,
        token: 0,
    };
    let mut client =
        NetClient::new(hello, document).map_err(|e| CliError::Failed(e.to_string()))?;
    let (stream, mut frames) = connect(url)?;
    let (notes, inbox) = channel::<Option<Vec<u8>>>();
    let mut reader = stream
        .try_clone()
        .map_err(|e| CliError::Failed(format!("cannot read the connection: {e}")))?;
    let _ = reader.set_read_timeout(None);
    let mut writer = stream;
    // The frames that came with the handshake's answer first.
    std::thread::spawn(move || {
        let mut chunk = vec![0u8; 16 * 1024];
        loop {
            loop {
                match frames.next_frame() {
                    Ok(Some(Incoming::Message(packet))) => {
                        if notes.send(Some(packet)).is_err() {
                            return;
                        }
                    }
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(_) => {
                        let _ = notes.send(None);
                        return;
                    }
                }
            }
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => {
                    let _ = notes.send(None);
                    return;
                }
                Ok(n) => frames.push(chunk.get(..n).unwrap_or_default()),
            }
        }
    });
    let started = Instant::now();
    let mut mask = gamecraft_math::Rng::new(u64::from(std::process::id()) ^ 0x5eed);
    let mut closed = false;
    for now in 1..=ticks {
        let due = started + Duration::from_micros(now * 1_000_000 / RATE);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        while let Ok(packet) = inbox.try_recv() {
            match packet {
                // A packet this client cannot read is counted and dropped.
                Some(packet) => {
                    let _ = client.receive(&packet);
                }
                None => closed = true,
            }
        }
        if closed {
            break;
        }
        let input = match plan.as_mut() {
            Some(plan) => {
                // A plan's own error (a request the session cannot take) ends the client.
                let input = plan
                    .tick(now, &mut client)
                    .map_err(|e| CliError::Failed(e.to_string()))?;
                if plan.done() || plan.failed().is_some() {
                    break;
                }
                input
            }
            None => walk
                .filter(|_| client.state() == ClientState::Seated)
                .map(|yaw| {
                    let mut input = Map::new();
                    input.insert("forward".to_string(), json!(1.0));
                    input.insert("yaw_deg".to_string(), json!(yaw));
                    input
                }),
        };
        // The input is for the server's tick a little ahead: half a round trip on a local
        // network and room for jitter.
        let lead = client.clock().map_or(0, |clock| clock.tick) + 8;
        let stamped = input.as_ref().map(|input| (lead, input));
        let packets = client
            .send(now, stamped)
            .map_err(|e| CliError::Failed(e.to_string()))?;
        for packet in packets {
            let key = mask.next_u32().to_le_bytes();
            if writer.write_all(&ws::frame(&packet, Some(key))).is_err() {
                closed = true;
            }
        }
    }
    let key = mask.next_u32().to_le_bytes();
    let _ = writer.write_all(&ws::close_frame(Some(key)));
    let shown = client.shown_world();
    let entities: Vec<Value> = shown
        .entities()
        .map(|e| json!({"id": e.id.0, "name": e.name, "position": e.position}))
        .collect();
    let vars: Map<String, Value> = shown
        .vars
        .iter()
        .map(|(name, value)| (name.clone(), value.to_json()))
        .collect();
    let objectives = serde_json::to_value(&shown.objectives).unwrap_or(Value::Null);
    let failed = plan
        .as_ref()
        .and_then(|plan| plan.failed().map(str::to_string));
    commands::print_json(&json!({
        "net": client.state_json(),
        "closed": closed,
        "plan": plan.as_ref().map(Plan::state_json),
        "vars": vars,
        "objectives": objectives,
        "entities": entities,
    }))?;
    match failed {
        Some(why) => Err(CliError::Failed(format!("the plan failed: {why}"))),
        None => Ok(()),
    }
}
