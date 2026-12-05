//! Glows: the checks of the component (each field refused, naming it), the file format with the
//! defaults left out, a glow as one component of its entity, and a world whose text does not
//! change without one.

use crate::limits::{
    GLOW_COLOR_DEFAULT, GLOW_SIZE_DEFAULT_M, GLOW_SIZE_MAX_M, GLOW_SIZE_MIN_M,
    GLOW_STRENGTH_DEFAULT, GLOW_STRENGTH_MAX,
};
use crate::{Component, EntityDraft, Glow, World};
use serde_json::json;

fn with(glow: Glow) -> Result<World, crate::WorldError> {
    let mut world = World::new("w", 1);
    world.add_entity(EntityDraft {
        name: "Pane".into(),
        components: vec![Component::Glow(glow)],
        ..EntityDraft::default()
    })?;
    Ok(world)
}

/// The error of a world with `glow`; it names `field`.
fn refused(glow: Glow, field: &str, part: &str) {
    let e = with(glow)
        .err()
        .unwrap_or_else(|| panic!("{field} was accepted"))
        .to_string();
    assert!(e.starts_with("entity 1: "), "names the entity: {e}");
    assert!(e.contains(&format!(": {field} is")), "{field}: {e}");
    assert!(e.contains(part), "{field}: {e}");
}

#[test]
fn every_field_of_a_glow_is_checked_and_named() {
    let ok = Glow::new([1.2, 0.8], [1.0, 0.5, 0.25], 4.0);
    assert!(with(ok.clone()).is_ok());
    assert!(with(Glow::default()).is_ok(), "a glow of the defaults");
    assert!(with(ok.clone().two_sided()).is_ok());
    // The limits' ends are taken.
    assert!(
        with(Glow::new(
            [GLOW_SIZE_MIN_M, GLOW_SIZE_MAX_M],
            [0.0, 1.0, 0.0],
            GLOW_STRENGTH_MAX
        ))
        .is_ok()
    );
    assert!(
        with(Glow::new([1.0, 1.0], [0.0; 3], 0.0)).is_ok(),
        "a glow that is off is allowed: nothing glows"
    );

    let mut g = ok.clone();
    g.size_m[0] = 0.0;
    refused(
        g,
        "glow.size_m[0]",
        &format!("from {GLOW_SIZE_MIN_M} to {GLOW_SIZE_MAX_M} metres"),
    );
    let mut g = ok.clone();
    g.size_m[1] = -1.0;
    refused(g, "glow.size_m[1]", &format!("{GLOW_SIZE_MIN_M}"));
    let mut g = ok.clone();
    g.size_m[1] = GLOW_SIZE_MAX_M * 10.0;
    refused(g, "glow.size_m[1]", &format!("to {GLOW_SIZE_MAX_M}"));
    let mut g = ok.clone();
    g.size_m[0] = f64::NAN;
    refused(g, "glow.size_m[0]", "finite");

    let mut g = ok.clone();
    g.color[1] = 1.5;
    refused(g, "glow.color[1]", "from 0 to 1 (linear RGB)");
    let mut g = ok.clone();
    g.color[2] = -0.1;
    refused(g, "glow.color[2]", "from 0 to 1 (linear RGB)");

    let mut g = ok.clone();
    g.strength = -1.0;
    refused(
        g,
        "glow.strength",
        &format!("from 0 to {GLOW_STRENGTH_MAX}"),
    );
    let mut g = ok.clone();
    g.strength = GLOW_STRENGTH_MAX + 1.0;
    refused(g, "glow.strength", &format!("to {GLOW_STRENGTH_MAX}"));
    let mut g = ok.clone();
    g.strength = f64::INFINITY;
    refused(g, "glow.strength", "finite");
}

