//! The team commands (`docs/design/ai.md`, *Teams*): `team.add`, `team.set`, `team.remove`
//! and `team.inspect` on the document and on the running world; what they refuse, naming the
//! parameter; `ai.inspect` with where a knowledge came from; a squad following its leader
//! round a wall over the navigation mesh; and the bounding overwatch through the commands.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

const PLAYER: u64 = 1;
const GUARD: u64 = 2;
const PATROL: u64 = 3;
const RESERVE: u64 = 4;
const WALL: u64 = 5;

/// A flat field in daylight: the player (blue) at [0, 20] facing north, a red guard at
/// [0, -20] facing south with a launcher, a red patrol 30 m east, a red character without a
/// behaviour 40 m west, and a wall 3 m wide, 2.2 m high and 1 m thick east of the guard. The
/// reds see `view_range_m` metres.
fn field(view_range_m: Value) -> Session {
    let mut s = Session::new(World::new("Field", 5));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, 20], "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000},
            {"type": "tags", "tags": ["player", "team:blue"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Guard", "at": [0, -20], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "launcher", "rate_s": 1},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5,
             "view_range_m": view_range_m},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Patrol", "at": [30, -20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "team": "red",
             "route": [[30, -20], [30, -40]], "view_range_m": view_range_m},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Reserve", "at": [-40, -20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["reserve", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Wall", "at": [2.5, -17], "components": [
            {"type": "shape", "kind": "box", "size": [3, 2.2, 1], "solid": true}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// The `team` component of entity `id` of the current world.
fn team_component(s: &mut Session, id: u64) -> Value {
    let e = ok(s, "entity.get", json!({"id": id}));
    e["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "team")
        .cloned()
        .expect("a team")
}

#[test]
fn team_add_makes_a_squad_and_team_inspect_lists_it() {
    let mut s = field(json!(100));
    let depth = undo_depth(&s);
    let answer = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["tag:squad"], "spacing_m": 4,
               "share_delay_s": 1, "share_loss": 0.5, "bound_s": 12}),
    );
    let team = &answer["team"];
    let id = team["id"].as_u64().unwrap();
    assert!(id > WALL);
    assert_eq!(team["name"], "Squad");
    assert_eq!(team["leader"], GUARD, "the first member by tag");
    assert_eq!(team["members"], json!([GUARD, PATROL]));
    assert_eq!(team["spacing_m"], 4.0);
    assert_eq!(team["share_delay_s"], 1.0);
    assert_eq!(team["share_loss"], 0.5);
    assert_eq!(team["bound_s"], 12.0);
    assert!(answer.get("behaviours_given").is_none(), "{answer}");
    // The team's entity stands where its leader stands, and carries only the team.
    let e = ok(&mut s, "entity.get", json!({"id": id}));
    assert_eq!(e["name"], "Squad");
    assert_eq!(e["position"], json!([0.0, 0.0, -20.0]));
    assert_eq!(
        team_component(&mut s, id),
        json!({
        "type": "team", "leader": GUARD, "members": [GUARD, PATROL], "spacing_m": 4.0,
        "share_delay_s": 1.0, "share_loss": 0.5, "bound_s": 12.0})
    );
    assert_eq!(undo_depth(&s), depth + 1, "one undo step");
    // The defaults are left out of the file, and a member without a behaviour gets one.
    let answer = ok(
        &mut s,
        "team.add",
        json!({"members": ["Reserve"], "at": [3, 3]}),
    );
    let id2 = answer["team"]["id"].as_u64().unwrap();
    assert_eq!(answer["team"]["name"], "Team");
    assert_eq!(answer["team"]["behaviours_given"], 1);
    assert_eq!(
        team_component(&mut s, id2),
        json!({"type": "team", "leader": RESERVE, "members": [RESERVE]})
    );
    let reserve = ok(&mut s, "entity.get", json!({"id": RESERVE}));
    assert!(
        reserve["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["type"] == "behaviour"),
        "{reserve}"
    );
    let e = ok(&mut s, "entity.get", json!({"id": id2}));
    assert_eq!(e["position"], json!([3.0, 0.0, 3.0]));
    // Inspect: one team, or every team; the members with their place in the file.
    let one = ok(&mut s, "team.inspect", json!({"team": "Squad"}));
    assert_eq!(one["teams"].as_array().unwrap().len(), 1);
    let t = &one["teams"][0];
    assert_eq!(t["id"], id);
    assert_eq!(t["leader"], GUARD);
    assert_eq!(t["leading"], GUARD);
    assert_eq!(t["playing"], false);
    assert_eq!(t["contact"], false);
    assert_eq!(t["overwatch"], json!({"phase": "none"}));
    assert_eq!(t["missing"], json!([]));
    let members = t["members"].as_array().unwrap();
    assert_eq!(members[0]["id"], GUARD);
    assert_eq!(members[0]["name"], "Guard");
    assert_eq!(members[0]["present"], true);
    assert_eq!(members[0]["down"], false);
    assert_eq!(members[0]["taken_over"], false);
    assert_eq!(members[0]["role"], "leader");
    assert_eq!(members[0]["rank"], 0);
    assert_eq!(members[0]["half"], 0);
    assert_eq!(members[1]["role"], "follower");
    assert_eq!(members[1]["rank"], 1);
    assert_eq!(members[1]["half"], 1);
    let all = ok(&mut s, "team.inspect", json!({}));
    assert_eq!(all["teams"].as_array().unwrap().len(), 2);
    assert_eq!(all["teams"][1]["id"], id2);
    // Undo takes the second team away with the behaviour it gave.
    s.undo().unwrap();
    assert!(
        ok(&mut s, "team.inspect", json!({}))["teams"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["id"] != id2)
    );
}

