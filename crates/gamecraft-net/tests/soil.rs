//! Moved ground over the server's session (`docs/design/networking.md`, *As built: moved
//! ground and tools*; Spoilbank's co-op over M9): what a tool does to the soil layer reaches
//! the clients whose cells hold it, as a difference of the samples that moved, and a client's
//! ground is the server's.
//!
//! One excavator digs a bucket of sand while four clients are connected over links that lose
//! and repeat frames: the driver, a watcher five metres off, a game master that holds
//! everything, and one further off whose cells do not hold the dig. Its oracles, counted and
//! never timed:
//!
//! - the dig is the one session's: the same script on one session cuts a bucket of sand, the
//!   bucket is full at the end of the curl, and the heap lies where it let go;
//! - at every tick, every sample a client holds was the server's within a window (the soil
//!   goes out four times a second, and a lost unit is sent again), and stands in one of the
//!   cells it was told; so is the load of the bucket, which travels as it changes;
//! - at rest every client's layer is the server's, as far as its cells go, to the bit, and
//!   `query.soil` and `query.ground_height` answer the same on a client as on the server;
//! - the client whose cells do not hold the dig is sent no soil until it walks near, and one
//!   that joins after the dig holds it from its join edit alone;
//! - what the dig costs: the soil of one bucket to one client is a difference, under a bound
//!   and bytes a sample, and the machine's records are not sent again while it digs.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod digger;

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_engine::Session;
use gamecraft_net::session::record;
use gamecraft_net::{
    ClientId, ClientState, Event, Hello, Link, Loopback, NetClient, NetServer, Profile, Role,
    ServerConfig, SessionConfig, capture,
};
use gamecraft_project::cells::Cell;
use gamecraft_project::streaming::StreamingSettings;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, SoilLayer, SoilSample, World};
use serde_json::{Map, Value, json};

use digger::{DIG_FROM, END_TICKS, START};

const FINGERPRINT: u64 = 0x5011_5011_0000_0005;
const ENGINE: &str = "test-engine";
/// The cells' side, and the streamer's radius and band round a view (16 m is the least
/// radius the settings take). The dig lies in the cells (0, 0) and (0, -1): a sample at
/// negative z is in row -1.
const CELL_M: f64 = 16.0;
const RADIUS_M: f64 = 16.0;
const BAND_M: f64 = 4.0;
/// The relevancy of the replication: within the radius, and within radius and band, so the
/// whole machine is relevant to the watcher.
const ENTER_M: f64 = 10.0;
const LEAVE_M: f64 = 12.0;
/// How far ahead of its frame the driver's client stamps the script's records: a lost
/// packet is sent again after 12 ticks, and a frame takes 3 to 5. The record of the script's
/// frame `at` is given at `START + at + 1` and stamped for `LEAD` ticks further, as one
/// session steps it at `START + at + 1` ([`digger::alone`] with no delay).
const LEAD: u64 = 20;
/// Within this many ticks a client's sample was the server's.
const WINDOW: u64 = 60;
/// The walk of the far client, toward the dig from [-24, 24], once the heap lies: the yaw
/// whose forward is (+1, 0, -1), for three seconds, to within 16 m of the dig's cells.
const WALK: std::ops::RangeInclusive<u64> = START + 1300..=START + 1480;
const WALK_YAW_DEG: f64 = 315.0;
/// The tick the last client joins, after the dig.
const JOINER_AT: u64 = START + 1520;
const END: u64 = START + END_TICKS;
/// The links: three ticks and up to two more, two frames in a hundred lost and one in a
/// hundred twice.
const PROFILE: Profile = Profile {
    latency_ticks: 3,
    jitter_ticks: 2,
    loss_per_mille: 20,
    duplicate_per_mille: 10,
};
/// What `networking.md` allows a session a second (*The budget*), bytes.
const BUDGET_BYTES_PER_S: u64 = 24_000;
/// The seconds the dig moves ground for, from the curl to the heap: eighteen.
const DIG_SECONDS: u64 = 18;
/// The most bytes one bucket's dig may take to one client, its soil and the records of the
/// bucket together: a tenth of what the budget allows a session in the time the dig takes.
/// Measured: 22 kB for 133 samples at cells of 25 cm (the trench and the ridge before the
/// bucket) and 26 records of the bucket at 430 bytes (its `load`, each time it changed).
const DIG_BYTES_MAX: u64 = BUDGET_BYTES_PER_S * DIG_SECONDS / 10;
/// The most times the machine's records go again while it digs: the bucket's, each time what
/// it holds changed at the server's cadence of fifteen ticks in eighteen seconds (measured:
/// 26).
const DIG_RECORDS_MAX: u64 = 40;
/// What one sample costs at most as it travels, in the document's own form: its position, a
/// cut and a fill to full precision and its soil (measured: 59 bytes).
const SAMPLE_BYTES_MAX: u64 = 80;
/// The most bytes one edit's soil may take to one client: a quarter of what the budget
/// allows a second, in one message.
const EDIT_BYTES_MAX: u64 = BUDGET_BYTES_PER_S / 4;

