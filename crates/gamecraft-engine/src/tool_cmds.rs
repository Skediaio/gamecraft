//! Tools (`docs/design/soil.md`, *Tools* and *Bodies that carry*): `tool.add`, `tool.set`
//! and `tool.remove`, which put the `tool` component on an entity with a rigid body, change it
//! or take it off (World commands: the component is document data, and from the next tick the
//! simulation digs with the edge, or fills and tips the body); and `tool.inspect`, a play
//! command that reads what the simulation makes of a tool while playing: where its edge is,
//! how deep its way lies, what it met, what it could push with, whether it is stalled, and
//! what it cut, carried, pushed, received and dumped in the last tick. `sim.state` lists the
//! same of every tool.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use crate::tool_sound::{TOOL_SOUND_PARAM_DOC, tool_sound_of};
use gamecraft_sim::{Sim, ToolRead};
use gamecraft_world::limits::{
    MAX_TOOLS, TOOL_BODY_TIP_DEG_DEFAULT, TOOL_CAPACITY_DEFAULT_M3, TOOL_CAPACITY_MAX_M3,
    TOOL_DUMP_DEG_DEFAULT, TOOL_DUMP_DEG_MAX, TOOL_EDGE_MAX_M, TOOL_EDGE_MIN_M, TOOL_WALL_MAX_M,
};
use gamecraft_world::{Component, EntityId, Tool, ToolKind, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Play(inspect),
    },
];

/// How `edge` is written and read: the two ends of the cutting edge.
const EDGE_DOC: &str = "The two ends of the cutting edge (a body's: of its tail, the line \
     its load leaves through), `[[x, y, z], [x, y, z]]`: metres \
     from the entity's base along its own axes (x right, y up, z back). They are 0.05 to 16 m \
     apart. The edge is the line that meets the ground: for a 1 m bucket whose edge runs \
     along the front of its bottom, [[-0.5, 0, -0.5], [0.5, 0, -0.5]]; for a 2.4 m truck \
     body whose tail is its rear end, [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]].";

/// The notation of a tool as `tool.inspect` and `sim.state` read it back
/// ([`tool_json`]), braces and all.
pub(crate) const TOOL_DOC: &str = "{entity, kind, edge, motion_mps, tilt_deg, depth_m, \
     resistance_n, capacity_n, held, stalled, stall_ticks, cut_m3, carried_m3, pushed_m3, \
     dumped_m3, spilled_m3, load_m3, capacity_m3, struck_m3, wall_m, slope_deg, presses_on, \
     received_m3?}";

/// The `tool` component as `tool.add` and `tool.set` hand it back: what is set, and `null`
/// for a default.
fn component_json(tool: &Tool) -> Value {
    let mut json = json!({
        "kind": tool.kind.name(),
        "edge": tool.edge,
        "capacity_m3": tool.capacity_m3,
        "dump_deg": if tool.kind.holds() && tool.dump_deg != tool.kind.default_dump_deg() {
            json!(tool.dump_deg)
        } else {
            Value::Null
        },
    });
    // The walls' height only where it is set: left out, it follows from the capacity and the
    // footprint, and an answer without it is the answer every world gave before.
    if let Some(wall) = tool.wall_m
        && let Some(map) = json.as_object_mut()
    {
        map.insert("wall_m".into(), json!(wall));
    }
    // The sound block only where it is set, the same.
    if let Some(sound) = tool.sound.as_ref()
        && let Some(map) = json.as_object_mut()
    {
        map.insert("sound".into(), json!(sound));
    }
    json
}

