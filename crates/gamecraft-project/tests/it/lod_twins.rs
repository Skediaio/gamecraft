//! A name with one level: a node (or a mesh) named `<object>_LOD<k>` whose object has no other
//! level in the file is drawn at level `k` alone and nothing of it at the other levels, as a
//! LOD group of Unity or Unreal draws only the renderers of its own level; it does not fall
//! back to a finer level. A model without a `_LOD` name, and geometry without a level in its
//! name, are as before; a set of levels that skips a number keeps its order of numbers. Read
//! by `inspect` (the levels, their triangles, the box, the collider, the warnings) and by the
//! one walk the renderer shares (`lod::plan`, `lod::walk`), with hidden nodes too. The models
//! are built in the test (`common/gltf.rs`): meshes of unit cubes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_project::lod::{self, LodDistances, LodSource};
use gamecraft_project::model::{open, split_glb};
use serde_json::json;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

/// What the walk draws of `model`, sorted by node: the node, the mesh it shows and the mask
/// of the levels that draw it (bit `k` is level `k`; 3 is both levels of a model of two).
fn walk_masks(model: &Model, hidden: &[&str]) -> Vec<(usize, usize, u8)> {
    let bytes = model.glb();
    let (doc, _) = open(&bytes).unwrap();
    let mut plan = lod::plan(&doc, split_glb(&bytes).unwrap().0);
    let names: Vec<String> = hidden.iter().map(|n| n.to_string()).collect();
    plan.hide(&doc, &names);
    let mut out: Vec<(usize, usize, u8)> = Vec::new();
    for visit in lod::walk(&doc, &plan).unwrap() {
        let Some(node) = doc.nodes().nth(visit.node) else {
            continue;
        };
        let Some(mesh) = node.mesh() else {
            continue;
        };
        if mesh.primitives().count() > 1 {
            panic!("the test's meshes have one primitive");
        }
        out.push((visit.node, mesh.index(), visit.drawn_at));
    }
    out.sort_by_key(|(node, _, _)| *node);
    out
}

/// [`walk_masks`] by name: a node without a name goes by its mesh's.
fn masks(model: &Model, hidden: &[&str]) -> Vec<(String, u8)> {
    let bytes = model.glb();
    let (doc, _) = open(&bytes).unwrap();
    walk_masks(model, hidden)
        .into_iter()
        .map(|(index, _, mask)| {
            let node = doc.nodes().nth(index).unwrap();
            let name = node
                .name()
                .filter(|n| !n.is_empty())
                .or_else(|| node.mesh().and_then(|m| m.name()))
                .unwrap_or_default();
            (name.to_string(), mask)
        })
        .collect()
}

/// The levels `k` of `mask`, lowest first.
fn levels_of(mask: u8) -> Vec<usize> {
    lod::levels_of(mask).collect()
}

/// A building as an exporter writes it before every object has its coarser levels: a body
/// named with its finest level and no other, a roof of two levels and a slab of no level.
fn building() -> Model {
    Model::new(
        &[Mesh(3), Mesh(1), Mesh(1), Mesh(1)],
        vec![
            Node::new("Body_LOD0", Some(0)),
            Node::new("Roof_LOD0", Some(1)),
            Node::new("Roof_LOD1", Some(2)),
            Node::new("Slab", Some(3)),
        ],
        &[0, 1, 2, 3],
    )
}

#[test]
fn a_name_with_one_level_is_drawn_at_that_level_and_at_no_other() {
    let model = building();
    let s = model.inspect().unwrap();
    // The body at level 0 only; the roof's levels each at their own; the slab at both.
    assert_eq!(
        masks(&model, &[]),
        vec![
            ("Body_LOD0".to_string(), 0b01),
            ("Roof_LOD0".to_string(), 0b01),
            ("Roof_LOD1".to_string(), 0b10),
            ("Slab".to_string(), 0b11),
        ],
        "{s:?}"
    );
    // Level 0 draws the body, the roof's finest level and the slab; level 1 the roof's coarse
    // level and the slab: no body.
    assert_eq!(
        (
            s.lod.levels,
            s.lod.drawn.clone(),
            s.lod.triangles.clone(),
            s.triangles
        ),
        (2, vec![0, 1], vec![36 + 12 + 12, 12 + 12], 60),
        "{s:?}"
    );
    assert_eq!(s.lod_source, Some(LodSource::Names));
    // The box and the size are the finest level's, as before: the body is in it.
    assert_eq!(
        (s.bounds.min, s.bounds.max),
        ([0.0, 0.0, 0.0], [3.0, 1.0, 1.0])
    );
    assert!(close(s.size_m(), 11f64.sqrt()), "{}", s.size_m());
    // One box per mesh of the finest level: the body, the roof's finest level and the slab.
    assert_eq!(s.collider.parts.len(), 3, "{:?}", s.collider);
    assert_eq!(s.collider.note, None, "{:?}", s.collider);
    // Said once, with what to do about it.
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    let warning = &s.lod.warnings[0];
    for part in [
        "`Body` has `_LOD0` only",
        "drawn at level 0",
        "nothing of it at level 1",
        "give it the levels it lacks (nodes named `Body_LOD1`)",
        "drop `_LOD0` from its name to draw it at every level",
    ] {
        assert!(warning.contains(part), "{part:?} not in {warning}");
    }
    // The levels end as a model of two levels does.
    let (d, notes) = LodDistances::resolve(s.lod.levels, s.size_m(), None, None);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(s.lod.drawn_ends(&d.ends_m()), d.ends_m());
}

