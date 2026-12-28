//! The assets of an open project (not in the browser): `asset.import`, `asset.list` and
//! `asset.credits`, the bounding boxes the simulation needs, and the bytes a renderer needs.
//! An import takes a model's images into the pack's texture store
//! (`gamecraft_project::textures`): each is stored once, under its content hash, with a licence
//! record of its own. A PNG or JPEG image is imported as it is, under its own record: a road's
//! `material` and a terrain layer's name such images, which are assets like a model's textures
//! (records, listing, credits, the files a renderer and an export are handed).
//!
//! When a project opens, or a world file finds its pack (`file.open`: the nearest `pack.json`
//! above the file, the pack the command names, the host's own, or the `assets/` folder an export
//! wrote beside the file), the host reads every model
//! asset of its packs (each has passed the licence gate of `gamecraft-project`), measures it
//! ([`gamecraft_project::inspect`]: triangles, bounding box and collision parts) and hands the
//! bounding boxes and the parts to the session as derived data
//! ([`gamecraft_engine::Session::set_model_bounds`], [`gamecraft_engine::Session::set_model_parts`]):
//! the simulation never reads a file. Before a picture, the host hands the renderer the files of the models
//! the world shows, the entities' own and those mounted on them, of the images the roads'
//! materials and the terrain layers' name and of the decals ([`crate::Pictures::provide_asset`])
//! and says which of them no pack provides.

use crate::commands::{host_spec, strip_owner};
use crate::fields::Fields;
use crate::files::{Direction, MAX_ASSET_BYTES, resolve, write_whole};
use crate::host::Host;
use gamecraft_engine::{CommandSpec, ParamType as T, param};
use gamecraft_project::assets::{check_font_uses, font_only_error};
use gamecraft_project::fonts;
use gamecraft_project::lod::LodDistances;
use gamecraft_project::model::{folder_of, references, resolve_uri, split_glb};
use gamecraft_project::textures::{self, Imported, is_texture};
use gamecraft_project::{
    ASSETS_DIR, AssetRecord, License, ModelSummary, PackAsset, Project, credits, inspect,
    record_path,
};
use gamecraft_world::held::LENS_MAGNIFICATION_MIN;
use gamecraft_world::held::Lens;
use gamecraft_world::named::{Look, Named, visit_named};
use gamecraft_world::{
    Component, EntityId, IMAGE_EXTENSIONS, ModelBounds, ModelBox, ModelCollider, ModelHulls,
    ModelMeshes, Socket, World, is_image_path, is_model_path,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// An asset of the world shown that no open pack provides, with how many entities show it.
type Unprovided = Vec<(String, usize)>;
/// Most files one imported model may bring along.
const MAX_IMPORT_FILES: usize = 256;
/// The fields of `asset.import`'s `textures` object.
const TEXTURE_FIELDS: [&str; 5] = ["license", "author", "source_url", "title", "changes"];

/// An asset of the open project as the host knows it.
pub(crate) struct HostAsset {
    /// The id of the pack it comes from.
    pub pack: String,
    /// That pack's folder.
    pub dir: PathBuf,
    /// The asset and its record.
    pub asset: PackAsset,
    /// For a model, what reading it found, or why it could not be read.
    pub summary: Option<Result<ModelSummary, String>>,
    /// For a font file, what [`fonts::check`] read of it, or why it is no font a screen can
    /// be written in (`docs/design/ui.md`, *Fonts*).
    pub font: Option<Result<fonts::FontInfo, String>>,
}

/// Every asset of the open project, by path inside `assets/`.
pub(crate) type Catalog = BTreeMap<String, HostAsset>;

/// The sounds of the open project, or of the pack of the open world file: the `sounds` of its
/// packs layered by id and the pack each of their files is read from
/// ([`gamecraft_project::SoundCatalog`]; `docs/design/projects.md`, *Layering*). A window
/// makes its bank of them and reads the files of the music tracks and of the vehicles' `sound`
/// blocks through them, as before from the root pack's folder alone.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundFiles {
    catalog: gamecraft_project::SoundCatalog,
    /// Every asset of the project's packs, by path inside `assets/`, with its pack's folder:
    /// a file the `sounds` do not name (a music track's, an engine loop's: the world's, as a
    /// model's file is) is read from the pack that has it.
    assets: BTreeMap<String, PathBuf>,
}

impl SoundFiles {
    pub(crate) fn new(catalog: gamecraft_project::SoundCatalog) -> SoundFiles {
        SoundFiles {
            catalog,
            assets: BTreeMap::new(),
        }
    }

    /// The same, reading a file the `sounds` do not name from the pack that has it, as the
    /// world's models are read (`assets`: each asset's path inside `assets/` and its pack's
    /// folder).
    pub(crate) fn with_assets(
        mut self,
        assets: impl Iterator<Item = (String, PathBuf)>,
    ) -> SoundFiles {
        self.assets = assets.collect();
        self
    }

    /// The `sounds` of the packs, layered.
    pub fn sounds(&self) -> &gamecraft_project::Sounds {
        self.catalog.sounds()
    }

    /// The catalog: the layered sounds and the pack each file is read from.
    pub fn catalog(&self) -> &gamecraft_project::SoundCatalog {
        &self.catalog
    }

    /// The bytes of the file `path` (under a pack's `assets/`), read from the pack that has it
    /// last in load order, as every pack's file is read (a link out of the pack is refused).
    /// A file the `sounds` do not name (a music track's, a vehicle's engine loop: the
    /// world's) is read from the pack that has it as an asset, when one does. The error names
    /// the file and the packs when none has it.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let dir = match self.catalog.source(path) {
            Ok(pack) => PathBuf::from(&pack.location),
            Err(e) => {
                let inside = path.strip_prefix("assets/").unwrap_or(path);
                match self.assets.get(inside) {
                    Some(dir) => dir.clone(),
                    None => return Err(e),
                }
            }
        };
        read_pack_file(&dir, path)
    }
}

/// The bytes of the pack-relative file `relative` of the pack in `dir`; a link out of the pack
/// is refused.
pub(crate) fn read_pack_file(dir: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let path = dir.join(relative);
    let shown = path.display().to_string();
    let real = fs::canonicalize(&path).map_err(|e| format!("cannot read `{shown}`: {e}"))?;
    if !real.starts_with(dir) {
        return Err(format!(
            "`{shown}` is a link that leads out of its pack; a pack's files lie inside its folder"
        ));
    }
    let size = fs::metadata(&real)
        .map_err(|e| format!("cannot read `{shown}`: {e}"))?
        .len();
    if size > MAX_ASSET_BYTES {
        return Err(format!(
            "`{shown}` is too large: an asset file may be at most {} MB",
            MAX_ASSET_BYTES / (1024 * 1024)
        ));
    }
    fs::read(&real).map_err(|e| format!("cannot read `{shown}`: {e}"))
}

/// One file of a hand-over that was listed and not read yet ([`Host::wanted_assets`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetWant {
    /// The asset the file belongs to, as the world names it (`models/crate.glb`): the files
    /// of one asset follow each other in a hand-over. A graph's is its own path.
    pub asset: String,
    /// The path the renderer knows the file by, inside a pack's `assets/` folder (a graph's
    /// in its pack).
    pub path: String,
    /// Where its bytes come from.
    pub source: AssetSource,
}

/// Where the bytes of an [`AssetWant`] come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetSource {
    /// A file of a pack: the pack's folder and the file's path in it.
    File {
        /// The pack's folder.
        dir: std::path::PathBuf,
        /// The file's path inside that folder.
        file: String,
    },
    /// Bytes the host holds already (a state machine graph of the open project).
    Bytes(Vec<u8>),
}

impl AssetWant {
    /// Reads the file, as a hand-over does: the path and the bytes, or `None` for a file
    /// that cannot be read (it lies outside its pack, is too large or is gone), which the
    /// hand-over leaves out. It reads one file and touches nothing else, so any thread may
    /// call it.
    pub fn read(self) -> Option<(String, Vec<u8>)> {
        match self.source {
            AssetSource::File { dir, file } => read_pack_file(&dir, &file)
                .ok()
                .map(|bytes| (self.path, bytes)),
            AssetSource::Bytes(bytes) => Some((self.path, bytes)),
        }
    }
}

/// Reads and checks the font file `path` (inside `assets/`) of the pack in `dir`.
fn read_font(dir: &Path, path: &str) -> Result<fonts::FontInfo, String> {
    let bytes = read_pack_file(dir, &format!("{ASSETS_DIR}/{path}"))?;
    fonts::check(&bytes)
}

/// Reads and measures the model `path` (inside `assets/`) of the pack in `dir`.
fn measure(dir: &Path, path: &str) -> Result<ModelSummary, String> {
    let bytes = read_pack_file(dir, &format!("{ASSETS_DIR}/{path}"))?;
    let folder = folder_of(path);
    let resource = |r: &str| {
        resolve_uri(folder, r)
            .ok()
            .and_then(|inside| read_pack_file(dir, &format!("{ASSETS_DIR}/{inside}")).ok())
    };
    inspect(&bytes, &resource)
}

/// The catalog of `project`: every asset of its packs, the models read and measured.
pub(crate) fn catalog(project: &Project) -> Catalog {
    catalog_of(project.assets())
}

/// The catalog of the assets of a chain of packs ([`gamecraft_project::pack_assets`], or a
/// project's): every model read and measured.
pub(crate) fn catalog_of(assets: &BTreeMap<String, gamecraft_project::ProjectAsset>) -> Catalog {
    assets
        .iter()
        .map(|(path, a)| {
            let dir = PathBuf::from(&a.location);
            let summary = a.asset.is_model().then(|| {
                gamecraft_project::steps::step();
                measure(&dir, path)
            });
            let font = a.asset.is_font().then(|| read_font(&dir, path));
            (
                path.clone(),
                HostAsset {
                    pack: a.pack.clone(),
                    dir,
                    asset: a.asset.clone(),
                    summary,
                    font,
                },
            )
        })
        .collect()
}

/// The bounding boxes of the catalog's models that could be read.
pub(crate) fn bounds(catalog: &Catalog) -> BTreeMap<String, ModelBounds> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((path.clone(), s.bounds)),
            _ => None,
        })
        .collect()
}

/// The collision parts of the catalog's models that could be read (the `mesh` collider's).
pub(crate) fn parts(catalog: &Catalog) -> BTreeMap<String, Vec<ModelBox>> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((path.clone(), s.collider.parts.clone())),
            _ => None,
        })
        .collect()
}

/// What each collision part of the catalog's models is made of, per asset in the order of the
/// parts: the name its node declares in `extras.gamecraft.material`.
pub(crate) fn part_materials(catalog: &Catalog) -> BTreeMap<String, Vec<Option<String>>> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((path.clone(), s.collider.materials.clone())),
            _ => None,
        })
        .collect()
}

