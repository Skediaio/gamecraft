//! The floor of the world is in the state (`gamecraft_sim::FALL_FLOOR_M`,
//! `docs/design/physics.md`, *The edge of the world*): a crate pushed over the edge stops
//! there in the tick it passes it, and that tick is the same in a run that was saved and
//! loaded, undone and done again, and replayed by a late joiner.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_sim::FALL_FLOOR_M;
use gamecraft_world::EntityId;
use gamecraft_world::World;
use serde_json::{Value, json};

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn hash(s: &Session) -> String {
    ok(&mut { s }.clone(), "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A flat terrain of 64 m with a crate 3 m inside its east edge, and two characters far
/// from it (a session of peers gives every seat a character).
fn the_edge() -> Session {
    let mut s = Session::new(World::new("The edge", 7));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [29, 0.5], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 120}]}),
    );
    for (name, at) in [("Ann", [-20, 0]), ("Bob", [-22, 0])] {
        ok(
            &mut s,
            "entity.add",
            json!({"name": name, "at": at, "components": [
                {"type": "character"}, {"type": "health", "max": 100, "current": 100}]}),
        );
    }
    s
}

fn push(s: &mut Session) {
    ok(
        s,
        "body.impulse",
        json!({"entity": "Crate", "impulse_ns": [6000, 0, 0], "torque_nms": [0, 0, 0]}),
    );
}

/// Where the crate is.
fn at(s: &Session) -> [f64; 3] {
    let e = ok(&mut { s }.clone(), "entity.get", json!({"id": "Crate"}));
    e.pointer("/entity/position")
        .or_else(|| e.get("position"))
        .and_then(Value::as_array)
        .map(|a| {
            [
                a[0].as_f64().unwrap(),
                a[1].as_f64().unwrap(),
                a[2].as_f64().unwrap(),
            ]
        })
        .unwrap_or([f64::NAN; 3])
}

/// Whether the crate stands at the floor: its middle within 2 m over `FALL_FLOOR_M`.
fn at_the_floor(y: f64) -> bool {
    (FALL_FLOOR_M..FALL_FLOOR_M + 2.0).contains(&y)
}

/// Steps `ticks` and returns the hashes of every tick.
fn hashes(s: &mut Session, ticks: u64) -> Vec<String> {
    (0..ticks)
        .map(|_| {
            ok(s, "sim.step", json!({"ticks": 1}));
            hash(s)
        })
        .collect()
}

/// The id of the entity called `name`.
fn named(s: &mut Session, name: &str) -> EntityId {
    let found = ok(s, "entity.find", json!({"name": name}));
    serde_json::from_value(found["entities"][0]["id"].clone()).unwrap()
}

/// Saved while the crate falls and loaded again, the crate stops on the same tick and the
/// run ends on the same hash as the one that went through.
#[test]
fn a_save_made_while_the_crate_falls_loads_on_the_same_tick_and_hash() {
    let mut through = the_edge();
    ok(&mut through, "sim.start", json!({}));
    ok(&mut through, "sim.step", json!({"ticks": 5}));
    push(&mut through);
    // Saved while it falls: over the edge and well on its way down.
    let mut falling = [0.0; 3];
    for _ in 0..60 * 20 {
        hashes(&mut through, 1);
        falling = at(&through);
        if falling[1] < -50.0 {
            break;
        }
    }
    println!("saved with the crate at {falling:?}");
    assert!(falling[1] < -50.0, "{falling:?}: it is falling");
    let save = ok(&mut through, "sim.save", json!({}));
    let mut expected = Vec::new();
    for _ in 0..60 * 60 * 2 {
        ok(&mut through, "sim.step", json!({"ticks": 1}));
        expected.push(hash(&through));
        if at_the_floor(at(&through)[1]) {
            break;
        }
    }
    let stopped = at(&through);
    println!(
        "through: stopped {} ticks after the save at {stopped:?}",
        expected.len()
    );
    assert!(at_the_floor(stopped[1]), "{stopped:?}");

    let mut loaded = Session::new(World::new("The edge", 7));
    ok(&mut loaded, "sim.load", json!({"save": save}));
    let got = hashes(&mut loaded, expected.len() as u64);
    assert_eq!(got, expected, "every tick after the load, to the stop");
    assert_eq!(at(&loaded), stopped);
    // And on: nothing moves, the hashes go on the same.
    let on = hashes(&mut through, 120);
    assert_eq!(hashes(&mut loaded, 120), on);
}

