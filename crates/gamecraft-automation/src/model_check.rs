//! `model.check`: what the engine will do with one model file, read headlessly
//! (`docs/control-protocol.md`). The report is `gamecraft_project::model_check`'s: nodes,
//! sockets, clips, levels of detail, the skins against the canonical skeleton, materials and
//! textures, the extensions read and left out, problems in sentences and a verdict, the one a
//! character wearing the model is drawn by. With `picture: true` the host's renderer draws the
//! model on a character standing on flat ground, through the same path as `view.render`;
//! without a renderer the answer says the picture was skipped. With `vehicle` (the `vehicle`
//! component the model is for) the file is checked against the glTF conventions of a
//! vehicle's model too ([`vehicle_shape`]), as `asset.import` does with the same parameter. With
//! `body` (a character's model) the file is checked as a weapon in that character's hands.

use crate::commands::{host_spec, strip_owner};
use crate::fields::{Fields, describe, shorten};
use crate::host::{CameraRequest, Host, RenderRequest};
use gamecraft_engine::{CommandSpec, ParamType as T, param};
use gamecraft_project::model_check::{self, VehicleShape};
use gamecraft_project::retarget::LIST_SUFFIX;
use gamecraft_project::rig_check::{JOINT_MAP_SUFFIX, Verdict};
use gamecraft_world::limits::{VEHICLE_SEATS_MAX, VEHICLE_WHEELS_MAX};
use serde_json::{Value, json};

/// The fields of the `vehicle` parameter, as the component has them (`vehicle.add`): only
/// `wheels` and the seats' `id`s are read for a check; the rest are the component's own,
/// `wheel_substeps` and `anti_roll` (vehicle dynamics step 1) among them. Every parameter of
/// `vehicle.add` but its `entity` is among them, and a test keeps it so.
const VEHICLE_FIELDS: [&str; 18] = [
    "type",
    "wheels",
    "max_steer_deg",
    "engine_force_n",
    "brake_force_n",
    "rolling_resistance",
    "drag",
    "seats",
    "enter_reach_m",
    "enter_prompt",
    "wheel_substeps",
    "anti_roll",
    "drivetrain",
    "brakes",
    "tracks",
    "steering",
    "zones",
    "sound",
];
const SEAT_FIELDS: [&str; 17] = [
    "id",
    "role",
    "position",
    "exit",
    "yaw_deg",
    "camera",
    "eye",
    "door",
    "weapons",
    "posture",
    "cushion",
    "feet",
    "clip",
    "hands",
    "steering_wheel",
    "mount",
    "controls",
];

/// The command's id.
pub(crate) const MODEL_CHECK: &str = "model.check";
/// The picture's size when the request gives none, pixels.
const PICTURE_DEFAULT: (u32, u32) = (640, 480);
/// The least and largest side of the picture, pixels.
const PICTURE_SIDES: (u32, u32) = (16, 4096);
/// Where the model is handed to the renderer: a folder of its own, so it never stands in for
/// an asset of a pack.
const CHECK_FOLDER: &str = "model-check";

/// A model as the host reads it: its bytes, the files a `.gltf` refers to (by their path
/// relative to its folder), the joint map beside it, the clip list beside it and its file
/// name. `model.check` and the `anim.*` commands share it.
pub(crate) struct ModelFiles {
    pub(crate) bytes: Vec<u8>,
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) map: Option<Vec<u8>>,
    pub(crate) clips: Option<Vec<u8>>,
    pub(crate) name: String,
}