/// The convex hulls of the catalog's models that could be read (the `convex` collider's),
/// with what each is made of and why a collision mesh has none.
pub(crate) fn hulls(catalog: &Catalog) -> BTreeMap<String, ModelHulls> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((
                path.clone(),
                ModelHulls {
                    hulls: s.collider.hulls.clone(),
                    notes: s.collider.hull_notes.clone(),
                },
            )),
            _ => None,
        })
        .collect()
}

/// The triangles of the collision meshes of the catalog's models that could be read (the
/// `trimesh` collider's), with what each is made of and why a mesh is left out.
pub(crate) fn meshes(catalog: &Catalog) -> BTreeMap<String, ModelMeshes> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((
                path.clone(),
                ModelMeshes {
                    meshes: s.collider.meshes.clone(),
                    notes: s.collider.mesh_notes.clone(),
                },
            )),
            _ => None,
        })
        .collect()
}

/// The collider each of the catalog's models has in its file for a model that says `auto`
/// (`asset.extras.gamecraft.collider`), for the files that say one.
pub(crate) fn defaults(catalog: &Catalog) -> BTreeMap<String, ModelCollider> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => s
                .default_collider
                .clone()
                .map(|collider| (path.clone(), collider)),
            _ => None,
        })
        .collect()
}

/// The collider data of the catalog's models handed to `world`: the parts of the `mesh`
/// collider with what they are made of, the hulls of the `convex` collider, the triangles of
/// the `trimesh` collider and the default collider of each file (the bounds are handed
/// apart: [`bounds`]).
pub(crate) fn give_colliders(world: &mut World, catalog: &Catalog) {
    world.set_model_parts(parts(catalog), part_materials(catalog));
    world.set_model_hulls(hulls(catalog));
    world.set_model_meshes(meshes(catalog));
    world.set_model_defaults(defaults(catalog));
}

/// The sockets of the catalog's models that could be read: where attachments mount.
pub(crate) fn sockets(catalog: &Catalog) -> BTreeMap<String, BTreeMap<String, Socket>> {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((path.clone(), s.sockets.clone())),
            _ => None,
        })
        .collect()
}

/// The named nodes the catalog's models could be read with (by asset path, then by base
/// name): where a launcher's loose parts start from and what they collide as.
pub(crate) fn nodes(catalog: &Catalog) -> gamecraft_world::Nodes {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) if !s.node_parts.is_empty() => Some((path.clone(), s.node_parts.clone())),
            _ => None,
        })
        .collect()
}

/// What the catalog's models declare for the first person (a hold, a lens):
/// [`gamecraft_world::held`], for the world to draw a character's weapon from.
pub(crate) fn held(catalog: &Catalog) -> gamecraft_world::HeldModels {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) if !s.held.is_empty() => Some((path.clone(), s.held.clone())),
            _ => None,
        })
        .collect()
}

/// The clips of the catalog's models, for `anim.play` ([`gamecraft_world::ModelClips`]): the
/// file's own animations with their length and whether they loop, and the clips the list
/// beside a model gives (`<model>.clips.json`) in front of them: one of the same name is the
/// one that plays, with the list's `loop`, and a length of 0 (not known here: it is where the
/// clip was built; such a clip plays until it is stopped unless `anim.play` gives a
/// `duration_s`). `read` gives a file inside the project, when there is one.
pub(crate) fn clips(
    catalog: &Catalog,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> gamecraft_world::ModelClips {
    catalog
        .iter()
        .filter_map(|(path, a)| match &a.summary {
            Some(Ok(s)) => Some((path.clone(), clips_of(path, s, read))),
            _ => None,
        })
        .collect()
}

/// The clips of the model `path`, measured as `said`: its file's, and over them those of the
/// list beside it.
fn clips_of(
    path: &str,
    said: &ModelSummary,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Vec<gamecraft_world::ModelClip> {
    let mut clips: Vec<gamecraft_world::ModelClip> = said
        .animations
        .iter()
        .map(gamecraft_project::clip_falls::clip_of)
        .collect();
    // The list beside the model, when there is a readable one: a broken one leaves the file's
    // clips as they are.
    let recipes = read(&format!(
        "{path}{}",
        gamecraft_project::retarget::LIST_SUFFIX
    ))
    .and_then(|bytes| gamecraft_project::retarget::read_list(&bytes).ok())
    .unwrap_or_default();
    for recipe in recipes {
        let made = gamecraft_world::ModelClip {
            name: recipe.name.clone(),
            duration_s: 0.0,
            loops: recipe.options.loop_.unwrap_or(false),
            // Its last key is where the clip was built: the body is laid in the engine's box.
            fall: recipe
                .fall
                .clone()
                .unwrap_or_default()
                .of_clip(&recipe.name, 0.0, None)
                .map(Box::new),
        };
        match clips.iter_mut().find(|c| c.name == recipe.name) {
            Some(own) => *own = made,
            None => clips.push(made),
        }
    }
    clips
}

impl Host {
    /// What was measured of the models among `named` that the document does not show or have in
    /// a prefab: a page fetches and measures those itself before it starts. `None` when there
    /// are none.
    pub(crate) fn measured_in_play(
        &self,
        named: &BTreeSet<String>,
    ) -> Option<gamecraft_world::ModelMeasurements> {
        let world = self.session.document();
        let mut at_the_start = BTreeSet::new();
        let mut shown = |file: gamecraft_world::named::NamedFile<'_>| {
            at_the_start.insert(file.path.to_string());
        };
        for entity in world.entities() {
            gamecraft_world::named::visit_named(world, &entity.components, &mut shown);
        }
        gamecraft_world::named::visit_prefabs(world, &mut shown);
        let mut out = gamecraft_world::ModelMeasurements::default();
        for path in named.difference(&at_the_start) {
            if let Some(Ok(summary)) = self.assets.get(path).and_then(|a| a.summary.as_ref()) {
                summary.measured_into(path, &mut out);
                // With the clips of the list beside it, as this host's own world has them.
                let clips = clips_of(path, summary, &|p| self.read_inside(p).ok());
                out.clips.insert(path.clone(), clips);
            }
        }
        (!out.bounds.is_empty()).then_some(out)
    }
}

/// What a model declares for the first person, for `asset.list`: its hold and the centre of
/// its lens, or null for each it does not declare.
fn held_json(s: &ModelSummary) -> Value {
    let mut out = json!({
        "hold": s.held.hold.map(|h| json!({
            "hip_m": h.hip_m,
            "hip_deg": h.hip_deg,
            "eye_relief_m": h.eye_relief_m,
            "sight_m": h.sight_m,
            "focus_zoom": h.focus.zoom,
            "focus_steady": h.focus.steady,
        })),
        "lens_m": s.held.lens_m.map(|lens| json!(lens)),
        "lens_focus": s
            .held
            .lens_focus
            .map(|focus| json!({"zoom": focus.zoom, "steady": focus.steady})),
        // What the lens is as a telescope, when it declares anything of the kind.
        "lens": s.held.lens.as_ref().map(lens_json),
    });
    // How hands hold it and what a body plays to reload it: only what the file says.
    if let Some(out) = out.as_object_mut() {
        if !s.held.fingers.is_empty() {
            let fingers = |f: &gamecraft_world::held::Fingers| -> Value {
                gamecraft_world::held::FINGER_NAMES
                    .iter()
                    .zip(f.deg)
                    .filter_map(|(name, deg)| Some((name.to_string(), json!(deg?))))
                    .collect::<serde_json::Map<_, _>>()
                    .into()
            };
            let by_socket: serde_json::Map<_, _> = s
                .held
                .fingers
                .iter()
                .map(|(socket, f)| (socket.clone(), fingers(f)))
                .collect();
            out.insert("fingers".into(), by_socket.into());
        }
        for (key, clip) in [
            ("reload_clip", &s.held.reload_clip),
            ("reload_empty_clip", &s.held.reload_empty_clip),
        ] {
            if let Some(clip) = clip {
                out.insert(key.into(), json!(clip));
            }
        }
    }
    out
}

/// What a lens declares of itself as a telescope, for `asset.list`: only what it declares.
fn lens_json(lens: &Lens) -> Value {
    let mut out = serde_json::Map::new();
    if lens.magnification != LENS_MAGNIFICATION_MIN {
        out.insert("magnification".into(), json!(lens.magnification));
    }
    if let Some(field) = lens.field_of_view_deg {
        out.insert("field_of_view_deg".into(), json!(field));
    }
    if let Some(image) = &lens.reticle_image {
        out.insert("reticle_image".into(), json!(image));
    }
    if let Some(diameter) = lens.eyepiece_diameter_m {
        out.insert("eyepiece_diameter_m".into(), json!(diameter));
    }
    if let Some(relief) = lens.eye_relief_m {
        out.insert("eye_relief_m".into(), json!(relief));
    }
    Value::Object(out)
}

/// What the sockets of a model hide, for `asset.list`: per socket that declares something,
/// the names of the nodes a mount on it hides.
fn hides_json(s: &ModelSummary) -> Value {
    declared_json(s, |socket| &socket.hides)
}

/// What the sockets of a model cover, for `asset.list`: per socket that declares something,
/// the other sockets of the model a mount on it covers while it is mounted.
fn covers_json(s: &ModelSummary) -> Value {
    declared_json(s, |socket| &socket.covers)
}

/// Per socket that declares something, the names it declares: `declared` picks `hides` or
/// `covers`.
fn declared_json<'a>(s: &'a ModelSummary, declared: fn(&'a Socket) -> &'a [String]) -> Value {
    let mut out = serde_json::Map::new();
    for (name, socket) in &s.sockets {
        let names = declared(socket);
        if !names.is_empty() {
            out.insert(name.clone(), json!(names));
        }
    }
    Value::Object(out)
}

/// The reticles of a model, for `asset.list`: per node that declares one, what it says of the
/// dot and where its lens is in the asset's own axes.
fn reticles_json(s: &ModelSummary) -> Value {
    let mut out: Vec<Value> = s
        .reticles
        .iter()
        .map(|r| {
            json!({
                "node": r.name,
                "shape": r.shape.name(),
                "radius_moa": r.radius_moa,
                "color_srgb": r.color_srgb,
                "brightness": r.brightness,
                "aperture_m": r.aperture_m,
                "position": r.centre(),
                "axis": r.axis(),
                "focus_zoom": r.focus.zoom,
                "focus_steady": r.focus.steady,
            })
        })
        .collect();
    // What each lens is as a telescope, when it declares anything of the kind.
    for (json, r) in out.iter_mut().zip(&s.reticles) {
        if r.lens.is_declared()
            && let (Some(out), Some(lens)) = (json.as_object_mut(), lens_json(&r.lens).as_object())
        {
            out.extend(lens.clone());
        }
    }
    Value::Array(out)
}

/// What the file says of a model's skins, for `asset.list` ([`gamecraft_project::skin`]):
/// `null` for a file without skins.
fn skeleton_json(s: &ModelSummary) -> Value {
    match &s.skeleton {
        Some(skeleton) => json!({
            "skins": skeleton.skins.iter().map(|skin| json!({
                "name": skin.name,
                "joints": skin.joints,
                "root": skin.root,
                "depth": skin.depth,
                "refused": skin.refused,
            })).collect::<Vec<_>>(),
            "joints": skeleton.joints,
            "root": skeleton.root,
            "depth": skeleton.depth,
            "names": skeleton.names,
            "influences": skeleton.influences,
            "bind_is_rest": skeleton.bind_is_rest,
            "warnings": skeleton.warnings,
        }),
        None => Value::Null,
    }
}

/// The node animations of a model's file, for `asset.list`.
fn animations_json(s: &ModelSummary) -> Value {
    Value::Array(
        s.animations
            .iter()
            .map(|a| {
                {
                    let mut row = json!({
                        "name": a.name,
                        "duration_s": a.duration_s,
                        "channels": a.channels,
                        "joints": a.joints,
                        "loop": a.looped,
                        "blend_s": a.blend_s,
                    });
                    // A get-up clip says how it starts and its moments; any other clip says
                    // nothing of it (the row's shape is otherwise as it always was).
                    if let (Some(get_up), Some(object)) = (a.get_up, row.as_object_mut()) {
                        object.insert("get_up".to_string(), get_up.to_json());
                    }
                    // A fall says what it answers and the box its body lies in.
                    if let (Some(fall), Some(object)) = (&a.fall, row.as_object_mut()) {
                        let fall = gamecraft_project::clip_falls::fall_json(fall);
                        object.insert("fall".to_string(), fall);
                    }
                    // And a clip that reloads a weapon says when its hand holds which part.
                    if !a.left_hand.is_empty()
                        && let Some(object) = row.as_object_mut()
                    {
                        let spans = a.left_hand.iter().map(|span| span.to_json());
                        object.insert("left_hand".to_string(), spans.collect());
                    }
                    row
                }
            })
            .collect(),
    )
}

/// What a model collides as with the `mesh` collider, for `asset.list`.
fn collider_json(s: &ModelSummary) -> Value {
    json!({
        "source": s.collider.source.name(),
        "parts": s.collider.parts.len(),
        "boxes": s
            .collider
            .parts
            .iter()
            .map(|b| json!({"center": b.center, "half": b.half}))
            .collect::<Vec<_>>(),
        // What each box is made of, as its node names in `extras.gamecraft.material`.
        "materials": s.collider.materials,
        "note": s.collider.note,
        // The hulls the `convex` collider takes: one per collision mesh, by the name the
        // collider's `from` names, with its corners, its triangles and its volume.
        "hulls": s
            .collider
            .hulls
            .iter()
            .map(|h| json!({
                "name": h.name,
                "material": h.material,
                "corners": h.hull.points(),
                "faces": h.hull.faces(),
                "volume_m3": h.hull.volume_m3(),
            }))
            .collect::<Vec<_>>(),
        "hull_notes": s.collider.hull_notes,
        // The triangles the `trimesh` collider takes: one per collision mesh, by the name the
        // hulls use, with how many corners and triangles it has and the box around it.
        "meshes": s
            .collider
            .meshes
            .iter()
            .map(|m| {
                json!({
                    "name": m.name,
                    "material": m.material,
                    "vertices": m.mesh.positions.len(),
                    "triangles": m.mesh.triangle_count(),
                    "bounds": m.mesh.bounds().map(|b| json!({"min": b.min, "max": b.max})),
                })
            })
            .collect::<Vec<_>>(),
        "mesh_notes": s.collider.mesh_notes,
        // What the file says a model of this asset collides as when its component says
        // `auto` (`asset.extras.gamecraft.collider`), in the component's own form.
        "default": s
            .default_collider
            .as_ref()
            .and_then(|c| serde_json::to_value(c).ok()),
    })
}

/// Notes that the entity `id` uses the asset `asset`: its id goes at the end of the asset's
/// users, which are in id order, once however many of the entity's attachments show it.
fn count(out: &mut BTreeMap<String, Vec<EntityId>>, asset: &str, id: EntityId) {
    match out.get_mut(asset) {
        Some(ids) => {
            if ids.last() != Some(&id) {
                ids.push(id);
            }
        }
        None => {
            out.insert(asset.to_string(), vec![id]);
        }
    }
}

/// The images the terrain's layers' materials name, each with the names of the layers that
/// use it, in layer order: assets of the world that no entity uses.
pub(crate) fn layer_images(world: &World) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for layer in world.terrain.iter().flat_map(|t| &t.layers) {
        if let Some(images) = layer.material.as_ref() {
            for image in images.images() {
                match out.entry(image.to_string()) {
                    std::collections::btree_map::Entry::Vacant(hole) => {
                        hole.insert(vec![layer.name.clone()]);
                    }
                    std::collections::btree_map::Entry::Occupied(mut at) => {
                        at.get_mut().push(layer.name.clone());
                    }
                }
            }
        }
    }
    out
}

