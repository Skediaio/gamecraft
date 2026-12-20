//! The wetness of the ground through commands (`design/vehicle-dynamics.md`, *Step 2*: a wet
//! surface that dries): `environment.set` takes the wetness and its two rates, null takes the
//! defaults back, and a value out of range is refused naming the field; on a running world the
//! rain is followed by the wetness over time, a game master soaks or dries the ground at once,
//! and `sim.state` and `world.inspect` show the wetness.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::Session;
use gamecraft_sim::TICK_HZ;
use gamecraft_world::{DEFAULT_DRYING_RATE_PER_S, DEFAULT_WETTING_RATE_PER_S, World};
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn step(s: &mut Session, seconds: u32) -> Value {
    run(s, "sim.step", json!({"seconds": seconds, "hash": false}))
}

/// What `sim.state` says now.
fn state(s: &mut Session) -> Value {
    run(s, "sim.state", json!({"hash": false}))
}

/// The two rates an answer's `environment` says.
fn rates(r: &Value) -> (Value, Value) {
    (
        r["environment"]["wetting_rate_per_s"].clone(),
        r["environment"]["drying_rate_per_s"].clone(),
    )
}

/// The wetness `sim.state` lists, absent where the ground is as wet as it rains.
fn wetness(state: &Value) -> Option<f64> {
    state
        .get("wetness")
        .and_then(|w| w.as_f64())
        .map(|w| (w * 1e9).round() / 1e9)
}

#[test]
fn environment_set_takes_the_wetness_and_its_rates_and_null_takes_the_defaults_back() {
    let mut s = example();
    // Nothing said: as wet as it rains, at the engine's rates, and nothing written.
    assert_eq!(s.document().environment.wetness, None);
    let r = run(&mut s, "world.inspect", json!({"entities": false}));
    let rain = s.document().environment.rain;
    assert_eq!(r["environment"]["wetness"], json!(rain));
    assert_eq!(
        rates(&r),
        (
            json!(DEFAULT_WETTING_RATE_PER_S),
            json!(DEFAULT_DRYING_RATE_PER_S)
        )
    );
    assert!(!s.document().to_json().unwrap().contains("wetness"));
    let r = run(
        &mut s,
        "environment.set",
        json!({"wetness": 0.25, "wetting_rate_per_s": 0.1, "drying_rate_per_s": 0.005}),
    );
    assert_eq!(r["environment"]["wetness"], json!(0.25));
    assert_eq!(r["environment"]["wetting_rate_per_s"], json!(0.1));
    assert_eq!(r["environment"]["drying_rate_per_s"], json!(0.005));
    let env = &s.document().environment;
    assert_eq!(
        (env.wetness, env.wetting_rate_per_s, env.drying_rate_per_s),
        (Some(0.25), Some(0.1), Some(0.005))
    );
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"wetness\": 0.25"), "{text}");
    assert!(text.contains("\"wetting_rate_per_s\": 0.1"), "{text}");
    assert!(text.contains("\"drying_rate_per_s\": 0.005"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.environment.wetness, Some(0.25));
    assert_eq!(back.environment.wetting_rate_per_s, Some(0.1));
    assert_eq!(back.environment.drying_rate_per_s, Some(0.005));
    // null: as wet as it rains, and the engine's rates; nothing is written.
    let r = run(
        &mut s,
        "environment.set",
        json!({"wetness": null, "wetting_rate_per_s": null, "drying_rate_per_s": null}),
    );
    assert_eq!(r["environment"]["wetness"], json!(rain));
    assert_eq!(
        rates(&r),
        (
            json!(DEFAULT_WETTING_RATE_PER_S),
            json!(DEFAULT_DRYING_RATE_PER_S)
        )
    );
    assert_eq!(
        (
            s.document().environment.wetness,
            s.document().environment.wetting_rate_per_s,
            s.document().environment.drying_rate_per_s
        ),
        (None, None, None)
    );
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("wetness"), "{text}");
    assert!(!text.contains("rate_per_s"), "{text}");
    // Only the fields given change.
    run(
        &mut s,
        "environment.set",
        json!({"wetting_rate_per_s": 0.2}),
    );
    assert_eq!(s.document().environment.wetness, None);
    assert_eq!(s.document().environment.drying_rate_per_s, None);
}