/// A leader that is the player's own character gets no behaviour from `team.add` or
/// `team.set` (2026-12-06): the leader the command names, one tagged `player`, or one an
/// agent drives while playing (an input stored by `sim.input`). It still leads: the file
/// forms up behind where its input takes it, and `team.inspect` names it as the leader. A
/// leader without a side is not held to one; a follower still is.
#[test]
fn a_player_leads_its_team_without_getting_a_behaviour() {
    let mut s = field(json!(100));
    let blue = |name: &str, at: Value| {
        json!({"name": name, "at": at, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["blue", "team:blue"]}]})
    };
    ok(&mut s, "entity.add", blue("Blue 1", json!([2, 24])));
    ok(&mut s, "entity.add", blue("Blue 2", json!([-2, 26])));
    fn id_of(s: &mut Session, name: &str) -> u64 {
        ok(s, "entity.get", json!({"id": name}))["id"]
            .as_u64()
            .unwrap()
    }
    fn has_behaviour(s: &mut Session, id: u64) -> bool {
        ok(s, "entity.get", json!({"id": id}))["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["type"] == "behaviour")
    }
    let blue1 = id_of(&mut s, "Blue 1");
    let blue2 = id_of(&mut s, "Blue 2");
    // The first member leads (left out), and is tagged `player`: it gets none.
    let answer = ok(
        &mut s,
        "team.add",
        json!({"name": "Blue", "members": ["Player", "Blue 1", "Blue 2"], "spacing_m": 3}),
    );
    assert_eq!(
        answer["team"]["behaviours_given"], 2,
        "not the player's: {answer}"
    );
    assert_eq!(answer["team"]["leader"], PLAYER);
    assert!(
        !has_behaviour(&mut s, PLAYER),
        "the player has no behaviour"
    );
    assert!(has_behaviour(&mut s, blue1) && has_behaviour(&mut s, blue2));
    // On the document the player leads, and the others rank behind it.
    let t = &ok(&mut s, "team.inspect", json!({"team": "Blue"}))["teams"][0];
    assert_eq!(t["leading"], PLAYER);
    assert_eq!(t["members"][0]["role"], "leader");
    assert_eq!(t["members"][0]["rank"], 0);
    assert_eq!(t["members"][1]["rank"], 1);
    assert_eq!(t["members"][2]["rank"], 2);
    // Playing, without the reds (they would put the team in contact): the player walks north
    // on its own input and the file forms up behind it, led by a character without a
    // behaviour.
    s.run("sim.start", &Value::Null).unwrap();
    for name in ["Guard", "Patrol", "Reserve"] {
        ok(&mut s, "entity.remove", json!({"id": name}));
    }
    ok(
        &mut s,
        "sim.input",
        json!({"entity": "Player", "forward": 1, "yaw_deg": 0}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 600}));
    let t = &ok(&mut s, "team.inspect", json!({"team": "Blue"}))["teams"][0];
    assert_eq!(t["leading"], PLAYER, "it still leads: {t}");
    assert_eq!(t["contact"], false, "{t}");
    assert!(!has_behaviour(&mut s, PLAYER), "still no behaviour");
    let player = ok(&mut s, "entity.get", json!({"id": PLAYER}))["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect::<Vec<_>>();
    assert!(player[2] < 10.0, "it walked north on its input: {player:?}");
    for (id, rank) in [(blue1, 1.0), (blue2, 2.0)] {
        let at = ok(&mut s, "entity.get", json!({"id": id}))["position"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect::<Vec<_>>();
        let (dx, dz) = (at[0] - player[0], at[2] - player[2]);
        let d = (dx * dx + dz * dz).sqrt();
        assert!(
            (d - rank * 3.0).abs() <= 2.0,
            "member {id} is {d:.2} m behind"
        );
        assert!(
            at[2] > player[2],
            "member {id} is behind the player: {at:?}"
        );
    }
    // A member an agent drives gets none either: Blue 3 has a stored input.
    ok(&mut s, "entity.add", blue("Blue 3", json!([0, 30])));
    ok(
        &mut s,
        "sim.input",
        json!({"entity": "Blue 3", "forward": 0, "yaw_deg": 0}),
    );
    let answer = ok(
        &mut s,
        "team.set",
        json!({"team": "Blue", "members": ["Player", "Blue 1", "Blue 2", "Blue 3"]}),
    );
    assert!(answer["team"].get("behaviours_given").is_none(), "{answer}");
    let blue3 = id_of(&mut s, "Blue 3");
    assert!(!has_behaviour(&mut s, blue3));
    // A leader without a side is not held to one; a follower still is.
    s.run("sim.stop", &json!({})).unwrap();
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Lonely", "at": [0, 30], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["player"]}]}),
    );
    let lonely = id_of(&mut s, "Lonely");
    let answer = ok(
        &mut s,
        "team.add",
        json!({"members": ["Lonely", "Reserve"]}),
    );
    assert_eq!(answer["team"]["behaviours_given"], 1);
    assert_eq!(answer["team"]["leader"], lonely);
    refuse(
        &mut s,
        "team.add",
        json!({"members": ["Guard", "Patrol", "Lonely"]}),
        &["`members`", "side"],
    );
    // A leader the data names gets none when it has none, player or not; left out, the first
    // member is the leader and gets one as any member does. team.set never gives the leader
    // one.
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Chief", "at": [0, 40], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    let chief = id_of(&mut s, "Chief");
    let answer = ok(
        &mut s,
        "team.add",
        json!({"name": "Staff", "members": ["Chief", "Guard", "Patrol"], "leader": "Chief"}),
    );
    assert!(answer["team"].get("behaviours_given").is_none(), "{answer}");
    assert!(!has_behaviour(&mut s, chief));
    let t = &ok(&mut s, "team.inspect", json!({"team": "Staff"}))["teams"][0];
    assert_eq!(t["leading"], chief, "{t}");
    assert_eq!(t["members"][0]["role"], "leader");
    let answer = ok(&mut s, "team.set", json!({"team": "Staff", "spacing_m": 5}));
    assert!(answer["team"].get("behaviours_given").is_none(), "{answer}");
    assert!(!has_behaviour(&mut s, chief));
    ok(&mut s, "team.remove", json!({"team": "Staff"}));
    let answer = ok(
        &mut s,
        "team.add",
        json!({"name": "Staff", "members": ["Chief", "Guard", "Patrol"]}),
    );
    assert_eq!(answer["team"]["behaviours_given"], 1, "{answer}");
    assert!(has_behaviour(&mut s, chief));
}

