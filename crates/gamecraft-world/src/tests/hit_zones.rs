//! The body of a character: the `hit_zones` and `plates` components (their fields, the zones
//! they resolve to, what a plate may name) and a launcher's `tissue_depth_m`.

use super::EXAMPLE_PRETTY;
use crate::{
    Character, Component, EntityDraft, HitZone, HitZones, Launcher, Limb, Material, Plate,
    PlateFacing, Plates, World,
};

fn steel() -> Material {
    Material {
        resistance_mpa: 5400.0,
        hard: true,
        ricochet_deg: 20.0,
        deflect_mrad_per_m: 100.0,
        density_kg_m3: None,
    }
}

fn soldier(zones: Option<HitZones>, plates: Option<Plates>) -> EntityDraft {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(crate::Health::default()),
    ];
    if let Some(z) = zones {
        components.push(Component::HitZones(z));
    }
    if let Some(p) = plates {
        components.push(Component::Plates(p));
    }
    EntityDraft {
        name: "Soldier".into(),
        components,
        ..EntityDraft::default()
    }
}

fn world() -> World {
    let mut w = World::new("Bodies", 5);
    w.materials.insert("sheet_steel".into(), steel());
    w
}

fn invalid(w: &World) -> String {
    w.validate().unwrap_err().to_string()
}

fn zone(name: &str, from: f64, to: f64, radius: f64) -> HitZone {
    HitZone {
        name: name.into(),
        from,
        to,
        radius,
        ..HitZone::default()
    }
}

/// A sound soldier gets `components` one by one on a world that is valid without them (what
/// `entity.set_component` does); the sentence of what is then wrong with the world.
fn refusing(components: Vec<Component>) -> String {
    let mut w = world();
    let id = w.add_entity(soldier(None, None)).unwrap();
    for component in components {
        w.entity_mut(id).unwrap().set_component(component);
    }
    invalid(&w)
}

/// That a draft is refused as it is added, with the same sentence.
fn refused(draft: EntityDraft) -> String {
    world().add_entity(draft).unwrap_err().to_string()
}

/// That a zone is accepted: the soldier wears it and the world is valid.
fn accepted(zone: HitZone) {
    let mut w = world();
    let id = w.add_entity(soldier(None, None)).unwrap();
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::HitZones(HitZones { zones: vec![zone] }));
    w.validate().unwrap();
}

#[test]
fn a_body_without_them_writes_what_it_did_and_one_with_them_round_trips() {
    assert!(!EXAMPLE_PRETTY.contains("hit_zones"));
    assert!(!EXAMPLE_PRETTY.contains("plates"));
    assert!(!EXAMPLE_PRETTY.contains("tissue_depth"));
    let mut w = world();
    // A character that says none of its own has the defaults.
    let id = w.add_entity(soldier(None, None)).unwrap();
    assert!(!w.entity(id).unwrap().has_zones());
    assert_eq!(w.entity(id).unwrap().zones(), HitZone::defaults().to_vec());
    let bare = w.to_json().unwrap();
    assert!(
        !bare.contains("hit_zones") && !bare.contains("plates"),
        "{bare}"
    );
    // The empty component turns the zones on, and writes only its (empty) list.
    let id = w
        .add_entity(soldier(Some(HitZones::default()), None))
        .unwrap();
    assert!(w.entity(id).unwrap().has_zones());
    let text = w.to_json().unwrap();
    assert!(text.contains(r#""type": "hit_zones""#), "{text}");
    assert!(!text.contains("\"from\""), "{text}");
    // A zone writes what is not the default, and reads back the same.
    let vest = Plates {
        plates: vec![
            Plate {
                zone: "thorax".into(),
                facing: PlateFacing::Front,
                material: "sheet_steel".into(),
                thickness_m: 0.00635,
            },
            Plate {
                zone: "head".into(),
                facing: PlateFacing::All,
                material: "sheet_steel".into(),
                thickness_m: 0.0015,
            },
        ],
    };
    let zones = HitZones {
        zones: vec![
            HitZone {
                name: "head".into(),
                from: 0.84,
                to: 1.0,
                radius: 0.45,
                damage: 5.0,
                down_above_j: Some(60.0),
                ..HitZone::default()
            },
            zone("tail", 0.0, 0.1, 0.2),
        ],
    };
    let id = w
        .add_entity(soldier(Some(zones.clone()), Some(vest.clone())))
        .unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains(r#""type": "hit_zones""#) && text.contains(r#""type": "plates""#),
        "{text}"
    );
    let json = serde_json::to_value(Component::HitZones(zones.clone())).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "type": "hit_zones",
            "zones": [
                {"name": "head", "from": 0.84, "to": 1.0, "radius": 0.45, "damage": 5.0, "down_above_j": 60.0},
                {"name": "tail", "from": 0.0, "to": 0.1, "radius": 0.2}
            ]
        })
    );
    let json = serde_json::to_value(Component::Plates(vest.clone())).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "type": "plates",
            "plates": [
                {"zone": "thorax", "facing": "front", "material": "sheet_steel", "thickness_m": 0.00635},
                {"zone": "head", "facing": "all", "material": "sheet_steel", "thickness_m": 0.0015}
            ]
        })
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let e = back.entity(id).unwrap();
    assert_eq!(e.hit_zones(), Some(&zones));
    assert_eq!(e.plates(), Some(&vest));
    // The defaults, the head replaced, the tail added.
    let effective = e.zones();
    assert_eq!(effective.len(), 9);
    assert_eq!(effective[0].name, "head");
    assert_eq!(effective[0].damage, 5.0);
    assert_eq!(effective[1], HitZone::defaults()[1]);
    assert_eq!(effective[8].name, "tail");
    assert!(Component::KINDS.contains(&"hit_zones") && Component::KINDS.contains(&"plates"));
    // A limb reads by its name and refuses any other.
    let z: HitZone = serde_json::from_str(
        r#"{"name": "arm", "from": 0.4, "to": 0.8, "radius": 0.2, "limb": "arm_left"}"#,
    )
    .unwrap();
    assert_eq!(z.limb, Some(Limb::ArmLeft));
    assert_eq!(Limb::parse("leg_right"), Some(Limb::LegRight));
    assert!(
        serde_json::from_str::<HitZone>(
            r#"{"name": "arm", "from": 0.4, "to": 0.8, "radius": 0.2, "limb": "wing"}#
    )
    .is_err());
    assert!(serde_json::from_str::<Component>(r#"{"type": "hit_zones", "zone": []}"#
        )
        .is_err()
    );
}

