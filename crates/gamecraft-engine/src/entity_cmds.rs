//! Entities: `entity.add`, `entity.set`, `entity.remove`, `entity.remove_many`,
//! `entity.set_component`, `entity.remove_component`, `entity.snap_to_ground`.
//!
//! `entity.add` places its entity by `position`, by `at` (the ground under it, with an
//! `offset_m`) or by `span`, a deck between two ground points (`span.rs`).

use crate::error::{CommandError, bad, failed};
use crate::params::{Params, component};
use crate::session::{Edit, Handler, Registration};
use crate::span::{Measured, Span};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_math::Orientation;
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{Component, Entity, EntityDraft, EntityId, Scale};
use serde_json::{Map, Value, json};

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
        spec: remove_many_spec,
        handler: Handler::World(remove_many),
    },
    Registration {
        spec: set_component_spec,
        handler: Handler::World(set_component),
    },
    Registration {
        spec: remove_component_spec,
        handler: Handler::World(remove_component),
    },
    Registration {
        spec: snap_spec,
        handler: Handler::World(snap_to_ground),
    },
];

const ID_DOC: &str = "The entity: its id as a number, or its name as a string (any case).";
/// Most entities `entity.remove_many` takes at once: as many as a world holds.
const MAX_REMOVED: usize = gamecraft_world::limits::MAX_ENTITIES;

pub(crate) fn position_param() -> crate::spec::ParamSpec {
    param(
        "position",
        T::Point3,
        "Where the entity's base stands, [x, y, z]; give this or `at`, not both.",
    )
    .unit("m")
}

pub(crate) fn at_param() -> crate::spec::ParamSpec {
    param(
        "at",
        T::Point2,
        "Puts the base on the ground at [x, z]; an error where there is no ground. Give this or \
         `position`, not both.",
    )
    .unit("m")
}

/// The `offset_m` parameter: how high above the ground of `at` the base stands.
pub(crate) fn offset_param() -> crate::spec::ParamSpec {
    param(
        "offset_m",
        T::Number,
        "With `at`: how high the base stands above the ground under it (negative: below it). \
         Give it with `at` only.",
    )
    .unit("m")
}

/// The offset over the ground, 0 when left out; checked against the coordinate limit.
fn offset_of(p: &Params<'_>) -> Result<f64, CommandError> {
    let offset = p.f64("offset_m")?.unwrap_or(0.0);
    if !(offset.is_finite() && offset.abs() <= MAX_COORDINATE_M) {
        return Err(bad(format!(
            "`offset_m` is {offset:?}; it must be a finite number of metres from \
             -{MAX_COORDINATE_M} to {MAX_COORDINATE_M}"
        )));
    }
    Ok(offset)
}

/// What a tilt of an entity turns: the second paragraph of the `pitch_deg` parameter.
const TILT_DOC: &str = "A pitch or a roll tilts the entity (a ramp, a tipped crate, a fallen \
 tree), by all three angles in this order: the yaw first, then the pitch about its own x axis, \
 then the roll about its own z axis. Its shape, its model with what is attached to it, its \
 plant, a cable's points and a decal are drawn turned by them, its shape and its model collide \
 turned (a character walks up a ramp and is stopped by a box on its side), and so do its \
 children. A road, a water surface and a zone lie on the ground and follow the yaw only; a \
 character is always upright.";

/// The `pitch_deg` parameter of a command that places or edits an entity, with `default`
/// (left out for `entity.set`, which keeps the pitch it has).
pub(crate) fn pitch_param(default: Option<Value>) -> crate::spec::ParamSpec {
    let p = param(
        "pitch_deg",
        T::Number,
        &format!(
            "The pitch about the entity's own +X after the yaw, in degrees: positive raises \
             its front (what faced -Z tips towards the sky). -180 to 180. {TILT_DOC}"
        ),
    )
    .unit("deg");
    match default {
        Some(v) => p.default(v),
        None => p,
    }
}

/// The `roll_deg` parameter, as [`pitch_param`].
pub(crate) fn roll_param(default: Option<Value>) -> crate::spec::ParamSpec {
    let p = param(
        "roll_deg",
        T::Number,
        "The roll about the entity's own +Z after the pitch, in degrees: positive tips its \
         top towards its left. -180 to 180. Tilts the entity as `pitch_deg` says.",
    )
    .unit("deg");
    match default {
        Some(v) => p.default(v),
        None => p,
    }
}

