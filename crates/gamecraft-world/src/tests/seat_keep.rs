//! A seat kept in the document (`docs/design/physics.md`, *Seats*, since 2026-12-20): the
//! `seated` of a character is written only when given and reads back; a seat that names no
//! vehicle, an entity that is no vehicle or a seat the vehicle has not is refused by name,
//! and so are two characters in one seat; and a change that takes the vehicle or the seat
//! away from a seated character is refused where one that leaves it is not.

use crate::{
    Body, Character, Component, EntityDraft, EntityId, Seat, SeatTaken, Shape, Vehicle, Wheel,
    World,
};

fn shape() -> Component {
    Component::Shape(Shape::default())
}

/// A car of four wheels with two seats, a driver's and a gunner's.
fn car() -> Vehicle {
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -1.3])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, 1.3])
    };
    let mut vehicle = Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)]);
    vehicle.seats = vec![
        Seat::at("driver", [-0.4, 0.1, -0.5], [-1.6, 0.0, -0.5]).with_role("driver"),
        Seat::at("gunner", [0.4, 0.8, 0.3], [1.6, 0.0, 0.3]).with_role("gunner"),
    ];
    vehicle
}

/// A world with the car and two characters beside it, its driver and its gunner. The ids of
/// the three, and a fourth character, a walker, that takes no seat.
fn world() -> (World, EntityId, EntityId, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    let car = w
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.66, 0.0],
            components: vec![
                shape(),
                Component::Body(Body::default()),
                Component::Vehicle(car()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let person = |w: &mut World, name: &str, at: [f64; 3]| {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let driver = person(&mut w, "Driver", [-1.6, 0.0, -0.5]);
    let gunner = person(&mut w, "Gunner", [1.6, 0.0, 0.3]);
    let walker = person(&mut w, "Walker", [5.0, 0.0, 5.0]);
    (w, car, driver, gunner, walker)
}

/// Seats `who` in `seat` of `vehicle` in the document, as a kept run writes it.
fn seat_in(w: &mut World, who: EntityId, vehicle: EntityId, seat: &str) {
    w.entity_mut(who).unwrap().character_mut().unwrap().seated = Some(SeatTaken {
        vehicle,
        seat: seat.to_owned(),
    });
}

/// The refusal of `w`, as a whole document is checked; empty when it is accepted.
fn refused(w: &World) -> String {
    w.validate()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default()
}

/// The refusal of the change from `before` to `w`; empty when it is accepted.
/// A text without its whitespace: the document's form whatever its indentation.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn refused_change(before: &World, w: &World) -> String {
    w.validate_change(before)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default()
}

#[test]
fn a_kept_seat_is_written_only_when_given_and_reads_back() {
    // A character written before the field existed is the same text, and reads the same.
    let plain = Character::default();
    let text = serde_json::to_string(&plain).unwrap();
    assert!(!text.contains("seated"), "{text}");
    assert_eq!(serde_json::from_str::<Character>(&text).unwrap(), plain);
    assert_eq!(plain.seated, None);
    // Given: the vehicle and the seat by id, and nothing else in the block.
    let taken = SeatTaken {
        vehicle: EntityId(4),
        seat: "driver".to_owned(),
    };
    assert_eq!(
        serde_json::to_string(&taken).unwrap(),
        r#"{"vehicle":4,"seat":"driver"}"#
    );
    assert_eq!(
        serde_json::from_str::<SeatTaken>(r#"{"seat": "gunner", "vehicle": 9}"#).unwrap(),
        SeatTaken {
            vehicle: EntityId(9),
            seat: "gunner".to_owned()
        }
    );
    let unknown = serde_json::from_str::<SeatTaken>(r#"{"vehicle": 9, "seat": "gunner", "id": 0}"#)
        .unwrap_err()
        .to_string();
    assert!(unknown.contains("unknown field `id`"), "{unknown}");
    // In a document: the character's component says it, between its other fields, and the
    // document round-trips through its text with it.
    let (mut w, car, driver, gunner, walker) = world();
    seat_in(&mut w, driver, car, "driver");
    seat_in(&mut w, gunner, car, "gunner");
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    // The document's text is indented: the form of the field is read without its whitespace.
    let compact = squeezed(&text);
    assert!(
        compact.contains(r#""seated":{"vehicle":1,"seat":"driver"}"#),
        "{text}"
    );
    assert!(
        compact.contains(r#""seated":{"vehicle":1,"seat":"gunner"}"#),
        "{text}"
    );
    assert_eq!(
        text.matches("\"seated\"").count(),
        2,
        "the walker's says none"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w, "to the bit");
    assert_eq!(
        back.entity(driver)
            .and_then(|e| e.character())
            .and_then(|c| c.seated.clone()),
        Some(SeatTaken {
            vehicle: car,
            seat: "driver".to_owned()
        })
    );
    assert_eq!(
        back.entity(walker)
            .and_then(|e| e.character())
            .and_then(|c| c.seated.clone()),
        None
    );
}

#[test]
fn a_seat_that_names_no_vehicle_no_vehicle_component_or_no_seat_is_refused_by_name() {
    let (mut w, car, driver, _, _) = world();
    // No entity of that id.
    seat_in(&mut w, driver, EntityId(99), "driver");
    let why = refused(&w);
    assert!(
        why.contains("character.seated.vehicle is 99")
            && why.contains("no entity of this world has that id")
            && why.contains("`seated`"),
        "{why}"
    );
    // An entity that is no vehicle: the character itself is named.
    seat_in(&mut w, driver, driver, "driver");
    let why = refused(&w);
    assert!(
        why.contains("character.seated.vehicle is entity 2")
            && why.contains("no `vehicle` component"),
        "{why}"
    );
    // A seat the vehicle has not: its seats are named.
    seat_in(&mut w, driver, car, "passenger");
    let why = refused(&w);
    assert!(
        why.contains("character.seated.seat is \"passenger\"")
            && why.contains("no seat with that id")
            && why.contains("\"driver\"")
            && why.contains("\"gunner\""),
        "{why}"
    );
    // Not a seat's id at all.
    seat_in(&mut w, driver, car, "Driver seat");
    let why = refused(&w);
    assert!(
        why.contains("character.seated.seat is \"Driver seat\"") && why.contains("`driver`"),
        "{why}"
    );
    // The two seats there are: accepted.
    seat_in(&mut w, driver, car, "gunner");
    w.validate().unwrap();
}

#[test]
fn two_characters_in_one_seat_are_refused_naming_the_field_and_the_seat() {
    let (mut w, car, driver, gunner, _) = world();
    seat_in(&mut w, driver, car, "driver");
    seat_in(&mut w, gunner, car, "driver");
    let why = refused(&w);
    assert!(
        why.contains("character.seated.seat is \"driver\"")
            && why.contains("entity 3 sits in seat \"driver\" of entity 1")
            && why.contains("one character"),
        "{why}"
    );
    // The first of them in id order is the one refused, naming the other.
    assert!(why.starts_with("entity 2: "), "{why}");
    // One in each: accepted.
    seat_in(&mut w, gunner, car, "gunner");
    w.validate().unwrap();
    // A hand-edited text that puts both in one seat is refused as it is read, before any
    // entity is made.
    let text = w.to_json().unwrap();
    let compact = squeezed(&text);
    let both = compact.replace(
        r#""seated":{"vehicle":1,"seat":"gunner"}"#,
        r#""seated":{"vehicle":1,"seat":"driver"}"#,
    );
    assert_ne!(both, compact);
    let why = World::from_json(&both).unwrap_err().to_string();
    assert!(
        why.contains("character.seated.seat is \"driver\"") && why.contains("one character"),
        "{why}"
    );
}

#[test]
fn a_change_that_takes_the_vehicle_or_the_seat_from_a_seated_character_is_refused() {
    let (mut w, car, driver, gunner, walker) = world();
    seat_in(&mut w, driver, car, "driver");
    seat_in(&mut w, gunner, car, "gunner");
    w.validate().unwrap();
    // The vehicle removed: the characters that sit in it are checked again.
    let mut gone = w.clone();
    gone.remove_entity(car);
    let why = refused_change(&w, &gone);
    assert!(
        why.contains("character.seated.vehicle is 1")
            && why.contains("no entity of this world has that id"),
        "{why}"
    );
    // Its `vehicle` component removed: no vehicle, though the entity stays.
    let mut bare = w.clone();
    bare.entity_mut(car).unwrap().remove_component("vehicle");
    let why = refused_change(&w, &bare);
    assert!(
        why.contains("character.seated.vehicle is entity 1")
            && why.contains("no `vehicle` component"),
        "{why}"
    );
    // A seat renamed under its occupant, and one removed.
    let mut renamed = w.clone();
    renamed
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .seats[0]
        .id = "pilot".to_owned();
    let why = refused_change(&w, &renamed);
    assert!(
        why.contains("character.seated.seat is \"driver\"") && why.contains("\"pilot\""),
        "{why}"
    );
    let mut fewer = w.clone();
    fewer
        .entity_mut(car)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .seats
        .remove(0);
    let why = refused_change(&w, &fewer);
    assert!(
        why.contains("character.seated.seat is \"driver\"") && why.contains("\"gunner\""),
        "{why}"
    );
    // A change that leaves the seats as they are is not refused: the walker moves, a crate
    // comes, and the seated characters themselves are touched.
    let mut other = w.clone();
    other
        .entity_mut(walker)
        .unwrap()
        .position
        .copy_from_slice(&[6.0, 0.0, 6.0]);
    other
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [9.0, 0.0, 0.0],
            components: vec![shape()],
            ..EntityDraft::default()
        })
        .unwrap();
    assert!(
        refused_change(&w, &other).is_empty(),
        "{}",
        refused_change(&w, &other)
    );
    // The seated character that goes frees its seat: nothing is refused, and the other
    // keeps theirs.
    let mut left = other.clone();
    left.remove_entity(driver);
    left.validate_change(&other).unwrap();
    assert_eq!(
        left.entity(gunner)
            .and_then(|e| e.character())
            .and_then(|c| c.seated.clone()),
        Some(SeatTaken {
            vehicle: car,
            seat: "gunner".to_owned()
        })
    );
    // The vehicle moved, its seats as they were: the seated characters follow it.
    let mut moved = w.clone();
    moved.entity_mut(car).unwrap().position[0] = 3.0;
    assert!(refused_change(&w, &moved).is_empty());
}
