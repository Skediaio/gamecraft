//! `world.json`: the fields of a world other than its entities and prefabs, merged field by
//! field across packs (a JSON merge patch, RFC 7386: objects merge key by key, `null` removes
//! a key, anything else replaces).

use crate::ProjectError;
use crate::paths::is_plain_name;
use gamecraft_world::format::{Format, with_unknown_key_hint};
use gamecraft_world::{EntityId, World};
use serde_json::{Map, Value};

/// The version of the `world.json` format (`gamecraft_world`).
pub const WORLD_FORMAT: u32 = 1;

/// The `world.json` format: its version key, the version this engine writes
/// ([`WORLD_FORMAT`]) and the steps from older versions. Every file ever written is version
/// 1, so there are no steps; a file without the key is version 1 too
/// (`docs/design/formats.md`).
pub(crate) const WORLD_JSON_FORMAT: Format = Format {
    kind: "a project's world.json",
    key: "gamecraft_world",
    current: WORLD_FORMAT,
    steps: &[],
};

/// The keys a `world.json` may hold, in the order they are written. Every section of the world
/// document is one of them or a file of the project's own: `keys_tests` compares the two.
pub(crate) const WORLD_KEYS: [&str; 28] = [
    "gamecraft_world",
    "name",
    "seed",
    "default_layer",
    "layers",
    "cell_size_m",
    "start",
    "terrain",
    "environment",
    "view",
    "sound",
    "network",
    "vars",
    "objectives",
    "triggers",
    "scripts",
    "timers",
    "materials",
    "surfaces",
    "sheets",
    "audio_environment",
    "audio",
    "physics",
    "deformation",
    "sides",
    "soils",
    "soil",
    "runoff",
];

/// The keys that belong to the project, not to the [`World`]: the default layer, the order
/// of the layers, the size of the cells the layers are split into (`cells.rs`) and the place
/// of the world's start view, which a save of a world in cells records so that a host reads
/// the cells round it first ([`crate::streaming::start_view`]).
pub(crate) const PROJECT_KEYS: [&str; 4] = ["default_layer", "layers", "cell_size_m", "start"];

/// The place `start` of a `world.json` names: `[x, z]`, two finite numbers.
pub(crate) fn start_of(value: &Value) -> Option<[f64; 2]> {
    match value.as_array().map(Vec::as_slice) {
        Some([x, z]) => match (x.as_f64(), z.as_f64()) {
            (Some(x), Some(z)) if x.is_finite() && z.is_finite() => Some([x, z]),
            _ => None,
        },
        _ => None,
    }
}

