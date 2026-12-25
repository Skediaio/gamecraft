//! Attachments: models mounted on the named sockets of other models
//! (`docs/design/attachments.md`).
//!
//! An **attachment** is a model of its own ([`Attachment`]: a socket, an asset, a scale, how
//! far it is drawn, and attachments of its own) on the `model` component of an entity. A model
//! names its mount
//! points as glTF nodes `socket_<name>`; the node's position and full rotation are the
//! mount's frame ([`Socket`]), derived data that the host measures as the bounds
//! ([`World::set_model_sockets`]). An attachment's origin meets the socket and its axes are
//! the socket's: its +Y is the outward normal, its +Z runs along the parent's length. So a
//! mount is a tree, at most [`MAX_ATTACHMENT_DEPTH`] deep: a base, an adapter on it, an
//! attachment on the adapter. A socket declares the nodes of its model that a mount on it
//! hides ([`Socket::hides`]; [`hidden_nodes`] says which are hidden on a model now): the
//! renderer leaves them out while the mount is there, at every level of detail.
//!
//! **Where an attachment lands** ([`place`]) is composed in `f64` through glam's `libm`
//! maths, the same bits on every platform: the entity's frame (its position, yaw and scale,
//! and the model's scale), then for each step of the chain the socket's frame in the parent's
//! asset and the attachment's scale. The simulation treats an attachment as part of its root
//! entity: it may declare a **collider** (a box, [`AttachmentCollider`]) and a **mass**
//! ([`Attachment::mass_kg`]), and what it declares is the root's ([`collider`],
//! [`collider_below`]: its box among the root's, its weight in the root's mass and centre of
//! mass and in what a character carries); without them it has no collider and no mass of its
//! own. The renderer draws it as its own item at the full rotation. A world without
//! attachments keeps its text and its hash: the field is written only when there is one.
//!
//! **What a mount changes about its weapon** ([`Factors`]): beside `silences_db`, an attachment
//! declares a factor of the kick of its launcher's shots (`recoil_scale`), of the sway of the
//! aim (`sway_scale`) and a magnification of the first-person view while aiming through it
//! (`aim_zoom`); each written only when set, and the factors of every mount of a weapon's tree
//! multiply, in the order of the tree. The simulation applies them where the kick and the sway
//! are computed, and the window and `view.render` narrow the view by the zoom; the kick is
//! hashed as it is, so a world that declares no factor keeps every hash it had.

use crate::error::{Ctx, Field};
use crate::held::{LENS_MAGNIFICATION_MAX, LENS_MAGNIFICATION_MIN};
use crate::held_view::HeldView;
use crate::limits::{
    BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, MAX_COORDINATE_M, MOUNT_FACTOR_MAX, MOUNT_FACTOR_MIN,
    SCALE_MAX, SCALE_MIN, SHAPE_SIZE_MAX_M, SHAPE_SIZE_MIN_M, SILENCING_MAX_DB,
};
use crate::model::{Model, is_model_path};
use crate::{Entity, WorldError};
use gamecraft_math::{DMat4, DQuat, DVec3, Orientation};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The start of the name of a socket node in a glTF file: `socket_rail_top`.
pub const SOCKET_PREFIX: &str = "socket_";
/// Most levels of attachments on one entity (an attachment on the entity's model is the
/// first).
pub const MAX_ATTACHMENT_DEPTH: usize = 8;
/// Most attachments on one entity, at every depth.
pub const MAX_ATTACHMENTS: usize = 64;
/// Most characters in a socket's name.
pub const MAX_SOCKET_NAME_CHARS: usize = 64;
/// Most nodes a socket hides while something is mounted on it.
pub const MAX_HIDDEN_NODES: usize = 32;
/// Most bytes in the name of a node a socket hides.
pub const MAX_NODE_NAME_CHARS: usize = 128;
/// Most other sockets of its model a socket covers while something is mounted on it.
pub const MAX_COVERED_SOCKETS: usize = 32;

/// What an attachment collides as: a box in the attachment's own frame (its origin where it
/// meets its socket, its axes the socket's), before the attachment's `scale`, the scales of
/// the chain below it and the entity's, as its model is scaled: what is drawn is what
/// collides. The box is part of the **root entity's** collision ([`crate::World::model_boxes`]
/// visits it after the root's own, with the attachment's path): a solid root blocks with it,
/// a ray, a projectile and a query hit it and name the attachment (`hit.attachment`), and the
/// body of a root with a `body` carries it. A collider without a [`Attachment::mass_kg`]
/// weighs nothing. A box alone: a sphere or a cylinder comes when a pack needs one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentCollider {
    /// The box's extent `[x, y, z]` in metres, each 0.001 to 10000 (as a `shape`'s `size`).
    pub size: [f64; 3],
    /// Where the box's centre is, metres in the attachment's frame: `[0, 0, 0]` (the socket)
    /// when left out; written only when it is not that.
    #[serde(default = "zero_offset", skip_serializing_if = "is_zero_offset")]
    pub offset: [f64; 3],
}

impl AttachmentCollider {
    /// A box of `size` centred where the attachment meets its socket.
    pub fn of(size: [f64; 3]) -> AttachmentCollider {
        AttachmentCollider {
            size,
            offset: [0.0; 3],
        }
    }

    /// The box of `size` with its centre at `offset` in the attachment's frame.
    pub fn at(size: [f64; 3], offset: [f64; 3]) -> AttachmentCollider {
        AttachmentCollider { size, offset }
    }
}

fn zero_offset() -> [f64; 3] {
    [0.0; 3]
}

fn is_zero_offset(offset: &[f64; 3]) -> bool {
    *offset == [0.0; 3]
}

