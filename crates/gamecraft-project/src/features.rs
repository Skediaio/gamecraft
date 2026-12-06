//! What a glTF file uses beyond the core, and what the engine does with it: the extensions it
//! reads as they are, those it draws as a stated approximation, those it leaves out with a
//! sentence, and those that keep the model from being drawn at all (`design/projects.md`,
//! *What a glTF file may assume*). One pass over a file, shared by every reader, so that
//! `model.check` ([`crate::model_check`]), `asset.list` ([`crate::model::ModelSummary::warnings`])
//! and the renderer's upload say the same of one file: nothing is left out silently.
//!
//! The materials, meshes and images are taken from the `gltf` crate's document (validated);
//! the extensions the workspace builds the crate without (`KHR_texture_transform`,
//! `KHR_materials_transmission`, a primitive's compression) are read from the JSON itself. A
//! field of those that is not well formed is a sentence, never a refusal, and takes the
//! extension's default.
//!
//! The sentences name the mesh, the material, the texture or the image and the feature, as the
//! other warnings of a model do: lower case, without the file name (`model.check` and the
//! renderer name it). They never depend on where an image lives (a buffer view, a file beside
//! the model, a `data:` URI), so a model reads the same after its images move to the texture
//! store ([`crate::textures::import`] compares the two readings).

use gamecraft_math::Portable;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

/// The extensions the engine reads as they are (`extensionsUsed` names them).
pub const READ: [&str; 2] = ["KHR_materials_emissive_strength", "MSFT_lod"];
/// The extensions the engine reads as a stated approximation, said per material ([`read`]):
/// a texture transform is applied to the texture coordinates, transmission is drawn as thin
/// glass.
pub const APPROXIMATED: [&str; 2] = ["KHR_texture_transform", "KHR_materials_transmission"];
/// The compressions of a mesh's geometry the engine cannot decode.
const COMPRESSION: [&str; 2] = ["KHR_draco_mesh_compression", "EXT_meshopt_compression"];
/// Most meshes the sentence about compression names; the rest it counts.
const MAX_NAMED_MESHES: usize = 5;

/// How the engine deals with an extension a file uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// As the extension says.
    Read,
    /// As a stated approximation, said per material.
    Approximated,
    /// Not at all, said by name.
    LeftOut,
}

/// How the engine deals with the extension `name`.
pub fn use_of(name: &str) -> Use {
    if READ.contains(&name) {
        Use::Read
    } else if APPROXIMATED.contains(&name) {
        Use::Approximated
    } else {
        Use::LeftOut
    }
}

/// The format of an image, as far as a file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    WebP,
    Ktx2,
    /// Bytes that are none of these four.
    Other,
}

impl ImageFormat {
    /// Its name in a sentence.
    pub fn name(self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::WebP => "WebP",
            ImageFormat::Ktx2 => "KTX2",
            ImageFormat::Other => "unknown",
        }
    }

    /// Whether the engine decodes it.
    pub fn decoded(self) -> bool {
        matches!(self, ImageFormat::Png | ImageFormat::Jpeg)
    }
}

/// The format of an image from its bytes, its MIME type and its URI (the MIME type of a
/// `data:` URI is in the URI): what the bytes say first, then the MIME type, then the file
/// name's extension. `None` when nothing says (the decoder decides when it is drawn).
pub fn image_format(
    bytes: Option<&[u8]>,
    mime: Option<&str>,
    uri: Option<&str>,
) -> Option<ImageFormat> {
    if let Some(b) = bytes {
        if b.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some(ImageFormat::Png);
        }
        if b.starts_with(b"\xff\xd8\xff") {
            return Some(ImageFormat::Jpeg);
        }
        if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP".as_slice()) {
            return Some(ImageFormat::WebP);
        }
        if b.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n") {
            return Some(ImageFormat::Ktx2);
        }
        if b.len() >= 12 {
            return Some(ImageFormat::Other);
        }
    }
    let mime = mime.or_else(|| {
        let rest = uri?.strip_prefix("data:")?;
        let end = rest.find([';', ',']).unwrap_or(rest.len());
        rest.get(..end)
    });
    let by_mime = match mime {
        Some("image/png") => Some(ImageFormat::Png),
        Some("image/jpeg") => Some(ImageFormat::Jpeg),
        Some("image/webp") => Some(ImageFormat::WebP),
        Some("image/ktx2") => Some(ImageFormat::Ktx2),
        _ => None,
    };
    by_mime.or_else(|| {
        let lower = uri?.to_lowercase();
        let ext = lower.rsplit('.').next()?;
        match ext {
            "png" => Some(ImageFormat::Png),
            "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
            "webp" => Some(ImageFormat::WebP),
            "ktx2" => Some(ImageFormat::Ktx2),
            _ => None,
        }
    })
}

