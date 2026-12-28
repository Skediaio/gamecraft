//! Ring mounts (`docs/design/physics.md`, *A ring mount*): the weapon a gunner traverses and
//! fires from a seat of a vehicle. The mount itself is data of the seat
//! ([`gamecraft_world::RingMount`]); this module is the running world's side of it: where the
//! ring and the cradle of each mount stand and where they are going, the launcher's magazine,
//! and how its gunner's look and fire reach it.
//!
//! - **The look drives it.** A character seated in a seat with a mount asks with its input as
//!   a character on foot does: `yaw_deg` (with `head_yaw_deg`) and `pitch_deg` are where it
//!   looks in the world. Each tick, after the vehicles moved, the ring and the cradle of the
//!   mount turn towards that look at their rates, within their limits: the sight lags the
//!   mouse as a ring does. The gunner's body turns with the ring.
//! - **It fires through the ballistics.** `fire` held fires the mount's launcher from its
//!   muzzle along its bore, with the vehicle's velocity added to the round; a normal
//!   projectile, with the launcher's rate, magazine, reloads, dispersion, zero and fire modes.
//!   The gunner's own weapon stays quiet while it sits there, whatever it holds: a weapon in
//!   its hands is down while it serves the mount (`DownBy::Seat`) and up again the moment it
//!   leaves the seat (since 2026-12-22, request 110: before it, a gunner with a weapon in its
//!   hands fired nothing at all). The cradle takes the recoil: a mount's aim is never kicked
//!   and nothing of it moves the vehicle.
//! - **Nothing is hidden.** `vehicle.inspect` and `sim.state` say where each mount stands and
//!   where it is going, and `query.aim` solves for the mount's muzzle and the vehicle's motion.
//! - **The hash.** What a mount keeps is in the state hash under a mark of its own, only from
//!   the tick its gunner first sits there: a world where nobody serves a mount hashes as it
//!   did before mounts existed.

use gamecraft_math::{
    Orientation, Portable, StateHasher, rad_to_deg, wrap_deg, wrap_deg_signed, yaw_of,
};
use gamecraft_world::{EntityId, RingMount};

use crate::combat::{Fired, Magazine, Pulled, PulledShot, Refusal, Shot, aim_direction, try_fire};
use crate::weapon::{Pull, Settings};
use crate::{DT, Sim, SimError, unknown_round};

/// The mounts in use in the state hash: written only while any mount has a gunner.
pub const HASH_MARK_MOUNTS: u64 = 0x41A6_41A6_2A17_0001;

/// A mount of a vehicle: the vehicle and the place of the seat it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MountAt {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The index of the seat in the vehicle's `seats`.
    pub seat: usize,
}

/// What the simulation keeps of one ring mount: where it stands, where it is going and its
/// launcher's state. Made the first tick a gunner sits at the mount, and kept from then on:
/// a mount left by its gunner stays where it was put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MountState {
    /// The ring's bearing in the vehicle's own frame, degrees (-180 to 180): 0 points the
    /// vehicle's way, positive to the left.
    pub bearing_deg: f64,
    /// The cradle's elevation, degrees up from level.
    pub elevation_deg: f64,
    /// Where the ring is going: the gunner's look brought within the sector.
    pub target_bearing_deg: f64,
    /// Where the cradle is going: the gunner's look brought within its limits.
    pub target_elevation_deg: f64,
    /// The launcher's magazine: its rounds, its shots, its wait and its reload.
    pub magazine: Magazine,
    /// The launcher's fire mode and zero as the gunner's presses set them; `None` until one
    /// does, as for a character's launcher.
    pub settings: Option<Settings>,
    /// How far the last tick's wait ran past nothing: the next shot carries it, as a
    /// character's launcher does. Not part of the state hash (it is spent in the tick).
    pub(crate) overshoot_s: f64,
}