fn settings() -> StreamingSettings {
    StreamingSettings {
        radius_m: RADIUS_M,
        band_m: BAND_M,
        cell_m: CELL_M,
        ..StreamingSettings::default()
    }
}

fn replication() -> ServerConfig {
    ServerConfig {
        enter_m: ENTER_M,
        leave_m: LEAVE_M,
        ..ServerConfig::default()
    }
}

fn hello(name: &str, role: Role) -> Hello {
    Hello {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_owned(),
        target: "native".to_owned(),
        name: name.to_owned(),
        role,
        token: 0,
    }
}

fn session_config() -> SessionConfig {
    SessionConfig {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_owned(),
        open_game_master: true,
        ..SessionConfig::default()
    }
}

/// A client with its two links.
struct Peer {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
}

/// The server's host: the engine's session and the network session.
struct Host {
    session: Session,
    net: NetServer,
    /// The seats, by id: the role and the entities each plays.
    joined: BTreeMap<u32, (Role, Vec<EntityId>)>,
    /// The digging machine, in a world that has one.
    machine: Option<digger::Machine>,
}

impl Host {
    fn new(world: &World) -> Host {
        let mut session = Session::new(world.clone());
        session.run("sim.start", &json!({})).unwrap();
        let machine = digger::machine(&session).ok();
        let net = NetServer::new(session_config(), replication(), session.document())
            .unwrap()
            .with_residency(settings())
            .unwrap();
        Host {
            session,
            net,
            joined: BTreeMap::new(),
            machine,
        }
    }

    /// Runs what the clients asked, then the inputs of tick `now`.
    fn handle(&mut self, now: u64) {
        for event in self.net.run_requests(now, &mut self.session) {
            match event {
                Event::Joined { seat, role, owned } => {
                    self.joined.insert(seat, (role, owned));
                }
                Event::Absent { seat, .. } | Event::Gone { seat, .. } => {
                    panic!("seat {seat} left at tick {now}: no client dropped")
                }
                Event::Request { .. } => unreachable!("run_requests runs the requests"),
            }
        }
        for (seat, entity, input) in self.net.take_inputs(now) {
            let mut params = input.clone();
            params.insert("entity".to_owned(), json!(entity.0));
            self.session
                .run("sim.input", &Value::Object(params))
                .unwrap();
            assert!(self.joined[&seat].1.contains(&entity));
        }
    }

    /// The part of `net.state` of the seat that plays `entity`; `None` until it joined.
    fn seat_state(&self, now: u64, entity: EntityId) -> Option<Value> {
        let seat = self
            .joined
            .iter()
            .find(|(_, (_, owned))| owned.contains(&entity))
            .map(|(seat, _)| *seat)?;
        let state = self.net.state_json(now);
        state["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["seat"] == json!(seat))
            .cloned()
    }
}

/// The server, its clients and what the server's layer and the bucket held at every tick.
struct Lab {
    host: Host,
    peers: Vec<Peer>,
    /// `layers[t]`: the server's soil layer after tick `t`.
    layers: Vec<Option<SoilLayer>>,
    /// `loads[t]`: what the bucket held after tick `t`.
    loads: Vec<f64>,
    next_conn: u32,
}

impl Lab {
    fn new(world: &World) -> Lab {
        Lab {
            host: Host::new(world),
            peers: Vec::new(),
            // Tick 0: before any was stepped.
            layers: vec![None],
            loads: vec![0.0],
            next_conn: 1,
        }
    }

    /// Connects a client; its index among the peers.
    fn connect(&mut self, world: &World, name: &str, role: Role) -> usize {
        let conn = self.next_conn;
        self.next_conn += 1;
        self.host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        let seed = u64::from(conn) * 7919;
        self.peers.push(Peer {
            conn: ClientId(conn),
            client,
            down: Loopback::new(PROFILE, seed),
            up: Loopback::new(PROFILE, seed + 100),
        });
        self.peers.len() - 1
    }

    fn seated(&self, index: usize) -> bool {
        self.peers[index].client.state() == ClientState::Seated
    }

    /// The cells the client was told, with their side.
    fn cells(&self, index: usize) -> Option<(BTreeSet<Cell>, f64)> {
        let resident = self.peers[index].client.resident()?;
        Some((resident.cells.iter().copied().collect(), resident.cell_m))
    }

