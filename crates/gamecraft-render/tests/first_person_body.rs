//! The viewer's own body in the first person (`docs/design/held-weapon.md`, *The body in the
//! first person*): the body is single-sided, so its back faces are culled from the eye; the
//! head, a helmet skinned to it and a rigid one on `socket_head` draw nothing in the first
//! person (the helmet is drawn again from the side); looking down 60 degrees with the rifle
//! at the hip shows the chest and the carrier as closed surfaces (not one pixel of the ground
//! where the body is), with the hands on the weapon; through a sight that magnifies the
//! viewer's own body, hands, gear and weapon draw nothing; and another character drawn with
//! the viewer's model keeps its head in the viewer's own view; a still whose first picture has
//! a body that fell draws it in the box of its fall and keeps the viewer's weapon in its hands,
//! in either order of the bodies and the sync. The stills `fp-look-down.png`, `fp-scope-4x.png`,
//! `fp-scope-dot.png` and `fp-fallen-mate-first-picture.png` are written to `out/` (or
//! `GAMECRAFT_OUT_DIR`).
//! The tests skip without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. What the
//! view leaves free is `tests/first_person_view.rs`; the stills of every state are
//! `tests/first_person_stills.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]
mod common;

use common::first_person::*;
use common::glb::box_mesh;

use gamecraft_engine::{GaitRun, GaitTick, GaitTrack};
use gamecraft_project::textures::pack_glb;
use gamecraft_render::held::{AIM_FOV_SHARE, Held, fov_lens_deg, lens_magnifies};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Picture, WorldRenderer};
use gamecraft_world::Component;
use gamecraft_world::attachments::Attachment;
use gamecraft_world::gear::{FirstPerson, Worn};
use gamecraft_world::held::{Focus, Lens};
use gamecraft_world::{Character, EntityDraft, EntityId, Health, Launcher, Model, World};
use serde_json::json;
use std::collections::BTreeMap;

/// Looking down 60 degrees in the first person, the rifle at the hip: the chest and the
/// carrier are there as closed surfaces (not one pixel of the ground where the body is), and
/// the hands are on the weapon. The still is `fp-look-down.png`.
#[test]
fn looking_down_shows_the_chest_and_the_carrier() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let p = first_person(
        &mut r,
        &world,
        &hf,
        id,
        Held::HIP,
        body(false, -60.0),
        eyes(-60.0, 0.0),
    );
    save("fp-look-down.png", &p);
    check_hands(&r, id, "looking down", false);
    // The ground, as this picture shows it where nothing stands: a corner of the sky-less
    // view (60 degrees down, 35 degrees of field: the top of the frame is still ground).
    let ground = [p.rgba[8 * 4], p.rgba[8 * 4 + 1], p.rgba[8 * 4 + 2]];
    println!("ground colour {ground:?}");
    // Where the chest is: the window under the middle of the frame is the body's. (Rows 25 to 55
    // until 2026-12-25: the body now stands under its own eye as the look goes down, 0.14 m
    // further back, and the upper edge of the carrier crosses the window's columns at up to row
    // 52.)
    let (hole, window) = near(&p, (0.55, 0.85), (0.35, 0.65), ground, 10);
    assert_eq!(
        hole, 0,
        "{hole} of {window} pixels of the chest's window show the ground"
    );
    // The carrier is in the picture, and so is skin beside it (the arms, the shoulders).
    let carrier: [u8; 3] = OLIVE.map(|c| (c * 255.0) as u8);
    let (vest, _) = near(&p, (0.0, 1.0), (0.0, 1.0), carrier, 40);
    assert!(vest > 2000, "{vest} pixels of the carrier");
}

/// Crouched, the look of the aim 40 degrees down and the head straight on (a player who moves
/// the mouse): the head of the crouch's clip is 0.4 m ahead of where the view looks from, and the
/// body is moved under its own eye, so its chest and the carrier on it are not before the view.
#[test]
fn a_look_down_in_a_crouch_is_not_into_the_own_chest() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let upright = gamecraft_sim::stance::Stance::Crouch.posture().upright;
    let mut camera = eyes(-40.0, 0.0);
    let down = camera.position[1] * (1.0 - upright);
    camera.position[1] -= down;
    camera.target[1] -= down;
    let motion = BodyMotion {
        upright: upright as f32,
        ..body(false, 0.0)
    };
    let picture = |mut r: WorldRenderer| {
        let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
        first_person(&mut r, &world, &hf, id, Held::HIP, motion, camera)
    };
    save("fp-crouch-look-down.png", &picture(adapter.renderer()));
    // By id colours, so that the carrier's shadow on the ground is not taken for it.
    let ids = picture(adapter.renderer_ids());
    let (_, carrier) = covered(&ids);
    let all = ids.rgba.len() / 4;
    println!("the carrier: {carrier} of {all} pixels");
    assert!(
        carrier * 50 < all,
        "{carrier} of {all} pixels are the carrier"
    );
}