impl MountState {
    /// A mount as its gunner finds it: at its rest within its limits, going nowhere, a full
    /// magazine.
    pub fn fresh(mount: &RingMount) -> MountState {
        let (low, high) = mount.elevation_limits();
        // At its rest, where the model points; a rest outside the sector is going to the
        // end of it nearest the rest.
        let bearing = wrap_deg_signed(0.0);
        MountState {
            bearing_deg: bearing,
            elevation_deg: 0.0_f64.clamp(low, high),
            target_bearing_deg: mount.bearing_within(bearing),
            target_elevation_deg: 0.0_f64.clamp(low, high),
            magazine: Magazine::full(&mount.launcher),
            settings: None,
            overshoot_s: 0.0,
        }
    }

    /// Whether it has nothing left of its last tick's wait (the overshoot is spent by the
    /// shot of the tick it was taken in).
    pub(crate) fn settled_overshoot(&self) -> f64 {
        if self.overshoot_s.is_finite() {
            self.overshoot_s
        } else {
            0.0
        }
    }
}

/// Where a mount's bore is in the world: what a shot, a firing solution and the gunner's
/// camera take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MountAim {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The vehicle's orientation in the world: what turns a look in the world into a bearing
    /// and an elevation in its own frame ([`RingMount::angles_towards`] of its `unturn`).
    pub orientation: Orientation,
    /// The seat's index in the vehicle's `seats`.
    pub seat: usize,
    /// The muzzle, world metres.
    pub muzzle: [f64; 3],
    /// The bore's yaw in the world, degrees 0 to 360.
    pub yaw_deg: f64,
    /// The bore's pitch in the world, degrees up from level.
    pub pitch_deg: f64,
    /// The vehicle's velocity, world metres per second: what a round leaving the muzzle
    /// carries with it.
    pub velocity: [f64; 3],
}

impl Sim {
    /// The seat with a mount that the character `gunner` serves, `None` on foot or in a seat
    /// without one.
    pub fn mount_at(&self, gunner: EntityId) -> Option<MountAt> {
        let seated = self.bodies.get(&gunner)?.seated?;
        let seat = self
            .world
            .entity(seated.vehicle)?
            .vehicle()?
            .seats
            .get(seated.index)?;
        seat.mount.as_ref()?;
        Some(MountAt {
            vehicle: seated.vehicle,
            seat: seated.index,
        })
    }

    /// What the simulation keeps of the mount of the vehicle's `index`th seat: as the last
    /// step left it once its gunner sat there, else as its gunner will find it. `None` for a
    /// seat without a mount, a vehicle the world has not or one the physics holds no body of.
    pub fn mount(&self, vehicle: EntityId, index: usize) -> Option<MountState> {
        let mount = self
            .world
            .entity(vehicle)?
            .vehicle()?
            .seats
            .get(index)?
            .mount
            .as_ref()?;
        if self.physics.vehicle(vehicle).is_err() {
            return None;
        }
        Some(
            self.mounts
                .get(&MountAt {
                    vehicle,
                    seat: index,
                })
                .copied()
                .unwrap_or_else(|| MountState::fresh(mount)),
        )
    }

    /// The mount of each seat of the vehicle that has one, by the seat's index; a seat
    /// without one is left out.
    pub(crate) fn mount_states(&self, vehicle: EntityId) -> Vec<Option<MountState>> {
        let seats = self
            .world
            .entity(vehicle)
            .and_then(|e| e.vehicle())
            .map_or(0, |v| v.seats.len());
        (0..seats).map(|index| self.mount(vehicle, index)).collect()
    }

    /// The mount of `at` as the state `state` has it: its muzzle, its bore and the vehicle's
    /// velocity, in the world. `None` when the world has not the vehicle.
    fn mount_aim(&self, at: MountAt, mount: &RingMount, state: MountState) -> Option<MountAim> {
        let entity = self.world.entity(at.vehicle)?;
        let orientation = entity.orientation();
        let bore = orientation.turn(mount.bore_at(state.bearing_deg, state.elevation_deg));
        let muzzle = orientation.turn(mount.muzzle_at(state.bearing_deg, state.elevation_deg));
        let muzzle = [
            entity.position[0] + muzzle[0],
            entity.position[1] + muzzle[1],
            entity.position[2] + muzzle[2],
        ];
        let velocity = self
            .physics
            .velocity(at.vehicle)
            .map_or([0.0; 3], |v| v.linear);
        let velocity = if velocity.iter().all(|c| c.is_finite()) {
            velocity
        } else {
            [0.0; 3]
        };
        Some(MountAim {
            vehicle: at.vehicle,
            orientation,
            seat: at.seat,
            muzzle,
            yaw_deg: yaw_of(bore[0], bore[2])
                .unwrap_or_else(|| wrap_deg(entity.rotation_y_deg + state.bearing_deg)),
            pitch_deg: rad_to_deg(bore[1].patan2(bore[0].phypot(bore[2]))),
            velocity,
        })
    }

