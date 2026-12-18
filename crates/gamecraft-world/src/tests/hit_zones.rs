//! The body of a character: the `hit_zones` and `plates` components (their fields, the zones
//! they resolve to, what a plate may name), a launcher's `tissue_depth_m` and its
//! `fragmentation`.

use super::EXAMPLE_PRETTY;
use crate::{
    Character, Component, EntityDraft, Fragmentation, HitZone, HitZones, Ischaemia, Launcher, Limb,
    Material, Plate, PlateFacing, PlateSides, Plates, Reperfusion, World,
};

/// A plate of `sheet_steel` `thickness_m` thick on `zone`, facing `facing`, over the whole
/// zone (the band it had before there were bands).
fn whole_plate(zone: &str, facing: PlateFacing, thickness_m: f64) -> Plate {
    Plate {
        zone: zone.into(),
        facing: facing.into(),
        material: "sheet_steel".into(),
        thickness_m,
        ..Plate::default()
    }
}

fn steel() -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa: 5400.0,
        hard: true,
        ricochet_deg: 20.0,
        deflect_mrad_per_m: 100.0,
        density_kg_m3: None,
        wear: None,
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

/// The text of a world on one line, its whitespace runs each made one space: to look for a
/// component's fields whatever their indentation.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
            whole_plate("thorax", PlateFacing::Front, 0.00635),
            whole_plate("head", PlateFacing::All, 0.0015),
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
fn a_bone_is_written_only_when_declared_and_round_trips() {
    // The defaults declare no bone, so no world that says nothing gains a field.
    for zone in HitZone::defaults() {
        assert_eq!((zone.bone_radius, zone.fracture_above_j), (None, None));
    }
    let text = serde_json::to_string(&Component::HitZones(HitZones::default())).unwrap();
    assert!(
        !text.contains("bone_radius") && !text.contains("fracture"),
        "{text}"
    );
    // A thigh with its femur: the zone replaces the default as a whole, and writes only what
    // is not left out.
    let mut w = world();
    let thigh = HitZone {
        name: "leg_right".into(),
        from: 0.05,
        to: 0.47,
        radius: 0.4,
        offset: 0.35,
        damage: 0.6,
        limb: Some(Limb::LegRight),
        bone_radius: Some(0.25),
        fracture_above_j: Some(50.0),
        ..HitZone::default()
    };
    let arm = HitZone {
        name: "arm_left".into(),
        from: 0.44,
        to: 0.80,
        radius: 0.18,
        offset: -0.72,
        damage: 0.6,
        limb: Some(Limb::ArmLeft),
        // A bone without a threshold: any round that reaches it breaks it.
        bone_radius: Some(0.25),
        ..HitZone::default()
    };
    w.add_entity(soldier(
        Some(HitZones {
            zones: vec![thigh.clone(), arm.clone()],
        }),
        None,
    ))
    .unwrap();
    w.validate().unwrap();
    let json = serde_json::to_value(Component::HitZones(HitZones {
        zones: vec![thigh.clone(), arm.clone()],
    }))
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "type": "hit_zones",
            "zones": [
                {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
                 "damage": 0.6, "limb": "leg_right", "bone_radius": 0.25, "fracture_above_j": 50.0},
                {"name": "arm_left", "from": 0.44, "to": 0.80, "radius": 0.18, "offset": -0.72,
                 "damage": 0.6, "limb": "arm_left", "bone_radius": 0.25}
            ]
        })
    );
    let text = w.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let zones = back.entities().next().unwrap().zones();
    assert_eq!(zones.iter().filter(|z| z.bone_radius.is_some()).count(), 2);
    assert_eq!(zones[7], thigh, "the defaults keep their order");
    assert_eq!(zones[4], arm);
    assert_eq!(
        (zones[5].clone(), zones[6].clone(), zones[0].clone()),
        (
            HitZone::defaults()[5].clone(),
            HitZone::defaults()[6].clone(),
            HitZone::defaults()[0].clone()
        ),
        "untouched"
    );
    // A threshold of 0 is written, and is the default's meaning: any round that reaches it.
    let zero = HitZone {
        fracture_above_j: Some(0.0),
        ..arm.clone()
    };
    let text = serde_json::to_string(&zero).unwrap();
    assert!(text.contains("\"fracture_above_j\":0.0"), "{text}");
    assert_eq!(serde_json::from_str::<HitZone>(&text).unwrap(), zero);
}

