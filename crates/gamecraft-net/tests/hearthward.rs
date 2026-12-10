//! The networked example, `examples/hearthward`, played to its end over the loopback
//! (`docs/design/networking.md`, step 10): a server runs the example's world for a game master
//! and two keepers, every link with latency, jitter, loss and duplicates. Each seat follows
//! the plan of `examples/hearthward/plans/` against what its own client shows: the warden
//! sets the ember down, the first keeper takes it with `body.pick_up` (a player's own command,
//! checked against its seat), carries it to the handing stone and puts it down, the second
//! keeper takes it on and carries it into the hearth, whose trigger ends the round.
//!
//! Its oracles: the round is won on the server, and every client's world says so (the
//! scenario's variables and objectives travel with the document); every replica a client holds
//! is the server's of its tick; a keeper's command for the other's character, or for the body
//! the other holds, is refused by a sentence; and the server's journal replays to its hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use gamecraft_engine::Session;
use gamecraft_net::{
    ClientId, ClientState, Event, Hello, Link, Loopback, NetClient, NetServer, Notice, Plan,
    Profile, Replica, Role, ServerConfig, SessionConfig, capture,
};
use gamecraft_world::{EntityId, ObjectiveStatus, VarValue, World};
use serde_json::{Value, json};

const FINGERPRINT: u64 = 0x4ea7_4ba5_d000;
const ENGINE: &str = "test-engine";
/// How far ahead of the server's tick a client stamps its input.
const LEAD: u64 = 10;
/// The longest the round may take here, ticks: the example's own clock is two minutes.
const MAX_TICKS: u64 = 7200;

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hearthward")
}

fn world() -> World {
    let text = std::fs::read_to_string(example().join("world.gamecraft")).unwrap();
    World::from_json(&text).unwrap()
}

fn plan(name: &str) -> Plan {
    let path = example().join("plans").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap();
    Plan::from_json(&serde_json::from_str(&text).unwrap()).unwrap()
}

fn lossy() -> Profile {
    Profile {
        latency_ticks: 3,
        jitter_ticks: 2,
        loss_per_mille: 100,
        duplicate_per_mille: 50,
    }
}

struct Peer {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
    plan: Plan,
    /// Every message the server showed this seat, as it came.
    notices: Vec<Notice>,
}

struct Host {
    session: Session,
    net: NetServer,
    /// The server's replicas of every tick.
    history: BTreeMap<u64, BTreeMap<EntityId, Replica>>,
    /// The messages the session showed so far: the key of each (empty for its own words)
    /// and its words, in their order.
    shown: Vec<(String, String)>,
    /// The newest message the session showed.
    message_seq: u64,
}

impl Host {
    fn new(world: World) -> Host {
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).unwrap();
        let config = SessionConfig {
            fingerprint: FINGERPRINT,
            engine: ENGINE.to_string(),
            open_game_master: true,
            ..SessionConfig::default()
        };
        let net = NetServer::new(config, ServerConfig::default(), session.document()).unwrap();
        let history = BTreeMap::from([(0, capture(session.live().unwrap()))]);
        Host {
            session,
            net,
            history,
            shown: Vec::new(),
            message_seq: 0,
        }
    }

    fn var(&self, name: &str) -> Option<VarValue> {
        self.session.current_world().vars.get(name).cloned()
    }

    fn objective(world: &World) -> ObjectiveStatus {
        world
            .objectives
            .iter()
            .find(|o| o.id == "hearth")
            .map(|o| o.status)
            .unwrap()
    }
}

fn peer(conn: u32, name: &str, role: Role, plan_name: &str, world: &World) -> Peer {
    let hello = Hello {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        target: "native".to_string(),
        name: name.to_string(),
        role,
        token: 0,
    };
    Peer {
        conn: ClientId(conn),
        client: NetClient::new(hello, world.clone()).unwrap(),
        down: Loopback::new(lossy(), u64::from(conn) * 7),
        up: Loopback::new(lossy(), u64::from(conn) * 7 + 100),
        plan: plan(plan_name),
        notices: Vec::new(),
    }
}

/// The character a peer plays, once seated.
fn own(peer: &Peer) -> Option<EntityId> {
    peer.client.welcome().and_then(|w| w.owned.first().copied())
}