#[test]
fn bad_zones_name_the_field() {
    let msg = |zones: Vec<HitZone>| refusing(vec![Component::HitZones(HitZones { zones })]);
    let m = msg(vec![HitZone::default()]);
    assert!(
        m.contains("zones[0].name") && m.contains("plain name"),
        "{m}"
    );
    let m = msg(vec![zone("head", -0.1, 1.0, 0.4)]);
    assert!(m.contains("zones[0].from") && m.contains("-0.1"), "{m}");
    let m = msg(vec![zone("head", 0.9, 0.9, 0.4)]);
    assert!(m.contains("zones[0].to") && m.contains("0.9"), "{m}");
    let m = msg(vec![zone("head", 0.8, 1.2, 0.4)]);
    assert!(m.contains("zones[0].to"), "{m}");
    let m = msg(vec![HitZone {
        radius: 0.0,
        ..zone("head", 0.8, 1.0, 0.4)
    }]);
    assert!(m.contains("zones[0].radius"), "{m}");
    // A zone lies within the body: radius and offset are shares of its radius.
    let m = msg(vec![HitZone {
        offset: 0.4,
        ..zone("arm", 0.4, 0.8, 0.8)
    }]);
    assert!(
        m.contains("zones[0].radius") && m.contains("at most 0.6") && m.contains("0.4"),
        "{m}"
    );
    let m = msg(vec![HitZone {
        damage: -1.0,
        ..zone("head", 0.8, 1.0, 0.4)
    }]);
    assert!(m.contains("zones[0].damage"), "{m}");
    let m = msg(vec![HitZone {
        down_above_j: Some(-5.0),
        ..zone("head", 0.8, 1.0, 0.4)
    }]);
    assert!(m.contains("zones[0].down_above_j"), "{m}");
    let m = msg(vec![zone("big head", 0.8, 1.0, 0.4)]);
    assert!(m.contains("zones[0].name") && m.contains("big head"), "{m}");
    let m = msg(vec![
        zone("head", 0.8, 1.0, 0.4),
        zone("head", 0.8, 0.9, 0.4),
    ]);
    assert!(
        m.contains("zones[1].name") && m.contains("more than once"),
        "{m}"
    );
    let m = msg((0..33)
        .map(|i| zone(&format!("z{i}"), 0.0, 0.01, 0.1))
        .collect());
    assert!(m.contains("hit_zones.zones") && m.contains("41"), "{m}");
    // The same draft is refused as it is added, with the same sentence.
    let m = refused(soldier(
        Some(HitZones {
            zones: vec![zone("head", 0.9, 0.8, 0.4)],
        }),
        None,
    ));
    assert!(m.contains("zones[0].to") && m.contains("0.8"), "{m}");
    // A file's problems are said where serde sees them.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "head", "from": 0.5, "to": 1.0, "radius": 0.4, "limb": "nose"}]}
        ]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("nose") && e.contains("arm_left"), "{e}");
}

