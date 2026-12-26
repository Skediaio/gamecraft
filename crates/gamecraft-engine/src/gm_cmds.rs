//! The game master's tools (`docs/guide/game-master.md`): `gm.overview`, one compact answer
//! to "what is going on"; `gm.sight`, who and what an entity sees, with the simulation's own
//! perception; and `gm.order`, which changes the mode and route of behaviours, one character
//! or a squad at a time, on a running world as on the document. A squad ordered in a
//! formation gets, each character, the places of its slot around the point, or around every
//! point of the route. With `path: "nav"` an order walks the navigation mesh: the engine plans
//! the way (`crate::walk`) and the answer says what became of it. The parameters of an order
//! are read once for the command ([`asked`]) and what it would give each character is computed
//! once ([`planned`]): `query.plan` (`plan_cmds.rs`) answers the same without giving it.

use crate::error::{CommandError, bad, failed};
use crate::nav_cmds::{character_agent, standing_place};
use crate::params::Params;
use crate::play_cmds::{STANCES, posture_of};
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamSpec, ParamType as T, excerpt, param, spec};
use gamecraft_math::{Portable, yaw_forward, yaw_of};
use gamecraft_sim::aim::aim_point;
use gamecraft_sim::behaviour::{STANCE_TAG_PREFIX, STAY_LOW_TAG, team_of};
use gamecraft_sim::perception::{
    DEFAULT_FOV_DEG, DEFAULT_VIEW_RANGE_M, effective_range_m, light_factor, thing_kind,
    visibility_m,
};
use gamecraft_sim::stance::look_yaw_deg;
use gamecraft_sim::{BrainState, Sim, Stretch, Walk, ray};
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{
    Behaviour, BehaviourMode, Component, Entity, EntityId, MAX_QUEUED_ORDERS, QueuedOrder,
    TAG_PREFIX, Tags, WalkStyle, World,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: overview_spec,
        handler: Handler::Query(overview),
    },
    Registration {
        spec: sight_spec,
        handler: Handler::Query(sight),
    },
    Registration {
        spec: order_spec,
        handler: Handler::World(order),
    },
];

/// The radius of `gm.overview` around `near` when none is given, metres.
const DEFAULT_RADIUS_M: f64 = 100.0;
/// Most characters one `gm.overview` lists; the rest are counted.
const MAX_OVERVIEW_CHARACTERS: usize = 200;
/// Most entities other than characters one `gm.sight` lists, nearest first.
const MAX_SIGHT_ENTITIES: usize = 100;
/// Most entity references one `gm.order` takes.
const MAX_ORDER_ENTITIES: usize = 256;
/// Below this horizontal distance, metres, a thing counts as in view whatever the facing (as
/// the simulation's perception).
const MIN_FACING_DISTANCE_M: f64 = 1e-9;
/// The orders `gm.order` knows.
const ORDERS: [&str; 4] = ["patrol", "guard", "hold", "move"];
/// The formations `gm.order` moves a squad in.
const FORMATIONS: [&str; 3] = ["line", "wedge", "column"];
/// The spacing of a formation when none is given, metres.
const DEFAULT_SPACING_M: f64 = 3.0;
/// The largest spacing of a formation, metres.
const MAX_SPACING_M: f64 = 100.0;
/// Below this distance, metres, the middle of a squad counts as being where it is sent, and
/// the formation takes the heading of the route's last leg.
const MIN_HEADING_DISTANCE_M: f64 = 1e-9;
/// How `gm.order` makes characters walk, as in JSON.
const WALK_STYLES: [&str; 2] = ["straight", "nav"];

/// A length rounded to millimetres, as the answers print it.
fn round_mm(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r == 0.0 { 0.0 } else { r }
}

/// `v` with every number that is not a whole number rounded to centimetres (two decimals),
/// but a `visibility` as it is: a share, not a distance.
pub(crate) fn round_cm(v: Value) -> Value {
    round_key(v, "")
}

fn round_key(v: Value, key: &str) -> Value {
    match v {
        Value::Number(_) if key == "visibility" => v,
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(0.0);
            let r = (x * 100.0).round() / 100.0;
            // -0.0 reads as 0.
            json!(if r == 0.0 { 0.0 } else { r })
        }
        Value::Array(items) => Value::Array(items.into_iter().map(|v| round_key(v, key)).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| {
                    let rounded = round_key(v, &k);
                    (k, rounded)
                })
                .collect(),
        ),
        other => other,
    }
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

// ---------------------------------------------------------------------------------------------
// gm.overview

fn overview_spec() -> CommandSpec {
    spec(
        "gm.overview",
        "Game Master Overview",
        &format!(
            "One compact answer to what is going on, for a game master: the tick and time; \
             every character with its team, position, health, whether it is down (and while it \
             is down and alive on its clock, or died of it: since when, who downed it, how long \
             it has, or when and of what it died, as `sim.state` lists them), its \
             behaviour's mode and state (patrol, guard, alert, engage, search, return) and \
             target, the order as the one who gave it calls it (`order`: a patrol of one point \
             is a move), the characters it sees (the simulation's own perception), whether an \
             agent took it over, the route over the navigation mesh it was handed, when \
             there is one (`walk`: the route point it heads for, the corner it walks to, how \
             many the stretch has, and why it holds when the way is blocked), and its way \
             towards what it heads for when it fights, searches or returns over the mesh \
             (`steer`: the goal, the corner it walks to, how many there are, and why it holds); \
             every team with \
             its characters alive and down; the objectives; the timers with how long they have \
             left; the last 50 events (enter, leave, interact, hit, down, heard, vault, fall, time, timer, \
             var, start) with their ticks; the messages showing; the weather with how far one \
             sees; the variables. Numbers are rounded to centimetres, entities named by id \
             (`names` gives the name of every id an event mentions). `near` and `team` narrow \
             the characters listed (at most {MAX_OVERVIEW_CHARACTERS}); the teams always \
             count everyone. `relations` says how every two sides stand to each other (the \
             characters' sides and those the `sides` section names; `side.relation` changes \
             one). `revealed` says whether a shot of the character was fired less \
             than two seconds ago: until then it is seen within 300 m where the line is clear, \
             leaves or no leaves (design/ballistics.md, Perception). While editing it \
             describes the document, without states or sight."
        ),
        vec![
            param(
                "near",
                T::Point2,
                "List only the characters within `radius_m` of this ground point [x, z].",
            )
            .unit("m"),
            param(
                "radius_m",
                T::Number,
                "With `near`: how far around it, above 0.",
            )
            .unit("m")
            .default(json!(DEFAULT_RADIUS_M)),
            param(
                "team",
                T::String,
                "List only the characters of this team (a behaviour's team or a `team:<name>` \
                 tag).",
            ),
        ],
        "{playing, tick (null while editing), time_s, hash, characters: [{id, name, team, \
         position, health (current, null without), down, mode, order, queue?, group?, \
         formation?, state, target?, sees: [ids] \
         (null while editing), taken_over, walk?: {to, corner, corners, stretches, blocked}, \
         steer?: {goal, corner, corners, blocked}}], \
         characters_omitted?, teams: [{team, alive, down}], relations: [{a, b, relation}], \
         objectives: [{id, title, status, hidden}], \
         timers: [{id, duration_s, state, remaining_s}], events: [{tick, event, who?, zone?, target?, \
         ...}], names: {id: name}, messages: [{text, to, recipients, shown_at_s, until_s}], \
         weather: {time_of_day_h, sun_elevation_deg, cloud_cover, mist, rain, \
         wind_direction_deg, wind_speed_mps, temperature_c, light, visibility_m (null in clear \
         air)}, vars: {name: value}, projectiles (in flight)}",
        json!({"near": [0, 0], "radius_m": 50}),
    )
    .query()
}

/// The area filter of `gm.overview`: its centre and radius.
fn area(p: &Params<'_>) -> Result<Option<([f64; 2], f64)>, CommandError> {
    let radius = p.f64("radius_m")?;
    let Some(near) = p.point2("near")? else {
        if p.has("radius_m") {
            return Err(bad(
                "`radius_m` needs `near`, the ground point [x, z] it is measured from",
            ));
        }
        return Ok(None);
    };
    let radius = radius.unwrap_or(DEFAULT_RADIUS_M);
    if !(radius.is_finite() && radius > 0.0) {
        return Err(bad(format!(
            "`radius_m` is {radius}; it must be a number of metres above 0"
        )));
    }
    Ok(Some((near, radius)))
}

/// The characters of a simulation's world, in id order: its bodies ([`Sim::bodies`]), each
/// entity looked up. The same entities a search of the world for its `character` components
/// gives, in the same order, without walking a large world (AGENTS.md rule 18): what
/// `gm.sight` iterates while playing and while editing (the session's kept simulation of the
/// document, [`Session::perception_world`]).
pub(crate) fn bodies_of(sim: &Sim) -> impl Iterator<Item = &Entity> + '_ {
    sim.bodies()
        .map(|(id, _)| id)
        .filter_map(|id| sim.world().entity(id))
}

/// The characters of the world a session shows ([`Session::current_world`]), in id order:
/// while playing the simulation's bodies ([`bodies_of`]); a search of the document while
/// editing, for the answers that build no simulation (`gm.overview`). The same entities a
/// search of the world gives, in the same order, without walking a large world for every
/// answer of the game master while it plays (AGENTS.md rule 18).
pub(crate) fn characters_of(session: &Session) -> Box<dyn Iterator<Item = &Entity> + '_> {
    match session.live() {
        Some(sim) => Box::new(bodies_of(sim)),
        None => Box::new(
            session
                .document()
                .entities()
                .filter(|e| e.character().is_some()),
        ),
    }
}

/// The teams of the characters of the world a session shows ([`characters_of`]): name to
/// (alive, down); the characters without a team as (alive, down).
fn teams(session: &Session) -> (BTreeMap<String, (u64, u64)>, (u64, u64)) {
    let mut named: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut none = (0u64, 0u64);
    for e in characters_of(session) {
        let slot = match team_of(e) {
            Some(t) => named.entry(t.to_string()).or_insert((0, 0)),
            None => &mut none,
        };
        if e.is_down() {
            slot.1 = slot.1.saturating_add(1);
        } else {
            slot.0 = slot.0.saturating_add(1);
        }
    }
    (named, none)
}

