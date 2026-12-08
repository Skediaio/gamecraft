//! Oracles of the projectile flight: the vacuum parabola, published G7 trajectory tables, the
//! standard atmosphere, wind and air density (`docs/design/ballistics.md`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::ballistics::{
    Air, Flight, G1, G7, SUBSTEP_S, advance, advance_by, air_at, air_density_kg_m3,
    drag_coefficient, g7_drag_coefficient, speed_of_sound_mps, wind_at,
};
use gamecraft_sim::{DT, GRAVITY_MPS2, PROJECTILE_SUBSTEPS};
use gamecraft_world::{Environment, STANDARD_TEMPERATURE_C};

#[test]
fn substeps_cut_the_tick() {
    assert!((SUBSTEP_S * f64::from(PROJECTILE_SUBSTEPS) - DT).abs() < 1e-15);
    // A shot at 900 m/s moves at most about 2 m per substep.
    const { assert!(900.0 * SUBSTEP_S <= 2.0) };
}

/// In a vacuum the flight is the closed-form parabola within 1e-6 m over 2 s.
#[test]
fn vacuum_flight_is_the_parabola() {
    let vacuum = Air {
        density_kg_m3: 0.0,
        speed_of_sound_mps: 340.0,
        wind_mps: [0.0; 3],
    };
    let p0 = [3.0, 10.0, -4.0];
    let v0 = [120.0, 250.0, -310.0];
    let mut f = Flight {
        position: p0,
        velocity: v0,
    };
    let steps = (2.0 / SUBSTEP_S).round() as u32;
    let mut worst: f64 = 0.0;
    for n in 1..=steps {
        f = advance(f, 200.0, &vacuum);
        let t = f64::from(n) * SUBSTEP_S;
        let want = [
            p0[0] + v0[0] * t,
            p0[1] + v0[1] * t - 0.5 * GRAVITY_MPS2 * t * t,
            p0[2] + v0[2] * t,
        ];
        for (got, want) in f.position.iter().zip(want) {
            worst = worst.max((got - want).abs());
        }
    }
    assert!(worst < 1e-6, "off the parabola by {worst} m");
    assert!(
        (f.velocity[1] - (v0[1] - GRAVITY_MPS2 * 2.0)).abs() < 1e-9,
        "{:?}",
        f.velocity
    );
}

#[test]
fn the_g7_function_is_the_published_table() {
    // Points straight from the table, and a linear interpolation between two.
    assert_eq!(g7_drag_coefficient(0.0), 0.1198);
    assert_eq!(g7_drag_coefficient(1.0), 0.3803);
    assert_eq!(g7_drag_coefficient(2.0), 0.2980);
    assert!((g7_drag_coefficient(1.0125) - (0.3803 + 0.4015) / 2.0).abs() < 1e-12);
    // Beyond the table it holds its ends; nonsense gives the subsonic value, never a panic.
    assert_eq!(g7_drag_coefficient(9.0), 0.1618);
    assert_eq!(g7_drag_coefficient(-1.0), 0.1198);
    assert_eq!(g7_drag_coefficient(f64::NAN), 0.1198);
    // The same function reads G1, point for point as py-ballisticcalc tabulates it; an empty
    // table is no drag, never a panic.
    assert_eq!(g7_drag_coefficient(2.0), drag_coefficient(&G7, 2.0));
    assert_eq!(drag_coefficient(&G1, 0.0), 0.2629);
    assert_eq!(drag_coefficient(&G1, 1.0), 0.4805);
    assert_eq!(drag_coefficient(&G1, 1.4), 0.6625);
    assert_eq!(drag_coefficient(&G1, 5.0), 0.4988);
    assert!((drag_coefficient(&G1, 1.0125) - (0.4805 + 0.5136) / 2.0).abs() < 1e-12);
    assert_eq!(drag_coefficient(&G1, 9.0), 0.4988);
    assert_eq!(drag_coefficient(&G1, f64::NAN), 0.2629);
    assert_eq!(drag_coefficient(&[], 2.0), 0.0);
}