/// The command's spec.
pub(crate) fn specs() -> Vec<CommandSpec> {
    vec![host_spec(
        MODEL_CHECK,
        "Check model",
        "Loads one model file (.glb, or .gltf with its files beside it) headlessly and reports \
         what the engine will do with it: its nodes (name, parent, mesh), its sockets with \
         their frames, its clips (name, duration, channels), its levels of detail, each skin \
         against the canonical skeleton (joints missing and extra by name, a parent other than \
         the canonical one, a bind pose that is not the rest pose, vertices without weights, \
         weights that do not sum to one, more than four influences, counted per mesh), its \
         materials and the textures they use (an emissive texture as the material's emissive \
         map, the texture coordinate transform applied to them, a transmission, drawn as thin \
         glass, and for a normal-mapped material the meshes whose TANGENT is read), the \
         extensions read, approximated and \
         left out, `problems` in \
         sentences and a `verdict`: `ok`, `drawn_with_problems` or `refused`, which is what a \
         character wearing the model is drawn as (refused: the magenta box). A joint map \
         beside the model (`<file>.joints.json`, {\"their_name\": \"canonical_name\"}) is \
         applied first. A clip list beside the model (`<file>.clips.json`,
         docs/design/mocap.md) is built onto its skeleton as the renderer does, and what each
         recipe gave is in `clip_list` (`anim.import` writes such a list). With `picture: true`
         the model is drawn on a character on flat ground \
         (needs a renderer; without one the answer says the picture was skipped). The world \
         does not change.",
        vec![
            param(
                "path",
                T::String,
                "The model file, .glb or .gltf, inside the read root.",
            )
            .required(),
            param(
                "picture",
                T::Boolean,
                "Draw the model too: the PNG comes back as base64 in `picture`, or is written \
                 to `picture_path`.",
            )
            .default(json!(false)),
            param(
                "picture_path",
                T::String,
                "A .png file inside the write root for the picture; left out, it is in the \
                 answer.",
            ),
            param("width", T::Integer, "The picture's width, 16 to 4096.")
                .unit("px")
                .default(json!(PICTURE_DEFAULT.0)),
            param("height", T::Integer, "The picture's height, 16 to 4096.")
                .unit("px")
                .default(json!(PICTURE_DEFAULT.1)),
            param(
                "vehicle",
                T::Object,
                "The `vehicle` component the model is for, as `vehicle.add` takes it \
                 ({wheels, seats, ...}); only its wheels and its seats' ids are read. The file \
                 is then checked against the glTF conventions of a vehicle's model \
                 (design/physics.md, *Vehicles*, *The model of a vehicle*): wheel i the node \
                 `wheel_<i>` over its `hub_<i>`, seat id the socket `socket_seat_<id>` with its \
                 `socket_camera_<id>`, the collision shapes `*_collider` nodes. A missing or \
                 extra node is a sentence in `problems` naming the nearest valid name, and the \
                 verdict is `drawn_with_problems`; a model without the vehicle's nodes is still \
                 a model. Left out, nothing of the kind is checked.",
            ),
            param(
                "body",
                T::String,
                "The model file of a character that is to hold this one as a weapon, inside the \
                 read root. The clips the weapon's `extras.gamecraft.hold` names for the body's \
                 reload (`reload_clip`, `reload_empty_clip`), the joints of its arms and of the \
                 fingers the weapon closes, and the sockets the hands go to are then checked \
                 (design/held-weapon.md, *Hands on a weapon*): what is missing is a sentence in \
                 `problems` and in `reload.problems`, and the verdict is `drawn_with_problems`. \
                 Left out, nothing of the kind is checked.",
            ),
        ],
        "{file, verdict, readable, triangles, bounds, nodes, nodes_total, sockets, clips, lod, \
         skins, materials: [{name, textures, alpha, glass, texture_transform?: {offset, \
         rotation, scale}, transmission?, tangents?: {file, derivatives}}], extensions: {read, \
         approximated, left_out, \
         required}, joint_map, problems, notes, vehicle?: {wheels: [{index, wheel, hub}], \
         seats: [{id, seat, camera}], colliders, problems, notes}, clip_list?: {clips, \
         problems}, reload?: {body, clips: [{name, empty, found, left_hand}], problems, \
         notes}, picture?: {mime, base64 | \
         path, bytes, width, height, camera, problems} | {skipped}}",
        json!({"path": "examples/characters/mannequin.glb"}),
    )]
}

