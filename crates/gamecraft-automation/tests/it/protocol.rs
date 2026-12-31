//! The JSON-lines protocol: the envelope, the command list, batches and the history.
//!
//! Adapted from VisionCraft's `crates/visioncraft-automation/tests/protocol.rs` (MIT).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::*;
use gamecraft_automation::{MAX_BATCH_STEPS, MAX_REQUEST_BYTES, rpc};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

const HOST_COMMANDS: [&str; 53] = [
    "anim.check",
    "anim.get",
    "anim.import",
    "anim.list",
    "asset.credits",
    "asset.import",
    "asset.list",
    "asset.reimport",
    "attachment.posed",
    "file.new",
    "file.open",
    "file.save",
    "geodata.import",
    "geodata.to_world",
    "graph.state",
    "input.actions",
    "input.bind",
    "input.conflicts",
    "input.reset",
    "input.unbind",
    "journal.epoch",
    "journal.save",
    "map.list",
    "menu.reload",
    "model.check",
    "net.host",
    "net.join",
    "net.kick",
    "net.leave",
    "net.open",
    "net.peer.joined",
    "net.peer.left",
    "net.profile",
    "net.receive",
    "net.role",
    "net.save",
    "net.send",
    "net.state",
    "pack.add_dependency",
    "project.cells",
    "project.export",
    "project.info",
    "project.new",
    "project.open",
    "project.query",
    "project.save",
    "sim.saves",
    "terrain.import",
    "view.loading",
    "view.render",
    "view.screenshot",
    "view.stats",
    "view.streaming",
];

/// A network session that knows one thing.
struct StubNet;

impl gamecraft_automation::NetBackend for StubNet {
    fn state(&mut self) -> Result<Value, String> {
        Ok(json!({"role": "server", "seats": []}))
    }

    fn set_role(&mut self, seat: u32, role: &str) -> Result<Value, String> {
        Ok(json!({"seat": seat, "role": role, "entities": []}))
    }

    fn kick(&mut self, seat: u32, reason: &str) -> Result<Value, String> {
        Ok(json!({"seat": seat, "kicked": true, "reason": reason}))
    }
}

/// What a page's socket says of `net.host`.
const PAGE_CANNOT_SERVE: &str = "a page cannot serve a world: it has no listening socket";

/// A socket that records what it was asked: what a window's or a page's backend does.
struct Socket {
    calls: Rc<RefCell<Vec<String>>>,
    /// A page's socket serves nothing: it only joins.
    page: bool,
    /// Whether it is a peer's transport at a relay (`peers` was asked, `leave` not yet).
    linked: bool,
}

impl Socket {
    fn new(page: bool) -> (Socket, Rc<RefCell<Vec<String>>>) {
        let calls = Rc::new(RefCell::new(Vec::new()));
        (
            Socket {
                calls: calls.clone(),
                page,
                linked: false,
            },
            calls,
        )
    }

    fn note(&self, call: String) {
        self.calls.borrow_mut().push(call);
    }
}

impl gamecraft_automation::NetBackend for Socket {
    fn state(&mut self) -> Result<Value, String> {
        if self.linked {
            return Ok(json!({"phase": "connecting", "url": "ws://127.0.0.1:7000/"}));
        }
        Ok(json!({"role": "none"}))
    }

    fn peers(
        &mut self,
        url: &str,
        settings: &gamecraft_engine::rollback::RollbackSettings,
        seat: u8,
        own: Option<Vec<gamecraft_world::EntityId>>,
        name: &str,
        document: &gamecraft_world::World,
        token: u64,
    ) -> Result<Value, String> {
        // The token goes in no note: it is the holder's alone.
        let token_held = token != 0;
        self.note(format!(
            "peers {url} {seat} {} {name} {} {} token {}",
            settings.peers,
            own.map(|own| own.len()).unwrap_or(0),
            document.entity_count(),
            if token_held { "held" } else { "none" }
        ));
        self.linked = true;
        Ok(json!({
            "role": "peer",
            "mode": "relay",
            "phase": "connecting",
            "url": url,
            "seat": seat,
        }))
    }

    fn linked(&self) -> bool {
        self.linked
    }

    fn can(&self, id: &str) -> Result<(), String> {
        // A page: it joins, and cannot serve.
        if self.page && id == "net.host" {
            return Err(PAGE_CANNOT_SERVE.to_string());
        }
        Ok(())
    }

    fn host(
        &mut self,
        port: u16,
        play: bool,
        document: &gamecraft_world::World,
    ) -> Result<Value, String> {
        if self.page {
            return Err(PAGE_CANNOT_SERVE.to_string());
        }
        self.note(format!(
            "host {port} {} {}",
            if play { "playing" } else { "watching" },
            document.entity_count()
        ));
        Ok(json!({"url": "ws://127.0.0.1:7000/", "port": 7000, "play": play}))
    }

    fn join(
        &mut self,
        url: &str,
        seat: Option<u32>,
        document: &gamecraft_world::World,
    ) -> Result<Value, String> {
        self.note(format!(
            "join {url} {} {}",
            seat.map_or("-".to_string(), |s| s.to_string()),
            document.entity_count()
        ));
        Ok(json!({"role": "client", "state": "connecting", "seat": seat, "url": url}))
    }

    fn leave(&mut self) -> Result<Value, String> {
        self.note("leave".to_string());
        if self.linked {
            self.linked = false;
            return Ok(json!({"left": "peers"}));
        }
        Ok(json!({"left": "client"}))
    }

    fn profile(&mut self) -> Result<Value, String> {
        self.note("profile".to_string());
        if self.linked {
            return Ok(
                json!({"phase": "connecting", "counted": {"packets": {"sent": 0, "received": 0}}}),
            );
        }
        Ok(json!({"role": "client", "rtt_ms": 16}))
    }
}

#[test]
fn a_relay_is_the_backend_of_a_session_of_peers_and_the_hand_carried_commands_are_refused() {
    let mut h = host();
    // Two characters, for two seats.
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Walker", "position": [2, 0, 0], "components": [{"type": "character"}]}),
    );
    ok(&mut h, "sim.start", json!({}));
    let (socket, asked) = Socket::new(false);
    h.set_net(Some(Box::new(socket)));
    let entities = h.session().document().entity_count();
    // Without a relay the transport is the host's own: the backend is not asked.
    let own = ok(&mut h, "net.open", json!({"peers": 2}));
    assert_eq!(own["mode"], "loopback", "{own}");
    assert!(asked.borrow().is_empty(), "{:?}", asked.borrow());
    assert_eq!(ok(&mut h, "net.leave", json!({})), json!({"left": "peers"}));
    // With a relay the backend is the transport from the first answer on.
    let opened = ok(
        &mut h,
        "net.open",
        json!({"relay": "ws://127.0.0.1:7000/", "name": "window"}),
    );
    assert_eq!(opened["mode"], "relay", "{opened}");
    assert_eq!(opened["phase"], "connecting", "{opened}");
    assert_eq!(opened["seat"], 0, "{opened}");
    assert_eq!(opened["url"], "ws://127.0.0.1:7000/", "{opened}");
    assert_eq!(
        asked.borrow().last().unwrap().clone(),
        format!("peers ws://127.0.0.1:7000/ 0 2 window 0 {entities} token none")
    );
    let state = ok(&mut h, "net.state", json!({}));
    assert_eq!(state["role"], "peer", "{state}");
    assert_eq!(state["mode"], "relay", "{state}");
    assert_eq!(state["peers"], 2, "{state}");
    assert_eq!(state["seat"], 0, "{state}");
    assert_eq!(state["rollbacks"], 0, "{state}");
    assert_eq!(state["confirmed_tick"], Value::Null, "{state}");
    assert_eq!(state["phase"], "connecting", "{state}");
    let profile = ok(&mut h, "net.profile", json!({}));
    assert_eq!(profile["role"], "peer", "{profile}");
    assert_eq!(profile["mode"], "relay", "{profile}");
    assert_eq!(profile["seat"], 0, "{profile}");
    assert_eq!(profile["phase"], "connecting", "{profile}");
    assert_eq!(profile["rollbacks"], 0, "{profile}");
    // The commands of a hand-carried transport are refused, saying why.
    for (id, params) in [
        ("net.send", json!({})),
        (
            "net.receive",
            json!({"seat": 1, "packet": {"tick": 0, "ack": 0, "inputs": [], "confirmed": null}}),
        ),
        ("net.peer.joined", json!({"seat": 1})),
        ("net.peer.left", json!({"seat": 1})),
    ] {
        let error = err(&mut h, id, params);
        assert!(error.contains("transport is a relay's"), "{id}: {error}");
        let listed = commands(&mut h, json!({"id": id}));
        assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
    }
    // Another session is refused until this one is left; leaving ends both the engine's
    // session and the backend's.
    let error = err(
        &mut h,
        "net.join",
        json!({"url": "ws://127.0.0.1:7000/", "seat": 1, "peers": 2}),
    );
    assert!(
        error.contains("in a session of peers") && error.contains("net.leave"),
        "{error}"
    );
    assert_eq!(ok(&mut h, "net.leave", json!({})), json!({"left": "peers"}));
    assert!(h.session().rollback().is_none());
    assert_eq!(ok(&mut h, "net.state", json!({})), json!({"role": "none"}));
    // A joiner meets the relay with `url` and `peers`; seat 0 is net.open's.
    let error = err(
        &mut h,
        "net.join",
        json!({"url": "ws://127.0.0.1:7000/", "seat": 0, "peers": 2}),
    );
    assert!(error.contains("`seat` is 0"), "{error}");
    let joined = ok(
        &mut h,
        "net.join",
        json!({"url": "ws://127.0.0.1:7000/", "seat": 1, "peers": 2, "name": "late"}),
    );
    assert_eq!(joined["mode"], "relay", "{joined}");
    assert_eq!(joined["seat"], 1, "{joined}");
    assert_eq!(
        asked.borrow().last().unwrap().clone(),
        format!("peers ws://127.0.0.1:7000/ 1 2 late 0 {entities} token none")
    );
    // A name that is no name is refused before anything is opened.
    ok(&mut h, "net.leave", json!({}));
    let error = err(
        &mut h,
        "net.join",
        json!({"url": "ws://127.0.0.1:7000/", "seat": 1, "peers": 2, "name": "  "}),
    );
    assert!(error.contains("`name`"), "{error}");
    assert!(h.session().rollback().is_none(), "{error}");
    // Without `peers`, a url is a server's, as ever.
    ok(
        &mut h,
        "net.join",
        json!({"url": "ws://127.0.0.1:7000/", "seat": 2}),
    );
    assert_eq!(
        asked.borrow().last().unwrap().clone(),
        format!("join ws://127.0.0.1:7000/ 2 {entities}")
    );
}

