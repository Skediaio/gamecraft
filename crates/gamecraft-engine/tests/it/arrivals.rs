//! The `spawned` event (`docs/design/scenarios.md`, *What arrives*): what a command, a trigger
//! or a script places in a running world is said once, about the root, and a trigger or a
//! script answers it after the next tick; what the world holds at the start is not said; the
//! filters `tag`, `prefab` and `who`; a rule that places things whenever things are placed ends;
//! a rollback, a replay and a late join see the same arrivals at the same ticks.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::{example, refuse};
use gamecraft_engine::Session;
use gamecraft_engine::rollback::{PeerPacket, RollbackSettings};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn step(s: &mut Session, ticks: u64) -> Value {
    run(s, "sim.step", json!({"ticks": ticks}))
}

/// The `spawned` events of an answer.
fn arrivals(answer: &Value) -> Vec<Value> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "spawned")
        .cloned()
        .collect()
}

/// What went wrong with the triggers and scripts, as `sim.state` lists it.
fn errors(s: &mut Session) -> String {
    run(s, "sim.state", json!({}))["trigger_errors"].to_string()
}

/// The names of what the slot `box` of `container` holds.
fn held(s: &Session, container: u64) -> Vec<String> {
    let world = s.current_world();
    let container = world.entity(EntityId(container)).unwrap();
    container.container().unwrap().slots[0]
        .items
        .iter()
        .map(|id| world.entity(*id).unwrap().name.clone())
        .collect()
}

/// The example world with the prefabs `crate_a` (a box tagged `arsenal` with the slot `box`, a
/// lid and a handle below it), `frag_a` (an item) and `marker_a` (nothing but a tag).
fn yard() -> Session {
    let mut s = example();
    for prefab in [
        json!({"id": "crate_a", "name": "Crate A", "components": [
                {"type": "tags", "tags": ["arsenal"]},
                {"type": "container", "slots": [{"name": "box"}]}],
            "children": [
                {"name": "Lid", "offset": [0, 1, 0], "components": []},
                {"name": "Handle", "offset": [0, 0.5, 0.5], "components": []}]}),
        json!({"id": "frag_a", "name": "Grenade A", "components": [
                {"type": "item", "mass_kg": 0.4, "volume_l": 0.2, "tags": ["frag"]}]}),
        json!({"id": "marker_a", "name": "Marker A", "components": [
                {"type": "tags", "tags": ["mark"]}]}),
    ] {
        run(&mut s, "prefab.add", prefab);
    }
    s
}

/// The trigger that fills every arsenal crate as it arrives, with two named grenades.
fn fills(s: &mut Session) {
    let put = |n: u32| {
        json!({"command": "inventory.spawn", "params": {"prefab": "frag_a",
            "name": format!("Grenade {n}"), "into": {"container": "$target", "slot": "box"}}})
    };
    run(
        s,
        "trigger.add",
        json!({"id": "fill", "once": false, "when": {"event": "spawned", "tag": "arsenal"},
               "do": [put(1), put(2)]}),
    );
}

fn place_crate(s: &mut Session) -> u64 {
    run(
        s,
        "prefab.spawn",
        json!({"prefab": "crate_a", "position": [3, 0, 3]}),
    )["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_trigger_fills_a_crate_after_the_tick_that_follows_its_arrival() {
    let mut s = yard();
    fills(&mut s);
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 5);
    let id = place_crate(&mut s);
    assert!(held(&s, id).is_empty(), "nothing before the next tick");
    let said = arrivals(&step(&mut s, 1));
    assert_eq!(
        held(&s, id),
        ["Grenade 1", "Grenade 2"],
        "{}",
        errors(&mut s)
    );
    // Once, about the root, with what stands directly below it; the tick it was placed at.
    let children: Vec<u64> = s
        .current_world()
        .entities()
        .filter(|e| e.parent == Some(EntityId(id)))
        .map(|e| e.id.0)
        .collect();
    assert_eq!(children.len(), 2);
    assert_eq!(
        said,
        [
            json!({"tick": 5, "event": "spawned", "target": id, "prefab": "crate_a",
                "children": children})
        ]
    );
    // What the trigger placed is said with the tick after, one rule deep.
    let said = arrivals(&step(&mut s, 1));
    assert_eq!(said.len(), 2);
    assert_eq!(
        (&said[0]["prefab"], &said[0]["depth"], &said[0]["tick"]),
        (&json!("frag_a"), &json!(1), &json!(6))
    );
    assert!(arrivals(&step(&mut s, 30)).is_empty(), "each once");
    // The names it gave are what a command takes the items by.
    let first = run(&mut s, "entity.get", json!({"id": "Grenade 1"}));
    assert_eq!(first["prefab"], "frag_a");
}

