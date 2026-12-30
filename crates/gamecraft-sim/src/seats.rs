//! Seats (`docs/design/physics.md`, *Seats*): a character takes a seat of a vehicle, moves
//! with it, drives it from a driver's seat with its own input ([`crate::Input`]), and leaves
//! it. The seats of a vehicle, how far a seat is entered from and what the prompt says are
//! data of the `vehicle` component ([`gamecraft_world::Vehicle`]); this module is the running
//! world's side of it: who sits where, where the seat puts a character each tick, the ground
//! it leaves onto, and what the drivers ask of their vehicles. From the tick the one in a
//! seat is down, its seat asks nothing ([`Sim::seats_of_the_down_let_go`]) and its body stays
//! where the seat has it ([`BodyPlace`]): it slumps in the seat, and nothing takes it out.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::{DQuat, DVec3, Portable, StateHasher, wrap_deg, yaw_forward};
use gamecraft_world::{Character, Entity, EntityId, HandParts, HandPoint, Seat, SeatFit, World};

use crate::events::EventKind;
use crate::motion::Surroundings;
use crate::physics::VehicleInput;
use crate::{Body, FALL_FLOOR_M, Input, Posture, STEP_HEIGHT_M, Seated, Sim, SimError};

/// Most a character leaving a seat drops from its exit point to the ground it lands on,
/// metres.
pub const EXIT_DROP_MAX_M: f64 = 3.0;
/// How far from a seat's exit point the nearest free ground is looked for, metres.
pub const EXIT_SEARCH_MAX_M: f64 = 2.5;
/// The step between the rings of that search, metres.
const EXIT_SEARCH_STEP_M: f64 = 0.5;

/// How far the capsule of a body that sits in a seat reaches over its eyes, metres: the crown
/// of a head is about that over its eyes (the engine's mannequin sits with its eyes 1.19 m
/// and the top of its head 1.37 m over its base). A round meets the body of the one in a
/// seat from its seat's base to here, up or down ([`SeatedPlace::capsule`]).
pub const SEATED_CAPSULE_OVER_EYE_M: f64 = 0.2;
/// How far the head of a body that slumps in its seat is under the eyes of one that sits up
/// in it, metres: a torso folded over a wheel or against a door, its head hanging, drops the
/// eyes by about a third of a metre. The eye of the one in the seat and the view of a player
/// down in a seat go down by it ([`SeatedPlace::eye`]); its chest by [`SLUMPED_CHEST_SHARE`]
/// of it.
pub const SLUMPED_HEAD_DROP_M: f64 = 0.35;
/// How far the chest of a body that slumps in its seat goes down, as a share of the head's
/// way ([`SLUMPED_HEAD_DROP_M`]): the chest is the middle of the torso, which folds about the
/// hips, and goes half the way of what stands on its top ([`SeatedPlace::chest`]).
pub const SLUMPED_CHEST_SHARE: f64 = 0.5;
/// The most the capsule of a body in a seat reaches over its base, as a multiple of the
/// character's standing height: a seat whose `eye` is further than that over its base names
/// nonsense (a periscope's eye is 2.6 m, under three heights of a crouching man), and the body
/// is still a body at the seat, never a capsule a kilometre long that every round and every
/// query would meet.
pub const SEATED_CAPSULE_MAX_HEIGHTS: f64 = 3.0;

/// The seats in use in the state hash: written only while anybody sits in one.
pub const HASH_MARK_SEATS: u64 = 0x5EA7_5EA7_0000_0001;
/// The mark of the pedals and the buttons a seated driver's input gained with step 3.
const HASH_MARK_SEATS_PEDALS: u64 = 0x5EA7_5EA7_0000_0003;

/// A point of the vehicle's own frame, in the world at the entity's pose.
pub(crate) fn in_world(entity: &Entity, local: [f64; 3]) -> [f64; 3] {
    let q: DQuat = entity.orientation().quaternion();
    let v: DVec3 = q * DVec3::from_array(local);
    [
        entity.position[0] + v.x,
        entity.position[1] + v.y,
        entity.position[2] + v.z,
    ]
}

/// The facing of a character in `seat` of `entity`: the vehicle's yaw and the seat's own.
pub(crate) fn seat_yaw(entity: &Entity, seat: &Seat) -> f64 {
    wrap_deg(entity.rotation_y_deg + seat.yaw_deg)
}