#[test]
fn team_set_changes_only_what_is_given() {
    let mut s = field(json!(100));
    let id = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol"]}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    let answer = ok(
        &mut s,
        "team.set",
        json!({"team": "Squad", "spacing_m": 6, "leader": "Patrol"}),
    );
    assert_eq!(answer["team"]["id"], id);
    assert_eq!(answer["team"]["leader"], PATROL);
    assert_eq!(answer["team"]["spacing_m"], 6.0);
    assert!(
        answer["team"].get("share_delay_s").is_none(),
        "still the default"
    );
    assert_eq!(
        team_component(&mut s, id),
        json!({
        "type": "team", "leader": PATROL, "members": [GUARD, PATROL], "spacing_m": 6.0})
    );
    // Members replace the list; the leader must be among them; a member new to the team may
    // be of the same side; the name changes.
    let answer = ok(
        &mut s,
        "team.set",
        json!({"team": id, "members": ["Patrol", "Reserve"], "name": "Section",
               "share_loss": 0.1, "bound_s": 30, "share_delay_s": 0}),
    );
    assert_eq!(answer["team"]["name"], "Section");
    assert_eq!(answer["team"]["members"], json!([PATROL, RESERVE]));
    assert_eq!(
        answer["team"]["behaviours_given"], 1,
        "the Reserve got a behaviour"
    );
    assert_eq!(answer["team"]["leader"], PATROL);
    assert_eq!(
        team_component(&mut s, id),
        json!({
        "type": "team", "leader": PATROL, "members": [PATROL, RESERVE], "spacing_m": 6.0,
        "share_delay_s": 0.0, "share_loss": 0.1, "bound_s": 30.0})
    );
    // The inspect follows: Patrol leads, the Reserve follows.
    let t = &ok(&mut s, "team.inspect", json!({"team": "Section"}))["teams"][0];
    assert_eq!(t["leading"], PATROL);
    assert_eq!(t["members"][1]["id"], RESERVE);
    assert_eq!(t["members"][1]["role"], "follower");
    // `leader: null` leaves the leading to the first member by id.
    let answer = ok(
        &mut s,
        "team.set",
        json!({"team": "Section", "leader": null}),
    );
    assert_eq!(answer["team"]["leader"], Value::Null);
    assert_eq!(team_component(&mut s, id)["leader"], Value::Null);
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["leader"], Value::Null);
    assert_eq!(t["leading"], PATROL, "the first member by id");
}

