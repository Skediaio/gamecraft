//! `anim.import`, `anim.list`, `anim.get` and `anim.check`: motion capture put on a
//! character's skeleton (`docs/design/mocap.md`). A motion file (BVH, or the animation of a
//! glTF file), the clip list beside a model or a clip file, read headlessly; the retargeting
//! is `gamecraft_project::retarget`, the one the renderer does when it reads a model that has
//! a clip list beside it. `anim.import {to: true}` writes a clip list beside a model, as a
//! recipe (the source file and the map rebuild the clip: nothing baked is kept). Every error
//! names the parameter and the nearest valid value.

use crate::commands::{host_spec, strip_owner};
use crate::fields::{Fields, describe, shorten};
use crate::host::Host;
use gamecraft_engine::{CommandSpec, ParamSpec, ParamType as T, param};
use gamecraft_project::retarget::{self as rt, Clip, Options, Recipe, Report, Target, Verdict};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const IMPORT: &str = "anim.import";
const LIST: &str = "anim.list";
const GET: &str = "anim.get";
const CHECK: &str = "anim.check";

/// The end of a clip file's name.
const CLIP_SUFFIX: &str = ".clip.json";

/// What a path names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A BVH file, or a glTF file read for one animation of it.
    Motion,
    /// A glTF model, read for its own animations and the clip list beside it.
    Model,
    /// A clip list beside a model.
    List,
    /// A clip file (`gamecraft_clip` 1).
    ClipFile,
}

impl Kind {
    fn of(given: &str) -> Result<Self, String> {
        let lower = given.trim().to_ascii_lowercase();
        if lower.ends_with(".bvh") {
            Ok(Kind::Motion)
        } else if lower.ends_with(".glb") || lower.ends_with(".gltf") {
            Ok(Kind::Model)
        } else if lower.ends_with(rt::LIST_SUFFIX) {
            Ok(Kind::List)
        } else if lower.ends_with(CLIP_SUFFIX) {
            Ok(Kind::ClipFile)
        } else {
            Err(format!(
                "`path` `{}` is not a motion file, a model, a clip list or a clip file: give a \
                 .bvh, a .glb or .gltf file, a `<model>{}` or a `<name>{CLIP_SUFFIX}` file",
                shorten(given),
                rt::LIST_SUFFIX
            ))
        }
    }

    /// Whether a path of this kind is read as a motion (its first animation for a glTF).
    fn is_motion(self) -> bool {
        matches!(self, Kind::Motion | Kind::Model)
    }

    fn said(self) -> &'static str {
        match self {
            Kind::Motion | Kind::Model => "motion file",
            Kind::List => "clip list",
            Kind::ClipFile => "clip file",
        }
    }
}