#[test]
fn environment_set_refuses_a_wetness_or_a_rate_out_of_range_naming_the_field() {
    let mut s = example();
    for (params, needles) in [
        (
            json!({"wetness": 1.5}),
            &["environment.wetness", "0 to 1"][..],
        ),
        (
            json!({"wetness": -0.1}),
            &["environment.wetness", "0 to 1"][..],
        ),
        (json!({"wetness": "soaked"}), &["`wetness`"][..]),
        (
            json!({"wetting_rate_per_s": 0.0}),
            &["environment.wetting_rate_per_s", "above 0"][..],
        ),
        (
            json!({"wetting_rate_per_s": 2.0}),
            &["environment.wetting_rate_per_s", "at most 1"][..],
        ),
        (
            json!({"wetting_rate_per_s": -1.0}),
            &["environment.wetting_rate_per_s"][..],
        ),
        (
            json!({"drying_rate_per_s": 0.0}),
            &["environment.drying_rate_per_s", "above 0"][..],
        ),
        (
            json!({"drying_rate_per_s": 60.0}),
            &["environment.drying_rate_per_s", "at most 1"][..],
        ),
    ] {
        refuse(&mut s, "environment.set", params, needles);
    }
    assert_eq!(s.document().environment.wetness, None);
    assert_eq!(s.document().environment.wetting_rate_per_s, None);
    assert_eq!(s.document().environment.drying_rate_per_s, None);
    // The rates are whole per second: the edge values are taken.
    run(
        &mut s,
        "environment.set",
        json!({"wetness": 0.0, "wetting_rate_per_s": 1.0, "drying_rate_per_s": 1.0}),
    );
    run(&mut s, "environment.set", json!({"wetness": 1.0}));
}

#[test]
fn a_world_of_steady_rain_reads_as_wet_as_it_rains_and_sim_state_lists_no_wetness() {
    // The example world, dry, and one under steady rain: `sim.state` has no `wetness`, and
    // `world.inspect` says the rain's value, before and while playing.
    let mut s = example();
    run(&mut s, "environment.set", json!({"rain": 0.6}));
    let r = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(r["environment"]["wetness"], json!(0.6));
    let mut p = example();
    run(&mut p, "environment.set", json!({"rain": 0.6}));
    run(&mut p, "sim.start", json!({}));
    step(&mut p, 5);
    let now = state(&mut p);
    assert_eq!(wetness(&now), None, "{now}");
    let r = run(&mut p, "world.inspect", json!({"entities": false}));
    assert_eq!(r["environment"]["wetness"], json!(0.6));
    assert_eq!(
        p.current_world().environment.wetness,
        None,
        "nothing is kept"
    );
    assert_eq!(
        s.document().environment.rain,
        0.6,
        "the document is its own"
    );
}

#[test]
fn the_rain_is_followed_by_the_wetness_while_the_world_plays() {
    // The rain comes on over dry ground a second in: the ground is still dry the same tick,
    // a sixth of the way in ten seconds, and as wet as it rains within the minute; then the
    // wetness leaves `sim.state` again. The rain stops: the ground stays soaked, dries by a
    // 600th a second and is dry in ten minutes.
    let mut p = playing();
    step(&mut p, 1);
    run(&mut p, "environment.set", json!({"rain": 1.0}));
    let now = state(&mut p);
    assert_eq!(wetness(&now), Some(0.0), "{now}");
    let r = run(&mut p, "world.inspect", json!({"entities": false}));
    assert_eq!(r["environment"]["wetness"], json!(0.0));
    step(&mut p, 10);
    let now = state(&mut p);
    assert!((wetness(&now).unwrap() - 1.0 / 6.0).abs() < 1e-9, "{now}");
    step(&mut p, 49);
    let now = state(&mut p);
    assert!((wetness(&now).unwrap() - 59.0 / 60.0).abs() < 1e-9, "{now}");
    step(&mut p, 3);
    let now = state(&mut p);
    assert_eq!(wetness(&now), None, "as wet as it rains: {now}");
    assert_eq!(p.live().map(|sim| sim.wetness()), Some(1.0));
    // The rain stops: soaked for now, and in `sim.state` from this tick on.
    run(&mut p, "environment.set", json!({"rain": 0.0}));
    let now = state(&mut p);
    assert_eq!(wetness(&now), Some(1.0), "{now}");
    step(&mut p, 10);
    let now = state(&mut p);
    assert!(
        (wetness(&now).unwrap() - (1.0 - 1.0 / 60.0)).abs() < 1e-9,
        "{now}"
    );
    // Dry within a tick or two of the ten minutes (the rounding of 36 000 small steps).
    step(&mut p, 592);
    let now = state(&mut p);
    assert_eq!(wetness(&now), None, "dry after ten minutes: {now}");
    // The state hash says the wetness while it differs, and not once it does not: the
    // example world with the rain turned on over dry ground hashes differently at ten
    // seconds from the same world with the rain from the start, and the same a second after
    // the minute, when both grounds are as wet as they rain. Each run is the same twice, to
    // the bit.
    let again = |rain_first: bool, ground_takes_the_rain: bool| {
        let mut q = example();
        if ground_takes_the_rain {
            // A drizzle the ground takes as it falls: no water stands on it.
            run(&mut q, "runoff.set", json!({"rain_m_per_s": 1.0e-9}));
        }
        if rain_first {
            run(&mut q, "environment.set", json!({"rain": 1.0}));
        }
        run(&mut q, "sim.start", json!({}));
        // Both are read at 10 s and at 62 s; the one where the rain comes on a second in
        // (a change while the world plays) steps that second first.
        let first = if rain_first {
            10
        } else {
            step(&mut q, 1);
            run(&mut q, "environment.set", json!({"rain": 1.0}));
            9
        };
        let a = run(&mut q, "sim.step", json!({"seconds": first}))["hash"].clone();
        // The rain came on a second in: by 62 s the ground is soaked, a tick's rounding
        // allowed for.
        let b = run(&mut q, "sim.step", json!({"seconds": 52}))["hash"].clone();
        (a, b)
    };
    let (dry_then_wet, wet_from_the_start) = (again(false, true), again(true, true));
    assert_eq!(again(false, true), dry_then_wet, "two runs agree");
    assert_ne!(
        dry_then_wet.0, wet_from_the_start.0,
        "the wetness is in the hash"
    );
    assert_eq!(
        dry_then_wet.1, wet_from_the_start.1,
        "and not once the ground is as wet as it rains"
    );
    // With the engine's rain the ground cannot take it all: what stands is state too
    // (design/run-water.md), so the run that rained a second longer hashes differently, to
    // the bit, each time.
    let (dry_then_wet, wet_from_the_start) = (again(false, false), again(true, false));
    assert_eq!(again(false, false), dry_then_wet, "two runs agree");
    assert_ne!(
        dry_then_wet.1, wet_from_the_start.1,
        "the water on the ground is in the hash"
    );
}

