//! The `sound` block of a vehicle as data (`docs/design/sound.md`, *Engines*): a block reads
//! its fields, writes only what is not a default and reads back as it wrote; every number
//! out of its range, a file outside `assets/` and a field that is not the block's are refused
//! by name.

use crate::limits::{
    ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB, ENGINE_START_DEFAULT_S, LEVEL_MAX_DB,
    STARTER_LEVEL_DEFAULT_DB, TYRE_LEVEL_DEFAULT_DB,
};
use crate::{
    Cabin, Component, EngineLoop, EngineSound, EngineStart, EntityDraft, TyreLoop, Vehicle,
    VehicleSound, Wheel, World,
};
use serde_json::json;

fn engine() -> EngineSound {
    serde_json::from_value(json!({
        "loops": [
            {"rpm": 700, "off_load": "assets/s/veh/idle_off.wav", "on_load": "assets/s/veh/idle_on.wav"},
            {"rpm": 1500, "off_load": "assets/s/veh/1500_off.wav", "on_load": "assets/s/veh/1500_on.wav"},
            {"rpm": 2500, "off_load": "assets/s/veh/2500_off.wav"},
            {"rpm": 3500, "on_load": "assets/s/veh/3500_on.wav"}
        ],
        "starter": "assets/s/veh/starter.wav", "shutdown": "assets/s/veh/shutdown.wav",
        "shift": "assets/s/veh/shift.wav", "position": [0, 1.1, -1.4], "fade_s": 0.3
    }))
    .expect("a sound block reads")
}