/// What the simulation makes of a tool, as the answers show it.
pub(crate) fn tool_json(read: &ToolRead) -> Value {
    let mut json = json!({
        "entity": read.entity.0,
        "kind": read.kind,
        "edge": read.edge,
        "motion_mps": read.motion_mps,
        "tilt_deg": read.tilt_deg,
        "depth_m": read.depth_m,
        "resistance_n": read.resistance_n,
        "capacity_n": read.capacity_n,
        "held": read.held,
        "stalled": read.stalled,
        "stall_ticks": read.stall_ticks,
        "cut_m3": read.cut_m3,
        "carried_m3": read.carried_m3,
        "pushed_m3": read.pushed_m3,
        "dumped_m3": read.dumped_m3,
        "spilled_m3": read.spilled_m3,
        "load_m3": read.load_m3,
        "capacity_m3": read.capacity_m3,
        "struck_m3": read.struck_m3,
        "wall_m": read.wall_m,
        "slope_deg": read.slope_deg,
        "presses_on": read.presses_on,
    });
    // What a body took in this tick, listed only while it took anything: an answer without
    // it is the answer every world without a body gave before.
    if read.received_m3 > 0.0
        && let Some(map) = json.as_object_mut()
    {
        map.insert("received_m3".into(), json!(read.received_m3));
    }
    json
}

/// The soil that left the tool of `entity` in the last tick, as `tool.inspect` shows it.
fn falls_json(sim: &Sim, entity: EntityId) -> Vec<Value> {
    sim.soil_falls()
        .iter()
        .filter(|fall| fall.entity == entity)
        .map(|fall| {
            json!({
                "how": fall.how.name(),
                "line": fall.line,
                "lands": fall.lands,
                "foot_m": fall.foot_m,
                "volume_m3": fall.volume_m3,
                "soil": fall.soil,
                "onto": fall.onto.map(|id| id.0),
            })
        })
        .collect()
}

/// Every tool of the running world as the last step left it, in id order
/// ([`Sim::tools`]).
pub(crate) fn tools_json(sim: &Sim) -> Vec<Value> {
    sim.tools().map(|read| tool_json(&read)).collect()
}

/// The entity `p` names, in the world of `world`.
fn entity_of(p: &Params<'_>, world: &World) -> Result<EntityId, CommandError> {
    p.entity_named("entity", world)?
        .ok_or_else(|| bad("missing `entity` (id or name)"))
}

/// `edge` as the parameters give it: a sentence naming the field for anything else.
fn edge_of(value: &Value) -> Result<[[f64; 3]; 2], CommandError> {
    let not = |what: &str| {
        bad(format!(
            "`edge` is {what}; give the two ends of the cutting edge as [[x, y, z], [x, y, \
             z]], metres from the entity's base along its own axes"
        ))
    };
    let Some(ends) = value.as_array().filter(|ends| ends.len() == 2) else {
        return Err(not("not two points"));
    };
    let mut edge = [[0.0; 3]; 2];
    for (end, point) in edge.iter_mut().zip(ends) {
        let Some(coords) = point.as_array().filter(|coords| coords.len() == 3) else {
            return Err(not("not two points of three numbers"));
        };
        for (to, from) in end.iter_mut().zip(coords) {
            let Some(number) = from.as_f64().filter(|number| number.is_finite()) else {
                return Err(not("not two points of three numbers"));
            };
            *to = number;
        }
    }
    Ok(edge)
}

/// The kind a command names with `kind`: a sentence naming the field for any other word.
fn kind_of(word: &str) -> Result<ToolKind, CommandError> {
    ToolKind::named(word).ok_or_else(|| {
        bad(format!(
            "`kind` must be \"bucket\", \"blade\" or \"body\", not `{word}`"
        ))
    })
}

/// The edge in range, as the document would refuse it ([`Tool::validate`]), said here before
/// anything changes.
fn edge_in_range(tool: &Tool) -> Result<(), CommandError> {
    let length = tool.length_m();
    if !length.is_finite() || !(TOOL_EDGE_MIN_M..=TOOL_EDGE_MAX_M).contains(&length) {
        let nearest = length.clamp(TOOL_EDGE_MIN_M, TOOL_EDGE_MAX_M);
        return Err(bad(format!(
            "`edge`: its two ends are {length} m apart, and must be {TOOL_EDGE_MIN_M} to \
             {TOOL_EDGE_MAX_M} m apart; the nearest is {nearest} m, as [[-0.5, 0, -0.5], \
             [0.5, 0, -0.5]] for a 1 m bucket"
        )));
    }
    Ok(())
}