/// Reads and checks a `world.json` (`file` names it in errors) and returns its fields without
/// `gamecraft_world`.
pub(crate) fn parse_world(text: &str, file: &str) -> Result<Map<String, Value>, ProjectError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| ProjectError::in_file(file, format!("not valid JSON: {e}")))?;
    let Value::Object(mut map) = value else {
        return Err(ProjectError::in_file(file, "a world.json is an object"));
    };
    // The version first, so a file of another version is refused as such, never as a list of
    // unknown keys (`gamecraft_world::format`).
    WORLD_JSON_FORMAT
        .read(&mut map)
        .map_err(|e| ProjectError::in_file(file, e))?;
    map.remove("gamecraft_world");
    if let Some(key) = map.keys().find(|k| !WORLD_KEYS.contains(&k.as_str())) {
        return Err(ProjectError::in_file(
            file,
            with_unknown_key_hint(format!(
                "unknown field `{key}`; a world.json holds {}",
                WORLD_KEYS.join(", ")
            )),
        ));
    }
    match map.get("cell_size_m") {
        None | Some(Value::Null) => {}
        Some(Value::Number(n)) => {
            let size = n.as_f64().unwrap_or(f64::NAN);
            crate::cells::check_cell_size(size, "`cell_size_m`")
                .map_err(|e| ProjectError::in_file(file, e.to_string()))?;
        }
        Some(other) => {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "`cell_size_m` {other} is not a number; it is the side of a cell in metres \
                     (512 is usual), or leave it out for one file per layer"
                ),
            ));
        }
    }
    match map.get("start") {
        None | Some(Value::Null) => {}
        Some(other) if start_of(other).is_some() => {}
        Some(other) => {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "`start` {other} is not a place on the ground; it is [x, z] in metres, two \
                     finite numbers (where the world's start view stands: project.save \
                     writes it for a world saved in cells), or leave it out"
                ),
            ));
        }
    }
    match map.get("default_layer") {
        None | Some(Value::Null) => {}
        Some(Value::String(l)) if is_plain_name(l) => {}
        Some(other) => {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "`default_layer` {other} is not a layer name: 1 to 64 ASCII letters, digits, \
                     `-` and `_`"
                ),
            ));
        }
    }
    match map.get("layers") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items))
            if items.iter().all(|i| i.as_str().is_some_and(is_plain_name)) => {}
        Some(_) => {
            return Err(ProjectError::in_file(
                file,
                "`layers` is the order of the layers: a list of layer names (1 to 64 ASCII \
                 letters, digits, `-` and `_`)",
            ));
        }
    }
    // How the world is seen when it is played: its shape is checked here, so the file is
    // named. The rule (a world that forbids the third person starts in the first) is checked
    // on the world the packs give together, since one pack may set one key and another the
    // other. `null` removes what a pack below set: no view to check.
    if let Some(view) = map.get("view").filter(|v| !v.is_null()) {
        gamecraft_world::View::validate_patch(view).map_err(|e| {
            ProjectError::in_file(file, format!("`view` is not a view setting: {e}"))
        })?;
    }
    Ok(map)
}