/// A network session this host joined as a client: it gives no roles.
struct ClientNet;

impl gamecraft_automation::NetBackend for ClientNet {
    fn state(&mut self) -> Result<Value, String> {
        Ok(json!({"role": "client"}))
    }
}

#[test]
fn net_role_and_kick_are_the_serving_hosts_and_name_their_parameters() {
    let mut h = host();
    for (id, params) in [
        ("net.role", json!({"seat": 1, "role": "player"})),
        ("net.kick", json!({"seat": 1})),
    ] {
        let error = err(&mut h, id, params);
        assert!(error.contains("no network session"), "{error}");
        let listed = commands(&mut h, json!({"id": id}));
        assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
        assert_eq!(listed[0]["right"], "host", "{}", listed[0]);
    }
    h.set_net(Some(Box::new(StubNet)));
    let given = ok(
        &mut h,
        "net.role",
        json!({"seat": 2, "role": "game_master"}),
    );
    assert_eq!(given["role"], "game_master");
    let bad = err(&mut h, "net.role", json!({"seat": 2, "role": "king"}));
    assert!(bad.contains("role"), "{bad}");
    let bad = err(&mut h, "net.role", json!({"seat": -1, "role": "player"}));
    assert!(bad.contains("seat"), "{bad}");
    let bad = err(&mut h, "net.kick", json!({}));
    assert!(bad.contains("seat"), "{bad}");
    let kicked = ok(&mut h, "net.kick", json!({"seat": 3}));
    assert_eq!(kicked["kicked"], true);
    // A client's session gives no roles: the default answer says whose they are.
    h.set_net(Some(Box::new(ClientNet)));
    let error = err(&mut h, "net.role", json!({"seat": 2, "role": "player"}));
    assert!(error.contains("does not serve"), "{error}");
    assert!(!h.is_dirty());
}

#[test]
fn a_socket_hosts_joins_leaves_and_profiles_and_the_rest_names_why_it_cannot() {
    let mut h = host();
    for (id, params) in [
        ("net.host", json!({})),
        ("net.join", json!({"url": "ws://127.0.0.1:7000/"})),
        ("net.leave", json!({})),
        ("net.profile", json!({})),
    ] {
        let error = err(&mut h, id, params);
        assert!(error.contains("no socket"), "{id}: {error}");
        let listed = commands(&mut h, json!({"id": id}));
        assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
        assert_eq!(listed[0]["right"], "host", "{}", listed[0]);
        assert!(
            listed[0]["disabledReason"]
                .as_str()
                .unwrap()
                .contains("no socket"),
            "{}",
            listed[0]
        );
    }
    let (socket, _) = Socket::new(true);
    h.set_net(Some(Box::new(socket)));
    // A page's socket: it cannot serve, and the listing says why.
    let error = err(&mut h, "net.host", json!({}));
    assert!(
        error.contains("net.host") && error.contains("cannot serve"),
        "{error}"
    );
    let listed = commands(&mut h, json!({"id": "net.host"}));
    assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
    assert_eq!(listed[0]["disabledReason"], PAGE_CANNOT_SERVE);

    // Bad parameters name the parameter.
    for (id, params, word) in [
        ("net.host", json!({"port": 70000}), "port"),
        ("net.host", json!({"port": -1}), "port"),
        ("net.host", json!({"port": "seven"}), "port"),
        ("net.host", json!({"play": "yes"}), "play"),
        ("net.host", json!({"play": 1}), "play"),
        ("net.join", json!({}), "url"),
        ("net.join", json!({"url": 7}), "url"),
        (
            "net.join",
            json!({"url": "ws://127.0.0.1:7000/", "seat": -1}),
            "seat",
        ),
        (
            "net.join",
            json!({"url": "ws://127.0.0.1:7000/", "seat": "one"}),
            "seat",
        ),
        ("net.leave", json!({"seat": 1}), "seat"),
        ("net.profile", json!({"seat": 1}), "seat"),
    ] {
        let error = err(&mut h, id, params);
        assert!(error.contains(id) && error.contains(word), "{id}: {error}");
    }
    assert!(!h.is_dirty(), "no network command changes the document");
}

#[test]
fn the_examples_of_the_network_commands_run_as_they_say() {
    let mut h = host();
    let (socket, asked) = Socket::new(false);
    h.set_net(Some(Box::new(socket)));
    let entities = h.session().document().entity_count();
    let list = commands(&mut h, json!({"filter": "net."}));
    let mut ran = 0;
    for c in &list {
        let id = c["id"].as_str().unwrap();
        if matches!(id, "net.host" | "net.join" | "net.leave" | "net.profile") {
            let example = c["example"].clone();
            let _ = ok(&mut h, id, example);
            ran += 1;
        }
    }
    assert_eq!(ran, 4);
    let given = ok(
        &mut h,
        "net.join",
        json!({"url": "ws://127.0.0.1:7000/", "seat": 2}),
    );
    assert_eq!(given["seat"], 2);
    assert_eq!(given["state"], "connecting");
    let served = ok(&mut h, "net.host", json!({"port": 0}));
    assert_eq!(
        served,
        json!({"url": "ws://127.0.0.1:7000/", "port": 7000, "play": true})
    );
    // A window that only hosts and watches plays no character: every character is the
    // seats'.
    let watched = ok(&mut h, "net.host", json!({"play": false}));
    assert_eq!(watched["play"], false);
    let profile = ok(&mut h, "net.profile", json!({}));
    assert_eq!(profile["rtt_ms"], 16);
    assert_eq!(
        ok(&mut h, "net.leave", json!({})),
        json!({"left": "client"})
    );
    // What the socket was asked, in order: the examples first (net.host's with any port,
    // net.join's without a seat, net.leave's, net.profile's).
    let calls = asked.borrow().clone();
    assert_eq!(
        calls,
        vec![
            format!("host 0 playing {entities}"),
            format!("join ws://127.0.0.1:7000/ - {entities}"),
            "leave".to_string(),
            "profile".to_string(),
            format!("join ws://127.0.0.1:7000/ 2 {entities}"),
            format!("host 0 playing {entities}"),
            format!("host 0 watching {entities}"),
            "profile".to_string(),
            "leave".to_string(),
        ]
    );
    assert!(!h.is_dirty());
}

#[test]
fn net_state_says_what_the_session_knows_or_that_none_runs() {
    let mut h = host();
    let error = err(&mut h, "net.state", json!({}));
    assert!(
        error.contains("net.state") && error.contains("no network session"),
        "{error}"
    );
    let listed = commands(&mut h, json!({"id": "net.state"}));
    assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
    assert!(
        listed[0]["disabledReason"]
            .as_str()
            .unwrap()
            .contains("no network session")
    );
    let bad = err(&mut h, "net.state", json!({"seat": 1}));
    assert!(bad.contains("seat"), "{bad}");
    h.set_net(Some(Box::new(StubNet)));
    let state = ok(&mut h, "net.state", json!({}));
    assert_eq!(state, json!({"role": "server", "seats": []}));
    let listed = commands(&mut h, json!({"id": "net.state"}));
    assert_eq!(listed[0]["enabled"], true, "{}", listed[0]);
    // The document does not change.
    assert!(!h.is_dirty());
}

