//! A prism: the `shape` kind that keeps a footprint.

use super::example_world;
use crate::{
    Component, EntityDraft, Shape, ShapeCollider, ShapeKind, World,
    prism::{self, PrismMesh},
};

/// An L of 20 m2: 6 by 2 along x and 2 by 6 along z, counter-clockwise in (x, z).
fn ell() -> Vec<[f64; 2]> {
    vec![
        [0.0, 0.0],
        [6.0, 0.0],
        [6.0, 2.0],
        [2.0, 2.0],
        [2.0, 6.0],
        [0.0, 6.0],
    ]
}

fn prism_shape(outline: Vec<[f64; 2]>, holes: Vec<Vec<[f64; 2]>>, height_m: f64) -> Shape {
    Shape {
        kind: ShapeKind::Prism,
        outline,
        holes,
        height_m: Some(height_m),
        ..Shape::default()
    }
}

fn draft(name: &str, shape: Shape) -> EntityDraft {
    EntityDraft {
        name: name.into(),
        components: vec![Component::Shape(shape)],
        ..EntityDraft::default()
    }
}

/// The error of adding `draft` to a world, as text.
fn refused(draft: EntityDraft) -> String {
    let mut w = World::new("Test", 1);
    match w.add_entity(draft) {
        Ok(_) => panic!("the entity is accepted"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_prism_is_added_serialised_and_read_back() {
    let mut w = World::new("Test", 1);
    let id = w
        .add_entity(draft("L", prism_shape(ell(), vec![], 3.0)))
        .expect("a valid prism");
    let shape = match &w.entity(id).expect("there").components.first() {
        Some(Component::Shape(shape)) => shape.clone(),
        _ => panic!("no shape"),
    };
    assert_eq!(shape.kind, ShapeKind::Prism);
    assert_eq!(shape.extent(), [6.0, 3.0, 6.0]);
    assert_eq!(
        ShapeCollider::of(&shape, crate::Scale::ONE),
        (
            ShapeCollider::Prism {
                rings: vec![ell()],
                half_height: 1.5,
                area_m2: 20.0
            },
            [0.0, 1.5, 0.0]
        )
    );
    assert_eq!(
        ShapeCollider::of(&shape, crate::Scale::ONE).0.volume_m3(),
        60.0
    );
    let json = w.to_json().expect("serialises");
    assert!(
        json.contains(r#""kind": "prism""#),
        "the kind is written: {json}"
    );
    assert!(json.contains(r#""height_m": 3.0"#), "{json}");
    assert!(json.contains(r#""outline""#), "{json}");
    assert!(!json.contains(r#""holes""#), "no holes: not written");
    // `size` is written for every shape and read as nothing for a prism.
    assert!(json.contains("\"size\""), "{json}");
    let back = World::from_json(&json).expect("reads back");
    assert_eq!(back, w);
}

#[test]
fn a_prism_s_fields_are_empty_for_every_other_kind_and_not_written() {
    let w = example_world();
    let json = w.to_json().expect("serialises");
    assert!(!json.contains("outline"), "{json}");
    assert!(!json.contains("height_m"), "{json}");
    // The example document of the format, unchanged by the new fields.
    assert!(json.contains(r#""kind": "box""#), "{json}");
}

#[test]
fn a_ring_given_the_other_way_round_is_stored_reversed() {
    let mut back = ell();
    back.reverse();
    let mut w = World::new("Test", 1);
    let id = w
        .add_entity(draft("L", prism_shape(back.clone(), vec![], 3.0)))
        .expect("a clockwise outline is fine");
    let shape = match &w.entity(id).expect("there").components.first() {
        Some(Component::Shape(shape)) => shape.clone(),
        _ => panic!("no shape"),
    };
    // The document keeps the outline the one way round, whatever way it was given: the same
    // prism is the same file, and it diffs and merges.
    assert_eq!(shape.outline, ell());
    let ShapeCollider::Prism { rings, area_m2, .. } =
        ShapeCollider::of(&shape, crate::Scale::ONE).0
    else {
        panic!("no prism");
    };
    assert_eq!(rings, vec![ell()]);
    assert_eq!(area_m2, 20.0);
    // A hole given the other way round is stored the one way, and the text of the two
    // prisms is the same. The hole sits in the long arm of the L.
    let courtyard = vec![[0.5, 3.0], [0.5, 4.0], [1.5, 4.0], [1.5, 3.0]];
    let mut other = World::new("Other", 1);
    let by_hand = other
        .add_entity(draft("C", prism_shape(ell(), vec![courtyard.clone()], 3.0)))
        .expect("a prism with a hole");
    let turned = other
        .add_entity(draft(
            "C2",
            prism_shape(back, vec![reverse(courtyard)], 3.0),
        ))
        .expect("the same prism, drawn the other way round");
    let text_of = |w: &World, id: crate::EntityId| {
        serde_json::to_string(
            w.entity(id)
                .expect("there")
                .components
                .first()
                .expect("shape"),
        )
        .expect("json")
    };
    assert_eq!(text_of(&other, by_hand), text_of(&other, turned));
}

/// A ring's points in the other order.
fn reverse(mut ring: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    ring.reverse();
    ring
}

#[test]
fn a_prism_is_scaled_along_its_own_axes() {
    let shape = prism_shape(
        vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]],
        vec![],
        2.0,
    );
    let (collider, _) = ShapeCollider::of(
        &shape,
        crate::Scale {
            x: 2.0,
            y: 3.0,
            z: 4.0,
        },
    );
    assert_eq!(
        collider,
        ShapeCollider::Prism {
            rings: vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]],
            half_height: 3.0,
            area_m2: 16.0
        }
    );
    assert_eq!(collider.volume_m3(), 96.0);
}

#[test]
fn every_fault_names_its_field_and_the_nearest_valid_value() {
    // (what, field, text the error must hold)
    let square = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
    let cases: Vec<(&str, Shape, &str, &[&str])> = vec![
        (
            "no height",
            Shape {
                kind: ShapeKind::Prism,
                outline: ell(),
                ..Shape::default()
            },
            "shape.height_m",
            &["shape.height_m", "height in metres"],
        ),
        (
            "height out of range",
            prism_shape(ell(), vec![], 0.0),
            "shape.height_m",
            &["shape.height_m is 0", "from 0.001 to 10000"],
        ),
        (
            "height not finite",
            prism_shape(ell(), vec![], f64::NAN),
            "shape.height_m",
            &["shape.height_m", "finite"],
        ),
        (
            "too few points",
            prism_shape(vec![[0.0, 0.0], [1.0, 0.0]], vec![], 3.0),
            "shape.outline",
            &["shape.outline is 2 points", "3 to 256 points"],
        ),
        (
            "too many points",
            prism_shape(
                (0..257).map(|i| [i as f64 * 0.1, 0.0]).collect(),
                vec![],
                3.0,
            ),
            "shape.outline",
            &["shape.outline is 257 points", "3 to 256 points"],
        ),
        (
            "a coordinate out of range",
            prism_shape(vec![[0.0, 0.0], [20_000.0, 0.0], [0.0, 1.0]], vec![], 3.0),
            "shape.outline[1]",
            &[
                "shape.outline[1] is [20000, 0]",
                "point 1 has x = 20000",
                "-10000 to 10000",
            ],
        ),
        (
            "points too close",
            prism_shape(
                vec![[0.0, 0.0], [1.0, 0.0], [1.005, 0.0], [0.0, 1.0]],
                vec![],
                3.0,
            ),
            "shape.outline[2]",
            &["shape.outline[2]", "at least 0.01 m apart"],
        ),
        (
            "the last point on the first",
            prism_shape(
                vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.004]],
                vec![],
                3.0,
            ),
            "shape.outline[0]",
            &["shape.outline[0]", "at least 0.01 m apart"],
        ),
        (
            "a crossing outline",
            prism_shape(
                vec![[0.0, 0.0], [2.0, 1.0], [0.0, 1.0], [2.0, 0.0]],
                vec![],
                3.0,
            ),
            "shape.outline",
            &[
                "edge from point 0 to point 1 and the edge from point 2 to point 3",
                "move the points apart",
            ],
        ),
        (
            "no area",
            prism_shape(vec![[0.0, 0.0], [1.0, 0.0], [0.5, 0.001]], vec![], 3.0),
            "shape.outline",
            &["shape.outline is ", "at least 0.01 m2"],
        ),
        (
            "a hole outside",
            prism_shape(
                square.clone(),
                vec![vec![[3.0, 3.0], [5.0, 3.0], [5.0, 5.0]]],
                3.0,
            ),
            "shape.holes[0][1]",
            &[
                "shape.holes[0][1]",
                "inside the outline",
                "point 1 is outside",
            ],
        ),
        (
            "a hole on the outline's edge",
            prism_shape(
                square.clone(),
                vec![vec![[1.0, 4.0], [2.0, 3.0], [2.0, 4.5]]],
                3.0,
            ),
            "shape.holes[0]",
            &["shape.holes[0]", "inside the outline"],
        ),
        (
            "a hole touching the outline",
            prism_shape(
                vec![
                    [0.0, 0.0],
                    [6.0, 0.0],
                    [6.0, 6.0],
                    [4.0, 6.0],
                    [4.0, 2.0],
                    [2.0, 2.0],
                    [2.0, 6.0],
                    [0.0, 6.0],
                ],
                vec![vec![[1.0, 3.0], [5.0, 3.0], [5.0, 4.0]]],
                3.0,
            ),
            "shape.holes[0]",
            &["shape.holes[0]", "touches the outline"],
        ),
        (
            "a hole too thin",
            prism_shape(
                square.clone(),
                vec![vec![[1.0, 1.0], [2.0, 1.0], [2.0, 1.015]]],
                3.0,
            ),
            "shape.holes[0]",
            &["shape.holes[0]", "at least 0.01 m2"],
        ),
        (
            "two holes overlapping",
            prism_shape(
                square.clone(),
                vec![
                    vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0]],
                    vec![[1.5, 1.5], [2.5, 1.5], [2.5, 2.5]],
                ],
                3.0,
            ),
            "shape.holes[1]",
            &["shape.holes[1]", "holes[0]"],
        ),
        (
            "too many holes",
            prism_shape(
                square.clone(),
                (0..17)
                    .map(|i| {
                        vec![
                            [0.1 * i as f64, 0.1],
                            [0.1 * i as f64 + 0.05, 0.1],
                            [0.1 * i as f64, 0.15],
                        ]
                    })
                    .collect(),
                3.0,
            ),
            "shape.holes",
            &["shape.holes is 17 holes", "at most 16 holes"],
        ),
        (
            "too many points together",
            // A 256-point outline and 16 holes of 17 points: 528 together.
            prism_shape(
                on_square(3.0, 256),
                (0..16)
                    .map(|i| {
                        let (cx, cz) = (-1.5 + (i % 4) as f64, -1.5 + (i / 4) as f64);
                        on_square(0.3, 17)
                            .iter()
                            .map(|p| [p[0] + cx, p[1] + cz])
                            .collect()
                    })
                    .collect(),
                3.0,
            ),
            "shape.holes",
            &[
                "528 points in the outline and its holes",
                "at most 512 points together",
            ],
        ),
        (
            "an outline on a box",
            Shape {
                outline: ell(),
                ..Shape::default()
            },
            "shape.outline",
            &["shape.outline is 6 points", "only a prism has an outline"],
        ),
        (
            "a hole on a sphere",
            Shape {
                kind: ShapeKind::Sphere,
                size: [1.0; 3],
                holes: vec![vec![[0.0, 0.0], [0.1, 0.0], [0.0, 0.1]]],
                ..Shape::default()
            },
            "shape.holes",
            &["shape.holes is 1 holes", "only a prism has holes"],
        ),
        (
            "a height on a cylinder",
            Shape {
                kind: ShapeKind::Cylinder,
                size: [1.0, 2.0, 1.0],
                height_m: Some(2.0),
                ..Shape::default()
            },
            "shape.height_m",
            &["shape.height_m is 2", "only a prism has a height"],
        ),
    ];
    for (what, shape, field, texts) in cases {
        let text = refused(draft("Bad", shape));
        assert!(text.contains(field), "{what}: {text}");
        for t in texts {
            assert!(text.contains(t), "{what}: {t} not in {text}");
        }
    }
}

/// `n` points, the same distance apart, round the square of half width `half`, starting at its
/// corner (-half, -half) and going counter-clockwise in (x, z).
fn on_square(half: f64, n: usize) -> Vec<[f64; 2]> {
    let side = 2.0 * half;
    (0..n)
        .map(|i| {
            let along = (i as f64 / n as f64) * 4.0 * side;
            match along {
                a if a < side => [-half + a, -half],
                a if a < 2.0 * side => [half, -half + (a - side)],
                a if a < 3.0 * side => [half - (a - 2.0 * side), half],
                a => [-half, half - (a - 3.0 * side)],
            }
        })
        .collect()
}

#[test]
fn a_prism_stands_upright_and_is_never_a_body() {
    let tilted = EntityDraft {
        pitch_deg: 10.0,
        ..draft("Tilted", prism_shape(ell(), vec![], 3.0))
    };
    let text = refused(tilted);
    assert!(text.contains("pitch_deg is 10"), "{text}");
    assert!(text.contains("a prism stands upright"), "{text}");
    let rolled = EntityDraft {
        roll_deg: -5.0,
        ..draft("Rolled", prism_shape(ell(), vec![], 3.0))
    };
    let text = refused(rolled);
    assert!(text.contains("roll_deg is -5"), "{text}");

    let mut w = World::new("Test", 1);
    let with_body = EntityDraft {
        components: vec![
            Component::Shape(prism_shape(ell(), vec![], 3.0)),
            Component::Body(crate::Body::default()),
        ],
        ..EntityDraft::default()
    };
    let text = match w.add_entity(with_body) {
        Ok(_) => panic!("a prism with a body is accepted"),
        Err(e) => e.to_string(),
    };
    assert!(text.contains("a prism is a fixed collider"), "{text}");

    // A box can still be tilted and have a body.
    w.add_entity(EntityDraft {
        name: "Crate".into(),
        pitch_deg: 10.0,
        components: vec![
            Component::Shape(Shape::default()),
            Component::Body(crate::Body::default()),
        ],
        ..EntityDraft::default()
    })
    .expect("a tilted box with a body");
}

#[test]
fn a_prism_with_holes_and_its_mesh() {
    let mut w = World::new("Test", 1);
    let holes = vec![vec![[1.5, 1.5], [1.5, 2.5], [2.5, 2.5], [2.5, 1.5]]];
    let shape = prism_shape(
        vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
        holes.clone(),
        3.0,
    );
    let id = w
        .add_entity(draft("Courtyard", shape.clone()))
        .expect("valid");
    let json = w.to_json().expect("serialises");
    assert!(json.contains(r#""holes""#), "{json}");
    let back = World::from_json(&json).expect("reads back");
    assert_eq!(back, w);
    let shape = match &w.entity(id).expect("there").components.first() {
        Some(Component::Shape(shape)) => shape.clone(),
        _ => panic!("no shape"),
    };
    // The holes are kept as given; the collider's rings run the right way round.
    assert_eq!(shape.holes, holes);
    let rings = shape.prism_rings(crate::Scale::ONE);
    assert_eq!(rings.len(), 2);
    assert!(prism::is_clockwise(&rings[1]), "a hole runs clockwise");
    assert_eq!(
        rings[1][0],
        [1.5, 1.5],
        "a hole given clockwise starts where it was given"
    );
    assert_eq!(shape.extent(), [4.0, 3.0, 4.0]);
    let mesh = PrismMesh::build(&rings, 3.0).expect("builds");
    assert_eq!(mesh.triangle_count(), 40);
    let box_ = crate::components_box(
        &[Component::Shape(shape)],
        &std::collections::BTreeMap::new(),
    )
    .expect("a box");
    assert_eq!(box_, ([0.0, 0.0], [4.0, 4.0]));
}

#[test]
fn an_unknown_field_of_a_prism_is_refused() {
    let text = r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 2, "entities": [
        {"id": 1, "name": "P", "position": [0, 0, 0], "components": [
            {"type": "shape", "kind": "prism", "height_m": 3, "outline": [[0, 0], [1, 0], [0, 1]], "footprint": []}
        ]}]}"#;
    let err = World::from_json(text).expect_err("no `footprint` field");
    assert!(err.to_string().contains("footprint"), "{err}");
}
