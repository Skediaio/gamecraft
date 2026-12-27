//! Layer files (`worlds/<world>/layers/<layer>.json`): a list of entities with string ids, one
//! per line, and markers that remove an entity of an earlier pack.
//!
//! The file says its format version in `gamecraft_layer` ([`LAYER_FILE_FORMAT`],
//! `docs/design/formats.md`): a file without the key is version 1, an older one is brought up
//! by the format's steps on read, and a newer one is refused whole, naming both versions and
//! the engine, before any entity line is looked at.

use crate::ProjectError;
use crate::cells::Cell;
use crate::paths::{MAX_ENTITY_KEY_CHARS, is_entity_key};
use gamecraft_world::format::{Format, Read};
use gamecraft_world::{Component, Entity, EntityFile, EntityId, Scale, World};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::{BTreeMap, btree_map};

// How many entity lines the value reader (`Layer::from_values`) read on this thread: the typed
// reader (`Layer::parse`) is to leave it at 0 for a well-formed file (AGENTS.md rule 18: the
// work is counted, not the time). Per thread, since tests run side by side.
#[cfg(test)]
thread_local! {
    pub(crate) static VALUE_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The version of the layer file format (`gamecraft_layer`).
pub const LAYER_FORMAT: u32 = 1;

/// The layer file format: its version key, the version this engine writes ([`LAYER_FORMAT`])
/// and the steps from older versions. Every file ever written is version 1, so there are no
/// steps; a file without the key is version 1 too (`docs/design/formats.md`).
pub const LAYER_FILE_FORMAT: Format = Format {
    kind: "a layer file",
    key: "gamecraft_layer",
    current: LAYER_FORMAT,
    steps: &[],
};

fn default_scale() -> Scale {
    Scale::ONE
}

/// Whether an angle of a layer file is 0, and so not written.
fn is_zero(deg: &f64) -> bool {
    *deg == 0.0
}

/// An angle as the document holds it: a tilt of 0 (or `-0.0`, which is 0) is the 0 the file
/// leaves out.
fn upright(deg: f64) -> f64 {
    if deg == 0.0 { 0.0 } else { deg }
}

/// An entity as a layer file holds it: like an entity of the `.gamecraft` format, with a
/// string id unique within its pack and its parent by string id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayerEntity {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub position: [f64; 3],
    #[serde(default)]
    pub rotation_y_deg: f64,
    /// The entity's pitch, degrees; absent when it is 0, as in a world file.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pitch_deg: f64,
    /// The entity's roll, degrees; absent when it is 0, as in a world file.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub roll_deg: f64,
    #[serde(default = "default_scale")]
    pub scale: Scale,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Component>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<Component>>,
    /// The component types the instance does not have though its prefab does, as in a world
    /// file; written only when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_components: Option<Vec<String>>,
}

impl LayerEntity {
    /// The file form of `e` in `world` under `key`, its parent named by `parent`: an instance
    /// of a prefab keeps its prefab and its overrides instead of its components.
    pub(crate) fn of(world: &World, e: &Entity, key: &str, parent: Option<String>) -> LayerEntity {
        let (components, overrides, removed) =
            match e.prefab.as_deref().and_then(|p| world.prefab(p)) {
                Some(prefab) => {
                    let overrides = prefab.overrides_of(&e.components);
                    let removed = prefab.removed_of(&e.components);
                    (
                        None,
                        (!overrides.is_empty()).then_some(overrides),
                        (!removed.is_empty()).then_some(removed),
                    )
                }
                None => (Some(e.components.clone()), None, None),
            };
        LayerEntity {
            id: key.to_string(),
            name: e.name.clone(),
            position: e.position,
            rotation_y_deg: e.rotation_y_deg,
            pitch_deg: e.pitch_deg,
            roll_deg: e.roll_deg,
            scale: e.scale,
            prefab: e.prefab.clone(),
            parent,
            components,
            overrides,
            removed_components: removed,
        }
    }

