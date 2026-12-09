//! Effects: the presets resolve and are within their ranges, the checks name every field, the
//! file format writes only what is set, an emitter as one component of its entity, a
//! material's effect, and a world whose text does not change without one.

use crate::limits::{
    EFFECT_BURST_MAX, EFFECT_LIFETIME_MAX_S, EFFECT_PRESETS_MAX, EFFECT_RATE_MAX_PER_S,
};
use crate::{
    Blend, Component, Effect, EffectPreset, Emission, Emitter, EmitterShape, EntityDraft, EntityId,
    Material, ParticleSprite, World, preset,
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
    // A preset that is none of the engine's may be a pack's, which the entity alone cannot
    // know: the world refuses it where it knows the packs' too.
    let world = with(Effect::new("fire")).unwrap();
    let e = world.validate().err().unwrap().to_string();
    assert!(
        e.contains("effect.preset is \"fire\"") && e.contains("\"smoke\""),
        "{e}"
    );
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
        spall: None,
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

#[test]
fn a_pack_s_preset_is_named_as_the_engine_s_and_stands_in_for_one_by_id() {
    let over =
        |base: &str, fields: Effect| Effect::new(base).with(&fields).resolve().unwrap().unwrap();
    let campfire = EffectPreset::new(
        "campfire",
        "my-pack",
        over(
            "smoke",
            Effect {
                per_s: Some(30.0),
                size_m: Some([0.4, 1.6]),
                ..Effect::default()
            },
        ),
    );
    let embers = EffectPreset::new(
        "embers",
        "my-pack",
        over(
            "sparks",
            Effect {
                count: Some(20),
                ..Effect::default()
            },
        ),
    );
    let sparks = EffectPreset::new(
        "sparks",
        "my-mod",
        over(
            "sparks",
            Effect {
                count: Some(50),
                color: Some(vec![[1.0, 0.2, 0.1, 1.0]]),
                ..Effect::default()
            },
        ),
    );
    let mut world = World::new("w", 1);
    let text = world.to_json().unwrap();
    // A preset that is not valid (a burst of nothing, an id with a space in it) is left out.
    world.set_effect_presets(vec![
        EffectPreset::new(
            "nothing",
            "p",
            Emitter {
                emission: Emission::Burst { count: 0 },
                ..Emitter::default()
            },
        ),
        EffectPreset::new("with space", "p", preset("smoke").unwrap()),
        campfire,
        sparks,
        embers,
    ]);
    assert_eq!(
        world
            .pack_effect_presets()
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["campfire", "embers", "sparks"]
    );
    // The engine's four in their order, the pack's `sparks` in its place, then the pack's own.
    let listed: Vec<(String, String)> = world
        .effect_presets()
        .into_iter()
        .map(|p| (p.id.clone(), p.pack.clone()))
        .collect();
    assert_eq!(
        listed,
        [
            ("smoke".into(), "engine".into()),
            ("dust".into(), "engine".into()),
            ("sparks".into(), "my-mod".into()),
            ("splash".into(), "engine".into()),
            ("campfire".into(), "my-pack".into()),
            ("embers".into(), "my-pack".into()),
        ]
    );
    // The document's text does not change: the presets are the pack's, not the document's.
    assert_eq!(world.to_json().unwrap(), text);

    // A component names a pack's preset as it names the engine's, with fields over it.
    world
        .add_entity(EntityDraft {
            name: "Fire".into(),
            position: [1.0, 0.0, 0.0],
            components: vec![Component::Effect(Effect::new("campfire").with(&Effect {
                per_s: Some(12.0),
                ..Effect::default()
            }))],
            ..EntityDraft::default()
        })
        .unwrap();
    assert!(world.validate().is_ok(), "{:?}", world.validate());
    let emitter = world
        .resolve_effect(&Effect::new("campfire"))
        .unwrap()
        .unwrap();
    assert_eq!(emitter.emission, Emission::Rate { per_s: 30.0 });
    assert_eq!(emitter.size_m, [0.4, 1.6]);
    assert_eq!(emitter.drag, preset("smoke").unwrap().drag);
    // A pack's `sparks` is what "sparks" names from now on.
    let emitter = world
        .resolve_effect(&Effect::new("sparks"))
        .unwrap()
        .unwrap();
    assert_eq!(emitter.emission, Emission::Burst { count: 50 });
    assert_eq!(emitter.color, vec![[1.0, 0.2, 0.1, 1.0]]);
    // A field out of range over it is refused, under the name it was given.
    let e = world
        .check_effect(
            &Effect::new("campfire").with(&Effect {
                per_s: Some(0.0),
                ..Effect::default()
            }),
            "emitter",
        )
        .unwrap_err();
    assert!(e.to_string().contains("emitter.per_s is 0"), "{e}");
    assert!(
        world
            .check_effect(&Effect::new("campfire"), "emitter")
            .is_ok()
    );

    // A standing effect over a pack's preset that is a burst is a rate, or refused as the
    // engine's `dust` is: the world checks the rule where it knows the preset.
    world
        .add_entity(EntityDraft {
            name: "Bad".into(),
            components: vec![Component::Effect(Effect::new("embers"))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = world.validate().unwrap_err().to_string();
    assert!(
        e.contains("effect.per_s") && e.contains("\"embers\" is a burst of 20 particles"),
        "{e}"
    );
    // A name that is no preset is refused, naming the engine's and the packs'.
    world.remove_entity(EntityId(2));
    world
        .add_entity(EntityDraft {
            name: "Weird".into(),
            components: vec![Component::Effect(Effect::new("fire"))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = world.validate().unwrap_err().to_string();
    assert!(
        e.contains("effect.preset is \"fire\"")
            && e.contains("\"smoke\"")
            && e.contains("campfire")
            && e.contains("embers"),
        "{e}"
    );
    // A command's emitter: the same, by the world.
    let e = world
        .check_effect(&Effect::new("fire"), "emitter")
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("emitter.preset is \"fire\"") && e.contains("campfire"),
        "{e}"
    );
    let e = world
        .resolve_effect(&Effect::new("fire"))
        .unwrap_err()
        .to_string();
    assert!(e.contains("effect.preset is \"fire\""), "{e}");
    assert_eq!(world.resolve_effect(&Effect::new("none")).unwrap(), None);

    // A world no host handed presets to knows the engine's alone, and says so.
    let bare = World::new("bare", 1);
    assert_eq!(bare.effect_presets().len(), 4);
    assert!(bare.effect_preset("campfire").is_none());
    assert_eq!(
        bare.effect_preset("dust").map(|p| p.pack),
        Some("engine".into())
    );
    let e = bare
        .check_effect(&Effect::new("campfire"), "emitter")
        .unwrap_err()
        .to_string();
    assert!(e.contains("no pack gives another"), "{e}");
    // A name that is not even shaped like one is refused by the entity alone.
    refused(
        Effect::new("my preset"),
        "effect.preset",
        "it must name a preset",
    );
}

#[test]
fn an_emitter_is_in_range_or_is_not() {
    assert!(preset("smoke").unwrap().in_range());
    assert!(preset("dust").unwrap().in_range());
    assert!(preset("sparks").unwrap().in_range());
    assert!(preset("splash").unwrap().in_range());
    assert!(Emitter::default().in_range());
    let burst = |count| Emitter {
        emission: Emission::Burst { count },
        ..Emitter::default()
    };
    assert!(burst(1).in_range());
    assert!(!burst(0).in_range());
    assert!(!burst(EFFECT_BURST_MAX + 1).in_range());
    assert!(
        !Emitter {
            size_m: [f64::NAN, 0.3],
            ..Emitter::default()
        }
        .in_range()
    );
    assert!(
        !Emitter {
            lifetime_s: [2.0, 1.0],
            ..Emitter::default()
        }
        .in_range()
    );
    assert!(
        !Emitter {
            wind: 1.5,
            ..Emitter::default()
        }
        .in_range()
    );
    assert!(
        !Emitter {
            color: Vec::new(),
            ..Emitter::default()
        }
        .in_range()
    );
    assert!(EffectPreset::new("ok-1", "pack", Emitter::default()).is_valid());
    assert!(!EffectPreset::new("none", "pack", Emitter::default()).is_valid());
    assert!(!EffectPreset::new("", "pack", Emitter::default()).is_valid());
    assert!(!EffectPreset::new("a.b", "pack", Emitter::default()).is_valid());
    assert!(!EffectPreset::new("ok", "pack", burst(0)).is_valid());
    // Over the most a host may hand over, the first ones stand.
    let mut many = World::new("many", 1);
    many.set_effect_presets(
        (0..130)
            .map(|i| EffectPreset::new(&format!("p{i}"), "pack", Emitter::default()))
            .collect(),
    );
    assert_eq!(many.pack_effect_presets().len(), EFFECT_PRESETS_MAX);
    assert!(many.effect_preset("p127").is_some() && many.effect_preset("p128").is_none());
}