/// An attachment's collider placed in a frame: where its centre is, its half extents along the
/// box's own axes and how it is turned there ([`collider`], [`collider_below`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColliderBox {
    /// The centre of the box, metres in the frame it is placed in.
    pub center: [f64; 3],
    /// Half the box's extents along its own x, y and z, metres.
    pub half: [f64; 3],
    /// The box's turn in that frame, a unit quaternion `[x, y, z, w]`: the entity's turn and
    /// every socket's turn of the chain, multiplied.
    pub rotation: [f64; 4],
}

/// Below this a pitch or a roll read back from an attachment's turn is no tilt: the turn of
/// an upright entity through a socket that turns by nothing is read back as one with angles
/// of about 1e-14 degrees, which are the rounding of the reading and not a tilt.
pub const BOX_ANGLE_NOISE_DEG: f64 = 1e-9;

/// An attachment: a model mounted on a named socket of its parent entity's model, or of
/// another attachment's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attachment {
    /// The mount's name on the parent's model: the glTF node `socket_<name>` of the parent's
    /// asset, 1 to 64 ASCII letters, digits, `-` and `_`.
    pub socket: String,
    /// The attachment's asset, a path inside a pack's `assets/` folder ending in `.glb` or
    /// `.gltf`.
    pub asset: String,
    /// Its scale, on top of the entity's, 0.001 to 1000. Default 1; written only then.
    #[serde(default = "default_scale", skip_serializing_if = "is_one")]
    pub scale: f64,
    /// What is mounted on this attachment's own sockets, in the order given. Default none;
    /// written only when there is one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// How far it is drawn from the camera ([`DrawDistance`]): `"root"` as far as the entity's
    /// own model, else (the default, never written) its own draw distance, never beyond its
    /// root's.
    #[serde(
        default,
        deserialize_with = "draw_distance_of",
        skip_serializing_if = "DrawDistance::is_own"
    )]
    pub draw_distance: DrawDistance,
    /// How much quieter this mount makes a shot of the launcher of the entity it is mounted
    /// on, decibels at 1 m (a suppressor on a muzzle), 0 to 60: taken off the launcher's
    /// `sound_db` for every attachment of the entity that has one. Only a world with `sound`
    /// settings hears a shot by level. Default none; written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silences_db: Option<f64>,
    /// Looking through this item is a view of its own (binoculars, a compass):
    /// [`crate::held_view`] says how the view narrows, what it lays over the picture and how long it
    /// takes to raise. The first model mounted on a character's model is the item the window
    /// raises (`raise_held`). The window's alone: nothing of it reaches the simulation.
    /// Default none; written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_view: Option<HeldView>,
    /// What it collides as, a box in its own frame ([`AttachmentCollider`]): part of its root
    /// entity's collision, never a body of its own. Default none; written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collider: Option<AttachmentCollider>,
    /// How much it weighs, kilograms, 0.001 to 1e9: counted in what a character carries (the
    /// `load` curve) and, on a root with a `body`, in the body's mass and centre of mass (a
    /// mass without a collider sits where the attachment meets its socket). Default none;
    /// written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
    /// How much of its launcher's kick a shot gives while this mount is on it, a factor:
    /// 0.7 is a foregrip that leaves 70 % of the recoil ([`Factors`]). 0.1 to 10. Default none
    /// (the whole kick); written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recoil_scale: Option<f64>,
    /// How much of the sway of the aim stays while this mount is on the weapon held, a
    /// factor: 0.6 is a bipod that leaves 60 % of the wander of the sight line. 0.1 to 10.
    /// Default none (the whole sway); written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sway_scale: Option<f64>,
    /// The magnification of the first-person view while the character aims through this
    /// mount, 1 ([`LENS_MAGNIFICATION_MIN`], none) to [`LENS_MAGNIFICATION_MAX`]: the tangent
    /// of half the aimed field of view is divided by it. Default none; written only when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_zoom: Option<f64>,
}

/// How far an attachment is drawn from the camera: the value of [`Attachment::draw_distance`],
/// `own` or `root` in the file and in the commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawDistance {
    /// Its own draw distance (its file's, else the rule's for its size), never beyond its
    /// root's. The default.
    #[default]
    Own,
    /// As far as its root entity's model is drawn: a vehicle's weapon mount stays drawn while
    /// the vehicle does, whatever its size.
    Root,
}

impl DrawDistance {
    /// Its name in the file and in the commands: `own`, `root`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Root => "root",
        }
    }

    /// The one `name` names, `None` for anything else.
    pub fn of(name: &str) -> Option<DrawDistance> {
        match name {
            "own" => Some(Self::Own),
            "root" => Some(Self::Root),
            _ => None,
        }
    }

    fn is_own(&self) -> bool {
        *self == Self::Own
    }
}

/// [`Attachment::draw_distance`] as the file gives it: `own` or `root`. Anything else is
/// refused, naming the field.
fn draw_distance_of<'de, D: serde::Deserializer<'de>>(d: D) -> Result<DrawDistance, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    v.as_str().and_then(DrawDistance::of).ok_or_else(|| {
        serde::de::Error::custom(format!(
            "`draw_distance` must be \"own\" or \"root\", got {v}"
        ))
    })
}

fn default_scale() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    v.to_bits() == 1.0f64.to_bits()
}

