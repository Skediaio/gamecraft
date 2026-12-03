//! The flight of six service rounds against py-ballisticcalc (`docs/design/ballistics.md`,
//! *Projectiles*): the drop below the bore line, the time of flight, the speed still left and
//! the drift in a crosswind, at 100 m steps to 1000 m; and the zero of a real sight.
//!
//! # The reference
//!
//! `tests/fixtures/ballistics_rounds.json` was made by `tools/ballistics/reference.py` with
//! py-ballisticcalc 3.1.1 (LGPL-3.0: a tool run when the fixture was made; nothing of it is a
//! dependency), its default RK4 engine at an eighth of its default step, the G7 drag function
//! (its `TableG7`, the engine's 84 points, through a cubic spline where the engine interpolates
//! linearly), the ICAO standard atmosphere at sea level (15 C, 1013.25 hPa, dry air), no spin
//! drift and no Coriolis. Each round leaves a bore 0 m under the sight line, raised by the
//! elevation that zeroes it at 100 m (solved by the library, a number of the fixture). The rows
//! give, every 100 m, the drop below the extended bore line, the time of flight and the speed
//! in still air, and the drift of a second run in a 5 m/s crosswind from the left.
//!
//! # The same shots here
//!
//! Every shot is flown by [`substep`], the flight of every projectile of the simulation, north
//! from the origin of a world at sea level, 15 C, without terrain: the engine's own air at the
//! round's position. That air falls with the height above sea level as the library's does (both
//! are the standard atmosphere: exponents 5.25588 and 5.255876, gas constants 287.05 and
//! 287.04 J/(kg K)), so both models meet the same air while the round falls; the library holds
//! its air within 30 ft (9.1 m) of the muzzle's altitude, the engine does not, which is 0.09 %
//! of the density at the edge of that band. For the drift the reference's wind, constant, takes
//! the place of the engine's wind profile (which follows the height above the ground and has no
//! counterpart in the library; `ballistics::wind_at` is tested in `tests/ballistics.rs`): the
//! engine's vector for a wind from the west, which is the left of a shooter facing north.
//!
//! # Tolerances
//!
//! Drop within the larger of 2 cm and 1.5 % of it, time of flight and speed within 0.5 %,
//! drift within the larger of 2 cm and 3 % of it, the path over a sight line within the larger
//! of 1 cm and 1.5 % of it. They are not tighter because the two are not one model: the engine's
//! gravity is 9.81 against the library's 9.80665 m/s2 (0.034 % of the drop), the library's dry
//! standard air is 1.2255 kg/m3 against the engine's 1.2250, and the spline against the straight
//! pieces moves the drag coefficient by 1 to 2 % where the G7 curve bends most (near Mach 1).
//! A wrong drag function, density, BC form or wind misses by far more than that. (Seen when
//! written: the worst error used 11 % of its tolerance, 0.15 m/s of speed at 700 m for the
//! 7.62x39; no drop further than 2.7 cm from the reference, no drift further than 2.2 mm.)

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::GRAVITY_MPS2;
use gamecraft_sim::aim::{ZERO_TOLERANCE_M, Zero};
use gamecraft_sim::ballistics::{
    Flight, SUBSTEP_S, WIND_REFERENCE_HEIGHT_M, advance, air_at, air_density_kg_m3,
    speed_of_sound_mps, wind_at,
};
use gamecraft_sim::combat::substep;
use gamecraft_world::{Environment, Launcher, STANDARD_TEMPERATURE_C};
use serde::Deserialize;

const FIXTURE: &str = include_str!("../fixtures/ballistics_rounds.json");

/// Drop within the larger of this, metres, and [`DROP_SHARE`] of it.
const DROP_M: f64 = 0.02;
const DROP_SHARE: f64 = 0.015;
/// Time of flight and speed within this share.
const FLIGHT_SHARE: f64 = 0.005;
/// Drift within the larger of this, metres, and [`DRIFT_SHARE`] of it.
const DRIFT_M: f64 = 0.02;
const DRIFT_SHARE: f64 = 0.03;
/// The path over a sight line within the larger of this, metres, and [`DROP_SHARE`] of it.
const PATH_M: f64 = 0.01;
/// The engine's air at the muzzle within this share of the library's.
const AIR_SHARE: f64 = 0.001;

// The fixture. Its descriptive fields (the notes, the sources, the library's step check) are
// not read here.

#[derive(Deserialize)]
struct Fixture {
    library: Library,
    conditions: Conditions,
    rounds: Vec<Round>,
    sight_zero: SightZero,
}

