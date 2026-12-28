//! A dressed body is read ahead, not on the frame (`docs/design/streaming.md`, *Reading off
//! the frame*): what a character's body and worn items are drawn without is a function of
//! their files ([`gamecraft_render::dressed_of`]), a thread reads the variants
//! ([`gamecraft_render::read_dressed_ahead`]) and a build only uploads them. Counted, with
//! the clock not looked at: the reads of a model for a variant a frame made itself, before
//! the card (every variant read on the frame, three for a vest over a coat) and after (none,
//! when the reads came ahead; one a read where no thread made one: the browser's path, where
//! the read of the body without its nodes serves both its variants). The picture when settled
//! is the same with reads ahead and without, to the pixel; a stale read is not used; and what
//! is hostile is said and drawn as before: gear that names a node the body has not, gear that
//! hides everything, two pieces hiding one node, a gear file that cannot be read, an outfit
//! changed twice while the reads of the first are on their way.
//!
//! The tests skip without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::glb::box_mesh;
use common::skinned::gpu_pair;
use common::soldier::{BODY, differing_pixels, flat, picture, read, sockets_of, views};
use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::{
    Dressed, PrepareStage, VariantAhead, WorldRenderer, dressed_of, read_dressed_ahead,
};
use gamecraft_world::attachments::hidden_nodes;
use gamecraft_world::gear::{Regions, Worn};
use gamecraft_world::{Character, Component, EntityDraft, Model, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The vest of `common::soldier::vest_item` (its path is the module's own).
const VEST: &str = "gear/vest.glb";
/// A coat under the vest: two primitives of one skin (the vest's box and a belt), on the
/// usual layer of a shirt.
const COAT: &str = "gear/coat.glb";
/// A garment whose file declares it hides a node the body has not.
const GHOST: &str = "gear/ghost.glb";
/// A garment whose file declares it hides the root: everything below it goes.
const ALL: &str = "gear/all.glb";
/// A garment whose file is no model.
const BROKEN: &str = "gear/broken.glb";

/// A garment skinned on the mannequin's skeleton, as `common::skinned::vest` builds the vest
/// (that one declares the torso): one olive box over the chest, bound to `spine_03`, that
/// declares in its file it hides `declares` of the wearer.
fn garment(declares: &[&str]) -> Vec<u8> {
    let bytes = common::skinned::body();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let spine = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["name"] == "spine_03")
        .unwrap() as u16;
    doc["animations"] = json!([]);
    doc["meshes"] = json!([]);
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "garment",
        ([-0.27, 1.0, -0.21], [0.27, 1.52, 0.12], [0.0; 3]),
        (Some(spine), [0.3, 0.35, 0.2]),
    );
    let node = doc["nodes"].as_array().unwrap().len();
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "garment", "mesh": mesh, "skin": 0}));
    doc["scenes"][0]["nodes"] = json!([0, node]);
    doc["asset"]["extras"] = json!({"gamecraft": {"gear": {"hides": declares}}});
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The files the world shows, as a host hands them over: the mannequin and the gear.
fn files() -> BTreeMap<String, Vec<u8>> {
    [
        (BODY.to_string(), read("examples/characters/mannequin.glb")),
        (VEST.to_string(), common::skinned::vest()),
        (COAT.to_string(), common::skinned::coat()),
        (GHOST.to_string(), garment(&["no_such_node"])),
        (ALL.to_string(), garment(&["root"])),
        (BROKEN.to_string(), b"not a model".to_vec()),
    ]
    .into_iter()
    .collect()
}

fn item(mesh: &str, id: &str, slot: &str, layer: u32) -> Worn {
    let mut worn = Worn::of(mesh);
    worn.id = id.into();
    worn.slot = slot.into();
    worn.layer = layer;
    worn.hides = vec!["body_torso".into()];
    worn
}

/// A garment on the armour's layer that hides what its file declares and nothing by the
/// list: what the real game's gear does.
fn by_its_file(mesh: &str, id: &str) -> Worn {
    let mut worn = Worn::of(mesh);
    worn.id = id.into();
    worn.slot = "armour".into();
    worn.layer = 40;
    worn
}

/// A vest over the torso.
fn vest() -> Worn {
    item(VEST, "vest", "armour", 40)
}

/// A coat (a shirt's layer) under the vest.
fn coat() -> Worn {
    item(COAT, "coat", "uniform_top", 20)
}

