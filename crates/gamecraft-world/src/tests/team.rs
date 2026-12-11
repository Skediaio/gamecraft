//! Teams that act together: the `team` component read and written, its defaults left out of
//! the file, and the checks that name the field and the entity (`docs/design/ai.md`, *Teams*),
//! with the numbers of its reports: when a contact is reported again (`docs/design/ai.md`,
//! *Reporting what was seen*).

use crate::limits::{
    TEAM_MEMBERS_MAX, TEAM_REPORT_DEFAULT_DOWN, TEAM_REPORT_EVERY_DEFAULT_S,
    TEAM_REPORT_MOVED_DEFAULT_M, TEAM_SPACING_DEFAULT_M,
};
use crate::tests::EXAMPLE_COMPACT;
use crate::{Component, EntityDraft, EntityId, Team, World};
use serde_json::{Value, json};

/// The example document with a third entity, `Squad`, carrying `team`.
fn document(team: &str) -> Value {
    let mut v: Value = serde_json::from_str(EXAMPLE_COMPACT).unwrap();
    v["next_entity_id"] = json!(4);
    v["entities"].as_array_mut().unwrap().push(json!({
        "id": 3,
        "name": "Squad",
        "position": [0.0, 0.0, 0.0],
        "components": [serde_json::from_str::<Value>(team).unwrap()],
    }));
    v
}

fn world_with(team: &str) -> World {
    World::from_value(document(team)).unwrap()
}

/// The `team` component of entity 3 (`Squad`) as JSON.
fn team_of(w: &World) -> Value {
    serde_json::to_value(Component::Team(
        w.entity(EntityId(3)).unwrap().team().unwrap().clone(),
    ))
    .unwrap()
}

#[test]
fn a_team_is_read_from_a_file_and_written_back_with_its_defaults() {
    let w = world_with(
        r#"{"type": "team", "leader": 3, "members": [3, 1, 2], "spacing_m": 4,
            "share_delay_s": 1, "share_loss": 0.5, "bound_s": 12}"#,
    );
    w.validate().unwrap();
    assert_eq!(
        team_of(&w),
        json!({
            "type": "team",
            "leader": 3,
            "members": [3, 1, 2],
            "spacing_m": 4.0,
            "share_delay_s": 1.0,
            "share_loss": 0.5,
            "bound_s": 12.0,
        })
    );
    // The file reads back as the same world.
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // The defaults are left out: the spacing, the delay, the loss and the step; a leader
    // left out leads by the first member.
    let w = world_with(r#"{"type": "team", "members": [2, 1]}"#);
    w.validate().unwrap();
    assert_eq!(team_of(&w), json!({"type": "team", "members": [2, 1]}));
    let team = w.entity(EntityId(3)).unwrap().team().unwrap();
    assert_eq!(team.leader, None);
    assert_eq!(team.spacing_m, TEAM_SPACING_DEFAULT_M);
    assert_eq!(team.sorted(), [EntityId(1), EntityId(2)]);
    // The members of the example: entity 1 is a box, 2 a plant, 3 the team itself: none can
    // act, so nobody leads and nothing is looked up.
    assert!(team.live(&w).is_empty());
    assert_eq!(team.leader_now(&[]), None);
    assert_eq!(team.rank(&[], EntityId(1)), None);
    assert_eq!(Component::Team(team.clone()).kind(), "team");
    assert!(Component::KINDS.contains(&"team"));
}

