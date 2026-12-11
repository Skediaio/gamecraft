//! A client's resident set (`docs/design/streaming.md`, *A client's resident set*; step 2 of
//! M3) over the loopback: a player's document is a view of the cells round its character, by
//! the streamer's rule, and what the server sends it follows that rule and the replication's
//! relevancy together.
//!
//! Its oracles, counted and never timed: round a view that walks, the cells the client is
//! told and the records it holds equal what the rule says at every tick (cells within the
//! radius come in, those beyond radius and band go, nothing between flaps), and in closed
//! form: 49 cells and 49 records at the join, 56 from the first column that falls behind on,
//! as many records as cells at every tick; every moving entity the client is shown stands in
//! a cell its document holds, and its record equals the server's; a game master that plays
//! nothing holds everything, and an edit is cut to a player's cells; a seat that looked at
//! nothing makes its document a view when it is first given a character; a cell with more
//! entities than one message holds arrives in several; relevancy and residency that
//! disagree are refused.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_engine::Session;
use gamecraft_net::session::{moving, record};
use gamecraft_net::{
    ClientId, ClientState, Event, Hello, Link, Loopback, NetClient, NetError, NetServer, Profile,
    Role, ServerConfig, SessionConfig, capture,
};
use gamecraft_project::cells::Cell;
use gamecraft_project::streaming::StreamingSettings;
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};
use serde_json::{Map, Value, json};

const FINGERPRINT: u64 = 0x005e_ed0f_9a3e;
const ENGINE: &str = "test-engine";
/// The cells' side, and the streamer's radius and band round a view.
const CELL_M: f64 = 16.0;
const RADIUS_M: f64 = 48.0;
const BAND_M: f64 = 16.0;
/// The relevancy of the replication: within the radius, and within radius and band.
const ENTER_M: f64 = 40.0;
const LEAVE_M: f64 = 50.0;
/// Where the player's character starts: the middle of the cell (0, 0), so that the cells
/// round it are columns and rows -3 to 3: 7 by 7, 49.
const START: [f64; 3] = [8.5, 0.0, 8.5];
/// The posts: one a cell, over these columns and rows. The walk stays far from their edges.
const COLUMNS: std::ops::RangeInclusive<i32> = -12..=30;
const ROWS: std::ops::RangeInclusive<i32> = -12..=12;
/// The tick the walk and the stretch in which all arrives end at: 35 seconds of running.
const SETTLED: u64 = 2_130;

/// The cells the posts stand in, column by column.
fn grid() -> Vec<Cell> {
    COLUMNS
        .clone()
        .flat_map(|x| ROWS.clone().map(move |z| Cell { x, z }))
        .collect()
}

/// Where the post of cell `(x, z)` stands: a little off the cell's corner.
fn post_at(x: i32, z: i32) -> [f64; 3] {
    [
        f64::from(x) * CELL_M + 4.0,
        0.0,
        f64::from(z) * CELL_M + 4.0,
    ]
}

/// The cell anything at `at` stands in, by the rule of the tests.
fn cell_of(at: [f64; 3]) -> Cell {
    Cell::of(at[0], at[2], CELL_M)
}

/// How far the nearest point of `cell` is from `view` on the ground.
fn distance(cell: Cell, view: [f64; 3]) -> f64 {
    let gap = |v: f64, lo: f64| (lo - v).max(v - lo - CELL_M).max(0.0);
    gap(view[0], f64::from(cell.x) * CELL_M).hypot(gap(view[2], f64::from(cell.z) * CELL_M))
}

/// The rule as the tests state it themselves (`docs/design/streaming.md`): a cell within
/// `RADIUS_M` of the view comes in, one of the set beyond `RADIUS_M + BAND_M` goes, and what
/// is between stays as it was. How many cells came in and went is returned.
fn rule(resident: &mut BTreeSet<Cell>, view: [f64; 3], cells: &[Cell]) -> (usize, usize) {
    let mut entered = 0;
    let mut left = 0;
    for cell in cells {
        let d = distance(*cell, view);
        if d <= RADIUS_M {
            entered += usize::from(resident.insert(*cell));
        } else if d > RADIUS_M + BAND_M {
            left += usize::from(resident.remove(cell));
        }
    }
    (entered, left)
}

