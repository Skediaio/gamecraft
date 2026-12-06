//! Sheet images through the host: `asset.import` of a PNG a sheet shows with its licence
//! record, `asset.list` and `asset.credits` counting the sprites and tile maps that show it,
//! the files a renderer is handed for them (once, and again when a sheet gets another image),
//! a sheet image no pack has (`asset.list`, and `view.render`'s sentence), the licence gate on
//! a sheet image without a record, and what is refused. The host here has no GPU: whether the
//! sheets draw is the renderer's tests (`gamecraft-render`, `sprites2d`).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{PNG_1X1, TempDir, err, host_in, ok};
use gamecraft_automation::{Host, Pictures, RenderRequest, Rendered};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

/// A new project `game` in a temporary folder (not opened yet), with `downloads/` beside it.
fn project(tag: &str) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game"}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    fs::create_dir_all(dir.join("downloads")).unwrap();
    (dir, h)
}

fn import(h: &mut Host, file: &str, to: &str) {
    ok(
        h,
        "asset.import",
        json!({"file": file, "to": to, "license": "CC0-1.0", "author": "Ada",
               "source_url": "https://example.org/sheets"}),
    );
}

fn sheet(h: &mut Host, name: &str, image: &str) {
    ok(
        h,
        "sheet.add",
        json!({"name": name, "image": image, "grid": [4, 2]}),
    );
}

fn sprite(sheet: &str) -> Value {
    json!({"type": "sprite", "sheet": sheet, "size_m": [1.0, 2.0], "pivot": [0.5, 1.0]})
}

fn tile_map(sheet: &str) -> Value {
    json!({"type": "tilemap", "sheet": sheet, "cells": [2, 1], "cell_m": [1.0, 1.0],
           "tiles": [0, 1]})
}

fn entity(h: &mut Host, name: &str, component: Value) -> Value {
    ok(
        h,
        "entity.add",
        json!({"name": name, "position": [0.0, 0.0, 0.0], "components": [component]}),
    )["id"]
        .clone()
}

fn asset<'a>(list: &'a Value, path: &str) -> &'a Value {
    list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == json!(path))
        .unwrap_or_else(|| panic!("{path} in {list}"))
}

/// Remembers which asset files it was handed.
struct Keeper {
    given: Rc<RefCell<Vec<(String, usize)>>>,
}

impl Pictures for Keeper {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Ok(Rendered {
            png: PNG_1X1.to_vec(),
            info: Value::Null,
        })
    }

    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        self.given
            .borrow_mut()
            .push((path.to_string(), bytes.len()));
    }
}

fn said(answer: &Value, needle: &str) -> Vec<String> {
    answer["problems"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .filter(|p| p.contains(needle))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_sheet_image_is_imported_listed_and_credited_with_the_sprites_and_tile_maps_that_show_it() {
    let (dir, mut h) = project("sprites-import");
    fs::write(dir.join("downloads/town.png"), PNG_1X1).unwrap();
    fs::write(dir.join("downloads/hero.png"), PNG_1X1).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/town.png", "to": "sprites/town.png", "license": "CC-BY-4.0",
               "author": "Ada", "source_url": "https://example.org/town", "title": "Town"}),
    );
    assert_eq!(done["asset"], "sprites/town.png");
    assert_eq!(
        done["files"],
        json!([
            "assets/sprites/town.png",
            "assets/sprites/town.png.license.json"
        ])
    );
    assert!(
        fs::read(dir.join("game/assets/sprites/town.png"))
            .unwrap()
            .eq(PNG_1X1)
    );
    import(&mut h, "downloads/hero.png", "sprites/hero.png");
    sheet(&mut h, "town", "sprites/town.png");
    sheet(&mut h, "hero", "sprites/hero.png");
    // A sheet nobody shows yet: listed, used by nobody.
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["missing"], json!([]), "{list}");
    assert_eq!(asset(&list, "sprites/town.png")["used_by"], 0, "{list}");
    // Two tile maps and a sprite show the town sheet, a sprite the hero's.
    let lamp = entity(&mut h, "Lamp", sprite("town"));
    let _hero = entity(&mut h, "Hero", sprite("hero"));
    let _ground = entity(&mut h, "Ground", tile_map("town"));
    let facade = entity(&mut h, "Facade", tile_map("town"));
    let list = ok(&mut h, "asset.list", json!({}));
    let town = asset(&list, "sprites/town.png");
    assert_eq!(town["kind"], "image");
    assert_eq!(town["license"], "CC-BY-4.0");
    assert_eq!(town["used_by"], 3, "{town}");
    assert_eq!(town["files"], json!(["assets/sprites/town.png"]));
    assert_eq!(asset(&list, "sprites/hero.png")["used_by"], 1, "{list}");
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits["assets"].as_array().unwrap().len(), 1, "{credits}");
    assert_eq!(credits["assets"][0]["path"], "sprites/town.png");
    assert!(
        credits["text"]
            .as_str()
            .unwrap()
            .contains("\"Town\" by Ada, CC BY 4.0"),
        "{}",
        credits["text"]
    );
    // Taking a map and a sprite off, the count follows.
    ok(
        &mut h,
        "entity.remove_component",
        json!({"id": facade, "type": "tilemap"}),
    );
    ok(
        &mut h,
        "entity.remove_component",
        json!({"id": lamp, "type": "sprite"}),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(asset(&list, "sprites/town.png")["used_by"], 1, "{list}");
    assert_eq!(asset(&list, "sprites/hero.png")["used_by"], 1, "{list}");
}