    /// The input the client `index` gives at its frame `now`, without the entity, and the
    /// tick it is for, `LEAD` ahead (a frame takes 3 to 5 ticks over these links): the driver
    /// gives the script's records so that each is stepped where one session steps it; the
    /// far client walks toward the dig.
    fn drive(&self, index: usize, now: u64) -> Option<(u64, Map<String, Value>)> {
        let machine = self.host.machine.as_ref()?;
        let entity = self.peers[index]
            .client
            .welcome()
            .and_then(|welcome| welcome.owned.first().copied())?;
        if entity == machine.driver {
            let tick = now + LEAD;
            let at = tick.checked_sub(START + 1)?;
            let actions = digger::record_at(at)?;
            return Some((tick, actions.as_object().cloned()?));
        }
        if entity == machine.late && WALK.contains(&now) {
            let mut input = Map::new();
            input.insert("forward".to_owned(), json!(1.0));
            input.insert("run".to_owned(), json!(true));
            input.insert("yaw_deg".to_owned(), json!(WALK_YAW_DEG));
            return Some((now + LEAD, input));
        }
        None
    }

    /// One tick of the host's loop, as `Serving` runs it.
    fn tick(&mut self, now: u64) {
        self.tick_with(now, None);
    }

    /// One tick of the host's loop, giving the simulation `host_input` first: what the host
    /// itself drives, as a game master's script would.
    fn tick_with(&mut self, now: u64, host_input: Option<Value>) {
        if let Some(input) = host_input {
            self.host
                .session
                .run("sim.input", &input)
                .unwrap_or_else(|e| panic!("the host's input at tick {now}: {e}"));
        }
        for peer in self.peers.iter_mut() {
            while let Some(frame) = peer.up.receive(now) {
                self.host
                    .net
                    .receive(now, peer.conn, &frame, self.host.session.current_world())
                    .unwrap();
            }
        }
        self.host.handle(now);
        self.host
            .session
            .run("sim.step", &json!({"ticks": 1}))
            .unwrap();
        assert_eq!(self.host.session.live().map(|sim| sim.tick()), Some(now));
        self.host.net.compensate(now, &mut self.host.session);
        self.host.net.note_shots(now, &self.host.session);
        self.host.net.note_messages(now, &self.host.session);
        let load = self
            .host
            .machine
            .and_then(|machine| self.host.session.live().unwrap().tool(machine.bucket))
            .map_or(0.0, |read| read.load_m3);
        self.loads.push(load);
        self.layers
            .push(self.host.session.current_world().soil.clone());
        let sim = self.host.session.live().unwrap();
        self.host.net.note_owners(now, sim);
        let replicas = capture(sim);
        let frames = self
            .host
            .net
            .send(now, self.host.session.current_world(), &replicas);
        for (conn, frame) in frames {
            let Some(peer) = self.peers.iter_mut().find(|peer| peer.conn == conn) else {
                continue;
            };
            peer.down.send(now, frame).unwrap();
        }
        let drives: Vec<Option<(u64, Map<String, Value>)>> = (0..self.peers.len())
            .map(|index| self.drive(index, now))
            .collect();
        for (index, peer) in self.peers.iter_mut().enumerate() {
            while let Some(frame) = peer.down.receive(now) {
                peer.client.receive(&frame).unwrap();
            }
            let seated = peer.client.state() == ClientState::Seated;
            let stamped = drives[index]
                .as_ref()
                .filter(|_| seated)
                .map(|(tick, input)| (*tick, input));
            for frame in peer.client.send(now, stamped).unwrap() {
                peer.up.send(now, frame).unwrap();
            }
        }
    }
}

/// The samples of the layer `world` holds that stand in `cells`: all of them when `None`.
fn held(world: &World, cells: Option<&BTreeSet<Cell>>) -> Vec<SoilSample> {
    world
        .soil
        .iter()
        .flat_map(|layer| layer.iter())
        .filter(|sample| {
            cells.is_none_or(|cells| {
                world
                    .soil_sample_at(sample.at)
                    .is_some_and(|[x, z]| cells.contains(&Cell::of(x, z, CELL_M)))
            })
        })
        .cloned()
        .collect()
}

/// The cells of the client `index` of the lab.
fn cells_of(lab: &Lab, index: usize) -> Option<BTreeSet<Cell>> {
    lab.cells(index).map(|(cells, _)| cells)
}

/// Whether every sample the client holds was the server's within [`WINDOW`] ticks and stands
/// in one of the cells it was told, and whether what it was told the bucket carries was too.
fn within_window(
    lab: &Lab,
    index: usize,
    now: u64,
    bucket: Option<EntityId>,
) -> Result<(), String> {
    let peer = &lab.peers[index];
    let client = &peer.client;
    let cells = cells_of(lab, index);
    let from = now.saturating_sub(WINDOW) as usize;
    let till = now as usize;
    for sample in client.world().soil.iter().flat_map(|layer| layer.iter()) {
        if let Some(cells) = &cells {
            let Some([x, z]) = client.world().soil_sample_at(sample.at) else {
                return Err(format!("sample {:?} is not of the terrain", sample.at));
            };
            if !cells.contains(&Cell::of(x, z, CELL_M)) {
                return Err(format!(
                    "sample {:?} at tick {now} stands outside the client's cells {cells:?}",
                    sample.at
                ));
            }
        }
        let seen = lab.layers[from..=till]
            .iter()
            .flatten()
            .any(|layer| layer.get(sample.at) == Some(sample));
        if !seen {
            return Err(format!(
                "sample {sample:?} at tick {now} was not the server's within {WINDOW} ticks"
            ));
        }
    }
    // What the bucket holds travels in its record, as its `load` component.
    if let Some(load) = bucket.and_then(|bucket| load_of(client.world(), bucket))
        && !lab.loads[from..=till].contains(&load)
    {
        return Err(format!(
            "the bucket holds {load} m³ at tick {now} on the client, which the server's did \
             not within {WINDOW} ticks"
        ));
    }
    Ok(())
}

/// What the bucket holds on a world: its record's `load`; `None` where it holds nothing or
/// the world does not hold the bucket.
fn load_of(world: &World, bucket: EntityId) -> Option<f64> {
    world.entity(bucket)?.load().map(|load| load.volume_m3)
}

/// The readings of the ground at the five points of the trench and the heap, on a session
/// over `world`.
fn readings(world: &World, heap: [f64; 2]) -> Result<Vec<Value>, String> {
    let mut session = Session::new(world.clone());
    let mut out = Vec::new();
    for (x, z) in [
        (4.6, 0.0),
        (4.2, 0.25),
        (5.0, -0.25),
        (4.4, 0.5),
        (3.8, -0.5),
        (heap[0], heap[1]),
    ] {
        out.push(digger::soil_at(&mut session, x, z)?);
        let ground = session
            .run("query.ground_height", &json!({"x": x, "z": z}))
            .map_err(|e| format!("query.ground_height at [{x}, {z}]: {e}"))?;
        out.push(ground);
    }
    Ok(out)
}

/// Where the heap lies, by the server's layer: the sample with the most loose soil on it.
fn heap_at(world: &World) -> Result<[f64; 2], String> {
    world
        .soil
        .iter()
        .flat_map(|layer| layer.iter())
        .max_by(|a, b| a.fill_m.total_cmp(&b.fill_m))
        .and_then(|sample| world.soil_sample_at(sample.at))
        .ok_or_else(|| "no sample of the layer has loose soil".to_owned())
}

/// One number of a reading.
fn number(value: &Value, field: &str) -> f64 {
    value
        .get(field)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("no number `{field}` in {value}"))
}