/// How every two sides stand to each other, for `gm.overview`'s `relations`: the sides of
/// the world's characters ([`teams`]) and those its `sides` section names, each pair once by
/// name (`a` the side that sorts first) with its relation as the simulation reads it
/// ([`World::relation`]; `side.relation` changes it). No side is left out: a character
/// without one is nobody's friend or enemy, and no relation names it.
pub(crate) fn relations_json(world: &World, named: &BTreeMap<String, (u64, u64)>) -> Vec<Value> {
    let mut sides: Vec<String> = named.keys().cloned().collect();
    for side in world.sides.sides() {
        if !sides.contains(&side) {
            sides.push(side);
        }
    }
    sides.sort();
    sides
        .iter()
        .enumerate()
        .flat_map(|(i, a)| {
            sides
                .iter()
                .skip(i + 1)
                .map(move |b| json!({"a": a, "b": b, "relation": world.relation(a, b)}))
        })
        .collect()
}

/// A character's row of `gm.overview` and `gm.characters`. With `sees` it lists the other
/// characters it sees, which asks the simulation's perception of every one of them: a row
/// then costs in proportion to the characters of the world.
pub(crate) fn character_json(
    session: &Session,
    sim: Option<&Sim>,
    e: &Entity,
    sees: bool,
) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(e.id.0));
    m.insert("name".into(), json!(e.name));
    m.insert("team".into(), json!(team_of(e)));
    m.insert("position".into(), json!(e.position));
    m.insert("health".into(), json!(e.health().map(|h| h.current)));
    m.insert("down".into(), json!(e.is_down()));
    // Down and alive on its clock, or dead of it: what `sim.state` lists of it, so the game
    // master's panel (and anything else that reads the overview) tells a character that a
    // revive stands up from one that is dead.
    if let Some(sim) = sim {
        for (key, value) in crate::play_cmds::downed_fields(sim, e.id)
            .into_iter()
            .flatten()
            .chain(crate::held::held_fields(sim, e.id).into_iter().flatten())
        {
            m.insert(key.to_owned(), value);
        }
    }
    m.insert("mode".into(), json!(e.behaviour().map(|b| b.mode.name())));
    // What the order is called by the one who gave it, the word the game master's panels say:
    // a move is kept as a patrol of one point.
    m.insert(
        "order".into(),
        json!(e.behaviour().map(|b| order_named(b.mode, b.route.len()))),
    );
    // Standing until the simulation gives it a body: nothing that is not playing bends.
    m.insert(
        "stance".into(),
        json!(
            sim.and_then(|s| s.posture(e.id))
                .map_or("stand", |posture| posture.stance().name())
        ),
    );
    let brain = sim.and_then(|s| s.brain(e.id));
    m.insert("state".into(), json!(brain.map(|b| b.state.name())));
    if let Some(b) = brain
        && let BrainState::Alert { target, .. } | BrainState::Engage { target } = b.state
    {
        m.insert("target".into(), json!(target.0));
    }
    // The other characters from the simulation's bodies: no search of a large world.
    if sees {
        let sees = sim.map(|s| {
            characters_of(session)
                .filter(|o| o.id != e.id && s.sees(e.id, o.id))
                .map(|o| o.id.0)
                .collect::<Vec<_>>()
        });
        m.insert("sees".into(), json!(sees));
    }
    // The route over the navigation mesh the character was handed, when it has one.
    if let Some(walk) = sim.and_then(|s| s.walk(e.id)) {
        let stretch = walk.current();
        m.insert(
            "walk".into(),
            json!({
                "to": walk.point(),
                "corner": walk.corner(),
                "corners": stretch.corners.len(),
                "links": stretch.link_count(),
                "crossing": walk.crossing().map(|c| c.corner),
                "stretches": walk.stretches().len(),
                "blocked": stretch.blocked,
            }),
        );
    }
    // Its way towards what it heads for (fighting, searching, returning), when it has one.
    if let Some(steer) = sim.and_then(|s| s.steer(e.id)) {
        m.insert(
            "steer".into(),
            json!({
                "goal": steer.goal,
                "corner": steer.corner(),
                "corners": steer.corners.len(),
                "links": steer.link_count(),
                "crossing": steer.crossing().map(|c| c.corner),
                "blocked": steer.blocked,
            }),
        );
    }
    // The orders that wait behind the one it follows, and the group it is of.
    if let Some(b) = e.behaviour().filter(|b| !b.queue.is_empty()) {
        m.insert("queue".into(), queue_json(&b.queue));
    }
    for (key, prefix) in [
        ("group", crate::gm_group_cmds::GROUP_TAG_PREFIX),
        ("formation", crate::gm_group_cmds::FORMATION_TAG_PREFIX),
    ] {
        if let Some(value) = crate::gm_group_cmds::tagged(e, prefix) {
            m.insert(key.into(), json!(value));
        }
    }
    m.insert(
        "taken_over".into(),
        json!(sim.is_some_and(|s| s.is_taken_over(e.id))),
    );
    // Revealed by a shot: seen within the flash's range for a while, leaves or no leaves.
    m.insert(
        "revealed".into(),
        json!(sim.is_some_and(|s| s.is_revealed(e.id))),
    );
    Value::Object(m)
}

/// The ids an event mentions.
fn event_ids(event: &Value) -> impl Iterator<Item = u64> + '_ {
    ["who", "target", "zone", "shooter"]
        .into_iter()
        .filter_map(|k| event.get(k).and_then(Value::as_u64))
}

fn overview(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let sim = session.live();
    let area = area(&p)?;
    let (named, none) = teams(session);
    let team = p.str("team")?;
    if let Some(t) = team
        && !named.contains_key(t)
    {
        let known: Vec<&str> = named.keys().map(String::as_str).collect();
        return Err(failed(format!(
            "`team`: no character is of the team \"{}\"; the teams are: {}",
            excerpt(t),
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        )));
    }
    let mut characters = Vec::new();
    let mut omitted = 0usize;
    for e in characters_of(session) {
        if let Some(([x, z], r)) = area
            && horizontal([x, 0.0, z], e.position) > r
        {
            continue;
        }
        if let Some(t) = team
            && team_of(e) != Some(t)
        {
            continue;
        }
        if characters.len() >= MAX_OVERVIEW_CHARACTERS {
            omitted += 1;
            continue;
        }
        characters.push(character_json(session, sim, e, true));
    }
    let mut team_list: Vec<Value> = named
        .iter()
        .map(|(t, (alive, down))| json!({"team": t, "alive": alive, "down": down}))
        .collect();
    if none != (0, 0) {
        team_list.push(json!({"team": null, "alive": none.0, "down": none.1}));
    }
    let events: Vec<Value> = if sim.is_some() {
        session.play().recent.iter().cloned().collect()
    } else {
        Vec::new()
    };
    let ids: BTreeSet<u64> = events.iter().flat_map(event_ids).collect();
    let names: Map<String, Value> = ids
        .into_iter()
        .filter_map(|id| {
            world
                .entity(EntityId(id))
                .map(|e| (id.to_string(), json!(e.name)))
        })
        .collect();
    let env = &world.environment;
    let visibility = visibility_m(env);
    let weather = json!({
        "time_of_day_h": env.time_of_day_h,
        "sun_elevation_deg": env.sun().elevation_deg,
        "cloud_cover": env.cloud_cover,
        "mist": env.mist,
        "rain": env.rain,
        "wetness": env.ground_wetness(),
        "wind_direction_deg": env.wind_direction_deg,
        "wind_speed_mps": env.wind_speed_mps,
        "temperature_c": env.temperature_c,
        "light": light_factor(env),
        "visibility_m": visibility.is_finite().then_some(visibility),
    });
    let mut out = Map::new();
    out.insert("playing".into(), json!(sim.is_some()));
    out.insert("tick".into(), json!(sim.map(Sim::tick)));
    out.insert("time_s".into(), json!(sim.map(Sim::time_s)));
    out.insert(
        "hash".into(),
        json!(sim.map(|s| format!("{:016x}", s.state_hash()))),
    );
    out.insert("characters".into(), Value::Array(characters));
    if omitted > 0 {
        out.insert("characters_omitted".into(), json!(omitted));
    }
    out.insert("teams".into(), Value::Array(team_list));
    out.insert(
        "relations".into(),
        Value::Array(relations_json(world, &named)),
    );
    out.insert(
        "objectives".into(),
        serde_json::to_value(&world.objectives).map_err(failed)?,
    );
    out.insert("timers".into(), crate::timer_cmds::timers_json(world, sim));
    out.insert("events".into(), Value::Array(events));
    out.insert("names".into(), Value::Object(names));
    out.insert(
        "messages".into(),
        crate::scenario_cmds::messages_json(session, None),
    );
    out.insert("weather".into(), weather);
    out.insert(
        "vars".into(),
        serde_json::to_value(&world.vars).map_err(failed)?,
    );
    out.insert(
        "projectiles".into(),
        json!(sim.map_or(0, |s| s.projectiles().len())),
    );
    Ok(round_cm(Value::Object(out)))
}

// ---------------------------------------------------------------------------------------------
// gm.sight

