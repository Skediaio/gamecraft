//! Attachments: `attachment.add`, `attachment.set`, `attachment.remove` and
//! `attachment.list` (`docs/design/attachments.md`).
//!
//! An attachment is a model of its own on a named socket of an entity's model, or of another
//! attachment's (`gamecraft_world::attachments`): a mount is a tree, and a command names the
//! attachment it acts on by its **path**, the chain of socket names from the entity's model
//! down. A socket holds one attachment: `attachment.add` to an occupied socket is refused, and
//! an attachment is swapped with `attachment.set`. Removing one that holds attachments is
//! refused, or takes them along with `cascade`.
//!
//! Where an attachment lands is derived: the entity's placement, the sockets the host measured
//! from the assets and the attachments' scales. A socket that the asset does not have is an
//! error listing the sockets it has; an asset whose sockets were not measured (a world opened
//! alone, without its pack) is an error saying so. An attachment is drawn as far as its own
//! draw distance, or with `draw_distance: "root"` as far as the entity's own model.
//!
//! A socket declares the nodes of its model that a mount on it hides (`Socket::hides`, read by
//! the host off the socket node's `extras.gamecraft.hides`): every answer about a mount says
//! what it hides (`hides`), and `attachment.list` says of each model what is hidden on it now
//! (`hidden`). The renderer leaves those nodes out; the simulation never knew them. Taken off,
//! a mount hides nothing.
//!
//! A socket also declares the other sockets of its model that a mount on it covers
//! (`Socket::covers`, `extras.gamecraft.covers`): a carry handle over the whole top rail covers
//! the rail's own socket. While something is mounted on a socket, nothing mounts on one it
//! covers, and nothing mounts on it while one of them holds an attachment
//! ([`in_the_way`]): `attachment.add` refuses, naming the mount that is in the way. Every
//! answer about a mount says what it covers (`covers`).
//!
//! A mount may declare what it collides as and what it weighs (`collider`, a box in its own
//! frame, and `mass_kg`): both are its root entity's. The root's collision is the union of its
//! own collider and its attachments' (a character stops at a bayonet's tip, a shot and
//! query.raycast meet the box and name the attachment, `hit.attachment`), the body of the root
//! weighs it all with the centre of mass where that lies (a vehicle with a heavy rack tips
//! as it would), and what a character carries counts it.
//!
//! A mount may also declare what it changes about the weapon it is mounted on
//! (`docs/design/attachments.md`, *What an attachment changes about its weapon*): a share of
//! the recoil of its shots (`recoil_scale`), of the sway of the sight line of whoever shoots
//! it (`sway_scale`) and a magnification of the aim (`aim_zoom`). The factors of every mount of
//! a weapon's tree multiply, each mount then what is mounted on it, in the order of the file;
//! [`Factors::of`] combines them, the simulation applies them where it computes the kick and
//! the sway, and the window and `view.render` narrow the view by the zoom while the character
//! aims. Every answer about a mount says what it declares, and `entity.get` and `sim.state`
//! say of a weapon what its mounts leave, combined ([`put_factors`], [`factors_of`]).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_sim::Sim;
use gamecraft_world::attachments::{
    self, Attachment, AttachmentCollider, DrawDistance, MAX_ATTACHMENT_DEPTH, MAX_ATTACHMENTS,
    MAX_SOCKET_NAME_CHARS, Placed, SOCKET_PREFIX, hidden_nodes, in_the_way, is_socket_name,
    list_sockets, place, walk,
};
use gamecraft_world::held::{LENS_MAGNIFICATION_MAX, LENS_MAGNIFICATION_MIN};
use gamecraft_world::held_view::HeldView;
use gamecraft_world::limits::{
    BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, MAX_COORDINATE_M, MOUNT_FACTOR_MAX, MOUNT_FACTOR_MIN,
    SHAPE_SIZE_MAX_M, SHAPE_SIZE_MIN_M,
};
use gamecraft_world::{Component, Entity, EntityId, Factors, Model, Socket, is_model_path};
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
        spec: list_spec,
        handler: Handler::Query(list),
    },
];

const ENTITY_DOC: &str = "The entity whose model carries the attachments: its id as a number, \
     or its name as a string (any case). It needs a `model` component.";
const SOCKET_DOC: &str = "The mount's name on the parent's model: the part after `socket_` in \
     its glTF node's name, such as \"rail_top\"; given with that prefix, as the file names the \
     node (`socket_rail_top`), it is taken for the same socket.";
const PATH_DOC: &str = "The attachment to act on: the chain of socket names from the entity's \
     own model down, [socket, socket, ...]: the first is a socket of the entity's model, the \
     next a socket of the attachment on it, and so on. Each is a socket's name as `socket` \
     takes it (`rail_top`, or `socket_rail_top` as the file names the node).";
const ASSET_DOC: &str = "The attachment's model: a path inside a pack's assets/ folder ending \
     in .glb or .gltf (models/sight.glb), a model of the open project's packs (asset.list says \
     which it has): one no pack provides is refused. Its origin meets the socket and its axes \
     are the socket's: its +Y is the outward normal, its +Z runs along the parent's length.";

fn entity_param() -> crate::spec::ParamSpec {
    param("entity", T::Entity, ENTITY_DOC).required()
}

fn asset_param() -> crate::spec::ParamSpec {
    param("asset", T::String, ASSET_DOC).required()
}

const SCALE_DOC: &str = "The attachment's scale, on top of the entity's and of every \
     attachment of the chain: 0.001 to 1000.";
const SCALE_SET_DOC: &str = "Its new scale, on top of the entity's and of every attachment of \
     the chain: 0.001 to 1000. Unchanged when left out.";

fn scale_param() -> crate::spec::ParamSpec {
    param("scale", T::Number, SCALE_DOC).default(json!(1))
}

const DRAW_DISTANCE_DOC: &str = "How far the attachment is drawn from the camera: \"root\" as \
     far as the entity's own model (a vehicle's weapon mount stays drawn while the vehicle \
     does, whatever its size), or \"own\" its own draw distance (its file's, else the rule from \
     its size), never beyond its root's. Left out: own. It changes level where the entity's \
     own model does either way.";
const DRAW_DISTANCE_SET_DOC: &str = "Its new draw distance, as attachment.add takes it. \
     Unchanged when left out.";

const SILENCES_DOC: &str = "How much quieter this mount makes a shot of the launcher of the \
     entity it is mounted on, decibels at 1 m (a suppressor on a muzzle): 0 to 60, taken off \
     the launcher's `sound_db` for every attachment of the entity that has one. Only a world \
     with `sound` settings hears a shot by level (sound.set); left out: nothing.";
const SILENCES_SET_DOC: &str = "Its new silencing, as attachment.add takes it. Unchanged when \
     left out; 0 silences nothing.";

fn silences_param(doc: &'static str) -> crate::spec::ParamSpec {
    param("silences_db", T::Number, doc)
}