#[derive(Deserialize)]
struct Library {
    name: String,
    version: String,
}

#[derive(Deserialize)]
struct Conditions {
    air_density_kg_m3: f64,
    speed_of_sound_mps: f64,
    gravity_mps2: f64,
    crosswind: Crosswind,
}

#[derive(Deserialize)]
struct Crosswind {
    speed_mps: f64,
}

#[derive(Deserialize)]
struct Round {
    id: String,
    name: String,
    muzzle_velocity_mps: f64,
    mass_kg: f64,
    diameter_mm: f64,
    ballistic_coefficient_kg_m2: f64,
    bore_elevation_deg: f64,
    rows: Vec<Row>,
    crosswind_rows: Vec<CrosswindRow>,
}

#[derive(Deserialize)]
struct Row {
    range_m: f64,
    drop_m: f64,
    time_s: f64,
    speed_mps: f64,
}

#[derive(Deserialize)]
struct CrosswindRow {
    range_m: f64,
    drift_m: f64,
}

#[derive(Deserialize)]
struct SightZero {
    round: String,
    sight_height_m: f64,
    zero_m: f64,
    elevation_deg: f64,
    path: Vec<PathPoint>,
}

#[derive(Deserialize)]
struct PathPoint {
    range_m: f64,
    height_m: f64,
}

fn fixture() -> Fixture {
    serde_json::from_str(FIXTURE).expect("the fixture is JSON of the shape this test reads")
}

/// A still standard atmosphere at sea level, without terrain.
fn still_standard_air() -> Environment {
    Environment {
        wind_speed_mps: 0.0,
        temperature_c: STANDARD_TEMPERATURE_C,
        sea_level_m: 0.0,
        ..Environment::default()
    }
}

/// The reference's crosswind as the engine names it: `speed_mps` from the west (270 degrees),
/// so towards the east, which is the right of a shooter facing north. The engine's vector at
/// its reference height, where its profile gives the full speed.
fn crosswind(speed_mps: f64) -> [f64; 3] {
    let env = Environment {
        wind_direction_deg: 270.0,
        wind_speed_mps: speed_mps,
        ..Environment::default()
    };
    let wind = wind_at(&env, WIND_REFERENCE_HEIGHT_M);
    assert!(
        (wind[0] - speed_mps).abs() < 1e-9 && wind[1] == 0.0 && wind[2].abs() < 1e-9,
        "{wind:?}"
    );
    wind
}

fn speed(velocity: [f64; 3]) -> f64 {
    (velocity[0] * velocity[0] + velocity[1] * velocity[1] + velocity[2] * velocity[2]).sqrt()
}

/// Where a shot is at a range downrange.
struct Sample {
    position: [f64; 3],
    speed_mps: f64,
    time_s: f64,
}

/// One shot flown north by the simulation's own substep through the air of its environment at
/// its position, without terrain. `wind` is `None` in still air: the flight is then [`substep`]
/// itself, step for step. `Some` puts the reference's constant wind in place of the engine's
/// wind profile; the rest of the air stays the engine's.
struct Shot {
    env: Environment,
    wind: Option<[f64; 3]>,
    flight: Flight,
    ballistic_coefficient: f64,
    time_s: f64,
}

impl Shot {
    fn start(
        env: &Environment,
        wind: Option<[f64; 3]>,
        position: [f64; 3],
        velocity: [f64; 3],
        ballistic_coefficient: f64,
    ) -> Shot {
        Shot {
            env: env.clone(),
            wind,
            flight: Flight { position, velocity },
            ballistic_coefficient,
            time_s: 0.0,
        }
    }

    fn step(&self) -> Flight {
        match self.wind {
            None => substep(&self.env, None, self.flight, self.ballistic_coefficient),
            Some(wind) => {
                let mut air = air_at(&self.env, None, self.flight.position);
                air.wind_mps = wind;
                advance(self.flight, self.ballistic_coefficient, &air)
            }
        }
    }

    /// The shot at `range_m` downrange (north): interpolated linearly inside the substep that
    /// gets there (as `tests/ballistics.rs` does). The ranges asked of one shot increase.
    fn at(&mut self, range_m: f64) -> Sample {
        assert!(
            -self.flight.position[2] < range_m,
            "the shot is already past {range_m} m"
        );
        loop {
            let from = self.flight;
            let next = self.step();
            if -next.position[2] >= range_m {
                let k = (range_m + from.position[2]) / (from.position[2] - next.position[2]);
                let lerp = |a: f64, b: f64| a + k * (b - a);
                let [fx, fy, fz] = from.position;
                let [nx, ny, nz] = next.position;
                return Sample {
                    position: [lerp(fx, nx), lerp(fy, ny), lerp(fz, nz)],
                    speed_mps: lerp(speed(from.velocity), speed(next.velocity)),
                    time_s: self.time_s + k * SUBSTEP_S,
                };
            }
            self.flight = next;
            self.time_s += SUBSTEP_S;
            assert!(self.time_s < 60.0, "the shot never reached {range_m} m");
        }
    }
}