fn sight_spec() -> CommandSpec {
    spec(
        "gm.sight",
        "Game Master Sight",
        &format!(
            "Who and what a character sees now, with the simulation's own perception (the \
             function enemies decide by): its view range (a behaviour's `view_range_m`, else \
             {DEFAULT_VIEW_RANGE_M} m) shortened by night, mist and rain, its field of view \
             (a behaviour's `fov_deg`, else {DEFAULT_FOV_DEG} degrees) around where its head \
             looks (its facing turned by its free look: `looking_deg`), from the eye its stance \
             and lean put it (`eye`), and a clear line of sight. What it sees of a character is \
             its range times what the leaves along the line and the water under its surface \
             leave of it (`visibility`, design/ballistics.md, Perception; design/water.md, \
             Sight under water: `under_water_m` is how many metres of the line lie under \
             water, each of them taking 1 / visibility_m of the range); a target that moves is \
             seen farther (1.5 times as far walking, twice running), and one whose own shot \
             was fired less than two \
             seconds ago within 300 m, whatever the light and the leaves (`revealed` says \
             whether the looker is so shown now). `characters` are the characters it sees, each \
             with the `visibility` of its best line; `entities` the \
             shapes, zones, interactables and lights whose middle it sees by the same rules, \
             nearest first, at most {MAX_SIGHT_ENTITIES} (plants are left out). While editing \
             it looks at the document."
        ),
        vec![
            param(
                "from",
                T::Entity,
                "The character who looks: its id or name.",
            )
            .required(),
        ],
        "{from, name, eye: [x, y, z], facing_deg, looking_deg, range_m, fov_deg, light, \
         visibility_m (null in clear air), revealed, characters: [{id, name, team, enemy, down, \
         distance_m, visibility, under_water_m}], entities: \
         [{id, name, kind, distance_m}], entities_omitted?}",
        json!({"from": "Scout"}),
    )
    .query()
}

fn sight(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    sight_over(session, p, false)
}

/// [`sight`], looking at the things around the eye (the simulation's cells:
/// [`Sim::things_near`]) or, with `every_thing`, at every thing of the simulation
/// ([`Sim::things`]), as the question did before the things were kept by cell. The answer is
/// the same; the tests hold the one against the other.
fn sight_over(session: &Session, p: Params<'_>, every_thing: bool) -> Result<Value, CommandError> {
    // While nothing plays, the document as the simulation sees it, with its plants hiding as
    // they do while playing: the session keeps one simulation of the document from question to
    // question, built again when the document changed (`Session::perception_world`). The
    // question then reads what a running one reads: the simulation's bodies for the
    // characters ([`bodies_of`]) and its list of things for the shapes, zones, interactables
    // and lights, so it walks the world never; and of the things it looks at those in the
    // cells its range covers ([`Sim::things_near`]), not at all of them.
    let kept;
    let sim = match session.live() {
        Some(sim) => sim,
        None => {
            kept = session.perception_world()?;
            kept.as_ref()
        }
    };
    let world = sim.world();
    let id = p
        .entity_named("from", world)?
        .ok_or_else(|| bad("missing `from`, the character who looks (id or name)"))?;
    let me = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    if me.character().is_none() {
        return Err(failed(format!(
            "`from` names entity {id} (\"{}\"), which is not a character; only characters \
             see (give one a `character` component)",
            me.name
        )));
    }
    let (view, fov) = me
        .behaviour()
        .map_or((DEFAULT_VIEW_RANGE_M, DEFAULT_FOV_DEG), |b| {
            (b.view_range_m, b.fov_deg)
        });
    let env = &world.environment;
    let range = effective_range_m(env, view);
    let posture = posture_of(session, id);
    // Its eyes as the simulation has them: where its posture puts them, and where its seat
    // does of one seated in a seat that says so (`Sim::eye`; `design/physics.md`, *Seats*).
    let eye = sim.eye(id).unwrap_or(me.position);
    let looking_deg = look_yaw_deg(me.rotation_y_deg, &posture);
    let characters: Vec<Value> = bodies_of(sim)
        .filter(|o| o.id != id && sim.sees(id, o.id))
        .map(|o| {
            let theirs = team_of(o);
            // The sight says None only when one of the two is no character.
            let line = sim
                .sight_line(id, o.id)
                .unwrap_or(gamecraft_sim::perception::SightLine {
                    visibility: 1.0,
                    under_water_m: 0.0,
                });
            json!({
                "id": o.id.0,
                "name": o.name,
                "team": theirs,
                // By the sides' relation (`side.relation`), as the simulation reads it.
                "enemy": gamecraft_sim::behaviour::stand_of(world, me, o)
                    == gamecraft_world::Relation::Enemy,
                "down": o.is_down(),
                "distance_m": distance(me.position, o.position),
                // Rounded to a ten-thousandth: the answer rounds numbers to centimetres.
                "visibility": (line.visibility * 10_000.0).round() / 10_000.0,
                // The metres of that line under water (design/water.md, Sight under water).
                "under_water_m": line.under_water_m,
            })
        })
        .collect();
    let forward = yaw_forward(looking_deg);
    let half = (fov / 2.0).to_radians().pcos();
    let mut things: Vec<(f64, &Entity, &str)> = Vec::new();
    // Every thing within the range is among the things near the eye, and each is measured
    // below as it always was, so the list that comes out is the one every thing gave.
    let candidates: Box<dyn Iterator<Item = &Entity> + '_> = if every_thing {
        Box::new(sim.things())
    } else {
        Box::new(sim.things_near(eye, range))
    };
    for o in candidates {
        // An item in a slot has no place in the world: nobody sees it. The list keeps it; the
        // world says so here.
        if world.is_stowed(o.id) {
            continue;
        }
        let Some(kind) = thing_kind(o) else {
            continue;
        };
        let to = aim_point(o);
        let d = distance(eye, to);
        if !(d.is_finite() && d <= range) {
            continue;
        }
        let (dx, dz) = (to[0] - eye[0], to[2] - eye[2]);
        let flat = (dx * dx + dz * dz).sqrt();
        if flat > MIN_FACING_DISTANCE_M
            && fov < 360.0
            && (forward.x * dx + forward.z * dz) / flat < half
        {
            continue;
        }
        let clear = ray::line_of_sight_in(world, sim.heights(), Some(sim.index()), eye, to, |e| {
            e == id || e == o.id
        })
        .is_some_and(|s| s.blocked_by.is_none());
        if clear {
            things.push((d, o, kind));
        }
    }
    things.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    let omitted = things.len().saturating_sub(MAX_SIGHT_ENTITIES);
    let entities: Vec<Value> = things
        .into_iter()
        .take(MAX_SIGHT_ENTITIES)
        .map(|(d, o, kind)| json!({"id": o.id.0, "name": o.name, "kind": kind, "distance_m": d}))
        .collect();
    let visibility = visibility_m(env);
    let mut out = Map::new();
    out.insert("from".into(), json!(id.0));
    out.insert("name".into(), json!(me.name));
    out.insert("eye".into(), json!(eye));
    out.insert("facing_deg".into(), json!(me.rotation_y_deg));
    out.insert("looking_deg".into(), json!(looking_deg));
    out.insert("range_m".into(), json!(range));
    out.insert("fov_deg".into(), json!(fov));
    out.insert("light".into(), json!(light_factor(env)));
    out.insert(
        "visibility_m".into(),
        json!(visibility.is_finite().then_some(visibility)),
    );
    out.insert("revealed".into(), json!(sim.is_revealed(id)));
    out.insert("characters".into(), Value::Array(characters));
    out.insert("entities".into(), Value::Array(entities));
    if omitted > 0 {
        out.insert("entities_omitted".into(), json!(omitted));
    }
    Ok(round_cm(Value::Object(out)))
}

// ---------------------------------------------------------------------------------------------
// gm.order

fn order_spec() -> CommandSpec {
    spec(
        "gm.order",
        "Game Master Order",
        "Changes what characters do when nothing catches their attention, without replacing \
         the rest of their behaviour (team, ranges, aim): `patrol` walks `route` (or the route \
         it has) point after point, starting at its first; `move` walks to `point` and stays \
         there (a patrol of one point); `hold` stands where it is (mode idle); `guard` goes \
         back to its post (where it stood when its behaviour started) and stands there. A \
         character without a behaviour gets one with the defaults (no team). One command \
         orders a squad: `entity` takes a list and `tag:<tag>`; in a `formation` (line, wedge, \
         column) each character gets its own place around the point, or around every point of \
         the patrol's route. A character that is fighting or searching finishes that first and \
         then follows the order; one an agent took over follows it after sim.release. With \
         `stance` the characters also keep that stance, walking, standing and in cover alike: \
         it is a tag `stance:<name>` on each (`gm.order` with `stand` takes it off). In contact \
         they run to their cover as they would without it and are down again when they are \
         there; `stay_low: true` keeps them down on that way too. With \
         `path: \"nav\"` the characters walk the navigation mesh: a patrol's way is planned \
         from where they stand when the order is given, they walk round walls and through \
         gates, and an edit on the way plans it again; a patrol with no way holds and says why \
         (`walk` in this answer while playing, and in gm.overview). With `path: \"nav\"` on any \
         order, a character that fights, searches or returns walks the mesh too: towards the \
         enemy, the last place it saw one or the shot it heard, and back to its route or post, \
         a new way planned every tick it needs one (at most four a tick, the lowest ids first), \
         giving way to other characters; with no way it holds and `steer` in gm.overview says \
         why. Without terrain there is nothing to plan over and they walk straight. Works on the \
         running world as on the document.",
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
                .allowed(&ORDERS),
            param(
                "path",
                T::String,
                "How they walk to the points of their route, and towards what moves when \
                 they fight, search or return: `straight` (as before: a straight line, pushed \
                 out of solids) or `nav`, over the navigation mesh (docs/design/navigation.md) \
                 with each character's own radius, height and slope. Any order takes it; it \
                 stays on the behaviour until another order or entity.set_component changes \
                 it.",
            )
            .allowed(&WALK_STYLES),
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
                "With move or patrol, for several characters: each walks to its own place of \
                 the formation around the point (or around every point of the route) and keeps \
                 it there. A line is abreast across the heading, centred on the point; a wedge \
                 has its apex at the point; a column its head. The first character of the list \
                 (the lowest id for a tag) takes the point itself. They walk each on their own, \
                 so the squad arrives in formation; it does not march locked together on the \
                 way.",
            )
            .allowed(&FORMATIONS),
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
                 west): the line is abreast across it, the wedge and the column point along it. \
                 Left out, it is the direction from the middle of the squad to the point, and \
                 for a patrol from each point of the route to the next.",
            )
            .unit("deg"),
            param(
                "stance",
                T::String,
                "The stance the characters keep from now on, whatever they do: \"crouch\" or \
                 \"prone\" (a tag `stance:<name>` on each, which its behaviour reads every \
                 tick); \"stand\" takes such an order off. Left out, nothing changes.",
            )
            .allowed(&STANCES),
            stay_low_param(),
            param(
                "queue",
                T::Boolean,
                "true: the order waits behind the ones the character has instead of replacing \
                 them (at most 32 wait), and starts when the one before it is done: a move is \
                 done when the character stands within 1.5 m of its point; a hold, a guard and \
                 a patrol have no end, so an order queued behind the one a character follows \
                 replaces it at once, and nothing can be queued behind a queued one. Left out \
                 or false, the order replaces what the character does and empties its queue.",
            )
            .default(json!(false)),
        ],
        "{ordered: [{id, name, mode, route, path, queue?, stance?, stay_low?, walk?}]}",
        json!({"entity": "Scout", "order": "move", "point": [10, -20]}),
    )
}

