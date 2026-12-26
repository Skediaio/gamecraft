//! What the engine will do with one model file, for `model.check` (`docs/control-protocol.md`):
//! its nodes, sockets, clips and levels of detail, its skins checked against the canonical
//! skeleton ([`crate::rig_check`]), its materials and the textures they use, the extensions it
//! uses that the engine reads, those it approximates and those it leaves out
//! ([`crate::features`]), the problems in sentences, and a verdict: what a character wearing
//! the model is drawn as. Pure: the bytes are given, as the
//! files beside a `.gltf` and the joint map are ([`check`]). With the wheels and seats of a
//! `vehicle` component the file is checked against the glTF conventions of a vehicle's model
//! too ([`vehicle_check`]): the nodes of its wheels and hubs, its seats and cameras as
//! sockets, its collision shapes.
//!
//! The verdict is the rig check's ([`crate::rig_check::Verdict`]) with what the file itself
//! makes of it: a file the host's reader cannot read is `refused` (a character wearing it is
//! the magenta box, with the reason), an extension left out or a skin the reader refused is a
//! problem. Every hostile file is a sentence, never a panic: the readers it calls check every
//! accessor first ([`crate::model::inspect`], [`crate::skin::read`]).

use crate::features::{self, Tangents, UvTransform};
use crate::lod;
use crate::model::{self, ModelSummary, decode_uri, open, split_glb};
use crate::rig_check::{self, RigCheck, Verdict};
use crate::skin;
use serde::Serialize;
use std::collections::BTreeMap;

/// Most nodes a report lists; the rest it counts ([`ModelReport::nodes_total`]).
pub const MAX_LISTED_NODES: usize = 1024;
/// Most materials a report lists.
pub const MAX_LISTED_MATERIALS: usize = 256;

/// One node of the file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NodeEntry {
    /// Its name (`node <i>` without one).
    pub name: String,
    /// Its parent, by name; `None` for a root.
    pub parent: Option<String>,
    /// Whether it shows a mesh.
    pub mesh: bool,
    /// Whether it is a joint of a skin.
    pub joint: bool,
    /// What is worth knowing of the node and changes nothing: the keys of its
    /// `extras.gamecraft` the engine does not read, a pack's own notes beside its data
    /// (2026-12-04), one sentence each. Empty for most nodes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A socket of the model.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SocketEntry {
    /// Its node's name, `socket_` and the rest (attachments name it by the rest).
    pub name: String,
    /// Where it is in the model at rest, metres.
    pub position: [f64; 3],
    /// How it is turned, `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// The joint it lies under, when it lies under one; it follows that joint on a wearer.
    pub joint: Option<String>,
    /// Its frame in that joint: the position, metres.
    pub local_position: [f64; 3],
    /// Its frame in that joint: the rotation, `[x, y, z, w]`.
    pub local_rotation: [f64; 4],
}

/// A clip of the file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClipEntry {
    /// Its name.
    pub name: String,
    /// Its duration, seconds.
    pub duration_s: f64,
    /// Its channels.
    pub channels: usize,
    /// How many joints of the skins it moves.
    pub joints: usize,
    /// When its left hand holds which part of a weapon the body reloads
    /// ([`skin::HandSpan`]); left out for a clip that says nothing of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_hand: Vec<serde_json::Value>,
}

/// The levels of detail found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LodEntry {
    /// How many levels the file has (1 without any).
    pub levels: usize,
    /// The levels that draw, finest first.
    pub drawn: Vec<usize>,
    /// Triangles of each drawn level.
    pub triangles: Vec<u64>,
    /// How they were found: `names` (`_LOD<n>`), `msft_lod` or `mixed`; `None` with one level.
    pub source: Option<&'static str>,
}

/// A material of the file and the textures it uses.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MaterialEntry {
    /// Its name (`material <i>` without one).
    pub name: String,
    /// Its textures, by role (`base_color`, `normal`, `metallic_roughness`, `occlusion`,
    /// `emissive`): the image's name or file, else `image <i>`.
    pub textures: BTreeMap<&'static str, String>,
    /// Its alpha mode: `opaque`, `mask` or `blend`.
    pub alpha: &'static str,
    /// The transform its texture coordinates are mapped with (`KHR_texture_transform`): the one
    /// every texture of the material shares, else that of its base colour texture (the others
    /// are said in `problems`); `None` without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture_transform: Option<UvTransform>,
    /// Its `KHR_materials_transmission` factor; `None` without the extension. It is drawn as
    /// thin glass (`notes`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transmission: Option<f32>,
    /// The renderer's thin glass: transmissive, or named like glass.
    pub glass: bool,
    /// The file's `TANGENT` of the meshes that draw with the material, for a normal-mapped
    /// one: those it is read for (`file`) and those whose normal map is shaded in a frame built
    /// per pixel (`derivatives`); `None` for a material without a normal map, left out of the
    /// JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tangents: Option<Tangents>,
}

/// The extensions of the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ExtensionsEntry {
    /// Those it uses that the engine reads as they are.
    pub read: Vec<String>,
    /// Those it uses that the engine reads as a stated approximation, said per material in
    /// `problems` and `notes` (`design/projects.md`, *What a glTF file may assume*).
    pub approximated: Vec<String>,
    /// Those it uses that the engine leaves out.
    pub left_out: Vec<String>,
    /// Those it requires (a subset of the three above).
    pub required: Vec<String>,
}