/// The commands' specs.
pub(crate) fn specs() -> Vec<CommandSpec> {
    let recipe = |more: Vec<ParamSpec>| -> Vec<ParamSpec> {
        recipe_params().into_iter().chain(more).collect()
    };
    vec![
        host_spec(
            IMPORT,
            "Import motion",
            "Reads a motion capture (a BVH file, or one animation of a glTF file) and puts it \
             on a character's skeleton as a clip. The answer is the report of the \
             retargeting (each joint of the file and the joint it became, what was left out, \
             the scale, the root's speed and turn, the foot contacts of the capture and how \
             far each stayed where it landed once the leg was solved to pin it, the notes), \
             the clip \
             (name, duration, frames, speed, turn, loop) and its check. With `to: true` the \
             clip is written as a recipe into the clip list beside `model` \
             (`<model>.clips.json`): a new list, or the one there with a clip of the same \
             name replaced. The renderer builds the list's clips when it reads the model, in \
             front of the file's own, so a clip named like one of them is played in its \
             place. The source file stays where it is and needs a licence record of its own \
             (`asset.import` writes one). The world does not change.",
            recipe(vec![
                param(
                    "to",
                    T::Boolean,
                    "Write the clip as a recipe into the clip list beside `model`; `model` is \
                 then needed.",
                )
                .default(json!(false)),
            ]),
            "{name, scheme, mapped: [[file, skeleton]], not_in_skeleton, unmapped, still, \
             source_leg_m, skeleton_leg_m, scale, facing_deg, facing_from, frames, fps, \
             duration_s, root_travel_m, speed_mps, speed_from, turn_rate_deg, loop, loop_from, \
             seam_m, seam_deg, contacts: [{foot, from_s, to_s, slide_mps}], pinned: [{foot, \
             from_s, to_s, drift_m}], notes, skeleton, \
             clip: {name, duration_s, frames, speed_mps, turn_rate_deg, loop, tracks}, check, \
             list?: {path, clips}}",
            json!({"path": "walk.bvh"}),
        ),
        host_spec(
            LIST,
            "List animations",
            "Says what a file holds: a BVH file (its frames, its frame rate, its joints), a \
             glTF file (its animations with their durations and channels, and the clip list \
             beside it when there is one), a clip list (its recipes) or a clip file (its \
             tracks). Nothing is retargeted.",
            vec![
                param(
                    "path",
                    T::String,
                    "A .bvh, a .glb or .gltf file, a `<model>.clips.json` or a `.clip.json` file, \
                 inside the read root.",
                )
                .required(),
            ],
            "{path, kind, format?, frames?, fps?, duration_s?, joints?, unit? | animations?, \
             clip_list? | clips? | clip?, tracks?}",
            json!({"path": "mannequin.glb"}),
        ),
        host_spec(
            GET,
            "Get animation",
            "Gives one clip: a motion file read onto a skeleton (as `anim.import` does, without \
             writing), a clip of a clip list (`name` picks it), or a clip file. Its tracks are \
             summarised (each joint, how many keys, how far it turns, how far it travels); with \
             `full: true` every key is in the answer. The report of the retargeting comes with \
             a clip that was built from a motion.",
            recipe(vec![
                param(
                    "full",
                    T::Boolean,
                    "Every key of every track, not only the summary, and `file`: the clip as a clip \
                     file (`gamecraft_clip` 1), to save as `<name>.clip.json`.",
                )
                .default(json!(false)),
            ]),
            "{name, skeleton, clip: {name, duration_s, frames, speed_mps, turn_rate_deg, loop, \
             tracks}, tracks: [{joint, rotation_keys?, turns_deg?, translation_keys?, \
             travel_m?, from?, rotation?, translation?}], times?, file?, ...the report of \
             retargeting (a motion file)}",
            json!({"path": "walk.bvh"}),
        ),
        host_spec(
            CHECK,
            "Check animation",
            "Checks one clip against a skeleton, as `anim.get` reads it: every track names a \
             joint of the skeleton, the keys are whole, the lowest foot is on the ground \
             (within 3 cm), the planted feet are still in the world while the body moves at \
             the clip's speed, and a looping clip closes. The answer is the verdict: `ok`, the \
             problems in sentences, the lowest foot, the seam and the planted feet with their \
             slide.",
            recipe(vec![]),
            "{ok, problems, lowest_foot_m, seam_m, seam_deg, planted: [{foot, from_s, to_s, \
             slide_mps}], clip: {name, duration_s, frames, speed_mps, turn_rate_deg, loop, \
             tracks}, report?}",
            json!({"path": "walk.bvh", "model": "mannequin.glb"}),
        ),
    ]
}

/// The parameters every command of a recipe takes.
fn recipe_params() -> Vec<ParamSpec> {
    vec![
        param(
            "path",
            T::String,
            "The file, inside the read root: a motion capture (.bvh, or a .glb or .gltf with \
             an animation), a clip list beside a model (`<model>.clips.json`) or a clip file \
             (`.clip.json`).",
        )
        .required(),
        param(
            "model",
            T::String,
            "The model whose skeleton the clip is put on (.glb, or .gltf with its files beside \
             it), inside the read root. Left out, the canonical skeleton is taken.",
        ),
        param(
            "name",
            T::String,
            "The clip's name; for a clip list, the recipe to read (the first when left out). A \
             motion file's clip is named after its file (`walk.bvh` gives `walk`).",
        ),
        param(
            "animation",
            T::String,
            "Which animation of a glTF file: its name, or its number from 0. The first when \
             left out.",
        ),
        param(
            "unit_m",
            T::Number,
            "The length of a BVH file's unit in metres (0.01 for centimetres).",
        )
        .unit("m")
        .default(json!(0.01)),
        param(
            "fps",
            T::Number,
            "The frame rate a glTF animation is sampled at, 1 to 240.",
        )
        .unit("Hz")
        .default(json!(30)),
        param(
            "scheme",
            T::String,
            "The naming of the file's joints, when it is not the one that maps the most joints.",
        )
        .allowed(&["canonical", "cmu", "mixamo", "vrm", "biped"]),
        param(
            "map",
            T::Object,
            "A bone map as data, {\"their name\": \"canonical name\"}: it adds to the scheme and \
             overrides it.",
        ),
        param(
            "facing_deg",
            T::Number,
            "The turn about Y, in degrees, that makes the file face -Z, instead of the one \
             found from its root's travel or its format.",
        )
        .unit("deg"),
        param(
            "loop",
            T::Boolean,
            "Whether the last key flows into the first, instead of what the poses say.",
        ),
        param(
            "speed_mps",
            T::Number,
            "How fast the body moves while the clip plays, instead of the root's travel; give \
             it for a capture in place.",
        )
        .unit("m/s"),
        param(
            "scale",
            T::Number,
            "The scale from the file to the skeleton, instead of by the legs.",
        ),
        param(
            "contact_speed_mps",
            T::Number,
            "A foot slower than this in the world is still while it is low (0.25).",
        )
        .unit("m/s")
        .default(json!(0.25)),
        param(
            "contact_height_m",
            T::Number,
            "A foot lower than this over the ground is low (0.08).",
        )
        .unit("m")
        .default(json!(0.08)),
    ]
}