/// The international standard atmosphere: 1.225 kg/m3 at sea level and 15 degrees, 1.1117 at
/// 1000 m, 0.9093 at 3000 m (with the temperature at y = 0 falling 6.5 degrees per km);
/// colder air is denser. The speed of sound at 15 degrees is 340.3
/// m/s.
#[test]
fn the_standard_atmosphere() {
    assert!((air_density_kg_m3(15.0, 0.0, 0.0) - 1.2250).abs() < 5e-4);
    // At 1000 m above sea level the standard atmosphere is 8.5 degrees warm.
    assert!((air_density_kg_m3(8.5, 1000.0, 0.0) - 1.1117).abs() < 5e-4);
    assert!((air_density_kg_m3(15.0, 0.0, 3000.0) - 0.9093).abs() < 5e-4);
    assert!(air_density_kg_m3(-20.0, 0.0, 0.0) > air_density_kg_m3(40.0, 0.0, 0.0));
    assert!((speed_of_sound_mps(15.0, 0.0) - 340.3).abs() < 0.1);
    // Out of range or absurd heights never give a negative or non-finite density.
    for (t, s, y) in [(15.0, 0.0, 1e6), (15.0, 0.0, -1e6), (-90.0, 11000.0, 1e5)] {
        let rho = air_density_kg_m3(t, s, y);
        assert!(rho.is_finite() && rho >= 0.0, "{rho}");
    }
}

/// The wind blows from `wind_direction_deg`, at `wind_speed_mps` 10 m above the ground and
/// less below (a logarithmic profile); none at the ground.
#[test]
fn wind_direction_and_profile() {
    let env = Environment {
        wind_direction_deg: 270.0, // from the west
        wind_speed_mps: 5.0,
        ..Environment::default()
    };
    let w = wind_at(&env, 10.0);
    assert!(
        (w[0] - 5.0).abs() < 1e-9 && w[1] == 0.0 && w[2].abs() < 1e-9,
        "{w:?}"
    );
    let low = wind_at(&env, 1.5);
    assert!(low[0] > 0.0 && low[0] < 5.0, "{low:?}");
    assert_eq!(wind_at(&env, 0.0), [0.0; 3]);
    let north = Environment {
        wind_direction_deg: 0.0,
        ..env.clone()
    };
    let n = wind_at(&north, 10.0);
    assert!(
        n[2] > 4.99 && n[0].abs() < 1e-9,
        "from the north blows south (+z): {n:?}"
    );
    let air = air_at(&env, Some(0.0), [0.0, 10.0, 0.0]);
    assert!((air.wind_mps[0] - 5.0).abs() < 1e-9);
}

/// One row of the published trajectory table.
struct Row {
    yards: f64,
    velocity_fps: f64,
    time_s: f64,
    path_in: f64,
}

/// The reference projectile: a .308 (7.62 mm) 168 grain bullet with a G7 ballistic coefficient
/// of 0.223 lb/in2 at 2750 ft/s, sight 2 in over the bore, bore raised 4.221 MOA (zero at 100
/// yd), the ICAO standard atmosphere. The rows are the published G7 trajectory of the open
/// py-ballisticcalc test suite (`tests/test_trajectory.py`, `test_path_g7`, LGPL-3.0, values
/// checked by its authors against JBM Ballistics):
/// <https://github.com/o-murphy/py-ballisticcalc/blob/master/tests/test_trajectory.py>.
///
/// Tolerances: time of flight 0.5 %, velocity 1 %, path 0.5 in at 100 yd, 1.5 in at 500 yd and
/// 6 in (0.6 MOA) at 1000 yd. They are not tighter because the reference was computed with a
/// 5 mph quartering wind (we fly without wind), with another integrator and its own constants
/// for the speed of sound and the unit conversions; the drag function is the same table. (Seen
/// when written: 0.3 %, 0.6 % and 1.9 in at 1000 yd.) A wrong drag function, density or BC
/// conversion misses by far more: an error of 10 % in drag moves the 1000 yd path by about
/// 50 in.
const REFERENCE: [Row; 3] = [
    Row {
        yards: 100.0,
        velocity_fps: 2545.0,
        time_s: 0.113,
        path_in: 0.0,
    },
    Row {
        yards: 500.0,
        velocity_fps: 1814.0,
        time_s: 0.672,
        path_in: -56.2,
    },
    Row {
        yards: 1000.0,
        velocity_fps: 1086.0,
        time_s: 1.748,
        path_in: -399.9,
    },
];