/// The characters one reference names: an id, a name, or `tag:<tag>`; each is added to `out`
/// once.
fn resolve_one(world: &World, v: &Value, out: &mut Vec<EntityId>) -> Result<(), CommandError> {
    let reference = match v {
        Value::Number(n) => n.as_u64().map(|n| n.to_string()).ok_or_else(|| {
            bad(format!(
                "`entity` holds {}; an id is a whole number from 1",
                excerpt(&v.to_string())
            ))
        })?,
        Value::String(s) => s.clone(),
        other => {
            return Err(bad(format!(
                "`entity` holds {}; give a character's id or name, `tag:<tag>`, or a list of \
                 these",
                excerpt(&other.to_string())
            )));
        }
    };
    if let Some(tag) = reference.strip_prefix(TAG_PREFIX) {
        let found: Vec<EntityId> = world
            .entities()
            .filter(|e| e.character().is_some() && e.has_tag(tag))
            .map(|e| e.id)
            .collect();
        if found.is_empty() {
            return Err(failed(format!(
                "`entity`: no character has the tag \"{}\"",
                excerpt(tag)
            )));
        }
        for id in found {
            add_once(out, id);
        }
        return Ok(());
    }
    let id = world
        .find(&reference)
        .map_err(|e| failed(format!("`entity`: {e}")))?;
    let e = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    if e.character().is_none() {
        return Err(failed(format!(
            "`entity` names entity {id} (\"{}\"), which is not a character; only characters \
             take orders",
            e.name
        )));
    }
    add_once(out, id);
    Ok(())
}

/// Adds `id` to `out` unless it is there already.
fn add_once(out: &mut Vec<EntityId>, id: EntityId) {
    if !out.contains(&id) {
        out.push(id);
    }
}

/// The characters `entity` names, in the order given (a tag adds its characters in id order),
/// each once: the first leads a formation.
pub(crate) fn order_targets(world: &World, p: &Params<'_>) -> Result<Vec<EntityId>, CommandError> {
    let v = p
        .value("entity")
        .ok_or_else(|| bad("missing `entity`: a character, `tag:<tag>` or a list"))?;
    let mut out = Vec::new();
    match v {
        Value::Array(items) => {
            if items.is_empty() || items.len() > MAX_ORDER_ENTITIES {
                return Err(bad(format!(
                    "`entity` lists {} references; give 1 to {MAX_ORDER_ENTITIES}",
                    items.len()
                )));
            }
            for item in items {
                resolve_one(world, item, &mut out)?;
            }
        }
        other => resolve_one(world, other, &mut out)?,
    }
    Ok(out)
}

/// `route` as points [x, z].
pub(crate) fn route_param(p: &Params<'_>) -> Result<Option<Vec<[f64; 2]>>, CommandError> {
    let Some(v) = p.value("route") else {
        return Ok(None);
    };
    let wrong = || bad("`route` must be a list of points [[x, z], ...] in metres");
    let items = v.as_array().ok_or_else(wrong)?;
    if items.is_empty() {
        return Err(bad(
            "`route` is empty; a patrol needs at least one point [x, z]",
        ));
    }
    items
        .iter()
        .map(|item| match item.as_array().map(Vec::as_slice) {
            Some([x, z]) => match (x.as_f64(), z.as_f64()) {
                (Some(x), Some(z)) if x.is_finite() && z.is_finite() => Ok([x, z]),
                _ => Err(wrong()),
            },
            _ => Err(wrong()),
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// The heading (degrees) of a formation at a point: the one given, or else the direction from
/// `from` to the point when they are apart.
pub(crate) fn heading(facing_deg: Option<f64>, from: [f64; 2], to: [f64; 2]) -> Option<f64> {
    if let Some(f) = facing_deg {
        return Some(f);
    }
    let (dx, dz) = (to[0] - from[0], to[1] - from[1]);
    ((dx * dx + dz * dz).sqrt() > MIN_HEADING_DISTANCE_M)
        .then(|| yaw_of(dx, dz))
        .flatten()
}

/// Where member `i` of `n` stands in a formation of spacing `s` from the point it is formed
/// around: (metres to the right, metres forward) along the formation's heading. The first
/// member is the apex of a wedge and the head of a column; a line is centred.
fn slot_offset(shape: &str, i: usize, n: usize, s: f64) -> (f64, f64) {
    match shape {
        "line" => ((i as f64 - (n as f64 - 1.0) / 2.0) * s, 0.0),
        "wedge" if i == 0 => (0.0, 0.0),
        "wedge" => {
            let rank = i.div_ceil(2) as f64;
            let side = if i % 2 == 1 { 1.0 } else { -1.0 };
            (side * rank * s, -rank * s)
        }
        _ => (0.0, -(i as f64) * s),
    }
}

/// The route of each member of a squad that moves in a formation: member `i` goes to its
/// slot's place around every point of the squad's `route`, in order. The heading at the first
/// point is `facing_deg`, or the direction from the middle of the squad (as it stands now)
/// to it, or else that of the route's last leg; at every next point it is the direction from
/// the point before, so the squad walks its legs abreast.
pub(crate) fn formation_routes(
    world: &World,
    targets: &[EntityId],
    route: &[[f64; 2]],
    shape: &str,
    spacing_m: f64,
    facing_deg: Option<f64>,
) -> Result<Vec<Vec<[f64; 2]>>, CommandError> {
    let n = targets.len();
    let mut middle = [0.0; 2];
    for id in targets {
        if let Some(e) = world.entity(*id) {
            middle[0] += e.position[0] / n as f64;
            middle[1] += e.position[2] / n as f64;
        }
    }
    let first = route
        .first()
        .and_then(|&p| heading(facing_deg, middle, p))
        .or_else(|| {
            route
                .last()
                .and_then(|&last| route.first().and_then(|&p| heading(None, last, p)))
        })
        .unwrap_or(0.0);
    let mut out: Vec<Vec<[f64; 2]>> = Vec::with_capacity(n);
    for i in 0..n {
        let (right, forward) = slot_offset(shape, i, n, spacing_m);
        let mut own = Vec::with_capacity(route.len());
        let mut before: Option<[f64; 2]> = None;
        for &p in route {
            let h = before
                .and_then(|from| heading(facing_deg, from, p))
                .unwrap_or(first);
            before = Some(p);
            let f = yaw_forward(h);
            // Facing north (0 degrees) is -Z, and the right hand points east (+X).
            let r = [-f.z, f.x];
            own.push([
                p[0] + r[0] * right + f.x * forward,
                p[1] + r[1] * right + f.z * forward,
            ]);
        }
        for q in &own {
            if !q
                .iter()
                .all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE_M)
            {
                return Err(failed(format!(
                    "`formation`: a place of the {shape} falls outside the world's coordinates; \
                     bring the point or the route closer to the origin"
                )));
            }
        }
        out.push(own);
    }
    Ok(out)
}

/// An order's parameters as `gm.order` reads them, checked once for the command and for
/// `query.plan`, which answers what the command would do without doing it. The refusals are
/// the command's own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Asked<'a> {
    /// The order: `patrol`, `move`, `hold` or `guard`.
    pub what: &'a str,
    /// The patrol's points, when given.
    pub route: Option<Vec<[f64; 2]>>,
    /// The move's point, when given.
    pub point: Option<[f64; 2]>,
    /// The formation's name, when there is one.
    pub formation: Option<&'a str>,
    /// The formation's heading, degrees, when given.
    pub facing_deg: Option<f64>,
    /// The formation's spacing, metres.
    pub spacing_m: f64,
    /// The stance the characters keep, when given.
    pub stance: Option<&'a str>,
    /// Whether they keep that stance on their way to cover in contact too.
    pub stay_low: bool,
    /// Whether the order waits behind the ones the characters have.
    pub queue: bool,
    /// How they walk, when the order says.
    pub style: Option<WalkStyle>,
    /// The characters the order names, in the order given: the first leads a formation.
    pub targets: Vec<EntityId>,
}

impl Asked<'_> {
    /// The squad's route: a move's point, or a patrol's given route when in a formation
    /// (one route for the whole squad, each to its own place of it).
    pub(crate) fn squad_route(&self) -> Vec<[f64; 2]> {
        match (self.what.as_bytes(), &self.route) {
            (b"move", _) => self.point.into_iter().collect(),
            (b"patrol", Some(r)) if self.formation.is_some() => r.clone(),
            _ => Vec::new(),
        }
    }

    /// The route of each member of a squad that moves in a formation ([`formation_routes`]),
    /// or `None` without a formation. Refused as the command is when a place falls outside
    /// the world's coordinates.
    pub(crate) fn member_routes(
        &self,
        world: &World,
    ) -> Result<Option<Vec<Vec<[f64; 2]>>>, CommandError> {
        let Some(shape) = self.formation else {
            return Ok(None);
        };
        formation_routes(
            world,
            &self.targets,
            &self.squad_route(),
            shape,
            self.spacing_m,
            self.facing_deg,
        )
        .map(Some)
    }

    /// The heading of the squad's formation at its first point, degrees, or `None` without a
    /// formation or without a route: what a preview orients itself by.
    pub(crate) fn heading_deg(&self, world: &World) -> Option<f64> {
        let shape = self.formation?;
        if !matches!(shape, "line" | "wedge" | "column") {
            return None;
        }
        let route = self.squad_route();
        let first = route.first()?;
        let n = self.targets.len();
        if n == 0 {
            return None;
        }
        let mut middle = [0.0; 2];
        for id in &self.targets {
            if let Some(e) = world.entity(*id) {
                middle[0] += e.position[0] / n as f64;
                middle[1] += e.position[2] / n as f64;
            }
        }
        let last = route.last().copied().unwrap_or(*first);
        heading(self.facing_deg, middle, *first).or_else(|| heading(None, last, *first))
    }
}