#[test]
fn down_after_is_written_only_when_set_and_round_trips() {
    // The defaults say none of it, so every world that does not use it writes what it did.
    for z in HitZone::defaults() {
        assert_eq!((z.down_after_s, z.down_after_above_j), (None, None));
    }
    let text = serde_json::to_string(&zone("thorax", 0.7, 0.86, 0.63)).unwrap();
    assert!(!text.contains("down_after"), "{text}");
    // The clock of a zone: how long a character hit there keeps fighting, and the energy a
    // hit must leave there to start it. Both may stand beside `down_above_j`, which wins.
    let gut = HitZone {
        down_after_s: Some(12.0),
        down_after_above_j: Some(150.0),
        ..zone("thorax", 0.7, 0.86, 0.63)
    };
    assert_eq!(
        serde_json::to_string(&gut).unwrap(),
        r#"{"name":"thorax","from":0.7,"to":0.86,"radius":0.63,"down_after_s":12.0,"down_after_above_j":150.0}"#
    );
    let back: HitZone = serde_json::from_str(&serde_json::to_string(&gut).unwrap()).unwrap();
    assert_eq!(back, gut);
    // Left out, the energy is 0: any hit that leaves energy there starts the clock.
    let z: HitZone = serde_json::from_str(
        r#"{"name": "gut", "from": 0.58, "to": 0.7, "radius": 0.57, "down_after_s": 300}"#,
    )
    .unwrap();
    assert_eq!((z.down_after_s, z.down_after_above_j), (Some(300.0), None));
    let mut w = world();
    let zones = HitZones {
        zones: vec![
            HitZone {
                down_above_j: Some(2500.0),
                ..gut.clone()
            },
            zone("gut", 0.58, 0.7, 0.57),
        ],
    };
    let id = w.add_entity(soldier(Some(zones.clone()), None)).unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains(r#""down_after_s": 12.0"#) && text.contains(r#""down_after_above_j": 150.0"#),
        "{text}"
    );
    assert_eq!(text.matches("down_after_s").count(), 1, "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.entity(id).unwrap().hit_zones(), Some(&zones));
}

#[test]
fn bad_down_after_names_the_field() {
    let msg = |zones: Vec<HitZone>| refusing(vec![Component::HitZones(HitZones { zones })]);
    let with = |down_after_s, down_after_above_j| HitZone {
        down_after_s,
        down_after_above_j,
        ..zone("thorax", 0.7, 0.86, 0.63)
    };
    // Above 0 and at most an hour.
    for (bad, shown) in [(0.0, "0"), (-3.0, "-3"), (3601.0, "3601")] {
        let m = msg(vec![with(Some(bad), None)]);
        assert!(
            m.contains("zones[0].down_after_s") && m.contains(shown) && m.contains("3600"),
            "{m}"
        );
    }
    let m = msg(vec![with(Some(f64::NAN), None)]);
    assert!(
        m.contains("zones[0].down_after_s") && m.contains("finite"),
        "{m}"
    );
    // The energy is 0 or more; and it only means something with the clock.
    let m = msg(vec![with(Some(10.0), Some(-5.0))]);
    assert!(
        m.contains("zones[0].down_after_above_j") && m.contains("-5"),
        "{m}"
    );
    let m = msg(vec![with(None, Some(150.0))]);
    assert!(
        m.contains("zones[0].down_after_above_j")
            && m.contains("down_after_s")
            && m.contains("150"),
        "{m}"
    );
    accepted(with(Some(5.0), Some(0.0)));
    accepted(with(Some(3600.0), Some(1e9)));
    // The same draft is refused as it is added, with the same sentence.
    let m = refused(soldier(
        Some(HitZones {
            zones: vec![with(Some(0.0), None)],
        }),
        None,
    ));
    assert!(
        m.contains("zones[0].down_after_s") && m.contains("0"),
        "{m}"
    );
    // A file's problems are said where they are.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "gut", "from": 0.58, "to": 0.7, "radius": 0.57, "down_after_above_j": 20}]}
        ]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("down_after_above_j") && e.contains("down_after_s"),
        "{e}"
    );
}

