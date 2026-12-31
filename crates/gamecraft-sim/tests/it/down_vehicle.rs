//! A vehicle that meets a body that is down (2026-12-31; `docs/design/
//! death.md`, *A body that is down and a vehicle*). A game drove a five-tonne vehicle over a
//! man who was down, on .50 and .53, and met two faults of one kind. Without a `collapse`
//! block the man was carried 70 m ahead of the bumper: the pass after the bodies moved makes
//! room for a solid that came onto a character's circle ([`gamecraft_sim::motion`],
//! `Surroundings::after_bodies`), and the circle of a body that lies is tested where its feet
//! are. With the wheels of one side over a man who lies across the road the car rolled onto
//! its roof at 8.4 m/s: its middle rose 1.7 m, because the cast of a wheel met the capsule of
//! the lying body, 0.6 m up, as it meets the ground.
//!
//! Wanted: the vehicle rides over or past the body with no bump at all, its line does not
//! turn by it, the body stays about where it lay and is not carried along, and the car stays on its
//! wheels; a standing man meets what he met (`noseslip.rs` keeps its oracle). The oracle
//! here: a straight drive over a body at 5, 15 and 25 m/s, left and right alike, along the
//! road and across it, with and without `collapse`, a car of 1.2 and one of 5 tonnes; the
//! heading, the speed, the middle's height and the tilt against the same drive with nobody on
//! the road; two peers step the drive alike over a rollback. And what a run-over costs a body
//! that is down and alive: nothing, for no rule of it exists.
//!
//! [`measure_what_meets_what`] prints, for the report, which collider met which: the wheels'
//! casts, the hull and the lying body, tick by tick where the car reaches the body.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::wrap_deg_signed;
use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Incapacitation, Shape, ShapeKind, Terrain,
    TerrainSource, Wheel, World,
};

/// The hull of the car of `noseslip.rs`: a box 1.8 x 0.6 x 4 m, its underside 0.35 m over
/// the ground.
const HULL: [f64; 3] = [1.8, 0.6, 4.0];
/// A default character's circle, and the radius of the capsule a body that lies is met by.
const RADIUS: f64 = 0.3;
/// Where the car stands: the origin, facing -z, so it drives towards -z.
const CAR_AT: [f64; 3] = [0.0, 0.65, 0.0];
/// How far ahead of the car's nose the body's feet lie.
const AHEAD_M: f64 = 6.0;
/// How far the car's middle rises or drops over the drive against the same drive with nobody
/// on the road, at most: no bump at all leaves the springs' own noise.
const BUMP_MAX_M: f64 = 0.02;
/// How far the car's line may turn, degrees.
const HEADING_MAX_DEG: f64 = 1.0;
/// What the body may cost the car of its speed against the same drive without it, m/s.
const SPEED_LOSS_MAX_MPS: f64 = 0.1;
/// How far the car may roll or pitch over the drive, degrees: it stays on its wheels.
const TILT_MAX_DEG: f64 = 5.0;
/// How far the body may be moved from where it lay, metres: dragged a little, never carried.
const MOVED_MAX_M: f64 = 0.5;