/// What the world holds.
#[derive(Clone, Debug)]
struct Places {
    /// The character the player is given.
    ana: EntityId,
    /// A character twenty metres off the player's path, which nobody plays.
    bot: EntityId,
    /// A character far off every path.
    far_bot: EntityId,
    /// The posts, in the order of [`grid`].
    posts: Vec<EntityId>,
}

fn world() -> (World, Places) {
    let mut world = World::new("resident", 3);
    world.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut add = |name: &str, position: [f64; 3], components: Vec<Component>| {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let character = || vec![Component::Character(Character::default())];
    let ana = add("ana", START, character());
    let bot = add("bot", [128.5, 0.0, 28.5], character());
    let far_bot = add("far bot", [28.5, 0.0, 128.5], character());
    let posts: Vec<EntityId> = grid()
        .into_iter()
        .map(|cell| {
            add(
                &format!("post {} {}", cell.x, cell.z),
                post_at(cell.x, cell.z),
                Vec::new(),
            )
        })
        .collect();
    (
        world,
        Places {
            ana,
            bot,
            far_bot,
            posts,
        },
    )
}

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

/// A client with its two links, what it asked and the replies.
struct Peer {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
    asked: Vec<(u64, String, Value)>,
    replies: Vec<(u64, Result<Value, String>)>,
}

impl Peer {
    /// Whether the server gave the client `entity` to play.
    fn plays(&self, entity: EntityId) -> bool {
        self.client
            .welcome()
            .is_some_and(|welcome| welcome.owned.contains(&entity))
    }

    fn ask(&mut self, method: &str, params: Value) {
        let id = self.client.request(method, params.clone()).unwrap();
        self.asked.push((id, method.to_owned(), params));
    }

    /// The ids of the requests `method` was asked with exactly `params`.
    fn asked_ids(&self, method: &str, params: &Value) -> Vec<u64> {
        self.asked
            .iter()
            .filter(|(_, asked, asked_params)| asked == method && asked_params == params)
            .map(|(id, _, _)| *id)
            .collect()
    }

    /// Whether the one reply to a reading succeeded.
    fn ok(&self, method: &str, params: &Value) -> bool {
        let ids = self.asked_ids(method, params);
        let answers: Vec<&Result<Value, String>> = self
            .replies
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, reply)| reply)
            .collect();
        matches!(answers.as_slice(), [Ok(_)])
    }

    /// The one reply to a reading, which succeeded: it must have arrived.
    fn reply(&self, method: &str, params: &Value) -> &Value {
        let ids = self.asked_ids(method, params);
        let answers: Vec<&Result<Value, String>> = self
            .replies
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, reply)| reply)
            .collect();
        match answers.as_slice() {
            [Ok(reply)] => reply,
            _ => panic!("{method} {params}: {answers:?}"),
        }
    }
}

/// The server's host: the engine's session and the network session.
struct Host {
    session: Session,
    net: NetServer,
    /// The seats, by id: the role and the entities each plays.
    joined: BTreeMap<u32, (Role, Vec<EntityId>)>,
    /// Where every moving entity stood at each tick, as its replica says it: the view points
    /// the replication hands the residency.
    views: BTreeMap<u64, BTreeMap<EntityId, [f64; 3]>>,
}