/// The assets `world` refers to, each with the entities that use it, in id order: the models
/// (what the entities show, their models' own and every attachment's; an entity counts once for
/// an asset, whether its model or an attachment on it shows it), and the images the roads'
/// materials, the decals and the sheets name (a sheet's image is used by every sprite and tile
/// map that shows the sheet: the sheet table is the world's, an entity's use is what shows); the
/// sound files of the vehicles' `sound` blocks (engine loops, one-shots, tyre loops:
/// `docs/design/sound.md`, *Engines*), of the tools' (cut loops, one-shots) and of the
/// actuators' (flow loop, strain layer, end stop: *Tools and actuators*); and the images the terrain's layers' materials name,
/// which no entity uses (an empty list).
fn used(world: &World) -> BTreeMap<String, Vec<EntityId>> {
    let mut out: BTreeMap<String, Vec<EntityId>> = BTreeMap::new();
    for e in world.entities() {
        visit_named(world, &e.components, &mut |file| {
            // An item's icon is the inventory screen's, not shown by the entity.
            if file.kind != Named::Icon {
                count(&mut out, file.inside(), e.id);
            }
        });
    }
    for image in layer_images(world).into_keys() {
        out.entry(image).or_default();
    }
    out
}

/// Levels of prefabs inside prefabs whose assets are handed over.
const PREFAB_ASSET_NESTING: usize = 4;

/// What the components of a prefab (its own, a child's) show, into `out`: all they name but
/// the sounds, which a picture of it does not play.
fn take(world: &World, components: &[Component], out: &mut BTreeSet<String>) {
    visit_named(world, components, &mut |file| {
        if file.kind != Named::Sound {
            out.insert(file.path.to_string());
        }
    });
}

fn assets_of_prefab(
    world: &World,
    id: &str,
    depth: usize,
    seen: &mut BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    if depth > PREFAB_ASSET_NESTING || !seen.insert(id.to_string()) {
        return;
    }
    let Some(definition) = world.prefab(id) else {
        return;
    };
    take(world, &definition.components, out);
    for child in &definition.children {
        take(world, &child.components, out);
        if let Some(inner) = child.prefab.as_deref() {
            assets_of_prefab(world, inner, depth + 1, seen, out);
        }
    }
}
/// The assets one prefab shows, placed or not: a model, its attachments' and what it wears,
/// the images of the held views its attachments declare, an item's icon, a decal's image and
/// the image of a sprite's or a tile map's sheet; of its own components and its children's
/// (their overrides too), four levels of prefabs inside prefabs deep. What
/// a window hands a renderer of its own before it draws the prefab alone (`prefab.picture`).
/// Empty for a prefab the world has not.
pub fn prefab_assets_of(world: &World, prefab: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut seen = BTreeSet::new();
    assets_of_prefab(world, prefab, 0, &mut seen, &mut out);
    out
}