/// Applies the merge patch `patch` to `target`.
pub(crate) fn merge(target: &mut Map<String, Value>, patch: &Map<String, Value>) {
    for (key, value) in patch {
        match value {
            Value::Null => {
                target.remove(key);
            }
            Value::Object(inner) => {
                let slot = target
                    .entry(key.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Value::Object(existing) = slot {
                    merge(existing, inner);
                } else {
                    let mut fresh = Map::new();
                    merge(&mut fresh, inner);
                    *slot = Value::Object(fresh);
                }
            }
            other => {
                target.insert(key.clone(), other.clone());
            }
        }
    }
}

/// The merge patch that turns `base` into `current` (both objects): the keys whose values
/// differ, objects compared key by key, `null` for a key `current` lacks.
pub(crate) fn diff(base: &Map<String, Value>, current: &Map<String, Value>) -> Map<String, Value> {
    let mut patch = Map::new();
    for (key, value) in current {
        match (base.get(key), value) {
            (Some(b), v) if b == v => {}
            (Some(Value::Object(b)), Value::Object(c)) => {
                patch.insert(key.clone(), Value::Object(diff(b, c)));
            }
            (_, v) => {
                patch.insert(key.clone(), v.clone());
            }
        }
    }
    for key in base.keys() {
        if !current.contains_key(key) {
            patch.insert(key.clone(), Value::Null);
        }
    }
    patch
}

/// Writes the camera's target by name when the entity has one. A project numbers its entities
/// when it layers them, so the id that `camera.set` resolved in the session points at another
/// entity, or at none, after the next open; a name is resolved when the camera is used
/// (`docs/design/camera.md`). An entity without a name keeps its id (until 2026-12-05 every
/// target did, and a world made a project lost its top-down camera: the Courier example).
fn name_the_camera_target(world: &World, view: &mut Value) {
    let Some(camera) = view.get_mut("camera").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(number) = camera.get("target").and_then(Value::as_u64) else {
        return;
    };
    let Some(entity) = world.entity(EntityId(number)) else {
        return;
    };
    if !entity.name.trim().is_empty() {
        camera.insert("target".into(), Value::String(entity.name.clone()));
    }
}

/// The fields of `world` that a `world.json` holds, as the `.gamecraft` format writes them,
/// without the terrain's edits (they have a file of their own).
pub(crate) fn world_fields(world: &World) -> Result<Map<String, Value>, ProjectError> {
    let to = |v: Result<Value, serde_json::Error>| {
        v.map_err(|e| ProjectError::new(format!("cannot write the world's fields: {e}")))
    };
    let mut map = Map::new();
    map.insert("name".into(), Value::String(world.name.clone()));
    map.insert("seed".into(), Value::from(world.seed));
    // The edits are saved to `terrain/edits.json`, not to world.json.
    let mut terrain = to(serde_json::to_value(&world.terrain))?;
    if let Value::Object(t) = &mut terrain {
        t.remove("edits");
    }
    map.insert("terrain".into(), terrain);
    map.insert(
        "environment".into(),
        to(serde_json::to_value(&world.environment))?,
    );
    // The view is written only where it is not the default, so a world that says nothing
    // about it keeps its file.
    if !world.view.is_default() {
        let mut view = to(serde_json::to_value(&world.view))?;
        name_the_camera_target(world, &mut view);
        map.insert("view".into(), view);
    }
    map.insert("vars".into(), to(serde_json::to_value(&world.vars))?);
    map.insert(
        "objectives".into(),
        to(serde_json::to_value(&world.objectives))?,
    );
    map.insert(
        "triggers".into(),
        to(serde_json::to_value(&world.triggers))?,
    );
    if !world.scripts.is_empty() {
        map.insert("scripts".into(), to(serde_json::to_value(&world.scripts))?);
    }
    map.insert("timers".into(), to(serde_json::to_value(&world.timers))?);
    // The materials are written only where the world has some, so a world without keeps its
    // file; a pack's `world.json` adds to a pack below's table, merged by name.
    if !world.materials.is_empty() {
        map.insert(
            "materials".into(),
            to(serde_json::to_value(&world.materials))?,
        );
    }
    // What a tyre finds on the world's surfaces (`docs/design/vehicle-dynamics.md`, *Grip per
    // surface*), by the name of a material, likewise: written only where the world defines
    // any, merged by name over a pack below's.
    if !world.surfaces.is_empty() {
        map.insert(
            "surfaces".into(),
            to(serde_json::to_value(&world.surfaces))?,
        );
    }
    // The sheets of the world's sprites and tile maps (`docs/design/sprites.md`) are written
    // only where the world has some, so a world without keeps its file; a pack's `world.json`
    // adds to a pack below's table, merged by name. Until 2026-12-07 a project's world.json had
    // no key for them, and a world with sprites could not become a project: `project new`
    // wrote its entities and lost their sheets.
    if !world.sheets.is_empty() {
        map.insert("sheets".into(), to(serde_json::to_value(&world.sheets))?);
    }
    // How the world hears (thresholds, the air and the walls; `docs/design/sound.md`) is
    // written only where the world says it, so a world without keeps its file. Until
    // 2026-12-05 a project's world.json had no key for it, and `sound.set` was lost when a
    // world became a project (the Hollow Bell example's caves went silent).
    if let Some(sound) = &world.sound {
        map.insert("sound".into(), to(serde_json::to_value(sound))?);
    }
    // How the world is shared (`network`: the absent rule, `docs/design/networking.md`) is
    // written only where the world says it, so a world without keeps its file.
    if let Some(network) = &world.network {
        map.insert("network".into(), to(serde_json::to_value(network))?);
    }
    // The ruts a kept run left in soft ground (`docs/design/vehicle-dynamics.md`, *Step 4*):
    // state of a world that becomes a project, written only where it has any, so a world
    // without keeps its file. A layer's list replaces the one below it, as any list does.
    if let Some(deformation) = &world.deformation {
        map.insert("deformation".into(), to(serde_json::to_value(deformation))?);
    }
    // Where a sound is heard is written only where the world says it, so a world without
    // keeps its file.
    if let Some(audio) = &world.audio_environment {
        map.insert("audio_environment".into(), to(serde_json::to_value(audio))?);
    }
    // The mixer (buses, music tracks, ducks; `docs/design/sound.md`, *Music and the mixer*)
    // likewise. A pack's `audio` replaces what a pack below wrote, as its lists replace
    // theirs: a mod that adds a bus repeats the buses it keeps.
    if let Some(mixer) = world.audio.as_ref().filter(|a| !a.is_empty()) {
        map.insert("audio".into(), to(serde_json::to_value(mixer))?);
    }
    // The collision layers are written only where the world names some, so a world without
    // keeps its file.
    if let Some(layers) = &world.physics {
        map.insert("physics".into(), to(serde_json::to_value(layers))?);
    }
    // How the sides stand to each other (`sides`, design/ai.md, *Sides*) is written only
    // where the section says something, so a world without keeps its file; a pack's
    // `world.json` adds a pair to a pack below's, merged side by side.
    if !world.sides.is_empty() {
        map.insert("sides".into(), to(serde_json::to_value(&world.sides))?);
    }
    // The soils the world defines (`docs/design/soil.md`) are written only where it defines
    // any, so a world without keeps its file; a pack's `world.json` adds to a pack below's
    // table, merged by name. The ground that was moved, the soil layer, is written only where
    // the world has any: state of a world that becomes a project. Its list of samples
    // replaces the one below it, as any list does.
    if !world.soils.is_empty() {
        map.insert("soils".into(), to(serde_json::to_value(&world.soils))?);
    }
    if let Some(soil) = world.soil.as_ref().filter(|s| !s.is_empty()) {
        map.insert("soil".into(), to(serde_json::to_value(soil))?);
    }
    // The water that runs over the terrain (`runoff`, `docs/design/run-water.md`): the layer's
    // numbers and the water standing on the ground where nobody plays, written only where the
    // world says something of it, so a world without keeps its file (a document writes none
    // for the empty layer either: `Runoff::is_default`). Until 2026-12-31 a project's
    // world.json had no key for it: a pack's file with one was refused, and what `runoff.set`
    // set and a kept run left were lost when a world became a project.
    if let Some(runoff) = world.runoff.as_ref().filter(|r| !r.is_default()) {
        map.insert("runoff".into(), to(serde_json::to_value(runoff))?);
    }
    Ok(map)
}

#[cfg(test)]
mod sheets_tests {
    use super::world_fields;
    use gamecraft_world::{Sheet, World};

    #[test]
    fn a_world_s_sheets_are_written_to_its_world_json_only_where_it_has_any() {
        let plain = World::new("T", 1);
        assert!(!world_fields(&plain).unwrap().contains_key("sheets"));
        let mut own = World::new("T", 1);
        own.sheets
            .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
        assert_eq!(
            world_fields(&own).unwrap()["sheets"],
            serde_json::json!({"town": {"image": "sprites/town.png", "grid": [4, 2]}})
        );
        // A world of a file keeps its sheets through the fields, bit for bit.
        let read = World::from_json(
            r#"{"gamecraft": 1, "name": "T", "seed": 1, "sheets": {"town": {"image": "sprites/town.png", "grid": [4, 2]}}}"#,
        )
        .unwrap();
        assert_eq!(world_fields(&read).unwrap()["sheets"], own_sheets(&own));
    }

    fn own_sheets(world: &World) -> serde_json::Value {
        world_fields(world).unwrap()["sheets"].clone()
    }
}

#[cfg(test)]
mod soil_tests {
    use super::world_fields;
    use gamecraft_world::World;

    #[test]
    fn a_world_s_soils_and_moved_ground_are_written_to_its_world_json_only_where_it_has_them() {
        let plain = World::new("T", 1);
        let fields = world_fields(&plain).unwrap();
        assert!(!fields.contains_key("soils"));
        assert!(!fields.contains_key("soil"));
        let moved = World::from_json(
            r#"{"gamecraft": 1, "name": "T", "seed": 1,
                "terrain": {"size_m": 16, "cell_m": 1, "source": {"kind": "flat"}},
                "soils": {"ballast": {"density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6}},
                "soil": {"samples": [
                    {"at": [1, 0], "cut_m": 0.5},
                    {"at": [1, 1], "cut_m": 0.5, "fill_m": 0.25, "soil": "ballast"}]}}"#,
        )
        .unwrap();
        let fields = world_fields(&moved).unwrap();
        assert_eq!(
            fields["soils"],
            serde_json::json!({"ballast": {"density_kg_m3": 1800.0, "repose_deg": 30.0, "cut_resistance_mpa": 6.0}})
        );
        assert_eq!(
            fields["soil"],
            serde_json::json!({"samples": [
                {"at": [1, 0], "cut_m": 0.5},
                {"at": [1, 1], "cut_m": 0.5, "fill_m": 0.25, "soil": "ballast"}]})
        );
    }
}

#[cfg(test)]
mod surfaces_tests {
    use super::world_fields;
    use gamecraft_world::World;

    #[test]
    fn a_world_s_kept_ruts_are_written_to_its_world_json_only_where_it_has_any() {
        let plain = World::new("T", 1);
        assert!(!world_fields(&plain).unwrap().contains_key("deformation"));
        let kept = World::from_json(
            r#"{"gamecraft": 1, "name": "T", "seed": 1, "deformation": {"cells": [
                {"cell": [0, 0], "depth_m": 0.05, "pressure_pa": 120000.0}]}}"#,
        )
        .unwrap();
        assert_eq!(
            kept.deformation.as_ref().map(|layer| layer.cells.len()),
            Some(1)
        );
        assert_eq!(
            world_fields(&kept).unwrap()["deformation"],
            serde_json::json!({"cells": [{"cell": [0, 0], "depth_m": 0.05, "pressure_pa": 120000.0}]})
        );
    }

    #[test]
    fn a_world_s_surfaces_are_written_to_its_world_json_only_where_it_defines_any() {
        let plain = World::new("T", 1);
        assert!(!world_fields(&plain).unwrap().contains_key("surfaces"));
        let own = World::from_json(
            r#"{"gamecraft": 1, "name": "T", "seed": 1, "surfaces": {"ice": {"friction": 0.2}}}"#,
        )
        .unwrap();
        assert_eq!(
            world_fields(&own).unwrap()["surfaces"],
            serde_json::json!({"ice": {"friction": 0.2}})
        );
    }
}