    /// The mount of the vehicle's `index`th seat in the world as the last step left it: its
    /// muzzle, its bore and the vehicle's velocity ([`MountAim`]); as its gunner will find it
    /// while nobody sat there. `None` for a seat without a mount or no such vehicle.
    pub fn mount_world(&self, vehicle: EntityId, index: usize) -> Option<MountAim> {
        let at = MountAt {
            vehicle,
            seat: index,
        };
        let mount = self.ring_mount(at)?;
        let state = self
            .mounts
            .get(&at)
            .copied()
            .unwrap_or_else(|| MountState::fresh(&mount));
        self.mount_aim(at, &mount, state)
    }

    /// The ring mount of the seat `at` names, as the document has it; `None` when the seat
    /// or its mount is gone.
    fn ring_mount(&self, at: MountAt) -> Option<RingMount> {
        self.world
            .entity(at.vehicle)?
            .vehicle()?
            .seats
            .get(at.seat)?
            .mount
            .clone()
    }

    /// The mount the character `gunner` serves, as the world has it now
    /// ([`Sim::mount_at`]): `None` when it serves none.
    pub fn mount_aim_of(&self, gunner: EntityId) -> Option<MountAim> {
        let at = self.mount_at(gunner)?;
        let mount = self.ring_mount(at)?;
        let state = self
            .mounts
            .get(&at)
            .copied()
            .unwrap_or_else(|| MountState::fresh(&mount));
        self.mount_aim(at, &mount, state)
    }

    /// The mount of the vehicle's `seat`th seat if the seat has one, named by its id: `Err`
    /// with the sentence that says why not.
    pub fn mount_of_seat(
        &self,
        vehicle: EntityId,
        seat: Option<&str>,
    ) -> Result<MountAt, SimError> {
        let component = self
            .world
            .entity(vehicle)
            .and_then(|e| e.vehicle())
            .ok_or(SimError::NotAVehicle(vehicle))?;
        if !component.seats.iter().any(|seat| seat.mount.is_some()) {
            return Err(SimError::BadInput(format!(
                "entity {vehicle} has no seat with a mount; give one of its seats a `mount` with \
                 vehicle.set {{seats: [...]}}"
            )));
        }
        let with_mounts: Vec<(usize, &gamecraft_world::Seat)> = component
            .seats
            .iter()
            .enumerate()
            .filter(|(_, seat)| seat.mount.is_some())
            .collect();
        match seat {
            Some(id) => {
                let Some((index, _)) = with_mounts.iter().find(|(_, seat)| seat.id == id) else {
                    let ids: Vec<String> = with_mounts
                        .iter()
                        .map(|(_, seat)| format!("{:?}", seat.id))
                        .collect();
                    return Err(SimError::BadInput(format!(
                        "`seat` is {id:?}: entity {vehicle} has no seat with a mount by that id; \
                         its mounts are on {}",
                        ids.join(", ")
                    )));
                };
                Ok(MountAt {
                    vehicle,
                    seat: *index,
                })
            }
            None if with_mounts.len() == 1 => Ok(MountAt {
                vehicle,
                seat: with_mounts.first().map_or(0, |(index, _)| *index),
            }),
            None => {
                let ids: Vec<String> = with_mounts
                    .iter()
                    .map(|(_, seat)| format!("{:?}", seat.id))
                    .collect();
                Err(SimError::BadInput(format!(
                    "entity {vehicle} has {} mounts, on the seats {}: name the one with `seat`",
                    with_mounts.len(),
                    ids.join(", ")
                )))
            }
        }
    }

