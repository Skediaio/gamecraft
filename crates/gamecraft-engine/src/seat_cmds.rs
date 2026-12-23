//! Seats (`docs/design/physics.md`, *Seats*): `vehicle.enter` and `vehicle.exit`, play
//! commands that seat a character in a vehicle and take it out again while the simulation
//! runs. The seats are data of the `vehicle` component (vehicle.add and vehicle.set take
//! them); the simulation moves a seated character with its seat and drives the vehicle from
//! a driver's input (`sim.input` with `throttle`, `steer` and `brake`, or `ai.drive`). A press
//! of `interact` beside a vehicle does the same, for a player.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_world::limits::{SEAT_CONTROLS_MAX, VEHICLE_SEATS_MAX};
use gamecraft_world::{EntityId, Seat, Vehicle, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: enter_spec,
        handler: Handler::Play(enter),
    },
    Registration {
        spec: exit_spec,
        handler: Handler::Play(exit),
    },
];

/// The notation of a seat in the parameters' documentation.
pub(crate) const SEAT_DOC: &str = "{id, role, position, exit, yaw_deg, camera, eye, door, weapons, posture, cushion, feet, clip, hands, steering_wheel, mount, controls}";

/// The doc of the `seats` parameter of vehicle.add and vehicle.set.
pub(crate) fn seats_param_doc() -> String {
    format!(
        "The seats: an array of {SEAT_DOC}, at most {VEHICLE_SEATS_MAX}. `id` (required) names \
         it to vehicle.enter; `role` is driver, gunner, passenger or a pack's own (passenger): \
         only a driver's seat steers the vehicle with its occupant's input and takes ai.drive; \
         `position` (required) is where the occupant sits, `exit` (required) where it steps \
         out, both [x, y, z] in the entity's own frame from its base; `yaw_deg` (-180 to 180, \
         0) turns the occupant from the entity's facing; `camera` is what the player seated \
         there sees, a world camera block in the entity's own frame (design/camera.md); `eye` is \
         where that player's eyes are, [x, y, z] in the entity's own frame (left out, a standing \
         eye over `position`): its first-person camera stands there; `door` (true) says whether \
         the seat is entered from outside, through its door at `exit`: without a seat id the \
         nearest free one with a door is taken, and one without (a gunner's on the roof) is \
         reached from inside by `seat_next`. `weapons` (true; since 2026-12-09) says whether \
         the one seated here may use the weapon it carries of its own: false keeps it quiet \
         while the character sits there, whatever its sim.input's `fire`, `aiming` and \
         `reload` say (the picture draws it lowered; it is used again once it gets out), for a \
         driver, a passenger and a gunner alike; entity.get and sim.state say it of the seat. \
         `posture` (sit; since 2026-12-09) is `sit` or `stand`: a standing occupant (a gunner \
         in a ring) stands on the floor at `position` with a standing body's eyes, and its own \
         weapon aims from them. `cushion` ([x, y, z] in the entity's own frame; a seat that \
         sits only) is where the seated body's hips' joints rest, over the floor (`position`'s \
         height, or `feet`'s) by more than 0 and at most 1.5 m, at most 1.5 m from `position` \
         along the floor: the pose puts the hips there and folds the legs to the feet, knees \
         up on a low seat, and the occupant's eyes (its camera, and the shots of its own \
         weapon) stand over the cushion by its eye height less 0.52 of its height, unless the \
         seat has an `eye`. `feet` ([x, y, z], only with `cushion`, at most 1.5 m from it along \
         the floor) is the point on the floor between the soles; left out, the floor at \
         `position`'s height, ahead as far as the legs fold. Left out: today's seated pose. \
         `clip` (since 2026-12-23) names a clip of the occupant's own model that poses it here \
         instead of the engine's pose, looped, sitting or standing: with a `cushion` its hips go \
         there, and with `feet` its legs fold there too; a model without it takes the engine's \
         pose. `hands` (since 2026-12-23) says where the palms go: {{left?, right?}}, each {{at, \
         on?}}, `at` [x, y, z] in the entity's own frame with every part at rest, at most 4 m \
         from `position`, `on` the part that carries it as it turns: vehicle (the default), \
         ring or cradle (the seat's `mount`) or steering_wheel; the weapon it carries of its own \
         is then drawn stowed. `steering_wheel` (since 2026-12-23) is {{at, axis, turn_deg?, \
         node?}}: its centre and the axis out of it towards the driver in the entity's own \
         frame, how far it turns at full lock (0 to 1440 degrees, 360) and the node of the model \
         drawn turned with it. All three are for the picture alone. \
         `mount` is the ring mount the one seated here \
         serves, a gunner's (design/physics.md, *A ring mount*): {{ring, cradle, trunnion, \
         muzzle, launcher, ring_axis?, traverse?, elevation?, traverse_deg_s?, \
         elevation_deg_s?}}, the nodes of the model that turn, where the cradle's pivot, the \
         muzzle and the ring's axis (left out: through the trunnion) are in the entity's own \
         frame, a `launcher` block, the ring's sector and the cradle's limits in \
         degrees, and their rates in degrees per second (30 and 20). `controls` (since \
         2026-12-20; an array of at most {SEAT_CONTROLS_MAX} {{actuator, axis}}) is what the one \
         seated here drives of the vehicle's actuators (design/physics.md, *Actuators*): \
         `actuator` is the entity of a joint below this vehicle with an `actuator`, `axis` the \
         name of one of the occupant's actions (`actions` of its sim.input, -1 to 1; a pack's \
         own action, controls.md) whose value moves that actuator's target at its speed every \
         tick. One actuator once per seat. `seats` replaces the whole \
         list; without seats nobody can enter."
    )
}

