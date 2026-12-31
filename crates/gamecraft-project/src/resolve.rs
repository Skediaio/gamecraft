//! Layering packs into one world: prefabs and entities by id, `world.json` field by field.

use crate::ProjectError;
use crate::fields::{PROJECT_KEYS, merge};
use crate::layer::{Entry, LayerEntity, LayerFiles};
use crate::pack::{Pack, PrefabEntry};
use crate::paths::layer_path;
use gamecraft_world::{EntityFile, EntityId, Prefab, TerrainEdit, World, WorldError};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// An entity of the resolved world, with where it came from.
#[derive(Clone, Debug)]
pub(crate) struct Slot {
    pub key: String,
    pub pack: String,
    pub layer: String,
    pub file: String,
    /// The entity as its file holds it, until [`build_world`] moves it into the world.
    pub entity: Option<LayerEntity>,
}

/// What a list of packs resolves to for one world.
#[derive(Clone, Debug, Default)]
pub(crate) struct Resolved {
    /// Whether any of the packs has a folder for the world.
    pub has_world: bool,
    /// The merged `world.json` fields (with the project's own keys).
    pub fields: Map<String, Value>,
    /// Which pack set each top-level field last.
    pub field_packs: BTreeMap<String, String>,
    /// The prefabs by id, with the pack each came from.
    pub prefabs: BTreeMap<String, (Prefab, String)>,
    /// The entities, in the order they were first defined.
    pub slots: Vec<Slot>,
    /// Where each entity is among `slots`, by its string id: the index the layering kept
    /// as it went, with the places of the entities that were taken away closed. Built once
    /// here and read by whatever follows: the world's parent ids, the root pack's files.
    pub ids: BTreeMap<String, usize>,
    /// Removals of ids no earlier pack defines.
    pub warnings: Vec<String>,
    /// The terrain edits of the last pack with a `terrain/edits.json`, and that file.
    pub edits: Option<(Vec<TerrainEdit>, String)>,
}

impl Resolved {
    /// The default layer the merged fields name, else `main`.
    pub(crate) fn default_layer(&self) -> String {
        self.fields
            .get("default_layer")
            .and_then(Value::as_str)
            .unwrap_or("main")
            .to_string()
    }

    /// The cell size the merged fields give, when the layers are split into cells.
    pub(crate) fn cell_size(&self) -> Option<f64> {
        self.fields.get("cell_size_m").and_then(Value::as_f64)
    }

