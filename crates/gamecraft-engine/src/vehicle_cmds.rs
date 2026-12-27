//! Vehicles (`docs/design/physics.md`, *Vehicles*): `vehicle.add`, `vehicle.set` and
//! `vehicle.remove`, which put the `vehicle` component on an entity with a body, change its
//! wheels and its numbers, or take it off (World commands: the component is document data, and
//! the running world's physics makes the vehicle again, or drops it, from the next tick), and
//! `vehicle.inspect`, a play command that reads a vehicle as the last step left it: its speed,
//! its yaw rate, its input, each wheel's contact, suspension, steering, spin, slip and what
//! its tyre gave, and who sits in its seats. Driving is input: `sim.input` with `throttle`, `steer` and `brake` names
//! the vehicle itself, or a character seated in a driver's seat (seat_cmds.rs has the commands
//! that seat one); with a `drivetrain` block (design/vehicle-dynamics.md, *Step 3*) the
//! handbrake, the clutch pedal and the gearbox's and the differentials' buttons too, read
//! back in `drivetrain` and in each wheel's torques. Its `zones` are where a round can hurt
//! it (design/physics.md, *Vehicle damage*): `vehicle.repair`, a play command, mends them, and
//! `vehicle.inspect` reads each zone's health and whether a wheel is flat.

use crate::drivetrain_params::{
    BRAKES_PARAM_DOC, DRIVETRAIN_PARAM_DOC, STEERING_PARAM_DOC, TRACKS_PARAM_DOC, block, brakes_of,
    drivetrain_of, steering_of, tracks_of,
};
use crate::engine_sound::{SOUND_PARAM_DOC, sound_of};
use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::seat_cmds::{seats_json, seats_of, seats_param_doc};
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_math::rad_to_deg;
use gamecraft_world::limits::{VEHICLE_ENTER_REACH_DEFAULT_M, VEHICLE_ENTER_REACH_MAX_M};
use gamecraft_world::{AntiRollBar, Component, EntityId, Vehicle, VehicleZone, Wheel, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Play(inspect),
    },
    Registration {
        spec: repair_spec,
        handler: Handler::Play(repair),
    },
];

/// The notation of a zone in the parameters' documentation.
const ZONE_NOTATION: &str = "{name, wheel | box: {at, size} | node, on?, opens?, part?, \
     armour_mm?, faces_mm?, ricochet_deg?, health?, torque_at_health?, puncture_below?, \
     leak_kpa_per_s?, capacity_l?, leak_l_per_s?, health_now?, fuel_l?, tyre_pressure_kpa?}";

/// The fields of a zone, as its object in `zones` may name them.
const ZONE_FIELDS: [&str; 19] = [
    "name",
    "wheel",
    "box",
    "node",
    "on",
    "opens",
    "part",
    "armour_mm",
    "faces_mm",
    "ricochet_deg",
    "health",
    "torque_at_health",
    "puncture_below",
    "leak_kpa_per_s",
    "capacity_l",
    "leak_l_per_s",
    "health_now",
    "fuel_l",
    "tyre_pressure_kpa",
];

const ZONES_PARAM_DOC: &str = "The hit zones of the vehicle (design/physics.md, *Vehicle \
     damage*): an array of {name, wheel | box: {at, size} | node, on?, opens?, part?, \
     armour_mm?, faces_mm?, ricochet_deg?, health?, capacity_l?, leak_l_per_s?}, 0 to 32; `zones` replaces \
     the whole list. `name` names the zone to the events and to vehicle.repair (a lowercase letter, then \
     lowercase letters, digits and `_`). A zone is a wheel's tyre (`wheel`: its place in \
     `wheels`), `box` {at, size}, a box in the entity's own frame (`at` its centre [x, y, z] \
     and `size` its extent, metres from the entity's base before its scale), or `node`, a named \
     node of the entity's model (`engine`, or `engine_collider` where the model follows the \
     convention of its collision nodes): the box around its triangles as the host measured the \
     asset, placed as the model is; a node the asset does not have gives no shape to meet. \
     `on` (a box or a node) hangs the zone under the node of a seat's mount it names, the \
     `ring` or the `cradle`: its shape is as the model rests and turns as that node does while \
     the mount is served, with the ring's bearing (and with the cradle's elevation under \
     `cradle`), so a gunner's shield turns with the mount when it points back; one node of one \
     mount of the vehicle, never with `wheel`; left out, the zone is the hull's and does not \
     turn. A change that leaves it under a node no mount names is refused. `opens` (a box or a \
     node) makes the zone an opening in the wall of the zone it names: a windscreen in a cab's \
     wall, a port in a gun shield. Where a round crosses a face of that wall at a point that \
     lies in the opening, and the round's own line meets the opening within the wall, the \
     wall's armour is not paid and the opening's own is, once, whichever way the round goes; a \
     round that goes through it goes on into the zone whatever its `part`, and an opening shot \
     out is a hole that costs nothing. A slanted round that crosses within the footprint and \
     passes a sunk pane beside its edge pays the wall. Outside the opening the wall is what it \
     is. \
     Never with `wheel`, never the zone itself, never a zone that is an opening itself, and \
     never a name more than one zone has; a change that renames the wall or takes it away is \
     refused. `part` is what it \
     is for: `engine` (no torque at no health), `fuel` (at no health the tank leaks \
     `leak_l_per_s` litres per second, 0 to 100 (0.1), of the `capacity_l` litres it starts \
     full with, above 0 to 1e5; at 0 litres the engine gives no torque) or `crew` (a round that \
     goes through goes on into the cabin); any other text is a pack's own. `armour_mm` 0 to \
     1000, millimetres of rolled homogeneous armour equivalent (0), on every face `faces_mm` \
     does not name: {front, back, right, left, top, bottom} in the entity's own frame (front is \
     -z, right +x). A round meets the armour of the face it enters, thicker along its path as \
     the path is more oblique (`armour_mm / cos(angle)`): it goes through what its launcher's \
     `penetration_mm` lets at its speed, and stops otherwise; below `ricochet_deg` (0 to 90, \
     20) between its path and the surface it bounces off. A round that goes in takes `health` \
     (above 0 to 1e6, 100) off the zone; at 0 the zone is disabled until vehicle.repair. A \
     vehicle with zones is not a wall to a round: the round meets its zones and passes where \
     there is none. Before that, a zone can have lost something and still work \
     (*Partial damage*): an `engine` zone's `torque_at_health` makes the engine's torque fall \
     with its health, 1 to 16 points of `[health, torque]`, each a share 0 to 1 of the zone's \
     whole health and of the torque it leaves, the health rising; linear between the points, \
     below the first what it gives there, and through [1, 1] (a whole zone gives the whole \
     torque); the weakest `engine` zone with a curve sets the engine. Without a curve the \
     engine gives the whole torque until the zone has no health. The tyre of a wheel's zone \
     with `leak_kpa_per_s` (above 0 to 1500) punctures: below `puncture_below` (0 to 1 of its \
     whole health; 1, any loss) it loses that many kilopascals a second down to none, and at \
     none it is flat; its `tyre_pressure_kpa` is read by vehicle.inspect and in each wheel. \
     What a kept run leaves is data too: `health_now` (0 to `health`), a tank's `fuel_l` (0 to \
     `capacity_l`) and a punctured tyre's `tyre_pressure_kpa` (0 to 1500) start the zone where \
     they say, and `sim.stop` with `keep` writes them, none of them where the zone is whole. \
     While playing, what the zones lost is kept while they are the same, and a set that says \
     else of `health_now`, `fuel_l` or `tyre_pressure_kpa` than it did is heard. Left out, \
     none; null or [] takes them away.";