/// The horizontal distance between two points, metres.
pub(crate) fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The free seat with a door of the vehicle `entity` nearest to `from`, by index, and how far
/// it is along the ground, metres: the seat an entry that names none takes (the first of the
/// list on a tie). `occupants` says who sits where ([`Sim::seat_occupants`]). `None` when no
/// such seat is free.
fn nearest_free_seat(
    entity: &Entity,
    from: [f64; 3],
    occupants: &[Option<EntityId>],
) -> Option<(usize, f64)> {
    entity
        .vehicle()?
        .seats
        .iter()
        .enumerate()
        .filter(|(index, seat)| seat.door && occupants.get(*index).copied().flatten().is_none())
        .map(|(index, seat)| (index, horizontal(from, in_world(entity, seat.position))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The ids of a list, quoted and comma-separated.
fn quoted(ids: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    ids.into_iter()
        .map(|id| format!("{:?}", id.as_ref()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The step of the way out of a seat, metres: the path to a place is walked in these.
const EXIT_PATH_STEP_M: f64 = 0.1;
/// The sideways offset of a place tried on each ring, metres.
const EXIT_SIDE_M: f64 = 0.5;

/// The nearest place a character stands on, leaving a seat at the exit point `exit`: the point
/// itself when the ground under it is a step up or a bounded drop, no solid is in the way and
/// there is room to stand; else the first such place on the way out from the vehicle
/// ([`outward`]), in rings of [`EXIT_SEARCH_STEP_M`] out to [`EXIT_SEARCH_MAX_M`], straight
/// on and half a metre to either side, and only where the path from the exit point is clear.
/// North round with the clock when the exit point is over the vehicle's base. The same on
/// every run.
fn free_ground(
    around: &Surroundings<'_>,
    exit: [f64; 3],
    outward: [f64; 2],
    character: &Character,
    posture: &Posture,
) -> Option<[f64; 3]> {
    // The path is walked by a slimmer character than the one that stands: the exit point may
    // lie within its reach of the vehicle's own body, which is no wall between it and the
    // ground beside.
    let slim = Character {
        radius_m: EXIT_PATH_STEP_M,
        ..character.clone()
    };
    let stands = |x: f64, z: f64| -> Option<[f64; 3]> {
        let p = [x, z];
        let ground = around.ground(x, z, exit[1] + STEP_HEIGHT_M);
        let bounded = ground.is_finite()
            && ground > 0.5 * FALL_FLOOR_M
            && ground >= exit[1] - EXIT_DROP_MAX_M
            && ground <= exit[1] + STEP_HEIGHT_M;
        if !bounded {
            return None;
        }
        let clear = around.push_out(p, ground, character, posture) == p
            && around
                .room(p, ground, character, character.height_m, character.height_m)
                .is_none();
        clear.then_some([x, ground, z])
    };
    let path_clear = |to: [f64; 2]| -> bool {
        let (dx, dz) = (to[0] - exit[0], to[1] - exit[2]);
        let steps = ((dx * dx + dz * dz).sqrt() / EXIT_PATH_STEP_M).ceil();
        for n in 1..=steps as u64 {
            let share = n as f64 / steps;
            let (x, z) = (exit[0] + dx * share, exit[2] + dz * share);
            // The surface along the way, however high it rises: a push at its height.
            let ground = around.surface(x, z, exit[1] + STEP_HEIGHT_M);
            if !ground.is_finite() || around.push_out([x, z], ground, &slim, posture) != [x, z] {
                return false;
            }
        }
        true
    };
    if let Some(at) = stands(exit[0], exit[2]) {
        return Some(at);
    }
    let side = [-outward[1], outward[0]];
    let mut radius = EXIT_SEARCH_STEP_M;
    while radius <= EXIT_SEARCH_MAX_M + 1e-9 {
        for lateral in [0.0, -EXIT_SIDE_M, EXIT_SIDE_M] {
            let to = [
                exit[0] + outward[0] * radius + side[0] * lateral,
                exit[2] + outward[1] * radius + side[1] * lateral,
            ];
            if let Some(at) = stands(to[0], to[1])
                && path_clear(to)
            {
                return Some(at);
            }
        }
        radius += EXIT_SEARCH_STEP_M;
    }
    None
}

/// The way out of a seat at `exit` of the vehicle whose base is at `base`: from the base
/// through the exit point, as a unit vector; the vehicle's own backward when the exit point is
/// over the base.
pub(crate) fn outward(base: [f64; 3], exit: [f64; 3], yaw_deg: f64) -> [f64; 2] {
    let (dx, dz) = (exit[0] - base[0], exit[2] - base[2]);
    let length = (dx * dx + dz * dz).sqrt();
    if length < 1e-6 {
        let f = yaw_forward(yaw_deg);
        [-f.x, -f.z]
    } else {
        [dx / length, dz / length]
    }
}

/// The character's input as the vehicle's own input: what a driver asks of it.
pub(crate) fn asked(input: &Input) -> VehicleInput {
    VehicleInput {
        throttle: input.throttle,
        steer: input.steer,
        brake: input.brake,
        handbrake: input.handbrake,
        clutch: input.clutch,
        gear_up: input.gear_up,
        gear_down: input.gear_down,
        diff_lock: input.diff_lock,
        pressed: [false; 3],
    }
}

/// Whether `who` may sit down: a character of the running world that is up and on foot. The
/// reason it may not, as a sentence.
fn on_foot(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    who: EntityId,
) -> Result<(), SimError> {
    let Some(me) = world.entity(who) else {
        return Err(SimError::NoEntity(who));
    };
    if me.character().is_none() {
        return Err(SimError::NotACharacter(who));
    }
    if me.is_down() {
        return Err(SimError::BadInput(format!(
            "entity {who} is down and takes no seat; revive it first"
        )));
    }
    if let Some(now) = bodies.get(&who).and_then(|b| b.seated)
        && let Some(entity) = world.entity(now.vehicle)
        && let Some(seat) = entity.vehicle().and_then(|v| v.seats.get(now.index))
    {
        return Err(SimError::BadInput(format!(
            "entity {who} already sits in seat \"{}\" of entity {}; vehicle.exit lets it leave first",
            seat.id, now.vehicle
        )));
    }
    Ok(())
}

/// How a character is posed in its seat, as a host draws it ([`Sim::seat_pose`];
/// `docs/design/animation.md`, *Sitting*): plain data of the seat, nothing of it hashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatPose {
    /// The seat is a driver's: its hands go to the wheel.
    pub driver: bool,
    /// Its occupant stands ([`Seat::posture`]): drawn standing on the seat's floor.
    pub stands: bool,
    /// The seat's cushion and feet in the occupant's own frame ([`Seat::fit`]); `None`: the
    /// seated pose of a seat without them.
    pub fit: Option<SeatFit>,
    /// Which way the one in the seat falls asleep, so to say: when it goes down in a seat
    /// that does not drive, it tips to that side of its own frame (+1 its right, -1 its left),
    /// away from the nearer side of the vehicle, so its head stays inside; 0 when the seat is
    /// on the vehicle's middle line or its side is unknown, and it folds forward instead
    /// (`gamecraft_render::seated::Skeleton::slumps`). A driver's seat ignores it: a driver
    /// folds over its wheel.
    pub lean: f64,
}

/// Which way the one in `seat` tips when it goes down in it: away from the nearer side of
/// the vehicle, in the occupant's own frame (+1 its right, -1 its left, 0: it folds
/// forward). A seat left of the vehicle's middle line (`position[0] < 0`) tips right, one
/// right of it tips left, one on it folds forward; the seat's own turn takes the vehicle's
/// side into the occupant's frame (a seat turned 180 degrees has its right where the
/// vehicle's left is).
pub(crate) fn lean_of(seat: &Seat) -> f64 {
    if seat.is_driver() {
        return 0.0;
    }
    let x = seat.position[0];
    if !x.is_finite() || x == 0.0 {
        return 0.0;
    }
    // The vehicle's +x in the occupant's frame, as the seat is turned: the share of it
    // along the occupant's own right.
    let cos = gamecraft_math::deg_to_rad(seat.yaw_deg).pcos();
    // A yaw about +Y carries +X towards -Z; the occupant's right in the vehicle is
    // (cos, 0, -sin), so the vehicle's +X along the occupant's right is cos.
    let right_of_vehicle = cos;
    let away = if x < 0.0 { 1.0 } else { -1.0 };
    if right_of_vehicle >= 0.0 { away } else { -away }
}

/// Which seat a character is in and where its hands go there, for a host that draws it
/// ([`Sim::seat_place`]): nothing of it is hashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatPlace {
    /// The vehicle, whose document says what else the seat asks of the picture
    /// ([`Seat::clip`]).
    pub vehicle: EntityId,
    /// The seat's place among the vehicle's seats.
    pub index: usize,
    /// Where each palm goes, the left one first, in the occupant's own frame (the origin under
    /// its feet, x its right, y up, z its back; metres), with the part that carries it as the
    /// last step left it ([`Seat::hands`]); `None`: where the pose has it.
    pub hands: [Option<[f64; 3]>; 2],
}

impl SeatPlace {
    /// Whether a hand of the occupant is on the vehicle: it then has no weapon of its own in
    /// its hands in a picture.
    pub fn holds(&self) -> bool {
        self.hands.iter().any(Option::is_some)
    }
}

/// The body of a character where it sits, as the simulation takes it when its seat says where
/// its eyes are ([`Sim::seated_body`]): its eyes and its chest, world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatedBody {
    /// Its eyes: where [`Sim::eye`] puts them.
    pub eye: [f64; 3],
    /// Its chest: as far from its eyes as a standing body's chest is from its eyes (the torso
    /// is rigid), so it goes where the eyes go; of a body that slumps, lower by its share of
    /// the head's way ([`SLUMPED_CHEST_SHARE`]).
    pub chest: [f64; 3],
}

/// Where a character's body is, as every reader in the simulation takes it: the one answer to
/// "is this body in a seat" ([`place_of`]), given to [`Posture::body_capsule`],
/// [`Posture::body_eye`] and [`Posture::body_chest`] in place of a bare `down`. Every reader
/// of a body asks it (`docs/design/physics.md`, *Seats*, *A body in a seat*): a round and the
/// cells it is found by, the queries, a hit zone, the eye, the chest others aim at, the ear,
/// a medic's reach, a closing door and a walker's avoidance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyPlace {
    /// On foot: its body as its posture has it, on its side where it is `down`.
    OnFoot {
        /// The character is down (dead, or down and alive): its body lies.
        down: bool,
    },
    /// In a seat of a vehicle: it stays in the seat, up or down ([`SeatedPlace`]).
    Seated(SeatedPlace),
}

impl BodyPlace {
    /// A character on foot that is `down` or not.
    pub fn on_foot(down: bool) -> BodyPlace {
        BodyPlace::OnFoot { down }
    }

    /// Whether the body is down, in a seat or on foot.
    pub fn is_down(&self) -> bool {
        match self {
            BodyPlace::OnFoot { down } => *down,
            BodyPlace::Seated(seat) => seat.down,
        }
    }
}

/// The body of a character in a seat, as every reader takes it (`docs/design/physics.md`,
/// *Seats*, *A body in a seat*; 2026-12-28): upright over the seat's base, as long as the seat
/// makes it, its eyes where the seat puts them. One that is down slumps in the seat: its head
/// is [`SLUMPED_HEAD_DROP_M`] lower, and nothing takes it out ([`Sim::exit`] or a pack's
/// trigger does); its capsule stays the seated one, so a round meets it where the picture has
/// it, inside the car.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeatedPlace {
    /// The seat's base in the world: where the seat puts the seated character (its position).
    pub base: [f64; 3],
    /// The way up of the seat: the vehicle's own up, a unit vector.
    pub up: [f64; 3],
    /// The eyes of a body that is up: where the seat puts them ([`seat_eye_of`]).
    pub eye: [f64; 3],
    /// The chest of a body that is up: as far from its eyes as a standing body's chest is from
    /// its eyes (the torso is rigid).
    pub chest: [f64; 3],
    /// How far the capsule of the body reaches over its base along `up`, metres: a body that
    /// sits to a little over its eyes ([`SEATED_CAPSULE_OVER_EYE_M`]); one that stands in its
    /// seat to its standing height.
    pub reach: f64,
    /// The body is down (dead, or down and alive): it slumps in the seat.
    pub down: bool,
}

impl SeatedPlace {
    /// The capsule a round, a query and a medic's reach meet of the body: from its base along
    /// the seat's up to its `reach`, as wide as the character (as thin as half its reach where
    /// that is less). A reach or a radius that is no size gives a capsule that meets nothing.
    pub fn capsule(&self, character: &Character) -> ([f64; 3], [f64; 3], f64) {
        let reach = positive(self.reach);
        let radius = positive(character.radius_m).min(0.5 * reach);
        let along = |metres: f64| {
            [
                self.base[0] + self.up[0] * metres,
                self.base[1] + self.up[1] * metres,
                self.base[2] + self.up[2] * metres,
            ]
        };
        (along(radius), along(reach - radius), radius)
    }

    /// The eye of the body in the seat: the seat's for one that is up; for one that slumps,
    /// that lower by [`SLUMPED_HEAD_DROP_M`] along the seat's up.
    pub fn eye(&self) -> [f64; 3] {
        self.under(self.eye, SLUMPED_HEAD_DROP_M)
    }

    /// The chest of the body in the seat: the seated chest for one that is up; for one that
    /// slumps, that lower by [`SLUMPED_CHEST_SHARE`] of the head's way.
    pub fn chest(&self) -> [f64; 3] {
        self.under(self.chest, SLUMPED_CHEST_SHARE * SLUMPED_HEAD_DROP_M)
    }

    /// `point` of a body that is up, lower by `drop` along the seat's up while it is down.
    fn under(&self, point: [f64; 3], drop: f64) -> [f64; 3] {
        if !self.down {
            return point;
        }
        [
            point[0] - self.up[0] * drop,
            point[1] - self.up[1] * drop,
            point[2] - self.up[2] * drop,
        ]
    }
}

/// The value if it is a size (a finite number above 0), else 0.
fn positive(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// The posture of the character `id` in a running world held as the `bodies` of its
/// characters: its body's, the default without one.
fn posture_of(bodies: &BTreeMap<EntityId, Body>, id: EntityId) -> Posture {
    bodies
        .get(&id)
        .map_or_else(Posture::default, |body| body.posture)
}

/// The seat the character `id` sits in, as a running world held as its `world` and the
/// `bodies` of its characters has it: its vehicle and the seat itself ([`Sim::seat_of`]).
fn seat_in<'a>(
    world: &'a World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
) -> Option<(&'a Entity, &'a Seat)> {
    let seated = bodies.get(&id)?.seated?;
    let vehicle = world.entity(seated.vehicle)?;
    let seat = vehicle.vehicle()?.seats.get(seated.index)?;
    Some((vehicle, seat))
}

/// The one place that says whether the body of the character `id` is in a seat, and where it
/// is ([`BodyPlace`]), in a running world held as its `world` and the `bodies` of its
/// characters: every reader of a body asks it. A character whose vehicle or seat is gone is on
/// foot where it stands (it is stood there from the next tick, [`Sim::seat_riders`]).
pub(crate) fn place_of(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
) -> BodyPlace {
    place_of_down(
        world,
        bodies,
        id,
        world.entity(id).is_some_and(Entity::is_down),
    )
}

/// [`place_of`] with the word of the caller on whether the body is down: a round that downs
/// a character in a tick leaves it standing to the other rounds of that tick
/// ([`crate::combat::Field::down`]).
pub(crate) fn place_of_down(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
    down: bool,
) -> BodyPlace {
    let Some(entity) = world.entity(id) else {
        return BodyPlace::on_foot(false);
    };
    let Some((vehicle, seat)) = seat_in(world, bodies, id) else {
        return BodyPlace::on_foot(down);
    };
    let Some(character) = entity.character() else {
        return BodyPlace::on_foot(down);
    };
    BodyPlace::Seated(seated_place(
        entity,
        character,
        &posture_of(bodies, id),
        vehicle,
        seat,
        down,
    ))
}

/// The body of a character in the seat `seat` of `vehicle`, up or down ([`SeatedPlace`]).
fn seated_place(
    entity: &Entity,
    character: &Character,
    posture: &Posture,
    vehicle: &Entity,
    seat: &Seat,
    down: bool,
) -> SeatedPlace {
    let base = entity.position;
    let up = up_of(vehicle);
    // A standing body's eyes and chest over the base, as its posture has them.
    let over_base = posture.eye(base, entity.rotation_y_deg, character);
    let chest_over_base = posture.chest(base, entity.rotation_y_deg, character);
    let over_base_along = base[0] * up[0] + base[1] * up[1] + base[2] * up[2];
    let (eye, reach) = match seat.seated_eye(character.height_m, character.eye_height_m) {
        // The seat says where its eyes are: as far over the base as they are, and a little
        // more.
        Some(eye) => {
            let eye = in_world(vehicle, eye);
            let rise = eye[0] * up[0] + eye[1] * up[1] + eye[2] * up[2] - over_base_along;
            (eye, rise + SEATED_CAPSULE_OVER_EYE_M)
        }
        // It names neither: a standing body's eyes over the base, along the seat's up. A body
        // that sits reaches a little over them; one that stands in its seat, its standing
        // height.
        None => {
            let rise = posture.eye_height(character);
            let reach = if seat.stands() {
                posture.collider_height(character)
            } else {
                rise + SEATED_CAPSULE_OVER_EYE_M
            };
            (
                [
                    base[0] + up[0] * rise,
                    base[1] + up[1] * rise,
                    base[2] + up[2] * rise,
                ],
                reach,
            )
        }
    };
    // A capsule that is no size (a seat whose numbers put its eyes under its base) is a
    // standing body's over the base, and one that is nonsense (a seat whose `eye` is at the
    // world's edge) no longer than [`SEATED_CAPSULE_MAX_HEIGHTS`] standing heights: a body at
    // the seat, something to meet, never a panic and never a capsule that fills the world.
    let stand = positive(posture.collider_height(character));
    let reach = if positive(reach) > 0.0 { reach } else { stand };
    let reach = if stand > 0.0 {
        reach.min(SEATED_CAPSULE_MAX_HEIGHTS * character.height_m.max(character.eye_height_m))
    } else {
        reach
    };
    // The torso is rigid: the chest goes where the eyes go.
    let chest = [
        chest_over_base[0] + eye[0] - over_base[0],
        chest_over_base[1] + eye[1] - over_base[1],
        chest_over_base[2] + eye[2] - over_base[2],
    ];
    SeatedPlace {
        base,
        up,
        eye,
        chest,
        reach,
        down,
    }
}

/// The way up of the vehicle `entity`: its own up in the world, a unit vector; the world's up
/// where the entity's is no direction.
fn up_of(entity: &Entity) -> [f64; 3] {
    let up = entity.orientation().turn([0.0, 1.0, 0.0]);
    let length = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
    if length.is_finite() && length > 1e-9 {
        [up[0] / length, up[1] / length, up[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Where the eyes of the character `id` seated in a seat with an `eye` or a `cushion` are
/// ([`Sim::seat_eye`]), in a running world held as its `world` and the `bodies` of its
/// characters.
pub(crate) fn seat_eye_of(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
) -> Option<[f64; 3]> {
    let (vehicle, seat) = seat_in(world, bodies, id)?;
    let character = world.entity(id)?.character()?;
    let eye = seat.seated_eye(character.height_m, character.eye_height_m)?;
    let turn: DQuat = vehicle.orientation().quaternion();
    Some((DVec3::from_array(vehicle.position) + turn * DVec3::from_array(eye)).to_array())
}

/// Where the eyes of the character `id` are while it sits in a seat with a `cushion`
/// ([`Sim::fitted_seat_eye`]), in a running world held as its `world` and the `bodies` of
/// its characters.
pub(crate) fn fitted_seat_eye_of(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
) -> Option<[f64; 3]> {
    let (_, seat) = seat_in(world, bodies, id)?;
    if seat.cushion.is_none() || seat.stands() {
        return None;
    }
    seat_eye_of(world, bodies, id)
}

/// Where the eyes of the character `id` are ([`Sim::eye`]), in a running world held as its
/// `world` and the `bodies` of its characters: the one place every reader of a character's
/// eyes asks, in the simulation and in what a behaviour decides. Of one in a seat, where the
/// seat puts them, lower when it is down ([`SeatedPlace::eye`]; 2026-12-28: until then a body
/// down in a seat without an `eye` or a `cushion` had its eyes turned on to its side, through
/// the wall of the car).
pub(crate) fn eye_of(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
) -> Option<[f64; 3]> {
    let entity = world.entity(id)?;
    let character = entity.character()?;
    Some(posture_of(bodies, id).body_eye(
        entity.position,
        entity.rotation_y_deg,
        character,
        place_of(world, bodies, id),
    ))
}

/// The body of the character `id` where it sits ([`Sim::seated_body`]), in a running world
/// held as its `world` and the `bodies` of its characters: only in a seat that says where its
/// eyes are; in any other the body is read where the seat has it all the same
/// ([`place_of`]), and this says nothing of it, as ever.
pub(crate) fn seated_body_of(
    world: &World,
    bodies: &BTreeMap<EntityId, Body>,
    id: EntityId,
) -> Option<SeatedBody> {
    seat_eye_of(world, bodies, id)?;
    let BodyPlace::Seated(seat) = place_of(world, bodies, id) else {
        return None;
    };
    Some(SeatedBody {
        eye: seat.eye(),
        chest: seat.chest(),
    })
}

impl Sim {
    /// The seat the character `id` sits in, `None` on foot.
    pub fn seated(&self, id: EntityId) -> Option<Seated> {
        self.bodies.get(&id)?.seated
    }

    /// The vehicle and the seat that `seated` names, as the running world holds them: `None`
    /// once the vehicle, its component or the seat is gone.
    pub fn seat_of(&self, seated: Seated) -> Option<(&Entity, &Seat)> {
        let entity = self.world.entity(seated.vehicle)?;
        let seat = entity.vehicle()?.seats.get(seated.index)?;
        Some((entity, seat))
    }

    /// Where the eyes of the player seated in a seat with an `eye` or a `cushion` are, world
    /// metres: the seat's eye, else over its cushion by the rise of a sitting body's eyes
    /// ([`Seat::seated_eye`], since 2026-12-09), in the vehicle's own frame, turned and moved
    /// as the running world has the vehicle ([`Sim::eye`]). `None` on foot and in a seat with
    /// neither, or one whose occupant stands, whose player's eyes are a standing body's over
    /// the seat's base. Asking leaves the state hash as it was.
    pub fn seat_eye(&self, id: EntityId) -> Option<[f64; 3]> {
        seat_eye_of(&self.world, &self.bodies, id)
    }

    /// The body of the character `id` where it sits, while it sits in a seat that says where
    /// its eyes are (its `eye`, or its `cushion`: [`Sim::seat_eye`], since 2026-12-09): its
    /// eyes, where [`Sim::eye`] puts them, and its chest, as far from them as a standing
    /// body's chest is from its eyes. Perception ([`crate::perception`]) sees it by them and
    /// a cover query ([`crate::cover`]) weighs the place it sits by them. `None` on foot and
    /// in any other seat, whose body is a standing one's over the seat's base, as it always
    /// was. Asking leaves the state hash as it was.
    pub fn seated_body(&self, id: EntityId) -> Option<SeatedBody> {
        seated_body_of(&self.world, &self.bodies, id)
    }

    /// How far above where a behaviour last knew the character `id` (its chest) its eyes are,
    /// for a cover judged from where it sees ([`ai::Ai::threats`], [`ai::eye_rise`]): of one
    /// seated in a seat that says where its eyes are, its seated eyes' height over its seat's
    /// base less that standing chest (since 2026-12-09); of everybody else a standing
    /// character's, as ever. 0 for anything that is not a character.
    pub fn eye_rise(&self, id: EntityId) -> f64 {
        crate::ai::eye_rise_in(&self.world, &self.bodies, id)
    }

    /// Where the eyes of the character `id` are while it sits in a seat with a `cushion`
    /// ([`Sim::seat_eye`]): the eyes its own weapon aims from ([`Sim::bore`]). `None` on foot
    /// and in any other seat, whose shots leave from a standing body's eyes over the seat's
    /// base, as they always did, so every world written before the field is shot as it was.
    pub fn fitted_seat_eye(&self, id: EntityId) -> Option<[f64; 3]> {
        fitted_seat_eye_of(&self.world, &self.bodies, id)
    }

    /// How the character `id` is posed in its seat, for a host that draws it
    /// (`docs/design/animation.md`, *Sitting*): `None` on foot. Asking changes nothing.
    pub fn seat_pose(&self, id: EntityId) -> Option<SeatPose> {
        let (_, seat) = self.seat_of(self.seated(id)?)?;
        Some(SeatPose {
            driver: seat.is_driver(),
            stands: seat.stands(),
            fit: seat.fit(),
            lean: lean_of(seat),
        })
    }

    /// The seat the character `id` is in and where its hands go, for a host that draws it
    /// ([`SeatPlace`]; `docs/design/animation.md`, *Hands on the vehicle*): `None` on foot.
    /// Asking changes nothing.
    pub fn seat_place(&self, id: EntityId) -> Option<SeatPlace> {
        let seated = self.seated(id)?;
        let (vehicle, seat) = self.seat_of(seated)?;
        let place = SeatPlace {
            vehicle: seated.vehicle,
            index: seated.index,
            hands: [None; 2],
        };
        let Some(hands) = &seat.hands else {
            return Some(place);
        };
        let occupant = self.world.entity(id)?;
        let mount = self.mount(seated.vehicle, seated.index);
        let parts = HandParts {
            bearing_deg: mount.as_ref().map_or(0.0, |m| m.bearing_deg),
            elevation_deg: mount.as_ref().map_or(0.0, |m| m.elevation_deg),
            steering_deg: self.steering_wheel_deg(seated).unwrap_or(0.0),
        };
        let turn: DQuat = vehicle.orientation().quaternion();
        let own: DQuat = occupant.orientation().quaternion();
        let base = DVec3::from_array(vehicle.position) - DVec3::from_array(occupant.position);
        let local = |hand: HandPoint| {
            let at = hand.now(seat.mount.as_ref(), seat.steering_wheel.as_ref(), &parts);
            let at = own.inverse() * (base + turn * DVec3::from_array(at));
            at.is_finite().then(|| at.to_array())
        };
        Some(SeatPlace {
            hands: [hands.left.and_then(local), hands.right.and_then(local)],
            ..place
        })
    }

    /// How far the steering wheel of the seat `seated` names is turned, degrees, positive to
    /// the left ([`gamecraft_world::SteeringWheel::turned_deg`]): with the angle its vehicle's
    /// wheels are steered to. `None` for a seat without one.
    pub fn steering_wheel_deg(&self, seated: Seated) -> Option<f64> {
        let (vehicle, seat) = self.seat_of(seated)?;
        let wheel = seat.steering_wheel.as_ref()?;
        let steer_deg = self
            .physics
            .vehicle(seated.vehicle)
            .map_or(0.0, |state| state.steer_deg);
        Some(wheel.turned_deg(steer_deg, vehicle.vehicle()?.max_steer_deg))
    }

    /// Where the character `id` sits, for a host that poses it
    /// (`docs/design/animation.md`, *Sitting*): `Some(true)` in a seat whose role is a
    /// driver's, `Some(false)` in any other, `None` on foot. Asking changes nothing.
    pub fn seated_as_driver(&self, id: EntityId) -> Option<bool> {
        self.seat_of(self.seated(id)?)
            .map(|(_, seat)| seat.is_driver())
    }

    /// Whether the character `id` may use the weapon it carries of its own: a seat's
    /// `weapons` says so of whoever sits in it ([`Seat::weapons`]; `docs/design/physics.md`,
    /// *Seats*). True on foot, in a seat whose `weapons` is true and in one that is gone
    /// (the character is about to stand where it was); false in a seat whose `weapons` is
    /// false, from the tick the character sits there. It says nothing of a seat's ring mount,
    /// which its gunner serves whatever `weapons` says, and nothing of anything else that
    /// keeps a weapon from firing (a run, a reload, a body in the hands). A read: asking
    /// changes no state.
    pub fn may_use_own_weapon(&self, id: EntityId) -> bool {
        self.seated(id)
            .and_then(|seated| self.seat_of(seated))
            .is_none_or(|(_, seat)| seat.own_weapons())
    }

    /// Who sits in each seat of the `vehicle`: one entity per seat, `None` for a free one.
    pub fn seat_occupants(&self, vehicle: EntityId) -> Vec<Option<EntityId>> {
        let seats = self
            .world
            .entity(vehicle)
            .and_then(|e| e.vehicle())
            .map_or(0, |v| v.seats.len());
        let mut out = vec![None; seats];
        for (id, body) in &self.bodies {
            if let Some(seated) = body.seated
                && seated.vehicle == vehicle
                && let Some(slot) = out.get_mut(seated.index)
            {
                *slot = Some(*id);
            }
        }
        out
    }

    /// Where, in the world, the seat of `vehicle` is that a character standing at `from` gets
    /// into by its `interact`: the one [`Sim::enter`] takes when no seat is named. `None` when
    /// no seat with a door is free within the vehicle's `enter_reach_m`.
    pub(crate) fn seat_to_enter(&self, vehicle: &Entity, from: [f64; 3]) -> Option<[f64; 3]> {
        let component = vehicle.vehicle()?;
        // Who sits where is asked only beside a vehicle: every other one is out of reach.
        nearest_free_seat(vehicle, from, &[]).filter(|(_, d)| *d <= component.enter_reach_m)?;
        let occupants = self.seat_occupants(vehicle.id);
        let (index, _) = nearest_free_seat(vehicle, from, &occupants)?;
        Some(in_world(vehicle, component.seats.get(index)?.position))
    }

    /// Who sits in the seat of index `index` of the `vehicle`: `None` when it is free. The
    /// lowest id when there would be more than one (there never is).
    pub fn occupant_of(&self, vehicle: EntityId, index: usize) -> Option<EntityId> {
        self.bodies
            .iter()
            .find(|(_, body)| body.seated == Some(Seated { vehicle, index }))
            .map(|(id, _)| *id)
    }

    /// Puts the character `who` in a seat of `vehicle`: the seat of id `seat`, or the nearest
    /// free one with a door within the vehicle's `enter_reach_m` when it is left out (a seat
    /// without a door, as a gunner's on the roof, is reached from inside by [`Sim::change_seat``]).
    /// The seat's index.
    pub fn enter(
        &mut self,
        who: EntityId,
        vehicle: EntityId,
        seat: Option<&str>,
    ) -> Result<usize, SimError> {
        let me = self.world.entity(who).ok_or(SimError::NoEntity(who))?;
        on_foot(&self.world, &self.bodies, who)?;
        let entity = self
            .world
            .entity(vehicle)
            .ok_or(SimError::NoEntity(vehicle))?;
        let component = entity.vehicle().ok_or(SimError::NotAVehicle(vehicle))?;
        if component.seats.is_empty() {
            return Err(SimError::BadInput(format!(
                "entity {vehicle} has no seats; give it some with vehicle.set {{seats: [...]}}"
            )));
        }
        if self.physics.vehicle(vehicle).is_err() {
            return Err(SimError::BadInput(format!(
                "entity {vehicle}'s vehicle is not in the physics world (vehicle.inspect says why), so nobody sits in it"
            )));
        }
        let reach = component.enter_reach_m;
        let occupants = self.seat_occupants(vehicle);
        let distance = |seat: &Seat| horizontal(me.position, in_world(entity, seat.position));
        let index = match seat {
            Some(id) => {
                let Some((index, place)) = component.seat(id) else {
                    return Err(SimError::BadInput(format!(
                        "`seat` is {id:?}: entity {vehicle} has no seat with that id; its seats are {}",
                        quoted(component.seats.iter().map(|s| &s.id))
                    )));
                };
                if !place.door {
                    let doors: Vec<&str> = component
                        .seats
                        .iter()
                        .enumerate()
                        .filter(|(index, seat)| {
                            seat.door && occupants.get(*index).copied().flatten().is_none()
                        })
                        .map(|(_, seat)| seat.id.as_str())
                        .collect();
                    return Err(SimError::BadInput(format!(
                        "seat {id:?} of entity {vehicle} has no door: it is reached from inside, by \
                         seat_next or seat_previous; the free seats with a door are {}",
                        quoted(doors.iter().copied())
                    )));
                }
                if let Some(other) = occupants.get(index).copied().flatten() {
                    return Err(SimError::BadInput(format!(
                        "seat {id:?} of entity {vehicle} is taken by entity {other}; the free seats are {}",
                        quoted(
                            component
                                .seats
                                .iter()
                                .enumerate()
                                .filter(|(index, _)| occupants
                                    .get(*index)
                                    .copied()
                                    .flatten()
                                    .is_none())
                                .map(|(_, s)| &s.id)
                        )
                    )));
                }
                let d = distance(place);
                if d > reach {
                    return Err(SimError::BadInput(format!(
                        "seat {id:?} of entity {vehicle} is {d:.1} m from entity {who}: a seat is entered within {reach} m (entity {vehicle}'s enter_reach_m); come closer"
                    )));
                }
                index
            }
            None => {
                let nearest = nearest_free_seat(entity, me.position, &occupants);
                let Some((index, d)) = nearest else {
                    let taken: Vec<String> = occupants
                        .iter()
                        .flatten()
                        .map(|id| format!("{id}"))
                        .collect();
                    let doorless: Vec<&str> = component
                        .seats
                        .iter()
                        .enumerate()
                        .filter(|(index, seat)| {
                            !seat.door && occupants.get(*index).copied().flatten().is_none()
                        })
                        .map(|(_, seat)| seat.id.as_str())
                        .collect();
                    return Err(SimError::BadInput(if doorless.is_empty() {
                        format!(
                            "entity {vehicle} has {} seats and all are taken (by entities {})",
                            component.seats.len(),
                            taken.join(", ")
                        )
                    } else {
                        format!(
                            "entity {vehicle} has {} seats and every seat with a door is taken (by \
                             entities {}); its seats without one, {}, are reached from inside",
                            component.seats.len(),
                            taken.join(", "),
                            quoted(doorless.iter().copied())
                        )
                    }));
                };
                if d > reach {
                    return Err(SimError::BadInput(format!(
                        "the nearest free seat {:?} of entity {vehicle} is {d:.1} m from entity {who}: a seat is entered within {reach} m (entity {vehicle}'s enter_reach_m); come closer",
                        component.seats.get(index).map_or("", |seat| &seat.id)
                    )));
                }
                index
            }
        };
        self.sit(who, vehicle, index)?;
        Ok(index)
    }

    /// Seats `who` in the vehicle's `index`th seat: its body, its place, its treatment and
    /// its event.
    fn sit(&mut self, who: EntityId, vehicle: EntityId, index: usize) -> Result<(), SimError> {
        let id = self.seat_body(who, vehicle, index)?;
        let tick = self.tick;
        if let Some(kind) = self.interrupt_for_a_seat(who, tick) {
            self.push_event(tick, kind);
        }
        self.push_event(
            tick,
            EventKind::Entered {
                who,
                target: vehicle,
                seat: id,
            },
        );
        Ok(())
    }

    /// Puts the body of `who` in the vehicle's `index`th seat, where an entry and a kept
    /// world's start both begin ([`Sim::sit`], [`Sim::restore_seats`]): seated, in its default
    /// posture, neither vaulting nor climbing, moving with the vehicle (its velocity, so at
    /// rest where the vehicle rests) and placed at the seat, facing its way. The id of the
    /// seat. Nothing is said of it here: no treatment is interrupted and no event is raised.
    pub(crate) fn seat_body(
        &mut self,
        who: EntityId,
        vehicle: EntityId,
        index: usize,
    ) -> Result<String, SimError> {
        let (position, yaw, id) = {
            let (entity, seat) = self
                .seat_of(Seated { vehicle, index })
                .ok_or(SimError::NotAVehicle(vehicle))?;
            (
                in_world(entity, seat.position),
                seat_yaw(entity, seat),
                seat.id.clone(),
            )
        };
        let velocity = self
            .physics
            .velocity(vehicle)
            .map_or([0.0; 3], |v| v.linear);
        if !self.bodies.contains_key(&who) {
            return Err(SimError::NotACharacter(who));
        }
        // A body it dragged is let go of: its hands go to the seat ([`crate::drag`]).
        if let Some(target) = self.dragging.remove(&who) {
            let tick = self.tick;
            self.push_event(
                tick,
                EventKind::BodyReleased {
                    who,
                    target,
                    reason: crate::drag::ReleaseReason::Seated,
                },
            );
        }
        let Some(body) = self.bodies.get_mut(&who) else {
            return Err(SimError::NotACharacter(who));
        };
        body.seated = Some(Seated { vehicle, index });
        body.posture = Posture::default();
        body.vaulting = None;
        body.climbing = None;
        body.velocity = velocity;
        body.grounded = false;
        if let Some(entity) = self.world.entity_mut(who) {
            entity.position = position;
            entity.rotation_y_deg = yaw;
        }
        Ok(id)
    }

    /// Moves the character `who`, seated in a vehicle, to the next seat of the vehicle
    /// (`forward`) or the one before, round the list from the seat it is in: the first free
    /// one met, as a press of `seat_next` or `seat_previous` in its input asks. It keeps the
    /// vehicle's speed and faces the new seat's way, as entering a seat does. The id of the
    /// seat it sits in now. Refused for a character on foot or down, for a vehicle of one
    /// seat, and when every other seat is taken.
    pub fn change_seat(&mut self, who: EntityId, forward: bool) -> Result<String, SimError> {
        let seated = self
            .bodies
            .get(&who)
            .and_then(|b| b.seated)
            .ok_or_else(|| {
                SimError::BadInput(format!(
                    "entity {who} sits in no seat; there is no other seat to take"
                ))
            })?;
        let vehicle = seated.vehicle;
        let entity = self
            .world
            .entity(vehicle)
            .ok_or(SimError::NoVehicle(vehicle))?;
        let component = entity.vehicle().ok_or(SimError::NotAVehicle(vehicle))?;
        let count = component.seats.len();
        if count < 2 {
            return Err(SimError::BadInput(format!(
                "entity {vehicle} has one seat, {:?}; there is no other to take",
                component.seats.first().map_or("", |seat| &seat.id)
            )));
        }
        if let Some(me) = self.world.entity(who)
            && me.is_down()
        {
            return Err(SimError::BadInput(format!(
                "entity {who} is down and takes no other seat; revive it first"
            )));
        }
        let occupants = self.seat_occupants(vehicle);
        // Leaving a driver's seat for another of the same vehicle is leaving it to the
        // vehicle: the last driver out puts its parking brake on.
        let left = self.driver_seat_of(who);
        // Backwards by one is forwards by one less than the list.
        let step = if forward { 1 } else { count - 1 };
        let mut index = seated.index;
        for _ in 1..count {
            index = (index + step) % count;
            if occupants.get(index).copied().flatten().is_none() {
                let id = component
                    .seats
                    .get(index)
                    .map_or(String::new(), |seat| seat.id.clone());
                self.sit(who, vehicle, index)?;
                if let Some(vehicle) = left {
                    self.park_after(who, vehicle);
                }
                return Ok(id);
            }
        }
        Err(SimError::BadInput(format!(
            "entity {vehicle} has {count} seats and every other is taken; vehicle.exit lets it \
             leave"
        )))
    }

    /// Takes the character `who` out of its seat: onto its seat's exit point when the
    /// character stands there, else the nearest free ground beside it. Where it stands now.
    pub fn exit(&mut self, who: EntityId) -> Result<[f64; 3], SimError> {
        let seated = self
            .bodies
            .get(&who)
            .and_then(|b| b.seated)
            .ok_or_else(|| {
                SimError::BadInput(format!(
                    "entity {who} sits in no seat; there is nothing to leave"
                ))
            })?;
        let Some((entity, seat)) = self.seat_of(seated) else {
            self.stand_where_it_is(who, None);
            return Err(SimError::BadInput(format!(
                "entity {who}'s seat is gone; it stands where it was"
            )));
        };
        let (exit, id) = (in_world(entity, seat.exit), seat.id.clone());
        let (at, tests) = self.exit_place(who, entity, seat);
        self.solid_tests = self.solid_tests.saturating_add(tests);
        let Some(at) = at else {
            return Err(SimError::BadInput(format!(
                "entity {who} cannot leave seat {id:?} of entity {}: no free ground within {EXIT_SEARCH_MAX_M} m of its exit point [{}, {}, {}] (a solid stands there, the ground is more than {EXIT_DROP_MAX_M} m below, or there is none)",
                seated.vehicle, exit[0], exit[1], exit[2]
            )));
        };
        self.unseat_at(who, at);
        Ok(at)
    }

    /// The ground the character `who` leaves onto from `seat` of `vehicle`, `None` when there
    /// is none within [`EXIT_SEARCH_MAX_M`] of the exit point.
    pub(crate) fn exit_place(
        &self,
        who: EntityId,
        vehicle: &Entity,
        seat: &Seat,
    ) -> (Option<[f64; 3]>, u64) {
        let (character, posture) = {
            let found = self
                .world
                .entity(who)
                .and_then(|entity| entity.character())
                .zip(self.bodies.get(&who).map(|body| body.posture));
            let Some(found) = found else {
                return (None, 0);
            };
            found
        };
        let exit = in_world(vehicle, seat.exit);
        let outward = outward(vehicle.position, exit, vehicle.rotation_y_deg);
        let tests = Cell::new(0);
        let around = Surroundings {
            heights: self.heights.as_deref(),
            solids: &self.solids,
            index: &self.index,
            tests: &tests,
            water: &self.water,
            runoff: &self.runoff,
        };
        (
            free_ground(&around, exit, outward, character, &posture),
            tests.get(),
        )
    }

    /// The nearest free ground to where the fallen body of `entity` had its sole, for it to
    /// stand on when it is up again: beside it, the way its head did not lie first.
    pub(crate) fn free_place(&self, entity: &Entity) -> Option<[f64; 3]> {
        let character = entity.character()?;
        let posture = self.bodies.get(&entity.id)?.posture;
        let tests = Cell::new(0);
        let around = Surroundings {
            heights: self.heights.as_deref(),
            solids: &self.solids,
            index: &self.index,
            tests: &tests,
            water: &self.water,
            runoff: &self.runoff,
        };
        let f = gamecraft_math::yaw_forward(entity.rotation_y_deg);
        let ways = [[f.x, f.z], [-f.x, -f.z], [-f.z, f.x], [f.z, -f.x]];
        ways.into_iter()
            .find_map(|way| free_ground(&around, entity.position, way, character, &posture))
    }

    /// Takes `who` out of its seat and stands it at `at`: the vehicle's controls go with the
    /// seat, its treatment is dropped, and the event says where it stands.
    pub(crate) fn unseat_at(&mut self, who: EntityId, at: [f64; 3]) {
        let Some(seated) = self.bodies.get(&who).and_then(|b| b.seated) else {
            return;
        };
        let id = self
            .seat_of(seated)
            .map_or(String::new(), |(_, seat)| seat.id.clone());
        let driver = self.driver_seat_of(who);
        self.release_controls(who, driver);
        if let Some(body) = self.bodies.get_mut(&who) {
            body.seated = None;
            body.grounded = false;
        }
        if let Some(entity) = self.world.entity_mut(who) {
            entity.position = at;
        }
        let tick = self.tick;
        if let Some(kind) = self.interrupt_for_a_seat(who, tick) {
            self.push_event(tick, kind);
        }
        self.push_event(
            tick,
            EventKind::Exited {
                who,
                target: seated.vehicle,
                seat: id,
                at,
            },
        );
    }

    /// The vehicle `who` leaves a driver's seat of, as the world has the seat it sits in:
    /// `None` in any other seat, on foot, and where the seat is gone.
    fn driver_seat_of(&self, who: EntityId) -> Option<EntityId> {
        let seated = self.bodies.get(&who).and_then(|body| body.seated)?;
        self.seat_of(seated)
            .filter(|(_, seat)| seat.is_driver())
            .map(|_| seated.vehicle)
    }

    /// Lets the vehicle's controls go with the seat `who` left: its input no longer asks
    /// anything of a vehicle and its drive ends. `driver` is the vehicle whose driver's seat
    /// it left, as it was before the seat went: the last driver out puts its parking brake
    /// on ([`Sim::park_after`]).
    fn release_controls(&mut self, who: EntityId, driver: Option<EntityId>) {
        if let Some(input) = self.inputs.get_mut(&who) {
            input.throttle = 0.0;
            input.steer = 0.0;
            input.brake = 0.0;
            input.handbrake = 0.0;
            input.clutch = 0.0;
            input.gear_up = false;
            input.gear_down = false;
            input.diff_lock = false;
        }
        self.drives.remove(&who);
        if let Some(vehicle) = driver {
            self.park_after(who, vehicle);
        }
    }

    /// The driver `who` got out of `vehicle`, or was put out of its driver's seat: when no
    /// other driver sits in it, it stands still, and it has a parking brake, its parking
    /// brake comes on from now (`docs/design/vehicle-dynamics.md`, *The parking brake*;
    /// [`Sim::parking_brake`]). One that rolls when its driver leaves goes on rolling, as it
    /// did: the brake is for a vehicle that was parked, not a way to stop one at speed. A
    /// vehicle whose `brakes` block says `parking_brake` false, or that has none, goes as it
    /// did.
    fn park_after(&mut self, who: EntityId, vehicle: EntityId) {
        let others = self
            .drivers_of(vehicle)
            .into_iter()
            .any(|driver| driver != who);
        let still = self.physics.creeps(vehicle) != Some(false);
        if !others && still && self.has_parking_brake(vehicle) {
            self.parking_brakes.insert(vehicle);
        }
    }

    /// Takes every character seated in `vehicle` out of its seat where it sits (the vehicle
    /// or its body went): it stands where the seat put it and the ground has it from the next
    /// tick. No event: the vehicle is gone.
    pub(crate) fn unseat_riders_of(&mut self, vehicle: EntityId) {
        let riders: Vec<EntityId> = self
            .bodies
            .iter()
            .filter(|(_, body)| body.seated.is_some_and(|s| s.vehicle == vehicle))
            .map(|(id, _)| *id)
            .collect();
        for id in riders {
            self.stand_where_it_is(id, None);
        }
    }

    /// A character sits in the seat it took: when the vehicle's list of seats no longer has
    /// at its place a seat of the id it took (the component was changed under it), it stands
    /// where it was. `before` is the world the take-over started from.
    pub(crate) fn keep_seats(&mut self, before: &World) {
        let riders: Vec<(EntityId, Seated)> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| body.seated.map(|seated| (*id, seated)))
            .collect();
        for (id, seated) in riders {
            let taken = before
                .entity(seated.vehicle)
                .and_then(|entity| entity.vehicle())
                .and_then(|vehicle| vehicle.seats.get(seated.index));
            let Some(taken) = taken else {
                continue;
            };
            let still = self
                .seat_of(seated)
                .is_some_and(|(_, seat)| seat.id == taken.id);
            if !still {
                // Put out of a driver's seat that was taken from under it: the vehicle's
                // parking brake comes on, as it does for a driver who gets out.
                let driver = taken.is_driver().then_some(seated.vehicle);
                self.stand_where_it_is(id, driver);
            }
        }
    }

    /// The character `id` stands where the seat put it last: its seat is gone. `driver` is
    /// the vehicle whose driver's seat it is known to have left, when it is; `None` where
    /// that is not known or it was no driver's.
    pub(crate) fn stand_where_it_is(&mut self, id: EntityId, driver: Option<EntityId>) {
        self.release_controls(id, driver);
        if let Some(body) = self.bodies.get_mut(&id) {
            body.seated = None;
            body.grounded = false;
        }
    }

    /// The seats of the characters that are down let go, at the start of each tick: what the
    /// one in the seat held is let go as a player who presses nothing asks
    /// ([`Input::released`]: the pedals, the buttons, the look's holds, the actions of its
    /// seat's controls), and the presses it made between two ticks are dropped. Its order to
    /// drive ends in [`Sim::drive_all`], with its reason. From the tick a driver, a gunner or
    /// an operator is down, dead or down and alive, its seat asks nothing, as an empty seat
    /// asks: no throttle, no steering, no brake and no parking brake, and the vehicle goes on
    /// as the engine's drag and the ground take it. A record given while it is down does not
    /// stay either, so who comes round again holds the wheel by a new input. A character that
    /// is up is not touched, and neither is its record.
    pub(crate) fn seats_of_the_down_let_go(&mut self) {
        let down: Vec<EntityId> = self
            .bodies
            .iter()
            .filter(|(_, body)| body.seated.is_some())
            .map(|(id, _)| *id)
            .filter(|id| self.world.entity(*id).is_some_and(Entity::is_down))
            .collect();
        for id in down {
            self.presses.remove(&id);
            let released = self
                .inputs
                .get(&id)
                .map(|held| (held.clone(), held.released()));
            if let Some((held, released)) = released
                && released != held
            {
                self.inputs.insert(id, released);
            }
        }
    }

    /// Every seated character follows its seat: where the vehicle's pose puts it, facing the
    /// vehicle's way, with the vehicle's velocity. A character whose vehicle or seat is gone
    /// stands where it was. After the vehicles moved ([`Sim::step_rigids`]).
    pub(crate) fn seat_riders(&mut self) {
        let riders: Vec<(EntityId, Seated)> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| body.seated.map(|seated| (*id, seated)))
            .collect();
        if riders.is_empty() {
            return;
        }
        for (id, seated) in riders {
            let Some((entity, seat)) = self.seat_of(seated) else {
                self.stand_where_it_is(id, None);
                continue;
            };
            let (position, yaw) = (in_world(entity, seat.position), seat_yaw(entity, seat));
            let velocity = self
                .physics
                .velocity(seated.vehicle)
                .map_or([0.0; 3], |v| v.linear);
            if let Some(body) = self.bodies.get_mut(&id) {
                body.velocity = velocity;
                body.grounded = false;
                body.vaulting = None;
                body.climbing = None;
            }
            if let Some(entity) = self.world.entity_mut(id) {
                entity.position = position;
                entity.rotation_y_deg = yaw;
            }
        }
    }

    /// The drivers seated in `vehicle`'s driver's seats, in id order.
    fn drivers_of(&self, vehicle: EntityId) -> Vec<EntityId> {
        self.bodies
            .iter()
            .filter(|(_, body)| {
                body.seated.is_some_and(|seated| {
                    seated.vehicle == vehicle
                        && self
                            .seat_of(seated)
                            .is_some_and(|(_, seat)| seat.is_driver())
                })
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// What the drivers ask of their vehicles: each seated driver's `throttle`, `steer`,
    /// `brake`, the handbrake and the clutch pedal, and its buttons, summed over the drivers of a vehicle and clamped, per vehicle in id order.
    /// A driver that asks nothing is not in it.
    pub(crate) fn driver_inputs(&self) -> BTreeMap<EntityId, VehicleInput> {
        let mut out = BTreeMap::new();
        let vehicles: BTreeSet<EntityId> = self
            .bodies
            .values()
            .filter_map(|body| body.seated)
            .filter(|seated| {
                self.seat_of(*seated)
                    .is_some_and(|(_, seat)| seat.is_driver())
            })
            .map(|seated| seated.vehicle)
            .collect();
        for vehicle in vehicles {
            let mut sum = VehicleInput::ZERO;
            for driver in self.drivers_of(vehicle) {
                // A driver that is down asks nothing: its record was let go
                // ([`Sim::seats_of_the_down_let_go`]), and nothing given while it is down is
                // its vehicle's.
                if self.world.entity(driver).is_some_and(Entity::is_down) {
                    continue;
                }
                if let Some(ask) = self.inputs.get(&driver).map(asked)
                    && ask != VehicleInput::ZERO
                {
                    sum = VehicleInput {
                        throttle: sum.throttle + ask.throttle,
                        steer: sum.steer + ask.steer,
                        brake: sum.brake + ask.brake,
                        handbrake: (sum.handbrake + ask.handbrake).clamp(0.0, 1.0),
                        clutch: (sum.clutch + ask.clutch).clamp(0.0, 1.0),
                        gear_up: sum.gear_up || ask.gear_up,
                        gear_down: sum.gear_down || ask.gear_down,
                        diff_lock: sum.diff_lock || ask.diff_lock,
                        pressed: [false; 3],
                    };
                }
            }
            if sum != VehicleInput::ZERO {
                out.insert(vehicle, sum.clamped());
            }
        }
        out
    }

    /// Whether the input may carry `throttle`, `steer` and `brake`: only a character seated
    /// in a driver's seat may, each finite and within its range.
    pub(crate) fn check_seat_input(&self, id: EntityId, input: &Input) -> Result<(), SimError> {
        if (input.seat_next || input.seat_previous)
            && self.bodies.get(&id).and_then(|b| b.seated).is_none()
        {
            return Err(SimError::BadInput(format!(
                "`seat_next` and `seat_previous` of the input move a character to another seat \
                 of the vehicle it sits in; entity {id} sits in no seat"
            )));
        }
        if input.throttle == 0.0
            && input.steer == 0.0
            && input.brake == 0.0
            && input.handbrake == 0.0
            && input.clutch == 0.0
            && !input.gear_up
            && !input.gear_down
            && !input.diff_lock
        {
            return Ok(());
        }
        let seated = self.bodies.get(&id).and_then(|b| b.seated);
        let driver = seated.is_some_and(|seated| {
            self.seat_of(seated)
                .is_some_and(|(_, seat)| seat.is_driver())
        });
        if !driver {
            let where_ = match seated {
                Some(seated) => match self.seat_of(seated) {
                    Some((_, seat)) => format!(
                        "it sits in seat {:?} of entity {}, which is no driver's seat",
                        seat.id, seated.vehicle
                    ),
                    None => "its seat is gone".to_string(),
                },
                None => "it sits in no seat".to_string(),
            };
            return Err(SimError::BadInput(format!(
                "the driving fields of the input (`throttle`, `steer`, `brake`, `handbrake`, \
                 `clutch`, `gear_up`, `gear_down`, `diff_lock`) drive a vehicle from a driver's \
                 seat; entity {id} takes none in its input: {where_}"
            )));
        }
        for (field, value, min, max) in [
            ("throttle", input.throttle, -1.0, 1.0),
            ("steer", input.steer, -1.0, 1.0),
            ("brake", input.brake, 0.0, 1.0),
            ("handbrake", input.handbrake, 0.0, 1.0),
            ("clutch", input.clutch, 0.0, 1.0),
        ] {
            if !value.is_finite() || value < min || value > max {
                return Err(SimError::BadInput(format!(
                    "`{field}` of the input for entity {id} is {value}; it is a number from {min} to {max}"
                )));
            }
        }
        Ok(())
    }

    /// The seats in use: who sits where and what it asks of the vehicle, in id order; nothing
    /// while nobody sits.
    pub(crate) fn hash_seats(&self, hasher: &mut StateHasher) {
        let riders: Vec<(EntityId, Seated)> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| body.seated.map(|seated| (*id, seated)))
            .collect();
        if riders.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_SEATS);
        for (id, seated) in riders {
            hasher.write_u64(id.0);
            hasher.write_u64(seated.vehicle.0);
            hasher.write_u64(seated.index as u64);
            match self.inputs.get(&id) {
                Some(input) => {
                    hasher.write_bool(true);
                    hasher.write_f64(input.throttle);
                    hasher.write_f64(input.steer);
                    hasher.write_f64(input.brake);
                    // The rest only while any is asked, so a driver of the first three
                    // hashes as before step 3.
                    if input.handbrake != 0.0
                        || input.clutch != 0.0
                        || input.gear_up
                        || input.gear_down
                        || input.diff_lock
                    {
                        hasher.write_u64(HASH_MARK_SEATS_PEDALS);
                        hasher.write_f64(input.handbrake);
                        hasher.write_f64(input.clutch);
                        hasher.write_bool(input.gear_up);
                        hasher.write_bool(input.gear_down);
                        hasher.write_bool(input.diff_lock);
                    }
                }
                None => hasher.write_bool(false),
            }
        }
    }
}