impl Host {
    fn new(world: World, residency: StreamingSettings) -> Host {
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).unwrap();
        let net = NetServer::new(session_config(), replication(), session.document())
            .unwrap()
            .with_residency(residency)
            .unwrap();
        Host {
            session,
            net,
            joined: BTreeMap::new(),
            views: BTreeMap::new(),
        }
    }

    /// The seat that plays `entity`.
    fn seat_of(&self, entity: EntityId) -> u32 {
        let seats: Vec<u32> = self
            .joined
            .iter()
            .filter(|(_, (_, owned))| owned.contains(&entity))
            .map(|(seat, _)| *seat)
            .collect();
        assert_eq!(seats.len(), 1, "{entity:?}: {seats:?}");
        seats[0]
    }

    /// The seat with the role.
    fn seat_with(&self, role: Role) -> u32 {
        let seats: Vec<u32> = self
            .joined
            .iter()
            .filter(|(_, (r, _))| *r == role)
            .map(|(seat, _)| *seat)
            .collect();
        assert_eq!(seats.len(), 1, "{role:?}: {seats:?}");
        seats[0]
    }

    /// The seat's part of `net.state`.
    fn seat_state(&self, now: u64, seat: u32) -> Value {
        let state = self.net.state_json(now);
        state["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["seat"] == json!(seat))
            .unwrap_or_else(|| panic!("no seat {seat} in {state}"))
            .clone()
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
}

/// Runs the server and `peers` for the ticks `ticks`. A peer that is seated and is told to
/// walk sends the run input for the next tick, toward +x. Once a peer's packets of the tick
/// arrived, `see` is called with the host, the tick, how many frames arrived, and the peer.
fn run(
    host: &mut Host,
    peers: &mut [Peer],
    ticks: std::ops::RangeInclusive<u64>,
    walks: &[bool],
    mut see: impl FnMut(&Host, u64, usize, usize, &mut Peer),
) {
    for now in ticks {
        for peer in peers.iter_mut() {
            while let Some(frame) = peer.up.receive(now) {
                host.net
                    .receive(now, peer.conn, &frame, host.session.current_world())
                    .unwrap();
            }
        }
        host.handle(now);
        host.session.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(host.session.live().map(|sim| sim.tick()), Some(now));
        host.net.compensate(now, &mut host.session);
        host.net.note_shots(now, &host.session);
        host.net.note_messages(now, &host.session);
        host.net.note_owners(now, host.session.live().unwrap());
        let replicas = capture(host.session.live().unwrap());
        host.views.insert(
            now,
            replicas
                .iter()
                .map(|(id, replica)| (*id, replica.position()))
                .collect(),
        );
        let frames = host.net.send(now, host.session.current_world(), &replicas);
        for (conn, frame) in frames {
            let Some(peer) = peers.iter_mut().find(|peer| peer.conn == conn) else {
                continue;
            };
            peer.down.send(now, frame).unwrap();
        }
        for (index, peer) in peers.iter_mut().enumerate() {
            let mut arrived = 0;
            while let Some(frame) = peer.down.receive(now) {
                peer.client.receive(&frame).unwrap();
                arrived += 1;
            }
            peer.replies.extend(peer.client.take_replies());
            see(host, now, index, arrived, peer);
            // The input of the next tick: a run toward +x (the yaw whose forward is +x).
            let input = (walks[index] && peer.client.state() == ClientState::Seated).then(|| {
                let mut input = Map::new();
                input.insert("forward".to_owned(), json!(1.0));
                input.insert("run".to_owned(), json!(true));
                input.insert("yaw_deg".to_owned(), json!(270.0));
                input
            });
            let stamped = input.as_ref().map(|input| (now + 1, input));
            for frame in peer.client.send(now, stamped).unwrap() {
                peer.up.send(now, frame).unwrap();
            }
        }
    }
}

fn peer(conn: u32, client: NetClient, seed: u64) -> Peer {
    Peer {
        conn: ClientId(conn),
        client,
        down: Loopback::new(Profile::default(), seed),
        up: Loopback::new(Profile::default(), seed + 100),
        asked: Vec::new(),
        replies: Vec::new(),
    }
}

/// Connects a player for `ana` and a game master `gil` to the host: their peers, the player
/// first.
fn two_peers(host: &mut Host, world: &World) -> Vec<Peer> {
    let mut peers = Vec::new();
    for (index, (name, role)) in [("ana", Role::Player), ("gil", Role::GameMaster)]
        .into_iter()
        .enumerate()
    {
        let conn = index as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, u64::from(conn) * 7));
    }
    peers
}

