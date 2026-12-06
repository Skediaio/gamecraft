//! A pack's `markings.json`: its kinds, read and checked, and the project's catalog.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::{MarkingCatalog, Project};

use crate::common;
use common::{pack, packs};

const CATALOG: &str = r#"{
  "markings": [
    {"id": "zebra", "name": "Zebra crossing", "width_m": 0.5, "offset_from": "left", "offset_m": 0.6},
    {"id": "centre", "color": [0.85, 0.7, 0.1], "pattern": {"dash_m": 3.0, "gap_m": 6.0}, "wear": {"strength": 0.3, "scale_m": 2.0}},
    {"id": "arrow", "image": "markings/arrow.png", "width_m": 1.2, "length_m": 3.0, "stop_m": 1.5}
  ]
}"#;

fn source(id: &str, catalog: Option<&str>) -> gamecraft_project::PackSource {
    let manifest = format!(r#"{{"gamecraft_pack":1,"id":"{id}","worlds":["w"]}}"#);
    let mut source = pack(
        id,
        &[
            ("pack.json", manifest.as_str()),
            ("worlds/w/world.json", r#"{"gamecraft_world":1}"#),
        ],
    );
    if let Some(text) = catalog {
        source.files.insert("markings.json".into(), text.into());
    }
    source
}

fn load(
    sources: Vec<(&str, gamecraft_project::PackSource)>,
) -> Result<Project, gamecraft_project::ProjectError> {
    Project::load("game", &packs(sources), None).map(|(project, _)| project)
}

#[test]
fn a_catalog_reads_its_kinds_and_round_trips() {
    let catalog = MarkingCatalog::parse(CATALOG, "markings.json").unwrap();
    assert_eq!(catalog.markings.len(), 3);
    let zebra = catalog.kind("zebra").unwrap();
    assert_eq!(zebra.name, "Zebra crossing");
    assert_eq!((zebra.width_m, zebra.offset_m), (0.5, 0.6));
    assert_eq!(zebra.offset_from, gamecraft_world::MarkingFrom::Left);
    let centre = catalog.kind("centre").unwrap();
    assert_eq!(centre.color, [0.85, 0.7, 0.1]);
    assert_eq!(
        centre.pattern,
        Some(gamecraft_world::MarkingPattern {
            dash_m: 3.0,
            gap_m: 6.0
        })
    );
    let arrow = catalog.kind("arrow").unwrap();
    assert_eq!(arrow.image.as_deref(), Some("markings/arrow.png"));
    assert_eq!(arrow.stop_m, 1.5);
    assert!(
        catalog.kind("edge-left").is_none(),
        "only what the pack lists"
    );
    // Written back, the same catalog.
    let written = serde_json::to_string_pretty(&catalog).unwrap();
    assert_eq!(
        MarkingCatalog::parse(&written, "markings.json").unwrap(),
        catalog
    );
    // An empty file is an empty catalog.
    assert_eq!(
        MarkingCatalog::parse("{}", "markings.json").unwrap(),
        MarkingCatalog::default()
    );
}

#[test]
fn a_bad_kind_is_refused_by_its_place_and_field() {
    for (text, needles) in [
        (
            r#"{"markings": [{"id": "wide", "width_m": 5.0}]}"#,
            vec!["markings.json", "markings[0]", "width_m"],
        ),
        (
            r#"{"markings": [{"id": "a"}, {"id": "a"}]}"#,
            vec!["markings[1].id", "duplicated"],
        ),
        (
            r#"{"markings": [{"id": "no image", "image": "x.png"}]}"#,
            vec!["markings[0]", "id"],
        ),
        (
            r#"{"markings": [{"id": "odd", "colour": [1, 1, 1]}]}"#,
            vec!["markings.json", "colour"],
        ),
        (
            r#"{"markings": [{"id": "dash", "pattern": {"dash_m": 0.0, "gap_m": 1.0}}]}"#,
            vec!["markings[0]", "dash_m"],
        ),
        (
            r#"{"markings": [{"id": "far", "image": "../outside.png"}]}"#,
            vec!["markings[0]", "image"],
        ),
    ] {
        let error = MarkingCatalog::parse(text, "markings.json")
            .unwrap_err()
            .to_string();
        for needle in needles {
            assert!(error.contains(needle), "{text}: {error}");
        }
    }
    // A version this engine does not read is refused as that, not as an unknown field.
    let error = MarkingCatalog::parse(r#"{"gamecraft_markings": 2}"#, "markings.json")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("markings.json") && error.contains("version") && error.contains('2'),
        "{error}"
    );
    assert_eq!(
        MarkingCatalog::parse(r#"{"gamecraft_markings": 1}"#, "markings.json").unwrap(),
        MarkingCatalog::default()
    );
    // Not JSON at all.
    let error = MarkingCatalog::parse("[1, 2]", "markings.json")
        .unwrap_err()
        .to_string();
    assert!(error.contains("markings.json"), "{error}");
    // Too many kinds.
    let many: Vec<String> = (0..300).map(|i| format!(r#"{{"id": "k{i}"}}"#)).collect();
    let error = MarkingCatalog::parse(
        &format!(r#"{{"markings": [{}]}}"#, many.join(",")),
        "markings.json",
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("more than"), "{error}");
}

#[test]
fn a_pack_s_markings_are_the_project_s_catalog_over_the_engine_s() {
    let project = load(vec![("game", source("game", Some(CATALOG)))]).unwrap();
    let pack = &project.packs()[0];
    assert_eq!(pack.marking_catalog.markings.len(), 3);
    assert!(pack.marking_kind("zebra").is_some());
    assert!(
        pack.marking_kind("edge-left").is_none(),
        "a pack lists its own kinds only"
    );
    // The project's catalog is the packs', in load order; the engine's kinds stand behind it.
    let catalog = project.marking_catalog();
    assert_eq!(catalog.len(), 3);
    assert_eq!(
        project.marking_kind("zebra").unwrap().name,
        "Zebra crossing"
    );
    assert_eq!(
        project.marking_kind("centre").unwrap().color,
        [0.85, 0.7, 0.1]
    );
    let edge = project.marking_kind("edge-left").unwrap();
    assert_eq!(edge, gamecraft_world::default_marking_kinds()[3]);
    assert!(project.marking_kind("nope").is_none());
    // A second pack replaces `centre` again and adds one; the first pack's others stay.
    let over = r#"{"markings": [{"id": "centre", "color": [1.0, 1.0, 1.0]}, {"id": "bus", "color": [0.9, 0.3, 0.1]}]}"#;
    // The root pack is layered over its dependency, so its kinds stand over the addon's.
    let mut root = source("game", Some(over));
    root.files.insert(
        "pack.json".into(),
        r#"{"gamecraft_pack":1,"id":"game","depends":[{"id":"addon"}],"worlds":["w"]}"#.into(),
    );
    let project = load(vec![
        ("addon", source("addon", Some(CATALOG))),
        ("game", root),
    ])
    .unwrap();
    assert_eq!(project.packs().len(), 2);
    assert_eq!(project.marking_catalog().len(), 4);
    assert_eq!(
        project.marking_kind("centre").unwrap().color,
        [1.0, 1.0, 1.0]
    );
    assert!(project.marking_kind("bus").is_some());
    assert_eq!(
        project.marking_kind("zebra").unwrap().name,
        "Zebra crossing"
    );
    // Without the file a pack has no kinds.
    let project = load(vec![("game", source("game", None))]).unwrap();
    assert_eq!(
        project.packs()[0].marking_catalog,
        MarkingCatalog::default()
    );
    assert!(project.marking_catalog().is_empty());
    assert!(project.marking_kind("centre").is_some(), "the engine's own");
}