#[test]
fn a_model_of_names_with_one_finest_level_only_is_as_a_model_without_levels() {
    // Every object named with a level, and only its finest: one level, drawn as a model
    // without levels is, and nothing to warn about.
    let model = Model::new(
        &[Mesh(1), Mesh(2)],
        vec![Node::new("A_LOD0", Some(0)), Node::new("B_LOD0", Some(1))],
        &[0, 1],
    );
    let s = model.inspect().unwrap();
    assert_eq!(
        masks(&model, &[]),
        vec![("A_LOD0".to_string(), 1), ("B_LOD0".to_string(), 1)]
    );
    assert_eq!(
        (s.lod.levels, s.lod.triangles.clone(), s.triangles),
        (1, vec![36], 36)
    );
    assert!(s.lod_source.is_none() && s.lod.warnings.is_empty(), "{s:?}");
    let plain = Model::new(
        &[Mesh(1), Mesh(2)],
        vec![Node::new("A", Some(0)), Node::new("B", Some(1))],
        &[0, 1],
    );
    let p = plain.inspect().unwrap();
    assert_eq!((s.lod, s.bounds, s.collider), (p.lod, p.bounds, p.collider));
}

#[test]
fn every_node_of_a_lone_name_is_drawn_where_it_stands_and_it_is_said_once() {
    // Two bolts named alike, ten and twenty metres along, beside a roof of two levels: each
    // bolt at level 0 only, each where it stands (not moved to the other's place, as the
    // coarser levels of a group are).
    let model = Model::new(
        &[Mesh(1), Mesh(1), Mesh(1)],
        vec![
            Node::new("Bolt_LOD0", Some(0)).at(10.0, 0.0, 0.0),
            Node::new("Roof_LOD0", Some(1)),
            Node::new("Roof_LOD1", Some(2)),
            Node::new("Bolt_LOD0", Some(0)).at(20.0, 0.0, 0.0),
        ],
        &[0, 1, 2, 3],
    );
    let s = model.inspect().unwrap();
    assert_eq!(
        masks(&model, &[]),
        vec![
            ("Bolt_LOD0".to_string(), 0b01),
            ("Roof_LOD0".to_string(), 0b01),
            ("Roof_LOD1".to_string(), 0b10),
            ("Bolt_LOD0".to_string(), 0b01),
        ],
        "{s:?}"
    );
    assert_eq!(
        (s.lod.levels, s.lod.triangles.clone()),
        (2, vec![36, 12]),
        "{s:?}"
    );
    assert_eq!(
        (s.bounds.min, s.bounds.max),
        ([0.0, 0.0, 0.0], [21.0, 1.0, 1.0])
    );
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].starts_with("`Bolt` has `_LOD0` only"),
        "{:?}",
        s.lod.warnings
    );
}

