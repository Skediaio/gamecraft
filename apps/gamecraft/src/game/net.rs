//! The window in a network session (`docs/design/networking.md`, step 5): the four network
//! commands on the window's own session, and what a window shows once it joined.
//!
//! - `net.host` serves the window's world from the window: one [`Serving`], the server of
//!   `gamecraft-cli serve --net`, pumped by the window's own thread between its steps. A
//!   seat's input is a record the server hands the session, whoever wrote it (rule 5).
//! - `net.join` makes the window a client: it stamps its input ahead of the server's tick and
//!   shows its own character predicted between the server's states. Nothing is copied each
//!   tick: the window lends its session's simulation to the predictor (the two exchange what
//!   they run, [`Session::swap_running`]), so what the prediction hears, hits and shows is
//!   what the window draws and sounds. Until the server's first state of the own character,
//!   the window shows the others' replicas from a session of the world the client holds.
//! - A joined window runs no world command of its own: it asks the server
//!   ([`Remote`]) and the answer comes back on its control channel.
//! - `net.open {relay}` and `net.join {url, seat, peers}` make the window a peer of a
//!   session of peers at a relay (`docs/design/rollback.md`, *The relay*): one
//!   [`PeerSession`] over the window's connection (a socket natively, the page's WebSocket in
//!   a browser, both behind [`Transport`]), pumped by the window around its steps as a server
//!   is, with a clock of its own (the link's time is wall time in ticks, not the session's
//!   tick, which stands still until the relay says start). The window plays its character as
//!   ever, follows a script while it has one (`Game::follow_script`), and holds at a tick
//!   when it is asked to (`Game::hold_at`); the engine's session exchanges the records.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::Follow;
use super::{Game, postures};
use gamecraft_automation::{NetBackend, Remote};
use gamecraft_engine::Session;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_net::Epoch;
use gamecraft_net::{
    ClientState, Exact, Hello, NetClient, NetError, PeerSession, Plan, Pose, Predictor, Role,
    Script, Transport, engine, fingerprint, target,
};
use gamecraft_world::{EntityId, World};
use serde_json::{Map, Value, json};

/// Besides a round trip and the window's last frame, how far ahead of the server's clock a
/// joined window's prediction runs, stamping each input for the tick it applies it at: the
/// room a server leaves between an input's arrival and the tick it is for.
const LEAD_TICKS: u64 = 2;

/// The most ticks of lead: a server keeps a seat's inputs up to 120 ticks ahead of its clock
/// and drops those beyond. A window whose frames take longer than this leads no longer.
const MAX_LEAD_TICKS: u64 = 100;

/// The longest frame whose seconds are counted in ticks: a minute.
const A_LONG_FRAME_S: f64 = 60.0;

/// The lead of a window whose last round trip in ticks was `round_trip` and whose last frame
/// took `frame` ticks ([`Joined::lead`]).
fn lead_for(round_trip: Option<u64>, frame: u64) -> u64 {
    let round_trip = round_trip.unwrap_or(0).max(frame);
    LEAD_TICKS
        .saturating_add(round_trip)
        .saturating_add(frame)
        .min(MAX_LEAD_TICKS)
}

/// A frame's seconds in ticks: a frame that took longer than the lead counts
/// as one of the lead's cap (the window's own stepping counts at most four, but its lead
/// covers what the frame really took).
pub(super) fn frame_ticks(frame_s: f64) -> u64 {
    if !frame_s.is_finite() || frame_s <= 0.0 {
        return 0;
    }
    let ticks = frame_s.min(A_LONG_FRAME_S) * f64::from(gamecraft_sim::TICK_HZ);
    // Bounded by `A_LONG_FRAME_S`: the cast cannot wrap.
    ticks.ceil() as u64
}

/// For how many past ticks a joined window keeps the inputs it made: a predictor that starts,
/// or starts again, within them steps them again.
const KEPT_INPUT_TICKS: u64 = 240;

/// How far the prediction may run ahead of where the server's clock puts the server: its
/// clock moves one state packet at a time, and a window whose frames step a little faster
/// than the server's waits a tick only beyond this.
const SLACK_TICKS: u64 = 8;

/// What one tick of a joined window did.
#[derive(Debug, PartialEq)]
enum Step {
    /// A tick ran, with the answer of the window's step when there was one.
    Ran(Option<Value>),
    /// The window is joined no longer.
    Left,
}

/// The window's part in the network session: none, a server, a peer, or a client.
#[derive(Default)]
enum State {
    #[default]
    Idle,
    #[cfg(not(target_arch = "wasm32"))]
    Serving(Box<gamecraft_net::Serving>),
    Peers(Box<PeerSession>),
    Joined(Box<Joined>),
}

/// The window's network session, shared by its [`NetBackend`] (the commands) and its
/// [`Remote`] (what the server is asked): both are the host's, so both share this.
#[derive(Clone)]
pub(crate) struct Net {
    state: Rc<RefCell<State>>,
    /// The tick of the window's session at its last frame: a server it hosts is pumped at it.
    now: Rc<Cell<u64>>,
    /// The ticks of wall time since the window became a peer at a relay, a frame's worth a
    /// frame: the link's time while it is one ([`PeerSession`]).
    peer_now: Rc<Cell<u64>>,
    /// Whether the session of peers' last warning was told already ([`Game::tell_peer_warning`]):
    /// told once each time it starts, not a frame long. It is the session's own, `false` from
    /// the moment the window takes up a session ([`Net::peers`]), so a new session tells its
    /// first warning whatever the last one told (2026-12-21: until then it was the window's,
    /// cleared only when a warning went off, and stayed set over a session that ended with its
    /// warning on).
    pub(super) peer_warning_told: Rc<Cell<bool>>,
    /// The seats this window held at a relay, by seat: the relay's address and the token of
    /// the welcome, which bring the window back on the seat (`net.join` with no `url` and no
    /// `seat`). The token is shown nowhere.
    held_seats: Rc<RefCell<BTreeMap<u32, HeldSeat>>>,
    /// Whether a window that serves plays a character of its own meanwhile; `false` when it
    /// only serves and watches (`net.host {play: false}`), and then every character is the
    /// seats' and it sends no input.
    watching: Rc<Cell<bool>>,
    /// Where a window that named a session returns when the server lets its seat go
    /// ([`ReturnTo`]).
    pub(super) returning: Rc<RefCell<Option<ReturnTo>>>,
    /// The plan the window was given (`?plan=`, `--plan`), kept until it is joined and handed
    /// to the joined state it takes: a page reads its plan before it joins, and a window that
    /// returns to its seat goes on with it ([`Game::follow_plan`]).
    plan: Rc<RefCell<Option<Value>>>,
}

/// The most times in a row a window returns to the seat the server let go: a server that
/// lets it go each time is the window's to leave.
pub(crate) const MAX_RETURNS: u32 = 3;

/// After this long seated, what went before is forgotten and the window may return again.
const RETURNS_RESET_S: f64 = 30.0;

/// A window's way back to the seat the server let go: the session's address, and how many
/// times in a row it returned. A server closes the socket of a seat it does not hear from for
/// `timeout_ticks` and of one that cannot keep up, saying why, and keeps the seat for its
/// token: a page whose one long frame (a software adapter compiling pipelines) outlasted the
/// timeout comes back with it instead of being out of the round for good.
#[derive(Clone, Debug)]
pub(crate) struct ReturnTo {
    /// The session's address (`ws://HOST:PORT/`).
    pub url: String,
    /// The document the window opened with, as it was when it named the session: a returning
    /// window joins from it. The document it was left with holds the server's edits and its
    /// view, and a hello promises the project's fingerprint, which is the opening one's.
    pub opening: World,
    /// The seconds of frames it held a seat since it last returned.
    held_s: f64,
    /// The returns so far, in a row.
    pub returns: u32,
}

impl ReturnTo {
    /// A window's way back to the session at `url`, from the document `opening` it opens.
    pub(super) fn new(url: &str, opening: &World) -> ReturnTo {
        ReturnTo {
            url: url.to_string(),
            opening: opening.clone(),
            held_s: 0.0,
            returns: 0,
        }
    }

    /// Whether the window returns once its connection ended with `why`: yes when the server
    /// let the seat go or the connection failed or gave way under a long frame, and no when
    /// the server refused the window, ended the session on purpose (a normal closure without
    /// a reason, as `net.leave` sends) or went away (1001), and no past [`MAX_RETURNS`].
    fn after(&mut self, why: &str) -> bool {
        const CLOSED: &str = "the server closed the connection (";
        if let Some(said) = why.strip_prefix(CLOSED) {
            let let_go = said.starts_with("code 1000, the server let this seat go");
            if !let_go {
                return false;
            }
        }
        self.returns < MAX_RETURNS
    }

    /// A frame of `frame_s` seconds in which the window held its seat: what went before is
    /// forgotten after [`RETURNS_RESET_S`] of them.
    fn held(&mut self, frame_s: f64) {
        if frame_s.is_finite() && frame_s > 0.0 {
            self.held_s += frame_s;
        }
        if self.held_s >= RETURNS_RESET_S {
            self.held_s = 0.0;
            self.returns = 0;
        }
    }
}

impl Net {
    /// A window in no network session.
    pub(crate) fn new() -> Net {
        Net {
            state: Rc::default(),
            now: Rc::default(),
            peer_now: Rc::default(),
            peer_warning_told: Rc::default(),
            held_seats: Rc::default(),
            watching: Rc::default(),
            returning: Rc::default(),
            plan: Rc::default(),
        }
    }

    /// Whether a window that serves sends no input of its own and keeps no character from
    /// its seats: it only serves and watches (`net.host {play: false}`). `false` in every
    /// other session, and for a window that plays.
    pub(crate) fn watching(&self) -> bool {
        self.watching.get()
    }

    /// The tick the window's session is at: remembered for what runs between two frames.
    pub(crate) fn at(&self, tick: u64) {
        self.now.set(tick);
    }

