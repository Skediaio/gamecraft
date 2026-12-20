//! The season in the document: a plant's own leaf density and the world's leaf fraction are
//! written only when they are set, so a document of before them keeps its text; what is set
//! round trips.

use crate::{Component, EntityDraft, Plant, World};

/// The plant of a world with a density of its own.
pub(crate) fn sparse(density: f64) -> Plant {
    Plant {
        species: "cornus-alba".into(),
        seed: 3,
        growth: 0.8,
        leaf_density_per_m: Some(density),
        felled: None,
    }
}

#[test]
fn a_leaf_density_and_a_leaf_fraction_are_written_only_when_set_and_round_trip() {
    let mut world = World::new("leaves", 1);
    world
        .add_entity(EntityDraft {
            name: "Dogwood".into(),
            components: vec![Component::Plant(Plant {
                leaf_density_per_m: None,
                felled: None,
                ..sparse(1.5)
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = world.to_json().unwrap();
    assert!(!text.contains("leaf_density_per_m"), "{text}");
    assert!(!text.contains("leaf_fraction"), "{text}");
    assert_eq!(world.environment.leaf_fraction, None);
    // Set: written, and read back the same.
    let mut world = World::new("leaves", 1);
    world
        .add_entity(EntityDraft {
            name: "Dogwood".into(),
            components: vec![Component::Plant(sparse(1.5))],
            ..EntityDraft::default()
        })
        .unwrap();
    world.environment.leaf_fraction = Some(0.25);
    let text = world.to_json().unwrap();
    assert!(text.contains("\"leaf_density_per_m\": 1.5"), "{text}");
    assert!(text.contains("\"leaf_fraction\": 0.25"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(
        back.entities()
            .next()
            .and_then(|e| e.plant())
            .map(|p| p.leaf_density_per_m),
        Some(Some(1.5))
    );
    assert_eq!(back.environment.leaf_fraction, Some(0.25));
    // The document text is stable: written again, the same text.
    assert_eq!(back.to_json().unwrap(), text);
    world.validate().unwrap();
    // Zero is a value, not the default: it is written.
    world.environment.leaf_fraction = Some(0.0);
    assert!(world.to_json().unwrap().contains("\"leaf_fraction\": 0.0"));
}
