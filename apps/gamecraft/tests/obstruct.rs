//! The held weapon of the window kept out of what is in front of the eye, without a GPU: a
//! wall in front of the muzzle draws the weapon back and turns it up, smoothly, with the
//! muzzle its clearance in front of the wall; while the wall is there the aim is let go (an
//! input the player could give anyway) and it comes back stepping away; what is not solid is
//! no wall. A body that lies rests its weapon at the height of its sight, and the muzzle
//! stays over the ground it points into. Nothing of it is in the simulation's state hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. The window's camera maths is for display only, never for
// a simulation result, so the platform's sines are fine here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::{Game, Start};
use gamecraft::input::Key;
use gamecraft::rig::ViewMode;
use gamecraft_math::DVec3;
use gamecraft_render::Camera;
use gamecraft_render::held::{Held, carried, root_frame};
use gamecraft_render::obstruct::{self, CLEARANCE_M, GROUND_CLEARANCE_M, HYSTERESIS_M, Obstruct};
use gamecraft_sim::DT;
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::held::Hold;
use gamecraft_world::{
    Character, Component, EntityDraft, Model, ModelBounds, Shape, ShapeKind, Terrain,
    TerrainSource, World,
};
use serde_json::json;
use std::collections::BTreeMap;

const BODY: &str = "models/soldier.glb";
const RIFLE: &str = "models/rifle.glb";
/// The rifle's muzzle in its own axes: on its bore, 0.5 m ahead of its origin.
const MUZZLE: [f64; 3] = [0.0, 0.05, -0.5];