fn add_spec() -> CommandSpec {
    spec(
        "tool.add",
        "Add Tool",
        &format!(
            "Puts a `tool` component on the entity: the cutting edge its rigid body digs \
             ground with while the world plays (design/soil.md, *Tools*), or the tail of a \
             body that carries soil (*Bodies that carry*). A `bucket` holds \
             what it cuts, up to `capacity_m3`, and lets its load go when it tilts past \
             `dump_deg`; a `blade` sets what it cuts down ahead of itself, as a ridge; a \
             `body` cuts nothing: a bucket that dumps over its footprint fills it, up to \
             `capacity_m3`, and tipped past `dump_deg` with the tail down, or pressed toward \
             its tail down a slope past its soil's angle of repose, it lets its load out \
             through the tail; its walls hold `wall_m` above its floor (left out, as high as \
             they hold `capacity_m3` level), and what the load carries above them spills over \
             the edge it presses on most once the soil's slope that way (the floor's tilt and \
             a lateral acceleration together) passes the soil's angle of repose. Its body \
             weighs what it holds. Each \
             tick the ground under a cutting edge's way is cut down to the edge while the tool can \
             push with more than the ground resists (read from the limits of the joints' \
             drives its chain hangs from); past that the tool is stalled and nothing is cut: \
             rock stalls a bucket that sand lets through. A field left out keeps what the \
             component had, else its default. The entity must have a `body`: a tool digs or \
             carries with it. Refused for an edge out of range, a capacity, dump angle or wall \
             height out of range, a capacity, dump angle or wall height on a blade, a `sound` \
             block that is not the component's (naming the field all the way down, as \
             `sound.cut[0].file`), and beyond {} tools in a world, naming the field, the \
             entity and the limit. While a simulation runs the command acts on the \
             running world: the simulation takes the tool over from the next tick. What the \
             tool meets is in `tool.inspect` and in `sim.state`'s `tools`.",
            MAX_TOOLS
        ),
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("edge", T::Array, EDGE_DOC).required(),
            param(
                "kind",
                T::String,
                "`bucket` (left out: the default), `blade` or `body`.",
            ),
            param(
                "capacity_m3",
                T::Number,
                &format!(
                    "What a bucket or a body holds, cubic metres, above 0 and at most \
                     {TOOL_CAPACITY_MAX_M3}; left out, what the component had, else \
                     {TOOL_CAPACITY_DEFAULT_M3}. Past it the edge pushes what it meets \
                     ahead, as a blade does, and what a bucket dumps over a body falls beside \
                     it. A blade holds nothing: give it none."
                ),
            )
            .unit("m3"),
            param(
                "dump_deg",
                T::Number,
                &format!(
                    "How far a bucket tilts before it lets its load go, or a body before it \
                     tips its load out through its tail: the angle between its own up and the \
                     world's, above 0 and at most {TOOL_DUMP_DEG_MAX}; left out, what the \
                     component had, else {TOOL_DUMP_DEG_DEFAULT} for a bucket and \
                     {TOOL_BODY_TIP_DEG_DEFAULT} for a body. A bucket empties over half a \
                     second, under its opening; a body over a second, beyond its tail; both \
                     land as a heap at the soil's angle of repose. A blade sets down without \
                     tilting: give it none."
                ),
            )
            .unit("deg"),
            param(
                "wall_m",
                T::Number,
                &format!(
                    "How high the walls of a bucket or a body stand above its floor, metres, \
                     above 0 and at most {TOOL_WALL_MAX_M}; left out, what the component had, \
                     else the height at which they hold `capacity_m3` when the load lies \
                     level, over the entity's footprint. What the load carries above the \
                     walls is a heap: once the soil's slope toward a side (the floor's tilt \
                     and a lateral acceleration together) passes the soil's angle of repose, \
                     the heap spills over that side, beside the tool. A blade holds nothing: \
                     give it none."
                ),
            )
            .unit("m"),
            param("sound", T::Object, TOOL_SOUND_PARAM_DOC),
        ],
        "{entity, tool: {kind, edge, capacity_m3: number | null, dump_deg: number | null, \
         wall_m?: number, sound?: {cut?, dump?, spill?, scrape?}}}: the component as it is now \
         (null: the default; `wall_m` and `sound` only where they are set)",
        json!({"entity": "Crate", "edge": [[-0.5, 0, -0.5], [0.5, 0, -0.5]], "capacity_m3": 0.5}),
    )
}

