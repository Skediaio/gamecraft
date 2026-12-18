//! `query.plan`: what an order would give each character it names, without giving it
//! (`docs/design/game-master-ui.md`, §3 *The preview: where they will go*). The parameters
//! and the refusals are `gm.order`'s ([`crate::gm_cmds::asked`]), the places are the ones the
//! command would send each character to ([`crate::gm_cmds::planned`]: its slot of the
//! formation, its own route), and the ways are the engine's own plans over the navigation
//! mesh ([`crate::walk::plan_route`]), the same the simulation would walk were the order
//! given. A query: the world, the journal and the state hash are untouched. An agent asks it
//! before it commits a squad, as it asks `gm.sight` before it places a sniper; the window's
//! game master asks it for the preview before the click.

use crate::error::CommandError;
use crate::gm_cmds::{asked, planned, stretches_json};
use crate::params::Params;
use crate::play_cmds::posture_of;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::Stretch;
use gamecraft_world::{BehaviourMode, EntityId, WalkStyle};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: plan_spec,
    handler: Handler::Query(plan),
}];

/// Most characters one `query.plan` plans a way for; the rest get their places without their
/// ways (`ways_omitted` says how many). A way is a search of the mesh, and a squad is seldom
/// larger.
const MAX_PLAN_WAYS: usize = 32;
/// The spacing of a formation when none is given, metres, as `gm.order` takes it.
const DEFAULT_SPACING_M: f64 = 3.0;

fn plan_spec() -> CommandSpec {
    spec(
        "query.plan",
        "Order Plan",
        &format!(
            "What `gm.order` would give each character it names, without giving it: the \
             parameters and the refusals are that command's (entity, order, route, point, \
             formation, spacing_m, facing_deg, queue and path; stance changes nothing a place \
             can show, so it is not read). `places` has one entry per character, in the order \
             given: `at`, the point of its route it heads for first (its slot of the \
             formation around the point; for a move, the point; for a hold, where it stands; \
             for a guard, its post while playing; for an order that waits, `queue: true`, the \
             place and the way are those of the order as it waits behind the others, its way \
             an estimate from where the character stands now); `route`, the route of that \
             order, the formation applied; `mode` and `path` as they would be; `walk`, what \
             `gm.order` answers for it over the navigation mesh (`{{ok, stretches, corners, \
             links, length_m}}`, `{{ok: false, reason}}` when a stretch has no way, \
             `{{straight: true, reason}}` without ground), or null when it would not walk the \
             mesh; `way`, the corners of the way from where it stands to `at` over the mesh \
             (what a preview draws), empty when there is none; and `eta_s`, how long it needs \
             to `at` at its walking speed as its stance leaves it (straight when it walks \
             straight; null when there is no way or no speed to speak of). \
             `heading_deg` is the formation's heading, null without a formation. Ways are \
             planned for the first {MAX_PLAN_WAYS} characters that would walk the mesh; the \
             rest get their places without their ways (`ways_omitted`). The ways are the \
             engine's own plans, the same the simulation walks once the order is given, from \
             where the characters stand now. Changes nothing: not the world, not the journal, \
             not the state hash. While editing it plans over the document's mesh. An agent \
             asks it before it commits a squad, as it asks gm.sight before it places a sniper.",
        ),
        vec![
            param(
                "entity",
                T::Any,
                "Who: a character's id or name, `tag:<tag>` for every character with that tag, \
                 or a list of these (at most 256).",
            )
            .required(),
            param("order", T::String, "What to do.")
                .required()
                .allowed(&["patrol", "guard", "hold", "move"]),
            param(
                "path",
                T::String,
                "How they would walk: `straight` or `nav`, as `gm.order` takes it. Left out, \
                 each character keeps how its behaviour walks.",
            )
            .allowed(&["straight", "nav"]),
            param(
                "route",
                T::Array,
                "patrol: the points [[x, z], ...] to walk, 1 to 256; left out, the route it has.",
            )
            .unit("m"),
            param("point", T::Point2, "move: where to go, [x, z].").unit("m"),
            param(
                "formation",
                T::String,
                "With move or patrol, for several characters: each goes to its own place of the \
                 formation around the point (or around every point of the route), as gm.order \
                 sends them.",
            )
            .allowed(&["line", "wedge", "column"]),
            param(
                "spacing_m",
                T::Number,
                "The formation's spacing between neighbours, above 0 and at most 100.",
            )
            .unit("m")
            .default(json!(DEFAULT_SPACING_M)),
            param(
                "facing_deg",
                T::Number,
                "The formation's heading, counter-clockwise from north (0 faces north, 90 \
                 west); left out, the direction the squad is sent in.",
            )
            .unit("deg"),
            param(
                "queue",
                T::Boolean,
                "true: the order would wait behind the ones the character has, and the \
                 refusals of a queue are made (a queued order behind one without an end, a \
                 full queue).",
            )
            .default(json!(false)),
        ],
        "{order, queue, heading_deg, places: [{id, name, mode, at: [x, z], route: [[x, z], \
         ...], path, walk: {ok, stretches, corners, links, length_m} | {ok: false, reason} | \
         {straight: true, reason} | null, way: [[x, z], ...], eta_s}], ways_omitted}",
        json!({"entity": "Scout", "order": "move", "point": [10, -20], "path": "nav"}),
    )
    .query()
}