#[test]
fn a_name_on_the_mesh_counts_and_what_lies_below_a_lone_node_follows_its_level() {
    // The level on the mesh of a node without a name; a nut under the lone node follows its
    // level; a screw beside it, of no level, is drawn at every level.
    let mut model = Model::new(
        &[Mesh(2), Mesh(1), Mesh(1)],
        vec![
            Node::new("", Some(0)).children(&[1]),
            Node::new("Nut", Some(1)),
            Node::new("Screw", Some(2)),
        ],
        &[0, 2],
    );
    model.mesh_names = vec!["Thing_LOD1".to_string()];
    let s = model.inspect().unwrap();
    assert_eq!(
        masks(&model, &[]),
        vec![
            ("Thing_LOD1".to_string(), 0b10),
            ("Nut".to_string(), 0b10),
            ("Screw".to_string(), 0b11),
        ],
        "{s:?}"
    );
    // Two levels: the screw up close; from the first change on the thing, its nut and the
    // screw.
    assert_eq!(
        (s.lod.levels, s.lod.drawn.clone(), s.lod.triangles.clone()),
        (2, vec![0, 1], vec![12, 48]),
        "{s:?}"
    );
    assert_eq!(
        (s.bounds.min, s.bounds.max),
        ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])
    );
    // The thing is not a collision part: the box of the screw alone is.
    assert_eq!(s.collider.parts.len(), 1, "{:?}", s.collider);
    assert_eq!(s.lod.warnings.len(), 2, "{:?}", s.lod.warnings);
    assert!(
        s.lod
            .warnings
            .iter()
            .any(|w| w.contains("`Thing` has `_LOD1` only")
                && w.contains("nothing of it at level 0")
                && w.contains("give it the levels it lacks (nodes named `Thing_LOD0`)")),
        "{:?}",
        s.lod.warnings
    );
}

#[test]
fn a_lone_coarse_level_is_a_level_of_the_model_and_is_drawn_there_only() {
    // `Thing_LOD2` beside a roof of two levels: the model has three levels; the thing from the
    // second change on, the roof's coarse level from the first to the end.
    let model = Model::new(
        &[Mesh(1), Mesh(1), Mesh(3)],
        vec![
            Node::new("Roof_LOD0", Some(0)),
            Node::new("Roof_LOD1", Some(1)),
            Node::new("Thing_LOD2", Some(2)),
        ],
        &[0, 1, 2],
    );
    let s = model.inspect().unwrap();
    assert_eq!(
        masks(&model, &[]),
        vec![
            ("Roof_LOD0".to_string(), 0b001),
            ("Roof_LOD1".to_string(), 0b110),
            ("Thing_LOD2".to_string(), 0b100),
        ],
        "{s:?}"
    );
    assert_eq!(
        (s.lod.levels, s.lod.drawn.clone(), s.lod.triangles.clone()),
        (3, vec![0, 1, 2], vec![12, 12, 48]),
        "{s:?}"
    );
    assert_eq!(s.lod.warnings.len(), 2, "{:?}", s.lod.warnings);
    let lone = s
        .lod
        .warnings
        .iter()
        .find(|w| w.contains("`Thing` has `_LOD2` only"))
        .unwrap();
    assert!(
        lone.contains("nothing of it at levels 0 and 1")
            && lone
                .contains("give it the levels it lacks (nodes named `Thing_LOD0`, `Thing_LOD1`)"),
        "{lone}"
    );
    assert!(
        s.lod
            .warnings
            .iter()
            .any(|w| w.contains("level 2 has more triangles (48) than level 1 (12)")),
        "{:?}",
        s.lod.warnings
    );
    // Alone in a model: the model has two levels, and the first has no geometry. It is left
    // out, and the level after it starts where it would have: the thing is drawn as a model
    // of one level is, to the same draw distance.
    let alone = Model::new(&[Mesh(2)], vec![Node::new("Thing_LOD1", Some(0))], &[0]);
    let s = alone.inspect().unwrap();
    assert_eq!(
        (
            s.lod.levels,
            s.lod.drawn.clone(),
            s.lod.triangles.clone(),
            s.triangles
        ),
        (2, vec![1], vec![24], 24),
        "{s:?}"
    );
    assert_eq!(
        (s.bounds.min, s.bounds.max),
        ([0.0, 0.0, 0.0], [2.0, 1.0, 1.0])
    );
    assert_eq!(s.lod_source, Some(LodSource::Names));
    let (d, notes) = LodDistances::resolve(2, s.size_m(), None, None);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(s.lod.drawn_ends(&d.ends_m()), vec![d.draw_m]);
    let one = LodDistances::resolve(1, s.size_m(), None, None).0;
    assert_eq!(d.draw_m, one.draw_m, "drawn as far as a model of one level");
    let text = s.lod.warnings.join("\n");
    assert!(
        text.contains("`Thing` has `_LOD1` only")
            && text.contains("nothing of it at level 0")
            && text.contains(
                "level 0 has no geometry and is left out; the level after it starts where it \
                 would have"
            ),
        "{text}"
    );
    assert_eq!(s.lod.warnings.len(), 2, "{text}");
}