impl Attachment {
    /// The attachment `asset` on the socket `socket`, at scale 1, with nothing on its own
    /// sockets, drawn as far as its own draw distance.
    pub fn new(socket: impl Into<String>, asset: impl Into<String>) -> Attachment {
        Attachment {
            socket: socket.into(),
            asset: asset.into(),
            scale: 1.0,
            attachments: Vec::new(),
            draw_distance: DrawDistance::Own,
            silences_db: None,
            held_view: None,
            collider: None,
            mass_kg: None,
            recoil_scale: None,
            sway_scale: None,
            aim_zoom: None,
        }
    }

    /// The attachment `asset` on the socket `socket` with the collider `collider` and the
    /// mass `mass_kg`, as [`Attachment::new`] otherwise.
    pub fn with_body(
        socket: impl Into<String>,
        asset: impl Into<String>,
        collider: AttachmentCollider,
        mass_kg: f64,
    ) -> Attachment {
        Attachment {
            collider: Some(collider),
            mass_kg: Some(mass_kg),
            ..Attachment::new(socket, asset)
        }
    }

    /// How many attachments this one holds, itself included.
    pub fn size(&self) -> usize {
        1 + self.attachments.iter().map(Attachment::size).sum::<usize>()
    }

    /// How deep the mount runs below and including this one.
    pub fn depth(&self) -> usize {
        1 + self
            .attachments
            .iter()
            .map(Attachment::depth)
            .max()
            .unwrap_or(0)
    }

    /// Checks the attachment and everything below it: `depth` is its level (1 on the entity's
    /// own model), `field` the path of the error (`model.attachments[0]`), `count` the
    /// attachments met so far.
    pub(crate) fn validate(
        &self,
        ctx: Ctx,
        depth: usize,
        field: &str,
        count: &mut usize,
    ) -> Result<(), WorldError> {
        *count += 1;
        if *count > MAX_ATTACHMENTS {
            return Err(ctx.invalid(
                field,
                format!("{count} attachments"),
                format!("an entity has at most {MAX_ATTACHMENTS} attachments, at every depth"),
            ));
        }
        if depth > MAX_ATTACHMENT_DEPTH {
            return Err(ctx.invalid(
                field,
                format!("level {depth}"),
                format!(
                    "attachments mount at most {MAX_ATTACHMENT_DEPTH} levels deep (a base, an \\
                     adapter on it, an attachment on the adapter, ...)"
                ),
            ));
        }
        check_socket_name(ctx, format!("{field}.socket"), &self.socket)?;
        if !is_model_path(&self.asset) {
            let shown: String = self.asset.chars().take(208).collect();
            return Err(ctx.invalid(
                || format!("{field}.asset"),
                format!("{shown:?}"),
                "it must be a path inside the pack's assets/ folder ending in .glb or .gltf, \
                 such as \"models/sight.glb\"",
            ));
        }
        ctx.range(
            || format!("{field}.scale"),
            self.scale,
            SCALE_MIN,
            SCALE_MAX,
            "",
        )?;
        if let Some(decibels) = self.silences_db {
            ctx.range(
                format!("{field}.silences_db"),
                decibels,
                0.0,
                SILENCING_MAX_DB,
                " decibels",
            )?;
        }
        if let Some(view) = &self.held_view {
            view.validate(ctx, field)?;
        }
        if let Some(collider) = &self.collider {
            for (axis, &size) in collider.size.iter().enumerate() {
                ctx.range(
                    || format!("{field}.collider.size[{axis}]"),
                    size,
                    SHAPE_SIZE_MIN_M,
                    SHAPE_SIZE_MAX_M,
                    " metres",
                )?;
            }
            for (axis, &offset) in collider.offset.iter().enumerate() {
                ctx.range(
                    || format!("{field}.collider.offset[{axis}]"),
                    offset,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " m",
                )?;
            }
        }
        if let Some(mass_kg) = self.mass_kg {
            ctx.range(
                format!("{field}.mass_kg"),
                mass_kg,
                BODY_MASS_MIN_KG,
                BODY_MASS_MAX_KG,
                " kilograms",
            )?;
        }
        for (name, factor) in [
            ("recoil_scale", self.recoil_scale),
            ("sway_scale", self.sway_scale),
        ] {
            if let Some(factor) = factor {
                ctx.range(
                    format!("{field}.{name}"),
                    factor,
                    MOUNT_FACTOR_MIN,
                    MOUNT_FACTOR_MAX,
                    "",
                )?;
            }
        }
        if let Some(zoom) = self.aim_zoom {
            ctx.range(
                format!("{field}.aim_zoom"),
                zoom,
                LENS_MAGNIFICATION_MIN,
                LENS_MAGNIFICATION_MAX,
                "",
            )?;
        }
        for (i, child) in self.attachments.iter().enumerate() {
            child.validate(ctx, depth + 1, &format!("{field}.attachments[{i}]"), count)?;
        }
        Ok(())
    }
}

/// What the mounts of a weapon change about it ([`Attachment::recoil_scale`],
/// [`Attachment::sway_scale`], [`Attachment::aim_zoom`]; `docs/design/attachments.md`, *What an
/// attachment changes about its weapon*): the factors of every mount of the tree that declares
/// one, multiplied in the order of the tree (each mount, then what is mounted on it, as the
/// file lists them), so the same tree gives the same bits on every platform. Nothing declared is
/// [`Factors::NONE`]: every factor 1, and a weapon with such a mount kicks, sways and aims as it
/// did, bit for bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Factors {
    /// The share of its launcher's `recoil` a shot of the weapon gives: the kick drawn for the
    /// shot, up and sideways, times this.
    pub recoil_scale: f64,
    /// The share of the sway of the sight line that stays while the weapon is held.
    pub sway_scale: f64,
    /// The magnification of the first-person view while aiming through the weapon: 1 is none.
    pub aim_zoom: f64,
    /// Whether any mount of the tree declared a factor, one of 1 included: what an answer
    /// shows (`entity.get`, `sim.state`); a factor of exactly 1 changes nothing all the same.
    pub declared: bool,
}