    /// The entity in the `.gamecraft` layout, typed, under the runtime id `id` and in `layer`
    /// (`None`: the world's default layer). Nothing of it is changed: a tilt of `-0.0` is
    /// the 0 the file leaves out, as it always was.
    pub(crate) fn into_file(self, id: u64, parent: Option<u64>, layer: Option<&str>) -> EntityFile {
        EntityFile {
            id: EntityId(id),
            name: self.name,
            position: self.position,
            rotation_y_deg: self.rotation_y_deg,
            pitch_deg: upright(self.pitch_deg),
            roll_deg: upright(self.roll_deg),
            scale: self.scale,
            prefab: self.prefab,
            parent: parent.map(EntityId),
            layer: layer.map(str::to_string),
            components: self.components,
            overrides: self.overrides,
            removed_components: self.removed_components,
            children: None,
            child_edits: None,
        }
    }

    /// The entity as the JSON the world was assembled through before [`Self::into_file`]: the
    /// same document, value by value. The tests read a world both ways and compare them.
    #[cfg(test)]
    pub(crate) fn to_world_json(&self, id: u64, parent: Option<u64>, layer: Option<&str>) -> Value {
        let mut v = json!({
            "id": id,
            "name": self.name,
            "position": self.position,
            "rotation_y_deg": self.rotation_y_deg,
            "scale": self.scale,
            "layer": layer,
        });
        if let Some(map) = v.as_object_mut() {
            if self.pitch_deg != 0.0 {
                map.insert("pitch_deg".into(), json!(self.pitch_deg));
            }
            if self.roll_deg != 0.0 {
                map.insert("roll_deg".into(), json!(self.roll_deg));
            }
            if let Some(p) = &self.prefab {
                map.insert("prefab".into(), json!(p));
            }
            if let Some(p) = parent {
                map.insert("parent".into(), json!(p));
            }
            if let Some(c) = &self.components {
                map.insert("components".into(), json!(c));
            }
            if let Some(o) = &self.overrides {
                map.insert("overrides".into(), json!(o));
            }
            if let Some(r) = &self.removed_components {
                map.insert("removed_components".into(), json!(r));
            }
        }
        v
    }
}

/// One line of a layer file. The entity is boxed: [`LayerEntity`] is a wide struct (its
/// components, its overrides and the types it lacks beside a name, a pose and a scale) next
/// to a removal that is one string.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Entry {
    /// An entity, new or replacing the entity of an earlier pack with the same id.
    Entity(Box<LayerEntity>),
    /// `{"id": "...", "removed": true}`: removes the entity of an earlier pack with this id.
    Removed(String),
}

impl Entry {
    /// The string id.
    pub(crate) fn key(&self) -> &str {
        match self {
            Entry::Entity(e) => &e.id,
            Entry::Removed(k) => k,
        }
    }

    /// The line, compact JSON.
    fn to_line(&self) -> Result<String, ProjectError> {
        let text = match self {
            Entry::Entity(e) => serde_json::to_string(e),
            Entry::Removed(k) => serde_json::to_string(&json!({"id": k, "removed": true})),
        };
        text.map_err(|e| ProjectError::new(format!("cannot write JSON: {e}")))
    }
}

/// A layer file.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layer {
    /// `"replace": true`: the layer of the same name of earlier packs is dropped first.
    pub replace: bool,
    /// The lines, in file order.
    pub entries: Vec<Entry>,
}

/// A layer file as the typed reader finds its lines: each entity's own JSON text, checked
/// for syntax and left unparsed. The lines live as long as the text they are cut from, which
/// must be the text the deserializer reads.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound = "'de: 'a")]
struct LayerLines<'a> {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_layer: Option<Value>,
    #[serde(default)]
    replace: bool,
    #[serde(default, deserialize_with = "borrowed_lines")]
    entities: Vec<&'a RawValue>,
}