const M_PER_YARD: f64 = 0.9144;
const M_PER_INCH: f64 = 0.0254;
const MPS_PER_FPS: f64 = 0.3048;
/// G7 ballistic coefficient lb/in2 to the kg/m2 form of the launcher: 703.0696 * 4 / pi.
const BC_LB_IN2_TO_KG_M2: f64 = 703.069_6 * 4.0 / core::f64::consts::PI;
/// lb/in2 to kg/m2 in the form of the handbooks, a sectional density over a form factor,
/// `m / (i d^2)`: the launcher's form is this times 4 over pi.
const BC_HANDBOOK_KG_M2_PER_LB_IN2: f64 = 703.069_6;

/// A still standard atmosphere (15 C at sea level, no wind).
fn standard_air() -> Environment {
    Environment {
        wind_speed_mps: 0.0,
        temperature_c: STANDARD_TEMPERATURE_C,
        sea_level_m: 0.0,
        ..Environment::default()
    }
}

/// A level shot of `mv` m/s with a G7 coefficient of `bc` kg/m2 from the origin, flown with
/// the engine's substep until it is `range_m` downrange (north): where it is then, how fast
/// it still moves and how long it took, interpolated linearly inside the substep.
fn level_shot_at(mv: f64, bc: f64, range_m: f64) -> ([f64; 3], f64, f64) {
    let env = standard_air();
    let mut f = Flight {
        position: [0.0, 0.0, 0.0],
        velocity: [0.0, 0.0, -mv],
    };
    let mut t = 0.0;
    assert!(
        mv.is_finite() && mv > 0.0,
        "a shot needs a muzzle velocity: {mv}"
    );
    loop {
        let air = air_at(&env, None, f.position);
        let next = advance(f, bc, &air);
        if -next.position[2] >= range_m {
            let k = (range_m + f.position[2]) / (f.position[2] - next.position[2]);
            let speed = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            let at = [
                f.position[0] + k * (next.position[0] - f.position[0]),
                f.position[1] + k * (next.position[1] - f.position[1]),
                f.position[2] + k * (next.position[2] - f.position[2]),
            ];
            return (
                at,
                speed(f.velocity) + k * (speed(next.velocity) - speed(f.velocity)),
                t + k * SUBSTEP_S,
            );
        }
        f = next;
        t += SUBSTEP_S;
        assert!(t < 60.0, "the shot never reached {range_m} m");
    }
}

#[test]
fn drag_matches_a_published_g7_table() {
    use gamecraft_math::{Portable, deg_to_rad};
    let bc = 0.223 * BC_LB_IN2_TO_KG_M2;
    let mv = 2750.0 * MPS_PER_FPS;
    let elevation = deg_to_rad(4.221 / 60.0);
    let (s, c) = elevation.psin_cos();
    let env = Environment {
        wind_speed_mps: 0.0,
        ..Environment::default()
    };
    // Downrange along -z (north), the bore at y = 0, the sight line level at y = 2 in.
    let mut f = Flight {
        position: [0.0, 0.0, 0.0],
        velocity: [0.0, mv * s, -mv * c],
    };
    let mut t = 0.0;
    for row in REFERENCE {
        let range = row.yards * M_PER_YARD;
        loop {
            let air = air_at(&env, None, f.position);
            let next = advance(f, bc, &air);
            if -next.position[2] >= range {
                // Interpolate linearly inside the substep.
                let k = (range + f.position[2]) / (f.position[2] - next.position[2]);
                let time = t + k * SUBSTEP_S;
                let y = f.position[1] + k * (next.position[1] - f.position[1]);
                let speed = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                let v = speed(f.velocity) + k * (speed(next.velocity) - speed(f.velocity));
                let path_in = (y - 2.0 * M_PER_INCH) / M_PER_INCH;
                let v_fps = v / MPS_PER_FPS;
                let path_tol = match row.yards as u32 {
                    100 => 0.5,
                    500 => 1.5,
                    _ => 6.0,
                };
                println!(
                    "{} yd: t {time:.4} s (table {}), v {v_fps:.1} ft/s (table {}), path \
                     {path_in:.2} in (table {})",
                    row.yards, row.time_s, row.velocity_fps, row.path_in
                );
                assert!(
                    (time - row.time_s).abs() <= 0.005 * row.time_s,
                    "{} yd: time {time} vs {}",
                    row.yards,
                    row.time_s
                );
                assert!(
                    (v_fps - row.velocity_fps).abs() <= 0.01 * row.velocity_fps,
                    "{} yd: velocity {v_fps} vs {}",
                    row.yards,
                    row.velocity_fps
                );
                assert!(
                    (path_in - row.path_in).abs() <= path_tol,
                    "{} yd: path {path_in} in vs {}",
                    row.yards,
                    row.path_in
                );
                break;
            }
            f = next;
            t += SUBSTEP_S;
            assert!(t < 5.0, "the reference shot never reached {} yd", row.yards);
        }
    }
}

