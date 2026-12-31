//! Materials: the world's `materials` table, the `material` component, the ground's material,
//! a launcher's `diameter_mm` and `penetrator`, and what the collision parts of model assets are
//! made of.

use super::EXAMPLE_PRETTY;
use crate::{
    Component, EntityDraft, Launcher, MadeOf, Material, Model, ModelBox, ModelCollider, Terrain,
    World,
};
use std::collections::BTreeMap;

fn drywall() -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa: 270.0,
        hard: false,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 300.0,
        density_kg_m3: None,
        wear: None,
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
        density_kg_m3: Some(7850.0),
        wear: None,
    }
}

fn wall_world() -> World {
    let mut w = World::new("Materials", 3);
    w.materials.insert("drywall".into(), drywall());
    w.materials.insert("sheet_steel".into(), steel());
    w.add_entity(EntityDraft {
        name: "Wall".into(),
        position: [0.0, 0.0, -5.0],
        components: vec![
            Component::Shape(crate::Shape {
                kind: crate::ShapeKind::Box,
                size: [4.0, 2.5, 0.2],
                ..crate::Shape::default()
            }),
            Component::Material(MadeOf {
                material: "drywall".into(),
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

fn invalid(w: &World) -> String {
    w.validate().unwrap_err().to_string()
}

#[test]
fn a_world_without_materials_writes_what_it_did_and_one_with_them_round_trips() {
    // Nothing names a material: no key, the text is the one it always was.
    assert!(!EXAMPLE_PRETTY.contains("materials"));
    assert!(!EXAMPLE_PRETTY.contains("diameter_mm"));
    assert!(!EXAMPLE_PRETTY.contains("penetrator"));
    let w = wall_world();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"type\": \"material\"") && text.contains("\"material\": \"drywall\""),
        "{text}"
    );
    assert!(
        text.contains(
            r#""materials": {
    "drywall": {
      "resistance_mpa": 270.0,
      "deflect_mrad_per_m": 300.0
    },
    "sheet_steel": {
      "resistance_mpa": 5400.0,
      "hard": true,
      "ricochet_deg": 20.0,
      "deflect_mrad_per_m": 100.0,
      "density_kg_m3": 7850.0
    }
  }"#
        ),
        "{text}"
    );
    // The table is written after the entities and the scenario, at the end.
    assert!(text.find("\"materials\"").unwrap() > text.find("\"entities\"").unwrap());
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.material("sheet_steel"), Some(&steel()));
    assert_eq!(
        back.entities().next().unwrap().made_of().unwrap().material,
        "drywall"
    );
    // An empty table is not written either.
    let empty = World::from_json(&World::new("e", 1).to_json().unwrap()).unwrap();
    assert!(empty.materials.is_empty());
    assert_eq!(
        empty.to_json().unwrap(),
        World::new("e", 1).to_json().unwrap()
    );
}

#[test]
fn a_material_reads_with_its_defaults() {
    let m: Material = serde_json::from_str(r#"{"resistance_mpa": 100}"#).unwrap();
    assert_eq!(
        m,
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 100.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: None,
        }
    );
    // Only what is not the default is written.
    assert_eq!(
        serde_json::to_string(&m).unwrap(),
        r#"{"resistance_mpa":100.0}"#
    );
    assert!(serde_json::from_str::<Material>(r#"{"resistance_mpa": 100, "density": 1}"#).is_err());
    assert!(serde_json::from_str::<Material>(r#"{}"#).is_err());
    assert!(serde_json::from_str::<Component>(r#"{"type": "material"}"#).is_err());
    assert!(
        serde_json::from_str::<Component>(r#"{"type": "material", "material": "x", "name": "x"}"#)
            .is_err()
    );
    assert!(Component::KINDS.contains(&"material"));
}

#[test]
fn bad_materials_name_the_field() {
    let msg = |f: &dyn Fn(&mut World)| {
        let mut w = wall_world();
        f(&mut w);
        invalid(&w)
    };
    let m = msg(&|w| w.materials.get_mut("drywall").unwrap().resistance_mpa = 0.0);
    assert!(m.contains("materials.drywall.resistance_mpa"), "{m}");
    let m = msg(&|w| w.materials.get_mut("drywall").unwrap().ricochet_deg = 91.0);
    assert!(m.contains("materials.drywall.ricochet_deg"), "{m}");
    let m = msg(&|w| w.materials.get_mut("drywall").unwrap().deflect_mrad_per_m = -1.0);
    assert!(m.contains("materials.drywall.deflect_mrad_per_m"), "{m}");
    let m = msg(&|w| {
        w.materials.get_mut("sheet_steel").unwrap().density_kg_m3 = Some(0.0);
    });
    assert!(m.contains("materials.sheet_steel.density_kg_m3"), "{m}");
    let m = msg(&|w| {
        w.materials.insert("not a name".into(), drywall());
    });
    assert!(m.contains("materials") && m.contains("not a name"), "{m}");
    let m = msg(&|w| {
        for i in 0..256 {
            w.materials.insert(format!("m{i}"), drywall());
        }
    });
    assert!(m.contains("materials") && m.contains("256"), "{m}");
    // A file's problems are said where serde sees them.
    let e = World::from_json(r#"{"gamecraft": 1, "materials": {"sand": {"resistance_mpa": -5}}}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("materials.sand.resistance_mpa"), "{e}");
    let e = World::from_json(r#"{"gamecraft": 1, "materials": {"sand": {"R": 5}}}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("R") || e.contains("materials"), "{e}");
}

#[test]
fn a_surface_must_name_a_material_the_world_has() {
    let mut w = wall_world();
    let wall = w.entities().next().unwrap().id;
    // A component that names nothing there is, with what there is.
    w.entity_mut(wall)
        .unwrap()
        .set_component(Component::Material(MadeOf {
            material: "mud_brik".into(),
        }));
    let m = invalid(&w);
    assert!(
        m.contains("components.material")
            && m.contains("mud_brik")
            && m.contains("drywall, sheet_steel"),
        "{m}"
    );
    // An empty table says so.
    let mut e = wall_world();
    e.materials.clear();
    let m = invalid(&e);
    assert!(m.contains("`materials` is empty"), "{m}");
    // The ground's material too.
    let mut t = wall_world();
    t.terrain = Some(Terrain {
        material: Some("earth".into()),
        ..Terrain::default()
    });
    let m = invalid(&t);
    assert!(m.contains("terrain.material") && m.contains("earth"), "{m}");
    t.terrain.as_mut().unwrap().material = Some("sheet_steel".into());
    t.validate().unwrap();
    let text = t.to_json().unwrap();
    assert!(text.contains("\"material\": \"sheet_steel\""), "{text}");
    assert_eq!(World::from_json(&text).unwrap(), t);
    // A material that is not a plain name is refused by the component's own check.
    let c: Component =
        serde_json::from_str(r#"{"type": "material", "material": "concrete block"}"#).unwrap();
    let e = c
        .validate(crate::error::Ctx::WORLD)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("components.material") && e.contains("concrete block"),
        "{e}"
    );
    assert!(crate::is_material_name("concrete_block") && !crate::is_material_name("a b"));
}

#[test]
fn a_changed_table_rechecks_every_surface() {
    let before = wall_world();
    let mut after = before.clone();
    after.materials.remove("drywall");
    // No entity changed, yet the wall's reference is dangling now: so every entity is looked
    // at, not only the changed ones.
    assert!(after.changes_since(&before).is_none());
    let m = after.validate_change(&before).unwrap_err().to_string();
    assert!(
        m.contains("components.material") && m.contains("drywall"),
        "{m}"
    );
    // A material that changed its numbers leaves the references standing.
    let mut after = before.clone();
    after.materials.get_mut("drywall").unwrap().hard = true;
    after.validate_change(&before).unwrap();
    // ... and costs no entity a second look (2026-12-07): the change is listed, and it
    // touched no entity, so a `material.set` on a running world takes over nothing else.
    let changes = after.changes_since(&before).unwrap();
    assert!(changes.changed.is_empty() && changes.removed.is_empty());
    assert_eq!(after.validate_change(&before).unwrap(), 0);
    // A material that came is listed the same way; one that went is not (above).
    let mut after = before.clone();
    after.materials.insert("earth".into(), drywall());
    assert!(after.changes_since(&before).unwrap().touched().is_empty());
    after.materials.remove("drywall");
    assert!(after.changes_since(&before).is_none());
}

#[test]
fn what_still_names_a_material_is_listed_by_what_it_leaves_dangling() {
    let mut w = wall_world();
    let wall = w.entities().next().unwrap().id;
    // Only the wall's component, so far.
    let users = w.material_users("drywall");
    assert_eq!(
        users,
        crate::MaterialUsers {
            ground: false,
            layers: Vec::new(),
            made_of: vec![wall],
            plates: Vec::new(),
            model_parts: Vec::new(),
        }
    );
    assert!(!users.is_empty() && users.len() == 1);
    assert!(w.material_users("sheet_steel").is_empty());
    assert!(w.material_users("mud_brick").is_empty());
    // The ground.
    w.terrain = Some(Terrain {
        material: Some("sheet_steel".into()),
        ..Terrain::default()
    });
    w.validate().unwrap();
    let users = w.material_users("sheet_steel");
    assert!(users.ground && users.made_of.is_empty());
    assert_eq!(users.len(), 1);
    // A plate over two zones counts its character once, with both zones; a plate of another
    // material does not.
    let mut scout = EntityDraft {
        name: "Scout".into(),
        components: vec![Component::Character(crate::Character::default())],
        ..EntityDraft::default()
    };
    scout.components.push(Component::Plates(crate::Plates {
        plates: vec![
            crate::Plate {
                zone: "thorax".into(),
                material: "drywall".into(),
                thickness_m: 0.02,
                ..crate::Plate::default()
            },
            crate::Plate {
                zone: "abdomen".into(),
                material: "drywall".into(),
                thickness_m: 0.02,
                ..crate::Plate::default()
            },
            crate::Plate {
                zone: "head".into(),
                material: "sheet_steel".into(),
                thickness_m: 0.02,
                ..crate::Plate::default()
            },
        ],
    }));
    let scout = w.add_entity(scout).unwrap();
    w.validate().unwrap();
    let users = w.material_users("drywall");
    assert_eq!(users.made_of, vec![wall]);
    assert_eq!(
        users.plates,
        vec![(scout, vec!["thorax".to_string(), "abdomen".to_string()])]
    );
    assert_eq!(users.len(), 2);
    assert_eq!(
        w.material_users("sheet_steel").plates,
        vec![(scout, vec!["head".to_string()])]
    );
    // A model's collider part that names it, only for a model that collides as its own
    // geometry with the parts handed over; the bounding box collider names nothing.
    let house = w
        .add_entity(EntityDraft {
            name: "House".into(),
            components: vec![Component::Model(house())],
            ..EntityDraft::default()
        })
        .unwrap();
    assert!(w.material_users("mud_brick").model_parts.is_empty());
    w.set_model_parts(
        BTreeMap::from([("models/house.glb".to_string(), parts())]),
        BTreeMap::from([(
            "models/house.glb".to_string(),
            vec![Some("mud_brick".into()), Some("sheet_steel".into())],
        )]),
    );
    let users = w.material_users("mud_brick");
    assert_eq!(
        users.model_parts,
        vec![(house, "models/house.glb".to_string())]
    );
    let users = w.material_users("sheet_steel");
    assert!(users.ground, "{users:?}");
    assert_eq!(users.plates, vec![(scout, vec!["head".to_string()])]);
    assert_eq!(
        users.model_parts,
        vec![(house, "models/house.glb".to_string())]
    );
    assert_eq!(users.len(), 3, "{users:?}");
    assert!(users.made_of.is_empty());
    // The character, in id order after the house, is not confused with the model.
    assert!(w.material_users("drywall").model_parts.is_empty());
    // A part's material beyond the parts the host gave is not a surface.
    w.set_model_parts(
        BTreeMap::from([("models/house.glb".to_string(), parts())]),
        BTreeMap::from([(
            "models/house.glb".to_string(),
            vec![None, None, Some("mud_brick".into())],
        )]),
    );
    assert!(w.material_users("mud_brick").is_empty());
}

#[test]
fn a_launcher_says_its_rounds_front_and_penetrator_only_when_set() {
    let l: Launcher = serde_json::from_str(r#"{}"#).unwrap();
    assert_eq!(l, Launcher::default());
    assert_eq!((l.diameter_mm, l.penetrator), (None, 1.0));
    let text = serde_json::to_string(&l).unwrap();
    assert!(
        !text.contains("diameter_mm") && !text.contains("penetrator"),
        "{text}"
    );
    let l: Launcher = serde_json::from_str(r#"{"diameter_mm": 5.7, "penetrator": 0.6}"#).unwrap();
    assert_eq!((l.diameter_mm, Some(l.penetrator)), (Some(5.7), Some(0.6)));
    assert_eq!(
        serde_json::to_string(&l).unwrap(),
        r#"{"muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0,"dispersion_mrad":0.5,"rate_s":0.1,"magazine":10,"reload_s":2.5,"damage_per_joule":0.05,"muzzle_height_m":1.5,"max_flight_s":10.0,"sound_range_m":500.0,"diameter_mm":5.7,"penetrator":0.6}"#
    );
    // A penetrator of exactly 1 is the default and is not written.
    let l: Launcher = serde_json::from_str(r#"{"penetrator": 1.0}"#).unwrap();
    assert!(!serde_json::to_string(&l).unwrap().contains("penetrator"));
    for (json, field) in [
        (r#"{"diameter_mm": 0}"#, "launcher.diameter_mm"),
        (r#"{"diameter_mm": -1}"#, "launcher.diameter_mm"),
        (r#"{"penetrator": -0.1}"#, "launcher.penetrator"),
    ] {
        let l: Launcher = serde_json::from_str(json).unwrap();
        let e = l
            .validate(crate::error::Ctx::WORLD)
            .unwrap_err()
            .to_string();
        assert!(e.contains(field), "{e}");
    }
    assert!(serde_json::from_str::<Launcher>(r#"{"diametre_mm": 5}"#).is_err());
}

fn house() -> Model {
    let mut m = Model::of("models/house.glb");
    m.collider = ModelCollider::Mesh;
    m
}

fn parts() -> Vec<ModelBox> {
    vec![
        ModelBox {
            center: [0.0, 1.0, 0.0],
            half: [0.1, 1.0, 2.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        },
        ModelBox {
            center: [1.0, 1.0, 0.0],
            half: [0.1, 1.0, 2.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        },
    ]
}

#[test]
fn the_parts_carry_what_they_are_made_of() {
    let mut w = World::new("parts", 1);
    w.add_entity(EntityDraft {
        name: "House".into(),
        components: vec![Component::Model(house())],
        ..EntityDraft::default()
    })
    .unwrap();
    // Only parts: every box is made of nothing the node named.
    w.set_model_parts(
        BTreeMap::from([("models/house.glb".to_string(), parts())]),
        BTreeMap::new(),
    );
    assert_eq!(w.model_part_materials("models/house.glb"), None);
    // Parts with their materials: kept with them, in their order.
    let materials = BTreeMap::from([(
        "models/house.glb".to_string(),
        vec![Some("mud_brick".into()), None, Some("one too many".into())],
    )]);
    w.set_model_parts(
        BTreeMap::from([("models/house.glb".to_string(), parts())]),
        materials.clone(),
    );
    assert_eq!(
        w.model_part_materials("models/house.glb"),
        Some(&[Some("mud_brick".to_string()), None][..])
    );
    assert_eq!(w.all_model_part_materials().len(), 1);
    let mut given: Vec<(ModelBox, Option<String>)> = Vec::new();
    let count = w.model_boxes_with_materials(w.entities().next().unwrap(), &mut |b, m| {
        given.push((b, m.map(str::to_owned)));
    });
    assert_eq!(count, 2);
    // Each box with what its part is made of: the first names a material, the second none.
    let made: Vec<Option<&str>> = given.iter().map(|(_, m)| m.as_deref()).collect();
    assert_eq!(made, vec![Some("mud_brick"), None]);
    // The same boxes as without the materials.
    let mut plain = Vec::new();
    w.model_boxes(w.entities().next().unwrap(), &mut |b| plain.push(b));
    assert_eq!(plain, given.iter().map(|(b, _)| *b).collect::<Vec<_>>());
    // A list that names no material is not kept; a list for an asset without parts is dropped.
    w.set_model_parts(
        BTreeMap::from([("models/house.glb".to_string(), parts())]),
        BTreeMap::from([
            ("models/house.glb".to_string(), vec![None, None]),
            ("models/other.glb".to_string(), vec![Some("wood".into())]),
        ]),
    );
    assert_eq!(w.all_model_part_materials().len(), 0);
    // The bounding box collider hands one box made of nothing the node named.
    let mut w = World::new("box", 1);
    let mut m = Model::of("models/crate.glb");
    m.collider = ModelCollider::Box;
    w.add_entity(EntityDraft {
        name: "Crate".into(),
        components: vec![Component::Model(m)],
        ..EntityDraft::default()
    })
    .unwrap();
    w.set_model_bounds(BTreeMap::from([(
        "models/crate.glb".to_string(),
        crate::ModelBounds {
            min: [-0.5, 0.0, -0.5],
            max: [0.5, 1.0, 0.5],
        },
    )]));
    let mut seen = Vec::new();
    assert_eq!(
        w.model_boxes_with_materials(w.entities().next().unwrap(), &mut |_, m| seen.push(m)),
        1
    );
    assert_eq!(seen, vec![None]);
}

fn ceramic() -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa: 5000.0,
        hard: true,
        ricochet_deg: 25.0,
        deflect_mrad_per_m: 60.0,
        density_kg_m3: None,
        wear: Some(crate::Wear {
            radius_m: 0.025,
            loss_m_per_j: 1e-5,
            fails_after_j: Some(6000.0),
        }),
    }
}

#[test]
fn a_material_without_wear_writes_what_it_did_and_one_with_wear_round_trips() {
    // A material that does not wear writes the text it always did.
    assert!(!wall_world().to_json().unwrap().contains("wear"));
    assert!(!EXAMPLE_PRETTY.contains("wear"));
    let m: Material = serde_json::from_str(
        r#"{"resistance_mpa": 5000.0, "hard": true, "ricochet_deg": 25.0, "deflect_mrad_per_m": 60.0, "wear": {"radius_m": 0.025, "loss_m_per_j": 0.00001, "fails_after_j": 6000.0}}"#,
    )
    .unwrap();
    assert_eq!(m, ceramic());
    // `fails_after_j` left out: not written, and the plate never fails as a whole.
    let keeps: Material = serde_json::from_str(
        r#"{"resistance_mpa": 5000.0, "wear": {"radius_m": 0.025, "loss_m_per_j": 0.00001}}"#,
    )
    .unwrap();
    assert_eq!(keeps.wear.as_ref().unwrap().fails_after_j, None);
    assert_eq!(
        serde_json::to_string(&keeps.wear).unwrap(),
        r#"{"radius_m":0.025,"loss_m_per_j":0.00001}"#
    );
    // Both numbers a wear needs, and nothing else.
    assert!(
        serde_json::from_str::<Material>(
            r#"{"resistance_mpa": 5000.0, "wear": {"radius_m": 0.025}}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<Material>(
            r#"{"resistance_mpa": 5000.0, "wear": {"radius_m": 0.025, "loss_m_per_j": 1e-5, "spall": true}}"#
        )
        .is_err()
    );
    // Through the world's table.
    let mut w = wall_world();
    w.materials.insert("ceramic".into(), ceramic());
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains(
            "\"wear\": {\n        \"radius_m\": 0.025,\n        \"loss_m_per_j\": 0.00001,\n        \"fails_after_j\": 6000.0\n      }"
        ),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.material("ceramic"), Some(&ceramic()));
    assert_eq!(back.material("drywall").unwrap().wear, None);
}

#[test]
fn bad_wear_names_the_field() {
    let wear = |radius_m: f64, loss_m_per_j: f64, fails_after_j: Option<f64>| crate::Wear {
        radius_m,
        loss_m_per_j,
        fails_after_j,
    };
    let msg = |wear: crate::Wear| {
        let mut w = wall_world();
        let mut c = ceramic();
        c.wear = Some(wear);
        w.materials.insert("ceramic".into(), c);
        invalid(&w)
    };
    for (radius_m, why) in [(0.0, "above 0"), (0.51, "at most 0.5")] {
        let m = msg(wear(radius_m, 1e-5, None));
        assert!(
            m.contains("materials.ceramic.wear.radius_m") && m.contains(why),
            "{m}"
        );
    }
    for (loss, why) in [
        (0.0, "above 0"),
        (-1e-5, "above 0"),
        (0.01, "at most 0.001"),
    ] {
        let m = msg(wear(0.025, loss, None));
        assert!(
            m.contains("materials.ceramic.wear.loss_m_per_j") && m.contains(why),
            "{m}"
        );
    }
    for (fails, why) in [(Some(0.0), "above 0"), (Some(2e9), "at most 1000000000")] {
        let m = msg(wear(0.025, 1e-5, fails));
        assert!(
            m.contains("materials.ceramic.wear.fails_after_j") && m.contains(why),
            "{m}"
        );
    }
    // A number that is not finite (a world built in code) is refused too.
    let m = msg(wear(f64::NAN, 1e-5, None));
    assert!(m.contains("materials.ceramic.wear.radius_m"), "{m}");
    // A file's problems are said where serde sees them.
    let e = World::from_json(
        r#"{"gamecraft": 1, "materials": {"sand": {"resistance_mpa": 100, "wear": {"radius_m": -1, "loss_m_per_j": 1e-5}}}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("materials.sand.wear.radius_m"), "{e}");
}

/// A steel plate that spalls: eight fragments of half a gram at 150 m/s in a cone of 20
/// degrees, each going 5 cm through tissue.
fn spalling_steel() -> Material {
    let mut m = steel();
    m.spall = Some(crate::Spall {
        fragments: 8,
        mass_kg: 0.0005,
        speed_mps: 150.0,
        cone_deg: 20.0,
        depth_m: 0.05,
    });
    m
}

#[test]
fn a_material_without_spall_writes_what_it_did_and_one_with_spall_round_trips() {
    // A material that does not spall writes the text it always did: no key.
    assert!(!wall_world().to_json().unwrap().contains("spall"));
    assert!(!EXAMPLE_PRETTY.contains("spall"));
    assert_eq!(
        serde_json::from_str::<Material>(r#"{"resistance_mpa": 100}"#)
            .unwrap()
            .spall,
        None
    );
    let m: Material = serde_json::from_str(
        r#"{"resistance_mpa": 5400.0, "hard": true, "ricochet_deg": 20.0, "deflect_mrad_per_m": 100.0, "density_kg_m3": 7850.0, "spall": {"fragments": 8, "mass_kg": 0.0005, "speed_mps": 150.0, "cone_deg": 20.0, "depth_m": 0.05}}"#,
    )
    .unwrap();
    assert_eq!(m, spalling_steel());
    // The block is written after `wear`, each field of it, and only when it is there.
    let mut w = wall_world();
    w.materials
        .insert("spalling_steel".into(), spalling_steel());
    let mut both = ceramic();
    both.spall = Some(crate::Spall {
        fragments: 1,
        mass_kg: 0.001,
        speed_mps: 100.0,
        cone_deg: 90.0,
        depth_m: 0.01,
    });
    w.materials.insert("ceramic".into(), both);
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains(
            "\"spall\": {\n        \"fragments\": 8,\n        \"mass_kg\": 0.0005,\n        \"speed_mps\": 150.0,\n        \"cone_deg\": 20.0,\n        \"depth_m\": 0.05\n      }"
        ),
        "{text}"
    );
    let after_wear = text.find("\"wear\"").unwrap() < text.find("\"spall\"").unwrap();
    assert!(after_wear, "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.material("spalling_steel"), Some(&spalling_steel()));
    assert_eq!(back.material("drywall").unwrap().spall, None);
    // A world built in code compares and reads the same.
    assert_eq!(
        serde_json::to_string(&spalling_steel().spall).unwrap(),
        r#"{"fragments":8,"mass_kg":0.0005,"speed_mps":150.0,"cone_deg":20.0,"depth_m":0.05}"#
    );
}

#[test]
fn bad_spall_names_the_field() {
    let good = spalling_steel().spall.unwrap();
    let msg = |spall: crate::Spall| {
        let mut w = wall_world();
        let mut m = spalling_steel();
        m.spall = Some(spall);
        w.materials.insert("spalling_steel".into(), m);
        invalid(&w)
    };
    for (fragments, why) in [(0, "from 1 to 16"), (17, "from 1 to 16")] {
        let m = msg(crate::Spall {
            fragments,
            ..good.clone()
        });
        assert!(
            m.contains("materials.spalling_steel.spall.fragments") && m.contains(why),
            "{m}"
        );
    }
    for (mass_kg, why) in [(0.0, "above 0"), (2.0, "at most 1")] {
        let m = msg(crate::Spall {
            mass_kg,
            ..good.clone()
        });
        assert!(
            m.contains("materials.spalling_steel.spall.mass_kg") && m.contains(why),
            "{m}"
        );
    }
    for (speed_mps, why) in [(0.0, "above 0"), (3000.0, "at most 2000")] {
        let m = msg(crate::Spall {
            speed_mps,
            ..good.clone()
        });
        assert!(
            m.contains("materials.spalling_steel.spall.speed_mps") && m.contains(why),
            "{m}"
        );
    }
    for (cone_deg, why) in [(0.0, "above 0"), (91.0, "at most 90")] {
        let m = msg(crate::Spall {
            cone_deg,
            ..good.clone()
        });
        assert!(
            m.contains("materials.spalling_steel.spall.cone_deg") && m.contains(why),
            "{m}"
        );
    }
    for (depth_m, why) in [(0.0, "above 0"), (6.0, "at most 5")] {
        let m = msg(crate::Spall {
            depth_m,
            ..good.clone()
        });
        assert!(
            m.contains("materials.spalling_steel.spall.depth_m") && m.contains(why),
            "{m}"
        );
    }
    // A number that is not finite (a world built in code) is refused too.
    let m = msg(crate::Spall {
        mass_kg: f64::NAN,
        ..good.clone()
    });
    assert!(m.contains("materials.spalling_steel.spall.mass_kg"), "{m}");
    let m = msg(crate::Spall {
        cone_deg: f64::NAN,
        ..good.clone()
    });
    assert!(m.contains("materials.spalling_steel.spall.cone_deg"), "{m}");
    // A file's problems are said where serde sees them, and the block takes no other field.
    let e = World::from_json(
        r#"{"gamecraft": 1, "materials": {"sand": {"resistance_mpa": 100, "spall": {"fragments": 0, "mass_kg": 0.001, "speed_mps": 100.0, "cone_deg": 20.0, "depth_m": 0.05}}}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("materials.sand.spall.fragments"), "{e}");
    assert!(
        serde_json::from_str::<Material>(
            r#"{"resistance_mpa": 100, "spall": {"fragments": 2, "mass_kg": 0.001, "speed_mps": 100.0, "cone_deg": 20.0, "depth_m": 0.05, "count": 2}}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<Material>(
            r#"{"resistance_mpa": 100, "spall": {"fragments": 2, "mass_kg": 0.001, "speed_mps": 100.0, "cone_deg": 20.0}}"#
        )
        .is_err()
    );
}

/// A model asset whose one collision part is said to be made of `material`.
fn with_model(w: &mut World, asset: &str, material: &str) -> crate::EntityId {
    let model = format!(r#"{{"type": "model", "asset": "{asset}", "collider": "mesh"}}"#);
    let id = w
        .add_entity(EntityDraft {
            name: "Tent".into(),
            components: vec![serde_json::from_str(&model).unwrap()],
            ..EntityDraft::default()
        })
        .unwrap();
    let part = crate::ModelBox {
        center: [0.0, 1.0, 0.0],
        half: [1.0, 1.0, 0.1],
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    };
    w.set_model_parts(
        std::collections::BTreeMap::from([(asset.to_owned(), vec![part])]),
        std::collections::BTreeMap::from([(asset.to_owned(), vec![Some(material.to_owned())])]),
    );
    id
}

fn of_packs(name: &str, material: Material) -> std::collections::BTreeMap<String, Material> {
    std::collections::BTreeMap::from([(name.to_owned(), material)])
}

#[test]
fn a_pack_s_material_is_known_and_the_world_s_own_stands_over_it() {
    let mut w = wall_world();
    let before = w.to_json().unwrap();
    let mut given = of_packs("canvas", drywall());
    given.insert("drywall".into(), steel());
    given.insert("not a name".into(), steel());
    w.set_material_catalog(given.clone());
    assert_eq!(w.material("canvas"), Some(&drywall()));
    assert_eq!(w.material("drywall"), Some(&drywall()), "the world's own");
    assert_eq!(
        w.material_names().collect::<Vec<_>>(),
        ["canvas", "drywall", "sheet_steel"],
        "one that is not valid is left out"
    );
    // Not of the document: the text is the same.
    assert_eq!(w.to_json().unwrap(), before);
    // Every surface may name it, and the file keeps the name only: without the pack it is
    // refused, naming it, and with the pack it reads.
    w.terrain = Some(Terrain {
        material: Some("canvas".into()),
        ..Terrain::default()
    });
    let text = w.to_json().unwrap();
    let alone = World::from_json(&text).unwrap_err().to_string();
    assert!(
        alone.contains("terrain.material") && alone.contains("canvas"),
        "{alone}"
    );
    let packs = crate::FromPacks {
        materials: Some(&given),
        ..crate::FromPacks::default()
    };
    let read = World::from_json_with(&text, packs).unwrap();
    assert_eq!(read.material("canvas"), Some(&drywall()));
    // Taken away, everything that names it is looked at again.
    let mut without = w.clone();
    without.set_material_catalog(Default::default());
    assert!(without.changes_since(&w).is_none());
    assert!(without.validate_change(&w).is_err());
}

#[test]
fn a_part_made_of_what_nothing_gives_is_said_with_the_nearest_name() {
    let mut w = wall_world();
    let tent = with_model(&mut w, "models/tent.glb", "sheet_stel");
    let said = w.unknown_materials(w.entities());
    let [unknown] = &said[..] else {
        panic!("{said:?}")
    };
    assert_eq!(
        (unknown.entity, unknown.entities, unknown.nearest.as_deref()),
        (tent, 1, Some("sheet_steel"))
    );
    let text = unknown.to_string();
    for part in [
        "Tent",
        "models/tent.glb",
        "\"sheet_stel\"",
        "every round",
        "\"sheet_steel\"",
    ] {
        assert!(text.contains(part), "{text}");
    }
    // A pack that gives the name leaves nothing to say.
    w.set_material_catalog(of_packs("sheet_stel", steel()));
    assert!(w.unknown_materials(w.entities()).is_empty());
    // What something breaks into is said too; its world stays valid, as it was.
    w.set_material_catalog(Default::default());
    w.remove_entity(tent).unwrap();
    let wall = w.entities().next().unwrap().id;
    let breakable = crate::Breakable {
        material: Some("chalk".into()),
        ..crate::Breakable::default()
    };
    w.entity_mut(wall)
        .unwrap()
        .set_component(Component::Breakable(breakable));
    w.validate().unwrap();
    let text = w.unknown_materials(w.entities())[0].to_string();
    assert!(
        text.contains("chalk") && text.contains("breakable"),
        "{text}"
    );
}
