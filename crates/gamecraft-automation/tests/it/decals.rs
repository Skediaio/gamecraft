//! Decal images through the host: `asset.import` of a PNG with its licence record, `asset.list`
//! and `asset.credits` counting the decals that show it, the files a renderer is handed for
//! them, the licence gate on an image without a record, a decal image no pack has, and what is
//! refused. The host here has no GPU: whether the decals draw is the renderer's tests.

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

fn decal(image: &str) -> Value {
    json!({"type": "decal", "image": image, "size_m": [2.0, 1.0]})
}

/// Adds three stains, two on one image and one on another; their ids.
fn stains(h: &mut Host) -> Vec<Value> {
    let mut ids = Vec::new();
    for (name, image) in [
        ("Stain 1", "decals/dirt.png"),
        ("Stain 2", "decals/dirt.png"),
        ("Oil", "decals/oil.png"),
    ] {
        let r = ok(
            h,
            "entity.add",
            json!({"name": name, "position": [0.0, 0.0, 0.0], "components": [decal(image)]}),
        );
        ids.push(r["id"].clone());
    }
    ids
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

#[test]
fn an_image_is_imported_with_its_record_listed_and_credited() {
    let (dir, mut h) = project("decals-import");
    fs::write(dir.join("downloads/dirt.png"), PNG_1X1).unwrap();
    fs::write(dir.join("downloads/oil.png"), PNG_1X1).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/dirt.png", "to": "decals/dirt.png", "license": "CC-BY-4.0",
               "author": "Ada", "source_url": "https://example.org/dirt", "title": "Dirt"}),
    );
    assert_eq!(done["asset"], "decals/dirt.png");
    assert_eq!(done["license"], "CC-BY-4.0");
    assert_eq!(done["bytes"], PNG_1X1.len());
    assert_eq!(
        done["files"],
        json!([
            "assets/decals/dirt.png",
            "assets/decals/dirt.png.license.json"
        ])
    );
    assert!(done.get("triangles").is_none(), "{done}");
    assert_eq!(
        fs::read(dir.join("game/assets/decals/dirt.png")).unwrap(),
        PNG_1X1
    );
    let record: Value = serde_json::from_str(
        &fs::read_to_string(dir.join("game/assets/decals/dirt.png.license.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(record["license"], "CC-BY-4.0");
    assert_eq!(record["title"], "Dirt");
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/oil.png", "to": "decals/oil.png", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/oil"}),
    );
    // Listed as images with their records, used by as many entities as show them; the CC-BY
    // one is credited, the CC0 one is not.
    let ids = stains(&mut h);
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["missing"], json!([]), "{list}");
    let dirt = &list["assets"][0];
    assert_eq!(dirt["path"], "decals/dirt.png");
    assert_eq!(dirt["kind"], "image");
    assert_eq!(dirt["license"], "CC-BY-4.0");
    assert_eq!(dirt["author"], "Ada");
    assert_eq!(dirt["used_by"], 2, "{dirt}");
    assert_eq!(dirt["bytes"], PNG_1X1.len());
    assert_eq!(dirt["files"], json!(["assets/decals/dirt.png"]));
    assert_eq!(dirt["triangles"], Value::Null);
    assert_eq!(list["assets"][1]["path"], "decals/oil.png");
    assert_eq!(list["assets"][1]["kind"], "image");
    assert_eq!(list["assets"][1]["used_by"], 1);
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits["assets"].as_array().unwrap().len(), 1, "{credits}");
    assert_eq!(credits["assets"][0]["kind"], "image");
    assert_eq!(credits["assets"][0]["path"], "decals/dirt.png");
    assert!(
        credits["text"]
            .as_str()
            .unwrap()
            .contains("\"Dirt\" by Ada, CC BY 4.0"),
        "{}",
        credits["text"]
    );
    assert_eq!(ids.len(), 3);
}

#[test]
fn an_image_no_pack_has_is_missing_and_the_renderer_is_handed_the_others() {
    let (dir, mut h) = project("decals-missing");
    fs::write(dir.join("downloads/dirt.png"), PNG_1X1).unwrap();
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/dirt.png", "to": "decals/dirt.png", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/dirt"}),
    );
    let ids = stains(&mut h);
    let list = ok(&mut h, "asset.list", json!({}));
    let missing = list["missing"].as_array().unwrap();
    assert_eq!(missing.len(), 1, "{list}");
    assert_eq!(missing[0]["asset"], "decals/oil.png");
    assert_eq!(missing[0]["entities"], json!([ids[2]]));
    // CC0: nothing to credit, nothing under another licence.
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits, json!({"text": "", "assets": [], "other": []}));
    // The renderer is handed the image the pack has, once, by its path inside assets/.
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert_eq!(
        got,
        vec![("decals/dirt.png".to_string(), PNG_1X1.len())],
        "{got:?}"
    );
    // The same on a world file's pack: a decal image without its record is refused on open.
    let _ = dir;
}