    /// Turns the ring mount of the vehicle's `seat` towards a look: `yaw_deg` and
    /// `pitch_deg` in the world, as the gunner's input says them (degrees; 0 north, 90 west,
    /// positive pitch up), either left out keeping where the mount is going. The ring and
    /// the cradle move there at their rates, within their limits; a look outside them
    /// changes nothing and is refused with the nearest the mount reaches, in the vehicle's
    /// own frame. The gunner's look is set to it, so the mount keeps going there while the
    /// gunner's input says the same. `seat` names the seat by its id where the vehicle has
    /// more than one mount. [`SimError::NotReady`] when nobody able sits there.
    pub fn aim_mount(
        &mut self,
        vehicle: EntityId,
        seat: Option<&str>,
        yaw_deg: Option<f64>,
        pitch_deg: Option<f64>,
    ) -> Result<(), SimError> {
        let at = self.mount_of_seat(vehicle, seat)?;
        let mount = self.ring_mount(at).ok_or(SimError::NoVehicle(vehicle))?;
        let seat_id = self
            .world
            .entity(vehicle)
            .and_then(|e| e.vehicle())
            .and_then(|v| v.seats.get(at.seat))
            .map_or("", |seat| seat.id.as_str())
            .to_owned();
        let gunner = self.occupant_of(vehicle, at.seat).ok_or_else(|| {
            SimError::NotReady(format!(
                "nobody sits in the seat \"{seat_id}\" of entity {vehicle}: a mount turns with \
                 its gunner (vehicle.enter the seat, then vehicle.aim or the gunner's look)"
            ))
        })?;
        if !self
            .world
            .entity(gunner)
            .is_some_and(|entity| entity.character().is_some() && !entity.is_down())
        {
            return Err(SimError::NotReady(format!(
                "entity {gunner} in the seat \"{seat_id}\" of entity {vehicle} cannot serve \
                 its mount: it is not a character that is up"
            )));
        }
        let mut state = self
            .mounts
            .get(&at)
            .copied()
            .unwrap_or_else(|| MountState::fresh(&mount));
        let [now_yaw, now_pitch] =
            self.mount_look(at, state.target_bearing_deg, state.target_elevation_deg);
        let yaw = yaw_deg.unwrap_or(now_yaw);
        let pitch = pitch_deg.unwrap_or(now_pitch);
        for (field, value) in [("yaw_deg", yaw), ("pitch_deg", pitch)] {
            if !value.is_finite() {
                return Err(SimError::BadInput(format!(
                    "`{field}` is {value}; it must be a finite number of degrees"
                )));
            }
        }
        // The look in the vehicle's own frame: what the ring and the cradle must turn to.
        let orientation = self
            .world
            .entity(vehicle)
            .map_or_else(Orientation::default, |e| e.orientation());
        let Some((bearing, elevation)) =
            RingMount::angles_towards(orientation.unturn(aim_direction(yaw, pitch)))
        else {
            return Err(SimError::BadInput(format!(
                "`pitch_deg` is {pitch}: a look straight up or down is no bearing a ring can \
                 turn to; it must be from -89 to 89 degrees"
            )));
        };
        let (bearing_ok, elevation_ok) = mount.may_aim_at(bearing, elevation);
        if !bearing_ok {
            let (from, to) = mount.traverse_limits();
            return Err(SimError::BadInput(format!(
                "the look (yaw_deg {yaw}, pitch_deg {pitch}) is bearing {bearing} in the \
                 vehicle's own frame: outside the sector the ring of the seat \"{seat_id}\" of \
                 entity {vehicle} moves in, {from} to {to} degrees; the nearest it reaches is \
                 {}, a yaw of {}",
                mount.nearest_bearing_end(bearing),
                wrap_deg(orientation.yaw_deg + mount.nearest_bearing_end(bearing))
            )));
        }
        if !elevation_ok {
            let (low, high) = mount.elevation_limits();
            return Err(SimError::BadInput(format!(
                "the look (yaw_deg {yaw}, pitch_deg {pitch}) is elevation {elevation} in the \
                 vehicle's own frame: outside the limits of the cradle of the seat \"{seat_id}\" \
                 of entity {vehicle}, {low} to {high} degrees; the nearest it reaches is {}, a \
                 pitch of about {}",
                elevation.clamp(low, high),
                pitch + (elevation.clamp(low, high) - elevation)
            )));
        }
        state.target_bearing_deg = wrap_deg_signed(bearing);
        state.target_elevation_deg = elevation;
        // The gunner looks where the mount is going: its next ticks take the target from
        // that look, as they do from a player's.
        let mut input = self
            .inputs
            .get(&gunner)
            .cloned()
            .unwrap_or_else(crate::Input::default);
        input.yaw_deg = yaw;
        input.head_yaw_deg = 0.0;
        input.pitch_deg = pitch;
        self.set_input(gunner, input)?;
        self.mounts.insert(at, state);
        Ok(())
    }