#[test]
fn the_digger_digs_a_bucket_of_sand_through_its_driver_s_actions() {
    let world = digger::world().unwrap();
    let machine = digger::machine(&Session::new(world.clone())).unwrap();
    // The bucket is full when the curl ends.
    let mut curled = digger::alone(&world, 0, START + 600).unwrap();
    let read = digger::tool(&mut curled, machine.bucket).unwrap();
    let load = number(&read, "load_m3");
    assert!(
        load >= digger::BUCKET_CAPACITY_M3 - 1e-9,
        "the bucket holds {load} m³ after the curl: {read}"
    );
    // At the end the layer lost what it carried and a heap lies where it let go.
    let mut end = digger::alone(&world, 0, END).unwrap();
    let inspect = end.run("soil.inspect", &json!({})).unwrap();
    let (cut, fill) = (number(&inspect, "cut_m3"), number(&inspect, "fill_m3"));
    assert!(
        cut >= digger::BUCKET_CAPACITY_M3 && fill >= digger::BUCKET_CAPACITY_M3 - 1e-6,
        "the layer lost {cut} m³ and gained {fill}: {inspect}"
    );
    let read = digger::tool(&mut end, machine.bucket).unwrap();
    let load = number(&read, "load_m3");
    assert_eq!(load, 0.0, "the bucket still holds soil: {read}");
    let under = digger::soil_at(&mut end, 4.6, 0.0).unwrap();
    assert!(
        number(&under, "cut_m") >= 0.2,
        "no trench under the bucket's way: {under}"
    );
    let heap = heap_at(end.current_world()).unwrap();
    let on_heap = digger::soil_at(&mut end, heap[0], heap[1]).unwrap();
    assert!(
        number(&on_heap, "fill_m") >= 0.05,
        "no heap where the bucket let go: {on_heap}"
    );
    // What the dig did at the end of each stage, for whoever reads the run.
    for checkpoint in [150, 330, 600, 810, 1200, 1570] {
        let mut at = digger::alone(&world, 0, START + checkpoint).unwrap();
        let inspect = at.run("soil.inspect", &json!({})).unwrap();
        let read = digger::tool(&mut at, machine.bucket).unwrap();
        let mut joints = Vec::new();
        for part in [machine.stick, machine.boom, machine.bucket] {
            let read = at.run("joint.inspect", &json!({"entity": part})).unwrap();
            joints.push(format!("{:.1}", number(&read["actuator"], "position_deg")));
        }
        eprintln!(
            "soil: at the script's frame {checkpoint}: the stick, boom and bucket at [{}] \
             degrees; the bucket {:.2} m³ laden and {:.2} m deep, stalled {}; the layer {:.2} \
             cut, {:.2} set down, {} samples",
            joints.join(", "),
            number(&read, "load_m3"),
            number(&read, "depth_m"),
            read["stalled"],
            number(&inspect, "cut_m3"),
            number(&inspect, "fill_m3"),
            inspect["samples"],
        );
    }
    // The arm ended where the script meant it: the stick in, the boom lifted, the bucket open.
    for (part, least) in [
        (machine.stick, 45.0),
        (machine.boom, 20.0),
        (machine.bucket, 60.0),
    ] {
        let read = end.run("joint.inspect", &json!({"entity": part})).unwrap();
        let position = number(&read["actuator"], "position_deg");
        assert!(
            position >= least,
            "{part:?} ended at {position} degrees, under {least}: {read}"
        );
    }
    eprintln!(
        "soil: one session cut {cut} m³, set down {fill} m³ in {} samples; the heap at \
         [{:.2}, {:.2}]",
        inspect["samples"].as_u64().unwrap_or(0),
        heap[0],
        heap[1]
    );
}

