//! A world served over sockets, natively: [`Serving`] owns a [`NetServer`] and a
//! [`Listener`], and the host's own thread pumps it around each tick of the simulation
//! ([`Serving::before_tick`] and [`Serving::after_tick`]). The command line
//! (`gamecraft-cli serve --net`), the window (`net.host`) and the MCP server serve through
//! this one: the protocol is the session's, the sockets [`crate::socket`]'s, and what is here
//! is the order of a tick, written once.
//!
//! Before the step into tick `now`: the connections whose handshake completed, the packets
//! that arrived and the connections that ended, then the seats' commands in seat order and
//! the inputs of the tick. After it: the shots (lag compensation, then their events), the
//! messages shown, what moved, and a packet to each seat. A command of the host's own that
//! changed the world between two ticks goes out at once ([`Serving::host_command`]), in
//! journal order with the rest.
//!
//! Nothing here reads a clock: the host's thread hands in the tick, and the reader threads
//! hand it packets. A host that stops stepping stops answering, and its seats go absent.
//!
//! The journal's epoch is the host's to end ([`Serving::epoch_due`]): every ten minutes with
//! a folder to write it to ([`Serving::set_epoch_dir`]), and always before the journal fills,
//! so a run of hours never stops recording. Without a folder the epoch is dropped, counted in
//! `net.state`.

use std::collections::BTreeMap;

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

use crate::link::Link;
use crate::replica::capture;
use crate::server::{ClientId, ServerConfig};
use crate::session::{Event, NetServer, SessionConfig, total_journal};
use crate::socket::{Listener, SocketLink};
use crate::{NetError, identity};

/// How often a server with an epoch folder writes an epoch away, ticks: ten minutes.
pub const EPOCH_TICKS: u64 = 36_000;

/// A server bound on a socket, pumped by its host's thread.
pub struct Serving {
    net: NetServer,
    listener: Listener,
    /// The server's end of each connection, by connection id.
    sockets: BTreeMap<ClientId, SocketLink>,
    /// The configuration the server was opened with, to answer `net.state`.
    epoch_dir: Option<String>,
    epochs_dropped: u64,
    epoch_since: u64,
    now: u64,
}

/// What to do with the journal's epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Epoch {
    /// Nothing yet.
    Keep,
    /// Write it away to this folder (`net.save` with its `dir`).
    Save(String),
    /// The journal is full and there is no folder: end the epoch and drop it.
    Drop,
}

impl std::fmt::Debug for Serving {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Serving")
            .field("url", &self.url())
            .field("now", &self.now)
            .finish()
    }
}

impl Serving {
    /// Serves `document` (the world the host's session opened) on `addr`
    /// (`127.0.0.1:7000`, or `127.0.0.1:0` for any free port) from tick `now`. The engine's
    /// name and the document's fingerprint are what a hello must match.
    pub fn bind(addr: &str, now: u64, document: &World) -> Result<Serving, NetError> {
        let config = SessionConfig {
            fingerprint: identity::fingerprint(document),
            engine: identity::engine(),
            ..SessionConfig::default()
        };
        Self::with(addr, now, document, config)
    }

    /// As [`Serving::bind`], with the session's configuration (a world's `network.set`).
    pub fn with(
        addr: &str,
        now: u64,
        document: &World,
        config: SessionConfig,
    ) -> Result<Serving, NetError> {
        let net = NetServer::new(config, ServerConfig::default(), document)?;
        let listener = Listener::bind(addr)?;
        Ok(Serving {
            net,
            listener,
            sockets: BTreeMap::new(),
            epoch_dir: None,
            epochs_dropped: 0,
            epoch_since: now,
            now,
        })
    }

    /// `ws://HOST:PORT/`: the address a client joins.
    pub fn url(&self) -> String {
        self.listener.url()
    }

    /// The port served on (with 0 asked for, the one the system gave).
    pub fn port(&self) -> u16 {
        self.listener.local_addr().port()
    }