/// The distance along the corners of the first stretch from where the character stands: its
/// way to the point of the route it heads for (so to `at`).
fn approach_m(from: [f64; 3], stretch: Option<&Stretch>) -> Option<f64> {
    let stretch = stretch?;
    if stretch.blocked.is_some() || stretch.corners.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let mut previous = [from[0], from[2]];
    for &[x, z] in &stretch.corners {
        let (dx, dz) = (x - previous[0], z - previous[1]);
        total += (dx * dx + dz * dz).sqrt();
        previous = [x, z];
    }
    total.is_finite().then_some(total)
}

/// The time a character needs for `metres` at its walking speed as its stance leaves it
/// (whole while editing); null without a speed to speak of.
fn eta_s(session: &Session, id: EntityId, metres: Option<f64>) -> Option<f64> {
    let metres = metres.filter(|m| m.is_finite() && *m >= 0.0)?;
    let character = session.current_world().entity(id)?.character()?;
    let speed = character.walk_speed_mps * posture_of(session, id).speed_share();
    if !(speed.is_finite() && speed > 0.0) {
        return None;
    }
    let seconds = metres / speed;
    seconds.is_finite().then(|| (seconds * 10.0).round() / 10.0)
}

/// A number rounded to centimetres, as `gm.order`'s answers print their own.
fn round2(v: f64) -> f64 {
    if v.is_finite() {
        let r = (v * 100.0).round() / 100.0;
        if r == 0.0 { 0.0 } else { r }
    } else {
        0.0
    }
}

/// Ground points as the answer prints them: `[[x, z], ...]`, rounded to centimetres.
fn points(rounded: &[[f64; 2]]) -> Value {
    Value::Array(
        rounded
            .iter()
            .map(|&[x, z]| json!([round2(x), round2(z)]))
            .collect(),
    )
}