/// What the parameters of one call name.
struct Asked {
    path: String,
    kind: Kind,
    animation: Option<String>,
    name: Option<String>,
    model: Option<String>,
    unit_m: Option<f64>,
    fps: Option<f64>,
    options: Options,
    /// The parameters given that shape how a motion is read, which a clip list or a clip
    /// file takes from what is written instead.
    shaping: Vec<&'static str>,
}

impl Asked {
    /// The parameters of a call; an error names the parameter.
    fn of(p: &Fields) -> Result<Self, String> {
        let text = |key: &str| {
            p.str(key)
                .map_err(strip_owner)
                .map(|v| v.map(str::to_string))
        };
        let number = |key: &str| p.number(key).map_err(strip_owner);
        let flag = |key: &str| p.bool(key).map_err(strip_owner).map(|v| v.is_some());
        let path = p
            .required_str("path")
            .map_err(strip_owner)?
            .trim()
            .to_string();
        let kind = Kind::of(&path)?;
        let scheme = match text("scheme")? {
            None => None,
            Some(word) => Some(rt::Scheme::parse(&word).ok_or_else(|| {
                format!(
                    "`scheme` `{}` is not a naming scheme; the schemes are {}",
                    shorten(&word),
                    rt::Scheme::names()
                )
            })?),
        };
        let map = map_of(&p.object("map").map_err(strip_owner)?)?;
        let mut shaping = Vec::new();
        for (key, given) in [
            ("animation", text("animation")?.is_some()),
            ("unit_m", number("unit_m")?.is_some()),
            ("fps", number("fps")?.is_some()),
            ("scheme", scheme.is_some()),
            ("map", !map.is_empty()),
            ("facing_deg", number("facing_deg")?.is_some()),
            ("loop", flag("loop")?),
            ("speed_mps", number("speed_mps")?.is_some()),
            ("scale", number("scale")?.is_some()),
            ("contact_speed_mps", number("contact_speed_mps")?.is_some()),
        ] {
            if given {
                shaping.push(key);
            }
        }
        Ok(Asked {
            path,
            kind,
            animation: text("animation")?,
            name: text("name")?,
            model: text("model")?,
            unit_m: number("unit_m")?,
            fps: number("fps")?,
            options: Options {
                scheme,
                map,
                facing_deg: number("facing_deg")?,
                scale: number("scale")?,
                speed_mps: number("speed_mps")?,
                loop_: p.bool("loop").map_err(strip_owner)?,
                contact_speed_mps: number("contact_speed_mps")?.unwrap_or(rt::CONTACT_SPEED_MPS),
                contact_height_m: number("contact_height_m")?.unwrap_or(rt::CONTACT_HEIGHT_M),
            },
            shaping,
        })
    }

    /// The clip's name: given, else the motion file's (`walk.bvh` gives `walk`).
    fn clip_name(&self) -> String {
        self.name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| stem(&self.path))
            .unwrap_or_else(|| "clip".to_string())
    }

    /// The recipe that reads the motion file `path` names.
    fn recipe(&self) -> Recipe {
        Recipe {
            name: self.clip_name(),
            source: Some(self.path.clone()),
            clip: None,
            animation: self.animation.clone(),
            unit_m: self.unit_m,
            fps: self.fps,
            get_up: gamecraft_project::skin::Moments::default(),
            fall: None,
            left_hand: Vec::new(),
            options: self.options.clone(),
        }
    }
}

/// A clip as the commands read it.
struct Read {
    clip: Clip,
    /// The report of its retargeting; a clip file is played as it is and has none.
    report: Option<Report>,
    /// How low a foot is to be a contact: the recipe's, or the parameter's for a clip file.
    height_m: f64,
}

/// An object being built, key by key.
struct Said(serde_json::Map<String, Value>);

impl Said {
    fn new() -> Self {
        Said(serde_json::Map::new())
    }

