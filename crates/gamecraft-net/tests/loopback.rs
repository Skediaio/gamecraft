//! A server and its clients in one process, over the loopback, with time as data.
//!
//! The oracle of every run is an equality: a replica a client holds is, bit for bit, the
//! server's replica of the tick it is labelled with (`docs/design/networking.md`, *What
//! determinism is still for*). [`Rig::step`] checks it for every client in every tick.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::Rng;
use gamecraft_net::replica::{FLAG_GROUNDED, quantise_mm};
use gamecraft_net::{
    Client, ClientId, Kind, Link, Loopback, PeerStats, Profile, Replica, Server, ServerConfig,
    StatePacket, Work, capture,
};
use gamecraft_sim::{Input, Sim};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Terrain, TerrainSource, World};

type Replicas = BTreeMap<EntityId, Replica>;

/// Millimetres in a metre.
const M: i64 = 1000;

/// Something that walks to and fro along one axis, in integers.
#[derive(Clone, Copy, Debug)]
struct Mover {
    id: u64,
    home: [i64; 3],
    /// How far it walks before it turns, millimetres; 0 stands still.
    span: i64,
    /// Millimetres a tick.
    speed: i64,
    phase: u64,
    axis: usize,
}

impl Mover {
    fn still(id: u64, home_m: [i64; 3]) -> Mover {
        Mover {
            id,
            home: home_m.map(|v| v * M),
            span: 0,
            speed: 0,
            phase: 0,
            axis: 0,
        }
    }

    fn walking(id: u64, home_m: [i64; 3], span_m: i64, axis: usize) -> Mover {
        Mover {
            id,
            home: home_m.map(|v| v * M),
            span: span_m * M,
            // 1.5 metres a second at sixty ticks.
            speed: 25,
            phase: id * 7,
            axis,
        }
    }

    /// Where it is at `tick`; from `stop` on it stands where it was then.
    fn at(&self, tick: u64, stop: u64) -> Replica {
        let t = tick.min(stop);
        let mut position = self.home;
        let mut velocity = [0i32; 3];
        let mut yaw = 0u16;
        if self.span > 0 {
            let travelled = (t + self.phase) as i64 * self.speed;
            let lap = travelled.rem_euclid(2 * self.span);
            let (along, sign) = if lap < self.span {
                (lap, 1)
            } else {
                (2 * self.span - lap, -1)
            };
            position[self.axis] += along;
            if tick < stop {
                // Millimetres a tick to centimetres a second.
                velocity[self.axis] = (sign * self.speed * 6) as i32;
            }
            yaw = ((t * 37 + self.phase) % 65_536) as u16;
        }
        Replica {
            kind: Kind::Character,
            position_mm: position,
            rotation: [yaw, 0, 0],
            velocity_cms: velocity,
            flags: FLAG_GROUNDED,
        }
    }
}

fn world_at(movers: &[Mover], tick: u64, stop: u64) -> Replicas {
    movers
        .iter()
        .map(|mover| (EntityId(mover.id), mover.at(tick, stop)))
        .collect()
}

/// One client and its two links.
struct Seat {
    id: ClientId,
    client: Client,
    down: Loopback,
    up: Loopback,
    /// Every entity the client ever held.
    seen: BTreeSet<EntityId>,
    /// The largest packet the server sent it, bytes.
    largest: usize,
}

/// A server and its clients, stepped tick by tick.
struct Rig {
    server: Server,
    seats: Vec<Seat>,
    /// The server's replicas of every tick, for the equality; empty when `check` is off.
    history: BTreeMap<u64, Replicas>,
    check: bool,
    tick: u64,
}

