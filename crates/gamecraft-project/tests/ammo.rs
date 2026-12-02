//! Pack ammunition catalogs and prefab references.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{pack, packs};
use gamecraft_project::{AmmoCatalog, Project};
use serde_json::{Value, json};

const CATALOG: &str = r#"{
  "ammo": [
    {"id":"ball","name":"a round","calibre":"standard","meta":{ "z": [1, 2], "a": "notes" },"muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0},
    {"id":"tracer","name":"a tracer round","calibre":"standard","muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0,"tracer":{"color":[1.0,0.2,0.0],"ignite_m":10.0,"burnout_m":300.0}},
    {"id":"ap","name":"a penetrating round","calibre":"standard","muzzle_velocity_mps":800.0,"mass_kg":0.01,"ballistic_coefficient":200.0}
  ],
  "loadouts": {
    "mixed":{"loadout":[{"ammo":"ball","n":2},{"ammo":"ap","n":1}]},
    "alternating":{"pattern":[{"ammo":"ball","n":4},{"ammo":"tracer","n":1}]}
  }
}"#;

fn source(catalog: Option<&str>, prefab: Option<&str>) -> gamecraft_project::PackSource {
    let mut source = pack(
        "game",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack":1,"id":"game","worlds":["w"]}"#,
            ),
            ("worlds/w/world.json", r#"{"gamecraft_world":1}"#),
        ],
    );
    if let Some(text) = catalog {
        source.files.insert("ammo.json".into(), text.into());
    }
    if let Some(text) = prefab {
        source.files.insert("prefabs/item.json".into(), text.into());
    }
    source
}

fn load(
    source: gamecraft_project::PackSource,
) -> Result<(Project, gamecraft_world::World), gamecraft_project::ProjectError> {
    Project::load("game", &packs(vec![("game", source)]), None)
}

#[test]
fn catalog_round_trips_metadata_and_is_available_from_the_pack() {
    let catalog = AmmoCatalog::parse(CATALOG, "ammo.json").unwrap();
    assert_eq!(catalog.ammo.len(), 3);
    assert!(catalog.ammo("tracer").unwrap().tracer.is_some());
    let meta = r#"{ "z": [1, 2], "a": "notes" }"#;
    assert_eq!(
        catalog
            .ammo("ball")
            .unwrap()
            .meta
            .as_ref()
            .unwrap()
            .as_json(),
        meta
    );
    let written = serde_json::to_string(&catalog).unwrap();
    assert!(written.contains(meta), "{written}");
    assert_eq!(AmmoCatalog::parse(&written, "ammo.json").unwrap(), catalog);
    let (project, _) = load(source(Some(CATALOG), None)).unwrap();
    assert_eq!(project.packs()[0].ammo("ap").unwrap().id, "ap");
    assert!(project.packs()[0].ammo("missing").is_none());
    let (project, _) = load(source(None, None)).unwrap();
    assert!(project.packs()[0].ammo("ball").is_none());
}

#[test]
fn invalid_catalogs_name_the_field_and_value() {
    let base: Value = serde_json::from_str(CATALOG).unwrap();
    let mut cases = Vec::new();
    let mut bad = base.clone();
    bad["ammo"][1]["id"] = json!("ball");
    cases.push((bad, "id", "ball"));
    let mut bad = base.clone();
    bad["ammo"][0]["unexpected"] = json!(true);
    cases.push((bad, "unexpected", "unexpected"));
    let mut bad = base.clone();
    bad["ammo"][0]["meta"] = json!({"note": "x".repeat(4096)});
    cases.push((bad, "meta", "4096"));
    let mut bad = base.clone();
    bad["ammo"][0]["meta"] = json!(null);
    cases.push((bad, "meta", "object"));
    let mut bad = base.clone();
    bad["loadouts"]["mixed"]["loadout"][0]["ammo"] = json!("missing");
    cases.push((bad, "loadouts.mixed", "missing"));
    let mut bad = base.clone();
    bad["loadouts"]["mixed"]["pattern"] = json!([{"ammo":"ball","n":1}]);
    cases.push((bad, "loadouts.mixed", "pattern"));
    for (field, value) in [("name", json!("")), ("calibre", json!("x".repeat(33)))] {
        let mut bad = base.clone();
        bad["ammo"][0][field] = value;
        cases.push((bad, field, field));
    }
    for (bad, field, detail) in cases {
        let error = AmmoCatalog::parse(&bad.to_string(), "ammo.json")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("ammo.json") && error.contains(field) && error.contains(detail),
            "{error}"
        );
    }
    let mut bad = base;
    let round = bad["ammo"][0].clone();
    bad["ammo"] = json!(vec![round; 257]);
    let error = AmmoCatalog::parse(&bad.to_string(), "ammo.json")
        .unwrap_err()
        .to_string();
    assert!(error.contains("ammo") && error.contains("256"), "{error}");
}

#[test]
fn prefab_and_child_launchers_are_checked_against_their_pack() {
    for component in [
        r#""components":[{"type":"launcher","ammo":"missing"}]"#,
        r#""children":[{"components":[{"type":"launcher","pattern":[{"ammo":"missing","n":1}]}]}]"#,
    ] {
        let prefab = format!(r#"{{"id":"item",{component}}}"#);
        let error = load(source(Some(CATALOG), Some(&prefab)))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("item") && error.contains("missing"),
            "{error}"
        );
    }
    let prefab = r#"{"id":"item","components":[{"type":"launcher","ammo":"ball"}]}"#;
    load(source(Some(CATALOG), Some(prefab))).unwrap();
    let error = load(source(None, Some(prefab))).unwrap_err().to_string();
    assert!(error.contains("item") && error.contains("ball"), "{error}");
}