impl Factors {
    /// Nothing declared: every factor 1.
    pub const NONE: Factors = Factors {
        recoil_scale: 1.0,
        sway_scale: 1.0,
        aim_zoom: 1.0,
        declared: false,
    };

    /// The factors of every attachment of `mounts` (what is mounted on the weapon), depth first
    /// in the order given: [`Factors::NONE`] for a weapon without such a mount.
    pub fn of(mounts: &[Attachment]) -> Factors {
        let mut factors = Factors::NONE;
        factors.combine_all(mounts);
        factors
    }

    /// Multiplies in what every attachment of `mounts` declares, itself first and then what is
    /// mounted on it, as the list gives them.
    pub fn combine_all(&mut self, mounts: &[Attachment]) {
        for mount in mounts {
            self.combine(mount);
            self.combine_all(&mount.attachments);
        }
    }

    /// Multiplies in what `attachment` declares and not what is mounted on it:
    /// `Factors::combine_all` does both. A number that is not finite or not above 0 is no
    /// factor: a document is checked against its range and a world built in code is not, so
    /// one is left out as if never declared, and nothing it reaches is poisoned.
    pub fn combine(&mut self, attachment: &Attachment) {
        combine(
            attachment.recoil_scale,
            &mut self.recoil_scale,
            &mut self.declared,
        );
        combine(
            attachment.sway_scale,
            &mut self.sway_scale,
            &mut self.declared,
        );
        combine(attachment.aim_zoom, &mut self.aim_zoom, &mut self.declared);
    }

    /// Whether the factors change nothing: every one is exactly 1.
    pub fn changes_nothing(&self) -> bool {
        self.recoil_scale == 1.0 && self.sway_scale == 1.0 && self.aim_zoom == 1.0
    }
}

/// [`Factors::combine`]'s one step: `declared` multiplies `factor` and marks `any` declared.
fn combine(declared: Option<f64>, factor: &mut f64, any: &mut bool) {
    if let Some(declared) = declared.filter(|v| v.is_finite() && *v > 0.0) {
        *factor *= declared;
        *any = true;
    }
}

/// The frame of a mount point of a model asset, in the asset's own axes: where a glTF node
/// `socket_<name>` stands and how it is turned (the full rotation, as a unit quaternion
/// `[x, y, z, w]`), and the nodes a mount on it hides. Derived data, measured by the host;
/// never written to a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Socket {
    /// The node's position, metres.
    pub position: [f64; 3],
    /// The node's rotation: `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// The joint the socket node lies under, by name: the nearest ancestor of the node that is
    /// a joint of one of the model's skins (`skin` in `gamecraft-project`), when the node lies under
    /// one. Nothing follows that joint yet: a mount is placed by [`Self::position`] and
    /// [`Self::rotation`] as before. `None` for a socket of a model without skins, one outside
    /// its skeleton, and one under a joint that has no name or no usable frame (a sentence in
    /// the model's warnings says so).
    pub joint: Option<String>,
    /// The socket's frame relative to [`Self::joint`]: its position, metres, and its rotation
    /// in the joint's frame, so that the joint's model-space transform followed by this frame
    /// is the socket's ([`Self::position`], [`Self::rotation`]). The frame at the origin, turned
    /// as the joint is, when `joint` is `None`.
    pub local: LocalFrame,
    /// The names of the nodes of the model that are not drawn while something is mounted on
    /// the socket, as its glTF node declares (`extras.gamecraft.hides`). A name hides the
    /// node so named, the levels of detail of its object (`<name>_LOD<n>`) and everything
    /// below them ([`hidden_nodes`]). Empty when the socket declares none.
    pub hides: Vec<String>,
    /// The other sockets of the model that a mount on this socket covers while it is
    /// mounted, as its glTF node declares (`extras.gamecraft.covers`): nothing mounts on
    /// them, and nothing mounts here while one of them holds an attachment
    /// ([`in_the_way`]). A carry handle's socket covers the top rail it lies over. Each name
    /// once, as the declaration lists them; a name that is no other socket of the model is
    /// dropped when the host reads the declaration. Empty when the socket declares none: such
    /// a socket is in nobody's way.
    pub covers: Vec<String>,
}

/// A frame relative to another: a position, metres, and a rotation `[x, y, z, w]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalFrame {
    /// The position, metres.
    pub position: [f64; 3],
    /// The rotation: `[x, y, z, w]`, a unit quaternion.
    pub rotation: [f64; 4],
}

impl LocalFrame {
    /// The frame at the origin, turned as its parent is.
    pub const IDENTITY: LocalFrame = LocalFrame {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
    };
}

impl Default for LocalFrame {
    fn default() -> LocalFrame {
        LocalFrame::IDENTITY
    }
}

/// Every socket of every model asset the host measured: by asset path, then by name.
pub type Sockets = BTreeMap<String, BTreeMap<String, Socket>>;

/// The socket a glTF node's name marks: the name after [`SOCKET_PREFIX`], if it is a plain
/// socket name.
pub fn socket_name_of(node_name: &str) -> Option<&str> {
    node_name
        .strip_prefix(SOCKET_PREFIX)
        .filter(|n| is_socket_name(n))
}

