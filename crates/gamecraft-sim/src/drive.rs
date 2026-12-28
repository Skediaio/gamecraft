//! Orders that drive (`docs/design/ai.md`, *Driving*): `ai.drive` gives a seated driver a
//! point on the ground and a speed, and a pure-pursuit controller ([`drive_ask`]) steers the
//! vehicle there each tick through the driver's input ([`crate::Input`]), slowing into its
//! turns and stopping within a tolerance. Pure: the same vehicle, speed and point give the
//! same input on every run. It is a controller of the seat's `throttle`, `steer` and `brake`
//! and nothing more: a character that drives does not see the road, brake for what stands on
//! it or reverse (`docs/design/ai.md`, *Open*).

use gamecraft_math::{Portable, StateHasher, deg_to_rad, yaw_forward};
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{Entity, EntityId};

use crate::physics::VehicleInput;
use crate::seats::horizontal;
use crate::{Input, Sim, SimError, TICK_HZ};

/// Arrived: the vehicle's base is this close to the point and it is at a standstill. Metres.
pub const DRIVE_ARRIVE_M: f64 = 2.0;
/// At a standstill: slower than this. Metres per second.
pub const DRIVE_STOP_MPS: f64 = 0.5;
/// The speed of an order that names none: a slow car in town. Metres per second.
pub const DRIVE_SPEED_DEFAULT_MPS: f64 = 8.0;
/// Most an order may ask: metres per second.
pub const DRIVE_SPEED_MAX_MPS: f64 = 50.0;
/// The deceleration the controller brakes with towards its point, metres per second squared:
/// comfortable, so a passenger would not be thrown forward.
pub const DRIVE_BRAKE_MPS2: f64 = 2.0;
/// The lateral acceleration the controller holds in its turns, metres per second squared:
/// comfortable, so a passenger would not be thrown sideways.
pub const DRIVE_TURN_MPS2: f64 = 3.0;
/// How far short of the point the controller aims to stop, metres: the brakes take a tick
/// or two to bring it to a standstill, and the tolerance is met either way.
pub const DRIVE_STOP_SHORT_M: f64 = 0.5;
/// Full throttle when this much below the speed it wants, metres per second.
pub const DRIVE_THROTTLE_PER_MPS: f64 = 0.3;
/// Full brake when this much above the speed it wants, metres per second.
pub const DRIVE_BRAKE_PER_MPS: f64 = 0.25;
/// What a vehicle's brakes must manage at full brake for [`DRIVE_BRAKE_MPS2`] to be its
/// stop's plan under the law above ([`DRIVE_THROTTLE_PER_MPS`], [`DRIVE_BRAKE_PER_MPS`]):
/// twice as much. The brake is asked for in proportion to the speed's error, so a vehicle
/// follows the stop's curve a metre a second or two too fast and needs more brake than the
/// plan to close that. A vehicle that brakes with less is planned at half of what it has and
/// braked in proportion to that ([`drive_ask`]); found on a laden 30 t dumper, whose order
/// let it roll 3 m past its point and then had it turn round and come back at speed, time
/// after time (2026-12-21).
pub const DRIVE_BRAKE_NEEDED_MPS2: f64 = 2.0 * DRIVE_BRAKE_MPS2;
/// The look-ahead distance is at least this, metres: shorter looks oscillate.
pub const DRIVE_LOOKAHEAD_MIN_M: f64 = 4.0;
/// ... and as many seconds of travel at the speed it goes ([`DRIVE_LOOKAHEAD_MIN_M`] wins
/// when it goes slow).
pub const DRIVE_LOOKAHEAD_S: f64 = 0.8;
/// An order that comes no closer to its point for this long gives up: the brake stays on
/// until another order or an input. Seconds.
pub const DRIVE_GIVE_UP_S: f64 = 30.0;

/// The orders in the state hash: written only while one is given.
pub const HASH_MARK_DRIVES: u64 = 0xD81E_D81E_0000_0001;