    /// The look in the world that has the mount of `at` aiming at the bearing `bearing_deg`
    /// (in the vehicle's own frame) and the elevation `elevation_deg`: the yaw and pitch to
    /// give its gunner's input.
    pub(crate) fn mount_look(&self, at: MountAt, bearing_deg: f64, elevation_deg: f64) -> [f64; 2] {
        let orientation = self
            .world
            .entity(at.vehicle)
            .map_or_else(Orientation::default, |e| e.orientation());
        let bore = orientation
            .turn(RingMount::orientation(bearing_deg, elevation_deg).turn([0.0, 0.0, -1.0]));
        [
            yaw_of(bore[0], bore[2]).unwrap_or(0.0),
            rad_to_deg(bore[1].patan2(bore[0].phypot(bore[2]))),
        ]
    }

    /// The seats of the running world that have a mount, by vehicle in id order and by the
    /// seat's index: the vehicles the physics holds ([`Sim::vehicles`]), each looked up once;
    /// the world is never walked for them (AGENTS.md rule 18).
    fn mount_seats(&self) -> Vec<MountAt> {
        self.vehicles()
            .filter_map(|id| {
                let vehicle = self.world.entity(id)?.vehicle()?;
                Some(
                    vehicle
                        .seats
                        .iter()
                        .enumerate()
                        .filter(|(_, seat)| seat.mount.is_some())
                        .map(move |(seat, _)| MountAt { vehicle: id, seat }),
                )
            })
            .flatten()
            .collect()
    }

    /// Every mount of the running world moves one tick towards where its gunner looks, at its
    /// rates and within its limits, and its launcher's wait passes: after the vehicles moved
    /// ([`Sim::step_rigids`]) and before anybody fires. A mount gets its state the first tick
    /// a gunner sits at it; a seat whose mount is gone loses it. The gunner's presses of
    /// `reload`, `fire_mode` and `zero_adjust` are its launcher's, spent here.
    pub(crate) fn step_mounts(&mut self) {
        let seats = self.mount_seats();
        self.mounts.retain(|at, _| {
            seats.contains(&MountAt {
                vehicle: at.vehicle,
                seat: at.seat,
            })
        });
        for at in seats {
            let mount = self
                .world
                .entity(at.vehicle)
                .and_then(|e| e.vehicle())
                .and_then(|v| v.seats.get(at.seat))
                .and_then(|seat| seat.mount.as_ref())
                .cloned();
            let Some(mount) = mount else {
                continue;
            };
            if self.physics.vehicle(at.vehicle).is_err() {
                continue;
            }
            let gunner = self.occupant_of(at.vehicle, at.seat);
            if gunner.is_none() && !self.mounts.contains_key(&at) {
                continue;
            }
            let mut state = self
                .mounts
                .remove(&at)
                .unwrap_or_else(|| MountState::fresh(&mount));
            if let Some(gunner) = gunner {
                self.mount_asks(gunner, at.vehicle, &mount, &mut state);
            }
            state.bearing_deg = mount.step_bearing(
                state.bearing_deg,
                state.target_bearing_deg,
                mount.traverse_deg_s * DT,
            );
            state.elevation_deg = mount.step_elevation(
                state.elevation_deg,
                state.target_elevation_deg,
                mount.elevation_deg_s * DT,
            );
            state.overshoot_s = state.magazine.wait(DT, &mount.launcher);
            // The gunner turns with the ring.
            if let Some(gunner) = gunner
                && let Some(vehicle) = self.world.entity(at.vehicle)
            {
                let facing = wrap_deg(vehicle.rotation_y_deg + state.bearing_deg);
                if let Some(entity) = self.world.entity_mut(gunner) {
                    entity.rotation_y_deg = facing;
                }
            }
            self.mounts.insert(at, state);
        }
    }