#[test]
fn a_team_without_a_leader_among_its_members_or_with_a_member_twice_is_refused() {
    for (team, needle) in [
        (r#"{"type": "team", "members": []}"#, "team.members"),
        (
            r#"{"type": "team", "leader": 9, "members": [1, 2]}"#,
            "team.leader",
        ),
        (
            r#"{"type": "team", "leader": 2, "members": [1, 1]}"#,
            "team.members",
        ),
        (r#"{"type": "team", "members": [0, 1]}"#, "team.members"),
        (
            r#"{"type": "team", "members": [1, 2], "spacing_m": 0.5}"#,
            "team.spacing_m",
        ),
        (
            r#"{"type": "team", "members": [1, 2], "share_delay_s": -1}"#,
            "team.share_delay_s",
        ),
        (
            r#"{"type": "team", "members": [1, 2], "share_loss": 1.5}"#,
            "team.share_loss",
        ),
        (
            r#"{"type": "team", "members": [1, 2], "bound_s": 0}"#,
            "team.bound_s",
        ),
        (
            r#"{"type": "team", "members": [1, 2], "report_moved_m": 0.5}"#,
            "team.report_moved_m",
        ),
        (
            r#"{"type": "team", "members": [1, 2], "report_every_s": 0}"#,
            "team.report_every_s",
        ),
    ] {
        let e = World::from_value(document(team))
            .err()
            .unwrap_or_else(|| panic!("{team} should be refused"))
            .to_string();
        assert!(e.contains(needle), "{team}: {e}");
        assert!(e.starts_with("entity 3: "), "{team}: {e}");
    }
    // The reason of a leader that is no member names the members; of a squad too large, the
    // cap.
    let e = World::from_value(document(
        r#"{"type": "team", "leader": 9, "members": [1, 2]}"#,
    ))
    .unwrap_err()
    .to_string();
    assert!(e.contains("1 and 2"), "{e}");
    let many: Vec<String> = (1..=TEAM_MEMBERS_MAX as u64 + 1)
        .map(|i| i.to_string())
        .collect();
    let e = World::from_value(document(&format!(
        r#"{{"type": "team", "members": [{}]}}"#,
        many.join(", ")
    )))
    .unwrap_err()
    .to_string();
    assert!(e.contains(&TEAM_MEMBERS_MAX.to_string()), "{e}");
    // Unknown fields and values of the wrong shape are refused by the reader.
    for team in [
        r#"{"type": "team"}"#,
        r#"{"type": "team", "members": "everyone"}"#,
        r#"{"type": "team", "members": [1.5]}"#,
        r#"{"type": "team", "members": [1], "leader": "Scout"}"#,
        r#"{"type": "team", "members": [1], "spacing": 3}"#,
    ] {
        assert!(World::from_value(document(team)).is_err(), "{team}");
    }
    // The caps are allowed.
    world_with(&format!(
        r#"{{"type": "team", "members": [{}], "spacing_m": 100, "bound_s": 3600}}"#,
        many[..TEAM_MEMBERS_MAX].join(", ")
    ))
    .validate()
    .unwrap();
    world_with(&format!(
        r#"{{"type": "team", "members": [{}], "spacing_m": 100, "bound_s": 3600, "report_moved_m": 1, "report_every_s": 3600}}"#,
        many[..TEAM_MEMBERS_MAX].join(", ")
    ))
    .validate()
    .unwrap();
}

#[test]
fn the_numbers_of_the_reports_are_left_out_at_their_defaults_and_refused_out_of_range() {
    // The defaults: 50 m, 5 s and on. Left out of the file, read back as the defaults.
    let w = world_with(r#"{"type": "team", "members": [2, 1]}"#);
    w.validate().unwrap();
    let team = w.entity(EntityId(3)).unwrap().team().unwrap();
    assert_eq!(team.report_moved_m, TEAM_REPORT_MOVED_DEFAULT_M);
    assert_eq!(team.report_every_s, TEAM_REPORT_EVERY_DEFAULT_S);
    assert_eq!(team.report_down, TEAM_REPORT_DEFAULT_DOWN);
    // Set: written, and read back the same.
    let w = world_with(
        r#"{"type": "team", "members": [1, 2], "report_moved_m": 80, "report_every_s": 2.5,
            "report_down": false}"#,
    );
    w.validate().unwrap();
    assert_eq!(
        team_of(&w),
        json!({
            "type": "team",
            "members": [1, 2],
            "report_moved_m": 80.0,
            "report_every_s": 2.5,
            "report_down": false,
        })
    );
    // Off is written (it is not the default); on is left out.
    let w = world_with(r#"{"type": "team", "members": [1], "report_down": true}"#);
    assert_eq!(team_of(&w), json!({"type": "team", "members": [1]}));
    // The file reads back as the same world.
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    for (team, needle) in [
        (
            r#"{"type": "team", "members": [1], "report_moved_m": 0.9}"#,
            "team.report_moved_m",
        ),
        (
            r#"{"type": "team", "members": [1], "report_moved_m": 1001}"#,
            "team.report_moved_m",
        ),
        (
            r#"{"type": "team", "members": [1], "report_every_s": 0.09}"#,
            "team.report_every_s",
        ),
        (
            r#"{"type": "team", "members": [1], "report_every_s": 3601}"#,
            "team.report_every_s",
        ),
    ] {
        let e = World::from_value(document(team))
            .err()
            .unwrap_or_else(|| panic!("{team} should be refused"))
            .to_string();
        assert!(e.contains(needle), "{team}: {e}");
    }
    // A value of the wrong shape is refused by the reader.
    assert!(
        World::from_value(document(
            r#"{"type": "team", "members": [1], "report_down": "yes"}"#
        ))
        .is_err()
    );
}

#[test]
fn a_team_is_added_by_code_and_its_accessors_find_it() {
    let mut w = World::new("teams", 3);
    let id = w
        .add_entity(EntityDraft {
            name: "Squad".into(),
            components: vec![Component::Team(Team::of(vec![EntityId(7), EntityId(5)]))],
            ..EntityDraft::default()
        })
        .unwrap();
    w.validate().unwrap();
    assert_eq!(
        w.entity(id).unwrap().team().unwrap().leader,
        Some(EntityId(7))
    );
    w.entity_mut(id).unwrap().team_mut().unwrap().spacing_m = 5.0;
    assert_eq!(w.entity(id).unwrap().team().unwrap().spacing_m, 5.0);
    assert!(w.entity(EntityId(7)).is_none());
    // The ids need not be there yet: a layer may name a cell's entities.
    assert_eq!(w.entity(id).unwrap().team().unwrap().live(&w), []);
}