/// Where a level shot first falls below `speed_mps`: the distance downrange, metres.
fn falls_below(mv: f64, bc: f64, speed_mps: f64) -> f64 {
    let env = standard_air();
    let mut f = Flight {
        position: [0.0, 0.0, 0.0],
        velocity: [0.0, 0.0, -mv],
    };
    let mut t = 0.0;
    let speed = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    loop {
        let next = advance(f, bc, &air_at(&env, None, f.position));
        if speed(next.velocity) < speed_mps {
            let k = (speed(f.velocity) - speed_mps) / (speed(f.velocity) - speed(next.velocity));
            return -(f.position[2] + k * (next.position[2] - f.position[2]));
        }
        f = next;
        t += SUBSTEP_S;
        assert!(t < 60.0, "the shot never falls below {speed_mps} m/s");
    }
}

/// The velocity of the 5.56 mm M855 along its path, against the published trade study between
/// 14.5 and 20 inch barrels (The Firearm Blog, 2016-11-23, *Long Barrel, or Short? The
/// Effectiveness Trade-Off Between 14.5" and 20" Barrels*,
/// <https://www.thefirearmblog.com/blog/2016/11/23/long-barrel-short-fragmentation-threshold-trade-off-14-5-20-barrels/>):
/// with a G7 coefficient of 0.151 lb/in2 it lists, for four muzzle velocities, the range at
/// which the bullet is still going 2,500 ft/s, and where only 1,900 ft/s. Those are the
/// velocities between which it fragments; the engine's flight must put them within 5 m of
/// where the study does. (Seen when written: within 1.3 m.)
#[test]
fn m855_falls_below_two_speeds_where_published() {
    let bc = 0.151 * BC_LB_IN2_TO_KG_M2;
    for (mv_fps, below_2500_at_m, below_1900_at_m) in [
        (3150.0, Some(190.0), Some(391.0)),
        (2950.0, None, Some(335.0)),
        (2920.0, Some(125.0), Some(326.0)),
        (2720.0, None, Some(268.0)),
    ] {
        let mv = mv_fps * MPS_PER_FPS;
        for (fps, published) in [(2500.0, below_2500_at_m), (1900.0, below_1900_at_m)] {
            let Some(published) = published else {
                continue;
            };
            let at = falls_below(mv, bc, fps * MPS_PER_FPS);
            println!("{mv_fps} ft/s: below {fps} ft/s at {at:.1} m (published {published})");
            assert!(
                (at - published).abs() <= 5.0,
                "{mv_fps} ft/s: below {fps} ft/s at {at:.1} m, published {published}"
            );
        }
    }
}

/// The drop of a level bore at 300 m in still standard air, from a published point-mass
/// computation for the two service rounds the zeroing tests use (`docs/design/ballistics.md`,
/// *Flight*): 67.5 cm for the 5.56 mm M855 at 922 m/s and 115 cm for the 7.62x39 M43 at
/// 718 m/s. The margins are twenty times the integrator's error (0.001 cm against a
/// fourth-order Runge-Kutta).
#[test]
fn the_drop_at_300_m_of_two_service_rounds() {
    for (name, mv, bc, want_m, tolerance_m) in [
        ("M855", 922.0, 135.0, 0.675, 0.02),
        ("M43", 718.0, 136.0, 1.150, 0.03),
    ] {
        let (at, speed, time_s) = level_shot_at(mv, bc, 300.0);
        let drop = -at[1];
        println!("{name}: drop {drop:.4} m at 300 m, {speed:.1} m/s after {time_s:.3} s");
        assert!(
            (drop - want_m).abs() <= tolerance_m,
            "{name}: drop {drop:.3} m at 300 m, computed {want_m}"
        );
        assert!(at[0].abs() < 1e-9 && speed > 300.0 && (0.3..0.7).contains(&time_s));
    }
}