/// Undo takes the push back and the crate is where it was; done again, the run is the same
/// to the bit, the stop included. Of a running world the way back is the turn the journal
/// keeps: stop (keep), undo, start.
#[test]
fn undo_takes_the_push_back_and_doing_it_again_is_the_same() {
    let mut s = the_edge();
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    push(&mut s);
    let first = hashes(&mut s, 60 * 30);
    let stopped = at(&s);
    assert!(at_the_floor(stopped[1]), "{stopped:?}");
    ok(&mut s, "sim.stop", json!({"keep": true}));
    let r = s.undo();
    println!("undo after the stop: {r:?}");
    assert!(r.is_ok(), "{r:?}");
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    push(&mut s);
    let again = hashes(&mut s, 60 * 30);
    assert_eq!(again, first, "the same run to the bit");
}

/// A frame of the two peers: each steps a tick unless it waits for the other, and its
/// packets reach the other at once.
fn frame(peers: &mut [Session]) {
    for seat in 0..2 {
        let session = &mut peers[seat];
        let next = session.rollback().unwrap().tick() + 1;
        let ticks = u64::from(session.rollback().unwrap().waiting_for(next).is_empty());
        session.run("sim.step", &json!({"ticks": ticks})).unwrap();
        let outbox = session.rollback_take_outbox();
        for (to, packet) in outbox {
            if let Some(other) = peers.get_mut(to) {
                other.rollback_deliver(seat, packet);
            }
        }
    }
}

/// Two peers and a late joiner: the crate stops on the same tick for the joiner, which
/// replays the inputs from tick 0 as for the peers that played it, and all end on one hash.
/// The crate is put over the edge by the document, for a session of peers exchanges input
/// records only: no command of the host moves a body there.
#[test]
fn a_late_joiner_sees_the_crate_stop_on_the_same_tick_and_hash() {
    let settings = RollbackSettings {
        peers: 2,
        ..RollbackSettings::default()
    };
    let playing = || {
        let mut session = the_edge();
        // Over the edge already: a metre beyond it, and nothing under it.
        ok(
            &mut session,
            "entity.set",
            json!({"id": "Crate", "position": [33.0, 0.5, 0.0]}),
        );
        session.run("sim.start", &Value::Null).unwrap();
        session
    };
    let mut peers = vec![playing(), playing()];
    let ann = named(&mut peers[0], "Ann");
    let bob = named(&mut peers[0], "Bob");
    peers[0].open_rollback(settings, Some(vec![ann])).unwrap();
    peers[1]
        .join_rollback(settings, 1, Some(vec![bob]))
        .unwrap();
    peers[0].rollback_peer_joined(1, Some(vec![bob])).unwrap();
    peers[1].rollback_peer_joined(0, Some(vec![ann])).unwrap();
    // Frames until the crate has stood at the floor for three ticks.
    let mut frames = 0;
    let mut same = 0;
    let mut last = at(&peers[0]);
    loop {
        frames += 1;
        assert!(frames < 60 * 60, "the crate never stopped");
        frame(&mut peers);
        let now = at(&peers[0]);
        same = if now == last { same + 1 } else { 0 };
        last = now;
        if same >= 3 && at_the_floor(now[1]) {
            break;
        }
    }
    let stopped = at(&peers[0]);
    println!("peers: the crate stopped at {stopped:?} after {frames} frames");
    assert!(peers[0].rollback().unwrap().desync().is_none());
    // On until a tick after the stop is confirmed for good.
    let mut head = None;
    for _ in 0..600 {
        if let Some(h) = peers[0].rollback().unwrap().confirmed()
            && h.tick + 2 >= peers[0].live().unwrap().tick()
            && h.tick >= frames as u64
        {
            head = Some(h);
            break;
        }
        frame(&mut peers);
    }
    let head = head.expect("a confirmed tick after the stop");
    let mut late = playing();
    late.join_rollback(settings, 1, Some(vec![bob])).unwrap();
    late.rollback_peer_joined(0, Some(vec![ann])).unwrap();
    late.rollback_catch_up(peers[0].rollback().unwrap().log_since(0), head)
        .expect("the replay ends on the hash it was told");
    let y = at(&late)[1];
    println!(
        "late joiner at tick {}: the crate at {:?}, the head's hash",
        late.live().unwrap().tick(),
        at(&late)
    );
    assert_eq!(late.live().unwrap().state_hash(), head.hash);
    assert!(at_the_floor(y), "stopped there too: {y}");
    // The other peer too.
    assert_eq!(
        peers[1].live().unwrap().state_hash(),
        peers[0].live().unwrap().state_hash()
    );
    assert!(peers[1].rollback().unwrap().desync().is_none());
    assert!(at_the_floor(at(&peers[1])[1]));
}