/// What [`check`] found: the answer of `model.check`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelReport {
    /// The file, as the caller named it.
    pub file: String,
    /// What a character wearing the model is drawn as.
    pub verdict: Verdict,
    /// Whether the file could be read at all.
    pub readable: bool,
    /// Triangles of the finest level.
    pub triangles: u64,
    /// The bounding box at rest: `[min, max]`, metres.
    pub bounds: Option<[[f64; 3]; 2]>,
    /// The nodes, in the order of the file (at most [`MAX_LISTED_NODES`]).
    pub nodes: Vec<NodeEntry>,
    /// How many nodes the file has.
    pub nodes_total: usize,
    /// The sockets, by name.
    pub sockets: Vec<SocketEntry>,
    /// The clips.
    pub clips: Vec<ClipEntry>,
    /// The levels of detail.
    pub lod: Option<LodEntry>,
    /// Each skin against the canonical skeleton.
    pub skins: Vec<RigCheck>,
    /// The materials (at most [`MAX_LISTED_MATERIALS`]).
    pub materials: Vec<MaterialEntry>,
    /// The extensions it uses, read and left out.
    pub extensions: ExtensionsEntry,
    /// Whether a joint map file was applied.
    pub joint_map: bool,
    /// What is wrong, one sentence each, naming the file, the mesh or joint and the fix.
    pub problems: Vec<String>,
    /// What is worth knowing and changes nothing.
    pub notes: Vec<String>,
    /// The file against the glTF conventions of a vehicle's model
    /// (`docs/design/physics.md`, *Vehicles*, *The model of a vehicle*), when the caller gave
    /// the wheels and seats of the `vehicle` component it is for ([`check_as_vehicle`]):
    /// `None` for a model checked on its own, and left out of the JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<VehicleCheck>,
    /// What the clip list beside the model gave ([`crate::retarget`],
    /// `docs/design/mocap.md`), when its bytes were handed over with the model: its recipes,
    /// built onto the model's skeleton as the renderer builds them. Left out without a list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_list: Option<ClipListEntry>,
    /// The file as a weapon against the character's model the caller named
    /// ([`reload_check`]): left out of the JSON for a model checked on its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reload: Option<ReloadCheck>,
    /// What the file says of how it is held, for [`reload_check`].
    #[serde(skip)]
    pub held: gamecraft_world::HeldModel,
}

/// What the clip list beside a model gave.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ClipListEntry {
    /// The clips built, in the list's order: the file and the animation each recipe names,
    /// and what the retargeting found (a [`crate::retarget::Report`]: the mapping, the scale,
    /// the speed, the contacts, the notes).
    pub clips: Vec<serde_json::Value>,
    /// The recipes not built, a sentence each; the report's `problems` hold them too.
    pub problems: Vec<String>,
}

impl ModelReport {
    /// The answer as JSON.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_else(|e| {
            serde_json::json!({"file": self.file, "verdict": "refused", "problems": [
                format!("the report of {} could not be written as JSON: {e}", self.file)
            ]})
        })
    }

    /// A report of a file that cannot be read: refused, with the reason.
    fn unreadable(file: &str, why: &str) -> ModelReport {
        ModelReport {
            file: file.to_string(),
            verdict: Verdict::Refused,
            readable: false,
            triangles: 0,
            bounds: None,
            nodes: Vec::new(),
            nodes_total: 0,
            sockets: Vec::new(),
            clips: Vec::new(),
            lod: None,
            skins: Vec::new(),
            materials: Vec::new(),
            extensions: ExtensionsEntry::default(),
            joint_map: false,
            problems: vec![format!(
                "{file} cannot be read: {why}; a character wearing it is drawn as a small magenta \
                 box"
            )],
            notes: Vec::new(),
            vehicle: None,
            clip_list: None,
            reload: None,
            held: gamecraft_world::HeldModel::default(),
        }
    }
}

/// Checks the model `bytes` (a `.glb`, or a `.gltf` whose files `resource` gives by their path
/// relative to the model's folder) as the engine reads it, with the joint map file's bytes
/// `joint_map` when there is one beside it ([`rig_check::JOINT_MAP_SUFFIX`]). `file` names
/// the model in the sentences. Never fails and never panics: a file that cannot be read is a
/// report with the verdict `refused` and the reason.
pub fn check(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    joint_map: Option<&[u8]>,
    file: &str,
) -> ModelReport {
    check_with(bytes, resource, joint_map, None, file)
}

/// [`check`] of the model of a vehicle: besides everything [`check`] reads, the file is
/// checked against the wheels and seats of the `vehicle` component it is for (`shape`;
/// [`vehicle_check`]): a missing wheel node or seat socket is a problem, so the verdict is
/// `drawn_with_problems`, and the report's `vehicle` says what was found. A file without the
/// vehicle's nodes is still a report of a model, never a refusal.
pub fn check_as_vehicle(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    joint_map: Option<&[u8]>,
    shape: &VehicleShape,
    file: &str,
) -> ModelReport {
    check_with(bytes, resource, joint_map, Some(shape), file)
}