/// One shot from the origin towards the north (`-Z`), its bore raised by `pitch_rad`, flown
/// with the engine's own substep by the reference drag function `table` with the coefficient
/// `bc` (kg/m2, in the form of that table's standard projectile), through the engine's standard
/// air at the shot's position, until it is `range_m` downrange: the time of flight, the speed
/// and the height there, interpolated linearly inside the substep.
fn shot_at(
    mv: f64,
    bc: f64,
    table: &[(f64, f64)],
    pitch_rad: f64,
    range_m: f64,
) -> (f64, f64, f64) {
    use gamecraft_math::Portable;
    let (s, c) = pitch_rad.psin_cos();
    let env = standard_air();
    let mut f = Flight {
        position: [0.0, 0.0, 0.0],
        velocity: [0.0, mv * s, -mv * c],
    };
    let mut t = 0.0;
    let speed = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    loop {
        let air = air_at(&env, None, f.position);
        let next = advance_by(f, bc, &air, table);
        if -next.position[2] >= range_m {
            let k = (range_m + f.position[2]) / (f.position[2] - next.position[2]);
            return (
                t + k * SUBSTEP_S,
                speed(f.velocity) + k * (speed(next.velocity) - speed(f.velocity)),
                f.position[1] + k * (next.position[1] - f.position[1]),
            );
        }
        f = next;
        t += SUBSTEP_S;
        assert!(t < 60.0, "the shot never reached {range_m} m");
    }
}

/// A round whose drag was measured, against the engine's G7. The 7.62 mm Ball M80 leaves at
/// 2810 ft/s, and a textbook integrates its flight with the bullet's own zero-yaw drag
/// coefficient, measured in spark-range firings, in the Army Standard Metro atmosphere: the
/// speed left every 100 yd to 600 yd (R. L. McCoy, *Modern Exterior Ballistics*, 2nd edition,
/// Schiffer 1999, chapter 6, Example 6.3, Table 6.7). The same example fits the G7 ballistic
/// coefficient of that bullet over that flight, 0.200 lb/in2 (a form factor of 1.105 over a
/// sectional density of 0.221 lb/in2: its Table 6.11). So the engine, a point mass by G7 with
/// that one coefficient, must leave the table's speeds within 2 %: its law against a measured
/// drag, where the other tables here are other solvers of the same model. (Seen when written:
/// within 0.5 %.) The table's air is 1.6 % thinner than the engine's standard air (Army
/// Standard Metro, 0.0751 lb/ft3, against the ICAO's), which is 0.1 % of a speed at 600 yd.
/// The rows are literals, to the nearest 5 ft/s as the book prints them: the test computes
/// nothing it compares against.
#[test]
fn a_round_of_measured_drag_matches_its_textbook_table() {
    // Table 6.7: the range in yards and the speed left, ft/s.
    const M80_AT_2810_FPS: [(f64, f64); 6] = [
        (100.0, 2590.0),
        (200.0, 2370.0),
        (300.0, 2160.0),
        (400.0, 1960.0),
        (500.0, 1765.0),
        (600.0, 1580.0),
    ];
    let bc = 0.200 * BC_LB_IN2_TO_KG_M2;
    for (yards, table_fps) in M80_AT_2810_FPS {
        let (_, speed_mps, _) = shot_at(2810.0 * MPS_PER_FPS, bc, &G7, 0.0, yards * M_PER_YARD);
        let got_fps = speed_mps / MPS_PER_FPS;
        println!("M80 at {yards} yd: {got_fps:.1} ft/s (table {table_fps})");
        assert!(
            (got_fps - table_fps).abs() <= 0.02 * table_fps,
            "M80 at {yards} yd: {got_fps:.1} ft/s, the table says {table_fps}"
        );
    }
}

