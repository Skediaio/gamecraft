//! Queries over roads that flatten the ground: `query.road_junctions`, `query.road_walls` and
//! `query.road_profile`.
//!
//! All three derive what they show from the current world and its ground, as the ground itself
//! is derived: nothing is stored (`docs/decisions.md`, 2026-12-07). A junction patch is found
//! from the roads ([`gamecraft_world::World::road_junctions`]), its level read from the ground
//! inside it; the walls are the prisms between the two grounds a road's `wall` holds apart
//! ([`gamecraft_world::World::retaining_walls`]); a profile is computed again as the ground
//! was built ([`gamecraft_world::World::road_profile`]) with the natural ground under every
//! station, and what the road cuts and fills.

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: junctions_spec,
        handler: Handler::Query(junctions),
    },
    Registration {
        spec: walls_spec,
        handler: Handler::Query(walls),
    },
    Registration {
        spec: profile_spec,
        handler: Handler::Query(profile),
    },
];

/// Most walls one answer shows; `count` says how many there are.
const WALLS_SHOWN_MAX: usize = 2000;

fn junctions_spec() -> CommandSpec {
    spec(
        "query.road_junctions",
        "Road Junctions",
        "Where three or more roads that flatten the ground (`road.add` with `flatten`) meet: \
         one junction patch each, found from the roads and never stored. A patch is the disc \
         of `radius_m` metres round `centre`, levelled to one height `level_m` (the mean of its \
         roads' profiles at the centre) and blended from there into the ground the roads made \
         over `shoulder_m` metres; it is drawn with the look of `top`, the road that draws on \
         top among them, `offset_m` above the ground. Ends within 2 m of one another are one \
         meeting place, and a road whose centre line passes within 2 m of it meets there too. \
         An empty list without such roads. In a fixed order: by centre, then radius, then roads.",
        vec![],
        "{junctions: [{centre: [x, z], radius_m, level_m, roads: [ids], top: id, offset_m, \
         shoulder_m, max_cut_m}]}",
        json!({}),
    )
    .query()
}

fn junctions(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let ground = session.current_ground();
    let field = ground.as_ref().map(|g| g.field.as_ref());
    let list: Vec<Value> = world
        .road_junctions()
        .iter()
        .map(|j| {
            let level = field.and_then(|f| f.height_at(j.centre[0], j.centre[1]));
            json!({
                "centre": j.centre,
                "radius_m": j.radius,
                "roads": j.roads.iter().map(|id| id.0).collect::<Vec<_>>(),
                "top": j.top.0,
                "level_m": level,
                "offset_m": j.offset,
                "shoulder_m": j.shoulder,
                "max_cut_m": j.max_cut_m,
            })
        })
        .collect();
    Ok(json!({ "junctions": list }))
}

fn walls_spec() -> CommandSpec {
    spec(
        "query.road_walls",
        "Road Retaining Walls",
        "The retaining walls of the roads that flatten the ground with a `wall` \
         (`road.add`, `flatten.wall`): where the ground beside the road stands more than its \
         `above_m` above or below the bed, the ground is held at its natural height up to the \
         edge and the step is a wall. One entry per triangle of a terrain cell between the two \
         grounds: `plan` its three corners on the ground plane (`[x, z]` each, counter-clockwise \
         seen from above), `bottom_m` and `top_m` the lower and the higher ground at its \
         corners, `road_high` whether the road is the higher one (a fill; else a cut). Derived \
         from the ground, never stored, solid in the simulation and drawn in the wall's colour \
         or material. `id` asks for one road. At most 2000 are shown; `count` says how many \
         there are.",
        vec![param(
            "id",
            T::Entity,
            "The road: its id as a number, or its name as a string (any case). Left out: every \
             road with a wall.",
        )],
        "{count, walls: [{road, plan: [[x, z], [x, z], [x, z]], bottom_m, top_m, road_high}]}",
        json!({}),
    )
    .query()
}

fn walls(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let only = p.entity("id", world)?;
    let Some(ground) = session.current_ground() else {
        return Ok(json!({ "count": 0, "walls": [] }));
    };
    let all: Vec<gamecraft_world::RetainingWall> = world
        .retaining_walls(&ground)
        .map_err(|e| bad(e.to_string()))?
        .into_iter()
        .filter(|w| only.is_none_or(|id| w.road == id))
        .collect();
    let count = all.len();
    let walls: Vec<Value> = all
        .iter()
        .take(WALLS_SHOWN_MAX)
        .map(|w| {
            json!({
                "road": w.road.0,
                "plan": w.plan,
                "bottom_m": w.bottom(),
                "top_m": w.top(),
                "road_high": w.road_is_high(),
            })
        })
        .collect();
    Ok(json!({ "count": count, "walls": walls }))
}