/// Both checks over the same reading of the file.
fn check_with(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    joint_map: Option<&[u8]>,
    shape: Option<&VehicleShape>,
    file: &str,
) -> ModelReport {
    let summary = match model::inspect(bytes, resource) {
        Ok(summary) => summary,
        Err(why) => return ModelReport::unreadable(file, &why),
    };
    match details(bytes, resource, joint_map, file, &summary) {
        Ok(mut report) => {
            if let Some(shape) = shape {
                let vehicle = vehicle_check(&summary, shape, file);
                if !vehicle.problems.is_empty() {
                    report.verdict = Verdict::DrawnWithProblems;
                }
                report.problems.extend(vehicle.problems.iter().cloned());
                report.notes.extend(vehicle.notes.iter().cloned());
                report.vehicle = Some(vehicle);
            }
            report
        }
        Err(why) => ModelReport::unreadable(file, &why),
    }
}

/// What a vehicle's model is checked against: the wheels and the seats of its `vehicle`
/// component. The command reads it from the component the caller gives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct VehicleShape {
    /// How many wheels the component lists: their nodes are `wheel_0` to `wheel_{n - 1}`,
    /// each over its `hub_<i>`.
    pub wheels: usize,
    /// The ids of its seats, in their order: their sockets are `socket_seat_<id>`.
    pub seats: Vec<String>,
}

/// Most nodes under a vehicle's wheels that are not drawn a check names; the rest it counts.
pub const MAX_LEFT_OF_WHEELS: usize = 16;

/// The nodes of one wheel of a vehicle's model, as [`vehicle_check`] found them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WheelNodes {
    /// The wheel's index among the component's wheels.
    pub index: usize,
    /// The node that steers and spins with the wheel, and everything under it, when the file
    /// has it: `wheel_<i>`, else its first level of detail (`wheel_<i>_LOD<n>`); `None` and the
    /// picture draws a cylinder.
    pub wheel: Option<String>,
    /// The node it hangs in, which steers and does not spin; `None` when the wheel steers and
    /// spins as one.
    pub hub: Option<String>,
}

/// The sockets of one seat of a vehicle's model, as [`vehicle_check`] found them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SeatSockets {
    /// The seat's id.
    pub id: String,
    /// `socket_seat_<id>`, when the file has it.
    pub seat: Option<String>,
    /// `socket_camera_<id>`, when the file has it.
    pub camera: Option<String>,
}

/// What [`vehicle_check`] found in a vehicle's model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VehicleCheck {
    /// Each wheel of the component, in its order, and the nodes the file has for it.
    pub wheels: Vec<WheelNodes>,
    /// Each seat of the component, in its order, and the sockets the file has for it.
    pub seats: Vec<SeatSockets>,
    /// The nodes named `*_collider`: the collision shapes of the vehicle, as the `mesh`
    /// collider reads them. Empty when the file has none (the body then collides as the
    /// model's bounding box, said in `notes`).
    pub colliders: Vec<String>,
    /// What is wrong: a wheel without its node, a node under a wheel that is not drawn with
    /// it, a seat without its socket, a node or a socket that looks like one and is none. One sentence each, naming the file and the nearest
    /// valid name. The report's verdict is `drawn_with_problems` while there is any.
    pub problems: Vec<String>,
    /// What is worth knowing and changes nothing: a wheel without a hub, a seat without a
    /// camera socket, a model without collision nodes.
    pub notes: Vec<String>,
}

/// A clip a weapon names for the body that reloads it, as [`reload_check`] found it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReloadClip {
    /// Its name, as the weapon gives it.
    pub name: String,
    /// Whether it is the one for a weapon that ran empty.
    pub empty: bool,
    /// Whether the body's model has it; without it the engine's own reload is drawn.
    pub found: bool,
    /// When its left hand holds which part of the weapon.
    pub left_hand: Vec<serde_json::Value>,
}

/// What [`reload_check`] found of a weapon's model and the body that is to hold it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ReloadCheck {
    /// The body's file, as the caller named it.
    pub body: String,
    /// The clips the weapon names (`extras.gamecraft.hold`, `reload_clip` and
    /// `reload_empty_clip`).
    pub clips: Vec<ReloadClip>,
    /// What is wrong, one sentence each: a clip the body has not, a joint of an arm or of a
    /// finger it has not, a part a hand takes that the weapon has no socket for.
    pub problems: Vec<String>,
    /// What is worth knowing and changes nothing.
    pub notes: Vec<String>,
}