/// The lines of a layer file as slices of its text (the derive cannot borrow inside a
/// `Vec` by itself).
fn borrowed_lines<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<&'de RawValue>, D::Error> {
    Vec::<&'de RawValue>::deserialize(deserializer)
}

/// Reads only the format version of a layer file, ignoring everything else, so a file of
/// another version is refused as such rather than as a list of unknown fields.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_layer: Option<Value>,
}

/// A layer file as the value reader holds it: every entity a JSON value.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValueLayerFile {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_layer: Option<Value>,
    #[serde(default)]
    replace: bool,
    #[serde(default)]
    entities: Vec<Value>,
}

impl Layer {
    /// Reads and checks a layer file (`file` names it in errors). Each entity is read from
    /// its own JSON text straight into a [`LayerEntity`], once: no JSON value is made of a
    /// line that is a plain entity with an id a file may have. Any other file goes through
    /// [`Layer::from_values`] whole: one that is not valid JSON, one with a line that is not
    /// such an entity (a removal, an unknown field, a duplicate key, a wrong type, a number no
    /// parser reads, a nesting too deep), so each refusal keeps the sentence it always had.
    /// The first pass only skips the lines to find them; it takes what no parser does.
    ///
    /// The format version comes first ([`LAYER_FILE_FORMAT`]), so a file of another
    /// version is refused as such, never as an unknown field; a file without the key is
    /// version 1. A file the typed reader reads is checked on its key; one it cannot read
    /// is refused by its version first when that is what is wrong with it
    /// ([`Layer::refused`]).
    pub(crate) fn parse(text: &str, file: &str) -> Result<Layer, ProjectError> {
        let Ok(lines) = serde_json::from_str::<LayerLines<'_>>(text) else {
            return Layer::from_values(text, file);
        };
        if let Read::Older(from) = read_version(lines.gamecraft_layer.as_ref(), file)? {
            return Layer::brought_up(text, file, from);
        }
        let mut entries = Vec::with_capacity(lines.entities.len());
        for line in lines.entities.iter() {
            let Ok(entry) = read_line(line.get()) else {
                return Layer::from_values(text, file);
            };
            entries.push(entry);
        }
        Ok(Layer {
            replace: lines.replace,
            entries,
        })
    }

    /// Reads a layer file as a JSON value per entity, then checks it: the same file, the
    /// same layer and the same refusals as [`Layer::parse`], slower. The reader of every file
    /// the typed one does not vouch for, and the one the typed reader is tested against.
    pub(crate) fn from_values(text: &str, file: &str) -> Result<Layer, ProjectError> {
        let raw: ValueLayerFile = match serde_json::from_str(text) {
            Ok(raw) => raw,
            Err(e) => return Layer::refused(text, file, e),
        };
        if let Read::Older(from) = read_version(raw.gamecraft_layer.as_ref(), file)? {
            return Layer::brought_up(text, file, from);
        }
        Layer::from_raw(raw, file)
    }

    /// Why a layer file the value reader cannot type is refused: its format version, when
    /// that is what is wrong with it. A newer file is refused with the framework's sentence,
    /// whatever else is the matter with it, and a value that is not a version likewise; an
    /// older one is brought up ([`Layer::brought_up`]). Else the reader's own sentence, as it
    /// always was. The typed reader ([`Layer::parse`]) reads a well-formed file in one pass;
    /// only a file that is refused anyway costs this second look.
    fn refused(text: &str, file: &str, error: serde_json::Error) -> Result<Layer, ProjectError> {
        if let Ok(probe) = serde_json::from_str::<VersionProbe>(text)
            && let Read::Older(from) = read_version(probe.gamecraft_layer.as_ref(), file)?
        {
            return Layer::brought_up(text, file, from);
        }
        Err(ProjectError::in_file(
            file,
            format!(
                "not a valid layer file: {error}; a layer file is {{\"gamecraft_layer\": 1, \
                 \"entities\": [...]}}"
            ),
        ))
    }

    /// The layer of a layer file as the value reader holds it: each entity read from its own
    /// value.
    fn from_raw(raw: ValueLayerFile, file: &str) -> Result<Layer, ProjectError> {
        let mut entries = Vec::with_capacity(raw.entities.len());
        for (i, value) in raw.entities.into_iter().enumerate() {
            entries.push(entry(value, i, file)?);
        }
        Ok(Layer {
            replace: raw.replace,
            entries,
        })
    }

    /// A layer file of an older format version, brought up on read: the whole file as a
    /// value, the format's steps ([`LAYER_FILE_FORMAT`]), then read as the value reader reads
    /// it. No version older than the one this engine writes exists, so no file takes this path
    /// today; it is here so that a step, the day one is written, runs for both readers.
    fn brought_up(text: &str, file: &str, from: u32) -> Result<Layer, ProjectError> {
        let not_valid = |why: String| {
            ProjectError::in_file(
                file,
                format!(
                    "not a valid layer file: {why}; a layer file is {{\"gamecraft_layer\": 1, \
                     \"entities\": [...]}}"
                ),
            )
        };
        let value: Value = serde_json::from_str(text).map_err(|e| not_valid(e.to_string()))?;
        let Value::Object(mut map) = value else {
            return Err(not_valid(format!("a layer file is an object, not {value}")));
        };
        LAYER_FILE_FORMAT
            .migrate(&mut map, from)
            .map_err(|e| ProjectError::in_file(file, e))?;
        let raw: ValueLayerFile =
            serde_json::from_value(Value::Object(map)).map_err(|e| not_valid(e.to_string()))?;
        Layer::from_raw(raw, file)
    }

    /// The file's text: one entity per line, so a diff shows exactly what changed.
    pub(crate) fn to_text(&self) -> Result<String, ProjectError> {
        let mut out = format!("{{\n  \"gamecraft_layer\": {LAYER_FORMAT},\n");
        if self.replace {
            out.push_str("  \"replace\": true,\n");
        }
        if self.entries.is_empty() {
            out.push_str("  \"entities\": []\n}\n");
            return Ok(out);
        }
        out.push_str("  \"entities\": [\n");
        for (i, e) in self.entries.iter().enumerate() {
            out.push_str("    ");
            out.push_str(&e.to_line()?);
            if i + 1 < self.entries.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ]\n}\n");
        Ok(out)
    }
}

