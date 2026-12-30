//! The server's check of a seat's command against the command's right
//! (`docs/design/networking.md`, *Game masters and rights*; the rights themselves are the
//! engine's, `gamecraft_engine::rights`, published by `engine.commands`).
//!
//! A refusal is a sentence that names the command, the seat and the way out. A command the
//! engine does not know passes: the session refuses it with its own sentence.

use gamecraft_engine::{Acts, Right, Session, own_target};
use gamecraft_world::EntityId;
use serde_json::Value;

use crate::control::Role;

/// The commands a seat sends to the network session itself rather than to the world:
/// [`crate::NetServer::run_requests`] answers them.
pub const SESSION_COMMANDS: &[&str] = &["net.view"];

/// Whether the seat `seat`, of role `role`, that plays `owned`, may send `method` with
/// `params` to the server's `session`; the error is the refusal's sentence.
pub fn check(
    seat: u32,
    role: Role,
    owned: &[EntityId],
    method: &str,
    params: &Value,
    session: &Session,
) -> Result<(), String> {
    let Some(spec) = session.spec(method) else {
        return Ok(());
    };
    let refused = |why: String| Err(format!("{method}: refused for seat {seat}: {why}"));
    match (spec.right(), role) {
        (Right::Anyone, _) | (Right::GameMaster | Right::Own, Role::GameMaster) => Ok(()),
        (Right::Host, _) => refused(
            "it starts, stops, steps, saves or loads the simulation every seat shares, which \
             only the host may do (right `host`); ask the host"
                .to_string(),
        ),
        (Right::Local, _) => refused(
            "it is the player's own (right `local`) and stays on the client: run it on your \
             own client, not on the server"
                .to_string(),
        ),
        (Right::GameMaster, _) => refused(format!(
            "it changes or directs the world, which a game master does (right `game_master`), \
             and this seat is a {}; ask the host for `net.role` with role `game_master`",
            role.name()
        )),
        (Right::Own, Role::Spectator) => refused(
            "a spectator plays no character (right `own`); join as a player to act for one"
                .to_string(),
        ),
        (Right::Own, Role::Player) => own(seat, owned, method, params, session),
    }
}

/// A player's command for a character: the one it names must be one the seat plays, the
/// vehicle one of them sits in, or the body one of them holds.
fn own(
    seat: u32,
    owned: &[EntityId],
    method: &str,
    params: &Value,
    session: &Session,
) -> Result<(), String> {
    let Some((param, acts)) = own_target(method) else {
        return Ok(());
    };
    let mine = || {
        let names: Vec<String> = owned.iter().map(|id| id.0.to_string()).collect();
        if names.is_empty() {
            "none".to_string()
        } else {
            names.join(", ")
        }
    };
    let world = session.current_world();
    let named = match params.get(param) {
        Some(Value::Number(n)) => n.as_u64().map(EntityId),
        Some(Value::String(reference)) => world.find(reference).ok(),
        _ => None,
    };
    let Some(named) = named else {
        return Err(format!(
            "{method}: refused for seat {seat}: `{param}` names no entity of the world; a \
             player acts for the characters it plays ({})",
            mine()
        ));
    };
    let allowed = match acts {
        Acts::Vehicle => session.live().is_some_and(|sim| {
            owned
                .iter()
                .any(|id| sim.seated(*id).is_some_and(|s| s.vehicle == named))
        }),
        Acts::Held => session.live().is_some_and(|sim| {
            sim.holder_of(named)
                .is_some_and(|holder| owned.contains(&holder))
        }),
        Acts::Dragged => session.live().is_some_and(|sim| {
            sim.dragging_of(named)
                .is_some_and(|holder| owned.contains(&holder))
        }),
        Acts::Character => owned.contains(&named),
    };
    match (allowed, acts) {
        (true, _) => Ok(()),
        (false, Acts::Vehicle) => Err(format!(
            "{method}: refused for seat {seat}: no character this seat plays ({}) sits in \
             vehicle {}; a player aims the mount of the vehicle it sits in",
            mine(),
            named.0
        )),
        (false, Acts::Held) => Err(format!(
            "{method}: refused for seat {seat}: entity {} is not in the hands of a character \
             this seat plays ({}); a player puts down or throws what its own characters hold",
            named.0,
            mine()
        )),
        (false, Acts::Dragged) => Err(format!(
            "{method}: refused for seat {seat}: entity {} is not a body a character this seat \
             plays drags ({}); a player lets go of what its own characters drag",
            named.0,
            mine()
        )),
        (false, Acts::Character) => Err(format!(
            "{method}: refused for seat {seat}: entity {} is not a character this seat plays \
             ({}); a player acts for its own characters, a game master for any",
            named.0,
            mine()
        )),
    }
}

/// The view points of `net.view {points: [[x, y, z], ...]}`, metres: at most
/// [`crate::MAX_VIEW_POINTS`], each three finite numbers. An empty list takes them away.
pub(crate) fn view_points(method: &str, params: &Value) -> Result<Vec<[f64; 3]>, String> {
    let bad = |why: String| Err(format!("{method}: `points` {why}"));
    let Some(object) = params.as_object() else {
        return Err(format!(
            "{method}: the parameters are not an object; give {{\"points\": [[x, y, z], ...]}}"
        ));
    };
    if let Some(key) = object.keys().find(|key| key.as_str() != "points") {
        let key: String = key.chars().take(40).collect();
        return Err(format!(
            "{method}: unknown parameter `{key}`; it takes `points` only"
        ));
    }
    let Some(Value::Array(points)) = object.get("points") else {
        return bad("is missing or not a list; give [[x, y, z], ...] in metres".to_string());
    };
    if points.len() > crate::MAX_VIEW_POINTS {
        return bad(format!(
            "has {} points; a seat has at most {}",
            points.len(),
            crate::MAX_VIEW_POINTS
        ));
    }
    let mut out = Vec::with_capacity(points.len());
    for (index, point) in points.iter().enumerate() {
        let xyz = point.as_array().map(|xyz| {
            xyz.iter()
                .filter_map(Value::as_f64)
                .filter(|v| v.is_finite())
                .collect::<Vec<f64>>()
        });
        match xyz.as_deref() {
            Some(&[x, y, z]) if point.as_array().is_some_and(|a| a.len() == 3) => {
                out.push([x, y, z]);
            }
            _ => {
                return bad(format!(
                    "[{index}] is not three finite numbers [x, y, z] in metres"
                ));
            }
        }
    }
    Ok(out)
}