/// Whether `name` is a usable socket name: 1 to [`MAX_SOCKET_NAME_CHARS`] ASCII letters,
/// digits, `-` and `_`.
pub fn is_socket_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SOCKET_NAME_CHARS
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether `name` can name a node to hide: 1 to [`MAX_NODE_NAME_CHARS`] bytes and no
/// control character, as the glTF file spells the node's name.
pub fn is_node_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NODE_NAME_CHARS && !name.chars().any(char::is_control)
}

/// `socket` must be a plain socket name ([`is_socket_name`]); the error names `field`.
pub(crate) fn check_socket_name(
    ctx: Ctx,
    field: impl Field,
    socket: &str,
) -> Result<(), WorldError> {
    if is_socket_name(socket) {
        return Ok(());
    }
    let shown: String = socket.chars().take(MAX_SOCKET_NAME_CHARS + 8).collect();
    Err(ctx.invalid(
        field,
        format!("{shown:?}"),
        format!(
            "a socket is named by the part after `socket_` in its node's name: 1 to \\
             {MAX_SOCKET_NAME_CHARS} ASCII letters, digits, `-` and `_`, such as \"rail_top\""
        ),
    ))
}

/// The names of the sockets a model asset has, as a sentence for an error: `rail_top,
/// rail_left` or `none`.
pub fn list_sockets(sockets: &BTreeMap<String, Socket>) -> String {
    if sockets.is_empty() {
        "none".to_string()
    } else {
        sockets.keys().cloned().collect::<Vec<_>>().join(", ")
    }
}

/// The attachment `path` points to below `model` (each name a socket of the attachment it is
/// on; empty: the model itself), with the chain of attachments along it.
pub fn walk<'a>(model: &'a Model, path: &[String]) -> Option<Vec<&'a Attachment>> {
    walk_in(&model.attachments, path)
}

/// [`walk`] below a model that is not an entity's own: `mounts` is what is mounted on it, in
/// the order given (a `model` component's `attachments`, or those of a slot of a character's
/// `weapons`).
pub fn walk_in<'a>(mounts: &'a [Attachment], path: &[String]) -> Option<Vec<&'a Attachment>> {
    let mut chain = Vec::with_capacity(path.len());
    let mut below = mounts;
    for socket in path {
        let found = below.iter().find(|a| a.socket == *socket)?;
        chain.push(found);
        below = &found.attachments;
    }
    Some(chain)
}

/// The frame of the attachment at `path` below the model `asset` with `mounts` mounted on it,
/// relative to that model's own axes: for each attachment of the chain the frame of its socket
/// on the model it is mounted on, then the attachment's scale (the chain of [`compose`]
/// without the entity's frame). `Some` the identity for an empty `path` (the model itself); `None` when the
/// path names no attachment or a socket of the chain was not measured.
pub fn frame_below(
    asset: &str,
    mounts: &[Attachment],
    sockets: &Sockets,
    path: &[String],
) -> Option<DMat4> {
    let chain = walk_in(mounts, path)?;
    let mut frame = DMat4::IDENTITY;
    let mut parent_asset = asset;
    for attachment in chain {
        let socket = sockets.get(parent_asset)?.get(&attachment.socket)?;
        frame *= socket_frame(socket);
        frame *= DMat4::from_scale(DVec3::splat(attachment.scale));
        parent_asset = attachment.asset.as_str();
    }
    Some(frame)
}

/// Every attachment of a list, depth first, in the order it is given ([`shown`] below a model
/// that is not an entity's own, as [`walk_in`] is [`walk`]).
pub fn shown_in(mounts: &[Attachment]) -> Vec<Shown> {
    let mut out = Vec::new();
    shown_below(&[], mounts, &mut out);
    out
}

/// The entity's model frame: its position, how it is turned and its scale, and the model's
/// scale, as a column-major matrix. An upright entity gives the frame of its yaw, as before
/// the tilt existed.
pub fn entity_frame(entity: &Entity, model: &Model) -> DMat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::from_array(entity.scale.times([model.scale; 3])),
        entity.orientation().quaternion(),
        DVec3::from_array(entity.position),
    )
}

/// The socket's frame as a matrix: its rotation, then its position.
pub(crate) fn socket_frame(socket: &Socket) -> DMat4 {
    DMat4::from_rotation_translation(
        DQuat::from_array(socket.rotation),
        DVec3::from_array(socket.position),
    )
}

/// Where an attachment lands in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The origin of the attachment (where it meets its socket), world metres.
    pub position: [f64; 3],
    /// Its turn in the world: a unit quaternion `[x, y, z, w]`, the entity's turn (yaw,
    /// pitch and roll) and every socket's turn of the chain, multiplied.
    pub rotation: [f64; 4],
    /// Its scale along its own axes: the lengths of the frame's axes, when they are at right
    /// angles to each other. `None` when the entity is scaled per axis and a socket of the
    /// chain turns by another angle than a right angle: the frame is then skewed, and no
    /// single scale along its own axes describes it ([`Placed::matrix`] is right all the
    /// same).
    pub scale: Option<[f64; 3]>,
    /// Its model-to-world matrix, column-major.
    pub matrix: [f64; 16],
}

/// The chain from the entity's frame to the attachment at `path`: its matrix (the entity's
/// frame, then for each attachment the socket's frame and the attachment's scale) and its
/// turn (the entity's yaw, then each socket's turn). The turn is composed on its own: read
/// back from the matrix it would be wrong wherever a scale per axis meets a turn.
fn compose(
    entity: &Entity,
    model: &Model,
    sockets: &Sockets,
    path: &[String],
) -> Option<(DMat4, DQuat)> {
    let chain = walk(model, path)?;
    let mut frame = entity_frame(entity, model);
    let mut turn = entity.orientation().quaternion();
    let mut parent_asset = model.asset.as_str();
    for attachment in chain {
        let socket = sockets.get(parent_asset)?.get(&attachment.socket)?;
        frame *= socket_frame(socket);
        frame *= DMat4::from_scale(DVec3::splat(attachment.scale));
        turn *= DQuat::from_array(socket.rotation);
        parent_asset = attachment.asset.as_str();
    }
    // A turn is a unit quaternion; the sockets' turns are too, up to rounding.
    let length_sq = turn.length_squared();
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return None;
    }
    if length_sq != 1.0 {
        turn *= 1.0 / length_sq.sqrt();
    }
    Some((frame, turn))
}