/// The layers of a world folder as they are on disk: each layer that is one file
/// (`layers/<layer>.json`) and the layers split into cells, each cell's file; a layer is in
/// one of the two. A parsed pack holds them ([`crate::pack`]) and so does an open project for
/// the root pack's files ([`crate::project`]); both read a layer through this, whichever kind
/// it is, so a layer split into cells is never copied into one list.
#[derive(Clone, Copy)]
pub(crate) struct LayerFiles<'a> {
    /// The layers that are one file each, by name.
    pub files: &'a BTreeMap<String, Layer>,
    /// The layers split into cells, by name, with each cell's file in cell order.
    pub cells: &'a BTreeMap<String, BTreeMap<Cell, Layer>>,
}

impl<'a> LayerFiles<'a> {
    /// The layers of `files` (one file each) and `cells` (split into cells).
    pub(crate) fn new(
        files: &'a BTreeMap<String, Layer>,
        cells: &'a BTreeMap<String, BTreeMap<Cell, Layer>>,
    ) -> LayerFiles<'a> {
        LayerFiles { files, cells }
    }

    /// The name of every layer, those of one file first.
    pub(crate) fn names(&self) -> impl Iterator<Item = &'a str> {
        self.files
            .keys()
            .chain(self.cells.keys())
            .map(String::as_str)
    }

    /// Whether the layer `name` says `replace`: its file's own, or that of any of its cells.
    /// `None` when there is no such layer.
    pub(crate) fn replaces(&self, name: &str) -> Option<bool> {
        if let Some(layer) = self.files.get(name) {
            return Some(layer.replace);
        }
        self.cells
            .get(name)
            .map(|cells| cells.values().any(|layer| layer.replace))
    }

    /// The lines of the layer `name` in file order: those of its one file, or those of its
    /// cells in cell order ([`Lines`]). `None` when there is no such layer.
    pub(crate) fn lines(&self, name: &str) -> Option<Lines<'a>> {
        if let Some(layer) = self.files.get(name) {
            return Some(Lines::File(layer.entries.iter()));
        }
        let cells = self.cells.get(name)?;
        let mut cells = cells.values();
        let first = cells.next();
        Some(Lines::Cells {
            cells,
            lines: first.map_or([].iter(), |layer| layer.entries.iter()),
        })
    }
}