#[test]
fn the_rain_set_before_the_first_tick_is_the_weather_the_world_starts_in() {
    // No tick has passed: the command is the world's own weather. The ground is as wet as
    // it rains at once, nothing is listed or kept, and the run is the same, to the bit, as
    // one of a world that started under that rain.
    let mut set = playing();
    run(&mut set, "environment.set", json!({"rain": 0.6}));
    let now = state(&mut set);
    assert_eq!(wetness(&now), None, "{now}");
    assert_eq!(set.live().map(|sim| sim.wetness()), Some(0.6));
    assert_eq!(set.current_world().environment.wetness, None);
    let mut started = example();
    run(&mut started, "environment.set", json!({"rain": 0.6}));
    run(&mut started, "sim.start", json!({}));
    let hash = |s: &mut Session| run(s, "sim.state", json!({}))["hash"].clone();
    assert_eq!(hash(&mut set), hash(&mut started));
    step(&mut set, 5);
    step(&mut started, 5);
    assert_eq!(hash(&mut set), hash(&mut started));
}

#[test]
fn a_game_master_soaks_or_dries_the_ground_at_once_and_a_rate_moves_the_ground() {
    let mut p = playing();
    run(
        &mut p,
        "environment.set",
        json!({"rain": 1.0, "wetness": 1.0}),
    );
    let now = state(&mut p);
    assert_eq!(
        wetness(&now),
        None,
        "the rain's own value is nothing: {now}"
    );
    assert_eq!(p.live().map(|sim| sim.wetness()), Some(1.0));
    // Dried at once under the rain: kept, and wet again from there.
    run(&mut p, "environment.set", json!({"wetness": 0.0}));
    assert_eq!(p.live().map(|sim| sim.wetness()), Some(0.0));
    // Twice the wetting: a third of the way in ten seconds.
    run(
        &mut p,
        "environment.set",
        json!({"wetting_rate_per_s": 2.0 / 60.0}),
    );
    step(&mut p, 10);
    let now = state(&mut p);
    assert!((wetness(&now).unwrap() - 1.0 / 3.0).abs() < 1e-9, "{now}");
    // null: the ground is as wet as it rains at once.
    run(&mut p, "environment.set", json!({"wetness": null}));
    assert_eq!(p.live().map(|sim| sim.wetness()), Some(1.0));
    step(&mut p, 1);
    let now = state(&mut p);
    assert_eq!(wetness(&now), None, "{now}");
    // A rate out of range is refused on a running world too, and nothing changes.
    refuse(
        &mut p,
        "environment.set",
        json!({"drying_rate_per_s": 0.0}),
        &["environment.drying_rate_per_s", "above 0"],
    );
    assert_eq!(p.live().map(|sim| sim.wetness()), Some(1.0));
}

/// A second is sixty ticks: what the steps above count in.
#[test]
fn a_second_is_sixty_ticks() {
    let mut p = playing();
    run(&mut p, "sim.step", json!({"seconds": 1, "hash": false}));
    assert_eq!(p.live().map(|sim| sim.tick()), Some(u64::from(TICK_HZ)));
}