#[test]
fn a_client_s_ground_is_the_server_s_and_the_dig_reaches_the_cells_that_hold_it() {
    let world = digger::world().unwrap();
    let mut lab = Lab::new(&world);
    let driver = lab.connect(&world, "driver", Role::Player);
    let watcher = lab.connect(&world, "watcher", Role::Player);
    let gil = lab.connect(&world, "gil", Role::GameMaster);
    let late = lab.connect(&world, "late", Role::Player);
    let machine = lab.host.machine.unwrap();
    let bucket = machine.bucket;
    let dig_from = START + DIG_FROM;
    let mut before_dig = None;
    // What was said of the far client's soil before it walks, read at that tick.
    let mut far_before_walk = None;
    let mut heaviest: f64 = 0.0;
    let mut joiner = None;
    // The most the watcher's soil bytes grew between two ticks: one edit's soil.
    let mut largest_edit = 0u64;
    let mut soil_bytes_seen = 0u64;
    for now in 1..=END {
        if now == JOINER_AT {
            joiner = Some(lab.connect(&world, "joiner", Role::Player));
        }
        lab.tick(now);
        if now == dig_from {
            before_dig = Some(
                lab.host
                    .seat_state(now, machine.watcher)
                    .expect("the watcher joined"),
            );
        }
        if now == *WALK.start() - 10 {
            far_before_walk = Some(
                lab.host
                    .seat_state(now, machine.late)
                    .expect("the far client joined"),
            );
        }
        for index in 0..lab.peers.len() {
            if lab.seated(index) {
                within_window(&lab, index, now, Some(bucket)).unwrap();
            }
        }
        if let Some(load) = load_of(lab.peers[watcher].client.world(), bucket) {
            heaviest = heaviest.max(load);
        }
        let bytes = lab
            .host
            .seat_state(now, machine.watcher)
            .and_then(|told| told["document"]["soil_bytes"].as_u64())
            .unwrap_or(0);
        largest_edit = largest_edit.max(bytes.saturating_sub(soil_bytes_seen));
        soil_bytes_seen = bytes;
    }
    let joiner = joiner.expect("the joiner connected");
    assert!(driver == 0 && watcher == 1 && gil == 2 && late == 3 && joiner == 4);
    // Each plays the character it was connected for.
    for (index, entity) in [
        (driver, machine.driver),
        (watcher, machine.watcher),
        (late, machine.late),
        (joiner, machine.joiner),
    ] {
        let owned = lab.peers[index]
            .client
            .welcome()
            .map_or(&[][..], |welcome| welcome.owned.as_slice());
        assert!(owned.contains(&entity), "client {index} plays {owned:?}");
    }
    assert!(
        lab.peers[gil]
            .client
            .welcome()
            .is_some_and(|welcome| welcome.owned.is_empty())
    );

    // The server dug, and the watcher was told the bucket fill and empty.
    let inspect = lab.host.session.run("soil.inspect", &json!({})).unwrap();
    let server = lab.host.session.current_world();
    assert!(
        number(&inspect, "cut_m3") >= digger::BUCKET_CAPACITY_M3,
        "the server did not dig: {inspect}"
    );
    assert!(
        heaviest >= digger::BUCKET_CAPACITY_M3 - 1e-9,
        "the watcher never saw a full bucket: {heaviest}"
    );

    // At rest every client's layer is the server's as far as its cells go, and the ground
    // answers the same on a client as on the server.
    let heap = heap_at(server).unwrap();
    let server_readings = readings(server, heap).unwrap();
    for index in [driver, watcher, gil, late, joiner] {
        let peer = &lab.peers[index];
        let cells = cells_of(&lab, index);
        let held_client: Vec<SoilSample> = peer
            .client
            .world()
            .soil
            .iter()
            .flat_map(|layer| layer.iter())
            .cloned()
            .collect();
        assert_eq!(
            held_client,
            held(server, cells.as_ref()),
            "{}: the layer held is not the server's within its cells {:?}",
            peer.client.state_json()["seat"],
            cells
        );
        assert!(
            !held_client.is_empty(),
            "client {index} holds no soil: its cells are {cells:?}"
        );
        let client_readings = readings(&peer.client.shown_world(), heap).unwrap();
        assert_eq!(
            client_readings, server_readings,
            "client {index}: the ground answers otherwise than the server's"
        );
        assert!(
            load_of(peer.client.world(), bucket).is_none(),
            "client {index}: the bucket still carries soil"
        );
    }
    // The driver and the watcher are shown the machine: they hold the bucket's record, as
    // the server's.
    for index in [driver, watcher] {
        assert_eq!(
            record(
                lab.peers[index]
                    .client
                    .world()
                    .entity(bucket)
                    .expect("the bucket's record")
            ),
            record(server.entity(bucket).unwrap()),
            "client {index}: the bucket's record is not the server's"
        );
    }
    let late_held = lab.peers[late].client.world().soil.as_ref().unwrap();
    assert!(
        late_held.iter().any(|sample| sample.at[0] > 0),
        "the late client does not hold the dig after walking near: {} samples",
        late_held.len()
    );

    // The client whose cells did not hold the dig was sent no soil before it walked near.
    let far = far_before_walk.expect("read before the walk");
    let far_document = &far["document"];
    assert_eq!(
        far_document["soil_edits"],
        json!(0),
        "the far client was sent soil before it came near: {far_document}"
    );
    // One that joins after the dig holds it from its join edit alone.
    let joiner_state = lab
        .host
        .seat_state(END, machine.joiner)
        .expect("the joiner joined");
    let joiner_document = &joiner_state["document"];
    assert!(
        joiner_document["soil_edits"].as_u64().unwrap_or(0) >= 1,
        "the joiner was sent no soil: {joiner_document}"
    );

    // What the dig cost the watcher: a difference, under the bound, and so much a sample.
    let after = lab
        .host
        .seat_state(END, machine.watcher)
        .expect("the watcher joined");
    let before_dig = before_dig.expect("read at the dig's start");
    let soil_bytes = after["document"]["soil_bytes"].as_u64().unwrap()
        - before_dig["document"]["soil_bytes"].as_u64().unwrap();
    let samples = after["document"]["soil_samples_sent"].as_u64().unwrap()
        - before_dig["document"]["soil_samples_sent"]
            .as_u64()
            .unwrap();
    let edits = after["document"]["soil_edits"].as_u64().unwrap()
        - before_dig["document"]["soil_edits"].as_u64().unwrap();
    let records = after["document"]["records_sent"].as_u64().unwrap()
        - before_dig["document"]["records_sent"].as_u64().unwrap();
    // The records that went again while it dug are the bucket's: its `load` component is
    // written to the entity as what it holds changes (a trace of the records of the five
    // parts shows no other changing).
    let bucket_record = serde_json::to_string(&record(server.entity(bucket).unwrap()))
        .unwrap()
        .len() as u64;
    let record_bytes = records.saturating_mul(bucket_record);
    eprintln!(
        "soil: the dig took {soil_bytes} bytes in {samples} samples over {edits} edits to the \
         watcher ({:.1} bytes a sample) and {records} records of the bucket at {bucket_record} \
         bytes, {record_bytes} bytes; the server's layer has {} samples",
        if samples > 0 {
            soil_bytes as f64 / samples as f64
        } else {
            0.0
        },
        server.soil.as_ref().map_or(0, |layer| layer.len())
    );
    assert!(samples > 0, "the watcher was sent no soil");
    assert!(
        records <= DIG_RECORDS_MAX,
        "the machine's records were sent {records} times while it dug, over {DIG_RECORDS_MAX}"
    );
    assert!(
        soil_bytes.saturating_add(record_bytes) <= DIG_BYTES_MAX,
        "the dig took {soil_bytes} bytes of soil and {record_bytes} of records to one client, \
         over {DIG_BYTES_MAX}"
    );
    assert!(
        soil_bytes <= samples.saturating_mul(SAMPLE_BYTES_MAX),
        "{soil_bytes} bytes for {samples} samples"
    );
    assert!(
        largest_edit <= EDIT_BYTES_MAX,
        "one edit's soil took {largest_edit} bytes to one client, over {EDIT_BYTES_MAX}"
    );
    eprintln!("soil: the largest edit's soil took {largest_edit} bytes to the watcher");
    assert_eq!(
        digger::script().len(),
        12,
        "the script changed: see the bounds above"
    );
}