#[test]
fn bad_bones_name_the_field() {
    let msg = |zones: Vec<HitZone>| refusing(vec![Component::HitZones(HitZones { zones })]);
    let thigh = || HitZone {
        limb: Some(Limb::LegRight),
        ..zone("leg_right", 0.05, 0.47, 0.4)
    };
    for (bad, shown) in [(0.0, "0"), (-0.1, "-0.1"), (1.5, "1.5"), (f64::NAN, "NaN")] {
        let m = msg(vec![HitZone {
            bone_radius: Some(bad),
            ..thigh()
        }]);
        assert!(
            m.contains("zones[0].bone_radius") && m.contains(shown),
            "{m}"
        );
    }
    // A bone disables a limb: a zone without `limb` has none to lose.
    let m = msg(vec![HitZone {
        bone_radius: Some(0.25),
        ..zone("thorax", 0.7, 0.86, 0.63)
    }]);
    assert!(
        m.contains("zones[0].bone_radius") && m.contains("`limb`") && m.contains("leg_left"),
        "{m}"
    );
    for (bad, shown) in [(-5.0, "-5"), (2e9, "2000000000"), (f64::INFINITY, "inf")] {
        let m = msg(vec![HitZone {
            bone_radius: Some(0.25),
            fracture_above_j: Some(bad),
            ..thigh()
        }]);
        assert!(
            m.contains("zones[0].fracture_above_j") && m.contains(shown),
            "{m}"
        );
    }
    // A threshold without a bone to break.
    let m = msg(vec![HitZone {
        fracture_above_j: Some(50.0),
        ..thigh()
    }]);
    assert!(
        m.contains("zones[0].fracture_above_j") && m.contains("`bone_radius`"),
        "{m}"
    );
    // The same zone in a file: said where serde and the validation see it.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "head", "from": 0.86, "to": 1.0, "radius": 0.4, "bone_radius": 0.5}]}
        ]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("bone_radius") && e.contains("`limb`"), "{e}");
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
fn a_zone_bleeds_only_when_it_says_so_and_round_trips() {
    // The defaults say none of it, so every world that does not use it writes what it did.
    for z in HitZone::defaults() {
        assert_eq!((z.bleed_ml_per_min, z.bleed_above_j), (None, None));
    }
    let text = serde_json::to_string(&zone("thorax", 0.7, 0.86, 0.63)).unwrap();
    assert!(!text.contains("bleed"), "{text}");
    // A thigh that bleeds at 200 mL/min from any hit that leaves 150 J there.
    let thigh = HitZone {
        bleed_ml_per_min: Some(200.0),
        bleed_above_j: Some(150.0),
        ..zone("leg_right", 0.05, 0.47, 0.40)
    };
    assert_eq!(
        serde_json::to_string(&thigh).unwrap(),
        r#"{"name":"leg_right","from":0.05,"to":0.47,"radius":0.4,"bleed_ml_per_min":200.0,"bleed_above_j":150.0}"#
    );
    let back: HitZone = serde_json::from_str(&serde_json::to_string(&thigh).unwrap()).unwrap();
    assert_eq!(back, thigh);
    // Left out, the energy is 0: any hit that leaves energy there opens the wound. A rate of 0
    // is written, and means no wound.
    let z: HitZone = serde_json::from_str(
        r#"{"name": "gut", "from": 0.58, "to": 0.7, "radius": 0.57, "bleed_ml_per_min": 0}"#,
    )
    .unwrap();
    assert_eq!((z.bleed_ml_per_min, z.bleed_above_j), (Some(0.0), None));
    let mut w = world();
    let zones = HitZones {
        zones: vec![
            HitZone {
                down_after_s: Some(12.0),
                ..thigh.clone()
            },
            zone("gut", 0.58, 0.7, 0.57),
        ],
    };
    let id = w.add_entity(soldier(Some(zones.clone()), None)).unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        flat(&text).contains(r#""bleed_ml_per_min": 200.0, "bleed_above_j": 150.0"#),
        "{text}"
    );
    assert_eq!(text.matches("bleed_ml_per_min").count(), 1, "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.entity(id).unwrap().hit_zones(), Some(&zones));
}

#[test]
fn bad_bleeding_names_the_field() {
    let msg = |zones: Vec<HitZone>| refusing(vec![Component::HitZones(HitZones { zones })]);
    let with = |bleed_ml_per_min, bleed_above_j| HitZone {
        bleed_ml_per_min,
        bleed_above_j,
        ..zone("thorax", 0.7, 0.86, 0.63)
    };
    // From 0 to 2000 millilitres per minute, and a number.
    for (bad, shown) in [(-3.0, "-3"), (2001.0, "2001"), (f64::NAN, "NaN")] {
        let m = msg(vec![with(Some(bad), None)]);
        assert!(
            m.contains("zones[0].bleed_ml_per_min") && m.contains(shown) && m.contains("2000"),
            "{m}"
        );
    }
    // The energy is 0 or more; and it only means something with a rate.
    let m = msg(vec![with(Some(10.0), Some(-5.0))]);
    assert!(
        m.contains("zones[0].bleed_above_j") && m.contains("-5"),
        "{m}"
    );
    let m = msg(vec![with(None, Some(150.0))]);
    assert!(
        m.contains("zones[0].bleed_above_j") && m.contains("bleed_ml_per_min") && m.contains("150"),
        "{m}"
    );
    accepted(with(Some(0.0), Some(0.0)));
    accepted(with(Some(2000.0), Some(1e9)));
    accepted(with(None, None));
    // The same draft is refused as it is added, with the same sentence.
    let m = refused(soldier(
        Some(HitZones {
            zones: vec![with(Some(-1.0), None)],
        }),
        None,
    ));
    assert!(
        m.contains("zones[0].bleed_ml_per_min") && m.contains("-1"),
        "{m}"
    );
    // A file's problems are said where they are.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "gut", "from": 0.58, "to": 0.7, "radius": 0.57, "bleed_above_j": 20}]}
        ]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("bleed_above_j") && e.contains("bleed_ml_per_min"),
        "{e}"
    );
}