/// What the parameters change in a tool: `edge` when given, then the kind, then what the
/// kind's own fields say; the document's own refusals for the rest.
fn changed(p: &Params<'_>, was: Option<&Tool>) -> Result<Tool, CommandError> {
    let mut tool = was.cloned().unwrap_or_else(|| Tool::bucket([[0.0; 3]; 2]));
    if let Some(value) = p.value("edge") {
        tool.edge = edge_of(value)?;
    }
    let was_kind = tool.kind;
    let was_dump_deg = tool.dump_deg;
    if let Some(word) = p.str("kind")? {
        tool.kind = kind_of(word)?;
    }
    if let Some(capacity) = p.f64("capacity_m3")? {
        if !tool.kind.holds() {
            return Err(bad(
                "`capacity_m3` is for a bucket or a body (kind \"bucket\" or \"body\"): a blade \
                 holds nothing, it sets down what it cuts ahead of it",
            ));
        }
        tool.capacity_m3 = Some(capacity);
    } else if !tool.kind.holds() {
        tool.capacity_m3 = None;
    }
    if let Some(dump_deg) = p.f64("dump_deg")? {
        if !tool.kind.holds() {
            return Err(bad(
                "`dump_deg` is for a bucket or a body (kind \"bucket\" or \"body\"): a blade sets \
                 down what it cuts without tilting",
            ));
        }
        tool.dump_deg = dump_deg;
    } else if !tool.kind.holds() {
        tool.dump_deg = TOOL_DUMP_DEG_DEFAULT;
    } else if tool.kind != was_kind && was_dump_deg == was_kind.default_dump_deg() {
        // A kind's default angle is not another's: a bucket at 100 made a body tips at 35.
        tool.dump_deg = tool.kind.default_dump_deg();
    }
    if let Some(wall) = p.f64("wall_m")? {
        if !tool.kind.holds() {
            return Err(bad(
                "`wall_m` is for a bucket or a body (kind \"bucket\" or \"body\"): a blade holds \
                 nothing, it sets down what it cuts ahead of it",
            ));
        }
        tool.wall_m = Some(wall);
    } else if !tool.kind.holds() {
        tool.wall_m = None;
    }
    if p.is_null("sound") {
        tool.sound = None;
    } else if let Some(given) = p.value("sound") {
        tool.sound = Some(tool_sound_of(given)?);
    }
    edge_in_range(&tool)?;
    if let Some(capacity) = tool.capacity_m3
        && !(capacity.is_finite() && capacity > 0.0 && capacity <= TOOL_CAPACITY_MAX_M3)
    {
        return Err(bad(format!(
            "`capacity_m3` is {capacity}; it must be above 0 and at most \
             {TOOL_CAPACITY_MAX_M3} cubic metres; the nearest is {}; left out, a bucket or a \
             body holds {TOOL_CAPACITY_DEFAULT_M3}",
            if capacity.is_finite() {
                capacity.clamp(f64::MIN_POSITIVE, TOOL_CAPACITY_MAX_M3)
            } else {
                TOOL_CAPACITY_DEFAULT_M3
            }
        )));
    }
    if let Some(wall) = tool.wall_m
        && !(wall.is_finite() && wall > 0.0 && wall <= TOOL_WALL_MAX_M)
    {
        return Err(bad(format!(
            "`wall_m` is {wall}; it must be above 0 and at most {TOOL_WALL_MAX_M} metres; the \
             nearest is {}; left out, the walls stand as high as they hold \
             {TOOL_CAPACITY_DEFAULT_M3} cubic metres level, over the entity's footprint",
            if wall.is_finite() {
                wall.clamp(f64::MIN_POSITIVE, TOOL_WALL_MAX_M)
            } else {
                TOOL_CAPACITY_DEFAULT_M3
            }
        )));
    }
    if tool.kind.holds()
        && !(tool.dump_deg.is_finite() && tool.dump_deg > 0.0 && tool.dump_deg <= TOOL_DUMP_DEG_MAX)
    {
        return Err(bad(format!(
            "`dump_deg` is {}; it must be above 0 and at most {TOOL_DUMP_DEG_MAX} degrees; the \
             nearest is {}; left out, a bucket dumps past {TOOL_DUMP_DEG_DEFAULT} and a body \
             tips its load out past {TOOL_BODY_TIP_DEG_DEFAULT}",
            tool.dump_deg,
            if tool.dump_deg.is_finite() {
                tool.dump_deg.clamp(f64::MIN_POSITIVE, TOOL_DUMP_DEG_MAX)
            } else {
                TOOL_DUMP_DEG_DEFAULT
            }
        )));
    }
    Ok(tool)
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    if p.value("edge").is_none() {
        return Err(bad(
            "missing `edge`: give the two ends of the cutting edge as [[x, y, z], [x, y, \
             z]], metres from the entity's base along its own axes",
        ));
    }
    let was = edit.world.entity(id).and_then(|e| e.tool());
    let tool = changed(&p, was)?;
    if was.is_none() {
        // The document counts its tools; said here with the entity's name, before anything
        // changes.
        let count = edit
            .world
            .entities()
            .filter(|entity| entity.tool().is_some())
            .count();
        if count >= MAX_TOOLS {
            return Err(failed(format!(
                "the world holds at most {MAX_TOOLS} tools; one more on entity {id} is refused"
            )));
        }
    }
    edit.world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id} in the world")))?
        .set_component(Component::Tool(tool.clone()));
    Ok(json!({
        "entity": id.0,
        "tool": component_json(&tool),
    }))
}