/// A world with one soldier at the origin in `wears`, its models' sockets measured.
fn soldier(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    let all = files();
    world.set_model_sockets(sockets_of(&[
        (BODY, &all[BODY]),
        (VEST, &all[VEST]),
        (COAT, &all[COAT]),
        (GHOST, &all[GHOST]),
        (ALL, &all[ALL]),
    ]));
    let mut model = Model::of(BODY);
    model.wears = wears;
    world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// A renderer with the world's files.
fn with_files(r: &mut WorldRenderer) {
    for (path, bytes) in files() {
        r.provide_asset(&path, bytes);
    }
}

/// The variants of the soldier's outfit, read as a reader's thread reads them: from `files`
/// the renderer holds too, in the budget the two share.
fn read_ahead(
    r: &WorldRenderer,
    files: &BTreeMap<String, Vec<u8>>,
    world: &World,
) -> Vec<VariantAhead> {
    let e = world.entity(world.find("Soldier").unwrap()).unwrap();
    let model = e.visible_model().unwrap();
    let mounts_hidden = hidden_nodes(model, world.all_model_sockets(), &[]);
    read_dressed_ahead(
        model,
        &mounts_hidden,
        &BTreeMap::new(),
        files,
        &r.decode_budget(),
    )
}

/// Runs the preparation of `r` to its end in short calls, as a loading screen does.
fn prepared(r: &mut WorldRenderer, world: &World) {
    let clock = std::time::Instant::now();
    r.begin_preparation(world);
    loop {
        let now = r.prepare_some(&mut || clock.elapsed().as_secs_f64() * 1000.0 < 12.0);
        if clock.elapsed().as_secs() > 600 {
            panic!("the preparation does not end: {now:?}");
        }
        if now.stage == PrepareStage::Ready {
            break;
        }
    }
}

/// The triangles of `asset`'s model a layer worn over it covers, in the picture's count.
fn covered(p: &gamecraft_render::Picture, asset: &str) -> u64 {
    let row = p
        .stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| panic!("{asset} is drawn: {:?}", p.stats.models));
    row.covered_triangles
}

/// The triangles of `asset`'s model at its finest level, in the picture's count.
fn triangles(p: &gamecraft_render::Picture, asset: &str) -> u64 {
    let row = p
        .stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| panic!("{asset} is drawn: {:?}", p.stats.models));
    row.levels[0].triangles
}

/// The renderer's view of the files it holds, for a thread that reads from the same.
fn settled(r: &mut WorldRenderer) -> gamecraft_render::Picture {
    let camera = views(0.95, 0.0, 3.0)[1].1;
    picture(r, camera, 0.0)
}

/// Opens `worlds` one after the other on both renderers and gives their pictures, which must
/// be the same: the first reads every variant on the frame (no thread, as in the browser),
/// the second is given, before each open, the reads a thread made ahead of it.
fn both_ways(
    worlds: &[World],
) -> Option<(
    Vec<gamecraft_render::Picture>,
    Vec<gamecraft_render::Picture>,
)> {
    let (_guard, mut here, mut ahead) = gpu_pair()?;
    with_files(&mut here);
    with_files(&mut ahead);
    let mut on_the_frame = Vec::new();
    let mut from_ahead = Vec::new();
    for world in worlds {
        prepared(&mut here, world);
        let problems = here.sync(world, None);
        assert!(problems.is_empty(), "{problems:?}");
        on_the_frame.push(settled(&mut here));
        ahead.provide_variants_ahead(read_ahead(&ahead, &files(), world));
        prepared(&mut ahead, world);
        let problems = ahead.sync(world, None);
        assert!(problems.is_empty(), "{problems:?}");
        from_ahead.push(settled(&mut ahead));
    }
    println!(
        "read on the frame without a thread: {:?}; with reads ahead: {:?}",
        here.variant_reads(),
        ahead.variant_reads()
    );
    Some((on_the_frame, from_ahead))
}

