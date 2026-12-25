//! The model assets of a world shown without a project, as the browser loads them
//! ([`crate::web`]): every model the world shows, with the files it refers to (a `.gltf`'s
//! buffers and images beside it, the textures of the pack's store by `../textures/...`), each
//! file fetched once however many models use it; then each model measured as a native host
//! measures an asset of a project, so a solid model collides and an attachment mounts in the
//! browser too. How a file is fetched is the caller's (the browser fetches over HTTP); the
//! loading itself is plain and is tested natively.

use gamecraft_project::ModelSummary;
use gamecraft_world::{ModelBounds, ModelBox, ModelCollider, ModelHulls, ModelMeshes, Socket};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

/// What loading the models of a world gave ([`load`]).
#[derive(Debug, Default)]
pub struct Loaded {
    /// The files to hand to the renderer, by their paths inside `assets/`: each model loaded
    /// (in the order of [`load`]'s `assets`), then each file they refer to, each once.
    pub files: Vec<(String, Vec<u8>)>,
    /// Why a model is not loaded, by asset, as a sentence that names the file: the model is
    /// left out and the renderer draws its stand-in.
    pub failed: Vec<(String, String)>,
    /// The bounds of each model loaded, for the simulation.
    pub bounds: BTreeMap<String, ModelBounds>,
    /// The collision parts of each model loaded (its `mesh` collider).
    pub parts: BTreeMap<String, Vec<ModelBox>>,
    /// What each collision part of each model loaded is made of, in the order of the parts:
    /// the name its node declares in `extras.gamecraft.material`.
    pub materials: BTreeMap<String, Vec<Option<String>>>,
    /// The convex hulls of each model loaded (its `convex` collider), with the notes on
    /// the collision meshes that have none.
    pub hulls: BTreeMap<String, ModelHulls>,
    /// The triangles of each model's collision meshes (its `trimesh` collider), with the
    /// notes on the meshes left out.
    pub meshes: BTreeMap<String, ModelMeshes>,
    /// The collider each model's file declares for a model that says `auto`
    /// (`asset.extras.gamecraft.collider`), for the files that say one.
    pub defaults: BTreeMap<String, ModelCollider>,
    /// The sockets of each model loaded, where attachments mount.
    pub sockets: BTreeMap<String, BTreeMap<String, Socket>>,
    /// Holds and reticle lenses measured from each model.
    pub held: gamecraft_world::held::HeldModels,
    /// The named nodes of each model loaded (by base name): where a launcher's loose parts
    /// start from and what they collide as.
    pub nodes: gamecraft_world::Nodes,
    /// The clips of each model loaded, as its file names them: what `anim.play` checks a
    /// name against and times a play with.
    pub clips: gamecraft_world::ModelClips,
}

/// Loads the models `assets` (their paths inside a pack's `assets/`) through `fetch`, which
/// gives the bytes of a path (the caller prefixes the folder they are served from) or says why
/// it cannot. A model that cannot be fetched or read, or whose buffer or texture cannot be, is
/// in [`Loaded::failed`] with a sentence that names the file; the others are measured
/// ([`Loaded::bounds`], [`Loaded::parts`], [`Loaded::meshes`], [`Loaded::sockets`],
/// [`Loaded::nodes`]) and their files listed for the renderer, a file shared by several models
/// once.
pub async fn load<F, Fut>(assets: BTreeSet<String>, mut fetch: F) -> Loaded
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, String>>,
{
    let (models, failed) = fetch_models(assets, &mut fetch).await;
    let mut out = Loaded {
        failed,
        ..Loaded::default()
    };
    let FetchedModels { models, files } = models;
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut reticles: BTreeSet<String> = BTreeSet::new();
    for (asset, (bytes, refers)) in models {
        match measure(&asset, &bytes, &files) {
            Ok(summary) => {
                reticles.extend(summary.reticle_images().map(str::to_string));
                out.bounds.insert(asset.clone(), summary.bounds);
                out.materials
                    .insert(asset.clone(), summary.collider.materials);
                out.parts.insert(asset.clone(), summary.collider.parts);
                out.hulls.insert(
                    asset.clone(),
                    ModelHulls {
                        hulls: summary.collider.hulls,
                        notes: summary.collider.hull_notes,
                    },
                );
                out.meshes.insert(
                    asset.clone(),
                    ModelMeshes {
                        meshes: summary.collider.meshes,
                        notes: summary.collider.mesh_notes,
                    },
                );
                if let Some(collider) = summary.default_collider {
                    out.defaults.insert(asset.clone(), collider);
                }
                out.sockets.insert(asset.clone(), summary.sockets);
                if !summary.held.is_empty() {
                    out.held.insert(asset.clone(), summary.held);
                }
                out.nodes.insert(asset.clone(), summary.node_parts);
                out.clips.insert(
                    asset.clone(),
                    summary
                        .animations
                        .iter()
                        .map(|a| gamecraft_world::ModelClip {
                            name: a.name.clone(),
                            duration_s: a.duration_s,
                            loops: a.looped,
                        })
                        .collect(),
                );
                used.extend(refers);
                out.files.push((asset, bytes));
            }
            Err(why) => out.failed.push((asset, why)),
        }
    }
    out.files
        .extend(files.into_iter().filter(|(path, _)| used.contains(path)));
    // The images its lenses show, which no field of a model's file refers to.
    for image in reticles.difference(&used) {
        match fetch(image.clone()).await {
            Ok(bytes) => out.files.push((image.clone(), bytes)),
            Err(why) => out.failed.push((image.clone(), why)),
        }
    }
    out
}