/// The lines of one layer in file order, as [`LayerFiles::lines`] gives them.
pub(crate) enum Lines<'a> {
    /// The lines of the layer's one file.
    File(std::slice::Iter<'a, Entry>),
    /// The lines of the layer's cells in cell order: those still to come, and those of the
    /// cell being read.
    Cells {
        cells: btree_map::Values<'a, Cell, Layer>,
        lines: std::slice::Iter<'a, Entry>,
    },
}

impl<'a> Iterator for Lines<'a> {
    type Item = &'a Entry;

    fn next(&mut self) -> Option<&'a Entry> {
        loop {
            match self {
                Lines::File(lines) => return lines.next(),
                Lines::Cells { cells, lines } => {
                    if let Some(entry) = lines.next() {
                        return Some(entry);
                    }
                    *lines = cells.next()?.entries.iter();
                }
            }
        }
    }
}

/// The version of a layer file, read before anything else of it ([`LAYER_FILE_FORMAT`]):
/// `version` is what its `gamecraft_layer` holds, `None` when the file has no such key
/// (version 1). A file of a newer version is refused with the framework's sentence; one of
/// an older version is [`Read::Older`], for `Layer::brought_up`.
fn read_version(version: Option<&Value>, file: &str) -> Result<Read, ProjectError> {
    LAYER_FILE_FORMAT
        .check(version)
        .map_err(|e| ProjectError::in_file(file, e))
}

/// The entity of one line of a layer file: read straight into a [`LayerEntity`]. `Err` for
/// anything that is not a plain entity with an id a file may have (a removal included),
/// without saying what: the file's value reader does.
fn read_line(line: &str) -> Result<Entry, ()> {
    match serde_json::from_str::<LayerEntity>(line) {
        Ok(entity) if is_entity_key(&entity.id) => Ok(Entry::Entity(Box::new(entity))),
        _ => Err(()),
    }
}