#[test]
fn what_stands_there_at_the_start_does_not_arrive_and_what_a_start_rule_places_does() {
    let mut s = yard();
    fills(&mut s);
    let standing = place_crate(&mut s);
    run(
        &mut s,
        "trigger.add",
        json!({"id": "land", "when": {"event": "start"}, "do": [
            {"command": "prefab.spawn", "params": {"prefab": "crate_a", "name": "Landed",
                                                   "position": [6, 0, 6]}}]}),
    );
    let said = arrivals(&run(&mut s, "sim.start", json!({})));
    assert!(said.is_empty(), "{said:?}");
    let said = arrivals(&step(&mut s, 1));
    assert_eq!(said.len(), 1, "{said:?}");
    let landed = s.current_world().find("Landed").unwrap().0;
    assert_eq!(held(&s, landed).len(), 2, "{}", errors(&mut s));
    assert!(held(&s, standing).is_empty());
}

#[test]
fn a_trigger_waits_for_a_tag_a_prefab_and_the_one_it_was_placed_for() {
    let mut s = yard();
    for (id, when) in [
        ("any", json!({"event": "spawned"})),
        ("tagged", json!({"event": "spawned", "tag": "arsenal"})),
        ("item", json!({"event": "spawned", "tag": "frag"})),
        ("made", json!({"event": "spawned", "prefab": "marker_a"})),
        ("for", json!({"event": "spawned", "who": "Scout"})),
    ] {
        run(
            &mut s,
            "trigger.add",
            json!({"id": id, "once": false, "when": when,
                   "do": [{"command": "var.set", "params": {"name": id, "add": 1}}]}),
        );
        run(&mut s, "var.set", json!({"name": id, "value": 0}));
    }
    run(&mut s, "sim.start", json!({}));
    place_crate(&mut s);
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "marker_a", "position": [1, 0, 1], "who": "Scout"}),
    );
    run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "frag_a", "at": [2, 2]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Plain", "position": [4, 0, 4]}),
    );
    // Placed and taken away again before the tick: said, and nobody answers it.
    let gone = place_crate(&mut s);
    run(&mut s, "entity.remove", json!({"id": gone}));
    let said = arrivals(&step(&mut s, 1));
    assert_eq!(said.len(), 5, "{said:?}");
    let scout = s.current_world().find("Scout").unwrap().0;
    assert_eq!(said[1]["who"], json!(scout));
    assert!(said[0].get("who").is_none() && said[3].get("prefab").is_none());
    for (id, times) in [
        ("any", 4),
        ("tagged", 1),
        ("item", 1),
        ("made", 1),
        ("for", 1),
    ] {
        let counted = serde_json::to_value(&s.current_world().vars[id]).unwrap();
        assert_eq!(counted.as_f64(), Some(f64::from(times)), "{id}");
    }
    refuse(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "marker_a", "position": [1, 0, 1], "who": "Crate"}),
        &["`who`", "is no character"],
    );
}