/// Whether a material is the renderer's thin glass by its name: a name with `glass` in it, in
/// any case (`design/projects.md`).
pub fn is_glass(name: &str) -> bool {
    name.to_lowercase().contains("glass")
}

/// The `KHR_texture_transform` of a texture: its texture coordinates are mapped as
/// `uv' = offset + R(rotation) * (scale * uv)`, the affine map the extension's GLSL has it (a
/// rotation of the UVs, counter-clockwise about the origin, in radians). It is applied to every
/// texture coordinate of the vertices once, which is the same map as applying it after
/// interpolation: an affine map commutes with it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct UvTransform {
    /// The offset of the texture coordinate origin, in texture sizes.
    pub offset: [f32; 2],
    /// The rotation of the UVs, radians.
    pub rotation: f32,
    /// The scale of the texture coordinates.
    pub scale: [f32; 2],
}

impl UvTransform {
    /// The extension's defaults: no transform.
    pub const IDENTITY: UvTransform = UvTransform {
        offset: [0.0; 2],
        rotation: 0.0,
        scale: [1.0; 2],
    };

    /// Whether it leaves every texture coordinate where it is.
    pub fn is_identity(&self) -> bool {
        *self == UvTransform::IDENTITY
    }

    /// The sine and cosine of its rotation, from the portable maths: taken once per model, not
    /// per vertex.
    pub fn sin_cos(&self) -> (f32, f32) {
        let (sin, cos) = Portable::psin_cos(f64::from(self.rotation));
        (sin as f32, cos as f32)
    }

    /// The texture coordinate `uv` as the texture samples it.
    pub fn apply(&self, uv: [f32; 2], (sin, cos): (f32, f32)) -> [f32; 2] {
        let (u, v) = (self.scale[0] * uv[0], self.scale[1] * uv[1]);
        [
            self.offset[0] + cos * u - sin * v,
            self.offset[1] + sin * u + cos * v,
        ]
    }
}

/// Whether an image as a `data:` URI keeps the model from being read ([`refusal`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataImages {
    /// It does: the renderer refuses such an image, as a host hands it files and a pack's
    /// model refers to files inside `assets/`.
    Refuse,
    /// It does not: the import into a pack takes such images into its texture store
    /// ([`crate::textures::import`]), so it reads the file before it does.
    Allow,
}

/// What a file uses, as [`read`] found it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Features {
    /// What is left out or approximated, as sentences: the model is drawn without it
    /// (`model.check`'s `problems`, `asset.list`'s `warnings`, a picture's `problems`).
    pub problems: Vec<String>,
    /// What is worth knowing and changes nothing: how a feature is drawn.
    pub notes: Vec<String>,
    /// Per material of the file: the transform its texture coordinates are mapped with
    /// (`None`: none): the transform every texture of the material shares, else that of its
    /// base colour texture, said in `problems`.
    pub uv_transforms: Vec<Option<UvTransform>>,
    /// Per material: its `KHR_materials_transmission` factor (0 without the extension).
    pub transmission: Vec<f32>,
    /// Per material: the `TANGENT` of the meshes that draw with it ([`Tangents`]), filled for
    /// every material; said in `notes` for a normal-mapped one.
    pub tangents: Vec<Tangents>,
}

