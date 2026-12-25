//! The packs of a project as one pack ([`Project::bundle`]), read again as a page reads it
//! ([`Bundled::read`]): what comes back is what the project gives.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{pack, packs};
use gamecraft_project::{Bundled, PackCatalogs, Project};
use serde_json::{Value, json};

const LINES: &str = r#"{"gamecraft_map_vector": 1, "extent_m": [[0, 0], [100, 100]], "features": [
    {"kind": "area", "outer": [[15, 15], [55, 15], [55, 65]], "fill": [0.2, 0.45, 0.35, 1]},
    {"kind": "line", "points": [[5, 45], [50, 70]], "color": [0.45, 0.25, 0.1, 1],
     "width_px": 1, "dash_m": 4}]}"#;
const OTHER_LINES: &str = r#"{"extent_m": [[0, 0], [50, 50]], "features": []}"#;

fn sheet(name: &str) -> Value {
    json!({"name": name, "vector": "maps/lines.json", "max_zoom_px_per_m": 6,
        "grid": {"origin_m": [0, 0], "square_m": 10, "figures": 4}})
}

fn round(id: &str, speed: f64) -> Value {
    json!({"id": id, "name": id, "calibre": "standard", "muzzle_velocity_mps": speed,
        "mass_kg": 0.004, "ballistic_coefficient": 200.0, "cartridge_mass_kg": 0.012,
        "meta": {"note": "as  written", "z": 1, "a": 2}})
}

fn graph(id: &str, clip: &str) -> String {
    json!({"gamecraft_graph": 1, "id": id, "name": id, "start": "idle",
        "states": [{"id": "idle", "clip": clip}], "transitions": []})
    .to_string()
}

fn loading(tip: &str) -> String {
    json!({"gamecraft_loading": 1, "id": "default", "tips": [tip]}).to_string()
}