/// The seed of the haul road.
const ROAD_SEED: u64 = 0x434f_4d50_4143_5431;
/// Where the heap's centre is read, on the car's track: the heap lies from 6 m south of
/// the car to 86 m north ([`haul_road`]).
const TRACK: [f64; 2] = [0.0, -46.0];
/// The tick the host gives the car its throttle: after the clients sat down.
const ROAD_START: u64 = 60;
/// The ticks the car is given to cross the heap and a little beyond: thirty seconds.
const ROAD_TICKS: u64 = 1800;
/// The seconds the pass takes at most: what the bound below allows for.
const ROAD_SECONDS: u64 = 30;
/// The most bytes the compaction of one pass may take to one client: a tenth of what the
/// budget allows a session in the time the pass takes.
const ROAD_BYTES_MAX: u64 = BUDGET_BYTES_PER_S * ROAD_SECONDS / 10;

/// The haul road of the compaction scene of `gamecraft-wasmcheck` (`vehicle-compaction`): a
/// metre of loose earth tipped by `soil.put` over 24 x 80 m of an asphalt road, the default
/// car on tyres south of it, facing north along the heap, and two characters on foot: the
/// `Watcher`, six metres off the car's track at the heap's centre, whose cells hold it, and
/// `Far`, sixty metres east and south, whose cells hold none of it.
fn haul_road() -> Result<World, String> {
    let mut world = World::new("soil-compaction", ROAD_SEED);
    world.materials.insert(
        "asphalt".into(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(2200.0),
            wear: None,
        },
    );
    let mut session = Session::new(world);
    let mut run = |command: &str, params: Value| -> Result<Value, String> {
        session
            .run(command, &params)
            .map_err(|e| format!("{command}: {e}"))
    };
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 0, "material": "asphalt"}),
    )?;
    run(
        "soil.put",
        json!({"at": [0, -6], "box_m": [24, 80], "volume_m3": 2112, "soil": "earth"}),
    )?;
    let tyre = |x: f64, z: f64, field: &str| json!({"position": [x, 0.0, z], "radius_m": 0.35, "tyre_pressure_kpa": 220, field: true});
    run(
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            {"type": "vehicle", "brake_force_n": 10000, "wheels": [
                tyre(-0.8, -1.3, "steer"), tyre(0.8, -1.3, "steer"),
                tyre(-0.8, 1.3, "drive"), tyre(0.8, 1.3, "drive")
            ]}
        ]}),
    )?;
    let mut world = session.document().clone();
    for (name, at) in [
        ("Watcher", [6.0, 0.0, TRACK[1]]),
        ("Far", [60.0, 0.0, 60.0]),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .map_err(|e| format!("{name}: {e}"))?;
    }
    world
        .validate()
        .map_err(|e| format!("the haul road is not valid: {e}"))?;
    Ok(world)
}