/// The body is single-sided as the engine reads it, so the viewer's own body never shows
/// the inside of its chest: its back faces are culled (the near plane of a view through a
/// character's eyes is [`gamecraft_render::NEAR_EYE_M`], 1 cm, so nothing of the body is cut
/// away to get that).
#[test]
fn the_body_is_drawn_with_its_back_faces_culled() {
    let data =
        gamecraft_render::model::parse(&read("examples/characters/mannequin.glb"), &|_: &str| None)
            .unwrap();
    assert!(
        !data.materials.iter().any(|m| m.double_sided),
        "the body's material draws both sides"
    );
    assert_eq!(gamecraft_render::NEAR_EYE_M, 0.01);
}

/// The head draws nothing in the first person: the picture is the same with the head's and
/// the neck's meshes hidden by a garment as without, and differs from the side (the same
/// garment hides them there).
#[test]
fn the_head_and_the_helmet_draw_nothing_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let aim = Held::settled(true);
    let look = body(true, 0.0);
    let camera = eyes(0.0, 0.0);
    // (a) The head and the neck themselves.
    let mut plain = adapter.renderer();
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let a = first_person(&mut plain, &world, &hf, id, aim, look, camera);
    let mut r = adapter.renderer();
    r.provide_asset(VEST, vest(&["body_head", "body_neck"]));
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let b = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &b),
        0,
        "the head changed the viewer's own picture"
    );
    drop(r);
    // (b) A helmet skinned to the head, worn in the first person too.
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        worn(HELMET_SKINNED, "helmet", "helmet", 50, FirstPerson::Both),
    ]);
    let c = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &c),
        0,
        "a helmet on the head changed the viewer's own picture"
    );
    drop(r);
    // (c) A rigid helmet on `socket_head`, worn in the first person too.
    let mut rigid = Worn::of(HELMET_RIGID);
    rigid.id = "helmet".into();
    rigid.slot = "helmet".into();
    rigid.layer = 50;
    rigid.mount = "socket_head".into();
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        rigid.clone(),
    ]);
    let d = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &d),
        0,
        "a rigid helmet changed the viewer's own picture"
    );
    drop(r);
    // From the side the same helmet is drawn, and the hidden head is not: the garment's
    // `hides` does what it says where the head is seen.
    let mut bare = adapter.renderer();
    let (world, hf, _id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        rigid,
    ]);
    let _ = bare.sync(&world, Some(&hf));
    let with = picture(&mut bare, side(), 0.0);
    let (world, hf, _id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let _ = bare.sync(&world, Some(&hf));
    let without = picture(&mut bare, side(), 0.0);
    assert!(
        differing_pixels(&with, &without) > 500,
        "the helmet is drawn from the side"
    );
}

/// The test's optic, as the weapon slot's attachment names it.
const PRISM: &str = "gear/prism.glb";

/// The weapon's id colour of the id pictures ([`Adapter::renderer_ids`]).
const WEAPON_ID: [f32; 3] = [1.0, 0.25, 0.0];

