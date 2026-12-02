//! Separable parts of a launcher: the held part states (`launcher.parts`), what it ejects and
//! drops (`launcher.ejects`, `launcher.drops`), and the named nodes of a model the host
//! measures for them (`World::set_model_nodes`).

use crate::{
    Component, Drops, Ejects, EntityDraft, Launcher, NodeBounds, NodePart, Part, Parts,
    SelectorPart, World,
};
use serde_json::json;
use std::collections::BTreeMap;

fn states(pairs: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    pairs
        .iter()
        .map(|(state, clip)| ((*state).to_string(), clip.map(str::to_string)))
        .collect()
}

/// What a launcher declares of one separable thing: boxed in the document, or nothing.
type Declared<T> = Option<Box<T>>;

/// A world with one entity, `Turret`, whose launcher declares what is given; the document's
/// error when what it declares is broken.
fn armed(
    parts: Declared<Parts>,
    ejects: Declared<Ejects>,
    drops: Declared<Drops>,
) -> Result<World, crate::WorldError> {
    let mut world = World::new("Parts", 7);
    world.add_entity(EntityDraft {
        name: "Turret".into(),
        components: vec![Component::Launcher(Launcher {
            parts,
            ejects,
            drops,
            ..Launcher::default()
        })],
        ..EntityDraft::default()
    })?;
    Ok(world)
}

