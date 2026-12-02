//! Flight table checks (`gamecraft_sim::ballistics::flight_table`): sea-level standard air
//! monotonicity, vacuum parabola oracle, sub-step crossing and invalid input handling.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::GRAVITY_MPS2;
use gamecraft_sim::ballistics::{Air, FlightRow, air_at, flight_table};
use gamecraft_world::Environment;

fn sea_level_standard_air() -> Air {
    let env = Environment {
        wind_speed_mps: 0.0,
        ..Environment::default()
    };
    air_at(&env, None, [0.0, 0.0, 0.0])
}

#[test]
fn flight_table_standard_air_100m_steps() {
    let air = sea_level_standard_air();
    let rows = flight_table(900.0, 150.0, &air, 100.0, 1000.0);

    assert_eq!(rows.len(), 11);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.range_m, i as f64 * 100.0);
    }

    assert_eq!(
        rows[0],
        FlightRow {
            range_m: 0.0,
            time_s: 0.0,
            speed_mps: 900.0,
            drop_m: 0.0,
        }
    );

    for pair in rows.windows(2) {
        let (prev, next) = (&pair[0], &pair[1]);
        assert!(
            next.time_s > prev.time_s,
            "time did not strictly increase: {prev:?} -> {next:?}"
        );
        assert!(
            next.drop_m > prev.drop_m,
            "drop did not strictly increase: {prev:?} -> {next:?}"
        );
        assert!(
            next.speed_mps < prev.speed_mps,
            "speed did not strictly decrease: {prev:?} -> {next:?}"
        );
    }

    println!("100 m row: {:?}", rows[1]);
    println!("500 m row: {:?}", rows[5]);
}

#[test]
fn flight_table_vacuum_parabola() {
    let air = sea_level_standard_air();
    let v = 900.0;
    let rows = flight_table(v, 1e12, &air, 100.0, 1000.0);
    assert_eq!(rows.len(), 11);

    for row in &rows {
        let t = row.range_m / v;
        let expected_drop = 0.5 * GRAVITY_MPS2 * t * t;
        let expected_speed = (v * v + (GRAVITY_MPS2 * t) * (GRAVITY_MPS2 * t)).sqrt();
        assert!(
            (row.time_s - t).abs() < 1e-6,
            "at {} m: time {} vs {}",
            row.range_m,
            row.time_s,
            t
        );
        assert!(
            (row.drop_m - expected_drop).abs() < 1e-3,
            "at {} m: drop {} vs {}",
            row.range_m,
            row.drop_m,
            expected_drop
        );
        assert!(
            (row.speed_mps - expected_speed).abs() < 1e-6,
            "at {} m: speed {} vs {}",
            row.range_m,
            row.speed_mps,
            expected_speed
        );
    }
}

#[test]
fn flight_table_substep_multiple_crossings() {
    let air = sea_level_standard_air();
    // At 900 m/s and ~0.002083 s per substep (~1.875 m), a 0.5 m step crosses multiple rows
    // inside a single substep.
    let rows = flight_table(900.0, 150.0, &air, 0.5, 5.0);
    assert_eq!(rows.len(), 11);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.range_m, i as f64 * 0.5);
    }
}

#[test]
fn flight_table_bad_input_returns_empty() {
    let air = sea_level_standard_air();
    let bad_f64 = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0];

    for bad in bad_f64 {
        assert!(flight_table(bad, 150.0, &air, 100.0, 1000.0).is_empty());
        assert!(flight_table(900.0, bad, &air, 100.0, 1000.0).is_empty());
        assert!(flight_table(900.0, 150.0, &air, bad, 1000.0).is_empty());
    }

    assert!(flight_table(900.0, 150.0, &air, 100.0, 50.0).is_empty());
    assert!(flight_table(900.0, 150.0, &air, 100.0, f64::NAN).is_empty());
    assert!(flight_table(900.0, 150.0, &air, 100.0, f64::INFINITY).is_empty());

    let bad_airs = [
        Air {
            density_kg_m3: -0.1,
            ..air
        },
        Air {
            density_kg_m3: f64::NAN,
            ..air
        },
        Air {
            speed_of_sound_mps: -1.0,
            ..air
        },
        Air {
            speed_of_sound_mps: f64::INFINITY,
            ..air
        },
        Air {
            wind_mps: [f64::NAN, 0.0, 0.0],
            ..air
        },
    ];
    for bad_air in &bad_airs {
        assert!(flight_table(900.0, 150.0, bad_air, 100.0, 1000.0).is_empty());
    }
}