/// One tick of the server and its clients; `extra` may send a client's own requests.
fn tick(
    host: &mut Host,
    peers: &mut [Peer],
    now: u64,
    mut extra: impl FnMut(usize, &mut NetClient),
) {
    for peer in peers.iter_mut() {
        while let Some(frame) = peer.up.receive(now) {
            host.net
                .receive(now, peer.conn, &frame, host.session.current_world())
                .unwrap();
        }
    }
    for event in host.net.run_requests(now, &mut host.session) {
        assert!(!matches!(event, Event::Request { .. }));
    }
    for (_, entity, input) in host.net.take_inputs(now) {
        let mut params = input;
        params.insert("entity".to_string(), json!(entity.0));
        host.session
            .run("sim.input", &Value::Object(params))
            .unwrap();
    }
    host.session.run("sim.step", &json!({"ticks": 1})).unwrap();
    // The messages the step showed (a trigger's, a script's), as the server's host does.
    host.net.note_messages(now, &host.session);
    for message in host.session.messages_since(host.message_seq) {
        host.message_seq = message.seq;
        let key = message
            .by_key
            .as_ref()
            .map(|keyed| keyed.key.clone())
            .unwrap_or_default();
        host.shown.push((key, message.text));
    }
    let replicas = capture(host.session.live().unwrap());
    host.history.insert(now, replicas.clone());
    host.net.note_owners(now, host.session.live().unwrap());
    for (conn, frame) in host.net.send(now, host.session.current_world(), &replicas) {
        if let Some(peer) = peers.iter_mut().find(|peer| peer.conn == conn) {
            peer.down.send(now, frame).unwrap();
        }
    }
    for (index, peer) in peers.iter_mut().enumerate() {
        while let Some(frame) = peer.down.receive(now) {
            peer.client.receive(&frame).unwrap();
        }
        peer.notices.extend(peer.client.take_notices());
        extra(index, &mut peer.client);
        let input = peer.plan.tick(now, &mut peer.client).unwrap();
        let stamped = input.as_ref().map(|input| (now + LEAD, input));
        for frame in peer.client.send(now, stamped).unwrap() {
            peer.up.send(now, frame).unwrap();
        }
    }
}