#[cfg(test)]
mod sides_tests {
    use super::{parse_world, world_fields};
    use gamecraft_world::{Relation, World};
    use serde_json::json;

    #[test]
    fn a_world_s_sides_are_written_to_its_world_json_only_where_it_says_any() {
        let plain = World::new("T", 1);
        assert!(!world_fields(&plain).unwrap().contains_key("sides"));
        let mut own = World::new("T", 1);
        own.sides.set("blue", "red", Relation::Friend);
        own.sides.default = Relation::Neutral;
        assert_eq!(
            world_fields(&own).unwrap()["sides"],
            json!({"default": "neutral", "pairs": {"blue": {"red": "friend"}}})
        );
        // A world.json may hold the key, and a world of the file keeps its sides, as a pack's
        // file adds a pair to a pack below's.
        let read = parse_world(
            r#"{"gamecraft_world": 1, "name": "T", "sides": {"pairs": {"red": {"blue": "enemy"}}}}"#,
            "world.json",
        )
        .unwrap();
        assert_eq!(read["sides"], json!({"pairs": {"red": {"blue": "enemy"}}}));
        let world = World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "T", "seed": 1, "sides": {}}}"#,
            read["sides"]
        ))
        .unwrap();
        assert_eq!(
            world_fields(&world).unwrap()["sides"],
            json!({"pairs": {"blue": {"red": "enemy"}}}),
            "written once, the side that sorts first first"
        );
    }
}

