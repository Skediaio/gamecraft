//! The network over sockets (`docs/design/networking.md`, *Transport*, step 5): a headless
//! server (`gamecraft-cli serve --file WORLD --net ADDR`) and a headless client
//! (`gamecraft-cli join ws://ADDR/ --file WORLD`), WebSocket over TCP.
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
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use gamecraft_automation::{Host, NetBackend, rpc};
use gamecraft_net::link::Link;
use gamecraft_net::{
    ClientState, Epoch, Hello, NetClient, Plan, Role, Serving, SocketLink, identity,
};
use serde_json::{Map, Value, json};

use crate::args::Args;
use crate::{CliError, Res, commands, help};

/// Ticks a second.
const RATE: u64 = 60;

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
            Ok(saved) => eprintln!(
                "gamecraft-cli: saved {}",
                saved.get("path").unwrap_or(&Value::Null)
            ),
            Err(e) => eprintln!("gamecraft-cli: the epoch was not saved: {e}"),
        },
        Epoch::Drop => {
            if host.session_mut().begin_epoch().is_ok() {
                eprintln!(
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
    eprintln!("gamecraft-cli: serving the world on {}", bound.url());
    bound.set_epoch_dir(epoch_dir.map(str::to_string));
    if epoch_dir.is_none() {
        eprintln!(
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
        fingerprint: identity::fingerprint(&document),
        engine: identity::engine(),
        target: identity::target().to_string(),
        name: a.value("--name")?.unwrap_or("player").to_string(),
        role,
        token: 0,
    };
    let mut client =
        NetClient::new(hello, document).map_err(|e| CliError::Failed(e.to_string()))?;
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