    /// The network session, for what only the host asks of it (`net.kick`, `net.role`).
    pub fn net(&self) -> &NetServer {
        &self.net
    }

    /// The network session, for what only the host asks of it.
    pub fn net_mut(&mut self) -> &mut NetServer {
        &mut self.net
    }

    /// Where the journal's epochs are written (`net.save`); `None` drops them.
    pub fn set_epoch_dir(&mut self, dir: Option<String>) {
        self.epoch_dir = dir;
    }

    /// The tick the server is at.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// How many are connected.
    pub fn connections(&self) -> usize {
        self.sockets.len()
    }

    /// Before the step into tick `now`: takes the connections, the packets and the ends of
    /// the connections since the last call, runs the seats' commands in seat order on
    /// `session`, and gives the seats' inputs for the tick to `sim.input`. The other events
    /// (joined, absent, gone) are handed back in order.
    pub fn before_tick(&mut self, now: u64, session: &mut Session) -> Vec<Event> {
        self.now = now;
        while let Some((id, link)) = self.listener.accept() {
            if self.net.connect(id).is_ok() {
                self.sockets.insert(id, link);
            }
        }
        let mut packets = Vec::new();
        let mut ended = Vec::new();
        for (id, link) in &mut self.sockets {
            while let Some(packet) = link.receive(now) {
                packets.push((*id, packet));
            }
            if link.closed() {
                ended.push(*id);
            }
        }
        let world = session.current_world();
        for (id, packet) in packets {
            // A bad packet is counted by the session and dropped.
            let _ = self.net.receive(now, id, &packet, world);
        }
        for id in ended {
            self.drop_connection(id);
        }
        self.drop_let_go();
        let events = self.net.run_requests(now, session);
        for (_, entity, input) in self.net.take_inputs(now) {
            let mut params = input;
            params.insert("entity".to_string(), json!(entity.0));
            // An input the engine refuses is the client's mistake: it is dropped.
            let _ = session.run("sim.input", &Value::Object(params));
        }
        events
    }

    /// After the step that ended on tick `now`: the shots, the messages, what moved, and a
    /// packet to each seat. `false` once the tick went back (the host loaded an older state
    /// or started again): what was served is not this run, so the server must stop
    /// ([`Serving::stop`]).
    pub fn after_tick(&mut self, now: u64, session: &mut Session) -> bool {
        if now < self.now {
            return false;
        }
        self.now = now;
        if !session.is_playing() {
            return true;
        }
        // The shots of the tick: lag compensation, then their events.
        self.net.compensate(now, session);
        self.net.note_shots(now, session);
        self.net.note_bursts(now, session);
        // What the step showed the players (a trigger's or a script's message, or the host's
        // own this tick), to the seats it is for.
        self.net.note_messages(now, session);
        let Some(sim) = session.live() else {
            return true;
        };
        let replicas = capture(sim);
        self.net.note_owners(now, sim);
        // What the fallen bodies' records say: told to the seats with their next records.
        self.net.note_falls(sim);
        let world = session.current_world();
        let mut lost = Vec::new();
        for (conn, packet) in self.net.send(now, world, &replicas) {
            let Some(link) = self.sockets.get_mut(&conn) else {
                continue;
            };
            if link.send(now, packet).is_err() {
                lost.push(conn);
            }
        }
        for conn in lost {
            self.drop_connection(conn);
        }
        self.drop_let_go();
        true
    }

    /// A command of the host's own changed `session`'s world between two ticks (a line of
    /// the JSON-lines protocol, a key of the window): what it changed goes out now, in
    /// journal order with what the seats asked for.
    pub fn host_command(&mut self, session: &Session) {
        let journal = total_journal(session);
        let world = session.current_world();
        // Only a message too large for the channel fails here, and then the edit is dropped;
        // the next tick carries the state of then.
        let _ = self.net.sync_document(self.now, world, None, journal);
        self.drop_let_go();
    }