#[cfg(test)]
mod camera_target_tests {
    use super::world_fields;
    use gamecraft_world::World;
    use serde_json::Value;

    /// A world with a top-down camera on its first entity, which is called `name` (or nothing).
    fn world(name: &str) -> World {
        let entity = if name.is_empty() {
            String::new()
        } else {
            format!(", \"name\": \"{name}\"")
        };
        World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 2,
                "view": {{"crosshair": false, "camera": {{"mode": "top_down",
                    "projection": "orthographic", "height_m": 26.0, "target": 1}}}},
                "entities": [{{"id": 1{entity}, "position": [0.0, 0.0, 0.0],
                    "components": [{{"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0]}}]}}]}}"#
        ))
        .unwrap()
    }

    fn target(world: &World) -> Value {
        world_fields(world)
            .unwrap()
            .get("view")
            .and_then(|v| v.get("camera"))
            .and_then(|c| c.get("target"))
            .unwrap_or(&Value::Null)
            .clone()
    }

    #[test]
    fn the_camera_target_is_written_by_name_so_it_survives_layering() {
        assert_eq!(target(&world("Player")), Value::String("Player".into()));
    }

    #[test]
    fn a_camera_target_without_a_name_keeps_its_id_and_a_named_one_stays_a_name() {
        assert_eq!(target(&world("")), Value::from(1));
        let named: World = World::from_json(
            r#"{"gamecraft": 1, "name": "T", "seed": 1, "view": {"camera": {"mode": "follow",
                "target": "Courier"}}, "entities": []}"#,
        )
        .unwrap();
        assert_eq!(
            target(&named),
            Value::String("Courier".into()),
            "a name in the document is kept as it is"
        );
    }
}

#[cfg(test)]
mod keys_tests {
    use super::{PROJECT_KEYS, WORLD_KEYS};
    use gamecraft_world::Document;
    use std::collections::BTreeSet;

