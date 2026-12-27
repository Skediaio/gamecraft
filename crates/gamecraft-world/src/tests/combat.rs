//! Combat data: the components `launcher`, `health` and `behaviour`, the air of the
//! environment (`temperature_c`, `sea_level_m`) and the trigger events `hit`, `down`, `heard`.

use super::EXAMPLE_PRETTY;
use crate::{
    Ammo, Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityRef, Environment,
    Health, Launcher, MAX_GRAPH_ID_CHARS, OWN_BEHAVIOUR_GRAPH, Trigger, WalkStyle, WeaponSlot,
    When, World, round_at, validate_ammo_refs,
};

fn ammo(id: &str) -> Ammo {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": "a round", "calibre": "standard",
        "muzzle_velocity_mps": 800.0, "mass_kg": 0.01,
        "ballistic_coefficient": 200.0
    }))
    .unwrap()
}

#[test]
fn ammo_round_trip_and_validation() {
    let json = serde_json::json!({
        "id": "tracer", "name": "a tracer round", "calibre": "standard",
        "muzzle_velocity_mps": 800.0, "mass_kg": 0.01,
        "ballistic_coefficient": 200.0, "diameter_mm": 7.0,
        "penetrator": 0.8, "tissue_depth_m": 0.3, "sound_event": "shot",
        "tracer": {"color": [1.0, 0.2, 0.0], "ignite_m": 10.0, "burnout_m": 300.0},
        "tip_color": [1.0, 0.0, 0.0], "case": {"asset": "cases/round.glb"}
    });
    let round: Ammo = serde_json::from_value(json.clone()).unwrap();
    round.validate().unwrap();
    assert_eq!(serde_json::to_value(&round).unwrap(), json);
    assert_eq!(serde_json::from_value::<Ammo>(json.clone()).unwrap(), round);

    for (field, value) in [
        ("muzzle_velocity_mps", 0.0),
        ("mass_kg", -1.0),
        ("ballistic_coefficient", 0.0),
        ("diameter_mm", 0.0),
        ("penetrator", -1.0),
        ("tissue_depth_m", 0.0),
    ] {
        let mut bad = json.clone();
        bad[field] = value.into();
        let error = serde_json::from_value::<Ammo>(bad)
            .unwrap()
            .validate()
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!(r#"ammo "tracer".{field}"#)),
            "{error}"
        );
    }
    let mut bad = json.clone();
    bad["sound_event"] = "bad event".into();
    let error = serde_json::from_value::<Ammo>(bad)
        .unwrap()
        .validate()
        .unwrap_err()
        .to_string();
    assert!(error.contains(r#"ammo "tracer".sound_event"#), "{error}");
    let mut bad = json.clone();
    bad["fragmentation"] = serde_json::json!({
        "reliable_above_mps": 800.0, "none_below_mps": 900.0,
        "after_depth_m": 0.1, "fragments": 3, "point_share": 0.6,
        "spread_m": 0.04, "fragment_depth_m": 0.08
    });
    let error = serde_json::from_value::<Ammo>(bad)
        .unwrap()
        .validate()
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(r#"ammo "tracer".fragmentation.none_below_mps"#)
            && error.contains(r#"ammo "tracer".fragmentation.reliable_above_mps"#),
        "{error}"
    );
    for (path, value, field) in [
        ("ignite_m", -1.0, r#"ammo "tracer".tracer.ignite_m"#),
        ("burnout_m", 10.0, r#"ammo "tracer".tracer.burnout_m"#),
        ("length_m", 0.0, r#"ammo "tracer".tracer.length_m is 0"#),
        ("length_m", 201.0, "from 0.1 to 200 metres"),
        ("width_m", 2.0, r#"ammo "tracer".tracer.width_m is 2"#),
        ("width_m", -1.0, "from 0.001 to 1 metres"),
        (
            "min_width_px",
            1.0,
            r#"ammo "tracer".tracer.min_width_px is 1"#,
        ),
        ("min_width_px", 30.0, "from 2 to 24 pixels"),
        (
            "brightness_cd",
            0.0,
            r#"ammo "tracer".tracer.brightness_cd is 0"#,
        ),
        ("brightness_cd", 1e7, "from 0.1 to 1000000 candela"),
    ] {
        let mut bad = json.clone();
        bad["tracer"][path] = value.into();
        let error = serde_json::from_value::<Ammo>(bad)
            .unwrap()
            .validate()
            .unwrap_err()
            .to_string();
        assert!(error.contains(field), "{error}");
    }
    // The least width in pixels is written only when it is set, and read back as it was.
    let mut thick = json.clone();
    thick["tracer"]["min_width_px"] = 5.0.into();
    let round: Ammo = serde_json::from_value(thick.clone()).unwrap();
    assert_eq!(round.tracer.as_ref().unwrap().min_width_px, Some(5.0));
    round.validate().unwrap();
    assert_eq!(serde_json::to_value(&round).unwrap(), thick);
    for field in ["tracer", "tip_color"] {
        let mut bad = json.clone();
        if field == "tracer" {
            bad["tracer"]["color"][0] = 1.1.into();
        } else {
            bad["tip_color"][0] = (-0.1).into();
        }
        let error = serde_json::from_value::<Ammo>(bad)
            .unwrap()
            .validate()
            .unwrap_err()
            .to_string();
        assert!(error.contains(field), "{error}");
    }
    for field in ["tracer", "case"] {
        let mut bad = json.clone();
        bad[field]["unexpected"] = true.into();
        let error = serde_json::from_value::<Ammo>(bad).unwrap_err().to_string();
        assert!(error.contains("unexpected"), "{error}");
    }
    let mut bad = json;
    bad["unexpected"] = true.into();
    let error = serde_json::from_value::<Ammo>(bad).unwrap_err().to_string();
    assert!(error.contains("unexpected"), "{error}");
}

#[test]
fn ammo_case_round_trips_with_and_without_a_node() {
    let mut round = ammo("ball");
    for case in [
        serde_json::json!({"asset": "assets/cases/round.glb"}),
        serde_json::json!({"asset": "assets/cases/round.glb", "node": "case_mesh"}),
    ] {
        round.case = Some(serde_json::from_value(case.clone()).unwrap());
        round.validate().unwrap();
        let json = serde_json::to_value(&round).unwrap();
        assert_eq!(json["case"], case);
        assert_eq!(serde_json::from_value::<Ammo>(json).unwrap(), round);
    }
    for node in ["".to_string(), "x".repeat(65)] {
        round.case.as_mut().unwrap().node = Some(node);
        let error = round.validate().unwrap_err().to_string();
        assert!(error.contains(r#"ammo "ball".case.node"#), "{error}");
    }
    round.case.as_mut().unwrap().node = Some("x".repeat(64));
    round.validate().unwrap();
    for asset in ["../case.glb", "case.gltf", "/case.glb"] {
        round.case.as_mut().unwrap().asset = asset.into();
        let error = round.validate().unwrap_err().to_string();
        assert!(error.contains(r#"ammo "ball".case.asset"#), "{error}");
    }
    let error = serde_json::from_value::<crate::AmmoCase>(
        serde_json::json!({"asset": "case.glb", "unknown": true}),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("unknown"), "{error}");
}

#[test]
fn an_inert_round_needs_no_card_and_null_is_absent() {
    use crate::Fires;
    // A blank with no card at all, a dummy with `null` where a projectile has its card, and
    // every optional field `null`: all load, and are written back without them.
    let blank: Ammo = serde_json::from_value(serde_json::json!({
        "id": "blank", "name": "a blank", "calibre": "standard", "fires": "blank"
    }))
    .unwrap();
    blank.validate().unwrap();
    assert_eq!(blank.fires, Fires::Blank);
    assert_eq!(blank.muzzle_velocity_mps, None);
    assert_eq!(
        serde_json::to_value(&blank).unwrap(),
        serde_json::json!({"id": "blank", "name": "a blank", "calibre": "standard", "fires": "blank"})
    );
    let dummy: Ammo = serde_json::from_value(serde_json::json!({
        "id": "dummy", "name": "a dummy", "calibre": "standard", "fires": "none",
        "muzzle_velocity_mps": 0, "mass_kg": 0.0036, "ballistic_coefficient": null,
        "diameter_mm": 5.7, "penetrator": null, "tissue_depth_m": null,
        "fragmentation": null, "sound_event": null, "tracer": null, "tip_color": null,
        "case": null, "meta": null
    }))
    .unwrap();
    dummy.validate().unwrap();
    assert_eq!(dummy.fires, Fires::None);
    assert_eq!(dummy.muzzle_velocity_mps, Some(0.0));
    assert_eq!(dummy.mass_kg, Some(0.0036));
    assert_eq!(dummy.ballistic_coefficient, None);
    assert_eq!(dummy.penetrator, 1.0);
    assert!(dummy.tracer.is_none() && dummy.tip_color.is_none() && dummy.meta.is_none());
    assert_eq!(
        serde_json::to_value(&dummy).unwrap(),
        serde_json::json!({
            "id": "dummy", "name": "a dummy", "calibre": "standard", "fires": "none",
            "muzzle_velocity_mps": 0.0, "mass_kg": 0.0036, "diameter_mm": 5.7
        })
    );
    // A projectile round that names its `fires` writes it not; one that does not is one.
    let plain: Ammo = serde_json::from_value(serde_json::json!({
        "id": "ball", "name": "a round", "calibre": "standard", "fires": "projectile",
        "muzzle_velocity_mps": 800, "mass_kg": 0.01, "ballistic_coefficient": 200
    }))
    .unwrap();
    assert_eq!(plain.fires, Fires::Projectile);
    assert!(serde_json::to_value(&plain).unwrap().get("fires").is_none());
    // `null` for a projectile's optional numbers is absent too.
    let nulls: Ammo = serde_json::from_value(serde_json::json!({
        "id": "ball", "name": "a round", "calibre": "standard",
        "muzzle_velocity_mps": 800, "mass_kg": 0.01, "ballistic_coefficient": 200,
        "penetrator": null, "diameter_mm": null, "fragmentation": null, "meta": null,
        "tip_color": null, "sound_event": null, "case": null, "tracer": null
    }))
    .unwrap();
    nulls.validate().unwrap();
    assert_eq!(nulls.penetrator, 1.0);
    // What is not accepted: a `fires` that is not one of the three.
    let error = serde_json::from_value::<Ammo>(serde_json::json!({
        "id": "ball", "name": "a round", "calibre": "standard", "fires": "squib"
    }))
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("fires") && error.contains("projectile") && error.contains("squib"),
        "{error}"
    );
}

#[test]
fn a_projectile_round_needs_its_card_and_an_inert_one_takes_none() {
    // Each of the three, missing and `null`, is refused naming the round and the field.
    for field in ["muzzle_velocity_mps", "mass_kg", "ballistic_coefficient"] {
        for null in [false, true] {
            let mut json = serde_json::json!({
                "id": "ball", "name": "a round", "calibre": "standard",
                "muzzle_velocity_mps": 800, "mass_kg": 0.01, "ballistic_coefficient": 200
            });
            if null {
                json[field] = serde_json::Value::Null;
            } else {
                json.as_object_mut().unwrap().remove(field);
            }
            let round: Ammo = serde_json::from_value(json).unwrap();
            let error = round.validate().unwrap_err().to_string();
            assert!(
                error.contains(&format!(r#"ammo "ball".{field} is absent"#))
                    && error.contains("required when fires is projectile"),
                "{error}"
            );
        }
    }
    // An inert round keeps a card that is a finite number from 0 up, and refuses one below.
    let mut round = ammo("blank");
    round.fires = crate::Fires::Blank;
    round.ballistic_coefficient = None;
    round.validate().unwrap();
    round.muzzle_velocity_mps = Some(-1.0);
    let error = round.validate().unwrap_err().to_string();
    assert!(
        error.contains(r#"ammo "blank".muzzle_velocity_mps is -1"#) && error.contains("blank"),
        "{error}"
    );
    // A tracer on a round nothing flies from is refused.
    round.muzzle_velocity_mps = None;
    round.tracer = Some(crate::Tracer {
        color: [1.0, 0.2, 0.0],
        ignite_m: 10.0,
        burnout_m: 300.0,
        length_m: None,
        width_m: None,
        brightness_cd: None,
        min_width_px: None,
    });
    let error = round.validate().unwrap_err().to_string();
    assert!(error.contains(r#"ammo "blank".tracer"#), "{error}");
    // The errors of a card are the launcher's, under the round's name.
    let mut round = ammo("ball");
    round.mass_kg = Some(0.0);
    let error = round.validate().unwrap_err().to_string();
    assert!(error.contains(r#"ammo "ball".mass_kg is 0"#), "{error}");
}

#[test]
fn the_world_keeps_the_catalog_the_host_hands_over() {
    let mut world = World::new("ammo", 1);
    assert!(world.ammo("ball").is_none());
    let mut bad = ammo("bad");
    bad.id = "bad".into();
    bad.mass_kg = Some(-1.0);
    let mut twice = ammo("ball");
    twice.name = "the second".into();
    world.set_ammo_catalog(vec![ammo("ball"), ammo("tracer"), bad, twice]);
    assert_eq!(world.ammo_catalog().len(), 2);
    assert_eq!(
        world.ammo("ball").unwrap().name,
        "a round",
        "the first stands"
    );
    assert!(world.ammo("bad").is_none() && world.ammo("missing").is_none());
    // Not written to the file, and not read from one.
    let text = world.to_json().unwrap();
    assert!(!text.contains("tracer"), "{text}");
    let read = World::from_json(&text).unwrap();
    assert!(read.ammo_catalog().is_empty());
    // A launcher names ammunition by any of its three fields, or none.
    let mut launcher = Launcher::default();
    assert!(!launcher.names_ammo());
    launcher.ammo = Some("ball".into());
    assert!(launcher.names_ammo());
    launcher.ammo = None;
    launcher.pattern = Some(vec![crate::AmmoRun {
        ammo: "ball".into(),
        n: 1,
    }]);
    assert!(launcher.names_ammo());
}

#[test]
fn magazine_loadouts_and_patterns_fire_in_order() {
    let loadout: Launcher = serde_json::from_value(serde_json::json!({
        "magazine": 30, "loadout": [{"ammo": "ball", "n": 25}, {"ammo": "tracer", "n": 5}]
    }))
    .unwrap();
    loadout.validate(crate::error::Ctx::WORLD).unwrap();
    for index in 0..30 {
        assert_eq!(
            round_at(&loadout, index),
            Some(if index < 25 { "ball" } else { "tracer" })
        );
    }
    assert_eq!(round_at(&loadout, 30), None);
    let pattern: Launcher = serde_json::from_value(serde_json::json!({
        "magazine": 100, "pattern": [{"ammo": "ball", "n": 4}, {"ammo": "tracer", "n": 1}]
    }))
    .unwrap();
    pattern.validate(crate::error::Ctx::WORLD).unwrap();
    for index in [4, 9, 99] {
        assert_eq!(round_at(&pattern, index), Some("tracer"));
    }
    for index in [0, 98] {
        assert_eq!(round_at(&pattern, index), Some("ball"));
    }
    assert_eq!(round_at(&pattern, 100), None);
    let catalog = [ammo("ball"), ammo("tracer")];
    validate_ammo_refs(&loadout, &catalog).unwrap();
    validate_ammo_refs(&pattern, &catalog).unwrap();
    let error = validate_ammo_refs(&pattern, &catalog[..1])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("launcher.pattern") && error.contains("tracer"),
        "{error}"
    );

    let default: Launcher =
        serde_json::from_value(serde_json::json!({"magazine": 2, "ammo": "ball"})).unwrap();
    assert_eq!(round_at(&default, 0), Some("ball"));
    assert_eq!(round_at(&default, 2), None);
    assert_eq!(round_at(&Launcher::default(), 0), None);
    assert!(
        validate_ammo_refs(&default, &[])
            .unwrap_err()
            .to_string()
            .contains("ball")
    );
    let short: Launcher = serde_json::from_value(serde_json::json!({
        "magazine": 5, "loadout": [{"ammo": "ball", "n": 1}]
    }))
    .unwrap();
    assert_eq!(round_at(&short, 1), None);
}

#[test]
fn invalid_loadouts_name_the_field() {
    for (json, field) in [
        (
            serde_json::json!({"loadout": [{"ammo":"ball","n":1}], "pattern": [{"ammo":"ball","n":1}]}),
            "launcher.pattern",
        ),
        (serde_json::json!({"pattern": []}), "launcher.pattern"),
        (
            serde_json::json!({"loadout": [{"ammo":"ball","n":0}]}),
            "launcher.loadout[0].n",
        ),
        (
            serde_json::json!({"pattern": [{"ammo":"ball","n":1001}]}),
            "launcher.pattern[0].n",
        ),
        (
            serde_json::json!({"loadout": [{"ammo":"","n":1}]}),
            "launcher.loadout[0].ammo",
        ),
    ] {
        let launcher: Launcher = serde_json::from_value(json).unwrap();
        let error = launcher
            .validate(crate::error::Ctx::WORLD)
            .unwrap_err()
            .to_string();
        assert!(error.contains(field), "{error}");
    }
    let bad: Launcher = serde_json::from_value(serde_json::json!({
        "pattern": [{"ammo": "ball", "n": 0}]
    }))
    .unwrap();
    assert_eq!(round_at(&bad, 0), None);
    let mut world = armed_world();
    let id = world.entities().next().unwrap().id;
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Launcher(bad));
    let error = world.validate().unwrap_err().to_string();
    assert!(error.contains("launcher.pattern[0].n"), "{error}");
}

#[test]
fn old_launcher_serializes_exactly_as_before() {
    let json = r#"{"type":"launcher","muzzle_velocity_mps":900.0,"mass_kg":0.01,"ballistic_coefficient":200.0,"dispersion_mrad":0.5,"rate_s":0.1,"magazine":10,"reload_s":2.5,"damage_per_joule":0.05,"muzzle_height_m":1.5,"max_flight_s":10.0,"sound_range_m":500.0}"#;
    let launcher: Component = serde_json::from_str(json).unwrap();
    assert_eq!(
        launcher,
        Component::Launcher(Launcher {
            muzzle_velocity_mps: 900.0,
            ..Launcher::default()
        })
    );
    assert_eq!(serde_json::to_string(&launcher).unwrap(), json);
}

fn armed_world() -> World {
    let mut w = World::new("Skirmish", 5);
    w.add_entity(EntityDraft {
        name: "Rifleman".into(),
        components: vec![
            Component::Launcher(Launcher {
                muzzle_velocity_mps: 790.0,
                mass_kg: 0.0113,
                ballistic_coefficient: 217.5,
                dispersion_mrad: 0.3,
                rate_s: 1.5,
                magazine: 5,
                reload_s: 3.0,
                damage_per_joule: 0.04,
                muzzle_height_m: 1.4,
                max_flight_s: 6.0,
                sound_range_m: 800.0,
                sight_height_m: Some(0.065),
                zero_m: Some(300.0),
                diameter_mm: None,
                penetrator: 1.0,
                tissue_depth_m: None,
                parts: None,
                ejects: None,
                drops: None,
                sound_db: None,
                fragmentation: None,
                sound_event: None,
                ..Launcher::default()
            }),
            Component::Health(Health {
                max: 120.0,
                current: 80.0,
                armor: 5.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Patrol,
                route: vec![[0.0, 0.0], [10.0, -5.0]],
                team: "red".into(),
                ..Behaviour::default()
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w.triggers.push(Trigger {
        id: "down".into(),
        when: When::Down {
            who: None,
            target: Some(EntityRef("tag:enemy".into())),
        },
        condition: None,
        actions: vec![],
        once: false,
        enabled: true,
    });
    w.environment.temperature_c = -10.0;
    w.environment.sea_level_m = 1200.0;
    w
}

#[test]
fn combat_components_and_air_round_trip() {
    let w = armed_world();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(text.contains("\"temperature_c\": -10.0"), "{text}");
    assert!(text.contains("\"sea_level_m\": 1200.0"), "{text}");
    assert!(text.contains("\"sight_height_m\": 0.065"), "{text}");
    assert!(text.contains("\"zero_m\": 300.0"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let e = back.entities().next().unwrap();
    assert_eq!(e.launcher().unwrap().magazine, 5);
    assert_eq!(e.launcher().unwrap().sight_height_m, Some(0.065));
    assert_eq!(e.launcher().unwrap().zero_m, Some(300.0));
    assert_eq!(e.health().unwrap().current, 80.0);
    assert_eq!(e.behaviour().unwrap().team, "red");
}

#[test]
fn defaults_of_the_new_parts() {
    let env = Environment::default();
    assert_eq!((env.temperature_c, env.sea_level_m), (15.0, 0.0));
    let c: Component = serde_json::from_str(r#"{"type": "launcher"}"#).unwrap();
    let Component::Launcher(l) = c else { panic!() };
    assert_eq!(l, Launcher::default());
    assert!(l.muzzle_velocity_mps > 0.0 && l.magazine >= 1);
    let c: Component = serde_json::from_str(r#"{"type": "health"}"#).unwrap();
    assert_eq!(
        c,
        Component::Health(Health {
            max: 100.0,
            current: 100.0,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        })
    );
    let c: Component = serde_json::from_str(r#"{"type": "behaviour"}"#).unwrap();
    let Component::Behaviour(b) = c else { panic!() };
    assert_eq!(b.mode, BehaviourMode::Idle);
    assert!(b.route.is_empty());
    for kind in ["launcher", "health", "behaviour"] {
        assert!(Component::KINDS.contains(&kind), "{kind}");
    }
}

/// How a behaviour walks is in the file only when it is not the default, so every world made
/// before keeps its text (and so its state hashes); `nav` round trips.
#[test]
fn walk_style_round_trips_and_the_default_is_not_written() {
    let mut w = armed_world();
    let id = w.entities().next().unwrap().id;
    let text = w.to_json().unwrap();
    assert!(!text.contains("\"path\""), "{text}");
    let b = w.entity(id).unwrap().behaviour().unwrap().clone();
    assert_eq!(b.path, WalkStyle::Straight);
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            path: WalkStyle::Nav,
            ..b
        }));
    let text = w.to_json().unwrap();
    assert!(text.contains("\"path\": \"nav\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(
        back.entity(id).unwrap().behaviour().unwrap().path,
        WalkStyle::Nav
    );
    let c: Component = serde_json::from_str(r#"{"type": "behaviour", "path": "nav"}"#).unwrap();
    let Component::Behaviour(b) = c else { panic!() };
    assert_eq!((b.path.name(), b.mode), ("nav", BehaviourMode::Idle));
    let bad = serde_json::from_str::<Component>(r#"{"type": "behaviour", "path": "x"}"#);
    assert!(bad.is_err(), "an unknown walk style is refused");
}

/// A launcher's sight and zero are written only when set: a launcher without them prints back
/// as it did, each field reads the same again, and each on its own is a valid sight.
#[test]
fn a_sight_and_its_zero_are_written_only_when_set() {
    let bare: Component =
        serde_json::from_str(r#"{"type": "launcher", "muzzle_velocity_mps": 900}"#).unwrap();
    let text = serde_json::to_string(&bare).unwrap();
    assert!(text.contains("\"muzzle_velocity_mps\":900.0"), "{text}");
    assert!(
        !text.contains("sight_height_m") && !text.contains("zero_m"),
        "{text}"
    );
    for (fields, names) in [
        (r#", "sight_height_m": 0.065"#, vec!["sight_height_m"]),
        (r#", "zero_m": 300"#, vec!["zero_m"]),
        (
            r#", "sight_height_m": 0.029, "zero_m": 250.5"#,
            vec!["sight_height_m", "zero_m"],
        ),
        (
            r#", "sight_height_m": 0, "zero_m": 1"#,
            vec!["sight_height_m", "zero_m"],
        ),
    ] {
        let c: Component =
            serde_json::from_str(&format!(r#"{{"type": "launcher"{fields}}}"#)).unwrap();
        let Component::Launcher(l) = &c else { panic!() };
        assert_eq!(
            l.sight_height_m.is_some(),
            names.contains(&"sight_height_m")
        );
        assert_eq!(l.zero_m.is_some(), names.contains(&"zero_m"));
        let text = serde_json::to_string(&c).unwrap();
        let back: Component = serde_json::from_str(&text).unwrap();
        assert_eq!(back, c, "{text}");
        for name in names {
            assert!(text.contains(&format!("\"{name}\":")), "{text}");
        }
    }
}

/// A document without the new fields prints back exactly as before: old worlds keep their
/// text (and so their state hashes).
#[test]
fn default_air_is_not_written() {
    let w = World::from_json(EXAMPLE_PRETTY).unwrap();
    let text = w.to_json().unwrap();
    assert!(!text.contains("temperature_c") && !text.contains("sea_level_m"));
    assert_eq!(text, EXAMPLE_PRETTY);
}

fn invalid(w: &World) -> String {
    w.validate().unwrap_err().to_string()
}

#[test]
fn carried_weapons_round_trip_and_wrap() {
    let c: Component = serde_json::from_str(
        r#"{"type":"weapons","slots":[
            {"name":"rifle","launcher":{"magazine":5},"model":"models/rifle.glb",
             "held_socket":"hands","stowed_socket":"back"},
            {"name":"pistol","launcher":{"magazine":8}}
        ]}"#,
    )
    .unwrap();
    let mut w = World::new("Carried", 1);
    w.add_entity(EntityDraft {
        components: vec![Component::Character(Character::default()), c.clone()],
        ..EntityDraft::default()
    })
    .unwrap();
    let back = World::from_json(&w.to_json().unwrap()).unwrap();
    assert_eq!(back, w);
    let Component::Weapons(mut weapons) = c else {
        panic!()
    };
    assert_eq!(weapons.active, 0);
    assert_eq!(weapons.active_launcher().magazine, 5);
    weapons.active = 1;
    assert_eq!(weapons.active_launcher().magazine, 8);
    assert_eq!(weapons.index_of("pistol"), Some(1));
    assert_eq!(weapons.index_of("missing"), None);
    let mut third = weapons.slots[0].clone();
    third.name = "third".into();
    weapons.slots.push(third);
    assert_eq!(weapons.next_index(2), 0);
    assert_eq!(weapons.previous_index(0), 2);
    assert_eq!(weapons.next_index(usize::MAX), (usize::MAX % 3 + 1) % 3);
    weapons.slots.clear();
    assert_eq!(weapons.active_launcher(), &Launcher::default());
    assert_eq!(weapons.next_index(usize::MAX), 0);
    assert_eq!(weapons.previous_index(0), 0);
}

#[test]
fn a_slot_carries_what_is_mounted_on_its_model() {
    // Left out, a slot mounts nothing and writes nothing of it.
    let plain: Component =
        serde_json::from_str(r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{}}]}"#)
            .unwrap();
    let Component::Weapons(weapons) = &plain else {
        panic!()
    };
    assert!(weapons.slots[0].attachments.is_empty());
    assert!(
        !serde_json::to_string(&plain)
            .unwrap()
            .contains("attachments")
    );
    // An optic on the rifle's sight rail, and what is mounted on the optic in turn.
    let said: Component = serde_json::from_str(
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},
            "model":"models/rifle.glb",
            "attachments":[{"socket":"rail_top","asset":"models/optic.glb","attachments":[
                {"socket":"cap","asset":"models/cap.glb"}]}]},
            {"name":"pistol","launcher":{}}]}"#,
    )
    .unwrap();
    let Component::Weapons(weapons) = &said else {
        panic!()
    };
    let rifle = &weapons.slots[0].attachments;
    assert_eq!(rifle.len(), 1);
    assert_eq!(rifle[0].asset, "models/optic.glb");
    assert_eq!(rifle[0].attachments[0].asset, "models/cap.glb");
    assert!(weapons.slots[1].attachments.is_empty());
    let back: Component = serde_json::from_str(&serde_json::to_string(&said).unwrap()).unwrap();
    assert_eq!(back, said);
    let text = serde_json::to_string(&said).unwrap();
    assert_eq!(text.matches("attachments").count(), 2, "{text}");
    // Two mounts on one socket of the slot's model: refused, naming the slot's field, as a
    // model component's are.
    let validate = |json: &str| {
        let c: Component = serde_json::from_str(json).unwrap();
        let mut w = World::new("Carried", 1);
        w.add_entity(EntityDraft {
            components: vec![c],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string()
    };
    let error = validate(
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},"attachments":[
            {"socket":"muzzle","asset":"models/a.glb"},{"socket":"muzzle","asset":"models/b.glb"}]}]}"#,
    );
    assert!(
        error.contains("weapons.slots[0].attachments[1].socket"),
        "{error}"
    );
    let error = validate(
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},"attachments":[
            {"socket":"muzzle","asset":"nowhere.png"}]}]}"#,
    );
    assert!(
        error.contains("weapons.slots[0].attachments[0].asset"),
        "{error}"
    );
    let error = validate(
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},"attachments":[
            {"socket":"a","asset":"models/a.glb","attachments":[
              {"socket":"b","asset":"models/b.glb","attachments":[
                {"socket":"c","asset":"models/c.glb","attachments":[
                  {"socket":"d","asset":"models/d.glb","attachments":[
                    {"socket":"e","asset":"models/e.glb","attachments":[
                      {"socket":"f","asset":"models/f.glb","attachments":[
                        {"socket":"g","asset":"models/g.glb","attachments":[
                          {"socket":"h","asset":"models/h.glb"}]}]}]}]}]}]}]}]}]}"#,
    );
    assert!(
        error.contains("levels deep") && error.contains("weapons.slots[0].attachments"),
        "{error}"
    );
}

#[test]
fn a_slot_declares_how_long_switching_to_it_takes() {
    // Left out, a slot takes the default and writes nothing of it.
    let plain: Component =
        serde_json::from_str(r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{}}]}"#)
            .unwrap();
    let Component::Weapons(weapons) = &plain else {
        panic!()
    };
    assert_eq!(weapons.slots[0].switch_s, WeaponSlot::DEFAULT_SWITCH_S);
    let text = serde_json::to_string(&plain).unwrap();
    assert!(!text.contains("switch_s"), "{text}");
    // Said, it round-trips; the same bits as the default are not written.
    let said: Component = serde_json::from_str(
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},"switch_s":1.25},
            {"name":"pistol","launcher":{},"switch_s":0.8}]}"#,
    )
    .unwrap();
    let Component::Weapons(weapons) = &said else {
        panic!()
    };
    assert_eq!(weapons.slots[0].switch_s, 1.25);
    assert_eq!(weapons.slots[1].switch_s, 0.8);
    let back: Component = serde_json::from_str(&serde_json::to_string(&said).unwrap()).unwrap();
    assert_eq!(back, said);
    let text = serde_json::to_string(&said).unwrap();
    assert_eq!(text.matches("switch_s").count(), 1, "{text}");
    // Out of range: refused, naming the slot's field.
    let validate = |json: &str| {
        let c: Component = serde_json::from_str(json).unwrap();
        let mut w = World::new("Carried", 1);
        w.add_entity(EntityDraft {
            components: vec![c],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string()
    };
    for value in ["0", "-1", "60.5"] {
        let json = format!(
            r#"{{"type":"weapons","slots":[{{"name":"rifle","launcher":{{}},"switch_s":{value}}}]}}"#
        );
        let error = validate(&json);
        assert!(
            error.contains("weapons.slots[0].switch_s"),
            "{value}: {error}"
        );
    }
    // A number JSON cannot hold is refused as read, as everywhere.
    let huge = r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},"switch_s":1e400}]}"#;
    assert!(serde_json::from_str::<Component>(huge).is_err());
}

#[test]
fn carried_weapons_refuse_bad_data_and_name_fields() {
    let validate = |json: &str| {
        let c: Component = serde_json::from_str(json).unwrap();
        let mut w = World::new("Carried", 1);
        w.add_entity(EntityDraft {
            components: vec![c],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string()
    };
    let nine = format!(
        r#"{{"type":"weapons","slots":[{}]}}"#,
        (0..9)
            .map(|i| format!(r#"{{"name":"{i}","launcher":{{}}}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let long_name = format!(
        r#"{{"type":"weapons","slots":[{{"name":"{}","launcher":{{}}}}]}}"#,
        "x".repeat(33)
    );
    for (json, field) in [
        (r#"{"type":"weapons","slots":[]}"#, "weapons.slots"),
        (nine.as_str(), "weapons.slots"),
        (
            r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{}},{"name":"rifle","launcher":{}}]}"#,
            "weapons.slots[1].name",
        ),
        (
            r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{}}],"active":1}"#,
            "weapons.active",
        ),
        (
            r#"{"type":"weapons","slots":[{"name":"","launcher":{}}]}"#,
            "weapons.slots[0].name",
        ),
        (long_name.as_str(), "weapons.slots[0].name"),
        (
            r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{"magazine":0}}]}"#,
            "weapons.slots[0].launcher.magazine",
        ),
    ] {
        let error = validate(json);
        assert!(error.contains(field), "{error}");
        if json.contains(r#""name":"rifle","launcher":{}},{"name":"rifle""#) {
            assert!(error.contains("rifle"), "{error}");
        }
    }
    for json in [
        r#"{"type":"weapons","slots":[],"unknown":1}"#,
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{},"unknown":1}]}"#,
        r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{"unknown":1}}]}"#,
    ] {
        let error = serde_json::from_str::<Component>(json)
            .unwrap_err()
            .to_string();
        assert!(error.contains("unknown"), "{error}");
    }
}