/// Whether the server sends its session packets at the tick `now`.
fn cadence(host: &Host, now: u64) -> bool {
    now.is_multiple_of(u64::from(host.net.replication().config().send_every_ticks))
}

/// The ids of the entities that do not move in `world`.
fn statics(world: &World) -> BTreeSet<EntityId> {
    let movers = moving(world);
    world
        .entities()
        .filter(|entity| !movers.contains(&entity.id))
        .map(|entity| entity.id)
        .collect()
}

/// The posts in `cells`, as the tests' places have them.
fn posts_in(places: &Places, cells: &BTreeSet<Cell>) -> BTreeSet<EntityId> {
    grid()
        .into_iter()
        .zip(&places.posts)
        .filter(|(cell, _)| cells.contains(cell))
        .map(|(_, id)| *id)
        .collect()
}

/// The post of a cell.
fn post(places: &Places, cell: Cell) -> EntityId {
    places.posts[grid().iter().position(|c| *c == cell).unwrap()]
}

/// The cells within `reach` of `view`: the closed form of the rule, with no history. The
/// cells a client is told are at least those within the radius and at most those within
/// radius and band.
fn within(view: [f64; 3], reach: f64, cells: &[Cell]) -> BTreeSet<Cell> {
    cells
        .iter()
        .copied()
        .filter(|cell| distance(*cell, view) <= reach)
        .collect()
}

/// What is checked of a player at a tick: its document holds exactly the posts of the cells
/// it was told, and the moving entities it is shown equal the server's records and stand in
/// cells it holds.
fn check_player(host: &Host, peer: &Peer, places: &Places, cells: &[Cell]) {
    let told = peer
        .client
        .resident()
        .expect("the player was told its cells");
    let told_cells: BTreeSet<Cell> = told.cells.iter().copied().collect();
    assert_eq!(told.cell_m, CELL_M);
    assert!(
        told_cells.iter().all(|cell| cells.contains(cell)),
        "a told cell is outside the posts' grid: {told:?}"
    );
    // One post a cell: as many records as cells.
    let held = peer.client.world();
    assert_eq!(statics(held), posts_in(places, &told_cells));
    // Every moving entity it is shown stands in a cell it holds, with the server's record.
    let server = host.session.current_world();
    let relevant = host.net.replication().relevant(peer.conn).unwrap();
    let movers = moving(server);
    for entity in server.entities() {
        if !movers.contains(&entity.id) {
            continue;
        }
        if relevant.contains(&entity.id) {
            assert_eq!(
                held.entity(entity.id),
                Some(&record(entity)),
                "{}",
                entity.id
            );
            assert!(
                told_cells.contains(&cell_of(entity.position)),
                "the player is shown {} at {:?}, outside its cells",
                entity.id,
                entity.position
            );
        } else {
            assert!(
                held.entity(entity.id).is_none(),
                "the player holds {}, which is not relevant",
                entity.id
            );
        }
    }
}