/// A seat of the `seats` parameter at `index`: read by the component's own reader, so its
/// refusals are the document's; a message names the seat. A control's `actuator` may be given
/// by name, as every command names an entity: the document's reader takes ids only, so the
/// name is resolved here, against `world`.
pub(crate) fn seat_of(value: &Value, index: usize, world: &World) -> Result<Seat, CommandError> {
    let mut value = value.clone();
    if let Some(controls) = value.get_mut("controls").and_then(Value::as_array_mut) {
        for control in controls {
            let Some(name) = control.get("actuator").and_then(Value::as_str) else {
                continue;
            };
            let field = format!("`seats[{index}].controls[].actuator`");
            let id = match name.parse::<u64>() {
                Ok(number) if world.entity(EntityId(number)).is_some() => EntityId(number),
                _ => world.find(name).map_err(|e| bad(format!("{field}: {e}")))?,
            };
            if let Some(object) = control.as_object_mut() {
                object.insert("actuator".to_owned(), json!(id.0));
            }
        }
    }
    serde_json::from_value::<Seat>(value).map_err(|e| bad(format!("`seats[{index}]`: {e}")))
}

/// The seats of the `seats` parameter, when given: an array of seat objects.
pub(crate) fn seats_of(p: &Params<'_>, world: &World) -> Result<Option<Vec<Seat>>, CommandError> {
    let Some(given) = p.value("seats") else {
        return Ok(None);
    };
    let Some(list) = given.as_array() else {
        return Err(bad(format!(
            "`seats` must be an array of seats {SEAT_DOC}, got {}",
            crate::vehicle_cmds::kind(given)
        )));
    };
    let mut seats = Vec::with_capacity(list.len());
    for (index, value) in list.iter().enumerate() {
        seats.push(seat_of(value, index, world)?);
    }
    Ok(Some(seats))
}

/// The seats of a vehicle as the answers show them: every field, as the component writes
/// them.
pub(crate) fn seats_json(vehicle: &Vehicle) -> Value {
    json!(vehicle.seats)
}

