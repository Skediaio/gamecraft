//! The parking brake (`docs/design/vehicle-dynamics.md`, *The parking brake*):
//! `vehicle.park`, a play command that puts the parking brake of a vehicle on or lets it go
//! while a simulation runs. The brake comes on by itself when the last driver gets out of a
//! vehicle whose `brakes` block has one (`parking_brake`), and goes when a driver gives
//! throttle or works the handbrake; `vehicle.inspect` and `sim.state` show it.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: park_spec,
    handler: Handler::Play(park),
}];

fn park_spec() -> CommandSpec {
    spec(
        "vehicle.park",
        "Park Vehicle",
        "Puts the parking brake of the vehicle on, or lets it go with `on` false, while a \
         simulation runs (design/vehicle-dynamics.md, *The parking brake*). It comes on by \
         itself when the last driver gets out of a vehicle whose `brakes` block gives it one, \
         and goes when a driver gives throttle or works the handbrake; this sets it as a game \
         master, a script, an agent wants, or a player seated in it. On, from the next tick the vehicle's brakes are \
         at full and it is held where it stands: on a slope, under the swing of an arm over \
         it, under a push a tyre holds, until it is let go. Nothing that moves may touch it, \
         or the touch may push it, and a wheel on a body that moves carries it along. Let go, \
         the vehicle steps as its input asks: a car in neutral on a slope rolls. Nothing of \
         it is in the document; it is in the state hash. Refused, naming the block, for a \
         vehicle whose `brakes` block says `parking_brake` false or that has none, and for an \
         entity that is no vehicle.",
        vec![
            param("entity", T::Entity, "The vehicle: its id or name.").required(),
            param(
                "on",
                T::Boolean,
                "True puts the parking brake on (left out: true); false lets it go.",
            ),
        ],
        "{entity, parking_brake}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn park(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id: EntityId = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let on = p.bool("on")?.unwrap_or(true);
    sim.set_parking_brake(id, on)
        .map_err(|why| failed(why.to_string()))?;
    let parking_brake = sim.parking_brake(id).map_err(failed)?;
    Ok(json!({"entity": id.0, "parking_brake": parking_brake}))
}