/// The `TANGENT` of the meshes that draw with a material: the file's tangents a normal map is
/// shaded in, and the meshes left to a frame built per pixel. A tangent is read when its
/// accessor is well formed, with a vertex each and finite; the last is seen when the file is
/// read, and said there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tangents {
    /// The meshes whose `TANGENT` is read, by name: their normal map is shaded in the frame it
    /// gives.
    pub file: Vec<String>,
    /// The meshes that have no `TANGENT`, or none that is whole, by name: their normal map is
    /// shaded in a frame built per pixel from screen-space derivatives.
    pub derivatives: Vec<String>,
}

/// Why the engine cannot draw the model at all, if it cannot: it requires an extension the
/// engine does not read, a mesh is in a compression the engine cannot decode, or (unless
/// `data_images` allows it) an image is a `data:` URI. One sentence, the first reason in that
/// order. The model is then the magenta box with the reason, whoever reads it.
pub fn refusal(doc: &gltf::Document, root: &Value, data_images: DataImages) -> Option<String> {
    let required: Vec<&str> = doc
        .extensions_required()
        .filter(|name| use_of(name) == Use::LeftOut)
        .collect();
    if let Some(why) = required_sentence(&required) {
        return Some(why);
    }
    let mut compressed: Vec<(String, BTreeSet<&str>)> = Vec::new();
    for mesh in doc.meshes() {
        for p in mesh.primitives() {
            let Some(extensions) = primitive_json(root, mesh.index(), p.index())
                .and_then(|p| p.get("extensions"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            let found: BTreeSet<&str> = extensions
                .keys()
                .map(String::as_str)
                .filter(|name| COMPRESSION.contains(name))
                .collect();
            if found.is_empty() {
                continue;
            }
            let name = mesh_name(mesh.index(), mesh.name());
            match compressed.iter_mut().find(|(n, _)| *n == name) {
                Some((_, have)) => have.extend(found),
                None => compressed.push((name, found)),
            }
        }
    }
    if !compressed.is_empty() {
        let names: Vec<String> = compressed
            .iter()
            .take(MAX_NAMED_MESHES)
            .map(|(name, _)| format!("`{name}`"))
            .collect();
        let more = compressed.len().saturating_sub(names.len());
        let mut all: BTreeSet<&str> = BTreeSet::new();
        for (_, found) in &compressed {
            all.extend(found.iter().copied());
        }
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        return Some(format!(
            "mesh{} {}{more} {} in {}, which the engine cannot decode: export the model \
             without compression",
            if compressed.len() == 1 { "" } else { "es" },
            list(names.iter().cloned()),
            if compressed.len() == 1 { "is" } else { "are" },
            list(all.iter().map(|n| format!("`{n}`")))
        ));
    }
    if data_images == DataImages::Refuse {
        let any = |key: &str, test: fn(&Value) -> bool| {
            root.get(key)
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().any(test))
        };
        let embedded = |image: &Value| {
            image
                .get("uri")
                .and_then(Value::as_str)
                .is_some_and(|uri| uri.starts_with("data:"))
        };
        if any("images", embedded) {
            return Some(
                "an image is embedded as a data: URI, which the engine does not read: save \
                 the model as .glb, with its images as files beside it, or import it into \
                 a pack (its images go to the texture store)"
                    .into(),
            );
        }
    }
    None
}

/// [`refusal`] for the extensions a file requires, from the JSON the `gltf` crate has parsed
/// and before it validates the rest: the crate refuses such a file with a sentence nobody can
/// act on ("Unsupported extension"), and this one names the way out. It is every reader's,
/// through [`crate::model::open`].
pub fn required_refusal(root: &gltf::json::Root) -> Option<String> {
    let required: Vec<&str> = root
        .extensions_required
        .iter()
        .map(String::as_str)
        .filter(|name| use_of(name) == Use::LeftOut)
        .collect();
    required_sentence(&required)
}

/// The sentence for the extensions `required` the engine does not read (none for none).
fn required_sentence(required: &[&str]) -> Option<String> {
    if required.is_empty() {
        return None;
    }
    Some(format!(
        "the model requires the extension{} {}, which the engine does not read, so it cannot \
         be drawn; export it without {}",
        if required.len() == 1 { "" } else { "s" },
        list(required.iter().map(|n| format!("`{n}`"))),
        if required.len() == 1 { "it" } else { "them" }
    ))
}

/// What `doc` (with its JSON `root`) uses and what the engine does with it. Call it on a file
/// [`refusal`] lets through. An image's format is read from its MIME type and its file name
/// (`image_format`); the renderer says it when bytes it cannot decode are drawn without.
pub fn read(doc: &gltf::Document, root: &Value) -> Features {
    let mut out = Features::default();
    // The extensions of the whole file.
    let mut seen: Vec<&str> = Vec::new();
    for name in doc.extensions_used() {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        if use_of(name) == Use::LeftOut {
            out.problems.push(format!(
                "the file uses the extension `{name}`, which the engine does not read: {}; \
                 export without it",
                left_out_what(name)
            ));
        }
    }
    // The meshes: what is not played and what is not drawn.
    for mesh in doc.meshes() {
        let name = mesh_name(mesh.index(), mesh.name());
        let (mut said_targets, mut said_mode) = (false, false);
        for p in mesh.primitives() {
            let json = primitive_json(root, mesh.index(), p.index());
            let targets = json
                .and_then(|p| p.get("targets"))
                .and_then(Value::as_array)
                .is_some_and(|t| !t.is_empty());
            if targets && !said_targets {
                said_targets = true;
                out.problems.push(format!(
                    "mesh `{name}` has morph targets, which the engine does not play"
                ));
            }
            let not_drawn = match p.mode() {
                gltf::mesh::Mode::Triangles
                | gltf::mesh::Mode::TriangleStrip
                | gltf::mesh::Mode::TriangleFan => None,
                gltf::mesh::Mode::Points => Some("points"),
                gltf::mesh::Mode::Lines => Some("lines"),
                gltf::mesh::Mode::LineLoop => Some("a line loop"),
                gltf::mesh::Mode::LineStrip => Some("a line strip"),
            };
            if let (Some(what), false) = (not_drawn, said_mode) {
                said_mode = true;
                out.problems.push(format!(
                    "mesh `{name}` has a primitive drawn as {what}, which the engine does not \
                     draw (triangles, strips and fans are)"
                ));
            }
        }
    }
    // The images: a format the engine does not decode, and where it is used.
    let materials = materials_json(root);
    // The images and textures are read from the JSON: the crate's `Image::source` panics on
    // an image without a MIME type, which its validation lets through.
    let textures_of = |source: usize| -> Vec<usize> {
        root.get("textures")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(_, t)| t.get("source").and_then(Value::as_u64) == Some(source as u64))
            .map(|(t, _)| t)
            .collect()
    };
    let images = root.get("images").and_then(Value::as_array);
    for (i, image) in images.into_iter().flatten().enumerate() {
        let uri = image.get("uri").and_then(Value::as_str);
        let mime = image.get("mimeType").and_then(Value::as_str);
        let Some(format) = image_format(None, mime, uri).filter(|f| !f.decoded()) else {
            continue;
        };
        let textures = textures_of(i);
        let mut uses: Vec<String> = Vec::new();
        for (i, json) in materials.iter().enumerate() {
            for (role, info) in slots(json) {
                let used = info
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|t| usize::try_from(t).ok())
                    .is_some_and(|t| textures.contains(&t));
                if used {
                    uses.push(format!(
                        "the `{role}` texture of material `{}`",
                        material_name(doc, i)
                    ));
                }
            }
        }
        let uses = match uses.split_last() {
            Some((last, [])) => format!(", {last},"),
            Some((last, head)) => format!(", {} and {last},", head.join(", ")),
            None => String::new(),
        };
        let a = if format == ImageFormat::Other {
            "an"
        } else {
            "a"
        };
        out.problems.push(format!(
            "image {}{uses} is {a} {} image, which the engine does not decode (PNG and JPEG \
             are); it is drawn without it",
            i,
            format.name()
        ));
    }
    // The materials: their texture coordinate transforms and sets, their glow, their
    // transmission, and the tangents of their normal maps.
    for (i, _) in doc.materials().enumerate() {
        let name = material_name(doc, i);
        let json = materials.get(i).cloned().unwrap_or(Value::Null);
        let found = material_features(doc, i, &name, &json, &mut out);
        out.uv_transforms.push(found.uv_transform);
        out.transmission.push(found.transmission);
        let normal_mapped = doc
            .materials()
            .nth(i)
            .is_some_and(|m| m.normal_texture().is_some());
        let found = tangents(doc, i, &name, normal_mapped, &mut out);
        out.tangents.push(found);
    }
    out
}