    /// What the gunner `gunner` asks of the mount `mount` of `at.vehicle`: its look is the
    /// target, brought within the limits, and its presses are the launcher's.
    fn mount_asks(
        &mut self,
        gunner: EntityId,
        vehicle: EntityId,
        mount: &RingMount,
        state: &mut MountState,
    ) {
        let up = self
            .world
            .entity(gunner)
            .is_some_and(|entity| entity.character().is_some() && !entity.is_down());
        let Some(input) = self.inputs.get(&gunner).cloned() else {
            return;
        };
        if up {
            let orientation = self
                .world
                .entity(vehicle)
                .map_or_else(Orientation::default, |e| e.orientation());
            let look = aim_direction(
                wrap_deg(input.yaw_deg + input.head_yaw_deg),
                input.pitch_deg,
            );
            if let Some((bearing, elevation)) = RingMount::angles_towards(orientation.unturn(look))
            {
                let (low, high) = mount.elevation_limits();
                state.target_bearing_deg = mount.bearing_within(bearing);
                state.target_elevation_deg = elevation.clamp(low, high);
            }
        }
        let launcher = &mount.launcher;
        let mut settings = state.settings.unwrap_or_else(|| Settings::new(launcher));
        let mut kept = state.settings.is_some();
        // The zero: one setting a tick while `zero_adjust` is held, through its `zeros_m`.
        // The presses of a gunner that is down are not the mount's: its seat asks nothing.
        if up && input.zero_adjust != 0 && launcher.zeros_m.is_some() {
            settings.step_zero(launcher, input.zero_adjust);
            kept = true;
        }
        // A press of `fire_mode` steps a launcher that declares modes to its next one.
        if up
            && input.fire_mode
            && launcher.fire_modes.is_some()
            && let Some(stored) = self.inputs.get_mut(&gunner)
        {
            stored.fire_mode = false;
            settings.next_mode(launcher);
            kept = true;
        }
        state.settings = kept.then_some(settings);
        // A press of `reload` refills it, as a character's launcher: with rounds left over
        // `reload_s`, empty `reload_empty_s` (else `reload_s`), never less than `rate_s`. The
        // press is spent whether or not it reloads: it changes nothing while a reload is under
        // way or when the magazine is full.
        if input.reload
            && let Some(stored) = self.inputs.get_mut(&gunner)
        {
            stored.reload = false;
            if up && !state.magazine.reloading && state.magazine.left < launcher.magazine {
                let seconds = if state.magazine.left == 0 {
                    crate::combat::empty_reload_s(launcher).max(launcher.rate_s)
                } else {
                    launcher.reload_s
                };
                state.magazine.reloading = true;
                state.magazine.ready_in_s = seconds;
            }
        }
    }