/// A plain of 512 m: at 25 m/s the car travels 20 m in the ticks a drive takes.
fn plain() -> World {
    let mut world = World::new("the body in the road", 2026_1231);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

/// Dead at once at 0 health: no incapacitation.
fn dead_health() -> Health {
    Health {
        max: 100.0,
        current: 0.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

/// Down and alive at 0 health: an `incapacitation` block whose clock runs five minutes.
fn down_alive_health() -> Health {
    Health {
        max: 100.0,
        current: 0.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: Some(Incapacitation {
            enabled: true,
            bleed_out_s: 300.0,
            revive_health: 0.3,
            die_above_damage: None,
        }),
    }
}

/// What kind of body lies in the road.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Dead, without a `collapse` block: on its left side, its head 1.8 m to the left of its
    /// feet, its capsule 0.6 m up.
    Down,
    /// Down and alive, without a `collapse` block: as `Down`, on a clock.
    DownAlive,
    /// Dead, with a `collapse` block: it falls into the engine's box, 0.25 m thick.
    Collapse,
}

/// The car of `noseslip.rs`, of `mass_kg`, its wheels `track_m` apart: a hull box on four
/// wheels of the component's defaults, at `CAR_AT`, facing -z.
fn car(world: &mut World, mass_kg: f64, track_m: f64) -> EntityId {
    let half = 0.5 * track_m;
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: HULL,
                    ..Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(mass_kg)),
                Component::Vehicle(gamecraft_world::Vehicle {
                    wheels: vec![
                        Wheel {
                            steer: true,
                            ..Wheel::at([-half, 0.0, -1.3])
                        },
                        Wheel {
                            steer: true,
                            ..Wheel::at([half, 0.0, -1.3])
                        },
                        Wheel {
                            drive: true,
                            ..Wheel::at([-half, 0.0, 1.3])
                        },
                        Wheel {
                            drive: true,
                            ..Wheel::at([half, 0.0, 1.3])
                        },
                    ],
                    ..gamecraft_world::Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A man who is down from the first tick, his feet at `feet`, facing `yaw_deg`, of the
/// `kind` ([`Kind`]).
fn man_down(world: &mut World, feet: [f64; 3], yaw_deg: f64, kind: Kind) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Man".into(),
            position: feet,
            rotation_y_deg: yaw_deg,
            components: vec![
                Component::Character(if kind == Kind::Collapse {
                    Character::falling()
                } else {
                    Character::default()
                }),
                Component::Health(if kind == Kind::DownAlive {
                    down_alive_health()
                } else {
                    dead_health()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Where a body lies in the road.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lay {
    /// Its feet: x beside the car's centre line, z ahead of its nose.
    feet: [f64; 2],
    /// Its facing: along the road or across it.
    yaw_deg: f64,
    /// What kind of body.
    kind: Kind,
}

impl Lay {
    /// A body lying along the road, `side` metres beside the centre line (negative: the car's
    /// left), its length along z.
    fn along(side: f64, kind: Kind) -> Lay {
        // Facing +x, its head lies 1.8 m towards -z from its feet: along the road.
        Lay {
            feet: [side, CAR_AT[2] - AHEAD_M],
            yaw_deg: 90.0,
            kind,
        }
    }

    /// A body lying across the road, its feet `side` metres beside the centre line and its
    /// head towards it (`side` negative: the car's left, the body under its left wheels).
    fn across(side: f64, kind: Kind) -> Lay {
        // Facing +z, its head lies 1.8 m towards +x from its feet: across the road.
        let yaw_deg = if side < 0.0 { 180.0 } else { 0.0 };
        Lay {
            feet: [side, CAR_AT[2] - AHEAD_M],
            yaw_deg,
            kind,
        }
    }

    fn name(&self) -> String {
        let kind = match self.kind {
            Kind::Down => "down pose",
            Kind::DownAlive => "down and alive",
            Kind::Collapse => "collapse",
        };
        let how = if self.yaw_deg == 90.0 {
            "along"
        } else {
            "across"
        };
        format!("{how} at x {}, yaw {}, {kind}", self.feet[0], self.yaw_deg)
    }
}

/// One drive: what was read every tick.
struct Drive {
    sim: Sim,
    car: EntityId,
    body: Option<EntityId>,
    /// The body's feet where it lay when the car was launched.
    lay: Option<[f64; 3]>,
    yaw0: f64,
    /// The car's middle height and its speed, per tick.
    middle: Vec<f64>,
    speed: Vec<f64>,
    /// The most it rolled or pitched, per tick, degrees.
    tilt: Vec<f64>,
    /// The ticks any wheel stood on the body.
    on_body: usize,
    /// The most any wheel was compressed, and the most any spring gave.
    most_compression: f64,
    most_force: f64,
    /// The events of the drive, by name: what the run-over said of the body and of the car.
    events: Vec<String>,
}

/// The car of `mass_kg` and `track_m` launched at `speed_mps` down the road, with the body
/// `lay` on it or nobody, and driven for `ticks` ticks. The car settles on its springs first,
/// and a body with a `collapse` block comes to rest first. With `trace`, every tick while
/// the car is within 3 m of the body prints what each wheel's cast met.
fn drive(
    mass_kg: f64,
    track_m: f64,
    speed_mps: f64,
    lay: Option<Lay>,
    ticks: usize,
    trace: bool,
) -> Drive {
    let mut world = plain();
    let car = car(&mut world, mass_kg, track_m);
    let body = lay.map(|lay| {
        man_down(
            &mut world,
            [lay.feet[0], 0.0, lay.feet[1]],
            lay.yaw_deg,
            lay.kind,
        )
    });
    let mut sim = Sim::new(world).unwrap();
    sim.step(90);
    if lay.is_some_and(|lay| lay.kind == Kind::Collapse) {
        let who = body.unwrap();
        let mut rested = false;
        for _ in 0..600 {
            if sim
                .fallen(who)
                .is_some_and(|f| f.stage == FallStage::Resting)
            {
                rested = true;
                break;
            }
            sim.step(1);
        }
        assert!(rested, "the body never came to rest");
    }
    let lay_at = body.map(|who| sim.world().entity(who).unwrap().position);
    let yaw0 = sim.world().entity(car).unwrap().rotation_y_deg;
    let _ = sim.take_events();
    sim.set_body_velocity(car, [0.0, 0.0, -speed_mps], [0.0; 3])
        .unwrap();
    let mut out = Drive {
        sim,
        car,
        body,
        lay: lay_at,
        yaw0,
        middle: Vec::with_capacity(ticks),
        speed: Vec::with_capacity(ticks),
        tilt: Vec::with_capacity(ticks),
        on_body: 0,
        most_compression: 0.0,
        most_force: 0.0,
        events: Vec::new(),
    };
    for tick in 1..=ticks {
        out.sim.step(1);
        out.events.extend(
            out.sim
                .take_events()
                .into_iter()
                .map(|e| e.kind.name().to_owned()),
        );
        let entity = out.sim.world().entity(car).unwrap();
        let state = out.sim.vehicle(car).unwrap();
        out.middle.push(entity.position[1]);
        out.speed.push(state.speed_mps);
        out.tilt
            .push(entity.roll_deg.abs().max(entity.pitch_deg.abs()));
        for wheel in &state.wheels {
            if let Some(who) = out.body
                && wheel.on == Some(who)
            {
                out.on_body += 1;
            }
            out.most_compression = out.most_compression.max(wheel.compression_m);
            out.most_force = out.most_force.max(wheel.force_n);
        }
        if trace && let (Some(who), Some(lay_at)) = (out.body, out.lay) {
            let car_at = entity.position;
            if (car_at[2] - lay_at[2]).abs() <= 3.0 {
                let now = out.sim.world().entity(who).unwrap().position;
                let wheels: Vec<String> = state
                    .wheels
                    .iter()
                    .map(|w| {
                        format!(
                            "{}{:?}",
                            if w.on == Some(who) {
                                "BODY "
                            } else if w.contact {
                                ""
                            } else {
                                "air "
                            },
                            w.compression_m
                        )
                    })
                    .collect();
                eprintln!(
                    "tick {tick}: car ({:.3}, {:.3}, {:.3}) {:?} m/s roll {:.1} pitch {:.1}; \
                     body ({:.3}, {:.3}, {:.3}); wheels (compression m): {}",
                    car_at[0],
                    car_at[1],
                    car_at[2],
                    state.speed_mps,
                    entity.roll_deg,
                    entity.pitch_deg,
                    now[0],
                    now[1],
                    now[2],
                    wheels.join(" ")
                );
            }
        }
    }
    out
}

/// How many ticks a drive at `speed_mps` takes: past the body and 8 m on, and two seconds
/// for the car to settle after it.
fn ticks_for(speed_mps: f64) -> usize {
    ((AHEAD_M + 2.0 + 8.0) / (speed_mps * DT)) as usize + 120
}

/// What a drive cost: the body's move, the car's heading, its bump, its tilt and its speed
/// against `control`, the same drive with nobody on the road.
#[derive(Debug)]
struct Cost {
    moved_m: f64,
    heading_deg: f64,
    bump_m: f64,
    tilt_deg: f64,
    speed_lost_mps: f64,
    on_body: usize,
}

fn cost(drive: &Drive, control: &Drive) -> Cost {
    let n = drive.middle.len().min(control.middle.len());
    let bump = (0..n)
        .map(|i| (drive.middle[i] - control.middle[i]).abs())
        .fold(0.0, f64::max);
    let speed_lost = (0..n)
        .map(|i| control.speed[i] - drive.speed[i])
        .fold(0.0, f64::max);
    let entity = drive.sim.world().entity(drive.car).unwrap();
    let moved = drive
        .body
        .map(|who| {
            let now = drive.sim.world().entity(who).unwrap().position;
            let was = drive.lay.unwrap();
            let (dx, dz) = (now[0] - was[0], now[2] - was[2]);
            (dx * dx + dz * dz).sqrt()
        })
        .unwrap_or(0.0);
    Cost {
        moved_m: moved,
        heading_deg: wrap_deg_signed(entity.rotation_y_deg - drive.yaw0).abs(),
        bump_m: bump,
        tilt_deg: drive.tilt.iter().copied().fold(0.0, f64::max),
        speed_lost_mps: speed_lost,
        on_body: drive.on_body,
    }
}

/// The drives the oracle takes: left and right alike, along the road and across it, with
/// the wheels of one side over the body and with its feet end only.
fn lays() -> Vec<Lay> {
    let mut out = Vec::new();
    for kind in [Kind::Down, Kind::Collapse] {
        for side in [-1.0, 1.0] {
            out.push(Lay::along(0.4 * side, kind));
            out.push(Lay::across(1.9 * side, kind));
            out.push(Lay::across(1.0 * side, kind));
        }
    }
    out
}

fn cars() -> [(f64, f64, &'static str); 2] {
    [
        (1200.0, 1.6, "the car of 1.2 t"),
        (5000.0, 1.86, "the car of 5 t"),
    ]
}

/// Every fault of a drive, as sentences; none when the oracle holds.
fn faults(cost: &Cost) -> Vec<String> {
    let mut out = Vec::new();
    if cost.moved_m > MOVED_MAX_M {
        out.push(format!(
            "the body moved {:.3} m, at most {MOVED_MAX_M}",
            cost.moved_m
        ));
    }
    if cost.heading_deg > HEADING_MAX_DEG {
        out.push(format!(
            "the car turned {:.2} degrees, at most {HEADING_MAX_DEG}",
            cost.heading_deg
        ));
    }
    if cost.bump_m > BUMP_MAX_M {
        out.push(format!(
            "the car's middle rose or dropped {:.3} m, at most {BUMP_MAX_M}",
            cost.bump_m
        ));
    }
    if cost.tilt_deg > TILT_MAX_DEG {
        out.push(format!(
            "the car tilted {:.1} degrees, at most {TILT_MAX_DEG}: it did not stay on its wheels",
            cost.tilt_deg
        ));
    }
    if cost.speed_lost_mps > SPEED_LOSS_MAX_MPS {
        out.push(format!(
            "the car lost {:.3} m/s, at most {SPEED_LOSS_MAX_MPS}",
            cost.speed_lost_mps
        ));
    }
    if cost.on_body > 0 {
        out.push(format!(
            "a wheel stood on the body in {} casts",
            cost.on_body
        ));
    }
    out
}

/// The oracle: a car drives straight over a body that is down, along the road and across it,
/// with the wheels of one side over it and past it, at 5, 15 and 25 m/s, with a `collapse`
/// block and without one, of 1.2 and of 5 tonnes. The body stays where it lay, the car keeps
/// its line and its speed, rises by nothing over the drive with nobody on the road, stays on
/// its wheels, and no wheel's cast meets the body. Before 2026-12-31 the body without the
/// block was carried ahead of the bumper, and a car with the wheels of one side over it
/// rolled onto its roof.
#[test]
fn a_car_drives_over_a_body_that_is_down_and_stays_on_its_wheels() {
    let mut red = Vec::new();
    let mut lines = Vec::new();
    let mut drives = 0;
    for (mass_kg, track_m, what) in cars() {
        for speed_mps in [5.0, 15.0, 25.0] {
            let ticks = ticks_for(speed_mps);
            let control = drive(mass_kg, track_m, speed_mps, None, ticks, false);
            for lay in lays() {
                drives += 1;
                let run = drive(mass_kg, track_m, speed_mps, Some(lay), ticks, false);
                let cost = cost(&run, &control);
                lines.push(format!(
                    "{what} at {speed_mps} m/s, {}: moved {:.3} m, heading {:.2} deg, bump \
                     {:.3} m, tilt {:.1} deg, speed lost {:.3} m/s, on the body {}; the spring \
                     most compressed {:.3} m of {:?} at rest, most force {:.0} N",
                    lay.name(),
                    cost.moved_m,
                    cost.heading_deg,
                    cost.bump_m,
                    cost.tilt_deg,
                    cost.speed_lost_mps,
                    cost.on_body,
                    run.most_compression,
                    control.most_compression,
                    run.most_force,
                ));
                let found = faults(&cost);
                if !found.is_empty() {
                    red.push(format!(
                        "{what} at {speed_mps} m/s, {}: {}",
                        lay.name(),
                        found.join("; ")
                    ));
                }
            }
        }
    }
    eprintln!("{}", lines.join("\n"));
    assert!(
        red.is_empty(),
        "{} of {drives} drives red:\n{}",
        red.len(),
        red.join("\n")
    );
}

/// Two peers step the same drive alike, tick for tick, and a peer that rolls back to before
/// the car was launched and steps again ends on the other's hash: nothing of the body in the
/// road is a host's own.
#[test]
fn two_peers_step_a_drive_over_a_body_alike_over_a_rollback() {
    for lay in [
        Lay::across(-1.9, Kind::Down),
        Lay::across(1.9, Kind::Collapse),
        Lay::along(0.4, Kind::Down),
    ] {
        let (mass_kg, track_m, _) = cars()[1];
        let speed_mps = 15.0;
        // A peer before the launch: the car settled, the body where it lies.
        let settled = drive(mass_kg, track_m, 0.0, Some(lay), 0, false);
        let before = settled.sim;
        let car = settled.car;
        let mut a = before.clone();
        let mut b = before.clone();
        a.set_body_velocity(car, [0.0, 0.0, -speed_mps], [0.0; 3])
            .unwrap();
        b.set_body_velocity(car, [0.0, 0.0, -speed_mps], [0.0; 3])
            .unwrap();
        let ticks = ticks_for(speed_mps);
        let mut hashes = Vec::with_capacity(ticks);
        for _ in 0..ticks {
            a.step(1);
            b.step(1);
            assert_eq!(
                a.state_hash(),
                b.state_hash(),
                "{}, two peers apart",
                lay.name()
            );
            hashes.push(a.state_hash());
        }
        // The second peer rolls back to before the launch and drives again.
        let mut again = before.clone();
        again
            .set_body_velocity(car, [0.0, 0.0, -speed_mps], [0.0; 3])
            .unwrap();
        for (tick, hash) in hashes.iter().enumerate() {
            again.step(1);
            assert_eq!(
                again.state_hash(),
                *hash,
                "{}, tick {}: the rollback's drive differs",
                lay.name(),
                tick + 1
            );
        }
    }
}

/// The run-over hurts nobody today: there is no rule of being run over in the simulation.
/// A body that is down and alive lies across the road under the wheels of one side, and the
/// car of 5 t drives over it at 5, 15 and 25 m/s. What it takes is what it took before the
/// casts and the push went (measured on the base for the report): no event names a fall, a
/// wound, a bleeding or a death, its clock stands as it stood, and it is down and alive
/// still. When a rule of being run over comes, this is where it shows.
#[test]
fn the_run_over_hurts_nobody_today() {
    for speed_mps in [5.0, 15.0, 25.0] {
        let (mass_kg, track_m, _) = cars()[1];
        let lay = Lay::across(-1.9, Kind::DownAlive);
        let before = drive(mass_kg, track_m, 0.0, Some(lay), 0, false);
        let who = before.body.unwrap();
        let downed = before.sim.downed(who);
        assert!(downed.is_some(), "down and alive from the first tick");
        assert!(!before.sim.is_dead(who), "alive");
        let run = drive(
            mass_kg,
            track_m,
            speed_mps,
            Some(lay),
            ticks_for(speed_mps),
            false,
        );
        let hurts: Vec<&String> = run
            .events
            .iter()
            .filter(|name| {
                matches!(
                    name.as_str(),
                    "fall" | "wounded" | "bleeding" | "died" | "revived" | "fracture" | "limb_lost"
                )
            })
            .collect();
        eprintln!(
            "the run-over at {speed_mps} m/s: the events {:?}; downed {:?} -> {:?}; dead {}",
            run.events,
            downed,
            run.sim.downed(who),
            run.sim.is_dead(who)
        );
        assert!(
            hurts.is_empty(),
            "{speed_mps} m/s: the run-over said {hurts:?}"
        );
        assert!(!run.sim.is_dead(who), "{speed_mps} m/s: it died");
        assert_eq!(
            run.sim.downed(who),
            downed,
            "{speed_mps} m/s: its clock moved"
        );
    }
}

/// What meets what, for the report (ignored: it asserts nothing). For each car, each kind of
/// body and each speed, along the road and across it under the wheels of one side: how far
/// the body moved, the car's heading, bump, tilt and speed against the same drive with nobody
/// on the road, and in how many casts a wheel stood on the body. Then the tick by tick trace
/// of the finding: the car of 5 t at 8.4 m/s over a body across the road under its left
/// wheels, and over one along the road. Run with `-- --ignored --nocapture`.
#[test]
#[ignore = "a measurement for the report: it asserts nothing"]
fn measure_what_meets_what() {
    for (mass_kg, track_m, what) in cars() {
        for speed_mps in [5.0, 15.0, 25.0] {
            let ticks = ticks_for(speed_mps);
            let control = drive(mass_kg, track_m, speed_mps, None, ticks, false);
            for lay in [
                Lay::along(-0.4, Kind::Down),
                Lay::across(-1.9, Kind::Down),
                Lay::across(-1.0, Kind::Down),
                Lay::along(-0.4, Kind::Collapse),
                Lay::across(-1.9, Kind::Collapse),
                Lay::across(-1.9, Kind::DownAlive),
            ] {
                let run = drive(mass_kg, track_m, speed_mps, Some(lay), ticks, false);
                let cost = cost(&run, &control);
                eprintln!(
                    "{what} at {speed_mps} m/s, {}: moved {:.3} m, heading {:.2} deg, bump \
                     {:.3} m, tilt {:.1} deg, speed lost {:.3} m/s, on the body {} casts; the \
                     spring most compressed {:.3} m ({:.3} at rest), most force {:.0} N; the \
                     body ends at {:?}; events {:?}",
                    lay.name(),
                    cost.moved_m,
                    cost.heading_deg,
                    cost.bump_m,
                    cost.tilt_deg,
                    cost.speed_lost_mps,
                    cost.on_body,
                    run.most_compression,
                    control.most_compression,
                    run.most_force,
                    run.body
                        .map(|who| run.sim.world().entity(who).unwrap().position),
                    run.events,
                );
            }
        }
    }
    for lay in [Lay::across(-1.9, Kind::Down), Lay::along(-0.4, Kind::Down)] {
        eprintln!(
            "\nthe trace of the finding: the car of 5 t at 8.4 m/s, {}",
            lay.name()
        );
        let _ = drive(5000.0, 1.86, 8.4, Some(lay), ticks_for(8.4), true);
    }
}

/// The head of a body lying across the road is 1.8 m to the left of its feet: the body under
/// the left wheels lies from 1.9 m beside the centre line to 0.1 m from it, and the left
/// wheels' path crosses its middle. Read from the capsule the simulation meets.
#[test]
fn a_body_across_the_road_lies_under_the_wheels_of_one_side() {
    for (side, yaw_deg) in [(-1.9, 180.0), (1.9, 0.0)] {
        let mut world = plain();
        let feet = [side, 0.0, CAR_AT[2] - AHEAD_M];
        let who = man_down(&mut world, feet, yaw_deg, Kind::Down);
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        let posture = *sim.posture(who).unwrap();
        let entity = sim.world().entity(who).unwrap();
        let character = entity.character().unwrap().clone();
        let place = sim.body_place(who).unwrap();
        let (a, b, radius) = posture.body_capsule(entity.position, yaw_deg, &character, place);
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let length = (dx * dx + dz * dz).sqrt();
        assert!(
            (length - 1.2).abs() < 1e-9 && (radius - RADIUS).abs() < 1e-9,
            "the capsule from the feet to a metre and a half on: {a:?} -> {b:?}, {radius}"
        );
        // The head end: 1.5 m towards the centre line from the feet, 0.3 m up; the capsule
        // reaches 0.3 m past it, to 0.1 m from the centre line, and 0.6 m up at most.
        let towards = -side.signum();
        assert!(
            (b[0] - (side + towards * 1.5)).abs() < 1e-9 && (b[1] - RADIUS).abs() < 1e-9,
            "the head end at {b:?}"
        );
        assert!(
            (b[0] + towards * RADIUS - side.signum() * 0.1).abs() < 1e-9,
            "the capsule's far side at {:.3}",
            b[0] + towards * RADIUS
        );
    }
}
