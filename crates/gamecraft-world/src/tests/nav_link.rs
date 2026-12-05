//! Off-mesh links: the `nav_link` component read and written, where its points are in its
//! entity's frame, the checks that name the field and the entity, and the `can` and
//! `max_drop_m` of a character.

use crate::limits::{MAX_DROP_MAX_M, NAV_LINK_LENGTH_MAX_M};
use crate::tests::EXAMPLE_COMPACT;
use crate::{Component, EntityDraft, LinkKind, NavLink, Scale, World};
use serde_json::{Value, json};

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9)
}

/// The example document with a third entity, `Ladder`, carrying `nav_link`.
fn document(link: &str) -> Value {
    let mut v: Value = serde_json::from_str(EXAMPLE_COMPACT).unwrap();
    v["next_entity_id"] = json!(4);
    v["entities"].as_array_mut().unwrap().push(json!({
        "id": 3,
        "name": "Ladder",
        "position": [4.0, 0.0, -3.0],
        "components": [serde_json::from_str::<Value>(link).unwrap()],
    }));
    v
}

fn world_with(link: &str) -> World {
    World::from_value(document(link)).unwrap()
}

/// The components of entity 3 (`Ladder`) as JSON.
fn components_of(w: &World) -> Value {
    serde_json::to_value(&w.entity(crate::EntityId(3)).unwrap().components).unwrap()
}

#[test]
fn a_link_is_read_from_a_file_and_written_back_with_its_defaults() {
    let w = world_with(
        r#"{"type": "nav_link", "kind": "ladder", "from": [0, 0, 0], "to": [0, 3, -0.5],
            "both_ways": false}"#,
    );
    w.validate().unwrap();
    assert_eq!(
        components_of(&w),
        json!([{
            "type": "nav_link",
            "kind": "ladder",
            "from": [0.0, 0.0, 0.0],
            "to": [0.0, 3.0, -0.5],
            "both_ways": false,
        }])
    );
    // The file reads back as the same world.
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // Both ways is the default and is left out; `from` at the entity's own position too.
    let w = world_with(r#"{"type": "nav_link", "kind": "vault", "to": [0, 0, 1.5]}"#);
    w.validate().unwrap();
    assert_eq!(
        components_of(&w),
        json!([{"type": "nav_link", "kind": "vault", "from": [0.0, 0.0, 0.0], "to": [0.0, 0.0, 1.5]}])
    );
    // The two entities of the example keep their lines: a link adds nothing to them.
    let text = w.to_json().unwrap();
    let plain = World::from_json(EXAMPLE_COMPACT)
        .unwrap()
        .to_json()
        .unwrap();
    let block = |t: &str, name: &str| -> String {
        let lines: Vec<&str> = t.lines().collect();
        let from = lines
            .iter()
            .position(|l| l.contains(&format!("\"name\": \"{name}\"")))
            .unwrap();
        let to = from
            + lines[from..]
                .iter()
                .take_while(|l| !l.contains("\"components\": ["))
                .count()
            + 1;
        lines[from..to].join("\n")
    };
    for name in ["Crate", "Oak"] {
        assert_eq!(block(&text, name), block(&plain, name), "{name}");
    }
}