    /// The order of the layers the merged fields give.
    pub(crate) fn layer_order(&self) -> Vec<String> {
        self.fields
            .get("layers")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// The layer names of a world folder in load order: those `order` lists first, in its order,
/// then the others by name.
pub(crate) fn ordered<'a, N: AsRef<str> + ?Sized + 'a>(
    names: impl Iterator<Item = &'a N>,
    order: &[String],
) -> Vec<String> {
    let names: Vec<&str> = names.map(AsRef::as_ref).collect();
    let mut out: Vec<String> = order
        .iter()
        .filter(|o| names.contains(&o.as_str()))
        .cloned()
        .collect();
    let mut rest: Vec<String> = names
        .into_iter()
        .filter(|n| !order.iter().any(|o| o == *n))
        .map(str::to_string)
        .collect();
    rest.sort();
    out.extend(rest);
    out
}

/// Resolves `world` over `packs`, in load order.
pub(crate) fn resolve(packs: &[&Pack], world: &str) -> Result<Resolved, ProjectError> {
    let mut r = Resolved::default();
    for pack in packs {
        for (id, entry) in &pack.prefabs {
            match entry {
                PrefabEntry::Prefab(p) => {
                    r.prefabs
                        .insert(id.clone(), (p.clone(), pack.manifest.id.clone()));
                }
                PrefabEntry::Removed => {
                    if r.prefabs.remove(id).is_none() {
                        r.warnings.push(format!(
                            "`{}` removes the prefab `{id}`, which no earlier pack has",
                            pack.file(&crate::paths::prefab_path(id))
                        ));
                    }
                }
            }
        }
        let Some(dir) = pack.worlds.get(world) else {
            continue;
        };
        r.has_world = true;
        if let Some(edits) = &dir.edits {
            r.edits = Some((edits.clone(), pack.file(&crate::terrain::edits_path(world))));
        }
        if let Some(fields) = &dir.fields {
            merge(&mut r.fields, fields);
            for key in fields.keys() {
                r.field_packs.insert(key.clone(), pack.manifest.id.clone());
            }
        }
    }
    let order = r.layer_order();
    let mut slots: Vec<Option<Slot>> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for pack in packs {
        let Some(dir) = pack.worlds.get(world) else {
            continue;
        };
        let layers = LayerFiles::new(&dir.layers, &dir.cells);
        // The removal lines read so far in this pack, by the id each removes: an id may have
        // one line in a pack, and a removal line is one. (An entity line is known from the
        // index: the entity is still there. An entity of this pack is never taken away
        // before the pack's last layer: a removal of it would be a second line for its id,
        // refused below, and a layer that replaces takes away the layers of that name of
        // earlier packs only, a pack having one layer per name.)
        let mut removed_here: BTreeMap<&str, String> = BTreeMap::new();
        for layer_name in ordered(layers.names(), &order) {
            let Some(lines) = layers.lines(&layer_name) else {
                continue;
            };
            let file = pack.file(&layer_path(world, &layer_name));
            if layers.replaces(&layer_name) == Some(true) {
                for slot in &mut slots {
                    if slot.as_ref().is_some_and(|s| s.layer == layer_name)
                        && let Some(s) = slot.take()
                    {
                        index.remove(&s.key);
                    }
                }
            }
            for entry in lines {
                let key = entry.key();
                // Where the entity of this id is, if an earlier line defined one that is
                // still there; looked up once, for the rule below and for the line itself.
                let found = index.get(key).copied();
                // An id is unique within its pack: this pack had a line for it before when
                // its entity is still among the slots, or when that line removed it.
                let earlier = match found {
                    // Unreachable for a place the index names: a slot is there until it is
                    // taken away, and then the index forgets it.
                    Some(i) => slots
                        .get(i)
                        .and_then(|slot| slot.as_ref())
                        .filter(|s| s.pack == pack.manifest.id)
                        .map(|s| s.file.clone()),
                    None => removed_here.get(key).cloned(),
                };
                if let Some(earlier) = earlier {
                    return Err(ProjectError::new(format!(
                        "the entity id `{key}` is used twice in the pack `{}`: in `{earlier}` \
                         and in `{file}`; an id is unique within its pack",
                        pack.manifest.id
                    )));
                }
                match entry {
                    Entry::Removed(_) => {
                        match index.remove(key) {
                            Some(i) => {
                                // Unreachable for a place the index names (as above).
                                if let Some(slot) = slots.get_mut(i) {
                                    *slot = None;
                                }
                            }
                            None => r.warnings.push(format!(
                                "`{file}` removes the entity `{key}`, which no earlier pack has"
                            )),
                        }
                        removed_here.insert(key, file.clone());
                    }
                    Entry::Entity(e) => {
                        let slot = Slot {
                            key: key.to_string(),
                            pack: pack.manifest.id.clone(),
                            layer: layer_name.clone(),
                            file: file.clone(),
                            entity: Some((**e).clone()),
                        };
                        match found.and_then(|i| slots.get_mut(i)) {
                            Some(existing) => *existing = Some(slot),
                            None => {
                                index.insert(key.to_string(), slots.len());
                                slots.push(Some(slot));
                            }
                        }
                    }
                }
            }
        }
    }
    // The entities that were taken away leave no place: the slots close over them, and the
    // index follows.
    let mut place = vec![0; slots.len()];
    let mut kept = Vec::with_capacity(slots.len());
    for (at, slot) in slots.into_iter().enumerate() {
        let Some(slot) = slot else {
            continue;
        };
        if let Some(to) = place.get_mut(at) {
            *to = kept.len();
        }
        kept.push(slot);
    }
    for at in index.values_mut() {
        // Unreachable for an index entry without its slot (as above).
        if let Some(&to) = place.get(*at) {
            *at = to;
        }
    }
    r.slots = kept;
    r.ids = index;
    Ok(r)
}

/// The world `r` describes: the slots get runtime ids 1, 2, ... in their order, and their
/// entities are moved into it, typed. Every rule of the world document is checked; an error
/// names the entity's string id and file. An entity of the layer file `default_layer` is on
/// the default layer: the document shows no layer for it, as for an entity a command adds
/// without one (the project saves it to that file again).
pub(crate) fn build_world(
    r: &mut Resolved,
    world_name: &str,
    default_layer: &str,
    given: gamecraft_world::FromPacks<'_>,
) -> Result<World, ProjectError> {
    let entities = typed_entities(r, world_name, default_layer)?;
    // The world's other fields are the small JSON of the world.json files, read once. The
    // entities are put in typed: no JSON value is made per entity.
    let fields: gamecraft_world::Document =
        serde_json::from_value(Value::Object(world_document(r, world_name)?))
            .map_err(|e| not_valid(r, world_name, e.into()))?;
    World::from_document_with(gamecraft_world::Document { entities, ..fields }, given)
        .map_err(|e| not_valid(r, world_name, e))
}

/// The entities of `r` as the document holds them: runtime ids 1, 2, ... in the order of the
/// slots, each moved out of its slot, its parent by runtime id, on `layer` unless it is the
/// default layer. A parent no layer of the world defines is an error naming the file.
fn typed_entities(
    r: &mut Resolved,
    world_name: &str,
    default_layer: &str,
) -> Result<Vec<EntityFile>, ProjectError> {
    if r.slots.len() > gamecraft_world::limits::MAX_ENTITIES {
        return Err(ProjectError::new(format!(
            "the world `{world_name}` has {} entities; a world holds at most {}",
            r.slots.len(),
            gamecraft_world::limits::MAX_ENTITIES
        )));
    }
    // The slot at place `i` gets the runtime id `i + 1`; the layering's index says where a
    // string id is among the slots.
    let Resolved { slots, ids, .. } = r;
    let mut parents = Vec::with_capacity(slots.len());
    for slot in slots.iter() {
        parents.push(
            match &slot.entity.as_ref().and_then(|e| e.parent.as_ref()) {
                None => None,
                Some(p) => {
                    let Some(&at) = ids.get(p.as_str()) else {
                        return Err(ProjectError::in_file(
                            &slot.file,
                            format!(
                                "the entity `{}` names the parent `{p}`, which no layer of the world \
                                 `{world_name}` defines",
                                slot.key
                            ),
                        ));
                    };
                    Some(at as u64 + 1)
                }
            },
        );
    }
    let mut entities = Vec::with_capacity(slots.len());
    for (i, (slot, parent)) in slots.iter_mut().zip(parents).enumerate() {
        let layer = (slot.layer != default_layer).then_some(slot.layer.as_str());
        match slot.entity.take() {
            Some(entity) => entities.push(entity.into_file(i as u64 + 1, parent, layer)),
            None => {
                return Err(ProjectError::in_file(
                    &slot.file,
                    format!(
                        "the entity `{}` was already moved into a world; the files are read \
                         once per world",
                        slot.key
                    ),
                ));
            }
        }
    }
    Ok(entities)
}

/// The document of `r` without its entities: the merged `world.json` fields without the
/// project's own keys, the terrain edits of `terrain/edits.json` in the terrain, the world's
/// name, the format version and the prefabs.
fn world_document(r: &Resolved, world_name: &str) -> Result<Map<String, Value>, ProjectError> {
    let mut doc = r.fields.clone();
    for key in PROJECT_KEYS {
        doc.remove(key);
    }
    if let Some((edits, file)) = &r.edits {
        match doc.get_mut("terrain") {
            Some(Value::Object(terrain)) => {
                let list = serde_json::to_value(edits).map_err(|e| {
                    ProjectError::in_file(file, format!("cannot read the edits: {e}"))
                })?;
                terrain.insert("edits".into(), list);
            }
            _ if edits.is_empty() => {}
            _ => {
                return Err(ProjectError::in_file(
                    file,
                    format!(
                        "the world `{world_name}` has no terrain, so it has no terrain edits;                          add a terrain to its world.json or remove this file"
                    ),
                ));
            }
        }
    }
    doc.entry("name")
        .or_insert_with(|| Value::String(world_name.to_string()));
    doc.insert("gamecraft".into(), json!(gamecraft_world::FORMAT_VERSION));
    let prefabs: Vec<&Prefab> = r.prefabs.values().map(|(p, _)| p).collect();
    doc.insert("prefabs".into(), json!(prefabs));
    doc.insert("next_entity_id".into(), json!(r.slots.len() as u64 + 1));
    Ok(doc)
}

/// An error of the world document, naming the file of the entity or of the edits it is
/// about, else the world and the packs whose world.json fields made it.
fn not_valid(r: &Resolved, world_name: &str, e: WorldError) -> ProjectError {
    let packs: Vec<&str> = r.field_packs.values().map(String::as_str).collect();
    let edits_file = r
        .edits
        .as_ref()
        .filter(|_| is_edit_error(&e))
        .map(|(_, f)| f);
    match entity_of(&e).and_then(|id| r.slots.get(id.0.saturating_sub(1) as usize)) {
        Some(slot) => ProjectError::in_file(&slot.file, format!("the entity `{}`: {e}", slot.key)),
        None if edits_file.is_some() => ProjectError::in_file(
            edits_file.map_or("", String::as_str),
            format!("the world `{world_name}`: {e}"),
        ),
        None if packs.is_empty() => {
            ProjectError::new(format!("the world `{world_name}` is not valid: {e}"))
        }
        None => ProjectError::new(format!(
            "the world `{world_name}` (its world.json fields from {}) is not valid: {e}",
            packs.join(", ")
        )),
    }
}

/// Whether an error of the world document is about a terrain edit.
fn is_edit_error(e: &WorldError) -> bool {
    matches!(e, WorldError::Invalid { field, .. } if field.starts_with("terrain.edits"))
}

/// The entity an error of the world document is about.
fn entity_of(e: &WorldError) -> Option<EntityId> {
    match e {
        WorldError::Invalid { entity, .. } => *entity,
        WorldError::DuplicateEntityId { id } | WorldError::EntityIdNotBelowNext { id, .. } => {
            Some(*id)
        }
        WorldError::DuplicateComponent { entity, .. } => Some(*entity),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer::VALUE_LINES;
    use crate::pack::parse_pack;
    use crate::{PackSource, Project};
    use gamecraft_math::Rng;
    use gamecraft_world::{
        Component, EntityDraft, Prefab, PrefabChild, Shape, ShapeKind, Spawn, Terrain,
        TerrainSource,
    };
    use std::collections::BTreeMap;

    type Files = BTreeMap<String, String>;

    fn files(pairs: &[(&str, &str)]) -> Files {
        pairs
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect()
    }

    fn source(location: &str, files: &Files) -> PackSource {
        PackSource {
            location: location.to_string(),
            files: files.clone(),
            assets: BTreeMap::new(),
            binary: BTreeMap::new(),
        }
    }

    /// The packs, in load order, resolved for the world `w`.
    fn resolved(
        packs: &[(&str, &Files)],
        world: &str,
    ) -> Result<(Vec<Pack>, Resolved), ProjectError> {
        let parsed: Vec<Pack> = packs
            .iter()
            .map(|(location, files)| {
                let source = source(location, files);
                let manifest = crate::pack::manifest_of(&source)?;
                parse_pack(&source, None, manifest)
            })
            .collect::<Result<_, _>>()?;
        let refs: Vec<&Pack> = parsed.iter().collect();
        let r = resolve(&refs, world)?;
        Ok((parsed, r))
    }

    /// The world of `r` through a JSON value per entity: how `build_world` read a world
    /// before the typed assembly, kept as what the typed one is read against.
    fn world_through_values(
        r: &Resolved,
        world_name: &str,
        default_layer: &str,
    ) -> Result<World, ProjectError> {
        let ids: BTreeMap<&str, u64> = r
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| (s.key.as_str(), i as u64 + 1))
            .collect();
        let mut entities = Vec::with_capacity(r.slots.len());
        for (i, slot) in r.slots.iter().enumerate() {
            let entity = slot
                .entity
                .as_ref()
                .ok_or_else(|| ProjectError::new("the entity was moved into a world already"))?;
            let parent = match &entity.parent {
                None => None,
                Some(p) => Some(*ids.get(p.as_str()).ok_or_else(|| {
                    ProjectError::in_file(
                        &slot.file,
                        format!(
                            "the entity `{}` names the parent `{p}`, which no layer of the world \
                             `{world_name}` defines",
                            slot.key
                        ),
                    )
                })?),
            };
            let layer = (slot.layer != default_layer).then_some(slot.layer.as_str());
            entities.push(entity.to_world_json(i as u64 + 1, parent, layer));
        }
        let mut doc = world_document(r, world_name)?;
        doc.insert("entities".into(), Value::Array(entities));
        World::from_value(Value::Object(doc)).map_err(|e| not_valid(r, world_name, e))
    }

    /// The same resolved files read both ways: the same world (and the same document text,
    /// `-0.0` and all), or the same refusal.
    fn agree(packs: &[(&str, &Files)], world: &str) -> Option<World> {
        let (mut first, second) = match (resolved(packs, world), resolved(packs, world)) {
            (Ok(f), Ok(s)) => (f, s),
            (Err(f), Err(s)) => {
                assert_eq!(f.to_string(), s.to_string(), "refused alike");
                eprintln!("the files are refused before a world is built: {f}");
                return None;
            }
            (f, s) => {
                panic!("one reading resolved the files and the other refused it: {f:?} / {s:?}")
            }
        };
        let default_layer = first.1.default_layer();
        let typed = build_world(&mut first.1, world, &default_layer, Default::default());
        let legacy = world_through_values(&second.1, world, &default_layer);
        match (typed, legacy) {
            (Ok(t), Ok(l)) => {
                assert_eq!(t, l);
                assert_eq!(
                    t.to_json_unchecked().unwrap(),
                    l.to_json_unchecked().unwrap()
                );
                Some(t)
            }
            (Err(t), Err(l)) => {
                assert_eq!(t.to_string(), l.to_string(), "refused alike");
                eprintln!("the world is refused: {t}");
                None
            }
            (t, l) => panic!("one reading took the world and the other refused it: {t:?} / {l:?}"),
        }
    }

    /// The files of a game with a dependency: every kind of component, prefab instances with
    /// overrides, parents, layers, a layer split into cells, terrain edits, a removal and a
    /// replaced layer.
    fn a_game() -> Vec<(String, Files)> {
        let components = [
            r#"{"type": "shape", "kind": "box", "size": [2, 1, 1], "color": [0.6, 0.4, 0.2], "solid": true, "visible": false}"#,
            r#"{"type": "plant", "species": "quercus-robur", "seed": 3, "growth": 0.8}"#,
            r#"{"type": "character", "height_m": 1.7, "walk_speed_mps": 1.4}"#,
            r#"{"type": "zone", "shape": "circle", "radius_m": 4, "height_m": 3}"#,
            r#"{"type": "interactable", "reach_m": 2, "prompt": "Open the gate"}"#,
            r#"{"type": "light", "color": [1.0, 0.6, 0.2], "intensity_cd": 400, "range_m": 20, "on": false}"#,
            r#"{"type": "tags", "tags": ["beacon", "team:red"]}"#,
            r#"{"type": "launcher", "muzzle_velocity_mps": 790, "mass_kg": 0.0109, "ballistic_coefficient": 200, "dispersion_mrad": 0.3, "rate_s": 1.2, "magazine": 5, "reload_s": 3}"#,
            r#"{"type": "health", "max": 100, "current": 100, "armor": 5}"#,
            r#"{"type": "behaviour", "mode": "patrol", "route": [[0, -20], [15, -20]], "path": "nav", "team": "red", "reaction_s": 0.8}"#,
            r#"{"type": "model", "asset": "models/crate.glb", "scale": 1, "solid": true, "collider": "box", "visible": false, "lod_distances_m": [40, 150], "draw_distance_m": 800, "emissive": {"color": [1.0, 0.5, 0.25], "strength": 4}}"#,
            r#"{"type": "road", "points": [[0, 0], [20, 0], [35, 12]], "width_m": 7, "widths_m": [], "color": [0.05, 0.05, 0.055], "lift_m": 0.03, "tier": 0, "ends": "round", "material": {"base": "roads/asphalt.png", "normal": "roads/asphalt_n.jpg", "repeat_m": [4, 7], "tint": [0.9, 0.9, 0.8]}, "wear": {"strength": 0.3, "scale_m": 2}}"#,
            r#"{"type": "water", "level_m": 0.25, "outline": [[-5, -5], [5, -5], [5, 5], [-5, 5]]}"#,
            r#"{"type": "camera", "fov_y_deg": 55, "pitch_deg": -12, "exposure": -0.5}"#,
            r#"{"type": "cable", "from_entity": 3, "from": [0, 7, 0], "to_entity": 5, "to": [0, 7, 0], "sag_m": 1.5, "radius_m": 0.02, "color": [0.05, 0.05, 0.05]}"#,
            r#"{"type": "decal", "image": "decals/poster.png", "size_m": [0.6, 0.9], "offset": [0, 1.6, 0.51], "normal": [0, 0, 1], "rotation_deg": 90, "tint": [0.5, 0.25, 1], "opacity": 0.8, "blend": "cutout"}"#,
        ];
        let one_each: Vec<String> = components
            .iter()
            .enumerate()
            .map(|(i, c)| {
                // A shape may be tilted and stretched; what else stands as it is.
                let (tilt, scale) = if i == 0 {
                    (r#", "pitch_deg": -0.0, "roll_deg": 2.5"#, "[1, 2, 3]")
                } else {
                    ("", "1")
                };
                format!(
                    r#"{{"id": "thing-{i}", "name": "Thing {i}", "position": [{}.5, 0, -3.25], "rotation_y_deg": {}, "scale": {scale}{tilt}, "components": [{c}]}}"#,
                    i,
                    i as f64 * 1.5 + 0.1
                )
            })
            .collect();
        let dependency = files(&[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "d", "name": "D", "worlds": ["w"]}"#,
            ),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "name": "W", "seed": 5, "default_layer": "main", "layers": ["gone", "terrain", "main", "extra"], "terrain": {"cell_m": 4.0, "size_m": 256.0, "source": {"kind": "flat", "height_m": 2.0}}, "environment": {"time_of_day_h": 10.0}, "vars": {"score": 3, "won": false}}"#,
            ),
            (
                "worlds/w/terrain/edits.json",
                r#"{"gamecraft_terrain_edits": 1, "edits": [{"op": "lower", "center": [3.0, 4.0], "radius_m": 5.0, "strength_m": 1.0}]}"#,
            ),
            (
                "worlds/w/layers/terrain.json",
                &format!(
                    "{{\"gamecraft_layer\": 1, \"entities\": [\n{}\n]}}",
                    one_each.join(",\n")
                ),
            ),
            (
                "worlds/w/layers/gone.json",
                r#"{"gamecraft_layer": 1, "entities": [{"id": "old", "name": "Old", "position": [1, 0, 0]}]}"#,
            ),
        ]);
        let root = files(&[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"], "depends": [{"id": "d"}]}"#,
            ),
            (
                "prefabs/house.json",
                r#"{"id": "house", "name": "House", "components": [{"type": "tags", "tags": ["building"]}], "children": [{"name": "Wall north", "offset": [0, 0, -5], "components": [{"type": "shape", "kind": "box", "size": [12, 6, 0.3]}]}, {"name": "Door", "offset": [0, 0, 5], "prefab": null, "components": []}]}"#,
            ),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "layers": ["gone", "terrain", "main", "extra"], "environment": {"time_of_day_h": 18.5, "wind_speed_mps": 4.0}, "view": {"start": "first_person", "crosshair": false}}"#,
            ),
            (
                "worlds/w/layers/main.json",
                &format!(
                    concat!(
                        r#"{{"gamecraft_layer": 1, "entities": ["#,
                        r#"{{"id": "house-1", "name": "Home", "position": [0, 0, 0], "rotation_y_deg": 90.0, "prefab": "house"}},"#,
                        r#"{{"id": "house-2", "name": "Home 2", "position": [20, 0, 0], "scale": 2, "pitch_deg": 5, "roll_deg": -0.0, "prefab": "house", "overrides": [{c0}, {c1}]}},"#,
                        r#"{{"id": "fence", "name": "Fence", "position": [2, 0, 2], "rotation_y_deg": 1e2, "parent": "house-1", "components": [{c2}, {c3}, {c4}]}},"#,
                        r#"{{"id": "thing-3", "name": "Replaced", "position": [0, 1, 0], "components": [{c5}]}},{removed}"#,
                        r#"]}}"#
                    ),
                    c0 = components[7],
                    c1 = components[8],
                    c2 = components[0],
                    c3 = components[5],
                    c4 = components[6],
                    c5 = components[14],
                    removed = r#"{"id": "thing-4", "removed": true}"#,
                ),
            ),
            (
                "worlds/w/layers/gone.json",
                r#"{"gamecraft_layer": 1, "replace": true, "entities": []}"#,
            ),
            (
                "worlds/w/layers/extra/0_0.json",
                r#"{"gamecraft_layer": 1, "entities": [{"id": "rock", "name": "Rock", "position": [100.5, 0, -3], "rotation_y_deg": 45, "components": [{"type": "shape", "kind": "sphere"}]}]}"#,
            ),
            (
                "worlds/w/layers/extra/1_0.json",
                r#"{"gamecraft_layer": 1, "replace": true, "entities": [{"id": "sign", "name": "Sign", "position": [600, 0, 0], "scale": 0.5}]}"#,
            ),
        ]);
        vec![
            ("packs/d".to_string(), dependency),
            ("packs/p".to_string(), root),
        ]
    }

    fn packs(game: &[(String, Files)]) -> Vec<(&str, &Files)> {
        game.iter().map(|(l, f)| (l.as_str(), f)).collect()
    }

    #[test]
    fn a_project_is_the_same_world_typed_and_through_values() {
        let game = a_game();
        let world = agree(&packs(&game), "w").expect("the game reads");
        assert!(
            world.entity_count() >= 20,
            "{} entities",
            world.entity_count()
        );
        assert!(world.terrain.as_ref().is_some_and(|t| !t.edits.is_empty()));
        assert_eq!(world.environment.time_of_day_h, 18.5);
        assert!(world.vars.contains_key("score"));

        // Hostile projects: the same refusal both ways, whoever it names.
        let with = |path: &str, text: &str| {
            let mut g = a_game();
            for files in g.iter_mut().map(|(_, files)| files) {
                if files.contains_key(path) {
                    files.insert(path.to_string(), text.to_string());
                }
            }
            g
        };
        let remove = |path: &str| {
            let mut g = a_game();
            for (_, files) in &mut g {
                files.remove(path);
            }
            g
        };
        let root_layer = "worlds/w/layers/main.json";
        let layer = |lines: &str| format!(r#"{{"gamecraft_layer": 1, "entities": [{lines}]}}"#);
        for bad in [
            with(root_layer, &layer(r#"{"id": "x", "parent": "nobody"}"#)),
            with(root_layer, &layer(r#"{"id": "x", "scale": -1}"#)),
            with(root_layer, &layer(r#"{"id": "x", "prefab": "ghost"}"#)),
            with(root_layer, &layer(r#"{"id": "thing-3", "scale": 0}"#)),
            with(
                root_layer,
                &layer(r#"{"id": "x", "prefab": "house", "components": []}"#),
            ),
            with(root_layer, &layer(r#"{"id": "x", "overrides": []}"#)),
            with(
                root_layer,
                &layer(r#"{"id": "x", "position": [1e400, 0, 0]}"#),
            ),
            with(root_layer, &layer(r#"{"id": "x", "na"#)),
            with(root_layer, &layer(r#"{"id": "rock", "name": "Twice"}"#)),
            with(
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "seed": "x"}"#,
            ),
            with(
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "terrain": 5}"#,
            ),
            with(
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "environment": {"time_of_day_h": 99.0}}"#,
            ),
            remove("worlds/w/world.json"),
            remove("prefabs/house.json"),
        ] {
            assert!(agree(&packs(&bad), "w").is_none(), "refused alike");
        }
        // Files a world can do without.
        assert!(agree(&packs(&remove("worlds/w/terrain/edits.json")), "w").is_some());
        assert!(agree(&packs(&remove("worlds/w/layers/extra/1_0.json")), "w").is_some());
        // Without the terrain, the edits of the dependency are refused alike.
        let mut no_terrain = a_game();
        no_terrain[0].1.insert(
            "worlds/w/world.json".to_string(),
            r#"{"gamecraft_world": 1, "name": "W", "seed": 5, "default_layer": "main", "environment": {"time_of_day_h": 10.0}, "vars": {}}"#.to_string(),
        );
        no_terrain[1].1.remove("worlds/w/world.json");
        assert!(agree(&packs(&no_terrain), "w").is_none());
    }

    /// The refusal of `packs` for `world`, as text.
    fn refusal(packs: &[(&str, &Files)], world: &str) -> String {
        match resolved(packs, world) {
            Err(e) => e.to_string(),
            Ok((_, r)) => panic!("the files resolved: {} entities", r.slots.len()),
        }
    }

    const MANIFEST: (&str, &str) = (
        "pack.json",
        r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"]}"#,
    );
    const DEPENDENCY: (&str, &str) = (
        "pack.json",
        r#"{"gamecraft_pack": 1, "id": "d", "name": "D", "worlds": ["w"]}"#,
    );
    const LINE: &str = r#"{"gamecraft_layer": 1, "entities": [{"id": "x"}]}"#;
    const REMOVAL: &str = r#"{"gamecraft_layer": 1, "entities": [{"id": "x", "removed": true}]}"#;

    /// An id has one line in a pack, whatever the line is: a second entity line, a removal
    /// of an entity the pack defined, two removals, a removal and an entity. The refusal names
    /// the file of the first line and that of the second.
    #[test]
    fn an_id_has_one_line_in_a_pack_whatever_the_line() {
        let twice = |first: &str, second: &str| {
            format!(
                "the entity id `x` is used twice in the pack `p`: in `packs/p/worlds/w/{first}` \
                 and in `packs/p/worlds/w/{second}`; an id is unique within its pack"
            )
        };
        assert_eq!(
            refusal(
                &[(
                    "packs/p",
                    &files(&[
                        MANIFEST,
                        ("worlds/w/layers/a.json", LINE),
                        ("worlds/w/layers/b.json", REMOVAL)
                    ])
                )],
                "w"
            ),
            twice("layers/a.json", "layers/b.json")
        );
        assert_eq!(
            refusal(
                &[(
                    "packs/p",
                    &files(&[
                        MANIFEST,
                        ("worlds/w/layers/c/0_0.json", REMOVAL),
                        ("worlds/w/layers/c/1_0.json", REMOVAL),
                    ]),
                )],
                "w"
            ),
            twice("layers/c.json", "layers/c.json"),
            "a layer split into cells is one layer, named by its layer file"
        );
        assert_eq!(
            refusal(
                &[(
                    "packs/p",
                    &files(&[
                        MANIFEST,
                        ("worlds/w/layers/a.json", REMOVAL),
                        ("worlds/w/layers/b.json", LINE)
                    ])
                )],
                "w"
            ),
            twice("layers/a.json", "layers/b.json")
        );
        // The same through a dependency: its entity may be replaced, or removed, not both.
        let dependency = files(&[DEPENDENCY, ("worlds/w/layers/main.json", LINE)]);
        let root = |extra: (&str, &str)| {
            files(&[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"], "depends": [{"id": "d"}]}"#,
                ),
                ("worlds/w/layers/a.json", REMOVAL),
                extra,
            ])
        };
        assert_eq!(
            refusal(
                &[
                    ("packs/d", &dependency),
                    ("packs/p", &root(("worlds/w/layers/b.json", LINE)))
                ],
                "w"
            ),
            twice("layers/a.json", "layers/b.json")
        );
        // Alone, each is fine: the dependency's entity replaced, or removed with one added.
        let root = |a: &str| {
            files(&[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"], "depends": [{"id": "d"}]}"#,
                ),
                ("worlds/w/layers/a.json", a),
                (
                    "worlds/w/layers/b.json",
                    r#"{"gamecraft_layer": 1, "entities": [{"id": "y"}]}"#,
                ),
            ])
        };
        let (replaced, removed) = (
            resolved(&[("packs/d", &dependency), ("packs/p", &root(LINE))], "w")
                .unwrap()
                .1,
            resolved(
                &[("packs/d", &dependency), ("packs/p", &root(REMOVAL))],
                "w",
            )
            .unwrap()
            .1,
        );
        assert_eq!(replaced.slots.len(), 2, "x from the root pack, then y");
        assert_eq!(replaced.slots[0].pack, "p");
        assert_eq!(replaced.ids.len(), 2);
        assert_eq!(removed.slots.len(), 1, "x is gone, y stays");
        assert_eq!(removed.ids.keys().collect::<Vec<_>>(), Vec::from(["y"]));
        assert_eq!(removed.ids["y"], 0, "the place closed over x");
    }

    /// A town as the probe project was made: `lots` instances of a prefab with five children
    /// and `blocks` boxes with components, on flat ground, in all the world's layers.
    fn town(lots: usize, blocks: usize) -> World {
        let mut world = World::new("Probe", 3);
        world.terrain = Some(Terrain {
            size_m: 8192.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 10.0 },
            ..Default::default()
        });
        world
            .put_prefab(Prefab {
                id: "house".into(),
                name: "House".into(),
                components: Vec::new(),
                children: (0..5)
                    .map(|i| PrefabChild {
                        name: format!("Wall {i}"),
                        offset: [8.0 * (i as f64 - 2.0), 0.0, 0.0],
                        rotation_y_deg: 0.0,
                        prefab: None,
                        components: vec![Component::Shape(Shape {
                            visible: true,
                            kind: ShapeKind::Box,
                            size: [6.0, 4.0 + i as f64, 6.0],
                            color: [0.7 + i as f32 * 0.01, 0.6, 0.5],
                            solid: true,
                            ..Shape::default()
                        })],
                    })
                    .collect(),
            })
            .unwrap();
        let mut rng = Rng::new(7);
        let half = 4000.0;
        for i in 0..lots {
            world
                .spawn_prefab(
                    "house",
                    Spawn {
                        name: Some(format!("House {i}")),
                        position: [rng.range(-half, half), 10.0, rng.range(-half, half)],
                        rotation_y_deg: rng.range(0.0, 360.0),
                        ..Spawn::default()
                    },
                )
                .unwrap();
        }
        for i in 0..blocks {
            let size = rng.range(4.0, 24.0);
            world
                .add_entity(EntityDraft {
                    name: format!("Block {i}"),
                    position: [rng.range(-half, half), 10.0, rng.range(-half, half)],
                    rotation_y_deg: rng.range(0.0, 360.0),
                    pitch_deg: -0.0,
                    components: vec![Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [size, size / 2.0, size],
                        color: [0.5, 0.5, 0.55],
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world
    }

    /// The project of `world`, split into cells of 256 m, as the files a host reads.
    fn project_files(world: &World) -> Files {
        let (mut project, saving) =
            Project::create_cells("probe", "Probe", "main", world, Some(256.0)).unwrap();
        let files = saving.plan.writes.clone();
        project.finish_save(saving);
        files
    }

    /// The generated town, read both ways: equal worlds and equal documents; and through the
    /// project, no entity line became a JSON value.
    fn generated_agrees(lots: usize, blocks: usize) {
        let files = project_files(&town(lots, blocks));
        let lines = VALUE_LINES.with(|n| n.get());
        let sources = BTreeMap::from([("probe".to_string(), source("packs/probe", &files))]);
        let (_, loaded) = Project::load("probe", &sources, None).unwrap();
        assert_eq!(
            VALUE_LINES.with(|n| n.get()),
            lines,
            "no entity line became a JSON value"
        );
        let typed = agree(&[("packs/probe", &files)], "main").unwrap();
        assert_eq!(typed, loaded);
    }

    #[test]
    fn a_generated_project_is_the_same_world_typed_and_through_values() {
        generated_agrees(1_500, 300);
    }

    /// The town of about 300 000 entities the open's timings were measured on. The numbers
    /// mean something in a release build:
    ///
    /// ```sh
    /// cargo test --release -p gamecraft-project --lib generated_town -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "a town of 300 000 entities: minutes in a debug build"]
    fn the_town_of_three_hundred_thousand_entities_reads_alike() {
        let clock = std::time::Instant::now();
        let files = project_files(&town(50_000, 300));
        eprintln!("generated in {:.1} s", clock.elapsed().as_secs_f64());
        let bytes: usize = files.values().map(String::len).sum();
        let clock = std::time::Instant::now();
        generated_agrees(50_000, 300);
        eprintln!(
            "read both ways in {:.1} s ({} files, {:.1} MB of JSON)",
            clock.elapsed().as_secs_f64(),
            files.len(),
            bytes as f64 / 1e6
        );
    }
}