    /// The keys a `.gamecraft` document has at its top level, as serde names them when the
    /// document refuses a key it does not have: `deny_unknown_fields` lists every field it
    /// knows, whichever of them a file writes.
    fn document_keys() -> BTreeSet<String> {
        let said = serde_json::from_value::<Document>(serde_json::json!({"no such key": 0}))
            .expect_err("a document refuses a key it does not have")
            .to_string();
        let listed = said
            .strip_prefix("unknown field `no such key`, expected ")
            .unwrap_or_else(|| panic!("serde's sentence for an unknown key changed: {said}"));
        let listed = listed.strip_prefix("one of ").unwrap_or(listed);
        listed
            .split(", ")
            .map(|name| name.trim_matches('`').to_string())
            .collect()
    }

    #[test]
    fn every_section_of_the_document_is_kept_by_a_project() {
        // What a project keeps in files of its own or writes itself, never in a `world.json`:
        // the version key (a `world.json` has `gamecraft_world`), the prefabs
        // (`prefabs/<id>.json`), the entities (the layers, in one file or in cells), and the
        // two the layered document is given (`resolve::world_document`): `next_entity_id`,
        // from its layers, and `derived_children`, left at `false` because a layer holds every
        // child in full.
        const KEPT_BY_THE_PROJECT: [&str; 5] = [
            "gamecraft",
            "prefabs",
            "entities",
            "next_entity_id",
            "derived_children",
        ];
        let document = document_keys();
        for key in ["gamecraft", "name", "entities", "physics"] {
            assert!(
                document.contains(key),
                "the document's keys were not read aright: {document:?}"
            );
        }
        // A section of the document that no `world.json` may hold is refused in a pack's file
        // by name, and a save drops it (`world_fields` writes what `WORLD_KEYS` lists).
        let lost: Vec<&str> = document
            .iter()
            .map(String::as_str)
            .filter(|key| !WORLD_KEYS.contains(key) && !KEPT_BY_THE_PROJECT.contains(key))
            .collect();
        assert!(
            lost.is_empty(),
            "sections of the document that no world.json may hold, so a pack's file with one \
             is refused and a save drops them: {lost:?}; add each to WORLD_KEYS and to \
             `world_fields`"
        );
        // And a key a `world.json` may hold that the document does not have would be read from
        // a pack and never reach the world.
        let unknown: Vec<&str> = WORLD_KEYS
            .iter()
            .copied()
            .filter(|key| {
                !document.contains(*key) && !PROJECT_KEYS.contains(key) && *key != "gamecraft_world"
            })
            .collect();
        assert!(
            unknown.is_empty(),
            "keys of a world.json that are neither the document's, the project's own nor its \
             version: {unknown:?}"
        );
        // The list is the order the file is written in (`pretty_ordered`): no key twice.
        let once: BTreeSet<&str> = WORLD_KEYS.iter().copied().collect();
        assert_eq!(
            once.len(),
            WORLD_KEYS.len(),
            "a key listed twice in WORLD_KEYS"
        );
    }
}