/// An order that drives: where to and how fast, and how it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveOrder {
    /// The point on the ground, `[x, z]` world metres.
    pub to: [f64; 2],
    /// The speed to drive at, metres per second.
    pub speed_mps: f64,
    /// Arrived: within [`DRIVE_ARRIVE_M`] of the point and at a standstill. The brake stays
    /// on until another order or an input replaces the order.
    pub arrived: bool,
    /// Gave up: it came no closer for [`DRIVE_GIVE_UP_S`]. The brake stays on the same way.
    pub gave_up: bool,
    /// The tick the order was given in.
    pub since_tick: u64,
    /// How close it came so far, metres.
    pub best_m: f64,
    /// The tick it came that close in.
    pub best_tick: u64,
}

/// What the controller asks of a vehicle whose base is at `position`, facing `yaw_deg`, going
/// `goes_mps`, to reach `to` at `speed_mps`: the steering by pure pursuit, and the throttle
/// or brake towards the speed it wants there. `wheelbase_m` is the bicycle model's wheelbase
/// and `max_steer_rad` the steering wheels' lock. `brake_mps2` is what its brakes can do now
/// at full brake ([`crate::physics::Physics::braking_mps2`]); what is not a number below
/// [`DRIVE_BRAKE_NEEDED_MPS2`] (also infinite: unknown) brakes by the tuned law.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drive_ask(
    position: [f64; 3],
    yaw_deg: f64,
    goes_mps: f64,
    speed_mps: f64,
    to: [f64; 2],
    wheelbase_m: f64,
    max_steer_rad: f64,
    brake_mps2: f64,
) -> VehicleInput {
    let [x, _, z] = position;
    let forward = yaw_forward(yaw_deg);
    let (dx, dz) = (to[0] - x, to[1] - z);
    let distance = (dx * dx + dz * dz).sqrt().max(1e-9);
    // The point in the vehicle's frame: ahead of it, and to its right.
    let along = dx * forward.x + dz * forward.z;
    let across = dx * -forward.z + dz * forward.x;
    // Pure pursuit: an arc from the vehicle, tangent to its heading, through a point on the
    // line to the goal `lookahead` ahead. That arc's curvature is 2 * lateral / look-ahead².
    let lookahead = DRIVE_LOOKAHEAD_MIN_M.max(DRIVE_LOOKAHEAD_S * goes_mps.abs());
    let across_l = if distance <= lookahead {
        across
    } else {
        across * lookahead / distance
    };
    // Straight behind: no forward arc points there; a turn to the left brings it round.
    let across_l = if along < 0.0 && across.abs() < 0.1 * distance {
        -0.5 * lookahead
    } else {
        across_l
    };
    let curvature = 2.0 * across_l / (lookahead * lookahead);
    let steer_angle = (wheelbase_m * curvature)
        .patan()
        .clamp(-max_steer_rad, max_steer_rad);
    // To the right is negative: `steer` is -1 right to 1 left.
    let steer = (-steer_angle / max_steer_rad).clamp(-1.0, 1.0);
    // The speed it wants: the order's, what the turn holds, and what the stop allows.
    let by_turn = if curvature.abs() < 1e-6 {
        f64::MAX
    } else {
        (DRIVE_TURN_MPS2 / curvature.abs()).sqrt()
    };
    // Past its point and within reach of it, a standstill is the arrival: it stops there
    // instead of speeding up again for the way back, which left it circling its point at a
    // metre a second or more whenever it rolled a little past the tolerance of the stop.
    let stop_now = distance <= DRIVE_ARRIVE_M && along <= 0.0;
    let remaining = if stop_now {
        0.0
    } else {
        (distance - DRIVE_STOP_SHORT_M).max(0.0)
    };
    // What the stop is planned at: the comfortable deceleration for a vehicle whose brakes
    // manage twice it; for one that brakes less, half of what it has, a curve it can follow
    // with the lag the brake's gain leaves. And that gain: full brake at the speed's error
    // that lag is on that curve, which is more brake per metre a second the less it has
    // (the tuned one is what a vehicle braking with exactly the needed leaves). A vehicle
    // without brakes is planned at a standstill and braked whole.
    let short = brake_mps2 < DRIVE_BRAKE_NEEDED_MPS2;
    let plan_mps2 = if short {
        (0.5 * brake_mps2).max(0.0)
    } else {
        DRIVE_BRAKE_MPS2
    };
    let brake_per_mps = if short && brake_mps2 > 0.0 {
        (DRIVE_BRAKE_MPS2 / brake_mps2).max(DRIVE_BRAKE_PER_MPS)
    } else if short {
        f64::MAX
    } else {
        DRIVE_BRAKE_PER_MPS
    };
    let by_stop = (2.0 * plan_mps2 * remaining).sqrt();
    let wanted = speed_mps.min(by_turn).min(by_stop);
    let error = wanted - goes_mps;
    let (throttle, brake) = if error >= 0.0 {
        ((error * DRIVE_THROTTLE_PER_MPS).clamp(0.0, 1.0), 0.0)
    } else {
        (0.0, (-error * brake_per_mps).clamp(0.0, 1.0))
    };
    VehicleInput {
        throttle,
        steer,
        brake,
        ..VehicleInput::ZERO
    }
}