const HELD_VIEW_DOC: &str = "Looking through this item is a view of its own (binoculars, a \
     compass; design/held-weapon.md, *Held view*): {fov_deg | zoom, overlay?, raise_s?, \
     needle?, readouts?, font?}. Exactly one of fov_deg (the vertical field of view the view \
     narrows to, 1 to 120 degrees) and zoom (a factor, 1 to 50, on the view's own field); \
     overlay, an image of the pack laid over the picture while raised; raise_s, the time in \
     seconds the view takes to raise and lower (0.05 to 5, default 0.35); needle, a card turned \
     by the character's heading ({image, centre: [x, y], radius, turns_with: \"heading\", \
     settle_s?}); readouts, values drawn as text on the picture (at most 16: [{value: \
     heading_deg | heading_mils | position_x | position_z, at: [x, y], format?: \"000\"}]), \
     which need font, a bitmap font of the pack ({image, chars, height}). The first model \
     mounted on a character's model is the item the window raises with the `raise_held` action. \
     Left out: none.";
const HELD_VIEW_SET_DOC: &str = "Its view of its own, as attachment.add takes it; null takes it \
     off. Unchanged when left out.";

/// `silences_db` as given: 0 to 60 decibels; `None` when left out.
fn silences_of(p: Params<'_>) -> Result<Option<f64>, CommandError> {
    let Some(decibels) = p.f64("silences_db")? else {
        return Ok(None);
    };
    if !(decibels.is_finite()
        && (0.0..=gamecraft_world::limits::SILENCING_MAX_DB).contains(&decibels))
    {
        return Err(bad(format!(
            "`silences_db` is {decibels}; it must be from 0 to {} decibels",
            gamecraft_world::limits::SILENCING_MAX_DB
        )));
    }
    Ok(Some(decibels))
}

fn held_view_param(doc: &'static str, clearing: bool) -> crate::spec::ParamSpec {
    // attachment.set also takes null, which takes the view off.
    param("held_view", if clearing { T::Any } else { T::Object }, doc)
}

const COLLIDER_DOC: &str = "What the attachment collides as, a box in its own frame: {size: [x, \
     y, z], offset?: [x, y, z]}. Its origin is where it meets its socket and its axes the \
     socket's, scaled as its model is; `size` is the box's extent in metres (0.001 to 10000 on \
     every axis) and `offset` where its centre is, metres in that frame (left out: the socket). \
     It is part of its root entity's collision, never a body of its own: a solid root blocks \
     with it, a shot and query.raycast meet it and name the attachment, and the body of a root \
     with a `body` carries it. Left out: the attachment collides as nothing.";
const MASS_DOC: &str = "How much the attachment weighs, kilograms (0.001 to 1e9): counted in \
     what a character carrying the root entity holds (its `load`), and on a root with a \
     `body` in the body's mass and centre of mass (a rack of 200 kg on a car lifts its centre \
     of mass). Without a `collider` it weighs where the attachment meets its socket. Left out: \
     nothing.";
const COLLIDER_SET_DOC: &str = "Its new collider, as attachment.add takes it; null takes it \
     off. Unchanged when left out: while a simulation runs the root's collision and its body \
     are made again with it.";
const MASS_SET_DOC: &str = "Its new mass, as attachment.add takes it; null takes it off. \
     Unchanged when left out: while a simulation runs the root's body is made again with it.";

fn collider_param(doc: &'static str, clearing: bool) -> crate::spec::ParamSpec {
    // attachment.set also takes null, which takes the collider off.
    param("collider", if clearing { T::Any } else { T::Object }, doc)
}

fn mass_param(doc: &'static str, clearing: bool) -> crate::spec::ParamSpec {
    // attachment.set also takes null, which takes the mass off.
    param("mass_kg", if clearing { T::Any } else { T::Number }, doc)
}

/// Each factor's doc says what it changes and then the rule the three share (the last
/// sentences are the same in the three: a doc is one string literal).
const RECOIL_SCALE_DOC: &str = "How much of the recoil this mount leaves of the launcher of the entity it is \
    mounted on: the kick of each of its shots is multiplied by it (0.8: a muzzle \
    brake or a foregrip leaves four fifths of the kick; 1.2: a light barrel gives \
    a fifth more). 0.1 to 10. The factors of every mount of a weapon multiply, \
    each mount then what is mounted on it, in the order of the file; one that \
    declares nothing counts for one (design/attachments.md, *What an attachment \
    changes about its weapon*). sim.state and entity.get say of a weapon what its \
    mounts leave, combined (attachment_factors).";
const SWAY_SCALE_DOC: &str = "How much of the sway of the sight line this mount leaves of the character \
    that shoots the launcher it is mounted on (a bipod, a foregrip: 0.6): the \
    wander of its aim is multiplied by it. 0.1 to 10. The factors of every mount \
    of a weapon multiply, each mount then what is mounted on it, in the order of \
    the file; one that declares nothing counts for one (design/attachments.md, \
    *What an attachment changes about its weapon*). sim.state and entity.get say \
    of a weapon what its mounts leave, combined (attachment_factors).";
const AIM_ZOOM_DOC: &str = "The magnification this mount gives the aim while the character aims through \
    it (a telescopic sight: 4): the field of view of the first-person view and of \
    a first-person view.render narrows through the tangent by it, as a lens's \
    magnification does (design/held-weapon.md, *Magnification*), met along the \
    aim's way. 1 to 50. The factors of every mount of a weapon multiply, each \
    mount then what is mounted on it, in the order of the file; one that declares \
    nothing counts for one (design/attachments.md, *What an attachment changes \
    about its weapon*). sim.state and entity.get say of a weapon what its mounts \
    leave, combined (attachment_factors).";
const RECOIL_SCALE_SET_DOC: &str = "Its new recoil_scale, as attachment.add takes it. Unchanged \
 when left out; null takes it off.";
const SWAY_SCALE_SET_DOC: &str = "Its new sway_scale, as attachment.add takes it. Unchanged \
 when left out; null takes it off.";
const AIM_ZOOM_SET_DOC: &str = "Its new aim_zoom, as attachment.add takes it. Unchanged when \
 left out; null takes it off (1).";

fn recoil_scale_param(doc: &'static str, clearing: bool) -> crate::spec::ParamSpec {
    // attachment.set also takes null, which takes the factor off.
    param(
        "recoil_scale",
        if clearing { T::Any } else { T::Number },
        doc,
    )
}

fn sway_scale_param(doc: &'static str, clearing: bool) -> crate::spec::ParamSpec {
    param("sway_scale", if clearing { T::Any } else { T::Number }, doc)
}

fn aim_zoom_param(doc: &'static str, clearing: bool) -> crate::spec::ParamSpec {
    param("aim_zoom", if clearing { T::Any } else { T::Number }, doc)
}