/// What [`read`] found of one material.
struct MaterialFeatures {
    uv_transform: Option<UvTransform>,
    transmission: f32,
}

/// The features of material `i` (named `name`, its JSON `json`): its texture coordinate
/// transform (the one every texture shares, else its base colour texture's), the texture
/// coordinate sets it uses, its glow, its transmission, and what is left out of each.
fn material_features(
    doc: &gltf::Document,
    i: usize,
    name: &str,
    json: &Value,
    out: &mut Features,
) -> MaterialFeatures {
    let material = doc.materials().nth(i);
    // Each texture's own transform (identity left out) and its texture coordinate set.
    let mut own: Vec<(&'static str, Option<UvTransform>)> = Vec::new();
    for (role, info) in slots(json) {
        let set = info
            .pointer("/extensions/KHR_texture_transform/texCoord")
            .and_then(Value::as_u64)
            .or_else(|| info.get("texCoord").and_then(Value::as_u64))
            .unwrap_or(0);
        if set != 0 {
            out.problems.push(format!(
                "the `{role}` texture of material `{name}` uses `TEXCOORD_{set}`, which the \
                 engine does not read: it is mapped with `TEXCOORD_0`"
            ));
        }
        match transform_of(info) {
            Ok(transform) => own.push((role, transform.filter(|t| !t.is_identity()))),
            Err(why) => {
                out.problems.push(format!(
                    "the `KHR_texture_transform` of the `{role}` texture of material `{name}` \
                     is not well formed ({why}): it is left out"
                ));
                own.push((role, None));
            }
        }
    }
    // One texture coordinate set per vertex: every texture takes the one transform they all
    // share, else the base colour texture's.
    let mut distinct: Vec<Option<UvTransform>> = Vec::new();
    for (_, t) in &own {
        if !distinct.contains(t) {
            distinct.push(*t);
        }
    }
    let uv_transform = if distinct.len() <= 1 {
        distinct.first().copied().flatten()
    } else {
        let applied_role = if own.iter().any(|(role, _)| *role == "base_color") {
            "base_color"
        } else {
            own.first().map_or("", |(role, _)| *role)
        };
        let applied = own
            .iter()
            .find(|(role, _)| *role == applied_role)
            .and_then(|(_, t)| *t);
        for (role, t) in &own {
            if t != &applied {
                out.problems.push(format!(
                    "the `{role}` texture of material `{name}` is mapped with the transform of \
                     its `{applied_role}` texture ({}) instead of its own ({}): the engine maps \
                     every texture of a material with one texture coordinate set",
                    describe(applied),
                    describe(*t)
                ));
            }
        }
        applied
    };
    // The glow: the factor, the strength and the texture are read; the texture multiplies
    // them, so a factor that is black (glTF's default, where a file leaves it out) shows none
    // of it.
    let emissive_texture = material
        .as_ref()
        .is_some_and(|m| m.emissive_texture().is_some());
    if emissive_texture
        && material
            .as_ref()
            .is_some_and(|m| m.emissive_factor().iter().all(|&e| e == 0.0))
    {
        out.notes.push(format!(
            "material `{name}` has an emissive texture and an emissive factor of black (glTF's \
             default where the file leaves it out): nothing glows; set an emissive factor of 1 \
             to show the texture"
        ));
    }
    // Transmission: thin glass of the factor.
    let mut transmission = 0.0f32;
    if let Some(ext) = json.pointer("/extensions/KHR_materials_transmission") {
        match ext.get("transmissionFactor").and_then(Value::as_f64) {
            None => {}
            Some(factor) if factor.is_finite() && (factor as f32).is_finite() => {
                transmission = (factor as f32).clamp(0.0, 1.0);
            }
            Some(_) => out.problems.push(format!(
                "the `transmissionFactor` of material `{name}` is not a finite number: it is \
                 read as 0"
            )),
        }
        if transmission > 0.0 {
            out.notes.push(format!(
                "material `{name}` is transmissive ({}): it is drawn as the \
                 renderer's thin glass, its base colour the tint and its opacity what is not \
                 transmitted ({})",
                shown(transmission),
                shown(1.0 - transmission)
            ));
            if ext.get("transmissionTexture").is_some_and(|t| !t.is_null()) {
                out.problems.push(format!(
                    "material `{name}` has a transmission texture, which the engine does not \
                     read: the whole material is glass of its transmission factor \
                     ({transmission})"
                ));
            }
        }
    }
    let glass = transmission > 0.0
        || material
            .as_ref()
            .is_some_and(|m| is_glass(m.name().unwrap_or("")));
    if glass {
        // What is left out, each with its own verb (one item keeps its own number).
        let mut left: Vec<(&str, &str)> = Vec::new();
        if !own.is_empty() {
            left.push(("its textures", "are"));
        }
        let glows = material.as_ref().is_some_and(|m| {
            m.emissive_texture().is_some() || m.emissive_factor().iter().any(|&e| e != 0.0)
        });
        if glows {
            left.push(("its glow", "is"));
        }
        if !left.is_empty() {
            let verb = if left.len() == 1 {
                left.first().map_or("are", |(_, verb)| *verb)
            } else {
                "are"
            };
            out.problems.push(format!(
                "material `{name}` is glass: the renderer's glass takes one tint and does not \
                 glow, so {} {verb} left out",
                list(left.iter().map(|(what, _)| what.to_string()))
            ));
        }
        if json.get("alphaMode").and_then(Value::as_str) == Some("MASK") {
            out.problems.push(format!(
                "material `{name}` is glass with an alpha mask, which the engine leaves out: \
                 the renderer's glass is not cut out"
            ));
        }
    }
    MaterialFeatures {
        uv_transform,
        transmission,
    }
}

/// The `TANGENT` of the meshes that draw with material `i`: which are read (a well formed
/// accessor, a vertex each) and which leave the normal map to a frame built per pixel from
/// screen-space derivatives. Said once for a normal-mapped material (`normal_mapped`), as
/// information; a `TANGENT` accessor that is not well formed is said too, with its reason.
fn tangents(
    doc: &gltf::Document,
    material: usize,
    name: &str,
    normal_mapped: bool,
    out: &mut Features,
) -> Tangents {
    let (mut file, mut without): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut broken: Vec<(String, String)> = Vec::new();
    for m in doc.meshes() {
        let mesh = mesh_name(m.index(), m.name());
        for p in m
            .primitives()
            .filter(|p| p.material().index() == Some(material))
        {
            let whole = match p.get(&gltf::Semantic::Tangents) {
                None => Err(None),
                Some(accessor) => check_tangents(
                    &accessor,
                    p.get(&gltf::Semantic::Positions).map(|a| a.count()),
                ),
            };
            match whole {
                Ok(()) => push_once(&mut file, mesh.clone()),
                Err(None) => push_once(&mut without, mesh.clone()),
                Err(Some(why)) => {
                    if !broken.iter().any(|(m, _)| *m == mesh) {
                        broken.push((mesh.clone(), why));
                    }
                }
            }
        }
    }
    let mut derivatives = without.clone();
    for (mesh, why) in broken {
        if !derivatives.contains(&mesh) {
            derivatives.push(mesh.clone());
        }
        out.notes.push(format!(
            "mesh `{mesh}`: {why}; the `TANGENT` is not read, and its normal map is shaded in a \
             frame built per pixel from screen-space derivatives"
        ));
    }
    if normal_mapped {
        let frame = "a frame built per pixel from screen-space derivatives";
        let said = if file.is_empty() {
            let mut said = format!("the normal map of material `{name}` is shaded in {frame}");
            if !without.is_empty() {
                said.push_str(&format!(
                    ": {} {} no `TANGENT`",
                    list(without.iter().map(|m| format!("`{m}`"))),
                    if without.len() == 1 { "has" } else { "have" }
                ));
            }
            said
        } else if derivatives.is_empty() {
            format!(
                "the normal map of material `{name}` is shaded in the frame of the file's \
                 `TANGENT` ({})",
                list(file.iter().map(|m| format!("`{m}`")))
            )
        } else {
            format!(
                "the normal map of material `{name}` is shaded in the frame of the file's \
                 `TANGENT` where the mesh carries a whole one ({}), and in {frame} where it \
                 does not ({})",
                list(file.iter().map(|m| format!("`{m}`"))),
                list(derivatives.iter().map(|m| format!("`{m}`")))
            )
        };
        out.notes.push(said);
    }
    Tangents { file, derivatives }
}

/// Whether the `TANGENT` accessor of a primitive can be read: Vec4 of f32, not sparse, not
/// empty, inside its view and its buffer, with as many elements as the primitive has vertices
/// (`positions`, the count of its `POSITION`). `Err(None)` without a `TANGENT` at all.
fn check_tangents(
    tangents: &gltf::Accessor,
    positions: Option<usize>,
) -> Result<(), Option<String>> {
    use gltf::accessor::{DataType as D, Dimensions as V};
    if let Err(why) = crate::model::check_accessor(tangents, "TANGENT", &[V::Vec4], &[D::F32]) {
        return Err(Some(why));
    }
    match positions {
        Some(count) if count == tangents.count() => Ok(()),
        Some(count) => Err(Some(format!(
            "the TANGENT accessor {} has {} values for {count} vertices",
            tangents.index(),
            tangents.count()
        ))),
        None => Ok(()),
    }
}

/// What is left out of an extension the engine does not read, for its sentence.
fn left_out_what(name: &str) -> &'static str {
    match name {
        "EXT_texture_webp" => "its WebP images are not decoded (PNG and JPEG are)",
        "KHR_texture_basisu" => "its KTX2 images are not decoded (PNG and JPEG are)",
        "KHR_materials_unlit" => "an unlit material is drawn as a lit one",
        "KHR_lights_punctual" => "its lights are not drawn (a `light` component lights)",
        "KHR_materials_volume" => {
            "the thickness and the refraction of a transmissive material are left out"
        }
        "KHR_materials_ior" => "its index of refraction is left out",
        "KHR_materials_specular" => "its specular parameters are left out",
        "KHR_materials_pbrSpecularGlossiness" => {
            "a specular-glossiness material is drawn with the metallic-roughness defaults"
        }
        "KHR_materials_variants" => "its material variants are left out",
        _ => "what it adds is left out of the picture",
    }
}