#[test]
fn a_lone_level_past_the_eighth_is_not_drawn_and_is_said() {
    let model = Model::new(
        &[Mesh(1), Mesh(1)],
        vec![Node::new("Slab", Some(0)), Node::new("Thing_LOD8", Some(1))],
        &[0, 1],
    );
    let s = model.inspect().unwrap();
    assert_eq!(masks(&model, &[]), vec![("Slab".to_string(), 1)], "{s:?}");
    assert_eq!(
        (s.lod.levels, s.lod.triangles.clone()),
        (1, vec![12]),
        "{s:?}"
    );
    assert_eq!((s.lod_source, s.bounds.max), (None, [1.0, 1.0, 1.0]));
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("`Thing` has `_LOD8` only")
            && s.lod.warnings[0].contains("8 levels")
            && s.lod.warnings[0].contains("not drawn"),
        "{:?}",
        s.lod.warnings
    );
}

#[test]
fn a_lone_name_outside_the_scene_is_ignored_and_is_said() {
    // `Thing_LOD2` left out of the scene beside a roof of two levels: the model keeps its two
    // levels, the thing is never drawn, and it is said.
    let model = Model::new(
        &[Mesh(1), Mesh(1), Mesh(1)],
        vec![
            Node::new("Roof_LOD0", Some(0)),
            Node::new("Roof_LOD1", Some(1)),
            Node::new("Thing_LOD2", Some(2)),
        ],
        &[0, 1],
    );
    let s = model.inspect().unwrap();
    assert_eq!(
        (s.lod.levels, s.lod.triangles.clone()),
        (2, vec![12, 12]),
        "{s:?}"
    );
    assert_eq!(
        s.lod.warnings,
        vec!["`Thing` has `_LOD2` only and no node of it is in the scene, so it is never drawn"]
    );
    assert_eq!(masks(&model, &[]).len(), 2);
}

#[test]
fn a_set_that_skips_a_level_keeps_the_order_of_its_numbers_beside_the_rule() {
    // `Thing_LOD0` and `Thing_LOD2` beside a tower of three levels, and a body with one level:
    // three levels. The thing's coarse level is the second of its set, from the first change
    // on, as before; the body is at level 1 alone.
    let model = Model::new(
        &[Mesh(3), Mesh(1)],
        vec![
            Node::new("Thing_LOD0", Some(0)),
            Node::new("Thing_LOD2", Some(1)),
            Node::new("Tower_LOD0", Some(0)),
            Node::new("Tower_LOD1", Some(1)),
            Node::new("Tower_LOD2", Some(1)),
            Node::new("Body_LOD1", Some(1)),
        ],
        &[0, 1, 2, 3, 4, 5],
    );
    let s = model.inspect().unwrap();
    assert_eq!(
        masks(&model, &[]),
        vec![
            ("Thing_LOD0".to_string(), 0b001),
            ("Thing_LOD2".to_string(), 0b110),
            ("Tower_LOD0".to_string(), 0b001),
            ("Tower_LOD1".to_string(), 0b010),
            ("Tower_LOD2".to_string(), 0b100),
            ("Body_LOD1".to_string(), 0b010),
        ],
        "{s:?}"
    );
    assert_eq!(
        (s.lod.levels, s.lod.drawn.clone(), s.lod.triangles.clone()),
        (3, vec![0, 1, 2], vec![72, 36, 24]),
        "{s:?}"
    );
    let text = s.lod.warnings.join("\n");
    assert!(
        text.contains(
            "`Thing` has no level between _LOD0 and _LOD2; the levels are drawn in \
                       the order of their numbers"
        ),
        "{text}"
    );
    assert!(
        text.contains("`Body` has `_LOD1` only")
            && text.contains("nothing of it at levels 0 and 2"),
        "{text}"
    );
    assert_eq!(s.lod.warnings.len(), 2, "{text}");
}

#[test]
fn a_lone_name_beside_a_group_of_the_extension_makes_a_mixed_model() {
    let mut high = Node::new("High", Some(0));
    high.extensions = json!({"MSFT_lod": {"ids": [2]}});
    let model = Model::new(
        &[Mesh(1), Mesh(2), Mesh(1)],
        vec![
            high,
            Node::new("Bolt_LOD0", Some(1)),
            Node::new("Low", Some(2)),
        ],
        &[0, 1],
    );
    let s = model.inspect().unwrap();
    assert_eq!(
        (s.lod.levels, s.lod.triangles.clone()),
        (2, vec![36, 12]),
        "{s:?}"
    );
    assert_eq!(s.lod_source, Some(LodSource::Mixed));
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].contains("`Bolt` has `_LOD0` only"),
        "{:?}",
        s.lod.warnings
    );
}

