//! Effects: the presets resolve and are within their ranges, the checks name every field, the
//! file format writes only what is set, an emitter as one component of its entity, a
//! material's effect, and a world whose text does not change without one.

use crate::limits::{EFFECT_BURST_MAX, EFFECT_LIFETIME_MAX_S, EFFECT_RATE_MAX_PER_S};
use crate::{
    Blend, Component, Effect, Emitter, EmitterShape, EntityDraft, Material, ParticleSprite, World,
};
use serde_json::json;

fn with(effect: Effect) -> Result<World, crate::WorldError> {
    let mut world = World::new("w", 1);
    world.add_entity(EntityDraft {
        name: "Fire".into(),
        components: vec![Component::Effect(effect)],
        ..EntityDraft::default()
    })?;
    Ok(world)
}

/// The error of a world with `effect`; it names `field` and says `part`.
fn refused(effect: Effect, field: &str, part: &str) {
    let e = with(effect)
        .err()
        .unwrap_or_else(|| panic!("{field} was accepted"))
        .to_string();
    assert!(e.starts_with("entity 1: "), "names the entity: {e}");
    assert!(e.contains(&format!(": {field} is")), "{field}: {e}");
    assert!(e.contains(part), "{field}: {e}");
}

/// `preset` with every other field set to the limits' ends.
fn everything() -> Effect {
    Effect {
        offset_m: [0.0, 0.5, 0.0],
        shape: Some(EmitterShape::Cone),
        radius_m: Some(0.3),
        box_m: Some([1.0, 0.2, 1.0]),
        angle_deg: Some(50.0),
        direction: Some([0.0, 2.0, 0.0]),
        per_s: Some(EFFECT_RATE_MAX_PER_S),
        duration_s: Some(30.0),
        lifetime_s: Some([0.05, EFFECT_LIFETIME_MAX_S]),
        speed_mps: Some([1.5, 4.5]),
        spread_deg: Some(60.0),
        gravity: Some(-0.12),
        drag: Some(2.2),
        wind: Some(1.0),
        size_m: Some([0.12, 0.7]),
        color: Some(vec![[0.6, 0.5, 0.36, 0.55], [1.0, 1.0, 1.0, 0.0]]),
        spin_degps: Some(45.0),
        blend: Some(Blend::Additive),
        sprite: Some(ParticleSprite::Dot),
        lit: Some(false),
        seed: Some(7),
        ..Effect::default()
    }
}

#[test]
fn the_presets_are_within_their_ranges_and_resolve() {
    assert_eq!(crate::preset_names(), ["smoke", "dust", "sparks", "splash"]);
    for name in crate::preset_names() {
        let emitter = crate::preset(name).unwrap();
        assert_eq!(
            Effect::new(name).resolve().unwrap(),
            Some(emitter.clone()),
            "{name}: a preset with nothing over it is itself"
        );
        assert!(emitter.lifetime_max() >= emitter.lifetime_s[0]);
        assert!(emitter.lifetime_max() <= EFFECT_LIFETIME_MAX_S);
        assert!(!emitter.color.is_empty());
        assert!(
            with(Effect::new(name).with(&Effect {
                per_s: Some(6.0),
                ..Effect::default()
            }))
            .is_ok(),
            "{name}: a standing emitter of a preset at a rate is whole"
        );
    }
    assert!(
        with(Effect::new("smoke")).is_ok(),
        "smoke is a rate: whole alone"
    );
    assert!(crate::preset("fire").is_none());
    assert!(
        crate::preset(crate::limits::EFFECT_NONE).is_none(),
        "none is no emitter"
    );
    // Every field at the limits' ends is accepted, and each one lands on the emitter.
    let all = everything();
    assert!(with(all.clone()).is_ok());
    let e = all.resolve().unwrap().unwrap();
    assert_eq!(e.shape, EmitterShape::Cone);
    assert_eq!(e.radius_m, 0.3);
    assert_eq!(e.box_m, [1.0, 0.2, 1.0]);
    assert_eq!(e.angle_deg, 50.0);
    assert_eq!(e.direction, [0.0, 1.0, 0.0], "normalised");
    assert_eq!(
        e.emission,
        crate::Emission::Rate {
            per_s: EFFECT_RATE_MAX_PER_S
        }
    );
    assert_eq!(e.duration_s, Some(30.0));
    assert_eq!(e.lifetime_s, [0.05, EFFECT_LIFETIME_MAX_S]);
    assert_eq!(e.speed_mps, [1.5, 4.5]);
    assert_eq!(e.spread_deg, 60.0);
    assert_eq!(e.gravity, -0.12);
    assert_eq!(e.drag, 2.2);
    assert_eq!(e.wind, 1.0);
    assert_eq!(e.size_m, [0.12, 0.7]);
    assert_eq!(e.color.len(), 2);
    assert_eq!(e.spin_degps, 45.0);
    assert_eq!(e.blend, Blend::Additive);
    assert_eq!(e.sprite, ParticleSprite::Dot);
    assert!(!e.lit);
    assert_eq!(e.seed, 7);
    // What a field says over the preset; what is left out stays the preset's.
    let some = Effect::new("dust").with(&Effect {
        count: Some(40),
        size_m: Some([0.1, 0.4]),
        ..Effect::default()
    });
    let e = some.resolve().unwrap().unwrap();
    assert_eq!(e.emission, crate::Emission::Burst { count: 40 });
    assert_eq!(e.size_m, [0.1, 0.4]);
    assert_eq!(e.color, crate::preset("dust").unwrap().color);
    // A burst whatever the preset's emission: the dust of a wheel is a rate.
    let rate = Effect::new("dust").with(&Effect {
        per_s: Some(14.0),
        ..Effect::default()
    });
    assert_eq!(
        rate.resolve().unwrap().unwrap().emission,
        crate::Emission::Rate { per_s: 14.0 }
    );
}