/// The ids, quoted and comma-separated.
fn quoted(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("{id:?}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The running simulation, or why there is none to seat anybody in.
fn live(session: &mut Session) -> Result<&mut gamecraft_sim::Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// The character `p` names in the running world, and that it is one.
fn character_of(p: &Params<'_>, sim: &gamecraft_sim::Sim) -> Result<EntityId, CommandError> {
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    if sim
        .world()
        .entity(id)
        .is_none_or(|e| e.character().is_none())
    {
        return Err(failed(format!(
            "`entity` names entity {id}, which is not a character; only characters sit"
        )));
    }
    Ok(id)
}

/// The vehicle `p` names in the running world, with its component.
fn vehicle_of(
    p: &Params<'_>,
    sim: &gamecraft_sim::Sim,
) -> Result<(EntityId, Vehicle), CommandError> {
    let id = p
        .entity_named("vehicle", sim.world())?
        .ok_or_else(|| bad("missing `vehicle` (id or name)"))?;
    let Some(vehicle) = sim.world().entity(id).and_then(|e| e.vehicle().cloned()) else {
        return Err(failed(format!(
            "`vehicle` names entity {id}, which has no vehicle component; give it one with \
             vehicle.add (with seats, or vehicle.set {{seats: [...]}})"
        )));
    };
    Ok((id, vehicle))
}

/// Where the character `who` sits as the running world holds it: its seat and where the seat
/// puts it, world metres.
pub(crate) fn seated(sim: &gamecraft_sim::Sim, who: EntityId) -> Option<(&Seat, [f64; 3])> {
    let seated = sim.seated(who)?;
    let entity = sim.world().entity(seated.vehicle)?;
    let seat = entity.vehicle()?.seats.get(seated.index)?;
    Some((seat, sim.world().entity(who)?.position))
}

/// Where the character `who` sits while it plays, as `entity.get` says it: the vehicle, the
/// seat, its role, and whether the seat lets the one in it use its own weapon
/// (`design/physics.md`, *Seats*; since 2026-12-09). `None` on foot, and in a seat that is
/// gone (the character is about to stand where the seat put it).
pub(crate) fn seated_json(sim: &gamecraft_sim::Sim, who: EntityId) -> Option<Value> {
    let at = sim.seated(who)?;
    let (seat, _) = seated(sim, who)?;
    Some(json!({
        "vehicle": at.vehicle.0,
        "seat": seat.id,
        "role": seat.role,
        "weapons": seat.weapons,
    }))
}

/// The note of `sim.input` when its fields ask a character seated in a seat whose `weapons`
/// is false for something of its own weapon (`design/physics.md`, *Seats*; since 2026-12-09):
/// the fields that ask, and that they act on nothing while it sits there. `None` on foot, in
/// a seat that lets its own weapon, and when no such field asks anything. The values are
/// stored as ever: a `fire` or an `aiming` held counts again once the character is out.
pub(crate) fn weapons_note(
    sim: &gamecraft_sim::Sim,
    who: EntityId,
    p: &Params<'_>,
) -> Option<String> {
    if sim.may_use_own_weapon(who) {
        return None;
    }
    let asked: Vec<String> = ["fire", "aiming", "reload", "fire_mode", "zero_adjust"]
        .into_iter()
        .filter(|field| crate::play_cmds::asked(p, field))
        .map(|field| format!("`{field}`"))
        .collect();
    if asked.is_empty() {
        return None;
    }
    let vehicle = sim.seated(who).map_or(EntityId(0), |seated| seated.vehicle);
    let seat = seated(sim, who).map_or_else(String::new, |(seat, _)| seat.id.clone());
    Some(format!(
        "entity {who} sits in seat \"{seat}\" of entity {vehicle}, whose `weapons` is false: {} \
         act on nothing of its own weapon while it sits there (design/physics.md, Seats)",
        asked.join(", ")
    ))
}

fn enter_spec() -> CommandSpec {
    spec(
        "vehicle.enter",
        "Enter Vehicle",
        "Seats the character in a seat of the vehicle, from this tick: it moves with its \
         seat and faces the vehicle's way, cannot walk or collide (it has no capsule of its \
         own), and from a driver's seat its input drives the vehicle (sim.input with \
         `throttle`, `steer` and `brake`, or ai.drive). `seat` names the seat by its id; left \
         out, the nearest free seat with a door within the vehicle's `enter_reach_m` of the \
         character (3 m unless set) is taken; a seat without a door (a gunner's on the roof) is \
         reached from inside by sim.input's `seat_next`. Refused, naming what is wrong and the nearest valid \
         value, for a seat that is taken, out of reach or unknown, a vehicle without seats \
         or without a body in the physics, a character that is down or seated already. While \
         playing only; the event `entered` fires for triggers. Nothing of it is in the \
         document while the world plays: a run kept with sim.stop {keep: true} writes who sits \
         where into it (the character's `seated`), and a kept world starts seated (since \
         2026-12-20). The answer's `weapons` (since 2026-12-09) \
         says whether the seat lets the one in it use its own weapon: false keeps it quiet \
         while the character sits there, whatever its input's `fire`, `aiming` and `reload` say \
         (the weapon stays held, drawn lowered where the character has a pose); a seat's ring \
         mount is served as ever.",
        vec![
            param("entity", T::Entity, "The character: its id or name.").required(),
            param("vehicle", T::Entity, "The vehicle: its id or name.").required(),
            param(
                "seat",
                T::String,
                "The seat's id. Left out: the nearest free seat in reach.",
            ),
        ],
        "{entity, vehicle, seat, index, role, weapons, position}",
        json!({"entity": "Scout", "vehicle": "Crate"}),
    )
    .play()
}

fn enter(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = live(session)?;
    let who = character_of(&p, sim)?;
    let (vehicle, component) = vehicle_of(&p, sim)?;
    // The seat by id: named with the nearest one when there is none such.
    let seat = match p.str("seat")? {
        Some(id) => {
            if component.seat(id).is_none() {
                let known: Vec<&str> = component.seats.iter().map(|s| s.id.as_str()).collect();
                return Err(bad(format!(
                    "`seat` is {id:?}: entity {vehicle} has no seat with that id; its seats \
                     are {}{}",
                    quoted(&known),
                    nearest(id, known.iter().copied())
                        .map(|n| format!(" (nearest: \"{n}\")"))
                        .unwrap_or_default()
                )));
            }
            Some(id)
        }
        None => None,
    };
    let index = sim
        .enter(who, vehicle, seat)
        .map_err(|why| failed(why.to_string()))?;
    let (seat, at) = seated(sim, who).ok_or_else(|| failed("nobody sits there"))?;
    Ok(json!({
        "entity": who.0,
        "vehicle": vehicle.0,
        "seat": seat.id,
        "index": index,
        "role": seat.role,
        "weapons": seat.weapons,
        "position": at,
    }))
}

fn exit_spec() -> CommandSpec {
    spec(
        "vehicle.exit",
        "Exit Vehicle",
        "Takes the character out of the seat it sits in: it stands on its seat's `exit` point \
         when the character fits there, else on the nearest clear ground on the way out of the \
         vehicle, up to 2.5 m away and never more than 3 m below. The vehicle's controls go \
         with the seat (its input no longer drives) and its order to drive ends. Refused, \
         saying why, for a character on foot or one whose way out is blocked; it then stays \
         seated. While playing only; the event `exited` fires for triggers.",
        vec![param("entity", T::Entity, "The seated character: its id or name.").required()],
        "{entity, vehicle, seat, at}",
        json!({"entity": "Scout"}),
    )
    .play()
}

fn exit(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = live(session)?;
    let who = character_of(&p, sim)?;
    let (seat, vehicle) = seated(sim, who)
        .map(|(seat, _)| {
            let vehicle = sim.seated(who).map_or(EntityId(0), |seated| seated.vehicle);
            (seat.id.clone(), vehicle)
        })
        .ok_or_else(|| {
            failed(format!(
                "entity {who} sits in no seat; there is nothing to leave"
            ))
        })?;
    let at = sim.exit(who).map_err(|why| failed(why.to_string()))?;
    Ok(json!({
        "entity": who.0,
        "vehicle": vehicle.0,
        "seat": seat,
        "at": at,
    }))
}