#[test]
fn the_numbers_of_the_reports_are_taken_by_the_team_commands_and_shown_by_inspect() {
    // (2026-12-11) `report_moved_m`, `report_every_s` and `report_down` are the team's, as
    // its other numbers: given to `team.add` and `team.set`, written only when they differ
    // from the defaults (50 m, 5 s, on), shown by `team.inspect` and documented by
    // `component.list`.
    let mut s = field(json!(100));
    let answer = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol"], "report_moved_m": 25,
               "report_every_s": 10, "report_down": false}),
    );
    let id = answer["team"]["id"].as_u64().unwrap();
    assert_eq!(answer["team"]["report_moved_m"], 25.0);
    assert_eq!(answer["team"]["report_every_s"], 10.0);
    assert_eq!(answer["team"]["report_down"], false);
    assert_eq!(
        team_component(&mut s, id),
        json!({
        "type": "team", "leader": GUARD, "members": [GUARD, PATROL], "report_moved_m": 25.0,
        "report_every_s": 10.0, "report_down": false})
    );
    let t = &ok(&mut s, "team.inspect", json!({"team": "Squad"}))["teams"][0];
    assert_eq!(
        (t["report_moved_m"].as_f64(), t["report_every_s"].as_f64()),
        (Some(25.0), Some(10.0))
    );
    assert_eq!(t["report_down"], false);
    // Back to the defaults: the field goes from the file, and the answer of `team.set` leaves
    // it out again; one not given is as it was.
    let answer = ok(
        &mut s,
        "team.set",
        json!({"team": "Squad", "report_down": true, "report_every_s": 5}),
    );
    assert_eq!(
        answer["team"]["report_moved_m"], 25.0,
        "not given: as it was"
    );
    assert!(answer["team"].get("report_every_s").is_none(), "{answer}");
    assert!(answer["team"].get("report_down").is_none(), "{answer}");
    assert_eq!(
        team_component(&mut s, id),
        json!({"type": "team", "leader": GUARD, "members": [GUARD, PATROL], "report_moved_m": 25.0})
    );
    // A team made without them has the defaults, and nothing of them in its file or its
    // answer; the inspect shows the defaults.
    let answer = ok(
        &mut s,
        "team.add",
        json!({"name": "Reserves", "members": ["Reserve"]}),
    );
    for key in ["report_moved_m", "report_every_s", "report_down"] {
        assert!(answer["team"].get(key).is_none(), "{answer}");
    }
    assert_eq!(
        team_component(&mut s, answer["team"]["id"].as_u64().unwrap()),
        json!({"type": "team", "leader": RESERVE, "members": [RESERVE]})
    );
    let all = ok(&mut s, "team.inspect", json!({}));
    let reserves = all["teams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Reserves")
        .unwrap();
    assert_eq!(
        (
            reserves["report_moved_m"].as_f64(),
            reserves["report_every_s"].as_f64()
        ),
        (Some(50.0), Some(5.0))
    );
    assert_eq!(reserves["report_down"], true);
    // `component.list` documents the three, and its example shows them.
    let list = ok(&mut s, "component.list", json!({}));
    let team = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "team")
        .unwrap();
    let names: Vec<&str> = team["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    for name in ["report_moved_m", "report_every_s", "report_down"] {
        assert!(names.contains(&name), "{names:?}");
    }
    assert_eq!(team["example"]["report_moved_m"], 25.0);
    assert_eq!(team["example"]["report_every_s"], 10.0);
    assert_eq!(team["example"]["report_down"], false);
}