/// The `vehicle` parameter of a command that checks or imports a model for a vehicle: the
/// `vehicle` component as `vehicle.add` takes it, read into what a check needs (how many
/// wheels, and the seats' ids); the component's other fields are the component's own and are
/// not read here. `None` when the parameter is left out. `command` names the owner in a
/// refusal, which names the parameter.
pub(crate) fn vehicle_shape(command: &str, p: &Fields) -> Result<Option<VehicleShape>, String> {
    let Some(given) = p.get("vehicle") else {
        return Ok(None);
    };
    let owner = format!("{command}: `vehicle`");
    let v = Fields::new(&owner, "field", Some(given), &VEHICLE_FIELDS).map_err(strip_owner)?;
    // A key of the component is named as the parameter's, as the other sentences here are.
    let mine = |e: String| {
        e.strip_prefix(&format!("{}: ", v.owner()))
            .unwrap_or(&e)
            .replace("`wheels`", "`vehicle.wheels`")
            .replace("`seats`", "`vehicle.seats`")
            .to_string()
    };
    let wheels = v.array("wheels").map_err(mine)?.ok_or_else(|| {
        "`vehicle.wheels` is missing: give the component's wheels, at least one, as \
                 `vehicle.add` takes them, such as [{\"position\": [0.8, 0, -1.3]}]"
            .to_owned()
    })?;
    if wheels.is_empty() {
        return Err("`vehicle.wheels` is empty: a vehicle has at least one wheel".to_string());
    }
    if wheels.len() > VEHICLE_WHEELS_MAX {
        return Err(format!(
            "`vehicle.wheels` lists {} wheels; a vehicle has at most {VEHICLE_WHEELS_MAX}",
            wheels.len()
        ));
    }
    for (index, wheel) in wheels.iter().enumerate() {
        if !wheel.is_object() {
            return Err(format!(
                "`vehicle.wheels[{index}]` must be an object, got {}",
                describe(wheel)
            ));
        }
    }
    // The drivetrain, the brakes, the tracks and the sound are the component's own (the
    // design's step 3, its *Tracks* and sound.md): they are taken as `vehicle.add` takes them, an object or null, and are
    // not read here.
    for block in ["drivetrain", "brakes", "tracks", "sound"] {
        if let Some(given) = v.get(block)
            && !given.is_object()
        {
            return Err(format!(
                "`vehicle.{block}` must be an object, got {}",
                describe(given)
            ));
        }
    }
    // The hit zones (the design's *Vehicle damage*) are the component's own too: an array
    // or null, not read here.
    if let Some(given) = v.get("zones")
        && !given.is_array()
    {
        return Err(format!(
            "`vehicle.zones` must be an array of zones, got {}",
            describe(given)
        ));
    }
    let mut seats: Vec<String> = Vec::new();
    if let Some(list) = v.array("seats").map_err(mine)? {
        if list.len() > VEHICLE_SEATS_MAX {
            return Err(format!(
                "`vehicle.seats` lists {} seats; a vehicle has at most {VEHICLE_SEATS_MAX}",
                list.len()
            ));
        }
        for (index, seat) in list.iter().enumerate() {
            let at = format!("vehicle.seats[{index}]");
            let seat = Fields::new(
                &format!("{command}: `{at}`"),
                "field",
                Some(seat),
                &SEAT_FIELDS,
            )
            .map_err(|e| {
                e.strip_prefix(&format!("{command}: "))
                    .unwrap_or(&e)
                    .to_string()
            })?;
            let id = match seat.get("id") {
                None | Some(Value::Null) => {
                    return Err(format!(
                        "`{at}.id` is missing: give each seat its own id, such as \"driver\""
                    ));
                }
                Some(Value::String(id)) if !id.trim().is_empty() => id.clone(),
                Some(Value::String(_)) => {
                    return Err(format!(
                        "`{at}.id` is empty; give each seat its own id, such as \"driver\""
                    ));
                }
                Some(other) => {
                    return Err(format!(
                        "`{at}.id` must be a string, got {}",
                        describe(other)
                    ));
                }
            };
            seats.push(id);
        }
    }
    Ok(Some(VehicleShape {
        wheels: wheels.len(),
        seats,
    }))
}