/// The JSON of the document's materials, in their order; empty for a document without.
fn materials_json(root: &Value) -> &[Value] {
    let empty: &[Value] = &[];
    root.get("materials")
        .and_then(Value::as_array)
        .map_or(empty, Vec::as_slice)
}

/// The JSON of primitive `prim` of mesh `mesh`.
fn primitive_json(root: &Value, mesh: usize, prim: usize) -> Option<&Value> {
    root.get("meshes")?.get(mesh)?.get("primitives")?.get(prim)
}

/// The texture slots of a material the engine maps, in the order it lists them: the role and
/// where the textureInfo is in the material's JSON.
const SLOTS: [(&str, &str); 5] = [
    ("base_color", "/pbrMetallicRoughness/baseColorTexture"),
    (
        "metallic_roughness",
        "/pbrMetallicRoughness/metallicRoughnessTexture",
    ),
    ("normal", "/normalTexture"),
    ("occlusion", "/occlusionTexture"),
    ("emissive", "/emissiveTexture"),
];

/// The textures a material's JSON names, by role, in the order of [`SLOTS`].
fn slots(material: &Value) -> Vec<(&'static str, &Value)> {
    SLOTS
        .iter()
        .filter_map(|(role, path)| material.pointer(path).map(|info| (*role, info)))
        .collect()
}

