//! Ring mounts (`docs/design/physics.md`, *A ring mount*): `vehicle.aim`, the play command
//! an agent turns a mount with. The mount is data of the seat it belongs to (vehicle.add and
//! vehicle.set take it); the simulation turns it with its gunner's look, at its rates and
//! within its limits, and fires it from the gunner's input (`sim.input` with `fire`), as it
//! does for a player. `vehicle.inspect` and `sim.state` say where each mount stands.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::play_cmds::posture_of;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_sim::aim::{aim_point_at, look_towards};
use gamecraft_sim::{MountAim, MountState, Sim, SimError};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: aim_spec,
    handler: Handler::Play(aim),
}];

/// The notation of a mount as the answers show it while the world plays.
pub(crate) const MOUNT_SHAPE: &str = "{bearing_deg, elevation_deg, target_bearing_deg, \
     target_elevation_deg, magazine: {left, shots, ready_in_s, reloading}, muzzle, yaw_deg, \
     pitch_deg, velocity}";

fn aim_spec() -> CommandSpec {
    spec(
        "vehicle.aim",
        "Aim Ring Mount",
        "Turns the ring mount of a vehicle's seat towards a look, from this tick: the ring \
         and the cradle move there at their rates and within their limits \
         (design/physics.md, *A ring mount*), and the gunner seated there looks that way from \
         now on, so the mount keeps going there while its input says the same. Give the look \
         as `yaw_deg` and `pitch_deg` in the world (as sim.input names them: 0 north, 90 \
         west, pitch up from level), or as `at`: a point or an entity, looked at from the \
         mount's muzzle. query.aim with `from` the gunner gives the look whose shot hits. \
         Refused, naming what is wrong and the nearest valid value, for a look outside the \
         ring's sector or the cradle's limits, a vehicle that is none or has no mount, a seat \
         that is unknown or has no mount, a vehicle with several mounts and no `seat`, and a \
         seat nobody sits in or whose occupant cannot serve it. The mount fires through the \
         gunner's input (`sim.input` with `fire`), not by this command. While playing only; \
         nothing of it is in the document.",
        vec![
            param("vehicle", T::Entity, "The vehicle: its id or name.").required(),
            param(
                "seat",
                T::String,
                "The seat whose mount, by its id. Left out: the vehicle's one mount.",
            ),
            param(
                "yaw_deg",
                T::Number,
                "The look's yaw in the world, degrees counter-clockwise from north (0 north, \
                 90 west). Give it with `pitch_deg`.",
            ),
            param(
                "pitch_deg",
                T::Number,
                "The look's pitch in the world, degrees up from level (-89 to 89). Give it \
                 with `yaw_deg`.",
            ),
            param(
                "at",
                T::Any,
                "A point [x, y, z] in metres, or the id or name of an entity (its aim point), \
                 looked at from the mount's muzzle: in place of `yaw_deg` and `pitch_deg`.",
            ),
        ],
        &format!("{{vehicle, seat, index, look: {{yaw_deg, pitch_deg}}, mount: {MOUNT_SHAPE}}}"),
        json!({"vehicle": "Crate", "seat": "gunner", "yaw_deg": 90, "pitch_deg": 0}),
    )
    .play()
}

/// A mount of a seat as the answers show it while the world plays: where it stands, where it
/// is going, its magazine, and its muzzle and bore in the world (those of the simulation's
/// [`MountAim`] when the caller has it).
pub(crate) fn mount_json(state: &MountState, aim: MountAim) -> Value {
    json!({
        "bearing_deg": state.bearing_deg,
        "elevation_deg": state.elevation_deg,
        "target_bearing_deg": state.target_bearing_deg,
        "target_elevation_deg": state.target_elevation_deg,
        "magazine": {
            "left": state.magazine.left,
            "shots": state.magazine.shots,
            "ready_in_s": state.magazine.ready_in_s,
            "reloading": state.magazine.reloading,
        },
        "muzzle": aim.muzzle,
        "yaw_deg": aim.yaw_deg,
        "pitch_deg": aim.pitch_deg,
        "velocity": aim.velocity,
    })
}