#[test]
fn many_objects_with_one_level_are_said_in_one_sentence() {
    // Objects with their finest level only, beside a roof of two levels: up to ten are said
    // one by one; more are one sentence that names the first ten and counts the rest, since a
    // build says every warning of a model it draws, and a large building has hundreds.
    let model = |count: usize| {
        let mut meshes = vec![Mesh(1), Mesh(1)];
        let mut nodes = vec![
            Node::new("Roof_LOD0", Some(0)),
            Node::new("Roof_LOD1", Some(1)),
        ];
        let mut roots = vec![0, 1];
        for i in 0..count {
            meshes.push(Mesh(1));
            nodes.push(Node::new(&format!("Part{i:02}_LOD0"), Some(2 + i)));
            roots.push(2 + i);
        }
        Model::new(&meshes, nodes, &roots).inspect().unwrap()
    };
    let s = model(10);
    assert_eq!(s.lod.warnings.len(), 10, "{:?}", s.lod.warnings);
    assert!(s.lod.warnings[9].starts_with("`Part09` has `_LOD0` only"));
    let s = model(11);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    let warning = &s.lod.warnings[0];
    for part in [
        "`Part00`, `Part01`, `Part02`",
        "`Part09` and 1 more object have `_LOD0` only",
        "so each is drawn at level 0 and nothing of them at level 1",
        "give each the levels it lacks (nodes named `<object>_LOD1`)",
    ] {
        assert!(warning.contains(part), "{part:?} not in {warning}");
    }
    assert!(
        warning.ends_with("drop `_LOD0` from their names to draw them at every level"),
        "{warning}"
    );
    // The levels and the triangles are as with ten sentences: the parts at level 0 only.
    assert_eq!(
        (s.lod.levels, s.lod.triangles.clone()),
        (2, vec![12 + 11 * 12, 12])
    );
}

#[test]
fn a_hidden_name_hides_a_lone_level_too_at_every_level() {
    // The building with a socket on its body. A mount that hides the body hides the node at
    // every level, as few as it draws; one that hides the roof leaves the body at level 0 and
    // nothing of the roof at any level.
    let mut socket = Node::new("socket_top", None).at(1.5, 1.0, 0.0);
    socket.extras = json!({"gamecraft": {"hides": ["Roof"]}});
    let mut model = building();
    model.nodes.push(socket);
    model.roots.push(4);
    let all = masks(&model, &[]);
    assert_eq!(all.len(), 4, "{all:?}");
    assert_eq!(levels_of(all[3].1), vec![0, 1]);
    let no_roof = masks(&model, &["Roof"]);
    assert_eq!(
        no_roof,
        vec![("Body_LOD0".to_string(), 0b01), ("Slab".to_string(), 0b11)],
        "{no_roof:?}"
    );
    let no_body = masks(&model, &["Body"]);
    assert_eq!(
        no_body,
        vec![
            ("Roof_LOD0".to_string(), 0b01),
            ("Roof_LOD1".to_string(), 0b10),
            ("Slab".to_string(), 0b11)
        ],
        "{no_body:?}"
    );
    // A name no node has hides nothing.
    assert_eq!(masks(&model, &["Nothing"]), all);
    // The same through the host's reading of the socket: the roof is what a mount hides.
    let s = model.inspect().unwrap();
    assert_eq!(s.sockets["top"].hides, ["Roof"], "{:?}", s.sockets);
}

/// The walk gives each mesh its levels; the host counts the same triangles per level.
#[test]
fn the_host_and_the_walk_agree_on_what_each_level_draws() {
    let mut with_a_lone = building();
    with_a_lone.nodes.push(Node::new("Door_LOD1", Some(1)));
    with_a_lone.roots.push(4);
    for model in [building(), with_a_lone, three_levels_with_a_lone()] {
        let s = model.inspect().unwrap();
        let mut per_level = vec![0u64; s.lod.levels];
        for (_, mesh, mask) in walk_masks(&model, &[]) {
            let Mesh(cubes) = model.meshes[mesh];
            for k in levels_of(mask) {
                per_level[k] += 12 * cubes as u64;
            }
        }
        let counted: Vec<u64> = s.lod.drawn.iter().map(|&k| per_level[k]).collect();
        assert_eq!(counted, s.lod.triangles, "{s:?} {per_level:?}");
    }
}

/// A model of three levels with a name of one level in the middle: for the agreement check.
fn three_levels_with_a_lone() -> Model {
    Model::new(
        &[Mesh(2), Mesh(1), Mesh(1)],
        vec![
            Node::new("Roof_LOD0", Some(0)),
            Node::new("Roof_LOD1", Some(1)),
            Node::new("Roof_LOD2", Some(2)),
            Node::new("Body_LOD1", Some(1)),
            Node::new("Slab", Some(2)),
        ],
        &[0, 1, 2, 3, 4],
    )
}