#[test]
fn character_cannot_have_launcher_and_carried_weapons() {
    let weapons: Component =
        serde_json::from_str(r#"{"type":"weapons","slots":[{"name":"rifle","launcher":{}}]}"#)
            .unwrap();
    let mut w = World::new("Carried", 1);
    let error = w
        .add_entity(EntityDraft {
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(Launcher::default()),
                weapons,
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("launcher") && error.contains("weapons"),
        "{error}"
    );
}

#[test]
fn bad_values_name_the_field() {
    let edit = |f: &dyn Fn(&mut World)| {
        let mut w = armed_world();
        f(&mut w);
        invalid(&w)
    };
    let set_launcher = |f: &dyn Fn(&mut Launcher)| {
        edit(&|w: &mut World| {
            let id = w.entities().next().unwrap().id;
            let e = w.entity_mut(id).unwrap();
            let mut l = e.launcher().unwrap().clone();
            f(&mut l);
            e.set_component(Component::Launcher(l));
        })
    };
    let msg = set_launcher(&|l| l.muzzle_velocity_mps = 0.0);
    assert!(msg.contains("launcher.muzzle_velocity_mps"), "{msg}");
    let msg = set_launcher(&|l| l.ballistic_coefficient = f64::NAN);
    assert!(msg.contains("launcher.ballistic_coefficient"), "{msg}");
    let msg = set_launcher(&|l| l.magazine = 0);
    assert!(msg.contains("launcher.magazine"), "{msg}");
    let msg = set_launcher(&|l| l.rate_s = -1.0);
    assert!(msg.contains("launcher.rate_s"), "{msg}");
    let msg = set_launcher(&|l| l.sight_height_m = Some(-1.0));
    assert!(msg.contains("launcher.sight_height_m"), "{msg}");
    let msg = set_launcher(&|l| l.sight_height_m = Some(f64::NAN));
    assert!(msg.contains("launcher.sight_height_m"), "{msg}");
    let msg = set_launcher(&|l| l.zero_m = Some(0.0));
    assert!(
        msg.contains("launcher.zero_m") && msg.contains("above 0"),
        "{msg}"
    );
    let msg = set_launcher(&|l| l.zero_m = Some(5000.0));
    assert!(msg.contains("launcher.zero_m"), "{msg}");

    let set_health = |h: Health| {
        edit(&move |w: &mut World| {
            let id = w.entities().next().unwrap().id;
            w.entity_mut(id)
                .unwrap()
                .set_component(Component::Health(h.clone()));
        })
    };
    let msg = set_health(Health {
        max: 100.0,
        current: 150.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    });
    assert!(
        msg.contains("health.current") && msg.contains("100"),
        "{msg}"
    );
    let msg = set_health(Health {
        max: 0.0,
        current: 0.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    });
    assert!(msg.contains("health.max"), "{msg}");
    // The blood of a character: written only when set; 5000 mL and 0.35 left out.
    assert_eq!(
        serde_json::to_string(&Health::default()).unwrap(),
        r#"{"max":100.0,"current":100.0,"armor":0.0}"#
    );
    let blood = Health {
        blood_volume_ml: Some(6000.0),
        bleed_down_share: Some(0.3),
        ..Health::default()
    };
    assert_eq!(
        serde_json::to_string(&blood).unwrap(),
        r#"{"max":100.0,"current":100.0,"armor":0.0,"blood_volume_ml":6000.0,"bleed_down_share":0.3}"#
    );
    let back: Health = serde_json::from_str(&serde_json::to_string(&blood).unwrap()).unwrap();
    assert_eq!(back, blood);
    assert_eq!(
        (back.blood_volume_ml(), back.bleed_down_share()),
        (6000.0, 0.3)
    );
    assert_eq!(
        (
            Health::default().blood_volume_ml(),
            Health::default().bleed_down_share()
        ),
        (5000.0, 0.35)
    );
    for (bad, field, shown) in [
        (
            Health {
                blood_volume_ml: Some(0.0),
                ..Health::default()
            },
            "health.blood_volume_ml",
            "0",
        ),
        (
            Health {
                blood_volume_ml: Some(f64::NAN),
                ..Health::default()
            },
            "health.blood_volume_ml",
            "finite",
        ),
        (
            Health {
                blood_volume_ml: Some(1.0e6 + 1.0),
                ..Health::default()
            },
            "health.blood_volume_ml",
            "1000001",
        ),
        (
            Health {
                bleed_down_share: Some(0.04),
                ..Health::default()
            },
            "health.bleed_down_share",
            "0.04",
        ),
        (
            Health {
                bleed_down_share: Some(0.91),
                ..Health::default()
            },
            "health.bleed_down_share",
            "0.91",
        ),
    ] {
        let msg = set_health(bad);
        assert!(msg.contains(field) && msg.contains(shown), "{msg}");
    }

    let set_behaviour = |b: Behaviour| {
        edit(&move |w: &mut World| {
            let id = w.entities().next().unwrap().id;
            w.entity_mut(id)
                .unwrap()
                .set_component(Component::Behaviour(b.clone()));
        })
    };
    let msg = set_behaviour(Behaviour {
        mode: BehaviourMode::Patrol,
        route: vec![],
        ..Behaviour::default()
    });
    assert!(msg.contains("behaviour.route"), "{msg}");
    let msg = set_behaviour(Behaviour {
        route: vec![[0.0, f64::INFINITY]],
        ..Behaviour::default()
    });
    assert!(msg.contains("behaviour.route[0]"), "{msg}");
    let msg = set_behaviour(Behaviour {
        fov_deg: 0.0,
        ..Behaviour::default()
    });
    assert!(msg.contains("behaviour.fov_deg"), "{msg}");

    let msg = edit(&|w| w.environment.temperature_c = 200.0);
    assert!(msg.contains("environment.temperature_c"), "{msg}");
    let msg = edit(&|w| w.environment.sea_level_m = f64::NAN);
    assert!(msg.contains("environment.sea_level_m"), "{msg}");
}

#[test]
fn combat_trigger_events_parse_and_print() {
    for (text, event) in [
        (r#"{"event": "hit", "who": "tag:player"}"#, "hit"),
        (r#"{"event": "down", "target": "tag:enemy"}"#, "down"),
        (
            r#"{"event": "wounded", "who": "Gun", "target": "tag:enemy"}"#,
            "wounded",
        ),
        (
            r#"{"event": "wounded", "who": "Gun", "target": "tag:enemy"}"#,
            "wounded",
        ),
        (
            r#"{"event": "bleeding", "who": "Gun", "target": "tag:enemy"}"#,
            "bleeding",
        ),
        (
            r#"{"event": "heard", "who": "Guard", "target": "3"}"#,
            "heard",
        ),
    ] {
        let when: When = serde_json::from_str(text).unwrap();
        assert_eq!(when.event(), event);
        assert!(when.has_who() && when.has_target());
        let back: When = serde_json::from_str(&serde_json::to_string(&when).unwrap()).unwrap();
        assert_eq!(back, when);
    }
    let mut w = armed_world();
    w.triggers[0].when = When::Hit {
        who: Some(EntityRef("tag:".into())),
        target: None,
    };
    assert!(invalid(&w).contains("when.who"), "{}", invalid(&w));
}

/// The armed world with its entity's behaviour replaced by `b`.
fn with_behaviour(b: Behaviour) -> World {
    let mut w = armed_world();
    let id = w.entities().next().unwrap().id;
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Behaviour(b));
    w
}

/// The skill numbers of a behaviour are in the file only where they are not their default, so
/// every world made before keeps its text (and so its state hashes); each reads back as it was
/// written; a value out of its range is refused naming the field; a behaviour that sets none
/// of them is not one that uses them.
#[test]
fn skill_numbers_round_trip_and_the_defaults_are_not_written() {
    use crate::{Alertness, DEFAULT_CALM_S};
    let w = armed_world();
    let id = w.entities().next().unwrap().id;
    assert!(!w.entity(id).unwrap().behaviour().unwrap().uses_ai_numbers());
    let text = w.to_json().unwrap();
    for key in [
        "skill",
        "precision",
        "spot_time_s",
        "aim_settle_s",
        "aim_error_floor_mrad",
        "courage",
        "cover_search_m",
        "calm_s",
        "alertness",
        "concealment_weight",
        "concealed_fire_range_m",
        "wounded_below",
        "close_fight_m",
        "cover_tries",
        "wary_at",
        "alert_at",
        "wary_pace",
        "wary_pause_s",
        "wary_s",
        "crouch_when_wary",
    ] {
        assert!(
            !text.contains(&format!("\"{key}\"")),
            "{key} is written: {text}"
        );
    }
    assert_eq!(DEFAULT_CALM_S, 30.0);
    let had = w.entity(id).unwrap().behaviour().unwrap().clone();
    // Each on its own makes the behaviour one that uses them.
    for alone in [
        Behaviour {
            skill: 0.5,
            ..had.clone()
        },
        Behaviour {
            precision: 0.9,
            ..had.clone()
        },
        Behaviour {
            spot_time_s: 2.0,
            ..had.clone()
        },
        Behaviour {
            aim_settle_s: 1.0,
            ..had.clone()
        },
        Behaviour {
            aim_error_floor_mrad: 0.5,
            ..had.clone()
        },
        Behaviour {
            courage: 0.25,
            ..had.clone()
        },
        Behaviour {
            cover_search_m: 12.0,
            ..had.clone()
        },
        Behaviour {
            calm_s: 10.0,
            ..had.clone()
        },
        Behaviour {
            alertness: Alertness::Aware,
            ..had.clone()
        },
    ] {
        let w = with_behaviour(alone.clone());
        assert!(w.entity(id).unwrap().behaviour().unwrap().uses_ai_numbers());
        assert_eq!(w.entity(id).unwrap().behaviour(), Some(&alone));
    }
    let all = Behaviour {
        skill: 0.6,
        precision: 0.7,
        spot_time_s: 3.0,
        aim_settle_s: 2.0,
        aim_error_floor_mrad: 0.5,
        courage: 0.2,
        cover_search_m: 15.0,
        calm_s: 45.0,
        alertness: Alertness::Combat,
        ..had.clone()
    };
    let w = with_behaviour(all.clone());
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    for (key, value) in [
        ("skill", "0.6"),
        ("precision", "0.7"),
        ("spot_time_s", "3.0"),
        ("aim_settle_s", "2.0"),
        ("aim_error_floor_mrad", "0.5"),
        ("courage", "0.2"),
        ("cover_search_m", "15.0"),
        ("calm_s", "45.0"),
        ("alertness", "\"combat\""),
    ] {
        assert!(
            text.contains(&format!("\"{key}\": {value}")),
            "{key} is not written as {value}: {text}"
        );
    }
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(
        back.entity(id).unwrap().behaviour(),
        Some(&all),
        "every number reads back as it was written"
    );
    // A number back at its default is left out again.
    let calmer = with_behaviour(Behaviour {
        calm_s: DEFAULT_CALM_S,
        ..all.clone()
    });
    assert!(!calmer.to_json().unwrap().contains("\"calm_s\""));
    for (name, wanted) in [
        ("safe", Alertness::Safe),
        ("aware", Alertness::Aware),
        ("combat", Alertness::Combat),
    ] {
        let c: Component = serde_json::from_value(serde_json::json!({
            "type": "behaviour", "alertness": name
        }))
        .unwrap();
        assert_eq!(
            c,
            Component::Behaviour(Behaviour {
                alertness: wanted,
                ..Behaviour::default()
            })
        );
        assert_eq!(wanted.name(), name);
        assert!(Alertness::NAMES.contains(&name));
        assert_eq!(Alertness::from_name(name), Some(wanted));
    }
    assert_eq!(Alertness::from_name("sleepy"), None);
    let bad = serde_json::from_str::<Component>(r#"{"type": "behaviour", "alertness": "x"}"#);
    assert!(bad.is_err(), "an unknown alertness is refused");
    let bad = serde_json::from_str::<Component>(r#"{"type": "behaviour", "skill": "good"}"#);
    assert!(bad.is_err(), "a skill that is not a number is refused");
    // Out of range: refused, naming the field and the value. The edges are allowed.
    let d = Behaviour::default();
    for (field, value, shown) in [
        ("behaviour.skill", d.skill + 0.5, "1.5"),
        ("behaviour.precision", -0.1, "-0.1"),
        ("behaviour.courage", f64::INFINITY, "inf"),
        ("behaviour.spot_time_s", -3.0, "-3"),
        ("behaviour.aim_settle_s", f64::NAN, "NaN"),
        ("behaviour.aim_error_floor_mrad", 1001.0, "1001"),
        ("behaviour.cover_search_m", 101.0, "101"),
        ("behaviour.calm_s", 3601.0, "3601"),
    ] {
        let mut b = d.clone();
        match field {
            "behaviour.skill" => b.skill = value,
            "behaviour.precision" => b.precision = value,
            "behaviour.courage" => b.courage = value,
            "behaviour.spot_time_s" => b.spot_time_s = value,
            "behaviour.aim_settle_s" => b.aim_settle_s = value,
            "behaviour.aim_error_floor_mrad" => b.aim_error_floor_mrad = value,
            "behaviour.cover_search_m" => b.cover_search_m = value,
            "behaviour.calm_s" => b.calm_s = value,
            _ => panic!("no field {field}"),
        }
        let msg = invalid(&with_behaviour(b));
        assert!(msg.contains(field) && msg.contains(shown), "{field}: {msg}");
    }
    let edges = with_behaviour(Behaviour {
        skill: 0.0,
        precision: 0.0,
        courage: 0.0,
        spot_time_s: 3600.0,
        aim_settle_s: 3600.0,
        aim_error_floor_mrad: 1000.0,
        cover_search_m: 100.0,
        calm_s: 0.0,
        ..d
    });
    edges.validate().unwrap();
}

/// The numbers of concealment and of a wary patrol (2026-12-04) are optional fields like the
/// others: left out of the file at their defaults, read back as written, refused out of range
/// naming the field, and each on its own makes the behaviour one that uses the AI numbers.
#[test]
fn concealment_and_patrol_numbers_round_trip_and_refuse_what_is_out_of_range() {
    use crate::{Alertness, DEFAULT_CONCEALED_FIRE_RANGE_M, DEFAULT_WARY_S};
    let id = armed_world().entities().next().unwrap().id;
    let had = with_behaviour(Behaviour::default())
        .entity(id)
        .unwrap()
        .behaviour()
        .unwrap()
        .clone();
    for alone in [
        Behaviour {
            concealment_weight: 0.0,
            ..had.clone()
        },
        Behaviour {
            concealed_fire_range_m: 5.0,
            ..had.clone()
        },
        Behaviour {
            wounded_below: 0.5,
            ..had.clone()
        },
        Behaviour {
            close_fight_m: 8.0,
            ..had.clone()
        },
        Behaviour {
            cover_tries: 0,
            ..had.clone()
        },
        Behaviour {
            wary_at: Alertness::Safe,
            ..had.clone()
        },
        Behaviour {
            alert_at: Alertness::Aware,
            ..had.clone()
        },
        Behaviour {
            wary_pace: 0.75,
            ..had.clone()
        },
        Behaviour {
            wary_pause_s: 4.0,
            ..had.clone()
        },
        Behaviour {
            wary_s: 40.0,
            ..had.clone()
        },
    ] {
        let w = with_behaviour(alone.clone());
        assert!(w.entity(id).unwrap().behaviour().unwrap().uses_ai_numbers());
        assert_eq!(w.entity(id).unwrap().behaviour(), Some(&alone));
    }
    let all = Behaviour {
        concealment_weight: 0.25,
        concealed_fire_range_m: 35.0,
        wounded_below: 0.0,
        close_fight_m: 12.5,
        cover_tries: 4,
        wary_at: Alertness::Combat,
        alert_at: Alertness::Combat,
        wary_pace: 0.3,
        wary_pause_s: 3.5,
        wary_s: 45.0,
        ..had.clone()
    };
    let w = with_behaviour(all.clone());
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    for (key, value) in [
        ("concealment_weight", Some("0.25")),
        ("concealed_fire_range_m", Some("35.0")),
        ("wounded_below", Some("0.0")),
        ("close_fight_m", Some("12.5")),
        ("cover_tries", Some("4")),
        ("wary_at", Some("\"combat\"")),
        ("alertness", None),
        ("wary_pace", Some("0.3")),
        ("wary_pause_s", Some("3.5")),
        ("wary_s", Some("45.0")),
    ] {
        match value {
            Some(value) => assert!(
                text.contains(&format!("\"{key}\": {value}")),
                "{key} is not written as {value}: {text}"
            ),
            None => assert!(!text.contains(&format!("\"{key}\"")), "{text}"),
        }
    }
    // `alert_at` at its default is left out.
    assert!(!text.contains("\"alert_at\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(
        back.entity(id).unwrap().behaviour(),
        Some(&all),
        "every number reads back as it was written"
    );
    assert_eq!(DEFAULT_CONCEALED_FIRE_RANGE_M, 20.0);
    assert_eq!(DEFAULT_WARY_S, 15.0);
    // A wary patrol before an alert one is a contradiction: refused, naming the field.
    let odd = with_behaviour(Behaviour {
        wary_at: Alertness::Combat,
        alert_at: Alertness::Aware,
        ..had.clone()
    });
    let msg = invalid(&odd);
    assert!(
        msg.contains("behaviour.alert_at") && msg.contains("wary_at"),
        "{msg}"
    );
    // The thresholds read from their names, like `alertness`.
    let c: Component = serde_json::from_value(serde_json::json!({
        "type": "behaviour", "wary_at": "safe", "alert_at": "aware"
    }))
    .unwrap();
    assert_eq!(
        c,
        Component::Behaviour(Behaviour {
            wary_at: Alertness::Safe,
            alert_at: Alertness::Aware,
            ..Behaviour::default()
        })
    );
    assert_eq!(Alertness::Safe.rank(), 0);
    assert_eq!(Alertness::Aware.rank(), 1);
    assert_eq!(Alertness::Combat.rank(), 2);
    let bad = serde_json::from_str::<Component>(r#"{"type": "behaviour", "wary_at": "x"}"#);
    assert!(bad.is_err(), "an unknown threshold is refused");
    // Out of range: refused, naming the field and the value. The edges are allowed.
    let d = Behaviour::default();
    for (field, value, shown) in [
        ("behaviour.concealment_weight", 1.5, "1.5"),
        ("behaviour.concealed_fire_range_m", -1.0, "-1"),
        ("behaviour.wounded_below", 1.25, "1.25"),
        ("behaviour.close_fight_m", f64::INFINITY, "inf"),
        ("behaviour.cover_tries", 11.0, "11"),
        ("behaviour.wary_pace", 0.1, "0.1"),
        ("behaviour.wary_pause_s", 3601.0, "3601"),
        ("behaviour.wary_s", f64::NAN, "NaN"),
    ] {
        let mut b = d.clone();
        match field {
            "behaviour.concealment_weight" => b.concealment_weight = value,
            "behaviour.concealed_fire_range_m" => b.concealed_fire_range_m = value,
            "behaviour.wounded_below" => b.wounded_below = value,
            "behaviour.close_fight_m" => b.close_fight_m = value,
            "behaviour.cover_tries" => b.cover_tries = value as u8,
            "behaviour.wary_pace" => b.wary_pace = value,
            "behaviour.wary_pause_s" => b.wary_pause_s = value,
            "behaviour.wary_s" => b.wary_s = value,
            _ => panic!("no field {field}"),
        }
        let msg = invalid(&with_behaviour(b));
        assert!(msg.contains(field) && msg.contains(shown), "{field}: {msg}");
    }
    let edges = with_behaviour(Behaviour {
        concealment_weight: 1.0,
        concealed_fire_range_m: 0.0,
        wary_pace: crate::limits::BEHAVIOUR_PACE_MIN,
        wary_pause_s: 0.0,
        wary_s: 3600.0,
        ..d
    });
    edges.validate().unwrap();
}

/// `close_behind` is written only when true, so every world made before keeps its text; it
/// reads back, alone or with the rest; and it is no AI number: a behaviour that sets only it
/// decides as it always did.
#[test]
fn close_behind_is_written_only_when_true_and_reads_back() {
    let w = armed_world();
    let id = w.entities().next().unwrap().id;
    let text = w.to_json().unwrap();
    assert!(!text.contains("close_behind"), "{text}");
    let had = w.entity(id).unwrap().behaviour().unwrap().clone();
    assert!(!had.close_behind);
    let w = with_behaviour(Behaviour {
        close_behind: true,
        ..had.clone()
    });
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(text.contains("\"close_behind\": true"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let behaviour = back.entity(id).unwrap().behaviour().unwrap();
    assert!(behaviour.close_behind);
    assert!(!behaviour.uses_ai_numbers());
    let c: Component = serde_json::from_value(serde_json::json!({
        "type": "behaviour", "mode": "patrol", "route": [[0.0, -2.0]], "path": "nav",
        "close_behind": true
    }))
    .unwrap();
    assert_eq!(
        c,
        Component::Behaviour(Behaviour {
            mode: crate::BehaviourMode::Patrol,
            route: vec![[0.0, -2.0]],
            path: crate::WalkStyle::Nav,
            close_behind: true,
            ..Behaviour::default()
        })
    );
    let c: Component =
        serde_json::from_value(serde_json::json!({"type": "behaviour", "close_behind": false}))
            .unwrap();
    assert_eq!(c, Component::Behaviour(Behaviour::default()));
}

/// `crouch_when_wary` is written only when true, so every world made before keeps its text;
/// it reads back; and it is one of the AI numbers: a behaviour that sets only it knows its
/// enemies gradually, since a patrol's wary mode is derived from what it knows (2026-12-08).
#[test]
fn crouch_when_wary_is_written_only_when_true_and_is_an_ai_number() {
    let w = armed_world();
    let id = w.entities().next().unwrap().id;
    let text = w.to_json().unwrap();
    assert!(!text.contains("crouch_when_wary"), "{text}");
    let had = w.entity(id).unwrap().behaviour().unwrap().clone();
    let w = with_behaviour(Behaviour {
        crouch_when_wary: true,
        ..had.clone()
    });
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(text.contains("\"crouch_when_wary\": true"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let behaviour = back.entity(id).unwrap().behaviour().unwrap();
    assert!(behaviour.crouch_when_wary);
    assert!(
        behaviour.uses_ai_numbers(),
        "a patrol's mode needs the numbers"
    );
    let c: Component = serde_json::from_value(serde_json::json!({
        "type": "behaviour", "mode": "patrol", "route": [[0.0, -2.0]], "crouch_when_wary": true
    }))
    .unwrap();
    assert_eq!(
        c,
        Component::Behaviour(Behaviour {
            mode: crate::BehaviourMode::Patrol,
            route: vec![[0.0, -2.0]],
            crouch_when_wary: true,
            ..Behaviour::default()
        })
    );
    assert!(
        serde_json::from_value::<Component>(
            serde_json::json!({"type": "behaviour", "crouch_when_wary": "yes"})
        )
        .is_err(),
        "it is a flag"
    );
}

/// A behaviour names the graph it decides with: written only when set, read back, and refused
/// naming the field when it is not a graph's id.
#[test]
fn a_behaviour_names_its_graph_only_when_set() {
    let w = armed_world();
    let id = w.entities().next().unwrap().id;
    let own = w.entity(id).unwrap().behaviour().unwrap();
    assert!(own.graph.is_empty() && own.runs_own_graph());
    assert!(serde_json::to_value(own).unwrap().get("graph").is_none());
    let named = with_behaviour(Behaviour {
        graph: "cautious-2".to_string(),
        ..own.clone()
    });
    named.validate().unwrap();
    let text = named.to_json().unwrap();
    assert!(text.contains("\"graph\": \"cautious-2\""), "{text}");
    let read = named.entity(id).unwrap().behaviour().unwrap();
    assert_eq!(read.graph, "cautious-2");
    assert!(!read.runs_own_graph());
    let c: Component =
        serde_json::from_value(serde_json::json!({"type": "behaviour", "graph": "behaviour"}))
            .unwrap();
    assert_eq!(
        c,
        Component::Behaviour(Behaviour {
            graph: OWN_BEHAVIOUR_GRAPH.to_string(),
            ..Behaviour::default()
        })
    );
    assert!(
        named
            .entity(id)
            .unwrap()
            .behaviour()
            .is_some_and(|b| !b.runs_own_graph())
    );
    for (bad, shown) in [("a/b", "a/b"), ("x y", "x y"), ("", "")] {
        let mut b = own.clone();
        b.graph = bad.to_string();
        if bad.is_empty() {
            with_behaviour(b).validate().unwrap();
            continue;
        }
        let msg = invalid(&with_behaviour(b));
        assert!(
            msg.contains("behaviour.graph") && msg.contains(shown),
            "{msg}"
        );
    }
    let mut long = own.clone();
    long.graph = "g".repeat(MAX_GRAPH_ID_CHARS + 1);
    let msg = invalid(&with_behaviour(long));
    assert!(msg.contains("behaviour.graph"), "{msg}");
}

/// A round's card and a launcher say at which barrel a speed holds and how it changes with the
/// barrel; a launcher says how long its barrel is (`docs/design/ballistics.md`, *The barrel*).
/// The three are written only when set, and a card or a launcher without them is the text it
/// always was.
#[test]
fn the_barrel_fields_round_trip_and_are_written_only_when_set() {
    let card: Ammo = serde_json::from_value(serde_json::json!({
        "id": "ball", "name": "a round", "calibre": "standard",
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
    }))
    .unwrap();
    card.validate().unwrap();
    assert_eq!(card.reference_barrel_m, Some(0.51));
    assert_eq!(card.velocity_per_barrel_m, Some(300.0));
    let json = serde_json::to_value(&card).unwrap();
    assert_eq!(json["reference_barrel_m"], serde_json::json!(0.51));
    assert_eq!(json["velocity_per_barrel_m"], serde_json::json!(300.0));
    assert_eq!(serde_json::from_value::<Ammo>(json.clone()).unwrap(), card);
    // The card of before: none of it is written.
    let old = serde_json::to_value(ammo("ball")).unwrap();
    assert!(old.get("reference_barrel_m").is_none());
    assert!(old.get("velocity_per_barrel_m").is_none());
    assert_eq!(
        serde_json::to_value(ammo("ball")).unwrap(),
        serde_json::json!({
            "id": "ball", "name": "a round", "calibre": "standard",
            "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0
        })
    );
    let launcher: Launcher = serde_json::from_value(serde_json::json!({
        "muzzle_velocity_mps": 922, "barrel_m": 0.37, "reference_barrel_m": 0.51,
        "velocity_per_barrel_m": 300.0
    }))
    .unwrap();
    launcher.validate(crate::error::Ctx::WORLD).unwrap();
    assert_eq!(launcher.barrel_m, Some(0.37));
    let json = serde_json::to_value(&launcher).unwrap();
    assert_eq!(json["barrel_m"], serde_json::json!(0.37));
    assert_eq!(json["reference_barrel_m"], serde_json::json!(0.51));
    assert_eq!(json["velocity_per_barrel_m"], serde_json::json!(300.0));
    assert_eq!(serde_json::from_value::<Launcher>(json).unwrap(), launcher);
    let old = serde_json::to_value(Launcher::default()).unwrap();
    for field in ["barrel_m", "reference_barrel_m", "velocity_per_barrel_m"] {
        assert!(old.get(field).is_none(), "{field}: {old}");
    }
    // `null` is absent, as every optional number's null is.
    let nulls: Launcher = serde_json::from_value(serde_json::json!({
        "barrel_m": null, "reference_barrel_m": null, "velocity_per_barrel_m": null
    }))
    .unwrap();
    assert_eq!(
        (
            nulls.barrel_m,
            nulls.reference_barrel_m,
            nulls.velocity_per_barrel_m
        ),
        (None, None, None)
    );
    let nulls: Ammo = serde_json::from_value(serde_json::json!({
        "id": "ball", "name": "a round", "calibre": "standard",
        "muzzle_velocity_mps": 800, "mass_kg": 0.01, "ballistic_coefficient": 200,
        "reference_barrel_m": null, "velocity_per_barrel_m": null
    }))
    .unwrap();
    assert_eq!(
        (nulls.reference_barrel_m, nulls.velocity_per_barrel_m),
        (None, None)
    );
}

/// The speed of a round at a barrel is the card's number at the reference barrel and the
/// slope's change from there: in closed form, and the card's own bits wherever nothing
/// changes.
#[test]
fn a_rounds_speed_at_a_barrel_is_the_cards_and_the_slopes() {
    let card: Ammo = serde_json::from_value(serde_json::json!({
        "id": "ball", "name": "a round", "calibre": "standard",
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
    }))
    .unwrap();
    // The same round from a 0.51 m and a 0.37 m barrel: 922 m/s and 922 - 300 * 0.14 = 880.
    assert_eq!(card.muzzle_velocity_at(Some(0.51)), 922.0);
    let short = card.muzzle_velocity_at(Some(0.37));
    assert!((short - 880.0).abs() < 1e-9, "{short}");
    assert_eq!(short, 922.0 + 300.0 * (0.37 - 0.51));
    // A longer barrel than the reference goes faster; a signed slope the other way.
    assert_eq!(card.muzzle_velocity_at(Some(0.61)), 952.0);
    // Without a barrel the speed is the card's number, bit for bit.
    assert_eq!(card.muzzle_velocity_at(None).to_bits(), 922.0f64.to_bits());
    // A card that says where its number holds but not how it changes: the same at any barrel.
    let flat: Ammo = serde_json::from_value(serde_json::json!({
        "id": "flat", "name": "a round", "calibre": "standard",
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "reference_barrel_m": 0.51
    }))
    .unwrap();
    assert_eq!(
        flat.muzzle_velocity_at(Some(0.37)).to_bits(),
        922.0f64.to_bits()
    );
    assert_eq!(flat.muzzle_velocity_at(None).to_bits(), 922.0f64.to_bits());
    // The launcher's: its own round at its barrel, and the round it names at its barrel.
    let rifle: Launcher = serde_json::from_value(serde_json::json!({
        "muzzle_velocity_mps": 922, "ammo": "ball", "barrel_m": 0.51
    }))
    .unwrap();
    let carbine: Launcher = serde_json::from_value(serde_json::json!({
        "muzzle_velocity_mps": 790, "ammo": "ball", "barrel_m": 0.37
    }))
    .unwrap();
    assert_eq!(rifle.shot_velocity_mps(Some(&card)), 922.0);
    assert_eq!(carbine.shot_velocity_mps(Some(&card)), short);
    // The launcher's own round: at its barrel where its card says how the speed changes.
    let own: Launcher = serde_json::from_value(serde_json::json!({
        "muzzle_velocity_mps": 922, "barrel_m": 0.37, "reference_barrel_m": 0.51,
        "velocity_per_barrel_m": 300.0
    }))
    .unwrap();
    assert_eq!(own.own_muzzle_velocity_mps(), short);
    assert_eq!(own.shot_velocity_mps(None), short);
    // Without the fields, the launcher's own number, bit for bit: the launcher of before.
    let before = Launcher::default();
    assert_eq!(
        before.own_muzzle_velocity_mps().to_bits(),
        before.muzzle_velocity_mps.to_bits()
    );
    // A barrel without a slope changes nothing; a slope at its reference barrel neither.
    let barrel_only: Launcher =
        serde_json::from_value(serde_json::json!({"barrel_m": 0.2})).unwrap();
    assert_eq!(
        barrel_only.own_muzzle_velocity_mps().to_bits(),
        800.0f64.to_bits()
    );
    let at_reference: Launcher = serde_json::from_value(serde_json::json!({
        "muzzle_velocity_mps": 922, "barrel_m": 0.51, "reference_barrel_m": 0.51,
        "velocity_per_barrel_m": 300.0
    }))
    .unwrap();
    assert_eq!(
        at_reference.own_muzzle_velocity_mps().to_bits(),
        922.0f64.to_bits()
    );
    // The function itself.
    // 100 + 200 * half a metre more, and nothing at all from a metre and a half.
    assert_eq!(
        crate::velocity_at_barrel(100.0, Some(1.0), Some(-200.0), Some(0.5)),
        200.0
    );
    assert_eq!(
        crate::velocity_at_barrel(100.0, Some(1.0), Some(-200.0), Some(1.5)),
        0.0
    );
    assert_eq!(
        crate::velocity_at_barrel(100.0, None, Some(-200.0), Some(0.5)),
        100.0
    );
    assert_eq!(
        crate::velocity_at_barrel(100.0, Some(1.0), None, Some(0.5)),
        100.0
    );
}

/// Bad barrel values are refused naming the card and the field: a negative barrel, a change
/// without the barrel it counts from, a barrel the round would leave at nothing.
#[test]
fn bad_barrel_values_name_the_card_and_the_field() {
    let with = |fields: serde_json::Value| -> Ammo {
        let mut json = serde_json::json!({
            "id": "ball", "name": "a round", "calibre": "standard",
            "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135
        });
        for (key, value) in fields.as_object().unwrap() {
            json[key] = value.clone();
        }
        serde_json::from_value(json).unwrap()
    };
    for (fields, needles) in [
        (
            serde_json::json!({"reference_barrel_m": -1.0}),
            vec![r#"ammo "ball".reference_barrel_m"#, "-1"],
        ),
        (
            serde_json::json!({"reference_barrel_m": 0.0}),
            vec![r#"ammo "ball".reference_barrel_m is 0"#],
        ),
        (
            serde_json::json!({"reference_barrel_m": 21.0}),
            vec![r#"ammo "ball".reference_barrel_m"#, "20"],
        ),
        (
            serde_json::json!({"velocity_per_barrel_m": 300.0}),
            vec![
                r#"ammo "ball".velocity_per_barrel_m"#,
                r#"ammo "ball".reference_barrel_m"#,
                r#"ammo "ball".muzzle_velocity_mps"#,
            ],
        ),
        (
            serde_json::json!({"velocity_per_barrel_m": 20000.0}),
            vec![r#"ammo "ball".velocity_per_barrel_m"#, "10000"],
        ),
    ] {
        let error = with(fields.clone()).validate().unwrap_err().to_string();
        for needle in needles {
            assert!(error.contains(needle), "{error} does not contain {needle}");
        }
    }
    // A valid one passes.
    with(serde_json::json!({"reference_barrel_m": 0.51, "velocity_per_barrel_m": -300.0}))
        .validate()
        .unwrap();
    // A blank or an inert round is checked the same way: its card is kept, not flown.
    let blank = || -> Ammo {
        let mut json = with(serde_json::json!({"velocity_per_barrel_m": 300.0}));
        json.fires = crate::Fires::Blank;
        json
    };
    let error = blank().validate().unwrap_err().to_string();
    assert!(
        error.contains(r#"ammo "ball".velocity_per_barrel_m"#)
            && error.contains(r#"ammo "ball".reference_barrel_m"#),
        "{error}"
    );
    // The world drops a round that does not validate, so the launcher names a round nobody
    // handed a card of.
    let mut world = World::new("barrel", 7);
    world.set_ammo_catalog(vec![with(serde_json::json!({"reference_barrel_m": 0.51}))]);
    assert!(world.ammo("ball").is_some());
    world.set_ammo_catalog(vec![with(
        serde_json::json!({"velocity_per_barrel_m": 300.0}),
    )]);
    assert!(world.ammo("ball").is_none());

    // A launcher's own.
    let launcher = |fields: serde_json::Value| -> Launcher {
        let mut json = serde_json::json!({"muzzle_velocity_mps": 100.0});
        for (key, value) in fields.as_object().unwrap() {
            json[key] = value.clone();
        }
        serde_json::from_value(json).unwrap()
    };
    for (fields, needles) in [
        (
            serde_json::json!({"barrel_m": -0.5}),
            vec!["launcher.barrel_m is -0.5"],
        ),
        (
            serde_json::json!({"barrel_m": 0.0}),
            vec!["launcher.barrel_m is 0"],
        ),
        (
            serde_json::json!({"barrel_m": 25.0}),
            vec!["launcher.barrel_m", "20"],
        ),
        (
            serde_json::json!({"velocity_per_barrel_m": 300.0}),
            vec![
                "launcher.velocity_per_barrel_m",
                "launcher.reference_barrel_m",
                "launcher.muzzle_velocity_mps",
            ],
        ),
        // 100 m/s at 1 m, 200 m/s less per metre of barrel: a barrel of 1.5 m leaves at
        // nothing, one of 1.4 m at 20 m/s.
        (
            serde_json::json!({
                "barrel_m": 1.5, "reference_barrel_m": 1.0, "velocity_per_barrel_m": -200.0
            }),
            vec![
                "launcher.barrel_m is 1.5",
                "at 0 m/s",
                "launcher.muzzle_velocity_mps",
                "-200 m/s per metre",
            ],
        ),
    ] {
        let error = launcher(fields.clone())
            .validate(crate::error::Ctx::WORLD)
            .unwrap_err()
            .to_string();
        for needle in needles {
            assert!(error.contains(needle), "{error} does not contain {needle}");
        }
    }
    launcher(serde_json::json!({"barrel_m": 1.4, "reference_barrel_m": 1.0, "velocity_per_barrel_m": -200.0}))
        .validate(crate::error::Ctx::WORLD)
        .unwrap();
    // A weapon slot's launcher names the slot.
    let bad: Component = serde_json::from_value(serde_json::json!({
        "type": "weapons",
        "slots": [{"name": "rifle", "launcher": {"barrel_m": -1}}]
    }))
    .unwrap();
    let mut world = World::new("slots", 1);
    // Refused as it is added.
    let error = world
        .add_entity(EntityDraft {
            components: vec![bad, Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("weapons.slots[0].launcher.barrel_m") && error.contains("entity 1"),
        "{error}"
    );
}