thread_local! {
    /// Prefabs read for the assets they show on this thread ([`prefab_asset_reads`]).
    static PREFAB_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many prefabs were read for the assets they show on this thread since it started
/// (every prefab of a world, each time all of them are asked): a measure for tests that
/// assert a frame costs what changed (AGENTS.md rule 18); it is not part of any state.
pub fn prefab_asset_reads() -> u64 {
    PREFAB_READS.with(std::cell::Cell::get)
}

/// The assets the world's prefabs show, placed or not ([`prefab_assets_of`] of every one). An
/// instance shows them once it is placed; a picture of a prefab alone (`prefab.picture`) shows
/// them before, so they are handed over like an entity's.
pub(crate) fn prefab_assets(world: &World) -> BTreeSet<String> {
    PREFAB_READS.with(|reads| reads.set(reads.get().saturating_add(world.prefabs.len() as u64)));
    let mut out = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for definition in &world.prefabs {
        assets_of_prefab(world, &definition.id, 0, &mut seen, &mut out);
    }
    out
}

/// The specs of this module.
pub(crate) fn asset_specs() -> Vec<CommandSpec> {
    vec![
        host_spec(
            "asset.import",
            "Import Asset",
            "Imports a glTF model (`file`: a .glb, or a .gltf with the buffers and images it \
             refers to beside it), a PNG or JPEG image, a BVH motion or a clip file, from the \
             read root into the open \
             project's root pack as assets/<to> and writes its licence record \
             assets/<to>.license.json. The licence is any SPDX id, a `LicenseRef-<id>` of the \
             game's own or `proprietary`, kept as the record writes it; OFL-1.1 is for fonts \
             only (a bitmap font image, or a font file of the interface). The record gives the author and source (a proprietary asset may \
             have no source). The model is read first: a broken file is refused and \
             nothing is written; so is a `to` that exists. A model's images go into the pack's \
             texture store, assets/textures/<content-hash>.<png | jpg>: an image the pack has \
             already is reused (nothing is stored again, its record stays), a new one is written \
             with `textures` as its record (else the model's), and the stored model refers to \
             them, so a model draws exactly as before. An image (`to` ending in .png, .jpg or \
             .jpeg, the extension of its file, checked by its signature; then `textures` is not \
             read, and the answer has no `triangles` or `bounds` and an empty `textures`) is \
              copied as it is, under its own record: a road's material, a terrain \
              layer's or a decal names such images. A motion capture (`to` ending in .bvh, \
              parsed before anything is written) or a clip file (`.clip.json`, read as one) is \
              copied as it is under its own record too (`docs/design/mocap.md`): `anim.import` \
              then retargets it onto a model. Solid models that use it collide from then on. \
              Needs the project folder \
             inside the write root.",
            vec![
                param(
                    "file",
                    T::String,
                    "The .glb or .gltf file, the .png, .jpg or .jpeg image, the .bvh motion or the \
                     .clip.json clip file, inside the read root.",
                )
                .required(),
                param(
                    "to",
                    T::String,
                    "Its path inside the pack's assets/ folder, with the same extension \
                     (`models/crate.glb`, `roads/asphalt.png` or `decals/dirt.png` for an image, \
                     `motions/walk.bvh`, `clips/nod.clip.json`); \
                     not under textures/, the store of shared images.",
                )
                .required(),
                param(
                    "license",
                    T::String,
                    "Its licence: an SPDX id (`CC0-1.0`, `CC-BY-4.0`, `MIT`, ...), a \
                     `LicenseRef-<id>` of the game's own, or `proprietary`; `OFL-1.1` is for fonts \
                     only.",
                )
                .required(),
                param(
                    "author",
                    T::String,
                    "Who made it, as they want to be credited.",
                )
                .required(),
                param(
                    "source_url",
                    T::String,
                    "Where it was found (`https://...`); a proprietary asset may give an empty one.",
                )
                .required(),
                param("title", T::String, "Its name for people."),
                param(
                    "vehicle",
                    T::Object,
                    "The `vehicle` component the model is for, as `vehicle.add` takes it \
                     ({wheels, seats, ...}): the model is checked against the glTF conventions \
                     of a vehicle's model (design/physics.md, *Vehicles*, *The model of a \
                     vehicle*) and the answer's `vehicle` says what it found, in sentences with \
                     the nearest valid name. Nothing is refused for it: a model without the \
                     vehicle's nodes is imported as a plain model.",
                ),
                param("copyright", T::String, "The copyright notice supplied with the asset."),
                param(
                    "changes",
                    T::String,
                    "What was changed from the source (CC BY asks for it).",
                ),
                param(
                    "textures",
                    T::Object,
                    "The licence record of the images it extracts that are new to the pack: \
                     {license, author, source_url, title?, changes?}; its licence, author and \
                     source left out are the model's. Only the fields named here are allowed.",
                ),
            ],
            "{asset, pack, files: [paths written], record, license, bytes, triangles, bounds: \
             {min, max}, textures: [{path, bytes, stored, record}], vehicle?: {wheels: [{index, \
             wheel, hub}], seats: [{id, seat, camera}], colliders, problems, notes}}",
            json!({"file": "downloads/crate.glb", "to": "models/crate.glb", "license": "CC0-1.0", "author": "Jane Doe", "source_url": "https://example.org/crate"}),
        ),
        host_spec(
            "asset.list",
            "List Assets",
            "Lists the assets of the open project's packs, or of the pack of the open world \
             file (a later pack's asset replaces an earlier one's of the same path): licence, \
             author, source, size, and for a model its triangle count, bounding box (metres, \
             the asset's own axes) and levels of detail (triangles per level, where each ends \
             and how far it is drawn as its file says, else from its size), what it collides as \
             with the `mesh` collider (`collider`: a box per `*_collider` or `*-collider` node \
             of its scene or per mesh, and \
             where they come from; a collider node outside its scene is not read and is named), \
             `warnings` (all that is wrong with its file, as sentences: its `lod_warnings`, \
             the `note` of its `collider` and what its glTF features leave out or approximate: \
             an extension the engine does not read, an image it does not decode, an emissive or \
             a transmission texture, a texture on another texture coordinate set, morph \
             targets; `design/projects.md`, *What a glTF file may assume*; a model that requires \
             an extension the engine does not read or has a mesh in a compression it cannot \
             decode cannot be drawn at all and is a `problem`), the names of its nodes (`nodes`: what a socket's \
             `hides` can name), what each socket hides while something is mounted on it \
              (`hides`) and which other sockets of the model it covers then (`covers`: nothing \
              mounts on those while it is there; `sockets` names them), and the reticles its \
              nodes declare (`reticles`: an optic's dot, the lens it is seen through and the \
              sight's line, in the asset's own axes; a broken field is a warning and takes the nearest \
              value, a reticle that cannot be drawn is a warning and none; and, when its reticle \
              declares the lens a telescope, what it declares of it: `magnification`, \
              `field_of_view_deg`, `reticle_image`, `eyepiece_diameter_m`, `eye_relief_m`; the \
              same as `held.lens`), its skins (`skeleton`:
              the joints, their root and names, how many influences a vertex has and whether
              the bind pose is the rest pose; a skin that cannot be read is refused, said in
              its `warnings`, and its meshes are measured as rigid ones;
              `design/characters.md`) and its node animations (`animations`: the name, the
              duration and the channels of each, how many joints it moves, whether it loops
              (`loop`) and over how many seconds it blends, `blend_s`, null for the engine's
              own), the clip it plays from the start of the world (`autoplay`, the name the
              asset's `extras.gamecraft.autoplay` gives, else null), or the problem
              that kept it from being read; how \
             many entities of the world shown use it (an entity's attachments' models are the \
             entity's use too, and so are the roads whose material, the decals and the sprites \
             and tile maps that name an \
             image), and the names of the terrain layers whose material names it \
             (`used_by_layers`), and the files of the menus and their styles that draw it, open \
             or not (`used_by_menus`). An image (a road material's, a terrain layer's, a decal's, a \
             sheet's) is an asset of its own: `kind` `image`. A font file of the interface (`.ttf`, `.otf`; `design/ui.md`, *Fonts*) is \
             `kind` `font`, with what `font` reads of it (its glyph count, the characters its \
             character map covers, its units per em and where its outlines come from) or, for \
             a file that is no font, that as its `problem` (a font a pack's manifest names was \
             refused when the project opened). The \
             textures of the packs' store (`textures`) are listed apart, each once, with the \
             models that refer to it, the roads that name it (`used_by_roads`) and the terrain \
             layers and the menus' files that do (`used_by_layers`, `used_by_menus`). And the assets the world refers to (its models, \
             its roads' and terrain layers' images and its decal and sheet images) that no pack \
             has; one that only a terrain layer names has no entities. \
             A large project's whole answer can be over the reply limit: `pack`, `kind`, `path` \
             and `unused` list a part of it, `limit` and `after` a page (assets and textures \
             together in the order of their paths; `total` counts what the filters take and \
             `next` is the `after` of the next page, null on the last), and `short` leaves out \
             of each asset its colliders, animations, nodes and levels. `missing` is on the \
             first page, and only without `pack`, `kind` and `unused`.",
            crate::asset_page::params(),
            "{assets: [{path, pack, kind, license, author, source_url, title, changes, bytes, \
             files, font: {glyphs, characters, units_per_em, outlines: \"truetype\" | \
             \"postscript\", tables} | null, triangles, bounds: {min, max} | null, collider: {source: \"colliders\" | \
             \"meshes\" | \"box\", parts, boxes: [{center, half}], note}, sockets: [names], nodes: \
              [names], hides: {socket: [names]}, covers: {socket: [names]}, held: {hold: {hip_m, \
              hip_deg, eye_relief_m, sight_m, focus_zoom, focus_steady} | null, lens_m: [x, y, z] | \
              null, lens_focus: {zoom, steady} | null, lens: {magnification?, field_of_view_deg?, \
              reticle_image?, eyepiece_diameter_m?, eye_relief_m?} | null, fingers?: {socket: \
              {finger: [deg, deg, deg]}}, reload_clip?, reload_empty_clip?}, reticles: [{node, shape, \
              radius_moa, color_srgb, brightness, aperture_m, position, axis, focus_zoom, \
              focus_steady, magnification?, field_of_view_deg?, reticle_image?, \
              eyepiece_diameter_m?, eye_relief_m?}], \
              skeleton: \
             {skins: [{name, joints, root, depth, refused: sentence | null}], joints, root, \
             depth, names: [names], influences, bind_is_rest, warnings: [sentences]} | null, \
             animations: [{name, duration_s, channels, joints, loop, blend_s, left_hand?: [{on, \
             from_s, to_s}]}], autoplay, \
             lods: \
             [{level, \
             triangles, until_m}], draw_distance_m, lod_source, lod_warnings, warnings: \
             [sentences], problem, \
             used_by, used_by_layers: [names], used_by_menus: [files]}], textures: [{path, \
             pack, bytes, license, author, source_url, title, changes, used_by: [models], \
             used_by_roads: [entities], used_by_layers: [names], used_by_menus: [files]}], \
             missing: [{asset, entities}], total, next: path | null}",
            json!({"kind": "model", "short": true, "limit": 100}),
        ),
        host_spec(
            "asset.credits",
            "Asset Credits",
            "The attribution text a game must show: one line for every CC-BY or OFL asset of the \
             open project, or of the open world file's pack, with its title, author, licence \
             and source, with any supplied copyright notice. CC0 assets need no credit. A \
             texture of the store is one asset, credited once however many models use it. The \
             assets under any other licence (MIT, a LicenseRef of the game's own, proprietary) \
             are listed apart in `other`, as written, with the same fields: the engine writes no \
             line for them, a game shows what their licence asks.",
            vec![],
            "{text, assets: [{path, kind, title, author, license, source_url, changes, copyright?}], \
             other: [{path, kind, title, author, license, source_url, changes, copyright?}]}",
            json!({}),
        ),
    ]
}

fn bounds_json(b: &ModelBounds) -> Value {
    json!({"min": b.min, "max": b.max})
}

/// The levels of detail of a model as `asset.list` shows them: the levels that draw, each
/// with its triangles and where it ends (its file's distances, else the rule from its size; a
/// component's distances are its entities' own), how far it is drawn, how the levels were
/// found and what is broken in them.
fn lods_json(s: &ModelSummary) -> (Value, Value, Value, Value) {
    let (distances, notes) =
        LodDistances::resolve(s.lod.levels, s.size_m(), s.lod.file.as_ref(), None);
    let ends = distances.ends_m();
    let lods: Vec<Value> = s
        .lod
        .drawn
        .iter()
        .zip(&s.lod.triangles)
        .map(|(&level, &triangles)| {
            json!({"level": level, "triangles": triangles, "until_m": ends.get(level)})
        })
        .collect();
    let mut warnings: Vec<String> = s.lod.warnings.clone();
    warnings.extend(notes);
    let draw_m = s
        .lod
        .drawn_ends(&ends)
        .last()
        .copied()
        .unwrap_or(f64::INFINITY);
    (
        Value::from(lods),
        json!(draw_m),
        s.lod_source
            .map_or(Value::Null, |source| json!(source.name())),
        Value::from(warnings),
    )
}

/// The files a model asset reads, as the catalog lists them: its own, the files it refers to
/// (`asset.files`), and the licence record of each, the textures of the store included.
fn files_with_records(asset: &PackAsset) -> impl Iterator<Item = String> + '_ {
    let mut files = asset.files.clone();
    files.push(record_path(&asset.path));
    for file in &asset.files {
        if let Some(inside) = file.strip_prefix(&format!("{ASSETS_DIR}/"))
            && is_texture(inside)
        {
            files.push(record_path(inside));
        }
    }
    files.into_iter()
}