/// The notation of a wheel in the parameters' documentation.
const WHEEL_DOC: &str = "{position, radius_m, suspension_m, stiffness, damping, friction_slip, \
     drive, steer, spring_n_per_m, bump_n_s_per_m, rebound_n_s_per_m, travel_m, bump_stop_m, \
     wheel_mass_kg, tyre_pressure_kpa, tyre_width_m, tyre_sidewall_m, tyre_damping_n_s_per_m, \
     peak_friction, load_sensitivity, reference_load_n, cornering_stiffness_n_per_rad, \
     slip_stiffness, relaxation_length_m, lateral_shape, lateral_curvature, longitudinal_shape, \
     longitudinal_curvature, pneumatic_trail_m}";

/// The fields of a wheel, as its object in `wheels` may name them.
const WHEEL_FIELDS: [&str; 29] = [
    "position",
    "radius_m",
    "suspension_m",
    "stiffness",
    "damping",
    "friction_slip",
    "drive",
    "steer",
    "spring_n_per_m",
    "bump_n_s_per_m",
    "rebound_n_s_per_m",
    "travel_m",
    "bump_stop_m",
    "wheel_mass_kg",
    "tyre_pressure_kpa",
    "tyre_width_m",
    "tyre_sidewall_m",
    "tyre_damping_n_s_per_m",
    "peak_friction",
    "load_sensitivity",
    "reference_load_n",
    "cornering_stiffness_n_per_rad",
    "slip_stiffness",
    "relaxation_length_m",
    "lateral_shape",
    "lateral_curvature",
    "longitudinal_shape",
    "longitudinal_curvature",
    "pneumatic_trail_m",
];

const WHEELS_PARAM_DOC: &str = "The wheels: an array of {position, radius_m, suspension_m, \
     stiffness, damping, friction_slip, drive, steer}. Only `position` is required; the rest \
     take their defaults (0.35 m, 0.3 m, 30, 5, 10.5, false, false), and `wheels` replaces the \
     whole list, so to change one wheel give them all. A wheel is a ray and a spring, as \
     before, until it is given a tyre: any of `wheel_mass_kg` (left out, 35 kg) and the \
     `tyre_...` fields (`tyre_pressure_kpa` 0 to 1500, 220; `tyre_width_m` 0.05 to 2 m, 0.205; \
     `tyre_sidewall_m` 0.02 to 1 m and below the radius, 0.123; `tyre_damping_n_s_per_m` 0 to \
     5000, 200) makes it a cylinder on a pneumatic spring with a mass of its own. Its strut \
     then takes its own numbers: `spring_n_per_m` above 0 to 1e8 (the `stiffness` for each \
     kilogram of the body), `bump_n_s_per_m` and `rebound_n_s_per_m` 0 to 1e6 (the `damping` \
     for each kilogram), `travel_m` above 0 to 50 m (the rest length) and `bump_stop_m` above \
     0 and below the travel, 0.05 m: over that distance before full compression the spring \
     stiffens up to twenty times. Any wheel's tyre has a grip, and since step 2 it follows \
     from its slip, with a tyre or without (`design/vehicle-dynamics.md`, *Step 2*): \
     `peak_friction` 0.01 to 5 (1.0), the friction's peak at the reference load; \
     `load_sensitivity` 0 to 1 (0.1), how much of its peak the friction loses for each unit of \
     load over `reference_load_n` 100 to 1e6 newtons (4000); `cornering_stiffness_n_per_rad` \
     100 to 1e7 (46000), the sideways force per radian of slip angle at that load; \
     `slip_stiffness` 0.1 to 500 (20), the lengthways force for each unit of slip ratio and \
     each newton of load; `relaxation_length_m` 0.01 to 5 m (0.2), how far it rolls before its \
     sideways force follows a new slip; and the shape and the curvature of its two force \
     curves, `lateral_shape` and `longitudinal_shape` 1 to 2 (1.3 and 1.65), `lateral_curvature` \
     and `longitudinal_curvature` -5 to 0.9 (0); and `pneumatic_trail_m` 0 to 5 m (0.08 of the \
     wheel's radius), how far behind the centre of its contact the sideways force acts while \
     the tyre hardly slides, which gives a steering wheel its self-aligning moment \
     (`design/vehicle-dynamics.md`, *Step 8*). `friction_slip` is no longer read: it is kept \
     so that worlds from before still open.";

/// A wheel as the answers show it: every field; the strut's own numbers and the tyre's when
/// they are given.
fn wheel_json(wheel: &Wheel) -> Value {
    let mut shown = json!({
        "position": wheel.position,
        "radius_m": wheel.radius_m,
        "suspension_m": wheel.suspension_m,
        "stiffness": wheel.stiffness,
        "damping": wheel.damping,
        "friction_slip": wheel.friction_slip,
        "drive": wheel.drive,
        "steer": wheel.steer,
    });
    // The strut's own numbers and the tyre: shown when given.
    let Some(object) = shown.as_object_mut() else {
        return shown;
    };
    for (name, given) in [
        ("spring_n_per_m", wheel.spring_n_per_m),
        ("bump_n_s_per_m", wheel.bump_n_s_per_m),
        ("rebound_n_s_per_m", wheel.rebound_n_s_per_m),
        ("travel_m", wheel.travel_m),
        ("bump_stop_m", wheel.bump_stop_m),
        ("wheel_mass_kg", wheel.wheel_mass_kg),
        ("tyre_pressure_kpa", wheel.tyre_pressure_kpa),
        ("tyre_width_m", wheel.tyre_width_m),
        ("tyre_sidewall_m", wheel.tyre_sidewall_m),
        ("tyre_damping_n_s_per_m", wheel.tyre_damping_n_s_per_m),
        ("peak_friction", wheel.peak_friction),
        ("load_sensitivity", wheel.load_sensitivity),
        ("reference_load_n", wheel.reference_load_n),
        (
            "cornering_stiffness_n_per_rad",
            wheel.cornering_stiffness_n_per_rad,
        ),
        ("slip_stiffness", wheel.slip_stiffness),
        ("relaxation_length_m", wheel.relaxation_length_m),
        ("lateral_shape", wheel.lateral_shape),
        ("lateral_curvature", wheel.lateral_curvature),
        ("longitudinal_shape", wheel.longitudinal_shape),
        ("longitudinal_curvature", wheel.longitudinal_curvature),
        ("pneumatic_trail_m", wheel.pneumatic_trail_m),
    ] {
        if let Some(given) = given {
            object.insert(name.to_string(), json!(given));
        }
    }
    shown
}

/// A vehicle as the answers show it: every field, its wheels and its seats in their order.
pub(crate) fn vehicle_json(vehicle: &Vehicle) -> Value {
    json!({
        "wheels": vehicle.wheels.iter().map(wheel_json).collect::<Vec<_>>(),
        "seats": seats_json(vehicle),
        "zones": zones_document_json(vehicle),
        "max_steer_deg": vehicle.max_steer_deg,
        "engine_force_n": vehicle.engine_force_n,
        "brake_force_n": vehicle.brake_force_n,
        "rolling_resistance": vehicle.rolling_resistance,
        "drag": vehicle.drag,
        "enter_reach_m": vehicle.enter_reach_m,
        "enter_prompt": vehicle.enter_prompt,
        "wheel_substeps": vehicle.wheel_substeps,
        "anti_roll": vehicle
            .anti_roll
            .iter()
            .map(|bar| json!({"wheels": bar.wheels, "n_per_m": bar.n_per_m}))
            .collect::<Vec<_>>(),
        // The blocks of step 3 and of sound.md, as the document writes them: null without one.
        "drivetrain": block_json(vehicle.drivetrain.as_ref()),
        "brakes": block_json(vehicle.brakes.as_ref()),
        "steering": block_json(vehicle.steering.as_ref()),
        "tracks": block_json(vehicle.tracks.as_ref()),
        "sound": block_json(vehicle.sound.as_ref()),
    })
}