/// A G1 round against a published G1 table: the .308 of 168 grain with a G1 coefficient of
/// 0.223 at 2750 ft/s, a sight 2 in over the bore, the bore raised 0.001228 rad, the ICAO
/// atmosphere and a 5 mph wind from 10:30 o'clock, which is not flown here. The rows are
/// `test_path_g1` of py-ballisticcalc 3.1.1's `tests/test_trajectory.py` (LGPL-3.0), literals
/// here:
/// <https://github.com/o-murphy/py-ballisticcalc/blob/v3.1.1/tests/test_trajectory.py>.
/// The engine flies the shot by its own substep with its G1 table: the speed and the time within
/// 2 %, the height over the sight line within the larger of 2 in and 2 % of it. (Seen when
/// written: the speed within 0.9 %, the time within 0.6 %, the height within 11 in at 1000 yd,
/// where the table was computed with the wind and the library's own constants.)
#[test]
fn a_g1_round_matches_a_published_g1_table() {
    // The range in yards, the velocity in ft/s, the time in seconds and the height over the
    // sight line in inches.
    const G1_TABLE: [(f64, f64, f64, f64); 3] = [
        (100.0, 2351.2, 0.118, 0.0),
        (500.0, 1169.1, 0.857, -87.9),
        (1000.0, 776.4, 2.495, -823.9),
    ];
    let bc = 0.223 * BC_LB_IN2_TO_KG_M2;
    for (yards, velocity_fps, time_s, height_in) in G1_TABLE {
        let (time, speed_mps, height_m) =
            shot_at(2750.0 * MPS_PER_FPS, bc, &G1, 0.001_228, yards * M_PER_YARD);
        let (got_fps, got_in) = (
            speed_mps / MPS_PER_FPS,
            (height_m - 2.0 * M_PER_INCH) / M_PER_INCH,
        );
        println!(
            "G1 at {yards} yd: {got_fps:.1} ft/s (table {velocity_fps}), {time:.4} s \
             (table {time_s}), {got_in:.1} in over the sight line (table {height_in})"
        );
        assert!(
            (got_fps - velocity_fps).abs() <= 0.02 * velocity_fps,
            "G1 at {yards} yd: {got_fps:.1} ft/s, the table says {velocity_fps}"
        );
        assert!(
            (time - time_s).abs() <= 0.02 * time_s,
            "G1 at {yards} yd: {time:.4} s, the table says {time_s}"
        );
        assert!(
            (got_in - height_in).abs() <= 2.0_f64.max(0.02 * height_in.abs()),
            "G1 at {yards} yd: {got_in:.1} in over the sight line, the table says {height_in}"
        );
    }
}

