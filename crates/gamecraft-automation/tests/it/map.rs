//! The map screen's commands (`docs/design/map.md`): `map.list` names the sheets of the open
//! project's packs, and `view.render`'s `follow.map` hands a renderer the sheet, its view and
//! what is drawn on it, with the sheet's image handed over like a model's files.
// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
use crate::common;
use common::*;
use gamecraft_automation::{CameraRequest, Host, Pictures, RenderRequest, Rendered};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// A renderer that remembers the requests it was handed and the asset files it was given.
#[derive(Default)]
struct Recorder {
    seen: Vec<RenderRequest>,
    given: Vec<String>,
}

/// The renderer, shared with the test through its recorder.
struct Hands {
    recorder: Rc<RefCell<Recorder>>,
}

impl Pictures for Hands {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        request: &RenderRequest,
    ) -> Result<Rendered, String> {
        self.recorder.borrow_mut().seen.push(request.clone());
        Ok(Rendered {
            png: PNG_1X1.to_vec(),
            info: json!({"renderer": "fake"}),
        })
    }

    fn provide_asset(&mut self, path: &str, _bytes: Vec<u8>) {
        self.recorder.borrow_mut().given.push(path.to_string());
    }
}

/// The demo pack with two sheets in its pack.json and their image (a PNG of one pixel) in its
/// assets, opened as a project.
fn project_with_a_map(tag: &str) -> (TempDir, Rc<RefCell<Recorder>>, Host) {
    let dir = TempDir::new(tag);
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    std::fs::create_dir_all(dir.join("demo/assets/maps")).unwrap();
    std::fs::write(dir.join("demo/assets/maps/sheet.png"), PNG_1X1).unwrap();
    std::fs::write(
        dir.join("demo/assets/maps/sheet.png.license.json"),
        r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "x"}"#,
    )
    .unwrap();
    let mut pack: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("demo/pack.json")).unwrap())
            .unwrap();
    pack["maps"] = json!([{
        "name": "paper", "image": "maps/sheet.png",
        "world_to_image": {"a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]},
        "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
    }, {
        "name": "aerial", "image": "maps/sheet.png",
        "world_to_image": {"a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]},
        "grid": {"origin_m": [0, 750], "square_m": 100, "figures": 4}
    }]);
    std::fs::write(
        dir.join("demo/pack.json"),
        serde_json::to_string_pretty(&pack).unwrap(),
    )
    .unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let host = h.with_pictures(Box::new(Hands {
        recorder: recorder.clone(),
    }));
    (dir, recorder, host)
}

#[test]
fn map_list_names_the_sheets_of_the_project_s_packs() {
    let (_dir, _recorder, mut h) = project_with_a_map("map-list");
    let r = ok(&mut h, "map.list", json!({}));
    let maps = r["maps"].as_array().unwrap();
    assert_eq!(maps.len(), 2, "{r}");
    assert_eq!(maps[0]["name"], "aerial", "by name");
    assert_eq!(maps[0]["grid"]["figures"], 4);
    assert_eq!(maps[1]["name"], "paper");
    assert_eq!(maps[1]["image"], "maps/sheet.png");
    assert_eq!(maps[1]["world_to_image"]["b_px"], json!([200.0, 150.0]));
    // Without a project it says so, and so does a picture of a map.
    let mut plain = host();
    let e = err(&mut plain, "map.list", json!({}));
    assert!(e.contains("no project is open"), "{e}");
}

#[test]
fn map_list_exposes_the_grid_frame() {
    let (dir, _, _) = project_with_a_map("map-grid-frame");
    let path = dir.join("demo/pack.json");
    let mut pack: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    pack["maps"][0]["grid"] = json!({
        "world_to_grid": {"a_m": [0, 0], "a_grid": [500, 1000],
                          "b_m": [1000, 0], "b_grid": [1500, 1000]},
        "square_m": 200, "figures": 6
    });
    std::fs::write(&path, serde_json::to_string(&pack).unwrap()).unwrap();
    let mut host = host_in(&dir);
    ok(&mut host, "project.open", json!({"path": "demo"}));
    let result = ok(&mut host, "map.list", json!({}));
    let grid = &result["maps"][1]["grid"];
    assert_eq!(
        grid["world_to_grid"],
        json!({
            "a_m": [0.0, 0.0], "a_grid": [500.0, 1000.0],
            "b_m": [1000.0, 0.0], "b_grid": [1500.0, 1000.0]
        })
    );
    assert!(grid.get("origin_m").is_none());
}

#[test]
fn sheet_font_is_listed_and_handed_over() {
    let (dir, _, _) = project_with_a_map("sheet-font");
    let path = dir.join("demo/pack.json");
    let mut pack: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    pack["maps"][0]["font"] = json!({"image": "maps/font.png", "chars": "0123456789 °"});
    std::fs::write(&path, serde_json::to_string(&pack).unwrap()).unwrap();
    std::fs::write(dir.join("demo/assets/maps/font.png"), PNG_1X1).unwrap();
    std::fs::write(
        dir.join("demo/assets/maps/font.png.license.json"),
        r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "x"}"#,
    )
    .unwrap();
    let mut host = host_in(&dir);
    ok(&mut host, "project.open", json!({"path": "demo"}));
    let result = ok(&mut host, "map.list", json!({}));
    assert_eq!(result["maps"][1]["font"]["chars"], "0123456789 °");
    let mut paths = Vec::new();
    host.hand_over_assets(&mut |path, _| paths.push(path.to_owned()));
    assert!(
        paths.iter().any(|path| path == "maps/font.png"),
        "{paths:?}"
    );
}