fn set_spec() -> CommandSpec {
    spec(
        "tool.set",
        "Set Tool",
        "Changes the `tool` component of the entity: each field given replaces what the \
         component had, and one left out keeps it (a capacity or a dump angle on a blade is \
         refused; making a bucket a blade takes all three off; a kind changed with `dump_deg` left \
         out takes the new kind's default where the old one stood at its own: a bucket at 100 \
         made a body tips at 35); `sound` the whole block (null takes one away). Refused for an \
         entity without a tool: `tool.add` gives it one. The refusals of `tool.add` apply, \
         naming the field. While a simulation runs the command acts on the running world.",
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("edge", T::Array, EDGE_DOC),
            param(
                "kind",
                T::String,
                "`bucket`, `blade` or `body`; left out, what the component had.",
            ),
            param(
                "capacity_m3",
                T::Number,
                &format!(
                    "What a bucket or a body holds, cubic metres, above 0 and at most \
                     {TOOL_CAPACITY_MAX_M3}; left out, what the component had."
                ),
            )
            .unit("m3"),
            param(
                "dump_deg",
                T::Number,
                &format!(
                    "How far a bucket tilts before it dumps, or a body before it tips its \
                     load out, above 0 and at most \
                     {TOOL_DUMP_DEG_MAX}; left out, what the component had."
                ),
            )
            .unit("deg"),
            param(
                "wall_m",
                T::Number,
                &format!(
                    "How high the walls of a bucket or a body stand above its floor, metres, \
                     above 0 and at most {TOOL_WALL_MAX_M}; left out, what the component had."
                ),
            )
            .unit("m"),
            param("sound", T::Object, TOOL_SOUND_PARAM_DOC),
        ],
        "{entity, tool: {kind, edge, capacity_m3: number | null, dump_deg: number | null, \
         wall_m?: number, sound?: {cut?, dump?, spill?, scrape?}}}: the component as it is now \
         (`sound` only where it is set)",
        json!({"entity": "Crate", "capacity_m3": 0.25}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let was = edit
        .world
        .entity(id)
        .and_then(|e| e.tool())
        .ok_or_else(|| failed(format!("entity {id} has no tool; `tool.add` gives it one")))?
        .clone();
    if p.value("edge").is_none()
        && p.str("kind")?.is_none()
        && p.f64("capacity_m3")?.is_none()
        && p.f64("dump_deg")?.is_none()
        && p.f64("wall_m")?.is_none()
        && p.value("sound").is_none()
        && !p.is_null("sound")
    {
        return Err(bad(
            "give `edge`, `kind`, `capacity_m3`, `dump_deg`, `wall_m` or `sound`; all left out \
             change nothing",
        ));
    }
    let tool = changed(&p, Some(&was))?;
    edit.world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id} in the world")))?
        .set_component(Component::Tool(tool.clone()));
    Ok(json!({
        "entity": id.0,
        "tool": component_json(&tool),
    }))
}