/// A world with one character at the origin, facing north, on flat ground, carrying a rifle
/// that a host measured: its body's `rifle` socket at its chest, the rifle's `muzzle` socket
/// on its bore. A solid wall stands `ahead_m` in front of it when given (its face towards the
/// character, 2 m wide and tall), else the view is open; with `solid` false the wall is a
/// shape characters walk through (a trigger's box).
fn world(ahead_m: Option<f64>, solid: bool) -> World {
    let mut world = World::new("hold", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let upright = [0.0, 0.0, 0.0, 1.0];
    let mut body = BTreeMap::new();
    body.insert(
        "rifle".to_string(),
        Socket {
            position: [0.0, 1.5, -0.1],
            rotation: upright,
            joint: None,
            local: Default::default(),
            hides: Vec::new(),
            covers: Vec::new(),
        },
    );
    let mut rifle = BTreeMap::new();
    rifle.insert(
        "muzzle".to_string(),
        Socket {
            position: MUZZLE,
            rotation: upright,
            joint: None,
            local: Default::default(),
            hides: Vec::new(),
            covers: Vec::new(),
        },
    );
    let mut sockets = BTreeMap::new();
    sockets.insert(BODY.to_string(), body);
    sockets.insert(RIFLE.to_string(), rifle);
    world.set_model_sockets(sockets);
    let mut bounds = BTreeMap::new();
    bounds.insert(
        RIFLE.to_string(),
        ModelBounds {
            min: [-0.03, 0.0, -0.5],
            max: [0.03, 0.12, 0.26],
        },
    );
    world.set_model_bounds(bounds);
    let model = Model {
        attachments: vec![Attachment::new("rifle", RIFLE)],
        ..Model::of(BODY)
    };
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character {
                    eye_height_m: 1.65,
                    ..Character::default()
                }),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    if let Some(ahead_m) = ahead_m {
        world
            .add_entity(EntityDraft {
                name: "Wall".into(),
                // The box's base is at its position and it is centred on it: 10 cm deep, its
                // face `ahead_m` in front of the character.
                position: [0.0, 0.0, -(ahead_m + 0.05)],
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [2.0, 2.0, 0.1],
                    color: [0.6, 0.6, 0.6],
                    solid,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

fn open(world: World) -> Game {
    Game::open(
        world,
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap()
}

fn frames(game: &mut Game, count: u32) {
    for _ in 0..count {
        game.frame(DT);
    }
}

/// One frame of the window: the step, then what the view holds seen from its own camera, as
/// the frame path draws it.
fn draw(game: &mut Game) -> Option<Held> {
    game.frame(DT);
    let camera = game.camera(16.0 / 9.0);
    game.held_from(&camera)
}

fn aiming(game: &mut Game) -> bool {
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    state["inputs"][0]["aiming"] == json!(true)
}

/// The eye and the look of the view.
fn view_of(game: &Game) -> (DVec3, DVec3, Camera) {
    let camera = game.camera(16.0 / 9.0);
    let eye = DVec3::from_array(camera.position);
    (eye, DVec3::from_array(camera.target) - eye, camera)
}

/// Where the view holds the muzzle in the world, as the renderer would draw it.
fn muzzle(game: &Game, held: Held) -> DVec3 {
    let player = game.player().unwrap();
    let world = game.display_world();
    let carried = carried(&world, world.entity(player).unwrap()).expect("a weapon is carried");
    assert_eq!(carried.muzzle_m, Some(MUZZLE));
    let (eye, forward, _) = view_of(game);
    let sight = Hold {
        sight_m: carried.sight_m,
        ..carried.hold
    };
    let root = root_frame(eye, forward, held, &sight).unwrap();
    root.transform_point3(DVec3::from_array(MUZZLE))
}

#[test]
fn a_wall_in_front_of_the_muzzle_draws_the_weapon_back_and_turns_it_up() {
    let wall_face_m = 0.4;
    let mut game = open(world(Some(wall_face_m), true));
    frames(&mut game, 5);
    assert!(
        !game.obstructed(),
        "nothing seen before the first frame drawn"
    );
    assert_eq!(game.held().unwrap().obstruct, Obstruct::NONE);
    // The first frame: the solid is seen at once, and the weapon starts moving.
    let first = draw(&mut game).unwrap();
    assert!(game.obstructed(), "the wall is there");
    assert_eq!(
        first.obstruct,
        Obstruct::NONE,
        "nothing moves on the first frame"
    );
    let mut held = first;
    for _ in 0..60 {
        held = draw(&mut game).unwrap();
    }
    let clear = held.obstruct;
    // The muzzle 0.7 m ahead of the eye, the wall at 0.4: half of the way in is drawn back,
    // the rest is raised about the weapon's origin.
    assert!((clear.back_m - 0.175).abs() < 0.003, "{clear:?}");
    assert!(
        clear.raise_deg > 40.0 && clear.raise_deg < 55.0,
        "{clear:?}"
    );
    assert_eq!(clear.lift_m, 0.0, "nothing to lift it off");
    // The muzzle: its clearance in front of the wall's face, raised over the eye's line; the
    // weapon still where it was held otherwise (the hip, no aim).
    let (eye, _, _) = view_of(&game);
    let at = muzzle(&game, held);
    assert!(at.z >= -wall_face_m + CLEARANCE_M - 0.003, "{at}");
    assert!(at.z <= -wall_face_m + CLEARANCE_M + 0.02, "{at}");
    assert!(at.y > eye.y, "{at}");
    assert_eq!(held.aim, 0.0);
    // In the open, far from the wall, and before a shape that is not solid, nothing moves.
    for other in [
        world(None, true),
        world(Some(3.0), true),
        world(Some(0.3), false),
    ] {
        let mut game = open(other);
        let mut held = draw(&mut game).unwrap();
        for _ in 0..10 {
            held = draw(&mut game).unwrap();
        }
        assert!(!game.obstructed(), "{held:?}");
        assert_eq!(held.obstruct, Obstruct::NONE);
    }
}

/// Where a picture of the view holds the weapon (`view.render`, through
/// `gamecraft_render::obstruct::settled`): the pose of a picture, the ray without the
/// simulation's index. How far the muzzle would have gone into the solid, too.
fn pictured(game: &Game, aiming: bool) -> (Held, f64) {
    let player = game.player().unwrap();
    let sim = game.session().live().unwrap();
    let world = sim.world();
    let carried = carried(world, world.entity(player).unwrap()).expect("a weapon is carried");
    let (eye, forward, _) = view_of(game);
    let lying = sim.posture(player).map_or(0.0, |p| p.lying());
    let layers = gamecraft_world::layers::LayerTable::of(world);
    let (held, ahead) = obstruct::settled(
        eye,
        forward,
        Held::settled(aiming).lying(lying),
        &carried,
        &obstruct::solid_cast(world, sim.heights(), None, &layers, player),
        &|x, z| sim.heights().and_then(|h| h.height_at(x, z)),
    );
    (held, ahead.into_m)
}

#[test]
fn a_picture_shows_the_weapon_where_the_windows_comes_to_rest() {
    for (ahead_m, aiming) in [
        (None, false),
        (Some(3.0), false),
        (Some(0.6), false),
        (Some(0.4), false),
        (Some(0.4), true),
    ] {
        let mut game = open(world(ahead_m, true));
        frames(&mut game, 5);
        game.aim(aiming);
        game.aim(false);
        let mut held = draw(&mut game).unwrap();
        for _ in 0..180 {
            held = draw(&mut game).unwrap();
        }
        let (picture, into_m) = pictured(&game, aiming);
        let (seen, settled) = (held.obstruct, picture.obstruct);
        assert!(
            (seen.back_m - settled.back_m).abs() < 1e-4
                && (seen.raise_deg - settled.raise_deg).abs() < 0.02
                && (seen.lift_m - settled.lift_m).abs() < 1e-4,
            "{ahead_m:?} m, aiming {aiming}: the window {seen:?}, the picture {settled:?}"
        );
        assert!(
            (held.aim - picture.aim).abs() < 1e-6,
            "{held:?} {picture:?}"
        );
        assert_eq!(
            game.obstructed(),
            into_m > -HYSTERESIS_M,
            "{ahead_m:?} m: {into_m}"
        );
    }
}

#[test]
fn against_a_wall_the_aim_is_let_go_and_it_comes_back_stepping_away() {
    let mut game = open(world(Some(0.4), true));
    frames(&mut game, 5);
    // A click toggles the aim on; it stays latched, as a held button used to keep it on.
    game.aim(true);
    game.aim(false);
    frames(&mut game, 1);
    assert!(aiming(&mut game), "aimed before the wall is seen");
    // The wall: the simulation does not hear the aim from the next step, and the weapon stays
    // at the hip (it leaves the sights), though the aim is latched on.
    draw(&mut game);
    frames(&mut game, 1);
    assert!(!aiming(&mut game), "not aimed against a wall");
    for _ in 0..30 {
        let held = draw(&mut game).unwrap();
        assert_eq!(held.aim, 0.0, "{held:?}");
    }
    assert!(!aiming(&mut game));
    // Stepping back out of the wall: once the muzzle is clear, the aim returns (it is latched
    // on all along) and the weapon goes where it was.
    game.key(Key::Back, true);
    let mut clear_again = 0;
    for _ in 0..150 {
        let held = draw(&mut game).unwrap();
        if !game.obstructed() {
            clear_again += 1;
        }
        let _ = held;
    }
    game.key(Key::Back, false);
    assert!(
        clear_again > 10,
        "the wall let go stepping away: {clear_again}"
    );
    for _ in 0..20 {
        draw(&mut game);
    }
    assert!(!game.obstructed());
    assert_eq!(game.held().unwrap().obstruct, Obstruct::NONE);
    for _ in 0..20 {
        draw(&mut game);
    }
    assert!(
        game.held().unwrap().aim > 0.99,
        "aimed again while the aim is latched on: {:?}",
        game.held()
    );
    assert!(aiming(&mut game));
    // A second click in the open: the hip, as before any of this.
    game.aim(true);
    game.aim(false);
    frames(&mut game, 20);
    assert_eq!(game.held().unwrap().aim, 0.0);
    assert!(!aiming(&mut game));
    // The third person holds nothing and sees no wall.
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    game.aim(true);
    game.aim(false);
    frames(&mut game, 1);
    let camera = game.camera(16.0 / 9.0);
    assert_eq!(game.held_from(&camera), None);
    assert!(!game.obstructed());
}

#[test]
fn lying_the_weapon_rests_at_the_height_of_its_sight_and_its_muzzle_stays_over_the_ground() {
    let mut game = open(world(None, true));
    frames(&mut game, 5);
    let standing = game.held().unwrap();
    assert_eq!(standing.lying, 0.0);
    // Prone: in time (the body goes down at its stated rate) the weapon rests with its sight
    // line level with the eye: its origin 0.07 m under it, where standing has it 0.2 m under.
    let player = game.player().unwrap();
    game.session_mut()
        .run("sim.input", &json!({"entity": player.0, "stance": "prone"}))
        .unwrap();
    let mut lying = 0.0;
    for _ in 0..150 {
        draw(&mut game);
        lying = game.held().unwrap().lying;
    }
    assert_eq!(lying, 1.0, "prone");
    let (eye, _, _) = view_of(&game);
    assert!((eye.y - 0.33).abs() < 0.01, "on the elbows: {eye}");
    let held = draw(&mut game).unwrap();
    assert_eq!(held.obstruct, Obstruct::NONE, "level, nothing in the way");
    let at = muzzle(&game, held);
    assert!(at.y > eye.y - 0.1, "the bore at the eye's height: {at}");
    // Looking down, the muzzle would go 0.7 m ahead into the ground 0.33 m below the eye: the
    // weapon is raised and lifted so that the muzzle stays over the ground.
    let mut down = None;
    for _ in 0..200 {
        game.look(0.0, 5.0);
        let held = draw(&mut game).unwrap();
        let (_, forward, _) = view_of(&game);
        let pitch = forward.normalize().y.asin().to_degrees();
        if pitch < -35.0 {
            down = Some(held);
            break;
        }
    }
    let held = down.expect("looking 35 degrees down");
    assert!(held.obstruct.raise_deg > 0.0, "{held:?}");
    let at = muzzle(&game, held);
    assert!(at.y >= GROUND_CLEARANCE_M - 1e-6, "{at}");
    assert!(at.y < 0.3, "still low over the ground: {at}");
    // Level again: back where it was, in time.
    for _ in 0..200 {
        game.look(0.0, -5.0);
        let (_, forward, _) = view_of(&game);
        if forward.normalize().y.asin().to_degrees() > -0.5 {
            break;
        }
    }
    let mut held = draw(&mut game).unwrap();
    for _ in 0..120 {
        held = draw(&mut game).unwrap();
    }
    assert!(held.obstruct.raise_deg < 0.1, "{held:?}");
    // The crouch carries the weapon as standing does: between the two stances, by share.
    game.session_mut()
        .run(
            "sim.input",
            &json!({"entity": player.0, "stance": "crouch"}),
        )
        .unwrap();
    let mut shares = Vec::new();
    for _ in 0..150 {
        draw(&mut game);
        shares.push(game.held().unwrap().lying);
    }
    assert_eq!(shares.last().copied(), Some(0.0), "crouched: {shares:?}");
    assert!(
        shares.iter().any(|s| *s > 0.1 && *s < 0.9),
        "by share on the way up: {shares:?}"
    );
    // Standing again: the hip as declared.
    game.session_mut()
        .run("sim.input", &json!({"entity": player.0, "stance": "stand"}))
        .unwrap();
    frames(&mut game, 150);
    assert_eq!(game.held().unwrap().lying, 0.0);
    assert_eq!(game.held().unwrap().bob_m, standing.bob_m);
}
