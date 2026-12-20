//! The collision layers of a world (`docs/design/physics.md`, *Layers*) and the queries that
//! ask the physics of a running world (*Queries*): `physics.set` names the layers
//! ([`gamecraft_world::Layers`]; a `collision` component puts an entity on one), and
//! `query.shape_cast`, `query.overlap` and `query.contacts` ask the library's own colliders
//! through [`gamecraft_sim`]: what a swept shape meets first, what a placed shape overlaps,
//! and what touches a body. They need a running simulation (`sim.start`): the colliders exist
//! while the physics does. `query.raycast` (in `geometry_cmds`) works everywhere, and reaches
//! bodies and characters through the same physics while one runs.

use crate::error::{CommandError, bad, failed};
use crate::geometry_cmds::layers_of;
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_sim::{Met, Probe};
use gamecraft_world::{DEFAULT_LAYER, Layers, LooseItems, MAX_LAYERS};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: shape_cast_spec,
        handler: Handler::Play(shape_cast),
    },
    Registration {
        spec: overlap_spec,
        handler: Handler::Play(overlap),
    },
    Registration {
        spec: contacts_spec,
        handler: Handler::Play(contacts),
    },
];

/// The notation of a shape in the answers' docs: a box by its half extents, a sphere or an
/// upright capsule by its radius (and half the length of its axis segment).
const SHAPE_DOC: &str = "{kind: \"box\", half: [x, y, z]} | {kind: \"sphere\", radius} | {kind: \
    \"capsule\", radius, half_height}, metres";

/// What a missing value is called in an error sentence.
fn nothing(value: Option<&Value>) -> String {
    value.map_or_else(|| "nothing".to_string(), crate::spec::kind_of)
}

/// The layers of a world as the answers show them: every layer by bit, `default` first.
pub(crate) fn layers_json(world: &gamecraft_world::World) -> Value {
    json!(gamecraft_world::LayerTable::of(world).names())
}

/// What a `shape` parameter names: `{kind: "box", half: [x, y, z]}`, `{kind: "sphere",
/// radius}` or `{kind: "capsule", radius, half_height}`, in metres. An error names the field.
pub(crate) fn probe_of(p: &Params<'_>) -> Result<Probe, CommandError> {
    let Some(value) = p.value("shape") else {
        return Err(bad("missing `shape`"));
    };
    let Some(object) = value.as_object() else {
        return Err(bad(format!(
            "`shape` must be an object such as {SHAPE_DOC}; got {}",
            crate::spec::kind_of(value)
        )));
    };
    let (kind, sizes): (&str, &[&str]) = match object.get("kind").and_then(Value::as_str) {
        Some("box") => ("box", &["half"]),
        Some("sphere") => ("sphere", &["radius"]),
        Some("capsule") => ("capsule", &["radius", "half_height"]),
        _ => {
            return Err(bad(format!(
                "`shape.kind` must be \"box\", \"sphere\" or \"capsule\"; got {}",
                nothing(object.get("kind"))
            )));
        }
    };
    let mut seen: Vec<&str> = Vec::new();
    for key in object.keys() {
        if key != "kind" && !sizes.contains(&key.as_str()) {
            return Err(bad(format!(
                "`shape` of a {kind} takes {} only; it also has `{key}`",
                sizes.join(" and ")
            )));
        }
        if key != "kind" {
            seen.push(key);
        }
    }
    for wanted in sizes {
        if !seen.contains(wanted) {
            return Err(bad(format!("`shape` of a {kind} needs `{wanted}`")));
        }
    }
    let length = |name: &str| -> Result<f64, CommandError> {
        object
            .get(name)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| {
                bad(format!(
                    "`shape.{name}` must be a number of metres above 0; got {}",
                    nothing(object.get(name))
                ))
            })
    };
    match kind {
        "box" => {
            let Some(half) = object.get("half").and_then(Value::as_array) else {
                return Err(bad(format!(
                    "`shape.half` must be [x, y, z] of metres above 0; got {}",
                    nothing(object.get("half"))
                )));
            };
            let mut half_m = [0.0; 3];
            for (slot, item) in half_m.iter_mut().zip(half.iter().take(4)) {
                *slot = item
                    .as_f64()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .ok_or_else(|| {
                        bad(format!(
                            "`shape.half` must be [x, y, z] of metres above 0; got {}",
                            crate::spec::kind_of(item)
                        ))
                    })?;
            }
            if half.len() != 3 {
                return Err(bad(format!(
                    "`shape.half` must be [x, y, z], three numbers; got {}",
                    half.len()
                )));
            }
            Ok(Probe::Box { half: half_m })
        }
        "sphere" => Ok(Probe::Ball {
            radius: length("radius")?,
        }),
        _ => Ok(Probe::Capsule {
            radius: length("radius")?,
            half_height: length("half_height")?,
        }),
    }
}