/// The turn an entity gets from `rotation_y_deg`, `pitch_deg` and `roll_deg`, each keeping
/// its value in `current` when left out.
fn orientation_of(p: &Params<'_>, current: Orientation) -> Result<Orientation, CommandError> {
    Ok(Orientation {
        yaw_deg: p.f64("rotation_y_deg")?.unwrap_or(current.yaw_deg),
        pitch_deg: p.f64("pitch_deg")?.unwrap_or(current.pitch_deg),
        roll_deg: p.f64("roll_deg")?.unwrap_or(current.roll_deg),
    })
}

/// The turn of a new entity from `rotation_y_deg`, `pitch_deg` and `roll_deg`, 0 when left
/// out; `None` when none of the three is given.
pub(crate) fn new_orientation(p: &Params<'_>) -> Result<Option<Orientation>, CommandError> {
    let (yaw, pitch, roll) = (
        p.f64("rotation_y_deg")?,
        p.f64("pitch_deg")?,
        p.f64("roll_deg")?,
    );
    Ok(if yaw.is_some() || pitch.is_some() || roll.is_some() {
        Some(Orientation {
            yaw_deg: yaw.unwrap_or(0.0),
            pitch_deg: pitch.unwrap_or(0.0),
            roll_deg: roll.unwrap_or(0.0),
        })
    } else {
        None
    })
}

/// Why `offset_m` was refused: it goes with `at`.
const OFFSET_NEEDS_AT: &str =
    "`offset_m` goes with `at`: it says how high the base stands above the ground `at` names";

/// The base position from `position` or `at` (with `offset_m`); `None` when neither is given.
pub(crate) fn placement(edit: &Edit<'_>, p: &Params<'_>) -> Result<Option<[f64; 3]>, CommandError> {
    match (p.point3("position")?, p.point2("at")?) {
        (Some(_), Some(_)) => Err(bad(
            "give `position` or `at`, not both: `at` puts the base on the ground",
        )),
        (Some(_), None) if p.has("offset_m") => Err(bad(OFFSET_NEEDS_AT)),
        (Some(position), None) => Ok(Some(position)),
        (None, Some([x, z])) => {
            let ground = edit.ground(x, z)?;
            // Without an offset the base is exactly on the ground, as before.
            let y = match p.f64("offset_m")? {
                Some(offset) if offset != 0.0 => ground + offset_of(p)?,
                _ => ground,
            };
            Ok(Some([x, y, z]))
        }
        (None, None) if p.has("offset_m") => Err(bad(OFFSET_NEEDS_AT)),
        (None, None) => Ok(None),
    }
}

/// The `span` parameter of a command that places one thing, an entity or an instance.
pub(crate) fn span_param() -> crate::spec::ParamSpec {
    param(
        "span",
        T::Object,
        "Places it as a deck between two points of the ground: {\"from\": [x, z], \"to\": \
         [x, z], \"offset_m\"? = 0, \"length_m\"?}. It stands level at the midpoint, its base on \
         the higher end's ground plus `offset_m` (what a sloped span leaves above the lower \
         ground is in the answer, `ends`), faces from `from` to `to` (its front, -Z, at `to`), \
         and is scaled so that its length along its forward axis spans the two ends. Give this \
         or `position` or `at`, not both; not with `scale`, `rotation_y_deg`, `pitch_deg`, \
         `roll_deg` or `offset_m`, which it sets itself (a span stands upright).",
    )
}

/// Refuses the parameters a `span` cannot go with; `thing` is "entity" or "instance".
pub(crate) fn span_alone(p: &Params<'_>, thing: &str) -> Result<(), CommandError> {
    for key in ["position", "at"] {
        if p.has(key) {
            return Err(bad(format!(
                "`span` places the {thing} between two ground points; give `span` or `{key}`, \
                 not both"
            )));
        }
    }
    if p.has("offset_m") {
        return Err(bad(
            "`offset_m` goes with `at`; a span has its own, `span.offset_m`",
        ));
    }
    for key in ["scale", "rotation_y_deg", "pitch_deg", "roll_deg"] {
        if p.has(key) {
            return Err(bad(format!(
                "`span` sets the scale and the turn itself; leave out `{key}`"
            )));
        }
    }
    Ok(())
}