/// Where the asset `path` is, in the `assets/` folder at `base`: a music track names its files
/// with that folder (`assets/music/menu.wav`), as a manifest does, and a model without.
pub fn url(base: &str, path: &str) -> String {
    let inside = path.strip_prefix("assets/").unwrap_or(path);
    format!("{base}{inside}")
}

/// Models fetched with the files they refer to ([`fetch_models`]).
#[derive(Debug, Default)]
pub struct FetchedModels {
    /// Each model's bytes and the files it refers to, by asset: every one of them was had.
    models: BTreeMap<String, (Vec<u8>, Vec<String>)>,
    /// The files they refer to, by path, each once.
    files: BTreeMap<String, Vec<u8>>,
}

impl FetchedModels {
    /// The files to hand to the renderer: each model, then each file they refer to.
    pub fn into_files(self) -> Vec<(String, Vec<u8>)> {
        self.models
            .into_iter()
            .map(|(asset, (bytes, _))| (asset, bytes))
            .chain(self.files)
            .collect()
    }
}

/// Fetches the models `assets` and the files they refer to, each file once however many models
/// use it, and why a model could not be had: one whose file, buffer or texture cannot be
/// fetched is left out, with a sentence that names the file.
pub async fn fetch_models<F, Fut>(
    assets: BTreeSet<String>,
    fetch: &mut F,
) -> (FetchedModels, Vec<(String, String)>)
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, String>>,
{
    let mut out = FetchedModels::default();
    let mut failed = Vec::new();
    let mut models: BTreeMap<String, (Vec<u8>, Vec<String>)> = BTreeMap::new();
    for asset in assets {
        let got = match fetch(asset.clone()).await {
            Ok(bytes) => fetch_plan(&asset, &bytes).map(|files| (bytes, files)),
            Err(why) => Err(why),
        };
        match got {
            Ok(got) => {
                models.insert(asset, got);
            }
            Err(why) => failed.push((asset, why)),
        }
    }
    let wanted: BTreeSet<String> = models
        .values()
        .flat_map(|(_, files)| files.iter().cloned())
        .collect();
    let mut unfetched: BTreeMap<String, String> = BTreeMap::new();
    for path in wanted {
        match fetch(path.clone()).await {
            Ok(bytes) => {
                out.files.insert(path, bytes);
            }
            Err(why) => {
                unfetched.insert(path, why);
            }
        }
    }
    for (asset, (bytes, files)) in models {
        // The first of its files that could not be had names why it is left out.
        match files
            .iter()
            .find_map(|path| unfetched.get(path).map(|why| (path, why)))
        {
            Some((path, why)) => failed.push((
                asset,
                format!("its file `{path}` could not be fetched: {why}"),
            )),
            None => {
                out.models.insert(asset, (bytes, files));
            }
        }
    }
    let used: BTreeSet<&String> = out.models.values().flat_map(|(_, files)| files).collect();
    out.files.retain(|path, _| used.contains(path));
    (out, failed)
}

/// The files to fetch beside the model `asset`, whose bytes are `model`: those its glTF
/// document refers to, by their paths inside `assets/` (a `.gltf`'s buffers and images beside
/// it, the textures of the pack's store by `../textures/...`), each once. A model with
/// embedded images (a `.glb` from before the store) needs none. An error, naming the URI, for
/// a file that is not glTF or refers outside `assets/`.
fn fetch_plan(asset: &str, model: &[u8]) -> Result<Vec<String>, String> {
    let json = gamecraft_project::model::split_glb(model)?.0;
    gamecraft_project::model::referred(asset, json)
}