/// Whether `to` is a place on the ground of the world: both finite and within it.
fn on_ground(to: [f64; 2]) -> bool {
    to[0].is_finite()
        && to[1].is_finite()
        && to[0].abs() <= MAX_COORDINATE_M
        && to[1].abs() <= MAX_COORDINATE_M
}

/// The distance along z between the steering wheels' mean and the driven wheels' mean,
/// metres: the wheelbase the bicycle model of the controller sees. `None` for a vehicle that
/// cannot steer or cannot drive.
pub(crate) fn wheelbase(entity: &Entity) -> Option<f64> {
    let wheels = &entity.vehicle()?.wheels;
    let mean = |steering: bool| -> Option<f64> {
        let of: Vec<f64> = wheels
            .iter()
            .filter(|wheel| wheel.steer == steering)
            .map(|wheel| wheel.position[2])
            .collect();
        (!of.is_empty()).then(|| of.iter().sum::<f64>() / of.len() as f64)
    };
    let driven = wheels.iter().any(|wheel| wheel.drive);
    let wheelbase = (mean(true)? - mean(false)?).abs();
    (driven && wheelbase > MIN_WHEELBASE_M).then_some(wheelbase)
}

/// Below this wheelbase, metres, the steering and the driven wheels are one axle: a
/// bicycle model of it steers nothing.
const MIN_WHEELBASE_M: f64 = 0.1;

impl Sim {
    /// Gives the driver `id` the order to drive its vehicle to the point `to` (on the ground,
    /// `[x, z]` world metres) at `speed_mps` ([`DRIVE_SPEED_DEFAULT_MPS`] when left out),
    /// replacing any order it had; `to` left out ends the order. The character must be
    /// seated in a driver's seat of a vehicle that both steers and drives ([`wheelbase`]).
    pub fn set_drive(
        &mut self,
        id: EntityId,
        to: Option<[f64; 2]>,
        speed_mps: Option<f64>,
    ) -> Result<(), SimError> {
        let Some(to) = to else {
            self.drives.remove(&id);
            return Ok(());
        };
        if !on_ground(to) {
            return Err(SimError::BadInput(format!(
                "`to` is [{}, {}]: it must be a point [x, z] of finite metres within the world",
                to[0], to[1]
            )));
        }
        let speed_mps = speed_mps.unwrap_or(DRIVE_SPEED_DEFAULT_MPS);
        if !speed_mps.is_finite() || !(0.0..=DRIVE_SPEED_MAX_MPS).contains(&speed_mps) {
            return Err(SimError::BadInput(format!(
                "`speed_mps` is {speed_mps}: it must be a finite number from 0 to {DRIVE_SPEED_MAX_MPS}"
            )));
        }
        let Some(entity) = self.world.entity(id) else {
            return Err(SimError::NoEntity(id));
        };
        if entity.character().is_none() {
            return Err(SimError::NotACharacter(id));
        }
        if entity.is_down() {
            return Err(SimError::BadInput(format!(
                "entity {id} is down and takes no order to drive; revive it first"
            )));
        }
        let seated = self.bodies.get(&id).and_then(|b| b.seated).ok_or_else(|| {
            SimError::BadInput(format!(
                "entity {id} sits in no seat; ai.drive steers the vehicle a driver sits in (vehicle.enter first)"
            ))
        })?;
        let (vehicle, seat) = self
            .seat_of(seated)
            .ok_or_else(|| SimError::BadInput(format!("entity {id}'s seat is gone")))?;
        if !seat.is_driver() {
            return Err(SimError::BadInput(format!(
                "entity {id} sits in seat {:?} of entity {}, which is no driver's seat; ai.drive steers from a driver's seat",
                seat.id, seated.vehicle
            )));
        }
        let max_steer = deg_to_rad(vehicle.vehicle().map_or(0.0, |v| v.max_steer_deg));
        if wheelbase(vehicle).is_none() || max_steer <= 0.0 {
            return Err(SimError::BadInput(format!(
                "entity {} has no steering wheel, no driven wheel or no steering lock: ai.drive cannot steer it",
                seated.vehicle
            )));
        }
        self.drives.insert(
            id,
            DriveOrder {
                to,
                speed_mps,
                arrived: false,
                gave_up: false,
                since_tick: self.tick,
                best_m: f64::INFINITY,
                best_tick: self.tick,
            },
        );
        Ok(())
    }