    /// Whether the window serves a session.
    pub(crate) fn serving(&self) -> bool {
        match &*self.state.borrow() {
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) => true,
            #[cfg(not(target_arch = "wasm32"))]
            State::Idle | State::Peers(_) | State::Joined(_) => false,
            #[cfg(target_arch = "wasm32")]
            State::Idle | State::Peers(_) | State::Joined(_) => false,
        }
    }

    /// Whether the window is a peer of a session of peers at a relay (a native window over
    /// its socket, a page over its WebSocket).
    pub(crate) fn peering(&self) -> bool {
        matches!(&*self.state.borrow(), State::Peers(_))
    }

    /// Whether the window joined a session as a client.
    pub(crate) fn joined(&self) -> bool {
        matches!(&*self.state.borrow(), State::Joined(_))
    }

    /// `ws://HOST:PORT/`: the address the window's server is joined at, when it serves one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn url(&self) -> Option<String> {
        match &*self.state.borrow() {
            State::Serving(server) => Some(server.url()),
            State::Idle | State::Peers(_) | State::Joined(_) => None,
        }
    }

    /// The tick the window's simulation is at: in a joined window the prediction's, in the
    /// server's tick numbers (the prediction's own simulation counts from its start).
    pub(crate) fn predicted_tick_or(&self, session: &Session) -> Option<u64> {
        let own = || session.live().map(|sim| sim.tick());
        match &*self.state.borrow() {
            State::Joined(joined) => joined.predicted_tick().or_else(own),
            #[cfg(not(target_arch = "wasm32"))]
            State::Idle | State::Serving(_) | State::Peers(_) => own(),
            #[cfg(target_arch = "wasm32")]
            State::Idle | State::Peers(_) => own(),
        }
    }

    /// Where a join stands for the loading screen ([`crate::loading`]): connecting, seated
    /// without the server's first state yet, or over with why (the server refused it, or the
    /// client stopped waiting for it: nobody answered its hello, or no state came); `None`
    /// when the window is not joining (joined and playing, or no session).
    pub(crate) fn joining(&self) -> Option<crate::loading::Joining> {
        match &*self.state.borrow() {
            State::Joined(joined) => match joined.client.state() {
                ClientState::Connecting => Some(crate::loading::Joining::Connecting),
                ClientState::Seated if joined.clock_seen.is_none() => {
                    Some(crate::loading::Joining::Receiving)
                }
                ClientState::Seated => None,
                ClientState::Refused => Some(crate::loading::Joining::Failed(format!(
                    "The session at {} refused this window: {}.",
                    joined.url,
                    joined.client.refusal().unwrap_or("it gave no reason")
                ))),
                ClientState::TimedOut => Some(crate::loading::Joining::Failed(format!(
                    "The join failed: {}.",
                    joined
                        .client
                        .timeout()
                        .unwrap_or("the client stopped waiting")
                ))),
            },
            _ => None,
        }
    }

    /// The client's state, once the window joined.
    fn client(&self) -> Option<ClientState> {
        match &*self.state.borrow() {
            State::Joined(joined) => Some(joined.client.state()),
            #[cfg(not(target_arch = "wasm32"))]
            State::Idle | State::Serving(_) | State::Peers(_) => None,
            #[cfg(target_arch = "wasm32")]
            State::Idle | State::Peers(_) => None,
        }
    }

    /// What the page shows of a peer's session (`window.__gcNet`'s `peer`): what the engine's
    /// session knows and the connection's state, as `net.state` lays them together, without
    /// the hash (the window's brief adds it while it holds). `None` in no session of peers.
    pub(crate) fn peer_brief(&self, session: &Session) -> Option<Value> {
        let state = self.state.borrow();
        let State::Peers(peer) = &*state else {
            return None;
        };
        Some(peer.state_json(session))
    }
}

/// A seat this window held: the relay it met, and the token of its welcome.
#[derive(Clone)]
pub(super) struct HeldSeat {
    url: String,
    token: u64,
}

impl NetBackend for Net {
    /// The seat this window held last at a relay, with the relay's address and the token of
    /// its welcome: what `net.join` with no `url` and no `seat` comes back on. The newest
    /// seat held; `None` when the window held none at a relay.
    fn seat_held(&mut self) -> Option<(String, u32, u64)> {
        let held = self.held_seats.borrow();
        let (seat, held) = held.iter().next_back()?;
        (!held.url.is_empty()).then(|| (held.url.clone(), *seat, held.token))
    }

    fn state(&mut self) -> Result<Value, String> {
        match &mut *self.state.borrow_mut() {
            State::Idle => Err(
                "this window is in no network session; net.host serves its world or net.join \
                 joins a server"
                    .to_string(),
            ),
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(server) => Ok(server.state_json()),
            State::Peers(peer) => Ok(peer.link_json()),
            State::Joined(joined) => Ok(joined.client.state_json()),
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    fn set_role(&mut self, seat: u32, role: &str) -> Result<Value, String> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(server) => {
                let role = Role::parse(role).ok_or_else(|| invalid_role(role))?;
                server
                    .net_mut()
                    .set_role(seat, role)
                    .map_err(|e| e.to_string())?;
                let entities = server
                    .net()
                    .seats()
                    .into_iter()
                    .find(|(id, _, _, _)| *id == seat)
                    .map(|(_, _, _, owned)| owned.iter().map(|id| id.0).collect::<Vec<u64>>())
                    .unwrap_or_default();
                Ok(json!({ "seat": seat, "role": role.name(), "entities": entities }))
            }
            _ => Err(
                "net.role: this window does not serve the session (it is in none, or joined \
                 one as a client); the window that serves it gives roles"
                    .to_string(),
            ),
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
    fn kick(&mut self, seat: u32, reason: &str) -> Result<Value, String> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(server) => {
                server
                    .net_mut()
                    .kick(seat, reason)
                    .map_err(|e| e.to_string())?;
                Ok(json!({ "seat": seat, "kicked": true }))
            }
            _ => Err(
                "net.kick: this window does not serve the session (it is in none, or joined \
                 one as a client); the window that serves it sends seats away"
                    .to_string(),
            ),
        }
    }

    fn can(&self, id: &str) -> Result<(), String> {
        let state = self.state.borrow();
        match (&*state, id) {
            // A page has no listening socket: it joins (`?net=`, `web.rs`).
            (State::Idle, "net.host") if cfg!(target_arch = "wasm32") => {
                Err(PAGE_CANNOT_SERVE.to_string())
            }
            (State::Idle, _) => Ok(()),
            (_, "net.leave" | "net.profile" | "net.state") => Ok(()),
            #[cfg(not(target_arch = "wasm32"))]
            (State::Serving(_), _) => {
                Err("this window serves a session already; net.leave stops it first".to_string())
            }
            (State::Peers(_), _) => Err(
                "this window is a peer of a session already; net.leave ends it first".to_string(),
            ),
            (State::Joined(_), _) => {
                Err("this window joined a session already; net.leave closes it first".to_string())
            }
        }
    }