/// The entry at `entities[i]` of `file`.
fn entry(value: Value, i: usize, file: &str) -> Result<Entry, ProjectError> {
    #[cfg(test)]
    VALUE_LINES.with(|n| n.set(n.get() + 1));
    let at = |message: String| ProjectError::in_file(file, format!("entities[{i}]: {message}"));
    let Some(map) = value.as_object() else {
        return Err(at("an entity is an object with a string `id`".into()));
    };
    let key = match map.get("id") {
        Some(Value::String(k)) => k.clone(),
        _ => {
            return Err(at(
                "an entity needs a string `id`, unique within its pack".into()
            ));
        }
    };
    if !is_entity_key(&key) {
        return Err(at(format!(
            "the id {key:?} is not allowed: 1 to {MAX_ENTITY_KEY_CHARS} ASCII letters, digits, \
             `-`, `_`, `.`, `/` and `:`, without `..`"
        )));
    }
    if let Some(removed) = map.get("removed") {
        if removed != &Value::Bool(true) || map.len() != 2 {
            return Err(at(format!(
                "entity `{key}`: a removal is exactly {{\"id\": \"{key}\", \"removed\": true}}"
            )));
        }
        return Ok(Entry::Removed(key));
    }
    let entity: LayerEntity =
        serde_json::from_value(value).map_err(|e| at(format!("entity `{key}`: {e}")))?;
    Ok(Entry::Entity(Box::new(entity)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "packs/p/worlds/w/layers/a.json";

    /// An entity of a layer file with every field, as a file may hold it.
    fn full(id: &str) -> LayerEntity {
        LayerEntity {
            id: id.into(),
            name: "Café \"3\"\n".into(),
            position: [1.5, -0.0, 2.25],
            rotation_y_deg: -0.0,
            pitch_deg: 12.5,
            roll_deg: -3.25,
            scale: Scale::per_axis(1.0, 2.0, 3.0),
            prefab: Some("tower".into()),
            parent: Some("house-1".into()),
            components: None,
            overrides: Some(vec![Component::Health(gamecraft_world::Health {
                current: 50.0,
                ..gamecraft_world::Health::default()
            })]),
            removed_components: None,
        }
    }

    /// A layer as files hold every kind of line: a removal, an instance, a plain entity with
    /// a parent and components, one with every field, one with nothing but its id; and the
    /// file says `replace`.
    fn sample() -> String {
        let plain = LayerEntity {
            id: "wall-north".into(),
            name: String::new(),
            position: [0.0; 3],
            rotation_y_deg: 90.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            prefab: None,
            parent: Some("house-1".into()),
            components: Some(vec![
                Component::Shape(gamecraft_world::Shape::default()),
                Component::Tags(gamecraft_world::Tags {
                    tags: vec!["a\nb".into(), "\"quoted\"".into()],
                }),
            ]),
            overrides: None,
            removed_components: None,
        };
        let layer = Layer {
            replace: true,
            entries: vec![
                Entry::Removed("old-tree".into()),
                Entry::Entity(Box::new(LayerEntity {
                    id: "house-1".into(),
                    name: "House".into(),
                    prefab: Some("house".into()),
                    ..full("house-1")
                })),
                Entry::Entity(Box::new(plain)),
                Entry::Entity(Box::new(full("tower-7"))),
                Entry::Entity(Box::new(LayerEntity {
                    id: "bare".into(),
                    name: String::new(),
                    position: [0.0; 3],
                    rotation_y_deg: 0.0,
                    pitch_deg: 0.0,
                    roll_deg: 0.0,
                    scale: Scale::ONE,
                    prefab: None,
                    parent: None,
                    components: None,
                    overrides: None,
                    removed_components: None,
                })),
            ],
        };
        layer.to_text().unwrap()
    }

    /// Both readers on the same text: the same layer, or the same sentence.
    fn agree(text: &str) {
        assert_eq!(
            Layer::parse(text, FILE),
            Layer::from_values(text, FILE),
            "{text:?}"
        );
    }

    #[test]
    fn a_layer_file_reads_the_same_typed_as_through_values() {
        agree(&sample());
        for text in [
            // Well formed, in other shapes than the engine writes.
            "",
            " ",
            r#"{"gamecraft_layer":1,"entities":[]}"#,
            r#"{"gamecraft_layer": 1}"#,
            "{\n\"gamecraft_layer\": 1,\n\"entities\": [\n]\n}",
            // Without its key: version 1.
            r#"{"entities": []}"#,
            r#"{"entities": [{"id":"a","name":"A","position":[1e2,0.5E-3,-0.0],"rotation_y_deg":1e2}],"gamecraft_layer":1}"#,
            r#"{"gamecraft_layer": 1, "replace": false, "entities": [
                {
                    "id": "b",
                    "name": "caf\u00e9 \ud83d\ude00 \\ \" \/",
                    "position": [0, 0, 0],
                    "rotation_y_deg": 0.0,
                    "scale": 2,
                    "components": [{"type": "shape", "kind": "box", "size": [1, 2, 3], "color": [0.5, 0.25, 1], "solid": false}]
                },
                {"id": "c", "removed": true}
            ]}"#,
            // A key twice: the last one counts, as it always did.
            r#"{"gamecraft_layer": 1, "entities": [{"id": "a", "id": "b", "name": "A", "name": "B"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "a", "removed": false, "removed": true}]}"#,
            r#"{"gamecraft_layer": 1, "gamecraft_layer": 1, "entities": []}"#,
            // Not a layer file.
            "[]",
            "null",
            "{",
            r#"{"gamecraft_layer": 2, "entities": []}"#,
            r#"{"gamecraft_layer": "1", "entities": []}"#,
            r#"{"gamecraft_layer": 1.0, "entities": []}"#,
            r#"{"gamecraft_layer": null, "entities": []}"#,
            r#"{"gamecraft_layer": 1, "replace": 1, "entities": []}"#,
            r#"{"gamecraft_layer": 1, "foo": [], "entities": []}"#,
            r#"{"gamecraft_layer": 1, "entities": null}"#,
            r#"{"gamecraft_layer": 1, "entities": {}}"#,
            r#"{"gamecraft_layer": 1, "entities": [}"#,
            r#"{"gamecraft_layer": 1, "entities": [,]}"#,
            // Lines that are not plain entities.
            r#"{"gamecraft_layer": 1, "entities": [5]}"#,
            r#"{"gamecraft_layer": 1, "entities": ["a"]}"#,
            r#"{"gamecraft_layer": 1, "entities": [[]]}"#,
            r#"{"gamecraft_layer": 1, "entities": [null]}"#,
            r#"{"gamecraft_layer": 1, "entities": [true]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"name": "A"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": 5}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": null, "name": "A"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "../x"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "y": []}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": false}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": 1}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": null}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": true, "name": "A"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": true, "removed": true}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": true, "id": "y"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "id": "x", "name": "A"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "name": "a", "name": "b"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "foo": 1, "name": 5}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "name": 5, "foo": 1}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": [1, 2]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": [1, 2, 3, 4]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": "here"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": [1, "two", 3]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "rotation_y_deg": "north"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "rotation_y_deg": 1e400}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "scale": "big"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "scale": [1, 2]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "scale": [1, 2, 3, 4]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "scale": [1, null, 3]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "prefab": 5}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "parent": 5}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": {}}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [5]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [{"type": "shape"}]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [{"type": "nope"}]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [{"kind": "box"}]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [{"type": "shape", "kind": "box", "color": [1, 2]}]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [{"type": "shape", "kind": "box", "size": [1, 2, 3], "colour": [1, 1, 1]}]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "overrides": []}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "components": [], "overrides": []}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "pitch_deg": 1}]}"#,
            // Broken text.
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "na"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x""#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": tru}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "name": "\q"}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": [01, 0, 0]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": [1., 0, 0]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "position": [-, 0, 0]}]}"#,
            r#"{"gamecraft_layer": 1, "entities": [{id: "x"}]}"#,
            "{\"gamecraft_layer\": 1, \"entities\": [{\"id\": \"x\", \"name\": \"a\0b\"}]}",
        ] {
            agree(text);
        }
        // Nested as deep as the reader goes, and one level deeper: the line alone lies two
        // levels shallower than in its file, so what the file admits the typed reader reads.
        for depth in [1, 2, 121, 122, 123, 124, 125, 126, 127, 128, 200] {
            for before in [0, 3] {
                let line = format!(
                    r#"{{"id": "x", "components": [{}]}}"#,
                    "[".repeat(depth) + &"]".repeat(depth)
                );
                let text = format!(
                    r#"{{"gamecraft_layer": 1, "entities": [{}{}]}}"#,
                    format!(r#"{{"id": "y{before}"}}, "#).repeat(before),
                    line
                );
                agree(&text);
            }
        }
    }

    #[test]
    fn every_truncation_of_a_layer_file_is_refused_alike() {
        let text = sample();
        let mut cut = text.len();
        while cut > 0 {
            cut -= 1;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            agree(&text[..cut]);
        }
    }

    #[test]
    fn every_entity_line_the_engine_writes_reads_typed() {
        for entry in Layer::parse(&sample(), FILE).unwrap().entries {
            let Entry::Entity(entity) = &entry else {
                continue;
            };
            let line = serde_json::to_string(entity.as_ref()).unwrap();
            let read = serde_json::from_str::<LayerEntity>(&line).unwrap_or_else(|e| {
                panic!(
                    "the line of `{}` does not read typed: {e}\n{line}",
                    entity.id
                )
            });
            assert_eq!(read, *entity.as_ref());
            assert_eq!(read_line(&line).as_ref(), Ok(&entry), "{line}");
        }
    }

    #[test]
    fn a_well_formed_file_makes_no_json_value_of_its_entities() {
        VALUE_LINES.with(|n| n.set(0));
        let layer = Layer::parse(&sample(), FILE).unwrap();
        // A file with a removal goes through the values whole: a removal is no entity.
        assert_eq!(VALUE_LINES.with(|n| n.get()), 5);
        assert_eq!(layer.entries.len(), 5);
        assert_eq!(
            layer.entries.first(),
            Some(&Entry::Removed("old-tree".into()))
        );
        let entities = Layer {
            replace: false,
            entries: (0..3)
                .map(|i| Entry::Entity(Box::new(full(&format!("tower-{i}")))))
                .collect(),
        }
        .to_text()
        .unwrap();
        VALUE_LINES.with(|n| n.set(0));
        let read = Layer::parse(&entities, FILE).unwrap();
        assert_eq!(VALUE_LINES.with(|n| n.get()), 0);
        assert_eq!(read.entries.len(), 3);
        // A file with one line that is no plain entity goes through the values whole, and
        // says what is wrong with it as it always did.
        let one_wrong = entities.replace("tower-1", "bad..key");
        VALUE_LINES.with(|n| n.set(0));
        let refused = Layer::parse(&one_wrong, FILE).unwrap_err();
        // The two lines before it were read as values when the refusal was made.
        assert_eq!(VALUE_LINES.with(|n| n.get()), 2);
        assert_eq!(refused, Layer::from_values(&one_wrong, FILE).unwrap_err());
        assert!(refused.to_string().contains("is not allowed"), "{refused}");
    }

    #[test]
    fn an_entity_becomes_its_document_form_with_nothing_changed() {
        let e = full("tower-7");
        let file = e.clone().into_file(9, Some(4), Some("walls"));
        assert_eq!(file.id.0, 9);
        assert_eq!(file.name, e.name);
        assert_eq!(file.position, e.position);
        assert_eq!(file.rotation_y_deg, e.rotation_y_deg);
        assert_eq!(file.pitch_deg, 12.5);
        assert_eq!(file.roll_deg, -3.25);
        assert_eq!(file.scale, e.scale);
        assert_eq!(file.prefab.as_deref(), Some("tower"));
        assert_eq!(file.parent.map(|p| p.0), Some(4));
        assert_eq!(file.layer.as_deref(), Some("walls"));
        assert_eq!(file.components, None);
        assert_eq!(file.overrides, e.overrides);
        assert_eq!((file.children, file.child_edits), (None, None));
        // A tilt of -0.0 is the 0 a file leaves out.
        let tilted = LayerEntity {
            pitch_deg: -0.0,
            roll_deg: 0.0,
            ..full("t")
        };
        let file = tilted.into_file(1, None, None);
        assert!(file.pitch_deg == 0.0 && file.pitch_deg.is_sign_positive());
        assert!(file.roll_deg == 0.0 && file.roll_deg.is_sign_positive());
        assert_eq!(file.layer, None);
    }
}