/// One of the three factors of a mount (`recoil_scale`, `sway_scale`, `aim_zoom`) as the
/// commands take it: left out is nothing to change, null takes it off (only attachment.set
/// takes that), a finite number within `min..=max` is the factor, and anything else is an
/// error naming the parameter and its range.
fn factor_of(
    p: Params<'_>,
    name: &'static str,
    min: f64,
    max: f64,
) -> Result<Option<Option<f64>>, CommandError> {
    if p.is_null(name) {
        return Ok(Some(None));
    }
    let Some(v) = p.f64(name)? else {
        return Ok(None);
    };
    if !(v.is_finite() && (min..=max).contains(&v)) {
        return Err(bad(format!(
            "`{name}` is {v}; it must be from {min} to {max}"
        )));
    }
    Ok(Some(Some(v)))
}

/// The recoil factor of a mount: 0.1 to 10, the sway factor the same, the aim zoom 1 to 50
/// (a lens's range).
fn recoil_scale_of(p: Params<'_>) -> Result<Option<Option<f64>>, CommandError> {
    factor_of(p, "recoil_scale", MOUNT_FACTOR_MIN, MOUNT_FACTOR_MAX)
}

fn sway_scale_of(p: Params<'_>) -> Result<Option<Option<f64>>, CommandError> {
    factor_of(p, "sway_scale", MOUNT_FACTOR_MIN, MOUNT_FACTOR_MAX)
}

fn aim_zoom_of(p: Params<'_>) -> Result<Option<Option<f64>>, CommandError> {
    factor_of(
        p,
        "aim_zoom",
        LENS_MAGNIFICATION_MIN,
        LENS_MAGNIFICATION_MAX,
    )
}

/// What the mounts of a weapon leave of it, as `entity.get` and `sim.state` say it:
/// `{recoil_scale, sway_scale, aim_zoom}`.
pub(crate) fn factors_json(factors: Factors) -> Value {
    json!({
        "recoil_scale": factors.recoil_scale,
        "sway_scale": factors.sway_scale,
        "aim_zoom": factors.aim_zoom,
    })
}

pub(crate) const FACTORS_FIELD_DOC: &str = "attachment_factors?: {recoil_scale, sway_scale, \
 aim_zoom} (what the mounts of its weapon change about it: the share of the kick of its shots, \
 of the wander of its sight line and the magnification of its aim while it aims, the factors of \
 every mount of the weapon's tree multiplied in the order of the tree; only while a mount \
 declares one: design/attachments.md, *What an attachment changes about its weapon*)";

/// `attachment_factors` in what `sim.state` says of the character `id`: the factors of the
/// launcher it acts with ([`Sim::weapon_factors`]), only while a mount of it declares one.
pub(crate) fn put_factors(fields: &mut Map<String, Value>, sim: &Sim, id: EntityId) {
    let factors = sim.weapon_factors(id);
    if factors.declared {
        fields.insert("attachment_factors".to_owned(), factors_json(factors));
    }
}

/// `attachment_factors` for `entity.get` (`docs/control-protocol.md`): of a character while
/// the world plays, the factors of the weapon it acts with, as [`put_factors`] says them; of
/// anything else with a `model`, what the mounts on that model declare, combined
/// ([`Factors::of`]) whichever hands hold it. `None` while no mount declares a factor, and
/// for a character that is not playing.
pub(crate) fn factors_of(session: &Session, id: EntityId, entity: &Entity) -> Option<Value> {
    let factors = if entity.character().is_some() {
        session
            .live()
            .map_or(Factors::NONE, |sim| sim.weapon_factors(id))
    } else {
        entity
            .model()
            .map_or(Factors::NONE, |model| Factors::of(&model.attachments))
    };
    factors.declared.then(|| factors_json(factors))
}

/// The three numbers of `value`, an axis each, as the parameter `field` names them: an error
/// naming the parameter and the axis for what is not a list of three finite numbers.
fn axes_of(value: &Value, field: &str) -> Result<[f64; 3], CommandError> {
    let wrong = |had: usize| {
        bad(format!(
            "`{field}` has {had} numbers; a box has an x, a y and a z"
        ))
    };
    let Some(list) = value.as_array() else {
        return Err(bad(format!(
            "`{field}` must be a list of three numbers, [x, y, z], got {}",
            kind_of(value)
        )));
    };
    if list.len() != 3 {
        return Err(wrong(list.len()));
    }
    let mut out = [0.0; 3];
    for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
        let wanted = list.get(i).ok_or_else(|| wrong(list.len()))?;
        let Some(v) = wanted.as_f64().filter(|v| v.is_finite()) else {
            return Err(bad(format!(
                "`{field}[{i}]` must be a finite number (the box's {axis} extent in metres), \
                 got {}",
                kind_of(wanted)
            )));
        };
        if let Some(slot) = out.get_mut(i) {
            *slot = v;
        }
    }
    Ok(out)
}

/// What the commands do with `collider`: `None` when it is left out (nothing changes),
/// `Some(None)` when it is null (the collider comes off; only attachment.set takes that), and
/// the box an object gives, its numbers checked against what a world checks.
fn collider_of(p: Params<'_>) -> Result<Option<Option<AttachmentCollider>>, CommandError> {
    if p.is_null("collider") {
        return Ok(Some(None));
    }
    let Some(value) = p.value("collider") else {
        return Ok(None);
    };
    let Some(object) = value.as_object() else {
        return Err(bad(format!(
            "`collider` must be an object ({{size: [x, y, z], offset?: [x, y, z]}}) or null to \
             take the collider off, got {}",
            kind_of(value)
        )));
    };
    for key in object.keys() {
        if key != "size" && key != "offset" {
            return Err(bad(format!(
                "`collider` has no `{key}`: a collider is a box, {{size: [x, y, z], offset?: [x, \
                 y, z]}}"
            )));
        }
    }
    let size = object.get("size").ok_or_else(|| {
        bad("`collider` has no `size`: give the box's extent in metres, {size: [x, y, z]}")
    })?;
    let size = axes_of(size, "collider.size")?;
    for (axis, v) in size.into_iter().enumerate() {
        if !(SHAPE_SIZE_MIN_M..=SHAPE_SIZE_MAX_M).contains(&v) {
            return Err(bad(format!(
                "`collider.size[{axis}]` is {v}; it must be from {SHAPE_SIZE_MIN_M} to \
                 {SHAPE_SIZE_MAX_M} metres"
            )));
        }
    }
    let offset = match object.get("offset") {
        None => [0.0; 3],
        Some(value) => axes_of(value, "collider.offset")?,
    };
    for (axis, v) in offset.into_iter().enumerate() {
        if v.abs() > MAX_COORDINATE_M {
            return Err(bad(format!(
                "`collider.offset[{axis}]` is {v}; it must be within {MAX_COORDINATE_M} metres of \
                 the socket"
            )));
        }
    }
    Ok(Some(Some(AttachmentCollider::at(size, offset))))
}

