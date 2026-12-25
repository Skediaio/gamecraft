//! An exported game is the whole game (`docs/releasing.md`): a project with one of everything a
//! pack can give, in two packs, is exported with its assets, the export is opened, and what an
//! agent can ask of the two is compared, before the start and while it plays. A difference is a
//! thing a player of the export misses.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{PNG_1X1, TempDir, execute, host_in, host_with_pictures, models, ok};
use gamecraft_automation::Host;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

const RECORD: &str = r#"{"license": "CC-BY-4.0", "author": "Ada", "title": "Made for a test",
    "source_url": "https://example.org/made"}"#;

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn write_json(path: &Path, value: &Value) {
    write(path, serde_json::to_string_pretty(value).unwrap());
}

/// An asset of a pack with its licence record.
fn asset(pack: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    write(&pack.join("assets").join(path), bytes);
    write(
        &pack.join("assets").join(format!("{path}.license.json")),
        RECORD,
    );
}

/// A model with a socket for what is mounted on it.
fn model(pack: &Path, name: &str) {
    asset(pack, &format!("models/{name}.glb"), socketed());
}

fn socketed() -> Vec<u8> {
    models::named_nodes_glb(&[
        ("body", [0.0, 0.0, 0.0]),
        ("socket_handguard", [0.0, 0.5, 0.25]),
    ])
}