fn plan(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let asked = asked(world, &p)?;
    let plans = planned(world, &asked)?;
    let heading_deg = asked.heading_deg(world);
    // The route point each character heads for first, as `gm.order` would have its way
    // planned: the one its brain names while playing (kept unless beyond the route), else
    // the first.
    let waypoint_of = |id: EntityId| {
        session
            .live()
            .and_then(|sim| sim.brain(id))
            .map_or(0, |b| b.waypoint)
    };
    // The ways over the mesh, for the first MAX_PLAN_WAYS characters that would walk it: the
    // engine's own plans, the same the simulation walks once the order is given.
    let walks_mesh = |plan: &crate::gm_cmds::Planned| {
        let mode = match plan.queue.last() {
            Some(last) if asked.queue => last.mode,
            _ => plan.mode,
        };
        plan.path == WalkStyle::Nav && mode == BehaviourMode::Patrol
    };
    let walking: Vec<usize> = plans
        .iter()
        .enumerate()
        .filter(|(_, plan)| walks_mesh(plan))
        .map(|(i, _)| i)
        .take(MAX_PLAN_WAYS)
        .collect();
    let ways: Vec<Option<Vec<Stretch>>> = if walking.is_empty() {
        Vec::new()
    } else {
        session.with_nav(|src| {
            walking
                .iter()
                .map(|&i| {
                    let plan = plans.get(i)?;
                    let entity = src.world.entity(plan.id)?;
                    let route = match plan.queue.last() {
                        Some(last) if asked.queue => last.route.clone(),
                        _ => plan.route.clone(),
                    };
                    crate::walk::plan_route(
                        src,
                        plan.id,
                        entity,
                        &route,
                        waypoint_of(plan.id),
                        src.heights,
                        false,
                    )
                })
                .collect()
        })
    };
    let ways_omitted = plans
        .iter()
        .filter(|plan| walks_mesh(plan))
        .count()
        .saturating_sub(ways.len());
    let mut places = Vec::with_capacity(plans.len());
    for (i, plan) in plans.iter().enumerate() {
        let Some(entity) = world.entity(plan.id) else {
            continue;
        };
        let position = entity.position;
        // The order asked about: the one the character would follow, or the last of its
        // queue when the order waits behind the others (then its way is an estimate from
        // where it stands now: where it will be, the one before decides).
        let (mode, route) = match plan.queue.last() {
            Some(last) if asked.queue => (last.mode, last.route.as_slice()),
            _ => (plan.mode, plan.route.as_slice()),
        };
        let (at, walk, way, metres) = match mode {
            BehaviourMode::Patrol if !route.is_empty() => {
                let first = waypoint_of(plan.id).min(route.len() - 1);
                let Some(&at) = route.get(first) else {
                    continue;
                };
                // Over the mesh, the first stretch of the planned way; straight, as the crow
                // flies.
                let straight = || {
                    let (dx, dz) = (at[0] - position[0], at[1] - position[2]);
                    (dx * dx + dz * dz).sqrt()
                };
                let stretch = ways.get(i).and_then(Option::as_ref).and_then(|s| s.first());
                match ways.get(i) {
                    Some(Some(stretches)) => {
                        let way: Vec<[f64; 2]> =
                            stretch.map(|s| s.corners.clone()).unwrap_or_default();
                        (
                            at,
                            stretches_json(stretches),
                            points(&way),
                            approach_m(position, stretch),
                        )
                    }
                    Some(None) => {
                        // Nothing to plan over: it would walk in a straight line, as
                        // `gm.order` would answer.
                        let walk = match crate::gm_cmds::no_walk_reason(session, entity) {
                            Some(reason) => json!({"straight": true, "reason": reason}),
                            None => json!({
                                "ok": false,
                                "reason": "no way was planned for it; gm.overview says more",
                            }),
                        };
                        (at, walk, Value::Array(Vec::new()), Some(straight()))
                    }
                    None => (at, Value::Null, Value::Array(Vec::new()), Some(straight())),
                }
            }
            BehaviourMode::Patrol => continue,
            BehaviourMode::Idle => (
                [position[0], position[2]],
                Value::Null,
                Value::Array(Vec::new()),
                Some(0.0),
            ),
            BehaviourMode::Guard => {
                // Back to its post: where it stood when its behaviour started, while playing;
                // a straight estimate, the simulation steers it over the mesh.
                let post = session
                    .live()
                    .and_then(|sim| sim.brain(plan.id))
                    .map(|b| b.post)
                    .unwrap_or(position);
                let (dx, dz) = (post[0] - position[0], post[2] - position[2]);
                (
                    [post[0], post[2]],
                    Value::Null,
                    Value::Array(Vec::new()),
                    Some((dx * dx + dz * dz).sqrt()),
                )
            }
        };
        let [at_x, at_z] = at;
        places.push(json!({
            "id": plan.id.0,
            "name": plan.name,
            "mode": mode.name(),
            "at": [round2(at_x), round2(at_z)],
            "route": points(route),
            "path": plan.path.name(),
            "walk": walk,
            "way": way,
            "eta_s": eta_s(session, plan.id, metres),
        }));
    }
    Ok(json!({
        "order": asked.what,
        "queue": asked.queue,
        "heading_deg": heading_deg.map(round2),
        "places": places,
        "ways_omitted": ways_omitted,
    }))
}

#[cfg(test)]
mod tests {
    use super::{approach_m, points, round2};
    use gamecraft_sim::Stretch;

    #[test]
    fn the_approach_is_the_first_stretch_from_where_the_character_stands() {
        let stretch = Stretch::walking(0, vec![[3.0, 4.0], [3.0, 10.0]]);
        assert_eq!(approach_m([0.0, 0.0, 0.0], Some(&stretch)), Some(11.0));
        // Blocked, or without corners: no way to time.
        let blocked = Stretch::blocked_stretch(0, "a wall");
        assert_eq!(approach_m([0.0, 0.0, 0.0], Some(&blocked)), None);
        assert_eq!(
            approach_m([0.0, 0.0, 0.0], Some(&Stretch::walking(0, vec![]))),
            None
        );
        assert_eq!(approach_m([0.0, 0.0, 0.0], None), None);
        assert_eq!(
            points(&[[1.0 / 3.0, -40.004]]),
            serde_json::json!([[0.33, -40.0]])
        );
        assert_eq!(round2(f64::NAN), 0.0);
        assert_eq!(round2(-0.001), 0.0);
    }
}