/// `mass_kg` as the commands take it: left out is nothing to change, null takes it off (only
/// attachment.set takes that), a number within the range a body has.
fn mass_of(p: Params<'_>) -> Result<Option<Option<f64>>, CommandError> {
    if p.is_null("mass_kg") {
        return Ok(Some(None));
    }
    let Some(v) = p.f64("mass_kg")? else {
        return Ok(None);
    };
    if !(BODY_MASS_MIN_KG..=BODY_MASS_MAX_KG).contains(&v) {
        return Err(bad(format!(
            "`mass_kg` is {v}; it must be from {BODY_MASS_MIN_KG} to {BODY_MASS_MAX_KG} kilograms"
        )));
    }
    Ok(Some(Some(v)))
}

/// What the commands do with `held_view`: `None` when it is left out (nothing changes),
/// `Some(None)` when it is null (the view comes off; only attachment.set takes that), and the
/// view an object gives. A file's reader refuses what it does not know.
fn held_view_of(p: Params<'_>) -> Result<Option<Option<HeldView>>, CommandError> {
    // An explicit null clears the view; a parameter left out changes nothing.
    if p.is_null("held_view") {
        return Ok(Some(None));
    }
    let Some(value) = p.value("held_view") else {
        return Ok(None);
    };
    if !value.is_object() {
        return Err(bad(format!(
            "`held_view` must be an object ({{fov_deg | zoom, overlay?, raise_s?, needle?, \
             readouts?, font?}}) or null to take the view off, got {}",
            kind_of(value)
        )));
    }
    let view = serde_json::from_value::<HeldView>(value.clone())
        .map_err(|e| bad(format!("`held_view` is not a held view: {e}")))?;
    Ok(Some(Some(view)))
}

fn draw_distance_param(doc: &'static str, default: bool) -> crate::spec::ParamSpec {
    let p = param("draw_distance", T::String, doc).allowed(&["own", "root"]);
    // attachment.add mounts with `own` when it is left out; attachment.set leaves it as it is.
    if default { p.default(json!("own")) } else { p }
}

fn path_param(required: bool) -> crate::spec::ParamSpec {
    let p = param("path", T::Array, PATH_DOC);
    if required {
        p.required()
    } else {
        p.default(json!([]))
    }
}

/// The object of a `json!` object literal (it is always one; anything else gives an empty
/// object, which nothing then fills).
fn object_of(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn placed_json(
    entity: EntityId,
    path: &[String],
    attachment: &Attachment,
    placed: &Placed,
    hides: &[String],
    covers: &[String],
) -> Value {
    let mut object = object_of(json!({
        "entity": entity.0,
        "path": path,
        "socket": attachment.socket,
        "asset": attachment.asset,
        "scale": attachment.scale,
        "draw_distance": attachment.draw_distance.name(),
        "position": placed.position,
        "rotation": placed.rotation,
        "world_scale": placed.scale,
        "hides": hides,
        "covers": covers,
    }));
    if let Some(decibels) = attachment.silences_db {
        object.insert("silences_db".into(), json!(decibels));
    }
    if let Some(view) = &attachment.held_view {
        object.insert("held_view".into(), json!(view));
    }
    put_body(&mut object, attachment);
    put_declared(&mut object, attachment);
    Value::Object(object)
}

/// The factors a mount declares of its weapon (`recoil_scale`, `sway_scale`, `aim_zoom`), as
/// every answer about a mount says them; nothing for one that declares none.
fn put_declared(object: &mut Map<String, Value>, attachment: &Attachment) {
    if let Some(recoil_scale) = attachment.recoil_scale {
        object.insert("recoil_scale".into(), json!(recoil_scale));
    }
    if let Some(sway_scale) = attachment.sway_scale {
        object.insert("sway_scale".into(), json!(sway_scale));
    }
    if let Some(aim_zoom) = attachment.aim_zoom {
        object.insert("aim_zoom".into(), json!(aim_zoom));
    }
}

/// `collider` and `mass_kg` of an attachment that declares them, as every answer about a
/// mount says them; nothing for one that declares neither.
fn put_body(object: &mut Map<String, Value>, attachment: &Attachment) {
    if let Some(collider) = &attachment.collider {
        object.insert(
            "collider".into(),
            json!({"size": collider.size, "offset": collider.offset}),
        );
    }
    if let Some(mass_kg) = attachment.mass_kg {
        object.insert("mass_kg".into(), json!(mass_kg));
    }
}

const PLACED: &str = "{entity, path: [socket, ...], socket, asset, scale, draw_distance: \"own\" \
     | \"root\", silences_db? (when the mount silences a shot), held_view? (when looking \
     through it is a view of its own), collider? ({size: [x, y, z], offset: [x, y, z]}, when \
     it collides as a box of its own), mass_kg? (when it weighs something), recoil_scale? | \
     sway_scale? | aim_zoom? (when it declares what it leaves of its weapon's recoil, of the \
     sway of its sight line, or the magnification it gives the aim: the factors of every mount \
     of a weapon multiply, each mount then what is mounted on it; design/attachments.md, *What \
     an attachment changes about its weapon*), position, rotation \
     ([x, y, z, w]), world_scale: [x, y, z] | null, hides: [names], covers: [names]}: \
     where the attachment landed (world_scale is null when the entity is scaled per axis and a \
     socket of the chain turns by another angle than a right angle: the frame is skewed then, \
     and has no single scale along its own axes), the nodes of the model it is mounted on \
     that it hides and the other sockets of that model it covers, as its socket declares \
     (asset.list shows what each socket declares)";

/// What a mount on the socket `socket` of the asset `asset` declares, as the host measured the
/// socket: sorted, each once; none when the asset's sockets are not known.
fn declared_of<'a>(
    sockets: &'a attachments::Sockets,
    asset: &str,
    socket: &str,
    declared: fn(&Socket) -> &[String],
) -> Vec<String> {
    let mut names = sockets
        .get(asset)
        .and_then(|measured| measured.get(socket))
        .map_or_else(Vec::new, |s| declared(s).to_vec());
    names.sort();
    names.dedup();
    names
}

/// The nodes a mount on the socket `socket` of the asset `asset` hides.
fn hides_of(sockets: &attachments::Sockets, asset: &str, socket: &str) -> Vec<String> {
    declared_of(sockets, asset, socket, |s| &s.hides)
}

/// The sockets of the asset `asset` that lie under a joint of its skeleton, for
/// `attachment.list`: by socket, the joint's name ([`gamecraft_world::Socket::joint`]). Empty
/// for a model without skins.
fn under_joints_of(sockets: &attachments::Sockets, asset: &str) -> Value {
    let mut out = serde_json::Map::new();
    for (name, socket) in sockets.get(asset).into_iter().flatten() {
        if let Some(joint) = &socket.joint {
            out.insert(name.clone(), json!(joint));
        }
    }
    Value::Object(out)
}