impl Host {
    /// `model.check {path, picture?, picture_path?, width?, height?, vehicle?, body?}`.
    pub(crate) fn model_check(&mut self, p: &Fields) -> Result<Value, String> {
        let given = p.required_str("path").map_err(strip_owner)?;
        let picture = p.bool("picture").map_err(strip_owner)?.unwrap_or(false);
        let width = side(p, "width", PICTURE_DEFAULT.0)?;
        let height = side(p, "height", PICTURE_DEFAULT.1)?;
        let target = match p.str("picture_path").map_err(strip_owner)? {
            Some(path) => Some(crate::files::resolve(
                &self.access,
                path,
                crate::files::Direction::Write,
                "png",
            )?),
            None => None,
        };
        let model = self.read_model_files(given)?;
        let resource = |rel: &str| -> Option<Vec<u8>> {
            model
                .files
                .iter()
                .find(|(path, _)| path == rel)
                .map(|(_, bytes)| bytes.clone())
        };
        let vehicle = vehicle_shape(MODEL_CHECK, p)?;
        let mut report = match &vehicle {
            Some(shape) => model_check::check_as_vehicle(
                &model.bytes,
                &resource,
                model.map.as_deref(),
                shape,
                given,
            ),
            None => model_check::check(&model.bytes, &resource, model.map.as_deref(), given),
        };
        // The clip list beside the model (`docs/design/mocap.md`): built onto its skeleton,
        // as the renderer builds it when it reads the model.
        model_check::add_clip_list(
            &mut report,
            &model.bytes,
            &resource,
            model.clips.as_deref(),
            given,
        );
        // As a weapon in the hands of the character `body` names.
        if let Some(given) = p.str("body").map_err(strip_owner)? {
            let body = self
                .read_model_files(given)
                .map_err(|e| e.replace("`path`", "`body`"))?;
            let resource = |rel: &str| -> Option<Vec<u8>> {
                let mut files = body.files.iter();
                files
                    .find(|(path, _)| path == rel)
                    .map(|(_, bytes)| bytes.clone())
            };
            let holder = model_check::check_with_clips(
                &body.bytes,
                &resource,
                body.map.as_deref(),
                body.clips.as_deref(),
                given,
            );
            let reload = model_check::reload_check(&report, &holder);
            if !reload.problems.is_empty() && report.verdict == Verdict::Ok {
                report.verdict = Verdict::DrawnWithProblems;
            }
            report.problems.extend(reload.problems.iter().cloned());
            report.notes.extend(reload.notes.iter().cloned());
            report.reload = Some(reload);
        }
        let mut out = report.to_json();
        if picture && let Some(object) = out.as_object_mut() {
            let (mut drawn, png) = self.model_picture(&model, &report, (width, height));
            if let (Some(png), Some(map)) = (png, drawn.as_object_mut()) {
                match &target {
                    // Written to the file asked for, in place of the base64.
                    Some(target) => {
                        crate::files::write_whole(target, &png)?;
                        map.insert("path".into(), json!(target.display().to_string()));
                        map.insert("bytes".into(), json!(png.len()));
                    }
                    None => {
                        map.insert("mime".into(), json!("image/png"));
                        map.insert("base64".into(), json!(crate::base64(&png)));
                    }
                }
            }
            object.insert("picture".into(), drawn);
        }
        Ok(out)
    }