/// Where the attachment at `path` below `entity`'s model lands (the origin of the attachment
/// is its socket; [`Placed::matrix`] is its model-to-world matrix). `None` for an empty `path`,
/// when the path names no attachment, when a socket of the chain was not measured (the host
/// has not handed the sockets of that asset over), or when a number is not finite.
pub fn place(entity: &Entity, model: &Model, sockets: &Sockets, path: &[String]) -> Option<Placed> {
    if path.is_empty() {
        return None;
    }
    let (frame, rotation) = compose(entity, model, sockets, path)?;
    placed(frame, rotation)
}

/// Where the socket `path` names lands, world axes: the chain of attachments below `entity`'s
/// model (every name but the last, as [`place`] walks them) to the model that has the socket,
/// then the socket's own frame there: the rest frame a mount on it gets before its own scale
/// (where [`place`] puts a mount, less that scale), and what a posed body moves. `None` for an
/// empty `path`, and as [`place`] when a name names no attachment or socket, or a socket was
/// not measured.
pub fn socket_place(
    entity: &Entity,
    model: &Model,
    sockets: &Sockets,
    path: &[String],
) -> Option<Placed> {
    let (name, below) = path.split_last()?;
    let chain = walk(model, below)?;
    let (mut frame, mut turn) = (
        entity_frame(entity, model),
        entity.orientation().quaternion(),
    );
    let mut asset = model.asset.as_str();
    for attachment in chain {
        let socket = sockets.get(asset)?.get(&attachment.socket)?;
        frame *= socket_frame(socket);
        frame *= DMat4::from_scale(DVec3::splat(attachment.scale));
        turn *= DQuat::from_array(socket.rotation);
        asset = attachment.asset.as_str();
    }
    let socket = sockets.get(asset)?.get(name)?;
    frame *= socket_frame(socket);
    turn *= DQuat::from_array(socket.rotation);
    let length_sq = turn.length_squared();
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return None;
    }
    if length_sq != 1.0 {
        turn *= 1.0 / length_sq.sqrt();
    }
    placed(frame, turn)
}

/// [`Placed`] of a chain's matrix and turn, `None` when a number is not finite.
fn placed(frame: DMat4, rotation: DQuat) -> Option<Placed> {
    let position = frame.w_axis.truncate().to_array();
    let matrix = frame.to_cols_array();
    // The frame's axes: their lengths are the scale along the attachment's own axes when the
    // axes are at right angles to each other. A scale per axis under a turn that is not a
    // right angle skews them ([`Placed::scale`] is then `None`): the frame is right, a single
    // turn and scale read from it would not be.
    let (x, y, z) = (
        frame.x_axis.truncate(),
        frame.y_axis.truncate(),
        frame.z_axis.truncate(),
    );
    let at_right_angles = |a: DVec3, b: DVec3| a.dot(b).abs() <= 1e-9 * a.length() * b.length();
    let scale = (at_right_angles(x, y) && at_right_angles(x, z) && at_right_angles(y, z))
        .then(|| [x.length(), y.length(), z.length()]);
    let finite = position
        .iter()
        .chain(&rotation.to_array())
        .all(|v| v.is_finite())
        && scale.is_none_or(|s| s.iter().all(|v| v.is_finite()))
        && matrix.iter().all(|v| v.is_finite());
    if !finite {
        return None;
    }
    Some(Placed {
        position,
        rotation: rotation.to_array(),
        scale,
        matrix,
    })
}

/// The collider of the attachment at `path` below `model`, where the attachment lands in the
/// world ([`place`]): its centre, its half extents along its own axes (its `size`, half each,
/// times the scale of the chain, the model's and the entity's, axis by axis) and its turn.
/// `None` for an empty `path`, an attachment without a collider, a path that names no
/// attachment, a socket of the chain that was not measured, or a number that is not finite.
pub fn collider(
    entity: &Entity,
    model: &Model,
    sockets: &Sockets,
    path: &[String],
) -> Option<ColliderBox> {
    let mut found = None;
    visit_colliders(entity, model, sockets, &mut |of, collider| {
        if found.is_none() && of.iter().copied().eq(path.iter().map(String::as_str)) {
            found = Some(collider);
        }
    });
    found
}