/// The `rotation` of a query's shape: a unit quaternion `(x, y, z, w)`, no rotation when
/// left out. An error names the parameter for four numbers that are not of length 1.
pub(crate) fn rotation_of(p: &Params<'_>) -> Result<[f64; 4], CommandError> {
    let Some(value) = p.value("rotation") else {
        return Ok([0.0, 0.0, 0.0, 1.0]);
    };
    let Some(list) = value.as_array() else {
        return Err(bad(format!(
            "`rotation` must be [x, y, z, w], a unit quaternion such as [0, 0, 0, 1] for no \
             rotation; got {}",
            crate::spec::kind_of(value)
        )));
    };
    let mut q = [0.0; 4];
    for (slot, item) in q.iter_mut().zip(list.iter()) {
        *slot = item.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
            bad(format!(
                "`rotation` must be four numbers [x, y, z, w]; got {}",
                crate::spec::kind_of(item)
            ))
        })?;
    }
    if list.len() != 4 {
        return Err(bad(format!(
            "`rotation` must be four numbers [x, y, z, w]; got {}",
            list.len()
        )));
    }
    let norm: f64 = q.into_iter().map(|v| v * v).sum();
    if (norm - 1.0).abs() > 1.0e-6 {
        return Err(bad(format!(
            "`rotation` is {value}, which is not of length 1; give (x, y, z, w) of length 1, \
             such as [0, 0, 0, 1] for no rotation"
        )));
    }
    Ok(q)
}

/// The point a parameter names, or an error for one outside the world.
fn point(p: &Params<'_>, name: &str) -> Result<[f64; 3], CommandError> {
    let at = p
        .point3(name)?
        .ok_or_else(|| bad(format!("missing `{name}`")))?;
    if !at
        .iter()
        .all(|v| v.is_finite() && v.abs() <= gamecraft_world::limits::MAX_COORDINATE_M)
    {
        return Err(bad(format!(
            "`{name}` is {at:?}; give a point within {} m of the origin",
            gamecraft_world::limits::MAX_COORDINATE_M
        )));
    }
    Ok(at)
}

/// The simulation of a running world; an error saying how to get one.
fn running(session: &Session) -> Result<&gamecraft_sim::Sim, CommandError> {
    session
        .live()
        .ok_or_else(|| failed("no simulation is running; start one with sim.start"))
}

/// `{kind, entity, name}` of what a query met.
fn met_json(sim: &gamecraft_sim::Sim, met: Met) -> Map<String, Value> {
    let entity = met.entity().and_then(|id| sim.world().entity(id));
    let mut v = Map::new();
    v.insert("kind".into(), json!(met.name()));
    if let Some(id) = met.entity() {
        v.insert("entity".into(), json!(id.0));
    }
    if let Some(e) = entity {
        v.insert("name".into(), json!(e.name));
    }
    v
}