/// A game with one of every catalog, and a mod that adds to each, replaces and removes.
fn project() -> Project {
    let game = json!({"gamecraft_pack": 1, "id": "game", "worlds": ["w"],
        "maps": [sheet("plan"), sheet("paper")],
        "settings": {"optic_sensitivity": 0.25, "vsync": false}});
    let ammo = json!({"ammo": [round("ball", 800.0), round("tracer", 810.0)],
        "loadouts": {"mixed": {"pattern": [{"ammo": "ball", "n": 4},
            {"ammo": "tracer", "n": 1}]}}});
    let markings = json!({"markings": [{"id": "bus", "color": [0.9, 0.3, 0.1]},
        {"id": "centre", "color": [0.1, 0.3, 0.9]}]});
    let effects = json!({"presets": [
        {"id": "campfire", "preset": "smoke", "per_s": 30, "size_m": [0.4, 1.6]},
        {"id": "embers", "preset": "campfire", "per_s": 8, "direction": [1, 2, 3]},
        {"id": "gone", "preset": "dust"}]});
    let mod_effects = json!({"presets": [
        {"id": "gone", "removed": true},
        {"id": "smoke", "preset": "smoke", "color": [[0.1, 0.2, 0.3, 1]]},
        {"id": "campfire", "preset": "campfire", "duration_s": 4},
        {"id": "burst", "preset": "sparks", "count": 9, "lit": false}]});
    let ours = json!({"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}],
        "maps": [sheet("paper")], "worlds": [], "settings": {"optic_sensitivity": 0.6}});
    let packs = packs(vec![
        (
            "game",
            pack(
                "game",
                &[
                    ("pack.json", &game.to_string()),
                    ("worlds/w/world.json", r#"{"gamecraft_world":1}"#),
                    ("maps/lines.json", LINES),
                    ("ammo.json", &ammo.to_string()),
                    ("markings.json", &markings.to_string()),
                    ("effects.json", &effects.to_string()),
                    ("graphs/limp.json", &graph("limp", "limp")),
                    ("graphs/hop.json", &graph("hop", "hop")),
                    ("loading/default.json", &loading("One")),
                    (
                        "ui/inventory.json",
                        r#"{"gamecraft_inventory": 1, "panes": {}}"#,
                    ),
                ],
            ),
        ),
        (
            "mod",
            pack(
                "mod",
                &[
                    ("pack.json", &ours.to_string()),
                    ("maps/lines.json", OTHER_LINES),
                    (
                        "ammo.json",
                        &json!({"ammo": [round("tracer", 900.0)]}).to_string(),
                    ),
                    ("effects.json", &mod_effects.to_string()),
                    ("graphs/hop.json", r#"{"id": "hop", "removed": true}"#),
                    ("loading/default.json", &loading("Two")),
                    ("loading/broken.json", "{"),
                ],
            ),
        ),
    ]);
    Project::load("mod", &packs, None).unwrap().0
}

/// The catalogs without what an export changes: which pack gave a thing.
fn plain(catalogs: &PackCatalogs) -> Value {
    json!({
        "ammo": serde_json::to_value(&catalogs.ammo).unwrap(),
        "markings": catalogs.markings,
        "graphs": catalogs.graphs.iter().map(|g| g.machine.to_text()).collect::<Vec<_>>(),
        "inventory": catalogs.inventory.is_some(),
        "layers": catalogs.maps.values().map(|m| json!(m.vector_layer())).collect::<Vec<_>>(),
        "maps": catalogs.maps.keys().collect::<Vec<_>>(),
        "settings": catalogs.settings.iter()
            .map(|(setting, value)| json!([setting.name(), value.to_json()]))
            .collect::<Vec<_>>(),
    })
}

fn read(project: &Project) -> Bundled {
    let bundle = project.bundle("export", "One").unwrap();
    let mut files = bundle.files;
    files.insert("pack.json".into(), bundle.manifest.to_text().unwrap());
    Bundled::read("out", files).unwrap()
}

#[test]
fn the_packs_as_one_give_what_the_project_gives() {
    let project = project();
    let read = read(&project);
    let ours = project.catalogs();
    assert_eq!(plain(&read.catalogs), plain(&ours));
    // The two sheets keep their own layers, though both packs name the file alike.
    assert_ne!(
        ours.maps["plan"].vector_layer(),
        ours.maps["paper"].vector_layer()
    );
    let emitters = |presets: &[gamecraft_world::EffectPreset]| -> Vec<Value> {
        let of = |p: &gamecraft_world::EffectPreset| json!([p.id, p.emitter]);
        presets.iter().map(of).collect()
    };
    assert_eq!(emitters(&read.presets), emitters(project.effect_presets()));
    let ids: Vec<&str> = read.presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["burst", "campfire", "embers", "smoke"]);
    assert!(read.loading.problems.is_empty());
    let screens = project.loading_catalog();
    assert_eq!(read.loading.chosen(None), screens.chosen(None));
}

#[test]
fn a_bundle_is_the_same_bytes_twice() {
    let (a, b) = (project(), project());
    let of = |p: &Project| {
        let bundle = p.bundle("export", "One").unwrap();
        (bundle.manifest.to_text().unwrap(), bundle.files)
    };
    assert_eq!(of(&a), of(&b));
}

#[test]
fn a_project_without_catalogs_gives_an_empty_bundle() {
    let sources = packs(vec![(
        "game",
        pack(
            "game",
            &[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "game", "worlds": ["w"]}"#,
                ),
                ("worlds/w/world.json", r#"{"gamecraft_world":1}"#),
            ],
        ),
    )]);
    let (project, _) = Project::load("game", &sources, None).unwrap();
    assert!(project.bundle("export", "One").unwrap().is_empty());
}

#[test]
fn the_last_pack_s_word_on_a_setting_of_the_player_s_is_the_game_s_default() {
    let project = project();
    let expected = json!([["optic_sensitivity", 0.6], ["vsync", false]]);
    assert_eq!(plain(&project.catalogs())["settings"], expected);
    let bundle = project.bundle("export", "One").unwrap();
    assert_eq!(
        json!(bundle.manifest.settings),
        json!({"optic_sensitivity": 0.6, "vsync": false})
    );
    assert_eq!(plain(&read(&project).catalogs)["settings"], expected);
    // Nothing but a setting is something the bundle has to carry.
    let only = r#"{"gamecraft_pack": 1, "id": "g", "worlds": ["w"], "settings": {"vsync": false}}"#;
    let packs = packs(vec![(
        "g",
        pack(
            "g",
            &[
                ("pack.json", only),
                ("worlds/w/world.json", r#"{"gamecraft_world":1}"#),
            ],
        ),
    )]);
    let project = Project::load("g", &packs, None).unwrap().0;
    assert!(!project.bundle("export", "One").unwrap().is_empty());
}