/// Hearthward over lossy links: a game master places the ember, the first keeper takes it and
/// hands it on at the handing stone, the second carries it into the hearth, and the round is
/// won on the server and on every client.
#[test]
fn hearthward_is_played_to_its_end_by_a_warden_and_two_keepers_over_lossy_links() {
    let world = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role, plan_name)) in [
        ("ana", Role::Player, "first-keeper"),
        ("bo", Role::Player, "second-keeper"),
        ("warden", Role::GameMaster, "warden"),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        peers.push(peer(conn, name, role, plan_name, &world));
    }

    // The keepers' commands for what is not theirs, sent while the first keeper carries the
    // ember: refused by the server, each with its sentence.
    let mut tried = false;
    let mut refusals: Vec<u64> = Vec::new();
    let mut end = None;
    for now in 1..=MAX_TICKS {
        let first = own(&peers[0]);
        let carrying = first
            .and_then(|first| host.session.live()?.holding(first))
            .is_some();
        tick(&mut host, &mut peers, now, |index, client| {
            if index == 1 && carrying && !tried && client.state() == ClientState::Seated {
                tried = true;
                let first = first.unwrap();
                refusals.push(
                    client
                        .request("body.pick_up", json!({"entity": "Ember", "by": first.0}))
                        .unwrap(),
                );
                refusals.push(
                    client
                        .request("body.put_down", json!({"entity": "Ember"}))
                        .unwrap(),
                );
            }
        });
        if Host::objective(host.session.current_world()) != ObjectiveStatus::Open
            && peers
                .iter()
                .all(|p| p.plan.done() || p.plan.failed().is_some())
        {
            end = Some(now);
            break;
        }
    }
    let plans: Vec<Value> = peers.iter().map(|p| p.plan.state_json()).collect();
    for peer in &peers {
        assert!(peer.plan.failed().is_none(), "{plans:#?}");
        assert!(peer.plan.done(), "{plans:#?}");
    }
    let end = end.expect("the round ended");
    // The plans are done: on a few ticks more, so that what the last ones sent arrives.
    for now in end + 1..=end + 30 {
        tick(&mut host, &mut peers, now, |_, _| {});
    }
    let second = own(&peers[1]).unwrap();
    println!("hearthward: the round ended at tick {end}");

    // Won on the server: the second keeper carried it in, after one hand-off.
    let server_world = host.session.current_world();
    assert_eq!(Host::objective(server_world), ObjectiveStatus::Done);
    assert_eq!(host.var("phase"), Some(VarValue::Number(3.0)));
    assert_eq!(host.var("passes"), Some(VarValue::Number(1.0)));
    assert_eq!(
        host.var("carrier"),
        Some(VarValue::Text(second.0.to_string()))
    );
    let ember = server_world.find("Ember").unwrap();
    assert_eq!(
        host.session.live().unwrap().holder_of(ember),
        Some(second),
        "the second keeper holds the ember in the hearth"
    );
    let journal = host.session.journal().unwrap();
    let ran: Vec<&str> = journal
        .entries
        .iter()
        .map(|e| e.command.as_str())
        .filter(|c| c.starts_with("body.") || *c == "entity.add")
        .collect();
    assert_eq!(
        ran,
        [
            "entity.add",
            "body.pick_up",
            "body.put_down",
            "body.pick_up"
        ],
        "{ran:?}"
    );

    // The refusals name the command, the seat and why.
    let bo_seat = peers[1].client.welcome().unwrap().seat;
    let state = host.net.state_json(end);
    let bo_state = state["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == bo_seat)
        .unwrap();
    assert_eq!(refusals.len(), 2);
    assert!(
        bo_state["refused_requests"].as_u64().unwrap() >= 2,
        "{bo_state}"
    );

    // Every client's world says the round is over.
    for (index, peer) in peers.iter().enumerate() {
        let held = peer.client.world();
        assert_eq!(Host::objective(held), ObjectiveStatus::Done, "peer {index}");
        assert_eq!(
            held.vars.get("phase"),
            Some(&VarValue::Number(3.0)),
            "peer {index}"
        );
    }

    // Every replica a client holds is the server's of the tick it is labelled with.
    let mut checked = 0;
    for (index, peer) in peers.iter().enumerate() {
        for (id, held) in peer.client.replication().entities() {
            let server = host.history.get(&held.tick).and_then(|tick| tick.get(&id));
            assert_eq!(server, Some(&held.replica), "peer {index}, entity {id}");
            checked += 1;
        }
    }
    assert!(checked >= 4, "{checked}");
    for peer in &peers[..2] {
        assert!(peer.up.stats().lost > 10, "{:?}", peer.up.stats());
    }

    // Every message the server showed reached every seat exactly once and in order, over the
    // lossy links: the welcome line of the start (sent with the seats' documents, for it was
    // shown before they joined), the ember placed (a trigger's), the warden's own line (a
    // game master's request over the channel), the hand-off (a script's line) and the win (a
    // trigger's). The session has no language files here, so a keyed line's words are its key.
    let lines = |key: Option<&gamecraft_engine::Keyed>, text: &str| {
        (
            key.map(|k| k.key.clone()).unwrap_or_default(),
            text.to_string(),
        )
    };
    let shown = &host.shown;
    let keys: Vec<&str> = shown.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "hearthward.msg_welcome",
            "hearthward.msg_placed",
            "",
            "hearthward.msg_passed",
            "hearthward.msg_won"
        ],
        "{shown:?}"
    );
    assert_eq!(
        shown[2].1,
        "The warden set the ember down by the cairns. Bring it home."
    );
    assert_eq!(host.message_seq, 5, "the session numbers them from one");
    for (index, peer) in peers.iter().enumerate() {
        let got: Vec<(String, String)> = peer
            .notices
            .iter()
            .map(|n| lines(n.by_key.as_ref(), &n.text))
            .collect();
        assert_eq!(got, *shown, "peer {index}");
        assert_eq!(
            peer.client.state_json()["notices_received"],
            shown.len() as u64,
            "peer {index}"
        );
    }
    let state = host.net.state_json(end + 30);
    assert_eq!(state["notices"], shown.len() as u64);
    assert_eq!(state["notices_dropped"], 0);
    for peer in &peers {
        let seat = peer.client.welcome().unwrap().seat;
        let sent = state["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["seat"] == seat)
            .unwrap();
        assert_eq!(sent["notices_sent"], shown.len() as u64, "seat {seat}");
    }
    // The line of the win still shows on every client, with its time left.
    for peer in &peers {
        let messages = peer.client.messages_json(None);
        let messages = messages.as_array().unwrap();
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert_eq!(messages[0]["key"], "hearthward.msg_won");
        let left = messages[0]["left_s"].as_f64().unwrap();
        assert!((0.0..=12.0).contains(&left), "{left}");
    }

    // The server's run replays to its hash.
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
}