#[test]
fn a_rule_that_is_undone_says_nothing_of_what_it_placed() {
    let mut s = yard();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "half", "when": {"event": "var", "name": "go"}, "do": [
            {"command": "prefab.spawn", "params": {"prefab": "marker_a", "position": [1, 0, 1]}},
            {"command": "entity.remove", "params": {"id": "Nobody"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    let before = s.current_world().entity_count();
    let mut said = arrivals(&step(&mut s, 1));
    said.extend(arrivals(&step(&mut s, 2)));
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(s.current_world().entity_count(), before);
}

/// A trigger that places a marker for every marker placed: one a tick, until the chain is as
/// deep as chains of rules may be, and the refusal says so.
#[test]
fn a_rule_that_answers_itself_ends_at_the_depth_of_every_chain() {
    let mut s = yard();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "again", "once": false, "when": {"event": "spawned", "prefab": "marker_a"},
               "do": [{"command": "prefab.spawn",
                       "params": {"prefab": "marker_a", "position": [1, 0, 1]}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    let before = s.current_world().entity_count();
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "marker_a", "position": [1, 0, 1]}),
    );
    step(&mut s, 100);
    // The one of the command and one of each depth.
    assert_eq!(s.current_world().entity_count() - before, 1 + 32);
    let said = errors(&mut s);
    assert!(said.contains("nest at most 32 deep"), "{said}");
}

/// The same with a script, which reads the arrival it answers as `event`.
#[test]
fn a_script_that_answers_itself_ends_too() {
    let mut s = yard();
    run(
        &mut s,
        "script.add",
        json!({"id": "again", "when": {"event": "spawned", "prefab": "marker_a"},
               "source": r#"emit("prefab.spawn", #{prefab: event.prefab, position: position($target)});"#}),
    );
    run(&mut s, "sim.start", json!({}));
    let before = s.current_world().entity_count();
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "marker_a", "position": [1, 0, 1]}),
    );
    step(&mut s, 100);
    assert_eq!(
        s.current_world().entity_count() - before,
        1 + 32,
        "{}",
        errors(&mut s)
    );
    let said = errors(&mut s);
    assert!(said.contains("nest at most 32 deep"), "{said}");
}

/// Two markers for every marker placed: twice as many every tick, until a tick is full.
#[test]
fn a_rule_that_doubles_what_arrives_places_no_more_than_a_tick_may() {
    let mut s = yard();
    let marker = json!({"command": "prefab.spawn",
                        "params": {"prefab": "marker_a", "position": [1, 0, 1]}});
    run(
        &mut s,
        "trigger.add",
        json!({"id": "twice", "once": false, "when": {"event": "spawned", "prefab": "marker_a"},
               "do": [marker, marker]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "marker_a", "position": [1, 0, 1]}),
    );
    let mut most = 0;
    for _ in 0..13 {
        let before = s.current_world().entity_count();
        step(&mut s, 1);
        most = most.max(s.current_world().entity_count() - before);
    }
    assert_eq!(most, 1024);
    let said = errors(&mut s);
    assert!(
        said.contains("placed 1024 things in this tick") && said.contains("`tag`"),
        "{said}"
    );
}

#[test]
fn a_trigger_names_the_container_of_a_slot_and_nothing_else_below_the_top() {
    let mut s = yard();
    let add = |when: Value, params: Value| {
        json!({"id": "t", "when": when,
               "do": [{"command": "inventory.spawn", "params": params}]})
    };
    refuse(
        &mut s,
        "trigger.add",
        add(
            json!({"event": "spawned"}),
            json!({"prefab": "frag_a", "into": {"container": "Crate", "slot": "$target"}}),
        ),
        &["`$target` inside `into`", "`container` of a slot"],
    );
    // An event without a target has no container to give.
    refuse(
        &mut s,
        "trigger.add",
        add(
            json!({"event": "start"}),
            json!({"prefab": "frag_a", "into": {"container": "$target", "slot": "box"}}),
        ),
        &["`$target` has no value"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "t", "when": {"event": "spawned", "tag": "tag:arsenal"}, "do": []}),
        &["when.tag", "without `tag:`"],
    );
}

#[test]
fn a_journal_with_arrivals_replays_to_the_same_world() {
    let mut s = yard();
    fills(&mut s);
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 3);
    let id = place_crate(&mut s);
    // A save between the arrival and the tick that answers it.
    let save = run(&mut s, "sim.save", json!({}));
    step(&mut s, 5);
    assert_eq!(held(&s, id).len(), 2);
    let hash = s.live().unwrap().state_hash();
    let journal = s.journal().unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.session.current_world(), s.current_world());

    let mut back = yard();
    fills(&mut back);
    run(&mut back, "sim.load", json!({"save": save}));
    assert!(held(&back, id).is_empty());
    step(&mut back, 5);
    assert_eq!(held(&back, id).len(), 2, "{}", errors(&mut back));
    assert_eq!(back.live().unwrap().state_hash(), hash);
}

/// How long a packet is under way between two peers, frames.
const LATENCY: u64 = 7;
/// The tick at which the crate lands.
const LANDS: u64 = 60;