    /// The model `given` inside the read root, the files a `.gltf` refers to (by their path
    /// relative to its folder), the joint map beside it, the clip list beside it
    /// (`<file>.clips.json`, `docs/design/mocap.md`) with the motion files its recipes name
    /// added to the files, and the model's file name.
    pub(crate) fn read_model_files(&self, given: &str) -> Result<ModelFiles, String> {
        use crate::files::MAX_ASSET_BYTES;
        let extension = if given.ends_with(".glb") {
            "glb"
        } else if given.ends_with(".gltf") {
            "gltf"
        } else {
            return Err(format!(
                "`path` `{}` is not a model: give a .glb or .gltf file",
                shorten(given)
            ));
        };
        // A link inside the read root is followed (a pack's `assets`), as the game reads it.
        let file = crate::files::resolve_linked(&self.access, given, extension)?;
        let read = |path: &std::path::Path| -> Result<Vec<u8>, String> {
            let size = std::fs::metadata(path)
                .map_err(|e| format!("`{}` cannot be read: {e}", path.display()))?
                .len();
            if size > MAX_ASSET_BYTES {
                return Err(format!(
                    "`{}` is {size} bytes, more than the {MAX_ASSET_BYTES} a model file may have",
                    path.display()
                ));
            }
            std::fs::read(path).map_err(|e| format!("`{}` cannot be read: {e}", path.display()))
        };
        let bytes = read(&file)?;
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("model.glb")
            .to_string();
        let folder = file.parent().map(std::path::Path::to_path_buf);
        // The files a .gltf refers to, from its folder only (no `..`, no absolute path).
        let mut files = Vec::new();
        if extension == "gltf"
            && let Some(folder) = &folder
            && let Ok(refs) = gamecraft_project::model::references(&bytes)
        {
            for rel in refs {
                let inside = std::path::Path::new(&rel);
                if inside.is_absolute()
                    || inside
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    continue;
                }
                if let Ok(found) = read(&folder.join(inside)) {
                    files.push((rel, found));
                }
            }
        }
        let map = folder
            .as_ref()
            .map(|f| f.join(format!("{name}{JOINT_MAP_SUFFIX}")))
            .filter(|p| p.is_file())
            .map(|p| read(&p))
            .transpose()?;
        // The clip list beside the model, and the motion files its recipes name: relative to
        // the model's folder, `..` included while they stay inside the read root.
        let mut clips = None;
        if let Some(folder) = &folder {
            let path = folder.join(format!("{name}{LIST_SUFFIX}"));
            if path.is_file() {
                let list = read(&path)?;
                if let Ok(recipes) = gamecraft_project::retarget::read_list(&list) {
                    for recipe in &recipes {
                        let Some(rel) = recipe.source.as_deref().or(recipe.clip.as_deref()) else {
                            continue;
                        };
                        // The recipe's path against the model's own folder, `..` resolved as
                        // words, read only where it stays inside the read root.
                        let mut inside = folder.clone();
                        let mut escaped = false;
                        for part in std::path::Path::new(rel).components() {
                            match part {
                                std::path::Component::CurDir => {}
                                std::path::Component::ParentDir => {
                                    if inside.pop() {
                                        continue;
                                    }
                                    escaped = true;
                                    break;
                                }
                                std::path::Component::Normal(word) => inside.push(word),
                                _ => {
                                    escaped = true;
                                    break;
                                }
                            }
                        }
                        if escaped
                            || !crate::files::inside_read_root(&self.access, &inside)
                            || !inside.is_file()
                        {
                            continue;
                        }
                        if let Ok(found) = read(&inside) {
                            files.push((rel.to_string(), found));
                        }
                    }
                }
                clips = Some(list);
            }
        }
        Ok(ModelFiles {
            bytes,
            files,
            map,
            clips,
            name,
        })
    }

    /// The model drawn on a character standing at the origin of flat ground, seen from its
    /// front left at a distance that frames its box: `{width, height, camera, problems}` and
    /// the PNG, or `{skipped: why}` and none without a renderer or when the picture fails.
    fn model_picture(
        &mut self,
        model: &ModelFiles,
        report: &model_check::ModelReport,
        (width, height): (u32, u32),
    ) -> (Value, Option<Vec<u8>>) {
        let Some(pictures) = self.pictures.as_mut() else {
            return (
                json!({"skipped": "this host has no renderer (no GPU adapter); the report \
                                   stands without a picture"}),
                None,
            );
        };
        let ModelFiles {
            bytes,
            files,
            map,
            clips,
            name,
        } = model;
        let asset = format!("{CHECK_FOLDER}/{name}");
        let folder = gamecraft_project::model::folder_of(&asset).to_string();
        pictures.provide_asset(&asset, bytes.to_vec());
        for (rel, data) in files {
            if let Ok(path) = gamecraft_project::model::resolve_uri(&folder, rel) {
                pictures.provide_asset(&path, data.clone());
            }
        }
        if let Some(map) = map {
            pictures.provide_asset(&format!("{asset}{JOINT_MAP_SUFFIX}"), map.clone());
        }
        // The clip list beside the model, for the retargeted clips the picture plays with.
        if let Some(clips) = clips {
            pictures.provide_asset(&format!("{asset}{LIST_SUFFIX}"), clips.clone());
        }
        let (world, heights) = match stage(&asset) {
            Ok(staged) => staged,
            Err(why) => return (json!({"skipped": why}), None),
        };
        let [lo, hi] = report
            .bounds
            .unwrap_or([[-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]]);
        let centre = [
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        ];
        let span = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        let size = (span[0] * span[0] + span[1] * span[1] + span[2] * span[2]).sqrt();
        let size = if size.is_finite() && size > 0.05 {
            size
        } else {
            1.0
        };
        // From the front (the model faces -Z) and a little to its left and above.
        let distance = size * 1.4;
        let position = [
            centre[0] - distance * 0.45,
            centre[1] + distance * 0.25,
            centre[2] - distance * 0.85,
        ];
        let request = RenderRequest {
            width,
            height,
            camera: CameraRequest::LookAt {
                position,
                target: centre,
                fov_y_deg: 45.0,
            },
            time_s: 0.0,
            natural: None,
            hidden: None,
            aiming: false,
            playing: false,
            aim_zoom: 1.0,
            reload: None,
            down: None,
            lying: 0.0,
            focus: 0.0,
            held_view: false,
            map: None,
            shadow_filter: None,
            shadow_radius_m: None,
            exposure: None,
            reloads: Vec::new(),
            downs: Vec::new(),
            plays: Vec::new(),
            bodies: Vec::new(),
            gaits: Default::default(),
            wheels: Vec::new(),
            mounts: Vec::new(),
            ruts: None,
            runoff: None,
            hands: Default::default(),
            lamps: Default::default(),
            lamp_look: None,
            reveals: Vec::new(),
            parts: Default::default(),
            tracers: Vec::new(),
            marks: Vec::new(),
            // A model alone on its stage: nothing fired.
            shots: Vec::new(),
            effects: Vec::new(),
            wind: [0.0; 3],
            tick: 0,
            hud: None,
            debug_shapes: Default::default(),
            ui: None,
            menu: None,
            loading: None,
            look: None,
        };
        // A revision of its own per file: the renderer syncs this world, not the open one.
        let revision = u64::MAX ^ gamecraft_project::content_hash(bytes);
        match pictures.render(&world, Some(&heights), revision, &request) {
            Ok(rendered) => {
                let problems = rendered
                    .info
                    .get("problems")
                    .cloned()
                    .unwrap_or_else(|| json!([]));
                (
                    json!({
                        "width": width,
                        "height": height,
                        "camera": {"position": position, "target": centre, "fov_y_deg": 45.0},
                        "problems": problems,
                    }),
                    Some(rendered.png),
                )
            }
            Err(why) => (
                json!({"skipped": format!("the renderer could not draw it: {why}")}),
                None,
            ),
        }
    }
}

