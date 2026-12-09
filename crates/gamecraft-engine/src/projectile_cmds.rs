//! `projectile.place`: a round in flight put elsewhere, with another velocity. What a network
//! server's lag compensation does (`docs/design/networking.md`, *Lag compensation*): a round a
//! player fired at what its screen showed, a moment in the past, is carried into the present
//! frame of the character it hit there, so the simulation's own hit test decides where it hits.
//! Journaled, so a server's run replays.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use serde_json::{Value, json};

pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: place_spec,
    handler: Handler::Play(place),
}];

/// The fastest a placed round may fly, metres per second: the fastest launcher's muzzle.
pub const MAX_PLACED_SPEED_MPS: f64 = 3000.0;

fn place_spec() -> CommandSpec {
    spec(
        "projectile.place",
        "Place Round",
        "Puts a round in flight (`id`, as sim.state lists `projectiles`) at `position` with \
         `velocity`, between two ticks; from the next step it flies from there as it would \
         have, with its age, its card and its shooter unchanged. What a network server's lag \
         compensation does (design/networking.md): a shot aimed at what a player's screen showed \
         is carried into the present frame of the character it met there. Refused for a round \
         that is not in flight, a position that is not finite, and a velocity that is not \
         finite or faster than 3000 m/s.",
        vec![
            param("id", T::Integer, "The round, as sim.state lists it.").required(),
            param("position", T::Point3, "Where it is now, world metres.")
                .unit("m")
                .required(),
            param(
                "velocity",
                T::Point3,
                "Its velocity now, metres per second, at most 3000.",
            )
            .unit("m/s")
            .required(),
        ],
        "{id, position, velocity}",
        json!({"id": 1, "position": [10.0, 1.5, 4.0], "velocity": [0.0, 0.0, 800.0]}),
    )
    .play()
}

fn place(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.u64("id")?.ok_or_else(|| bad("missing `id`"))?;
    let position = p
        .point3("position")?
        .ok_or_else(|| bad("missing `position`"))?;
    let velocity = p
        .point3("velocity")?
        .ok_or_else(|| bad("missing `velocity`"))?;
    if !position.iter().all(|v| v.is_finite()) {
        return Err(bad("`position` must be three finite numbers of metres"));
    }
    let speed2: f64 = velocity.iter().map(|v| v * v).sum();
    if !speed2.is_finite() || speed2 > MAX_PLACED_SPEED_MPS * MAX_PLACED_SPEED_MPS {
        return Err(bad(format!(
            "`velocity` must be finite and at most {MAX_PLACED_SPEED_MPS} m/s"
        )));
    }
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    sim.place_projectile(id, position, velocity)
        .map_err(failed)?;
    Ok(json!({"id": id, "position": position, "velocity": velocity}))
}