/// The `layer` parameter: what it says each command does with it.
pub(crate) fn layer_param(what: &str) -> crate::spec::ParamSpec {
    param(
        "layer",
        T::String,
        &format!(
            "{what} A plain file name of 1 to 64 letters, digits, `-` and `_` (in a project the \
             layer file `layers/<layer>.json`); \"\" or left out is the world's default layer."
        ),
    )
}

/// The layer a command asks for: `None` when left out, `Some(None)` for the default layer
/// (`""`), else the name. The name is checked with the entity it lands on.
pub(crate) fn layer_of(p: Params<'_>) -> Result<Option<Option<String>>, CommandError> {
    Ok(p.str("layer")?
        .map(|l| (!l.is_empty()).then(|| l.to_string())))
}

/// The entity `id`, to change.
fn entity_mut<'w>(edit: &'w mut Edit<'_>, id: EntityId) -> Result<&'w mut Entity, CommandError> {
    edit.world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))
}

fn add_spec() -> CommandSpec {
    spec(
        "entity.add",
        "Add Entity",
        "Adds an entity with a name, a placement and components. Give `position`, `at` or \
         `span`.",
        vec![
            param(
                "name",
                T::String,
                "Its name, at most 200 characters; need not be unique.",
            )
            .default(json!("")),
            position_param(),
            at_param(),
            offset_param(),
            param(
                "rotation_y_deg",
                T::Number,
                "Turn about +Y, counter-clockwise seen from above; 0 faces north (-Z). Applied \
                 first, then `pitch_deg`, then `roll_deg`.",
            )
            .unit("deg")
            .default(json!(0)),
            pitch_param(Some(json!(0))),
            roll_param(Some(json!(0))),
            param("scale", T::Scale, &scale_param_doc()).default(json!(1)),
            span_param(),
            layer_param("The layer it belongs to."),
            param(
                "components",
                T::Array,
                "Components as in the file format, at most one of each type: {\"type\": \
                 \"shape\", \"kind\": \"box\"|\"sphere\"|\"cylinder\"|\"prism\", \"size\", \"color\", \
                 \"solid\", \"visible\", and for a prism \"outline\", \"holes\", \"height_m\"}, \
                 {\"type\": \"plant\", \"species\", \"seed\", \"growth\"}, \
                 {\"type\": \"character\", \"height_m\", ...}, {\"type\": \"water\", \
                 \"level_m\", \"outline\"} (water.add takes world points), {\"type\": \"cable\", \
                 \"from_entity\", \"from\", \"to_entity\", \"to\", \"sag_m\", \"radius_m\", \
                 \"color\"}; fields left out take their defaults.",
            )
            .default(json!([])),
        ],
        "{id, position, span?, notes?}: with `span`, what it placed: {from, to, length_m, scale, ends: \
         [{point, ground_m, gap_m}, {point, ground_m, gap_m}]}: where each end of the deck \
         stands, the ground under it and how far above it (0 on level ground)",
        json!({
            "name": "Rock",
            "at": [10, 5],
            "components": [{"type": "shape", "kind": "sphere", "size": [1.5, 1.5, 1.5]}]
        }),
    )
}

/// What is said of the prism rings of `components` that were given the other way round (the
/// outline clockwise, a hole counter-clockwise): the document stores every ring one way
/// round, so they are stored reversed.
fn winding_notes(components: &[Component]) -> Vec<String> {
    let mut notes = Vec::new();
    for component in components {
        let Component::Shape(shape) = component else {
            continue;
        };
        if shape.kind != gamecraft_world::ShapeKind::Prism {
            continue;
        }
        if gamecraft_world::prism::is_clockwise(&shape.outline) {
            notes.push("the prism's outline ran clockwise: it is stored reversed".to_owned());
        }
        for (h, hole) in shape.holes.iter().enumerate() {
            if !gamecraft_world::prism::is_clockwise(hole) {
                notes.push(format!(
                    "holes[{h}] of the prism ran counter-clockwise: it is stored reversed"
                ));
            }
        }
    }
    notes
}

/// The components of the `components` parameter (`components[i]` in errors).
fn components_of(p: &Params<'_>) -> Result<Vec<Component>, CommandError> {
    let mut components = Vec::new();
    if let Some(list) = p.value("components").and_then(Value::as_array) {
        for (i, v) in list.iter().enumerate() {
            components.push(component(v, &format!("components[{i}]"))?);
        }
    }
    Ok(components)
}