    /// The mounts whose gunner holds `fire` shoot: as [`Sim::shoot`] does for a character's
    /// launcher, from the mount's muzzle along its bore with the vehicle's velocity added.
    /// A gunner that is down or holds a body in its hands fires nothing; a weapon in its
    /// hands is down while it serves the mount, and the mount fires. The sound of each
    /// shot is the simulation's to spread; the events are the caller's.
    pub(crate) fn shoot_mounts(&mut self) -> Vec<crate::EventKind> {
        let mut events = Vec::new();
        let seats: Vec<MountAt> = self.mounts.keys().copied().collect();
        for at in seats {
            let Some(gunner) = self.occupant_of(at.vehicle, at.seat) else {
                continue;
            };
            let Some(mount) = self.ring_mount(at) else {
                continue;
            };
            let launcher = &mount.launcher;
            // The elevation of its zero is solved and kept, as a character's launcher's is:
            // before anything else of `self` is borrowed.
            let zero = self.mount_zero(at, launcher);
            let elevation_deg = self.cached_elevation(zero);
            let Some(input) = self.inputs.get(&gunner).cloned() else {
                continue;
            };
            let live = self.world.entity(gunner).is_some_and(|entity| {
                entity.character().is_some()
                    && !entity.is_down()
                    && !self.holding.contains_key(&gunner)
            }) && self.projectiles.len() < crate::combat::MAX_PROJECTILES;
            let Some(mut state) = self.mounts.get(&at).copied() else {
                continue;
            };
            let Some(aim) = self.mount_aim(at, &mount, state) else {
                continue;
            };
            let overshoot_s = state.settled_overshoot();
            state.overshoot_s = 0.0;
            let mut trigger: Option<(Settings, Pull, bool)> = None;
            let mut settings = state.settings;
            // A launcher with fire modes has a trigger, as a character's: what its mode makes
            // of the press and the hold.
            let wants = if launcher.fire_modes.is_some() && (input.fire || settings.is_some()) {
                let mut kept = settings.unwrap_or_else(|| Settings::new(launcher));
                let pull = kept
                    .trigger
                    .pull(input.fire, kept.mode(launcher), launcher.burst());
                let fires = live && pull.fires();
                settings = Some(kept);
                trigger = Some((kept, pull, fires));
                fires
            } else {
                live && input.fire
            };
            let Some(entity) = self.world.entity(gunner) else {
                continue;
            };
            let mut unknown: Option<String> = None;
            let pulled = if wants {
                match try_fire(
                    &self.field(),
                    entity,
                    launcher,
                    &mut state.magazine,
                    Shot {
                        shooter: gunner,
                        from: aim.muzzle,
                        yaw_deg: aim.yaw_deg,
                        pitch_deg: aim.pitch_deg,
                        number: 0,
                        id: self.next_projectile,
                        // The cradle holds the weapon: no posture and no motion of the gunner
                        // spreads its shots, and nothing kicks or sways its aim.
                        spread: 1.0,
                        aiming: input.aiming,
                        elevation_deg,
                        kick_mrad: [0.0; 2],
                        sway_mrad: [0.0; 2],
                        inherit: aim.velocity,
                    },
                    overshoot_s,
                ) {
                    Some(Ok(shot)) => Some(shot),
                    Some(Err(refusal)) => {
                        unknown = Some(match refusal {
                            Refusal::Unknown(round) => unknown_round(gunner, &round),
                            Refusal::Speed(why) => why,
                        });
                        None
                    }
                    None => None,
                }
            } else {
                None
            };
            let flies = pulled
                .as_ref()
                .is_some_and(|shot| matches!(shot.pulled, Pulled::Projectile(_)));
            let blank = matches!(
                pulled.as_ref().map(|shot| &shot.pulled),
                Some(Pulled::Blank)
            );
            let mut fired: Option<Fired> = None;
            let mut round: Option<String> = None;
            if let Some(PulledShot {
                pulled: what,
                fired: what_fired,
                round: what_round,
                case: _,
            }) = pulled
            {
                if let Pulled::Projectile(projectile) = what {
                    self.next_projectile = self.next_projectile.saturating_add(1);
                    self.projectiles.push(*projectile);
                }
                if let Some((kept, pull, _)) = trigger.as_mut() {
                    kept.trigger.shot(*pull);
                    settings = Some(*kept);
                }
                fired = Some(what_fired);
                round = what_round;
            }
            state.settings = settings;
            if let Some(fired) = fired {
                self.record_shots(crate::Shots {
                    entity: gunner,
                    tick: self.tick.saturating_add(1),
                    fired,
                    point: aim.muzzle,
                    selector: None,
                    round: round.clone(),
                    mount: true,
                });
                let source = self.world.entity(gunner).and_then(|entity| {
                    self.shot_source(entity, launcher, aim.muzzle, round.as_deref())
                });
                if flies || blank {
                    self.reveal(gunner);
                    events.extend(self.start(
                        Some(gunner),
                        aim.muzzle,
                        source,
                        self.tick,
                        round.as_deref(),
                    ));
                }
                self.dry_pulled.remove(&gunner);
            } else if let Some(round) = unknown {
                if self.unnamed_ammo.insert((gunner, round.clone())) {
                    self.problem(unknown_round(gunner, &round));
                }
            } else if wants && state.magazine.left == 0 {
                // Pulled on an empty magazine: said once per pull, while it lasts.
                if self.dry_pulled.insert(gunner) {
                    self.record_shots(crate::Shots {
                        entity: gunner,
                        tick: self.tick.saturating_add(1),
                        fired: Fired::DRY,
                        point: aim.muzzle,
                        selector: None,
                        round: None,
                        mount: true,
                    });
                }
            } else {
                self.dry_pulled.remove(&gunner);
            }
            self.mounts.insert(at, state);
        }
        events
    }