#[test]
fn a_sheet_image_no_pack_has_is_missing_and_the_renderer_is_handed_the_others_once() {
    let (dir, mut h) = project("sprites-missing");
    fs::write(dir.join("downloads/town.png"), PNG_1X1).unwrap();
    fs::write(dir.join("downloads/night.png"), PNG_1X1).unwrap();
    import(&mut h, "downloads/town.png", "sprites/town.png");
    import(&mut h, "downloads/night.png", "sprites/night.png");
    sheet(&mut h, "town", "sprites/town.png");
    sheet(&mut h, "road", "sprites/road.png");
    entity(&mut h, "Lamp", sprite("town"));
    let road = entity(&mut h, "Road", tile_map("road"));
    let list = ok(&mut h, "asset.list", json!({}));
    let missing = list["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 1, "{list}");
    assert_eq!(missing[0]["asset"], "sprites/road.png");
    assert_eq!(missing[0]["entities"], json!([road]));
    assert!(dir.join("game/assets/sprites/night.png").exists());
    // The renderer is handed the image the pack has, once, by its path inside assets/; and
    // `view.render` says of the one no pack has that the tile map is not drawn.
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    let answer = ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let lines = said(&answer, "no pack provides");
    assert_eq!(lines.len(), 1, "{answer}");
    assert!(
        lines[0].contains("`sprites/road.png` (1 entity)")
            && lines[0].contains("the decals, the sprites and the tile maps that show it")
            && lines[0].contains("not drawn")
            && lines[0].contains("--pack"),
        "{}",
        lines[0]
    );
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert_eq!(
        got,
        vec![("sprites/town.png".to_string(), PNG_1X1.len())],
        "{got:?}"
    );
    // A sprite that came shows a sheet whose image was handed over already for another:
    // nothing again. One that shows the image nobody showed yet gets it once.
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Sign", "position": [0.0, 0.0, 0.0], "components": [sprite("town")]}),
    );
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    assert_eq!(
        given.borrow().len(),
        1,
        "the town sheet is not handed over twice"
    );
    ok(
        &mut h,
        "sheet.set",
        json!({"name": "road", "image": "sprites/night.png"}),
    );
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert_eq!(
        got,
        vec![
            ("sprites/town.png".to_string(), PNG_1X1.len()),
            ("sprites/night.png".to_string(), PNG_1X1.len()),
        ],
        "{got:?}"
    );
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["missing"], json!([]), "{list}");
    // The image nobody shows any more is still an asset of the pack, used by nobody; the
    // town sheet is still shown by the lamp and the sign.
    ok(&mut h, "tilemap.remove", json!({"entity": road}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(asset(&list, "sprites/town.png")["used_by"], 2, "{list}");
    assert_eq!(asset(&list, "sprites/night.png")["used_by"], 0, "{list}");
}

#[test]
fn a_sheet_image_without_a_record_is_refused_when_its_pack_opens() {
    let (dir, mut h) = project("sprites-gate");
    // An image in the pack without its record: refused by name, wherever it lies.
    fs::create_dir_all(dir.join("game/assets/sprites")).unwrap();
    fs::write(dir.join("game/assets/sprites/town.png"), PNG_1X1).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("sprites/town.png") && e.contains("has no licence record"),
        "{e}"
    );
    fs::write(
        dir.join("game/assets/sprites/town.png.license.json"),
        r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/town"}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    // And a sheet may not show an image of the texture store: refused before any asset is
    // looked for.
    let e = err(
        &mut h,
        "sheet.add",
        json!({"name": "stone", "image": "textures/stone.png"}),
    );
    assert!(
        e.contains("sheet.add: ") && e.contains("texture store"),
        "{e}"
    );
    let e = err(
        &mut h,
        "sheet.add",
        json!({"name": "logo", "image": "sprites/logo.svg"}),
    );
    assert!(
        e.contains("sheet.add: ") && e.contains("must be a path"),
        "{e}"
    );
}
