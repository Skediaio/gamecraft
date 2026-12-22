//! `audio.tool.state` and `audio.actuator.state`: the tools and the actuators of the running
//! world as the listener hears them (`docs/design/sound.md`, *Tools and actuators*; the state
//! is `tool_sound`'s). The window asks them every frame and follows the answers with voices;
//! an agent reads them to know which loops sound at what gain and pitch, without an audio
//! device. Not simulation state: in no world, no state hash and no journal, like
//! `audio.vehicle.state`.

use crate::error::CommandError;
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: tool_state_spec,
        handler: Handler::Query(tool_state),
    },
    Registration {
        spec: actuator_state_spec,
        handler: Handler::Query(actuator_state),
    },
];

const TOOL_STATE_RESULT: &str = "{time_s, listener: {at, facing_deg, seated_in}, tools: [{entity, \
     name, kind, point, distance_m, delay_s, solids, cut_m3s, resistance_mpa, soil, load_m3, \
     loops: [{kind, file, gain, pitch, level_db, pan, bus}], cues: [{id, kind, file, at_s, \
     level_db, pan, bus}], why}], why?}: per tool whose `tool` component has a `sound` block: \
     `kind` (`bucket`, `blade` or `body`), `point` where its edge's middle is, how far the ear \
     is, how long the sound takes to reach it (`delay_s`) and the `solids` in the way (the \
     machine's own parts are not); `cut_m3s` the volume its edge cuts a second, \
     `resistance_mpa` and `soil` what it meets (as they reach the ear), and `load_m3` what it \
     holds now; and its `loops`: the `cut` loop heard on that soil, with its `gain` (the \
     volume a second over the `full_m3s` it is whole at, 0 while it cuts nothing or is not \
     heard), its `pitch` (the soil's resistance to cutting over the one it was recorded at), \
     its `level_db` at the ear, its `pan` (-1 left, 1 right) and its `bus`. `cues` are the \
     one-shots on their way (`dump`, `spill`, `scrape`), when each reaches the ear on the \
     simulation's clock (`at_s`). `why` says why a tool does not sound. Without a listener's \
     position the shares are given and no level, side or count of solids.";

const ACTUATOR_STATE_RESULT: &str = "{time_s, listener: {at, facing_deg, seated_in}, actuators: \
     [{entity, name, point, distance_m, delay_s, solids, flow, strain, stalled, position, \
     target, loops: [{kind, file, gain, pitch, level_db, pan, bus}], cues: [{id, kind, file, \
     at_s, level_db, pan, bus}]}], why?}: per entity with an `actuator_sound` component beside \
     a joint that has an `actuator`: `point` where its joint is, how far the ear is, how long \
     the sound takes to reach it (`delay_s`) and the `solids` in the way (the machine's own \
     parts are not); `flow` how fast it moves over its rated speed and `strain` what it \
     carries of its limit (0 to 1 each, as they fade over `fade_s` and reach the ear), \
     `stalled`, and where it `position` is and goes (`target`); and its `loops`: the `loop` \
     (gain the flow, pitch by it) and the `strain` layer (gain from `from` of the limit to the \
     stall), each with its `level_db` at the ear, its `pan` (-1 left, 1 right) and its `bus`. \
     `cues` are the one-shots on their way (`end_stop`), when each reaches the ear on the \
     simulation's clock (`at_s`). Without a listener's position the shares are given and no \
     level, side or count of solids.";

/// The parameters every sound state shares: where the listener is and what it sits in.
fn listener_params() -> Vec<crate::spec::ParamSpec> {
    vec![
        param(
            "at",
            T::Point3,
            "Where the listener is: a character's eye, or anywhere else. Left out: the \
             host's ear while it is set (sim.listen); nowhere otherwise, and then the \
             loops' shares are given without a level, a side or a count of solids.",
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
            "The vehicle the listener sits in: its own bodies are not in the way of the \
             sound. Left out: the listener is outside every vehicle.",
        ),
    ]
}

fn tool_state_spec() -> CommandSpec {
    spec(
        "audio.tool.state",
        "Tool Sound State",
        "Which loops of the tools' `sound` blocks sound for the listener, at what gain and \
         pitch: each tool's `cut` loop for the soil its edge meets, by the volume it cuts a \
         second (whole at the loop's `full_m3s`) and pitched by the soil's resistance to \
         cutting, and the one-shots on their way (a `dump` and a `spill` by the volume that \
         leaves, a `scrape` as an empty tool comes to ground it does not cut); each at its \
         level at the ear by the rule of every sound (the distance, the air, the solids in \
         the way, the machine's own parts aside), and from its side. What is heard left the \
         tool `distance / 343` seconds ago. Nothing of it is in the world or in any state \
         hash. The window plays the loops and the cues; without a sound device this tells \
         what it would play.",
        {
            let mut params = vec![param(
                "entity",
                T::Entity,
                "The tool: its id or name. Left out: every tool of the running world whose \
                 `tool` component has a `sound` block.",
            )];
            params.extend(listener_params());
            params
        },
        TOOL_STATE_RESULT,
        json!({"at": [0, 1.65, 0]}),
    )
    .query()
}

fn actuator_state_spec() -> CommandSpec {
    spec(
        "audio.actuator.state",
        "Actuator Sound State",
        "Which loops of the actuators' `sound` blocks sound for the listener, at what gain \
         and pitch: each actuator's `loop` by how fast it moves over its rated speed (whole, \
         and pitched by it; whole while it is stalled), its `strain` layer by what it \
         carries of its limit from `from` to the stall, and the `end_stop` one-shots on \
         their way; each at its level at the ear by the rule of every sound (the distance, \
         the air, the solids in the way, the machine's own parts aside), and from its side. \
         What is heard left the actuator `distance / 343` seconds ago. Nothing of it is in \
         the world or in any state hash. The window plays the loops and the cues; without a \
         sound device this tells what it would play.",
        {
            let mut params = vec![param(
                "entity",
                T::Entity,
                "The actuator: the id or name of an entity whose joint has an `actuator` and \
                 an `actuator_sound` component. Left out: every one of the running world.",
            )];
            params.extend(listener_params());
            params
        },
        ACTUATOR_STATE_RESULT,
        json!({"at": [0, 1.65, 0]}),
    )
    .query()
}

/// The listener the parameters give, and the entity named by `entity` if any.
fn listener_of(
    session: &Session,
    p: &Params<'_>,
) -> Result<(crate::engine_sound::VehicleListener, Option<EntityId>), CommandError> {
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
    let only = named(p, "entity")?;
    let seated_in = named(p, "seated_in")?;
    Ok((
        crate::engine_sound::VehicleListener {
            at,
            facing_deg,
            seated_in,
        },
        only,
    ))
}

fn tool_state(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let (listener, only) = listener_of(session, &p)?;
    Ok(session.tool_sound(listener, only))
}

fn actuator_state(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let (listener, only) = listener_of(session, &p)?;
    Ok(session.actuator_sound(listener, only))
}