/// The `KHR_texture_transform` of a texture (`None` without one). An error, saying which
/// field, when one is not a pair of finite numbers or a finite number.
fn transform_of(info: &Value) -> Result<Option<UvTransform>, String> {
    let Some(ext) = info.pointer("/extensions/KHR_texture_transform") else {
        return Ok(None);
    };
    if !ext.is_object() {
        return Err("it is not an object".into());
    }
    let pair = |key: &str, default: [f32; 2]| -> Result<[f32; 2], String> {
        match ext.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Array(a)) if a.len() == 2 => {
                let x = a.first().and_then(Value::as_f64);
                let y = a.get(1).and_then(Value::as_f64);
                match (x, y) {
                    (Some(x), Some(y))
                        if x.is_finite()
                            && y.is_finite()
                            && (x as f32).is_finite()
                            && (y as f32).is_finite() =>
                    {
                        Ok([x as f32, y as f32])
                    }
                    _ => Err(format!("`{key}` is not a pair of finite numbers")),
                }
            }
            Some(_) => Err(format!("`{key}` is not a pair of numbers")),
        }
    };
    let offset = pair("offset", [0.0; 2])?;
    let scale = pair("scale", [1.0; 2])?;
    let rotation = match ext.get("rotation") {
        None | Some(Value::Null) => 0.0,
        Some(v) => match v.as_f64() {
            Some(r) if r.is_finite() && (r as f32).is_finite() => r as f32,
            _ => return Err("`rotation` is not a finite number".into()),
        },
    };
    Ok(Some(UvTransform {
        offset,
        rotation,
        scale,
    }))
}