/// An optic standing on `socket_sight` of the example weapon: a dark housing 30 x 60 x 90 mm
/// with its base on the socket, and a lens at the housing's centre, 30 mm up, that declares
/// a cyan dot (no id colour of the pictures). `magnified`: the lens magnifies 4x and the
/// view ends in a 40 mm eyepiece; else it is a red dot. With `id`, every material black and
/// that colour as emissive light, as an id picture wants.
fn prism(magnified: bool, id: Option<[f32; 3]>) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, 1]}],
        "nodes": [], "meshes": [], "materials": [], "bufferViews": [], "accessors": []});
    let housing = box_mesh(
        &mut doc,
        &mut bin,
        "housing",
        ([-0.015, 0.0, -0.045], [0.015, 0.06, 0.045], [0.0; 3]),
        (None, [0.05, 0.05, 0.05]),
    );
    let mut reticle = json!({
        "shape": "dot", "radius_moa": 2, "aperture_m": 0.012, "color_srgb": [0, 255, 255],
    });
    if magnified {
        reticle["magnification"] = json!(4);
        reticle["eyepiece_diameter_m"] = json!(0.04);
    }
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "prism", "mesh": housing}));
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "lens", "translation": [0.0, 0.03, 0.0],
        "extras": {"gamecraft": {"reticle": reticle}},
    }));
    if let Some(color) = id {
        for m in doc["materials"].as_array_mut().unwrap() {
            m["pbrMetallicRoughness"]["baseColorFactor"] = json!([0.0, 0.0, 0.0, 1.0]);
            m["pbrMetallicRoughness"]["metallicFactor"] = json!(0.0);
            m["emissiveFactor"] = json!(color);
        }
    }
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The dressed soldier with an optic on its weapon's sight (the node `socket_sight`), and
/// what the host measured of the optic for the first person (its lens), handed to the world
/// with the rest.
fn with_optic(
    magnified: bool,
) -> (
    gamecraft_world::World,
    gamecraft_world::HeightField,
    gamecraft_world::EntityId,
) {
    let (mut world, hf, id) = soldier(dressed());
    let entity = world.entity_mut(id).unwrap();
    let mut weapons = entity.weapons().unwrap().clone();
    // The mount names the socket without its prefix (`socket_sight` is `sight`).
    weapons.slots[0]
        .attachments
        .push(Attachment::new("sight", PRISM));
    entity.set_component(Component::Weapons(weapons));
    let summary = gamecraft_project::inspect(&prism(magnified, None), &|_: &str| None).unwrap();
    assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
    let mut held = world.all_model_held().clone();
    held.insert(PRISM.into(), summary.held.clone());
    world.set_model_holds(held);
    (world, hf, id)
}

/// The soldier's view through its eyes, aimed, after the clips have faded in (the clock runs
/// without drawing), in a camera of the field `lens` asks for.
fn through(
    r: &mut gamecraft_render::WorldRenderer,
    world: &gamecraft_world::World,
    hf: &gamecraft_world::HeightField,
    id: gamecraft_world::EntityId,
    lens: Option<&Lens>,
) -> gamecraft_render::Picture {
    let plain = Focus::default();
    let mut camera = eyes(0.0, 0.0);
    camera.fov_y_deg = fov_lens_deg(70.0, AIM_FOV_SHARE, 0.0, plain, plain, lens);
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_held(Some(Held::settled(true)));
    r.set_bodies(BTreeMap::from([(id, body(true, 0.0))]));
    let problems = r.sync(world, Some(hf));
    let unsaid: Vec<String> = problems
        .iter()
        .filter(|p| !p.contains("no clip `prone_idle`") && !p.contains("no clip `crawl`"))
        .cloned()
        .collect();
    assert!(unsaid.is_empty(), "{unsaid:?}");
    let mut t = 0.0;
    for _ in 0..6 {
        t += 0.2;
        r.advance(camera, t).unwrap();
    }
    picture(r, camera, t)
}