    fn set(mut self, key: &str, value: Value) -> Self {
        self.0.insert(key.to_string(), value);
        self
    }

    fn into_value(self) -> Value {
        Value::Object(self.0)
    }
}

/// Puts `value` under `key` of an object that is one.
fn set(object: &mut Value, key: &str, value: Value) {
    if let Some(object) = object.as_object_mut() {
        object.insert(key.to_string(), value);
    }
}

/// A file's name without its folders and its extension (`motions/walk.bvh` gives `walk`).
fn stem(path: &str) -> Option<String> {
    Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
}

/// The folders and the file name of a path, as words without their separators.
fn parts(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

/// The bone map of a `map` parameter: every value a string, or the key is named.
fn map_of(object: &Value) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
    for (key, value) in object.as_object().into_iter().flatten() {
        let Value::String(canonical) = value else {
            return Err(format!(
                "`map`: the value of `{}` must be a string, the skeleton's joint the file's \
                 joint is mapped to; got {}",
                shorten(key),
                describe(value)
            ));
        };
        map.insert(key.clone(), canonical.clone());
    }
    Ok(map)
}

/// `file` as a recipe beside the model `model` names it: relative to the model's folder,
/// with `..` where it lies in a folder beside the model's (as a stored `.gltf` refers to
/// `../textures/`). Both are inside the read root, as every path a command takes is.
fn beside(model: &str, file: &str) -> Result<String, String> {
    let mut folders = parts(model);
    folders.pop();
    let file = parts(file);
    let mut common = 0;
    while folders.get(common).is_some() && folders.get(common) == file.get(common) {
        common += 1;
    }
    let mut out: Vec<&str> = vec![".."; folders.len() - common];
    out.extend_from_slice(file.get(common..).unwrap_or(&[]));
    if out.is_empty() {
        return Err("`path` is the model itself: give the motion file".to_string());
    }
    Ok(out.join("/"))
}

/// `rel` against `folder`, `.` and `..` resolved as words; `None` where that climbs out of
/// the root the paths are under.
fn plain_join(folder: &str, rel: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(rel.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            other => out.push(other),
        }
    }
    Some(out.join("/"))
}

/// The clip as a host summarises it.
fn clip_summary(clip: &Clip) -> Value {
    Said::new()
        .set("name", json!(clip.name))
        .set("duration_s", json!(clip.duration()))
        .set("frames", json!(clip.frames()))
        .set("speed_mps", json!(clip.speed_mps))
        .set("turn_rate_deg", json!(clip.turn_rate_deg))
        .set("loop", json!(clip.loop_))
        .set("tracks", json!(clip.tracks.len()))
        .into_value()
}

/// A track as a host summarises it, with every key when `full`.
fn track_summary(track: &rt::Track, full: bool) -> Value {
    let mut said = Said::new().set("joint", json!(track.joint));
    if let Some(first) = track.rotation.first().copied() {
        let turns = track
            .rotation
            .iter()
            .fold(0.0_f64, |most, q| most.max(rt::apart_deg(first, *q)));
        said = said
            .set("rotation_keys", json!(track.rotation.len()))
            .set("turns_deg", json!(turns));
        if full {
            said = said.set("rotation", json!(track.rotation));
        }
    }
    if let (Some(first), Some(last)) = (
        track.translation.first().copied(),
        track.translation.last().copied(),
    ) {
        let (dx, dy, dz) = (
            f64::from(last[0] - first[0]),
            f64::from(last[1] - first[1]),
            f64::from(last[2] - first[2]),
        );
        said = said
            .set("translation_keys", json!(track.translation.len()))
            .set("travel_m", json!((dx * dx + dy * dy + dz * dz).sqrt()))
            .set("from", json!(first));
        if full {
            said = said.set("translation", json!(track.translation));
        }
    }
    said.into_value()
}

/// The answer of a check.
fn verdict_of(verdict: &Verdict) -> Value {
    let mut out = serde_json::to_value(verdict).unwrap_or_else(|e| {
        Said::new()
            .set(
                "problems",
                json!([format!("the verdict could not be written as JSON: {e}")]),
            )
            .into_value()
    });
    set(&mut out, "ok", json!(verdict.ok()));
    out
}

/// The report of a retargeting as JSON, or the little it can say.
fn report_of(report: &Report) -> Value {
    serde_json::to_value(report).unwrap_or_else(|e| {
        Said::new()
            .set("name", json!(report.name))
            .set(
                "error",
                format!("the report could not be written as JSON: {e}").into(),
            )
            .into_value()
    })
}