#[test]
fn plates_belong_to_a_character_cover_one_of_its_zones_and_name_a_material() {
    let plate = |zone: &str| whole_plate(zone, PlateFacing::Back, 0.02);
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

#[test]
fn a_plate_that_says_no_band_and_one_side_writes_the_text_it_did() {
    // The text of a plate, to the character, as it was before bands and lists of sides.
    let plate = whole_plate("thorax", PlateFacing::Front, 0.00635);
    assert_eq!(
        serde_json::to_string(&plate).unwrap(),
        r#"{"zone":"thorax","facing":"front","material":"sheet_steel","thickness_m":0.00635}"#
    );
    let all = whole_plate("head", PlateFacing::All, 0.0015);
    assert_eq!(
        serde_json::to_string(&all).unwrap(),
        r#"{"zone":"head","facing":"all","material":"sheet_steel","thickness_m":0.0015}"#
    );
    // The same two, read from that text, are those two.
    let read: Vec<Plate> = serde_json::from_str(
        r#"[{"zone":"thorax","facing":"front","material":"sheet_steel","thickness_m":0.00635},
            {"zone":"head","facing":"all","material":"sheet_steel","thickness_m":0.0015}]"#,
    )
    .unwrap();
    assert_eq!(read, vec![plate, all.clone()]);
    assert_eq!((all.from, all.to), (0.0, 1.0));
}

#[test]
fn a_plate_covers_a_band_of_its_zone_written_only_where_it_leaves_the_default() {
    // A helmet from 0.45 of the head's band to its top: `from` is written, `to` is not.
    let helmet = Plate {
        from: 0.45,
        ..whole_plate("head", PlateFacing::All, 0.0015)
    };
    assert_eq!(
        serde_json::to_string(&helmet).unwrap(),
        r#"{"zone":"head","facing":"all","material":"sheet_steel","thickness_m":0.0015,"from":0.45}"#
    );
    // A side plate from the bottom of the zone to 0.7: `to` is written, `from` is not.
    let side = Plate {
        to: 0.7,
        ..whole_plate("thorax", PlateFacing::Left, 0.006)
    };
    assert_eq!(
        serde_json::to_string(&side).unwrap(),
        r#"{"zone":"thorax","facing":"left","material":"sheet_steel","thickness_m":0.006,"to":0.7}"#
    );
    // Both, read back from text, are those; a file that says `from` 0 and `to` 1 says the
    // whole zone, and is written as the whole zone.
    let read: Vec<Plate> = serde_json::from_str(
        r#"[{"zone":"head","facing":"all","material":"sheet_steel","thickness_m":0.0015,"from":0.45},
            {"zone":"thorax","facing":"left","material":"sheet_steel","thickness_m":0.006,"to":0.7},
            {"zone":"thorax","facing":"back","material":"sheet_steel","thickness_m":0.006,"from":0.0,"to":1.0}]"#,
    )
    .unwrap();
    assert_eq!(&read[..2], &[helmet.clone(), side.clone()]);
    assert_eq!(read[2], whole_plate("thorax", PlateFacing::Back, 0.006));
    assert_eq!(
        serde_json::to_string(&read[2]).unwrap(),
        r#"{"zone":"thorax","facing":"back","material":"sheet_steel","thickness_m":0.006}"#
    );
    // In a world: the text, and the world read back from it.
    let mut w = world();
    let worn = Plates {
        plates: vec![
            helmet.clone(),
            Plate {
                from: 0.2,
                to: 0.45,
                ..whole_plate("head", PlateFacing::Front, 0.005)
            },
            side,
        ],
    };
    let id = w.add_entity(soldier(None, Some(worn.clone()))).unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    let flat = flat(&text);
    assert!(
        flat.contains(
            r#""zone": "head", "facing": "all", "material": "sheet_steel", "thickness_m": 0.0015, "from": 0.45 }"#
        ) && flat.contains(
            r#""zone": "head", "facing": "front", "material": "sheet_steel", "thickness_m": 0.005, "from": 0.2, "to": 0.45 }"#
        ) && flat.contains(
            r#""zone": "thorax", "facing": "left", "material": "sheet_steel", "thickness_m": 0.006, "to": 0.7 }"#
        ),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.entity(id).unwrap().plates(), Some(&worn));
}

#[test]
fn a_plate_faces_one_side_or_a_list_of_them() {
    // One side reads from its name, and is written as its name.
    let one: Plate = serde_json::from_str(
        r#"{"zone":"thorax","facing":"front","material":"sheet_steel","thickness_m":0.006}"#,
    )
    .unwrap();
    assert_eq!(one.facing, PlateSides::from(PlateFacing::Front));
    assert_eq!(one.facing.sides(), &[PlateFacing::Front]);
    // A list of one is the name, written as the name.
    let listed: Plate = serde_json::from_str(
        r#"{"zone":"thorax","facing":["back"],"material":"sheet_steel","thickness_m":0.006}"#,
    )
    .unwrap();
    assert_eq!(listed.facing, PlateSides::from(PlateFacing::Back));
    assert_eq!(
        serde_json::to_value(&listed).unwrap()["facing"],
        serde_json::json!("back")
    );
    // Several sides: read as listed, written as listed, in that order.
    let both: Plate = serde_json::from_str(
        r#"{"zone":"thorax","facing":["left","right"],"material":"sheet_steel","thickness_m":0.006}"#,
    )
    .unwrap();
    assert_eq!(
        both.facing,
        PlateSides::new([PlateFacing::Left, PlateFacing::Right])
    );
    assert_eq!(
        serde_json::to_value(&both).unwrap(),
        serde_json::json!({"zone":"thorax","facing":["left","right"],"material":"sheet_steel",
            "thickness_m":0.006})
    );
    let back: Plate = serde_json::from_value(serde_json::to_value(&both).unwrap()).unwrap();
    assert_eq!(back, both);
    // Default: the front.
    let bare: Plate =
        serde_json::from_str(r#"{"zone":"thorax","material":"sheet_steel","thickness_m":0.006}"#)
            .unwrap();
    assert_eq!(bare.facing, PlateSides::default());
    assert_eq!(bare, whole_plate("thorax", PlateFacing::Front, 0.006));
    // In a world, the text has the list, and the world read back from it is the same.
    let mut w = world();
    let worn = Plates {
        plates: vec![both.clone(), whole_plate("head", PlateFacing::All, 0.002)],
    };
    w.add_entity(soldier(None, Some(worn.clone()))).unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        flat(&text).contains(
            r#""zone": "thorax", "facing": [ "left", "right" ], "material": "sheet_steel", "thickness_m": 0.006 }"#
        ),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), w);
}