impl Rig {
    fn new(config: ServerConfig, profile: Profile, owned: &[&[u64]], seed: u64) -> Rig {
        let mut server = Server::new(config).unwrap();
        let rng = Rng::new(seed);
        let mut seats = Vec::new();
        for (index, entities) in owned.iter().enumerate() {
            let id = ClientId(index as u32 + 1);
            let entities: Vec<EntityId> = entities.iter().map(|e| EntityId(*e)).collect();
            server.add_client(id, &entities).unwrap();
            seats.push(Seat {
                id,
                client: Client::new(),
                down: Loopback::new(profile, rng.fork(index as u64 * 2).next_u64()),
                up: Loopback::new(profile, rng.fork(index as u64 * 2 + 1).next_u64()),
                seen: BTreeSet::new(),
                largest: 0,
            });
        }
        Rig {
            server,
            seats,
            history: BTreeMap::new(),
            check: true,
            tick: 0,
        }
    }

    /// One tick: the server takes what arrived, sends, and every client takes what arrived
    /// and acknowledges every other tick.
    fn step(&mut self, world: Replicas) {
        self.tick += 1;
        let tick = self.tick;
        for seat in &mut self.seats {
            while let Some(frame) = seat.up.receive(tick) {
                self.server.receive(seat.id, &frame).unwrap();
            }
        }
        for (id, frame) in self.server.send(tick, &world) {
            let seat = self.seats.iter_mut().find(|seat| seat.id == id).unwrap();
            seat.largest = seat.largest.max(frame.len());
            seat.down.send(tick, frame).unwrap();
        }
        if self.check {
            self.history.insert(tick, world);
        }
        for seat in &mut self.seats {
            while let Some(frame) = seat.down.receive(tick) {
                seat.client.receive(&frame).unwrap();
            }
            if tick.is_multiple_of(2) {
                let packet = seat.client.input_packet(tick, &[]).unwrap();
                seat.up.send(tick, packet).unwrap();
            }
            if !self.check {
                continue;
            }
            for (id, held) in seat.client.entities() {
                let then = &self.history[&held.tick];
                assert_eq!(
                    then.get(&id),
                    Some(&held.replica),
                    "at tick {tick}, client {} holds entity {id} as of tick {}, and it is not \
                     the server's replica of that tick",
                    seat.id.0,
                    held.tick
                );
                seat.seen.insert(id);
            }
        }
    }

    /// Every client holds exactly the entities relevant to it, as `world` has them.
    fn assert_converged(&self, world: &Replicas) {
        for seat in &self.seats {
            let relevant = self.server.relevant(seat.id).unwrap();
            let held: Vec<EntityId> = seat.client.entities().map(|(id, _)| id).collect();
            assert_eq!(held, relevant, "client {}", seat.id.0);
            for (id, state) in seat.client.entities() {
                assert_eq!(world.get(&id), Some(&state.replica), "entity {id}");
                assert_eq!(
                    self.server.acknowledged(seat.id, id),
                    Some(&state.replica),
                    "entity {id}"
                );
            }
        }
    }

    fn stats(&self, seat: usize) -> PeerStats {
        self.server.stats(self.seats[seat].id).unwrap().clone()
    }
}