/// Through a sight that magnifies the viewer's own body, hands, gear and weapon draw nothing
/// (`docs/design/held-weapon.md`, *Magnification*; 2026-12-08, a game's request): the lens's
/// picture is the world alone. What decides is the lens's magnification over the aimed view
/// ([`lens_magnifies`]). With a 4x optic on the example weapon's sight, aimed, not one pixel
/// inside the eyepiece of the id picture is the body's, the gear's or the weapon's (before
/// that day the weapon's own sight, the receiver and the hands on it stood in the lens,
/// magnified); with the same optic as a red dot, which magnifies nothing, all of them are
/// drawn, as in any aimed view. The stills `fp-scope-4x.png` and `fp-scope-dot.png` are the
/// views in their own colours.
#[test]
fn a_magnified_sight_leaves_the_viewer_s_body_hands_and_weapon_out_of_its_picture() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let scope = gamecraft_project::inspect(&prism(true, None), &|_: &str| None)
        .unwrap()
        .held
        .lens
        .clone()
        .expect("the prism declares a lens");
    assert_eq!(scope.magnification, 4.0);
    assert!(lens_magnifies(Some(&scope), 70.0));
    assert!(!lens_magnifies(None, 70.0), "a red dot magnifies nothing");

    // The weapon is aimed through the optic's lens: it is the sight.
    let (world, hf, id) = with_optic(true);
    let carried = gamecraft_render::held::carried(&world, world.entity(id).unwrap())
        .expect("the soldier carries its weapon");
    assert!(
        carried.sight_is_lens && lens_magnifies(carried.lens.as_ref(), 70.0),
        "the weapon is aimed through the optic's lens: {:?}",
        carried.lens
    );
    // The views in their own colours.
    let mut r = adapter.renderer();
    r.provide_asset(PRISM, prism(true, None));
    let p = through(&mut r, &world, &hf, id, Some(&scope));
    save("fp-scope-4x.png", &p);
    drop(r);
    let mut r = adapter.renderer();
    r.provide_asset(PRISM, prism(false, None));
    let (world, hf, id) = with_optic(false);
    let q = through(&mut r, &world, &hf, id, None);
    save("fp-scope-dot.png", &q);
    drop(r);

    // The id pictures: the body magenta, the gear green, the weapon (the optic with it)
    // orange. Inside the eyepiece (40 mm from 20 cm: 241 pixels of 720 lines) and the same
    // square of the red dot's view.
    let half = 200.0;
    let (cx, cy) = ((W / 2) as usize, (H / 2) as usize);
    let mut ids = adapter.renderer_ids();
    ids.provide_asset(PRISM, prism(true, Some(WEAPON_ID)));
    let (world, hf, id) = with_optic(true);
    let p = through(&mut ids, &world, &hf, id, Some(&scope));
    let [body, gear, weapon, _, total] = ids_in(&p, cx, cy, half);
    println!(
        "through the 4x optic: {body} pixels of the body, {gear} of the gear, {weapon} of the          weapon in the {total} pixels round the middle"
    );
    assert_eq!(
        body + gear + weapon,
        0,
        "the viewer's own body, gear or weapon is drawn inside the eyepiece"
    );
    drop(ids);
    let mut ids = adapter.renderer_ids();
    ids.provide_asset(PRISM, prism(false, Some(WEAPON_ID)));
    let (world, hf, id) = with_optic(false);
    let q = through(&mut ids, &world, &hf, id, None);
    let [body, gear, weapon, _, _] = ids_in(&q, cx, cy, half);
    println!(
        "through the red dot: {body} pixels of the body, {gear} of the gear, {weapon} of the weapon"
    );
    assert!(
        body + gear + weapon > 2000,
        "through the red dot the weapon and the hands on it are drawn: {body}, {gear}, {weapon}"
    );
    assert!(
        weapon > 500,
        "{weapon} pixels of the weapon through the red dot"
    );
}

