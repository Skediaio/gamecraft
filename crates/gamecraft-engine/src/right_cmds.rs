//! Righting (`docs/design/vehicle-dynamics.md`, *Righting*): `vehicle.right`, a play command
//! that sets a vehicle that lies over back on its wheels with all that hangs from it.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: right_spec,
    handler: Handler::Play(right),
}];

fn right_spec() -> CommandSpec {
    spec(
        "vehicle.right",
        "Right Vehicle",
        "Sets a vehicle back on its wheels, however it lies, while a simulation runs \
         (design/vehicle-dynamics.md, *Righting*): where it lies, or on the nearest ground \
         within 6 m where nothing is in its way and the slope is at most 20 degrees; level \
         with that ground, at rest, facing the way it faced or `yaw_deg`. What a joint hangs \
         on it (an arm, a blade, a tipping body, a trailer) comes along, back where its joint \
         was made, and its actuators hold there; body.teleport moves the vehicle alone. Its \
         parking brake, if it has one, is on. Who sits in it stays seated, what its tools \
         carry stays in them, and its damage stays (vehicle.repair). It rights a vehicle \
         that stands as well: a rule asks `tilt` first. Refused for an entity that is no \
         vehicle, one that itself hangs from a joint or is held, and when no such ground is \
         free; nothing moves then.",
        vec![
            param("entity", T::Entity, "The vehicle: its id or name.").required(),
            param(
                "yaw_deg",
                T::Number,
                "Which way it faces when it stands (0 north, 90 west). Left out: the way it \
                 faced.",
            )
            .unit("deg"),
        ],
        "{entity, position: [x, y, z], yaw_deg, pitch_deg, roll_deg, leaned_deg (how far it \
         leaned from upright), moved_m (how far over the ground it was moved), parts: [ids, \
         the vehicle first]}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn right(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id: EntityId = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let righted = sim
        .right_vehicle(id, p.f64("yaw_deg")?)
        .map_err(|why| failed(why.to_string()))?;
    let parts: Vec<u64> = righted.parts.iter().map(|part| part.0).collect();
    Ok(json!({
        "entity": id.0,
        "position": righted.position,
        "yaw_deg": righted.orientation.yaw_deg,
        "pitch_deg": righted.orientation.pitch_deg,
        "roll_deg": righted.orientation.roll_deg,
        "leaned_deg": righted.leaned_deg,
        "moved_m": righted.moved_m,
        "parts": parts,
    }))
}