/// A factor in a sentence, to a thousandth (0.8 transmits 0.2, not 0.19999999).
fn shown(factor: f32) -> f32 {
    (factor * 1000.0).round() / 1000.0
}

/// A transform in a sentence: its parts that are not the defaults, or `none`.
fn describe(transform: Option<UvTransform>) -> String {
    let Some(t) = transform else {
        return "none".into();
    };
    let mut parts: Vec<String> = Vec::new();
    if t.offset != [0.0; 2] {
        parts.push(format!("offset [{}, {}]", t.offset[0], t.offset[1]));
    }
    if t.rotation != 0.0 {
        parts.push(format!("rotation {} rad", t.rotation));
    }
    if t.scale != [1.0; 2] {
        parts.push(format!("scale [{}, {}]", t.scale[0], t.scale[1]));
    }
    if parts.is_empty() {
        "none".into()
    } else {
        parts.join(", ")
    }
}

/// How a mesh is named in a sentence: its name, else `mesh {i}`.
fn mesh_name(index: usize, name: Option<&str>) -> String {
    name.filter(|n| !n.is_empty())
        .map_or_else(|| format!("mesh {index}"), str::to_string)
}

/// How a material is named in a sentence: its name, else `material {i}`.
fn material_name(doc: &gltf::Document, index: usize) -> String {
    doc.materials()
        .nth(index)
        .and_then(|m| m.name())
        .filter(|n| !n.is_empty())
        .map_or_else(|| format!("material {index}"), str::to_string)
}

/// The items as a sentence lists them: `a`; `a and b`; `a, b and c`. Nothing for no item.
fn list(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.collect();
    match items.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, head)) => format!("{} and {last}", head.join(", ")),
        None => String::new(),
    }
}

/// `item` added to `list` unless it is there already.
fn push_once(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}