/// The other sockets of the asset `asset` a mount on its socket `socket` covers while it is
/// mounted.
fn covers_of(sockets: &attachments::Sockets, asset: &str, socket: &str) -> Vec<String> {
    declared_of(sockets, asset, socket, |s| &s.covers)
}

/// The asset of the model at `path` below `entity`'s `model`: the attachment there, else the
/// entity's own.
fn asset_at<'a>(model: &'a Model, path: &[String]) -> &'a str {
    walk(model, path)
        .and_then(|chain| chain.last().copied())
        .map_or(model.asset.as_str(), |a| a.asset.as_str())
}

fn add_spec() -> CommandSpec {
    spec(
        "attachment.add",
        "Add Attachment",
        "Mounts a model on a socket of an entity's model, or of one of its attachments: the \
         socket `socket` of the attachment at `path` (the entity's own model when `path` is \
         empty). The socket must be one the parent's model has (a glTF node `socket_<name>`; \
         the error lists them) and free: swap a mounted one with attachment.set. The model must \
         be one of the open project's packs: one whose sockets the host did not measure is \
         refused, as attachment.set refuses it. A mount is a \
         tree at most 8 levels deep and an entity carries at most 64 attachments. Drawn as its \
         own item at the socket's full rotation, as far as draw_distance says; the simulation \
         counts it as part of its root entity. The nodes the socket declares are not drawn from \
         then on (`hides`), and are drawn again once the attachment comes off. Refused too when \
         the socket is covered: another mount sits on a socket that declares it covers this one, \
         or on one this one covers (a carry handle over the whole top rail: its socket covers the \
         rail's own); the error names that mount. With `collider` the mount collides as a box \
         of its own and with `mass_kg` it weighs something: both for its root entity (its \
         collision, the body's mass and centre of mass, the load of a character carrying it). \
         With `silences_db` it silences a shot of the entity's launcher, and with `recoil_scale`, \
         `sway_scale` and `aim_zoom` it changes what its weapon does: a share of the kick of its \
         shots, of the sway of its sight line, and a magnification of the aim while the shooter \
         aims, from the next shot, the next tick and the next frame on. The factors of every \
         mount of a weapon multiply, each mount then what is mounted on it.",
        vec![
            entity_param(),
            path_param(false),
            param("socket", T::String, SOCKET_DOC).required(),
            asset_param(),
            scale_param(),
            draw_distance_param(DRAW_DISTANCE_DOC, true),
            silences_param(SILENCES_DOC),
            held_view_param(HELD_VIEW_DOC, false),
            collider_param(COLLIDER_DOC, false),
            mass_param(MASS_DOC, false),
            recoil_scale_param(RECOIL_SCALE_DOC, false),
            sway_scale_param(SWAY_SCALE_DOC, false),
            aim_zoom_param(AIM_ZOOM_DOC, false),
        ],
        PLACED,
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/torch.glb"}),
    )
}

fn set_spec() -> CommandSpec {
    spec(
        "attachment.set",
        "Swap Attachment",
        "Swaps the model of the attachment at `path`, and sets its `scale`, its draw distance \
         (`draw_distance`), its silencing, its collider, its mass or what it changes about its \
         weapon (`recoil_scale`, `sway_scale`, `aim_zoom`) when one is given. What it \
         holds on its own sockets stays, on the new \
         model's sockets: refused when that model lacks one of them (the error names it), or \
         when its sockets are not known. The nodes the mount hides stay hidden, as its socket \
         declares.",
        vec![
            entity_param(),
            path_param(true),
            param(
                "asset",
                T::String,
                "Its new model, as attachment.add takes it.",
            )
            .required(),
            param("scale", T::Number, SCALE_SET_DOC),
            draw_distance_param(DRAW_DISTANCE_SET_DOC, false),
            silences_param(SILENCES_SET_DOC),
            held_view_param(HELD_VIEW_SET_DOC, true),
            collider_param(COLLIDER_SET_DOC, true),
            mass_param(MASS_SET_DOC, true),
            recoil_scale_param(RECOIL_SCALE_SET_DOC, true),
            sway_scale_param(SWAY_SCALE_SET_DOC, true),
            aim_zoom_param(AIM_ZOOM_SET_DOC, true),
        ],
        PLACED,
        json!({"entity": "Rifle", "path": ["rail_top", "top"], "asset": "models/suppressor.glb"}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "attachment.remove",
        "Remove Attachment",
        "Takes the attachment at `path` off its socket. Refused while it holds attachments of \
         its own (remove those first), unless `cascade` takes them along with it. The parent's \
         model and the other mounts are untouched.",
        vec![
            entity_param(),
            path_param(true),
            param(
                "cascade",
                T::Boolean,
                "Take the attachments it holds along with it.",
            )
            .default(json!(false)),
        ],
        "{entity, path, removed: how many attachments went, the one named included}",
        json!({"entity": "Rifle", "path": ["rail_top", "top"]}),
    )
}

fn list_spec() -> CommandSpec {
    spec(
        "attachment.list",
        "List Attachments",
        "The mount trees of the world shown: of one entity (an empty tree when nothing is \
         mounted on it), or of every entity with a model and attachments. Each attachment with \
         its path (the chain of socket names from the entity's model), its model, its scale, how \
         far it is drawn (draw_distance), what it collides as and what it weighs (collider, \
         mass_kg; attachment.add) and what it changes about its weapon (recoil_scale, \
         sway_scale, aim_zoom) when it declares them, where it landed (position, rotation as \
         [x, y, z, w], world scale), the nodes of the model it is mounted on that it hides (`hides`) and the \
         sockets of that model it covers (`covers`), as its socket declares, the nodes of its \
         own model hidden by what is mounted on it \
         (`hidden`), the sockets its own model has, what is mounted on those, and the view of \
         its own an item declares (`held_view`), when it does. The entity's \
         entry says the same of its own model (`hidden`, `sockets`). A socket of a model with
         skins that lies under one of its joints is listed under `under_joint`, by socket, with
         the joint's name; nothing follows that joint yet.",
        vec![param(
            "entity",
            T::Entity,
            "Only this entity's tree (it needs a `model`); with nothing mounted, the tree is \
             empty.",
        )],
        "{entities: [{entity, name, asset, sockets: [names], hidden: [names], under_joint: \
         {socket: joint}, attachments: [{path, socket, asset, scale, draw_distance, collider?, \
         mass_kg?, recoil_scale?, sway_scale?, aim_zoom? (when it declares them), position, \
         rotation, world_scale, sockets, hidden: [names], under_joint: \
         {socket: joint}, hides: \
         [names], covers: [names], held_view? (a view of its own), attachments: [...]}]}]}",
        json!({}),
    )
    .query()
}

/// The socket `name` names: the part after its node's `socket_` prefix when the name carries
/// it (`socket_rail_top`, as the glTF file names the node: `rail_top`), else the name itself.
fn bare_socket(name: &str) -> &str {
    name.strip_prefix(SOCKET_PREFIX)
        .filter(|bare| is_socket_name(bare))
        .unwrap_or(name)
}

/// `path` as the docs give it: an array of socket names, each a plain name (or its node's,
/// with `socket_`: taken as the plain one), at most as many as a mount is deep.
fn path_of(p: Params<'_>) -> Result<Vec<String>, CommandError> {
    let Some(v) = p.value("path") else {
        return Ok(Vec::new());
    };
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`path` must be a list of socket names, [socket, ...], got {}",
            kind_of(v)
        ))
    })?;
    if items.len() > MAX_ATTACHMENT_DEPTH {
        return Err(bad(format!(
            "`path` names {} levels; a path names an attachment, and attachments mount at \
             most {MAX_ATTACHMENT_DEPTH} levels deep",
            items.len()
        )));
    }
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let name = item.as_str().ok_or_else(|| {
                bad(format!(
                    "`path[{i}]` must be a socket name (a string), got {}",
                    kind_of(item)
                ))
            })?;
            if !is_socket_name(name) {
                return Err(bad(format!(
                    "`path[{i}]` is not a socket name: 1 to {MAX_SOCKET_NAME_CHARS} ASCII \
                     letters, digits, `-` and `_`"
                )));
            }
            Ok(bare_socket(name).to_string())
        })
        .collect()
}