/// A recipe as `anim.list` says it.
fn recipe_summary(recipe: &Recipe) -> Value {
    let mut said = recipe.to_json();
    if let Some(object) = said.as_object_mut() {
        object.remove("name");
    }
    Said::new()
        .set("name", json!(recipe.name))
        .set("recipe", said)
        .into_value()
}

/// The names of a list, to offer in an error.
fn list_names(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_string()
    } else {
        names
            .iter()
            .map(|n| format!("`{n}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Whether the bytes begin as a BVH file does.
fn is_bvh(bytes: &[u8]) -> bool {
    let head: Vec<u8> = bytes.iter().copied().take(64).collect();
    let head: String = String::from_utf8_lossy(&head)
        .trim_start_matches('\u{feff}')
        .trim_start()
        .chars()
        .take(9)
        .collect();
    head.eq_ignore_ascii_case("HIERARCHY")
}

/// A clip file (`gamecraft_clip` 1).
fn clip_file(bytes: &[u8], path: &str) -> Result<Clip, String> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("`path` `{}` is not JSON: {e}", shorten(path)))?;
    Clip::from_json(&value).map_err(|why| format!("`path` `{}`: {why}", shorten(path)))
}

/// The animations of a glTF file from its JSON, with the duration the file declares for each:
/// the last time of its slowest sampler.
fn gltf_animations(bytes: &[u8], path: &str) -> Result<Vec<Value>, String> {
    let root: Value = serde_json::from_slice(
        gamecraft_project::model::split_glb(bytes)
            .map_err(|e| format!("`path` `{}`: {e}", shorten(path)))?
            .0,
    )
    .map_err(|e| format!("`path` `{}`: not JSON: {e}", shorten(path)))?;
    let accessors = root.get("accessors").and_then(Value::as_array);
    let end_of = |sampler: &Value| -> Option<f64> {
        let index = sampler.get("input")?.as_u64()?;
        accessors?
            .get(index as usize)?
            .get("max")?
            .as_array()?
            .first()?
            .as_f64()
    };
    Ok(root
        .get("animations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, animation)| {
            let duration = animation
                .get("samplers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(end_of)
                .fold(None, |longest: Option<f64>, end| match longest {
                    Some(t) if t >= end => longest,
                    _ => Some(end),
                });
            let channels = animation
                .get("channels")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Said::new()
                .set("index", json!(index))
                .set(
                    "name",
                    json!(
                        animation
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    ),
                )
                .set("duration_s", json!(duration))
                .set("channels", json!(channels))
                .into_value()
        })
        .collect())
}

impl Host {
    /// `anim.import {path, model?, name?, animation?, unit_m?, fps?, scheme?, map?, \
    /// facing_deg?, loop?, speed_mps?, scale?, contact_speed_mps?, contact_height_m?, to?}`.
    pub(crate) fn anim_import(&mut self, p: &Fields) -> Result<Value, String> {
        let asked = Asked::of(p)?;
        if !asked.kind.is_motion() {
            return Err(format!(
                "`path` `{}` names a {}: `anim.import` reads a motion file (.bvh, or a glTF \
                 file with an animation)",
                shorten(&asked.path),
                asked.kind.said()
            ));
        }
        let to = p.bool("to").map_err(strip_owner)?.unwrap_or(false);
        let (target, skeleton) = self.skeleton_of(&asked)?;
        let mut read = |file: &str| self.read_inside(file);
        let (clip, report) = rt::build(&asked.recipe(), &target, &mut read)
            .map_err(|why| format!("clip `{}` is not built: {why}", asked.clip_name()))?;
        let verdict = rt::check(&clip, &target, asked.options.contact_height_m)?;
        let mut out = report_of(&report);
        set(&mut out, "skeleton", skeleton);
        set(&mut out, "clip", clip_summary(&clip));
        set(&mut out, "check", verdict_of(&verdict));
        if to {
            let model = asked.model.as_deref().map(str::trim).ok_or_else(|| {
                "`to` writes the recipe into the clip list beside a model: give `model`".to_string()
            })?;
            let source = beside(model, &asked.path)?;
            // The recipe says the scheme the file was read with, found or given: it rebuilds
            // the same clip whoever reads it.
            let mut options = asked.options.clone();
            options.scheme = options.scheme.or_else(|| rt::Scheme::parse(&report.scheme));
            let recipe = Recipe {
                name: clip.name.clone(),
                source: Some(source),
                clip: None,
                animation: asked.animation.clone(),
                unit_m: asked.unit_m,
                fps: asked.fps,
                get_up: gamecraft_project::skin::Moments::default(),
                fall: None,
                left_hand: Vec::new(),
                options,
            };
            let written = self.write_recipe(model, recipe)?;
            set(&mut out, "list", written);
        }
        Ok(out)
    }

    /// `anim.list {path}`.
    pub(crate) fn anim_list(&mut self, p: &Fields) -> Result<Value, String> {
        let asked = Asked::of(p)?;
        let bytes = self.read_inside(&asked.path)?;
        let mut said = Said::new().set("path", json!(asked.path));
        match asked.kind {
            Kind::Motion | Kind::Model if is_bvh(&bytes) => {
                let motion = gamecraft_project::bvh::parse(&bytes)
                    .map_err(|why| format!("`path` `{}`: {why}", shorten(&asked.path)))?;
                let fps = (motion.frame_time > 0.0).then(|| 1.0 / motion.frame_time);
                said = said
                    .set("kind", "motion".into())
                    .set("format", "bvh".into())
                    .set("frames", json!(motion.frames))
                    .set("fps", json!(fps))
                    .set(
                        "duration_s",
                        json!(motion.frame_time * motion.frames.saturating_sub(1) as f64),
                    )
                    .set(
                        "joints",
                        json!(
                            motion
                                .joints
                                .iter()
                                .map(|j| j.name.clone())
                                .collect::<Vec<_>>()
                        ),
                    )
                    .set(
                        "unit",
                        "none: a BVH file says no unit; `unit_m` is 0.01 for the centimetre \
                         conversions of the CMU database"
                            .into(),
                    );
            }
            Kind::Motion | Kind::Model => {
                gamecraft_project::model::open(&bytes)
                    .map_err(|why| format!("`path` `{}`: {why}", shorten(&asked.path)))?;
                said = said
                    .set("kind", "model".into())
                    .set("animations", json!(gltf_animations(&bytes, &asked.path)?));
                if let Ok(list) = self.read_inside(&format!("{}{}", asked.path, rt::LIST_SUFFIX)) {
                    let recipes = rt::read_list(&list).map_err(|why| {
                        format!(
                            "the clip list beside it is not read: {why}; fix it, or remove it \
                             and `anim.import {{to: true}}` writes a new one"
                        )
                    })?;
                    said = said.set(
                        "clip_list",
                        json!(recipes.iter().map(recipe_summary).collect::<Vec<_>>()),
                    );
                }
            }
            Kind::List => {
                let recipes = rt::read_list(&bytes)
                    .map_err(|why| format!("`path` `{}`: {why}", shorten(&asked.path)))?;
                said = said.set("kind", "clip list".into()).set(
                    "clips",
                    json!(recipes.iter().map(recipe_summary).collect::<Vec<_>>()),
                );
            }
            Kind::ClipFile => {
                let clip = clip_file(&bytes, &asked.path)?;
                said = said
                    .set("kind", "clip file".into())
                    .set("clip", clip_summary(&clip))
                    .set(
                        "tracks",
                        json!(
                            clip.tracks
                                .iter()
                                .map(|t| track_summary(t, false))
                                .collect::<Vec<_>>()
                        ),
                    );
            }
        }
        Ok(said.into_value())
    }

    /// `anim.get {path, model?, name?, animation?, unit_m?, fps?, scheme?, map?, facing_deg?, \
    /// loop?, speed_mps?, scale?, contact_*?, full?}`.
    pub(crate) fn anim_get(&mut self, p: &Fields) -> Result<Value, String> {
        let asked = Asked::of(p)?;
        let full = p.bool("full").map_err(strip_owner)?.unwrap_or(false);
        let (target, skeleton) = self.skeleton_of(&asked)?;
        let Read {
            clip,
            report,
            height_m: _,
        } = self.clip_of(&asked, &target)?;
        let mut out = match &report {
            Some(report) => report_of(report),
            None => Said::new().set("name", json!(clip.name)).into_value(),
        };
        set(&mut out, "skeleton", skeleton);
        set(&mut out, "clip", clip_summary(&clip));
        set(
            &mut out,
            "tracks",
            json!(
                clip.tracks
                    .iter()
                    .map(|t| track_summary(t, full))
                    .collect::<Vec<_>>()
            ),
        );
        if full {
            set(&mut out, "times", json!(clip.times));
            // The clip as a clip file, to be saved as `<name>.clip.json` and named by a
            // recipe's `clip`.
            set(&mut out, "file", clip.to_json());
        }
        Ok(out)
    }

    /// `anim.check {path, model?, name?, animation?, unit_m?, fps?, scheme?, map?, \
    /// facing_deg?, loop?, speed_mps?, scale?, contact_*?}`.
    pub(crate) fn anim_check(&mut self, p: &Fields) -> Result<Value, String> {
        let asked = Asked::of(p)?;
        let (target, _skeleton) = self.skeleton_of(&asked)?;
        let Read {
            clip,
            report,
            height_m,
        } = self.clip_of(&asked, &target)?;
        let verdict = rt::check(&clip, &target, height_m)?;
        let mut out = verdict_of(&verdict);
        set(&mut out, "clip", clip_summary(&clip));
        if let Some(report) = report {
            set(&mut out, "report", report_of(&report));
        }
        Ok(out)
    }

    /// The skeleton the parameters name: the model's ([`Target::of_model`]), else the model a
    /// clip list is named after (it lies beside the list), else the canonical one; and what
    /// says so in the answer.
    fn skeleton_of(&self, asked: &Asked) -> Result<(Target, Value), String> {
        let beside = asked
            .path
            .strip_suffix(rt::LIST_SUFFIX)
            .filter(|_| asked.kind == Kind::List);
        let given = asked
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .or(beside);
        let Some(model) = given else {
            let canonical = (Target::canonical(), "canonical".into());
            return Ok(canonical);
        };
        let lower = model.to_ascii_lowercase();
        if !(lower.ends_with(".glb") || lower.ends_with(".gltf")) {
            return Err(format!(
                "`model` `{}` is not a model: give a .glb or .gltf file",
                shorten(model)
            ));
        }
        let model_files = self.read_model_files(model)?;
        let resource = |rel: &str| {
            model_files
                .files
                .iter()
                .find(|(path, _)| path == rel)
                .map(|(_, bytes)| bytes.clone())
        };
        let target = Target::of_model(&model_files.bytes, &resource, model_files.map.as_deref())
            .map_err(|why| format!("`model` `{}`: {why}", shorten(model)))?;
        Ok((target, json!({"model": model})))
    }

    /// The clip the parameters name: of a motion file (built onto the skeleton, with its
    /// report), of a clip list (`name` picks the recipe; with its report) or of a clip file
    /// (no report: it is played as it is).
    fn clip_of(&self, asked: &Asked, target: &Target) -> Result<Read, String> {
        let height_m = asked.options.contact_height_m;
        if asked.kind.is_motion() {
            let mut read = |file: &str| self.read_inside(file);
            let (clip, report) = rt::build(&asked.recipe(), target, &mut read)
                .map_err(|why| format!("clip `{}` is not built: {why}", asked.clip_name()))?;
            return Ok(Read {
                clip,
                report: Some(report),
                height_m,
            });
        }
        if !asked.shaping.is_empty() {
            return Err(format!(
                "`path` names a {}: {} come from what is written there, not from parameters; \
                 `anim.import {{to: true}}` writes a clip list as you ask",
                asked.kind.said(),
                asked
                    .shaping
                    .iter()
                    .map(|k| format!("`{k}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if asked.kind == Kind::ClipFile {
            let bytes = self.read_inside(&asked.path)?;
            let clip = clip_file(&bytes, &asked.path)?;
            return Ok(Read {
                clip,
                report: None,
                height_m,
            });
        }
        let bytes = self.read_inside(&asked.path)?;
        let recipes = rt::read_list(&bytes)
            .map_err(|why| format!("`path` `{}`: {why}", shorten(&asked.path)))?;
        let names: Vec<String> = recipes.iter().map(|r| r.name.clone()).collect();
        let wanted = asked
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let index = match wanted {
            None => 0,
            Some(name) => recipes
                .iter()
                .position(|r| r.name.eq_ignore_ascii_case(name))
                .or_else(|| {
                    let lower = name.to_lowercase();
                    recipes.iter().position(|r| r.name.to_lowercase() == lower)
                })
                .ok_or_else(|| {
                    let near = gamecraft_world::statemachine::nearest(
                        name,
                        &names.iter().map(String::as_str).collect::<Vec<_>>(),
                    );
                    match near {
                        Some(near) => format!(
                            "`name` `{}` is not a clip of the list; the nearest is `{near}`; \
                             its clips are {}",
                            shorten(name),
                            list_names(&names)
                        ),
                        None => format!(
                            "`name` `{}` is not a clip of the list; its clips are {}",
                            shorten(name),
                            list_names(&names)
                        ),
                    }
                })?,
        };
        let recipe = recipes
            .get(index)
            .ok_or_else(|| format!("`path` `{}` lists no clip", shorten(&asked.path)))?;
        // The files a recipe names lie beside the model, `..` included while it stays inside
        // the read root.
        let folder = gamecraft_project::model::folder_of(&asked.path).to_string();
        let mut read = |rel: &str| -> Result<Vec<u8>, String> {
            let joined = plain_join(&folder, rel).ok_or_else(|| {
                format!("the list names `{rel}`, which lies outside the read root")
            })?;
            self.read_inside(&joined)
        };
        let (clip, report) = rt::build(recipe, target, &mut read)
            .map_err(|why| format!("clip `{}` is not built: {why}", recipe.name))?;
        Ok(Read {
            clip,
            report: Some(report),
            height_m: recipe.options.contact_height_m,
        })
    }

    /// A file inside the read root, read whole (at most a model's size), following a link as
    /// the game reads it.
    pub(crate) fn read_inside(&self, given: &str) -> Result<Vec<u8>, String> {
        use crate::files::MAX_ASSET_BYTES;
        let shown = shorten(given.trim());
        let file = self.file_inside(given)?;
        let size = std::fs::metadata(&file)
            .map_err(|e| format!("`{shown}` cannot be read: {e}"))?
            .len();
        if size > MAX_ASSET_BYTES {
            return Err(format!(
                "`{shown}` is {size} bytes, more than the {MAX_ASSET_BYTES} an animation file \
                 may have"
            ));
        }
        std::fs::read(&file).map_err(|e| format!("`{shown}` cannot be read: {e}"))
    }

    /// Where `given` lies for reading: inside the read root.
    fn file_inside(&self, given: &str) -> Result<PathBuf, String> {
        if given.trim().is_empty() {
            return Err("`path` is empty; give a file inside the read root".to_string());
        }
        let extension = Path::new(given)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        crate::files::resolve_linked(&self.access, given.trim(), &extension)
    }

    /// Puts `recipe` in the clip list beside `model` (a new list, or the one there with a
    /// clip of the same name replaced) and writes it.
    fn write_recipe(&mut self, model: &str, recipe: Recipe) -> Result<Value, String> {
        let list = format!("{model}{}", rt::LIST_SUFFIX);
        let mut recipes = match self.read_inside(&list) {
            Ok(bytes) => rt::read_list(&bytes).map_err(|why| {
                format!(
                    "the clip list beside the model is not read (`{list}`): {why}; fix it, or \
                     remove it and import again"
                )
            })?,
            Err(_) => Vec::new(),
        };
        match recipes.iter_mut().find(|r| r.name == recipe.name) {
            Some(old) => *old = recipe.clone(),
            None => recipes.push(recipe.clone()),
        }
        let text = serde_json::to_string_pretty(&rt::write_list(&recipes))
            .map_err(|e| format!("the clip list could not be written as JSON: {e}"))?;
        let target =
            crate::files::resolve(&self.access, &list, crate::files::Direction::Write, "json")?;
        crate::files::write_whole(&target, text.as_bytes())?;
        // A list written into the pack of the open project is handed to the renderer from now
        // on, with the file it names.
        self.listed_beside(&target, model, &recipe);
        Ok(Said::new()
            .set("path", json!(list))
            .set(
                "clips",
                json!(recipes.iter().map(|r| r.name.clone()).collect::<Vec<_>>()),
            )
            .into_value())
    }

    /// After a clip list was written beside a model of the open project's pack (`list_file`,
    /// on disk): the list and the motion or clip file its recipe names are files of the
    /// model's asset from now on, handed over at the next picture. A list written anywhere
    /// else changes nothing here.
    fn listed_beside(&mut self, list_file: &Path, _model: &str, recipe: &Recipe) {
        let Some(open) = self.project.as_ref() else {
            return;
        };
        let assets = open.dir.join(gamecraft_project::ASSETS_DIR);
        let (Ok(assets), Ok(list_file)) = (
            std::fs::canonicalize(&assets),
            std::fs::canonicalize(list_file),
        ) else {
            return;
        };
        let Ok(inside) = list_file.strip_prefix(assets) else {
            return;
        };
        let Some(model_asset) = inside
            .to_str()
            .and_then(|list| list.strip_suffix(rt::LIST_SUFFIX))
        else {
            return;
        };
        let mut files = vec![format!(
            "{}/{}",
            gamecraft_project::ASSETS_DIR,
            inside.display()
        )];
        if let Some(named) = recipe.source.as_deref().or(recipe.clip.as_deref())
            && let Ok(plain) = gamecraft_project::model::resolve_uri(
                gamecraft_project::model::folder_of(model_asset),
                named,
            )
        {
            files.push(format!("{}/{}", gamecraft_project::ASSETS_DIR, plain));
        }
        let Some(entry) = self.assets.get_mut(model_asset) else {
            return;
        };
        for file in files {
            if !entry.asset.files.contains(&file) {
                entry.asset.files.push(file);
            }
        }
        self.provided.remove(model_asset);
        self.looks.forget();
    }
}