/// The zones of the vehicle as the document writes them, as the answers of the world
/// commands show them.
fn zones_document_json(vehicle: &Vehicle) -> Value {
    serde_json::to_value(&vehicle.zones).unwrap_or_else(|_| json!([]))
}

/// The zones of a vehicle as `vehicle.inspect` and `sim.state` show them: as the last step
/// left them.
fn zones_json(zones: Vec<gamecraft_sim::ZoneRead>) -> Value {
    Value::Array(
        zones
            .iter()
            .map(|zone| {
                let mut shown = json!({
                    "name": zone.name,
                    "part": zone.part,
                    "hollow": zone.hollow,
                    "wheel": zone.wheel,
                    "flat": zone.flat,
                    "health": zone.health,
                    "health_max": zone.health_max,
                    "torque": zone.torque,
                    "fuel_l": zone.fuel_l,
                    "leaked_l": zone.leaked_l,
                    "tyre_pressure_kpa": zone.tyre_pressure_kpa,
                });
                // The node of a mount it hangs under: shown when it does, so that a world
                // without one reads as it did.
                if let Some(on) = zone.on.as_deref()
                    && let Some(object) = shown.as_object_mut()
                {
                    object.insert("on".to_owned(), json!(on));
                }
                // The zone whose wall it is an opening in, likewise.
                if let Some(opens) = zone.opens.as_deref()
                    && let Some(object) = shown.as_object_mut()
                {
                    object.insert("opens".to_owned(), json!(opens));
                }
                shown
            })
            .collect(),
    )
}

/// A block of the vehicle as the answers show it: as the document writes it, null without
/// one.
fn block_json<T: serde::Serialize>(block: Option<&T>) -> Value {
    block
        .and_then(|block| serde_json::to_value(block).ok())
        .unwrap_or(Value::Null)
}

/// The notation of a vehicle in the answers' shapes.
const VEHICLE_SHAPE: &str = "{wheels: [{position, radius_m, suspension_m, stiffness, damping, \
     friction_slip, drive, steer, tyre..., peak_friction?}], seats: [{id, role, position, exit, yaw_deg, camera, \
     eye, door, mount}], zones: [{name, wheel | box: {at, size} | node, on?, opens?, part?, armour_mm?, faces_mm?, \
     ricochet_deg?, health?, torque_at_health?, puncture_below?, leak_kpa_per_s?, capacity_l?, leak_l_per_s?, \
     health_now?, fuel_l?, tyre_pressure_kpa?}], \
     max_steer_deg, engine_force_n, brake_force_n, rolling_resistance, drag, enter_reach_m, \
     enter_prompt, wheel_substeps, anti_roll: [{wheels, n_per_m}], drivetrain, brakes, steering, \
     tracks, sound}";

/// The parameters every vehicle command takes besides the wheels, with their docs.
fn seat_params() -> Vec<crate::spec::ParamSpec> {
    vec![
        param("seats", T::Array, &seats_param_doc()),
        param(
            "enter_reach_m",
            T::Number,
            &format!(
                "How far from a seat a character may be to take it, above 0 to \
                 {VEHICLE_ENTER_REACH_MAX_M}. Left out, {VEHICLE_ENTER_REACH_DEFAULT_M}."
            ),
        )
        .unit("m"),
        param(
            "enter_prompt",
            T::String,
            "What a player beside the vehicle is shown for `interact` (which enters it).              Left out, \"Get in\"; empty hides it.",
        ),
    ]
}

/// The entity `p` names, in the world of `world`.
fn entity_of(p: &Params<'_>, world: &gamecraft_world::World) -> Result<EntityId, CommandError> {
    p.entity_named("entity", world)?
        .ok_or_else(|| bad("missing `entity` (id or name)"))
}

pub(crate) fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// The wheels of the `wheels` parameter, when given: an array of wheel objects, each
/// `position` (required) and the other fields with their defaults. A value of the wrong
/// shape is refused naming `wheels`, the wheel and the field; a number out of its range is
/// left to the document's check, which names it the same way.
fn wheels_of(p: &Params<'_>) -> Result<Option<Vec<Wheel>>, CommandError> {
    let Some(given) = p.value("wheels") else {
        return Ok(None);
    };
    let Some(list) = given.as_array() else {
        return Err(bad(format!(
            "`wheels` must be an array of wheels {WHEEL_DOC}, got {}",
            kind(given)
        )));
    };
    let mut wheels = Vec::with_capacity(list.len());
    for (index, value) in list.iter().enumerate() {
        wheels.push(wheel_of(value, index)?);
    }
    Ok(Some(wheels))
}

/// The wheel `value` gives, the `index`th of the list.
fn wheel_of(value: &Value, index: usize) -> Result<Wheel, CommandError> {
    let Some(object) = value.as_object() else {
        return Err(bad(format!(
            "`wheels[{index}]` must be a wheel {WHEEL_DOC}, got {}",
            kind(value)
        )));
    };
    let at = |field: &str| format!("wheels[{index}].{field}");
    for key in object.keys() {
        if !WHEEL_FIELDS.contains(&key.as_str()) {
            return Err(bad(format!(
                "`{}` is not a field of a wheel; the nearest is \"{}\" (a wheel has {})",
                at(key),
                nearest(key, WHEEL_FIELDS.iter().copied()).unwrap_or("position"),
                WHEEL_FIELDS.join(", ")
            )));
        }
    }
    let number = |field: &str, default: f64| -> Result<f64, CommandError> {
        match object.get(field) {
            None => Ok(default),
            Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                bad(format!(
                    "`{}` must be a finite number, got {}",
                    at(field),
                    kind(v)
                ))
            }),
        }
    };
    let flag = |field: &str| -> Result<bool, CommandError> {
        match object.get(field) {
            None => Ok(false),
            Some(v) => v.as_bool().ok_or_else(|| {
                bad(format!(
                    "`{}` must be true or false, got {}",
                    at(field),
                    kind(v)
                ))
            }),
        }
    };
    let position = match object.get("position") {
        None => {
            return Err(bad(format!(
                "missing `{}`: [x, y, z] of the wheel's centre in the entity's own frame, \
                 metres from its base, such as [0.8, 0, -1.3] for a front wheel on the right",
                at("position")
            )));
        }
        Some(v) => match v.as_array() {
            Some(parts) if parts.len() == 3 => {
                let mut xyz = [0.0; 3];
                for (i, (slot, part)) in xyz.iter_mut().zip(parts.iter()).enumerate() {
                    *slot = part.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
                        bad(format!(
                            "`{}[{i}]` must be a finite number, got {}",
                            at("position"),
                            kind(part)
                        ))
                    })?;
                }
                xyz
            }
            _ => {
                return Err(bad(format!(
                    "`{}` must be [x, y, z], got {}",
                    at("position"),
                    kind(v)
                )));
            }
        },
    };
    let given = |field: &str| -> Result<Option<f64>, CommandError> {
        match object.get(field) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|v| v.is_finite())
                .map(Some)
                .ok_or_else(|| {
                    bad(format!(
                        "`{}` must be a finite number, got {}",
                        at(field),
                        kind(v)
                    ))
                }),
        }
    };
    Ok(Wheel {
        position,
        spring_n_per_m: given("spring_n_per_m")?,
        bump_n_s_per_m: given("bump_n_s_per_m")?,
        rebound_n_s_per_m: given("rebound_n_s_per_m")?,
        travel_m: given("travel_m")?,
        bump_stop_m: given("bump_stop_m")?,
        wheel_mass_kg: given("wheel_mass_kg")?,
        tyre_pressure_kpa: given("tyre_pressure_kpa")?,
        tyre_width_m: given("tyre_width_m")?,
        tyre_sidewall_m: given("tyre_sidewall_m")?,
        tyre_damping_n_s_per_m: given("tyre_damping_n_s_per_m")?,
        peak_friction: given("peak_friction")?,
        load_sensitivity: given("load_sensitivity")?,
        reference_load_n: given("reference_load_n")?,
        cornering_stiffness_n_per_rad: given("cornering_stiffness_n_per_rad")?,
        slip_stiffness: given("slip_stiffness")?,
        relaxation_length_m: given("relaxation_length_m")?,
        lateral_shape: given("lateral_shape")?,
        lateral_curvature: given("lateral_curvature")?,
        longitudinal_shape: given("longitudinal_shape")?,
        longitudinal_curvature: given("longitudinal_curvature")?,
        pneumatic_trail_m: given("pneumatic_trail_m")?,
        radius_m: number("radius_m", Wheel::default().radius_m)?,
        suspension_m: number("suspension_m", Wheel::default().suspension_m)?,
        stiffness: number("stiffness", Wheel::default().stiffness)?,
        damping: number("damping", Wheel::default().damping)?,
        friction_slip: number("friction_slip", Wheel::default().friction_slip)?,
        drive: flag("drive")?,
        steer: flag("steer")?,
    })
}