/// The document's text without whitespace, for a substring of its compact shape.
fn tight(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The example of the docs: a cover, a bolt and a selector held, a case ejected and a
/// magazine dropped.
fn example() -> (Declared<Parts>, Declared<Ejects>, Declared<Drops>) {
    (
        Some(Box::new(Parts {
            cover: Some(Part {
                node: "port_cover".into(),
                states: states(&[("open", Some("cover_open"))]),
            }),
            bolt: Some(Part {
                node: "bolt_carrier".into(),
                states: states(&[("back", Some("bolt_back"))]),
            }),
            selector: Some(SelectorPart {
                node: "selector".into(),
                at_start: "semi".into(),
                states: states(&[
                    ("semi", Some("selector_semi")),
                    ("auto", Some("selector_auto")),
                ]),
            }),
        })),
        Some(Box::new(Ejects {
            node: "case".into(),
            socket: "eject_port".into(),
            speed_mps: 6.0,
            spread_deg: 8.0,
            spin_rps: 12.0,
            mass_kg: 0.008,
            life_s: 20.0,
        })),
        Some(Box::new(Drops {
            node: "magazine".into(),
            on: "reload_empty".into(),
            socket: "magazine_well".into(),
            mass_kg: 0.25,
            life_s: 30.0,
        })),
    )
}

#[test]
fn a_launcher_without_parts_is_written_as_it_always_was() {
    let plain = armed(None, None, None).unwrap();
    let text = plain.to_json().unwrap();
    assert!(!text.contains("parts"), "{text}");
    assert!(!text.contains("ejects"), "{text}");
    assert!(!text.contains("drops"), "{text}");
    let l: Launcher = serde_json::from_str("{}").unwrap();
    assert!(l.parts.is_none() && l.ejects.is_none() && l.drops.is_none());
}

#[test]
fn parts_ejects_and_drops_round_trip_and_are_written_only_when_set() {
    let (parts, ejects, drops) = example();
    let world = armed(parts.clone(), ejects.clone(), drops.clone()).unwrap();
    let text = world.to_json().unwrap();
    let compact = tight(&text);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let launcher = &value["entities"][0]["components"][0];
    assert_eq!(
        launcher["parts"],
        serde_json::to_value(parts.clone()).unwrap()
    );
    assert_eq!(
        launcher["ejects"],
        serde_json::to_value(ejects.clone()).unwrap()
    );
    assert_eq!(
        launcher["drops"],
        serde_json::to_value(drops.clone()).unwrap()
    );
    // The names of the fields, as a pack writes them.
    assert!(
        compact
            .contains("\"cover\":{\"node\":\"port_cover\",\"states\":{\"open\":\"cover_open\"}}"),
        "{compact}"
    );
    assert!(compact.contains("\"at_start\":\"semi\""));
    assert!(compact.contains("\"ejects\":{\"node\":\"case\",\"socket\":\"eject_port\""));
    let back = World::from_json(&text).unwrap();
    let launcher = back
        .entity(back.entities().next().unwrap().id)
        .unwrap()
        .launcher()
        .unwrap();
    assert_eq!(launcher.parts, parts);
    assert_eq!(launcher.ejects, ejects);
    assert_eq!(launcher.drops, drops);
    // Defaults of the fields a pack may leave out.
    let e: Ejects = serde_json::from_value(json!({
        "node": "case", "socket": "eject_port", "mass_kg": 0.01, "life_s": 10
    }))
    .unwrap();
    assert_eq!((e.spread_deg, e.spin_rps), (0.0, 0.0));
    let d: Drops = serde_json::from_value(json!({
        "node": "magazine", "on": "reload_empty", "mass_kg": 0.2, "life_s": 10
    }))
    .unwrap();
    assert_eq!(d.socket, "magazine_well");
    // Only what is set is written: a state with no clip, a part with no states.
    let minimal = armed(
        Some(Box::new(Parts {
            cover: Some(Part {
                node: "dust_cover".into(),
                states: states(&[("open", None)]),
            }),
            bolt: None,
            selector: None,
        })),
        None,
        None,
    );
    let text = tight(&minimal.unwrap().to_json().unwrap());
    assert!(
        text.contains("\"cover\":{\"node\":\"dust_cover\",\"states\":{\"open\":null}}"),
        "{text}"
    );
    let none = armed(
        Some(Box::new(Parts {
            cover: Some(Part {
                node: "dust_cover".into(),
                states: BTreeMap::new(),
            }),
            bolt: None,
            selector: None,
        })),
        None,
        None,
    );
    assert!(
        tight(&none.unwrap().to_json().unwrap()).contains("\"cover\":{\"node\":\"dust_cover\"}")
    );
}

#[test]
fn a_broken_declaration_names_its_field() {
    let check = |parts, ejects, drops| armed(parts, ejects, drops).map(|_| ());
    let with = |parts, ejects, drops| check(parts, ejects, drops).unwrap_err().to_string();
    let (parts, ejects, drops) = example();
    assert!(check(parts.clone(), ejects.clone(), drops.clone()).is_ok());
    // The node is named by its base name, never by a level of detail.
    let bad = |node: &str| {
        let mut p = parts.clone().unwrap();
        p.cover.as_mut().unwrap().node = node.into();
        with(Some(p), ejects.clone(), drops.clone())
    };
    for (node, why) in [
        ("", "launcher.parts.cover.node"),
        ("   ", "launcher.parts.cover.node"),
        ("port_cover_LOD0", "launcher.parts.cover.node"),
    ] {
        let e = bad(node);
        assert!(e.contains(why), "{node}: {e}");
    }
    let mut p = parts.clone().unwrap();
    p.cover.as_mut().unwrap().node = "dust_cover".into();
    assert!(check(Some(p), ejects.clone(), drops.clone()).is_ok());
    // A selector starts in a state it has.
    let mut p = parts.clone().unwrap();
    p.selector.as_mut().unwrap().at_start = "burst".into();
    let e = with(Some(p), ejects.clone(), drops.clone());
    assert!(e.contains("launcher.parts.selector.at_start"), "{e}");
    assert!(e.contains("semi") && e.contains("auto"), "{e}");
    // A state's name and a clip's name.
    let mut p = parts.clone().unwrap();
    p.cover.as_mut().unwrap().states = states(&[("", None)]);
    let e = with(Some(p), ejects.clone(), drops.clone());
    assert!(e.contains("launcher.parts.cover.states"), "{e}");
    let mut p = parts.clone().unwrap();
    p.bolt.as_mut().unwrap().states = states(&[("back", Some(""))]);
    let e = with(Some(p), ejects.clone(), drops.clone());
    assert!(e.contains("launcher.parts.bolt.states.back"), "{e}");
    // The ejected part's numbers.
    for (field, value, needle) in [
        ("speed_mps", json!(-1.0), "launcher.ejects.speed_mps"),
        ("speed_mps", json!(101.0), "launcher.ejects.speed_mps"),
        ("spread_deg", json!(91.0), "launcher.ejects.spread_deg"),
        ("spin_rps", json!((-5.0)), "launcher.ejects.spin_rps"),
        ("mass_kg", json!(0.0), "launcher.ejects.mass_kg"),
        ("life_s", json!(0.0), "launcher.ejects.life_s"),
        ("life_s", json!(601.0), "launcher.ejects.life_s"),
        ("socket", json!(""), "launcher.ejects.socket"),
        ("node", json!("case_LOD1"), "launcher.ejects.node"),
    ] {
        let mut v = serde_json::to_value(ejects.clone().unwrap()).unwrap();
        v[field] = value;
        let e: Ejects = serde_json::from_value(v).unwrap();
        let err = with(None, Some(Box::new(e)), drops.clone());
        assert!(err.contains(needle), "{field}: {err}");
    }
    assert!(check(None, ejects.clone(), drops.clone()).is_ok());
    // The dropped part: only the empty reload drops, and its socket is a plain name.
    let mut d = drops.clone().unwrap();
    d.on = "reload".into();
    let e = with(None, None, Some(d));
    assert!(e.contains("launcher.drops.on"), "{e}");
    assert!(e.contains("reload_empty"), "{e}");
    let mut d = drops.clone().unwrap();
    d.mass_kg = 1e10;
    let e = with(None, None, Some(d));
    assert!(e.contains("launcher.drops.mass_kg"), "{e}");
    // An unknown field is refused, naming it.
    let text = serde_json::to_string(&drops.clone())
        .unwrap()
        .replace("\"life_s\"", "\"life_sec\"");
    let e = serde_json::from_str::<Drops>(&text)
        .unwrap_err()
        .to_string();
    assert!(e.contains("life_sec") && e.contains("`life_s`"), "{e}");
    let text = serde_json::to_string(&ejects.clone())
        .unwrap()
        .replace("\"spin_rps\"", "\"spin\"");
    let e = serde_json::from_str::<Ejects>(&text)
        .unwrap_err()
        .to_string();
    assert!(e.contains("spin") && e.contains("spin_rps"), "{e}");
}

#[test]
fn a_launcher_lists_the_nodes_its_parts_name() {
    let (parts, ejects, drops) = example();
    let launcher = Launcher {
        parts,
        ejects: Some(ejects.unwrap()),
        drops: Some(drops.unwrap()),
        ..Launcher::default()
    };
    assert_eq!(
        launcher.part_nodes(),
        ["bolt_carrier", "case", "magazine", "port_cover", "selector"]
    );
    assert_eq!(Launcher::default().part_nodes(), Vec::<&str>::new());
    let e = launcher.ejects.clone().unwrap();
    assert_eq!(e.node, "case");
}

#[test]
fn the_named_nodes_are_handed_over_and_the_broken_ones_left_out() {
    let mut world = World::new("Nodes", 1);
    assert!(world.model_nodes("models/w.glb").is_none());
    let bounds = NodeBounds {
        min: [-0.01, -0.01, -0.02],
        max: [0.01, 0.01, 0.02],
    };
    assert!(bounds.is_valid());
    assert_eq!(bounds.center(), [0.0, 0.0, 0.0]);
    assert_eq!(bounds.half(), [0.01, 0.01, 0.02]);
    let identity = [0.0, 0.0, 0.0, 1.0];
    let case = NodePart {
        position: [0.0, 0.155, -0.10],
        rotation: identity,
        bounds: Some(bounds),
    };
    let port = NodePart {
        position: [0.02, 0.155, -0.10],
        rotation: identity,
        bounds: None,
    };
    assert!(
        case.is_valid() && port.is_valid(),
        "an empty node has no box"
    );
    let nan_box = NodeBounds {
        min: [0.0, 0.0, 0.0],
        max: [f64::NAN, 1.0, 1.0],
    };
    let flipped = NodeBounds {
        min: [1.0, 0.0, 0.0],
        max: [0.0, 1.0, 1.0],
    };
    assert!(!nan_box.is_valid() && !flipped.is_valid());
    let with = |bounds| NodePart {
        position: [0.0, 0.0, 0.0],
        rotation: identity,
        bounds: Some(bounds),
    };
    let turned_wrong = NodePart {
        position: [0.0, f64::INFINITY, 0.0],
        rotation: identity,
        bounds: None,
    };
    assert!(!with(nan_box).is_valid() && !with(flipped).is_valid() && !turned_wrong.is_valid());
    world.set_model_nodes(BTreeMap::from([
        (
            "models/w.glb".into(),
            BTreeMap::from([
                ("case".into(), case),
                ("case_LOD1".into(), with(nan_box)),
                ("magazine".into(), with(flipped)),
                ("eject_port".into(), port),
                ("sight".into(), turned_wrong),
            ]),
        ),
        ("models/none.glb".into(), BTreeMap::new()),
    ]));
    assert_eq!(
        world.model_nodes("models/w.glb"),
        Some(&BTreeMap::from([
            ("case".into(), case),
            ("eject_port".into(), port)
        ]))
    );
    assert!(world.model_nodes("models/none.glb").is_none());
    assert_eq!(world.all_model_nodes().len(), 1);
    // More nodes than the cap: none kept.
    let mut many = BTreeMap::new();
    for n in 0..=crate::MAX_MODEL_NODES {
        many.insert(format!("node{n}"), port);
    }
    world.set_model_nodes(BTreeMap::from([("models/big.glb".into(), many)]));
    assert!(world.model_nodes("models/big.glb").is_none());
    // Derived data: the document's text does not change.
    let before = armed(None, None, None).unwrap();
    let mut after = before.clone();
    after.set_model_nodes(BTreeMap::from([(
        "models/w.glb".into(),
        BTreeMap::from([("case".into(), case)]),
    )]));
    assert_eq!(before.to_json().unwrap(), after.to_json().unwrap());
}