/// A dressed body's variants are read ahead: with reads a thread made from the files the
/// renderer holds, a build reads no model for a variant, and the picture is the same as the
/// one of a build that read them itself. Without a thread (the browser) the body is read once
/// without its nodes for both its variants, and each covered item once: three reads for a
/// vest over a coat, where before the card every variant was a read.
#[test]
fn a_dressed_body_is_read_ahead_and_a_build_reads_no_variant() {
    let (layered, _) = soldier(vec![coat(), vest()]);
    let Some((_guard, mut here, mut ahead)) = gpu_pair() else {
        return;
    };
    with_files(&mut here);
    with_files(&mut ahead);
    // Without a thread: the browser's path.
    // The frame's work, as a page's (no thread): the longest step of the loading (a step
    // uploads one model, reading its variants itself) and the first sync, as a window's
    // frames see them.
    let began = std::time::Instant::now();
    let mut longest_step = std::time::Duration::ZERO;
    here.begin_preparation(&layered);
    loop {
        let step = std::time::Instant::now();
        let now = here.prepare_some(&mut || began.elapsed().as_secs_f64() * 1000.0 < 12.0);
        longest_step = longest_step.max(step.elapsed());
        if now.stage == PrepareStage::Ready {
            break;
        }
    }
    let step = std::time::Instant::now();
    let problems = here.sync(&layered, None);
    let longest_step = longest_step.max(step.elapsed());
    assert!(problems.is_empty(), "{problems:?}");
    let counts = here.variant_reads();
    println!("no thread: {counts:?}; the longest step of the loading {longest_step:?}");
    assert_eq!(counts.taken, 0);
    assert_eq!(
        counts.made, 2,
        "the body once without the torso node (for its variant and its cut), the coat once"
    );
    let here_picture = settled(&mut here);
    // With reads ahead: nothing is read on the frame.
    let variants = read_ahead(&ahead, &files(), &layered);
    println!(
        "read ahead: {} reads ({:?}), waiting {} bytes",
        variants.len(),
        variants
            .iter()
            .map(|v| (v.asset().to_string(), v.hidden().to_vec()))
            .collect::<Vec<_>>(),
        variants
            .iter()
            .map(VariantAhead::bytes)
            .fold(0, u64::saturating_add)
    );
    assert_eq!(
        variants.len(),
        2,
        "the body without the torso node, the coat with the torso cut"
    );
    assert!(variants.iter().all(|v| v.bytes() > 0));
    ahead.provide_variants_ahead(variants);
    prepared(&mut ahead, &layered);
    let problems = ahead.sync(&layered, None);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        ahead.variant_reads().made,
        0,
        "no variant read on the frame"
    );
    assert_eq!(
        ahead.variant_reads().taken,
        3,
        "the body's variant, its cut, the coat's cut"
    );
    let ahead_picture = settled(&mut ahead);
    assert_eq!(
        differing_pixels(&here_picture, &ahead_picture),
        0,
        "the same picture with reads ahead and without"
    );
    // The body row's covered triangles are what they were: the mannequin's torso is a node.
    assert_eq!(covered(&ahead_picture, VEST), covered(&here_picture, VEST));
    assert_eq!(
        covered(&ahead_picture, COAT),
        12,
        "the coat's torso under the vest"
    );
    assert_eq!(covered(&here_picture, COAT), 12);
    // The budget gave the room back as the builds took the reads.
    assert_eq!(
        ahead.decode_budget().waiting(),
        here.decode_budget().waiting()
    );
}

/// A read made ahead from other bytes than the renderer holds, or before its files were
/// there, is not used: the build reads the variant itself, and draws the same picture.
#[test]
fn a_stale_read_ahead_is_not_used() {
    let (world, _) = soldier(vec![coat(), vest()]);
    let Some((_guard, mut plain, mut stale)) = gpu_pair() else {
        return;
    };
    with_files(&mut plain);
    with_files(&mut stale);
    let e = world.entity(world.find("Soldier").unwrap()).unwrap();
    let model = e.visible_model().unwrap();
    // Other bytes: the vest is the coat's file in what the thread saw.
    let mut other = files();
    other.insert(VEST.to_string(), files()[COAT].clone());
    let from_other =
        read_dressed_ahead(model, &[], &BTreeMap::new(), &other, &stale.decode_budget());
    assert_eq!(from_other.len(), 2);
    stale.provide_variants_ahead(from_other);
    // Before the files: nothing of them is there, so the reads say why, and are not used
    // as reads of anything.
    let none = BTreeMap::new();
    let early = read_dressed_ahead(model, &[], &BTreeMap::new(), &none, &stale.decode_budget());
    assert_eq!(early.len(), 2, "a result for each read, with its reason");
    assert!(
        early.iter().all(|v| v.bytes() < 4096),
        "a reason, not a read: {:?}",
        early.iter().map(VariantAhead::bytes).collect::<Vec<_>>()
    );
    stale.provide_variants_ahead(early);
    prepared(&mut plain, &world);
    prepared(&mut stale, &world);
    assert!(plain.sync(&world, None).is_empty());
    assert!(stale.sync(&world, None).is_empty());
    assert_eq!(stale.variant_reads().taken, 0, "nothing held");
    assert_eq!(
        stale.variant_reads().made,
        2,
        "read itself, as without a thread"
    );
    let (a, b) = (settled(&mut plain), settled(&mut stale));
    assert_eq!(differing_pixels(&a, &b), 0);
}