fn distance_m(a: &Replica, b: &Replica) -> f64 {
    let pa = a.position();
    let pb = b.position();
    let d = [pa[0] - pb[0], pa[1] - pb[1], pa[2] - pb[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// Two players sixty metres apart, thirty props around them, one entity that walks in and out
/// of the first player's range, and one five kilometres away.
fn village() -> Vec<Mover> {
    let mut movers = vec![
        Mover::walking(1, [0, 0, 0], 20, 0),
        Mover::walking(2, [60, 0, 0], 20, 2),
        // From 90 to 130 metres of the origin and back at 6 metres a second: in at 100,
        // out at 120, every 800 ticks.
        Mover {
            speed: 100,
            ..Mover::walking(50, [90, 0, 0], 40, 0)
        },
        Mover::walking(99, [5000, 0, 0], 10, 0),
    ];
    for i in 0..30i64 {
        let home = [(i % 6) * 15 - 10, 0, (i / 6) * 15 - 30];
        movers.push(if i % 3 == 0 {
            Mover::still(100 + i as u64, home)
        } else {
            Mover::walking(100 + i as u64, home, 5 + i % 4, (i % 2) as usize * 2)
        });
    }
    movers
}

fn village_config() -> ServerConfig {
    ServerConfig {
        enter_m: 100.0,
        leave_m: 120.0,
        ..ServerConfig::default()
    }
}

/// Runs the village for `moving` ticks and then `frozen` more in which nothing moves.
fn run_village(profile: Profile, moving: u64, frozen: u64) -> (Rig, Replicas) {
    let movers = village();
    let mut rig = Rig::new(village_config(), profile, &[&[1], &[2]], 2026);
    for tick in 1..=moving + frozen {
        rig.step(world_at(&movers, tick, moving));
    }
    let last = world_at(&movers, moving + frozen, moving);
    (rig, last)
}

#[test]
fn every_replica_a_client_holds_is_the_servers_of_its_tick() {
    let profile = Profile {
        latency_ticks: 3,
        ..Profile::default()
    };
    let (rig, last) = run_village(profile, 2400, 60);
    rig.assert_converged(&last);
    let config = village_config();
    for seat in &rig.seats {
        // What was never within the leave radius was never sent.
        assert!(!seat.seen.contains(&EntityId(99)), "client {}", seat.id.0);
        let own = &last[&EntityId(seat.id.0 as u64)];
        for (id, state) in &last {
            let d = distance_m(own, state);
            let held = seat.client.held(*id).is_some();
            if d <= config.enter_m {
                assert!(held, "entity {id} at {d} m is not held");
            }
            if d > config.leave_m {
                assert!(!held, "entity {id} at {d} m is held");
            }
        }
        let stats = seat.client.stats();
        assert_eq!(stats.bad_packets, 0);
        assert_eq!(stats.missing_baselines, 0);
        assert_eq!(stats.duplicates, 0);
    }
    // Entity 50 walked into the first player's range and out of it again.
    assert!(rig.seats[0].client.stats().leaves_applied >= 1);
    assert!(rig.seats[0].seen.contains(&EntityId(50)));
    // What moves is sent as differences; whole states are for entering.
    let stats = rig.stats(0);
    assert!(stats.records_delta > stats.records_full * 20, "{stats:?}");
    assert_eq!(stats.deferred, 0, "{stats:?}");
}

#[test]
fn loss_jitter_and_duplicates_never_break_the_equality_and_the_world_converges() {
    let profile = Profile {
        latency_ticks: 4,
        jitter_ticks: 5,
        loss_per_mille: 200,
        duplicate_per_mille: 100,
    };
    let (rig, last) = run_village(profile, 2400, 400);
    rig.assert_converged(&last);
    for seat in &rig.seats {
        assert!(!seat.seen.contains(&EntityId(99)));
        assert!(seat.down.stats().lost > 20, "{:?}", seat.down.stats());
        assert!(seat.up.stats().lost > 20, "{:?}", seat.up.stats());
        let stats = seat.client.stats();
        assert!(stats.duplicates > 5, "{stats:?}");
        assert!(stats.records_stale > 0, "{stats:?}");
        assert_eq!(stats.bad_packets, 0);
        // A baseline the server uses is one the client acknowledged, so it is there.
        assert_eq!(stats.missing_baselines, 0, "{stats:?}");
    }
}

#[test]
fn a_crowd_larger_than_the_budget_is_updated_in_turn_and_converges() {
    let budget = 300;
    let mut movers = vec![Mover::walking(1, [0, 0, 0], 10, 0)];
    for i in 0..300i64 {
        let home = [(i % 20) * 6 - 60, 0, (i / 20) * 6 - 45];
        movers.push(Mover::walking(
            1000 + i as u64,
            home,
            4,
            (i % 2) as usize * 2,
        ));
    }
    let config = ServerConfig {
        packet_budget_bytes: budget,
        enter_m: 150.0,
        leave_m: 170.0,
        ..ServerConfig::default()
    };
    let profile = Profile {
        latency_ticks: 2,
        ..Profile::default()
    };
    let mut rig = Rig::new(config, profile, &[&[1]], 5);
    let moving = 300;
    for tick in 1..=moving {
        rig.step(world_at(&movers, tick, moving));
    }
    // Nothing starved while everything moved: every entity was sent, and its newest state is
    // no older than the crowd needs to go round a few times.
    assert_eq!(rig.seats[0].seen.len(), movers.len());
    for (id, held) in rig.seats[0].client.entities() {
        assert!(
            moving - held.tick < 240,
            "entity {id} was last updated at tick {}",
            held.tick
        );
    }
    let stats = rig.stats(0);
    assert!(stats.deferred > 1000, "{stats:?}");
    for tick in moving + 1..=moving + 600 {
        rig.step(world_at(&movers, tick, moving));
    }
    rig.assert_converged(&world_at(&movers, moving, moving));
    // No packet went over the budget.
    assert!(rig.seats[0].largest <= budget, "{}", rig.seats[0].largest);
    assert_eq!(
        rig.stats(0).largest_packet_bytes as usize,
        rig.seats[0].largest
    );
}

#[test]
fn an_entity_at_the_edge_enters_once_and_does_not_flap() {
    let movers = [
        Mover::walking(1, [0, 0, 0], 0, 0),
        // Between 95 and 115 metres: inside the enter radius once, never beyond the leave.
        Mover::walking(2, [95, 0, 0], 20, 0),
        // Between 105 and 115 metres: never inside the enter radius.
        Mover::walking(3, [0, 0, 105], 10, 2),
    ];
    let mut rig = Rig::new(village_config(), Profile::default(), &[&[1]], 1);
    for tick in 1..=6000 {
        rig.step(world_at(&movers, tick, u64::MAX));
    }
    let seat = &rig.seats[0];
    assert!(seat.client.held(EntityId(2)).is_some());
    assert!(!seat.seen.contains(&EntityId(3)));
    assert_eq!(seat.client.stats().leaves_applied, 0);
    let stats = rig.stats(0);
    assert_eq!(stats.leaves_sent, 0, "{stats:?}");
    // Entity 1 and entity 2 each came whole once.
    assert_eq!(stats.records_full, 2, "{stats:?}");
}

#[test]
fn a_spectator_sees_what_is_near_its_view_points_and_a_removed_entity_leaves() {
    let movers = [
        Mover::walking(1, [0, 0, 0], 5, 0),
        Mover::walking(2, [2000, 0, 0], 5, 0),
        Mover::walking(3, [2030, 0, 0], 5, 2),
    ];
    let mut rig = Rig::new(village_config(), Profile::default(), &[&[1], &[]], 9);
    let watcher = rig.seats[1].id;
    for tick in 1..=120 {
        rig.step(world_at(&movers, tick, u64::MAX));
    }
    // Without a view point a spectator is told nothing.
    assert!(rig.seats[1].client.is_empty());
    rig.server
        .set_view_points(watcher, &[[2010.0, 0.0, 0.0]])
        .unwrap();
    for tick in 121..=240 {
        rig.step(world_at(&movers, tick, u64::MAX));
    }
    let held: Vec<u64> = rig.seats[1].client.entities().map(|(id, _)| id.0).collect();
    assert_eq!(held, vec![2, 3]);
    // Entity 3 is removed from the world: the client is told it left.
    for tick in 241..=360 {
        let mut world = world_at(&movers, tick, u64::MAX);
        world.remove(&EntityId(3));
        rig.step(world);
    }
    let held: Vec<u64> = rig.seats[1].client.entities().map(|(id, _)| id.0).collect();
    assert_eq!(held, vec![2]);
    // The player far away never heard of either.
    assert_eq!(rig.seats[0].seen.len(), 1);
}

#[test]
fn hostile_bytes_are_errors_never_panics_and_do_not_disturb_another_client() {
    let movers = village();
    let mut rig = Rig::new(village_config(), Profile::default(), &[&[1], &[2]], 77);
    for tick in 1..=60 {
        rig.step(world_at(&movers, tick, u64::MAX));
    }
    // A real state packet to cut and to flip.
    let mut probe = Server::new(village_config()).unwrap();
    probe.add_client(ClientId(1), &[EntityId(1)]).unwrap();
    let real = probe.send(3, &world_at(&movers, 3, u64::MAX)).remove(0).1;
    assert!(StatePacket::decode(&real).unwrap().records.len() > 10);

    let mut rng = Rng::new(0xbad);
    let mut victim = Client::new();
    let hostile = rig.seats[0].id;
    let mut errors = 0u64;
    for round in 0..30_000u64 {
        let mut bytes: Vec<u8> = match round % 4 {
            // Noise.
            0 => (0..rng.below(80)).map(|_| rng.next_u32() as u8).collect(),
            // Noise behind a valid head, to reach the counts and the records.
            1 => {
                let mut bytes = vec![1, 1 + rng.below(2) as u8];
                bytes.extend((0..rng.below(60)).map(|_| rng.next_u32() as u8));
                bytes
            }
            // A real packet, cut.
            2 => real[..rng.below(real.len() as u64) as usize].to_vec(),
            // A real packet with bytes flipped.
            _ => real.clone(),
        };
        if round % 4 == 3 {
            for _ in 0..=rng.below(4) {
                let at = rng.below(bytes.len() as u64) as usize;
                bytes[at] ^= 1 << rng.below(8);
            }
        }
        if victim.receive(&bytes).is_err() {
            errors += 1;
        }
        if rig.server.receive(hostile, &bytes).is_err() {
            errors += 1;
        }
    }
    assert!(errors > 30_000, "{errors}");
    assert!(victim.stats().bad_packets > 10_000);
    assert!(rig.stats(0).bad_packets > 10_000);
    // A packet over the cap is refused before it is read.
    assert!(victim.receive(&vec![1u8; 1 << 20]).is_err());
    assert!(rig.server.receive(hostile, &vec![1u8; 1 << 20]).is_err());

    // The other client goes on as if nothing happened. (The hostile one may have
    // acknowledged packets it never held; that is its own loss.)
    let stop = 200;
    for tick in 61..=400 {
        let world = world_at(&movers, tick, stop);
        let tick_now = rig.tick + 1;
        rig.tick = tick_now;
        let other = &mut rig.seats[1];
        while let Some(frame) = other.up.receive(tick_now) {
            rig.server.receive(other.id, &frame).unwrap();
        }
        for (id, frame) in rig.server.send(tick_now, &world) {
            if id == other.id {
                other.down.send(tick_now, frame).unwrap();
            }
        }
        while let Some(frame) = other.down.receive(tick_now) {
            other.client.receive(&frame).unwrap();
        }
        let packet = other.client.input_packet(tick_now, &[]).unwrap();
        other.up.send(tick_now, packet).unwrap();
    }
    let last = world_at(&movers, stop, stop);
    let other = &rig.seats[1];
    let relevant = rig.server.relevant(other.id).unwrap();
    let held: Vec<EntityId> = other.client.entities().map(|(id, _)| id).collect();
    assert_eq!(held, relevant);
    assert!(held.len() > 20);
    for (id, state) in other.client.entities() {
        assert_eq!(last.get(&id), Some(&state.replica));
    }
}

/// A flat world of 256 metres with three characters: two ten metres apart and one 85 metres
/// from them.
fn three_characters() -> (Sim, [EntityId; 3]) {
    let mut world = World::new("net", 7);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut add = |name: &str, position: [f64; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let ids = [
        add("first", [60.0, 0.0, 60.0]),
        add("second", [70.0, 0.0, 60.0]),
        add("far", [120.0, 0.0, 120.0]),
    ];
    (Sim::new(world).unwrap(), ids)
}

#[test]
fn two_players_of_a_running_simulation_see_each_other_and_not_the_one_far_away() {
    let (mut sim, ids) = three_characters();
    let start = capture(&sim);
    assert_eq!(start.len(), 3);
    let config = ServerConfig {
        enter_m: 50.0,
        leave_m: 60.0,
        ..ServerConfig::default()
    };
    let profile = Profile {
        latency_ticks: 3,
        jitter_ticks: 2,
        loss_per_mille: 100,
        duplicate_per_mille: 0,
    };
    let mut server = Server::new(config).unwrap();
    let mut seats = Vec::new();
    for (index, id) in ids.iter().take(2).enumerate() {
        let client = ClientId(index as u32 + 1);
        server.add_client(client, &[*id]).unwrap();
        seats.push((
            client,
            *id,
            Client::new(),
            Loopback::new(profile, 10 + index as u64),
            Loopback::new(profile, 20 + index as u64),
        ));
    }
    let mut history: BTreeMap<u64, Replicas> = BTreeMap::new();
    let mut inputs_applied = 0u32;
    for _ in 0..360 {
        let now = sim.tick() + 1;
        // The inputs that arrived are applied before the tick, as the host of a server does.
        for (client, entity, _, _, up) in &mut seats {
            while let Some(frame) = up.receive(now) {
                if let Some(input) = server.receive(*client, &frame).unwrap() {
                    // The input of this test: whether to walk, and which way to face, in
                    // quarter turns. The engine's own input record is step 2.
                    let bytes = input.newest().unwrap();
                    let record = Input {
                        forward: f64::from(bytes[0]),
                        yaw_deg: f64::from(bytes[1]) * 90.0,
                        ..Input::default()
                    };
                    sim.set_input(*entity, record).unwrap();
                    inputs_applied += 1;
                }
            }
        }
        sim.step(1);
        assert_eq!(sim.tick(), now);
        let world = capture(&sim);
        for (client, frame) in server.send(now, &world) {
            let seat = seats.iter_mut().find(|seat| seat.0 == client).unwrap();
            seat.3.send(now, frame).unwrap();
        }
        history.insert(now, world);
        for (index, (_, _, client, down, up)) in seats.iter_mut().enumerate() {
            while let Some(frame) = down.receive(now) {
                client.receive(&frame).unwrap();
            }
            if now.is_multiple_of(2) {
                // The first walks the way it faces; the second turned a quarter.
                let packet = client.input_packet(now, &[1, index as u8]).unwrap();
                up.send(now, packet).unwrap();
            }
            for (id, held) in client.entities() {
                assert_eq!(
                    history[&held.tick].get(&id),
                    Some(&held.replica),
                    "at tick {now}, entity {id} as of tick {}",
                    held.tick
                );
                assert_ne!(id, ids[2], "the character far away was sent");
            }
        }
    }
    assert!(inputs_applied > 200, "{inputs_applied}");
    // Both walked on their inputs, on the server.
    let end = capture(&sim);
    for id in ids.iter().take(2) {
        let walked = distance_m(&start[id], &end[id]);
        assert!(walked > 1.0, "entity {id} walked {walked} m");
    }
    // Each client holds itself and the other, a few ticks old, and what it holds of the
    // other is where the server had it: it moved from where it began.
    for (index, (_, _, client, _, _)) in seats.iter().enumerate() {
        let other = ids[1 - index];
        let held = client.held(other).unwrap();
        assert!(sim.tick() - held.tick < 30, "{}", held.tick);
        assert!(distance_m(&start[&other], &held.replica) > 1.0);
        assert_eq!(client.len(), 2);
        // Exact to the millimetre of the server's f64 state of that tick.
        let exact = history[&held.tick][&other];
        assert_eq!(held.replica.position_mm, exact.position_mm);
    }
    // The quantisation is the server's: a replica is the simulation's position, rounded.
    let entity = sim.world().entity(ids[0]).unwrap();
    assert_eq!(end[&ids[0]].position_mm, entity.position.map(quantise_mm));
}

/// What a run of `ticks` ticks cost, measured over its second half.
struct Cost {
    clients: u64,
    ticks: u64,
    down_bytes: u64,
    down_bytes_busiest: u64,
    up_bytes: u64,
    largest_packet: u64,
    relevant: u64,
    deferred: u64,
    distance_tests: u64,
}

impl Cost {
    fn line(&self, name: &str) -> String {
        format!(
            "{name}: {} clients over {} ticks: down {} bytes (busiest client {}), up {} bytes, \
             largest packet {} bytes, {} relevant in all, {} deferred, {} distance tests",
            self.clients,
            self.ticks,
            self.down_bytes,
            self.down_bytes_busiest,
            self.up_bytes,
            self.largest_packet,
            self.relevant,
            self.deferred,
            self.distance_tests
        )
    }
}

fn measure(movers: &[Mover], players: u64, ticks: u64) -> Cost {
    let owned: Vec<Vec<u64>> = (1..=players).map(|id| vec![id]).collect();
    let owned: Vec<&[u64]> = owned.iter().map(Vec::as_slice).collect();
    let profile = Profile {
        latency_ticks: 3,
        ..Profile::default()
    };
    let mut rig = Rig::new(ServerConfig::default(), profile, &owned, 128);
    rig.check = false;
    let half = ticks / 2;
    for tick in 1..=half {
        rig.step(world_at(movers, tick, u64::MAX));
    }
    let before: Vec<(PeerStats, u64)> = (0..rig.seats.len())
        .map(|seat| (rig.stats(seat), rig.seats[seat].client.stats().bytes_sent))
        .collect();
    for tick in half + 1..=ticks {
        rig.step(world_at(movers, tick, u64::MAX));
    }
    let mut cost = Cost {
        clients: players,
        ticks: ticks - half,
        down_bytes: 0,
        down_bytes_busiest: 0,
        up_bytes: 0,
        largest_packet: 0,
        relevant: 0,
        deferred: 0,
        distance_tests: 0,
    };
    for (seat, (was, up_was)) in before.iter().enumerate() {
        let now = rig.stats(seat);
        let down = now.bytes_sent - was.bytes_sent;
        cost.down_bytes += down;
        cost.down_bytes_busiest = cost.down_bytes_busiest.max(down);
        cost.up_bytes += rig.seats[seat].client.stats().bytes_sent - up_was;
        cost.largest_packet = cost.largest_packet.max(now.largest_packet_bytes);
        cost.relevant += rig.server.relevant(rig.seats[seat].id).unwrap().len() as u64;
        cost.deferred += now.deferred - was.deferred;
        cost.distance_tests += now.distance_tests - was.distance_tests;
    }
    cost
}

/// The bytes of 128 players, pinned. Everything in it is integers and seeds, so the numbers
/// are the same on every run; a change of the protocol moves them, and then they are looked
/// at and pinned again (`docs/design/networking.md`, *As built*).
#[test]
fn the_bytes_of_128_players_are_measured() {
    let players = 128u64;
    let mut rng = Rng::new(9);
    // Spread: the players and 2000 others, half of them walking, over eight kilometres.
    let mut spread = Vec::new();
    for id in 1..=players + 2000 {
        let home = [rng.below(8000) as i64, 0, rng.below(8000) as i64];
        spread.push(if id <= players || id.is_multiple_of(2) {
            Mover::walking(id, home, 50 + (id % 100) as i64, (id % 2) as usize * 2)
        } else {
            Mover::still(id, home)
        });
    }
    // A crowd: the players and 500 others, all walking, within two hundred metres.
    let mut crowd = Vec::new();
    for id in 1..=players + 500 {
        let home = [rng.below(200) as i64, 0, rng.below(200) as i64];
        crowd.push(Mover::walking(
            id,
            home,
            10 + (id % 20) as i64,
            (id % 2) as usize * 2,
        ));
    }
    let report = [
        measure(&spread, players, 600).line("spread"),
        measure(&crowd, players, 600).line("crowd"),
    ]
    .join("\n");
    assert_eq!(report, MEASURED, "\n{report}\n");
}

/// What [`the_bytes_of_128_players_are_measured`] measured.
const MEASURED: &str = "spread: 128 clients over 300 ticks: down 8223256 bytes (busiest client 92739), up 359296 bytes, largest packet 1199 bytes, 11860 relevant in all, 0 deferred, 2214236 distance tests\ncrowd: 128 clients over 300 ticks: down 15281202 bytes (busiest client 119462), up 359296 bytes, largest packet 1199 bytes, 80384 relevant in all, 6863905 deferred, 8038400 distance tests";

/// Step 9: 128 clients and 5000 moving entities in one process. The grid tests a small share
/// of the pairs, every client's packets stay within the budget, and the work of a packet tick
/// is counted and printed for the report.
#[test]
fn a_server_of_128_clients_and_5000_moving_entities_tests_a_tenth_of_the_pairs() {
    let players = 128u64;
    let entities = 5000u64;
    let mut rng = Rng::new(5000);
    // Sixteen kilometres square, every entity walking, the players among them.
    let movers: Vec<Mover> = (1..=entities)
        .map(|id| {
            let home = [rng.below(16_000) as i64, 0, rng.below(16_000) as i64];
            Mover::walking(id, home, 20 + (id % 80) as i64, (id % 2) as usize * 2)
        })
        .collect();
    let owned: Vec<Vec<u64>> = (1..=players).map(|id| vec![id]).collect();
    let owned: Vec<&[u64]> = owned.iter().map(Vec::as_slice).collect();
    let profile = Profile {
        latency_ticks: 3,
        ..Profile::default()
    };
    let config = ServerConfig::default();
    let budget = config.packet_budget_bytes;
    let mut rig = Rig::new(config, profile, &owned, 9);
    rig.check = false;
    let ticks = 300u64;
    let mut busiest = Work::default();
    let (mut tests, mut pairs) = (0u64, 0u64);
    for tick in 1..=ticks {
        rig.step(world_at(&movers, tick, u64::MAX));
        let work = rig.server.work();
        if work.tick == tick {
            assert_eq!(work.clients, players);
            assert_eq!(work.entities, entities);
            assert!(
                work.distance_tests * 10 <= work.all_pairs,
                "tick {tick}: {work:?}"
            );
            tests += work.distance_tests;
            pairs += work.all_pairs;
            if work.distance_tests > busiest.distance_tests {
                busiest = work;
            }
        }
    }
    let mut largest = 0;
    let mut down = 0;
    for seat in 0..rig.seats.len() {
        let stats = rig.stats(seat);
        largest = largest.max(stats.largest_packet_bytes);
        down += stats.bytes_sent;
        // The budget, and a client's own entity on top of it.
        assert!(
            stats.largest_packet_bytes as usize <= budget + 64,
            "seat {seat}: {stats:?}"
        );
    }
    println!(
        "scale: {players} clients, {entities} moving entities, {ticks} ticks: {tests} distance \
         tests of {pairs} pairs ({:.1} %); busiest packet tick {busiest:?}; largest packet \
         {largest} bytes, {:.0} bytes a client a second",
        tests as f64 * 100.0 / pairs as f64,
        down as f64 / players as f64 / (ticks as f64 / 60.0)
    );
}
