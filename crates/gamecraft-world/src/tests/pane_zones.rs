//! A zone that is an opening in the wall of another (`VehicleZone::opens`,
//! `docs/design/physics.md`, *Vehicle damage*): `opens` names one other zone of the vehicle
//! and nothing else, and is written only when given; it is refused on a tyre, on a name that
//! is no zone of the vehicle, on itself, on a chain (a pane in a pane), where more than one
//! zone is named so, and on a tyre as the wall; and a change that renames or takes away the
//! wall is refused, so an opening never points at nothing. A prefab's override carries it,
//! and the document round-trips.

use crate::{
    Body, Component, EntityDraft, Prefab, Shape, Spawn, Vehicle, VehicleZone, Wheel, World,
};
use serde_json::json;

/// A car of four wheels with `zones`.
fn car(zones: Vec<VehicleZone>) -> Vehicle {
    Vehicle {
        wheels: vec![
            Wheel::at([-0.8, 0.0, -1.3]),
            Wheel::at([0.8, 0.0, -1.3]),
            Wheel::at([-0.8, 0.0, 1.3]),
            Wheel::at([0.8, 0.0, 1.3]),
        ],
        zones,
        ..Vehicle::default()
    }
}

/// A zone from its JSON, as the document reads it.
fn zone(value: serde_json::Value) -> VehicleZone {
    serde_json::from_value(value).unwrap()
}

/// The cab: a box of 17 mm of steel with a crew, in the entity's own frame: 2 m wide, 0.9 m
/// high and 2 m long, its front wall at z = -1.1.
fn cab() -> VehicleZone {
    zone(json!({
        "name": "cab",
        "box": {"at": [0.0, 0.55, -0.1], "size": [2.0, 0.9, 2.0]},
        "part": "crew",
        "armour_mm": 17.0,
        "health": 400.0
    }))
}

/// A pane of 17 mm of glass 1 m wide and 0.4 m high in the cab's front wall, `sunk` metres
/// into it (0: flush with the wall), called `name`, opening `opens`.
fn pane_in(name: &str, opens: Option<&str>, sunk: f64) -> VehicleZone {
    let mut value = json!({
        "name": name,
        "box": {"at": [0.0, 0.8, -1.1 + sunk + 0.017 / 2.0], "size": [1.0, 0.4, 0.017]},
        "armour_mm": 17.0,
        "health": 200.0
    });
    if let Some(opens) = opens {
        value["opens"] = json!(opens);
    }
    zone(value)
}

/// The windscreen, flush in the cab's front wall, opening `opens`.
fn pane(opens: Option<&str>) -> VehicleZone {
    pane_in("windscreen", opens, 0.0)
}

/// The world with the car `vehicle` makes: the refusal of adding it or of the document, as
/// a sentence (empty when it stands).
fn refused(vehicle: Vehicle) -> String {
    let mut w = World::new("w", 1);
    if let Err(e) = w.add_entity(EntityDraft {
        name: "Car".into(),
        position: [0.0, 0.66, 0.0],
        components: vec![
            Component::Shape(Shape::default()),
            Component::Body(Body::default()),
            Component::Vehicle(vehicle),
        ],
        ..EntityDraft::default()
    }) {
        return e.to_string();
    }
    w.validate()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default()
}