/// `stay_low` as `gm.order` and `gm.group` declare it.
pub(crate) fn stay_low_param() -> ParamSpec {
    param(
        "stay_low",
        T::Boolean,
        "With `stance` crouch or prone: true keeps the characters in it on their way to cover in \
         contact too (a tag `stay_low` on each). Left out or false, they run to their cover as \
         they would without the stance and take it again there.",
    )
    .default(json!(false))
}

/// Reads `stay_low`, which is for an order that says `crouch` or `prone`.
pub(crate) fn stay_low_of(p: &Params<'_>, stance: Option<&str>) -> Result<bool, CommandError> {
    let stay_low = p.bool("stay_low")?.unwrap_or(false);
    if stay_low && !matches!(stance, Some("crouch" | "prone")) {
        return Err(bad(
            "`stay_low` keeps a stance on the way to cover; give it with `stance` crouch or \
             prone, or leave it out",
        ));
    }
    Ok(stay_low)
}

/// Reads and checks the parameters of an order as `gm.order` takes them (`order`, `route`,
/// `point`, `formation`, `spacing_m`, `facing_deg`, `stance`, `stay_low`, `queue`, `path`) and names
/// its characters ([`order_targets`]). Every refusal names the parameter.
pub(crate) fn asked<'p>(world: &World, p: &Params<'p>) -> Result<Asked<'p>, CommandError> {
    let what = p.str("order")?.ok_or_else(|| bad("missing `order`"))?;
    let route = route_param(p)?;
    let point = p.point2("point")?;
    let formation = p.str("formation")?;
    let facing_deg = p.f64("facing_deg")?;
    let spacing_m = p.f64("spacing_m")?.unwrap_or(DEFAULT_SPACING_M);
    let stance = p.str("stance")?;
    let stay_low = stay_low_of(p, stance)?;
    let queue = p.bool("queue")?.unwrap_or(false);
    if formation.is_none() && (p.has("spacing_m") || facing_deg.is_some()) {
        return Err(bad(
            "`spacing_m` and `facing_deg` describe a formation; give `formation` or leave them \
             out",
        ));
    }
    if let Some(shape) = formation
        && !matches!(what, "move" | "patrol")
    {
        return Err(bad(format!(
            "`formation` is for the orders move and patrol, not {what} (a {shape} goes \
             somewhere); leave it out"
        )));
    }
    if formation.is_some()
        && !(spacing_m.is_finite() && spacing_m > 0.0 && spacing_m <= MAX_SPACING_M)
    {
        return Err(bad(format!(
            "`spacing_m` is {spacing_m}; it must be above 0 and at most {MAX_SPACING_M}"
        )));
    }
    let path = p.str("path")?;
    let style = match path {
        None => None,
        Some("straight") => Some(WalkStyle::Straight),
        Some("nav") => Some(WalkStyle::Nav),
        Some(other) => {
            return Err(bad(format!(
                "`path` is \"{}\"; it must be one of {}",
                excerpt(other),
                WALK_STYLES.join(", ")
            )));
        }
    };
    if route.is_some() && what != "patrol" {
        return Err(bad(format!(
            "`route` is for the order patrol, not {what}; leave it out (move takes `point`)"
        )));
    }
    if point.is_some() && what != "move" {
        return Err(bad(format!(
            "`point` is for the order move, not {what}; leave it out (patrol takes `route`)"
        )));
    }
    if what == "move" && point.is_none() {
        return Err(bad(
            "the order move needs `point`, the ground point [x, z] to go to",
        ));
    }
    let targets = order_targets(world, p)?;
    if what == "patrol" && formation.is_some() && route.is_none() {
        return Err(bad(
            "a patrol in a formation needs `route`: one route for the whole squad",
        ));
    }
    Ok(Asked {
        what,
        route,
        point,
        formation,
        facing_deg,
        spacing_m,
        stance,
        stay_low,
        queue,
        style,
        targets,
    })
}

/// One character's order as `gm.order` would set it, before anything is set: its mode, its
/// route, how it walks and the orders that wait behind it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Planned {
    /// The character.
    pub id: EntityId,
    /// Its name.
    pub name: String,
    /// Its mode from then on.
    pub mode: BehaviourMode,
    /// Its route: its own place of the formation around every point, in a formation.
    pub route: Vec<[f64; 2]>,
    /// How it walks.
    pub path: WalkStyle,
    /// The orders waiting behind the one it follows, as the order leaves them.
    pub queue: Vec<QueuedOrder>,
}

/// What an order would give each character it names, in the order given: [`asked`] read, its
/// routes computed ([`Asked::member_routes`]), without setting a thing. Refused as the
/// command is. [`order`] sets it; `query.plan` answers it.
pub(crate) fn planned(world: &World, asked: &Asked<'_>) -> Result<Vec<Planned>, CommandError> {
    let routes = asked.member_routes(world)?;
    let mut out = Vec::with_capacity(asked.targets.len());
    for (i, id) in asked.targets.iter().copied().enumerate() {
        let own = routes
            .as_ref()
            .map_or(Vec::new(), |rs| rs.get(i).cloned().unwrap_or_default());
        let entity = world
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        let mut b: Behaviour = entity.behaviour().cloned().unwrap_or_default();
        let followed = QueuedOrder {
            mode: b.mode,
            route: b.route.clone(),
        };
        match asked.what {
            "patrol" => {
                if asked.formation.is_some() {
                    b.route = own;
                } else if let Some(r) = &asked.route {
                    b.route.clone_from(r);
                }
                if b.route.is_empty() {
                    return Err(bad(format!(
                        "entity {id} (\"{}\") has no route to patrol; give `route`",
                        entity.name
                    )));
                }
                b.mode = BehaviourMode::Patrol;
                if let Some(style) = asked.style {
                    b.path = style;
                }
            }
            "move" => {
                b.route = if asked.formation.is_some() {
                    own
                } else {
                    asked.point.into_iter().collect()
                };
                b.mode = BehaviourMode::Patrol;
                if let Some(style) = asked.style {
                    b.path = style;
                }
            }
            "hold" => {
                b.mode = BehaviourMode::Idle;
                if let Some(style) = asked.style {
                    b.path = style;
                }
            }
            "guard" => {
                b.mode = BehaviourMode::Guard;
                if let Some(style) = asked.style {
                    b.path = style;
                }
            }
            // `asked` lets the four orders through.
            other => {
                return Err(bad(format!(
                    "`order` is \"{}\"; it must be one of {}",
                    excerpt(other),
                    ORDERS.join(", ")
                )));
            }
        }
        if asked.queue {
            // The order waits its turn: the behaviour keeps what it follows, unless that has
            // no end and nothing waits, when the new order is the next at once.
            let asked_order = QueuedOrder {
                mode: b.mode,
                route: std::mem::take(&mut b.route),
            };
            match b.queue.last() {
                None if !followed.ends() => {
                    b.mode = asked_order.mode;
                    b.route = asked_order.route;
                }
                Some(last) if !last.ends() => {
                    return Err(bad(format!(
                        "`queue`: the last order waiting for entity {id} (\"{}\") is a {} \
                         without an end, so nothing can wait behind it; send the order without \
                         `queue` to replace its orders, or take that one off with gm.waypoint",
                        entity.name,
                        order_word(last),
                    )));
                }
                _ if b.queue.len() >= MAX_QUEUED_ORDERS => {
                    return Err(bad(format!(
                        "`queue`: entity {id} (\"{}\") has {MAX_QUEUED_ORDERS} orders waiting \
                         already, the most a queue holds; send the order without `queue` to \
                         replace them",
                        entity.name
                    )));
                }
                _ => {
                    b.mode = followed.mode;
                    b.route = followed.route;
                    b.queue.push(asked_order);
                }
            }
        } else {
            b.queue.clear();
        }
        out.push(Planned {
            id,
            name: entity.name.clone(),
            mode: b.mode,
            route: b.route,
            path: b.path,
            queue: b.queue,
        });
    }
    Ok(out)
}

fn order(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let asked = asked(&edit.world, &p)?;
    let plans = planned(&edit.world, &asked)?;
    let mut ordered = Vec::new();
    let mut walked = false;
    for plan in plans {
        let id = plan.id;
        let entity = edit
            .world
            .entity_mut(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        let mut b: Behaviour = entity.behaviour().cloned().unwrap_or_default();
        b.mode = plan.mode;
        b.route = plan.route;
        b.path = plan.path;
        b.queue = plan.queue;
        walked |= b.path == WalkStyle::Nav && b.mode == BehaviourMode::Patrol;
        let waiting = (!b.queue.is_empty()).then(|| queue_json(&b.queue));
        let mut summary = json!({
            "id": id.0,
            "name": plan.name,
            "mode": b.mode.name(),
            "route": b.route,
            "path": b.path.name(),
        });
        if let (Some(waiting), Some(object)) = (waiting, summary.as_object_mut()) {
            object.insert("queue".into(), waiting);
        }
        entity.set_component(Component::Behaviour(b));
        if let Some(stance) = asked.stance {
            // The order is a tag: `stance:crouch`, `stance:prone`; `stand` takes it off.
            let had = entity.tags().to_vec();
            let mut tags = Tags {
                tags: had
                    .iter()
                    .filter(|t| !t.starts_with(STANCE_TAG_PREFIX) && *t != STAY_LOW_TAG)
                    .cloned()
                    .collect(),
            };
            if stance != "stand" {
                tags.tags.push(format!("{STANCE_TAG_PREFIX}{stance}"));
            }
            if asked.stay_low {
                tags.tags.push(STAY_LOW_TAG.into());
            }
            if tags.tags != had {
                entity.set_component(Component::Tags(tags));
            }
            if let Some(object) = summary.as_object_mut() {
                object.insert("stance".into(), json!(stance));
                if asked.stay_low {
                    object.insert("stay_low".into(), json!(true));
                }
            }
        }
        entity
            .validate()
            .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", plan.name)))?;
        ordered.push(summary);
    }
    // The ways over the mesh are planned once the running world took the order: the answer
    // then says what became of them.
    if walked {
        edit.after(describe_walks);
    }
    Ok(json!({"ordered": ordered}))
}

/// What an order is called by the one who gave it: a patrol of one point is a move.
pub(crate) fn order_word(order: &QueuedOrder) -> &'static str {
    order_named(order.mode, order.route.len())
}