/// Calls `visit` with every attachment of `model` that declares a collider, depth first in
/// the order the file lists them ([`shown`]'s order): its path (the socket names, from the
/// entity's model down) and its box where it lands in the world, as [`collider`] gives the
/// one at a path. Nothing is allocated: an entity without such an attachment costs a walk
/// over its mount tree. A socket of a chain that was not measured ends its branch, as
/// [`collider`] gives `None` there.
pub fn visit_colliders<'m>(
    entity: &Entity,
    model: &'m Model,
    sockets: &Sockets,
    visit: &mut impl FnMut(&[&'m str], ColliderBox),
) {
    visit_from(
        entity_frame(entity, model),
        entity.orientation().quaternion(),
        &model.asset,
        &model.attachments,
        sockets,
        Path::new(),
        visit,
    );
}

/// [`collider_below`] for every attachment that declares a collider, as [`visit_colliders`]
/// visits them: the path and the box in the entity's own frame.
pub fn visit_colliders_below<'m>(
    entity: &Entity,
    model: &'m Model,
    sockets: &Sockets,
    visit: &mut impl FnMut(&[&'m str], ColliderBox),
) {
    visit_from(
        DMat4::from_scale(DVec3::from_array(entity.scale.times([model.scale; 3]))),
        DQuat::IDENTITY,
        &model.asset,
        &model.attachments,
        sockets,
        Path::new(),
        visit,
    );
}

/// The path of the attachment a walk of the mount tree is at: the socket names from the
/// model down, as many as [`Path::depth`] says, without an allocation.
struct Path<'m> {
    names: [&'m str; MAX_ATTACHMENT_DEPTH],
    depth: usize,
}

impl<'m> Path<'m> {
    /// The path of the model itself: empty.
    fn new() -> Path<'m> {
        Path {
            names: [""; MAX_ATTACHMENT_DEPTH],
            depth: 0,
        }
    }

    /// The names of the attachment the walk is at.
    fn as_slice(&self) -> &[&'m str] {
        self.names.get(..self.depth).unwrap_or(&[])
    }

    /// The path of a mount on the attachment the walk is at: its name after theirs; `None`
    /// at the deepest the tree may be ([`MAX_ATTACHMENT_DEPTH`]).
    fn below(&self, socket: &'m str) -> Option<Path<'m>> {
        let depth = self
            .depth
            .checked_add(1)
            .filter(|d| *d <= MAX_ATTACHMENT_DEPTH)?;
        let mut below = Path {
            names: self.names,
            depth,
        };
        *below.names.get_mut(self.depth)? = socket;
        Some(below)
    }
}

/// [`visit_colliders`] below the model `parent_asset`: `frame` and `turn` are the entity's
/// (or, below, its scale alone) with every attachment of the chain so far in them already;
/// for each mount the socket's frame and its scale are multiplied in for it and for what is
/// mounted on it, and its socket's name follows those of `path`.
fn visit_from<'m>(
    frame: DMat4,
    turn: DQuat,
    parent_asset: &str,
    mounts: &'m [Attachment],
    sockets: &Sockets,
    path: Path<'m>,
    visit: &mut impl FnMut(&[&'m str], ColliderBox),
) {
    let Some(measured) = sockets.get(parent_asset) else {
        return;
    };
    for attachment in mounts {
        let Some(socket) = measured.get(&attachment.socket) else {
            continue;
        };
        let mount_frame =
            frame * socket_frame(socket) * DMat4::from_scale(DVec3::splat(attachment.scale));
        let mut mount_turn = turn * DQuat::from_array(socket.rotation);
        // A turn is a unit quaternion; the sockets' turns are too, up to rounding.
        let length_sq = mount_turn.length_squared();
        if !length_sq.is_finite() || length_sq <= 0.0 {
            continue;
        }
        if length_sq != 1.0 {
            mount_turn *= 1.0 / length_sq.sqrt();
        }
        let Some(below) = path.below(&attachment.socket) else {
            continue;
        };
        if let Some(collider) = &attachment.collider
            && let Some(placed) = collider_in(&mount_frame, mount_turn, collider)
        {
            visit(below.as_slice(), placed);
        }
        visit_from(
            mount_frame,
            mount_turn,
            &attachment.asset,
            &attachment.attachments,
            sockets,
            below,
            visit,
        );
    }
}

/// [`collider`] in the entity's own frame (its base the origin, unturned): what a body of
/// the entity is built from, as the entity's `shape` is. `None` as [`collider`].
pub fn collider_below(
    entity: &Entity,
    model: &Model,
    sockets: &Sockets,
    path: &[String],
) -> Option<ColliderBox> {
    let mut found = None;
    visit_colliders_below(entity, model, sockets, &mut |of, collider| {
        if found.is_none() && of.iter().copied().eq(path.iter().map(String::as_str)) {
            found = Some(collider);
        }
    });
    found
}

/// A collider in the frame `frame` (the attachment's model-to-frame matrix, scales and
/// turns of the whole chain in it) turned by `turn`: its centre where the frame sends its
/// offset, its half extents its size's half times the length of each of the frame's axes (a
/// frame skewed by a scale per axis under a turn that is not a right angle gives the lengths
/// all the same: an approximation, as [`Placed::scale`] says), its turn the unit `turn`.
/// `None` when a number is not finite or a half extent is not above 0.
fn collider_in(frame: &DMat4, turn: DQuat, collider: &AttachmentCollider) -> Option<ColliderBox> {
    let centre = frame.transform_point3(DVec3::from_array(collider.offset));
    let axis_length = |axis: DVec3| (axis.x * axis.x + axis.y * axis.y + axis.z * axis.z).sqrt();
    let (x, y, z) = (
        axis_length(frame.x_axis.truncate()),
        axis_length(frame.y_axis.truncate()),
        axis_length(frame.z_axis.truncate()),
    );
    let half = [
        collider.size[0] * 0.5 * x,
        collider.size[1] * 0.5 * y,
        collider.size[2] * 0.5 * z,
    ];
    let rotation = turn.to_array();
    let finite = centre
        .to_array()
        .iter()
        .chain(&half)
        .chain(&rotation)
        .all(|v| v.is_finite());
    (finite && half.iter().all(|h| *h > 0.0)).then_some(ColliderBox {
        center: centre.to_array(),
        half,
        rotation,
    })
}

/// How a collider placed by [`collider`] is turned, as the angles a `ModelBox` is turned by
/// ([`Orientation::of_quaternion`]), with a pitch or a roll below [`BOX_ANGLE_NOISE_DEG`]
/// read as none: an attachment on an upright entity, on a socket that turns by nothing, is
/// an upright box.
pub(crate) fn collider_orientation(rotation: [f64; 4]) -> Orientation {
    let orientation = Orientation::of_quaternion(DQuat::from_array(rotation));
    let noise = |angle: f64| {
        if angle.abs() < BOX_ANGLE_NOISE_DEG {
            0.0
        } else {
            angle
        }
    };
    Orientation {
        yaw_deg: orientation.yaw_deg,
        pitch_deg: noise(orientation.pitch_deg),
        roll_deg: noise(orientation.roll_deg),
    }
}

/// One attachment of a model, by its path: what shows its asset.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// Its path: the chain of socket names from the entity's model.
    pub path: Vec<String>,
    /// Its asset.
    pub asset: String,
    /// Its own scale.
    pub scale: f64,
}

/// The names of the nodes of the model at `path` that the attachments mounted on it hide,
/// sorted, each once: what each mount's socket declares of the model it is mounted on
/// ([`Socket::hides`]). The entity's own model for an empty `path`, else the attachment at
/// `path`. Nothing for a path that names no attachment, and for a mount whose socket was not
/// measured: the nodes are drawn then. Taken off, a mount hides nothing.
pub fn hidden_nodes(model: &Model, sockets: &Sockets, path: &[String]) -> Vec<String> {
    // The model at `path`: the entity's own for an empty path, else the attachment there.
    let (asset, mounts) = match path.split_last() {
        None => (model.asset.as_str(), &model.attachments),
        Some(_) => match walk(model, path).and_then(|chain| chain.last().copied()) {
            Some(attachment) => (attachment.asset.as_str(), &attachment.attachments),
            None => return Vec::new(),
        },
    };
    hidden_nodes_in(asset, mounts, sockets)
}

/// [`hidden_nodes`] below a model that is not an entity's own: `mounts` is what is mounted on
/// the model `asset` (as [`walk_in`] takes them).
pub fn hidden_nodes_in(asset: &str, mounts: &[Attachment], sockets: &Sockets) -> Vec<String> {
    let mut names = BTreeSet::new();
    for mount in mounts {
        if let Some(declared) = sockets
            .get(asset)
            .and_then(|measured| measured.get(&mount.socket))
        {
            names.extend(declared.hides.iter().cloned());
        }
    }
    names.into_iter().collect()
}

/// The attachment among `mounts` (what is mounted on one model) that a mount on `socket`
/// cannot stand beside, as the host measured that model's sockets ([`Socket::covers`]): the
/// one on a socket that covers `socket`, else the one on a socket that `socket` covers.
/// Covering is mutual: whichever of the two sockets was filled first, the other refuses. `None`
/// when the way is free: a socket that declares nothing covers nothing and is covered by none,
/// and a model whose sockets were not measured is in nobody's way. An attachment on `socket`
/// itself is not in the way: a socket holds one attachment, which is another refusal.
pub fn in_the_way<'a>(
    mounts: &'a [Attachment],
    sockets: &BTreeMap<String, Socket>,
    socket: &str,
) -> Option<&'a Attachment> {
    let covers = |a: &str, b: &str| {
        sockets
            .get(a)
            .is_some_and(|s| s.covers.iter().any(|c| c == b))
    };
    mounts
        .iter()
        .find(|m| m.socket != socket && (covers(&m.socket, socket) || covers(socket, &m.socket)))
}