/// Another character drawn with the hidden character's model keeps its head (2026-12-08): the
/// hidden head is the hidden character's own row of the model's palette list. Until that day
/// it was every row of the group when the hidden character was in it: the character the camera
/// follows has a group of its own, so the window's first person never showed it, but a
/// character hidden without being followed had every character of its model in its group, and
/// those stood headless. In the id picture a squad mate two metres ahead, seen from behind,
/// is magenta above the eye's line where its head is, whether the viewer is followed or not.
#[test]
fn a_squad_mate_of_the_viewer_s_model_keeps_its_head_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer_ids();
    let (mut world, hf, id) = soldier(vec![]);
    world
        .add_entity(EntityDraft {
            name: "Mate".into(),
            position: [0.0, 0.0, -2.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of("characters/mannequin.glb")),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let camera = eyes(0.0, 0.0);
    let mut t = 0.0;
    for (still, followed) in [("followed", Some(id)), ("unfollowed", None)] {
        r.set_followed_character(followed);
        r.set_hidden_character(Some(id));
        r.set_held(Some(Held::HIP));
        r.set_bodies(BTreeMap::from([(id, body(false, 0.0))]));
        let _ = r.sync(&world, Some(&hf));
        for _ in 0..6 {
            t += 0.2;
            r.advance(camera, t).unwrap();
        }
        let p = picture(&mut r, camera, t);
        save(&format!("fp-squad-mate-{still}-id.png"), &p);
        // The mate's head: 1.5 to 1.8 m up, 2 m ahead, is 38 pixels above and below the
        // middle of 720 at 70 degrees, 45 to each side; a square over the crown of it.
        let (cx, cy) = ((W / 2) as usize, (H / 2) as usize);
        let [head, gear, weapon, _, total] = ids_in(&p, cx, cy - 20, 15.0);
        println!(
            "over the mate's head ({still}): {head} pixels of the body, {gear} of the gear, \
             {weapon} of the weapon, of {total}"
        );
        assert!(
            head > 300,
            "{still}: {head} of {total} pixels over the mate's head are its head"
        );
    }
}

/// Twelve ticks into going down from standing to a crouch, half of the way and with the clips
/// just at their crossfade, the middle of the picture has no more of the own body than the
/// hand on the weapon it has standing, and nothing of what it wears; and the window, frame by
/// frame, and a still, from the ticks alone, draw the same. (What every tick of every change
/// has is `tests/weapon_hold.rs`, on the CPU.)
#[test]
fn going_down_the_picture_is_free_of_the_own_body_in_a_window_and_in_a_still() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    const TICKS: usize = 12;
    let dt = gamecraft_sim::DT;
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    // The simulation's own way down.
    let mut posture = gamecraft_sim::stance::Posture::default();
    let down: Vec<f64> = (1..=TICKS)
        .map(|_| {
            let rate = if posture.upright > 0.65 {
                gamecraft_sim::stance::RISE_FAST_PER_S
            } else {
                gamecraft_sim::stance::RISE_SLOW_PER_S
            };
            posture.upright -= rate * dt;
            posture.upright
        })
        .collect();
    let last = down[TICKS - 1];
    let camera = eyes_at([0.0; 3], last * eyes(0.0, 0.0).position[1], 0.0);
    let at = |upright: f64| BodyMotion {
        upright: upright as f32,
        ..body(false, 0.0)
    };

    let mut window = adapter.renderer_ids();
    let standing = first_person(
        &mut window,
        &world,
        &hf,
        id,
        Held::HIP,
        at(1.0),
        eyes(0.0, 0.0),
    );
    let mut t = 1.2;
    for upright in &down[..TICKS - 1] {
        t += dt;
        window.set_bodies(BTreeMap::from([(id, at(*upright))]));
        window.advance(camera, t).unwrap();
    }
    t += dt;
    window.set_bodies(BTreeMap::from([(id, at(last))]));
    let live = picture(&mut window, camera, t);
    save("fp-going-down.png", &live);
    check_hands(&window, id, "going down", false);

    // The still: a renderer that drew nothing before, given the ticks.
    let mut still = adapter.renderer_ids();
    let run = |upright: f64, ticks: u32| GaitRun {
        tick: GaitTick {
            velocity: [0.0; 3],
            yaw_deg: 0.0,
            upright: upright as f32,
            lean: 0.0,
            grounded: true,
            run: false,
            aiming: false,
            seated: false,
            swimming: false,
            under_water: false,
            carrying: false,
            dragging: false,
            down: false,
            dead: false,
        },
        ticks,
    };
    let mut runs = vec![run(1.0, (1.2 / dt).round() as u32)];
    runs.extend(down.iter().map(|upright| run(*upright, 1)));
    still.set_followed_character(Some(id));
    still.set_hidden_character(Some(id));
    still.set_held(Some(Held::HIP));
    still.set_bodies(BTreeMap::from([(id, at(last))]));
    still.set_gaits(Some((
        t,
        BTreeMap::from([(
            id,
            GaitTrack {
                runs: runs.into(),
                ..GaitTrack::default()
            },
        )]),
    )));
    still.sync(&world, Some(&hf));
    let taken = picture(&mut still, camera, t);
    save("fp-going-down-still.png", &taken);

    // The hand on the handguard is in the middle, standing too: the body keeps its place under
    // the eye, so as much of it is there and no more.
    let middle = |p: &Picture| ids_in(p, W as usize / 2, H as usize / 2, 120.0);
    let [hand, ..] = middle(&standing);
    for (what, p) in [("window", &live), ("still", &taken)] {
        let [skin, gear, _, _, all] = middle(p);
        println!("{what}: {skin} of the body ({hand} standing) and {gear} of the gear in {all}");
        assert_eq!(gear, 0, "{what}: the vest, of {all} pixels in the middle");
        assert!(
            skin <= hand + all / 100,
            "{what}: {skin} of the body, {hand} standing, of {all} pixels in the middle"
        );
    }
    let differing = differing_pixels(&live, &taken);
    println!("window and still: {differing} pixels differ");
    assert!(
        differing < (W * H) as usize / 1000,
        "the window and the still differ in {differing} pixels"
    );
}