#[test]
fn the_points_of_a_link_are_in_its_entity_s_frame() {
    let mut w = World::new("links", 1);
    let id = w
        .add_entity(EntityDraft {
            name: "Fence link".into(),
            position: [10.0, 2.0, 4.0],
            rotation_y_deg: 90.0,
            scale: Scale::per_axis(2.0, 1.0, 2.0),
            components: vec![Component::NavLink(NavLink::between(
                LinkKind::Vault,
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    w.validate().unwrap();
    let entity = w.entity(id).unwrap();
    let placed = entity.nav_link().unwrap().placed(entity).unwrap();
    // The offset scaled by 2 along the entity's own axes, then turned 90 degrees (as a
    // cable's ends are: its z turns to +x, its x to -z), then moved to the entity: the start
    // 2 m east of it, the end 2 m west. y is its own.
    assert!(close(placed.from, [12.0, 2.0, 4.0]), "{placed:?}");
    assert!(close(placed.to, [8.0, 2.0, 4.0]), "{placed:?}");
    // A point that is not finite cannot be placed (a world built in code may hold one).
    let mut bad = NavLink::between(LinkKind::Ladder, [0.0; 3], [0.0, 3.0, 0.0]);
    bad.from[1] = f64::NAN;
    let mut entity = entity.clone();
    entity.set_component(Component::NavLink(bad));
    assert!(entity.nav_link().unwrap().placed(&entity).is_none());
    for (name, kind) in [
        ("drop", LinkKind::Drop),
        ("ladder", LinkKind::Ladder),
        ("vault", LinkKind::Vault),
    ] {
        assert_eq!(LinkKind::parse(name), Some(kind));
        assert_eq!(kind.name(), name);
    }
    assert_eq!(LinkKind::parse("jump"), None);
}

#[test]
fn a_bad_link_is_refused_naming_the_field_and_the_entity() {
    for (link, needle) in [
        // Both ends the entity's own position: nothing to cross.
        (r#"{"type": "nav_link", "kind": "ladder"}"#, "nav_link.to"),
        // A jump down is found by the mesh, not declared.
        (
            r#"{"type": "nav_link", "kind": "drop", "to": [0, 0, 1]}"#,
            "nav_link.kind",
        ),
        (
            r#"{"type": "nav_link", "kind": "vault", "to": [1000001, 0, 0]}"#,
            "nav_link.to[0]",
        ),
        (
            r#"{"type": "nav_link", "kind": "vault", "from": [0, -1000001, 0], "to": [10, 0, 0]}"#,
            "nav_link.from[1]",
        ),
        (
            r#"{"type": "nav_link", "kind": "ladder", "to": [0, 100, 0]}"#,
            "nav_link.to",
        ),
    ] {
        let e = World::from_value(document(link))
            .err()
            .unwrap_or_else(|| panic!("{link} should be refused"))
            .to_string();
        assert!(e.contains(needle), "{link}: {e}");
        assert!(e.starts_with("entity 3: "), "{link}: {e}");
    }
    // The reason of a link across the world names the limit.
    let e = World::from_value(document(
        r#"{"type": "nav_link", "kind": "ladder", "to": [0, 100, 0]}"#,
    ))
    .unwrap_err()
    .to_string();
    assert!(e.contains(&format!("{NAV_LINK_LENGTH_MAX_M} m")), "{e}");
    // Unknown fields and values of the wrong shape are refused by the reader.
    for link in [
        r#"{"type": "nav_link", "to": [10, 0, 0]}"#,
        r#"{"type": "nav_link", "kind": "rope", "to": [10, 0, 0]}"#,
        r#"{"type": "nav_link", "kind": "vault", "to": [10, 0]}"#,
        r#"{"type": "nav_link", "kind": "vault", "to": "east"}"#,
        r#"{"type": "nav_link", "kind": "vault", "to": [10, 0, 0], "both_way": true}"#,
    ] {
        assert!(World::from_value(document(link)).is_err(), "{link}");
    }
    // The longest link is allowed.
    world_with(&format!(
        r#"{{"type": "nav_link", "kind": "ladder", "to": [0, {NAV_LINK_LENGTH_MAX_M}, 0]}}"#
    ))
    .validate()
    .unwrap();
}

#[test]
fn a_character_says_what_it_crosses_and_how_deep_it_drops() {
    let mut w = World::new("can", 1);
    let id = w
        .add_entity(EntityDraft {
            name: "Sapper".into(),
            components: vec![Component::Character(crate::Character {
                can: Some(vec![LinkKind::Ladder, LinkKind::Vault]),
                max_drop_m: Some(3.5),
                ..crate::Character::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"can\": [") && text.contains("\"max_drop_m\": 3.5"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), w);
    // Left out, a character's text has neither field.
    let plain = crate::tests::example_world().to_json().unwrap();
    assert!(!plain.contains("can") && !plain.contains("max_drop_m"));
    let mut bad = w.entity(id).unwrap().clone();
    if let Some(c) = bad.components.iter_mut().find_map(|c| match c {
        Component::Character(c) => Some(c),
        _ => None,
    }) {
        c.can = Some(vec![LinkKind::Drop, LinkKind::Drop]);
        c.max_drop_m = Some(MAX_DROP_MAX_M + 0.5);
    }
    w.entity_mut(id)
        .unwrap()
        .components
        .clone_from(&bad.components);
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("character.can[1]"), "{e}");
    let fix = |w: &mut World, can: Vec<LinkKind>, drop: f64| {
        let entity = w.entity_mut(id).unwrap();
        if let Some(c) = entity.components.iter_mut().find_map(|c| match c {
            Component::Character(c) => Some(c),
            _ => None,
        }) {
            c.can = Some(can);
            c.max_drop_m = Some(drop);
        }
    };
    fix(&mut w, vec![LinkKind::Drop], MAX_DROP_MAX_M + 0.5);
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains("character.max_drop_m") && e.contains("10"),
        "{e}"
    );
    fix(&mut w, vec![LinkKind::Drop], MAX_DROP_MAX_M);
    w.validate().unwrap();
}