    /// Answers `net.state` on a serving host: the session's report, where the epochs go and
    /// how many were dropped, and what each connection's socket counted.
    pub fn state_json(&self) -> Value {
        let mut state = self.net.state_json(self.now);
        if let Some(object) = state.as_object_mut() {
            object.insert("url".to_string(), json!(self.url()));
            object.insert(
                "epochs".to_string(),
                json!({
                    "dir": self.epoch_dir,
                    "dropped": self.epochs_dropped,
                }),
            );
        }
        if let Some(seats) = state.get_mut("seats").and_then(Value::as_array_mut) {
            for seat in seats.iter_mut().filter_map(Value::as_object_mut) {
                let link = seat
                    .get("connection")
                    .and_then(Value::as_u64)
                    .and_then(|id| u32::try_from(id).ok())
                    .and_then(|id| self.sockets.get(&ClientId(id)))
                    .map(|link| link.counters().to_json());
                seat.insert("link".to_string(), link.unwrap_or(Value::Null));
            }
        }
        state
    }

    /// What the sockets counted, packets and bytes both ways.
    pub fn counters(&self) -> crate::link::Counters {
        let mut total = crate::link::Counters::default();
        for link in self.sockets.values() {
            total.add(link.counters());
        }
        total
    }

    /// Whether the journal's epoch must end: every [`EPOCH_TICKS`] with an epoch folder, and
    /// always before the journal fills (three quarters of its cap), so a run of hours never
    /// stops recording.
    pub fn epoch_due(&self, session: &Session, now: u64) -> Epoch {
        let entries = session.journal().map_or(0, |j| j.entries.len());
        let full = entries >= session.journal_cap() / 4 * 3;
        let timed = self.epoch_dir.is_some() && now.saturating_sub(self.epoch_since) >= EPOCH_TICKS;
        if !full && !timed {
            return Epoch::Keep;
        }
        match &self.epoch_dir {
            Some(dir) => Epoch::Save(dir.clone()),
            None => Epoch::Drop,
        }
    }

    /// Notes that the epoch ended at tick `now` ([`Serving::epoch_due`]); `dropped` counts
    /// the ones that were not kept, for `net.state`.
    pub fn epoch_ended(&mut self, now: u64, dropped: bool) {
        self.epoch_since = now;
        if dropped {
            self.epochs_dropped = self.epochs_dropped.saturating_add(1);
        }
    }

    /// Ends the server: every seat is let go and the listening socket closes.
    pub fn stop(self) {}

    fn drop_connection(&mut self, id: ClientId) {
        if let Some(mut link) = self.sockets.remove(&id) {
            link.close();
        }
        let _ = self.net.disconnect(id);
    }

    /// Closes the sockets of the seats the session let go since the last call, with a close
    /// frame that says why: a seat not heard from, or one that could not keep up. Without it
    /// the client never learns it was let go, and sends into a connection nobody reads.
    fn drop_let_go(&mut self) {
        for (id, reason) in self.net.take_let_go() {
            if let Some(link) = self.sockets.get_mut(&id) {
                link.close_saying(Some((1000, reason)));
            }
            self.drop_connection(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_on_any_free_port_names_its_address_and_its_epoch_stays() {
        let world = gamecraft_engine::example_world();
        let serving = Serving::bind("127.0.0.1:0", 0, &world).expect("a server");
        assert!(
            serving.url().starts_with("ws://127.0.0.1:"),
            "{}",
            serving.url()
        );
        assert_eq!(serving.connections(), 0);
        assert_eq!(serving.now(), 0);
        let state = serving.state_json();
        assert_eq!(state["role"], "server");
        assert_eq!(state["url"], serving.url());
        assert_eq!(state["epochs"]["dropped"], 0);
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).expect("it plays");
        assert_eq!(serving.epoch_due(&session, 1), Epoch::Keep);
        drop(serving);
    }
}
