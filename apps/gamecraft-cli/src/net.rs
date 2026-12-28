//! The network over sockets (`docs/design/networking.md`, *Transport*, step 5): a headless
//! server (`gamecraft-cli serve --file WORLD --net ADDR`), a headless client
//! (`gamecraft-cli join ws://ADDR/ --file WORLD`) and a seat the protocol servers run on
//! (`gamecraft-cli mcp --net ws://ADDR/ --file WORLD`), WebSocket over TCP.
//!
//! The protocol, its state machines and the socket are `gamecraft-net`'s: [`Serving`] is the
//! server a host pumps around each tick of its simulation, and the command line, the window
//! (`net.host`) and the MCP server serve through that one; a [`SocketLink`] is a client's
//! connection. What is here is what the command line owns: the clock (sixty ticks a second),
//! standard input and the report a client prints. Standard input still takes the JSON-lines
//! protocol, between two ticks, so an agent steers a world that is being played (AGENTS.md
//! rule 6); a command that changed the world goes out to the clients in journal order.
//!
//! The bind address is `127.0.0.1` unless another is given: a server is opened to a network
//! on purpose. `wss://` (TLS) is not spoken here: put the server behind a proxy that ends TLS.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use gamecraft_automation::{Host, NetBackend, Remote, mcp, rpc};
use gamecraft_net::link::Link;
use gamecraft_net::{
    ClientState, Epoch, Hello, NetClient, NetError, PeerSession, Plan, Role, Serving, SocketLink,
    identity,
};
use gamecraft_world::World;
use serde_json::{Map, Value, json};

use crate::args::Args;
use crate::{CliError, Res, commands, help};

/// Ticks a second.
const RATE: u64 = 60;

/// How long a seat waits for the server's answer to a request it sent.
const ANSWER_TIMEOUT_S: u64 = 10;

/// The answers a seat keeps for requests nobody waits for any more.
const LATE_KEPT: usize = 64;

/// How long a seat whose standard input ended still hears whether the server seats it.
const SEATED_WITHIN_S: u64 = 5;

/// What the thread that reads standard input hands the loop.
enum Note {
    /// A line of the JSON-lines protocol.
    Line(String),
}

/// The server's network session as the host's commands see it (`net.state`, `net.role`,
/// `net.kick`): shared with the game loop, which runs on the same thread and borrows it only
/// between two of the host's commands.
struct Shared {
    serving: Rc<RefCell<Serving>>,
}

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut Serving) -> T) -> Result<T, String> {
        let mut serving = self
            .serving
            .try_borrow_mut()
            .map_err(|_| "the network session is busy; try again".to_string())?;
        Ok(f(&mut serving))
    }
}