#[test]
fn a_glow_is_written_with_its_defaults_left_out_and_reads_back() {
    let json = serde_json::to_string(&Component::Glow(Glow::new(
        [2.0, 1.0],
        [1.0, 0.0, 0.0],
        10.0,
    )))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"glow","size_m":[2.0,1.0],"color":[1.0,0.0,0.0],"strength":10.0}"#
    );
    // Every field at its default is left out; the default is a warm pane of 1 m, strength 3.
    assert_eq!(
        Glow::default(),
        Glow::new(
            GLOW_SIZE_DEFAULT_M,
            GLOW_COLOR_DEFAULT,
            GLOW_STRENGTH_DEFAULT
        )
    );
    let json = serde_json::to_string(&Component::Glow(Glow::default())).unwrap();
    assert_eq!(json, r#"{"type":"glow"}"#);
    // A value at the default written out is left out again: bit equality, -0 aside.
    let parsed: Component =
        serde_json::from_str(r#"{"type":"glow","size_m":[1.0,1.0],"color":[1.0,0.85,0.6],"strength":3.0,"two_sided":false}"#)
            .unwrap();
    assert_eq!(parsed, Component::Glow(Glow::default()));
    // Every field set.
    let all = Glow {
        size_m: [0.6, 0.9],
        color: [0.5, 0.25, 1.0],
        strength: 0.5,
        two_sided: true,
    };
    let json = serde_json::to_string(&Component::Glow(all.clone())).unwrap();
    assert_eq!(
        json,
        r#"{"type":"glow","size_m":[0.6,0.9],"color":[0.5,0.25,1.0],"strength":0.5,"two_sided":true}"#
    );
    let parsed: Component = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, Component::Glow(all.clone()));
    assert!(Glow::new([1.0, 1.0], [1.0; 3], 1.0).two_sided().two_sided);
    // An unknown field and a wrong type are refused.
    assert!(
        serde_json::from_str::<Component>(r#"{"type":"glow","image":"a.png"}"#).is_err(),
        "a glow shows no image"
    );
    assert!(serde_json::from_str::<Component>(r#"{"type":"glow","strength":"bright"}"#).is_err());
    assert!(serde_json::from_str::<Component>(r#"{"type":"glow","two_sided":"yes"}"#).is_err());
    // The type is one of the kinds, named as the others.
    assert!(Component::KINDS.contains(&"glow"));
    assert_eq!(Component::Glow(all).kind(), "glow");
}

#[test]
fn a_glow_is_one_component_of_its_entity() {
    let mut world = World::new("w", 3);
    let id = world
        .add_entity(EntityDraft {
            name: "Pane".into(),
            position: [1.0, 0.0, 2.0],
            rotation_y_deg: 90.0,
            components: vec![Component::Glow(
                Glow::new([2.0, 1.0], [1.0, 0.5, 0.25], 4.0).two_sided(),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = world.entity(id).unwrap();
    assert_eq!(
        e.glow(),
        Some(&Glow::new([2.0, 1.0], [1.0, 0.5, 0.25], 4.0).two_sided())
    );
    assert_eq!(e.glow().map(|g| g.two_sided), Some(true));
    let text = world.to_json().unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        doc["entities"][0]["components"][0],
        json!({"type": "glow", "size_m": [2.0, 1.0], "color": [1.0, 0.5, 0.25], "strength": 4.0, "two_sided": true})
    );
    // The same world from its text.
    let again = World::from_json(&text).unwrap();
    assert_eq!(again.entity(id).unwrap().glow(), e.glow());
    // Changed in place, and taken off: one glow on the entity at the most.
    world.entity_mut(id).unwrap().glow_mut().unwrap().strength = 6.0;
    assert_eq!(
        world.entity(id).unwrap().glow().map(|g| g.strength),
        Some(6.0)
    );
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Glow(Glow::default()));
    assert_eq!(world.entity(id).unwrap().components.len(), 1);
    assert!(
        world
            .entity_mut(id)
            .unwrap()
            .remove_component("glow")
            .is_some()
    );
    assert_eq!(world.entity(id).unwrap().glow(), None);
    // A world without a glow keeps its text.
    let bare = World::from_json(&world.to_json().unwrap()).unwrap();
    assert!(!bare.to_json().unwrap().contains("glow"));
}