/// The running simulation, or why there is none to aim anything in.
fn live(session: &mut Session) -> Result<&mut Sim, CommandError> {
    session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// Why the simulation refused: a fault of the parameters is `bad`, the rest is said as
/// failed.
pub(crate) fn why(error: SimError) -> CommandError {
    match error {
        SimError::BadInput(text) => bad(text),
        other => failed(other.to_string()),
    }
}

fn aim(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let vehicle = {
        let sim = live(session)?;
        p.required_entity("vehicle", sim.world())?
    };
    let seat = p.str("seat")?.map(str::to_owned);
    let at = p.value("at").cloned();
    // The look: given in the world, or at a point or an entity from the mount's muzzle; left
    // out, the mount keeps going where it was.
    let look = match (p.f64("yaw_deg")?, p.f64("pitch_deg")?, at.as_ref()) {
        (Some(yaw), Some(pitch), None) => Some([yaw, pitch]),
        (None, None, None) => None,
        (None, None, Some(at)) => Some(look_at(session, vehicle, seat.as_deref(), at)?),
        _ => {
            return Err(bad(
                "give `yaw_deg` and `pitch_deg` together, or `at` (a point [x, y, z] or an \
                 entity), or none of them to say which mount",
            ));
        }
    };
    let index = {
        let sim = live(session)?;
        sim.aim_mount(
            vehicle,
            seat.as_deref(),
            look.map(|look| look[0]),
            look.map(|look| look[1]),
        )
        .map_err(why)?;
        sim.mount_of_seat(vehicle, seat.as_deref())
            .map_err(why)?
            .seat
    };
    let sim = live(session)?;
    let state = sim
        .mount(vehicle, index)
        .ok_or_else(|| failed(format!("entity {vehicle} has no mount there any more")))?;
    let aim = sim
        .mount_world(vehicle, index)
        .ok_or_else(|| failed(format!("entity {vehicle} has no mount there any more")))?;
    let seat_id = sim
        .world()
        .entity(vehicle)
        .and_then(|e| e.vehicle())
        .and_then(|v| v.seats.get(index))
        .map_or(String::new(), |seat| seat.id.clone());
    let [yaw_deg, pitch_deg] = look.unwrap_or([aim.yaw_deg, aim.pitch_deg]);
    Ok(json!({
        "vehicle": vehicle.0,
        "seat": seat_id,
        "index": index,
        "look": {"yaw_deg": yaw_deg, "pitch_deg": pitch_deg},
        "mount": mount_json(&state, aim),
    }))
}

/// The look from the mount's muzzle at `at`: a point `[x, y, z]` or an entity's id or name
/// (its aim point, a character's chest where its posture puts it).
fn look_at(
    session: &Session,
    vehicle: EntityId,
    seat: Option<&str>,
    at: &Value,
) -> Result<[f64; 2], CommandError> {
    let sim = session
        .live()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let point = if at.is_array() {
        let mut map = serde_json::Map::new();
        map.insert("at".into(), at.clone());
        Params::new(Some(&map))
            .point3("at")?
            .ok_or_else(|| bad("`at` must be a point [x, y, z] in metres, or an entity"))?
    } else {
        if !(at.is_string() || at.is_u64()) {
            return Err(bad(format!(
                "`at` is {}; it must be a point [x, y, z] in metres, or an entity (its id or \
                 name)",
                kind_of(at)
            )));
        }
        let mut map = serde_json::Map::new();
        map.insert("at".into(), at.clone());
        let p = Params::new(Some(&map));
        let id = p.entity_named("at", sim.world())?;
        let Some(id) = id else {
            return Err(bad(
                "missing `at`: a point [x, y, z] in metres, or an entity",
            ));
        };
        let entity = sim
            .world()
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        // The running world knows a seat: the chest of the one in it is lower while it slumps.
        session.live().map_or_else(
            || aim_point_at(entity, &posture_of(session, id)),
            |sim| sim.aim_point(entity),
        )
    };
    let at = sim.mount_of_seat(vehicle, seat).map_err(why)?;
    let muzzle = sim
        .mount_world(vehicle, at.seat)
        .ok_or_else(|| failed(format!("entity {vehicle} has no mount to look from")))?;
    look_towards(muzzle.muzzle, point).ok_or_else(|| {
        bad(format!(
            "`at` is a point with no direction from the mount's muzzle (straight up, down or \
             the same place): it must be a point apart from [{}, {}, {}]",
            muzzle.muzzle[0], muzzle.muzzle[1], muzzle.muzzle[2]
        ))
    })
}