/// [`order_word`] of an order known by its mode and how many points its route has: the one
/// mapping, for the orders that wait and for the order a character follows.
fn order_named(mode: BehaviourMode, route_len: usize) -> &'static str {
    match mode {
        BehaviourMode::Idle => "hold",
        BehaviourMode::Guard => "guard",
        BehaviourMode::Patrol if route_len == 1 => "move",
        BehaviourMode::Patrol => "patrol",
    }
}

/// The orders that wait, as answers list them: `[{order, route}]`.
pub(crate) fn queue_json(queue: &[QueuedOrder]) -> Value {
    Value::Array(
        queue
            .iter()
            .map(|q| json!({"order": order_word(q), "route": q.route}))
            .collect(),
    )
}

/// Adds `walk` to every ordered character that walks the mesh: what became of its way. While
/// editing nothing is planned yet (the ways are when the simulation starts).
fn describe_walks(result: &mut Value, session: &mut Session) {
    let Some(sim) = session.live() else {
        return;
    };
    let Some(ordered) = result.get_mut("ordered").and_then(Value::as_array_mut) else {
        return;
    };
    let world = sim.world();
    for entry in ordered {
        if entry.get("path").and_then(Value::as_str) != Some("nav") {
            continue;
        }
        let Some(id) = entry.get("id").and_then(Value::as_u64).map(EntityId) else {
            continue;
        };
        let Some(entity) = world.entity(id) else {
            continue;
        };
        entry["walk"] = match sim.walk(id) {
            Some(walk) => walk_json(walk),
            None => match no_walk_reason(session, entity) {
                Some(reason) => json!({"straight": true, "reason": reason}),
                None => json!({
                    "ok": false,
                    "reason": "no way was planned for it; gm.overview says more",
                }),
            },
        };
    }
}

/// A handed route of corners as the answers print it.
pub(crate) fn walk_json(walk: &Walk) -> Value {
    stretches_json(walk.stretches())
}

/// A planned route of corners as the answers print it ([`walk_json`] of a walk made of them):
/// whether every stretch has a way, how many stretches, corners and links, the length from
/// the first corner to the last of each stretch, and why a stretch has no way.
pub(crate) fn stretches_json(stretches: &[Stretch]) -> Value {
    let blocked = stretches.iter().find_map(|s| s.blocked.as_deref());
    let mut length_m = 0.0;
    for stretch in stretches {
        let mut previous: Option<[f64; 2]> = None;
        for &[x, z] in &stretch.corners {
            if let Some([px, pz]) = previous {
                let (dx, dz) = (x - px, z - pz);
                length_m += (dx * dx + dz * dz).sqrt();
            }
            previous = Some([x, z]);
        }
    }
    json!({
        "ok": blocked.is_none(),
        "stretches": stretches.len(),
        "corners": stretches.iter().map(|s| s.corners.len()).sum::<usize>(),
        "links": stretches.iter().map(|s| s.link_count()).sum::<usize>(),
        "length_m": round_mm(length_m),
        "reason": blocked,
    })
}