#[test]
fn a_picture_of_the_map_hands_the_renderer_the_sheet_and_its_image() {
    let (_dir, recorder, mut h) = project_with_a_map("map-picture");
    ok(
        &mut h,
        "view.render",
        json!({"width": 64, "height": 48, "follow": {"map": "paper"}}),
    );
    {
        let recorder = recorder.borrow();
        let request = recorder.seen.last().unwrap();
        assert_eq!(
            request.camera,
            CameraRequest::Framing,
            "the camera is nothing"
        );
        assert!(!request.held_view);
        let map = request.map.as_ref().unwrap();
        assert_eq!(map.sheet.name, "paper");
        assert_eq!((map.centre_m, map.zoom), (None, None), "the whole sheet");
        assert!(map.notes.strokes.is_empty() && map.notes.markers.is_empty());
        assert!(map.entity.is_none() && map.compass_at_m.is_none());
        // The sheet's image, handed over as a model's files are.
        assert!(
            recorder.given.iter().any(|p| p == "maps/sheet.png"),
            "{:?}",
            recorder.given
        );
    }
    // The object form: a view, the cursor, notes, the tools, and whose compass.
    let entity = ok(&mut h, "entity.find", json!({"component": "character"}));
    let id = entity["entities"][0]["id"].clone();
    ok(
        &mut h,
        "view.render",
        json!({"follow": {"map": {
            "sheet": "paper", "centre_m": [500, 375], "zoom": 2.5, "cursor_px": [10, 20],
            "entity": id, "compass_at_m": [600, 400],
            "notes": {"strokes": [[[1, 2], [3, 4]]], "markers": [{"at": [5, 6], "text": "bridge"}]},
            "ruler_m": [[0, 0], [100, 0]], "protractor_m": [[0, 0], [0, 100]]
        }}}),
    );
    let recorder = recorder.borrow();
    let map = recorder.seen.last().unwrap().map.as_ref().unwrap();
    assert_eq!((map.centre_m, map.zoom), (Some([500.0, 375.0]), Some(2.5)));
    assert_eq!(map.cursor_px, Some([10.0, 20.0]));
    assert_eq!(map.notes.strokes.len(), 1);
    assert_eq!(map.notes.markers[0].text, "bridge");
    assert_eq!(map.ruler_m, Some([[0.0, 0.0], [100.0, 0.0]]));
    assert_eq!(map.protractor_m, Some([[0.0, 0.0], [0.0, 100.0]]));
    assert!(map.entity.is_some() && map.compass_at_m == Some([600.0, 400.0]));
    assert_eq!(map.sheet.name, "paper");
}