/// Checks a weapon's model against the model of a character that is to hold and reload it
/// (`docs/design/held-weapon.md`, *Hands on a weapon* and *A reload the body plays*), both as
/// [`check_with_clips`] read them. Nothing here fails: what is missing is a sentence, and the
/// picture does without it as the sentence says.
pub fn reload_check(weapon: &ModelReport, body: &ModelReport) -> ReloadCheck {
    let mut found = ReloadCheck {
        body: body.file.clone(),
        ..ReloadCheck::default()
    };
    if !weapon.readable || !body.readable {
        let file = if body.readable { weapon } else { body };
        found.problems.push(format!(
            "{} cannot be read, so the hands on the weapon are not checked",
            file.file
        ));
        return found;
    }
    // The clips of the body: those of the list beside it in front, as the renderer has them.
    let listed = body.clip_list.iter().flat_map(|list| &list.clips);
    let mut clips: Vec<(&str, Vec<serde_json::Value>)> = listed
        .filter_map(|clip| {
            let spans = clip.get("left_hand").and_then(|v| v.as_array());
            Some((
                clip.get("name")?.as_str()?,
                spans.cloned().unwrap_or_default(),
            ))
        })
        .collect();
    clips.extend(
        body.clips
            .iter()
            .map(|c| (c.name.as_str(), c.left_hand.clone())),
    );
    let socket = |report: &ModelReport, name: &str| {
        let node = format!("{}{name}", gamecraft_world::attachments::SOCKET_PREFIX);
        report
            .sockets
            .iter()
            .any(|s| s.name == node || s.name == name)
    };
    let names = [
        (false, &weapon.held.reload_clip),
        (true, &weapon.held.reload_empty_clip),
    ];
    for (empty, name) in names {
        let Some(name) = name else { continue };
        let clip = clips.iter().find(|(own, _)| own == name);
        if clip.is_none() {
            let mut own: Vec<&str> = clips.iter().map(|(name, _)| *name).collect();
            own.sort_unstable();
            found.problems.push(format!(
                "{}: its reload names the clip `{name}`, which {} does not have (its clips are: \
                 {}); the engine's own reload is drawn",
                weapon.file,
                body.file,
                if own.is_empty() {
                    "none".to_string()
                } else {
                    own.join(", ")
                }
            ));
        }
        let left_hand = clip.map(|(_, spans)| spans.clone()).unwrap_or_default();
        // A part the hand takes by the clip, which the weapon has to say the place of.
        for (part, sockets) in [
            ("handguard", &["handguard"][..]),
            ("magazine", &["magazine_grip", "magazine_well"][..]),
            ("charging_handle", &["handle_grip", "charging_handle"][..]),
        ] {
            let held = left_hand
                .iter()
                .any(|span| span.get("on").and_then(|on| on.as_str()) == Some(part));
            if held && !sockets.iter().any(|s| socket(weapon, s)) {
                found.problems.push(format!(
                    "{}: the clip `{name}` puts the left hand on the {part}, and the weapon has \
                     no `socket_{}`; the hand goes where the clip has it",
                    weapon.file,
                    sockets.join("` or `socket_")
                ));
            }
        }
        found.clips.push(ReloadClip {
            name: name.clone(),
            empty,
            found: clip.is_some(),
            left_hand,
        });
    }
    if found.clips.is_empty() {
        found.notes.push(format!(
            "{} names no `reload_clip` in its `extras.gamecraft.hold`: the engine's own reload \
             is drawn",
            weapon.file
        ));
    }
    // The joints of the body: the arms for any hold, the fingers the weapon closes.
    let missing: &[String] = body.skins.first().map_or(&[], |skin| &skin.missing);
    let lacks = |joint: &String| missing.contains(joint);
    if body.skins.is_empty() {
        found.problems.push(format!(
            "{} has no skin, so no hands to hold a weapon",
            body.file
        ));
    }
    let arms: Vec<String> = ["r", "l"]
        .iter()
        .flat_map(|side| ["upperarm", "lowerarm", "hand"].map(|bone| format!("{bone}_{side}")))
        .filter(lacks)
        .collect();
    if !arms.is_empty() {
        found.problems.push(format!(
            "{} has no joint `{}`: the weapon hangs at its hand and no reload is drawn",
            body.file,
            arms.join("`, `")
        ));
    }
    let mut fingers: Vec<String> = Vec::new();
    for (socket, said) in &weapon.held.fingers {
        let side = if socket == "grip_r" { "r" } else { "l" };
        for (finger, joints) in gamecraft_world::held::FINGER_NAMES.iter().zip(said.deg) {
            if joints.is_some() {
                fingers.extend((1..=3).map(|k| format!("{finger}_0{k}_{side}")));
            }
        }
    }
    fingers.retain(lacks);
    fingers.sort_unstable();
    fingers.dedup();
    if !fingers.is_empty() {
        found.problems.push(format!(
            "{} has no joint `{}`, which {} says how far to close; they stay as they are",
            body.file,
            fingers.join("`, `"),
            weapon.file
        ));
    }
    for (report, socket_name, without) in [
        (body, "hand_l", "the left hand does not go onto the weapon"),
        (
            weapon,
            "handguard",
            "a character holds it in the right hand only",
        ),
    ] {
        if !socket(report, socket_name) {
            found.problems.push(format!(
                "{} has no `socket_{socket_name}`: {without}",
                report.file
            ));
        }
    }
    found
}

