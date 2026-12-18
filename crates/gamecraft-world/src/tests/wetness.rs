//! The wetness of the ground in the document (`design/vehicle-dynamics.md`, *Step 2*: a wet
//! surface that dries): the wetness and its two rates are written only when they are set, so a
//! document of before them keeps its text; what is set round trips; a world that says nothing
//! is as wet as it rains, at the engine's rates.

use crate::{DEFAULT_DRYING_RATE_PER_S, DEFAULT_WETTING_RATE_PER_S, Environment, World};

#[test]
fn a_wetness_and_its_rates_are_written_only_when_set_and_round_trip() {
    let mut world = World::new("wet", 1);
    world.environment.rain = 0.8;
    let text = world.to_json().unwrap();
    assert!(!text.contains("wetness"), "{text}");
    assert!(!text.contains("wetting_rate_per_s"), "{text}");
    assert!(!text.contains("drying_rate_per_s"), "{text}");
    // Nothing said: as wet as it rains, at the engine's rates (a minute to soak, ten to dry).
    assert_eq!(world.environment.ground_wetness(), 0.8);
    assert_eq!(world.environment.wetting_rate(), DEFAULT_WETTING_RATE_PER_S);
    assert_eq!(world.environment.drying_rate(), DEFAULT_DRYING_RATE_PER_S);
    assert!((DEFAULT_WETTING_RATE_PER_S * 60.0 - 1.0).abs() < 1e-12);
    assert!((DEFAULT_DRYING_RATE_PER_S * 600.0 - 1.0).abs() < 1e-12);

    // Set: written, and read back the same; written again, the same text.
    world.environment.wetness = Some(0.2);
    world.environment.wetting_rate_per_s = Some(0.1);
    world.environment.drying_rate_per_s = Some(0.005);
    world.validate().unwrap();
    let text = world.to_json().unwrap();
    assert!(text.contains("\"wetness\": 0.2"), "{text}");
    assert!(text.contains("\"wetting_rate_per_s\": 0.1"), "{text}");
    assert!(text.contains("\"drying_rate_per_s\": 0.005"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.environment.wetness, Some(0.2));
    assert_eq!(back.environment.wetting_rate_per_s, Some(0.1));
    assert_eq!(back.environment.drying_rate_per_s, Some(0.005));
    assert_eq!(back.environment.rain, 0.8);
    assert_eq!(
        (
            back.environment.wetting_rate(),
            back.environment.drying_rate()
        ),
        (0.1, 0.005)
    );
    assert_eq!(back.to_json().unwrap(), text);

    // Zero is a value, not the default: a shower that has just begun on dry ground is written.
    world.environment.wetness = Some(0.0);
    assert!(world.to_json().unwrap().contains("\"wetness\": 0.0"));
}

#[test]
fn a_number_that_is_no_rate_or_no_wetness_reads_as_the_engine_s() {
    // A world built in code (nothing validates it until it is taken over): what is not a
    // finite number above 0 is the engine's rate, and a wetness that is not a finite number is
    // the rain's.
    let mut env = Environment {
        rain: 0.3,
        wetting_rate_per_s: Some(f64::NAN),
        drying_rate_per_s: Some(0.0),
        wetness: Some(f64::NAN),
        ..Environment::default()
    };
    assert_eq!(env.wetting_rate(), DEFAULT_WETTING_RATE_PER_S);
    assert_eq!(env.drying_rate(), DEFAULT_DRYING_RATE_PER_S);
    assert_eq!(env.ground_wetness(), 0.3);
    env.wetness = Some(7.0);
    assert_eq!(env.ground_wetness(), 1.0, "clamped to the range");
    env.wetting_rate_per_s = Some(-1.0);
    env.drying_rate_per_s = Some(f64::INFINITY);
    assert_eq!(env.wetting_rate(), DEFAULT_WETTING_RATE_PER_S);
    assert_eq!(env.drying_rate(), DEFAULT_DRYING_RATE_PER_S);
}
