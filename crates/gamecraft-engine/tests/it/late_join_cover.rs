//! A peer that joins a fight late, while men wait their turn to look for cover: whose turn it
//! is, is state of the simulation, so the joiner's replay stands on the same turns and both go
//! on to one hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gamecraft_engine::Session;
use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher, Shape,
    ShapeKind, Terrain, TerrainSource, World,
};
use serde_json::{Value, json};

fn soldier(world: &mut World, name: String, at: [f64; 2], yaw_deg: f64, team: &str) -> EntityId {
    world
        .add_entity(EntityDraft {
            name,
            position: [at[0], 0.0, at[1]],
            rotation_y_deg: yaw_deg,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health {
                    max: 1e6,
                    current: 1e6,
                    ..Health::default()
                }),
                Component::Launcher(Launcher {
                    muzzle_velocity_mps: 900.0,
                    mass_kg: 0.004,
                    rate_s: 0.5,
                    magazine: 30,
                    muzzle_height_m: 1.5,
                    max_flight_s: 5.0,
                    sound_range_m: 400.0,
                    ..Launcher::default()
                }),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Guard,
                    team: team.into(),
                    reaction_s: 0.6,
                    spot_time_s: 1.0,
                    view_range_m: 200.0,
                    engage_range_m: 150.0,
                    calm_s: 60.0,
                    cover_search_m: if team == "red" { 12.0 } else { 0.0 },
                    ..Behaviour::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Twenty-four reds among nine walls that nine blues open fire on, and three players who
/// stand far behind them. The world, the reds, the players.
fn fight() -> (World, Vec<EntityId>, [EntityId; 3]) {
    let mut world = World::new("late", 1);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.time_of_day_h = 12.0;
    let players = [("Ann", 0.0), ("Bob", 3.0), ("Cyd", 6.0)].map(|(name, x)| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 200.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap()
    });
    for i in 0..9 {
        let (size, z) = match i % 3 {
            0 => ([6.0, 1.0, 0.4], -4.0),
            1 => ([5.0, 4.0, 5.0], -7.0),
            _ => ([3.0, 1.9, 0.5], 6.0),
        };
        world
            .add_entity(EntityDraft {
                position: [-48.0 + 12.0 * f64::from(i), 0.0, z],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let reds = (0..24)
        .map(|i| {
            let at = [-46.0 + 4.0 * f64::from(i), 4.0 * f64::from(i % 3)];
            soldier(&mut world, format!("red {i}"), at, 0.0, "red")
        })
        .collect();
    for i in 0..9 {
        let at = [-45.0 + 10.0 * f64::from(i), -70.0];
        soldier(&mut world, format!("blue {i}"), at, 180.0, "blue");
    }
    (world, reds, players)
}

/// Who waits his turn, and since when.
fn waiting(session: &Session, reds: &[EntityId]) -> Vec<(EntityId, u64)> {
    let sim = session.live().unwrap();
    reds.iter()
        .filter_map(|&id| Some((id, sim.ai(id)?.cover_waits_since?)))
        .collect()
}

/// A frame of the sessions, peer by peer: each steps a tick, and those it is behind the others
/// by (a late joiner), none beyond `until` and none while it waits for another. Its packets are
/// there for the others at once.
fn frame(peers: &mut [Session], until: u64) {
    for seat in 0..peers.len() {
        let session = &mut peers[seat];
        let rollback = session.rollback().unwrap();
        let next = rollback.tick() + 1;
        let ticks = if next <= until && rollback.waiting_for(next).is_empty() {
            1 + rollback.catch_up_ticks()
        } else {
            0
        };
        session.run("sim.step", &json!({"ticks": ticks})).unwrap();
        for (to, packet) in session.rollback_take_outbox() {
            if let Some(other) = peers.get_mut(to) {
                other.rollback_deliver(seat, packet);
            }
        }
    }
}

#[test]
fn a_peer_that_joins_while_men_wait_their_turn_for_cover_stands_on_the_same_turns() {
    let (world, reds, [ann, bob, cyd]) = fight();
    let settings = RollbackSettings {
        peers: 3,
        ..RollbackSettings::default()
    };
    let playing = || {
        let mut session = Session::new(world.clone());
        session.run("sim.start", &Value::Null).unwrap();
        session
    };
    let mut peers = vec![playing(), playing()];
    peers[0].open_rollback(settings, Some(vec![ann])).unwrap();
    peers[1]
        .join_rollback(settings, 1, Some(vec![bob]))
        .unwrap();
    peers[0].rollback_peer_joined(1, Some(vec![bob])).unwrap();
    peers[1].rollback_peer_joined(0, Some(vec![ann])).unwrap();
    // Nobody waits for the seat that is empty at the start.
    for peer in &mut peers {
        peer.rollback_peer_left(2).unwrap();
    }
    // The two play, one of them walking, until men wait their turn at a tick both know for
    // good. The turns at each tick, as the first stepped it.
    let mut turns = vec![Vec::new()];
    let head = loop {
        let tick = turns.len();
        assert!(tick < 60 * 10, "nobody waits");
        let input = json!({"entity": ann.0, "forward": 1.0, "run": tick % 7 == 0});
        peers[0].run("sim.input", &input).unwrap();
        frame(&mut peers, u64::MAX);
        assert_eq!(peers[0].rollback().unwrap().tick(), tick as u64);
        turns.push(waiting(&peers[0], &reds));
        if let Some(head) = peers[0].rollback().unwrap().confirmed()
            && turns[head.tick as usize].len() > 1
        {
            break head;
        }
    };

    let mut late = playing();
    late.join_rollback(settings, 2, Some(vec![cyd])).unwrap();
    late.rollback_peer_joined(0, Some(vec![ann])).unwrap();
    late.rollback_peer_joined(1, Some(vec![bob])).unwrap();
    late.rollback_catch_up(peers[0].rollback().unwrap().log_since(0), head)
        .expect("the replay ends on the hash it was told");
    assert_eq!(late.live().unwrap().state_hash(), head.hash);
    assert_eq!(
        waiting(&late, &reds),
        turns[head.tick as usize],
        "the same men wait, since the same ticks"
    );
    for peer in &mut peers {
        peer.rollback_peer_joined(2, Some(vec![cyd])).unwrap();
        peer.rollback_known_through(2, head.tick).unwrap();
    }
    peers.push(late);

    // All three go on.
    let end = peers[0].rollback().unwrap().tick() + 120;
    for _ in 0..1000 {
        frame(&mut peers, end);
        let confirmed = |s: &Session| s.rollback().unwrap().confirmed_tick();
        if peers.iter().all(|s| confirmed(s) == Some(end)) {
            break;
        }
    }
    for (seat, session) in peers.iter().enumerate() {
        let rollback = session.rollback().unwrap();
        assert_eq!(rollback.tick(), end, "peer {seat}");
        assert_eq!(rollback.confirmed_tick(), Some(end), "peer {seat}");
        assert!(rollback.desync().is_none(), "peer {seat}");
        assert_eq!(
            session.live().unwrap().state_hash(),
            peers[0].live().unwrap().state_hash(),
            "peer {seat}"
        );
    }
}

/// Sixty men, twenty-seven of them and two walls placed by the triggers of the start: the start
/// one command at a time and the start in one go give one fight, tick by tick, while men wait
/// their turn for cover. What a man remembers of what blocked his last look is no state, and
/// nothing of a half begun start stays in it.
#[test]
fn a_start_in_slices_gives_sixty_men_the_fight_of_a_start_in_one_go() {
    let (mut world, mut reds, _) = fight();
    // The twenty-seven, in the document first: their components are what the triggers give.
    let mut placed = Vec::new();
    for i in 0..27 {
        let at = [-52.0 + 4.0 * f64::from(i), 14.0 + 3.0 * f64::from(i % 2)];
        let id = soldier(&mut world, format!("late {i}"), at, 0.0, "red");
        let e = world.entity(id).unwrap();
        placed.push(json!({"command": "entity.add", "params": {"name": e.name,
            "position": e.position, "components": e.components}}));
        world.remove_entity(id).unwrap();
    }
    for x in [-20.0, 20.0] {
        placed.push(
            json!({"command": "entity.add", "params": {"name": format!("wall {x}"),
            "position": [x, 0.0, 10.0], "components": [
                {"type": "shape", "kind": "box", "size": [8.0, 1.2, 0.4]}]}}),
        );
    }
    let session = || {
        let mut s = Session::new(world.clone());
        for (i, some) in placed.chunks(10).enumerate() {
            s.run(
                "trigger.add",
                &json!({"id": format!("wave {i}"), "when": {"event": "start"}, "do": some}),
            )
            .unwrap();
        }
        s
    };
    let mut whole = session();
    whole.run("sim.start", &Value::Null).unwrap();
    let mut sliced = session();
    sliced.start_begin().unwrap();
    let mut slices = 0;
    while sliced.start_some(&mut || false).is_none() {
        slices += 1;
        // What a window does between two slices: it asks of the world shown.
        assert!(sliced.current_world().entity_count() > 0);
    }
    assert!(slices >= placed.len(), "{slices} slices");
    let men = |s: &Session| {
        let world = s.current_world();
        world.entities().filter(|e| e.behaviour().is_some()).count()
    };
    assert_eq!((men(&whole), men(&sliced)), (60, 60));
    reds.extend(
        whole
            .current_world()
            .entities()
            .filter(|e| e.name.starts_with("late "))
            .map(|e| e.id),
    );
    let mut waited = 0;
    for tick in 0..240 {
        let hash = |s: &Session| s.live().unwrap().state_hash();
        assert_eq!(hash(&sliced), hash(&whole), "tick {tick}");
        assert_eq!(waiting(&sliced, &reds), waiting(&whole, &reds));
        waited += waiting(&whole, &reds).len();
        for s in [&mut whole, &mut sliced] {
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
    }
    assert!(waited > 0, "nobody waited his turn: the budget was not met");
}