/// The worst error of one quantity over every round and row: the share of its tolerance used,
/// the difference itself, and where.
#[derive(Clone, Copy)]
struct Worst {
    used: f64,
    difference: f64,
    at: (usize, f64),
}

impl Worst {
    const NONE: Worst = Worst {
        used: 0.0,
        difference: 0.0,
        at: (0, 0.0),
    };

    fn note(&mut self, difference: f64, tolerance: f64, round: usize, range_m: f64) {
        let used = difference / tolerance;
        if used > self.used {
            *self = Worst {
                used,
                difference,
                at: (round, range_m),
            };
        }
    }
}

/// Whether the engine's `got` is within `tolerance` of the reference's `want`, and how far
/// apart they are.
fn within(got: f64, want: f64, tolerance: f64) -> (f64, bool) {
    let difference = (got - want).abs();
    (difference, difference <= tolerance)
}

/// The message of a comparison that is off, with its numbers.
fn off(
    what: &str,
    id: &str,
    range_m: f64,
    got: f64,
    want: f64,
    difference: f64,
    tolerance: f64,
) -> String {
    format!(
        "{id} at {range_m} m: {what} {got:.4} against the reference's {want:.4} (off by \
         {difference:.4}, allowed {tolerance:.4})"
    )
}

fn drop_tolerance(drop_m: f64) -> f64 {
    DROP_M.max(DROP_SHARE * drop_m.abs())
}

fn drift_tolerance(drift_m: f64) -> f64 {
    DRIFT_M.max(DRIFT_SHARE * drift_m.abs())
}

fn path_tolerance(height_m: f64) -> f64 {
    PATH_M.max(DROP_SHARE * height_m.abs())
}

/// The launcher of the fixture's round `id`, as a pack carries it.
fn launcher(fixture: &Fixture, id: &str) -> Launcher {
    let Some(round) = fixture.rounds.iter().find(|round| round.id == id) else {
        panic!("the fixture has no round {id}");
    };
    Launcher {
        muzzle_velocity_mps: round.muzzle_velocity_mps,
        mass_kg: round.mass_kg,
        ballistic_coefficient: round.ballistic_coefficient_kg_m2,
        diameter_mm: Some(round.diameter_mm),
        ..Launcher::default()
    }
}