/// Checks the model `summary` read against the glTF conventions of a vehicle's model
/// (`docs/design/physics.md`, *Vehicles*, *The model of a vehicle*) for the `vehicle`
/// component whose wheels and seats are `shape`: wheel `i` is the node `wheel_<i>` over its
/// `hub_<i>`, seat `id` the socket `socket_seat_<id>` with its `socket_camera_<id>`, and the
/// collision shapes are `*_collider` nodes. What is missing or extra is a sentence that names
/// the node and the nearest valid name ([`gamecraft_world::statemachine::nearest`]); nothing
/// here fails and nothing panics, whatever the shape or the file. `file` names the model in
/// the sentences.
pub fn vehicle_check(summary: &ModelSummary, shape: &VehicleShape, file: &str) -> VehicleCheck {
    use gamecraft_world::vehicle_nodes as names;
    let nodes: Vec<&str> = summary.nodes.iter().map(String::as_str).collect();
    // A node by its name, else the first of its levels of detail: a picture takes either.
    let base = |name: &str| {
        crate::lod::lod_name(name)
            .map_or(name, |(base, _)| base)
            .to_owned()
    };
    let node_of = |wanted: &str| {
        nodes
            .iter()
            .find(|name| **name == wanted)
            .or_else(|| nodes.iter().find(|name| base(name) == wanted))
            .map(|name| (*name).to_string())
    };
    // The sockets by their nodes' names: the summary lists them by the name after `socket_`.
    let socket_names: Vec<String> = summary
        .sockets
        .keys()
        .map(|name| format!("{}{name}", gamecraft_world::attachments::SOCKET_PREFIX))
        .collect();
    let sockets: Vec<&str> = socket_names.iter().map(String::as_str).collect();
    let mut found = VehicleCheck {
        wheels: Vec::new(),
        seats: Vec::new(),
        colliders: nodes
            .iter()
            .filter(|name| crate::lod::is_collider_name(name))
            .map(|name| (*name).to_string())
            .collect(),
        problems: Vec::new(),
        notes: Vec::new(),
    };
    // The shape is the caller's: a component lists at most so many wheels and seats, and
    // more than that is said and checked as that many.
    let wheels = shape
        .wheels
        .min(gamecraft_world::limits::VEHICLE_WHEELS_MAX);
    if shape.wheels > wheels {
        found.problems.push(format!(
            "`vehicle` lists {} wheels; a vehicle has at most {} (docs/design/physics.md, \
             *Validation*): the first {wheels} are checked",
            shape.wheels,
            gamecraft_world::limits::VEHICLE_WHEELS_MAX
        ));
    }
    let seats: Vec<&str> = shape
        .seats
        .iter()
        .take(gamecraft_world::limits::VEHICLE_SEATS_MAX)
        .map(String::as_str)
        .collect();
    if seats.len() < shape.seats.len() {
        found.problems.push(format!(
            "`vehicle` lists {} seats; a vehicle has at most {}: the first {} are checked",
            shape.seats.len(),
            gamecraft_world::limits::VEHICLE_SEATS_MAX,
            seats.len()
        ));
    }
    found.wheels.reserve(wheels);
    found.seats.reserve(seats.len());
    // The names a wheel's node may have, and the nearest for anything else that looks like
    // one.
    let valid: Vec<String> = (0..wheels)
        .flat_map(|i| [names::wheel_node(i), names::hub_node(i)])
        .collect();
    let valid_refs: Vec<&str> = valid.iter().map(String::as_str).collect();
    let count = if wheels == 1 {
        "1 wheel".to_string()
    } else {
        format!("{wheels} wheels")
    };
    for index in 0..wheels {
        let wheel = names::wheel_node(index);
        let hub = names::hub_node(index);
        let wheel_found = node_of(&wheel);
        let hub_found = node_of(&hub);
        if wheel_found.is_none() {
            found.problems.push(format!(
                "{file} has no node `{wheel}` for wheel {index} of the vehicle: the picture \
                 draws that wheel as a plain cylinder; name the wheel's node `{wheel}`, its \
                 origin at the wheel's centre and its axle along the vehicle's own x"
            ));
        } else if hub_found.is_none() {
            found.notes.push(format!(
                "{file}: `{wheel}` has no `{hub}`: the wheel steers and spins as one (a \
                 `{hub}` node, its parent, steers with the wheel and does not spin)"
            ));
        }
        found.wheels.push(WheelNodes {
            index,
            wheel: wheel_found,
            hub: hub_found,
        });
    }
    // What hangs under a wheel is drawn with it; what is not is said, the first few by name.
    let left: Vec<&crate::lod::LeftOfWheel> = summary
        .left_of_wheels
        .iter()
        .filter(|left| names::is_wheel_name(&left.wheel, wheels))
        .collect();
    for left in left.iter().take(MAX_LEFT_OF_WHEELS) {
        found.problems.push(format!(
            "{file}: `{}` under `{}` {}",
            left.node, left.wheel, left.why
        ));
    }
    if left.len() > MAX_LEFT_OF_WHEELS {
        found.problems.push(format!(
            "{file}: {} more nodes under the wheels are not drawn with them",
            left.len() - MAX_LEFT_OF_WHEELS
        ));
    }
    for name in &nodes {
        // A level of detail of a wheel is that wheel.
        let named = base(name);
        if crate::lod::is_collider_name(name) || !names::is_stray_wheel_name(&named, wheels) {
            continue;
        }
        if wheels == 0 {
            found.problems.push(format!(
                "{file} has a node `{name}`, which looks like a wheel's: the vehicle has no \
                 wheels, so nothing of the kind is read"
            ));
            continue;
        }
        // A wheel's own name with a number the vehicle has no wheel for points at its last.
        let over = named
            .rsplit_once('_')
            .and_then(|(_, number)| number.parse::<usize>().ok())
            .filter(|number| *number >= wheels);
        let nearest = match over {
            Some(_) if name.starts_with(names::WHEEL_NODE_PREFIX) => {
                Some(names::wheel_node(wheels - 1))
            }
            Some(_) if name.starts_with(names::HUB_NODE_PREFIX) => {
                Some(names::hub_node(wheels - 1))
            }
            _ => gamecraft_world::statemachine::nearest(&named, &valid_refs).map(str::to_string),
        };
        let mut sentence = format!(
            "{file} has a node `{name}`, which is no wheel of this vehicle (a vehicle of \
             {count} names them `wheel_0` to `wheel_{}`, each over its `hub_<i>`)",
            wheels - 1
        );
        if let Some(nearest) = nearest {
            sentence.push_str(&format!("; the nearest is `{nearest}`"));
        }
        found.problems.push(sentence);
    }
    // The seats: a socket each, a camera socket besides; anything that looks like one and
    // names no seat is said with the nearest.
    let mut valid: Vec<String> = seats
        .iter()
        .flat_map(|id| [names::seat_socket(id), names::camera_socket(id)])
        .collect();
    valid.sort();
    let valid_refs: Vec<&str> = valid.iter().map(String::as_str).collect();
    let listed = if seats.is_empty() {
        "the vehicle has no seats".to_string()
    } else {
        format!("its seats: {}", seats.join(", "))
    };
    for id in seats {
        let seat = names::seat_socket(id);
        let camera = names::camera_socket(id);
        let has_seat = sockets.contains(&seat.as_str());
        let has_camera = sockets.contains(&camera.as_str());
        if !has_seat {
            let mut sentence = format!(
                "{file} has no socket `{seat}` for the vehicle's seat `{id}`: add a node of \
                 that name where a seated character's base sits, turned to its facing"
            );
            if let Some(nearest) = gamecraft_world::statemachine::nearest(&seat, &sockets) {
                sentence.push_str(&format!("; the nearest socket is `{nearest}`"));
            }
            found.problems.push(sentence);
        } else if !has_camera {
            found.notes.push(format!(
                "{file}: seat `{id}` has no `{camera}`: a camera there is the component's own \
                 point"
            ));
        }
        found.seats.push(SeatSockets {
            id: (*id).to_string(),
            seat: has_seat.then_some(seat),
            camera: has_camera.then_some(camera),
        });
    }
    for socket in &sockets {
        if let Some((kind, _)) = names::seat_socket_of(socket)
            && !valid_refs.contains(socket)
        {
            let nearest = gamecraft_world::statemachine::nearest(socket, &valid_refs);
            found.problems.push(match nearest {
                Some(nearest) => format!(
                    "{file} has a {} `{socket}`, which names no seat of this vehicle ({listed}); \
                     the nearest is `{nearest}`",
                    kind.said()
                ),
                None => format!(
                    "{file} has a {} `{socket}`, which names no seat of this vehicle ({listed})",
                    kind.said()
                ),
            });
        }
    }
    if found.colliders.is_empty() {
        found.notes.push(format!(
            "{file} has no `*_collider` node: the vehicle's body collides as the model's \
             bounding box (the component's `collider: \"box\"`), or as one box per mesh with \
             `collider: \"mesh\"`"
        ));
    }
    found
}