#[test]
fn a_bad_band_or_list_of_sides_names_the_field() {
    let helmet = Plate {
        from: 0.45,
        ..whole_plate("head", PlateFacing::All, 0.0015)
    };
    let msg = |plates: Vec<Plate>| refusing(vec![Component::Plates(Plates { plates })]);
    let m = msg(vec![Plate {
        from: -0.1,
        ..helmet.clone()
    }]);
    assert!(m.contains("plates[0].from") && m.contains("-0.1"), "{m}");
    let m = msg(vec![Plate {
        to: 1.2,
        ..helmet.clone()
    }]);
    assert!(m.contains("plates[0].to") && m.contains("1.2"), "{m}");
    let m = msg(vec![Plate {
        to: f64::NAN,
        ..helmet.clone()
    }]);
    assert!(m.contains("plates[0].to"), "{m}");
    // `to` at most `from`: the band would be empty or reversed.
    let m = msg(vec![Plate {
        to: 0.45,
        ..helmet.clone()
    }]);
    assert!(m.contains("plates[0].to") && m.contains("0.45"), "{m}");
    let m = msg(vec![Plate {
        from: 0.6,
        to: 0.45,
        ..helmet.clone()
    }]);
    assert!(
        m.contains("plates[0].to") && m.contains("above `components.plates[0].from` 0.6"),
        "{m}"
    );
    // A plate that covers nothing of the zone's band from 1: `to` cannot be above it.
    let m = msg(vec![Plate {
        from: 1.0,
        ..helmet.clone()
    }]);
    assert!(m.contains("plates[0].to"), "{m}");
    // The sides: none, `all` beside another, one twice.
    let m = msg(vec![Plate {
        facing: PlateSides::new([]),
        ..helmet.clone()
    }]);
    assert!(
        m.contains("plates[0].facing") && m.contains("at least one"),
        "{m}"
    );
    let m = msg(vec![Plate {
        facing: PlateSides::new([PlateFacing::All, PlateFacing::Front]),
        ..helmet.clone()
    }]);
    assert!(
        m.contains("plates[0].facing") && m.contains("[all, front]") && m.contains("`all`"),
        "{m}"
    );
    let m = msg(vec![Plate {
        facing: PlateSides::new([PlateFacing::Front, PlateFacing::All]),
        ..helmet.clone()
    }]);
    assert!(m.contains("plates[0].facing") && m.contains("`all`"), "{m}");
    let m = msg(vec![Plate {
        facing: PlateSides::new([PlateFacing::Left, PlateFacing::Right, PlateFacing::Left]),
        ..helmet.clone()
    }]);
    assert!(
        m.contains("plates[0].facing[2]") && m.contains("more than once"),
        "{m}"
    );
    // The same draft is refused as it is added.
    let m = refused(soldier(
        None,
        Some(Plates {
            plates: vec![Plate {
                from: 0.9,
                to: 0.5,
                ..whole_plate("head", PlateFacing::All, 0.0015)
            }],
        }),
    ));
    assert!(
        m.contains("plates[0].to") && m.contains("0.5") && m.contains("0.9"),
        "{m}"
    );
    // A file's problems are said where serde sees them.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "plates", "plates": [{"zone": "head", "facing": "sideways", "material": "sheet_steel", "thickness_m": 0.002}]}]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("sideways") && e.contains("front"), "{e}");
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "plates", "plates": [{"zone": "head", "facing": ["left", 5], "material": "sheet_steel", "thickness_m": 0.002}]}]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("`5`") && e.contains("line"), "{e}");
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "plates", "plates": [{"zone": "head", "facing": true, "material": "sheet_steel", "thickness_m": 0.002}]}]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("a side of a zone") && e.contains("list of"),
        "{e}"
    );
}

/// The numbers of a 5.56 M193.
fn m193() -> Fragmentation {
    Fragmentation {
        reliable_above_mps: 823.0,
        none_below_mps: 762.0,
        after_depth_m: 0.12,
        fragments: 4,
        point_share: 0.6,
        spread_m: 0.07,
        fragment_depth_m: 0.08,
    }
}