#[test]
fn team_remove_takes_the_component_and_the_entity_when_it_carries_nothing_else() {
    let mut s = field(json!(100));
    let id = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard"]}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    let before = ok(&mut s, "entity.get", json!({"id": id}));
    let answer = ok(&mut s, "team.remove", json!({"team": "Squad"}));
    assert_eq!(
        answer["removed"],
        json!({"id": id, "name": "Squad", "entity": true}),
        "{answer} from {before}"
    );
    assert!(
        s.run("entity.get", &json!({"id": id})).is_err(),
        "the entity is gone"
    );
    assert!(
        ok(&mut s, "team.inspect", json!({}))["teams"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    s.undo().unwrap();
    assert!(team_component(&mut s, id)["members"] == json!([GUARD]));
    // A team on a character's own entity: the character stays, the component goes.
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": GUARD, "component": {"type": "team", "members": [GUARD]}}),
    );
    let answer = ok(&mut s, "team.remove", json!({"team": "Guard"}));
    assert_eq!(answer["removed"]["entity"], false, "{answer}");
    assert_eq!(answer["removed"]["id"], GUARD);
    let e = ok(&mut s, "entity.get", json!({"id": GUARD}));
    assert!(
        e["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["type"] != "team")
    );
    assert!(
        e["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["type"] == "character")
    );
}

#[test]
fn the_team_commands_refuse_what_they_cannot_do_naming_the_parameter() {
    let mut s = field(json!(100));
    ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol"]}),
    );
    for (params, needles) in [
        (
            json!({"members": "Reserve"}),
            vec!["`members` must be array"],
        ),
        (json!({"members": []}), vec!["`members` lists 0"]),
        (
            json!({"members": [1.5]}),
            vec!["`members` holds", "whole number"],
        ),
        (json!({"members": ["Nobody"]}), vec!["`members`", "Nobody"]),
        (
            json!({"members": ["Wall"]}),
            vec!["`members` names entity", "Wall", "not a character"],
        ),
        (
            json!({"members": ["tag:nobody"]}),
            vec!["`members`: no character has the tag"],
        ),
        (
            json!({"members": ["Reserve", "Reserve"]}),
            vec!["`members` names character", "Reserve", "twice"],
        ),
        (
            json!({"members": ["tag:reserve", "Reserve"]}),
            vec!["`members` names character", "Reserve", "twice"],
        ),
        (
            json!({"members": ["Reserve", "Guard"]}),
            vec!["`members` names entity", "Guard", "already in team"],
        ),
        (
            json!({"members": ["Guard", "Player"]}),
            vec![
                "`members` names entity",
                "Player",
                "not of the leader's side",
            ],
        ),
        (
            json!({"members": ["Player", "Reserve"]}),
            vec![
                "`members` names entity",
                "Reserve",
                "not of the leader's side",
            ],
        ),
        (
            json!({"members": ["Reserve"], "leader": PATROL}),
            vec!["`leader` is entity", "not among `members`"],
        ),
        (
            json!({"members": ["Reserve"], "spacing_m": 0.5}),
            vec!["`spacing_m` is 0.5", "1 to 100"],
        ),
        (
            json!({"members": ["Reserve"], "share_delay_s": 4000}),
            vec!["`share_delay_s` is 4000"],
        ),
        (
            json!({"members": ["Reserve"], "share_loss": 2}),
            vec!["`share_loss` is 2"],
        ),
        (
            json!({"members": ["Reserve"], "bound_s": 0}),
            vec!["`bound_s` is 0"],
        ),
        (
            json!({"name": "x".repeat(201), "members": ["Reserve"]}),
            vec!["name"],
        ),
        (
            // The team's entity goes on the ground: `position` is not a parameter.
            json!({"members": ["Reserve"], "at": [0, 0], "position": [0, 0, 0]}),
            vec![
                "unknown parameter `position`",
                "bound_s, report_moved_m, report_every_s, report_down, formation, at",
            ],
        ),
        (
            json!({"members": ["Reserve"], "report_moved_m": 0.5}),
            vec!["`report_moved_m` is 0.5", "1 to 1000 metres"],
        ),
        (
            json!({"members": ["Reserve"], "report_moved_m": 1001}),
            vec!["`report_moved_m` is 1001", "nearest: 1000"],
        ),
        (
            json!({"members": ["Reserve"], "report_every_s": 0}),
            vec![
                "`report_every_s` is 0",
                "0.1 to 3600 seconds",
                "nearest: 0.1",
            ],
        ),
        (
            json!({"members": ["Reserve"], "report_every_s": 3601}),
            vec!["`report_every_s` is 3601"],
        ),
        (
            json!({"members": ["Reserve"], "report_down": "yes"}),
            vec!["`report_down` must be boolean"],
        ),
        (json!({"members": ["Reserve"], "at": [0]}), vec!["`at`"]),
    ] {
        refuse(&mut s, "team.add", params, &needles);
    }
    refuse(
        &mut s,
        "team.add",
        json!({"name": "Squad"}),
        &["missing `members`"],
    );
    refuse(
        &mut s,
        "team.set",
        json!({"team": "Nobody", "spacing_m": 4}),
        &["`team`", "Nobody"],
    );
    refuse(
        &mut s,
        "team.set",
        json!({"team": "Wall", "spacing_m": 4}),
        &["`team` names entity", "Wall", "no `team` component"],
    );
    refuse(
        &mut s,
        "team.set",
        json!({"team": "Squad", "members": ["Player", "Guard"]}),
        &[
            "`members` names entity",
            "Player",
            "not of the leader's side",
        ],
    );
    refuse(
        &mut s,
        "team.set",
        json!({"team": "Squad", "leader": "Reserve"}),
        &["`leader` is entity", "not among the members"],
    );
    refuse(
        &mut s,
        "team.set",
        json!({"team": "Squad", "bound_s": 0.5}),
        &["`bound_s` is 0.5"],
    );
    for (params, needles) in [
        (
            json!({"team": "Squad", "report_moved_m": -1}),
            vec!["`report_moved_m` is -1", "1 to 1000 metres"],
        ),
        (
            json!({"team": "Squad", "report_every_s": 0.01}),
            vec!["`report_every_s` is 0.01"],
        ),
        (
            json!({"team": "Squad", "report_down": 1}),
            vec!["`report_down` must be boolean"],
        ),
    ] {
        refuse(&mut s, "team.set", params, &needles);
    }
    refuse(
        &mut s,
        "team.remove",
        json!({"team": "Wall"}),
        &["`team` names entity", "Wall", "no `team` component"],
    );
    refuse(&mut s, "team.remove", json!({}), &["missing `team`"]);
    refuse(
        &mut s,
        "team.inspect",
        json!({"team": "Nobody"}),
        &["`team`", "Nobody"],
    );
    refuse(
        &mut s,
        "team.inspect",
        json!({"team": "Wall"}),
        &["`team`", "Wall", "no `team` component"],
    );
    // The squad is as it was given: the refusals changed nothing, and the Reserve got no
    // behaviour from them.
    let all = ok(&mut s, "team.inspect", json!({}));
    assert_eq!(all["teams"].as_array().unwrap().len(), 1);
    let reserve = ok(&mut s, "entity.get", json!({"id": RESERVE}));
    assert!(
        reserve["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["type"] != "behaviour"),
        "{reserve}"
    );
}

#[test]
fn while_playing_the_commands_act_on_the_running_world_and_the_squad_follows() {
    let mut s = field(json!(10));
    let id = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol"], "spacing_m": 3}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    let before = s.document().clone();
    s.run("sim.start", &Value::Null).unwrap();
    // The guard stands facing south; the patrol leaves its route and keeps 3 m behind it.
    ok(&mut s, "sim.step", json!({"ticks": 1500}));
    let patrol = ok(&mut s, "entity.get", json!({"id": PATROL}));
    let at = patrol["position"].as_array().unwrap();
    assert!(
        (at[0].as_f64().unwrap()).abs() < 1.5 && (-24.0..-22.0).contains(&at[2].as_f64().unwrap()),
        "{at:?}"
    );
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["playing"], true);
    assert_eq!(t["contact"], false);
    assert_eq!(t["overwatch"], json!({"phase": "none"}), "{t}");
    assert_eq!(t["members"][1]["rank"], 1);
    assert_eq!(t["members"][1]["half"], 1);
    // A command on the running world: the document is untouched (rule 6).
    let answer = ok(&mut s, "team.set", json!({"team": "Squad", "spacing_m": 6}));
    assert_eq!(answer["team"]["spacing_m"], 6.0);
    assert_eq!(
        *s.document(),
        before,
        "the document is untouched while playing"
    );
    ok(&mut s, "sim.step", json!({"ticks": 600}));
    let patrol = ok(&mut s, "entity.get", json!({"id": PATROL}));
    let z = patrol["position"][2].as_f64().unwrap();
    assert!((-27.0..-25.0).contains(&z), "6 m behind now: {z}");
    // A member taken over by an agent still has its place; a member that is down has none.
    ok(
        &mut s,
        "sim.input",
        json!({"entity": "Patrol", "forward": 1, "yaw_deg": 90}),
    );
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["members"][1]["taken_over"], true);
    assert_eq!(t["members"][1]["role"], "follower");
    ok(&mut s, "sim.release", json!({"entity": "Patrol"}));
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": PATROL, "component": {"type": "health", "max": 100, "current": 0}}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["members"][1]["down"], true);
    assert_eq!(t["members"][1]["role"], Value::Null, "no member while down");
    assert_eq!(t["members"][1]["rank"], Value::Null);
    // A member removed from the running world is missing, and the file closes up.
    ok(&mut s, "entity.remove", json!({"id": PATROL}));
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["members"][1]["present"], false);
    assert_eq!(t["missing"], json!([PATROL]));
    assert_eq!(t["leading"], GUARD);
    // Removing the team while playing: the squad is gone from the running world, not from
    // the document.
    ok(&mut s, "team.remove", json!({"team": id}));
    assert!(
        ok(&mut s, "team.inspect", json!({}))["teams"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let kept = s
        .document()
        .entity(EntityId(id))
        .and_then(|e| e.team().map(|t| t.members.clone()))
        .expect("the document keeps the team");
    assert_eq!(kept, vec![EntityId(GUARD), EntityId(PATROL)]);
}

/// The field with a long wall across the way north of the guard, its east end at x = 6.
fn walled_field() -> Session {
    let mut s = field(json!(10));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Long wall", "at": [-6, -32], "components": [
            {"type": "shape", "kind": "box", "size": [24, 2.2, 1], "solid": true}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Walker", "at": [2, -16], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "idle", "team": "red", "path": "nav", "view_range_m": 10}]}),
    );
    // The guard leads: it patrols north from [0, -20] round the wall's east end, on the mesh.
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": GUARD, "component": {"type": "behaviour", "mode": "patrol", "team": "red",
            "path": "nav", "view_range_m": 10, "route": [[0, -20], [0, -120]]}}),
    );
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": PATROL, "component": {"type": "behaviour", "mode": "idle", "team": "red",
            "path": "nav", "view_range_m": 10}}),
    );
    ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Walker", "Patrol"], "spacing_m": 3}),
    );
    s
}