/// The `scale` parameter: `None` when left out. Its range on each axis is the world's to
/// check, and the world's sentence names the axis.
pub(crate) fn scale_of(p: &Params<'_>) -> Result<Option<Scale>, CommandError> {
    p.scale("scale")
}

/// The doc of the `scale` parameter on the commands that place or edit one entity.
pub(crate) fn scale_param_doc() -> String {
    "Scale along the entity's own x, y and z axes: one number for all, or [x, y, z]; each \
     0.001 to 1000. A prefab's children follow it in the instance's frame: each stands at its \
     offset times it, and takes it along its own axes (a child turned a right angle has x and z \
     swapped). What has one size, like the width of a cylinder, takes the middle of the three."
        .to_string()
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let components = components_of(&p)?;
    let (position, orientation, scale, span) = if p.has("span") {
        span_alone(&p, "entity")?;
        let measured = gamecraft_world::components_box(&components, edit.world.all_model_bounds())
            .map(Measured::of_box);
        let Span {
            position,
            rotation_y_deg,
            scale,
            report,
        } = crate::span::span(
            edit,
            &p,
            measured,
            "the entity",
            "has no shape to measure its length from",
        )?;
        (
            position,
            Orientation::yaw(rotation_y_deg),
            scale,
            Some(report),
        )
    } else {
        (
            placement(edit, &p)?
                .ok_or_else(|| bad("missing `position` or `at` (or `span`, a deck between two ground points); give one of them"))?,
            new_orientation(&p)?.unwrap_or_default(),
            scale_of(&p)?.unwrap_or(Scale::ONE),
            None,
        )
    };
    let notes = winding_notes(&components);
    let draft = EntityDraft {
        name: p.str("name")?.unwrap_or("").to_string(),
        position,
        rotation_y_deg: orientation.yaw_deg,
        pitch_deg: orientation.pitch_deg,
        roll_deg: orientation.roll_deg,
        scale,
        components,
        layer: layer_of(p)?.flatten(),
    };
    let id = edit
        .world
        .add_entity(draft)
        .map_err(|e| bad(e.to_string()))?;
    let mut out = Map::new();
    out.insert("id".into(), json!(id.0));
    out.insert("position".into(), json!(position));
    if let Some(report) = span {
        out.insert("span".into(), report);
    }
    if !notes.is_empty() {
        out.insert("notes".into(), json!(notes));
    }
    Ok(Value::Object(out))
}