/// A trigger on `came_to_floor` waits for the crate by name, counts once, and gets the
/// entity as `$target`; the game master's overview shows the event among the recent ones.
#[test]
fn a_trigger_on_came_to_floor_counts_once_for_the_crate() {
    let mut s = the_edge();
    ok(
        &mut s,
        "var.set",
        json!({"name": "at_the_floor", "value": 0}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({
            "id": "fell_off",
            "once": false,
            "when": {"event": "came_to_floor", "target": "Crate"},
            "do": [{"command": "var.set", "params": {"name": "at_the_floor", "add": 1}}]
        }),
    );
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    push(&mut s);
    let mut said = Vec::new();
    for _ in 0..60 * 60 {
        let step = ok(&mut s, "sim.step", json!({"ticks": 1}));
        for event in step["events"].as_array().unwrap() {
            if event["event"] == "came_to_floor" {
                said.push(event.clone());
            }
        }
        if !said.is_empty() {
            break;
        }
    }
    assert_eq!(said.len(), 1, "{said:?}");
    let crate_id = named(&mut s, "Crate");
    assert_eq!(said[0]["target"], json!(crate_id), "{said:?}");
    let y = said[0]["position"][1].as_f64().unwrap();
    assert!(at_the_floor(y), "{said:?}");
    ok(&mut s, "sim.step", json!({"ticks": 10}));
    let counted = s.current_world().vars["at_the_floor"].clone();
    let overview = ok(&mut s, "gm.overview", json!({}));
    let recent: Vec<String> = overview["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e["event"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    assert!(recent.contains(&"came_to_floor".to_owned()), "{recent:?}");
    println!("the trigger counted {counted:?}; said {said:?}");
    assert_eq!(counted, gamecraft_world::VarValue::Number(1.0));
}

/// Saved with the crate at the floor, loaded, it goes on with the same hashes and says the
/// floor no more. A kept world started again: the crate is a body of the document at its place
/// above the floor, so it falls the few metres and is said to come to the floor once more.
#[test]
fn a_save_made_after_the_stop_loads_on_the_same_hashes_and_says_no_more() {
    let mut through = the_edge();
    ok(&mut through, "sim.start", json!({}));
    ok(&mut through, "sim.step", json!({"ticks": 5}));
    push(&mut through);
    let mut said = 0;
    for _ in 0..60 * 60 {
        let step = ok(&mut through, "sim.step", json!({"ticks": 1}));
        said += step["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["event"] == "came_to_floor")
            .count();
        if said == 1 {
            break;
        }
    }
    assert_eq!(said, 1, "said once while it fell");
    assert!(at_the_floor(at(&through)[1]));
    ok(&mut through, "sim.step", json!({"ticks": 30}));
    let save = ok(&mut through, "sim.save", json!({}));
    let stopped = at(&through);
    // The hash moves with the clock every tick; what must not move is the crate.
    let expected = hashes(&mut through, 120);

    // A load is a replay of the journal from tick 0: the crate stops again in the replay,
    // and that play says it once more, as a new play does. After it, no more.
    let mut loaded = Session::new(World::new("The edge", 7));
    ok(&mut loaded, "sim.load", json!({"save": save}));
    let mut again = 0;
    let mut got = Vec::new();
    for _ in 0..120 {
        let step = ok(&mut loaded, "sim.step", json!({"ticks": 1}));
        again += step["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["event"] == "came_to_floor")
            .count();
        got.push(hash(&loaded));
    }
    assert_eq!(got, expected, "the same 120 hashes after the load");
    assert_eq!(at(&loaded), stopped);
    let state = ok(&mut loaded, "gm.overview", json!({}));
    let in_recent = state["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "came_to_floor")
        .count();
    println!(
        "saved at {stopped:?}; after the load said {again} in its 120 ticks, {in_recent} in the \
         recent ones (the replay's); hash {}",
        got[0]
    );
    assert_eq!(again, 0, "said no more after the load");
    assert_eq!(
        in_recent, 1,
        "the replay said it once, as the play it repeats"
    );

    // A kept world, started again: the document has the crate where it stopped, a body
    // without the list, so it falls its box's height and is said once more.
    ok(&mut through, "sim.stop", json!({"keep": true}));
    ok(&mut through, "sim.start", json!({}));
    let mut said_again = 0;
    let mut lowest = f64::INFINITY;
    for _ in 0..600 {
        let step = ok(&mut through, "sim.step", json!({"ticks": 1}));
        said_again += step["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["event"] == "came_to_floor")
            .count();
        let y = at(&through)[1];
        lowest = lowest.min(y);
        if said_again > 0 {
            break;
        }
    }
    let place = at(&through);
    println!(
        "started again from the kept world: said {said_again} more, at {place:?} (its lowest \
         {lowest:?})"
    );
    assert_eq!(said_again, 1, "a new play says it once more");
    assert!(at_the_floor(place[1]), "{place:?}");
    assert!(
        place[1] <= stopped[1] + 1e-9,
        "{place:?} not above where it stopped: {stopped:?}"
    );
}
