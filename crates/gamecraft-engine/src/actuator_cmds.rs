//! What the answers say of actuators (`docs/design/physics.md`, *Actuators*): how
//! `joint.inspect`, `vehicle.inspect` and `sim.state` read one back, how `sim.input` takes
//! the `axes` and `targets` of a body's actuators, and what a body hangs together with
//! ([`assembly_json`]). The commands themselves are in `joint_cmds`, `vehicle_cmds` and
//! `play_cmds`.

use std::collections::BTreeMap;

use gamecraft_sim::ActuatorRead;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: assembly_spec,
    handler: Handler::Play(assembly),
}];

fn assembly_spec() -> CommandSpec {
    spec(
        "body.assembly",
        "Body Assembly",
        "Reads what a body hangs together with, as the last step left it, while a simulation \
         runs: the body itself and every body jointed below it (its `parts`, the body first, \
         then in id order: a vehicle's tools, a boom's bucket, whatever a chain of joints hangs \
         from it), their `mass_kg` together and their `centre_of_mass` on the world axes, and \
         what it `carries`: the bodies a part of it pushes up with at least a third of its push \
         (more than a ramp of 20 degrees) that move with it (within 0.5 m/s), in id order, with \
         their `carried_kg`. The mass and the centre of mass include what is carried: a crate \
         in a raised bucket is carried, a crate the bucket merely rests on is not. So a \
         vehicle's centre of mass follows the pose of its tools (design/physics.md, \
         *Actuators*); `vehicle.inspect` shows the same of a vehicle as its `assembly`. \
         Refused without a running simulation and for an entity the physics holds no body for.",
        vec![param("entity", T::Entity, "The body: its id or name.").required()],
        "{entity, assembly: {parts, mass_kg, centre_of_mass, carried, carried_kg}}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn assembly(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let shown = assembly_json(sim, id);
    if shown.is_null() {
        return Err(failed(format!(
            "the physics holds no body for entity {id}; give it one with entity.add or \
             entity.set_component (`body`), or name a body of the running world"
        )));
    }
    Ok(json!({"entity": id.0, "assembly": shown}))
}

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::kind_of;
use crate::spec::{CommandSpec, ParamType as T, param, spec};

/// An actuator as the last step left it ([`gamecraft_sim::Sim::actuator`]):
/// `{kind, position_deg, target_deg, speed_dps, accel_dps2, max_torque_nm, torque_nm, axis,
/// stalled}` for a hinge, `{kind, position_m, target_m, speed_mps, accel_mps2, max_force_n,
/// force_n, axis, stalled}` for a slider (`accel_dps2`, `accel_mps2`: how fast its speed
/// ramps, its own or twice its speed). `position` and `target` from the pose the joint was made at; `torque_nm`
/// (`force_n`) is how hard it pushed along its axis in the last substep, the way a positive
/// speed turns or slides: what it carries when it holds still, its limit when it is stalled;
/// `axis` is what the body it hangs from was last given with `sim.input`, -1 to 1 (what the
/// seats add is not in it); `stalled` once it has pushed at its limit for a quarter of a
/// second without coming any closer to its target ([`gamecraft_sim::STALL_TICKS`]): one
/// still coming up to speed under all it has is not stalled.
pub(crate) fn actuator_json(read: &ActuatorRead) -> Value {
    let entity = read.entity.0;
    let (axis, stalled) = (read.axis, read.stalled);
    if read.rotary {
        json!({
            "entity": entity,
            "kind": "revolute",
            "position_deg": read.position,
            "target_deg": read.target,
            "speed_dps": read.speed,
            "accel_dps2": read.accel,
            "max_torque_nm": read.limit,
            "torque_nm": read.load,
            "axis": axis,
            "stalled": stalled,
        })
    } else {
        json!({
            "entity": entity,
            "kind": "prismatic",
            "position_m": read.position,
            "target_m": read.target,
            "speed_mps": read.speed,
            "accel_mps2": read.accel,
            "max_force_n": read.limit,
            "force_n": read.load,
            "axis": axis,
            "stalled": stalled,
        })
    }
}

/// The actuators that hang from the body `head`, in id order, as the last step left them.
pub(crate) fn actuators_json(sim: &gamecraft_sim::Sim, head: EntityId) -> Vec<Value> {
    sim.actuators_of(head).iter().map(actuator_json).collect()
}

/// The actuators of the running world that hang from a body with no `vehicle` component, in
/// id order (those of a vehicle are in its own answer): `sim.state`'s `actuators`, only where
/// there is one.
pub(crate) fn loose_actuators_json(sim: &gamecraft_sim::Sim) -> Vec<Value> {
    sim.actuators()
        .filter(|read| {
            let hangs_from_vehicle = sim
                .world()
                .actuator_head(read.entity)
                .and_then(|head| sim.world().entity(head))
                .is_some_and(|entity| entity.vehicle().is_some());
            !hangs_from_vehicle
        })
        .map(|read| actuator_json(&read))
        .collect()
}

/// What the body `head` hangs together with, as the last step left it
/// ([`gamecraft_sim::Sim::assembly`]): `{parts, mass_kg, centre_of_mass, carried,
/// carried_kg}`, the parts the body and every body jointed below it (the head first, then in
/// id order), and what it carries: the bodies a part pushes up and that move with it. Null
/// when the physics holds no body for it (before it has one, or after it lost it).
pub(crate) fn assembly_json(sim: &gamecraft_sim::Sim, head: EntityId) -> Value {
    match sim.assembly(head) {
        None => Value::Null,
        Some(assembly) => json!({
            "parts": assembly.parts.iter().map(|id| id.0).collect::<Vec<_>>(),
            "mass_kg": assembly.mass_kg,
            "centre_of_mass": assembly.centre_of_mass,
            "carried": assembly.carried.iter().map(|id| id.0).collect::<Vec<_>>(),
            "carried_kg": assembly.carried_kg,
        }),
    }
}

/// The `axes` or `targets` parameter of `sim.input` (`name`): an object from an actuator's id
/// or name to a number, or null for none. `Ok(None)` when the parameter is left out.
pub(crate) fn actuators_map(
    p: &Params<'_>,
    name: &str,
    world: &World,
) -> Result<Option<BTreeMap<EntityId, f64>>, CommandError> {
    let Some(value) = p.value(name) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(object) = value.as_object() else {
        return Err(bad(format!(
            "`{name}` must be an object from an actuator's id or name to a number, got {}",
            kind_of(value)
        )));
    };
    let mut map = BTreeMap::new();
    for (key, value) in object {
        let id = match key.parse::<u64>() {
            Ok(number) if world.entity(EntityId(number)).is_some() => EntityId(number),
            _ => world
                .find(key)
                .map_err(|why| bad(format!("`{name}.{key}`: {why}")))?,
        };
        let Some(number) = value.as_f64() else {
            return Err(bad(format!(
                "`{name}.{key}` must be a number, got {}",
                kind_of(value)
            )));
        };
        map.insert(id, number);
    }
    Ok(Some(map))
}