fn set_spec() -> CommandSpec {
    spec(
        "physics.set",
        "Set Collision Layers",
        "Gives the world its collision layers, or takes them away: up to 16 names, `default` \
         always among them (list it first or leave it out). A `collision` component puts an \
         entity's colliders on one layer and names those it collides with; two colliders meet \
         only when each lets the other through. A world without a table has `default` only. \
         Layers that an entity still names cannot go: the error names the entity and the \
         layer. The layer order is kept: it gives each its bit. `pass_over_kg` is the most a \
         loose item (dropped or thrown) may weigh for a character to pass it over instead of \
         meeting it, 0 to 100 kg; left out, the setting stays (5 kg unless set). While a \
         simulation runs the colliders take the new layers at once and the loose items are \
         judged by the new limit.",
        vec![
            param(
                "layers",
                T::Array,
                "The layers besides `default`, each a plain name (letters, digits, `-`, \
                 `_`), none twice, `default` first when it is listed. Left out: none.",
            )
            .default(json!([])),
            param(
                "enabled",
                T::Boolean,
                "false takes the table away: the world has `default` only and a character \
                 meets a loose item of any weight. true gives or changes it.",
            )
            .default(json!(true)),
            param(
                "pass_over_kg",
                T::Number,
                "The most a loose item may weigh for a character to pass it over, kilograms, \
                 0 to 100; left out, the setting stays (5 unless set).",
            )
            .unit("kg"),
        ],
        "{physics: {layers: [names], pass_over_kg}}: every layer by bit, `default` first, and \
         the limit in force",
        json!({"layers": ["props", "fx"]}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let enabled = p.bool("enabled")?.unwrap_or(true);
    if !enabled {
        if p.has("layers") || p.has("pass_over_kg") {
            return Err(bad(
                "enabled is false, so there is no physics table to change: give enabled true \
                 (or leave it out) to name layers or a limit",
            ));
        }
        edit.world.physics = None;
        // The limit went with the table: the default again, and said as ever.
        return Ok(json!({
            "physics": {
                "layers": layers_json(&edit.world),
                "pass_over_kg": edit.world.pass_over_kg(),
            }
        }));
    }
    let pass_over = match p.f64("pass_over_kg")? {
        None => edit.world.pass_over_kg(),
        Some(kg) => {
            if !(kg.is_finite() && (0.0..=gamecraft_world::LOOSE_PASS_OVER_MAX_KG).contains(&kg)) {
                return Err(bad(format!(
                    "`pass_over_kg` is {kg}; it must be from 0 to {} kilograms",
                    gamecraft_world::LOOSE_PASS_OVER_MAX_KG
                )));
            }
            kg
        }
    };
    let kept: Vec<Value> = edit
        .world
        .physics
        .as_ref()
        .map(|layers| layers.layers.clone())
        .unwrap_or_default()
        .iter()
        .map(|name| Value::String(name.clone()))
        .collect();
    let list = p
        .value("layers")
        .and_then(Value::as_array)
        .cloned()
        // Without `layers` the layers stay as they are; only the limit is asked for.
        .unwrap_or(kept);
    let mut layers: Vec<String> = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let Some(name) = item.as_str() else {
            return Err(bad(format!(
                "`layers[{i}]` must be a layer name such as \"props\"; got {}",
                crate::spec::kind_of(item)
            )));
        };
        if !gamecraft_world::is_collision_layer(name) {
            return Err(bad(format!(
                "`layers[{i}]` is {name:?}; a layer is a plain name: 1 to {} ASCII letters, \
                 digits, `-` and `_`, such as \"props\"",
                gamecraft_world::MAX_LAYER_NAME_CHARS
            )));
        }
        if layers.iter().any(|other| other == name) {
            return Err(bad(format!(
                "`layers[{i}]` is {name:?}, which the list already names; name each layer \
                 once"
            )));
        }
        if name == DEFAULT_LAYER {
            if i > 0 {
                return Err(bad(format!(
                    "`layers[{i}]` is \"default\": that layer is always the first; list it first \
                     or leave it out"
                )));
            }
            // Always the first layer: not one of the others.
            continue;
        }
        layers.push(name.to_owned());
    }
    if layers.len() >= MAX_LAYERS {
        return Err(bad(format!(
            "`layers` names {} layers besides `default`; a world has at most {MAX_LAYERS} \
             layers, `default` among them",
            layers.len()
        )));
    }
    edit.world.physics = Some(Layers {
        layers,
        loose_items: Some(LooseItems {
            pass_over_kg: pass_over,
        }),
        felling: None,
    });
    Ok(json!({
        "physics": {
            "layers": layers_json(&edit.world),
            "pass_over_kg": edit.world.pass_over_kg(),
        }
    }))
}

fn shape_cast_spec() -> CommandSpec {
    spec(
        "query.shape_cast",
        "Shape Cast",
        "Sweeps a shape straight from `from` to `to`, keeping its rotation, through the \
         running world and reports what it meets first: a solid collider, a rigid body at the \
         pose of the tick, a character's capsule or the terrain, with the share of the way \
         (`time_of_impact`, 0 where the shape starts, 1 where it ends), the distance, the \
         point and the surface normal. A shape that starts inside something meets it at \
         once (`inside`). With `layers`, only what is on those collision layers is met. At a \
         tie the lowest id wins, and an entity wins one with the terrain. The collider an \
         attachment of an entity's model declares (attachment.add, collider) is met as part \
         of the entity, and the answer names it (attachment, its path). Only while a \
         simulation runs (sim.start): it asks the physics' own colliders.",
        vec![
            param("from", T::Point3, "Where the shape's centre starts.")
                .required()
                .unit("m"),
            param(
                "to",
                T::Point3,
                "Where its centre ends; the same point is an error.",
            )
            .required()
            .unit("m"),
            param("shape", T::Object, &format!("What is swept: {SHAPE_DOC}.")).required(),
            param(
                "rotation",
                T::Array,
                "The shape's rotation as a unit quaternion [x, y, z, w]; [0, 0, 0, 1], no \
                 rotation, when left out.",
            )
            .default(json!([0, 0, 0, 1])),
            param(
                "layers",
                T::Array,
                "The collision layers to look at, by name. Left out: every layer.",
            ),
        ],
        "{hit: false} or {hit: true, kind: \"terrain\" | \"solid\" | \"body\" | \"character\", \
         entity (id, for anything but the terrain), name, attachment (the path of the \
         attachment whose collider was met, when it was one: [socket, ...]), time_of_impact \
         (0 to 1), distance_m, point: [x, y, z], normal: [x, y, z], inside}",
        json!({"from": [0, 2, 0], "to": [10, 2, 0], "shape": {"kind": "sphere", "radius": 0.5}}),
    )
    .play()
}

fn shape_cast(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let from = point(&p, "from")?;
    let to = point(&p, "to")?;
    let probe = probe_of(&p)?;
    let rotation = rotation_of(&p)?;
    let (_, groups) = layers_of(session, &p)?;
    let sim = running(session)?;
    let pose = gamecraft_sim::Pose {
        position: from,
        rotation,
    };
    let hit = sim
        .shape_cast(&probe, pose, to, groups)
        .map_err(|e| bad(e.to_string()))?;
    let mut v = Map::new();
    let Some(hit) = hit else {
        return Ok(json!({"hit": false}));
    };
    let way = [to[0] - from[0], to[1] - from[1], to[2] - from[2]]
        .into_iter()
        .map(|d| d * d)
        .sum::<f64>()
        .sqrt();
    v.insert("hit".into(), json!(true));
    v.extend(met_json(sim, hit.met));
    // The mount whose collider was swept, when it was one of a model's attachments.
    if let Some(path) = &hit.attachment {
        v.insert("attachment".into(), json!(path));
    }
    v.insert("time_of_impact".into(), json!(hit.at));
    v.insert("distance_m".into(), json!(hit.at * way));
    v.insert("point".into(), json!(hit.point));
    v.insert("normal".into(), json!(hit.normal));
    if hit.inside {
        v.insert("inside".into(), json!(true));
    }
    Ok(Value::Object(v))
}

fn overlap_spec() -> CommandSpec {
    spec(
        "query.overlap",
        "Overlap",
        "Reports every entity whose collider a shape overlaps where it stands at `at`: \
         solids, rigid bodies at the pose of the tick and characters, each once, in id \
         order, and whether it overlaps the terrain (`terrain`). With `layers`, only what \
         is on those collision layers counts. Only while a simulation runs (sim.start): it \
         asks the physics' own colliders.",
        vec![
            param("at", T::Point3, "Where the shape's centre stands.")
                .required()
                .unit("m"),
            param(
                "shape",
                T::Object,
                &format!("What is placed there: {SHAPE_DOC}."),
            )
            .required(),
            param(
                "rotation",
                T::Array,
                "The shape's rotation as a unit quaternion [x, y, z, w]; [0, 0, 0, 1], no \
                 rotation, when left out.",
            )
            .default(json!([0, 0, 0, 1])),
            param(
                "layers",
                T::Array,
                "The collision layers to look at, by name. Left out: every layer.",
            ),
        ],
        "{entities: [{id, name, kind: \"solid\" | \"body\" | \"character\"}, ...], terrain}",
        json!({"at": [-6, 0.5, 4], "shape": {"kind": "box", "half": [1, 0.5, 1]}}),
    )
    .play()
}

fn overlap(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let at = point(&p, "at")?;
    let probe = probe_of(&p)?;
    let rotation = rotation_of(&p)?;
    let (_, groups) = layers_of(session, &p)?;
    let sim = running(session)?;
    let pose = gamecraft_sim::Pose {
        position: at,
        rotation,
    };
    let (found, terrain) = sim
        .overlap(&probe, pose, groups)
        .map_err(|e| bad(e.to_string()))?;
    let entities: Vec<Value> = found
        .iter()
        .map(|(id, met)| {
            let mut v = Map::new();
            v.insert("id".into(), json!(id.0));
            if let Some(e) = sim.world().entity(*id) {
                v.insert("name".into(), json!(e.name));
            }
            v.insert("kind".into(), json!(met.name()));
            Value::Object(v)
        })
        .collect();
    Ok(json!({"entities": entities, "terrain": terrain}))
}

fn contacts_spec() -> CommandSpec {
    spec(
        "query.contacts",
        "Contacts",
        "What touches the rigid body `entity` now, as the last step's solver left it: every \
         entity it overlaps (a body or a solid) and the terrain, with how far they overlap, \
         the whole normal impulse of their contacts over the step in N.s (about mass x 9.81 / \
         60, its weight over a tick, for a body resting on the ground), where they meet most \
         and which way the body is \
         pushed (up, for one on flat ground), in id order, the terrain last. Only while a \
         simulation runs (sim.start).",
        vec![param("entity", T::Entity, "The body: its id or name.").required()],
        "{entity, contacts: [{entity (id, or null for the terrain), name, kind: \"body\" | \
         \"solid\" | \"terrain\", depth_m, impulse_ns, point: [x, y, z], normal: [x, y, z]}, \
         ...]}",
        json!({"entity": "Crate"}),
    )
    .play()
}

fn contacts(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let sim = running(session)?;
    let id = p
        .entity_named("entity", sim.world())?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let found = sim.contacts(id).map_err(|e| bad(e.to_string()))?;
    let contacts: Vec<Value> = found
        .iter()
        .map(|contact| {
            let mut v = Map::new();
            match contact.other {
                None => {
                    v.insert("entity".into(), Value::Null);
                    v.insert("kind".into(), json!("terrain"));
                }
                Some(other) => {
                    v.insert("entity".into(), json!(other.0));
                    if let Some(e) = sim.world().entity(other) {
                        v.insert("name".into(), json!(e.name));
                    }
                    v.insert(
                        "kind".into(),
                        json!(if sim.is_body(other) { "body" } else { "solid" }),
                    );
                }
            }
            v.insert("depth_m".into(), json!(contact.depth_m));
            v.insert("impulse_ns".into(), json!(contact.impulse_ns));
            v.insert("point".into(), json!(contact.point));
            v.insert("normal".into(), json!(contact.normal));
            Value::Object(v)
        })
        .collect();
    Ok(json!({"entity": id.0, "contacts": contacts}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_names_the_layers_with_default_first() {
        let mut world = gamecraft_world::World::new("w", 1);
        assert_eq!(layers_json(&world), json!(["default"]));
        world.physics = Some(Layers::of(&["props", "fx"]));
        assert_eq!(layers_json(&world), json!(["default", "props", "fx"]));
        assert_eq!(gamecraft_world::MAX_COLLIDES_WITH, MAX_LAYERS - 1);
    }
}