#[test]
fn the_records_and_cells_round_a_moving_view_agree_tick_by_tick() {
    let (world, places) = world();
    let mut host = Host::new(world.clone(), settings());
    let mut peers = two_peers(&mut host, &world);
    let cells = grid();
    let mut resident: BTreeSet<Cell> = BTreeSet::new();
    let mut updates = 0;
    let (mut entered, mut left) = (0, 0);
    let mut beyond_the_radius = 0;
    run(
        &mut host,
        &mut peers,
        1..=SETTLED,
        &[true, false],
        |host, now, index, arrived, peer| {
            // The server places the cells on its packet cadence, with the view of that tick.
            if index != 0 || arrived == 0 || !cadence(host, now) || peer.client.resident().is_none()
            {
                return;
            }
            let view = host.views[&now][&places.ana];
            let before = resident.clone();
            let (in_, out) = rule(&mut resident, view, &cells);
            entered += in_;
            left += out;
            updates += 1;
            let told: BTreeSet<Cell> = peer
                .client
                .resident()
                .unwrap()
                .cells
                .iter()
                .copied()
                .collect();
            // Tick by tick, what the client is told is what the rule says.
            assert_eq!(told, resident, "tick {now}");
            // In closed form: within the radius, and not beyond radius and band.
            let near = within(view, RADIUS_M, &cells);
            let far = within(view, RADIUS_M + BAND_M, &cells);
            assert!(near.iter().all(|cell| told.contains(cell)), "tick {now}");
            assert!(told.iter().all(|cell| far.contains(cell)), "tick {now}");
            if far.len() > near.len() {
                beyond_the_radius += 1;
            }
            // Nothing between the radius and the band flaps: what was held and is still
            // within radius and band is held.
            for cell in &before {
                if distance(*cell, view) <= RADIUS_M + BAND_M {
                    assert!(resident.contains(cell), "{cell:?} flapped at tick {now}");
                }
            }
            if updates == 1 {
                // The first view has no history: exactly the cells within 48 m, the rounded
                // square of 7 by 7 without its 4 corners.
                assert_eq!(told, near);
                assert_eq!(told.len(), 45, "{told:?}");
            }
            // As many records as cells: one post a cell.
            assert_eq!(statics(peer.client.world()).len(), told.len(), "tick {now}");
            check_player(host, peer, &places, &cells);
        },
    );
    let walked = host.views[&SETTLED][&places.ana][0] - START[0];
    // Columns fell behind: the band let go of at least five, and the walk was a real one.
    assert!(
        left >= 5,
        "entered {entered}, left {left}, walked {walked} m"
    );
    assert!(walked >= 80.0, "walked {walked} m");
    assert!(beyond_the_radius > 0, "the band never held a cell back");
    // The server says the same: its seat holds as many records as cells, and counted the
    // changes the tests did.
    let state = host.seat_state(SETTLED, host.seat_of(places.ana));
    assert_eq!(
        state["residency"],
        json!({
            "whole": false,
            "cells": resident.len(),
            "records": resident.len(),
            "entered": entered,
            "left": left,
        })
    );
    assert!(
        state["document"]["static_records_dropped"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(peers[0].client.stats().views_made, 1);
    // The character far off every path was never shown to the player.
    assert!(peers[0].client.world().entity(places.far_bot).is_none());
    // The game master plays nothing: it was never told cells, and holds every post.
    assert!(peers[1].client.resident().is_none());
    assert_eq!(statics(peers[1].client.world()).len(), grid().len());
    assert_eq!(
        host.seat_state(SETTLED, host.seat_with(Role::GameMaster))["residency"]["whole"],
        json!(true)
    );
}

#[test]
fn a_masters_edits_are_cut_to_a_players_cells() {
    let (world, places) = world();
    let mut host = Host::new(world.clone(), settings());
    let mut peers = two_peers(&mut host, &world);
    let near = json!({"name": "near", "position": [12, 0, 12]});
    let far = json!({"name": "far", "position": [300, 0, 300]});
    let moved = json!({"id": post(&places, Cell { x: 1, z: 1 }).0, "position": [300, 0, 0]});
    let gone_near = json!({"id": post(&places, Cell { x: -3, z: -2 }).0});
    let gone_far = json!({"id": post(&places, Cell { x: 9, z: 9 }).0});
    let commands = [
        ("entity.add", &near),
        ("entity.add", &far),
        ("entity.set", &moved),
        ("entity.remove", &gone_near),
        ("entity.remove", &gone_far),
    ];
    run(
        &mut host,
        &mut peers,
        1..=60,
        &[false, false],
        |_, _, _, _, _| {},
    );
    // Both are seated: the player with the 45 posts of its cells, the master with all.
    assert_eq!(peers[0].client.state(), ClientState::Seated);
    assert_eq!(peers[1].client.state(), ClientState::Seated);
    assert_eq!(statics(peers[0].client.world()).len(), 45);
    assert_eq!(statics(peers[1].client.world()).len(), grid().len());
    run(
        &mut host,
        &mut peers,
        61..=200,
        &[false, false],
        |_, now, index, _, peer| {
            if index != 1 {
                return;
            }
            match now {
                70 => peer.ask("entity.add", near.clone()),
                80 => peer.ask("entity.add", far.clone()),
                110 => peer.ask("entity.set", moved.clone()),
                150 => peer.ask("entity.remove", gone_near.clone()),
                160 => peer.ask("entity.remove", gone_far.clone()),
                _ => {}
            }
        },
    );
    for (method, params) in &commands {
        assert!(
            peers[1].ok(method, params),
            "{method} {params}: {:?}",
            peers[1].replies
        );
    }
    let near_id = EntityId(peers[1].reply("entity.add", &near)["id"].as_u64().unwrap());
    let far_id = EntityId(peers[1].reply("entity.add", &far)["id"].as_u64().unwrap());
    let moved_id = EntityId(moved["id"].as_u64().unwrap());
    let gone_near_id = EntityId(gone_near["id"].as_u64().unwrap());
    let gone_far_id = EntityId(gone_far["id"].as_u64().unwrap());
    // The player: the near entity, not the far one; the moved post is gone with its old
    // cell, the far removed post was never there, and the near removed post is gone.
    let player = peers[0].client.world();
    assert!(player.entity(near_id).is_some());
    assert!(player.entity(far_id).is_none());
    assert!(
        player.entity(moved_id).is_none(),
        "the post moved out of the cells"
    );
    assert!(player.entity(gone_near_id).is_none());
    assert!(player.entity(gone_far_id).is_none());
    assert_eq!(
        statics(player).len(),
        44,
        "45 posts, two gone, one near added"
    );
    // The master: everything as the server has it.
    let master = peers[1].client.world();
    let server = host.session.current_world();
    let movers = moving(server);
    for entity in server.entities() {
        if movers.contains(&entity.id) {
            continue;
        }
        assert_eq!(master.entity(entity.id), Some(entity));
    }
    assert_eq!(master.entity(moved_id).unwrap().position, [300.0, 0.0, 0.0]);
    // The server's bookkeeping: as many records as cells, one sent, two dropped.
    let state = host.seat_state(200, host.seat_of(places.ana));
    assert_eq!(state["residency"]["cells"], json!(45));
    assert_eq!(state["residency"]["records"], json!(44));
    assert_eq!(state["document"]["static_records_sent"], json!(1));
    assert_eq!(state["document"]["static_records_dropped"], json!(2));
}

#[test]
fn a_seat_that_looked_at_nothing_makes_its_document_a_view_when_it_is_given_a_character() {
    let (world, places) = world();
    let mut host = Host::new(world.clone(), settings());
    let mut peers = two_peers(&mut host, &world);
    run(
        &mut host,
        &mut peers,
        1..=60,
        &[false, false],
        |_, _, _, _, _| {},
    );
    // The master looked at nothing: it was told no cells and holds every post.
    assert!(peers[1].client.resident().is_none());
    assert_eq!(statics(peers[1].client.world()).len(), grid().len());
    assert_eq!(peers[1].client.stats().views_made, 0);
    // The host makes it a player: it is given the first free character, the bot by the path.
    let gil = host.seat_with(Role::GameMaster);
    host.net.set_role(gil, Role::Player).unwrap();
    assert_eq!(host.seat_state(60, gil)["role"], json!("player"));
    assert!(
        host.net
            .seats()
            .iter()
            .any(|(seat, role, _, owned)| *seat == gil
                && *role == Role::Player
                && owned.contains(&places.bot)),
        "the first free character is the bot: {:?}",
        host.net.seats()
    );
    let cells = grid();
    let mut expected: BTreeSet<Cell> = BTreeSet::new();
    let mut told = false;
    run(
        &mut host,
        &mut peers,
        61..=150,
        &[false, false],
        |host, now, index, arrived, peer| {
            if index != 1 || arrived == 0 || !cadence(host, now) || peer.client.resident().is_none()
            {
                return;
            }
            let view = host.views[&now][&places.bot];
            rule(&mut expected, view, &cells);
            let cells: BTreeSet<Cell> = peer
                .client
                .resident()
                .unwrap()
                .cells
                .iter()
                .copied()
                .collect();
            assert_eq!(cells, expected);
            // The first view has no history: exactly the cells within 48 m of the bot.
            assert_eq!(cells, within(view, RADIUS_M, &grid()));
            assert_eq!(cells.len(), 41, "{cells:?}");
            assert!(
                peer.client.resident().unwrap().drop_rest,
                "the first view drops the rest"
            );
            check_player(host, peer, &places, &grid());
            told = true;
        },
    );
    assert!(told, "the new player was told its cells");
    assert!(peers[1].plays(places.bot));
    assert_eq!(peers[1].client.stats().views_made, 1);
    assert_eq!(statics(peers[1].client.world()).len(), 41);
    assert_eq!(
        host.seat_state(150, gil)["residency"]["whole"],
        json!(false)
    );
}

/// A body that stops moving is from then on a record of its cell, whole: the edit brings the
/// entity as it is, and the record of its time as a mover, whose pose was stripped, is not
/// dropped over it.
#[test]
fn a_body_that_stops_moving_is_a_record_of_its_cell_from_then_on() {
    let (mut world, places) = world();
    let barrel = world
        .add_entity(EntityDraft {
            name: "barrel".to_owned(),
            position: [14.0, 0.0, 8.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut host = Host::new(world.clone(), settings());
    let mut peers = two_peers(&mut host, &world);
    let remove = json!({"id": barrel.0, "type": "body"});
    run(
        &mut host,
        &mut peers,
        1..=60,
        &[false, false],
        |_, _, _, _, _| {},
    );
    // While it moves it is a mover's record: its pose is the replica's, not the record's.
    assert_eq!(
        peers[0].client.world().entity(barrel),
        Some(&record(
            host.session.current_world().entity(barrel).unwrap()
        ))
    );
    assert_eq!(
        peers[0].client.world().entity(barrel).unwrap().position,
        [0.0; 3]
    );
    run(
        &mut host,
        &mut peers,
        61..=150,
        &[false, false],
        |_, now, index, _, peer| {
            if index == 1 && now == 70 {
                peer.ask("entity.remove_component", remove.clone());
            }
        },
    );
    assert!(peers[1].ok("entity.remove_component", &remove));
    let server = host.session.current_world().entity(barrel).unwrap();
    let d = |a: f64, b: f64| (a - b).abs();
    assert!(
        d(server.position[0], 14.0) < 1.0 && d(server.position[2], 8.0) < 1.0,
        "where it was put, give or take its settling: {:?}",
        server.position
    );
    // Both hold the barrel as it is now, where it stands.
    for peer in &peers {
        assert_eq!(peer.client.world().entity(barrel), Some(server));
    }
    // It stands in a resident cell of the player: the server counts it a record of a cell.
    let state = host.seat_state(150, host.seat_of(places.ana));
    assert_eq!(state["residency"]["records"], json!(45 + 1));
    assert_eq!(
        state["document"]["records_held"],
        json!(1),
        "only Ana moves"
    );
}

#[test]
fn a_cell_with_more_entities_than_one_message_holds_arrives_in_several() {
    let mut world = World::new("dense", 5);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut add = |name: &str, position: [f64; 3], components: Vec<Component>| {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let ana = add(
        "ana",
        START,
        vec![Component::Character(Character::default())],
    );
    // 600 blades in the cell (0, 0), which is resident at the join, and 600 more in the
    // cell (4, -2), which comes in when the character walks east: three messages of records.
    for i in 0..600 {
        add(
            &format!("blade {i}"),
            [1.0 + (i % 7) as f64, 0.0, 1.0 + (i % 5) as f64],
            Vec::new(),
        );
        add(
            &format!("tuft {i}"),
            [65.0 + (i % 7) as f64, 0.0, -30.0 + (i % 5) as f64],
            Vec::new(),
        );
    }
    let mut host = Host::new(world.clone(), settings());
    let mut peers = Vec::new();
    host.net.connect(ClientId(1)).unwrap();
    peers.push(peer(
        1,
        NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
        7,
    ));
    run(&mut host, &mut peers, 1..=60, &[false], |_, _, _, _, _| {});
    assert_eq!(peers[0].client.state(), ClientState::Seated);
    // At the join the blades of the resident cell are kept from the document the client
    // opened: nothing was sent for them.
    assert_eq!(statics(peers[0].client.world()).len(), 600);
    let state = host.seat_state(60, host.seat_of(ana));
    assert_eq!(state["residency"]["records"], json!(600));
    assert_eq!(state["document"]["static_records_sent"], json!(0));
    // The character walks east: the cell with the tufts comes in, and they arrive, in
    // several messages.
    run(&mut host, &mut peers, 61..=300, &[true], |_, _, _, _, _| {});
    run(
        &mut host,
        &mut peers,
        301..=900,
        &[false],
        |_, _, _, _, _| {},
    );
    let held = peers[0].client.world();
    assert!(held.entity(ana).is_some());
    for entity in host.session.current_world().entities() {
        assert!(held.entity(entity.id).is_some(), "{}", entity.id);
    }
    assert_eq!(held.entity_count(), 1_201);
    let state = host.seat_state(900, host.seat_of(ana));
    assert_eq!(state["residency"]["records"], json!(1_200));
    assert_eq!(state["document"]["static_records_sent"], json!(600));
}

#[test]
fn relevancy_and_residency_that_disagree_are_refused() {
    let (world, _) = world();
    let mut session = Session::new(world);
    session.run("sim.start", &json!({})).unwrap();
    let document = session.document().clone();
    // A server's residency starts from the streamer's defaults, widened to its relevancy.
    let wide = ServerConfig {
        enter_m: 2_500.0,
        leave_m: 2_600.0,
        ..ServerConfig::default()
    };
    let server = NetServer::new(session_config(), wide, &document).unwrap();
    assert_eq!(server.residency().radius_m, 2_500.0);
    assert!(server.residency().band_m >= 100.0);
    // The streamer's defaults do not reach that far: refused, naming both rules.
    let error = server
        .with_residency(StreamingSettings::default())
        .unwrap_err();
    assert!(
        matches!(&error, NetError::Config { field, .. } if *field == "radius_m"),
        "{error:?}"
    );
    let text = error.to_string();
    for part in ["enter_m", "leave_m", "radius_m", "band_m", "with_residency"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    // The defaults agree with the default relevancy, and so do the tests' numbers; a radius
    // of nothing is no settings.
    NetServer::new(session_config(), ServerConfig::default(), &document)
        .unwrap()
        .with_residency(StreamingSettings::default())
        .unwrap();
    let server = NetServer::new(session_config(), replication(), &document)
        .unwrap()
        .with_residency(settings())
        .unwrap();
    assert_eq!(server.residency(), &settings());
    let empty = World::new("empty", 1);
    let error = NetServer::new(session_config(), replication(), &empty)
        .unwrap()
        .with_residency(StreamingSettings {
            radius_m: 0.0,
            ..StreamingSettings::default()
        })
        .unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains("radius_m") && text.contains("resident cells"),
        "{text}"
    );
}