/// Hostile gear, drawn and said as before the card, with reads ahead and without: a gear
/// file that names a node the body has not hides nothing (the body is drawn whole, no
/// sentence); one that hides the root hides everything below it (the body draws nothing, the
/// garment is drawn, no sentence); two pieces hiding one node name it once (one read of the
/// body); a gear file that cannot be read leaves the body drawn whole and the reason said
/// once.
#[test]
fn hostile_gear_is_drawn_and_said_as_before() {
    let (plain_world, _) = soldier(vec![]);
    let (ghost, _) = soldier(vec![by_its_file(GHOST, "ghost")]);
    let (all, _) = soldier(vec![by_its_file(ALL, "all")]);
    let (twice, _) = soldier(vec![coat(), vest()]);
    let (broken, _) = soldier(vec![by_its_file(BROKEN, "broken")]);
    let Some((_guard, mut r, mut ahead)) = gpu_pair() else {
        return;
    };
    with_files(&mut r);
    with_files(&mut ahead);
    prepared(&mut r, &plain_world);
    assert!(r.sync(&plain_world, None).is_empty());
    let plain = settled(&mut r);
    // A node the body has not.
    let variants = read_ahead(&ahead, &files(), &ghost);
    assert_eq!(
        variants.len(),
        1,
        "the body without a name no node has: {:?}",
        variants
            .iter()
            .map(|v| v.hidden().to_vec())
            .collect::<Vec<_>>()
    );
    assert_eq!(variants[0].hidden(), ["no_such_node"]);
    ahead.provide_variants_ahead(variants);
    prepared(&mut r, &ghost);
    assert!(r.sync(&ghost, None).is_empty());
    prepared(&mut ahead, &ghost);
    assert!(ahead.sync(&ghost, None).is_empty());
    assert_eq!(ahead.variant_reads().made, 0);
    let (a, b) = (settled(&mut r), settled(&mut ahead));
    assert_eq!(differing_pixels(&a, &b), 0);
    assert_eq!(
        triangles(&a, BODY),
        triangles(&plain, BODY),
        "nothing of the body is hidden by a name no node has"
    );
    assert!(
        a.stats.models.iter().any(|m| m.asset == GHOST),
        "the garment is drawn: {:?}",
        a.stats.models
    );
    // Everything: the root and all below it.
    let variants = read_ahead(&ahead, &files(), &all);
    ahead.provide_variants_ahead(variants);
    prepared(&mut r, &all);
    let problems = r.sync(&all, None);
    assert!(problems.is_empty(), "{problems:?}");
    prepared(&mut ahead, &all);
    let problems = ahead.sync(&all, None);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(ahead.variant_reads().made, 0);
    let (a, b) = (settled(&mut r), settled(&mut ahead));
    assert_eq!(differing_pixels(&a, &b), 0);
    assert!(
        a.stats
            .models
            .iter()
            .all(|m| m.asset != ALL || m.levels[0].triangles == 12),
        "the garment: {:?}",
        a.stats.models
    );
    assert!(
        differing_pixels(&a, &plain) > 1000,
        "the body is gone under a garment that hides its root"
    );
    // Two pieces on one node: named once.
    let variants = read_ahead(&ahead, &files(), &twice);
    assert_eq!(variants.len(), 2);
    assert_eq!(variants[0].hidden(), ["body_torso"]);
    ahead.provide_variants_ahead(variants);
    prepared(&mut r, &twice);
    assert!(r.sync(&twice, None).is_empty());
    assert_eq!(
        r.variant_reads().made,
        4,
        "one read a world: the ghost's body, the body under a root, the body under two \
         pieces, the coat's cut (each its own set of nodes or regions)"
    );
    prepared(&mut ahead, &twice);
    assert!(ahead.sync(&twice, None).is_empty());
    assert_eq!(ahead.variant_reads().made, 0);
    let (a, b) = (settled(&mut r), settled(&mut ahead));
    assert_eq!(differing_pixels(&a, &b), 0);
    // A gear file that cannot be read: the body is drawn whole, the reason said once.
    let variants = read_ahead(&ahead, &files(), &broken);
    println!(
        "a gear file that is no model: {:?}",
        variants
            .iter()
            .map(|v| (v.asset().to_string(), v.hidden().to_vec(), v.bytes()))
            .collect::<Vec<_>>()
    );
    assert!(
        variants.is_empty(),
        "nothing hides a node and no layer covers one: nothing to read: {:?}",
        variants.len()
    );
    prepared(&mut r, &broken);
    let problems = r.sync(&broken, None);
    let said: Vec<&String> = problems.iter().filter(|p| p.contains(BROKEN)).collect();
    assert_eq!(said.len(), 1, "the reason once: {problems:?}");
    assert!(said[0].contains("cannot be drawn"), "{}", said[0]);
    let whole = settled(&mut r);
    assert_eq!(
        triangles(&whole, BODY),
        triangles(&plain, BODY),
        "the body is drawn as it is"
    );
    assert_eq!(
        r.variant_reads().made,
        4,
        "no variant for a gear whose file cannot be read and hides nothing by the list"
    );
}