#[test]
fn opens_is_written_only_when_given_and_reads_back() {
    let glass = pane(Some("cab"));
    assert_eq!(glass.opens.as_deref(), Some("cab"));
    let text = serde_json::to_value(&glass).unwrap();
    assert_eq!(text["opens"], json!("cab"));
    let plain = pane(None);
    assert!(plain.opens.is_none());
    let text = serde_json::to_value(&plain).unwrap();
    assert!(
        text.get("opens").is_none(),
        "not written when left out: {text}"
    );
    // The wall says nothing of it.
    let text = serde_json::to_value(cab()).unwrap();
    assert!(text.get("opens").is_none(), "{text}");
    // A node zone opens too.
    let port = zone(json!({
        "name": "port", "node": "vision_block", "armour_mm": 0.0, "opens": "cab"
    }));
    assert_eq!(serde_json::to_value(&port).unwrap()["opens"], json!("cab"));
    // The document round-trips: the same text again, and the same world.
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Car".into(),
        position: [0.0, 0.66, 0.0],
        components: vec![
            Component::Shape(Shape::default()),
            Component::Body(Body::default()),
            Component::Vehicle(car(vec![cab(), pane(Some("cab"))])),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(text.contains("\"opens\": \"cab\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, &w);
    assert_eq!(back.to_json().unwrap(), text);
}

#[test]
fn an_opening_names_one_other_zone_of_the_vehicle_a_wall_and_nothing_else() {
    // The pane in the cab's wall, whichever comes first.
    for zones in [
        vec![cab(), pane(Some("cab"))],
        vec![pane(Some("cab")), cab()],
    ] {
        assert_eq!(refused(car(zones)), "");
    }
    // A name that is no zone of the vehicle, with the names that are.
    let said = refused(car(vec![cab(), pane(Some("bonnet"))]));
    assert!(said.contains("zones[1].opens"), "{said}");
    assert!(said.contains("\"bonnet\""), "{said}");
    assert!(
        said.contains("\"cab\""),
        "it names the zone there is: {said}"
    );
    assert!(!said.contains("\"windscreen\""), "not itself: {said}");
    // Alone: there is no wall to be in.
    let said = refused(car(vec![pane(Some("cab"))]));
    assert!(
        said.contains("zones[0].opens") && said.contains("\"cab\""),
        "{said}"
    );
    // Itself.
    let said = refused(car(vec![cab(), pane(Some("windscreen"))]));
    assert!(said.contains("zones[1].opens"), "{said}");
    assert!(said.contains("\"windscreen\""), "{said}");
    assert!(said.contains("another zone"), "{said}");
    // A chain: a pane in a pane.
    let said = refused(car(vec![
        cab(),
        pane(Some("cab")),
        pane_in("slit", Some("windscreen"), 0.0),
    ]));
    assert!(said.contains("zones[2].opens"), "{said}");
    assert!(said.contains("\"windscreen\""), "{said}");
    assert!(said.contains("itself an opening"), "{said}");
    // A loop of two.
    let said = refused(car(vec![
        pane_in("left", Some("right"), 0.0),
        pane_in("right", Some("left"), 0.0),
    ]));
    assert!(
        said.contains("zones[0].opens") || said.contains("zones[1].opens"),
        "{said}"
    );
    assert!(said.contains("itself an opening"), "{said}");
    // More than one zone of that name.
    let said = refused(car(vec![pane(Some("cab")), cab(), cab()]));
    assert!(said.contains("zones[0].opens"), "{said}");
    assert!(said.contains("more than one zone"), "{said}");
    // A tyre is no opening.
    let said = refused(car(vec![
        cab(),
        zone(json!({"name": "fl", "wheel": 0, "opens": "cab"})),
    ]));
    assert!(
        said.contains("zones[1].opens") && said.contains("tyre"),
        "{said}"
    );
    // A tyre is no wall.
    let said = refused(car(vec![
        zone(json!({"name": "fl", "wheel": 0})),
        pane(Some("fl")),
    ]));
    assert!(
        said.contains("zones[1].opens") && said.contains("tyre"),
        "{said}"
    );
    // Not a name.
    for bad in ["", "Cab", "front screen", "2cab"] {
        let said = refused(car(vec![cab(), pane(Some(bad))]));
        assert!(said.contains("zones[1].opens"), "{bad:?}: {said}");
    }
}

#[test]
fn a_change_that_renames_or_takes_away_the_wall_is_refused() {
    let mut w = World::new("w", 1);
    let car_id = w
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.66, 0.0],
            components: vec![
                Component::Shape(Shape::default()),
                Component::Body(Body::default()),
                Component::Vehicle(car(vec![cab(), pane(Some("cab"))])),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    w.validate().unwrap();
    let before = w.clone();
    let set = |w: &mut World, zones: Vec<VehicleZone>| {
        let mut vehicle = w.entity(car_id).unwrap().vehicle().unwrap().clone();
        vehicle.zones = zones;
        w.entity_mut(car_id)
            .unwrap()
            .set_component(Component::Vehicle(vehicle));
    };
    let said = |w: &World| {
        w.validate()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    };
    // The wall is renamed: the opening points at nothing, and the name it could have is said.
    let mut renamed = cab();
    renamed.name = "cabin".into();
    set(&mut w, vec![renamed, pane(Some("cab"))]);
    let text = said(&w);
    assert!(text.contains("zones[1].opens"), "{text}");
    assert!(
        text.contains("\"cab\"") && text.contains("\"cabin\""),
        "{text}"
    );
    let text = w
        .validate_change(&before)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        text.contains("zones[1].opens"),
        "a change sees it too: {text}"
    );
    // The wall is taken away.
    set(&mut w, vec![pane(Some("cab"))]);
    let text = said(&w);
    assert!(
        text.contains("zones[0].opens") && text.contains("\"cab\""),
        "{text}"
    );
    // The pane alone goes: nothing points anywhere, fine.
    set(&mut w, vec![cab()]);
    assert_eq!(said(&w), "");
    w.validate().unwrap();
    // Both renamed together: fine again.
    let mut renamed = cab();
    renamed.name = "cabin".into();
    set(&mut w, vec![renamed, pane(Some("cabin"))]);
    assert_eq!(said(&w), "");
    w.validate().unwrap();
}

#[test]
fn a_prefab_s_override_carries_the_opening_and_the_document_round_trips() {
    let mut w = World::new("w", 1);
    w.put_prefab(Prefab {
        id: "truck".into(),
        name: "Truck".into(),
        components: vec![
            Component::Shape(Shape::default()),
            Component::Body(Body::default()),
            Component::Vehicle(car(vec![cab(), pane(Some("cab"))])),
        ],
        children: Vec::new(),
    })
    .unwrap();
    // As the prefab has it.
    let plain = w
        .spawn_prefab("truck", Spawn::default())
        .map_err(|e| e.to_string())
        .unwrap();
    let zones = w.entity(plain.id).unwrap().vehicle().unwrap().zones.clone();
    assert_eq!(zones.len(), 2, "{zones:?}");
    assert_eq!(zones[1].opens.as_deref(), Some("cab"), "{zones:?}");
    // An override whose pane is sunk into the wall: kept, with its `opens`.
    let sunk = w
        .spawn_prefab(
            "truck",
            Spawn {
                name: Some("Sunk".into()),
                position: [10.0, 0.0, 0.0],
                overrides: vec![Component::Vehicle(car(vec![
                    cab(),
                    pane_in("windscreen", Some("cab"), 0.03),
                ]))],
                ..Spawn::default()
            },
        )
        .map_err(|e| e.to_string())
        .unwrap();
    let zones = w.entity(sunk.id).unwrap().vehicle().unwrap().zones.clone();
    assert_eq!(zones[1].opens.as_deref(), Some("cab"), "{zones:?}");
    // An override that leaves the wall out: refused, naming the opening and the name.
    let orphan = w.spawn_prefab(
        "truck",
        Spawn {
            name: Some("Orphan".into()),
            position: [20.0, 0.0, 0.0],
            overrides: vec![Component::Vehicle(car(vec![pane(Some("cab"))]))],
            ..Spawn::default()
        },
    );
    let said = match orphan {
        Err(e) => e.to_string(),
        Ok(_) => w
            .validate()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default(),
    };
    assert!(said.contains("zones[0].opens"), "{said}");
    assert!(said.contains("\"cab\""), "{said}");
}