/// The report of a file the host's reader read (`summary`).
fn details(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    joint_map: Option<&[u8]>,
    file: &str,
    summary: &ModelSummary,
) -> Result<ModelReport, String> {
    let (document, blob) = open(bytes)?;
    let json = split_glb(bytes)?.0;
    let mut buffers: Vec<Option<Vec<u8>>> = Vec::new();
    for buffer in document.buffers() {
        buffers.push(match buffer.source() {
            gltf::buffer::Source::Bin => blob.clone(),
            gltf::buffer::Source::Uri(uri) if uri.starts_with("data:") => None,
            gltf::buffer::Source::Uri(uri) => resource(&decode_uri(uri)?),
        });
    }
    let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());
    let mut problems = Vec::new();
    let mut notes = Vec::new();

    // The joint map beside the model.
    let map = match joint_map {
        None => BTreeMap::new(),
        Some(bytes) => match rig_check::read_joint_map(bytes, &mut problems) {
            Ok(map) => map,
            Err(why) => {
                problems.push(format!(
                    "{file}{}: {why}; it is not applied",
                    rig_check::JOINT_MAP_SUFFIX
                ));
                BTreeMap::new()
            }
        },
    };

    // The skins, read over the primitives the drawing walk reaches, as the renderer reads them.
    let plan = lod::plan(&document, json);
    let visits = lod::walk(&document, &plan)?;
    let skeleton = skin::read(&document, &visits, &data);
    let skins = rig_check::check(&document, &skeleton, json, &map, file);
    problems.extend(rig_check::refused_skins(&skeleton, file));
    for c in &skins {
        notes.extend(c.notes.iter().cloned());
    }

    // The nodes.
    let joints: std::collections::BTreeSet<usize> = document
        .skins()
        .flat_map(|s| s.joints().map(|n| n.index()).collect::<Vec<_>>())
        .collect();
    let names: Vec<String> = document
        .nodes()
        .map(|n| {
            n.name()
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("node {}", n.index()), str::to_string)
        })
        .collect();
    let mut parents: Vec<Option<usize>> = vec![None; names.len()];
    for n in document.nodes() {
        for c in n.children() {
            if let Some(p) = parents.get_mut(c.index()) {
                *p = Some(n.index());
            }
        }
    }
    let nodes: Vec<NodeEntry> = document
        .nodes()
        .take(MAX_LISTED_NODES)
        .map(|n| NodeEntry {
            name: names.get(n.index()).cloned().unwrap_or_default(),
            parent: parents
                .get(n.index())
                .copied()
                .flatten()
                .and_then(|p| names.get(p).cloned()),
            mesh: n.mesh().is_some(),
            joint: joints.contains(&n.index()),
            notes: Vec::new(),
        })
        .collect();
    // The keys of a socket node's `extras.gamecraft` the engine does not read: said once,
    // under the node, as information (2026-12-04, a game's request). A node the list leaves
    // out has its sentence among the notes.
    let mut nodes = nodes;
    let mut unplaced = Vec::new();
    for (node, keys) in &summary.unread {
        let sentences: Vec<String> = keys
            .iter()
            .map(|key| format!("`extras.gamecraft.{key}` is not read by the engine"))
            .collect();
        match nodes.iter_mut().find(|entry| &entry.name == node) {
            Some(entry) => entry.notes.extend(sentences),
            None => unplaced.extend(
                sentences
                    .into_iter()
                    .map(|s| format!("{file}: {node}: {s}")),
            ),
        }
    }
    notes.extend(unplaced);

    let sockets = summary
        .sockets
        .iter()
        .map(|(name, s)| SocketEntry {
            name: format!("{}{name}", gamecraft_world::attachments::SOCKET_PREFIX),
            position: s.position,
            rotation: s.rotation,
            joint: s.joint.clone(),
            local_position: s.local.position,
            local_rotation: s.local.rotation,
        })
        .collect();
    let clips = summary
        .animations
        .iter()
        .map(|a| ClipEntry {
            name: a.name.clone(),
            duration_s: a.duration_s,
            channels: a.channels,
            joints: a.joints,
            left_hand: a.left_hand.iter().map(skin::HandSpan::to_json).collect(),
        })
        .collect();
    let lod = Some(LodEntry {
        levels: summary.lod.levels,
        drawn: summary.lod.drawn.clone(),
        triangles: summary.lod.triangles.clone(),
        source: summary.lod_source.map(lod::LodSource::name),
    });
    for w in &summary.lod.warnings {
        notes.push(format!("{file}: {w}"));
    }
    notes.extend(summary.fall_notes.iter().map(|w| format!("{file}: {w}")));

    if let Ok(root) = serde_json::from_slice(json) {
        let (_, said) = skin::clip_hands_of(&root);
        problems.extend(said.iter().map(|why| format!("{file}: {why}")));
    }

    // The materials and their textures.
    let image_name = |t: gltf::Texture<'_>| -> String {
        let image = t.source();
        image
            .name()
            .filter(|n| !n.is_empty())
            .map(str::to_string)
            .or_else(|| match image.source() {
                gltf::image::Source::Uri { uri, .. } => Some(uri.chars().take(256).collect()),
                gltf::image::Source::View { .. } => None,
            })
            .unwrap_or_else(|| format!("image {}", image.index()))
    };
    let materials = document
        .materials()
        .take(MAX_LISTED_MATERIALS)
        .enumerate()
        .map(|(i, m)| {
            let pbr = m.pbr_metallic_roughness();
            let mut textures = BTreeMap::new();
            if let Some(t) = pbr.base_color_texture() {
                textures.insert("base_color", image_name(t.texture()));
            }
            if let Some(t) = pbr.metallic_roughness_texture() {
                textures.insert("metallic_roughness", image_name(t.texture()));
            }
            if let Some(t) = m.normal_texture() {
                textures.insert("normal", image_name(t.texture()));
            }
            if let Some(t) = m.occlusion_texture() {
                textures.insert("occlusion", image_name(t.texture()));
            }
            if let Some(t) = m.emissive_texture() {
                textures.insert("emissive", image_name(t.texture()));
            }
            let name = m
                .name()
                .filter(|n| !n.is_empty())
                .map_or_else(|| format!("material {i}"), str::to_string);
            let transmission = summary.features.transmission.get(i).copied().unwrap_or(0.0);
            MaterialEntry {
                glass: transmission > 0.0 || features::is_glass(&name),
                texture_transform: summary.features.uv_transforms.get(i).copied().flatten(),
                transmission: (transmission > 0.0).then_some(transmission),
                tangents: m.normal_texture().is_some().then(|| {
                    summary
                        .features
                        .tangents
                        .get(i)
                        .cloned()
                        .unwrap_or_default()
                }),
                name,
                textures,
                alpha: match m.alpha_mode() {
                    gltf::material::AlphaMode::Opaque => "opaque",
                    gltf::material::AlphaMode::Mask => "mask",
                    gltf::material::AlphaMode::Blend => "blend",
                },
            }
        })
        .collect();

    // The extensions: read, approximated or left out ([`crate::features`]); what is left out
    // is among the file's sentences.
    let mut extensions = ExtensionsEntry {
        required: document.extensions_required().map(str::to_string).collect(),
        ..ExtensionsEntry::default()
    };
    for name in document.extensions_used() {
        let list = match features::use_of(name) {
            features::Use::Read => &mut extensions.read,
            features::Use::Approximated => &mut extensions.approximated,
            features::Use::LeftOut => &mut extensions.left_out,
        };
        if !list.iter().any(|n| n == name) {
            list.push(name.to_string());
        }
    }
    // What the file uses beyond the core: what is left out is a problem, how it is drawn a note.
    problems.extend(
        summary
            .features
            .problems
            .iter()
            .map(|p| format!("{file}: {p}")),
    );
    notes.extend(
        summary
            .features
            .notes
            .iter()
            .map(|n| format!("{file}: {n}")),
    );

    let rig = rig_check::verdict_of(&skins);
    let verdict = match rig {
        Verdict::Refused => Verdict::Refused,
        _ if !problems.is_empty() || rig == Verdict::DrawnWithProblems => {
            Verdict::DrawnWithProblems
        }
        _ => Verdict::Ok,
    };
    // The skins' problems first: they decide the verdict.
    let mut all: Vec<String> = skins.iter().flat_map(|c| c.problems.clone()).collect();
    all.extend(problems);
    Ok(ModelReport {
        file: file.to_string(),
        verdict,
        readable: true,
        triangles: summary.triangles,
        bounds: Some([summary.bounds.min, summary.bounds.max]),
        nodes,
        nodes_total: names.len(),
        sockets,
        clips,
        lod,
        skins,
        materials,
        extensions,
        joint_map: joint_map.is_some(),
        problems: all,
        notes,
        vehicle: None,
        clip_list: None,
        reload: None,
        held: summary.held.clone(),
    })
}