/// How far two frames are apart, element by element: the largest absolute difference.
fn apart(a: glam::DMat4, b: glam::DMat4) -> f64 {
    (a - b)
        .abs()
        .to_cols_array()
        .into_iter()
        .fold(0.0, f64::max)
}

/// The viewer's rigid items (its weapon's model, and what is mounted on it) as the last picture
/// drew them: each on the frame the viewer holds the weapon on ([`WorldRenderer::held_frame`]).
/// Until 2026-12-29 the first picture of a still moved them back onto the body's socket: the
/// lists were made again after the weapon had been put in the viewer's hands.
fn weapon_in_the_viewer_s_hands(r: &WorldRenderer, viewer: EntityId, what: &str) -> usize {
    let frame = r
        .held_frame()
        .expect("the weapon was drawn on the held frame");
    let items = r
        .character_item_instances(viewer)
        .expect("the viewer's items were drawn");
    let rigid: Vec<(bool, glam::Mat4)> = items
        .iter()
        .filter(|(skinned, _)| !skinned)
        .copied()
        .collect();
    assert!(!rigid.is_empty(), "{what}: the weapon is a rigid item");
    for (skinned, drawn) in &rigid {
        let apart = apart(drawn.as_dmat4(), frame);
        println!(
            "{what}: a rigid item (skinned: {skinned}) drawn at {drawn:?} against the held frame {frame:?}"
        );
        assert!(
            apart < 1e-4,
            "{what}: a rigid item of the viewer is drawn {apart} off the held frame"
        );
    }
    rigid.len()
}

/// How many pixels of the id picture `p` show the weapon ([`ids_in`] over the whole picture).
fn weapon_pixels(p: &Picture) -> usize {
    ids_in(p, W as usize / 2, H as usize / 2, f64::from(W) / 2.0)[2]
}