    /// The zero the launcher of the mount `at` aims with: the setting of its `zeros_m` the
    /// gunner chose, else its `zero_m`; `None` when it has neither.
    pub(crate) fn mount_zero(
        &self,
        at: MountAt,
        launcher: &gamecraft_world::Launcher,
    ) -> Option<crate::aim::Zero> {
        let settings = self.mounts.get(&at).and_then(|state| state.settings);
        let zero_m = match settings {
            Some(settings) => settings.zero_m(launcher)?,
            None => Settings::new(launcher).zero_m(launcher)?,
        };
        Some(crate::aim::Zero::at(launcher, zero_m))
    }

    /// The settings of the launcher of the mount the character `id` serves, when it serves
    /// one; `None` on foot, in a seat without a mount, or while nothing was pressed.
    pub(crate) fn mount_settings_of(&self, id: EntityId) -> Option<Settings> {
        let at = self.mount_at(id)?;
        self.mounts.get(&at)?.settings
    }

    /// What the mounts keep, in id order of the vehicles and the seats: only while any mount
    /// has had a gunner, so a world where nobody serves one hashes as it did before.
    pub(crate) fn hash_mounts(&self, hasher: &mut StateHasher) {
        if self.mounts.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_MOUNTS);
        hasher.write_u64(self.mounts.len() as u64);
        for (at, state) in &self.mounts {
            hasher.write_u64(at.vehicle.0);
            hasher.write_u64(at.seat as u64);
            hasher.write_f64(state.bearing_deg);
            hasher.write_f64(state.elevation_deg);
            hasher.write_f64(state.target_bearing_deg);
            hasher.write_f64(state.target_elevation_deg);
            hasher.write_u64(u64::from(state.magazine.left));
            hasher.write_u64(state.magazine.shots);
            hasher.write_f64(state.magazine.ready_in_s);
            hasher.write_bool(state.magazine.reloading);
            match state.settings {
                Some(settings) => {
                    hasher.write_bool(true);
                    hasher.write_u64(u64::from(settings.mode));
                    hasher.write_u64(u64::from(settings.zero));
                    hasher.write_bool(settings.trigger.held_before);
                    hasher.write_u64(u64::from(settings.trigger.burst_left));
                }
                None => hasher.write_bool(false),
            }
        }
    }

    /// A mount keeps what it kept over a change of the world while playing, where its seat
    /// is still a seat of the same id with a mount; one whose seat changed under it starts
    /// again. `before` is the world the take-over started from.
    pub(crate) fn keep_mounts(&mut self, before: &gamecraft_world::World) {
        let kept = std::mem::take(&mut self.mounts);
        for (mut at, mut state) in kept {
            let taken = before
                .entity(at.vehicle)
                .and_then(|entity| entity.vehicle())
                .and_then(|vehicle| vehicle.seats.get(at.seat));
            let Some(taken) = taken else {
                continue;
            };
            let still = self
                .world
                .entity(at.vehicle)
                .and_then(|entity| entity.vehicle())
                .and_then(|vehicle| {
                    vehicle
                        .seats
                        .iter()
                        .position(|seat| seat.id == taken.id && seat.mount.is_some())
                });
            let Some(index) = still else {
                continue;
            };
            let launcher = self
                .world
                .entity(at.vehicle)
                .and_then(|entity| entity.vehicle())
                .and_then(|vehicle| vehicle.seats.get(index))
                .and_then(|seat| seat.mount.as_ref())
                .map(|mount| &mount.launcher);
            if let Some(launcher) = launcher {
                state.magazine.left = state.magazine.left.min(launcher.magazine);
            }
            at.seat = index;
            self.mounts.insert(at, state);
        }
    }
}