/// A launcher's `fragmentation` is written only when set, round trips whole, and each bad
/// number of it is refused by name.
#[test]
fn the_fragmentation_block_is_written_only_when_set_and_checked() {
    let mut launcher = Launcher::default();
    assert_eq!(launcher.fragmentation, None);
    let text = serde_json::to_string(&launcher).unwrap();
    assert!(!text.contains("fragmentation"), "{text}");
    launcher.fragmentation = Some(m193());
    assert_eq!(
        serde_json::to_string(&launcher).unwrap(),
        r#"{"muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0,"dispersion_mrad":0.5,"rate_s":0.1,"magazine":10,"reload_s":2.5,"damage_per_joule":0.05,"muzzle_height_m":1.5,"max_flight_s":10.0,"sound_range_m":500.0,"fragmentation":{"reliable_above_mps":823.0,"none_below_mps":762.0,"after_depth_m":0.12,"fragments":4,"point_share":0.6,"spread_m":0.07,"fragment_depth_m":0.08}}"#
    );
    let back: Launcher = serde_json::from_str(&serde_json::to_string(&launcher).unwrap()).unwrap();
    assert_eq!(back, launcher);
    // The document of a world keeps it, and a world is valid with it.
    let mut w = world();
    let id = w.add_entity(soldier(None, None)).unwrap();
    let l = Launcher {
        tissue_depth_m: Some(0.25),
        fragmentation: Some(m193()),
        ..Launcher::default()
    };
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Launcher(l));
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"fragmentation\": {") && text.contains("\"reliable_above_mps\": 823.0"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), w);

    // Each number has its range, and the sentence names it.
    let with = |f: &dyn Fn(&mut Fragmentation)| {
        let mut block = m193();
        f(&mut block);
        refusing(vec![Component::Launcher(Launcher {
            fragmentation: Some(block),
            ..Launcher::default()
        })])
    };
    let msg = with(&|b| b.reliable_above_mps = 0.0);
    assert!(
        msg.contains("launcher.fragmentation.reliable_above_mps") && msg.contains("above 0"),
        "{msg}"
    );
    let msg = with(&|b| b.reliable_above_mps = f64::NAN);
    assert!(
        msg.contains("launcher.fragmentation.reliable_above_mps"),
        "{msg}"
    );
    let msg = with(&|b| b.none_below_mps = 900.0);
    assert!(
        msg.contains("launcher.fragmentation.none_below_mps")
            && msg.contains("823")
            && msg.contains("reliable_above_mps"),
        "{msg}"
    );
    let msg = with(&|b| b.none_below_mps = -1.0);
    assert!(
        msg.contains("launcher.fragmentation.none_below_mps"),
        "{msg}"
    );
    for (bad, shown) in [(0.0, "0"), (6.0, "6"), (f64::NAN, "NaN")] {
        let msg = with(&|b| b.after_depth_m = bad);
        assert!(
            msg.contains("launcher.fragmentation.after_depth_m") && msg.contains(shown),
            "{msg}"
        );
    }
    for bad in [0u32, 17, u32::MAX] {
        let msg = with(&|b| b.fragments = bad);
        assert!(
            msg.contains("launcher.fragmentation.fragments") && msg.contains("1 to 16"),
            "{msg}"
        );
    }
    for bad in [0.0, 1.0, -0.5, 1.5, f64::NAN] {
        let msg = with(&|b| b.point_share = bad);
        assert!(
            msg.contains("launcher.fragmentation.point_share")
                && msg.contains("above 0 and below 1"),
            "{msg}"
        );
    }
    let msg = with(&|b| b.spread_m = 0.0);
    assert!(msg.contains("launcher.fragmentation.spread_m"), "{msg}");
    let msg = with(&|b| b.spread_m = 0.08);
    assert!(
        msg.contains("launcher.fragmentation.spread_m")
            && msg.contains("fragment_depth_m")
            && msg.contains("0.08"),
        "{msg}"
    );
    for (bad, shown) in [(0.0, "0"), (6.0, "6"), (f64::NAN, "NaN")] {
        let msg = with(&|b| b.fragment_depth_m = bad);
        assert!(
            msg.contains("launcher.fragmentation.fragment_depth_m") && msg.contains(shown),
            "{msg}"
        );
    }
    // A field the block does not have is refused by the reader.
    let bad = serde_json::from_str::<Launcher>(
        r#"{"fragmentation": {"reliable_above_mps": 823, "bogus": 1}}"#,
    );
    assert!(bad.is_err(), "an unknown field of the block is refused");
}

#[test]
fn a_plate_s_width_and_bands_per_side_are_written_only_when_set_and_read_back() {
    // A SAPI 24.1 cm wide, and a high-cut helmet cut over the ears.
    let sapi: Plate = serde_json::from_str(
        r#"{"zone":"thorax","material":"sheet_steel","thickness_m":0.006,"width_m":0.241}"#,
    )
    .unwrap();
    assert_eq!(sapi.width_m, Some(0.241));
    assert!(sapi.bands.is_empty());
    let helmet: Plate = serde_json::from_str(
        r#"{"zone":"head","facing":"all","material":"sheet_steel","thickness_m":0.002,
            "from":0.6,"bands":{"right":{"from":0.8},"left":{"from":0.8,"to":0.95}}}"#,
    )
    .unwrap();
    assert_eq!(helmet.band(PlateFacing::Front), (0.6, 1.0));
    assert_eq!(helmet.band(PlateFacing::Right), (0.8, 1.0));
    assert_eq!(helmet.band(PlateFacing::Left), (0.8, 0.95));
    // Written in the sides' own order, each value only when given.
    assert_eq!(
        serde_json::to_value(&helmet).unwrap(),
        serde_json::json!({"zone":"head","facing":"all","material":"sheet_steel",
            "thickness_m":0.002,"from":0.6,
            "bands":{"left":{"from":0.8,"to":0.95},"right":{"from":0.8}}})
    );
    let mut w = world();
    w.add_entity(soldier(
        None,
        Some(Plates {
            plates: vec![sapi.clone(), helmet.clone()],
        }),
    ))
    .unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(flat(&text).contains(r#""width_m": 0.241"#), "{text}");
    assert_eq!(World::from_json(&text).unwrap(), w);
    // Without them nothing is written: a plate's text is what it always was.
    let bare = whole_plate("thorax", PlateFacing::Front, 0.006);
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        serde_json::json!({"zone":"thorax","facing":"front","material":"sheet_steel",
            "thickness_m":0.006})
    );
}

