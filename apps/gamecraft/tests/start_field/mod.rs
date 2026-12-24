//! A project written on the spot for the tests of a game's start (`start_window.rs`): a town
//! of models that stand, a start menu whose Play sets a variable, and triggers that wait for
//! `start` and place units of prefabs nothing showed before. The pack brings a loading screen
//! with a background and fonts of its own.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// How much of everything a project has.
#[derive(Clone, Copy, Debug)]
pub struct Size {
    /// Models that stand in the town from the first.
    pub houses: usize,
    /// Triggers that wait for `start`.
    pub triggers: usize,
    /// Units each of them places.
    pub units: usize,
    /// Commands of one more trigger, which fills a depot of crates.
    pub depot: usize,
    /// Prefabs of units, each with a model of its own that only the start shows.
    pub kinds: usize,
    /// Trees that stand.
    pub trees: usize,
}

/// A folder that goes with the value.
pub struct Folder(pub PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn json_file(path: &Path, value: &Value) {
    write(path, &serde_json::to_string_pretty(value).unwrap());
}

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// Copies the asset `from` (under `examples/`) with its licence record to `to`.
fn asset(from: &str, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let from = examples().join(from);
    std::fs::copy(&from, to).unwrap();
    let record = |path: &Path| PathBuf::from(format!("{}.license.json", path.display()));
    std::fs::copy(record(&from), record(to)).unwrap();
}

/// Writes the project `name` of `size` into a folder of its own under the system's temporary
/// folder.
pub fn project(name: &str, size: Size) -> Folder {
    let root = std::env::temp_dir().join(format!("gamecraft-start-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("field");
    json_file(
        &dir.join("pack.json"),
        &json!({
            "gamecraft_pack": 1, "id": "field", "name": "Field", "version": "0.1.0",
            "worlds": ["town"], "license": "MIT",
            "fonts": {"body": "aileron-regular", "title": "aileron-bold"},
        }),
    );
    for font in ["aileron-regular.ttf", "aileron-bold.ttf"] {
        asset(
            &format!("skyllop/project/assets/fonts/{font}"),
            &dir.join("assets/fonts").join(font),
        );
    }
    asset(
        "skirmish/project/assets/models/crate.glb",
        &dir.join("assets/models/crate.glb"),
    );
    asset(
        "kindle-isle/assets/icons/brazier-lit.png",
        &dir.join("assets/ui/loading.png"),
    );
    asset(
        "spoilbank/assets/characters/mannequin.glb",
        &dir.join("assets/characters/sentry.glb"),
    );
    for kind in 0..size.kinds {
        asset(
            "spoilbank/assets/characters/mannequin.glb",
            &dir.join(format!("assets/characters/unit-{kind}.glb")),
        );
        json_file(
            &dir.join(format!("prefabs/unit-{kind}.json")),
            &json!({
                "gamecraft_prefab": 1, "id": format!("unit-{kind}"), "name": format!("Unit {kind}"),
                "components": [
                    {"type": "character"},
                    {"type": "health", "max": 100.0, "current": 100.0},
                    {"type": "model", "asset": format!("characters/unit-{kind}.glb")},
                ],
            }),
        );
    }
    json_file(
        &dir.join("loading/default.json"),
        &json!({
            "gamecraft_loading": 1, "id": "default",
            "background": {"color": [0.1, 0.2, 0.3], "image": "ui/loading.png"},
            "widgets": [
                {"kind": "text", "anchor": "top_left", "offset": [0.05, 0.05], "size": 0.06,
                 "bind": "loading.title"},
                {"kind": "bar", "anchor": "bottom", "offset": [0, -0.08], "size": 0.02,
                 "length": 1.2, "range": [0, 1], "bind": "loading.fraction",
                 "color": [1, 0.75, 0.2, 1]},
                {"kind": "text", "anchor": "bottom_left", "offset": [0.05, -0.12], "size": 0.03,
                 "bind": "loading.stage"},
            ],
        }),
    );
    json_file(
        &dir.join("menus/start.json"),
        &json!({
            "gamecraft_menu": 1, "id": "start", "pause": true,
            "opens": {"var": "phase", "op": "==", "value": 0},
            "screens": [{"id": "start", "title": "Field", "columns": [{"items": [
                {"kind": "button", "id": "play", "text": "Start",
                 "act": {"op": "command", "command": "var.set",
                         "params": {"name": "phase", "value": 1}}},
                {"kind": "button", "id": "quit", "text": "Quit", "act": {"op": "quit"}},
            ]}]}],
        }),
    );
    let mut triggers: Vec<Value> = (0..size.triggers)
        .map(|t| {
            let units = (0..size.units).map(|u| {
                let kind = (t * size.units + u) % size.kinds.max(1);
                json!({"command": "prefab.spawn", "params": {
                    "prefab": format!("unit-{kind}"), "name": format!("Unit {t}-{u}"),
                    "position": [t as f64 * 3.0 - 90.0, 0.0, 200.0 + u as f64 * 3.0],
                }})
            });
            json!({"id": format!("place-{t}"), "when": {"event": "start"}, "once": true,
                   "do": units.chain([json!({"command": "var.set",
                       "params": {"name": "placed", "value": t + 1}})]).collect::<Vec<_>>()})
        })
        .collect();
    if size.depot > 0 {
        triggers.push(
            json!({"id": "depot", "when": {"event": "start"}, "once": true,
            "do": (0..size.depot).map(|i| json!({"command": "entity.add", "params": {
                "name": format!("Stock {i}"), "position": [i as f64 * 1.5 - 40.0, 0.0, 230.0],
                "components": [{"type": "model", "asset": "models/crate.glb", "solid": true}],
            }})).collect::<Vec<_>>()}),
        );
    }
    json_file(
        &dir.join("worlds/town/world.json"),
        &json!({
            "gamecraft_world": 1, "name": "Town", "seed": 7, "default_layer": "town",
            "layers": ["town"],
            "terrain": {
                "size_m": 1024.0, "cell_m": 4.0, "source": {"kind": "flat", "height_m": 0.0},
                "layers": [{"name": "earth", "color": [0.34, 0.26, 0.16], "roughness": 0.9}],
            },
            "vars": {"phase": 0.0, "placed": 0.0},
            "triggers": triggers,
        }),
    );
    let side = (size.houses as f64).sqrt().ceil().max(1.0) as usize;
    let mut entities = vec![json!({
        "id": "player", "name": "Player", "position": [0.0, 0.0, 190.0], "rotation_y_deg": 0.0,
        "scale": 1.0, "components": [{"type": "character"}],
    })];
    // Somebody with a skinned model stands there from the first: the renderer compiles its
    // pipelines for such models with the first of them, half a minute on a software adapter,
    // which is not what the start of a game costs.
    entities.push(json!({
        "id": "sentry", "name": "Sentry", "position": [10.0, 0.0, 190.0], "rotation_y_deg": 0.0,
        "scale": 1.0, "components": [
            {"type": "character"}, {"type": "model", "asset": "characters/sentry.glb"},
        ],
    }));
    entities.extend((0..size.houses).map(|i| {
        json!({
            "id": format!("house-{i}"), "name": format!("House {i}"),
            "position": [(i % side) as f64 * 4.0 - 400.0, 0.0, (i / side) as f64 * 4.0 - 400.0],
            "rotation_y_deg": 0.0, "scale": 1.0,
            "components": [{"type": "model", "asset": "models/crate.glb", "solid": true}],
        })
    }));
    entities.extend((0..size.trees).map(|i| {
        json!({
            "id": format!("tree-{i}"), "name": format!("Tree {i}"),
            "position": [i as f64 * 7.0 - 90.0, 0.0, 260.0], "rotation_y_deg": 0.0, "scale": 1.0,
            "components": [{"type": "plant", "species": "betula-pendula", "seed": 100 + i,
                            "growth": 0.5}],
        })
    }));
    json_file(
        &dir.join("worlds/town/layers/town.json"),
        &json!({"gamecraft_layer": 1, "entities": entities}),
    );
    Folder(root)
}

impl Folder {
    /// The project's own folder.
    pub fn dir(&self) -> PathBuf {
        self.0.join("field")
    }
}