fn profile_spec() -> CommandSpec {
    spec(
        "query.road_profile",
        "Road Profile",
        "The profile of a road that flattens the ground (`road.add` with `flatten`): at every \
         station (every 4 m from the start, and the end) where it is, the height the road \
         levels the ground to (`height_m`) and the terrain's own height there (`ground_m`); \
         how the profile is chosen (`profile`: `follow` or `balanced`) and, of a balanced one, \
         its `max_grade` percent and `balance_window_m` (the defaults when left out). The \
         greatest rise between two stations is `max_grade_seen_pct`, and `cut_m3` and `fill_m3` \
         are what the road takes away and brings in over its width within its footprint, the \
         trapezoids between the profile and the ground from station to station. Derived, never \
         stored.",
        vec![
            param(
                "id",
                T::Entity,
                "The road: its id as a number, or its name as a string (any case).",
            )
            .required(),
        ],
        "{id, profile, max_grade, balance_window_m, max_grade_seen_pct, cut_m3, fill_m3, \
         stations: [{s_m, x, z, height_m, ground_m}]}",
        json!({"id": "Lane"}),
    )
    .query()
}

fn profile(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let id: EntityId = p.required_entity("id", world)?;
    let Some(road) = world.entity(id).and_then(|e| e.road()) else {
        return Err(bad(format!(
            "`id`: entity {id} is not a road; query.road_profile asks for a road with \
             `flatten` (road.add, road.set)"
        )));
    };
    if road.flatten.is_none() {
        return Err(bad(format!(
            "`id`: the road {id} has no `flatten`, so it follows the terrain and has no \
             profile of its own; give it `flatten` (road.set)"
        )));
    }
    let Some(ground) = session.current_ground() else {
        return Err(bad(format!(
            "the road {id} has no profile: the world has no ground (no terrain)"
        )));
    };
    let Some(read) = world
        .road_profile(id, &ground)
        .map_err(|e| bad(e.to_string()))?
    else {
        return Err(bad(format!(
            "`id`: the road {id} has no profile here (no terrain under it)"
        )));
    };
    let natural = ground.natural.as_deref().unwrap_or(&ground.field);
    let mut stations = Vec::with_capacity(read.stations.len());
    let mut max_grade = 0.0f64;
    let mut cut = 0.0f64;
    let mut fill = 0.0f64;
    // The station before, when the ground is known under it: (metres along, height, ground).
    let mut prev: Option<(f64, f64, f64)> = None;
    for st in &read.stations {
        let g = natural.height_at(st.at[0], st.at[1]);
        match (prev, g) {
            (Some((s0, p0, g0)), Some(g)) => {
                let ds = st.s_m - s0;
                if ds > 0.0 {
                    // The bed against the ground between the two stations, over the width.
                    let diff = ((st.height_m - g) + (p0 - g0)) / 2.0;
                    max_grade = max_grade.max((st.height_m - p0).abs() / ds);
                    if diff < 0.0 {
                        cut += -diff * ds * road.width_m;
                    } else {
                        fill += diff * ds * road.width_m;
                    }
                }
                prev = Some((st.s_m, st.height_m, g));
            }
            _ => prev = g.map(|g| (st.s_m, st.height_m, g)),
        }
        stations.push(json!({
            "s_m": st.s_m,
            "x": st.at[0],
            "z": st.at[1],
            "height_m": st.height_m,
            "ground_m": g,
        }));
    }
    Ok(json!({
        "id": id.0,
        "profile": read.kind.name(),
        // The defaults when left out, as the ground was levelled with them.
        "max_grade": road
            .flatten
            .as_ref()
            .and_then(|f| f.max_grade)
            .unwrap_or(gamecraft_world::limits::ROAD_GRADE_DEFAULT_PCT),
        "balance_window_m": road
            .flatten
            .as_ref()
            .and_then(|f| f.balance_window_m)
            .unwrap_or(gamecraft_world::limits::ROAD_BALANCE_WINDOW_DEFAULT_M),
        "max_grade_seen_pct": max_grade * 100.0,
        "cut_m3": cut,
        "fill_m3": fill,
        "stations": stations,
    }))
}