#[test]
fn a_boot_is_worn_from_the_lower_end_on_every_side_it_lies_on() {
    let mut boot = whole_plate("leg_right", PlateFacing::All, 0.005);
    assert!(boot.worn_from_the_lower_end(), "from 0, as it always was");
    boot.from = 0.4;
    assert!(!boot.worn_from_the_lower_end(), "from 0.4 of the zone up");
    // Every side brought down to the lower end by its band: the sole, by the plate's own
    // band, is bare.
    for side in PlateFacing::SIDES {
        boot.bands.insert(
            side,
            crate::PlateBand {
                from: Some(0.0),
                to: None,
            },
        );
    }
    assert!(!boot.worn_from_the_lower_end(), "the sole is bare");
    // From 0 all round, the front cut away at the bottom: not worn from the lower end on
    // that side.
    boot.from = 0.0;
    boot.bands.clear();
    boot.bands.insert(
        PlateFacing::Front,
        crate::PlateBand {
            from: Some(0.4),
            to: None,
        },
    );
    assert!(!boot.worn_from_the_lower_end(), "the front is cut away");
    // Where a side ends, at the top, is nothing to it.
    boot.bands.clear();
    boot.bands.insert(
        PlateFacing::Front,
        crate::PlateBand {
            from: None,
            to: Some(0.8),
        },
    );
    assert!(boot.worn_from_the_lower_end());
    // On no side, which validation refuses: worn nowhere, whatever its band.
    boot.bands.clear();
    let on_no_side: [PlateFacing; 0] = [];
    boot.facing = PlateSides::new(on_no_side);
    assert!(!boot.worn_from_the_lower_end(), "on no side");
}

#[test]
fn a_plate_without_a_band_per_side_is_worn_from_the_lower_end_as_it_always_was() {
    // The fall's boot test read `from <= 0` alone before there were bands: on every list of
    // sides, and for a `from` that is not a number, the two agree.
    let sides = [
        PlateSides::new([PlateFacing::Front]),
        PlateSides::new([PlateFacing::Back]),
        PlateSides::new([PlateFacing::Left]),
        PlateSides::new([PlateFacing::Right]),
        PlateSides::new([PlateFacing::All]),
        PlateSides::new([PlateFacing::Front, PlateFacing::Back]),
        PlateSides::new([PlateFacing::Left, PlateFacing::Right]),
        PlateSides::new([PlateFacing::Back, PlateFacing::Front]),
    ];
    for facing in sides {
        for from in [-0.5, 0.0, 1e-12, 0.4, 1.0, f64::NAN] {
            let plate = Plate {
                from,
                facing: facing.clone(),
                ..whole_plate("leg_right", PlateFacing::Front, 0.005)
            };
            assert_eq!(
                plate.worn_from_the_lower_end(),
                from <= 0.0,
                "{facing:?} from {from}"
            );
        }
    }
}

#[test]
fn a_bad_width_or_band_per_side_names_the_field() {
    let msg = |plates: Vec<Plate>| refusing(vec![Component::Plates(Plates { plates })]);
    let front = whole_plate("thorax", PlateFacing::Front, 0.006);
    for bad in [0.0, -0.2, 2.5, f64::NAN, f64::INFINITY] {
        let m = msg(vec![Plate {
            width_m: Some(bad),
            ..front.clone()
        }]);
        assert!(
            m.contains("plates[0].width_m") && m.contains("at most 2"),
            "{bad}: {m}"
        );
    }
    // A plate all around has no side to be centred on.
    let m = msg(vec![Plate {
        width_m: Some(0.24),
        ..whole_plate("head", PlateFacing::All, 0.002)
    }]);
    assert!(
        m.contains("plates[0].width_m") && m.contains("`all`"),
        "{m}"
    );
    let banded = |side: PlateFacing, from: Option<f64>, to: Option<f64>, facing: PlateFacing| {
        let mut plate = whole_plate("head", facing, 0.002);
        plate.from = 0.6;
        plate.bands.insert(side, crate::PlateBand { from, to });
        plate
    };
    // A band for `all`, or for a side the plate does not lie on.
    let m = msg(vec![banded(
        PlateFacing::All,
        Some(0.5),
        None,
        PlateFacing::All,
    )]);
    assert!(m.contains("plates[0].bands.all"), "{m}");
    let m = msg(vec![banded(
        PlateFacing::Left,
        Some(0.5),
        None,
        PlateFacing::Front,
    )]);
    assert!(
        m.contains("plates[0].bands.left") && m.contains("`facing` is front"),
        "{m}"
    );
    // Out of range, and a band whose `to` is not above its `from` (the plate's own, when the
    // band leaves it out).
    let m = msg(vec![banded(
        PlateFacing::Left,
        Some(-0.1),
        None,
        PlateFacing::All,
    )]);
    assert!(m.contains("plates[0].bands.left.from"), "{m}");
    let m = msg(vec![banded(
        PlateFacing::Left,
        None,
        Some(1.5),
        PlateFacing::All,
    )]);
    assert!(m.contains("plates[0].bands.left.to"), "{m}");
    let m = msg(vec![banded(
        PlateFacing::Back,
        None,
        Some(0.5),
        PlateFacing::All,
    )]);
    assert!(
        m.contains("plates[0].bands.back.to") && m.contains("0.6"),
        "{m}"
    );
    let m = msg(vec![banded(
        PlateFacing::Right,
        Some(f64::NAN),
        None,
        PlateFacing::All,
    )]);
    assert!(m.contains("plates[0].bands.right.from"), "{m}");
    // A file with a side that is none, or a field a band does not have.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "plates", "plates": [{"zone": "head", "facing": "all", "material": "sheet_steel", "thickness_m": 0.002, "bands": {"top": {"from": 0.5}}}]}]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("top") && e.contains("front"), "{e}");
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "plates", "plates": [{"zone": "head", "facing": "all", "material": "sheet_steel", "thickness_m": 0.002, "bands": {"left": {"start": 0.5}}}]}]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("start") && e.contains("from"), "{e}");
}