#[test]
fn plates_belong_to_a_character_cover_one_of_its_zones_and_name_a_material() {
    let plate = |zone: &str| Plate {
        zone: zone.into(),
        facing: PlateFacing::Back,
        material: "sheet_steel".into(),
        thickness_m: 0.02,
    };
    let vest = Plates {
        plates: vec![plate("thorax")],
    };
    // On anything but a character.
    let mut w = world();
    let crate_id = w
        .add_entity(EntityDraft {
            name: "Crate".into(),
            ..EntityDraft::default()
        })
        .unwrap();
    w.entity_mut(crate_id)
        .unwrap()
        .set_component(Component::Plates(vest.clone()));
    let m = invalid(&w);
    assert!(
        m.contains("components.plates") && m.contains("`character`"),
        "{m}"
    );
    let m = refused(EntityDraft {
        name: "Crate".into(),
        components: vec![Component::Plates(vest.clone())],
        ..EntityDraft::default()
    });
    assert!(m.contains("components.plates"), "{m}");
    // A zone the body does not have, with the ones it has.
    let m = refusing(vec![Component::Plates(Plates {
        plates: vec![plate("chest")],
    })]);
    assert!(
        m.contains("components.plates[0].zone")
            && m.contains("chest")
            && m.contains(
                "abdomen, arm_left, arm_right, head, leg_left, leg_right, pelvis, thorax"
            ),
        "{m}"
    );
    // With a `hit_zones` that adds one, it is one of them.
    let mut w = world();
    w.add_entity(soldier(
        Some(HitZones {
            zones: vec![zone("pouch", 0.5, 0.6, 0.5)],
        }),
        Some(Plates {
            plates: vec![plate("pouch")],
        }),
    ))
    .unwrap();
    w.validate().unwrap();
    // Thickness and the names' shapes.
    let msg = |plates: Vec<Plate>| refusing(vec![Component::Plates(Plates { plates })]);
    let m = msg(vec![Plate {
        thickness_m: 0.0,
        ..plate("thorax")
    }]);
    assert!(m.contains("plates[0].thickness_m"), "{m}");
    let m = msg(vec![Plate {
        thickness_m: 0.5,
        ..plate("thorax")
    }]);
    assert!(m.contains("plates[0].thickness_m"), "{m}");
    let m = msg(vec![Plate {
        material: "steel plate".into(),
        ..plate("thorax")
    }]);
    assert!(m.contains("plates[0].material"), "{m}");
    let m = msg(vec![plate("not a zone")]);
    assert!(m.contains("plates[0].zone"), "{m}");
    let m = msg((0..17).map(|i| plate(&format!("z{i}"))).collect());
    assert!(m.contains("components.plates") && m.contains("17"), "{m}");
    // A material the world does not have, with the ones it has.
    let m = msg(vec![Plate {
        material: "mud_brik".into(),
        ..plate("thorax")
    }]);
    assert!(
        m.contains("components.plates[0].material")
            && m.contains("mud_brik")
            && m.contains("sheet_steel"),
        "{m}"
    );
    let mut e = world();
    e.materials.clear();
    e.add_entity(soldier(None, Some(vest))).unwrap();
    let m = invalid(&e);
    assert!(m.contains("`materials` is empty"), "{m}");
}

#[test]
fn the_tissue_depth_of_a_round_is_written_only_when_set_and_checked() {
    let mut launcher = Launcher::default();
    assert_eq!(launcher.tissue_depth_m, None);
    let text = serde_json::to_string(&launcher).unwrap();
    assert!(!text.contains("tissue_depth"), "{text}");
    launcher.tissue_depth_m = Some(0.25);
    assert_eq!(
        serde_json::to_string(&launcher).unwrap(),
        r#"{"muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0,"dispersion_mrad":0.5,"rate_s":0.1,"magazine":10,"reload_s":2.5,"damage_per_joule":0.05,"muzzle_height_m":1.5,"max_flight_s":10.0,"sound_range_m":500.0,"tissue_depth_m":0.25}"#
    );
    let back: Launcher = serde_json::from_str(&serde_json::to_string(&launcher).unwrap()).unwrap();
    assert_eq!(back, launcher);
    for (bad, shown) in [(0.0, "0"), (-1.0, "-1"), (6.0, "6"), (f64::NAN, "NaN")] {
        let m = refusing(vec![Component::Launcher(Launcher {
            tissue_depth_m: Some(bad),
            ..Launcher::default()
        })]);
        assert!(
            m.contains("launcher.tissue_depth_m") && m.contains(shown),
            "{m}"
        );
    }
}