#[test]
fn every_field_of_an_effect_is_checked_and_named() {
    assert!(with(Effect::default()).is_ok());
    refused(Effect::new("fire"), "effect.preset", "smoke");
    refused(Effect::new("dust"), "effect.per_s", "give `per_s`");
    refused(Effect::new("sparks"), "effect.per_s", "is a burst");
    assert!(
        with(Effect::new("dust").with(&Effect {
            per_s: Some(12.0),
            ..Effect::default()
        }))
        .is_ok()
    );
    refused(
        Effect {
            count: Some(5),
            ..Effect::default()
        },
        "effect.count",
        "at a rate",
    );
    refused(
        Effect::new(crate::limits::EFFECT_NONE),
        "effect.preset",
        "take the component off",
    );
    refused(
        Effect {
            count: Some(0),
            ..Effect::default()
        },
        "effect.count",
        "from 1 to",
    );
    refused(
        Effect {
            count: Some(EFFECT_BURST_MAX + 1),
            ..Effect::default()
        },
        "effect.count",
        &format!("from 1 to {EFFECT_BURST_MAX}"),
    );
    refused(
        Effect {
            per_s: Some(0.0),
            ..Effect::default()
        },
        "effect.per_s",
        "above 0",
    );
    refused(
        Effect {
            per_s: Some(EFFECT_RATE_MAX_PER_S * 2.0),
            ..Effect::default()
        },
        "effect.per_s",
        &EFFECT_RATE_MAX_PER_S.to_string(),
    );
    refused(
        Effect {
            count: Some(5),
            per_s: Some(5.0),
            ..Effect::default()
        },
        "effect.per_s",
        "not both",
    );
    refused(
        Effect {
            duration_s: Some(0.0),
            ..Effect::default()
        },
        "effect.duration_s",
        "seconds",
    );
    refused(
        Effect {
            lifetime_s: Some([0.0, 1.0]),
            ..Effect::default()
        },
        "effect.lifetime_s[0]",
        "from",
    );
    refused(
        Effect {
            lifetime_s: Some([2.0, 1.0]),
            ..Effect::default()
        },
        "effect.lifetime_s",
        "from at most to",
    );
    refused(
        Effect {
            speed_mps: Some([5.0, 1.0]),
            ..Effect::default()
        },
        "effect.speed_mps",
        "from at most to",
    );
    refused(
        Effect {
            size_m: Some([0.0, 0.3]),
            ..Effect::default()
        },
        "effect.size_m[0]",
        "metres",
    );
    assert!(
        with(Effect {
            size_m: Some([0.5, 0.1]),
            ..Effect::default()
        })
        .is_ok(),
        "a particle may shrink"
    );
    refused(
        Effect {
            radius_m: Some(f64::NAN),
            ..Effect::default()
        },
        "effect.radius_m",
        "finite",
    );
    refused(
        Effect {
            box_m: Some([1.0, -1.0, 1.0]),
            ..Effect::default()
        },
        "effect.box_m[1]",
        "from 0 to",
    );
    refused(
        Effect {
            angle_deg: Some(91.0),
            ..Effect::default()
        },
        "effect.angle_deg",
        "90",
    );
    refused(
        Effect {
            spread_deg: Some(181.0),
            ..Effect::default()
        },
        "effect.spread_deg",
        "180",
    );
    refused(
        Effect {
            direction: Some([0.0, 0.0, 0.0]),
            ..Effect::default()
        },
        "effect.direction",
        "longer than",
    );
    refused(
        Effect {
            gravity: Some(11.0),
            ..Effect::default()
        },
        "effect.gravity",
        "-10 to 10",
    );
    refused(
        Effect {
            drag: Some(-1.0),
            ..Effect::default()
        },
        "effect.drag",
        "from 0 to",
    );
    refused(
        Effect {
            wind: Some(1.5),
            ..Effect::default()
        },
        "effect.wind",
        "from 0 to 1",
    );
    refused(
        Effect {
            color: Some(vec![]),
            ..Effect::default()
        },
        "effect.color",
        "1 to",
    );
    refused(
        Effect {
            color: Some(vec![[0.5; 4]; 17]),
            ..Effect::default()
        },
        "effect.color",
        "keys",
    );
    refused(
        Effect {
            color: Some(vec![[0.5, 0.5, 0.5, 2.0]]),
            ..Effect::default()
        },
        "effect.color[0][3]",
        "from 0 to 1",
    );
    refused(
        Effect {
            spin_degps: Some(-1.0),
            ..Effect::default()
        },
        "effect.spin_degps",
        "from 0 to",
    );
    refused(
        Effect {
            offset_m: [f64::INFINITY, 0.0, 0.0],
            ..Effect::default()
        },
        "effect.offset_m[0]",
        "finite",
    );
    // A type that is not the field's is refused by the reader, naming nothing of value.
    assert!(serde_json::from_str::<Component>(r#"{"type":"effect","count":"many"}"#).is_err());
    assert!(serde_json::from_str::<Component>(r#"{"type":"effect","smoke":true}"#).is_err());
    assert!(Component::KINDS.contains(&"effect"));
    assert_eq!(Component::Effect(everything()).kind(), "effect");
}

#[test]
fn only_what_is_set_is_written_and_it_reads_back() {
    let bare = serde_json::to_string(&Component::Effect(Effect::default())).unwrap();
    assert_eq!(bare, r#"{"type":"effect"}"#);
    let some = Effect::new("sparks").with(&Effect {
        count: Some(24),
        speed_mps: Some([2.0, 6.0]),
        size_m: Some([0.03, 0.01]),
        seed: Some(0),
        ..Effect::default()
    });
    let text = serde_json::to_string(&Component::Effect(some.clone())).unwrap();
    assert_eq!(
        text,
        r#"{"type":"effect","preset":"sparks","count":24,"speed_mps":[2.0,6.0],"size_m":[0.03,0.01],"seed":0}"#
    );
    assert_eq!(
        serde_json::from_str::<Component>(&text).unwrap(),
        Component::Effect(some)
    );
    let all = everything();
    let text = serde_json::to_string(&Component::Effect(all.clone())).unwrap();
    assert_eq!(
        serde_json::from_str::<Component>(&text).unwrap(),
        Component::Effect(all)
    );
    // The emitter itself round-trips, as a host hands it on.
    let emitter = crate::preset("splash").unwrap();
    let text = serde_json::to_string(&emitter).unwrap();
    assert_eq!(serde_json::from_str::<Emitter>(&text).unwrap(), emitter);
}

#[test]
fn the_wind_the_particles_follow_blows_from_where_it_comes() {
    let mut env = crate::Environment {
        wind_speed_mps: 2.0,
        wind_direction_deg: 0.0,
        ..crate::Environment::default()
    };
    assert_eq!(
        env.wind_vector(),
        [0.0, 0.0, 2.0],
        "from the north: it blows south"
    );
    env.wind_direction_deg = 90.0;
    let w = env.wind_vector();
    assert!(
        (w[0] + 2.0).abs() < 1e-12 && w[2].abs() < 1e-12,
        "{w:?}: from the east, west"
    );
    env.wind_speed_mps = f64::NAN;
    assert_eq!(env.wind_vector(), [0.0; 3]);
}

#[test]
fn an_effect_is_one_component_of_its_entity() {
    let mut world = World::new("w", 3);
    let id = world
        .add_entity(EntityDraft {
            name: "Fire".into(),
            position: [1.0, 0.0, 2.0],
            components: vec![Component::Effect(Effect::new("smoke"))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = world.entity(id).unwrap();
    assert_eq!(e.effect(), Some(&Effect::new("smoke")));
    let text = world.to_json().unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        doc["entities"][0]["components"][0],
        json!({"type": "effect"})
    );
    let again = World::from_json(&text).unwrap();
    assert_eq!(again.entity(id).unwrap().effect(), e.effect());
    world.entity_mut(id).unwrap().effect_mut().unwrap().per_s = Some(4.0);
    assert_eq!(world.entity(id).unwrap().effect().unwrap().per_s, Some(4.0));
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Effect(Effect::default()));
    assert_eq!(world.entity(id).unwrap().components.len(), 1);
    assert!(
        world
            .entity_mut(id)
            .unwrap()
            .remove_component("effect")
            .is_some()
    );
    assert_eq!(world.entity(id).unwrap().effect(), None);
    let bare = World::from_json(&world.to_json().unwrap()).unwrap();
    assert!(!bare.to_json().unwrap().contains("effect"));
}

#[test]
fn a_material_may_say_what_it_raises() {
    let base = Material {
        effect: None,
        resistance_mpa: 5400.0,
        hard: true,
        ricochet_deg: 20.0,
        deflect_mrad_per_m: 100.0,
        density_kg_m3: None,
        wear: None,
    };
    let mut world = World::new("w", 3);
    world.materials.insert(
        "sheet_steel".into(),
        Material {
            effect: Some(Effect::new("sparks").with(&Effect {
                count: Some(60),
                ..Effect::default()
            })),
            ..base.clone()
        },
    );
    world.materials.insert(
        "dirt".into(),
        Material {
            effect: Some(Effect::new(crate::limits::EFFECT_NONE)),
            ..base.clone()
        },
    );
    assert!(world.validate().is_ok());
    let text = world.to_json().unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        doc["materials"]["sheet_steel"]["effect"],
        json!({"preset": "sparks", "count": 60})
    );
    assert_eq!(
        doc["materials"]["dirt"]["effect"],
        json!({"preset": "none"})
    );
    let again = World::from_json(&text).unwrap();
    assert_eq!(
        again.materials["sheet_steel"].effect,
        world.materials["sheet_steel"].effect
    );
    // A world without effects writes none.
    world.materials.clear();
    world.materials.insert("sheet_steel".into(), base);
    assert!(!world.to_json().unwrap().contains("effect"));
    // Refused by name, under the material.
    world.materials.get_mut("sheet_steel").unwrap().effect = Some(Effect::new("fire"));
    let e = world.validate().err().unwrap().to_string();
    assert!(e.contains("materials.sheet_steel.effect.preset"), "{e}");
    world.materials.get_mut("sheet_steel").unwrap().effect =
        Some(Effect::default().at([1.0, 0.0, 0.0]));
    let e = world.validate().err().unwrap().to_string();
    assert!(
        e.contains("materials.sheet_steel.effect.offset_m[0]"),
        "{e}"
    );
    assert!(e.contains("no place of its own"), "{e}");
    world.materials.get_mut("sheet_steel").unwrap().effect =
        Some(Effect::default().with(&Effect {
            count: Some(0),
            ..Effect::default()
        }));
    let e = world.validate().err().unwrap().to_string();
    assert!(e.contains("materials.sheet_steel.effect.count"), "{e}");
    // An `emitter` given to a command is checked the same way, under its own name.
    assert!(Effect::default().check("emitter").is_ok());
    let e = Effect::new("none")
        .check("emitter")
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("emitter.preset") && e.contains("not none"),
        "{e}"
    );
    assert!(
        Effect::default()
            .at([1.0, 0.0, 0.0])
            .check("emitter")
            .is_ok(),
        "a command's emitter may stand off its place"
    );
    let e = Effect::default()
        .at([f64::NAN, 0.0, 0.0])
        .check("emitter")
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("emitter.offset_m[0]"), "{e}");
}