/// An outfit changed twice while the reads of the first are on their way: every build draws
/// the outfit the world shows then, the same picture as a build that read the variants on the
/// frame; the reads of an outfit are taken when they are there, and a read for an outfit no
/// build shows for two builds is let go of, its room back.
#[test]
fn an_outfit_changed_twice_while_the_first_is_read() {
    let (a, _) = soldier(vec![vest()]);
    let (b, _) = soldier(vec![coat(), vest()]);
    let (c, _) = soldier(vec![coat()]);
    let Some((on_the_frame, from_ahead)) = both_ways(&[a.clone(), b.clone(), c.clone()]) else {
        return;
    };
    for (at, (x, y)) in on_the_frame.iter().zip(&from_ahead).enumerate() {
        assert_eq!(differing_pixels(x, y), 0, "open {at}: the same picture");
    }
    // The reads of all three outfits are on their way before the first change lands: each
    // build takes its own, and nothing is read on the frame.
    let Some((_guard, mut r, mut ahead)) = gpu_pair() else {
        return;
    };
    with_files(&mut r);
    with_files(&mut ahead);
    let mut expected = Vec::new();
    for world in [&a, &b, &c] {
        prepared(&mut r, world);
        assert!(r.sync(world, None).is_empty());
        expected.push(settled(&mut r));
    }
    ahead.provide_variants_ahead(read_ahead(&ahead, &files(), &a));
    prepared(&mut ahead, &a);
    assert!(ahead.sync(&a, None).is_empty());
    ahead.provide_variants_ahead(read_ahead(&ahead, &files(), &b));
    ahead.provide_variants_ahead(read_ahead(&ahead, &files(), &c));
    let made = ahead.variant_reads().made;
    assert!(ahead.sync(&b, None).is_empty());
    assert_eq!(
        ahead.variant_reads().made,
        made,
        "the second outfit's reads were there"
    );
    let second = settled(&mut ahead);
    assert_eq!(
        differing_pixels(&second, &expected[1]),
        0,
        "the second outfit"
    );
    assert!(ahead.sync(&c, None).is_empty());
    assert_eq!(
        ahead.variant_reads().made,
        made,
        "the third outfit's reads too: taken in the second build after they came"
    );
    let third = settled(&mut ahead);
    assert_eq!(
        differing_pixels(&third, &expected[2]),
        0,
        "the third outfit"
    );
    // A read for an outfit that no build shows for two builds goes, its room back.
    ahead.provide_variants_ahead(read_ahead(&ahead, &files(), &a));
    assert!(
        ahead.decode_budget().waiting() > 0,
        "the first outfit's read waits"
    );
    assert!(ahead.sync(&c, None).is_empty());
    assert!(ahead.sync(&c, None).is_empty());
    assert_eq!(
        ahead.decode_budget().waiting(),
        0,
        "let go of, its room back"
    );
    assert!(ahead.variant_reads().made == made);
}

/// What is hidden and cut is the same from the files on a thread as from what a build read
/// of them: the mannequin's torso node by the vest's file and by the worn list, the torso's
/// triangles by both, the coat's by the vest above it.
#[test]
fn dressed_of_the_files_is_dressed_of_the_resident() {
    let (world, _) = soldier(vec![coat(), vest()]);
    let all = files();
    let e = world.entity(world.find("Soldier").unwrap()).unwrap();
    let model = e.visible_model().unwrap();
    let read = |bytes: &[u8]| gamecraft_render::model::parse(bytes, &|_: &str| None).unwrap();
    let facts: BTreeMap<String, gamecraft_render::GearFile> = [
        (
            VEST.to_string(),
            gamecraft_render::GearFile::of(&read(&all[VEST])),
        ),
        (
            COAT.to_string(),
            gamecraft_render::GearFile::of(&read(&all[COAT])),
        ),
    ]
    .into_iter()
    .collect();
    let dressed = dressed_of(model, Vec::new(), &|asset| facts.get(asset).cloned());
    assert_eq!(
        dressed,
        Dressed {
            hidden: vec!["body_torso".into()],
            regions: Regions::named("body_torso"),
            items: [(0usize, Regions::named("body_torso"))]
                .into_iter()
                .collect(),
        }
    );
}