    /// The order that drives `id`, `None` while it has none.
    pub fn drive(&self, id: EntityId) -> Option<DriveOrder> {
        self.drives.get(&id).copied()
    }

    /// Every order that drives writes what it asks into its driver's input; an order whose
    /// driver left its seat ends, one whose driver is down ends with a problem said once
    /// (from the tick it is down its seat asks nothing: [`Sim::seats_of_the_down_let_go`]),
    /// and one whose vehicle can no longer steer or drive ends with a problem said once.
    /// Before the vehicles step ([`Sim::step_rigids`]).
    pub(crate) fn drive_all(&mut self) {
        if self.drives.is_empty() {
            return;
        }
        let ids: Vec<EntityId> = self.drives.keys().copied().collect();
        for id in ids {
            let Some(seated) = self.bodies.get(&id).and_then(|b| b.seated) else {
                self.drives.remove(&id);
                continue;
            };
            // A driver that is down asks nothing of its seat from the tick it is down, and
            // what it held was let go ([`Sim::seats_of_the_down_let_go`]): the order ends, and
            // says why, once an order.
            if self.world.entity(id).is_some_and(Entity::is_down) {
                let since = self
                    .drives
                    .get(&id)
                    .map_or(self.tick, |drive| drive.since_tick);
                self.problem(format!(
                    "entity {id}'s order to drive (given in tick {since}) ended: it is down, \
                     and the seat of a character that is down asks nothing of its vehicle; \
                     ai.drive gives it a new order once it is up again"
                ));
                self.drives.remove(&id);
                continue;
            }
            let Some((vehicle, seat)) = self.seat_of(seated) else {
                self.drives.remove(&id);
                continue;
            };
            let max_steer = deg_to_rad(vehicle.vehicle().map_or(0.0, |v| v.max_steer_deg));
            if !seat.is_driver() || !(wheelbase(vehicle).is_some() && max_steer > 0.0) {
                self.problem(format!(
                    "entity {id}'s order to drive ended: its vehicle can no longer be steered"
                ));
                self.drives.remove(&id);
                continue;
            }
            let wheelbase = wheelbase(vehicle).unwrap_or(MIN_WHEELBASE_M);
            let speed = self
                .physics
                .vehicle(seated.vehicle)
                .map_or(0.0, |state| state.speed_mps);
            let yaw = vehicle.rotation_y_deg;
            let pose = vehicle.position;
            let Some(drive) = self.drives.get_mut(&id) else {
                continue;
            };
            let distance = horizontal(pose, [drive.to[0], 0.0, drive.to[1]]);
            // How it goes: closer than ever, arrived, gave up.
            if distance < drive.best_m {
                drive.best_m = distance;
                drive.best_tick = self.tick;
            }
            if !drive.arrived && distance <= DRIVE_ARRIVE_M && speed.abs() <= DRIVE_STOP_MPS {
                drive.arrived = true;
            }
            let give_up_ticks = (DRIVE_GIVE_UP_S * f64::from(TICK_HZ)).round() as u64;
            if !drive.arrived
                && !drive.gave_up
                && self.tick.saturating_sub(drive.best_tick) > give_up_ticks
            {
                drive.gave_up = true;
            }
            let ask = if drive.arrived || drive.gave_up {
                VehicleInput {
                    brake: 1.0,
                    ..VehicleInput::ZERO
                }
            } else {
                drive_ask(
                    pose,
                    yaw,
                    speed,
                    drive.speed_mps,
                    drive.to,
                    wheelbase,
                    max_steer,
                    self.physics.braking_mps2(seated.vehicle),
                )
            };
            let input = self.inputs.entry(id).or_insert_with(|| Input {
                yaw_deg: yaw,
                ..Input::default()
            });
            input.throttle = ask.throttle;
            input.steer = ask.steer;
            input.brake = ask.brake;
        }
    }