/// The vehicle the parameters say, on top of `was` (the entity's vehicle, when it has one):
/// a field left out keeps its value; `wheels` replaces the whole list. A seat's `controls`
/// may name their actuators by name, resolved against `world`.
fn vehicle_of(
    p: &Params<'_>,
    was: Option<&Vehicle>,
    world: &World,
) -> Result<Vehicle, CommandError> {
    let mut vehicle = was.cloned().unwrap_or_default();
    if let Some(wheels) = wheels_of(p)? {
        vehicle.wheels = wheels;
    }
    if let Some(v) = p.f64("max_steer_deg")? {
        vehicle.max_steer_deg = v;
    }
    if let Some(v) = p.f64("engine_force_n")? {
        vehicle.engine_force_n = v;
    }
    if let Some(v) = p.f64("brake_force_n")? {
        vehicle.brake_force_n = v;
    }
    if let Some(v) = p.f64("rolling_resistance")? {
        vehicle.rolling_resistance = v;
    }
    if let Some(v) = p.f64("drag")? {
        vehicle.drag = v;
    }
    if let Some(seats) = seats_of(p, world)? {
        vehicle.seats = seats;
    }
    if let Some(v) = p.f64("enter_reach_m")? {
        vehicle.enter_reach_m = v;
    }
    if let Some(v) = p.str("enter_prompt")? {
        vehicle.enter_prompt = v.to_string();
    }
    if let Some(v) = p.u32("wheel_substeps")? {
        vehicle.wheel_substeps = v;
    }
    if let Some(bars) = bars_of(p)? {
        vehicle.anti_roll = bars;
    }
    if p.is_null("drivetrain") {
        vehicle.drivetrain = None;
    } else if let Some(given) = p.value("drivetrain") {
        vehicle.drivetrain = Some(drivetrain_of(given)?);
    }
    if p.is_null("brakes") {
        vehicle.brakes = None;
    } else if let Some(given) = p.value("brakes") {
        vehicle.brakes = Some(brakes_of(given)?);
    }
    if p.is_null("steering") {
        vehicle.steering = None;
    } else if let Some(given) = p.value("steering") {
        vehicle.steering = Some(steering_of(given)?);
    }
    if p.is_null("tracks") {
        vehicle.tracks = None;
    } else if let Some(given) = p.value("tracks") {
        vehicle.tracks = Some(tracks_of(given)?);
    }
    if let Some(zones) = zones_of(p)? {
        vehicle.zones = zones;
    }
    if p.is_null("sound") {
        vehicle.sound = None;
    } else if let Some(given) = p.value("sound") {
        vehicle.sound = Some(sound_of(given)?);
    }
    Ok(vehicle)
}

/// The hit zones of the `zones` parameter, when given (null takes them away). A value of the
/// wrong shape is refused naming `zones`, the zone and the field, all the way down, as the
/// `drivetrain` block is; a number out of its range, a wheel that is not there, two zones of
/// one name and the rest are left to the document's check, which names them the same way.
fn zones_of(p: &Params<'_>) -> Result<Option<Vec<VehicleZone>>, CommandError> {
    if p.is_null("zones") {
        return Ok(Some(Vec::new()));
    }
    let Some(given) = p.value("zones") else {
        return Ok(None);
    };
    let Some(list) = given.as_array() else {
        return Err(bad(format!(
            "`zones` must be an array of zones {ZONE_NOTATION}, or null to take them away; got {}",
            kind(given)
        )));
    };
    let mut zones = Vec::with_capacity(list.len());
    for (index, value) in list.iter().enumerate() {
        // A field that is not a zone's is refused with the nearest before the block is read,
        // which names the rest.
        if let Some(object) = value.as_object() {
            for key in object.keys() {
                if !ZONE_FIELDS.contains(&key.as_str()) {
                    let hint = match nearest(key, ZONE_FIELDS.iter().copied()) {
                        Some(near) if near != key => format!("; the nearest is \"{near}\""),
                        _ => String::new(),
                    };
                    return Err(bad(format!(
                        "`zones[{index}].{key}` is not a field of a zone: a zone has {}{hint}",
                        ZONE_FIELDS.join(", ")
                    )));
                }
            }
        }
        zones.push(block(value, &format!("zones[{index}]"), ZONE_NOTATION)?);
    }
    Ok(Some(zones))
}

/// The anti-roll bars of the `anti_roll` parameter, when given: an array of `{wheels, n_per_m}`.
/// A value of the wrong shape is refused naming `anti_roll`, the bar and the field; a wheel
/// that is not there, or on two bars, and a number out of its range are left to the document's
/// check, which names them the same way.
fn bars_of(p: &Params<'_>) -> Result<Option<Vec<AntiRollBar>>, CommandError> {
    let Some(given) = p.value("anti_roll") else {
        return Ok(None);
    };
    let Some(list) = given.as_array() else {
        return Err(bad(format!(
            "`anti_roll` must be an array of bars {{wheels, n_per_m}}, got {}",
            kind(given)
        )));
    };
    let mut bars = Vec::with_capacity(list.len());
    for (index, value) in list.iter().enumerate() {
        let at = |field: &str| format!("anti_roll[{index}].{field}");
        let Some(object) = value.as_object() else {
            return Err(bad(format!(
                "`anti_roll[{index}]` must be a bar {{wheels, n_per_m}}, got {}",
                kind(value)
            )));
        };
        for key in object.keys() {
            if !key.as_str().eq("wheels") && !key.as_str().eq("n_per_m") {
                return Err(bad(format!(
                    "`{}` is not a field of an anti-roll bar; a bar has wheels, n_per_m",
                    at(key)
                )));
            }
        }
        let wheels = match object.get("wheels").and_then(Value::as_array) {
            Some(pair) if pair.len() == 2 => {
                let mut pair_of = [0usize; 2];
                for (slot, part) in pair_of.iter_mut().zip(pair.iter()) {
                    *slot = part
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| {
                            bad(format!(
                                "`anti_roll[{index}].wheels` must be [i, j], the places of the \
                                 two wheels in `wheels`, got {}",
                                kind(part)
                            ))
                        })?;
                }
                pair_of
            }
            _ => {
                return Err(bad(format!(
                    "`anti_roll[{index}].wheels` must be [i, j], the places of the two wheels \
                     in `wheels`"
                )));
            }
        };
        let n_per_m = match object.get("n_per_m") {
            None => {
                return Err(bad(format!(
                    "missing `{}`: the force the bar adds to each of its two wheels, in \
                     newtons per metre their springs are compressed differently",
                    at("n_per_m")
                )));
            }
            Some(v) => v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                bad(format!(
                    "`{}` must be a finite number, got {}",
                    at("n_per_m"),
                    kind(v)
                ))
            })?,
        };
        bars.push(AntiRollBar { wheels, n_per_m });
    }
    Ok(Some(bars))
}