/// Why a character that asks for the mesh got no way: no ground to plan over, or a character
/// that is not an agent a mesh can be built for.
pub(crate) fn no_walk_reason(session: &Session, entity: &Entity) -> Option<String> {
    if standing_place(entity).is_none() {
        return Some(
            "the character stands beyond a million metres from the origin, where no place is; \
             it walks in a straight line"
                .to_owned(),
        );
    }
    if session.current_heights().is_none() {
        return Some(
            "the world has no ground to plan over (no terrain, or a heightmap without \
             samples yet), so the character walks in a straight line"
                .to_owned(),
        );
    }
    character_agent(entity).err().map(|e| {
        format!(
            "the character is not an agent a navigation mesh can be built for, so it walks \
             in a straight line: {e}"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::entity_walks;
    use serde_json::{Value, json};

    fn ok(s: &mut Session, c: &str, p: Value) -> Value {
        s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
    }

    /// A flat field of 256 m by day.
    fn field(name: &str) -> Session {
        let mut s = Session::new(World::new(name, 3));
        ok(
            &mut s,
            "terrain.set",
            json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
        );
        ok(
            &mut s,
            "environment.set",
            json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
        );
        s
    }

    fn add(s: &mut Session, name: &str, at: [f64; 2], components: Value) -> Value {
        ok(
            s,
            "entity.add",
            json!({"name": name, "at": at, "components": components}),
        )
    }

    /// A document with every kind of character `gm.sight` reads a field of (health, down, a
    /// launcher, tags with a team, a behaviour with a team and a stance, a character that is a
    /// shape too, a prefab's character child), every kind of thing it lists (a solid shape, one
    /// that blocks nothing, a zone, an interactable, a light, a prefab's shape child, an item in
    /// a slot) and what it leaves out (a plant, a road, water, tags only, an entity without a
    /// component, a container).
    fn mixed() -> Session {
        let mut s = field("mixed");
        add(&mut s, "Plain", [0.0, 0.0], json!([{"type": "character"}]));
        add(
            &mut s,
            "Hurt",
            [1.0, 0.0],
            json!([
                {"type": "character"},
                {"type": "health", "max": 100, "current": 0},
            ]),
        );
        add(
            &mut s,
            "Armed",
            [0.0, 10.0],
            json!([
                {"type": "character"},
                {"type": "health"},
                {"type": "launcher"},
                {"type": "tags", "tags": ["player", "team:blue"]},
            ]),
        );
        ok(
            &mut s,
            "entity.add",
            json!({"name": "Guard", "at": [0.0, -10.0], "rotation_y_deg": 180.0, "components": [
                {"type": "character"},
                {"type": "health"},
                {"type": "behaviour", "mode": "guard", "team": "red"},
                {"type": "tags", "tags": ["team:red", "stance:crouch"]},
            ]}),
        );
        add(
            &mut s,
            "Statue",
            [2.0, 0.0],
            json!([
                {"type": "character"},
                {"type": "shape", "kind": "box", "size": [1, 2, 1]},
            ]),
        );
        ok(
            &mut s,
            "prefab.add",
            json!({"id": "squad", "name": "Squad", "children": [
                {"name": "Trooper", "offset": [1.0, 0.0, 0.0], "components": [
                    {"type": "character"}]},
            ]}),
        );
        ok(
            &mut s,
            "prefab.spawn",
            json!({"prefab": "squad", "at": [10.0, 0.0]}),
        );
        add(
            &mut s,
            "Wall",
            [3.0, 0.0],
            json!([{"type": "shape", "kind": "box", "size": [1, 0.5, 1], "solid": true}]),
        );
        add(
            &mut s,
            "Mark",
            [-3.0, 0.0],
            json!([{"type": "shape", "kind": "sphere", "size": [0.5, 0.5, 0.5], "solid": false}]),
        );
        add(
            &mut s,
            "Yard",
            [20.0, 0.0],
            json!([{"type": "zone", "radius_m": 3.0}]),
        );
        add(
            &mut s,
            "Switch",
            [0.0, 0.5],
            json!([{"type": "interactable"}]),
        );
        add(&mut s, "Lamp", [0.0, 3.0], json!([{"type": "light"}]));
        add(
            &mut s,
            "Oak",
            [5.0, 5.0],
            json!([{"type": "plant", "species": "quercus-robur"}]),
        );
        add(
            &mut s,
            "Road",
            [0.0, 15.0],
            json!([{"type": "road", "points": [[-5.0, 0.0], [5.0, 0.0]]}]),
        );
        add(
            &mut s,
            "Pond",
            [-20.0, 0.0],
            json!([{"type": "water", "level_m": 0.3, "outline": [
                [-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]}]),
        );
        add(
            &mut s,
            "Sign",
            [30.0, 0.0],
            json!([{"type": "tags", "tags": ["sign"]}]),
        );
        add(&mut s, "Bare", [40.0, 0.0], json!([]));
        add(
            &mut s,
            "Chest",
            [-30.0, 0.0],
            json!([{"type": "container", "slots": [{"name": "in"}]}]),
        );
        ok(
            &mut s,
            "prefab.add",
            json!({"id": "torch", "name": "Torch", "components": [
                {"type": "item"},
                {"type": "shape", "kind": "cylinder", "size": [0.1, 0.4, 0.1]},
            ]}),
        );
        ok(
            &mut s,
            "inventory.spawn",
            json!({"prefab": "torch", "into": {"container": "Chest", "slot": "in"}}),
        );
        s
    }

    /// The car of `tests/it/seat_eye.rs`, with one seat: Low beside it and an enemy to the
    /// north.
    fn car() -> Session {
        let mut s = field("seat");
        ok(
            &mut s,
            "entity.add",
            json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
                {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
                {"type": "body"},
                {"type": "vehicle", "wheels": [
                    {"position": [-0.8, 0.0, -1.3], "steer": true},
                    {"position": [0.8, 0.0, -1.3], "steer": true},
                    {"position": [-0.8, 0.0, 1.3], "drive": true},
                    {"position": [0.8, 0.0, 1.3], "drive": true}],
                 "seats": [{"id": "low", "position": [-1.3, 0.1, -0.5],
                            "exit": [-2.6, 0.0, -0.5], "cushion": [-1.3, 0.15, -0.4]}],
                 "engine_force_n": 4000, "drag": 40},
            ]}),
        );
        add(
            &mut s,
            "Low",
            [-2.6, 19.5],
            json!([{"type": "character"}, {"type": "tags", "tags": ["team:blue"]}]),
        );
        add(
            &mut s,
            "Enemy",
            [0.0, 5.0],
            json!([{"type": "character"}, {"type": "tags", "tags": ["team:red"]}]),
        );
        s
    }

    /// The paths of the leaves where `a` and `b` differ, under `path`.
    fn leaves(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                for (key, value) in x {
                    match y.get(key) {
                        Some(other) => leaves(value, other, &format!("{path}{key}."), out),
                        None => out.push(format!("{path}{key}")),
                    }
                }
                for key in y.keys() {
                    if !x.contains_key(key) {
                        out.push(format!("{path}{key}"));
                    }
                }
            }
            (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
                for (i, (one, other)) in x.iter().zip(y).enumerate() {
                    leaves(one, other, &format!("{path}{i}."), out);
                }
            }
            _ if a == b => {}
            _ => out.push(path.trim_end_matches('.').to_owned()),
        }
    }

    /// The characters of the kept simulation of the document ([`Session::perception_world`])
    /// are those [`characters_of`] finds in the document: the same ids in the same order. What
    /// is given back is where the entities differ, field by field, each as `name (id): path`.
    fn characters_differ(session: &Session, what: &str) -> Vec<String> {
        let sim = session.perception_world().unwrap();
        let searched: Vec<&Entity> = characters_of(session).collect();
        let bodies: Vec<&Entity> = bodies_of(&sim).collect();
        assert!(!searched.is_empty(), "{what}: no character to compare");
        let ids = |list: &[&Entity]| list.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(
            ids(&bodies),
            ids(&searched),
            "{what}: the bodies of the simulation and a search of the document name other \
             characters, or in another order"
        );
        let mut differences = Vec::new();
        for (from_document, from_simulation) in searched.iter().zip(&bodies) {
            let mut paths = Vec::new();
            leaves(
                &json!(from_document),
                &json!(from_simulation),
                "",
                &mut paths,
            );
            for path in paths {
                differences.push(format!(
                    "{} ({}): {path}",
                    from_document.name, from_document.id.0
                ));
            }
        }
        differences
    }

    /// `id` and kind of everything a looker sees in `entities`, in their order.
    fn kinded<'a>(entities: impl Iterator<Item = &'a Entity>) -> Vec<(EntityId, &'static str)> {
        entities
            .filter_map(|e| thing_kind(e).map(|kind| (e.id, kind)))
            .collect()
    }

    /// The things of the kept simulation of the document ([`Session::perception_world`]) are
    /// what a search of the document gives, in id order and with the same kinds, and what a
    /// search of the simulation's own world gives; reading the characters and the things walks
    /// the world never; and the simulation is the one a host builds of the document and its
    /// ground. How many things there are.
    fn things_are_the_document_s(session: &Session, what: &str) -> usize {
        let sim = session.perception_world().unwrap();
        let listed = kinded(sim.things());
        assert!(!listed.is_empty(), "{what}: no thing to compare");
        assert_eq!(
            listed,
            kinded(session.document().entities()),
            "{what}: the things of the document and those the simulation lists differ"
        );
        assert_eq!(
            listed,
            kinded(sim.world().entities()),
            "{what}: what the simulation lists is not what a search of its world gives"
        );
        let characters = session
            .document()
            .entities()
            .filter(|e| e.character().is_some())
            .count();
        let before = entity_walks();
        let read = (bodies_of(&sim).count(), sim.things().count());
        assert_eq!(
            entity_walks() - before,
            0,
            "{what}: reading the characters and the things walked the world"
        );
        assert_eq!(read, (characters, listed.len()), "{what}: what was read");
        let fresh = Sim::with_ground(session.document().clone(), session.current_ground()).unwrap();
        assert_eq!(
            *fresh.world(),
            *sim.world(),
            "{what}: a host's build of the document is not the simulation the session keeps"
        );
        listed.len()
    }

    /// While editing, `gm.sight` reads the session's kept simulation of the document: its
    /// characters are what a search of the document gives, the same entities in the same order
    /// and field for field, and its things likewise with their kinds. So the answer is the one
    /// the search gave, on a document with every kind of each and on the example valley.
    #[test]
    fn the_kept_simulation_s_characters_and_things_are_the_document_s() {
        let differences = characters_differ(&mixed(), "the mixed document");
        assert!(differences.is_empty(), "{differences:#?}");
        things_are_the_document_s(&mixed(), "the mixed document");
        let valley = Session::new(crate::example_world());
        let differences = characters_differ(&valley, "the example valley");
        assert!(differences.is_empty(), "{differences:#?}");
        things_are_the_document_s(&valley, "the example valley");
        // An empty world: nothing of either.
        let empty = Session::new(World::new("empty", 1));
        let sim = empty.perception_world().unwrap();
        assert_eq!(bodies_of(&sim).count(), 0);
        assert_eq!(sim.things().count(), 0);
    }

    /// The kept simulation follows the document: after edits, after undo and after redo it is
    /// again what a search of the document gives.
    #[test]
    fn the_kept_simulation_follows_the_document() {
        let mut s = mixed();
        let first = things_are_the_document_s(&s, "before the edits");
        // A character moved, one that is a shape now, one gone and one added; a thing added
        // and one gone.
        ok(
            &mut s,
            "entity.set",
            json!({"id": "Plain", "position": [4.0, 0.0, 4.0]}),
        );
        ok(
            &mut s,
            "entity.set_component",
            json!({"id": "Plain", "component": {
                "type": "shape", "kind": "box", "size": [0.5, 1.8, 0.5]}}),
        );
        ok(&mut s, "entity.remove", json!({"id": "Hurt"}));
        add(
            &mut s,
            "Late",
            [0.0, 30.0],
            json!([{"type": "character"}, {"type": "health"}]),
        );
        add(&mut s, "Beacon", [0.0, -30.0], json!([{"type": "light"}]));
        ok(&mut s, "entity.remove", json!({"id": "Yard"}));
        let differences = characters_differ(&s, "after the edits");
        assert!(differences.is_empty(), "{differences:#?}");
        // A character that is a shape is a character still, so no thing came of it: the
        // beacon came and the yard went.
        let after = things_are_the_document_s(&s, "after the edits");
        assert_eq!(after, first);
        for _ in 0..6 {
            s.undo().unwrap();
        }
        let differences = characters_differ(&s, "after undo");
        assert!(differences.is_empty(), "{differences:#?}");
        assert_eq!(things_are_the_document_s(&s, "after undo"), first);
        for _ in 0..6 {
            s.redo().unwrap();
        }
        let differences = characters_differ(&s, "after redo");
        assert!(differences.is_empty(), "{differences:#?}");
        assert_eq!(things_are_the_document_s(&s, "after redo"), after);
    }

    /// A kept run leaves a character in a seat, and the document says so. The simulation built
    /// of that document takes the seat off the component (it is the run's, and the body is
    /// seated again from it) and is otherwise the document, field for field: where it stands
    /// and where it faces are the seat's in both.
    #[test]
    fn a_character_a_kept_run_left_seated_differs_in_the_seat_alone() {
        let mut s = car();
        ok(&mut s, "sim.start", json!({}));
        ok(&mut s, "sim.step", json!({"ticks": 30}));
        ok(
            &mut s,
            "vehicle.enter",
            json!({"entity": "Low", "vehicle": "Car", "seat": "low"}),
        );
        ok(&mut s, "sim.step", json!({"ticks": 30}));
        ok(&mut s, "sim.stop", json!({"keep": true}));
        let low = s.document().entities().find(|e| e.name == "Low").unwrap();
        assert!(
            low.character().unwrap().seated.is_some(),
            "seated in the document"
        );
        let differences = characters_differ(&s, "after a kept run");
        for difference in &differences {
            assert!(
                difference.ends_with(".seated"),
                "more differs than the seat the simulation takes: {differences:#?}"
            );
        }
        assert_eq!(differences.len(), 1, "{differences:#?}");
        things_are_the_document_s(&s, "after a kept run");
    }

    /// A generated field of 2 km by day: things of every kind scattered over it, a third of
    /// them in a village around the origin (walls among them, which hide what stands
    /// behind), signs a looker does not see, cubes with a body up in the air, and lookers
    /// with a view range from 3 m to 3 km and a field of view from 30 to 360 degrees, facing
    /// anywhere. The lookers, the things and the cubes, by id.
    fn generated(seed: u64, things: usize) -> (Session, Vec<u64>, Vec<u64>, Vec<u64>) {
        let mut s = Session::new(World::new("generated", seed));
        ok(
            &mut s,
            "terrain.set",
            json!({"kind": "flat", "size_m": 2048, "cell_m": 8}),
        );
        ok(
            &mut s,
            "environment.set",
            json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
        );
        let mut rng = gamecraft_math::Rng::new(seed);
        let place = |rng: &mut gamecraft_math::Rng, village: bool| {
            let half = if village { 60.0 } else { 900.0 };
            [rng.range(-half, half), 0.0, rng.range(-half, half)]
        };
        let id = |v: Value| v["id"].as_u64().unwrap();
        let mut listed = Vec::new();
        for i in 0..things {
            let at = place(&mut rng, i % 3 == 0);
            let components = match rng.below(8) {
                0 => json!([{"type": "tags", "tags": ["sign"]}]),
                1 | 2 => json!([{"type": "shape", "kind": "box", "solid": true,
                    "size": [rng.range(0.5, 6.0), rng.range(0.5, 4.0), rng.range(0.5, 6.0)]}]),
                3 => json!([{"type": "shape", "kind": "sphere", "size": [0.5, 0.5, 0.5],
                    "solid": false}]),
                4 | 5 => json!([{"type": "zone", "radius_m": 3.0}]),
                6 => json!([{"type": "interactable"}]),
                _ => json!([{"type": "light"}]),
            };
            listed.push(id(ok(
                &mut s,
                "entity.add",
                json!({"name": format!("Thing {i}"), "position": at, "components": components}),
            )));
        }
        let mut cubes = Vec::new();
        for i in 0..10 {
            let at = place(&mut rng, i % 2 == 0);
            cubes.push(id(ok(
                &mut s,
                "entity.add",
                json!({"name": format!("Cube {i}"),
                    "position": [at[0], rng.range(3.0, 25.0), at[2]],
                    "components": [
                        {"type": "shape", "kind": "box", "size": [1, 1, 1], "solid": true},
                        {"type": "body", "mass_kg": 10}]}),
            )));
        }
        let mut lookers = Vec::new();
        for i in 0..16 {
            let at = place(&mut rng, i % 2 == 0);
            let range = match i % 6 {
                0 => 3.0,
                1 => rng.range(5.0, 40.0),
                2 => rng.range(40.0, 150.0),
                3 => 300.0,
                4 => rng.range(300.0, 1200.0),
                _ => 3000.0,
            };
            let fov = if i % 4 == 0 {
                360.0
            } else {
                rng.range(30.0, 200.0)
            };
            lookers.push(id(ok(
                &mut s,
                "entity.add",
                json!({"name": format!("Looker {i}"), "position": at,
                    "rotation_y_deg": rng.range(0.0, 360.0),
                    "components": [
                        {"type": "character"},
                        {"type": "health"},
                        {"type": "behaviour", "mode": "guard", "team": "red",
                         "view_range_m": range, "fov_deg": fov}]}),
            )));
        }
        (s, lookers, listed, cubes)
    }

    /// The id of the entity a command just added.
    fn id_of_new(added: Value) -> u64 {
        added["id"].as_u64().unwrap()
    }

    /// For every looker still there: `gm.sight` is, as JSON, the answer that measures every
    /// thing of the simulation against the eye. How many things the answers list in all.
    fn the_answers_are_those_of_every_thing(s: &mut Session, lookers: &[u64], what: &str) -> usize {
        let mut seen = 0;
        for &from in lookers {
            if s.current_world().entity(EntityId(from)).is_none() {
                continue;
            }
            let p = json!({"from": from});
            let answer = ok(s, "gm.sight", p.clone());
            let every = sight_over(s, Params::new(p.as_object()), true)
                .unwrap_or_else(|e| panic!("{what}: looker {from}: {e}"));
            assert_eq!(
                answer, every,
                "{what}: looker {from}: the things around the eye and every thing give \
                 another answer"
            );
            seen += answer["entities"].as_array().unwrap().len();
        }
        seen
    }

    /// Changes `rounds` times a few things at random and compares the answers after each: a
    /// thing moved, by a step or across the field, removed, added; a sign that becomes a
    /// thing and a thing that stops being one (its component taken, or made a character); a
    /// looker moved and turned.
    fn changed_at_random(
        s: &mut Session,
        rng: &mut gamecraft_math::Rng,
        lookers: &[u64],
        things: &mut Vec<u64>,
        rounds: usize,
        what: &str,
    ) -> usize {
        let mut seen = 0;
        for round in 0..rounds {
            for _ in 0..1 + rng.below(3) {
                let at = things[rng.below(things.len() as u64) as usize];
                let Some(entity) = s.current_world().entity(EntityId(at)).cloned() else {
                    continue;
                };
                match rng.below(7) {
                    0 => {
                        let p = entity.position;
                        ok(
                            s,
                            "entity.set",
                            json!({"id": at, "position":
                            [p[0] + rng.range(-50.0, 50.0), p[1], p[2] + rng.range(-50.0, 50.0)]}),
                        );
                    }
                    1 => {
                        ok(
                            s,
                            "entity.set",
                            json!({"id": at, "position":
                            [rng.range(-900.0, 900.0), 0.0, rng.range(-900.0, 900.0)]}),
                        );
                    }
                    2 => {
                        ok(s, "entity.remove", json!({"id": at}));
                    }
                    3 => {
                        let new = ok(
                            s,
                            "entity.add",
                            json!({
                            "name": format!("{what} {round}"),
                            "position": [rng.range(-80.0, 80.0), 0.0, rng.range(-80.0, 80.0)],
                            "components": [{"type": "zone", "radius_m": 2.0}]}),
                        );
                        things.push(new["id"].as_u64().unwrap());
                    }
                    // A sign becomes a thing; a zone, a switch or a lamp stops being one.
                    4 => match thing_kind(&entity) {
                        None => {
                            ok(
                                s,
                                "entity.set_component",
                                json!({"id": at, "component":
                                {"type": "light"}}),
                            );
                        }
                        Some(kind) if kind != "shape" => {
                            ok(
                                s,
                                "entity.remove_component",
                                json!({"id": at, "type": kind}),
                            );
                        }
                        Some(_) => {}
                    },
                    // A thing made a character: a character from then on, no thing.
                    5 if thing_kind(&entity).is_some() => {
                        ok(
                            s,
                            "entity.set_component",
                            json!({"id": at, "component":
                            {"type": "character"}}),
                        );
                    }
                    _ => {
                        let who = lookers[rng.below(lookers.len() as u64) as usize];
                        if s.current_world().entity(EntityId(who)).is_some() {
                            ok(
                                s,
                                "entity.set",
                                json!({"id": who,
                                "position": [rng.range(-200.0, 200.0), 0.0, rng.range(-200.0, 200.0)],
                                "rotation_y_deg": rng.range(0.0, 360.0)}),
                            );
                        }
                    }
                }
            }
            seen += the_answers_are_those_of_every_thing(s, lookers, &format!("{what} {round}"));
        }
        seen
    }

    /// Equal answers (the oracle of the things by cell): on a generated world, for lookers
    /// with every range, `gm.sight` answers what it answered when it measured every thing of
    /// the simulation, as JSON: the same things in the same order with the same numbers.
    /// While editing and after edits; while playing, as the ticks move things (cubes that
    /// fall and are thrown across the field) with no take-over in between; and after
    /// commands on the running world (listed take-overs) that move things, remove and add
    /// them and make an entity a thing or stop it being one.
    #[test]
    fn the_answers_are_those_of_measuring_every_thing() {
        for seed in [11, 12] {
            let (mut s, lookers, mut things, cubes) = generated(seed, 260);
            let mut rng = gamecraft_math::Rng::new(seed ^ 0x5157);
            let mut seen = the_answers_are_those_of_every_thing(&mut s, &lookers, "the document");
            assert!(
                seen > 100,
                "the lookers see {seen} things in all: too few to tell"
            );
            seen += changed_at_random(&mut s, &mut rng, &lookers, &mut things, 6, "edit");
            ok(&mut s, "sim.start", json!({}));
            seen += the_answers_are_those_of_every_thing(&mut s, &lookers, "started");
            // The cubes are thrown: they cross the field while they fall.
            for cube in &cubes {
                ok(
                    &mut s,
                    "body.set_velocity",
                    json!({"entity": cube, "velocity_mps":
                    [rng.range(-40.0, 40.0), rng.range(0.0, 10.0), rng.range(-40.0, 40.0)]}),
                );
            }
            let before: Vec<[f64; 3]> = cubes
                .iter()
                .map(|id| s.current_world().entity(EntityId(*id)).unwrap().position)
                .collect();
            for round in 0..5 {
                ok(&mut s, "sim.step", json!({"ticks": 20}));
                seen += the_answers_are_those_of_every_thing(
                    &mut s,
                    &lookers,
                    &format!("after {round} rounds of ticks"),
                );
            }
            let moved = cubes
                .iter()
                .zip(&before)
                .filter(|(id, was)| {
                    horizontal(
                        s.current_world().entity(EntityId(**id)).unwrap().position,
                        **was,
                    ) > 32.0
                })
                .count();
            assert!(
                moved >= 5,
                "{moved} of the cubes crossed a cell while they fell"
            );
            // A thing the simulation moves with no take-over, from far outside the cells a
            // looker's range covers to right beside it: the watcher stands alone in a corner
            // of the field and sees 25 m all around. The cube put 4 m from it is the one thing
            // it sees, and gone again when the cube is put back.
            let watcher = id_of_new(ok(
                &mut s,
                "entity.add",
                json!({"name": "Watcher", "position": [980.0, 0.0, 980.0], "components": [
                    {"type": "character"},
                    {"type": "behaviour", "mode": "guard", "team": "red",
                     "view_range_m": 25.0, "fov_deg": 360.0}]}),
            ));
            let cube = cubes[0];
            let was = s.current_world().entity(EntityId(cube)).unwrap().position;
            assert!(horizontal(was, [980.0, 0.0, 980.0]) > 100.0, "{was:?}");
            let alone = the_answers_are_those_of_every_thing(&mut s, &[watcher], "alone");
            assert_eq!(alone, 0, "the watcher sees nothing in its corner");
            ok(
                &mut s,
                "body.teleport",
                json!({"entity": cube, "position": [984.0, 0.0, 980.0], "still": true}),
            );
            for (ticks, what) in [(0, "the cube put beside it"), (3, "and after ticks")] {
                if ticks > 0 {
                    ok(&mut s, "sim.step", json!({"ticks": ticks}));
                }
                let answer = ok(&mut s, "gm.sight", json!({"from": watcher}));
                assert_eq!(
                    answer["entities"].as_array().unwrap().len(),
                    1,
                    "{what}: {answer}"
                );
                assert_eq!(answer["entities"][0]["id"], json!(cube), "{what}: {answer}");
                the_answers_are_those_of_every_thing(&mut s, &[watcher], what);
            }
            ok(
                &mut s,
                "body.teleport",
                json!({"entity": cube, "position": was, "still": true}),
            );
            let back = the_answers_are_those_of_every_thing(&mut s, &[watcher], "put back");
            assert_eq!(back, 0, "the cube is back where it lay");
            // Commands on the running world, ticks in between.
            for round in 0..6 {
                seen += changed_at_random(&mut s, &mut rng, &lookers, &mut things, 1, "play");
                ok(&mut s, "sim.step", json!({"ticks": 5}));
                seen += the_answers_are_those_of_every_thing(
                    &mut s,
                    &lookers,
                    &format!("play {round}, after ticks"),
                );
            }
            ok(&mut s, "sim.stop", json!({}));
            seen += the_answers_are_those_of_every_thing(&mut s, &lookers, "stopped");
            assert!(seen > 2_000, "{seen}");
        }
    }
}