#[test]
fn a_map_picture_says_what_is_wrong_with_its_request() {
    let (_dir, _recorder, mut h) = project_with_a_map("map-errors");
    let e = err(&mut h, "view.render", json!({"follow": {"map": "nowhere"}}));
    assert!(
        e.contains("`nowhere`") && e.contains("`paper`") && e.contains("`aerial`"),
        "{e}"
    );
    let e = err(
        &mut h,
        "view.render",
        json!({"follow": {"map": {"sheet": "paper", "zoom": 0}}}),
    );
    assert!(e.contains("`follow`: `map.zoom` is 0"), "{e}");
    let e = err(
        &mut h,
        "view.render",
        json!({"follow": {"map": {"sheet": "paper", "centre_m": [500]}}}),
    );
    assert!(
        e.contains("`follow`: `map.centre_m` must be a point"),
        "{e}"
    );
    let e = err(
        &mut h,
        "view.render",
        json!({"follow": {"map": {"sheet": "paper", "notes": {"strokes": 3}}}}),
    );
    assert!(
        e.contains("`follow`: `map.notes` is not a sheet's notes"),
        "{e}"
    );
    let e = err(
        &mut h,
        "view.render",
        json!({"follow": {"map": {"sheet": "paper", "colour": "red"}}}),
    );
    assert!(e.contains("colour"), "{e}");
    let e = err(
        &mut h,
        "view.render",
        json!({"follow": {"map": "paper", "view": "third_person"}}),
    );
    assert!(e.contains("`follow`"), "{e}");
    let e = err(&mut h, "view.render", json!({"follow": {"map": 3}}));
    assert!(e.contains("the name of a sheet"), "{e}");
    let e = err(
        &mut h,
        "view.render",
        json!({"follow": {"map": {"sheet": "paper", "ruler_m": [[0, 0]]}}}),
    );
    assert!(e.contains("two points"), "{e}");
    // The map's picture and a camera of the world are not both asked.
    let e = err(
        &mut h,
        "view.render",
        json!({"camera": {}, "follow": {"map": "paper"}}),
    );
    assert!(e.contains("not both"), "{e}");
}

#[test]
fn external_vector_sheet_is_listed_and_its_symbol_reaches_the_renderer() {
    let (dir, recorder, mut host) = project_with_a_map("map-vector");
    let path = dir.join("demo/pack.json");
    let mut pack: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    pack["maps"] = json!([{
        "name": "survey",
        "vector": "maps/survey.json",
        "grid": {"origin_m": [0, 100], "square_m": 20, "figures": 6},
        "max_zoom_px_per_m": 4
    }]);
    std::fs::write(&path, pack.to_string()).unwrap();
    std::fs::create_dir(dir.join("demo/maps")).unwrap();
    std::fs::write(
        dir.join("demo/maps/survey.json"),
        json!({
            "extent_m": [[0, 0], [100, 100]],
            "features": [{"kind": "point", "at": [50, 50], "image": "maps/sheet.png", "size_px": 8}]
        })
        .to_string(),
    )
    .unwrap();

    ok(&mut host, "project.open", json!({"path": "demo"}));
    let maps = ok(&mut host, "map.list", json!({}));
    let sheet = &maps["maps"][0];
    assert_eq!(
        sheet["vector_extent_m"],
        json!([[0.0, 0.0], [100.0, 100.0]])
    );
    assert_eq!(sheet["vector_counts"]["points"], 1);
    assert_eq!(sheet["max_zoom_px_per_m"], 4.0);
    for map in [
        json!("survey"),
        json!({"sheet": "survey", "centre_m": [50, 50], "zoom": 4}),
    ] {
        ok(&mut host, "view.render", json!({"follow": {"map": map}}));
    }
    let recorder = recorder.borrow();
    assert_eq!(recorder.seen.len(), 2);
    assert!(recorder.given.iter().any(|path| path == "maps/sheet.png"));
}