/// `scale` as the commands take it: a number within the range a world checks, named when not.
fn scale_of(p: Params<'_>) -> Result<Option<f64>, CommandError> {
    let scale = p.f64("scale")?;
    if let Some(v) = scale
        && !(gamecraft_world::limits::SCALE_MIN..=gamecraft_world::limits::SCALE_MAX).contains(&v)
    {
        return Err(bad(format!(
            "`scale` is {v}; it must be from {} to {}",
            gamecraft_world::limits::SCALE_MIN,
            gamecraft_world::limits::SCALE_MAX
        )));
    }
    Ok(scale)
}

/// `draw_distance` as the commands take it ([`DrawDistance`]): left out is nothing to change.
fn draw_distance_of(p: Params<'_>) -> Result<Option<DrawDistance>, CommandError> {
    let Some(name) = p.str("draw_distance")? else {
        return Ok(None);
    };
    // The spec refuses any other value before this runs.
    DrawDistance::of(name).map(Some).ok_or_else(|| {
        bad(format!(
            "`draw_distance` must be \"own\" or \"root\", got {name:?}"
        ))
    })
}

/// The path as text for an error: `rail_top > top`.
fn shown_path(path: &[String]) -> String {
    if path.is_empty() {
        "the entity's own model".to_string()
    } else {
        path.join(" > ")
    }
}

/// The model of `entity` and the chain of attachments along `path` (empty: none): errors name
/// the entity, the missing model and the first socket of the path that is not there.
fn chain<'a>(
    edit: &'a Edit<'_>,
    id: EntityId,
    path: &[String],
) -> Result<(&'a Model, Vec<&'a Attachment>), CommandError> {
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let model = entity
        .model()
        .ok_or_else(|| failed(format!("entity {id} has no `model` component to mount on")))?;
    let chain = walk(model, path).ok_or_else(|| {
        // How much of the path exists: the first step that is not there is named.
        let mut found = 0;
        while let Some(head) = path.get(..found + 1)
            && walk(model, head).is_some()
        {
            found += 1;
        }
        let at = match path.get(..found) {
            None | Some([]) => format!("the model `{}`", model.asset),
            Some(head) => format!("the attachment at `{}`", shown_path(head)),
        };
        failed(format!(
            "no attachment is mounted on `{}` of {at}; attachment.list shows the tree",
            path.get(found).map_or("", String::as_str)
        ))
    })?;
    Ok((model, chain))
}

/// The start of the error for a model whose sockets the host did not measure: the commands
/// end it with what cannot be done with such a model, which may be no model of the project.
fn unmeasured(asset: &str) -> String {
    format!(
        "the sockets of the model `{asset}` are not known: the host measures them when it \
         opens the world's pack (project.open, file.open with `pack`); a world opened alone \
         has none, and a model no open pack provides has none either (asset.list says which \
         the project has)"
    )
}

/// The socket `socket` of the asset `asset`, as the host measured it; the error lists the
/// sockets the asset has, or says they are unknown.
fn socket_of<'a>(
    edit: &'a Edit<'_>,
    asset: &str,
    socket: &str,
) -> Result<&'a Socket, CommandError> {
    let sockets = edit.world.model_sockets(asset).ok_or_else(|| {
        failed(format!(
            "{}; so nothing can be mounted on it",
            unmeasured(asset)
        ))
    })?;
    sockets.get(socket).ok_or_else(|| {
        failed(format!(
            "the model `{asset}` has no socket `{socket}`; its sockets are: {}",
            list_sockets(sockets)
        ))
    })
}