/// Every attachment of `model`, depth first, in the order the file lists them: what the
/// renderer and the browser fetch, each once.
pub fn shown(model: &Model) -> Vec<Shown> {
    shown_in(&model.attachments)
}

/// [`shown_in`] below `prefix`.
fn shown_below(prefix: &[String], list: &[Attachment], out: &mut Vec<Shown>) {
    for a in list {
        let mut path = prefix.to_vec();
        path.push(a.socket.clone());
        out.push(Shown {
            path: path.clone(),
            asset: a.asset.clone(),
            scale: a.scale,
        });
        shown_below(&path, &a.attachments, out);
    }
}

/// Calls `visit` with the asset of every attachment of `list` (a model's, a weapon slot's) and
/// of what is mounted on it, depth first, in the order the file lists them.
pub fn visit_attached<'a>(list: &'a [Attachment], visit: &mut impl FnMut(&'a str)) {
    for a in list {
        visit(&a.asset);
        visit_attached(&a.attachments, visit);
    }
}

/// Calls `visit` with the asset of every attachment of `model`, depth first, in the order the
/// file lists them (as [`shown`] gives them, without their paths): the models an entity shows
/// besides its own. An asset mounted twice is visited twice; the model's own asset is not
/// visited.
pub fn visit_assets<'a>(model: &'a Model, visit: &mut impl FnMut(&'a str)) {
    visit_attached(&model.attachments, visit);
    // The gear a character wears is shown besides its own model too: each item's mesh and the
    // meshes of its variants.
    for worn in &model.wears {
        visit(&worn.mesh);
        for mesh in worn.variants.values() {
            visit(mesh);
        }
    }
}

/// The scale the levels of detail of the attachment at `path` follow: the entity's largest,
/// the model's and every attachment's of the chain; for an empty `path` the entity's own model.
pub fn chain_scale(entity: &Entity, model: &Model, path: &[String]) -> f64 {
    walk(model, path)
        .map(|chain| chain.iter().map(|a| a.scale).product::<f64>())
        .unwrap_or(1.0)
        * model.scale
        * entity.scale.largest()
}