/// The refusals of a keeper's commands for the other keeper's character and for the body the
/// other holds, read from the replies themselves.
#[test]
fn a_keeper_may_not_take_for_the_other_nor_put_down_what_the_other_holds() {
    let world = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role, plan_name)) in [
        ("ana", Role::Player, "first-keeper"),
        ("bo", Role::Player, "second-keeper"),
        ("warden", Role::GameMaster, "warden"),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        peers.push(peer(conn, name, role, plan_name, &world));
    }
    // The second keeper's plan is replaced by one that only stands, so its replies stay with the test.
    peers[1].plan = Plan::from_json(&json!([{"wait": 100_000}])).unwrap();
    let mut sent: Vec<u64> = Vec::new();
    let mut replies: Vec<(u64, Result<Value, String>)> = Vec::new();
    let mut first = None;
    for now in 1..=2400 {
        first = own(&peers[0]);
        let carrying = first
            .and_then(|first| host.session.live()?.holding(first))
            .is_some();
        tick(&mut host, &mut peers, now, |index, client| {
            if index != 1 {
                return;
            }
            replies.extend(client.take_replies());
            if carrying && sent.is_empty() && client.state() == ClientState::Seated {
                let first = first.unwrap();
                sent.push(
                    client
                        .request("body.pick_up", json!({"entity": "Ember", "by": first.0}))
                        .unwrap(),
                );
                sent.push(
                    client
                        .request("body.put_down", json!({"entity": "Ember"}))
                        .unwrap(),
                );
            }
        });
        if replies.len() >= 2 {
            break;
        }
    }
    assert_eq!(sent.len(), 2, "the first keeper never carried the ember");
    let seat = peers[1].client.welcome().unwrap().seat;
    let answer = |id: u64| {
        replies
            .iter()
            .find(|(reply, _)| *reply == id)
            .map(|(_, result)| result.clone())
            .unwrap()
    };
    let take = answer(sent[0]).unwrap_err();
    assert!(
        take.starts_with("body.pick_up")
            && take.contains(&format!("refused for seat {seat}"))
            && take.contains("not a character this seat plays"),
        "{take}"
    );
    let put = answer(sent[1]).unwrap_err();
    assert!(
        put.starts_with("body.put_down")
            && put.contains(&format!("refused for seat {seat}"))
            && put.contains("not in the hands of a character this seat plays"),
        "{put}"
    );
    // The ember stayed in the first keeper's hands.
    let ember = host.session.current_world().find("Ember").unwrap();
    let holder = host.session.live().unwrap().holder_of(ember);
    assert!(holder == first || holder.is_none(), "{holder:?}");
}

/// The absent rule is the world's: the warden sets it with `network.set` while the round is
/// played, and the server follows it. A keeper who drops is taken out of the world (`remove`)
/// and its seat given up after the world's two seconds, not the server's five minutes.
#[test]
fn a_dropped_keeper_follows_the_absent_rule_the_warden_set_in_the_world() {
    let world = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    let stand = json!([{"wait": 100_000}]);
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("bo", Role::Player),
        ("warden", Role::GameMaster),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let mut peer = peer(conn, name, role, "warden", &world);
        peer.plan = Plan::from_json(&stand).unwrap();
        peers.push(peer);
    }
    peers[2].plan = Plan::from_json(&json!([
        {"wait": 30},
        {"request": "network.set", "params": {"absent": "remove", "absent_keep_s": 2}},
        {"wait": 100_000},
    ]))
    .unwrap();
    for now in 1..=300 {
        tick(&mut host, &mut peers, now, |_, _| {});
    }
    assert_eq!(peers[2].plan.at(), 2, "{}", peers[2].plan.state_json());
    let state = host.net.state_json(300);
    assert_eq!(state["absent_rule"], "remove", "{state}");
    assert_eq!(state["absent_keep_ticks"], 120, "{state}");
    // The second keeper's client falls silent: whatever the server sends it is lost.
    let gone = own(&peers[1]).unwrap();
    let seat = peers[1].client.welcome().unwrap().seat;
    peers.remove(1);
    for now in 301..=1200 {
        tick(&mut host, &mut peers, now, |_, _| {});
    }
    assert!(
        host.session.current_world().entity(gone).is_none(),
        "the remove rule took the dropped keeper's character out"
    );
    assert!(
        host.net.seats().iter().all(|s| s.0 != seat),
        "the seat was given up after the world's keep"
    );
}