#[test]
fn a_wheel_s_compaction_of_the_heap_is_written_and_reaches_the_cells_that_hold_it() {
    let world = haul_road().unwrap();
    let car = world.find("Car").unwrap();
    let watcher_id = world.find("Watcher").unwrap();
    let far_id = world.find("Far").unwrap();
    let mut lab = Lab::new(&world);
    let watcher = lab.connect(&world, "watcher", Role::Player);
    let far = lab.connect(&world, "far", Role::Player);
    assert!(watcher == 0 && far == 1);
    let mut largest_edit = 0u64;
    let mut soil_bytes_seen = 0u64;
    let mut crossed_at = None;
    for now in 1..=ROAD_START + ROAD_TICKS {
        let input = (now == ROAD_START).then(|| json!({"entity": car.0, "throttle": 1.0}));
        lab.tick_with(now, input);
        if lab.seated(watcher) {
            within_window(&lab, watcher, now, None).unwrap();
        }
        let bytes = lab
            .host
            .seat_state(now, watcher_id)
            .and_then(|told| told["document"]["soil_bytes"].as_u64())
            .unwrap_or(0);
        largest_edit = largest_edit.max(bytes.saturating_sub(soil_bytes_seen));
        soil_bytes_seen = bytes;
        // The far client's cells hold none of the heap: it is sent no soil at all.
        if let Some(told) = lab.host.seat_state(now, far_id) {
            assert_eq!(
                told["document"]["soil_samples_sent"], 0,
                "the far client was sent soil at tick {now}: {told}"
            );
        }
        let car_at = lab
            .host
            .session
            .live()
            .and_then(|sim| sim.world().entity(car))
            .map(|entity| entity.position);
        // Past the heap and the last write flushed (a write every thirty ticks, an edit
        // every fifteen): the car has crossed.
        if car_at.is_some_and(|at| at[2] <= -100.0) {
            crossed_at = Some(now);
            break;
        }
    }
    let crossed_at = crossed_at.expect("the car did not cross the heap");
    for now in crossed_at + 1..=crossed_at + 90 {
        lab.tick(now);
        if lab.seated(watcher) {
            within_window(&lab, watcher, now, None).unwrap();
        }
    }

    // The server wrote the compaction: the track at the heap's centre lies packed.
    let server = lab.host.session.current_world();
    let server_at = |x: f64, z: f64| -> Value {
        let mut session = Session::new(server.clone());
        session.run("query.soil", &json!({"x": x, "z": z})).unwrap()
    };
    let track = server_at(TRACK[0], TRACK[1]);
    let compacted = number(&track, "compacted_m");
    assert!(
        compacted >= 0.01,
        "the server wrote no compaction at the track: {track}"
    );
    let written = server
        .soil
        .iter()
        .flat_map(|layer| layer.iter())
        .filter(|sample| sample.packed_m > 0.0)
        .count();
    assert!(written >= 6, "{written} samples are packed");

    // The watcher holds the server's layer as far as its cells go, to the bit, and the
    // ground answers the same on the client as on the server: the soil and its height at
    // the track and four points of the rut round it.
    let peer = &lab.peers[watcher];
    let cells = cells_of(&lab, watcher);
    let held_client: Vec<SoilSample> = peer
        .client
        .world()
        .soil
        .iter()
        .flat_map(|layer| layer.iter())
        .cloned()
        .collect();
    assert_eq!(
        held_client,
        held(server, cells.as_ref()),
        "the watcher's layer is not the server's within its cells {cells:?}"
    );
    assert!(
        held_client.iter().any(|sample| sample.packed_m > 0.0),
        "the watcher holds no packed sample"
    );
    let readings = |world: &World| -> Vec<Value> {
        let mut session = Session::new(world.clone());
        let mut out = Vec::new();
        for (x, z) in [
            (TRACK[0], TRACK[1]),
            (0.5, TRACK[1]),
            (-0.5, TRACK[1] - 2.0),
            (0.8, TRACK[1] + 2.0),
            (-0.8, TRACK[1] + 4.0),
        ] {
            out.push(session.run("query.soil", &json!({"x": x, "z": z})).unwrap());
            out.push(
                session
                    .run("query.ground_height", &json!({"x": x, "z": z}))
                    .unwrap(),
            );
        }
        out
    };
    assert_eq!(
        readings(&peer.client.shown_world()),
        readings(server),
        "the ground answers otherwise on the watcher than on the server"
    );
    // The far client holds no soil, as its cells hold none.
    assert!(lab.peers[far].client.world().soil.is_none());
    let told = lab.host.seat_state(crossed_at + 90, watcher_id).unwrap();
    let soil_bytes = told["document"]["soil_bytes"].as_u64().unwrap();
    let samples = told["document"]["soil_samples_sent"].as_u64().unwrap();
    let edits = told["document"]["soil_edits"].as_u64().unwrap();
    eprintln!(
        "soil: the pass took {soil_bytes} bytes in {samples} samples over {edits} edits to \
         the watcher, its largest edit {largest_edit} bytes; the server packed {written} \
         samples, the track {compacted:.3} m; the car crossed at tick {crossed_at}"
    );
    assert!(
        soil_bytes.saturating_sub(largest_edit) <= ROAD_BYTES_MAX,
        "the pass took {soil_bytes} bytes of soil to one client, over {ROAD_BYTES_MAX}"
    );
    assert!(
        largest_edit <= EDIT_BYTES_MAX,
        "one edit's soil took {largest_edit} bytes to one client, over {EDIT_BYTES_MAX}"
    );
}