#[test]
fn the_block_reads_its_fields_and_writes_only_what_is_not_default() {
    let e = engine();
    assert_eq!(e.rpms(), [700.0, 1500.0, 2500.0, 3500.0]);
    assert_eq!(e.fade_or_default(), 0.3);
    assert_eq!(e.start_or_default(), ENGINE_START_DEFAULT_S);
    assert_eq!(e.start, EngineStart::Driver);
    assert_eq!(e.position_or_default(), [0.0, 1.1, -1.4]);
    assert_eq!(e.bus_or_default(), "effects");
    assert_eq!(e.starter_level_or_default(), STARTER_LEVEL_DEFAULT_DB);
    // A loop's own level stands in for the engine's; the on-load and off-load ones differ.
    assert_eq!(
        e.level_db(&e.loops[0], true),
        crate::limits::ENGINE_LEVEL_DEFAULT_DB
    );
    assert_eq!(
        e.level_db(&e.loops[0], false),
        ENGINE_OFF_LOAD_LEVEL_DEFAULT_DB
    );
    let own = EngineLoop {
        rpm: 900.0,
        on_load: Some("assets/s/a.wav".to_owned()),
        off_load: None,
        level_db: Some(93.0),
        off_load_level_db: None,
    };
    assert_eq!(e.level_db(&own, true), 93.0);
    assert_eq!(own.file(true), Some("assets/s/a.wav"));
    assert_eq!(own.file(false), None);
    // Written: the defaults of the numbers left out are not in the text.
    let text = serde_json::to_value(&e).unwrap();
    assert_eq!(text["level_db"], serde_json::Value::Null);
    assert!(text.get("start").is_none());
    assert!(text.get("start_s").is_none());
    assert!(text.get("bus").is_none());
    assert_eq!(text["loops"][2]["on_load"], serde_json::Value::Null);
    assert_eq!(text["position"], json!([0.0, 1.1, -1.4]));
    // A whole block round-trips through the text it writes.
    let sound = VehicleSound {
        engine: Some(e),
        cabin: Some(Cabin {
            lowpass_hz: Some(1200.0),
            volume_db: Some(-3.0),
        }),
        tyres: vec![TyreLoop {
            file: "assets/s/veh/tyres_gravel.wav".to_owned(),
            surface: Some("gravel".to_owned()),
            full_mps: Some(12.0),
            level_db: None,
            bus: None,
        }],
    };
    let text = serde_json::to_string(&sound).unwrap();
    let back: VehicleSound = serde_json::from_str(&text).unwrap();
    assert_eq!(back, sound);
    assert_eq!(back.tyres[0].full_mps_or_default(), 12.0);
    assert_eq!(back.tyres[0].level_db_or_default(), TYRE_LEVEL_DEFAULT_DB);
    assert_eq!(back.tyres[0].bus_or_default(), "effects");
    let cabin = back.cabin.unwrap();
    assert_eq!(cabin.lowpass_hz_or_default(), 1200.0);
    assert_eq!(cabin.volume_db_or_default(), -3.0);
    // `{}` is a sound block that sounds nothing, and the component writes it only when given.
    let empty: VehicleSound = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, VehicleSound::default());
    let mut car = Vehicle::on(vec![Wheel::at([0.8, 0.0, -1.3])]);
    let text = serde_json::to_string(&Component::Vehicle(car.clone())).unwrap();
    assert!(!text.contains("sound"), "{text}");
    car.sound = Some(VehicleSound::default());
    let text = serde_json::to_string(&Component::Vehicle(car.clone())).unwrap();
    assert!(text.ends_with(r#""sound":{}}"#), "{text}");
    assert_eq!(
        serde_json::from_str::<Component>(&text).unwrap(),
        Component::Vehicle(car)
    );
}

#[test]
fn a_field_that_is_not_the_block_s_is_refused() {
    let e = serde_json::from_value::<EngineSound>(
        json!({"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "loud": 3}),
    );
    assert!(e.unwrap_err().to_string().contains("unknown field `loud`"));
    let e = serde_json::from_value::<VehicleSound>(json!({"enginey": {}}));
    assert!(
        e.unwrap_err()
            .to_string()
            .contains("unknown field `enginey`")
    );
}

/// The world whose car carries the `sound` block, validated.
fn world_with(sound: serde_json::Value) -> Result<World, crate::WorldError> {
    let vehicle: Vehicle = serde_json::from_value(json!({
        "wheels": [{"position": [0.8, 0, -1.3]}, {"position": [-0.8, 0, 1.3]}],
        "sound": sound
    }))?;
    let mut w = World::new("cars", 7);
    w.add_entity(EntityDraft {
        name: "Car".into(),
        components: vec![
            Component::Shape(crate::Shape::default()),
            Component::Body(crate::body::Body::default()),
            Component::Vehicle(vehicle),
        ],
        ..EntityDraft::default()
    })?;
    w.validate()?;
    Ok(w)
}

#[test]
fn what_is_wrong_is_refused_by_name() {
    let said = |sound: serde_json::Value| {
        world_with(sound)
            .map(|_| String::new())
            .unwrap_or_else(|e| e.to_string())
    };
    let good = json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}]}});
    assert_eq!(said(good.clone()), "");
    let e = said(json!({"engine": {"loops": []}}));
    assert!(
        e.contains("vehicle.sound.engine.loops") && e.contains("1 to 16"),
        "{e}"
    );
    let e = said(json!({"engine": {"loops": [
        {"rpm": 700, "on_load": "assets/s/a.wav"}, {"rpm": 700, "on_load": "assets/s/b.wav"}]}}));
    assert!(
        e.contains("vehicle.sound.engine.loops[1].rpm") && e.contains("above the 700"),
        "{e}"
    );
    let e = said(json!({"engine": {"loops": [{"rpm": 700}]}}));
    assert!(
        e.contains("vehicle.sound.engine.loops[0].file") && e.contains("`on_load`"),
        "{e}"
    );
    let e = said(json!({"engine": {"loops": [{"rpm": 700, "on_load": "sounds/a.mp3"}]}}));
    assert!(
        e.contains("vehicle.sound.engine.loops[0].on_load") && e.contains("assets/"),
        "{e}"
    );
    let e = said(json!({"engine": {"loops": [{"rpm": 50, "on_load": "assets/s/a.wav"}]}}));
    assert!(
        e.contains("vehicle.sound.engine.loops[0].rpm") && e.contains("100 to 20000"),
        "{e}"
    );
    let e = said(
        json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "fade_s": 61.0}}),
    );
    assert!(
        e.contains("vehicle.sound.engine.fade_s") && e.contains("0 to 60"),
        "{e}"
    );
    let e = said(
        json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "starter": "starter.wav"}}),
    );
    assert!(
        e.contains("vehicle.sound.engine.starter") && e.contains("assets/"),
        "{e}"
    );
    let e = said(
        json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "position": [0, 1e9, 0]}}),
    );
    assert!(e.contains("vehicle.sound.engine.position[1]"), "{e}");
    let e = said(
        json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "level_db": 250.0}}),
    );
    assert!(
        e.contains("vehicle.sound.engine.level_db") && e.contains(&format!("0 to {LEVEL_MAX_DB}")),
        "{e}"
    );
    let e = said(
        json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "start": "key"}}),
    );
    assert!(
        e.contains("unknown variant `key`") && e.contains("`driver`"),
        "{e}"
    );
    let e = said(
        json!({"engine": {"loops": [{"rpm": 700, "on_load": "assets/s/a.wav"}], "bus": "a bus"}}),
    );
    assert!(e.contains("vehicle.sound.engine.bus"), "{e}");
    let e = said(json!({"cabin": {}}));
    assert!(
        e.contains("vehicle.sound.cabin") && e.contains("lowpass_hz"),
        "{e}"
    );
    let e = said(json!({"cabin": {"lowpass_hz": 5.0}}));
    assert!(
        e.contains("vehicle.sound.cabin.lowpass_hz") && e.contains("20 to 20000"),
        "{e}"
    );
    let e = said(json!({"cabin": {"volume_db": 20.0}}));
    assert!(
        e.contains("vehicle.sound.cabin.volume_db") && e.contains("-80 to 12"),
        "{e}"
    );
    let e = said(json!({"tyres": [{"file": "a.wav"}]}));
    assert!(e.contains("vehicle.sound.tyres[0].file"), "{e}");
    let e = said(json!({"tyres": [{"file": "assets/s/a.wav"}, {"file": "assets/s/b.wav"}]}));
    assert!(
        e.contains("vehicle.sound.tyres[1].surface") && e.contains("already names no surface"),
        "{e}"
    );
    let e = said(
        json!({"tyres": [{"file": "assets/s/a.wav", "surface": "gravel"}, {"file": "assets/s/b.wav", "surface": "gravel"}]}),
    );
    assert!(
        e.contains("vehicle.sound.tyres[1].surface") && e.contains("already heard on"),
        "{e}"
    );
    let e = said(json!({"tyres": [{"file": "assets/s/a.wav", "surface": "a surface"}]}));
    assert!(e.contains("vehicle.sound.tyres[0].surface"), "{e}");
    let e = said(json!({"tyres": [{"file": "assets/s/a.wav", "full_mps": 0.0}]}));
    assert!(
        e.contains("vehicle.sound.tyres[0].full_mps") && e.contains("above 0"),
        "{e}"
    );
    let e = said(json!({"tyres": [{"file": "assets/s/a.wav", "bus": "a bus"}]}));
    assert!(e.contains("vehicle.sound.tyres[0].bus"), "{e}");
    let many = json!({"tyres": (0..17)
        .map(|i| json!({"file": format!("assets/s/{i}.wav"), "surface": format!("s{i}")}))
        .collect::<Vec<_>>()});
    let e = said(many);
    assert!(
        e.contains("vehicle.sound.tyres") && e.contains("at most 16"),
        "{e}"
    );
}