#[test]
fn a_decal_image_without_a_record_is_refused_when_its_pack_opens() {
    let (dir, mut h) = project("decals-gate");
    // An image in the pack without its record: refused by name.
    fs::create_dir_all(dir.join("game/assets/decals")).unwrap();
    fs::write(dir.join("game/assets/decals/dirt.png"), PNG_1X1).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("decals/dirt.png") && e.contains("has no licence record"),
        "{e}"
    );
    // A record whose licence is not an id: refused too, naming the file and the field.
    fs::write(
        dir.join("game/assets/decals/dirt.png.license.json"),
        r#"{"license": "CC BY-NC-4.0", "author": "x", "source_url": "y"}"#,
    )
    .unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("dirt.png.license.json") && e.contains("`license`") && e.contains("SPDX"),
        "{e}"
    );
    // Under a licence the engine does not credit, the pack opens and lists it as written.
    fs::write(
        dir.join("game/assets/decals/dirt.png.license.json"),
        r#"{"license": "CC-BY-NC-4.0", "author": "x", "source_url": "y"}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["assets"][0]["license"], "CC-BY-NC-4.0", "{list}");
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits["other"][0]["license"], "CC-BY-NC-4.0", "{credits}");
    // With a good record it opens, and the image is listed, shown by nobody.
    fs::write(
        dir.join("game/assets/decals/dirt.png.license.json"),
        r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/dirt"}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["assets"][0]["path"], "decals/dirt.png", "{list}");
    assert_eq!(list["assets"][0]["kind"], "image");
    assert_eq!(list["assets"][0]["used_by"], 0);
}

#[test]
fn an_image_import_refuses_what_it_should() {
    let (dir, mut h) = project("decals-refused");
    fs::write(dir.join("downloads/dirt.png"), PNG_1X1).unwrap();
    fs::write(dir.join("downloads/fake.png"), b"not a png").unwrap();
    let import = |file: &str, to: &str| json!({"file": file, "to": to, "license": "CC0-1.0", "author": "Ada", "source_url": "x"});
    // Not a PNG or a JPEG.
    let e = err(
        &mut h,
        "asset.import",
        import("downloads/fake.png", "decals/fake.png"),
    );
    assert!(e.contains("not a PNG or a JPEG"), "{e}");
    assert!(!dir.join("game/assets/decals/fake.png").exists());
    // Another extension than the file's, one the engine does not read, or the texture store.
    let e = err(
        &mut h,
        "asset.import",
        import("downloads/dirt.png", "decals/dirt.jpg"),
    );
    assert!(e.contains("same extension"), "{e}");
    let e = err(
        &mut h,
        "asset.import",
        import("downloads/dirt.png", "decals/dirt.bmp"),
    );
    assert!(e.contains("model, image or motion path"), "{e}");
    let e = err(
        &mut h,
        "asset.import",
        import("downloads/dirt.png", "textures/dirt.png"),
    );
    assert!(e.contains("texture store"), "{e}");
    let e = err(
        &mut h,
        "asset.import",
        import("downloads/dirt.png", "../dirt.png"),
    );
    assert!(
        e.contains("`..`") || e.contains("model, image or motion path"),
        "{e}"
    );
    // A licence that is not an id.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/dirt.png", "to": "decals/dirt.png", "license": "GPL 3.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("`license`") && e.contains("SPDX"), "{e}");
    // Imported once, the same path is refused again.
    ok(
        &mut h,
        "asset.import",
        import("downloads/dirt.png", "decals/dirt.png"),
    );
    let e = err(
        &mut h,
        "asset.import",
        import("downloads/dirt.png", "decals/dirt.png"),
    );
    assert!(e.contains("exists already"), "{e}");
    // A broken record.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/dirt.png", "to": "decals/other.png", "license": "CC0-1.0",
               "author": "", "source_url": "x"}),
    );
    assert!(e.contains("author"), "{e}");
}