#[test]
fn a_squad_follows_its_leader_round_a_wall_over_the_navigation_mesh() {
    let mut s = walled_field();
    s.run("sim.start", &Value::Null).unwrap();
    // The leader walks north round the wall; the followers take the same way, each to its
    // place behind it.
    let followers = [WALL + 2, PATROL];
    let mut crossed_at: Vec<Option<u64>> = vec![None; 2];
    for step in 1..=60_u64 {
        ok(&mut s, "sim.step", json!({"ticks": 30}));
        for (i, id) in followers.into_iter().enumerate() {
            let e = ok(&mut s, "entity.get", json!({"id": id}));
            let z = e["position"][2].as_f64().unwrap();
            if crossed_at[i].is_none() && z < -33.0 {
                crossed_at[i] = Some(step * 30);
            }
        }
    }
    assert!(crossed_at.iter().all(Option::is_some), "{crossed_at:?}");
    // The leader walked on north; the file closed up behind it, each at its place by id.
    let leader = ok(&mut s, "entity.get", json!({"id": GUARD}));
    let lz = leader["position"][2].as_f64().unwrap();
    // 32 to 50 m on: round the east end of the wall by the shortest way. The lower end of
    // the window moved with the path search of 2026-12-05 (a portal is crossed where the walk
    // comes nearest to it, not at its midpoint): the way round the wall is a few metres
    // shorter than before, and the leader is at -66 after 30 s, past the old -62.
    assert!((-70.0..-52.0).contains(&lz), "{leader:?}");
    let ahead = gamecraft_math::yaw_forward(leader["rotation_y_deg"].as_f64().unwrap());
    for (rank, id) in [(1.0, PATROL), (2.0, WALL + 2)] {
        let e = ok(&mut s, "entity.get", json!({"id": id}));
        let at = e["position"].as_array().unwrap();
        let (dx, dz) = (
            at[0].as_f64().unwrap() - leader["position"][0].as_f64().unwrap(),
            at[2].as_f64().unwrap() - lz,
        );
        let d = (dx * dx + dz * dz).sqrt();
        assert!(
            d <= rank * 3.0 + 3.0,
            "follower {id} is {d:.2} m from the leader at {:?}: {at:?}",
            leader["position"]
        );
        let along = ahead.x * dx + ahead.z * dz;
        assert!(
            along <= 0.5,
            "follower {id} is {along:.2} m ahead of the leader"
        );
    }
    // The patrol never walked its own route on the far east.
    let patrol = ok(&mut s, "entity.get", json!({"id": PATROL}))["position"]
        .as_array()
        .unwrap()
        .clone();
    assert!(patrol[0].as_f64().unwrap() < 20.0, "{patrol:?}");
}