#[test]
fn a_command_that_succeeds_has_a_time() {
    let mut h = host();
    let reply = execute(&mut h, "world.set", json!({"name": "Green valley"}));
    assert_eq!(reply["id"], 1);
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["result"], Value::Null);
    assert!(reply["ms"].is_number(), "{reply}");
    assert_eq!(h.session().document().name, "Green valley");
    assert!(h.is_dirty());
}

#[test]
fn a_failed_command_starts_with_its_id_and_has_a_time() {
    let mut h = host();
    let reply = execute(&mut h, "entity.add", json!({"name": "Rock"}));
    assert_eq!(reply["ok"], false);
    assert!(reply["ms"].is_number(), "{reply}");
    let error = reply["error"].as_str().unwrap();
    assert!(error.starts_with("entity.add: "), "{error}");
    let error = err(&mut h, "entity.ad", json!({}));
    assert!(error.contains("did you mean `entity.add`"), "{error}");
    // A host command is one of the candidates too.
    let error = err(&mut h, "view.rendr", json!({}));
    assert!(error.contains("did you mean `view.render`"), "{error}");
    let error = err(&mut h, "zzzzzzzz", json!({}));
    assert!(error.contains("engine.commands"), "{error}");
}

#[test]
fn the_envelope_is_checked() {
    let mut h = host();
    let reply = ask(&mut h, json!({"id": 7, "method": "nothing"}));
    assert_eq!(
        (reply["id"].clone(), reply["ok"].clone()),
        (json!(7), json!(false))
    );
    let error = reply["error"].as_str().unwrap();
    assert!(error.contains("unknown method `nothing`"), "{error}");
    assert!(error.contains("engine.execute"), "{error}");

    let reply = ask(&mut h, json!({"id": 8, "method": "methods", "extra": 1}));
    assert_eq!(reply["id"], 8);
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("unknown request field `extra`")
    );

    let line = rpc::handle_line(&mut h, "{\"id\": 1, \"method\": ").unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["id"], Value::Null);
    assert_eq!(reply["ok"], false);
    assert!(reply["error"].as_str().unwrap().contains("not valid JSON"));

    let reply = ask(
        &mut h,
        json!({"id": 9, "method": "engine.execute", "params": [1]}),
    );
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("must be a JSON object"),
        "{reply}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 10, "method": "engine.execute", "params": {"command": "world.set", "params": "x"}}),
    );
    assert!(
        reply["error"].as_str().unwrap().contains("`params`"),
        "{reply}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 11, "method": "engine.execute", "params": {}}),
    );
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("missing `command`"),
        "{reply}"
    );
    let reply = ask(&mut h, json!({"id": 12, "method": 5}));
    assert!(
        reply["error"].as_str().unwrap().contains("`method`"),
        "{reply}"
    );
    let reply = ask(&mut h, json!([1, 2]));
    assert!(
        reply["error"].as_str().unwrap().contains("JSON object"),
        "{reply}"
    );

    let long = format!(
        "{{\"id\": 1, \"method\": \"methods\", \"params\": {{\"x\": \"{}\"}}}}",
        "a".repeat(MAX_REQUEST_BYTES)
    );
    let reply: Value = serde_json::from_str(&rpc::handle_line(&mut h, &long).unwrap()).unwrap();
    assert_eq!(reply["id"], Value::Null);
    assert!(
        reply["error"].as_str().unwrap().contains("limit"),
        "{reply}"
    );

    assert_eq!(rpc::handle_line(&mut h, "   "), None);
}

#[test]
fn no_line_stops_the_server() {
    let mut h = host();
    let long = "x".repeat(MAX_REQUEST_BYTES + 10);
    let input = [
        r#"{"id": 1, "method": "methods"}"#,
        "not json",
        "",
        r#"{"id": 2, "method": "nope"}"#,
        long.as_str(),
        r#"{"id": 3, "method": "engine.execute", "params": {"command": "world.inspect", "params": {"entities": false}}}"#,
        r#"{"id": 4, "extra": true}"#,
        "[]",
        r#"{"id": 5, "method": "engine.execute", "params": {"command": "sim.step"}}"#,
        r#"{"id": 6, "method": "engine.execute", "params": {"command": "world.set", "params": {"name": "Still here"}}}"#,
    ]
    .join("\n");
    let replies = serve_rpc(&mut h, &input);
    assert_eq!(replies.len(), 9, "{replies:#?}");
    let last: Value = serde_json::from_str(replies.last().unwrap()).unwrap();
    assert_eq!(last["ok"], true, "{last}");
    assert_eq!(h.session().document().name, "Still here");
    let ok: Vec<bool> = replies
        .iter()
        .map(|r| serde_json::from_str::<Value>(r).unwrap()["ok"] == true)
        .collect();
    assert_eq!(
        ok,
        [true, false, false, false, true, false, false, false, true]
    );
}

#[test]
fn methods_lists_the_methods_and_the_limits() {
    let mut h = host();
    let reply = ask(&mut h, json!({"id": 1, "method": "methods", "params": {}}));
    let names: Vec<&str> = reply["result"]["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["engine.execute", "engine.commands", "batch", "methods"]
    );
    assert_eq!(reply["result"]["limits"]["batchSteps"], MAX_BATCH_STEPS);
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "methods", "params": {"x": 1}}),
    );
    assert_eq!(reply["ok"], false);
}