/// A clone of `entity`'s model, to change and set back.
fn model_of(edit: &Edit<'_>, id: EntityId) -> Result<Model, CommandError> {
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    entity
        .model()
        .cloned()
        .ok_or_else(|| failed(format!("entity {id} has no `model` component to mount on")))
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", &edit.world)?;
    let path = path_of(p)?;
    let socket = p.str("socket")?.ok_or_else(|| bad("missing `socket`"))?;
    // The node's name in the file (`socket_rail_top`) is taken for the socket's (`rail_top`).
    let socket = bare_socket(socket);
    if !is_socket_name(socket) {
        return Err(bad(format!(
            "`socket` is not a socket name: 1 to {MAX_SOCKET_NAME_CHARS} ASCII letters, \
             digits, `-` and `_`, such as \"rail_top\""
        )));
    }
    let asset = p.str("asset")?.ok_or_else(|| bad("missing `asset`"))?;
    if !is_model_path(asset) {
        return Err(bad(format!(
            "`asset` must be a path inside a pack's assets/ folder ending in .glb or .gltf, \
             such as \"models/sight.glb\"; got {asset:?}"
        )));
    }
    let scale = scale_of(p)?.unwrap_or(1.0);
    let draw_distance = draw_distance_of(p)?.unwrap_or_default();
    let silences_db = silences_of(p)?;
    let held_view = match held_view_of(p)? {
        Some(Some(view)) => Some(view),
        Some(None) | None => None,
    };
    let collider = collider_of(p)?;
    let mass_kg = mass_of(p)?;
    let recoil_scale = recoil_scale_of(p)?;
    let sway_scale = sway_scale_of(p)?;
    let aim_zoom = aim_zoom_of(p)?;
    let (model, chain) = chain(edit, id, &path)?;
    if path.len() >= MAX_ATTACHMENT_DEPTH {
        return Err(failed(format!(
            "`path` names the attachment at level {}, and attachments mount at most \
             {MAX_ATTACHMENT_DEPTH} levels deep: nothing mounts on its sockets; swap it with \
             attachment.set, or take it off with attachment.remove",
            path.len()
        )));
    }
    let count: usize = model.attachments.iter().map(Attachment::size).sum();
    if count + 1 > MAX_ATTACHMENTS {
        return Err(bad(format!(
            "the entity already carries {count} attachments, and an entity has at most \
             {MAX_ATTACHMENTS}; remove one first"
        )));
    }
    let parent_asset = chain
        .last()
        .map_or(model.asset.as_str(), |a| a.asset.as_str());
    socket_of(edit, parent_asset, socket)?;
    // The model must be one the host measured, as attachment.set demands: a model no pack
    // provides, or one that could not be read, is refused here too.
    if edit.world.model_sockets(asset).is_none() {
        return Err(failed(format!(
            "{}; so it cannot be mounted",
            unmeasured(asset)
        )));
    }
    // The socket must be free.
    let taken = match chain.last() {
        None => model.attachments.iter().any(|a| a.socket == socket),
        Some(a) => a.attachments.iter().any(|x| x.socket == socket),
    };
    if taken {
        return Err(failed(format!(
            "the socket `{socket}` of {} already holds an attachment; swap it with \
             attachment.set, or remove it first",
            if chain.is_empty() {
                format!("the model `{}`", model.asset)
            } else {
                format!("the attachment at `{}`", shown_path(&path))
            }
        )));
    }
    // Nor may another mount be in the way: a socket covers the sockets it declares while
    // something is mounted on it, and is covered by them ([`in_the_way`]).
    if let Some(e) = covered(edit, model, &chain, &path, parent_asset, socket) {
        return Err(e);
    }
    let attachment = Attachment {
        socket: socket.to_string(),
        asset: asset.to_string(),
        scale,
        attachments: Vec::new(),
        draw_distance,
        silences_db,
        held_view,
        collider: collider.flatten(),
        mass_kg: mass_kg.flatten(),
        recoil_scale: recoil_scale.flatten(),
        sway_scale: sway_scale.flatten(),
        aim_zoom: aim_zoom.flatten(),
    };
    let mut edited = model_of(edit, id)?;
    // The list of what is mounted on the attachment at `path`, or the model's own list.
    edited
        .attachments_at_mut(&path)
        .ok_or_else(|| {
            failed(format!(
                "no attachment is mounted at `{}`",
                shown_path(&path)
            ))
        })?
        .push(attachment);
    let entity = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    entity.set_component(Component::Model(edited));
    finish(edit, id, &path, socket)
}

/// The answer for the attachment at `path` (its last socket included): where it landed.
fn finish(
    edit: &Edit<'_>,
    id: EntityId,
    path: &[String],
    socket: &str,
) -> Result<Value, CommandError> {
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    let model = entity
        .model()
        .ok_or_else(|| failed(format!("entity {id} has no `model` component")))?;
    let mut full = path.to_vec();
    full.push(socket.to_string());
    let found = walk(model, &full)
        .and_then(|chain| chain.last().copied())
        .ok_or_else(|| {
            failed(format!(
                "the attachment at `{}` is not there",
                shown_path(&full)
            ))
        })?;
    let sockets = edit.world.all_model_sockets();
    let placed = place(entity, model, sockets, &full).ok_or_else(|| {
        failed(format!(
            "the attachment at `{}` has no place: a socket of the chain was not measured",
            shown_path(&full)
        ))
    })?;
    // What the mount hides and covers: its socket's declaration on the model it is mounted on.
    let parent = asset_at(model, path);
    let hides = hides_of(sockets, parent, socket);
    let covers = covers_of(sockets, parent, socket);
    Ok(placed_json(id, &full, found, &placed, &hides, &covers))
}