fn remove_spec() -> CommandSpec {
    spec(
        "tool.remove",
        "Remove Tool",
        "Takes the `tool` component off the entity: its edge no longer digs, and what it \
         held stays as its `load` (soil.put with `from` sets it down). Taking it off an \
         entity that has none changes nothing.",
        vec![param("entity", T::Entity, "The entity: its id or name.").required()],
        "{entity, removed}",
        json!({"entity": "Crate"}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = entity_of(&p, &edit.world)?;
    let removed = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id} in the world")))?
        .remove_component("tool")
        .is_some();
    Ok(json!({"entity": id.0, "removed": removed}))
}

fn inspect_spec() -> CommandSpec {
    spec(
        "tool.inspect",
        "Inspect Tool",
        "Reads the tool of the entity as the last step left it, while a simulation runs: \
         where its edge is (world coordinates), how it moves and how far it is \
         tilted, how deep its way lies below the ground (`depth_m`), what it met \
         (`resistance_n`: the soil's cut resistance over the edge by that depth), what its \
         chain could push with (`capacity_n`; null when nothing actuated moves it), whether \
         the ground held it and whether it is stalled, and what it cut, carried, pushed, \
         received (`received_m3`: a body, only while it took soil in) and dumped in the last \
         tick, with what it holds (`load_m3`) and can hold \
         (`capacity_m3`), and, of a bucket or a body, what its walls hold level (`struck_m3`) \
         and how high they stand (`wall_m`), the slope its load presses down (`slope_deg`: the \
         floor's tilt and a lateral acceleration together), the side it presses on most \
         (`presses_on`: tail, front, left or right) and what went over a wall that tick \
         (`spilled_m3`). A body cuts nothing: its depth, resistance and cuts are 0. Before \
         the first step it has cut nothing and holds what the \
         document gives it. `sim.state` lists every tool the same way. While soil leaves it, \
         `falls` says how much, over which line, where it lands and which soil: [{how: dump, \
         beside, spill or push, line, lands, foot_m, volume_m3, soil, onto}].",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity with the tool: its id or name.",
            )
            .required(),
        ],
        TOOL_DOC,
        json!({"entity": "Crate"}),
    )
    .play()
}

fn inspect(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live_mut()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))?;
    let id = entity_of(&p, sim.world())?;
    let read = sim
        .tool(id)
        .ok_or_else(|| failed(format!("entity {id} has no tool")))?;
    let mut json = tool_json(&read);
    // What left it this tick, listed only while something does.
    let falls = falls_json(sim, id);
    if !falls.is_empty()
        && let Some(map) = json.as_object_mut()
    {
        map.insert("falls".into(), json!(falls));
    }
    Ok(json)
}