#[test]
fn an_ischaemia_block_round_trips_and_every_world_without_it_writes_what_it_did() {
    // The defaults say none of it, so every world that does not use it writes what it did.
    for z in HitZone::defaults() {
        assert_eq!(z.ischaemia, None);
    }
    let text = serde_json::to_string(&zone("thorax", 0.7, 0.86, 0.63)).unwrap();
    assert!(!text.contains("ischaemia"), "{text}");
    // A thigh whose limb loses function after two hours without blood and is lost after six.
    let thigh = HitZone {
        limb: Some(Limb::LegRight),
        ischaemia: Some(Ischaemia {
            suffers_after_s: 7200.0,
            lost_after_s: 21600.0,
            reperfusion: None,
        }),
        ..zone("leg_right", 0.05, 0.47, 0.40)
    };
    assert_eq!(
        serde_json::to_string(&thigh).unwrap(),
        r#"{"name":"leg_right","from":0.05,"to":0.47,"radius":0.4,"limb":"leg_right","ischaemia":{"suffers_after_s":7200.0,"lost_after_s":21600.0}}"#
    );
    let back: HitZone = serde_json::from_str(&serde_json::to_string(&thigh).unwrap()).unwrap();
    assert_eq!(back, thigh);
    let mut w = world();
    let zones = HitZones { zones: vec![thigh] };
    let id = w.add_entity(soldier(Some(zones.clone()), None)).unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    let flat = flat(&text);
    assert!(
        flat.contains(r#""ischaemia""#)
            && flat.contains(r#""suffers_after_s": 7200.0"#)
            && flat.contains(r#""lost_after_s": 21600.0"#),
        "{flat}"
    );
    assert_eq!(text.matches("ischaemia").count(), 1, "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.entity(id).unwrap().hit_zones(), Some(&zones));
}

#[test]
fn bad_ischaemia_names_the_field() {
    let msg = |zones: Vec<HitZone>| refusing(vec![Component::HitZones(HitZones { zones })]);
    let with = |suffers_after_s, lost_after_s| HitZone {
        limb: Some(Limb::LegRight),
        ischaemia: Some(Ischaemia {
            suffers_after_s,
            lost_after_s,
            reperfusion: None,
        }),
        ..zone("leg_right", 0.05, 0.47, 0.40)
    };
    // Both above 0 and at most a day, and numbers.
    for (field, bad, shown) in [
        ("suffers_after_s", -3.0, "-3"),
        ("suffers_after_s", 0.0, "0"),
        ("suffers_after_s", f64::NAN, "NaN"),
        ("suffers_after_s", 90000.0, "90000"),
        ("lost_after_s", -3.0, "-3"),
        ("lost_after_s", f64::NAN, "NaN"),
        ("lost_after_s", 90000.0, "90000"),
    ] {
        let m = msg(vec![if field == "lost_after_s" {
            with(100.0, bad)
        } else {
            with(bad, 100.0)
        }]);
        assert!(
            m.contains(&format!("zones[0].ischaemia.{field}"))
                && m.contains(shown)
                && m.contains("86400"),
            "{field}: {m}"
        );
    }
    // The limb is lost no sooner than it begins to suffer.
    let m = msg(vec![with(7200.0, 3600.0)]);
    assert!(
        m.contains("zones[0].ischaemia.lost_after_s")
            && m.contains("3600")
            && m.contains("suffers_after_s")
            && m.contains("7200"),
        "{m}"
    );
    accepted(with(7200.0, 7200.0));
    accepted(with(7200.0, 21600.0));
    accepted(with(0.001, 86400.0));
    // Only on a limb's zone: a tourniquet starves the limb it is tied to.
    let m = refusing(vec![Component::HitZones(HitZones {
        zones: vec![HitZone {
            ischaemia: Some(Ischaemia {
                suffers_after_s: 7200.0,
                lost_after_s: 21600.0,
                reperfusion: None,
            }),
            ..zone("thorax", 0.7, 0.86, 0.63)
        }],
    })]);
    assert!(
        m.contains("zones[0].ischaemia") && m.contains("limb") && m.contains("thorax"),
        "{m}"
    );
    // The same draft is refused as it is added, with the same sentence.
    let m = refused(soldier(
        Some(HitZones {
            zones: vec![with(-1.0, 10.0)],
        }),
        None,
    ));
    assert!(
        m.contains("zones[0].ischaemia.suffers_after_s") && m.contains("-1"),
        "{m}"
    );
    // A field the block does not have.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.40, "limb": "leg_right", "ischaemia": {"suffers_after_s": 7200, "lost_after_s": 3600}}]}
        ]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("ischaemia.lost_after_s") && e.contains("3600"),
        "{e}"
    );
}

#[test]
fn a_reperfusion_block_round_trips_and_a_block_without_it_writes_what_it_did() {
    // An `ischaemia` block without `reperfusion` writes what it did this morning.
    let plain = Ischaemia {
        suffers_after_s: 7200.0,
        lost_after_s: 21600.0,
        reperfusion: None,
    };
    assert!(
        !serde_json::to_string(&plain)
            .unwrap()
            .contains("reperfusion")
    );
    // ... and one that says what a release costs the body writes the three numbers.
    let thigh = HitZone {
        limb: Some(Limb::LegRight),
        ischaemia: Some(Ischaemia {
            suffers_after_s: 7200.0,
            lost_after_s: 21600.0,
            reperfusion: Some(Reperfusion {
                above_s: 5400.0,
                worst_at_s: 18000.0,
                takes: 0.4,
            }),
        }),
        ..zone("leg_right", 0.05, 0.47, 0.40)
    };
    assert_eq!(
        serde_json::to_string(&thigh).unwrap(),
        r#"{"name":"leg_right","from":0.05,"to":0.47,"radius":0.4,"limb":"leg_right","ischaemia":{"suffers_after_s":7200.0,"lost_after_s":21600.0,"reperfusion":{"above_s":5400.0,"worst_at_s":18000.0,"takes":0.4}}}"#
    );
    let back: HitZone = serde_json::from_str(&serde_json::to_string(&thigh).unwrap()).unwrap();
    assert_eq!(back, thigh);
    let mut w = world();
    let zones = HitZones { zones: vec![thigh] };
    let id = w.add_entity(soldier(Some(zones.clone()), None)).unwrap();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    let flat = flat(&text);
    assert!(
        flat.contains(r#""reperfusion""#)
            && flat.contains(r#""above_s": 5400.0"#)
            && flat.contains(r#""worst_at_s": 18000.0"#)
            && flat.contains(r#""takes": 0.4"#),
        "{flat}"
    );
    assert_eq!(text.matches("reperfusion").count(), 1, "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.entity(id).unwrap().hit_zones(), Some(&zones));
}

#[test]
fn bad_reperfusion_names_the_field() {
    let msg = |zones: Vec<HitZone>| refusing(vec![Component::HitZones(HitZones { zones })]);
    let with = |reperfusion| HitZone {
        limb: Some(Limb::LegRight),
        ischaemia: Some(Ischaemia {
            suffers_after_s: 7200.0,
            lost_after_s: 21600.0,
            reperfusion: Some(reperfusion),
        }),
        ..zone("leg_right", 0.05, 0.47, 0.40)
    };
    let block = |above_s, worst_at_s, takes| Reperfusion {
        above_s,
        worst_at_s,
        takes,
    };
    // Times above 0 and at most a day, and numbers.
    for (field, bad, shown) in [
        ("above_s", -3.0, "-3"),
        ("above_s", 0.0, "0"),
        ("above_s", f64::NAN, "NaN"),
        ("above_s", 90000.0, "90000"),
        ("worst_at_s", -3.0, "-3"),
        ("worst_at_s", f64::NAN, "NaN"),
        ("worst_at_s", 90000.0, "90000"),
    ] {
        let m = msg(vec![if field == "worst_at_s" {
            with(block(100.0, bad, 0.5))
        } else {
            with(block(bad, 100.0, 0.5))
        }]);
        assert!(
            m.contains(&format!("zones[0].ischaemia.reperfusion.{field}"))
                && m.contains(shown)
                && m.contains("86400"),
            "{field}: {m}"
        );
    }
    // The share of the body's health: above 0, at most 1, and a number.
    for (bad, shown) in [(-0.5, "-0.5"), (0.0, "0"), (1.5, "1.5"), (f64::NAN, "NaN")] {
        let m = msg(vec![with(block(3600.0, 7200.0, bad))]);
        assert!(
            m.contains("zones[0].ischaemia.reperfusion.takes") && m.contains(shown),
            "{m}"
        );
    }
    // A release costs no less for a limb that was longer without blood.
    let m = msg(vec![with(block(7200.0, 3600.0, 0.5))]);
    assert!(
        m.contains("zones[0].ischaemia.reperfusion.worst_at_s")
            && m.contains("3600")
            && m.contains("above_s")
            && m.contains("7200"),
        "{m}"
    );
    accepted(with(block(3600.0, 3600.0, 1.0)));
    accepted(with(block(0.001, 86400.0, 0.001)));
    // The same draft is refused as it is added, with the same sentence.
    let m = refused(soldier(
        Some(HitZones {
            zones: vec![with(block(10.0, 5.0, 0.5))],
        }),
        None,
    ));
    assert!(
        m.contains("zones[0].ischaemia.reperfusion.worst_at_s") && m.contains("5"),
        "{m}"
    );
    // A field the block does not have.
    let e = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "character"},
            {"type": "hit_zones", "zones": [{"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.40, "limb": "leg_right", "ischaemia": {"suffers_after_s": 7200, "lost_after_s": 21600, "reperfusion": {"above_s": 3600, "worst_at_s": 7200, "takes": 0.5, "per_hour": 1}}}]}
        ]}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("unknown field `per_hour`") && e.contains("`worst_at_s`"),
        "{e}"
    );
}