    fn host(&mut self, port: u16, play: bool, document: &World) -> Result<Value, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (port, play, document);
            Err(PAGE_CANNOT_SERVE.to_string())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            use gamecraft_net::Serving;
            let address = format!("127.0.0.1:{port}");
            let server = Serving::bind(&address, self.now.get(), document)
                .map_err(|e| format!("cannot serve the world on {address}: {e}"))?;
            let answer = json!({ "url": server.url(), "port": server.port(), "play": play });
            self.watching.set(!play);
            *self.state.borrow_mut() = State::Serving(Box::new(server));
            Ok(answer)
        }
    }

    fn join(&mut self, url: &str, seat: Option<u32>, document: &World) -> Result<Value, String> {
        let token = seat
            .and_then(|seat| self.held_seats.borrow().get(&seat).map(|held| held.token))
            .unwrap_or(0);
        let hello = Hello {
            fingerprint: fingerprint(document),
            engine: engine(),
            target: target().into(),
            name: "window".to_string(),
            role: Role::Player,
            token,
        };
        // The client's sentences, when it stops waiting for this server, name it.
        let client = NetClient::new(hello, document.clone())
            .map_err(|e| e.to_string())?
            .at(url);
        let link = open_link(url).map_err(|e| e.to_string())?;
        let answer = json!({
            "role": "client",
            "state": "connecting",
            "seat": seat,
            "url": url,
        });
        let mut joined = Joined::new(client, link, url);
        // The plan the window was given before it joined is followed from its seat.
        if let Some(plan) = self.plan.borrow().as_ref() {
            let _ = joined.follow_plan(plan);
        }
        *self.state.borrow_mut() = State::Joined(Box::new(joined));
        Ok(answer)
    }

    fn peers(
        &mut self,
        url: &str,
        settings: &gamecraft_engine::rollback::RollbackSettings,
        seat: u8,
        own: Option<Vec<EntityId>>,
        name: &str,
        document: &World,
        token: u64,
    ) -> Result<Value, String> {
        if matches!(&*self.state.borrow(), State::Peers(_)) {
            return Err(
                "this window is a peer of a session already; net.leave ends it first".to_string(),
            );
        }
        // The seat this window held is still its player's: the relay keeps the token of its
        // welcome for the seat, and a join that names none comes back on it with the one the
        // window still holds (as a server's client returns to its seat), from any screen
        // whose button runs net.join for that seat. `token: 0` is left to mean the same; a
        // new player takes a seat nobody had.
        let token = if token != 0 {
            token
        } else {
            self.held_seats
                .borrow()
                .get(&u32::from(seat))
                .map(|held| held.token)
                .unwrap_or(0)
        };
        // The connection is the window's ([`open_link`]): a socket natively, the page's
        // WebSocket in a browser. A socket's connect returns once the handshake is done; a
        // page's does not wait, and what it writes goes out once the browser connected.
        let link = open_link(url).map_err(|e| format!("cannot reach the relay at {url}: {e}"))?;
        let peer = PeerSession::over(link, url, *settings, seat, own, name, document, token)
            .map_err(|e| format!("cannot meet the relay at {url}: {e}"))?;
        let answer = json!({
            "role": "peer",
            "mode": "relay",
            "phase": peer.phase().name(),
            "url": url,
            "seat": seat,
        });
        self.peer_now.set(0);
        // A new session: whatever the last one's warning told, this one's first warning is
        // told. Every way the window becomes a peer goes through here (`Game::join_peers`, a
        // menu's button, a line of the control socket, the page's `?relay=`), so no list of
        // the places a session ends is needed.
        self.peer_warning_told.set(false);
        *self.state.borrow_mut() = State::Peers(Box::new(peer));
        Ok(answer)
    }

    fn linked(&self) -> bool {
        self.peering()
    }

    fn leave(&mut self) -> Result<Value, String> {
        let mut state = self.state.borrow_mut();
        match &mut *state {
            State::Idle => Err("this window is in no network session to leave".to_string()),
            State::Peers(peer) => {
                peer.leave();
                *state = State::Idle;
                Ok(json!({ "left": "peers" }))
            }
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) => {
                *state = State::Idle;
                Ok(json!({ "left": "server" }))
            }
            State::Joined(joined) => {
                let closed = joined.link.close().map_err(|e| e.to_string());
                *state = State::Idle;
                closed?;
                Ok(json!({ "left": "client" }))
            }
        }
    }

    fn profile(&mut self) -> Result<Value, String> {
        match &*self.state.borrow() {
            State::Idle => Err(
                "this window is in no network session; net.profile tells what the link of a \
                 server or of a client counted"
                    .to_string(),
            ),
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(server) => {
                let state = server.state_json();
                let seats: Vec<Value> = state
                    .get("seats")
                    .and_then(Value::as_array)
                    .map(|seats| {
                        seats
                            .iter()
                            .map(|seat| {
                                json!({
                                    "seat": seat.get("seat").cloned().unwrap_or(Value::Null),
                                    "state": seat.get("state").cloned().unwrap_or(Value::Null),
                                    "rtt_ms": seat.get("rtt_ms").cloned().unwrap_or(Value::Null),
                                    "counted": gamecraft_net::counted(seat.get("link").unwrap_or(&Value::Null)),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!({
                    "role": "server",
                    "url": server.url(),
                    "play": !self.watching.get(),
                    "counted": gamecraft_net::counted(&server.counters().to_json()),
                    "seats": seats,
                }))
            }
            State::Peers(peer) => Ok(peer.link_profile()),
            State::Joined(joined) => Ok(joined.profile()),
        }
    }
}

impl Remote for Net {
    fn forwards(&self, _command: &str) -> bool {
        // Only a client with a seat asks the server; which commands go to it, the host
        // decides (`Host::forwards`: a command of its own, or the player's, stays here).
        self.client() == Some(ClientState::Seated)
    }

    fn request(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let mut state = self.state.borrow_mut();
        let State::Joined(joined) = &mut *state else {
            return Err(format!(
                "{command}: this window is no client of a network session"
            ));
        };
        if joined.client.state() != ClientState::Seated {
            return Err(format!(
                "{command}: the window is not seated in the session yet ({}): try again in a \
                 moment",
                client_state_name(joined.client.state())
            ));
        }
        let request = joined
            .client
            .request(command, params.clone())
            .map_err(|e| e.to_string())?;
        Ok(json!({ "sent": true, "request": request }))
    }
}

/// What a page answers `net.host`.
const PAGE_CANNOT_SERVE: &str = "a page cannot serve a world: it has no listening socket; a native window or \
     `gamecraft-cli serve --net` serves one, and the page joins it with net.join";

/// Whether the world the client shows, `shown` when it changed since the one the window
/// started over, is one to start over: it holds the character the seat plays, when the seat
/// plays one. A joining client first gets an edit that drops every moving entity of the
/// document it opened (they come with their replicas, when relevant), and the records a tick
/// later: in between the seat knows its character and the world the client shows lacks it.
/// A seat that plays nothing (a spectator, a game master, a player not seated yet) is shown
/// any world.
fn settled(own: Option<EntityId>, shown: Option<&World>) -> bool {
    own.is_none_or(|own| {
        shown.is_none_or(|world| world.entity(own).is_some_and(|e| e.character().is_some()))
    })
}

/// The error of a role's name that is none.
#[cfg(not(target_arch = "wasm32"))]
fn invalid_role(role: &str) -> String {
    format!("net.role: `{role}` is no role; player, spectator or game_master")
}

/// Opens the connection to the server at `url` (`ws://HOST:PORT/`): a socket natively, the
/// page's WebSocket in a browser. The seed is where the handshake's key and the frames' masks
/// follow from: time and a counter, which are no state of the world.
fn open_link(url: &str) -> Result<Box<dyn Transport>, NetError> {
    // A 32-bit counter: the browser's target has no 64-bit atomics.
    static OPENED: AtomicU32 = AtomicU32::new(0);
    let count = OPENED.fetch_add(1, Ordering::Relaxed);
    let seed = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64)
        .rotate_left(17)
        ^ u64::from(count).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    #[cfg(not(target_arch = "wasm32"))]
    {
        Ok(Box::new(gamecraft_net::SocketLink::connect(url, seed)?))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Ok(Box::new(crate::web::WebLink::connect(url, seed)?))
    }
}

/// A window that joined a server: its client, its connection, and what it shows.
struct Joined {
    client: NetClient,
    link: Box<dyn Transport>,
    url: String,
    /// The window's clock for its link ([`Joined::step`]): the server's tick as its last
    /// session packet gave it; its joined ticks until that came.
    now: u64,
    /// The ticks of the window's last frame ([`Game::frame_joined`]): the margin of its
    /// lead, and the least round trip it counts.
    frame: u64,
    /// The prediction of the own character; `None` until the server's first state of it.
    predictor: Option<Predictor>,
    /// The inputs the window made, by the tick the prediction applied each at (the server's
    /// tick numbers): a predictor that starts, or starts again, steps them again.
    sent: BTreeMap<u64, Map<String, Value>>,
    /// The input of this tick as it goes to the server: the tick it is stamped for, and it.
    stamped: Option<(u64, Map<String, Value>)>,
    /// The server's clock as its last state packet gave it, and this window's ticks since.
    clock_seen: Option<u64>,
    since: u64,
    /// The server's last exact state of the own character: which one, of which tick, and it.
    exact: Option<(EntityId, u64, Exact)>,
    /// The server's states of ticks the prediction did not reach yet: compared when it does.
    late: Vec<(EntityId, u64, Exact)>,
    /// The version of the client's world the predictor, or the session of the proxies,
    /// started over.
    version: u64,
    /// The session the others' replicas are shown from, until the prediction runs.
    proxies: Option<Session>,
    /// The reply lines of the server, for the control channel.
    lines: Vec<String>,
    /// The plan this window follows, as a page's `?plan=` or the native `--plan` gives it: what
    /// an agent playing this seat does, carried out against what the client shows
    /// (`gamecraft_net::plan`). Its input is the window's for as long as it runs; its requests
    /// go to the server as the window's own forwarded ones do.
    plan: Option<Plan>,
    /// The replies the server gave since the last frame, for the plan: they are the control
    /// channel's too.
    plan_replies: Vec<(u64, Result<Value, String>)>,
    /// Whether the window told that its client stopped waiting for the server
    /// ([`Game::net_read`]): once.
    gave_up_told: bool,
}

impl Joined {
    fn new(client: NetClient, link: Box<dyn Transport>, url: &str) -> Joined {
        Joined {
            client,
            link,
            url: url.to_string(),
            now: 0,
            frame: 0,
            predictor: None,
            sent: BTreeMap::new(),
            stamped: None,
            clock_seen: None,
            since: 0,
            exact: None,
            late: Vec::new(),
            version: 0,
            proxies: None,
            lines: Vec::new(),
            plan: None,
            plan_replies: Vec::new(),
            gave_up_told: false,
        }
    }

    /// Follows `plan` from now ([`Game::follow_plan`]): a plan that is wrong names its step,
    /// and changes nothing.
    fn follow_plan(&mut self, plan: &Value) -> Result<(), NetError> {
        let plan = Plan::from_json(plan)?;
        self.plan = Some(plan);
        self.client.forget_position();
        Ok(())
    }

    /// The plan's tick `now`: the input it asks for (none before the seat has its character
    /// and once the plan ended, when the window's keys stand in), and what it asks goes to
    /// the server as the window's own. An associated function of disjoint fields: it is
    /// called once a tick of the prediction, which is borrowed then (so that a keeper decides
    /// each tick from where the prediction has it), and once a frame while the prediction
    /// does not run (a seat that plays no character, or whose character's record did not come
    /// yet).
    fn plan_tick(
        plan: &mut Option<Plan>,
        client: &mut NetClient,
        replies: &mut Vec<(u64, Result<Value, String>)>,
        now: u64,
    ) -> Result<Option<Map<String, Value>>, NetError> {
        let Some(plan) = plan.as_mut() else {
            return Ok(None);
        };
        // The replies of this frame: the plan finds its own among them.
        let taken = std::mem::take(replies);
        let input = plan.tick_with(now, client, &taken);
        *replies = taken;
        let input = input?;
        if plan.done() || plan.failed().is_some() {
            // Over: the keys are back, and the timeline is read again.
            client.forget_position();
        }
        Ok(input)
    }

    /// The character this seat plays.
    fn own(&self) -> Option<EntityId> {
        self.client
            .welcome()
            .and_then(|welcome| welcome.owned.first().copied())
    }

    /// The token that returns the window to its seat, once it has one.
    fn token(&self) -> Option<(u32, u64)> {
        self.client
            .welcome()
            .map(|welcome| (welcome.seat, welcome.token))
    }

    /// How far ahead of the server's clock as this window estimates it its prediction runs
    /// and stamps its inputs: the lead, a round trip when one was measured, and the window's
    /// last frame. The estimate follows the last state packet, which is one trip old when it
    /// came (and older after a long frame), and the record needs the trip back: with half a
    /// round trip every input arrived after its tick, over a link of more than two ticks each
    /// way. The frame is the margin, and the least round trip: a page reads the server once
    /// a frame and answers its echoes there, so its round trip is at least its frame (two
    /// frames close together once measured none, and that stood for the next half second),
    /// and the two ticks were all the room its next burst had: at frames of half a second,
    /// steady, the older half of every burst came after its tick (measured in the browser
    /// smoke, 2026-12-11).
    fn lead(&self) -> u64 {
        lead_for(self.client.rtt_ticks(), self.frame)
    }

    /// What the link and the prediction counted (`net.profile`): the client's packets and
    /// bytes both ways, its round trip, the prediction's corrections and the lead.
    fn profile(&self) -> Value {
        let state = self.client.state_json();
        let field = |path: &str| state.pointer(path).cloned().unwrap_or(Value::Null);
        let prediction = match &self.predictor {
            Some(predictor) => {
                let stats = predictor.stats();
                json!({
                    "predicted": stats.predicted,
                    "matched": stats.matched,
                    "corrected": stats.corrected,
                    "resimulated": stats.resimulated,
                    "dropped": stats.dropped,
                    "restarts": stats.restarts,
                    "tick": predictor.tick(),
                })
            }
            None => Value::Null,
        };
        json!({
            "role": "client",
            "url": self.url,
            "seat": field("/seat"),
            "state": field("/state"),
            "lead_ticks": self.lead(),
            "interp_ticks": field("/interp_ticks"),
            "render_tick": field("/render_tick"),
            "server_tick": field("/server_tick"),
            "counted": self.client.counted_json(),
            "rtt_ms": field("/rtt_ms"),
            "echoes": field("/echoes"),
            "prediction": prediction,
        })
    }

    /// Reads what came until nothing is left; the server's answers become lines for the
    /// control channel. The error is a packet the protocol refuses.
    fn pump(&mut self) -> Result<(), NetError> {
        while let Some(frame) = self.link.receive(self.now) {
            self.client.receive(&frame)?;
        }
        let replies = self.client.take_replies();
        // The replies are the plan's this frame as much as the control channel's. While the
        // prediction runs the plan is ticked once each of its ticks (`Joined::tick`); until
        // then, once a frame.
        self.plan_replies.clone_from(&replies);
        // On the server's clock only: until the first session packet the link's clock is the
        // window's joined ticks, and a step begun on it has ages to make up when the server's
        // tick comes (a page that joins a server far into its run).
        if self.predictor.is_none()
            && let Some(clock) = self.client.clock()
        {
            let now = clock.tick;
            Self::plan_tick(
                &mut self.plan,
                &mut self.client,
                &mut self.plan_replies,
                now,
            )?;
        }
        for (request, answer) in replies {
            let reply = match answer {
                Ok(result) => json!({ "net_reply": request, "ok": true, "result": result }),
                Err(error) => json!({ "net_reply": request, "ok": false, "error": error }),
            };
            self.lines.push(reply.to_string());
        }
        Ok(())
    }

    /// Steps the window's tick `now` in `session` (the window's own): with `input`, the
    /// record the window made this tick, and `proxies`, where the others are shown. Then
    /// what goes out goes out: a hello until seated, then each tick's input, stamped for the
    /// tick it is applied at. The answer is the window's step's, for what it heard and hit;
    /// `session` ends with the simulation it shows: the prediction's, or the proxies'.
    fn step(
        &mut self,
        session: &mut Session,
        now: u64,
        input: Option<&Map<String, Value>>,
        proxies: &[(EntityId, Pose)],
    ) -> Result<Step, NetError> {
        // The window's clock for its link is the server's tick as its last session packet
        // gave it: in the server's tick numbers, so that what it counts in ticks is the
        // server's time, however long the window's frames are. Until that packet came the
        // clock is the window's joined ticks, one a step. Not the prediction's tick: that is
        // this estimate and the lead, the lead follows the round trip, and a round trip
        // counted on the prediction's tick moves with its own last count (a link of thirty
        // ticks was counted twenty-four and thirty-six by turns).
        self.now = match self.client.clock() {
            Some(clock) => clock.tick,
            None => self.now.max(now),
        };
        self.stamped = None;
        let stepped = self.tick(session, input, proxies);
        let sent = self.transmit();
        match (stepped, sent) {
            (Ok(answer), Ok(())) => Ok(Step::Ran(answer)),
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    }

    /// The tick itself: where the server is, the prediction and its correction.
    fn tick(
        &mut self,
        session: &mut Session,
        input: Option<&Map<String, Value>>,
        proxies: &[(EntityId, Pose)],
    ) -> Result<Option<Value>, NetError> {
        // The server's tick about now: its clock as its last state packet gave it, and this
        // window's ticks since (both step sixty a second); a new packet starts the count.
        let server = match self.client.clock() {
            Some(clock) => {
                if self.clock_seen != Some(clock.tick) {
                    self.clock_seen = Some(clock.tick);
                    self.since = 0;
                }
                let server = clock.tick.saturating_add(self.since);
                self.since = self.since.saturating_add(1);
                server
            }
            None => 0,
        };
        // Where the prediction is to be: the server's tick and the lead, so that an input
        // goes out for the tick the server is at when it arrives, and is applied here at the
        // tick the server applies it.
        let ahead = server.saturating_add(self.lead());
        // The world the window shows follows the server's: what the host or a seat changed
        // there, and which moving entities are near enough to be sent, starts the prediction
        // or the proxies again over the world the client shows.
        let version = self.client.world_version();
        let own = self.own();
        let world = (version != self.version).then(|| self.client.shown_world());
        // A world without the character the seat plays is not one to start over
        // ([`settled`]): what ran goes on until the server sent it.
        let world = world.filter(|world| settled(own, Some(world)));
        // The server's states of the own character: where the prediction starts, and what it
        // is corrected to; with those of ticks the prediction did not reach yet, oldest first.
        let mut states = std::mem::take(&mut self.late);
        states.extend(self.client.take_owner_states());
        states.sort_by_key(|(_, tick, _)| *tick);
        if let Some(own) = own {
            states.retain(|(id, _, _)| *id == own);
            if let Some((id, at, exact)) = states.last() {
                self.exact = Some((*id, *at, *exact));
            }
        } else {
            states.clear();
            self.exact = None;
            self.predictor = None;
        }
        let Some((_, at, exact)) = self.exact.filter(|_| own.is_some()) else {
            let follows = world.is_some();
            let answer = self.show_proxies(session, world, proxies);
            if follows {
                self.version = version;
            }
            return answer;
        };
        if let (Some(predictor), Some(own)) = (&self.predictor, own)
            && predictor.own() != own
        {
            // A seat that was given another character starts again.
            self.predictor = None;
        }
        // A predictor that starts, or starts again, made itself a new simulation over the
        // world the client shows now.
        let mut started = false;
        let mut catch_up: Vec<Option<Map<String, Value>>> = Vec::new();
        if self.predictor.is_none() {
            // The world the client shows now, when it changed; else the one the proxies run
            // over is the same.
            let world = world.unwrap_or_else(|| self.client.shown_world());
            let Some(own) =
                own.filter(|own| world.entity(*own).is_some_and(|e| e.character().is_some()))
            else {
                // The seat's character is not in the world the client shows yet: the others
                // are shown until its record came.
                return self.show_proxies(session, None, proxies);
            };
            self.predictor = Some(Predictor::start(
                world,
                own,
                at,
                &exact,
                self.sent.get(&at),
            )?);
            catch_up = (at.saturating_add(1)..ahead)
                .map(|tick| self.sent.get(&tick).cloned())
                .collect();
            self.proxies = None;
            self.version = version;
            started = true;
        } else if let Some(world) = world {
            let Some(predictor) = self.predictor.as_mut() else {
                return Ok(None);
            };
            predictor.restart(world, at, &exact)?;
            self.version = version;
            started = true;
        }
        let Some(predictor) = self.predictor.as_mut() else {
            return Ok(None);
        };
        if started {
            // The window's own simulation is stale then, and takes the predictor's before
            // the exchange below.
            session.take_running_from(predictor.session_mut());
        }
        // Each of the server's states is compared once the prediction reached its tick: a
        // state compared before would find no copy of a tick that is not predicted yet. Those
        // of the ticks predicted already are compared now, after the catch-up ticks. The
        // window's session shows the prediction: it hands its simulation to the predictor and
        // takes the stepped one back.
        let mut reached = states.partition_point(|(_, tick, _)| *tick <= predictor.tick());
        session.swap_running(predictor.session_mut());
        let predicted_already = states.get(..reached).unwrap_or(&[]);
        settle_falls(&mut self.client, predictor.tick().saturating_add(1));
        let caught = caught_up(
            predictor,
            catch_up,
            predicted_already,
            falls(&self.client, predictor.tick().saturating_add(1)),
        );
        session.swap_running(predictor.session_mut());
        caught?;
        // The tick the prediction steps to: the server's when it is behind, the next one
        // when it is ahead by less than [`SLACK_TICKS`] (the server's clock moves one state
        // packet at a time), and none when it ran further ahead: the window's clock is the
        // faster, and the picture waits a tick.
        let present = predictor.tick();
        let target = if ahead > present {
            ahead
        } else if present < ahead.saturating_add(SLACK_TICKS) {
            present.saturating_add(1)
        } else {
            self.late = states.split_off(reached);
            return Ok(None);
        };
        if target.saturating_sub(present) > gamecraft_net::MAX_CATCH_UP_TICKS {
            // A window that was away too long to catch up tick by tick starts again from the
            // server's state.
            return Err(NetError::Predict(format!(
                "the server's tick {target} is {} ticks ahead of the prediction at {present}; \
                 at most {} are stepped at once, so it starts again from the server's state",
                target.saturating_sub(present),
                gamecraft_net::MAX_CATCH_UP_TICKS
            )));
        }
        let mut answer = None;
        // One tick at a time, each with the window's input, each sent as it is stamped: a
        // frame that took long steps the ticks it missed with them, and the server is given
        // an input for each. A plan the window follows decides each of those ticks from where
        // the prediction has its character, so that a page of a frame a second or three
        // walks exactly to its mark in the prediction's time, not a frame's walk past it.
        while let Some(predictor) = self.predictor.as_mut() {
            if predictor.tick() >= target {
                break;
            }
            let own = predictor.own();
            let now = predictor.tick();
            // Where the prediction has the character: the simulation's state of it, not
            // the document's (which keeps where it was written).
            if let Some(position) = predictor
                .session()
                .live()
                .and_then(|sim| sim.character_state(own))
                .map(|state| state.position)
            {
                self.client.show_position(own, position);
            }
            let planned = Self::plan_tick(
                &mut self.plan,
                &mut self.client,
                &mut self.plan_replies,
                now,
            )?;
            let input = planned.as_ref().or(input);
            session.swap_running(predictor.session_mut());
            let stepped = predicted(predictor, input, proxies, falls(&self.client, now + 1))
                .and_then(|answer| {
                    let mut compared = Ok(());
                    while let Some((_, tick, exact)) = states.get(reached)
                        && *tick <= predictor.tick()
                    {
                        compared = predictor.reconcile(*tick, exact).map(|_| ());
                        reached += 1;
                    }
                    compared.map(|()| answer)
                });
            session.swap_running(predictor.session_mut());
            answer = stepped?;
            let next = predictor.tick();
            if let Some(input) = input.cloned() {
                self.sent.insert(next, input.clone());
                let oldest = next.saturating_sub(KEPT_INPUT_TICKS).saturating_add(1);
                self.sent = self.sent.split_off(&oldest);
                // Sent to the server for the tick it is applied at here, which is the one the
                // server is at when it arrives, with it for lag compensation.
                let mut stamped = input;
                stamped.insert("view_tick".to_string(), json!(next));
                self.stamped = Some((next, stamped));
                self.transmit()?;
                self.stamped = None;
            }
        }
        // The states of ticks beyond this one are compared when the prediction reaches them.
        self.late = states.split_off(reached);
        Ok(answer)
    }

    /// The tick the prediction is at, in the server's tick numbers; `None` until it runs.
    fn predicted_tick(&self) -> Option<u64> {
        self.predictor.as_ref().map(Predictor::tick)
    }

    /// What goes out at this tick: the hello while the window is not seated; then the input
    /// it stamped, with those the server did not acknowledge, and its echoes.
    fn transmit(&mut self) -> Result<(), NetError> {
        let frames = self.client.send(
            self.now,
            self.stamped.as_ref().map(|(tick, input)| (*tick, input)),
        )?;
        for frame in frames {
            self.link.send(self.now, frame)?;
        }
        Ok(())
    }

    /// Steps `session` over the world the client shows, with the others where their replicas
    /// are: until the prediction runs, and for a seat that plays no character. The session
    /// starts again over `world` when the client's changed (`None` keeps the one that runs,
    /// when there is one).
    fn show_proxies(
        &mut self,
        session: &mut Session,
        world: Option<World>,
        proxies: &[(EntityId, Pose)],
    ) -> Result<Option<Value>, NetError> {
        let world = match world {
            Some(world) => Some(world),
            None if self.proxies.is_none() => Some(self.client.shown_world()),
            None => None,
        };
        if let Some(world) = world {
            let mut fresh = Session::new(world);
            fresh.set_journal_hashes(false);
            fresh
                .run("sim.start", &json!({}))
                .map_err(|e| NetError::Predict(format!("the client's world does not play: {e}")))?;
            // The window's session shows this world's simulation from now on, and keeps it:
            // the proxies are placed and stepped in it.
            session.take_running_from(&mut fresh);
            self.proxies = Some(fresh);
        }
        for (id, pose) in proxies {
            if let Some(mut state) = session.live().and_then(|sim| sim.character_state(*id)) {
                state.position = pose.position;
                let [yaw, ..] = pose.rotation_deg;
                state.rotation_y_deg = yaw;
                state.body.velocity = pose.velocity;
                let _ = session.set_character_state(*id, &state);
            }
        }
        // What the server said of the bodies that fell, as the client shows them: the proxies'
        // simulation makes no fall of its own, and its clock is its own.
        let next = session.live().map_or(0, |sim| sim.tick().saturating_add(1));
        settle_falls(&mut self.client, next);
        session.give_falls(falls(&self.client, next));
        let answer = session
            .run("sim.step", &json!({ "ticks": 1, "hash": false }))
            .map_err(|e| NetError::Predict(format!("the client's world did not step: {e}")))?;
        Ok(Some(answer))
    }
}

/// What the predictor does before it steps a tick, while it holds the window's simulation:
/// the ticks from the server's state it started at to now (without a new input), and the
/// corrections to the states the server sent.
fn caught_up(
    predictor: &mut Predictor,
    catch_up: Vec<Option<Map<String, Value>>>,
    states: &[(EntityId, u64, Exact)],
    falls: BTreeMap<EntityId, gamecraft_sim::collapse::Fallen>,
) -> Result<(), NetError> {
    // Once for every tick it steps to now: the records are the window's, not a tick's.
    predictor.give_falls(falls);
    for input in catch_up {
        let tick = predictor.tick().saturating_add(1);
        predictor.predict(tick, input.as_ref(), Vec::new())?;
    }
    for (_, at, exact) in states {
        predictor.reconcile(*at, exact)?;
    }
    Ok(())
}

/// The predictor's work of one tick, while it holds the window's simulation: the tick itself
/// with its input, where the others are shown and where the bodies that fell lie. The answer
/// is the window's step's.
fn predicted(
    predictor: &mut Predictor,
    input: Option<&Map<String, Value>>,
    proxies: &[(EntityId, Pose)],
    falls: BTreeMap<EntityId, gamecraft_sim::collapse::Fallen>,
) -> Result<Option<Value>, NetError> {
    predictor.give_falls(falls);
    predictor.predict(predictor.tick().saturating_add(1), input, proxies.to_vec())?;
    Ok(predictor.stepped().cloned())
}

/// What the server said of every body that fell, as the client shows it at its render tick,
/// each fall begun at the tick of this window's clock ([`NetClient::falls_shown_from`]): what
/// the prediction and the proxies hold of a fall, in place of what they held
/// (`Session::give_falls`). The server decides how a body falls; a client's simulation makes
/// none of its own.
fn falls(client: &NetClient, own_tick: u64) -> BTreeMap<EntityId, gamecraft_sim::collapse::Fallen> {
    client.falls_shown_from(client.render_tick(), own_tick)
}

/// Settles, for a fall whose word just came, the tick it began at on this window's clock
/// ([`NetClient::settle_falls`]): its simulation is about to step `own_tick`.
fn settle_falls(client: &mut NetClient, own_tick: u64) {
    let render = client.render_tick();
    client.settle_falls(render, own_tick);
}

/// The client's state, as `net.state` writes it.
fn client_state_name(state: ClientState) -> &'static str {
    match state {
        ClientState::Connecting => "connecting",
        ClientState::Seated => "seated",
        ClientState::Refused => "refused",
        ClientState::TimedOut => "timed out: the join is over and its screen says why",
    }
}

impl Net {
    /// Whether the window takes part in a network session, as a server or as a client.
    pub(crate) fn busy(&self) -> bool {
        self.serving() || self.joined() || self.peering()
    }

    /// Where the client shows every entity it holds, at its render tick: the proxies a
    /// prediction steps with.
    fn proxies(&self) -> Vec<(EntityId, Pose)> {
        match &*self.state.borrow() {
            State::Joined(joined) => {
                let timeline = joined.client.timeline();
                let render = joined.client.render_tick();
                timeline
                    .entities()
                    .filter_map(|id| Some((id, timeline.pose(id, render)?)))
                    .collect()
            }
            #[cfg(not(target_arch = "wasm32"))]
            State::Idle | State::Serving(_) | State::Peers(_) => Vec::new(),
            #[cfg(target_arch = "wasm32")]
            State::Idle | State::Peers(_) => Vec::new(),
        }
    }

    /// Ends the session from the window's side, whatever it was: the connection closes and
    /// the server stops serving.
    fn end(&self) {
        *self.state.borrow_mut() = State::Idle;
    }

    /// Drops the prediction of a joined client whose step failed: it starts again from the
    /// server's next state, or the window shows the replicas meanwhile.
    fn stalled(&self) {
        if let State::Joined(joined) = &mut *self.state.borrow_mut() {
            joined.predictor = None;
        }
    }
}

impl Game {
    /// Whether the window hosts a network session (native only: a page serves none).
    pub(super) fn serving(&self) -> bool {
        self.net.serving()
    }

    /// Whether the window is a peer of a session of peers at a relay.
    pub(super) fn peering(&self) -> bool {
        self.net.peering()
    }

    /// Whether this peer is behind the present of the others (it joined late, or its window
    /// was closed a moment) and catches up first: it gives no input meanwhile, and steps
    /// more than one tick a frame.
    pub(super) fn peer_catches_up(&self) -> bool {
        self.peering()
            && self
                .session()
                .rollback()
                .is_some_and(|rollback| !rollback.plays_now())
    }

    /// The start of a frame of a window that is a peer at a relay: the link's clock goes a
    /// frame forward, the relay is read (the handshake goes on, a late join's records are
    /// replayed, the peers' packets come in) and what it said is told. `false` when nothing
    /// steps this frame: before the relay says start, or once the session ended (then
    /// `net.leave` ran and the reason was told).
    pub(super) fn peer_frame_begin(&mut self, frame_s: f64) -> bool {
        let now = self
            .net
            .peer_now
            .get()
            .saturating_add(frame_ticks(frame_s).max(1));
        self.net.peer_now.set(now);
        let events = {
            let mut state = self.net.state.borrow_mut();
            match &mut *state {
                State::Peers(peer) => {
                    let events = peer.before_tick(now, self.host.session_mut());
                    // The token of the seat's welcome is kept for the seat, and shown nowhere:
                    // it is what brings the window back.
                    if let Some(token) = peer.token() {
                        let mut held = self.net.held_seats.borrow_mut();
                        held.entry(u32::from(peer.seat()))
                            .and_modify(|kept| kept.token = token)
                            .or_insert_with(|| HeldSeat {
                                url: peer.url().to_string(),
                                token,
                            });
                    }
                    events
                }
                _ => return false,
            }
        };
        let mut ended = false;
        for event in &events {
            self.tell_peer(event.line());
            ended |= event.ends();
        }
        if ended {
            // The seat stays this window's player's: a join on it again brings them back.
            let again = {
                let state = self.net.state.borrow();
                match &*state {
                    State::Peers(peer) => peer
                        .token()
                        .is_some()
                        .then(|| (peer.seat(), peer.url().to_string())),
                    _ => None,
                }
            };
            if let Some((seat, url)) = again {
                self.tell_peer(format!(
                    "Seat {seat} is still this player's: join again on it (net.join {{url: \
                     `{url}`, seat: {seat}, peers}}; the window keeps the seat's token) to come \
                     back as a late joiner"
                ));
            }
            let _ = self.host.execute("net.leave", &json!({}));
            self.net.end();
            return false;
        }
        self.peer_runs()
    }

    /// Whether the window is a peer at a relay whose session did not start yet: it waits for
    /// the relay to say start (the others to come, or the relay's wait to end), and nothing
    /// steps.
    pub(super) fn waiting_for_relay(&self) -> bool {
        self.peering() && !self.peer_runs()
    }

    /// Makes the window play the first character its seat plays in the session of peers, when
    /// it follows one that is not its seat's: a window follows the first character by id, and
    /// in a game whose second seat plays the second character that is the other player's. A
    /// page is a peer's end too (its WebSocket, a `Transport`), so it is every target's.
    fn follow_own(&mut self) {
        let owns = |id: EntityId| {
            self.session()
                .rollback()
                .is_some_and(|rollback| rollback.owns(id))
        };
        let Some(own) = self
            .session()
            .rollback()
            .and_then(|rollback| rollback.own().first().copied())
        else {
            return;
        };
        if self.player().is_some_and(owns) {
            return;
        }
        let Some(name) = self
            .session()
            .current_world()
            .entity(own)
            .map(|entity| entity.name.clone())
        else {
            return;
        };
        self.follow = Follow::Named(name);
        self.player_stale = true;
        self.refresh_player();
    }

    /// Whether the peer's session runs: a tick a frame steps from here on.
    fn peer_runs(&self) -> bool {
        match &*self.net.state.borrow() {
            State::Peers(peer) => peer.running(),
            _ => false,
        }
    }

    /// After a step of a peer's tick `at`: its packets go to the relay for their seats, and
    /// a late joiner's records go out a chunk a frame. A connection that ended ends the
    /// session, told why.
    pub(super) fn peer_after_step(&mut self) {
        let now = self.net.peer_now.get();
        let after = {
            let mut state = self.net.state.borrow_mut();
            match &mut *state {
                State::Peers(peer) => peer.after_tick(now, self.host.session_mut()).err(),
                _ => return,
            }
        };
        if let Some(why) = after {
            self.tell_peer(format!(
                "The connection to the relay ended ({why}); the session of peers is left \
                 here, and the world goes on as it stands"
            ));
            let _ = self.host.execute("net.leave", &json!({}));
            self.net.end();
        }
    }

    /// The window's part in the network session: `"server"` when it hosts one, `"client"`
    /// when it joined one, `None` when it is in none.
    pub fn net_role(&self) -> Option<&'static str> {
        match &*self.net.state.borrow() {
            State::Idle => None,
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) => Some("server"),
            State::Peers(_) => Some("peer"),
            State::Joined(_) => Some("client"),
        }
    }

    /// The character this window's seat plays in the server's world: once the window joined
    /// and the server gave its seat one.
    pub fn joined_character(&self) -> Option<EntityId> {
        self.own
    }

    /// What a joined window's link and prediction counted, for a page (`window.__gcNet`) or
    /// a tool: `{prediction: {predicted, matched, corrected, resimulated, dropped, restarts,
    /// tick}, lead_ticks, server_tick, rtt_ms, returns}`; `returns` is how many times in a
    /// row the window returned to the seat the server let go, `Null` when it named no session
    /// to return to. `Null` in no session and in one it serves.
    pub fn link_brief(&self) -> Value {
        match &*self.net.state.borrow() {
            State::Joined(joined) => {
                let profile = joined.profile();
                let field = |path: &str| profile.pointer(path).cloned().unwrap_or(Value::Null);
                json!({
                    "prediction": field("/prediction"),
                    "lead_ticks": field("/lead_ticks"),
                    "server_tick": field("/server_tick"),
                    "rtt_ms": field("/rtt_ms"),
                    "returns": self.net.returning.borrow().as_ref()
                        .map(|back| json!(back.returns))
                        .unwrap_or(Value::Null),
                })
            }
            #[cfg(not(target_arch = "wasm32"))]
            State::Idle | State::Serving(_) | State::Peers(_) => Value::Null,
            #[cfg(target_arch = "wasm32")]
            State::Idle | State::Peers(_) => Value::Null,
        }
    }

    /// Whether a window that serves plays a character of its own meanwhile: `true` unless it
    /// serves and watches (`net.host {play: false}`), when every character is the seats'.
    pub fn net_plays(&self) -> bool {
        !self.net.watching()
    }

    /// Follows `plan` in the network session this window joined, or is joining: a seat's plan
    /// (`gamecraft_net::plan`, the page's `?plan=<url>` and the native `--plan FILE`), a list
    /// of steps an agent playing this seat does, carried out against what the client shows.
    /// While the plan runs its input is the window's (the keys are not read), and its requests
    /// go to the server as the window's own; once it is done, or when it fails, the keys are
    /// back. A window in no session keeps the plan until it joins one (a page reads its
    /// `?plan=` before it joins, once its frames run steady), and a window that serves refuses
    /// it. A plan that is not one names its step and changes nothing.
    pub fn follow_plan(&mut self, plan: &Value) -> Result<(), String> {
        // Wrong, it is refused wherever the window is, naming its step, and kept nowhere.
        Plan::from_json(plan).map_err(|e| e.to_string())?;
        *self.net.plan.borrow_mut() = Some(plan.clone());
        // A plan and a script are each other's alternative: the one kept is the one followed.
        self.script = None;
        let mut state = self.net.state.borrow_mut();
        match &mut *state {
            State::Idle => Ok(()),
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) => {
                *self.net.plan.borrow_mut() = None;
                Err(
                    "this window serves the session and sends no input to a server; a plan is \
                     followed by a window that joined one (net.leave, then net.join)"
                        .to_string(),
                )
            }
            State::Peers(_) => {
                *self.net.plan.borrow_mut() = None;
                Err(
                    "this window is a peer of a session of peers, which follows no plan; a plan \
                     is followed by a window that joined a server (net.leave, then net.join)"
                        .to_string(),
                )
            }
            State::Joined(joined) => joined.follow_plan(plan).map_err(|e| e.to_string()),
        }
    }

    /// Where the plan this window follows stands ([`Game::follow_plan`]): `Null` when it has
    /// none; else `{step, steps, done, failed, log}`, at its first step while the window is
    /// in no session yet.
    pub fn plan_state(&self) -> Value {
        match &*self.net.state.borrow() {
            State::Joined(joined) => joined
                .plan
                .as_ref()
                .map(Plan::state_json)
                .unwrap_or(Value::Null),
            // A plan kept until the window joins stands at its first step.
            State::Idle => self
                .net
                .plan
                .borrow()
                .as_ref()
                .and_then(|plan| Plan::from_json(plan).ok())
                .map(|plan| plan.state_json())
                .unwrap_or(Value::Null),
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) | State::Peers(_) => Value::Null,
            #[cfg(target_arch = "wasm32")]
            State::Peers(_) => Value::Null,
        }
    }

    /// Follows `script` as a peer of a session of peers at a relay: a list of `{tick, input}`
    /// records of the character the window plays, given before the tick (`gamecraft_net::Script`,
    /// the command line's `--script FILE`, the page's `?script=<url>`), what an agent playing
    /// this seat does. While the window has a script its input is the script's (the keys are
    /// not read) and its record is sent whatever it is, as a recording that plays; once it has
    /// no record for a tick any more, or when the session is left, the keys are back. A window
    /// in no session keeps the script until it becomes a peer (a page reads its `?script=`
    /// before it joins, once its frames run steady), a window that serves or joined a server
    /// refuses one, and a window with a plan follows no script ([`Game::follow_plan`]). A
    /// script that is not one names its record and changes nothing.
    pub fn follow_script(&mut self, script: &Value) -> Result<(), String> {
        // Wrong, it is refused wherever the window is, naming its record, and kept nowhere.
        Script::from_json(script).map_err(|e| e.to_string())?;
        let state = self.net.state.borrow();
        match &*state {
            State::Idle | State::Peers(_) => {
                *self.net.plan.borrow_mut() = None;
                self.script = Some(script.clone());
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) => Err(
                "this window serves the session and follows no script; a script is followed by \
                 a window that is a peer of a session at a relay (net.leave, then net.open or \
                 net.join)"
                    .to_string(),
            ),
            State::Joined(_) => Err(
                "this window joined a server and follows no script; a script is followed by a \
                 window that is a peer of a session at a relay (net.leave, then net.open or net.\
                 join)"
                    .to_string(),
            ),
        }
    }

    /// Steps the session of peers `tick` ticks and then holds: the window's simulation stands
    /// at the tick, its hash of the tick is read ([`Game::net_brief`]'s `peer.hash`) and its
    /// packets keep going to the relay, so the others confirm the tick (the command line's
    /// `--ticks N`, the page's `?ticks=N`). `None` holds at no tick. A window that is no peer
    /// holds nothing, and a script with a record past the tick ends there anyway: the hold is
    /// the end of a script's run. A late joiner replays past the tick without holding and
    /// holds at it once it is reached.
    pub fn hold_at(&mut self, tick: Option<u64>) {
        self.hold = tick;
    }

    /// Makes the window a peer of a session of peers at the relay `url`
    /// (`docs/design/rollback.md`, *The relay*): the page's `?relay=ws://host:port&seat=K&peers=N&
    /// name=X`. Seat 0 opens the session (`net.open {relay: url, peers, name}`), any other
    /// joins it (`net.join {url: relay, seat, peers, name}`); both give the window the
    /// character `seat` of its world to play. A world that stepped starts over from tick 0, as
    /// every peer starts the same world there (a page plays its own world while its frames
    /// become steady). The same handshake as the command line, and the same refusals, each an
    /// error saying what to change.
    pub fn join_peers(&mut self, url: &str, seat: u8, peers: u8, name: &str) -> Result<(), String> {
        let played = self.session().live().map_or(0, |sim| sim.tick());
        if played > 0 {
            if let Err(e) = self.session_mut().run("sim.stop", &json!({})) {
                return Err(format!(
                    "the world played {played} ticks and cannot start over to join the session \
                     of peers: {e}"
                ));
            }
            self.start();
            self.told.push(format!(
                "The world played {played} ticks on its own; it starts over from tick 0 to join \
                 the session of peers"
            ));
        }
        let joined = if seat == 0 {
            self.run_line(&json!({
                "id": 0,
                "method": "engine.execute",
                "params": {"command": "net.open", "params": {"relay": url, "peers": peers, "name": name}}
            }))
        } else {
            self.run_line(&json!({
                "id": 0,
                "method": "engine.execute",
                "params": {"command": "net.join", "params": {"url": url, "seat": seat, "peers": peers, "name": name}}
            }))
        };
        joined.map(|_| {
            // The seat's character is the window's player, as a server's seat gives one.
            let own = self
                .session()
                .rollback()
                .and_then(|rollback| rollback.own().first().copied());
            if own != self.own {
                self.own = own;
                self.sent = None;
                self.player_stale = true;
            }
        })
    }

    /// Where the script this window follows stands ([`Game::follow_script`]): `Null` when it
    /// has none; else `{records, given, next_tick, last_tick, done}`. A record of a tick
    /// that went by counts as given, and at the tick the window holds at the script is done:
    /// a record is given before its tick steps, and none steps there any more.
    pub fn script_state(&self) -> Value {
        self.script
            .as_ref()
            .and_then(|script| Script::from_json(script).ok())
            .map(|script| {
                let tick = self.session().live().map_or(0, |sim| sim.tick());
                let mut script = script;
                script.seek(tick);
                if self.hold.is_some_and(|held| tick >= held) {
                    script.seek(tick.saturating_add(1));
                }
                script.state_json()
            })
            .unwrap_or(Value::Null)
    }

    /// The records of the script for the tick the window's simulation is about to step: an
    /// empty list for a tick without one. `None` without a script.
    pub(super) fn script_input(&mut self) -> Option<Vec<Value>> {
        let script = self.script.as_ref()?;
        let mut script = Script::from_json(script).ok()?;
        let next = self
            .session()
            .live()
            .map_or(1, |sim| sim.tick().saturating_add(1));
        Some(script.records_for(next))
    }

    /// What the client of the network session this window joined holds of the moving entities,
    /// for a test or a tool that compares it with the server's: each entity's id, the tick its
    /// replica is of and the replica. `None` in no session, and in one it serves.
    pub fn net_held(&self) -> Option<Vec<(EntityId, u64, gamecraft_net::Replica)>> {
        match &*self.net.state.borrow() {
            State::Joined(joined) => Some(
                joined
                    .client
                    .replication()
                    .entities()
                    .map(|(id, held)| (id, held.tick, held.replica))
                    .collect(),
            ),
            #[cfg(not(target_arch = "wasm32"))]
            State::Idle | State::Serving(_) | State::Peers(_) => None,
            #[cfg(target_arch = "wasm32")]
            State::Idle | State::Peers(_) => None,
        }
    }

    /// `ws://HOST:PORT/`, the address the window's server is joined at, when it serves one.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn served_url(&self) -> Option<String> {
        self.net.url()
    }

    /// The server's answers, since the last call, to the requests this window sent when it
    /// joined one: JSON lines `{"net_reply": N, "ok": true, "result": ...}` or
    /// `{"net_reply": N, "ok": false, "error": "..."}`, `N` the number the request's own
    /// answer named ([`Game::take_notices`] tells what the server sent its seat).
    pub fn take_net_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.net_lines)
    }

    /// A frame of a window that joined a server: reads what the server sent, steps the
    /// window's own tick through the prediction of its character (its input stamped ahead
    /// for the server), and reads what the server told its seat. Returns the ticks run.
    pub(super) fn frame_joined(&mut self, frame_s: f64) -> u32 {
        self.net_read();
        if !self.net.joined() {
            // The connection ended or the server refused: the window left the session.
            return 0;
        }
        self.held_seat(frame_s);
        let ticks = self.step.advance(frame_s);
        if let State::Joined(joined) = &mut *self.net.state.borrow_mut() {
            joined.frame = frame_ticks(frame_s);
        }
        let mut ran: u32 = 0;
        for _ in 0..ticks {
            match self.joined_tick() {
                Ok(true) => ran = ran.saturating_add(1),
                Ok(false) => break,
                Err(e) => {
                    // Told once an error: it starts again from the server's next state, or
                    // the window shows the replicas meanwhile.
                    self.net.stalled();
                    let why = e.to_string();
                    let head = why.split(';').next().unwrap_or(&why);
                    self.error(format!(
                        "the prediction of this window's character stopped ({head}); it \
                         starts again from the server's next state"
                    ));
                    break;
                }
            }
        }
        self.note_shots();
        if ran == 0 {
            let ids = self.character_ids();
            let world = self.host.session().current_world();
            self.poses
                .observe(world, ids, &postures(self.host.session().live()));
        }
        self.refresh_player();
        if ran > 0 {
            self.play_heard();
        }
        self.read_net_notices();
        // The wait of the client is counted in its send, within the ticks above: a join that
        // ended there is told in the frame it ended.
        self.tell_gave_up();
        ran
    }

    /// A frame of `frame_s` seconds in which the window held a seat: a window that named a
    /// session counts how long it held it, for its returns are counted per row.
    fn held_seat(&mut self, frame_s: f64) {
        let seated =
            matches!(&*self.net.state.borrow(), State::Joined(joined) if joined.token().is_some());
        if seated && let Some(back) = self.net.returning.borrow_mut().as_mut() {
            back.held(frame_s);
        }
    }

    /// Reads what the server sent a joined window and takes its replies for the control
    /// channel. A server that refused ends the session: told why, and the window plays its
    /// own world again. A connection that ended does the same, unless the window named the
    /// session to return to ([`Game::join_returning`]): then it goes back to the seat the
    /// server let go with its token, told, at most [`MAX_RETURNS`] times in a row.
    fn net_read(&mut self) {
        let mut lines = Vec::new();
        let (pumped, ended, refused) = {
            let mut state = self.net.state.borrow_mut();
            let State::Joined(joined) = &mut *state else {
                return;
            };
            let pumped = joined.pump();
            lines.append(&mut joined.lines);
            // Read first, then taken: a page that was blocked from its hello until after the
            // server let it go reads its welcome and the close in one frame, and its token
            // is in that welcome.
            if let Some((seat, token)) = joined.token() {
                // A server's client returns to its seat by it; there is no relay address.
                self.net
                    .held_seats
                    .borrow_mut()
                    .entry(seat)
                    .or_insert(HeldSeat {
                        url: String::new(),
                        token,
                    });
            }
            // The seat's character is the window's player; without one (not seated yet, or
            // the server took it away) it is whoever the window would follow here.
            let own = joined.own();
            if own != self.own {
                self.own = own;
                self.sent = None;
                self.player_stale = true;
            }
            // A refusal is the server's word and comes first: a seat it sent away does not
            // return by itself.
            let refused = joined
                .client
                .refusal()
                .map(|why| format!("the server refused this window: {why}"));
            let ended = joined.link.ended();
            (pumped, ended, refused)
        };
        self.net_lines.extend(lines);
        if let Err(e) = pumped {
            // A packet the protocol refuses is told; the session goes on.
            self.error(format!("net: {e}"));
        }
        if let Some(why) = refused {
            self.out_of_session(&why);
        } else if let Some(why) = ended
            && !self.return_to_seat(&why)
        {
            self.out_of_session(&why);
        }
    }

    /// Tells, once, that the window's client stopped waiting for the server
    /// (`gamecraft_net::ClientState::TimedOut`): the join is over but the connection is not,
    /// so the window stays in the session and its screen says why with its Back
    /// ([`Net::joining`]) until the player leaves it.
    fn tell_gave_up(&mut self) {
        let why = {
            let mut state = self.net.state.borrow_mut();
            let State::Joined(joined) = &mut *state else {
                return;
            };
            if joined.client.state() != ClientState::TimedOut || joined.gave_up_told {
                return;
            }
            joined.gave_up_told = true;
            joined.client.timeout().map(str::to_string)
        };
        if let Some(why) = why {
            self.told.push(format!(
                "The join failed: {why}; the screen stays until Back leaves the session"
            ));
        }
    }

    /// The window is out of the network session: told `why`, and its own world plays here.
    fn out_of_session(&mut self, why: &str) {
        self.told.push(format!(
            "{why}; the window left the network session and its own world plays here again"
        ));
        self.left_session();
    }

    /// Once the connection of a window that named a session ended, told `why`: whether it
    /// went back to the seat it held, with its token. `false` when it holds no way back, was
    /// never seated, the server's word was that it stays out, or it returned once too often:
    /// then it left. A return that cannot be made is told, and the window left.
    fn return_to_seat(&mut self, why: &str) -> bool {
        let (url, opening, seat, returns) = {
            let mut back = self.net.returning.borrow_mut();
            let Some(back) = back.as_mut() else {
                return false;
            };
            // The seat it held last: a window holds one at a time.
            let Some(seat) = self.net.held_seats.borrow().keys().next_back().copied() else {
                return false;
            };
            if !back.after(why) {
                return false;
            }
            back.returns = back.returns.saturating_add(1);
            back.held_s = 0.0;
            (back.url.clone(), back.opening.clone(), seat, back.returns)
        };
        // The plan it follows goes on where it was: the joined state it leaves holds it.
        let plan = match &mut *self.net.state.borrow_mut() {
            State::Joined(joined) => joined.plan.take(),
            State::Idle => None,
            #[cfg(not(target_arch = "wasm32"))]
            State::Serving(_) | State::Peers(_) => None,
            #[cfg(target_arch = "wasm32")]
            State::Peers(_) => None,
        };
        // It returns as a window that joins: its hello promises the fingerprint of the
        // document it opened with, and the client starts from it, as one that joins does.
        // The document it was left with holds the server's edits, and a client of another
        // document is refused. The window's own world is not put back: it is replaced by the
        // server's when the seat is given again.
        self.net.end();
        self.own = None;
        self.sent = None;
        self.step.reset();
        self.restart();
        match self.net.join(&url, Some(seat), &opening) {
            Ok(_) => {
                if let Some(plan) = plan
                    && let State::Joined(joined) = &mut *self.net.state.borrow_mut()
                {
                    joined.plan = Some(plan);
                    joined.client.forget_position();
                }
                self.told.push(format!(
                    "{why}; the window returns to seat {seat} ({returns} of {MAX_RETURNS})"
                ));
                true
            }
            Err(e) => {
                self.out_of_session(&format!("{why}; returning to seat {seat} failed: {e}"));
                false
            }
        }
    }

    /// One tick of a joined window: its input record for each tick the prediction steps,
    /// and that tick stepped through the prediction. `Ok(false)` when the window is joined
    /// no longer.
    fn joined_tick(&mut self) -> Result<bool, NetError> {
        self.joined_at = self.joined_at.saturating_add(1);
        let now = self.joined_at;
        self.driving_sync();
        let own = self.own;
        let input = own.and_then(|own| {
            self.player_input(own).map(|(record, raise)| {
                let session = self.host.session();
                let spec = session.spec("sim.input");
                // The weapon press in the fields the character has, as the world has it
                // (`InputRecord::params_for_carry`).
                let carry = session
                    .current_world()
                    .entity(own)
                    .map(crate::input::WeaponCarry::of)
                    .unwrap_or(crate::input::WeaponCarry::None);
                let params = record.params_for_carry(
                    own,
                    |name| spec.is_some_and(|spec| spec.param(name).is_some()),
                    carry,
                );
                let params = match params {
                    Value::Object(mut map) => {
                        map.remove("entity");
                        map
                    }
                    _ => Map::new(),
                };
                (record, raise, params)
            })
        });
        let proxies = self.net.proxies();
        let view = self.session().view_revision();
        let (answer, sent) = {
            let mut state = self.net.state.borrow_mut();
            match &mut *state {
                State::Joined(joined) => {
                    let answer = joined.step(
                        self.host.session_mut(),
                        now,
                        input.as_ref().map(|(_, _, params)| params),
                        &proxies,
                    );
                    (answer, joined.stamped.is_some())
                }
                _ => (Ok(Step::Left), false),
            }
        };
        match answer {
            Ok(Step::Ran(answer)) => {
                if let Some(answer) = &answer {
                    self.note_step(answer);
                    self.ticked();
                }
                if self.session().view_revision() != view {
                    // The document followed the server's: who the player is may have changed.
                    self.player_stale = true;
                    self.refresh_player();
                }
                // The record counts as sent once it went out: one made in a tick the
                // prediction waited through is sent with the next.
                if sent && let Some((own, (record, raise, _))) = own.zip(input) {
                    self.sent = Some((own, record));
                    if raise {
                        self.raise_asked = None;
                    }
                }
                Ok(true)
            }
            Ok(Step::Left) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// What the scenario tells a joined window: the messages the server sent its seat over
    /// the state of the window's own (predicted) world, and its objectives.
    pub(super) fn read_net_notices(&mut self) {
        // Only the messages are read of it ([`Game::read_notices`]).
        let mut state = json!({});
        let own = self.own;
        let mut messages = match &*self.net.state.borrow() {
            State::Joined(joined) => joined.client.messages_json(own),
            _ => Value::Array(Vec::new()),
        };
        // In this window's language: the server's words are in the server's, and a server
        // opened without the game's pack shows a key where a window of the project shows the
        // sentence (`crate::notices::in_own_language`).
        {
            let session = self.host.session();
            crate::notices::in_own_language(
                &mut messages,
                session.locale_catalog(),
                &session.language(),
            );
        }
        if let Some(map) = state.as_object_mut() {
            map.insert("messages".to_string(), messages);
        }
        let objectives = self.session().current_world().objectives.clone();
        let texts = self.host.session().texts();
        let lines = self
            .notices
            .update(&state, &objectives, self.player(), &texts);
        self.told.extend(lines);
        self.noticed = true;
    }

    /// The window left the network session: its character is its own again, and its world
    /// plays here from its start.
    fn left_session(&mut self) {
        self.net.end();
        self.own = None;
        self.sent = None;
        self.step.reset();
        if std::mem::take(&mut self.joined_from_the_start_menu) {
            // The player joined from the start menu, a world that waited: back there, as a
            // join the server refused leaves them (`game/menu.rs`, `menu_act`). The start
            // menu opens again by its own condition once the world waits.
            self.unstart();
            let _ = self.show_start_menu();
            self.player_stale = true;
            return;
        }
        self.restart();
    }

    /// What a control line did to the window's network session: a server starts playing for
    /// its seats, a client that joined plays at once, and one that left plays its own world
    /// again.
    /// `waited`: the world waited, nothing playing, before the command ran (`menu_act`,
    /// `Game::control`). Every way a join begins that is a command passes here, a menu's row,
    /// a control line, `Game::join`; only a return to a held seat does not ([`Self::return_to_seat`]
    /// joins straight), so it keeps what the join before it remembered.
    pub(super) fn net_command_ran(
        &mut self,
        was_serving: bool,
        was_joined: bool,
        was_peering: bool,
        waited: bool,
    ) {
        // A join made while the world waited: leaving it brings the window back to where the
        // player was, the start menu over a world that waits ([`Self::left_session`]).
        if !was_joined && self.net.joined() {
            self.joined_from_the_start_menu = waited;
        }
        if was_joined && !self.net.joined() {
            self.left_session();
            self.told.push(
                "Left the network session; the window's own world plays here again".to_string(),
            );
        }
        if was_serving && !self.serving() {
            self.told
                .push("The window serves no network session anymore".to_string());
        }
        // A peer of a session of peers left it: the world goes on as it stands, without
        // the records of the others.
        if was_peering && !self.peering() {
            self.told
                .push("Left the session of peers; the world goes on here as it stands".to_string());
        }
        if !was_peering && self.peering() {
            // A peer steps for the others, whatever menu was open: Play starts it.
            if self.menu_open() {
                self.session_mut().ui_close();
            }
            self.paused = false;
            if !self.session().is_playing() {
                self.start();
            }
            self.follow_own();
            let (seat, url) = match &*self.net.state.borrow() {
                State::Peers(peer) => (peer.seat(), peer.url().to_string()),
                _ => (0, String::new()),
            };
            self.told.push(format!(
                "This window is peer {seat} of a session of peers at {url}: the others are \
                 waited for, and from the start every peer simulates the whole world"
            ));
        }
        // Only a native window serves (`Net::can` refuses it on a page).
        #[cfg(not(target_arch = "wasm32"))]
        if !was_serving && self.serving() {
            // A server plays for its seats, whatever menu was open: Play starts it.
            if self.menu_open() {
                self.session_mut().ui_close();
            }
            self.paused = false;
            if !self.session().is_playing() {
                self.start();
            }
            if let Some(url) = self.served_url() {
                self.told.push(format!(
                    "Serving this world at {url}: a window or a page joins it with net.join, \
                     and what the host changes here the seats follow"
                ));
            }
            // The character this window plays itself is kept from the seats.
            self.serve_host_command();
        }
        if !was_joined && self.net.joined() {
            if self.menu_open() {
                self.session_mut().ui_close();
            }
            self.paused = false;
            self.joined_at = 0;
            // The game master's camera, or the character it took over, is let go: the
            // window plays its seat's character now.
            self.gm_restart();
            self.told.push(
                "Joining the session: once the server gives this window a seat, it plays the \
                 character of that seat, in the server's world"
                    .to_string(),
            );
        }
    }

    /// Before the server's step into tick `now`: the connections, the packets and what the
    /// host must know of them. A page serves no world: nothing runs there.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn serve_before_tick(&mut self, _now: u64) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn serve_before_tick(&mut self, now: u64) {
        let events = {
            let mut state = self.net.state.borrow_mut();
            match &mut *state {
                #[cfg(not(target_arch = "wasm32"))]
                State::Serving(server) => server.before_tick(now, self.host.session_mut()),
                _ => return,
            }
        };
        for event in events {
            let line = match event {
                gamecraft_net::Event::Joined { seat, role, owned } => format!(
                    "Seat {seat} joined as {} and plays {} character{}",
                    role.name(),
                    owned.len(),
                    if owned.len() == 1 { "" } else { "s" }
                ),
                gamecraft_net::Event::Request { seat, method, .. } => {
                    format!("Seat {seat} asked `{method}`")
                }
                gamecraft_net::Event::Absent { seat, .. } => {
                    format!("Seat {seat} is not heard from: its characters get no input")
                }
                gamecraft_net::Event::Gone { seat, .. } => {
                    format!("Seat {seat} is given up: its token returns to it no longer")
                }
            };
            self.told.push(line);
        }
    }

    /// After the server's step into tick `now`: what it moved goes to the seats. The
    /// simulation stepping back ends the session: its seats' states are of a run that is
    /// gone.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn serve_after_tick(&mut self, _now: u64) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn serve_after_tick(&mut self, now: u64) {
        let goes_on = {
            let mut state = self.net.state.borrow_mut();
            match &mut *state {
                #[cfg(not(target_arch = "wasm32"))]
                State::Serving(server) => server.after_tick(now, self.host.session_mut()),
                _ => return,
            }
        };
        if !goes_on {
            let _ = self.host.execute("net.leave", &json!({}));
            self.told.push(
                "The simulation stepped back (an undo, or a load of an earlier state): the \
                 network session is ended for its seats; net.host starts another"
                    .to_string(),
            );
        }
    }

    /// A command of the host changed the document a server serves: the seats follow it, and
    /// the character the window plays itself is kept from them.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn serve_host_command(&mut self) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn serve_host_command(&mut self) {
        let player = self.player().filter(|_| !self.net.watching());
        let mut state = self.net.state.borrow_mut();
        if let State::Serving(server) = &mut *state {
            server
                .net_mut()
                .set_host_characters(&player.into_iter().collect::<Vec<_>>());
            server.host_command(self.host.session());
        }
    }

    /// Ends the journal's epoch of a server the window hosts when it must ([`Epoch`]): the
    /// window keeps no epochs, so a full journal starts a new one and drops the old.
    #[cfg(target_arch = "wasm32")]
    pub(super) fn serve_epoch(&mut self, _now: u64) {}

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn serve_epoch(&mut self, now: u64) {
        let due = match &*self.net.state.borrow() {
            State::Serving(server) => server.epoch_due(self.host.session(), now),
            _ => return,
        };
        let dropped = matches!(due, Epoch::Drop);
        if dropped && self.host.session_mut().begin_epoch().is_ok() {
            self.told.push(
                "The replay journal was full: a new epoch starts and the old one is dropped \
                 (net.state counts them), so this run can no longer be replayed or recovered; \
                 `gamecraft-cli serve --net --epoch-dir` keeps its epochs"
                    .to_string(),
            );
        }
        let mut state = self.net.state.borrow_mut();
        if let State::Serving(server) = &mut *state {
            server.epoch_ended(now, dropped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Character, Component, EntityDraft};

    /// Flat land with one character.
    fn world(characters: &[&str]) -> World {
        let mut world = World::new("net", 9);
        for name in characters {
            world
                .add_entity(EntityDraft {
                    name: (*name).to_string(),
                    position: [4.0, 0.0, 4.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .expect("an entity");
        }
        world
    }

    /// The lead is two ticks, the round trip and the last frame, the round trip at least
    /// that frame, at most a hundred. A page of half a second once lost the older half of
    /// every burst with a lead of the round trip and two ticks (the browser smoke).
    #[test]
    fn the_lead_covers_the_round_trip_and_a_frame_for_margin() {
        assert_eq!(lead_for(None, 0), 2, "nothing measured yet");
        assert_eq!(
            lead_for(Some(5), 1),
            8,
            "sixty frames a second on a link of five"
        );
        // A page of thirty ticks whose echo once measured nothing: the frame is the least.
        assert_eq!(lead_for(Some(0), 30), 62);
        assert_eq!(
            lead_for(Some(30), 30),
            62,
            "its round trip is about its frame"
        );
        assert_eq!(lead_for(Some(300), 138), 100, "capped");
    }

    #[test]
    fn a_frame_s_seconds_in_ticks() {
        assert_eq!(frame_ticks(0.0), 0);
        assert_eq!(frame_ticks(f64::NAN), 0);
        assert_eq!(frame_ticks(-1.0), 0);
        assert_eq!(frame_ticks(f64::INFINITY), 0);
        assert_eq!(frame_ticks(1.0 / 60.0), 1);
        assert_eq!(frame_ticks(0.5), 30);
        // A minute at most, whatever a drag or a hidden tab took.
        assert_eq!(frame_ticks(1e300), 60 * 60);
    }

    #[test]
    fn a_changed_world_without_the_seats_character_is_not_started_over() {
        let with_both = world(&["ana", "ben"]);
        let only_ana = world(&["ana"]);
        let ben = with_both.entities().find(|e| e.name == "ben").map(|e| e.id);
        assert!(ben.is_some());
        // Unchanged, the world the runs goes on needs no look.
        assert!(settled(ben, None));
        // The world the client shows with the seat's character in it: one to start over.
        assert!(settled(ben, Some(&with_both)));
        // Without it: the server is still sending it.
        assert!(!settled(ben, Some(&only_ana)));
        // A seat that plays no character is shown any world.
        assert!(settled(None, Some(&only_ana)));
        assert!(settled(None, Some(&World::new("empty", 1))));
        // An entity that is there but no character is not the seat's.
        let mut crate_world = World::new("net", 9);
        crate_world
            .add_entity(EntityDraft {
                name: "Crate".to_string(),
                position: [4.0, 0.0, 4.0],
                ..EntityDraft::default()
            })
            .expect("an entity");
        let crate_id = crate_world.entities().next().map(|e| e.id);
        assert!(!settled(crate_id, Some(&crate_world)));
    }
}