/// Measures the model `asset` from its bytes and the files fetched for it ([`fetch_plan`]):
/// triangles, bounds, collision parts and sockets, as a native host measures an asset of a
/// project. Its buffers must be among `files` (an error names one that is not); its images
/// are not read here, the renderer decodes them.
fn measure(
    asset: &str,
    model: &[u8],
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<ModelSummary, String> {
    let folder = gamecraft_project::model::folder_of(asset);
    gamecraft_project::inspect(model, &|uri: &str| {
        gamecraft_project::model::resolve_uri(folder, uri)
            .ok()
            .and_then(|inside| files.get(&inside).cloned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::World;
    use std::cell::RefCell;
    use std::rc::Rc;

    const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
    const FENCE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/fence.glb");

    /// The crate as `asset.import` stores it at `path` (its image a file of the store), with
    /// that texture.
    fn stored(path: &str) -> (Vec<u8>, (String, Vec<u8>)) {
        let imported = gamecraft_project::textures::import(CRATE, &|_: &str| None, path).unwrap();
        assert_eq!(imported.textures.len(), 1);
        let texture = imported.textures.first().cloned().unwrap();
        (imported.model, (texture.path, texture.bytes))
    }

    /// A `.gltf` with one triangle, its buffer in `bin` beside it and its image `image`
    /// (a URI as the document writes it); the buffer's bytes.
    fn gltf(bin: &str, image: &str) -> (String, Vec<u8>) {
        let mut buffer = Vec::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            buffer.extend_from_slice(&f.to_le_bytes());
        }
        for i in [0u16, 1, 2] {
            buffer.extend_from_slice(&i.to_le_bytes());
        }
        while !buffer.len().is_multiple_of(4) {
            buffer.push(0);
        }
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0, "name": "House"}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
            "buffers": [{"uri": bin, "byteLength": buffer.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                 "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "images": [{"uri": image}]
        });
        (serde_json::to_string_pretty(&doc).unwrap(), buffer)
    }

    /// The files of a pack's `assets/` a page serves, and what was asked for.
    struct Server {
        files: BTreeMap<String, Vec<u8>>,
        asked: Vec<String>,
    }

    /// `fetch` for [`load`] over a [`Server`]: its file, or "answered 404 Not Found".
    fn fetch_from(
        server: Rc<RefCell<Server>>,
    ) -> impl FnMut(String) -> std::future::Ready<Result<Vec<u8>, String>> {
        move |path: String| {
            let answer = {
                let mut server = server.borrow_mut();
                server.asked.push(path.clone());
                server
                    .files
                    .get(&path)
                    .cloned()
                    .ok_or_else(|| format!("{path} answered 404 Not Found"))
            };
            std::future::ready(answer)
        }
    }

    #[test]
    fn a_path_is_in_the_assets_folder_whether_it_names_that_or_not() {
        for path in ["assets/audio/sky.wav", "audio/sky.wav"] {
            assert_eq!(url("game/assets/", path), "game/assets/audio/sky.wav");
        }
    }

    fn paths(files: &[(String, Vec<u8>)]) -> Vec<String> {
        files.iter().map(|(path, _)| path.clone()).collect()
    }

    #[test]
    fn a_shared_texture_is_fetched_once_and_every_model_is_measured_as_a_host_measures_it() {
        // Three times the same crate, as a pack has it: embedded (from before the store), and
        // twice as the store keeps it, under two folders.
        let (b, (texture, wood)) = stored("models/b.glb");
        let (c, (again, _)) = stored("models/houses/c.glb");
        assert_eq!(again, texture);
        let server = Rc::new(RefCell::new(Server {
            files: [
                ("models/crate.glb".to_string(), CRATE.to_vec()),
                ("models/b.glb".to_string(), b),
                ("models/houses/c.glb".to_string(), c),
                (texture.clone(), wood),
            ]
            .into_iter()
            .collect(),
            asked: Vec::new(),
        }));
        let used: BTreeSet<String> = ["models/b.glb", "models/crate.glb", "models/houses/c.glb"]
            .map(String::from)
            .into_iter()
            .collect();
        let loaded = pollster::block_on(load(used, fetch_from(server.clone())));
        assert!(loaded.failed.is_empty(), "{:?}", loaded.failed);
        // Each model once, and the texture once, however many models refer to it; the embedded
        // crate fetched nothing beside it.
        assert_eq!(
            paths(&loaded.files),
            [
                "models/b.glb",
                "models/crate.glb",
                "models/houses/c.glb",
                texture.as_str()
            ]
            .map(String::from)
        );
        let asked = server.borrow().asked.clone();
        assert_eq!(asked.len(), 4, "{asked:?}");
        assert_eq!(asked.iter().filter(|p| *p == &texture).count(), 1);
        // Measured as the embedded crate is: bounds, collision parts and sockets.
        let embedded = gamecraft_project::inspect(CRATE, &|_: &str| None).unwrap();
        for asset in ["models/b.glb", "models/crate.glb", "models/houses/c.glb"] {
            assert_eq!(loaded.bounds.get(asset), Some(&embedded.bounds), "{asset}");
            assert_eq!(
                loaded.parts.get(asset),
                Some(&embedded.collider.parts),
                "{asset}"
            );
            assert_eq!(loaded.sockets.get(asset), Some(&embedded.sockets));
            assert_eq!(loaded.nodes.get(asset), Some(&embedded.node_parts));
            assert_eq!(
                loaded.meshes.get(asset).map(|m| &m.meshes),
                Some(&embedded.collider.meshes),
                "{asset}"
            );
        }
        // A world takes them as it does from a native host: the bounds, and the triangles the
        // crate's one mesh gives the `trimesh` collider.
        let mut world = World::new("browser", 1);
        world.set_model_bounds(loaded.bounds);
        world.set_model_meshes(loaded.meshes.clone());
        assert!(world.model_bounds("models/b.glb").is_some());
        assert_eq!(
            world
                .model_meshes("models/crate.glb")
                .map(|m| (m.meshes.len(), m.meshes[0].mesh.triangle_count())),
            Some((1, 12))
        );
    }

    #[test]
    fn a_gltf_fetches_its_buffer_and_its_texture_of_the_store() {
        let (text, bin) = gltf("house.bin", "../../textures/0abc.png");
        let server = Rc::new(RefCell::new(Server {
            files: [
                ("models/houses/house.gltf".to_string(), text.into_bytes()),
                ("models/houses/house.bin".to_string(), bin),
                ("textures/0abc.png".to_string(), vec![1, 2, 3]),
            ]
            .into_iter()
            .collect(),
            asked: Vec::new(),
        }));
        let used: BTreeSet<String> = ["models/houses/house.gltf"]
            .map(String::from)
            .into_iter()
            .collect();
        let loaded = pollster::block_on(load(used, fetch_from(server.clone())));
        assert!(loaded.failed.is_empty(), "{:?}", loaded.failed);
        assert_eq!(
            paths(&loaded.files),
            [
                "models/houses/house.gltf",
                "models/houses/house.bin",
                "textures/0abc.png"
            ]
            .map(String::from)
        );
        assert_eq!(
            loaded.bounds.get("models/houses/house.gltf").map(|b| b.max),
            Some([1.0, 1.0, 0.0])
        );
    }

    #[test]
    fn a_model_whose_file_is_missing_is_left_out_with_the_file_named_and_the_rest_loads() {
        let (b, (texture, wood)) = stored("models/b.glb");
        let server = Rc::new(RefCell::new(Server {
            files: [
                ("models/crate.glb".to_string(), CRATE.to_vec()),
                ("models/b.glb".to_string(), b),
                (texture.clone(), wood),
                (
                    "models/broken.glb".to_string(),
                    FENCE[..FENCE.len() / 2].to_vec(),
                ),
                ("models/outside.glb".to_string(), outside()),
            ]
            .into_iter()
            .collect(),
            asked: Vec::new(),
        }));
        // The texture is not served.
        server.borrow_mut().files.remove(&texture);
        let used: BTreeSet<String> = [
            "models/b.glb",
            "models/broken.glb",
            "models/crate.glb",
            "models/outside.glb",
        ]
        .map(String::from)
        .into_iter()
        .collect();
        let loaded = pollster::block_on(load(used, fetch_from(server)));
        assert_eq!(paths(&loaded.files), ["models/crate.glb"].map(String::from));
        assert_eq!(loaded.bounds.len(), 1, "the embedded crate alone");
        let failed: BTreeMap<&str, &str> = loaded
            .failed
            .iter()
            .map(|(asset, why)| (asset.as_str(), why.as_str()))
            .collect();
        assert_eq!(failed.len(), 3, "{failed:?}");
        let why = failed.get("models/b.glb").copied().unwrap_or_default();
        assert!(
            why.contains(&format!("its file `{texture}` could not be fetched"))
                && why.contains("404"),
            "{why}"
        );
        let why = failed.get("models/broken.glb").copied().unwrap_or_default();
        assert!(
            why.contains("cut short") || why.contains("not a model"),
            "{why}"
        );
        let why = failed
            .get("models/outside.glb")
            .copied()
            .unwrap_or_default();
        assert!(why.contains("../../outside.png"), "{why}");
    }

    /// A `.glb` whose image lies outside `assets/`.
    fn outside() -> Vec<u8> {
        let (json, _) = gamecraft_project::model::split_glb(CRATE).unwrap();
        let mut doc: serde_json::Value = serde_json::from_slice(json).unwrap();
        doc["images"] = serde_json::json!([{"uri": "../../outside.png"}]);
        gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), None).unwrap()
    }
}