impl NetBackend for Shared {
    fn set_role(&mut self, seat: u32, role: &str) -> Result<Value, String> {
        let Some(parsed) = Role::parse(role) else {
            return Err(format!(
                "net.role: `role` is `{role}`; give player, spectator or game_master"
            ));
        };
        self.with(|serving| {
            serving.net_mut().set_role(seat, parsed)?;
            let entities: Vec<u64> = serving
                .net()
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
        self.with(|serving| serving.net_mut().kick(seat, reason))?
            .map_err(|e| format!("net.kick: {e}"))?;
        Ok(json!({"seat": seat, "kicked": true}))
    }

    fn state(&mut self) -> Result<Value, String> {
        self.with(|served| served.state_json())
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

/// Ends the journal's epoch when it is due: every ten minutes with an epoch folder, and
/// always before the journal fills (three quarters of its cap), so a run of hours never stops
/// recording ([`Serving::epoch_due`]). With a folder the epoch is written there (`net.save`);
/// without, it is dropped, said on standard error each time and counted in `net.state`'s
/// `epochs.dropped`.
fn epoch_due(host: &mut Host, serving: &Rc<RefCell<Serving>>, now: u64) {
    let due = match serving.try_borrow() {
        Ok(served) => served.epoch_due(host.session(), now),
        Err(_) => return,
    };
    // Asked for once: the timer starts again whether the epoch was kept or not.
    let kept = matches!(due, Epoch::Save(_));
    match &due {
        Epoch::Keep => return,
        Epoch::Save(dir) => match host.execute("net.save", &json!({"dir": dir})) {
            Ok(saved) => crate::say!(
                "gamecraft-cli: saved {}",
                saved.get("path").unwrap_or(&Value::Null)
            ),
            Err(e) => crate::say!("gamecraft-cli: the epoch was not saved: {e}"),
        },
        Epoch::Drop => {
            if host.session_mut().begin_epoch().is_ok() {
                crate::say!(
                    "gamecraft-cli: warning: the journal was full; a new epoch starts and the \
                     old one is dropped (net.state counts them), so this run can no longer be \
                     replayed or recovered: give --epoch-dir to keep its epochs"
                );
            }
        }
    }
    if let Ok(mut served) = serving.try_borrow_mut() {
        served.epoch_ended(now, !kept);
    }
}

/// `gamecraft-cli serve --file WORLD --net ADDR [--ticks N]`: the world played and served.
pub fn serve(mut host: Host, addr: &str, ticks: Option<u64>, epoch_dir: Option<&str>) -> Res {
    if host.session().live().is_none() {
        host.session_mut()
            .run("sim.start", &json!({}))
            .map_err(|e| CliError::Failed(format!("the world does not play: {e}")))?;
    }
    let started_at = host.session().live().map_or(0, |sim| sim.tick());
    let mut bound = Serving::bind(addr, started_at, host.session().document())
        .map_err(|e| CliError::Failed(e.to_string()))?;
    // Said, not required: a server whose standard error nobody reads keeps serving.
    crate::say!("gamecraft-cli: serving the world on {}", bound.url());
    bound.set_epoch_dir(epoch_dir.map(str::to_string));
    if epoch_dir.is_none() {
        crate::say!(
            "gamecraft-cli: no --epoch-dir: the journal's epochs are not kept, and a run long \
             enough to fill the journal drops its oldest epoch (net.state counts them)"
        );
    }
    let serving = Rc::new(RefCell::new(bound));
    host.set_net(Some(Box::new(Shared {
        serving: serving.clone(),
    })));

    let (notes, inbox) = channel();
    std::thread::spawn(move || read_stdin(notes));
    let mut out = std::io::stdout();
    let started = Instant::now();
    let mut now = started_at;
    let first = now;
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
        take_notes(&inbox, &mut host, &serving, &mut out);
        let Ok(mut served) = serving.try_borrow_mut() else {
            continue;
        };
        // The seats' commands, in seat order, each checked against its right, and their
        // inputs for this tick.
        served.before_tick(now, host.session_mut());
        drop(served);
        let _ = host.session_mut().run("sim.step", &json!({"ticks": 1}));
        // `net.save` asks the network session whether it serves: it is let go meanwhile.
        epoch_due(&mut host, &serving, now);
        let Ok(mut served) = serving.try_borrow_mut() else {
            continue;
        };
        if !served.after_tick(now, host.session_mut()) {
            return Err(CliError::Failed(
                "the world was rewound to an older state (sim.load); the network server stops \
                 with the run it served"
                    .into(),
            ));
        }
        if host.session().live().is_none() {
            return Err(CliError::Failed(
                "the simulation stopped (sim.stop); the network server stops with it".into(),
            ));
        }
    }
    Ok(())
}

/// Hands the loop the lines standard input brought since the last tick.
fn take_notes(
    inbox: &Receiver<Note>,
    host: &mut Host,
    serving: &Rc<RefCell<Serving>>,
    out: &mut impl Write,
) {
    while let Ok(note) = inbox.try_recv() {
        let Note::Line(line) = note;
        // The host's commands may ask the network session (`net.state`, `net.role`).
        let before = journal_len(host);
        if let Some(reply) = rpc::handle_line(host, &line) {
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
        let after = journal_len(host);
        // A command that changed the world goes out now, in journal order.
        if after != before
            && let Ok(mut served) = serving.try_borrow_mut()
        {
            served.host_command(host.session());
        }
    }
}

/// `gamecraft-cli serve --relay --world WORLD [--net ADDR] [--seats N] [--start-wait N]
/// [--delay N] [--jitter N] [--loss P] [--dup P] [--ticks N]`: the server process as a relay
/// of a session of peers (`docs/design/rollback.md`, *The relay*). It binds `addr` (any free
/// port of 127.0.0.1 by default), checks each peer's hello against the world, starts the
/// session, forwards the peers' packets (with the faults given, to try the rollback against
/// latency and loss) and hands a late joiner the records of the confirmed ticks. It simulates
/// nothing; the world is read for its fingerprint only, so that a peer of another world is
/// refused before it is seated, whichever hello comes first (2026-12-19). The address is said
/// on standard error first, then one line per event; with `ticks` its `net.state` is printed
/// as JSON when it stops, else it relays until it is killed.
pub fn relay(a: &Args) -> Res {
    let number = |flag: &str, default: u64, most: u64| -> Result<u64, CliError> {
        match a.value(flag)? {
            None => Ok(default),
            Some(text) => text
                .parse::<u64>()
                .ok()
                .filter(|n| *n <= most)
                .ok_or_else(|| {
                    CliError::Usage(format!("`{flag} {text}`: a whole number, at most {most}"))
                }),
        }
    };
    let seats = number("--seats", 2, 4)?;
    if seats < 2 {
        return Err(CliError::Usage(
            "`--seats 1`: a session has 2 to 4 peers".into(),
        ));
    }
    let seats = u8::try_from(seats).map_err(|_| CliError::Usage("`--seats`: at most 4".into()))?;
    let start_wait = number("--start-wait", gamecraft_net::START_WAIT_TICKS, 36_000)?;
    let profile = gamecraft_net::Profile {
        latency_ticks: u32::try_from(number("--delay", 0, 600)?)
            .map_err(|_| CliError::Usage("`--delay`: at most 600".into()))?,
        jitter_ticks: u32::try_from(number("--jitter", 0, 600)?)
            .map_err(|_| CliError::Usage("`--jitter`: at most 600".into()))?,
        loss_per_mille: u32::try_from(number("--loss", 0, 1000)?)
            .map_err(|_| CliError::Usage("`--loss`: at most 1000".into()))?,
        duplicate_per_mille: u32::try_from(number("--dup", 0, 1000)?)
            .map_err(|_| CliError::Usage("`--dup`: at most 1000".into()))?,
    };
    let ticks =
        match a.value("--ticks")? {
            None => None,
            Some(text) => Some(text.parse::<u64>().map_err(|_| {
                CliError::Usage(format!("`--ticks {text}`: a whole number of ticks"))
            })?),
        };
    let addr = a.value("--net")?.unwrap_or("127.0.0.1:0");
    // The world the session plays: the relay keeps another one out from the first connection
    // on, so it must know it (the same file every peer opens with `--file`).
    let world_file = a.value("--world")?.ok_or_else(|| {
        CliError::Usage(
            "name the world the session plays with --world WORLD: the relay refuses a peer of \
             another world before it is seated, so it is told the world (the file every peer \
             opens)"
                .into(),
        )
    })?;
    let world = crate::commands::opened(world_file, None, a.value("--pack")?)
        .map_err(|e| match e {
            CliError::Usage(why) => CliError::Usage(why),
            other => other,
        })?
        .session()
        .document()
        .clone();
    let mut relay = gamecraft_net::Relay::bind(addr, seats, &world)
        .map_err(|e| CliError::Failed(format!("cannot relay on {addr}: {e}")))?;
    relay.faults(profile);
    relay.start_wait(start_wait);
    crate::say!(
        "gamecraft-cli: relaying a session of {seats} peers over `{}` ({:016x}) on {}",
        world.name,
        gamecraft_net::fingerprint(&world),
        relay.url()
    );
    let started = Instant::now();
    let mut now = 0_u64;
    loop {
        now += 1;
        if ticks.is_some_and(|ticks| now > ticks) {
            break;
        }
        // Sixty ticks a second of wall time, from the start.
        let due = started + Duration::from_micros(now * 1_000_000 / RATE);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        for event in relay.pump(now) {
            crate::say!("gamecraft-cli: {}", event.line());
        }
    }
    commands::print_json(&relay.state_json())
}

/// A headless peer's connection to the relay, as the host's commands see it (`net.state`,
/// `net.profile`, `net.leave`, `net.open {relay}`): shared with the loop, which runs on the
/// same thread and borrows it only between two of the host's commands.
#[derive(Clone)]
struct PeerHandle(Rc<RefCell<Option<PeerSession>>>);

impl PeerHandle {
    fn with<T>(&self, f: impl FnOnce(&mut PeerSession) -> T) -> Result<T, String> {
        let mut slot = self
            .0
            .try_borrow_mut()
            .map_err(|_| "the peer is busy; try again".to_string())?;
        match slot.as_mut() {
            Some(peer) => Ok(f(peer)),
            None => Err("this host is no peer of a session; net.open {relay} or net.join {url, seat, peers} makes it one".to_string()),
        }
    }
}

impl NetBackend for PeerHandle {
    fn state(&mut self) -> Result<Value, String> {
        self.with(|peer| peer.link_json())
    }

    fn can(&self, id: &str) -> Result<(), String> {
        let linked = self.0.try_borrow().is_ok_and(|slot| slot.is_some());
        match (linked, id) {
            (true, "net.state" | "net.profile" | "net.leave")
            | (false, "net.open" | "net.join") => Ok(()),
            (true, _) => {
                Err("this host is a peer of a session already; net.leave ends it first".to_string())
            }
            (false, "net.host") => Err(
                "this host has no listening socket of its own for clients: `gamecraft-cli serve \
                 --net ADDR` serves a world, `gamecraft-cli serve --relay --world WORLD` relays \
                 a session of \
                 peers, and this host joins one with net.join"
                    .to_string(),
            ),
            (false, _) => Ok(()),
        }
    }

    fn peers(
        &mut self,
        url: &str,
        settings: &gamecraft_engine::rollback::RollbackSettings,
        seat: u8,
        own: Option<Vec<gamecraft_world::EntityId>>,
        name: &str,
        document: &World,
        token: u64,
    ) -> Result<Value, String> {
        let mut slot = self
            .0
            .try_borrow_mut()
            .map_err(|_| "the peer is busy; try again".to_string())?;
        if slot.is_some() {
            return Err(
                "this host is a peer of a session already; net.leave ends it first".to_string(),
            );
        }
        let peer = PeerSession::connect(
            url,
            *settings,
            seat,
            own,
            name,
            document,
            u64::from(std::process::id()),
            token,
        )
        .map_err(|e| format!("cannot reach the relay at {url}: {e}"))?;
        let answer = json!({
            "role": "peer",
            "mode": "relay",
            "phase": peer.phase().name(),
            "url": url,
            "seat": seat,
        });
        *slot = Some(peer);
        Ok(answer)
    }

    fn linked(&self) -> bool {
        self.0.try_borrow().is_ok_and(|slot| slot.is_some())
    }

    fn leave(&mut self) -> Result<Value, String> {
        self.with(|peer| peer.leave())?;
        self.0
            .try_borrow_mut()
            .map_err(|_| "the peer is busy; try again".to_string())?
            .take();
        Ok(json!({ "left": "peers" }))
    }
}

/// A record of a peer's script: the input and the tick it is given before.
type Record = (u64, Value);

/// `--script FILE` as records by tick, in order.
fn script(path: &str) -> Result<Vec<Record>, CliError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| CliError::Failed(format!("cannot read the script {path}: {e}")))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| CliError::Usage(format!("the script {path} is not JSON: {e}")))?;
    let list = value.as_array().ok_or_else(|| {
        CliError::Usage(format!(
            "the script {path} is not a JSON list of {{tick, input}}"
        ))
    })?;
    let mut records = Vec::with_capacity(list.len());
    for item in list {
        let tick = item
            .get("tick")
            .and_then(Value::as_u64)
            .ok_or_else(|| CliError::Usage(format!("the script {path}: a record has no `tick`")))?;
        let input = item
            .get("input")
            .cloned()
            .filter(|input| input.is_object())
            .ok_or_else(|| {
                CliError::Usage(format!(
                    "the script {path}: the record of tick {tick} has no `input` object"
                ))
            })?;
        records.push((tick, input));
    }
    records.sort_by_key(|(tick, _)| *tick);
    Ok(records)
}

/// A frame of the peer loop: the link is read and written around `step`, which runs between
/// the two. The events of the relay are said on standard error; `Some(why)` once the session
/// is over.
fn pump_peer(
    handle: &PeerHandle,
    now: u64,
    host: &mut Host,
    step: impl FnOnce(&mut Host) -> Result<(), String>,
) -> Option<String> {
    let events = {
        let mut slot = match handle.0.try_borrow_mut() {
            Ok(slot) => slot,
            Err(_) => return Some("the peer is busy; try again".to_string()),
        };
        match slot.as_mut() {
            Some(peer) => peer.before_tick(now, host.session_mut()),
            None => return Some("this host is no peer of a session".to_string()),
        }
    };
    let mut ended = None;
    for event in &events {
        crate::say!("gamecraft-cli: {}", event.line());
        if let (true, Some(reason)) = (
            event.ends(),
            match event {
                gamecraft_net::PeerEvent::Refused(reason)
                | gamecraft_net::PeerEvent::Failed(reason) => Some(reason),
                _ => None,
            },
        ) {
            ended = Some(reason.clone());
        }
    }
    if ended.is_some() {
        return ended;
    }
    if let Err(why) = step(host) {
        return Some(why);
    }
    let mut slot = match handle.0.try_borrow_mut() {
        Ok(slot) => slot,
        Err(_) => return Some("the peer is busy; try again".to_string()),
    };
    match slot.as_mut() {
        Some(peer) => peer
            .after_tick(now, host.session_mut())
            .err()
            .map(|e| e.to_string()),
        None => Some("this host is no peer of a session".to_string()),
    }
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
            "--file", "--pack", "--name", "--role", "--ticks", "--walk", "--plan", "--peers",
            "--seat", "--settle", "--wait", "--delay", "--script", "--pace", "--log", "--token",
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
    if a.value("--peers")?.is_some() || a.value("--seat")?.is_some() {
        // A peer of a session of peers at a relay, not a server's client.
        return peer(url, file, &a);
    }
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
        fingerprint: identity::fingerprint(&document),
        engine: identity::engine(),
        target: identity::target().to_string(),
        name: a.value("--name")?.unwrap_or("player").to_string(),
        role,
        token: 0,
    };
    let mut client = NetClient::new(hello, document)
        .map_err(|e| CliError::Failed(e.to_string()))?
        .at(url);
    let mut link = SocketLink::connect(url, u64::from(std::process::id()))
        .map_err(|e| CliError::Failed(e.to_string()))?;
    let started = Instant::now();
    let mut closed = false;
    for now in 1..=ticks {
        let due = started + Duration::from_micros(now * 1_000_000 / RATE);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        while let Some(packet) = link.receive(now) {
            // A packet this client cannot read is counted and dropped.
            let _ = client.receive(&packet);
        }
        if link.closed() {
            closed = true;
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
            if link.send(now, packet).is_err() {
                closed = true;
            }
        }
    }
    link.close();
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

/// Whether the session of peers of `host` takes this peer's input now: not while it stands
/// behind the present of the others by more than the session lets, when it catches up first
/// without input ([`gamecraft_engine::rollback::Rollback::plays_now`]). `true` alone.
fn plays_now(host: &Host) -> bool {
    host.session()
        .rollback()
        .is_none_or(|rollback| rollback.plays_now())
}

/// Gives the script's records of the tick `at` (`sim.input` keeps them for the tick they are
/// for). A record refused because this peer fell behind the present since the frame asked
/// is let go for that tick: the peer catches up without input, the tick steps on the empty
/// record (counted `ungiven_ticks`), and the script goes on from the tick it plays from. Any
/// other refusal ends the run, naming the tick.
fn give_records(
    host: &mut Host,
    at: u64,
    records: impl IntoIterator<Item = Value>,
) -> Result<(), String> {
    for input in records {
        match host.session_mut().run("sim.input", &input) {
            Ok(_) => {}
            Err(_) if !plays_now(host) => {}
            Err(e) => return Err(format!("the record for tick {at}: {e}")),
        }
    }
    Ok(())
}

/// `--log FILE`: what the session stepped its confirmed ticks on, as this peer holds it
/// (`Rollback::log_since`): a JSON list of `{tick, records: [{entity, input}]}`, a tick for
/// each on which a character's record changed, the empty records of a peer that fell behind
/// included. A session alone that takes these records ends on the peers' hash.
fn write_log(host: &Host, path: &str) -> Res {
    let log = host
        .session()
        .rollback()
        .map_or_else(Vec::new, |rollback| rollback.log_since(0));
    let text = serde_json::to_string(&log)
        .map_err(|e| CliError::Failed(format!("the log cannot be written as JSON: {e}")))?;
    std::fs::write(path, text)
        .map_err(|e| CliError::Failed(format!("cannot write the log {path}: {e}")))
}

/// `gamecraft-cli join ws://RELAY/ --file WORLD --peers N --seat S [--pack DIR] [--name NAME]
/// [--ticks N] [--settle N] [--delay D] [--pace N] [--script FILE | --walk YAW] [--log FILE]`: a headless
/// peer of a
/// session of peers at the relay (`docs/design/rollback.md`, *The relay*). It opens the
/// world, starts it, opens the session (seat 0) or joins it (seat 1 or more) at the relay
/// through the host's own commands, and then pumps the link around each tick at sixty a
/// second, as a window does, until the world stepped `ticks` ticks: before a tick the relay
/// is read (the records of the other peers, the late join's replay) and after it this peer's
/// packets go out. Nothing steps before the relay says start. A record of the script is given
/// with sim.input before its tick is stepped, or the character walks towards `walk` degrees
/// all the time. Then the link is pumped `settle` frames more, so the last ticks are
/// confirmed, and one JSON object is printed: the peer's `net.state` (with the rollbacks and
/// the last confirmed tick), the `hash` of the world at the end (every peer and one session
/// of the same records end on it), the `ticks` stepped and `ended`, when the relay refused
/// this peer or the connection went (exit code 1 then). `log` names a file that gets the
/// records of the confirmed ticks ([`write_log`]).
fn peer(url: &str, file: &str, a: &Args) -> Res {
    let number = |flag: &str, default: u64| -> Result<u64, CliError> {
        match a.value(flag)? {
            None => Ok(default),
            Some(text) => text
                .parse::<u64>()
                .ok()
                .ok_or_else(|| CliError::Usage(format!("`{flag} {text}`: not a whole number"))),
        }
    };
    let peers = number("--peers", 2)?;
    if !(2..=4).contains(&peers) {
        return Err(CliError::Usage(format!(
            "`--peers {peers}`: a session has 2 to 4 peers"
        )));
    }
    let Some(seat_text) = a.value("--seat")? else {
        return Err(CliError::Usage(
            "give the seat of this peer with --seat: 0 opens the session at the relay, 1 or more joins it".into(),
        ));
    };
    let seat: u64 = seat_text
        .parse()
        .ok()
        .filter(|seat| *seat < peers)
        .ok_or_else(|| {
            CliError::Usage(format!(
                "`--seat {seat_text}`: a seat of a session of {peers} peers is 0 to {}",
                peers - 1
            ))
        })?;
    let delay = number("--delay", 2)?;
    if delay > 8 {
        return Err(CliError::Usage(format!(
            "`--delay {delay}`: the input delay is 0 to 8 ticks"
        )));
    }
    let ticks = number("--ticks", 600)?.clamp(1, 3_600_000);
    let settle = number("--settle", 12)?.min(3_600);
    // `--pace N`: the session's pace, how many ticks this peer may stand ahead of the peer
    // furthest behind before it steps nothing for a frame (net.open's `pace`; the engine's
    // default of two without the flag, 0 to step on regardless).
    let pace = match a.value("--pace")? {
        None => None,
        Some(text) => Some(
            text.parse::<u64>()
                .ok()
                .ok_or_else(|| CliError::Usage(format!("`--pace {text}`: not a whole number")))?,
        ),
    };
    let pace =
        pace.map(|pace| json!(pace.min(u64::from(gamecraft_engine::rollback::MAX_PACE_TICKS))));
    // `--token N`: the token the relay's welcome gave the holder of the seat, when this peer
    // comes back on the seat it left (`net.join {token}`); without it, a new peer.
    let token = match a.value("--token")? {
        None => None,
        Some(text) => Some(
            text.parse::<u64>()
                .ok()
                .filter(|token| *token != 0)
                .ok_or_else(|| {
                    CliError::Usage(format!(
                        "`--token {text}`: a seat's token is a whole number, not 0"
                    ))
                })?,
        ),
    };
    let wait = number("--wait", 1800)?.min(36_000);
    let script = match (a.value("--script")?, a.value("--walk")?) {
        (Some(path), None) => Some(script(path)?),
        (None, Some(_)) | (None, None) => None,
        (Some(_), Some(_)) => {
            return Err(CliError::Usage(
                "give --script or --walk, not both: a script says every record".into(),
            ));
        }
    };
    if a.value("--plan")?.is_some() || a.value("--role")?.is_some() {
        return Err(CliError::Usage(
            "--plan and --role are a server client's; a peer of a session gives its records with --script, or walks with --walk".into(),
        ));
    }
    let mut host = commands::opened(file, None, a.value("--pack")?)?;
    if host.session().live().is_none() {
        host.session_mut()
            .run("sim.start", &json!({}))
            .map_err(|e| CliError::Failed(format!("the world does not play: {e}")))?;
    }
    let handle = PeerHandle(Rc::new(RefCell::new(None)));
    host.set_net(Some(Box::new(handle.clone())));
    let name = a.value("--name")?.unwrap_or("gamecraft-cli").to_string();
    let (command, params) = if seat == 0 {
        (
            "net.open",
            json!({"relay": url, "peers": peers, "input_delay_ticks": delay, "pace": pace, "name": name, "token": token}),
        )
    } else {
        (
            "net.join",
            json!({"url": url, "seat": seat, "peers": peers, "input_delay_ticks": delay, "pace": pace, "name": name, "token": token}),
        )
    };
    // Without `--pace` the parameter is left out: the session's default. Without `--token`
    // so is that: a new peer, which a seat that was taken before refuses.
    let params = match params {
        Value::Object(mut fields) => {
            if pace.is_none() {
                fields.remove("pace");
            }
            if token.is_none() {
                fields.remove("token");
            }
            Value::Object(fields)
        }
        other => other,
    };
    let first = host
        .execute(command, &params)
        .map_err(|e| CliError::Failed(format!("{command} at the relay {url}: {e}")))?;
    let phase = first
        .get("phase")
        .and_then(Value::as_str)
        .unwrap_or("connecting")
        .to_string();
    crate::say!("gamecraft-cli: peer {seat} of {peers} at {url} ({phase}), playing `{name}`");
    let mut script = script.unwrap_or_default();
    let walk = a
        .value("--walk")?
        .map(|text| {
            text.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or_else(|| CliError::Usage(format!("`--walk {text}`: not a number")))
        })
        .transpose()?;
    let started = Instant::now();
    let mut now = 0_u64;
    let mut ended = None;
    let (mut stepped, mut settled) = (0_u64, 0_u64);
    // The time each frame took, in ticks of the clock of the session (`sim.step
    // {frame_ticks}`): the wall time since the frame before, kept with its fraction, so
    // that a loop that falls behind sixty a second under load still counts the time.
    let mut owed = 0.0_f64;
    let mut then = Instant::now();
    while ended.is_none() {
        now += 1;
        // Sixty ticks a second of wall time, from the start.
        let due = started + Duration::from_micros(now * 1_000_000 / RATE);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let moment = Instant::now();
        owed += moment.duration_since(then).as_secs_f64() * RATE as f64;
        then = moment;
        let frame_ticks = (owed.floor() as u64).min(3600);
        owed -= frame_ticks as f64;
        let running = handle
            .0
            .try_borrow()
            .is_ok_and(|slot| slot.as_ref().is_some_and(PeerSession::running));
        let at = host.session().live().map_or(0, |sim| sim.tick());
        let script = &mut script;
        let walk = walk.filter(|_| running && at < ticks);
        ended = if !running {
            // Nothing steps before the relay says start, or once it ended: the link is
            // pumped all the same, for at most `wait` frames.
            if now > wait {
                let phase = handle
                    .0
                    .try_borrow()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(|peer| peer.phase().name().to_string()))
                    .unwrap_or_default();
                Some(format!(
                    "the relay did not start the session within {wait} frames (net.state says \
                     `{phase}`)"
                ))
            } else {
                pump_peer(&handle, now, &mut host, |_| Ok(()))
            }
        } else if at >= ticks {
            // The end: `settle` frames in which nothing steps, so the last ticks are
            // confirmed (`sim.step {ticks: 0}` reads what the step would).
            if settled >= settle {
                break;
            }
            settled += 1;
            pump_peer(&handle, now, &mut host, |host| {
                host.session_mut()
                    .run("sim.step", &json!({"ticks": 0, "frame_ticks": frame_ticks}))
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
        } else {
            pump_peer(&handle, now, &mut host, |host| {
                let next = host.session().live().map_or(0, |sim| sim.tick()) + 1;
                // A peer that is behind the present of the others (it joined late) catches
                // up first, without input.
                let catching_up = host
                    .session()
                    .rollback()
                    .is_some_and(|rollback| !rollback.plays_now());
                // The session's pace (`--pace N`, net.open's `pace`): while this peer stands
                // more than the pace ahead of the peer furthest behind, the session steps
                // nothing for its frame (`Rollback::pacing_for`); beside a slow peer, a page
                // on a software adapter for one, the session then plays at that peer's pace.
                // Such a frame gives no input and keeps the script's records of the tick
                // for when it steps.
                let paced = host
                    .session()
                    .rollback()
                    .is_some_and(|rollback| !rollback.pacing_for(next).is_empty());
                let mut records = Vec::new();
                if !paced {
                    // The records of ticks that went by are dropped: a late joiner stands
                    // ahead of the script's start.
                    while script.first().is_some_and(|(tick, _)| *tick < next) {
                        script.remove(0);
                    }
                    let mut of_tick = Vec::new();
                    while script.first().is_some_and(|(tick, _)| *tick == next) {
                        if let Some((_, input)) = script.first().cloned() {
                            of_tick.push(input);
                        }
                        script.remove(0);
                    }
                    // A peer that catches up steps its ticks without input.
                    if !catching_up {
                        records = of_tick;
                    }
                }
                let walk = walk.filter(|_| !catching_up && !paced);
                if let Some(yaw) = walk {
                    let own = host
                        .session()
                        .rollback()
                        .and_then(|rollback| rollback.own().first().copied())
                        .map(|id| json!(id.0));
                    let mut input = Map::new();
                    if let Some(entity) = own {
                        input.insert("entity".to_string(), entity);
                    }
                    input.insert("forward".to_string(), json!(1.0));
                    input.insert("yaw_deg".to_string(), json!(yaw));
                    records.push(Value::Object(input));
                }
                give_records(host, next, records)?;
                // A peer that waits for another within the rollback window steps nothing
                // this frame (a late joiner's handshake, a slow peer), but reads what came.
                let waiting = host
                    .session()
                    .rollback()
                    .is_some_and(|rollback| !rollback.waiting_for(next).is_empty());
                // A peer that is behind the present catches up: more ticks a frame, on
                // the records the others sent of them.
                let catch_up = host
                    .session()
                    .rollback()
                    .map_or(0, |rollback| rollback.catch_up_ticks());
                // A catch-up step ends on `--ticks`, not over it.
                let left = ticks - host.session().live().map_or(0, |sim| sim.tick());
                let ticks = if waiting || paced {
                    0
                } else {
                    (1 + catch_up).min(left)
                };
                // One step a tick, the record of each tick before it: a catch-up frame steps
                // up to three ticks, and the script's records of the second and third are
                // given too (a step of them all at once would leave them without input). A
                // frame that steps nothing reads and sends as one of `ticks: 0`.
                let mut said_ticks = frame_ticks;
                for _ in 0..ticks.max(1) {
                    if host.session().live().is_some_and(|sim| sim.tick() >= next) {
                        let at = host.session().live().map_or(0, |sim| sim.tick()) + 1;
                        // The pace or the window may end the frame at this tick: its record
                        // is kept for the frame that steps it (given now, it would be the one
                        // the tick after steps on).
                        let held = host.session().rollback().is_some_and(|rollback| {
                            !rollback.pacing_for(at).is_empty()
                                || !rollback.waiting_for(at).is_empty()
                        });
                        if held {
                            break;
                        }
                        let mut of_tick = Vec::new();
                        while script.first().is_some_and(|(tick, _)| *tick < at) {
                            script.remove(0);
                        }
                        while script.first().is_some_and(|(tick, _)| *tick == at) {
                            if let Some((_, input)) = script.first().cloned() {
                                of_tick.push(input);
                            }
                            script.remove(0);
                        }
                        // Asked again after the step before, which read what the others said:
                        // a peer that fell behind the present meanwhile catches up without
                        // input (the tick gets the empty record, counted `ungiven_ticks`).
                        if plays_now(host) {
                            give_records(host, at, of_tick)?;
                        }
                    }
                    host.session_mut()
                        .run(
                            "sim.step",
                            &json!({"ticks": u64::from(ticks > 0), "frame_ticks": said_ticks}),
                        )
                        .map(|answer| {
                            if answer
                                .get("tick")
                                .and_then(Value::as_u64)
                                .is_some_and(|tick| tick >= next)
                            {
                                stepped += 1;
                            }
                        })
                        .map_err(|e| e.to_string())?;
                    said_ticks = 0;
                }
                Ok(())
            })
        };
    }
    let state = host.execute("net.state", &json!({})).unwrap_or(Value::Null);
    let hash = host
        .session()
        .live()
        .map(|sim| format!("{:016x}", sim.state_hash()));
    if let Some(path) = a.value("--log")? {
        write_log(&host, path)?;
    }
    commands::print_json(&json!({
        "net": state,
        "hash": hash,
        "ticks": stepped,
        "ended": ended,
    }))?;
    match ended {
        Some(why) => Err(CliError::Failed(why)),
        None => Ok(()),
    }
}

/// A headless seat of a session (`gamecraft-cli mcp --net ws://HOST:PORT/`): a client and its
/// connection, between two of the host's commands. The loop that runs the protocol pumps it at
/// the tick ([`Seat::pump`]); the world's commands the host forwards are answered with the
/// server's own reply ([`Seat::request`]).
pub struct Seat {
    /// `None` once the seat left.
    linked: Option<Linked>,
    /// The server's address, for `net.profile`.
    url: String,
    started: Instant,
    /// The tokens that return this seat to the seats it held, by seat.
    tokens: BTreeMap<u32, u64>,
    /// Answers that came for requests nobody waits for any more, by request.
    late: BTreeMap<u64, Result<Value, String>>,
}

/// A seat's client and its connection.
struct Linked {
    client: NetClient,
    link: SocketLink,
}

impl Seat {
    /// Joins the server at `url`, which serves `document` (the world this host opened), as
    /// `name` with `role`; a seat held before is returned to with its token ([`Seat::close`]
    /// keeps them), a new one is asked for with `token` 0.
    pub fn join(
        url: &str,
        token: u64,
        name: &str,
        role: Role,
        document: &World,
    ) -> Result<Seat, NetError> {
        let hello = Hello {
            fingerprint: identity::fingerprint(document),
            engine: identity::engine(),
            target: identity::target().to_string(),
            name: name.to_string(),
            role,
            token,
        };
        let client = NetClient::new(hello, document.clone())?.at(url);
        let link = SocketLink::connect(url, u64::from(std::process::id()))?;
        Ok(Seat {
            linked: Some(Linked { client, link }),
            url: url.to_string(),
            started: Instant::now(),
            tokens: BTreeMap::new(),
            late: BTreeMap::new(),
        })
    }

    /// The tick the seat is at: sixty a second since it joined.
    fn now(&self) -> u64 {
        (self.started.elapsed().as_micros() as u64).saturating_mul(RATE) / 1_000_000
    }

    /// Whether the seat is in a session.
    pub fn linked(&self) -> bool {
        self.linked.is_some()
    }

    /// The client, once the server seated it.
    fn seated(&self) -> Option<&NetClient> {
        self.linked
            .as_ref()
            .map(|linked| &linked.client)
            .filter(|client| client.state() == ClientState::Seated)
    }

    /// One tick `now`: what came is read and what is due goes out. `false` when the session
    /// is over: the server refused the seat, the client stopped waiting for it
    /// ([`NetClient::timeout`]), or the connection ended ([`Seat::ended`]).
    pub fn pump(&mut self, now: u64) -> bool {
        let Some(linked) = &mut self.linked else {
            return false;
        };
        while let Some(frame) = linked.link.receive(now) {
            // A packet this client cannot read is counted and dropped.
            let _ = linked.client.receive(&frame);
        }
        self.late.extend(linked.client.take_replies());
        while self.late.len() > LATE_KEPT {
            match self.late.keys().next().copied() {
                Some(oldest) => {
                    let _ = self.late.remove(&oldest);
                }
                None => break,
            }
        }
        if let Ok(frames) = linked.client.send(now, None) {
            for frame in frames {
                if linked.link.send(now, frame).is_err() {
                    break;
                }
            }
        }
        !matches!(
            linked.client.state(),
            ClientState::Refused | ClientState::TimedOut
        ) && !linked.link.closed()
    }

    /// Why the session is over, when the server ended it or the client stopped waiting for
    /// it.
    pub fn ended(&self) -> Option<String> {
        let linked = self.linked.as_ref()?;
        match linked.client.state() {
            ClientState::Refused => Some(format!(
                "the server refused this seat: {}",
                linked.client.refusal().unwrap_or("no reason given")
            )),
            ClientState::TimedOut => Some(format!(
                "this seat stopped waiting: {}",
                linked.client.timeout().unwrap_or("no reason given")
            )),
            ClientState::Connecting | ClientState::Seated => linked
                .link
                .closed()
                .then(|| "the connection to the server was lost".to_string()),
        }
    }

    /// Leaves: the connection is closed and the seat's token kept for a return.
    pub fn close(&mut self) {
        if let Some(mut linked) = self.linked.take() {
            if let Some(welcome) = linked.client.welcome().cloned() {
                self.tokens.insert(welcome.seat, welcome.token);
            }
            linked.link.close();
        }
    }

    /// What the client's link counted (`net.profile`).
    fn profile(&self) -> Result<Value, String> {
        let client = self
            .linked
            .as_ref()
            .map(|linked| &linked.client)
            .ok_or_else(|| {
                "this host is in no network session; net.profile tells what the link of a client \
             counted"
                    .to_string()
            })?;
        let state = client.state_json();
        let field = |path: &str| state.pointer(path).cloned().unwrap_or(Value::Null);
        Ok(json!({
            "role": "client",
            "url": self.url,
            "seat": field("/seat"),
            "state": field("/state"),
            "interp_ticks": field("/interp_ticks"),
            "render_tick": field("/render_tick"),
            "server_tick": field("/server_tick"),
            "counted": client.counted_json(),
            "rtt_ms": field("/rtt_ms"),
            "echoes": field("/echoes"),
        }))
    }
}

/// The seat as the host's commands and its `Remote` see it: shared with the loop, which runs
/// on the same thread and borrows it only between two of the host's commands.
#[derive(Clone)]
struct SeatHandle {
    seat: Rc<RefCell<Seat>>,
}

impl SeatHandle {
    fn busy() -> String {
        "the seat is busy; try again".to_string()
    }
}

impl NetBackend for SeatHandle {
    fn state(&mut self) -> Result<Value, String> {
        self.seat
            .try_borrow()
            .map_err(|_| SeatHandle::busy())?
            .linked
            .as_ref()
            .map(|linked| linked.client.state_json())
            .ok_or_else(|| {
                "this host is in no network session; net.join joins a server".to_string()
            })
    }

    fn set_role(&mut self, _seat: u32, _role: &str) -> Result<Value, String> {
        Err(
            "net.role: this host is a client of the session, as a seat; the host that serves \
             it gives roles"
                .to_string(),
        )
    }

    fn kick(&mut self, _seat: u32, _reason: &str) -> Result<Value, String> {
        Err(
            "net.kick: this host is a client of the session, as a seat; the host that serves \
             it sends seats away"
                .to_string(),
        )
    }

    fn can(&self, id: &str) -> Result<(), String> {
        let joined = self
            .seat
            .try_borrow()
            .map_err(|_| SeatHandle::busy())?
            .linked();
        match (joined, id) {
            (true, "net.state" | "net.profile" | "net.leave") | (false, "net.join") => Ok(()),
            (true, _) => Err(
                "this host joined a session already, as a seat; net.leave closes it first"
                    .to_string(),
            ),
            (false, "net.host") => Err(
                "this host has no listening socket: `gamecraft-cli serve --net ADDR` serves a \
                 world, and this host joins one with net.join"
                    .to_string(),
            ),
            (false, _) => Ok(()),
        }
    }

    fn host(&mut self, _port: u16, _play: bool, _document: &World) -> Result<Value, String> {
        Err(
            "this host has no listening socket: `gamecraft-cli serve --net ADDR` serves a \
             world, and this host joins one with net.join"
                .to_string(),
        )
    }

    fn join(&mut self, url: &str, seat: Option<u32>, document: &World) -> Result<Value, String> {
        let mut seat_here = self.seat.try_borrow_mut().map_err(|_| SeatHandle::busy())?;
        let token = seat
            .and_then(|seat| seat_here.tokens.get(&seat).copied())
            .unwrap_or(0);
        *seat_here = Seat::join(url, token, "gamecraft-cli", Role::Player, document)
            .map_err(|e| e.to_string())?;
        Ok(json!({ "role": "client", "state": "connecting", "seat": seat, "url": url }))
    }

    fn leave(&mut self) -> Result<Value, String> {
        let mut seat = self.seat.try_borrow_mut().map_err(|_| SeatHandle::busy())?;
        if !seat.linked() {
            return Err("this host is in no network session to leave".to_string());
        }
        seat.close();
        Ok(json!({ "left": "client" }))
    }

    fn profile(&mut self) -> Result<Value, String> {
        self.seat
            .try_borrow()
            .map_err(|_| SeatHandle::busy())?
            .profile()
    }
}

impl Remote for SeatHandle {
    fn forwards(&self, _command: &str) -> bool {
        // Only a seated seat asks the server; which commands go to it, the host decides
        // (`Host::forwards`: a command of its own, or the player's, stays here).
        self.seat
            .try_borrow()
            .is_ok_and(|seat| seat.seated().is_some())
    }

    fn request(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let mut seat = self.seat.try_borrow_mut().map_err(|_| SeatHandle::busy())?;
        let Some(linked) = seat.linked.as_mut() else {
            return Err(format!(
                "{command}: this host is no client of a network session; net.join joins one"
            ));
        };
        if linked.client.state() != ClientState::Seated {
            return Err(format!(
                "{command}: the seat is not seated in the session yet ({}): try again in a \
                 moment",
                match linked.client.state() {
                    ClientState::Connecting => "connecting",
                    ClientState::Seated => "seated",
                    ClientState::Refused => "refused",
                    ClientState::TimedOut =>
                        "timed out: the session is over (net.state says \
                                              after how long, and what to try)",
                }
            ));
        }
        let request = linked
            .client
            .request(command, params.clone())
            .map_err(|e| e.to_string())?;
        // The server's own answer: the link is pumped until it came.
        let deadline = Instant::now() + Duration::from_secs(ANSWER_TIMEOUT_S);
        loop {
            if let Some(answer) = seat.late.remove(&request) {
                return answer;
            }
            let now = seat.now();
            if !seat.pump(now) {
                return Err(seat
                    .ended()
                    .unwrap_or_else(|| "the session is over".to_string()));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "{command}: the server did not answer within {ANSWER_TIMEOUT_S} s; the \
                     request is numbered {request}, and net.state and net.profile tell where \
                     the seat is"
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// `gamecraft-cli mcp --net ws://HOST:PORT/ --file WORLD [--name NAME] [--role R]
/// [--ticks N]`: the MCP server as a seat of the session a server serves. It opens
/// the world the server plays, joins it, and from then on answers each tool call from the
/// server: the world's commands go there as requests and their answer is the server's own,
/// while the host's own commands (`engine.commands`, `net.state`, `net.profile`, `net.leave`)
/// run here. Standard input ending leaves the session; so does a server that refuses the
/// seat or disappears, with a sentence on standard error and exit code 1. With `--ticks` the
/// seat leaves after that many ticks.
pub fn seated(mut host: Host, url: &str, name: &str, role: Role, ticks: Option<u64>) -> Res {
    let document = host.session().document().clone();
    // A new seat: the token that would return it to one it held is the last run's, and went
    // with that run.
    let joined = Seat::join(url, 0, name, role, &document)
        .map_err(|e| CliError::Failed(format!("cannot join the session at {url}: {e}")))?;
    let seat = Rc::new(RefCell::new(joined));
    let shared = SeatHandle {
        seat: Rc::clone(&seat),
    };
    host.set_net(Some(Box::new(shared.clone())));
    host.set_remote(Some(Box::new(shared)));
    crate::say!("gamecraft-cli: the MCP server is a seat of the session at {url}");
    let (notes, inbox) = channel();
    std::thread::spawn(move || read_stdin(notes));
    let mut out = std::io::stdout().lock();
    let started = Instant::now();
    let first = seat.borrow().now();
    let mut now = first;
    let (mut ended, mut hear_on) = (None, None);
    // The tick of the loop is time, not turns: a tick is pumped when its sixtieth of a
    // second is due, whatever came in the meantime. Until 2026-12-27 the loop counted a tick
    // a turn: with standard input closed it spun (a processor burnt, and six hundred ticks
    // in under a second, which ended a join whose server was still answering), and a line an
    // agent sent took its tick early.
    while ended.is_none() {
        now += 1;
        // Sixty ticks a second of wall time, from the start.
        let due = started + Duration::from_micros((now - first) * 1_000_000 / RATE);
        if ticks.is_some_and(|ticks| now - first > ticks) {
            break;
        }
        loop {
            let wait = due.saturating_duration_since(Instant::now());
            match if wait.is_zero() {
                // The tick is due: a line that is here already is answered before it.
                match inbox.try_recv() {
                    Ok(note) => Ok(note),
                    Err(TryRecvError::Empty) => Err(RecvTimeoutError::Timeout),
                    Err(TryRecvError::Disconnected) => Err(RecvTimeoutError::Disconnected),
                }
            } else {
                inbox.recv_timeout(wait)
            } {
                Ok(Note::Line(line)) => {
                    if let Some(reply) = mcp::handle_line_on(&mut host, &line) {
                        let _ = writeln!(out, "{reply}");
                        let _ = out.flush();
                    }
                    // The same tick is waited for still: a line takes no tick early.
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    if hear_on.is_none() {
                        hear_on = Some(Instant::now() + Duration::from_secs(SEATED_WITHIN_S));
                    }
                    // Standard input is closed: no line will come, so the tick is waited for
                    // by sleeping, not by spinning.
                    let left = due.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    std::thread::sleep(left.min(Duration::from_millis(20)));
                }
            }
        }
        let pumping = seat.try_borrow_mut().map(|mut seat| seat.pump(now));
        if matches!(pumping, Ok(false)) {
            ended = seat.borrow().ended();
        }
        if let Some(until) = hear_on {
            // Standard input ended: a seat the server did not seat yet hears a moment longer
            // whether it is taken or refused.
            let connecting = seat
                .borrow()
                .linked
                .as_ref()
                .is_some_and(|linked| linked.client.state() == ClientState::Connecting);
            if !connecting || Instant::now() >= until {
                break;
            }
        }
    }
    seat.borrow_mut().close();
    match ended {
        Some(why) => Err(CliError::Failed(why)),
        None => Ok(()),
    }
}