fn add_spec() -> CommandSpec {
    spec(
        "vehicle.add",
        "Add Vehicle",
        &format!(
            "Gives the entity a `vehicle` component: from the next tick, or from the start of the \
             simulation, the physics carries its `body` on wheels that are data. Each wheel hangs \
             from its `position` in the entity's own frame and looks for the ground straight down \
             (the entity's -y). A wheel without a tyre is a ray of its rest length plus its \
             radius: on the ground it pushes the body with its spring (`stiffness`, newtons per \
             kilogram of body per metre of compression: a vehicle sags `g / (wheels x stiffness)`, \
             8 cm with the default 30) and its damper. Given `wheel_mass_kg` or a `tyre_...` \
             field, the wheel has a tyre: it is cast as a cylinder, it has a mass of its own \
             between its spring and a pneumatic tyre (stiff from the pressure, the width and the \
             sidewall; it squashes under its load, up to its rim at the sidewall's height, which \
             is counted), its strut takes `spring_n_per_m`, `bump_n_s_per_m`, `rebound_n_s_per_m`, \
             `travel_m` and `bump_stop_m`, and the wheels are stepped `wheel_substeps` times in \
             each tick. `anti_roll` joins the two wheels of an axle. Driving is input (sim.input \
             for the vehicle's entity: `throttle`, `steer`, `brake`), \
             divided over the `drive` wheels as the engine's force and over all wheels as the \
             brakes' force; the `steer` wheels turn by `steer` times `max_steer_deg`, at once, or \
             at the rate a `steering` block gives, falling with the speed, and come back towards \
             straight by their tyres' self-aligning moment once `steer` asks nothing. A \
             `drivetrain` block puts an engine, a clutch, a gearbox and differentials behind \
             the driven wheels instead, `throttle` a share of its torque curve, and a `brakes` \
             block makes the brakes a torque on each wheel, with a handbrake \
             (design/vehicle-dynamics.md, *Step 3*). The \
             rolling resistance and the drag hold it back; nothing else does, so give the engine \
             a force that can reach the speed wanted. The entity needs a `body` (body.add), and \
             a shape or a model that is its chassis: put the wheels below it, so its collider \
             does not touch the ground first. A vehicle rests on its springs awake: it never \
             sleeps. A world holds at most {} vehicles: one more is refused, naming the entity \
             and the limit. Its `seats` are where characters sit (vehicle.enter, and a driver's input \
             drives it); `enter_reach_m` and `enter_prompt` say how a player beside it gets in. \
             Every number is checked and refused by name with the nearest valid value.",
            gamecraft_world::limits::MAX_VEHICLES
        ),
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("wheels", T::Array, WHEELS_PARAM_DOC).required(),
            param(
                "max_steer_deg",
                T::Number,
                "How far the steering wheels turn at full `steer`, 0 to 90. Left out, 45.",
            )
            .unit("deg"),
            param(
                "engine_force_n",
                T::Number,
                "The engine's force at full `throttle` (-1 reverses), 0 to 1e8: a car of \
                 1200 kg reaches about 10 m/s with 4000 N against a drag of 40 and the default \
                 rolling resistance. Left out, 5000.",
            )
            .unit("N"),
            param(
                "brake_force_n",
                T::Number,
                "The brakes' force at full `brake`, 0 to 1e8: 6000 N stops 1200 kg from \
                 10 m/s in 10 m. Left out, 10000.",
            )
            .unit("N"),
            param(
                "rolling_resistance",
                T::Number,
                "What holds a wheel on the ground back, as a share of the weight it carries \
                 (0 to 1): 0.015 is a car tyre on tarmac. Left out, 0.015.",
            ),
            param(
                "drag",
                T::Number,
                "What holds the vehicle back over its speed squared, in newtons per \
                 (m/s)^2, 0 to 1e4: the steady speed is the square root of the engine's \
                 force less the rolling resistance, over the drag. Left out, 0.5.",
            )
            .unit("N/(m/s)^2"),
            param(
                "wheel_substeps",
                T::Integer,
                "How many steps the wheels take in each tick of the simulation, 1 to 32: the \
                 springs, the dampers and the tyres are stepped this many times between two \
                 steps of the body, so a stiffer spring or a heavier wheel can be stable. Left \
                 out, 8.",
            ),
            param(
                "anti_roll",
                T::Array,
                "The anti-roll bars: an array of {wheels, n_per_m}, each joining two wheels of \
                 an axle by their places in `wheels` (a wheel is on at most one bar). \
                 `n_per_m`, 0 to 1e8: the force the bar adds to each of its two wheels, in \
                 newtons per metre their springs are compressed differently. Left out, none.",
            ),
            param("drivetrain", T::Object, DRIVETRAIN_PARAM_DOC),
            param("brakes", T::Object, BRAKES_PARAM_DOC),
            param("steering", T::Object, STEERING_PARAM_DOC),
            param("tracks", T::Object, TRACKS_PARAM_DOC),
            param("zones", T::Array, ZONES_PARAM_DOC),
            param("sound", T::Object, SOUND_PARAM_DOC),
        ]
        .into_iter()
        .chain(seat_params())
        .collect(),
        &format!("{{entity, vehicle: {VEHICLE_SHAPE}}}"),
        json!({"entity": "Crate", "wheels": [
            {"position": [-0.8, 0.0, -1.3], "steer": true},
            {"position": [0.8, 0.0, -1.3], "steer": true},
            {"position": [-0.8, 0.0, 1.3], "drive": true},
            {"position": [0.8, 0.0, 1.3], "drive": true}
        ], "max_steer_deg": 35, "engine_force_n": 4000, "drag": 40, "seats": [
            {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5],
             "exit": [-1.6, 0.0, -0.5], "camera": {"mode": "first_person"}},
            {"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}
        ], "zones": [
            {"name": "front_left", "wheel": 0},
            {"name": "engine", "box": {"at": [0.0, 0.9, -1.6], "size": [1.4, 0.8, 1.0]},
             "part": "engine", "armour_mm": 6.0, "health": 800.0}
        ]}),
    )
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let vehicle = vehicle_of(&p, None, &edit.world)?;
    let shown = vehicle_json(&vehicle);
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Vehicle(vehicle)),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "vehicle": shown}))
}