/// The files inside a pack's folder that the models and roads of `world` need: each model's
/// own files and the files they refer to, and the images of roads' and terrain layers'
/// materials, as the catalog
/// lists them (`assets/models/crate.glb`, the textures of the store), with the licence record
/// of each, sorted, each once, and the pack folder each is read from; and the assets no pack
/// has.
pub(crate) fn needed_sources(
    world: &World,
    catalog: &Catalog,
) -> (BTreeMap<String, PathBuf>, Vec<Value>) {
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut missing = Vec::new();
    for (path, ids) in used(world) {
        match catalog.get(&path) {
            Some(asset) => {
                for file in files_with_records(&asset.asset) {
                    files.entry(file).or_insert_with(|| asset.dir.clone());
                }
            }
            None => missing.push(
                json!({"asset": path, "entities": ids.iter().map(|id| id.0).collect::<Vec<_>>()}),
            ),
        }
    }
    (files, missing)
}

/// The files of `assets` (paths inside `assets/`) with their licence records, each to the folder
/// of the pack that has it; one that no pack has is left out.
pub(crate) fn sources_of(
    assets: &BTreeSet<String>,
    catalog: &Catalog,
) -> BTreeMap<String, PathBuf> {
    let found = assets.iter().filter_map(|path| catalog.get(path));
    found
        .flat_map(|asset| files_with_records(&asset.asset).map(|file| (file, asset.dir.clone())))
        .collect()
}

/// The images the lenses of the models among `files` (`assets/<path>`) name for their reticles.
pub(crate) fn reticle_images(
    files: &BTreeMap<String, PathBuf>,
    catalog: &Catalog,
) -> BTreeSet<String> {
    files
        .keys()
        .filter_map(|file| catalog.get(file.strip_prefix(ASSETS_DIR)?.strip_prefix('/')?))
        .filter_map(|asset| asset.summary.as_ref()?.as_ref().ok())
        .flat_map(|summary| summary.reticle_images().map(str::to_string))
        .collect()
}

/// The files of the sounds the project's packs name, with their licence records, as an export
/// copies them beside a world file: the sounds of every layer ([`gamecraft_project::SoundCatalog`]),
/// each file read from the pack that has it (`assets/sounds/rain.wav` to the folder of the
/// pack). The licence gate saw each file, so each has its record.
pub(crate) fn sound_sources(
    catalog: &gamecraft_project::SoundCatalog,
) -> BTreeMap<String, PathBuf> {
    let mut files = BTreeMap::new();
    for (inside, pack) in catalog.files() {
        let dir = PathBuf::from(&pack.location);
        files.insert(format!("{ASSETS_DIR}/{inside}"), dir.clone());
        files.insert(record_path(inside), dir);
    }
    files
}

/// The files of the world's music tracks (`audio.music`), with their licence records, as an
/// export copies them beside a world file, and the files no pack has (each with its track):
/// a track's file is read from the pack that has it, as a model's are.
pub(crate) fn music_sources(
    world: &World,
    catalog: &Catalog,
) -> (BTreeMap<String, PathBuf>, Vec<Value>) {
    let mut files = BTreeMap::new();
    let mut missing = Vec::new();
    let Some(audio) = world.audio.as_ref() else {
        return (files, missing);
    };
    let assets = format!("{ASSETS_DIR}/");
    for track in &audio.music {
        for file in &track.files {
            // A track names its files as a manifest does (`assets/music/menu.wav`); the
            // catalog lists them under `assets/`.
            let inside = file.strip_prefix(assets.as_str()).unwrap_or(file);
            match catalog.get(inside) {
                Some(asset) => {
                    for path in files_with_records(&asset.asset) {
                        files.entry(path).or_insert_with(|| asset.dir.clone());
                    }
                }
                None => missing.push(json!({"asset": file, "music": track.id})),
            }
        }
    }
    (files, missing)
}

/// The files of the project's fonts ([`Project::fonts`]) with their licence records, as an
/// export copies them beside a world file: the pack-relative path to the folder of the pack
/// that has each.
pub(crate) fn font_sources(fonts: &fonts::Fonts, catalog: &Catalog) -> BTreeMap<String, PathBuf> {
    let mut files = BTreeMap::new();
    let mut add = |font: &fonts::FontFile| {
        if let Some(asset) = catalog.get(&font.path) {
            files.insert(format!("{ASSETS_DIR}/{}", font.path), asset.dir.clone());
            files.insert(record_path(&font.path), asset.dir.clone());
        }
    };
    add(&fonts.body);
    if let Some(title) = &fonts.title {
        add(title);
    }
    files
}