fn commands(h: &mut Host, params: Value) -> Vec<Value> {
    let reply = ask(
        h,
        json!({"id": 1, "method": "engine.commands", "params": params}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"]["commands"].as_array().unwrap().clone()
}

use gamecraft_automation::Host;

#[test]
fn every_command_is_listed_sorted_with_its_parts() {
    let mut h = host();
    let list = commands(&mut h, json!({}));
    let ids: Vec<String> = list
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    for spec in h.session().specs() {
        assert!(ids.contains(&spec.name), "{} is not listed", spec.name);
    }
    for id in HOST_COMMANDS {
        assert!(ids.iter().any(|i| i == id), "{id} is not listed");
    }
    assert_eq!(ids.len(), h.session().specs().len() + HOST_COMMANDS.len());
    for c in &list {
        for key in [
            "id",
            "label",
            "params",
            "summary",
            "parameters",
            "openParams",
            "result",
            "example",
            "undoable",
            "scope",
            "enabled",
            "disabledReason",
        ] {
            assert!(c.get(key).is_some(), "{} lacks {key}", c["id"]);
        }
        assert!(c["example"].is_object(), "{}: {}", c["id"], c["example"]);
        assert!(c["params"].as_str().unwrap().starts_with('{'));
        let id = c["id"].as_str().unwrap();
        let scope = c["scope"].as_str().unwrap();
        let want = if HOST_COMMANDS.contains(&id) {
            "host"
        } else {
            h.session().spec(id).unwrap().scope.name()
        };
        assert_eq!(scope, want, "{id}");
        for p in c["parameters"].as_array().unwrap() {
            for key in [
                "name", "type", "unit", "required", "default", "allowed", "doc",
            ] {
                assert!(p.get(key).is_some(), "{id}: a parameter lacks {key}");
            }
        }
    }
    let by_id = |id: &str| list.iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(by_id("entity.add")["scope"], "world");
    assert_eq!(by_id("world.inspect")["scope"], "query");
    assert_eq!(by_id("sim.step")["scope"], "play");
    // Nothing to undo yet, and no renderer. The history is the engine's own since 2026-12-11
    // (`edit_cmds.rs`): a play command of the host's right, listed with its parameter.
    let undo = by_id("edit.undo");
    assert_eq!(undo["enabled"], false);
    assert!(
        undo["disabledReason"]
            .as_str()
            .unwrap()
            .contains("nothing to undo")
    );
    assert_eq!(undo["scope"], "play", "{undo}");
    assert_eq!(undo["right"], "host", "{undo}");
    assert_eq!(undo["undoable"], false, "{undo}");
    assert_eq!(undo["params"], "{\"steps\": integer = 1}", "{undo}");
    assert_eq!(undo["parameters"][0]["name"], "steps", "{undo}");
    let redo = by_id("edit.redo");
    assert_eq!(
        (redo["scope"].clone(), redo["right"].clone()),
        (json!("play"), json!("host")),
        "{redo}"
    );
    assert_eq!(redo["disabledReason"], "nothing to redo", "{redo}");
    ok(&mut h, "entity.add", json!({"position": [0, 0, 0]}));
    assert_eq!(
        commands(&mut h, json!({"id": "edit.undo"}))[0]["enabled"],
        true
    );
    assert_eq!(by_id("view.render")["enabled"], false);
    assert_eq!(by_id("sim.step")["enabled"], false);
    assert_eq!(by_id("sim.start")["enabled"], true);
    assert_eq!(by_id("entity.add")["enabled"], true);
    assert_eq!(by_id("entity.add")["disabledReason"], Value::Null);
}

#[test]
fn every_listed_example_runs() {
    let (mut h, _) = host_with_pictures(host());
    let list = commands(&mut h, json!({}));
    let mut ran = 0;
    for c in list {
        let id = c["id"].as_str().unwrap();
        // Files need roots (tests/files.rs, tests/journal.rs, tests/projects.rs,
        // tests/assets.rs, tests/heightmap.rs, tests/geodata.rs and tests/it/anim.rs run
        // them). The map example needs an open project (tests/map.rs).
        if id.starts_with("file.")
            || id.starts_with("project.")
            || id.starts_with("pack.")
            || id.starts_with("asset.")
            || id == "journal.save"
            || id == "journal.epoch"
            || id == "net.save"
            // They need a socket: `a_socket_hosts_joins_leaves_and_profiles` runs their
            // examples behind one.
            || id == "net.host"
            || id == "net.join"
            || id == "net.leave"
            || id == "net.profile"
            // A round in flight is the engine's examples' to make (tests/it/examples.rs).
            || id == "projectile.place"
            || id == "map.list"
            || id == "terrain.import"
            || id.starts_with("geodata.")
            || id == "model.check"
            || id.starts_with("anim.")
        {
            continue;
        }
        let (mut fresh, _) = host_with_pictures(host());
        // The history's examples need a change behind it, which a command makes (one undo
        // step); `edit.redo`'s example needs it taken back first.
        if id == "edit.undo" || id == "edit.redo" {
            ok(
                &mut fresh,
                "entity.add",
                json!({"name": "Tower", "position": [3.0, 0.0, -2.0]}),
            );
            if id == "edit.redo" {
                ok(&mut fresh, "edit.undo", json!({}));
            }
        }
        // The tool commands' examples give the example world's crate a tool, which has no
        // body and no tool (giving it either would change its hash): `tool.add` gets the
        // body first, the others both.
        if id.starts_with("tool.") {
            ok(&mut fresh, "body.add", json!({"entity": "Crate"}));
            if id != "tool.add" {
                ok(
                    &mut fresh,
                    "tool.add",
                    json!({"entity": "Crate", "edge": [[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5]]}),
                );
            }
        }
        if id == "tool.inspect" {
            ok(&mut fresh, "sim.start", json!({}));
        }
        // The example of soil.forget names `ballast`, which soil.define's example makes: the
        // session gets one first.
        if id == "soil.forget" {
            ok(
                &mut fresh,
                "soil.define",
                json!({"name": "ballast", "density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6}),
            );
        }
        // `body.treat`'s example is Scout's self-aid (as the engine's tests/examples.rs gives
        // it, which would change the example world's hash): a patient by Scout whose thigh
        // a gun opens, and a dressing in a slot of Scout's, then the wound open and playing.
        if id == "body.treat" {
            use gamecraft_world::{
                Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones,
                Item, Launcher, Slot, TreatSite, Treatment, TreatmentKind,
            };
            let mut world = fresh.session().document().clone();
            let at = world
                .entity(EntityId(3))
                .map(|e| e.position)
                .unwrap_or([0.0; 3]);
            let patient_at = [at[0] + 1.5, at[1], at[2]];
            world
                .add_entity(EntityDraft {
                    name: "Gun".to_owned(),
                    position: [patient_at[0] + 0.105, patient_at[1], patient_at[2] + 10.0],
                    components: vec![Component::Launcher(Launcher {
                        muzzle_velocity_mps: 922.0,
                        mass_kg: 0.00402,
                        ballistic_coefficient: 135.0,
                        dispersion_mrad: 0.0,
                        rate_s: 0.1,
                        magazine: 30,
                        reload_s: 2.5,
                        damage_per_joule: 0.0,
                        muzzle_height_m: 0.4,
                        max_flight_s: 10.0,
                        sound_range_m: 0.0,
                        diameter_mm: Some(5.7),
                        penetrator: 0.6,
                        tissue_depth_m: Some(0.2),
                        ..Launcher::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
            let mut thigh = HitZone::defaults()
                .into_iter()
                .find(|z| z.name == "leg_right")
                .unwrap();
            thigh.bleed_ml_per_min = Some(100.0);
            world
                .add_entity(EntityDraft {
                    name: "Patient".to_owned(),
                    position: patient_at,
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Health(Health {
                            max: 100.0,
                            current: 100.0,
                            armor: 0.0,
                            blood_volume_ml: Some(5000.0),
                            bleed_down_share: Some(0.35),
                            incapacitation: None,
                        }),
                        Component::HitZones(HitZones { zones: vec![thigh] }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
            let dressing = world
                .add_entity(EntityDraft {
                    name: "Dressing".to_owned(),
                    position: [at[0], at[1] + 1.0, at[2]],
                    components: vec![
                        Component::Item(Item::default()),
                        Component::Treatment(Treatment {
                            kind: TreatmentKind::Dressing,
                            applies_to: Some(vec![
                                TreatSite::Limb,
                                TreatSite::Junctional,
                                TreatSite::Truncal,
                            ]),
                            duration_s: 4.0,
                            stop_share: Some(0.9),
                            function_share: None,
                            health_per_s: None,
                            blood_ml_per_s: None,
                            up_to: None,
                            revive_health: None,
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
            world
                .entity_mut(EntityId(3))
                .unwrap()
                .set_component(Component::Container(Container {
                    slots: vec![Slot::named("kit")],
                    ..Container::default()
                }));
            world.stow(dressing, EntityId(3), "kit").unwrap();
            fresh.session_mut().replace_document(world);
            ok(&mut fresh, "sim.start", json!({}));
            let gun = fresh
                .session()
                .document()
                .entities()
                .find(|e| e.name == "Gun")
                .map(|e| e.id.0)
                .unwrap_or_default();
            ok(&mut fresh, "sim.fire", json!({"entity": gun}));
            ok(&mut fresh, "sim.step", json!({"ticks": 60}));
        }
        // The timer commands' examples name the timer `chime`: the example world has no
        // timers (giving it one would change its hash), so the session gets one first.
        if id.starts_with("timer.") && id != "timer.add" {
            let mut world = fresh.session().document().clone();
            world.timers.push(gamecraft_world::Timer {
                id: "chime".into(),
                duration_s: 30.0,
            });
            fresh.session_mut().replace_document(world);
        }
        // The team examples of team.set, team.remove and team.inspect name the team `Section`
        // (as tests/examples.rs gives it), which the example world has not (giving it one
        // would change its hash): the session gets one first.
        if matches!(id, "team.set" | "team.remove" | "team.inspect") {
            ok(
                &mut fresh,
                "team.add",
                json!({"name": "Section", "members": ["Scout"]}),
            );
        }
        // The side example names two sides the example world has not (as the engine's
        // tests/examples.rs gives it), which would change its hash: the session gets Scout
        // of blue and a Raider of red first.
        if id == "side.relation" {
            use gamecraft_world::{Character, Component, EntityDraft, EntityId, Tags};
            let mut world = fresh.session().document().clone();
            world
                .entity_mut(EntityId(3))
                .unwrap()
                .set_component(Component::Tags(Tags {
                    tags: vec!["team:blue".into()],
                }));
            world
                .add_entity(EntityDraft {
                    name: "Raider".into(),
                    position: [4.0, 0.0, -3.0],
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Tags(Tags {
                            tags: vec!["team:red".into()],
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
            fresh.session_mut().replace_document(world);
        }
        // The material commands' examples but `material.set`'s name the material `drywall`
        // (as the engine's tests/examples.rs gives it), which the example world has not (giving
        // it one would change its hash): the session gets one first.
        if id.starts_with("material.") && id != "material.set" {
            use gamecraft_world::Material;
            let mut world = fresh.session().document().clone();
            world.materials.insert(
                "drywall".into(),
                Material {
                    spall: None,
                    effect: None,
                    resistance_mpa: 270.0,
                    hard: false,
                    ricochet_deg: 0.0,
                    deflect_mrad_per_m: 300.0,
                    density_kg_m3: Some(800.0),
                    wear: None,
                },
            );
            fresh.session_mut().replace_document(world);
        }
        if id.starts_with("surface.") && id != "surface.set" {
            ok(
                &mut fresh,
                "surface.set",
                json!({"material": "clay", "friction": 0.5}),
            );
        }
        // The peer commands' examples need a world that plays and a session of peers
        // (tests/it/peers.rs drives two hosts through one): the fresh host gets a second
        // character, a running simulation and, but for net.open's own, a session with the
        // peer of seat 1 in it.
        if matches!(
            id,
            "net.open" | "net.peer.joined" | "net.peer.left" | "net.send" | "net.receive"
        ) {
            ok(
                &mut fresh,
                "entity.add",
                json!({"name": "Walker", "position": [2, 0, 0],
                       "components": [{"type": "character"}]}),
            );
            ok(&mut fresh, "sim.start", json!({}));
            if id != "net.open" {
                ok(&mut fresh, "net.open", json!({"peers": 2}));
                if id != "net.peer.joined" {
                    ok(&mut fresh, "net.peer.joined", json!({"seat": 1}));
                }
            }
        }
        // The task examples but `task.add` name the crate, which has no task in the example
        // world (giving it one would change its hash): it gets one first.
        if id.starts_with("task.") && id != "task.add" {
            ok(
                &mut fresh,
                "task.add",
                json!({"entity": "Crate", "kind": "dig", "duration_s": 4}),
            );
        }
        // The material commands' examples but `material.set`'s name the material `drywall`
        // (as the engine's tests/examples.rs gives it), which the example world has not (giving
        // it one would change its hash): the session gets one first.
        if id.starts_with("material.") && id != "material.set" {
            use gamecraft_world::Material;
            let mut world = fresh.session().document().clone();
            world.materials.insert(
                "drywall".into(),
                Material {
                    spall: None,
                    effect: None,
                    resistance_mpa: 270.0,
                    hard: false,
                    ricochet_deg: 0.0,
                    deflect_mrad_per_m: 300.0,
                    density_kg_m3: Some(800.0),
                    wear: None,
                },
            );
            fresh.session_mut().replace_document(world);
        }
        // `entity.detach`'s example frees the crate, which stands on its own in the example
        // world (giving it a parent would change its hash): it is attached to the oak first,
        // as `entity.attach`'s own example does.
        if id == "entity.detach" {
            ok(
                &mut fresh,
                "entity.attach",
                json!({"id": "Crate", "parent": "Oak"}),
            );
        }
        // `entity.break`'s example breaks the crate, which is not breakable in the example
        // world (giving it a `breakable` would change its hash): it gets one first.
        if id == "entity.break" {
            ok(
                &mut fresh,
                "entity.set_component",
                json!({"id": "Crate", "component": {"type": "breakable"}}),
            );
        }
        // The sheet and tile map commands' examples name the sheet `town` and the entity
        // `Ground` (as the engine's tests/examples.rs gives them), which the example world has
        // not (giving it either would change its hash): the session gets them first.
        // `sheet.add`'s own example adds a sheet called `town`.
        let needs_map = id.starts_with("tilemap.") || id == "query.tile";
        if needs_map || (id.starts_with("sheet.") && id != "sheet.add") {
            use gamecraft_world::{Component, EntityDraft, Sheet, TileMap, TilePlane};
            let mut world = fresh.session().document().clone();
            world
                .sheets
                .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
            if needs_map {
                let tiles: Vec<i32> = (0..256).map(|i| if i < 16 { 3 } else { -1 }).collect();
                world
                    .add_entity(EntityDraft {
                        name: "Ground".into(),
                        position: [0.0, 0.0, 0.0],
                        components: vec![Component::TileMap(TileMap::new(
                            "town",
                            TilePlane::Ground,
                            [16, 16],
                            [1.0, 1.0],
                            tiles,
                        ))],
                        ..EntityDraft::default()
                    })
                    .unwrap();
            }
            fresh.session_mut().replace_document(world);
        }
        // The audio.bus.remove example names a bus the example world has not (adding one would
        // change its hash): the session gets one first.
        if id == "audio.bus.remove" {
            ok(
                &mut fresh,
                "audio.bus.add",
                json!({"name": c["example"]["bus"]}),
            );
        }
        // The audio.duck.remove example names a duck the example world has not: it gets one.
        if id == "audio.duck.remove" {
            ok(
                &mut fresh,
                "audio.duck",
                json!({"bus": c["example"]["bus"], "under": c["example"]["under"],
                       "amount_db": -12, "attack_s": 0.2, "release_s": 1.0}),
            );
        }
        // The music commands' examples name the track `menu`: it is added first, and play
        // and stop need a game that plays.
        if id.starts_with("music.") && id != "music.add" {
            let track = c["example"]
                .get("id")
                .or_else(|| c["example"].get("track"))
                .cloned()
                .unwrap_or(json!("menu"));
            ok(
                &mut fresh,
                "music.add",
                json!({"id": track, "files": ["assets/music/menu.ogg"]}),
            );
            if matches!(id, "music.play" | "music.stop") {
                ok(&mut fresh, "sim.start", json!({}));
            }
        }
        // The effect commands play, and stop and clear name the run an emit started.
        if id.starts_with("effect.") {
            ok(&mut fresh, "sim.start", json!({}));
            if matches!(id, "effect.stop" | "effect.clear") {
                ok(
                    &mut fresh,
                    "effect.emit",
                    json!({"emitter": {"preset": "smoke", "per_s": 6}, "at": [6, 0, -4]}),
                );
            }
        }
        // The profile query's example names the road `Lane` (as the engine's own tests give
        // it), which the example world has not (giving it one would change its hash): the
        // session gets one first, flattening the ground with a wall as the query reads it.
        if id == "query.road_profile" {
            ok(
                &mut fresh,
                "road.add",
                json!({"name": "Lane", "points": [[20, 40], [60, 40]],
                       "flatten": {"shoulder_m": 8, "wall": {"above_m": 0.5}}}),
            );
        }
        // The script.remove example needs a script in the active world.
        if id == "script.remove" {
            ok(
                &mut fresh,
                "script.add",
                json!({
                    "id": c["example"]["id"],
                    "when": {"event": "start"},
                    "source": "let count = 0;"
                }),
            );
        }
        // The inventory commands' examples name a `Locker` with an item in it, which the
        // example world lacks (it would change its hash); the screen's need the Scout's
        // container too.
        if id.starts_with("inventory.") || id.starts_with("ui.") {
            ok(
                &mut fresh,
                "prefab.add",
                json!({"id": "mag_a_30", "name": "Magazine A, 30 rounds", "components": [
                    {"type": "item", "mass_kg": 0.117, "volume_l": 0.25,
                     "tags": ["magazine", "mag.a"]},
                    {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball", "n": 30}]}]}),
            );
            ok(
                &mut fresh,
                "entity.add",
                json!({"name": "Locker", "at": [4, 4], "components": [
                    {"type": "container", "slots": [
                        {"name": "shelf"},
                        {"name": "box", "accepts": {"all": ["mag.a"]}, "max_count": 2}]}]}),
            );
            let spare = ok(
                &mut fresh,
                "inventory.spawn",
                json!({"prefab": "mag_a_30", "into": {"container": "Locker", "slot": "shelf"}}),
            );
            ok(
                &mut fresh,
                "entity.set",
                json!({"id": spare["id"], "name": "Spare Magazine"}),
            );
            // The transfer commands' examples: the Scout carries a magazine in a pouch and a
            // loose one lies within its reach.
            ok(
                &mut fresh,
                "entity.set_component",
                json!({"id": "Scout", "component": {"type": "container", "slots": [
                    {"name": "pouch", "accepts": {"all": ["mag.a"]}, "max_count": 2,
                     "access_s": 0.25}]}}),
            );
            let carried = ok(
                &mut fresh,
                "inventory.spawn",
                json!({"prefab": "mag_a_30", "into": {"container": "Scout", "slot": "pouch"}}),
            );
            ok(
                &mut fresh,
                "entity.set",
                json!({"id": carried["id"], "name": "Carried Magazine"}),
            );
            let loose = ok(
                &mut fresh,
                "inventory.spawn",
                json!({"prefab": "mag_a_30", "at": [0.5, 0]}),
            );
            ok(
                &mut fresh,
                "entity.set",
                json!({"id": loose["id"], "name": "Loose Magazine"}),
            );
        }
        // The throw's example needs the game playing: a thrown item is a rigid body until it
        // lies still, and nothing falls on a document.
        if id == "inventory.throw" {
            ok(&mut fresh, "sim.start", json!({}));
        }
        // The graph.state example needs a picture that posed the character first.
        if id == "graph.state" {
            ok(&mut fresh, "view.render", json!({}));
        }
        // `ui.act` acts on an open screen.
        if id == "ui.act" {
            ok(
                &mut fresh,
                "ui.open",
                json!({"screen": "inventory", "for": "Scout"}),
            );
        }
        // The sound.emit example needs sound settings, which the example world has not
        // (giving it some would change its hash).
        if id == "sound.emit" {
            ok(&mut fresh, "sound.set", json!({}));
        }
        // The undo example needs a world played in turns, with a move and its tick behind it.
        if id == "sim.undo" {
            ok(&mut fresh, "view.set", json!({"turn_based": true}));
            ok(&mut fresh, "sim.start", json!({}));
            ok(
                &mut fresh,
                "sim.input",
                json!({"entity": "Scout", "forward": 1}),
            );
            ok(&mut fresh, "sim.step", json!({"ticks": 1}));
        }
        // Play commands other than sim.start need a running simulation.
        if (id.starts_with("sim.") && id != "sim.start" && id != "sim.state" && id != "sim.undo")
            || id == "message.show"
            || id == "hud.check"
            || id == "timer.start"
            || id == "timer.stop"
            || id == "query.shape_cast"
            || id == "query.overlap"
            || id == "sound.emit"
            || id == "burst.set_off"
        {
            ok(&mut fresh, "sim.start", json!({}));
        }
        // The pick-up commands' examples need a light body within Scout's reach and a
        // `throw` block on it (the example world's crate has no body: giving it one would
        // change its hash); the throw and the put-down need it in Scout's hands already.
        if matches!(id, "body.pick_up" | "body.put_down" | "body.throw") {
            let mut world = fresh.session().document().clone();
            let ground = world
                .build_ground()
                .unwrap()
                .unwrap()
                .field
                .height_at(0.0, -1.2)
                .unwrap();
            let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
            crate_.position = [0.0, ground, -1.2];
            crate_.set_component(gamecraft_world::Component::Body(gamecraft_world::Body {
                mass_kg: Some(5.0),
                ..gamecraft_world::Body::default()
            }));
            let scout = world.entity_mut(gamecraft_world::EntityId(3)).unwrap();
            let mut character = scout.character().unwrap().clone();
            character.throw = Some(gamecraft_world::Throw::default());
            scout.set_component(gamecraft_world::Component::Character(character));
            fresh.session_mut().replace_document(world);
            ok(&mut fresh, "sim.start", json!({}));
            ok(&mut fresh, "sim.step", json!({"ticks": 30}));
            if id != "body.pick_up" {
                ok(
                    &mut fresh,
                    "body.pick_up",
                    json!({"entity": "Crate", "by": "Scout"}),
                );
            }
        }
        // The body commands' examples need a body on the example world's crate (the
        // example world has none: giving it one would change its hash), and the play
        // ones a running simulation; so does `query.contacts`. Not the throwing three nor
        // the dragging two: their examples ran above with their own world and simulation.
        // (`body.treat` keeps the patient its block above gave the example world.)
        if (id.starts_with("body.")
            && !matches!(
                id,
                "body.pick_up"
                    | "body.put_down"
                    | "body.throw"
                    | "body.take"
                    | "body.release"
                    | "body.treat"
            ))
            || id == "query.contacts"
        {
            let mut world = fresh.session().document().clone();
            world
                .entity_mut(gamecraft_world::EntityId(1))
                .unwrap()
                .set_component(gamecraft_world::Component::Body(
                    gamecraft_world::Body::default(),
                ));
            fresh.session_mut().replace_document(world);
            if matches!(
                id,
                "body.set_velocity" | "body.impulse" | "body.teleport" | "query.contacts"
            ) {
                ok(&mut fresh, "sim.start", json!({}));
            }
        }
        // The drag's examples need a body that is down in Scout's reach and a `drag` block on
        // Scout: the example world has one character (giving it another would change its
        // hash), so a `Casualty` is added, dead from the start, before the simulation starts;
        // `body.release` needs the hold already.
        if matches!(id, "body.take" | "body.release") {
            let mut world = fresh.session().document().clone();
            let at = world
                .entity_mut(gamecraft_world::EntityId(3))
                .unwrap()
                .position;
            // A medic at Scout's place facing north, the body a metre and a fifth before it.
            world
                .add_entity(gamecraft_world::EntityDraft {
                    name: "Medic".to_owned(),
                    position: [at[0] + 2.0, at[1], at[2]],
                    components: vec![gamecraft_world::Component::Character(
                        gamecraft_world::Character {
                            drag: Some(gamecraft_world::Drag::default()),
                            ..gamecraft_world::Character::default()
                        },
                    )],
                    ..gamecraft_world::EntityDraft::default()
                })
                .unwrap();
            world
                .add_entity(gamecraft_world::EntityDraft {
                    name: "Casualty".to_owned(),
                    position: [at[0] + 2.0, at[1], at[2] - 1.2],
                    components: vec![
                        gamecraft_world::Component::Character(
                            gamecraft_world::Character::default(),
                        ),
                        gamecraft_world::Component::Health(gamecraft_world::Health {
                            current: 0.0,
                            ..gamecraft_world::Health::default()
                        }),
                    ],
                    ..gamecraft_world::EntityDraft::default()
                })
                .unwrap();
            fresh.session_mut().replace_document(world);
            ok(&mut fresh, "sim.start", json!({}));
            ok(&mut fresh, "sim.step", json!({"ticks": 5}));
            if id == "body.release" {
                ok(
                    &mut fresh,
                    "body.take",
                    json!({"entity": "Casualty", "by": "Medic"}),
                );
            }
        }
        // The joint commands' examples need a joint on that body (hinged to the world),
        // given to the document the same way; `joint.inspect` a running simulation.
        if id.starts_with("joint.") {
            let mut world = fresh.session().document().clone();
            let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
            crate_.set_component(gamecraft_world::Component::Body(
                gamecraft_world::Body::default(),
            ));
            crate_.set_component(gamecraft_world::Component::Joint(gamecraft_world::Joint {
                anchor: [-0.5, 0.0, 0.0],
                ..gamecraft_world::Joint::to_world(gamecraft_world::JointKind::Revolute(
                    gamecraft_world::joint::Revolute {
                        axis: [0.0, 1.0, 0.0],
                        limits_deg: Some([0.0, 90.0]),
                        motor: None,
                        actuator: None,
                    },
                ))
            }));
            fresh.session_mut().replace_document(world);
            if id == "joint.inspect" {
                ok(&mut fresh, "sim.start", json!({}));
            }
        }
        // `body.assembly`'s example needs that body (Crate, given one the same way) and a
        // running simulation.
        if id == "body.assembly" {
            let mut world = fresh.session().document().clone();
            let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
            crate_.set_component(gamecraft_world::Component::Body(
                gamecraft_world::Body::default(),
            ));
            fresh.session_mut().replace_document(world);
            ok(&mut fresh, "sim.start", json!({}));
            ok(&mut fresh, "sim.step", json!({"ticks": 1}));
        }
        // The seat commands' examples need that vehicle with seats, beside Scout, and
        // `vehicle.exit` and `ai.drive` Scout seated in it already; `vehicle.aim` a gunner's
        // seat with a ring mount, Scout seated in it.
        let aiming = id == "vehicle.aim";
        if id == "vehicle.enter" || id == "vehicle.exit" || id == "ai.drive" || aiming {
            let mut world = fresh.session().document().clone();
            let ground = world
                .build_ground()
                .unwrap()
                .unwrap()
                .field
                .height_at(-2.0, 1.0)
                .unwrap();
            let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
            crate_.position = [-2.0, ground, 1.0];
            crate_.set_component(gamecraft_world::Component::Body(
                gamecraft_world::Body::default(),
            ));
            let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
                drive: z > 0.0,
                steer: z < 0.0,
                ..gamecraft_world::Wheel::at([x, 0.0, z])
            };
            let seat = |id: &str, role: &str, x: f64| gamecraft_world::Seat {
                id: id.into(),
                role: role.into(),
                position: [x, 0.1, -0.5],
                exit: [if x < 0.0 { -1.6 } else { 1.6 }, 1.0, -0.5],
                yaw_deg: 0.0,
                camera: None,
                eye: None,
                door: true,
                weapons: true,
                posture: gamecraft_world::SeatPosture::Sit,
                cushion: None,
                feet: None,
                clip: None,
                hands: None,
                steering_wheel: None,
                mount: None,
                controls: Vec::new(),
            };
            crate_.set_component(gamecraft_world::Component::Vehicle(
                gamecraft_world::Vehicle {
                    wheels: vec![
                        wheel(-0.8, -1.3),
                        wheel(0.8, -1.3),
                        wheel(-0.8, 1.3),
                        wheel(0.8, 1.3),
                    ],
                    seats: vec![
                        seat("driver", "driver", -0.4),
                        seat("passenger", "passenger", 0.4),
                    ],
                    ..gamecraft_world::Vehicle::default()
                },
            ));
            fresh.session_mut().replace_document(world);
            if aiming {
                let mut world = fresh.session().document().clone();
                let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
                let vehicle = crate_.vehicle().expect("the crate has its vehicle").clone();
                let mut seats = vehicle.seats.clone();
                seats.push(gamecraft_world::Seat {
                    id: "gunner".into(),
                    role: "gunner".into(),
                    position: [0.0, 0.6, 0.9],
                    exit: [1.6, 1.0, 0.9],
                    yaw_deg: 0.0,
                    camera: None,
                    eye: None,
                    door: true,
                    weapons: true,
                    posture: gamecraft_world::SeatPosture::Sit,
                    cushion: None,
                    feet: None,
                    clip: None,
                    hands: None,
                    steering_wheel: None,
                    mount: Some(
                        serde_json::from_value(json!({
                            "ring": "ring", "cradle": "cradle",
                            "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
                            "launcher": {"muzzle_velocity_mps": 800, "dispersion_mrad": 0}
                        }))
                        .unwrap(),
                    ),
                    controls: Vec::new(),
                });
                crate_.set_component(gamecraft_world::Component::Vehicle(
                    gamecraft_world::Vehicle { seats, ..vehicle },
                ));
                fresh.session_mut().replace_document(world);
            }
            ok(&mut fresh, "sim.start", json!({}));
            if id != "vehicle.enter" {
                ok(
                    &mut fresh,
                    "vehicle.enter",
                    json!({"entity": "Scout", "vehicle": "Crate",
                           "seat": if aiming { "gunner" } else { "driver" }}),
                );
            }
        }
        // The door commands' examples name the crate, which is no door in the example world
        // (making it one would change its hash): the door is given to the document the same
        // way, open for door.close and locked for door.unlock, which do nothing to a door
        // already so; `door.inspect` a running simulation.
        if id.starts_with("door.") && id != "door.add" {
            let mut world = fresh.session().document().clone();
            world
                .entity_mut(gamecraft_world::EntityId(1))
                .unwrap()
                .set_component(gamecraft_world::Component::Door(gamecraft_world::Door {
                    open: id == "door.close",
                    locked: id == "door.unlock",
                    ..gamecraft_world::Door::default()
                }));
            fresh.session_mut().replace_document(world);
            if id == "door.inspect" {
                ok(&mut fresh, "sim.start", json!({}));
            }
        }
        // The vehicle commands' examples need a vehicle on that body, given to the document
        // the same way; `vehicle.inspect` a running simulation. (The seat commands above
        // bring their own, with seats.)
        if id.starts_with("vehicle.")
            && !matches!(id, "vehicle.enter" | "vehicle.exit" | "vehicle.aim")
        {
            let mut world = fresh.session().document().clone();
            let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
            crate_.set_component(gamecraft_world::Component::Body(
                gamecraft_world::Body::default(),
            ));
            let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
                drive: z > 0.0,
                steer: z < 0.0,
                ..gamecraft_world::Wheel::at([x, 0.0, z])
            };
            let mut vehicle = gamecraft_world::Vehicle::on(vec![
                wheel(-0.8, -1.3),
                wheel(0.8, -1.3),
                wheel(-0.8, 1.3),
                wheel(0.8, 1.3),
            ]);
            // `vehicle.park` sets a parking brake: its example needs a vehicle whose
            // `brakes` block gives it one, and the simulation running.
            if id == "vehicle.park" {
                vehicle.brakes = Some(gamecraft_world::Brakes::default());
            }
            // `vehicle.repair` mends hit zones: its example needs one to mend, and the
            // simulation running.
            if id == "vehicle.repair" {
                vehicle.zones = vec![gamecraft_world::VehicleZone::boxed(
                    "engine",
                    [0.0, 0.5, -1.6],
                    [1.4, 0.8, 1.0],
                )];
            }
            crate_.set_component(gamecraft_world::Component::Vehicle(vehicle));
            fresh.session_mut().replace_document(world);
            if matches!(
                id,
                "vehicle.inspect" | "vehicle.repair" | "vehicle.park" | "vehicle.right"
            ) {
                ok(&mut fresh, "sim.start", json!({}));
            }
        }
        // The plate commands' examples need a plate that wears on the example world's Scout
        // (it wears none: giving it one would change its hash), and a running simulation.
        if id.starts_with("plate.") {
            let mut world = fresh.session().document().clone();
            world.materials.insert(
                "ceramic".into(),
                gamecraft_world::Material {
                    spall: None,
                    effect: None,
                    resistance_mpa: 5000.0,
                    hard: true,
                    ricochet_deg: 0.0,
                    deflect_mrad_per_m: 0.0,
                    density_kg_m3: None,
                    wear: Some(gamecraft_world::Wear {
                        radius_m: 0.025,
                        loss_m_per_j: 1e-5,
                        fails_after_j: Some(6000.0),
                    }),
                },
            );
            world
                .entity_mut(gamecraft_world::EntityId(3))
                .unwrap()
                .set_component(gamecraft_world::Component::Plates(
                    gamecraft_world::Plates {
                        plates: vec![gamecraft_world::Plate {
                            zone: "thorax".into(),
                            facing: gamecraft_world::PlateFacing::Front.into(),
                            material: "ceramic".into(),
                            thickness_m: 0.02,
                            ..gamecraft_world::Plate::default()
                        }],
                    },
                ));
            fresh.session_mut().replace_document(world);
            ok(&mut fresh, "sim.start", json!({}));
        }
        // The attachment commands' examples name a model with measured sockets
        // and a mount on it (derived data a bare world lacks): the engine's test world.
        if id.starts_with("attachment.") {
            fresh
                .session_mut()
                .replace_document(common::mounts::world());
        }
        // The launcher's part commands' examples name parts the example world's Scout does
        // not declare (giving it any would change its hash): the session's Scout declares
        // them before the simulation starts, which is no undo step.
        if id.starts_with("launcher.") {
            let mut world = fresh.session().document().clone();
            if let Some(scout) = world.entity_mut(gamecraft_world::EntityId(3))
                && let Some(mut launcher) = scout.launcher().cloned()
            {
                launcher.parts = Some(
                    serde_json::from_value(json!({
                        "cover": {"node": "port_cover",
                                  "states": {"closed": null, "open": "cover_open"}},
                        "bolt": {"node": "bolt_carrier",
                                 "states": {"home": null, "back": "bolt_back"}},
                        "selector": {"node": "selector", "at_start": "semi",
                                     "states": {"semi": null, "auto": "selector_auto"}}
                    }))
                    .unwrap(),
                );
                scout.set_component(gamecraft_world::Component::Launcher(launcher));
            }
            fresh.session_mut().replace_document(world);
            ok(&mut fresh, "sim.start", json!({}));
        }
        // The network session is the host's to give.
        if id.starts_with("net.") {
            fresh.set_net(Some(Box::new(StubNet)));
        }
        // The window's frame is the window's to give (the bridge tests give one too).
        if id == "view.screenshot" || id == "view.stats" {
            fresh = common::host_with_frame(fresh, json!({"view": "third_person"}));
        }
        ok(&mut fresh, id, c["example"].clone());
        ran += 1;
    }
    assert!(ran > 15, "{ran}");
}

#[test]
fn brief_filter_and_id_narrow_the_list() {
    let mut h = host();
    let brief = commands(&mut h, json!({"brief": true}));
    for c in &brief {
        let mut keys: Vec<&String> = c.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["enabled", "id", "params", "summary"], "{c}");
        assert!(!c["summary"].as_str().unwrap().contains(". "), "{c}");
    }
    let entity = commands(&mut h, json!({"filter": "ENTITY"}));
    assert!(entity.len() >= 6);
    assert!(entity.iter().all(|c| {
        let id = c["id"].as_str().unwrap();
        let label = c["label"].as_str().unwrap().to_lowercase();
        id.contains("entity") || label.contains("entity")
    }));
    let one = commands(&mut h, json!({"id": "sim.step"}));
    assert_eq!(one.len(), 1);
    assert_eq!(one[0]["id"], "sim.step");
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"id": "sim.stp"}}),
    );
    assert_eq!(reply["ok"], false);
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("did you mean `sim.step`"),
        "{reply}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"brief": 1}}),
    );
    assert!(
        reply["error"].as_str().unwrap().contains("`brief`"),
        "{reply}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"fliter": "x"}}),
    );
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("unknown parameter `fliter`"),
        "{reply}"
    );
}

#[test]
fn command_docs_matches_the_listing() {
    let h = host();
    let docs = h.command_docs();
    let ids: Vec<&str> = docs.iter().map(|d| d.id.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted);
    let render = docs.iter().find(|d| d.id == "view.render").unwrap();
    assert_eq!(render.scope, "host");
    assert!(!render.undoable);
    let names: Vec<&str> = render.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "path",
            "width",
            "height",
            "camera",
            "follow",
            "time_s",
            "shadow_filter",
            "shadow_radius_m",
            "hud",
            "loading",
            "ui",
            "screen",
            "menu_state",
            "for",
            "other",
            "exposure"
        ]
    );
    let filter = render
        .params
        .iter()
        .find(|p| p.name == "shadow_filter")
        .unwrap();
    assert_eq!(
        filter.allowed,
        ["hard", "pcf4", "pcf9", "pcf16", "pcss"],
        "the listing says what a filter may be"
    );
    assert!(!filter.required);
}

fn add(name: &str, x: f64) -> Value {
    json!({"command": "entity.add", "params": {"name": name, "position": [x, 0, 0]}})
}

fn batch(h: &mut Host, params: Value) -> Value {
    let reply = ask(h, json!({"id": 1, "method": "batch", "params": params}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply.get("ms").is_none(), "{reply}");
    reply["result"].clone()
}

#[test]
fn a_batch_runs_in_order_and_stops_at_the_first_error() {
    let mut h = empty_host();
    let r = batch(
        &mut h,
        json!({"intent": "three steps", "steps": [add("A", 0.0), add("B", 1.0), {"command": "world.inspect", "params": {"limit": 5}, "intent": "look"}]}),
    );
    assert_eq!(
        (r["completed"].clone(), r["failed"].clone()),
        (json!(3), json!(0))
    );
    let results = r["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["result"]["id"], 1);
    assert_eq!(results[1]["result"]["id"], 2);
    assert_eq!(results[2]["result"]["entity_count"], 2);
    assert!(r["ms"].is_number());

    let bad = json!({"command": "entity.remove", "params": {"id": 99}});
    let r = batch(
        &mut h,
        json!({"steps": [add("C", 2.0), bad.clone(), add("D", 3.0)]}),
    );
    assert_eq!(
        (r["completed"].clone(), r["failed"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(r["results"].as_array().unwrap().len(), 2);
    assert_eq!(r["results"][1]["ok"], false);
    assert!(
        r["results"][1]["error"]
            .as_str()
            .unwrap()
            .starts_with("entity.remove")
    );
    assert_eq!(h.session().document().entity_count(), 3);
    // Not a transaction: each step is its own undo step.
    ok(&mut h, "edit.undo", json!({}));
    assert_eq!(h.session().document().entity_count(), 2);

    let r = batch(
        &mut h,
        json!({"stopOnError": false, "steps": [add("E", 4.0), bad.clone(), add("F", 5.0)]}),
    );
    assert_eq!(
        (r["completed"].clone(), r["failed"].clone()),
        (json!(2), json!(1))
    );
    assert_eq!(h.session().document().entity_count(), 4);

    let r = batch(
        &mut h,
        json!({"terse": true, "stopOnError": false, "steps": [add("G", 6.0), bad, add("H", 7.0)]}),
    );
    assert!(r.get("results").is_none());
    assert_eq!(r["errors"].as_array().unwrap().len(), 1);
    assert_eq!(r["errors"][0]["step"], 1);
    assert_eq!(r["last"]["step"], 2);
    assert!(r["last"]["result"]["id"].is_number());
}

#[test]
fn a_batch_is_checked_before_anything_runs() {
    let mut h = empty_host();
    let too_many: Vec<Value> = (0..=MAX_BATCH_STEPS).map(|i| add("X", i as f64)).collect();
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "batch", "params": {"steps": too_many}}),
    );
    assert_eq!(reply["ok"], false);
    assert!(reply["error"].as_str().unwrap().contains("256"), "{reply}");
    for steps in [
        json!([add("A", 0.0), 5]),
        json!([add("A", 0.0), {"command": "entity.add", "parms": {}}]),
        json!([add("A", 0.0), {"params": {}}]),
        json!([add("A", 0.0), {"command": "world.inspect", "intent": 3}]),
    ] {
        let reply = ask(
            &mut h,
            json!({"id": 1, "method": "batch", "params": {"steps": steps}}),
        );
        assert_eq!(reply["ok"], false, "{reply}");
        assert!(
            reply["error"].as_str().unwrap().contains("steps[1]"),
            "{reply}"
        );
    }
    let reply = ask(&mut h, json!({"id": 1, "method": "batch", "params": {}}));
    assert!(
        reply["error"].as_str().unwrap().contains("missing `steps`"),
        "{reply}"
    );
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "batch", "params": {"steps": [], "intent": ["no"]}}),
    );
    assert!(
        reply["error"].as_str().unwrap().contains("`intent`"),
        "{reply}"
    );
    assert_eq!(h.session().document().entity_count(), 0);
}

#[test]
fn an_atomic_batch_is_all_or_nothing() {
    let mut h = empty_host();
    ok(
        &mut h,
        "entity.add",
        json!({"name": "First", "position": [0, 0, 0]}),
    );
    let before = h.session().document().clone();
    let revision = h.session().revision();

    let r = batch(
        &mut h,
        json!({"atomic": true, "steps": [add("A", 1.0), add("B", 2.0), {"command": "entity.remove", "params": {"id": 99}}, add("C", 3.0)]}),
    );
    assert_eq!(r["rolledBack"], true);
    assert_eq!(r["failed"], 1);
    assert_eq!(r["completed"], 2);
    assert_eq!(h.session().document(), &before);
    assert_eq!(h.session().revision(), revision);
    // The history is as before: one undo step, the first entity.
    ok(&mut h, "edit.undo", json!({}));
    assert_eq!(h.session().document().entity_count(), 0);
    assert!(!h.session().can_undo());
    ok(&mut h, "edit.redo", json!({}));

    let r = batch(
        &mut h,
        json!({"atomic": true, "terse": true, "steps": [add("A", 1.0), add("B", 2.0), add("C", 3.0)]}),
    );
    assert_eq!(
        (r["rolledBack"].clone(), r["completed"].clone()),
        (json!(false), json!(3))
    );
    assert_eq!(h.session().document().entity_count(), 4);
    ok(&mut h, "edit.undo", json!({}));
    assert_eq!(h.session().document(), &before);
}

#[test]
fn some_commands_cannot_be_part_of_an_atomic_batch() {
    let mut h = empty_host();
    for forbidden in ["file.new", "file.open", "edit.undo", "edit.redo"] {
        let r = batch(
            &mut h,
            json!({"atomic": true, "steps": [add("A", 1.0), {"command": forbidden}]}),
        );
        assert_eq!(r["rolledBack"], true, "{forbidden}");
        assert_eq!(r["completed"], 0);
        let error = r["results"][0]["error"].as_str().unwrap();
        assert!(error.starts_with(forbidden), "{error}");
        assert!(error.contains("atomic"), "{error}");
        assert_eq!(h.session().document().entity_count(), 0);
    }
}

#[test]
fn undo_and_redo_answer_with_the_history() {
    let mut h = empty_host();
    let error = err(&mut h, "edit.undo", json!({}));
    assert!(
        error.starts_with("edit.undo: ") && error.contains("nothing to undo"),
        "{error}"
    );
    let error = err(&mut h, "edit.redo", json!({}));
    assert!(error.contains("nothing to redo"), "{error}");
    ok(&mut h, "entity.add", json!({"position": [0, 0, 0]}));
    // The engine's own commands since 2026-12-11 (`edit_cmds.rs`): the answer says what went
    // and what is left, where the host's own said `{can_undo, can_redo}` only.
    assert_eq!(
        ok(&mut h, "edit.undo", json!({})),
        json!({
            "steps": 1,
            "changes": ["entity.add"],
            "can_undo": false,
            "can_redo": true,
            "undo_left": 0,
            "redo_left": 1,
        })
    );
    assert_eq!(
        ok(&mut h, "edit.redo", json!({})),
        json!({
            "steps": 1,
            "changes": ["entity.add"],
            "can_undo": true,
            "can_redo": false,
            "undo_left": 1,
            "redo_left": 0,
        })
    );
    // `steps` is a parameter now: more than the history holds names the nearest valid value,
    // and the refusal changes nothing.
    let (entities, revision) = (
        h.session().document().entity_count(),
        h.session().revision(),
    );
    let error = err(&mut h, "edit.undo", json!({"steps": 2}));
    assert!(
        error.starts_with("edit.undo: bad parameters: `steps` is 2")
            && error.contains("nearest valid value is 1"),
        "{error}"
    );
    assert_eq!(
        (
            h.session().document().entity_count(),
            h.session().revision()
        ),
        (entities, revision)
    );
    // The whole history goes in one command.
    ok(&mut h, "entity.add", json!({"position": [1, 0, 0]}));
    let r = ok(&mut h, "edit.undo", json!({"steps": 2}));
    assert_eq!(
        (
            r["steps"].clone(),
            r["changes"].clone(),
            r["can_undo"].clone()
        ),
        (json!(2), json!(["entity.add", "entity.add"]), json!(false)),
        "{r}"
    );
    ok(&mut h, "sim.start", json!({}));
    let error = err(&mut h, "edit.undo", json!({}));
    assert!(error.contains("sim.stop"), "{error}");
}

#[test]
fn intent_is_accepted_and_checked() {
    let mut h = empty_host();
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.execute", "params": {"command": "world.set", "params": {"seed": 3}, "intent": "a new seed"}}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let reply = ask(
        &mut h,
        json!({"id": 1, "method": "engine.execute", "params": {"command": "world.set", "params": {"seed": 4}, "intent": 5}}),
    );
    assert_eq!(reply["ok"], false);
    assert!(
        reply["error"].as_str().unwrap().contains("`intent`"),
        "{reply}"
    );
    assert_eq!(h.session().document().seed, 3);
}

#[test]
fn execute_runs_both_kinds_of_command() {
    let mut h = empty_host();
    let r = h
        .execute("entity.add", &json!({"name": "A", "position": [0, 0, 0]}))
        .unwrap();
    assert_eq!(r["id"], 1);
    assert_eq!(
        h.execute("edit.undo", &Value::Null).unwrap()["can_redo"],
        true
    );
    let e = h.execute("entity.add", &json!(3)).unwrap_err();
    assert!(e.starts_with("entity.add"), "{e}");
    let e = h.execute("edit.undo", &json!([1])).unwrap_err();
    assert!(e.starts_with("edit.undo"), "{e}");
}