fn set_spec() -> CommandSpec {
    spec(
        "vehicle.set",
        "Set Vehicle",
        "Changes the vehicle of the entity: a field left out keeps its value. `wheels`, \
         `anti_roll`, `seats` and `zones` replace the whole list, and `drivetrain`, `brakes`, \
         `steering`, `tracks` and `sound` the whole block (null takes one away) (a seat changed or gone under \
         sits in it stands that character where it was). While playing, the vehicle is made \
         again on its body where it stands and goes on with its input; how far its wheels have \
         compressed and rolled is kept while the wheels are the same in number, so a tyre's \
         `tyre_pressure_kpa` changes while it is driven, without a jolt, and a spring's or a \
         damper's new number acts from the next tick; what its zones lost is kept while they \
         are the same. Refused for an entity without a vehicle \
         (vehicle.add gives one).",
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("wheels", T::Array, WHEELS_PARAM_DOC),
            param(
                "max_steer_deg",
                T::Number,
                "How far the steering wheels turn at full `steer`, 0 to 90.",
            )
            .unit("deg"),
            param(
                "engine_force_n",
                T::Number,
                "The engine's force at full `throttle`.",
            )
            .unit("N"),
            param(
                "brake_force_n",
                T::Number,
                "The brakes' force at full `brake`.",
            )
            .unit("N"),
            param(
                "rolling_resistance",
                T::Number,
                "What holds a wheel on the ground back, as a share of the weight, 0 to 1.",
            ),
            param(
                "drag",
                T::Number,
                "What holds it back over its speed squared.",
            )
            .unit("N/(m/s)^2"),
            param(
                "wheel_substeps",
                T::Integer,
                "How many steps the wheels take in each tick of the simulation, 1 to 32.",
            ),
            param(
                "anti_roll",
                T::Array,
                "The anti-roll bars: an array of {wheels, n_per_m}; none for an empty array.",
            ),
            param("drivetrain", T::Object, DRIVETRAIN_PARAM_DOC),
            param("brakes", T::Object, BRAKES_PARAM_DOC),
            param("steering", T::Object, STEERING_PARAM_DOC),
            param("tracks", T::Object, TRACKS_PARAM_DOC),
            param("zones", T::Array, ZONES_PARAM_DOC),
            param("sound", T::Object, SOUND_PARAM_DOC),
        ]
        .into_iter()
        .chain(seat_params())
        .collect(),
        &format!("{{entity, vehicle: {VEHICLE_SHAPE}}}"),
        json!({"entity": "Crate", "max_steer_deg": 30, "brake_force_n": 8000}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let was = edit.world.entity(id).and_then(|e| e.vehicle().cloned());
    let Some(was) = was else {
        return Err(failed(format!(
            "entity {id} has no vehicle to set; give it one with vehicle.add"
        )));
    };
    let vehicle = vehicle_of(&p, Some(&was), &edit.world)?;
    let shown = vehicle_json(&vehicle);
    match edit.world.entity_mut(id) {
        Some(entity) => entity.set_component(Component::Vehicle(vehicle)),
        None => return Err(failed(format!("no entity {id} in the world"))),
    }
    Ok(json!({"entity": id.0, "vehicle": shown}))
}

fn remove_spec() -> CommandSpec {
    spec(
        "vehicle.remove",
        "Remove Vehicle",
        "Takes the `vehicle` component off the entity: the physics no longer carries its body \
         on wheels from the next tick, its input goes with it, and the body falls or rests on \
         its own collider. Taking it off an entity that has no vehicle changes nothing.",
        vec![param("entity", T::Entity, "The entity: its id or name.").required()],
        "{entity, removed}",
        json!({"entity": "Crate"}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let removed = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id} in the world")))?
        .remove_component("vehicle")
        .is_some();
    Ok(json!({"entity": id.0, "removed": removed}))
}

fn repair_spec() -> CommandSpec {
    spec(
        "vehicle.repair",
        "Repair Vehicle",
        "Mends the hit zones of the vehicle while a simulation runs (design/physics.md, \
         *Vehicle damage*): each zone's health back to what its component gives, so a flat tyre \
         is whole again from the next tick, a disabled engine gives torque and a leaking tank \
         holds; a tank is filled again too, a punctured tyre inflated to its wheel's pressure \
         and an engine's curve leaves it the whole torque. `zone` names one zone to mend; left out, every one \
         is. Nothing of it is in the document. Refused, naming the parameter and the nearest \
         valid value, for a zone the vehicle does not have, and for an entity whose vehicle has \
         no zones or that has none. Not for a world that is not being played: a zone of the \
         document is never hurt.",
        vec![
            param("entity", T::Entity, "The vehicle: its id or name.").required(),
            param(
                "zone",
                T::String,
                "The zone to mend, by its name. Left out: every zone.",
            ),
        ],
        "{entity, zone, repaired: [name], zones: [{name, part, hollow, wheel, flat, health, health_max, \
         torque, fuel_l, leaked_l, tyre_pressure_kpa, on?, opens?}], engine_runs}",
        json!({"entity": "Crate", "zone": "engine"}),
    )
    .play()
}

fn repair(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = entity_of(&p, sim.world())?;
    let names = sim.vehicle_zone_names(id);
    let zone = match p.str("zone")? {
        Some(name) => {
            let Some(index) = names.iter().position(|zone| *zone == name) else {
                if names.is_empty() {
                    return Err(bad(format!(
                        "`zone`: the vehicle of entity {id} has no zones (its `zones`), so \
                         there is nothing to mend"
                    )));
                }
                let hint = match nearest(name, names.iter().copied()) {
                    Some(near) if near != name => format!("; the nearest is \"{near}\""),
                    _ => String::new(),
                };
                return Err(bad(format!(
                    "`zone`: the vehicle of entity {id} has no zone named \"{name}\"{hint}"
                )));
            };
            Some(index)
        }
        None => None,
    };
    let repaired = sim.repair_vehicle(id, zone).map_err(failed)?;
    let zones = sim.vehicle_zones(id).map(zones_json).unwrap_or(Value::Null);
    let engine_runs = sim.engine_runs(id);
    let zone = p.str("zone")?;
    Ok(json!({
        "entity": id.0,
        "zone": zone,
        "repaired": repaired,
        "zones": zones,
        "engine_runs": engine_runs,
    }))
}

fn inspect_spec() -> CommandSpec {
    spec(
        "vehicle.inspect",
        "Inspect Vehicle",
        "Reads the vehicle of the entity as the last step left it, while a simulation runs: \
         its speed along its facing (`speed_mps`; negative in reverse), its yaw rate and \
         whether the body sleeps (a vehicle on its wheels does not), the input it was last \
         given (`input`, null without one), and each wheel: whether it is on the ground \
         (`contact`), and on which entity (`on`, null for the terrain), where (`point`), the \
         ground's `normal`, how far the spring is compressed (`compression_m`; `suspension_m` \
         is its rest length less that) and how fast (`rate_mps`), what it pushes with: the \
         whole (`force_n`), and the spring's, the bump stop's, the anti-roll bar's and the \
         damper's share (`spring_force_n`, `stop_force_n`, `bar_force_n`, `damper_force_n`); \
         how far it steers (`steer_deg`); how fast it spins (`spin_rad_s`) and how far it has \
         rolled (`spin_deg`); its tyre's slip: the ratio of the rim's speed over its contact's \
         (`slip_ratio`: 0 for a wheel that rolls, negative under the brakes, positive when it \
         wheelspins) and the angle of its sideways slide (`slip_angle_deg`, negative in a turn \
         to the left), with how fast the contact slides sideways (`slip_mps`); what the \
         tyre gave in the last step along its rolling direction (`longitudinal_force_n`: \
         positive drives the vehicle) and along its axle, to the left (`lateral_force_n`: in a \
         turn it points to its centre), as forces and as impulses \
         (`forward_impulse_ns`, `side_impulse_ns`); and `skid`, the share of its grip the tyre \
         kept (1: it held). What it stands on (`surface`: the name of the material under it, \
         of the entity it stands on or the ground's, null where none is named) and how much \
         of its grip that surface leaves it, the rain included (`grip`: 1 on dry asphalt, 0.6 \
         on gravel, 0.7 on asphalt under full rain, 0.1 on ice; \
         `design/vehicle-dynamics.md`, *Grip per surface*); and the torques on it: what the \
         drivetrain gave it (`drive_torque_nm`) and what its brake holds it with \
         (`brake_torque_nm`), 0 where there is none. With a `drivetrain` block its \
         `drivetrain`: how fast the engine turns (`engine_rpm`) and the torque it gave \
         (`engine_torque_nm`: negative when a closed throttle brakes); the `gear` (-1 \
         reverse, 0 neutral, 1 and up), how many forward `gears` there are and whether the \
         box shifts by itself (`automatic`); the shift under way (`shifting`: {to, \
         ticks_left}, null when none is); how far the `clutch` is engaged (0 to 1), whether \
         it slipped (`clutch_slipping`) and the torque it carried (`clutch_torque_nm`); and \
         whether each differential turns its two sides together (`differentials`: the axles' \
         in their order with their `wheels`, then the transfer case's): locked by its kind or \
         by `diff_lock`. Null without the block (`design/vehicle-dynamics.md`, *Step 3*). With a \
         `tracks` block its `bands`, the left first: for each how fast its sprocket lays it \
         over the ground (`sprocket_mps`), its slip (`slip`: the sprocket's speed less the \
         ground's, as a wheel's `slip_ratio`), what it carried (`load_n`), how deep it sank \
         (`sinkage_m`) and the pressure it puts on the ground (`ground_pressure_pa`); its road \
         wheels are read like any other, a band's grip in what their tyre gave \
         (`design/vehicle-dynamics.md`, *Tracks*). A wheel with a tyre is cast as a \
         cylinder (`cast`): how \
         far the tyre is squashed (`tyre_deflection_m`), its `tyre_pressure_kpa` and \
         `tyre_stiffness_n_per_m`, how often its rim has met the ground (`rim_strikes`) and \
         whether it is on it now (`on_rim`). How far its steering wheels are turned (`steer_deg`: \
         with a `steering` block, the angle they have reached, not the one asked; once `steer` \
         asks nothing, the one their tyres' self-aligning moment is bringing back towards \
         straight). On soft ground (*Step 4*): how far it has sunk \
         (`sinkage_m`), the depth of the rut under it (`rut_depth_m`), the resistance of the \
         rut it compacts (`compaction_n`), the pressure it puts on the ground \
         (`ground_pressure_pa`), what the soil leaves of the tyre's grip (`soil_friction`, \
         null on firm ground) and the tyre's moment about its steering axis from its pneumatic \
         trail (`aligning_torque_nm`: positive to the left, so negative in a turn to the left; \
         it moves a `steering` block's wheels once the driver lets go of them, and is read on \
         every wheel; `pneumatic_trail_m` of the wheel is the trail). The vehicle's \
         `substeps`, and `problem`: null, \
         or why its wheels were not stepped in a tick. And its `seats` with whoever sits in \
         each (`occupant`, null when free) and whether each lets the one in it use its own \
         weapon (`weapons`; design/physics.md, *Seats*), and since 2026-12-09 `eye_m`: where \
         the one in it has its eyes while it is taken, as the simulation has them (`Sim::eye`: \
         over a `cushion`, at a seat's `eye`, else a standing body's over the seat), null when \
         free. Whether its parking brake is on (`parking_brake`: \
         design/vehicle-dynamics.md, *The parking brake*), and whether the block gives it one \
         (`has_parking_brake`, false without a `brakes` block). With hit zones \
         (design/physics.md, *Vehicle damage*): each wheel's `flat` (its zone at no health, or a punctured tyre with no air \
         left), `engine_runs` (false while an engine zone is at no health or a tank is empty), \
         and its `zones`: each by `name`, what it is for (`part`; `wheel`, the place of the \
         wheel whose tyre it is), whether it is `flat`, its `health` and `health_max`, the share \
         of the engine's torque an `engine` zone's `torque_at_health` curve leaves it (`torque`; \
         null without a curve), for a tank its `fuel_l` left and `leaked_l`, and for a tyre that \
         can puncture its `tyre_pressure_kpa`; `hollow` is true for the cabin and for an opening \
         in a wall, which shows the zone it `opens` (as a zone under a mount's node shows \
         `on`). Before the first step the wheels are not on the \
         ground. Its `actuators`, the joints below it driven toward a \
         target by input (design/physics.md, *Actuators*): each where it is, where it is \
         going, how hard it pushed in the last step and whether it is stalled; `[]` without \
         one. And its `assembly`: the vehicle with every body jointed below it and what it \
         carries, as the last step left them, its `mass_kg` and its `centre_of_mass`, with the \
         `parts` and the bodies `carried` (`design/physics.md`, *Actuators*). Each seat's \
         `controls`: the actuators its occupant's actions drive, `{actuator, axis}` pairs. Its \
         `load_n`: what rested on it without a joint pushed it with in the last step, newtons \
         on the world axes (a crate in its bed pushes down with its weight, which its wheels \
         carry; design/vehicle-dynamics.md, *A resting load*).",
        vec![param("entity", T::Entity, "The vehicle: its id or name.").required()],
        "{entity, speed_mps, yaw_rate_dps, sleeping, substeps, problem, input, parking_brake, has_parking_brake, steer_deg, load_n, drivetrain: null | \
         {engine_rpm, engine_torque_nm, gear, gears, automatic, shifting, clutch, \
         clutch_slipping, clutch_torque_nm, differentials: [{wheels, transfer, locked}]}, \
         wheels: [{index, \
         position, cast, contact, on, point, normal, suspension_m, compression_m, rate_mps, flat, \
         steer_deg, force_n, spring_force_n, stop_force_n, bar_force_n, damper_force_n, \
         spin_rad_s, slip_ratio, slip_angle_deg, slip_mps, spin_deg, longitudinal_force_n, \
         lateral_force_n, surface, grip, forward_impulse_ns, side_impulse_ns, skid, \
         drive_torque_nm, brake_torque_nm, tyre_deflection_m, \
         tyre_pressure_kpa, tyre_stiffness_n_per_m, rim_strikes, on_rim, sinkage_m, \
         rut_depth_m, compaction_n, ground_pressure_pa, soil_friction, aligning_torque_nm}], \
         seats: [{id, role, weapons, occupant, eye_m, mount, controls: [{actuator, axis}]}], zones: [{name, part, hollow, wheel, flat, health, \
         health_max, torque, fuel_l, leaked_l, tyre_pressure_kpa, on?, opens?}], engine_runs, enter_reach_m, enter_prompt, actuators: [{ACTUATOR_DOC}], \
         bands: [{name, sprocket_mps, slip, load_n, sinkage_m, ground_pressure_pa}], \
         assembly: null | {parts, mass_kg, centre_of_mass, carried, carried_kg}}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn inspect(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = entity_of(&p, sim.world())?;
    state_json(sim, id)
}

/// Every vehicle of the running world as `sim.state` lists them, in id order.
pub(crate) fn vehicles_json(sim: &gamecraft_sim::Sim) -> Result<Vec<Value>, CommandError> {
    sim.vehicles()
        .map(|id| state_json(sim, id))
        .collect::<Result<Vec<_>, _>>()
}

/// A vehicle of the running world as the last step left it: `vehicle.inspect`'s answer and
/// one of `sim.state`'s `vehicles`.
fn state_json(sim: &gamecraft_sim::Sim, id: EntityId) -> Result<Value, CommandError> {
    let state = sim.vehicle(id).map_err(failed)?;
    let component = sim.world().entity(id).and_then(|e| e.vehicle());
    let zones = sim.vehicle_zones(id);
    let flat = |index: usize| {
        zones.as_ref().is_some_and(|zones| {
            zones
                .iter()
                .any(|zone| zone.wheel == Some(index) && zone.flat)
        })
    };
    // What a tyre finds on the ground under each wheel: the water standing there, how soaked
    // the ground is, and whether it is dry, wet or mud (`docs/design/run-water.md`).
    let ground: Vec<(f64, f64, gamecraft_world::CellState)> = state
        .wheels
        .iter()
        .map(|wheel| {
            let [x, _, z] = wheel.point;
            (
                sim.runoff().depth_at(x, z),
                sim.runoff().wetness_at(x, z),
                sim.runoff_state_at(x, z),
            )
        })
        .collect();
    let wheels: Vec<Value> = state
        .wheels
        .iter()
        .enumerate()
        .map(|(index, wheel)| {
            let mut shown = json!({
                "index": index,
                "position": component.and_then(|v| v.wheels.get(index)).map(|w| w.position),
                "contact": wheel.contact,
                "on": wheel.on.map(|id| id.0),
                "point": wheel.point,
                "normal": wheel.normal,
                "cast": wheel.cast,
                "suspension_m": wheel.suspension_m,
                "compression_m": wheel.compression_m,
                "rate_mps": wheel.rate_mps,
                "steer_deg": wheel.steer_deg,
                "force_n": wheel.force_n,
                "spring_force_n": wheel.spring_force_n,
                "stop_force_n": wheel.stop_force_n,
                "bar_force_n": wheel.bar_force_n,
                "damper_force_n": wheel.damper_force_n,
                "spin_rad_s": wheel.spin_rad_s,
                "slip_ratio": wheel.slip_ratio,
                "slip_angle_deg": rad_to_deg(wheel.slip_angle),
                "slip_mps": wheel.slip_mps,
                "spin_deg": wheel.spin_deg,
                "longitudinal_force_n": wheel.longitudinal_force_n,
                "lateral_force_n": wheel.lateral_force_n,
                "surface": wheel.surface.clone().map(Value::String).unwrap_or(Value::Null),
                "grip": wheel.grip,
                "forward_impulse_ns": wheel.forward_impulse_ns,
                "side_impulse_ns": wheel.side_impulse_ns,
                "skid": wheel.skid,
                "tyre_deflection_m": wheel.tyre_deflection_m,
                "tyre_pressure_kpa": wheel.tyre_pressure_kpa,
                "tyre_stiffness_n_per_m": wheel.tyre_stiffness_n_per_m,
                "rim_strikes": wheel.rim_strikes,
                "on_rim": wheel.on_rim,
                "drive_torque_nm": wheel.drive_torque_nm,
                "brake_torque_nm": wheel.brake_torque_nm,
                "sinkage_m": wheel.sinkage_m,
                "rut_depth_m": wheel.rut_depth_m,
                "compaction_n": wheel.compaction_n,
                "ground_pressure_pa": wheel.ground_pressure_pa,
                "soil_friction": wheel.soil_friction,
                "aligning_torque_nm": wheel.aligning_torque_nm,
            });
            // (The macro recurses per token: one entry more in its list is over Rust's limit.)
            if let Some(object) = shown.as_object_mut()
                && let Some((water_m, wetness, state)) = ground.get(index).copied()
            {
                object.insert("flat".to_owned(), json!(flat(index)));
                object.insert("water_m".to_owned(), json!(water_m));
                object.insert("wetness".to_owned(), json!(wetness));
                object.insert("ground".to_owned(), json!(state.name()));
            }
            shown
        })
        .collect();
    let wheels_of = component.map(|v| v.wheels.as_slice()).unwrap_or_default();
    let axles = component
        .and_then(|v| v.drivetrain.as_ref())
        .and_then(|drivetrain| drivetrain.axles_over(wheels_of).ok());
    let drivetrain = state.drivetrain.as_ref().map(|d| {
        json!({
            "engine_rpm": d.engine_rpm,
            "engine_torque_nm": d.engine_torque_nm,
            "gear": d.gear,
            "gears": d.gears,
            "automatic": d.automatic,
            "shifting": d.shifting.map(|(to, ticks_left)| json!({"to": to, "ticks_left": ticks_left})),
            "clutch": d.clutch,
            "clutch_slipping": d.clutch_slipping,
            "clutch_torque_nm": d.clutch_torque_nm,
            "differentials": d
                .locked
                .iter()
                .enumerate()
                .map(|(index, locked)| {
                    let axles = axles.as_deref().unwrap_or_default();
                    json!({
                        "wheels": axles.get(index).map(|axle| json!(axle.wheels)),
                        "transfer": index >= axles.len(),
                        "locked": locked,
                    })
                })
                .collect::<Vec<_>>(),
        })
    });
    let input = sim
        .vehicle_input(id)
        .map(|input| crate::play_cmds::vehicle_input_json(id.0, input));
    let occupants = sim.seat_occupants(id);
    let seats: Vec<Value> = component
        .map(|v| v.seats.as_slice())
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, seat)| {
            // The seat's ring mount as the last step left it (`design/physics.md`, *A ring
            // mount*); null for a seat without one.
            let mount = state
                .mounts
                .get(index)
                .copied()
                .flatten()
                .zip(sim.mount_world(id, index))
                .map(|(state, aim)| crate::mount_cmds::mount_json(&state, aim))
                .unwrap_or(Value::Null);
            json!({
                "id": seat.id,
                "role": seat.role,
                "weapons": seat.weapons,
                "occupant": occupants.get(index).copied().flatten().map(|who| who.0),
                // The eyes of the one in it, where the simulation has them (`Sim::eye`);
                // null in a free seat.
                "eye_m": occupants
                    .get(index)
                    .copied()
                    .flatten()
                    .and_then(|who| sim.eye(who)),
                "mount": mount,
                "controls": seat
                    .controls
                    .iter()
                    .map(|control| json!({"actuator": control.actuator.0, "axis": control.axis}))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    // Its bands, when it is a tracked vehicle (`design/vehicle-dynamics.md`, *Tracks*).
    let bands: Vec<Value> = state
        .bands
        .iter()
        .map(|band| {
            json!({
                "name": band.name,
                "sprocket_mps": band.sprocket_mps,
                "slip": band.slip,
                "load_n": band.load_n,
                "sinkage_m": band.sinkage_m,
                "ground_pressure_pa": band.ground_pressure_pa,
            })
        })
        .collect();
    // The actuators below it and what it hangs together with (`design/physics.md`,
    // *Actuators*).
    let actuators = crate::actuator_cmds::actuators_json(sim, id);
    let assembly = crate::actuator_cmds::assembly_json(sim, id);
    // The parking brake as the simulation has it, and whether the vehicle has one at all.
    let parking_brake = sim.parking_brake(id).map_err(failed)?;
    let has_parking_brake = component
        .and_then(|vehicle| vehicle.brakes.as_ref())
        .is_some_and(|brakes| brakes.has_parking_brake());
    let mut shown = json!({
        "entity": id.0,
        "speed_mps": state.speed_mps,
        "yaw_rate_dps": state.yaw_rate_dps,
        "sleeping": state.sleeping,
        "substeps": state.substeps,
        "casts": state.casts,
        "problem": state.problem,
        "input": input,
        "steer_deg": state.steer_deg,
        "load_n": state.load_n,
        "wheels": wheels,
        "drivetrain": drivetrain,
        "bands": bands,
        "seats": seats,
        "zones": zones.map(zones_json).unwrap_or(Value::Null),
        "engine_runs": sim.engine_runs(id),
        "enter_reach_m": component.map(|v| v.enter_reach_m),
        "enter_prompt": component.map(|v| v.enter_prompt.as_str()),
        "actuators": actuators,
        "assembly": assembly,
    });
    // (One entry more in the macro's list is over Rust's limit of recursion.)
    if let Some(object) = shown.as_object_mut() {
        object.insert("parking_brake".to_owned(), json!(parking_brake));
        object.insert("has_parking_brake".to_owned(), json!(has_parking_brake));
    }
    Ok(shown)
}