fn set_spec() -> CommandSpec {
    spec(
        "entity.set",
        "Edit Entity",
        "Renames, moves, turns, scales an entity or puts it in another layer; only the fields \
         given change. The entities that belong to it (a prefab's children) move, turn and \
         scale with it, and go to the same layer.",
        vec![
            param("id", T::Entity, ID_DOC).required(),
            param("name", T::String, "Its new name, at most 200 characters."),
            position_param(),
            at_param(),
            offset_param(),
            param(
                "rotation_y_deg",
                T::Number,
                "Turn about +Y, counter-clockwise seen from above; 0 faces north (-Z). Applied \
                 first, then `pitch_deg`, then `roll_deg`.",
            )
            .unit("deg"),
            pitch_param(None),
            roll_param(None),
            param("scale", T::Scale, &scale_param_doc()),
            param(
                "visible",
                T::Boolean,
                "Show or hide what the entity shows: its model when it has one (with its \
                 attachments; a shape beside a model is a collision helper and is left as it \
                 is), else its shape; and its sprite, tile map and glow, each of them. What is \
                 hidden (visible: false) is drawn nowhere and still collides and counts for \
                 rays. An error when the entity has none of those.",
            ),
            layer_param("The layer it goes to, with the entities that belong to it."),
        ],
        "{id, position}",
        json!({"id": "Crate", "at": [4, -6], "rotation_y_deg": 45}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("id", &edit.world)?;
    let position = placement(edit, &p)?;
    let name = p.str("name")?;
    let orientation = new_orientation(&p)?;
    let layer = layer_of(p)?;
    if position.is_some() || orientation.is_some() {
        let entity = entity_mut(edit, id)?;
        let to = position.unwrap_or(entity.position);
        // Only the angles given change; the others stay as they are.
        let turn = match orientation {
            Some(_) => orientation_of(&p, entity.orientation())?,
            None => entity.orientation(),
        };
        edit.world
            .place_entity_oriented(id, to, turn)
            .map_err(|e| bad(e.to_string()))?;
    }
    if let Some(s) = scale_of(&p)? {
        edit.world
            .set_scale(id, s)
            .map_err(|e| bad(e.to_string()))?;
    }
    let entity = entity_mut(edit, id)?;
    if let Some(name) = name {
        entity.name = name.to_string();
    }
    entity.validate().map_err(|e| bad(e.to_string()))?;
    let position = entity.position;
    if let Some(layer) = layer {
        for e in std::iter::once(id).chain(edit.world.descendants(id)) {
            let entity = entity_mut(edit, e)?;
            entity.layer.clone_from(&layer);
            entity.validate().map_err(|e| bad(e.to_string()))?;
        }
    }
    if let Some(visible) = p.bool("visible")? {
        let entity = entity_mut(edit, id)?;
        // What the entity shows: its model when it has one (a shape beside a model is a
        // collision helper, left as it is), else its shape, else a character's capsule (since
        // 2026-12-07: the unseen driver of a car); and each picture it draws beside those, a
        // sprite, a tile map and a glow.
        let mut shown = match entity.model_mut() {
            Some(model) => {
                model.visible = visible;
                true
            }
            None => match entity.shape_mut() {
                Some(shape) => {
                    shape.visible = visible;
                    true
                }
                None => match entity.character_mut() {
                    Some(character) => {
                        character.visible = visible;
                        true
                    }
                    None => false,
                },
            },
        };
        if let Some(sprite) = entity.sprite_mut() {
            sprite.visible = visible;
            shown = true;
        }
        if let Some(map) = entity.tile_map_mut() {
            map.visible = visible;
            shown = true;
        }
        if let Some(glow) = entity.glow_mut() {
            glow.visible = visible;
            shown = true;
        }
        if !shown {
            return Err(failed(format!(
                "entity {id} has no shape or model to show or hide with `visible`, no \
                 character either, and no sprite, tile map or glow (a plant or a light has \
                 none)"
            )));
        }
    }
    Ok(json!({"id": id.0, "position": position}))
}

fn remove_spec() -> CommandSpec {
    spec(
        "entity.remove",
        "Remove Entity",
        "Removes an entity, and the entities that belong to it (a prefab's children); their \
         ids are never handed out again.",
        vec![param("id", T::Entity, ID_DOC).required()],
        "null",
        json!({"id": 1}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("id", &edit.world)?;
    edit.world.remove_entity(id);
    Ok(Value::Null)
}

/// Most absent ids `entity.remove_many` names in its error; the rest are counted.
const MAX_NAMED_ABSENT: usize = 10;

fn remove_many_spec() -> CommandSpec {
    spec(
        "entity.remove_many",
        "Remove Entities",
        "Removes every entity of `ids`, and the entities that belong to them (a prefab's \
         children); an id or a name that no entity has is an error naming it, and nothing \
         goes. One undo step, checked once, whatever the number: for a layer, a selection, a \
         generated set, where entity.remove one by one walks the world once per entity.",
        vec![
            param(
                "ids",
                T::Array,
                "[entity, ...]: each an entity's id as a number (a whole number from 1), or its \
                 name as a string; 1 to 1000000 of them.",
            )
            .required(),
        ],
        "{removed}",
        json!({"ids": [1, "Oak"]}),
    )
}

fn remove_many(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let items = p
        .value("ids")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("`ids` must be a list of entities: [3, 4, \"Gate\"]"))?;
    if items.is_empty() || items.len() > MAX_REMOVED {
        return Err(bad(format!(
            "`ids` holds {} entities; give 1 to {MAX_REMOVED}",
            items.len()
        )));
    }
    let mut ids = Vec::with_capacity(items.len());
    let mut absent: Vec<String> = Vec::new();
    for item in items {
        match item {
            // An id, like a name: it must be an entity's.
            Value::Number(n) => match n.as_u64().filter(|id| *id >= 1) {
                Some(id) => {
                    if edit.world.entity(EntityId(id)).is_some() {
                        ids.push(EntityId(id));
                    } else {
                        absent.push(id.to_string());
                    }
                }
                None => {
                    return Err(bad(format!(
                        "`ids` must be a list of entities: each an id (a whole number from 1) or \
                         a name (a string), got {}",
                        kind_of(item)
                    )));
                }
            },
            Value::String(name) => {
                ids.push(
                    edit.world
                        .find(name)
                        .map_err(|e| bad(format!("`ids`: {e}")))?,
                );
            }
            other => {
                let kind = match other {
                    Value::Null => "null",
                    Value::Bool(_) => "a boolean",
                    Value::Array(_) => "a list",
                    Value::Object(_) => "an object",
                    _ => "something else",
                };
                return Err(bad(format!(
                    "`ids` must be a list of entities: each an id (a number) or a name (a \
                     string), got {kind}"
                )));
            }
        }
    }
    if !absent.is_empty() {
        let (named, more) = absent.split_at(absent.len().min(MAX_NAMED_ABSENT));
        let list = named.join(", ");
        let more = (!more.is_empty()).then(|| format!(" and {} more", more.len()));
        return Err(bad(format!(
            "`ids`: no entity has the {}{list}{}; every id must be one of the world's (entity.get, \
             world.inspect list them)",
            if absent.len() == 1 { "id " } else { "ids " },
            more.unwrap_or_default()
        )));
    }
    let removed = edit.world.remove_entities(&ids);
    Ok(json!({"removed": removed}))
}

fn set_component_spec() -> CommandSpec {
    spec(
        "entity.set_component",
        "Set Component",
        "Adds a component to an entity, or replaces the one of the same type; fields left out \
         take their defaults.",
        vec![
            param("id", T::Entity, ID_DOC).required(),
            param(
                "component",
                T::Object,
                "The component as in the file format: {\"type\": \"shape\"|\"plant\"|\
                 \"character\", ...}.",
            )
            .required(),
        ],
        "null",
        json!({"id": "Crate", "component": {"type": "shape", "kind": "cylinder", "size": [1, 2, 1], "color": [0.6, 0.3, 0.1]}}),
    )
}

fn set_component(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("id", &edit.world)?;
    let value = p
        .value("component")
        .ok_or_else(|| bad("missing `component`"))?;
    let c = component(value, "component")?;
    let entity = entity_mut(edit, id)?;
    entity.store_component(c).map_err(|e| bad(e.to_string()))?;
    Ok(Value::Null)
}

fn remove_component_spec() -> CommandSpec {
    spec(
        "entity.remove_component",
        "Remove Component",
        "Removes the component of one type from an entity; an error when it has none.",
        vec![
            param("id", T::Entity, ID_DOC).required(),
            param("type", T::String, "The component type.")
                .required()
                .allowed(&Component::KINDS),
        ],
        "null",
        json!({"id": "Oak", "type": "plant"}),
    )
}

fn remove_component(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("id", &edit.world)?;
    let kind = p.str("type")?.ok_or_else(|| bad("missing `type`"))?;
    let entity = entity_mut(edit, id)?;
    if entity.remove_component(kind).is_none() {
        let has: Vec<&str> = entity.components.iter().map(Component::kind).collect();
        let list = if has.is_empty() {
            "none".to_string()
        } else {
            has.join(", ")
        };
        return Err(failed(format!(
            "entity {id} has no `{kind}` component; its components: {list}"
        )));
    }
    Ok(Value::Null)
}

fn snap_spec() -> CommandSpec {
    spec(
        "entity.snap_to_ground",
        "Snap to Ground",
        "Puts the base of one entity, or of every entity when `id` is left out, on the ground \
         beneath it. Entities with no ground beneath are skipped and counted.",
        vec![param(
            "id",
            T::Entity,
            "The entity; every entity when left out.",
        )],
        "{moved, skipped}: entities now standing on the ground, and entities without ground \
         beneath",
        json!({"id": "Crate"}),
    )
}

fn snap_to_ground(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let ids: Vec<EntityId> = match p.entity("id", &edit.world)? {
        Some(id) => vec![id],
        None => edit.world.entities().map(|e| e.id).collect(),
    };
    let (mut moved, mut skipped) = (0u64, 0u64);
    for id in ids {
        let Some([x, _, z]) = edit.world.entity(id).map(|e| e.position) else {
            continue;
        };
        match edit.ground_or_none(x, z) {
            Some(y) => {
                if let Some(e) = edit.world.entity_mut(id) {
                    e.position = [x, y, z];
                }
                moved += 1;
            }
            None => skipped += 1,
        }
    }
    Ok(json!({"moved": moved, "skipped": skipped}))
}