    /// The orders in the state hash, in id order of the drivers; nothing while there are none.
    pub(crate) fn hash_drives(&self, hasher: &mut StateHasher) {
        if self.drives.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DRIVES);
        for (id, drive) in &self.drives {
            hasher.write_u64(id.0);
            hasher.write_f64(drive.to[0]);
            hasher.write_f64(drive.to[1]);
            hasher.write_f64(drive.speed_mps);
            hasher.write_bool(drive.arrived);
            hasher.write_bool(drive.gave_up);
            hasher.write_u64(drive.since_tick);
            hasher.write_f64(drive.best_m);
            hasher.write_u64(drive.best_tick);
        }
    }
}

/// The controller on its own.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn past_its_point_within_reach_it_stops_and_further_back_it_turns_round() {
        let wheelbase_m = 2.6;
        let max_steer_rad = deg_to_rad(45.0);
        // Facing -z from 0.9 m short of the point: the stop's curve wants 1.26 m/s, so a
        // car that goes 0.65 m/s is let to roll on.
        let short = drive_ask(
            [0.0, 0.0, 0.9],
            0.0,
            0.65,
            DRIVE_SPEED_DEFAULT_MPS,
            [0.0, 0.0],
            wheelbase_m,
            max_steer_rad,
            f64::INFINITY,
        );
        assert!(short.throttle > 0.0 && short.brake == 0.0, "{short:?}");
        // 0.9 m past it, within the 2 m of the arrival: the same car brakes to a standstill.
        let past = drive_ask(
            [0.0, 0.0, -0.9],
            0.0,
            0.65,
            DRIVE_SPEED_DEFAULT_MPS,
            [0.0, 0.0],
            wheelbase_m,
            max_steer_rad,
            f64::INFINITY,
        );
        assert!(past.throttle == 0.0 && past.brake > 0.1, "{past:?}");
        // Out of the arrival's reach, 3 m past it: it turns round and comes back.
        let far = drive_ask(
            [0.0, 0.0, -3.0],
            0.0,
            0.65,
            DRIVE_SPEED_DEFAULT_MPS,
            [0.0, 0.0],
            wheelbase_m,
            max_steer_rad,
            f64::INFINITY,
        );
        assert!(far.throttle > 0.0 && far.brake == 0.0, "{far:?}");
        assert!(far.steer > 0.5, "{far:?}");
    }

    /// Brings a vehicle that brakes with `brake_mps2` at full brake and speeds up at 2 m/s²
    /// at full throttle from `speed_mps`, `ahead_m` before its point and facing it, to where
    /// the order ends: tick by tick as the controller asks, as the simulation ends an order
    /// (within its tolerance at 0.5 m/s or slower the brake stays on). Metres from the point,
    /// negative past it.
    fn stops_at(brake_mps2: f64, speed_mps: f64, ahead_m: f64) -> f64 {
        let wheelbase_m = 2.6;
        let max_steer_rad = deg_to_rad(45.0);
        let mut z = ahead_m;
        let mut goes = speed_mps;
        let mut arrived = false;
        for _ in 0..60 * 120 {
            let ask = if arrived {
                VehicleInput {
                    brake: 1.0,
                    ..VehicleInput::ZERO
                }
            } else {
                drive_ask(
                    [0.0, 0.0, z],
                    0.0,
                    goes,
                    DRIVE_SPEED_DEFAULT_MPS,
                    [0.0, 0.0],
                    wheelbase_m,
                    max_steer_rad,
                    brake_mps2,
                )
            };
            let by = (-brake_mps2 * ask.brake + 2.0 * ask.throttle) * crate::DT;
            goes = (goes + by).max(0.0);
            z -= goes * crate::DT;
            if !arrived && z.abs() <= DRIVE_ARRIVE_M && goes <= DRIVE_STOP_MPS {
                arrived = true;
            }
            if goes == 0.0 {
                break;
            }
        }
        z
    }

    #[test]
    fn a_vehicle_that_brakes_weakly_stops_within_reach_of_its_point() {
        // A 30 t machine whose brakes stop it at 1.7 m/s², and a half-loaded one at 3 m/s²:
        // from 2 m/s, 3 m/s and 5 m/s the order brings both within its tolerance, on either
        // side of its point.
        for brake_mps2 in [1.0, 1.7, 3.0, 3.9] {
            for speed_mps in [2.0, 3.0, 5.0] {
                let at = stops_at(brake_mps2, speed_mps, 40.0);
                assert!(
                    at.abs() <= DRIVE_ARRIVE_M,
                    "braking at {brake_mps2} m/s² from {speed_mps} m/s it stopped at {at} m"
                );
            }
        }
        // Told a sixth more than it has (the estimate of a moment, or a nose dive unloading a
        // tyre), it still stops within reach.
        for (has, told) in [(1.7, 2.0), (3.0, 3.5)] {
            let mut z = 40.0;
            let mut goes = 3.0;
            let mut arrived = false;
            for _ in 0..60 * 120 {
                let ask = if arrived {
                    VehicleInput {
                        brake: 1.0,
                        ..VehicleInput::ZERO
                    }
                } else {
                    drive_ask(
                        [0.0, 0.0, z],
                        0.0,
                        goes,
                        DRIVE_SPEED_DEFAULT_MPS,
                        [0.0, 0.0],
                        2.6,
                        deg_to_rad(45.0),
                        told,
                    )
                };
                goes = (goes + (-has * ask.brake + 2.0 * ask.throttle) * crate::DT).max(0.0);
                z -= goes * crate::DT;
                arrived |= z.abs() <= DRIVE_ARRIVE_M && goes <= DRIVE_STOP_MPS;
                if goes == 0.0 {
                    break;
                }
            }
            assert!(
                z.abs() <= DRIVE_ARRIVE_M,
                "braking at {has} m/s², told {told}, it stopped at {z} m"
            );
        }
    }

    #[test]
    fn a_vehicle_that_brakes_enough_is_asked_as_it_always_was() {
        // 10 m before its point at 8 m/s: the stop's curve wants 6.16 m/s, and the brake is
        // 0.25 per metre a second over it, for exactly enough brake, for 40 m/s² and for one
        // unknown.
        for brake_mps2 in [DRIVE_BRAKE_NEEDED_MPS2, 40.0, f64::INFINITY] {
            let ask = drive_ask(
                [0.0, 0.0, 10.0],
                0.0,
                8.0,
                DRIVE_SPEED_DEFAULT_MPS,
                [0.0, 0.0],
                2.6,
                deg_to_rad(45.0),
                brake_mps2,
            );
            let wanted = (2.0 * DRIVE_BRAKE_MPS2 * (10.0 - DRIVE_STOP_SHORT_M)).sqrt();
            assert!((ask.brake - (8.0 - wanted) * DRIVE_BRAKE_PER_MPS).abs() < 1e-12);
            assert_eq!((ask.throttle, ask.steer), (0.0, 0.0));
        }
        // A vehicle without brakes is planned at a standstill, and braked whole.
        let ask = drive_ask(
            [0.0, 0.0, 40.0],
            0.0,
            2.0,
            DRIVE_SPEED_DEFAULT_MPS,
            [0.0, 0.0],
            2.6,
            deg_to_rad(45.0),
            0.0,
        );
        assert_eq!((ask.throttle, ask.brake), (0.0, 1.0));
    }
}