#[test]
fn six_rounds_fly_as_py_ballisticcalc_computes() {
    let fixture = fixture();
    assert_eq!(
        fixture.library.name, "py-ballisticcalc",
        "the fixture names the library that made it"
    );
    assert!(!fixture.library.version.is_empty());

    // The air the engine puts at the muzzle against the library's.
    let conditions = &fixture.conditions;
    let density = air_density_kg_m3(STANDARD_TEMPERATURE_C, 0.0, 0.0);
    let sound = speed_of_sound_mps(STANDARD_TEMPERATURE_C, 0.0);
    println!(
        "air at the muzzle: {density:.5} kg/m3 against the library's {} ({:+.4} %); speed of \
         sound {sound:.4} m/s against {} ({:+.5} %); gravity {GRAVITY_MPS2} against {} ({:+.4} %)",
        conditions.air_density_kg_m3,
        100.0 * (density / conditions.air_density_kg_m3 - 1.0),
        conditions.speed_of_sound_mps,
        100.0 * (sound / conditions.speed_of_sound_mps - 1.0),
        conditions.gravity_mps2,
        100.0 * (GRAVITY_MPS2 / conditions.gravity_mps2 - 1.0),
    );
    assert!(
        (density / conditions.air_density_kg_m3 - 1.0).abs() < AIR_SHARE,
        "air density {density} kg/m3 against the library's {}",
        conditions.air_density_kg_m3
    );
    assert!(
        (sound / conditions.speed_of_sound_mps - 1.0).abs() < AIR_SHARE,
        "speed of sound {sound} m/s against the library's {}",
        conditions.speed_of_sound_mps
    );

    let env = still_standard_air();
    let wind = crosswind(conditions.crosswind.speed_mps);
    let (mut worst_drop, mut worst_time, mut worst_speed, mut worst_drift) =
        (Worst::NONE, Worst::NONE, Worst::NONE, Worst::NONE);
    // Every comparison that is off; the test fails with all of them at once.
    let mut problems: Vec<String> = Vec::new();
    println!(
        "\nEvery shot north, the bore at the origin raised by the fixture's elevation. \
         {} m/s crosswind from the left for the drift.",
        conditions.crosswind.speed_mps
    );
    for (index, round) in fixture.rounds.iter().enumerate() {
        let elevation = deg_to_rad(round.bore_elevation_deg);
        let (sin, cos) = elevation.psin_cos();
        let velocity = [
            0.0,
            round.muzzle_velocity_mps * sin,
            -round.muzzle_velocity_mps * cos,
        ];
        let bc = round.ballistic_coefficient_kg_m2;
        let mut still = Shot::start(&env, None, [0.0, 0.0, 0.0], velocity, bc);
        let mut windy = Shot::start(&env, Some(wind), [0.0, 0.0, 0.0], velocity, bc);
        println!(
            "\n{}: {} m/s, G7 {} kg/m2, bore {:.6} degrees up",
            round.name, round.muzzle_velocity_mps, bc, round.bore_elevation_deg
        );
        println!(
            "  range     drop m: engine reference      time s: engine reference     speed m/s: \
             engine reference    drift m: engine reference"
        );
        assert_eq!(
            round.rows.len(),
            round.crosswind_rows.len(),
            "{}: as many crosswind rows as rows",
            round.id
        );
        let mut previous_m = 0.0;
        for (row, crosswind_row) in round.rows.iter().zip(&round.crosswind_rows) {
            assert_eq!(
                row.range_m, crosswind_row.range_m,
                "{}: rows by range",
                round.id
            );
            assert!(
                row.range_m > previous_m,
                "{}: rows in increasing range",
                round.id
            );
            previous_m = row.range_m;
            let range_m = row.range_m;

            let still_at = still.at(range_m);
            assert!(
                still_at.position[0].abs() < 1e-9,
                "{}: still air flies straight north, {:?}",
                round.id,
                still_at.position
            );
            // Below the extended bore line: the bore line is this far up at this range.
            let drop = range_m * elevation.ptan() - still_at.position[1];
            let tolerance = drop_tolerance(row.drop_m);
            let (difference, ok) = within(drop, row.drop_m, tolerance);
            worst_drop.note(difference, tolerance, index, range_m);
            if !ok {
                problems.push(off(
                    "drop, m", &round.id, range_m, drop, row.drop_m, difference, tolerance,
                ));
            }

            let tolerance = FLIGHT_SHARE * row.time_s;
            let (difference, ok) = within(still_at.time_s, row.time_s, tolerance);
            worst_time.note(difference, tolerance, index, range_m);
            if !ok {
                problems.push(off(
                    "time of flight, s",
                    &round.id,
                    range_m,
                    still_at.time_s,
                    row.time_s,
                    difference,
                    tolerance,
                ));
            }

            let tolerance = FLIGHT_SHARE * row.speed_mps;
            let (difference, ok) = within(still_at.speed_mps, row.speed_mps, tolerance);
            worst_speed.note(difference, tolerance, index, range_m);
            if !ok {
                problems.push(off(
                    "speed, m/s",
                    &round.id,
                    range_m,
                    still_at.speed_mps,
                    row.speed_mps,
                    difference,
                    tolerance,
                ));
            }

            let windy_at = windy.at(range_m);
            let drift = windy_at.position[0];
            let tolerance = drift_tolerance(crosswind_row.drift_m);
            let (difference, ok) = within(drift, crosswind_row.drift_m, tolerance);
            worst_drift.note(difference, tolerance, index, range_m);
            if !ok {
                problems.push(off(
                    "drift, m",
                    &round.id,
                    range_m,
                    drift,
                    crosswind_row.drift_m,
                    difference,
                    tolerance,
                ));
            }

            println!(
                "  {range_m:5.0}  {drop:12.4} {:10.4}    {:16.4} {:9.4}    {:19.2} {:13.2}   \
                 {drift:11.4} {:10.4}",
                row.drop_m,
                still_at.time_s,
                row.time_s,
                still_at.speed_mps,
                row.speed_mps,
                crosswind_row.drift_m
            );
        }
    }

    let place = |worst: &Worst| {
        let (index, range_m) = worst.at;
        format!(
            "{} at {range_m} m",
            fixture
                .rounds
                .get(index)
                .map_or("?", |round| round.id.as_str())
        )
    };
    for (what, worst) in [
        ("drop", &worst_drop),
        ("time of flight", &worst_time),
        ("speed", &worst_speed),
        ("drift", &worst_drift),
    ] {
        println!(
            "worst {what}: {:.4} % of its tolerance used ({:.5} off) at {}",
            100.0 * worst.used,
            worst.difference,
            place(worst)
        );
    }
    assert!(
        problems.is_empty(),
        "{} comparisons off:\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

#[test]
fn a_sight_zeroed_at_100_m_crosses_its_sight_line_there() {
    let fixture = fixture();
    let zero = &fixture.sight_zero;
    // An M4-like launcher: the round of the fixture with its sight 6.5 cm over the bore,
    // zeroed at 100 m.
    let launcher = Launcher {
        sight_height_m: Some(zero.sight_height_m),
        zero_m: Some(zero.zero_m),
        ..launcher(&fixture, &zero.round)
    };
    let Some(zeroed) = Zero::of(&launcher) else {
        panic!("a launcher with a zero_m has a zero");
    };
    let elevation = zeroed.elevation_deg();
    let rad = deg_to_rad(elevation);
    let (sin, cos) = rad.psin_cos();
    // The sight line level through the origin, the bore under it, raised by the elevation.
    let mut shot = Shot::start(
        &still_standard_air(),
        None,
        [0.0, -zero.sight_height_m, 0.0],
        [
            0.0,
            launcher.muzzle_velocity_mps * sin,
            -launcher.muzzle_velocity_mps * cos,
        ],
        launcher.ballistic_coefficient,
    );
    let at = shot.at(zero.zero_m);
    let over = at.position[1];
    println!(
        "{} with a sight {} m over the bore, zeroed at {} m: elevation {elevation:.6} degrees \
         ({} minutes); {} m over the sight line at {} m",
        zero.round,
        zero.sight_height_m,
        zero.zero_m,
        elevation * 60.0,
        over,
        zero.zero_m
    );
    assert!(
        over.abs() <= PATH_M,
        "{} m over the sight line at {} m, zeroed there: {elevation:.6} degrees",
        over,
        zero.zero_m
    );

    // The elevation against the library's for the same sight and zero: the engine solves until
    // a trial passes within ZERO_TOLERANCE_M of the sight line at the zero, the library to
    // 0.0015 mm, and the two flights may differ by DROP_SHARE of the drop there.
    let Some(row) = fixture
        .rounds
        .iter()
        .find(|round| round.id == zero.round)
        .and_then(|round| round.rows.first())
    else {
        panic!("the fixture has no row at 100 m for {}", zero.round);
    };
    assert_eq!(row.range_m, zero.zero_m, "the first row is at the zero");
    let allowed = (ZERO_TOLERANCE_M + DROP_SHARE * row.drop_m) / zero.zero_m;
    let library = deg_to_rad(zero.elevation_deg);
    let difference = (rad - library).abs();
    println!(
        "elevation against the library's {:.6} degrees: off {:.4} mrad, allowed {:.4}",
        zero.elevation_deg,
        1e3 * difference,
        1e3 * allowed
    );
    assert!(
        difference <= allowed,
        "elevation {elevation:.6} degrees against the library's {}",
        zero.elevation_deg
    );
}

#[test]
fn the_path_over_a_zeroed_sight_is_the_library_s_path() {
    let fixture = fixture();
    let zero = &fixture.sight_zero;
    let launcher = launcher(&fixture, &zero.round);
    let (sin, cos) = deg_to_rad(zero.elevation_deg).psin_cos();
    // With the library's elevation, so that only the flights are compared.
    let mut shot = Shot::start(
        &still_standard_air(),
        None,
        [0.0, -zero.sight_height_m, 0.0],
        [
            0.0,
            launcher.muzzle_velocity_mps * sin,
            -launcher.muzzle_velocity_mps * cos,
        ],
        launcher.ballistic_coefficient,
    );
    println!(
        "{}: the path over a sight line {} m over the bore, bore {:.6} degrees up",
        zero.round, zero.sight_height_m, zero.elevation_deg
    );
    let mut problems: Vec<String> = Vec::new();
    for point in &zero.path {
        let height = shot.at(point.range_m).position[1];
        let tolerance = path_tolerance(point.height_m);
        let (difference, ok) = within(height, point.height_m, tolerance);
        println!(
            "  {:5.0} m: {height:+.4} m over the sight line against {:+.4} (off {difference:.4}, \
             allowed {tolerance:.4})",
            point.range_m, point.height_m
        );
        if !ok {
            problems.push(off(
                "m over the sight line",
                &zero.round,
                point.range_m,
                height,
                point.height_m,
                difference,
                tolerance,
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "{} points of the path off:\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}