/// The viewer, and a mate ahead of it that a round takes from the side: the world before the
/// round, the simulation one tick old and the gun. The mate falls in a real simulation, as
/// `tests/collapse_picture.rs` has one fall. Shared by the still of the first picture below and
/// by the window that watches the whole fall
/// (`a_window_keeps_the_viewer_s_weapon_in_its_hands_while_a_mate_falls_and_lies`).
fn viewer_and_a_mate() -> (
    World,
    gamecraft_world::HeightField,
    EntityId,
    gamecraft_sim::Sim,
    EntityId,
    EntityId,
) {
    let (mut world, hf, viewer) =
        soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let at = [0.6, 0.0, -2.4];
    let mate = world
        .add_entity(EntityDraft {
            name: "Mate".into(),
            position: at,
            components: vec![
                Component::Model(Model::of(BODY)),
                Component::Character(Character::falling()),
                Component::Health(Health {
                    max: 100.0,
                    current: 100.0,
                    armor: 0.0,
                    blood_volume_ml: None,
                    bleed_down_share: None,
                    incapacitation: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let side = gamecraft_math::yaw_forward(30.0);
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [at[0] + 0.36 * side.x, at[1], at[2] + 0.36 * side.z],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    // The world before anything moved, for the sync of a window that watches the fall.
    let before = world.clone();
    let mut sim = gamecraft_sim::Sim::new(world).unwrap();
    sim.step(1);
    (before, hf, viewer, sim, mate, gun)
}

/// [`viewer_and_a_mate`], the round fired and the simulation stepped until the mate rests: the
/// world as it is then, the mate down and lying.
fn viewer_and_a_mate_that_falls() -> (
    World,
    gamecraft_world::HeightField,
    EntityId,
    gamecraft_sim::Sim,
    EntityId,
) {
    let (_world, hf, viewer, mut sim, mate, gun) = viewer_and_a_mate();
    sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
    let mut rested = false;
    for _ in 0..900 {
        sim.step(1);
        if sim
            .fallen(mate)
            .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting)
        {
            rested = true;
            break;
        }
    }
    assert!(rested, "the mate came to rest: {:?}", sim.all_fallen());
    // The world after the fall, as the still's sync takes it.
    (sim.world().clone(), hf, viewer, sim, mate)
}

/// The body of the mate that rests, as a host hands it over: its box is the record's.
fn mate_at_rest(
    sim: &gamecraft_sim::Sim,
    mate: EntityId,
) -> (gamecraft_render::collapse_pose::Fall, BodyMotion) {
    let e = sim.world().entity(mate).unwrap();
    assert!(e.is_down(), "the mate is down");
    let fall =
        gamecraft_render::collapse_pose::Fall::of(sim.fallen(mate).unwrap(), e.rotation_y_deg);
    let motion = BodyMotion {
        upright: 0.0,
        reach_m: 1.5,
        life: gamecraft_render::downpose::Life::of(
            sim.downed(mate).is_some_and(|d| !d.is_dead()),
            e.is_down(),
            sim.up_since_tick(mate),
        ),
        fall: Some(fall),
        ..BodyMotion::default()
    };
    (fall, motion)
}

/// A still whose very first picture has a body that has fallen (2026-12-29). The list is made
/// again for that body in that picture: its box comes with the motion, after the sync, and the
/// body is drawn in it. What that made again put wrong until that day was the viewer's own
/// weapon: the list made again stood the weapon back on the body's socket, out of the view,
/// with the hands closed round nothing, whichever order the host handed the bodies over in.
/// Now the fallen mate is in its box and the viewer's weapon on the frame the viewer holds it
/// on, in the order of the command line (the bodies, then the sync) and in that of the window
/// (the sync, then the bodies), and the two pictures are the same. The mate falls in a real
/// simulation, as `tests/collapse_picture.rs` has one fall.
#[test]
fn a_still_whose_first_picture_has_a_fallen_body_keeps_the_viewer_s_weapon_in_its_hands() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    // The viewer, and a mate ahead of it that goes down when a round takes it from the side.
    let (world, hf, viewer, sim, mate) = viewer_and_a_mate_that_falls();
    let (fall, mate_motion) = mate_at_rest(&sim, mate);
    let bodies = BTreeMap::from([(viewer, body(false, 0.0)), (mate, mate_motion)]);
    let camera = eyes(0.0, 0.0);
    let t = f64::from(u32::try_from(sim.tick()).unwrap_or(u32::MAX)) * gamecraft_sim::DT;

    // The still, twice: the bodies before the sync (the command line's order) and after it
    // (the window's).
    let mut fresh = adapter.renderer_ids();
    fresh.set_followed_character(Some(viewer));
    fresh.set_hidden_character(Some(viewer));
    fresh.set_held(Some(Held::HIP));
    fresh.set_bodies(bodies.clone());
    assert_eq!(fresh.sync(&world, Some(&hf)), Vec::<String>::new());
    let before_sync = picture(&mut fresh, camera, t);
    save("fp-fallen-mate-first-picture.png", &before_sync);
    let mut window = adapter.renderer_ids();
    window.set_followed_character(Some(viewer));
    window.set_hidden_character(Some(viewer));
    window.set_held(Some(Held::HIP));
    assert_eq!(window.sync(&world, Some(&hf)), Vec::<String>::new());
    window.set_bodies(bodies.clone());
    let after_sync = picture(&mut window, camera, t);
    // The weapon is in the picture (before the fix: nothing of it, 0 pixels).
    for (what, p) in [
        ("after the sync", &before_sync),
        ("before the sync", &after_sync),
    ] {
        let drawn = weapon_pixels(p);
        println!("{what}: {drawn} pixels of the weapon");
        assert!(
            drawn > 10_000,
            "{what}: {drawn} pixels of the weapon in the picture"
        );
    }
    // On the frame the viewer holds it on: the instance the list draws the weapon with.
    for (what, r) in [("after the sync", &fresh), ("before the sync", &window)] {
        let items = weapon_in_the_viewer_s_hands(r, viewer, what);
        println!("{what}: {items} items of the weapon, on the held frame");
    }
    // The mate in the box the simulation laid: every item of it takes the box as its instance.
    let box_frame = fall.instance();
    for (what, r) in [("after the sync", &fresh), ("before the sync", &window)] {
        let items = r
            .character_item_instances(mate)
            .expect("the mate's items were drawn");
        assert!(!items.is_empty(), "{what}: the mate draws items");
        for (skinned, drawn) in items {
            let apart = apart(drawn.as_dmat4(), box_frame.as_dmat4());
            assert!(
                apart < 1e-5,
                "{what}: an item of the mate (skinned: {skinned}) is drawn {apart} off its box"
            );
        }
    }
    let differing = differing_pixels(&before_sync, &after_sync);
    println!("the two orders: {differing} pixels differ");
    assert_eq!(differing, 0, "the two orders draw the same picture");
}

/// A window keeps the viewer's weapon in its hands while a mate falls and lies (2026-12-30).
/// The still above covers the first picture of a host that arrives after the fall; the window
/// draws every frame: it syncs once, while the mate stands, and then hands the bodies over and
/// advances the clock every tick, as `going_down_the_picture_is_free_of_the_own_body...` does.
/// A mate falls in a real simulation ([`viewer_and_a_mate`]). From the tick before the round
/// until thirty ticks after the mate rests, every frame, every rigid item of the viewer is on
/// the frame the viewer holds the weapon on ([`weapon_in_the_viewer_s_hands`]): a list made
/// again for the mate while it moves puts it back on the body's socket otherwise. At three
/// moments (falling, just resting, thirty ticks later) a picture shows the weapon.
#[test]
fn a_window_keeps_the_viewer_s_weapon_in_its_hands_while_a_mate_falls_and_lies() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (before, hf, viewer, mut sim, mate, gun) = viewer_and_a_mate();
    let dt = gamecraft_sim::DT;
    // The clock of a window: the scene settles over 1.2 s, as `common::first_person` runs it.
    let mut t = 1.2;
    let camera = eyes(0.0, 0.0);
    let mut window = adapter.renderer_ids();
    window.set_followed_character(Some(viewer));
    window.set_hidden_character(Some(viewer));
    window.set_held(Some(Held::HIP));
    let standing = BTreeMap::from([(viewer, body(false, 0.0)), (mate, body(false, 0.0))]);
    assert_eq!(window.sync(&before, Some(&hf)), Vec::<String>::new());
    window.set_bodies(standing.clone());
    for _ in 0..5 {
        t += 0.2;
        window.advance(camera, t).unwrap();
    }
    weapon_in_the_viewer_s_hands(&window, viewer, "standing, before the round");

    // The mate's motion as the host hands it over every tick of its fall.
    let motion_of = |sim: &gamecraft_sim::Sim| BodyMotion {
        upright: 0.0,
        reach_m: 1.5,
        life: gamecraft_render::downpose::Life::of(
            sim.downed(mate).is_some_and(|d| !d.is_dead()),
            sim.world().entity(mate).is_some_and(|e| e.is_down()),
            sim.up_since_tick(mate),
        ),
        fall: sim.fallen(mate).and_then(|fallen| {
            sim.world()
                .entity(mate)
                .map(|e| gamecraft_render::collapse_pose::Fall::of(fallen, e.rotation_y_deg))
        }),
        ..BodyMotion::default()
    };
    let bodies_of = |sim: &gamecraft_sim::Sim| {
        BTreeMap::from([(viewer, body(false, 0.0)), (mate, motion_of(sim))])
    };
    let save_at = |window: &mut WorldRenderer, name: &str, at: f64| {
        let p = picture(window, camera, at);
        let drawn = weapon_pixels(&p);
        println!("{name}: {drawn} pixels of the weapon at {at} s");
        save(name, &p);
        drawn
    };

    // The tick before the round: the mate stands.
    sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
    let mut frames = 0u32;
    let mut falling_saved = false;
    let mut resting_saved = false;
    let mut resting_at = None;
    loop {
        sim.step(1);
        t += dt;
        let fallen = sim.fallen(mate).is_some();
        let resting = sim
            .fallen(mate)
            .is_some_and(|f| f.stage == gamecraft_sim::collapse::FallStage::Resting);
        window.set_bodies(bodies_of(&sim));
        window.advance(camera, t).unwrap();
        weapon_in_the_viewer_s_hands(&window, viewer, "falling, every frame");
        if fallen && !resting && !falling_saved {
            falling_saved = true;
            assert!(
                save_at(&mut window, "fp-window-mate-falling.png", t) > 10_000,
                "falling: the weapon is in the picture"
            );
        }
        if resting && !resting_saved {
            resting_saved = true;
            resting_at = Some(frames);
            assert!(
                save_at(&mut window, "fp-window-mate-resting.png", t) > 10_000,
                "just resting: the weapon is in the picture"
            );
        }
        if let Some(at) = resting_at
            && frames >= at + 30
        {
            break;
        }
        frames += 1;
        assert!(
            frames < 1_200,
            "the mate never rested: {:?}",
            sim.all_fallen()
        );
    }
    assert!(resting_saved, "the mate rested");
    assert!(
        save_at(&mut window, "fp-window-mate-lain.png", t) > 10_000,
        "thirty ticks after it rests: the weapon is in the picture"
    );
    let (_, lain) = mate_at_rest(&sim, mate);
    assert!(lain.fall.is_some(), "the mate lies in the box of its fall");
}
