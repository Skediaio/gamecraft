//! `audio.vehicle.state`: the engines and the tyres of the vehicles as the listener hears
//! them (`docs/design/sound.md`, *Engines*; the state is `engine_sound`'s). The window asks
//! it every frame and follows the answer with voices; an agent reads it to know which loops
//! sound at what gain and pitch, without an audio device. Not simulation state: in no world,
//! no state hash and no journal, like `audio.ambience.state`.

use crate::error::CommandError;
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: state_spec,
    handler: Handler::Query(state),
}];

const STATE_RESULT: &str = "{time_s, listener: {at, facing_deg, seated_in}, vehicles: [{entity, \
     name, point, distance_m, delay_s, inside, cabin, running, rpm, load, gear, shifting, \
     speed_mps, loops: [{kind, file, gain, pitch, level_db, lowpass_hz, pan, bus}], cues: [{id, \
     kind, file, at_s, level_db, lowpass_hz, pan, bus}], why}], why?}: per vehicle whose \
     `vehicle` component has a `sound` block: `point` where its engine sounds from (the \
     engine's `position` at the entity's pose), how far the ear is and how long the sound \
     takes to reach it (`delay_s`); `inside` when the listener sits in it, and then the \
     `cabin` filter applied ({lowpass_hz, volume_db}); `running` whether its engine sounds \
     now; `rpm` and `load` as they reach the ear (the load as it fades, 0 off load to 1 on \
     load), the `gear` and the shift under way (`shifting`); and its `loops`: the two engine \
     loops nearest the speed, on load and off load, each with its `gain` (0 to 1: the \
     crossfades' shares multiplied, 0 while it is not heard), its `pitch` (the speed over the \
     one it was recorded at), its `level_db` at the ear, the `lowpass_hz` of the cabin when \
     inside, its `pan` (-1 left, 1 right) and its `bus`; and the tyre loops by the ground \
     under the wheels and the speed. `cues` are the one-shots on their way (a starter, a \
     shutdown, a gear change), when each reaches the ear on the simulation's clock (`at_s`). \
     `why` says why a vehicle's engine does not sound. Without a listener's position the \
     shares are given and no level, side or filter is.";

fn state_spec() -> CommandSpec {
    spec(
        "audio.vehicle.state",
        "Vehicle Sound State",
        "Which loops of the vehicles' `sound` blocks sound for the listener, at what gain and \
         pitch: each engine by its speed (the two loops nearest its rpm, crossfaded with equal \
         power, each pitched by the rpm over the one it was recorded at) and by its load (the \
         throttle while the engine gives a torque: the on-load and off-load loops crossfaded \
         over the engine's `fade_s`), its tyres by the ground under the wheels and its speed, \
         and the one-shots (a starter, a shutdown, a gear change) on their way; each at its \
         level at the ear by the rule of every sound (the distance, the air, the solids in the \
         way), from its side, and through the cabin's low-pass while the listener sits in the \
         vehicle. What is heard left the vehicle `distance / 343` seconds ago. A vehicle \
         without a `drivetrain` block has no engine speed to sound by, and `why` says so. \
         Nothing of it is in the world or in any state hash. The window plays the loops and \
         the cues; without a sound device this tells what it would play.",
        vec![
            param(
                "entity",
                T::Entity,
                "The vehicle: its id or name. Left out: every vehicle of the running world \
                 whose `vehicle` component has a `sound` block.",
            ),
            param(
                "at",
                T::Point3,
                "Where the listener is: a character's eye, or anywhere else. Left out: the \
                 host's ear while it is set (sim.listen); nowhere otherwise, and then the \
                 loops' shares are given without a level, a side or a filter.",
            ),
            param(
                "facing_deg",
                T::Number,
                "Where the listener looks, degrees counter-clockwise from north, as a \
                 character's rotation_y_deg: a loop's `pan` is against it. Left out: 0.",
            )
            .unit("deg"),
            param(
                "seated_in",
                T::Entity,
                "The vehicle the listener sits in: its engine and tyres then sound through \
                 its cabin's filter, at no distance. Left out: the listener is outside every \
                 vehicle.",
            ),
        ],
        STATE_RESULT,
        json!({"at": [0, 1.65, 0]}),
    )
    .query()
}

fn state(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let at = match p.point3("at")? {
        Some(at) => Some(at),
        None => session.live().and_then(|sim| sim.ear()),
    };
    let facing_deg = p.f64("facing_deg")?.unwrap_or(0.0);
    if !facing_deg.is_finite() {
        return Err(crate::error::bad(format!(
            "`facing_deg` is {facing_deg}; it must be a number of degrees, or left out"
        )));
    }
    let world = session.current_world();
    let named = |p: &Params<'_>, name: &str| -> Result<Option<EntityId>, CommandError> {
        match p.value(name) {
            None | Some(Value::Null) => Ok(None),
            Some(_) => p.entity_named(name, world),
        }
    };
    let only = named(&p, "entity")?;
    let seated_in = named(&p, "seated_in")?;
    Ok(session.vehicle_sound(
        crate::engine_sound::VehicleListener {
            at,
            facing_deg,
            seated_in,
        },
        only,
    ))
}