#[test]
fn in_contact_the_inspect_shows_the_overwatch_and_the_ai_inspect_who_told() {
    let mut s = field(json!(100));
    // The reserve, far west behind its own wall, is told what the others see.
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Reserve wall", "at": [-40, -23], "components": [
            {"type": "shape", "kind": "box", "size": [3, 2.2, 1], "solid": true}]}),
    );
    ok(
        &mut s,
        "ai.set",
        json!({"entity": ["Guard", "Patrol", "Reserve"], "spot_time_s": 0.5, "cover_search_m": 8,
               "calm_s": 600}),
    );
    let id = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol", "Reserve"], "share_delay_s": 1,
               "bound_s": 6}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 60}));
    // The guard sees the player: contact, and the team takes cover.
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["contact"], true, "{t}");
    assert_eq!(t["overwatch"]["phase"], "take_cover", "{t}");
    let guard = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(guard["squad"]["id"], id);
    assert_eq!(guard["squad"]["role"], "leader");
    assert_eq!(guard["squad"]["rank"], 0);
    let known = guard["knowledge"].as_array().unwrap();
    assert_eq!(known.len(), 1, "{guard}");
    assert_eq!(known[0]["entity"], PLAYER);
    assert_eq!(known[0]["from"], Value::Null, "the guard sees it itself");
    // A second later the reserve, behind its wall, is told: by one of the others, not seen.
    ok(&mut s, "sim.step", json!({"ticks": 60}));
    let reserve = ok(&mut s, "ai.inspect", json!({"entity": "Reserve"}));
    assert_eq!(reserve["squad"]["role"], "follower");
    assert_eq!(reserve["squad"]["rank"], 2);
    let known = reserve["knowledge"].as_array().unwrap();
    assert_eq!(known.len(), 1, "{reserve}");
    assert_eq!(known[0]["entity"], PLAYER);
    assert!(
        known[0]["from"] == GUARD || known[0]["from"] == PATROL,
        "told by a member: {}",
        known[0]["from"]
    );
    assert_eq!(known[0]["seen"], false);
    assert!(known[0]["knowledge"].as_f64().unwrap() >= 0.25);
    assert_eq!(reserve["alertness"], "aware");
    // The bounding overwatch goes on: steps of six seconds, the halves swapping.
    let mut phases = Vec::new();
    for _ in 0..40 {
        ok(&mut s, "sim.step", json!({"ticks": 30}));
        let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
        phases.push(format!(
            "{}:{}",
            t["overwatch"]["phase"].as_str().unwrap_or("null"),
            t["overwatch"]["step"].as_u64().unwrap_or(u64::MAX)
        ));
        if t["overwatch"]["phase"] == "bound" {
            let left = t["overwatch"]["left_s"].as_f64().unwrap();
            assert!(left > 0.0 && left <= 6.0, "{t}");
            assert!(t["overwatch"]["moving_half"].as_u64().unwrap() <= 1);
        }
    }
    assert!(
        phases.iter().any(|p| p.starts_with("bound:1")),
        "the halves swap: {phases:?}"
    );
    assert!(
        phases.iter().any(|p| p.starts_with("bound:2")),
        "{phases:?}"
    );
}

/// `formation` names the shape the followers keep out of contact (2026-12-08): set by name,
/// the game master's `column` being the file; refused naming the parameter; written to the
/// document only when it is not the file; and shown by `team.inspect`.
#[test]
fn team_set_formation_by_name() {
    let mut s = field(json!(10));
    let id = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol"], "formation": "wedge"}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["formation"], "wedge", "{t}");
    assert_eq!(t["waiting_for"], Value::Null, "not playing: nobody waits");
    assert_eq!(team_component(&mut s, id)["formation"], "wedge");
    ok(
        &mut s,
        "team.set",
        json!({"team": "Squad", "formation": "line"}),
    );
    assert_eq!(team_component(&mut s, id)["formation"], "line");
    ok(
        &mut s,
        "team.set",
        json!({"team": "Squad", "formation": "column"}),
    );
    let c = team_component(&mut s, id);
    assert!(c.get("formation").is_none(), "a column is the file: {c}");
    assert_eq!(
        ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0]["formation"],
        "file"
    );
    ok(
        &mut s,
        "team.set",
        json!({"team": "Squad", "formation": "file"}),
    );
    refuse(
        &mut s,
        "team.set",
        json!({"team": "Squad", "formation": "square"}),
        &["`formation` is square", "file, wedge, line"],
    );
    refuse(
        &mut s,
        "team.add",
        json!({"name": "Bad", "members": ["Reserve"], "formation": "blob"}),
        &["`formation` is blob"],
    );
}

