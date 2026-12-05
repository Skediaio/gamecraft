//! The fonts a pack gives its interface (`docs/design/ui.md`, *Fonts*) through the host: the
//! pack's files are read at the open and a file that is no font refuses it, naming the file;
//! `project.info` and `asset.list` list the fonts with their licence; the renderer is handed
//! their files and told which they are; an export with its assets takes them along.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host_in, ok};
use gamecraft_automation::{Host, Pictures, RenderRequest, Rendered};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

fn examples() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// The Skyllop example (the one that gives its screens a font) copied into a temporary
/// folder, and a host on it.
fn skyllop(tag: &str) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    copy(&examples().join("skyllop/project"), &dir.join("skyllop"));
    let h = host_in(&dir);
    (dir, h)
}

/// The fonts of a `project.info` reply, by path.
fn info_fonts(info: &Value) -> Vec<Value> {
    info["fonts"].as_array().unwrap().clone()
}

#[derive(Clone)]
struct Seen {
    /// The asset files handed over (their paths and sizes), in order.
    given: Vec<(String, usize)>,
    /// The fonts the pictures were told of: the body's and the titles'.
    fonts: Vec<(Option<String>, Option<String>)>,
    /// How many pictures were asked for after the fonts were told.
    renders_after_fonts: usize,
}

/// Pictures that remember what they are handed and told.
struct Keeper {
    seen: Rc<RefCell<Seen>>,
}

impl Pictures for Keeper {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        self.seen.borrow_mut().renders_after_fonts += 1;
        Ok(Rendered {
            png: common::PNG_1X1.to_vec(),
            info: Value::Null,
        })
    }

    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        self.seen
            .borrow_mut()
            .given
            .push((path.to_string(), bytes.len()));
    }

    fn set_fonts(&mut self, body: Option<&str>, title: Option<&str>) {
        self.seen
            .borrow_mut()
            .fonts
            .push((body.map(str::to_string), title.map(str::to_string)));
    }
}

fn keeper(h: Host) -> (Host, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen {
        given: Vec::new(),
        fonts: Vec::new(),
        renders_after_fonts: 0,
    }));
    (
        h.with_pictures(Box::new(Keeper { seen: seen.clone() })),
        seen,
    )
}

#[test]
fn a_pack_s_fonts_are_read_at_the_open_and_listed_with_their_licence() {
    let (_dir, mut h) = skyllop("fonts-open");
    ok(&mut h, "project.open", json!({"path": "skyllop"}));
    let info = ok(&mut h, "project.info", json!({}));
    let fonts = info_fonts(&info);
    assert_eq!(fonts.len(), 2, "{info}");
    let by_path: std::collections::BTreeMap<&str, &Value> = fonts
        .iter()
        .map(|f| (f["path"].as_str().unwrap(), f))
        .collect();
    let regular = by_path["fonts/aileron-regular.ttf"];
    assert_eq!(regular["use"], "body");
    assert_eq!(regular["pack"], "skyllop");
    assert_eq!(regular["license"], "CC0-1.0");
    assert_eq!(regular["author"], "Sora Sagano");
    assert_eq!(regular["title"], "Aileron Regular");
    assert_eq!(regular["source_url"], "https://www.fontain.org/aileron/");
    assert_eq!(regular["bytes"], 38180);
    assert_eq!(by_path["fonts/aileron-bold.ttf"]["use"], "title");
    // The list of assets: each is a font, with what the file says of itself.
    let list = ok(&mut h, "asset.list", json!({}));
    let assets: Vec<&Value> = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "font")
        .collect();
    assert_eq!(assets.len(), 2, "{list}");
    for asset in assets {
        assert_eq!(asset["path"].as_str().unwrap().starts_with("fonts/"), true);
        assert_eq!(asset["license"], "CC0-1.0");
        assert_eq!(asset["font"]["glyphs"], 340, "{asset}");
        assert_eq!(asset["font"]["characters"], 337);
        assert_eq!(asset["font"]["units_per_em"], 1000);
        assert_eq!(asset["font"]["outlines"], "truetype");
        assert_eq!(asset["font"]["tables"], 15);
        assert_eq!(asset["triangles"], Value::Null);
        assert_eq!(asset["problem"], Value::Null);
    }
}

#[test]
fn a_pack_without_fonts_lists_none_and_tells_the_renderer_none() {
    let dir = TempDir::new("fonts-none");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let (mut h, seen) = keeper(host_in(&dir));
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["fonts"], json!([]), "{info}");
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let seen = seen.borrow();
    assert_eq!(seen.fonts, vec![(None, None)], "the engine's fonts");
    assert!(
        seen.given
            .iter()
            .all(|(path, _)| !path.starts_with("fonts/")),
        "{:?}",
        seen.given
    );
}