/// [`socketed`] with a lens whose reticle is the image `image` of the pack.
fn sight(image: &str) -> Vec<u8> {
    let glb = socketed();
    let word = |at: usize| u32::from_le_bytes(glb[at..at + 4].try_into().unwrap()) as usize;
    let end = 20 + word(12);
    let mut document: Value = serde_json::from_slice(&glb[20..end]).unwrap();
    document["nodes"][0]["extras"] = json!({"gamecraft": {"reticle": {
        "magnification": 2.7, "field_of_view_deg": 13, "reticle_image": image,
        "eyepiece_diameter_m": 0.03, "eye_relief_m": 0.07}}});
    let mut text = document.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = glb[..8].to_vec();
    out.extend(((20 + text.len() + glb.len() - end) as u32).to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(&glb[16..20]);
    out.extend(text);
    out.extend(&glb[end..]);
    out
}

fn shows(name: &str) -> Value {
    json!({"type": "model", "asset": format!("models/{name}.glb")})
}

/// The project `whole` over the pack `base` in `dir`, with one of everything. The models are
/// named by who names them: `placed` by an entity, `prefab` by a prefab nothing places before
/// the game does, `trigger` and `script` by a command of a trigger and of a script.
fn project(dir: &TempDir) {
    let mut h = host_in(dir);
    ok(&mut h, "file.new", json!({"name": "Whole", "seed": 3}));
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Placed", "position": [0, 0, 0], "components": [shows("placed")]}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Walker", "at": [0, 6], "components": [{"type": "character"}]}),
    );
    ok(
        &mut h,
        "prefab.add",
        json!({"id": "hut", "name": "Hut", "components": [
            shows("prefab"),
            {"type": "item", "mass_kg": 1, "volume_l": 1, "icon": "ui/icon.png"},
        ]}),
    );
    ok(
        &mut h,
        "trigger.add",
        json!({"id": "begin", "when": {"event": "start"}, "do": [
            {"command": "prefab.spawn", "params": {"prefab": "hut", "name": "Hut 1", "at": [8, 0]}},
            {"command": "entity.add", "params": {"name": "By trigger", "at": [12, 0],
                "components": [shows("trigger")]}},
        ]}),
    );
    ok(
        &mut h,
        "script.add",
        json!({"id": "late", "when": {"event": "start"}, "source":
            "emit(\"entity.add\", #{name: \"By script\", at: [16, 0], \
             components: [#{type: \"model\", asset: \"models/script.glb\"}]});"}),
    );
    ok(
        &mut h,
        "project.new",
        json!({"path": "whole", "id": "whole", "name": "Whole", "world": "main"}),
    );
    let base = dir.join("base");
    write_json(
        &base.join("pack.json"),
        &json!({
            "gamecraft_pack": 1, "id": "base", "name": "Base",
            "sounds": {"ambience": [
                {"name": "wind", "files": ["assets/sounds/wind.wav"], "fade_s": 2},
            ]},
            "maps": [{
                "name": "paper", "image": "maps/sheet.png", "vector": "maps/lines.json",
                "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [64, 0], "b_px": [1, 0]},
                "grid": {"origin_m": [0, 0], "square_m": 10, "figures": 4},
            }],
        }),
    );
    write_json(
        &base.join("maps/lines.json"),
        &json!({"extent_m": [[0, 0], [64, 64]], "features": [
            {"kind": "line", "points": [[5, 5], [60, 60]], "color": [0.4, 0.2, 0.1, 1], "width_px": 1},
            {"kind": "point", "at": [30, 30], "image": "maps/mark.png", "size_px": 8}]}),
    );
    asset(&base, "maps/sheet.png", PNG_1X1);
    asset(&base, "maps/mark.png", PNG_1X1);
    asset(&base, "sounds/wind.wav", "RIFF-wind");
    asset(&base, "models/prefab.glb", sight("ui/reticle.png"));
    asset(&base, "ui/reticle.png", PNG_1X1);
    write_json(
        &base.join("ammo.json"),
        &json!({"ammo": [{"id": "tracer", "name": "a tracer", "calibre": "standard",
            "muzzle_velocity_mps": 800.0, "mass_kg": 0.004, "ballistic_coefficient": 200.0,
            "cartridge_mass_kg": 0.012}]}),
    );
    write_json(
        &base.join("markings.json"),
        &json!({"markings": [{"id": "bus-lane", "color": [0.9, 0.3, 0.1],
            "pattern": {"dash_m": 1.0, "gap_m": 2.0}}]}),
    );
    write_json(
        &base.join("effects.json"),
        &json!({"gamecraft_effects": 1, "presets": [
            {"id": "embers", "preset": "smoke", "per_s": 8, "gravity": 0.2}]}),
    );
    // On the key the project gives its bell: the two are a clash, in the export too.
    write_json(
        &base.join("controls.json"),
        &json!({"gamecraft_controls": 1, "actions": [
            {"name": "knock", "kind": "button", "label": "Knock", "group": "base",
             "bindings": [{"input": "KeyB"}]}]}),
    );
    write_json(
        &base.join("graphs/limp.json"),
        &json!({"gamecraft_graph": 1, "id": "limp", "name": "Limp", "summary": "A limp.",
            "start": "idle",
            "parameters": [{"name": "speed_mps", "kind": "number", "default": 0}],
            "states": [{"id": "idle", "clip": "idle"},
                {"id": "walk", "clip": "walk", "fallback": ["idle"], "last_resort": "none",
                 "rate": "speed_over_declared", "band": "stand"}],
            "transitions": [
                {"from": "*", "to": "walk",
                 "when": [{"param": "speed_mps", "op": ">=", "value": 0.05}]},
                {"from": "*", "to": "idle"}]}),
    );
    write_json(
        &base.join("lang/en.json"),
        &json!({"gamecraft_lang": 1, "lang": "en",
            "messages": {"whole.hello": "Hello", "whole.go": "Go"}}),
    );
    let whole = dir.join("whole");
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(whole.join("pack.json")).unwrap()).unwrap();
    manifest["depends"] = json!([{"id": "base", "path": "../base"}]);
    manifest["hud"] = json!({"profiles": ["hud/plain.json"], "default": "plain"});
    manifest["fonts"] = json!({"body": "aileron-regular", "title": "aileron-bold"});
    write_json(&whole.join("pack.json"), &manifest);
    for name in ["placed", "trigger", "script"] {
        model(&whole, name);
    }
    for image in ["ui/icon.png", "ui/hud.png", "ui/menu.png", "ui/loading.png"] {
        asset(&whole, image, PNG_1X1);
    }
    let fonts =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skyllop/project/assets/fonts");
    for font in ["aileron-regular.ttf", "aileron-bold.ttf"] {
        asset(
            &whole,
            &format!("fonts/{font}"),
            fs::read(fonts.join(font)).unwrap(),
        );
    }
    write_json(
        &whole.join("hud/plain.json"),
        &json!({"gamecraft_hud": 1, "id": "plain", "name": "Plain", "widgets": [
            {"kind": "icon", "anchor": "bottom_left", "offset": [0.02, -0.07], "size": 0.05,
             "bind": "stance", "images": {"stand": "ui/hud.png"}}]}),
    );
    write_json(
        &whole.join("menus/start.json"),
        &json!({"gamecraft_menu": 1, "id": "start", "screens": [
            {"id": "start", "title": {"key": "whole.hello"}, "columns": [{"items": [
                {"kind": "image", "image": "ui/menu.png", "height": 10},
                {"kind": "button", "id": "play", "text": {"key": "whole.go"},
                 "act": {"op": "resume"}}]}]}]}),
    );
    write_json(
        &whole.join("loading/default.json"),
        &json!({"gamecraft_loading": 1, "id": "default",
            "background": {"color": [0.1, 0.2, 0.3], "image": "ui/loading.png"},
            "widgets": [{"kind": "text", "anchor": "top_left", "offset": [0.05, 0.05],
                "size": 0.06, "bind": "loading.title"}]}),
    );
    write_json(
        &whole.join("lang/nl-BE.json"),
        &json!({"gamecraft_lang": 1, "lang": "nl-BE",
            "messages": {"whole.hello": "Dag", "whole.go": "Start"}}),
    );
    write_json(
        &whole.join("controls.json"),
        &json!({"gamecraft_controls": 1, "actions": [
            {"name": "ring", "kind": "button", "label": "Ring the bell", "group": "whole",
             "bindings": [{"input": "KeyB"}]}]}),
    );
    write_json(
        &whole.join("ui/inventory.json"),
        &json!({"gamecraft_inventory": 1,
            "panes": {"own": {"background": "ui/icon.png",
                "slot_boxes": {"hands": [0.01, 0.5, 0.15, 0.1]}}}}),
    );
}