/// A flat field where a leader patrols north with one follower 25 m behind its place and a
/// wall 60 m wide between them: the follower walks into the wall and is held there.
fn lagging_field() -> (Session, u64, u64) {
    let mut s = Session::new(World::new("Lag", 13));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 1024, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    run(
        "entity.add",
        json!({"name": "Leader", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "route": [[0, 0], [0, -400]]}]}),
    );
    let laggard = run(
        "entity.add",
        json!({"name": "Laggard", "at": [0, 28], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "idle"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    run(
        "entity.add",
        json!({"name": "Wall", "at": [0, 12], "components": [
            {"type": "shape", "kind": "box", "size": [60, 3, 1], "solid": true}]}),
    );
    let team = run(
        "team.add",
        json!({"name": "File", "members": ["Leader", "Laggard"]}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    (s, team, laggard)
}

/// A leader waits for a follower that falls behind (2026-12-08): `team.inspect` says which
/// one and how long it waits at most; after the time the leader goes on, whatever keeps the
/// follower back.
#[test]
fn a_leader_waits_for_a_follower_and_inspect_says_which_one() {
    let (mut s, team, laggard) = lagging_field();
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    let t = &ok(&mut s, "team.inspect", json!({"team": team}))["teams"][0];
    let waiting = &t["waiting_for"];
    assert_eq!(waiting["id"], laggard, "{t}");
    assert_eq!(waiting["name"], "Laggard");
    assert!(waiting["since_tick"].as_u64().unwrap() <= 1, "{waiting}");
    let left = waiting["max_left_s"].as_f64().unwrap();
    assert!((29.9..=30.0).contains(&left), "{waiting}");
    // Ten seconds on it still waits, with twenty seconds left at most.
    ok(&mut s, "sim.step", json!({"ticks": 600}));
    let t = &ok(&mut s, "team.inspect", json!({"team": team}))["teams"][0];
    let left = t["waiting_for"]["max_left_s"].as_f64().unwrap();
    assert!((19.9..=20.1).contains(&left), "{}", t["waiting_for"]);
    let leader = ok(&mut s, "entity.get", json!({"id": "Leader"}));
    assert!(
        leader["position"][2].as_f64().unwrap().abs() < 0.05,
        "the leader stood: {}",
        leader["position"]
    );
    // Thirty seconds after it began, the leader goes on.
    ok(&mut s, "sim.step", json!({"ticks": 1200}));
    let t = &ok(&mut s, "team.inspect", json!({"team": team}))["teams"][0];
    assert_eq!(t["waiting_for"], Value::Null, "{t}");
    ok(&mut s, "sim.step", json!({"ticks": 600}));
    let leader = ok(&mut s, "entity.get", json!({"id": "Leader"}));
    assert!(
        leader["position"][2].as_f64().unwrap() < -8.0,
        "the leader walked on: {}",
        leader["position"]
    );
    let held = ok(&mut s, "entity.get", json!({"id": laggard}));
    assert!(
        held["position"][2].as_f64().unwrap() > 11.0,
        "the laggard is still held by the wall: {}",
        held["position"]
    );
    assert_eq!(t["contact"], false);
}

/// `contact` and `contact_lost` are events a trigger waits for, with the member and the enemy
/// as `$who` and `$target` (2026-12-08): said once each.
#[test]
fn contact_and_contact_lost_run_triggers_with_who_and_target() {
    // A view of 60 m: the player 40 m off is seen, 140 m off is not, even from where the
    // search ends.
    let mut s = field(json!(60));
    let id = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard", "Patrol"]}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "met", "when": {"event": "contact", "who": "Guard", "target": "Player"},
                "do": [{"command": "var.set", "params": {"name": "met", "add": 1}},
                       {"command": "message.show", "params": {"text": "{who} knows {target}"}}]}),
    )
    .unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "lost", "when": {"event": "contact_lost"},
                "do": [{"command": "var.set", "params": {"name": "lost", "add": 1}}]}),
    )
    .unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "never", "when": {"event": "contact", "who": "Patrol"},
                "do": [{"command": "var.set", "params": {"name": "never", "add": 1}}]}),
    )
    .unwrap();
    s.run("sim.start", &Value::Null).unwrap();
    let r = ok(&mut s, "sim.step", json!({"ticks": 2}));
    let contact: Vec<&Value> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "contact")
        .collect();
    assert_eq!(contact.len(), 1, "{}", r["events"]);
    let c = contact[0];
    assert_eq!(
        (
            c["team"].as_u64(),
            c["entity"].as_u64(),
            c["enemy"].as_u64()
        ),
        (Some(id), Some(GUARD), Some(PLAYER)),
        "{c}"
    );
    let at = c["position"].as_array().unwrap();
    assert!(
        at[0].as_f64().unwrap().abs() < 1e-6 && (at[2].as_f64().unwrap() - 20.0).abs() < 1e-6,
        "where the guard knew the player: {c}"
    );
    assert!(
        c["tick"].as_u64().unwrap() <= 2,
        "the tick the guard first reacts: {c}"
    );
    assert!(matches!(
        s.current_world().vars["met"],
        gamecraft_world::VarValue::Number(n) if n == 1.0
    ));
    let state = ok(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["messages"][0]["text"], "Guard knows Player",
        "{state}"
    );
    assert_eq!(s.current_world().vars.get("lost"), None);
    // In contact all the time: nothing more is said, the triggers do not run again.
    ok(&mut s, "sim.step", json!({"ticks": 300}));
    assert!(matches!(
        s.current_world().vars["met"],
        gamecraft_world::VarValue::Number(n) if n == 1.0
    ));
    assert_eq!(
        s.current_world().vars.get("lost"),
        None,
        "{:?}",
        s.current_world().vars
    );
    assert_eq!(s.current_world().vars.get("never"), None);
    // The player goes out of sight for good: the search given up and ten seconds on, the
    // loss is said once.
    ok(
        &mut s,
        "entity.set",
        json!({"id": "Player", "at": [0, 120]}),
    );
    let mut lost = Vec::new();
    for _ in 0..40 {
        let r = ok(&mut s, "sim.step", json!({"ticks": 60}));
        lost.extend(
            r["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["event"] == "contact_lost")
                .cloned(),
        );
    }
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert_eq!(
        (
            lost[0]["team"].as_u64(),
            lost[0]["entity"].as_u64(),
            lost[0]["enemy"].as_u64()
        ),
        (Some(id), Some(GUARD), Some(PLAYER)),
        "{}",
        lost[0]
    );
    assert!(matches!(
        s.current_world().vars["lost"],
        gamecraft_world::VarValue::Number(n) if n == 1.0
    ));
    assert_eq!(s.current_world().vars.get("never"), None);
    let t = &ok(&mut s, "team.inspect", json!({"team": id}))["teams"][0];
    assert_eq!(t["contact"], false, "{t}");
}
