//! Tools (`docs/design/soil.md`, *Tools*): `tool.add`, `tool.set` and `tool.remove`, which
//! put the `tool` component on an entity with a rigid body, change it or take it off (World
//! commands: the component is document data, and from the next tick the simulation digs with
//! the edge); and `tool.inspect`, a play command that reads what the simulation makes of a
//! tool while playing: where its edge is, how deep its way lies, what it met, what it could
//! push with, whether it is stalled, and what it cut, carried, pushed and dumped in the last
//! tick. `sim.state` lists the same of every tool.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::{Sim, ToolRead};
use gamecraft_world::limits::{
    MAX_TOOLS, TOOL_CAPACITY_DEFAULT_M3, TOOL_CAPACITY_MAX_M3, TOOL_DUMP_DEG_DEFAULT,
    TOOL_DUMP_DEG_MAX, TOOL_EDGE_MAX_M, TOOL_EDGE_MIN_M,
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
const EDGE_DOC: &str = "The two ends of the cutting edge, `[[x, y, z], [x, y, z]]`: metres \
     from the entity's base along its own axes (x right, y up, z back). They are 0.05 to 16 m \
     apart. The edge is the line that meets the ground: for a 1 m bucket whose edge runs \
     along the front of its bottom, [[-0.5, 0, -0.5], [0.5, 0, -0.5]].";

/// The notation of a tool as `tool.inspect` and `sim.state` read it back
/// ([`tool_json`]), braces and all.
pub(crate) const TOOL_DOC: &str = "{entity, kind, edge, motion_mps, tilt_deg, depth_m, \
     resistance_n, capacity_n, held, stalled, stall_ticks, cut_m3, carried_m3, pushed_m3, \
     dumped_m3, load_m3, capacity_m3}";

/// The `tool` component as `tool.add` and `tool.set` hand it back: what is set, and `null`
/// for a default.
fn component_json(tool: &Tool) -> Value {
    json!({
        "kind": tool.kind.name(),
        "edge": tool.edge,
        "capacity_m3": tool.capacity_m3,
        "dump_deg": if tool.kind.holds() && tool.dump_deg != TOOL_DUMP_DEG_DEFAULT {
            json!(tool.dump_deg)
        } else {
            Value::Null
        },
    })
}

/// What the simulation makes of a tool, as the answers show it.
pub(crate) fn tool_json(read: &ToolRead) -> Value {
    json!({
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
        "load_m3": read.load_m3,
        "capacity_m3": read.capacity_m3,
    })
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
    ToolKind::NAMES
        .iter()
        .zip([ToolKind::Bucket, ToolKind::Blade])
        .find_map(|(name, kind)| (*name == word).then_some(kind))
        .ok_or_else(|| {
            bad(format!(
                "`kind` must be \"bucket\" or \"blade\", not `{word}`"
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
             ground with while the world plays (design/soil.md, *Tools*). A `bucket` holds \
             what it cuts, up to `capacity_m3`, and lets its load go when it tilts past \
             `dump_deg`; a `blade` sets what it cuts down ahead of itself, as a ridge. Each \
             tick the ground under the edge's way is cut down to the edge while the tool can \
             push with more than the ground resists (read from the limits of the joints' \
             drives its chain hangs from); past that the tool is stalled and nothing is cut: \
             rock stalls a bucket that sand lets through. A field left out keeps what the \
             component had, else its default. The entity must have a `body`: a tool digs with \
             it. Refused for an edge out of range, a capacity or dump angle out of range, a \
             capacity or dump angle on a blade, and beyond {} tools in a world, naming the \
             field, the entity and the limit. While a simulation runs the command acts on the \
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
                "`bucket` (left out: the default) or `blade`.",
            ),
            param(
                "capacity_m3",
                T::Number,
                &format!(
                    "What a bucket holds, cubic metres, above 0 and at most \
                     {TOOL_CAPACITY_MAX_M3}; left out, what the component had, else \
                     {TOOL_CAPACITY_DEFAULT_M3}. A full bucket digs no more: what its edge \
                     and body still make room for is set down beside its way. A blade holds \
                     nothing: give it none."
                ),
            )
            .unit("m3"),
            param(
                "dump_deg",
                T::Number,
                &format!(
                    "How far a bucket tilts before it lets its load go: the angle between its \
                     own up and the world's, above 0 and at most {TOOL_DUMP_DEG_MAX}; left \
                     out, what the component had, else {TOOL_DUMP_DEG_DEFAULT}. It empties \
                     over half a second, under its opening. A blade sets down without \
                     tilting: give it none."
                ),
            )
            .unit("deg"),
        ],
        "{entity, tool: {kind, edge, capacity_m3: number | null, dump_deg: number | null}}: the \
         component as it is now (null: the default)",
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
    if let Some(word) = p.str("kind")? {
        tool.kind = kind_of(word)?;
    }
    if let Some(capacity) = p.f64("capacity_m3")? {
        if !tool.kind.holds() {
            return Err(bad(
                "`capacity_m3` is for a bucket (kind \"bucket\"): a blade holds nothing, it \
                 sets down what it cuts ahead of it",
            ));
        }
        tool.capacity_m3 = Some(capacity);
    } else if !tool.kind.holds() {
        tool.capacity_m3 = None;
    }
    if let Some(dump_deg) = p.f64("dump_deg")? {
        if !tool.kind.holds() {
            return Err(bad(
                "`dump_deg` is for a bucket (kind \"bucket\"): a blade sets down what it cuts \
                 without tilting",
            ));
        }
        tool.dump_deg = dump_deg;
    } else if !tool.kind.holds() {
        tool.dump_deg = TOOL_DUMP_DEG_DEFAULT;
    }
    edge_in_range(&tool)?;
    if let Some(capacity) = tool.capacity_m3
        && !(capacity.is_finite() && capacity > 0.0 && capacity <= TOOL_CAPACITY_MAX_M3)
    {
        return Err(bad(format!(
            "`capacity_m3` is {capacity}; it must be above 0 and at most \
             {TOOL_CAPACITY_MAX_M3} cubic metres; the nearest is {}; left out, a bucket holds \
             {TOOL_CAPACITY_DEFAULT_M3}",
            if capacity.is_finite() {
                capacity.clamp(f64::MIN_POSITIVE, TOOL_CAPACITY_MAX_M3)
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
             nearest is {}; left out, a bucket dumps past {TOOL_DUMP_DEG_DEFAULT}",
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
         refused; making a bucket a blade takes both off). Refused for an entity without a \
         tool: `tool.add` gives it one. The refusals of `tool.add` apply, naming the field. \
         While a simulation runs the command acts on the running world.",
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param("edge", T::Array, EDGE_DOC),
            param(
                "kind",
                T::String,
                "`bucket` or `blade`; left out, what the component had.",
            ),
            param(
                "capacity_m3",
                T::Number,
                &format!(
                    "What a bucket holds, cubic metres, above 0 and at most \
                     {TOOL_CAPACITY_MAX_M3}; left out, what the component had."
                ),
            )
            .unit("m3"),
            param(
                "dump_deg",
                T::Number,
                &format!(
                    "How far a bucket tilts before it dumps, above 0 and at most \
                     {TOOL_DUMP_DEG_MAX}; left out, what the component had."
                ),
            )
            .unit("deg"),
        ],
        "{entity, tool: {kind, edge, capacity_m3: number | null, dump_deg: number | null}}: the \
         component as it is now",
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
    {
        return Err(bad(
            "give `edge`, `kind`, `capacity_m3` or `dump_deg`; all left out change nothing",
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
         where its cutting edge is (world coordinates), how it moves and how far it is \
         tilted, how deep its way lies below the ground (`depth_m`), what it met \
         (`resistance_n`: the soil's cut resistance over the edge by that depth), what its \
         chain could push with (`capacity_n`; null when nothing actuated moves it), whether \
         the ground held it and whether it is stalled, and what it cut, carried, pushed and \
         dumped in the last tick, with what it holds (`load_m3`) and can hold \
         (`capacity_m3`). Before the first step it has cut nothing and holds what the \
         document gives it. `sim.state` lists every tool the same way.",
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
    Ok(tool_json(&read))
}