/// A packet under way: the frame it arrives, the peer it goes to and the one it is from.
type UnderWay = (u64, usize, usize, PeerPacket);

/// A frame of the peers: each steps what it may, and its packets are under way.
fn frame(peers: &mut [Session], now: u64, way: &mut Vec<UnderWay>) {
    let (due, later) = std::mem::take(way).into_iter().partition(|p| p.0 <= now);
    *way = later;
    let due: Vec<UnderWay> = due;
    for (_, to, from, packet) in due {
        if let Some(peer) = peers.get_mut(to) {
            peer.rollback_deliver(from, packet);
        }
    }
    for (seat, session) in peers.iter_mut().enumerate() {
        let ticks = 1 + session.rollback().unwrap().catch_up_ticks();
        session.run("sim.step", &json!({"ticks": ticks})).unwrap();
        for (to, packet) in session.rollback_take_outbox() {
            way.push((now + LATENCY, to, seat, packet));
        }
    }
}

/// Two peers whose inputs come late, so that the ticks round the landing are stepped again and
/// again, and a third that joins after it: one crate each, filled in the same tick, and one
/// hash. The late one is told of nothing that happened before it came but by the replay.
#[test]
fn peers_that_roll_back_and_one_that_joins_late_see_the_same_arrivals() {
    let mut world = {
        let mut s = yard();
        fills(&mut s);
        run(
            &mut s,
            "trigger.add",
            json!({"id": "land", "when": {"event": "time", "at_s": LANDS as f64 / 60.0}, "do": [
                {"command": "prefab.spawn", "params": {"prefab": "crate_a", "name": "Landed",
                                                       "position": [6, 0, 6]}}]}),
        );
        for name in ["Bob", "Cyd"] {
            run(
                &mut s,
                "entity.add",
                json!({"name": name, "at": [-6, if name == "Bob" { 2 } else { 5 }],
                       "components": [{"type": "character"}]}),
            );
        }
        s.document().clone()
    };
    world.scripts.clear();
    let [ann, bob, cyd] = ["Scout", "Bob", "Cyd"].map(|n| world.find(n).unwrap());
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
    for peer in &mut peers {
        peer.rollback_peer_left(2).unwrap();
    }
    let mut way = Vec::new();
    let mut now = 0;
    while peers[0].rollback().unwrap().confirmed_tick() < Some(LANDS + 30) {
        for (seat, id) in [(0, ann), (1, bob)] {
            // Turns about every few ticks: no peer can foresee the other's.
            let forward = if (now + seat as u64) % 5 < 2 {
                1.0
            } else {
                -1.0
            };
            let input = json!({"entity": id.0, "forward": forward});
            peers[seat].run("sim.input", &input).unwrap();
        }
        frame(&mut peers, now, &mut way);
        now += 1;
        assert!(now < 1000, "the peers do not get there");
    }
    for peer in &peers {
        let stats = peer.rollback().unwrap().stats();
        assert!(stats.rollbacks > 0, "the peers never rolled back");
        assert!(stats.hash_matched > 0);
        assert!(peer.rollback().unwrap().desync().is_none());
    }
    // One crate and what the one trigger put in it, however often the tick was stepped.
    let filled = |s: &Session| {
        let world = s.current_world();
        let crates = world.entities().filter(|e| e.name == "Landed").count();
        let grenades = world
            .entities()
            .filter(|e| e.prefab.as_deref() == Some("frag_a"))
            .count();
        (crates, grenades, held(s, world.find("Landed").unwrap().0))
    };
    let two = vec!["Grenade 1".to_owned(), "Grenade 2".to_owned()];
    for peer in &peers {
        assert_eq!(filled(peer), (1, 2, two.clone()));
    }

    let head = peers[0].rollback().unwrap().confirmed().unwrap();
    let mut late = playing();
    late.join_rollback(settings, 2, Some(vec![cyd])).unwrap();
    late.rollback_peer_joined(0, Some(vec![ann])).unwrap();
    late.rollback_peer_joined(1, Some(vec![bob])).unwrap();
    late.rollback_catch_up(peers[0].rollback().unwrap().log_since(0), head)
        .expect("the replay ends on the hash it was told");
    assert_eq!(late.live().unwrap().state_hash(), head.hash);
    assert_eq!(filled(&late), (1, 2, two));
}