/// The project open, and its export open: two hosts with a renderer that draws nothing.
fn both(dir: &TempDir) -> (Host, Host, Value) {
    project(dir);
    let (mut game, _) = host_with_pictures(host_in(dir));
    ok(&mut game, "project.open", json!({"path": "whole"}));
    fs::create_dir_all(dir.join("out")).unwrap();
    let answer = ok(
        &mut game,
        "project.export",
        json!({"path": "out/whole.gamecraft", "with_assets": true}),
    );
    let (mut export, _) = host_with_pictures(host_in(dir));
    let opened = ok(
        &mut export,
        "file.open",
        json!({"path": "out/whole.gamecraft"}),
    );
    assert!(!opened["pack"].is_null(), "{opened}");
    (game, export, answer)
}

/// `value` without what may differ: which pack gave a thing, and where a folder is.
fn plain(value: Value) -> Value {
    match value {
        Value::Object(map) => map
            .into_iter()
            .filter(|(key, _)| !matches!(key.as_str(), "pack" | "packs" | "ms"))
            .map(|(key, value)| match (key.as_str(), value) {
                ("origin", Value::String(from)) if from != "engine" => (key, json!("a pack")),
                // A menu's place is its pack and its path in it.
                ("used_by_menus", Value::Array(places)) => {
                    let path = |place: &Value| {
                        let place = place.as_str().unwrap();
                        json!(place.split_once('/').unwrap().1)
                    };
                    (key, places.iter().map(path).collect())
                }
                (_, value) => (key, plain(value)),
            })
            .collect(),
        Value::Array(items) => items.into_iter().map(plain).collect(),
        other => other,
    }
}