/// Why a mount on the socket `socket` of the model at `path` (empty: the entity's own model)
/// cannot stand beside the mounts that are there, when one is in the way
/// ([`in_the_way`]): the error names the socket, the mount that is in the way, its socket and
/// its path. `None` when the way is free, and for a model whose sockets were not measured
/// (which [`socket_of`] refuses before).
fn covered(
    edit: &Edit<'_>,
    model: &Model,
    chain: &[&Attachment],
    path: &[String],
    parent_asset: &str,
    socket: &str,
) -> Option<CommandError> {
    let measured = edit.world.model_sockets(parent_asset)?;
    let siblings: &[Attachment] = match chain.last() {
        None => &model.attachments,
        Some(a) => &a.attachments,
    };
    let other = in_the_way(siblings, measured, socket)?;
    let there = if chain.is_empty() {
        format!("the model `{}`", model.asset)
    } else {
        format!("the attachment at `{}`", shown_path(path))
    };
    let mut other_path = path.to_vec();
    other_path.push(other.socket.clone());
    let covers_this = measured
        .get(&other.socket)
        .is_some_and(|s| s.covers.iter().any(|c| c == socket));
    let why = if covers_this {
        format!(
            "the socket `{socket}` of {there} is covered while something is mounted on `{}`: \
             the attachment `{}` is there, so nothing mounts on `{socket}`",
            other.socket, other.asset
        )
    } else {
        format!(
            "the socket `{socket}` of {there} covers `{}` while something is mounted on it, \
             and `{}` holds the attachment `{}`: the two cannot be mounted together",
            other.socket, other.socket, other.asset
        )
    };
    Some(failed(format!(
        "{why}; remove it first (attachment.remove with path {}), or mount on another \
         socket",
        shown_path(&other_path)
    )))
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", &edit.world)?;
    let path = path_of(p)?;
    let (_, parent) = path
        .split_last()
        .ok_or_else(|| bad("`path` names the attachment to swap: at least one socket name"))?;
    let asset = p
        .str("asset")?
        .map(str::to_string)
        .filter(|a| is_model_path(a))
        .ok_or_else(|| {
            bad(
                "`asset` must be a path inside a pack's assets/ folder ending in .glb or .gltf, \
                 such as \"models/sight.glb\"",
            )
        })?;
    let scale = scale_of(p)?;
    let draw_distance = draw_distance_of(p)?;
    let silences_db = silences_of(p)?;
    let held_view = held_view_of(p)?;
    let collider = collider_of(p)?;
    let mass_kg = mass_of(p)?;
    let recoil_scale = recoil_scale_of(p)?;
    let sway_scale = sway_scale_of(p)?;
    let aim_zoom = aim_zoom_of(p)?;
    let (_, chain) = chain(edit, id, &path)?;
    let socket = chain
        .last()
        .map(|a| a.socket.clone())
        .ok_or_else(|| failed("the path names no attachment"))?;
    let mut edited = model_of(edit, id)?;
    // What it holds stays on its sockets: the new model must have them. A model whose sockets
    // were not measured cannot take the place, as attachment.add cannot mount it: it may be no
    // model of the project at all.
    let held: Vec<String> = edited
        .attachment(&path)
        .map(|t| {
            t.attachments
                .iter()
                .map(|a| a.socket.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let sockets = edit.world.model_sockets(&asset).ok_or_else(|| {
        let mut e = format!(
            "{}; so it cannot take the place of the attachment at `{}`",
            unmeasured(&asset),
            shown_path(&path)
        );
        if !held.is_empty() {
            e.push_str(&format!(", which holds {} attachments", held.len()));
        }
        failed(e)
    })?;
    if !held.is_empty() {
        let lacks: Vec<String> = held
            .iter()
            .filter(|s| !sockets.contains_key(*s))
            .map(|s| format!("`{s}`"))
            .collect();
        if !lacks.is_empty() {
            return Err(failed(format!(
                "the model `{asset}` has no socket{} {}, and the attachment at `{}` holds {} \
                 attachment{} there: that model cannot take its place. The sockets it has: {}. \
                 Remove what the attachment holds first (attachment.remove with cascade: \
                 true), or swap a model that has their sockets",
                if lacks.len() == 1 { "" } else { "s" },
                lacks.join(", "),
                shown_path(&path),
                held.len(),
                if held.len() == 1 { "" } else { "s" },
                list_sockets(sockets)
            )));
        }
    }
    let target = edited.attachment_mut(&path).ok_or_else(|| {
        failed(format!(
            "no attachment is mounted at `{}`",
            shown_path(&path)
        ))
    })?;
    target.asset = asset;
    if let Some(scale) = scale {
        target.scale = scale;
    }
    if let Some(draw_distance) = draw_distance {
        target.draw_distance = draw_distance;
    }
    if let Some(decibels) = silences_db {
        target.silences_db = Some(decibels);
    }
    match held_view {
        Some(Some(view)) => target.held_view = Some(view),
        Some(None) => target.held_view = None,
        None => {}
    }
    match collider {
        Some(Some(collider)) => target.collider = Some(collider),
        Some(None) => target.collider = None,
        None => {}
    }
    match mass_kg {
        Some(Some(mass_kg)) => target.mass_kg = Some(mass_kg),
        Some(None) => target.mass_kg = None,
        None => {}
    }
    // A factor given replaces the one it declared, null takes it off.
    if let Some(recoil_scale) = recoil_scale {
        target.recoil_scale = recoil_scale;
    }
    if let Some(sway_scale) = sway_scale {
        target.sway_scale = sway_scale;
    }
    if let Some(aim_zoom) = aim_zoom {
        target.aim_zoom = aim_zoom;
    }
    let entity = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    entity.set_component(Component::Model(edited));
    finish(edit, id, parent, &socket)
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.required_entity("entity", &edit.world)?;
    let path = path_of(p)?;
    let (socket, parent) = path
        .split_last()
        .ok_or_else(|| bad("`path` names the attachment to remove: at least one socket name"))?;
    let cascade = p.bool("cascade")?.unwrap_or(false);
    chain(edit, id, &path)?;
    let mut edited = model_of(edit, id)?;
    let list = edited.attachments_at_mut(parent).ok_or_else(|| {
        failed(format!(
            "no attachment is mounted at `{}`",
            shown_path(parent)
        ))
    })?;
    let at = list
        .iter()
        .position(|a| a.socket == *socket)
        .ok_or_else(|| {
            failed(format!(
                "no attachment is mounted at `{}`",
                shown_path(&path)
            ))
        })?;
    let held = list.get(at).map_or(0, |a| a.size().saturating_sub(1));
    if held > 0 && !cascade {
        return Err(failed(format!(
            "the attachment at `{}` holds {held} attachments of its own; remove those first \
             (attachment.list shows them), or give cascade: true to take them along",
            shown_path(&path)
        )));
    }
    let removed = list.remove(at).size();
    let entity = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
    entity.set_component(Component::Model(edited));
    Ok(json!({"entity": id.0, "path": path, "removed": removed}))
}

/// The tree of the attachments in `list` (what is mounted on the entity's model, or on the
/// attachment at `prefix`), each with its path and its place, the nodes it hides, the sockets
/// it covers and those hidden on its own model, and what is mounted on it in turn.
fn tree(
    entity: &gamecraft_world::Entity,
    model: &Model,
    sockets: &attachments::Sockets,
    prefix: &[String],
    list: &[Attachment],
) -> Value {
    let parent = asset_at(model, prefix);
    list.iter()
        .map(|a| {
            let mut path = prefix.to_vec();
            path.push(a.socket.clone());
            let placed = place(entity, model, sockets, &path);
            let hidden = hidden_nodes(model, sockets, &path);
            let mut entry = object_of(json!({
                "path": path,
                "socket": a.socket,
                "asset": a.asset,
                "scale": a.scale,
                "draw_distance": a.draw_distance.name(),
                "position": placed.map(|p| p.position),
                "rotation": placed.map(|p| p.rotation),
                "world_scale": placed.map(|p| p.scale),
                "sockets": sockets.get(&a.asset).map(|s| s.keys().cloned().collect::<Vec<_>>()),
                "under_joint": under_joints_of(sockets, &a.asset),
                "hidden": hidden,
                "hides": hides_of(sockets, parent, &a.socket),
                "covers": covers_of(sockets, parent, &a.socket),
                "attachments": tree(entity, model, sockets, &path, &a.attachments),
            }));
            if let Some(decibels) = a.silences_db {
                entry.insert("silences_db".into(), json!(decibels));
            }
            if let Some(view) = &a.held_view {
                entry.insert("held_view".into(), json!(view));
            }
            put_body(&mut entry, a);
            put_declared(&mut entry, a);
            Value::Object(entry)
        })
        .collect::<Vec<_>>()
        .into()
}

fn list(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let sockets = world.all_model_sockets();
    let only = p.entity("entity", world)?;
    if let Some(id) = only
        && world.entity(id).and_then(|e| e.model()).is_none()
    {
        return Err(failed(format!(
            "entity {id} has no `model` component, so it carries no attachments"
        )));
    }
    let mut entities = Vec::new();
    for e in world.entities() {
        let Some(model) = e.model() else { continue };
        if only.is_some_and(|id| id != e.id) {
            continue;
        }
        // An entity with nothing mounted is left out, unless it is the one asked for: it is
        // then answered with an empty tree.
        if model.attachments.is_empty() && only.is_none() {
            continue;
        }
        entities.push(json!({
            "entity": e.id.0,
            "name": e.name,
            "asset": model.asset,
            "sockets": sockets.get(&model.asset).map(|s| s.keys().cloned().collect::<Vec<_>>()),
            "under_joint": under_joints_of(sockets, &model.asset),
            "hidden": hidden_nodes(model, sockets, &[]),
            "attachments": tree(e, model, sockets, &[], &model.attachments),
        }));
    }
    Ok(json!({ "entities": entities }))
}