/// A world of flat ground in daylight with one character at the origin wearing `asset` as its
/// own model, and its height field.
fn stage(asset: &str) -> Result<(gamecraft_world::World, gamecraft_world::HeightField), String> {
    use gamecraft_world::{
        Character, Component, EntityDraft, Model, ModelCollider, Terrain, TerrainSource, World,
    };
    let mut world = World::new("model check", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let heights = terrain.build().map_err(|e| e.to_string())?;
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 11.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.3;
    world
        .add_entity(EntityDraft {
            name: "Checked".into(),
            position: [0.0; 3],
            components: vec![
                Component::Model(Model {
                    asset: asset.into(),
                    scale: 1.0,
                    solid: false,
                    collider: ModelCollider::Box,
                    visible: true,
                    lod_distances_m: None,
                    draw_distance_m: None,
                    attachments: Vec::new(),
                    emissive: None,
                    wears: Vec::new(),
                }),
                Component::Character(Character::default()),
            ],
            ..EntityDraft::default()
        })
        .map_err(|e| e.to_string())?;
    Ok((world, heights))
}

/// A side of the picture: `key` as a whole number of pixels within [`PICTURE_SIDES`].
fn side(p: &Fields, key: &str, default: u32) -> Result<u32, String> {
    let Some(value) = p.number(key).map_err(strip_owner)? else {
        return Ok(default);
    };
    let (lo, hi) = PICTURE_SIDES;
    if value.fract() != 0.0 || value < f64::from(lo) || value > f64::from(hi) {
        return Err(format!(
            "`{key}` is {value}; give a whole number of pixels from {lo} to {hi}, for example \
             {default}"
        ));
    }
    Ok(value as u32)
}

#[cfg(test)]
mod tests {
    use super::{Fields, SEAT_FIELDS, VEHICLE_FIELDS, vehicle_shape};
    use serde_json::{Value, json};

    #[test]
    fn every_parameter_of_vehicle_add_is_a_field_of_the_vehicle_parameter() {
        let session = gamecraft_engine::Session::new(gamecraft_engine::example_world());
        let spec = session
            .spec("vehicle.add")
            .expect("`vehicle.add` is a command of the registry");
        let missing: Vec<&str> = spec
            .params
            .iter()
            .filter(|param| param.name != "entity")
            .map(|param| param.name.as_str())
            .filter(|name| !VEHICLE_FIELDS.contains(name))
            .collect();
        assert!(
            missing.is_empty(),
            "`vehicle.add` takes {missing:?}, and `model.check`'s and `asset.import`'s \
             `vehicle` would refuse them as unknown: add them to `VEHICLE_FIELDS`"
        );
    }

    /// A vehicle's `drivetrain`, `brakes` and `tracks` are taken as `vehicle.add` takes them, an object
    /// or null, and are not read; anything else is refused by name.
    #[test]
    fn a_drivetrain_and_brakes_that_are_not_objects_are_refused_by_name() {
        fn check(vehicle: &Value) -> Result<Option<super::VehicleShape>, String> {
            let params = json!({"vehicle": vehicle});
            let p = Fields::new("model.check", "parameter", Some(&params), &["vehicle"])?;
            vehicle_shape("model.check", &p)
        }
        for good in [
            json!({"wheels": [{"position": [0.8, 0, -1.3]}], "drivetrain": {}, "brakes": {}, "tracks": {}}),
            json!({"wheels": [{"position": [0.8, 0, -1.3]}], "drivetrain": null, "brakes": null,
                "zones": [{"name": "engine", "box": {"at": [0.0, 0.9, -1.6], "size": [1.4, 0.8, 1.0]}}]}),
            json!({"wheels": [{"position": [0.8, 0, -1.3]}]}),
        ] {
            assert_eq!(check(&good).unwrap().map(|shape| shape.wheels), Some(1));
        }
        {
            let vehicle =
                json!({"wheels": [{"position": [0.8, 0, -1.3]}], "zones": {"name": "engine"}});
            let refused = check(&vehicle).unwrap_err();
            assert!(
                refused.contains("`vehicle.zones` must be an array of zones"),
                "{refused}"
            );
        }
        for (block, given) in [
            ("drivetrain", json!(300)),
            ("brakes", json!([1, 2])),
            ("tracks", json!(2)),
        ] {
            let vehicle = json!({"wheels": [{"position": [0.8, 0, -1.3]}], block: given});
            let refused = check(&vehicle).unwrap_err();
            assert!(
                refused.contains(&format!("`vehicle.{block}` must be an object")),
                "{refused}"
            );
        }
    }

    /// Every field a seat has is one `model.check`'s and `asset.import`'s `vehicle` takes, and
    /// nothing more is: a seat written with all of them goes through the check, not refused as
    /// unknown.
    #[test]
    fn every_field_of_a_seat_is_a_field_of_the_vehicle_parameter() {
        let seat = json!({
            "id": "gunner", "role": "gunner", "position": [0.4, 0.1, 0.2], "exit": [1.6, 0.0, 0.2],
            "yaw_deg": 180.0,
            "camera": {"mode": "fixed", "position": [0.0, 2.0, 3.0], "look_at": [0.0, 0.5, -8.0]},
            "eye": [0.0, 1.2, 0.0], "door": false, "weapons": false,
            "cushion": [0.4, 0.5, 0.2], "feet": [0.4, 0.1, -0.3], "clip": "ring_sit",
            "hands": {"left": {"at": [0.3, 1.1, -0.1], "on": "cradle"}},
            "steering_wheel": {"at": [0.4, 0.8, -0.2], "axis": [0.0, 0.0, 1.0]},
            "mount": {"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 1.1, 0.2],
                      "muzzle": [0.0, 1.2, -0.8], "launcher": {}},
            "controls": [{"actuator": 3, "axis": "boom_up"}]
        });
        // A seat whose occupant stands has no cushion: its `posture` is written by a second.
        let standing = json!({
            "id": "ring", "position": [0.4, 0.1, 0.8], "exit": [1.6, 0.0, 0.8], "posture": "stand"
        });
        let mut written = serde_json::Map::new();
        for one in [&seat, &standing] {
            let read = serde_json::from_value::<gamecraft_world::Seat>(one.clone()).unwrap();
            let Value::Object(fields) = serde_json::to_value(&read).unwrap() else {
                panic!("a seat is written as an object")
            };
            written.extend(fields);
        }
        let unknown: Vec<&str> = SEAT_FIELDS
            .iter()
            .copied()
            .filter(|field| !written.contains_key(*field))
            .collect();
        assert!(
            unknown.is_empty(),
            "`SEAT_FIELDS` lists {unknown:?}, which a seat does not have"
        );
        let unchecked: Vec<&str> = written
            .keys()
            .map(String::as_str)
            .filter(|field| !SEAT_FIELDS.contains(field))
            .collect();
        assert!(
            unchecked.is_empty(),
            "a seat has {unchecked:?}, and `model.check`'s and `asset.import`'s `vehicle` \
             would refuse them as unknown: add them to `SEAT_FIELDS`"
        );
        // The seats, with everything, go through the check.
        let params = json!({"vehicle": {"wheels": [{"position": [0.8, 0, -1.3]}],
                                        "seats": [seat, standing]}});
        let p = Fields::new("model.check", "parameter", Some(&params), &["vehicle"]).unwrap();
        let shape = vehicle_shape("model.check", &p).unwrap().unwrap();
        assert_eq!(shape.seats, vec!["gunner".to_string(), "ring".to_string()]);
    }
}