/// Where `game` and `export` differ, as sentences that begin with `at`.
fn compare(at: &str, game: &Value, export: &Value, out: &mut Vec<String>) {
    match (game, export) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let (x, y) = (a.get(key), b.get(key));
                compare(
                    &format!("{at}.{key}"),
                    x.unwrap_or(&Value::Null),
                    y.unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                compare(&format!("{at}[{i}]"), x, y, out);
            }
        }
        (a, b) if a == b => {}
        (a, b) => {
            let short = |v: &Value| v.to_string().chars().take(160).collect::<String>();
            out.push(format!("{at}: game {} | export {}", short(a), short(b)));
        }
    }
}

/// Asks both the same and adds what differs.
fn ask(game: &mut Host, export: &mut Host, command: &str, params: Value, out: &mut Vec<String>) {
    let answer = |h: &mut Host| {
        let reply = execute(h, command, params.clone());
        plain(json!({"result": reply["result"], "error": reply["error"]}))
    };
    let (a, b) = (answer(game), answer(export));
    let at = if params == json!({}) {
        command.to_string()
    } else {
        format!("{command} {params}")
    };
    compare(&at, &a, &b, out);
}

/// What an agent can ask of the packs' content, before anything plays.
const CONTENT: &[(&str, &str)] = &[
    ("asset.list", "{}"),
    ("asset.credits", "{}"),
    ("map.list", "{}"),
    (
        "view.render",
        r#"{"width": 32, "height": 32, "follow": {"map": "paper"}}"#,
    ),
    (
        "view.render",
        r#"{"width": 32, "height": 32, "loading": true}"#,
    ),
    ("view.loading", "{}"),
    ("menu.list", "{}"),
    ("menu.get", r#"{"id": "start"}"#),
    ("menu.check", "{}"),
    ("ui.state", "{}"),
    ("hud.list", "{}"),
    ("hud.state", "{}"),
    ("audio.ambience.state", r#"{"at": [0, 2, 0]}"#),
    ("locale.list", "{}"),
    ("locale.get", r#"{"lang": "nl-BE"}"#),
    ("locale.check", "{}"),
    ("input.actions", "{}"),
    ("input.conflicts", "{}"),
    ("prefab.list", "{}"),
    ("marking.list", "{}"),
    ("effect.presets", "{}"),
    ("graph.list", "{}"),
    ("graph.get", r#"{"id": "limp"}"#),
    ("world.inspect", "{}"),
];

#[test]
fn an_agent_gets_of_an_export_what_it_gets_of_the_project() {
    let dir = TempDir::new("export-whole");
    let (mut game, mut export, answer) = both(&dir);
    let mut lost = Vec::new();
    for (command, params) in CONTENT {
        let params = serde_json::from_str(params).unwrap();
        ask(&mut game, &mut export, command, params, &mut lost);
    }
    // The two actions on one key, one of each pack, are the clash both name.
    let clashes = ok(&mut game, "input.conflicts", json!({}))["conflicts"].to_string();
    assert!(
        clashes.contains("ring") && clashes.contains("knock"),
        "{clashes}"
    );
    // What no command lists: the rounds, the fonts and the inventory's layout.
    let of = |h: &Host| {
        json!({
            "rounds": h.session().document().ammo_catalog().keys().collect::<Vec<_>>(),
            "loading": h.session().loading_images(),
            "inventory": h.session().inventory_layout().is_some(),
            "fonts": h.font_paths(),
        })
    };
    compare("the session", &of(&game), &of(&export), &mut lost);
    assert!(
        lost.is_empty(),
        "the export differs from its project in {} places:\n{}\nthe export said {answer}",
        lost.len(),
        lost.join("\n")
    );
}

#[test]
fn an_export_plays_as_its_project_does() {
    let dir = TempDir::new("export-whole-plays");
    let (mut game, mut export, _) = both(&dir);
    let mut lost = Vec::new();
    for (command, params) in [
        ("sim.start", "{}"),
        ("sim.step", r#"{"ticks": 10}"#),
        ("sim.state", "{}"),
        ("entity.find", r#"{"component": "model"}"#),
        ("view.render", r#"{"width": 32, "height": 32}"#),
    ] {
        let params = serde_json::from_str(params).unwrap();
        ask(&mut game, &mut export, command, params, &mut lost);
    }
    for name in ["Placed", "Hut 1", "By trigger", "By script"] {
        ask(
            &mut game,
            &mut export,
            "entity.get",
            json!({"id": name}),
            &mut lost,
        );
        ask(
            &mut game,
            &mut export,
            "attachment.add",
            json!({"entity": name, "asset": "models/placed.glb", "socket": "socket_handguard"}),
            &mut lost,
        );
    }
    assert!(lost.is_empty(), "lost while it plays:\n{}", lost.join("\n"));
    // The project itself plays what the test means it to.
    let found = ok(&mut game, "entity.get", json!({"id": "By script"}));
    assert_eq!(
        found["components"][0]["asset"], "models/script.glb",
        "{found}"
    );
}

/// The files under `dir`, by path, with their bytes.
fn tree(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().display().to_string();
                out.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    out
}

#[test]
fn an_export_is_the_same_bytes_twice() {
    let dir = TempDir::new("export-whole-twice");
    project(&dir);
    let export = |to: &str| {
        let mut h = host_in(&dir);
        ok(&mut h, "project.open", json!({"path": "whole"}));
        fs::create_dir_all(dir.join(to)).unwrap();
        ok(
            &mut h,
            "project.export",
            json!({"path": format!("{to}/whole.gamecraft"), "with_assets": true}),
        );
        tree(&dir.join(to))
    };
    let first = export("one");
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        export("two").keys().collect::<Vec<_>>()
    );
    assert!(first == export("three"), "the bytes differ");
}

/// What a script makes up is said, naming the script, until a pack lists what it may be.
#[test]
fn a_name_a_script_makes_up_is_a_warning_until_a_pack_lists_it() {
    let dir = TempDir::new("export-whole-names");
    project(&dir);
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "whole"}));
    ok(
        &mut h,
        "script.add",
        json!({"id": "picks", "when": {"event": "start"}, "source":
            "let n = 2; emit(\"entity.add\", #{name: \"Rock\", at: [20, 0], \
             components: [#{type: \"model\", asset: `models/rocks/${n}.glb`}]});"}),
    );
    ok(&mut h, "project.save", json!({}));
    for rock in ["rocks/1", "rocks/2"] {
        model(&dir.join("whole"), rock);
    }
    let export = |to: &str| {
        let mut h = host_in(&dir);
        ok(&mut h, "project.open", json!({"path": "whole"}));
        fs::create_dir_all(dir.join(to)).unwrap();
        ok(
            &mut h,
            "project.export",
            json!({"path": format!("{to}/whole.gamecraft"), "with_assets": true}),
        )
    };
    let answer = export("said");
    let warnings = answer["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{answer}");
    let said = warnings[0].as_str().unwrap();
    assert!(said.contains("the script `picks`"), "{said}");
    assert!(said.contains("named_in_play"), "{said}");
    let list = |named: Value| {
        let path = dir.join("whole/pack.json");
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest["named_in_play"] = named;
        write_json(&path, &manifest);
    };
    list(json!(["assets/models/rocks/"]));
    let answer = export("listed");
    assert_eq!(answer["warnings"], json!([]));
    assert!(dir.join("listed/assets/models/rocks/2.glb").is_file());
    list(json!(["assets/models/rocks/", "assets/models/none.glb"]));
    let answer = export("wrong");
    let said = answer["warnings"].to_string();
    assert!(said.contains("models/none.glb"), "{said}");
}