/// [`check`] with the bytes of the clip list beside the model
/// ([`crate::retarget::LIST_SUFFIX`]), when there is one: what each of its recipes gave is
/// in the report's `clip_list` ([`add_clip_list`]).
pub fn check_with_clips(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    joint_map: Option<&[u8]>,
    clip_list: Option<&[u8]>,
    file: &str,
) -> ModelReport {
    let mut report = check_with(bytes, resource, joint_map, None, file);
    add_clip_list(&mut report, bytes, resource, clip_list, file);
    report
}

/// Builds the clip list beside a model onto its skeleton, as the renderer does when it reads
/// the model, and puts what each recipe gave in the report (`clip_list`): the retargeting's
/// own report per clip, with the file and the animation the recipe names. A recipe that is
/// not built is a problem of the report (the model is drawn as it would be without the list).
/// Nothing changes without a list. Never fails: what cannot be read is a sentence.
pub fn add_clip_list(
    report: &mut ModelReport,
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    clip_list: Option<&[u8]>,
    file: &str,
) {
    let Some(list) = clip_list else {
        return;
    };
    let mut entry = ClipListEntry::default();
    if report.readable {
        match clip_list_of(bytes, resource, report, list) {
            Ok(found) => entry = found,
            Err(why) => entry.problems.push(why),
        }
    } else {
        entry.problems.push(format!(
            "{file} cannot be read, so the clip list beside it is not built"
        ));
    }
    let said: Vec<String> = entry
        .problems
        .iter()
        .map(|why| format!("{file}: {why}"))
        .collect();
    report.problems.extend(said);
    report.clip_list = Some(entry);
}