#[test]
fn the_renderer_is_handed_the_font_files_and_told_which_they_are() {
    let (dir, h) = skyllop("fonts-handed");
    let (mut h, seen) = keeper(h);
    ok(&mut h, "project.open", json!({"path": "skyllop"}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let seen = seen.borrow().clone();
    let size = |path: &str| {
        fs::metadata(dir.join("skyllop/assets").join(path))
            .unwrap()
            .len() as usize
    };
    assert!(!seen.fonts.is_empty(), "the renderer is told of the fonts");
    assert!(
        seen.fonts.iter().all(
            |(body, title)| body.as_deref() == Some("fonts/aileron-regular.ttf")
                && title.as_deref() == Some("fonts/aileron-bold.ttf")
        ),
        "always the same fonts: {:?}",
        seen.fonts
    );
    assert_eq!(seen.renders_after_fonts, 2, "every picture after it");
    for path in ["fonts/aileron-regular.ttf", "fonts/aileron-bold.ttf"] {
        let times = seen
            .given
            .iter()
            .filter(|(p, n)| p == path && *n == size(path))
            .count();
        assert_eq!(times, 1, "{path}: {:?}", seen.given);
    }
    // The licence records are not the renderer's.
    assert!(
        seen.given
            .iter()
            .all(|(path, _)| !path.ends_with(".license.json")),
        "{:?}",
        seen.given
    );
}

#[test]
fn a_font_a_manifest_names_that_is_no_font_refuses_the_open_naming_the_file() {
    let (dir, mut h) = skyllop("fonts-broken");
    let font = dir.join("skyllop/assets/fonts/aileron-regular.ttf");
    fs::write(&font, common::PNG_1X1).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "skyllop"}));
    assert!(
        e.contains("skyllop/assets/fonts/aileron-regular.ttf"),
        "{e}"
    );
    assert!(e.contains("is not a TrueType or OpenType font"), "{e}");
    // A font the manifest does not name is no reason to refuse: the list says of it.
    fs::copy(
        examples().join("skyllop/project/assets/fonts/aileron-regular.ttf"),
        &font,
    )
    .unwrap();
    let stray = dir.join("skyllop/assets/fonts/stray.ttf");
    fs::write(&stray, common::PNG_1X1).unwrap();
    fs::write(
        dir.join("skyllop/assets/fonts/stray.ttf.license.json"),
        r#"{"license": "CC0-1.0", "author": "A", "source_url": "https://example.invalid/s"}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "skyllop"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let stray = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "fonts/stray.ttf")
        .expect("listed");
    assert_eq!(stray["kind"], "font");
    assert_eq!(stray["font"], Value::Null, "{stray}");
    assert!(
        stray["problem"]
            .as_str()
            .unwrap()
            .contains("is not a TrueType or OpenType font"),
        "{stray}"
    );
    // A font file over the engine's cap is not read whole: the project refuses it by size.
    let big = dir.join("skyllop/assets/fonts/huge.ttf");
    let file = fs::File::create(&big).unwrap();
    file.set_len(gamecraft_project::MAX_FONT_BYTES + 1).unwrap();
    drop(file);
    fs::write(
        dir.join("skyllop/assets/fonts/huge.ttf.license.json"),
        r#"{"license": "CC0-1.0", "author": "A", "source_url": "https://example.invalid/h"}"#,
    )
    .unwrap();
    // Not named by the manifest: listed when the project is opened again (the catalog is
    // the open's), and its check says what is wrong with it.
    ok(&mut h, "project.open", json!({"path": "skyllop"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let huge = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "fonts/huge.ttf")
        .expect("listed");
    assert_eq!(huge["font"], Value::Null, "{huge}");
    assert!(huge["problem"].is_string(), "{huge}");
    // Named by the manifest: the open is refused, naming the file and its size.
    let manifest = dir.join("skyllop/pack.json");
    let mut m: Value = serde_json::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    m["fonts"]["body"] = json!("huge");
    fs::write(&manifest, m.to_string()).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "skyllop"}));
    assert!(e.contains("assets/fonts/huge.ttf"), "{e}");
    assert!(e.contains("4096 KB"), "{e}");
}

#[test]
fn an_export_with_its_assets_takes_the_fonts_and_their_records_along() {
    let (dir, mut h) = skyllop("fonts-export");
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::fs::create_dir_all(dir.join("bare")).unwrap();
    ok(&mut h, "project.open", json!({"path": "skyllop"}));
    let with = ok(
        &mut h,
        "project.export",
        json!({"path": "out/climb.gamecraft", "with_assets": true}),
    );
    assert_eq!(
        with["fonts"],
        json!({
            "body": "assets/fonts/aileron-regular.ttf",
            "title": "assets/fonts/aileron-bold.ttf"
        }),
        "{with}"
    );
    let files = with["assets"]["files"].as_array().unwrap();
    for wanted in [
        "assets/fonts/aileron-regular.ttf",
        "assets/fonts/aileron-regular.ttf.license.json",
        "assets/fonts/aileron-bold.ttf",
        "assets/fonts/aileron-bold.ttf.license.json",
    ] {
        assert!(files.contains(&json!(wanted)), "{wanted}: {with}");
        assert!(with["needs"].as_array().unwrap().contains(&json!(wanted)));
        assert_eq!(
            fs::read(dir.join("out").join(wanted)).unwrap(),
            fs::read(dir.join("skyllop").join(wanted)).unwrap(),
            "{wanted}"
        );
    }
    // Without the flag the fonts are named still (the pack has them), and nothing is copied.
    // (An export leaves the exported world file open: the project is opened again.)
    ok(&mut h, "project.open", json!({"path": "skyllop"}));
    let plain = ok(
        &mut h,
        "project.export",
        json!({"path": "bare/climb.gamecraft"}),
    );
    assert_eq!(plain["fonts"], with["fonts"], "{plain}");
    assert!(!dir.join("bare/assets").exists());
}

/// A project without fonts: an export names none.
#[test]
fn an_export_of_a_project_without_fonts_names_none() {
    let dir = TempDir::new("fonts-export-demo");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let plain = ok(&mut h, "project.export", json!({"path": "yard.gamecraft"}));
    assert_eq!(plain["fonts"], Value::Null, "{plain}");
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["fonts"], json!([]), "{info}");
}