/// Two rounds of a public calculator, each a shot a note of 2026-12-07 named: the ballistic
/// trajectory chart of ShootersCalculator.com (read 2026-12-08), the International Standard
/// Atmosphere at sea level (59 F, 29.92 in Hg, 50 % humidity), a level bore (zero range 0 yd,
/// sight height 0) and no wind:
///
/// - G7, 62 gr, a coefficient of 0.151 lb/in2 (the 5.56 mm M855 of McCoy's Table 6.11) at
///   3051 ft/s, which is 930 m/s:
///   <https://shooterscalculator.com/ballistic-trajectory-chart.php?df=G7&bc=0.151&bw=62&vi=3051&zr=0&sh=0&sa=0&ws=0&wa=90&alt=0&tmp=59&bar=29.92&hum=0&cr=600&ss=100>
/// - G1, 168 gr, a coefficient of 0.462 lb/in2 at 2700 ft/s:
///   <https://shooterscalculator.com/ballistic-trajectory-chart.php?df=G1&bc=0.462&bw=168&vi=2700&zr=0&sh=0&sa=0&ws=0&wa=90&alt=0&tmp=59&bar=29.92&hum=0&cr=600&ss=100>
///
/// The speed left and the time of flight at 100 yd steps, as the pages print them (a time to
/// 0.01 s). The engine's flight in its standard air must be within 2 % of every speed and of
/// every time, a time also within half the unit the page prints. (Seen when written: the G7
/// speeds within 1.6 % at 500 yd and the times within 1.4 %, the site's solver losing a little
/// more speed than py-ballisticcalc does on the same shot; the G1 speeds within 0.8 %.) The
/// 300 yd row of the first is the "0.35 s to 300" a note of 2026-12-07 took for 300 m, which
/// is 328 yd: there the round takes 0.39 s (`docs/design/ballistics.md`, *As checked: the
/// drag*).
#[test]
fn two_rounds_match_a_public_calculator() {
    // The range in yards, the speed left in ft/s and the time in seconds, as the page prints.
    const G7_0_151_AT_3051_FPS: [(f64, f64, f64); 5] = [
        (100.0, 2741.0, 0.10),
        (200.0, 2449.0, 0.22),
        (300.0, 2175.0, 0.35),
        (400.0, 1917.0, 0.50),
        (500.0, 1677.0, 0.66),
    ];
    const G1_0_462_AT_2700_FPS: [(f64, f64, f64); 5] = [
        (100.0, 2508.0, 0.12),
        (200.0, 2324.0, 0.24),
        (300.0, 2148.0, 0.37),
        (400.0, 1979.0, 0.52),
        (500.0, 1819.0, 0.68),
    ];
    for (name, table, bc, mv_fps, rows) in [
        (
            "G7 0.151",
            &G7[..],
            0.151 * BC_LB_IN2_TO_KG_M2,
            3051.0,
            &G7_0_151_AT_3051_FPS,
        ),
        (
            "G1 0.462",
            &G1[..],
            0.462 * BC_LB_IN2_TO_KG_M2,
            2700.0,
            &G1_0_462_AT_2700_FPS,
        ),
    ] {
        for (yards, velocity_fps, time_s) in rows.iter().copied() {
            let (time, speed_mps, _) =
                shot_at(mv_fps * MPS_PER_FPS, bc, table, 0.0, yards * M_PER_YARD);
            let got_fps = speed_mps / MPS_PER_FPS;
            println!(
                "{name} at {yards} yd: {got_fps:.1} ft/s (page {velocity_fps}), {time:.4} s \
                 (page {time_s})"
            );
            assert!(
                (got_fps - velocity_fps).abs() <= 0.02 * velocity_fps,
                "{name} at {yards} yd: {got_fps:.1} ft/s, the page says {velocity_fps}"
            );
            assert!(
                (time - time_s).abs() <= 0.02 * time_s + 0.005,
                "{name} at {yards} yd: {time:.4} s, the page says {time_s}"
            );
        }
    }
}

/// Why the tests above are oracles of the law and of the form of the coefficient: the same
/// 62 gr shot would miss its table widely if either were wrong. Its coefficient in the form of
/// the handbooks (703.07 kg/m2 to the lb/in2: mass over the form factor times the square of the
/// calibre), put where the engine's law wants the circle's area (895.2), flies with 27 % more
/// drag: 11 % less speed at 300 yd than the page says. A drag three times as strong, as a note
/// of 2026-12-07 feared, leaves 55 % less. The launcher's form is within 2 %.
#[test]
fn a_wrong_form_of_the_coefficient_or_a_triple_drag_misses_the_table() {
    const AT_300_YD_FPS: f64 = 2175.0;
    let mv = 3051.0 * MPS_PER_FPS;
    let speed_at = |bc: f64| shot_at(mv, bc, &G7, 0.0, 300.0 * M_PER_YARD).1 / MPS_PER_FPS;
    let launcher_form = speed_at(0.151 * BC_LB_IN2_TO_KG_M2);
    let handbook_form = speed_at(0.151 * BC_HANDBOOK_KG_M2_PER_LB_IN2);
    let triple_drag = speed_at(0.151 * BC_LB_IN2_TO_KG_M2 / 3.0);
    println!(
        "62 gr at 300 yd: {launcher_form:.0} ft/s by the launcher's form, {handbook_form:.0} \
         by the handbooks', {triple_drag:.0} with a drag three times as strong \
         (page {AT_300_YD_FPS})"
    );
    assert!(
        (launcher_form - AT_300_YD_FPS).abs() <= 0.02 * AT_300_YD_FPS,
        "{launcher_form:.0} ft/s by the launcher's form, the page says {AT_300_YD_FPS}"
    );
    assert!(
        (handbook_form - AT_300_YD_FPS).abs() >= 0.10 * AT_300_YD_FPS,
        "the handbooks' form in the launcher's law should miss the page by 11 %: \
         {handbook_form:.0}"
    );
    assert!(
        (triple_drag - AT_300_YD_FPS).abs() >= 0.40 * AT_300_YD_FPS,
        "a drag three times as strong should miss the page by 55 %: {triple_drag:.0}"
    );
}