/// Checks edited or standalone worlds against the catalog, before an asset command uses it.
pub(crate) fn check_world_fonts(world: &World, catalog: &Catalog) -> Result<(), String> {
    let is_ofl = |path: &str| {
        catalog
            .get(path)
            .is_some_and(|a| a.asset.record.license == License::Ofl)
    };
    if catalog
        .values()
        .any(|a| a.asset.record.license == License::Ofl)
    {
        check_font_uses(world, is_ofl).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Host {
    /// The catalog of the open project, or of the pack the open world file found (empty for a
    /// world file without one, a project that has none, or a new world).
    fn catalog(&self) -> Result<&Catalog, String> {
        if self.project.is_none() && self.path.is_none() {
            return Err(
                "no project is open; open one with project.open, or a world file (the ones \
                 inside a pack, or opened with `pack`, list that pack's): assets live in packs"
                    .to_string(),
            );
        }
        check_world_fonts(self.session.current_world(), &self.assets)?;
        Ok(&self.assets)
    }

    /// The models of the world shown that no open pack provides, and its decal images that
    /// no open pack provides, each with how many entities show it, in path order.
    fn missing_assets(&self) -> (Unprovided, Unprovided) {
        let missing = |of: fn(&str) -> bool| -> Unprovided {
            used(self.session.current_world())
                .into_iter()
                .filter(|(path, _)| !self.assets.contains_key(path) && of(path))
                .map(|(path, ids)| (path, ids.len()))
                .collect()
        };
        (
            missing(is_model_path),
            missing(|p| is_image_path(p) && !is_texture(p)),
        )
    }

    /// For `view.render` when no pack provides what the world's models or decals show, why,
    /// and what to do: one sentence for the models (drawn as small magenta boxes) and one for
    /// the images no pack has (the decals, sprites and tile maps that show them are not
    /// drawn). Empty when every model and every image of the world shown has its files.
    pub(crate) fn missing_pack_lines(&self) -> Vec<String> {
        let (models, images) = self.missing_assets();
        let why = match (&self.pack, &self.path) {
            (Some(dir), _) => format!("the pack `{}` has no such file", dir.display()),
            (None, Some(path)) => format!(
                "no pack.json lies above `{}` and none was given",
                path.display()
            ),
            (None, None) => "the world has no file, and no pack was given".to_string(),
        };
        let list = |missing: &[(String, usize)]| -> String {
            let names: Vec<String> = missing
                .iter()
                .map(|(path, n)| match *n {
                    0 => format!("`{path}` (a terrain layer)"),
                    1 => format!("`{path}` (1 entity)"),
                    n => format!("`{path}` ({n} entities)"),
                })
                .collect();
            match names.split_last() {
                Some((last, [])) => last.clone(),
                Some((last, head)) => format!("{} and {}", head.join(", "), last),
                None => String::new(),
            }
        };
        let mut lines = Vec::new();
        if !models.is_empty() {
            let one = models.len() == 1;
            let (it, is) = if one { ("it", "is") } else { ("they", "are") };
            lines.push(format!(
                "{} {}: no pack provides {it} ({why}), so {it} {is} drawn as small magenta \
                 boxes; open the world with --pack DIR (file.open `pack`), a folder with a \
                 pack.json whose assets/ holds {it}, or import {it} with asset.import.",
                if one { "Model" } else { "Models" },
                list(&models)
            ));
        }
        if !images.is_empty() {
            let one = images.len() == 1;
            let (it, is) = if one { ("it", "is") } else { ("they", "are") };
            lines.push(format!(
                "Image{} {}: no pack provides {it} ({why}), so the decals, the sprites and the \
                 tile maps that show {it} and the held views that show {it} {is} not drawn, the \
                 roads whose material names {it} are drawn in their flat colour and the terrain \
                 layers whose material names {it} in their colours; open the world with --pack DIR (file.open \
                 `pack`), a folder with a pack.json whose assets/ holds {it}.",
                if one { "" } else { "s" },
                list(&images)
            ));
        }
        lines
    }

    /// Hands `give` the files of every model of the world shown that it was not handed yet
    /// (by this host, since the assets were set): paths inside `assets/`, a `.gltf`'s
    /// buffers and images under their own paths; and the state machine graphs of the open
    /// project, once, by their path in a pack (`graphs/<id>.json`). A window that draws for
    /// itself calls it before every frame; `view.render` does it for the host's
    /// [`crate::Pictures`]. A file
    /// that cannot be read is left out: the renderer then draws its stand-in and says why.
    /// Nothing without an open project or a world file's pack.
    ///
    /// After the first hand-over only the entities that changed since the last one are
    /// looked at ([`gamecraft_world::named::Looks`]), each for everything it names
    /// ([`gamecraft_world::named::visit_named`]), and all of them once when a sheet, a round
    /// or a marking kind changed. A model that
    /// only an attachment or a weapon slot names is handed over by nobody else, so one that
    /// comes after a picture gets its file at the next picture. (Twice the look over what
    /// changed knew less than the whole one: on showcase.8 it had not the attachments' models,
    /// and until 2026-12-23 not the weapon slots'.)
    pub fn hand_over_assets(&mut self, give: &mut dyn FnMut(&str, Vec<u8>)) {
        for want in self.wanted_assets() {
            if let Some((path, bytes)) = want.read() {
                give(&path, bytes);
            }
        }
    }

    /// How many entities [`Host::wanted_assets`] has looked at for the files they name since
    /// the host was made: a count of work, for a test that a frame looks at what changed only.
    pub fn asset_looks(&self) -> u64 {
        self.looks.count()
    }

    /// What [`Host::hand_over_assets`] would hand over now, listed and not read: each file by
    /// where it lies, in the order of the hand-over, and marked as handed over. A window
    /// reads them on a thread of its own while it draws ([`AssetWant::read`] is the read of
    /// the hand-over, and touches nothing of the host), and gives the renderer what was read
    /// in this order, so that what is drawn never depends on which read finished first
    /// (`docs/design/streaming.md`, *Reading off the frame*).
    pub fn wanted_assets(&mut self) -> Vec<AssetWant> {
        self.wanted_assets_with(&mut |_| {})
    }

    /// [`Host::wanted_assets`], after letting `over` see the look it was over
    /// ([`gamecraft_world::named::Look`]): what a window's reader makes of the entities
    /// besides their files (a road's material to bake) is decided over the look's entities
    /// and no others, so a frame in which one character walked reads nothing of the rest.
    pub fn wanted_assets_with(&mut self, over: &mut dyn FnMut(&Look<'_>)) -> Vec<AssetWant> {
        let mut wants: Vec<AssetWant> = Vec::new();
        let world = self.session.current_world();
        // Only what changed since the last hand-over can name a model not handed over yet: a
        // frame in which one character walked looks at that character, not at every entity.
        let look = self.looks.look(world);
        over(&look);
        let mut assets = BTreeSet::new();
        look.visit(&mut |file| {
            if !assets.contains(file.inside()) {
                assets.insert(file.inside().to_string());
            }
        });
        // The terrain's layers are no entity: when they changed, their images go with the rest.
        if look.whole || look.layers {
            assets.extend(layer_images(world).into_keys());
        }
        let mut wanted: Vec<String> = assets.into_iter().collect();
        // What the prefabs show, placed or not: a picture of one alone (`prefab.picture`,
        // the catalog's tiles) shows it before anything is placed. Read again only when they
        // may name another file, so a frame in which something walked reads no prefab.
        if look.prefabs {
            wanted.extend(prefab_assets(world));
        }
        // The map sheets' images, whenever the packs declare sheets (`docs/design/map.md`):
        // handed over once, like a model's files.
        for sheet in self.maps().values() {
            wanted.extend(sheet.image_paths().map(|(_, path)| path.to_string()));
            wanted.extend(sheet.font.iter().map(|font| font.image.clone()));
        }
        // The font files of the interface, once (`docs/design/ui.md`, *Fonts*): the renderer
        // is told which they are by [`Host::font_paths`], through [`Pictures::set_fonts`] and
        // the window.
        if let Some(fonts) = &self.catalogs.fonts {
            wanted.push(fonts.body.path.clone());
            if let Some(title) = &fonts.title {
                wanted.push(title.path.clone());
            }
        }
        // The images of the HUD profiles, once.
        wanted.extend(self.session.hud_images());
        // And of the loading screens: their backgrounds and their widgets'.
        wanted.extend(self.session.loading_images());
        // And of the menus, before the first one opens: their styles' and their scores'.
        wanted.extend(self.session.menu_images());
        // And the inventory screen's: its layout's backgrounds and the items' icons.
        wanted.extend(self.session.ui_images());
        // The reticle images of the telescopic sights among the models that were wanted: the
        // lens of each declares its own (`extras.gamecraft.reticle.reticle_image`).
        let reticles: Vec<String> = wanted
            .iter()
            .filter_map(|path| self.assets.get(path))
            .filter_map(|asset| asset.summary.as_ref())
            .filter_map(|summary| summary.as_ref().ok())
            .flat_map(|summary| summary.reticle_images().map(str::to_string))
            .collect();
        wanted.extend(reticles);
        for path in wanted {
            if self.provided.contains(&path) {
                continue;
            }
            let Some(asset) = self.assets.get(&path) else {
                continue;
            };
            self.provided.insert(path.clone());
            for file in &asset.asset.files {
                let Some(inside) = file.strip_prefix(&format!("{ASSETS_DIR}/")) else {
                    continue;
                };
                wants.push(AssetWant {
                    asset: path.clone(),
                    path: inside.to_string(),
                    source: AssetSource::File {
                        dir: asset.dir.clone(),
                        file: file.clone(),
                    },
                });
            }
        }
        // The state machine graphs of the open packs (`docs/design/state-machines.md`), by
        // their path in a pack (`graphs/<id>.json`): a model whose
        // `asset.extras.gamecraft.locomotion_graph` names one reads it from the handed-over
        // files. Small text files, handed once like a model's files; the engine's own
        // `locomotion` needs none, the renderer has it.
        for graph in &self.catalogs.graphs {
            let path = gamecraft_project::graphs::graph_path(&graph.id);
            if !self.provided.insert(path.clone()) {
                continue;
            }
            wants.push(AssetWant {
                asset: path.clone(),
                source: AssetSource::Bytes(graph.machine.to_text().into_bytes()),
                path,
            });
        }
        wants
    }

    /// Where the file `path` (inside `assets/`) of the open project lies, as a hand-over
    /// would read it, whether it was handed over or not: for a reader's job that makes
    /// something of files its own hand-over does not carry (a road surface's normal map,
    /// handed over before its base image). `None` when no pack of the project has it.
    pub fn asset_want(&self, path: &str) -> Option<AssetWant> {
        let asset = self.assets.get(path)?;
        let inside = format!("{ASSETS_DIR}/{path}");
        let file = asset.asset.files.iter().find(|file| *file == &inside)?;
        Some(AssetWant {
            asset: path.to_string(),
            path: path.to_string(),
            source: AssetSource::File {
                dir: asset.dir.clone(),
                file: file.clone(),
            },
        })
    }

    /// [`Self::asset_want`] of every file of the asset `path` names (inside `assets/`): the
    /// asset's own file and those it refers to, as a hand-over hands them over together, each
    /// by its own path inside `assets/`. For a reader's job that makes something of a whole
    /// asset its own hand-over does not carry (a character's body and its gear, for the
    /// variants a build draws it with). Empty when no pack of the project has it.
    pub fn asset_wants(&self, path: &str) -> Vec<AssetWant> {
        let prefix = format!("{ASSETS_DIR}/");
        self.assets
            .get(path)
            .map(|asset| {
                asset
                    .asset
                    .files
                    .iter()
                    .filter_map(|file| file.strip_prefix(&prefix))
                    .map(|inside| AssetWant {
                        asset: path.to_string(),
                        path: inside.to_string(),
                        source: AssetSource::File {
                            dir: asset.dir.clone(),
                            file: format!("{prefix}{inside}"),
                        },
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// [`Host::hand_over_assets`] to the host's pictures, if it has any, and where the cooked
    /// far levels of the open project are kept.
    /// The fonts of the open packs' interface, as paths inside `assets/` (the body's and
    /// the titles'), or `None` when no pack names any: the engine's fonts
    /// then. What a renderer and the window are told with [`crate::Pictures::set_fonts`].
    pub fn font_paths(&self) -> Option<(String, Option<String>)> {
        let fonts = self.catalogs.fonts.as_ref()?;
        Some((
            fonts.body.path.clone(),
            fonts.title.as_ref().map(|t| t.path.clone()),
        ))
    }

    pub(crate) fn provide_assets(&mut self) {
        let fonts = self.font_paths();
        if let Some(mut pictures) = self.pictures.take() {
            self.hand_over_assets(&mut |path, bytes| pictures.provide_asset(path, bytes));
            let (body, title) = fonts.map_or((None, None), |(b, t)| (Some(b), t));
            pictures.set_fonts(body.as_deref(), title.as_deref());
            let (folder, writable) = match self.far_level_cache() {
                Some((dir, writable)) => (Some(dir), writable),
                None => (None, false),
            };
            pictures.set_far_level_cache(folder.as_deref(), writable);
            self.pictures = Some(pictures);
        }
    }

    pub(crate) fn asset_list(&mut self, p: &Fields) -> Result<Value, String> {
        let asked = crate::asset_page::Asked::of(p)?;
        let catalog = self.catalog()?;
        asked.check_pack(catalog.values().map(|a| a.pack.as_str()))?;
        let uses = used(self.session.current_world());
        // Which models refer to which texture of the store (their files, as the gate lists
        // them), which roads name one, and which terrain layers name an image.
        let layers = layer_images(self.session.current_world());
        let by_layers = |path: &str| layers.get(path).cloned().unwrap_or_default();
        let menus = self.session.menus().images();
        let by_menus = |path: &str| menus.get(path).cloned().unwrap_or_default();
        let mut users: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut road_users: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
        let prefix = format!("{ASSETS_DIR}/");
        for (path, a) in catalog.iter().filter(|(_, a)| a.asset.is_model()) {
            for file in &a.asset.files {
                if let Some(inside) = file.strip_prefix(prefix.as_str())
                    && is_texture(inside)
                {
                    users.entry(inside).or_default().push(path.as_str());
                }
            }
        }
        let world = self.session.current_world();
        for (path, ids) in &uses {
            if is_texture(path) {
                road_users.insert(
                    path,
                    ids.iter()
                        .filter(|id| world.entity(**id).is_some_and(|e| e.road().is_some()))
                        .map(|id| id.0)
                        .collect(),
                );
            }
        }
        let mut assets: Vec<Value> = Vec::new();
        let mut textures: Vec<Value> = Vec::new();
        // What the filters take, and the page of it: what is on no page is not worked out.
        let is_used = |path: &str| {
            uses.get(path).is_some_and(|ids| !ids.is_empty())
                || users.contains_key(path)
                || layers.contains_key(path)
                || menus.contains_key(path)
        };
        let taken: Vec<&str> = catalog
            .iter()
            .filter(|(path, a)| asked.takes(path, a, || is_used(path)))
            .map(|(path, _)| path.as_str())
            .collect();
        let (page, next) = asked.page(&taken);
        for (path, a) in page.iter().filter_map(|p| catalog.get_key_value(*p)) {
            let r = &a.asset.record;
            if is_texture(path) {
                textures.push(asked.texture(json!({
                    "path": path,
                    "pack": a.pack,
                    "bytes": a.asset.bytes,
                    "license": r.license.id(),
                    "author": r.author,
                    "source_url": r.source_url,
                    "title": r.title,
                    "changes": r.changes,
                    "used_by": users.get(path.as_str()).cloned().unwrap_or_default(),
                    "used_by_roads": road_users.get(path.as_str()).cloned().unwrap_or_default(),
                    "used_by_layers": by_layers(path),
                    "used_by_menus": by_menus(path),
                })));
                continue;
            }
            let (triangles, bounds, mut problem) = match &a.summary {
                Some(Ok(s)) => (json!(s.triangles), bounds_json(&s.bounds), Value::Null),
                Some(Err(e)) => (Value::Null, Value::Null, json!(e)),
                None => (Value::Null, Value::Null, Value::Null),
            };
            // A font file: what it says of itself, or why it is no font (a font the manifest
            // names was already refused when the project opened; this is one it does not).
            let font = match &a.font {
                Some(Ok(info)) => json!(info),
                Some(Err(e)) => {
                    problem = json!(e);
                    Value::Null
                }
                None => Value::Null,
            };
            let (lods, draw_distance_m, lod_source, lod_warnings) = match &a.summary {
                Some(Ok(s)) => lods_json(s),
                _ => (Value::Null, Value::Null, Value::Null, Value::Null),
            };
            let collider = match &a.summary {
                Some(Ok(s)) => collider_json(s),
                _ => Value::Null,
            };
            // All that is wrong with the model's file, in one list: what is broken in its
            // levels and the note of its collider.
            let warnings = match &a.summary {
                Some(Ok(s)) => Value::from(s.warnings()),
                _ => Value::Null,
            };
            assets.push(asked.entry(json!({
                "path": path,
                "pack": a.pack,
                "kind": a.asset.kind(),
                "license": r.license.id(),
                "author": r.author,
                "source_url": r.source_url,
                "title": r.title,
                "changes": r.changes,
                "bytes": a.asset.bytes,
                "files": a.asset.files,
                "font": font,
                "triangles": triangles,
                "bounds": bounds,
                "collider": collider,
                "sockets": match &a.summary {
                    Some(Ok(s)) => s.sockets.keys().cloned().collect::<Vec<_>>(),
                    _ => Vec::new(),
                },
                "nodes": match &a.summary {
                    Some(Ok(s)) => json!(s.nodes),
                    _ => Value::Null,
                },
                "hides": match &a.summary {
                    Some(Ok(s)) => hides_json(s),
                    _ => Value::Null,
                },
                "covers": match &a.summary {
                    Some(Ok(s)) => covers_json(s),
                    _ => Value::Null,
                },
                "held": match &a.summary {
                    Some(Ok(s)) => held_json(s),
                    _ => Value::Null,
                },
                "reticles": match &a.summary {
                    Some(Ok(s)) => reticles_json(s),
                    _ => Value::Null,
                },
                "skeleton": match &a.summary {
                    Some(Ok(s)) => skeleton_json(s),
                    _ => Value::Null,
                },
                "animations": match &a.summary {
                    Some(Ok(s)) => animations_json(s),
                    _ => Value::Null,
                },
                "autoplay": match &a.summary {
                    Some(Ok(s)) => json!(s.autoplay),
                    _ => Value::Null,
                },
                "lods": lods,
                "draw_distance_m": draw_distance_m,
                "lod_source": lod_source,
                "lod_warnings": lod_warnings,
                "warnings": warnings,
                "problem": problem,
                "used_by": uses.get(path).map_or(0, Vec::len),
                "used_by_layers": by_layers(path),
                "used_by_menus": by_menus(path),
            })));
        }
        let missing: Vec<Value> = uses
            .iter()
            .filter(|(path, _)| !catalog.contains_key(*path) && asked.takes_missing(path))
            .map(|(path, ids)| {
                json!({"asset": path, "entities": ids.iter().map(|id| id.0).collect::<Vec<_>>()})
            })
            .collect();
        Ok(json!({
            "assets": assets,
            "textures": textures,
            "missing": missing,
            "total": taken.len(),
            "next": next,
        }))
    }

    pub(crate) fn asset_credits(&mut self) -> Result<Value, String> {
        let catalog = self.catalog()?;
        let text = credits(catalog.values().map(|a| &a.asset));
        // One asset of the answer: what a game shows or declares it with.
        let entry = |a: &HostAsset| {
            let r = &a.asset.record;
            let mut credit = json!({
                "path": a.asset.path,
                "kind": a.asset.kind(),
                "title": r.title,
                "author": r.author,
                "license": r.license.id(),
                "source_url": r.source_url,
                "changes": r.changes,
            });
            if let (Some(fields), Some(copyright)) = (credit.as_object_mut(), &r.copyright) {
                fields.insert("copyright".to_string(), json!(copyright));
            }
            credit
        };
        let assets: Vec<Value> = catalog
            .values()
            .filter(|a| a.asset.record.license.needs_attribution())
            .map(entry)
            .collect();
        // The assets under a licence the engine does not credit, as written, in path order:
        // a game sees what it ships and shows what each licence asks.
        let other: Vec<Value> = catalog
            .values()
            .filter(|a| !a.asset.record.license.is_free())
            .map(entry)
            .collect();
        Ok(json!({"text": text, "assets": assets, "other": other}))
    }

    /// `asset.import` of a PNG or JPEG image (a road material's image, a terrain layer's, a
    /// decal's): the
    /// file must be one (by its signature), `to` lies outside the texture store and has the
    /// file's extension; it is copied as `assets/<to>` and its record is written beside it.
    /// Nothing is decoded here: the renderer draws it, or says why it cannot.
    /// An image (a road material's image, a decal's image), a BVH motion or a clip file
    /// (`docs/design/mocap.md`): copied as it is, under its own record. The file is what its
    /// name says, or nothing is written.
    fn import_as_is(&mut self, file: &str, to: &str, record: AssetRecord) -> Result<Value, String> {
        if is_texture(to) {
            return Err(format!(
                "`to` {to:?} lies in the pack's texture store (textures/), which holds the \
                 images models share; import the image under a path of its own, such as \
                 \"decals/dirt.png\", \"terrain/grass.png\" or \"roads/asphalt.png\""
            ));
        }
        let file_extension = file.rsplit_once('.').map_or("", |(_, e)| e);
        let to_extension = to.rsplit_once('.').map_or("", |(_, e)| e);
        if is_image_path(to)
            && (!IMAGE_EXTENSIONS.contains(&file_extension.to_ascii_lowercase().as_str())
                || !to_extension.eq_ignore_ascii_case(file_extension))
        {
            return Err(format!(
                "`to` {to:?} must end in .{to_extension} like the file it copies: an image and \
                 its `to` have the same extension, and the file is a .{file_extension} one"
            ));
        }
        if !to_extension.eq_ignore_ascii_case(file_extension) {
            return Err(format!(
                "`to` {to:?} must end in .{to_extension} like the file it copies: a motion or a \
                 clip file and its `to` have the same extension, and the file is a \
                 .{file_extension} one"
            ));
        }
        let open = self.project.as_ref().ok_or_else(|| {
            "no project is open; open one with project.open, then import into its pack".to_string()
        })?;
        let dir = open.dir.clone();
        if !crate::projects::writable(&self.access, &dir) {
            return Err(format!(
                "the project folder `{}` is not inside the write root, so nothing can be \
                 imported into it",
                dir.display()
            ));
        }
        let source = resolve(&self.access, file, Direction::Read, file_extension)?;
        let bytes = read_small(&source)?;
        let png: &[u8] = b"\x89PNG\r\n\x1a\n";
        let jpeg: &[u8] = b"\xff\xd8\xff";
        let signature = match file_extension.to_ascii_lowercase().as_str() {
            "png" => Some(png),
            "jpg" | "jpeg" => Some(jpeg),
            _ => None,
        };
        if is_image_path(to) {
            if !signature.is_some_and(|sig| bytes.starts_with(sig)) {
                return Err(format!(
                    "`{file}` is not a {file_extension} image: it does not start with the \
                     signature of that format (not a PNG or a JPEG)"
                ));
            }
        } else if to.ends_with(".bvh") {
            // A motion capture, read before anything is written: a broken file is refused.
            gamecraft_project::bvh::parse(&bytes)
                .map_err(|why| format!("`{file}` is not a BVH motion: {why}"))?;
        } else {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| format!("`{file}` is not JSON: {e}"))?;
            gamecraft_project::retarget::Clip::from_json(&value)
                .map_err(|why| format!("`{file}` is not a clip file: {why}"))?;
        }
        let asset_file = format!("{ASSETS_DIR}/{to}");
        let record_file = record_path(to);
        for relative in [&asset_file, &record_file] {
            if dir.join(relative).exists() {
                return Err(format!(
                    "`{relative}` exists already in the pack; choose another `to`"
                ));
            }
        }
        write_new(
            &dir,
            &[
                (asset_file.clone(), bytes.clone()),
                (record_file.clone(), record.to_text().into_bytes()),
            ],
        )?;
        let pack = self
            .project
            .as_ref()
            .map(|o| o.project.root().to_string())
            .unwrap_or_default();
        let size = bytes.len() as u64;
        let license = record.license.id().to_string();
        self.assets.insert(
            to.to_string(),
            HostAsset {
                pack: pack.clone(),
                dir,
                asset: PackAsset {
                    path: to.to_string(),
                    record,
                    files: vec![asset_file.clone()],
                    bytes: size,
                },
                summary: None,
                font: None,
            },
        );
        self.provided.remove(to);
        Ok(json!({
            "asset": to,
            "pack": pack,
            "files": [asset_file, record_file.clone()],
            "record": record_file,
            "license": license,
            "bytes": size,
            "textures": [],
        }))
    }

    pub(crate) fn asset_import(&mut self, p: &Fields) -> Result<Value, String> {
        let file = p.required_str("file").map_err(strip_owner)?;
        let to = p.required_str("to").map_err(strip_owner)?;
        let license = License::parse(p.required_str("license").map_err(strip_owner)?)
            .map_err(|e| format!("`license`: {e}"))?;
        let record = AssetRecord {
            gamecraft_asset_record: gamecraft_project::RECORD_VERSION,
            license,
            author: p.required_str("author").map_err(strip_owner)?.to_string(),
            source_url: p
                .required_str("source_url")
                .map_err(strip_owner)?
                .to_string(),
            title: p.str("title").map_err(strip_owner)?.map(str::to_string),
            changes: p.str("changes").map_err(strip_owner)?.map(str::to_string),
            copyright: p.str("copyright").map_err(strip_owner)?.map(str::to_string),
        };
        record.validate()?;
        if record.license == License::Ofl {
            if !is_image_path(to) || is_texture(to) {
                return Err(font_only_error(to, "asset.import license").to_string());
            }
            check_font_uses(self.session.current_world(), |path| path == to)
                .map_err(|e| e.to_string())?;
            if let Some(open) = &self.project {
                for (name, sheet) in open.project.maps() {
                    if let Some((field, _)) = sheet.image_paths().find(|(_, path)| *path == to) {
                        return Err(
                            font_only_error(to, &format!("maps[{name}].{field}")).to_string()
                        );
                    }
                }
            }
        }
        // The record of the textures the import stores that are new to the pack: the model's,
        // with what `textures` gives (its licence, author and source) in place of theirs.
        let given = p.object("textures")?;
        let t = Fields::new(
            "asset.import: `textures`",
            "field",
            Some(&given),
            &TEXTURE_FIELDS,
        )
        .map_err(strip_owner)?;
        let texture_record = AssetRecord {
            gamecraft_asset_record: gamecraft_project::RECORD_VERSION,
            license: match t.str("license").map_err(strip_owner)? {
                Some(id) => License::parse(id).map_err(|e| format!("`textures.license`: {e}"))?,
                None => record.license.clone(),
            },
            author: t
                .str("author")
                .map_err(strip_owner)?
                .unwrap_or(record.author.as_str())
                .to_string(),
            source_url: t
                .str("source_url")
                .map_err(strip_owner)?
                .unwrap_or(record.source_url.as_str())
                .to_string(),
            title: t.str("title").map_err(strip_owner)?.map(str::to_string),
            changes: t.str("changes").map_err(strip_owner)?.map(str::to_string),
            copyright: None,
        };
        texture_record.validate()?;
        // An image (a road material's image, a terrain layer's, a decal's): copied as it is,
        // under its own record.
        if is_image_path(to) {
            return self.import_as_is(file, to, record);
        }
        if texture_record.license == License::Ofl {
            return Err(font_only_error(to, "asset.import textures.license").to_string());
        }
        // A BVH motion or a clip file (`docs/design/mocap.md`): as it is, under its own
        // record; a capture has a licence, an author and a source, never a font's.
        if is_motion_path(to) {
            if record.license == License::Ofl {
                return Err(font_only_error(to, "asset.import license").to_string());
            }
            return self.import_as_is(file, to, record);
        }
        if !is_model_path(to) {
            return Err(format!(
                "`to` {to:?} is not a model, image or motion path inside assets/: ASCII letters, \
                 digits, `-`, `_`, `.` and `/`, without `..`, ending in .glb or .gltf (a model), \
                 .png, .jpg or .jpeg (an image), .bvh (a BVH motion) or .clip.json (a clip \
                 file), such as \"models/crate.glb\", \"roads/asphalt.png\", \"motions/walk.bvh\" or \
                 \"clips/nod.clip.json\""
            ));
        }
        if is_texture(to) {
            return Err(format!(
                "`to` {to:?} lies in the pack's texture store (textures/), which holds the \
                 images models share; import the model under a path of its own, such as \
                 \"models/crate.glb\""
            ));
        }
        let extension = if file.ends_with(".gltf") {
            "gltf"
        } else {
            "glb"
        };
        if !to.ends_with(&format!(".{extension}")) {
            return Err(format!(
                "`to` {to:?} must end in .{extension} like the file it copies"
            ));
        }
        let open = self.project.as_ref().ok_or_else(|| {
            "no project is open; open one with project.open, then import into its pack".to_string()
        })?;
        let dir = open.dir.clone();
        if !crate::projects::writable(&self.access, &dir) {
            return Err(format!(
                "the project folder `{}` is not inside the write root, so nothing can be \
                 imported into it",
                dir.display()
            ));
        }
        let source = resolve(&self.access, file, Direction::Read, extension)?;
        let read = |path: &Path| read_small(path);
        let bytes = read(&source)?;
        // The files the model refers to (a .gltf's buffers and images, a .glb's images beside
        // it) are read from beside it, inside the read root.
        let mut parts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        {
            let json = split_glb(&bytes)
                .map_err(|e| format!("`{file}` is not a model that can be used: {e}"))?
                .0;
            let refs = references(json).map_err(|e| format!("`{file}`: {e}"))?;
            if refs.len() > MAX_IMPORT_FILES {
                return Err(format!(
                    "`{file}` refers to {} files; at most {MAX_IMPORT_FILES}",
                    refs.len()
                ));
            }
            let base = source.parent().unwrap_or(Path::new(""));
            let root = self
                .access
                .read_root
                .as_ref()
                .and_then(|r| fs::canonicalize(r).ok())
                .ok_or("no read root is set")?;
            for r in refs {
                let real = fs::canonicalize(base.join(&r)).map_err(|e| {
                    format!("`{file}` refers to `{r}`, which cannot be read beside it: {e}")
                })?;
                if !real.starts_with(&root) {
                    return Err(format!(
                        "`{file}` refers to `{r}`, which lies outside the read root"
                    ));
                }
                parts.insert(r, read(&real)?);
            }
        }
        let resource = |r: &str| parts.get(r).cloned();
        let Imported {
            model,
            summary,
            textures,
            files: buffers,
        } = textures::import(&bytes, &resource, to)
            .map_err(|e| format!("`{file}` is not a model that can be used: {e}"))?;
        let vehicle = crate::model_check::vehicle_shape("asset.import", p)?;
        let record_file = record_path(to);
        // The texture store: an image the pack has is reused once its bytes match its name and
        // it has its record; a new one is written with the texture's record.
        let mut store: Vec<Value> = Vec::new();
        let mut new_textures: Vec<(String, u64)> = Vec::new();
        let mut targets: Vec<(String, Vec<u8>)> = Vec::new();
        for texture in &textures {
            let inside = texture.path.as_str();
            let relative = format!("{ASSETS_DIR}/{inside}");
            let texture_record_file = record_path(inside);
            let stored = if dir.join(&relative).exists() {
                // The file must be this very image: another image with a colliding hash is
                // an error, not a reuse.
                let existing = read_pack_file(&dir, &relative)?;
                if existing != texture.bytes {
                    return Err(format!(
                        "`{relative}` exists already in the pack's texture store but holds other \
                         bytes than the image it is named after (it was replaced or renamed by \
                         hand): remove it and its record, then import again"
                    ));
                }
                if !dir.join(&texture_record_file).exists() {
                    return Err(format!(
                        "`{relative}` exists already in the pack's texture store without its \
                         licence record `{texture_record_file}`; add it, then import again"
                    ));
                }
                false
            } else {
                if dir.join(&texture_record_file).exists() {
                    return Err(format!(
                        "`{texture_record_file}` is the record of `{relative}`, which does not \
                         exist; remove the record, then import again"
                    ));
                }
                targets.push((relative, texture.bytes.clone()));
                targets.push((
                    texture_record_file.clone(),
                    texture_record.to_text().into_bytes(),
                ));
                new_textures.push((inside.to_string(), texture.bytes.len() as u64));
                true
            };
            store.push(json!({
                "path": inside,
                "bytes": texture.bytes.len(),
                "stored": stored,
                "record": texture_record_file,
            }));
        }
        // The model's other files (a .gltf's buffers: rewritten when they held images, else
        // copied as they came), the model and its record. A model's bytes are its own files;
        // the textures it refers to are assets of their own, counted once.
        let mut files = vec![format!("{ASSETS_DIR}/{to}")];
        let mut total = model.len() as u64;
        for kept in &buffers {
            let data = match kept.bytes.clone().or_else(|| parts.get(&kept.uri).cloned()) {
                Some(data) => data,
                None => {
                    return Err(format!(
                        "`{file}` refers to `{}`, which was not read",
                        kept.uri
                    ));
                }
            };
            files.push(format!("{ASSETS_DIR}/{}", kept.path));
            total = total.saturating_add(data.len() as u64);
            targets.push((format!("{ASSETS_DIR}/{}", kept.path), data));
        }
        for texture in &textures {
            files.push(format!("{ASSETS_DIR}/{}", texture.path));
        }
        targets.push((format!("{ASSETS_DIR}/{to}"), model));
        for (relative, _) in &targets {
            if dir.join(relative).exists() {
                return Err(format!(
                    "`{relative}` exists already in the pack; choose another `to`"
                ));
            }
        }
        if dir.join(&record_file).exists() {
            return Err(format!(
                "`{record_file}` exists already in the pack; choose another `to`"
            ));
        }
        let mut all = targets.clone();
        all.push((record_file.clone(), record.to_text().into_bytes()));
        let written = write_new(&dir, &all)?;
        let pack = self
            .project
            .as_ref()
            .map(|o| o.project.root().to_string())
            .unwrap_or_default();
        let mut answer = json!({
            "asset": to,
            "pack": pack,
            "files": written,
            "record": record_file,
            "license": record.license.id(),
            "bytes": total,
            "triangles": summary.triangles,
            "bounds": bounds_json(&summary.bounds),
            "textures": store,
        });
        // Against the conventions of a vehicle's model, when the model is for one: said, never
        // a refusal (the import is written all the same).
        if let Some(shape) = &vehicle {
            let check = gamecraft_project::model_check::vehicle_check(&summary, shape, to);
            let said = serde_json::to_value(&check).unwrap_or_else(
                |e| json!({"problems": [format!("the vehicle check could not be written: {e}")]}),
            );
            if let Some(object) = answer.as_object_mut() {
                object.insert("vehicle".into(), said);
            }
        }
        for (path, bytes) in new_textures {
            let files = vec![format!("{ASSETS_DIR}/{path}")];
            self.assets.insert(
                path.clone(),
                HostAsset {
                    pack: pack.clone(),
                    dir: dir.clone(),
                    asset: PackAsset {
                        path,
                        record: texture_record.clone(),
                        files,
                        bytes,
                    },
                    summary: None,
                    font: None,
                },
            );
        }
        self.assets.insert(
            to.to_string(),
            HostAsset {
                pack,
                dir,
                asset: PackAsset {
                    path: to.to_string(),
                    record,
                    files,
                    bytes: total,
                },
                summary: Some(Ok(summary)),
                font: None,
            },
        );
        self.provided.remove(to);
        self.looks.forget();
        let all = bounds(&self.assets);
        self.session.set_model_bounds(all);
        self.session.set_model_parts(
            crate::assets::parts(&self.assets),
            crate::assets::part_materials(&self.assets),
        );
        self.session
            .set_model_hulls(crate::assets::hulls(&self.assets));
        self.session
            .set_model_meshes(crate::assets::meshes(&self.assets));
        self.session
            .set_model_defaults(crate::assets::defaults(&self.assets));
        self.session
            .set_model_sockets(crate::assets::sockets(&self.assets));
        self.session
            .set_model_holds(crate::assets::held(&self.assets));
        self.session
            .set_model_nodes(crate::assets::nodes(&self.assets));
        let clips = crate::assets::clips(&self.assets, &|p| self.read_inside(p).ok());
        self.session.set_model_clips(clips);
        Ok(answer)
    }
}

/// A file of at most [`MAX_ASSET_BYTES`] read whole; the error names it.
/// Whether `path` is a valid asset path of a motion source: a BVH motion or a clip file
/// (`docs/design/mocap.md`).
fn is_motion_path(path: &str) -> bool {
    gamecraft_world::is_asset_path(path) && (path.ends_with(".bvh") || path.ends_with(".clip.json"))
}

fn read_small(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    if !meta.is_file() || meta.len() > MAX_ASSET_BYTES {
        return Err(format!(
            "`{}` is not a file of at most {} MB",
            path.display(),
            MAX_ASSET_BYTES / (1024 * 1024)
        ));
    }
    fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))
}

/// Writes files that do not exist yet into the pack in `dir`, their folders made, each whole;
/// the pack-relative paths written, in order. A folder that is a link out of the project stops
/// it.
pub(crate) fn write_new(dir: &Path, targets: &[(String, Vec<u8>)]) -> Result<Vec<String>, String> {
    let mut written = Vec::new();
    for (relative, data) in targets {
        let target = dir.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create the folder `{}`: {e}", parent.display()))?;
            let real = fs::canonicalize(parent)
                .map_err(|e| format!("cannot use the folder `{}`: {e}", parent.display()))?;
            if !real.starts_with(dir) {
                return Err(format!(
                    "`{}` is a link that leads out of the project; nothing more is written",
                    parent.display()
                ));
            }
        }
        write_whole(&target, data)?;
        written.push(relative.clone());
    }
    Ok(written)
}