/// The clip list of a readable model: its recipes built onto the model's skeleton, which is
/// the file's nodes with the names the rig is read by (the skin's own name map and what the
/// check found through the joint map beside the model), the other way round.
fn clip_list_of(
    bytes: &[u8],
    resource: &dyn Fn(&str) -> Option<Vec<u8>>,
    report: &ModelReport,
    list: &[u8],
) -> Result<ClipListEntry, String> {
    let not_built = |why: String| format!("the clip list beside it is not built: {why}");
    let (doc, _) = open(bytes).map_err(not_built)?;
    let json = split_glb(bytes).map_err(not_built)?.0;
    let mut names: BTreeMap<String, String> = report
        .skins
        .first()
        .map(|check| skin::name_map(json, check.skin))
        .unwrap_or_default();
    if let Some(check) = report.skins.first() {
        for (canonical, own) in rig_check::canonical_to_own(check) {
            names.entry(canonical).or_insert(own);
        }
    }
    let own_to_canonical: BTreeMap<String, String> = names
        .into_iter()
        .map(|(canonical, own)| (own, canonical))
        .collect();
    let target =
        crate::retarget::Target::of_gltf(&doc, Some(&own_to_canonical)).map_err(not_built)?;
    let built = crate::retarget::build_all(list, &target, &mut |path| {
        resource(path).ok_or_else(|| format!("`{path}` is missing beside the model"))
    })
    .map_err(not_built)?;
    let mut entry = ClipListEntry::default();
    for (recipe, built) in built {
        match built {
            Ok((_, said)) => {
                let mut value = serde_json::to_value(&said).unwrap_or_else(
                    |e| serde_json::json!({"name": recipe.name, "error": e.to_string()}),
                );
                if let Some(object) = value.as_object_mut() {
                    object.insert("source".into(), serde_json::json!(recipe.source));
                    object.insert("clip_file".into(), serde_json::json!(recipe.clip));
                    object.insert("animation".into(), serde_json::json!(recipe.animation));
                    if !recipe.left_hand.is_empty() {
                        let spans = recipe.left_hand.iter().map(skin::HandSpan::to_json);
                        object.insert("left_hand".into(), spans.collect());
                    }
                }
                entry.clips.push(value);
            }
            Err(why) => entry.problems.push(why),
        }
    }
    Ok(entry)
}
